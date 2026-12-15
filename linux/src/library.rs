//! The library (design/STYLE.md, "Library"): on wide windows a sidebar with the shelves and
//! the sync status; then the title, search, the Continue reading card and the covers. Narrow
//! windows show the same in one column, with the shelves as a segmented choice.

use std::cell::RefCell;
use std::path::Path;

use gtk::prelude::*;
use gtk::{gdk, gdk_pixbuf, gio, glib};
use reader_core::Book;

use crate::state::{ReadRecord, SyncMode};
use crate::{Shared, books_folder, look};

/// Below this window width the library is one column.
const NARROW: i32 = 760;
/// Covers in the grid and on the Continue reading card, 2:3.
const COVER: (i32, i32) = (120, 180);
const CARD_COVER: (i32, i32) = (72, 108);

/// Which books the library shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shelf {
    #[default]
    All,
    Reading,
    Finished,
}

impl Shelf {
    const ALL: [Shelf; 3] = [Shelf::All, Shelf::Reading, Shelf::Finished];

    /// In the sidebar.
    fn label(self) -> &'static str {
        match self {
            Shelf::All => "Library",
            Shelf::Reading => "Reading now",
            Shelf::Finished => "Finished",
        }
    }

    /// In the segmented choice of a narrow window.
    fn short(self) -> &'static str {
        match self {
            Shelf::All => "Library",
            Shelf::Reading => "Reading",
            Shelf::Finished => "Finished",
        }
    }
}

pub struct LibraryUi {
    /// The whole library page; hidden while a book is open, so only the reader's controls
    /// are on screen (and in the accessibility tree).
    pub page: gtk::Box,
    sidebar: gtk::Box,
    shelves: gtk::ListBox,
    segments: gtk::Box,
    segment_buttons: Vec<(Shelf, gtk::ToggleButton)>,
    pub content: gtk::Box,
    pub search: gtk::SearchEntry,
    sort: gtk::DropDown,
    continue_slot: gtk::Box,
    /// Covers in rows; a plain grid, so every cover is one Tab and arrow-key stop.
    grid: gtk::Grid,
    empty: gtk::Box,
    empty_label: gtk::Label,
    empty_buttons: gtk::Box,
    sync_row: gtk::Button,
    sync_icon: gtk::Image,
    sync_title: gtk::Label,
    sync_detail: gtk::Label,
    /// Buttons in the empty state, connected by [`connect`].
    pub empty_add: gtk::Button,
    pub empty_sample: gtk::Button,
}

/// Builds the library page; [`connect`] wires it once the shared state exists.
pub fn build() -> LibraryUi {
    // Sidebar: Library, Reading now, Finished; the sync status at the bottom.
    let shelves = gtk::ListBox::new();
    shelves.set_selection_mode(gtk::SelectionMode::Single);
    shelves.update_property(&[gtk::accessible::Property::Label("Shelves")]);
    for shelf in Shelf::ALL {
        let label = gtk::Label::new(Some(shelf.label()));
        label.set_xalign(0.0);
        let row = gtk::ListBoxRow::new();
        row.set_child(Some(&label));
        row.update_property(&[gtk::accessible::Property::Label(shelf.label())]);
        shelves.append(&row);
    }
    shelves.select_row(shelves.row_at_index(0).as_ref());
    let sync_icon = gtk::Image::from_icon_name("emblem-ok-symbolic");
    sync_icon.add_css_class("positive");
    sync_icon.set_accessible_role(gtk::AccessibleRole::Presentation);
    let sync_title = gtk::Label::new(None);
    sync_title.set_xalign(0.0);
    let sync_detail = gtk::Label::new(None);
    sync_detail.set_xalign(0.0);
    sync_detail.set_wrap(true);
    sync_detail.add_css_class("meta");
    let sync_line = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    sync_line.append(&sync_icon);
    sync_line.append(&sync_title);
    let sync_box = gtk::Box::new(gtk::Orientation::Vertical, 2);
    sync_box.append(&sync_line);
    sync_box.append(&sync_detail);
    let sync_row = gtk::Button::new();
    sync_row.set_child(Some(&sync_box));
    sync_row.add_css_class("sync-status");
    sync_row.set_tooltip_text(Some("Sync settings"));
    let sidebar = gtk::Box::new(gtk::Orientation::Vertical, 0);
    sidebar.add_css_class("sidebar");
    sidebar.set_size_request(220, -1);
    shelves.set_vexpand(true);
    sidebar.append(&shelves);
    sidebar.append(&sync_row);

    // Narrow windows: the shelves as a segmented choice under the title.
    let segments = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    segments.add_css_class("segments");
    segments.set_halign(gtk::Align::Start);
    segments.update_property(&[gtk::accessible::Property::Label("Shelves")]);
    let mut segment_buttons: Vec<(Shelf, gtk::ToggleButton)> = Vec::new();
    for shelf in Shelf::ALL {
        let b = gtk::ToggleButton::with_label(shelf.short());
        if let Some((_, first)) = segment_buttons.first() {
            b.set_group(Some(first));
        }
        b.update_property(&[gtk::accessible::Property::Label(shelf.label())]);
        segments.append(&b);
        segment_buttons.push((shelf, b));
    }
    segment_buttons[0].1.set_active(true);
    segments.set_visible(false);

    let title = gtk::Label::new(Some("Library"));
    title.add_css_class("screen-title");
    title.set_xalign(0.0);
    title.set_accessible_role(gtk::AccessibleRole::Heading);
    let search = gtk::SearchEntry::new();
    search.set_placeholder_text(Some("Search"));
    search.update_property(&[gtk::accessible::Property::Label("Search books")]);
    search.set_hexpand(true);
    search.set_halign(gtk::Align::Fill);

    let continue_slot = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let grid = gtk::Grid::new();
    grid.set_column_spacing(18);
    grid.set_row_spacing(18);
    grid.set_halign(gtk::Align::Start);
    grid.set_valign(gtk::Align::Start);
    grid.update_property(&[gtk::accessible::Property::Label("Books")]);

    // When there is nothing to show.
    let empty_label = gtk::Label::new(None);
    empty_label.set_wrap(true);
    empty_label.add_css_class("empty-label");
    let empty_add = gtk::Button::with_label("Add books");
    empty_add.add_css_class("suggested-action");
    let empty_sample = gtk::Button::with_label("Add Sample Book");
    let empty_buttons = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    empty_buttons.set_halign(gtk::Align::Center);
    empty_buttons.append(&empty_add);
    empty_buttons.append(&empty_sample);
    let empty = gtk::Box::new(gtk::Orientation::Vertical, 18);
    empty.set_margin_top(48);
    empty.set_halign(gtk::Align::Center);
    empty.append(&empty_label);
    empty.append(&empty_buttons);

    let content = gtk::Box::new(gtk::Orientation::Vertical, 20);
    set_margins(&content, 28, 32);
    content.append(&title);
    content.append(&segments);
    // Search, and how the books are ordered.
    let sort = gtk::DropDown::from_strings(&["Recently read", "Title", "Author", "Series"]);
    sort.set_valign(gtk::Align::Center);
    sort.update_property(&[gtk::accessible::Property::Label("Sort books")]);
    sort.set_tooltip_text(Some("Sort books"));
    let search_row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    search_row.append(&search);
    search_row.append(&sort);
    content.append(&search_row);
    content.append(&continue_slot);
    content.append(&grid);
    content.append(&empty);
    let scroller = gtk::ScrolledWindow::builder().child(&content).hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).hexpand(true).build();
    scroller.add_css_class("library-main");

    let page = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    page.add_css_class("library");
    page.append(&sidebar);
    page.append(&scroller);

    LibraryUi {
        page,
        sidebar,
        shelves,
        segments,
        segment_buttons,
        content,
        search,
        sort,
        continue_slot,
        grid,
        empty,
        empty_label,
        empty_buttons,
        sync_row,
        sync_icon,
        sync_title,
        sync_detail,
        empty_add,
        empty_sample,
    }
}

fn set_margins(w: &impl IsA<gtk::Widget>, vertical: i32, horizontal: i32) {
    w.set_margin_top(vertical);
    w.set_margin_bottom(vertical);
    w.set_margin_start(horizontal);
    w.set_margin_end(horizontal);
}

/// Shelves, search, the sync status button and the narrow layout.
pub fn connect(shared: &Shared) {
    let lib = &shared.0.lib;
    let s = shared.clone();
    lib.shelves.connect_row_selected(move |_, row| {
        if let Some(row) = row {
            set_shelf(&s, Shelf::ALL[(row.index().max(0) as usize).min(2)]);
        }
    });
    for (shelf, b) in &lib.segment_buttons {
        let (s, shelf) = (shared.clone(), *shelf);
        b.connect_toggled(move |b| {
            if b.is_active() {
                set_shelf(&s, shelf);
            }
        });
    }
    let s = shared.clone();
    lib.search.connect_search_changed(move |_| reload(&s));
    let order = shared.1.borrow().state.library_sort.clone();
    lib.sort.set_selected(SORTS.iter().position(|k| *k == order).unwrap_or(0) as u32);
    let s = shared.clone();
    lib.sort.connect_selected_notify(move |d| {
        let key = SORTS.get(d.selected() as usize).copied().unwrap_or("recent");
        if s.1.borrow().state.library_sort != key {
            {
                let mut r = s.1.borrow_mut();
                r.state.library_sort = key.to_string();
                r.state.save();
            }
            reload(&s);
        }
    });
    let s = shared.clone();
    lib.sync_row.connect_clicked(move |_| crate::show_sync(&s));
    // One column when the window is narrow. The surface reports every size change.
    let s = shared.clone();
    shared.0.window.connect_realize(move |w| {
        if let Some(surface) = w.surface() {
            let s = s.clone();
            surface.connect_layout(move |_, width, _| {
                // Not while GTK lays the window out: the library changes size itself.
                let s = s.clone();
                glib::idle_add_local_once(move || set_width(&s, width));
            });
        }
    });
}

fn set_shelf(shared: &Shared, shelf: Shelf) {
    if shared.1.borrow().shelf == shelf {
        return;
    }
    shared.1.borrow_mut().shelf = shelf;
    let lib = &shared.0.lib;
    let index = Shelf::ALL.iter().position(|s| *s == shelf).unwrap_or(0) as i32;
    if lib.shelves.selected_row().map(|r| r.index()) != Some(index) {
        lib.shelves.select_row(lib.shelves.row_at_index(index).as_ref());
    }
    for (s, b) in &lib.segment_buttons {
        if *s == shelf && !b.is_active() {
            b.set_active(true);
        }
    }
    reload(shared);
}

/// How many covers fit in a row of a window this wide.
fn columns(width: i32, narrow: bool) -> i32 {
    let (sidebar, margins) = if narrow { (0, 32) } else { (220, 64) };
    // The window's shadow and the scroll bar.
    let free = width - sidebar - margins - 48;
    ((free + 18) / (COVER.0 + 12 + 18)).max(1)
}

fn set_width(shared: &Shared, width: i32) {
    let narrow = width < NARROW;
    let changed_columns = {
        let mut r = shared.1.borrow_mut();
        let old = columns(r.width, r.narrow);
        r.width = width;
        old != columns(width, narrow)
    };
    set_narrow(shared, narrow);
    if changed_columns {
        reload(shared);
    }
}

fn set_narrow(shared: &Shared, narrow: bool) {
    if shared.1.borrow().narrow == narrow {
        return;
    }
    shared.1.borrow_mut().narrow = narrow;
    let lib = &shared.0.lib;
    lib.sidebar.set_visible(!narrow);
    lib.segments.set_visible(narrow);
    if narrow {
        lib.page.add_css_class("narrow");
        set_margins(&lib.content, 16, 16);
    } else {
        lib.page.remove_css_class("narrow");
        set_margins(&lib.content, 28, 32);
    }
}

/// What the library knows about a book file, kept by file name, size and date so each book
/// is opened only once.
#[derive(Clone)]
pub struct BookInfo {
    /// The book's own title, or the file name when it has none.
    pub title: String,
    /// The book's identifier; empty when it has none.
    pub identifier: String,
    pub authors: String,
    /// The first author, family name first ("pratchett terry"), for sorting.
    pub author_sort: String,
    pub series: String,
    pub series_index: Option<f64>,
    pub cover: Option<gdk::Texture>,
    /// The cover's average colour (or the plain cover's), for the Glass look.
    pub tint: (u8, u8, u8),
}

pub fn book_info(path: &Path) -> BookInfo {
    thread_local! {
        static INFO: RefCell<std::collections::HashMap<String, BookInfo>> = RefCell::default();
    }
    let meta = std::fs::metadata(path).ok();
    let modified = meta.as_ref().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos());
    let key = format!("{}|{}|{}", path.display(), meta.map_or(0, |m| m.len()), modified);
    if let Some(known) = INFO.with(|t| t.borrow().get(&key).cloned()) {
        return known;
    }
    // Kept between launches by the core (shelf.rs): a big library shows without opening books.
    let cache = shelf_cache();
    let found = reader_core::shelf::info(&cache, path);
    let thumb = reader_core::shelf::thumb_path(&cache, path);
    let cover = thumb.as_deref().and_then(kept_cover).or_else(|| {
        let pixbuf = found.cover.then(|| path.to_str().and_then(|p| Book::open_path(p, crate::ORIGIN).ok())).flatten().as_ref().and_then(load_cover)?;
        if let Some(t) = &thumb {
            let _ = std::fs::create_dir_all(t.parent().unwrap_or(Path::new(".")));
            let _ = pixbuf.savev(t, "png", &[]);
        }
        Some(pixbuf)
    });
    let title = found.title.clone();
    let tint = cover.as_ref().map(average).unwrap_or_else(|| {
        look::parse_hex(look::PLAIN_COVERS[look::plain_cover(&title)]).map_or((0, 0, 0), |(r, g, b, _)| (r, g, b))
    });
    let info = BookInfo {
        title,
        identifier: found.identifier,
        authors: found.authors.join(", "),
        author_sort: found.authors.first().map(|a| reader_core::series::author_sort(a)).unwrap_or_default(),
        series: found.series,
        series_index: found.series_index,
        cover: cover.map(|p| gdk::Texture::for_pixbuf(&p)),
        tint,
    };
    INFO.with(|t| t.borrow_mut().insert(key, info.clone()));
    info
}

/// The core's book details and cover pictures: `~/.cache/untitled-reader/shelf`.
fn shelf_cache() -> std::path::PathBuf {
    glib::user_cache_dir().join("untitled-reader").join("shelf")
}

/// A cover picture made on an earlier launch.
fn kept_cover(thumb: &Path) -> Option<gdk_pixbuf::Pixbuf> {
    gdk_pixbuf::Pixbuf::from_file(thumb).ok()
}

/// The book's cover (`cover` in the book info, its bytes from the core), cut to 2:3 at twice
/// the grid's size.
fn load_cover(book: &Book) -> Option<gdk_pixbuf::Pixbuf> {
    let path = book.meta.cover.as_ref()?;
    let (bytes, _) = book.resource(path).ok()?;
    let stream = gio::MemoryInputStream::from_bytes(&glib::Bytes::from_owned(bytes));
    let (w, h) = (COVER.0 * 2, COVER.1 * 2);
    // Decoded already scaled down, so a huge picture never fills the memory.
    let full = gdk_pixbuf::Pixbuf::from_stream_at_scale(&stream, w * 3 / 2, h * 3 / 2, true, gio::Cancellable::NONE).ok()?;
    let (fw, fh) = (full.width(), full.height());
    if fw < 1 || fh < 1 {
        return None;
    }
    // Keep the middle at 2:3.
    let (cw, ch) = if fw * 3 > fh * 2 { (fh * 2 / 3, fh) } else { (fw, fw * 3 / 2) };
    let cut = full.new_subpixbuf((fw - cw.max(1)) / 2, (fh - ch.max(1)) / 2, cw.max(1), ch.max(1));
    cut.scale_simple(w, h, gdk_pixbuf::InterpType::Bilinear)
}

fn average(pixbuf: &gdk_pixbuf::Pixbuf) -> (u8, u8, u8) {
    let Some(small) = pixbuf.scale_simple(8, 12, gdk_pixbuf::InterpType::Tiles) else { return (0, 0, 0) };
    let bytes = small.read_pixel_bytes();
    let (n, stride) = (small.n_channels().max(3) as usize, small.rowstride().max(0) as usize);
    let mut sum = [0u64; 3];
    let mut count = 0u64;
    for y in 0..small.height().max(0) as usize {
        for x in 0..small.width().max(0) as usize {
            let i = y * stride + x * n;
            if let Some(px) = bytes.get(i..i + 3) {
                for c in 0..3 {
                    sum[c] += px[c] as u64;
                }
                count += 1;
            }
        }
    }
    let count = count.max(1);
    ((sum[0] / count) as u8, (sum[1] / count) as u8, (sum[2] / count) as u8)
}

/// A cover, 2:3: the book's own picture, or its title on a plain colour.
fn cover(info: &BookInfo, (w, h): (i32, i32)) -> gtk::Widget {
    let frame = gtk::Overlay::new();
    frame.add_css_class("cover");
    frame.set_overflow(gtk::Overflow::Hidden);
    frame.set_halign(gtk::Align::Start);
    frame.set_valign(gtk::Align::Start);
    // Only this sets the size; the picture and the title follow it.
    let base = gtk::Box::new(gtk::Orientation::Vertical, 0);
    base.set_size_request(w, h);
    frame.set_child(Some(&base));
    match &info.cover {
        Some(texture) => {
            let picture = gtk::Picture::for_paintable(texture);
            picture.set_content_fit(gtk::ContentFit::Cover);
            picture.set_can_shrink(true);
            picture.set_accessible_role(gtk::AccessibleRole::Presentation);
            frame.add_overlay(&picture);
        }
        None => {
            base.add_css_class(&format!("plain-cover-{}", look::plain_cover(&info.title)));
            let title = gtk::Label::new(Some(&info.title));
            title.add_css_class("plain-cover-title");
            if w < COVER.0 {
                title.add_css_class("small");
            }
            title.set_wrap(true);
            title.set_wrap_mode(gtk::pango::WrapMode::WordChar);
            title.set_justify(gtk::Justification::Center);
            title.set_lines(6);
            title.set_ellipsize(gtk::pango::EllipsizeMode::End);
            title.set_margin_start(8);
            title.set_margin_end(8);
            title.set_accessible_role(gtk::AccessibleRole::Presentation);
            frame.add_overlay(&title);
        }
    }
    frame.upcast()
}

struct Entry {
    file: String,
    info: BookInfo,
    record: Option<ReadRecord>,
    /// Has a reading position, from before the library kept records.
    started: bool,
    /// "Discworld · 3" when the book is in a series.
    series: Option<String>,
}

impl Entry {
    /// "New", "62%" or "Finished".
    fn meta(&self) -> String {
        match &self.record {
            Some(r) if r.finished => "Finished".into(),
            Some(r) => format!("{}%", (r.total * 100.0).round() as i64),
            None if self.started => String::new(),
            None => "New".into(),
        }
    }

    fn on(&self, shelf: Shelf) -> bool {
        match shelf {
            Shelf::All => true,
            Shelf::Reading => self.record.as_ref().map_or(self.started, |r| !r.finished),
            Shelf::Finished => self.record.as_ref().is_some_and(|r| r.finished),
        }
    }
}

/// The orders the Sort list offers, in its order.
const SORTS: [&str; 4] = ["recent", "title", "author", "series"];

/// The books in the library, most recently read first, then by title; or as the person chose.
/// With them, at most one "these may be one series" suggestion.
fn entries(shared: &Shared) -> (Vec<Entry>, Option<reader_core::series::Suggestion>) {
    let names: Vec<String> = std::fs::read_dir(books_folder())
        .map(|d| d.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.to_lowercase().ends_with(".epub")).collect())
        .unwrap_or_default();
    let r = shared.1.borrow();
    let mut books: Vec<Entry> = names
        .into_iter()
        .map(|file| Entry {
            info: book_info(&books_folder().join(&file)),
            record: r.state.read.get(&file).cloned(),
            started: r.state.positions.contains_key(&file),
            series: None,
            file,
        })
        .collect();
    use reader_core::series;
    let list: Vec<series::Entry> = books
        .iter()
        .map(|e| series::Entry { id: e.file.clone(), title: e.info.title.clone(), series: e.info.series.clone(), index: e.info.series_index })
        .collect();
    let mut plan = series::plan(&list, &series::Choices::parse(&r.state.series_choices));
    for e in &mut books {
        e.series = plan.labels.remove(&e.file);
    }
    let title = |e: &Entry| e.info.title.to_lowercase();
    match r.state.library_sort.as_str() {
        "title" => books.sort_by_key(title),
        // Books without an author last; then by family name ("Pratchett, Terry" = "Terry Pratchett"), then title.
        "author" => books.sort_by(|a, b| {
            let name = |e: &Entry| if e.info.author_sort.is_empty() { e.info.authors.to_lowercase() } else { e.info.author_sort.clone() };
            (a.info.authors.is_empty(), name(a), title(a)).cmp(&(b.info.authors.is_empty(), name(b), title(b)))
        }),
        // Each series together in number order, then the books without one by title.
        "series" => {
            let rank: std::collections::HashMap<&str, usize> = plan.order.iter().enumerate().map(|(i, id)| (id.as_str(), i)).collect();
            books.sort_by_key(|e| rank.get(e.file.as_str()).copied().unwrap_or(usize::MAX));
        }
        _ => books.sort_by(|a, b| {
            let when = |e: &Entry| e.record.as_ref().map_or(0, |r| r.when);
            when(b).cmp(&when(a)).then_with(|| title(a).cmp(&title(b)))
        }),
    }
    let suggestion = if r.state.library_sort == "series" { plan.suggestion } else { None };
    (books, suggestion)
}

/// "These may be one series": never combined without asking; the answer is kept.
fn series_card(shared: &Shared, s: reader_core::series::Suggestion) -> gtk::Widget {
    let card = gtk::Box::new(gtk::Orientation::Vertical, 8);
    // Looks like the Continue reading card.
    card.add_css_class("continue-card");
    card.set_margin_top(12);
    let heading = gtk::Label::new(Some("These may be one series"));
    heading.add_css_class("book-title");
    heading.set_xalign(0.0);
    let names = gtk::Label::new(Some(&s.names.iter().map(|n| format!("\u{201C}{n}\u{201D}")).collect::<Vec<_>>().join(", ")));
    names.add_css_class("meta");
    names.set_xalign(0.0);
    names.set_wrap(true);
    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let combine = gtk::Button::with_label(&format!("Combine as \u{201C}{}\u{201D}", s.into));
    combine.add_css_class("suggested-action");
    let apart = gtk::Button::with_label("Keep Apart");
    buttons.append(&combine);
    buttons.append(&apart);
    card.append(&heading);
    card.append(&names);
    card.append(&buttons);
    card.set_accessible_role(gtk::AccessibleRole::Group);
    card.update_property(&[gtk::accessible::Property::Label("These may be one series")]);
    for (button, join) in [(combine, true), (apart, false)] {
        let (sh, s) = (shared.clone(), s.clone());
        button.connect_clicked(move |_| {
            {
                let mut r = sh.1.borrow_mut();
                let mut c = reader_core::series::Choices::parse(&r.state.series_choices);
                c.answer(&s, join);
                r.state.series_choices = c.json();
                r.state.save();
            }
            reload(&sh);
        });
    }
    card.upcast()
}

/// The file of the book whose cover colours Glass: the one most recently read.
pub fn recent_book(shared: &Shared) -> Option<String> {
    let r = shared.1.borrow();
    r.state.read.iter().filter(|(file, _)| books_folder().join(file).exists()).max_by_key(|(_, rec)| rec.when).map(|(file, _)| file.clone())
}

/// Shows the books again, after a change to the library, the shelf or the search.
pub fn reload(shared: &Shared) {
    let lib = &shared.0.lib;
    let (all, suggestion) = entries(shared);
    let shelf = shared.1.borrow().shelf;
    let query = lib.search.text().trim().to_lowercase();

    // Continue reading: the most recent book that isn't finished.
    while let Some(child) = lib.continue_slot.first_child() {
        lib.continue_slot.remove(&child);
    }
    // (Whatever the order shown: the one read last.)
    let current = (query.is_empty() && shelf != Shelf::Finished)
        .then(|| all.iter().filter(|e| e.record.as_ref().is_some_and(|r| !r.finished)).max_by_key(|e| e.record.as_ref().map_or(0, |r| r.when)))
        .flatten();
    if let Some(e) = current {
        lib.continue_slot.append(&continue_card(shared, e));
    }
    let suggestion = suggestion.filter(|_| query.is_empty());
    if let Some(s) = suggestion.clone() {
        lib.continue_slot.append(&series_card(shared, s));
    }
    lib.continue_slot.set_visible(current.is_some() || suggestion.is_some());

    while let Some(child) = lib.grid.first_child() {
        lib.grid.remove(&child);
    }
    let shown: Vec<&Entry> = all
        .iter()
        .filter(|e| e.on(shelf))
        .filter(|e| query.is_empty() || e.info.title.to_lowercase().contains(&query) || e.info.authors.to_lowercase().contains(&query))
        .collect();
    let per_row = {
        let r = shared.1.borrow();
        columns(r.width, r.narrow)
    };
    for (i, e) in shown.iter().enumerate() {
        let i = i as i32;
        lib.grid.attach(&book_tile(shared, e), i % per_row, i / per_row, 1, 1);
    }
    lib.grid.set_visible(!shown.is_empty());

    let (text, buttons) = if all.is_empty() {
        ("No books yet. Add an EPUB, or try the sample book.", true)
    } else if !query.is_empty() {
        ("No books match your search.", false)
    } else {
        match shelf {
            Shelf::All => ("", false),
            Shelf::Reading => ("No books in progress.", false),
            Shelf::Finished => ("No finished books yet.", false),
        }
    };
    lib.empty_label.set_text(text);
    lib.empty_buttons.set_visible(buttons);
    lib.empty.set_visible(shown.is_empty());
}

fn book_tile(shared: &Shared, e: &Entry) -> gtk::Widget {
    let meta = e.meta();
    let title = gtk::Label::new(Some(&e.info.title));
    title.add_css_class("book-title");
    title.set_xalign(0.0);
    title.set_wrap(true);
    title.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    title.set_lines(2);
    title.set_ellipsize(gtk::pango::EllipsizeMode::End);
    // As wide as the cover, however large the text: it wraps instead.
    title.set_max_width_chars(1);
    title.set_hexpand(true);
    let content = gtk::Box::new(gtk::Orientation::Vertical, 6);
    content.set_size_request(COVER.0, -1);
    content.append(&cover(&e.info, COVER));
    content.append(&title);
    if let Some(s) = &e.series {
        let l = gtk::Label::new(Some(s));
        l.add_css_class("meta");
        l.set_xalign(0.0);
        l.set_ellipsize(gtk::pango::EllipsizeMode::End);
        l.set_max_width_chars(1);
        content.append(&l);
    }
    if !meta.is_empty() {
        let m = gtk::Label::new(Some(&meta));
        m.add_css_class("meta");
        m.set_xalign(0.0);
        content.append(&m);
    }
    let button = gtk::Button::new();
    button.set_child(Some(&content));
    button.add_css_class("book");
    button.set_halign(gtk::Align::Center);
    button.set_valign(gtk::Align::Start);
    button.update_property(&[gtk::accessible::Property::Label(&e.info.title)]);
    let description = [e.series.as_deref().unwrap_or(""), e.info.authors.as_str(), meta.as_str()].iter().filter(|t| !t.is_empty()).copied().collect::<Vec<_>>().join(", ");
    let (s, file) = (shared.clone(), e.file.clone());
    button.connect_clicked(move |_| crate::open_book(&s, &books_folder().join(&file)));
    // Remove: right-click, or the Delete key on the focused book.
    let click = gtk::GestureClick::builder().button(gtk::gdk::BUTTON_SECONDARY).build();
    let (s, file, title) = (shared.clone(), e.file.clone(), e.info.title.clone());
    click.connect_pressed(move |_, _, _, _| ask_remove(&s, &file, &title));
    button.add_controller(click);
    let keys = gtk::EventControllerKey::new();
    let (s, file, title) = (shared.clone(), e.file.clone(), e.info.title.clone());
    keys.connect_key_pressed(move |_, key, _, _| {
        if key == gtk::gdk::Key::Delete {
            ask_remove(&s, &file, &title);
            glib::Propagation::Stop
        } else {
            glib::Propagation::Proceed
        }
    });
    button.add_controller(keys);
    let hint = "Press Delete to remove it from the library";
    let described = if description.is_empty() { hint.to_string() } else { format!("{description}. {hint}") };
    button.update_property(&[gtk::accessible::Property::Description(&described)]);
    button.upcast()
}

/// "Move “Title” to the Trash?" The app's own copy of the book goes to the Trash; highlights,
/// notes and the reading position are kept (they belong to the book, not the file).
fn ask_remove(shared: &Shared, file: &str, title: &str) {
    let dialog = gtk::AlertDialog::builder()
        .message(format!("Remove \u{201C}{title}\u{201D} from the library?"))
        .detail("The book file goes to the Trash. Highlights, notes and where you are in the book are kept.")
        .buttons(["Cancel", "Remove"])
        .cancel_button(0)
        .default_button(0)
        .build();
    let (s, file) = (shared.clone(), file.to_string());
    dialog.choose(Some(&shared.0.window), gio::Cancellable::NONE, move |answer| {
        if !matches!(answer, Ok(1)) {
            return;
        }
        if let Err(e) = gio::File::for_path(books_folder().join(&file)).trash(gio::Cancellable::NONE) {
            gtk::AlertDialog::builder().message("The book couldn't be removed").detail(e.message()).build().show(Some(&s.0.window));
        }
        reload(&s);
    });
}

/// Cover, title, "author · chapter · percent", progress bar and **Open**.
fn continue_card(shared: &Shared, e: &Entry) -> gtk::Widget {
    let record = e.record.clone().unwrap_or(ReadRecord { when: 0, total: 0.0, finished: false, chapter: String::new() });
    let percent = format!("{}%", (record.total * 100.0).round() as i64);
    let meta = [e.info.authors.as_str(), record.chapter.as_str(), percent.as_str()].iter().filter(|t| !t.is_empty()).copied().collect::<Vec<_>>().join(" · ");

    let caption = gtk::Label::new(Some("Continue reading"));
    caption.add_css_class("caption");
    caption.set_xalign(0.0);
    let title = gtk::Label::new(Some(&e.info.title));
    title.add_css_class("card-title");
    title.set_xalign(0.0);
    title.set_wrap(true);
    title.set_lines(2);
    title.set_ellipsize(gtk::pango::EllipsizeMode::End);
    let line = gtk::Label::new(Some(&meta));
    line.add_css_class("meta");
    line.set_xalign(0.0);
    line.set_ellipsize(gtk::pango::EllipsizeMode::End);
    let progress = gtk::ProgressBar::new();
    progress.set_fraction(record.total);
    progress.set_margin_top(6);
    progress.update_property(&[gtk::accessible::Property::Label("Progress")]);
    let text = gtk::Box::new(gtk::Orientation::Vertical, 4);
    text.set_hexpand(true);
    text.set_valign(gtk::Align::Center);
    for w in [caption.upcast_ref::<gtk::Widget>(), title.upcast_ref(), line.upcast_ref(), progress.upcast_ref()] {
        text.append(w);
    }
    let open = gtk::Button::with_label("Open");
    open.add_css_class("suggested-action");
    open.set_valign(gtk::Align::Center);
    open.set_tooltip_text(Some(&format!("Continue reading {}", e.info.title)));
    open.update_property(&[gtk::accessible::Property::Description(&format!("Continue reading {}", e.info.title))]);
    let (s, file) = (shared.clone(), e.file.clone());
    open.connect_clicked(move |_| crate::open_book(&s, &books_folder().join(&file)));

    let card = gtk::Box::new(gtk::Orientation::Horizontal, 18);
    card.add_css_class("continue-card");
    card.append(&cover(&e.info, CARD_COVER));
    card.append(&text);
    card.append(&open);
    card.upcast()
}

/// The sync status at the bottom of the sidebar: a tick and "Synced" (never colour alone),
/// then when and with how many devices.
pub fn show_sync_status(shared: &Shared) {
    let lib = &shared.0.lib;
    let r = shared.1.borrow();
    let (title, detail, ok) = if r.state.sync.mode == SyncMode::Off {
        ("Sync is off", String::new(), false)
    } else if r.sync.running {
        ("Syncing…", String::new(), false)
    } else if r.sync.ok {
        ("Synced", r.sync.status.clone(), true)
    } else if r.sync.status.is_empty() {
        ("Not synced yet", String::new(), false)
    } else {
        ("Not synced", r.sync.status.clone(), false)
    };
    lib.sync_icon.set_visible(ok);
    lib.sync_title.set_text(title);
    if ok {
        lib.sync_title.add_css_class("positive");
    } else {
        lib.sync_title.remove_css_class("positive");
    }
    lib.sync_detail.set_text(&detail);
    lib.sync_detail.set_visible(!detail.is_empty());
    let name = if detail.is_empty() { format!("Sync: {title}") } else { format!("Sync: {title}. {detail}") };
    lib.sync_row.update_property(&[gtk::accessible::Property::Label(&name)]);
}
