import SwiftUI
import UniformTypeIdentifiers

/// The books on this device: files copied into the app's own folder. P0 keeps it simple; the
/// real library (database, covers, sync) comes from the core in phase P1.
@MainActor
@Observable
final class Library {
    struct Entry: Identifiable, Hashable {
        let url: URL
        var id: String { url.lastPathComponent }
        var name: String { url.deletingPathExtension().lastPathComponent }
    }

    private(set) var books: [Entry] = []
    var error: String?

    static let folder: URL = {
        let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        let dir = base.appendingPathComponent("Books", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir
    }()

    init() { reload() }

    func reload() {
        let files = (try? FileManager.default.contentsOfDirectory(at: Library.folder, includingPropertiesForKeys: nil)) ?? []
        books = files.filter { $0.pathExtension.lowercased() == "epub" }
            .sorted { $0.lastPathComponent.localizedStandardCompare($1.lastPathComponent) == .orderedAscending }
            .map(Entry.init)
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

    var body: some View {
        NavigationStack {
            List(library.books) { entry in
                Button {
                    openBook(entry)
                } label: {
                    Label(entry.name, systemImage: "book.closed")
                }
            }
            .overlay {
                if library.books.isEmpty {
                    ContentUnavailableView {
                        Label("No Books Yet", systemImage: "books.vertical")
                    } description: {
                        Text("Import an EPUB, or open the sample book.")
                    } actions: {
                        Button("Add Sample Book") { library.addSample() }
                    }
                }
            }
            .navigationTitle("Library")
            .toolbar {
                ToolbarItem {
                    Button("Import EPUB…", systemImage: "plus") { importing = true }
                }
            }
            .fileImporter(isPresented: $importing, allowedContentTypes: [UTType(filenameExtension: "epub") ?? .data],
                          allowsMultipleSelection: true) { result in
                if case .success(let urls) = result { urls.forEach(library.add) }
            }
            .navigationDestination(item: $open) { model in
                ReaderView(model: model)
            }
            .alert("Can't Open the Book", isPresented: Binding(get: { library.error != nil },
                                                               set: { if !$0 { library.error = nil } })) {
                Button("OK", role: .cancel) {}
            } message: {
                Text(library.error ?? "")
            }
        }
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
    var body: some Scene {
        WindowGroup {
            LibraryView()
        }
    }
}
