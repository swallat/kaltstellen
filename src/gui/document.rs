//! The configuration file as the main window edits it (WP10, spec M1 to
//! M4). The file stays the source of truth: edits go through `toml_edit`,
//! which keeps the owner's comments and layout; every edit is checked with
//! [`config::parse`] before it is accepted, and a save writes atomically
//! and refuses to overwrite a file that changed on disk meanwhile.

use std::fs;
use std::path::{Path, PathBuf};

use toml_edit::{ArrayOfTables, DocumentMut, Item, Table, value};

use crate::config::{self, Action, Config, NEUTRAL};
use crate::error::{Code, Error};

fn error(reason: impl Into<String>) -> Error {
    Error::new(Code::ConfigWrite, reason)
}

/// One open configuration file.
#[derive(Debug, Clone)]
pub struct Document {
    path: PathBuf,
    doc: DocumentMut,
    /// The file's text when it was read or last saved (`None`: no file).
    on_disk: Option<String>,
    config: Config,
    /// What the configuration rules warn about in the current text; an
    /// edit that adds a warning is refused (it would be ignored, C3).
    warnings: Vec<String>,
    /// The file uses `\r\n`; kept when it is written.
    crlf: bool,
    /// The file starts with a byte order mark; kept when it is written.
    bom: bool,
}

/// `doc` as file text with the given line endings and byte order mark.
fn render(doc: &DocumentMut, crlf: bool, bom: bool) -> String {
    let mut text = doc.to_string();
    if crlf {
        text = text.replace("\r\n", "\n").replace('\n', "\r\n");
    }
    if bom {
        text.insert(0, '\u{feff}');
    }
    text
}

/// Keys that belong to an action (C6); the rest are removed when the action
/// of an entry changes.
fn options_of(action: Action) -> &'static [&'static str] {
    match action {
        Action::Start => &["args", "cwd", "aumid"],
        Action::Stop => &[
            "on_timeout",
            "restart_on_neutral",
            "args",
            "cwd",
            "aumid",
            "confirmed",
        ],
        Action::Suspend => &["trim", "confirmed"],
        Action::Ignore => &[],
    }
}

const ACTION_OPTIONS: &[&str] = &[
    "aumid",
    "args",
    "cwd",
    "on_timeout",
    "restart_on_neutral",
    "trim",
    "confirmed",
];

impl Document {
    /// Reads `path`; a missing file is an empty configuration. A file that
    /// is not valid is refused with the lines `check-config` would print.
    pub fn open(path: &Path) -> Result<Document, Vec<String>> {
        let text = match fs::read_to_string(path) {
            Ok(text) => Some(text),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
            Err(err) => return Err(vec![format!("{}: {err}", path.display())]),
        };
        let mut document = Self::from_text(path, text.as_deref().unwrap_or(""))?;
        document.on_disk = text;
        Ok(document)
    }

    /// For tests: a document over `text` that is not on disk yet.
    pub fn from_text(path: &Path, text: &str) -> Result<Document, Vec<String>> {
        let loaded =
            config::parse(text).map_err(|rejected| config::rejected_lines(path, &rejected))?;
        let bom = text.starts_with('\u{feff}');
        let body = text.strip_prefix('\u{feff}').unwrap_or(text);
        // CRLF only when every line ends so; a file with mixed endings is
        // written with `\n`, the form toml_edit keeps.
        let crlf = body.contains("\r\n") && !body.replace("\r\n", "").contains('\n');
        let doc = body
            .replace("\r\n", "\n")
            .parse::<DocumentMut>()
            .map_err(|e| vec![format!("{}: {e}", path.display())])?;
        Ok(Document {
            path: path.to_owned(),
            doc,
            on_disk: None,
            config: loaded.config,
            warnings: loaded.warnings.iter().map(|w| w.message.clone()).collect(),
            crlf,
            bom,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The validated configuration of the current text.
    pub fn config(&self) -> &Config {
        &self.config
    }

    /// The text as it is written: with the line endings and the byte
    /// order mark of the file as it was read.
    pub fn text(&self) -> String {
        render(&self.doc, self.crlf, self.bom)
    }

    /// Whether the document differs from the file.
    pub fn is_dirty(&self) -> bool {
        self.on_disk.as_deref().unwrap_or("") != self.text()
    }

    /// Applies `change` to a copy and keeps it only if the result is still a
    /// valid configuration (C1 to C8). The error lists every problem.
    fn edit(
        &mut self,
        change: impl FnOnce(&mut DocumentMut) -> Result<(), String>,
    ) -> Result<(), Error> {
        self.edit_with(change, false)
    }

    /// [`edit`](Self::edit); `default_may_yield` accepts the warning that
    /// the default `neutral_hotkey` gives way to a profile (L13), which is
    /// the expected result of taking the key out of the file.
    fn edit_with(
        &mut self,
        change: impl FnOnce(&mut DocumentMut) -> Result<(), String>,
        default_may_yield: bool,
    ) -> Result<(), Error> {
        let mut doc = self.doc.clone();
        change(&mut doc).map_err(error)?;
        let text = doc.to_string();
        match config::parse(&text) {
            Ok(loaded) => {
                let warnings: Vec<String> =
                    loaded.warnings.iter().map(|w| w.message.clone()).collect();
                // A hotkey that steals AltGr, for example, is only warned
                // about and then ignored: saving it would look like success.
                let new: Vec<&String> = warnings
                    .iter()
                    .filter(|w| !self.warnings.contains(w))
                    .filter(|w| {
                        !(default_may_yield && w.starts_with("the default neutral_hotkey "))
                    })
                    .collect();
                if !new.is_empty() {
                    let new: Vec<&str> = new.iter().map(|w| w.as_str()).collect();
                    return Err(error(new.join("; ")));
                }
                self.doc = doc;
                self.config = loaded.config;
                self.warnings = warnings;
                Ok(())
            }
            Err(rejected) => {
                let reasons: Vec<String> =
                    rejected.issues.iter().map(|i| i.message.clone()).collect();
                Err(error(reasons.join("; ")))
            }
        }
    }

    /// H1: a new profile with all `entries` in one edit, so a refused
    /// entry (C1 to C8) leaves no half-made profile behind.
    pub fn add_profile_with(&mut self, name: &str, entries: &[NewEntry]) -> Result<(), Error> {
        let name = checked_name(name)?;
        self.edit(|doc| {
            let mut table = Table::new();
            table.insert("name", value(name.as_str()));
            push_entries(&mut table, entries)?;
            profiles_mut(doc)?.push(table);
            Ok(())
        })
    }

    /// H1: adds `entries` to `profile` in one edit; all or none.
    pub fn add_entries(&mut self, profile: &str, entries: &[NewEntry]) -> Result<(), Error> {
        self.edit(|doc| {
            let table = profile_mut(doc, profile)?;
            push_entries(table, entries)
        })
    }

    pub fn add_profile(&mut self, name: &str) -> Result<(), Error> {
        let name = checked_name(name)?;
        self.edit(|doc| {
            let mut table = Table::new();
            table.insert("name", value(name.as_str()));
            profiles_mut(doc)?.push(table);
            Ok(())
        })
    }

    /// Copies `from` with all its entries; the hotkey is not copied (C5),
    /// nor the triggers and their priority (U4: a program triggers one
    /// profile only).
    pub fn copy_profile(&mut self, from: &str, to: &str) -> Result<(), Error> {
        let to = checked_name(to)?;
        self.edit(|doc| {
            let profiles = profiles_mut(doc)?;
            let index = position(profiles, from)?;
            let mut copy = profiles.get(index).expect("found").clone();
            copy.insert("name", value(to.as_str()));
            copy.remove("hotkey");
            copy.remove("trigger");
            copy.remove("priority");
            copy.remove("watch");
            // Placed at the end of the file, not next to the original: the
            // entries keep the positions of the original's entries
            // otherwise, and would be written under the original. The
            // comments above the original's header stay with it.
            copy.set_position(None);
            copy.decor_mut().clear();
            copy.decor_mut().set_prefix("\n");
            for key in ["app", "service"] {
                if let Some(list) = copy.get_mut(key).and_then(Item::as_array_of_tables_mut) {
                    for item in list.iter_mut() {
                        item.set_position(None);
                    }
                }
            }
            profiles.push(copy);
            Ok(())
        })
    }

    pub fn rename_profile(&mut self, from: &str, to: &str) -> Result<(), Error> {
        let to = checked_name(to)?;
        self.edit(|doc| {
            let profiles = profiles_mut(doc)?;
            let index = position(profiles, from)?;
            let table = profiles.get_mut(index).expect("found");
            // Keeps the comments of the old value.
            set_keep(table, "name", to.as_str());
            Ok(())
        })
    }

    /// Removes the profile. Switching away from it first, if it is active,
    /// is the caller's job (M1).
    pub fn delete_profile(&mut self, name: &str) -> Result<(), Error> {
        self.edit(|doc| {
            let profiles = profiles_mut(doc)?;
            let index = position(profiles, name)?;
            profiles.remove(index);
            if profiles.is_empty() {
                doc.remove("profile");
            }
            Ok(())
        })
    }

    /// Adds an entry; `action` `None` takes `settings.default_action`.
    pub fn add_entry(
        &mut self,
        profile: &str,
        exe: &str,
        path: Option<&Path>,
        action: Option<Action>,
        confirmed: bool,
    ) -> Result<(), Error> {
        self.edit(|doc| {
            let table = profile_mut(doc, profile)?;
            let mut entry = Table::new();
            entry.insert("exe", value(exe));
            if let Some(path) = path {
                entry.insert("path", value(path.to_string_lossy().as_ref()));
            }
            if let Some(action) = action {
                entry.insert("action", value(action_name(action)));
            }
            if confirmed {
                entry.insert("confirmed", value(true));
            }
            apps_mut(table)?.push(entry);
            Ok(())
        })
    }

    /// Moves the entry `from` to place `to` (both 0-based, `to` is clipped
    /// to the end). Comments and spacing stay with their entry.
    pub fn move_entry(&mut self, profile: &str, from: usize, to: usize) -> Result<(), Error> {
        self.edit(|doc| {
            let table = profile_mut(doc, profile)?;
            let apps = apps_mut(table)?;
            let len = apps.len();
            if from >= len {
                return Err(format!("profile \"{profile}\" has no entry {}", from + 1));
            }
            let mut items: Vec<Table> = (0..len).map(|_| apps.remove(0)).collect();
            let item = items.remove(from);
            items.insert(to.min(items.len()), item);
            for mut item in items {
                // Parsed tables keep the place they had in the file and
                // would be written in the old order again.
                item.set_position(None);
                apps.push(item);
            }
            Ok(())
        })
    }

    pub fn remove_entry(&mut self, profile: &str, index: usize) -> Result<(), Error> {
        self.edit(|doc| {
            let table = profile_mut(doc, profile)?;
            let apps = apps_mut(table)?;
            if index >= apps.len() {
                return Err(format!("profile \"{profile}\" has no entry {}", index + 1));
            }
            apps.remove(index);
            if apps.is_empty() {
                table.remove("app");
            }
            Ok(())
        })
    }

    /// M3: changes the action of an entry and drops options the new action
    /// does not take (C6). `confirmed` survives between stop and suspend.
    pub fn set_action(&mut self, profile: &str, index: usize, action: Action) -> Result<(), Error> {
        self.edit(|doc| {
            let table = profile_mut(doc, profile)?;
            let apps = apps_mut(table)?;
            let entry = apps
                .get_mut(index)
                .ok_or_else(|| format!("profile \"{profile}\" has no entry {}", index + 1))?;
            let keep = options_of(action);
            for key in ACTION_OPTIONS {
                if !keep.contains(key) {
                    entry.remove(key);
                }
            }
            if action == Action::Stop
                && !entry
                    .get("restart_on_neutral")
                    .and_then(Item::as_bool)
                    .unwrap_or(false)
            {
                entry.remove("args");
                entry.remove("cwd");
                entry.remove("aumid");
            }
            set_keep(entry, "action", action_name(action));
            Ok(())
        })
    }

    /// Sets `confirmed = true` on an entry (P6, after the user agreed).
    pub fn confirm(&mut self, profile: &str, index: usize) -> Result<(), Error> {
        self.edit(|doc| {
            let table = profile_mut(doc, profile)?;
            let entry = apps_mut(table)?
                .get_mut(index)
                .ok_or_else(|| format!("profile \"{profile}\" has no entry {}", index + 1))?;
            set_keep(entry, "confirmed", true);
            Ok(())
        })
    }

    /// Sets or removes the hotkey of a profile (C5, C7 checked by the
    /// configuration rules).
    pub fn set_hotkey(&mut self, profile: &str, hotkey: Option<&str>) -> Result<(), Error> {
        self.edit(|doc| {
            let table = profile_mut(doc, profile)?;
            match hotkey.map(str::trim).filter(|h| !h.is_empty()) {
                Some(hotkey) => {
                    set_keep(table, "hotkey", hotkey);
                }
                None => {
                    table.remove("hotkey");
                }
            }
            Ok(())
        })
    }

    /// The four keys of `[settings]` (spec M6, owner 2026-11-24): what an
    /// entry does when it names nothing itself. A key that is not there and
    /// would get its default stays out of the file; one that is there is
    /// kept as written when its value does not change. `[settings]` is
    /// created when it is missing.
    pub fn set_defaults(&mut self, defaults: &Defaults) -> Result<(), Error> {
        self.edit(|doc| {
            let existed = doc.contains_key("settings");
            let table = settings_table(doc)?;
            let fresh = config::Settings::default();
            put(
                table,
                "default_action",
                action_name(defaults.default_action),
                action_name(fresh.default_action),
            );
            put(table, "trim", defaults.trim, fresh.trim);
            put(
                table,
                "stop_timeout_s",
                i64::from(defaults.stop_timeout_s),
                i64::from(fresh.stop_timeout_s),
            );
            put(
                table,
                "minimize_before_suspend",
                defaults.minimize_before_suspend,
                fresh.minimize_before_suspend,
            );
            // A section made only for defaults that change nothing is not
            // left behind empty.
            if !existed && table.is_empty() {
                doc.remove("settings");
            }
            Ok(())
        })
    }

    /// L13: whether the file names `neutral_hotkey` itself (else the
    /// built-in default applies).
    pub fn neutral_hotkey_is_written(&self) -> bool {
        self.doc
            .get("settings")
            .and_then(|s| s.get("neutral_hotkey"))
            .is_some()
    }

    /// L13: the emergency hotkey in `[settings]`. `Default` removes the
    /// key (the built-in default applies), `Off` writes `""`, `Key` checks
    /// the key by the configuration rules (C7, a clash with a profile).
    pub fn set_neutral_hotkey(&mut self, choice: &NeutralHotkey) -> Result<(), Error> {
        self.edit_with(
            |doc| {
                let existed = doc.contains_key("settings");
                if matches!(choice, NeutralHotkey::Default) && !existed {
                    return Ok(());
                }
                let table = settings_table(doc)?;
                match choice {
                    NeutralHotkey::Default => {
                        table.remove("neutral_hotkey");
                    }
                    NeutralHotkey::Off => set_keep(table, "neutral_hotkey", ""),
                    NeutralHotkey::Key(key) => set_keep(table, "neutral_hotkey", key.trim()),
                }
                if !existed && table.is_empty() {
                    doc.remove("settings");
                }
                Ok(())
            },
            matches!(choice, NeutralHotkey::Default),
        )
    }

    /// U4: sets the trigger programs and the priority of a profile. An
    /// empty list removes `trigger`, priority `0` (the default) removes
    /// `priority`; unchanged values keep how they are written.
    pub fn set_triggers(
        &mut self,
        profile: &str,
        triggers: &[String],
        priority: i64,
    ) -> Result<(), Error> {
        self.edit(|doc| {
            let table = profile_mut(doc, profile)?;
            let list: Vec<&str> = triggers
                .iter()
                .map(|t| t.trim())
                .filter(|t| !t.is_empty())
                .collect();
            if list.is_empty() {
                table.remove("trigger");
            } else {
                let array: toml_edit::Array = list.into_iter().collect();
                set_keep(table, "trigger", array);
            }
            if priority == 0 {
                table.remove("priority");
            } else {
                set_keep(table, "priority", priority);
            }
            Ok(())
        })
    }

    /// M4e: adds a `[[profile.service]]` entry. `stop` is the default and
    /// is not written. The name and duplicates are checked by the
    /// configuration rules (C10).
    pub fn add_service(
        &mut self,
        profile: &str,
        name: &str,
        action: config::ServiceAction,
    ) -> Result<(), Error> {
        self.edit(|doc| {
            let table = profile_mut(doc, profile)?;
            let mut entry = Table::new();
            entry.insert("name", value(name.trim()));
            if action == config::ServiceAction::Start {
                entry.insert("action", value("start"));
            }
            services_mut(table)?.push(entry);
            Ok(())
        })
    }

    /// M4e: removes the `index`th service entry.
    pub fn remove_service(&mut self, profile: &str, index: usize) -> Result<(), Error> {
        self.edit(|doc| {
            let table = profile_mut(doc, profile)?;
            let list = services_mut(table)?;
            if index >= list.len() {
                return Err(format!(
                    "profile \"{profile}\" has no service {}",
                    index + 1
                ));
            }
            list.remove(index);
            if list.is_empty() {
                table.remove("service");
            }
            Ok(())
        })
    }

    /// M4e: sets the action of the `index`th service entry; `stop` (the
    /// default) removes the key.
    pub fn set_service_action(
        &mut self,
        profile: &str,
        index: usize,
        action: config::ServiceAction,
    ) -> Result<(), Error> {
        self.edit(|doc| {
            let table = profile_mut(doc, profile)?;
            let list = services_mut(table)?;
            let entry = list
                .get_mut(index)
                .ok_or_else(|| format!("profile \"{profile}\" has no service {}", index + 1))?;
            match action {
                config::ServiceAction::Stop => {
                    entry.remove("action");
                }
                config::ServiceAction::Start => set_keep(entry, "action", "start"),
            }
            Ok(())
        })
    }

    /// M4c: sets `watch` of a profile; `false` (the default) removes the key.
    pub fn set_watch(&mut self, profile: &str, on: bool) -> Result<(), Error> {
        self.edit(|doc| {
            let table = profile_mut(doc, profile)?;
            if on {
                set_keep(table, "watch", true);
            } else {
                table.remove("watch");
            }
            Ok(())
        })
    }

    /// Replaces the options of an entry with `edit` (M3, C6). Keys not
    /// touched by the edit keep their comments; options the action does not
    /// take are removed. `trim` is written only when it differs from
    /// `settings.trim`, `on_timeout` only when it is `keep`.
    pub fn update_entry(
        &mut self,
        profile: &str,
        index: usize,
        edit: &EntryEdit,
    ) -> Result<(), Error> {
        let default_trim = self.config.settings.trim;
        self.edit(|doc| {
            let table = profile_mut(doc, profile)?;
            let entry = apps_mut(table)?
                .get_mut(index)
                .ok_or_else(|| format!("profile \"{profile}\" has no entry {}", index + 1))?;
            set_keep(entry, "exe", edit.exe.trim());
            let aumid = edit
                .aumid
                .as_deref()
                .map(str::trim)
                .filter(|a| !a.is_empty());
            set_or_remove(
                entry,
                "path",
                if aumid.is_some() {
                    None
                } else {
                    edit.path.as_deref()
                },
            );
            set_keep(entry, "action", action_name(edit.action));
            // The options the edit asks for; every other one goes.
            let mut wanted: Vec<(&str, toml_edit::Value)> = Vec::new();
            let launch = match edit.action {
                Action::Start => true,
                Action::Stop => edit.restart_on_neutral,
                _ => false,
            };
            if launch && let Some(aumid) = aumid {
                wanted.push(("aumid", aumid.into()));
            } else if launch {
                // `args = []` only for a stop entry: a start entry has no
                // runtime arguments to override.
                let explicit_empty = edit.args_set && edit.action == Action::Stop;
                if !edit.args.is_empty() || explicit_empty {
                    let args: toml_edit::Array = edit.args.iter().map(String::as_str).collect();
                    wanted.push(("args", args.into()));
                }
                if let Some(cwd) = edit.cwd.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
                    wanted.push(("cwd", cwd.into()));
                }
            }
            match edit.action {
                Action::Stop => {
                    if edit.on_timeout == config::OnTimeout::Keep {
                        wanted.push(("on_timeout", "keep".into()));
                    }
                    if edit.restart_on_neutral {
                        wanted.push(("restart_on_neutral", true.into()));
                    }
                }
                Action::Suspend => {
                    if let Some(trim) = edit.trim
                        && trim != default_trim
                    {
                        wanted.push(("trim", trim.into()));
                    }
                }
                Action::Start | Action::Ignore => {}
            }
            if edit.confirmed && matches!(edit.action, Action::Stop | Action::Suspend) {
                wanted.push(("confirmed", true.into()));
            }
            for key in ACTION_OPTIONS {
                match wanted.iter().position(|(k, _)| k == key) {
                    Some(at) => {
                        let (_, new) = wanted.swap_remove(at);
                        set_keep(entry, key, new);
                    }
                    None => {
                        entry.remove(key);
                    }
                }
            }
            Ok(())
        })
    }

    /// Writes the document: validated again, atomically (temporary file,
    /// then rename), and only if the file on disk is still what was read.
    pub fn save(&mut self) -> Result<(), Error> {
        let text = self.text();
        config::parse(&text).map_err(|rejected| error(rejected.to_string()))?;
        let current = match fs::read_to_string(&self.path) {
            Ok(text) => Some(text),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
            Err(err) => return Err(error(format!("{}: {err}", self.path.display()))),
        };
        if current != self.on_disk {
            return Err(error(format!(
                "{} was changed by another program; reload it before saving",
                self.path.display()
            )));
        }
        let dir = self.path.parent().unwrap_or(Path::new("."));
        let tmp = self.path.with_extension("toml.tmp");
        // A change that lands between the read above and the rename below
        // is overwritten; the window of time is a few milliseconds, and the
        // file has no lock that other editors would respect.
        fs::create_dir_all(dir)
            .and_then(|()| fs::write(&tmp, &text))
            .and_then(|()| fs::rename(&tmp, &self.path))
            .map_err(|e| {
                let _ = fs::remove_file(&tmp);
                error(format!("{}: {e}", self.path.display()))
            })?;
        self.on_disk = Some(text);
        Ok(())
    }
}

/// An entry the snapshot dialog (H1) adds: program, optional full path and
/// the action; `confirmed` only for `stop` and `suspend` (C6, P6).
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewEntry {
    pub exe: String,
    #[serde(default)]
    pub path: Option<String>,
    pub action: Action,
    #[serde(default)]
    pub confirmed: bool,
    /// `keep` protects a program with an open dialog or unsaved work (A2);
    /// only written for `stop`.
    #[serde(default)]
    pub on_timeout: Option<config::OnTimeout>,
}

fn push_entries(profile: &mut Table, entries: &[NewEntry]) -> Result<(), String> {
    let apps = apps_mut(profile)?;
    for new in entries {
        let mut entry = Table::new();
        entry.insert("exe", value(new.exe.trim()));
        if let Some(path) = new.path.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
            entry.insert("path", value(path));
        }
        entry.insert("action", value(action_name(new.action)));
        if new.action == Action::Stop && new.on_timeout == Some(config::OnTimeout::Keep) {
            entry.insert("on_timeout", value("keep"));
        }
        if new.confirmed && matches!(new.action, Action::Stop | Action::Suspend) {
            entry.insert("confirmed", value(true));
        }
        apps.push(entry);
    }
    Ok(())
}

/// All options of one entry as the main window edits them.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EntryEdit {
    pub exe: String,
    #[serde(default)]
    pub path: Option<String>,
    pub action: Action,
    #[serde(default)]
    pub args: Vec<String>,
    /// M8: write `args = []` when `args` is empty (restart without
    /// arguments instead of with those of the running process).
    #[serde(default)]
    pub args_set: bool,
    #[serde(default)]
    pub cwd: Option<String>,
    /// M8: the app id of a packaged program; then the entry has no `path`,
    /// `args` or `cwd`.
    #[serde(default)]
    pub aumid: Option<String>,
    #[serde(default = "kill")]
    pub on_timeout: config::OnTimeout,
    #[serde(default)]
    pub restart_on_neutral: bool,
    #[serde(default)]
    pub trim: Option<bool>,
    #[serde(default)]
    pub confirmed: bool,
}

fn kill() -> config::OnTimeout {
    config::OnTimeout::Kill
}

fn set_or_remove(table: &mut Table, key: &str, text: Option<&str>) {
    match text.map(str::trim).filter(|t| !t.is_empty()) {
        Some(text) => set_keep(table, key, text),
        None => {
            table.remove(key);
        }
    }
}

/// Whether two values are equal, ignoring how they are written.
fn same_value(a: &toml_edit::Value, b: &toml_edit::Value) -> bool {
    let plain = |v: &toml_edit::Value| {
        let mut v = v.clone();
        v.decor_mut().clear();
        v.to_string().trim().to_owned()
    };
    match (a, b) {
        (toml_edit::Value::String(a), toml_edit::Value::String(b)) => a.value() == b.value(),
        (toml_edit::Value::Boolean(a), toml_edit::Value::Boolean(b)) => a.value() == b.value(),
        (toml_edit::Value::Array(a), toml_edit::Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b.iter()).all(|(x, y)| same_value(x, y))
        }
        _ => plain(a) == plain(b),
    }
}

/// Sets `key` to `new`. An existing key keeps its place and the comments
/// around it and its value; only the value itself changes.
/// [`set_keep`] unless the key is absent and `value` is the default.
fn put<T: PartialEq + Into<toml_edit::Value>>(table: &mut Table, key: &str, value: T, default: T) {
    if table.contains_key(key) || value != default {
        set_keep(table, key, value);
    }
}

/// The `[settings]` table, created when missing; an inline table becomes a
/// section (the configuration rules accept `settings = { trim = false }`).
fn settings_table(doc: &mut DocumentMut) -> Result<&mut Table, String> {
    let item = doc.entry("settings").or_insert(Item::Table(Table::new()));
    if item.is_inline_table() {
        let inline = std::mem::replace(item, Item::None);
        *item = Item::Table(
            inline
                .into_table()
                .map_err(|_| "\"settings\" is not a table".to_owned())?,
        );
    }
    item.as_table_mut()
        .ok_or_else(|| "\"settings\" is not a table".to_owned())
}

/// L13: what the window sets `neutral_hotkey` to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NeutralHotkey {
    /// No key in the file: the built-in default applies.
    Default,
    /// `""`: no emergency hotkey.
    Off,
    Key(String),
}

/// The defaults of `[settings]` as the main window sets them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Defaults {
    pub default_action: Action,
    pub trim: bool,
    pub stop_timeout_s: u32,
    pub minimize_before_suspend: bool,
}

fn set_keep(table: &mut Table, key: &str, new: impl Into<toml_edit::Value>) {
    let mut new: toml_edit::Value = new.into();
    match table.get_mut(key) {
        Some(item) => {
            if let Some(old) = item.as_value() {
                if same_value(old, &new) {
                    // Exactly as written: quotes, spacing, comments.
                    return;
                }
                *new.decor_mut() = old.decor().clone();
            }
            *item = Item::Value(new);
        }
        None => {
            table.insert(key, Item::Value(new));
        }
    }
}

pub fn action_name(action: Action) -> &'static str {
    match action {
        Action::Start => "start",
        Action::Stop => "stop",
        Action::Suspend => "suspend",
        Action::Ignore => "ignore",
    }
}

fn checked_name(name: &str) -> Result<String, Error> {
    let name = name.trim();
    if name.is_empty() {
        return Err(error("a profile needs a name"));
    }
    if name.eq_ignore_ascii_case(NEUTRAL) {
        return Err(error(
            "\"neutral\" is built in and cannot be used as a name",
        ));
    }
    Ok(name.to_owned())
}

fn profiles_mut(doc: &mut DocumentMut) -> Result<&mut ArrayOfTables, String> {
    let item = doc
        .entry("profile")
        .or_insert(Item::ArrayOfTables(ArrayOfTables::new()));
    item.as_array_of_tables_mut()
        .ok_or_else(|| "\"profile\" is not a list of tables".to_owned())
}

fn position(profiles: &ArrayOfTables, name: &str) -> Result<usize, String> {
    let wanted = name.trim().to_lowercase();
    profiles
        .iter()
        .position(|t| {
            t.get("name")
                .and_then(Item::as_str)
                .is_some_and(|n| n.trim().to_lowercase() == wanted)
        })
        .ok_or_else(|| format!("no profile named \"{name}\""))
}

fn profile_mut<'a>(doc: &'a mut DocumentMut, name: &str) -> Result<&'a mut Table, String> {
    let profiles = profiles_mut(doc)?;
    let index = position(profiles, name)?;
    Ok(profiles.get_mut(index).expect("found"))
}

/// The entries of a profile as a list of tables. An inline list
/// (`app = [{ exe = "a.exe" }, …]`, which the configuration accepts) is
/// turned into the same entries as `[[profile.app]]` tables first, so an
/// edit never loses one.
fn apps_mut(profile: &mut Table) -> Result<&mut ArrayOfTables, String> {
    let item = profile
        .entry("app")
        .or_insert(Item::ArrayOfTables(ArrayOfTables::new()));
    if item.as_array_of_tables().is_none() {
        let empty = item.as_array().is_some_and(toml_edit::Array::is_empty);
        let taken = std::mem::replace(item, Item::None);
        match taken.into_array_of_tables() {
            Ok(tables) => *item = Item::ArrayOfTables(tables),
            Err(_) if empty => *item = Item::ArrayOfTables(ArrayOfTables::new()),
            Err(original) => {
                *item = original;
                return Err("\"app\" of this profile is not a list of entries".to_owned());
            }
        }
    }
    Ok(item.as_array_of_tables_mut().expect("just made"))
}

/// The service entries of a profile as a list of tables (as `apps_mut`).
fn services_mut(profile: &mut Table) -> Result<&mut ArrayOfTables, String> {
    let item = profile
        .entry("service")
        .or_insert(Item::ArrayOfTables(ArrayOfTables::new()));
    if item.as_array_of_tables().is_none() {
        let empty = item.as_array().is_some_and(toml_edit::Array::is_empty);
        let taken = std::mem::replace(item, Item::None);
        match taken.into_array_of_tables() {
            Ok(tables) => *item = Item::ArrayOfTables(tables),
            Err(_) if empty => *item = Item::ArrayOfTables(ArrayOfTables::new()),
            Err(original) => {
                *item = original;
                return Err("\"service\" of this profile is not a list of entries".to_owned());
            }
        }
    }
    Ok(item.as_array_of_tables_mut().expect("just made"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"# My profiles. Keep this comment.
[settings]
stop_timeout_s = 5   # short

[[profile]]
name = "focus"   # the main one
hotkey = "Ctrl+Shift+Alt+F1"

  # browser is heavy
  [[profile.app]]
  exe = "browser.exe"
  action = "suspend"
  trim = false
"#;

    fn doc() -> Document {
        Document::from_text(Path::new("C:\\cfg\\config.toml"), SAMPLE).unwrap()
    }

    fn names(d: &Document) -> Vec<String> {
        d.config().profiles.iter().map(|p| p.name.clone()).collect()
    }

    #[test]
    fn m1_create_copy_rename_delete_keep_comments() {
        let mut d = doc();
        d.add_profile("music").unwrap();
        d.copy_profile("focus", "focus copy").unwrap();
        assert_eq!(names(&d), vec!["focus", "music", "focus copy"]);
        let copy = &d.config().profiles[2];
        assert_eq!(copy.apps.len(), 1);
        assert_eq!(copy.hotkey, None, "the hotkey is not copied (C5)");
        d.rename_profile("MUSIC", "audio").unwrap();
        assert_eq!(names(&d), vec!["focus", "audio", "focus copy"]);
        d.delete_profile("focus copy").unwrap();
        let text = d.text();
        for kept in [
            "# My profiles. Keep this comment.",
            "# short",
            "# the main one",
            "# browser is heavy",
        ] {
            assert!(text.contains(kept), "lost {kept:?}:\n{text}");
        }
        assert!(text.starts_with(SAMPLE.lines().next().unwrap()));
    }

    #[test]
    fn invalid_edits_are_refused_and_change_nothing() {
        let mut d = doc();
        let before = d.text();
        assert!(
            d.add_profile("Focus")
                .unwrap_err()
                .reason
                .to_lowercase()
                .contains("focus"),
            "C1 duplicate"
        );
        assert!(d.add_profile("neutral").is_err());
        assert!(d.add_profile("  ").is_err());
        assert!(d.copy_profile("nope", "x").is_err());
        // C6: a start entry needs a path.
        assert!(d.set_action("focus", 0, Action::Start).is_err());
        // P6: hard-protected programs cannot be added (T9).
        assert!(
            d.add_entry("focus", "csrss.exe", None, None, false)
                .is_err()
        );
        assert_eq!(d.text(), before);
    }

    #[test]
    fn m3_entries_and_actions_follow_c6() {
        let mut d = doc();
        d.add_entry("focus", "chat.exe", None, Some(Action::Stop), false)
            .unwrap();
        d.add_entry(
            "focus",
            "tool.exe",
            Some(Path::new("C:\\tools\\tool.exe")),
            Some(Action::Start),
            false,
        )
        .unwrap();
        // Suspend -> stop: `trim` goes, the entry stays valid.
        d.set_action("focus", 0, Action::Stop).unwrap();
        let apps = &d.config().profiles[0].apps;
        assert_eq!(apps.len(), 3);
        assert!(matches!(apps[0].action, config::AppAction::Stop { .. }));
        assert!(!d.text().contains("trim = false"));
        d.set_action("focus", 0, Action::Ignore).unwrap();
        d.remove_entry("focus", 1).unwrap();
        let apps = &d.config().profiles[0].apps;
        assert_eq!(apps.len(), 2);
        assert_eq!(apps[1].exe, "tool.exe");
        assert!(d.remove_entry("focus", 5).is_err());
    }

    #[test]
    fn m8_args_set_writes_an_empty_args_list_for_a_stop_entry_and_it_round_trips() {
        let text = "[[profile]]\nname = \"chat\"\n\n  [[profile.app]]\n  exe = \"chat.exe\"\n  action = \"stop\"\n";
        let mut d = Document::from_text(Path::new("config.toml"), text).unwrap();
        let mut stop = edit(Action::Stop);
        stop.restart_on_neutral = true;
        stop.args_set = true;
        d.update_entry("chat", 0, &stop).unwrap();
        assert!(d.text().contains("args = []"), "{}", d.text());
        match &d.config().profiles[0].apps[0].action {
            config::AppAction::Stop { args, args_set, .. } => {
                assert!(args.is_empty());
                assert!(*args_set);
            }
            other => panic!("{other:?}"),
        }
        // Without the flag the key is gone again: P5 applies.
        stop.args_set = false;
        d.update_entry("chat", 0, &stop).unwrap();
        assert!(!d.text().contains("args"), "{}", d.text());
        match &d.config().profiles[0].apps[0].action {
            config::AppAction::Stop { args_set, .. } => assert!(!*args_set),
            other => panic!("{other:?}"),
        }
        // A start entry never gets `args = []`.
        let mut start = edit(Action::Start);
        start.path = Some("C:\\chat\\chat.exe".into());
        start.args_set = true;
        d.update_entry("chat", 0, &start).unwrap();
        assert!(!d.text().contains("args"), "{}", d.text());
    }

    #[test]
    fn m8_an_aumid_entry_has_no_path_args_or_cwd_and_round_trips() {
        let text = "[[profile]]\nname = \"chat\"\n\n  [[profile.app]]\n  exe = \"copilot.exe\"\n  action = \"stop\"\n  restart_on_neutral = true\n  path = \"C:\\\\x\\\\copilot.exe\"\n  args = [\"-a\"]\n";
        let mut d = Document::from_text(Path::new("config.toml"), text).unwrap();
        let mut stop = edit(Action::Stop);
        stop.exe = "copilot.exe".into();
        stop.restart_on_neutral = true;
        stop.path = Some("C:\\x\\copilot.exe".into());
        stop.args = vec!["-a".into()];
        stop.aumid = Some("Microsoft.Copilot_8wekyb3d8bbwe!App".into());
        d.update_entry("chat", 0, &stop).unwrap();
        let t = d.text();
        assert!(
            t.contains("aumid = \"Microsoft.Copilot_8wekyb3d8bbwe!App\""),
            "{t}"
        );
        assert!(!t.contains("path") && !t.contains("args"), "{t}");
        let app = &d.config().profiles[0].apps[0];
        assert_eq!(
            app.aumid.as_deref(),
            Some("Microsoft.Copilot_8wekyb3d8bbwe!App")
        );
        assert!(app.path.is_none());
    }

    #[test]
    fn p6_confirmed_is_written_for_warn_list_programs() {
        let mut d = doc();
        d.add_entry("focus", "anydesk.exe", None, None, true)
            .unwrap();
        assert!(d.config().profiles[0].apps[1].confirmed);
        assert!(d.text().contains("confirmed = true"));
    }

    fn edit(action: Action) -> EntryEdit {
        EntryEdit {
            exe: "chat.exe".into(),
            path: None,
            action,
            args: Vec::new(),
            args_set: false,
            cwd: None,
            aumid: None,
            on_timeout: config::OnTimeout::Kill,
            restart_on_neutral: false,
            trim: None,
            confirmed: false,
        }
    }

    #[test]
    fn m3_update_entry_writes_the_options_of_the_action_only() {
        let mut d = doc();
        let stop = EntryEdit {
            on_timeout: config::OnTimeout::Keep,
            restart_on_neutral: true,
            args: vec!["--min".into(), "a b".into()],
            cwd: Some("C:\\chat".into()),
            trim: Some(true),
            ..edit(Action::Stop)
        };
        d.update_entry("focus", 0, &stop).unwrap();
        let app = &d.config().profiles[0].apps[0];
        assert_eq!(
            app.action,
            config::AppAction::Stop {
                on_timeout: config::OnTimeout::Keep,
                restart_on_neutral: true,
                args: vec!["--min".into(), "a b".into()],
                args_set: true,
                cwd: Some(PathBuf::from("C:\\chat")),
            }
        );
        assert!(!d.text().contains("trim"), "trim is not a stop option");
        assert!(
            d.text().contains("# browser is heavy"),
            "comment above stays"
        );
        // Without restart, args and cwd go (C6).
        d.update_entry(
            "focus",
            0,
            &EntryEdit {
                restart_on_neutral: false,
                ..stop.clone()
            },
        )
        .unwrap();
        assert!(!d.text().contains("--min"));
        // Suspend: trim only when it differs from settings.trim (true here).
        d.update_entry(
            "focus",
            0,
            &EntryEdit {
                trim: Some(true),
                ..edit(Action::Suspend)
            },
        )
        .unwrap();
        assert!(!d.text().contains("trim"));
        d.update_entry(
            "focus",
            0,
            &EntryEdit {
                trim: Some(false),
                ..edit(Action::Suspend)
            },
        )
        .unwrap();
        assert!(d.text().contains("trim = false"));
        // Start without path is refused, nothing changes.
        let before = d.text();
        assert!(d.update_entry("focus", 0, &edit(Action::Start)).is_err());
        assert_eq!(d.text(), before);
    }

    #[test]
    fn c5_c7_hotkeys_are_validated() {
        let mut d = doc();
        d.add_profile("music").unwrap();
        assert!(
            d.set_hotkey("music", Some("Ctrl+Shift+Alt+F1")).is_err(),
            "C5 duplicate"
        );
        assert!(
            d.set_hotkey("music", Some("Ctrl+Nope")).is_err(),
            "C7 syntax"
        );
        d.set_hotkey("music", Some("Ctrl+Shift+Alt+F2")).unwrap();
        assert_eq!(
            d.config().profiles[1].hotkey.unwrap().to_string(),
            "Ctrl+Shift+Alt+F2"
        );
        d.set_hotkey("music", None).unwrap();
        assert_eq!(d.config().profiles[1].hotkey, None);
    }

    #[test]
    fn m4c_watch_is_set_and_removed_and_keeps_the_file_otherwise() {
        let mut d = Document::from_text(
            Path::new("c.toml"),
            "# keep\n[[profile]]\nname = \"focus\" # note\n",
        )
        .unwrap();
        d.set_watch("focus", true).unwrap();
        assert!(d.config().profiles[0].watch);
        assert!(d.text().contains("# keep") && d.text().contains("# note"));
        // A copy does not take it.
        d.copy_profile("focus", "second").unwrap();
        assert!(!d.config().profile("second").unwrap().watch);
        d.set_watch("focus", false).unwrap();
        assert!(!d.config().profiles[0].watch);
        assert!(!d.text().contains("watch"));
        assert!(d.set_watch("missing", true).is_err());
    }

    #[test]
    fn u4_triggers_and_priority_are_set_validated_and_removed() {
        let mut d = doc();
        d.set_triggers(
            "focus",
            &[
                "sim.exe".into(),
                r"C:\Games\launcher.exe".into(),
                " ".into(),
            ],
            4,
        )
        .unwrap();
        let focus = &d.config().profiles[0];
        assert_eq!(focus.priority, 4);
        let texts: Vec<String> = focus.triggers.iter().map(|t| t.text()).collect();
        assert_eq!(texts, ["sim.exe", r"C:\Games\launcher.exe"]);
        let text = d.text();
        assert!(text.contains("# the main one"), "{text}");
        // Before the entries, after the keys that were there.
        let at = |key: &str| text.find(key).unwrap();
        assert!(at("hotkey") < at("trigger") && at("trigger") < at("[[profile.app]]"));

        // The rules of the configuration apply (U4: frozen by itself).
        let before = d.text();
        let err = d
            .set_triggers("focus", &["browser.exe".into()], 0)
            .unwrap_err();
        assert!(err.reason.contains("freezes"), "{err}");
        assert!(d.set_triggers("focus", &["sub\\x.exe".into()], 0).is_err());
        assert!(d.set_triggers("focus", &[], 1 << 40).is_err());
        assert_eq!(d.text(), before, "refused edits change nothing");
        // Unchanged values keep how they are written.
        d.set_triggers(
            "focus",
            &["sim.exe".into(), r"C:\Games\launcher.exe".into()],
            4,
        )
        .unwrap();
        assert_eq!(d.text(), before);

        // A copy does not take the triggers: a program triggers one
        // profile only.
        d.copy_profile("focus", "copy").unwrap();
        assert!(d.config().profiles[1].triggers.is_empty());
        assert_eq!(d.config().profiles[1].priority, 0);

        // An empty list and priority 0 remove the keys.
        d.set_triggers("focus", &[], 0).unwrap();
        assert!(!d.text().contains("trigger") && !d.text().contains("priority"));
    }

    #[test]
    fn save_is_atomic_and_refuses_a_file_changed_meanwhile() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("config.toml");
        let mut d = Document::open(&file).unwrap();
        assert!(d.config().profiles.is_empty(), "no file: empty");
        d.add_profile("focus").unwrap();
        assert!(d.is_dirty());
        d.save().unwrap();
        assert!(!d.is_dirty());
        assert!(!dir.path().join("config.toml.tmp").exists());
        let reread = Document::open(&file).unwrap();
        assert_eq!(names(&reread), vec!["focus"]);

        fs::write(&file, "[[profile]]\nname = \"other\"\n").unwrap();
        d.add_profile("music").unwrap();
        let err = d.save().unwrap_err();
        assert!(
            err.reason.contains("changed by another program"),
            "{}",
            err.reason
        );
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            "[[profile]]\nname = \"other\"\n"
        );

        fs::write(&file, "typo = 1\n").unwrap();
        assert!(
            Document::open(&file).is_err(),
            "an invalid file is not opened"
        );
    }

    const TWO: &str = r#"# about focus
[[profile]]
name = "focus"

  [[profile.app]]
  exe = "browser.exe"
  action = "suspend"

[[profile]]
name = "music"

  [[profile.app]]
  exe = "player.exe"
"#;

    #[test]
    fn m1_copy_of_a_profile_that_is_not_the_last() {
        let mut d = Document::from_text(Path::new("config.toml"), TWO).unwrap();
        d.copy_profile("focus", "focus 2").unwrap();
        let profiles = &d.config().profiles;
        let apps =
            |n: usize| -> Vec<&str> { profiles[n].apps.iter().map(|a| a.exe.as_str()).collect() };
        assert_eq!(names(&d), ["focus", "music", "focus 2"]);
        assert_eq!(apps(0), ["browser.exe"]);
        assert_eq!(apps(1), ["player.exe"]);
        assert_eq!(apps(2), ["browser.exe"], "{}", d.text());
        // The comment above the original stays there only.
        assert_eq!(d.text().matches("# about focus").count(), 1);
        assert!(
            d.text().trim_end().ends_with("action = \"suspend\""),
            "{}",
            d.text()
        );
    }

    #[test]
    fn m3_an_inline_list_of_entries_is_kept_when_edited() {
        let inline = "[[profile]]\nname = \"focus\"\napp = [ { exe = \"a.exe\" }, { exe = \"b.exe\", action = \"stop\" } ]\n\n[[profile]]\nname = \"music\"\n";
        let mut d = Document::from_text(Path::new("config.toml"), inline).unwrap();
        d.add_entry("focus", "c.exe", None, None, false).unwrap();
        let exes: Vec<&str> = d.config().profiles[0]
            .apps
            .iter()
            .map(|a| a.exe.as_str())
            .collect();
        assert_eq!(exes, ["a.exe", "b.exe", "c.exe"], "{}", d.text());
        assert!(d.config().profiles[1].apps.is_empty());
        d.set_action("focus", 1, Action::Suspend).unwrap();
        assert_eq!(names(&d), ["focus", "music"]);
    }

    #[test]
    fn m3_an_edit_keeps_the_comments_of_the_keys_it_does_not_change() {
        let text = "[[profile]]\nname = \"chat\"   # work chat\nhotkey = \"Ctrl+Shift+Alt+F2\" # the second\n\n  [[profile.app]]\n  # why it is here\n  exe = \"chat.exe\" # the chat\n  action = \"stop\" # why stop\n  # often hangs\n  on_timeout = \"keep\" # it hangs often\n";
        let mut d = Document::from_text(Path::new("config.toml"), text).unwrap();
        let unchanged = EntryEdit {
            exe: "chat.exe".into(),
            path: None,
            action: Action::Stop,
            args: Vec::new(),
            args_set: false,
            cwd: None,
            aumid: None,
            on_timeout: config::OnTimeout::Keep,
            restart_on_neutral: false,
            trim: None,
            confirmed: false,
        };
        d.update_entry("chat", 0, &unchanged).unwrap();
        assert_eq!(d.text(), text);
        d.set_hotkey("chat", Some("Ctrl+Shift+Alt+F3")).unwrap();
        d.set_action("chat", 0, Action::Stop).unwrap();
        d.rename_profile("chat", "talk").unwrap();
        for kept in [
            "# work chat",
            "# the second",
            "# why it is here",
            "# the chat",
            "# why stop",
            "# often hangs",
            "# it hangs often",
        ] {
            assert!(d.text().contains(kept), "{kept} lost:\n{}", d.text());
        }
    }

    #[test]
    fn m1_an_edit_that_would_only_be_warned_about_is_refused() {
        let mut d = doc();
        let err = d.set_hotkey("focus", Some("Ctrl+Alt+A")).unwrap_err();
        assert!(err.reason.contains("AltGr"), "{err}");
        assert_eq!(
            d.config().profiles[0]
                .hotkey
                .as_ref()
                .map(ToString::to_string),
            Some("Ctrl+Shift+Alt+F1".to_owned())
        );
    }

    #[test]
    fn move_entry_keeps_the_entry_and_its_comments() {
        let mut d = doc();
        d.add_entry("focus", "b.exe", None, None, false).unwrap();
        d.add_entry("focus", "c.exe", None, None, false).unwrap();
        let exes = |d: &Document| -> Vec<String> {
            d.config().profiles[0]
                .apps
                .iter()
                .map(|a| a.exe.clone())
                .collect()
        };
        let before = exes(&d);
        let last = before.len() - 1;
        d.move_entry("focus", last, 0).unwrap();
        let after = exes(&d);
        assert_eq!(after[0], before[last]);
        assert_eq!(&after[1..], &before[..last]);
        d.move_entry("focus", 0, 99).unwrap();
        assert_eq!(exes(&d), before);
        assert!(d.move_entry("focus", 99, 0).is_err());
    }

    #[test]
    fn move_entry_reorders_entries_read_from_the_file() {
        let text = "[[profile]]\nname = \"a\"\n\n[[profile.app]]\nexe = \"one.exe\" # first\n\n[[profile.app]]\nexe = \"two.exe\"\n\n[[profile.app]]\nexe = \"three.exe\"\n\n[[profile]]\nname = \"b\"\n\n[[profile.app]]\nexe = \"other.exe\"\n";
        let mut d = Document::from_text(Path::new("C:\\cfg\\c.toml"), text).unwrap();
        d.move_entry("a", 2, 0).unwrap();
        let written = d.doc.to_string();
        let again = Document::from_text(Path::new("C:\\cfg\\c.toml"), &written).unwrap();
        let exes = |d: &Document, p: usize| -> Vec<String> {
            d.config().profiles[p]
                .apps
                .iter()
                .map(|a| a.exe.clone())
                .collect()
        };
        assert_eq!(exes(&d, 0), ["three.exe", "one.exe", "two.exe"]);
        assert_eq!(
            exes(&again, 0),
            ["three.exe", "one.exe", "two.exe"],
            "{written}"
        );
        assert_eq!(exes(&again, 1), ["other.exe"], "{written}");
        assert!(written.contains("exe = \"one.exe\" # first"));
    }

    #[test]
    fn l13_set_neutral_hotkey_writes_off_and_default_and_checks_clashes() {
        let mut d = doc();
        let key = |d: &Document| d.config().settings.neutral_hotkey.map(|h| h.to_string());
        assert!(!d.neutral_hotkey_is_written());
        assert_eq!(key(&d).as_deref(), Some("Ctrl+Shift+Alt+F11"));
        d.set_neutral_hotkey(&NeutralHotkey::Key(" Win+F9 ".into()))
            .unwrap();
        assert!(d.neutral_hotkey_is_written());
        assert_eq!(key(&d).as_deref(), Some("Win+F9"));
        d.set_neutral_hotkey(&NeutralHotkey::Off).unwrap();
        assert_eq!(key(&d), None);
        assert!(d.doc.to_string().contains("neutral_hotkey = \"\""));
        // Refused: broken syntax, and a key that a profile uses.
        assert!(
            d.set_neutral_hotkey(&NeutralHotkey::Key("Ctrl+Nope".into()))
                .is_err()
        );
        assert!(
            d.set_neutral_hotkey(&NeutralHotkey::Key("Ctrl+Shift+Alt+F1".into()))
                .is_err()
        );
        assert_eq!(key(&d), None, "a refused edit changes nothing");
        d.set_neutral_hotkey(&NeutralHotkey::Default).unwrap();
        assert!(!d.neutral_hotkey_is_written());
        assert_eq!(key(&d).as_deref(), Some("Ctrl+Shift+Alt+F11"));
        // Taking the key out gives the default back even when a profile uses
        // it: the default yields, the file stays valid.
        let mut taken = Document::from_text(
            Path::new("C:\\cfg\\c.toml"),
            "[settings]\nneutral_hotkey = \"\"\n[[profile]]\nname = \"a\"\nhotkey = \"Ctrl+Shift+Alt+F11\"\n",
        )
        .unwrap();
        taken.set_neutral_hotkey(&NeutralHotkey::Default).unwrap();
        assert!(!taken.neutral_hotkey_is_written());
        assert_eq!(key(&taken), None);
        // The default on a file without `[settings]` adds nothing.
        let mut bare =
            Document::from_text(Path::new("C:\\cfg\\c.toml"), "[[profile]]\nname = \"a\"\n")
                .unwrap();
        bare.set_neutral_hotkey(&NeutralHotkey::Default).unwrap();
        assert!(!bare.doc.to_string().contains("[settings]"));
    }

    #[test]
    fn m6_set_defaults_keeps_what_is_written_and_adds_only_what_differs() {
        let mut d = doc();
        // The sample has `stop_timeout_s = 5   # short`; nothing else.
        let same = Defaults {
            default_action: Action::Suspend,
            trim: true,
            stop_timeout_s: 5,
            minimize_before_suspend: true,
        };
        d.set_defaults(&same).unwrap();
        assert!(d.doc.to_string().contains("stop_timeout_s = 5   # short"));
        let text = d.doc.to_string();
        let settings = text.split("[[profile]]").next().unwrap();
        assert!(!settings.contains("trim"), "default stays out: {settings}");

        let changed = Defaults {
            default_action: Action::Stop,
            trim: false,
            stop_timeout_s: 12,
            minimize_before_suspend: false,
        };
        d.set_defaults(&changed).unwrap();
        let text = d.doc.to_string();
        let settings = text.split("[[profile]]").next().unwrap();
        assert!(settings.contains("stop_timeout_s = 12   # short"), "{text}");
        assert!(settings.contains("default_action = \"stop\""), "{text}");
        assert!(settings.contains("trim = false"), "{text}");
        assert!(
            settings.contains("minimize_before_suspend = false"),
            "{text}"
        );
        let settings = &d.config().settings;
        assert_eq!(settings.default_action, Action::Stop);
        assert_eq!(settings.stop_timeout_s, 12);
        assert!(!settings.trim && !settings.minimize_before_suspend);
        assert!(text.starts_with("# My profiles. Keep this comment."));
    }

    #[test]
    fn m6_set_defaults_creates_the_section_and_refuses_start() {
        let mut d = Document::from_text(Path::new("C:\\cfg\\config.toml"), "").unwrap();
        let mut defaults = Defaults {
            default_action: Action::Suspend,
            trim: true,
            stop_timeout_s: 8,
            minimize_before_suspend: true,
        };
        d.set_defaults(&defaults).unwrap();
        assert!(!d.doc.to_string().contains("trim"), "nothing differs");
        defaults.stop_timeout_s = 20;
        d.set_defaults(&defaults).unwrap();
        assert_eq!(d.config().settings.stop_timeout_s, 20);
        defaults.default_action = Action::Start;
        let err = d.set_defaults(&defaults).unwrap_err();
        assert!(err.reason.contains("default_action"), "{err}");
        assert_eq!(
            d.config().settings.stop_timeout_s,
            20,
            "refused edit leaves it"
        );
    }

    #[test]
    fn m6_set_defaults_turns_an_inline_settings_table_into_a_section() {
        let mut d = Document::from_text(
            Path::new("C:\\cfg\\config.toml"),
            "settings = { trim = false }\n",
        )
        .unwrap();
        let defaults = Defaults {
            default_action: Action::Ignore,
            trim: false,
            stop_timeout_s: 8,
            minimize_before_suspend: true,
        };
        d.set_defaults(&defaults).unwrap();
        assert_eq!(d.config().settings.default_action, Action::Ignore);
        assert!(!d.config().settings.trim);
    }

    #[test]
    fn save_keeps_line_endings_and_byte_order_mark() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("config.toml");
        let text = "\u{feff}# notes\r\n[[profile]]\r\nname = \"focus\"\r\n";
        fs::write(&file, text).unwrap();
        let mut d = Document::open(&file).unwrap();
        assert!(!d.is_dirty(), "unchanged right after reading");
        d.add_profile("music").unwrap();
        d.save().unwrap();
        let saved = fs::read_to_string(&file).unwrap();
        assert!(saved.starts_with('\u{feff}'), "{saved:?}");
        assert!(!saved.replace("\r\n", "").contains('\n'), "{saved:?}");
        assert!(saved.contains("name = \"music\"\r\n"), "{saved:?}");
        assert!(Document::open(&file).is_ok());
    }

    #[test]
    fn m4e_services_are_added_changed_and_removed() {
        let mut d = doc();
        d.add_service("focus", " Spooler ", config::ServiceAction::Stop)
            .unwrap();
        d.add_service("focus", "Fax", config::ServiceAction::Start)
            .unwrap();
        let list = &d.config().profiles[0].services;
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].name, "Spooler");
        assert_eq!(list[1].action, config::ServiceAction::Start);
        assert!(!d.text().contains("action = \"stop\""), "{}", d.text());
        d.set_service_action("focus", 0, config::ServiceAction::Start)
            .unwrap();
        d.set_service_action("focus", 1, config::ServiceAction::Stop)
            .unwrap();
        let list = &d.config().profiles[0].services;
        assert_eq!(list[0].action, config::ServiceAction::Start);
        assert_eq!(list[1].action, config::ServiceAction::Stop);
        // Refused: duplicate, never-list, bad name, out of range; nothing changes.
        let before = d.text();
        assert!(
            d.add_service("focus", "spooler", config::ServiceAction::Stop)
                .is_err()
        );
        assert!(
            d.add_service("focus", "kaltstellen-helper", config::ServiceAction::Stop)
                .is_err()
        );
        assert!(
            d.add_service("focus", "a\\b", config::ServiceAction::Stop)
                .is_err()
        );
        assert!(d.remove_service("focus", 5).is_err());
        assert!(
            d.set_service_action("focus", 5, config::ServiceAction::Start)
                .is_err()
        );
        assert!(
            d.add_service("nope", "X", config::ServiceAction::Stop)
                .is_err()
        );
        assert_eq!(d.text(), before);
        d.remove_service("focus", 0).unwrap();
        d.remove_service("focus", 0).unwrap();
        assert!(d.config().profiles[0].services.is_empty());
        assert!(!d.text().contains("service"), "{}", d.text());
    }

    #[test]
    fn m4e_a_copy_of_a_profile_keeps_its_services_under_the_copy() {
        let mut d = doc();
        d.add_service("focus", "Spooler", config::ServiceAction::Stop)
            .unwrap();
        d.add_profile("other").unwrap();
        d.copy_profile("focus", "twin").unwrap();
        let profiles = &d.config().profiles;
        let twin = profiles.iter().find(|p| p.name == "twin").unwrap();
        assert_eq!(twin.services.len(), 1, "{}", d.text());
        let other = profiles.iter().find(|p| p.name == "other").unwrap();
        assert!(other.services.is_empty(), "{}", d.text());
    }

    #[test]
    fn m4e_an_inline_list_of_services_is_kept_when_edited() {
        let text = "[[profile]]\nname = \"a\"\nservice = [{ name = \"Spooler\" }]\n";
        let mut d = Document::from_text(Path::new("C:\\cfg\\config.toml"), text).unwrap();
        d.add_service("a", "Fax", config::ServiceAction::Start)
            .unwrap();
        let list = &d.config().profiles[0].services;
        assert_eq!(list.len(), 2, "{}", d.text());
        assert_eq!(list[0].name, "Spooler");
        d.remove_service("a", 0).unwrap();
        assert_eq!(d.config().profiles[0].services[0].name, "Fax");
    }
}
