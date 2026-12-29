import XCTest

/// A file is found by a word of its name in the whole account, as on a
/// computer and on Android; the folder comes back once the search is over.
final class SearchTest: E2eCase {
    func testAFileIsFoundByAWordOfItsName() throws {
        try logIn()
        try syncUntilListed("from-computer.txt")
        let field = app.searchFields.firstMatch
        try waitFor("the Files screen has no search") { field.exists }
        field.tap()
        // iOS shows how to slide over the keys once, over the keyboard.
        let lesson = app.buttons["Continue"]
        Thread.sleep(forTimeInterval: 1)
        if lesson.exists { lesson.tap() }
        let words = "COMPUTER from"
        field.typeText(words)
        try waitFor("the file searched for is not alone in the list") {
            app.cells["file:from-computer.txt"].exists && !app.cells["file:two-versions.txt"].exists
        }
        // What a file just found is asked is shown over the search, not after it.
        app.cells["file:from-computer.txt"].swipeLeft()
        let rename = app.buttons["Rename"]
        try waitFor("a file found offers no Rename") { rename.exists }
        rename.tap()
        let asked = app.alerts.firstMatch
        try waitFor("Rename on a file found asked nothing") { asked.textFields["rename-name"].exists }
        asked.buttons["Cancel"].tap()
        try waitFor("Rename did not close") { !asked.exists }
        // Past the words, or the deletes begin in the middle of them.
        field.coordinate(withNormalizedOffset: CGVector(dx: 0.8, dy: 0.5)).tap()
        field.typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: words.count))
        try waitFor("the folder did not come back after the search") { app.cells["file:two-versions.txt"].exists }
    }
}
