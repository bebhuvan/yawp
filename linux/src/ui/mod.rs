//! Everything on screen. Plain GTK widgets built in code; the look lives in
//! `style.css` and `dark.css`, compiled into the binary.

pub mod about;
pub mod indicator;
pub mod pages;
pub mod preferences;
pub mod voice;
pub mod window;
pub mod words;

use gtk::{gdk, glib, prelude::*};
use pango::prelude::FontMapExt;

/// Newsreader (Production Type, SIL Open Font License 1.1; `fonts/OFL.txt`):
/// the serif that dictations are read in.
const READING_FONT: &[u8] = include_bytes!("fonts/Newsreader.ttf");

/// Makes the bundled reading typeface available to this process only. Pango
/// loads fonts from files, so it is written to the private runtime folder
/// first. Without it, text falls back to the system serif.
fn load_fonts() {
    let folder = glib::user_runtime_dir().join("yawp");
    let path = folder.join("Newsreader.ttf");
    let written =
        std::fs::create_dir_all(&folder).and_then(|()| std::fs::write(&path, READING_FONT));
    let font_map = gtk::Label::new(None).pango_context().font_map();
    let added = written
        .map_err(|e| e.to_string())
        .and_then(|()| match font_map {
            Some(map) => map.add_font_file(&path).map_err(|e| e.to_string()),
            None => Err("no font map".into()),
        });
    if let Err(e) = added {
        eprintln!(
            "yawp: the reading typeface could not be loaded, so the system serif is used: {e}"
        );
    }
}

/// The app icon, so the title bar's mark shows even when yawp runs without
/// being installed.
const APP_ICON: &[u8] = include_bytes!("../../../dist/io.github.bebhuvan.Yawp.svg");

/// Puts the bundled icon where this process's icon theme looks, after the
/// installed theme: an installed copy, if there is one, still wins.
fn load_icon(display: &gdk::Display) {
    let folder = glib::user_runtime_dir().join("yawp").join("icons");
    let path = folder.join(format!("{}.svg", crate::app::APP_ID));
    match std::fs::create_dir_all(&folder).and_then(|()| std::fs::write(&path, APP_ICON)) {
        Ok(()) => gtk::IconTheme::for_display(display).add_search_path(&folder),
        Err(e) => eprintln!("yawp: the app icon could not be prepared: {e}"),
    }
}

/// Installs the stylesheet, and the dark one whenever the system is dark.
pub fn load_style() {
    let Some(display) = gdk::Display::default() else {
        return;
    };
    load_fonts();
    load_icon(&display);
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
