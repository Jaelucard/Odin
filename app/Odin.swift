#if canImport(AppKit)
import AppKit
import Darwin

let buildRevision = Bundle.main.object(forInfoDictionaryKey: "OdinRevision") as? String ?? "development"

@main
@MainActor
private final class Odin: NSObject, NSApplicationDelegate {
    private var host: NSWindowController?
    #if SERVO
    private var session: ManagedEngine?
    private var pipe: ControlPipe?
    private var pressure: DispatchSourceMemoryPressure?
    private var resample: DispatchSourceTimer?
    private var pressureLevel = "normal"

    private func releaseIfNeeded() {
        guard pressureLevel != "normal", let session else { return }
        #if PRODUCT && RECOVERY
        guard liveSession?.hasPendingCheckpoint != true else { return }
        #endif
        do { _ = try session.pressure(pressureLevel) }
        catch { FileHandle.standardError.write(Data("Page retained: \(error.localizedDescription)\n".utf8)) }
    }

    private func observePressure() {
        guard let data = pressure?.data else { return }
        if data.contains(.normal) {
            pressureLevel = "normal"
            resample?.cancel()
            resample = nil
            return
        }
        pressureLevel = data.contains(.critical) ? "critical" : "warning"
        guard resample == nil else { return }
        let timer = DispatchSource.makeTimerSource(queue: .main)
        timer.schedule(deadline: .now() + 5, repeating: .seconds(5))
        timer.setEventHandler { [weak self] in self?.releaseIfNeeded() }
        resample = timer
        timer.resume()
        releaseIfNeeded()
    }
    #endif
    #if RECOVERY
    private var store: DiskRecovery?
    #if PRODUCT
    private var liveSession: LiveSession?
    #endif
    #endif

    static func main() {
        if CommandLine.arguments.dropFirst().first == "--version" {
            print(buildRevision)
            return
        }
        let application = NSApplication.shared
        let delegate = Odin()
        application.setActivationPolicy(.regular)
        application.delegate = delegate
        withExtendedLifetime(delegate) { application.run() }
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        do {
            #if PRODUCT
            let product = true
            #else
            let product = false
            #endif
            let options = try LaunchOptions(Array(CommandLine.arguments.dropFirst()), hasProduct: product)
            installMenus()
            let controller: NSWindowController
            if options.mode == .simulated {
                #if PRODUCT
                controller = ProductWindowController(engine: SimulatedBrowserEngine())
                #else
                throw LaunchError("This build only includes the minimal window")
                #endif
            } else {
                #if SERVO
                controller = try liveWindow(options)
                #else
                throw LaunchError("UI check build. Run this executable with --simulate.")
                #endif
            }
            host = controller
            guard let window = controller.window else { throw LaunchError("No window was created") }
            window.setFrame(NSRect(origin: window.frame.origin, size: options.size), display: false)
            window.center()
            window.isRestorable = false
            controller.showWindow(nil)
            window.makeKeyAndOrderFront(nil)
            NSApp.activate(ignoringOtherApps: true)
            #if SERVO
            pipe?.readNext()
            #endif
        } catch {
            #if PRODUCT && RECOVERY
            liveSession?.finish()
            liveSession = nil
            #endif
            FileHandle.standardError.write(Data("Odin: \(error.localizedDescription)\n".utf8))
            exit(2)
        }
    }

    #if SERVO
    private func liveWindow(_ options: LaunchOptions) throws -> NSWindowController {
        var output: FileHandle?
        if options.mode == .benchmark || options.mode == .workflow {
            // Keep library diagnostics out of the JSONL response stream.
            let fd = dup(STDOUT_FILENO)
            guard fd >= 0, dup2(STDERR_FILENO, STDOUT_FILENO) >= 0 else {
                throw LaunchError("Cannot reserve the fixture pipe")
            }
            output = FileHandle(fileDescriptor: fd, closeOnDealloc: true)
        }
        let recovery: RecoveryPort?
        #if RECOVERY
        let root: URL
        if let profile = options.profile { root = profile }
        else {
            root = try FileManager.default.url(for: .applicationSupportDirectory, in: .userDomainMask,
                                               appropriateFor: nil, create: true)
                .appendingPathComponent("Odin/TestShell/test", isDirectory: true)
        }
        let disk = try DiskRecovery(root: root.appendingPathComponent("recovery"), enabled: options.automatic)
        store = disk
        recovery = disk
        #else
        guard !options.automatic else { throw LaunchError("This baseline has no automatic release") }
        recovery = nil
        #endif
        if let sdk = Bundle.main.object(forInfoDictionaryKey: "OdinMediaPrefix") as? String {
            let prefix = URL(fileURLWithPath: sdk)
            let cache = (options.profile ?? prefix.deletingLastPathComponent()).appendingPathComponent("gst-registry.bin")
            setenv("GST_REGISTRY_1_0", cache.path, 1)
            setenv("GST_PLUGIN_SYSTEM_PATH_1_0", sdk + "/lib/gstreamer-1.0", 1)
            setenv("GST_PLUGIN_SCANNER_1_0", sdk + "/libexec/gstreamer-1.0/gst-plugin-scanner", 1)
            setenv("GST_PLUGIN_PATH_1_0", "", 1)
        }
        let engine = try ServoEngine()
        let managed = ManagedEngine(engine: engine, recovery: recovery, automatic: options.automatic) {
            script, key, completion in engine.evaluate(script, for: key, completion: completion)
        }
        managed.rejectRestore = { engine.rejectRestore($0) }
        managed.readIdentity = { engine.readIdentity($0, generation: $1, url: $2) }
        session = managed
        let controller: NSWindowController & DrivenWindow
        if options.window == .minimal {
            engine.onEditChange = { [weak managed] key, generation, editing in
                managed?.protectInput(key, generation: generation, editing: editing)
            }
            controller = MinimalWindowController(engine: managed)
        } else {
            #if PRODUCT
            let library = options.fixtureOrigin == nil ? nil : options.profile.map {
                ProductFileLibrary(file: $0.appendingPathComponent("library-v1.json"))
            }
            let shell = ProductWindowController(engine: managed, libraryStore: library)
            shell.warnBeforeDiscardingEdits = options.mode == .browser
            managed.allowsRelease = { [weak shell] key in
                guard let page = shell?.state.locate(key), !page.tab.split else { return false }
                return page.page.protections.isEmpty && page.page.keep == .automatic && page.page.savedID == nil
            }
            shell.state.readIdentity = { managed.passive($0, generation: $1, url: $2) }
            shell.state.releasedTitle = { managed.releasedTitle($0, url: $1) }
            engine.onEditChange = { [weak shell, weak managed] key, generation, editing in
                managed?.protectInput(key, generation: generation, editing: editing)
                guard let shell, shell.state.reflectEdits(key, generation: generation, editing: editing) else { return }
                shell.tabFrameKey = ""
                shell.sessionChanged?()
            }
            shell.confirmArchive = { [weak shell] key, generation, url in
                guard let file = shell?.state.libraryStore as? ProductFileLibrary,
                      managed.mayArchive(key, generation: generation, url: url) else { return false }
                return try file.confirmsSave(key: key, generation: generation, url: url)
            }
            shell.confirmReopen = { managed.confirms($0, generation: $1, url: $2) }
            shell.onKeepChange = { managed.keep($0, generation: $1, value: $2) }
            shell.state.canRestartReload = { [weak engine, weak managed] key, generation, url in
                guard engine?.restartable(key, generation: generation, url: url) == true else { return false }
                if options.fixtureOrigin != nil && !options.unclassifiedPages {
                    return managed?.confirms(key, generation: generation, url: url) == true
                        && managed?.tabs[key]?.navigation == "get"
                }
                return true
            }
            #if RECOVERY
            if options.mode != .benchmark {
                if let origin = options.fixtureOrigin, !options.unclassifiedPages {
                    guard let manifest = Bundle.main.url(forResource: "manifest", withExtension: "json")
                    else { throw LaunchError("Missing workflow manifest") }
                    let tasks = try JSONDecoder().decode(Workload.self, from: Data(contentsOf: manifest))
                    managed.allowWorkflow(tasks, origin: origin)
                }
                let persistence = LiveSession(
                    state: shell.state,
                    disk: disk,
                    origin: options.fixtureOrigin,
                    sessionFile: root.appendingPathComponent("recovery", isDirectory: true).appendingPathComponent("odin-74657374.json")
                ) {
                    key, generation, url in
                    if options.fixtureOrigin != nil && !options.unclassifiedPages {
                        return managed.confirms(key, generation: generation, url: url)
                            && managed.tabs[key]?.navigation == "get"
                    }
                    return engine.restartable(key, generation: generation, url: url)
                }
                persistence.onNoticeChange = { [weak shell] in shell?.showNotice() }
                persistence.onReconcile = { [weak shell] in shell?.refresh(.preserve, persist: false) }
                managed.authorizeRestart = { [weak persistence] command in
                    guard let persistence else { throw LaunchError("No active session") }
                    try persistence.authorize(command)
                }
                for record in try disk.releasedPages() {
                    managed.restartedReleases[record.key] = record.url
                }
                try persistence.resume()
                liveSession = persistence
                shell.sessionChanged = { [weak persistence] in persistence?.schedule() }
                shell.beforeClose = { [weak persistence] in persistence?.finish() }
                shell.confirmCloseSession = { [weak persistence, weak shell] in
                    guard let persistence, let shell else { return true }
                    return persistence.prepareClose { error in
                        shell.chooseCloseOnSaveFailure(error.localizedDescription)
                    }
                }
                shell.refresh(.page)
            }
            #endif
            controller = shell
            #else
            throw LaunchError("Full window missing")
            #endif
        }
        if let output {
            pipe = try ControlPipe(output: output, host: controller, session: managed, engine: engine, options: options)
        }
        if options.automatic {
            let source = DispatchSource.makeMemoryPressureSource(eventMask: [.normal, .warning, .critical], queue: .main)
            source.setEventHandler { [weak self] in self?.observePressure() }
            pressure = source
            source.resume()
        }
        return controller
    }
    #endif

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { true }
    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        #if PRODUCT
        if let shell = host as? ProductWindowController, let window = shell.window,
           !shell.windowShouldClose(window) { return .terminateCancel }
        #endif
        return .terminateNow
    }
    func applicationWillTerminate(_ notification: Notification) {
        #if PRODUCT && RECOVERY
        liveSession?.finish()
        liveSession = nil
        #endif
        #if SERVO
        pressure?.cancel()
        resample?.cancel()
        pipe = nil
        #endif
        host = nil
        #if SERVO
        session = nil
        #endif
        #if RECOVERY
        store?.stop()
        #endif
    }

    private func installMenus() {
        let menu = NSMenu()
        func submenu(_ name: String) -> NSMenu {
            let sub = NSMenu(title: name)
            let item = menu.addItem(withTitle: name, action: nil, keyEquivalent: "")
            item.submenu = sub
            return sub
        }
        let app = submenu("Odin")
        app.addItem(withTitle: "About Odin", action: #selector(NSApplication.orderFrontStandardAboutPanel(_:)), keyEquivalent: "")
        app.addItem(.separator())
        app.addItem(withTitle: "Hide Odin", action: #selector(NSApplication.hide(_:)), keyEquivalent: "h")
        app.addItem(withTitle: "Quit Odin", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
        let edit = submenu("Edit")
        for (title, selector, key) in [("Undo", "undo:", "z"), ("Redo", "redo:", "Z"),
                                      ("Cut", "cut:", "x"), ("Copy", "copy:", "c"),
                                      ("Paste", "paste:", "v"), ("Select All", "selectAll:", "a")] {
            edit.addItem(withTitle: title, action: NSSelectorFromString(selector), keyEquivalent: key)
        }
        let windows = submenu("Window")
        windows.addItem(withTitle: "Minimize", action: #selector(NSWindow.performMiniaturize(_:)), keyEquivalent: "m")
        windows.addItem(withTitle: "Zoom", action: #selector(NSWindow.performZoom(_:)), keyEquivalent: "")
        windows.addItem(withTitle: "Close Window", action: #selector(NSWindow.performClose(_:)), keyEquivalent: "W")
        NSApp.windowsMenu = windows
        NSApp.mainMenu = menu
    }
}
#endif
