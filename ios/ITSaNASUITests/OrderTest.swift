import XCTest

/// A folder is listed in the order asked, and a file says its details. Android's
/// OrderTest, on the iPhone.
final class OrderTest: E2eCase {
    func testAFolderIsPutInTheOrderAskedAndAFileSaysItsDetails() throws {
        try logIn()
        try syncUntilListed("from-computer.txt")
        try syncUntilListed("two-versions.txt")
        let one = app.cells["file:from-computer.txt"]
        let other = app.cells["file:two-versions.txt"]
        try choose("Date")
        try choose("Name")
        try waitFor("the files are not listed by name") { one.frame.minY < other.frame.minY }
        try choose("Name")
        try waitFor("the same order chosen again did not turn the list round") { one.frame.minY > other.frame.minY }
        try choose("Name")

        one.press(forDuration: 1.2)
        let details = app.buttons["Details"]
        try waitFor("a long press does not offer the details") { details.exists }
        details.tap()
        let alert = app.alerts["from-computer.txt"]
        try waitFor("the details do not name the file") { alert.exists }
        XCTAssertTrue(alert.staticTexts.allElementsBoundByIndex.contains { $0.label.contains("Size: ") }, "no size")
        alert.buttons["Close"].tap()
    }

    private func choose(_ words: String) throws {
        let button = app.buttons["files-sort"]
        try waitFor("the list offers no order") { button.exists }
        button.tap()
        let line = app.buttons.matching(NSPredicate(format: "label == %@", words)).firstMatch
        try waitFor("the orders do not offer: \(words)") { line.exists }
        line.tap()
        try waitFor("the order chosen is not said: \(words)") { button.label.contains(words) }
    }
}
