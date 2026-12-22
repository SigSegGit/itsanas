//! What a call into the library can fail at, in the words a person sees.
//!
//! Every shell asks the same questions of the same code (the page, the phone's
//! few remaining native calls), so the failure and its sentences are written
//! once, here.

use itsanas_node::NodeError;

/// Anything an entry point can fail at, in the words the caller will see.
#[derive(Debug)]
pub enum Failure {
    /// The node is not open. Distinct from every other failure because it is
    /// the one a shell can fix by itself.
    Closed,
    /// Something the core refused, phrased for a person.
    Node(NodeError),
    /// The shell asked for something impossible.
    Usage(String),
}

impl From<NodeError> for Failure {
    fn from(error: NodeError) -> Self {
        Self::Node(error)
    }
}

impl From<itsanas_store::StoreError> for Failure {
    fn from(error: itsanas_store::StoreError) -> Self {
        Self::Node(NodeError::Store(error))
    }
}

impl From<itsanas_net::NetError> for Failure {
    fn from(error: itsanas_net::NetError) -> Self {
        Self::Node(NodeError::Net(error))
    }
}

/// The Settings section where this phone says how much it offers. A refusal names the place to act, since the
/// commands the core's own sentences name do not exist here.
pub const PLEDGE_SECTION: &str = "Space you offer other people";

impl Failure {
    #[must_use]
    pub fn message(&self) -> String {
        use itsanas_node::config::format_size;
        use itsanas_store::StoreError;
        match self {
            Self::Closed => "no account is open on this device".to_owned(),
            Self::Node(NodeError::Store(StoreError::DiskFull {
                path,
                incoming,
                room,
            })) => format!(
                "{path} needs at least {} on this phone, and only {} are free once the space it \
                 offers other people is set aside. Nothing was stored. Free some room, or lower \
                 \"{PLEDGE_SECTION}\" in Settings.",
                format_size(*incoming),
                format_size(*room),
            ),
            Self::Node(NodeError::Store(StoreError::OverBudget {
                path,
                total,
                allowed,
                ..
            })) => format!(
                "{path} would bring this account to at least {}, over the {} it may hold. \
                 Nothing was stored. Raising \"{PLEDGE_SECTION}\" in Settings, here or on \
                 another of your machines, earns it more.",
                format_size(*total),
                format_size(*allowed),
            ),
            Self::Node(error) => error.to_string(),
            Self::Usage(what) => what.clone(),
        }
    }
}

pub type Answer = Result<String, Failure>;

#[cfg(test)]
mod tests {
    use super::*;

    const GIB: u64 = 1 << 30;

    /// A refusal from the store on a phone names the Settings section, in sizes a
    /// person reads, never a command it has not got. Sabotage: fall through to the
    /// store's own `Display`.
    #[test]
    fn red_team_a_full_disk_and_a_full_account_are_said_in_the_phone_s_words() {
        use itsanas_store::StoreError;
        let full = Failure::from(StoreError::DiskFull {
            path: "one.jpg".to_owned(),
            incoming: 3 * GIB,
            room: GIB,
        })
        .message();
        let over = Failure::from(StoreError::OverBudget {
            path: "one.jpg".to_owned(),
            account: 9 * GIB,
            total: 12 * GIB,
            allowed: 10 * GIB,
        })
        .message();
        for said in [&full, &over] {
            assert!(
                said.contains("Space you offer") && said.contains("Settings"),
                "the phone was not told where to act: {said}"
            );
            assert!(
                !said.contains("itsanas ") && !said.contains(" bytes"),
                "the phone was told a command it lacks, or a count of bytes: {said}"
            );
            assert!(said.contains("one.jpg"), "which file: {said}");
        }
        assert!(
            full.contains("3.0 GiB") && full.contains("1.0 GiB"),
            "{full}"
        );
        assert!(
            over.contains("12.0 GiB") && over.contains("10.0 GiB"),
            "{over}"
        );
    }
}
