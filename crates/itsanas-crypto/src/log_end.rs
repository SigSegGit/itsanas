//! Where the log of a withdrawn device ends, as its account says it.
//!
//! What the device wrote before it was withdrawn is the account's for good;
//! what it writes after is not. The segment its log had reached tells the two
//! apart: each segment names the one before it, so the last one names them
//! all, and nothing can be put among them later.

use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::identity::{Signature, UserKeys, verify};
use crate::ids::{DeviceId, ObjectId, UserId};

const DOMAIN: &str = "itsanas v1 where a withdrawn log ends";

/// A segment of a device's log, and how many there are up to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct LogEnd {
    pub length: u64,
    pub last: ObjectId,
}

/// The ends the account's machines knew of one withdrawn device's log, signed
/// with the account's key. Several, because each machine had read as far as it
/// had: the farthest one of the chain a machine holds is where it stops.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedEnds {
    pub ends: Vec<LogEnd>,
    signature: Signature,
}

fn payload(owner: UserId, device: DeviceId, ends: &[LogEnd]) -> Vec<u8> {
    let mut out = Vec::with_capacity(64 + ends.len() * 40);
    out.extend_from_slice(owner.as_bytes());
    out.extend_from_slice(device.as_bytes());
    for end in ends {
        out.extend_from_slice(&end.length.to_le_bytes());
        out.extend_from_slice(end.last.as_bytes());
    }
    out
}

impl SignedEnds {
    /// Say with the key of the account `owner` that `device`'s log ends at one
    /// of `ends`.
    #[must_use]
    pub fn sign(owner: &UserKeys, device: DeviceId, ends: Vec<LogEnd>) -> Self {
        let signature = owner.sign(DOMAIN, &payload(owner.user_id(), device, &ends));
        Self { ends, signature }
    }

    /// Check that `owner` said it, of `device`.
    ///
    /// # Errors
    ///
    /// When the signature is another account's, or for another device.
    pub fn verify(&self, owner: UserId, device: DeviceId) -> Result<()> {
        verify(
            owner.as_bytes(),
            DOMAIN,
            &payload(owner, device, &self.ends),
            self.signature,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::MasterSecret;

    /// The end of a log is the account's word about one device. Sabotage: leave
    /// the device out of what is signed.
    #[test]
    fn red_team_where_a_log_ends_is_said_by_its_account_of_one_device() {
        let keys = |byte| UserKeys::derive(&MasterSecret::from_bytes([byte; 32]));
        let device = |byte| DeviceId::from_bytes([byte; 32]);
        let (mine, other) = (keys(1), keys(2));
        let ends = vec![LogEnd {
            length: 3,
            last: ObjectId::from_bytes([7; 32]),
        }];
        let said = SignedEnds::sign(&mine, device(1), ends);
        said.verify(mine.user_id(), device(1)).expect("genuine");
        assert!(said.verify(mine.user_id(), device(2)).is_err());
        assert!(said.verify(other.user_id(), device(1)).is_err());
        let mut longer = said;
        longer.ends[0].length += 1;
        assert!(longer.verify(mine.user_id(), device(1)).is_err());
    }
}
