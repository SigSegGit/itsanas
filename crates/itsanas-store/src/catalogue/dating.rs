//! The date of a file learnt after the file came.

use super::{after_what_lost, movable, move_all, still_a_file, walk_vault};
use crate::{error::Result, oplog::FileEntry, store::Store, vault::Vault};

/// Give files of the account another date, each `(path, new path, date)`, and
/// that path when it is another one that is free: what an import learns later
/// of a photo. The content is not read, and may be on other machines only.
/// Answers how many there were.
///
/// # Errors
///
/// As [`super::rename_known`].
pub fn date_known(store: &Store, vault: &Vault, dated: &[(String, String, u64)]) -> Result<usize> {
    if dated.is_empty() {
        return Ok(0);
    }
    let latest = &walk_vault(store, vault)?.latest;
    let (mut moves, mut done) = (Vec::new(), 0);
    for (old, new, made) in dated {
        movable(old)?;
        let known = latest.get(old);
        let here = store.stat(old)?;
        let elsewhere = match known {
            Some(known) if here.is_none() => still_a_file(store, old, known)?.cloned(),
            _ => None,
        };
        if let Some(known) = known.filter(|_| here.is_none()) {
            after_what_lost(store, old, known)?;
        }
        let held = here.is_some();
        let Some(entry) = here.or(elsewhere) else {
            continue;
        };
        let entry = FileEntry {
            modified_unix: *made,
            ..entry
        };
        store.place(old, &entry, held, known.map(|known| &known.version))?;
        done += 1;
        let taken = latest.get(new).is_some_and(|there| there.file.is_some());
        if new != old && movable(new).is_ok() && !taken && store.stat(new)?.is_none() {
            moves.push((old.clone(), new.clone()));
        }
    }
    move_all(store, vault, &moves)?;
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalogue::{Presence, catalogue};

    /// A photo whose content is on another machine alone gets its date too, and
    /// is still said to be there. A name already taken keeps its own file.
    /// Sabotage: look at the files here alone.
    #[test]
    fn red_team_a_file_held_elsewhere_gets_its_date_and_stays_there() {
        let dir = tempfile::tempdir().expect("tempdir");
        let user = || {
            let secret = itsanas_crypto::MasterSecret::from_bytes([1; 32]);
            itsanas_crypto::UserKeys::derive(&secret)
        };
        let open = |name: &str, seed: u8| {
            let seed = itsanas_crypto::SecretBytes::new([seed; 32]);
            let device = itsanas_crypto::DeviceKeys::from_seed(&seed);
            let store = Store::open(dir.path().join(name), user(), device).expect("store");
            let vault = Vault::open(dir.path().join(format!("{name}.vault"))).expect("vault");
            (store, vault)
        };
        let ((nas, _), (phone, vault)) = (open("nas", 1), open("phone", 2));
        for (path, content) in [
            ("2026/a.jpg", "a"),
            ("2026/b.jpg", "b"),
            ("2019/b.jpg", "c"),
        ] {
            nas.write_file(path, content.as_bytes()).expect("write");
        }
        let segment = nas.flush_segment().expect("flush").expect("entries");
        vault.put_segment(&segment).expect("segment");
        phone.write_file("2026/here.jpg", b"here").expect("write");
        let day = 1_565_611_200;
        let dated = ["a", "b", "here", "none"].map(|name| {
            let name = format!("{name}.jpg");
            (format!("2026/{name}"), format!("2019/{name}"), day)
        });
        assert_eq!(date_known(&phone, &vault, &dated).expect("date"), 3);
        let files = catalogue(&phone, &vault).expect("list").files;
        let found: Vec<_> = (files.iter())
            .map(|file| (&*file.path, file.modified_unix == day, file.presence))
            .collect();
        assert_eq!(
            found,
            [
                ("2019/a.jpg", true, Presence::Absent),
                ("2019/b.jpg", false, Presence::Absent),
                ("2019/here.jpg", true, Presence::Local),
                ("2026/b.jpg", true, Presence::Absent),
            ]
        );
    }
}
