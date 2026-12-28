//! What the node set aside by "I forgot my passphrase" held alone: brought
//! into the new one, and the old store kept until all of it is.

use std::path::{Path, PathBuf};

use itsanas_crypto::{DeviceId, DeviceKeys, UserId, UserKeys};
use itsanas_store::{Store, TakenOver, Vault, take_over};

use crate::{error::Result, node::Node};

/// Between the name of a home and the time it was set aside.
const SET_ASIDE: &str = ".replaced-";

/// What came of the files that were on this machine alone.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Came {
    /// How many are in the account now.
    pub brought: usize,
    /// How many are still in the old store alone; `None` when it does not read.
    pub left: Option<usize>,
    /// The old store, when it is kept.
    pub kept_in: Option<PathBuf>,
}

/// Where the node at `home` is moved to, beside it, so that it can come back.
pub(crate) fn beside(home: &Path, now: u64) -> PathBuf {
    home.with_file_name(format!("{}{SET_ASIDE}{now}", name_of(home)))
}

fn name_of(home: &Path) -> String {
    home.file_name().map_or_else(
        || "node".to_owned(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// Bring what `aside` holds alone into `node`; `aside` is deleted only once
/// nothing is left there.
pub(crate) fn bring(node: &Node, aside: &Path) -> Came {
    let brought = open_and_bring(node, aside);
    match brought.and_then(|taken| Ok((taken, crate::setup::forgot::finish(node, aside)?))) {
        Ok((TakenOver { brought, left: 0 }, true)) => {
            let _ = std::fs::remove_dir_all(aside);
            Came {
                brought,
                left: Some(0),
                kept_in: None,
            }
        }
        Ok((TakenOver { brought, left }, _)) => Came {
            brought,
            left: Some(left),
            kept_in: Some(aside.to_owned()),
        },
        Err(error) => {
            eprintln!("itsanas: {}: {error}", aside.display());
            Came {
                brought: 0,
                left: None,
                kept_in: Some(aside.to_owned()),
            }
        }
    }
}

fn open_and_bring(node: &Node, aside: &Path) -> Result<TakenOver> {
    let old = open_store(node, aside)?;
    let mut taken = match &old {
        Some(old) => bring_store(node, old)?,
        None => TakenOver::default(),
    };
    // There when the replacement was cut before it was moved, or when it did not
    // say whose it is.
    taken.left += bring_vault(node, &aside.join("vault"))?;
    // Last: the logs it knew the ends of may have come with that vault.
    if let Some(old) = &old {
        taken.left += usize::from(!node.take_withdrawals_of(old)?);
    }
    Ok(taken)
}

fn open_store(node: &Node, aside: &Path) -> Result<Option<Store>> {
    let at = Node::store_path(aside);
    if !at.is_dir() {
        return Ok(None);
    }
    let user = UserKeys::derive(node.user.master());
    Ok(Some(Store::open(at, user, DeviceKeys::generate()?)?))
}

fn bring_store(node: &Node, old: &Store) -> Result<TakenOver> {
    let now = itsanas_discover::now_unix();
    let room = || room_at(&node.home);
    Ok(take_over(&node.store, &node.vault, old, room, now)?)
}

fn room_at(path: &Path) -> Option<u64> {
    fs4::available_space(path)
        .ok()
        .map(|free| free.saturating_sub(itsanas_node::pledges::RESERVE))
}

/// Bring into `node`'s vault what the one in `from` holds for the account's
/// other machines and for other people; answers how many things are left there
/// alone. `from` is not written.
///
/// # Errors
///
/// When either vault cannot be read or written.
pub(crate) fn bring_vault(node: &Node, from: &Path) -> Result<usize> {
    if !from.join("vault.redb").is_file() {
        return Ok(0);
    }
    let old = Vault::open(from)?;
    let owners = old.owners()?;
    if owners.is_empty() {
        return Ok(0);
    }
    if node.away {
        // This one is thrown away when its disk is back.
        return Ok(1);
    }
    let mut left = 0;
    for owner in owners {
        for chunk in old.chunks_for(owner)? {
            if node.vault.has_chunk(owner, &chunk)? {
                continue;
            }
            // One damaged there is no copy of anything.
            let Some(sealed) = old.get_chunk(owner, &chunk)? else {
                continue;
            };
            let fits = room_at(&node.vault_dir()).is_none_or(|room| room > sealed.len() as u64);
            if fits {
                node.vault.put_chunk(owner, &chunk, &sealed)?;
            } else {
                left += 1;
            }
        }
        for (device, _, _) in old.heads_for(owner)? {
            left += usize::from(!bring_log(node, &old, owner, device)?);
        }
        for bytes in old.claims_for(owner)? {
            let claim = postcard::from_bytes::<itsanas_coord::claim::SignedClaim>(&bytes);
            if let Ok(claim) = claim
                && node.vault.kept_claim(claim.claim.device)?.is_none()
            {
                node.vault.keep_claim(claim.claim.device, owner, &bytes)?;
            }
        }
    }
    Ok(left)
}

/// Bring one log, a page at a time; false when it is not the one known here.
fn bring_log(node: &Node, old: &Vault, owner: UserId, device: DeviceId) -> Result<bool> {
    let mut after = None;
    loop {
        let page = old.segments_page(owner, device, after, 256, 8 << 20)?;
        let Some(last) = page.last() else {
            return Ok(true);
        };
        after = Some(last.segment_id);
        if node.vault.put_segments(&page)?.1.is_some() {
            return Ok(false);
        }
    }
}

/// Go on with what a node set aside beside this one still holds alone: there
/// may be room now.
pub(crate) fn bring_left(node: &Node) {
    let of_this = format!("{}{SET_ASIDE}", name_of(&node.home));
    let beside = node.home.parent().map(std::fs::read_dir);
    for entry in beside.into_iter().flatten().flatten().flatten() {
        if entry.file_name().to_string_lossy().starts_with(&of_this) {
            let _ = bring(node, &entry.path());
        }
    }
}
