//! Two accounts and their machines, with real stores and no network between:
//! what each asks the other is answered as the listener would.

mod attacks;
mod drawn;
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
        itsanas_store::ChunkerConfig::default(),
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

impl Machine {
    pub(super) fn id(&self) -> UserId {
        id_of(self.account)
    }

    /// Take from `other` for one session.
    pub(super) fn takes_from(&self, other: &Self) -> Report {
        self.node.take_shared(
            other.id(),
            &mut |request| asked(&other.node, self.id(), request),
            &Limits::now(&honest),
        )
    }

    pub(super) fn write(&self, path: &str, content: &[u8]) {
        self.node.store.write_file(path, content).expect("write");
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
        let folders = sharing::folders(store, vault, &[place.to_owned()]).expect("read");
        let rows = &folders.at(place).expect("asked for").rows;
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
    }
}

/// A gives its folder to B, which accepts: the two sides, as rows.
pub(super) fn shared(giver: &Machine, taker: &Machine, may_edit: bool) -> (Share, Share) {
    let given = Share {
        id: ShareId::random().expect("random"),
        side: Side::Gives,
        account: taker.id(),
        name: name_of(taker.account),
        folder: FOLDER.to_owned(),
        may_edit,
        stands: true,
    };
    let taken = Share {
        side: Side::Takes,
        account: giver.id(),
        name: name_of(giver.account),
        folder: place_for(&name_of(giver.account), FOLDER),
        ..given.clone()
    };
    giver.agree(&given);
    taker.agree(&taken);
    (given, taken)
}
