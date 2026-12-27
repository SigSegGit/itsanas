//! The market in a terminal.

use std::fmt::Write as _;

use itsanas_node::config::format_size;
use serde_json::Value;

/// A list: its title, its key, and a line of it in words.
type List<'a> = (&'a str, &'a str, fn(&Value) -> String);

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

fn size(value: &Value) -> String {
    format_size(value.as_u64().unwrap_or(0))
}

pub(super) fn render(shown: &Value) -> String {
    if shown["there"] != true {
        return "this network keeps no accounts of rented room\n".to_owned();
    }
    let mut out = String::new();
    if let Some(said) = shown["said"].as_str() {
        let _ = writeln!(out, "{said}\n");
    }
    if shown["rehearsal"] == true {
        let _ = writeln!(out, "a rehearsal: these tokens are worth nothing");
    }
    let _ = writeln!(
        out,
        "account: {} tokens ({} EUR), {} set aside, {} at stake, {} being paid out",
        text(&shown["free"]),
        text(&shown["worth"]),
        text(&shown["held"]),
        text(&shown["waiting"]),
        text(&shown["leaving"])
    );
    if let Some(price) = shown["usual"].as_str() {
        let _ = writeln!(
            out,
            "the reference price of a place you let: {price} tokens a TB a month, before the network's share"
        );
    }
    if let Some(words) = shown["ask"]["words"].as_str() {
        let when = shown["ask"]["when"].as_u64();
        let when = when.and_then(crate::control::describe_moment);
        let count = format!("{} tokens", text(&shown["ask"]["count"]));
        let words = words
            .replace("{count}", &count)
            .replace("{when}", &when.unwrap_or_default());
        let _ = writeln!(out, "{words}\n");
    }
    if let Some(cap) = shown["cap"].as_str() {
        let _ = writeln!(
            out,
            "a lease of yours ended before its time: until it was to end, {cap} tokens a TB a month at most"
        );
    }
    if !shown["quote"].is_null() {
        let _ = writeln!(out, "{}", quote(&shown["quote"]));
    }
    let lists: [List<'_>; 8] = [
        ("rent room", "plans", plan),
        ("your offers", "offers", my_offer),
        ("what you rent", "rents", rent),
        ("what you keep for others", "leases", lease),
        ("room you want or bid for", "wants", want),
        ("offers of others", "others", offer),
        ("room others want", "wanted", want),
        ("last movements", "moves", moved),
    ];
    for (title, key, words) in lists {
        let rows = shown[key].as_array().map_or(&[][..], Vec::as_slice);
        let _ = writeln!(out, "{title}");
        for row in rows.iter().take(20) {
            let id = text(&row["id"]).get(..12);
            let id = id.map(|id| format!("{id}  ")).unwrap_or_default();
            let _ = writeln!(out, "  {id}{}", words(row));
        }
        if rows.is_empty() {
            let _ = writeln!(out, "  none");
        }
    }
    out
}

/// Where the copies of a rent would be.
fn places(row: &Value) -> String {
    let places = row["places"].as_array().map_or(&[][..], Vec::as_slice);
    let where_to: Vec<&str> = places
        .iter()
        .map(|place| place["country"].as_str().unwrap_or("country not said"))
        .collect();
    format!("{} copies ({})", places.len(), where_to.join(", "))
}

fn plan(row: &Value) -> String {
    let year = row["year"]
        .as_str()
        .map(|year| format!(", {year} a month paid a year ahead"))
        .unwrap_or_default();
    format!(
        "{} in {}: {} tokens a month in all{year}",
        size(&row["bytes"]),
        places(row),
        text(&row["month"]),
    )
}

/// What a rent would cost, all copies counted.
fn quote(row: &Value) -> String {
    format!(
        "{} for {} months, in {}: {} tokens in all, {} a month\nnothing is rented yet: the same with --at-most {3} rents it",
        size(&row["bytes"]),
        row["months"],
        places(row),
        text(&row["total"]),
        text(&row["month"]),
    )
}

fn my_offer(row: &Value) -> String {
    let price = row["price"].as_str().map_or_else(
        || "at the prices of the house".to_owned(),
        |price| format!("at {price} tokens a TB a month"),
    );
    let over = if row["open"] != true {
        ", withdrawn or over".to_owned()
    } else if let Some(more) = row["lacks"].as_str() {
        format!(
            ", not all of it can be rented: {more} more tokens are needed on the account to stand behind it"
        )
    } else {
        String::new()
    };
    format!(
        "{} ({} rented) {price}{over}",
        size(&row["bytes"]),
        size(&row["rented"])
    )
}

fn state(row: &Value) -> &'static str {
    match (
        row["runs"] == true,
        row["closed"] == true,
        row["renews"] == true,
    ) {
        (true, _, true) => "goes on at its end",
        (true, _, false) => "stops at its end",
        (false, false, _) => "ended, not settled yet",
        (false, true, _) => "settled",
    }
}

/// Room rented, all its copies at one price.
pub(super) fn rent(row: &Value) -> String {
    let places = row["places"].as_array().map_or(&[][..], Vec::as_slice);
    let copies = row["copies"].as_u64().unwrap_or(0);
    let mut out = format!(
        "{}, copies there: {} of {copies}, {} tokens a month in all, {} paid, {}",
        size(&row["bytes"]),
        places.len(),
        text(&row["month"]),
        text(&row["paid"]),
        state(row)
    );
    if let Some(next) = row["next"].as_str() {
        let _ = write!(
            out,
            "; from then on it costs {next} a month: `renew ID on --at-most {next}` agrees to it"
        );
    }
    let count = |key: &str| row[key].as_u64().unwrap_or(0);
    if places.is_empty() && row["looks"] == true {
        out += "; no copy at present: other machines are looked for within your price, and what is not served is given back";
    } else if count("missing") > 0 {
        out += "; a copy is missing";
        if row["looks"] == true {
            out += ", another machine is looked for within your price";
        }
    }
    if count("stops") > 0 {
        let _ = write!(
            out,
            "; machines that stop then: {}, and others are looked for within your price",
            count("stops")
        );
    }
    for (at, place) in (1..).zip(places) {
        let _ = write!(out, "\n                copy {at}{}", looked(place));
    }
    out
}

fn lease(row: &Value) -> String {
    format!(
        "{} at {} tokens a month, {} paid, {} at stake if you leave, {}",
        size(&row["bytes"]),
        text(&row["month"]),
        text(&row["paid"]),
        text(&row["stake"]),
        state(row)
    )
}

/// What the account's own looks at the room it rents came to.
fn looked(looked: &Value) -> String {
    let passed = match looked["passed"].as_u64() {
        Some(at) => {
            let at = crate::control::describe_moment(at).unwrap_or_default();
            format!(", {} found there on {at}", size(&looked["held"]))
        }
        None => ", not looked at yet".to_owned(),
    };
    let failed = if looked["failed"] == true {
        ", failed since"
    } else {
        ""
    };
    let missed = match looked["missed"].as_u64() {
        None | Some(0) => String::new(),
        Some(days) => format!(", days this machine has not reached it: {days}"),
    };
    passed + failed + &missed
}

/// Per mille as per cent.
fn share(value: u64) -> String {
    let part = match value % 10 {
        0 => String::new(),
        part => format!(".{part}"),
    };
    format!("{}{part} %", value / 10)
}

/// What is known of who offers or wants room, from its leases.
fn known(row: &Value) -> String {
    let of = |key: &str| row["record"][key].as_u64().unwrap_or(0);
    let mut out = String::new();
    for (count, words) in [
        (of("kept"), "months kept for others"),
        (of("rented"), "months rented"),
        (of("left"), "leases left early"),
        (of("failed"), "leases failed"),
    ] {
        if count > 0 {
            let _ = write!(out, ", {count} {words}");
        }
    }
    out
}

fn want(row: &Value) -> String {
    let asked = match row["best"].as_str() {
        Some(best) if row["leading"] == true => format!("yours at {best} so far"),
        _ => format!("{} bids so far", row["bids"]),
    };
    let least = match row["least"].as_u64() {
        None | Some(0) => String::new(),
        Some(least) => format!(", on at least {} of the time", share(least)),
    };
    format!(
        "{} in {} copies for {} months, {} tokens a TB a month at most{}{least}, {asked}{}",
        size(&row["bytes"]),
        row["copies"],
        row["months"],
        text(&row["ceiling"]),
        if row["mine"] == true {
            " for all"
        } else {
            " for yours"
        },
        known(row)
    )
}

fn offer(row: &Value) -> String {
    let outside = if row["allowed"] == true {
        ""
    } else {
        ", outside your countries"
    };
    let there = row["found"].as_u64().map_or_else(
        || "not measured yet".to_owned(),
        |there| format!("on {} of the time", share(there)),
    );
    format!(
        "{}, {there}, {}{}{outside}",
        size(&row["left"]),
        row["country"].as_str().unwrap_or("country not said"),
        known(row)
    )
}

fn moved(row: &Value) -> String {
    let sign = if row["comes"] == true { "+" } else { "-" };
    format!("{sign}{} {}", text(&row["amount"]), text(&row["what"]))
}
