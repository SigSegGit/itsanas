//! One row of each kind as the first release that has it sealed it: a purpose
//! or a domain that moves shuts out every row already on the account's
//! machines, and every machine not yet updated.

use super::*;
use crate::places::asks::Ask;
use crate::places::names::Named;

const PLACE: &str = "014da4874c120fcfff46f28722ede3d736e1c01b56ccd0416398c63a7a445261900a5689afca60103893be82d4483220d997f7c39775120a25913fcd062e9fb45088d40d47cb51a9c8e2f4cd4fc17a017dfcfe73acbd1990bae847b7da0447dc7004c9ff361cce25e5f133a7a2e5487ee366c9977c6fbbc45f4b20334d1411e9499be7707e8708f702debfc0087fa819c8d6826876c30b628dfccf149d";
const ASK: &str = "012cf3ce58ffb7080e471ed940c557a6c40c9ef834e16e99675a51d5fbe307e809137a6b00fa931feadc4a7525f8d03fd4c11fff5f49e964bc1c403e8d1fbfd20b0731b3964036e7df82242ab5be25b702d9a6ff8d2113a38e9614c16ecac644bc3bb56041ad6028a04fc1ca4583ecc576bb4aac662d70bc6d8198b6406a57565f6ad22137721f08da78b42f63c1cde959cd8432e7cadb1715cc0ee5501acc654ce481b5bcb5fe9fc3be2eade7ac50ef6860";
const NAME: &str = "01c7f3d545706cae24124e3759f33da5e9955d8d004ab4e5769c0ea5ef5b27df938f4ef401201c123aff39adcdaf1fe1b2c4fa01b114017da8c03418a461e563957e6b61a4a75b391ab19570425a3dc26ce69f6abe6ac97f11618a2e8a05ee2966bd30adc3fc3ee508af84581526ca36b8420cc8acba77f96e82e7ce2d6cdebe1367e40119283290961336c9f2805e5b7f653f42cc2cd72f83bbe69f8f18bdb5ee4415792a02e1248b038b808582b38daf";
/// The machine that sealed them.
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
    // None passes for another kind.
    assert!(node.open_said::<Row>(&ask).is_none() && node.open_said::<Row>(&name).is_none());
    assert!(node.open_said::<Ask>(&place).is_none() && node.open_said::<Named>(&place).is_none());
}
