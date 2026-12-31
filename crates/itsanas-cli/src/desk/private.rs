//! What the page and the command ask about private folders
//! (`docs/PRIVATE-FOLDERS.md`). The daemon has no key of any: it gives sealed
//! bytes, keeps sealed bytes, and moves one file in or out with that file's own
//! key, which comes unsaid ([`super::Unsaid`]).

use std::io::{Seek as _, SeekFrom};
use std::path::PathBuf;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as BASE64;
use itsanas_crypto::folder::{self, FileKey, RandomId, SEALED_RECORD};
use itsanas_store::private::{self, Folder, Title};
use serde_json::{Value, json};

use super::{Ask, answers::usage};
use crate::failure::{Answer, Failure};
use crate::node::Node;
use crate::phone;

mod elsewhere;

/// Where sealed content waits in the node's home until it is a file of the
/// account.
const STAGED: &str = "private-staged";

/// How many records one answer carries: two megabytes of a film.
const RECORDS: usize = 32;

fn failed(error: &dyn std::fmt::Display) -> Failure {
    Failure::Usage(error.to_string())
}

/// Where the sealed content named `word` waits. A name and never a path: the
/// daemon reads what is there.
pub(crate) fn staged(node_home: &std::path::Path, word: &str) -> Result<PathBuf, Failure> {
    private::id_from(word).ok_or_else(|| usage("that is no name of a sealed content"))?;
    let dir = node_home.join(STAGED);
    std::fs::create_dir_all(&dir).map_err(|error| failed(&error))?;
    Ok(dir.join(word))
}

/// What a move left half done, a day old or more: sealed, and of no use.
fn clear_staged(home: &std::path::Path) {
    const DAY: std::time::Duration = std::time::Duration::from_secs(86_400);
    for left in std::fs::read_dir(home.join(STAGED))
        .into_iter()
        .flatten()
        .flatten()
    {
        let age = left.metadata().and_then(|meta| meta.modified());
        if age.is_ok_and(|at| at.elapsed().is_ok_and(|age| age > DAY)) {
            let _ = std::fs::remove_file(left.path());
        }
    }
}

fn text<'v>(value: &'v Value, key: &str) -> Result<&'v str, Failure> {
    value[key]
        .as_str()
        .ok_or_else(|| usage(&format!("`{key}` is missing")))
}

fn bytes(value: &Value, key: &str) -> Result<Vec<u8>, Failure> {
    BASE64
        .decode(text(value, key)?)
        .map_err(|_| usage(&format!("`{key}` is cut")))
}

fn title(value: &Value) -> Result<Title, Failure> {
    Ok(match value["title"].as_str() {
        Some(shown) => Title::Shown(shown.to_owned()),
        None => Title::Hidden(bytes(value, "hidden")?),
    })
}

impl Ask {
    /// The answer, when this is a question about private folders.
    pub(super) fn private(&self, node: &Node) -> Option<Answer> {
        Some(match self.what.as_str() {
            "private" => folders(node),
            "private-files" => self.private_id().and_then(|id| files(node, &id)),
            "private-level" => phone::list_at(node, self.field("at").unwrap_or("")),
            "private-open" => self
                .private_path()
                .and_then(|path| phone::bring_here(node, path)),
            "private-part" => self.records(node),
            "private.lock" => self.lock(node),
            "private.new" => private::hide_new(&node.store, &node.vault, self.is("hidden"))
                .map(|()| "{}".to_owned())
                .map_err(|error| failed(&error)),
            "private.put" => self.put(node),
            "private-copies" => self.copies(node),
            "private.take" => self.each(node, take),
            "private.back" => self.each(node, give_back),
            "private.destroy" => destroy_apart(node),
            "private.rename" => self.rename(node),
            "private.delete" => self.delete(node),
            "private.erase" => self.private_id().and_then(|id| {
                private::delete_folder(&node.store, &node.vault, &id)
                    .map(|gone| json!({ "gone": gone }).to_string())
                    .map_err(|error| failed(&error))
            }),
            _ => return None,
        })
    }

    fn private_id(&self) -> Result<RandomId, Failure> {
        private::id_from(self.need("id")?).ok_or_else(|| usage("that is no private folder"))
    }

    /// A file of a private folder: this door gives nothing else of the account.
    fn private_path(&self) -> Result<&str, Failure> {
        let path = self.need("path")?;
        private::object_at(path)
            .map(|_| path)
            .ok_or_else(|| usage("that is no file of a private folder"))
    }

    fn told(&self) -> Result<Value, Failure> {
        let unsaid = self.unsaid.as_ref().map(super::Unsaid::value);
        unsaid.ok_or_else(|| usage("what goes with it is missing"))
    }

    /// The folder this changes, once the asker showed that it opened it: with
    /// the account alone, a program could make a folder open no more.
    fn opened(&self, node: &Node, told: &Value) -> Result<RandomId, Failure> {
        let id = self.private_id()?;
        let proof = bytes(told, "proof")?;
        let known = private::folders(&node.store, &node.vault).map_err(|error| failed(&error))?;
        let locks = known.iter().find(|folder| folder.id == id);
        let proved = locks.is_some_and(|folder| {
            let mut locks = folder.locks.iter();
            locks.any(|(_, lock)| folder::is_proof(lock, &proof))
        });
        if proved {
            Ok(id)
        } else {
            Err(usage("open this private folder first"))
        }
    }

    /// Records of a sealed content, from number `from` on, in base64.
    fn records(&self, node: &Node) -> Answer {
        let from: u64 = self
            .need("from")?
            .parse()
            .map_err(|_| usage("that is no place in a file"))?;
        let at = from.saturating_mul(SEALED_RECORD as u64);
        let most = RECORDS * SEALED_RECORD;
        Ok(BASE64.encode(phone::read_part(node, self.private_path()?, at, most)?))
    }

    fn lock(&self, node: &Node) -> Answer {
        let told = self.told()?;
        let id = self.private_id()?;
        let lock = bytes(&told, "lock")?;
        let known = private::folders(&node.store, &node.vault).map_err(|error| failed(&error))?;
        if known.iter().any(|folder| folder.id == id) {
            self.opened(node, &told)?;
        }
        // Whoever makes a lock holds the key it is for: a lock of another key
        // would close the folder for good.
        if !folder::is_proof(&lock, &bytes(&told, "proof")?) {
            return Err(usage("that lock is of another folder"));
        }
        private::set_lock(&node.store, &node.vault, &id, &title(&told)?, &lock)
            .map_err(|error| failed(&error))?;
        Ok("{}".to_owned())
    }

    /// Make a file of the folder of a content sealed and staged by the asker.
    fn put(&self, node: &Node) -> Answer {
        let id = self.opened(node, &self.told()?)?;
        within(&id, self.need("path")?)?;
        let file = staged(&node.home, self.need("staged")?)?;
        let done = std::fs::File::open(&file)
            .map_err(|error| failed(&error))
            .and_then(|sealed| {
                private::put(&node.store, self.private_path()?, sealed, None)
                    .map_err(|error| failed(&error))
            });
        let _ = std::fs::remove_file(&file);
        done?;
        node.store.flush_segment().map_err(|error| failed(&error))?;
        Ok("{}".to_owned())
    }

    /// Do `one` to every file told, those before a failure staying done: which
    /// failed, and why.
    fn each(
        &self,
        node: &Node,
        one: fn(&Node, &RandomId, &Value) -> Result<Content, Failure>,
    ) -> Answer {
        let told = self.told()?;
        let id = self.opened(node, &told)?;
        clear_staged(&node.home);
        let mut done = 0;
        let mut failed_ones = Vec::new();
        let mut contents = Vec::new();
        for (at, file) in told["files"].as_array().into_iter().flatten().enumerate() {
            match one(node, &id, file) {
                Ok(content) => {
                    done += 1;
                    contents.extend(content);
                }
                Err(why) => failed_ones.push(json!({ "at": at, "why": why.message() })),
            }
        }
        if !contents.is_empty() {
            elsewhere::leave_albums(node, &contents)?;
            phone::thumbs::keep_apart(node, itsanas_store::now_unix())?;
        }
        node.store.flush_segment().map_err(|error| failed(&error))?;
        Ok(json!({ "done": done, "failed": failed_ones }).to_string())
    }

    fn copies(&self, node: &Node) -> Answer {
        let told = self.told()?;
        let paths = told["paths"].as_array().into_iter().flatten();
        let paths: Vec<&str> = paths.filter_map(Value::as_str).collect();
        elsewhere::copies(node, &paths)
    }

    fn rename(&self, node: &Node) -> Answer {
        let told = self.told()?;
        let id = self.opened(node, &told)?;
        let mut moves = Vec::new();
        for pair in told["moves"].as_array().into_iter().flatten() {
            let (from, to) = (text(pair, "from")?, text(pair, "to")?);
            within(&id, from)?;
            moves.push((from.to_owned(), to.to_owned()));
        }
        let done = private::rename(&node.store, &node.vault, &moves);
        Ok(json!({ "done": done.map_err(|error| failed(&error))? }).to_string())
    }

    fn delete(&self, node: &Node) -> Answer {
        let told = self.told()?;
        let id = self.opened(node, &told)?;
        let mut paths = Vec::new();
        for path in told["paths"].as_array().into_iter().flatten() {
            let path = path.as_str().unwrap_or_default();
            within(&id, path)?;
            paths.push(path.to_owned());
        }
        let done = private::delete(&node.store, &node.vault, &paths);
        Ok(json!({ "done": done.map_err(|error| failed(&error))? }).to_string())
    }
}

/// The content a file had in clear, for what else has to forget it.
type Content = Option<[u8; 32]>;

/// Whether `path` is a file of the folder the asker opened, and not another's.
fn within(id: &RandomId, path: &str) -> Result<RandomId, Failure> {
    private::object_at(path)
        .filter(|(folder, _, _)| folder == id)
        .map(|(_, file, _)| file)
        .ok_or_else(|| usage("that is a file of another folder"))
}

fn folders(node: &Node) -> Answer {
    let known = private::folders(&node.store, &node.vault).map_err(|error| failed(&error))?;
    let row = |folder: &Folder| {
        let lock = |(title, lock): &(Title, Vec<u8>)| match title {
            Title::Shown(title) => json!({ "title": title, "lock": BASE64.encode(lock) }),
            Title::Hidden(title) => {
                json!({ "hidden": BASE64.encode(title), "lock": BASE64.encode(lock) })
            }
        };
        json!({
            "id": private::id_text(&folder.id),
            "locks": folder.locks.iter().map(lock).collect::<Vec<_>>(),
            "files": folder.files,
            "bytes": folder.bytes,
        })
    };
    let hides_new = private::hides_new(&node.store, &node.vault).map_err(|error| failed(&error))?;
    let rows: Vec<Value> = known.iter().map(row).collect();
    Ok(json!({ "folders": rows, "hides_new": hides_new }).to_string())
}

fn files(node: &Node, id: &RandomId) -> Answer {
    let objects = private::objects(&node.store, &node.vault, id).map_err(|error| failed(&error))?;
    let row = |object: &private::Object| {
        json!({
            "path": object.path,
            "size": object.size,
            "modified": object.modified_unix,
            "here": object.here,
        })
    };
    Ok(json!({ "files": objects.iter().map(row).collect::<Vec<_>>() }).to_string())
}

/// Destroy on this machine what the account's key alone opens of the files that
/// went into a private folder.
fn destroy_apart(node: &Node) -> Answer {
    let now = itsanas_store::now_unix();
    phone::thumbs::keep_apart(node, now)?;
    let freed = itsanas_store::apart::destroy(&node.store, &node.vault, now, now);
    let freed = freed.map_err(|error| failed(&error))?;
    Ok(json!({ "freed": freed }).to_string())
}

/// Put the file `from` of the account in a private folder, at `to`: sealed,
/// read back, and only then deleted where it was, unless it changed meanwhile;
/// its places in the shared albums go with it. The content that went.
fn take(node: &Node, id: &RandomId, file: &Value) -> Result<Option<[u8; 32]>, Failure> {
    let (from, to) = (text(file, "from")?, text(file, "to")?);
    within(id, to)?;
    if itsanas_store::deletion::is_reserved(from) {
        return Err(usage("one of the account's own files"));
    }
    let key = FileKey::from_slice(&bytes(file, "key")?).map_err(|error| failed(&error))?;
    let entry = crate::fetching::here(node, from, crate::shell::NO_MACHINE_YET)?;
    let word = private::id_text(&folder::random_id().map_err(|error| failed(&error))?);
    let place = staged(&node.home, &word)?;
    let done = (|| {
        let mut sealed = std::fs::File::options()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&place)
            .map_err(|error| failed(&error))?;
        let mut into = folder::Sealing::new(key.clone(), std::io::BufWriter::new(&mut sealed));
        let known = node.store.read_stream(from, &mut into)?;
        into.finish().map_err(|error| failed(&error))?;
        drop(into);
        if !known {
            return Err(usage("that file is gone"));
        }
        sealed
            .seek(SeekFrom::Start(0))
            .map_err(|error| failed(&error))?;
        // Its date is under its sealed name: this one is of the move.
        private::put(&node.store, to, sealed, None).map_err(|error| failed(&error))
    })();
    let _ = std::fs::remove_file(&place);
    let there = done?;
    // The content of `from` is deleted on the word of this alone.
    let mut again = Reading::new(node, to, &key, there.size)?;
    if again.hash()? != entry.content_hash {
        let _ = private::delete(&node.store, &node.vault, &[to.to_owned()]);
        return Err(usage("what was sealed does not read back"));
    }
    let went = private::went(&node.store, from, &entry).map_err(|error| failed(&error))?;
    if !went {
        let _ = private::delete(&node.store, &node.vault, &[to.to_owned()]);
        return Err(usage("it changed meanwhile: try again"));
    }
    for also in file["also"].as_array().into_iter().flatten() {
        let also = also.as_str().unwrap_or_default();
        let Some(copy) = node.store.stat(also).map_err(|error| failed(&error))? else {
            // Listed here, and on another machine: there is no version to go by.
            if !itsanas_store::deletion::is_reserved(also) {
                itsanas_store::remove_known(&node.store, &node.vault, also)
                    .map_err(|error| failed(&error))?;
            }
            continue;
        };
        if copy.content_hash == entry.content_hash {
            private::went(&node.store, also, &copy).map_err(|error| failed(&error))?;
        }
    }
    phone::thumbs::forget(node, &entry.content_hash);
    Ok(Some(entry.content_hash))
}

/// Have the private file `path` an ordinary one of the account again, at `to`.
fn give_back(node: &Node, id: &RandomId, file: &Value) -> Result<Option<[u8; 32]>, Failure> {
    let (path, to) = (text(file, "path")?, text(file, "to")?);
    let mine = within(id, path)?;
    if itsanas_store::deletion::is_reserved(to) {
        return Err(usage("not a place for a file"));
    }
    let shares = itsanas_store::sharing::Shares::read(&node.store, &node.vault);
    let shares = shares.map_err(|error| failed(&error))?;
    let read = |share: &&itsanas_store::sharing::Share| {
        share.is_read() && crate::sharing::albums::is_under(to, &share.folder)
    };
    if let Some(share) = shares.all().find(read) {
        return Err(usage(&format!(
            "another account reads that folder, move it out to one that is not shared: {}",
            share.name
        )));
    }
    // The names two machines gave it apart go with it, or it would still be in
    // the folder under the other.
    let mut names = vec![path.to_owned()];
    for older in file["older"].as_array().into_iter().flatten() {
        let older = older.as_str().unwrap_or_default();
        if within(id, older)? != mine {
            return Err(usage("that is another file"));
        }
        names.push(older.to_owned());
    }
    let key = FileKey::from_slice(&bytes(file, "key")?).map_err(|error| failed(&error))?;
    let entry = crate::fetching::here(node, path, crate::shell::NO_MACHINE_YET)?;
    let known = itsanas_store::known_at(&node.store, &node.vault, to);
    if known.map_err(|error| failed(&error))?.is_some() {
        return Err(usage("the account has a file of that name"));
    }
    let content = Reading::new(node, path, &key, entry.size)?;
    let made = file["made"].as_u64().filter(|made| *made > 0);
    let written = node.store.write_stream_new(to, content, made);
    if written.map_err(|error| failed(&error))?.is_none() {
        return Err(usage("the account has a file of that name"));
    }
    private::delete(&node.store, &node.vault, &names).map_err(|error| failed(&error))?;
    Ok(None)
}

/// The content of a private file that is here, as it was before it was sealed.
struct Reading<'n> {
    node: &'n Node,
    path: String,
    key: FileKey,
    size: u64,
    next: u64,
    clear: std::collections::VecDeque<u8>,
}

impl<'n> Reading<'n> {
    fn new(node: &'n Node, path: &str, key: &FileKey, size: u64) -> Result<Self, Failure> {
        // Its start opens under this key, or nothing is written of it.
        let mut reading = Self {
            node,
            path: path.to_owned(),
            key: key.clone(),
            size,
            next: 0,
            clear: std::collections::VecDeque::new(),
        };
        reading.more().map_err(|error| failed(&error))?;
        Ok(reading)
    }

    fn more(&mut self) -> std::io::Result<()> {
        let at = self.next * SEALED_RECORD as u64;
        let most = RECORDS * SEALED_RECORD;
        let part = phone::read_part(self.node, &self.path, at, most)
            .map_err(|failure| std::io::Error::other(failure.message()))?;
        if part.is_empty() {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        for record in part.chunks(SEALED_RECORD) {
            let opened = self.key.open(self.next, self.size, record);
            self.clear.extend(opened.map_err(std::io::Error::other)?);
            self.next += 1;
        }
        Ok(())
    }

    fn hash(&mut self) -> Result<[u8; 32], Failure> {
        let mut hasher = blake3::Hasher::new();
        std::io::copy(self, &mut hasher).map_err(|error| failed(&error))?;
        Ok(*hasher.finalize().as_bytes())
    }
}

impl std::io::Read for Reading<'_> {
    fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
        while self.clear.is_empty() && self.next < folder::records(self.size) {
            self.more()?;
        }
        std::io::Read::read(&mut self.clear, into)
    }
}
