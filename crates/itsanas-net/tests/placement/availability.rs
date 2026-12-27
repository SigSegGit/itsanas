//! Availability as hosts are seen: one network counts once, and a census
//! counts the chunks no host can make reachable.

use super::*;

#[test]
fn red_team_two_hosts_seen_from_one_network_lately_count_as_one_for_availability() {
    // §8 7c, through the store and `Placement::build`. Two accounts, each
    // missed at different sessions: independent, a chunk on both is 99 %
    // reachable. Seen lately from one /24 they are one router, and the chunk
    // is short. A network row older than `LIVE_FOR` groups nothing: the
    // address may be somebody else's by now.
    let now = now_unix();
    let me = node(0xA1, 1);
    let chunks = write(&me, "notes/one.bin", 7, 64 << 10);
    let chunk = chunks[0];
    let (a, b) = (fake(0x21), fake(0x22));
    let mut accounts = BTreeMap::new();
    for (device, missed, account) in [(a, 3, 0x31), (b, 11, 0x32)] {
        history(&me.store, &device, now, |index| index % 16 != missed);
        me.store.note_audit(&device, true).expect("audit");
        accounts.insert(device, user(account));
    }
    me.store.record_holders_at(&chunks, &a, now).unwrap();
    me.store.record_holders_at(&chunks, &b, now).unwrap();

    let apart = placement(&me, &accounts, now)
        .evaluate(&me.store, &chunk)
        .unwrap();
    assert!(
        apart.verdict.satisfied(),
        "independent: {:?}",
        apart.verdict
    );

    let one = |last: u8| -> std::net::IpAddr { format!("203.0.113.{last}").parse().unwrap() };
    let network = |ip| itsanas_placement::Network::of(ip).unwrap();
    let stale = now - itsanas_store::holders::LIVE_FOR - 1;
    me.store
        .note_network_at(&a, network(one(7)), stale)
        .unwrap();
    me.store
        .note_network_at(&b, network(one(99)), stale)
        .unwrap();
    let old = placement(&me, &accounts, now)
        .evaluate(&me.store, &chunk)
        .unwrap();
    assert!(
        old.verdict.satisfied(),
        "a network seen before LIVE_FOR grouped two hosts: {:?}",
        old.verdict
    );

    me.store.note_network_at(&a, network(one(7)), now).unwrap();
    me.store.note_network_at(&b, network(one(99)), now).unwrap();
    let together = placement(&me, &accounts, now)
        .evaluate(&me.store, &chunk)
        .unwrap();
    assert!(
        !together.verdict.durable,
        "two accounts behind one router counted as two households"
    );
    assert!(
        !together.verdict.available,
        "two hosts behind one router counted as independent: {:?}",
        together.verdict
    );
}

#[test]
fn red_team_a_census_counts_the_chunks_no_host_can_make_reachable() {
    // §8 7d. Two accounts up about half the time, at the same hours: every
    // host already holds the chunk, so nothing left can lower the miss, and
    // the census must say so instead of calling it merely "short". Adding a
    // host that is always on takes the count back to zero.
    let now = now_unix();
    let me = node(0xA1, 1);
    let chunks = write(&me, "notes/two.bin", 9, 64 << 10);
    let mut accounts = BTreeMap::new();
    for (device, account) in [(fake(0x41), 0x51), (fake(0x42), 0x52)] {
        history(&me.store, &device, now, |index| index % 2 == 0);
        me.store.note_audit(&device, true).expect("audit");
        accounts.insert(device, user(account));
        me.store.record_holders_at(&chunks, &device, now).unwrap();
    }
    let stuck = placement(&me, &accounts, now)
        .census(&me.store, 1000)
        .unwrap();
    assert_eq!(stuck.examined, chunks.len());
    assert_eq!(
        stuck.unreachable,
        chunks.len(),
        "a network that cannot reach 99 % reported nothing: {stuck:?}"
    );

    let anchor = fake(0x43);
    proven(&me.store, &anchor, now);
    accounts.insert(anchor, user(0x53));
    let helped = placement(&me, &accounts, now)
        .census(&me.store, 1000)
        .unwrap();
    assert_eq!(
        helped.unreachable, 0,
        "an always-on host is something to try: {helped:?}"
    );
}

#[test]
fn red_team_a_level_for_the_hosts_sends_the_next_copy_to_one_that_meets_it() {
    // Seven hosts of seven accounts: one there at every session this node
    // tried, six answering one session in two. Placed in placement's own
    // order, the first copy goes wherever rendezvous ranks first; asked for
    // 99 %, it goes to the one host measured at 99 %. Sabotage: drop
    // `self.tier.order` in `evaluate_stamps`.
    let now = now_unix();
    let me = node(0xA1, 1);
    let chunk = write(&me, "notes/tier.bin", 13, 64 << 10)[0];
    let always = fake(0x61);
    let mut accounts = BTreeMap::new();
    for byte in 0x61..=0x67u8 {
        let device = fake(byte);
        if device == always {
            history(&me.store, &device, now, |_| true);
        } else {
            history(&me.store, &device, now, |index| index % 2 == 0);
        }
        me.store.note_audit(&device, true).expect("audit");
        accounts.insert(device, user(byte + 0x10));
    }

    let plain = placement(&me, &accounts, now)
        .evaluate(&me.store, &chunk)
        .unwrap();
    let first_plain = plain.want.hosts.first().copied();
    assert!(
        first_plain.is_some(),
        "placement wanted no host at all: {plain:?}"
    );
    let picky = placement(&me, &accounts, now)
        .with_tier(itsanas_placement::HostTier::AtLeast(990))
        .evaluate(&me.store, &chunk)
        .unwrap();
    assert_eq!(
        picky.want.hosts.first(),
        Some(&always),
        "asked for 99 %, the first copy went elsewhere: {:?}",
        picky.want.hosts
    );
    // The level is an order, not a fence: the others are still wanted when
    // one host is not enough.
    assert!(picky.want.hosts.len() > 1, "{:?}", picky.want.hosts);
    // Without this the test would pass with the level ignored.
    assert_ne!(
        first_plain,
        Some(always),
        "pick other seeds: rendezvous already ranks the 99 % host first"
    );
}

/// An account in application mode (§8 00 (ii)): its privileged hosts, the
/// ones that answer in application mode too, take its copies first among
/// hosts measured alike. Sabotage: drop the preference in `evaluate_stamps`.
#[test]
fn red_team_an_application_account_places_on_its_privileged_hosts_first() {
    let now = now_unix();
    let me = node(0xA2, 1);
    let chunk = write(&me, "premium/base.bin", 17, 64 << 10)[0];
    let mut accounts = BTreeMap::new();
    for byte in 0x71..=0x77u8 {
        let device = fake(byte);
        history(&me.store, &device, now, |index| index % 2 == 0);
        me.store.note_audit(&device, true).expect("audit");
        accounts.insert(device, user(byte + 0x10));
    }
    let plain = placement(&me, &accounts, now)
        .evaluate(&me.store, &chunk)
        .unwrap();
    let last = *accounts
        .keys()
        .rfind(|device| !plain.want.hosts.contains(device))
        .or(plain.want.hosts.last())
        .expect("a host");
    assert_ne!(plain.want.hosts.first(), Some(&last), "pick other seeds");
    let preferred = placement(&me, &accounts, now)
        .with_preferred(BTreeSet::from([last]))
        .evaluate(&me.store, &chunk)
        .unwrap();
    assert_eq!(
        preferred.want.hosts.first(),
        Some(&last),
        "the privileged host was not asked first: {:?}",
        preferred.want.hosts
    );
    assert_eq!(
        preferred.want.hosts.len(),
        plain.want.hosts.len(),
        "a preference changed how many copies are wanted"
    );
}

/// Two free hosts hold a chunk, and room is rented on two more: both have it
/// as well, and neither is told to let go of it. Sabotages: leave it at those
/// that have it; count a free copy as a paid one; let go of a paid one.
#[test]
fn red_team_room_that_is_paid_for_holds_two_copies_whatever_others_hold() {
    let now = now_unix();
    let me = node(0xA3, 1);
    let chunk = write(&me, "notes/paid.bin", 17, 64 << 10)[0];
    let (free, paid) = ([0x81, 0x82].map(fake), [0x83, 0x84, 0x85].map(fake));
    let mut accounts = BTreeMap::new();
    for (at, device) in (0u8..).zip(free.iter().chain(&paid)) {
        proven(&me.store, device, now);
        accounts.insert(*device, user(0x90 + at));
    }
    let hold = |device: &itsanas_crypto::DeviceId| {
        me.store.record_holders_at(&[chunk], device, now).unwrap();
    };
    free.iter().for_each(hold);
    let rented = |hosts: &[itsanas_crypto::DeviceId]| {
        placement(&me, &accounts, now).with_paid(hosts.iter().copied().collect(), 2)
    };
    let look = |placement: &itsanas_net::placement::Placement| {
        placement.evaluate(&me.store, &chunk).unwrap()
    };
    assert!(look(&rented(&[])).settled());
    let both = look(&rented(&paid[..2]));
    assert!(!both.settled(), "{both:?}");
    let wanted: BTreeSet<_> = both.want.hosts.into_iter().collect();
    assert_eq!(wanted, paid[..2].iter().copied().collect());
    hold(&paid[0]);
    let one = look(&rented(&paid[..2]));
    assert_eq!(
        one.want.hosts,
        [paid[1]],
        "a free copy passes for a paid one"
    );
    hold(&paid[1]);
    // Rented in more places: two of them are enough for each chunk.
    let all = rented(&paid);
    assert!(look(&all).settled());
    let leaves = all.release_choice(&me.store, &chunk).unwrap();
    assert!(
        leaves.is_none_or(|host| !paid.contains(&host)),
        "{leaves:?}"
    );
    // Paid for in three, it is in three.
    let three = placement(&me, &accounts, now).with_paid(paid.into_iter().collect(), 3);
    assert_eq!(look(&three).want.hosts, [paid[2]]);
}

#[test]
fn copies_asked_for_in_two_bands_get_one_in_the_second_and_then_are_left_alone() {
    // Two proven hosts of one band hold the chunk: it is safe, and nothing
    // more is asked for a member who chose nothing. Asked for two bands, the
    // host of another band is wanted too and the chunk waits for it; once
    // there, the chunk is settled, and that copy is not one to let go. With
    // no host of another band, nothing waits: a preference, never a fence.
    // Sabotage: settle on the verdict alone.
    use itsanas_placement::{CopiesWhere, Reported};
    let now = now_unix();
    let me = node(0xA1, 1);
    let chunk = write(&me, "notes/zone.bin", 17, 64 << 10)[0];
    let (here, also_here, far) = (fake(0x71), fake(0x72), fake(0x73));
    let mut accounts = BTreeMap::new();
    for (device, account) in [(here, 0x81), (also_here, 0x82), (far, 0x83)] {
        proven(&me.store, &device, now);
        accounts.insert(device, user(account));
    }
    for device in [here, also_here] {
        me.store
            .record_holders_at(&[chunk], &device, now)
            .expect("record");
    }
    let asked = |bands: &[(itsanas_crypto::DeviceId, u8)], place| {
        placement(&me, &accounts, now)
            .with_place(place, Some(2))
            .with_reported(Reported {
                bands: bands.iter().copied().collect(),
                ..Reported::default()
            })
    };
    let said = [(here, 2), (also_here, 2), (far, 5)];

    let plain = asked(&said, CopiesWhere::Anywhere)
        .evaluate(&me.store, &chunk)
        .unwrap();
    assert!(plain.settled() && plain.want.hosts.is_empty(), "{plain:?}");

    let two = asked(&said, CopiesWhere::Bands(2));
    let waiting = two.evaluate(&me.store, &chunk).unwrap();
    assert!(waiting.verdict.satisfied(), "safe all the same");
    assert_eq!(waiting.want.hosts, vec![far]);
    assert!(!waiting.settled(), "the far copy would never be sent");
    assert_eq!(two.census(&me.store, 1000).unwrap().unreachable, 0);

    let nowhere_else = asked(&said[..2], CopiesWhere::Bands(2))
        .evaluate(&me.store, &chunk)
        .unwrap();
    assert!(nowhere_else.settled(), "{nowhere_else:?}");

    me.store.record_holders_at(&[chunk], &far, now).unwrap();
    assert!(two.evaluate(&me.store, &chunk).unwrap().settled());
}
