//! Room this account rents, on a session of a round: kept full by a computer,
//! and given up to real chunks by any machine
//! ([`itsanas_node::filling::keep_full`]).

use itsanas_net::{PeerClient, PushReport};
use itsanas_node::filling::{After, keep_full};

use crate::node::Node;

/// Go on with the room rented on `client`'s machine, `peer`, after `pushed`,
/// and send what fills it while `fills`. What is left to do there.
pub(crate) fn go_on(
    node: &Node,
    peer: &str,
    client: &mut PeerClient,
    pushed: &PushReport,
    fills: &dyn Fn() -> bool,
) -> After {
    let done = keep_full(node, client, pushed, fills, itsanas_store::now_unix());
    done.unwrap_or_else(|error| {
        // A session that broke is said where it ends.
        if !client.is_broken() {
            println!("{peer}: the rented room could not be filled ({error})");
        }
        After::Nothing
    })
}
