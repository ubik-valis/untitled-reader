import SwiftUI
import ImageIO
import UniformTypeIdentifiers

/// The books on this device: files copied into the app's own folder. P0 keeps it simple; the
/// real library (database, covers, sync) comes from the core in phase P1.
@MainActor
@Observable
final class Library {
    struct Entry: Identifiable, Hashable {
        let url: URL
        /// The book's own title, or the file name when the book has none.
        let title: String
        let author: String
        let cover: CGImage?
        /// How far through the book the saved or synced position is (nil: not opened yet).
        let progress: Double?
        /// The chapter of that position, if the contents name it.
        let chapter: String?
        let lastRead: Date?
        var series = ""
        var seriesIndex: Double?
        /// The first author, family name first, for sorting ("" when unknown: `author` is used).
        var authorSort = ""
        var id: String { url.lastPathComponent }

        var finished: Bool { (progress ?? 0) >= 0.995 }
        var reading: Bool { progress != nil && !finished }

        /// "New", "62%" or "Finished" (design/STYLE.md, Library).
        var meta: String {
            guard let progress else { return "New" }
            if finished { return "Finished" }
            return progress.formatted(.percent.precision(.fractionLength(0)))
        }

        static func == (a: Entry, b: Entry) -> Bool {
            a.url == b.url && a.title == b.title && a.progress == b.progress && a.lastRead == b.lastRead
                && a.series == b.series && a.seriesIndex == b.seriesIndex
        }
        func hash(into h: inout Hasher) { h.combine(url) }
    }

    /// The part of `Meta` kept on disk between launches.
    struct StoredMeta: Codable, Sendable {
        let title: String
        let author: String
        let identifier: String
        let sizes: [UInt64]
        /// Chapter titles by spine index (as text: JSON keys).
        let chapters: [String: String]
        var series: String?
        var seriesIndex: Double?
        var authorSort: String?
        func meta(cover: CGImage?) -> Meta {
            var c: [Int: String] = [:]
            for (k, v) in chapters { if let i = Int(k) { c[i] = v } }
            return Meta(title: title, author: author, identifier: identifier, cover: cover, sizes: sizes, chapters: c,
                        series: series ?? "", seriesIndex: seriesIndex, authorSort: authorSort ?? "")
        }
    }

    /// What is read from a book once (by file name, size and date).
    struct Meta {
        let title: String
        let author: String
        let identifier: String
        let cover: CGImage?
        let sizes: [UInt64]
        /// Chapter titles by spine index, from the contents.
        let chapters: [Int: String]
        var series = ""
        var seriesIndex: Double?
        var authorSort = ""
    }

    private(set) var books: [Entry] = [] {
        didSet { if books != oldValue { updateSeries() } }
    }
    /// Series order, "Discworld · 3" lines and the open suggestion, with the person's choices.
    private(set) var series = SeriesPlan.empty

    nonisolated static let seriesChoicesKey = "seriesChoices"

    static var seriesChoices: SeriesPlan.Choices {
        get {
            UserDefaults.standard.data(forKey: seriesChoicesKey).flatMap { try? JSONDecoder().decode(SeriesPlan.Choices.self, from: $0) } ?? .init()
        }
        set { UserDefaults.standard.set(try? JSONEncoder().encode(newValue), forKey: seriesChoicesKey) }
    }

    static func seriesPlan(_ entries: [Entry], choices: SeriesPlan.Choices) -> SeriesPlan {
        SeriesPlan.make(entries.map { .init(id: $0.id, title: $0.title, series: $0.series, index: $0.seriesIndex) }, choices: choices)
    }

    private func updateSeries() {
        series = Library.seriesPlan(books, choices: Library.seriesChoices)
    }

    /// The answer to "these look like one series": show every spelling as one name, or stop
    /// asking about them. Nothing in the books changes.
    func answer(_ s: SeriesPlan.Suggestion, combine: Bool) {
        var c = Library.seriesChoices
        if combine {
            for n in s.names where n != s.into { c.combine[n] = s.into }
        } else if !c.apart.contains(s.key) {
            c.apart.append(s.key)
        }
        Library.seriesChoices = c
        updateSeries()
    }
    private var metas: [String: Meta] = [:]
    /// What earlier launches read from each book, so the library shows at once.
    private var stored: [String: StoredMeta] = Library.loadStored()
    private var reading = false
    var error: String?

    static let folder: URL = {
        let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        let dir = base.appendingPathComponent("Books", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir
    }()

    /// Book details and cover thumbnails, kept between launches (safe to delete: read again).
    nonisolated static let cacheFolder: URL = {
        let base = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask)[0]
        let dir = base.appendingPathComponent("Library", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir.appendingPathComponent("covers"), withIntermediateDirectories: true)
        return dir
    }()

    init() { reload() }

    /// Most recently read first, then by title. Never opens a book on the main thread: books
    /// not read before show with their file name and fill in as the background reads them.
    func reload() {
        let files = bookFiles()
        books = Library.sorted(files.map { entry(for: $0, meta: knownMeta(for: $0)) })
        let missing = files.filter { metas[Library.key(of: $0)] == nil }
        if !missing.isEmpty { readInBackground(missing) }
    }

    private func bookFiles() -> [URL] {
        let keys: [URLResourceKey] = [.fileSizeKey, .contentModificationDateKey]
        let files = (try? FileManager.default.contentsOfDirectory(at: Library.folder, includingPropertiesForKeys: keys)) ?? []
        return files.filter { $0.pathExtension.lowercased() == "epub" }
    }

    /// How the library is ordered (kept in UserDefaults "librarySort").
    enum Order: String, CaseIterable, Identifiable {
        case recent, title, author, series
        var id: String { rawValue }
        var label: String {
            switch self {
            case .recent: "Recently Read"
            case .title: "Title"
            case .author: "Author"
            case .series: "Series"
            }
        }
    }

    static func sorted(_ entries: [Entry], by order: Order, plan: SeriesPlan? = nil) -> [Entry] {
        let byTitle = { (a: Entry, b: Entry) in a.title.localizedStandardCompare(b.title) == .orderedAscending }
        switch order {
        case .recent: return sorted(entries)
        case .title: return entries.sorted(by: byTitle)
        case .author:
            // Books without an author last; then by title. Family name first, so "Terry
            // Pratchett" and "Pratchett, Terry" are one author.
            let name = { (e: Entry) in e.authorSort.isEmpty ? e.author : e.authorSort }
            return entries.sorted { a, b in
                if a.author.isEmpty != b.author.isEmpty { return b.author.isEmpty }
                // The same name in other letter case is the same author.
                let c = name(a).compare(name(b), options: [.caseInsensitive, .numeric, .diacriticInsensitive], locale: .current)
                return c == .orderedSame ? byTitle(a, b) : c == .orderedAscending
            }
        case .series:
            // Each series together in number order, then the books without one by title.
            let p = plan ?? seriesPlan(entries, choices: seriesChoices)
            let rank = Dictionary(p.order.enumerated().map { ($1, $0) }, uniquingKeysWith: { a, _ in a })
            return entries.sorted { rank[$0.id, default: .max] < rank[$1.id, default: .max] }
        }
    }

    /// Removes a book from this device: to the Trash on the Mac, deleted on iPhone and iPad.
    /// Highlights, notes and the reading position are kept (they belong to the book, not the file).
    func remove(_ entry: Entry) throws {
        #if os(macOS)
        try FileManager.default.trashItem(at: entry.url, resultingItemURL: nil)
        #else
        try FileManager.default.removeItem(at: entry.url)
        #endif
        reload()
    }

    static func sorted(_ entries: [Entry]) -> [Entry] {
        entries.sorted { a, b in
            switch (a.lastRead, b.lastRead) {
            case let (x?, y?) where x != y: return x > y
            case (_?, nil): return true
            case (nil, _?): return false
            default: return a.title.localizedStandardCompare(b.title) == .orderedAscending
            }
        }
    }

    private func knownMeta(for url: URL) -> Meta {
        let key = Library.key(of: url)
        if let m = metas[key] { return m }
        if let s = stored[key] { return s.meta(cover: nil) }
        return Meta(title: url.deletingPathExtension().lastPathComponent, author: "", identifier: "", cover: nil, sizes: [], chapters: [:])
    }

    private func entry(for url: URL, meta: Meta) -> Entry {
        let id = url.lastPathComponent
        // The synced position is the newest from any device, this one included.
        let key = CoreSync.bookKey(identifier: meta.identifier, fileName: id)
        let position = SyncManager.shared.syncedPosition(key: key)
            ?? Positions.position(for: id).map { (spine: $0.spine, progression: $0.progression) }
        var progress: Double?
        var chapter: String?
        if let position, !meta.sizes.isEmpty {
            progress = Library.totalProgression(sizes: meta.sizes, spine: position.spine, progression: position.progression)
            chapter = meta.chapters[position.spine]
        }
        return Entry(url: url, title: meta.title, author: meta.author, cover: meta.cover,
                     progress: progress, chapter: chapter, lastRead: Positions.lastRead(for: id),
                     series: meta.series, seriesIndex: meta.seriesIndex, authorSort: meta.authorSort)
    }

    /// Reads covers and details off the main thread, 20 books at a time, then shows them.
    private func readInBackground(_ urls: [URL]) {
        guard !reading else { return }
        reading = true
        let known = stored
        Task.detached(priority: .userInitiated) {
            var batch: [(String, StoredMeta, CGImage?)] = []
            for (i, url) in urls.enumerated() {
                let key = Library.key(of: url)
                if let s = known[key] {
                    batch.append((key, s, Library.cachedCover(key: key)))
                } else {
                    let (s, cover) = Library.read(url)
                    if let cover { Library.saveCover(cover, key: key) }
                    batch.append((key, s, cover))
                }
                if batch.count == 20 || i == urls.count - 1 {
                    let done = batch
                    batch = []
                    await MainActor.run { self.take(done) }
                }
            }
            await MainActor.run {
                self.reading = false
                Library.saveStored(self.stored)
                // Books added while this ran.
                if self.bookFiles().contains(where: { self.metas[Library.key(of: $0)] == nil }) { self.reload() }
            }
        }
    }

    private func take(_ done: [(String, StoredMeta, CGImage?)]) {
        for (key, s, cover) in done {
            stored[key] = s
            metas[key] = s.meta(cover: cover)
        }
        books = Library.sorted(bookFiles().map { entry(for: $0, meta: knownMeta(for: $0)) })
    }

    nonisolated static func key(of url: URL) -> String {
        let v = try? url.resourceValues(forKeys: [.fileSizeKey, .contentModificationDateKey])
        return "\(url.lastPathComponent)|\(v?.fileSize ?? 0)|\(Int(v?.contentModificationDate?.timeIntervalSince1970 ?? 0))"
    }

    /// Opens the book once for its details and cover (background thread).
    nonisolated static func read(_ url: URL) -> (StoredMeta, CGImage?) {
        let fileTitle = url.deletingPathExtension().lastPathComponent
        guard let book = try? CoreBook(path: url.path) else {
            return (StoredMeta(title: fileTitle, author: "", identifier: "", sizes: [], chapters: [:]), nil)
        }
        let own = book.info.title.trimmingCharacters(in: .whitespacesAndNewlines)
        var chapters: [String: String] = [:]
        func walk(_ entries: [BookInfo.TocEntry]) {
            for e in entries {
                if let i = book.spineIndex(of: e.href), chapters[String(i)] == nil, !e.title.isEmpty { chapters[String(i)] = e.title }
                walk(e.children)
            }
        }
        walk(book.info.toc)
        let s = StoredMeta(title: own.isEmpty ? fileTitle : own,
                           author: book.info.authors.joined(separator: ", "),
                           identifier: book.info.identifier,
                           sizes: book.info.spine.map(\.size),
                           chapters: chapters,
                           series: book.info.series ?? "",
                           seriesIndex: book.info.seriesIndex,
                           authorSort: book.info.authorSort ?? "")
        return (s, book.info.cover.flatMap { Library.coverImage(book: book, path: $0) })
    }

    nonisolated private static func coverFile(_ key: String) -> URL {
        var h: UInt64 = 0xcbf29ce484222325 // FNV-1a: a stable short file name for the key
        for b in key.utf8 { h = (h ^ UInt64(b)) &* 0x100000001b3 }
        return cacheFolder.appendingPathComponent("covers/\(String(h, radix: 16)).png")
    }

    nonisolated static func cachedCover(key: String) -> CGImage? {
        guard let src = CGImageSourceCreateWithURL(coverFile(key) as CFURL, nil) else { return nil }
        return CGImageSourceCreateImageAtIndex(src, 0, nil)
    }

    nonisolated static func saveCover(_ image: CGImage, key: String) {
        guard let dest = CGImageDestinationCreateWithURL(coverFile(key) as CFURL, UTType.png.identifier as CFString, 1, nil) else { return }
        CGImageDestinationAddImage(dest, image, nil)
        CGImageDestinationFinalize(dest)
    }

    nonisolated private static var storedFile: URL { cacheFolder.appendingPathComponent("books-2.json") }

    nonisolated private static func loadStored() -> [String: StoredMeta] {
        guard let data = try? Data(contentsOf: storedFile) else { return [:] }
        return (try? JSONDecoder().decode([String: StoredMeta].self, from: data)) ?? [:]
    }

    nonisolated private static func saveStored(_ s: [String: StoredMeta]) {
        if let data = try? JSONEncoder().encode(s) { try? data.write(to: storedFile, options: .atomic) }
    }

    /// The cover from the book's own bytes, scaled down for the shelf.
    nonisolated private static func coverImage(book: CoreBook, path: String) -> CGImage? {
        guard let data = book.resource(path: "/" + path)?.data,
              let source = CGImageSourceCreateWithData(data as CFData, nil) else { return nil }
        let options: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true,
            kCGImageSourceThumbnailMaxPixelSize: 480,
            kCGImageSourceCreateThumbnailWithTransform: true,
        ]
        return CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary)
    }

    /// How far through the whole book a place is, weighted by chapter size (as the core's
    /// `rc_book_total_progression`, without opening the book again).
    nonisolated static func totalProgression(sizes: [UInt64], spine: Int, progression: Double) -> Double {
        let s = sizes.map { max($0, 1) }
        let all = s.reduce(0, +)
        guard all > 0, s.indices.contains(spine) else { return 0 }
        let before = s[..<spine].reduce(0, +)
        return min(1, max(0, (Double(before) + min(1, max(0, progression)) * Double(s[spine])) / Double(all)))
    }

    /// "Adding 12 of 303…" while an import runs (nil when none does).
    private(set) var progress: String?
    /// What the last import did ("Added 12 books. 3 were already here.").
    var summary: String?
    /// PDFs waiting for the person to say whether to convert them.
    var pendingPDFs: [URL] = []
    private var pendingScopes: [URL] = []

    /// Add picked files and folders. Books are copied in the background; PDFs wait for the
    /// person's answer (`convertPending`), unless `convert` says already.
    func add(_ picked: [URL], convert: Bool? = nil) {
        let scopes = picked.filter { $0.startAccessingSecurityScopedResource() }
        progress = "Looking for books…"
        Task.detached(priority: .userInitiated) {
            let found = Importer.find(picked)
            await MainActor.run {
                if !found.pdfs.isEmpty && convert == nil {
                    self.pendingPDFs = found.pdfs
                    self.pendingScopes = scopes
                    self.copy(found.books, pdfs: [], unsupported: found.unsupported, scopes: [])
                } else {
                    self.copy(found.books, pdfs: convert == true ? found.pdfs : [], unsupported: found.unsupported, scopes: scopes)
                }
            }
        }
    }

    /// The person's answer about the PDFs found in an import.
    func convertPending(_ yes: Bool) {
        let pdfs = pendingPDFs, scopes = pendingScopes
        pendingPDFs = []
        pendingScopes = []
        if yes { copy([], pdfs: pdfs, unsupported: 0, scopes: scopes) }
        else { scopes.forEach { $0.stopAccessingSecurityScopedResource() } }
    }

    private func copy(_ books: [URL], pdfs: [URL], unsupported: Int, scopes: [URL]) {
        let total = books.count + pdfs.count
        guard total > 0 else {
            scopes.forEach { $0.stopAccessingSecurityScopedResource() }
            if pendingPDFs.isEmpty {
                progress = nil
                summary = unsupported > 0
                    ? "No EPUB books found. \(unsupported) file\(unsupported == 1 ? " is" : "s are") in a format this app can't open yet (MOBI, AZW3, CBZ, FB2)."
                    : "No books found there."
            } else {
                progress = nil
            }
            return
        }
        progress = "Adding 0 of \(total)…"
        let folder = Library.folder
        Task.detached(priority: .userInitiated) {
            var added = 0, had = 0, converted = 0
            var failed: [String] = []
            for (i, url) in books.enumerated() {
                if Importer.alreadyHave(url, in: folder) { had += 1 }
                else {
                    do { try Importer.copyIn(url, to: folder); added += 1 }
                    catch { failed.append(url.lastPathComponent) }
                }
                if i % 5 == 4 || i == books.count - 1 {
                    let n = i + 1
                    await MainActor.run { self.progress = "Adding \(n) of \(total)…"; if added > 0 { self.reload() } }
                }
            }
            for (i, url) in pdfs.enumerated() {
                await MainActor.run { self.progress = "Converting \(url.deletingPathExtension().lastPathComponent) (\(books.count + i + 1) of \(total))…" }
                do {
                    let (data, name) = try PDFConverter.convert(url)
                    let dest = folder.appendingPathComponent(name)
                    if let old = try? Data(contentsOf: dest), old == data { had += 1; continue }
                    try data.write(to: Importer.freeName(name, in: folder), options: .atomic)
                    converted += 1
                } catch {
                    failed.append("\(url.lastPathComponent): \(error.localizedDescription)")
                }
            }
            scopes.forEach { $0.stopAccessingSecurityScopedResource() }
            var parts: [String] = []
            if added > 0 { parts.append("Added \(added) book\(added == 1 ? "" : "s").") }
            if converted > 0 { parts.append("Converted \(converted) PDF\(converted == 1 ? "" : "s") to EPUB.") }
            if had > 0 { parts.append("\(had) \(had == 1 ? "was" : "were") already in your library.") }
            if unsupported > 0 { parts.append("\(unsupported) file\(unsupported == 1 ? " is" : "s are") in a format this app can't open yet.") }
            if !failed.isEmpty { parts.append("Couldn't add: " + failed.prefix(5).joined(separator: "; ") + (failed.count > 5 ? " and \(failed.count - 5) more." : ".")) }
            let text = parts.isEmpty ? "Nothing new to add." : parts.joined(separator: " ")
            await MainActor.run {
                self.progress = nil
                self.reload()
                // A short import that just worked needs no message; the books are there.
                if !(failed.isEmpty && had == 0 && unsupported == 0 && total <= 3) { self.summary = text }
            }
        }
    }

    static let importTypes: [UTType] = [UTType(filenameExtension: "epub") ?? .data, .pdf, .folder]

    func addSample() {
        if let url = Bundle.main.url(forResource: "long-sample", withExtension: "epub") { add([url]) }
    }
}

/// The parts of the library in the sidebar (on iPhone, a segmented choice).
enum Shelf: String, CaseIterable, Identifiable, Hashable {
    case library, reading, finished
    var id: String { rawValue }

    var label: String {
        switch self {
        case .library: "Library"
        case .reading: "Reading Now"
        case .finished: "Finished"
        }
    }

    /// Shorter names for the phone's segmented choice.
    var shortLabel: String {
        switch self {
        case .library: "Library"
        case .reading: "Reading"
        case .finished: "Finished"
        }
    }

    var symbol: String {
        switch self {
        case .library: "books.vertical"
        case .reading: "book"
        case .finished: "checkmark.circle"
        }
    }

    func contains(_ e: Library.Entry) -> Bool {
        switch self {
        case .library: true
        case .reading: e.reading
        case .finished: e.finished
        }
    }
}

struct LibraryView: View {
    @State private var library = Library()
    @State private var importing = false
    @AppStorage("librarySort") private var order: Library.Order = .recent
    @State private var removing: Library.Entry?
    @State private var removeProblem: String?
    @State private var convertingPDF = false
    @State private var open: ReaderModel?
    @State private var showsSync = false
    @State private var showsAppearance = false
    @State private var shelf: Shelf = .library
    @State private var search = ""
    @State private var columns: NavigationSplitViewVisibility = .all
    @Environment(\.look) private var look
    #if os(iOS)
    @Environment(\.horizontalSizeClass) private var sizeClass
    #endif

    var body: some View {
        layout
            .fileImporter(isPresented: $importing, allowedContentTypes: Library.importTypes,
                          allowsMultipleSelection: true) { result in
                if case .success(let urls) = result { library.add(urls) }
            }
            .fileImporter(isPresented: $convertingPDF, allowedContentTypes: [.pdf],
                          allowsMultipleSelection: true) { result in
                if case .success(let urls) = result { library.add(urls, convert: true) }
            }
            .confirmationDialog(pdfQuestion, isPresented: Binding(get: { !library.pendingPDFs.isEmpty },
                                                                  set: { if !$0 { library.convertPending(false) } }),
                                titleVisibility: .visible) {
                Button("Convert to EPUB") { library.convertPending(true) }
                Button("Don't Convert", role: .cancel) { library.convertPending(false) }
            } message: {
                Text("This app reads EPUB books. Converting makes the PDF's text reflow to fit your screen and settings. Pictures, tables and the exact page layout are not kept. Your PDF stays as it is.")
            }
            .confirmationDialog(removeQuestion, isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } }),
                                titleVisibility: .visible, presenting: removing) { e in
                Button("Remove", role: .destructive) {
                    do { try library.remove(e) } catch { removeProblem = error.localizedDescription }
                }
                Button("Cancel", role: .cancel) {}
            } message: { _ in
                Text(removeDetails)
            }
            .alert("The book couldn't be removed", isPresented: Binding(get: { removeProblem != nil }, set: { if !$0 { removeProblem = nil } })) {
                Button("OK") {}
            } message: {
                Text(removeProblem ?? "")
            }
            .alert(booksFolderQuestion, isPresented: Binding(get: { SyncManager.shared.booksFolder != nil && library.progress == nil },
                                                             set: { if !$0 { SyncManager.shared.booksFolder = nil } })) {
                Button("Add Books") {
                    if let f = SyncManager.shared.booksFolder { library.add([f.url]) }
                    SyncManager.shared.booksFolder = nil
                }
                Button("Not Now", role: .cancel) { SyncManager.shared.booksFolder = nil }
            } message: {
                Text("Books already on this device are skipped. Books still in the cloud are downloaded.")
            }
            .alert("Check for updates automatically?", isPresented: Binding(get: { Updates.shared.asking },
                                                                           set: { Updates.shared.asking = $0 })) {
                Button("Check Automatically") { Updates.shared.automatic = true }
                Button("Not Now", role: .cancel) { Updates.shared.automatic = false }
            } message: {
                Text("Once a day, Untitled Reader asks GitHub (where it is published) whether there is a new version. GitHub sees your internet address and the app's version; nothing else is sent. New versions are checked against the app's signature before you're told about them.\n\nYou can change this any time in Appearance.")
            }
            .alert(Updates.shared.available.map { "Version \($0.version) is available" } ?? "",
                   isPresented: Binding(get: { Updates.shared.available != nil },
                                        set: { if !$0 { Updates.shared.available = nil } })) {
                Button("Download") {
                    #if os(macOS)
                    if let u = Updates.shared.available?.url { NSWorkspace.shared.open(u) }
                    #endif
                    Updates.shared.available = nil
                }
                Button("Later", role: .cancel) {}
            } message: {
                Text("You have version \(Updates.current). Download the new one, open it, and drag it to Applications to replace this one. Your books and settings stay.")
            }
            .task { Updates.shared.start() }
            .alert("Books Added", isPresented: Binding(get: { library.summary != nil },
                                                       set: { if !$0 { library.summary = nil } })) {
                Button("OK", role: .cancel) {}
            } message: {
                Text(library.summary ?? "")
            }
            .dropDestination(for: URL.self) { urls, _ in
                library.add(urls)
                return !urls.isEmpty
            }
            .onChange(of: open) { old, new in
                if old != nil, new == nil {  // a book was closed
                    SyncManager.shared.syncNow()
                    library.reload()
                    columns = .all
                }
            }
            .onChange(of: SyncManager.shared.running) { _, running in
                if !running { library.reload() }  // synced positions may have changed
            }
            .sheet(isPresented: $showsSync) {
                LookRoot { SyncSettingsView().scrollContentBackground(.hidden).background(LookBackground()) }
            }
            .sheet(isPresented: $showsAppearance) { LookRoot { AppearanceSettingsView() } }
            .alert("Can't Open the Book", isPresented: Binding(get: { library.error != nil },
                                                               set: { if !$0 { library.error = nil } })) {
                Button("OK", role: .cancel) {}
            } message: {
                Text(library.error ?? "")
            }
            #if os(iOS)
            .fullScreenCover(item: $open) { model in
                LookRoot { ReaderView(model: model) }
            }
            #endif
    }

    @ViewBuilder private var layout: some View {
        #if os(iOS)
        if sizeClass == .compact {
            NavigationStack {
                content(compact: true)
                    .toolbar {
                        ToolbarItem { Button("Sync", systemImage: "arrow.triangle.2.circlepath") { showsSync = true } }
                        appearanceToolbarItem
                    }
            }
        } else {
            split
        }
        #else
        split
        #endif
    }

    private var split: some View {
        NavigationSplitView(columnVisibility: $columns) {
            sidebar
                .navigationSplitViewColumnWidth(min: 200, ideal: 230, max: 300)
        } detail: {
            NavigationStack {
                content(compact: false)
                    .toolbar { appearanceToolbarItem }
                    #if os(macOS)
                    .navigationDestination(item: $open) { model in
                        ReaderView(model: model)
                            .onAppear { columns = .detailOnly }
                    }
                    #endif
            }
        }
        #if os(macOS)
        .frame(minWidth: 720, minHeight: 520)
        #endif
    }

    // MARK: Sidebar

    private var sidebar: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 2) {
                ForEach(Shelf.allCases) { s in
                    Button { shelf = s } label: {
                        Label(s.label, systemImage: s.symbol)
                            .foregroundStyle(look.textColor)
                            .fontWeight(shelf == s ? .semibold : .regular)
                            .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
                            .padding(.horizontal, 12)
                            .contentShape(Rectangle())
                            .background {
                                if shelf == s {
                                    if look.glass {
                                        Color.clear.lookSurface(.selected, in: Capsule())
                                    } else {
                                        Color.clear.lookSurface(.selected, cornerRadius: 8)
                                    }
                                }
                            }
                    }
                    .buttonStyle(.plain)
                    .accessibilityAddTraits(shelf == s ? .isSelected : [])
                }
            }
            .padding(.horizontal, 10)
            .padding(.top, 12)
        }
        .background { if !look.glass { look.raisedColor.ignoresSafeArea() } }
        .safeAreaInset(edge: .bottom) { syncStatus.padding(12) }
        #if os(iOS)
        .toolbar(.hidden, for: .navigationBar)
        #endif
    }

    /// Tick and "Synced", with where and when, at the bottom of the sidebar; a tap opens Sync.
    private var syncStatus: some View {
        let sync = SyncManager.shared
        let (symbol, title, detail, color): (String, String, String, Color) = {
            if sync.mode == .off { return ("icloud.slash", "Sync Off", "Keep your place on every device", look.secondaryColor) }
            if sync.running { return ("arrow.triangle.2.circlepath", "Syncing…", sync.mode.label, look.secondaryColor) }
            if sync.status.hasPrefix("Last synced") {
                let when = sync.status.replacingOccurrences(of: "Last synced ", with: "")
                return ("checkmark.circle.fill", "Synced", "\(sync.mode.label) · \(when)", look.positiveColor)
            }
            return ("exclamationmark.circle", "Not Synced", sync.status, look.secondaryColor)
        }()
        return Button { showsSync = true } label: {
            HStack(alignment: .top, spacing: 8) {
                Image(systemName: symbol).foregroundStyle(color)
                VStack(alignment: .leading, spacing: 2) {
                    Text(title).font(.subheadline.weight(.semibold)).foregroundStyle(look.textColor)
                    Text(detail).font(.caption).foregroundStyle(look.secondaryColor).lineLimit(2)
                }
                Spacer(minLength: 0)
            }
            .padding(10)
            .frame(minHeight: 44)
            .contentShape(Rectangle())
            .lookSurface(.surface, cornerRadius: 9)
        }
        .buttonStyle(.plain)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Sync: \(title), \(detail)")
        .accessibilityHint("Opens sync settings")
        .accessibilityAddTraits(.isButton)
    }

    private var appearanceToolbarItem: some ToolbarContent {
        ToolbarItem {
            Button("Appearance", systemImage: "paintpalette") { showsAppearance = true }
        }
    }

    // MARK: Content

    private var visible: [Library.Entry] {
        let q = search.trimmingCharacters(in: .whitespaces)
        let found = library.books.filter { e in
            shelf.contains(e) && (q.isEmpty || e.title.localizedStandardContains(q) || e.author.localizedStandardContains(q))
        }
        return order == .recent ? found : Library.sorted(found, by: order, plan: library.series)
    }

    /// The book to continue: the most recently read one that isn't finished.
    private var continueBook: Library.Entry? {
        guard search.isEmpty, shelf != .finished else { return nil }
        return library.books.first { $0.reading }
    }

    private func content(compact: Bool) -> some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                header(compact: compact)
                if compact {
                    Picker("Show", selection: $shelf) {
                        ForEach(Shelf.allCases) { Text($0.shortLabel).tag($0) }
                    }
                    .pickerStyle(.segmented)
                    .controlSize(.large)
                }
                if let progress = library.progress {
                    HStack(spacing: 8) {
                        ProgressView().controlSize(.small)
                        Text(progress).font(.subheadline).foregroundStyle(look.secondaryColor)
                    }
                    .accessibilityElement(children: .combine)
                }
                searchField
                if library.books.isEmpty {
                    empty
                } else {
                    if let book = continueBook { continueCard(book) }
                    if order == .series, search.isEmpty, let s = library.series.suggestion { seriesSuggestion(s) }
                    grid(compact: compact)
                }
            }
            .padding(.horizontal, compact ? 20 : 30)
            .padding(.vertical, compact ? 8 : 24)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .scrollDismissesKeyboard(.interactively)
        .background {
            ZStack {
                LookBackground()
                if !look.glass { look.surfaceColor.ignoresSafeArea() }
            }
        }
        .navigationTitle("Library")
        #if os(iOS)
        .toolbarTitleDisplayMode(.inline)
        .toolbar(removing: .title)
        #endif
    }

    private func header(compact: Bool) -> some View {
        HStack(alignment: .center) {
            Text("Library")
                .font(.system(compact ? .title : .largeTitle, design: .serif, weight: .semibold))
                .foregroundStyle(look.textColor)
                .accessibilityAddTraits(.isHeader)
            Spacer()
            sortMenu
            addMenu
        }
    }

    private var booksFolderQuestion: String {
        guard let f = SyncManager.shared.booksFolder else { return "" }
        return "Add the \(f.count) book\(f.count == 1 ? "" : "s") in “\(f.url.lastPathComponent)” to this device?"
    }

    private var pdfQuestion: String {
        let n = library.pendingPDFs.count
        return n == 1 ? "Convert this PDF to EPUB?" : "Convert \(n) PDFs to EPUB?"
    }

    private var sortMenu: some View {
        Menu {
            Picker("Sort By", selection: $order) {
                ForEach(Library.Order.allCases) { Text($0.label).tag($0) }
            }
            .pickerStyle(.inline)
        } label: {
            Label("Sort", systemImage: "arrow.up.arrow.down")
                .labelStyle(.iconOnly)
                .foregroundStyle(look.accentColor)
        }
        .menuStyle(.button)
        .buttonStyle(.borderless)
        .controlSize(.large)
        .fixedSize()
        .accessibilityLabel("Sort Books")
        .accessibilityValue(order.label)
    }

    private var removeQuestion: String {
        guard let e = removing else { return "" }
        return "Remove “\(e.title)” from this device?"
    }

    private var removeDetails: String {
        #if os(macOS)
        "The book file goes to the Trash. Highlights, notes and where you are in the book are kept."
        #else
        "The book file is deleted from this device. Highlights, notes and where you are in the book are kept."
        #endif
    }

    private var addMenu: some View {
        Menu {
            Button("Add Books or a Folder…", systemImage: "square.and.arrow.down") { importing = true }
            Button("Convert PDF to EPUB…", systemImage: "doc.richtext") { convertingPDF = true }
            Button("Add Sample Book", systemImage: "book") { library.addSample() }
        } label: {
            Label("Add Books", systemImage: "plus")
                .foregroundStyle(look.onAccentColor)
        } primaryAction: {
            importing = true
        }
        .menuStyle(.button)
        .buttonStyle(.borderedProminent)
        .buttonBorderShape(.roundedRectangle(radius: 9))
        .controlSize(.large)
        .fixedSize()
        .accessibilityHint("Adds books or a whole folder of books. More choices in the menu.")
    }

    private var searchField: some View {
        HStack(spacing: 8) {
            Image(systemName: "magnifyingglass").foregroundStyle(look.secondaryColor).accessibilityHidden(true)
            TextField("Search", text: $search, prompt: Text("Search books").foregroundStyle(look.secondaryColor))
                .textFieldStyle(.plain)
                .foregroundStyle(look.textColor)
                .autocorrectionDisabled()
                .accessibilityLabel("Search books")
            if !search.isEmpty {
                Button("Clear Search", systemImage: "xmark.circle.fill") { search = "" }
                    .labelStyle(.iconOnly)
                    .buttonStyle(.plain)
                    .foregroundStyle(look.secondaryColor)
                    .frame(minWidth: 44, minHeight: 44)
            }
        }
        .padding(.horizontal, 12)
        .frame(minHeight: 44)
        .lookSurface(.raised, cornerRadius: 9)
        .overlay {
            if !look.glass { RoundedRectangle(cornerRadius: 9, style: .continuous).strokeBorder(look.separatorColor) }
        }
    }

    private var empty: some View {
        VStack(spacing: 14) {
            Image(systemName: "books.vertical").font(.largeTitle).foregroundStyle(look.secondaryColor)
                .accessibilityHidden(true)
            Text("No books yet").font(.system(.title2, design: .serif, weight: .semibold)).foregroundStyle(look.textColor)
            Text("Add an EPUB, or try the sample book.").foregroundStyle(look.secondaryColor)
                .multilineTextAlignment(.center)
            HStack {
                Button { importing = true } label: {
                    Label("Add Books", systemImage: "plus").foregroundStyle(look.onAccentColor)
                }
                .buttonStyle(.borderedProminent)
                Button("Add Sample Book") { library.addSample() }
                    .buttonStyle(.bordered)
            }
            .buttonBorderShape(.roundedRectangle(radius: 9))
            .controlSize(.large)
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, 48)
    }

    // MARK: Continue reading

    private func continueCard(_ book: Library.Entry) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Continue Reading")
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(look.secondaryColor)
                .accessibilityAddTraits(.isHeader)
            HStack(alignment: .top, spacing: 16) {
                CoverView(entry: book)
                    .frame(width: 72)
                VStack(alignment: .leading, spacing: 6) {
                    Text(book.title)
                        .font(.system(.title3, design: .serif, weight: .semibold))
                        .foregroundStyle(look.textColor)
                        .lineLimit(2)
                    Text(continueMeta(book))
                        .font(.footnote)
                        .foregroundStyle(look.secondaryColor)
                        .lineLimit(2)
                    ProgressBar(value: book.progress ?? 0)
                        .frame(maxWidth: 360)
                        .padding(.vertical, 4)
                    Button { openBook(book) } label: {
                        Text("Open").foregroundStyle(look.onAccentColor)
                    }
                    .buttonStyle(.borderedProminent)
                    .buttonBorderShape(.roundedRectangle(radius: 9))
                    .controlSize(.large)
                    .accessibilityLabel("Open \(book.title)")
                }
                Spacer(minLength: 0)
            }
        }
        .padding(16)
        .lookSurface(.raised, cornerRadius: 12)
        .accessibilityElement(children: .contain)
    }

    private func continueMeta(_ b: Library.Entry) -> String {
        [b.author, b.chapter ?? "", b.meta].filter { !$0.isEmpty }.joined(separator: " · ")
    }

    // MARK: Grid

    private func grid(compact: Bool) -> some View {
        let items = visible
        return VStack(alignment: .leading, spacing: 12) {
            if items.isEmpty {
                Text(search.isEmpty ? emptyShelfText : "No books match “\(search)”.")
                    .foregroundStyle(look.secondaryColor)
                    .padding(.vertical, 24)
            }
            LazyVGrid(columns: [GridItem(.adaptive(minimum: compact ? 100 : 130, maximum: 170), spacing: 18, alignment: .top)],
                      alignment: .leading, spacing: 22) {
                ForEach(items) { e in
                    Button { openBook(e) } label: { BookCell(entry: e, series: library.series.labels[e.id]) }
                        .buttonStyle(.plain)
                        .contextMenu {
                            Button("Remove from This Device…", systemImage: "trash", role: .destructive) { removing = e }
                        }
                        .accessibilityAction(named: "Remove from This Device") { removing = e }
                        .accessibilityElement(children: .ignore)
                        .accessibilityLabel([e.title, library.series.labels[e.id] ?? "", e.author, e.meta].filter { !$0.isEmpty }.joined(separator: ", "))
                        .accessibilityHint("Opens the book")
                        .accessibilityAddTraits(.isButton)
                }
            }
        }
    }

    /// "These may be one series": never merged without asking; the answer is kept.
    private func seriesSuggestion(_ s: SeriesPlan.Suggestion) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("These may be one series")
                .font(.headline)
                .foregroundStyle(look.textColor)
            Text(s.names.map { "“\($0)”" }.formatted(.list(type: .and)))
                .font(.subheadline)
                .foregroundStyle(look.secondaryColor)
            HStack(spacing: 10) {
                Button("Combine as “\(s.into)”") { library.answer(s, combine: true) }
                    .buttonStyle(.borderedProminent)
                    .tint(look.accentColor)
                Button("Keep Apart") { library.answer(s, combine: false) }
                    .buttonStyle(.bordered)
            }
        }
        .padding(14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(look.raisedColor, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
        .accessibilityElement(children: .contain)
    }

    private var emptyShelfText: String {
        switch shelf {
        case .library: "No books yet."
        case .reading: "No books in progress."
        case .finished: "No finished books yet."
        }
    }

    private func openBook(_ entry: Library.Entry) {
        do {
            let book = try CoreBook(path: entry.url.path)
            open = ReaderModel(book: book, bookID: entry.id, lookTheme: look.pageTheme)
        } catch {
            library.error = error.localizedDescription
        }
    }
}

/// A book on the shelf: cover, title, one line of meta.
private struct BookCell: View {
    let entry: Library.Entry
    /// "Discworld · 3" when the book is in a series.
    var series: String?
    @Environment(\.look) private var look

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            CoverView(entry: entry)
            Text(entry.title)
                .font(.system(.subheadline, design: .serif, weight: .semibold))
                .foregroundStyle(look.textColor)
                .lineLimit(2)
                .multilineTextAlignment(.leading)
            if let series {
                Text(series)
                    .font(.caption)
                    .foregroundStyle(look.secondaryColor)
                    .lineLimit(1)
            }
            HStack(spacing: 4) {
                if entry.finished {
                    Image(systemName: "checkmark").accessibilityHidden(true)
                }
                Text(entry.meta)
            }
            .font(.caption)
            .foregroundStyle(look.secondaryColor)
        }
        .contentShape(Rectangle())
    }
}

/// The book's own cover, or the plain cover: its title in serif on one of six muted colours
/// picked from the title's bytes, so it is the same on every device (design/STYLE.md).
struct CoverView: View {
    let entry: Library.Entry
    @Environment(\.look) private var look

    nonisolated static let plainColors = ["#8c3b2e", "#3d5a6c", "#5b6b3a", "#b07a2a", "#6b4a6e", "#2b3a55"]

    nonisolated static func plainColor(for title: String) -> String {
        plainColors[title.utf8.reduce(0) { $0 + Int($1) } % plainColors.count]
    }

    var body: some View {
        Color.clear
            .aspectRatio(2.0 / 3.0, contentMode: .fit)
            .overlay {
                if let cover = entry.cover {
                    Image(decorative: cover, scale: 1).resizable().scaledToFill()
                } else {
                    ZStack(alignment: .topLeading) {
                        Color(hex: CoverView.plainColor(for: entry.title))
                        Text(entry.title)
                            .font(.system(.footnote, design: .serif, weight: .semibold))
                            .foregroundStyle(Color(hex: "#fbf8f2"))
                            .lineLimit(5)
                            .minimumScaleFactor(0.7)
                            .padding(10)
                    }
                }
            }
            .clipShape(RoundedRectangle(cornerRadius: 4, style: .continuous))
            .shadow(color: look.coverShadow, radius: 7, y: 6)
            .accessibilityHidden(true)
    }
}

/// Accent fill on the track colour; the percentage is also said in words.
struct ProgressBar: View {
    let value: Double
    @Environment(\.look) private var look

    var body: some View {
        GeometryReader { geo in
            ZStack(alignment: .leading) {
                Capsule().fill(look.trackColor)
                Capsule().fill(look.accentColor).frame(width: max(6, geo.size.width * min(1, max(0, value))))
            }
        }
        .frame(height: 6)
        .accessibilityElement()
        .accessibilityLabel("Progress")
        .accessibilityValue(value.formatted(.percent.precision(.fractionLength(0))))
    }
}

extension ReaderModel: Hashable, Identifiable {
    nonisolated static func == (a: ReaderModel, b: ReaderModel) -> Bool { a === b }
    nonisolated func hash(into h: inout Hasher) { h.combine(ObjectIdentifier(self)) }
}

@main
struct UntitledReaderApp: App {
    @Environment(\.scenePhase) private var scenePhase

    var body: some Scene {
        WindowGroup {
            LookRoot { LibraryView() }
        }
        .onChange(of: scenePhase) { _, phase in
            switch phase {
            case .active: SyncManager.shared.appBecameActive()
            case .background: SyncManager.shared.appWentToBackground()
            default: break
            }
        }
    }
}
