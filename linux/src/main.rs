//! The Linux app: a GTK 4 window with the library and the reading view. WebKitGTK shows one
//! chapter at a time; every readerbook:// request is answered by the core from inside the book,
//! and nothing else loads. The shared page script turns pages and reports back.

mod message;
mod state;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gio, glib};
use reader_core::{Book, Settings};
use webkit::prelude::*;

use message::Message;
use state::State;

const APP_ID: &str = "com.ubik.untitledreader";
const SCHEME: &str = "readerbook";
const ORIGIN: &str = "readerbook://book";

struct Reader {
    book: Option<Rc<Book>>,
    book_id: String,
    spine: usize,
    page: i64,
    pages: i64,
    progression: f64,
    state: State,
}

struct Ui {
    window: gtk::ApplicationWindow,
    stack: gtk::Stack,
    list: gtk::ListBox,
    web: webkit::WebView,
    chapter: gtk::Label,
    status: gtk::Label,
    reader_bar: gtk::Box,
    contents: gtk::Button,
    bottom_bar: gtk::Box,
    theme_buttons: Vec<(state::Theme, gtk::ToggleButton)>,
    library_bar: gtk::Box,
    css: gtk::CssProvider,
}

type Shared = Rc<(Ui, RefCell<Reader>)>;

fn main() -> glib::ExitCode {
    let app = gtk::Application::builder().application_id(APP_ID).build();
    app.connect_activate(build);
    app.run()
}

fn books_folder() -> PathBuf {
    let dir = State::folder().join("Books");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

fn build(app: &gtk::Application) {
    let window = gtk::ApplicationWindow::builder().application(app).title("Untitled Reader").default_width(900).default_height(1000).build();
    let header = gtk::HeaderBar::new();
    window.set_titlebar(Some(&header));

    let library_bar = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let import = gtk::Button::with_label("Import EPUB…");
    let sample = gtk::Button::with_label("Add Sample Book");
    library_bar.append(&import);
    library_bar.append(&sample);
    header.pack_start(&library_bar);

    // Top bar (in the window's title bar on desktop): Library, the title, Contents.
    let reader_bar = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let back = button("go-previous-symbolic", "Library");
    reader_bar.append(&back);
    reader_bar.set_visible(false);
    header.pack_start(&reader_bar);
    let contents = button("view-list-symbolic", "Contents");
    contents.set_visible(false);
    header.pack_end(&contents);

    // Bottom bar, shown on a tap in the middle of the page: previous page, smaller text, the
    // three themes, larger text, next page (design/STYLE.md).
    let bottom_bar = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    bottom_bar.add_css_class("reader-bar");
    bottom_bar.set_halign(gtk::Align::Fill);
    bottom_bar.set_valign(gtk::Align::End);
    let inner = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    inner.set_halign(gtk::Align::Center);
    inner.set_hexpand(true);
    let previous = text_button("‹", "Previous page");
    let smaller = text_button("A−", "Smaller text");
    let larger = text_button("A+", "Larger text");
    let next = text_button("›", "Next page");
    let themes = gtk::Box::new(gtk::Orientation::Horizontal, 2);
    themes.update_property(&[gtk::accessible::Property::Label("Theme")]);
    let mut theme_buttons = Vec::new();
    for t in state::Theme::ALL {
        let b = gtk::ToggleButton::with_label(reader_core::Theme::parse(t.key()).label());
        b.add_css_class("theme");
        if let Some((_, first)) = theme_buttons.first() {
            b.set_group(Some(first));
        }
        themes.append(&b);
        theme_buttons.push((t, b));
    }
    for w in [previous.upcast_ref::<gtk::Widget>(), smaller.upcast_ref(), themes.upcast_ref(), larger.upcast_ref(), next.upcast_ref()] {
        inner.append(w);
    }
    bottom_bar.append(&inner);
    bottom_bar.set_visible(false);

    let list = gtk::ListBox::new();
    list.set_placeholder(Some(&gtk::Label::new(Some("No books yet. Import an EPUB, or add the sample book."))));
    let scroller = gtk::ScrolledWindow::builder().child(&list).vexpand(true).build();

    let web = make_web_view();
    web.set_vexpand(true);
    let overlay = gtk::Overlay::new();
    overlay.set_child(Some(&web));
    overlay.add_overlay(&bottom_bar);
    overlay.set_vexpand(true);
    // Status line: chapter on the left, "Page 4 of 54 · 27%" on the right.
    let chapter = gtk::Label::new(None);
    chapter.set_xalign(0.0);
    chapter.set_hexpand(true);
    chapter.set_ellipsize(gtk::pango::EllipsizeMode::End);
    let status = gtk::Label::new(None);
    let status_row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    status_row.add_css_class("reader-status");
    status_row.append(&chapter);
    status_row.append(&status);
    let reading = gtk::Box::new(gtk::Orientation::Vertical, 0);
    reading.add_css_class("reader-page");
    reading.append(&overlay);
    reading.append(&status_row);

    let stack = gtk::Stack::new();
    stack.add_named(&scroller, Some("library"));
    stack.add_named(&reading, Some("reader"));
    window.set_child(Some(&stack));

    let css = gtk::CssProvider::new();
    gtk::style_context_add_provider_for_display(&gtk::prelude::WidgetExt::display(&window), &css, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);

    let shared: Shared = Rc::new((
        Ui { window: window.clone(), stack, list, web: web.clone(), chapter, status, reader_bar, contents: contents.clone(), bottom_bar, theme_buttons, library_bar, css },
        RefCell::new(Reader { book: None, book_id: String::new(), spine: 0, page: 0, pages: 1, progression: 0.0, state: State::load() }),
    ));

    install_scheme(&web, &shared);
    install_messages(&web, &shared);

    let s = shared.clone();
    import.connect_clicked(move |_| pick_files(&s));
    let s = shared.clone();
    sample.connect_clicked(move |_| {
        if let Some(path) = sample_path() {
            copy_in(&s, &path);
        }
        reload(&s);
    });
    let s = shared.clone();
    shared.0.list.connect_row_activated(move |_, row| {
        let name = row.widget_name().to_string();
        open_book(&s, &books_folder().join(name));
    });
    let s = shared.clone();
    back.connect_clicked(move |_| close_book(&s));
    let s = shared.clone();
    contents.connect_clicked(move |_| show_contents(&s));
    let s = shared.clone();
    smaller.connect_clicked(move |_| change(&s, |st| st.font_size = st.font_size.saturating_sub(1).max(12)));
    let s = shared.clone();
    larger.connect_clicked(move |_| change(&s, |st| st.font_size = (st.font_size + 1).min(40)));
    let s = shared.clone();
    previous.connect_clicked(move |_| s.0.web.evaluate_javascript("reader.prev()", None, None, gio::Cancellable::NONE, |_| {}));
    let s = shared.clone();
    next.connect_clicked(move |_| s.0.web.evaluate_javascript("reader.next()", None, None, gio::Cancellable::NONE, |_| {}));
    for (t, b) in &shared.0.theme_buttons {
        let (s, t) = (shared.clone(), *t);
        b.connect_toggled(move |b| {
            if b.is_active() && s.1.borrow().state.theme != t {
                change(&s, |st| st.theme = t);
            }
        });
    }

    let s = shared.clone();
    window.connect_close_request(move |_| {
        s.1.borrow().state.save();
        glib::Propagation::Proceed
    });

    apply_colors(&shared);
    reload(&shared);
    window.present();
}

fn text_button(text: &str, label: &str) -> gtk::Button {
    let b = gtk::Button::with_label(text);
    b.set_tooltip_text(Some(label));
    b.update_property(&[gtk::accessible::Property::Label(label)]);
    b
}

fn button(icon: &str, label: &str) -> gtk::Button {
    let b = gtk::Button::from_icon_name(icon);
    b.set_tooltip_text(Some(label));
    b.update_property(&[gtk::accessible::Property::Label(label)]);
    b
}

/// A web view that can do nothing but show the book: no developer tools in release builds,
/// no plugins, no saved data, and only readerbook:// pages.
fn make_web_view() -> webkit::WebView {
    let session = webkit::NetworkSession::new_ephemeral();
    let web = webkit::WebView::builder().network_session(&session).build();
    if let Some(settings) = WebViewExt::settings(&web) {
        settings.set_enable_developer_extras(cfg!(debug_assertions));
        settings.set_enable_back_forward_navigation_gestures(false);
        settings.set_javascript_can_open_windows_automatically(false);
        settings.set_enable_page_cache(false);
    }
    web.connect_decide_policy(|_, decision, kind| {
        if (kind == webkit::PolicyDecisionType::NavigationAction || kind == webkit::PolicyDecisionType::NewWindowAction)
            && let Some(nav) = decision.downcast_ref::<webkit::NavigationPolicyDecision>()
        {
            let uri = nav.navigation_action().and_then(|mut a| a.request()).and_then(|r| r.uri()).map(|u| u.to_string()).unwrap_or_default();
            if !uri.starts_with(ORIGIN) && uri != "about:blank" {
                decision.ignore();
                return true;
            }
        }
        false
    });
    web
}

fn install_scheme(web: &webkit::WebView, shared: &Shared) {
    let Some(context) = web.context() else { return };
    if let Some(security) = context.security_manager() {
        security.register_uri_scheme_as_secure(SCHEME);
        security.register_uri_scheme_as_cors_enabled(SCHEME);
    }
    let s = shared.clone();
    context.register_uri_scheme(SCHEME, move |request| {
        let path = request.path().map(|p| p.to_string()).unwrap_or_default();
        let book = s.1.borrow().book.clone();
        match book.as_ref().map(|b| b.resource(&path)) {
            Some(Ok((bytes, mime))) => {
                let len = bytes.len() as i64;
                let stream = gio::MemoryInputStream::from_bytes(&glib::Bytes::from_owned(bytes));
                let response = webkit::URISchemeResponse::new(&stream, len);
                let (content_type, charset) = match mime.split_once(';') {
                    Some((t, rest)) => (t.trim().to_string(), rest.split_once('=').map(|(_, v)| v.trim().to_string())),
                    None => (mime.clone(), None),
                };
                response.set_content_type(&content_type);
                let headers = webkit::soup::MessageHeaders::new(webkit::soup::MessageHeadersType::Response);
                match charset {
                    Some(c) => headers.append("Content-Type", &format!("{content_type}; charset={c}")),
                    None => headers.append("Content-Type", &content_type),
                }
                headers.append("Cache-Control", "no-store");
                response.set_http_headers(headers);
                request.finish_with_response(&response);
            }
            _ => request.finish_error(&mut glib::Error::new(gio::IOErrorEnum::NotFound, "Not in the book")),
        }
    });
}

fn install_messages(web: &webkit::WebView, shared: &Shared) {
    let Some(manager) = web.user_content_manager() else { return };
    manager.register_script_message_handler("reader", None);
    let s = shared.clone();
    manager.connect_script_message_received(Some("reader"), move |_, value| {
        if let Some(m) = Message::parse(&value.to_str()) {
            handle(&s, m);
        }
    });
}

fn sample_path() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    [dir.join("long-sample.epub"), dir.join("../share/untitled-reader/long-sample.epub"), dir.join("../../../samples/long-sample.epub")]
        .into_iter()
        .find(|p| p.exists())
}

fn pick_files(shared: &Shared) {
    let filter = gtk::FileFilter::new();
    filter.add_suffix("epub");
    filter.set_name(Some("EPUB books"));
    let filters = gio::ListStore::new::<gtk::FileFilter>();
    filters.append(&filter);
    let dialog = gtk::FileDialog::builder().title("Import EPUB").filters(&filters).build();
    let s = shared.clone();
    dialog.open_multiple(Some(&shared.0.window), gio::Cancellable::NONE, move |result| {
        if let Ok(files) = result {
            for i in 0..files.n_items() {
                if let Some(path) = files.item(i).and_downcast::<gio::File>().and_then(|f| f.path()) {
                    copy_in(&s, &path);
                }
            }
        }
        reload(&s);
    });
}

/// Copies next to the destination first, so a cut-off copy never looks like a book.
fn copy_in(shared: &Shared, source: &Path) {
    let name: String = source
        .file_name()
        .map(|n| n.to_string_lossy().chars().map(|c| if c.is_alphanumeric() || " ._-".contains(c) { c } else { '_' }).collect())
        .unwrap_or_else(|| "book.epub".into());
    let folder = books_folder();
    let temp = folder.join(format!(".incoming-{}", glib::monotonic_time()));
    let result = std::fs::copy(source, &temp).and_then(|_| std::fs::rename(&temp, folder.join(&name)));
    if let Err(e) = result {
        let _ = std::fs::remove_file(&temp);
        alert(shared, "Can't add the book", &e.to_string());
    }
}

fn reload(shared: &Shared) {
    let list = &shared.0.list;
    while let Some(row) = list.row_at_index(0) {
        list.remove(&row);
    }
    let names: Vec<String> = std::fs::read_dir(books_folder())
        .map(|d| d.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.to_lowercase().ends_with(".epub")).collect())
        .unwrap_or_default();
    let mut books: Vec<(String, String)> = names.into_iter().map(|n| (title_of(&books_folder().join(&n)), n)).collect();
    books.sort_by_key(|(title, _)| title.to_lowercase());
    for (title, name) in books {
        let title = title.as_str();
        let label = gtk::Label::new(Some(title));
        label.set_xalign(0.0);
        label.set_margin_top(12);
        label.set_margin_bottom(12);
        label.set_margin_start(16);
        let row = gtk::ListBoxRow::new();
        row.set_child(Some(&label));
        row.set_widget_name(&name);
        row.update_property(&[gtk::accessible::Property::Label(title)]);
        list.append(&row);
    }
}

/// The book's own title, or its file name when it has none. Titles already read are kept, by
/// file name, size and date, so each book is opened only once.
fn title_of(path: &Path) -> String {
    thread_local! {
        static TITLES: RefCell<std::collections::HashMap<String, String>> = RefCell::default();
    }
    let meta = std::fs::metadata(path).ok();
    let modified = meta.as_ref().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos());
    let key = format!("{}|{}|{}", path.display(), meta.map_or(0, |m| m.len()), modified);
    if let Some(known) = TITLES.with(|t| t.borrow().get(&key).cloned()) {
        return known;
    }
    let own = path.to_str().and_then(|p| Book::open_path(p, ORIGIN).ok()).map(|b| b.meta.title.trim().to_string()).unwrap_or_default();
    let title = if own.is_empty() { path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default() } else { own };
    TITLES.with(|t| t.borrow_mut().insert(key, title.clone()));
    title
}

fn alert(shared: &Shared, title: &str, detail: &str) {
    let dialog = gtk::AlertDialog::builder().message(title).detail(detail).build();
    dialog.show(Some(&shared.0.window));
}

fn open_book(shared: &Shared, path: &Path) {
    let started = std::time::Instant::now();
    let book = match Book::open_path(&path.to_string_lossy(), ORIGIN) {
        Ok(b) => Rc::new(b),
        Err(e) => return alert(shared, "Can't open the book", &e.to_string()),
    };
    let id = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let (spine, progression) = {
        let mut r = shared.1.borrow_mut();
        book.set_settings(Settings::parse(&r.state.core_settings()));
        r.book = Some(book.clone());
        r.book_id = id.clone();
        r.state.positions.get(&id).copied().unwrap_or((0, 0.0))
    };
    shared.0.window.set_title(Some(&book.meta.title));
    shared.0.stack.set_visible_child_name("reader");
    shared.0.library_bar.set_visible(false);
    shared.0.reader_bar.set_visible(true);
    shared.0.contents.set_visible(true);
    load(shared, spine.min(book.meta.spine.len().saturating_sub(1)), &format!("rp={progression}"));
    eprintln!("opened in {:.1} ms", started.elapsed().as_secs_f64() * 1000.0);
}

fn close_book(shared: &Shared) {
    shared.0.web.load_uri("about:blank");
    {
        let mut r = shared.1.borrow_mut();
        r.state.save();
        r.book = None;
    }
    shared.0.window.set_title(Some("Untitled Reader"));
    shared.0.stack.set_visible_child_name("library");
    shared.0.reader_bar.set_visible(false);
    shared.0.contents.set_visible(false);
    shared.0.bottom_bar.set_visible(false);
    shared.0.library_bar.set_visible(true);
}

fn load(shared: &Shared, index: usize, fragment: &str) {
    let href = {
        let mut r = shared.1.borrow_mut();
        let Some(book) = r.book.clone() else { return };
        let Some(item) = book.meta.spine.get(index) else { return };
        r.spine = index;
        item.href.split('/').map(|p| glib::Uri::escape_string(p, None, false).to_string()).collect::<Vec<_>>().join("/")
    };
    shared.0.web.load_uri(&format!("{ORIGIN}/{href}#{fragment}"));
}

fn go(shared: &Shared, href: &str) {
    let (path, fragment) = href.split_once('#').unwrap_or((href, "rp=0"));
    let index = shared.1.borrow().book.as_ref().and_then(|b| b.meta.spine.iter().position(|s| s.href == path));
    if let Some(i) = index {
        load(shared, i, fragment);
    }
}

fn change(shared: &Shared, f: impl FnOnce(&mut State)) {
    {
        let mut r = shared.1.borrow_mut();
        f(&mut r.state);
        r.state.save();
        if let Some(b) = &r.book {
            b.set_settings(Settings::parse(&r.state.core_settings()));
        }
    }
    apply_colors(shared);
    shared.0.web.evaluate_javascript("reader.restyle()", None, None, gio::Cancellable::NONE, |_| {});
}

/// The theme's colours come from the core, like on every other platform (design/STYLE.md).
fn apply_colors(shared: &Shared) {
    let theme = shared.1.borrow().state.theme;
    let p = reader_core::Theme::parse(theme.key()).palette();
    let light = reader_core::Theme::Paper.palette().accent;
    shared.0.css.load_from_string(&format!(
        "@define-color accent_bg_color {light}; @define-color accent_color {light};\
         .reader-page {{ background: {bg}; }}\
         .reader-status {{ color: {sec}; background: {bg}; font-size: 0.8em; padding: 4px 24px 8px 24px; }}\
         .reader-bar {{ background: {bar}; padding: 6px 8px 10px 8px; }}\
         .reader-bar button {{ color: {accent}; background: none; border: none; box-shadow: none; min-width: 40px; }}\
         .reader-bar button.theme {{ border-radius: 14px; padding-left: 14px; padding-right: 14px; }}\
         .reader-bar button.theme:checked {{ background: {accent}; color: {bar}; }}",
        bg = p.background,
        sec = p.secondary,
        bar = p.bar,
        accent = p.accent,
    ));
    if let Ok(rgba) = gtk::gdk::RGBA::parse(p.background) {
        shared.0.web.set_background_color(&rgba);
    }
    for (t, b) in &shared.0.theme_buttons {
        if *t == theme && !b.is_active() {
            b.set_active(true);
        }
    }
}

fn show_contents(shared: &Shared) {
    let Some(book) = shared.1.borrow().book.clone() else { return };
    let mut entries = Vec::new();
    fn walk(list: &[reader_core::TocEntry], depth: usize, out: &mut Vec<(String, String)>) {
        for e in list {
            out.push((format!("{}{}", "    ".repeat(depth), e.title), e.href.clone()));
            walk(&e.children, depth + 1, out);
        }
    }
    walk(&book.meta.toc, 0, &mut entries);
    let list = gtk::ListBox::new();
    for (title, _) in &entries {
        let label = gtk::Label::new(Some(title));
        label.set_xalign(0.0);
        label.set_margin_top(8);
        label.set_margin_bottom(8);
        label.set_margin_start(12);
        list.append(&label);
    }
    let dialog = gtk::Window::builder().title("Contents").transient_for(&shared.0.window).modal(true).default_width(360).default_height(560).build();
    dialog.set_child(Some(&gtk::ScrolledWindow::builder().child(&list).build()));
    let s = shared.clone();
    let d = dialog.clone();
    list.connect_row_activated(move |_, row| {
        if let Some((_, href)) = entries.get(row.index() as usize) {
            go(&s, href);
        }
        d.close();
    });
    dialog.present();
}

fn handle(shared: &Shared, m: Message) {
    match m.kind.as_str() {
        "ready" | "page" => {
            let text = {
                let mut r = shared.1.borrow_mut();
                r.page = m.page.unwrap_or(0);
                r.pages = m.pages.unwrap_or(1).max(1);
                r.progression = m.progression.unwrap_or(0.0);
                let (id, spine, p) = (r.book_id.clone(), r.spine, r.progression);
                r.state.positions.insert(id, (spine, p));
                let total = r.book.as_ref().map(|b| b.total_progression(spine, p)).unwrap_or(0.0);
                let chapter = r.book.as_ref().map(|b| b.chapter_title(spine)).unwrap_or_default();
                (chapter, reader_core::style::status_line(r.page, r.pages, total))
            };
            shared.0.chapter.set_text(&text.0);
            shared.0.status.set_text(&text.1);
        }
        "boundary" => {
            let (spine, count) = {
                let r = shared.1.borrow();
                (r.spine, r.book.as_ref().map(|b| b.meta.spine.len()).unwrap_or(0))
            };
            if m.dir.as_deref() == Some("next") {
                if spine + 1 < count {
                    load(shared, spine + 1, "rp=0");
                }
            } else if spine > 0 {
                load(shared, spine - 1, "rp=end");
            }
        }
        "menu" => {
            let bar = &shared.0.bottom_bar;
            bar.set_visible(!bar.is_visible());
        }
        "link" => {
            if let Some(h) = m.href {
                go(shared, &h);
            }
        }
        "external" => {
            if let Some(h) = m.href
                && (h.starts_with("https://") || h.starts_with("http://") || h.starts_with("mailto:"))
            {
                let dialog = gtk::AlertDialog::builder().message("Open this link in your browser?").detail(&h).buttons(["Cancel", "Open"]).cancel_button(0).default_button(1).build();
                let window = shared.0.window.clone();
                dialog.choose(Some(&shared.0.window), gio::Cancellable::NONE, move |answer| {
                    if matches!(answer, Ok(1)) {
                        gtk::UriLauncher::new(&h).launch(Some(&window), gio::Cancellable::NONE, |_| {});
                    }
                });
            }
        }
        _ => {}
    }
}
