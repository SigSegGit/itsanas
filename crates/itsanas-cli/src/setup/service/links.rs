//! An invitation's link, `itsanas://join#...`, opened by a click in a message
//! or on a web page: the system is told that this program opens it, and it
//! shows the page on that invitation. The page asks before anything is done.
//!
//! Anybody can write such a link, and any web page can open it. So the system
//! gives it as the one word after `--`, whatever quotes it holds, and nothing
//! but an invitation is taken.

use std::path::Path;

use super::{Platform, ps_quote, run_powershell, texts, tool, write_file};
use crate::error::{CliError, Result};

/// An invitation is under 500 letters.
const LONGEST: usize = 4096;

/// Where Windows keeps what opens which link, for this person alone.
const CLASSES: &str = r"HKCU:\Software\Classes\itsanas";

/// The Linux entry of the links, which no list of programs shows.
const ENTRY: &str = "itsanas-link.desktop";

/// `itsanas open-link -- LINK`.
pub(crate) fn open(home: &Path, instance: Option<&str>, link: String, here: bool) -> Result<()> {
    let start = itsanas_node::invited::text::LINK;
    let ours = link
        .get(..start.len())
        .is_some_and(|word| word.eq_ignore_ascii_case(start));
    if !ours || link.len() > LONGEST {
        return Err(CliError::Usage(
            "that link is no invitation to ITSaNAS".to_owned(),
        ));
    }
    if cfg!(windows) && !here {
        // A browser gives this program a console window: another, without one,
        // stays while the page is open.
        let mut command =
            crate::setup::web::this_program().map_err(crate::error::io_at(Path::new("itsanas")))?;
        return command
            .args(["open-link", "--here", "--", &link])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map(drop)
            .map_err(crate::error::io_at(Path::new("itsanas")));
    }
    if crate::node::Node::exists(home) {
        crate::setup::web::settings(home, instance, None, Some(link))
    } else {
        crate::setup::command(home, instance, false, None, None, Some(link))
    }
}

/// The PowerShell that has `exe` open the links under `classes`; it writes
/// nothing when it does already.
fn windows_script(classes: &str, exe: &Path) -> String {
    let command = format!("\"{}\" open-link -- \"%1\"", exe.display());
    format!(
        "$key = {key}; $open = \"$key\\shell\\open\\command\"; $command = {command}\n\
         $now = Get-Item -LiteralPath $open -ErrorAction SilentlyContinue\n\
         if (-not $now -or $now.GetValue('') -ne $command) {{\n\
         New-Item -Path $open -Force | Out-Null\n\
         Set-Item -LiteralPath $key -Value 'URL:ITSaNAS'\n\
         Set-ItemProperty -LiteralPath $key -Name 'URL Protocol' -Value ''\n\
         Set-Item -LiteralPath $open -Value $command }}",
        key = ps_quote(classes),
        command = ps_quote(&command),
    )
}

/// The Linux entry that has `exe` open the links.
fn entry(exe: &Path) -> String {
    let exe = texts::desktop_quote(&exe.display().to_string()).replace('%', "%%");
    format!(
        "[Desktop Entry]\nType=Application\nName=ITSaNAS\n\
         Comment=Opens an invitation to ITSaNAS\nExec={exe} open-link -- %u\n\
         Terminal=false\nNoDisplay=true\nMimeType=x-scheme-handler/itsanas;\n"
    )
}

impl Platform {
    /// Have `exe` open the invitations' links. Best effort: without it, an
    /// invitation is pasted in the page.
    pub(super) fn open_links(&self, exe: &Path) {
        match self.os {
            "windows" => {
                let _ = run_powershell(&windows_script(CLASSES, exe));
            }
            "linux" => {
                let dir = self.paths.user_home.join(".local/share/applications");
                let (path, text) = (dir.join(ENTRY), entry(exe));
                if std::fs::read_to_string(&path).is_ok_and(|now| now == text)
                    || write_file(&path, &text).is_err()
                {
                    return;
                }
                let dir = dir.display().to_string();
                let _ = tool("update-desktop-database", &[&dir]);
                let _ = tool("xdg-mime", &["default", ENTRY, "x-scheme-handler/itsanas"]);
            }
            _ => {}
        }
    }

    /// The last node of this person leaves the machine: so do the links.
    pub(super) fn forget_links(&self) {
        let nodes = itsanas_node::config::node_homes(&self.paths.user_home);
        if nodes.iter().any(|(_, home)| *home != self.home) {
            return;
        }
        if self.os == "windows" {
            let _ = run_powershell(&format!(
                "Remove-Item -Recurse -ErrorAction SilentlyContinue -LiteralPath {}",
                ps_quote(CLASSES)
            ));
        } else {
            let dir = self.paths.user_home.join(".local/share/applications");
            let _ = std::fs::remove_file(dir.join(ENTRY));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A page anybody wrote gives the link: quotes in it are more words after
    /// `--`, never an option nor another command, and the program takes one.
    /// Sabotage: leave `--` out.
    #[test]
    fn red_team_a_link_gives_the_program_no_other_order() {
        use clap::Parser as _;
        let read = |words: &[&str]| {
            let line = ["itsanas", "open-link", "--"].iter().chain(words);
            crate::cli::Cli::try_parse_from(line).is_ok()
        };
        assert!(read(&["itsanas://join#ABC"]));
        assert!(!read(&["itsanas://join#ABC", "--home", "elsewhere"]));
        assert!(!read(&["itsanas://join#ABC", "signout"]));
        for exe in ["C:\\Program Files\\it's\\itsanas.exe", "/home/x/it$anas"] {
            let exe = Path::new(exe);
            assert!(windows_script(CLASSES, exe).contains(" open-link -- \"%1\""));
            assert!(entry(exe).contains(" open-link -- %u\n"));
        }
        assert!(entry(Path::new("/a%u/b")).contains("\"/a%%u/b\""));
    }

    /// Nothing but an invitation opens a page, however it begins.
    /// Sabotage: open whatever is given.
    #[test]
    fn red_team_a_link_that_is_no_invitation_opens_nothing() {
        let dir = tempfile::tempdir().expect("tempdir");
        for link in [
            "https://example.org/#join",
            "itsanas://pay#AB",
            "itsanas://jo\u{e9}n#A",
            "",
        ] {
            let said = open(dir.path(), None, link.to_owned(), true).expect_err(link);
            assert!(said.to_string().contains("no invitation"), "{said}");
        }
        let long = format!("itsanas://join#{}", "A".repeat(LONGEST));
        open(dir.path(), None, long, true).expect_err("too long");
    }

    /// Windows has the link opened by the program where it is now, with its
    /// quotes, and one moved is found again. Sabotage: write it once only.
    #[cfg(windows)]
    #[test]
    fn windows_opens_the_links_with_the_program_where_it_is_now() {
        let key = format!(r"HKCU:\Software\itsanas-test-{}", std::process::id());
        let read = format!(
            "(Get-Item -LiteralPath {}).GetValue('')",
            ps_quote(&format!(r"{key}\shell\open\command"))
        );
        let after = |exe: &str| {
            let write = windows_script(&key, Path::new(exe));
            run_powershell(&format!("{write}\n{read}")).expect("written")
        };
        let one = after(r"C:\it's here\itsanas.exe");
        let two = after(r"C:\elsewhere\itsanas.exe");
        let gone = format!("Remove-Item -Recurse -LiteralPath {}", ps_quote(&key));
        run_powershell(&gone).expect("the test's own key");
        assert_eq!(
            one.trim(),
            r#""C:\it's here\itsanas.exe" open-link -- "%1""#
        );
        assert_eq!(
            two.trim(),
            r#""C:\elsewhere\itsanas.exe" open-link -- "%1""#
        );
    }
}
