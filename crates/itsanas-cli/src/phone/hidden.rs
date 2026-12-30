//! Private folders, as the screens of a phone reach them: the rest is the page's.

use itsanas_node::Node;

use crate::private::kept;
use crate::shell::{Answer, Failure};

/// The hidden private folders whose password is `typed`, open:
/// `{"found":[{"id","title"}]}`. Asked apart from the search of the files, once
/// the typing stops: it tries a password, which takes a moment.
///
/// # Errors
///
/// When the account cannot be read.
pub fn private_look(node: &Node, typed: &str) -> Answer {
    let found = kept::look(&node.home, &|ask| ask.look(node), typed)?;
    Ok(kept::found_json(&found))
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
