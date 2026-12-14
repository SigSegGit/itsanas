//! Bringing what surrounds an installed program up to date: the Windows
//! wrapper, its scheduled task and the tray icon are files of the version that
//! wrote them, and replacing the program replaces none of them.

use std::path::Path;

use super::{
    Platform, TRAY_ICO, TRAY_PS1, run_powershell, windows_task_refresh_script, windows_wrapper,
};

/// Rewrite `path` with `text` when it exists and says something else;
/// `true` when it was rewritten. A missing file is a node `setup` never
/// installed as a service here, and is not created.
fn refresh_file(path: &Path, text: &[u8]) -> std::io::Result<bool> {
    match std::fs::read(path) {
        Ok(old) if old == text => Ok(false),
        Ok(_) => std::fs::write(path, text).map(|()| true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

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
        if installed && let Some(said) = service.refresh_windows_wrapper() {
            println!("itsanas: {said}");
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
    use super::super::Names;
    use super::*;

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
