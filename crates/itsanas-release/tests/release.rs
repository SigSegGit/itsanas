//! What a node must refuse before it replaces its own binary, and what it must
//! accept so the refusals are not a release process that refuses everything.

use std::fs;
use std::path::PathBuf;

use itsanas_release::{
    ANDROID_TARGET, FileEntry, Manifest, RELEASE_KEY, ReleaseError, ReleaseKey, TARGETS, Trust,
    Version, android_update, check_draft, check_same_as_built, release_file_name, verify_release,
    verify_signed,
};

/// A temporary directory removed on drop, so no test leaves files behind.
struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        let mut nonce = [0u8; 8];
        getrandom::fill(&mut nonce).expect("randomness");
        let dir = std::env::temp_dir().join(format!(
            "itsanas-release-test-{tag}-{}",
            u64::from_le_bytes(nonce)
        ));
        fs::create_dir_all(&dir).expect("scratch directory");
        Self(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn v(text: &str) -> Version {
    Version::parse(text).expect("test version")
}

/// A release directory with two fake binaries, its manifest, and the key that
/// signed it.
struct Release {
    dir: Scratch,
    key: ReleaseKey,
    manifest: Manifest,
    text: Vec<u8>,
    signature: String,
}

fn release(version: &str) -> Release {
    let dir = Scratch::new("release");
    fs::write(
        dir.0.join("itsanas-x86_64-unknown-linux-gnu"),
        b"linux binary bytes, not really a program".repeat(100),
    )
    .unwrap();
    fs::write(
        dir.0.join("itsanas-x86_64-pc-windows-msvc.exe"),
        b"windows binary bytes".repeat(50),
    )
    .unwrap();
    let manifest = Manifest::from_dir(v(version), &dir.0).expect("manifest from the directory");
    let text = manifest.to_text().into_bytes();
    let key = ReleaseKey::generate().unwrap();
    let (signed, signature) = key.sign_manifest(&text).expect("signing a good manifest");
    assert_eq!(signed, manifest);
    Release {
        dir,
        key,
        manifest,
        text,
        signature,
    }
}

fn trust(key: &ReleaseKey) -> Trust {
    Trust::from_pinned(Some(key.public_bytes())).unwrap()
}

fn binary(release: &Release) -> (&FileEntry, PathBuf) {
    let entry = release
        .manifest
        .file_for("x86_64-unknown-linux-gnu")
        .expect("the linux binary is in the manifest");
    (entry, release.dir.0.join(&entry.name))
}

#[test]
fn a_release_signed_by_the_trusted_key_is_accepted_end_to_end() {
    let r = release("0.2.0");
    let got = verify_release(&r.text, &r.signature, &trust(&r.key), v("0.1.0"))
        .expect("a release signed by the trusted key, newer than the running one, must install, or no tester ever gets an update");
    assert_eq!(got, r.manifest);
    assert_eq!(got.files.len(), 2);
    for entry in &got.files {
        entry.check_file(&r.dir.0.join(&entry.name)).expect(
            "an intact download must pass its size and hash checks, or every update is refused",
        );
    }
    assert_eq!(Manifest::parse(&got.to_text()).unwrap(), got);
}

#[test]
fn red_team_a_manifest_signed_by_another_key_is_refused() {
    let r = release("0.2.0");
    let stranger = ReleaseKey::generate().unwrap();
    let (_, forged) = stranger.sign_manifest(&r.text).unwrap();
    assert_eq!(
        verify_release(&r.text, &forged, &trust(&r.key), v("0.1.0")),
        Err(ReleaseError::NotSigned),
        "a release signed by someone else's key was accepted: anyone could push a binary onto every member's machine"
    );
    assert_eq!(
        verify_signed(&r.text, "not a signature", &trust(&r.key)),
        Err(ReleaseError::NotSigned),
        "a garbage signature file was not refused as unsigned"
    );
}

#[test]
fn red_team_one_changed_byte_in_a_signed_manifest_is_refused() {
    let r = release("0.2.0");
    let trusted = trust(&r.key);
    // Every byte, not one chosen byte: a check that covered the hashes and not
    // the version line, or the reverse, would pass a sample and fail here.
    for i in 0..r.text.len() {
        let mut changed = r.text.clone();
        changed[i] ^= 0x01;
        assert!(
            verify_signed(&changed, &r.signature, &trusted).is_err(),
            "byte {i} of a signed manifest was changed and it was still accepted: an attacker could swap in another binary's hash under Nicolas's signature"
        );
    }
    let mut longer = r.text.clone();
    longer.extend_from_slice(
        b"next-key 0000000000000000000000000000000000000000000000000000000000000000\n",
    );
    assert_eq!(
        verify_signed(&longer, &r.signature, &trusted),
        Err(ReleaseError::NotSigned),
        "a line appended to a signed manifest was accepted: an attacker could name their own next key"
    );
}

#[test]
fn red_team_an_older_or_equal_version_is_refused_as_a_downgrade() {
    let r = release("0.2.0");
    let trusted = trust(&r.key);
    for running in ["0.2.0", "0.3.0", "0.10.0", "1.0.0"] {
        assert_eq!(
            verify_release(&r.text, &r.signature, &trusted, v(running)),
            Err(ReleaseError::NotNewer {
                offered: v("0.2.0"),
                running: v(running)
            }),
            "a node running {running} accepted the correctly signed 0.2.0: an old release with a known hole could be replayed onto every node"
        );
    }
    assert!(
        verify_release(&r.text, &r.signature, &trusted, v("0.1.9")).is_ok(),
        "a node running 0.1.9 refused 0.2.0: nobody would ever be updated"
    );
}

#[test]
fn red_team_a_file_whose_size_or_hashes_do_not_match_is_refused() {
    let r = release("0.2.0");
    let (entry, path) = binary(&r);

    let mut wrong_blake = entry.clone();
    wrong_blake.blake3[0] ^= 1;
    let mut wrong_sha = entry.clone();
    wrong_sha.sha256[31] ^= 1;
    for (what, bad) in [("BLAKE3", wrong_blake), ("SHA-256", wrong_sha)] {
        assert_eq!(
            bad.check_file(&path),
            Err(ReleaseError::WrongContent {
                name: entry.name.clone()
            }),
            "a file whose {what} differs from the signed one was accepted: a swapped binary would be installed"
        );
    }

    // Same length, different bytes: the size check cannot catch this one.
    let mut swapped = fs::read(&path).unwrap();
    swapped[10] ^= 0xff;
    fs::write(&path, &swapped).unwrap();
    assert_eq!(
        entry.check_file(&path),
        Err(ReleaseError::WrongContent {
            name: entry.name.clone()
        }),
        "a binary with one byte changed was accepted: a tampered download would be installed"
    );

    // Longer than signed: a payload appended to a real binary.
    swapped[10] ^= 0xff;
    swapped.extend_from_slice(b"appended");
    fs::write(&path, &swapped).unwrap();
    assert!(
        matches!(entry.check_file(&path), Err(ReleaseError::WrongSize { found, expected, .. }) if found == expected + 8),
        "a download longer than the signed binary was not refused for its size"
    );
}

#[test]
fn red_team_a_truncated_download_is_refused() {
    let r = release("0.2.0");
    let (entry, path) = binary(&r);
    let whole = fs::read(&path).unwrap();
    for keep in [whole.len() - 1, whole.len() / 2, 0] {
        fs::write(&path, &whole[..keep]).unwrap();
        let refused = entry.check_file(&path);
        assert_eq!(
            refused,
            Err(ReleaseError::WrongSize {
                name: entry.name.clone(),
                expected: whole.len() as u64,
                found: keep as u64
            }),
            "a download cut at {keep} of {} bytes was not refused as incomplete: a half binary would replace a working one, or the tester is told it is forged",
            whole.len()
        );
        assert!(
            refused
                .unwrap_err()
                .to_string()
                .contains("download it again"),
            "the refusal of a truncated download does not tell the tester what to do"
        );
    }
}

#[test]
fn red_team_the_key_file_with_a_wrong_passphrase_is_refused() {
    let key = ReleaseKey::generate().unwrap();
    let passphrase = "correct horse battery staple";
    let sealed = key.seal(passphrase).unwrap();

    let opened = ReleaseKey::unseal(&sealed, passphrase)
        .expect("the right passphrase opens the key file, or Nicolas can never sign again");
    assert_eq!(opened.public_bytes(), key.public_bytes());

    let wrong = ReleaseKey::unseal(&sealed, "correct horse battery stapler");
    assert!(
        matches!(wrong, Err(ReleaseError::WrongPassphrase)),
        "a wrong passphrase opened the release key: whoever copies the file can sign releases"
    );
    let mut tampered = sealed.clone();
    let last = tampered.len() - 1;
    tampered[last] ^= 1;
    assert!(
        matches!(
            ReleaseKey::unseal(&tampered, passphrase),
            Err(ReleaseError::WrongPassphrase)
        ),
        "a damaged key file was opened as if intact"
    );
    assert!(
        matches!(
            ReleaseKey::unseal(&sealed[..10], passphrase),
            Err(ReleaseError::WrongPassphrase)
        ),
        "a truncated key file was not refused"
    );

    // One plain line, no crypto words: Nicolas reads this at 11 pm before a release.
    let message = ReleaseError::WrongPassphrase.to_string();
    for jargon in ["AEAD", "decrypt", "Argon", "tag", "\n"] {
        assert!(
            !message.contains(jargon),
            "the wrong-passphrase message says '{jargon}': '{message}' does not tell a person what to do"
        );
    }
    // The file holds neither the passphrase nor the secret in clear.
    let pass = passphrase.as_bytes();
    assert!(
        !sealed.windows(pass.len()).any(|w| w == pass),
        "the passphrase is written in the key file"
    );
}

#[test]
fn red_team_with_no_release_key_pinned_every_manifest_is_refused() {
    let refused = Trust::from_pinned(None);
    assert!(
        matches!(refused, Err(ReleaseError::NoKeyPinned)),
        "a build with no release key pinned produced a trust set: it would install whatever a download claims, or fail later as a forgery and send a tester hunting"
    );
    assert_eq!(
        refused.unwrap_err().to_string().lines().count(),
        1,
        "the no-key refusal is not one line"
    );
    // And this build, today, has none: every verification through the pinned
    // key refuses, whatever is signed by whom.
    if RELEASE_KEY.is_none() {
        assert!(
            matches!(Trust::pinned(), Err(ReleaseError::NoKeyPinned)),
            "this build pins no key yet accepted a release key: a self-update would trust nothing in particular"
        );
    }
}

#[test]
fn the_release_key_is_pinned_until_nicolas_changes_it_on_purpose() {
    // Changing this value changes which releases every node installs. It must
    // be a deliberate line in a reviewed diff: Nicolas pastes the public key
    // keygen printed, and updates this test in the same pull request. Pinned
    // 2026-10-07; the hex is the one keygen printed, so a typo in the byte
    // array is caught here rather than by every node refusing every release.
    let printed = "5b951b5d5df151b4598b11ce2a7ec6599710fbd61897aff013a1645b0bc5101b";
    let mut expected = [0u8; 32];
    hex::decode_to_slice(printed, &mut expected).expect("the pinned hex is 64 hex characters");
    assert_eq!(
        RELEASE_KEY,
        Some(expected),
        "RELEASE_KEY changed: if this is not Nicolas pasting his own public key, every node would trust someone else's releases"
    );
    assert!(
        Trust::pinned().is_ok(),
        "the pinned release key is not a valid Ed25519 public key: every node would refuse every release"
    );
}

#[test]
fn a_next_key_named_by_a_signed_manifest_is_trusted_by_learn() {
    let old = ReleaseKey::generate().unwrap();
    let new = ReleaseKey::generate().unwrap();
    let r = release("0.2.0");
    let mut rotation = r.manifest.clone();
    rotation.next_key = Some(new.public_bytes());
    let text = rotation.to_text();
    let (_, sig) = old.sign_manifest(text.as_bytes()).unwrap();

    let mut trusted = trust(&old);
    let seen = verify_signed(text.as_bytes(), &sig, &trusted).unwrap();
    assert_eq!(seen.next_key, Some(new.public_bytes()));

    let mut later = r.manifest.clone();
    later.version = v("0.3.0");
    for file in &mut later.files {
        file.name = release_file_name(later.version, &file.target);
    }
    let later_text = later.to_text();
    let (_, later_sig) = new.sign_manifest(later_text.as_bytes()).unwrap();
    assert_eq!(
        verify_signed(later_text.as_bytes(), &later_sig, &trusted),
        Err(ReleaseError::NotSigned),
        "a new key was trusted before any signed manifest named it"
    );
    trusted.learn(&seen).unwrap();
    assert!(
        verify_signed(later_text.as_bytes(), &later_sig, &trusted).is_ok(),
        "after a rotation signed by the old key, releases signed by the new one are refused: nodes stop updating"
    );
}

/// The draft as the signing script downloads it: binaries plus manifest.txt.
fn draft(version: &str) -> Release {
    let r = release(version);
    fs::write(r.dir.0.join("manifest.txt"), &r.text).unwrap();
    r
}

#[test]
fn red_team_a_draft_with_one_binary_byte_flipped_is_not_signable() {
    let r = draft("0.2.0");
    assert!(
        check_draft(&r.dir.0, "v0.2.0").is_ok(),
        "an untouched draft is refused: nothing could ever be signed"
    );
    let (entry, path) = binary(&r);
    let mut bytes = fs::read(&path).unwrap();
    bytes[3] ^= 1;
    fs::write(&path, &bytes).unwrap();
    assert_eq!(
        check_draft(&r.dir.0, "v0.2.0"),
        Err(ReleaseError::WrongContent {
            name: entry.name.clone()
        }),
        "a draft whose binary differs from its manifest passed the pre-signing check: the release key would sign an attacker's hashes"
    );
    fs::remove_file(&path).unwrap();
    assert!(
        check_draft(&r.dir.0, "v0.2.0").is_err(),
        "a draft missing a binary its manifest lists passed the pre-signing check"
    );
}

/// Second audit, 2026-12-26: whoever can write in the draft rewrites its
/// manifest with its binaries, and the installer is in no manifest. What is
/// signed is what the workflow's run kept. Sabotages: look at the manifest's
/// files alone; do not ask that all that was built is there.
#[test]
fn red_team_a_draft_rewritten_with_its_manifest_is_not_what_was_built() {
    let r = draft("0.2.0");
    let run = Scratch::new("run");
    let setup = "ITSaNAS-0.2.0-Windows-Setup.exe";
    fs::write(r.dir.0.join(setup), b"the installer").unwrap();
    for (n, file) in r.manifest.files.iter().enumerate() {
        let of = run.0.join(format!("itsanas-{n}"));
        fs::create_dir_all(&of).unwrap();
        fs::copy(
            r.dir.0.join(&file.name),
            of.join(format!("itsanas-{n}.exe")),
        )
        .unwrap();
    }
    fs::create_dir_all(run.0.join("setup-exe")).unwrap();
    fs::copy(r.dir.0.join(setup), run.0.join("setup-exe").join(setup)).unwrap();
    // Built where the key is: no run has it.
    fs::write(r.dir.0.join("ITSaNAS-0.2.0-Android.apk"), b"apk").unwrap();
    // What the workflow built of it is unsigned: no draft holds that.
    let unsigned = run.0.join("android-unsigned");
    fs::create_dir_all(&unsigned).unwrap();
    fs::write(unsigned.join("app-release-unsigned.apk"), b"unsigned").unwrap();
    let files = r.manifest.files.len() + 1;
    assert_eq!(check_same_as_built(&r.dir.0, &run.0, true), Ok(files));
    // Not built again next: nothing says where that one came from.
    assert!(check_same_as_built(&r.dir.0, &run.0, false).is_err());
    let manifest = r.dir.0.join("manifest.txt");
    let mut another = r.manifest.clone();
    another.next_key = Some([7; 32]);
    fs::write(&manifest, another.to_text()).unwrap();
    assert!(check_same_as_built(&r.dir.0, &run.0, true).is_err());
    fs::write(&manifest, &r.text).unwrap();

    let was = fs::read(r.dir.0.join(setup)).unwrap();
    fs::write(r.dir.0.join(setup), b"another installer").unwrap();
    assert!(check_same_as_built(&r.dir.0, &run.0, true).is_err());
    fs::remove_file(r.dir.0.join(setup)).unwrap();
    assert!(check_same_as_built(&r.dir.0, &run.0, true).is_err());
    fs::write(r.dir.0.join(setup), was).unwrap();

    let (_, path) = binary(&r);
    fs::write(&path, b"an attacker's program").unwrap();
    let text = {
        let _ = fs::remove_file(r.dir.0.join("manifest.txt"));
        Manifest::from_dir(v("0.2.0"), &r.dir.0).unwrap().to_text()
    };
    fs::write(r.dir.0.join("manifest.txt"), text).unwrap();
    assert!(
        check_draft(&r.dir.0, "v0.2.0").is_ok(),
        "it agrees with itself"
    );
    assert!(check_same_as_built(&r.dir.0, &run.0, true).is_err());
    let nothing = Scratch::new("nothing");
    assert!(check_same_as_built(&nothing.0, &nothing.0, true).is_err());
}

#[test]
fn red_team_a_draft_whose_manifest_version_is_not_the_tag_is_not_signable() {
    let r = draft("0.2.0");
    let refused = check_draft(&r.dir.0, "v0.3.0");
    assert!(
        refused.is_err(),
        "a manifest for 0.2.0 in the draft of v0.3.0 passed: a replayed or hand-made manifest would be signed"
    );
}

#[test]
fn a_manifest_names_only_files_derived_from_their_target() {
    let r = release("0.2.0");
    let text = String::from_utf8(r.text.clone()).unwrap();
    let evil = text.replace("ITSaNAS-0.2.0-Linux-x64 ", "../../.profile ");
    assert!(
        matches!(Manifest::parse(&evil), Err(ReleaseError::Damaged(_))),
        "a manifest could name the file it is saved as: a signed release could write anywhere on a tester's disk"
    );
    assert!(
        r.key.sign_manifest(b"hello").is_err(),
        "the release key signed bytes that are not a manifest"
    );
}

#[test]
fn versions_compare_as_numbers_not_as_text() {
    assert!(
        v("0.10.0") > v("0.9.0"),
        "0.10.0 sorted before 0.9.0: nodes would refuse the tenth minor release"
    );
    assert!(
        v("1.0.0") > v("0.99.99") && v("0.2.0") > v("0.1.99"),
        "a higher patch or minor outranked a higher major or minor: a node would call an old release newer and install it"
    );
    for bad in ["v0.2.0", "0.2", "0.2.0.1", "0.+2.0", "0..0", ""] {
        assert!(
            Version::parse(bad).is_err(),
            "'{bad}' parsed as a version: a node could misjudge what is newer"
        );
    }
    assert_eq!(Version::running().to_string(), env!("CARGO_PKG_VERSION"));
}

/// A release with the APK beside the desktop binaries, signed by `key`.
fn android_release(version: &str, key: &ReleaseKey) -> (Scratch, Vec<u8>, String) {
    let dir = Scratch::new("android");
    fs::write(
        dir.0.join("itsanas-x86_64-unknown-linux-gnu"),
        b"linux".repeat(100),
    )
    .unwrap();
    fs::write(
        dir.0.join(format!("ITSaNAS-{version}-Android.apk")),
        b"PK apk bytes".repeat(300),
    )
    .unwrap();
    let manifest = Manifest::from_dir(v(version), &dir.0).expect("manifest");
    let text = manifest.to_text().into_bytes();
    let (_, signature) = key.sign_manifest(&text).expect("signing");
    (dir, text, signature)
}

/// The phone's update check (OTA, 2026-10-31): a newer signed release with
/// an APK is offered, with the entry the download is checked against; the
/// same version, an older one or a release without an APK is "nothing to
/// do"; a forged signature is an error and never "up to date". Sabotage:
/// return `Ok(None)` for every signature failure -- a forged release then
/// reads as no update and the phone never says it was offered one; or drop
/// the version comparison -- red on the same-version case.
#[test]
fn red_team_a_phone_installs_only_a_newer_signed_apk() {
    let key = ReleaseKey::generate().unwrap();
    let (_dir, text, signature) = android_release("0.1.14", &key);
    let offered = android_update(&text, &signature, &trust(&key), v("0.1.13"))
        .expect("a good release")
        .expect("a newer release with an APK is offered");
    assert_eq!(offered.target, ANDROID_TARGET);
    assert_eq!(offered.name, "ITSaNAS-0.1.14-Android.apk");

    assert_eq!(
        android_update(&text, &signature, &trust(&key), v("0.1.14")).unwrap(),
        None,
        "a phone already on the release was told to install it again"
    );
    assert_eq!(
        android_update(&text, &signature, &trust(&key), v("0.2.0")).unwrap(),
        None
    );

    let stranger = ReleaseKey::generate().unwrap();
    assert!(
        android_update(&text, &signature, &trust(&stranger), v("0.1.13")).is_err(),
        "a release signed by another key was not refused: anyone could push an APK to every phone"
    );
    let (_d, desktop_only, sig) = {
        let dir = Scratch::new("desktop");
        fs::write(
            dir.0.join("itsanas-x86_64-unknown-linux-gnu"),
            b"linux".repeat(100),
        )
        .unwrap();
        let m = Manifest::from_dir(v("0.1.14"), &dir.0).unwrap();
        let t = m.to_text().into_bytes();
        let (_, s) = key.sign_manifest(&t).unwrap();
        (dir, t, s)
    };
    assert_eq!(
        android_update(&desktop_only, &sig, &trust(&key), v("0.1.13")).unwrap(),
        None
    );
}

/// A desktop node reads a manifest that carries the APK, and finds both.
#[test]
fn red_team_the_apk_entry_does_not_break_an_older_node_reading_the_manifest() {
    let key = ReleaseKey::generate().unwrap();
    let (_dir, text, signature) = android_release("0.1.14", &key);
    let parsed = verify_release(&text, &signature, &trust(&key), v("0.1.13"))
        .expect("a desktop node reads a manifest that carries the APK");
    assert!(parsed.file_for("x86_64-unknown-linux-gnu").is_some());
    assert!(parsed.file_for(ANDROID_TARGET).is_some());
}

/// Android installs an update only over a smaller `versionCode`: each newer
/// version must give a larger code. Sabotage: `MAJOR * 1000 + MINOR` -- 0.1.13
/// and 0.1.14 then share a code, and the phone refuses the update.
#[test]
fn red_team_a_newer_version_always_has_a_larger_android_code() {
    let order = [
        "0.1.0", "0.1.13", "0.1.14", "0.2.0", "0.10.0", "1.0.0", "1.0.999",
    ];
    for pair in order.windows(2) {
        let (a, b) = (v(pair[0]).android_code(), v(pair[1]).android_code());
        assert!(
            a < b,
            "{} -> {a:?} is not below {} -> {b:?}",
            pair[0],
            pair[1]
        );
    }
    assert_eq!(v("0.1.14").android_code(), Some(1_014));
    assert_eq!(
        v("0.1000.0").android_code(),
        None,
        "a minor that would collide was given a code"
    );
}

/// A manifest with every kind of line, as 0.1.27 wrote it (the first with
/// files named for a person, the one break Nicolas accepted on 2026-12-07:
/// machines on 0.1.26 or older reinstall once). The parser is strict on purpose, an unknown line being damage, so a
/// new kind of line in a manifest is an update that every older release
/// refuses for ever: the member who opens the app once a month is never
/// updated again (HANDOVER §8 18). A new platform is only another `file` line.
const EVERY_LINE: &str = "itsanas-release 1
version 0.1.22
file x86_64-pc-windows-msvc ITSaNAS-0.1.22-Windows-x64.exe 12 0101010101010101010101010101010101010101010101010101010101010101 0202020202020202020202020202020202020202020202020202020202020202
file aarch64-unknown-linux-ohos ITSaNAS-0.1.22-aarch64-unknown-linux-ohos 34 0303030303030303030303030303030303030303030303030303030303030303 0404040404040404040404040404040404040404040404040404040404040404
next-key 0505050505050505050505050505050505050505050505050505050505050505
";

/// Sabotage: add a line kind to `Manifest::to_text`, or rename the header.
#[test]
fn red_team_every_older_release_still_reads_the_manifests_written_today() {
    let parsed = Manifest::parse(EVERY_LINE).expect("the first form no longer parses");
    assert_eq!(
        parsed.to_text(),
        EVERY_LINE,
        "a manifest is written in another form than every older release reads: they all refuse the update"
    );
    let today = Manifest {
        version: v("9.9.9"),
        files: vec![FileEntry {
            target: ANDROID_TARGET.to_owned(),
            name: "ITSaNAS-9.9.9-Android.apk".to_owned(),
            size: 1,
            blake3: [6; 32],
            sha256: [7; 32],
        }],
        next_key: Some([8; 32]),
    };
    let known = ["itsanas-release 1", "version ", "file ", "next-key "];
    for line in today.to_text().lines() {
        assert!(
            known.iter().any(|kind| line.starts_with(kind)),
            "a manifest line older releases refuse as damage: {line}"
        );
    }
}

/// The release tool run with no terminal, as an unattended release runs it:
/// no console on Windows; on Linux in a session of its own (`setsid`), so
/// `/dev/tty` cannot open even when the tests run from a terminal.
fn release_tool(args: &[&str], passphrase: &str) -> std::process::Output {
    let tool = env!("CARGO_BIN_EXE_itsanas-release");
    let setsid = std::path::Path::new("/usr/bin/setsid");
    let mut command = if cfg!(target_os = "linux") && setsid.exists() {
        let mut wrapped = std::process::Command::new(setsid);
        wrapped.arg(tool);
        wrapped
    } else {
        std::process::Command::new(tool)
    };
    command
        .args(args)
        .env("ITSANAS_RELEASE_PASSPHRASE", passphrase)
        .stdin(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        // No console at all: CREATE_NO_WINDOW would give a hidden one to wait on.
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        command.creation_flags(DETACHED_PROCESS);
    }
    command.output().expect("the release tool runs")
}

#[test]
fn red_team_an_unattended_release_opens_the_key_but_never_makes_one() {
    let scratch = Scratch::new("unattended");
    let key = ReleaseKey::generate().unwrap();
    let passphrase = "correct horse battery staple";
    let key_file = scratch.0.join("release-signing.key");
    fs::write(&key_file, key.seal(passphrase).unwrap()).unwrap();
    let key_arg = key_file.to_str().unwrap();

    // The right passphrase from the variable opens the file with no terminal:
    // what stops it is that this test key is not the pinned one.
    let right = release_tool(&["check-key", "--key", key_arg], passphrase);
    let said = String::from_utf8_lossy(&right.stderr);
    assert!(
        said.contains("is not the release key this checkout trusts"),
        "the passphrase in the variable did not open the key: {said}"
    );
    let wrong = release_tool(
        &["check-key", "--key", key_arg],
        "correct horse battery stapler",
    );
    let said = String::from_utf8_lossy(&wrong.stderr);
    assert!(
        !wrong.status.success() && said.contains("wrong passphrase"),
        "a wrong passphrase in the variable was not refused as one: {said}"
    );

    // keygen never takes it: a key sealed under a passphrase nobody typed.
    // Only where the tool can be started with no terminal at all; elsewhere
    // (macOS from a terminal) it would wait at the prompt.
    let no_terminal = cfg!(windows) || std::path::Path::new("/usr/bin/setsid").exists();
    if !no_terminal {
        return;
    }
    let made = scratch.0.join("new.key");
    let keygen = release_tool(&["keygen", "--out", made.to_str().unwrap()], passphrase);
    assert!(!keygen.status.success(), "keygen ran with no terminal");
    assert!(!made.exists(), "keygen made a key from the environment");
}

/// Every file of a release says the program, the platform and the version,
/// so a person on the release page cannot take one for another; the build's
/// names are renamed, not copied, so no generic name is left to upload; and a
/// manifest naming a file any other way (the old `itsanas-<target>`, or
/// another version's name) is damage. Sabotage: copy instead of rename in
/// `from_dir` -- red on the leftover; or drop `{version}` from
/// `release_file_name` -- red on the names.
#[test]
fn a_release_file_says_the_program_the_platform_and_the_version() {
    let dir = Scratch::new("names");
    for target in TARGETS {
        let exe = if target.contains("windows") {
            ".exe"
        } else {
            ""
        };
        fs::write(dir.0.join(format!("itsanas-{target}{exe}")), target).unwrap();
    }
    fs::write(dir.0.join("ITSaNAS-0.1.27-Android.apk"), b"PK").unwrap();
    let manifest = Manifest::from_dir(v("0.1.27"), &dir.0).expect("manifest");
    let names: Vec<&str> = manifest.files.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "ITSaNAS-0.1.27-Linux-x64",
            "ITSaNAS-0.1.27-Linux-ARM64",
            "ITSaNAS-0.1.27-Windows-x64.exe",
            "ITSaNAS-0.1.27-macOS-AppleSilicon",
            "ITSaNAS-0.1.27-macOS-Intel",
            "ITSaNAS-0.1.27-Android.apk",
        ]
    );
    let mut left: Vec<String> = fs::read_dir(&dir.0)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    left.sort();
    let mut expected: Vec<String> = names.iter().map(|n| (*n).to_owned()).collect();
    expected.sort();
    assert_eq!(
        left, expected,
        "a generic name was left beside the release names"
    );

    let text = manifest.to_text();
    for (old, bad) in [
        (
            "ITSaNAS-0.1.27-Linux-x64 ",
            "itsanas-x86_64-unknown-linux-gnu ",
        ),
        ("ITSaNAS-0.1.27-Linux-x64 ", "ITSaNAS-0.1.26-Linux-x64 "),
    ] {
        assert!(
            matches!(
                Manifest::parse(&text.replace(old, bad)),
                Err(ReleaseError::Damaged(_))
            ),
            "a manifest naming {bad} was accepted"
        );
    }
    // A release up to 0.1.26, named the old way, still reads: a build of this
    // code checks its own release and fills a portable key from it.
    let old = text
        .replace("version 0.1.27", "version 0.1.26")
        .replace(
            "ITSaNAS-0.1.27-Linux-x64 ",
            "itsanas-x86_64-unknown-linux-gnu ",
        )
        .replace("ITSaNAS-0.1.27-Android.apk ", "itsanas-android-apk ")
        .replace(
            "ITSaNAS-0.1.27-Windows-x64.exe ",
            "itsanas-x86_64-pc-windows-msvc.exe ",
        )
        .replace("ITSaNAS-0.1.27-", "ITSaNAS-0.1.26-");
    Manifest::parse(&old).expect("a 0.1.26 manifest named the old way");
    assert_eq!(
        release_file_name(v("0.1.27"), "riscv64gc-unknown-linux-gnu"),
        "ITSaNAS-0.1.27-riscv64gc-unknown-linux-gnu"
    );
}
