import Foundation
import SwiftUI
import os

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
    var webDAVURL: String { didSet { defaults.set(webDAVURL, forKey: "sync.webdav.url") } }
    var webDAVUser: String { didSet { defaults.set(webDAVUser, forKey: "sync.webdav.user") } }
    private(set) var folderName: String?
    private(set) var running = false
    private(set) var status = "Not synced yet"
    var libraryChanged = false
    /// Set when another device changed the theme; the open book follows it.
    private(set) var syncedTheme: ReadingSettings.Theme?

    @ObservationIgnored private let defaults = UserDefaults.standard
    @ObservationIgnored let core: CoreSync?
    @ObservationIgnored private var timer: Task<Void, Never>?

    private init() {
        mode = Mode(rawValue: defaults.string(forKey: "sync.mode") ?? "") ?? .off
        webDAVURL = defaults.string(forKey: "sync.webdav.url") ?? ""
        webDAVUser = defaults.string(forKey: "sync.webdav.user") ?? ""
        let device: String
        if let d = defaults.string(forKey: "sync.device") {
            device = d
        } else {
            device = UUID().uuidString.lowercased()
            defaults.set(device, forKey: "sync.device")
        }
        let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        core = CoreSync(statePath: base.appendingPathComponent("sync-state.txt").path, device: device)
        folderName = resolveFolder()?.lastPathComponent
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

    func themeChanged(_ theme: ReadingSettings.Theme) {
        core?.set("setting/theme", theme.rawValue)
    }

    // MARK: Folder

    private static let bookmarkKey = "sync.folder.bookmark"

    func chooseFolder(_ url: URL) {
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        #if os(macOS)
        let options: URL.BookmarkCreationOptions = [.withSecurityScope]
        #else
        let options: URL.BookmarkCreationOptions = []
        #endif
        do {
            defaults.set(try url.bookmarkData(options: options), forKey: Self.bookmarkKey)
            folderName = url.lastPathComponent
            mode = .folder
            syncNow()
        } catch {
            status = "This folder can't be used: \(error.localizedDescription)"
        }
    }

    private func resolveFolder() -> URL? {
        guard let data = defaults.data(forKey: Self.bookmarkKey) else { return nil }
        #if os(macOS)
        let options: URL.BookmarkResolutionOptions = [.withSecurityScope]
        #else
        let options: URL.BookmarkResolutionOptions = []
        #endif
        var stale = false
        return try? URL(resolvingBookmarkData: data, options: options, relativeTo: nil, bookmarkDataIsStale: &stale)
    }

    // MARK: WebDAV

    func connect(password: String) {
        webDAVURL = webDAVURL.trimmingCharacters(in: .whitespacesAndNewlines)
        if !SyncPassword.save(password, user: webDAVUser) {
            status = "The password can't be kept in the Keychain."
            return
        }
        mode = .webdav
        syncNow()
    }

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
            guard let folder = resolveFolder() else {
                status = "Choose a folder to sync with."
                return
            }
            job = {
                let scoped = folder.startAccessingSecurityScopedResource()
                defer { if scoped { folder.stopAccessingSecurityScopedResource() } }
                return core.runFolder(folder.path)
            }
        case .webdav:
            let (url, user) = (webDAVURL, webDAVUser)
            guard !url.isEmpty, let password = SyncPassword.read(user: user) else {
                status = "Enter the server address, user name and password."
                return
            }
            job = { core.runWebDAV(url: url, user: user, password: password) }
        }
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
    @State private var password = ""
    @State private var choosingFolder = false
    @Environment(\.dismiss) private var dismiss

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

                if sync.mode == .folder {
                    Section {
                        LabeledContent("Folder", value: sync.folderName ?? "None")
                        Button("Choose Folder…") { choosingFolder = true }
                    } footer: {
                        Text("Pick a folder in iCloud Drive, or one that Dropbox, OneDrive, Nextcloud or Syncthing keeps in sync. Use the same folder on every device.")
                    }
                }

                if sync.mode == .webdav {
                    Section {
                        TextField("Server address", text: $sync.webDAVURL, prompt: Text("https://cloud.example.org/remote.php/dav/files/NAME/Reader/"))
                            .textContentType(.URL)
                            .autocorrectionDisabled()
                            #if os(iOS)
                            .keyboardType(.URL)
                            .textInputAutocapitalization(.never)
                            #endif
                        TextField("User name", text: $sync.webDAVUser)
                            .textContentType(.username)
                            .autocorrectionDisabled()
                            #if os(iOS)
                            .textInputAutocapitalization(.never)
                            #endif
                        SecureField("Password", text: $password, prompt: Text(sync.hasPassword ? "Saved in the Keychain" : "Password"))
                            .textContentType(.password)
                        Button("Connect") { sync.connect(password: password.isEmpty ? (SyncPassword.read(user: sync.webDAVUser) ?? "") : password) }
                            .disabled(sync.webDAVURL.isEmpty || sync.webDAVUser.isEmpty || sync.running)
                    } footer: {
                        Text("For Nextcloud, create an app password under Settings → Security. The password stays in this device's Keychain.")
                    }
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
                            .disabled(sync.running)
                    }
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
        }
        #if os(macOS)
        .frame(minWidth: 460, minHeight: 360)
        #endif
    }
}
