import SwiftUI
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
        var id: String { url.lastPathComponent }
    }

    private(set) var books: [Entry] = []
    /// Titles already read, by file name, size and date, so each book is opened only once.
    private var titles: [String: String] = [:]
    var error: String?

    static let folder: URL = {
        let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        let dir = base.appendingPathComponent("Books", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir
    }()

    init() { reload() }

    func reload() {
        let keys: [URLResourceKey] = [.fileSizeKey, .contentModificationDateKey]
        let files = (try? FileManager.default.contentsOfDirectory(at: Library.folder, includingPropertiesForKeys: keys)) ?? []
        books = files.filter { $0.pathExtension.lowercased() == "epub" }
            .map { Entry(url: $0, title: title(of: $0)) }
            .sorted { $0.title.localizedStandardCompare($1.title) == .orderedAscending }
    }

    private func title(of url: URL) -> String {
        let v = try? url.resourceValues(forKeys: [.fileSizeKey, .contentModificationDateKey])
        let key = "\(url.lastPathComponent)|\(v?.fileSize ?? 0)|\(v?.contentModificationDate?.timeIntervalSince1970 ?? 0)"
        if let known = titles[key] { return known }
        let own = (try? CoreBook(path: url.path))?.info.title.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        let title = own.isEmpty ? url.deletingPathExtension().lastPathComponent : own
        titles[key] = title
        return title
    }

    /// Copy a picked file in. The copy is made next to its destination and moved into place, so
    /// a cut-off copy never looks like a book.
    func add(_ source: URL) {
        let scoped = source.startAccessingSecurityScopedResource()
        defer { if scoped { source.stopAccessingSecurityScopedResource() } }
        let dest = Library.folder.appendingPathComponent(source.lastPathComponent)
        let temp = Library.folder.appendingPathComponent(".incoming-" + UUID().uuidString)
        do {
            try FileManager.default.copyItem(at: source, to: temp)
            if FileManager.default.fileExists(atPath: dest.path) {
                _ = try FileManager.default.replaceItemAt(dest, withItemAt: temp)
            } else {
                try FileManager.default.moveItem(at: temp, to: dest)
            }
        } catch {
            try? FileManager.default.removeItem(at: temp)
            self.error = error.localizedDescription
        }
        reload()
    }

    func addSample() {
        if let url = Bundle.main.url(forResource: "long-sample", withExtension: "epub") { add(url) }
    }
}

struct LibraryView: View {
    @State private var library = Library()
    @State private var importing = false
    @State private var open: ReaderModel?
    @State private var showsSync = false
    @Environment(\.colorScheme) private var colorScheme

    var body: some View {
        NavigationStack {
            List(library.books) { entry in
                Button {
                    openBook(entry)
                } label: {
                    Label(entry.title, systemImage: "book.closed")
                }
            }
            .overlay {
                if library.books.isEmpty {
                    ContentUnavailableView {
                        Label("No Books Yet", systemImage: "books.vertical")
                    } description: {
                        Text("Import an EPUB, or add the sample book.")
                    } actions: {
                        Button("Add Sample Book") { library.addSample() }
                    }
                }
            }
            .navigationTitle("Library")
            .toolbar {
                ToolbarItem {
                    Button("Sync", systemImage: "arrow.triangle.2.circlepath") { showsSync = true }
                }
                ToolbarItem {
                    Menu("Add Books", systemImage: "plus") {
                        Button("Import EPUB…", systemImage: "square.and.arrow.down") { importing = true }
                        Button("Add Sample Book", systemImage: "book") { library.addSample() }
                    }
                }
            }
            .fileImporter(isPresented: $importing, allowedContentTypes: [UTType(filenameExtension: "epub") ?? .data],
                          allowsMultipleSelection: true) { result in
                if case .success(let urls) = result { urls.forEach(library.add) }
            }
            .navigationDestination(item: $open) { model in
                ReaderView(model: model)
            }
            .onChange(of: open) { old, new in
                if old != nil, new == nil { SyncManager.shared.syncNow() }  // a book was closed
            }
            .sheet(isPresented: $showsSync) { SyncSettingsView() }
            .alert("Can't Open the Book", isPresented: Binding(get: { library.error != nil },
                                                               set: { if !$0 { library.error = nil } })) {
                Button("OK", role: .cancel) {}
            } message: {
                Text(library.error ?? "")
            }
        }
        // The accent of the Paper theme in light mode, of the Night theme in dark mode.
        .tint(Color(hex: ThemeStyle.of(colorScheme == .dark ? .night : .paper).accent))
    }

    private func openBook(_ entry: Library.Entry) {
        do {
            let book = try CoreBook(path: entry.url.path)
            open = ReaderModel(book: book, bookID: entry.id)
        } catch {
            library.error = error.localizedDescription
        }
    }
}

extension ReaderModel: Hashable {
    nonisolated static func == (a: ReaderModel, b: ReaderModel) -> Bool { a === b }
    nonisolated func hash(into h: inout Hasher) { h.combine(ObjectIdentifier(self)) }
}

@main
struct UntitledReaderApp: App {
    @Environment(\.scenePhase) private var scenePhase

    var body: some Scene {
        WindowGroup {
            LibraryView()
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
