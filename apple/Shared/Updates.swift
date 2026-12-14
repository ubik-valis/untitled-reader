import Foundation
import Observation
import ReaderCoreFFI

/// Update check for the Mac app downloaded from GitHub (never the App Store or TestFlight
/// version: those are updated by the store, Apple 2.5.2). The app runs in Apple's sandbox and
/// can't replace itself, so it only tells the person a new version is out and opens its
/// download. Off until the person agrees (asked once); then once a day it fetches the newest
/// release's signed update list from GitHub (GitHub sees the address and the app version,
/// nothing else is sent), and the core checks the signature before anything is shown.
@MainActor @Observable
final class Updates {
    static let shared = Updates()

    /// Asked on first start: nil until the person has answered.
    var automatic: Bool? {
        get { defaults.object(forKey: "update.auto") as? Bool }
        set { defaults.set(newValue, forKey: "update.auto"); if newValue == true { check(now: true) } }
    }
    /// A newer signed version: its number and download address.
    var available: (version: String, url: URL)?
    var asking = false

    private let defaults = UserDefaults.standard
    private nonisolated static let latest = "https://github.com/ubik-valis/untitled-reader/releases/latest/download/"

    static var current: String { Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "0" }

    /// Only the Mac version from GitHub, and only a build with the update key.
    static var possible: Bool {
        #if os(macOS)
        let fromStore = Bundle.main.appStoreReceiptURL.map { FileManager.default.fileExists(atPath: $0.path) } ?? false
        return !fromStore && rc_update_enabled()
        #else
        return false
        #endif
    }

    func start() {
        guard Self.possible else { return }
        if automatic == nil { asking = true } else { check(now: false) }
    }

    func check(now: Bool) {
        guard Self.possible, automatic == true else { return }
        let last = defaults.double(forKey: "update.checked")
        let stamp = Date().timeIntervalSince1970
        guard now || stamp - last >= 24 * 3600 else { return }
        defaults.set(stamp, forKey: "update.checked")
        Task {
            if let found = await Self.fetch() { available = found }
        }
    }

    private nonisolated static func fetch() async -> (version: String, url: URL)? {
        let config = URLSessionConfiguration.ephemeral
        config.timeoutIntervalForRequest = 30
        config.httpAdditionalHeaders = ["User-Agent": "UntitledReader/\(await current)"]
        let session = URLSession(configuration: config)
        guard let list = URL(string: latest + "update.txt"), let sigURL = URL(string: latest + "update.txt.sig"),
              let (text, r1) = try? await session.data(from: list), (r1 as? HTTPURLResponse)?.statusCode == 200,
              let (sig, r2) = try? await session.data(from: sigURL), (r2 as? HTTPURLResponse)?.statusCode == 200
        else { return nil }
        let version = await current
        let json: String? = text.withUnsafeBytes { raw in
            let bytes = raw.bindMemory(to: UInt8.self)
            guard let out = rc_update_check(bytes.baseAddress, bytes.count, String(decoding: sig, as: UTF8.self),
                                            version, "UntitledReader-macOS-universal.zip") else { return nil }
            defer { rc_string_free(out) }
            return String(cString: out)
        }
        struct Answer: Decodable { let status: String; let version: String?; let url: String? }
        guard let json, let a = try? JSONDecoder().decode(Answer.self, from: Data(json.utf8)),
              a.status == "available", let v = a.version, let u = a.url.flatMap(URL.init(string:)),
              u.host() == "github.com"
        else { return nil }
        return (v, u)
    }
}
