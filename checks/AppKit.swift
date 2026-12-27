import AppKit

private struct Example: Decodable {
    let command: PageCommand
}

@main
enum AppKitContractCheck {
    @MainActor static func main() throws {
        _ = NSApplication.shared
        let data = try Data(contentsOf: URL(fileURLWithPath: "shared/examples.json"))
        let command = try JSONDecoder().decode(Example.self, from: data).command
        precondition(command.key == PageKey(profile: "test", tab: "t1"))
        precondition(command.kind == .restore && command.generation == 2)
        let event = PageEvent(command: command, outcome: .succeeded, url: command.url)
        let reply = try JSONDecoder().decode(PageEvent.self, from: JSONEncoder().encode(event))
        precondition(reply.command.key == command.key && reply.url == command.url)
        let first = NSView(frame: NSRect(x: 0, y: 0, width: 1280, height: 720))
        let second = NSView(frame: .zero)
        let surfaces = [command.key: first, PageKey(profile: "test", tab: "t2"): second]
        precondition(surfaces[command.key] === first)
        precondition(surfaces[PageKey(profile: "other", tab: "t1")] == nil)
        precondition(surfaces.count == 2)
        print("PASS AppKit page keys and versioned command/event round trip")
    }
}
