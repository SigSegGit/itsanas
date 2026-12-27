//! `itsanas market`: what a person types, and what becomes of it.

use std::path::Path;

use clap::Subcommand;
use itsanas_ledger::book::MAX_COPIES;
use itsanas_node::config::parse_size;

use super::render;
use crate::desk::Ask;

/// What `itsanas market` does; with none, it shows the account and the offers.
#[derive(Debug, Subcommand)]
pub(crate) enum MarketAction {
    /// Offer SIZE of this machine's space at PRICE tokens a terabyte a month,
    /// or at the prices of the house, `house`, for who runs the network.
    Offer {
        size: String,
        price: String,
        /// Until when, in days from now; three years when not said.
        #[arg(long)]
        days: Option<u64>,
        /// What you lose if you stop before is said first; this agrees to it.
        #[arg(long)]
        yes: bool,
    },
    /// Take an offer of yours back, or room you want nobody has bid for yet.
    Withdraw { id: String },
    /// Rent SIZE for a month or more, paid from the account: the cheapest
    /// machines of different people, one for each copy, or nothing.
    Rent {
        size: String,
        /// The most it may cost, in tokens, for all copies and all the time.
        /// Without it, what it costs is said and nothing is rented.
        #[arg(long, value_name = "TOKENS")]
        at_most: Option<String>,
        /// How many copies there are to be; two when not said.
        #[arg(long, value_parser = clap::value_parser!(u8).range(1..=i64::from(MAX_COPIES)))]
        copies: Option<u8>,
        /// Have this offer among them.
        #[arg(long, value_name = "ID")]
        with: Option<String>,
        #[arg(long, default_value_t = 1)]
        months: u8,
        /// Go on for as long at the end, on another machine if this one failed,
        /// until `renew ID off`.
        #[arg(long)]
        renew: bool,
    },
    /// Ask for SIZE at PRICE tokens a terabyte a month at most for all copies,
    /// two of them: the two members who ask least in the time given have it.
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
    /// What that sets aside from your account is said first.
    Bid {
        id: String,
        price: String,
        #[arg(long)]
        yes: bool,
    },
    /// Whether a lease goes on at its end: `on` or `off`.
    Renew {
        id: String,
        on: String,
        /// The most all its copies may cost a month from then on, in tokens;
        /// what they do now when not said.
        #[arg(long, value_name = "TOKENS")]
        at_most: Option<String>,
    },
    /// End a lease now, and those of the other copies when it is you who rents:
    /// what is not served comes back. Leave one you keep, and you lose what is
    /// at stake. What it costs is said first.
    End {
        id: String,
        #[arg(long)]
        yes: bool,
    },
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
            yes,
        }) => {
            let days = days.map(|days| days.to_string()).unwrap_or_default();
            ask(&[
                ("action", "offer"),
                ("bytes", &size(of)?),
                ("amount", price),
                ("time", &days),
                ("sure", &yes.to_string()),
            ])
        }
        Some(MarketAction::Withdraw { id }) => ask(&[("action", "withdraw"), ("id", id)]),
        Some(MarketAction::Rent {
            size: of,
            at_most,
            copies,
            with,
            months,
            renew,
        }) => ask(&[
            ("action", if at_most.is_some() { "take" } else { "quote" }),
            ("amount", at_most.as_deref().unwrap_or_default()),
            ("id", with.as_deref().unwrap_or_default()),
            (
                "copies",
                &copies.map(|copies| copies.to_string()).unwrap_or_default(),
            ),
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
        Some(MarketAction::Bid { id, price, yes }) => ask(&[
            ("action", "bid"),
            ("id", id),
            ("amount", price),
            ("sure", &yes.to_string()),
        ]),
        Some(MarketAction::Renew { id, on, at_most }) => ask(&[
            ("action", "renew"),
            ("id", id),
            ("renews", on),
            ("amount", at_most.as_deref().unwrap_or_default()),
        ]),
        Some(MarketAction::End { id, yes }) => {
            ask(&[("action", "end"), ("id", id), ("sure", &yes.to_string())])
        }
        Some(MarketAction::Buy { money, currency }) => {
            ask(&[("action", "buy"), ("amount", money), ("currency", currency)])
        }
        Some(MarketAction::Sell { tokens, currency }) => ask(&[
            ("action", "sell"),
            ("amount", tokens),
            ("currency", currency),
        ]),
    };
    let shown = crate::desk::shown(home, &ask)?;
    print!("{}", render(&shown));
    if shown["ask"].is_object() {
        // A script must not take it for done.
        return Err(crate::error::CliError::Usage(
            "nothing is done yet: the same with --yes does it".to_owned(),
        ));
    }
    Ok(())
}
