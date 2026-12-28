//! A withdrawal as the account's machines hand it to each other: the revoked
//! claim, and after it where the withdrawn device's log ends.
//!
//! The end is behind the claim and signed apart, so what reads a claim alone
//! still does: a machine of an earlier version, and a coordinator, which is
//! never handed it.

use std::collections::BTreeSet;

use itsanas_coord::claim::{NodeClaim, SignedClaim};
use itsanas_crypto::{DeviceId, LogEnd, SignedEnds};
use itsanas_net::protocol::MAX_CLAIM_BYTES;
use itsanas_store::Store;

use super::Node;
use crate::error::Result;

/// Most ends one withdrawal carries: what [`MAX_CLAIM_BYTES`] has room for.
const MAX_SAID: usize = 5;

/// The ends that go with the claim in `bytes`; none when it carries none, or
/// ones its account did not sign.
pub(crate) fn ends_in(bytes: &[u8]) -> Vec<LogEnd> {
    let Ok((signed, rest)) = postcard::take_from_bytes::<SignedClaim>(bytes) else {
        return Vec::new();
    };
    let said = postcard::from_bytes::<SignedEnds>(rest);
    said.ok()
        .filter(|said| {
            let claim = &signed.claim;
            claim.revoked && said.verify(claim.owner, claim.device).is_ok()
        })
        .map(|said| said.ends)
        .unwrap_or_default()
}

impl Node {
    /// `claim`, a withdrawal, with `ends` behind it, the farthest first.
    fn with_ends(&self, claim: &SignedClaim, ends: &[LogEnd]) -> Result<Vec<u8>> {
        let mut bytes = postcard::to_stdvec(claim)?;
        let ends: Vec<_> = ends.iter().take(MAX_SAID).copied().collect();
        if !ends.is_empty() {
            let said = SignedEnds::sign(&self.user, claim.claim.device, ends);
            let said = postcard::to_stdvec(&said)?;
            if bytes.len() + said.len() <= MAX_CLAIM_BYTES {
                bytes.extend(said);
            }
        }
        Ok(bytes)
    }

    /// Take `signed`, a withdrawal of a machine of this account that came with
    /// `said`: out of the roster for good, its log applied up to where it
    /// ends, and both kept in the vault for the machines that ask. `by_me`
    /// when it is signed here.
    pub(super) fn take_withdrawal(
        &self,
        signed: &SignedClaim,
        said: &[LogEnd],
        by_me: bool,
    ) -> Result<()> {
        let device = signed.claim.device;
        // Away, its log is on a disk that is not there.
        let vault = (!self.away).then_some(&self.vault);
        let issued = signed.claim.issued_unix;
        let ends = self.store.withdraw(vault, &device, said, issued, by_me)?;
        // The claim kept already, when it is a withdrawal: two of them would
        // replace each other for ever.
        let kept = self.vault.kept_claim(device)?;
        let kept = kept.filter(|(owner, _)| *owner == signed.claim.owner);
        let first = kept
            .as_ref()
            .and_then(|(_, bytes)| postcard::from_bytes::<SignedClaim>(bytes).ok())
            .filter(|first| first.claim.revoked && first.verify_origin().is_ok());
        let bytes = self.with_ends(first.as_ref().unwrap_or(signed), &ends)?;
        if kept.is_none_or(|(_, kept)| kept != bytes) {
            self.vault
                .keep_our_claim(device, signed.claim.owner, &bytes)?;
        }
        Ok(())
    }

    /// Say where the logs end of the machines an earlier version withdrew, which
    /// asked nobody: the others are told of a withdrawal by whoever kept it. And
    /// sign again those this vault has no claim of: made while its disk was
    /// away, they went with the one that stood in for it.
    pub(super) fn settle_withdrawals(&self) -> Result<()> {
        if self.away {
            return Ok(());
        }
        let mut told = BTreeSet::from([self.store.device_id()]);
        for bytes in self.withdrawals()? {
            let Ok(signed) = postcard::from_bytes::<SignedClaim>(&bytes) else {
                continue;
            };
            let device = signed.claim.device;
            if told.insert(device) && !self.store.is_log_settled(&device)? {
                self.take_withdrawal(&signed, &ends_in(&bytes), false)?;
            }
        }
        for device in self.store.revoked()? {
            if !told.contains(&device) {
                self.take_what_was_known(&self.store, device)?;
            }
        }
        Ok(())
    }

    /// Take what `old`, the store of a machine this one replaces, knew of the
    /// logs of withdrawn machines: it alone may say how far one had been
    /// applied. False when this vault's disk is away: `old` is to be kept.
    ///
    /// # Errors
    ///
    /// If a store or the vault cannot be read or written.
    pub fn take_withdrawals_of(&self, old: &Store) -> Result<bool> {
        let withdrawn = old.revoked()?;
        if self.away {
            return Ok(withdrawn.is_empty());
        }
        for device in withdrawn {
            if device != self.store.device_id() {
                self.take_what_was_known(old, device)?;
            }
        }
        Ok(true)
    }

    /// Withdraw `device` here as `by`, a store of this account, knows it.
    fn take_what_was_known(&self, by: &Store, device: DeviceId) -> Result<()> {
        let now = itsanas_store::now_unix();
        let (issued_unix, ends) = by.withdrawal_of(&self.vault, &device, now)?;
        let claim = NodeClaim {
            owner: self.store.owner(),
            device,
            pledged_bytes: 0,
            issued_unix,
            revoked: true,
        };
        self.take_withdrawal(&claim.sign(&self.user), &ends, false)
    }

    /// Where the log of this machine ends now, for whoever withdraws it once
    /// its keys are gone from here.
    ///
    /// # Errors
    ///
    /// If the store cannot be read.
    pub fn log_end(&self) -> Result<Option<LogEnd>> {
        let length = self.store.chain_length()?;
        let last = self.store.head_segment()?;
        Ok(last.map(|last| LogEnd { length, last }))
    }
}

#[cfg(test)]
mod tests {
    use itsanas_crypto::{MasterSecret, ObjectId, UserKeys};

    use super::*;
    use crate::node::tests::PASSPHRASE;

    /// A withdrawal with more ends than it has room for stays in the size a
    /// machine takes, the farthest first, and reads as a plain withdrawal
    /// where only the claim is read. Ends of another account, or put behind the
    /// claim of another device, count for nothing. Sabotage: believe the ends
    /// without their signature.
    #[test]
    fn red_team_where_a_log_ends_goes_behind_the_claim_and_is_signed() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (node, _) =
            Node::create(&dir.path().join("node"), PASSPHRASE, "camille").expect("create");
        let device = itsanas_crypto::DeviceKeys::generate().expect("device");
        let claim = NodeClaim {
            owner: node.store.owner(),
            device: device.device_id(),
            pledged_bytes: u64::MAX,
            issued_unix: u64::MAX,
            revoked: true,
        }
        .sign(&node.user);
        let ends: Vec<LogEnd> = (0..16)
            .map(|at| LogEnd {
                length: u64::MAX - u64::from(at),
                last: ObjectId::from_bytes([at; 32]),
            })
            .collect();
        node.withdrawn_here(&claim, None).expect("withdrawn");
        node.take_withdrawal(&claim, &ends, false).expect("told");
        let kept = node.vault.kept_claim(claim.claim.device).expect("vault");
        let (_, bytes) = kept.expect("kept");
        assert!(bytes.len() <= MAX_CLAIM_BYTES, "{}", bytes.len());
        assert_eq!(ends_in(&bytes), ends[..MAX_SAID]);
        let plain: SignedClaim = postcard::from_bytes(&bytes).expect("as 0.1.34 reads it");
        assert_eq!(plain, claim);

        let alone = postcard::to_stdvec(&claim).expect("encode");
        let theirs = UserKeys::derive(&MasterSecret::generate().expect("master"));
        for said in [
            SignedEnds::sign(&theirs, claim.claim.device, ends[..1].to_vec()),
            SignedEnds::sign(&node.user, node.store.device_id(), ends[..1].to_vec()),
        ] {
            let mut forged = alone.clone();
            forged.extend(postcard::to_stdvec(&said).expect("encode"));
            assert_eq!(ends_in(&forged), []);
        }
    }
}
