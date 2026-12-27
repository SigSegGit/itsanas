//! Room for rent (`itsanas market`, Settings, `/api/market`): what the
//! coordinators' ledger says of this account, the offers of others, and what a
//! person says to it. The rules are the ledger's
//! ([`itsanas_node::market`]); a lease reaches a machine's own room at once
//! here, and at the other side with its next publication.

use std::cmp::Reverse;
use std::collections::BTreeSet;
use std::path::Path;

use itsanas_coord::protocol::{LedgerView, MANY_VERSION, OfferRow};
use itsanas_coord::server::CoordClient;
use itsanas_crypto::DeviceId;
use itsanas_discover::now_unix;
use itsanas_ledger::book::stake;
use itsanas_ledger::book::{
    Fit, Lease, MAX_PERIODS, Moved, Offered, PERIOD, Price, Record, Rent, TB, TOKEN, Wallet, Wanted,
};
use itsanas_ledger::{Entry, Hash};
use itsanas_node::config::format_size;
use itsanas_node::coordinator::dial;
use itsanas_node::market::{self, Amount, Chosen, Currency, Sought, hex};
use itsanas_store::countries::Fence;
use serde_json::{Value, json};

use crate::failure::Failure;
use crate::node::Node;

const DAY: u64 = 86_400;
const HOUR: u64 = 3_600;

/// The sizes the house's room is shown at, in tenths of a terabyte.
const PLANS: [u64; 6] = [1, 5, 10, 20, 50, 100];

/// How long an offer stands when nothing is said.
const STANDS: u64 = 3 * 365;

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
    /// In how many places; as many as the ledger asks for when not said.
    pub copies: Option<u8>,
    /// Whether a lease goes on at its end.
    pub renews: bool,
    /// What it costs was said, and is agreed to.
    pub sure: bool,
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
    fn size_here(&self, node: &Node, view: &LedgerView, now: u64) -> Result<u64, Failure> {
        let bytes = self.size()?;
        let here = view.offers.iter().map(|(_, offer)| offer);
        let here = here.filter(|offer| offer.device == node.store.device_id());
        let for_rent = |offer: &Offered| {
            if offer.open && now < offer.until_unix {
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
    if wish.action == "quote" {
        let quote = quote(node, &mut client, &view, wish)?;
        let mut shown = shown(node, &mut client, now)?;
        shown["quote"] = quote;
        return Ok(shown);
    }
    let entry = match asked::again(&node.home, wish, now) {
        Some(entry) => entry,
        None => entry(node, &mut client, &view, (wish, now))?,
    };
    if !wish.sure
        && let Some(ask) = costs(node, &mut client, &view, (&entry, now))?
    {
        let mut shown = shown(node, &mut client, now)?;
        shown["ask"] = ask;
        return Ok(shown);
    }
    asked::keep(&node.home, (wish, now), &entry);
    let done = market::say(node, &mut client, &view.chain, entry.clone())
        .or_else(|why| take_place(node, &mut client, &view.chain, &entry).ok_or(why));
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
        "offer" => "Offered. It is rented from while this machine is on.",
        "withdraw" => "Withdrawn. What is rented from it runs to its end.",
        "take" => {
            "Rented. Your copies go to each of these machines once it has heard of it, in a few minutes."
        }
        "want" => {
            "Asked for. It takes one member for each copy: with fewer when the time is over, nothing is rented and your tokens come back."
        }
        "bid" => "Bid. It is yours to keep if enough members bid and nobody asks less.",
        "renew" if wish.renews => "It goes on at its end, as long as the account holds enough.",
        "renew" => "It stops at its end.",
        "end" => "Ended.",
        _ => "Sold. The money follows once it is paid out.",
    }
}

/// What `entry` puts at stake, or ends, for the person to agree to first; `None`
/// when it costs nothing. In the page's words, with what goes in them.
fn costs(
    node: &Node,
    client: &mut CoordClient,
    view: &LedgerView,
    (entry, now): (&Entry, u64),
) -> Result<Option<Value>, Failure> {
    let usual = |bytes| {
        let tariff = view.tariff.as_ref();
        tariff.map_or(0, |tariff| tariff.a_place(bytes, 1, view.terms.copies))
    };
    let at_stake = |price, bytes| {
        let asks = Rent::Asked(price).ahead(bytes, 1);
        let stake = stake(asks, usual(bytes), view.terms.stake_per_mille);
        (stake, view.backs.bears((bytes, asks, usual(bytes)), stake))
    };
    let me = node.store.owner();
    Ok(match entry {
        Entry::Offer {
            bytes,
            price: Price::Asked(price),
            ..
        } => {
            let (stake, bears) = at_stake(*price, *bytes);
            let words = if bears {
                "You keep to a price and a time. If you stop before the end agreed, or lose what you keep, you lose {count} for each month still to come."
            } else {
                "You keep to a price and a time: if you stop before, you lose {count} for each month still to come. Your account does not hold that for all of this room: less of it can be rented."
            };
            Some(json!({ "words": words, "count": tokens(stake) }))
        }
        Entry::Bid { want, price, .. } => {
            let wants = market::offers(client)?.1;
            let Some((_, want, _)) = wants.iter().find(|(id, _, _)| id == want) else {
                return Ok(None);
            };
            let asks = Rent::Asked(*price).ahead(want.bytes, 1);
            let of_one = stake(asks, usual(want.bytes), view.terms.stake_per_mille);
            let needs = of_one.saturating_mul(u64::from(want.periods));
            if !view
                .backs
                .bears((want.bytes, asks, usual(want.bytes)), needs)
            {
                return Err(usage(format!(
                    "{} more tokens are needed on your account to stand by that price",
                    tokens(needs.saturating_sub(view.backs.free))
                )));
            }
            Some(json!({
                "words": "This sets aside {count} of your account now. It comes back if somebody asks less; if the room is yours, it comes back month after month, and is lost if you stop before the end.",
                "count": tokens(needs.min(view.backs.free)),
            }))
        }
        Entry::End { lease, .. } => {
            let leases = || view.leases.iter();
            let named = leases().find(|(id, _)| id == lease).map(|(_, lease)| lease);
            named.map(|named| {
                if named.host == me {
                    return json!({
                        "words": "You lose {count} and the rent of this month, and until {when} you offer nothing at a higher price than this one.",
                        "count": tokens(named.caution),
                        "when": named.agreed_end,
                    });
                }
                let same = leases().filter(|(_, it)| it.buyer == me && it.set == named.set);
                let owed: Amount = same.map(|(_, it)| it.owed_if_ended(now)).sum();
                if owed == 0 {
                    return json!({ "words": "All copies end now, on every machine. The time not served is given back." });
                }
                json!({
                    "words": "All copies end now, on every machine. The time not served is given back, less {count}: the price of a year was for a whole year.",
                    "count": tokens(owed),
                })
            })
        }
        _ => None,
    })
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
                bytes: wish.size_here(node, view, now)?,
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
            let mut fit = fit(node)?;
            fit.least_there = wish.there.unwrap_or(fit.least_there);
            let copies = wish.copies.unwrap_or(view.terms.copies);
            let hours = wish.hours.unwrap_or(24).min(24 * 7);
            // To the end of an hour, for the same reason.
            let closes = (now / HOUR + 1).saturating_add(hours) * HOUR;
            Entry::Want {
                copies,
                bytes: wish.size()?,
                periods: wish.months()?,
                // What a person says is for all copies.
                ceiling: wish.tokens()? / u64::from(copies.max(1)),
                fit,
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
                instead: None,
            }
        }
        "renew" => {
            let id = lease()?;
            let me = node.store.owner();
            let lease = view.leases.iter().find(|(other, _)| *other == id);
            Entry::Renew {
                lease: id,
                on: wish.renews,
                agreed: match wish.amount.trim() {
                    "" => 0,
                    _ => wish.tokens()?,
                },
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
        leads && want.best.iter().any(|best| best.offer == *offer)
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

/// What the account wants of every machine that keeps its copies.
fn fit(node: &Node) -> Result<Fit, Failure> {
    let rule = itsanas_store::countries::account(&node.store, &node.vault)?;
    // An empty list says anywhere to the ledger, and nowhere here.
    if rule.allowed.as_ref().is_some_and(BTreeSet::is_empty) {
        return Err(usage(
            "your copies may be in no country at present: choose where first",
        ));
    }
    Ok(Fit {
        countries: rule.allowed.into_iter().flatten().collect(),
        apart: rule.apart,
        least_there: node.config.host_tier.least(),
    })
}

/// Room of `bytes` for `periods`, in `copies` places like `fit`.
fn sought<'a>(
    node: &Node,
    view: &'a LedgerView,
    (bytes, periods, copies): (u64, u8, u8),
    fit: &'a Fit,
) -> Sought<'a> {
    Sought {
        me: node.store.owner(),
        bytes,
        periods,
        copies,
        fit,
        terms: &view.terms,
        tariff: view.tariff.as_ref(),
        within: None,
        with: None,
        but: None,
        beside: &[],
        now: now_unix(),
    }
}

/// The places `wish` comes to: as many machines as there are to be copies.
fn places<'a>(
    node: &Node,
    offers: &'a [OfferRow],
    view: &LedgerView,
    wish: &Wish<'_>,
) -> Result<(Chosen<'a>, Fit), Failure> {
    let fit = fit(node)?;
    let among = match wish.id {
        "" => None,
        typed => Some(named(offers.iter().map(|row| row.id), typed)?),
    };
    let copies = wish.copies.unwrap_or(view.terms.copies);
    let bytes = wish.size()?;
    let what = (bytes, wish.months()?, copies);
    let chosen = market::choose(
        offers,
        &Sought {
            with: among,
            ..sought(node, view, what, &fit)
        },
    );
    let chosen = chosen.ok_or_else(|| {
        let rule = itsanas_store::countries::account(&node.store, &node.vault);
        let within = match rule {
            Ok(rule) if !rule.is_open() => {
                format!(", within {}", crate::countries::described(&rule))
            }
            _ => String::new(),
        };
        usage(format!(
            concat!(
                "nothing is rented: there are not {} machines of different people with {} free ",
                "for that long{}. Try less, or ask for bids"
            ),
            copies,
            format_size(bytes),
            within
        ))
    })?;
    Ok((chosen, fit))
}

/// The rent `wish` asks for, at the price that was shown or less.
fn taking(
    node: &Node,
    client: &mut CoordClient,
    view: &LedgerView,
    wish: &Wish<'_>,
) -> Result<Entry, Failure> {
    let offers = market::offers(client)?.0;
    let (chosen, fit) = places(node, &offers, view, wish)?;
    let most = chosen.total();
    if wish.amount.trim().is_empty() {
        return Err(usage(format!(
            "nothing is rented yet: it costs {} tokens in all. Say so with --at-most {0}",
            tokens(most)
        )));
    }
    if most > wish.tokens()? {
        return Err(usage(format!(
            "nothing is rented: it costs {} tokens now",
            tokens(most)
        )));
    }
    Ok(Entry::Take {
        offers: chosen.names(),
        bytes: wish.size()?,
        periods: wish.months()?,
        // What was seen is what is paid, whatever changed meanwhile.
        most,
        renews: wish.renews,
        fit,
        nonce: nonce(&view.wallet),
    })
}

/// What `wish` would cost, and where it would be.
fn quote(
    node: &Node,
    client: &mut CoordClient,
    view: &LedgerView,
    wish: &Wish<'_>,
) -> Result<Value, Failure> {
    let offers = market::offers(client)?.0;
    let (chosen, _) = places(node, &offers, view, wish)?;
    let months = wish.months()?;
    let total = chosen.total();
    Ok(json!({
        "id": wish.id,
        "bytes": wish.size()?,
        "months": months,
        "total": tokens(total),
        "month": tokens(total / u64::from(months.max(1))),
        "places": seen_places(&chosen),
    }))
}

fn seen_places(chosen: &Chosen<'_>) -> Vec<Value> {
    let places = chosen.places.iter();
    places
        .map(|(row, _)| {
            let country = market::country_of(row, now_unix());
            json!({
                "country": country.map(|country| country.to_string()),
                "found": row.there,
                "house": row.offer.price == Price::House,
            })
        })
        .collect()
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
    // The most there first: what each asks is between it and the ledger, since
    // nobody rents one place alone.
    let mut seen: Vec<_> = theirs().collect();
    seen.sort_by_key(|row| Reverse(row.there.unwrap_or(market::THERE_UNKNOWN)));
    let others: Vec<Value> = seen
        .iter()
        .map(|row| {
            let country = market::country_of(row, now);
            json!({
                "id": hex(&row.id),
                "left": row.offer.left,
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
    let lets = !view.offers.is_empty() || node.config.offered_bytes() > 0;
    let usual = view.tariff.as_ref().filter(|_| lets);
    let usual = usual.map(|tariff| tariff.a_place(TB, 1, view.terms.copies));
    // One that may be nowhere has nothing to choose from.
    let plans = fit(node).map_or_else(|_| Vec::new(), |fit| plans(&offers, &view, (node, &fit)));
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
        // What a host may count on for its place, a terabyte a month: a price
        // of one copy, so for who lets some and nobody else.
        "usual": usual.map(tokens),
        "cap": view.wallet.cap(now).map(tokens),
        "least": tokens(view.terms.least_payout),
        "free": tokens(view.wallet.free),
        "worth": money(view.rates.eur.bought(view.wallet.free)),
        "held": tokens(view.wallet.held),
        "waiting": tokens(view.wallet.caution),
        "leaving": tokens(view.wallet.leaving),
        "rates": Currency::ALL.map(rate),
        "supply": tokens(view.totals.supply),
        "reserve": reserve,
        "copies": view.terms.copies,
        "plans": plans,
        "offers": my_offers(&view, node.store.device_id(), now),
        "rents": rents(&view, (&node.home, me), now),
        "leases": hosted(&view, me, now),
        "others": others,
        "wants": wanted(view.wants.iter().map(|(id, want)| (id, want, None)), me),
        "wanted": wanted(others_want(&wants, me), me),
        "moves": moves(&view),
    }))
}

/// What a few sizes cost, all copies together, a month at a time or a year
/// ahead when that is less.
fn plans(offers: &[OfferRow], view: &LedgerView, (node, fit): (&Node, &Fit)) -> Vec<Value> {
    let copies = view.terms.copies;
    let choose = |bytes, periods| {
        let what = (bytes, periods, copies);
        market::choose(offers, &sought(node, view, what, fit))
    };
    let sizes = PLANS.into_iter().map(|tenths| tenths * (TB / 10));
    sizes
        .filter_map(|bytes| {
            let month = choose(bytes, 1)?;
            let year = choose(bytes, MAX_PERIODS).map(|year| year.total());
            let less = year.filter(|year| *year / u64::from(MAX_PERIODS) < month.total());
            Some(json!({
                "bytes": bytes,
                "month": tokens(month.total()),
                "year": less.map(|year| tokens(year / u64::from(MAX_PERIODS))),
                "ahead": less.map(tokens),
                "places": seen_places(&month),
            }))
        })
        .collect()
}

/// How much the account has to add for what is left of `offer` to be rented for
/// a month; `None` when it holds enough.
fn lacks(view: &LedgerView, offer: &Offered) -> Option<Amount> {
    let price = offer.asks().filter(|_| offer.open && offer.left > 0)?;
    let usual = view.tariff.as_ref();
    let usual = usual.map_or(0, |tariff| tariff.a_place(offer.left, 1, view.terms.copies));
    let asks = Rent::Asked(price).ahead(offer.left, 1);
    let needs = stake(asks, usual, view.terms.stake_per_mille);
    let bears = view.backs.bears((offer.left, asks, usual), needs);
    (!bears).then(|| needs - view.backs.free)
}

/// A bid refused for a neighbour's: made in the place of each in turn, if it asks
/// less than one of them.
fn take_place(node: &Node, client: &mut CoordClient, chain: &Hash, bid: &Entry) -> Option<()> {
    let Entry::Bid {
        want, offer, price, ..
    } = *bid
    else {
        return None;
    };
    let me = node.store.owner();
    let wants = market::offers(client).ok()?.1;
    let (_, wanted, _) = wants.into_iter().find(|(id, _, _)| *id == want)?;
    let hosts = wanted.best.iter().map(|best| Some(best.host));
    let mut less = hosts.filter(|host| wanted.under(me, *host).is_some_and(|under| price <= under));
    less.find_map(|instead| {
        let entry = Entry::Bid {
            want,
            offer,
            price,
            instead,
        };
        market::say(node, client, chain, entry).ok()
    })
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
                "lacks": lacks(view, offer).map(tokens),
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
            let its_own = want.best.iter().find(|best| best.host == me);
            let dearest = want.best.iter().max_by_key(|best| best.price);
            json!({
                "id": hex(id),
                "mine": want.buyer == me,
                "bytes": want.bytes,
                "months": want.periods,
                // For all copies to who asks, for its place to who bids.
                "ceiling": tokens(if want.buyer == me {
                    want.ceiling.saturating_mul(u64::from(want.copies))
                } else {
                    want.ceiling
                }),
                "copies": want.copies,
                "bids": want.best.len(),
                "best": its_own.or(dearest).filter(|_| want.buyer != me).map(|best| tokens(best.price)),
                "leading": its_own.is_some(),
                "under": want.under(me, None).map(tokens),
                "countries": want.fit.countries.iter().map(ToString::to_string).collect::<Vec<_>>(),
                "least": want.fit.least_there,
                "record": buyer.map(record),
                "closes": want.closes_unix,
            })
        })
        .collect()
}

/// The room this account keeps for others.
fn hosted(view: &LedgerView, me: itsanas_crypto::UserId, now: u64) -> Vec<Value> {
    let mine = view.leases.iter().filter(|(_, lease)| lease.host == me);
    mine.map(|(id, lease)| {
        json!({
            "id": hex(id),
            "bytes": lease.bytes,
            "month": tokens(lease.a_period()),
            "until": lease.until_unix,
            "runs": now < lease.until_unix,
            "renews": lease.renews && !view.ending.contains(id),
            "wished": !lease.declined,
            // Lost if it leaves before the end.
            "stake": tokens(lease.caution),
            "paid": tokens(lease.paid),
            "closed": lease.closed,
        })
    })
    .collect()
}

/// What this account rents: a line for all copies of the same, which cost one
/// price together.
fn rents(view: &LedgerView, (home, me): (&Path, itsanas_crypto::UserId), now: u64) -> Vec<Value> {
    let mut sets: Vec<Hash> = Vec::new();
    let mine = || view.leases.iter().filter(|(_, lease)| lease.buyer == me);
    for (_, lease) in mine() {
        if !sets.contains(&lease.set) {
            sets.push(lease.set);
        }
    }
    let rent = |set: &Hash| {
        let all: Vec<_> = mine().filter(|(_, lease)| lease.set == *set).collect();
        // One that goes on elsewhere already, its successor beside it, is not
        // a copy more: counted, it was the price of three for two.
        let runs = |it: &Lease| now < it.until_unix && it.instead.is_none();
        let running: Vec<_> = all.iter().filter(|(_, it)| runs(it)).collect();
        let open = || all.iter().find(|(_, it)| !it.closed);
        let shown = running
            .first()
            .copied()
            .or_else(open)
            .or_else(|| all.last())?;
        let (id, lease) = shown;
        let sum = |of: fn(&Lease) -> Amount| running.iter().map(|(_, it)| of(it)).sum::<Amount>();
        // What the hosts there now ask, once what was paid runs out: of all
        // copies, or it would be the price of one.
        let next = sum(Lease::a_period);
        let missing = usize::from(lease.copies).saturating_sub(running.len());
        let stops = running.iter().filter(|(id, _)| view.ending.contains(id));
        let stops = stops.count();
        let looks = all.iter().any(|(_, it)| {
            it.instead.is_none() && !it.closed && it.ended.is_some_and(|ended| ended.sought)
        });
        let places = running.iter().map(|(_, it)| {
            let looked = itsanas_node::filling::looked(home, it.device);
            let mut place = looked.map_or_else(
                || json!({"held": 0, "passed": null, "failed": false}),
                |it| json!({"held": it.held, "passed": it.passed, "failed": it.failed}),
            );
            place["missed"] = itsanas_node::meeting::missed(home, it.device).into();
            place
        });
        Some(json!({
            "id": hex(id),
            "bytes": lease.bytes,
            "copies": lease.copies,
            "runs": !running.is_empty(),
            // Of all copies, there or not, or it would be the price of one.
            "month": tokens(if missing > 0 {
                let last = all.iter().filter(|(_, it)| it.instead.is_none());
                last.map(|(_, it)| it.pays).sum()
            } else {
                sum(|it| it.pays)
            }),
            "missing": if running.is_empty() && !looks { 0 } else { missing },
            "next": (lease.renews && missing == 0 && next > lease.agreed).then(|| tokens(next)),
            "paid": tokens(all.iter().map(|(_, it)| it.paid).sum::<Amount>()),
            "until": running.iter().map(|(_, it)| it.until_unix).min(),
            "wished": lease.renews,
            "stops": if lease.renews { stops } else { 0 },
            "renews": lease.renews,
            // Of which nothing runs any more, a rent does not come back.
            "looks": looks || (lease.renews && missing > 0 && !running.is_empty()),
            "closed": all.iter().all(|(_, it)| it.closed),
            "places": places.collect::<Vec<_>>(),
        }))
    };
    sets.iter().filter_map(rent).collect()
}

/// What the account went through, the newest first: what one entry did to all
/// copies of a rent is one line, or each would say the price of one.
fn moves(view: &LedgerView) -> Vec<Value> {
    let mut lines: Vec<(u64, Moved, Amount)> = Vec::new();
    for line in view.moves.iter().rev() {
        let last = lines.last_mut().filter(|last| last.0 == line.at_unix);
        match (last, line.what) {
            (Some((_, what, sum)), of) if *what == of => *sum = sum.saturating_add(line.amount),
            // A copy that goes on elsewhere: what comes back is set aside again.
            (Some((_, what, sum)), Moved::SetAside | Moved::Returned)
                if matches!(what, Moved::SetAside | Moved::Returned) =>
            {
                if line.amount > *sum {
                    *what = line.what;
                }
                *sum = sum.abs_diff(line.amount);
            }
            _ => lines.push((line.at_unix, line.what, line.amount)),
        }
    }
    lines.retain(|(_, _, amount)| *amount > 0);
    let told = |(at, what, amount)| {
        let (what, comes) = match what {
            Moved::Bought => ("bought", true),
            Moved::Granted => ("given", true),
            Moved::Cashed => ("sold", false),
            Moved::SetAside => ("set aside", false),
            Moved::Rent => ("rent paid, from what was set aside", false),
            Moved::Returned => ("back from what was set aside", true),
            Moved::Earned => ("earned", true),
            Moved::Caution => ("at stake, yours again", true),
            Moved::Lost => ("lost for a lease left early", false),
        };
        json!({ "at": at, "what": what, "comes": comes, "amount": tokens(amount) })
    };
    lines.into_iter().map(told).collect()
}

mod asked;
mod command;
mod print;
pub(crate) use command::{MarketAction, command};
use print::render;

#[cfg(test)]
mod tests;
