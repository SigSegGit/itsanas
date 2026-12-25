//! Room for rent (`itsanas market`, Settings, `/api/market`): what the
//! coordinators' ledger says of this account, the offers of others, and what a
//! person says to it. The rules are the ledger's
//! ([`itsanas_node::market`]); a lease reaches a machine's own room at once
//! here, and at the other side with its next publication.

use std::fmt::Write as _;
use std::path::Path;

use clap::Subcommand;
use itsanas_coord::protocol::{LedgerView, MANY_VERSION};
use itsanas_coord::server::CoordClient;
use itsanas_discover::now_unix;
use itsanas_ledger::book::Wallet;
use itsanas_ledger::{Entry, Hash};
use itsanas_node::config::{format_size, parse_size};
use itsanas_node::coordinator::dial;
use itsanas_node::market::{self, EURO, Micro, PERIOD, cost, hex};
use itsanas_store::countries::Fence;
use serde_json::{Value, json};

use crate::desk::Ask;
use crate::failure::Failure;
use crate::node::Node;

const DAY: u64 = 86_400;

/// How long an offer stands when nothing is said.
const STANDS: u64 = 365;

/// What `itsanas market` does; with none, it shows the account and the offers.
#[derive(Debug, Subcommand)]
pub(crate) enum MarketAction {
    /// Offer SIZE of this machine's space at PRICE euros a terabyte a month.
    Offer {
        size: String,
        price: String,
        /// Until when, in days from now; 365 when not said.
        #[arg(long)]
        days: Option<u64>,
    },
    /// Take an offer of yours back. What is rented from it runs to its end.
    Withdraw { id: String },
    /// Rent SIZE of the offer ID, for a month or more, paid from the account.
    Take {
        id: String,
        size: String,
        #[arg(long, default_value_t = 1)]
        months: u8,
    },
    /// End a lease now. What was kept until then is paid, the rest comes back.
    End { id: String },
    /// Put EUROS on the account.
    PayIn { euros: String },
    /// Have EUROS paid out.
    CashOut { euros: String },
}

fn usage(what: impl Into<String>) -> Failure {
    Failure::Usage(what.into())
}

/// `2.50`: two decimals, and more only when there are some.
pub(crate) fn euros(amount: Micro) -> String {
    let part = format!("{:06}", amount % EURO);
    let kept = part.trim_end_matches('0').len().max(2);
    format!("{}.{}", amount / EURO, &part[..kept])
}

/// `2.5` or `2,5` euros.
pub(crate) fn parse_euros(text: &str) -> Option<Micro> {
    let text = text.trim().replace(',', ".");
    let (whole, part) = text.split_once('.').unwrap_or((&text, ""));
    if part.len() > 6 || !part.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let part: u64 = format!("{part:0<6}").parse().ok()?;
    whole
        .parse::<u64>()
        .ok()?
        .checked_mul(EURO)?
        .checked_add(part)
}

/// Two entries alike are one in the ledger: this tells apart those that begin
/// from another state of the account. Asked again because no answer came, an
/// entry is the same, and done once.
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
pub(crate) struct Wish<'a> {
    pub action: &'a str,
    pub id: &'a str,
    pub bytes: Option<u64>,
    pub amount: &'a str,
    /// Days of an offer, or months of a lease.
    pub time: Option<u64>,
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
    let amount = || parse_euros(wish.amount).ok_or_else(|| usage("Type an amount, as in 2.50."));
    let bytes = || wish.bytes.ok_or_else(|| usage("Type a size."));
    let (entry, said) = match wish.action {
        "offer" => {
            let (bytes, price) = (bytes()?, amount()?);
            if bytes > node.config.offered_bytes() {
                return Err(usage(format!(
                    "this machine offers {} in all: offer more space first",
                    format_size(node.config.offered_bytes())
                )));
            }
            let days = wish.time.unwrap_or(STANDS);
            let entry = Entry::Offer {
                device: node.store.device_id(),
                bytes,
                price,
                // To the end of a day: the same offer again is the same.
                until_unix: (now / DAY + 1).saturating_add(days).saturating_mul(DAY),
                country: node.config.country,
                nonce: nonce(&view.wallet),
            };
            (entry, "Offered. Others see it while this machine is on.")
        }
        "withdraw" => {
            let offer = named(view.offers.iter().map(|(id, _)| *id), wish.id)?;
            (
                Entry::Withdraw { offer },
                "Withdrawn. What is rented from it runs to its end.",
            )
        }
        "take" => (
            lease(node, &mut client, wish, (bytes()?, nonce(&view.wallet)))?,
            "Rented. Your copies go there once that machine has heard of it, within the hour.",
        ),
        "end" => {
            let lease = named(view.wallet.leases.iter().copied(), wish.id)?;
            (
                Entry::End { lease },
                "Ended. It is settled once both sides have counted; the rest comes back.",
            )
        }
        "cash" => (
            Entry::Cash {
                amount: amount()?,
                nonce: nonce(&view.wallet),
            },
            "Asked. It leaves the account once it is paid out.",
        ),
        "payin" => {
            let (at, mut till) = market::pay_in(node, view.terms.cashier, amount()?)?;
            let mut shown = shown(node, &mut till, now_unix())?;
            shown["said"] = at
                .unwrap_or_else(|| "It is on the account.".to_owned())
                .into();
            return Ok(shown);
        }
        _ => return Err(usage("that is not something the market does")),
    };
    market::say(node, &mut client, &view.chain, entry)?;
    // Agreeing took its time: a lease ended a second ago no longer runs.
    let mut shown = shown(node, &mut client, now_unix())?;
    shown["said"] = said.into();
    Ok(shown)
}

/// The lease `wish` asks for, of an offer the account may keep copies at.
fn lease(
    node: &Node,
    client: &mut CoordClient,
    wish: &Wish<'_>,
    (bytes, nonce): (u64, u64),
) -> Result<Entry, Failure> {
    let offers = market::offers(client)?;
    let id = named(offers.iter().map(|row| row.id), wish.id)?;
    let row = offers
        .iter()
        .find(|row| row.id == id)
        .ok_or_else(|| usage("that offer is gone"))?;
    let allowed = itsanas_store::countries::account(&node.store, &node.vault)?;
    let country = country_of(row);
    if let Some(allowed) = allowed
        && !country.is_some_and(|country| allowed.contains(&country))
    {
        return Err(usage(format!(
            "your copies stay in {}: that machine is not said to be there",
            itsanas_store::countries::written(&allowed, ", ")
        )));
    }
    let periods = u8::try_from(wish.time.unwrap_or(1)).map_err(|_| usage("12 months at most"))?;
    Ok(Entry::Take {
        offer: id,
        bytes,
        periods,
        // What was seen is what is paid: an offer never changes its price.
        price: row.offer.price,
        nonce,
    })
}

/// Where the machine of an offer says it is, by its own signature.
fn country_of(row: &itsanas_coord::protocol::OfferRow) -> Option<itsanas_ledger::Country> {
    row.place
        .filter(|signed| signed.place.device == row.offer.device && signed.verify_origin().is_ok())
        .and_then(|signed| signed.place.country)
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
    let others: Vec<Value> = market::offers(client)?
        .iter()
        .filter(|row| row.offer.host != me)
        .map(|row| {
            let country = country_of(row);
            json!({
                "id": hex(&row.id),
                "left": row.offer.left,
                "price": euros(row.offer.price),
                "until": row.offer.until_unix,
                "country": country.map(|country| country.to_string()),
                "allowed": fence.allowed.as_ref().is_none_or(|allowed| {
                    country.is_some_and(|country| allowed.contains(&country))
                }),
            })
        })
        .collect();
    let mine: Vec<Value> = view
        .offers
        .iter()
        .map(|(id, offer)| {
            json!({
                "id": hex(id),
                "bytes": offer.bytes,
                "rented": offer.bytes - offer.left.min(offer.bytes),
                "price": euros(offer.price),
                "until": offer.until_unix,
                "open": offer.open && offer.until_unix > now,
                "here": offer.device == node.store.device_id(),
            })
        })
        .collect();
    Ok(json!({
        "there": true,
        "rehearsal": view.terms.rehearsal,
        "commission": u64::from(view.terms.commission_per_mille),
        "least": euros(view.terms.least_payout),
        "free": euros(view.wallet.free),
        "held": euros(view.wallet.held),
        "leaving": euros(view.wallet.leaving),
        "offers": mine,
        "leases": leases(&view, me, now),
        "others": others,
    }))
}

fn leases(view: &LedgerView, me: itsanas_crypto::UserId, now: u64) -> Vec<Value> {
    view.leases
        .iter()
        .map(|(id, lease)| {
            let paid = lease.said.iter().filter_map(|said| said.paid).sum();
            let whole = cost((lease.bytes >> 20).saturating_mul(PERIOD), lease.price);
            json!({
                "id": hex(id),
                "hosting": lease.host == me,
                "bytes": lease.bytes,
                "price": euros(lease.price),
                "month": euros(whole),
                "until": lease.until_unix,
                "runs": now < lease.until_unix,
                "held": euros(lease.held),
                "paid": euros(paid),
                "closed": lease.closed,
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
        }) => ask(&[
            ("action", "take"),
            ("id", id),
            ("bytes", &size(of)?),
            ("time", &months.to_string()),
        ]),
        Some(MarketAction::End { id }) => ask(&[("action", "end"), ("id", id)]),
        Some(MarketAction::PayIn { euros }) => ask(&[("action", "payin"), ("amount", euros)]),
        Some(MarketAction::CashOut { euros }) => ask(&[("action", "cash"), ("amount", euros)]),
    };
    print!("{}", render(&crate::desk::shown(home, &ask)?));
    Ok(())
}

fn render(shown: &Value) -> String {
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    let size = |value: &Value| format_size(value.as_u64().unwrap_or(0));
    let short = |row: &Value| text(&row["id"])[..12].to_owned();
    let rows = |key: &str| shown[key].as_array().cloned().unwrap_or_default();
    let mut out = String::new();
    if shown["there"] != true {
        return "this network keeps no accounts of rented room\n".to_owned();
    }
    if let Some(said) = shown["said"].as_str() {
        let _ = writeln!(out, "{said}\n");
    }
    if shown["rehearsal"] == true {
        let _ = writeln!(out, "a rehearsal: these euros are worth nothing");
    }
    let _ = writeln!(
        out,
        "account: {} EUR, {} set aside for leases, {} being paid out",
        text(&shown["free"]),
        text(&shown["held"]),
        text(&shown["leaving"])
    );
    for (title, key) in [
        ("your offers", "offers"),
        ("leases", "leases"),
        ("offers of others", "others"),
    ] {
        let _ = writeln!(out, "{title}");
        for row in rows(key) {
            let words = match key {
                "offers" => format!(
                    "{} ({} rented) at {} EUR a TB a month{}",
                    size(&row["bytes"]),
                    size(&row["rented"]),
                    text(&row["price"]),
                    if row["open"] == true {
                        ""
                    } else {
                        ", withdrawn or over"
                    }
                ),
                "leases" => format!(
                    "{} {} at {} EUR a month, {} paid, {}",
                    if row["hosting"] == true {
                        "you keep"
                    } else {
                        "you rent"
                    },
                    size(&row["bytes"]),
                    text(&row["month"]),
                    text(&row["paid"]),
                    match (row["runs"] == true, row["closed"] == true) {
                        (true, _) => "running",
                        (false, false) => "ended, not settled yet",
                        (false, true) => "settled",
                    }
                ),
                _ => format!(
                    "{} at {} EUR a TB a month, {}{}",
                    size(&row["left"]),
                    text(&row["price"]),
                    row["country"].as_str().unwrap_or("country not said"),
                    if row["allowed"] == true {
                        ""
                    } else {
                        ", outside your countries"
                    }
                ),
            };
            let _ = writeln!(out, "  {}  {words}", short(&row));
        }
        if rows(key).is_empty() {
            let _ = writeln!(out, "  none");
        }
    }
    out
}

/// `itsanas country`: where this machine is, and where the copies may be.
pub(crate) fn country_command(
    home: &Path,
    country: Option<&str>,
    copies_in: Option<&str>,
) -> crate::error::Result<()> {
    let mut fields = Vec::new();
    if let Some(country) = country {
        fields.push(("country", if country == "none" { "" } else { country }));
    }
    if let Some(copies) = copies_in {
        fields.push(("countries", if copies == "anywhere" { "" } else { copies }));
    }
    let ask = if fields.is_empty() {
        "copies"
    } else {
        "copies.save"
    };
    let shown = crate::desk::shown(home, &Ask::new(ask, &fields))?;
    let said = |key: &str, none: &str| match shown[key].as_str() {
        Some(words) if !words.is_empty() => words.to_owned(),
        _ => none.to_owned(),
    };
    println!(
        "this machine says it is in: {}",
        said("country", "nothing said")
    );
    println!(
        "copies may be in:           {}",
        said("countries", "any country")
    );
    if shown["hostsKnown"].as_u64().is_some_and(|known| known > 0) && shown["countries"] != "" {
        println!(
            "hosts known to be there:    {} of {}",
            shown["hostsAllowed"], shown["hostsKnown"]
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use itsanas_net::PeerServer;

    use super::*;
    use crate::testing::{hosting, member, noise, with_ledger};

    const GB: u64 = 1_000_000_000;

    #[test]
    fn euros_are_read_and_written_as_a_person_does() {
        for (text, amount) in [
            ("2", 2 * EURO),
            ("2.5", 2_500_000),
            ("2,50", 2_500_000),
            ("0.000001", 1),
        ] {
            assert_eq!(parse_euros(text), Some(amount), "{text}");
        }
        for wrong in ["", "-1", "1.0000001", "1.2.3", "a", "99999999999999999999"] {
            assert_eq!(parse_euros(wrong), None, "{wrong}");
        }
        assert_eq!(euros(2_500_000), "2.50");
        assert_eq!(euros(12_345), "0.012345");
        assert_eq!(euros(0), "0.00");
    }

    fn do_it(node: &Node, action: &str, id: &str, bytes: Option<u64>, amount: &str) -> Value {
        let wish = Wish {
            action,
            id,
            bytes,
            amount,
            time: None,
        };
        change(node, &wish, itsanas_discover::now_unix())
            .unwrap_or_else(|failure| panic!("{action}: {}", failure.message()))
    }

    fn round(node: &Node) {
        let now = itsanas_discover::now_unix();
        crate::phone::sync_node(node, false, now)
            .unwrap_or_else(|failure| panic!("a round: {}", failure.message()));
    }

    /// Room rented on a rehearsal is real room: the files of an account that
    /// offers nothing go to the machine it rents from, and not a byte before
    /// that. Sabotages: leave leases out of what a machine gives; leave their
    /// hosts out of those a round dials.
    #[test]
    fn red_team_an_account_that_offers_nothing_keeps_its_files_in_room_it_rents() {
        with_ledger(|coordinator, _| {
            let dir = tempfile::tempdir().expect("tempdir");
            let door = PeerServer::bind("127.0.0.1:0").expect("bind");
            let nas = &dir.path().join("nas");
            let (mut nas, _) = member(nas, coordinator, "alice", None, Some(&door));
            nas.config.pledge_bytes = 4 * GB;
            let bob = member(&dir.path().join("bob"), coordinator, "bob", None, None).0;
            bob.store
                .write_file("photo.jpg", &noise(300_000))
                .expect("write");
            bob.store.flush_segment().expect("flush");
            let held = || nas.vault.held_bytes_for(bob.store.owner()).expect("held");

            do_it(&nas, "offer", "", Some(3 * GB), "5");
            // Nobody to send to yet: the round says so.
            let alone = hosting(&door, &nas, |_| {
                crate::phone::sync_node(&bob, false, itsanas_discover::now_unix())
            });
            assert!(alone.is_err());
            assert_eq!(held(), 0, "stored before anything was rented");

            let shown = do_it(&bob, "payin", "", None, "20");
            assert_eq!(shown["free"], "20.00", "{shown}");
            let offer = shown["others"][0]["id"]
                .as_str()
                .expect("offered")
                .to_owned();
            let shown = do_it(&bob, "take", &offer[..12], Some(2 * GB), "");
            assert_eq!(shown["leases"][0]["runs"], true, "{shown}");
            assert_eq!(shown["others"][0]["left"], GB, "{shown}");
            println!("{}", render(&shown));

            // The host hears of it with its next publication.
            let shown = to_json(&nas, itsanas_discover::now_unix()).expect("shown");
            assert_eq!(shown["offers"][0]["rented"], 2 * GB, "{shown}");
            hosting(&door, &nas, |_| round(&bob));
            assert!(held() >= 300_000, "the room rented took nothing");

            let lease = shown["leases"][0]["id"]
                .as_str()
                .expect("leased")
                .to_owned();
            let shown = do_it(&bob, "end", &lease, None, "");
            assert_eq!(shown["leases"][0]["runs"], false, "{shown}");
            assert_eq!(itsanas_node::rooms::sources(&bob.home), []);
        });
    }

    /// Sabotage: do not look where the machine of an offer says it is.
    #[test]
    fn red_team_room_is_not_rented_outside_the_countries_of_the_account() {
        with_ledger(|coordinator, _| {
            let dir = tempfile::tempdir().expect("tempdir");
            let door = PeerServer::bind("127.0.0.1:0").expect("bind");
            let nas = &dir.path().join("nas");
            let (mut nas, _) = member(nas, coordinator, "alice", None, Some(&door));
            nas.config.pledge_bytes = 4 * GB;
            nas.config.country = Some("FR".parse().expect("a country"));
            let now = itsanas_discover::now_unix();
            let mut client = dial(&nas).expect("dial");
            itsanas_node::coordinator::say_country(&mut client, &nas.config, &nas.device, now)
                .expect("said");
            do_it(&nas, "offer", "", Some(3 * GB), "5");

            let bob = member(&dir.path().join("bob"), coordinator, "bob", None, None).0;
            let shown = do_it(&bob, "payin", "", None, "20");
            assert_eq!(shown["others"][0]["country"], "FR", "{shown}");
            let id = shown["others"][0]["id"]
                .as_str()
                .expect("offered")
                .to_owned();
            let take = Wish {
                action: "take",
                id: &id,
                bytes: Some(GB),
                amount: "",
                time: None,
            };
            let only = |list: &str| {
                let list = itsanas_placement::country::parse_list(list).expect("a list");
                itsanas_store::countries::set(&bob.store, &bob.vault, &list).expect("chosen");
            };
            only("PT, ES");
            let refused = change(&bob, &take, now).expect_err("rented in France");
            assert!(
                refused.message().contains("ES, PT"),
                "{}",
                refused.message()
            );
            only("PT, FR");
            if let Err(failure) = change(&bob, &take, now) {
                panic!("not rented: {}", failure.message());
            }
        });
    }

    /// Bob, whose copies go to a machine in France that he rents, and the
    /// machine. `body` is told how much it holds of his.
    fn renting(body: impl FnOnce(&Node, &Node, &PeerServer, &dyn Fn() -> u64)) {
        with_ledger(|coordinator, _| {
            let dir = tempfile::tempdir().expect("tempdir");
            let door = PeerServer::bind("127.0.0.1:0").expect("bind");
            let nas = &dir.path().join("nas");
            let (mut nas, _) = member(nas, coordinator, "alice", None, Some(&door));
            nas.config.pledge_bytes = 4 * GB;
            nas.config.country = Some("FR".parse().expect("a country"));
            let now = itsanas_discover::now_unix();
            let mut client = dial(&nas).expect("dial");
            itsanas_node::coordinator::say_country(&mut client, &nas.config, &nas.device, now)
                .expect("said");
            do_it(&nas, "offer", "", Some(3 * GB), "5");
            let bob = member(&dir.path().join("bob"), coordinator, "bob", None, None).0;
            let shown = do_it(&bob, "payin", "", None, "20");
            let offer = shown["others"][0]["id"].as_str().expect("offered");
            do_it(&bob, "take", offer, Some(2 * GB), "");
            to_json(&nas, now).expect("the host hears of it");
            let held = || nas.vault.held_bytes_for(bob.store.owner()).expect("held");
            body(&bob, &nas, &door, &held);
        });
    }

    fn only(node: &Node, list: &str) {
        let list = itsanas_placement::country::parse_list(list).expect("a list");
        itsanas_store::countries::set(&node.store, &node.vault, &list).expect("chosen");
    }

    fn write(node: &Node, bytes: usize) {
        node.store
            .write_file("photo.jpg", &noise(bytes))
            .expect("write");
        node.store.flush_segment().expect("flush");
    }

    /// A phone runs no daemon: its own round asks where the hosts are.
    /// Sabotage: do not hold the round of a phone to the countries.
    #[test]
    fn red_team_a_phone_sends_nothing_outside_the_countries_of_the_account() {
        renting(|bob, nas, door, held| {
            only(bob, "PT");
            write(bob, 300_000);
            let sync = || {
                hosting(door, nas, |_| {
                    let _ = crate::phone::sync_node(bob, false, itsanas_discover::now_unix());
                });
            };
            sync();
            assert_eq!(held(), 0, "its files left for France");
            only(bob, "PT, FR");
            sync();
            assert!(held() >= 300_000, "nothing went where it may");
        });
    }

    /// A copy lost by a host outside the countries is not sent to it again.
    /// Sabotage: send it whatever the account chose.
    #[test]
    fn red_team_reading_files_back_sends_nothing_outside_the_countries() {
        renting(|bob, nas, door, held| {
            write(bob, 300_000);
            hosting(door, nas, |_| round(bob));
            assert!(held() >= 300_000);
            let lose = || {
                let entry = bob.store.stat("photo.jpg").expect("read").expect("there");
                for chunk in &entry.chunks {
                    nas.vault
                        .remove_chunk(bob.store.owner(), chunk)
                        .expect("lost");
                }
                held()
            };
            let prove = || {
                let now = itsanas_discover::now_unix();
                itsanas_node::coordinator::hold_to_the_choice(bob, now).expect("held");
                hosting(door, nas, |_| {
                    crate::proof::prove(bob, &|| false).expect("proved");
                });
            };
            let left = lose();
            prove();
            assert!(held() >= 300_000, "a lost copy was not put back");
            lose();
            only(bob, "PT");
            prove();
            assert_eq!(held(), left, "sent to France again");
        });
    }

    /// No answer came, and it is asked again: the same entry, taken once.
    /// Sabotage: number entries by the clock.
    #[test]
    fn red_team_what_is_asked_again_for_want_of_an_answer_is_done_once() {
        let mut wallet = Wallet::default();
        let first = nonce(&wallet);
        assert_eq!(first, nonce(&wallet), "asked again it is another entry");
        wallet.free = 1;
        assert_ne!(first, nonce(&wallet), "a second one is taken for the first");
    }
}
