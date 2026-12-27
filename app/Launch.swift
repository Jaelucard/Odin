import Foundation

struct LaunchError: LocalizedError {
    let message: String
    init(_ message: String) { self.message = message }
    var errorDescription: String? { message }
}

struct LaunchOptions {
    enum Window: String { case minimal, full }
    enum Mode: String { case browser, simulated, benchmark, workflow }
    let window: Window
    let mode: Mode
    let automatic: Bool
    let size: CGSize
    let profile: URL?
    let fixtureOrigin: String?
    let unclassifiedPages: Bool

    init(_ args: [String], hasProduct: Bool) throws {
        var values: [String: String] = [:]
        var flags = Set<String>()
        var urls = [String]()
        var iter = args.makeIterator()
        while let key = iter.next() {
            switch key {
            case "--bench", "--simulate", "--ui-smoke", "--minimal", "--resume-workflow", "--unclassified-pages":
                guard flags.insert(key).inserted else { throw LaunchError("Repeated flag \(key)") }
            case "--window", "--profile-dir", "--policy", "--width", "--height", "--url", "--workflow-origin":
                guard let value = iter.next(), !value.hasPrefix("--"), !value.isEmpty else {
                    throw LaunchError("Missing value for \(key)")
                }
                if key == "--url" { urls.append(value) }
                else if values.updateValue(value, forKey: key) != nil { throw LaunchError("Repeated \(key)") }
            case "-NSDocumentRevisionsDebugMode", "-ApplePersistenceIgnoreState":
                _ = iter.next()
            default:
                if !key.hasPrefix("-psn_") { throw LaunchError("Unknown launch option \(key)") }
            }
        }
        let bench = flags.contains("--bench")
        let simulated = flags.contains("--simulate")
        let workflow = values["--workflow-origin"]
        let resume = flags.contains("--resume-workflow")
        unclassifiedPages = flags.contains("--unclassified-pages")
        guard !unclassifiedPages || workflow != nil else {
            throw LaunchError("An isolated workflow is required for unclassified page tests")
        }
        if let workflow {
            guard !simulated, !bench, let port = URLComponents(string: workflow)?.port,
                  (1...65535).contains(port), workflow == "http://127.0.0.1:\(port)" else {
                throw LaunchError("Workflow checks require a dedicated loopback origin")
            }
        } else if resume { throw LaunchError("Only a fixture workflow can reuse its own profile") }
        guard !bench || (!simulated && urls.isEmpty && !flags.contains("--ui-smoke")) else {
            throw LaunchError("Benchmarks require a clean, live window")
        }
        guard !flags.contains("--ui-smoke") || simulated else {
            throw LaunchError("Use --simulate --ui-smoke to run simulated checks")
        }
        let minimal = flags.contains("--minimal")
        let rawWindow = values["--window"] ?? (minimal || !hasProduct ? "minimal" : "full")
        guard let window = Window(rawValue: rawWindow),
              window != .full || (hasProduct && !minimal && urls.isEmpty),
              (!simulated && workflow == nil) || window == .full else {
            throw LaunchError("Window unavailable. Use --minimal for --url, or --simulate for UI tests.")
        }
        let policy = values["--policy"] ?? "off"
        guard ["off", "on"].contains(policy), (!simulated && workflow == nil) || policy == "off" else {
            throw LaunchError("Use --policy off or --policy on with a live engine")
        }
        guard let w = Int(values["--width"] ?? "1280"), (640...4096).contains(w),
              let h = Int(values["--height"] ?? "800"), (420...4096).contains(h) else {
            throw LaunchError("Invalid window size")
        }
        if bench || workflow != nil {
            guard let path = values["--profile-dir"], path.hasPrefix("/"), path != "/" else {
                throw LaunchError("Benchmark requires --profile-dir with a fresh absolute path")
            }
            let url = URL(fileURLWithPath: path, isDirectory: true)
            let fs = FileManager.default
            if !resume && !fs.fileExists(atPath: path) {
                try fs.createDirectory(at: url, withIntermediateDirectories: false)
            }
            let info = try url.resourceValues(forKeys: [.isDirectoryKey, .isSymbolicLinkKey])
            guard info.isDirectory == true, info.isSymbolicLink != true else {
                throw LaunchError("Refusing a profile link or non-directory")
            }
            if !resume, try !fs.contentsOfDirectory(atPath: path).isEmpty {
                throw LaunchError("Refusing a reused profile directory")
            }
            if let workflow {
                let marker = url.appendingPathComponent("odin-fixture-v1")
                // Never resume an ordinary-page test as a trusted fixture session.
                let scope = unclassifiedPages ? "ordinary pages\n" : ""
                let token = Data(("Odin synthetic session\n" + workflow + "\n" + scope).utf8)
                if resume {
                    let metadata = try marker.resourceValues(forKeys: [.isRegularFileKey, .isSymbolicLinkKey])
                    guard metadata.isRegularFile == true, metadata.isSymbolicLink != true,
                          try Data(contentsOf: marker) == token else { throw LaunchError("Wrong fixture profile") }
                } else {
                    try token.write(to: marker, options: .withoutOverwriting)
                }
            }
            profile = url
        } else {
            guard values["--profile-dir"] == nil else { throw LaunchError("Profile path is test-only") }
            profile = nil
        }
        self.window = window
        fixtureOrigin = workflow
        mode = bench ? .benchmark : (workflow != nil ? .workflow : (simulated ? .simulated : .browser))
        automatic = policy == "on"
        size = CGSize(width: w, height: h)
    }
}
