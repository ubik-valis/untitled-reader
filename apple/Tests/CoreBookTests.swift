import Foundation
import Testing
@testable import UntitledReader

/// The Swift binding (CoreBook) against the real core, with the bundled sample book.
@Suite struct CoreBookTests {
    private func sample() throws -> CoreBook {
        let url = try #require(Bundle(for: Marker.self).url(forResource: "long-sample", withExtension: "epub"))
        return try CoreBook(path: url.path)
    }

    @Test func opensTheSampleBook() throws {
        let book = try sample()
        #expect(!book.info.title.isEmpty)
        #expect(book.info.spine.count == 40)
        #expect(book.info.toc.count == 40)
    }

    @Test func servesChaptersWithTheReaderScript() throws {
        let book = try sample()
        let chapter = try #require(book.resource(path: "/" + book.info.spine[0].href))
        let html = String(decoding: chapter.data, as: UTF8.self)
        #expect(html.contains("/__reader/reader.js"))
        #expect(html.contains("Content-Security-Policy"))
        #expect(chapter.mime.hasPrefix("application/xhtml+xml"))
        #expect(book.resource(path: "/__reader/reader.css") != nil)
        #expect(book.resource(path: "/not/in/the/book.xhtml") == nil)
    }

    @Test func statusLineAndThemesComeFromTheCore() throws {
        let book = try sample()
        let s = book.status(spine: 1, page: 3, pages: 12, progression: 0.5)
        #expect(s.chapter == "Chapter 2")
        #expect(s.status.hasPrefix("Page 4 of 12 · "))
        #expect(ThemeStyle.all.map(\.label) == ["Paper", "Sepia", "Night"])
        #expect(ThemeStyle.of(.night).accent == "#e18154")
    }

    @Test func settingsChangeTheStyleSheet() throws {
        let book = try sample()
        book.apply(ReadingSettings(fontSize: 25, theme: .night))
        let css = String(decoding: try #require(book.resource(path: "/__reader/settings.css")).data, as: UTF8.self)
        #expect(css.contains("--r-font-size:25px"))
        #expect(css.contains("#000000"))
    }

    @Test func progressionGrowsThroughTheBook() throws {
        let book = try sample()
        #expect(book.totalProgression(spine: 0, progression: 0) < 0.001)
        #expect(book.totalProgression(spine: 20, progression: 0) > 0.4)
        #expect(book.totalProgression(spine: 39, progression: 1) > 0.99)
        #expect(book.spineIndex(of: book.info.spine[3].href + "#x") == 3)
    }

    @Test func refusesFilesThatAreNotBooks() throws {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".epub")
        try Data("not a book".utf8).write(to: url)
        defer { try? FileManager.default.removeItem(at: url) }
        #expect(throws: (any Error).self) { try CoreBook(path: url.path) }
    }

    @Test func readingSettingsRoundTrip() throws {
        let s = ReadingSettings(fontSize: 22, theme: .sepia)
        let back = try JSONDecoder().decode(ReadingSettings.self, from: JSONEncoder().encode(s))
        #expect(back == s)
        #expect(s.coreString.contains("theme=sepia"))
    }
}

private final class Marker {}
