//! Copies more than anybody counts on, sent last in a round and to a few
//! machines only ([`itsanas_net::session::spares`]).

use std::path::{Path, PathBuf};

use itsanas_crypto::DeviceId;
use itsanas_net::PeerClient;
use itsanas_net::session::spares::{Pass, send};

use crate::node::Node;

const DAY: u64 = 86_400;

/// Once round, a machine is not gone round again before this.
const AGAIN_AFTER: u64 = 90 * DAY;

/// How many machines this one sends some to: each learns that the account is
/// there, and how much it holds.
const MACHINES: usize = 4;

/// What it sends in a day, to all of them.
const A_DAY: u64 = 1 << 30;

const PREFIX: &str = "spares-";

fn path(home: &Path, to: DeviceId) -> PathBuf {
    home.join(format!("{PREFIX}{}", to.to_hex()))
}

/// Whether some were sent to `to`: what is lost everywhere else may be there.
pub(crate) fn were_sent(home: &Path, to: DeviceId) -> bool {
    path(home, to).exists()
}

/// Those this machine sends some to; one not gone round for long makes room for
/// another.
fn sent_to(home: &Path, now: u64) -> usize {
    let entries = std::fs::read_dir(home).into_iter().flatten().flatten();
    let recent = entries.filter(|entry| {
        let name = entry.file_name();
        name.to_str().is_some_and(|name| name.starts_with(PREFIX))
            && read(&entry.path()).is_some_and(|pass| now < pass.begun_unix + 2 * AGAIN_AFTER)
    });
    recent.count()
}

fn read(path: &Path) -> Option<Pass> {
    postcard::from_bytes(&std::fs::read(path).ok()?).ok()
}

/// Send some to `client`'s machine, `peer`, while `goes_on`; `today` is the day
/// and what was sent on it. Nothing here is worth a word to anybody but a line
/// that says why the network was busy.
pub(crate) fn go_on(
    node: &Node,
    peer: &str,
    client: &mut PeerClient,
    today: &std::sync::Mutex<(u64, u64)>,
    goes_on: &dyn Fn() -> bool,
) {
    let mut today = today
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let now = itsanas_store::now_unix();
    if today.0 != now / DAY {
        *today = (now / DAY, 0);
    }
    let to = client.peer_device();
    let path = path(&node.home, to);
    let known = read(&path).filter(|pass| now < pass.begun_unix.saturating_add(AGAIN_AFTER));
    if today.1 >= A_DAY || known.is_some_and(|pass| pass.over) {
        return;
    }
    let mut from = [0; 32];
    if known.is_none()
        && (sent_to(&node.home, now) >= MACHINES || getrandom::fill(&mut from).is_err())
    {
        return;
    }
    let mut pass = known.unwrap_or_else(|| Pass::new(from, now));
    let was = pass;
    let placement = crate::placing::slot()
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    let (paid, _) = itsanas_node::market::paid_hosts(node, now);
    let what = (placement.as_deref(), &paid);
    let mut sent = 0;
    let ended = send(&node.store, client, what, (&mut pass, &mut sent), goes_on);
    today.1 += sent;
    if sent > 0 && ended.is_ok() {
        println!(
            "{peer}: {} sent where there was room to spare",
            itsanas_node::config::format_size(sent)
        );
    }
    if pass != was
        && let Ok(bytes) = postcard::to_stdvec(&pass)
    {
        // Not kept, the same is asked about again.
        let _ = std::fs::write(path, bytes);
    }
}
