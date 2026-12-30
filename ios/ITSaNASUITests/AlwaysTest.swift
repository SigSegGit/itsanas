import XCTest

/// A long press keeps a file always on the iPhone, which its row then says, and
/// the clock in the search field opens the files that came last. Android's
/// AlwaysTest, on the iPhone.
final class AlwaysTest: E2eCase {
    func testAFileIsKeptAlwaysAndIsAmongTheRecentOnes() throws {
        try logIn()
        try syncUntilListed("from-computer.txt")
        let row = app.cells["file:from-computer.txt"]
        try change(row, "Always on this iPhone")
        try waitFor("a file kept always here does not say so", seconds: 60) { said(row).contains("📌") }
        try waitFor("a file kept always here never came", seconds: 60) { row.exists && !said(row).contains("☁︎") }

        let recent = app.buttons["Recent files"]
        try waitFor("the search field has no recent files") { recent.exists }
        recent.tap()
        try waitFor("the recent files never opened") { app.navigationBars["Recent files"].exists }
        try waitFor("a file of the account is not among the recent ones", seconds: 30) { row.exists }
        app.navigationBars["Recent files"].buttons.element(boundBy: 0).tap()
        try waitFor("the recent files never closed") { !app.navigationBars["Recent files"].exists }

        try change(row, "No longer always on this iPhone")
        try waitFor("a file no longer always here still says so", seconds: 60) { row.exists && !said(row).contains("📌") }
    }

    /// A cell's own label may be empty once it carries an identifier.
    private func said(_ row: XCUIElement) -> String {
        row.label + row.staticTexts.allElementsBoundByIndex.map { $0.label }.joined(separator: " ")
    }

    private func change(_ row: XCUIElement, _ words: String) throws {
        row.press(forDuration: 1.2)
        let line = app.buttons[words]
        try waitFor("a long press does not offer: \(words)") { line.exists }
        line.tap()
    }
}
