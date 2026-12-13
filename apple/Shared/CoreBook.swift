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
    func status(spine: Int, page: Int, pages: Int, progression: Double) -> BookStatus {
        guard let json = rc_book_status_json(handle, UInt32(max(0, spine)), Int64(page), Int64(pages), progression) else {
            return BookStatus(chapter: "", status: "")
        }
        defer { rc_string_free(json) }
        return (try? JSONDecoder().decode(BookStatus.self, from: Data(String(cString: json).utf8))) ?? BookStatus(chapter: "", status: "")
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
            ?? ThemeStyle(key: "paper", label: "Paper", background: "#ffffff", text: "#1a1a1a", secondary: "#5c5c5c",
                          link: "#1d4f91", accent: "#b0532b", bar: "#f2f2f2")
    }
}

/// How pages look. Sent to the core, which serves them to the page script as CSS variables.
struct ReadingSettings: Equatable, Codable, Sendable {
    enum Theme: String, Codable, CaseIterable, Sendable { case paper, sepia, night }
    var fontSize: Double = 19
    var theme: Theme = .paper

    var coreString: String {
        "font_size=\(fontSize);theme=\(theme.rawValue);justify=1;hyphenate=1"
    }
}
