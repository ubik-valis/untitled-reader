import Foundation
import PDFKit
import CryptoKit
import ReaderCoreFFI

/// Adding books: files and whole folders (searched inside), books still in the cloud (they are
/// downloaded), books already in the library skipped, PDFs converted to EPUB when the person
/// says so. All of it runs off the main thread.
enum Importer {
    static let bookKinds: Set<String> = ["epub"]
    static let pdfKinds: Set<String> = ["pdf"]
    /// Formats people have that the app can't read yet: counted, so the summary can say so.
    static let otherKinds: Set<String> = ["mobi", "azw3", "azw", "cbz", "fb2", "djvu"]

    struct Found: Sendable {
        var books: [URL] = []
        var pdfs: [URL] = []
        var unsupported = 0
    }

    /// The books, PDFs and unreadable formats among the picked files and folders.
    static func find(_ picked: [URL]) -> Found {
        var found = Found()
        let fm = FileManager.default
        func consider(_ url: URL) {
            // A cloud file not downloaded yet is ".Name.epub.icloud".
            var name = url.lastPathComponent
            var real = url
            if name.hasPrefix("."), name.hasSuffix(".icloud") {
                name = String(name.dropFirst().dropLast(7))
                real = url.deletingLastPathComponent().appendingPathComponent(name)
            }
            let ext = (name as NSString).pathExtension.lowercased()
            if bookKinds.contains(ext) { found.books.append(real) }
            else if pdfKinds.contains(ext) { found.pdfs.append(real) }
            else if otherKinds.contains(ext) { found.unsupported += 1 }
        }
        for url in picked {
            var isDir: ObjCBool = false
            if fm.fileExists(atPath: url.path, isDirectory: &isDir), isDir.boolValue {
                let walker = fm.enumerator(at: url, includingPropertiesForKeys: [.isDirectoryKey], options: [.skipsPackageDescendants])
                while let item = walker?.nextObject() as? URL {
                    if (try? item.resourceValues(forKeys: [.isDirectoryKey]))?.isDirectory == true {
                        // Our own sync folder and the app's own data are never books.
                        if item.lastPathComponent == "devices" { walker?.skipDescendants() }
                        continue
                    }
                    consider(item)
                }
            } else {
                consider(url)
            }
        }
        return found
    }

    /// Reads a file, downloading it first if it is only in the cloud (iCloud Drive and other
    /// file providers do that for a coordinated read).
    static func coordinatedCopy(from source: URL, to dest: URL) throws {
        try? FileManager.default.startDownloadingUbiquitousItem(at: source)
        var coordError: NSError?
        var copyError: Error?
        NSFileCoordinator().coordinate(readingItemAt: source, options: [.withoutChanges], error: &coordError) { url in
            do { try FileManager.default.copyItem(at: url, to: dest) } catch { copyError = error }
        }
        if let e = coordError ?? copyError { throw e }
    }

    static func coordinatedData(_ source: URL) throws -> Data {
        try? FileManager.default.startDownloadingUbiquitousItem(at: source)
        var coordError: NSError?
        var result: Result<Data, Error> = .failure(CocoaError(.fileReadUnknown))
        NSFileCoordinator().coordinate(readingItemAt: source, options: [.withoutChanges], error: &coordError) { url in
            result = Result { try Data(contentsOf: url) }
        }
        if let e = coordError { throw e }
        return try result.get()
    }

    /// A book is already here when a file with the same name and size is in the library.
    static func alreadyHave(_ source: URL, in folder: URL) -> Bool {
        let dest = folder.appendingPathComponent(source.lastPathComponent)
        guard let have = try? dest.resourceValues(forKeys: [.fileSizeKey]).fileSize else { return false }
        // A cloud-only file doesn't know its size yet without downloading; its name is enough.
        guard let size = try? source.resourceValues(forKeys: [.fileSizeKey]).fileSize, size > 0 else { return true }
        return size == have
    }

    /// Copy one book in. The copy is made next to its destination and moved into place, so a
    /// cut-off copy never looks like a book. A different book with the same name gets " 2".
    static func copyIn(_ source: URL, to folder: URL) throws {
        let fm = FileManager.default
        let temp = folder.appendingPathComponent(".incoming-" + UUID().uuidString)
        do {
            try coordinatedCopy(from: source, to: temp)
            try fm.moveItem(at: temp, to: freeName(source.lastPathComponent, in: folder))
        } catch {
            try? fm.removeItem(at: temp)
            throw error
        }
    }

    static func freeName(_ name: String, in folder: URL) -> URL {
        let base = (name as NSString).deletingPathExtension, ext = (name as NSString).pathExtension
        var url = folder.appendingPathComponent(name)
        var n = 2
        while FileManager.default.fileExists(atPath: url.path) {
            url = folder.appendingPathComponent("\(base) \(n).\(ext)")
            n += 1
        }
        return url
    }
}

/// Turns a PDF's text into an EPUB whose text reflows. Uses Apple's PDFKit to read the text
/// and the core to write the book. Pictures, tables and the exact layout are not kept; the
/// PDF itself is never changed.
enum PDFConverter {
    enum Failure: LocalizedError {
        case unreadable, protected, noText, core(String)
        var errorDescription: String? {
            switch self {
            case .unreadable: "The PDF can't be read."
            case .protected: "The PDF is locked with a password."
            case .noText: "The PDF has no text to convert (it may be scanned pages)."
            case .core(let m): m
            }
        }
    }

    /// The EPUB's bytes and a file name for it.
    static func convert(_ url: URL) throws -> (Data, String) {
        let data = try Importer.coordinatedData(url)
        guard let pdf = PDFDocument(data: data) else { throw Failure.unreadable }
        if pdf.isLocked { throw Failure.protected }
        let fileTitle = url.deletingPathExtension().lastPathComponent
        let attrs = pdf.documentAttributes ?? [:]
        let title = (attrs[PDFDocumentAttribute.titleAttribute] as? String).flatMap { $0.trimmingCharacters(in: .whitespaces).isEmpty ? nil : $0 } ?? fileTitle
        let author = (attrs[PDFDocumentAttribute.authorAttribute] as? String) ?? ""

        // Each page's lines; lines that repeat on many pages (running heads, page numbers) go.
        var pages: [[String]] = []
        for i in 0..<pdf.pageCount {
            pages.append(pdf.page(at: i).map(lines(of:)) ?? [])
        }
        // Scanned pages have no text (or only a stamp or watermark): nothing worth a book.
        let letters = pages.reduce(0) { $0 + $1.reduce(0) { $0 + $1.count } }
        guard letters >= 200 * min(pages.count, 5), letters >= 100 * pages.count / 4 else { throw Failure.noText }
        let repeated = repeatedLines(pages)

        // Chapters from the PDF's own outline when it has one, else parts of 20 pages.
        var starts: [(page: Int, title: String)] = []
        if let root = pdf.outlineRoot {
            for i in 0..<root.numberOfChildren {
                if let item = root.child(at: i), let page = item.destination?.page {
                    starts.append((pdf.index(for: page), item.label ?? ""))
                }
            }
        }
        starts = starts.sorted { $0.page < $1.page }
        if starts.isEmpty { starts = headings(pages, repeated: repeated) }
        if starts.isEmpty {
            starts = stride(from: 0, to: pages.count, by: 20).map { ($0, "Pages \($0 + 1)–\(min($0 + 20, pages.count))") }
        } else if starts[0].page > 0 {
            starts.insert((0, title), at: 0)
        }

        var doc = "\(oneLine(title))\n\(oneLine(author))\n"
        for (n, start) in starts.enumerated() {
            let end = n + 1 < starts.count ? starts[n + 1].page : pages.count
            guard start.page < end else { continue }
            doc += "\u{1e}\(oneLine(start.title))\n"
            var chapterPages = pages[start.page..<end].map { $0.filter { !repeated.contains(norm($0)) } }
            // The chapter's title printed at its top is already the heading.
            let heading = start.title.lowercased().filter { !$0.isWhitespace }
            if !heading.isEmpty, var first = chapterPages.first {
                var dropped = 0
                while dropped < 3, let line = first.first(where: { !$0.isEmpty }) {
                    let l = line.lowercased().filter { !$0.isWhitespace }
                    guard !l.isEmpty, heading.contains(l) || l == heading else { break }
                    first.remove(at: first.firstIndex(of: line)!)
                    dropped += 1
                }
                chapterPages[0] = first
            }
            for p in paragraphs(chapterPages) {
                doc += oneLine(p) + "\n"
            }
        }
        let id = SHA256.hash(data: data).prefix(12).map { String(format: "%02x", $0) }.joined()
        let r = rc_epub_from_text(doc, id)
        defer { rc_bytes_free(r) }
        guard let base = r.data else {
            throw Failure.core(rc_last_error().map { String(cString: $0) } ?? "The book couldn't be made.")
        }
        return (Data(bytes: base, count: r.len), fileTitle + ".epub")
    }

    /// A page's lines in reading order: top to bottom, then left to right, by where they are
    /// (the text order inside a PDF is often not the reading order).
    static func lines(of page: PDFPage) -> [String] {
        let plain = (page.string ?? "").components(separatedBy: .newlines).map { tidy($0.trimmingCharacters(in: .whitespaces)) }
        let box = page.bounds(for: .mediaBox)
        guard let all = page.selection(for: box) else { return plain }
        var items: [(y: CGFloat, x: CGFloat, h: CGFloat, text: String)] = []
        for line in all.selectionsByLine() {
            let text = (line.string ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
            guard !text.isEmpty else { continue }
            let b = line.bounds(for: page)
            items.append((b.midY, b.minX, b.height, text))
        }
        items.sort { abs($0.y - $1.y) > min($0.h, $1.h) * 0.5 ? $0.y > $1.y : $0.x < $1.x }
        // Pieces on the same line join; a gap of more than a line and a half is an empty line.
        var out: [String] = []
        var lastY: CGFloat?
        var lastH: CGFloat = 12
        for it in items {
            if let y = lastY, abs(y - it.y) <= min(lastH, it.h) * 0.5, let prev = out.last, !prev.isEmpty {
                out[out.count - 1] = prev + " " + it.text
                continue
            }
            if let y = lastY, y - it.y > max(lastH, it.h) * 1.9 { out.append("") }
            out.append(it.text)
            lastY = it.y
            lastH = it.h
        }
        // Some PDFs give no lines by position (odd page boxes): use the text as it comes.
        let found = out.reduce(0) { $0 + $1.count }, total = plain.reduce(0) { $0 + $1.count }
        return found * 2 < total ? plain : out.map(tidy)
    }

    /// Spaces a PDF puts before closing quotes and punctuation.
    static func tidy(_ s: String) -> String {
        var t = s
        for (a, b) in [(" ”", "”"), (" ’", "’"), (" ,", ","), (" .", "."), ("“ ", "“"), ("  ", " ")] {
            t = t.replacingOccurrences(of: a, with: b)
        }
        return t
    }

    /// Chapter headings near the top of a page ("Chapter 3", "Prologue", "Part Two", "12").
    static func headings(_ pages: [[String]], repeated: Set<String>) -> [(page: Int, title: String)] {
        let pattern = #"^(chapter|prologue|epilogue|part|book|interlude|introduction|preface|afterword|kapitel)\b.{0,40}$|^[0-9]{1,3}$|^[IVXLC]{1,7}$"#
        guard let re = try? NSRegularExpression(pattern: pattern, options: [.caseInsensitive]) else { return [] }
        var out: [(page: Int, title: String)] = []
        for (i, page) in pages.enumerated() {
            for line in page.prefix(4) where !line.isEmpty {
                if repeated.contains(norm(line)) && !line.lowercased().hasPrefix("chapter") { break }
                if re.firstMatch(in: line, range: NSRange(line.startIndex..., in: line)) != nil {
                    // A heading that is only a number becomes "Chapter N".
                    let title = line.allSatisfy(\.isNumber) ? "Chapter \(line)" : line
                    out.append((i, title))
                    break
                }
                break
            }
        }
        // Headings on most pages are page numbers, not chapters; too few say nothing.
        return out.count >= 2 && out.count * 2 < pages.count ? out : []
    }

    /// Lines into paragraphs: a line that ends a sentence and is short, or is followed by an
    /// empty line, ends a paragraph; "-" at a line's end joins the word.
    static func paragraphs(_ pages: [[String]]) -> [String] {
        let lines = pages.flatMap { $0 + [""] }
        let typical = typicalLength(lines)
        var out: [String] = []
        var cur = ""
        func flush() { if !cur.isEmpty { out.append(cur); cur = "" } }
        for (i, line) in lines.enumerated() {
            if line.isEmpty {
                // A page break inside a sentence doesn't end the paragraph.
                if let last = cur.last, ".!?:\"”’)".contains(last) { flush() }
                continue
            }
            if cur.isEmpty { cur = line }
            else if cur.hasSuffix("-"), let f = line.first, f.isLowercase { cur.removeLast(); cur += line }
            else { cur += " " + line }
            let next = i + 1 < lines.count ? lines[i + 1] : ""
            let ends = line.last.map { ".!?:\"”’".contains($0) } ?? false
            if ends && Double(line.count) < typical * 0.8 { flush() }
            else if next.isEmpty && i + 2 < lines.count && lines[i + 2].isEmpty { flush() }
        }
        flush()
        return out
    }

    private static func typicalLength(_ lines: [String]) -> Double {
        let lengths = lines.map(\.count).filter { $0 > 20 }.sorted()
        return lengths.isEmpty ? 60 : Double(lengths[lengths.count * 3 / 4])
    }

    /// Lines on at least a third of the pages (with digits ignored, so page numbers match).
    private static func repeatedLines(_ pages: [[String]]) -> Set<String> {
        guard pages.count >= 4 else { return [] }
        var count: [String: Int] = [:]
        for page in pages {
            let edges = Set((page.prefix(2) + page.suffix(2)).map(norm).filter { !$0.isEmpty })
            for l in edges { count[l, default: 0] += 1 }
        }
        var out = Set(count.filter { $0.value * 3 >= pages.count }.keys)
        out.insert("#") // a page number alone
        return out
    }

    static func norm(_ s: String) -> String {
        s.replacingOccurrences(of: "[0-9]+", with: "#", options: .regularExpression).trimmingCharacters(in: .whitespaces)
    }

    private static func oneLine(_ s: String) -> String {
        // No control characters: a NUL would cut the text short on its way to the core.
        String(String.UnicodeScalarView(s.unicodeScalars.map { $0.value < 0x20 ? " " : $0 }))
    }
}
