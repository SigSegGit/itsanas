//! The limit a phone sets on what it keeps: what 0 means.

use super::*;

/// A `keep` of 0 is the listing alone, never no limit: it survives the file,
/// and a round then lists a file without fetching it. Sabotage: read 0 in the
/// file as no limit (a person who asked for nothing here downloads everything).
#[test]
fn red_team_a_keep_of_zero_is_the_listing_alone() {
    with_directory(|address, _| {
        let dir = tempfile::tempdir().unwrap();
        let (nas, phrase) = phone(&dir.path().join("nas"), address, "camille", None);
        let source = dir.path().join("source");
        std::fs::write(&source, b"kept on the NAS").unwrap();
        put_file(&nas, "one.txt", source.to_str().unwrap()).unwrap();

        let (mut me, _) = phone(&dir.path().join("me"), address, "camille", Some(&phrase));
        me.config.keep_bytes = Some(0);
        me.save_config().unwrap();
        let saved = itsanas_node::Config::load(&Node::config_path(&me.home)).unwrap();
        assert_eq!(saved.keep_bytes, Some(0), "keep 0 did not survive the file");
        assert!(!saved.keeping().is_everything());

        serving(&nas, |at| {
            me.config.peers.push(at.to_string());
            let said: serde_json::Value =
                serde_json::from_str(&sync_node(&me, false, NOW).unwrap()).unwrap();
            assert_eq!(said["reached"], 1, "{said}");
        });
        let contact = std::fs::read_to_string(me.home.join("last-contact")).unwrap();
        assert_eq!(
            contact,
            format!(" reached {NOW}"),
            "a round that reached a machine was not recorded: this phone goes on to say \
             it reached nobody"
        );
        let status: serde_json::Value = serde_json::from_str(&status_of(&me).unwrap()).unwrap();
        assert_eq!(status["notHere"], 1, "{status}");
        assert_eq!(
            me.store.read_file("one.txt").unwrap(),
            None,
            "a budget of nothing downloaded the file"
        );
    });
}
