//! Bringing what surrounds an installed program up to date: the Windows
//! wrapper, its scheduled task and the tray icon are files of the version that
//! wrote them, and replacing the program replaces none of them.

use std::path::{Path, PathBuf};
use std::time::Duration;

use super::{
    MENUBAR_JS, Platform, TRAY_ICO, TRAY_PS1, TRAY_PY, run_powershell, tool,
    windows_task_refresh_script, windows_wrapper,
};

/// Rewrite `path` with `text` when it exists and says something else;
/// `true` when it was rewritten. A missing file is a node `setup` never
/// installed as a service here, and is not created.
fn refresh_file(path: &Path, text: &[u8]) -> std::io::Result<bool> {
    match std::fs::read(path) {
        Ok(old) if old == text => Ok(false),
        Ok(_) => {
            // Whole or not at all: half a wrapper starts nothing at any logon.
            let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else {
                return Err(std::io::ErrorKind::InvalidInput.into());
            };
            let as_it_was = std::fs::metadata(path)?.permissions();
            itsanas_store::whole::replace(dir, &name.to_string_lossy(), text)?;
            std::fs::set_permissions(path, as_it_was)?;
            Ok(true)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

/// What `pgrep` looks for: a page or an update the menu bar may have started.
const MENU_BAR_WORK: &str = "itsanas( .*)? (settings|update)( |$)";

impl Platform {
    /// At a daemon's start, what surrounds it: the wrapper, the task and the
    /// tray are files of the version that wrote them, and a program that
    /// replaced itself left them all behind (2026-12-13: four accounts ran
    /// 0.1.28 under a November task, with a time limit and no way back). Only
    /// for the installed program: one run from anywhere else is not theirs.
    pub(crate) fn refresh_around(home: &Path) {
        let Some(service) = Self::of_home(home) else {
            return;
        };
        let bin_dir = service.paths.bin_dir(service.os);
        let installed = std::env::current_exe()
            .and_then(|exe| exe.canonicalize())
            .ok()
            .zip(bin_dir.canonicalize().ok())
            .is_some_and(|(exe, bin)| exe.parent() == Some(bin.as_path()));
        if !installed {
            return;
        }
        if let Some(said) = service.refresh_windows_wrapper() {
            println!("itsanas: {said}");
        }
        if let Some(said) = std::env::current_exe()
            .ok()
            .and_then(|exe| service.refresh_mac_app(&exe))
        {
            println!("itsanas: {said}");
        }
        if service.refresh_icon_script() {
            println!("itsanas: the icon by the clock is brought up to date");
            service.restart_menu_bar();
        }
    }

    /// Where the menu-bar item's or the Linux tray's script may be: beside the
    /// program (`setup`), or in the share directory (`tray-autostart.sh`).
    fn icon_scripts(&self) -> Option<([PathBuf; 2], &'static str)> {
        let (name, text) = match self.os {
            "macos" => ("itsanas-menubar.js", MENUBAR_JS),
            "linux" => ("itsanas-tray.py", TRAY_PY),
            _ => return None,
        };
        let share = self.paths.user_home.join(".local/share/itsanas");
        let places = [self.paths.bin_dir(self.os), share].map(|dir| dir.join(name));
        Some((places, text))
    }

    /// The icon of a Mac or a Linux desktop, of the version running: an
    /// update replaced the program alone, and the menu stayed as the version
    /// first installed had it. Whether a file changed; none is created.
    fn refresh_icon_script(&self) -> bool {
        self.icon_scripts().is_some_and(|(places, text)| {
            let changed =
                places.map(|place| refresh_file(&place, text.as_bytes()).unwrap_or(false));
            changed.contains(&true)
        })
    }

    /// Start the menu-bar item again on its new script. launchd ends what an
    /// item started along with it, so not while an update or a Settings page
    /// opened from it is at work; at the next login otherwise. The Linux and
    /// Windows icons see to it themselves.
    fn restart_menu_bar(&self) {
        if self.os != "macos" {
            return;
        }
        for _ in 0..24 * 60 {
            std::thread::sleep(Duration::from_secs(60));
            if tool("pgrep", &["-f", MENU_BAR_WORK]).is_err() {
                break;
            }
        }
        if let Ok(domain) = Self::gui_domain() {
            let item = format!("{domain}/{}", self.names.menubar_label);
            let _ = tool("launchctl", &["kickstart", "-k", &item]);
        }
    }

    pub(crate) fn refresh_windows_wrapper(&self) -> Option<String> {
        if self.os != "windows" {
            return None;
        }
        let wrapper = self
            .paths
            .state_dir(self.os)
            .join(format!("run-daemon{}.ps1", self.names.suffix));
        let said = match refresh_file(&wrapper, windows_wrapper(&self.names).as_bytes()) {
            Ok(true) => Some(format!(
                "wrapper {} brought up to date (used from the next logon)",
                wrapper.display()
            )),
            Ok(false) => None,
            Err(error) => Some(format!("could not update {}: {error}", wrapper.display())),
        };
        if !wrapper.exists() {
            return said;
        }
        let bin_dir = self.paths.bin_dir(self.os);
        let tray = [
            ("itsanas-tray.ps1", TRAY_PS1.as_bytes()),
            ("itsanas.ico", TRAY_ICO),
        ]
        .into_iter()
        .filter(|(name, bytes)| refresh_file(&bin_dir.join(name), bytes).unwrap_or(false))
        .count();
        let said = match (said, tray) {
            (said, 0) => said,
            (None, _) => Some("tray icon brought up to date (used from the next logon)".to_owned()),
            (Some(said), _) => Some(format!("{said}; tray icon too")),
        };
        // The task too: one registered before it lost its time limit and
        // gained its repetition keeps the old settings until re-registered.
        let task = match run_powershell(&windows_task_refresh_script(&self.names, &wrapper)) {
            Ok(out) if out.contains("re-registered") => Some(format!(
                "task {} registered again (no time limit, back within five minutes if killed)",
                self.names.task
            )),
            Ok(_) => None,
            Err(error) => Some(format!(
                "could not register task {} again: {error}",
                self.names.task
            )),
        };
        match (said, task) {
            (Some(said), Some(task)) => Some(format!("{said}; {task}")),
            (said, task) => said.or(task),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Names, Paths};
    use super::*;

    /// The daemon of a new version brings the icon's script with it, wherever
    /// the installer had put it, and gives none to a machine without an icon.
    /// Sabotage: look beside the program only.
    #[test]
    fn red_team_an_update_brings_the_icon_of_a_mac_and_of_linux_too() {
        for (os, name) in [
            ("macos", "itsanas-menubar.js"),
            ("linux", "itsanas-tray.py"),
        ] {
            let dir = tempfile::tempdir().expect("temp dir");
            let service = Platform {
                os,
                names: Names::of(None),
                paths: Paths {
                    user_home: dir.path().to_owned(),
                    local_app_data: None,
                    prefix: None,
                },
                home: dir.path().join(".itsanas"),
            };
            assert!(!service.refresh_icon_script(), "{os}: an icon was made");
            for place in [".local/bin", ".local/share/itsanas"] {
                let script = dir.path().join(place).join(name);
                std::fs::create_dir_all(script.parent().expect("dir")).expect("dir");
                std::fs::write(&script, "the icon of 0.1.24").expect("old");
                assert!(service.refresh_icon_script(), "{os}: {place} left behind");
                let now = std::fs::read_to_string(&script).expect("script");
                assert!(now.contains("update"), "{os}: {place}");
                assert!(!service.refresh_icon_script(), "written at every start");
            }
        }
    }

    #[test]
    fn an_update_brings_an_old_wrapper_up_to_date_and_creates_none() {
        let dir = tempfile::tempdir().expect("temp dir");
        let wrapper = dir.path().join("run-daemon-test.ps1");
        let now = windows_wrapper(&Names::of(Some("test")));
        assert!(
            !refresh_file(&wrapper, now.as_bytes()).expect("refresh"),
            "a node with no wrapper reported one rewritten"
        );
        assert!(
            !wrapper.exists(),
            "a wrapper was created for a node setup never installed as a service"
        );
        std::fs::write(&wrapper, "& itsanas.exe daemon *>&1 | Out-File daemon.log").expect("old");
        assert!(refresh_file(&wrapper, now.as_bytes()).expect("refresh"));
        assert_eq!(
            std::fs::read_to_string(&wrapper).expect("read"),
            now,
            "an old wrapper survived the update: its daemon logs NativeCommandError blocks \
             and waits a failure pause on every requested restart"
        );
        assert!(
            !refresh_file(&wrapper, now.as_bytes()).expect("refresh"),
            "an up-to-date wrapper was rewritten at every update"
        );
    }
}
