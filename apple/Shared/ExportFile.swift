import SwiftUI
import UniformTypeIdentifiers

/// Notes and highlights exported by the core (Markdown, CSV or JSON), for the save dialog.
struct ExportFile: FileDocument {
    static var readableContentTypes: [UTType] { [.plainText] }
    static var writableContentTypes: [UTType] { [.plainText, .commaSeparatedText, .json, markdown] }
    static let markdown = UTType(filenameExtension: "md", conformingTo: .plainText) ?? .plainText

    let name: String
    let mime: String
    let text: String

    init(name: String, mime: String, text: String) {
        self.name = name
        self.mime = mime
        self.text = text
    }

    init(configuration: ReadConfiguration) throws {
        name = "Notes"
        mime = "text/plain"
        text = configuration.file.regularFileContents.flatMap { String(data: $0, encoding: .utf8) } ?? ""
    }

    /// The file's type, from the type the core gave.
    var contentType: UTType {
        switch mime {
        case "text/csv": .commaSeparatedText
        case "application/json": .json
        case "text/markdown": Self.markdown
        default: .plainText
        }
    }

    /// The name without its extension (the save dialog adds the type's own).
    var baseName: String { (name as NSString).deletingPathExtension }

    func fileWrapper(configuration: WriteConfiguration) throws -> FileWrapper {
        FileWrapper(regularFileWithContents: Data(text.utf8))
    }
}
