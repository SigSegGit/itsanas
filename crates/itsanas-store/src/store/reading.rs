//! A long log on its way here, of which only the start has come.
//!
//! The start of a log says what the account was: files deleted since are in it
//! and their deletes are not. A machine restored from nothing, or away for
//! months, reads thousands of segments, over several sessions when the network
//! cuts, and what it applied in between put those files back in its folder.

use std::collections::BTreeMap;

use itsanas_crypto::DeviceId;

use super::Store;
use crate::{error::Result, vault::Vault};

/// How long after the last segment that came the rest is waited for, in
/// seconds. A peer may say a log is longer than it is, or never come back:
/// past this, what is here is applied, as it was before anything was waited
/// for.
pub const REST_AWAITED_FOR: u64 = 3600;

impl Store {
    /// Segments of long logs came at `now`, and the peer that brought them says
    /// these devices' logs are this long.
    ///
    /// # Errors
    ///
    /// If the index cannot be written.
    pub fn note_reading(&self, lengths: &[(DeviceId, u64)], now: u64) -> Result<()> {
        self.index.set_reading(&(now, lengths.to_vec()))
    }

    /// The devices whose log is still on its way ([`Self::note_reading`]), each
    /// with how many segments are here and how many there are; none once they
    /// have come, or were waited for long enough. What is here of them is
    /// listed, said to be partial, and applied to nothing.
    ///
    /// # Errors
    ///
    /// If the index or the vault cannot be read.
    pub fn still_reading(&self, vault: &Vault, now: u64) -> Result<Vec<(DeviceId, u64, u64)>> {
        let Some((since, lengths)) = self.index.reading()? else {
            return Ok(Vec::new());
        };
        // Either way: a clock put right may leave the note in the future.
        if now.abs_diff(since) >= REST_AWAITED_FOR {
            return Ok(Vec::new());
        }
        let held = self.held_lengths(vault)?;
        let mut rest = Vec::new();
        for (device, said) in lengths {
            let have = held.get(&device).copied().unwrap_or(0);
            if have < said && self.reads_until(&device)?.is_some() {
                rest.push((device, have, said));
            }
        }
        Ok(rest)
    }

    /// How many segments of each device's log are in the vault.
    pub(super) fn held_lengths(&self, vault: &Vault) -> Result<BTreeMap<DeviceId, u64>> {
        let heads = vault.heads_for(self.owner())?.into_iter();
        Ok(heads.map(|(device, _, length)| (device, length)).collect())
    }
}

#[cfg(test)]
mod tests {
    use itsanas_crypto::{DeviceKeys, MasterSecret, SecretBytes, UserKeys};

    use super::*;

    /// The rest of a log is waited for until it comes, and for so long: a peer
    /// that says a log is endless would otherwise have nothing applied here
    /// ever again. Sabotage: wait whatever the time; or wait for nothing.
    #[test]
    fn red_team_the_rest_of_a_log_is_awaited_and_not_for_ever() {
        let dir = tempfile::tempdir().expect("tempdir");
        let user = UserKeys::derive(&MasterSecret::from_bytes([0xE3; 32]));
        let keys = |seed: u8| DeviceKeys::from_seed(&SecretBytes::new([seed; 32]));
        let open = |name: &str, seed: u8| {
            let user = UserKeys::derive(&MasterSecret::from_bytes([0xE3; 32]));
            let config = crate::ChunkerConfig::default();
            Store::open_for_testing(dir.path().join(name), user, keys(seed), config).expect("store")
        };
        let (here, sibling) = (open("here", 1), open("sibling", 2));
        let vault = Vault::open(dir.path().join("vault")).expect("vault");
        let device = sibling.device_id();
        let mut segments = Vec::new();
        for name in ["a", "b"] {
            sibling.write_file(name, name.as_bytes()).expect("write");
            segments.push(sibling.flush_segment().expect("flush").expect("one"));
        }
        assert_eq!(user.user_id(), here.owner());
        assert_eq!(here.still_reading(&vault, 5_000).expect("read"), []);

        vault.put_segment(&segments[0]).expect("put");
        here.note_reading(&[(device, 2)], 5_000).expect("note");
        let rest = |now| here.still_reading(&vault, now).expect("read");
        assert_eq!(rest(5_001), [(device, 1, 2)]);
        assert_eq!(rest(4_000), [(device, 1, 2)], "a clock put right");
        assert_eq!(rest(5_000 + REST_AWAITED_FOR), [], "waited for ever");
        let listing = crate::catalogue(&here, &vault).expect("listing");
        assert!(listing.complete, "years after the note");
        here.note_reading(&[(device, 2)], crate::now_unix())
            .expect("note");
        let listing = crate::catalogue(&here, &vault).expect("listing");
        assert_eq!((listing.complete, listing.behind), (false, vec![device]));

        vault.put_segment(&segments[1]).expect("put");
        assert_eq!(rest(crate::now_unix()), [], "it is all here");
        here.note_reading(&[(device, 3)], crate::now_unix())
            .expect("note");
        here.admit_member(&keys(9).device_id(), false)
            .expect("roster");
        assert_eq!(rest(crate::now_unix()), [], "a machine that is not ours");
    }
}
