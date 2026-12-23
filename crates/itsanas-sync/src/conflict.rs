//! Which of two concurrent versions keeps its path, and where the other goes.
//!
//! The rule lives in [`itsanas_store::conflict`]: the store's listing applies
//! it too, and two copies of it would disagree one day.

pub use itsanas_store::conflict::{
    CONFLICT_MARKER, alike, sibling_path, standing, wins_original_path, with_marker,
};

#[cfg(test)]
mod tests {
    use itsanas_crypto::DeviceId;

    use super::*;

    fn device(byte: u8) -> DeviceId {
        DeviceId::from_bytes([byte; 32])
    }

    #[test]
    fn the_winner_is_the_same_whichever_side_asks() {
        // If this were not symmetric the two devices would each believe they
        // won, both write to the original path, and never converge.
        let a = (device(1), 5);
        let b = (device(2), 3);

        assert!(
            wins_original_path(a, b) != wins_original_path(b, a),
            "both devices reached the same verdict about who wins, so they \
             would fight over the original path forever"
        );
    }

    #[test]
    fn the_higher_device_id_wins_regardless_of_write_count() {
        // A device that has written a thousand times must not thereby win
        // against a device that has written twice — that would make the outcome
        // depend on unrelated activity elsewhere.
        assert!(wins_original_path((device(9), 1), (device(2), 9999)));
        assert!(!wins_original_path((device(2), 9999), (device(9), 1)));
    }

    #[test]
    fn the_order_is_total_so_no_pair_is_ever_undecided() {
        let candidates = [
            (device(1), 1),
            (device(1), 2),
            (device(2), 1),
            (device(200), 7),
        ];

        for (index, left) in candidates.iter().enumerate() {
            assert!(
                !wins_original_path(*left, *left),
                "a version beat itself, so the order is not strict"
            );
            for right in candidates.iter().skip(index + 1) {
                assert!(
                    wins_original_path(*left, *right) != wins_original_path(*right, *left),
                    "the order is not antisymmetric for {left:?} and {right:?}"
                );
            }
        }
    }

    #[test]
    fn the_marker_goes_before_the_extension() {
        // `report.pdf.conflict` would not open in a PDF reader, and Windows
        // would associate it with nothing at all.
        assert_eq!(
            sibling_path("report.pdf", device(0x4f), 7),
            "report.conflict-4f4f4f4f4f4f-7.pdf"
        );
    }

    #[test]
    fn a_file_with_no_extension_gets_the_marker_appended() {
        assert_eq!(
            sibling_path("README", device(0xab), 3),
            "README.conflict-abababababab-3"
        );
    }

    #[test]
    fn a_dotfile_keeps_its_leading_dot() {
        // Treating the leading dot as an extension separator would turn
        // `.bashrc` into `.conflict-....bashrc`, which is a different file and
        // no longer hidden in the way the user intended.
        assert_eq!(
            sibling_path(".bashrc", device(0x01), 2),
            ".bashrc.conflict-010101010101-2"
        );
    }

    #[test]
    fn only_the_final_component_is_examined_for_an_extension() {
        // A directory containing a dot must not swallow the marker.
        assert_eq!(
            sibling_path("my.files/report.pdf", device(0x01), 4),
            "my.files/report.conflict-010101010101-4.pdf"
        );
        assert_eq!(
            sibling_path("my.files/README", device(0x01), 4),
            "my.files/README.conflict-010101010101-4"
        );
    }

    #[test]
    fn a_multi_dot_name_splits_on_the_last_dot() {
        assert_eq!(
            sibling_path("archive.tar.gz", device(0x01), 1),
            "archive.tar.conflict-010101010101-1.gz"
        );
    }

    #[test]
    fn two_different_devices_produce_two_different_siblings() {
        // Three-way conflicts are rare but real, and two losers colliding on
        // one sibling path would destroy one of them.
        let from_one = sibling_path("report.pdf", device(1), 5);
        let from_two = sibling_path("report.pdf", device(2), 5);
        assert_ne!(from_one, from_two);
    }

    #[test]
    fn the_sibling_path_is_a_valid_logical_path() {
        // It is about to be written to a real store, which validates paths.
        for original in ["report.pdf", "a/b/c.txt", ".bashrc", "archive.tar.gz"] {
            let sibling = sibling_path(original, device(0x7f), 12);
            assert!(
                itsanas_store::path::validate(&sibling).is_ok(),
                "{sibling:?} would be rejected by the store"
            );
        }
    }
}
