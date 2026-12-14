import Foundation
import Testing
@testable import UntitledReader

/// Sync setup against the real core: presets, preset addresses, found folders and the
/// connection test (docs/SYNC-SCENARIOS.md).
@Suite struct SyncSetupTests {
    @Test func presetsComeFromTheCore() throws {
        let presets = CoreSync.presets()
        #expect(presets.count >= 10)
        let nextcloud = try #require(presets.first { $0.id == "nextcloud" })
        #expect(nextcloud.needsServer)
        #expect(!nextcloud.help.isEmpty)
        let magenta = try #require(presets.first { $0.id == "magentacloud" })
        #expect(!magenta.needsServer)
        #expect(magenta.userLabel == "E-mail address")
        #expect(presets.last?.id == SyncPreset.otherID)
    }

    @Test func parsesPresetsAndIgnoresBadJSON() {
        let json = #"[{"id":"x","name":"X","needsServer":false,"userLabel":"Login","help":"Hi","documented":true}]"#
        #expect(SyncPreset.parse(json) == [SyncPreset(id: "x", name: "X", needsServer: false, userLabel: "Login", help: "Hi", documented: true)])
        #expect(SyncPreset.parse("not json").isEmpty)
    }

    @Test func presetAddresses() {
        let ok = CoreSync.presetAddress(id: "nextcloud", server: "cloud.example.com", user: "anna m")
        #expect(ok.ok)
        #expect(ok.address == "https://cloud.example.com/remote.php/dav/files/anna%20m/Reader/")
        let missing = CoreSync.presetAddress(id: "nextcloud", server: "", user: "anna")
        #expect(!missing.ok)
        #expect(missing.message?.isEmpty == false)
        #expect(CoreSync.presetAddress(id: SyncPreset.otherID, server: "nas.local:5006/Reader", user: "").address == "https://nas.local:5006/Reader/")
    }

    @Test func parsesFoundFolders() {
        let json = #"[{"provider":"icloud","name":"iCloud Drive","root":"/Users/a/Library/Mobile Documents/com~apple~CloudDocs","path":"/Users/a/Library/Mobile Documents/com~apple~CloudDocs/Reader"}]"#
        let found = FoundFolder.parse(json)
        #expect(found.count == 1)
        #expect(found.first?.name == "iCloud Drive")
        #expect(found.first?.path.hasSuffix("/Reader") == true)
        #expect(FoundFolder.parse("[]").isEmpty)
        #expect(FoundFolder.parse("{").isEmpty)
    }

    @Test func parsesCheckAnswers() {
        #expect(SyncCheck.parse(#"{"ok":true,"createOnly":false}"#) == SyncCheck(ok: true, createOnly: false))
        let problem = SyncCheck.parse(#"{"ok":false,"error":"address","message":"Use https."}"#)
        #expect(!problem.ok)
        #expect(problem.message == "Use https.")
        #expect(!SyncCheck.parse("garbage").ok)
    }

    @Test func findsMacCloudFoldersInAHomeFolder() throws {
        let home = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
        defer { try? FileManager.default.removeItem(at: home) }
        for dir in ["Library/Mobile Documents/com~apple~CloudDocs", "Library/CloudStorage/OneDrive-Personal",
                    "Library/CloudStorage/OneDrive-Contoso", "Library/CloudStorage/GoogleDrive-a@example.com/My Drive",
                    "Library/CloudStorage/Dropbox"] {
            try FileManager.default.createDirectory(at: home.appendingPathComponent(dir), withIntermediateDirectories: true)
        }
        let found = SyncManager.folders(in: home)
        #expect(found.map(\.provider) == ["icloud", "onedrive", "onedrive-business", "googledrive", "dropbox"])
        #expect(found[2].name == "OneDrive (Contoso)")
        #expect(found.allSatisfy { $0.path == $0.root + "/Reader" })
        #expect(SyncManager.folders(in: home, existing: [found[0].root]).count == 4)
    }

    @Test func connectionTestOnAFolder() throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let core = try #require(CoreSync(statePath: dir.appendingPathComponent("state.txt").path, device: UUID().uuidString.lowercased()))
        let store = dir.appendingPathComponent("store", isDirectory: true)
        try FileManager.default.createDirectory(at: store, withIntermediateDirectories: true)
        #expect(core.checkFolder(store.path).ok)
        #expect(!core.checkFolder(dir.appendingPathComponent("state.txt").path).ok)
    }

    @Test func eachDeviceSeesTheOthersByKind() throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
        let store = dir.appendingPathComponent("store", isDirectory: true)
        try FileManager.default.createDirectory(at: store, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let mac = try #require(CoreSync(statePath: dir.appendingPathComponent("mac.txt").path, device: UUID().uuidString.lowercased()))
        let phone = try #require(CoreSync(statePath: dir.appendingPathComponent("phone.txt").path, device: UUID().uuidString.lowercased()))
        mac.nameDevice("Mac")
        phone.nameDevice("iPhone")
        for c in [mac, phone, mac] { #expect(c.runFolder(store.path).ok) }
        let list = mac.devices()
        #expect(list.map(\.name) == ["Mac", "iPhone"])
        #expect(list.map(\.isThis) == [true, false])
        #expect(list[1].ago == "Just now")
        #expect(SyncDevice.parse("garbage").isEmpty)
    }
}
