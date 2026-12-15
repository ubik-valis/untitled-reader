import SwiftUI

/// The reading screen: the page, and controls that appear on a tap in the middle of the page.
struct ReaderView: View {
    @State var model: ReaderModel
    @State private var showsContents = false
    @Environment(\.openURL) private var openURL
    @Environment(\.dismiss) private var dismiss
    @Environment(\.scenePhase) private var scenePhase
    /// The app's look: the bars use its colours (design/STYLE.md, "Reading screen").
    @Environment(\.look) private var look

    /// Page turns from a keyboard (Mac, and iPad with a keyboard): the arrow keys and Space.
    /// Invisible buttons, so the shortcuts work while the page has focus.
    private var pageKeys: some View {
        Group {
            Button("Next Page") { model.next() }.keyboardShortcut(.rightArrow, modifiers: [])
            Button("Next Page") { model.next() }.keyboardShortcut(.space, modifiers: [])
            Button("Previous Page") { model.previous() }.keyboardShortcut(.leftArrow, modifiers: [])
            Button("Previous Page") { model.previous() }.keyboardShortcut(.space, modifiers: .shift)
            Button("Search in Book") { model.showSearch() }.keyboardShortcut("f", modifiers: .command)
            Button("Larger Text") { model.textSize(1) }.keyboardShortcut("+", modifiers: .command)
            Button("Larger Text") { model.textSize(1) }.keyboardShortcut("=", modifiers: .command)
            Button("Smaller Text") { model.textSize(-1) }.keyboardShortcut("-", modifiers: .command)
        }
        // While the page's note editor is open, Space and the arrows type into it.
        .disabled(model.pagePanelOpen)
        .frame(width: 0, height: 0)
        .opacity(0)
        .accessibilityHidden(true)
    }

    var body: some View {
        BookWebView(model: model)
            .background(background)
            .onDisappear {
                model.stopKeepingAwake()
                model.stopReadingAloud()
            }
            #if os(iOS)
            // Reading aloud is for while the book is on screen (no background audio).
            .onChange(of: scenePhase) { _, phase in
                if phase == .background { model.stopReadingAloud() }
            }
            #endif
            .fileExporter(isPresented: Binding(get: { model.exportFile != nil }, set: { if !$0 { model.exportFile = nil } }),
                          document: model.exportFile, contentType: model.exportFile?.contentType ?? .plainText,
                          defaultFilename: model.exportFile?.baseName) { _ in model.exportFile = nil }
            // The footer has its own fixed strip, so the page never runs under it and showing
            // the controls doesn't resize the page (which would lay the chapter out again).
            .safeAreaInset(edge: .bottom, spacing: 0) { footer.background(background) }
            .overlay(alignment: .top) {
                if model.showsControls { topBar }
            }
            .overlay(alignment: .bottom) {
                if model.showsControls { bottomBar }
            }
            .accessibilityAction(named: "Next Page") { model.next() }
            .accessibilityAction(named: "Previous Page") { model.previous() }
            .background { pageKeys }
            .sheet(isPresented: $showsContents) { contents }
            .confirmationDialog("Open this link in your browser?", isPresented: externalBinding, titleVisibility: .visible) {
                Button("Open Link") { if let u = model.externalLink { openURL(u) } }
                Button("Cancel", role: .cancel) {}
            } message: {
                Text(model.externalLink?.absoluteString ?? "")
            }
            .onAppear { model.start() }
            .onChange(of: SyncManager.shared.syncedTheme) { _, theme in
                if let theme, theme != model.settings.theme { model.settings.theme = theme }
            }
            #if os(iOS)
            .toolbar(.hidden, for: .navigationBar)
            .statusBarHidden(!model.showsControls)
            #endif
            .navigationTitle(model.book.info.title)
    }

    private var externalBinding: Binding<Bool> {
        Binding(get: { model.externalLink != nil }, set: { if !$0 { model.externalLink = nil } })
    }

    /// The theme's colours, from the core (design/STYLE.md).
    private var style: ThemeStyle { ThemeStyle.of(model.settings.theme) }
    private var background: Color { Color(hex: style.background) }

    private var footer: some View {
        let status = model.status
        return HStack {
            Text(status.chapter).lineLimit(1)
            Spacer()
            Text(status.status)
        }
        .font(.caption2)
        .foregroundStyle(Color(hex: style.secondary))
        .padding(.horizontal, 24)
        .padding(.bottom, 6)
        .allowsHitTesting(false)
        .accessibilityElement(children: .combine)
    }

    private var topBar: some View {
        HStack {
            #if os(iOS)
            Button("Library", systemImage: "chevron.backward") { dismiss() }
            #endif
            Spacer()
            Text(model.book.info.title).font(.system(.headline, design: .serif)).lineLimit(1)
                .foregroundStyle(look.textColor)
            Spacer()
            Button("Search in Book", systemImage: "magnifyingglass") { model.showSearch() }
            Button("Read Aloud", systemImage: "speaker.wave.2") { model.readAloud() }
            Button("Bookmark Page", systemImage: "bookmark") { model.toggleBookmark() }
            Button("Notes and Highlights", systemImage: "note.text") { model.showNotes() }
            Button("Contents", systemImage: "list.bullet") { showsContents = true }
        }
        .labelStyle(.iconOnly)
        .buttonStyle(BarButtonStyle())
        .padding(.horizontal)
        .padding(.vertical, 6)
        .tint(look.accentColor)
        .lookSurface(.surface, in: Rectangle())
        .environment(\.colorScheme, look.colorScheme)
    }

    /// One row where it fits (previous, theme, text settings, next); on a narrow phone the theme
    /// choice gets its own row above, so all four names stay readable.
    private var bottomBar: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 8) {
                Button("Previous Page", systemImage: "chevron.left") { model.previous() }
                themePicker.fixedSize()
                textButton
                Button("Next Page", systemImage: "chevron.right") { model.next() }
            }
            VStack(spacing: 4) {
                themePicker
                HStack {
                    Button("Previous Page", systemImage: "chevron.left") { model.previous() }
                    Spacer()
                    textButton
                    Spacer()
                    Button("Next Page", systemImage: "chevron.right") { model.next() }
                }
            }
        }
        .labelStyle(.iconOnly)
        .buttonStyle(BarButtonStyle())
        .padding(.horizontal)
        .padding(.vertical, 6)
        .tint(look.accentColor)
        .lookSurface(.surface, in: Rectangle())
        .environment(\.colorScheme, look.colorScheme)
    }

    /// "Aa": the page's text settings (size, font, spacing, margins, alignment, publisher styles).
    private var textButton: some View {
        Button("Text Settings", systemImage: "textformat.size") { model.showTextSettings() }
    }

    private var themePicker: some View {
        Picker("Theme", selection: $model.settings.theme) {
            ForEach(ReadingSettings.Theme.allCases, id: \.self) { t in
                Text(ThemeStyle.of(t).label).tag(t)
            }
        }
        .pickerStyle(.segmented)
        .controlSize(.large)
    }

    private var contents: some View {
        NavigationStack {
            List {
                OutlineGroup(model.book.info.toc, children: \.optionalChildren) { entry in
                    Button(entry.title) {
                        showsContents = false
                        model.showsControls = false
                        model.go(to: entry.href)
                    }
                }
            }
            .navigationTitle("Contents")
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Done") { showsContents = false } }
            }
        }
    }
}

/// Icon buttons in the reader's bars: accent coloured, at least 44 points square.
private struct BarButtonStyle: ButtonStyle {
    @Environment(\.look) private var look

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.title3)
            .foregroundStyle(look.accentColor)
            .frame(minWidth: 44, minHeight: 44)
            .contentShape(Rectangle())
            .opacity(configuration.isPressed ? 0.5 : 1)
    }
}

extension BookInfo.TocEntry {
    var optionalChildren: [BookInfo.TocEntry]? { children.isEmpty ? nil : children }
}
