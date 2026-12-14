import Foundation
import SwiftUI
import os
#if os(macOS)
import AppKit
#endif

private let log = Logger(subsystem: "com.ubik.untitledreader", category: "sync")

/// Sync for this app (`docs/SYNC.md`, "Connecting an app"): settings, when to sync, and the
/// link between the reader's positions and the core's sync state.
@MainActor
@Observable
final class SyncManager {
    static let shared = SyncManager()

    enum Mode: String, CaseIterable, Identifiable {
        case off, folder, webdav
        var id: String { rawValue }
        var label: String {
            switch self {
            case .off: "Off"
            case .folder: "Folder"
            case .webdav: "WebDAV"
            }
        }
    }

    var mode: Mode { didSet { defaults.set(mode.rawValue, forKey: "sync.mode") } }
    /// The saved WebDAV place. Only changed by a connection that passed its test.
    private(set) var webDAVURL: String { didSet { defaults.set(webDAVURL, forKey: "sync.webdav.url") } }
    private(set) var webDAVUser: String { didSet { defaults.set(webDAVUser, forKey: "sync.webdav.user") } }
    /// The provider picked for WebDAV (a preset id) and the server typed for it, so the form
    /// shows them again.
    private(set) var webDAVPreset: String { didSet { defaults.set(webDAVPreset, forKey: "sync.webdav.preset") } }
    private(set) var webDAVServer: String { didSet { defaults.set(webDAVServer, forKey: "sync.webdav.server") } }
    /// A connection test is running.
    private(set) var checking = false
    /// What the last connection test found wrong, in plain words; shown next to the fields.
    var setupProblem: String?
    private(set) var folderName: String?
    /// The folder sync uses, for showing which suggestion is in use.
    private(set) var folderPath: String?
    private(set) var running = false
    private(set) var status = "Not synced yet"
    /// The devices sharing the library (Sync settings), this one first.
    private(set) var devices: [SyncDevice] = []

    /// This device's kind for the others' lists; never its own name.
    @MainActor static var deviceKind: String {
        #if os(macOS)
        "Mac"
        #else
        UIDevice.current.userInterfaceIdiom == .pad ? "iPad" : "iPhone"
        #endif
    }

    func refreshDevices() { devices = core?.devices() ?? [] }
    var libraryChanged = false
    /// A sync folder that also holds books, and how many: the library offers to add them.
    var booksFolder: (url: URL, count: Int)?
    /// Set when another device changed the theme; the open book follows it.
    private(set) var syncedTheme: ReadingSettings.Theme?

    @ObservationIgnored private let defaults = UserDefaults.standard
    @ObservationIgnored let core: CoreSync?
    @ObservationIgnored private var timer: Task<Void, Never>?

    private init() {
        mode = Mode(rawValue: defaults.string(forKey: "sync.mode") ?? "") ?? .off
        webDAVURL = defaults.string(forKey: "sync.webdav.url") ?? ""
        webDAVUser = defaults.string(forKey: "sync.webdav.user") ?? ""
        webDAVServer = defaults.string(forKey: "sync.webdav.server") ?? ""
        // Someone who typed an address before presets existed keeps it under "Other".
        webDAVPreset = defaults.string(forKey: "sync.webdav.preset")
            ?? (defaults.string(forKey: "sync.webdav.url")?.isEmpty == false ? SyncPreset.otherID : "nextcloud")
        let device: String
        if let d = defaults.string(forKey: "sync.device") {
            device = d
        } else {
            device = UUID().uuidString.lowercased()
            defaults.set(device, forKey: "sync.device")
        }
        let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        core = CoreSync(statePath: base.appendingPathComponent("sync-state.txt").path, device: device)
        let folder = resolveFolder()
        folderName = folder?.lastPathComponent
        folderPath = folder?.standardizedFileURL.path
        // Remember the place in use before this version, so changing it later joins the library.
        if defaults.string(forKey: Self.placeKey) == nil {
            switch mode {
            case .folder: if let folderPath { defaults.set("folder:" + folderPath, forKey: Self.placeKey) }
            case .webdav: if !webDAVURL.isEmpty { defaults.set("webdav:" + webDAVURL + "\n" + webDAVUser, forKey: Self.placeKey) }
            case .off: break
            }
        }
        startAutomaticICloud()
    }

    // MARK: Values from the reader

    func positionKey(for book: CoreBook, fileName: String) -> String {
        CoreSync.bookKey(identifier: book.info.identifier, fileName: fileName)
    }

    func positionChanged(key: String, spine: Int, progression: Double) {
        core?.set(key, CoreSync.positionValue(spine: spine, progression: progression))
    }

    func syncedPosition(key: String) -> (spine: Int, progression: Double)? {
        guard mode != .off, let v = core?.get(key) else { return nil }
        return CoreSync.parsePosition(v)
    }

    /// Highlights and notes live in the sync state with sync on or off; with sync on they reach
    /// the other devices. The core waits while a sync runs, so calls go to a queue of their own,
    /// one at a time and in order, and the answer comes back on the main actor.
    @ObservationIgnored private let annotationQueue = DispatchQueue(label: "com.ubik.untitledreader.annotations")

    func annotations(book: CoreBook, key: String, spine: Int, message: String, done: @escaping @MainActor (String) -> Void) {
        guard let core else { return }
        let time = Date.now
        annotationQueue.async {
            guard let answer = core.annotations(book: book, key: key, spine: spine, message: message, time: time) else { return }
            Task { @MainActor in done(answer) }
        }
    }

    func themeChanged(_ theme: ReadingSettings.Theme) {
        core?.set("setting/theme", theme.rawValue)
    }

    // MARK: Folder

    private static let bookmarkKey = "sync.folder.bookmark"

    /// Uses a folder the person picked: tests it, and saves it only if sync can use it. With
    /// `makeReaderFolder`, sync uses a "Reader" folder inside it (made if needed), so it never
    /// mixes with the person's own files.
    func chooseFolder(_ url: URL, makeReaderFolder: Bool = false) {
        guard !checking, let core else { return }
        #if os(macOS)
        let options: URL.BookmarkCreationOptions = [.withSecurityScope]
        #else
        let options: URL.BookmarkCreationOptions = []
        #endif
        checking = true
        setupProblem = nil
        Task.detached(priority: .userInitiated) {
            let (check, folder, bookmark) = SyncManager.testFolder(url, makeReaderFolder: makeReaderFolder,
                                                                   options: options, core: core)
            let books = SyncManager.countBooks(url)
            await MainActor.run {
                // The picked folder holds books: offer to add them to this device too.
                if check.ok, books > 0 { self.booksFolder = (url, books) }
                self.checking = false
                guard check.ok, let folder, let bookmark else {
                    self.setupProblem = check.message ?? "This folder can't be used for sync."
                    return
                }
                self.defaults.set(bookmark, forKey: Self.bookmarkKey)
                let same = folder.standardizedFileURL.path == url.standardizedFileURL.path
                self.defaults.set(same ? "" : folder.lastPathComponent, forKey: Self.subfolderKey)
                self.folderName = folder.lastPathComponent
                self.folderPath = folder.standardizedFileURL.path
                self.mode = .folder
                self.placeSaved("folder:" + folder.standardizedFileURL.path)
            }
        }
    }

    // MARK: iCloud without setup

    private static let automaticKey = "sync.icloud.automatic"
    /// The Sync folder in the app's own iCloud space, when iCloud is on and the app is signed
    /// for it. Set once found; stays nil on builds without iCloud.
    @ObservationIgnored private var automaticFolder: URL?
    /// Sync runs in the app's own iCloud space, chosen without asking.
    var usesAutomaticICloud: Bool { mode == .folder && defaults.bool(forKey: Self.automaticKey) }

    /// Sync on Apple devices needs no setup: with iCloud on, a device that never chose a place
    /// uses the app's own iCloud space, and so does one that chose a folder in iCloud Drive
    /// (same cloud, and now every Apple device meets there). Any other choice is kept.
    func startAutomaticICloud() {
        guard let core else { return }
        Task.detached(priority: .utility) {
            guard let container = FileManager.default.url(forUbiquityContainerIdentifier: nil) else { return }
            let folder = container.appendingPathComponent("Documents/Sync", isDirectory: true)
            try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            guard core.checkFolder(folder.path).ok else { return }
            await MainActor.run { self.adoptAutomatic(folder) }
        }
    }

    private func adoptAutomatic(_ folder: URL) {
        automaticFolder = folder
        let neverChosen = defaults.object(forKey: "sync.mode") == nil
        let inICloudDrive = mode == .folder && (folderPath ?? "").contains("/Mobile Documents/com~apple~CloudDocs")
        guard usesAutomaticICloud || neverChosen || inICloudDrive else { return }
        defaults.set(true, forKey: Self.automaticKey)
        folderName = "iCloud"
        folderPath = folder.standardizedFileURL.path
        if mode != .folder { mode = .folder }
        placeSaved("icloud:app")
    }

    /// Makes the Reader folder if asked, runs the connection test and makes the bookmark, all
    /// while the folder is open to the app. Runs off the main thread.
    nonisolated private static func testFolder(_ url: URL, makeReaderFolder: Bool, options: URL.BookmarkCreationOptions,
                                               core: CoreSync) -> (SyncCheck, URL?, Data?) {
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        var folder = url
        let fm = FileManager.default
        // Sync keeps its own folder and never mixes its files with the person's books: a folder
        // that is a sync folder is used as it is; one holding a sync folder (iCloud Drive with
        // "Untitled Reader Sync" in it) uses that; anything else that isn't empty gets a
        // "Reader" folder inside.
        let children = (try? fm.contentsOfDirectory(at: url, includingPropertiesForKeys: nil, options: [.skipsHiddenFiles])) ?? []
        if !isSyncFolder(url), let existing = syncChild(children) {
            folder = existing
        } else if !isSyncFolder(url) && (makeReaderFolder || !children.isEmpty) {
            folder = url.appendingPathComponent("Reader", isDirectory: true)
            do {
                try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            } catch {
                return (.failure("Couldn't make the Reader folder: \(error.localizedDescription)"), nil, nil)
            }
        }
        let check = core.checkFolder(folder.path)
        guard check.ok else { return (check, nil, nil) }
        do {
            // The bookmark is for the folder the person picked (the one the system opened to the
            // app); the sync folder inside it is kept as a path under it.
            return (check, folder, try url.bookmarkData(options: options))
        } catch {
            return (.failure("This folder can't be used: \(error.localizedDescription)"), nil, nil)
        }
    }

    /// The sync folder among a folder's children. "Reader" (the name every app uses at the top
    /// of a cloud drive) wins when there are several, so all devices meet in the same one.
    nonisolated private static func syncChild(_ children: [URL]) -> URL? {
        let found = children.filter(isSyncFolder).sorted { $0.lastPathComponent < $1.lastPathComponent }
        return found.first { $0.lastPathComponent == "Reader" } ?? found.first
    }

    /// A sync folder has the core's "devices" folder in it.
    nonisolated private static func isSyncFolder(_ url: URL) -> Bool {
        var dir: ObjCBool = false
        return FileManager.default.fileExists(atPath: url.appendingPathComponent("devices").path, isDirectory: &dir) && dir.boolValue
    }

    /// The sync folder's name inside a books folder picked before sync made its own: an existing
    /// sync folder there, else a new "Reader" folder. Nil when the folder needs none.
    nonisolated static func ownFolder(in picked: URL) -> String? {
        let scoped = picked.startAccessingSecurityScopedResource()
        defer { if scoped { picked.stopAccessingSecurityScopedResource() } }
        guard holdsBooks(picked), !isSyncFolder(picked) else { return nil }
        let children = (try? FileManager.default.contentsOfDirectory(at: picked, includingPropertiesForKeys: nil, options: [.skipsHiddenFiles])) ?? []
        if let existing = syncChild(children) { return existing.lastPathComponent }
        let made = picked.appendingPathComponent("Reader", isDirectory: true)
        guard (try? FileManager.default.createDirectory(at: made, withIntermediateDirectories: true)) != nil else { return nil }
        return "Reader"
    }

    /// How many EPUB and PDF books are in a folder and its folders (cloud-only ones counted).
    nonisolated static func countBooks(_ url: URL) -> Int {
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        let found = Importer.find([url])
        return found.books.count + found.pdfs.count
    }

    /// Book files directly in a folder: such a folder is someone's library, not a sync folder.
    nonisolated static func holdsBooks(_ url: URL) -> Bool {
        let names = (try? FileManager.default.contentsOfDirectory(atPath: url.path)) ?? []
        let kinds: Set<String> = ["epub", "pdf", "mobi", "azw3", "azw", "cbz", "fb2"]
        return names.contains { kinds.contains(URL(fileURLWithPath: $0.replacingOccurrences(of: ".icloud", with: "")).pathExtension.lowercased()) }
    }

    private func resolveFolder() -> URL? { resolvePlace()?.sync }

    /// The folder the person picked (opened to the app) and the sync folder in it.
    private func resolvePlace() -> (picked: URL, sync: URL)? {
        if usesAutomaticICloud { return automaticFolder.map { ($0, $0) } }
        guard let data = defaults.data(forKey: Self.bookmarkKey) else { return nil }
        #if os(macOS)
        let options: URL.BookmarkResolutionOptions = [.withSecurityScope]
        #else
        let options: URL.BookmarkResolutionOptions = []
        #endif
        var stale = false
        guard let picked = try? URL(resolvingBookmarkData: data, options: options, relativeTo: nil, bookmarkDataIsStale: &stale) else { return nil }
        let sub = defaults.string(forKey: Self.subfolderKey) ?? ""
        return (picked, sub.isEmpty ? picked : picked.appendingPathComponent(sub, isDirectory: true))
    }

    /// The sync folder's name inside the picked folder ("" when it is the picked folder).
    private static let subfolderKey = "sync.folder.sub"

    // MARK: WebDAV

    /// Tests a WebDAV place and saves it only if sync can use it. `server` and `address` are
    /// used as the preset needs them; an empty password keeps the one in the Keychain.
    func connect(preset: String, server: String, address: String, user: String, password typed: String) {
        guard !checking, let core else { return }
        setupProblem = nil
        let user = user.trimmingCharacters(in: .whitespacesAndNewlines)
        let typedAddress = preset == SyncPreset.otherID ? address : server
        let answer = CoreSync.presetAddress(id: preset, server: typedAddress, user: user)
        guard answer.ok, let url = answer.address else {
            setupProblem = answer.message ?? "Check the server address."
            return
        }
        let password = typed.isEmpty ? (SyncPassword.read(user: user) ?? "") : typed
        checking = true
        Task.detached(priority: .userInitiated) {
            let check = core.checkWebDAV(url: url, user: user, password: password)
            await MainActor.run {
                self.checking = false
                guard check.ok else {
                    self.setupProblem = check.message ?? "Couldn't connect to the server."
                    return
                }
                if !SyncPassword.save(password, user: user) {
                    self.setupProblem = "The password can't be kept in the Keychain."
                    return
                }
                self.webDAVPreset = preset
                self.webDAVServer = preset == SyncPreset.otherID ? "" : server.trimmingCharacters(in: .whitespacesAndNewlines)
                self.webDAVURL = url
                self.webDAVUser = user
                self.mode = .webdav
                self.placeSaved("webdav:" + url + "\n" + user)
            }
        }
    }

    /// After a place passed its test and was saved: if it differs from the last one, this
    /// device's entries go up to it again (join_library); then sync.
    private func placeSaved(_ place: String) {
        if !place.hasPrefix("icloud:") { defaults.set(false, forKey: Self.automaticKey) }
        let previous = defaults.string(forKey: Self.placeKey)
        defaults.set(place, forKey: Self.placeKey)
        if let previous, previous != place {
            core?.joinLibrary()
        }
        libraryChanged = false
        syncNow()
    }

    private static let placeKey = "sync.place"

    #if os(macOS)
    // MARK: Suggested places (Mac)

    /// Cloud folders on this Mac, offered at the top of Sync.
    private(set) var suggestions: [FoundFolder] = []

    func findSuggestions() {
        Task.detached(priority: .utility) {
            let found = SyncManager.cloudFolders()
            await MainActor.run { self.suggestions = found }
        }
    }

    func isInUse(_ found: FoundFolder) -> Bool {
        guard mode == .folder, let folderPath else { return false }
        let root = URL(fileURLWithPath: found.root, isDirectory: true).standardizedFileURL.path
        return folderPath == root || folderPath == URL(fileURLWithPath: found.path).standardizedFileURL.path
    }

    /// The core's list, plus the same places in the person's real home folder: the app is
    /// sandboxed, so HOME (where the core looks) is the app's own container.
    nonisolated static func cloudFolders() -> [FoundFolder] {
        var found = CoreSync.findFolders()
        guard let pw = getpwuid(getuid()), let dir = pw.pointee.pw_dir else { return found }
        let home = URL(fileURLWithPath: String(cString: dir), isDirectory: true)
        found += folders(in: home, existing: Set(found.map(\.root)))
        return found
    }

    /// The Mac's cloud folders under `home` that aren't in `existing` (same order as the core:
    /// iCloud Drive first, then by how many people use them).
    nonisolated static func folders(in home: URL, existing: Set<String> = []) -> [FoundFolder] {
        let fm = FileManager.default
        var out: [FoundFolder] = []
        var seen = existing
        func add(_ provider: String, _ name: String, _ url: URL) {
            var isDir: ObjCBool = false
            guard fm.fileExists(atPath: url.path, isDirectory: &isDir), isDir.boolValue, !seen.contains(url.path) else { return }
            seen.insert(url.path)
            out.append(FoundFolder(provider: provider, name: name, root: url.path,
                                   path: url.appendingPathComponent("Reader", isDirectory: true).path))
        }
        add("icloud", "iCloud Drive", home.appendingPathComponent("Library/Mobile Documents/com~apple~CloudDocs", isDirectory: true))
        let cloud = home.appendingPathComponent("Library/CloudStorage", isDirectory: true)
        let names = ((try? fm.contentsOfDirectory(atPath: cloud.path)) ?? []).sorted()
        for n in names where n == "OneDrive-Personal" { add("onedrive", "OneDrive", cloud.appendingPathComponent(n)) }
        for n in names where n.hasPrefix("OneDrive-") && n != "OneDrive-Personal" {
            add("onedrive-business", "OneDrive (\(n.dropFirst("OneDrive-".count)))", cloud.appendingPathComponent(n))
        }
        for n in names where n.hasPrefix("GoogleDrive-") {
            for drive in ["My Drive", "Meine Ablage"] { add("googledrive", "Google Drive", cloud.appendingPathComponent(n).appendingPathComponent(drive)) }
        }
        for n in names where n == "Dropbox" || n.hasPrefix("Dropbox-") { add("dropbox", "Dropbox", cloud.appendingPathComponent(n)) }
        add("dropbox", "Dropbox", home.appendingPathComponent("Dropbox", isDirectory: true))
        for n in names where n.hasPrefix("Box-") { add("box", "Box", cloud.appendingPathComponent(n)) }
        add("pcloud", "pCloud", home.appendingPathComponent("pCloud Drive", isDirectory: true))
        return out
    }
    #endif

    var hasPassword: Bool { SyncPassword.read(user: webDAVUser) != nil }

    // MARK: Running

    /// Syncs every 5 minutes while the app is in front.
    func appBecameActive() {
        syncNow()
        timer?.cancel()
        timer = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(300))
                self?.syncNow()
            }
        }
    }

    func appWentToBackground() {
        timer?.cancel()
        timer = nil
    }

    func syncNow() {
        guard mode != .off, !running, let core else { return }
        let job: @Sendable () -> SyncOutcome
        switch mode {
        case .off:
            return
        case .folder:
            guard var (picked, folder) = resolvePlace() else {
                status = "Choose a folder to sync with."
                return
            }
            // Set up before sync made its own folder (the books folder itself was picked):
            // move sync into its own folder there, and offer the books to the library.
            if folder == picked, let sub = SyncManager.ownFolder(in: picked) {
                defaults.set(sub, forKey: Self.subfolderKey)
                folder = picked.appendingPathComponent(sub, isDirectory: true)
                folderName = sub
                folderPath = folder.standardizedFileURL.path
                let n = SyncManager.countBooks(picked)
                if n > 0 { booksFolder = (picked, n) }
            }
            let (scope, target) = (picked, folder)
            job = {
                let scoped = scope.startAccessingSecurityScopedResource()
                defer { if scoped { scope.stopAccessingSecurityScopedResource() } }
                // Set up before sync made its own folder: never write into someone's books.
                if SyncManager.holdsBooks(target) {
                    return .failure("This folder holds your books. Choose it again, or iCloud Drive, and sync makes its own folder there.")
                }
                return core.runFolder(target.path)
            }
        case .webdav:
            let (url, user) = (webDAVURL, webDAVUser)
            guard !url.isEmpty, let password = SyncPassword.read(user: user) else {
                status = "Enter the server address, user name and password."
                return
            }
            job = { core.runWebDAV(url: url, user: user, password: password) }
        }
        core.nameDevice(Self.deviceKind)
        running = true
        status = "Syncing…"
        let books = bookFiles()
        Task.detached(priority: .utility) {
            let outcome = job()
            if outcome.ok { SyncManager.importLocalPositions(core: core, books: books) }
            await MainActor.run { self.finished(outcome) }
        }
    }

    private func finished(_ o: SyncOutcome) {
        running = false
        refreshDevices()
        if o.ok {
            let devices = o.devices ?? 1
            let time = Date.now.formatted(date: .omitted, time: .shortened)
            status = "Last synced \(time) · \(devices) \(devices == 1 ? "device" : "devices")"
            if o.newerApp == true { status = "Another device uses a newer version of the app; update to sync everything." }
            if let raw = core?.get("setting/theme"), let theme = ReadingSettings.Theme(rawValue: raw) {
                var s = Positions.settings()
                Positions.themeChosen = true
                if s.theme != theme {
                    s.theme = theme
                    Positions.saveSettings(s)
                }
                syncedTheme = theme
            }
        } else if o.error == "libraryChanged" {
            status = "This folder holds a different library."
            libraryChanged = true
        } else {
            status = o.message ?? "Sync failed."
            #if DEBUG
            log.debug("sync failed: \(o.error ?? "?", privacy: .public)")
            #endif
        }
    }

    func joinLibrary() {
        core?.joinLibrary()
        libraryChanged = false
        syncNow()
    }

    func turnOff() {
        libraryChanged = false
        mode = .off
        defaults.set(false, forKey: Self.automaticKey)
        status = "Sync is off."
    }

    private func bookFiles() -> [URL] {
        let files = (try? FileManager.default.contentsOfDirectory(at: Library.folder, includingPropertiesForKeys: nil)) ?? []
        return files.filter { $0.pathExtension.lowercased() == "epub" }
    }

    /// Positions saved before sync was on go out, unless another device has a newer one.
    nonisolated private static func importLocalPositions(core: CoreSync, books: [URL]) {
        for url in books {
            let id = url.lastPathComponent
            guard let saved = Positions.position(for: id), let book = try? CoreBook(path: url.path) else { continue }
            let key = CoreSync.bookKey(identifier: book.info.identifier, fileName: id)
            core.importValue(key, CoreSync.positionValue(spine: saved.spine, progression: saved.progression))
        }
    }
}

struct SyncSettingsView: View {
    @Bindable var sync = SyncManager.shared
    @State private var presets = CoreSync.presets()
    // What the person is typing; saved only when the connection test passes.
    @State private var preset = SyncPreset.otherID
    @State private var server = ""
    @State private var address = ""
    @State private var user = ""
    @State private var password = ""
    @State private var choosingFolder = false
    @Environment(\.dismiss) private var dismiss
    @Environment(\.look) private var look

    private var current: SyncPreset? { presets.first { $0.id == preset } }
    /// "Other WebDAV server" (or no presets at all): the person types the whole address.
    private var typesAddress: Bool { current == nil || preset == SyncPreset.otherID }
    private var rowBackground: Color? { look.glass ? nil : look.surfaceColor }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    Picker("Sync", selection: $sync.mode) {
                        ForEach(SyncManager.Mode.allCases) { Text($0.label).tag($0) }
                    }
                    .pickerStyle(.segmented)
                } footer: {
                    Text("Syncs your reading positions and theme between your devices through storage you choose. Books are not copied.")
                }
                .listRowBackground(rowBackground)

                #if os(macOS)
                if sync.mode != .webdav && !sync.suggestions.isEmpty {
                    suggestionsSection
                }
                #endif

                if sync.mode == .folder {
                    Section {
                        LabeledContent("Folder", value: sync.folderName ?? "None")
                        Button("Choose Folder…") { choosingFolder = true }
                            .disabled(sync.checking)
                        checkingRow("Testing the folder…")
                        problemRow
                    } footer: {
                        Text("Pick a folder in iCloud Drive, or one that Dropbox, OneDrive, Nextcloud or Syncthing keeps in sync. Use the same folder on every device.")
                    }
                    .listRowBackground(rowBackground)
                }

                if sync.mode == .webdav {
                    webDAVSection
                }

                if sync.mode != .off {
                    Section {
                        LabeledContent("Status") {
                            HStack {
                                if sync.running { ProgressView().controlSize(.small) }
                                Text(sync.status)
                            }
                        }
                        Button("Sync Now") { sync.syncNow() }
                            .disabled(sync.running || sync.checking)
                    }
                    .listRowBackground(rowBackground)

                    Section {
                        let others = sync.devices.filter { !$0.isThis }
                        if others.isEmpty {
                            Text("No other devices yet. Set up sync on another device with the same place.")
                                .foregroundStyle(.secondary)
                        }
                        ForEach(others) { d in
                            LabeledContent(d.name, value: "Active \(d.ago.lowercased())")
                        }
                    } header: {
                        Text("Other Devices")
                    } footer: {
                        Text("When each device last turned a page or made a note, as far as this device has synced.")
                    }
                    .listRowBackground(rowBackground)
                }
            }
            .formStyle(.grouped)
            .navigationTitle("Sync")
            .toolbar {
                ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } }
            }
            .fileImporter(isPresented: $choosingFolder, allowedContentTypes: [.folder]) { result in
                if case .success(let url) = result { sync.chooseFolder(url) }
            }
            .alert("This folder holds a different library. Sync with it?", isPresented: $sync.libraryChanged) {
                Button("Sync with This Folder") { sync.joinLibrary() }
                Button("Turn Off Sync", role: .cancel) { sync.turnOff() }
            }
            .onAppear {
                sync.refreshDevices()
                preset = sync.webDAVPreset
                server = sync.webDAVServer
                address = sync.webDAVURL
                user = sync.webDAVUser
                sync.setupProblem = nil
                #if os(macOS)
                sync.findSuggestions()
                #endif
            }
            .onChange(of: sync.mode) { sync.setupProblem = nil }
            .onChange(of: preset) { sync.setupProblem = nil }
        }
        #if os(macOS)
        .frame(minWidth: 460, minHeight: 360)
        #endif
    }

    // MARK: WebDAV

    private var webDAVSection: some View {
        Section {
            if !presets.isEmpty {
                Picker("Provider", selection: $preset) {
                    ForEach(presets) { Text($0.name).tag($0.id) }
                }
            }
            if typesAddress {
                TextField("Server address", text: $address, prompt: Text("https://cloud.example.org/remote.php/dav/files/NAME/Reader/"))
                    .textContentType(.URL)
                    .autocorrectionDisabled()
                    #if os(iOS)
                    .keyboardType(.URL)
                    .textInputAutocapitalization(.never)
                    #endif
            } else if current?.needsServer == true {
                TextField("Server", text: $server, prompt: Text("cloud.example.com"))
                    .textContentType(.URL)
                    .autocorrectionDisabled()
                    #if os(iOS)
                    .keyboardType(.URL)
                    .textInputAutocapitalization(.never)
                    #endif
            }
            TextField(current?.userLabel ?? "User name", text: $user)
                .textContentType(.username)
                .autocorrectionDisabled()
                #if os(iOS)
                .textInputAutocapitalization(.never)
                #endif
            SecureField("Password", text: $password,
                        prompt: Text(user == sync.webDAVUser && sync.hasPassword ? "Saved in the Keychain" : "Password"))
                .textContentType(.password)
            HStack(spacing: 12) {
                Button("Connect") {
                    sync.connect(preset: typesAddress ? SyncPreset.otherID : preset, server: server, address: address,
                                 user: user, password: password)
                    password = ""
                }
                .disabled(!canConnect)
                if sync.checking {
                    ProgressView().controlSize(.small)
                    Text("Testing the connection…").foregroundStyle(look.secondaryColor)
                }
            }
            problemRow
        } footer: {
            Text(((current?.help).map { $0 + " " } ?? "") + "The password stays in this device's Keychain.")
        }
        .listRowBackground(rowBackground)
    }

    private var canConnect: Bool {
        if sync.checking || sync.running { return false }
        if user.trimmingCharacters(in: .whitespaces).isEmpty { return false }
        if typesAddress { return !address.trimmingCharacters(in: .whitespaces).isEmpty }
        if current?.needsServer == true { return !server.trimmingCharacters(in: .whitespaces).isEmpty }
        return true
    }

    // MARK: Test results

    @ViewBuilder private func checkingRow(_ text: String) -> some View {
        if sync.checking {
            HStack(spacing: 8) {
                ProgressView().controlSize(.small)
                Text(text).foregroundStyle(look.secondaryColor)
            }
        }
    }

    /// What the connection test found wrong, in plain words (an icon as well as words, never
    /// colour alone).
    @ViewBuilder private var problemRow: some View {
        if let problem = sync.setupProblem {
            Label {
                Text(problem).foregroundStyle(look.textColor)
            } icon: {
                Image(systemName: "exclamationmark.triangle").foregroundStyle(look.accentColor)
            }
            .accessibilityElement(children: .combine)
            .accessibilityLabel("Problem: \(problem)")
        }
    }

    // MARK: Suggested places (Mac)

    #if os(macOS)
    private var suggestionsSection: some View {
        Section {
            ForEach(sync.suggestions) { found in
                HStack(spacing: 12) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(found.name).foregroundStyle(look.textColor)
                        Text(found.root)
                            .font(.caption)
                            .foregroundStyle(look.secondaryColor)
                            .lineLimit(1)
                            .truncationMode(.middle)
                    }
                    Spacer()
                    if sync.isInUse(found) {
                        Text("In use").foregroundStyle(look.secondaryColor)
                    } else {
                        Button("Use") { use(found) }
                            .disabled(sync.checking)
                            .accessibilityLabel("Use \(found.name)")
                    }
                }
                .accessibilityElement(children: .contain)
                .accessibilityLabel("\(found.name), \(found.root)")
            }
            if sync.mode != .folder { checkingRow("Testing the folder…"); problemRow }
        } header: {
            Text("Found on This Mac")
        } footer: {
            Text("Click Use, then Open to allow it. Sync keeps its files in a folder named Reader inside.")
        }
        .listRowBackground(rowBackground)
    }

    /// The app is sandboxed, so the person allows the folder once: the folder picker opens
    /// already showing it.
    private func use(_ found: FoundFolder) {
        let panel = NSOpenPanel()
        panel.canChooseDirectories = true
        panel.canChooseFiles = false
        panel.allowsMultipleSelection = false
        panel.canCreateDirectories = true
        panel.directoryURL = URL(fileURLWithPath: found.root, isDirectory: true)
        panel.message = "Click Open to sync through \(found.name)."
        panel.prompt = "Open"
        guard panel.runModal() == .OK, let url = panel.url else { return }
        let root = URL(fileURLWithPath: found.root, isDirectory: true).standardizedFileURL.path
        sync.chooseFolder(url, makeReaderFolder: url.standardizedFileURL.path == root)
    }
    #endif
}
