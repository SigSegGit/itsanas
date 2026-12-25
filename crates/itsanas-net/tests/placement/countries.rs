//! An account that says which countries its copies may be in.

use itsanas_placement::country::parse_list;
use itsanas_store::countries::Fence;

use super::inbound::dial_in;
use super::*;

/// Hold `me` to Portugal, with what `host` said of itself.
fn only_portugal(me: &Node, host: &Node, says: Option<&str>) {
    let country = says.map(|code| code.parse().expect("a country"));
    Fence {
        allowed: Some(parse_list("PT").expect("a list")),
        said: BTreeMap::from([(host.id(), (country, now_unix()))]),
    }
    .write(me.store.root())
    .expect("write");
}

/// Sabotages: drop the fence from what a session pushes, from what a host that
/// dials in is offered.
#[test]
fn red_team_a_host_outside_the_countries_allowed_is_sent_nothing_and_offered_nothing() {
    let me = node(0xA1, 1);
    let kept = write(&me, "photos/kept.bin", 5, 48 << 10);
    me.store.enqueue_short(&kept, now_unix() - HOUR).unwrap();
    let host = node(0xB1, 11);
    let push = || {
        let service = PeerService::new(&host.store, &host.vault, Pledge::gigabytes(1))
            .with_owners(&itsanas_net::Unscoped);
        serving(&host, &service, |address| {
            let mut client =
                PeerClient::connect(address, &me.device, me.store.owner(), None).expect("dial");
            session::push_placed(&me.store, &mut client, Scope::Everything, None).expect("push");
        });
        host.vault.held_bytes_for(me.store.owner()).expect("held")
    };
    let offered = || {
        let service = PeerService::new(&me.store, &me.vault, Pledge::gigabytes(1))
            .with_owners(&itsanas_net::Unscoped);
        dial_in(&host, &me, &service, |client| client.want_hosted(64))
            .expect("want")
            .1
    };

    for says in [None, Some("FR")] {
        only_portugal(&me, &host, says);
        assert_eq!(push(), 0, "sent to a host that says {says:?}");
        assert_eq!(offered(), [], "offered to a host that says {says:?}");
    }
    only_portugal(&me, &host, Some("PT"));
    assert_eq!(offered().len(), kept.len());
    assert!(push() > 0, "a host in Portugal was sent nothing");
}

/// Sabotage: leave the fence out of who may be given a copy.
#[test]
fn red_team_no_copy_is_counted_on_from_a_host_outside_the_countries_allowed() {
    let now = now_unix();
    let me = node(0xA1, 1);
    write(&me, "photos/kept.bin", 5, 48 << 10);
    let host = node(0xB1, 11);
    proven(&me.store, &host.id(), now);
    let accounts = BTreeMap::from([(host.id(), user(0xB1))]);
    let sent = |says| {
        only_portugal(&me, &host, says);
        let placement = placement(&me, &accounts, now);
        let may = says == Some("PT");
        assert_eq!(placement.is_eligible(&host.id()), may, "{says:?}");
        push_plain(&me, &host, &placement);
        host.vault.held_bytes_for(me.store.owner()).expect("held")
    };
    assert_eq!(sent(Some("ES")), 0);
    assert!(sent(Some("PT")) > 0);
}
