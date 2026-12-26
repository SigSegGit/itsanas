import Network
import Photos
import UIKit

/// The photo library of this iPhone: sent to the account by itself once the
/// person turned it on in Settings, and freed of what other machines proved
/// they hold when they ask.
///
/// Only an app can read the library, and only by writing each photo out, from
/// iCloud when the iPhone kept a small copy alone. So this lists what is there,
/// the core says which photos it wants and where they go
/// (crates/itsanas-cli/src/phone/roll.rs), and this copies them out, a batch at
/// a time, in a folder emptied after each.
final class Roll {
    static let shared = Roll()
    /// Its object is the sentence to show above the files.
    static let moved = Notification.Name("fr.ngas.itsanas.roll")

    /// A batch ends at whichever comes first: a round sends it before more.
    private static let batchPhotos = 32
    private static let batchBytes: Int64 = 256 * 1024 * 1024
    /// Left free on the iPhone, whatever is copied.
    private static let roomKept: Int64 = 1024 * 1024 * 1024
    /// A copy that brings nothing for this long is given up until the next time.
    private static let patience: TimeInterval = 120

    /// One sending or one freeing, told to stop from another thread.
    private final class Pass {
        /// Whether it frees the iPhone, which the page says how far it is of.
        let frees: Bool
        private let lock = NSLock()
        init(frees: Bool) { self.frees = frees }
        private var ended = false
        var stopped: Bool {
            lock.lock()
            defer { lock.unlock() }
            return ended
        }
        func stop() {
            lock.lock()
            ended = true
            lock.unlock()
        }
    }

    /// One at a time: two would copy the same photos.
    private let queue = DispatchQueue(label: "fr.ngas.itsanas.roll", qos: .utility)
    private let lock = NSLock()
    private var current: Pass?

    private struct Stopped: Error {}

    // ------------------------------------------------------------- when it runs

    /// Send what is not in the account yet. Nothing when a pass runs, the
    /// switch is off or iOS allows no photo.
    func start() {
        guard let pass = begin(over: false) else { return }
        queue.async {
            self.awake(true)
            self.send(pass)
            self.awake(false)
            self.end(pass)
        }
    }

    /// The same, for iOS's own time: back when it is done or stopped.
    func sendAndWait() {
        guard let pass = begin(over: false) else { return }
        queue.sync { self.send(pass) }
        end(pass)
    }

    func stop() {
        lock.lock()
        let running = current
        running?.stop()
        lock.unlock()
        // Before the account closes: nothing can be said after, and the page
        // would wait for ever for what no longer runs.
        if running?.frees ?? false { Core.rollSay(["free": ["state": "stopped"]]) }
    }

    /// A pass that may run now; with `over`, in place of the one that does.
    private func begin(over: Bool) -> Pass? {
        lock.lock()
        defer { lock.unlock() }
        if let running = current, !running.stopped {
            guard over else { return nil }
            running.stop()
        }
        let pass = Pass(frees: over)
        current = pass
        return pass
    }

    private func end(_ pass: Pass) {
        lock.lock()
        if current === pass { current = nil }
        lock.unlock()
    }

    /// What the settings page asks: `roll` on or off, `roll-free` of what is
    /// older than so many months, `roll-allow` for iOS's own settings.
    func asked(_ name: String, _ value: String) {
        switch name {
        case "roll" where value == "on":
            PHPhotoLibrary.requestAuthorization(for: .readWrite) { _ in
                self.sayAccess()
                self.start()
            }
        case "roll": stop()
        case "roll-free":
            guard let pass = begin(over: true) else { return }
            PHPhotoLibrary.requestAuthorization(for: .readWrite) { _ in
                self.sayAccess()
                self.queue.async {
                    self.awake(true, onBattery: true)
                    self.free(pass, months: Int(value) ?? 12)
                    self.awake(false)
                    self.end(pass)
                    self.start()
                }
            }
        case "roll-allow":
            if let settings = URL(string: UIApplication.openSettingsURLString) {
                UIApplication.shared.open(settings)
            }
        default: break
        }
    }

    /// On a charger the screen stays on, or iOS ends the pass a minute in; and
    /// for what the person asked and waits for, `onBattery` as well.
    private func awake(_ on: Bool, onBattery: Bool = false) {
        DispatchQueue.main.async {
            UIDevice.current.isBatteryMonitoringEnabled = true
            let state = UIDevice.current.batteryState
            let charging = state == .charging || state == .full
            UIApplication.shared.isIdleTimerDisabled = on && (charging || onBattery)
        }
    }

    // ------------------------------------------------------------- the library

    /// Whether iOS lets any photo be read; the page says how many.
    @discardableResult
    private func sayAccess() -> Bool {
        let access: String
        switch PHPhotoLibrary.authorizationStatus(for: .readWrite) {
        case .authorized: access = "all"
        case .limited: access = "some"
        case .notDetermined: access = "unasked"
        default: access = "none"
        }
        Core.rollSay(["access": access])
        return access == "all" || access == "some"
    }

    /// The person's own photos and films, every one of a burst among them.
    private func library() -> [PHAsset] {
        let options = PHFetchOptions()
        options.includeAssetSourceTypes = .typeUserLibrary
        options.includeAllBurstAssets = true
        var all: [PHAsset] = []
        PHAsset.fetchAssets(with: options).enumerateObjects { asset, _, _ in
            if asset.mediaType == .image || asset.mediaType == .video { all.append(asset) }
        }
        return all
    }

    private static func created(_ asset: PHAsset) -> Int64 {
        Int64(max(0, asset.creationDate?.timeIntervalSince1970 ?? 0))
    }

    private static func modified(_ asset: PHAsset) -> Int64 {
        let date = asset.modificationDate ?? asset.creationDate
        return Int64(max(0, (date?.timeIntervalSince1970 ?? 0) * 1000))
    }

    /// A row of the listing, as phone/roll.rs reads it.
    private static func row(_ asset: PHAsset) -> [Any] {
        [asset.localIdentifier, modified(asset), created(asset), asset.mediaType == .video ? 1 : 0]
    }

    private static func assets(_ ids: [String]) -> [String: PHAsset] {
        let options = PHFetchOptions()
        options.includeAllBurstAssets = true
        var found: [String: PHAsset] = [:]
        PHAsset.fetchAssets(withLocalIdentifiers: ids, options: options).enumerateObjects { asset, _, _ in
            found[asset.localIdentifier] = asset
        }
        return found
    }

    /// Which resources of a photo are its files, and what each is called: the
    /// original by its own name, the film of a Live Photo by the photo's, so
    /// that the two stay together, and an edited version beside the original.
    /// What iOS keeps to undo an edit is no file of a person's. None when the
    /// photo itself is not there: its film alone is not that photo.
    static func files(_ resources: [(type: PHAssetResourceType, name: String)]) -> [(index: Int, name: String)] {
        guard let main = resources.first(where: { [.photo, .video].contains($0.type) }) else { return [] }
        let stem = (main.name as NSString).deletingPathExtension
        var taken: Set<String> = []
        var files: [(index: Int, name: String)] = []
        for (index, resource) in resources.enumerated() {
            let ending = (resource.name as NSString).pathExtension
            var name: String
            switch resource.type {
            case .photo, .video, .alternatePhoto, .audio: name = resource.name
            case .pairedVideo: name = stem + "." + (ending.isEmpty ? "MOV" : ending)
            case .fullSizePhoto, .fullSizeVideo, .fullSizePairedVideo:
                name = stem + "-edited" + (ending.isEmpty ? "" : "." + ending)
            default: continue
            }
            var number = 1
            while !taken.insert(name.lowercased()).inserted {
                number += 1
                let whole = name as NSString
                let end = whole.pathExtension.isEmpty ? "" : "." + whole.pathExtension
                name = "\(stem)-\(number)\(end)"
            }
            files.append((index, name))
        }
        return files
    }

    /// The files of `asset` as resources to copy.
    private static func resources(_ asset: PHAsset) -> [(name: String, resource: PHAssetResource)] {
        let all = PHAssetResource.assetResources(for: asset)
        return files(all.map { ($0.type, $0.originalFilename) }).map { ($0.name, all[$0.index]) }
    }

    /// Write `resource` out to `url`, from iCloud when it is only there, and
    /// say how long it is. A stop, or nothing arriving, ends it.
    private func copy(_ resource: PHAssetResource, to url: URL, _ pass: Pass) throws -> Int64 {
        guard FileManager.default.createFile(atPath: url.path, contents: nil) else {
            throw CoreError(message: "no room for a copy")
        }
        let file = try FileHandle(forWritingTo: url)
        defer { try? file.close() }
        let options = PHAssetResourceRequestOptions()
        options.isNetworkAccessAllowed = true
        let copying = Copying(to: file)
        let request = PHAssetResourceManager.default().requestData(for: resource, options: options) { data in
            copying.take(data)
        } completionHandler: { error in
            copying.finish(error)
        }
        while copying.done.wait(timeout: .now() + 0.5) == .timedOut {
            guard pass.stopped || copying.isStuck(Roll.patience) else { continue }
            PHAssetResourceManager.default().cancelDataRequest(request)
            // Until the handlers are over: they write to a file closed below.
            _ = copying.done.wait(timeout: .now() + 10)
            copying.finish(Stopped())
            break
        }
        return try copying.outcome()
    }

    /// What arrives of one copy, from the library's own threads.
    private final class Copying {
        let done = DispatchSemaphore(value: 0)
        private let lock = NSLock()
        private let file: FileHandle
        private var bytes: Int64 = 0
        private var last = Date()
        private var failure: Error?

        init(to file: FileHandle) { self.file = file }

        func take(_ data: Data) {
            lock.lock()
            defer { lock.unlock() }
            guard failure == nil else { return }
            do { try file.write(contentsOf: data) } catch { failure = error }
            bytes += Int64(data.count)
            last = Date()
        }

        func finish(_ error: Error?) {
            lock.lock()
            failure = failure ?? error
            lock.unlock()
            done.signal()
        }

        func isStuck(_ patience: TimeInterval) -> Bool {
            lock.lock()
            defer { lock.unlock() }
            return failure != nil || Date().timeIntervalSince(last) > patience
        }

        func outcome() throws -> Int64 {
            lock.lock()
            defer { lock.unlock() }
            if let failure = failure { throw failure }
            return bytes
        }
    }

    /// A small picture the other machines can show at once: few of them read
    /// HEIC, and a film gives them nothing.
    private static func small(_ asset: PHAsset, edited: Bool, to url: URL) -> Bool {
        let options = PHImageRequestOptions()
        options.isSynchronous = true
        options.deliveryMode = .highQualityFormat
        options.resizeMode = .fast
        options.isNetworkAccessAllowed = true
        options.version = edited ? .current : .unadjusted
        var picture: UIImage?
        PHImageManager.default().requestImage(
            for: asset, targetSize: CGSize(width: 480, height: 480), contentMode: .aspectFit, options: options
        ) { image, _ in picture = image }
        // As large as the core keeps (phone/thumbs.rs).
        for quality in [0.75, 0.5, 0.3] {
            guard let data = picture?.jpegData(compressionQuality: CGFloat(quality)) else { return false }
            if data.count <= 64 * 1024 { return (try? data.write(to: url)) != nil }
        }
        return false
    }

    // ----------------------------------------------------------------- sending

    /// Why nothing goes for now, or nil.
    private func waits() -> String? {
        if isMetered() { return "wifi" }
        return Roll.hasRoom() ? nil : "room"
    }

    private func isMetered() -> Bool {
        let known = DispatchSemaphore(value: 0)
        var metered = true
        Background.onNetworkKnown { expensive in
            metered = expensive
            known.signal()
        }
        _ = known.wait(timeout: .now() + 5)
        return metered
    }

    private static func hasRoom() -> Bool {
        let home = URL(fileURLWithPath: NSHomeDirectory())
        let known = try? home.resourceValues(forKeys: [.volumeAvailableCapacityForImportantUsageKey])
        return known?.volumeAvailableCapacityForImportantUsage ?? 0 > roomKept
    }

    /// An empty folder for the copies of one batch; those of a pass iOS ended
    /// are erased first.
    private static func emptied() throws -> URL {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("roll", isDirectory: true)
        try? FileManager.default.removeItem(at: folder)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        return folder
    }

    private func send(_ pass: Pass) {
        do {
            guard try Core.rollState()["on"] as? Bool ?? false, sayAccess() else { return }
            let listing = library().map(Roll.row)
            var tried: Set<String> = []
            var unread = 0
            var (waited, sentSome) = (false, false)
            defer { _ = try? FileManager.default.removeItem(at: Roll.emptied()) }
            while !pass.stopped {
                let why = waits()
                Core.rollSay(["waits": why ?? "", "unread": unread])
                let answer = try Core.rollWanted(listing)
                tell(answer, evenDone: sentSome)
                guard why == nil, answer["on"] as? Bool ?? false else { return }
                if answer["held"] as? Bool ?? false {
                    // Once: with no other machine up, nothing changes by asking.
                    guard !waited else { return }
                    waited = true
                    _ = try? Core.sync()
                    continue
                }
                waited = false
                let next = (answer["wanted"] as? [String] ?? []).filter { !tried.contains($0) }
                if next.isEmpty { return }
                let batch = try self.batch(next, pass, &tried, &unread)
                if pass.stopped { return }
                if batch.isEmpty { continue }
                let taken = try Core.rollImport(batch)
                sentSome = sentSome || taken["imported"] as? Int ?? 0 > 0
                if taken["full"] as? Bool ?? false { return }
                _ = try? Core.sync()
            }
        } catch {
            NSLog("ITSaNAS photos: %@", error.localizedDescription)
        }
    }

    /// The first photos of `wanted`, copied out. Each is tried once a pass: one
    /// that iCloud does not give, or the account refuses, would come back first
    /// every time.
    private func batch(
        _ wanted: [String], _ pass: Pass, _ tried: inout Set<String>, _ unread: inout Int
    ) throws -> [[String: Any]] {
        let folder = try Roll.emptied()
        let ids = Array(wanted.prefix(Roll.batchPhotos))
        let assets = Roll.assets(ids)
        var batch: [[String: Any]] = []
        var bytes: Int64 = 0
        for (number, id) in ids.enumerated() {
            if pass.stopped || bytes >= Roll.batchBytes || !Roll.hasRoom() { break }
            tried.insert(id)
            guard let asset = assets[id] else { continue }
            do {
                let files = try autoreleasepool { try copyOut(asset, number, folder, pass, &bytes) }
                let created = asset.creationDate ?? Date()
                batch.append([
                    "id": id, "modified": Roll.modified(asset), "created": Roll.created(asset),
                    "clock": Roll.created(asset) + Int64(TimeZone.current.secondsFromGMT(for: created)),
                    "files": files,
                ])
            } catch {
                if !pass.stopped { unread += 1 }
            }
        }
        return batch
    }

    private func copyOut(
        _ asset: PHAsset, _ number: Int, _ folder: URL, _ pass: Pass, _ bytes: inout Int64
    ) throws -> [[String: Any]] {
        var files: [[String: Any]] = []
        for (at, file) in Roll.resources(asset).enumerated() {
            let source = folder.appendingPathComponent("\(number)-\(at)")
            bytes += try copy(file.resource, to: source, pass)
            var entry: [String: Any] = ["name": file.name, "source": source.path]
            if ![.pairedVideo, .fullSizePairedVideo].contains(file.resource.type) {
                let edited = [.fullSizePhoto, .fullSizeVideo].contains(file.resource.type)
                let small = folder.appendingPathComponent("\(number)-\(at)-small")
                if Roll.small(asset, edited: edited, to: small) { entry["small"] = small.path }
            }
            files.append(entry)
        }
        if files.isEmpty { throw CoreError(message: "the photo has no file") }
        return files
    }

    /// The Files screen's line, while something is left to send, and once when
    /// a pass has sent the last of it.
    private func tell(_ answer: [String: Any], evenDone: Bool) {
        guard let state = try? Core.rollState(), let total = state["total"] as? Int,
              let sent = state["sent"] as? Int, sent < total || evenDone, answer["on"] as? Bool ?? false
        else { return }
        let line = String(format: NSLocalizedString("Photos: %d of %d sent", comment: ""), sent, total)
        DispatchQueue.main.async { NotificationCenter.default.post(name: Roll.moved, object: line) }
    }

    // ----------------------------------------------------------------- freeing

    /// A photo the core says could leave: the account's path of each file.
    struct Ready {
        let id: String
        let modified: Int64
        let bytes: Int64
        let files: [String: String]

        init?(_ row: [String: Any]) {
            guard let id = row["id"] as? String, let modified = (row["modified"] as? NSNumber)?.int64Value,
                  let files = row["files"] as? [String: String], !files.isEmpty
            else { return nil }
            self.id = id
            self.modified = modified
            self.bytes = (row["bytes"] as? NSNumber)?.int64Value ?? 0
            self.files = files
        }
    }

    /// Those of `read` that may be erased: every file of the photo was proved.
    static func proved(_ read: [Ready], by paths: Set<String>) -> [Ready] {
        read.filter { photo in photo.files.values.allSatisfy(paths.contains) }
    }

    /// Erase from the library what was taken more than `months` ago and that
    /// two other machines prove, now, to hold whole. iOS asks the person once.
    private func free(_ pass: Pass, months: Int) {
        // Once stopped, `stop` has said so, and nothing is to be said over it.
        let say = { (said: [String: Any]) in if !pass.stopped { Core.rollSay(["free": said]) } }
        do {
            guard sayAccess() else { return say(["state": "stopped"]) }
            // The originals of an iPhone short of room come from iCloud.
            if isMetered() { return say(["state": "wifi"]) }
            say(["state": "reading", "done": 0, "of": 0])
            // What was deleted from the account on another machine is not to be
            // taken for a copy.
            _ = try Core.sync()
            let before = months == 0
                ? Date().addingTimeInterval(86_400)
                : Calendar.current.date(byAdding: .month, value: -months, to: Date()) ?? .distantPast
            // Not a burst: iOS may erase the rest of it with one of its photos.
            let listing = library().filter { $0.burstIdentifier == nil }.map(Roll.row)
            let answer = try Core.rollFree(before: before, listing)
            let ready = (answer["photos"] as? [[String: Any]] ?? []).compactMap(Ready.init)
            let sure = try prove(ready, pass) { say(["state": "reading", "done": $0, "of": ready.count]) }
            var said: [String: Any] = [
                "state": "done", "freed": 0, "bytes": 0, "kept": ready.count - sure.count,
                "waiting": answer["waiting"] as? Int ?? 0,
                "more": max(0, (answer["ready"] as? Int ?? 0) - ready.count),
            ]
            // As it is now: a photo edited since it was read stays.
            let assets = Roll.assets(sure.map(\.id))
            let gone = sure.filter { photo in assets[photo.id].map(Roll.modified) == photo.modified }
            if pass.stopped { return }
            if !gone.isEmpty {
                let erased = gone.compactMap { assets[$0.id] }
                do {
                    try PHPhotoLibrary.shared().performChangesAndWait {
                        PHAssetChangeRequest.deleteAssets(erased as NSArray)
                    }
                    try? Core.offloadDone(gone.flatMap { Array($0.files.values) })
                    said["freed"] = gone.count
                    said["bytes"] = gone.reduce(0) { $0 + $1.bytes }
                } catch {
                    // The person said no, or iOS did: nothing left the library.
                    said["refused"] = true
                }
            }
            say(said)
        } catch {
            say(["state": "failed", "why": error.localizedDescription])
        }
    }

    /// Read each photo of `ready` again, whole, and ask the other machines about
    /// it, a batch at a time: nothing recorded counts.
    private func prove(_ ready: [Ready], _ pass: Pass, _ far: (Int) -> Void) throws -> [Ready] {
        defer { _ = try? FileManager.default.removeItem(at: Roll.emptied()) }
        var sure: [Ready] = []
        var rest = ready[...]
        while !rest.isEmpty, !pass.stopped, !isMetered() {
            let assets = Roll.assets(rest.prefix(Roll.batchPhotos).map(\.id))
            let folder = try Roll.emptied()
            var read: [Ready] = []
            var bytes: Int64 = 0
            for photo in rest.prefix(Roll.batchPhotos) where bytes < Roll.batchBytes && !pass.stopped {
                rest.removeFirst()
                guard let asset = assets[photo.id], Roll.modified(asset) == photo.modified else { continue }
                let files = Roll.resources(asset)
                guard Set(files.map(\.name)) == Set(photo.files.keys) else { continue }
                let whole: Void? = try? files.forEach { file in
                    guard let path = photo.files[file.name] else { throw Stopped() }
                    let source = folder.appendingPathComponent("original")
                    bytes += try copy(file.resource, to: source, pass)
                    try Core.offloadRead(path, from: source.path)
                }
                if whole != nil { read.append(photo) }
            }
            if !read.isEmpty { sure += Roll.proved(read, by: try Core.offloadProve()) }
            far(ready.count - rest.count)
        }
        return sure
    }
}
