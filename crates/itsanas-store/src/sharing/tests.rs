use itsanas_crypto::{DeviceKeys, MasterSecret, SecretBytes, UserKeys};

use super::*;

fn account(byte: u8) -> UserId {
    UserId::from_bytes([byte; 32])
}

fn share(id: u8, side: Side, folder: &str) -> Share {
    Share {
        id: ShareId::from_bytes([id; 16]),
        side,
        account: account(9),
        name: "bob".to_owned(),
        folder: folder.to_owned(),
        may_edit: true,
        stands: true,
    }
}

/// What one side agreed to is read as written, by any machine that has its
/// log, a name Windows keeps for itself included.
#[test]
fn an_agreement_reads_as_it_was_written_and_its_last_word_stands() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = Store::open_for_testing(
        dir.path().join("store"),
        UserKeys::derive(&MasterSecret::from_bytes([0xE4; 32])),
        DeviceKeys::from_seed(&SecretBytes::new([1; 32])),
        crate::ChunkerConfig::default(),
    )
    .expect("store");
    let vault = Vault::open(dir.path().join("vault")).expect("vault");
    let mut given = share(1, Side::Gives, "photos/2024 été");
    "con".clone_into(&mut given.name);
    let taken = Share {
        may_edit: false,
        ..share(2, Side::Takes, "Shared/bob/trip")
    };
    agree(&store, &vault, &given).expect("agree");
    agree(&store, &vault, &taken).expect("agree");
    let read = || Shares::read(&store, &vault).expect("read");
    assert_eq!(read().get(given.id), Some(&given));
    assert_eq!(read().get(taken.id), Some(&taken));
    assert_eq!(
        read().places(),
        [
            (given.id, given.folder.clone()),
            (taken.id, taken.folder.clone())
        ]
    );

    given.stands = false;
    agree(&store, &vault, &given).expect("stop");
    assert_eq!(
        read().iter().count(),
        2,
        "the word it replaces is still said"
    );
    assert_eq!(read().places(), [(taken.id, taken.folder.clone())]);
    let too_long = share(3, Side::Gives, &format!("a/{}", "x".repeat(300)));
    assert!(agree(&store, &vault, &too_long).is_err());
}

/// Sabotage: the last one listed wins.
#[test]
fn red_team_a_share_ended_on_one_machine_stands_on_none_whatever_another_said() {
    let row = |share: &Share| format!("{}{}/{}", share.prefix(), share.id, share.word());
    let standing = share(1, Side::Gives, "photos");
    let ended = Share {
        stands: false,
        ..standing.clone()
    };
    let read_only = Share {
        may_edit: false,
        ..standing.clone()
    };
    for listed in [
        [&standing, &ended, &read_only],
        [&ended, &read_only, &standing],
    ] {
        let shares = Shares::among(&listed.map(row));
        let one = shares.get(standing.id).expect("one");
        assert!(!one.stands && !one.may_edit, "{one:?}");
        assert_eq!(shares.iter().count(), 1);
    }
    // One id under two accounts is nobody's.
    let other = Share {
        account: account(8),
        ..standing.clone()
    };
    let shares = Shares::among(&[row(&standing), row(&other)]);
    assert_eq!(shares.standing().count(), 0, "{shares:?}");

    let many: Vec<String> = (0..=u8::try_from(MAX_SHARES).unwrap())
        .map(|id| row(&share(id, Side::Gives, "photos")))
        .collect();
    assert_eq!(Shares::among(&many).standing().count(), MAX_SHARES);
}

/// Sabotage: join the path to the folder and look at the whole alone, or not
/// at all.
#[test]
fn red_team_a_path_the_other_names_never_leaves_the_folder() {
    let share = share(1, Side::Takes, "Shared/bob/trip");
    assert_eq!(
        share.path_here("day 1/a.jpg").as_deref(),
        Some("Shared/bob/trip/day 1/a.jpg")
    );
    let long = "x/".repeat(505) + "x";
    for out in [
        "",
        "../a.jpg",
        "a/../../../b",
        "/etc/passwd",
        "C:/a",
        "a\\b",
        "a//b",
        "a/",
        "nul",
        "a\nb",
        long.as_str(),
    ] {
        assert_eq!(share.path_here(out), None, "{out:?}");
    }
    let whole = Share {
        folder: ".itsanas".to_owned(),
        ..share
    };
    assert_eq!(whole.path_here("trash/x"), None, "the account's own files");
}

/// Sabotage: look for the same folder only.
#[test]
fn red_team_the_account_itself_and_folders_within_shared_ones_are_not_shared() {
    let shares = Shares(vec![
        share(1, Side::Gives, "photos"),
        share(2, Side::Takes, "Shared/bob/trip"),
        Share {
            stands: false,
            ..share(3, Side::Gives, "music")
        },
    ]);
    for refused in [
        "",
        "/",
        ".itsanas",
        ".itsanas/trash",
        "photos/2024",
        "Shared",
        "Shared/bob",
        "Shared/bob/trip",
        "Shared/bob/trip/day 1",
        "../x",
    ] {
        assert!(
            shares.refuses(refused, Side::Gives).is_some(),
            "{refused:?} is shared"
        );
    }
    for fine in ["photos", "photos2", "music/live", "papers"] {
        assert_eq!(shares.refuses(fine, Side::Gives), None, "{fine:?}");
    }
    assert!(shares.refuses("photos", Side::Takes).is_some());
}

#[test]
fn an_id_is_read_back_and_nothing_else_is() {
    let id = ShareId::random().expect("random");
    assert_eq!(id.to_string().parse(), Ok(id));
    assert_ne!(ShareId::random().expect("random"), id);
    for not_one in ["", "12", &"g".repeat(32), &"é".repeat(16), &"0".repeat(33)] {
        assert!(not_one.parse::<ShareId>().is_err(), "{not_one}");
    }
}
