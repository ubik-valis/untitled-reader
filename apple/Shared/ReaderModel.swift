import SwiftUI
import WebKit
import os

private let log = Logger(subsystem: "com.ubik.untitledreader", category: "reader")

/// One open book: which file of the book is shown, which page, and the web view showing it.
@MainActor
@Observable
final class ReaderModel {
    let book: CoreBook
    let bookID: String
    @ObservationIgnored let navigationGuard = NavigationGuard()
    @ObservationIgnored private(set) lazy var webView: WKWebView = WebViewFactory.make(for: self)

    private(set) var spine = 0
    /// The chapter on screen was reached by the reader (link, contents, next chapter), not by
    /// opening the book: its first page counts as reading and goes to the other devices.
    private var movedThere = false
    private(set) var page = 0
    private(set) var pages = 1
    private(set) var progression = 0.0
    var showsControls = false
    var externalLink: URL?
    /// The page's note editor or notes list is open: keys belong to the page.
    private(set) var pagePanelOpen = false
    /// Time from opening the book to its first page on screen, for the P0 measurements.
    private(set) var firstPageMs: Double?
    var settings: ReadingSettings {
        didSet {
            guard settings != oldValue else { return }
            Positions.saveSettings(settings)
            if settings.theme != oldValue.theme {
                Positions.themeChosen = true
                SyncManager.shared.themeChanged(settings.theme)
            }
            book.apply(settings)
            webView.evaluateJavaScript("reader.restyle()")
        }
    }

    @ObservationIgnored private let openedAt = ContinuousClock.now
    /// This book's key for sync.
    @ObservationIgnored let syncKey: String

    /// `lookTheme`: the page theme of the current look, used until someone picks a theme.
    init(book: CoreBook, bookID: String, lookTheme: ReadingSettings.Theme? = nil) {
        self.book = book
        self.bookID = bookID
        syncKey = SyncManager.shared.positionKey(for: book, fileName: bookID)
        var s = Positions.settings()
        if !Positions.themeChosen, let lookTheme { s.theme = lookTheme }
        settings = s
        book.apply(settings)
    }

    var totalProgression: Double { book.totalProgression(spine: spine, progression: progression) }

    /// The status line under the page, from the core.
    var status: BookStatus { book.status(spine: spine, page: page, pages: pages, progression: progression) }

    func start() {
        CoreBook.pace = UserDefaults.standard.string(forKey: "pace") ?? ""
        // The synced position is the newest from any device, this one included.
        let synced = SyncManager.shared.syncedPosition(key: syncKey)
        let saved = synced.map { Positions.Saved(spine: $0.spine, progression: $0.progression) } ?? Positions.position(for: bookID)
        let index = min(max(0, saved?.spine ?? 0), book.info.spine.count - 1)
        load(spine: index, fragment: "rp=\(saved?.progression ?? 0)")
        movedThere = false
    }

    func load(spine index: Int, fragment: String) {
        guard book.info.spine.indices.contains(index) else { return }
        spine = index
        movedThere = true
        let href = book.info.spine[index].href
        let escaped = href.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? href
        guard let url = URL(string: "\(CoreBook.origin)/\(escaped)#\(fragment)") else { return }
        webView.load(URLRequest(url: url))
    }

    func go(to href: String) {
        guard let index = book.spineIndex(of: href) else { return }
        let fragment = href.split(separator: "#", maxSplits: 1).dropFirst().first.map(String.init) ?? "rp=0"
        load(spine: index, fragment: fragment)
    }

    func next() { webView.evaluateJavaScript("reader.next()") }
    func previous() { webView.evaluateJavaScript("reader.prev()") }
    func showNotes() {
        showsControls = false
        webView.evaluateJavaScript("reader.notebook()")
    }
    func toggleBookmark() { webView.evaluateJavaScript("reader.bookmark()") }
    /// The page's text settings panel: size, font, spacing, margins, alignment, publisher styles.
    /// Read aloud with a system voice; the page picks the sentences and the next one.
    @ObservationIgnored private lazy var speaker: Speaker = {
        let s = Speaker()
        s.finished = { [weak self] id in
            let quoted = (try? String(data: JSONEncoder().encode(id), encoding: .utf8)) ?? "\"\""
            self?.webView.evaluateJavaScript("reader.spoken(\(quoted))")
        }
        return s
    }()

    func readAloud() { webView.evaluateJavaScript("reader.readAloud()") }

    /// Leaving the book (or the app going to the background) stops the voice.
    func stopReadingAloud() {
        speaker.stop()
        webView.evaluateJavaScript("reader.stopReading()")
    }

    /// A file the notes panel asked to save; ReaderView shows the save dialog while it is set.
    var exportFile: ExportFile?

    /// Shows the system dictionary for the words (Look Up in the page's selection bar). The
    /// system offers to download dictionaries if none is installed.
    func lookUp(_ words: String) {
        #if os(macOS)
        let view = webView
        view.showDefinition(for: NSAttributedString(string: words), at: NSPoint(x: view.bounds.midX - 40, y: view.bounds.midY))
        #else
        guard var top = webView.window?.rootViewController else { return }
        while let next = top.presentedViewController { top = next }
        let reference = UIReferenceLibraryViewController(term: words)
        if let pop = reference.popoverPresentationController {
            pop.sourceView = webView
            pop.sourceRect = CGRect(x: webView.bounds.midX, y: webView.bounds.midY, width: 1, height: 1)
        }
        top.present(reference, animated: true)
        #endif
    }

    func showTextSettings() {
        showsControls = false
        webView.evaluateJavaScript("reader.typography()")
    }

    /// One text size step smaller (-1) or larger (+1); the page works out the step.
    func textSize(_ step: Int) {
        webView.evaluateJavaScript("reader.textSize(\(step < 0 ? -1 : 1))")
    }

    // ---- Keep the screen on while reading (iPhone, iPad) ----
    // Each page turn keeps it on for 10 more minutes; then the usual auto-lock applies again.
    #if os(iOS)
    @ObservationIgnored private var awakeUntil: Task<Void, Never>?
    #endif

    private func keepAwake() {
        #if os(iOS)
        UIApplication.shared.isIdleTimerDisabled = true
        awakeUntil?.cancel()
        awakeUntil = Task { @MainActor in
            try? await Task.sleep(for: .seconds(600))
            if !Task.isCancelled { UIApplication.shared.isIdleTimerDisabled = false }
        }
        #endif
    }

    /// The reader closed: the screen locks as usual again.
    func stopKeepingAwake() {
        #if os(iOS)
        awakeUntil?.cancel()
        awakeUntil = nil
        UIApplication.shared.isIdleTimerDisabled = false
        #endif
    }

    func showSearch() {
        showsControls = false
        webView.evaluateJavaScript("reader.search()")
    }

    /// Searches the book off the main thread and hands the results to the page.
    private func search(_ query: String) {
        let book = self.book
        Task.detached(priority: .userInitiated) {
            guard let json = book.searchJSON(query) else { return }
            await MainActor.run { [weak self] in
                self?.webView.evaluateJavaScript("reader.searchResults(\(json))")
            }
        }
    }

    /// Passes a highlight or note message to the core and its answer back to the page.
    private func annotations(_ message: String) {
        let shownSpine = spine
        SyncManager.shared.annotations(book: book, key: syncKey, spine: spine, message: message) { [weak self] answer in
            // A chapter opened meanwhile gets its own list when it is ready.
            guard let self, self.spine == shownSpine else { return }
            self.webView.evaluateJavaScript("reader.annotations(\(answer))")
        }
    }

    func handle(_ m: PageMessage, raw: String = "") {
        #if DEBUG
        log.debug("message \(m.type, privacy: .public) page \(m.page ?? -1, privacy: .public)/\(m.pages ?? -1, privacy: .public)")
        #endif
        switch m.type {
        case "ready", "page":
            page = m.page ?? 0
            pages = max(1, m.pages ?? 1)
            progression = m.progression ?? 0
            Positions.save(spine: spine, progression: progression, for: bookID)
            // The reading speed the status line learnt so far (one turn behind; fine).
            UserDefaults.standard.set(CoreBook.pace, forKey: "pace")
            if m.type == "page" { keepAwake() }
            // Only turning pages counts as reading: "ready" repeats where the book opened, and
            // stamping that as new could override a newer position from another device.
            if m.type == "page" || movedThere {
                SyncManager.shared.positionChanged(key: syncKey, spine: spine, progression: progression)
            }
            if m.type == "ready" { annotations(#"{"op":"list"}"#) }
            if m.type == "ready", firstPageMs == nil {
                let d = ContinuousClock.now - openedAt
                let ms = Double(d.components.seconds) * 1000 + Double(d.components.attoseconds) / 1e15
                firstPageMs = ms
                log.info("first page after \(ms, format: .fixed(precision: 1), privacy: .public) ms")
            }
        case "boundary":
            if m.swapped == true {
                // The page turned into the neighbouring chapter itself; "ready" follows.
                let s = spine + (m.dir == "next" ? 1 : -1)
                if book.info.spine.indices.contains(s) { spine = s; movedThere = true }
            } else if m.dir == "next" {
                if spine + 1 < book.info.spine.count { load(spine: spine + 1, fragment: "rp=0") }
            } else if spine > 0 {
                load(spine: spine - 1, fragment: "rp=end")
            }
        case "menu":
            showsControls.toggle()
        case "annotations":
            annotations(raw)
        case "search":
            if let q = m.query { search(q) }
        case "settings":
            if let v = m.value { settings.setTypography(v) }
        case "goto":
            if let s = m.spine { load(spine: s, fragment: "rp=\(m.progression ?? 0)") }
        case "speak":
            if let text = m.text, !text.isEmpty, text.count <= 5000, let id = m.value {
                speaker.speak(text, id: id, language: m.lang ?? "", rate: min(3, max(0.5, m.rate ?? 1)))
                keepAwake()
            }
        case "speakStop":
            speaker.stop()
        case "lookup":
            if let words = m.text?.trimmingCharacters(in: .whitespacesAndNewlines), !words.isEmpty, words.count <= 64 {
                lookUp(words)
            }
        case "save":
            // Notes and highlights as Markdown, CSV or JSON: the person picks where (ReaderView).
            if let text = m.text, let name = m.name, !name.isEmpty {
                exportFile = ExportFile(name: name, mime: m.mime ?? "text/plain", text: text)
            }
        case "copy":
            if let text = m.text {
                #if os(macOS)
                NSPasteboard.general.clearContents()
                NSPasteboard.general.setString(text, forType: .string)
                #else
                UIPasteboard.general.string = text
                #endif
            }
        case "panel":
            pagePanelOpen = m.open ?? false
        case "link":
            if let href = m.href { go(to: href) }
        case "external":
            if let href = m.href, let url = URL(string: href), ["http", "https", "mailto"].contains(url.scheme ?? "") {
                externalLink = url
            }
        default:
            break
        }
    }
}

/// Reading positions and settings on this device (UserDefaults, Required Reason CA92.1). With
/// sync on, positions also go to the core's sync state (`SyncManager`).
enum Positions {
    struct Saved { let spine: Int; let progression: Double }

    static func position(for id: String) -> Saved? {
        guard let s = UserDefaults.standard.string(forKey: "position." + id) else { return nil }
        let parts = s.split(separator: "|")
        guard parts.count == 2, let spine = Int(parts[0]), let p = Double(parts[1]) else { return nil }
        return Saved(spine: spine, progression: p)
    }

    static func save(spine: Int, progression: Double, for id: String) {
        UserDefaults.standard.set("\(spine)|\(progression)", forKey: "position." + id)
        UserDefaults.standard.set(Date.now.timeIntervalSince1970, forKey: "lastRead." + id)
    }

    /// When this book was last open on this device, for sorting the library.
    static func lastRead(for id: String) -> Date? {
        let t = UserDefaults.standard.double(forKey: "lastRead." + id)
        return t > 0 ? Date(timeIntervalSince1970: t) : nil
    }

    /// Whether someone picked a page theme (here or on another device). Until then, books open
    /// in the current look's page theme (design/STYLE.md, "Four looks").
    static var themeChosen: Bool {
        get {
            if let chosen = UserDefaults.standard.object(forKey: "theme.chosen") as? Bool { return chosen }
            // Before looks existed: a theme other than the old default was a choice.
            return UserDefaults.standard.data(forKey: "settings") != nil && settings().theme != .paper
        }
        set { UserDefaults.standard.set(newValue, forKey: "theme.chosen") }
    }

    static func settings() -> ReadingSettings {
        guard let d = UserDefaults.standard.data(forKey: "settings"),
              let s = try? JSONDecoder().decode(ReadingSettings.self, from: d) else { return ReadingSettings() }
        return s
    }

    static func saveSettings(_ s: ReadingSettings) {
        UserDefaults.standard.set(try? JSONEncoder().encode(s), forKey: "settings")
    }
}
