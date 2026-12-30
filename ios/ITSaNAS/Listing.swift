import UIKit

/// The order a folder is listed in, kept from one folder and one launch to the
/// next, as on Android (Listing.kt).
struct Order: Equatable {
    enum By: String, CaseIterable {
        case name, date, size, kind

        var words: String {
            switch self {
            case .name: return NSLocalizedString("Name", comment: "")
            case .date: return NSLocalizedString("Date", comment: "")
            case .size: return NSLocalizedString("Size", comment: "")
            case .kind: return NSLocalizedString("Type", comment: "")
            }
        }

        /// The newest and the largest come first.
        var falls: Bool { self == .date || self == .size }
    }

    var by = By.name
    var falling = false

    var words: String { by.words + (falling ? " ↓" : " ↑") }

    /// `next` chosen: the other way round when it is the one there is.
    func choosing(_ next: By) -> Order {
        next == by ? Order(by: by, falling: !falling) : Order(by: next, falling: next.falls)
    }

    static var kept: Order {
        get {
            let kept = UserDefaults.standard
            guard let by = By(rawValue: kept.string(forKey: "files-order") ?? "") else { return Order() }
            return Order(by: by, falling: kept.bool(forKey: "files-order-falling"))
        }
        set {
            UserDefaults.standard.set(newValue.by.rawValue, forKey: "files-order")
            UserDefaults.standard.set(newValue.falling, forKey: "files-order-falling")
        }
    }

    private static func number(_ row: [String: Any], _ key: String) -> Int64 {
        (row[key] as? NSNumber)?.int64Value ?? 0
    }

    private static func name(_ row: [String: Any]) -> String {
        ((row["path"] as? String ?? "") as NSString).lastPathComponent
    }

    private func isBefore(_ order: ComparisonResult) -> Bool {
        order == (falling ? .orderedDescending : .orderedAscending)
    }

    func files(_ rows: [[String: Any]]) -> [[String: Any]] {
        rows.sorted { one, other in
            let names = Order.name(one).localizedStandardCompare(Order.name(other))
            switch by {
            case .name:
                return isBefore(names)
            case .date, .size:
                let key = by == .date ? "modified" : "size"
                let (left, right) = (Order.number(one, key), Order.number(other, key))
                return left == right ? names == .orderedAscending : (left < right) != falling
            case .kind:
                let left = (Order.name(one) as NSString).pathExtension.lowercased()
                let right = (Order.name(other) as NSString).pathExtension.lowercased()
                return left == right ? names == .orderedAscending : (left < right) != falling
            }
        }
    }

    /// A folder has no date and no kind: it stays by name there.
    func folders(_ rows: [[String: Any]]) -> [[String: Any]] {
        rows.sorted { one, other in
            let names = Order.name(one).localizedStandardCompare(Order.name(other))
            let (left, right) = (Order.number(one, "size"), Order.number(other, "size"))
            if by == .size, left != right { return (left < right) != falling }
            return by == .name ? isBefore(names) : names == .orderedAscending
        }
    }
}

/// What a file's row and its details say of it.
enum Told {
    static func size(_ file: [String: Any]) -> String {
        ByteCountFormatter.string(fromByteCount: (file["size"] as? NSNumber)?.int64Value ?? 0, countStyle: .file)
    }

    /// Nothing when the account does not know.
    static func changed(_ file: [String: Any]) -> String? {
        guard let seconds = (file["modified"] as? NSNumber)?.doubleValue, seconds > 0 else { return nil }
        return DateFormatter.localizedString(from: Date(timeIntervalSince1970: seconds), dateStyle: .medium, timeStyle: .short)
    }

    static func line(_ file: [String: Any], folder: String) -> String {
        [size(file), changed(file), folder.isEmpty ? nil : folder].compactMap { $0 }.joined(separator: " · ")
    }

    static func details(_ file: [String: Any]) -> UIAlertController {
        let path = (file["path"] as? String ?? "") as NSString
        let folder = path.deletingLastPathComponent
        let isHere = file["here"] as? Bool ?? false
        let lines = [
            String(format: NSLocalizedString("Size: %@", comment: ""), size(file)),
            changed(file).map { String(format: NSLocalizedString("Changed: %@", comment: ""), $0) },
            folder.isEmpty ? nil : String(format: NSLocalizedString("Folder: %@", comment: ""), folder),
            isHere
                ? NSLocalizedString("On this iPhone", comment: "")
                : NSLocalizedString("Not on this iPhone: on other machines", comment: ""),
        ].compactMap { $0 }
        let alert = UIAlertController(
            title: path.lastPathComponent, message: lines.joined(separator: "\n"), preferredStyle: .alert)
        alert.addAction(UIAlertAction(title: NSLocalizedString("Close", comment: ""), style: .cancel))
        return alert
    }
}

/// A row with a line under its name, which is written whole: files of one
/// folder often differ by their last letters.
final class EntryCell: UITableViewCell {
    override init(style: UITableViewCell.CellStyle, reuseIdentifier: String?) {
        super.init(style: .subtitle, reuseIdentifier: reuseIdentifier)
        textLabel?.numberOfLines = 3
        detailTextLabel?.numberOfLines = 2
        detailTextLabel?.textColor = .secondaryLabel
    }

    required init?(coder: NSCoder) { fatalError("not from a storyboard") }
}
