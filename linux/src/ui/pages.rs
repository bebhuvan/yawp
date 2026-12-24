//! Long-form Pages: plain Markdown files in a folder you own (or your Obsidian
//! vault), written by voice at the cursor or over a selection, with on-demand AI
//! Polish. The last spoken passage or Polish can be taken back with one click.

use std::{
    cell::{Cell, RefCell},
    path::{Path, PathBuf},
    rc::{Rc, Weak},
    thread,
    time::SystemTime,
};

use adw::prelude::*;
use gtk::glib;

use crate::{app::App, pages, transform};

/// A Pages window (Library <-> Editor) attached to the app.
pub struct PagesWindow {
    app: Weak<App>,
    window: adw::Window,
    stack: gtk::Stack,
    list: gtk::ListBox,
    folder_label: gtk::Label,
    editor_title: gtk::Label,
    editor_folder: gtk::Label,
    buffer: gtk::TextBuffer,
    view: gtk::TextView,
    revert_button: gtk::Button,
    polish_button: gtk::MenuButton,
    current: RefCell<Option<PathBuf>>,
    /// When the open file last changed as far as this window knows.
    on_disk: Cell<Option<SystemTime>>,
    /// The last spoken passage or Polish, until the page is edited again.
    last_change: RefCell<Option<Change>>,
    /// Guards programmatic buffer updates from triggering redundant disk writes.
    suppress_save: RefCell<bool>,
    /// Guards async Polish completion against page switches and concurrent edits.
    polish_guard: PolishGuard,
}

/// What the button beside Polish takes back.
enum Change {
    /// The whole page before it was polished.
    Polished(String),
    /// Spoken words, and what they replaced, at a character offset.
    Spoken {
        start: i32,
        inserted: String,
        replaced: String,
    },
}

/// Where the words being spoken will go: the cursor or selection when recording
/// began. Marks move with the text, so typing meanwhile does not misplace them.
pub struct Landing {
    page: u64,
    start: gtk::TextMark,
    end: gtk::TextMark,
    selected: String,
}

impl Drop for Landing {
    fn drop(&mut self) {
        for mark in [&self.start, &self.end] {
            if let Some(buffer) = mark.buffer() {
                buffer.delete_mark(mark);
            }
        }
    }
}

/// Counts changes, so a reply that took seconds is applied only to the text it
/// was asked for. In cells, because applying one is itself a change.
#[derive(Debug, Default)]
struct PolishGuard {
    page: Cell<u64>,
    buffer: Cell<u64>,
    polish: Cell<u64>,
}

#[derive(Debug, Clone)]
struct PolishTicket {
    page: u64,
    buffer: u64,
    polish: u64,
    path: PathBuf,
    snapshot: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PolishDecision {
    StalePage,
    BufferModified,
    Apply,
}

impl PolishGuard {
    fn on_page_changed(&self) {
        self.page.update(|n| n + 1);
        self.buffer.update(|n| n + 1);
        self.polish.update(|n| n + 1);
    }

    fn on_buffer_changed(&self) {
        self.buffer.update(|n| n + 1);
    }

    fn begin_polish(&self, path: PathBuf, snapshot: String) -> PolishTicket {
        self.polish.update(|n| n + 1);
        PolishTicket {
            page: self.page.get(),
            buffer: self.buffer.get(),
            polish: self.polish.get(),
            path,
            snapshot,
        }
    }

    fn check_completion(
        &self,
        ticket: &PolishTicket,
        current_path: Option<&PathBuf>,
        current_text: &str,
    ) -> PolishDecision {
        if self.page.get() != ticket.page
            || self.polish.get() != ticket.polish
            || current_path != Some(&ticket.path)
        {
            return PolishDecision::StalePage;
        }
        if self.buffer.get() != ticket.buffer || current_text != ticket.snapshot {
            return PolishDecision::BufferModified;
        }
        PolishDecision::Apply
    }
}

impl PagesWindow {
    pub fn new(app: &Rc<App>, parent: Option<&adw::ApplicationWindow>) -> Rc<Self> {
        let window = adw::Window::builder()
            .application(&app.gtk)
            .title("Pages")
            .default_width(780)
            .default_height(720)
            .width_request(380)
            .height_request(420)
            .build();
        if let Some(parent) = parent {
            window.set_transient_for(Some(parent));
        }

        let stack = gtk::Stack::builder()
            .transition_type(gtk::StackTransitionType::SlideLeftRight)
            .build();
        let (lib_view, journal_btn, new_btn, folder_label, list) = build_library_view();
        let (
            ed_view,
            back_btn,
            editor_title,
            editor_folder,
            revert_button,
            polish_button,
            buffer,
            view,
        ) = build_editor_view();
        stack.add_named(&lib_view, Some("library"));
        stack.add_named(&ed_view, Some("editor"));
        window.set_content(Some(&stack));

        let this = Rc::new(Self {
            app: Rc::downgrade(app),
            window,
            stack,
            list,
            folder_label,
            editor_title,
            editor_folder,
            buffer,
            view,
            revert_button,
            polish_button,
            current: RefCell::new(None),
            on_disk: Cell::new(None),
            last_change: RefCell::new(None),
            suppress_save: RefCell::new(false),
            polish_guard: PolishGuard::default(),
        });

        Self::connect(&this, &journal_btn, &new_btn, &back_btn);
        this.refresh_library();
        this
    }

    pub fn present(self: &Rc<Self>) {
        self.refresh_library();
        self.window.present();
    }

    pub fn widget(&self) -> adw::Window {
        self.window.clone()
    }

    /// Remembers the cursor or selection of the open page, for words now being spoken.
    pub fn landing(&self) -> Option<Landing> {
        self.current.borrow().as_ref()?;
        let (start, end) = self.buffer.selection_bounds().unwrap_or_else(|| {
            let cursor = self.buffer.iter_at_mark(&self.buffer.get_insert());
            (cursor, cursor)
        });
        Some(Landing {
            page: self.polish_guard.page.get(),
            selected: self.buffer.text(&start, &end, false).into(),
            start: self.buffer.create_mark(None, &start, false),
            end: self.buffer.create_mark(None, &end, false),
        })
    }

    /// Puts a voice note into `path` if it is the open page: where it was begun,
    /// or at the end if that was not on this page. Returns whether it was open.
    pub fn speak_if_open(&self, path: &Path, landing: Option<&Landing>, note: &str) -> bool {
        if self.current.borrow().as_deref() != Some(path) {
            return false;
        }
        let end_of_page = self.buffer.end_iter();
        let (start, end) = landing
            .filter(|landing| landing.page == self.polish_guard.page.get())
            .map_or((end_of_page, end_of_page), |landing| {
                let start = self.buffer.iter_at_mark(&landing.start);
                let end = self.buffer.iter_at_mark(&landing.end);
                // Only the very words that were selected are replaced.
                if self.buffer.text(&start, &end, false) == landing.selected {
                    (start, end)
                } else {
                    (end, end)
                }
            });
        let offset = |iter: &gtk::TextIter| usize::try_from(iter.offset()).unwrap_or(0);
        let edit = pages::place(&self.text(), offset(&start), offset(&end), note);
        // GTK counts characters in `i32`, so offsets within the buffer always fit.
        let at = |offset: usize| i32::try_from(offset).unwrap_or(i32::MAX);
        let replaced = self.replace(at(edit.start), at(edit.end), &edit.insert);
        self.buffer
            .place_cursor(&self.buffer.iter_at_offset(at(edit.caret)));
        self.offer_undo(Change::Spoken {
            start: at(edit.start),
            inserted: edit.insert,
            replaced,
        });
        true
    }

    fn text(&self) -> String {
        self.buffer
            .text(&self.buffer.start_iter(), &self.buffer.end_iter(), false)
            .into()
    }

    /// Changes part of the page in one step, saves it and returns what was there.
    fn replace(&self, start: i32, end: i32, with: &str) -> String {
        let mut start = self.buffer.iter_at_offset(start);
        let mut end = self.buffer.iter_at_offset(end);
        let replaced = self.buffer.text(&start, &end, false).into();
        self.polish_guard.on_buffer_changed();
        *self.suppress_save.borrow_mut() = true;
        self.buffer.begin_user_action();
        self.buffer.delete(&mut start, &mut end);
        self.buffer.insert(&mut start, with);
        self.buffer.end_user_action();
        *self.suppress_save.borrow_mut() = false;
        self.save(&self.text());
        replaced
    }

    fn take_back(&self) {
        let Some(change) = self.last_change.take() else {
            return;
        };
        self.forget_change();
        match change {
            Change::Polished(previous) => {
                self.replace(0, self.buffer.char_count(), &previous);
            }
            Change::Spoken {
                start,
                inserted,
                replaced,
            } => {
                let length = |text: &str| i32::try_from(text.chars().count()).unwrap_or(i32::MAX);
                self.replace(start, start + length(&inserted), &replaced);
                // Selected again, so it can be spoken over again at once.
                self.buffer.select_range(
                    &self.buffer.iter_at_offset(start + length(&replaced)),
                    &self.buffer.iter_at_offset(start),
                );
            }
        }
    }

    fn connect(
        this: &Rc<Self>,
        journal_btn: &gtk::Button,
        new_btn: &gtk::Button,
        back_btn: &gtk::Button,
    ) {
        let weak = Rc::downgrade(this);
        journal_btn.connect_clicked(move |_| {
            let Some(this) = weak.upgrade() else { return };
            let Some(app) = this.app.upgrade() else {
                return;
            };
            let date = glib::DateTime::now_local()
                .and_then(|d| d.format("%Y-%m-%d"))
                .map_or_else(|_| "today".into(), |s| s.to_string());
            match app
                .pages_root()
                .and_then(|root| pages::today_journal_path(&root, &date))
            {
                Ok(path) => this.open_page(&path, Some("Journal"), &date),
                Err(e) => app.toast(&format!("Could not open journal: {e}")),
            }
        });

        let weak = Rc::downgrade(this);
        new_btn.connect_clicked(move |_| {
            if let Some(this) = weak.upgrade() {
                this.prompt_new_page();
            }
        });

        let weak = Rc::downgrade(this);
        back_btn.connect_clicked(move |_| {
            let Some(this) = weak.upgrade() else { return };
            this.current.replace(None);
            this.polish_guard.on_page_changed();
            this.polish_button.set_sensitive(true);
            this.polish_button.set_label("Polish");
            if let Some(app) = this.app.upgrade() {
                app.set_active_page(None);
            }
            this.refresh_library();
            this.stack.set_visible_child_name("library");
        });

        let weak = Rc::downgrade(this);
        this.buffer.connect_changed(move |buffer| {
            let Some(this) = weak.upgrade() else { return };
            if *this.suppress_save.borrow() {
                return;
            }
            this.polish_guard.on_buffer_changed();
            // Reverting now would also throw away what was typed since.
            this.forget_change();
            this.save(&buffer.text(&buffer.start_iter(), &buffer.end_iter(), false));
        });

        let weak = Rc::downgrade(this);
        this.revert_button.connect_clicked(move |_| {
            if let Some(this) = weak.upgrade() {
                this.take_back();
            }
        });

        let weak = Rc::downgrade(this);
        this.window.connect_close_request(move |_| {
            if let Some(this) = weak.upgrade() {
                this.polish_guard.on_page_changed();
                if let Some(app) = this.app.upgrade() {
                    app.set_active_page(None);
                }
            }
            glib::Propagation::Proceed
        });
    }

    fn offer_undo(&self, change: Change) {
        let (label, tooltip) = match change {
            Change::Polished(_) => ("Revert", "Restore text from before the last Polish"),
            Change::Spoken { .. } => ("Undo", "Take back what you just said"),
        };
        self.last_change.replace(Some(change));
        self.revert_button.set_label(label);
        self.revert_button.set_tooltip_text(Some(tooltip));
        self.revert_button.set_visible(true);
    }

    fn forget_change(&self) {
        self.last_change.replace(None);
        self.revert_button.set_visible(false);
    }

    /// Writes the open page. If another program (a sync tool, another editor) has
    /// changed the file meanwhile, both versions stay: this one goes on as a copy.
    fn save(&self, text: &str) {
        let Some(mut path) = self.current.borrow().clone() else {
            return;
        };
        let app = self.app.upgrade();
        if pages::modified(&path) != self.on_disk.get() {
            path = pages::copy_path(&path);
            self.current.replace(Some(path.clone()));
            let name = path.file_stem().unwrap_or_default().to_string_lossy();
            self.editor_title.set_text(&name);
            if let Some(app) = &app {
                app.set_active_page(Some(path.clone()));
                app.toast(&format!(
                    "This page was changed elsewhere, so your version is now “{name}”."
                ));
            }
        }
        if let Err(e) = pages::write(&path, text)
            && let Some(app) = &app
        {
            app.toast(&format!("Could not save page: {e}"));
        }
        self.on_disk.set(pages::modified(&path));
    }

    fn refresh_library(self: &Rc<Self>) {
        while let Some(child) = self.list.first_child() {
            self.list.remove(&child);
        }
        let Some(app) = self.app.upgrade() else {
            return;
        };
        let Ok(root) = app.pages_root() else {
            return;
        };
        self.folder_label
            .set_text(&format!("Folder: {}", root.display()));
        let found = pages::list(&root).unwrap_or_default();
        if found.is_empty() {
            let row = adw::ActionRow::builder()
                .title("No pages yet")
                .subtitle(
                    "Click Today's journal or + to start a blog post, journal entry, or book chapter.",
                )
                .build();
            self.list.append(&row);
            return;
        }
        for page in found {
            let row = adw::ActionRow::builder()
                .use_markup(false)
                .title(&page.title)
                .subtitle(page.folder.as_deref().unwrap_or("Root"))
                .activatable(true)
                .build();
            row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
            let weak = Rc::downgrade(self);
            let path = page.path;
            let folder = page.folder;
            let title = page.title;
            row.connect_activated(move |_| {
                if let Some(this) = weak.upgrade() {
                    this.open_page(&path, folder.as_deref(), &title);
                }
            });
            self.list.append(&row);
        }
    }

    fn open_page(self: &Rc<Self>, path: &Path, folder: Option<&str>, title: &str) {
        let content = match pages::read(path) {
            Ok(text) => text,
            Err(e) => {
                if let Some(app) = self.app.upgrade() {
                    app.toast(&format!("Could not read page: {e}"));
                }
                return;
            }
        };
        self.current.replace(Some(path.to_owned()));
        self.polish_guard.on_page_changed();
        self.polish_button.set_sensitive(true);
        self.polish_button.set_label("Polish");
        self.on_disk.set(pages::modified(path));
        self.forget_change();
        self.editor_title.set_text(title);
        self.editor_folder.set_text(folder.unwrap_or(""));
        self.editor_folder.set_visible(folder.is_some());
        *self.suppress_save.borrow_mut() = true;
        self.buffer.set_text(&content);
        // Words spoken before the cursor is put anywhere go at the end.
        self.buffer.place_cursor(&self.buffer.end_iter());
        *self.suppress_save.borrow_mut() = false;
        if let Some(app) = self.app.upgrade() {
            app.set_active_page(Some(path.to_owned()));
        }
        self.rebuild_polish_menu();
        self.stack.set_visible_child_name("editor");
        self.view.grab_focus();
    }

    fn rebuild_polish_menu(self: &Rc<Self>) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        let presets = app.settings().presets;
        let popover = gtk::Popover::new();
        let vbox = gtk::Box::new(gtk::Orientation::Vertical, 4);
        vbox.set_margin_top(6);
        vbox.set_margin_bottom(6);
        vbox.set_margin_start(6);
        vbox.set_margin_end(6);
        for preset in presets {
            let btn = gtk::Button::builder()
                .label(&preset.name)
                .halign(gtk::Align::Fill)
                .build();
            btn.add_css_class("flat");
            let weak = Rc::downgrade(self);
            let pop = popover.clone();
            let instruction = preset.instruction;
            btn.connect_clicked(move |_| {
                pop.popdown();
                if let Some(this) = weak.upgrade() {
                    this.run_polish(instruction.clone());
                }
            });
            vbox.append(&btn);
        }
        popover.set_child(Some(&vbox));
        self.polish_button.set_popover(Some(&popover));
    }

    fn run_polish(self: &Rc<Self>, instruction: String) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        let Some(page_path) = self.current.borrow().clone() else {
            return;
        };
        let backend = app.settings().transform;
        let full = self
            .buffer
            .text(&self.buffer.start_iter(), &self.buffer.end_iter(), false)
            .to_string();
        let selection = self.buffer.selection_bounds().map(|(a, b)| {
            (
                a.offset(),
                b.offset(),
                self.buffer.text(&a, &b, false).to_string(),
            )
        });
        let target_text = selection
            .as_ref()
            .map_or_else(|| full.clone(), |(_, _, s)| s.clone());
        if target_text.trim().is_empty() {
            app.toast("Nothing to polish yet.");
            return;
        }

        let ticket = self.polish_guard.begin_polish(page_path, full.clone());
        self.polish_button.set_sensitive(false);
        self.polish_button.set_label("Polishing…");
        let (tx, rx) = async_channel::bounded(1);
        thread::spawn(move || {
            let result = transform::run(&backend, &instruction, &target_text);
            let _ = tx.send_blocking(result);
        });

        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let Ok(result) = rx.recv().await else { return };
            let Some(this) = weak.upgrade() else { return };
            this.finish_polish(
                &ticket,
                selection.map(|(start, end, _)| (start, end)),
                result,
            );
        });
    }

    fn finish_polish(
        self: &Rc<Self>,
        ticket: &PolishTicket,
        selection: Option<(i32, i32)>,
        result: std::io::Result<String>,
    ) {
        let current_path = self.current.borrow().clone();
        let current_text = self
            .buffer
            .text(&self.buffer.start_iter(), &self.buffer.end_iter(), false)
            .to_string();
        match self
            .polish_guard
            .check_completion(ticket, current_path.as_ref(), &current_text)
        {
            PolishDecision::StalePage => {}
            PolishDecision::BufferModified => {
                self.polish_button.set_sensitive(true);
                self.polish_button.set_label("Polish");
                if let Some(app) = self.app.upgrade() {
                    match result {
                        Ok(_) => {
                            app.toast("Page changed while polishing; kept your newer edits.");
                        }
                        Err(e) => app.toast(&format!("Polish failed: {e}")),
                    }
                }
            }
            PolishDecision::Apply => {
                self.polish_button.set_sensitive(true);
                self.polish_button.set_label("Polish");
                match result {
                    Ok(edited) => {
                        let (start, end) = selection.unwrap_or((0, self.buffer.char_count()));
                        self.replace(start, end, &edited);
                        self.offer_undo(Change::Polished(ticket.snapshot.clone()));
                    }
                    Err(e) => {
                        if let Some(app) = self.app.upgrade() {
                            app.toast(&format!("Polish failed: {e}"));
                        }
                    }
                }
            }
        }
    }

    fn prompt_new_page(self: &Rc<Self>) {
        let dialog = adw::AlertDialog::builder()
            .heading("New page")
            .body("Saved as a plain Markdown file in your Pages folder.")
            .close_response("cancel")
            .default_response("create")
            .build();
        let form = gtk::Box::new(gtk::Orientation::Vertical, 8);
        let folder = gtk::Entry::builder()
            .placeholder_text("Folder (optional, e.g. Book, Blog, Journal)")
            .build();
        let title = gtk::Entry::builder()
            .placeholder_text("Title (e.g. Chapter 1)")
            .activates_default(true)
            .build();
        form.append(&folder);
        form.append(&title);
        dialog.set_extra_child(Some(&form));
        dialog.add_responses(&[("cancel", "Cancel"), ("create", "Create")]);
        dialog.set_response_appearance("create", adw::ResponseAppearance::Suggested);

        let weak = Rc::downgrade(self);
        dialog.connect_response(Some("create"), move |_, _| {
            let Some(this) = weak.upgrade() else { return };
            let Some(app) = this.app.upgrade() else {
                return;
            };
            let folder_text = folder.text().to_string();
            let title_text = title.text().to_string();
            let folder_opt = (!folder_text.trim().is_empty()).then_some(folder_text.trim());
            match app
                .pages_root()
                .and_then(|root| pages::page_path(&root, folder_opt, &title_text))
                .and_then(|path| {
                    if !path.exists() {
                        pages::write(&path, &format!("# {}\n\n", title_text.trim()))?;
                    }
                    Ok(path)
                }) {
                Ok(path) => this.open_page(&path, folder_opt, title_text.trim()),
                Err(e) => app.toast(&format!("Could not create page: {e}")),
            }
        });
        dialog.present(Some(&self.window));
    }
}

fn build_library_view() -> (
    adw::ToolbarView,
    gtk::Button,
    gtk::Button,
    gtk::Label,
    gtk::ListBox,
) {
    let lib_bar = adw::HeaderBar::new();
    let journal_btn = gtk::Button::builder()
        .label("Today's journal")
        .tooltip_text("Open or create Journal/YYYY-MM-DD.md")
        .build();
    journal_btn.add_css_class("line");
    let new_btn = gtk::Button::builder()
        .icon_name("document-new-symbolic")
        .tooltip_text("New page")
        .build();
    new_btn.add_css_class("flat");
    lib_bar.pack_start(&journal_btn);
    lib_bar.pack_end(&new_btn);

    let folder_label = gtk::Label::builder()
        .xalign(0.0)
        .ellipsize(gtk::pango::EllipsizeMode::Start)
        .margin_top(8)
        .margin_bottom(8)
        .build();
    folder_label.add_css_class("dim-label");

    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .build();
    list.add_css_class("boxed-list");
    let lib_box = gtk::Box::new(gtk::Orientation::Vertical, 4);
    lib_box.append(&folder_label);
    lib_box.append(&list);
    let lib_clamp = adw::Clamp::builder()
        .maximum_size(680)
        .margin_start(16)
        .margin_end(16)
        .margin_bottom(24)
        .child(&lib_box)
        .build();
    let lib_scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(&lib_clamp)
        .build();
    let lib_view = adw::ToolbarView::new();
    lib_view.add_top_bar(&lib_bar);
    lib_view.set_content(Some(&lib_scroll));
    (lib_view, journal_btn, new_btn, folder_label, list)
}

fn build_editor_view() -> (
    adw::ToolbarView,
    gtk::Button,
    gtk::Label,
    gtk::Label,
    gtk::Button,
    gtk::MenuButton,
    gtk::TextBuffer,
    gtk::TextView,
) {
    let ed_bar = adw::HeaderBar::new();
    let back_btn = gtk::Button::builder()
        .icon_name("go-previous-symbolic")
        .tooltip_text("Back to pages")
        .build();
    let title_box = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let editor_title = gtk::Label::builder().xalign(0.5).build();
    editor_title.add_css_class("heading");
    let editor_folder = gtk::Label::builder().xalign(0.5).build();
    editor_folder.add_css_class("caption");
    editor_folder.add_css_class("dim-label");
    title_box.append(&editor_title);
    title_box.append(&editor_folder);
    ed_bar.set_title_widget(Some(&title_box));

    let record_btn = gtk::Button::builder()
        .icon_name(super::MIC_ICON)
        .tooltip_text("Speak at the cursor, or over a selection to replace it")
        .action_name("app.note")
        .build();
    record_btn.add_css_class("flat");
    let revert_button = gtk::Button::builder().visible(false).build();
    revert_button.add_css_class("flat");
    let polish_button = gtk::MenuButton::builder()
        .label("Polish")
        .tooltip_text("Run an AI edit on the selected text or the whole page")
        .build();
    polish_button.add_css_class("line");
    ed_bar.pack_start(&back_btn);
    ed_bar.pack_end(&polish_button);
    ed_bar.pack_end(&revert_button);
    ed_bar.pack_end(&record_btn);

    let buffer = gtk::TextBuffer::new(None);
    let view = gtk::TextView::builder()
        .buffer(&buffer)
        .wrap_mode(gtk::WrapMode::WordChar)
        .top_margin(24)
        .bottom_margin(48)
        .left_margin(24)
        .right_margin(24)
        .vexpand(true)
        .build();
    view.add_css_class("page-editor");
    let ed_clamp = adw::Clamp::builder().maximum_size(700).child(&view).build();
    let ed_scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(&ed_clamp)
        .build();
    let ed_view = adw::ToolbarView::new();
    ed_view.add_top_bar(&ed_bar);
    ed_view.set_content(Some(&ed_scroll));
    (
        ed_view,
        back_btn,
        editor_title,
        editor_folder,
        revert_button,
        polish_button,
        buffer,
        view,
    )
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{PolishDecision, PolishGuard};

    #[test]
    fn polish_guard_rejects_stale_page_switches_and_concurrent_edits() {
        let guard = PolishGuard::default();
        let page_a = PathBuf::from("/tmp/pages/a.md");
        let page_b = PathBuf::from("/tmp/pages/b.md");

        // Case 1: unmodified same page applies cleanly.
        let ticket = guard.begin_polish(page_a.clone(), "raw draft".into());
        assert_eq!(
            guard.check_completion(&ticket, Some(&page_a), "raw draft"),
            PolishDecision::Apply
        );

        // Case 2: user edits or appends voice note while Polish is in flight.
        let ticket = guard.begin_polish(page_a.clone(), "raw draft".into());
        guard.on_buffer_changed();
        assert_eq!(
            guard.check_completion(&ticket, Some(&page_a), "raw draft\n\nnew voice note"),
            PolishDecision::BufferModified
        );

        // Case 3: user switches to page B while Polish for page A is in flight.
        let ticket = guard.begin_polish(page_a.clone(), "raw draft".into());
        guard.on_page_changed();
        assert_eq!(
            guard.check_completion(&ticket, Some(&page_b), "page b text"),
            PolishDecision::StalePage
        );

        // Case 4: user leaves page A and returns to page A before Polish finishes.
        let ticket = guard.begin_polish(page_a.clone(), "raw draft".into());
        guard.on_page_changed(); // back to library
        guard.on_page_changed(); // reopen page A
        assert_eq!(
            guard.check_completion(&ticket, Some(&page_a), "raw draft"),
            PolishDecision::StalePage
        );
    }
}
