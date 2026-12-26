//! M2: reads what a Windows shortcut (`.lnk`) points to.
//!
//! The shortcut is loaded as data with the shell's `IShellLink` and
//! `IPersistFile`, and only the stored target path, arguments and working
//! directory are read. The link is never resolved (`IShellLink::Resolve`
//! would search the disk and may show a dialog), nothing is started, and
//! the target is not touched here: the caller checks it like any other file.
//! Shared by drag and drop (M2) and by the restart parameters (M8).

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};

use windows::Win32::Storage::FileSystem::WIN32_FIND_DATAW;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoUninitialize, IPersistFile, STGM_READ,
};
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
use windows::core::{Interface, PCWSTR};

use super::wide_path;

/// Largest shortcut file read (real ones are a few KiB).
const MAX_LNK_BYTES: u64 = 1024 * 1024;
/// Characters of each text read from a shortcut (a path of up to 32,767
/// characters is possible in theory; the tool's own limit is far lower).
const TEXT_CHARS: usize = 16384;

/// What a shortcut stores.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    /// The target file. Empty when the shortcut has none (a Store app, a
    /// special folder, a device): the caller says so.
    pub path: PathBuf,
    /// The stored command-line arguments (may be empty).
    pub arguments: String,
    /// The stored working directory (empty when none is stored).
    pub working_dir: PathBuf,
}

/// Leaves COM on drop, if this call entered it.
struct ComGuard(bool);

impl ComGuard {
    fn enter() -> Self {
        // SAFETY: plain COM initialisation for this thread. `S_OK` and
        // `S_FALSE` both need a matching `CoUninitialize`; an error (a
        // thread already in another apartment model) needs none, and the
        // calls below work in the model the thread has.
        Self(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok())
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: matches the successful `CoInitializeEx` of `enter`.
            unsafe { CoUninitialize() };
        }
    }
}

fn text(buffer: &[u16]) -> OsString {
    let end = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    OsString::from_wide(&buffer[..end])
}

/// Reads the target of the shortcut file `lnk`. The error is a few words
/// for the owner (without the file name, which the caller knows).
pub fn read(lnk: &Path) -> Result<Target, String> {
    let size = std::fs::metadata(lnk)
        .map_err(|_| "it cannot be read".to_owned())?
        .len();
    if size > MAX_LNK_BYTES {
        return Err("it is too large to be a shortcut".to_owned());
    }
    let _com = ComGuard::enter();
    let name = wide_path(lnk);
    // SAFETY: `name` is NUL-terminated and outlives the calls; every
    // buffer handed out is live and its length is passed with it.
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)
            .map_err(|_| "Windows cannot open shortcuts here".to_owned())?;
        let file: IPersistFile = link
            .cast()
            .map_err(|_| "Windows cannot open shortcuts here".to_owned())?;
        file.Load(PCWSTR(name.as_ptr()), STGM_READ)
            .map_err(|_| "it is not a valid shortcut".to_owned())?;
        let mut path = vec![0u16; TEXT_CHARS];
        let mut find = WIN32_FIND_DATAW::default();
        // A shortcut without a file target (Store apps) answers with an
        // error or an empty path; both mean "no target".
        let have = link.GetPath(&mut path, &mut find, 0).is_ok();
        let mut arguments = vec![0u16; TEXT_CHARS];
        let _ = link.GetArguments(&mut arguments);
        let mut working_dir = vec![0u16; TEXT_CHARS];
        let _ = link.GetWorkingDirectory(&mut working_dir);
        // A text that fills its buffer may be cut off: a cut-off argument
        // list must never be shown or saved (M8), so such a link is refused.
        let filled = |b: &[u16]| {
            b.iter()
                .position(|&c| c == 0)
                .is_none_or(|n| n + 1 >= b.len())
        };
        if filled(&path) || filled(&arguments) || filled(&working_dir) {
            return Err("its text is too long".to_owned());
        }
        Ok(Target {
            path: if have {
                text(&path).into()
            } else {
                PathBuf::new()
            },
            arguments: text(&arguments).to_string_lossy().into_owned(),
            working_dir: text(&working_dir).into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes a shortcut to `target` the way Explorer does.
    fn create(lnk: &Path, target: &Path, arguments: &str) {
        let _com = ComGuard::enter();
        let to_wide = |s: &str| {
            s.encode_utf16()
                .chain(std::iter::once(0))
                .collect::<Vec<u16>>()
        };
        // SAFETY: NUL-terminated buffers outlive the calls.
        unsafe {
            let link: IShellLinkW =
                CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
            link.SetPath(PCWSTR(wide_path(target).as_ptr())).unwrap();
            link.SetArguments(PCWSTR(to_wide(arguments).as_ptr()))
                .unwrap();
            let file: IPersistFile = link.cast().unwrap();
            file.Save(PCWSTR(wide_path(lnk).as_ptr()), true).unwrap();
        }
    }

    #[test]
    fn m2_a_shortcut_gives_its_target_and_arguments() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("Tool.exe");
        std::fs::write(&exe, b"MZ").unwrap();
        let lnk = dir.path().join("Tool.lnk");
        create(&lnk, &exe, "--fast \"a b\"");
        let target = read(&lnk).unwrap();
        // Windows may give the long or the 8.3 form of the folder.
        assert!(target.path.is_file(), "{:?}", target.path);
        assert!(target.path.ends_with("Tool.exe"), "{:?}", target.path);
        assert_eq!(target.arguments, "--fast \"a b\"");
    }

    #[test]
    fn m2_a_file_that_is_not_a_shortcut_is_an_error_not_a_panic() {
        let dir = tempfile::tempdir().unwrap();
        let bad = dir.path().join("bad.lnk");
        std::fs::write(&bad, b"not a shortcut at all").unwrap();
        assert!(read(&bad).is_err());
        assert!(read(&dir.path().join("gone.lnk")).is_err());
        let big = dir.path().join("big.lnk");
        std::fs::write(&big, vec![0u8; MAX_LNK_BYTES as usize + 1]).unwrap();
        assert!(read(&big).unwrap_err().contains("too large"));
    }
}
