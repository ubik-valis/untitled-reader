import Foundation
import ReaderCoreFFI

/// The outcome of a sync, as the core reports it (`docs/SYNC.md`).
/// One row of the device list (`rc_sync_devices_json`).
struct SyncDevice: Decodable, Sendable, Equatable, Identifiable {
    let name: String
    let last: Double
    let ago: String
    let isThis: Bool
    var id: String { "\(name)|\(last)" }

    enum CodingKeys: String, CodingKey { case name, last, ago, isThis = "self" }

    static func parse(_ json: String) -> [SyncDevice] {
        (try? JSONDecoder().decode([SyncDevice].self, from: Data(json.utf8))) ?? []
    }
}

struct SyncOutcome: Decodable, Sendable {
    let ok: Bool
    var read: Int?
    var written: Int?
    var devices: Int?
    var newerApp: Bool?
    var error: String?
    var message: String?

    static func failure(_ message: String) -> SyncOutcome {
        SyncOutcome(ok: false, error: "storage", message: message)
    }

    static func decode(_ p: UnsafeMutablePointer<CChar>?) -> SyncOutcome {
        guard let p else { return .failure("Sync failed.") }
        defer { rc_string_free(p) }
        return (try? JSONDecoder().decode(SyncOutcome.self, from: Data(String(cString: p).utf8))) ?? .failure("Sync failed.")
    }
}

/// A WebDAV provider people pick from a list (`rc_sync_presets_json`).
struct SyncPreset: Decodable, Identifiable, Hashable, Sendable {
    let id: String
    let name: String
    /// Whether the person types a server name (Nextcloud, Seafile, other servers).
    let needsServer: Bool
    /// What the user name field is called for this provider.
    let userLabel: String
    /// One short line shown under the fields.
    let help: String
    var documented: Bool?

    /// The preset where the person types the whole address.
    static let otherID = "webdav"

    static func parse(_ json: String) -> [SyncPreset] {
        (try? JSONDecoder().decode([SyncPreset].self, from: Data(json.utf8))) ?? []
    }
}

/// A cloud folder found on this computer (`rc_sync_find_folders`). Sync uses `path`, the
/// "Reader" folder inside `root`.
struct FoundFolder: Decodable, Identifiable, Hashable, Sendable {
    let provider: String
    let name: String
    let root: String
    let path: String
    var id: String { root }

    static func parse(_ json: String) -> [FoundFolder] {
        (try? JSONDecoder().decode([FoundFolder].self, from: Data(json.utf8))) ?? []
    }
}

/// The answer of a connection test (`rc_sync_check_*`) or of `rc_sync_preset_address`.
struct SyncCheck: Decodable, Sendable, Equatable {
    let ok: Bool
    var createOnly: Bool?
    var address: String?
    var message: String?

    static func failure(_ message: String) -> SyncCheck { SyncCheck(ok: false, message: message) }

    static func parse(_ json: String) -> SyncCheck {
        (try? JSONDecoder().decode(SyncCheck.self, from: Data(json.utf8))) ?? .failure("The test didn't work. Try again.")
    }

    static func decode(_ p: UnsafeMutablePointer<CChar>?) -> SyncCheck {
        guard let p else { return .failure("The test didn't work. Try again.") }
        defer { rc_string_free(p) }
        return parse(String(cString: p))
    }
}

/// The core's sync state for this device. The handle is safe to use from several threads; the
/// `run…` calls block and must not run on the main thread.
final class CoreSync: @unchecked Sendable {
    private let handle: OpaquePointer

    init?(statePath: String, device: String) {
        guard let h = rc_sync_open(statePath, device) else { return nil }
        handle = h
    }

    deinit { rc_sync_free(handle) }

    func set(_ key: String, _ value: String?, time: Date = .now) {
        rc_sync_set(handle, key, value, CoreSync.ms(time))
    }

    /// A value from before sync was on; never replaces a newer one from another device.
    func importValue(_ key: String, _ value: String) {
        rc_sync_import(handle, key, value, 0)
    }

    func get(_ key: String) -> String? {
        guard let p = rc_sync_get(handle, key) else { return nil }
        defer { rc_string_free(p) }
        return String(cString: p)
    }

    func joinLibrary() { rc_sync_join_library(handle) }

    /// Highlights, notes and bookmarks: one message from the page script, answered with the
    /// JSON for `reader.annotations(…)` (docs/ANNOTATIONS.md).
    func annotations(book: CoreBook, key: String, spine: Int, message: String, time: Date = .now) -> String? {
        guard let p = rc_annotations(handle, book.coreHandle, key, UInt32(max(0, spine)), message, Self.ms(time)) else { return nil }
        defer { rc_string_free(p) }
        return String(cString: p)
    }

    /// Names this device for the others' lists by its kind ("iPhone", "Mac"), never the
    /// person's own device name. Writes only when it changes.
    func nameDevice(_ kind: String) { rc_sync_name_device(handle, kind, Self.ms(.now)) }

    /// The devices sharing this library, this one first.
    func devices() -> [SyncDevice] {
        guard let p = rc_sync_devices_json(handle, Self.ms(.now)) else { return [] }
        defer { rc_string_free(p) }
        return SyncDevice.parse(String(cString: p))
    }

    func runFolder(_ path: String) -> SyncOutcome {
        SyncOutcome.decode(rc_sync_run_folder(handle, path, CoreSync.ms(.now)))
    }

    func runWebDAV(url: String, user: String, password: String) -> SyncOutcome {
        SyncOutcome.decode(rc_sync_run_webdav(handle, url, user, password, CoreSync.ms(.now), webDAVSend, nil))
    }

    // MARK: Setting up

    /// Tests a folder before it is saved. Blocks: call off the main thread.
    func checkFolder(_ path: String) -> SyncCheck {
        SyncCheck.decode(rc_sync_check_folder(handle, path))
    }

    /// Tests a WebDAV place before it is saved. Blocks: call off the main thread.
    func checkWebDAV(url: String, user: String, password: String) -> SyncCheck {
        SyncCheck.decode(rc_sync_check_webdav(handle, url, user, password, webDAVSend, nil))
    }

    static func presets() -> [SyncPreset] {
        guard let p = rc_sync_presets_json() else { return [] }
        defer { rc_string_free(p) }
        return SyncPreset.parse(String(cString: p))
    }

    /// The WebDAV address for a preset: `ok` with `address`, or a `message` saying what to type.
    static func presetAddress(id: String, server: String, user: String) -> SyncCheck {
        SyncCheck.decode(rc_sync_preset_address(id, server, user))
    }

    /// Cloud folders the core finds on this computer (reads a few small files: call off the main thread).
    static func findFolders() -> [FoundFolder] {
        guard let p = rc_sync_find_folders() else { return [] }
        defer { rc_string_free(p) }
        return FoundFolder.parse(String(cString: p))
    }

    static func bookKey(identifier: String, fileName: String) -> String {
        guard let p = rc_sync_book_key(identifier, fileName) else { return "pos/file:" + fileName }
        defer { rc_string_free(p) }
        return String(cString: p)
    }

    static func positionValue(spine: Int, progression: Double) -> String {
        String(format: "%d %.5f", locale: Locale(identifier: "en_US_POSIX"), spine, min(max(progression, 0), 1))
    }

    static func parsePosition(_ v: String) -> (spine: Int, progression: Double)? {
        let parts = v.split(separator: " ")
        guard parts.count == 2, let s = Int(parts[0]), let p = Double(parts[1]), p.isFinite else { return nil }
        return (s, min(max(p, 0), 1))
    }

    static func ms(_ d: Date) -> UInt64 { UInt64(max(0, d.timeIntervalSince1970 * 1000)) }
}

/// URLSession for WebDAV: no cookies, no cache, no redirects, 30 s timeouts.
private final class WebDAVClient: NSObject, URLSessionTaskDelegate, @unchecked Sendable {
    static let shared = WebDAVClient()
    lazy var session: URLSession = {
        let c = URLSessionConfiguration.ephemeral
        c.httpShouldSetCookies = false
        c.httpCookieStorage = nil
        c.urlCache = nil
        c.timeoutIntervalForRequest = 30
        c.timeoutIntervalForResource = 60
        let version = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "0"
        c.httpAdditionalHeaders = ["User-Agent": "UntitledReader/\(version)"]
        return URLSession(configuration: c, delegate: self, delegateQueue: nil)
    }()

    func urlSession(_ session: URLSession, task: URLSessionTask, willPerformHTTPRedirection response: HTTPURLResponse,
                    newRequest request: URLRequest, completionHandler: @escaping @Sendable (URLRequest?) -> Void) {
        completionHandler(nil)
    }

    /// Sends one request and waits for the answer (called on the sync thread).
    func send(_ request: URLRequest) -> (Int, Data)? {
        final class Box: @unchecked Sendable { var result: (Int, Data)? }
        let box = Box()
        let done = DispatchSemaphore(value: 0)
        session.dataTask(with: request) { data, response, _ in
            if let http = response as? HTTPURLResponse { box.result = (http.statusCode, data ?? Data()) }
            done.signal()
        }.resume()
        done.wait()
        return box.result
    }
}

/// The core's `RcHttpSend`: one request through URLSession.
private let webDAVSend: RcHttpSend = { _, method, url, headers, body, bodyLength, response in
    guard let method, let url, let target = URL(string: String(cString: url)) else { return 1 }
    var request = URLRequest(url: target)
    request.httpMethod = String(cString: method)
    if let headers {
        for line in String(cString: headers).split(separator: "\n") {
            guard let colon = line.firstIndex(of: ":") else { continue }
            let name = String(line[..<colon])
            let value = line[line.index(after: colon)...].trimmingCharacters(in: .whitespaces)
            request.setValue(value, forHTTPHeaderField: name)
        }
    }
    if let body, bodyLength > 0 { request.httpBody = Data(bytes: body, count: bodyLength) }
    guard let (status, data) = WebDAVClient.shared.send(request) else { return 1 }
    data.withUnsafeBytes { raw in
        rc_http_respond(response, UInt16(clamping: status), raw.bindMemory(to: UInt8.self).baseAddress, data.count)
    }
    return 0
}

/// The WebDAV password in the Keychain, never anywhere else.
enum SyncPassword {
    private static let service = "com.ubik.untitledreader.webdav"

    static func read(user: String) -> String? {
        let query: [String: Any] = [kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: service,
                                    kSecAttrAccount as String: user, kSecReturnData as String: true,
                                    kSecMatchLimit as String: kSecMatchLimitOne]
        var item: CFTypeRef?
        guard SecItemCopyMatching(query as CFDictionary, &item) == errSecSuccess, let data = item as? Data else { return nil }
        return String(data: data, encoding: .utf8)
    }

    @discardableResult
    static func save(_ password: String, user: String) -> Bool {
        let match: [String: Any] = [kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: service]
        SecItemDelete(match as CFDictionary)
        guard !password.isEmpty else { return true }
        var add = match
        add[kSecAttrAccount as String] = user
        add[kSecValueData as String] = Data(password.utf8)
        add[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
        return SecItemAdd(add as CFDictionary, nil) == errSecSuccess
    }
}
