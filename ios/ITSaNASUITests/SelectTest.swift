import XCTest

/// Several files chosen together are handed to another application together:
/// one at a time, a person sharing ten photos did it ten times.
final class SelectTest: E2eCase {
    /// The folder is made where the order is chosen, and all the files are chosen at once.
    func testAFolderIsMadeAndEveryFileChosen() throws {
        try logIn()
        try syncUntilListed("from-computer.txt")
        app.buttons["files-sort"].tap()
        let new = app.buttons["New folder"]
        try waitFor("there is no way to make a folder") { new.exists }
        new.tap()
        let field = app.alerts.firstMatch.textFields["folder-name"]
        try waitFor("no name is asked for the folder") { field.exists }
        field.typeText("Trip")
        app.alerts.firstMatch.buttons["Create"].tap()
        try waitFor("the folder made is not listed") { app.cells["folder:Trip"].exists }
        app.buttons["files-select"].tap()
        app.buttons["files-select-all"].tap()
        try waitFor("choosing all chose none") { app.cells["file:from-computer.txt"].isSelected }
        XCTAssertFalse(app.cells["folder:Trip"].isSelected, "a folder was chosen with the files")
    }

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
        // Its bar is named `2 Documents`, a moment after the sheet is there.
        let two = NSPredicate(format: "identifier BEGINSWITH '2 '")
        let said = app.navigationBars.matching(two).firstMatch
        XCTAssertTrue(
            said.waitForExistence(timeout: 30),
            "the sheet does not say it was given two: \(app.debugDescription)")
    }
}
