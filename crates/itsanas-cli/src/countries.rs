//! Where in the world the copies kept by others may be, and where this machine
//! says it is (`itsanas country`, Settings, `/api/copies`). The rule itself is
//! [`itsanas_store::countries`]'s.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::Path;

use clap::Args;
use itsanas_ledger::Country;
use itsanas_node::config::{Config, CountryChoice, clock_country, seen_in};
use itsanas_placement::country::{all, parse_list};
use itsanas_store::countries::{self, Fence, Proof, Rule, written};
use serde_json::{Value, json};

use crate::desk::Ask;
use crate::failure::Failure;
use crate::node::Node;

fn usage(what: &str) -> Failure {
    Failure::Usage(what.to_owned())
}

/// Most countries named one by one in a sentence.
const NAMED: usize = 12;

/// What `itsanas country` changes; with nothing, it shows both.
#[derive(Debug, Default, Args)]
pub(crate) struct CountryArgs {
    /// The country of this machine: two letters as in PT, `auto` for that of
    /// its clock, or `off` to say nothing.
    country: Option<String>,
    /// Where your copies may be: `PT,FR`, `mine` for the country of this
    /// machine alone, or `anywhere`. For the whole account.
    #[arg(long, value_name = "COUNTRIES")]
    copies_in: Option<String>,
    /// Anywhere but there, as in `PT,FR`.
    #[arg(long, value_name = "COUNTRIES", conflicts_with = "copies_in")]
    not_in: Option<String>,
    /// Never two copies in one country.
    #[arg(long, value_name = "on|off")]
    apart: Option<String>,
    /// How sure the country of a host must be: `any` takes one that says
    /// nothing, `likely` its word unless its address is elsewhere, `confirmed`
    /// both.
    #[arg(long, value_name = "any|likely|confirmed")]
    sure: Option<String>,
}

/// The country this machine says it is in, and the one the coordinator sees.
pub(crate) fn here(home: &Path, config: &Config) -> (Option<Country>, Option<Country>) {
    let seen = seen_in(home);
    (config.country.said(seen), seen)
}

/// Change what `field` names, for this machine and for the account.
///
/// # Errors
///
/// If something is not one of the choices, or cannot be written.
pub(crate) fn save<'a>(
    node: &Node,
    config: &mut Config,
    field: impl Fn(&str) -> Option<&'a str>,
) -> Result<(), Failure> {
    if let Some(typed) = field("country") {
        config.country = CountryChoice::parse(typed).map_err(usage)?;
    }
    let before = countries::account(&node.store, &node.vault)?;
    let mut rule = before.clone();
    if let Some(typed) = field("countries") {
        rule.allowed = match typed.trim() {
            "anywhere" => None,
            "mine" => {
                let (mine, _) = here(&node.home, config);
                let unknown = "The country of this machine is not known. Choose it first.";
                Some(BTreeSet::from([mine.ok_or_else(|| usage(unknown))?]))
            }
            typed => Some(parse_list(typed).map_err(usage)?),
        };
    } else if let Some(typed) = field("notIn") {
        let out = parse_list(typed).map_err(usage)?;
        rule.allowed = Some(all().filter(|country| !out.contains(country)).collect());
    }
    if rule.allowed.as_ref().is_some_and(BTreeSet::is_empty) {
        return Err(usage("Choose at least one country, or anywhere."));
    }
    // Every country there is, is anywhere.
    rule.allowed = rule.allowed.filter(|allowed| allowed.len() < all().count());
    match field("apart") {
        None => {}
        Some("on") => rule.apart = true,
        Some("off") => rule.apart = false,
        Some(_) => return Err(usage("that is on or off")),
    }
    if let Some(word) = field("sure") {
        rule.proof = Proof::parse(word).ok_or_else(|| usage("that is any, likely or confirmed"))?;
    }
    if rule != before {
        countries::set(&node.store, &node.vault, &rule)?;
        // The choice holds from here even if nobody answers: a host whose
        // country is not known is left out until it is.
        let now = itsanas_discover::now_unix();
        let _ = itsanas_node::coordinator::hold_to_countries(node, rule, now);
    }
    Ok(())
}

/// The rule, and what is known of this machine and of the hosts.
pub(crate) fn to_json(node: &Node, config: &Config) -> Value {
    let word = |country: Option<Country>| country.map(|country| country.to_string());
    let words = |list: &BTreeSet<Country>| list.iter().map(ToString::to_string).collect::<Vec<_>>();
    // Shown shut when it cannot be read, as it then is.
    let rule = countries::account(&node.store, &node.vault).unwrap_or_else(|_| Rule {
        allowed: Some(BTreeSet::new()),
        ..Rule::default()
    });
    let fence = Fence::read(node.store.root());
    let let_in: Vec<_> = fence
        .hosts
        .iter()
        .filter(|(host, _)| fence.admits(host))
        .collect();
    let places: BTreeSet<Country> = let_in
        .iter()
        .filter_map(|(_, at)| at.said.or(at.seen))
        .collect();
    let (said, seen) = here(&node.home, config);
    json!({
        "country": config.country.to_string(),
        "said": word(said),
        "seen": word(seen),
        "clock": word(clock_country()),
        "countries": rule.allowed.as_ref().map(words),
        "every": words(&all().collect()),
        "apart": rule.apart,
        "sure": rule.proof.name(),
        "open": rule.is_open(),
        "hostsKnown": fence.hosts.len(),
        "hostsAllowed": let_in.len(),
        "hostsCountries": places.len(),
    })
}

/// The countries of `rule`, in a few words: `FR, PT`, or `anywhere but RU`.
pub(crate) fn described(rule: &Rule) -> String {
    let Some(allowed) = &rule.allowed else {
        return "any country".to_owned();
    };
    let out: BTreeSet<Country> = all().filter(|at| !allowed.contains(at)).collect();
    if allowed.len() <= NAMED {
        written(allowed, ", ")
    } else if out.len() <= NAMED {
        format!("any country but {}", written(&out, ", "))
    } else {
        format!("{} countries", allowed.len())
    }
}

/// `itsanas country`: where this machine is, and where the copies may be.
pub(crate) fn command(home: &Path, args: &CountryArgs) -> crate::error::Result<()> {
    let fields: Vec<(&str, &str)> = [
        ("country", &args.country),
        ("countries", &args.copies_in),
        ("notIn", &args.not_in),
        ("apart", &args.apart),
        ("sure", &args.sure),
    ]
    .into_iter()
    .filter_map(|(name, value)| Some((name, value.as_deref()?)))
    .collect();
    let ask = if fields.is_empty() {
        "copies"
    } else {
        "copies.save"
    };
    let shown = crate::desk::shown(home, &Ask::new(ask, &fields))?;
    print!("{}", render(&shown["places"]));
    Ok(())
}

fn render(shown: &Value) -> String {
    let word = |key: &str| shown[key].as_str().unwrap_or("not known");
    let here = match (&shown["country"], &shown["said"]) {
        (Value::String(chosen), _) if chosen == "off" => "says nothing".to_owned(),
        (_, Value::String(said)) => said.clone(),
        _ => format!(
            "not known (clock: {}, address: {}); say it: itsanas country PT",
            word("clock"),
            word("seen")
        ),
    };
    let allowed = shown["countries"].as_array().map(|list| {
        list.iter()
            .filter_map(|country| country.as_str()?.parse().ok())
            .collect()
    });
    let rule = Rule {
        allowed,
        ..Rule::default()
    };
    let mut out = format!(
        "this machine:         {here}\ncopies kept by others: {}\n",
        described(&rule)
    );
    if shown["apart"] == true {
        out.push_str("                       never two in one country\n");
    }
    if shown["open"] == false {
        let _ = write!(
            out,
            "how sure:              {}\nhosts that qualify:    {} of {}, in {} countries\n",
            word("sure"),
            shown["hostsAllowed"],
            shown["hostsKnown"],
            shown["hostsCountries"]
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::member;

    /// Everything the page and the command change, one after the other, on a
    /// machine whose clock is out of it.
    #[test]
    fn the_countries_of_the_copies_are_chosen_in_every_way_offered() {
        crate::testing::with_ledger(|coordinator, _| {
            let dir = tempfile::tempdir().expect("tempdir");
            let (node, _) = member(&dir.path().join("me"), coordinator, "alice", None, None);
            let mut config = node.config.clone();
            let mut change = |fields: &[(&str, &'static str)]| {
                let field = |key: &str| fields.iter().find(|(name, _)| *name == key).map(|f| f.1);
                save(&node, &mut config, field).map(|()| to_json(&node, &config))
            };
            let refused = change(&[("country", "off"), ("countries", "mine")]);
            assert!(refused.is_err(), "a country nobody knows was chosen");
            let shown = change(&[("country", "pt"), ("countries", "mine")]).expect("mine");
            assert_eq!(shown["countries"], json!(["PT"]), "{shown}");
            assert_eq!(
                (&shown["said"], &shown["open"]),
                (&json!("PT"), &json!(false))
            );
            assert!(render(&shown).contains("PT\n"), "{}", render(&shown));

            let shown = change(&[("notIn", "RU, BY"), ("apart", "on")]).expect("all but two");
            assert_eq!(shown["countries"].as_array().map(Vec::len), Some(247));
            assert!(
                render(&shown).contains("any country but BY, RU"),
                "{}",
                render(&shown)
            );
            assert_eq!(shown["apart"], true);

            for wrong in [
                ("countries", ""),
                ("countries", "ZZ"),
                ("apart", "maybe"),
                ("sure", "very"),
                ("country", "Narnia"),
            ] {
                assert!(change(&[wrong]).is_err(), "{wrong:?}");
            }
            let shown = change(&[("sure", "confirmed")]).expect("sure");
            assert_eq!(
                (&shown["sure"], &shown["apart"]),
                (&json!("confirmed"), &json!(true))
            );
            let open = [
                ("countries", "anywhere"),
                ("apart", "off"),
                ("sure", "likely"),
            ];
            let shown = change(&open).expect("anywhere");
            assert_eq!(
                (&shown["open"], &shown["countries"]),
                (&json!(true), &Value::Null)
            );
        });
    }
}
