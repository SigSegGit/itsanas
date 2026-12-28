//! Two accounts and their machines, with real stores and no network between:
//! what each asks the other is answered as the listener would.

mod attacks;
mod bounds;
mod disk;
mod drawn;
mod invited;
mod moving;

use std::collections::BTreeMap;

use itsanas_crypto::{DeviceKeys, MasterSecret, SecretBytes, UserKeys};
use itsanas_net::NetError;
use itsanas_store::{Store, Vault};

use super::*;

pub(super) const FOLDER: &str = "photos";

pub(super) fn keys(account: u8) -> UserKeys {
    UserKeys::derive(&MasterSecret::from_bytes([account; 32]))
}

pub(super) fn id_of(account: u8) -> UserId {
    keys(account).user_id()
}

pub(super) fn name_of(account: u8) -> String {
    format!("user{account}")
}

/// A machine of an account, in a directory of its own.
pub(super) struct Machine {
    pub dir: tempfile::TempDir,
    pub node: Node,
    pub account: u8,
}

pub(super) fn machine(account: u8, device: u8) -> Machine {
    let dir = tempfile::tempdir().expect("tempdir");
    let device = || DeviceKeys::from_seed(&SecretBytes::new([device; 32]));
    let store = Store::open_for_testing(
        dir.path().join("store"),
        keys(account),
        device(),
        itsanas_store::ChunkerConfig::new(4 << 10, 16 << 10, 64 << 10).expect("bounds"),
    )
    .expect("store");
    let node = Node {
        home: dir.path().to_owned(),
        config: crate::Config {
            username: name_of(account),
            ..crate::Config::default()
        },
        store,
        vault: Vault::open(dir.path().join("vault")).expect("vault"),
        device: device(),
        user: keys(account),
        secrets: zeroize::Zeroizing::new(Vec::new()),
        away: false,
    };
    Machine { dir, node, account }
}

/// `other`, asked as its listener is by a confirmed machine of `account`.
pub(super) fn asked(
    other: &Node,
    account: UserId,
    request: &Request,
) -> itsanas_net::Result<Response> {
    match Answers::answer(other, account, request) {
        Response::Refused(why) => Err(NetError::Refused(why)),
        answer => Ok(answer),
    }
}

/// Every account is who it says.
pub(super) fn honest(name: &str) -> Option<UserId> {
    name.strip_prefix("user")?.parse().ok().map(id_of)
}

/// The folder read for no share in particular.
pub(super) const ANY: ShareId = ShareId::from_bytes([0; 16]);

impl Machine {
    pub(super) fn id(&self) -> UserId {
        id_of(self.account)
    }

    /// Take from `other` for one session.
    pub(super) fn takes_from(&self, other: &Self) -> Report {
        self.node.take_shared(
            other.id(),
            &mut |request: &Request| asked(&other.node, self.id(), request),
            &Limits::now(&honest),
        )
    }

    pub(super) fn write(&self, path: &str, content: &[u8]) {
        let node = &self.node;
        node.store.write_file(path, content).expect("write");
        // As every way a file is written does: it leaves the trash.
        itsanas_store::deletion::restore_shared(&node.store, &node.vault, path).expect("restore");
    }

    pub(super) fn delete(&self, path: &str) {
        let now = itsanas_store::now_unix();
        itsanas_store::trash::delete(&self.node.store, &self.node.vault, path, now)
            .expect("delete");
    }

    pub(super) fn share(&self, id: ShareId) -> Share {
        self.shares().get(id).expect("the share").clone()
    }

    pub(super) fn shares(&self) -> Shares {
        Shares::read(&self.node.store, &self.node.vault).expect("shares")
    }

    pub(super) fn agree(&self, share: &Share) {
        sharing::agree(&self.node.store, &self.node.vault, share).expect("agree");
    }

    pub(super) fn stop(&self, id: ShareId) {
        self.agree(&Share {
            stands: false,
            ..self.share(id)
        });
    }

    /// The shared folder at `place` as a person sees it: path and content.
    pub(super) fn shows(&self, place: &str) -> BTreeMap<String, String> {
        let (store, vault) = (&self.node.store, &self.node.vault);
        let folders = sharing::folders(store, vault, &[(ANY, place.to_owned())]).expect("read");
        let rows = &folders.of(ANY).expect("asked for").rows;
        rows.iter()
            .filter_map(|(path, row)| {
                row.now.as_ref()?;
                let content = store
                    .read_file(&format!("{place}/{path}"))
                    .expect("read")
                    .unwrap_or_else(|| b"(not here)".to_vec());
                Some((path.clone(), String::from_utf8_lossy(&content).into_owned()))
            })
            .collect()
    }

    /// Take in the logs `sibling`, a machine of the same account, holds.
    pub(super) fn syncs_from(&self, sibling: &Self) {
        let (here, there) = (&self.node, &sibling.node);
        there.store.flush_segment().expect("flush");
        for address in there.store.blobs().addresses().expect("chunks") {
            if !here.store.has_chunk(&address) {
                let sealed = there.store.blobs().get(&address).expect("read");
                let sealed = sealed.expect("listed");
                here.vault
                    .put_chunk(self.id(), &address, &sealed)
                    .expect("chunk");
            }
        }
        for segment in there.store.segments().expect("segments") {
            // One it has already is refused as out of its chain.
            let _ = here.vault.put_segment(&segment);
        }
        for (device, _, _) in there.vault.heads_for(self.id()).expect("heads") {
            if device != here.store.device_id() {
                let chain = there
                    .vault
                    .segments_for(self.id(), device, None, usize::MAX);
                for segment in chain.expect("chain") {
                    let _ = here.vault.put_segment(&segment);
                }
            }
        }
        itsanas_net::drain_vault(&here.store, &here.vault).expect("drain");
        // What only a round with a peer brings (`keeping::round`).
        itsanas_store::follow_edits(&here.store, &here.vault).expect("follow");
        for path in absent(here) {
            let chunks = itsanas_store::chunks_for(&here.store, &here.vault, &path);
            for address in chunks.expect("chunks").unwrap_or_default() {
                if let Some(sealed) = there.store.blobs().get(&address).expect("read") {
                    here.store.accept_chunk(&address, &sealed).expect("accept");
                }
            }
            itsanas_store::keep_from_here(&here.store, &here.vault, &path).expect("keep");
        }
    }
}

/// The files listed there and not held.
fn absent(node: &Node) -> Vec<String> {
    let listed = itsanas_store::catalogue(&node.store, &node.vault).expect("list");
    let absent = |file: &itsanas_store::Known| file.presence == itsanas_store::Presence::Absent;
    let files = listed.files.into_iter().filter(absent);
    files.map(|file| file.path).collect()
}

/// A gives its folder to B, which accepts: the two sides, as rows.
pub(super) fn shared(from: &Machine, to: &Machine, may_edit: bool) -> (Share, Share) {
    let given = Share {
        id: ShareId::random().expect("random"),
        side: Side::Gives,
        account: to.id(),
        name: name_of(to.account),
        folder: FOLDER.to_owned(),
        may_edit,
        stands: true,
    };
    let taken = Share {
        side: Side::Takes,
        account: from.id(),
        name: name_of(from.account),
        folder: place_for(&name_of(from.account), FOLDER),
        ..given.clone()
    };
    from.agree(&given);
    to.agree(&taken);
    (given, taken)
}
