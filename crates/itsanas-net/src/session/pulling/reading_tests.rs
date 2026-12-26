//! How a long log is read: whole, whatever cuts it, and never on a peer's word.

use itsanas_crypto::{DeviceKeys, MasterSecret, SecretBytes, UserKeys};
use itsanas_store::{ChunkerConfig, LogEntry, Operation, VersionVector};

use super::*;

const PAGE: usize = MAX_SEGMENTS_PER_REQUEST as usize;

struct Machine {
    _dir: tempfile::TempDir,
    store: Store,
    vault: Vault,
}

fn user() -> UserKeys {
    UserKeys::derive(&MasterSecret::from_bytes([0xC7; 32]))
}

fn device(seed: u8) -> DeviceKeys {
    DeviceKeys::from_seed(&SecretBytes::new([seed; 32]))
}

fn machine() -> Machine {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = Store::open_for_testing(
        dir.path().join("store"),
        user(),
        device(1),
        ChunkerConfig::default(),
    )
    .expect("store");
    let vault = Vault::open(dir.path().join("vault")).expect("vault");
    Machine {
        _dir: dir,
        store,
        vault,
    }
}

/// A chain of `count` segments by `seed`: an empty file, which needs no peer to
/// be put here, then deletes of nothing, the last one of that file.
fn a_log(seed: u8, count: u64) -> Vec<SegmentEnvelope> {
    let (user, keys) = (user(), device(seed));
    let version = |sequence| VersionVector::default().advanced(keys.device_id(), sequence);
    let mut previous = None;
    (1..=count)
        .map(|sequence| {
            let path = if sequence == count { "gone" } else { "nothing" };
            let operation = if sequence == 1 {
                Operation::Upsert {
                    path: "gone".to_owned(),
                    entry: itsanas_store::FileEntry {
                        size: 0,
                        modified_unix: 1,
                        content_hash: *blake3::hash(b"").as_bytes(),
                        chunks: Vec::new(),
                        version: version(1),
                        author: keys.device_id(),
                    },
                }
            } else {
                Operation::Remove {
                    path: path.to_owned(),
                    version: version(sequence),
                }
            };
            let entry = LogEntry {
                sequence,
                recorded_unix: 1,
                operation,
            };
            let root = user.oplog_root();
            let envelope =
                SegmentEnvelope::create(root, user.user_id(), &keys, previous, vec![entry])
                    .expect("segment");
            previous = Some(envelope.segment_id);
            envelope
        })
        .collect()
}

fn head_of(log: &[SegmentEnvelope]) -> Head {
    let last = log.last().expect("a log");
    Head {
        device: last.device,
        head: last.segment_id,
        length: log.len() as u64,
    }
}

/// What an honest peer answers.
fn page_of(log: &[SegmentEnvelope], after: Option<ObjectId>) -> Vec<SegmentEnvelope> {
    let start = after.map_or(0, |after| {
        1 + log
            .iter()
            .position(|one| one.segment_id == after)
            .expect("a segment of the log")
    });
    log[start..].iter().take(PAGE).cloned().collect()
}

fn plenty() -> Allowance {
    Allowance {
        until: Instant::now() + READING_FOR,
        bytes: READING_BYTES,
    }
}

type Lie<'a> = (
    &'a str,
    &'a dyn Fn(Option<ObjectId>) -> Vec<SegmentEnvelope>,
);

type Asked<'a> = &'a mut dyn FnMut(DeviceId, Option<ObjectId>) -> Result<Vec<SegmentEnvelope>>;

fn read(to: &Machine, heads: &[Head], mut allowance: Allowance, ask: Asked<'_>) -> Result<Came> {
    let how = Tolerate::RefusedChains;
    read_heads(&to.store, &to.vault, heads, how, &mut allowance, ask)
}

fn held(machine: &Machine) -> u64 {
    let heads = machine.vault.heads_for(machine.store.owner());
    heads.expect("heads").iter().map(|(_, _, held)| held).sum()
}

fn drained(machine: &Machine) -> (Vec<String>, u64) {
    let report = drain_vault(&machine.store, &machine.vault).expect("drain");
    let files = machine.store.list().expect("list");
    (files, report.segments_unread)
}

/// A session cut in the middle of a long log leaves its start in the vault, and
/// the next look put the files deleted later in the folder. Nothing is applied
/// before the rest came, and it goes on where it was. Sabotage: apply whatever
/// is unread; say nothing of a page before the next is asked for; or ask for
/// one page only.
#[test]
fn red_team_a_log_cut_in_the_middle_puts_no_deleted_file_back() {
    let log = a_log(2, 700);
    let here = machine();
    let mut pages = 0;
    let cut = read(&here, &[head_of(&log)], plenty(), &mut |_, after| {
        pages += 1;
        if pages == 2 {
            return Err(NetError::Refused("cut".to_owned()));
        }
        Ok(page_of(&log, after))
    });
    assert!(cut.is_err());
    assert_eq!(held(&here), 256);
    assert_eq!(drained(&here), (Vec::new(), 700 - 256));

    // A machine that has less of it than is here does not end the wait.
    let start = &log[..200];
    read(&here, &[head_of(start)], plenty(), &mut |_, _| {
        Ok(Vec::new())
    })
    .expect("read");
    assert_eq!(drained(&here).1, 700 - 256);

    let mut asked = 0;
    let came = read(&here, &[head_of(&log)], plenty(), &mut |_, after| {
        asked += 1;
        Ok(page_of(&log, after))
    })
    .expect("read");
    assert_eq!((came.read, asked), (700 - 256, 2));
    assert!(came.fetched.is_empty(), "a long log is held in memory");
    assert_eq!(drained(&here), (Vec::new(), 0));
    let gone = here.store.tombstone("gone").expect("read");
    assert!(gone.is_some(), "the log was not applied once whole");
}

/// The session has its contents to bring too, and the other machines wait: the
/// rest of a log too long for it comes in the next one. Sabotage: read on
/// whatever the allowance.
#[test]
fn red_team_a_log_too_long_for_a_session_goes_on_in_the_next() {
    let log = a_log(2, 600);
    let here = machine();
    for (bytes, seconds) in [(1, 60), (READING_BYTES, 0)] {
        let before = held(&here);
        let allowance = Allowance {
            until: Instant::now() + Duration::from_secs(seconds),
            bytes,
        };
        let came = read(&here, &[head_of(&log)], allowance, &mut |_, after| {
            Ok(page_of(&log, after))
        })
        .expect("read");
        // Out of time before the first page, it asks for none.
        let expected = if seconds == 0 { 0 } else { PAGE };
        assert_eq!(came.read, expected);
        assert_eq!(held(&here), before + expected as u64);
    }
    assert_eq!(drained(&here), (Vec::new(), 600 - 256));
}

/// A peer that says a log is endless, or serves the same page for ever, or
/// other than what was asked, ends its own reading; and what it said is not
/// waited for. Sabotage: ask again after a page that brought nothing; wait for
/// what a peer that has no more had said.
#[test]
fn red_team_a_peer_that_lies_about_a_log_holds_nothing() {
    let log = a_log(2, 300);
    let endless = Head {
        length: u64::MAX,
        head: ObjectId::from_bytes([9; 32]),
        ..head_of(&log)
    };
    let stranger = a_log(5, 3);
    let lies: [Lie<'_>; 4] = [
        ("no more", &|after| page_of(&log, after)),
        ("the same page", &|after| {
            page_of(&log, after.filter(|_| false))
        }),
        ("its end again", &|after| match after {
            None => page_of(&log, None),
            Some(_) => vec![log[PAGE - 1].clone()],
        }),
        ("another log", &|after| match after {
            None => page_of(&log, None),
            Some(_) => stranger.clone(),
        }),
    ];
    for (lie, answer) in lies {
        let here = machine();
        let mut asked = 0;
        read(&here, &[endless], plenty(), &mut |_, after| {
            asked += 1;
            assert!(asked < 10, "{lie}: held for ever");
            Ok(answer(after))
        })
        .expect("read");
        assert_eq!(drained(&here).1, 0, "{lie}: waited for");
        let heads = here.vault.heads_for(here.store.owner()).expect("heads");
        assert_eq!(heads.len(), 1, "{lie}: something nobody asked for");
    }
}

/// Any device key can sign a chain in the account's name, as long as it likes.
/// One of a machine that is not on the roster is applied to nothing: a page of
/// it a session, as ever, and nothing waits for it. Sabotage: read every chain
/// whole.
#[test]
fn red_team_a_strangers_long_log_is_not_read_whole() {
    let (log, short) = (a_log(5, 600), a_log(2, 3));
    let here = machine();
    let sibling = device(2).device_id();
    here.store.admit_member(&sibling, false).expect("roster");
    let heads = [head_of(&log), head_of(&short)];
    let came = read(&here, &heads, plenty(), &mut |device, after| {
        let of = if device == sibling { &short } else { &log };
        Ok(page_of(of, after))
    })
    .expect("read");
    assert_eq!(came.read, PAGE + 3);
    assert_eq!(drained(&here).1, 0);
    let gone = here.store.tombstone("gone").expect("read");
    assert!(gone.is_some(), "the sibling's log waited for a stranger's");
}

/// Second audit, 2026-12-26: a host names as many devices as it likes, each
/// with a segment signed by a key made for it, and every one was kept, in
/// memory and on the disk. A few are, a sibling's log coming before its claim
/// now and then. Sabotages: no bound on them; go on with those begun.
#[test]
fn red_team_a_host_that_invents_devices_fills_nothing() {
    let here = machine();
    let sibling = device(2).device_id();
    here.store.admit_member(&sibling, false).expect("roster");
    let mut logs: Vec<_> = (60..160).map(|seed| a_log(seed, 2)).collect();
    logs.push(a_log(2, 3));
    let heads: Vec<_> = logs.iter().map(|log| head_of(log)).collect();
    for _ in 0..2 {
        read(&here, &heads, plenty(), &mut |device, after| {
            let log = logs.iter().find(|log| log[0].device == device);
            Ok(page_of(log.expect("asked of one named"), after))
        })
        .expect("read");
    }
    let owner = here.store.owner();
    let held = here.vault.heads_for(owner).expect("heads");
    assert_eq!(held.len(), super::STRANGE_CHAINS + 1);
    let ours = held.iter().find(|(device, _, _)| *device == sibling);
    assert_eq!(ours.map(|(_, _, length)| *length), Some(3));
}
