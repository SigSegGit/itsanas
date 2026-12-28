//! The passphrase rule, a refused passphrase asked again, and "I forgot my
//! passphrase".

use super::*;

/// A passphrase outside the rule is refused as soon as it is typed, with the
/// numbers, ahead of anything else that could be said of it, and nothing is
/// written. A short one with a line break is the case that tells the two checks
/// apart: both refuse it, and only one says how long a passphrase may be.
/// Sabotage: drop `check_new_passphrase` from `new_passphrase`.
#[test]
fn red_team_setup_refuses_a_new_passphrase_outside_the_rule_before_anything_is_written() {
    let dir = tempfile::tempdir().expect("tempdir");
    let home = dir.path().join("node");
    let (mut person, _) = Scripted::new(false);
    person.passphrase = "ab\ncd";
    let mut wanted = answers(dir.path());
    wanted.service = true;
    let (events, failed) = run(&home, wanted, &mut person);
    assert_eq!(failed, Some(Step::Account), "{events:#?}");
    assert!(
        !keystore(&home).exists(),
        "a refused passphrase sealed keys"
    );
    let text = said(&home, &events);
    assert!(
        text.contains('6') && text.contains("128"),
        "the person is not told the rule: {text}"
    );
}

/// A person whose new passphrase is refused is asked again, with the reason,
/// instead of losing a long setup at its end. Three refusals stop it.
/// Sabotage: one attempt only; drop the `AskingAgain` event.
struct Answers3(RefCell<Vec<&'static str>>);

impl SecretPrompt for Answers3 {
    fn show_and_confirm(&mut self, _: &str, _: [usize; 3]) -> Result<Option<Vec<Secret>>> {
        Ok(None)
    }
    fn new_passphrase(&mut self) -> Result<Secret> {
        let next = self.0.borrow_mut().remove(0);
        Ok(Zeroizing::new(next.to_owned()))
    }
    fn passphrase(&mut self, _: &str) -> Result<Secret> {
        Ok(Zeroizing::new(PASSPHRASE.to_owned()))
    }
    fn recovery_phrase(&mut self) -> Result<Secret> {
        Ok(Zeroizing::new(String::new()))
    }
    fn where_asked(&self) -> &'static str {
        "a test"
    }
}

#[test]
fn red_team_a_refused_passphrase_is_asked_again_with_the_reason_and_three_refusals_stop_the_run() {
    let dir = tempfile::tempdir().expect("tempdir");
    let home = dir.path().join("node");
    // Not hex and not a temporary path: the transcript prints a device id, and
    // a typed "abc" was found in one about one run in seventy.
    let mut person = Answers3(RefCell::new(vec!["x!z", "five5", PASSPHRASE]));
    let (events, failed) = run(&home, answers(dir.path()), &mut person);
    assert_eq!(failed, None, "a slip lost the setup: {events:#?}");
    assert!(
        keystore(&home).exists(),
        "the third passphrase typed was not the one the keys were sealed under"
    );
    let again: Vec<&Event> = events
        .iter()
        .filter(|event| matches!(event, Event::AskingAgain { .. }))
        .collect();
    assert_eq!(
        again.len(),
        2,
        "the person was not told twice why: {events:#?}"
    );
    let text = said(&home, &events);
    assert!(
        text.contains("asking again") && !text.contains("x!z") && !text.contains("five5"),
        "the reason is missing, or what was typed was written down with it: {text}"
    );

    let other = tempfile::tempdir().expect("tempdir");
    let home = other.path().join("node");
    let mut person = Answers3(RefCell::new(vec!["a", "ab", "abc", PASSPHRASE]));
    let (events, failed) = run(&home, answers(other.path()), &mut person);
    assert_eq!(failed, Some(Step::Account), "{events:#?}");
    assert!(
        !keystore(&home).exists() && person.0.borrow().len() == 1,
        "a fourth passphrase was asked for, or keys were written under a refused one"
    );
}

/// Somebody who forgot the passphrase: the words, whose account they open, and a
/// new passphrase.
struct Forgetting {
    phrase: String,
    new: Vec<&'static str>,
}

impl SecretPrompt for Forgetting {
    fn show_and_confirm(&mut self, _: &str, _: [usize; 3]) -> Result<Option<Vec<Secret>>> {
        Ok(None)
    }
    fn new_passphrase(&mut self) -> Result<Secret> {
        Ok(Zeroizing::new(self.new.remove(0).to_owned()))
    }
    fn passphrase(&mut self, _: &str) -> Result<Secret> {
        Err(CliError::Usage(
            "forgetting asks no old passphrase".to_owned(),
        ))
    }
    fn recovery_phrase(&mut self) -> Result<Secret> {
        Ok(Zeroizing::new(self.phrase.clone()))
    }
    fn where_asked(&self) -> &'static str {
        "a test"
    }
}

/// An account made by setup in `dir`, its words, and a coordinator nobody
/// answers at: the account is looked up and the old device forgotten only when
/// somebody does, and neither may stop a recovery.
fn an_account_to_forget(dir: &Path) -> (PathBuf, String) {
    let home = dir.join("node");
    let (mut person, asked) = Scripted::new(false);
    let (events, failed) = run(&home, answers(dir), &mut person);
    assert_eq!(failed, None, "{events:#?}");
    let phrase = asked.borrow().shown[0].clone();
    let mut node = Node::open(&home, PASSPHRASE).expect("open");
    node.config.coordinator = Some("coordinator.test:9898".to_owned());
    node.save_config().expect("save");
    (home, phrase)
}

/// "I forgot my passphrase" replaces the keys from the account's own words and
/// from nothing else: words of another account, words that do not parse and a
/// passphrase that is refused three times each leave the node byte for byte as it
/// was, and the service is not even stopped. The right words give the same
/// account under a new passphrase, a new device, and the service the new
/// passphrase and a start.
/// Sabotage: drop the owner comparison; drop the `store_passphrase`; skip the
/// rename back.
#[test]
fn red_team_forgetting_the_passphrase_replaces_the_keys_only_for_the_account_s_own_words() {
    use itsanas_node::node::Identity;
    let dir = tempfile::tempdir().expect("tempdir");
    let (home, phrase) = an_account_to_forget(dir.path());
    let before = Identity::open(&home, PASSPHRASE).expect("open");
    let (user, device) = (before.user.user_id(), before.device.device_id());
    drop(before);
    let sealed = std::fs::read(keystore(&home)).expect("keystore");

    let recording = Recording {
        file: dir.path().join("service").join("passphrase"),
        calls: RefCell::new(Vec::new()),
    };
    let untouched = |why: &str| {
        assert_eq!(
            std::fs::read(keystore(&home)).expect("keystore"),
            sealed,
            "{why}: the keys were touched"
        );
        assert!(
            !std::fs::read_dir(dir.path())
                .expect("dir")
                .any(|entry| entry
                    .expect("entry")
                    .file_name()
                    .to_string_lossy()
                    .contains("replaced")),
            "{why}: the old node was left set aside"
        );
        assert!(
            recording.calls.borrow().is_empty(),
            "{why}: the service was stopped for nothing"
        );
    };

    // Words of another account.
    let other_words = itsanas_crypto::MasterSecret::generate()
        .and_then(|master| master.to_recovery_phrase())
        .expect("words")
        .to_string();
    let mut person = Forgetting {
        phrase: other_words,
        new: vec!["a brand new passphrase"],
    };
    let refused = super::forgot::forgot(&home, &mut person, &recording, |_, _| {
        Ok(Some(itsanas_crypto::UserId::from_bytes(
            [0xde; itsanas_crypto::ID_LEN],
        )))
    });
    // The words are a real phrase of another account; the coordinator says the
    // name is held by yet another key, so they are refused as not this account's.
    assert!(
        refused.is_err(),
        "the words of another account replaced the keys"
    );
    untouched("words of another account");

    // Words that do not parse.
    let mut person = Forgetting {
        phrase: "one two three".to_owned(),
        new: vec!["a brand new passphrase"],
    };
    assert!(super::forgot::forgot(&home, &mut person, &recording, |_, _| Ok(None)).is_err());
    untouched("words that do not parse");

    // A passphrase refused three times.
    let mut person = Forgetting {
        phrase: phrase.clone(),
        new: vec!["a", "ab", "abc"],
    };
    assert!(super::forgot::forgot(&home, &mut person, &recording, |_, _| Ok(None)).is_err());
    untouched("a passphrase refused three times");

    // The account's own words.
    // The first passphrase is a slip, and is asked again.
    let mut person = Forgetting {
        phrase,
        new: vec!["a", "a brand new passphrase"],
    };
    let said = super::forgot::forgot(&home, &mut person, &recording, |_, _| Ok(None))
        .expect("the account's own words")
        .to_string();
    assert!(said.contains("camille"), "{said}");
    assert!(
        Identity::open(&home, PASSPHRASE).is_err(),
        "the old passphrase still opens the keys"
    );
    let after = Identity::open(&home, "a brand new passphrase").expect("the new passphrase opens");
    assert_eq!(after.user.user_id(), user, "the words made another account");
    assert_ne!(
        after.device.device_id(),
        device,
        "the device was not renewed"
    );
    assert_eq!(after.config.username, "camille");
    assert_eq!(
        after.config.coordinator.as_deref(),
        Some("coordinator.test:9898"),
        "what was set up on this machine was lost with the keys"
    );
    assert_eq!(
        *recording.calls.borrow(),
        ["stop", "start"],
        "the service was not stopped for the swap and started after it"
    );
    assert_eq!(
        super::service::read_passphrase_file(&recording.file)
            .as_deref()
            .map(String::as_str),
        Some("a brand new passphrase"),
        "the service would start with a passphrase that opens nothing"
    );
}

/// A phone whose finger or background option guards what it keeps: it says it
/// holds no passphrase, and holds one all the same.
struct Guarded(RefCell<Option<String>>);

impl ServiceControl for Guarded {
    fn passphrase_file(&self) -> PathBuf {
        PathBuf::new()
    }
    fn stored_passphrase(&self) -> Option<Secret> {
        None
    }
    fn store_passphrase(&self, passphrase: &Secret) -> Result<String> {
        *self.0.borrow_mut() = Some(passphrase.to_string());
        Ok("the keystore holds it".to_owned())
    }
    fn installed(&self) -> bool {
        true
    }
    fn install(&self, _: bool) -> Result<String> {
        Ok("the app is its own service".to_owned())
    }
    fn start(&self) -> Result<()> {
        Ok(())
    }
    fn stop(&self) -> Result<()> {
        Ok(())
    }
    fn set_autostart(&self, _: bool) -> Result<()> {
        Ok(())
    }
    fn log_hint(&self) -> String {
        String::new()
    }
    fn holds_the_store_itself(&self) -> bool {
        true
    }
}

/// A phone answers "nothing kept" while a finger guards its copy, and that copy
/// stayed on the old passphrase: the finger opened nothing any more. A computer
/// that keeps none is still not handed one. Sabotage: renew only what
/// `stored_passphrase` shows; or renew on every machine.
#[test]
fn red_team_changing_the_passphrase_reaches_the_copy_a_phone_guards() {
    const NEW: &str = "a brand new passphrase";
    let dir = tempfile::tempdir().expect("tempdir");
    let (home, _) = an_account_to_forget(dir.path());
    let phone = Guarded(RefCell::new(Some(PASSPHRASE.to_owned())));
    let mut person = Answers3(RefCell::new(vec![NEW]));
    let said = keys::change_passphrase(&home, &mut person, &phone).expect("change");
    assert_eq!(
        phone.0.borrow().as_deref(),
        Some(NEW),
        "the finger still opens with the old passphrase: it opens nothing"
    );
    assert!(
        !said.contains("background"),
        "the person who keeps nothing for the background is told it has the passphrase: {said}"
    );

    let computer = Recording {
        file: dir.path().join("service").join("passphrase"),
        calls: RefCell::new(Vec::new()),
    };
    // `Answers3` types PASSPHRASE as the current one: back to it first.
    Node::change_passphrase(&home, NEW, PASSPHRASE).expect("back");
    let mut person = Answers3(RefCell::new(vec![NEW]));
    keys::change_passphrase(&home, &mut person, &computer).expect("change");
    assert!(
        !computer.file.exists(),
        "a computer that keeps no passphrase was left one on its disk"
    );
}

/// A file added with the network down is on this machine alone: replacing the
/// keys threw it away and said nothing. It is in the account afterwards, and
/// said. Sabotage: drop the old store before anything is brought.
#[test]
fn red_team_forgetting_the_passphrase_keeps_what_is_only_on_this_machine() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (home, phrase) = an_account_to_forget(dir.path());
    let node = Node::open(&home, PASSPHRASE).expect("open");
    node.store
        .write_file("only here.txt", b"nowhere else")
        .expect("write");
    drop(node);
    let mut person = Forgetting {
        phrase,
        new: vec!["a brand new passphrase"],
    };
    let service = NoService {
        file: home.with_extension("passphrase"),
    };
    let said = super::forgot::forgot(&home, &mut person, &service, |_, _| Ok(None))
        .expect("the account's own words")
        .to_string();
    let node = Node::open(&home, "a brand new passphrase").expect("open");
    let read = node.store.read_file("only here.txt").expect("read");
    assert_eq!(read.as_deref(), Some(b"nowhere else".as_slice()), "{said}");
    assert!(said.lines().any(|line| line.ends_with(": 1")), "{said}");
}

/// Words that open another account were taken when no coordinator answered for
/// the name: the account of this machine was replaced by one made of them. The
/// disk says whose it is. Sabotage: do not look at the store.
#[test]
fn red_team_the_words_of_another_account_are_refused_with_the_network_down_too() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (home, _) = an_account_to_forget(dir.path());
    let node = Node::open(&home, PASSPHRASE).expect("open");
    node.store.write_file("a.txt", b"mine").expect("write");
    node.store.flush_segment().expect("flush");
    drop(node);
    let mut person = Forgetting {
        phrase: itsanas_crypto::MasterSecret::generate()
            .and_then(|master| master.to_recovery_phrase())
            .expect("words")
            .to_string(),
        new: vec!["a brand new passphrase"],
    };
    let service = NoService {
        file: home.with_extension("passphrase"),
    };
    let refused = super::forgot::forgot(&home, &mut person, &service, |_, _| Ok(None));
    assert!(refused.is_err(), "{refused:?}");
    let node = Node::open(&home, PASSPHRASE).expect("the account is still this machine's");
    assert!(node.store.stat("a.txt").expect("stat").is_some());
}

/// The space offered on a second disk fell on this one with the keys, and what
/// that disk held was left there for nobody; a phone's photo kept there alone
/// went with it. The vault stays where it is, with what it holds. Sabotage:
/// leave the choice out of the new configuration; or begin a vault anew.
#[test]
fn red_team_forgetting_the_passphrase_keeps_the_vault_where_it_is() {
    for elsewhere in [true, false] {
        let dir = tempfile::tempdir().expect("tempdir");
        let (home, phrase) = an_account_to_forget(dir.path());
        let mut node = Node::open(&home, PASSPHRASE).expect("open");
        let disk = dir.path().join("disk");
        if elsewhere {
            crate::switch_empty_vault(&mut node, &disk, true).expect("vault");
            drop(node);
            node = Node::open(&home, PASSPHRASE).expect("open");
        }
        let (chunk, sealed) = node.store.seal_piece(b"of a phone").expect("seal");
        let owner = node.store.owner();
        assert!(node.vault.put_chunk(owner, &chunk, &sealed).expect("put"));
        let pledged = node.config.pledge_bytes;
        drop(node);

        let mut person = Forgetting {
            phrase,
            new: vec!["a brand new passphrase"],
        };
        let service = NoService {
            file: home.with_extension("passphrase"),
        };
        super::forgot::forgot(&home, &mut person, &service, |_, _| Ok(None)).expect("forgot");
        let node = Node::open(&home, "a brand new passphrase").expect("open");
        assert_eq!(node.config.vault, elsewhere.then_some(disk));
        assert_eq!(node.config.pledge_bytes, pledged);
        assert!(
            node.vault.has_chunk(owner, &chunk).expect("vault"),
            "what the vault held is gone (another disk: {elsewhere})"
        );
        assert_eq!(
            std::fs::read_dir(dir.path())
                .expect("dir")
                .flatten()
                .filter(|entry| entry.file_name().to_string_lossy().contains("replaced"))
                .count(),
            0,
            "nothing was left in the old node, and it is kept"
        );
    }
}

/// What cannot be read is not deleted: the old node stays, is said, and what it
/// holds comes at a next opening once it can. Sabotage: delete it whatever came
/// of it; or never go back to it.
#[test]
fn red_team_a_node_set_aside_stays_until_what_it_holds_is_brought() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (home, phrase) = an_account_to_forget(dir.path());
    let node = Node::open(&home, PASSPHRASE).expect("open");
    node.store.write_file("late.txt", b"kept").expect("write");
    drop(node);
    let aside = crate::replaced::beside(&home, 1);
    std::fs::rename(&home, &aside).expect("set aside");
    let node = Node::restore(&home, PASSPHRASE, "camille", &phrase).expect("restore");

    // Another program still has it open.
    let user = itsanas_crypto::UserKeys::derive(node.user.master());
    let device = itsanas_crypto::DeviceKeys::generate().expect("device");
    let held = itsanas_store::Store::open(Node::store_path(&aside), user, device).expect("held");
    let came = crate::replaced::bring(&node, &aside);
    assert_eq!((came.left, came.kept_in), (None, Some(aside.clone())));
    assert!(aside.exists(), "deleted without having been read");
    drop(held);

    crate::account::after_open(&node, itsanas_discover::now_unix());
    assert!(node.store.stat("late.txt").expect("stat").is_some());
    assert!(!aside.exists(), "nothing is left there, and it is kept");
}

/// One slip in a passphrase typed blind ended the run. Sabotage: ask once.
#[test]
fn red_team_a_mistyped_passphrase_is_asked_again_before_the_run_ends() {
    let dir = tempfile::tempdir().expect("tempdir");
    let home = dir.path().join("node");
    let (mut person, _) = Scripted::new(false);
    let (events, failed) = run(&home, answers(dir.path()), &mut person);
    assert_eq!(failed, None, "{events:#?}");
    let mut wanted = answers(dir.path());
    wanted.account = None;
    wanted.pledge = Some(2 * 1024 * 1024);
    let mut person = super::accounts::Slip(0);
    let (events, _) = run(&home, wanted, &mut person);
    let config = crate::config::Config::load(&Node::config_path(&home)).expect("config");
    assert_eq!(config.pledge_bytes, 2 * 1024 * 1024, "{events:#?}");
    assert_eq!(person.0, 2, "{events:#?}");
}

/// The run cut once the old node was set aside, before its vault was moved in:
/// the next opening deleted that vault, with what the machine kept for others,
/// and what was set up on it. Cut before or after the new keys were written,
/// and on another disk too. Sabotage: delete the old node whatever its vault
/// holds; or leave the old configuration there.
#[test]
fn red_team_forgetting_the_passphrase_cut_half_way_loses_no_vault() {
    for elsewhere in [true, false] {
        let dir = tempfile::tempdir().expect("tempdir");
        let (home, phrase) = an_account_to_forget(dir.path());
        let mut node = Node::open(&home, PASSPHRASE).expect("open");
        let disk = dir.path().join("disk");
        if elsewhere {
            crate::switch_empty_vault(&mut node, &disk, true).expect("vault");
            drop(node);
            node = Node::open(&home, PASSPHRASE).expect("open");
        }
        let (chunk, sealed) = node.store.seal_piece(b"of a phone").expect("seal");
        let owner = node.store.owner();
        assert!(node.vault.put_chunk(owner, &chunk, &sealed).expect("put"));
        let sibling = itsanas_store::Store::open(
            dir.path().join("sibling"),
            itsanas_crypto::UserKeys::derive(node.user.master()),
            itsanas_crypto::DeviceKeys::generate().expect("device"),
        )
        .expect("store");
        sibling.write_file("a.txt", b"a").expect("write");
        let segment = sibling.flush_segment().expect("flush").expect("one");
        node.vault.put_segment(&segment).expect("put");
        let pledged = node.config.pledge_bytes;
        let old = node.store.device_id();
        drop(node);

        let aside = super::forgot::set_aside(&home, Some(old)).expect("set aside");
        let node = Node::restore(&home, PASSPHRASE, "camille", &phrase).expect("restore");
        crate::account::after_open(&node, itsanas_discover::now_unix());
        drop(node);

        let node = Node::open(&home, PASSPHRASE).expect("open");
        assert!(
            node.vault.has_chunk(owner, &chunk).expect("vault")
                && node.vault.heads_for(owner).expect("heads").len() == 1,
            "what the vault held is gone (another disk: {elsewhere})"
        );
        assert_eq!(node.config.vault, elsewhere.then_some(disk));
        assert_eq!(node.config.pledge_bytes, pledged);
        assert_eq!(
            node.config.coordinator.as_deref(),
            Some("coordinator.test:9898"),
            "what was set up on this machine is gone"
        );
        // On another disk, the vault is in use since this opening only.
        crate::account::after_open(&node, itsanas_discover::now_unix());
        assert!(!aside.exists(), "nothing is left there, and it is kept");
    }
}
