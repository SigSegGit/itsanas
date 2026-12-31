//! A machine of the account the coordinator has not heard from for more than
//! [`itsanas_policy::SILENT_AFTER`]:
//! what it wrote since is on that machine alone, and the other machines'
//! icons must not stay green over it. `status` names it; the icon is orange.
//! Past [`RESTING_AFTER`] it is resting: one calm line names it with the way
//! to withdraw it, and the icon no longer turns orange for it.

use itsanas_crypto::DeviceId;
use itsanas_node::node::Listed;

use crate::node::Node;

/// How long a machine of the account may go unheard before it is said, in
/// seconds: [`itsanas_policy::SILENT_AFTER`], thirty hours, since a phone on
/// mobile data rounds once a day.
pub(crate) const UNSEEN_AFTER: u64 = itsanas_policy::SILENT_AFTER.as_secs();

/// How long a machine may go unheard before it is resting rather than
/// missed, in seconds: [`itsanas_store::holders::LIVE_FOR`], the week after
/// which the copy count already leaves it out and `status` lists it among the
/// resting machines. An icon orange for weeks over a machine set up again long
/// ago teaches its owner to read orange as nothing (field report 2026-12-18:
/// six old installs of one account kept every icon orange for 26 days).
pub(crate) const RESTING_AFTER: u64 = itsanas_store::holders::LIVE_FOR;

/// A list of machines with how long each was silent, in seconds.
type Silences = Vec<(DeviceId, u64)>;

/// The machines among `listed` (as listed at `at`) other than `me` that no
/// one has heard from for more than [`UNSEEN_AFTER`] at `now`, with how long,
/// in seconds, the longest first: those up to [`RESTING_AFTER`], then those
/// past it. One the coordinator never heard is left out: there is no date to
/// age. `met` is when this machine last met one.
fn silences(
    (listed, at): (&[Listed], u64),
    me: DeviceId,
    met: impl Fn(&DeviceId) -> Option<u64>,
    now: u64,
) -> (Silences, Silences) {
    let mut found: Silences = listed
        .iter()
        .filter(|row| row.device != me)
        .filter_map(|row| {
            let silent = row.silent_for?.saturating_add(now.saturating_sub(at));
            let met = met(&row.device).map(|met| now.saturating_sub(met));
            let silent = met.map_or(silent, |met| met.min(silent));
            (silent > UNSEEN_AFTER).then_some((row.device, silent))
        })
        .collect();
    found.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let (resting, unseen) = found
        .into_iter()
        .partition(|(_, silent)| *silent > RESTING_AFTER);
    (unseen, resting)
}

/// The machines of [`silences`] missed and not yet resting: what turns the
/// icon orange.
#[cfg(test)]
fn unseen(listed: &[Listed], at: u64, me: DeviceId, now: u64) -> Silences {
    silences((listed, at), me, |_| None, now).0
}

/// [`silences`], from what the last round kept for `node`, and whom it met or
/// has the word of itself: the list is as old as the last word of the coordinator.
fn silences_of_node(node: &Node, now: u64) -> (Silences, Silences) {
    let met = |device: &DeviceId| node.heard(device, now).ok().flatten();
    Node::listed_machines(&node.home).map_or_else(Default::default, |(listed, at)| {
        silences((&listed, at), node.store.device_id(), met, now)
    })
}

/// [`unseen`], from what the last round kept for `node`.
pub(crate) fn of_node(node: &Node, now: u64) -> Silences {
    silences_of_node(node, now).0
}

/// The machines nobody has heard for more than `long` seconds.
pub(crate) fn silent_for(node: &Node, now: u64, long: u64) -> Vec<DeviceId> {
    let (missed, resting) = silences_of_node(node, now);
    let all = missed.into_iter().chain(resting);
    all.filter(|(_, silent)| *silent > long)
        .map(|(device, _)| device)
        .collect()
}

/// What a phone's screen says: each machine missed, by its name and for how
/// long, and the names of those resting.
pub(crate) fn of_phone(node: &Node, now: u64) -> (Vec<(String, u64)>, Vec<String>) {
    let (missed, resting) = silences_of_node(node, now);
    let name = |device: &DeviceId| node.machine_name(device);
    (
        missed
            .iter()
            .map(|(one, for_)| (name(one), *for_))
            .collect(),
        resting.iter().map(|(one, _)| name(one)).collect(),
    )
}

/// The machines whose silence was said on this phone, one id a line.
const SAID: &str = "silences-said";

/// The machines missed since this phone last said so, by name: each silence is
/// said once, when it starts, and never again however long it lasts. One heard
/// again is forgotten, so that its next silence is said.
pub(crate) fn silences_due(node: &Node, now: u64) -> Vec<String> {
    // Nothing listed is nothing known, not everybody heard.
    if Node::listed_machines(&node.home).is_none() {
        return Vec::new();
    }
    let (missed, resting) = silences_of_node(node, now);
    let before = std::fs::read_to_string(node.home.join(SAID)).unwrap_or_default();
    let was_said = |device: &DeviceId| before.lines().any(|line| line == device.to_hex());
    let new: Vec<DeviceId> = missed
        .iter()
        .map(|(device, _)| *device)
        .filter(|device| !was_said(device))
        .collect();
    let silent = missed.iter().chain(&resting).map(|(device, _)| device);
    let text: String = silent
        .filter(|device| was_said(device) || new.contains(device))
        .map(|device| device.to_hex() + "\n")
        .collect();
    // Not kept, it would be said at every round.
    if text != before
        && itsanas_store::whole::replace_quick(&node.home, SAID, text.as_bytes()).is_err()
    {
        return Vec::new();
    }
    new.iter().map(|device| node.machine_name(device)).collect()
}

/// What `status` says of one: which machine, for how long, and what it means.
pub(crate) fn line(machine: &str, silent: u64) -> String {
    format!(
        "{machine} not seen for {}: its files since then are not backed up here",
        crate::safety::silence_words(silent)
    )
}

/// What `status` says, calmly, of the machines resting past
/// [`RESTING_AFTER`], named as `called` says: one line, with the way to stop
/// counting one that is gone for good; nothing when none is.
pub(crate) fn resting_line(
    resting: &[(DeviceId, u64)],
    called: impl Fn(&DeviceId) -> String,
) -> String {
    let Some((first, _)) = resting.first() else {
        return String::new();
    };
    let names: Vec<String> = resting.iter().map(|(device, _)| called(device)).collect();
    format!(
        "resting for over a week: {}. One gone for good: itsanas device forget {}",
        names.join(", "),
        first.short()
    )
}

/// What `status` opens with: a [`line`] for each machine missed, the
/// [`resting_line`], then a blank line; nothing when no machine is silent.
pub(crate) fn lines(node: &Node, now: u64) -> String {
    let (missed, resting) = silences_of_node(node, now);
    let mut out: String = missed
        .iter()
        .map(|(device, silent)| line(&node.machine_name(device), *silent) + "\n")
        .collect();
    let calm = resting_line(&resting, |device| node.machine_name(device));
    if !calm.is_empty() {
        out.push_str(&calm);
        out.push('\n');
    }
    if !out.is_empty() {
        out.push('\n');
    }
    out
}

/// The snapshot header's word, with its leading space: ` unseen SECONDS
/// MACHINE` for the last to go silent, nothing when none is: named by the
/// longest silence, a second machine gone was never notified. The machine is as
/// `called` says, in one word that is none of the header's own: a name may
/// hold spaces, or be "unseen".
pub(crate) fn word(found: &[(DeviceId, u64)], called: impl Fn(&DeviceId) -> String) -> String {
    found
        .iter()
        .min_by_key(|(_, silent)| *silent)
        .map(|(device, silent)| {
            let name = called(device).replace(char::is_whitespace, "\u{2423}");
            format!(" unseen {silent} ={name}")
        })
        .unwrap_or_default()
}

/// The silence and the machine a header's word says, if it says one.
pub(crate) fn in_header(header: &str) -> Option<(u64, String)> {
    let words: Vec<&str> = header.split_whitespace().collect();
    let at = words.iter().position(|word| *word == "unseen")?;
    let name = words.get(at + 2)?;
    let name = name.strip_prefix('=').unwrap_or(name);
    Some((
        words.get(at + 1)?.parse().ok()?,
        name.replace('\u{2423}', " "),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::node::SNAPSHOT;
    use crate::status::brief_status;
    use crate::test_fixtures::fake_node;

    fn id(byte: u8) -> DeviceId {
        DeviceId::from_bytes([byte; 32])
    }

    fn row(byte: u8, silent_for: Option<u64>) -> Listed {
        Listed {
            device: id(byte),
            pledged: 0,
            silent_for,
        }
    }

    /// A machine unheard for more than thirty hours is said, counting from when it
    /// was listed; this machine, one heard within the day and one never
    /// heard are not. Sabotage: drop the listing's own age.
    #[test]
    fn a_machine_long_unheard_is_found_and_this_one_never_is() {
        let now = 2_000_000;
        let at = now - 3600;
        let listed = [
            row(1, Some(UNSEEN_AFTER)),
            row(2, Some(60)),
            row(3, None),
            row(9, Some(5 * UNSEEN_AFTER)),
        ];
        assert_eq!(
            unseen(&listed, at, id(9), now),
            vec![(id(1), UNSEEN_AFTER + 3600)],
            "a machine silent past the bound by an hour was not said"
        );
        assert_eq!(unseen(&listed, now, id(9), now), vec![]);
        assert_eq!(
            line(&id(1).short(), 25 * 3600),
            format!(
                "{} not seen for 25 h: its files since then are not backed up here",
                id(1).short()
            )
        );
        let found = unseen(&listed, at, id(0), now);
        assert_eq!(found[0].0, id(9), "the longest silence first");
        assert_eq!(
            in_header(&format!(
                "snapshot 1 every 300{}",
                word(&found, DeviceId::short)
            )),
            Some((found[1].1, id(1).short())),
            "the last to go silent is the one the trays name"
        );
        assert_eq!(word(&[], DeviceId::short), "");
        // A name is one word of the header, and never one of its own.
        let named = word(&found, |_| "unseen twin PC".to_owned());
        assert_eq!(named.split_whitespace().count(), 3, "{named}");
        assert!(!named.split_whitespace().any(|word| word == "twin"));
        assert_eq!(
            in_header(&named),
            Some((found[1].1, "unseen twin PC".to_owned()))
        );
    }

    /// THE NAGGING: a phone says a computer is silent at every round, until its
    /// person turns the notices off and misses the one that matters. Once for a
    /// silence, once more for the next one, nothing for a machine resting since
    /// before. Sabotages: say it each time; forget it once it rests.
    #[test]
    fn red_team_a_phone_says_a_silence_once_when_it_starts_and_the_next_one_too() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (node, _) = Node::create(dir.path(), "a passphrase", "camille").expect("node");
        let start = itsanas_discover::now_unix();
        let heard = |now: u64, silent: u64| {
            let rows = [(1, silent), (2, 3 * RESTING_AFTER)].map(|(byte, silent)| {
                itsanas_coord::protocol::EnrolledDevice {
                    device: id(byte),
                    pledged_bytes: 0,
                    silent_for: Some(silent),
                    address: None,
                }
            });
            node.remember_listed(&rows, now).expect("listed");
        };
        assert!(
            silences_due(&node, start).is_empty(),
            "nothing is known yet"
        );
        heard(start, 60);
        assert!(silences_due(&node, start).is_empty(), "resting, and said");
        let gone = start + UNSEEN_AFTER;
        assert_eq!(silences_due(&node, gone), [node.machine_name(&id(1))]);
        for later in [600, 3 * 86_400, 2 * RESTING_AFTER] {
            heard(start + later, later);
            let said = silences_due(&node, gone + later);
            assert!(said.is_empty(), "said again after {later} s: {said:?}");
        }
        let (missed, resting) = of_phone(&node, gone + 2 * RESTING_AFTER);
        assert_eq!((missed.len(), resting.len()), (0, 2));
        // This phone's clock was days ahead, and is put right.
        heard(start + 600, 600);
        let said = silences_due(&node, gone + 600);
        assert!(said.is_empty(), "said again by a clock put right: {said:?}");
        let back = start + 3 * RESTING_AFTER;
        heard(back, 60);
        assert_eq!(silences_due(&node, back).len(), 0);
        assert_eq!(silences_due(&node, back + UNSEEN_AFTER).len(), 1);
    }

    /// The coordinator away for two days, every machine was said not seen,
    /// though each was met at every round. Sabotage: go by its list alone.
    #[test]
    fn red_team_a_machine_met_every_round_is_not_missed_for_the_coordinators_silence() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (node, _) = Node::create(dir.path(), "a passphrase", "camille").expect("node");
        let now = itsanas_discover::now_unix();
        let twin = itsanas_coord::protocol::EnrolledDevice {
            device: id(1),
            pledged_bytes: 0,
            silent_for: Some(60),
            address: None,
        };
        let long_ago = now - UNSEEN_AFTER - 3600;
        node.remember_listed(&[twin], long_ago).expect("listed");
        assert!(lines(&node, now).contains("not seen for"));
        node.store.note_seen_at(&id(1), now - 60).expect("met");
        assert_eq!(lines(&node, now), "", "met a minute ago");
        assert_eq!(of_node(&node, now), []);
    }

    /// A phone that takes no port and holds nothing for others is dialled by
    /// nobody and tells the coordinator nothing: used every day, it was said
    /// silent for 31 hours, its files copied nowhere (field report
    /// 2026-12-30). What it signed, brought by any machine, shows it; a clock
    /// ahead shows nothing. Sabotage: go by the meetings alone.
    #[test]
    fn red_team_a_phone_that_only_goes_to_the_others_is_not_said_silent() {
        let dir = tempfile::tempdir().expect("tempdir");
        let phone_dir = tempfile::tempdir().expect("tempdir");
        let (node, words) = Node::create(dir.path(), "a passphrase", "camille").expect("node");
        let phone = Node::restore(
            phone_dir.path(),
            "another passphrase",
            "camille",
            words.as_str(),
        )
        .expect("phone");
        let now = itsanas_discover::now_unix();
        let it = phone.store.device_id();
        let row = itsanas_coord::protocol::EnrolledDevice {
            device: it,
            pledged_bytes: 0,
            silent_for: Some(UNSEEN_AFTER + 3600),
            address: None,
        };
        node.store.admit_member(&it, false).expect("admitted");
        node.remember_listed(&[row], now).expect("listed");
        assert_eq!(of_node(&node, now).len(), 1, "nothing shows it yet");
        phone
            .say_totals(itsanas_node::places::totals::Totals::default(), now - 60)
            .expect("said");
        node.take_places(&phone.place_rows().expect("rows"))
            .expect("taken");
        assert_eq!(of_node(&node, now), []);
        assert_eq!(silences_due(&node, now).len(), 0);
        let later = of_node(&node, now + UNSEEN_AFTER + 60);
        assert_eq!(later.len(), 1, "silent since, and not said");
        let one = itsanas_node::places::totals::Totals {
            given: 1,
            ..Default::default()
        };
        phone.say_totals(one, now + 86_400).expect("said");
        node.take_places(&phone.place_rows().expect("rows"))
            .expect("taken");
        assert!(
            node.gave_word(&it, now).is_none_or(|at| at <= now),
            "a clock ahead was believed"
        );
    }

    /// THE ATTACK: old installs of the account, silent for weeks, keep every
    /// icon orange for ever, and orange comes to mean nothing. Past a week a
    /// machine is resting: not in the icon's word, named in one calm line
    /// with the way to withdraw it; one missed for under a week still turns
    /// the icon orange. Sabotage: drop the partition on `RESTING_AFTER`.
    #[test]
    fn red_team_a_machine_resting_past_a_week_no_longer_turns_the_icon_orange() {
        let now = 5_000_000;
        let listed = [
            row(1, Some(RESTING_AFTER + 1)),
            row(2, Some(26 * 86_400)),
            row(3, Some(UNSEEN_AFTER + 1)),
            row(4, Some(RESTING_AFTER)),
        ];
        let (missed, resting) = silences((&listed, now), id(9), |_| None, now);
        assert_eq!(
            missed,
            vec![(id(4), RESTING_AFTER), (id(3), UNSEEN_AFTER + 1)],
            "a machine missed for under a week must still be said"
        );
        assert_eq!(
            resting,
            vec![(id(2), 26 * 86_400), (id(1), RESTING_AFTER + 1)]
        );
        assert!(
            !word(&missed, DeviceId::short).contains(&id(2).short()),
            "a machine resting for 26 days turned the icon orange"
        );
        assert_eq!(
            resting_line(&resting, DeviceId::short),
            format!(
                "resting for over a week: {}, {}. One gone for good: itsanas device forget {}",
                id(2).short(),
                id(1).short(),
                id(2).short()
            )
        );
        assert_eq!(resting_line(&[], DeviceId::short), "");
        let only_resting = [row(2, Some(26 * 86_400))];
        assert_eq!(
            word(&unseen(&only_resting, now, id(9), now), DeviceId::short),
            ""
        );
    }

    /// THE ATTACK: a phone the system has not let run for days, and the
    /// laptop's icon stays green over files that exist on the phone alone.
    /// The snapshot's word turns it orange (`unseen`), with the silence and
    /// the machine. Sabotage: drop the `unseen` arm of `brief_status`.
    #[test]
    fn red_team_a_machine_long_unseen_is_never_drawn_green() {
        let base = tempfile::tempdir().expect("temp dir");
        let home = base.path().join(".itsanas");
        fake_node(&home, "alice", None);
        let now = 1_000_000;
        let write = |rest: &str| {
            std::fs::write(
                home.join(SNAPSHOT),
                format!(
                    "snapshot {} every 300 version 0.1.13 copies 2 of 2 reached {}{rest}\n  files 3\n",
                    now - 60,
                    now - 300
                ),
            )
            .expect("snapshot");
        };
        write("");
        assert_eq!(brief_status(&home, true, now), "healthy 60");
        write(" unseen 110000 0a0a0a0a0a0a");
        assert_eq!(
            brief_status(&home, true, now),
            "unseen 60 110000 0a0a0a0a0a0a",
            "the icon stayed green over a machine of the account unseen for over thirty hours"
        );
    }
}
