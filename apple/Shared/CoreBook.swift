import Foundation
import ReaderCoreFFI

/// What the core knows about a book (`rc_book_metadata_json`).
struct BookInfo: Decodable, Sendable {
    struct SpineItem: Decodable, Sendable {
        let href: String
        let linear: Bool
        let size: UInt64
    }
    struct TocEntry: Decodable, Sendable, Identifiable {
        let title: String
        let href: String
        let children: [TocEntry]
        var id: String { href + "|" + title }
    }
    let title: String
    let authors: [String]
    let language: String
    /// The book's own identifier, to recognise it on other devices (may be empty).
    let identifier: String
    let rtl: Bool
    let fixedLayout: Bool
    let spine: [SpineItem]
    let toc: [TocEntry]
    /// The cover image's path inside the book, if it has one; its bytes come from `resource`.
    let cover: String?
    /// The series the book says it belongs to ("" when none), and its number in it.
    let series: String?
    let seriesIndex: Double?
    /// The first author for sorting, family name first ("pratchett terry").
    let authorSort: String?
}

/// The library in series order, from the core (crate::series): each series together, a
/// "Discworld · 3" line per book, and at most one "these look like one series" suggestion.
struct SeriesPlan: Decodable, Equatable {
    struct Suggestion: Decodable, Equatable {
        let key: String
        let names: [String]
        let into: String
    }
    let order: [String]
    let labels: [String: String]
    let suggestion: Suggestion?

    static let empty = SeriesPlan(order: [], labels: [:], suggestion: nil)

    /// The person's answers to earlier suggestions, in the core's form (kept in UserDefaults).
    struct Choices: Codable, Equatable {
        var combine: [String: String] = [:]
        var apart: [String] = []
    }

    struct Book: Encodable {
        let id: String
        let title: String
        let series: String
        let index: Double?
    }

    static func make(_ books: [Book], choices: Choices) -> SeriesPlan {
        guard let b = try? JSONEncoder().encode(books), let c = try? JSONEncoder().encode(choices),
              let json = rc_series_plan(String(decoding: b, as: UTF8.self), String(decoding: c, as: UTF8.self)) else { return .empty }
        defer { rc_string_free(json) }
        return (try? JSONDecoder().decode(SeriesPlan.self, from: Data(String(cString: json).utf8))) ?? .empty
    }
}

struct CoreError: LocalizedError {
    let message: String
    var errorDescription: String? { message }

    static func last(_ fallback: String) -> CoreError {
        if let e = rc_last_error() { return CoreError(message: String(cString: e)) }
        return CoreError(message: fallback)
    }
}

/// An open book in the Rust core. The handle can be used from any thread (the core locks
/// internally), so this class is `Sendable`.
final class CoreBook: @unchecked Sendable {
    /// Where the web view loads the book from. The core locks scripts to `<origin>/__reader/`.
    static let scheme = "readerbook"
    static let origin = "readerbook://book"

    private let handle: OpaquePointer
    let info: BookInfo

    init(path: String) throws {
        guard let h = rc_book_open(path, CoreBook.origin) else {
            throw CoreError.last("The book can't be opened.")
        }
        guard let json = rc_book_metadata_json(h) else {
            rc_book_free(h)
            throw CoreError.last("The book can't be read.")
        }
        defer { rc_string_free(json) }
        do {
            info = try JSONDecoder().decode(BookInfo.self, from: Data(String(cString: json).utf8))
        } catch {
            rc_book_free(h)
            throw CoreError(message: "The book's details can't be read.")
        }
        handle = h
    }

    deinit { rc_book_free(handle) }

    /// For core calls that need the book (annotations).
    var coreHandle: OpaquePointer { handle }

    /// The response for a web view request.
    func resource(path: String) -> (data: Data, mime: String)? {
        let r = rc_book_resource(handle, path)
        defer { rc_bytes_free(r) }
        guard let base = r.data else { return nil }
        let data = Data(bytes: base, count: r.len)
        let mime = r.mime.map { String(cString: $0) } ?? "application/octet-stream"
        return (data, mime)
    }

    func apply(_ settings: ReadingSettings) {
        rc_book_set_settings(handle, settings.coreString)
    }

    func totalProgression(spine: Int, progression: Double) -> Double {
        rc_book_total_progression(handle, UInt32(max(0, spine)), progression)
    }

    /// The status line for a place: the chapter's title and "Page 4 of 54 · 27%" (the same
    /// wording on every platform; it comes from the core).
    /// This device's reading speed for "time left" (learnt by the core from page turns), kept in
    /// UserDefaults between launches. Never sent anywhere.
    static var pace: String {
        get {
            guard let p = rc_pace_get() else { return "" }
            defer { rc_string_free(p) }
            return String(cString: p)
        }
        set { rc_pace_set(newValue) }
    }

    func status(spine: Int, page: Int, pages: Int, progression: Double) -> BookStatus {
        guard let json = rc_book_status_json(handle, UInt32(max(0, spine)), Int64(page), Int64(pages), progression) else {
            return BookStatus(chapter: "", status: "")
        }
        defer { rc_string_free(json) }
        return (try? JSONDecoder().decode(BookStatus.self, from: Data(String(cString: json).utf8))) ?? BookStatus(chapter: "", status: "")
    }

    /// Searches the whole book: JSON for the page's `reader.searchResults`. Call off the main thread.
    func searchJSON(_ query: String) -> String? {
        guard let json = rc_book_search(handle, query) else { return nil }
        defer { rc_string_free(json) }
        return String(cString: json)
    }

    /// The spine index for a path inside the book (fragment ignored).
    func spineIndex(of href: String) -> Int? {
        let path = href.split(separator: "#", maxSplits: 1).first.map(String.init) ?? href
        return info.spine.firstIndex { $0.href == path }
    }
}

struct BookStatus: Decodable, Equatable, Sendable {
    let chapter: String
    let status: String
}

/// A theme's name and colours, from the core (`design/STYLE.md`), so every platform matches.
struct ThemeStyle: Decodable, Sendable {
    let key: String
    let label: String
    let background: String
    let text: String
    let secondary: String
    let link: String
    let accent: String
    let bar: String

    static let all: [ThemeStyle] = {
        guard let json = rc_themes_json() else { return [] }
        defer { rc_string_free(json) }
        return (try? JSONDecoder().decode([ThemeStyle].self, from: Data(String(cString: json).utf8))) ?? []
    }()

    static func of(_ theme: ReadingSettings.Theme) -> ThemeStyle {
        all.first { $0.key == theme.rawValue }
            ?? ThemeStyle(key: "paper", label: "Paper", background: "#fbf8f2", text: "#1a1a1a", secondary: "#5a5045",
                          link: "#1d4f91", accent: "#9a4722", bar: "#f3eee4")
    }
}

/// One of the app's looks ("Paper & Shelf": Paper, Night, Nordic, Glass) with the colours of
/// the library, sheets and bars, from the core (`rc_looks_json`, design/STYLE.md).
struct LookStyle: Decodable, Sendable, Equatable {
    let key: String
    let label: String
    let dark: Bool
    let glass: Bool
    /// The page theme books open in with this look, until someone picks another.
    let page: String
    let background: String
    let surface: String
    let surfaceRaised: String
    let selected: String
    let text: String
    let secondary: String
    let accent: String
    let onAccent: String
    let separator: String
    let track: String
    let positive: String

    static let all: [LookStyle] = {
        guard let json = rc_looks_json() else { return [] }
        defer { rc_string_free(json) }
        return (try? JSONDecoder().decode([LookStyle].self, from: Data(String(cString: json).utf8))) ?? []
    }()

    static let fallback = LookStyle(
        key: "paper", label: "Paper", dark: false, glass: false, page: "sepia",
        background: "#e9e3d7", surface: "#fbf8f2", surfaceRaised: "#f3eee4", selected: "#e8dfcf",
        text: "#2b2620", secondary: "#5a5045", accent: "#9a4722", onAccent: "#ffffff",
        separator: "#d8ccb8", track: "#e2d8c6", positive: "#2f6b3f")

    static func named(_ key: String) -> LookStyle {
        all.first { $0.key == key } ?? all.first ?? fallback
    }

    var pageTheme: ReadingSettings.Theme { ReadingSettings.Theme(rawValue: page) ?? .sepia }
}

/// How pages look. Sent to the core, which serves them to the page script as CSS variables.
struct ReadingSettings: Equatable, Codable, Sendable {
    enum Theme: String, Codable, CaseIterable, Sendable { case paper, sepia, night, nordic }
    var fontSize: Double = 19
    var theme: Theme = .paper
    /// The page's text settings ("font_size=…;font=…;…"), as its "Aa" panel sends them. Empty
    /// until someone changes them there; then `fontSize` is only the old setting.
    var typography = ""

    init(fontSize: Double = 19, theme: Theme = .paper, typography: String = "") {
        self.fontSize = fontSize
        self.theme = theme
        self.typography = typography
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        fontSize = try c.decodeIfPresent(Double.self, forKey: .fontSize) ?? 19
        theme = try c.decodeIfPresent(Theme.self, forKey: .theme) ?? .paper
        typography = try c.decodeIfPresent(String.self, forKey: .typography) ?? ""
    }

    var coreString: String {
        (typography.isEmpty ? "font_size=\(fontSize);justify=1;hyphenate=1" : typography) + ";theme=\(theme.rawValue)"
    }

    /// Takes what the page sent, if it is the plain `key=value;…` form (the theme stays ours).
    mutating func setTypography(_ value: String) {
        guard !value.isEmpty, value.count <= 300,
              value.allSatisfy({ $0.isASCII && ($0.isLetter || $0.isNumber || "_=;.".contains($0)) }),
              !value.contains("theme=") else { return }
        typography = value
    }
}
