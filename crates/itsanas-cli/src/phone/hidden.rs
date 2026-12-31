//! Private folders, as the screens of a phone reach them: the rest is the page's.

use std::sync::Arc;

use itsanas_node::Node;
use itsanas_store::now_unix;

use crate::private::{kept, searching};
use crate::shell::{Answer, Failure};

/// What was typed in a search set to open hidden private folders:
/// `{"private","found":[{"id","title"}],"wait"}`. `private` is false, and nothing
/// was tried, when the search is for files again; `wait` is how many seconds to
/// leave before the next try. It takes a moment.
///
/// # Errors
///
/// When the account cannot be read.
pub fn private_look(node: &Node, typed: &str) -> Answer {
    searching::typed(&node.home, &|ask| ask.look(node), typed, now_unix())
}

/// What the search is for, `{"private","keep"}`, once back to files when `files`.
///
/// # Errors
///
/// When that cannot be written.
pub fn private_search(home: &std::path::Path, files: bool) -> Answer {
    if files {
        searching::choose(home, false, false, now_unix())?;
    }
    Ok(searching::to_json(home, now_unix()))
}

/// Close the account in `slot`: with it go its open private folders, and a
/// search set to open them unless that was asked to stay.
pub fn let_go(slot: &mut Option<Arc<Node>>) {
    if let Some(node) = slot.take() {
        kept::close(&node.home, None);
        searching::ended(&node.home);
    }
}

/// Remember `paths`, a JSON list, for the page of the private folders to move in
/// once a folder is open; one that ends in `/` is a folder with all below it.
///
/// # Errors
///
/// When `paths` is no such list.
pub fn private_choose(paths: &str) -> Answer {
    let paths = serde_json::from_str(paths);
    kept::choose(paths.map_err(|error| Failure::Usage(error.to_string()))?);
    Ok("{}".to_owned())
}
