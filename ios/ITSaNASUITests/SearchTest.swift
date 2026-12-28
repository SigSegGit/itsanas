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
        let words = "COMPUTER from"
        field.typeText(words)
        try waitFor("the file searched for is not alone in the list") {
            app.cells["file:from-computer.txt"].exists && !app.cells["file:two-versions.txt"].exists
        }
        field.typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: words.count))
        try waitFor("the folder did not come back after the search") { app.cells["file:two-versions.txt"].exists }
    }
}
