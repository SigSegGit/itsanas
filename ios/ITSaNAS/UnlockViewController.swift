import CryptoKit
import LocalAuthentication
import Security
import UIKit

/// Asks the passphrase and opens the account.
final class UnlockViewController: UIViewController, UITextFieldDelegate {
    private let field = UITextField()
    private let message = UILabel()
    private let form = UIStackView()
    private let opening = UIActivityIndicatorView(style: .medium)
    /// Once per screen: the system's Touch ID sheet makes the app inactive, so
    /// a cancelled finger would otherwise ask again the moment it is dismissed.
    private var tried = false

    override func viewDidLoad() {
        super.viewDidLoad()
        title = "ITSaNAS"
        view.backgroundColor = .systemBackground
        field.placeholder = NSLocalizedString("Passphrase", comment: "")
        field.isSecureTextEntry = true
        field.borderStyle = .roundedRect
        field.returnKeyType = .go
        field.delegate = self
        message.numberOfLines = 0
        message.textColor = .systemRed
        field.accessibilityIdentifier = "unlock-pass"
        message.accessibilityIdentifier = "unlock-message"
        let button = UIButton(type: .system)
        button.setTitle(NSLocalizedString("Unlock", comment: ""), for: .normal)
        button.addTarget(self, action: #selector(unlock), for: .touchUpInside)
        button.accessibilityIdentifier = "unlock-open"
        for part in [field, button, message] as [UIView] { form.addArrangedSubview(part) }
        form.axis = .vertical
        form.spacing = 16
        for part in [form, opening] as [UIView] {
            part.translatesAutoresizingMaskIntoConstraints = false
            view.addSubview(part)
        }
        NSLayoutConstraint.activate([
            form.leadingAnchor.constraint(equalTo: view.layoutMarginsGuide.leadingAnchor),
            form.trailingAnchor.constraint(equalTo: view.layoutMarginsGuide.trailingAnchor),
            form.topAnchor.constraint(equalTo: view.safeAreaLayoutGuide.topAnchor, constant: 32),
            opening.centerXAnchor.constraint(equalTo: view.centerXAnchor),
            opening.topAnchor.constraint(equalTo: view.safeAreaLayoutGuide.topAnchor, constant: 32),
        ])
        ask(false)
    }

    /// The field, or the wait for the Keychain. Never both: the account opened under
    /// a finger on its way to the field, which then landed on the search of the
    /// files, and the passphrase was typed there in clear (CI, 2026-12-29).
    private func ask(_ asks: Bool) {
        form.isHidden = !asks
        if asks {
            opening.stopAnimating()
        } else {
            field.resignFirstResponder()
            opening.startAnimating()
        }
    }

    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        NotificationCenter.default.addObserver(
            self, selector: #selector(tryRemembered),
            name: UIApplication.didBecomeActiveNotification, object: nil)
        tryRemembered()
    }

    /// The Keychain's passphrase, when there is one, so that coming back to
    /// the app does not ask for it. A stale one only leaves this screen up.
    @objc private func tryRemembered() {
        guard !tried, view.window != nil, UIApplication.shared.applicationState == .active else { return }
        tried = true
        guard Core.fingerNeeded else {
            openRemembered()
            return
        }
        ask(true)
        // A finger refused, or no finger enrolled now, leaves the passphrase
        // field, which still opens the account.
        let context = LAContext()
        context.evaluatePolicy(
            .deviceOwnerAuthenticationWithBiometrics,
            localizedReason: NSLocalizedString("Unlock your account", comment: "")
        ) { granted, _ in
            // A finger enrolled since the lock was turned on changes this
            // state: then only the passphrase opens.
            let state = context.evaluatedPolicyDomainState?.base64EncodedString() ?? ""
            // And the item sealed to the fingers: where the state does not
            // change (the simulator), iOS still deletes the item.
            let item = granted ? Core.fingersUnchanged(context) : errSecAuthFailed
            let same = granted && Core.fingerMatches(state) && item == errSecSuccess
            // What the hand test reads from the PC (scripts/iphone-watch.sh):
            // the answers, and six hex digits of a hash of the fingers' state,
            // enough to see whether iOS changed it when a finger was added
            // (step 5 opened with a new finger on iOS 15.8, 2026-11-11).
            let mark = SHA256.hash(data: Data(state.utf8)).prefix(3).map { String(format: "%02x", $0) }.joined()
            NSLog(
                "ITSaNAS finger: granted %@, fingers %@, item %d, same fingers %@",
                granted ? "yes" : "no", state.isEmpty ? "unread" : mark, item, same ? "yes" : "no")
            guard same else { return }
            DispatchQueue.main.async { self.openRemembered() }
        }
    }

    private func openRemembered() {
        ask(false)
        DispatchQueue.global(qos: .userInitiated).async {
            let opened = (try? Core.openRemembered()) ?? false
            DispatchQueue.main.async {
                if opened { self.showFiles() } else { self.ask(true) }
            }
        }
    }

    /// Once: a passphrase typed and a finger may both have opened the account.
    private func showFiles() {
        guard isInFront else { return }
        navigationController?.setViewControllers([FilesViewController(folder: "")], animated: true)
    }

    func textFieldShouldReturn(_ textField: UITextField) -> Bool {
        unlock()
        return true
    }

    @objc private func unlock() {
        let passphrase = field.text ?? ""
        message.text = nil
        DispatchQueue.global(qos: .userInitiated).async {
            let outcome = Result { try Core.open(passphrase: passphrase) }
            DispatchQueue.main.async {
                switch outcome {
                case .success:
                    self.field.text = nil
                    self.showFiles()
                case .failure(let error):
                    self.message.text = error.localizedDescription
                }
            }
        }
    }
}
