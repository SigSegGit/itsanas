//! An account that says which countries its copies may be in.

use itsanas_placement::country::parse_list;
use itsanas_store::countries::{Fence, Rule, Whereabouts};

use super::inbound::dial_in;
use super::*;

/// Hold `me` to Portugal, with what `host` said of itself.
fn only_portugal(me: &Node, host: &Node, says: Option<&str>) {
    fence(me, Some("PT"), &[(host, says)]);
}

/// Hold `me` to the countries of `only`, or to one copy in each, with what
/// `hosts` said of themselves.
fn fence(me: &Node, only: Option<&str>, hosts: &[(&Node, Option<&str>)]) {
    let said = |(host, says): &(&Node, Option<&str>)| {
        let at = Whereabouts {
            said: says.map(|code| code.parse().expect("a country")),
            seen: None,
            asked: now_unix(),
        };
        (host.id(), at)
    };
    Fence {
        rule: Rule {
            allowed: only.map(|list| parse_list(list).expect("a list")),
            apart: only.is_none(),
            ..Rule::default()
        },
        hosts: hosts.iter().map(said).collect(),
    }
    .write(me.store.root())
    .expect("write");
}

/// Two hosts in Portugal, one in France and one that does not say: a copy goes
/// to one of the first two and to the third, and to no other. Without a
/// placement, as from a phone, and with one. Sabotages: do not look at the
/// countries that hold a copy already; push all to a host when no placement
/// was given.
#[test]
fn red_team_two_copies_never_go_to_one_country_when_they_are_kept_apart() {
    for placed in [false, true] {
        let now = now_unix();
        let me = node(0xA1, 1);
        let kept = write(&me, "photos/kept.bin", 5, 48 << 10);
        let hosts = [0xB1, 0xC1, 0xD1, 0xE1].map(|seed| node(seed, seed));
        let [porto, lisbon, paris, nowhere] = &hosts;
        fence(
            &me,
            None,
            &[
                (porto, Some("PT")),
                (lisbon, Some("PT")),
                (paris, Some("FR")),
                (nowhere, None),
            ],
        );
        let accounts: BTreeMap<_, _> = hosts
            .iter()
            .zip([0xB1, 0xC1, 0xD1, 0xE1])
            .map(|(host, seed)| (host.id(), user(seed)))
            .collect();
        for host in &hosts {
            proven(&me.store, &host.id(), now);
        }
        let held = |host: &Node| host.vault.held_bytes_for(me.store.owner()).expect("held");
        for host in &hosts {
            let service = PeerService::new(&host.store, &host.vault, Pledge::gigabytes(1))
                .with_owners(&itsanas_net::Unscoped);
            let placement = placed.then(|| placement(&me, &accounts, now));
            // Short for days: any host would do, but not a second of a country.
            me.store.settle_short(&kept).unwrap();
            me.store.enqueue_short(&kept, now - 72 * HOUR).unwrap();
            serving(host, &service, |address| {
                let mut client =
                    PeerClient::connect(address, &me.device, me.store.owner(), None).expect("dial");
                let everything = Scope::Everything;
                session::push_placed(&me.store, &mut client, everything, placement.as_ref())
                    .expect("push");
            });
        }
        let portugal = [held(porto), held(lisbon)];
        assert_eq!(
            portugal.iter().filter(|bytes| **bytes > 0).count(),
            1,
            "placed: {placed}, in Portugal: {portugal:?}"
        );
        assert!(held(paris) > 0, "placed: {placed}, France took nothing");
        assert_eq!(held(nowhere), 0, "placed: {placed}, somewhere unknown");
    }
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
