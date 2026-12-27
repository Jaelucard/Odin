import Foundation

struct LaunchError: LocalizedError {
    let message: String
    init(_ message: String) { self.message = message }
    var errorDescription: String? { message }
}

struct LaunchOptions {
    enum Window: String { case minimal, full }
    enum Mode: String { case browser, simulated, benchmark }
    let window: Window
    let mode: Mode
    let automatic: Bool
    let size: CGSize
    let profile: URL?

    init(_ args: [String], hasProduct: Bool) throws {
        var values: [String: String] = [:]
        var flags = Set<String>()
        var urls = [String]()
        var iter = args.makeIterator()
        while let key = iter.next() {
            switch key {
            case "--bench", "--simulate", "--ui-smoke", "--minimal":
                guard flags.insert(key).inserted else { throw LaunchError("Repeated flag \(key)") }
            case "--window", "--profile-dir", "--policy", "--width", "--height", "--url":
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
              !simulated || window == .full else {
            throw LaunchError("Window unavailable. Use --minimal for --url, or --simulate for UI tests.")
        }
        let policy = values["--policy"] ?? "off"
        guard ["off", "on"].contains(policy), !simulated || policy == "off" else {
            throw LaunchError("Use --policy off or --policy on with a live engine")
        }
        guard let w = Int(values["--width"] ?? "1280"), (640...4096).contains(w),
              let h = Int(values["--height"] ?? "800"), (420...4096).contains(h) else {
            throw LaunchError("Invalid window size")
        }
        if bench {
            guard let path = values["--profile-dir"], path.hasPrefix("/"), path != "/" else {
                throw LaunchError("Benchmark requires --profile-dir with a fresh absolute path")
            }
            let url = URL(fileURLWithPath: path, isDirectory: true)
            let fs = FileManager.default
            if !fs.fileExists(atPath: path) {
                try fs.createDirectory(at: url, withIntermediateDirectories: false)
            }
            let info = try url.resourceValues(forKeys: [.isDirectoryKey, .isSymbolicLinkKey])
            guard info.isDirectory == true, info.isSymbolicLink != true,
                  try fs.contentsOfDirectory(atPath: path).isEmpty else {
                throw LaunchError("Refusing a reused profile directory or link")
            }
            profile = url
        } else {
            guard values["--profile-dir"] == nil else { throw LaunchError("Profile path is test-only") }
            profile = nil
        }
        self.window = window
        mode = bench ? .benchmark : (simulated ? .simulated : .browser)
        automatic = policy == "on"
        size = CGSize(width: w, height: h)
    }
}
