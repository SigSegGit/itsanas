import UIKit

/// What a screen shows over itself. iOS drops an alert without a word when the
/// screen presenting it was left, is not shown yet, or is still closing
/// another one.
extension UIViewController {
    /// Present `shown` once nothing else is, for as long as this screen is
    /// there; five seconds at most once it is not. "Who is there" comes right
    /// after "are you sure" (the hand test's step 3, 2026-11-17: the delete
    /// asked nothing and deleted nothing). A search under way is itself presented
    /// until it ends: what is shown meanwhile goes over it, or it waited for the
    /// end, and Rename on a file just found did nothing.
    func presentWhenFree(_ shown: UIViewController, tries: Int = 25) {
        let isShown = viewIfLoaded?.window != nil
        let search = (presentedViewController as? UISearchController).flatMap { $0.isBeingDismissed ? nil : $0 }
        let over = search ?? self
        if isShown && over.presentedViewController == nil {
            over.present(shown, animated: true)
            return
        }
        guard isShown || tries > 0 else { return }
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.2) {
            self.presentWhenFree(shown, tries: isShown ? tries : tries - 1)
        }
    }

    /// Say `message`, about the file `about` when it is one, on the screen in
    /// front: this one may have been left while its work went on.
    func say(_ message: String, about: String? = nil) {
        let title = about.map { ($0 as NSString).lastPathComponent }
        let alert = UIAlertController(title: title, message: message, preferredStyle: .alert)
        alert.addAction(UIAlertAction(title: "OK", style: .default))
        (AppDelegate.front ?? self).presentWhenFree(alert)
    }

    /// Whether the person still looks at this screen: what could not be read
    /// for one that was left is nothing to say.
    var isInFront: Bool { AppDelegate.front === self }
}
