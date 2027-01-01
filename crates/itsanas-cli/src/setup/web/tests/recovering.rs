//! An account restored from the setup page with its passphrase and, once it
//! has a verified address, the code mailed there.

use itsanas_coord::mail::Mail;

use super::*;
use crate::coordinator;
use crate::testing::{coordinator_keys, member, with_mail};

fn code_in(mail: &Mail) -> String {
    let at = mail.text.find("code is ").expect("a code") + "code is ".len();
    mail.text[at..at + 8].to_owned()
}

/// Run the page's setup with `form` to its end.
fn run_to_the_end(page: &Page, form: &str) -> Phase {
    let started = page.api("POST", "/api/run", form);
    assert_eq!(started.status, 202, "{}", started.body);
    ended(page)
}

/// How what runs on the page ends.
fn ended(page: &Page) -> Phase {
    let end = Instant::now() + Duration::from_secs(120);
    loop {
        let phase = super::super::lock(&page.ctx.run).phase;
        if phase != Phase::Running {
            return phase;
        }
        assert!(Instant::now() < end, "the setup never ends");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A phone, whose page is the only place to type anything: the code is mailed
/// at its button, without it the passphrase opens nothing, and with it the
/// account is there. The form names another network and the phone does not
/// follow it, for the code or for the account. Sabotages: do not pass the
/// code on; ask, or restore from, the coordinator the form names.
#[test]
fn red_team_a_phone_recovers_an_account_with_the_code_mailed_to_it_on_its_own_network() {
    with_mail(|at, mails| {
        let dir = tempfile::tempdir().expect("tempdir");
        let (first, _) = member(&dir.path().join("nas"), at, "camille", None, None);
        coordinator::set_escrow(&first, Some(PASSPHRASE), &first.secrets).expect("escrow");
        coordinator::bind_email(&first, Some("me@mail.example")).expect("bind");
        let mailed = || mails.recv_timeout(Duration::from_secs(10)).expect("a mail");
        coordinator::confirm_email(&first, &code_in(&mailed())).expect("confirm");

        let home = dir.path().join("phone");
        let only = (
            at.to_string(),
            Some(coordinator_keys().device_id().to_hex()),
        );
        let page = Page::start_with(&home, dir.path(), Mode::Setup, &Seen::default(), |b| {
            b.features = Features::PHONE;
            b.phone = true;
            b.fixed_coordinator = Some(only);
        });
        let elsewhere = "127.0.0.1%3A1";
        let join = format!("account=join&username=camille&pledge=0&recover_from={elsewhere}");
        assert_eq!(run_to_the_end(&page, &join), Phase::Failed);
        assert!(
            !crate::node::Node::exists(&home),
            "the passphrase alone restored an account whose address asks for a code"
        );

        let asked = format!("username=camille&coordinator={elsewhere}");
        let answer = page.api("POST", "/api/recovery-code", &asked);
        assert_eq!(answer.status, 200, "{}", answer.body);
        let code = code_in(&mailed());
        run_to_the_end(&page, &format!("{join}&mailed_code=+{code}+"));
        let node = crate::node::Node::open(&home, PASSPHRASE).expect("the account is not here");
        assert_eq!(node.store.owner(), first.store.owner());
        assert_eq!(node.config.coordinator, Some(at.to_string()));
    });
}

/// A machine with no screen joins with the account's name and its passphrase,
/// which needs a recovery copy: until 0.1.39 a page could use one and no page
/// could keep one. Kept from Settings beside a daemon that holds the store,
/// then taken back; a mistyped passphrase does neither. Sabotages: say it is
/// kept and send nothing; take back what was not proven.
#[test]
fn red_team_a_recovery_copy_is_kept_and_taken_back_only_by_who_has_the_passphrase() {
    with_mail(|at, _| {
        let dir = tempfile::tempdir().expect("tempdir");
        let home = dir.path().join("laptop");
        // Held open to the end, as a daemon does.
        let (first, _) = member(&home, at, "camille", None, None);
        crate::node::Node::change_passphrase(&home, crate::testing::PASSPHRASE, PASSPHRASE)
            .expect("the passphrase the page's person types");
        let pinned = coordinator::parse_device(&coordinator_keys().device_id().to_hex());
        let opens = || {
            let pinned = Some(pinned.as_ref().copied().expect("device"));
            let sealed = coordinator::fetch_container(&at.to_string(), pinned, "camille", "");
            coordinator::open_container(&sealed.expect("an answer"), PASSPHRASE).is_ok()
        };
        let page = Page::start(&home, dir.path(), Mode::Settings, &Seen::default());
        let job = |route: &str| {
            assert_eq!(page.api("POST", route, "").status, 202);
            ended(&page)
        };
        assert!(!opens(), "a copy nobody asked for");
        let kept = job("/api/recovery-copy");
        let said = page.api("GET", "/api/state", "").body;
        assert_eq!(kept, Phase::Done, "{said}");
        assert!(opens(), "said to be kept, and nothing opens");

        for route in ["/api/recovery-copy-off", "/api/recovery-copy"] {
            let (state, _) =
                native_windows::mistaken_job(&home, dir.path(), route, &Seen::default());
            assert!(state.contains("\"phase\":\"failed\""), "{route}: {state}");
            assert!(
                opens(),
                "{route}: somebody without the passphrase changed it"
            );
        }
        assert_eq!(job("/api/recovery-copy-off"), Phase::Done);
        assert!(!opens(), "said to be removed, and it still opens");
        drop(first);
    });
}

/// A code asked for a name with no account, or one with no address, is
/// answered as any other: the page is no way to learn who has an address.
#[test]
fn red_team_the_page_says_the_same_of_a_code_whoever_it_is_asked_for() {
    with_mail(|at, mails| {
        let dir = tempfile::tempdir().expect("tempdir");
        let _camille = member(&dir.path().join("nas"), at, "camille", None, None);
        let home = dir.path().join("node");
        let page = Page::start(&home, dir.path(), Mode::Setup, &Seen::default());
        let ask = |name: &str, at: &str| {
            let form = format!("username={name}&coordinator={at}");
            page.api("POST", "/api/recovery-code", &form)
        };
        let there = at.to_string().replace(':', "%3A");
        let (known, unknown) = (ask("camille", &there), ask("nobody", &there));
        assert_eq!((known.status, &known.body), (200, &unknown.body));
        assert!(known.body.contains("If this account has"), "{}", known.body);
        assert!(mails.try_recv().is_err(), "a mail to nobody");
        assert_eq!(ask("", &there).status, 400);
        assert_eq!(ask("camille", "").status, 400);
        assert_eq!(ask("camille", "127.0.0.1%3A1").status, 502, "said as sent");
    });
}
