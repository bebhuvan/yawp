//! Everything on screen. Plain GTK widgets built in code; the look lives in
//! `style.css` and `dark.css`, compiled into the binary.

pub mod about;
pub mod indicator;
pub mod preferences;
pub mod window;

use gtk::gdk;

/// Installs the stylesheet, and the dark one whenever the system is dark.
pub fn load_style() {
    let Some(display) = gdk::Display::default() else {
        return;
    };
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
