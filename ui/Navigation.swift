import Foundation

enum ProductProvider: String, CaseIterable {
    case duckDuckGo = "DuckDuckGo", google = "Google", brave = "Brave Search"
    func search(_ text: String) -> String {
        SharedShell.search(text, using: rawValue)?.url ?? ""
    }
}

enum ProductAddress: Equatable {
    case url(String), query(String), invalid

    static func web(_ raw: String) -> String? {
        let text = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty, text.rangeOfCharacter(from: .controlCharacters) == nil,
              !text.contains("\\"), let parts = URLComponents(string: text),
              let scheme = parts.scheme?.lowercased(), ["http", "https"].contains(scheme),
              parts.user == nil, parts.password == nil, let host = parts.host, !host.isEmpty,
              host.rangeOfCharacter(from: .whitespacesAndNewlines) == nil,
              parts.port.map({ (1...65535).contains($0) }) ?? true,
              let result = parts.url?.absoluteString else { return nil }
        return result
    }

    static func parse(_ raw: String) -> ProductAddress {
        let text = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty, text.rangeOfCharacter(from: .controlCharacters) == nil else { return .invalid }
        // Never turn a disallowed URL, a file path or credentials into a provider query.
        guard let destination = SharedShell.address(text) else { return .invalid }
        if let address = destination.url {
            guard let url = web(address) else { return .invalid }
            return .url(url)
        }
        return .query(text)
    }
}

extension ProductSession {
    @discardableResult
    func open(_ input: String, in target: ProductPage? = nil, key: PageKey? = nil, force: Bool = false) -> ProductPage? {
        guard let url = ProductAddress.web(input) else {
            inform("Enter an HTTP or HTTPS address without credentials.")
            return nil
        }
        if let target = target, target.key.profile != profile || locate(target.key)?.space !== workspace { return nil }
        if let target = target, target.needsRestore, !target.addressOnly, url == target.restoreURL {
            retry(target)
            return target
        }
        // A saved address has no document to select. Explicit submission must
        // open a fresh GET without granting the old request permission to retry.
        if !force, let existing = workspace.pages.first(where: {
            $0.url == url && $0 !== target && !$0.addressOnly && $0.load != .failed && $0.failure == nil
        }) {
            select(existing.key)
            inform("Switched to the open tab.", action: .copy(url))
            return existing
        }
        // After a failed restore, the original key can have no engine view at all.
        // Keep that key and its record retryable if the user visits another address.
        let reusable = target?.needsRestore == true ? nil : target
        guard let page = reusable ?? newTab(.web, key: key) else { return nil }
        page.savedID = nil
        navigate(page, kind: page.generation == 0 ? .open : .navigate, to: url)
        return page
    }

    func externalLink(_ url: String) {
        guard !isPrivate else { return }
        switchWorkspace(lastRegularWorkspace)
        _ = open(url)
    }

    func navigate(_ page: ProductPage, kind: PageCommand.Kind, to url: String? = nil, discardEdits: Bool = false) {
        guard page.key.profile == profile, locate(page.key)?.page === page,
              [.open, .navigate, .back, .forward, .reload, .restore].contains(kind) else { return }
        if let url = url, ProductAddress.web(url) == nil { inform("Invalid address."); return }
        if page.needsRestore && kind != .restore {
            inform("Restore this page before using its history.", action: .retry(page.key))
            return
        }
        if kind != .open && page.generation == 0 { return }
        if [.back, .forward].contains(kind) && page.load == .failed { return }
        if kind == .reload && needsAddressReview(page) {
            inform("Review the address in a new tab before requesting it again.")
            return
        }
        guard page.generation < UInt64.max else { return }
        if kind == .reload && !page.protections.isEmpty &&
            !(discardEdits && page.protections == [ProductPage.editWarning]) {
            inform("Reload paused. Check unsaved work or active tasks first.")
            return
        }
        if kind != .restore && kind != .open && kind != .navigate { page.savedID = nil }
        switch kind {
        case .back, .forward: page.reviewOnFailure = true
        case .open, .navigate, .restore: page.reviewOnFailure = false
        case .reload:
            if !simulated {
                let restartable = page.load == .ready && !page.reviewOnFailure &&
                    (canRestartReload?(page.key, page.generation, page.url) ?? false)
                if !restartable { page.reviewOnFailure = true }
            }
        default: break
        }
        page.generation += 1
        page.completed = nil
        page.screen = .web
        page.load = .loading
        page.failure = nil
        if let url = url {
            page.url = url
            if page.savedID == nil && kind != .restore { page.title = page.host }
        }
        let command = PageCommand(kind: kind, key: page.key, generation: page.generation, url: url)
        page.pending = command
        queued.append(command)
    }

    func retry(_ page: ProductPage) {
        guard page.key.profile == profile, page.screen == .web, page.load != .loading,
              locate(page.key)?.page === page else { return }
        if needsAddressReview(page) {
            inform("Review the address in a new tab before requesting it again.")
            return
        }
        let item = entries.first { $0.id == page.savedID }
        if let item = item, page.load == .ready || page.hasSurface || !page.protections.isEmpty {
            // An existing document may have changed since the server responded.
            // A deliberate retry gets its own key and never replaces that document.
            openSaved(item, replacingAttempt: page)
            return
        }
        // A delayed Retry action must not reload a live document after its
        // saved link was removed, even if a different link now has that URL.
        guard page.load != .ready else { return }
        guard page.protections.isEmpty else {
            inform("Retry paused to protect work in this tab.")
            return
        }
        if page.savedID != nil && item == nil { page.savedID = nil }
        // Retrying a failed load is a new URL navigation, never a replay of a submission.
        let destination = item?.url ?? page.restoreURL ?? page.url
        navigate(page, kind: page.needsRestore ? .restore : .navigate, to: destination)
    }

    @discardableResult
    func receive(_ event: PageEvent) -> Bool {
        let command = event.command
        guard let page = locate(command.key)?.page, page.generation > 0,
              command.generation == page.generation else { return false }
        switch command.kind {
        case .select, .hide, .resize, .close:
            if (event.outcome == .failed || event.outcome == .unsupported) && command.kind != .resize &&
                current === page {
                inform(event.detail ?? "\(command.kind.rawValue) is unavailable for this page.")
                return true
            }
            return false
        case .unload:
            guard event.outcome == .succeeded, page.pending == nil, page.load == .ready else {
                if (event.outcome == .failed || event.outcome == .unsupported) && page.key.profile == profile {
                    inform(event.detail ?? "Unload was not confirmed. The page stays open.")
                    return true
                }
                return false
            }
            page.load = .unloaded
            page.restoreURL = page.url
            page.needsRestore = true
            page.hasSurface = false
            presented[page.key] = nil
            if page.key.profile == profile { inform("\(page.title) was unloaded.", action: .restore(page.key)) }
            return true
        default: break
        }

        // A renderer can fail after its successful load. Accept only the completed
        // document's command. Late events from replaced pages cannot change state.
        if page.pending == nil {
            guard page.load == .ready, let completed = page.completed, completed.kind == command.kind,
                  completed.url == command.url else { return false }
            if event.outcome == .failed {
                if let actual = event.url.flatMap(ProductAddress.web), actual != page.url {
                    page.url = actual
                    if page.savedID != nil {
                        page.savedID = nil
                        if case .retry(let key) = notice?.action, key == page.key { notice = nil }
                    }
                }
                fail(page, event.detail ?? "The page renderer stopped.")
                return true
            }
            guard event.outcome == .updated else { return false }
            let previous = page.url
            let oldTitle = page.title
            if let actual = event.url.flatMap(ProductAddress.web) { page.url = actual }
            if let title = event.title, !title.isEmpty { page.title = title }
            if previous != page.url && page.savedID != nil {
                page.savedID = nil
                page.failure = nil
                if case .retry(let key) = notice?.action, key == page.key { notice = nil }
            }
            return previous != page.url || oldTitle != page.title
        }
        guard let pending = page.pending, pending.kind == command.kind, pending.url == command.url else { return false }
        switch event.outcome {
        case .started, .updated:
            if let title = event.title, !title.isEmpty { page.title = title }
            if let actual = event.url.flatMap(ProductAddress.web) {
                if !simulated && pending.kind == .reload && actual != page.url {
                    page.reviewOnFailure = true
                }
                page.url = actual
            }
        case .failed, .unsupported:
            page.pending = nil
            let retained = event.url.flatMap(ProductAddress.web)
            if event.outcome == .unsupported, [.back, .forward, .reload].contains(command.kind),
               page.hasSurface || retained != nil {
                if let retained {
                    page.url = retained
                    page.title = event.title.flatMap { $0.isEmpty ? nil : $0 } ?? page.host
                    page.hasSurface = true
                }
                page.load = .ready
                page.completed = command
                if current === page { inform(event.detail ?? "Navigation is unavailable.") }
            } else {
                if !simulated && command.kind == .reload, let retained, retained != page.url {
                    page.url = retained
                    page.reviewOnFailure = true
                }
                fail(page, event.detail ?? (event.outcome == .unsupported ? "Unsupported by this engine." : "The page did not open."))
            }
        case .succeeded:
            page.pending = nil
            guard let actual = event.url.flatMap(ProductAddress.web) else {
                fail(page, "The engine did not report a confirmed destination.")
                return true
            }
            if command.kind == .restore && actual != page.restoreURL {
                fail(page, "The engine returned a different address. Recovery details were kept.")
                return true
            }
            page.url = actual
            page.loadedURL = actual
            page.reviewOnFailure = false
            page.title = event.title.flatMap { $0.isEmpty ? nil : $0 } ?? page.host
            page.load = .ready
            page.completed = command
            page.needsRestore = false
            page.restoreURL = nil
            page.hasSurface = true
            page.lastVisit = clock()
            page.visits += 1
            switch notice?.action {
            case .retry(let key) where key == page.key, .restore(let key) where key == page.key:
                notice = nil
            default: break
            }
            if rememberHistory {
                page.history.append(actual)
                if page.history.count > 32 { page.history.removeFirst() }
                visits.insert(ProductVisit(key: page.key, title: page.title, url: actual, time: page.lastVisit), at: 0)
            }
            if page.savedID != nil {
                finishReopen(page, command: command, actual: actual, ambiguous: event.detail?.isEmpty == false)
            }
        }
        return true
    }

    private func fail(_ page: ProductPage, _ message: String) {
        if let intended = page.restoreURL { page.url = intended }
        page.load = .failed
        page.failure = message
        if needsAddressReview(page) { page.reviewOnFailure = true }
        if page.savedID != nil && current === page { inform("Page did not open. Still saved in the library.", action: .retry(page.key)) }
    }
}
