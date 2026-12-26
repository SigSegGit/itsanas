import UIKit

/// Files shared into the app, waiting for the account to be open: each in a
/// folder of its own, two of one name being two files, and there until it is in
/// the account, whatever ends the app before.
enum Shared {
    static let arrived = Notification.Name("fr.ngas.itsanas.shared")

    /// Those being put in now.
    private static var going: Set<URL> = []

    private static var place: URL {
        FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
            .appendingPathComponent("shared", isDirectory: true)
    }

    /// Copy `url` among them; false when it cannot be.
    static func keep(_ url: URL) -> Bool {
        let dir = place.appendingPathComponent(UUID().uuidString, isDirectory: true)
        let files = FileManager.default
        do {
            try files.createDirectory(at: dir, withIntermediateDirectories: true)
            // In clear until it is in the account: no copy of the phone takes it.
            var kept = place
            var values = URLResourceValues()
            values.isExcludedFromBackup = true
            try kept.setResourceValues(values)
            try files.copyItem(at: url, to: dir.appendingPathComponent(url.lastPathComponent))
        } catch {
            try? files.removeItem(at: dir)
            return false
        }
        return true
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
        if isIn { try? FileManager.default.removeItem(at: url.deletingLastPathComponent()) }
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
        guard url.isFileURL else { return false }
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        guard Shared.keep(url) else { return false }
        NotificationCenter.default.post(name: Shared.arrived, object: nil)
        return true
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
        navigation.setViewControllers([AppDelegate.first()], animated: false)
    }
}
