import Photos
import XCTest
@testable import ITSaNAS

/// The Swift side of the boundary, against the real core linked into the app.
final class CoreTests: XCTestCase {
    /// An app with no launch screen runs, on any iPhone newer than the first
    /// SE, in a box the first SE's size (320 points wide) with black bars
    /// around it, because iOS cannot know it draws at any other size. The
    /// first SE is exactly that size, so the hand test's phone never showed
    /// it. Drawn at the screen's native width, `bounds` times `nativeScale`
    /// is the panel's width in pixels; in the box it falls short. Run on the
    /// SE and on the newest iPhone the simulator has (scripts/build-ios.sh).
    func testTheAppFillsTheScreenOfAnyIPhoneRatherThanTheFirstSEsBox() {
        let screen = UIScreen.main
        let drawn = min(screen.bounds.width, screen.bounds.height) * screen.nativeScale
        let panel = min(screen.nativeBounds.width, screen.nativeBounds.height)
        XCTAssertEqual(
            drawn, panel, accuracy: 2,
            "the app draws \(screen.bounds.size) points on a \(screen.nativeBounds.size)-pixel panel: it runs in the compatibility box, with black bars, on this iPhone")
    }

    func testAnEnvelopeErrorIsThrownWithItsSentence() {
        XCTAssertThrowsError(try Core.unwrap(#"{"error":"wrong passphrase"}"#)) { error in
            XCTAssertEqual(error.localizedDescription, "wrong passphrase")
        }
        XCTAssertEqual(try Core.unwrap(#"{"ok":"{}"}"#), "{}")
    }

    func testARoundNamesWhatItBroughtAndSaysNothingWhenNothingChanged() {
        let none: [String: Any] = ["count": 0, "names": [String]()]
        XCTAssertNil(
            Core.changesLine(["new": none, "changed": none, "gone": none, "reached": 1]),
            "a round that changed nothing claimed it did")
        let said = Core.changesLine([
            "new": ["count": 7, "names": ["photos/a.jpg", "b.txt"]],
            "changed": ["count": 1, "names": ["notes/c.txt"]],
            "gone": none,
        ])
        XCTAssertEqual(said, "7 new: a.jpg, b.txt, … · 1 changed: c.txt")
    }

    /// A machine gone quiet was said on a computer alone.
    func testAMachineGoneQuietIsALineAndNothingIsSaidWhenAllIsWell() {
        XCTAssertEqual(Core.standingLines(["unseen": [[Any]](), "resting": [String](), "unread": 0]), [])
        let quiet: [[Any]] = [["pi", 126_000], ["mac", 260_000]]
        let lines = Core.standingLines(["unseen": quiet, "resting": ["old"], "unread": 3])
        XCTAssertEqual(lines.count, 4, "\(lines)")
        XCTAssertTrue(lines[0].hasPrefix("pi: not seen for 35 h"), lines[0])
        XCTAssertTrue(lines[1].hasPrefix("mac: not seen for 3 days"), lines[1])
        XCTAssertTrue(lines[2].contains(": 3."), lines[2])
        XCTAssertEqual(lines[3], "Resting for over a week: old")
    }

    func testThePassphraseRuleComesFromTheCore() throws {
        let rule = try Core.passphraseRule()
        XCTAssertNotNil(rule["min"] as? Int, "the app would state no minimum: \(rule)")
    }

    func testNoAccountIsOpenedWithNothingRemembered() throws {
        XCTAssertFalse(try Core.openRemembered(), "a phone with nothing kept opened an account")
    }

    func testBothBackgroundGrantsAreDeclared() {
        let declared = Bundle(for: AppDelegate.self)
            .object(forInfoDictionaryKey: "BGTaskSchedulerPermittedIdentifiers") as? [String] ?? []
        XCTAssertEqual(
            Set(declared), [Background.refresh, Background.processing],
            "registering an undeclared identifier ends the app at launch")
    }

    func testABackgroundPassWithNothingRememberedDoesNothing() throws {
        Core.close()
        XCTAssertEqual(try Core.backgroundPass(metadataOnly: true)["ran"] as? Bool, false)
    }

    /// The link of an invitation opens the app, which keeps it for the page to
    /// show; any other link is not kept.
    func testRedTeamOnlyAnInvitationsLinkIsKeptForThePage() throws {
        let declared = Bundle(for: AppDelegate.self).object(forInfoDictionaryKey: "CFBundleURLTypes") as? [[String: Any]]
        XCTAssertEqual(declared?.first?["CFBundleURLSchemes"] as? [String], ["itsanas"], "a tapped link opens nothing")
        defer { Core.invitationIsNew = false }
        for link in ["itsanas://pay#ABC", "https://example.org/#itsanas://join#ABC", ""] {
            XCTAssertFalse(Core.invited(link), link)
        }
        XCTAssertFalse(Core.invitationIsNew)
        XCTAssertTrue(Core.invited("itsanas://join#ABC"))
        XCTAssertTrue(Core.invitationIsNew)
    }

    /// Creating an account on the iPhone asked for words 3, 11 and 19 and
    /// showed the 24 words nowhere.
    func testAccountCreationShowsTheWordsBeforeAskingForThemBack() {
        let phrase = "abandon ability able about above absent absorb abstract"
        let steps = PageViewController.confirming([phrase, "3", "11", "19"])
        XCTAssertEqual(steps.words, phrase, "the words to write down are not shown")
        XCTAssertTrue(steps.question.contains("3, 11, 19"), "the question names other words: \(steps.question)")
    }

    /// The film of a Live Photo keeps the photo's name, or the two are no
    /// longer one item anywhere; an edit goes beside the original, and iOS's own
    /// recipe for undoing it is nobody's file.
    func testAPhotosFilesAreNamedAfterIt() {
        let live = Roll.files([
            (.photo, "IMG_0001.HEIC"), (.pairedVideo, "IMG_0001_paired.MOV"),
            (.adjustmentData, "Adjustments.plist"), (.fullSizePhoto, "FullSizeRender.jpg"),
            (.fullSizePairedVideo, "FullSizeRender.mov"),
        ])
        XCTAssertEqual(
            live.map(\.name),
            ["IMG_0001.HEIC", "IMG_0001.MOV", "IMG_0001-edited.jpg", "IMG_0001-edited.mov"])
        XCTAssertEqual(live.map(\.index), [0, 1, 3, 4], "a name went to another file")
        let raw = Roll.files([(.photo, "IMG_2.JPG"), (.alternatePhoto, "IMG_2.DNG"), (.alternatePhoto, "img_2.jpg")])
        XCTAssertEqual(raw.map(\.name), ["IMG_2.JPG", "IMG_2.DNG", "IMG_2-2.jpg"], "two files with one name: one is lost")
        let film = Roll.files([(.adjustmentData, "IMG_3.HEIC"), (.pairedVideo, "IMG_3.MOV")])
        XCTAssertTrue(film.isEmpty, "a film was taken for the photo it goes with, which could then be erased")
    }

    /// Sabotage: let a photo go once any of its files is proved.
    func testRedTeamAPhotoLeavesOnlyOnceEveryFileOfItIsProved() throws {
        let row: [String: Any] = [
            "id": "A", "modified": 1, "bytes": 2,
            "files": ["IMG_1.HEIC": "Phone/iPhone/1.HEIC", "IMG_1.MOV": "Phone/iPhone/1.MOV"],
        ]
        let photo = try XCTUnwrap(Roll.Ready(row))
        XCTAssertTrue(
            Roll.proved([photo], by: ["Phone/iPhone/1.HEIC"]).isEmpty,
            "the film of a Live Photo that no machine proved was erased with its photo")
        XCTAssertEqual(Roll.proved([photo], by: ["Phone/iPhone/1.HEIC", "Phone/iPhone/1.MOV"]).count, 1)
        XCTAssertNil(Roll.Ready(["id": "B", "modified": 1, "files": [String: String]()]), "a photo sent nowhere could be erased")
    }

    /// A film picked with + was written from the picker's own copy: the app
    /// ended first, and it was nowhere. Sabotage: `done` lets it go whatever
    /// became of it; or `keep` writes no path.
    func testRedTeamAPickedFileWaitsWithItsPathUntilItIsInTheAccount() throws {
        let name = UUID().uuidString + ".txt"
        let picked = FileManager.default.temporaryDirectory.appendingPathComponent(name)
        try Data("a film".utf8).write(to: picked)
        defer { try? FileManager.default.removeItem(at: picked) }
        func taken() -> URL? {
            let all = Shared.take()
            all.filter { $0.lastPathComponent != name }.forEach { Shared.done($0, isIn: false) }
            return all.first { $0.lastPathComponent == name }
        }
        XCTAssertTrue(Shared.keep(picked, as: "trips/2026/" + name))
        let first = try XCTUnwrap(taken(), "a picked file was not kept")
        XCTAssertTrue(Shared.isNew(first))
        XCTAssertNil(taken(), "the same file goes in twice at once")
        Shared.done(first, isIn: false)
        let again = try XCTUnwrap(taken(), "a picked file that did not go in is lost")
        XCTAssertEqual(Shared.path(of: again), "trips/2026/" + name, "it would go in somewhere else")
        XCTAssertFalse(Shared.isNew(again), "days later it would replace what is newer")
        XCTAssertEqual(Shared.beside("a/Notes.txt", taken: ["a/notes.txt", "a/Notes (2).txt"]), "a/Notes (3).txt")
        XCTAssertEqual(Shared.beside("a/b", taken: ["b"]), "a/b")
        Shared.done(again, isIn: true)
        XCTAssertNil(taken(), "a file in the account stays in clear on the iPhone")
        XCTAssertNil(Shared.path(of: again), "and its name too")

        XCTAssertTrue(Shared.keep(picked))
        let shared = try XCTUnwrap(taken())
        XCTAssertNil(Shared.path(of: shared), "a shared file would replace one of the account")
        Shared.done(shared, isIn: true)
    }

    func testNothingIsListedWithNoAccountOpen() {
        Core.close()
        XCTAssertThrowsError(try Core.listAt(""), "a closed account answered a listing")
    }
}
