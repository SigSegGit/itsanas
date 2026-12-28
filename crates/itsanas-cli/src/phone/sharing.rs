//! What a phone does with the folders, albums and files shared between
//! accounts ([`crate::sharing`]).

use itsanas_node::Node;
use serde_json::{Value, json};

use crate::sharing::{self, albums, offered};
use crate::shell::{Answer, Failure};

/// What the person does, as JSON: `do` is `list`, `album` (`album`, `name`,
/// `can_add`), `files` (`paths`, `name`), `from` (`name`), `accept`, `refuse`
/// or `stop` (`id`). Answers every share and offer, and what was `said`.
///
/// `fresh` answers the offers this phone never said, alone, and once.
pub fn shared(node: &Node, asked: &str) -> Answer {
    let asked: Value = serde_json::from_str(asked)
        .map_err(|error| Failure::Usage(format!("not a share: {error}")))?;
    let word = |field: &str| asked[field].as_str().unwrap_or_default();
    let said = match word("do") {
        "fresh" => return Ok(json!({ "offers": offered::fresh(node)? }).to_string()),
        "list" => String::new(),
        "album" => {
            let can_add = asked["can_add"] == true;
            albums::share(node, word("album"), word("name"), can_add)?
        }
        "files" => {
            let paths = asked["paths"].as_array().into_iter().flatten();
            let paths: Vec<String> = paths.filter_map(Value::as_str).map(Into::into).collect();
            albums::send(node, &paths, word("name"), "")?
        }
        "from" => sharing::look_at(node, word("name"), super::unix_now())?,
        "accept" => sharing::answer(node, word("id"), true)?,
        "refuse" => sharing::answer(node, word("id"), false)?,
        "stop" => sharing::stop(node, word("id"))?,
        other => return Err(Failure::Usage(format!("no {other} for a share"))),
    };
    let mut shown = sharing::to_json(node)?;
    shown["said"] = said.into();
    Ok(shown.to_string())
}
