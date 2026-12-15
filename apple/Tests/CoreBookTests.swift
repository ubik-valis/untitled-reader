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
        // Until the reading speed is learnt, pages left in the chapter (then time left).
        #expect(s.status.hasPrefix("8 pages left in chapter · ") || s.status.contains("left in chapter · "))
        let pace = CoreBook.pace
        CoreBook.pace = "250.0|9"
        #expect(CoreBook.pace == "250.0|9")
        CoreBook.pace = "nonsense"
        #expect(CoreBook.pace == "0.0|0")
        CoreBook.pace = pace
        #expect(ThemeStyle.all.map(\.label) == ["Paper", "Sepia", "Night", "Nordic"])
        #expect(ThemeStyle.all.map(\.key) == ReadingSettings.Theme.allCases.map(\.rawValue))
        #expect(ThemeStyle.of(.night).accent == "#e8956b")
        #expect(ThemeStyle.of(.nordic).background == "#eef1ea")
    }

    @Test func looksComeFromTheCore() throws {
        #expect(LookStyle.all.map(\.key) == ["paper", "night", "nordic", "glass"])
        #expect(LookStyle.named("night").dark)
        #expect(LookStyle.named("glass").glass)
        #expect(LookStyle.named("paper").pageTheme == .sepia)
        #expect(LookStyle.named("glass").pageTheme == .sepia)
        #expect(LookStyle.named("night").pageTheme == .night)
        #expect(LookStyle.named("nordic").pageTheme == .nordic)
        #expect(LookStyle.named("paper").accent == "#9a4722")
        // Every look the setting offers is one the core knows.
        for choice in AppearanceChoice.allCases where choice != .automatic {
            #expect(LookStyle.all.contains { $0.key == choice.rawValue })
        }
    }

    @Test @MainActor func appearanceResolvesTheLook() {
        #expect(AppearanceChoice.automatic.look(colorScheme: .light, reduceTransparency: false).key == "paper")
        #expect(AppearanceChoice.automatic.look(colorScheme: .dark, reduceTransparency: false).key == "night")
        #expect(AppearanceChoice.nordic.look(colorScheme: .dark, reduceTransparency: false).key == "nordic")
        #expect(AppearanceChoice.glass.look(colorScheme: .light, reduceTransparency: false).key == "glass")
        #expect(AppearanceChoice.glass.look(colorScheme: .light, reduceTransparency: true).key == "paper")
        #expect(AppearanceChoice.automatic.colorScheme == nil)
        #expect(AppearanceChoice.night.colorScheme == .dark)
    }

    @Test func plainCoverColourIsStable() {
        // Sum of UTF-8 bytes modulo 6 (design/STYLE.md, Shapes and spacing).
        let sum = "Abc".utf8.reduce(0) { $0 + Int($1) }  // 65 + 98 + 99 = 262, 262 % 6 = 4
        #expect(sum % 6 == 4)
        #expect(CoverView.plainColor(for: "Abc") == "#6b4a6e")
    }

    @Test func libraryProgressMatchesTheCore() throws {
        let book = try sample()
        let sizes = book.info.spine.map(\.size)
        for (spine, p) in [(0, 0.0), (5, 0.3), (20, 0.5), (39, 1.0)] {
            let mine = Library.totalProgression(sizes: sizes, spine: spine, progression: p)
            #expect(abs(mine - book.totalProgression(spine: spine, progression: p)) < 1e-9)
        }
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

    @Test func textSettingsFromThePageAreCheckedAndKept() throws {
        let fromPage = "font_size=22;font=sans;line_height=1.3;margin=12;justify=0;hyphenate=0;publisher=0"
        var s = ReadingSettings(fontSize: 21, theme: .sepia)
        #expect(s.coreString == "font_size=21.0;justify=1;hyphenate=1;theme=sepia")
        s.setTypography(fromPage)
        #expect(s.typography == fromPage)
        #expect(s.coreString == fromPage + ";theme=sepia")
        // Anything else from the page is ignored: the theme, other characters, too long.
        for bad in ["theme=night", "font_size=20;theme=paper", "font=sans}body{x", "font=<script>", "font=säns", String(repeating: "a", count: 301), ""] {
            var t = s
            t.setTypography(bad)
            #expect(t.typography == fromPage, "\(bad)")
        }
        let book = try sample()
        book.apply(s)
        let css = String(decoding: try #require(book.resource(path: "/__reader/settings.css")).data, as: UTF8.self)
        #expect(css.contains("--r-font-size:22px") && css.contains("--r-set-font:sans") && css.contains("--r-set-publisher:0"))
    }

    @Test func settingsSavedByAnOlderVersionStillLoad() throws {
        let old = try JSONDecoder().decode(ReadingSettings.self, from: Data(#"{"fontSize":23,"theme":"night"}"#.utf8))
        #expect(old.fontSize == 23 && old.theme == .night && old.typography.isEmpty)
        let empty = try JSONDecoder().decode(ReadingSettings.self, from: Data("{}".utf8))
        #expect(empty == ReadingSettings())
    }

    @Test func searchesTheWholeBook() throws {
        let book = try sample()
        let json = try #require(book.searchJSON("Chapter"))
        let answer = try #require(try JSONSerialization.jsonObject(with: Data(json.utf8)) as? [String: Any])
        #expect(answer["query"] as? String == "Chapter")
        let hits = try #require(answer["hits"] as? [[String: Any]])
        #expect(hits.count >= 40)
        #expect(hits.first?["spine"] as? Int == 0)
        #expect(hits.first?["chapter"] as? String == "Chapter 1")
    }

    @Test func readingSettingsRoundTrip() throws {
        let s = ReadingSettings(fontSize: 22, theme: .sepia)
        let back = try JSONDecoder().decode(ReadingSettings.self, from: JSONEncoder().encode(s))
        #expect(back == s)
        #expect(s.coreString.contains("theme=sepia"))
    }

    @MainActor @Test func libraryOrders() {
        func book(_ title: String, _ author: String, read: Double?) -> Library.Entry {
            Library.Entry(url: URL(fileURLWithPath: "/b/\(title).epub"), title: title, author: author, cover: nil,
                          progress: read == nil ? nil : 0.5, chapter: nil, lastRead: read.map { Date(timeIntervalSince1970: $0) })
        }
        let all = [book("b Book", "Zed", read: 10), book("A Book", "", read: nil), book("c Book", "amy", read: 20), book("Book 10", "Amy", read: nil), book("Book 9", "Amy", read: nil)]
        #expect(Library.sorted(all, by: .recent).map(\.title) == ["c Book", "b Book", "A Book", "Book 9", "Book 10"])
        #expect(Library.sorted(all, by: .title).map(\.title) == ["A Book", "b Book", "Book 9", "Book 10", "c Book"])
        // By author (case and numbers as people expect), books without one last.
        #expect(Library.sorted(all, by: .author).map(\.title) == ["Book 9", "Book 10", "c Book", "b Book", "A Book"])

        // Family name first: "Pratchett, Terry" and "Terry Pratchett" are one author, before "Zola".
        var p1 = book("Mort", "Terry Pratchett", read: nil); p1.authorSort = "pratchett terry"
        var p2 = book("Eric", "Pratchett, Terry", read: nil); p2.authorSort = "pratchett terry"
        var z = book("Nana", "Émile Zola", read: nil); z.authorSort = "zola emile"
        var a = book("Persuasion", "Jane Austen", read: nil); a.authorSort = "austen jane"
        #expect(Library.sorted([z, p1, a, p2], by: .author).map(\.title) == ["Persuasion", "Eric", "Mort", "Nana"])

        // Series order comes from the core: each series in number order, then the rest.
        func inSeries(_ title: String, _ series: String, _ n: Double?) -> Library.Entry {
            var e = book(title, "", read: nil); e.series = series; e.seriesIndex = n; return e
        }
        let shelf = [inSeries("Mort", "Discworld", 4), inSeries("Emma", "", nil), inSeries("Colour", "Discworld", 1), inSeries("Guards", "The Discworld Series", 8)]
        let plan = Library.seriesPlan(shelf, choices: .init())
        #expect(Library.sorted(shelf, by: .series, plan: plan).map(\.title) == ["Colour", "Mort", "Guards", "Emma"])
        #expect(plan.labels["Mort.epub"] == "Discworld · 4")
        #expect(plan.suggestion?.into == "Discworld")
        let combined = Library.seriesPlan(shelf, choices: .init(combine: ["The Discworld Series": "Discworld"]))
        #expect(combined.labels["Guards.epub"] == "Discworld · 8")
        #expect(combined.suggestion == nil)
    }
}

private final class Marker {}
