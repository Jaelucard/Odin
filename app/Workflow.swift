#if SERVO && PRODUCT
import AppKit

// The test process owns a new synthetic library and a loopback-only workflow.
// Drive the same product actions used by menus. No separate data model.
extension ProductWindowController {
    func workflowAction(_ operation: String, id: String?, text: String?) throws -> Any? {
        let key = id.map { PageKey(profile: "test", tab: $0) }
        switch operation {
        case "workspace":
            let pages = state.profilePages.filter { $0.screen == .web }.map { page -> [String: Any] in
                let view = engine.surface(for: page.key)
                return ["id": page.key.tab, "url": page.url, "load": page.load.rawValue,
                        "keep": page.keep.rawValue, "generation": page.generation,
                        "possibleEdits": page.protections.contains(ProductPage.editWarning),
                        "visible": state.visible.contains(where: { $0 === page }),
                        "mounted": view?.window != nil, "focused": view != nil && window?.firstResponder === view,
                        "failure": page.failure ?? ""]
            }
            return ["pages": pages, "current": state.current?.key.tab ?? "",
                    "links": state.entries.map { ["id": $0.id.uuidString, "url": $0.url] },
                    "split": state.currentTab?.split ?? false,
                    "notice": state.notice?.text ?? ""] as [String: Any]
        case "split":
            guard let key, state.locate(key) != nil else { throw LaunchError("Missing peer") }
            state.split(with: key)
        case "unlink": state.unlink()
        case "keep":
            guard let key, let page = state.locate(key)?.page, let text, let keep = ProductKeep(rawValue: text)
            else { throw LaunchError("Invalid Keep option") }
            state.setKeep(keep, for: page)
        case "library-save":
            guard let page = state.current, page.key == key, state.savePage(page)
            else { throw LaunchError(state.notice?.text ?? "Unable to save page") }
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
