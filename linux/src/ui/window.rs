//! The main window, a desk: at the top the squiggle, a sentence saying what
//! yawp is doing (and, on a first run, what to do) and the record button;
//! below, every dictation and every page once, newest first and grouped by day.
//! Click a dictation to copy it, or a page to open it; search filters as you
//! type. Pages (`pages.rs`) open over it, filling the window.

use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
};

use adw::prelude::*;
use gtk::{gio, glib, pango};
use yawp_core::{Dictation, Format, Query, export};

use super::{
    MIC_ICON, STOP_ICON, folders,
    pages::Pages,
    voice::{Mode, VoiceLine},
};
use crate::{
    app::{App, Status, now},
    models,
    pages::{self, Page},
};

/// Rows shown at first; "Show more" adds this many again. Keeps the window
/// instant with years of history.
const PAGE: usize = 150;

/// The name of this first page among the window's.
pub const HOME: &str = "home";

const LISTENING: &str = "Listening.";

pub struct Window {
    inner: Rc<Inner>,
}

struct Inner {
    app: Weak<App>,
    window: adw::ApplicationWindow,
    toasts: adw::ToastOverlay,
    scrolled: gtk::ScrolledWindow,
    list: gtk::ListBox,
    search: gtk::SearchEntry,
    starred_only: gtk::ToggleButton,
    results: gtk::Stack,
    /// Shown when the search or the star filter finds nothing.
    nothing: adw::StatusPage,
    more: gtk::Button,
    limit: Cell<usize>,
    /// The date the list was filled, which its "Today" means.
    filled_on: RefCell<String>,
    desk: Desk,
    /// The pages as last read from their folder, newest first.
    found: RefCell<Vec<Page>>,
    pages: Rc<Pages>,
}

/// The top of the window: the squiggle, what yawp is doing, the record button,
/// and the one thing to do next when something is needed.
struct Desk {
    widget: gtk::Box,
    line: VoiceLine,
    title: gtk::Label,
    body: gtk::Label,
    record: gtk::Button,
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
            .placeholder_text("Search what you said")
            .hexpand(true)
            .build();
        let search_bar = gtk::SearchBar::builder()
            .child(
                &adw::Clamp::builder()
                    .maximum_size(680)
                    .child(&search)
                    .build(),
            )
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
        let listing = gtk::Box::new(gtk::Orientation::Vertical, 0);
        listing.append(&list);
        listing.append(&more);
        let nothing = adw::StatusPage::new();
        nothing.add_css_class("compact");
        let empty = gtk::Label::builder()
            .label("What you say is kept here, to search, copy and export.")
            .wrap(true)
            .xalign(0.0)
            .build();
        empty.add_css_class("empty");
        let desk = Desk::new();
        let results = gtk::Stack::builder()
            .transition_type(gtk::StackTransitionType::Crossfade)
            .vhomogeneous(false)
            .build();
        results.add_named(&listing, Some("list"));
        results.add_named(&nothing, Some("nothing"));
        results.add_named(&empty, Some("empty"));

        // The desk's colour and line reach the window's edges; the words below
        // keep a readable width.
        let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
        column.append(&desk.widget);
        column.append(&clamp(&results));
        let scrolled = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(&column)
            .vexpand(true)
            .build();
        let toasts = adw::ToastOverlay::new();
        let view = adw::ToolbarView::new();
        view.add_top_bar(&top.bar);
        view.add_top_bar(&search_bar);
        view.set_content(Some(&scrolled));
        // Typing starts a search here only, not over a page being written.
        search_bar.set_key_capture_widget(Some(&view));
        let nav = adw::NavigationView::new();
        nav.add(
            &adw::NavigationPage::builder()
                .title("yawp")
                .tag(HOME)
                .child(&view)
                .build(),
        );
        let pages = Pages::new(&Rc::downgrade(app), &nav);
        toasts.set_child(Some(&nav));
        window.set_content(Some(&toasts));

        let inner = Rc::new(Inner {
            app: Rc::downgrade(app),
            window,
            toasts,
            scrolled,
            list,
            search,
            starred_only: top.starred_only,
            results,
            nothing,
            more,
            limit: Cell::new(PAGE),
            filled_on: RefCell::default(),
            desk,
            found: RefCell::default(),
            pages,
        });
        Inner::connect(&inner, &search_bar, &nav);
        inner.read_pages();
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

    /// Fills the list again if the day has changed since: "Today" is over.
    pub fn refresh_day(&self) {
        if self.inner.day_is_over() {
            self.inner.refresh();
            self.inner.pages.refresh_library();
        }
    }

    pub fn refresh_status(&self) {
        self.inner.refresh_status();
        self.inner.pages.refresh_status();
    }

    /// Shows a page that was written to while it was not open.
    pub fn refresh_pages(&self) {
        self.inner.read_pages();
        self.inner.refresh();
        self.inner.pages.refresh_library();
    }

    /// The list of pages and the open one.
    pub fn pages(&self) -> Rc<Pages> {
        Rc::clone(&self.inner.pages)
    }

    /// A microphone reading for the voice line, 0 to 1.
    pub fn level(&self, level: f32) {
        self.inner.pages.level(level);
        self.inner.desk.line.level(level);
    }
}

impl Inner {
    fn connect(this: &Rc<Self>, search_bar: &gtk::SearchBar, nav: &adw::NavigationView) {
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
        let weak = Rc::downgrade(this);
        nav.connect_visible_page_notify(move |nav| {
            let Some(inner) = weak.upgrade() else { return };
            let tag = nav.visible_page().and_then(|page| page.tag());
            // Saved first, or a page with only a title is missing from the list
            // that is read next.
            if tag.as_deref() != Some(super::pages::EDITOR) {
                inner.pages.leave();
            }
            let home = tag.as_deref() == Some(HOME);
            search.set_enabled(home);
            if home {
                inner.read_pages();
                inner.refresh();
            } else if tag.as_deref() == Some(super::pages::LIBRARY) {
                inner.pages.refresh_library();
            }
        });
        // A sync tool or another editor may have changed pages meanwhile, and
        // what is typed here is written before going there.
        let weak = Rc::downgrade(this);
        this.window.connect_is_active_notify(move |window| {
            let Some(inner) = weak.upgrade() else { return };
            if window.is_active() {
                inner.pages.catch_up();
                if inner.read_pages() || inner.day_is_over() {
                    inner.refresh();
                }
            } else {
                inner.pages.flush();
            }
        });
        let weak = Rc::downgrade(this);
        this.window.connect_close_request(move |_| {
            if let Some(inner) = weak.upgrade() {
                inner.pages.leave();
            }
            glib::Propagation::Proceed
        });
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

    /// Reads the folder of pages again. Returns whether anything changed there.
    /// Its problems are told where pages are listed, not on every look here.
    fn read_pages(&self) -> bool {
        let Some(app) = self.app.upgrade() else {
            return false;
        };
        let found = match app.pages_root().and_then(|root| pages::list(&root)) {
            Ok(found) => found,
            Err(e) => {
                eprintln!("yawp: pages could not be read: {e}");
                Vec::new()
            }
        };
        let changed = *self.found.borrow() != found;
        self.found.replace(found);
        changed
    }

    /// The pages the current search selects, newest first. Pages have no stars.
    fn selected_pages(&self) -> Vec<Page> {
        if self.starred_only.is_active() {
            return Vec::new();
        }
        let query = self.query();
        self.found
            .borrow()
            .iter()
            .filter(|page| {
                query.is_empty()
                    || query.matches(&format!(
                        "{} {} {} {}",
                        page.title,
                        page_name(page),
                        page.folder.as_deref().unwrap_or_default(),
                        pages::read(&page.path).unwrap_or_default()
                    ))
            })
            .cloned()
            .collect()
    }

    fn total(&self) -> usize {
        self.app.upgrade().map_or(0, |app| {
            app.with_history(|history| history.map_or(0, |h| h.items().len()))
        })
    }

    fn day_is_over(&self) -> bool {
        *self.filled_on.borrow() != date(now())
    }

    /// Fills the list again, leaving the reader where they were.
    fn refresh(self: &Rc<Self>) {
        let place = Place::of(&self.list, &self.window, &self.scrolled);
        while let Some(row) = self.list.first_child() {
            self.list.remove(&row);
        }
        self.filled_on.replace(date(now()));
        let selected = self.selected();
        let pages = self.selected_pages();
        let count = selected.len() + pages.len();
        let query = self.query();
        let mut day = String::new();
        let (mut said, mut written) = (selected.iter().peekable(), pages.iter().peekable());
        for _ in 0..self.limit.get() {
            // Both are newest first, so the newer of the two next ones is next.
            let page =
                written.next_if(|page| said.peek().is_none_or(|item| page.modified > item.at));
            let (at, row) = if let Some(page) = page {
                (page.modified, self.page_row(page))
            } else if let Some(item) = said.next() {
                (item.at, self.dictation_row(item, &query))
            } else {
                break;
            };
            let this_day = day_label(at);
            if this_day != day {
                self.list.append(&day_row(at));
                day = this_day;
            }
            self.list.append(&row);
        }
        self.more.set_visible(count > self.limit.get());
        let page = match (self.total() + self.found.borrow().len(), count) {
            (0, _) => "empty",
            (_, 0) => "nothing",
            _ => "list",
        };
        let (title, hint) = if self.starred_only.is_active() && query.is_empty() {
            (
                "Nothing starred yet.",
                "Point at anything you said, then press its star.",
            )
        } else {
            ("You never said that.", "Try fewer or different words.")
        };
        self.nothing.set_title(title);
        self.nothing.set_description(Some(hint));
        self.results.set_visible_child_name(page);
        self.refresh_status();
        place.restore(&self.list, &self.scrolled);
    }

    /// The record button starts a note, and stops whatever is recording.
    fn show_record(&self, status: &Status) {
        let recording = *status == Status::Recording;
        let (icon, label) = if recording {
            (STOP_ICON, "Stop")
        } else {
            (MIC_ICON, "Record a note")
        };
        let record = &self.desk.record;
        record.set_icon_name(icon);
        record.set_tooltip_text(Some(label));
        record.update_property(&[gtk::accessible::Property::Label(label)]);
        record.set_visible(!matches!(status, Status::Unavailable(_)));
        record.set_sensitive(matches!(status, Status::Ready(_) | Status::Recording));
        if recording {
            record.add_css_class("live");
        } else {
            record.remove_css_class("live");
        }
    }

    /// What the desk says: yawp's state, and what a first run or a missing
    /// model asks for.
    fn refresh_status(&self) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        let title = |name: &str| models::model(name).map_or(name.to_owned(), |m| m.title.into());
        let desk = &self.desk;
        let status = app.status();
        self.show_record(&status);
        // A search or the star filter is about the list, so the desk steps
        // aside, unless there is a voice to show and stop.
        let listing = !self.query().is_empty() || self.starred_only.is_active();
        let busy = matches!(status, Status::Recording | Status::Transcribing);
        desk.widget.set_visible(busy || !listing);
        // The title bar shares the desk's colour while yawp listens.
        if status == Status::Recording {
            // The words and the stop button are at the top of the page.
            if !self.window.has_css_class("heard") {
                self.scrolled.vadjustment().set_value(0.0);
            }
            self.window.add_css_class("heard");
        } else {
            self.window.remove_css_class("heard");
        }
        match status {
            Status::Loading(model) => desk.show(
                Mode::Resting,
                "Waking up.",
                &format!("Loading {}.", title(&model)),
                None,
            ),
            Status::Ready(model) => desk.show(
                Mode::Resting,
                "Go on, say something.",
                &format!(
                    "Press your shortcut and speak. {}, on this computer.",
                    title(&model)
                ),
                (self.total() == 0).then_some(("Set up a shortcut", "app.shortcut", false)),
            ),
            Status::Recording => {
                let microphone = app.microphone();
                if app.hearing() {
                    let through = microphone
                        .map_or_else(String::new, |name| format!("Hearing you through {name}. "));
                    desk.show(
                        Mode::Listening,
                        LISTENING,
                        &format!("{through}Stop with your shortcut or the button."),
                        None,
                    );
                } else {
                    let name = microphone.unwrap_or_else(|| "The microphone".into());
                    desk.show(
                        Mode::Resting,
                        "Wait for it.",
                        &format!(
                            "{name} gives no sound yet. Earbuds take a moment; if this \
                             stays, the microphone may be muted."
                        ),
                        None,
                    );
                }
            }
            Status::Transcribing => desk.show(
                Mode::Writing,
                "Writing it down.",
                if app.settings().auto_clean {
                    "Turning what you said into text. Auto-clean then tidies it."
                } else {
                    "Turning what you said into text, on this computer."
                },
                None,
            ),
            Status::Unavailable(message) => {
                let none_installed = models::MODELS
                    .iter()
                    .all(|model| !models::installed(model.name).unwrap_or(false))
                    && models::custom_models().is_empty();
                if none_installed {
                    desk.show(
                        Mode::Resting,
                        "Go on, say something.",
                        "yawp types what you say into any window. Your voice never leaves \
                         this computer. To begin, download a speech model.",
                        Some(("Get a model", "app.models", true)),
                    );
                    return;
                }
                // Said in yawp's own words when the reason is known; otherwise the engine's.
                let chosen = app.settings().model;
                let reason = if models::installed(&chosen).unwrap_or(true) {
                    message
                } else {
                    format!("{} isn't downloaded yet.", title(&chosen))
                };
                desk.show(
                    Mode::Off,
                    "Choose a model.",
                    &reason,
                    Some(("Open models", "app.models", true)),
                );
            }
        }
    }

    fn dictation_row(self: &Rc<Self>, item: &Dictation, query: &Query) -> gtk::ListBoxRow {
        let text = gtk::Label::builder()
            .label(&item.text)
            .wrap(true)
            .wrap_mode(pango::WrapMode::WordChar)
            .xalign(0.0)
            .hexpand(true)
            .valign(gtk::Align::Baseline)
            .build();
        text.add_css_class("reading");
        if !query.is_empty() {
            text.set_attributes(Some(&highlights(&item.text, query)));
        }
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
        let to_folder = icon_menu("folder-symbolic", "Move to a folder, as a page");
        let weak = Rc::downgrade(self);
        let said = item.clone();
        folders::offer(
            &to_folder,
            &self.app,
            || None,
            move |folder| {
                if let (Some(inner), Some(folder)) = (weak.upgrade(), folder) {
                    inner.file_away(&said, folder);
                }
            },
        );
        let delete = icon_button("user-trash-symbolic", "Delete");
        let actions = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        actions.add_css_class("actions");
        actions.append(&copy);
        actions.append(&star);
        actions.append(&to_folder);
        actions.append(&delete);
        let row = gtk::ListBoxRow::new();
        row.set_widget_name(&format!("said {}", item.id));
        let block = gtk::Box::new(gtk::Orientation::Horizontal, 20);
        block.add_css_class("dictation");
        block.append(&small(&clock(item.at), "time"));
        block.append(&text);
        block.append(&swap_on_hover(&row, &byline(item), &actions, &to_folder));
        row.set_child(Some(&block));
        row.update_property(&[gtk::accessible::Property::Label(&item.text)]);

        let id = item.id;
        let starred = item.starred;
        let content = item.text.clone();
        let weak = Rc::downgrade(self);
        let copy_text = content.clone();
        super::when_chosen(&row, move || {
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

    /// A page as one row, however often it was spoken into.
    fn page_row(self: &Rc<Self>, page: &Page) -> gtk::ListBoxRow {
        let row = page_row(page, &clock(page.modified), None);
        let path = page.path.clone();
        let weak = Rc::downgrade(self);
        super::when_chosen(&row, move || {
            if let Some(inner) = weak.upgrade() {
                inner.pages.open(&path);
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

    /// Makes a dictation a page in `folder`: it is then there, and not in
    /// history a second time.
    fn file_away(self: &Rc<Self>, item: &Dictation, folder: &str) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        let made = app
            .pages_root()
            .and_then(|root| pages::from_dictation(&root, folder, &item.text, item.at));
        let path = match made {
            Ok(path) => path,
            Err(e) => {
                app.toast(&format!("Could not move it to “{folder}”: {e}"));
                return;
            }
        };
        let written = pages::modified(&path);
        let remove = |path: &std::path::Path| {
            std::fs::remove_file(path)
                .inspect_err(|e| eprintln!("yawp: {} stays: {e}", path.display()))
                .is_ok()
        };
        let id = item.id;
        let Some(removed) = app.change_history(|history| history.remove(id)) else {
            // It is still in history.
            remove(&path);
            return;
        };
        self.read_pages();
        self.refresh();
        // It had left history already, so the page is the only place its words are.
        let Some(removed) = removed else { return };
        let toast = crate::app::plain_toast(&format!("Now a page in “{folder}”"));
        toast.set_button_label(Some("Undo"));
        let weak = Rc::downgrade(self);
        let removed = std::cell::RefCell::new(Some(removed));
        toast.connect_button_clicked(move |_| {
            let Some(inner) = weak.upgrade() else { return };
            let Some(app) = inner.app.upgrade() else {
                return;
            };
            if pages::modified(&path) != written || inner.pages.path().as_ref() == Some(&path) {
                app.toast("The page has been opened or changed since, so it stays");
                return;
            }
            // Back in history first, so the words are never in neither place.
            let Some(item) = removed.take() else { return };
            if app
                .change_history(|history| history.restore(item))
                .is_none()
            {
                return;
            }
            if !remove(&path) {
                app.toast("It is on Home again, but the page could not be deleted");
            }
            inner.read_pages();
            inner.refresh();
        });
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

impl Desk {
    fn new() -> Self {
        let line = VoiceLine::new(360, 132, true);
        line.widget().set_hexpand(true);
        let title = gtk::Label::builder().wrap(true).xalign(0.0).build();
        title.add_css_class("headline");
        let body = gtk::Label::builder()
            .wrap(true)
            .xalign(0.0)
            .max_width_chars(60)
            .halign(gtk::Align::Start)
            .build();
        body.add_css_class("body");
        // After a long pause the headline says yawp is still listening.
        let headline = title.downgrade();
        line.connect_quiet(move |quiet| {
            if let Some(title) = headline.upgrade() {
                title.set_text(if quiet { "Still here." } else { LISTENING });
            }
        });
        let button = gtk::Button::builder().halign(gtk::Align::Start).build();
        let words = gtk::Box::new(gtk::Orientation::Vertical, 0);
        words.set_hexpand(true);
        words.set_valign(gtk::Align::Center);
        words.append(&title);
        words.append(&body);
        words.append(&button);
        // A note is spoken into history, not typed: the shortcut is for typing.
        let record = gtk::Button::builder()
            .icon_name(MIC_ICON)
            .tooltip_text("Record a note")
            .action_name("app.note")
            .valign(gtk::Align::Center)
            .build();
        record.add_css_class("record");
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 24);
        row.append(&words);
        row.append(&record);
        let widget = gtk::Box::new(gtk::Orientation::Vertical, 0);
        widget.add_css_class("desk");
        widget.append(line.widget());
        widget.append(&clamp(&row));
        Self {
            widget,
            line,
            title,
            body,
            record,
            button,
        }
    }

    /// Shows `title` and `body` under the line in `mode`, and the button
    /// `(label, action, primary)` if there is something to do.
    fn show(&self, mode: Mode, title: &str, body: &str, action: Option<(&str, &str, bool)>) {
        self.line.set_mode(mode);
        for mood in ["listening", "writing", "off"] {
            self.widget.remove_css_class(mood);
        }
        match mode {
            Mode::Listening => self.widget.add_css_class("listening"),
            Mode::Writing => self.widget.add_css_class("writing"),
            Mode::Off => self.widget.add_css_class("off"),
            Mode::Resting | Mode::Done => {}
        }
        self.title.set_text(title);
        self.body.set_text(body);
        self.button.set_visible(action.is_some());
        let Some((label, target, primary)) = action else {
            return;
        };
        self.button.set_label(label);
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

/// Where the reader is in the list: how far down, and what the keyboard is on.
/// Every change fills the list anew, and GTK then puts the keyboard on the first
/// thing it finds and scrolls there, so the next click would meet another row.
struct Place {
    scroll: f64,
    focus: Option<Focus>,
}

struct Focus {
    /// The row's name, and its number in case it is gone.
    name: String,
    index: usize,
    /// Which of the row's buttons, counted from the left.
    button: Option<usize>,
}

impl Place {
    fn of(
        list: &gtk::ListBox,
        window: &adw::ApplicationWindow,
        scrolled: &gtk::ScrolledWindow,
    ) -> Self {
        let focused = GtkWindowExt::focus(window).filter(|widget| widget.is_ancestor(list));
        let focus = focused.and_then(|widget| {
            let row = widget
                .ancestor(gtk::ListBoxRow::static_type())
                .and_downcast::<gtk::ListBoxRow>()?;
            let button = (widget != *row.upcast_ref::<gtk::Widget>())
                .then(|| row_buttons(&row).iter().position(WidgetExt::is_focus))
                .flatten();
            Some(Focus {
                name: row.widget_name().into(),
                index: usize::try_from(row.index()).unwrap_or(0),
                button,
            })
        });
        if focus.is_some() {
            GtkWindowExt::set_focus(window, None::<&gtk::Widget>);
        }
        Self {
            scroll: scrolled.vadjustment().value(),
            focus,
        }
    }

    fn restore(self, list: &gtk::ListBox, scrolled: &gtk::ScrolledWindow) {
        let Some(focus) = self.focus else { return };
        let rows: Vec<gtk::ListBoxRow> = children(list.upcast_ref())
            .filter_map(|row| row.downcast().ok())
            .collect();
        let names: Vec<String> = rows.iter().map(|row| row.widget_name().into()).collect();
        let Some(index) = resume_at(&names, &focus.name, focus.index) else {
            return;
        };
        // New rows have no place yet, so scrolling to one would go to the top.
        let viewport = scrolled.child().and_downcast::<gtk::Viewport>();
        if let Some(viewport) = &viewport {
            viewport.set_scroll_to_focus(false);
        }
        let row = rows[index].clone();
        row.grab_focus();
        let scrolled = scrolled.clone();
        // The buttons take the keyboard only once the row, having it, shows them.
        glib::idle_add_local_once(move || {
            // Another row's button would do its work on the wrong dictation.
            if row.widget_name() == focus.name
                && let Some(button) = focus
                    .button
                    .and_then(|n| row_buttons(&row).into_iter().nth(n))
            {
                button.grab_focus();
            }
            scrolled.vadjustment().set_value(self.scroll);
            if let Some(viewport) = viewport {
                viewport.set_scroll_to_focus(true);
            }
        });
    }
}

/// The row to go on from: the one called `name`, or if it is gone, the one now
/// in its place. Days' headings, which have no name of their own, are passed over.
fn resume_at(names: &[String], name: &str, index: usize) -> Option<usize> {
    let is_entry = |at: &usize| names[*at].contains(' ');
    names
        .iter()
        .position(|other| other == name && other.contains(' '))
        .or_else(|| (index..names.len()).find(is_entry))
        .or_else(|| (0..index.min(names.len())).rev().find(is_entry))
}

/// The buttons a row shows under the pointer, from left to right.
fn row_buttons(row: &gtk::ListBoxRow) -> Vec<gtk::Widget> {
    fn find(widget: &gtk::Widget) -> Option<gtk::Widget> {
        if widget.has_css_class("actions") {
            return Some(widget.clone());
        }
        children(widget).find_map(|child| find(&child))
    }
    find(row.upcast_ref()).map_or_else(Vec::new, |actions| children(&actions).collect())
}

fn children(widget: &gtk::Widget) -> impl Iterator<Item = gtk::Widget> + use<> {
    std::iter::successors(widget.first_child(), WidgetExt::next_sibling)
}

/// What a page is called in lists: a journal entry by its day in words.
fn page_name(page: &Page) -> String {
    pages::journal_day(page.folder.as_deref(), &page.title)
        .and_then(|(year, month, day)| {
            let day = glib::DateTime::from_local(year, month, day, 0, 0, 0.0).ok()?;
            let this_year = format(now(), "%Y") == year.to_string();
            let pattern = if this_year {
                "%A %-d %B"
            } else {
                "%A %-d %B %Y"
            };
            day.format(pattern).ok()
        })
        .map_or_else(|| page.title.clone(), String::from)
}

/// A page in a list: `when` it was last written, its name, how it begins and
/// its folder, which gives way to `menu` under the pointer.
pub fn page_row(page: &Page, when: &str, menu: Option<&gtk::MenuButton>) -> gtk::ListBoxRow {
    let name = page_name(page);
    let words = gtk::Box::new(gtk::Orientation::Vertical, 2);
    words.set_hexpand(true);
    let line = |text: &str, class: &str| {
        let label = gtk::Label::builder()
            .label(text)
            .xalign(0.0)
            .ellipsize(pango::EllipsizeMode::End)
            .build();
        label.add_css_class(class);
        label
    };
    words.append(&line(&name, "page-name"));
    if !page.preview.is_empty() {
        words.append(&line(&page.preview, "page-start"));
    }
    let block = gtk::Box::new(gtk::Orientation::Horizontal, 20);
    block.add_css_class("dictation");
    let time = small(when, "time");
    time.set_valign(gtk::Align::Start);
    block.append(&time);
    block.append(&words);
    let place = small(page.folder.as_deref().unwrap_or("Page"), "length");
    place.set_valign(gtk::Align::Start);
    let row = gtk::ListBoxRow::builder().child(&block).build();
    if let Some(menu) = menu {
        let rest = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        rest.set_halign(gtk::Align::End);
        rest.append(&place);
        let actions = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        actions.set_halign(gtk::Align::End);
        actions.add_css_class("actions");
        actions.append(menu);
        block.append(&swap_on_hover(&row, &rest, &actions, menu));
    } else {
        block.append(&place);
    }
    row.set_widget_name(&format!("page {}", page.path.display()));
    row.update_property(&[gtk::accessible::Property::Label(&format!("Page: {name}"))]);
    row
}

/// Keeps `child` to a comfortable reading width.
pub fn clamp(child: &impl IsA<gtk::Widget>) -> adw::Clamp {
    let clamp = adw::Clamp::builder()
        .maximum_size(720)
        .tightening_threshold(600)
        .child(child)
        .build();
    clamp.add_css_class("column");
    clamp
}

/// The name, its "a" thrown back mid-shout (DECISIONS.md D55).
fn wordmark() -> gtk::Box {
    let word = gtk::Box::builder()
        .accessible_role(gtk::AccessibleRole::Img)
        .valign(gtk::Align::Center)
        .build();
    word.add_css_class("wordmark");
    word.update_property(&[gtk::accessible::Property::Label("yawp")]);
    for part in ["y", "a", "wp"] {
        let letters = gtk::Label::builder()
            .label(part)
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        if part == "a" {
            letters.add_css_class("shout");
        }
        word.append(&letters);
    }
    word
}

/// The title bar: the name on the left; search, the star filter and the menu
/// on the right.
struct Header {
    bar: adw::HeaderBar,
    starred_only: gtk::ToggleButton,
}

fn header(search_bar: &gtk::SearchBar) -> Header {
    let header = adw::HeaderBar::builder()
        .title_widget(&gtk::Box::new(gtk::Orientation::Horizontal, 0))
        .build();
    let pages_btn = gtk::Button::builder()
        .label("Pages")
        .tooltip_text("Long-form pages, journal, and AI polish")
        .action_name("app.pages")
        .build();
    pages_btn.add_css_class("flat");
    pages_btn.add_css_class("place");
    header.pack_start(&wordmark());

    let menu = gio::Menu::new();
    let first = gio::Menu::new();
    first.append(Some("New page"), Some("app.new-page"));
    first.append(Some("Pages"), Some("app.pages"));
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
    // Its right edge lines up with the button's, so the menu opens inward and
    // never hangs past the window's edge when the window sits at the screen's.
    let popover = gtk::PopoverMenu::from_model(Some(&menu));
    popover.set_halign(gtk::Align::End);
    let menu_button = gtk::MenuButton::builder()
        .icon_name("open-menu-symbolic")
        .popover(&popover)
        .primary(true)
        .tooltip_text("Menu")
        .valign(gtk::Align::Center)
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
    // With the other places to go, not beside the name, where it read as part of it.
    header.pack_end(&pages_btn);
    Header {
        bar: header,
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
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    line.add_css_class("day");
    line.update_property(&[gtk::accessible::Property::Label(&title)]);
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
        // Tab enters a list only at its first row, so without this the keyboard
        // could not reach the dictations at all.
        .focusable(true)
        .build()
}

/// Small print beside a dictation.
fn small(text: &str, class: &str) -> gtk::Label {
    let label = gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .valign(gtk::Align::Baseline)
        .build();
    label.add_css_class("meta");
    label.add_css_class(class);
    label
}

/// What a row says at its end: a dot if it is starred, and how long it took.
fn byline(item: &Dictation) -> gtk::Box {
    let byline = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    byline.set_halign(gtk::Align::End);
    if item.starred {
        let dot = gtk::Box::builder()
            .valign(gtk::Align::Center)
            .accessible_role(gtk::AccessibleRole::Img)
            .tooltip_text("Starred")
            .build();
        dot.add_css_class("star-dot");
        dot.update_property(&[gtk::accessible::Property::Label("Starred")]);
        byline.append(&dot);
    }
    byline.append(&small(&duration(item.seconds), "length"));
    byline
}

/// Shows `rest` normally and `active` in its place while the pointer or
/// keyboard focus is on `row`: the time gives way to the row's buttons.
/// Shows `rest` at the end of `row`, and `active` under the pointer or while
/// `menu`, which is in it, is open.
fn swap_on_hover(
    row: &gtk::ListBoxRow,
    rest: &gtk::Box,
    active: &gtk::Box,
    menu: &gtk::MenuButton,
) -> gtk::Stack {
    let slot = gtk::Stack::builder()
        .transition_type(gtk::StackTransitionType::Crossfade)
        .transition_duration(120)
        .valign(gtk::Align::Start)
        // Level with the first line of the text beside it.
        .margin_top(4)
        .build();
    slot.add_named(rest, Some("rest"));
    slot.add_named(active, Some("active"));
    let hover = gtk::EventControllerMotion::new();
    let shown = slot.clone();
    hover.connect_enter(move |_, _, _| shown.set_visible_child_name("active"));
    let shown = slot.clone();
    let open = menu.clone();
    hover.connect_leave(move |_| {
        if !open.is_active() {
            shown.set_visible_child_name("rest");
        }
    });
    let shown = slot.clone();
    let over = hover.clone();
    menu.connect_active_notify(move |menu| {
        if !menu.is_active() && !over.contains_pointer() {
            shown.set_visible_child_name("rest");
        }
    });
    row.add_controller(hover);
    let focus = gtk::EventControllerFocus::new();
    let shown = slot.clone();
    focus.connect_contains_focus_notify(move |focus| {
        shown.set_visible_child_name(if focus.contains_focus() {
            "active"
        } else {
            "rest"
        });
    });
    row.add_controller(focus);
    slot
}

pub fn icon_menu(icon: &str, label: &str) -> gtk::MenuButton {
    let button = gtk::MenuButton::builder()
        .icon_name(icon)
        .tooltip_text(label)
        .valign(gtk::Align::Center)
        .build();
    button.add_css_class("flat");
    button.update_property(&[gtk::accessible::Property::Label(label)]);
    button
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
        .valign(gtk::Align::Center)
        .build();
    button.add_css_class("flat");
    button.add_css_class("tool");
    button.update_property(&[gtk::accessible::Property::Label(label)]);
    button
}

/// Background colour behind search matches, readable in light and dark.
fn highlights(text: &str, query: &Query) -> pango::AttrList {
    let (red, green, blue) = if adw::StyleManager::default().is_dark() {
        (0x5c00, 0x4a00, 0x1200)
    } else {
        (0xff00, 0xe800, 0x8f00)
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

fn date(at: i64) -> String {
    format(at, "%Y-%m-%d")
}

fn full_time(at: i64) -> String {
    format(at, "%Y-%m-%d %H:%M")
}

/// When, for a list without day headings.
pub fn day_and_time(at: i64) -> String {
    match day_label(at).as_str() {
        "Today" => clock(at),
        "Yesterday" => "Yesterday".into(),
        _ if format(at, "%Y") == format(now(), "%Y") => format(at, "%-d %b"),
        _ => format(at, "%-d %b %Y"),
    }
}

fn day_label(at: i64) -> String {
    let today = now();
    if date(at) == date(today) {
        "Today".into()
    } else if date(at) == date(today - 24 * 60 * 60) {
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

pub fn plural(count: usize, noun: &str) -> String {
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
    use super::{duration, plural, resume_at};

    #[test]
    fn the_keyboard_stays_where_it_was_when_the_list_is_filled_again() {
        // A day's heading has GTK's own name for a row, without a space.
        let names = |names: &[&str]| names.iter().map(|&n| n.to_owned()).collect::<Vec<_>>();
        let before = ["row", "said 9", "said 8", "row", "page /a b.md", "said 7"];
        // Starred: the same row, though something new came in above it.
        assert_eq!(resume_at(&names(&before), "said 8", 1), Some(2));
        // Deleted: the row that moved up into its place, past a heading.
        let after = names(&["row", "said 9", "row", "page /a b.md", "said 7"]);
        assert_eq!(resume_at(&after, "said 8", 2), Some(3));
        // The last one deleted: the one before it.
        assert_eq!(resume_at(&names(&before[..5]), "said 7", 5), Some(4));
        assert_eq!(resume_at(&[], "said 7", 0), None);
    }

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
