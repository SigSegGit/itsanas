use itsanas_crypto::{DeviceKeys, MasterSecret, SecretBytes, UserKeys};

use super::*;
use crate::claim::{NodeClaim, Presence};
use crate::directory::Registration;

const NOW: u64 = 1_800_000_000;

fn device(seed: u8) -> DeviceKeys {
    DeviceKeys::from_seed(&SecretBytes::new([seed; 32]))
}

/// A directory with a feed, that knows the machine `device(11)`.
fn known() -> (tempfile::TempDir, Directory) {
    let dir = tempfile::tempdir().unwrap();
    let directory = Directory::open(dir.path().join("directory.redb")).unwrap();
    let txn = directory.db.begin_write().unwrap();
    begin(&txn, device(1).device_id()).unwrap();
    txn.commit().unwrap();
    let who = UserKeys::derive(&MasterSecret::from_bytes([1; 32]));
    let signed = Registration {
        username: "ana".to_owned(),
        user: who.public(),
        issued_unix: NOW,
    };
    directory.register(&signed.sign(&who), NOW).unwrap();
    let claim = NodeClaim {
        owner: who.user_id(),
        device: device(11).device_id(),
        pledged_bytes: 0,
        issued_unix: NOW,
        revoked: false,
    };
    directory.claim(&claim.sign(&who), NOW).unwrap();
    (dir, directory)
}

fn seen(address: &str, at_unix: u64) -> SignedPresence {
    Presence {
        device: device(11).device_id(),
        address: address.to_owned(),
        at_unix,
        head: 0,
    }
    .sign(&device(11))
}

fn address(directory: &Directory) -> Option<String> {
    let found = directory.presence_of(device(11).device_id()).unwrap();
    found.map(|signed| signed.presence.address)
}

/// What another operator hands over about that machine, stamped `ms`.
fn told(directory: &Directory, ms: u64, value: Option<&SignedPresence>) {
    let seat = device(2).device_id();
    let row = Row {
        kind: Kind::Presence,
        key: *device(11).device_id().as_bytes(),
        stamp: Stamp { ms, seat },
        value: value.map(|signed| postcard::to_stdvec(&(signed, NOW)).unwrap()),
    };
    let page = Page {
        rows: vec![row],
        upto: Cursor { epoch: 1, seq: ms },
    };
    directory
        .take_page(seat, &page, Trust::SeveralOperators)
        .unwrap();
}

/// THE ATTACK: another operator says a machine is nowhere, or brings back an
/// address the machine itself signed and has left since. Sabotages: take a
/// presence nobody signed the end of; take an old one again.
#[test]
fn red_team_another_operator_neither_hides_nor_moves_a_machine() {
    let (_dir, directory) = known();
    directory.announce(&seen("old:1", NOW), NOW).unwrap();
    directory
        .announce(&seen("new:2", NOW + 60), NOW + 60)
        .unwrap();
    let later = now_ms() + 1_000;
    told(&directory, later, None);
    assert_eq!(address(&directory).as_deref(), Some("new:2"), "hidden");
    told(&directory, later + 1, Some(&seen("old:1", NOW)));
    assert_eq!(address(&directory).as_deref(), Some("new:2"), "moved back");
    told(&directory, later + 2, Some(&seen("third:3", NOW + 90)));
    assert_eq!(address(&directory).as_deref(), Some("third:3"));
}

/// THE ATTACK: a genuine row stamped with the end of time, over which nothing
/// newer could ever be written. Sabotage: keep the stamp as it came.
#[test]
fn red_team_a_row_from_the_future_does_not_stay_for_ever() {
    let (_dir, directory) = known();
    told(&directory, u64::MAX, Some(&seen("a:1", NOW)));
    assert_eq!(address(&directory).as_deref(), Some("a:1"));
    // Said later, by a coordinator whose clock is ahead too.
    std::thread::sleep(std::time::Duration::from_millis(20));
    let minutes = now_ms() + 2 * CLOCKS_WITHIN_MS;
    told(&directory, minutes, Some(&seen("b:2", NOW + 60)));
    assert_eq!(address(&directory).as_deref(), Some("b:2"));
    // Its own, written an hour ahead of the others before its clock was put
    // right: what they say since is heard.
    let txn = directory.db.begin_write().unwrap();
    let hour = Stamp {
        ms: now_ms() + 3_600_000,
        seat: DeviceId::from_bytes([1; 32]),
    };
    let key = seen("b:2", NOW).presence.device.to_bytes();
    stamp(&txn, Kind::Presence, &key, hour).unwrap();
    txn.commit().unwrap();
    told(&directory, now_ms(), Some(&seen("c:3", NOW + 90)));
    assert_eq!(address(&directory).as_deref(), Some("c:3"), "for an hour");
}
