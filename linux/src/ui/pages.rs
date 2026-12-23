//! Long-form Pages: plain Markdown files in a folder you own (or your Obsidian
//! vault), with append-by-voice and on-demand AI Polish (non-destructive, with
//! one-click Revert to your raw spoken draft).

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
    /// Content before the most recent Polish, so the user can always revert.
    before_polish: RefCell<Option<String>>,
    /// Guards programmatic buffer updates from triggering redundant disk writes.
    suppress_save: RefCell<bool>,
    /// Guards async Polish completion against page switches and concurrent edits.
    polish_guard: RefCell<PolishGuard>,
}

#[derive(Debug, Default)]
struct PolishGuard {
    page: u64,
    buffer: u64,
    polish: u64,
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
    fn on_page_changed(&mut self) {
        self.page = self.page.wrapping_add(1);
        self.buffer = self.buffer.wrapping_add(1);
        self.polish = self.polish.wrapping_add(1);
    }

    fn on_buffer_changed(&mut self) {
        self.buffer = self.buffer.wrapping_add(1);
    }

    fn begin_polish(&mut self, path: PathBuf, snapshot: String) -> PolishTicket {
        self.polish = self.polish.wrapping_add(1);
        PolishTicket {
            page: self.page,
            buffer: self.buffer,
            polish: self.polish,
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
        if self.page != ticket.page
            || self.polish != ticket.polish
            || current_path != Some(&ticket.path)
        {
            return PolishDecision::StalePage;
        }
        if self.buffer != ticket.buffer || current_text != ticket.snapshot {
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
            before_polish: RefCell::new(None),
            suppress_save: RefCell::new(false),
            polish_guard: RefCell::new(PolishGuard::default()),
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

    /// Reloads the open page from disk after a voice note is appended to it.
    pub fn reload_if_open(&self, path: &Path) {
        let is_open = self
            .current
            .borrow()
            .as_ref()
            .is_some_and(|open| open == path);
        if !is_open {
            return;
        }
        if let Ok(content) = pages::read(path) {
            self.on_disk.set(pages::modified(path));
            self.forget_polish();
            self.polish_guard.borrow_mut().on_buffer_changed();
            *self.suppress_save.borrow_mut() = true;
            self.buffer.set_text(&content);
            *self.suppress_save.borrow_mut() = false;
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
            this.polish_guard.borrow_mut().on_page_changed();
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
            this.polish_guard.borrow_mut().on_buffer_changed();
            // Reverting now would also throw away what was typed since.
            this.forget_polish();
            this.save(&buffer.text(&buffer.start_iter(), &buffer.end_iter(), false));
        });

        let weak = Rc::downgrade(this);
        this.revert_button.connect_clicked(move |_| {
            let Some(this) = weak.upgrade() else { return };
            let Some(previous) = this.before_polish.take() else {
                return;
            };
            this.polish_guard.borrow_mut().on_buffer_changed();
            *this.suppress_save.borrow_mut() = true;
            this.buffer.set_text(&previous);
            *this.suppress_save.borrow_mut() = false;
            this.save(&previous);
            this.revert_button.set_visible(false);
        });

        let weak = Rc::downgrade(this);
        this.window.connect_close_request(move |_| {
            if let Some(this) = weak.upgrade() {
                this.polish_guard.borrow_mut().on_page_changed();
                if let Some(app) = this.app.upgrade() {
                    app.set_active_page(None);
                }
            }
            glib::Propagation::Proceed
        });
    }

    fn forget_polish(&self) {
        self.before_polish.replace(None);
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
        self.polish_guard.borrow_mut().on_page_changed();
        self.polish_button.set_sensitive(true);
        self.polish_button.set_label("Polish");
        self.on_disk.set(pages::modified(path));
        self.forget_polish();
        self.editor_title.set_text(title);
        self.editor_folder.set_text(folder.unwrap_or(""));
        self.editor_folder.set_visible(folder.is_some());
        *self.suppress_save.borrow_mut() = true;
        self.buffer.set_text(&content);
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

        let ticket = self
            .polish_guard
            .borrow_mut()
            .begin_polish(page_path, full.clone());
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
        match self.polish_guard.borrow().check_completion(
            ticket,
            current_path.as_ref(),
            &current_text,
        ) {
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
                        self.polish_guard.borrow_mut().on_buffer_changed();
                        self.before_polish.replace(Some(ticket.snapshot.clone()));
                        self.revert_button.set_visible(true);
                        *self.suppress_save.borrow_mut() = true;
                        if let Some((start_off, end_off)) = selection {
                            let mut s = self.buffer.iter_at_offset(start_off);
                            let mut e = self.buffer.iter_at_offset(end_off);
                            self.buffer.delete(&mut s, &mut e);
                            self.buffer.insert(&mut s, &edited);
                        } else {
                            self.buffer.set_text(&edited);
                        }
                        *self.suppress_save.borrow_mut() = false;
                        let updated = self
                            .buffer
                            .text(&self.buffer.start_iter(), &self.buffer.end_iter(), false)
                            .to_string();
                        self.save(&updated);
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
        .margin_start(16)
        .margin_end(16)
        .margin_top(8)
        .margin_bottom(8)
        .build();
    folder_label.add_css_class("dim-label");

    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .build();
    list.add_css_class("boxed-list");
    let lib_clamp = adw::Clamp::builder()
        .maximum_size(680)
        .margin_start(16)
        .margin_end(16)
        .margin_bottom(24)
        .child(&list)
        .build();
    let lib_box = gtk::Box::new(gtk::Orientation::Vertical, 4);
    lib_box.append(&folder_label);
    lib_box.append(&lib_clamp);
    let lib_scroll = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(&lib_box)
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
        .icon_name("audio-input-microphone-symbolic")
        .tooltip_text("Record and append a paragraph to this page")
        .action_name("app.note")
        .build();
    record_btn.add_css_class("flat");
    let revert_button = gtk::Button::builder()
        .label("Revert")
        .tooltip_text("Restore text from before the last Polish")
        .visible(false)
        .build();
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
        let mut guard = PolishGuard::default();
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
