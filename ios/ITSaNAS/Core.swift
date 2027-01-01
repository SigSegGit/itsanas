import Foundation
import LocalAuthentication
import Security

/// A fault the core reported: the sentence the command line prints for it.
struct CoreError: LocalizedError {
    let message: String
    var errorDescription: String? { message }
}

/// The only Swift that calls the C functions. Every answer is an envelope,
/// `{"ok": "<answer>"}` or `{"error": "<sentence>"}`, freed here once.
enum Core {
    /// Where the account lives: the app's own Application Support folder,
    /// which iOS backs up with the phone unless told otherwise ([keepHere]).
    static var home: String {
        let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        return base.appendingPathComponent("itsanas", isDirectory: true).path
    }

    /// The account's keys go in no backup of the phone: from one, its passphrase
    /// could be tried at leisure, and a second phone made from it would be the
    /// same machine twice. Said at each launch, as a logout makes the folder anew.
    static func keepHere() {
        var folder = URL(fileURLWithPath: home, isDirectory: true)
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try? folder.setResourceValues(values)
    }

    /// Unwrap an envelope into the answer text, or throw its sentence.
    static func take(_ answer: UnsafeMutablePointer<CChar>?) throws -> String {
        guard let answer = answer else { throw CoreError(message: "the core gave no answer") }
        defer { itsanas_free(answer) }
        return try unwrap(String(cString: answer))
    }

    static func unwrap(_ text: String) throws -> String {
        guard let data = text.data(using: .utf8),
              let envelope = try? JSONSerialization.jsonObject(with: data) as? [String: Any]
        else { throw CoreError(message: "the core wrote an unreadable answer") }
        if let error = envelope["error"] as? String { throw CoreError(message: error) }
        guard let ok = envelope["ok"] as? String else {
            throw CoreError(message: "the core wrote an unreadable answer")
        }
        return ok
    }

    /// The answer, read as a JSON object.
    static func object(_ answer: UnsafeMutablePointer<CChar>?) throws -> [String: Any] {
        let text = try take(answer)
        guard let data = text.data(using: .utf8),
              let object = try JSONSerialization.jsonObject(with: data) as? [String: Any]
        else { throw CoreError(message: "the core wrote an unreadable answer") }
        return object
    }

    static func exists() -> Bool { itsanas_exists(home) }

    /// Debug builds only, for the UI tests: every node is pinned to their
    /// coordinator. A release build refuses it.
    static func useCoordinatorForTests(_ address: String, device: String) throws {
        _ = try take(itsanas_use_coordinator_for_tests(address, device))
    }
    static func open(passphrase: String) throws { _ = try take(itsanas_open(home, passphrase)) }
    /// Whether the Keychain's passphrase opened the account.
    static func openRemembered() throws -> Bool {
        try object(itsanas_open_remembered(home))["opened"] as? Bool ?? false
    }

    /// Whether this screen must have a finger before it opens the account.
    static var fingerNeeded: Bool { itsanas_finger_needed() }

    static func close() { _ = try? take(itsanas_close()) }
    static func listAt(_ folder: String) throws -> [String: Any] { try object(itsanas_list_at(folder)) }
    /// The files that every word of `asked` names, the account listed `again`.
    static func find(_ asked: String, again: Bool) throws -> [String: Any] { try object(itsanas_find(asked, again)) }
    static func findOver() { itsanas_find_over() }
    /// What was typed in a search that opens hidden private folders:
    /// `private`, `found` and `wait`. It tries a password, which takes a moment.
    static func privateLook(_ typed: String) throws -> [String: Any] { try object(itsanas_private_look(typed)) }
    /// Whether the search opens hidden folders; it is for files again when `files`.
    static func privateSearch(files: Bool = false) throws -> Bool {
        try object(itsanas_private_search(files))["private"] as? Bool ?? false
    }
    /// Files for the page of the private folders to move in.
    static func privateChoose(_ paths: [String]) throws { _ = try take(itsanas_private_choose(json(paths))) }
    /// What accounts share (crates/itsanas-cli/src/phone/sharing.rs).
    static func shared(_ asked: [String: Any]) throws -> [String: Any] { try object(itsanas_shared(json(asked))) }
    static func get(_ path: String, to destination: String) throws { _ = try take(itsanas_get(path, destination)) }
    static func put(_ path: String, from source: String) throws { _ = try take(itsanas_put(path, source)) }
    /// At the top of the account, under a name no file has.
    static func putBeside(_ name: String, from source: String) throws { _ = try take(itsanas_put_beside(name, source)) }
    /// Let this phone's copy go once other machines prove they hold it:
    /// `freed`, and the sentence to show.
    static func release(_ path: String) throws -> [String: Any] { try object(itsanas_release(path)) }
    /// Have a file or a folder always on this iPhone, or, not `on`, no longer.
    static func always(_ path: String, on: Bool) throws { _ = try take(itsanas_always(path, on)) }
    /// The files that came or changed last, the newest first: the rows of the
    /// other lists, with `at` and `by`.
    static func recent() throws -> [String: Any] { try object(itsanas_recent()) }
    static func sync() throws -> [String: Any] { try object(itsanas_sync(false)) }

    /// A new name, or a folder with a slash, on every machine.
    static func rename(_ from: String, to: String) throws { _ = try take(itsanas_rename(from, to)) }
    /// Every version the account knows, newest first: `modified`, `size`,
    /// `current`, `here`, `mine`, `id`.
    static func versions(_ path: String) throws -> [[String: Any]] {
        try object(itsanas_versions(path))["versions"] as? [[String: Any]] ?? []
    }
    /// The version named `id` (its `id` in `versions`) becomes the file
    /// again, everywhere: a name, not a row, so an edit arriving meanwhile
    /// does not change which one.
    static func bringBack(_ path: String, id: String) throws {
        _ = try take(itsanas_bring_back(path, id))
    }

    /// What a round says, one that met no machine of the account included.
    static func roundLine(_ answer: [String: Any]) -> String? {
        changesLine(answer) ?? ((answer["reached"] as? Int) == 0
            ? NSLocalizedString("None of your machines answered. What is on this iPhone goes to them as soon as one does.", comment: "")
            : nil)
    }

    /// What a round brought, named: "2 new: a, b · 1 changed: c", or nil
    /// when nothing changed. Android's `changesLine`, from the same answer.
    static func changesLine(_ answer: [String: Any]) -> String? {
        let kinds = [("new", "%d new"), ("changed", "%d changed"), ("gone", "%d removed")]
        let parts = kinds.compactMap { key, label -> String? in
            guard let part = answer[key] as? [String: Any],
                  let count = part["count"] as? Int, count > 0
            else { return nil }
            let names = (part["names"] as? [String] ?? []).map { ($0 as NSString).lastPathComponent }
            let more = count > names.count ? ", …" : ""
            return String(format: NSLocalizedString(label, comment: ""), count)
                + ": " + names.joined(separator: ", ") + more
        }
        return parts.isEmpty ? nil : parts.joined(separator: " · ")
    }

    /// The account's machines that went quiet, those resting, and what of its
    /// history is still to come: Android's lines, from the same `status`.
    static func standingLines(_ status: [String: Any]) -> [String] {
        var lines = (status["unseen"] as? [[Any]] ?? []).compactMap { row -> String? in
            guard row.count == 2, let name = row[0] as? String, let seconds = row[1] as? Int else { return nil }
            let isHours = seconds < 48 * 3600
            let line = isHours
                ? NSLocalizedString("%@: not seen for %d h. Its files since then are on that machine alone. Is it on, and online?", comment: "")
                : NSLocalizedString("%@: not seen for %d days. Its files since then are on that machine alone. Is it on, and online?", comment: "")
            return String(format: line, name, isHours ? seconds / 3600 : seconds / 86400)
        }
        if let unread = status["unread"] as? Int, unread > 0 {
            let line = NSLocalizedString("Parts of the account's history still to come: %d. Some files may be missing here until then.", comment: "")
            lines.append(String(format: line, unread))
        }
        if let resting = status["resting"] as? [String], !resting.isEmpty {
            let line = NSLocalizedString("Resting for over a week: %@", comment: "")
            lines.append(String(format: line, resting.joined(separator: ", ")))
        }
        return lines
    }
    static func status() throws -> [String: Any] { try object(itsanas_status()) }
    static func backgroundPass(metadataOnly: Bool) throws -> [String: Any] {
        try object(itsanas_background_pass(home, metadataOnly))
    }

    // The photo library (Roll.swift; crates/itsanas-cli/src/phone/roll.rs).

    private static func json(_ value: Any) throws -> String {
        String(decoding: try JSONSerialization.data(withJSONObject: value), as: UTF8.self)
    }
    static func rollWanted(_ photos: [[Any]]) throws -> [String: Any] {
        try object(itsanas_roll_wanted(json(["photos": photos])))
    }
    static func rollImport(_ batch: [[String: Any]]) throws -> [String: Any] {
        try object(itsanas_roll_import(json(batch)))
    }
    static func rollSay(_ said: [String: Any]) { _ = try? take(itsanas_roll_say(json(said))) }
    static func rollState() throws -> [String: Any] { try object(itsanas_roll_state()) }
    static func rollFree(before: Date, _ photos: [[Any]]) throws -> [String: Any] {
        let seconds = UInt64(max(0, before.timeIntervalSince1970))
        return try object(itsanas_roll_free(seconds, json(["photos": photos])))
    }
    static func offloadRead(_ path: String, from source: String) throws {
        _ = try take(itsanas_offload_read(path, source))
    }
    /// The paths two other machines just proved they hold whole.
    static func offloadProve() throws -> Set<String> {
        Set(try object(itsanas_offload_prove())["proved"] as? [String] ?? [])
    }
    static func offloadDone(_ paths: [String]) throws { _ = try take(itsanas_offload_done(json(paths))) }

    static func passphraseRule() throws -> [String: Any] { try object(itsanas_passphrase_rule()) }

    /// Whether this iPhone has a finger or a face enrolled to unlock with.
    static var biometricAvailable: Bool {
        LAContext().canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: nil)
    }

    /// Whether the fingers enrolled now are those Touch ID was turned on with.
    static func fingerMatches(_ state: String) -> Bool { itsanas_finger_matches(state) }

    /// Whether the item the core sealed to the fingers when Touch ID was turned
    /// on is still readable: iOS deletes it itself when a finger is added, where
    /// the fingers' state may not change (the simulator keeps it). Read with the
    /// context the finger was just asked through, so no second sheet appears.
    static func fingersUnchanged(_ context: LAContext) -> OSStatus {
        context.interactionNotAllowed = true
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: "fr.ngas.itsanas",
            kSecAttrAccount as String: "fingers",
            kSecReturnData as String: true,
            kSecUseAuthenticationContext as String: context,
        ]
        var found: CFTypeRef?
        return SecItemCopyMatching(query as CFDictionary, &found)
    }

    /// Delete as this phone's rules say (Settings, Trash): the days are the
    /// rules' too, so the count passed is not used.
    /// Every file below `folder`, as `trashPut` for each.
    static func trashPutFolder(_ folder: String) throws { _ = try take(itsanas_trash_put_folder(folder)) }
    /// All of `paths` into `folder`, the top of the account when it is empty; or none, and why.
    static func move(_ paths: [String], into folder: String) throws {
        _ = try take(itsanas_move_into(json(paths), folder))
    }
    static func trashPut(_ path: String) throws { _ = try take(itsanas_trash_put(path, 0)) }
    static func newFolder(_ path: String) throws { _ = try take(itsanas_new_folder(path)) }
    static func trashList() throws -> [String: Any] { try object(itsanas_trash_list()) }
    static func trashRestore(_ path: String) throws { _ = try take(itsanas_trash_restore(home, path)) }
    static func trashDelete(_ path: String) throws { _ = try take(itsanas_trash_delete(path)) }

    static func pageStart(mode: String) throws -> URL {
        try FileManager.default.createDirectory(atPath: home, withIntermediateDirectories: true)
        keepHere()
        let text = try take(itsanas_page_start(home, mode, biometricAvailable))
        guard let url = URL(string: text) else { throw CoreError(message: "the page gave no address") }
        return url
    }

    /// The app was opened with an invitation's link, not shown yet.
    static var invitationIsNew = false

    /// Keep the link of an invitation for the page to show; false for another.
    static func invited(_ link: String) -> Bool {
        guard itsanas_invited(link) else { return false }
        invitationIsNew = true
        return true
    }

    static func pageStop() { _ = try? take(itsanas_page_stop()) }

    /// The next question or news from the page, or nil.
    static func nextRequest() -> [String: Any]? {
        guard let request = try? object(itsanas_next_request()), request["id"] != nil else { return nil }
        return request
    }

    /// Answer question `id`; nil for Back.
    static func reply(_ id: UInt64, _ text: String?) {
        if let text = text {
            _ = try? take(itsanas_reply(id, text))
        } else {
            _ = try? take(itsanas_reply(id, nil))
        }
    }
}
