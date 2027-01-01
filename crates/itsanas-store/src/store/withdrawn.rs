//! The log of a device withdrawn from the account: what it wrote before stays
//! the account's, what it writes after is applied by nobody.
//!
//! Refused whole, as it was until 0.1.34, its files could be opened, fetched
//! and received by no machine that had not applied them already, and its
//! deletes reached no other. So a withdrawal says where the log ended
//! ([`LogEnd`]), as far as the machine that signs it had read. Another may have
//! read further before it was signed: it adds the end it knew then, and the
//! farthest one that a chain reaches is where that chain stops. One that stops
//! short of the farthest is from before it, whole.

use itsanas_crypto::{DeviceId, LogEnd, ObjectId};

use super::Store;
use crate::{error::Result, index::Withdrawn, oplog::SegmentEnvelope, vault::Vault};

/// How many ends are kept for one log: one a machine, at most.
const MAX_ENDS: usize = 16;

impl Store {
    /// Mark `device` withdrawn for good at `issued`, its log ending at one of
    /// the ends `said`, or where this machine had read it when it was a member
    /// until now, or `by_me`: the withdrawal is signed here. Answers every end
    /// known. Without a `vault`, its disk away, this machine's own end is for
    /// when it is back.
    ///
    /// Asked again at every round: what is known already is not written.
    ///
    /// # Errors
    ///
    /// If the index or the vault cannot be read or written.
    pub fn withdraw(
        &self,
        vault: Option<&Vault>,
        device: &DeviceId,
        said: &[LogEnd],
        issued: u64,
        by_me: bool,
    ) -> Result<Vec<LogEnd>> {
        let before = self.index.withdrawn(device)?;
        let is_revoked = self.is_revoked(device)?;
        if vault.is_none() && before.is_none() && is_revoked {
            // By an earlier version, which left it to be looked for.
            return Ok(said.to_vec());
        }
        let now = self.known_of(vault, device, said, issued, by_me)?;
        if before.as_ref() != Some(&now) || !is_revoked {
            self.index.withdraw(device, &now)?;
        }
        Ok(now.ends)
    }

    /// What [`Self::withdraw`] writes.
    fn known_of(
        &self,
        vault: Option<&Vault>,
        device: &DeviceId,
        said: &[LogEnd],
        issued: u64,
        by_me: bool,
    ) -> Result<Withdrawn> {
        let before = self.index.withdrawn(device)?;
        let is_first = before.is_none();
        let mut now = before.unwrap_or_else(|| Withdrawn {
            issued,
            ..Withdrawn::default()
        });
        now.ends.extend_from_slice(said);
        if is_first && by_me {
            // Its own word, from before: hosts have the rest. What one that is
            // told of it later has read may be from after.
            let known = self.index.known_heads()?.into_iter();
            now.awaited = known
                .filter(|(of, _)| of == device)
                .map(|(_, length)| length)
                .max()
                .unwrap_or(0);
        }
        if let Some(vault) = vault.filter(|_| !now.settled) {
            now.settled = true;
            let own = if by_me {
                self.held_end(vault, device)?
            } else if !is_first || self.is_member(device)? {
                // Sent here since, it is from after the withdrawal.
                self.end_as_of(vault, device, now.issued)?
            } else if self.is_revoked(device)? {
                // Withdrawn before logs had an end, and maybe pushed to since.
                self.applied_end(vault, device)?
            } else {
                None
            };
            if own.is_some_and(|own| own.length >= now.awaited) {
                now.awaited = 0;
            }
            now.ends.extend(own);
        }
        // The same list on every machine that heard the same.
        now.ends.sort_unstable_by(|a, b| b.cmp(a));
        now.ends.dedup();
        if let Some(vault) = vault {
            self.drop_refuted(vault, device, &mut now.ends)?;
        }
        now.ends.truncate(MAX_ENDS);
        Ok(now)
    }

    /// Drop from `ends`, the farthest first, those the log in `vault` refutes:
    /// it goes that far, and another segment is there. The withdrawn machine
    /// kept the account's key and signs as many as it likes: in the place of
    /// the true one, they had the whole log refused by every machine set up
    /// later. Those past what is held are unproven, and leave half the room.
    fn drop_refuted(&self, vault: &Vault, device: &DeviceId, ends: &mut Vec<LogEnd>) -> Result<()> {
        if ends.len() < 2 {
            return Ok(());
        }
        let held = self.held_end(vault, device)?.map_or(0, |held| held.length);
        let mut kept = Vec::new();
        for end in ends.drain(..) {
            let is_kept = match end.length.checked_sub(1) {
                None => false,
                Some(_) if end.length > held => kept.len() < MAX_ENDS / 2,
                Some(at) => vault.segment_at(self.owner(), *device, at)? == Some(end.last),
            };
            if is_kept {
                kept.push(end);
            }
        }
        *ends = kept;
        Ok(())
    }

    /// The devices withdrawn from this account.
    ///
    /// # Errors
    ///
    /// If the index cannot be read.
    pub fn revoked(&self) -> Result<Vec<DeviceId>> {
        self.index.revoked()
    }

    /// When `device` was withdrawn, `now` when nothing says it, and the ends
    /// known of its log, `vault` looked at when it was not yet. Nothing is
    /// written.
    ///
    /// # Errors
    ///
    /// If the index or the vault cannot be read.
    pub fn withdrawal_of(
        &self,
        vault: &Vault,
        device: &DeviceId,
        now: u64,
    ) -> Result<(u64, Vec<LogEnd>)> {
        let known = self.known_of(Some(vault), device, &[], now, false)?;
        Ok((known.issued, known.ends))
    }

    /// Whether where the log of `device`, withdrawn, ends was looked for here.
    ///
    /// # Errors
    ///
    /// If the index cannot be read.
    pub fn is_log_settled(&self, device: &DeviceId) -> Result<bool> {
        Ok(self
            .index
            .withdrawn(device)?
            .is_some_and(|known| known.settled))
    }

    /// The end of what the vault has of `device`'s log.
    fn held_end(&self, vault: &Vault, device: &DeviceId) -> Result<Option<LogEnd>> {
        let heads = vault.heads_for(self.owner())?.into_iter();
        Ok(heads
            .filter(|(of, _, _)| of == device)
            .map(|(_, last, length)| LogEnd { length, last })
            .next())
    }

    /// The end of what the vault had of `device`'s log at `then`.
    fn end_as_of(&self, vault: &Vault, device: &DeviceId, then: u64) -> Result<Option<LogEnd>> {
        let length = vault.length_as_of(self.owner(), *device, then)?;
        let Some(at) = length.checked_sub(1) else {
            return Ok(None);
        };
        let last = vault.segment_at(self.owner(), *device, at)?;
        Ok(last.map(|last| LogEnd { length, last }))
    }

    /// The end of what this machine applied of `device`'s log while it could:
    /// the last segment with something its index has seen.
    fn applied_end(&self, vault: &Vault, device: &DeviceId) -> Result<Option<LogEnd>> {
        let seen = self.index.newest_seen_of(device)?;
        let marked = self.index.applied_head(device)?;
        let (mut length, mut end) = (0, None);
        let mut opened = Ok(());
        vault.each_segment(self.owner(), *device, |envelope| {
            length += 1;
            let body = match self.open_segment(&envelope) {
                Ok(body) => body,
                Err(error) => {
                    opened = Err(error);
                    return false;
                }
            };
            let was_seen = body.entries.iter().any(|entry| {
                let at = entry.operation.version().get(device);
                at > 0 && at <= seen
            });
            if was_seen || marked == Some(envelope.segment_id) {
                let last = envelope.segment_id;
                end = Some(LogEnd { length, last });
            }
            true
        })?;
        // A chain that does not open is no word of the account.
        Ok(end.filter(|_| opened.is_ok()))
    }

    /// Up to how many segments of `device`'s log are asked for: all of a
    /// member's, those of a withdrawn one up to its farthest end, and `None`
    /// for a device whose log is applied to nothing.
    ///
    /// # Errors
    ///
    /// If the index cannot be read.
    pub fn reads_until(&self, device: &DeviceId) -> Result<Option<u64>> {
        if self.may_apply_chain_of(device)? {
            return Ok(Some(u64::MAX));
        }
        let Some(withdrawn) = self.index.withdrawn(device)? else {
            return Ok(None);
        };
        let ends = withdrawn.ends.iter().map(|end| end.length);
        Ok(ends
            .chain([withdrawn.awaited])
            .max()
            .filter(|until| *until > 0))
    }

    /// How many segments of `device`'s log in `vault`, from its start, this
    /// machine applies: all of a member's, those of a withdrawn one up to the
    /// farthest end this chain reaches, or all of it while it stops short of
    /// them, none of any other.
    ///
    /// # Errors
    ///
    /// If the index or the vault cannot be read.
    pub fn admitted(&self, vault: &Vault, device: &DeviceId) -> Result<u64> {
        if self.may_apply_chain_of(device)? {
            return Ok(u64::MAX);
        }
        let end = self.reached_end(vault, device)?;
        Ok(end.map_or(0, |end| end.length))
    }

    fn reached_end(&self, vault: &Vault, device: &DeviceId) -> Result<Option<LogEnd>> {
        let ends = self.index.withdrawn(device)?.unwrap_or_default().ends;
        // The farthest first.
        let Some(farthest) = ends.first() else {
            return Ok(None);
        };
        // The rest may be nowhere: what is before an end is from before it.
        let held = self.held_end(vault, device)?;
        if held.is_none_or(|held| held.length < farthest.length) {
            return Ok(held);
        }
        for end in ends {
            let Some(at) = end.length.checked_sub(1) else {
                continue;
            };
            if vault.segment_at(self.owner(), *device, at)? == Some(end.last) {
                return Ok(Some(end));
            }
        }
        Ok(None)
    }

    /// Cut `chain`, a run of `device`'s log, after the last segment this
    /// machine may apply; false when it may apply none of it.
    ///
    /// # Errors
    ///
    /// If the index cannot be read.
    pub fn cut_at_its_end(
        &self,
        device: &DeviceId,
        chain: &mut Vec<SegmentEnvelope>,
    ) -> Result<bool> {
        if self.may_apply_chain_of(device)? {
            return Ok(true);
        }
        let ends = self.index.withdrawn(device)?.unwrap_or_default().ends;
        // Whole, and short of the farthest end: see `reached_end`.
        let is_whole = chain.first().is_some_and(|one| one.previous.is_none());
        let is_short = |end: &LogEnd| (chain.len() as u64) < end.length;
        if is_whole && ends.first().is_some_and(is_short) {
            return Ok(true);
        }
        let is_end = |one: &SegmentEnvelope| ends.iter().any(|end| end.last == one.segment_id);
        let Some(at) = chain.iter().rposition(is_end) else {
            return Ok(false);
        };
        chain.truncate(at + 1);
        Ok(true)
    }

    /// More of a withdrawn device's log came: what it had said there was when
    /// it was a member is from before the withdrawal, and ends there.
    ///
    /// # Errors
    ///
    /// If the index or the vault cannot be read or written.
    pub fn note_log_read(&self, vault: &Vault, device: &DeviceId) -> Result<()> {
        let Some(mut withdrawn) = self.index.withdrawn(device)? else {
            return Ok(());
        };
        let Some(held) = self.held_end(vault, device)? else {
            return Ok(());
        };
        if withdrawn.awaited == 0 || held.length > withdrawn.awaited {
            return Ok(());
        }
        if held.length == withdrawn.awaited {
            withdrawn.awaited = 0;
        }
        withdrawn.ends.push(held);
        withdrawn.ends.sort_unstable_by(|a, b| b.cmp(a));
        withdrawn.ends.dedup();
        withdrawn.ends.truncate(MAX_ENDS);
        self.index.withdraw(device, &withdrawn)
    }

    /// The end of each log the vault has for the account, a withdrawn device's
    /// where it stops being applied.
    pub(crate) fn log_ends(&self, vault: &Vault) -> Result<Vec<(DeviceId, ObjectId, u64)>> {
        let mut heads = vault.heads_for(self.owner())?;
        for (device, last, length) in &mut heads {
            if !self.may_apply_chain_of(device)?
                && let Some(end) = self.reached_end(vault, device)?
            {
                (*last, *length) = (end.last, end.length);
            }
        }
        Ok(heads)
    }
}
