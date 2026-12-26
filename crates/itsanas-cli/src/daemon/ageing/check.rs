//! Every machine against the model: what it lists, what it holds, what its
//! folder shows, and its log.

use std::collections::{BTreeMap, BTreeSet};

use itsanas_store::validate_chain;

use super::fleet::Machine;
use super::model::{Content, Model};

/// A machine that met everybody lists exactly the model's files, reads back
/// every one it holds, shows them in its folder, and has whole chains.
pub(super) fn machine(machine: &Machine, model: &Model, when: &str) {
    listing(machine, model, when);
    let who = format!("{when}, {}", machine.name());
    held(machine, model, &who);
    folder(machine, model, &who);
    chains(machine, &who);
}

/// A machine that heard from everybody lists the model's files and trash, and
/// nothing else.
pub(super) fn listing(machine: &Machine, model: &Model, when: &str) {
    let who = format!("{when}, {}", machine.name());
    let node = machine.node();
    let read = itsanas_store::catalogue(&node.store, &node.vault).expect("listing");
    assert!(read.complete, "{who}: behind {:?}", read.behind);
    same_files(&machine.listed(), &model.live, &who);
    let in_trash = machine.trashed();
    let in_trash: BTreeSet<_> = machine
        .known()
        .into_keys()
        .filter(|path| in_trash.contains(path))
        .collect();
    let must: BTreeSet<_> = model.trashed.keys().cloned().collect();
    assert_eq!(in_trash, must, "{who}: another trash than the account's");
}

/// The two listings are one, or what differs is said by name.
fn same_files(listed: &BTreeMap<String, Content>, must: &BTreeMap<String, Content>, who: &str) {
    let lost: Vec<_> = must
        .iter()
        .filter(|(path, content)| listed.get(*path) != Some(content))
        .map(|(path, _)| (path, listed.contains_key(path)))
        .collect();
    let back: Vec<_> = listed
        .keys()
        .filter(|path| !must.contains_key(*path))
        .collect();
    assert!(
        lost.is_empty() && back.is_empty(),
        "{who}: missing (true: another content is there) {lost:?}; not the account's {back:?}"
    );
}

/// What is here reads back whole, and is all of it on a machine with no limit
/// that freed nothing.
fn held(machine: &Machine, model: &Model, who: &str) {
    let node = machine.node();
    let freed = itsanas_store::freed::list(node.store.root());
    let mut here = 0;
    for (path, content) in &model.live {
        match node.store.read_file(path).expect("read") {
            Some(bytes) => {
                assert_eq!(blake3::hash(&bytes).as_bytes(), content, "{who}: {path}");
                here += 1;
            }
            None => assert!(
                node.config.keep_bytes.is_some() || freed.contains(path),
                "{who}: {path} is listed and its content never came"
            ),
        }
    }
    assert!(here > 0 || model.live.is_empty(), "{who}: holds nothing");
    let report = node.store.verify_integrity(true).expect("verify");
    assert!(report.is_healthy(), "{who}: {report:?}");
}

/// The folder shows each file held and not freed, and nothing else.
fn folder(machine: &Machine, model: &Model, who: &str) {
    let node = machine.node();
    let freed = itsanas_store::freed::list(node.store.root());
    let must: BTreeMap<String, Content> = model
        .live
        .iter()
        .filter(|(path, _)| !freed.contains(*path))
        .filter(|(path, _)| node.store.stat(path).expect("stat").is_some())
        .map(|(path, content)| (path.clone(), *content))
        .collect();
    let folder = machine.folder();
    let shown: BTreeMap<String, Content> = itsanas_folder::scan::scan(folder.root())
        .expect("scan")
        .into_keys()
        .filter(|path| !itsanas_store::deletion::is_reserved(path))
        .map(|path| {
            let bytes = std::fs::read(folder.root().join(&path)).expect("read");
            (path, *blake3::hash(&bytes).as_bytes())
        })
        .collect();
    same_files(&shown, &must, &format!("{who}, in its folder"));
}

/// Each machine's log is whole here and links to its first segment.
fn chains(machine: &Machine, who: &str) {
    let node = machine.node();
    validate_chain(&node.store.segments().expect("segments")).expect("own chain");
    let owner = node.store.owner();
    for (device, _, length) in node.vault.heads_for(owner).expect("heads") {
        let chain = node
            .vault
            .segments_for(owner, device, None, usize::MAX)
            .expect("segments");
        validate_chain(&chain).unwrap_or_else(|error| panic!("{who}: {device}: {error}"));
        assert_eq!(u64::try_from(chain.len()), Ok(length), "{who}: {device}");
    }
}

/// Every file is whole on some machine, the host's among them.
pub(super) fn held_somewhere(machines: &[Machine], model: &Model, when: &str) {
    let node = machines[0].node();
    for path in model.live.keys().chain(model.trashed.keys()) {
        let chunks = itsanas_store::chunks_for(&node.store, &node.vault, path).expect("chunks");
        let chunks = chunks.unwrap_or_else(|| panic!("{when}: no log names {path}"));
        assert!(
            machines
                .iter()
                .any(|machine| machine.has_chunks(&chunks, node.store.owner())),
            "{when}: no machine holds {path} any more"
        );
    }
}

/// What the machines compare in the field (`agreement.rs`) finds no difference
/// between machines that show the same, whatever each lived. A machine whose
/// logs end elsewhere is not compared.
pub(super) fn same_words<'a>(machines: impl IntoIterator<Item = &'a Machine>, when: &str) {
    let mut said = Vec::new();
    for machine in machines {
        let node = machine.node();
        let words = itsanas_store::compared::said(&node.store, &node.vault).expect("read");
        said.push((machine.name(), words.expect("all is sealed")));
    }
    let mut compared = 0;
    for (name, words) in &said[1..] {
        let (first, other) = &said[0];
        if words.logs != other.logs {
            continue;
        }
        compared += 1;
        let (one, two) = (words.groups(), other.groups());
        if let Some(group) = (0..one.len()).find(|at| one[*at] != two[*at]) {
            let paths = words.other_than(group, &other.of_group(group, usize::MAX), false);
            let aside = |path: &String| (words.is_aside(path), other.is_aside(path));
            let paths: Vec<_> = paths.iter().map(|path| (path, aside(path))).collect();
            panic!("{when}: {name} and {first} say something else of {paths:?}");
        }
    }
    assert!(compared > 0, "{when}: no two machines could be compared");
}
