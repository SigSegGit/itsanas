//! Room this account rents, on a session of a round: kept full by a computer,
//! and given up to real chunks by any machine
//! ([`itsanas_node::filling::keep_full`]).

use itsanas_net::session::Scope;
use itsanas_net::{PeerClient, PushReport};
use itsanas_node::filling::{self, After, keep_full};

use crate::node::Node;

/// Learn what `client`'s machine, `peer`, holds in room rented there, before
/// anything is sent to it: what of `wire` it is sent now.
pub(crate) fn begin(node: &Node, peer: &str, client: &mut PeerClient, wire: Scope) -> Scope {
    let (host, now) = (client.peer_device(), itsanas_store::now_unix());
    if itsanas_node::market::paid_hosts(node, now)
        .0
        .contains(&host)
    {
        itsanas_node::meeting::met(&node.home, host, now);
    }
    if !wire.moves_content() {
        return wire;
    }
    match filling::begin(node, client, now) {
        Ok(true) => wire,
        Ok(false) => {
            println!("{peer}: it has not heard yet of the room rented there");
            Scope::Metadata
        }
        Err(error) => {
            if !client.is_broken() {
                println!("{peer}: it did not say what it holds ({error})");
            }
            wire
        }
    }
}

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
