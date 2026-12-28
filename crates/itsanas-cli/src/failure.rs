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
            Self::Node(error) => plainly(&error.to_string()),
            Self::Usage(what) => what.clone(),
        }
    }
}

/// What a person reads first when the network failed: the page translates this
/// line, and the technical one follows it.
pub const NETWORK: &str = concat!(
    "The network was cut or nothing answered. Nothing is lost: try again in a moment. ",
    "The detail:"
);

/// What a person reads first when the disk refused a write to the account's
/// index: nothing more goes into it until it is opened again, which a machine
/// does by itself once there is room.
pub const DISK: &str = concat!(
    "This device's disk refused a write, as a full one does, and nothing more is written until ",
    "it has room. Free some room; it goes on by itself in a moment. The detail:"
);

/// `why`, under [`DISK`] when a database was refused a write, or under
/// [`NETWORK`] when it is the network's failure: the words of an operating
/// system or of TLS alarmed over a cut of a minute.
#[must_use]
pub fn plainly(why: &str) -> String {
    const DATABASE: [&str; 2] = ["Previous I/O error occurred", "index database: I/O error"];
    // The system's own sentence is in its own language; its number is not.
    // Network or host down or unreachable, connection aborted, reset, timed
    // out or refused, no such name. Per system: 112 is a host down on Linux
    // and a full disk on Windows.
    #[cfg(windows)]
    const CODES: &[u32] = &[
        10050, 10051, 10053, 10054, 10060, 10061, 10064, 10065, 11001, 11002,
    ];
    #[cfg(any(target_os = "linux", target_os = "android"))]
    const CODES: &[u32] = &[100, 101, 103, 104, 110, 111, 112, 113];
    #[cfg(not(any(windows, target_os = "linux", target_os = "android")))]
    const CODES: &[u32] = &[50, 51, 53, 54, 60, 61, 64, 65];
    const WORDS: [&str; 7] = [
        "handshake failed: i/o",
        "handshake failed: framing",
        "handshake failed: the peer closed",
        "failed to lookup address",
        "the network was cut",
        "the connection closed before",
        "took longer than this client gives it",
    ];
    if DATABASE.iter().any(|words| why.contains(words)) {
        return if why.starts_with(DISK) {
            why.to_owned()
        } else {
            format!("{DISK}\n{why}")
        };
    }
    let coded = CODES
        .iter()
        .any(|code| why.contains(&format!("(os error {code})")));
    if (coded || WORDS.iter().any(|words| why.contains(words))) && !why.starts_with(NETWORK) {
        return format!("{NETWORK}\n{why}");
    }
    why.to_owned()
}

pub type Answer = Result<String, Failure>;

#[cfg(test)]
mod tests {
    use super::*;

    const GIB: u64 = 1 << 30;

    /// Sabotage: give the system's words alone, or call every failure the
    /// network's.
    #[test]
    fn red_team_a_cut_is_said_in_plain_words_before_its_code() {
        let cut = "coordinator: 203.0.113.7:9898: handshake failed: i/o: Une connexion existante a \
                   dû être fermée par l’hôte distant. (os error 10054)";
        // In this system's words and with its number.
        let refused = std::net::TcpStream::connect("127.0.0.1:1").expect_err("nobody there");
        for why in [
            cut,
            &format!("192.0.2.1:9797: i/o: {refused}"),
            "the network was cut during the download; nothing was changed (x: curl: (28))",
        ] {
            let said = plainly(why);
            assert_eq!(said, format!("{NETWORK}\n{why}"));
            assert_eq!(plainly(&said), said, "said twice");
        }
        #[cfg(windows)]
        assert_eq!(
            plainly("Not enough space (os error 112)"),
            "Not enough space (os error 112)"
        );
        for why in [
            "store: index database: I/O error: No space left on device (os error 28)",
            "store: index database: Previous I/O error occurred. Please close and re-open the database.",
        ] {
            let said = plainly(why);
            assert_eq!(said, format!("{DISK}\n{why}"));
            assert_eq!(plainly(&said), said, "said twice");
        }
        // A full disk, a wrong peer and a refusal are not a cut.
        for why in [
            "index database: No space left on device (os error 28)",
            "handshake failed: expected to reach device 14dd but 36f6 answered",
            "refused: this account is suspended",
        ] {
            assert_eq!(plainly(why), why);
        }
    }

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
