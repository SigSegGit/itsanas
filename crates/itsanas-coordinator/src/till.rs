//! What the operator decides of the till: who keeps it, what a token is worth
//! and what the house asks for its own room. Filed with the service stopped,
//! like the rest ([`crate::chain`]), and said once it runs.

use itsanas_coord::Directory;
use itsanas_coord::many::fact::What;
use itsanas_crypto::{DeviceId, UserId};
use itsanas_ledger::Entry;
use itsanas_ledger::book::{Amount, Band, Currency, Rate, TB, TOKEN, Tariff};

#[derive(clap::Args, Debug)]
pub(crate) struct TillArgs {
    /// Have another coordinator that votes keep the till, then exit.
    #[arg(long, value_name = "DEVICE")]
    cashier: Option<String>,

    /// What a token is sold for and bought back at, then exit: EUR=0.001/0.00095.
    /// By a tenth at most, once a day, and never more than there is money for.
    #[arg(long, value_name = "CURRENCY=SELL/BUY")]
    rate: Option<String>,

    /// The price of the house, then exit: USER@5000 is, for room on the
    /// machines of USER, 5000 tokens a terabyte a month whatever the size;
    /// USER@0:5000,1:4500 is 4500 for each past the first.
    #[arg(long, value_name = "USER@TOKENS")]
    tariff: Option<String>,

    /// What a year paid ahead takes off the tariff, in thousandths.
    #[arg(long, value_name = "N", requires = "tariff", default_value_t = 150,
          value_parser = clap::value_parser!(u16).range(0..=500))]
    year_off_per_mille: u16,

    /// Give tokens of the commission to a member, then exit: USER=TOKENS/WHY.
    /// WHY is said once: the same again gives nothing.
    #[arg(long, value_name = "USER=TOKENS/WHY")]
    grant: Option<String>,
}

impl TillArgs {
    /// File what was asked; `false` when nothing was.
    pub(crate) fn run(&self, directory: &Directory) -> Result<bool, String> {
        let named = |who: &str| {
            let account = || directory.account(who).ok().flatten();
            who.parse()
                .ok()
                .or_else(|| account().map(|account| account.user.id))
        };
        let entry = if let Some(device) = &self.cashier {
            let device: DeviceId = device
                .parse()
                .map_err(|_| format!("{device:?} is not a device id"))?;
            let chain = directory.chain().map_err(|error| error.to_string())?;
            if !chain.is_some_and(|chain| chain.seats.holds(device)) {
                return Err(format!("{device} is not one of the coordinators that vote"));
            }
            crate::chain::file(directory, What::Cashier(device))?;
            println!("{device} keeps the till from now on");
            return Ok(true);
        } else if let Some(text) = &self.rate {
            rate(text).ok_or_else(|| format!("{text:?} is not like EUR=0.001/0.00095"))?
        } else if let Some(text) = &self.tariff {
            tariff(text, self.year_off_per_mille, &named).ok_or_else(|| {
                format!("{text:?} is not like USER@5000, or USER@0:5000,1:4500 with each size larger and no dearer, and USER the name or the id of a member")
            })?
        } else if let Some(text) = &self.grant {
            grant(text, &named).ok_or_else(|| {
                format!(
                    "{text:?} is not like USER=500/welcome, USER the name or the id of a member"
                )
            })?
        } else {
            return Ok(false);
        };
        directory
            .file_entry(entry)
            .map_err(|error| format!("could not file that: {error}"))?;
        println!("filed");
        Ok(true)
    }
}

/// `0.00095` as millionths.
fn millionths(text: &str) -> Option<u32> {
    let (whole, part) = text.trim().split_once('.').unwrap_or((text.trim(), ""));
    if part.len() > 6 || !part.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let part: u32 = format!("{part:0<6}").parse().ok()?;
    let whole = whole.parse::<u32>().ok()?;
    whole.checked_mul(1_000_000)?.checked_add(part)
}

fn whole_tokens(text: &str) -> Option<Amount> {
    text.trim().parse::<Amount>().ok()?.checked_mul(TOKEN)
}

/// Whose turn it is, is for the coordinator to say when it posts it.
const FILED: u32 = 0;

fn rate(text: &str) -> Option<Entry> {
    let (currency, rates) = text.split_once('=')?;
    let (sell, buy) = rates.split_once('/')?;
    let rate = Rate {
        sell: millionths(sell)?,
        buy: millionths(buy)?,
    };
    rate.is_sound().then_some(Entry::Rate {
        currency: Currency::parse(currency)?,
        rate,
        turn: FILED,
    })
}

/// Who a member is, by name or by id.
type Named<'a> = &'a dyn Fn(&str) -> Option<UserId>;

fn tariff(text: &str, year_off_per_mille: u16, named: Named<'_>) -> Option<Entry> {
    let (host, bands) = text.split_once('@')?;
    let bands = bands.split(',').map(|band| {
        // A price alone is for any size.
        let (from, price) = band.split_once(':').unwrap_or(("0", band));
        Some(Band {
            from: from.trim().parse::<u64>().ok()?.checked_mul(TB)?,
            price: whole_tokens(price)?,
        })
    });
    let tariff = Tariff {
        host: named(host.trim())?,
        bands: bands.collect::<Option<Vec<_>>>()?,
        year_off_per_mille,
    };
    tariff.is_sound().then_some(Entry::Tariff {
        tariff,
        turn: FILED,
    })
}

fn grant(text: &str, named: Named<'_>) -> Option<Entry> {
    let (to, rest) = text.split_once('=')?;
    let (amount, reference) = rest.split_once('/')?;
    if reference.trim().is_empty() {
        return None;
    }
    Some(Entry::Grant {
        to: named(to.trim())?,
        amount: whole_tokens(amount).filter(|amount| *amount > 0)?,
        reference: format!("grant {}", reference.trim()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn red_team_the_till_is_told_only_what_reads_as_a_rate_a_tariff_or_a_gift() {
        let user = itsanas_crypto::UserId::from_bytes([7; 32]);
        let id = user.to_hex();
        let named = |who: &str| who.parse().ok().or_else(|| (who == "ana").then_some(user));
        let said = rate("eur=0.001/0.00095");
        let sound = Rate {
            sell: 1_000,
            buy: 950,
        };
        assert_eq!(
            said,
            Some(Entry::Rate {
                currency: Currency::Eur,
                rate: sound,
                turn: FILED,
            })
        );
        for wrong in [
            "EUR=0.001",
            "GBP=0.001/0.001",
            "EUR=0.001/0.002",
            "EUR=0/0",
            "EUR=-1/1",
            "EUR=0.0000001/0.0000001",
        ] {
            assert_eq!(rate(wrong), None, "{wrong}");
        }
        let Some(Entry::Tariff { tariff: said, .. }) = tariff("ana@0:5000,1:4500", 150, &named)
        else {
            panic!("no tariff");
        };
        assert_eq!((said.host, said.bands[1].from), (user, TB));
        assert_eq!(said.a_period(TB, 1), 5_000 * TOKEN);
        let Some(Entry::Tariff { tariff: plain, .. }) = tariff(&format!("{id}@5000"), 0, &named)
        else {
            panic!("no tariff");
        };
        assert_eq!(plain.a_period(30 * TB, 1), 150_000 * TOKEN);
        for wrong in [
            "0:5000",
            "@0:5000",
            "ID@1:5000",
            "ID@0:5000,1:6000",
            "ID@",
            "ID@5000,4000",
        ] {
            assert_eq!(
                tariff(&wrong.replace("ID", &id), 150, &named),
                None,
                "{wrong}"
            );
        }
        let given = grant(&format!("{id}=500/welcome"), &named);
        assert!(given.is_some());
        assert_eq!(grant("ana=500/welcome", &named), given);
        for wrong in ["ID=500", "ID=0/x", "ID=500/", "x=500/y"] {
            assert_eq!(grant(&wrong.replace("ID", &id), &named), None, "{wrong}");
        }
    }
}
