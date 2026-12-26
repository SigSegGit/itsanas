import XCTest

/// Several files chosen together are handed to another application together:
/// one at a time, a person sharing ten photos did it ten times.
final class SelectTest: E2eCase {
    func testTwoFilesAreSharedTogether() throws {
        try logIn()
        try syncUntilListed("from-computer.txt")
        let select = app.buttons["files-select"]
        try waitFor("the list offers no way to choose several files") { select.exists }
        select.tap()
        let share = app.buttons["files-share"]
        try waitFor("choosing shows nothing to do with what is chosen") { share.exists }
        XCTAssertFalse(share.isEnabled, "nothing is chosen, and it can be shared")
        for name in ["from-computer.txt", "two-versions.txt"] {
            app.cells["file:" + name].tap()
        }
        try waitFor("two files are chosen, and cannot be shared") { share.isEnabled }
        share.tap()
        let sheet = app.otherElements["ActivityListView"]
        try waitFor("the two files were not handed over", seconds: 60) {
            sheet.exists || app.alerts.count > 0
        }
        if app.alerts.count > 0 { try fail("fetching two files was refused") }
        XCTAssertTrue(
            sheet.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS '2'")).count > 0,
            "the sheet does not say it was given two")
    }
}
