//! The two protection tiers of spec P6. The lists are data shipped with the
//! tool; they are not user-extendable in version 1.

/// Never touched, whatever the configuration says (A6): core Windows
/// processes, the shell, console hosts, error reporting, the desktop window
/// manager. Freezing one of these hangs the session or the machine.
const HARD: &[&str] = &[
    "system idle process",
    "system",
    "secure system",
    "registry",
    "memory compression",
    "smss.exe",
    "csrss.exe",
    "wininit.exe",
    "winlogon.exe",
    "services.exe",
    "lsass.exe",
    "lsaiso.exe",
    "svchost.exe",
    "fontdrvhost.exe",
    "dwm.exe",
    "userinit.exe",
    "logonui.exe",
    "lockapp.exe",
    "explorer.exe",
    "sihost.exe",
    "taskhostw.exe",
    "ctfmon.exe",
    "dllhost.exe",
    "runtimebroker.exe",
    "applicationframehost.exe",
    "shellexperiencehost.exe",
    "startmenuexperiencehost.exe",
    "searchhost.exe",
    "textinputhost.exe",
    "conhost.exe",
    "openconsole.exe",
    "werfault.exe",
    "werfaultsecure.exe",
    "wermgr.exe",
];

/// Allowed only after explicit confirmation (command line: `--force`).
const WARN: &[(&str, WarnCategory)] = &[
    ("mstsc.exe", WarnCategory::RemoteAccess),
    ("teamviewer.exe", WarnCategory::RemoteAccess),
    ("teamviewer_service.exe", WarnCategory::RemoteAccess),
    ("anydesk.exe", WarnCategory::RemoteAccess),
    ("rustdesk.exe", WarnCategory::RemoteAccess),
    ("parsecd.exe", WarnCategory::RemoteAccess),
    ("sshd.exe", WarnCategory::RemoteAccess),
    ("nvcontainer.exe", WarnCategory::GraphicsDriver),
    ("nvdisplay.container.exe", WarnCategory::GraphicsDriver),
    ("radeonsoftware.exe", WarnCategory::GraphicsDriver),
    ("amdrsserv.exe", WarnCategory::GraphicsDriver),
    ("atiesrxx.exe", WarnCategory::GraphicsDriver),
    ("igfxem.exe", WarnCategory::GraphicsDriver),
    ("codemeter.exe", WarnCategory::LicenceService),
    ("codemetercc.exe", WarnCategory::LicenceService),
    ("hasplms.exe", WarnCategory::LicenceService),
    ("lmgrd.exe", WarnCategory::LicenceService),
    ("msmpeng.exe", WarnCategory::Security),
    ("nissrv.exe", WarnCategory::Security),
    ("securityhealthservice.exe", WarnCategory::Security),
    ("securityhealthsystray.exe", WarnCategory::Security),
    ("smartscreen.exe", WarnCategory::Security),
    ("devenv.exe", WarnCategory::DeveloperTool),
    ("code.exe", WarnCategory::DeveloperTool),
    ("windowsterminal.exe", WarnCategory::DeveloperTool),
    ("wezterm-gui.exe", WarnCategory::DeveloperTool),
    ("cmd.exe", WarnCategory::DeveloperTool),
    ("powershell.exe", WarnCategory::DeveloperTool),
    ("pwsh.exe", WarnCategory::DeveloperTool),
    ("bash.exe", WarnCategory::DeveloperTool),
    ("wsl.exe", WarnCategory::DeveloperTool),
    ("wslhost.exe", WarnCategory::DeveloperTool),
    ("vmmem", WarnCategory::DeveloperTool),
    ("vmmemwsl", WarnCategory::DeveloperTool),
];

/// P10: programs known (or suspected) to hold a global low-level keyboard
/// or mouse hook. Freezing one makes every input event wait for the hook
/// timeout. Only Microsoft Copilot is confirmed by a measurement (its child
/// `copilotapphost.exe` holds the hook); the other names are guesses and a
/// starting point. The owner adds names with `input_hook_programs`.
const INPUT_HOOK: &[&str] = &[
    "copilotapp.exe",
    "copilotapphost.exe",
    "powertoys.exe",
    "powertoys.keyboardmanager.exe",
    "powertoys.keyboardmanagerengine.exe",
    "powertoys.mousewithoutborders.exe",
    "autohotkey.exe",
    "autohotkey32.exe",
    "autohotkey64.exe",
    "autohotkeyu32.exe",
    "autohotkeyu64.exe",
    "lghub.exe",
    "lghub_agent.exe",
    "lghub_updater.exe",
    "lcore.exe",
    "setpoint.exe",
    "razer synapse 3.exe",
    "razer synapse service.exe",
    "razercentral.exe",
    "razercentralservice.exe",
    "rzsynapse.exe",
    "steelseriesgg.exe",
    "steelseriesengine3.exe",
    "corsair.service.exe",
    "icue.exe",
    "x-mouse button control.exe",
    "xmousebuttoncontrol.exe",
    "joytokey.exe",
];

/// Lower-case name with `.exe` added when it has no extension.
fn normalize(exe: &str) -> String {
    let name = exe.trim().to_lowercase();
    if name.contains('.') {
        name
    } else {
        format!("{name}.exe")
    }
}

/// P10: the first of `names` that is on the shipped list or in the owner's
/// `extra` names, ignoring case. A program is checked as a tree: its own
/// name and the names of all its processes (the hook can sit in a child with
/// another name). The result is a suspicion, not proof of a hook.
pub fn input_hook_owner<'a, S: AsRef<str>>(
    names: impl IntoIterator<Item = &'a str>,
    extra: &[S],
) -> Option<String> {
    let extra: Vec<String> = extra.iter().map(|e| normalize(e.as_ref())).collect();
    names.into_iter().find_map(|name| {
        let name = normalize(name);
        (INPUT_HOOK.contains(&name.as_str()) || extra.contains(&name)).then_some(name)
    })
}

/// Whether the shipped list names this executable (P10).
pub fn is_input_hook(exe: &str) -> bool {
    input_hook_owner([exe], &[] as &[&str]).is_some()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WarnCategory {
    RemoteAccess,
    GraphicsDriver,
    LicenceService,
    Security,
    DeveloperTool,
}

impl WarnCategory {
    pub fn description(self) -> &'static str {
        match self {
            WarnCategory::RemoteAccess => "remote-access tool",
            WarnCategory::GraphicsDriver => "graphics driver component",
            WarnCategory::LicenceService => "licence service",
            WarnCategory::Security => "security software",
            WarnCategory::DeveloperTool => "developer tool or shell",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Protection {
    None,
    Warn(WarnCategory),
    Hard,
}

/// Protection tier of an executable name. Ignores case; a name without
/// extension is also tried with `.exe`.
pub fn of(exe: &str) -> Protection {
    let name = exe.trim().to_lowercase();
    let with_exe = format!("{name}.exe");
    let is = |entry: &str| entry == name || (!name.contains('.') && entry == with_exe);
    if HARD.iter().any(|entry| is(entry)) {
        Protection::Hard
    } else if let Some((_, category)) = WARN.iter().find(|(entry, _)| is(entry)) {
        Protection::Warn(*category)
    } else {
        Protection::None
    }
}

pub fn is_hard_protected(exe: &str) -> bool {
    of(exe) == Protection::Hard
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiers() {
        assert_eq!(of("Explorer.EXE"), Protection::Hard);
        assert_eq!(of("csrss"), Protection::Hard);
        assert_eq!(of("System"), Protection::Hard);
        assert_eq!(of("conhost.exe"), Protection::Hard);
        assert_eq!(of("WerFault.exe"), Protection::Hard);
        assert_eq!(of("anydesk"), Protection::Warn(WarnCategory::RemoteAccess));
        assert_eq!(of("browser.exe"), Protection::None);
        // "system.exe" is not the kernel pseudo-process.
        assert_eq!(of("system.exe"), Protection::None);
    }

    #[test]
    fn p10_input_hook_names_and_tree() {
        assert!(is_input_hook("CopilotApp.EXE"));
        assert!(is_input_hook("copilotapphost"));
        assert!(!is_input_hook("browser.exe"));
        let none: &[&str] = &[];
        // The hook sits in a child under another name.
        assert_eq!(
            input_hook_owner(["browser.exe", "CopilotAppHost.exe"], none).as_deref(),
            Some("copilotapphost.exe")
        );
        // The owner's own names, with or without extension.
        assert_eq!(
            input_hook_owner(["MyTool.exe"], &["mytool"]).as_deref(),
            Some("mytool.exe")
        );
        assert_eq!(input_hook_owner(["other.exe"], &["mytool"]), None);
    }

    #[test]
    fn input_hook_list_is_lower_case_and_not_protected() {
        for entry in INPUT_HOOK {
            assert_eq!(*entry, entry.to_lowercase());
            assert_eq!(of(entry), Protection::None, "{entry}");
        }
    }

    #[test]
    fn lists_are_lower_case_and_disjoint() {
        for entry in HARD {
            assert_eq!(*entry, entry.to_lowercase());
            assert!(!WARN.iter().any(|(warn, _)| warn == entry), "{entry}");
        }
        for (entry, _) in WARN {
            assert_eq!(*entry, entry.to_lowercase());
        }
    }
}
