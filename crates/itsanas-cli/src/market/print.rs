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
        "account: {} tokens ({} EUR), {} set aside, {} waited for, {} being paid out",
        text(&shown["free"]),
        text(&shown["worth"]),
        text(&shown["held"]),
        text(&shown["waiting"]),
        text(&shown["leaving"])
    );
    if let Some(price) = shown["usual"].as_str() {
        let _ = writeln!(out, "the usual price: {price} tokens a TB a month");
    }
    let lists: [List<'_>; 7] = [
        ("plans of the house", "plans", plan),
        ("your offers", "offers", my_offer),
        ("leases", "leases", lease),
        ("room you want or bid for", "wants", want),
        ("offers of others", "others", offer),
        ("room others want", "wanted", want),
        ("last movements", "moves", moved),
    ];
    for (title, key, words) in lists {
        let rows = shown[key].as_array().map_or(&[][..], Vec::as_slice);
        let _ = writeln!(out, "{title}");
        for row in rows.iter().take(20) {
            let id = text(&row["id"]).get(..12).unwrap_or_default();
            let _ = writeln!(out, "  {id}  {}", words(row));
        }
        if rows.is_empty() {
            let _ = writeln!(out, "  none");
        }
    }
    out
}

fn plan(row: &Value) -> String {
    format!(
        "{}: {} tokens a month, {} a month paid a year ahead",
        size(&row["bytes"]),
        text(&row["month"]),
        text(&row["year"])
    )
}

fn my_offer(row: &Value) -> String {
    let price = row["price"].as_str().map_or_else(
        || "at the prices of the house".to_owned(),
        |price| format!("at {price} tokens a TB a month"),
    );
    let over = if row["open"] == true {
        ""
    } else {
        ", withdrawn or over"
    };
    format!(
        "{} ({} rented) {price}{over}",
        size(&row["bytes"]),
        size(&row["rented"])
    )
}

pub(super) fn lease(row: &Value) -> String {
    let who = if row["hosting"] == true {
        "you keep"
    } else {
        "you rent"
    };
    let state = match (
        row["runs"] == true,
        row["closed"] == true,
        row["renews"] == true,
    ) {
        (true, _, _) if row["moves"] == true => {
            "running, goes on elsewhere: this machine is not there enough"
        }
        (true, _, true) => "running, goes on at its end",
        (true, _, false) => "running",
        (false, false, _) => "ended, not settled yet",
        (false, true, _) => "settled",
    };
    format!(
        "{who} {} at {} tokens a month, {} paid, {state}{}",
        size(&row["bytes"]),
        text(&row["month"]),
        text(&row["paid"]),
        looked(&row["looked"])
    )
}

/// What the account's own looks at the room it rents came to.
fn looked(looked: &Value) -> String {
    if looked.is_null() {
        return String::new();
    }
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
    passed + failed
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
        None => "no bid yet".to_owned(),
        Some(best) if row["leading"] == true => format!("yours at {best} so far"),
        Some(best) => format!("{best} so far"),
    };
    let least = match row["least"].as_u64() {
        None | Some(0) => String::new(),
        Some(least) => format!(", on at least {} of the time", share(least)),
    };
    format!(
        "{} for {} months, {} tokens a TB a month at most{least}, {asked}{}",
        size(&row["bytes"]),
        row["months"],
        text(&row["ceiling"]),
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
        "{} at {} tokens a TB a month, {there}, {}{}{outside}",
        size(&row["left"]),
        text(&row["price"]),
        row["country"].as_str().unwrap_or("country not said"),
        known(row)
    )
}

fn moved(row: &Value) -> String {
    let sign = if row["comes"] == true { "+" } else { "-" };
    format!("{sign}{} {}", text(&row["amount"]), text(&row["what"]))
}
