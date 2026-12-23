//! What a person does on one machine in one sitting, seeing only what that
//! machine shows.

use std::collections::{BTreeMap, BTreeSet};

use itsanas_store::trash::DAY;

use super::fleet::Machine;
use super::model::{Content, Dice, Model};

/// What a person sees as they sit down.
struct Seen {
    files: BTreeMap<String, Content>,
    trashed: BTreeMap<String, Content>,
    touched: BTreeSet<String>,
    /// How many files carry each content.
    copies: BTreeMap<Content, usize>,
}

impl Seen {
    fn at(machine: &Machine) -> Self {
        let files = machine.listed();
        let trashed = machine.trashed();
        let mut copies = BTreeMap::new();
        for content in files.values() {
            *copies.entry(*content).or_default() += 1;
        }
        Self {
            trashed: machine
                .known()
                .into_iter()
                .filter(|(path, _)| trashed.contains(path))
                .collect(),
            touched: BTreeSet::new(),
            files,
            copies,
        }
    }

    /// One of the files shown, touched once in a sitting, whose answer is one.
    fn take(&mut self, model: &Model, dice: &mut Dice) -> Option<(String, Content)> {
        let paths: Vec<&String> = self.files.keys().collect();
        let path = (*dice.pick(&paths)?).clone();
        if self.touched.contains(&path) || !model.may_touch(&path, self.files[&path], &self.files) {
            return None;
        }
        self.touched.insert(path.clone());
        let content = self.files[&path];
        Some((path, content))
    }
}

/// `acts` things done on `machine`; how many there were.
pub(super) fn sitting(machine: &Machine, model: &mut Model, dice: &mut Dice, acts: u64) -> u64 {
    let mut seen = Seen::at(machine);
    let mut deletes = 0;
    for _ in 0..acts {
        match dice.from(0, 99) {
            0..=21 => create(machine, model, dice, &seen),
            22..=55 => edit(machine, model, dice, &mut seen),
            56..=65 => rename(machine, model, dice, &mut seen),
            // Past five at once the folder waits for a person to confirm.
            66..=79 if deletes < 4 => {
                deletes += 1;
                delete(machine, model, dice, &mut seen);
            }
            80..=83 => restore(machine, model, dice, &seen),
            84..=87 => empty(machine, model, dice, &seen),
            88..=93 => free(machine, model, dice, &mut seen),
            94..=95 => keep(machine, model, dice),
            _ => copy(machine, model, dice, &mut seen),
        }
    }
    acts
}

/// Written by a program that writes to the store: the page, a phone, the
/// drive. A segment of its own.
fn write_in_store(machine: &Machine, path: &str, bytes: &[u8]) {
    let store = &machine.node().store;
    store.write_file(path, bytes).expect("write");
    store.flush_segment().expect("flush");
}

fn write_in_folder(machine: &Machine, path: &str, bytes: &[u8]) {
    let real = machine.folder().root().join(path);
    std::fs::create_dir_all(real.parent().expect("a parent")).expect("directory");
    std::fs::write(real, bytes).expect("write");
}

/// A line of the journal a failure is read back with.
fn say(machine: &Machine, model: &Model, act: &str, path: &str) {
    println!("day {}: {}: {act} {path}", model.today, machine.name());
}

fn hash(bytes: &[u8]) -> Content {
    *blake3::hash(bytes).as_bytes()
}

/// `count` edits of a few files, a segment each: a note kept open for months.
pub(super) fn edits(machine: &Machine, model: &mut Model, count: u64) {
    let mut last: Vec<(String, Content)> = Vec::new();
    for edit in 0..count {
        let bytes = model.next_bytes();
        let (path, seen) = match edit % 12 {
            at @ 0..=9 if edit > 12 => {
                let at = usize::try_from(at).expect("a few");
                (last[at].0.clone(), Some(last[at].1))
            }
            _ => (model.new_name(), None),
        };
        write_in_store(machine, &path, &bytes);
        model.wrote(&path, seen, hash(&bytes));
        last.retain(|(known, _)| *known != path);
        last.push((path, hash(&bytes)));
    }
}

/// A new file, one time in four under a name a deleted one had.
fn create(machine: &Machine, model: &mut Model, dice: &mut Dice, seen: &Seen) {
    let ended: Vec<String> = model
        .ended
        .iter()
        .filter(|path| !seen.files.contains_key(*path) && !seen.trashed.contains_key(*path))
        .cloned()
        .collect();
    let path = match dice.pick(&ended) {
        Some(path) if dice.one_in(4) => path.clone(),
        _ => model.new_name(),
    };
    say(machine, model, "creates", &path);
    let bytes = model.next_bytes();
    if dice.one_in(2) {
        write_in_folder(machine, &path, &bytes);
    } else {
        write_in_store(machine, &path, &bytes);
    }
    model.wrote(&path, None, hash(&bytes));
}

/// Another content at a path this machine shows, current or not.
fn edit(machine: &Machine, model: &mut Model, dice: &mut Dice, seen: &mut Seen) {
    let Some((path, content)) = seen.take(model, dice) else {
        return;
    };
    let held = machine.node().store.stat(&path).expect("stat").is_some();
    // Only what is here is opened and saved again.
    if !held {
        return;
    }
    say(machine, model, "edits", &path);
    let bytes = model.next_bytes();
    let real = machine.folder().root().join(&path);
    if real.exists() && dice.one_in(2) {
        std::fs::write(real, &bytes).expect("write");
    } else {
        write_in_store(machine, &path, &bytes);
    }
    model.wrote(&path, Some(content), hash(&bytes));
}

/// An edit on disk no look has seen when the next round begins.
pub(super) fn save_late(machine: &Machine, model: &mut Model, dice: &mut Dice) {
    let mut seen = Seen::at(machine);
    let Some((path, content)) = seen.take(model, dice) else {
        return;
    };
    let real = machine.folder().root().join(&path);
    if !real.exists() || !model.may_save_late(&path, content) {
        return;
    }
    say(machine, model, "saves late", &path);
    let bytes = model.next_bytes();
    std::fs::write(real, &bytes).expect("write");
    model.wrote(&path, Some(content), hash(&bytes));
}

fn rename(machine: &Machine, model: &mut Model, dice: &mut Dice, seen: &mut Seen) {
    let Some((path, content)) = seen.take(model, dice) else {
        return;
    };
    let held = machine.node().store.stat(&path).expect("stat").is_some();
    // Deleted for good elsewhere, a file only listed here may be on no machine
    // any more; and of two edits apart, one goes with the name.
    if !held && (!model.live.contains_key(&path) || model.apart.contains_key(&path)) {
        return;
    }
    let to = model.new_name();
    say(machine, model, &format!("renames to {to}"), &path);
    let real = machine.folder().root().join(&path);
    // Moved in the folder, one of two files alike reads as a delete and a
    // new file: its old name would be in the trash.
    if real.exists() && seen.copies[&content] == 1 && dice.one_in(2) {
        let there = machine.folder().root().join(&to);
        std::fs::create_dir_all(there.parent().expect("a parent")).expect("directory");
        std::fs::rename(real, there).expect("rename");
    } else {
        crate::phone::rename(machine.node(), &path, &to)
            .unwrap_or_else(|failure| panic!("rename: {}", failure.message()));
    }
    if held {
        model.renamed(&path, &to, content);
    } else {
        model.renamed_unheld(&path, &to, content);
    }
}

fn copy(machine: &Machine, model: &mut Model, dice: &mut Dice, seen: &mut Seen) {
    let Some((path, content)) = seen.take(model, dice) else {
        return;
    };
    let Some(bytes) = machine.node().store.read_file(&path).expect("read") else {
        return;
    };
    *seen.copies.entry(content).or_default() += 1;
    let to = model.new_name();
    say(machine, model, &format!("copies to {to}"), &path);
    write_in_store(machine, &to, &bytes);
    model.wrote(&to, None, content);
}

/// Into the trash from the folder or from an application, or deleted for good
/// at once: its days in the trash over, or by a program that keeps no trash.
fn delete(machine: &Machine, model: &mut Model, dice: &mut Dice, seen: &mut Seen) {
    let Some((path, content)) = seen.take(model, dice) else {
        return;
    };
    if model.trashed.contains_key(&path) {
        return;
    }
    let node = machine.node();
    let now = itsanas_store::now_unix();
    let real = machine.folder().root().join(&path);
    let app = |when| {
        itsanas_store::trash::delete(&node.store, &node.vault, &path, when).expect("delete");
    };
    // Of two edits made apart, only for good: the trash holds one version.
    let most = if model.apart.contains_key(&path) {
        1
    } else {
        4
    };
    let way = dice.from(0, most);
    say(machine, model, &format!("deletes ({way})"), &path);
    match way {
        0 => {
            app(now - 31 * DAY);
            model.removed(&path, content);
        }
        1 => {
            itsanas_store::remove_known(&node.store, &node.vault, &path).expect("remove");
            node.store.flush_segment().expect("flush");
            model.removed(&path, content);
        }
        2 | 3 if real.exists() => {
            std::fs::remove_file(real).expect("remove");
            model.trash(&path, content);
        }
        _ => {
            app(now);
            model.trash(&path, content);
        }
    }
}

/// Out of the trash, by a person who heard of its last delete: a file somebody
/// deleted again meanwhile stays there, and one machine shows it so already.
fn restore(machine: &Machine, model: &mut Model, dice: &mut Dice, seen: &Seen) {
    let mut there = in_both_trashes(model, seen);
    let node = machine.node();
    let shared = itsanas_store::deletion::shared(&node.store, &node.vault).expect("trash");
    there.retain(|path| shared[path].due >= model.last_trashed[path] + 30 * DAY);
    if let Some(path) = dice.pick(&there) {
        say(machine, model, "restores", path);
        crate::phone::trash_restore_in(machine.node(), path)
            .unwrap_or_else(|failure| panic!("restore: {}", failure.message()));
        model.restored(path);
    }
}

/// Deleted for good out of the trash, once thirty days went by or sooner.
fn empty(machine: &Machine, model: &mut Model, dice: &mut Dice, seen: &Seen) {
    let mut there = in_both_trashes(model, seen);
    let old = |path: &String| model.trashed[path].1 + 30 <= model.today;
    let picked = dice.pick(&there).cloned();
    there.retain(old);
    there.extend(picked);
    there.sort();
    there.dedup();
    if there.is_empty() {
        return;
    }
    say(machine, model, "empties", &there.join(", "));
    crate::phone::trash_delete_many(machine.node(), &there)
        .unwrap_or_else(|failure| panic!("empty: {}", failure.message()));
    for path in there {
        let content = model.trashed[&path].0;
        model.removed(&path, content);
    }
}

/// Deleted here or elsewhere, still so, and shown so here at that version.
fn in_both_trashes(model: &Model, seen: &Seen) -> Vec<String> {
    let trashed = model.trashed.iter();
    trashed
        .filter(|(path, (content, _))| seen.trashed.get(*path) == Some(content))
        .map(|(path, _)| path.clone())
        .collect()
}

/// Off this machine, in the account still.
fn free(machine: &Machine, model: &Model, dice: &mut Dice, seen: &mut Seen) {
    if let Some((path, _)) = seen.take(model, dice)
        && machine.folder().root().join(&path).exists()
    {
        say(machine, model, "frees", &path);
        // Refused for a file whose store moved on in this very sitting.
        let _ = crate::freeing::free(machine.node(), &path);
    }
}

/// Back on this machine; the next session brings what left it.
fn keep(machine: &Machine, model: &Model, dice: &mut Dice) {
    let store = &machine.node().store;
    let freed: Vec<String> = itsanas_store::freed::list(store.root())
        .into_iter()
        .collect();
    if let Some(path) = dice.pick(&freed) {
        say(machine, model, "keeps again", path);
        itsanas_folder::Folder::keep_here(store, path).expect("keep");
    }
}
