import XCTest

/// The photo library goes to the account once the person asks for it.
/// `scripts/iphone-e2e.sh` puts a picture of its own in the simulator's library
/// first, and compares what the computer then holds with it, byte for byte.
final class RollTest: E2eCase {
    func testTheLibraryGoesToTheAccountOnceTurnedOn() throws {
        try logIn()
        try openSettings()
        let box = webContaining("Send my photos and films to my account")
        try openSection("Your files", for: box)
        try tapSwitchOnPage(box, "the switch for the photos")
        // iOS's question, whose words changed with its versions.
        let yes = springboard.buttons.matching(
            NSPredicate(format: "label IN %@", ["Allow Full Access", "Allow Access to All Photos"])).firstMatch
        if yes.waitForExistence(timeout: 20) { yes.tap() }
        let said = webContaining(" sent.")
        try waitFor("the settings page never said the photos were sent", seconds: 180) {
            guard said.exists else { return false }
            let numbers = said.label.components(separatedBy: CharacterSet.decimalDigits.inverted).compactMap(Int.init)
            return numbers.count >= 2 && numbers[0] > 0 && numbers[0] == numbers[1]
        }
        back()
        try waitFor("the photos sent are not in the file list") { app.cells["folder:Phone"].exists }
        // Said sent once they are in the account on this phone: the last of
        // them are still on their way to the computer, and the end of the test
        // ends the app.
        Thread.sleep(forTimeInterval: 30)
    }
}
