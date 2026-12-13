//! The main window: a status card, then every dictation, newest first and
//! grouped by day. Click one to copy it; search filters as you type.

use std::{
    cell::Cell,
    rc::{Rc, Weak},
};

use adw::prelude::*;
use gtk::{gio, glib, pango};
use yawp_core::{Dictation, Format, Query, export};

use crate::{
    app::{App, Status, now},
    models,
};

/// Rows shown at first; "Show more" adds this many again. Keeps the window
/// instant with years of history.
const PAGE: usize = 150;

pub struct Window {
    inner: Rc<Inner>,
}

struct Inner {
    app: Weak<App>,
    window: adw::ApplicationWindow,
    toasts: adw::ToastOverlay,
    list: gtk::ListBox,
    search: gtk::SearchEntry,
    starred_only: gtk::ToggleButton,
    results: gtk::Stack,
    more: gtk::Button,
    limit: Cell<usize>,
    hero: Hero,
}

struct Hero {
    state: gtk::Label,
    detail: gtk::Label,
    stats: gtk::Label,
    pulse: gtk::Box,
    action: gtk::Button,
}

impl Window {
    pub fn new(app: &Rc<App>) -> Self {
        let window = adw::ApplicationWindow::builder()
            .application(&app.gtk)
            .title("yawp")
            .icon_name(crate::app::APP_ID)
            .default_width(760)
            .default_height(720)
            .width_request(360)
            .height_request(400)
            .build();

        let search = gtk::SearchEntry::builder()
            .placeholder_text("Search your dictations")
            .hexpand(true)
            .build();
        search.add_css_class("search");
        let search_bar = gtk::SearchBar::builder()
            .child(
                &adw::Clamp::builder()
                    .maximum_size(720)
                    .child(&search)
                    .build(),
            )
            .key_capture_widget(&window)
            .build();
        search_bar.connect_entry(&search);

        let (header, starred_only) = header(&search_bar);

        let hero = Hero::new();
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .activate_on_single_click(true)
            .build();
        list.add_css_class("dictations");
        list.update_property(&[gtk::accessible::Property::Label("Dictations")]);
        let more = gtk::Button::with_label("Show more");
        more.add_css_class("pill");
        more.set_halign(gtk::Align::Center);
        more.set_margin_top(12);
        let listing = gtk::Box::new(gtk::Orientation::Vertical, 0);
        listing.append(&list);
        listing.append(&more);
        let nothing = adw::StatusPage::builder()
            .icon_name("system-search-symbolic")
            .title("No dictations match")
            .description("Try fewer or different words.")
            .build();
        nothing.add_css_class("compact");
        let results = gtk::Stack::builder()
            .transition_type(gtk::StackTransitionType::Crossfade)
            .vhomogeneous(false)
            .build();
        results.add_named(&listing, Some("list"));
        results.add_named(&nothing, Some("nothing"));
        results.add_named(&empty_state(), Some("empty"));

        let column = gtk::Box::new(gtk::Orientation::Vertical, 8);
        column.set_margin_top(8);
        column.set_margin_bottom(32);
        column.set_margin_start(16);
        column.set_margin_end(16);
        column.append(&hero.widget());
        column.append(&results);
        let scrolled = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(
                &adw::Clamp::builder()
                    .maximum_size(720)
                    .child(&column)
                    .build(),
            )
            .vexpand(true)
            .build();
        let toasts = adw::ToastOverlay::new();
        toasts.set_child(Some(&scrolled));
        let view = adw::ToolbarView::new();
        view.add_top_bar(&header);
        view.add_top_bar(&search_bar);
        view.set_content(Some(&toasts));
        window.set_content(Some(&view));

        let inner = Rc::new(Inner {
            app: Rc::downgrade(app),
            window,
            toasts,
            list,
            search,
            starred_only,
            results,
            more,
            limit: Cell::new(PAGE),
            hero,
        });
        Inner::connect(&inner, &search_bar);
        inner.refresh();
        inner.refresh_status();
        Self { inner }
    }

    pub fn widget(&self) -> adw::ApplicationWindow {
        self.inner.window.clone()
    }

    pub fn toast(&self, toast: adw::Toast) {
        self.inner.toasts.add_toast(toast);
    }

    pub fn refresh(&self) {
        self.inner.refresh();
    }

    pub fn refresh_status(&self) {
        self.inner.refresh_status();
    }
}

impl Inner {
    fn connect(this: &Rc<Self>, search_bar: &gtk::SearchBar) {
        let weak = Rc::downgrade(this);
        let refill = move || {
            if let Some(inner) = weak.upgrade() {
                inner.limit.set(PAGE);
                inner.refresh();
            }
        };
        let on_search = refill.clone();
        this.search.connect_search_changed(move |_| on_search());
        let on_starred = refill;
        this.starred_only.connect_toggled(move |_| on_starred());

        let weak = Rc::downgrade(this);
        this.more.connect_clicked(move |_| {
            if let Some(inner) = weak.upgrade() {
                inner.limit.set(inner.limit.get() + PAGE);
                inner.refresh();
            }
        });

        // Closing the search clears it, so the full list comes back.
        let entry = this.search.clone();
        search_bar.connect_search_mode_enabled_notify(move |bar| {
            if !bar.is_search_mode() {
                entry.set_text("");
            }
        });

        let search = gio::SimpleAction::new("search", None);
        let bar = search_bar.clone();
        search.connect_activate(move |_, _| bar.set_search_mode(!bar.is_search_mode()));
        this.window.add_action(&search);
        let export = gio::SimpleAction::new("export", None);
        let weak = Rc::downgrade(this);
        export.connect_activate(move |_, _| {
            if let Some(inner) = weak.upgrade() {
                inner.export();
            }
        });
        this.window.add_action(&export);

        // Re-colour search highlights when the system switches light and dark.
        let weak = Rc::downgrade(this);
        adw::StyleManager::default().connect_dark_notify(move |_| {
            if let Some(inner) = weak.upgrade() {
                inner.refresh();
            }
        });
    }

    fn query(&self) -> Query {
        Query::new(&self.search.text())
    }

    /// The dictations the current search and filter select, newest first.
    fn selected(&self) -> Vec<Dictation> {
        let Some(app) = self.app.upgrade() else {
            return Vec::new();
        };
        let query = self.query();
        let starred_only = self.starred_only.is_active();
        app.with_history(|history| {
            history.map_or_else(Vec::new, |history| {
                history
                    .items()
                    .iter()
                    .rev()
                    .filter(|item| (!starred_only || item.starred) && query.matches(&item.text))
                    .cloned()
                    .collect()
            })
        })
    }

    fn refresh(self: &Rc<Self>) {
        while let Some(row) = self.list.first_child() {
            self.list.remove(&row);
        }
        let Some(app) = self.app.upgrade() else {
            return;
        };
        let total = app.with_history(|history| history.map_or(0, |h| h.items().len()));
        let selected = self.selected();
        let query = self.query();
        let mut day = String::new();
        for item in selected.iter().take(self.limit.get()) {
            let this_day = day_label(item.at);
            if this_day != day {
                self.list.append(&day_row(&this_day));
                day = this_day;
            }
            self.list.append(&self.dictation_row(item, &query));
        }
        self.more.set_visible(selected.len() > self.limit.get());
        let page = match (total, selected.len()) {
            (0, _) => "empty",
            (_, 0) => "nothing",
            _ => "list",
        };
        self.results.set_visible_child_name(page);
        self.refresh_stats();
    }

    fn refresh_stats(&self) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        let (count, words, seconds) = app.with_history(|history| {
            history.map_or((0, 0, 0.0), |history| {
                history.items().iter().fold((0, 0, 0.0), |(c, w, s), item| {
                    (
                        c + 1,
                        w + item.text.split_whitespace().count(),
                        s + item.seconds,
                    )
                })
            })
        });
        let text = if count == 0 {
            String::new()
        } else {
            format!(
                "{} · {} · {} spoken",
                plural(count, "dictation"),
                plural(words, "word"),
                duration(seconds)
            )
        };
        self.hero.stats.set_visible(!text.is_empty());
        self.hero.stats.set_text(&text);
    }

    fn refresh_status(&self) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        let title = |name: &str| models::model(name).map_or(name.to_owned(), |m| m.title.into());
        let none_installed = models::MODELS
            .iter()
            .all(|model| !models::installed(model.name).unwrap_or(false));
        let hero = &self.hero;
        for mood in ["live", "busy", "ready"] {
            hero.pulse.remove_css_class(mood);
        }
        hero.action.set_visible(false);
        match app.status() {
            Status::Loading(model) => {
                hero.state.set_text("Getting ready");
                hero.detail.set_text(&format!("Loading {}…", title(&model)));
                hero.pulse.add_css_class("busy");
            }
            Status::Ready(model) => {
                hero.state.set_text("Ready");
                hero.pulse.add_css_class("ready");
                hero.detail.set_text(&format!(
                    "{} · press your shortcut and speak",
                    title(&model)
                ));
            }
            Status::Unavailable(message) => {
                if none_installed {
                    hero.state.set_text("Welcome to yawp");
                    hero.detail.set_text(
                        "Download a speech model to begin. It runs entirely on this computer.",
                    );
                    hero.action.set_label("Get a model");
                } else {
                    hero.state.set_text("Choose a model");
                    hero.detail.set_text(&message);
                    hero.action.set_label("Open models");
                }
                hero.action.set_visible(true);
            }
            Status::Recording => {
                hero.state.set_text("Listening…");
                hero.detail
                    .set_text("Release your shortcut when you're done");
                hero.pulse.add_css_class("live");
            }
            Status::Transcribing => {
                hero.state.set_text("Writing…");
                hero.detail.set_text("Typing into the window you were in");
                hero.pulse.add_css_class("busy");
            }
        }
    }

    fn dictation_row(self: &Rc<Self>, item: &Dictation, query: &Query) -> gtk::ListBoxRow {
        let text = gtk::Label::builder()
            .label(&item.text)
            .wrap(true)
            .wrap_mode(pango::WrapMode::WordChar)
            .xalign(0.0)
            .build();
        text.add_css_class("dictation-text");
        if !query.is_empty() {
            text.set_attributes(Some(&highlights(&item.text, query)));
        }
        let meta = gtk::Label::builder()
            .label(format!("{} · {}", clock(item.at), duration(item.seconds)))
            .xalign(0.0)
            .hexpand(true)
            .build();
        meta.add_css_class("meta");

        let copy = icon_button("edit-copy-symbolic", "Copy");
        let star = icon_button(
            if item.starred {
                "starred-symbolic"
            } else {
                "non-starred-symbolic"
            },
            if item.starred {
                "Unstar"
            } else {
                "Star (starred dictations are always kept)"
            },
        );
        if item.starred {
            star.add_css_class("starred");
        }
        let delete = icon_button("user-trash-symbolic", "Delete");
        let actions = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        actions.add_css_class("actions");
        actions.append(&copy);
        actions.append(&star);
        actions.append(&delete);

        let footer = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        footer.append(&meta);
        footer.append(&actions);
        let card = gtk::Box::new(gtk::Orientation::Vertical, 6);
        card.add_css_class("dictation");
        card.append(&text);
        card.append(&footer);
        let row = gtk::ListBoxRow::builder().child(&card).build();
        row.update_property(&[gtk::accessible::Property::Label(&item.text)]);

        let id = item.id;
        let starred = item.starred;
        let content = item.text.clone();
        let weak = Rc::downgrade(self);
        let copy_text = content.clone();
        row.connect_activate(move |_| {
            if let Some(inner) = weak.upgrade() {
                inner.copy(&copy_text);
            }
        });
        let weak = Rc::downgrade(self);
        copy.connect_clicked(move |_| {
            if let Some(inner) = weak.upgrade() {
                inner.copy(&content);
            }
        });
        let weak = Rc::downgrade(self);
        star.connect_clicked(move |_| {
            let Some(inner) = weak.upgrade() else { return };
            let Some(app) = inner.app.upgrade() else {
                return;
            };
            if app
                .change_history(|history| history.set_starred(id, !starred))
                .is_some()
            {
                inner.refresh();
            }
        });
        let weak = Rc::downgrade(self);
        delete.connect_clicked(move |_| {
            if let Some(inner) = weak.upgrade() {
                inner.delete(id);
            }
        });
        row
    }

    fn copy(&self, text: &str) {
        self.window.clipboard().set_text(text);
        let toast = adw::Toast::new("Copied");
        toast.set_timeout(1);
        self.toasts.add_toast(toast);
    }

    fn delete(self: &Rc<Self>, id: u64) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        let Some(Some(removed)) = app.change_history(|history| history.remove(id)) else {
            return;
        };
        self.refresh();
        let toast = adw::Toast::builder()
            .title("Dictation deleted")
            .button_label("Undo")
            .build();
        let weak = Rc::downgrade(self);
        let removed = std::cell::RefCell::new(Some(removed));
        toast.connect_button_clicked(move |_| {
            let (Some(inner), Some(item)) = (weak.upgrade(), removed.take()) else {
                return;
            };
            let Some(app) = inner.app.upgrade() else {
                return;
            };
            if app
                .change_history(|history| history.restore(item))
                .is_some()
            {
                inner.refresh();
            }
        });
        self.toasts.add_toast(toast);
    }

    /// Saves what is shown (the search and star filter apply) to a file whose
    /// extension picks the format.
    fn export(self: &Rc<Self>) {
        let items = self.selected();
        if items.is_empty() {
            self.toasts.add_toast(adw::Toast::new("Nothing to export"));
            return;
        }
        let filters = gio::ListStore::new::<gtk::FileFilter>();
        for (format, name) in [
            (Format::Markdown, "Markdown"),
            (Format::Text, "Plain text"),
            (Format::Json, "JSON"),
            (Format::Csv, "CSV (spreadsheets)"),
        ] {
            let filter = gtk::FileFilter::new();
            filter.set_name(Some(name));
            filter.add_suffix(format.extension());
            filters.append(&filter);
        }
        let today = glib::DateTime::now_local()
            .and_then(|now| now.format("%Y-%m-%d"))
            .map_or_else(|_| "export".to_owned(), String::from);
        let dialog = gtk::FileDialog::builder()
            .title("Export dictations")
            .initial_name(format!("yawp-dictations-{today}.md"))
            .filters(&filters)
            .build();
        let weak = Rc::downgrade(self);
        dialog.save(
            Some(&self.window),
            None::<&gio::Cancellable>,
            move |chosen| {
                let Some(inner) = weak.upgrade() else { return };
                // Dismissing the dialog is not an error worth reporting.
                let Ok(file) = chosen else { return };
                let Some(path) = file.path() else {
                    inner
                        .toasts
                        .add_toast(adw::Toast::new("Choose a file on this computer"));
                    return;
                };
                // Written exactly where the dialog said, which already asked about
                // replacing it; a name without a known extension gets Markdown.
                let format = path
                    .extension()
                    .and_then(|extension| Format::from_extension(&extension.to_string_lossy()))
                    .unwrap_or(Format::Markdown);
                let written = export(&items, format, &|at| full_time(at))
                    .map_err(std::io::Error::other)
                    .and_then(|text| std::fs::write(&path, text));
                let message = match written {
                    Ok(()) => format!("Exported {}", plural(items.len(), "dictation")),
                    Err(e) => format!("Export failed: {e}"),
                };
                inner.toasts.add_toast(crate::app::plain_toast(&message));
            },
        );
    }
}

impl Hero {
    fn new() -> Self {
        let headline = gtk::Label::builder().xalign(0.0).build();
        headline.add_css_class("state");
        let detail = gtk::Label::builder().xalign(0.0).wrap(true).build();
        detail.add_css_class("detail");
        let stats = gtk::Label::builder().xalign(0.0).build();
        stats.add_css_class("stats");
        let pulse = gtk::Box::builder().valign(gtk::Align::Center).build();
        pulse.add_css_class("pulse");
        let action = gtk::Button::builder()
            .action_name("app.models")
            .halign(gtk::Align::Start)
            .margin_top(6)
            .build();
        action.add_css_class("pill");
        Self {
            state: headline,
            detail,
            stats,
            pulse,
            action,
        }
    }

    fn widget(&self) -> gtk::Box {
        let top = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        top.append(&self.pulse);
        top.append(&self.state);
        let text = gtk::Box::new(gtk::Orientation::Vertical, 4);
        text.set_hexpand(true);
        text.append(&top);
        text.append(&self.detail);
        text.append(&self.action);
        text.append(&self.stats);
        let mark = gtk::Image::builder()
            .icon_name("audio-input-microphone-symbolic")
            .pixel_size(72)
            .valign(gtk::Align::Center)
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        mark.add_css_class("mark");
        let card = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        card.add_css_class("hero");
        card.append(&text);
        card.append(&mark);
        card
    }
}

/// The title bar: search on the left, the star filter and menu on the right.
fn header(search_bar: &gtk::SearchBar) -> (adw::HeaderBar, gtk::ToggleButton) {
    let header = adw::HeaderBar::new();
    let wordmark = gtk::Label::new(Some("yawp"));
    wordmark.add_css_class("wordmark");
    header.set_title_widget(Some(&wordmark));
    let search_toggle = icon_toggle("system-search-symbolic", "Search (Ctrl+F)");
    search_toggle
        .bind_property("active", search_bar, "search-mode-enabled")
        .bidirectional()
        .build();
    header.pack_start(&search_toggle);
    let menu = gio::Menu::new();
    let first = gio::Menu::new();
    first.append(Some("Export these dictations…"), Some("win.export"));
    menu.append_section(None, &first);
    let second = gio::Menu::new();
    second.append(Some("Models"), Some("app.models"));
    second.append(Some("Preferences"), Some("app.preferences"));
    second.append(Some("About yawp"), Some("app.about"));
    menu.append_section(None, &second);
    let third = gio::Menu::new();
    third.append(Some("Quit yawp (stops dictation)"), Some("app.quit"));
    menu.append_section(None, &third);
    let menu_button = gtk::MenuButton::builder()
        .icon_name("open-menu-symbolic")
        .menu_model(&menu)
        .primary(true)
        .tooltip_text("Menu")
        .build();
    header.pack_end(&menu_button);
    let starred_only = icon_toggle("starred-symbolic", "Show starred only");
    header.pack_end(&starred_only);
    (header, starred_only)
}

fn empty_state() -> gtk::Box {
    let title = gtk::Label::new(Some("Your dictations will appear here"));
    title.add_css_class("title-3");
    let body = gtk::Label::builder()
        .label("Press your yawp shortcut, speak, and release. The words are typed where you were working, and kept here to search, copy and export.")
        .wrap(true)
        .justify(gtk::Justification::Center)
        .build();
    body.add_css_class("dim-label");
    let button = gtk::Button::builder()
        .label("Set up a shortcut")
        .action_name("app.shortcut")
        .halign(gtk::Align::Center)
        .build();
    button.add_css_class("pill");
    let card = gtk::Box::new(gtk::Orientation::Vertical, 10);
    card.add_css_class("empty");
    card.append(&title);
    card.append(&body);
    card.append(&button);
    card
}

fn day_row(label: &str) -> gtk::ListBoxRow {
    let text = gtk::Label::builder().label(label).xalign(0.0).build();
    text.add_css_class("day");
    gtk::ListBoxRow::builder()
        .child(&text)
        .activatable(false)
        .selectable(false)
        .focusable(false)
        .build()
}

fn icon_button(icon: &str, label: &str) -> gtk::Button {
    let button = gtk::Button::builder()
        .icon_name(icon)
        .tooltip_text(label)
        .valign(gtk::Align::Center)
        .build();
    button.add_css_class("flat");
    button.add_css_class("circular");
    button.update_property(&[gtk::accessible::Property::Label(label)]);
    button
}

fn icon_toggle(icon: &str, label: &str) -> gtk::ToggleButton {
    let button = gtk::ToggleButton::builder()
        .icon_name(icon)
        .tooltip_text(label)
        .build();
    button.update_property(&[gtk::accessible::Property::Label(label)]);
    button
}

/// Background colour behind search matches, readable in light and dark.
fn highlights(text: &str, query: &Query) -> pango::AttrList {
    let (red, green, blue) = if adw::StyleManager::default().is_dark() {
        (0x6b00, 0x5200, 0x1400)
    } else {
        (0xff00, 0xe300, 0x9a00)
    };
    let attributes = pango::AttrList::new();
    for range in query.highlights(text) {
        let mut mark = pango::AttrColor::new_background(red, green, blue);
        mark.set_start_index(u32::try_from(range.start).unwrap_or(u32::MAX));
        mark.set_end_index(u32::try_from(range.end).unwrap_or(u32::MAX));
        attributes.insert(mark);
    }
    attributes
}

fn local(at: i64) -> Option<glib::DateTime> {
    glib::DateTime::from_unix_local(at).ok()
}

fn format(at: i64, pattern: &str) -> String {
    local(at)
        .and_then(|time| time.format(pattern).ok())
        .map_or_else(String::new, String::from)
}

fn clock(at: i64) -> String {
    format(at, "%H:%M")
}

fn full_time(at: i64) -> String {
    format(at, "%Y-%m-%d %H:%M")
}

fn day_label(at: i64) -> String {
    let day = |t: i64| format(t, "%Y-%m-%d");
    let today = now();
    if day(at) == day(today) {
        "Today".into()
    } else if day(at) == day(today - 24 * 60 * 60) {
        "Yesterday".into()
    } else if format(at, "%Y") == format(today, "%Y") {
        format(at, "%A, %-d %B")
    } else {
        format(at, "%-d %B %Y")
    }
}

fn duration(seconds: f32) -> String {
    // Rounded to whole seconds for display; dictations are never negative.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "display only"
    )]
    let total = seconds.max(0.0).round() as u64;
    match total {
        0..60 => format!("{total} s"),
        60..3600 => format!("{} min {} s", total / 60, total % 60),
        _ => format!("{} h {} min", total / 3600, total % 3600 / 60),
    }
}

fn plural(count: usize, noun: &str) -> String {
    let number = group_digits(count);
    if count == 1 {
        format!("{number} {noun}")
    } else {
        format!("{number} {noun}s")
    }
}

fn group_digits(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{duration, plural};

    #[test]
    fn durations_read_naturally() {
        assert_eq!(duration(0.4), "0 s");
        assert_eq!(duration(12.4), "12 s");
        assert_eq!(duration(65.0), "1 min 5 s");
        assert_eq!(duration(3725.0), "1 h 2 min");
    }

    #[test]
    fn counts_are_grouped_and_pluralised() {
        assert_eq!(plural(1, "word"), "1 word");
        assert_eq!(plural(0, "word"), "0 words");
        assert_eq!(plural(1_234_567, "word"), "1,234,567 words");
    }
}
