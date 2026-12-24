//! Starting this node's service on a Mac.

use std::time::Duration;

use super::launchd_disabled;

/// How many seconds launchd is given to end the job it was told to unload: it
/// kills one that has not stopped after twenty.
const UNLOADS_IN: u32 = 30;

/// How many times a refused start is asked again, a second apart.
const TRIES: u32 = 5;

/// Load and start `label` from `plist`, on what `launchctl` answers.
///
/// `bootout` returns before the job is gone, and a `bootstrap` meanwhile fails
/// with "5: Input/output error": an update left a Mac stopped (2026-12-24). So
/// the job is waited for, and a refusal asked again. A service turned off at
/// login is refused the same way: turned on for the start, then off again.
pub(super) fn start(
    (domain, label, plist): (&str, &str, &str),
    launchctl: &mut dyn FnMut(&[&str]) -> Result<String, String>,
    pause: &mut dyn FnMut(Duration),
) -> Result<(), String> {
    let job = format!("{domain}/{label}");
    let second = Duration::from_secs(1);
    let _ = launchctl(&["bootout", &job]);
    for _ in 0..UNLOADS_IN {
        if launchctl(&["print", &job]).is_err() {
            break;
        }
        pause(second);
    }
    let off = launchctl(&["print-disabled", domain])
        .is_ok_and(|listing| launchd_disabled(&listing, label));
    if off {
        launchctl(&["enable", &job])?;
    }
    let mut went = launchctl(&["bootstrap", domain, plist]);
    for _ in 1..TRIES {
        if went.is_ok() {
            break;
        }
        pause(second);
        went = launchctl(&["bootstrap", domain, plist]);
    }
    if off {
        let _ = launchctl(&["disable", &job]);
    }
    went.map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A launchd whose job takes `leaving` more looks to go once told to, and
    /// refuses every start until then, or while the job is turned off.
    #[derive(Debug, Default)]
    struct Mac {
        loaded: bool,
        leaving: u32,
        refusals: u32,
        disabled: bool,
        waited: u32,
    }

    impl Mac {
        fn answer(&mut self, args: &[&str]) -> Result<String, String> {
            let refused = || Err("Bootstrap failed: 5: Input/output error".to_owned());
            match args[0] {
                "print" if self.loaded => Ok("state = running".to_owned()),
                "print" => Err("could not find service".to_owned()),
                "print-disabled" => Ok(format!(
                    "\"net.itsanas.x\" => {}",
                    if self.disabled { "disabled" } else { "enabled" }
                )),
                "enable" | "disable" => {
                    self.disabled = args[0] == "disable";
                    Ok(String::new())
                }
                "bootstrap" if self.loaded || self.disabled => refused(),
                "bootstrap" if self.refusals > 0 => {
                    self.refusals -= 1;
                    refused()
                }
                "bootstrap" => {
                    self.loaded = true;
                    Ok(String::new())
                }
                _ => Ok(String::new()),
            }
        }

        fn second(&mut self) {
            self.waited += 1;
            if self.waited == self.leaving {
                self.loaded = false;
            }
        }
    }

    fn started(mac: Mac) -> (Result<(), String>, Mac) {
        let mac = std::cell::RefCell::new(mac);
        let went = start(
            ("gui/501", "net.itsanas.x", "/x.plist"),
            &mut |args| mac.borrow_mut().answer(args),
            &mut |_| mac.borrow_mut().second(),
        );
        (went, mac.into_inner())
    }

    /// Sabotage: do not wait for the job to be gone.
    #[test]
    fn red_team_a_mac_s_service_is_started_once_the_one_before_is_gone() {
        let (went, mac) = started(Mac {
            loaded: true,
            leaving: 20,
            ..Mac::default()
        });
        assert_eq!(went, Ok(()), "an update leaves the Mac stopped");
        assert!(mac.loaded);

        let (went, _) = started(Mac {
            refusals: 2,
            ..Mac::default()
        });
        assert_eq!(went, Ok(()), "one refusal and the Mac stays stopped");

        let (went, mac) = started(Mac {
            refusals: 99,
            ..Mac::default()
        });
        assert!(went.is_err_and(|why| why.contains("Input/output")));
        assert!(mac.waited < 60, "a refusal that lasts is said");
    }

    /// Sabotage: leave the service off, or turned on for good.
    #[test]
    fn a_service_turned_off_at_login_starts_when_asked_and_stays_off_at_login() {
        let (went, mac) = started(Mac {
            disabled: true,
            ..Mac::default()
        });
        assert_eq!(went, Ok(()));
        assert!(mac.loaded && mac.disabled);
    }

    /// The real launchd, and a job that takes three seconds to end: started
    /// again while it runs, it runs.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_real_job_slow_to_end_is_started_again() {
        let mut launchctl = |args: &[&str]| super::super::tool("launchctl", args);
        let uid = super::super::tool("id", &["-u"]).expect("id");
        let gui = format!("gui/{}", uid.trim());
        // A session with no screen has only the other one.
        let domain = if launchctl(&["print", &gui]).is_ok() {
            gui
        } else {
            format!("user/{}", uid.trim())
        };
        let label = format!("net.itsanas.test.{}", std::process::id());
        let dir = tempfile::tempdir().expect("tempdir");
        let plist = dir.path().join(format!("{label}.plist"));
        let text = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\"><dict>\
             <key>Label</key><string>{label}</string><key>RunAtLoad</key><true/>\
             <key>ProgramArguments</key><array><string>/bin/sh</string><string>-c</string>\
             <string>trap 'sleep 3; exit 0' TERM; while :; do sleep 1; done</string></array>\
             </dict></plist>\n"
        );
        std::fs::write(&plist, text).expect("plist");
        let plist = plist.display().to_string();
        let mut pause = std::thread::sleep;
        let first = start((&domain, &label, &plist), &mut launchctl, &mut pause);
        // Long enough for the shell to have set its trap.
        pause(Duration::from_secs(1));
        let again = start((&domain, &label, &plist), &mut launchctl, &mut pause);
        // Loaded is not running yet: launchd starts the program a moment later.
        let mut there = launchctl(&["print", &format!("{domain}/{label}")]);
        for _ in 0..UNLOADS_IN {
            if matches!(&there, Ok(said) if said.contains("state = running")) {
                break;
            }
            pause(Duration::from_secs(1));
            there = launchctl(&["print", &format!("{domain}/{label}")]);
        }
        let _ = launchctl(&["bootout", &format!("{domain}/{label}")]);
        assert_eq!((first, again), (Ok(()), Ok(())));
        assert!(
            matches!(&there, Ok(said) if said.contains("state = running")),
            "{there:?}"
        );
    }
}
