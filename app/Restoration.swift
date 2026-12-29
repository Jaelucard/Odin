#if PRODUCT && RECOVERY
import Foundation

/// Restores page shells before any view is mounted. The disk store alone
/// reserves generations for automatic starts and later user selections.
@MainActor
final class LiveSession {
    typealias CanReplay = (PageKey, UInt64, String) -> Bool
    private let state: ProductSession
    private let disk: DiskRecovery
    private let canReplay: CanReplay
    private let origin: String?
    private var starts = [PageKey: PageCommand]()
    // Keep the confirmed GET and its original title throughout an interrupted
    // or failed restore. A redirect in progress must never become a restart URL.
    private var originals = [PageKey: RestartPlan.Page.Record]()
    private var dispatched = [PageKey: UInt64]()
    private var change: DispatchWorkItem?
    private var closing = false

    init(state: ProductSession, disk: DiskRecovery, origin: String?, canReplay: @escaping CanReplay) {
        self.state = state
        self.disk = disk
        self.origin = origin
        self.canReplay = canReplay
    }

    func resume() throws {
        guard !state.isPrivate, !state.benchmark, state.profile == "test",
              state.profilePages.allSatisfy({ $0.screen == .dashboard && $0.generation == 0 })
        else { throw LaunchError("Session requires an unused test window") }
        let plan = try disk.restart()
        guard !plan.session.pages.isEmpty else { return }
        for page in plan.session.pages {
            let record = page.record
            guard record.key.profile == state.profile, record.generation > 0,
                  ProductAddress.web(record.url) == record.url,
                  origin.map({ record.url.hasPrefix($0 + "/page/") }) ?? true
            else { throw LaunchError("Unsafe session address. No pages opened.") }
        }
        for command in plan.starts {
            guard command.kind == .restore, command.generation > 1,
                  plan.session.pages.contains(where: {
                      $0.record.key == command.key && $0.navigation == "get" &&
                      $0.record.url == command.url && $0.record.generation == command.generation
                  }) else { throw LaunchError("Invalid restore reservation") }
            starts[command.key] = command
        }
        let dashboard = state.currentTab
        if plan.session.selected != nil {
            for tab in state.workspace.tabs {
                guard state.workspace.apply(.init(op: "close", id: tab.active.key.tab, whole: true),
                                            removing: tab.pages) else { throw LaunchError("Cannot prepare session tabs") }
            }
        }
        for saved in plan.session.pages {
            let record = saved.record
            guard let page = state.newTab(.web, key: record.key) else {
                throw LaunchError("Duplicate session page")
            }
            page.url = record.url
            page.title = record.title.isEmpty ? page.host : record.title
            page.generation = record.generation
            page.keep = saved.keep == "keepRunning" ? .running : (saved.keep == "keepLoaded" ? .loaded : .automatic)
            if saved.pinned {
                guard let tab = state.currentTab, state.workspace.pin(tab, as: .project) else {
                    throw LaunchError("Cannot restore a pinned tab")
                }
            }
            page.restoreURL = record.url
            page.needsRestore = true
            if saved.navigation == "get" { originals[record.key] = record }
            if starts[record.key] != nil {
                page.generation -= 1
                state.navigate(page, kind: .restore, to: record.url)
            } else if saved.navigation == "get" {
                page.load = .unloaded
            } else {
                // Offer the address only. This path cannot replay a form, even on Retry.
                page.load = .failed
                page.protections.insert(ProductPage.unverifiedNavigation)
                page.failure = "Odin kept the address. The previous request and any form text cannot be restored."
            }
        }
        guard let key = plan.session.selected ?? dashboard?.active.key, key.profile == state.profile,
              state.workspace.apply(.init(op: "select", id: key.tab)) else {
            throw LaunchError("Cannot restore the selected tab")
        }
    }

    func authorize(_ command: PageCommand) throws {
        guard command.kind == .restore, let page = state.locate(command.key)?.page,
              page.needsRestore, page.restoreURL == command.url, page.generation == command.generation,
              let original = originals[command.key], original.url == command.url,
              command.generation > (dispatched[command.key] ?? 0) else {
            throw LaunchError("No repeatable session address")
        }
        let expected = try starts[command.key] ?? disk.activate(
            command.key, generation: command.generation, background: state.current?.key != command.key)
        guard expected.key == command.key, expected.kind == .restore,
              expected.generation == command.generation, expected.url == command.url else {
            throw LaunchError("The saved session changed")
        }
        starts[command.key] = nil
        dispatched[command.key] = command.generation
    }

    func checkpoint() throws {
        guard !state.isPrivate, !state.benchmark, state.profile == "test" else { return }
        var metadata = [PolicyTab]()
        for page in state.profilePages where page.generation > 0 && page.screen == .web {
            let original = page.needsRestore ? originals[page.key] : nil
            let pending = original.flatMap { $0.url == page.restoreURL ? $0 : nil }
            let address = pending?.url ?? page.url
            guard ProductAddress.web(address) == address else { continue }
            let confirmed = pending == nil && page.protections.isEmpty && page.load == .ready &&
                canReplay(page.key, page.generation, address)
            let replay = SharedShell.safety(page, pendingGet: pending != nil, confirmedGet: confirmed)?.replayGet == true
            var tab = PolicyTab(key: page.key, generation: page.generation,
                                url: address, title: pending?.title ?? page.title)
            tab.navigation = replay ? "get" : "unknown"
            tab.keep = page.keep == .running ? "keepRunning" : (page.keep == .loaded ? "keepLoaded" : "automatic")
            tab.pinned = state.locate(page.key)?.tab.pin != ProductPin.none
            metadata.append(tab)
        }
        let selected = metadata.first { $0.key == state.current?.key }?.key
        try disk.checkpoint(metadata, selected: selected)
    }

    func schedule() {
        guard !closing else { return }
        change?.cancel()
        let work = DispatchWorkItem { [weak self] in self?.save() }
        change = work
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.6, execute: work)
    }

    private func save() {
        do { try checkpoint() }
        catch {
            // A directory sync may fail after the replacement is already visible.
            state.inform("Could not confirm the session save. Recent changes may be lost on restart.")
            FileHandle.standardError.write(Data("Odin session: \(error.localizedDescription)\n".utf8))
        }
    }

    func finish() {
        guard !closing else { return }
        closing = true
        change?.cancel()
        save()
    }
}
#endif
