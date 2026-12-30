//! A file of the account read by another application on a phone, a part at a
//! time and with no copy in clear on the disk.
//!
//! What was opened is read to its end as it was then, whatever the account
//! makes of it meanwhile: the parts of two versions are no file.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use itsanas_node::Node;
use itsanas_store::Layout;

use super::photos::MOST_READ;
use crate::shell::{Answer, Failure};

/// The files open now, by the number given when each was.
static OPEN: Mutex<BTreeMap<u64, (PathBuf, Arc<Layout>)>> = Mutex::new(BTreeMap::new());
static NEXT: AtomicU64 = AtomicU64::new(1);

fn open_now() -> MutexGuard<'static, BTreeMap<u64, (PathBuf, Arc<Layout>)>> {
    OPEN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Open `path`, which is on this phone, to be read: `{"id", "size"}`.
pub fn read_open(node: &Node, path: &str) -> Answer {
    let layout = node
        .store
        .laid_out(path)?
        .ok_or_else(|| Failure::Usage(format!("{path} is not on this phone")))?;
    let size = layout.size;
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    open_now().insert(id, (node.home.clone(), Arc::new(layout)));
    Ok(serde_json::json!({ "id": id, "size": size }).to_string())
}

/// At most `most` bytes from `offset` on of the file opened as `id`.
///
/// # Errors
///
/// When it is not open, or a part of it is no longer here.
pub fn read_opened(node: &Node, id: u64, offset: u64, most: usize) -> Result<Vec<u8>, Failure> {
    let layout = open_now()
        .get(&id)
        .filter(|(home, _)| *home == node.home)
        .map(|(_, layout)| Arc::clone(layout))
        .ok_or_else(|| Failure::Usage("that file is not open".to_owned()))?;
    Ok(node.store.read_at(&layout, offset, most.min(MOST_READ))?)
}

/// The file opened as `id` is read no more.
pub fn read_close(id: u64) {
    open_now().remove(&id);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two files read at once, one of them written again meanwhile, each give
    /// what they were when opened. Sabotage: lay the file out at each part.
    #[test]
    fn a_file_read_by_another_application_is_one_version_to_its_end() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (node, _) =
            Node::create(&dir.path().join("me"), "a passphrase", "camille").expect("node");
        node.store
            .write_file("a.txt", b"first version")
            .expect("write");
        node.store.write_file("b.txt", b"another").expect("write");
        let open = |path: &str| -> u64 {
            let answer = read_open(&node, path).expect("open");
            let answer: serde_json::Value = serde_json::from_str(&answer).expect("JSON");
            answer["id"].as_u64().expect("id")
        };
        let (a, b) = (open("a.txt"), open("b.txt"));
        let part = |id, offset| read_opened(&node, id, offset, 6);
        assert_eq!(part(a, 0).expect("read"), b"first ");
        node.store
            .write_file("a.txt", b"SECOND VERSION")
            .expect("write");
        assert_eq!(part(b, 0).expect("read"), b"anothe");
        assert_eq!(
            part(a, 6).expect("read"),
            b"versio",
            "two versions in one file"
        );
        assert_eq!(part(a, 99).expect("past its end"), b"");
        read_close(a);
        assert!(part(a, 0).is_err(), "closed, it is still read");
        assert!(read_open(&node, "gone.txt").is_err());
        read_close(b);
    }
}
