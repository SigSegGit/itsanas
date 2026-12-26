//! Room for rent (`itsanas market`, Settings, `/api/market`): what the
//! coordinators' ledger says of this account, the offers of others, and what a
//! person says to it. The rules are the ledger's
//! ([`itsanas_node::market`]); a lease reaches a machine's own room at once
//! here, and at the other side with its next publication.

use std::collections::BTreeSet;
use std::path::Path;

use clap::Subcommand;
use itsanas_coord::protocol::{LedgerView, MANY_VERSION, OfferRow};
use itsanas_coord::server::CoordClient;
use itsanas_crypto::DeviceId;
use itsanas_discover::now_unix;
use itsanas_ledger::book::{
    Moved, Offered, PERIOD, Price, Record, Rent, TB, TOKEN, Tariff, Wallet, Wanted,
};
use itsanas_ledger::{Entry, Hash};
use itsanas_node::config::{format_size, parse_size};
use itsanas_node::coordinator::dial;
use itsanas_node::market::{self, Amount, Currency, hex};
use itsanas_placement::HostTier;
use itsanas_store::countries::Fence;
use serde_json::{Value, json};

use crate::desk::Ask;
use crate::failure::Failure;
use crate::node::Node;

const DAY: u64 = 86_400;
const HOUR: u64 = 3_600;

/// The sizes the house's room is shown at, in tenths of a terabyte.
const PLANS: [u64; 6] = [1, 5, 10, 20, 50, 100];

/// What a machine nobody has probed enough yet is taken to be there, among
/// others: worse than most, so that they come first, and not last.
const THERE_UNKNOWN: u16 = 800;

/// How long an offer stands when nothing is said.
const STANDS: u64 = 365;

/// What `itsanas market` does; with none, it shows the account and the offers.
#[derive(Debug, Subcommand)]
pub(crate) enum MarketAction {
    /// Offer SIZE of this machine's space at PRICE tokens a terabyte a month,
    /// or at the prices of the house, `house`, for who runs the network.
    Offer {
        size: String,
        price: String,
        /// Until when, in days from now; 365 when not said.
        #[arg(long)]
        days: Option<u64>,
    },
    /// Take an offer of yours back, or room you want nobody has bid for yet.
    Withdraw { id: String },
    /// Rent SIZE of the offer ID, for a month or more, paid from the account.
    Take {
        id: String,
        size: String,
        #[arg(long, default_value_t = 1)]
        months: u8,
        /// Go on for as long at the end, on another machine if this one failed,
        /// until `renew ID off`.
        #[arg(long)]
        renew: bool,
    },
    /// Ask for SIZE at PRICE tokens a terabyte a month at most: whoever asks
    /// least in the time given has it.
    Want {
        size: String,
        price: String,
        #[arg(long, default_value_t = 1)]
        months: u8,
        /// How long others have to bid.
        #[arg(long, default_value_t = 24)]
        hours: u64,
        /// How much of the time the machine must have been found there, in
        /// per cent; what `host_availability` asks when not said.
        #[arg(long, value_name = "PERCENT", value_parser = clap::value_parser!(u16).range(0..=100))]
        there: Option<u16>,
        /// Go on for as long at the end, until `renew ID off`.
        #[arg(long)]
        renew: bool,
    },
    /// Keep on this machine what ID wants, for PRICE tokens a terabyte a month.
    Bid { id: String, price: String },
    /// Whether a lease goes on at its end: `on` or `off`.
    Renew { id: String, on: String },
    /// End a lease now. The time until then is paid, the rest comes back.
    End { id: String },
    /// Buy tokens for MONEY.
    Buy {
        money: String,
        /// EUR or USD.
        #[arg(long, default_value = "EUR")]
        currency: String,
    },
    /// Sell TOKENS back.
    Sell {
        tokens: String,
        /// EUR or USD.
        #[arg(long, default_value = "EUR")]
        currency: String,
    },
}

fn usage(what: impl Into<String>) -> Failure {
    Failure::Usage(what.into())
}

/// Tokens as a person reads them: `2500`, or `2500.5`.
pub(crate) fn tokens(amount: Amount) -> String {
    let part = format!("{:03}", amount % TOKEN);
    let part = part.trim_end_matches('0');
    let dot = if part.is_empty() { "" } else { "." };
    format!("{}{dot}{part}", amount / TOKEN)
}

/// `2.50`, of cents.
fn money(cents: u64) -> String {
    format!("{}.{:02}", cents / 100, cents % 100)
}

/// A number of at most `places` decimals, dot or comma, in units of the last.
fn parse_decimal(text: &str, places: u32) -> Option<u64> {
    let text = text.trim().replace(',', ".");
    let (whole, part) = text.split_once('.').unwrap_or((&text, ""));
    let missing = places.checked_sub(u32::try_from(part.len()).ok()?)?;
    if !part.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let part = match part {
        "" => 0,
        part => part.parse::<u64>().ok()? * 10_u64.pow(missing),
    };
    let whole = whole.parse::<u64>().ok()?;
    whole.checked_mul(10_u64.pow(places))?.checked_add(part)
}

pub(crate) fn parse_tokens(text: &str) -> Option<Amount> {
    parse_decimal(text, 3)
}

/// Two entries alike are one in the ledger: this tells apart those that begin
/// from another state of the account.
fn nonce(wallet: &Wallet) -> u64 {
    // A wallet holds nothing postcard could refuse.
    let bytes = postcard::to_stdvec(wallet).unwrap_or_default();
    let digest = itsanas_crypto::message_digest("itsanas v1 ledger nonce", &bytes);
    digest.first_chunk().copied().map_or(0, u64::from_le_bytes)
}

/// The one of `ids` that starts as typed.
fn named(ids: impl IntoIterator<Item = Hash>, typed: &str) -> Result<Hash, Failure> {
    let typed = typed.trim().to_ascii_lowercase();
    let mut found = ids
        .into_iter()
        .filter(|id| typed.len() >= 4 && hex(id).starts_with(&typed));
    match (found.next(), found.next()) {
        (Some(id), None) => Ok(id),
        (None, _) => Err(usage(format!("nothing here is called {typed:?}"))),
        _ => Err(usage(format!(
            "{typed:?} could be several: type more of it"
        ))),
    }
}

/// What a person asks, read from a form of the page or the command line.
#[derive(Clone, Copy, Default)]
pub(crate) struct Wish<'a> {
    pub action: &'a str,
    pub id: &'a str,
    pub bytes: Option<u64>,
    /// Tokens, or the money that buys them.
    pub amount: &'a str,
    /// Days of an offer, or months of a lease.
    pub time: Option<u64>,
    /// How long others have to bid.
    pub hours: Option<u64>,
    /// How much of the time a machine must have been there, per mille.
    pub there: Option<u16>,
    /// Whether a lease goes on at its end.
    pub renews: bool,
    pub currency: &'a str,
}

impl Wish<'_> {
    fn tokens(&self) -> Result<Amount, Failure> {
        parse_tokens(self.amount).ok_or_else(|| usage("Type a number of tokens, as in 2500."))
    }

    fn size(&self) -> Result<u64, Failure> {
        self.bytes.ok_or_else(|| usage("Type a size."))
    }

    fn months(&self) -> Result<u8, Failure> {
        u8::try_from(self.time.unwrap_or(1)).map_err(|_| usage("12 months at most"))
    }

    fn currency(&self) -> Result<Currency, Failure> {
        match self.currency.trim() {
            "" => Ok(Currency::Eur),
            typed => Currency::parse(typed).ok_or_else(|| usage("the currency is EUR or USD")),
        }
    }

    /// The size, if this machine offers as much space besides what of it is
    /// for rent already.
    fn size_here(&self, node: &Node, view: &LedgerView) -> Result<u64, Failure> {
        let bytes = self.size()?;
        let here = view.offers.iter().map(|(_, offer)| offer);
        let here = here.filter(|offer| offer.device == node.store.device_id());
        let for_rent = |offer: &Offered| {
            if offer.open {
                offer.bytes
            } else {
                offer.bytes - offer.left
            }
        };
        let taken: u64 = here.map(for_rent).sum();
        let offered = node.config.offered_bytes();
        if bytes > offered.saturating_sub(taken) {
            return Err(usage(format!(
                "this machine offers {} in all, and {} of it is for rent already: offer more space first",
                format_size(offered),
                format_size(taken)
            )));
        }
        Ok(bytes)
    }
}

/// Do as `wish` says, and show what the account comes to.
///
/// # Errors
///
/// If it cannot be done, in the ledger's words.
pub(crate) fn change(node: &Node, wish: &Wish<'_>, now: u64) -> Result<Value, Failure> {
    let mut client = dial(node)?;
    let view = market::ledger(node, &mut client)?
        .ok_or_else(|| usage("this network keeps no accounts of rented room"))?;
    if wish.action == "buy" {
        let cents = parse_decimal(wish.amount, 2)
            .ok_or_else(|| usage("Type an amount of money, as in 2.50."))?;
        let paid = (wish.currency()?, cents);
        let (at, mut till) = market::pay_in(node, view.terms.cashier, paid)?;
        let mut shown = shown(node, &mut till, now_unix())?;
        shown["said"] = at
            .unwrap_or_else(|| "The tokens are on the account.".to_owned())
            .into();
        return Ok(shown);
    }
    let entry = match asked::again(&node.home, wish, now) {
        Some(entry) => entry,
        None => entry(node, &mut client, &view, (wish, now))?,
    };
    asked::keep(&node.home, (wish, now), &entry);
    let done = market::say(node, &mut client, &view.chain, entry);
    if asked::is_settled(&done) {
        asked::forget(&node.home);
    }
    done?;
    // Agreeing took its time: a lease ended a second ago no longer runs.
    let mut shown = shown(node, &mut client, now_unix())?;
    shown["said"] = said(wish).into();
    Ok(shown)
}

/// What the person is told once it is done.
fn said(wish: &Wish<'_>) -> &'static str {
    match wish.action {
        "offer" => "Offered. Others see it while this machine is on.",
        "withdraw" => "Withdrawn. What is rented from it runs to its end.",
        "take" => {
            "Rented. Your copies go there once that machine has heard of it, in a few minutes."
        }
        "want" => "Asked for. Whoever asks least by then has it, by itself.",
        "bid" => "Bid. It is yours to keep unless somebody asks less.",
        "renew" if wish.renews => "It goes on at its end, as long as the account holds enough.",
        "renew" => "It stops at its end.",
        "end" => "Ended. The time until now is paid, and the rest comes back within days.",
        _ => "Sold. The money follows once it is paid out.",
    }
}

/// What the ledger is to be told.
fn entry(
    node: &Node,
    client: &mut CoordClient,
    view: &LedgerView,
    (wish, now): (&Wish<'_>, u64),
) -> Result<Entry, Failure> {
    let nonce = nonce(&view.wallet);
    let lease = || named(view.wallet.leases.iter().copied(), wish.id);
    Ok(match wish.action {
        "offer" => {
            let price = match wish.amount.trim() {
                "house" => Price::House,
                _ => Price::Asked(wish.tokens()?),
            };
            let days = wish.time.unwrap_or(STANDS);
            Entry::Offer {
                device: node.store.device_id(),
                bytes: wish.size_here(node, view)?,
                price,
                // To the end of a day: the same offer again is the same.
                until_unix: (now / DAY + 1).saturating_add(days).saturating_mul(DAY),
                nonce,
            }
        }
        "withdraw" => {
            let offers = view.offers.iter().map(|(id, _)| *id);
            let id = named(offers.chain(view.wallet.wants.iter().copied()), wish.id)?;
            Entry::Withdraw { id }
        }
        "take" => taking(node, client, view, wish)?,
        "want" => {
            let rule = itsanas_store::countries::account(&node.store, &node.vault)?;
            // An empty list says anywhere to the ledger, and nowhere here.
            if rule.allowed.as_ref().is_some_and(BTreeSet::is_empty) {
                return Err(usage(
                    "your copies may be in no country at present: choose where first",
                ));
            }
            let hours = wish.hours.unwrap_or(24).min(24 * 7);
            // To the end of an hour, for the same reason.
            let closes = (now / HOUR + 1).saturating_add(hours) * HOUR;
            Entry::Want {
                bytes: wish.size()?,
                periods: wish.months()?,
                ceiling: wish.tokens()?,
                countries: rule.allowed.into_iter().flatten().collect(),
                least_there: wish.there.unwrap_or(match node.config.host_tier {
                    HostTier::AtLeast(level) => level,
                    HostTier::Cheapest | HostTier::Best => 0,
                }),
                closes_unix: closes.min(now + 7 * DAY - HOUR),
                renews: wish.renews,
                nonce,
            }
        }
        "bid" => {
            let wants = market::offers(client)?.1;
            let id = named(wants.iter().map(|(id, _, _)| *id), wish.id)?;
            let wanted = wants.iter().find(|(other, _, _)| *other == id);
            let here = node.store.device_id();
            let offer = wanted.and_then(|(id, want, _)| room_for((id, want), view, here));
            Entry::Bid {
                want: id,
                offer: offer.ok_or_else(|| {
                    usage(concat!(
                        "a bid is made with room this machine offers for rent, ",
                        "as much and as long as is wanted: offer it first",
                    ))
                })?,
                price: wish.tokens()?,
            }
        }
        "renew" => {
            let id = lease()?;
            let me = node.store.owner();
            let lease = view.leases.iter().find(|(other, _)| *other == id);
            Entry::Renew {
                lease: id,
                on: wish.renews,
                turn: lease.map_or(0, |(_, lease)| lease.turn(me)),
            }
        }
        "end" => Entry::End {
            lease: lease()?,
            moves: false,
        },
        "sell" => Entry::Cash {
            amount: wish.tokens()?,
            currency: wish.currency()?,
            nonce,
        },
        _ => return Err(usage("that is not something the market does")),
    })
}

/// The offer of the machine `here` with the least room that still has enough
/// for `want`, for as long: its own room counts when it leads already.
fn room_for((id, want): (&Hash, &Wanted), view: &LedgerView, here: DeviceId) -> Option<Hash> {
    let ends = want.latest_unix + u64::from(want.periods) * PERIOD;
    let mine = |offer: &Hash| {
        let leads = view.wallet.bids.contains(id);
        leads && want.best.is_some_and(|best| best.offer == *offer)
    };
    let offers = view.offers.iter();
    let left = offers
        .filter(|(_, offer)| offer.device == here && offer.open && offer.until_unix >= ends)
        .map(|(id, offer)| {
            let back = if mine(id) { want.bytes } else { 0 };
            (offer.left + back, *id)
        });
    left.filter(|(left, _)| *left >= want.bytes)
        .min()
        .map(|(_, id)| id)
}

/// The lease `wish` asks for, of an offer the account may keep copies at.
fn taking(
    node: &Node,
    client: &mut CoordClient,
    view: &LedgerView,
    wish: &Wish<'_>,
) -> Result<Entry, Failure> {
    let offers = market::offers(client)?.0;
    let id = named(offers.iter().map(|row| row.id), wish.id)?;
    let row = offers
        .iter()
        .find(|row| row.id == id)
        .ok_or_else(|| usage("that offer is gone"))?;
    let rule = itsanas_store::countries::account(&node.store, &node.vault)?;
    if !rule.admits(country_of(row), row.place.seen) {
        return Err(usage(format!(
            "your copies stay in {}, and that machine is not known to be there",
            crate::countries::described(&rule)
        )));
    }
    let (bytes, periods) = (wish.size()?, wish.months()?);
    let rent = match (row.offer.price, &view.tariff) {
        (Price::Asked(price), _) => price,
        (Price::House, Some(tariff)) => tariff.a_period(bytes, periods),
        (Price::House, None) => return Err(usage("the house has no tariff any more")),
    };
    let rent = match row.offer.price {
        Price::Asked(_) => Rent::Asked(rent),
        Price::House => Rent::Flat {
            price: rent,
            off: 0,
        },
    };
    Ok(Entry::Take {
        offer: id,
        bytes,
        periods,
        // What was seen is what is paid, whatever changed meanwhile.
        most: rent.ahead(bytes, periods),
        renews: wish.renews,
        countries: rule.allowed.into_iter().flatten().collect(),
        instead: None,
        nonce: nonce(&view.wallet),
    })
}

/// Where the machine of an offer says it is, by its own signature.
fn country_of(row: &OfferRow) -> Option<itsanas_ledger::Country> {
    (row.place.device == row.offer.device)
        .then(|| row.place.country(now_unix()))
        .flatten()
}

/// The account and the offers, for the page and the terminal.
///
/// # Errors
///
/// If no coordinator answers.
pub(crate) fn to_json(node: &Node, now: u64) -> Result<Value, Failure> {
    let mut client = dial(node)?;
    shown(node, &mut client, now)
}

fn shown(node: &Node, client: &mut CoordClient, now: u64) -> Result<Value, Failure> {
    let there = client.version() >= MANY_VERSION;
    let Some(view) = there
        .then(|| market::ledger(node, client))
        .transpose()?
        .flatten()
    else {
        return Ok(json!({ "there": false }));
    };
    // The leases just read stand on this machine from now.
    crate::daemon::refresh_rooms(node, false).map_err(|error| usage(error.to_string()))?;
    let fence = Fence::read(node.store.root());
    let me = node.store.owner();
    let (offers, wants) = market::offers(client)?;
    let theirs = || offers.iter().filter(|row| row.offer.host != me);
    let mut priced: Vec<_> = theirs()
        .filter_map(|row| match row.offer.price {
            Price::Asked(price) => Some((price, row)),
            Price::House => None,
        })
        .collect();
    let mut asks: Vec<_> = priced.iter().map(|(price, _)| *price).collect();
    asks.sort_unstable();
    // The cheapest for the time it is really there comes first.
    priced.sort_by_key(|(price, row)| {
        let there = row.there.unwrap_or(THERE_UNKNOWN).max(1);
        u128::from(*price) * 1000 / u128::from(there)
    });
    let others: Vec<Value> = priced
        .iter()
        .map(|(price, row)| {
            let country = country_of(row);
            json!({
                "id": hex(&row.id),
                "left": row.offer.left,
                "price": tokens(*price),
                "found": row.there,
                "days": row.year.days,
                "missed": row.year.missed.min(row.year.days),
                "record": record(&row.record),
                "until": row.offer.until_unix,
                "country": country.map(|country| country.to_string()),
                "allowed": fence.rule.admits(country, row.place.seen),
            })
        })
        .collect();
    let house = theirs()
        .filter(|row| row.offer.price == Price::House)
        .filter(|row| fence.rule.admits(country_of(row), row.place.seen))
        .max_by_key(|row| row.offer.left);
    let rate = |currency| {
        let rate = view.rates.of(currency);
        json!({ "code": currency.code(), "sell": rate.sell, "buy": rate.buy })
    };
    let reserve: serde_json::Map<String, Value> = Currency::ALL
        .into_iter()
        .map(|currency| {
            let cents = view.totals.money(currency).reserve;
            (currency.code().to_owned(), money(cents).into())
        })
        .collect();
    Ok(json!({
        "there": true,
        "rehearsal": view.terms.rehearsal,
        "commission": view.terms.commission_per_mille,
        "caution": view.terms.caution_per_mille,
        "usual": asks.get(asks.len() / 2).map(|price| tokens(*price)),
        "least": tokens(view.terms.least_payout),
        "free": tokens(view.wallet.free),
        "worth": money(view.rates.eur.bought(view.wallet.free)),
        "held": tokens(view.wallet.held),
        "waiting": tokens(view.wallet.caution),
        "leaving": tokens(view.wallet.leaving),
        "rates": Currency::ALL.map(rate),
        "supply": tokens(view.totals.supply),
        "reserve": reserve,
        "plans": plans(house, view.tariff.as_ref()),
        "offers": my_offers(&view, node.store.device_id(), now),
        "leases": leases(&view, (&node.home, me), now),
        "others": others,
        "wants": wanted(view.wants.iter().map(|(id, want)| (id, want, None)), me),
        "wanted": wanted(others_want(&wants, me), me),
        "moves": moves(&view),
    }))
}

/// What the house's room costs at a few sizes, a month at a time or a year
/// ahead.
fn plans(house: Option<&OfferRow>, tariff: Option<&Tariff>) -> Vec<Value> {
    let (Some(house), Some(tariff)) = (house, tariff) else {
        return Vec::new();
    };
    let sizes = PLANS.into_iter().map(|tenths| tenths * (TB / 10));
    sizes
        .filter(|bytes| *bytes <= house.offer.left)
        .map(|bytes| {
            json!({
                "id": hex(&house.id),
                "bytes": bytes,
                "month": tokens(tariff.a_period(bytes, 1)),
                "year": tokens(tariff.a_period(bytes, 12)),
                "country": country_of(house).map(|country| country.to_string()),
            })
        })
        .collect()
}

fn my_offers(view: &LedgerView, here: DeviceId, now: u64) -> Vec<Value> {
    let offers = view.offers.iter();
    offers
        .map(|(id, offer)| {
            json!({
                "id": hex(id),
                "bytes": offer.bytes,
                "rented": offer.bytes - offer.left.min(offer.bytes),
                "price": match offer.price {
                    Price::Asked(price) => Some(tokens(price)),
                    Price::House => None,
                },
                "until": offer.until_unix,
                "open": offer.open && offer.until_unix > now,
                "here": offer.device == here,
            })
        })
        .collect()
}

/// What became of the leases of an account, for who may deal with it.
fn record(record: &Record) -> Value {
    json!({
        "kept": record.kept,
        "left": record.left,
        "rented": record.rented,
        "failed": record.failed,
    })
}

/// Room wanted, and what is known of who wants it.
type Asked<'a> = (&'a Hash, &'a Wanted, Option<&'a Record>);

fn others_want(
    wants: &[(Hash, Wanted, Record)],
    me: itsanas_crypto::UserId,
) -> impl Iterator<Item = Asked<'_>> {
    let theirs = wants.iter().filter(move |(_, want, _)| want.buyer != me);
    theirs.map(|(id, want, record)| (id, want, Some(record)))
}

fn wanted<'a>(wants: impl Iterator<Item = Asked<'a>>, me: itsanas_crypto::UserId) -> Vec<Value> {
    wants
        .map(|(id, want, buyer)| {
            json!({
                "id": hex(id),
                "mine": want.buyer == me,
                "bytes": want.bytes,
                "months": want.periods,
                "ceiling": tokens(want.ceiling),
                "best": want.best.map(|best| tokens(best.price)),
                "leading": want.best.is_some_and(|best| best.host == me),
                "under": want.under().map(tokens),
                "countries": want.countries.iter().map(ToString::to_string).collect::<Vec<_>>(),
                "least": want.least_there,
                "record": buyer.map(record),
                "closes": want.closes_unix,
            })
        })
        .collect()
}

fn leases(view: &LedgerView, (home, me): (&Path, itsanas_crypto::UserId), now: u64) -> Vec<Value> {
    view.leases
        .iter()
        .map(|(id, lease)| {
            let hosting = lease.host == me;
            let runs = now < lease.until_unix;
            let looked = (runs && !hosting).then(|| {
                let looked = itsanas_node::filling::looked(home, lease.device);
                looked.map_or_else(
                    || json!({"held": 0, "passed": null, "failed": false}),
                    |it| json!({"held": it.held, "passed": it.passed, "failed": it.failed}),
                )
            });
            json!({
                "id": hex(id),
                "hosting": hosting,
                "bytes": lease.bytes,
                "month": tokens(lease.rent.ahead(lease.bytes, 1)),
                "until": lease.until_unix,
                "runs": runs,
                "looked": looked,
                "renews": lease.renews && !lease.declined,
                "moves": lease.renews && lease.falls_short(),
                "wished": if hosting { !lease.declined } else { lease.renews },
                "held": tokens(lease.held),
                "waiting": tokens(lease.caution),
                "paid": tokens(lease.paid),
                "closed": lease.closed,
            })
        })
        .collect()
}

/// What the account went through, the newest first.
fn moves(view: &LedgerView) -> Vec<Value> {
    let moves = view.moves.iter().rev();
    moves
        .map(|line| {
            let (what, comes) = match line.what {
                Moved::Bought => ("bought", true),
                Moved::Granted => ("given", true),
                Moved::Cashed => ("sold", false),
                Moved::SetAside => ("set aside", false),
                Moved::Rent => ("rent paid, from what was set aside", false),
                Moved::Returned => ("back from what was set aside", true),
                Moved::Earned => ("earned", true),
                Moved::Caution => ("waited for, now yours", true),
            };
            json!({
                "at": line.at_unix,
                "what": what,
                "comes": comes,
                "amount": tokens(line.amount),
            })
        })
        .collect()
}

/// `itsanas market`, by the daemon while one holds the store.
pub(crate) fn command(home: &Path, action: Option<&MarketAction>) -> crate::error::Result<()> {
    let ask = |fields: &[(&str, &str)]| Ask::new("market.save", fields);
    let size = |text: &str| parse_size(text).map(|bytes| bytes.to_string());
    let ask = match action {
        None => Ask::new("market", &[]),
        Some(MarketAction::Offer {
            size: of,
            price,
            days,
        }) => {
            let days = days.map(|days| days.to_string()).unwrap_or_default();
            ask(&[
                ("action", "offer"),
                ("bytes", &size(of)?),
                ("amount", price),
                ("time", &days),
            ])
        }
        Some(MarketAction::Withdraw { id }) => ask(&[("action", "withdraw"), ("id", id)]),
        Some(MarketAction::Take {
            id,
            size: of,
            months,
            renew,
        }) => ask(&[
            ("action", "take"),
            ("id", id),
            ("bytes", &size(of)?),
            ("time", &months.to_string()),
            ("renews", &renew.to_string()),
        ]),
        Some(MarketAction::Want {
            size: of,
            price,
            months,
            hours,
            there,
            renew,
        }) => ask(&[
            ("action", "want"),
            ("bytes", &size(of)?),
            ("amount", price),
            ("time", &months.to_string()),
            ("hours", &hours.to_string()),
            (
                "there",
                &there
                    .map(|there| (there * 10).to_string())
                    .unwrap_or_default(),
            ),
            ("renews", &renew.to_string()),
        ]),
        Some(MarketAction::Bid { id, price }) => {
            ask(&[("action", "bid"), ("id", id), ("amount", price)])
        }
        Some(MarketAction::Renew { id, on }) => {
            ask(&[("action", "renew"), ("id", id), ("renews", on)])
        }
        Some(MarketAction::End { id }) => ask(&[("action", "end"), ("id", id)]),
        Some(MarketAction::Buy { money, currency }) => {
            ask(&[("action", "buy"), ("amount", money), ("currency", currency)])
        }
        Some(MarketAction::Sell { tokens, currency }) => ask(&[
            ("action", "sell"),
            ("amount", tokens),
            ("currency", currency),
        ]),
    };
    print!("{}", render(&crate::desk::shown(home, &ask)?));
    Ok(())
}

mod asked;
mod print;
use print::render;

#[cfg(test)]
mod tests;
