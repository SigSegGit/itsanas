//! Who takes part in the agreement, and how many of them it takes.

use itsanas_crypto::DeviceId;
use serde::{Deserialize, Serialize};

use crate::Refused;

/// Most coordinators in one network: each sends every vote to every other.
pub const MAX_SEATS: usize = 16;

/// One coordinator: the key it signs with, and where it answers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seat {
    pub device: DeviceId,
    pub address: String,
}

/// What the seats have to fear from each other.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Trust {
    /// One operator runs them all: a seat may stop, it does not lie. A
    /// majority decides, so three keep working with one down.
    OneOperator,
    /// Several operators: a seat may say one thing here and another there.
    /// More than two thirds decide, so four keep working, and keep agreeing,
    /// with one of them hostile.
    SeveralOperators,
}

/// The seats of a network, in the order of their keys.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seats {
    list: Vec<Seat>,
    trust: Trust,
}

impl Seats {
    /// # Errors
    ///
    /// With no seat, more than [`MAX_SEATS`], or one device seated twice.
    pub fn new(mut list: Vec<Seat>, trust: Trust) -> Result<Self, Refused> {
        list.sort_by_key(|seat| seat.device);
        let seats = Self { list, trust };
        seats.check()?;
        Ok(seats)
    }

    /// What [`Self::new`] ensures, for seats that came over a wire.
    ///
    /// # Errors
    ///
    /// As [`Self::new`], or out of order.
    pub fn check(&self) -> Result<(), Refused> {
        if self.list.is_empty() || self.list.len() > MAX_SEATS {
            return Err(Refused("a network has between 1 and 16 coordinators"));
        }
        if self
            .list
            .windows(2)
            .any(|pair| pair[0].device >= pair[1].device)
        {
            return Err(Refused("a coordinator is seated twice"));
        }
        if self
            .list
            .iter()
            .any(|seat| seat.address.is_empty() || seat.address.len() > 255)
        {
            return Err(Refused("a coordinator has no address"));
        }
        Ok(())
    }

    #[must_use]
    pub fn all(&self) -> &[Seat] {
        &self.list
    }

    #[must_use]
    pub const fn trust(&self) -> Trust {
        self.trust
    }

    #[must_use]
    pub fn holds(&self, device: DeviceId) -> bool {
        self.list.iter().any(|seat| seat.device == device)
    }

    /// How many seats decide: any two such groups share a seat that does not
    /// say one thing to each.
    #[must_use]
    pub fn quorum(&self) -> usize {
        let seats = self.list.len();
        match self.trust {
            Trust::OneOperator => seats / 2 + 1,
            Trust::SeveralOperators => seats - (seats - 1) / 3,
        }
    }

    /// How many seats must say something for one of them to be a seat that
    /// neither stopped nor lies.
    #[must_use]
    pub fn one_sound(&self) -> usize {
        self.list.len() - self.quorum() + 1
    }

    /// Whose turn it is to propose: each height and each round pass it on.
    #[must_use]
    pub fn proposer(&self, height: u64, round: u32) -> DeviceId {
        let turn = height.wrapping_add(u64::from(round)) % self.list.len() as u64;
        self.list[usize::try_from(turn).unwrap_or(0)].device
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn seats(count: u8, trust: Trust) -> Result<Seats, Refused> {
        let seat = |n| Seat {
            device: DeviceId::from_bytes([n; 32]),
            address: format!("c{n}.example:9898"),
        };
        Seats::new((0..count).rev().map(seat).collect(), trust)
    }

    /// Sabotage: a majority for several operators.
    #[test]
    fn red_team_two_decisions_always_share_a_seat_that_does_not_lie() {
        for count in 1..=16u8 {
            for (trust, lying) in [
                (Trust::OneOperator, 0),
                (Trust::SeveralOperators, usize::from(count - 1) / 3),
            ] {
                let seats = seats(count, trust).unwrap();
                let shared = 2 * seats.quorum() - usize::from(count);
                assert!(
                    shared > lying,
                    "{count} {trust:?}: {shared} shared, {lying} lying"
                );
                assert!(
                    usize::from(count) - lying >= seats.quorum(),
                    "{count} {trust:?}: the liars alone stop everything"
                );
                assert!(seats.one_sound() > lying);
            }
        }
        assert_eq!(seats(3, Trust::OneOperator).unwrap().quorum(), 2);
        assert_eq!(seats(4, Trust::SeveralOperators).unwrap().quorum(), 3);
    }

    #[test]
    fn a_coordinator_has_one_seat_and_a_network_few() {
        assert!(seats(0, Trust::OneOperator).is_err());
        assert!(seats(17, Trust::OneOperator).is_err());
        let twice = Seat {
            device: DeviceId::from_bytes([1; 32]),
            address: "a:1".to_owned(),
        };
        assert!(Seats::new(vec![twice.clone(), twice], Trust::OneOperator).is_err());
    }
}
