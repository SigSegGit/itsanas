import UIKit
import WebKit

/// The shared page (account creation, then Settings), served by the core on
/// 127.0.0.1 and shown in a web view, as the Android app does. Its secrets
/// are never typed in the page: the engine asks for them, and this screen
/// answers from a native alert.
final class PageViewController: UIViewController, WKUIDelegate {
    private let mode: String
    /// The private folders in the place of Settings: `""` for all, or the id of one.
    private let folder: String?
    private let web = WKWebView(frame: .zero, configuration: WKWebViewConfiguration())
    private var poll: Timer?
    private var asking = false

    init(mode: String, folder: String? = nil) {
        self.mode = mode
        self.folder = folder
        super.init(nibName: nil, bundle: nil)
    }

    required init?(coder: NSCoder) { fatalError("not from a storyboard") }

    override func loadView() { view = web }

    override func viewDidLoad() {
        super.viewDidLoad()
        title = "ITSaNAS"
        web.accessibilityIdentifier = "page"
        // Without a delegate a web view answers every window.confirm with
        // false, unseen: Sign out and every "are you sure" of the page did
        // nothing on an iPhone.
        web.uiDelegate = self
        do {
            web.load(URLRequest(url: PageViewController.address(try Core.pageStart(mode: mode), folder)))
        } catch {
            say(error.localizedDescription)
        }
        poll = Timer.scheduledTimer(withTimeInterval: 0.25, repeats: true) { [weak self] _ in self?.look() }
    }

    /// Where the page served at `page` shows the private folders, or `page`.
    static func address(_ page: URL, _ folder: String?) -> URL {
        guard let folder = folder else { return page }
        let there = page.absoluteString.replacingOccurrences(of: "/#", with: "/private#")
        return URL(string: folder.isEmpty ? there : there + "&folder=" + folder) ?? page
    }

    /// The page as it was opened did not know of the invitation that just came:
    /// it reads it anew. The app was left since, so nothing was typed in it.
    func showInvitation() {
        Core.invitationIsNew = false
        web.reload()
    }

    override func viewDidDisappear(_ animated: Bool) {
        super.viewDidDisappear(animated)
        if isMovingFromParent {
            poll?.invalidate()
            Core.pageStop()
        }
    }

    /// One question at a time: the engine waits for each answer.
    private func look() {
        guard !asking, let request = Core.nextRequest() else { return }
        let id = (request["id"] as? NSNumber)?.uint64Value ?? 0
        let kind = request["kind"] as? String ?? ""
        let args = request["args"] as? [String] ?? []
        switch kind {
        case "event": event(args)
        case "askNewPassphrase": ask(id, NSLocalizedString("Choose a passphrase", comment: ""), nil, secure: true)
        case "askPassphrase" where args.first?.hasPrefix("private:") == true:
            let (title, detail) = PageViewController.folderPassword(args.first ?? "")
            ask(id, title, detail, secure: true)
        case "askPassphrase": ask(id, NSLocalizedString("Passphrase", comment: ""), args.first, secure: true)
        case "askRecoveryPhrase": ask(id, NSLocalizedString("Your 24 words", comment: ""), nil, secure: false)
        case "showWords": tell(id, NSLocalizedString("Write these 24 words down", comment: ""), args.first ?? "")
        case "showAndConfirm": showThenConfirm(id, PageViewController.confirming(args))
        default:
            Core.reply(id, nil)
        }
    }

    /// The password of a private folder is not the passphrase: what is asked,
    /// `private:new:Papers`, comes from `FolderPassword::asked` in the core.
    static func folderPassword(_ asked: String) -> (title: String, detail: String) {
        let parts = asked.split(separator: ":", maxSplits: 2, omittingEmptySubsequences: false)
        let which = parts.count > 1 ? String(parts[1]) : ""
        let title = String(
            format: NSLocalizedString("Password of %@", comment: ""), parts.count > 2 ? String(parts[2]) : "")
        switch which {
        case "new":
            return (title, NSLocalizedString("Choose it now, 6 characters or more. Nobody can give it back to you, and what is in the folder is lost without it.", comment: ""))
        case "again": return (title, NSLocalizedString("Type it again", comment: ""))
        default:
            return (title, NSLocalizedString("It is the one chosen for this folder, not the passphrase of your account.", comment: ""))
        }
    }

    /// What a showAndConfirm request shows, in order: the 24 words (its first
    /// argument), then which of them to type back (the others). The words
    /// were shown nowhere, so an account was made with words its owner had
    /// never seen.
    static func confirming(_ args: [String]) -> (words: String, question: String) {
        let at = args.dropFirst().joined(separator: ", ")
        let format = NSLocalizedString("Type words %@, in order", comment: "")
        return (args.first ?? "", String(format: format, at))
    }

    private func showThenConfirm(_ id: UInt64, _ steps: (words: String, question: String)) {
        asking = true
        let alert = UIAlertController(
            title: NSLocalizedString("Write these 24 words down", comment: ""), message: steps.words,
            preferredStyle: .alert)
        alert.addAction(UIAlertAction(title: "OK", style: .default) { _ in
            self.ask(id, steps.question, nil, secure: false)
        })
        presentWhenFree(alert)
    }

    private func event(_ args: [String]) {
        // The page's end, leaving the account, or removing it: this screen goes.
        if args.first == "biometric_failed" {
            say(NSLocalizedString("Touch ID could not be turned on. Unlock with your passphrase once, then try again.", comment: ""))
            return
        }
        if let name = args.first, name.hasPrefix("roll") {
            Roll.shared.asked(name, args.count > 1 ? args[1] : "")
            return
        }
        if args.first == "share", args.count > 1 {
            let sheet = UIActivityViewController(activityItems: [args[1]], applicationActivities: nil)
            presentWhenFree(sheet)
            return
        }
        guard let name = args.first, ["closed", "signedOut", "account_removed", "removed"].contains(name)
        else { return }
        poll?.invalidate()
        Roll.shared.stop()
        // Off the main thread: the engine may hold the node, and closing waits for it.
        DispatchQueue.global(qos: .userInitiated).async {
            Core.close()
            DispatchQueue.main.async {
                self.navigationController?.setViewControllers([AppDelegate.first()], animated: true)
            }
        }
    }

    private func ask(_ id: UInt64, _ title: String, _ detail: String?, secure: Bool) {
        asking = true
        let alert = UIAlertController(title: title, message: detail, preferredStyle: .alert)
        alert.addTextField { field in
            field.isSecureTextEntry = secure
            field.autocapitalizationType = .none
            field.autocorrectionType = .no
        }
        alert.addAction(UIAlertAction(title: NSLocalizedString("Back", comment: ""), style: .cancel) { _ in
            Core.reply(id, nil)
            self.asking = false
        })
        alert.addAction(UIAlertAction(title: "OK", style: .default) { _ in
            Core.reply(id, alert.textFields?.first?.text ?? "")
            self.asking = false
        })
        presentWhenFree(alert)
    }

    private func tell(_ id: UInt64, _ title: String, _ text: String) {
        asking = true
        let alert = UIAlertController(title: title, message: text, preferredStyle: .alert)
        alert.addAction(UIAlertAction(title: "OK", style: .default) { _ in
            Core.reply(id, "")
            self.asking = false
        })
        presentWhenFree(alert)
    }

    /// A link to another site (a map, the licence) opens in the browser: a web
    /// view given no second one drops the tap, unseen.
    func webView(
        _ webView: WKWebView, createWebViewWith configuration: WKWebViewConfiguration,
        for navigationAction: WKNavigationAction, windowFeatures: WKWindowFeatures
    ) -> WKWebView? {
        if let url = navigationAction.request.url, url.scheme == "https" {
            UIApplication.shared.open(url)
        }
        return nil
    }

    /// The page's window.confirm, as a native alert.
    func webView(
        _ webView: WKWebView, runJavaScriptConfirmPanelWithMessage message: String,
        initiatedByFrame frame: WKFrameInfo, completionHandler: @escaping (Bool) -> Void
    ) {
        // Something already on screen (a question of the engine), or this page gone: no.
        guard presentedViewController == nil, view.window != nil else {
            completionHandler(false)
            return
        }
        let alert = UIAlertController(title: nil, message: message, preferredStyle: .alert)
        alert.addAction(UIAlertAction(title: NSLocalizedString("Cancel", comment: ""), style: .cancel) { _ in
            completionHandler(false)
        })
        alert.addAction(UIAlertAction(title: "OK", style: .default) { _ in completionHandler(true) })
        presentWhenFree(alert)
    }
}
