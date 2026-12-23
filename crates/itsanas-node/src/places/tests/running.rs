//! Which version each machine of the account runs (`places/versions.rs`).

use super::*;
use crate::places::versions::{Runs, VERSIONS_FILE};

const NOW_RUNNING: &str = env!("CARGO_PKG_VERSION");

fn said_by(holder: &Node, of: &Node) -> Option<String> {
    holder
        .machine_versions()
        .expect("versions")
        .remove(&of.store.device_id())
        .map(|(version, _)| version)
}

/// Each machine says its version once and the others show it, the last one it
/// said after an update. Sabotage: leave the versions out of the rows given.
#[test]
fn a_machine_that_was_updated_is_seen_so_on_the_others() {
    let m = machines();
    assert_eq!(said_by(&m.laptop, &m.phone), None, "a version never said");
    m.phone.versions_now("0.0.9").expect("the version before");
    m.laptop
        .take_versions(&[
            m.phone.versions_now("0.0.9").expect("kept")[&m.phone.store.device_id()]
                .1
                .clone(),
        ])
        .expect("take");
    assert_eq!(said_by(&m.laptop, &m.phone).as_deref(), Some("0.0.9"));

    assert!(exchange(&m.phone, &m.laptop));
    assert_eq!(said_by(&m.laptop, &m.phone).as_deref(), Some(NOW_RUNNING));

    let kept = std::fs::read(m.phone.home.join(VERSIONS_FILE)).expect("kept");
    assert!(exchange(&m.phone, &m.laptop));
    m.phone.machine_versions().expect("versions");
    assert_eq!(
        std::fs::read(m.phone.home.join(VERSIONS_FILE)).expect("kept"),
        kept,
        "the same version is written again at each round"
    );
}

/// THE ATTACK: a stranger, or another machine of the account under the
/// phone's id, says what the phone runs, and the phone says something that is
/// no version. Sabotage: show what came as it came.
#[test]
fn red_team_only_a_machine_says_what_it_runs_and_only_as_a_version() {
    let m = machines();
    let phone = m.phone.store.device_id();
    let runs = |version: &str| Runs {
        device: phone,
        seq: 9,
        version: version.to_owned(),
        since_unix: 1,
    };
    let rows = [
        m.stranger.seal_said(&runs("9.9.9")).expect("seal"),
        m.laptop.seal_said(&runs("9.9.8")).expect("seal"),
        m.phone.seal_said(&runs("<b>1.2.3")).expect("seal"),
        m.phone.seal_said(&runs("1.2")).expect("seal"),
        m.phone
            .seal_said(&runs(&format!("1.2.{}", "3".repeat(40))))
            .expect("seal"),
    ];
    m.laptop.take_versions(&rows).expect("take");
    assert_eq!(said_by(&m.laptop, &m.phone), None);
}

/// A home put back from a copy says what runs now, over what the others kept.
/// Sabotage: keep the row that came.
#[test]
fn red_team_a_machine_put_back_from_a_copy_says_the_version_it_runs_now() {
    let m = machines();
    let phone = m.phone.store.device_id();
    let before = m
        .phone
        .seal_said(&Runs {
            device: phone,
            seq: 40,
            version: "0.0.9".to_owned(),
            since_unix: 1,
        })
        .expect("seal");
    m.laptop.take_versions(&[before]).expect("take");
    assert!(exchange(&m.laptop, &m.phone));
    assert!(exchange(&m.phone, &m.laptop));
    assert_eq!(said_by(&m.laptop, &m.phone).as_deref(), Some(NOW_RUNNING));
}
