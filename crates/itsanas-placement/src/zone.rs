//! Where on Earth a host is, as coarsely as it can be and still mean
//! something: one of six bands of time zones, and what a member may ask of
//! the bands their copies are in.
//!
//! A band is what a machine says of itself, from its own clock settings, and
//! nothing checks it: somebody who travels, or whose clock is set to another
//! country, is in the band they say. So a band is only ever a *preference*:
//! it orders the hosts a chunk is offered to and may ask for one copy more.
//! It never makes a chunk short, never takes a copy away and never lowers a
//! host. A host that says nothing is in no band: it counts as none of the
//! different ones.

use std::collections::BTreeMap;

use itsanas_crypto::DeviceId;

use crate::target::Holding;

/// A band of time zones: below [`BANDS`].
pub type Band = u8;

/// How many bands there are.
pub const BANDS: Band = 6;

/// The band each host of a roster says it is in; a silent one is absent.
pub type Bands = BTreeMap<DeviceId, Band>;

/// The band of a standard offset from UTC, in minutes: the Pacific and the
/// west of America (0), the rest of America (1), the Atlantic and western
/// Europe (2), eastern Europe to the Gulf (3), Asia (4), the far east and
/// Oceania (5). `None` for an offset no place has.
#[must_use]
pub const fn band_of_offset(minutes: i32) -> Option<Band> {
    match minutes.div_euclid(60) {
        -12..=-6 => Some(0),
        -5..=-3 => Some(1),
        -2..=1 => Some(2),
        2..=4 => Some(3),
        5..=8 => Some(4),
        9..=14 => Some(5),
        _ => None,
    }
}

/// Where a member wants the copies of their files.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CopiesWhere {
    /// Anywhere: placement's own order.
    #[default]
    Anywhere,
    /// In this machine's band first.
    Near,
    /// In at least this many different bands, when there are hosts for it.
    Bands(usize),
}

/// The choices a member is offered, with their word in the configuration.
pub const PLACES: [(CopiesWhere, &str); 4] = [
    (CopiesWhere::Anywhere, "anywhere"),
    (CopiesWhere::Near, "near"),
    (CopiesWhere::Bands(2), "2"),
    (CopiesWhere::Bands(3), "3"),
];

impl CopiesWhere {
    /// The word this choice is written as.
    #[must_use]
    pub fn name(self) -> &'static str {
        PLACES
            .iter()
            .find(|(choice, _)| *choice == self)
            .map_or("anywhere", |(_, word)| word)
    }

    /// The choice a word names, or `None`.
    #[must_use]
    pub fn parse(word: &str) -> Option<Self> {
        PLACES
            .iter()
            .find(|(_, name)| *name == word.trim())
            .map(|(choice, _)| *choice)
    }

    /// Put `ranked` (candidates, best first) in this choice's order, keeping
    /// theirs otherwise, and return how many of the first ones each bring a
    /// band `holdings` does not cover yet. `own` is this machine's band.
    pub fn order(
        self,
        holdings: &[Holding<'_>],
        ranked: &mut [Holding<'_>],
        bands: &Bands,
        own: Option<Band>,
    ) -> usize {
        match self {
            Self::Anywhere => 0,
            Self::Near => {
                if own.is_some() {
                    ranked.sort_by_key(|host| bands.get(&host.device).copied() != own);
                }
                0
            }
            Self::Bands(wanted) => {
                let mut kept = apart(holdings, bands);
                let mut new = 0;
                for at in 0..ranked.len() {
                    if kept.len() >= wanted {
                        break;
                    }
                    // One not seen lately would keep a safe chunk waiting for
                    // as long as it is away.
                    if ranked[at].recent && is_apart(&ranked[at], &kept, bands) {
                        kept.push(ranked[at]);
                        ranked[new..=at].rotate_right(1);
                        new += 1;
                    }
                }
                new
            }
        }
    }

    /// Whether the copy on `leaving` is one this choice is kept by: without
    /// it `holdings` would cover fewer bands than asked, and fewer than now.
    #[must_use]
    pub fn needs(self, holdings: &[Holding<'_>], leaving: &DeviceId, bands: &Bands) -> bool {
        let Self::Bands(wanted) = self else {
            return false;
        };
        let without: Vec<Holding<'_>> = holdings
            .iter()
            .filter(|holding| holding.device != *leaving)
            .copied()
            .collect();
        let after = apart(&without, bands).len();
        after < wanted && after < apart(holdings, bands).len()
    }
}

/// One proven holder of another account per band covered, each of an account
/// and a network of its own: three machines of one person, or behind one
/// router, are one place whatever bands they say.
fn apart<'a>(holdings: &[Holding<'a>], bands: &Bands) -> Vec<Holding<'a>> {
    let mut kept = Vec::new();
    for holding in holdings.iter().filter(|held| !held.own && held.proven) {
        if is_apart(holding, &kept, bands) {
            kept.push(*holding);
        }
    }
    kept
}

/// Whether `host` says a band, and shares neither it, nor its account, nor
/// its network with any of `kept`.
fn is_apart(host: &Holding<'_>, kept: &[Holding<'_>], bands: &Bands) -> bool {
    let Some(band) = bands.get(&host.device) else {
        return false;
    };
    !kept.iter().any(|held| {
        bands.get(&held.device) == Some(band)
            || held.account == host.account
            || (host.network.is_some() && held.network == host.network)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{device, user};
    use crate::target::Account;

    fn host(index: u16, account: u8) -> Holding<'static> {
        Holding {
            device: device(index),
            account: Account::Known(user(account)),
            own: false,
            uptime: None,
            proven: true,
            recent: true,
            network: None,
        }
    }

    fn devices(ranked: &[Holding<'_>]) -> Vec<DeviceId> {
        ranked.iter().map(|host| host.device).collect()
    }

    #[test]
    fn the_six_bands_cover_every_offset_a_place_has() {
        for (minutes, band) in [
            (-720, 0),
            (-570, 0),
            (-360, 0),
            (-300, 1),
            (-210, 1),
            (-180, 1),
            (-120, 2),
            (0, 2),
            (60, 2),
            (120, 3),
            (210, 3),
            (270, 3),
            (300, 4),
            (345, 4),
            (525, 4),
            (540, 5),
            (840, 5),
        ] {
            assert_eq!(band_of_offset(minutes), Some(band), "{minutes} minutes");
        }
        assert_eq!(band_of_offset(-780), None);
        assert_eq!(band_of_offset(900), None);
    }

    #[test]
    fn every_place_is_written_and_read_back_as_its_word() {
        for (choice, word) in PLACES {
            assert_eq!(choice.name(), word);
            assert_eq!(CopiesWhere::parse(word), Some(choice));
        }
        assert_eq!(CopiesWhere::parse("4"), None);
        assert_eq!(CopiesWhere::default(), CopiesWhere::Anywhere);
    }

    #[test]
    fn near_tries_this_machines_band_first_and_moves_nobody_without_one() {
        let bands = Bands::from([(device(1), 5), (device(3), 2)]);
        let mut ranked = vec![host(1, 1), host(2, 2), host(3, 3)];
        CopiesWhere::Near.order(&[], &mut ranked, &bands, None);
        assert_eq!(devices(&ranked), [device(1), device(2), device(3)]);
        let new = CopiesWhere::Near.order(&[], &mut ranked, &bands, Some(2));
        assert_eq!(devices(&ranked), [device(3), device(1), device(2)]);
        assert_eq!(new, 0, "near asks for no copy more");
    }

    /// THE ATTACK: one operator says three bands from three machines, to hold
    /// every copy of a member who asked for three. One account, or one
    /// network, is one place. Sabotage: compare the bands alone.
    #[test]
    fn red_team_one_operators_machines_are_one_place_whatever_bands_they_say() {
        let near = |last: u8| {
            crate::Network::of(format!("203.0.113.{last}").parse().expect("address"))
                .expect("network")
        };
        let bands: Bands = (1..=5u8).map(|n| (device(u16::from(n)), n)).collect();
        // 1 to 3: one account. 4 and 5: two accounts behind one router.
        let mut ranked = vec![
            host(1, 1),
            host(2, 1),
            host(3, 1),
            Holding {
                network: Some(near(7)),
                ..host(4, 4)
            },
            Holding {
                network: Some(near(99)),
                ..host(5, 5)
            },
        ];
        let new = CopiesWhere::Bands(3).order(&[], &mut ranked, &bands, None);
        assert_eq!(new, 2, "one person counted as several places");
        assert_eq!(
            devices(&ranked),
            [device(1), device(4), device(2), device(3), device(5)]
        );
    }

    #[test]
    fn a_silent_unproven_or_absent_host_is_no_different_band() {
        let bands = Bands::from([(device(1), 2), (device(2), 2), (device(4), 4)]);
        let held = [
            host(1, 1),
            Holding {
                proven: false,
                ..host(4, 4)
            },
        ];
        // The same band as the one held, and one that says nothing.
        let mut ranked = vec![host(2, 2), host(3, 3)];
        let two = CopiesWhere::Bands(2);
        assert_eq!(two.order(&held, &mut ranked, &bands, None), 0);
        assert_eq!(devices(&ranked), [device(2), device(3)]);
        // One of another band, away: nothing waits for it.
        let away = Holding {
            recent: false,
            ..host(4, 4)
        };
        assert_eq!(two.order(&held[..1], &mut [away], &bands, None), 0);
        // The unproven one covers nothing: another host of its band is new.
        let mut ranked = vec![host(2, 2), host(5, 5)];
        let bands = Bands::from([(device(1), 2), (device(4), 4), (device(5), 4)]);
        assert_eq!(two.order(&held, &mut ranked, &bands, None), 1);
        assert_eq!(devices(&ranked), [device(5), device(2)]);
    }

    #[test]
    fn a_copy_the_choice_is_kept_by_is_not_one_to_let_go() {
        let bands = Bands::from([(device(1), 2), (device(2), 2), (device(3), 5)]);
        let held = [host(1, 1), host(2, 2), host(3, 3)];
        let two = CopiesWhere::Bands(2);
        assert!(two.needs(&held, &device(3), &bands), "the only one there");
        assert!(!two.needs(&held, &device(1), &bands), "another covers it");
        assert!(!CopiesWhere::Anywhere.needs(&held, &device(3), &bands));
        // Already short of what was asked: no worse without a doubled one.
        assert!(!CopiesWhere::Bands(3).needs(&held, &device(1), &bands));
    }
}
