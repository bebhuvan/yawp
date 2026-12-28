//! The app: one process that runs the service all the time and shows the window
//! on request. Everything here runs on the main thread; the service and model
//! downloads report back through channels.

use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, VecDeque},
    io,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use adw::prelude::*;
use gtk::{gio, glib};
use yawp_core::{Correction, Replacements, SoundAlike};
use yawp_ctl::Command;

use crate::{
    history::History,
    models, paths, portal, save,
    service::{AutoCleanOptions, Config, Event, Outcome, Service, WordRules},
    settings::{Appearance, Settings},
    sounds::{self, Cue},
    typing, ui,
};

pub const APP_ID: &str = "io.github.bebhuvan.Yawp";

/// Sends a control command through the socket in strict FIFO order on one
/// persistent worker thread, so a rapid hold-to-talk press/release (`Start` then
/// `Stop`) can never overtake each other while keeping the UI thread unblocked.
fn send_command(command: Command) {
    static SENDER: std::sync::OnceLock<std::sync::mpsc::Sender<Command>> =
        std::sync::OnceLock::new();
    let tx = SENDER.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel::<Command>();
        if let Err(e) = std::thread::Builder::new()
            .name("ctl-cmd".into())
            .spawn(move || {
                while let Ok(cmd) = rx.recv() {
                    if let Err(err) = yawp_ctl::send(cmd) {
                        eprintln!("yawp: {cmd:?}: {err}");
                    }
                }
            })
        {
            eprintln!("yawp: could not start command worker: {e}");
        }
        tx
    });
    if let Err(e) = tx.send(command) {
        eprintln!("yawp: {command:?}: {e}");
    }
}

/// The window's record button.
fn record_note() {
    send_command(Command::Note);
}

/// What the speech engine is doing, as the window shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    Loading(String),
    Ready(String),
    Unavailable(String),
    Recording,
    Transcribing,
}

/// A model download in progress.
#[derive(Debug, Clone)]
pub struct Download {
    pub done: u64,
    pub total: u64,
    /// Seconds still to go, once that can be told.
    pub left: Option<f64>,
    cancel: Arc<AtomicBool>,
}

enum DownloadEvent {
    Progress {
        name: String,
        done: u64,
        total: u64,
        left: Option<f64>,
    },
    Finished(String, io::Result<()>),
}

pub struct App {
    pub gtk: adw::Application,
    settings: RefCell<Settings>,
    history: RefCell<Option<History>>,
    service: Service,
    status: RefCell<Status>,
    /// The engine's own state, kept apart so recording on top of it can end.
    engine: RefCell<Status>,
    downloads: RefCell<HashMap<String, Download>>,
    /// Models asked for while another downloads, in the order they will be fetched.
    waiting: RefCell<VecDeque<String>>,
    /// Why the last install of a model failed, shown on its row until the next try.
    install_errors: RefCell<HashMap<String, String>>,
    download_events: async_channel::Sender<DownloadEvent>,
    window: RefCell<Option<ui::window::Window>>,
    /// Where the words of each dictation begun and not yet written go in a page, oldest first.
    landings: RefCell<VecDeque<Option<ui::pages::Landing>>>,
    /// The one for the dictation that finishes next.
    landing: RefCell<Option<ui::pages::Landing>>,
    preferences: RefCell<Option<ui::preferences::Preferences>>,
    indicator: Option<ui::indicator::Indicator>,
    /// Problems found before the window existed, shown when it opens.
    notices: RefCell<Vec<String>>,
    /// Counts setting changes, so only the last of a quick run reloads the model.
    reconfigure: Cell<u64>,
    /// The microphone being recorded from, once its name is known.
    microphone: RefCell<Option<String>>,
    /// The microphone gives sound. Bluetooth earbuds take a second or two to.
    hearing: Cell<bool>,
    /// Dictations that have stopped and whose words are not there yet.
    writing: Cell<u32>,
    /// A failed dictation's kept audio, offered for a retry with its failure.
    kept: RefCell<Option<PathBuf>>,
    /// Native XDG `GlobalShortcuts` portal session, where the desktop offers one.
    shortcuts: RefCell<Option<portal::GlobalShortcuts>>,
    _hold: gio::ApplicationHoldGuard,
}

/// How long an offer stays: it comes while the user is typing.
const OFFER_SECONDS: u32 = 10;

/// How often a download's row changes.
const PROGRESS_EVERY: Duration = Duration::from_millis(500);

/// Problems kept for a closed window, newest last.
const MAX_NOTICES: usize = 5;

/// A toast that shows `message` as written: errors carry paths and program
/// output, which must not be read as markup.
pub fn plain_toast(message: &str) -> adw::Toast {
    let toast = adw::Toast::new(message);
    toast.set_use_markup(false);
    if message.chars().count() > TOAST_LINE {
        // The reason comes last, and a toast's own title would cut it off.
        let whole = gtk::Label::builder()
            .label(message)
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .xalign(0.0)
            .margin_top(6)
            .margin_bottom(6)
            .build();
        toast.set_custom_title(Some(&whole));
    }
    toast
}

/// The most characters sure to fit on one line of a toast.
const TOAST_LINE: usize = 48;

/// How long settings must stay unchanged before the model is reloaded for them:
/// a spinner clicked five times reloads once.
const SETTLE: std::time::Duration = std::time::Duration::from_millis(600);

/// How long pasted words may take to appear in a page before they count as gone
/// elsewhere, and are kept in history.
const PASTED: std::time::Duration = std::time::Duration::from_millis(1000);

/// Runs the app until it is quit. `show` opens the window at once; otherwise
/// yawp waits in the background for hotkeys (how the login service starts it).
///
/// # Errors
/// When another yawp is already running, or its files cannot be located.
pub fn run(show: bool) -> io::Result<()> {
    let settings_path = paths::settings()?;
    let (settings, mut notices) = load_settings_or_recover(&settings_path);
    let history = match History::open(paths::history()?) {
        Ok((history, warning)) => {
            notices.extend(warning);
            Some(history)
        }
        Err(e) => {
            notices.push(format!(
                "History could not be opened and is off for now. {e}"
            ));
            None
        }
    };
    if let Some(typed) = settings.pages_dir.as_deref().map(str::trim)
        && !typed.is_empty()
        && let Ok(root) = crate::pages::root_from(typed)
        && let Ok(started_in) = std::env::current_dir()
        && let Some(old) = crate::pages::left_behind(typed, &root, &started_in)
    {
        notices.push(format!(
            "Some pages are in {}, where an older Yawp put them. Move them to {} to see them here",
            old.display(),
            root.display()
        ));
    }
    if !show {
        for notice in &notices {
            eprintln!("yawp: {notice}");
        }
    }
    if let Err(e) = crate::login::stay_out_of_swap() {
        eprintln!("yawp: the model may be swapped out while idle: {e}");
    }
    let (events, inbox) = async_channel::unbounded();
    let service = Service::start(config(&settings), events)?;
    service.set_words(words(&settings));
    service.set_text_options(settings.spoken_commands, settings.drop_fillers);
    service.set_auto_clean(auto_clean_options(&settings));
    service.set_microphone(settings.microphone.clone());

    ui::ensure_bundled_font();
    portal::register_host_app_early();
    let gtk = adw::Application::builder()
        .application_id(APP_ID)
        // Uniqueness is the control socket's job; running `yawp` again sends `show` to it.
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    let parts = RefCell::new(Some((settings, history, service, notices, inbox)));
    gtk.connect_startup(move |gtk| {
        let Some((settings, history, service, notices, inbox)) = parts.take() else {
            return;
        };
        ui::load_style();
        show_appearance(settings.appearance);
        let app = App::new(gtk, settings, history, service, notices);
        app.install_actions();
        app.prune_history();
        // Prune once an hour, so "keep for a day" holds while yawp runs for weeks.
        let hourly = Rc::downgrade(&app);
        glib::timeout_add_seconds_local(60 * 60, move || match hourly.upgrade() {
            Some(app) => {
                app.prune_history();
                glib::ControlFlow::Continue
            }
            None => glib::ControlFlow::Break,
        });
        let minutely = Rc::downgrade(&app);
        glib::timeout_add_seconds_local(60, move || match minutely.upgrade() {
            Some(app) => {
                if let Some(window) = app.window.borrow().as_ref() {
                    window.refresh_day();
                }
                glib::ControlFlow::Continue
            }
            None => glib::ControlFlow::Break,
        });
        let listener = Rc::clone(&app);
        glib::spawn_future_local(async move {
            while let Ok(event) = inbox.recv().await {
                listener.on_event(event);
            }
        });
        let first = Cell::new(true);
        gtk.connect_activate(move |_| {
            // The first activation is the launch itself; in the background it opens nothing.
            if !first.replace(false) || show {
                app.show_window();
            }
        });
    });
    gtk.run_with_args::<&str>(&[]);
    Ok(())
}

fn load_settings_or_recover(settings_path: &Path) -> (Settings, Vec<String>) {
    match Settings::load(settings_path) {
        Ok(settings) => (settings, Vec::new()),
        // Kept aside before defaults replace it, so a mistyped edit is never
        // lost and subsequent restarts do not churn .damaged-2, -3, ... copies.
        Err(e) if e.kind() == io::ErrorKind::InvalidData => {
            let defaults = Settings::default();
            let notice = match save::set_aside(settings_path) {
                Ok(copy) => {
                    if let Err(reset_err) = defaults
                        .save(settings_path)
                        .or_else(|_| std::fs::remove_file(settings_path))
                    {
                        format!(
                            "Settings could not be read, so defaults are in use; your file is kept at {} (could not reset {}: {reset_err}). {e}",
                            copy.display(),
                            settings_path.display()
                        )
                    } else {
                        format!(
                            "Settings could not be read, so defaults are in use; your file is kept at {}. {e}",
                            copy.display()
                        )
                    }
                }
                Err(copy_error) => format!(
                    "Settings could not be read or copied aside ({copy_error}), so defaults are in use. {e}"
                ),
            };
            (defaults, vec![notice])
        }
        Err(e) => (
            Settings::default(),
            vec![format!(
                "Settings could not be read, so defaults are in use. {e}"
            )],
        ),
    }
}

fn show_appearance(appearance: Appearance) {
    adw::StyleManager::default().set_color_scheme(match appearance {
        Appearance::System => adw::ColorScheme::Default,
        Appearance::Light => adw::ColorScheme::ForceLight,
        Appearance::Dark => adw::ColorScheme::ForceDark,
    });
}

fn words(settings: &Settings) -> WordRules {
    // Sound-alike is gated in the transcriber by the session's active model and language (D86).
    let pairs: Vec<(String, String)> = settings
        .replacements
        .iter()
        .map(|r| (r.from.clone(), r.to.clone()))
        .collect();
    WordRules {
        replacements: Replacements::new(&pairs),
        names: SoundAlike::new(&settings.vocabulary),
    }
}

fn auto_clean_options(settings: &Settings) -> AutoCleanOptions {
    AutoCleanOptions {
        enabled: settings.auto_clean,
        backend: settings.transform.clone(),
        vocabulary: settings.vocabulary.clone(),
    }
}

fn config(settings: &Settings) -> Config {
    Config {
        model: settings.model.clone(),
        language: models::supports_language_choice(&settings.model)
            .then(|| models::effective_language(settings.language.as_deref())),
        threads: settings.threads,
        pause_seconds: settings.pause_seconds,
        vocabulary: settings.vocabulary.clone(),
    }
}

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_secs()).unwrap_or(i64::MAX)
        })
}

impl App {
    fn new(
        gtk: &adw::Application,
        settings: Settings,
        history: Option<History>,
        service: Service,
        notices: Vec<String>,
    ) -> Rc<Self> {
        let (download_events, downloads_inbox) = async_channel::unbounded();
        let loading = Status::Loading(settings.model.clone());
        let app = Rc::new(Self {
            gtk: gtk.clone(),
            settings: RefCell::new(settings),
            history: RefCell::new(history),
            service,
            status: RefCell::new(loading.clone()),
            engine: RefCell::new(loading),
            downloads: RefCell::new(HashMap::new()),
            waiting: RefCell::default(),
            install_errors: RefCell::new(HashMap::new()),
            download_events,
            window: RefCell::new(None),
            landings: RefCell::new(VecDeque::new()),
            landing: RefCell::new(None),
            preferences: RefCell::new(None),
            indicator: ui::indicator::Indicator::new(),
            notices: RefCell::new(notices),
            reconfigure: Cell::new(0),
            microphone: RefCell::new(None),
            hearing: Cell::new(false),
            writing: Cell::new(0),
            kept: RefCell::new(None),
            shortcuts: RefCell::new(None),
            _hold: gtk.hold(),
        });
        let weak_shortcuts = Rc::downgrade(&app);
        // Connect to GlobalShortcuts after startup finishes so a slow portal
        // cannot block window creation or re-enter a half-initialized App.
        glib::idle_add_local_once(move || {
            let Some(app) = weak_shortcuts.upgrade() else {
                return;
            };
            let weak_refresh = Rc::downgrade(&app);
            let shortcuts = portal::GlobalShortcuts::connect(send_command, move |_| {
                if let Some(app) = weak_refresh.upgrade() {
                    app.refresh_preferences();
                }
            });
            *app.shortcuts.borrow_mut() = shortcuts;
            app.refresh_preferences();
        });
        let weak = Rc::downgrade(&app);
        glib::spawn_future_local(async move {
            while let Ok(event) = downloads_inbox.recv().await {
                let Some(app) = weak.upgrade() else { break };
                app.on_download(event);
            }
        });
        app
    }

    fn install_actions(self: &Rc<Self>) {
        let action = |name: &str, run: fn(&Rc<Self>)| {
            let entry = gio::SimpleAction::new(name, None);
            let weak = Rc::downgrade(self);
            entry.connect_activate(move |_, _| {
                if let Some(app) = weak.upgrade() {
                    run(&app);
                }
            });
            self.gtk.add_action(&entry);
        };
        action("preferences", |app| app.show_preferences(None));
        action("models", |app| app.show_preferences(Some("models")));
        action("shortcut", |app| app.show_preferences(Some("shortcut")));
        action("pages", |app| {
            app.show_window();
            if let Some(pages) = app.pages() {
                pages.show_library();
            }
        });
        action("new-page", |app| {
            app.show_window();
            if let Some(pages) = app.pages() {
                pages.create();
            }
        });
        action("about", ui::about::show);
        action("note", |_| record_note());
        let retry = gio::SimpleAction::new("retry", Some(glib::VariantTy::STRING));
        let weak = Rc::downgrade(self);
        retry.connect_activate(move |_, target| {
            if let (Some(app), Some(path)) = (weak.upgrade(), target.and_then(String::from_variant))
            {
                app.retry(Path::new(&path));
            }
        });
        self.gtk.add_action(&retry);
        let use_model = gio::SimpleAction::new("use-model", Some(glib::VariantTy::STRING));
        let weak = Rc::downgrade(self);
        use_model.connect_activate(move |_, target| {
            if let (Some(app), Some(name)) = (weak.upgrade(), target.and_then(String::from_variant))
                && models::installed(&name).unwrap_or(false)
            {
                app.update_settings(|settings| settings.model = name);
                app.refresh_preferences();
            }
        });
        self.gtk.add_action(&use_model);
        action("quit", |app| {
            if let Some(pages) = app.pages() {
                pages.leave();
            }
            app.gtk.quit();
        });
        self.gtk
            .set_accels_for_action("app.preferences", &["<Control>comma"]);
        self.gtk
            .set_accels_for_action("window.close", &["<Control>w"]);
        self.gtk
            .set_accels_for_action("win.search", &["<Control>f"]);
        self.gtk
            .set_accels_for_action("app.new-page", &["<Control>n"]);
    }

    pub fn has_global_shortcuts(&self) -> bool {
        self.shortcuts.borrow().is_some()
    }

    pub fn bound_shortcuts(&self) -> Vec<portal::BoundShortcut> {
        self.shortcuts
            .borrow()
            .as_ref()
            .map_or_default(portal::GlobalShortcuts::shortcuts)
    }

    pub fn configure_shortcuts(&self) {
        let result = self
            .shortcuts
            .borrow()
            .as_ref()
            .ok_or_else(|| io::Error::other("this desktop does not offer global shortcut setup"))
            .and_then(|s| s.configure(""));
        if let Err(e) = result {
            self.toast(&format!("Could not open desktop shortcut settings. {e}"));
        }
    }

    pub fn authorize_portal_paste(self: &Rc<Self>) {
        let (tx, rx) = async_channel::bounded(1);
        let spawned = thread::Builder::new()
            .name("portal-auth".into())
            .spawn(move || {
                let _ = tx.send_blocking(portal::authorize_remote_paste());
            });
        if let Err(e) = spawned {
            self.toast(&format!("Could not ask for pasting permission. {e}"));
            return;
        }
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let Ok(result) = rx.recv().await else { return };
            let Some(app) = weak.upgrade() else { return };
            match result {
                Ok(()) => app.toast("Automatic pasting is ready"),
                Err(e) => app.toast(&format!("Automatic pasting was not enabled. {e}")),
            }
            app.refresh_preferences();
        });
    }

    pub fn show_window(self: &Rc<Self>) {
        let existing = self
            .window
            .borrow()
            .as_ref()
            .map(ui::window::Window::widget);
        if let Some(window) = existing {
            window.present();
            return;
        }
        let window = ui::window::Window::new(self);
        let widget = window.widget();
        let weak = Rc::downgrade(self);
        // Closing destroys the window to give its memory back; yawp keeps running.
        widget.connect_close_request(move |_| {
            if let Some(app) = weak.upgrade() {
                app.window.replace(None);
            }
            glib::Propagation::Proceed
        });
        self.window.replace(Some(window));
        widget.present();
        for notice in self.notices.take() {
            self.toast(&notice);
        }
    }

    /// The window's pages, while there is a window.
    fn pages(&self) -> Option<Rc<ui::pages::Pages>> {
        self.window.borrow().as_ref().map(ui::window::Window::pages)
    }

    pub fn pages_root(&self) -> io::Result<PathBuf> {
        let configured = self.settings.borrow().pages_dir.clone();
        match configured
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(dir) => crate::pages::root_from(dir),
            None => crate::pages::default_root(),
        }
    }

    pub fn show_preferences(self: &Rc<Self>, page: Option<&str>) {
        self.show_window();
        let parent = self
            .window
            .borrow()
            .as_ref()
            .map(ui::window::Window::widget);
        let Some(parent) = parent else { return };
        let preferences = ui::preferences::Preferences::new(self);
        if let Some(page) = page {
            preferences.widget().set_visible_page_name(page);
        }
        let weak = Rc::downgrade(self);
        let pages_dir = self.settings().pages_dir;
        preferences.widget().connect_closed(move |_| {
            let Some(app) = weak.upgrade() else { return };
            app.preferences.replace(None);
            // Not at every key typed into its path, but once it is whole.
            if app.settings().pages_dir != pages_dir
                && let Some(window) = app.window.borrow().as_ref()
            {
                window.refresh_pages();
            }
        });
        preferences.widget().present(Some(&parent));
        self.preferences.replace(Some(preferences));
    }

    /// Shows a toast on what the user is looking at: Preferences covers the
    /// window, and with it the window's own toasts. `false` with no window.
    fn show_toast(&self, toast: adw::Toast) -> bool {
        if let Some(preferences) = self.preferences.borrow().as_ref() {
            preferences.widget().add_toast(toast);
            return true;
        }
        let window = self.window.borrow();
        if let Some(window) = window.as_ref() {
            window.toast(toast);
        }
        window.is_some()
    }

    /// Tells the user something. With the window closed it is a desktop
    /// notification, and also kept for when the window next opens.
    pub fn toast(&self, message: &str) {
        if self.show_toast(plain_toast(message)) {
            return;
        }
        // Not logged: a clean-up provider's error can quote the user's words.
        let notification = gio::Notification::new("yawp");
        notification.set_body(Some(message));
        self.gtk.send_notification(Some("problem"), &notification);
        let mut notices = self.notices.borrow_mut();
        // The newest few are enough; a failure repeating for days is not a backlog.
        if notices.len() >= MAX_NOTICES {
            notices.remove(0);
        }
        notices.push(message.to_owned());
    }

    /// Asks whether a name corrected by hand should be right from now on.
    pub fn offer_to_remember(self: &Rc<Self>, Correction { heard, word }: Correction) {
        let toast = plain_toast(&format!("Always write “{word}” for “{heard}”?"));
        toast.set_button_label(Some("Remember"));
        toast.set_timeout(OFFER_SECONDS);
        let weak = Rc::downgrade(self);
        toast.connect_button_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                app.update_settings(|s| s.remember(&word, std::slice::from_ref(&heard)));
                app.toast(&format!("“{word}” is in Preferences › Words now"));
            }
        });
        // With no window there is nobody to ask.
        self.show_toast(toast);
    }

    pub fn settings(&self) -> Settings {
        self.settings.borrow().clone()
    }

    /// Applies a change to the settings, saves them, and acts on what changed.
    pub fn update_settings(self: &Rc<Self>, change: impl FnOnce(&mut Settings)) {
        let before = self.settings();
        let mut after = before.clone();
        change(&mut after);
        if after == before {
            return;
        }
        if let Err(e) = paths::settings().and_then(|path| after.save(&path)) {
            self.toast(&format!("Settings could not be saved: {e}"));
            return;
        }
        self.settings.replace(after.clone());
        if config(&after) != config(&before) {
            let turn = self.reconfigure.get() + 1;
            self.reconfigure.set(turn);
            let weak = Rc::downgrade(self);
            glib::timeout_add_local_once(SETTLE, move || {
                if let Some(app) = weak.upgrade()
                    && app.reconfigure.get() == turn
                {
                    app.service.configure(config(&app.settings()));
                }
            });
        }
        if after.keep != before.keep {
            self.prune_history();
        }
        if after.replacements != before.replacements || after.vocabulary != before.vocabulary {
            self.service.set_words(words(&after));
        }
        if after.model != before.model || after.language != before.language {
            self.refresh_preferences();
        }
        if after.spoken_commands != before.spoken_commands
            || after.drop_fillers != before.drop_fillers
        {
            self.service
                .set_text_options(after.spoken_commands, after.drop_fillers);
        }
        if after.auto_clean != before.auto_clean
            || after.transform != before.transform
            || after.vocabulary != before.vocabulary
        {
            self.service.set_auto_clean(auto_clean_options(&after));
        }
        // A model the user added comes without the voice detector every model needs.
        if after.model != before.model && !models::installed(models::DETECTOR).unwrap_or(true) {
            self.download(models::DETECTOR);
        }
        if after.microphone != before.microphone {
            self.service.set_microphone(after.microphone.clone());
        }
        if after.appearance != before.appearance {
            show_appearance(after.appearance);
        }
        // A pill on screen when it is switched off would otherwise stay there.
        if before.indicator
            && !after.indicator
            && let Some(indicator) = &self.indicator
        {
            indicator.hide();
        }
    }

    pub fn status(&self) -> Status {
        self.status.borrow().clone()
    }

    /// Whether the open microphone gives sound yet.
    pub fn hearing(&self) -> bool {
        self.hearing.get()
    }

    /// The microphone being recorded from, once its name is known.
    pub fn microphone(&self) -> Option<String> {
        self.microphone.borrow().clone()
    }

    pub fn with_history<R>(&self, read: impl FnOnce(Option<&History>) -> R) -> R {
        read(self.history.borrow().as_ref())
    }

    /// Runs a change on the history file and reports a failure as a toast.
    pub fn change_history<R>(
        &self,
        change: impl FnOnce(&mut History) -> io::Result<R>,
    ) -> Option<R> {
        let result = change(self.history.borrow_mut().as_mut()?);
        match result {
            Ok(value) => Some(value),
            Err(e) => {
                self.toast(&format!("History could not be saved: {e}"));
                None
            }
        }
    }

    fn prune_history(&self) {
        let keep = self.settings.borrow().keep;
        let removed = self.change_history(|history| history.prune(keep, now()));
        if removed.is_some_and(|n| n > 0) {
            self.refresh_window();
        }
    }

    pub fn refresh_window(&self) {
        if let Some(window) = self.window.borrow().as_ref() {
            window.refresh();
        }
    }

    fn set_status(&self, status: Status) {
        self.status.replace(status);
        if let Some(window) = self.window.borrow().as_ref() {
            window.refresh_status();
        }
    }

    /// Goes back to showing the engine's own state, unless a later dictation is
    /// recording or being written: news of the one before must not end it.
    fn rest(&self) {
        if !self.recording() && self.writing.get() == 0 {
            self.set_status(self.engine.borrow().clone());
        }
    }

    fn recording(&self) -> bool {
        *self.status.borrow() == Status::Recording
    }

    /// The microphone gave sound. Words said before the first of it were not
    /// heard, so only then does the chirp say "go on".
    fn heard(&self, level: f32, indicator: Option<&ui::indicator::Indicator>) {
        let first = self.recording() && !self.hearing.replace(true);
        if first {
            self.cue(Cue::Start);
        }
        if let Some(indicator) = indicator {
            if first {
                indicator.listening();
            }
            indicator.level(level);
        }
        if let Some(window) = self.window.borrow().as_ref() {
            if first {
                window.refresh_status();
            }
            window.level(level);
        }
    }

    fn on_event(self: &Rc<Self>, event: Event) {
        let indicator = self
            .indicator
            .as_ref()
            .filter(|_| self.settings.borrow().indicator);
        // The pill belongs to the latest dictation until it is written.
        let about_last = indicator.filter(|_| !self.recording() && self.writing.get() == 0);
        match event {
            Event::Loading(model) => {
                self.engine.replace(Status::Loading(model));
                self.rest();
            }
            Event::Ready(model) => {
                self.engine.replace(Status::Ready(model));
                self.rest();
                self.refresh_preferences();
            }
            Event::Unavailable(message) => {
                self.engine.replace(Status::Unavailable(message));
                self.rest();
                self.refresh_preferences();
            }
            Event::Recording => {
                let landing = self.pages().and_then(|pages| {
                    if pages.writing() {
                        self.service.keep_for_page();
                    }
                    pages.landing()
                });
                self.landings.borrow_mut().push_back(landing);
                self.microphone.replace(None);
                self.hearing.set(false);
                self.set_status(Status::Recording);
                if let Some(indicator) = indicator {
                    indicator.waking();
                }
            }
            Event::Microphone(name) => {
                self.microphone.replace(Some(name));
                if let Some(window) = self.window.borrow().as_ref() {
                    window.refresh_status();
                }
            }
            Event::Level(None) => {}
            Event::Level(Some(level)) => self.heard(level, indicator),
            Event::Written => {
                self.writing.set(self.writing.get().saturating_sub(1));
                let landing = self.landings.borrow_mut().pop_front().flatten();
                self.landing.replace(landing);
            }
            Event::Transcribing => {
                self.writing.update(|n| n + 1);
                self.set_status(Status::Transcribing);
                self.cue(Cue::Stop);
                if let Some(indicator) = indicator {
                    indicator.transcribing();
                }
            }
            Event::Finished {
                text,
                seconds,
                model,
                outcome,
            } => self.finished(&text, seconds, &model, outcome, about_last),
            Event::Cancelled => {
                self.landings.borrow_mut().pop_back();
                let writing = self.writing.get() > 0;
                self.set_status(if writing {
                    Status::Transcribing
                } else {
                    self.engine.borrow().clone()
                });
                self.cue(Cue::Stop);
                if let Some(indicator) = indicator {
                    if writing {
                        indicator.transcribing();
                    } else {
                        indicator.hide();
                    }
                }
            }
            Event::Kept(path) => {
                self.kept.replace(Some(path));
                self.refresh_preferences();
            }
            Event::Failed(message) => {
                self.rest();
                self.refresh_preferences();
                if let Some(indicator) = about_last {
                    indicator.failed();
                }
                match self.kept.take() {
                    Some(path) => self.offer_retry(&message, &path),
                    None => self.toast(&message),
                }
            }
            Event::Notice(message) => self.toast(&message),
            Event::Show => self.show_window(),
        }
    }

    /// Shows a failure with a button that tries its kept recording again. With
    /// the window closed it waits as a notice; Preferences lists the recording.
    fn offer_retry(&self, message: &str, path: &Path) {
        if self.window.borrow().is_none() {
            self.toast(&format!("{message}. Try it again in Preferences."));
            return;
        }
        let toast = plain_toast(message);
        toast.set_button_label(Some("Try again"));
        toast.set_action_name(Some("app.retry"));
        toast.set_action_target_value(Some(&path.to_string_lossy().to_variant()));
        toast.set_timeout(0);
        self.show_toast(toast);
    }

    /// Tries a kept recording again. Only files in yawp's own folder are taken,
    /// whatever the action was given.
    pub fn retry(&self, path: &Path) {
        let ours = paths::unfinished().is_ok_and(|dir| path.parent() == Some(dir.as_path()));
        if ours {
            self.kept.take();
            self.service.retry(path.to_owned());
        } else {
            eprintln!("yawp: refused to retry {}", path.display());
        }
    }

    fn cue(&self, cue: Cue) {
        if self.settings.borrow().sounds {
            sounds::play(cue);
        }
    }

    /// Keeps a finished dictation in history and says what became of it.
    fn finished(
        self: &Rc<Self>,
        text: &str,
        seconds: f32,
        model: &str,
        outcome: Outcome,
        indicator: Option<&ui::indicator::Indicator>,
    ) {
        self.rest();
        if let Outcome::Recovered(path) = outcome {
            let (message, saved) = complete_recovered(
                &path,
                text,
                seconds,
                model,
                self.history.borrow_mut().as_mut(),
            );
            if saved {
                self.refresh_window();
            }
            self.refresh_preferences();
            self.toast(&message);
            return;
        }
        let note = matches!(outcome, Outcome::Note);
        let landing = self.landing.take();
        // Words in a page are kept there and only there: Home shows the page.
        let in_page = note
            && !text.is_empty()
            && landing
                .as_ref()
                .is_some_and(|landing| self.speak_into(landing, text));
        // Typed with the shortcut while a page is open, they may arrive there a
        // moment later. Only then is it known whether they belong in history.
        let typed = matches!(outcome, Outcome::Typed) && !text.is_empty();
        let pasting = if let Some(landing) = landing.filter(|_| typed) {
            let weak = Rc::downgrade(self);
            let (text, model) = (text.to_owned(), model.to_owned());
            glib::timeout_add_local_once(PASTED, move || {
                if let Some(app) = weak.upgrade()
                    && !app
                        .pages()
                        .is_some_and(|pages| pages.took_in(&landing, &text))
                {
                    app.keep(&text, seconds, &model, false);
                }
            });
            true
        } else {
            false
        };
        let kept = !in_page && !pasting && self.keep(text, seconds, model, note);
        // Words neither typed nor saved would otherwise be gone.
        let lost = note && !text.is_empty() && !kept && !in_page;
        if lost {
            self.toast(&match typing::copy(text) {
                Ok(()) => "The note could not be saved, so it is on the clipboard.".to_owned(),
                Err(e) => format!("The note could be neither saved nor copied ({e})."),
            });
        }
        match outcome {
            Outcome::Recovered(_) => {}
            Outcome::Typed => {
                if let Some(indicator) = indicator {
                    indicator.done(!text.is_empty());
                }
            }
            Outcome::Note => {
                if let Some(indicator) = indicator {
                    if kept || in_page {
                        indicator.saved();
                    } else if lost {
                        indicator.failed();
                    } else {
                        indicator.done(false);
                    }
                }
            }
            Outcome::NotTyped(error) => {
                if let Some(indicator) = indicator {
                    indicator.failed();
                }
                let saved = if kept {
                    "It is saved in yawp's history."
                } else {
                    "It was not kept in history."
                };
                self.toast(&format!("Could not type the text: {error}. {saved}"));
            }
        }
    }

    /// Adds a dictation to history if it is one to keep. Returns whether it did.
    /// A note exists only there, so it is starred: starred dictations are kept
    /// whatever the history setting is.
    fn keep(&self, text: &str, seconds: f32, model: &str, note: bool) -> bool {
        let kept = !text.is_empty()
            && (note || self.settings.borrow().keep.max_age() != Some(0))
            && self
                .change_history(|history| {
                    if note {
                        history.add_starred(now(), seconds, model, text)
                    } else {
                        history.add(now(), seconds, model, text)
                    }
                })
                .is_some();
        if kept {
            self.refresh_window();
        }
        kept
    }

    /// Puts a note into the page it was begun in, open or not. Returns whether
    /// the page holds it on disk; if not, it belongs in history.
    fn speak_into(&self, landing: &ui::pages::Landing, text: &str) -> bool {
        if let Some(saved) = self.pages().and_then(|pages| pages.speak(landing, text)) {
            return saved;
        }
        let Some(path) = landing.file(text) else {
            return false;
        };
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        match crate::pages::append_paragraph(&path, text) {
            Ok(_) => {
                if let Some(window) = self.window.borrow().as_ref() {
                    window.refresh_pages();
                }
                self.toast(&format!("Added to “{name}”"));
                true
            }
            Err(e) => {
                self.toast(&format!(
                    "Could not add to “{name}”, so it is in history: {e}"
                ));
                false
            }
        }
    }

    pub fn downloads(&self) -> HashMap<String, Download> {
        self.downloads.borrow().clone()
    }

    pub fn install_error(&self, name: &str) -> Option<String> {
        self.install_errors.borrow().get(name).cloned()
    }

    /// Whether `name` waits for the running download to end.
    pub fn is_waiting(&self, name: &str) -> bool {
        self.waiting.borrow().iter().any(|other| other == name)
    }

    /// Downloads a model on a worker thread; progress reaches the main thread as events.
    /// While another downloads it waits its turn, as installs share one lock.
    pub fn download(self: &Rc<Self>, name: &str) {
        self.install_errors.borrow_mut().remove(name);
        if !self.downloads.borrow().is_empty() {
            if !self.downloads.borrow().contains_key(name) && !self.is_waiting(name) {
                self.waiting.borrow_mut().push_back(name.to_owned());
            }
            self.refresh_preferences();
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.downloads.borrow_mut().insert(
            name.to_owned(),
            Download {
                done: models::arrived(name),
                total: models::asset(name).map_or(0, |asset| asset.bytes()),
                left: None,
                cancel: Arc::clone(&cancel),
            },
        );
        let events = self.download_events.clone();
        let worker_name = name.to_owned();
        let spawned = thread::Builder::new()
            .name("download".into())
            .spawn(move || {
                let begun = Instant::now();
                let mut pace: Option<models::Pace> = None;
                let mut told: Option<Instant> = None;
                let mut progress = |done: u64, total: u64| {
                    let now = begun.elapsed().as_secs_f64();
                    let pace = pace.get_or_insert_with(|| models::Pace::begin(now, done));
                    if done < total && told.is_some_and(|told| told.elapsed() < PROGRESS_EVERY) {
                        return;
                    }
                    told = Some(Instant::now());
                    drop(events.try_send(DownloadEvent::Progress {
                        name: worker_name.clone(),
                        done,
                        total,
                        left: pace.left(now, done, total),
                    }));
                };
                let result = models::install(&worker_name, &mut progress, &cancel);
                drop(events.try_send(DownloadEvent::Finished(worker_name, result)));
            });
        if let Err(e) = spawned {
            self.downloads.borrow_mut().remove(name);
            self.toast(&format!("The download could not start: {e}"));
        }
        self.refresh_preferences();
    }

    /// Stops a download, keeping what has arrived, or takes a waiting one out of the line.
    pub fn cancel_download(&self, name: &str) {
        self.waiting.borrow_mut().retain(|other| other != name);
        if let Some(download) = self.downloads.borrow().get(name) {
            download.cancel.store(true, Ordering::Relaxed);
        }
        self.refresh_preferences();
    }

    fn on_download(self: &Rc<Self>, event: DownloadEvent) {
        match event {
            DownloadEvent::Progress {
                name,
                done,
                total,
                left,
            } => {
                if let Some(download) = self.downloads.borrow_mut().get_mut(&name) {
                    (download.done, download.total, download.left) = (done, total, left);
                }
            }
            DownloadEvent::Finished(name, result) => {
                self.downloads.borrow_mut().remove(&name);
                let title = models::model(&name).map_or(name.as_str(), |model| model.title);
                match result {
                    Ok(()) if name == models::DETECTOR => {
                        self.service.configure(config(&self.settings()));
                    }
                    Ok(()) => {
                        // A first model, or a model chosen before it was installed, starts now.
                        let starts = self.settings.borrow().model == name
                            || matches!(*self.engine.borrow(), Status::Unavailable(_));
                        self.say_ready(&name, title, starts);
                        if starts {
                            self.update_settings(|settings| settings.model.clone_from(&name));
                            // Reconfiguring is idempotent, so a model already chosen loads now too.
                            self.service.configure(config(&self.settings()));
                        }
                    }
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                    Err(e) => {
                        self.toast(&format!("{title} could not be installed"));
                        self.install_errors.borrow_mut().insert(name, e.to_string());
                    }
                }
                self.download_next();
            }
        }
        self.refresh_preferences();
    }

    /// Starts the first waiting download that is still needed.
    fn download_next(self: &Rc<Self>) {
        loop {
            let Some(next) = self.waiting.borrow_mut().pop_front() else {
                return;
            };
            // The voice detector may have come with the model before it.
            if !models::installed(&next).unwrap_or(false) {
                self.download(&next);
                return;
            }
        }
    }

    /// Says that a model has arrived and, unless it `starts` by itself, offers to switch to it.
    fn say_ready(&self, name: &str, title: &str, starts: bool) {
        let message = format!("{title} is ready");
        if starts || (self.window.borrow().is_none() && self.preferences.borrow().is_none()) {
            self.toast(&message);
            return;
        }
        let toast = plain_toast(&message);
        toast.set_button_label(Some("Use it"));
        toast.set_action_name(Some("app.use-model"));
        toast.set_action_target_value(Some(&name.to_variant()));
        toast.set_timeout(0);
        self.show_toast(toast);
    }

    /// Deletes what an unfinished download left.
    pub fn discard_download(&self, name: &str) {
        if self.downloads.borrow().contains_key(name) {
            return;
        }
        self.install_errors.borrow_mut().remove(name);
        if let Err(e) = models::discard(name) {
            self.toast(&format!(
                "The unfinished download could not be deleted: {e}"
            ));
        }
        self.refresh_preferences();
    }

    pub fn remove_model(self: &Rc<Self>, name: &str) {
        if self.settings.borrow().model == name {
            return;
        }
        match models::remove(name) {
            Ok(()) => self.refresh_preferences(),
            Err(e) => self.toast(&format!("The model could not be removed: {e}")),
        }
    }

    pub fn refresh_preferences(&self) {
        if let Some(preferences) = self.preferences.borrow().as_ref() {
            preferences.refresh();
        }
    }
}

/// Saves recovered transcription `text` to `history` (if non-empty) and only
/// deletes `wav_path` once the text is safely stored. Returns `(message, saved_to_history)`.
fn complete_recovered(
    wav_path: &Path,
    text: &str,
    seconds: f32,
    model: &str,
    history: Option<&mut History>,
) -> (String, bool) {
    if text.is_empty() {
        return (
            "No words were recognised. The recording is still kept, so you can try another \
             model or delete it."
                .into(),
            false,
        );
    }
    let Some(history) = history else {
        return (
            "History is unavailable, so the transcribed audio is still kept.".into(),
            false,
        );
    };
    match history.add_starred(now(), seconds, model, text) {
        Ok(_) => {
            if let Err(e) = crate::unfinished::remove(wav_path) {
                eprintln!("yawp: could not delete a recovered recording: {e}");
            }
            (
                "The recording is transcribed and saved in history, starred.".into(),
                true,
            )
        }
        Err(e) => (
            format!("History could not be saved ({e}), so the audio is still kept."),
            false,
        ),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn temp_dir(label: &str) -> io::Result<PathBuf> {
        let dir = std::env::temp_dir().join(format!("yawp-app-{}-{label}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir)?;
        Ok(dir)
    }

    #[test]
    fn corrupt_settings_set_aside_once_without_restart_churn() -> io::Result<()> {
        let dir = temp_dir("settings-recover")?;
        let path = dir.join("settings.json");
        fs::write(&path, "{broken json")?;

        let (first, notices1) = load_settings_or_recover(&path);
        assert_eq!(first, Settings::default());
        assert_eq!(notices1.len(), 1);
        let damaged = dir.join("settings.json.damaged");
        assert!(damaged.is_file());
        assert_eq!(fs::read_to_string(&damaged)?, "{broken json");

        // Second launch must load clean defaults without creating .damaged-2.
        let (second, notices2) = load_settings_or_recover(&path);
        assert_eq!(second, Settings::default());
        assert_eq!(notices2, Vec::<String>::new());
        assert!(!dir.join("settings.json.damaged-2").exists());
        fs::remove_dir_all(dir)
    }

    #[test]
    fn recovered_audio_is_kept_when_history_unavailable_or_save_fails() -> io::Result<()> {
        let dir = temp_dir("recover-audio")?;
        let wav = dir.join("123.wav");
        fs::write(&wav, b"wavdata")?;

        // History unavailable: audio stays and message does not claim no words.
        let (msg, saved) = complete_recovered(&wav, "hello world", 1.0, "m", None);
        assert!(!saved);
        assert!(wav.is_file(), "audio must stay when history is None");
        assert!(!msg.contains("no words"), "misleading message: {msg}");

        // History save failure: open history in a subdir, then replace the subdir
        // with a regular file so append fails on write.
        let sub = dir.join("sub");
        fs::create_dir_all(&sub)?;
        let (mut bad_history, _) = History::open(sub.join("history.jsonl"))?;
        fs::remove_dir_all(&sub)?;
        fs::write(&sub, b"x")?;
        let (msg, saved) =
            complete_recovered(&wav, "hello world", 1.0, "m", Some(&mut bad_history));
        assert!(!saved);
        assert!(wav.is_file(), "audio must stay when history.add fails");
        assert!(!msg.contains("no words"), "misleading message: {msg}");

        // Successful history save: starred entry written and WAV deleted.
        let hist_path = dir.join("history.jsonl");
        let (mut ok_history, _) = History::open(hist_path)?;
        let (msg, saved) = complete_recovered(&wav, "hello world", 1.0, "m", Some(&mut ok_history));
        assert!(saved);
        assert!(!wav.exists(), "audio deleted only after history save");
        assert_eq!(ok_history.items().len(), 1);
        assert!(ok_history.items()[0].starred);
        assert!(msg.contains("starred"));

        // No words: another model may still hear them, so the audio stays.
        let empty_wav = dir.join("456.wav");
        fs::write(&empty_wav, b"wavdata")?;
        let (msg, saved) = complete_recovered(&empty_wav, "", 1.0, "m", Some(&mut ok_history));
        assert!(!saved);
        assert!(empty_wav.is_file());
        assert!(msg.contains("still kept"), "{msg}");

        fs::remove_dir_all(dir)
    }
}
