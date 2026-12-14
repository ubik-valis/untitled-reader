//! The Appearance setting: which look the app wears, from the desktop's light or dark
//! preference (the settings portal, as GNOME and KDE publish it) or the person's choice, and
//! the GTK style sheet made from it (look.rs).

use gtk::prelude::*;
use gtk::{gio, glib};
use webkit::prelude::*;

use crate::state::{Appearance, Look};
use crate::{Shared, books_folder, library, look};

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
const SETTINGS: &str = "org.freedesktop.portal.Settings";
const APPEARANCE: &str = "org.freedesktop.appearance";

/// What the desktop asks for, as far as this app can tell: the settings portal when it says,
/// else the GTK theme's name.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Desktop {
    theme_dark: bool,
    theme_high_contrast: bool,
    portal_dark: Option<bool>,
    portal_high_contrast: Option<bool>,
}

impl Desktop {
    pub fn dark(self) -> bool {
        self.portal_dark.unwrap_or(self.theme_dark)
    }

    pub fn high_contrast(self) -> bool {
        self.portal_high_contrast.unwrap_or(false) || self.theme_high_contrast
    }
}

/// Reads the GTK theme's name: "Adwaita-dark", "HighContrast" and the like.
fn read_theme(d: &mut Desktop) {
    let name = gtk::Settings::default().and_then(|s| s.gtk_theme_name()).map(|n| n.to_lowercase()).unwrap_or_default();
    d.theme_dark = name.ends_with("-dark") || name.ends_with(":dark") || name == "highcontrastinverse";
    d.theme_high_contrast = name.starts_with("highcontrast");
}

/// Reads the desktop's preference now and whenever it changes.
pub fn watch(shared: &Shared) {
    read_theme(&mut shared.1.borrow_mut().desktop);
    if let Some(settings) = gtk::Settings::default() {
        let s = shared.clone();
        settings.connect_gtk_theme_name_notify(move |_| {
            let mut d = s.1.borrow().desktop;
            read_theme(&mut d);
            set_desktop(&s, d);
        });
    }
    let s = shared.clone();
    gio::bus_get(gio::BusType::Session, gio::Cancellable::NONE, move |bus| {
        let Ok(bus) = bus else { return };
        for key in ["color-scheme", "contrast"] {
            read_setting(&s, &bus, key, "ReadOne");
        }
        let s2 = s.clone();
        let subscription = bus.subscribe_to_signal(Some(PORTAL), Some(SETTINGS), Some("SettingChanged"), Some(PORTAL_PATH), Some(APPEARANCE), gio::DBusSignalFlags::NONE, move |signal| {
            let p = signal.parameters;
            if p.n_children() >= 3
                && let (Some(key), Some(value)) = (p.child_value(1).get::<String>(), portal_u32(&p.child_value(2)))
            {
                apply_setting(&s2, &key, value);
            }
        });
        s.1.borrow_mut().portal = Some(subscription);
    });
}

/// `ReadOne`, or `Read` on portals older than version 2.
fn read_setting(shared: &Shared, bus: &gio::DBusConnection, key: &'static str, method: &'static str) {
    let s = shared.clone();
    let b = bus.clone();
    bus.call(
        Some(PORTAL),
        PORTAL_PATH,
        SETTINGS,
        method,
        Some(&(APPEARANCE, key).to_variant()),
        None,
        gio::DBusCallFlags::NONE,
        2000,
        gio::Cancellable::NONE,
        move |answer| match answer {
            Ok(v) => {
                if let Some(value) = portal_u32(&v) {
                    apply_setting(&s, key, value);
                }
            }
            Err(_) if method == "ReadOne" => read_setting(&s, &b, key, "Read"),
            Err(_) => {}
        },
    );
}

/// The number inside the portal's answer, however many variants it is wrapped in.
fn portal_u32(v: &glib::Variant) -> Option<u32> {
    if let Some(u) = v.get::<u32>() {
        return Some(u);
    }
    if let Some(inner) = v.as_variant() {
        return portal_u32(&inner);
    }
    if v.is_container() && v.n_children() == 1 {
        return portal_u32(&v.child_value(0));
    }
    None
}

fn apply_setting(shared: &Shared, key: &str, value: u32) {
    let mut d = shared.1.borrow().desktop;
    match key {
        // 0 no preference, 1 prefer dark, 2 prefer light.
        "color-scheme" => d.portal_dark = (value != 0).then_some(value == 1),
        // 0 no preference, 1 high contrast.
        "contrast" => d.portal_high_contrast = Some(value == 1),
        _ => return,
    }
    set_desktop(shared, d);
}

fn set_desktop(shared: &Shared, desktop: Desktop) {
    if shared.1.borrow().desktop == desktop {
        return;
    }
    shared.1.borrow_mut().desktop = desktop;
    apply(shared);
    crate::restyle(shared);
}

/// Works out the look, makes the style sheet and passes the page theme to the open book.
pub fn apply(shared: &Shared) {
    let (look, page, tint_book) = {
        let mut r = shared.1.borrow_mut();
        let look = r.state.appearance.resolve(r.desktop.dark(), r.desktop.high_contrast());
        r.look = look;
        let page = r.state.page_theme(look);
        if let Some(b) = &r.book {
            b.set_settings(crate::page_settings(&r));
        }
        let open = (r.book.is_some() && !r.book_id.is_empty()).then(|| r.book_id.clone());
        (look, page, open)
    };
    // Glass glows in the colour of the open book's cover, else the one read last.
    let tint = if look.glass() { tint_book.or_else(|| library::recent_book(shared)).map(|f| library::book_info(&books_folder().join(f)).tint) } else { None };
    shared.0.css.load_from_string(&look::css(look, page, tint));
    if let Some(settings) = gtk::Settings::default() {
        settings.set_gtk_application_prefer_dark_theme(look.dark());
    }
    if let Ok(rgba) = gtk::gdk::RGBA::parse(page.palette().background) {
        shared.0.web.set_background_color(&rgba);
    }
    for (t, b) in &shared.0.theme_buttons {
        if *t == page && !b.is_active() {
            b.set_active(true);
        }
    }
}

/// Preferences, from the header bar's menu: the Appearance setting.
pub fn show_preferences(shared: &Shared) {
    let dialog = gtk::Window::builder().title("Preferences").transient_for(&shared.0.window).modal(true).default_width(380).resizable(false).build();
    let body = gtk::Box::new(gtk::Orientation::Vertical, 8);
    body.set_margin_top(24);
    body.set_margin_bottom(24);
    body.set_margin_start(24);
    body.set_margin_end(24);
    let heading = gtk::Label::new(Some("Appearance"));
    heading.set_xalign(0.0);
    heading.add_css_class("heading");
    heading.set_accessible_role(gtk::AccessibleRole::Heading);
    body.append(&heading);
    let group = gtk::Box::new(gtk::Orientation::Vertical, 4);
    group.update_relation(&[gtk::accessible::Relation::LabelledBy(&[heading.upcast_ref()])]);
    let current = shared.1.borrow().state.appearance;
    let mut first: Option<gtk::CheckButton> = None;
    for choice in Appearance::ALL {
        let b = gtk::CheckButton::with_label(choice.label());
        if let Some(f) = &first {
            b.set_group(Some(f));
        } else {
            first = Some(b.clone());
        }
        b.set_active(choice == current);
        let hint = match choice {
            Appearance::Automatic => Some("Paper when your desktop is light, Night when it is dark."),
            Appearance::Fixed(Look::Glass) => Some("The colour of your current book shows through. With high contrast on, Paper is used instead."),
            _ => None,
        };
        group.append(&b);
        if let Some(hint) = hint {
            let l = gtk::Label::new(Some(hint));
            l.set_xalign(0.0);
            l.set_wrap(true);
            l.set_max_width_chars(44);
            l.set_margin_start(28);
            l.add_css_class("meta");
            b.update_property(&[gtk::accessible::Property::Description(hint)]);
            group.append(&l);
        }
        let s = shared.clone();
        b.connect_toggled(move |b| {
            if b.is_active() && s.1.borrow().state.appearance != choice {
                {
                    let mut r = s.1.borrow_mut();
                    r.state.appearance = choice;
                    r.state.save();
                }
                apply(&s);
                crate::restyle(&s);
            }
        });
    }
    body.append(&group);
    let note = gtk::Label::new(Some("Books open in the look's page theme until you pick another while reading."));
    note.set_xalign(0.0);
    note.set_wrap(true);
    note.set_max_width_chars(44);
    note.set_margin_top(8);
    note.add_css_class("dim-label");
    body.append(&note);
    if crate::update::possible() {
        let heading = gtk::Label::new(Some("Updates"));
        heading.set_xalign(0.0);
        heading.add_css_class("heading");
        heading.set_accessible_role(gtk::AccessibleRole::Heading);
        heading.set_margin_top(16);
        body.append(&heading);
        let toggle = gtk::CheckButton::with_label("Check for updates automatically");
        toggle.set_active(shared.1.borrow().state.update_auto == Some(true));
        let s = shared.clone();
        toggle.connect_toggled(move |b| {
            {
                let mut r = s.1.borrow_mut();
                r.state.update_auto = Some(b.is_active());
                r.state.save();
            }
            if b.is_active() {
                crate::check_updates(&s, true);
            }
        });
        body.append(&toggle);
        let hint = gtk::Label::new(Some(&format!(
            "Version {}. Once a day the app asks GitHub for a newer version (GitHub sees your internet address and the app's version). Updates are checked against the app's signature and install when you close the app.",
            crate::update::version()
        )));
        hint.set_xalign(0.0);
        hint.set_wrap(true);
        hint.set_max_width_chars(44);
        hint.add_css_class("dim-label");
        body.append(&hint);
    }
    dialog.set_child(Some(&body));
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
    dialog.present();
}
