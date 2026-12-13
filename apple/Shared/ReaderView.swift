import SwiftUI

/// The reading screen: the page, and controls that appear on a tap in the middle of the page.
struct ReaderView: View {
    @State var model: ReaderModel
    @State private var showsContents = false
    @Environment(\.openURL) private var openURL
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        BookWebView(model: model)
            .background(background)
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
            Text(model.book.info.title).font(.headline).lineLimit(1)
                .foregroundStyle(Color(hex: style.text))
            Spacer()
            Button("Contents", systemImage: "list.bullet") { showsContents = true }
        }
        .labelStyle(.iconOnly)
        .padding()
        .tint(Color(hex: style.accent))
        .background(Color(hex: style.bar))
        .environment(\.colorScheme, model.settings.theme == .night ? .dark : .light)
    }

    private var bottomBar: some View {
        HStack(spacing: 20) {
            Button("Previous Page", systemImage: "chevron.left") { model.previous() }
            Button("Smaller Text", systemImage: "textformat.size.smaller") {
                model.settings.fontSize = max(12, model.settings.fontSize - 1)
            }
            Picker("Theme", selection: $model.settings.theme) {
                ForEach(ReadingSettings.Theme.allCases, id: \.self) { t in
                    Text(ThemeStyle.of(t).label).tag(t)
                }
            }
            .pickerStyle(.segmented)
            .frame(maxWidth: 240)
            Button("Larger Text", systemImage: "textformat.size.larger") {
                model.settings.fontSize = min(40, model.settings.fontSize + 1)
            }
            Button("Next Page", systemImage: "chevron.right") { model.next() }
        }
        .labelStyle(.iconOnly)
        .padding()
        .tint(Color(hex: style.accent))
        .background(Color(hex: style.bar))
        .environment(\.colorScheme, model.settings.theme == .night ? .dark : .light)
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

extension BookInfo.TocEntry {
    var optionalChildren: [BookInfo.TocEntry]? { children.isEmpty ? nil : children }
}
