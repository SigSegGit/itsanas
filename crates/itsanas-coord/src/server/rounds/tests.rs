//! Unasked probes: when they go, whom they choose, and what bounds them.

use super::*;

fn candidate(index: u16, address: &str, declared: u16) -> Candidate {
    let mut bytes = [0u8; 32];
    bytes[..2].copy_from_slice(&index.to_le_bytes());
    Candidate {
        device: DeviceId::from_bytes(bytes),
        address: address.to_owned(),
        declared,
    }
}

/// THE ATTACK: a host that knows when it will be probed is up for the
/// probes and nowhere else. A fixed period is known from two probes; a
/// schedule drawn from a seed it could learn is known from the seed. So the
/// gaps come from the operating system and are memoryless: a thousand of
/// them are all different, spread as an exponential is (their spread about
/// equal to their mean), and two clocks started alike draw different ones.
/// Sabotage: a fixed gap.
#[test]
fn red_team_the_unasked_probes_keep_no_period_a_host_could_learn() {
    let mean = Duration::from_secs(5);
    let clock = ProbeClock::new(mean);
    let gaps: Vec<f64> = (0..1000)
        .map(|_| clock.next_gap().expect("randomness").as_secs_f64())
        .collect();
    let mut distinct = gaps.clone();
    distinct.sort_by(f64::total_cmp);
    distinct.dedup();
    assert!(distinct.len() > 985, "the gaps repeat: {}", distinct.len());
    let average = gaps.iter().sum::<f64>() / 1000.0;
    let spread = (gaps.iter().map(|gap| (gap - average).powi(2)).sum::<f64>() / 1000.0).sqrt();
    assert!(
        (4.0..6.0).contains(&average),
        "the gaps average {average} s, not about 5"
    );
    assert!(
        spread > 0.7 * average,
        "the gaps hardly vary ({spread} s about {average} s): a host can learn when the next comes"
    );
    let other = ProbeClock::new(mean);
    let first: Vec<_> = (0..8).map(|_| clock.next_gap()).collect();
    let second: Vec<_> = (0..8).map(|_| other.next_gap()).collect();
    assert_ne!(first, second, "two clocks drew the same schedule");
    assert!(
        gaps.iter().all(|gap| (0.005..=50.0).contains(gap)),
        "a gap left its bounds"
    );
}

#[test]
fn a_host_declaring_more_is_probed_more_and_one_declaring_nothing_still_is() {
    let candidates = [
        candidate(1, "203.0.113.1:9797", 999),
        candidate(2, "203.0.113.2:9797", 0),
    ];
    let mut budget = UnaskedBudget::with(u32::MAX, 16);
    let now = Instant::now();
    let total = weight(999) + weight(0);
    let mut chosen = [0u32; 2];
    for roll in 0..total * 10 {
        let picked = pick(&candidates, &mut budget, roll, now).expect("a candidate");
        chosen[usize::from(picked.device != candidates[0].device)] += 1;
    }
    assert_eq!(chosen, [weight(999) * 10, weight(0) * 10]);
    assert!(weight(999) > weight(990) && weight(990) > weight(950));
    assert!(weight(950) > weight(900) && weight(900) > weight(0));
}

/// THE ATTACK: a probe is a dial to an address a member chose. A thousand
/// enrolled devices announcing one machine -- somebody else's -- each by a
/// port of its own, would have had this coordinator dial it a thousand times
/// as often as one device would, and walk its ports. Counted per address
/// once resolved, it is dialled at most [`UNASKED_PER_DAY`] times a day, and
/// a day later again; another machine is not held up by it; the memory of
/// the budget is bounded and full refuses. Sabotage: count the port too.
#[test]
fn red_team_a_thousand_devices_at_one_address_get_it_dialled_as_one_would() {
    let mut budget = UnaskedBudget::with(UNASKED_PER_DAY, UNASKED_TRACKED);
    let now = Instant::now();
    let target = |text: String| text.parse::<SocketAddr>().expect("address");
    let mut dialled = 0;
    for port in 1..=1000 {
        // A list of one machine's ports is as many dials.
        let listed = vec![
            target(format!("198.51.100.7:{port}")),
            target(format!("198.51.100.7:{}", port + 1000)),
        ];
        dialled += budget.allowed(listed, now).len();
    }
    assert_eq!(
        dialled, UNASKED_PER_DAY as usize,
        "one machine dialled {dialled} times in a day"
    );
    let victim = target("198.51.100.7:22".to_owned());
    let other = target("198.51.100.8:22".to_owned());
    assert_eq!(budget.allowed(vec![victim, other], now), [other]);
    assert_eq!(
        budget.allowed(vec![victim], now + DAY),
        [victim],
        "the day never reopened"
    );

    let mut small = UnaskedBudget::with(UNASKED_PER_DAY, 2);
    for index in 0..2 {
        let one = candidate(index, &format!("203.0.113.{index}:1"), 0);
        assert!(pick(std::slice::from_ref(&one), &mut small, 0, now).is_some());
        small.charge(&one, now);
    }
    let third = candidate(9, "203.0.113.9:1", 0);
    assert!(
        pick(std::slice::from_ref(&third), &mut small, 0, now).is_none(),
        "a full budget forgot somebody to make room"
    );
}
