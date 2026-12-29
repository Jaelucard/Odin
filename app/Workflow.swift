#if SERVO && PRODUCT
import AppKit

// The test process owns a new synthetic library and a loopback-only workflow.
// Drive the same product actions used by menus. No separate data model.
extension ProductWindowController {
    func workflowAction(_ operation: String, id: String?, text: String?) throws -> Any? {
        let key = id.map { PageKey(profile: "test", tab: $0) }
        switch operation {
        case "workspace":
            let selectedButton = state.currentTab.flatMap { tab in
                tabTargets[tab.id]?.subviews.first { $0.identifier?.rawValue == "odin.tab.\(tab.id.uuidString)" } as? ProductButton
            }
            let pages = state.profilePages.filter { $0.screen == .web }.map { page -> [String: Any] in
                let view = engine.surface(for: page.key)
                return ["id": page.key.tab, "url": page.url, "title": page.title, "load": page.load.rawValue,
                        "keep": page.keep.rawValue, "generation": page.generation,
                        "possibleEdits": page.protections.contains(ProductPage.editWarning),
                        "visible": state.visible.contains(where: { $0 === page }),
                        "mounted": view?.window != nil, "focused": view != nil && window?.firstResponder === view,
                        "failure": page.failure ?? ""]
            }
            return ["pages": pages, "current": state.current?.key.tab ?? "",
                    "stripTitle": selectedButton?.attributedTitle.string.trimmingCharacters(in: .whitespaces) ?? "",
                    "links": state.entries.map { ["id": $0.id.uuidString, "url": $0.url] },
                    "split": state.currentTab?.split ?? false,
                    "address": address.stringValue, "editingAddress": address.currentEditor() != nil,
                    "switcher": switcher != nil,
                    "notice": state.notice?.text ?? ""] as [String: Any]
        case "shortcut":
            guard let window, let key, state.current?.key == key else { throw LaunchError("Wrong keyboard target") }
            let chars: String, code: UInt16, flags: NSEvent.ModifierFlags
            switch text {
            case "new-tab": (chars, code, flags) = ("t", 17, .command)
            case "close-tab": (chars, code, flags) = ("w", 13, .command)
            case "reload": (chars, code, flags) = ("r", 15, .command)
            case "bookmark": (chars, code, flags) = ("d", 2, .command)
            case "address": (chars, code, flags) = ("l", 37, .command)
            case "pane": (chars, code, flags) = ("p", 35, [.command, .option])
            case "overview": (chars, code, flags) = ("o", 31, [.command, .shift])
            case "cancel": (chars, code, flags) = ("\u{1b}", 53, [])
            default: throw LaunchError("Unsupported fixture shortcut")
            }
            guard let event = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: flags,
                timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber, context: nil,
                characters: chars, charactersIgnoringModifiers: chars, isARepeat: false, keyCode: code)
            else { throw LaunchError("No fixture key event") }
            if flags.isEmpty { window.sendEvent(event) }
            else if !window.performKeyEquivalent(with: event) { throw LaunchError("Shortcut was not handled") }
            return state.current?.key.tab ?? ""
        case "review-address":
            guard let key, let source = state.locate(key)?.page, source.addressOnly else {
                throw LaunchError("A saved address is required")
            }
            select(key)
            guard state.current === source, let button = hosts[key]?.firstControl as? NSButton else {
                throw LaunchError("No Review address button")
            }
            button.performClick(nil)
            guard let target = state.current, target !== source, target.screen == .dashboard,
                  let editor = address.currentEditor() as? NSTextView, editor.string == source.url else {
                throw LaunchError("Review address did not prefill the saved URL in a new tab")
            }
            return target.key.tab
        case "enter-address", "accept-address":
            // Only a manifest URL, selected by the caller from the fixed loopback origin.
            guard let text, let page = state.current, page.screen == .dashboard,
                  let editor = address.currentEditor() as? NSTextView, let window,
                  window.firstResponder === editor,
                  let enter = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [],
                        timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
                        context: nil, characters: "\r", charactersIgnoringModifiers: "\r", isARepeat: false, keyCode: 36)
            else { throw LaunchError("The address field must own focus on a new tab") }
            if operation == "enter-address" {
                editor.insertText(text, replacementRange: NSRange(location: 0, length: editor.string.utf16.count))
            } else if editor.string != text {
                throw LaunchError("The reviewed address must match the requested fixture")
            }
            window.sendEvent(enter)
            return page.key.tab
        case "restart-retry":
            guard let page = state.current, page.key == key, page.needsRestore, page.load == .failed else {
                throw LaunchError("No failed restart for this tab")
            }
            state.retry(page)
        case "split":
            guard let key, state.locate(key) != nil else { throw LaunchError("Missing peer") }
            state.split(with: key)
        case "unlink": state.unlink()
        case "keep":
            guard let key, let page = state.locate(key)?.page, let text, let keep = ProductKeep(rawValue: text)
            else { throw LaunchError("Invalid Keep option") }
            state.setKeep(keep, for: page)
        case "library-save":
            guard let page = state.current, page.key == key else {
                throw LaunchError(state.notice?.text ?? "Unable to save page")
            }
            let saved = saveLinkOnly(page) ? finishSave(page, linkOnly: true) : save(page)
            guard saved else { throw LaunchError(state.notice?.text ?? "Unable to save page") }
            return state.current?.key.tab ?? ""
        case "library-open":
            guard let id, let item = UUID(uuidString: id), state.entries.contains(where: { $0.id == item })
            else { throw LaunchError("No such library item") }
            state.reopen(item)
        case "library-retry":
            guard let page = state.current, page.key == key, page.savedID != nil,
                  page.failure != nil else { throw LaunchError("No failed library item") }
            state.retry(page)
        default: return nil
        }
        refresh(.page)
        return state.current?.key.tab ?? ""
    }
}
#endif
