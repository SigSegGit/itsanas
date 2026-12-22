//! The node lock: a long call leaves the node to the others, and rounds take
//! turns.

use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

/// A sync round held the lock for minutes and the app froze behind it (field
/// report 2026-12-06). Sabotage: run `body` under the guard in `phone::with_node`.
#[test]
fn red_team_a_long_call_leaves_the_node_to_the_other_calls() {
    let dir = tempfile::tempdir().unwrap();
    let (node, _) = Node::create(&dir.path().join("me"), "a passphrase", "camille").unwrap();
    *NODE.lock().unwrap() = Some(Arc::new(node));
    let free = with_node(|_| Ok(NODE.try_lock().is_ok())).unwrap();
    *NODE.lock().unwrap() = None;
    assert!(free, "a call held the node lock for its whole length");
}

/// Two rounds asked at once run one after the other. Sabotage: `one_round`
/// runs `body` without taking `ROUND`.
#[test]
fn red_team_two_rounds_asked_at_once_take_turns() {
    static INSIDE: AtomicUsize = AtomicUsize::new(0);
    static MOST: AtomicUsize = AtomicUsize::new(0);
    let threads: Vec<_> = (0..4)
        .map(|_| {
            std::thread::spawn(|| {
                one_round(|| {
                    let now = INSIDE.fetch_add(1, Ordering::SeqCst) + 1;
                    MOST.fetch_max(now, Ordering::SeqCst);
                    std::thread::sleep(std::time::Duration::from_millis(50));
                    INSIDE.fetch_sub(1, Ordering::SeqCst);
                    Ok(())
                })
            })
        })
        .collect();
    for thread in threads {
        thread.join().unwrap().unwrap();
    }
    assert_eq!(MOST.load(Ordering::SeqCst), 1, "two rounds ran at once");
}
