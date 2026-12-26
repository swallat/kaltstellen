//! M8: reads where a program is started from: the `Run` keys, the Startup
//! folders and the Start menu. Read only; no program is started, no shortcut
//! is resolved, and no file is touched that is not on a fixed local disk.
//! The decisions (matching, order, merging) are in [`crate::candidates`].

use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{ERROR_NO_MORE_ITEMS, ERROR_SUCCESS};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoUninitialize, IPersistFile, STGM_READ,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_QUERY_VALUE, REG_EXPAND_SZ, REG_SZ,
    REG_VALUE_TYPE, RegCloseKey, RegEnumValueW, RegOpenKeyExW, RegQueryValueExW,
};
use windows::Win32::UI::Shell::{IShellLinkDataList, ShellLink};
use windows::core::{Interface, PCWSTR, PWSTR};

use super::icon::on_a_local_disk;
use super::{shortcut, wide, wide_path};
use crate::candidates::{self, Candidate, Source};

/// Shortcut flag: Windows Installer ("advertised") shortcut, skipped.
const SLDF_HAS_DARWINID: u32 = 0x0000_1000;
/// Shortcut flag: run as administrator.
const SLDF_RUNAS_USER: u32 = 0x0000_2000;

/// Folders are searched this deep and this many shortcuts at most.
const MAX_DEPTH: usize = 6;
const MAX_LINKS: usize = 3000;

struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: opened below, closed once.
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

fn open(root: HKEY, subkey: &str) -> Option<Key> {
    let name = wide(subkey);
    let mut key = HKEY::default();
    // SAFETY: NUL-terminated name, valid out pointer.
    let status =
        unsafe { RegOpenKeyExW(root, PCWSTR(name.as_ptr()), None, KEY_QUERY_VALUE, &mut key) };
    (status == ERROR_SUCCESS).then_some(Key(key))
}

/// The names of the values of a key.
fn value_names(key: &Key) -> Vec<String> {
    let mut names = Vec::new();
    for index in 0..4096u32 {
        let mut buffer = [0u16; 16384];
        let mut len = buffer.len() as u32;
        // SAFETY: the buffer holds `len` units.
        let status = unsafe {
            RegEnumValueW(
                key.0,
                index,
                Some(PWSTR(buffer.as_mut_ptr())),
                &mut len,
                None,
                None,
                None,
                None,
            )
        };
        if status == ERROR_NO_MORE_ITEMS || status != ERROR_SUCCESS {
            break;
        }
        names.push(String::from_utf16_lossy(&buffer[..len as usize]));
    }
    names
}

/// The raw bytes and type of one value.
fn raw_value(key: &Key, name: &str) -> Option<(REG_VALUE_TYPE, Vec<u8>)> {
    let wname = wide(name);
    let mut kind = REG_VALUE_TYPE::default();
    let mut size = 0u32;
    // SAFETY: size query with valid out pointers.
    let status = unsafe {
        RegQueryValueExW(
            key.0,
            PCWSTR(wname.as_ptr()),
            None,
            Some(&mut kind),
            None,
            Some(&mut size),
        )
    };
    if status != ERROR_SUCCESS || size > 1 << 20 {
        return None;
    }
    let mut data = vec![0u8; size as usize + 2];
    let mut bytes = data.len() as u32;
    // SAFETY: the buffer holds `bytes` bytes.
    let status = unsafe {
        RegQueryValueExW(
            key.0,
            PCWSTR(wname.as_ptr()),
            None,
            Some(&mut kind),
            Some(data.as_mut_ptr()),
            Some(&mut bytes),
        )
    };
    if status != ERROR_SUCCESS {
        return None;
    }
    data.truncate(bytes as usize);
    Some((kind, data))
}

fn text_of(data: &[u8]) -> String {
    let units: Vec<u16> = data
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .collect();
    let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
    String::from_utf16_lossy(&units[..end])
}

/// Expands `%NAME%` with the environment of this process.
pub fn expand(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('%') {
            Some(end) if end > 0 => match std::env::var(&after[..end]) {
                Ok(value) => {
                    out.push_str(&value);
                    rest = &after[end + 1..];
                }
                Err(_) => {
                    out.push('%');
                    rest = after;
                }
            },
            _ => {
                out.push('%');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

fn approved(root: HKEY, subkey: &str, name: &str) -> bool {
    let Some(key) = open(root, subkey) else {
        return true;
    };
    let data = raw_value(&key, name).map(|(_, d)| d);
    !candidates::startup_disabled(data.as_deref())
}

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN32: &str = r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run";
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved";

fn run_candidates(exe: &str, path: Option<&Path>, out: &mut Vec<Candidate>) {
    let places: [(HKEY, &str, &str); 3] = [
        (HKEY_CURRENT_USER, RUN, "Run"),
        (HKEY_LOCAL_MACHINE, RUN, "Run"),
        (HKEY_LOCAL_MACHINE, RUN32, "Run32"),
    ];
    for (root, subkey, approved_key) in places {
        let Some(key) = open(root, subkey) else {
            continue;
        };
        for name in value_names(&key) {
            let Some((kind, data)) = raw_value(&key, &name) else {
                continue;
            };
            if kind != REG_SZ && kind != REG_EXPAND_SZ {
                continue;
            }
            if !approved(root, &format!(r"{APPROVED}\{approved_key}"), &name) {
                continue;
            }
            let value = if kind == REG_EXPAND_SZ {
                expand(&text_of(&data))
            } else {
                text_of(&data)
            };
            // The drive type of the first word is checked before any probe.
            let exists = |p: &Path| on_a_local_disk(p) && p.is_file();
            let Some((program, args)) = candidates::split_run_value(&value, exists) else {
                continue;
            };
            if !on_a_local_disk(&program) || !candidates::matches(&program, exe, path) {
                continue;
            }
            out.push(Candidate {
                source: Source::Autostart,
                also: Vec::new(),
                name,
                path: program,
                args,
                cwd: None,
                elevated: false,
                recommended: false,
                aumid: None,
            });
        }
    }
}

fn env_dir(var: &str, tail: &str) -> Option<PathBuf> {
    std::env::var_os(var).map(|base| PathBuf::from(base).join(tail))
}

fn menu_dirs() -> [Option<PathBuf>; 2] {
    let tail = r"Microsoft\Windows\Start Menu\Programs";
    [env_dir("APPDATA", tail), env_dir("ProgramData", tail)]
}

fn startup_dirs() -> [Option<PathBuf>; 2] {
    let tail = r"Microsoft\Windows\Start Menu\Programs\Startup";
    [env_dir("APPDATA", tail), env_dir("ProgramData", tail)]
}

/// All `.lnk` files below `dir`, with limits; links to directories are not
/// followed.
fn shortcuts_in(dir: &Path, depth: usize, max_depth: usize, out: &mut Vec<PathBuf>) {
    if depth > max_depth || out.len() >= MAX_LINKS || !on_a_local_disk(dir) {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if kind.is_dir() {
            shortcuts_in(&path, depth + 1, max_depth, out);
        } else if kind.is_file()
            && path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("lnk"))
        {
            out.push(path);
        }
        if out.len() >= MAX_LINKS {
            return;
        }
    }
}

/// The flags of a shortcut (`SLDF_*`), `None` if it cannot be loaded.
fn link_flags(lnk: &Path) -> Option<u32> {
    // SAFETY: plain COM use on this thread; the buffer outlives the calls.
    unsafe {
        let started = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let flags = (|| {
            let link: IShellLinkDataList =
                CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
            let file: IPersistFile = link.cast().ok()?;
            let name = wide_path(lnk);
            file.Load(PCWSTR(name.as_ptr()), STGM_READ).ok()?;
            link.GetFlags().ok()
        })();
        if started {
            CoUninitialize();
        }
        flags
    }
}

fn link_candidate(lnk: &Path, source: Source, exe: &str, path: Option<&Path>) -> Option<Candidate> {
    let target = shortcut::read(lnk).ok()?;
    // An empty path (a shell item, a packaged app) is skipped; so is a
    // target on a share or a removable drive, before any file access.
    if target.path.as_os_str().is_empty()
        || !on_a_local_disk(&target.path)
        || !candidates::matches(&target.path, exe, path)
    {
        return None;
    }
    let flags = link_flags(lnk)?;
    if flags & SLDF_HAS_DARWINID != 0 {
        return None;
    }
    let args = candidates::shortcut_args(&target.arguments);
    let cwd = (!target.working_dir.as_os_str().is_empty()).then_some(target.working_dir);
    Some(Candidate {
        source,
        also: Vec::new(),
        name: lnk
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default(),
        path: target.path,
        args,
        cwd,
        elevated: flags & SLDF_RUNAS_USER != 0,
        recommended: false,
        aumid: None,
    })
}

/// Every way found to start the program `exe` (with `path` if the entry has
/// one) from the Run keys, the Startup folders and the Start menu, before
/// ordering. The running process is added by the caller.
pub fn read(exe: &str, path: Option<&Path>) -> Vec<Candidate> {
    let mut out = Vec::new();
    run_candidates(exe, path, &mut out);
    for (dir, root) in startup_dirs()
        .into_iter()
        .zip([HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE])
    {
        let Some(dir) = dir else { continue };
        let mut links = Vec::new();
        shortcuts_in(&dir, 0, 0, &mut links);
        for lnk in links {
            let file = lnk
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            if !approved(root, &format!(r"{APPROVED}\StartupFolder"), &file) {
                continue;
            }
            out.extend(link_candidate(&lnk, Source::Autostart, exe, path));
        }
    }
    let startup: Vec<PathBuf> = startup_dirs().into_iter().flatten().collect();
    for dir in menu_dirs().into_iter().flatten() {
        let mut links = Vec::new();
        shortcuts_in(&dir, 0, MAX_DEPTH, &mut links);
        for lnk in links {
            // The Startup folder is listed as autostart above.
            if startup.iter().any(|s| lnk.starts_with(s)) {
                continue;
            }
            out.extend(link_candidate(&lnk, Source::StartMenu, exe, path));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn m8_environment_variables_are_expanded_and_unknown_ones_stay() {
        // SAFETY-free: only reads the environment.
        let windir = std::env::var("SystemRoot").unwrap();
        assert_eq!(expand("%SystemRoot%\\x.exe"), format!("{windir}\\x.exe"));
        assert_eq!(
            expand("%kaltstellen_no_such_var%\\x"),
            "%kaltstellen_no_such_var%\\x"
        );
        assert_eq!(expand("100% sure"), "100% sure");
        assert_eq!(expand("no variable"), "no variable");
    }

    #[test]
    fn m8_a_shortcut_in_a_start_menu_folder_gives_target_arguments_and_folder() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("Chat.exe");
        std::fs::write(&exe, b"MZ").unwrap();
        let lnk = dir.path().join("Chat.lnk");
        write_link(&lnk, &exe, "--minimized \"a b\"", dir.path());
        let found = link_candidate(&lnk, Source::StartMenu, "chat.exe", None).unwrap();
        assert_eq!(found.args, vec!["--minimized", "a b"]);
        assert_eq!(found.name, "Chat");
        assert!(!found.elevated);
        assert!(link_candidate(&lnk, Source::StartMenu, "other.exe", None).is_none());
    }

    #[test]
    fn m8_a_shortcut_whose_arguments_do_not_fit_is_skipped_not_cut_off() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("Chat.exe");
        std::fs::write(&exe, b"MZ").unwrap();
        let lnk = dir.path().join("Long.lnk");
        // Shortcut arguments are limited by Windows to about 32 K characters;
        // 20,000 fit in the file but not in a read buffer of 16,384.
        write_link(&lnk, &exe, &"a".repeat(20_000), dir.path());
        assert!(link_candidate(&lnk, Source::StartMenu, "chat.exe", None).is_none());
    }

    #[test]
    fn m8_a_shortcut_to_a_wrapper_does_not_match() {
        let dir = tempfile::tempdir().unwrap();
        let cmd = std::path::PathBuf::from(std::env::var("SystemRoot").unwrap())
            .join(r"System32\cmd.exe");
        let lnk = dir.path().join("Tool.lnk");
        write_link(&lnk, &cmd, "/c tool.exe", dir.path());
        assert!(link_candidate(&lnk, Source::StartMenu, "cmd.exe", None).is_none());
        assert!(link_candidate(&lnk, Source::StartMenu, "tool.exe", None).is_none());
    }

    fn write_link(lnk: &Path, target: &Path, arguments: &str, cwd: &Path) {
        use windows::Win32::UI::Shell::IShellLinkW;
        let to_wide = |s: &str| {
            s.encode_utf16()
                .chain(std::iter::once(0))
                .collect::<Vec<u16>>()
        };
        // SAFETY: NUL-terminated buffers outlive the calls.
        unsafe {
            let started = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
            let link: IShellLinkW =
                CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
            link.SetPath(PCWSTR(wide_path(target).as_ptr())).unwrap();
            link.SetArguments(PCWSTR(to_wide(arguments).as_ptr()))
                .unwrap();
            link.SetWorkingDirectory(PCWSTR(wide_path(cwd).as_ptr()))
                .unwrap();
            let file: IPersistFile = link.cast().unwrap();
            file.Save(PCWSTR(wide_path(lnk).as_ptr()), true).unwrap();
            if started {
                CoUninitialize();
            }
        }
    }
}
