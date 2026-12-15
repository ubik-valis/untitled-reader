import SwiftUI
import WebKit
import os

private let log = Logger(subsystem: "com.ubik.untitledreader", category: "reader")

/// Serves every request of the web view from the core. Nothing is loaded from anywhere else.
final class BookSchemeHandler: NSObject, WKURLSchemeHandler {
    let book: CoreBook
    init(book: CoreBook) { self.book = book }

    func webView(_ webView: WKWebView, start task: any WKURLSchemeTask) {
        guard let url = task.request.url, let found = book.resource(path: url.path) else {
            task.didFailWithError(URLError(.fileDoesNotExist))
            return
        }
        // "text/css; charset=utf-8" → type and encoding.
        let parts = found.mime.split(separator: ";").map { $0.trimmingCharacters(in: .whitespaces) }
        let charset = parts.dropFirst().first { $0.hasPrefix("charset=") }.map { String($0.dropFirst(8)) }
        let response = URLResponse(url: url, mimeType: parts.first ?? "application/octet-stream",
                                   expectedContentLength: found.data.count, textEncodingName: charset)
        task.didReceive(response)
        task.didReceive(found.data)
        task.didFinish()
    }

    func webView(_ webView: WKWebView, stop task: any WKURLSchemeTask) {}
}

/// Messages from the page script (reader-js/reader.js).
struct PageMessage: Decodable {
    let type: String
    var page: Int?
    var pages: Int?
    var progression: Double?
    var dir: String?
    /// "boundary": the page already turned into the neighbouring chapter itself.
    var swapped: Bool?
    var href: String?
    var ms: Double?
    var spine: Int?
    var text: String?
    var open: Bool?
    /// "search": the words to look for.
    var query: String?
    /// "settings": the text settings from the page's "Aa" panel.
    var value: String?
    /// "save": the file's name and type (`text` holds its contents).
    var name: String?
    var mime: String?
    /// "speak": the book's language and the speed (1 = usual).
    var lang: String?
    var rate: Double?
}

/// Receives script messages without the web view keeping its owner alive.
private final class WeakHandler: NSObject, WKScriptMessageHandler {
    weak var target: ReaderModel?
    init(_ target: ReaderModel) { self.target = target }
    func userContentController(_ c: WKUserContentController, didReceive message: WKScriptMessage) {
        guard let s = message.body as? String,
              let m = try? JSONDecoder().decode(PageMessage.self, from: Data(s.utf8)) else { return }
        MainActor.assumeIsolated { target?.handle(m, raw: s) }
    }
}

/// Makes the one web view of a reader window, locked down: book scripts never run (the core
/// removes them and the page's security policy blocks them), nothing loads from the network,
/// and navigation can't leave the book.
@MainActor
enum WebViewFactory {
    static func make(for model: ReaderModel) -> WKWebView {
        let config = WKWebViewConfiguration()
        config.setURLSchemeHandler(BookSchemeHandler(book: model.book), forURLScheme: CoreBook.scheme)
        config.userContentController.add(WeakHandler(model), name: "reader")
        config.websiteDataStore = .nonPersistent()
        config.defaultWebpagePreferences.allowsContentJavaScript = true
        config.preferences.javaScriptCanOpenWindowsAutomatically = false
        #if os(iOS)
        config.dataDetectorTypes = []
        config.allowsInlineMediaPlayback = true
        #endif
        let web = WKWebView(frame: .zero, configuration: config)
        web.navigationDelegate = model.navigationGuard
        #if os(iOS)
        web.scrollView.isScrollEnabled = false
        web.scrollView.contentInsetAdjustmentBehavior = .never
        web.allowsLinkPreview = false
        web.isOpaque = false
        #endif
        #if DEBUG
        web.isInspectable = true
        #endif
        return web
    }
}

final class NavigationGuard: NSObject, WKNavigationDelegate {
    func webView(_ webView: WKWebView, decidePolicyFor action: WKNavigationAction) async -> WKNavigationActionPolicy {
        action.request.url?.scheme == CoreBook.scheme ? .allow : .cancel
    }
    #if DEBUG
    /// Debug builds log what the page ended up with, to catch a reader script that didn't run.
    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        let probe = "[typeof window.reader, document.documentElement.scrollWidth, innerWidth, (document.body ? document.body.innerText.length : -1), getComputedStyle(document.documentElement).columnWidth].join('|')"
        webView.evaluateJavaScript(probe) { result, error in
            log.debug("page probe: \(String(describing: result), privacy: .public) \(String(describing: error), privacy: .public)")
        }
    }

    func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: any Error) {
        log.error("load failed: \(error.localizedDescription, privacy: .public)")
    }

    func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: any Error) {
        log.error("load failed early: \(error.localizedDescription, privacy: .public)")
    }
    #endif

    func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
        // The system ended the web content process (memory pressure): reload where we were.
        log.notice("web content process ended; reloading")
        webView.reload()
    }
}

#if os(iOS)
struct BookWebView: UIViewRepresentable {
    let model: ReaderModel
    func makeUIView(context: Context) -> WKWebView { model.webView }
    func updateUIView(_ view: WKWebView, context: Context) {}
}
#else
struct BookWebView: NSViewRepresentable {
    let model: ReaderModel
    func makeNSView(context: Context) -> WKWebView { model.webView }
    func updateNSView(_ view: WKWebView, context: Context) {}
}
#endif
