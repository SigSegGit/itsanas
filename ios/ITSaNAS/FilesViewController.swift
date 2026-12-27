import UIKit
import UniformTypeIdentifiers

/// One folder of the account: open a subfolder, fetch a file and share or
/// save it, add a file from the Files app, free one up, run a round, open
/// Settings.
final class FilesViewController: UITableViewController, UIDocumentPickerDelegate {
    private let folder: String
    private var folders: [[String: Any]] = []
    private var files: [[String: Any]] = []
    /// What the last round or Free up said, above the list: a line, not an
    /// alert, so it never stands between a person and the next tap.
    private let told = UILabel()

    init(folder: String) {
        self.folder = folder
        super.init(style: .plain)
    }

    required init?(coder: NSCoder) { fatalError("not from a storyboard") }

    override func viewDidLoad() {
        super.viewDidLoad()
        title = folder.isEmpty ? "ITSaNAS" : (folder as NSString).lastPathComponent
        tableView.allowsMultipleSelectionDuringEditing = true
        toolbarItems = [
            named(UIBarButtonItem(barButtonSystemItem: .action, target: self, action: #selector(shareChosen)), "files-share"),
            UIBarButtonItem(barButtonSystemItem: .flexibleSpace, target: nil, action: nil),
            named(UIBarButtonItem(
                title: NSLocalizedString("Free up", comment: ""), style: .plain,
                target: self, action: #selector(freeChosen)), "files-free"),
            UIBarButtonItem(barButtonSystemItem: .flexibleSpace, target: nil, action: nil),
            named(UIBarButtonItem(barButtonSystemItem: .trash, target: self, action: #selector(trashChosen)), "files-trash-chosen"),
        ]
        choosing(false)
        if folder.isEmpty {
            navigationItem.leftBarButtonItems = [
                named(UIBarButtonItem(
                    title: NSLocalizedString("Settings", comment: ""), style: .plain,
                    target: self, action: #selector(settings)), "files-settings"),
                named(UIBarButtonItem(barButtonSystemItem: .trash, target: self, action: #selector(trash)), "files-trash"),
            ]
            // The system's trash icon reads "Delete" to VoiceOver: this one
            // opens the trash, and a swiped row's Delete is another button.
            navigationItem.leftBarButtonItems?.last?.accessibilityLabel = NSLocalizedString("Trash", comment: "")
        }
        tableView.accessibilityIdentifier = "files"
        tableView.register(UITableViewCell.self, forCellReuseIdentifier: "entry")
        told.numberOfLines = 0
        told.font = .preferredFont(forTextStyle: .footnote)
        told.accessibilityIdentifier = "files-told"
        if folder.isEmpty {
            NotificationCenter.default.addObserver(
                self, selector: #selector(takeShared), name: Shared.arrived, object: nil)
            NotificationCenter.default.addObserver(
                self, selector: #selector(rollMoved), name: Roll.moved, object: nil)
        }
    }

    /// What another app shared goes in at the top of the account, as on Android.
    @objc private func takeShared() {
        guard folder.isEmpty else { return }
        for url in Shared.take() {
            DispatchQueue.global(qos: .userInitiated).async {
                let outcome = Result { try Core.putBeside(url.lastPathComponent, from: url.path) }
                DispatchQueue.main.async {
                    switch outcome {
                    case .success:
                        Shared.done(url, isIn: true)
                        self.reload()
                    case .failure(let error):
                        Shared.done(url, isIn: false)
                        self.offerToDiscard(url, error.localizedDescription)
                    }
                }
            }
        }
    }

    /// `url` did not go in: it waits, unless the person has done with it.
    private func offerToDiscard(_ url: URL, _ why: String) {
        let alert = UIAlertController(title: url.lastPathComponent, message: why, preferredStyle: .alert)
        alert.addAction(UIAlertAction(title: NSLocalizedString("Try again later", comment: ""), style: .default))
        alert.addAction(UIAlertAction(title: NSLocalizedString("Discard", comment: ""), style: .destructive) { _ in
            Shared.drop(url)
        })
        present(alert, animated: true)
    }

    /// How far the sending of the library is.
    @objc private func rollMoved(_ news: Notification) {
        guard let line = news.object as? String else { return }
        tell(line)
        reload()
    }

    private func tell(_ text: String) {
        told.text = text
        let width = tableView.bounds.width - 32
        let height = told.sizeThatFits(CGSize(width: width, height: .greatestFiniteMagnitude)).height
        let header = UIView(frame: CGRect(x: 0, y: 0, width: tableView.bounds.width, height: height + 16))
        told.frame = CGRect(x: 16, y: 8, width: width, height: height)
        header.addSubview(told)
        tableView.tableHeaderView = header
    }

    /// What the UI tests (ios/ITSaNASUITests) tap.
    private func named(_ item: UIBarButtonItem, _ identifier: String) -> UIBarButtonItem {
        item.accessibilityIdentifier = identifier
        return item
    }

    /// Off the main thread: the listing reads the disk, and a large account
    /// would hold the screen while it is read.
    private func reload() {
        let folder = self.folder
        DispatchQueue.global(qos: .userInitiated).async {
            let listed = Result { try Core.listAt(folder) }
            DispatchQueue.main.async {
                switch listed {
                case .success(let level):
                    self.folders = level["folders"] as? [[String: Any]] ?? []
                    self.files = level["files"] as? [[String: Any]] ?? []
                    self.tableView.reloadData()
                case .failure(let error):
                    self.show(error.localizedDescription)
                }
            }
        }
    }

    /// Off the main thread: a round dials machines and can take a while.
    private func work(_ body: @escaping () throws -> Void, then: @escaping () -> Void = {}) {
        DispatchQueue.global(qos: .userInitiated).async {
            let outcome = Result { try body() }
            DispatchQueue.main.async {
                if case .failure(let error) = outcome { self.show(error.localizedDescription) }
                then()
                self.reload()
            }
        }
    }

    @objc private func sync() {
        var answer: [String: Any] = [:]
        work({ answer = try Core.sync() }, then: {
            if let line = Core.changesLine(answer) { self.tell(line) }
        })
    }

    /// Free up: the phone's copy goes only once other machines have proved
    /// they hold the file; the core says which, and why.
    private func free(_ path: String) {
        var said = ""
        work({ said = try Core.release(path)["said"] as? String ?? "" }, then: {
            if !said.isEmpty { self.tell(said) }
        })
    }

    @objc private func settings() {
        navigationController?.pushViewController(PageViewController(mode: "settings"), animated: true)
    }

    @objc private func trash() {
        navigationController?.pushViewController(TrashViewController(), animated: true)
    }

    override func viewWillAppear(_ animated: Bool) {
        super.viewWillAppear(animated)
        reload()
        takeShared()
    }

    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        if folder.isEmpty { Roll.shared.start() }
    }

    override func viewWillDisappear(_ animated: Bool) {
        super.viewWillDisappear(animated)
        if tableView.isEditing { choosing(false) }
    }

    /// Several files to share or put in the trash together, or one at a time.
    private func choosing(_ on: Bool) {
        tableView.setEditing(on, animated: true)
        navigationController?.setToolbarHidden(!on, animated: true)
        navigationItem.rightBarButtonItems = on ? [
            named(UIBarButtonItem(barButtonSystemItem: .done, target: self, action: #selector(choose)), "files-done"),
        ] : [
            named(UIBarButtonItem(barButtonSystemItem: .add, target: self, action: #selector(add)), "files-add"),
            named(UIBarButtonItem(barButtonSystemItem: .refresh, target: self, action: #selector(sync)), "files-sync"),
            named(UIBarButtonItem(
                title: NSLocalizedString("Select", comment: ""), style: .plain,
                target: self, action: #selector(choose)), "files-select"),
        ]
        showChosen()
    }

    @objc private func choose() { choosing(!tableView.isEditing) }

    private func showChosen() {
        let some = !chosen.isEmpty
        toolbarItems?.forEach { $0.isEnabled = some }
    }

    /// The paths chosen, in the order of the list.
    private var chosen: [String] {
        (tableView.indexPathsForSelectedRows ?? []).sorted()
            .filter { $0.row >= folders.count && $0.row - folders.count < files.count }
            .compactMap { files[$0.row - folders.count]["path"] as? String }
    }

    @objc private func shareChosen() {
        let paths = chosen
        choosing(false)
        share(paths, from: tableView)
    }

    /// Those that may not go yet are said together, each reason once.
    @objc private func freeChosen() {
        let paths = chosen
        choosing(false)
        var said: [String] = []
        work({
            for path in paths {
                let line = try Core.release(path)["said"] as? String ?? ""
                if !line.isEmpty && !said.contains(line) { said.append(line) }
            }
        }, then: {
            if !said.isEmpty { self.tell(said.joined(separator: "\n")) }
        })
    }

    @objc private func trashChosen() {
        let paths = chosen
        choosing(false)
        work { for path in paths { try Core.trashPut(path) } }
    }

    /// Fetch `paths` and hand them to whatever the person picks. Each in a
    /// folder of its own: two of one name are two files, and one that could not
    /// be fetched is not the one of that name shared before it. In clear, so
    /// they go once they were handed over.
    private func share(_ paths: [String], from view: UIView) {
        guard !paths.isEmpty else { return }
        let place = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
        var out: [URL] = []
        work({
            for (number, path) in paths.enumerated() {
                let dir = place.appendingPathComponent(String(number), isDirectory: true)
                try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
                let file = dir.appendingPathComponent((path as NSString).lastPathComponent)
                try Core.get(path, to: file.path)
                out.append(file)
            }
        }, then: {
            guard out.count == paths.count else {
                try? FileManager.default.removeItem(at: place)
                return
            }
            let sheet = UIActivityViewController(activityItems: out, applicationActivities: nil)
            sheet.popoverPresentationController?.sourceView = view
            sheet.completionWithItemsHandler = { _, _, _, _ in
                try? FileManager.default.removeItem(at: place)
            }
            self.present(sheet, animated: true)
        })
    }

    @objc private func add() {
        let picker = UIDocumentPickerViewController(forOpeningContentTypes: [UTType.item], asCopy: true)
        picker.allowsMultipleSelection = true
        picker.delegate = self
        present(picker, animated: true)
    }

    func documentPicker(_ controller: UIDocumentPickerViewController, didPickDocumentsAt urls: [URL]) {
        for url in urls {
            let path = folder.isEmpty ? url.lastPathComponent : folder + "/" + url.lastPathComponent
            work { try Core.put(path, from: url.path) }
        }
    }

    override func tableView(_ tableView: UITableView, numberOfRowsInSection section: Int) -> Int {
        folders.count + files.count
    }

    override func tableView(_ tableView: UITableView, cellForRowAt indexPath: IndexPath) -> UITableViewCell {
        let cell = tableView.dequeueReusableCell(withIdentifier: "entry", for: indexPath)
        if indexPath.row < folders.count {
            let name = folders[indexPath.row]["name"] as? String ?? ""
            cell.textLabel?.text = "📁 " + name
            cell.accessibilityIdentifier = "folder:" + name
        } else {
            let file = files[indexPath.row - folders.count]
            let name = ((file["path"] as? String ?? "") as NSString).lastPathComponent
            let here = file["here"] as? Bool ?? false
            cell.textLabel?.text = here ? name : name + " ☁︎"
            cell.accessibilityIdentifier = "file:" + name
        }
        return cell
    }

    /// A folder is opened, not chosen.
    override func tableView(_ tableView: UITableView, canEditRowAt indexPath: IndexPath) -> Bool {
        indexPath.row >= folders.count
    }

    override func tableView(_ tableView: UITableView, willSelectRowAt indexPath: IndexPath) -> IndexPath? {
        tableView.isEditing && indexPath.row < folders.count ? nil : indexPath
    }

    override func tableView(_ tableView: UITableView, didDeselectRowAt indexPath: IndexPath) {
        showChosen()
    }

    override func tableView(_ tableView: UITableView, didSelectRowAt indexPath: IndexPath) {
        if tableView.isEditing {
            showChosen()
            return
        }
        tableView.deselectRow(at: indexPath, animated: true)
        if indexPath.row < folders.count {
            let path = folders[indexPath.row]["path"] as? String ?? ""
            navigationController?.pushViewController(FilesViewController(folder: path), animated: true)
            return
        }
        let path = files[indexPath.row - folders.count]["path"] as? String ?? ""
        share([path], from: tableView.cellForRow(at: indexPath) ?? tableView)
    }

    override func tableView(
        _ tableView: UITableView, trailingSwipeActionsConfigurationForRowAt indexPath: IndexPath
    ) -> UISwipeActionsConfiguration? {
        guard indexPath.row >= folders.count else { return nil }
        let file = files[indexPath.row - folders.count]
        let path = file["path"] as? String ?? ""
        let delete = UIContextualAction(style: .destructive, title: NSLocalizedString("Delete", comment: "")) { _, _, done in
            self.work { try Core.trashPut(path) }
            done(true)
        }
        let rename = UIContextualAction(style: .normal, title: NSLocalizedString("Rename", comment: "")) { _, _, done in
            self.askNewName(path)
            done(true)
        }
        rename.backgroundColor = .systemIndigo
        let versions = UIContextualAction(style: .normal, title: NSLocalizedString("Versions", comment: "")) { _, _, done in
            self.navigationController?.pushViewController(VersionsViewController(path: path), animated: true)
            done(true)
        }
        versions.backgroundColor = .systemTeal
        guard file["here"] as? Bool ?? false else {
            return UISwipeActionsConfiguration(actions: [delete, rename, versions])
        }
        let free = UIContextualAction(style: .normal, title: NSLocalizedString("Free up", comment: "")) { _, _, done in
            self.free(path)
            done(true)
        }
        return UISwipeActionsConfiguration(actions: [delete, free, rename, versions])
    }

    /// Rename asks for the whole path, so a slash moves the file into a
    /// folder, as on Android; the core refuses a name already taken.
    private func askNewName(_ path: String) {
        let alert = UIAlertController(title: NSLocalizedString("Rename", comment: ""), message: nil, preferredStyle: .alert)
        alert.addTextField { field in
            field.text = path
            field.accessibilityIdentifier = "rename-name"
            field.autocapitalizationType = .none
            field.autocorrectionType = .no
        }
        alert.addAction(UIAlertAction(title: NSLocalizedString("Cancel", comment: ""), style: .cancel))
        alert.addAction(UIAlertAction(title: NSLocalizedString("Rename", comment: ""), style: .default) { _ in
            let to = alert.textFields?.first?.text?.trimmingCharacters(in: .whitespaces) ?? ""
            guard !to.isEmpty, to != path else { return }
            // A round straight after: the rename is for every machine, and
            // iOS may not run a background one for hours. A round that fails
            // (no machine up) is not the rename failing; the next one carries it.
            self.work {
                try Core.rename(path, to: to)
                _ = try? Core.sync()
            }
        })
        present(alert, animated: true)
    }

    private func show(_ message: String) {
        let alert = UIAlertController(title: nil, message: message, preferredStyle: .alert)
        alert.addAction(UIAlertAction(title: "OK", style: .default))
        present(alert, animated: true)
    }
}
