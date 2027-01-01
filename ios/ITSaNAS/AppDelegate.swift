import UIKit

/// Files shared into the app, or picked with +, waiting for the account to be
/// open: each in a folder of its own, two of one name being two files, and there
/// until it is in the account, whatever ends the app before.
enum Shared {
    static let arrived = Notification.Name("fr.ngas.itsanas.shared")

    /// Those being put in now.
    private static var going: Set<URL> = []
    /// The folders of those just picked, not tried yet.
    private static var justPicked: Set<String> = []
    /// One after the other: two of one name are written in the order picked.
    static let queue = DispatchQueue(label: "fr.ngas.itsanas.shared", qos: .userInitiated)

    private static var place: URL {
        FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
            .appendingPathComponent("shared", isDirectory: true)
    }

    /// Copy `url` among them; false when it cannot be. A picked one goes in as
    /// `path`, written beside its folder.
    static func keep(_ url: URL, as path: String? = nil) -> Bool {
        let dir = place.appendingPathComponent(UUID().uuidString, isDirectory: true)
        let files = FileManager.default
        do {
            try files.createDirectory(at: dir, withIntermediateDirectories: true)
            // In clear until it is in the account: no copy of the phone takes it.
            var kept = place
            var values = URLResourceValues()
            values.isExcludedFromBackup = true
            try kept.setResourceValues(values)
            // First: without it, a picked file would go in as a shared one.
            try path?.write(toFile: note(dir), atomically: true, encoding: .utf8)
            try files.copyItem(at: url, to: dir.appendingPathComponent(url.lastPathComponent))
            if path != nil { justPicked.insert(dir.lastPathComponent) }
        } catch {
            try? files.removeItem(at: dir)
            try? files.removeItem(atPath: note(dir))
            return false
        }
        return true
    }

    /// Where the path of the file in `dir` is written.
    private static func note(_ dir: URL) -> String { dir.path + ".path" }

    /// The path `url` was picked for; nil for one another app shared.
    static func path(of url: URL) -> String? {
        try? String(contentsOfFile: note(url.deletingLastPathComponent()), encoding: .utf8)
    }

    /// Whether `url` was picked a moment ago. One that waited since may be older
    /// than what the account has under its path by now.
    static func isNew(_ url: URL) -> Bool {
        justPicked.contains(url.deletingLastPathComponent().lastPathComponent)
    }

    /// `path`, or beside it when `taken` has it.
    static func beside(_ path: String, taken: [String]) -> String {
        let known = Set(taken.map { $0.lowercased() })
        let whole = path as NSString
        let end = whole.pathExtension.isEmpty ? "" : "." + whole.pathExtension
        var free = path
        var number = 2
        while known.contains(free.lowercased()) {
            free = "\(whole.deletingPathExtension) (\(number))\(end)"
            number += 1
        }
        return free
    }

    /// Those no one took yet, now taken: each is told of by `done`.
    static func take() -> [URL] {
        let files = FileManager.default
        let dirs = (try? files.contentsOfDirectory(at: place, includingPropertiesForKeys: nil)) ?? []
        let waiting = dirs.flatMap { dir in
            (try? files.contentsOfDirectory(at: dir, includingPropertiesForKeys: nil)) ?? []
        }
        let free = waiting.filter { !going.contains($0) }
        going.formUnion(free)
        return free
    }

    /// `url` is not to be put in after all.
    static func drop(_ url: URL) { done(url, isIn: true) }

    /// `url` is in the account, and goes; or is not, and waits for the next look.
    static func done(_ url: URL, isIn: Bool) {
        going.remove(url)
        justPicked.remove(url.deletingLastPathComponent().lastPathComponent)
        guard isIn else { return }
        let dir = url.deletingLastPathComponent()
        try? FileManager.default.removeItem(at: dir)
        try? FileManager.default.removeItem(atPath: note(dir))
    }
}

/// iOS 14 is the floor (the first iPhone SE stops at 15), so the app keeps to
/// UIKit and one window, without scenes.
@main
final class AppDelegate: UIResponder, UIApplicationDelegate {
    var window: UIWindow?

    func application(
        _ application: UIApplication,
        didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]? = nil
    ) -> Bool {
        #if DEBUG
        TestLaunch.prepare()
        #endif
        Background.register()
        // In clear, of a share the app ended before the end of.
        try? FileManager.default.removeItem(at: AppDelegate.out)
        Core.keepHere()
        let window = UIWindow(frame: UIScreen.main.bounds)
        window.rootViewController = UINavigationController(rootViewController: AppDelegate.first())
        window.makeKeyAndVisible()
        self.window = window
        return true
    }

    /// A file another app shares or opens in ITSaNAS ("Open in", the share
    /// sheet). Copied now: the address iOS gives may not outlive this call.
    /// The Files screen puts it into the account once the account is open.
    func application(
        _ app: UIApplication, open url: URL, options: [UIApplication.OpenURLOptionsKey: Any] = [:]
    ) -> Bool {
        if url.scheme?.lowercased() == "itsanas" { return AppDelegate.invited(url) }
        guard url.isFileURL else { return false }
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        guard Shared.keep(url) else { return false }
        NotificationCenter.default.post(name: Shared.arrived, object: nil)
        return true
    }

    /// An invitation, from a message or a QR code. Anybody can write one: the
    /// page shows it and asks before anything is done.
    private static func invited(_ url: URL) -> Bool {
        guard Core.invited(url.absoluteString) else { return false }
        (front as? PageViewController)?.showInvitation()
        (front as? FilesViewController)?.showInvitation()
        return true
    }

    /// Where files are written in clear to be handed to another app.
    static let out = FileManager.default.temporaryDirectory.appendingPathComponent("out", isDirectory: true)

    /// Over the screen while the app is not in front: iOS keeps a picture of it
    /// for the list of open apps.
    private var cover: UIView?

    func applicationWillResignActive(_ application: UIApplication) {
        guard cover == nil, let window = window else { return }
        let cover = UIView(frame: window.bounds)
        cover.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        cover.backgroundColor = .systemBackground
        window.addSubview(cover)
        self.cover = cover
    }

    func applicationDidBecomeActive(_ application: UIApplication) {
        cover?.removeFromSuperview()
        cover = nil
    }

    /// The screen the person sees.
    static var front: UIViewController? {
        let app = UIApplication.shared.delegate as? AppDelegate
        return (app?.window?.rootViewController as? UINavigationController)?.topViewController
    }

    /// Create an account, or unlock the one on this phone.
    static func first() -> UIViewController {
        Core.exists() ? UnlockViewController() : PageViewController(mode: "setup")
    }

    /// iOS gives no foreground service: the store closes when the app leaves
    /// the screen, so nothing holds it while the system may end the process.
    /// Off the main thread, in the time iOS grants: closing waits for a round
    /// to end, and iOS ends an app whose main thread waits about 5 s here.
    func applicationDidEnterBackground(_ application: UIApplication) {
        Roll.shared.stop()
        Core.pageStop()
        Background.schedule()
        var grant = UIBackgroundTaskIdentifier.invalid
        grant = application.beginBackgroundTask { application.endBackgroundTask(grant) }
        DispatchQueue.global(qos: .userInitiated).async {
            Core.close()
            DispatchQueue.main.async { application.endBackgroundTask(grant) }
        }
        guard let navigation = window?.rootViewController as? UINavigationController else { return }
        // The 24 words are in one: it stayed over the lock.
        if let shown = navigation.presentedViewController as? UIAlertController {
            shown.dismiss(animated: false)
        }
        navigation.setViewControllers([AppDelegate.first()], animated: false)
    }
}
