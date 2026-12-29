import Foundation

enum SharedShell {
    private struct Reply<T: Decodable>: Decodable {
        let value: T?
        let error: String?
    }

    fileprivate static func call<Request: Encodable, Value: Decodable>(_ request: Request) -> Value? {
        let encoder = JSONEncoder()
        encoder.keyEncodingStrategy = .convertToSnakeCase
        guard let input = try? encoder.encode(request),
              let reply = String(decoding: input, as: UTF8.self).withCString({ odin_shell_call($0) }) else { return nil }
        defer { odin_recovery_free(reply) }
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        guard let result = try? decoder.decode(Reply<Value>.self, from: Data(String(cString: reply).utf8)),
              result.error == nil else { return nil }
        return result.value
    }

    static func title(_ active: String, peer: String) -> String {
        struct Request: Encodable {
            let op = "title"
            let active: String
            let peer: String
        }
        struct Result: Decodable { let title: String }
        guard active.utf8.count <= 65536, peer.utf8.count <= 65536 else { return active }
        let result: Result? = call(Request(active: active, peer: peer))
        return result?.title ?? active
    }

    static func layout(width: Double, split: Bool, ratio: Double, showLibrary: Bool) -> ProductLayout? {
        struct Request: Encodable {
            let op = "layout"
            let width: Double
            let split: Bool
            let ratio: Double
            let showLibrary: Bool
        }
        return call(Request(width: width.isFinite ? width : 0, split: split,
                            ratio: ratio.isFinite ? ratio : 0.5, showLibrary: showLibrary))
    }

    struct Decisions: Decodable {
        let archive: Bool
        let close: Bool
        let replayGet: Bool
    }

    static func safety(_ page: ProductPage, split: Bool = true, linkOnly: Bool = true,
                       persisted: Bool = false, confirmed: Bool = false, unchanged: Bool = false,
                       pendingGet: Bool = false, confirmedGet: Bool = false) -> Decisions? {
        struct Request: Encodable {
            let op = "safety"
            let ready, protected, automatic, split, linkOnly: Bool
            let persisted, confirmed, unchanged, pendingGet, confirmedGet: Bool
        }
        return call(Request(ready: page.load == .ready, protected: !page.protections.isEmpty,
                            automatic: page.keep == .automatic, split: split, linkOnly: linkOnly,
                            persisted: persisted, confirmed: confirmed, unchanged: unchanged,
                            pendingGet: pendingGet, confirmedGet: confirmedGet))
    }
}

struct ShellAction: Encodable {
    let op: String
    var id: String?
    var delta: Int?
    var whole: Bool?
    var group: String?
    var pin: ProductPin?
    var ratio: Double?
}

private struct ShellState: Codable {
    struct Row: Codable {
        let pages: [String]
        let active: String
        var group: String?
        let pin: ProductPin
        let ratio: Double
    }

    var tabs: [Row]
    let selected: String?
    var folded: Set<String>

    init(_ space: ProductWorkspace) {
        tabs = space.tabs.map { tab in
            Row(pages: tab.pages.map { $0.key.tab }, active: tab.active.key.tab,
                group: tab.group, pin: tab.pin, ratio: tab.ratio)
        }
        selected = space.selected?.active.key.tab
        folded = space.folded
    }

    func applying(_ action: ShellAction) -> Self? {
        struct Request: Encodable {
            let op = "workspace"
            let state: ShellState
            let action: ShellAction
        }
        return SharedShell.call(Request(state: self, action: action))
    }
}

extension ProductWorkspace {
    private func projection(_ state: ShellState, adding: ProductPage? = nil, removing: [ProductPage] = [],
                            moving: ProductTab? = nil) -> (() -> Void)? {
        var available = [String: ProductPage]()
        var owners = [String: ProductTab]()
        for tab in tabs {
            for page in tab.pages {
                guard page.key.profile == profile, available[page.key.tab] == nil else { return nil }
                available[page.key.tab] = page
                owners[page.key.tab] = tab
            }
        }
        if let page = adding {
            guard page.key.profile == profile, available[page.key.tab] == nil else { return nil }
            available[page.key.tab] = page
            owners[page.key.tab] = moving
        }
        for page in removing {
            guard available.removeValue(forKey: page.key.tab) === page else { return nil }
        }
        var retained = Set<UUID>()
        var rows = [(tab: ProductTab, pages: [ProductPage], active: ProductPage, row: ShellState.Row)]()
        var selection: ProductTab?
        for row in state.tabs {
            let members = row.pages.compactMap { available.removeValue(forKey: $0) }
            guard (1...2).contains(members.count), members.count == row.pages.count,
                  let first = members.first, let active = members.first(where: { $0.key.tab == row.active }),
                  (0...1).contains(row.ratio) else { return nil }
            let tab: ProductTab
            if let owner = owners[first.key.tab], retained.insert(owner.id).inserted { tab = owner }
            else { tab = ProductTab(first) }
            rows.append((tab, members, active, row))
            if row.active == state.selected { selection = tab }
        }
        guard available.isEmpty, (state.selected == nil) == rows.isEmpty,
              (selection == nil) == rows.isEmpty else { return nil }
        return {
            for (tab, pages, active, row) in rows {
                tab.pages = pages
                tab.active = active
                tab.group = row.group
                tab.pin = row.pin
                tab.ratio = row.ratio
            }
            self.tabs = rows.map { $0.tab }
            self.selected = selection
            self.folded = state.folded
        }
    }

    @discardableResult
    func apply(_ action: ShellAction, adding: ProductPage? = nil, removing: [ProductPage] = []) -> Bool {
        guard let next = ShellState(self).applying(action),
              let commit = projection(next, adding: adding, removing: removing) else { return false }
        commit()
        return true
    }

    func transfer(_ tab: ProductTab, to other: ProductWorkspace) -> Bool {
        let id = tab.active.key.tab
        guard other !== self, other.profile == profile, !tab.split, tabs.contains(where: { $0 === tab }),
              let source = ShellState(self).applying(.init(op: "close", id: id, whole: true)),
              var target = ShellState(other).applying(.init(op: "open", id: id)) else { return false }
        if tab.pin != .none {
            guard let pinned = target.applying(.init(op: "pin", id: id, pin: tab.pin)) else { return false }
            target = pinned
        }
        if let selected = other.selected {
            guard let restored = target.applying(.init(op: "select", id: selected.active.key.tab)) else { return false }
            target = restored
        }
        guard let remove = projection(source, removing: [tab.active]),
              let insert = other.projection(target, adding: tab.active, moving: tab) else { return false }
        remove()
        insert()
        return true
    }

    private func commitOrder(_ state: ShellState) -> Bool {
        guard let selected = state.selected, let next = state.applying(.init(op: "select", id: selected)),
              let commit = projection(next) else { return false }
        commit()
        return true
    }

    func renameGroup(_ name: String, to raw: String?) -> Bool {
        guard groups.contains(name) else { return false }
        var state = ShellState(self)
        var replacement: String?
        if let raw = raw {
            let clean = raw.precomposedStringWithCanonicalMapping.trimmingCharacters(in: .whitespacesAndNewlines)
            let next = String(clean.unicodeScalars.prefix(48)).trimmingCharacters(in: .whitespacesAndNewlines)
            guard !next.isEmpty, !groups.contains(next) else { return false }
            replacement = next
        }
        for index in state.tabs.indices where state.tabs[index].group == name {
            state.tabs[index].group = replacement
        }
        if state.folded.remove(name) != nil, let next = replacement { state.folded.insert(next) }
        return commitOrder(state)
    }

    func drop(_ source: ProductTab, on destination: ProductTab) -> Bool {
        guard source !== destination, source.pin == destination.pin,
              tabs.contains(where: { $0 === source }), tabs.contains(where: { $0 === destination }) else { return false }
        let id = source.active.key.tab
        var state = ShellState(self)
        if source.group != destination.group {
            guard let grouped = state.applying(.init(op: "group", id: id, group: destination.group)) else { return false }
            state = grouped
        }
        guard let from = state.tabs.firstIndex(where: { $0.active == id }),
              let to = state.tabs.firstIndex(where: { $0.active == destination.active.key.tab }) else { return false }
        let row = state.tabs.remove(at: from)
        state.tabs.insert(row, at: to)
        return commitOrder(state)
    }
}
