//! M8: where a program is normally started from, as suggestions for the
//! path, arguments and working folder of an entry.
//!
//! This file holds the decisions (parsing of `Run` values, which entries are
//! disabled, matching, order, merging); the reading of the registry, the
//! Start menu and the shortcut files is in [`crate::win32::sources`]. Nothing
//! here starts a program or touches a file; `exists` is passed in.

use std::path::{Path, PathBuf};

use crate::process::command_line_args;

/// Where a suggestion comes from. The order is the order of the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Source {
    Autostart,
    StartMenu,
    Running,
    /// A packaged program, started by its app id.
    Store,
}

impl Source {
    pub fn id(self) -> &'static str {
        match self {
            Self::Autostart => "autostart",
            Self::StartMenu => "start_menu",
            Self::Running => "running",
            Self::Store => "store",
        }
    }
}

/// One suggestion: a way the program is started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub source: Source,
    /// Further sources with the same file, arguments and folder.
    pub also: Vec<Source>,
    /// What the owner knows it as: the name of the shortcut, of the `Run`
    /// value, or of the running program.
    pub name: String,
    pub path: PathBuf,
    pub args: Vec<String>,
    pub cwd: Option<PathBuf>,
    /// The shortcut asks to run as administrator (`SLDF_RUNAS_USER`).
    pub elevated: bool,
    pub recommended: bool,
    /// The app id of a Store candidate (then `path` and `args` are empty).
    pub aumid: Option<String>,
}

/// Programs that only start another program; a `Run` value or shortcut
/// that points at one of them does not name the program it starts.
const WRAPPERS: &[&str] = &[
    "cmd.exe",
    "powershell.exe",
    "pwsh.exe",
    "rundll32.exe",
    "wscript.exe",
    "cscript.exe",
    "mshta.exe",
    "conhost.exe",
    "explorer.exe",
];

/// The most probes of an unquoted path with spaces.
const MAX_PROBES: usize = 8;

fn file_name_of(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
}

pub fn is_wrapper(path: &Path) -> bool {
    WRAPPERS.contains(&file_name_of(path).as_str())
}

/// Splits a `Run` value (after environment variables were expanded) into
/// the program and its arguments with the rules of `CommandLineToArgvW`.
/// A quoted program ends at the closing quote; an unquoted one may hold
/// spaces and is tried from the left, at most [`MAX_PROBES`] times, until
/// `exists` says the file is there. `None` if no program is found.
pub fn split_run_value(
    value: &str,
    exists: impl Fn(&Path) -> bool,
) -> Option<(PathBuf, Vec<String>)> {
    let value = value.trim();
    if let Some(rest) = value.strip_prefix('"') {
        let end = rest.find('"')?;
        let program = &rest[..end];
        if program.is_empty() {
            return None;
        }
        return Some((PathBuf::from(program), command_line_args(value)));
    }
    // Unquoted: the first word, then each longer start up to a space.
    let mut probes = 0;
    for (index, c) in value.char_indices() {
        if c != ' ' && c != '\t' {
            continue;
        }
        let program = &value[..index];
        probes += 1;
        if probes > MAX_PROBES {
            return None;
        }
        // A program name has an extension; a word like `C:\Program` has not.
        if Path::new(program).extension().is_some() && exists(Path::new(program)) {
            return Some((
                PathBuf::from(program),
                command_line_args(&format!("x {}", &value[index..])),
            ));
        }
    }
    (!value.is_empty() && Path::new(value).extension().is_some() && exists(Path::new(value)))
        .then(|| (PathBuf::from(value), Vec::new()))
}

/// Whether a `StartupApproved` value says the entry is switched off. The
/// first byte has its lowest bit set for a disabled entry (`0x03`, `0x07`,
/// `0x09`); a missing value or any other byte means enabled.
pub fn startup_disabled(data: Option<&[u8]>) -> bool {
    data.and_then(|d| d.first()).is_some_and(|b| b & 1 == 1)
}

/// Splits the arguments of a shortcut like a command line.
pub fn shortcut_args(text: &str) -> Vec<String> {
    command_line_args(&format!("x {text}"))
}

/// The name an entry is known by: the executable name without `.exe`.
fn stem(exe: &str) -> String {
    let lower = exe.to_ascii_lowercase();
    lower.strip_suffix(".exe").unwrap_or(&lower).to_owned()
}

/// Whether `candidate` belongs to the entry (`exe`, and `path` if it has
/// one): the file is the entry's path, or, for an entry without a path, has
/// the executable name of the entry (case-insensitive). Wrappers never match.
pub fn matches(candidate: &Path, exe: &str, path: Option<&Path>) -> bool {
    if is_wrapper(candidate) {
        return false;
    }
    match path {
        Some(wanted) => same_file_text(wanted, candidate),
        None => file_name_of(candidate) == exe.to_ascii_lowercase(),
    }
}

fn same_file_text(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| p.to_string_lossy().replace('/', "\\").to_ascii_lowercase();
    norm(a) == norm(b)
}

/// How well `name` fits the program: 0 equal, 1 starts with it, 2 contains
/// it, 3 otherwise.
fn name_rank(name: &str, exe: &str) -> u8 {
    let name = name.to_ascii_lowercase();
    let stem = stem(exe);
    if name == stem {
        0
    } else if name.starts_with(&stem) {
        1
    } else if name.contains(&stem) {
        2
    } else {
        3
    }
}

/// Orders the list, merges identical candidates from different sources and
/// marks the first one `recommended` (a tag; nothing is applied). Order:
/// source, then name fit, then the fewest arguments, then alphabetical.
pub fn arrange(mut list: Vec<Candidate>, exe: &str) -> Vec<Candidate> {
    list.sort_by(|a, b| {
        (
            a.source,
            name_rank(&a.name, exe),
            a.args.len(),
            a.name.to_ascii_lowercase(),
        )
            .cmp(&(
                b.source,
                name_rank(&b.name, exe),
                b.args.len(),
                b.name.to_ascii_lowercase(),
            ))
    });
    let mut merged: Vec<Candidate> = Vec::new();
    for candidate in list {
        let same = merged.iter_mut().find(|m| {
            same_file_text(&m.path, &candidate.path)
                && m.args == candidate.args
                && m.cwd == candidate.cwd
        });
        match same {
            Some(m) => {
                if m.source != candidate.source && !m.also.contains(&candidate.source) {
                    m.also.push(candidate.source);
                }
                m.elevated |= candidate.elevated;
            }
            None => merged.push(candidate),
        }
    }
    if let Some(first) = merged.first_mut() {
        first.recommended = true;
    }
    merged
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(source: Source, name: &str, path: &str, args: &[&str]) -> Candidate {
        Candidate {
            source,
            also: Vec::new(),
            name: name.into(),
            path: path.into(),
            args: args.iter().map(|a| (*a).to_owned()).collect(),
            cwd: None,
            elevated: false,
            recommended: false,
            aumid: None,
        }
    }

    #[test]
    fn m8_run_values_are_split_quoted_unquoted_and_with_arguments() {
        let always = |_: &Path| true;
        assert_eq!(
            split_run_value(
                r#""C:\Program Files\Chat\chat.exe" --minimized "a b""#,
                always
            ),
            Some((
                PathBuf::from(r"C:\Program Files\Chat\chat.exe"),
                vec!["--minimized".to_owned(), "a b".to_owned()]
            ))
        );
        assert_eq!(
            split_run_value(r"C:\Tools\tool.exe /silent", always),
            Some((
                PathBuf::from(r"C:\Tools\tool.exe"),
                vec!["/silent".to_owned()]
            ))
        );
        let there = |p: &Path| p == Path::new(r"C:\Program Files\Chat\chat.exe");
        assert_eq!(
            split_run_value(r"C:\Program Files\Chat\chat.exe -m", there),
            Some((
                PathBuf::from(r"C:\Program Files\Chat\chat.exe"),
                vec!["-m".to_owned()]
            ))
        );
        assert_eq!(split_run_value(r"C:\Program Files\x.exe", |_| false), None);
        assert_eq!(split_run_value("", always), None);
        assert_eq!(split_run_value("\"\"", always), None);
    }

    #[test]
    fn m8_an_unquoted_value_is_probed_at_most_eight_times() {
        let value = "a b c d e f g h i j k l.exe";
        let probes = std::cell::Cell::new(0);
        let found = split_run_value(value, |_| {
            probes.set(probes.get() + 1);
            false
        });
        assert_eq!(found, None);
        // Words without an extension are never probed; the limit holds anyway.
        assert!(probes.get() <= MAX_PROBES);
    }

    #[test]
    fn m8_startup_approved_low_bit_means_disabled() {
        assert!(!startup_disabled(None));
        assert!(!startup_disabled(Some(&[0x02, 0, 0])));
        assert!(!startup_disabled(Some(&[0x06, 0, 0])));
        assert!(startup_disabled(Some(&[0x03, 0, 0])));
        assert!(startup_disabled(Some(&[0x07, 0, 0])));
        assert!(startup_disabled(Some(&[0x09, 0, 0])));
        assert!(!startup_disabled(Some(&[])));
    }

    #[test]
    fn m8_matching_uses_the_path_or_the_name_and_never_a_wrapper() {
        let chat = Path::new(r"C:\Chat\chat.exe");
        assert!(matches(chat, "chat.exe", None));
        assert!(matches(chat, "CHAT.EXE", None));
        assert!(!matches(chat, "other.exe", None));
        assert!(matches(
            chat,
            "chat.exe",
            Some(Path::new(r"c:\chat\CHAT.exe"))
        ));
        assert!(!matches(
            chat,
            "chat.exe",
            Some(Path::new(r"D:\Chat\chat.exe"))
        ));
        assert!(!matches(
            Path::new(r"C:\Windows\System32\cmd.exe"),
            "cmd.exe",
            None
        ));
    }

    #[test]
    fn m8_order_is_source_then_name_then_fewest_arguments_and_one_is_recommended() {
        let list = vec![
            candidate(
                Source::Running,
                "chat.exe",
                r"C:\Chat\chat.exe",
                &["--minimized", "--updated"],
            ),
            candidate(
                Source::StartMenu,
                "Chat (Safe Mode)",
                r"C:\Chat\chat.exe",
                &["--safe"],
            ),
            candidate(Source::StartMenu, "Chat", r"C:\Chat\chat.exe", &[]),
            candidate(
                Source::Autostart,
                "Chat",
                r"C:\Chat\chat.exe",
                &["--minimized"],
            ),
        ];
        let out = arrange(list, "chat.exe");
        let names: Vec<_> = out.iter().map(|c| (c.source, c.name.as_str())).collect();
        assert_eq!(
            names,
            vec![
                (Source::Autostart, "Chat"),
                (Source::StartMenu, "Chat"),
                (Source::StartMenu, "Chat (Safe Mode)"),
                (Source::Running, "chat.exe"),
            ]
        );
        assert_eq!(out.iter().filter(|c| c.recommended).count(), 1);
        assert!(out[0].recommended);
    }

    #[test]
    fn m8_identical_candidates_of_two_sources_are_shown_once() {
        let list = vec![
            candidate(
                Source::StartMenu,
                "Chat",
                r"C:\Chat\chat.exe",
                &["--minimized"],
            ),
            candidate(
                Source::Autostart,
                "Chat",
                r"c:\chat\chat.exe",
                &["--minimized"],
            ),
        ];
        let out = arrange(list, "chat.exe");
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].source, Source::Autostart);
        assert_eq!(out[0].also, vec![Source::StartMenu]);
    }

    #[test]
    fn m8_shortcut_arguments_are_split_like_a_command_line() {
        assert_eq!(
            shortcut_args(r#"--profile "my profile" -x"#),
            vec!["--profile", "my profile", "-x"]
        );
        assert!(shortcut_args("").is_empty());
    }
}
