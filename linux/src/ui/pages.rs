//! Long-form Pages: plain Markdown files in a folder you own (or your Obsidian
//! vault), written by voice at the cursor or over a selection, with on-demand AI
//! Polish. The last spoken passage or Polish can be taken back with one click.
//!
//! The list and the editor are two pages of the main window, each filling it.

use std::{
    cell::{Cell, RefCell},
    collections::HashSet,
    path::{Path, PathBuf},
    rc::{Rc, Weak},
    thread,
    time::{Duration, SystemTime},
};

use adw::prelude::*;
use gtk::{gio, glib, pango};
use yawp_core::{Correction, Passage, corrections};

use super::{
    MIC_ICON, STOP_ICON, folders,
    voice::{Mode, VoiceLine},
    window::{icon_menu, page_row},
};
use crate::{
    app::{App, Status},
    pages, transform,
};

/// Names of the window's pages.
pub const LIBRARY: &str = "pages";
pub const EDITOR: &str = "page";

/// How long typing pauses before the page is written to disk.
const SAVE_AFTER: Duration = Duration::from_millis(400);

/// How long typing pauses before a corrected name is taken as finished.
const CORRECTED_AFTER: Duration = Duration::from_millis(1500);

/// Where an open page is kept. Shared with the words still being spoken for it,
/// so they follow it when it is renamed. `None` once it is deleted.
type Place = Rc<RefCell<Option<PathBuf>>>;

/// The list of pages, and the editor.
pub struct Pages {
    app: Weak<App>,
    nav: adw::NavigationView,
    library: Library,
    /// The folder the list is showing; all pages when `None`.
    folder: RefCell<Option<String>>,
    editor: Editor,
    current: RefCell<Option<Place>>,
    /// When the open file last changed as far as this window knows.
    on_disk: Cell<Option<SystemTime>>,
    /// Typed and not yet written.
    unsaved: Cell<bool>,
    /// Counts edits, so only the last of a run is written.
    edits: Cell<u64>,
    /// The last spoken passage or Polish, until the page is edited again.
    last_change: RefCell<Option<Change>>,
    /// The page as it was when words were last spoken into it, to see what is corrected.
    /// Kept until something other than typing changes the page.
    spoken: RefCell<Option<Passage>>,
    /// Corrections offered since yawp started. Each is offered once.
    offered: RefCell<HashSet<(String, String)>>,
    /// Set while yawp itself changes the text, which it saves its own way.
    own_edit: Cell<bool>,
    /// Guards async Polish completion against page switches and concurrent edits.
    polish_guard: PolishGuard,
}

/// The list of pages.
struct Library {
    list: gtk::ListBox,
    /// One button for each folder, and one for all pages.
    folders: gtk::Box,
    place: gtk::Label,
    rename: gtk::Button,
    delete: gtk::Button,
    journal: gtk::Button,
    new: gtk::Button,
}

struct Editor {
    title: gtk::Entry,
    folder: gtk::MenuButton,
    buffer: gtk::TextBuffer,
    view: gtk::TextView,
    hint: gtk::Label,
    record: gtk::Button,
    revert: gtk::Button,
    polish: gtk::MenuButton,
    delete: gtk::Button,
    strip: gtk::Revealer,
    line: VoiceLine,
    heard: gtk::Label,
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

/// Where the words being spoken will go: the page, and the cursor or selection in
/// it, when recording began. Marks move with the text, so typing meanwhile does
/// not misplace them.
pub struct Landing {
    place: Place,
    visit: u64,
    start: gtk::TextMark,
    end: gtk::TextMark,
    selected: String,
    /// The title and all the text then.
    before: String,
    /// Whether the page had a file then.
    on_disk: bool,
}

impl Landing {
    /// The page's file, unless it was deleted meanwhile.
    pub fn path(&self) -> Option<PathBuf> {
        self.place.borrow().clone()
    }

    /// The file that `words` go to once the page is closed. `None` when it was
    /// deleted meanwhile, by yawp or another program.
    pub fn file(&self, words: &str) -> Option<PathBuf> {
        let path = self.path()?;
        if self.on_disk {
            return path.exists().then_some(path);
        }
        // Left without a word or a name, it is only a folder; see `leave`.
        if path.extension().is_none_or(|ext| ext != "md") {
            return Some(pages::free_path(&path, &pages::title_from(words)));
        }
        Some(path)
    }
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

    fn begin_polish(&self, snapshot: String) -> PolishTicket {
        self.polish.update(|n| n + 1);
        PolishTicket {
            page: self.page.get(),
            buffer: self.buffer.get(),
            polish: self.polish.get(),
            snapshot,
        }
    }

    fn check_completion(&self, ticket: &PolishTicket, current_text: &str) -> PolishDecision {
        if self.page.get() != ticket.page || self.polish.get() != ticket.polish {
            return PolishDecision::StalePage;
        }
        if self.buffer.get() != ticket.buffer || current_text != ticket.snapshot {
            return PolishDecision::BufferModified;
        }
        PolishDecision::Apply
    }
}

impl Pages {
    /// Adds the list and the editor to `nav`.
    pub fn new(app: &Weak<App>, nav: &adw::NavigationView) -> Rc<Self> {
        let (list, library) = Library::new();
        let (page, editor) = Editor::new();
        nav.add(&list);
        nav.add(&page);
        let this = Rc::new(Self {
            app: app.clone(),
            nav: nav.clone(),
            library,
            folder: RefCell::new(None),
            editor,
            current: RefCell::new(None),
            on_disk: Cell::new(None),
            unsaved: Cell::new(false),
            edits: Cell::new(0),
            last_change: RefCell::new(None),
            spoken: RefCell::new(None),
            offered: RefCell::default(),
            own_edit: Cell::new(false),
            polish_guard: PolishGuard::default(),
        });
        Self::connect(&this);
        this.connect_folders();
        this
    }

    fn showing(&self, tag: &str) -> bool {
        self.nav
            .visible_page()
            .and_then(|page| page.tag())
            .is_some_and(|visible| visible == tag)
    }

    /// Shows the list of pages, leaving a page that is open.
    pub fn show_library(self: &Rc<Self>) {
        if self.showing(LIBRARY) {
            return;
        }
        let opened = self
            .nav
            .navigation_stack()
            .iter::<adw::NavigationPage>()
            .flatten()
            .any(|page| page.tag().is_some_and(|tag| tag == LIBRARY));
        if opened {
            self.nav.pop_to_tag(LIBRARY);
        } else {
            self.nav.pop_to_tag(super::window::HOME);
            self.nav.push_by_tag(LIBRARY);
        }
    }

    /// Fills the list again; its folder may have changed.
    pub fn refresh_library(self: &Rc<Self>) {
        let list = &self.library.list;
        while let Some(child) = list.first_child() {
            list.remove(&child);
        }
        let Some(app) = self.app.upgrade() else {
            return;
        };
        let found = app
            .pages_root()
            .and_then(|root| Ok((pages::folders(&root)?, pages::list(&root)?, root)));
        let found = match found {
            Ok((folders, mut found, root)) => {
                self.show_folders(&root, &folders);
                if let Some(folder) = self.folder.borrow().as_ref() {
                    found.retain(|page| page.folder.as_ref() == Some(folder));
                    if folder == pages::JOURNAL {
                        pages::sort_journal(&mut found);
                    }
                }
                found
            }
            Err(e) => {
                app.toast(&format!("Your pages could not be read: {e}"));
                return;
            }
        };
        if found.is_empty() {
            let empty = gtk::Label::builder()
                .label(match self.folder.borrow().as_deref() {
                    Some(pages::JOURNAL) => {
                        "Your journal keeps a page for each day. Press Today's journal to begin."
                    }
                    Some(_) => "Nothing in this folder yet. Start a page here, or move one in.",
                    None => {
                        "A page is for something longer: a post, an essay, a chapter. Start one and talk."
                    }
                })
                .wrap(true)
                .xalign(0.0)
                .build();
            empty.add_css_class("empty");
            list.append(
                &gtk::ListBoxRow::builder()
                    .child(&empty)
                    .activatable(false)
                    .build(),
            );
        }
        for page in found {
            let when = super::window::day_and_time(page.modified);
            let to_folder = icon_menu("folder-symbolic", "Move to a folder");
            let weak = Rc::downgrade(self);
            let (folder, path) = (page.folder.clone(), page.path.clone());
            folders::offer(
                &to_folder,
                &self.app,
                move || folder.clone(),
                move |folder| {
                    if let Some(this) = weak.upgrade() {
                        this.move_page(&path, folder);
                        this.refresh_library();
                    }
                },
            );
            let row = page_row(&page, &when, Some(&to_folder));
            let weak = Rc::downgrade(self);
            super::when_chosen(&row, move || {
                if let Some(this) = weak.upgrade() {
                    this.open(&page.path);
                }
            });
            list.append(&row);
        }
    }

    /// The row of folders over the list, and where the pages in it are.
    fn show_folders(self: &Rc<Self>, root: &Path, folders: &[String]) {
        // It may have been renamed or deleted in another program.
        self.folder
            .borrow_mut()
            .take_if(|shown| *shown != pages::JOURNAL && !folders.contains(shown));
        let shown = self.folder.borrow().clone();
        let library = &self.library;
        let place = shown
            .as_ref()
            .map_or_else(|| root.to_owned(), |folder| root.join(folder));
        library.place.set_text(&format!(
            "Kept as plain Markdown files in {}",
            shortened(&place)
        ));
        // Under another name, Today's journal would no longer find it.
        let own = shown.as_ref().is_some_and(|shown| shown != pages::JOURNAL);
        library.rename.set_visible(own);
        library.delete.set_visible(own);

        while let Some(child) = library.folders.first_child() {
            library.folders.remove(&child);
        }
        let add = |label: &str, folder: Option<String>| {
            let button = gtk::Button::with_label(label);
            button.add_css_class("folder");
            if shown == folder {
                button.add_css_class("shown");
                button.update_state(&[gtk::accessible::State::Selected(Some(true))]);
            }
            let weak = Rc::downgrade(self);
            button.connect_clicked(move |_| {
                if let Some(this) = weak.upgrade() {
                    this.show_folder(folder.clone());
                }
            });
            library.folders.append(&button);
        };
        add("All pages", None);
        // Always there, so the entries are never hidden behind today's.
        add(pages::JOURNAL, Some(pages::JOURNAL.to_owned()));
        for folder in folders.iter().filter(|folder| *folder != pages::JOURNAL) {
            add(folder, Some(folder.clone()));
        }
        let new = gtk::Button::with_label("New folder…");
        new.add_css_class("folder");
        new.add_css_class("new");
        let weak = Rc::downgrade(self);
        new.connect_clicked(move |_| {
            let Some(this) = weak.upgrade() else { return };
            let weak = weak.clone();
            folders::create(&this.nav, &this.app, move |made| {
                if let Some(this) = weak.upgrade() {
                    this.show_folder(Some(made.to_owned()));
                }
            });
        });
        library.folders.append(&new);
    }

    fn show_folder(self: &Rc<Self>, folder: Option<String>) {
        self.folder.replace(folder);
        // After the click that asked for it, whose button this replaces.
        let weak = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            let Some(this) = weak.upgrade() else { return };
            this.refresh_library();
            // The keyboard goes on from the folder just chosen, whose button is new.
            let mut button = this.library.folders.first_child();
            while let Some(folder) = button {
                if folder.has_css_class("shown") {
                    folder.grab_focus();
                    break;
                }
                button = folder.next_sibling();
            }
        });
    }

    fn connect_folders(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.library.rename.connect_clicked(move |_| {
            let Some(this) = weak.upgrade() else { return };
            let Some(folder) = this.folder.borrow().clone() else {
                return;
            };
            let weak = weak.clone();
            folders::rename(&this.nav, &this.app, &folder, move |now| {
                if let Some(this) = weak.upgrade() {
                    this.show_folder(Some(now.to_owned()));
                }
            });
        });
        let weak = Rc::downgrade(self);
        self.library.delete.connect_clicked(move |_| {
            let Some(this) = weak.upgrade() else { return };
            let Some(folder) = this.folder.borrow().clone() else {
                return;
            };
            let weak = weak.clone();
            // If it could not be deleted it is still there, and still shown.
            folders::delete(&this.nav, &this.app, &folder, move || {
                if let Some(this) = weak.upgrade() {
                    this.refresh_library();
                }
            });
        });

        let (now, then) = (Rc::downgrade(self), Rc::downgrade(self));
        folders::offer(
            &self.editor.folder,
            &self.app,
            move || now.upgrade().and_then(|this| this.folder_of(&this.path()?)),
            move |folder| {
                let Some(this) = then.upgrade() else { return };
                // Its name and words first, so nothing is written to the old place.
                this.commit_title();
                if !this.flush() {
                    return;
                }
                if let Some(moved) = this.path().and_then(|path| this.move_page(&path, folder)) {
                    this.set_path(moved.clone());
                    this.on_disk.set(pages::modified(&moved));
                    this.show_name(&moved);
                    this.write_in(true);
                }
            },
        );
    }

    /// Moves a page into `folder`, or out of any. Returns where it is now.
    fn move_page(&self, path: &Path, folder: Option<&str>) -> Option<PathBuf> {
        let app = self.app.upgrade()?;
        match app
            .pages_root()
            .and_then(|root| pages::move_page(&root, path, folder))
        {
            Ok(moved) => Some(moved),
            Err(e) => {
                app.toast(&format!("Could not move the page: {e}"));
                None
            }
        }
    }

    /// The folder a page is in, if any.
    fn folder_of(&self, path: &Path) -> Option<String> {
        let root = self.app.upgrade()?.pages_root().ok()?;
        let dir = path.parent().filter(|dir| *dir != root)?;
        Some(dir.file_name()?.to_string_lossy().into_owned())
    }

    /// Opens a page nobody has named yet, ready to type or speak. Its file is
    /// made with its first words, so looking in and leaving creates nothing.
    pub fn create(self: &Rc<Self>) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        // From the list, a page starts in the folder being looked at.
        let folder = self
            .folder
            .borrow()
            .clone()
            .filter(|_| self.showing(LIBRARY));
        match app.pages_root() {
            Ok(root) => {
                let dir = folder.map_or_else(|| root.clone(), |folder| root.join(folder));
                self.open(&pages::free_path(&dir, pages::UNTITLED));
            }
            Err(e) => app.toast(&format!("Could not start a page: {e}")),
        }
    }

    pub fn open(self: &Rc<Self>, path: &Path) {
        self.leave();
        let content = match pages::read(path) {
            Ok(text) => text,
            Err(e) => {
                if let Some(app) = self.app.upgrade() {
                    app.toast(&format!("Could not read page: {e}"));
                }
                return;
            }
        };
        self.current
            .replace(Some(Rc::new(RefCell::new(Some(path.to_owned())))));
        self.polish_guard.on_page_changed();
        self.reset_polish_button();
        self.show_name(path);
        self.show_text(path, &content);
        // Words spoken before the cursor is put anywhere go at the end.
        let buffer = &self.editor.buffer;
        buffer.place_cursor(&buffer.end_iter());
        self.rebuild_polish_menu();
        self.refresh_status();
        if !self.showing(EDITOR) {
            self.nav.push_by_tag(EDITOR);
        }
        // A new page starts at its name; Enter goes on to the text.
        self.write_in(path.exists());
    }

    /// Puts the cursor in the page's text, or in its title. Arriving here, the
    /// window first gives the title the focus with all of it selected, and the
    /// next key would replace the page's name; so this comes after that.
    fn write_in(self: &Rc<Self>, text: bool) {
        let weak = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            let Some(this) = weak.upgrade() else { return };
            if text {
                this.editor.title.select_region(0, 0);
                this.editor.view.grab_focus();
            } else {
                this.editor.title.grab_focus();
            }
        });
    }

    /// Writes what is unsaved and lets go of the open page.
    pub fn leave(&self) {
        let Some(path) = self.path() else {
            self.current.replace(None);
            return;
        };
        self.commit_title();
        self.flush();
        // Going back right after correcting a name counts too.
        self.offer_corrections();
        // A page with only a name is kept too, if it was the user who named it.
        let path = self.path().unwrap_or(path);
        if !path.exists()
            && !pages::is_untitled(&stem(&path))
            && pages::journal_day(self.folder_of(&path).as_deref(), &stem(&path)).is_none()
            && self.on_disk.get().is_none()
            && let Err(e) = pages::write(&path, "")
            && let Some(app) = self.app.upgrade()
        {
            app.toast(&format!("Could not save page: {e}"));
        }
        // The next new page gets the same name, and words still coming for this one must not
        // end up there. So only its folder is kept.
        if self.on_disk.get().is_none()
            && !path.exists()
            && pages::is_untitled(&stem(&path))
            && let Some(dir) = path.parent()
        {
            self.set_path(dir.to_owned());
        }
        self.current.replace(None);
        self.polish_guard.on_page_changed();
        self.forget_change();
    }

    /// The open page's file.
    pub fn path(&self) -> Option<PathBuf> {
        self.current
            .borrow()
            .as_ref()
            .and_then(|place| place.borrow().clone())
    }

    fn set_path(&self, path: PathBuf) {
        if let Some(place) = self.current.borrow().as_ref() {
            place.replace(Some(path));
        }
    }

    fn show_name(&self, path: &Path) {
        let name = stem(path);
        // The empty field says "Untitled" itself, and is ready to be filled in.
        let shown = if pages::is_untitled(&name) { "" } else { &name };
        // Setting it moves the cursor to its start, so only when it differs.
        if self.editor.title.text() != shown {
            self.editor.title.set_text(shown);
        }
        let folder = self.folder_of(path);
        self.editor
            .folder
            .set_label(folder.as_deref().unwrap_or("Add to a folder"));
    }

    /// Fills the editor with what is on disk.
    fn show_text(&self, path: &Path, content: &str) {
        self.on_disk.set(pages::modified(path));
        self.unsaved.set(false);
        self.forget_change();
        self.spoken.replace(None);
        self.own_edit.set(true);
        self.editor.buffer.set_text(content);
        self.own_edit.set(false);
    }

    /// Takes up changes another program made to the open page, unless there is
    /// typing here that they do not have.
    pub fn catch_up(&self) {
        let Some(path) = self.path() else { return };
        let on_disk = pages::modified(&path);
        if self.unsaved.get() || on_disk.is_none() || on_disk == self.on_disk.get() {
            return;
        }
        let Ok(content) = pages::read(&path) else {
            return;
        };
        let buffer = &self.editor.buffer;
        let cursor = buffer.iter_at_mark(&buffer.get_insert()).offset();
        self.polish_guard.on_buffer_changed();
        self.show_text(&path, &content);
        buffer.place_cursor(&buffer.iter_at_offset(cursor.min(buffer.char_count())));
    }

    /// Remembers the cursor or selection of the open page, for words now being spoken.
    pub fn landing(&self) -> Option<Landing> {
        let place = self.current.borrow().clone()?;
        let buffer = &self.editor.buffer;
        let (start, end) = buffer.selection_bounds().unwrap_or_else(|| {
            let cursor = buffer.iter_at_mark(&buffer.get_insert());
            (cursor, cursor)
        });
        Some(Landing {
            place,
            visit: self.polish_guard.page.get(),
            selected: buffer.text(&start, &end, false).into(),
            before: self.everything(),
            on_disk: self.on_disk.get().is_some(),
            start: buffer.create_mark(None, &start, false),
            end: buffer.create_mark(None, &end, false),
        })
    }

    /// Puts a voice note where it was begun, if its page is still open. Returns
    /// whether the page now holds it on disk, or `None` when it is not open.
    pub fn speak(self: &Rc<Self>, landing: &Landing, note: &str) -> Option<bool> {
        let buffer = &self.editor.buffer;
        let (start, end) = if landing.visit == self.polish_guard.page.get() {
            let start = buffer.iter_at_mark(&landing.start);
            let end = buffer.iter_at_mark(&landing.end);
            // Only the very words that were selected are replaced.
            if buffer.text(&start, &end, false) == landing.selected {
                (start, end)
            } else {
                (end, end)
            }
        } else if self.path().is_some() && self.path() == landing.path() {
            // Left and opened again meanwhile: its place is no longer known.
            (buffer.end_iter(), buffer.end_iter())
        } else {
            return None;
        };
        let offset = |iter: &gtk::TextIter| usize::try_from(iter.offset()).unwrap_or(0);
        let edit = pages::place(&self.text(), offset(&start), offset(&end), note);
        // Corrections to what was said before are looked for now, or never.
        self.offer_corrections();
        // GTK counts characters in `i32`, so offsets within the buffer always fit.
        let at = |offset: usize| i32::try_from(offset).unwrap_or(i32::MAX);
        let (replaced, saved) = self.replace(at(edit.start), at(edit.end), &edit.insert);
        let spoken = at(edit.start + edit.insert.chars().count());
        let (from, to) = (
            buffer.iter_at_offset(at(edit.start)),
            buffer.iter_at_offset(spoken),
        );
        self.spoken.replace(Some(Passage {
            before: buffer.text(&buffer.start_iter(), &from, false).into(),
            spoken: edit.insert.clone(),
            after: buffer.text(&to, &buffer.end_iter(), false).into(),
        }));
        buffer.place_cursor(&buffer.iter_at_offset(at(edit.caret)));
        self.show_cursor();
        self.offer_undo(Change::Spoken {
            start: at(edit.start),
            inserted: edit.insert,
            replaced,
        });
        Some(saved)
    }

    /// Whether the user is in the text of a page: what they say, even with the
    /// shortcut for typing, then goes there by the page's own rules, with Undo.
    pub fn writing(&self) -> bool {
        self.path().is_some()
            && self.editor.view.has_focus()
            && self
                .nav
                .root()
                .and_downcast::<gtk::Window>()
                .is_some_and(|window| window.is_active())
    }

    /// Whether `text` has come into the page since `landing`, in its words or its
    /// title: the shortcut types into whatever is focused, which may be the page.
    pub fn took_in(&self, landing: &Landing, text: &str) -> bool {
        landing.visit == self.polish_guard.page.get()
            && self.everything().matches(text).count() > landing.before.matches(text).count()
    }

    fn everything(&self) -> String {
        format!("{}\n{}", self.editor.title.text(), self.text())
    }

    fn text(&self) -> String {
        let buffer = &self.editor.buffer;
        buffer
            .text(&buffer.start_iter(), &buffer.end_iter(), false)
            .into()
    }

    fn show_cursor(&self) {
        let view = &self.editor.view;
        view.scroll_to_mark(&self.editor.buffer.get_insert(), 0.1, false, 0.0, 0.0);
    }

    /// Changes part of the page in one step and saves it. Returns what was there
    /// and whether it could be saved.
    fn replace(&self, start: i32, end: i32, with: &str) -> (String, bool) {
        let buffer = &self.editor.buffer;
        let mut start = buffer.iter_at_offset(start);
        let mut end = buffer.iter_at_offset(end);
        let replaced = buffer.text(&start, &end, false).into();
        self.polish_guard.on_buffer_changed();
        self.spoken.replace(None);
        self.own_edit.set(true);
        buffer.begin_user_action();
        buffer.delete(&mut start, &mut end);
        buffer.insert(&mut start, with);
        buffer.end_user_action();
        self.own_edit.set(false);
        self.unsaved.set(true);
        (replaced, self.flush())
    }

    fn take_back(&self) {
        let Some(change) = self.last_change.take() else {
            return;
        };
        self.forget_change();
        let buffer = &self.editor.buffer;
        match change {
            Change::Polished(previous) => {
                self.replace(0, buffer.char_count(), &previous);
            }
            Change::Spoken {
                start,
                inserted,
                replaced,
            } => {
                let length = |text: &str| i32::try_from(text.chars().count()).unwrap_or(i32::MAX);
                self.replace(start, start + length(&inserted), &replaced);
                // Selected again, so it can be spoken over again at once.
                buffer.select_range(
                    &buffer.iter_at_offset(start + length(&replaced)),
                    &buffer.iter_at_offset(start),
                );
            }
        }
        self.show_cursor();
        self.editor.view.grab_focus();
    }

    fn connect(this: &Rc<Self>) {
        let on_click = |button: &gtk::Button, run: fn(&Rc<Self>)| {
            let weak = Rc::downgrade(this);
            button.connect_clicked(move |_| {
                if let Some(this) = weak.upgrade() {
                    run(&this);
                }
            });
        };
        on_click(&this.library.journal, Self::open_journal);
        on_click(&this.library.new, Self::create);
        on_click(&this.editor.revert, |this| this.take_back());
        on_click(&this.editor.delete, Self::confirm_delete);

        let weak = Rc::downgrade(this);
        this.editor.buffer.connect_changed(move |buffer| {
            let Some(this) = weak.upgrade() else { return };
            this.editor.hint.set_visible(buffer.char_count() == 0);
            if this.own_edit.get() {
                return;
            }
            this.polish_guard.on_buffer_changed();
            // Reverting now would also throw away what was typed since.
            this.forget_change();
            this.save_soon();
            this.look_for_corrections_soon();
        });

        let weak = Rc::downgrade(this);
        this.editor.title.connect_activate(move |_| {
            if let Some(this) = weak.upgrade() {
                this.commit_title();
                this.editor.view.grab_focus();
                // A name too long for the window shows its start, not its end.
                this.editor.title.set_position(0);
            }
        });
        let focus = gtk::EventControllerFocus::new();
        let weak = Rc::downgrade(this);
        focus.connect_leave(move |_| {
            if let Some(this) = weak.upgrade() {
                this.commit_title();
            }
        });
        this.editor.title.add_controller(focus);
    }

    fn open_journal(self: &Rc<Self>) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        let opened = glib::DateTime::now_local()
            .and_then(|now| now.format("%Y-%m-%d"))
            .map_err(std::io::Error::other)
            .and_then(|date| pages::today_journal_path(&app.pages_root()?, &date));
        match opened {
            Ok(path) => {
                // Going back then shows the other days.
                self.folder.replace(Some(pages::JOURNAL.to_owned()));
                self.open(&path);
                // It has its name already.
                self.write_in(true);
            }
            Err(e) => app.toast(&format!("Could not open journal: {e}")),
        }
    }

    /// Names the open page's file after what is in the title field.
    fn commit_title(&self) {
        let Some(path) = self.path() else { return };
        let before = stem(&path);
        let wanted = pages::file_title(&self.editor.title.text());
        let Some(wanted) = wanted.filter(|wanted| *wanted != before) else {
            self.show_name(&path);
            return;
        };
        // First, so a change another program made is noticed under the old name.
        self.flush();
        let path = self.path().unwrap_or(path);
        match pages::rename(&path, &wanted) {
            Ok(renamed) => {
                self.show_name(&renamed);
                self.set_path(renamed);
            }
            Err(e) => {
                self.show_name(&path);
                if let Some(app) = self.app.upgrade() {
                    app.toast(&format!("Could not rename the page: {e}"));
                }
            }
        }
    }

    fn confirm_delete(self: &Rc<Self>) {
        let Some(path) = self.path() else { return };
        if !path.exists() && self.editor.buffer.char_count() == 0 {
            if let Some(place) = self.current.take() {
                place.replace(None);
            }
            self.nav.pop();
            return;
        }
        let name = stem(&path);
        let confirm = adw::AlertDialog::builder()
            .heading("Delete this page?")
            .body(format!("“{name}” goes to your desktop's bin."))
            .close_response("cancel")
            .default_response("cancel")
            .build();
        confirm.add_responses(&[("cancel", "Cancel"), ("delete", "Delete")]);
        confirm.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
        let weak = Rc::downgrade(self);
        confirm.connect_response(Some("delete"), move |_, _| {
            if let Some(this) = weak.upgrade() {
                this.delete();
            }
        });
        confirm.present(Some(&self.nav));
    }

    fn delete(&self) {
        // What was typed last goes to the bin with the rest.
        self.flush();
        let Some(path) = self.path() else { return };
        if path.exists()
            && let Err(e) = gio::File::for_path(&path).trash(gio::Cancellable::NONE)
        {
            if let Some(app) = self.app.upgrade() {
                app.toast(&format!("Could not delete the page: {e}"));
            }
            return;
        }
        // Words still being spoken for it go into history instead.
        if let Some(place) = self.current.take() {
            place.replace(None);
        }
        self.nav.pop();
    }

    fn offer_undo(&self, change: Change) {
        let (label, tooltip) = match change {
            Change::Polished(_) => ("Revert", "Restore text from before the last Polish"),
            Change::Spoken { .. } => ("Undo", "Take back what you just said"),
        };
        self.last_change.replace(Some(change));
        self.editor.revert.set_label(label);
        self.editor.revert.set_tooltip_text(Some(tooltip));
        self.editor.revert.set_visible(true);
    }

    fn forget_change(&self) {
        self.last_change.replace(None);
        self.editor.revert.set_visible(false);
    }

    /// Looks for corrected names once typing pauses, so half a word is not offered.
    fn look_for_corrections_soon(self: &Rc<Self>) {
        if self.spoken.borrow().is_none() {
            return;
        }
        // `save_soon` has just counted this edit.
        let turn = self.edits.get();
        let weak = Rc::downgrade(self);
        glib::timeout_add_local_once(CORRECTED_AFTER, move || {
            if let Some(this) = weak.upgrade()
                && this.edits.get() == turn
            {
                this.offer_corrections();
            }
        });
    }

    /// Offers to remember a name that was corrected in the words last spoken, if there is
    /// one that is neither known nor offered before. The next is offered after the next edit.
    fn offer_corrections(&self) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        let found = match self.spoken.borrow().as_ref() {
            Some(passage) => corrections(passage, &self.text()),
            None => return,
        };
        let settings = app.settings();
        let new = found.into_iter().find(|Correction { heard, word }| {
            !settings.writes(word, heard)
                && self
                    .offered
                    .borrow_mut()
                    .insert((heard.to_lowercase(), word.clone()))
        });
        if let Some(correction) = new {
            app.offer_to_remember(correction);
        }
    }

    /// Writes the page once typing pauses: a write waits for the disk, which
    /// would be felt on every key.
    fn save_soon(self: &Rc<Self>) {
        self.unsaved.set(true);
        let turn = self.edits.get() + 1;
        self.edits.set(turn);
        let weak = Rc::downgrade(self);
        glib::timeout_add_local_once(SAVE_AFTER, move || {
            if let Some(this) = weak.upgrade()
                && this.edits.get() == turn
            {
                this.flush();
            }
        });
    }

    /// Writes the open page now if it has unsaved changes. If another program (a
    /// sync tool, another editor) has changed the file meanwhile, both versions
    /// stay: this one goes on as a copy. Returns whether all is on disk.
    pub fn flush(&self) -> bool {
        if !self.unsaved.get() {
            return true;
        }
        let Some(mut path) = self.path() else {
            return false;
        };
        let app = self.app.upgrade();
        if pages::modified(&path) != self.on_disk.get() {
            path = pages::copy_path(&path);
            self.set_path(path.clone());
            self.show_name(&path);
            if let Some(app) = &app {
                app.toast(&format!(
                    "This page was changed elsewhere, so your version is now “{}”.",
                    stem(&path)
                ));
            }
        }
        let written = pages::write(&path, &self.text());
        self.on_disk.set(pages::modified(&path));
        match written {
            Ok(()) => {
                self.unsaved.set(false);
                true
            }
            Err(e) => {
                if let Some(app) = &app {
                    app.toast(&format!("Could not save page: {e}"));
                }
                false
            }
        }
    }

    /// Shows whether yawp is listening or writing, above the text.
    pub fn refresh_status(&self) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        let status = app.status();
        let recording = status == Status::Recording;
        let editor = &self.editor;
        let (icon, label) = if recording {
            (STOP_ICON, "Stop and add the words")
        } else {
            (
                MIC_ICON,
                "Speak at the cursor, or over a selection to replace it",
            )
        };
        editor.record.set_icon_name(icon);
        editor.record.set_tooltip_text(Some(label));
        editor
            .record
            .update_property(&[gtk::accessible::Property::Label(label)]);
        editor
            .record
            .set_sensitive(matches!(status, Status::Ready(_) | Status::Recording));
        let busy = recording || status == Status::Transcribing;
        editor.strip.set_reveal_child(busy);
        if !busy {
            return;
        }
        let (mode, words) = if !recording {
            (Mode::Writing, "Writing it down.".to_owned())
        } else if app.hearing() {
            (
                Mode::Listening,
                app.microphone().map_or_else(
                    || "Listening.".into(),
                    |name| format!("Listening through {name}."),
                ),
            )
        } else {
            (
                Mode::Resting,
                "Wait for it. The microphone gives no sound yet.".into(),
            )
        };
        editor.line.set_mode(mode);
        editor.heard.set_text(&words);
    }

    /// A microphone reading for the voice line, 0 to 1.
    pub fn level(&self, level: f32) {
        self.editor.line.level(level);
    }

    fn reset_polish_button(&self) {
        self.editor.polish.set_sensitive(true);
        self.editor.polish.set_label("Polish");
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
        self.editor.polish.set_popover(Some(&popover));
    }

    fn run_polish(self: &Rc<Self>, instruction: String) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        if self.path().is_none() {
            return;
        }
        let backend = app.settings().transform;
        let full = self.text();
        let buffer = &self.editor.buffer;
        let selection = buffer.selection_bounds().map(|(a, b)| {
            (
                a.offset(),
                b.offset(),
                buffer.text(&a, &b, false).to_string(),
            )
        });
        let target_text = selection
            .as_ref()
            .map_or_else(|| full.clone(), |(_, _, s)| s.clone());
        if target_text.trim().is_empty() {
            app.toast("Nothing to polish yet.");
            return;
        }

        let ticket = self.polish_guard.begin_polish(full);
        self.editor.polish.set_sensitive(false);
        self.editor.polish.set_label("Polishing…");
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
        &self,
        ticket: &PolishTicket,
        selection: Option<(i32, i32)>,
        result: std::io::Result<String>,
    ) {
        let decision = self.polish_guard.check_completion(ticket, &self.text());
        if decision == PolishDecision::StalePage {
            return;
        }
        self.reset_polish_button();
        let message = match (result, decision) {
            (Err(e), _) => format!("Polish failed: {e}"),
            (Ok(edited), PolishDecision::Apply) => {
                let (start, end) = selection.unwrap_or((0, self.editor.buffer.char_count()));
                self.replace(start, end, &edited);
                self.offer_undo(Change::Polished(ticket.snapshot.clone()));
                return;
            }
            (Ok(_), _) => "Page changed while polishing; kept your newer edits.".into(),
        };
        if let Some(app) = self.app.upgrade() {
            app.toast(&message);
        }
    }
}

/// A page's name: its file's, without `.md`.
fn stem(path: &Path) -> String {
    path.file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

/// `path` with the home folder as `~`.
fn shortened(path: &Path) -> String {
    path.strip_prefix(glib::home_dir()).map_or_else(
        |_| path.display().to_string(),
        |rest| format!("~/{}", rest.display()),
    )
}

impl Library {
    fn new() -> (adw::NavigationPage, Self) {
        let bar = adw::HeaderBar::new();
        let journal = gtk::Button::builder()
            .label("Today's journal")
            .tooltip_text("Open the page for today, or start it")
            .valign(gtk::Align::Center)
            .build();
        journal.add_css_class("line");
        let new = gtk::Button::builder()
            .label("New page")
            .tooltip_text("New page (Ctrl+N)")
            .valign(gtk::Align::Center)
            .build();
        new.add_css_class("ink");
        bar.pack_end(&new);
        bar.pack_end(&journal);

        let folders = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        // More folders than fit are scrolled to.
        let shelf = gtk::ScrolledWindow::builder()
            .vscrollbar_policy(gtk::PolicyType::Never)
            .margin_top(8)
            .child(&folders)
            .build();
        let place = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .wrap_mode(pango::WrapMode::WordChar)
            .hexpand(true)
            .build();
        place.add_css_class("dim-label");
        let rename = gtk::Button::with_label("Rename folder");
        let delete = gtk::Button::with_label("Delete folder");
        let about = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        about.set_margin_top(6);
        about.set_margin_bottom(8);
        about.append(&place);
        for button in [&rename, &delete] {
            button.add_css_class("flat");
            button.add_css_class("trash");
            button.set_valign(gtk::Align::Center);
            about.append(button);
        }
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .build();
        list.add_css_class("dictations");
        list.update_property(&[gtk::accessible::Property::Label("Pages")]);
        let column = gtk::Box::new(gtk::Orientation::Vertical, 4);
        column.append(&shelf);
        column.append(&about);
        column.append(&list);
        let scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .child(&super::window::clamp(&column))
            .build();
        let view = adw::ToolbarView::new();
        view.add_top_bar(&bar);
        view.set_content(Some(&scroll));
        let page = adw::NavigationPage::builder()
            .title("Pages")
            .tag(LIBRARY)
            .child(&view)
            .build();
        let library = Self {
            list,
            folders,
            place,
            rename,
            delete,
            journal,
            new,
        };
        (page, library)
    }
}

fn build_editor_bar() -> (
    adw::HeaderBar,
    gtk::MenuButton,
    gtk::Button,
    gtk::Button,
    gtk::MenuButton,
    gtk::Button,
) {
    let bar = adw::HeaderBar::new();
    let folder = gtk::MenuButton::builder()
        .tooltip_text("Move this page to a folder")
        .always_show_arrow(true)
        .valign(gtk::Align::Center)
        .build();
    folder.add_css_class("flat");
    folder.add_css_class("in-folder");
    bar.set_title_widget(Some(&folder));
    let record = gtk::Button::builder()
        .icon_name(MIC_ICON)
        .action_name("app.note")
        // The cursor stays in the text while speaking.
        .focus_on_click(false)
        .valign(gtk::Align::Center)
        .build();
    record.add_css_class("flat");
    record.add_css_class("tool");
    record.add_css_class("speak");
    let revert = gtk::Button::builder()
        .visible(false)
        .valign(gtk::Align::Center)
        .build();
    revert.add_css_class("flat");
    let polish = gtk::MenuButton::builder()
        .label("Polish")
        .tooltip_text("Run an AI edit on the selected text or the whole page")
        .valign(gtk::Align::Center)
        .build();
    polish.add_css_class("line");
    let delete = gtk::Button::builder()
        .icon_name("user-trash-symbolic")
        .tooltip_text("Delete this page")
        .valign(gtk::Align::Center)
        .build();
    delete.add_css_class("flat");
    delete.add_css_class("tool");
    delete.update_property(&[gtk::accessible::Property::Label("Delete this page")]);
    bar.pack_end(&delete);
    bar.pack_end(&polish);
    bar.pack_end(&record);
    bar.pack_end(&revert);
    (bar, folder, record, revert, polish, delete)
}

impl Editor {
    fn new() -> (adw::NavigationPage, Self) {
        let (bar, folder, record, revert, polish, delete) = build_editor_bar();
        let line = VoiceLine::new(360, 56, true);
        line.widget().set_hexpand(true);
        let heard = gtk::Label::builder()
            .wrap(true)
            .xalign(0.0)
            .margin_top(4)
            .margin_bottom(10)
            .build();
        let words = gtk::Box::new(gtk::Orientation::Vertical, 0);
        words.add_css_class("strip");
        words.append(line.widget());
        words.append(
            &adw::Clamp::builder()
                .maximum_size(WIDTH)
                .tightening_threshold(WIDTH)
                .child(&heard)
                .build(),
        );
        let strip = gtk::Revealer::builder().child(&words).build();

        let title = gtk::Entry::builder()
            .placeholder_text(pages::UNTITLED)
            .has_frame(false)
            .build();
        title.add_css_class("page-title");
        title.update_property(&[gtk::accessible::Property::Label("Title")]);
        let buffer = gtk::TextBuffer::new(None);
        let view = gtk::TextView::builder()
            .buffer(&buffer)
            .wrap_mode(gtk::WrapMode::WordChar)
            .top_margin(8)
            // Room to write at the end without sitting on the window's edge.
            .bottom_margin(160)
            .build();
        view.add_css_class("page-editor");
        view.update_property(&[gtk::accessible::Property::Label("Text")]);
        // Scrolls the text itself, so the cursor stays in sight while typing.
        let scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .child(
                &adw::ClampScrollable::builder()
                    .maximum_size(WIDTH)
                    .tightening_threshold(WIDTH)
                    .child(&view)
                    .build(),
            )
            .build();
        let hint = gtk::Label::builder()
            .label("Write, or press the microphone and talk.")
            .xalign(0.0)
            .valign(gtk::Align::Start)
            .margin_top(8)
            .build();
        hint.add_css_class("page-hint");
        let over = adw::Clamp::builder()
            .maximum_size(WIDTH)
            .tightening_threshold(WIDTH)
            .can_target(false)
            .child(&hint)
            .build();
        let text = gtk::Overlay::builder().child(&scroll).build();
        text.add_overlay(&over);
        let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
        column.add_css_class("page");
        column.append(
            &adw::Clamp::builder()
                .maximum_size(WIDTH)
                .tightening_threshold(WIDTH)
                .child(&title)
                .build(),
        );
        column.append(&text);
        let toolbar = adw::ToolbarView::new();
        toolbar.add_top_bar(&bar);
        toolbar.add_top_bar(&strip);
        toolbar.set_content(Some(&column));
        let page = adw::NavigationPage::builder()
            .title("Page")
            .tag(EDITOR)
            .child(&toolbar)
            .build();
        (
            page,
            Self {
                title,
                folder,
                buffer,
                view,
                hint,
                record,
                revert,
                polish,
                delete,
                strip,
                line,
                heard,
            },
        )
    }
}

/// The widest the text gets: about 75 characters to a line.
const WIDTH: i32 = 700;

#[cfg(test)]
mod tests {
    use super::{PolishDecision, PolishGuard};

    #[test]
    fn polish_guard_rejects_stale_page_switches_and_concurrent_edits() {
        let guard = PolishGuard::default();

        // Case 1: unmodified same page applies cleanly.
        let ticket = guard.begin_polish("raw draft".into());
        assert_eq!(
            guard.check_completion(&ticket, "raw draft"),
            PolishDecision::Apply
        );

        // Case 2: user edits or appends voice note while Polish is in flight.
        let ticket = guard.begin_polish("raw draft".into());
        guard.on_buffer_changed();
        assert_eq!(
            guard.check_completion(&ticket, "raw draft\n\nnew voice note"),
            PolishDecision::BufferModified
        );

        // Case 3: user switches to page B while Polish for page A is in flight.
        let ticket = guard.begin_polish("raw draft".into());
        guard.on_page_changed();
        assert_eq!(
            guard.check_completion(&ticket, "page b text"),
            PolishDecision::StalePage
        );

        // Case 4: user leaves page A and returns to page A before Polish finishes.
        let ticket = guard.begin_polish("raw draft".into());
        guard.on_page_changed(); // back to library
        guard.on_page_changed(); // reopen page A
        assert_eq!(
            guard.check_completion(&ticket, "raw draft"),
            PolishDecision::StalePage
        );
    }
}
