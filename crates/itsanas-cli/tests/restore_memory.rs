//! A phone's `get` writes a file to disk a chunk at a time: a 4 GB video
//! restored onto a phone must not need 4 GB of memory (PHONE-LIBRARY.md,
//! part E). The peak resident memory is reset before the restore and read
//! after it, from `/proc` (Linux, where CI runs the suite); elsewhere the
//! memory half is skipped and the content half still runs.

use std::io::Write;

use itsanas_cli::phone::{get_file, put_file};
use itsanas_node::Node;

/// The file restored: large enough that a whole-file buffer cannot hide.
const FILE: usize = 32 * 1024 * 1024;
/// What the restore may add to resident memory: a few chunks, never the file.
const CEILING: u64 = 16 * 1024 * 1024;

/// A line of `/proc/self/status`, in bytes.
fn status(field: &str) -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find(|line| line.starts_with(field))?;
    let kb: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kb * 1024)
}

/// Start the peak resident memory again from what is resident now.
fn reset_peak() -> bool {
    std::fs::write("/proc/self/clear_refs", "5").is_ok()
}

#[test]
fn a_phone_restores_a_large_file_without_holding_it_in_memory() {
    // Not under an emulator: CI's ARM job runs the tests in
    // `qemu-aarch64-static` (`QEMU_LD_PREFIX` set), where sealing 32 MB twice
    // outlasted the three-minute budget, and resident memory there counts the
    // emulator's translated code too (`tests/idle.rs`). The x86 legs run it.
    if std::env::var_os("QEMU_LD_PREFIX").is_some() {
        println!("under an emulator: skipped, the native legs run it");
        return;
    }
    let dir = tempfile::tempdir().expect("tempdir");
    let home = dir.path().join("home");
    let (node, _) = Node::create(&home, "a passphrase", "camille").expect("create");

    // Varied bytes, so the chunks are not one chunk stored once, written a
    // megabyte at a time so this test holds no file-sized buffer itself.
    let source = dir.path().join("video.mp4");
    let mut file = std::fs::File::create(&source).expect("create source");
    let mut hasher = blake3::Hasher::new();
    let mut state: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut block = vec![0u8; 1024 * 1024];
    for _ in 0..FILE / block.len() {
        for byte in &mut block {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            *byte = state.to_le_bytes()[0];
        }
        hasher.update(&block);
        file.write_all(&block).expect("write source");
    }
    drop(file);
    put_file(&node, "Videos/video.mp4", source.to_str().expect("path")).expect("put");
    let expected = hasher.finalize();

    let out = dir.path().join("restored.mp4");
    let measured = reset_peak();
    let before = status("VmRSS:");
    let answer = get_file(&node, "Videos/video.mp4", out.to_str().expect("path")).expect("get");
    let peak = status("VmHWM:");

    assert!(
        answer.contains(&FILE.to_string()),
        "the answer gives the size: {answer}"
    );
    assert_eq!(
        blake3::hash(&std::fs::read(&out).expect("read")),
        expected,
        "the restored file is the file"
    );
    let (true, Some(before), Some(peak)) = (measured, before, peak) else {
        eprintln!("no /proc here: the memory half is skipped");
        return;
    };
    let grew = peak.saturating_sub(before);
    assert!(
        grew < CEILING,
        "restoring a {FILE}-byte file raised resident memory by {grew} bytes: the file was held in memory"
    );
}
