use itsanas_coord::protocol::EnrolledDevice;
use itsanas_crypto::{ChunkId, DeviceKeys, UserId};

use super::*;
use crate::testing::PASSPHRASE;

const NOW: u64 = 1_800_000_000;

fn node() -> (tempfile::TempDir, Node) {
    let dir = tempfile::tempdir().expect("dir");
    let (node, _) = Node::create(&dir.path().join("home"), PASSPHRASE, "camille").expect("create");
    (dir, node)
}

/// What the vault holds is said account by account, this account apart, and
/// another account only by its short id: the text and the JSON are pasted
/// into messages. Sabotage: name the account by its full id.
#[test]
fn red_team_another_account_is_named_by_its_short_id_only() {
    let (_dir, node) = node();
    let other = UserId::from_bytes([7; 32]);
    node.vault
        .put_chunk(other, &ChunkId::from_bytes([1; 32]), &[0u8; 3000])
        .expect("put");
    node.vault
        .put_chunk(
            node.store.owner(),
            &ChunkId::from_bytes([2; 32]),
            &[0u8; 1000],
        )
        .expect("put");

    let view = holdings(&node, NOW).expect("view");
    let json = view.to_json().to_string();
    assert!(!json.contains(&other.to_hex()), "a full account id: {json}");
    let theirs = view
        .accounts
        .iter()
        .find(|account| account.account == other.short())
        .expect("the other account is listed");
    assert!(!theirs.this_account && theirs.bytes >= 3000, "{theirs:?}");
    assert!(
        view.accounts.iter().any(|account| account.this_account),
        "this account's own data was not told apart: {:?}",
        view.accounts
    );
    assert_eq!(view.accounts[0].account, other.short(), "most first");
}

/// A machine recorded as holding this account is listed with what it holds,
/// beside this machine, with the pledge the last listing gave it; and a
/// machine of another account is said to be one. Sabotage: drop the listed
/// pledge, or call every holder this account's.
#[test]
fn red_team_each_holder_is_listed_with_its_share_and_its_pledge() {
    let (_dir, node) = node();
    let source = node.home.join("source");
    std::fs::write(&source, vec![9u8; 300 * 1024]).expect("source");
    node.store
        .write_file("one.bin", &std::fs::read(&source).expect("read"))
        .expect("write");
    let chunks = node
        .store
        .stat("one.bin")
        .expect("stat")
        .expect("here")
        .chunks;
    let stranger = DeviceKeys::generate().expect("key").device_id();
    node.store
        .record_holders_at(&chunks, &stranger, NOW)
        .expect("record");
    node.remember_listed(
        &[EnrolledDevice {
            device: stranger,
            pledged_bytes: 10 << 30,
            silent_for: Some(30),
            address: Some("192.0.2.7:4100".to_owned()),
        }],
        NOW,
    )
    .expect("listed");

    let view = holdings(&node, NOW).expect("view");
    assert!(view.machines[0].this_machine, "this machine first");
    let row = view
        .machines
        .iter()
        .find(|machine| machine.device == stranger.short())
        .expect("the holder is listed");
    assert_eq!(row.chunks, chunks.len() as u64);
    assert!(row.counted, "a holder heard from just now counts");
    assert_eq!(row.pledged, Some(10 << 30));
    assert!(
        !row.same_account,
        "a stranger was taken for this account's machine"
    );
    assert_eq!(view.listed_at, Some(NOW));
    let text = render(&view, NOW);
    assert!(text.contains("another account's machine"), "{text}");
    assert!(!text.contains("192.0.2.7"), "an address: {text}");

    let file = of_file(&node, "one.bin").expect("file");
    assert_eq!(file["machines"][0]["chunks"], chunks.len() as u64, "{file}");
}

/// A node that hosts nobody says so, rather than "held of 0 pledged".
#[test]
fn hosting_off_is_said() {
    let (_dir, mut node) = node();
    node.config.contribute = false;
    let text = render(&holdings(&node, NOW).expect("view"), NOW);
    assert!(text.contains("hosting is off"), "{text}");
}

/// The pledge used is what this machine holds for other accounts: this
/// account's own data relayed into its vault is not a debt paid to anybody,
/// and counting it said the pledge was fuller than it is. Sabotage: `held`
/// back to the whole vault (`vault.held_bytes()`).
#[test]
fn red_team_the_pledge_used_counts_other_accounts_only() {
    let (_dir, mut node) = node();
    node.config.contribute = true;
    node.config.pledge_bytes = 10 << 30;
    node.vault
        .put_chunk(
            node.store.owner(),
            &ChunkId::from_bytes([2; 32]),
            &[0u8; 1000],
        )
        .expect("put");
    node.vault
        .put_chunk(
            UserId::from_bytes([7; 32]),
            &ChunkId::from_bytes([1; 32]),
            &[0u8; 3000],
        )
        .expect("put");

    let view = holdings(&node, NOW).expect("view");
    assert_eq!(view.held, node.held_for_others().expect("held"));
    assert!(
        view.held < node.vault.held_bytes().expect("vault"),
        "this account's own chunk counted as pledge used: {}",
        view.held
    );
    assert_eq!(view.accounts_hosted, 1);
    assert_eq!(view.to_json()["accountsHosted"], 1);
    let text = render(&view, NOW);
    assert!(text.contains("for 1 other account,"), "{text}");
}
