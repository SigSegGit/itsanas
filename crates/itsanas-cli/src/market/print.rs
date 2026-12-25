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

fn lease(row: &Value) -> String {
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
        (true, _, true) => "running, goes on at its end",
        (true, _, false) => "running",
        (false, false, _) => "ended, not settled yet",
        (false, true, _) => "settled",
    };
    format!(
        "{who} {} at {} tokens a month, {} paid, {state}",
        size(&row["bytes"]),
        text(&row["month"]),
        text(&row["paid"])
    )
}

fn want(row: &Value) -> String {
    let asked = match row["best"].as_str() {
        None => "no bid yet".to_owned(),
        Some(best) if row["leading"] == true => format!("yours at {best} so far"),
        Some(best) => format!("{best} so far"),
    };
    format!(
        "{} for {} months, {} tokens a TB a month at most, {asked}",
        size(&row["bytes"]),
        row["months"],
        text(&row["ceiling"])
    )
}

fn offer(row: &Value) -> String {
    let outside = if row["allowed"] == true {
        ""
    } else {
        ", outside your countries"
    };
    format!(
        "{} at {} tokens a TB a month, {}{outside}",
        size(&row["left"]),
        text(&row["price"]),
        row["country"].as_str().unwrap_or("country not said")
    )
}

fn moved(row: &Value) -> String {
    let sign = if row["comes"] == true { "+" } else { "-" };
    format!("{sign}{} {}", text(&row["amount"]), text(&row["what"]))
}
