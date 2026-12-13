//! The main window: every dictation, newest first and grouped by day, set
//! like a page of text. The title bar says what yawp is doing; a first run
//! offers a model. Click a dictation to copy it; search filters as you type.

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
    status: gtk::Label,
    record: gtk::Button,
    notice: Notice,
    welcome: Welcome,
}

/// A slim line above the list when there is history but no model to add to it.
struct Notice {
    widget: gtk::Box,
    heading: gtk::Label,
    body: gtk::Label,
    button: gtk::Button,
}

/// The page shown before there is any history: what to do first.
struct Welcome {
    widget: gtk::Box,
    title: gtk::Label,
    body: gtk::Label,
    button: gtk::Button,
}

impl Window {
    pub fn new(app: &Rc<App>) -> Self {
        let window = adw::ApplicationWindow::builder()
            .application(&app.gtk)
            .title("yawp")
            .icon_name(crate::app::APP_ID)
            .default_width(760)
            .default_height(760)
            .width_request(360)
            .height_request(400)
            .build();
        window.add_css_class("main");

        let search = gtk::SearchEntry::builder()
            .placeholder_text("Search dictations")
            .hexpand(true)
            .build();
        let search_bar = gtk::SearchBar::builder()
            .child(
                &adw::Clamp::builder()
                    .maximum_size(680)
                    .child(&search)
                    .build(),
            )
            .key_capture_widget(&window)
            .build();
        search_bar.connect_entry(&search);

        let top = header(&search_bar);

        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .activate_on_single_click(true)
            .build();
        list.add_css_class("dictations");
        list.update_property(&[gtk::accessible::Property::Label("Dictations")]);
        let more = gtk::Button::with_label("Show more");
        more.add_css_class("flat");
        more.add_css_class("more");
        more.set_halign(gtk::Align::Center);
        let notice = Notice::new();
        let listing = gtk::Box::new(gtk::Orientation::Vertical, 0);
        listing.append(&notice.widget);
        listing.append(&list);
        listing.append(&more);
        let nothing = adw::StatusPage::builder()
            .icon_name("system-search-symbolic")
            .title("No matches")
            .description("Try fewer or different words.")
            .build();
        nothing.add_css_class("compact");
        let welcome = Welcome::new();
        let results = gtk::Stack::builder()
            .transition_type(gtk::StackTransitionType::Crossfade)
            .vhomogeneous(false)
            .build();
        results.add_named(&listing, Some("list"));
        results.add_named(&nothing, Some("nothing"));
        results.add_named(&welcome.widget, Some("welcome"));

        let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
        column.set_margin_top(4);
        column.set_margin_bottom(40);
        column.set_margin_start(12);
        column.set_margin_end(12);
        column.append(&results);
        let scrolled = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(
                &adw::Clamp::builder()
                    .maximum_size(680)
                    .tightening_threshold(560)
                    .child(&column)
                    .build(),
            )
            .vexpand(true)
            .build();
        let toasts = adw::ToastOverlay::new();
        toasts.set_child(Some(&scrolled));
        let view = adw::ToolbarView::new();
        view.add_top_bar(&top.bar);
        view.add_top_bar(&search_bar);
        view.set_content(Some(&toasts));
        window.set_content(Some(&view));

        let inner = Rc::new(Inner {
            app: Rc::downgrade(app),
            window,
            toasts,
            list,
            search,
            starred_only: top.starred_only,
            results,
            more,
            limit: Cell::new(PAGE),
            status: top.status,
            record: top.record,
            notice,
            welcome,
        });
        Inner::connect(&inner, &search_bar);
        inner.refresh();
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

    fn total(&self) -> usize {
        self.app.upgrade().map_or(0, |app| {
            app.with_history(|history| history.map_or(0, |h| h.items().len()))
        })
    }

    fn refresh(self: &Rc<Self>) {
        while let Some(row) = self.list.first_child() {
            self.list.remove(&row);
        }
        let selected = self.selected();
        let query = self.query();
        let mut day = String::new();
        for item in selected.iter().take(self.limit.get()) {
            let this_day = day_label(item.at);
            if this_day != day {
                self.list.append(&day_row(item.at));
                day = this_day;
            }
            self.list.append(&self.dictation_row(item, &query));
        }
        self.more.set_visible(selected.len() > self.limit.get());
        let page = match (self.total(), selected.len()) {
            (0, _) => "welcome",
            (_, 0) => "nothing",
            _ => "list",
        };
        self.results.set_visible_child_name(page);
        self.refresh_status();
    }

    /// The status beside the name, and what the first run or a missing model asks for.
    /// The record button starts a note, and stops whatever is recording.
    fn show_record(&self, status: &Status) {
        let recording = *status == Status::Recording;
        let (icon, label) = if recording {
            ("media-playback-stop-symbolic", "Stop and save the note")
        } else {
            ("media-record-symbolic", "Record a note")
        };
        self.record.set_icon_name(icon);
        self.record.set_tooltip_text(Some(label));
        self.record
            .update_property(&[gtk::accessible::Property::Label(label)]);
        self.record
            .set_sensitive(matches!(status, Status::Ready(_) | Status::Recording));
        if recording {
            self.record.add_css_class("live");
        } else {
            self.record.remove_css_class("live");
        }
    }

    fn refresh_status(&self) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        let title = |name: &str| models::model(name).map_or(name.to_owned(), |m| m.title.into());
        for mood in ["live", "busy", "attention"] {
            self.status.remove_css_class(mood);
        }
        let mut missing = None;
        let status = app.status();
        self.show_record(&status);
        match status {
            Status::Loading(model) => {
                self.status.set_text(&format!("Loading {}", title(&model)));
            }
            Status::Ready(model) => {
                self.status.set_text(&title(&model));
            }
            Status::Unavailable(message) => {
                missing = Some(message);
            }
            Status::Recording => {
                self.status.set_text("Listening");
                self.status.add_css_class("live");
            }
            Status::Transcribing => {
                self.status.set_text("Writing");
                self.status.add_css_class("busy");
            }
        }
        let none_installed = models::MODELS
            .iter()
            .all(|model| !models::installed(model.name).unwrap_or(false));
        let empty = self.total() == 0;
        self.notice.widget.set_visible(missing.is_some() && !empty);
        let Some(message) = missing else {
            self.welcome.show(
                "Nothing here yet.",
                "Hold your shortcut, speak, and let go. What you say is typed where you \
                 were working, and kept here to search, copy and export.",
                "Set up a shortcut",
                "app.shortcut",
                false,
            );
            return;
        };
        if none_installed {
            self.status.set_text("Not set up yet");
            self.welcome.show(
                "Say it. It's written.",
                "yawp types what you say into any window, and everything happens on this \
                 computer. To begin, download a speech model.",
                "Get a model",
                "app.models",
                true,
            );
            self.notice.show(
                "No speech model",
                "Download one to dictate again.",
                "Get a model",
            );
            return;
        }
        self.status.set_text("No model loaded");
        self.status.add_css_class("attention");
        // Said in yawp's own words when the reason is known; otherwise the engine's.
        let chosen = app.settings().model;
        let reason = if models::installed(&chosen).unwrap_or(true) {
            message
        } else {
            format!("{} isn't downloaded yet.", title(&chosen))
        };
        self.welcome.show(
            "Choose a model.",
            &reason,
            "Open models",
            "app.models",
            true,
        );
        self.notice.show("Choose a model", &reason, "Open models");
    }

    fn dictation_row(self: &Rc<Self>, item: &Dictation, query: &Query) -> gtk::ListBoxRow {
        let text = gtk::Label::builder()
            .label(&item.text)
            .wrap(true)
            .wrap_mode(pango::WrapMode::WordChar)
            .xalign(0.0)
            .build();
        text.add_css_class("reading");
        if !query.is_empty() {
            text.set_attributes(Some(&highlights(&item.text, query)));
        }
        let meta = gtk::Label::builder()
            .label(format!("{}  ·  {}", clock(item.at), duration(item.seconds)))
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

        let byline = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        byline.append(&meta);
        byline.append(&actions);
        let block = gtk::Box::new(gtk::Orientation::Vertical, 4);
        block.add_css_class("dictation");
        block.append(&text);
        block.append(&byline);
        let row = gtk::ListBoxRow::builder().child(&block).build();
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
                    Err(e) => format!("Couldn't export. {e}"),
                };
                inner.toasts.add_toast(crate::app::plain_toast(&message));
            },
        );
    }
}

impl Notice {
    fn new() -> Self {
        let heading = gtk::Label::builder().xalign(0.0).build();
        heading.add_css_class("heading");
        let body = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .wrap_mode(pango::WrapMode::WordChar)
            .build();
        body.add_css_class("dim");
        let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
        text.set_hexpand(true);
        text.set_valign(gtk::Align::Center);
        text.append(&heading);
        text.append(&body);
        let button = gtk::Button::builder()
            .action_name("app.models")
            .valign(gtk::Align::Center)
            .build();
        button.add_css_class("line");
        let widget = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        widget.add_css_class("notice");
        widget.append(&text);
        widget.append(&button);
        widget.set_visible(false);
        Self {
            widget,
            heading,
            body,
            button,
        }
    }

    fn show(&self, heading: &str, body: &str, action: &str) {
        self.heading.set_text(heading);
        self.body.set_text(body);
        self.button.set_label(action);
    }
}

impl Welcome {
    fn new() -> Self {
        let title = gtk::Label::builder().wrap(true).xalign(0.0).build();
        title.add_css_class("headline");
        // A text caret blinking after the headline: the moment speech becomes typing.
        let caret = gtk::Box::builder()
            .valign(gtk::Align::Center)
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        caret.add_css_class("caret");
        let headline = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        headline.append(&title);
        headline.append(&caret);
        let body = gtk::Label::builder()
            .wrap(true)
            .xalign(0.0)
            .max_width_chars(52)
            .halign(gtk::Align::Start)
            .build();
        body.add_css_class("body");
        let button = gtk::Button::builder().halign(gtk::Align::Start).build();
        let widget = gtk::Box::new(gtk::Orientation::Vertical, 0);
        widget.add_css_class("welcome");
        widget.append(&headline);
        widget.append(&body);
        widget.append(&button);
        Self {
            widget,
            title,
            body,
            button,
        }
    }

    fn show(&self, title: &str, body: &str, action: &str, target: &str, primary: bool) {
        self.title.set_text(title);
        self.body.set_text(body);
        self.button.set_label(action);
        self.button.set_action_name(Some(target));
        let (on, off) = if primary {
            ("ink", "line")
        } else {
            ("line", "ink")
        };
        self.button.add_css_class(on);
        self.button.remove_css_class(off);
    }
}

/// The title bar: the name and what yawp is doing on the left; search, the
/// star filter and the menu on the right.
struct Header {
    bar: adw::HeaderBar,
    status: gtk::Label,
    record: gtk::Button,
    starred_only: gtk::ToggleButton,
}

fn header(search_bar: &gtk::SearchBar) -> Header {
    let header = adw::HeaderBar::builder()
        .title_widget(&gtk::Box::new(gtk::Orientation::Horizontal, 0))
        .build();
    let wordmark = gtk::Label::builder()
        .label("yawp")
        .valign(gtk::Align::Baseline)
        .build();
    wordmark.add_css_class("wordmark");
    let status = gtk::Label::builder()
        .xalign(0.0)
        .valign(gtk::Align::Baseline)
        .build();
    status.add_css_class("status");
    let name = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    name.append(&wordmark);
    name.append(&status);
    header.pack_start(&name);

    let menu = gio::Menu::new();
    let first = gio::Menu::new();
    first.append(Some("Search"), Some("win.search"));
    first.append(Some("Export…"), Some("win.export"));
    menu.append_section(None, &first);
    let second = gio::Menu::new();
    second.append(Some("Speech models"), Some("app.models"));
    second.append(Some("Keyboard shortcut"), Some("app.shortcut"));
    second.append(Some("Preferences"), Some("app.preferences"));
    menu.append_section(None, &second);
    let third = gio::Menu::new();
    third.append(Some("About yawp"), Some("app.about"));
    third.append(Some("Quit and stop dictation"), Some("app.quit"));
    menu.append_section(None, &third);
    let menu_button = gtk::MenuButton::builder()
        .icon_name("open-menu-symbolic")
        .menu_model(&menu)
        .primary(true)
        .tooltip_text("Menu")
        .build();
    menu_button.add_css_class("tool");
    header.pack_end(&menu_button);
    let starred_only = icon_toggle("non-starred-symbolic", "Show starred only");
    starred_only.add_css_class("starred-filter");
    starred_only.connect_toggled(|button| {
        button.set_icon_name(if button.is_active() {
            "starred-symbolic"
        } else {
            "non-starred-symbolic"
        });
    });
    header.pack_end(&starred_only);
    let search_toggle = icon_toggle("system-search-symbolic", "Search (Ctrl+F)");
    search_toggle
        .bind_property("active", search_bar, "search-mode-enabled")
        .bidirectional()
        .build();
    header.pack_end(&search_toggle);
    // A note is spoken into history, not typed: the shortcut is for typing.
    let record = gtk::Button::builder()
        .icon_name("media-record-symbolic")
        .tooltip_text("Record a note")
        .action_name("app.note")
        .build();
    record.add_css_class("flat");
    record.add_css_class("tool");
    record.add_css_class("record");
    record.update_property(&[gtk::accessible::Property::Label("Record a note")]);
    header.pack_end(&record);
    Header {
        bar: header,
        status,
        record,
        starred_only,
    }
}

/// A day's heading: its name set large, the date beside it in small type.
fn day_row(at: i64) -> gtk::ListBoxRow {
    let (title, date) = day_heading(at);
    let name = gtk::Label::builder()
        .label(&title)
        .xalign(0.0)
        .valign(gtk::Align::Baseline)
        .build();
    name.add_css_class("name");
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    line.add_css_class("day");
    line.append(&name);
    if !date.is_empty() {
        let date = gtk::Label::builder()
            .label(&date)
            .xalign(0.0)
            .valign(gtk::Align::Baseline)
            .build();
        date.add_css_class("date");
        line.append(&date);
    }
    gtk::ListBoxRow::builder()
        .child(&line)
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
    button.update_property(&[gtk::accessible::Property::Label(label)]);
    button
}

fn icon_toggle(icon: &str, label: &str) -> gtk::ToggleButton {
    let button = gtk::ToggleButton::builder()
        .icon_name(icon)
        .tooltip_text(label)
        .build();
    button.add_css_class("flat");
    button.add_css_class("tool");
    button.update_property(&[gtk::accessible::Property::Label(label)]);
    button
}

/// Background colour behind search matches, readable in light and dark.
fn highlights(text: &str, query: &Query) -> pango::AttrList {
    let (red, green, blue) = if adw::StyleManager::default().is_dark() {
        (0x4d00, 0x2a00, 0x2000)
    } else {
        (0xff00, 0xe600, 0xdc00)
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

/// A day's name and, beside it, its date: "Today" and "Sunday 13 December";
/// a weekday within the last week; the date alone further back.
fn day_heading(at: i64) -> (String, String) {
    let today = now();
    let date = format(at, "%A %-d %B");
    match day_label(at).as_str() {
        "Today" => ("Today".into(), date),
        "Yesterday" => ("Yesterday".into(), date),
        _ if today - at < 6 * 24 * 60 * 60 => (format(at, "%A"), format(at, "%-d %B")),
        label => (label.to_owned(), String::new()),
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
