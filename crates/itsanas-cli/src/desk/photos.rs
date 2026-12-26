//! What the photo gallery of the page asks: the shots, their small pictures,
//! a photo fetched and read part by part, the albums, the look-alikes.
//!
//! The words here hold no dot unless they change the account: a dot has the
//! daemon's loop look at everything again ([`Ask::changes`]).

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as BASE64;
use serde_json::json;

use super::{Ask, answers::usage};
use crate::failure::{Answer, Failure};
use crate::node::Node;
use crate::phone::{self, thumbs};

/// The most small pictures one answer carries.
const MOST_THUMBS: usize = 100;

/// The most bytes of a photo or a film one answer carries.
pub(crate) const PART: usize = 4 * 1024 * 1024;

/// What is being fetched for somebody who looks at it.
static COMING: Mutex<BTreeSet<(PathBuf, String)>> = Mutex::new(BTreeSet::new());

/// One file being fetched, until it is here or could not be.
struct Coming((PathBuf, String));

impl Coming {
    /// `None` when somebody already waits for it: fetched twice at once, a
    /// film would cross the network twice.
    fn first(node: &Node, path: &str) -> Option<Self> {
        let it = (node.home.clone(), path.to_owned());
        let mut coming = COMING.lock().unwrap_or_else(PoisonError::into_inner);
        if !coming.insert(it.clone()) {
            // Not `then_some`: it would make one, whose end waits for this lock.
            return None;
        }
        drop(coming);
        Some(Self(it))
    }
}

impl Drop for Coming {
    fn drop(&mut self) {
        let mut coming = COMING.lock().unwrap_or_else(PoisonError::into_inner);
        coming.remove(&self.0);
    }
}

/// `part` as [`Ask::photos`] wrote it.
pub(crate) fn part_of(answer: &str) -> Result<Vec<u8>, Failure> {
    BASE64
        .decode(answer)
        .map_err(|error| usage(&format!("a part of the photo was cut: {error}")))
}

impl Ask {
    /// What a folder of this computer would bring, or the next stretch of it.
    fn import(&self, node: &Node) -> Answer {
        let go = self.what == "photos.import";
        let into = self.field("into").unwrap_or("");
        let how = (self.is("albums"), go);
        Ok(crate::importing::import(node, self.need("folder")?, into, how)?.to_string())
    }

    /// The answer, when this is a question about photos.
    pub(super) fn photos(&self, node: &Node) -> Option<Answer> {
        Some(match self.what.as_str() {
            "photos" => phone::photos(node, self.utc_offset()),
            "photo-thumbs" => self.thumbs(node),
            "photo-drawn" => self.drawn(node),
            "photo-open" => self.open(node),
            "photo-part" => self.part(node),
            "photos.album" => self
                .need("album")
                .and_then(|asked| phone::album(node, asked)),
            "photo-import" | "photos.import" => self.import(node),
            "photos.trash" => crate::freeing::delete_everywhere_all(node, &self.paths())
                .map(|(gone, days)| json!({ "gone": gone, "days": days }).to_string()),
            "alike" => phone::alike(node, self.utc_offset()),
            "alike-looked" => self
                .need("looks")
                .and_then(|looks| phone::alike_looked(node, looks)),
            "alike-keep" => self
                .need("keys")
                .and_then(|keys| phone::alike_keep(node, keys)),
            _ => return None,
        })
    }

    /// How far the person's clock is ahead of UTC, in seconds.
    pub(super) fn utc_offset(&self) -> i64 {
        const DAY: i64 = 86_400;
        let asked = self.field("utc").and_then(|utc| utc.parse().ok());
        asked.unwrap_or(0).clamp(-DAY, DAY)
    }

    /// The small pictures named in `keys`, one a line: those there are.
    fn thumbs(&self, node: &Node) -> Answer {
        let mut found = serde_json::Map::new();
        let keys = self.field("keys").unwrap_or_default();
        for key in keys.lines().take(MOST_THUMBS) {
            if let Some(picture) = thumbs::get(node, key)? {
                found.insert(key.to_owned(), BASE64.encode(picture).into());
            }
        }
        Ok(serde_json::Value::from(found).to_string())
    }

    /// Small pictures the page has drawn, one a line: its name, then itself.
    fn drawn(&self, node: &Node) -> Answer {
        for line in self.need("pictures")?.lines() {
            let picture = line.split_once(' ').and_then(|(key, picture)| {
                let picture = BASE64.decode(picture).ok()?;
                Some((key, picture))
            });
            let (key, picture) = picture.ok_or_else(|| usage("that is no thumbnail"))?;
            if !picture.starts_with(&[0xff, 0xd8, 0xff]) {
                return Err(usage("a thumbnail is a JPEG"));
            }
            thumbs::put(node, key, &picture)?;
        }
        Ok("{}".to_owned())
    }

    /// The photo or film asked for. No other file of the account is read by
    /// this door: whoever writes in the home can knock at it.
    fn shot(&self) -> Result<&str, Failure> {
        let path = self.need("path")?;
        itsanas_store::gallery::kind(path)
            .map(|_| path)
            .ok_or_else(|| usage("that is neither a photo nor a film"))
    }

    /// Have a photo here to look at, fetched when another machine has it.
    fn open(&self, node: &Node) -> Answer {
        let path = self.shot()?;
        let Some(_coming) = Coming::first(node, path) else {
            return Ok(json!({ "coming": true }).to_string());
        };
        phone::bring_here(node, path)
    }

    /// Bytes of a photo that is here, in base64.
    fn part(&self, node: &Node) -> Answer {
        let at = self.need("at")?.parse();
        let at = at.map_err(|_| usage("that is no place in a file"))?;
        let part = phone::read_part(node, self.shot()?, at, PART)?;
        Ok(BASE64.encode(part))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::PASSPHRASE;

    fn account() -> (tempfile::TempDir, Node) {
        let dir = tempfile::tempdir().expect("tempdir");
        let (node, _) =
            Node::create(&dir.path().join("me"), PASSPHRASE, "camille").expect("create");
        (dir, node)
    }

    fn ask(node: &Node, what: &str, form: &[(&str, &str)]) -> Answer {
        Ask::new(what, form).look(node)
    }

    /// Sabotage: hand the whole file over, or start each part at zero.
    #[test]
    fn a_film_is_read_part_by_part_and_comes_out_whole() {
        let (_dir, node) = account();
        let film: Vec<u8> = (0..=250u8).cycle().take(PART * 2 + 77).collect();
        node.store.write_file("Films/a.mp4", &film).expect("write");
        let mut read = Vec::new();
        loop {
            let at = read.len().to_string();
            let part = ask(&node, "photo-part", &[("path", "Films/a.mp4"), ("at", &at)]);
            let part = part_of(&part.expect("part")).expect("base64");
            assert!(part.len() <= PART, "{} bytes in one answer", part.len());
            if part.is_empty() {
                break;
            }
            read.extend(part);
        }
        assert!(read == film, "what came out is not the film");
    }

    /// The page may store what it drew under a thumbnail's name, and nothing
    /// that a browser would later take for a page. Sabotage: no look at the
    /// first bytes; or the key taken as it comes.
    #[test]
    fn red_team_only_a_jpeg_is_kept_as_a_small_picture_and_only_under_its_name() {
        let (_dir, node) = account();
        let key = thumbs::key(&node, &[7; 32]);
        let jpeg = BASE64.encode([0xff, 0xd8, 0xff, 1, 2, 3]);
        let page = BASE64.encode(b"<script>");
        for refused in [
            format!("{key} {page}"),
            format!("../../keystore.bin {jpeg}"),
            key.clone(),
        ] {
            let said = ask(&node, "photo-drawn", &[("pictures", &refused)]);
            assert!(said.is_err(), "kept: {refused}");
        }
        let line = format!("{key} {jpeg}");
        ask(&node, "photo-drawn", &[("pictures", &line)]).expect("kept");
        let other = thumbs::key(&node, &[8; 32]);
        let found = ask(
            &node,
            "photo-thumbs",
            &[("keys", &format!("{key}\n{other}"))],
        );
        assert_eq!(found.expect("read"), json!({ key: jpeg }).to_string());
    }

    /// Sabotage: open whatever is named.
    #[test]
    fn red_team_no_file_but_a_photo_or_a_film_is_read_by_the_gallery() {
        let (_dir, node) = account();
        node.store
            .write_file("accounts.kdbx", b"secret")
            .expect("write");
        for look in ["photo-open", "photo-part"] {
            let said = ask(&node, look, &[("path", "accounts.kdbx"), ("at", "0")]);
            assert!(said.is_err(), "{look} read it");
        }
    }

    /// Sabotage: fetch it again beside the first.
    #[test]
    fn a_photo_already_being_fetched_is_not_fetched_twice() {
        let (_dir, node) = account();
        node.store.write_file("a.jpg", b"photo").expect("write");
        let open = || ask(&node, "photo-open", &[("path", "a.jpg")]).expect("open");
        let first = Coming::first(&node, "a.jpg").expect("nobody else");
        assert_eq!(open(), r#"{"coming":true}"#);
        drop(first);
        assert_eq!(open(), r#"{"bytes":5}"#);
    }

    /// A page left open looks every few seconds: only an album or a delete
    /// is a change. Sabotage: name a look with a dot.
    #[test]
    fn looking_at_photos_changes_nothing_a_round_looks_at() {
        for look in [
            "photos",
            "photo-thumbs",
            "photo-drawn",
            "photo-open",
            "photo-part",
            "alike",
        ] {
            assert!(!Ask::new(look, &[]).changes(), "{look}");
        }
        for change in ["photos.album", "photos.trash"] {
            assert!(Ask::new(change, &[]).changes(), "{change}");
        }
    }
}
