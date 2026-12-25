//! Everything on screen. Plain GTK widgets built in code; the look lives in
//! `style.css` and `dark.css`, compiled into the binary.

pub mod about;
pub mod folders;
pub mod indicator;
pub mod pages;
pub mod preferences;
pub mod squiggle;
pub mod voice;
pub mod window;
pub mod words;

use gtk::{gdk, gio, glib, prelude::*};
use pango::prelude::FontMapExt;

/// Runs `act` when `row` is clicked, or chosen with the keyboard.
///
/// The row's own `activate` signal is for the keyboard alone: `GTK` does not
/// send it for a click. `clippy.toml` refuses it for that reason.
fn when_chosen(row: &gtk::ListBoxRow, act: impl Fn() + 'static) {
    let choose = gio::SimpleAction::new("choose", None);
    choose.connect_activate(move |_, _| act());
    let actions = gio::SimpleActionGroup::new();
    actions.add_action(&choose);
    row.insert_action_group("row", Some(&actions));
    row.set_action_name(Some("row.choose"));
}

/// Albert Sans (SIL Open Font License 1.1; `fonts/OFL.txt`), the one typeface
/// (DECISIONS.md D55). It holds Western European letters; others, such as
/// Devanagari, come from the system's fonts.
const FONT: &[u8] = include_bytes!("fonts/AlbertSans.ttf");

/// Makes the bundled typeface available to this process only. Pango loads
/// fonts from files, so it is written to the private runtime folder first.
/// Without it, text falls back to the system's own.
fn load_fonts() {
    let folder = glib::user_runtime_dir().join("yawp");
    let path = folder.join("AlbertSans.ttf");
    let written = std::fs::create_dir_all(&folder).and_then(|()| std::fs::write(&path, FONT));
    let font_map = gtk::Label::new(None).pango_context().font_map();
    let added = written
        .map_err(|e| e.to_string())
        .and_then(|()| match font_map {
            Some(map) => map.add_font_file(&path).map_err(|e| e.to_string()),
            None => Err("no font map".into()),
        });
    if let Err(e) = added {
        eprintln!("yawp: the typeface could not be loaded, so the system one is used: {e}");
    }
}

/// The app icon, so About shows it even when yawp runs without being
/// installed, and the two signs the record button wears.
const ICONS: [(&str, &[u8]); 3] = [
    (
        crate::app::APP_ID,
        include_bytes!("../../../dist/io.github.bebhuvan.Yawp.svg"),
    ),
    (MIC_ICON, include_bytes!("icons/yawp-mic-symbolic.svg")),
    (STOP_ICON, include_bytes!("icons/yawp-stop-symbolic.svg")),
];
pub const MIC_ICON: &str = "yawp-mic-symbolic";
pub const STOP_ICON: &str = "yawp-stop-symbolic";

/// Puts the bundled icons where this process's icon theme looks, after the
/// installed theme: an installed copy, if there is one, still wins.
fn load_icons(display: &gdk::Display) {
    let folder = glib::user_runtime_dir().join("yawp").join("icons");
    let written = std::fs::create_dir_all(&folder).and_then(|()| {
        ICONS
            .iter()
            .try_for_each(|(name, svg)| std::fs::write(folder.join(format!("{name}.svg")), svg))
    });
    match written {
        Ok(()) => gtk::IconTheme::for_display(display).add_search_path(&folder),
        Err(e) => eprintln!("yawp: the icons could not be prepared: {e}"),
    }
}

/// Installs the stylesheet, and the dark one whenever the system is dark.
pub fn load_style() {
    let Some(display) = gdk::Display::default() else {
        return;
    };
    load_fonts();
    load_icons(&display);
    let light = gtk::CssProvider::new();
    light.load_from_string(include_str!("style.css"));
    gtk::style_context_add_provider_for_display(
        &display,
        &light,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
    let dark = gtk::CssProvider::new();
    dark.load_from_string(include_str!("dark.css"));
    let manager = adw::StyleManager::default();
    let apply = move |manager: &adw::StyleManager| {
        if manager.is_dark() {
            gtk::style_context_add_provider_for_display(
                &display,
                &dark,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1,
            );
        } else {
            gtk::style_context_remove_provider_for_display(&display, &dark);
        }
    };
    apply(&manager);
    manager.connect_dark_notify(apply);
}
