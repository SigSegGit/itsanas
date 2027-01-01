//! One row of each kind as the first release that has it sealed it: a purpose
//! or a domain that moves shuts out every row already on the account's
//! machines, and every machine not yet updated.

use super::*;
use crate::places::asks::Ask;
use crate::places::names::Named;
use crate::places::tending::{Answered, Change, Outcome, Stands, Tended, Wish};
use crate::places::versions::Runs;

const PLACE: &str = "014da4874c120fcfff46f28722ede3d736e1c01b56ccd0416398c63a7a445261900a5689afca60103893be82d4483220d997f7c39775120a25913fcd062e9fb45088d40d47cb51a9c8e2f4cd4fc17a017dfcfe73acbd1990bae847b7da0447dc7004c9ff361cce25e5f133a7a2e5487ee366c9977c6fbbc45f4b20334d1411e9499be7707e8708f702debfc0087fa819c8d6826876c30b628dfccf149d";
const ASK: &str = "012cf3ce58ffb7080e471ed940c557a6c40c9ef834e16e99675a51d5fbe307e809137a6b00fa931feadc4a7525f8d03fd4c11fff5f49e964bc1c403e8d1fbfd20b0731b3964036e7df82242ab5be25b702d9a6ff8d2113a38e9614c16ecac644bc3bb56041ad6028a04fc1ca4583ecc576bb4aac662d70bc6d8198b6406a57565f6ad22137721f08da78b42f63c1cde959cd8432e7cadb1715cc0ee5501acc654ce481b5bcb5fe9fc3be2eade7ac50ef6860";
const NAME: &str = "01c7f3d545706cae24124e3759f33da5e9955d8d004ab4e5769c0ea5ef5b27df938f4ef401201c123aff39adcdaf1fe1b2c4fa01b114017da8c03418a461e563957e6b61a4a75b391ab19570425a3dc26ce69f6abe6ac97f11618a2e8a05ee2966bd30adc3fc3ee508af84581526ca36b8420cc8acba77f96e82e7ce2d6cdebe1367e40119283290961336c9f2805e5b7f653f42cc2cd72f83bbe69f8f18bdb5ee4415792a02e1248b038b808582b38daf";
const VERSION: &str = "01b041b1616cf7936ad5361913f8db57397a8088172b241760f0d26a9ff6b9053840bf9f3cc655c21e356dd2fcf2ad2e6eb886f0739dff27c21f9d2d9cee5a640faf0c0cafa1e65be30221dcabdf762c94de19d4b1db3e7498e2285b297f0386bd8336e6f539af313e38b862670b5cf0baa32c3fca798dac3ba8b56abb288303d9666b45dda2106c17df09a7631be266f4c31c910ebae771";
const TENDED: &str = "017d3851412b6433aae7d5c349d50e5d09a9b4ce3f820103d3efd31b1980e7476b02d18e03a94de6433c31017a1fdd03ee8a805509506ac76ebaa625a37497a44f66706e3371f73c9e087384bfb44fab6deded524e56df8cd8039b4021c1ad70504fe49d788dc0853cff5acc063402b4f104e7ec907407529c6c33f1df77b60b884f943c68771102ec570ce2f24472aee71f8f7ded493bd869e86137128195b1fe9799ab5abaf6f66934f83c3aec28ae2e1149f0a2191d5440d5cc852607fe";
const WISH: &str = "018f70e80366f5dd537217a8fd6121a513f947755b69e636f5527fd057c63eb01fc1f8d1d7344fa67c3b0f5d12f9178718e8328d9c72ebcd73fba815fde377481592e8161f6a3a0b76ca0ac5d061493abfa923166d6d39e4b068d30b24e5a859cc44a9ba76cec0b157190742b3a1c5fe8a02b7438ff8edb8d7f3e3768a9b1c9eb8101be921e8263f62fffdb2a824c53ef347509b8fb3f053755f64d51baf75774d8e51e5a1d6306c72f68483e3a1db7702cfb7fc61d4";
const TENDED_BY: &str = "311a70a20cb45875bf6e006430804a7ace908b67fba954978a02f56054da033b";
/// The machine that sealed the first three, and the one that sealed the last.
const VERSION_BY: &str = "eb99ea1ccee7999cb8ad68ee96cda3be530e4ddcff96dabc0e8be0385335297c";
const BY: &str = "741d43bbafb21e24d6706c6834ea59357dd6ce217e2493f2d224944f9d5cdb15";

fn bytes(hex: &str) -> Vec<u8> {
    let digit = |c: u8| u8::try_from(char::from(c).to_digit(16).expect("hex")).expect("a digit");
    let (pairs, _) = hex.as_bytes().as_chunks::<2>();
    pairs
        .iter()
        .map(|[high, low]| digit(*high) << 4 | digit(*low))
        .collect()
}

/// Sabotage: change one letter of a `DOMAIN` or a `PURPOSE`.
#[test]
fn red_team_a_row_sealed_by_an_earlier_release_still_opens_as_its_own_kind() {
    let dir = tempfile::tempdir().expect("tempdir");
    let phrase = itsanas_crypto::MasterSecret::from_bytes([7; 32])
        .to_recovery_phrase()
        .expect("phrase");
    let node = Node::restore(dir.path(), PASS, "camille", &phrase).expect("restore");
    let by: DeviceId = BY.parse().expect("an id");
    let other = DeviceId::from_bytes([5; 32]);
    let at = 1_700_000_000;
    let [place, ask, name] = [PLACE, ASK, NAME].map(bytes);

    assert_eq!(
        node.open_said(&place),
        Some(Row {
            device: by,
            seq: 3,
            place: Some(lyon(at)),
        })
    );
    assert_eq!(
        node.open_said(&ask),
        Some(Ask {
            asker: by,
            asked: other,
            after_seq: 4,
            made_unix: at,
        })
    );
    assert_eq!(
        node.open_said(&name),
        Some(Named {
            device: other,
            by,
            seq: 6,
            name: "NAS".to_owned(),
        })
    );
    let version = bytes(VERSION);
    assert_eq!(
        node.open_said(&version),
        Some(Runs {
            device: VERSION_BY.parse().expect("an id"),
            seq: 2,
            version: "0.1.32".to_owned(),
            since_unix: at,
        })
    );
    // None passes for another kind.
    assert!(node.open_said::<Row>(&version).is_none() && node.open_said::<Runs>(&place).is_none());
    assert!(node.open_said::<Row>(&ask).is_none() && node.open_said::<Row>(&name).is_none());
    assert!(node.open_said::<Ask>(&place).is_none() && node.open_said::<Named>(&place).is_none());
}

/// The two rows of 0.1.40. Sabotage: as above.
#[test]
fn red_team_a_wish_sealed_by_an_earlier_release_still_opens_as_its_own_kind() {
    let dir = tempfile::tempdir().expect("tempdir");
    let phrase = itsanas_crypto::MasterSecret::from_bytes([7; 32])
        .to_recovery_phrase()
        .expect("phrase");
    let node = Node::restore(dir.path(), PASS, "camille", &phrase).expect("restore");
    let by: DeviceId = TENDED_BY.parse().expect("an id");
    let other = DeviceId::from_bytes([5; 32]);
    let at = 1_700_000_000;
    let [tended, wish] = [TENDED, WISH].map(bytes);
    assert_eq!(
        node.open_said(&tended),
        Some(Tended {
            device: by,
            seq: 2,
            stands: Stands {
                allows: true,
                offer: 500,
                paused_until: Some(at),
            },
            answered: Some(Answered {
                asker: other,
                made_unix: at,
                outcome: Outcome::Most(400),
            }),
        })
    );
    assert_eq!(
        node.open_said(&wish),
        Some(Wish {
            asker: by,
            asked: other,
            made_unix: at,
            change: Change {
                offer: Some(500),
                pause: Some(60),
            },
        })
    );
    assert!(node.open_said::<Wish>(&tended).is_none() && node.open_said::<Tended>(&wish).is_none());
}
