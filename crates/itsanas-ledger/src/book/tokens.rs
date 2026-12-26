//! What a token is worth, and what the house asks for its own room.
//!
//! Everything in the accounts is in tokens. They exist only when the cashier
//! says money came in, at the rate it posted, and are gone once money went
//! out: there is no other way to make one. So what the cashier holds always
//! covers what it would have to give back ([`Totals::covers`]).

use itsanas_crypto::UserId;
use serde::{Deserialize, Serialize};

/// Thousandths of a token.
pub type Amount = u64;
/// One token.
pub const TOKEN: Amount = 1_000;
/// A terabyte, which prices are of.
pub const TB: u64 = 1_000_000_000_000;

/// Millionths of a currency in a cent, times the thousandths of a token.
const CENT: u128 = 10_000 * TOKEN as u128;

/// What tokens are bought with, and paid out in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Currency {
    Eur,
    Usd,
}

impl Currency {
    pub const ALL: [Self; 2] = [Self::Eur, Self::Usd];

    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Eur => "EUR",
            Self::Usd => "USD",
        }
    }

    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let is = |currency: &Self| currency.code().eq_ignore_ascii_case(text);
        Self::ALL.into_iter().find(is)
    }
}

/// What the cashier sells a token for and buys it back at, in millionths of
/// the currency: 1000 is a thousandth of a euro.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rate {
    pub sell: u32,
    pub buy: u32,
}

impl Rate {
    /// Never bought back for more than it is sold, nor sold for more than one
    /// of the currency.
    #[must_use]
    pub const fn is_sound(self) -> bool {
        0 < self.buy && self.buy <= self.sell && self.sell <= 1_000_000
    }

    /// The tokens `cents` buy.
    #[must_use]
    pub fn sold(self, cents: u64) -> Amount {
        tokens(cents, self.sell)
    }

    /// The cents `amount` brings, rounded down.
    #[must_use]
    pub fn bought(self, amount: Amount) -> u64 {
        u64::try_from(u128::from(amount) * u128::from(self.buy) / CENT).unwrap_or(u64::MAX)
    }

    /// Whether going from this rate to `next` moves neither side by more than
    /// a tenth.
    #[must_use]
    pub const fn is_near(self, next: Self) -> bool {
        const fn near(from: u32, to: u32) -> bool {
            let step = from / 10;
            from.abs_diff(to) <= if step == 0 { 1 } else { step }
        }
        near(self.sell, next.sell) && near(self.buy, next.buy)
    }
}

fn tokens(cents: u64, at: u32) -> Amount {
    let whole = u128::from(cents) * CENT / u128::from(at.max(1));
    u64::try_from(whole).unwrap_or(u64::MAX)
}

/// The rate of each currency.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rates {
    pub eur: Rate,
    pub usd: Rate,
}

impl Rates {
    /// A thousandth of a euro, and what that is in dollars.
    #[must_use]
    pub const fn rehearsed() -> Self {
        const fn par(at: u32) -> Rate {
            Rate { sell: at, buy: at }
        }
        Self {
            eur: par(1_000),
            usd: par(1_160),
        }
    }

    #[must_use]
    pub const fn of(&self, currency: Currency) -> Rate {
        match currency {
            Currency::Eur => self.eur,
            Currency::Usd => self.usd,
        }
    }

    pub(super) const fn set(&mut self, currency: Currency, rate: Rate) {
        match currency {
            Currency::Eur => self.eur = rate,
            Currency::Usd => self.usd = rate,
        }
    }
}

/// The rates in force, and the day each last changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Posted {
    pub rates: Rates,
    pub(super) eur_day: u64,
    pub(super) usd_day: u64,
    /// How many rates and tariffs were posted: the next says it.
    pub turn: u32,
}

impl Posted {
    pub(super) const fn first(rates: Rates) -> Self {
        Self {
            rates,
            eur_day: 0,
            usd_day: 0,
            turn: 0,
        }
    }

    pub(super) const fn day(&mut self, currency: Currency) -> &mut u64 {
        match currency {
            Currency::Eur => &mut self.eur_day,
            Currency::Usd => &mut self.usd_day,
        }
    }
}

/// Money of one currency, in cents.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Money {
    pub paid_in: u64,
    pub paid_out: u64,
    /// Asked for, not yet paid out.
    pub owed: u64,
    /// What is left to pay out from.
    pub reserve: u64,
}

/// The sums that must always agree.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Totals {
    /// Every token there is: what members have, and the pot.
    pub supply: Amount,
    pub minted: Amount,
    pub burned: Amount,
    /// Taken back from members, for money on its way to them.
    pub leaving: Amount,
    /// The commission, less what was granted out of it.
    pub pot: Amount,
    /// Lost by hosts that left, for their copies to be had elsewhere.
    pub backed: Amount,
    pub eur: Money,
    pub usd: Money,
}

impl Totals {
    #[must_use]
    pub const fn money(&self, currency: Currency) -> &Money {
        match currency {
            Currency::Eur => &self.eur,
            Currency::Usd => &self.usd,
        }
    }

    pub(super) const fn money_mut(&mut self, currency: Currency) -> &mut Money {
        match currency {
            Currency::Eur => &mut self.eur,
            Currency::Usd => &mut self.usd,
        }
    }

    /// Whether the money there would buy back every token at `rates`.
    #[must_use]
    pub fn covers(&self, rates: &Rates) -> bool {
        let worth: u128 = Currency::ALL
            .into_iter()
            .map(|currency| {
                let money = self.money(currency);
                let cents = u128::from(money.reserve) + u128::from(money.owed);
                cents * CENT / u128::from(rates.of(currency).buy.max(1))
            })
            .sum();
        // A division rounded down for each currency.
        worth + 2 >= u128::from(self.supply) + u128::from(self.leaving)
    }
}

/// What one offers room at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Price {
    /// For a terabyte over a period.
    Asked(Amount),
    /// The house's own room, at its [`Tariff`]: paid by time.
    House,
}

/// From this size on, a terabyte costs this.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Band {
    pub from: u64,
    pub price: Amount,
}

/// The fixed prices of the house, for as many copies as room is rented in at
/// least: each further terabyte costs the same or
/// less, and a year ahead less still.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tariff {
    /// Whose machines are the house's.
    pub host: UserId,
    pub bands: Vec<Band>,
    pub year_off_per_mille: u16,
}

/// Most bands of a tariff.
pub const MAX_BANDS: usize = 8;

impl Tariff {
    /// Whether it begins at nothing, goes up in size and never in price.
    #[must_use]
    pub fn is_sound(&self) -> bool {
        self.bands.len() <= MAX_BANDS
            && self.bands.first().is_some_and(|band| band.from == 0)
            && self
                .bands
                .windows(2)
                .all(|two| two[0].from < two[1].from && two[0].price >= two[1].price)
            && self.bands.iter().all(|band| band.price <= super::MAX_PRICE)
            && self.year_off_per_mille <= 500
    }

    /// What one of the `copies` it is the price of costs, of [`Self::a_period`].
    #[must_use]
    pub fn a_place(&self, bytes: u64, periods: u8, copies: u8) -> Amount {
        self.a_period(bytes, periods) / u64::from(copies.max(1))
    }

    /// What `bytes` cost, all copies together, for each of `periods` paid
    /// ahead.
    #[must_use]
    pub fn a_period(&self, bytes: u64, periods: u8) -> Amount {
        let ends = self.bands.iter().skip(1).map(|band| band.from);
        let whole: u128 = self
            .bands
            .iter()
            .zip(ends.chain([u64::MAX]))
            .map(|(band, end)| {
                let within = bytes.min(end).saturating_sub(band.from);
                u128::from(within) * u128::from(band.price)
            })
            .sum();
        let off = if periods >= super::MAX_PERIODS {
            u128::from(self.year_off_per_mille.min(1_000))
        } else {
            0
        };
        u64::try_from(whole * (1_000 - off) / 1_000 / u128::from(TB)).unwrap_or(u64::MAX)
    }
}
