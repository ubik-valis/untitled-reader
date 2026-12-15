//! The Linux app: a GTK 4 window with the library and the reading view. WebKitGTK shows one
//! chapter at a time; every readerbook:// request is answered by the core from inside the book,
//! and nothing else loads. The shared page script turns pages and reports back. Sync
//! (docs/SYNC.md) runs on a worker thread; see sync.rs. The library is in library.rs, the
//! "Paper & Shelf" looks in appearance.rs and look.rs (design/STYLE.md).

mod appearance;
mod library;
mod look;
mod message;
mod speech;
mod state;
mod sync;
mod update;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gtk::prelude::*;
use gtk::{gio, glib};
use reader_core::sync::session::{Outcome, Session, THEME_KEY, book_key, parse_position, position_value};
use reader_core::sync::setup::Check;
use reader_core::{Book, Settings};
use webkit::prelude::*;

use message::Message;
use state::{Look, State, SyncMode, Theme};

const APP_ID: &str = "com.ubik.untitledreader";
const SCHEME: &str = "readerbook";
const ORIGIN: &str = "readerbook://book";

struct Reader {
    /// Shared with worker threads (search), so an Arc.
    book: Option<Arc<Book>>,
    book_id: String,
    spine: usize,
    page: i64,
    pages: i64,
    progression: f64,
    state: State,
    /// The open book's sync key ([`book_key`]).
    sync_key: String,
    /// Reached by the reader (link, contents, next chapter), not by opening: counts as reading.
    moved_there: bool,
    sync: SyncRun,
    /// The look on screen, from the Appearance setting and the desktop.
    look: Look,
    desktop: appearance::Desktop,
    /// Keeps the desktop's settings changes coming.
    portal: Option<gio::SignalSubscription>,
    shelf: library::Shelf,
    /// The window's width, and whether the library is one column.
    width: i32,
    narrow: bool,
    /// The page's note editor or notes list is open: the page buttons don't turn pages.
    panel_open: bool,
}

/// Sync as it runs in this window.
#[derive(Default)]
struct SyncRun {
    /// Open while sync is on.
    session: Option<Arc<Session>>,
    /// The synced values as of the last sync, plus this computer's edits since. While a sync
    /// runs it holds the session's lock, and reading from it would block the window.
    values: std::collections::BTreeMap<String, String>,
    running: bool,
    /// The last sync worked (the sidebar shows "Synced").
    ok: bool,
    /// Asked for while a sync was running: sync again when it's done.
    again: bool,
    join_library: bool,
    /// From **Connect**, for the next sync to store in the Secret Service.
    new_password: Option<(u64, String)>,
    /// Kept only in memory, for this run, when there is no Secret Service.
    memory_password: Option<String>,
    last_auto: Option<Instant>,
    /// The library-changed question was shown since the user last asked to sync.
    asked_library: bool,
    /// Annotations messages that came while a sync ran (it holds the session's lock, and the
    /// core reads the annotations through it): carried out in order when the sync is done.
    waiting: Vec<Waiting>,
    status: String,
    dialog: Option<glib::WeakRef<gtk::Window>>,
    status_label: Option<glib::WeakRef<gtk::Label>>,
    keyring_label: Option<glib::WeakRef<gtk::Label>>,
    sync_now: Option<glib::WeakRef<gtk::Button>>,
}

/// An annotations message kept for after the running sync.
struct Waiting {
    session: Arc<Session>,
    key: String,
    spine: u32,
    message: String,
    time: u64,
}

/// What asked for a sync.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Why {
    /// Start, closing a book, the timer.
    Auto,
    /// The window came to the front.
    Focus,
    /// **Connect**, **Sync now**, or the answer to the library question.
    User,
}

const NEWER_APP: &str = "Another device uses a newer version of the app; update to sync everything";
const LIBRARY_QUESTION: &str = "This folder holds a different library. Sync with it?";

struct Ui {
    window: gtk::ApplicationWindow,
    stack: gtk::Stack,
    lib: library::LibraryUi,
    web: webkit::WebView,
    chapter: gtk::Label,
    status: gtk::Label,
    reader_bar: gtk::Box,
    /// The reader's header bar buttons on the right: Bookmark page, Notes and highlights, Contents.
    reader_end: gtk::Box,
    bottom_bar: gtk::Box,
    theme_buttons: Vec<(Theme, gtk::ToggleButton)>,
    /// The library's header bar buttons: Add books; Sync and the menu.
    library_bar: gtk::Box,
    library_end: gtk::Box,
    css: gtk::CssProvider,
}

type Shared = Rc<(Ui, RefCell<Reader>)>;

fn main() -> glib::ExitCode {
    let app = gtk::Application::builder().application_id(APP_ID).build();
    app.connect_activate(build);
    app.run()
}

/// Updates (update.rs): asked once; then a quiet daily check, a notice, install on close.
fn start_updates(shared: &Shared) {
    if !update::possible() {
        return;
    }
    if let Some(v) = update::pending() {
        update_ready(shared, &v);
        return;
    }
    if shared.1.borrow().state.update_auto.is_none() {
        let dialog = gtk::AlertDialog::builder()
            .message("Check for updates automatically?")
            .detail("Once a day, Untitled Reader asks GitHub (where it is published) whether there is a new version. GitHub sees your internet address and the app's version; nothing else is sent. A new version downloads in the background, is checked against the app's signature, and installs when you close the app.\n\nYou can change this any time in Preferences.")
            .buttons(["Not Now", "Check Automatically"])
            .cancel_button(0)
            .default_button(1)
            .build();
        let s = shared.clone();
        dialog.choose(Some(&shared.0.window), gio::Cancellable::NONE, move |answer| {
            let yes = matches!(answer, Ok(1));
            {
                let mut r = s.1.borrow_mut();
                r.state.update_auto = Some(yes);
                r.state.save();
            }
            if yes {
                check_updates(&s, true);
            }
        });
    } else {
        check_updates(shared, false);
    }
}

/// Checks if it's on and a day has passed (or `now`).
pub(crate) fn check_updates(shared: &Shared, now: bool) {
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    {
        let mut r = shared.1.borrow_mut();
        if r.state.update_auto != Some(true) || (!now && stamp.saturating_sub(r.state.update_checked) < 24 * 3600) {
            return;
        }
        r.state.update_checked = stamp;
        r.state.save();
    }
    let s = shared.clone();
    update::check_in_background(move |v| update_ready(&s, &v));
}

fn update_ready(shared: &Shared, version: &str) {
    let toast = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    toast.add_css_class("update-bar");
    toast.set_margin_top(8);
    toast.set_margin_start(12);
    toast.set_margin_end(12);
    let label = gtk::Label::new(Some(&format!("Version {version} is ready. It installs when you close the app.")));
    label.set_hexpand(true);
    label.set_xalign(0.0);
    label.set_wrap(true);
    toast.append(&label);
    let restart = gtk::Button::with_label("Restart Now");
    let s = shared.clone();
    restart.connect_clicked(move |_| {
        s.1.borrow().state.save();
        if update::install()
            && let Ok(exe) = std::env::current_exe()
        {
            let _ = std::process::Command::new(exe).spawn();
        }
        if let Some(a) = s.0.window.application() {
            a.quit();
        }
    });
    toast.append(&restart);
    shared.0.lib.content.prepend(&toast);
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

    // Library: Add books on the left; Sync and the menu (Add Sample Book, Preferences) on the right.
    let library_bar = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let import = text_button("Add books", "Add books");
    import.set_tooltip_text(Some("Add books (Ctrl+O)"));
    library_bar.append(&import);
    let menu = gio::Menu::new();
    menu.append(Some("Add Sample Book"), Some("app.add-sample"));
    menu.append(Some("Preferences"), Some("app.preferences"));
    let menu_button = gtk::MenuButton::builder().icon_name("open-menu-symbolic").menu_model(&menu).primary(true).tooltip_text("Main menu").build();
    menu_button.update_property(&[gtk::accessible::Property::Label("Main menu")]);
    let sync_button = text_button("Sync", "Sync");
    let library_end = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    library_end.append(&sync_button);
    library_end.append(&menu_button);
    header.pack_end(&library_end);
    header.pack_start(&library_bar);

    // Top bar (in the window's title bar on desktop): Library, the title, Contents.
    let reader_bar = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let back = button("go-previous-symbolic", "Library");
    reader_bar.append(&back);
    reader_bar.set_visible(false);
    header.pack_start(&reader_bar);
    let contents = button("view-list-symbolic", "Contents");
    let notes = button("accessories-text-editor-symbolic", "Notes and highlights");
    let bookmark = button("bookmark-new-symbolic", "Bookmark page");
    let find = button("edit-find-symbolic", "Search in book");
    let aloud = button("audio-speakers-symbolic", "Read aloud");
    find.set_tooltip_text(Some("Search in book (Ctrl+F)"));
    let reader_end = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    reader_end.append(&find);
    reader_end.append(&aloud);
    reader_end.append(&bookmark);
    reader_end.append(&notes);
    reader_end.append(&contents);
    reader_end.set_visible(false);
    header.pack_end(&reader_end);

    // Bottom bar, shown on a tap in the middle of the page: previous page, the four themes,
    // text settings ("Aa"), next page.
    let bottom_bar = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    bottom_bar.add_css_class("reader-bar");
    bottom_bar.set_halign(gtk::Align::Fill);
    bottom_bar.set_valign(gtk::Align::End);
    let inner = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    inner.set_halign(gtk::Align::Center);
    inner.set_hexpand(true);
    let previous = text_button("‹", "Previous page");
    let text = text_button("Aa", "Text settings");
    let next = text_button("›", "Next page");
    let themes = gtk::Box::new(gtk::Orientation::Horizontal, 2);
    themes.update_property(&[gtk::accessible::Property::Label("Theme")]);
    let mut theme_buttons = Vec::new();
    for t in Theme::ALL {
        let b = gtk::ToggleButton::with_label(t.label());
        b.add_css_class("theme");
        if let Some((_, first)) = theme_buttons.first() {
            b.set_group(Some(first));
        }
        themes.append(&b);
        theme_buttons.push((t, b));
    }
    for w in [previous.upcast_ref::<gtk::Widget>(), themes.upcast_ref(), text.upcast_ref(), next.upcast_ref()] {
        inner.append(w);
    }
    bottom_bar.append(&inner);
    bottom_bar.set_visible(false);

    let lib = library::build();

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
    stack.add_named(&lib.page, Some("library"));
    stack.add_named(&reading, Some("reader"));
    window.set_child(Some(&stack));

    let css = gtk::CssProvider::new();
    gtk::style_context_add_provider_for_display(&gtk::prelude::WidgetExt::display(&window), &css, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);

    let shared: Shared = Rc::new((
        Ui { window: window.clone(), stack, lib, web: web.clone(), chapter, status, reader_bar, reader_end, bottom_bar, theme_buttons, library_bar, library_end, css },
        RefCell::new(Reader {
            book: None,
            book_id: String::new(),
            spine: 0,
            page: 0,
            pages: 1,
            progression: 0.0,
            state: State::load(),
            sync_key: String::new(),
            moved_there: false,
            sync: SyncRun::default(),
            look: Look::Paper,
            desktop: appearance::Desktop::default(),
            portal: None,
            shelf: library::Shelf::All,
            width: 900,
            narrow: false,
            panel_open: false,
        }),
    ));

    install_scheme(&web, &shared);
    install_messages(&web, &shared);

    let s = shared.clone();
    import.connect_clicked(move |_| pick_files(&s));
    let s = shared.clone();
    shared.0.lib.empty_add.connect_clicked(move |_| pick_files(&s));
    let s = shared.clone();
    shared.0.lib.empty_sample.connect_clicked(move |_| add_sample(&s));
    library::connect(&shared);
    add_actions(app, &shared);
    let s = shared.clone();
    back.connect_clicked(move |_| close_book(&s));
    let s = shared.clone();
    contents.connect_clicked(move |_| show_contents(&s));
    let s = shared.clone();
    notes.connect_clicked(move |_| run_js(&s, "reader.notebook()"));
    let s = shared.clone();
    find.connect_clicked(move |_| {
        s.0.web.grab_focus();
        run_js(&s, "reader.search()");
    });
    let s = shared.clone();
    bookmark.connect_clicked(move |_| run_js(&s, "reader.bookmark()"));
    let s = shared.clone();
    aloud.connect_clicked(move |_| {
        s.0.web.grab_focus();
        run_js(&s, "reader.readAloud()");
    });
    let s = shared.clone();
    sync_button.connect_clicked(move |_| show_sync(&s));
    let s = shared.clone();
    text.connect_clicked(move |_| {
        // Out of the panel's way: the panel sits at the bottom of the page.
        s.0.bottom_bar.set_visible(false);
        s.0.web.grab_focus();
        run_js(&s, "reader.typography()");
    });
    let s = shared.clone();
    previous.connect_clicked(move |_| turn(&s, "reader.prev()"));
    let s = shared.clone();
    next.connect_clicked(move |_| turn(&s, "reader.next()"));
    for (t, b) in &shared.0.theme_buttons {
        let (s, t) = (shared.clone(), *t);
        b.connect_toggled(move |b| {
            let current = {
                let r = s.1.borrow();
                r.state.page_theme(r.look)
            };
            if b.is_active() && current != t {
                change(&s, |st| st.theme = Some(t));
                record(&s, THEME_KEY, t.key());
            }
        });
    }

    let s = shared.clone();
    window.connect_close_request(move |_| {
        s.1.borrow().state.save();
        // A downloaded update goes in place as the app closes: the next start is the new version.
        if update::pending().is_some() {
            update::install();
        }
        glib::Propagation::Proceed
    });
    start_updates(&shared);

    let s = shared.clone();
    window.connect_is_active_notify(move |w| {
        if w.is_active() {
            start_sync(&s, Why::Focus);
        }
    });
    let s = shared.clone();
    glib::timeout_add_seconds_local(5 * 60, move || {
        start_sync(&s, Why::Auto);
        glib::ControlFlow::Continue
    });

    appearance::watch(&shared);
    appearance::apply(&shared);
    library::reload(&shared);
    library::show_sync_status(&shared);
    window.present();
    open_session(&shared);
    start_sync(&shared, Why::Auto);
}

/// A menu item or shortcut: its name, what it does and its keys.
type AppAction = (&'static str, Box<dyn Fn(&Shared)>, &'static [&'static str]);

/// Menu items and shortcuts: Ctrl+O adds books, Ctrl+F searches, Ctrl+, opens Preferences.
fn add_actions(app: &gtk::Application, shared: &Shared) {
    let in_library = |s: &Shared| s.0.stack.visible_child_name().as_deref() == Some("library");
    let actions: [AppAction; 4] = [
        ("add-books", Box::new(move |s: &Shared| if in_library(s) { pick_files(s) }), &["<Control>o"]),
        ("add-sample", Box::new(move |s: &Shared| if in_library(s) { add_sample(s) }), &[]),
        ("preferences", Box::new(|s: &Shared| appearance::show_preferences(s)), &["<Control>comma"]),
        // Ctrl+F: the library's search box, or search in the open book.
        (
            "search",
            Box::new(move |s: &Shared| {
                if in_library(s) {
                    s.0.lib.search.grab_focus();
                } else {
                    s.0.web.grab_focus();
                    run_js(s, "reader.search()");
                }
            }),
            &["<Control>f"],
        ),
    ];
    for (name, run, accels) in actions {
        let action = gio::SimpleAction::new(name, None);
        let s = shared.clone();
        action.connect_activate(move |_, _| run(&s));
        app.add_action(&action);
        if !accels.is_empty() {
            app.set_accels_for_action(&format!("app.{name}"), accels);
        }
    }
}

fn add_sample(shared: &Shared) {
    if let Some(path) = sample_path() {
        copy_in(shared, &path);
    }
    library::reload(shared);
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
        let raw = value.to_str();
        if let Some(m) = Message::parse(&raw) {
            handle(&s, m, &raw);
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
    let dialog = gtk::FileDialog::builder().title("Add books").filters(&filters).build();
    let s = shared.clone();
    dialog.open_multiple(Some(&shared.0.window), gio::Cancellable::NONE, move |result| {
        if let Ok(files) = result {
            for i in 0..files.n_items() {
                if let Some(path) = files.item(i).and_downcast::<gio::File>().and_then(|f| f.path()) {
                    copy_in(&s, &path);
                }
            }
        }
        library::reload(&s);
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

fn alert(shared: &Shared, title: &str, detail: &str) {
    let dialog = gtk::AlertDialog::builder().message(title).detail(detail).build();
    dialog.show(Some(&shared.0.window));
}

fn open_book(shared: &Shared, path: &Path) {
    let started = std::time::Instant::now();
    reader_core::pace::set(&shared.1.borrow().state.pace);
    let book = match Book::open_path(&path.to_string_lossy(), ORIGIN) {
        Ok(b) => Arc::new(b),
        Err(e) => return alert(shared, "Can't open the book", &e.to_string()),
    };
    let id = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let (spine, progression) = {
        let mut r = shared.1.borrow_mut();
        r.book = Some(book.clone());
        r.book_id = id.clone();
        book.set_settings(page_settings(&r));
        // The synced position is the newest from any device; otherwise this computer's own.
        let key = book_key(&book.meta.identifier, &id);
        let synced = if r.state.sync.mode == SyncMode::Off {
            None
        } else if r.sync.running {
            r.sync.values.get(&key).cloned()
        } else {
            r.sync.session.as_ref().and_then(|s| s.get(&key))
        };
        let synced = synced.and_then(|v| parse_position(&v)).map(|(s, p)| (s as usize, p));
        r.sync_key = key;
        // Read now: first in the library from here on.
        let mut record = r.state.read.get(&id).cloned().unwrap_or(state::ReadRecord { when: 0, total: 0.0, finished: false, chapter: String::new() });
        record.when = now_secs();
        r.state.read.insert(id.clone(), record);
        synced.or_else(|| r.state.positions.get(&id).copied()).unwrap_or((0, 0.0))
    };
    shared.0.window.set_title(Some(&book.meta.title));
    shared.0.stack.set_visible_child_name("reader");
    // Out of the way while reading, also for screen readers.
    shared.0.lib.page.set_visible(false);
    shared.0.library_bar.set_visible(false);
    shared.0.library_end.set_visible(false);
    shared.0.reader_bar.set_visible(true);
    shared.0.reader_end.set_visible(true);
    if shared.1.borrow().look.glass() {
        appearance::apply(shared);
    }
    load(shared, spine.min(book.meta.spine.len().saturating_sub(1)), &format!("rp={progression}"));
    shared.1.borrow_mut().moved_there = false;
    eprintln!("opened in {:.1} ms", started.elapsed().as_secs_f64() * 1000.0);
}

fn close_book(shared: &Shared) {
    speech::stop();
    shared.0.web.load_uri("about:blank");
    {
        let mut r = shared.1.borrow_mut();
        r.state.save();
        r.book = None;
        r.panel_open = false;
    }
    shared.0.window.set_title(Some("Untitled Reader"));
    shared.0.lib.page.set_visible(true);
    shared.0.stack.set_visible_child_name("library");
    shared.0.reader_bar.set_visible(false);
    shared.0.reader_end.set_visible(false);
    shared.0.bottom_bar.set_visible(false);
    shared.0.library_bar.set_visible(true);
    shared.0.library_end.set_visible(true);
    library::reload(shared);
    if shared.1.borrow().look.glass() {
        appearance::apply(shared);
    }
    start_sync(shared, Why::Auto);
}

fn load(shared: &Shared, index: usize, fragment: &str) {
    let href = {
        let mut r = shared.1.borrow_mut();
        let Some(book) = r.book.clone() else { return };
        let Some(item) = book.meta.spine.get(index) else { return };
        r.spine = index;
        r.moved_there = true;
        r.panel_open = false;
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
    }
    appearance::apply(shared);
    restyle(shared);
}

/// The page picks up new settings without reloading.
fn restyle(shared: &Shared) {
    run_js(shared, "reader.restyle()");
}

/// Runs a command of the page script (reader-js/reader.js).
fn run_js(shared: &Shared, script: &str) {
    shared.0.web.evaluate_javascript(script, None, None, gio::Cancellable::NONE, |_| {});
}

/// Previous or next page, unless the page's note editor or notes list is open.
fn turn(shared: &Shared, script: &str) {
    if !shared.1.borrow().panel_open {
        run_js(shared, script);
    }
}

/// The core's page settings: text size and the page theme (the picked one, else the look's).
fn page_settings(r: &Reader) -> Settings {
    Settings::parse(&r.state.core_settings(r.look))
}

fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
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

fn handle(shared: &Shared, m: Message, raw: &str) {
    match m.kind.as_str() {
        "ready" | "page" => {
            let text = {
                let mut r = shared.1.borrow_mut();
                r.page = m.page.unwrap_or(0);
                r.pages = m.pages.unwrap_or(1).max(1);
                r.progression = m.progression.unwrap_or(0.0);
                let (id, spine, p) = (r.book_id.clone(), r.spine, r.progression);
                r.state.positions.insert(id, (spine, p));
                // Opening repeats where the book opened; only reading (turning pages or moving to a
                // chapter) is stamped, so it can't override a newer place from another device.
                if r.sync.session.is_some() && !r.sync_key.is_empty() && (m.kind == "page" || r.moved_there) {
                    let key = r.sync_key.clone();
                    record_in(&mut r.sync, &key, &position_value(spine as u32, p));
                }
                let total = r.book.as_ref().map(|b| b.total_progression(spine, p)).unwrap_or(0.0);
                // The status line also teaches the reading speed for "time left" (core pace.rs).
                let (chapter, status) = r.book.as_ref().map(|b| b.status(spine, r.page, r.pages, p)).unwrap_or_default();
                r.state.pace = reader_core::pace::get();
                let last = r.book.as_ref().map_or(0, |b| b.meta.spine.len().saturating_sub(1));
                let finished = spine >= last && r.page + 1 >= r.pages;
                let id = r.book_id.clone();
                r.state.read.insert(id, state::ReadRecord { when: now_secs(), total, finished, chapter: chapter.clone() });
                (chapter, status)
            };
            shared.0.chapter.set_text(&text.0);
            shared.0.status.set_text(&text.1);
            if m.kind == "ready" {
                annotations(shared, r#"{"op":"list"}"#);
            }
        }
        "annotations" => annotations(shared, raw),
        "settings" => {
            let fresh = |v: &String| State::valid_typography(v) && shared.1.borrow().state.typography != *v;
            if let Some(v) = m.value.filter(fresh) {
                change(shared, |st| st.typography = v);
            }
        }
        "search" => {
            if let Some(q) = m.query.filter(|q| !q.is_empty() && q.chars().count() <= 200) {
                search(shared, q);
            }
        }
        "speak" => {
            if let (Some(text), Some(id)) = (m.text.filter(|t| !t.is_empty() && t.chars().count() <= 5000), m.value) {
                if !speech::available() {
                    let note = reader_core::json::quote("Read aloud needs Speech Dispatcher. Install the speech-dispatcher package.");
                    run_js(shared, &format!("reader.stopReading({note})"));
                } else {
                    let s = shared.clone();
                    speech::speak(&text, m.lang.as_deref().unwrap_or(""), m.rate.unwrap_or(1.0), move |ok| {
                        if ok {
                            run_js(&s, &format!("reader.spoken({})", reader_core::json::quote(&id)));
                        } else {
                            run_js(&s, &format!("reader.stopReading({})", reader_core::json::quote("The voice stopped.")));
                        }
                    });
                }
            }
        }
        "speakStop" => speech::stop(),
        "lookup" => {
            if let Some(word) = m.text.filter(|w| !w.is_empty() && w.chars().count() <= 200) {
                look_up(shared, word, None);
            }
        }
        "addDictionary" => add_dictionary(shared, m.text.unwrap_or_default()),
        "removeDictionary" => {
            if let Some(id) = m.value.filter(|v| !v.is_empty()) {
                let dir = dictionary_folder();
                let _ = reader_core::dict::remove(&dir, &id);
                look_up(shared, m.text.unwrap_or_default(), None);
            }
        }
        "goto" => {
            let count = shared.1.borrow().book.as_ref().map_or(0, |b| b.meta.spine.len());
            if let Some(spine) = m.spine.and_then(|s| usize::try_from(s).ok()).filter(|&s| s < count) {
                let p = m.progression.filter(|p| p.is_finite()).unwrap_or(0.0).clamp(0.0, 1.0);
                load(shared, spine, &format!("rp={p}"));
            }
        }
        "save" => {
            // Notes and highlights as Markdown, CSV or JSON: the person picks where.
            if let (Some(text), Some(name)) = (m.text, m.name.filter(|n| !n.is_empty())) {
                save_export(shared, &name, text);
            }
        }
        "copy" => {
            if let Some(text) = m.text {
                gtk::prelude::WidgetExt::display(&shared.0.window).clipboard().set_text(&text);
            }
        }
        "panel" => shared.1.borrow_mut().panel_open = m.open.unwrap_or(false),
        "boundary" => {
            let (spine, count) = {
                let r = shared.1.borrow();
                (r.spine, r.book.as_ref().map(|b| b.meta.spine.len()).unwrap_or(0))
            };
            if m.swapped == Some(true) {
                // The page turned into the neighbouring chapter itself; "ready" follows.
                let next = m.dir.as_deref() == Some("next");
                if (next && spine + 1 < count) || (!next && spine > 0) {
                    let mut r = shared.1.borrow_mut();
                    r.spine = if next { spine + 1 } else { spine - 1 };
                    r.moved_there = true;
                }
            } else if m.dir.as_deref() == Some("next") {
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

// --- Highlights, notes and bookmarks (docs/ANNOTATIONS.md) ---

/// Carries out an annotations message from the page script and sends the core's answer back
/// with `reader.annotations(…)`. They live in the sync session, which is open with sync on or
/// off (see `open_session`).
/// Searches the book on a worker thread; the results go to the page if the book is still open.
fn search(shared: &Shared, query: String) {
    let Some(book) = shared.1.borrow().book.clone() else { return };
    let s = shared.clone();
    glib::spawn_future_local(async move {
        let worker = book.clone();
        let Ok(json) = gio::spawn_blocking(move || worker.search_json(&query)).await else { return };
        let same = s.1.borrow().book.as_ref().is_some_and(|b| Arc::ptr_eq(b, &book));
        if same {
            // The answer is JSON, so also a JavaScript expression.
            run_js(&s, &format!("reader.searchResults({json})"));
        }
    });
}

fn annotations(shared: &Shared, message: &str) {
    let answer = {
        let mut r = shared.1.borrow_mut();
        let (Some(book), Some(session)) = (r.book.clone(), r.sync.session.clone()) else { return };
        if r.sync_key.is_empty() {
            return;
        }
        let (key, spine, time) = (r.sync_key.clone(), r.spine as u32, sync::now());
        if r.sync.running {
            // Reading the annotations would wait for the sync and block the window.
            r.sync.waiting.push(Waiting { session, key, spine, message: message.to_string(), time });
            return;
        }
        reader_core::annotations::apply(&session, Some(&book.meta), &key, spine, message, time)
    };
    // The answer is JSON, so also a JavaScript expression.
    run_js(shared, &format!("reader.annotations({answer})"));
}

/// Carries out the annotations messages that came during a sync, in order. Answers go to the
/// page when it still shows the same book and chapter; otherwise it gets a fresh list.
fn run_waiting(shared: &Shared, waiting: Vec<Waiting>) {
    let mut refresh = false;
    for w in waiting {
        let (book, key, spine) = {
            let r = shared.1.borrow();
            (r.book.clone().filter(|_| r.sync_key == w.key), r.sync_key.clone(), r.spine as u32)
        };
        let answer = reader_core::annotations::apply(&w.session, book.as_ref().map(|b| &b.meta), &w.key, w.spine, &w.message, w.time);
        if book.is_some() && w.key == key {
            if w.spine == spine {
                run_js(shared, &format!("reader.annotations({answer})"));
                refresh = false;
            } else {
                refresh = true;
            }
        }
    }
    if refresh {
        annotations(shared, r#"{"op":"list"}"#);
    }
}

// --- Sync (docs/SYNC.md, "Connecting an app") ---

fn sync_state_path() -> PathBuf {
    State::folder().join("sync-state.txt")
}

/// Opens the sync state if it isn't open yet. It stays open with sync off too: highlights,
/// notes and positions are kept there, and only reach other devices while sync is on.
fn open_session(shared: &Shared) {
    let mut r = shared.1.borrow_mut();
    if r.sync.session.is_some() {
        return;
    }
    if !state::valid_device(&r.state.sync.device) {
        match state::new_device() {
            Some(d) => {
                r.state.sync.device = d;
                r.state.save();
            }
            None => {
                r.sync.status = "This computer's sync name is missing. Open Sync and connect again.".into();
                return;
            }
        }
    }
    match Session::open(sync_state_path(), &r.state.sync.device) {
        Ok(s) => {
            r.sync.values = s.values();
            r.sync.session = Some(Arc::new(s));
        }
        Err(e) => r.sync.status = e,
    }
}

/// Records a change for the next sync, when sync is on.
fn record(shared: &Shared, key: &str, value: &str) {
    record_in(&mut shared.1.borrow_mut().sync, key, value);
}

fn record_in(sync: &mut SyncRun, key: &str, value: &str) {
    if let Some(session) = &sync.session {
        session.set(key, Some(value), sync::now());
        sync.values.insert(key.to_string(), value.to_string());
    }
}

fn sync_target(s: &state::SyncSettings) -> Option<sync::Target> {
    match s.mode {
        SyncMode::Off => None,
        SyncMode::Folder => (!s.folder.is_empty()).then(|| sync::Target::Folder(PathBuf::from(&s.folder))),
        SyncMode::WebDav => Some(sync::Target::WebDav { url: s.url.clone(), user: s.user.clone() }),
    }
}

/// Starts a sync on a worker thread, one at a time.
fn start_sync(shared: &Shared, why: Why) {
    let job = {
        let mut r = shared.1.borrow_mut();
        let (Some(session), Some(target)) = (r.sync.session.clone(), sync_target(&r.state.sync)) else { return };
        if why == Why::User {
            r.sync.asked_library = false;
        }
        // Focus comes and goes with every dialog; once a minute is enough for that.
        if why == Why::Focus && r.sync.last_auto.is_some_and(|t| t.elapsed() < Duration::from_secs(60)) {
            return;
        }
        if r.sync.running {
            r.sync.again = true;
            return;
        }
        r.sync.running = true;
        r.sync.ok = false;
        r.sync.last_auto = Some(Instant::now());
        sync::Job {
            session,
            target,
            new_password: r.sync.new_password.take(),
            memory_password: r.sync.memory_password.clone(),
            join_library: std::mem::take(&mut r.sync.join_library),
        }
    };
    if why == Why::User {
        set_sync_status(shared, "Syncing…");
    } else {
        library::show_sync_status(shared);
    }
    let s = shared.clone();
    glib::spawn_future_local(async move {
        let done = gio::spawn_blocking(move || sync::run(job)).await;
        finish_sync(&s, done.unwrap_or_else(|_| sync::Done { outcome: Outcome::Failed("Sync stopped unexpectedly".into()), unstored_password: None }));
    });
}

fn finish_sync(shared: &Shared, done: sync::Done) {
    let waiting = {
        let mut r = shared.1.borrow_mut();
        r.sync.running = false;
        std::mem::take(&mut r.sync.waiting)
    };
    run_waiting(shared, waiting);
    let (again, ask, success) = {
        let mut r = shared.1.borrow_mut();
        r.sync.ok = matches!(&done.outcome, Outcome::Done(report) if !report.newer_app);
        let again = std::mem::take(&mut r.sync.again);
        if r.state.sync.mode == SyncMode::Off {
            // Turned off meanwhile.
            return;
        }
        if let Some(p) = done.unstored_password {
            r.sync.memory_password = Some(p);
        }
        let mut ask = false;
        r.sync.status = match &done.outcome {
            Outcome::Done(report) if report.newer_app => NEWER_APP.to_string(),
            Outcome::Done(report) => {
                let time = glib::DateTime::now_local().and_then(|d| d.format("%H:%M")).map(|t| t.to_string()).unwrap_or_default();
                let devices = if report.devices == 1 { "1 device".to_string() } else { format!("{} devices", report.devices) };
                format!("Last synced {time} · {devices}")
            }
            Outcome::LibraryChanged => {
                ask = !std::mem::replace(&mut r.sync.asked_library, true);
                "This folder holds a different library.".to_string()
            }
            Outcome::Failed(message) => message.clone(),
        };
        (again, ask, matches!(done.outcome, Outcome::Done(_)))
    };
    if success {
        after_sync(shared);
    }
    update_sync_dialog(shared);
    if ask {
        ask_library(shared);
    }
    if again {
        start_sync(shared, Why::Auto);
    }
}

/// Brings in the positions this computer already knew (they never replace a newer one from
/// another device), then takes the synced theme.
fn after_sync(shared: &Shared) {
    let theme = {
        let r = shared.1.borrow();
        let Some(session) = r.sync.session.clone() else { return };
        for (file, &(spine, progression)) in &r.state.positions {
            let path = books_folder().join(file);
            if path.exists() {
                let identifier = library::book_info(&path).identifier;
                session.set_if_absent(&book_key(&identifier, file), &position_value(spine as u32, progression), 0);
            }
        }
        session.get(THEME_KEY)
    };
    // No sync runs now, so this doesn't wait.
    let values = shared.1.borrow().sync.session.as_ref().map(|s| s.values()).unwrap_or_default();
    shared.1.borrow_mut().sync.values = values;
    let current = shared.1.borrow().state.theme;
    if let Some(theme) = theme.as_deref().and_then(|v| Theme::ALL.into_iter().find(|t| t.key() == v))
        && Some(theme) != current
    {
        change(shared, |st| st.theme = Some(theme));
    }
}

fn set_sync_status(shared: &Shared, text: &str) {
    shared.1.borrow_mut().sync.status = text.to_string();
    update_sync_dialog(shared);
}

fn update_sync_dialog(shared: &Shared) {
    let r = shared.1.borrow();
    let status = if r.state.sync.mode == SyncMode::Off {
        "Sync is off."
    } else if r.sync.status.is_empty() {
        "Not synced yet."
    } else {
        r.sync.status.as_str()
    };
    if let Some(label) = r.sync.status_label.as_ref().and_then(|w| w.upgrade()) {
        let devices = match (&r.sync.session, r.state.sync.mode) {
            (Some(s), mode) if mode != SyncMode::Off => other_devices(&s.devices_json(sync::now())),
            _ => String::new(),
        };
        label.set_text(&if devices.is_empty() { status.to_string() } else { format!("{status}\n{devices}") });
    }
    if let Some(label) = r.sync.keyring_label.as_ref().and_then(|w| w.upgrade()) {
        label.set_visible(r.state.sync.mode == SyncMode::WebDav && r.sync.memory_password.is_some());
    }
    if let Some(button) = r.sync.sync_now.as_ref().and_then(|w| w.upgrade()) {
        button.set_sensitive(r.sync.session.is_some() && r.state.sync.mode != SyncMode::Off);
    }
    drop(r);
    library::show_sync_status(shared);
}

/// The other devices sharing the library, one a line: "Mac · active 2 h ago".
fn other_devices(json: &str) -> String {
    let Some(reader_core::json::Value::Arr(items)) = reader_core::json::parse(json) else { return String::new() };
    let lines: Vec<String> = items
        .iter()
        .filter(|d| d.get("self") != Some(&reader_core::json::Value::Bool(true)))
        .filter_map(|d| Some(format!("{} · active {}", d.str("name")?, d.str("ago")?.to_lowercase())))
        .collect();
    lines.join("\n")
}

/// "This folder holds a different library. Sync with it?"
fn ask_library(shared: &Shared) {
    let parent = shared.1.borrow().sync.dialog.as_ref().and_then(|w| w.upgrade()).unwrap_or_else(|| shared.0.window.clone().upcast());
    let dialog = gtk::AlertDialog::builder().message(LIBRARY_QUESTION).buttons(["Turn off sync", "Sync with this folder"]).default_button(1).build();
    let s = shared.clone();
    dialog.choose(Some(&parent), gio::Cancellable::NONE, move |answer| match answer {
        Ok(0) => turn_off(&s),
        Ok(1) => {
            s.1.borrow_mut().sync.join_library = true;
            start_sync(&s, Why::User);
        }
        _ => {}
    });
}

fn turn_off(shared: &Shared) {
    {
        let mut r = shared.1.borrow_mut();
        let was_webdav = r.state.sync.mode == SyncMode::WebDav;
        r.state.sync.mode = SyncMode::Off;
        r.state.save();
        // The session stays open: highlights and notes are kept in it with sync off too.
        r.sync.new_password = None;
        r.sync.memory_password = None;
        r.sync.join_library = false;
        r.sync.status.clear();
        if was_webdav {
            let ticket = sync::keyring::ticket();
            drop(gio::spawn_blocking(move || sync::keyring::clear(ticket)));
        }
    }
    update_sync_dialog(shared);
}

/// What the dialog asks to connect to.
enum Choice {
    Folder(Option<PathBuf>),
    WebDav { url: String, user: String, password: String },
}

/// Settings that passed the checks in [`plan`], to be tested and then saved by [`commit`].
struct Plan {
    settings: state::SyncSettings,
    target: sync::Target,
    /// Typed in the dialog: goes to the Secret Service with the first sync.
    new_password: Option<String>,
    /// For the connection test: the typed or remembered password; `None` uses the stored one.
    test_password: Option<String>,
}

/// Checks what the dialog asks for. Saves nothing.
fn plan(shared: &Shared, choice: Choice) -> Result<Plan, String> {
    let mut r = shared.1.borrow_mut();
    let old = r.state.sync.clone();
    let mut new = old.clone();
    let mut new_password = None;
    let mut same_account = false;
    match choice {
        Choice::Folder(folder) => {
            // Never into a folder of books: sync makes its own "Reader" folder there (core setup.rs).
            let folder = reader_core::sync::setup::sync_folder_in(&folder.ok_or("Choose a folder first.")?);
            let folder = folder.to_str().filter(|f| state::one_line(f)).ok_or("This folder's name can't be used. Choose another folder.")?.to_string();
            new.mode = SyncMode::Folder;
            new.folder = folder;
        }
        Choice::WebDav { url, user, password } => {
            let url = url.trim().to_string();
            let user = user.trim().to_string();
            sync::check_address(&url)?;
            if !state::one_line(&user) {
                return Err("The user name can't be used.".into());
            }
            same_account = old.mode == SyncMode::WebDav && old.url == url && old.user == user;
            if !password.is_empty() {
                new_password = Some(password);
            } else if !user.is_empty() && !same_account {
                return Err("Enter the password.".into());
            }
            new.mode = SyncMode::WebDav;
            new.url = url;
            new.user = user;
        }
    }
    if !state::valid_device(&new.device) {
        new.device = state::new_device().ok_or("This computer can't make a name for sync.")?;
        // Kept (and saved with the settings), so another try tests under the same name.
        r.state.sync.device = new.device.clone();
    }
    let target = sync_target(&new).ok_or("Choose a folder first.")?;
    let test_password = new_password.clone().or_else(|| if same_account { r.sync.memory_password.clone() } else { None });
    Ok(Plan { settings: new, target, new_password, test_password })
}

/// Saves settings that passed the connection test, then syncs at once. A new place joins the
/// library there, so this computer's positions go up again.
fn commit(shared: &Shared, plan: Plan) -> Result<(), String> {
    {
        let mut r = shared.1.borrow_mut();
        let old = r.state.sync.clone();
        let new = plan.settings;
        let session = match &r.sync.session {
            Some(s) => s.clone(),
            None => {
                let s = Session::open(sync_state_path(), &new.device)?;
                r.sync.values = s.values();
                Arc::new(s)
            }
        };
        if plan.new_password.is_some() || new.mode != SyncMode::WebDav || new.url != old.url || new.user != old.user {
            r.sync.memory_password = None;
        }
        if let Some(p) = plan.new_password {
            r.sync.new_password = Some((sync::keyring::ticket(), p));
        } else if old.mode == SyncMode::WebDav && (new.mode != SyncMode::WebDav || new.user.is_empty()) {
            // No password is needed any more: remove the saved one.
            r.sync.new_password = None;
            let ticket = sync::keyring::ticket();
            drop(gio::spawn_blocking(move || sync::keyring::clear(ticket)));
        }
        if !new.same_place(&old) {
            r.sync.join_library = true;
        }
        r.state.sync = new;
        r.state.save();
        r.sync.session = Some(session);
        r.sync.status.clear();
    }
    start_sync(shared, Why::User);
    Ok(())
}

/// The parts of the Sync dialog the connection test changes.
#[derive(Clone)]
struct Tester {
    /// Turned off while the test runs.
    form: gtk::Box,
    connect: gtk::Button,
    spinner: gtk::Spinner,
    message: gtk::Label,
    password: gtk::PasswordEntry,
}

impl Tester {
    fn busy(&self, on: bool) {
        self.form.set_sensitive(!on);
        self.spinner.set_visible(on);
        self.spinner.set_spinning(on);
        if on {
            self.say("Testing the connection…");
        } else {
            self.connect.grab_focus();
        }
    }

    fn say(&self, text: &str) {
        self.message.set_text(text);
        self.message.set_visible(!text.is_empty());
    }
}

/// **Connect** and **Use**: tests the place off the main thread; saves and syncs only if it
/// works, otherwise says what to change and saves nothing.
fn test_and_connect(shared: &Shared, choice: Choice, ui: &Tester) {
    let plan = match plan(shared, choice) {
        Ok(p) => p,
        Err(e) => return ui.say(&e),
    };
    let password_saved = matches!(&plan.target, sync::Target::WebDav { user, .. } if !user.is_empty());
    let (device, target, password) = (plan.settings.device.clone(), plan.target.clone(), plan.test_password.clone());
    ui.busy(true);
    let (s, ui) = (shared.clone(), ui.clone());
    glib::spawn_future_local(async move {
        let result = gio::spawn_blocking(move || sync::check(&device, &target, password)).await.unwrap_or_else(|_| Check::Problem("The test stopped unexpectedly. Try again.".into()));
        ui.busy(false);
        let saved = match result {
            Check::Works { .. } => commit(&s, plan),
            Check::Problem(message) => Err(message),
        };
        match saved {
            Ok(()) => {
                ui.say("");
                ui.password.set_text("");
                ui.password.set_placeholder_text(password_saved.then_some("Saved"));
            }
            Err(e) => ui.say(&e),
        }
    });
}

/// The Sync dialog, opened from the library.
fn show_sync(shared: &Shared) {
    use reader_core::sync::setup::{self, PRESETS};
    let settings = shared.1.borrow().state.sync.clone();
    let dialog = gtk::Window::builder().title("Sync").transient_for(&shared.0.window).modal(true).default_width(480).resizable(false).build();
    let body = gtk::Box::new(gtk::Orientation::Vertical, 12);
    body.set_margin_top(18);
    body.set_margin_bottom(18);
    body.set_margin_start(18);
    body.set_margin_end(18);
    let wrapped = |text: &str| {
        let l = gtk::Label::new(Some(text));
        l.set_wrap(true);
        l.set_xalign(0.0);
        l.set_max_width_chars(52);
        l
    };
    body.append(&wrapped("Syncs your reading positions and theme between your devices through storage you choose. Books are not copied."));
    // Everything the connection test turns off while it runs.
    let form = gtk::Box::new(gtk::Orientation::Vertical, 12);
    body.append(&form);

    // Cloud folders found on this computer, filled in below: one click to use one.
    let found_box = gtk::Box::new(gtk::Orientation::Vertical, 6);
    found_box.set_visible(false);
    let found_title = wrapped("Cloud folders on this computer");
    found_title.add_css_class("caption");
    found_box.append(&found_title);
    form.append(&found_box);

    // Off, Folder or WebDAV.
    let choices = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    choices.update_property(&[gtk::accessible::Property::Label("Sync with")]);
    let off = gtk::CheckButton::with_label("Off");
    let folder = gtk::CheckButton::with_label("Folder");
    let webdav = gtk::CheckButton::with_label("WebDAV");
    folder.set_group(Some(&off));
    webdav.set_group(Some(&off));
    for c in [&off, &folder, &webdav] {
        choices.append(c);
    }
    form.append(&choices);

    // Folder: one a cloud app keeps in sync.
    let chosen: Rc<RefCell<Option<PathBuf>>> = Rc::new(RefCell::new((!settings.folder.is_empty()).then(|| PathBuf::from(&settings.folder))));
    let folder_box = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    let folder_label = gtk::Label::new(Some(&chosen.borrow().as_ref().map_or("No folder chosen".to_string(), |p| p.display().to_string())));
    folder_label.set_xalign(0.0);
    folder_label.set_hexpand(true);
    folder_label.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    let choose = gtk::Button::with_label("Choose Folder…");
    folder_box.append(&folder_label);
    folder_box.append(&choose);
    form.append(&folder_box);

    // WebDAV: the provider, then what it needs (docs/SYNC.md, "Providers").
    let grid = gtk::Grid::builder().row_spacing(8).column_spacing(12).build();
    let field = |row: i32, title: &str, entry: &gtk::Widget| {
        let l = gtk::Label::new(Some(title));
        l.set_xalign(1.0);
        entry.set_hexpand(true);
        entry.update_property(&[gtk::accessible::Property::Label(title)]);
        grid.attach(&l, 0, row, 1, 1);
        grid.attach(entry, 1, row, 1, 1);
        l
    };
    let names: Vec<&str> = PRESETS.iter().map(|p| p.name).collect();
    let provider = gtk::DropDown::from_strings(&names);
    let (initial, initial_server) = sync::match_preset(&settings.url, &settings.user);
    provider.set_selected(PRESETS.iter().position(|p| p.id == initial.id).unwrap_or(0) as u32);
    let server = gtk::Entry::builder().text(initial_server.as_str()).placeholder_text("cloud.example.com").input_purpose(gtk::InputPurpose::Url).build();
    let user = gtk::Entry::builder().text(settings.user.as_str()).build();
    let password = gtk::PasswordEntry::builder().show_peek_icon(true).build();
    if settings.mode == SyncMode::WebDav && !settings.user.is_empty() {
        password.set_placeholder_text(Some("Saved"));
    }
    let address = gtk::Entry::builder().text(settings.url.as_str()).placeholder_text("https://cloud.example.org/remote.php/dav/files/NAME/Reader/").input_purpose(gtk::InputPurpose::Url).build();
    field(0, "Provider", provider.upcast_ref());
    let server_title = field(1, "Server", server.upcast_ref());
    let user_title = field(2, "User name", user.upcast_ref());
    field(3, "Password", password.upcast_ref());
    let address_title = field(4, "Address", address.upcast_ref());
    // The address a provider's fields make, shown so people can see where sync goes.
    let preview = wrapped("");
    preview.add_css_class("dim-label");
    preview.set_selectable(true);
    let help = wrapped("");
    help.add_css_class("dim-label");
    let keyring_note = wrapped(&format!("{}. The password is kept until the app closes.", sync::NO_KEYRING));
    let webdav_box = gtk::Box::new(gtk::Orientation::Vertical, 8);
    webdav_box.append(&grid);
    webdav_box.append(&preview);
    webdav_box.append(&help);
    webdav_box.append(&keyring_note);
    form.append(&webdav_box);

    let current = {
        let provider = provider.clone();
        move || PRESETS.get(provider.selected() as usize).unwrap_or(&PRESETS[0])
    };
    // The fields follow the provider: a server only when it needs one, its name for the user.
    let last_address = Rc::new(RefCell::new(String::new()));
    let show_preset = {
        let (current, server, user, address, preview, help, last_address) = (current.clone(), server.clone(), user.clone(), address.clone(), preview.clone(), help.clone(), last_address.clone());
        move || {
            let p = current();
            let other = p.id == "webdav";
            server_title.set_visible(p.needs_server() && !other);
            server.set_visible(p.needs_server() && !other);
            address_title.set_visible(other);
            address.set_visible(other);
            user_title.set_text(p.user_label);
            user.update_property(&[gtk::accessible::Property::Label(p.user_label)]);
            help.set_text(p.help);
            let made = if other { None } else { p.address_for(&server.text(), &user.text()).ok() };
            preview.set_visible(made.is_some());
            if let Some(a) = made {
                preview.set_text(&format!("Address: {a}"));
                *last_address.borrow_mut() = a;
            } else if other && address.text().is_empty() {
                // Switching to "Other": start from the address the provider made.
                address.set_text(&last_address.borrow());
            }
        }
    };
    show_preset();
    let s = show_preset.clone();
    provider.connect_selected_notify(move |_| s());
    for e in [&server, &user] {
        let s = show_preset.clone();
        e.connect_changed(move |_| s());
    }

    // The connection test's progress and its answer, next to the fields.
    let test_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let spinner = gtk::Spinner::new();
    spinner.update_property(&[gtk::accessible::Property::Label("Testing the connection")]);
    spinner.set_visible(false);
    let message = wrapped("");
    message.set_hexpand(true);
    message.set_visible(false);
    message.set_selectable(true);
    test_row.append(&spinner);
    test_row.append(&message);
    body.append(&test_row);

    // Connect, Sync now, and the status line.
    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    let connect_button = gtk::Button::with_label("Connect");
    connect_button.add_css_class("suggested-action");
    let sync_now = gtk::Button::with_label("Sync now");
    buttons.append(&connect_button);
    buttons.append(&sync_now);
    form.append(&buttons);
    let status = wrapped("");
    body.append(&status);
    dialog.set_child(Some(&body));
    let tester = Tester { form: form.clone(), connect: connect_button.clone(), spinner, message, password: password.clone() };

    match settings.mode {
        SyncMode::Off => off.set_active(true),
        SyncMode::Folder => folder.set_active(true),
        SyncMode::WebDav => webdav.set_active(true),
    }
    let show_parts = {
        let (folder, webdav, folder_box, webdav_box, connect_button, tester) = (folder.clone(), webdav.clone(), folder_box.clone(), webdav_box.clone(), connect_button.clone(), tester.clone());
        move || {
            folder_box.set_visible(folder.is_active());
            webdav_box.set_visible(webdav.is_active());
            connect_button.set_sensitive(folder.is_active() || webdav.is_active());
            tester.say("");
        }
    };
    show_parts();
    for c in [&off, &folder, &webdav] {
        let show_parts = show_parts.clone();
        c.connect_toggled(move |_| show_parts());
    }
    let s = shared.clone();
    off.connect_toggled(move |b| {
        if b.is_active() && s.1.borrow().state.sync.mode != SyncMode::Off {
            turn_off(&s);
        }
    });

    // Fill in the cloud folders; looking reads a few config files, so not on the main thread.
    {
        let (s, found_box, chosen, label, folder, tester) = (shared.clone(), found_box.clone(), chosen.clone(), folder_label.clone(), folder.clone(), tester.clone());
        glib::spawn_future_local(async move {
            let found = gio::spawn_blocking(setup::find_folders_here).await.unwrap_or_default();
            for f in found {
                let place = f.path.join(setup::FOLDER);
                let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
                let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
                text.set_hexpand(true);
                let name = gtk::Label::new(Some(&f.name));
                name.set_xalign(0.0);
                let path = gtk::Label::new(Some(&f.path.display().to_string()));
                path.set_xalign(0.0);
                path.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
                path.add_css_class("dim-label");
                path.set_tooltip_text(Some(&format!("Syncs in {}", place.display())));
                text.append(&name);
                text.append(&path);
                let use_button = gtk::Button::with_label("Use");
                use_button.set_valign(gtk::Align::Center);
                use_button.update_property(&[gtk::accessible::Property::Label(&format!("Use {}", f.name)), gtk::accessible::Property::Description(&f.path.display().to_string())]);
                row.append(&text);
                row.append(&use_button);
                found_box.append(&row);
                let (s, chosen, label, folder, tester) = (s.clone(), chosen.clone(), label.clone(), folder.clone(), tester.clone());
                use_button.connect_clicked(move |_| {
                    label.set_text(&place.display().to_string());
                    *chosen.borrow_mut() = Some(place.clone());
                    folder.set_active(true);
                    test_and_connect(&s, Choice::Folder(Some(place.clone())), &tester);
                });
                found_box.set_visible(true);
            }
        });
    }

    let (s, d, label, chosen_) = (shared.clone(), dialog.clone(), folder_label.clone(), chosen.clone());
    choose.connect_clicked(move |_| {
        let picker = gtk::FileDialog::builder().title("Choose a Sync Folder").modal(true).build();
        if let Some(p) = chosen_.borrow().as_ref() {
            picker.set_initial_folder(Some(&gio::File::for_path(p)));
        }
        let (s, label, chosen) = (s.clone(), label.clone(), chosen_.clone());
        picker.select_folder(Some(&d), gio::Cancellable::NONE, move |result| {
            let Ok(file) = result else { return };
            match file.path() {
                Some(p) => {
                    label.set_text(&p.display().to_string());
                    *chosen.borrow_mut() = Some(p);
                }
                None => set_sync_status(&s, "Choose a folder on this computer."),
            }
        });
    });

    let s = shared.clone();
    let (folder_, address_, server_, user_, tester_) = (folder.clone(), address.clone(), server.clone(), user.clone(), tester.clone());
    connect_button.connect_clicked(move |_| {
        let choice = if folder_.is_active() {
            Choice::Folder(chosen.borrow().clone())
        } else {
            let p = current();
            let typed = if p.id == "webdav" { address_.text() } else { server_.text() };
            let url = match p.address_for(&typed, &user_.text()) {
                Ok(url) => url,
                Err(e) => return tester_.say(e),
            };
            Choice::WebDav { url, user: user_.text().to_string(), password: tester_.password.text().to_string() }
        };
        test_and_connect(&s, choice, &tester_);
    });
    let s = shared.clone();
    sync_now.connect_clicked(move |_| start_sync(&s, Why::User));

    {
        let mut r = shared.1.borrow_mut();
        r.sync.dialog = Some(dialog.downgrade());
        r.sync.status_label = Some(status.downgrade());
        r.sync.keyring_label = Some(keyring_note.downgrade());
        r.sync.sync_now = Some(sync_now.downgrade());
    }
    update_sync_dialog(shared);
    let s = shared.clone();
    let escape = gtk::EventControllerKey::new();
    let d = dialog.clone();
    escape.connect_key_pressed(move |_, key, _, _| {
        if key == gtk::gdk::Key::Escape {
            d.close();
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    dialog.add_controller(escape);
    dialog.connect_close_request(move |_| {
        let mut r = s.1.borrow_mut();
        r.sync.dialog = None;
        r.sync.status_label = None;
        r.sync.keyring_label = None;
        r.sync.sync_now = None;
        glib::Propagation::Proceed
    });
    dialog.present();
}

/// Saves an export of the notes where the person picks (a file dialog, Documents first).
fn save_export(shared: &Shared, name: &str, text: String) {
    let dialog = gtk::FileDialog::builder().title("Save Notes").initial_name(name).modal(true).build();
    if let Some(docs) = glib::user_special_dir(glib::UserDirectory::Documents) {
        dialog.set_initial_folder(Some(&gio::File::for_path(docs)));
    }
    let window = shared.0.window.clone();
    dialog.save(Some(&shared.0.window), gio::Cancellable::NONE, move |result| {
        let Ok(file) = result else { return };
        let Some(path) = file.path() else { return };
        if let Err(e) = std::fs::write(&path, text.as_bytes()) {
            gtk::AlertDialog::builder().message("The file couldn't be saved").detail(e.to_string()).build().show(Some(&window));
        }
    });
}

// --- Dictionaries the person adds (Linux has no system dictionary); see core/src/dict.rs ---

/// `~/.local/share/untitled-reader/dictionaries`.
fn dictionary_folder() -> PathBuf {
    State::folder().join("dictionaries")
}

/// Looks words up on a worker thread and shows the answer in the page, with what adding
/// dictionaries did after Add Dictionary.
fn look_up(shared: &Shared, word: String, report: Option<String>) {
    let s = shared.clone();
    glib::spawn_future_local(async move {
        let Ok(json) = gio::spawn_blocking(move || reader_core::dict::lookup_json(&dictionary_folder(), &word)).await else { return };
        // Both are JSON, so also JavaScript expressions.
        match report {
            Some(r) => run_js(&s, &format!("reader.lookupResults({json},{r})")),
            None => run_js(&s, &format!("reader.lookupResults({json})")),
        }
    });
}

/// Asks for StarDict files or archives and adds them.
fn add_dictionary(shared: &Shared, word: String) {
    let filter = gtk::FileFilter::new();
    filter.set_name(Some("StarDict dictionaries"));
    for p in ["*.zip", "*.tar.gz", "*.tgz", "*.tar", "*.ifo", "*.idx", "*.idx.gz", "*.dict", "*.dict.dz", "*.syn"] {
        filter.add_pattern(p);
    }
    let filters = gio::ListStore::new::<gtk::FileFilter>();
    filters.append(&filter);
    let dialog = gtk::FileDialog::builder().title("Add Dictionary").filters(&filters).modal(true).build();
    let s = shared.clone();
    dialog.open_multiple(Some(&shared.0.window), gio::Cancellable::NONE, move |result| {
        let Ok(files) = result else { return };
        let paths: Vec<PathBuf> = (0..files.n_items())
            .filter_map(|i| files.item(i).and_downcast::<gio::File>())
            .filter_map(|f| f.path())
            .collect();
        if paths.is_empty() {
            return;
        }
        let s2 = s.clone();
        glib::spawn_future_local(async move {
            let Ok(report) = gio::spawn_blocking(move || reader_core::dict::install(&dictionary_folder(), &paths).json()).await else { return };
            look_up(&s2, word, Some(report));
        });
    });
}
