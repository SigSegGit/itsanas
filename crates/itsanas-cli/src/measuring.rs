//! What a large account costs, measured: the figures of ROADMAP, M11.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use itsanas_crypto::{ChunkId, DeviceKeys, ObjectId, SecretBytes};
use itsanas_net::session;
use itsanas_store::{FileEntry, LogEntry, Operation, SegmentEnvelope, VersionVector};

use crate::node::Node;

/// How many files one segment of the sibling's log names.
const A_SEGMENT: u64 = 50;

/// The sibling whose log is most of the account.
struct Sibling<'a> {
    node: &'a Node,
    keys: DeviceKeys,
    written: u64,
    last: Option<ObjectId>,
}

impl Sibling<'_> {
    /// Its next segment: one photo of 3 MB for each document. The names.
    fn seals(&mut self, files: u64) -> Vec<String> {
        let me = self.keys.device_id();
        let mut names = Vec::new();
        let mut entries = Vec::new();
        for _ in 0..files {
            self.written += 1;
            let at = self.written;
            let (path, chunks) = if at.is_multiple_of(2) {
                (format!("Photos/2026/{:02}/IMG_{at:06}.jpg", at % 12), 48)
            } else {
                (format!("Documents/{}/letter {at}.txt", at % 40), 1)
            };
            let hash = *blake3::hash(path.as_bytes()).as_bytes();
            let entry = FileEntry {
                size: chunks * 65_536,
                modified_unix: 1_700_000_000 + at,
                content_hash: hash,
                chunks: (0..chunks)
                    .map(|chunk| {
                        ChunkId::from_bytes(
                            *blake3::hash(&[at, chunk].map(u64::to_le_bytes).concat()).as_bytes(),
                        )
                    })
                    .collect(),
                version: VersionVector::default().advanced(me, at),
                author: me,
            };
            names.push(path.clone());
            entries.push(LogEntry {
                sequence: at,
                recorded_unix: 1_700_000_000 + at,
                operation: Operation::Upsert { path, entry },
            });
        }
        let user = &self.node.user;
        let segment = SegmentEnvelope::create(
            user.oplog_root(),
            user.user_id(),
            &self.keys,
            self.last,
            entries,
        )
        .expect("segment");
        self.last = Some(segment.segment_id);
        self.node.vault.put_segment(&segment).expect("put");
        names
    }
}

fn phase<T>(name: &str, run: impl FnOnce() -> T) -> T {
    println!("PHASE {name}");
    std::thread::sleep(Duration::from_millis(400));
    let began = Instant::now();
    let done = run();
    println!("DONE {name} {:.3} s", began.elapsed().as_secs_f64());
    done
}

/// Prints seconds; peak memory is read from outside, phase by phase. Run it
/// with `cargo test --release -p itsanas-cli --lib measure_ -- --ignored
/// --nocapture`, `ITSANAS_MEASURE_FILES` files.
#[test]
#[ignore = "a measurement, not a check: ROADMAP, M11"]
fn measure_a_large_account_of_two_devices() {
    let files: u64 = std::env::var("ITSANAS_MEASURE_FILES")
        .ok()
        .and_then(|count| count.parse().ok())
        .unwrap_or(2_000);
    let dir = tempfile::tempdir().expect("tempdir");
    let made = Node::create(&dir.path().join("me"), "a passphrase for a test", "camille");
    let (node, _) = made.expect("create");
    let mut sibling = Sibling {
        node: &node,
        keys: DeviceKeys::from_seed(&SecretBytes::new([0x92; 32])),
        written: 0,
        last: None,
    };
    let member = sibling.keys.device_id();
    node.store.admit_member(&member, false).expect("roster");
    let mut left = BTreeSet::new();
    for _ in 0..files / A_SEGMENT {
        left.extend(sibling.seals(A_SEGMENT));
    }
    for at in 0..200_u32 {
        let path = format!("Mine/{at}.txt");
        node.store
            .write_file(&path, path.as_bytes())
            .expect("write");
        if at.is_multiple_of(2) {
            node.store.flush_segment().expect("flush");
        }
    }
    let drain = |left: &BTreeSet<String>| {
        let report = session::drain_vault_without(&node.store, &node.vault, left);
        assert_eq!(report.expect("drain").deferred, 0);
    };
    let ls = || {
        let text = crate::files::listing(&node, "").expect("ls");
        assert!(text.lines().count() as u64 >= files);
    };
    phase("first replay", || drain(&left));
    phase("ls", ls);
    phase("ls again", ls);
    phase("status", || {
        crate::status::render_status(&node, None).expect("status")
    });
    phase("photos", || crate::phone::photos(&node, 0).expect("photos"));
    phase("duplicates", || {
        crate::duplicates::shown(&node).expect("duplicates")
    });
    phase("a write, then ls", || {
        node.store
            .write_file("Mine/new.txt", b"new")
            .expect("write");
        ls();
    });
    left.extend(sibling.seals(1));
    phase("replay of one new segment", || drain(&left));
    phase("ls after it", ls);
    phase("replay of nothing", || drain(&left));
}
