//! The macOS application bundle: `~/Applications/ITSaNAS.app`, or
//! `ITSaNAS-NAME.app` for an instance.
//!
//! The menu-bar item is a `LaunchAgent` that runs a script: nothing of it shows
//! in Launchpad, Spotlight or the Finder's Applications, so a Mac had no
//! program to open (hand report, 2026-12-07). This bundle is that program.
//! Opened, it starts the node's menu-bar item if it is not running and opens
//! Settings, then ends: a second open does the same again rather than finding
//! a running copy that does nothing. It holds no logic: a shell script, an
//! `Info.plist` and the icon.
//!
//! `scripts/tray-autostart.sh` writes the same bundle for `install/macos.sh`;
//! `install/clean.sh` and [`remove`] take it away. A bundle is ours only when
//! its `Info.plist` carries [`BUNDLE_ID`]: anything else at that path is a
//! program of the person's, never replaced or removed.

use std::path::{Path, PathBuf};

use super::Names;
use super::texts::xml_escape;
use crate::error::{CliError, Result};

/// The bundle identifier, and the mark that a bundle is ours.
pub(crate) const BUNDLE_ID: &str = "net.itsanas.app";

/// The icon, as a downloaded binary has no checkout to find it in.
const ICON_PNG: &[u8] = include_bytes!("../../../../../docs/assets/icon.png");

/// `~/Applications`, where an application of this user alone goes: Launchpad
/// and Spotlight list it, and no administrator is asked.
pub(crate) fn applications_dir(user_home: &Path) -> PathBuf {
    user_home.join("Applications")
}

/// A shell single-quoted word: nothing inside is interpreted.
fn sh_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// The bundle's `Info.plist`.
pub(crate) fn info_plist(names: &Names) -> String {
    let (name, id) = names.instance.as_deref().map_or_else(
        || ("ITSaNAS".to_owned(), BUNDLE_ID.to_owned()),
        |instance| {
            (
                format!("ITSaNAS {instance}"),
                format!("{BUNDLE_ID}.{instance}"),
            )
        },
    );
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n<dict>\n\
         \x20 <key>CFBundleIdentifier</key>\n  <string>{id}</string>\n\
         \x20 <key>CFBundleName</key>\n  <string>{name}</string>\n\
         \x20 <key>CFBundleDisplayName</key>\n  <string>{name}</string>\n\
         \x20 <key>CFBundleExecutable</key>\n  <string>ITSaNAS</string>\n\
         \x20 <key>CFBundleIconFile</key>\n  <string>ITSaNAS</string>\n\
         \x20 <key>CFBundlePackageType</key>\n  <string>APPL</string>\n\
         \x20 <key>CFBundleVersion</key>\n  <string>1</string>\n\
         \x20 <key>LSUIElement</key>\n  <true/>\n\
         </dict>\n</plist>\n",
        id = xml_escape(&id),
        name = xml_escape(&name),
    )
}

/// The script the bundle runs: the menu-bar item started if it is not
/// running, Settings opened in the background, and nothing left running here.
///
/// Loaded is not running: after "Quit the icon" launchd keeps the job, so a
/// `bootstrap` alone would start nothing (red team, 2026-12-07); `kickstart`
/// without `-k` starts it and leaves a running one alone.
pub(crate) fn launcher(names: &Names, exe: &Path, menubar_plist: &Path) -> String {
    let instance = names.instance.as_deref().map_or_else(String::new, |name| {
        format!(" --instance {}", sh_quote(name))
    });
    format!(
        "#!/bin/sh\n\
         # ITSaNAS: starts this node's menu-bar item if it is not running, and\n\
         # opens Settings. Written by itsanas setup or scripts/tray-autostart.sh.\n\
         domain=\"gui/$(id -u)\"\n\
         label={label}\n\
         if ! launchctl print \"$domain/$label\" >/dev/null 2>&1; then\n\
         \x20   launchctl bootstrap \"$domain\" {plist} >/dev/null 2>&1\n\
         fi\n\
         launchctl kickstart \"$domain/$label\" >/dev/null 2>&1\n\
         exe={exe}\n\
         [ -n \"${{ITSANAS_BIN:-}}\" ] && exe=$ITSANAS_BIN\n\
         \"$exe\"{instance} settings </dev/null >/dev/null 2>&1 &\n\
         exit 0\n",
        label = sh_quote(&names.menubar_label),
        plist = sh_quote(&menubar_plist.display().to_string()),
        exe = sh_quote(&exe.display().to_string()),
    )
}

/// An `.icns` holding the PNG as its 256-pixel image (`ic08`): the format
/// takes PNG data as it is, so no tool of Apple's is needed to make one.
fn icns(png: &[u8]) -> Vec<u8> {
    let entry = 8 + png.len();
    let total = 8 + entry;
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"icns");
    out.extend_from_slice(&u32::try_from(total).unwrap_or(u32::MAX).to_be_bytes());
    out.extend_from_slice(b"ic08");
    out.extend_from_slice(&u32::try_from(entry).unwrap_or(u32::MAX).to_be_bytes());
    out.extend_from_slice(png);
    out
}

/// Whether the bundle at `app` is ours (or absent): the value of its
/// `CFBundleIdentifier` is [`BUNDLE_ID`] or `BUNDLE_ID.NAME`. The value
/// itself, not the text anywhere in the file: a program of the person's may
/// mention ours in a note or an identifier that starts like it.
fn ours_or_absent(app: &Path) -> bool {
    if !app.exists() {
        return true;
    }
    std::fs::read_to_string(app.join("Contents/Info.plist")).is_ok_and(|plist| is_ours(&plist))
}

fn is_ours(plist: &str) -> bool {
    let value = plist
        .split_once("<key>CFBundleIdentifier</key>")
        .and_then(|(_, rest)| rest.trim_start().strip_prefix("<string>"))
        .and_then(|rest| rest.split_once("</string>"))
        .map(|(value, _)| value);
    value.is_some_and(|id| {
        id == BUNDLE_ID
            || id
                .strip_prefix(BUNDLE_ID)
                .and_then(|rest| rest.strip_prefix('.'))
                .is_some_and(|name| {
                    !name.is_empty()
                        && name
                            .bytes()
                            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
                })
    })
}

fn io(path: &Path) -> impl FnOnce(std::io::Error) -> CliError + '_ {
    move |source| CliError::Io {
        path: path.to_owned(),
        source,
    }
}

/// Write the bundle into `apps`; `None` when a program that is not ours
/// already has its name, which is left as it was.
///
/// Built beside it under a temporary name and renamed in, so Finder never
/// sees half a bundle.
pub(crate) fn write(
    apps: &Path,
    names: &Names,
    exe: &Path,
    menubar_plist: &Path,
) -> Result<Option<PathBuf>> {
    let app = apps.join(&names.mac_app);
    if !ours_or_absent(&app) {
        return Ok(None);
    }
    let pending = apps.join(format!(".{}.new", names.mac_app));
    let _ = std::fs::remove_dir_all(&pending);
    let contents = pending.join("Contents");
    for dir in ["MacOS", "Resources"] {
        let dir = contents.join(dir);
        std::fs::create_dir_all(&dir).map_err(io(&dir))?;
    }
    let plist = contents.join("Info.plist");
    std::fs::write(&plist, info_plist(names)).map_err(io(&plist))?;
    let icon = contents.join("Resources/ITSaNAS.icns");
    std::fs::write(&icon, icns(ICON_PNG)).map_err(io(&icon))?;
    let script = contents.join("MacOS/ITSaNAS");
    std::fs::write(&script, launcher(names, exe, menubar_plist)).map_err(io(&script))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755))
            .map_err(io(&script))?;
    }
    if app.exists() {
        std::fs::remove_dir_all(&app).map_err(io(&app))?;
    }
    std::fs::rename(&pending, &app).map_err(io(&app))?;
    Ok(Some(app))
}

/// Take the bundle away, if it is ours.
pub(crate) fn remove(apps: &Path, names: &Names) -> Result<()> {
    let app = apps.join(&names.mac_app);
    if !app.exists() || !ours_or_absent(&app) {
        return Ok(());
    }
    std::fs::remove_dir_all(&app).map_err(io(&app))
}

/// Bring the bundle up to date, or make it, on a node whose menu-bar item is
/// installed: a Mac set up before the bundle existed gets it at its next
/// update. `None` when nothing changed.
pub(crate) fn refresh(
    apps: &Path,
    names: &Names,
    exe: &Path,
    menubar_plist: &Path,
) -> Option<String> {
    if !menubar_plist.exists() {
        return None;
    }
    let app = apps.join(&names.mac_app);
    let now = launcher(names, exe, menubar_plist);
    let current = std::fs::read_to_string(app.join("Contents/MacOS/ITSaNAS")).ok();
    let plist = std::fs::read_to_string(app.join("Contents/Info.plist")).ok();
    if current.as_deref() == Some(now.as_str()) && plist.as_deref() == Some(&info_plist(names)) {
        return None;
    }
    match write(apps, names, exe, menubar_plist) {
        Ok(Some(app)) => Some(format!(
            "{} written (open it from Launchpad)",
            app.display()
        )),
        Ok(None) => None,
        Err(error) => Some(format!("could not write {}: {error}", app.display())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mac_app_opens_its_own_nodes_menu_bar_item_and_settings() {
        let dir = tempfile::tempdir().expect("temp dir");
        let apps = applications_dir(dir.path());
        let exe = dir.path().join("bin/itsanas");
        for (instance, bundle, label) in [
            (None, "ITSaNAS.app", "net.itsanas.menubar"),
            (Some("b"), "ITSaNAS-b.app", "net.itsanas.menubar.b"),
        ] {
            let names = Names::of(instance);
            let menubar = dir
                .path()
                .join(format!("Library/LaunchAgents/{label}.plist"));
            let app = write(&apps, &names, &exe, &menubar)
                .expect("write")
                .expect("nothing was in the way");
            assert_eq!(app, apps.join(bundle));
            let plist = std::fs::read_to_string(app.join("Contents/Info.plist")).expect("plist");
            assert!(plist.contains("<key>CFBundleExecutable</key>\n  <string>ITSaNAS</string>"));
            assert!(plist.contains(&format!("<string>{BUNDLE_ID}")));
            let icon = std::fs::read(app.join("Contents/Resources/ITSaNAS.icns")).expect("icon");
            assert_eq!(&icon[..4], b"icns");
            assert_eq!(
                u32::from_be_bytes(icon[4..8].try_into().expect("len")) as usize,
                icon.len(),
                "an icns whose length is wrong shows a blank icon"
            );
            let script =
                std::fs::read_to_string(app.join("Contents/MacOS/ITSaNAS")).expect("launcher");
            assert!(script.contains(&format!("label='{label}'")), "{script}");
            assert!(
                script.contains("launchctl kickstart \"$domain/$label\""),
                "a menu-bar item quit from its menu stays loaded and would not start: {script}"
            );
            assert_eq!(
                script.contains("--instance 'b' settings"),
                instance.is_some(),
                "the app of one node opens another node's Settings: {script}"
            );
        }
    }

    /// The launcher, run for real against a `launchctl` and an `itsanas` that
    /// only write down how they were called.
    #[cfg(unix)]
    #[test]
    fn the_mac_app_starts_a_stopped_menu_bar_item_and_opens_settings() {
        let dir = tempfile::tempdir().expect("temp dir");
        let fake = dir.path().join("fake");
        std::fs::create_dir_all(&fake).expect("fake dir");
        let calls = dir.path().join("calls.log");
        stub(
            &fake.join("launchctl"),
            &format!(
                "echo \"launchctl $*\" >> '{}'\n[ \"$1\" = print ] && exit 113\nexit 0\n",
                calls.display()
            ),
        );
        let exe = dir.path().join("it's $(touch pwned)/itsanas");
        std::fs::create_dir_all(exe.parent().expect("parent")).expect("exe dir");
        stub(
            &exe,
            &format!("echo \"itsanas $*\" >> '{}'\n", calls.display()),
        );
        let menubar = dir.path().join("agents/net.itsanas.menubar.b.plist");
        let names = Names::of(Some("b"));
        let app = write(&applications_dir(dir.path()), &names, &exe, &menubar)
            .expect("write")
            .expect("written");
        let status = std::process::Command::new(app.join("Contents/MacOS/ITSaNAS"))
            .current_dir(dir.path())
            .env("PATH", format!("{}:/usr/bin:/bin", fake.display()))
            .env_remove("ITSANAS_BIN")
            .status()
            .expect("run the launcher");
        assert!(status.success());
        let mut said = String::new();
        for _ in 0..50 {
            said = std::fs::read_to_string(&calls).unwrap_or_default();
            if said.contains("itsanas") && said.contains("settings") {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        let uid = String::from_utf8(
            std::process::Command::new("id")
                .arg("-u")
                .output()
                .expect("id")
                .stdout,
        )
        .expect("uid");
        let domain = format!("gui/{}", uid.trim());
        assert!(
            said.contains(&format!(
                "launchctl bootstrap {domain} {}",
                menubar.display()
            )),
            "a stopped menu-bar item was not started: {said}"
        );
        assert!(
            said.contains(&format!(
                "launchctl kickstart {domain}/net.itsanas.menubar.b"
            )),
            "a menu-bar item quit from its menu stays loaded, and was not started again: {said}"
        );
        assert!(
            said.contains("itsanas --instance b settings"),
            "Settings of node b was not opened: {said}"
        );
        assert!(
            !dir.path().join("pwned").exists(),
            "red_team: a program path holding $( ) ran a command"
        );
    }

    #[cfg(unix)]
    fn stub(path: &Path, body: &str) {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::write(path, format!("#!/bin/sh\n{body}")).expect("stub");
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    }

    #[test]
    fn red_team_a_program_of_the_persons_named_itsanas_is_never_replaced_or_removed() {
        let dir = tempfile::tempdir().expect("temp dir");
        let apps = applications_dir(dir.path());
        let theirs = apps.join("ITSaNAS.app/Contents");
        std::fs::create_dir_all(&theirs).expect("their app");
        std::fs::write(
            theirs.join("Info.plist"),
            "<plist><dict><key>CFBundleIdentifier</key><string>com.example.mine</string></dict></plist>",
        )
        .expect("their plist");
        let names = Names::of(None);
        let exe = dir.path().join("itsanas");
        let menubar = dir.path().join("net.itsanas.menubar.plist");
        assert_eq!(write(&apps, &names, &exe, &menubar).expect("write"), None);
        for near in [
            "<key>CFBundleIdentifier</key>\n<string>com.example.mine</string>\n\
             <key>Note</key>\n<string>net.itsanas.app</string>",
            "<key>CFBundleIdentifier</key>\n<string>net.itsanas.application</string>",
        ] {
            assert!(
                !is_ours(near),
                "a program of the person's was taken for ours: {near}"
            );
        }
        assert!(is_ours(&info_plist(&Names::of(Some("b")))));
        std::fs::write(&menubar, "plist").expect("menubar");
        assert_eq!(refresh(&apps, &names, &exe, &menubar), None);
        remove(&apps, &names).expect("remove");
        assert!(
            std::fs::read_to_string(theirs.join("Info.plist"))
                .expect("still there")
                .contains("com.example.mine"),
            "a program that is not ours was replaced or removed"
        );
    }

    #[test]
    fn an_update_gives_a_mac_with_a_menu_bar_item_its_app_and_no_other() {
        let dir = tempfile::tempdir().expect("temp dir");
        let apps = applications_dir(dir.path());
        let names = Names::of(Some("b"));
        let exe = dir.path().join("itsanas");
        let menubar = dir.path().join("net.itsanas.menubar.b.plist");
        assert_eq!(
            refresh(&apps, &names, &exe, &menubar),
            None,
            "a node with no menu-bar item (a server, --no-service) got an app"
        );
        assert!(!apps.join("ITSaNAS-b.app").exists());
        std::fs::write(&menubar, "plist").expect("menubar");
        assert!(refresh(&apps, &names, &exe, &menubar).is_some());
        assert!(apps.join("ITSaNAS-b.app/Contents/MacOS/ITSaNAS").exists());
        assert_eq!(
            refresh(&apps, &names, &exe, &menubar),
            None,
            "an up-to-date app was rewritten at every update"
        );
        let moved = dir.path().join("elsewhere/itsanas");
        assert!(
            refresh(&apps, &names, &moved, &menubar).is_some(),
            "an app naming the old program was kept"
        );
        remove(&apps, &names).expect("remove");
        assert!(!apps.join("ITSaNAS-b.app").exists());
    }
}
