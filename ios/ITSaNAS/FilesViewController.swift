import UIKit
import UniformTypeIdentifiers

/// One folder of the account: open a subfolder, fetch a file and share or
/// save it, add a file from the Files app, free one up, run a round, open
/// Settings. The top one searches the whole account.
final class FilesViewController: UITableViewController, UIDocumentPickerDelegate, UISearchResultsUpdating, UISearchBarDelegate {
    private let folder: String
    /// The files that came or changed last, in the place of a folder.
    private let isRecent: Bool
    private var isTop: Bool { folder.isEmpty && !isRecent }
    private var folders: [[String: Any]] = []
    private var files: [[String: Any]] = []
    /// What the last round or Free up said, above the list: a line, not an
    /// alert, so it never stands between a person and the next tap.
    private let told = UILabel()
    /// What stays true meanwhile, under it: a machine gone quiet.
    private let standing = UILabel()
    /// The words searched, empty when none; what they found is `files`.
    private var asked = ""
    /// The same as it was typed, and the hidden private folders it opened.
    private var typed = ""
    /// Settings can have the search open hidden private folders in the place of
    /// finding files; and what it says under the field then.
    private var privately = false
    private let searchedFor = UILabel()
    private var hidden: [[String: Any]] = [] { didSet { if !(hidden.isEmpty && oldValue.isEmpty) { layOutHeader() } } }
    /// The list asked for last: an answer that comes after it is an older one.
    private var listing = 0

    init(folder: String, recent: Bool = false) {
        self.folder = folder
        isRecent = recent
        super.init(style: .plain)
    }

    required init?(coder: NSCoder) { fatalError("not from a storyboard") }

    override func viewDidLoad() {
        super.viewDidLoad()
        title = isRecent ? NSLocalizedString("Recent files", comment: "") : folder.isEmpty ? "ITSaNAS" : (folder as NSString).lastPathComponent
        tableView.allowsMultipleSelectionDuringEditing = true
        toolbarItems = [
            named(UIBarButtonItem(barButtonSystemItem: .action, target: self, action: #selector(shareChosen)), "files-share"),
            UIBarButtonItem(barButtonSystemItem: .flexibleSpace, target: nil, action: nil),
            named(UIBarButtonItem(
                title: NSLocalizedString("Send to a member", comment: ""), style: .plain,
                target: self, action: #selector(sendChosen)), "files-send"),
            UIBarButtonItem(barButtonSystemItem: .flexibleSpace, target: nil, action: nil),
            named(UIBarButtonItem(barButtonSystemItem: .organize, target: self, action: #selector(moveChosen)), "files-move"),
            UIBarButtonItem(barButtonSystemItem: .flexibleSpace, target: nil, action: nil),
            named(UIBarButtonItem(
                title: NSLocalizedString("Free up", comment: ""), style: .plain,
                target: self, action: #selector(freeChosen)), "files-free"),
            UIBarButtonItem(barButtonSystemItem: .flexibleSpace, target: nil, action: nil),
            named(UIBarButtonItem(barButtonSystemItem: .trash, target: self, action: #selector(trashChosen)), "files-trash-chosen"),
        ]
        toolbarItems?.first { $0.accessibilityIdentifier == "files-move" }?.accessibilityLabel =
            NSLocalizedString("Move to a folder", comment: "")
        choosing(false)
        if isTop {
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
        tableView.register(EntryCell.self, forCellReuseIdentifier: "entry")
        for (label, identifier) in [
            (told, "files-told"), (standing, "files-standing"), (searchedFor, "private-search-said"),
        ] {
            label.numberOfLines = 0
            label.font = .preferredFont(forTextStyle: .footnote)
            label.accessibilityIdentifier = identifier
        }
        if isTop {
            let search = UISearchController(searchResultsController: nil)
            search.searchResultsUpdater = self
            search.obscuresBackgroundDuringPresentation = false
            search.searchBar.placeholder = NSLocalizedString("Search the whole account", comment: "")
            search.searchBar.autocapitalizationType = .none
            // A password of a hidden folder may be typed here: no keyboard is
            // to correct it, nor learn it.
            search.searchBar.autocorrectionType = .no
            search.searchBar.spellCheckingType = .no
            search.searchBar.searchTextField.accessibilityIdentifier = "files-search"
            search.searchBar.delegate = self
            search.searchBar.showsBookmarkButton = true
            let clock = UIImage(systemName: "clock.arrow.circlepath")
            clock?.accessibilityLabel = NSLocalizedString("Recent files", comment: "")
            search.searchBar.setImage(clock, for: .bookmark, state: .normal)
            navigationItem.searchController = search
            navigationItem.hidesSearchBarWhenScrolling = false
            definesPresentationContext = true
            NotificationCenter.default.addObserver(
                self, selector: #selector(takeShared), name: Shared.arrived, object: nil)
            NotificationCenter.default.addObserver(
                self, selector: #selector(rollMoved), name: Roll.moved, object: nil)
        }
    }

    /// What another app shared goes in at the top of the account, as on Android;
    /// what was picked with +, where it was picked for.
    @objc private func takeShared() {
        // Not a screen taken away when the app was left, which its work still holds.
        guard isTop, navigationController != nil else { return }
        for url in Shared.take() {
            let path = Shared.path(of: url)
            let isNew = Shared.isNew(url)
            Shared.queue.async {
                let outcome: Result<Void, Error> = Result {
                    if let path = path, isNew {
                        try Core.put(path, from: url.path)
                    } else if let path = path {
                        // It waited: what is there now may be newer.
                        let level = try Core.listAt((path as NSString).deletingLastPathComponent)
                        let files = level["files"] as? [[String: Any]] ?? []
                        let taken = files.compactMap { $0["path"] as? String }
                        try Core.put(Shared.beside(path, taken: taken), from: url.path)
                    } else {
                        try Core.putBeside(url.lastPathComponent, from: url.path)
                    }
                }
                DispatchQueue.main.async {
                    switch outcome {
                    case .success:
                        Shared.done(url, isIn: true)
                        self.reload()
                        // The folder it was picked in, over this one.
                        if !self.isInFront { (AppDelegate.front as? FilesViewController)?.reload() }
                    case .failure(let error):
                        Shared.done(url, isIn: false)
                        guard self.navigationController != nil else {
                            // Tried again by the screen that took this one's place, if there is one.
                            NotificationCenter.default.post(name: Shared.arrived, object: nil)
                            return
                        }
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
        (AppDelegate.front ?? self).presentWhenFree(alert)
    }

    /// How far the sending of the library is.
    @objc private func rollMoved(_ news: Notification) {
        guard let line = news.object as? String else { return }
        tell(line)
        reload()
    }

    private func tell(_ text: String) {
        told.text = text
        layOutHeader()
    }

    private func layOutHeader() {
        let width = tableView.bounds.width - 32
        let header = UIView()
        var below: CGFloat = 0
        for label in [searchedFor, told, standing] where !(label.text ?? "").isEmpty {
            let height = label.sizeThatFits(CGSize(width: width, height: .greatestFiniteMagnitude)).height
            label.frame = CGRect(x: 16, y: below + 8, width: width, height: height)
            header.addSubview(label)
            below += height + 16
        }
        if privately {
            let again = UIAction(title: NSLocalizedString("Search files again", comment: "")) { [weak self] _ in
                _ = try? Core.privateSearch(files: true)
                self?.search(privately: false)
            }
            let button = UIButton(type: .system, primaryAction: again)
            button.accessibilityIdentifier = "private-search-close"
            button.frame = CGRect(x: 16, y: below, width: width, height: 44)
            header.addSubview(button)
            below += 44
        }
        for folder in hidden {
            let line = NSLocalizedString("Open the private folder %@", comment: "")
            let button = UIButton(type: .system, primaryAction: UIAction(
                title: String(format: line, folder["title"] as? String ?? "")) { [weak self] _ in
                    self?.openPrivate(folder["id"] as? String ?? "")
                })
            button.accessibilityIdentifier = "hidden-folder"
            button.frame = CGRect(x: 16, y: below, width: width, height: 44)
            header.addSubview(button)
            below += 44
        }
        header.frame = CGRect(x: 0, y: 0, width: tableView.bounds.width, height: below)
        tableView.tableHeaderView = below > 0 ? header : nil
    }

    // ------------------------------------------------------------- search

    func searchBarBookmarkButtonClicked(_ searchBar: UISearchBar) {
        navigationController?.pushViewController(FilesViewController(folder: "", recent: true), animated: true)
    }

    /// Have the search field as Settings says.
    private func search(privately now: Bool) {
        guard isTop, now != privately, let search = navigationItem.searchController else { return }
        privately = now
        typed = ""
        hidden = []
        search.searchBar.text = ""
        search.searchBar.searchTextField.isSecureTextEntry = now
        search.searchBar.placeholder =
            now
            ? NSLocalizedString("Password of a hidden folder", comment: "")
            : NSLocalizedString("Search the whole account", comment: "")
        searchedFor.text = now ? searchSays : ""
        layOutHeader()
        updateSearchResults(for: search)
    }

    private var searchSays: String {
        NSLocalizedString("The search opens hidden folders. It searches no file.", comment: "")
    }

    /// A hidden private folder whose password is what was typed: the way in
    /// appears, with no need of Enter, once nobody types.
    private func lookHidden(_ typed: String) {
        hidden = []
        searchedFor.text = searchSays
        layOutHeader()
        guard typed.count >= 4 else { return }
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.9) {
            guard self.privately, self.typed == typed else { return }
            DispatchQueue.global(qos: .userInitiated).async {
                let said = (try? Core.privateLook(typed)) ?? [:]
                DispatchQueue.main.async { if self.privately, self.typed == typed { self.looked(said) } }
            }
        }
    }

    private func looked(_ said: [String: Any]) {
        if said["private"] as? Bool == false { return search(privately: false) }
        let wait = said["wait"] as? Int ?? 0
        if wait > 0 {
            let line = NSLocalizedString("Too many tries. Wait %d s before the next.", comment: "")
            searchedFor.text = String(format: line, wait)
            layOutHeader()
        }
        hidden = said["found"] as? [[String: Any]] ?? []
    }

    private func openPrivate(_ id: String) {
        navigationController?.pushViewController(PageViewController(mode: "settings", folder: id), animated: true)
    }

    /// As the person types: the last letters only, once they pause.
    func updateSearchResults(for search: UISearchController) {
        let raw = search.searchBar.text ?? ""
        if privately, raw != typed {
            typed = raw
            lookHidden(raw)
        }
        let words = privately ? "" : raw.trimmingCharacters(in: .whitespaces)
        guard words != asked else { return }
        let isFirst = asked.isEmpty
        asked = words
        if tableView.isEditing { choosing(false) }
        guard !words.isEmpty else {
            DispatchQueue.global(qos: .userInitiated).async { Core.findOver() }
            reload()
            return
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.15) {
            if self.asked == words { self.list(again: isFirst || self.listed != .found) }
        }
    }

    // --------------------------------------------- shared with a member

    @objc private func sendChosen() {
        let paths = chosen
        choosing(false)
        guard !paths.isEmpty else { return }
        let alert = UIAlertController(
            title: NSLocalizedString("Send to a member", comment: ""),
            message: NSLocalizedString("They will have a copy of their own in their account. Stopping later takes nothing back.", comment: ""),
            preferredStyle: .alert)
        alert.addTextField { field in
            field.placeholder = NSLocalizedString("Their account name", comment: "")
            field.accessibilityIdentifier = "give-name"
            field.autocapitalizationType = .none
            field.autocorrectionType = .no
        }
        alert.addAction(UIAlertAction(title: NSLocalizedString("Cancel", comment: ""), style: .cancel))
        alert.addAction(UIAlertAction(title: NSLocalizedString("Offer", comment: ""), style: .default) { _ in
            let name = alert.textFields?.first?.text?.trimmingCharacters(in: .whitespaces) ?? ""
            guard !name.isEmpty else { return }
            var isSent = false
            self.work({
                _ = try Core.shared(["do": "files", "paths": paths, "name": name])
                isSent = true
            }, then: {
                guard isSent else { return }
                let line = NSLocalizedString("Offered to %@. It is copied into their account once they accept.", comment: "")
                self.tell(String(format: line, name))
            })
        })
        presentWhenFree(alert)
    }

    /// What another account offers, once each: accepted or refused in one tap.
    /// One left for later is in Settings, and over the photos.
    private func ask(_ offer: [String: Any]) {
        guard let id = offer["id"] as? String else { return }
        let line = NSLocalizedString("%1$@ shares %2$@ with you", comment: "")
        let alert = UIAlertController(
            title: String(format: line, offer["name"] as? String ?? "", offer["folder"] as? String ?? ""),
            message: nil, preferredStyle: .alert)
        alert.addAction(UIAlertAction(title: NSLocalizedString("Later", comment: ""), style: .cancel))
        alert.addAction(UIAlertAction(title: NSLocalizedString("Refuse", comment: ""), style: .default) { _ in
            self.work { _ = try Core.shared(["do": "refuse", "id": id]) }
        })
        alert.addAction(UIAlertAction(title: NSLocalizedString("Accept", comment: ""), style: .default) { _ in
            self.work {
                _ = try Core.shared(["do": "accept", "id": id])
                // No machine up is not the accept failing: the next round has it.
                _ = try? Core.sync()
            }
        })
        presentWhenFree(alert)
    }

    /// What the account has to say, once its files are on the screen.
    private func look() {
        DispatchQueue.global(qos: .utility).async {
            let lines = (try? Core.status()).map(Core.standingLines) ?? []
            let offers = (try? Core.shared(["do": "fresh"]))?["offers"] as? [[String: Any]] ?? []
            DispatchQueue.main.async {
                self.standing.text = lines.joined(separator: "\n")
                self.layOutHeader()
                offers.forEach(self.ask)
            }
        }
    }

    /// What the UI tests (ios/ITSaNASUITests) tap.
    private func named(_ item: UIBarButtonItem, _ identifier: String) -> UIBarButtonItem {
        item.accessibilityIdentifier = identifier
        return item
    }

    /// Off the main thread: the listing reads the disk, and a large account
    /// would hold the screen while it is read.
    private func reload() {
        list(again: true)
        if isTop { look() }
    }

    private enum Listed { case folder, found }
    private var listed = Listed.folder

    /// The folder, or what the words asked find in the whole account.
    private func list(again: Bool) {
        let folder = self.folder
        let words = asked
        listing += 1
        let mine = listing
        DispatchQueue.global(qos: .userInitiated).async {
            let read = Result { try self.isRecent ? Core.recent() : words.isEmpty ? Core.listAt(folder) : Core.find(words, again: again) }
            DispatchQueue.main.async {
                guard mine == self.listing else { return }
                switch read {
                case .success(let level):
                    self.listed = words.isEmpty ? .folder : .found
                    self.folders = level["folders"] as? [[String: Any]] ?? []
                    self.files = level["files"] as? [[String: Any]] ?? []
                    self.putInOrder()
                case .failure(let error):
                    if self.isInFront { self.say(error.localizedDescription) }
                }
            }
        }
    }

    /// What was found and the recent files come in an order of their own.
    private var isOrdered: Bool { listed == .folder && !isRecent }

    private func putInOrder() {
        if isOrdered {
            folders = Order.kept.folders(folders)
            files = Order.kept.files(files)
        }
        tableView.reloadData()
    }

    override func tableView(_ tableView: UITableView, heightForHeaderInSection section: Int) -> CGFloat {
        isOrdered ? 44 : 0
    }

    /// The order there is, and the others in its menu.
    override func tableView(_ tableView: UITableView, viewForHeaderInSection section: Int) -> UIView? {
        guard isOrdered else { return nil }
        let order = Order.kept
        let button = UIButton(type: .system)
        button.setTitle(String(format: NSLocalizedString("Sort: %@", comment: ""), order.words), for: .normal)
        button.accessibilityIdentifier = "files-sort"
        button.contentHorizontalAlignment = .trailing
        button.contentEdgeInsets = UIEdgeInsets(top: 0, left: 16, bottom: 0, right: 16)
        button.backgroundColor = .systemBackground
        button.showsMenuAsPrimaryAction = true
        let orders = UIMenu(options: .displayInline, children: Order.By.allCases.map { by in
            UIAction(title: by.words, state: by == order.by ? .on : .off) { [weak self] _ in
                Order.kept = order.choosing(by)
                self?.putInOrder()
            }
        })
        let folder = UIAction(
            title: NSLocalizedString("New folder", comment: ""), image: UIImage(systemName: "folder.badge.plus")
        ) { [weak self] _ in self?.askNewFolder() }
        button.menu = UIMenu(children: [folder, orders])
        return button
    }

    /// Off the main thread: a round dials machines and can take a while. What
    /// went wrong is said wherever the person is by then, with the file it is
    /// `about`; or, with `onlyHere`, not once this screen was left.
    private func work(
        about: String? = nil, onlyHere: Bool = false,
        _ body: @escaping () throws -> Void, then: @escaping () -> Void = {}
    ) {
        DispatchQueue.global(qos: .userInitiated).async {
            let outcome = Result { try body() }
            DispatchQueue.main.async {
                if case .failure(let error) = outcome, self.isInFront || !onlyHere {
                    self.say(error.localizedDescription, about: about)
                }
                then()
                self.reload()
            }
        }
    }

    @objc private func sync() {
        var answer: [String: Any] = [:]
        work(onlyHere: true, { answer = try Core.sync() }, then: {
            if let line = Core.roundLine(answer) { self.tell(line) }
        })
    }

    /// Free up: the phone's copy goes only once other machines have proved
    /// they hold the file; the core says which, and why.
    private func free(_ path: String) {
        var said = ""
        work(about: path, { said = try Core.release(path)["said"] as? String ?? "" }, then: {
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
        search(privately: (try? Core.privateSearch()) ?? false)
        reload()
        takeShared()
    }

    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        if isTop { Roll.shared.start() }
        showInvitation()
    }

    /// Settings opens on an invitation the app was opened with, once.
    func showInvitation() {
        guard Core.invitationIsNew, view.window != nil else { return }
        Core.invitationIsNew = false
        settings()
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
            named(UIBarButtonItem(
                title: NSLocalizedString("Select all", comment: ""), style: .plain,
                target: self, action: #selector(chooseAll)), "files-select-all"),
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

    @objc private func chooseAll() {
        for row in files.indices {
            tableView.selectRow(at: IndexPath(row: folders.count + row, section: 0), animated: false, scrollPosition: .none)
        }
        showChosen()
    }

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

    /// Into a folder there is or a new one: a folder exists once a file is in it.
    @objc private func moveChosen() {
        let paths = chosen
        choosing(false)
        guard !paths.isEmpty else { return }
        let alert = UIAlertController(
            title: NSLocalizedString("Move to a folder", comment: ""),
            message: NSLocalizedString("A folder there is, or a new one. Empty: the top of the account.", comment: ""),
            preferredStyle: .alert)
        alert.addTextField { field in
            field.text = self.folder
            field.accessibilityIdentifier = "move-folder"
            field.autocapitalizationType = .none
            field.autocorrectionType = .no
        }
        alert.addAction(UIAlertAction(title: NSLocalizedString("Cancel", comment: ""), style: .cancel))
        alert.addAction(UIAlertAction(title: NSLocalizedString("Move to a private folder", comment: ""), style: .default) { _ in
            var isChosen = false
            self.work({
                try Core.privateChoose(paths)
                isChosen = true
            }, then: { if isChosen { self.openPrivate("") } })
        })
        alert.addAction(UIAlertAction(title: NSLocalizedString("Move", comment: ""), style: .default) { _ in
            let to = alert.textFields?.first?.text?.trimmingCharacters(in: .whitespaces) ?? ""
            self.work {
                try Core.move(paths, into: to)
                _ = try? Core.sync()
            }
        })
        presentWhenFree(alert)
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
        let place = AppDelegate.out.appendingPathComponent(UUID().uuidString, isDirectory: true)
        var out: [URL] = []
        work(onlyHere: true, {
            for (number, path) in paths.enumerated() {
                let dir = place.appendingPathComponent(String(number), isDirectory: true)
                try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
                let file = dir.appendingPathComponent((path as NSString).lastPathComponent)
                try Core.get(path, to: file.path)
                out.append(file)
            }
        }, then: {
            guard out.count == paths.count, self.isInFront else {
                try? FileManager.default.removeItem(at: place)
                return
            }
            let sheet = UIActivityViewController(activityItems: out, applicationActivities: nil)
            sheet.popoverPresentationController?.sourceView = view
            sheet.completionWithItemsHandler = { _, _, _, _ in
                try? FileManager.default.removeItem(at: place)
            }
            self.presentWhenFree(sheet)
        })
    }

    /// The screen a file is picked for. The app left meanwhile takes the screens
    /// away and not the picker, which only knows its own weakly: what was picked
    /// went nowhere.
    private static var picking: FilesViewController?

    @objc private func add() {
        FilesViewController.picking = self
        let picker = UIDocumentPickerViewController(forOpeningContentTypes: [UTType.item], asCopy: true)
        picker.allowsMultipleSelection = true
        picker.delegate = self
        present(picker, animated: true)
    }

    func documentPickerWasCancelled(_ controller: UIDocumentPickerViewController) {
        FilesViewController.picking = nil
    }

    func documentPicker(_ controller: UIDocumentPickerViewController, didPickDocumentsAt urls: [URL]) {
        FilesViewController.picking = nil
        // Kept first, as what another app shares: iOS may end the app before a
        // large one is in the account.
        for url in urls {
            let path = folder.isEmpty ? url.lastPathComponent : folder + "/" + url.lastPathComponent
            if Shared.keep(url, as: path) { continue }
            // No room for a copy of ours: put in from the picker's.
            work(about: path) { try Core.put(path, from: url.path) }
        }
        NotificationCenter.default.post(name: Shared.arrived, object: nil)
    }

    override func tableView(_ tableView: UITableView, numberOfRowsInSection section: Int) -> Int {
        folders.count + files.count
    }

    override func tableView(_ tableView: UITableView, cellForRowAt indexPath: IndexPath) -> UITableViewCell {
        let cell = tableView.dequeueReusableCell(withIdentifier: "entry", for: indexPath)
        if indexPath.row < folders.count {
            let name = folders[indexPath.row]["name"] as? String ?? ""
            cell.textLabel?.text = "📁 " + name + (folders[indexPath.row]["always"] is String ? " 📌" : "")
            cell.detailTextLabel?.text = Told.size(folders[indexPath.row])
            cell.accessibilityIdentifier = "folder:" + name
        } else {
            let file = files[indexPath.row - folders.count]
            let name = ((file["path"] as? String ?? "") as NSString).lastPathComponent
            let here = file["here"] as? Bool ?? false
            // Found anywhere, it says where it is.
            let place = asked.isEmpty && !isRecent ? "" : ((file["path"] as? String ?? "") as NSString).deletingLastPathComponent
            let pin = file["always"] is String ? " 📌" : ""
            cell.textLabel?.text = (here ? name : name + " ☁︎") + pin
            cell.detailTextLabel?.text = Told.line(file, folder: place)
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
            self.work(about: path) { try Core.trashPut(path) }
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

    /// A long press on a file or a folder: always on this iPhone, or no longer; a file says its details;
    /// a folder is renamed and deleted there too.
    /// In a folder that is, it is changed on that folder.
    override func tableView(
        _ tableView: UITableView, contextMenuConfigurationForRowAt indexPath: IndexPath, point: CGPoint
    ) -> UIContextMenuConfiguration? {
        guard !tableView.isEditing else { return nil }
        let row = indexPath.row < folders.count ? folders[indexPath.row] : files[indexPath.row - folders.count]
        let path = row["path"] as? String ?? ""
        let by = row["always"] as? String
        let isFolder = indexPath.row < folders.count
        guard !path.isEmpty else { return nil }
        let isOn = by != nil
        return UIContextMenuConfiguration(identifier: nil, previewProvider: nil) { _ in
            let words = isOn
                ? NSLocalizedString("No longer always on this iPhone", comment: "")
                : NSLocalizedString("Always on this iPhone", comment: "")
            let icon = UIImage(systemName: isOn ? "pin.slash" : "pin")
            var lines: [UIAction] = []
            if by == nil || by == path {
                lines.append(UIAction(title: words, image: icon) { _ in self.always(path, on: !isOn) })
            }
            if !isFolder {
                lines.append(UIAction(title: NSLocalizedString("Details", comment: ""), image: UIImage(systemName: "info.circle")) { _ in
                    self.presentWhenFree(Told.details(row))
                })
            }
            if isFolder {
                lines.append(UIAction(title: NSLocalizedString("Rename", comment: ""), image: UIImage(systemName: "pencil")) { _ in
                    self.askNewName(path)
                })
                lines.append(UIAction(
                    title: NSLocalizedString("Delete", comment: ""), image: UIImage(systemName: "trash"), attributes: .destructive
                ) { _ in self.askToDelete(folder: path, files: row["files"] as? Int ?? 0) })
            }
            return UIMenu(children: lines)
        }
    }

    private func askToDelete(folder: String, files: Int) {
        let line = NSLocalizedString("%d files go to the trash with it.", comment: "")
        let alert = UIAlertController(
            title: (folder as NSString).lastPathComponent, message: String(format: line, files), preferredStyle: .alert)
        alert.addAction(UIAlertAction(title: NSLocalizedString("Cancel", comment: ""), style: .cancel))
        alert.addAction(UIAlertAction(title: NSLocalizedString("Delete", comment: ""), style: .destructive) { _ in
            self.work(about: folder) { try Core.trashPutFolder(folder) }
        })
        presentWhenFree(alert)
    }

    private func always(_ path: String, on: Bool) {
        var isDone = false
        work(about: path, {
            try Core.always(path, on: on)
            isDone = true
            // No machine up is not this failing: the next round fetches it.
            if on { _ = try? Core.sync() }
        }, then: {
            guard isDone else { return }
            self.tell(on
                ? NSLocalizedString("It stays on this iPhone, whatever its limit.", comment: "")
                : NSLocalizedString("It follows the limit of this iPhone again.", comment: ""))
        })
    }

    /// Rename asks for the whole path, so a slash moves the file into a
    /// folder, as on Android; the core refuses a name already taken.
    /// A folder in this one, empty until a file is in it: the other machines show it then.
    private func askNewFolder() {
        let alert = UIAlertController(
            title: NSLocalizedString("New folder", comment: ""),
            message: NSLocalizedString("The other machines show it once a file is in it.", comment: ""),
            preferredStyle: .alert)
        alert.addTextField { $0.accessibilityIdentifier = "folder-name" }
        alert.addAction(UIAlertAction(title: NSLocalizedString("Cancel", comment: ""), style: .cancel))
        alert.addAction(UIAlertAction(title: NSLocalizedString("Create", comment: ""), style: .default) { _ in
            let name = alert.textFields?.first?.text?.trimmingCharacters(in: .whitespaces) ?? ""
            guard !name.isEmpty else { return }
            let path = self.folder.isEmpty ? name : self.folder + "/" + name
            self.work(about: name) { try Core.newFolder(path) }
        })
        presentWhenFree(alert)
    }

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
            self.work(about: path) {
                try Core.rename(path, to: to)
                _ = try? Core.sync()
            }
        })
        presentWhenFree(alert)
    }
}
