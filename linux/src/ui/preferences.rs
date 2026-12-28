//! Preferences: dictation and history choices, the models to download and pick
//! from, and how to bind the shortcut.

use std::{
    cell::{Cell, RefCell},
    path::Path,
    rc::{Rc, Weak},
};

use adw::prelude::*;
use gtk::glib;

use super::window::plural;
use crate::{
    app::App,
    login, models, paths, portal,
    settings::{Appearance, Keep, PAUSE_RANGE, Settings, THREAD_RANGE},
    typing::{self, Desktop, Session},
};

struct LanguageRow {
    row: adw::ComboRow,
    extra: Rc<RefCell<Option<String>>>,
    syncing: Rc<Cell<bool>>,
}

impl LanguageRow {
    fn sync(&self, visible: bool, configured: Option<&str>) {
        self.row.set_visible(visible);
        if !visible {
            return;
        }
        let effective = models::effective_language(configured);
        let (extra, index) = resolve_language_selection(&effective);
        self.syncing.set(true);
        if *self.extra.borrow() != extra {
            let mut labels: Vec<&str> = models::STREAMING_LANGUAGES
                .iter()
                .map(|lang| lang.label)
                .collect();
            if let Some(code) = extra.as_deref() {
                labels.push(code);
                self.row
                    .set_subtitle(&format!("Custom language code: {code}"));
            } else {
                self.row.set_subtitle(DEFAULT_LANGUAGE_SUBTITLE);
            }
            self.row.set_model(Some(&gtk::StringList::new(&labels)));
            *self.extra.borrow_mut() = extra;
        }
        self.row.set_selected(index);
        self.syncing.set(false);
    }
}

pub struct Preferences {
    app: Weak<App>,
    dialog: adw::PreferencesDialog,
    models: Vec<ModelRow>,
    custom_models: Vec<CustomModelRow>,
    /// Language choice for `nemotron-3.5`; hidden for models that do not take one.
    language: LanguageRow,
    /// Failed dictations kept as audio; hidden when there are none.
    unfinished: adw::PreferencesGroup,
    unfinished_rows: RefCell<Vec<adw::ActionRow>>,
    portal_paste_row: Option<adw::ActionRow>,
    portal_shortcuts_group: adw::PreferencesGroup,
    portal_shortcuts: RefCell<Vec<(String, adw::ActionRow)>>,
}

struct CustomModelRow {
    name: String,
    choose: gtk::CheckButton,
    size: gtk::Label,
}

struct ModelRow {
    name: &'static str,
    row: adw::ActionRow,
    choose: gtk::CheckButton,
    download: gtk::Button,
    progress: gtk::ProgressBar,
    /// Goes on with a download that stopped before its end.
    resume: gtk::Button,
    cancel: gtk::Button,
    size: gtk::Label,
    /// Deletes the model, or what an unfinished download left of it.
    remove: gtk::Button,
}

impl Preferences {
    pub fn new(app: &Rc<App>) -> Self {
        let dialog = adw::PreferencesDialog::builder()
            .search_enabled(false)
            .build();
        let (general, portal_paste_row) = general(app);
        let unfinished = adw::PreferencesGroup::builder()
            .title("Unfinished recordings")
            .description(
                "Dictations that failed, kept so they are not lost. Trying again uses the \
                 model chosen now; the text goes to history.",
            )
            .build();
        general.add(&unfinished);
        dialog.add(&general);
        let (page, models, custom_models, language) = models_page(app);
        dialog.add(&page);
        dialog.add(&super::words::page(app));
        dialog.add(&polish_page(app));
        let (shortcuts_page, portal_shortcuts_group, portal_shortcuts) = shortcut_page(app);
        dialog.add(&shortcuts_page);
        let preferences = Self {
            app: Rc::downgrade(app),
            dialog,
            models,
            custom_models,
            language,
            unfinished,
            unfinished_rows: RefCell::default(),
            portal_paste_row,
            portal_shortcuts_group,
            portal_shortcuts: RefCell::new(portal_shortcuts),
        };
        preferences.refresh();
        preferences
    }

    pub fn widget(&self) -> adw::PreferencesDialog {
        self.dialog.clone()
    }

    /// Brings model rows up to date with what is installed, downloading and
    /// chosen, and lists the unfinished recordings.
    pub fn refresh(&self) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        self.refresh_unfinished(&app);
        self.refresh_portal_paste();
        self.refresh_portal_shortcuts(&app);
        let settings = app.settings();
        let chosen = settings.model;
        let show_language = models::supports_language_choice(&chosen)
            && models::installed(&chosen).unwrap_or(false);
        self.language
            .sync(show_language, settings.language.as_deref());
        let downloads = app.downloads();
        let running = downloads
            .keys()
            .find_map(|name| models::model(name))
            .map_or("the voice detector", |model| model.title);
        for row in &self.models {
            let installed = models::installed(row.name).unwrap_or(false);
            let download = downloads.get(row.name);
            let waiting = app.is_waiting(row.name);
            let arrived = models::arrived(row.name);
            let idle = !installed && download.is_none() && !waiting;
            row.choose.set_sensitive(installed);
            row.choose.set_active(installed && chosen == row.name);
            row.download.set_visible(idle && arrived == 0);
            row.resume.set_visible(idle && arrived > 0);
            row.progress.set_visible(download.is_some());
            row.cancel.set_visible(download.is_some() || waiting);
            row.size.set_visible(installed);
            if installed {
                row.size
                    .set_text(&models::disk_usage(row.name).map_or_else(|_| String::new(), size));
            }
            let total = models::asset(row.name).map_or(0, |asset| asset.bytes());
            let error = app.install_error(row.name).filter(|_| idle);
            let subtitle = if let Some(download) = download {
                row.progress
                    .set_fraction(fraction(download.done, download.total));
                downloading(download.done, download.total, download.left)
            } else if waiting {
                format!("Next, after {running}")
            } else if let Some(error) = &error
                && arrived > 0
            {
                format!("Stopped at {} of {}. {error}", size(arrived), size(total))
            } else if let Some(error) = &error {
                format!("Download failed. {error}")
            } else if idle && arrived > 0 {
                format!("Stopped at {} of {}", size(arrived), size(total))
            } else {
                models::model(row.name).map_or_else(String::new, |model| model.summary.to_owned())
            };
            row.row.set_subtitle(&subtitle);
            if error.is_some() {
                row.row.add_css_class("failed");
            } else {
                row.row.remove_css_class("failed");
            }
            row.remove.set_visible(installed || (idle && arrived > 0));
            row.remove.set_sensitive(!installed || chosen != row.name);
            let remove = if installed {
                "Remove from this computer"
            } else {
                "Delete the unfinished download"
            };
            row.remove.set_tooltip_text(Some(remove));
            row.remove
                .update_property(&[gtk::accessible::Property::Label(remove)]);
        }
        for row in &self.custom_models {
            let installed = models::installed(&row.name).unwrap_or(false);
            row.choose.set_sensitive(installed);
            row.choose.set_active(installed && chosen == row.name);
            row.size.set_visible(installed);
            if installed {
                row.size
                    .set_text(&models::disk_usage(&row.name).map_or_else(|_| String::new(), size));
            }
        }
    }
}

impl Preferences {
    fn refresh_portal_paste(&self) {
        let Some(row) = &self.portal_paste_row else {
            return;
        };
        row.set_subtitle(match portal::remote_paste_status() {
            portal::RemotePasteStatus::Ready => "Allowed — yawp can paste into focused windows",
            portal::RemotePasteStatus::Declined => {
                "Not allowed — click Allow to enable automatic pasting"
            }
            portal::RemotePasteStatus::NeedsPermission => {
                "Grant one-time desktop permission so yawp can paste into focused windows"
            }
        });
    }

    fn refresh_portal_shortcuts(&self, app: &Rc<App>) {
        let available = app.has_global_shortcuts();
        self.portal_shortcuts_group.set_visible(available);
        if !available {
            return;
        }
        let bound = app.bound_shortcuts();
        for (id, row) in self.portal_shortcuts.borrow().iter() {
            let trigger = bound
                .iter()
                .find(|s| s.id == *id)
                .map(|s| s.trigger.as_str())
                .filter(|t| !t.is_empty())
                .unwrap_or("Not set");
            row.set_subtitle(trigger);
        }
    }

    fn refresh_unfinished(&self, app: &Rc<App>) {
        for row in self.unfinished_rows.borrow_mut().drain(..) {
            self.unfinished.remove(&row);
        }
        let found = paths::unfinished().and_then(|dir| crate::unfinished::list(&dir));
        let found = match found {
            Ok(found) => found,
            Err(e) => {
                eprintln!("yawp: cannot list unfinished recordings: {e}");
                Vec::new()
            }
        };
        self.unfinished.set_visible(!found.is_empty());
        for recording in found {
            let when = glib::DateTime::from_unix_local(recording.at)
                .and_then(|time| time.format("%e %B, %H:%M"))
                .map_or_else(|_| String::new(), |text| text.trim().to_owned());
            let row = adw::ActionRow::builder()
                .title(when)
                .subtitle(format!("{:.0} s", recording.seconds.max(1.0)))
                .build();
            let again = gtk::Button::builder()
                .label("Try again")
                .valign(gtk::Align::Center)
                .build();
            again.add_css_class("line");
            let weak = Rc::downgrade(app);
            let path = recording.path.clone();
            again.connect_clicked(move |button| {
                if let Some(app) = weak.upgrade() {
                    button.set_sensitive(false);
                    app.retry(&path);
                }
            });
            let delete = gtk::Button::builder()
                .icon_name("user-trash-symbolic")
                .tooltip_text("Delete the recording")
                .valign(gtk::Align::Center)
                .build();
            delete.add_css_class("flat");
            delete.add_css_class("trash");
            delete.update_property(&[gtk::accessible::Property::Label("Delete the recording")]);
            let weak = Rc::downgrade(app);
            let path = recording.path;
            delete.connect_clicked(move |button| confirm_forget(button, &weak, &path));
            row.add_suffix(&again);
            row.add_suffix(&delete);
            self.unfinished.add(&row);
            self.unfinished_rows.borrow_mut().push(row);
        }
    }
}

/// Asks before deleting an unfinished recording: nothing else has its words.
fn confirm_forget(button: &gtk::Button, app: &Weak<App>, path: &Path) {
    let confirm = adw::AlertDialog::builder()
        .heading("Delete this recording?")
        .body("What you said in it was never written down, so it is gone for good.")
        .close_response("cancel")
        .default_response("cancel")
        .build();
    confirm.add_responses(&[("cancel", "Cancel"), ("delete", "Delete")]);
    confirm.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
    let app = app.clone();
    let path = path.to_owned();
    confirm.connect_response(Some("delete"), move |_, _| {
        let Some(app) = app.upgrade() else { return };
        if let Err(e) = crate::unfinished::remove(&path) {
            app.toast(&format!("The recording could not be deleted. {e}"));
        }
        app.refresh_preferences();
    });
    confirm.present(Some(button));
}

fn general(app: &Rc<App>) -> (adw::PreferencesPage, Option<adw::ActionRow>) {
    let settings = app.settings();
    let page = adw::PreferencesPage::builder()
        .title("General")
        .icon_name("preferences-system-symbolic")
        .name("general")
        .build();

    let (dictation, paste_row) = dictation_group(app, &settings);
    page.add(&dictation);
    page.add(&history_group(app, &settings));
    page.add(&system_group(app, &settings));
    (page, paste_row)
}

fn portal_paste_row(app: &Rc<App>) -> Option<adw::ActionRow> {
    if typing::current_session() != Session::Wayland
        || typing::uses_virtual_keyboard()
        || !portal::remote_desktop_available()
    {
        return None;
    }
    let paste_row = adw::ActionRow::builder()
        .title("Automatic pasting")
        .subtitle("Grant one-time desktop permission so yawp can paste into focused windows")
        .build();
    let allow = gtk::Button::builder()
        .label("Allow…")
        .valign(gtk::Align::Center)
        .build();
    allow.add_css_class("line");
    let weak = Rc::downgrade(app);
    allow.connect_clicked(move |_| {
        if let Some(app) = weak.upgrade() {
            app.authorize_portal_paste();
        }
    });
    paste_row.add_suffix(&allow);
    Some(paste_row)
}

fn dictation_group(
    app: &Rc<App>,
    settings: &Settings,
) -> (adw::PreferencesGroup, Option<adw::ActionRow>) {
    let dictation = adw::PreferencesGroup::builder().title("Dictation").build();
    let indicator = adw::SwitchRow::builder()
        .title("Recording indicator")
        .subtitle("A small pill at the top of the screen while yawp listens")
        .active(settings.indicator)
        .build();
    if !super::indicator::is_supported() {
        indicator.set_sensitive(false);
        indicator.set_subtitle("This desktop does not support overlays (wlr layer shell)");
    }
    let weak = Rc::downgrade(app);
    indicator.connect_active_notify(move |row| {
        if let Some(app) = weak.upgrade() {
            app.update_settings(|s| s.indicator = row.is_active());
        }
    });
    dictation.add(&indicator);
    let paste_row = portal_paste_row(app);
    if let Some(row) = &paste_row {
        dictation.add(row);
    }
    let pause = adw::SpinRow::builder()
        .title("Pause that ends a phrase")
        .subtitle("Seconds. Shorter shows text sooner; longer keeps sentences whole")
        .adjustment(&gtk::Adjustment::new(
            f64::from(settings.pause_seconds),
            f64::from(PAUSE_RANGE.0),
            f64::from(PAUSE_RANGE.1),
            0.1,
            0.5,
            0.0,
        ))
        .digits(1)
        .build();
    let weak = Rc::downgrade(app);
    pause.connect_value_notify(move |row| {
        if let Some(app) = weak.upgrade() {
            #[expect(clippy::cast_possible_truncation, reason = "a tenth of a second")]
            let seconds = row.value() as f32;
            app.update_settings(|s| s.pause_seconds = seconds);
        }
    });
    dictation.add(&pause);
    dictation.add(&microphone_row(app, settings));
    let sounds = adw::SwitchRow::builder()
        .title("Make a little noise")
        .subtitle("A chirp when recording starts and stops")
        .active(settings.sounds)
        .build();
    let weak = Rc::downgrade(app);
    sounds.connect_active_notify(move |row| {
        if let Some(app) = weak.upgrade() {
            app.update_settings(|s| s.sounds = row.is_active());
        }
    });
    dictation.add(&sounds);
    let spoken = adw::SwitchRow::builder()
        .title("Take orders")
        .subtitle("Say \"new paragraph\", \"new line\", or \"scratch that\"")
        .active(settings.spoken_commands)
        .build();
    let weak = Rc::downgrade(app);
    spoken.connect_active_notify(move |row| {
        if let Some(app) = weak.upgrade() {
            app.update_settings(|s| s.spoken_commands = row.is_active());
        }
    });
    dictation.add(&spoken);
    let fillers = adw::SwitchRow::builder()
        .title("Lose the ums")
        .subtitle("And uh, er and hmm")
        .active(settings.drop_fillers)
        .build();
    let weak = Rc::downgrade(app);
    fillers.connect_active_notify(move |row| {
        if let Some(app) = weak.upgrade() {
            app.update_settings(|s| s.drop_fillers = row.is_active());
        }
    });
    dictation.add(&fillers);
    let auto_clean = adw::SwitchRow::builder()
        .title("Auto-clean dictations")
        .subtitle(
            "Tidy names, punctuation, and questions with your AI Polish model. Sentences are \
             sent as you speak, so cancelling may not stop them; without a reply your words \
             stay as heard",
        )
        .active(settings.auto_clean)
        .build();
    let weak = Rc::downgrade(app);
    auto_clean.connect_active_notify(move |row| {
        if let Some(app) = weak.upgrade() {
            app.update_settings(|s| s.auto_clean = row.is_active());
        }
    });
    dictation.add(&auto_clean);
    (dictation, paste_row)
}

/// The microphone to record from. One that was chosen but is not connected now
/// stays listed, so opening Preferences never changes the choice by itself.
fn microphone_row(app: &Rc<App>, settings: &Settings) -> adw::ComboRow {
    let connected = crate::capture::microphones();
    let mut names = connected.clone();
    if let Some(chosen) = &settings.microphone
        && !names.contains(chosen)
    {
        names.push(chosen.clone());
    }
    let mut labels = vec!["System default".to_owned()];
    labels.extend(names.iter().map(|name| {
        if connected.contains(name) {
            name.clone()
        } else {
            format!("{name} (not connected)")
        }
    }));
    let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
    let selected = settings
        .microphone
        .as_ref()
        .and_then(|chosen| names.iter().position(|name| name == chosen))
        .map_or(0, |i| i + 1);
    let row = adw::ComboRow::builder()
        .title("Microphone")
        .subtitle("If it is not connected, yawp uses the system default. Earbuds take a second or two to start, and music through them sounds worse while yawp listens")
        .model(&gtk::StringList::new(&labels))
        .selected(u32::try_from(selected).unwrap_or(0))
        .build();
    let weak = Rc::downgrade(app);
    row.connect_selected_notify(move |row| {
        let Some(app) = weak.upgrade() else { return };
        let chosen = usize::try_from(row.selected())
            .ok()
            .and_then(|i| i.checked_sub(1))
            .and_then(|i| names.get(i).cloned());
        app.update_settings(|s| s.microphone = chosen);
    });
    row
}

fn history_group(app: &Rc<App>, settings: &Settings) -> adw::PreferencesGroup {
    let history = adw::PreferencesGroup::builder()
        .title("History")
        .description("Kept only on this computer, readable only by you")
        .build();
    history.add(&keep_row(app, settings.keep));
    let clear_button = gtk::Button::builder()
        .label("Delete all…")
        .valign(gtk::Align::Center)
        .build();
    clear_button.add_css_class("quiet-destructive");
    let clear = adw::ActionRow::builder()
        .title("Delete all dictations")
        .subtitle("Starred ones too. This cannot be undone")
        .build();
    clear.add_suffix(&clear_button);
    let weak = Rc::downgrade(app);
    clear_button.connect_clicked(move |button| {
        let Some(app) = weak.upgrade() else { return };
        let confirm = adw::AlertDialog::builder()
            .heading("Delete all dictations?")
            .body("Every dictation in history, starred ones included, is deleted for good.")
            .close_response("cancel")
            .default_response("cancel")
            .build();
        confirm.add_responses(&[("cancel", "Cancel"), ("delete", "Delete all")]);
        confirm.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
        let weak = Rc::downgrade(&app);
        confirm.connect_response(Some("delete"), move |_, _| {
            if let Some(app) = weak.upgrade()
                && app.change_history(crate::history::History::clear).is_some()
            {
                app.refresh_window();
                app.toast("History deleted");
            }
        });
        confirm.present(Some(button));
    });
    history.add(&clear);
    history
}

/// How long history lasts. A shorter time deletes what is older at once, so if
/// there is any, yawp asks first (DECISIONS.md D75).
fn keep_row(app: &Rc<App>, current: Keep) -> adw::ComboRow {
    let labels = Keep::ALL.map(Keep::label);
    let position = |keep: Keep| {
        let at = Keep::ALL.iter().position(|other| *other == keep);
        at.and_then(|i| u32::try_from(i).ok()).unwrap_or(0)
    };
    let row = adw::ComboRow::builder()
        .title("Keep dictations")
        .subtitle("Starred dictations are always kept")
        .model(&gtk::StringList::new(&labels))
        .selected(position(current))
        .build();
    let weak = Rc::downgrade(app);
    row.connect_selected_notify(move |row| {
        let chosen = usize::try_from(row.selected())
            .ok()
            .and_then(|i| Keep::ALL.get(i).copied());
        let (Some(app), Some(keep)) = (weak.upgrade(), chosen) else {
            return;
        };
        // Also when the choice is put back below.
        if keep == app.settings().keep {
            return;
        }
        let count = app.with_history(|history| {
            history.map_or(0, |history| history.expiring(keep, crate::app::now()))
        });
        if count == 0 {
            app.update_settings(|s| s.keep = keep);
            return;
        }
        let confirm = adw::AlertDialog::builder()
            .heading(format!("Delete {}?", plural(count, "dictation")))
            .body(match keep {
                Keep::Nothing => {
                    "Without history, all but the starred ones are deleted for good.".to_owned()
                }
                _ => format!(
                    "Everything older than {} is deleted for good, except what you starred.",
                    keep.label().to_lowercase()
                ),
            })
            .close_response("cancel")
            .default_response("cancel")
            .build();
        confirm.add_responses(&[("cancel", "Cancel"), ("delete", "Delete")]);
        confirm.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
        let weak = weak.clone();
        let shown = row.clone();
        confirm.connect_response(None, move |_, response| {
            let Some(app) = weak.upgrade() else { return };
            if response == "delete" {
                app.update_settings(|s| s.keep = keep);
            }
            // What is really set, whether it was refused or could not be saved.
            shown.set_selected(position(app.settings().keep));
        });
        confirm.present(Some(row));
    });
    row
}

/// A drop-down of fixed choices, saved to settings as soon as one is picked.
fn choice_row<T: Copy + PartialEq + 'static>(
    app: &Rc<App>,
    title: &str,
    subtitle: &str,
    choices: &[(T, &str)],
    current: T,
    set: fn(&mut Settings, T),
) -> adw::ComboRow {
    let labels: Vec<&str> = choices.iter().map(|(_, label)| *label).collect();
    let row = adw::ComboRow::builder()
        .title(title)
        .subtitle(subtitle)
        .model(&gtk::StringList::new(&labels))
        .selected(
            choices
                .iter()
                .position(|(value, _)| *value == current)
                .and_then(|i| u32::try_from(i).ok())
                .unwrap_or(0),
        )
        .build();
    let values: Vec<T> = choices.iter().map(|(value, _)| *value).collect();
    let weak = Rc::downgrade(app);
    row.connect_selected_notify(move |row| {
        let chosen = usize::try_from(row.selected())
            .ok()
            .and_then(|i| values.get(i).copied());
        if let (Some(app), Some(chosen)) = (weak.upgrade(), chosen) {
            app.update_settings(|s| set(s, chosen));
        }
    });
    row
}

fn system_group(app: &Rc<App>, settings: &Settings) -> adw::PreferencesGroup {
    let system = adw::PreferencesGroup::builder().title("System").build();
    system.add(&choice_row(
        app,
        "Appearance",
        "Light, dark, or the same as the desktop",
        &Appearance::ALL.map(|appearance| (appearance, appearance.label())),
        settings.appearance,
        |s, appearance| s.appearance = appearance,
    ));
    let at_login = adw::SwitchRow::builder()
        .title("Start at login")
        .subtitle("Ready for your shortcut as soon as you log in")
        .active(login::enabled().unwrap_or(false))
        .build();
    let weak = Rc::downgrade(app);
    let reverting = Rc::new(Cell::new(false));
    at_login.connect_active_notify(move |row| {
        let Some(app) = weak.upgrade() else { return };
        if reverting.get() {
            return;
        }
        if let Err(e) = login::set(row.is_active()) {
            app.toast(&format!("Couldn't change start at login. {e}"));
            // Show what is really set up, not what was asked for.
            reverting.set(true);
            row.set_active(login::enabled().unwrap_or(false));
            reverting.set(false);
        }
    });
    system.add(&at_login);
    let threads = adw::SpinRow::builder()
        .title("Processor threads")
        .subtitle("4 is fastest on most laptops")
        .adjustment(&gtk::Adjustment::new(
            f64::from(settings.threads),
            f64::from(THREAD_RANGE.0),
            f64::from(THREAD_RANGE.1),
            1.0,
            2.0,
            0.0,
        ))
        .build();
    let weak = Rc::downgrade(app);
    threads.connect_value_notify(move |row| {
        if let Some(app) = weak.upgrade() {
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "the adjustment keeps it within 1 to 16"
            )]
            let threads = row.value().round() as u16;
            app.update_settings(|s| s.threads = threads);
        }
    });
    system.add(&threads);
    system
}

const DEFAULT_LANGUAGE_SUBTITLE: &str = "Pick the language you speak, or let the model guess";

fn resolve_language_selection(effective: &str) -> (Option<String>, u32) {
    if let Some(index) = models::STREAMING_LANGUAGES
        .iter()
        .position(|lang| lang.code == effective)
    {
        (None, u32::try_from(index).unwrap_or(0))
    } else {
        (
            Some(effective.to_owned()),
            u32::try_from(models::STREAMING_LANGUAGES.len()).unwrap_or(0),
        )
    }
}

fn models_page(
    app: &Rc<App>,
) -> (
    adw::PreferencesPage,
    Vec<ModelRow>,
    Vec<CustomModelRow>,
    LanguageRow,
) {
    let page = adw::PreferencesPage::builder()
        .title("Models")
        .icon_name("audio-input-microphone-symbolic")
        .name("models")
        .build();
    let group = adw::PreferencesGroup::builder()
        .title("Speech models")
        .description(
            "Speech becomes text on this computer; no recording ever leaves it. Downloads are checked against a recorded fingerprint before use.",
        )
        .build();
    // The first radio button anchors the group the others join.
    let mut anchor: Option<gtk::CheckButton> = None;
    let rows: Vec<ModelRow> = models::MODELS
        .iter()
        .map(|model| {
            let row = model_row(app, model, anchor.as_ref());
            anchor.get_or_insert_with(|| row.choose.clone());
            row
        })
        .collect();
    for row in &rows {
        group.add(&row.row);
    }
    let labels: Vec<&str> = models::STREAMING_LANGUAGES
        .iter()
        .map(|lang| lang.label)
        .collect();
    let syncing_language = Rc::new(Cell::new(false));
    let language_extra: Rc<RefCell<Option<String>>> = Rc::default();
    let language_row = adw::ComboRow::builder()
        .use_markup(false)
        .title("Language")
        .subtitle(DEFAULT_LANGUAGE_SUBTITLE)
        .enable_search(true)
        .model(&gtk::StringList::new(&labels))
        .visible(false)
        .build();
    let weak = Rc::downgrade(app);
    let syncing = Rc::clone(&syncing_language);
    let extra = Rc::clone(&language_extra);
    language_row.connect_selected_notify(move |row| {
        if syncing.get() {
            return;
        }
        let chosen = usize::try_from(row.selected()).ok().and_then(|i| {
            models::STREAMING_LANGUAGES
                .get(i)
                .map(|lang| lang.code.to_owned())
                .or_else(|| {
                    (i == models::STREAMING_LANGUAGES.len())
                        .then(|| extra.borrow().clone())
                        .flatten()
                })
        });
        if let (Some(app), Some(code)) = (weak.upgrade(), chosen) {
            // Defer out of notify::selected so syncing an unlisted custom item does not
            // swap the ComboRow model inside its own signal emission.
            glib::idle_add_local_once(move || {
                app.update_settings(|s| s.language = Some(code));
            });
        }
    });
    group.add(&language_row);
    page.add(&group);

    let custom = models::custom_models();
    let mut custom_rows = Vec::with_capacity(custom.len());
    if !custom.is_empty() {
        let custom_group = adw::PreferencesGroup::builder()
            .title("Custom models")
            .description("User-added models found in ~/.local/share/yawp/models/")
            .build();
        for model in custom {
            let (action_row, row) = custom_model_row(app, &model, anchor.as_ref());
            custom_group.add(&action_row);
            custom_rows.push(row);
        }
        page.add(&custom_group);
    }
    (
        page,
        rows,
        custom_rows,
        LanguageRow {
            row: language_row,
            extra: language_extra,
            syncing: syncing_language,
        },
    )
}

fn custom_model_row(
    app: &Rc<App>,
    model: &models::CustomModel,
    group: Option<&gtk::CheckButton>,
) -> (adw::ActionRow, CustomModelRow) {
    let choose = gtk::CheckButton::builder()
        .valign(gtk::Align::Center)
        .build();
    choose.update_property(&[gtk::accessible::Property::Label(&model.name)]);
    choose.set_group(group);
    let size_label = gtk::Label::new(None);
    size_label.add_css_class("size");
    let row = adw::ActionRow::builder()
        .use_markup(false)
        .title(&model.name)
        .subtitle(format!("Custom · {}", model.family))
        .activatable_widget(&choose)
        .build();
    row.add_css_class("model");
    row.add_prefix(&choose);
    row.add_suffix(&size_label);
    let name = model.name.clone();
    let weak = Rc::downgrade(app);
    choose.connect_toggled(move |button| {
        if button.is_active()
            && let Some(app) = weak.upgrade()
        {
            app.update_settings(|s| name.clone_into(&mut s.model));
        }
    });
    (
        row,
        CustomModelRow {
            name: model.name.clone(),
            choose,
            size: size_label,
        },
    )
}

fn model_row(app: &Rc<App>, model: &models::Model, group: Option<&gtk::CheckButton>) -> ModelRow {
    let choose = gtk::CheckButton::builder()
        .valign(gtk::Align::Center)
        .build();
    choose.update_property(&[gtk::accessible::Property::Label(model.title)]);
    choose.set_group(group);
    let download = download_button(model);
    let progress = gtk::ProgressBar::builder()
        .valign(gtk::Align::Center)
        .width_request(120)
        .build();
    progress.add_css_class("download");
    let cancel = gtk::Button::builder()
        .icon_name("window-close-symbolic")
        .tooltip_text("Stop. What has arrived is kept")
        .valign(gtk::Align::Center)
        .build();
    cancel.update_property(&[gtk::accessible::Property::Label("Stop the download")]);
    cancel.add_css_class("flat");
    cancel.add_css_class("circular");
    let resume = gtk::Button::builder()
        .label("Resume")
        .valign(gtk::Align::Center)
        .build();
    resume.add_css_class("download");
    let size_label = gtk::Label::new(None);
    size_label.add_css_class("size");
    let remove = gtk::Button::builder()
        .icon_name("user-trash-symbolic")
        .valign(gtk::Align::Center)
        .build();
    remove.add_css_class("flat");
    remove.add_css_class("circular");

    let row = adw::ActionRow::builder()
        .use_markup(false)
        .title(model.title)
        .subtitle(model.summary)
        .activatable_widget(&choose)
        .build();
    row.add_css_class("model");
    row.add_prefix(&choose);
    for suffix in [
        download.upcast_ref::<gtk::Widget>(),
        progress.upcast_ref(),
        resume.upcast_ref(),
        cancel.upcast_ref(),
        size_label.upcast_ref(),
        remove.upcast_ref(),
    ] {
        row.add_suffix(suffix);
    }
    let name = model.name;
    let weak = Rc::downgrade(app);
    choose.connect_toggled(move |button| {
        if button.is_active()
            && let Some(app) = weak.upgrade()
        {
            app.update_settings(|s| name.clone_into(&mut s.model));
        }
    });
    let weak = Rc::downgrade(app);
    download.connect_clicked(move |_| {
        if let Some(app) = weak.upgrade() {
            app.download(name);
        }
    });
    let weak = Rc::downgrade(app);
    resume.connect_clicked(move |_| {
        if let Some(app) = weak.upgrade() {
            app.download(name);
        }
    });
    let weak = Rc::downgrade(app);
    cancel.connect_clicked(move |_| {
        if let Some(app) = weak.upgrade() {
            app.cancel_download(name);
        }
    });
    let weak = Rc::downgrade(app);
    remove.connect_clicked(move |_| {
        if let Some(app) = weak.upgrade() {
            if models::installed(name).unwrap_or(false) {
                app.remove_model(name);
            } else {
                app.discard_download(name);
            }
        }
    });
    ModelRow {
        name,
        row: row.clone(),
        choose,
        download,
        progress,
        resume,
        cancel,
        size: size_label,
        remove,
    }
}

/// The model's size with a download glyph; ink for the recommended model only.
fn download_button(model: &models::Model) -> gtk::Button {
    let bytes = models::asset(model.name).map_or(0, |asset| asset.bytes());
    let download = gtk::Button::builder()
        .child(
            &adw::ButtonContent::builder()
                .icon_name("document-save-symbolic")
                .label(size(bytes))
                .build(),
        )
        .tooltip_text("Download")
        .valign(gtk::Align::Center)
        .build();
    download.update_property(&[gtk::accessible::Property::Label(&format!(
        "Download {}, {}",
        model.title,
        size(bytes)
    ))]);
    download.add_css_class("download");
    // Only the recommended model shouts; the others are there when wanted.
    if model.name == models::MODELS[0].name {
        download.add_css_class("suggested-action");
    }
    download
}

fn polish_page(app: &Rc<App>) -> adw::PreferencesPage {
    let settings = app.settings();
    let page = adw::PreferencesPage::builder()
        .title("Pages & Polish")
        .icon_name("document-edit-symbolic")
        .name("polish")
        .build();
    page.add(&pages_folder_group(app, &settings));
    page.add(&ai_polish_group(app, &settings));
    page
}

fn pages_folder_group(app: &Rc<App>, settings: &Settings) -> adw::PreferencesGroup {
    let pages_group = adw::PreferencesGroup::builder()
        .title("Pages folder")
        .description(
            "Plain Markdown files. Leave blank for ~/Documents/yawp, or point at an Obsidian vault folder.",
        )
        .build();
    let folder = adw::EntryRow::builder()
        .title("Folder path")
        .text(settings.pages_dir.as_deref().unwrap_or(""))
        .build();
    let weak = Rc::downgrade(app);
    folder.connect_changed(move |row| {
        if let Some(app) = weak.upgrade() {
            let text = row.text().trim().to_owned();
            app.update_settings(|s| s.pages_dir = (!text.is_empty()).then_some(text));
        }
    });
    pages_group.add(&folder);
    pages_group
}

fn initial_transform_fields(
    backend: &crate::transform::TransformBackend,
) -> (bool, String, String, String, String) {
    match backend {
        crate::transform::TransformBackend::OpenAiCompatible {
            base_url,
            model,
            api_key,
        } => (
            false,
            base_url.clone(),
            model.clone(),
            api_key.clone(),
            String::from("gemini -p \"$YAWP_INSTRUCTION\""),
        ),
        crate::transform::TransformBackend::Cli { command } => (
            true,
            String::from("https://openrouter.ai/api/v1"),
            String::from(crate::transform::DEFAULT_MODEL),
            String::from("$OPENROUTER_API_KEY"),
            command.clone(),
        ),
    }
}

fn text_row(title: &str, text: &str, visible: bool) -> adw::EntryRow {
    adw::EntryRow::builder()
        .title(title)
        .text(text)
        .visible(visible)
        .build()
}

fn ai_polish_group(app: &Rc<App>, settings: &Settings) -> adw::PreferencesGroup {
    use crate::transform::TransformBackend;

    let ai_group = adw::PreferencesGroup::builder()
        .title("AI Polish")
        .description(
            "Runs when you click Polish on a Page, and after each dictation when Auto-clean is \
             enabled. Works with Gemini, DeepSeek, OpenRouter, NVIDIA Build, local Ollama, or any \
             local CLI pipe.",
        )
        .build();

    let (is_cli, init_url, init_model, init_key, init_cmd) =
        initial_transform_fields(&settings.transform);

    let mode_row = adw::ComboRow::builder()
        .title("Backend")
        .model(&gtk::StringList::new(&[
            "OpenAI-compatible HTTP (BYOK)",
            "Local CLI pipe (stdin → stdout)",
        ]))
        .selected(u32::from(is_cli))
        .build();
    let provider_row = adw::ComboRow::builder()
        .title("Provider preset")
        .subtitle(
            "Fills Base URL, model, and key variable; click Fetch models for the live catalog",
        )
        .model(&gtk::StringList::new(&[
            "Custom",
            "Google Gemini (fastest Flash-Lite)",
            "DeepSeek",
            "OpenRouter",
            "NVIDIA Build (free personal tier)",
            "Local Ollama",
        ]))
        .visible(!is_cli)
        .build();
    let base_url = text_row("Base URL", &init_url, !is_cli);
    let model = text_row("Model", &init_model, !is_cli);
    let api_key = text_row("API key or $ENV_VAR", &init_key, !is_cli);
    let cli_cmd = text_row("CLI command ($YAWP_INSTRUCTION)", &init_cmd, is_cli);

    attach_model_fetcher(app, &base_url, &api_key, &model);
    attach_provider_presets(&provider_row, &base_url, &api_key, &model);

    let save_backend = {
        let weak = Rc::downgrade(app);
        let mode_row = mode_row.clone();
        let provider_row = provider_row.clone();
        let base_url = base_url.clone();
        let model = model.clone();
        let api_key = api_key.clone();
        let cli_cmd = cli_cmd.clone();
        move || {
            let cli = mode_row.selected() == 1;
            provider_row.set_visible(!cli);
            base_url.set_visible(!cli);
            model.set_visible(!cli);
            api_key.set_visible(!cli);
            cli_cmd.set_visible(cli);
            let Some(app) = weak.upgrade() else { return };
            let next = if cli {
                TransformBackend::Cli {
                    command: cli_cmd.text().to_string(),
                }
            } else {
                TransformBackend::OpenAiCompatible {
                    base_url: base_url.text().to_string(),
                    model: model.text().to_string(),
                    api_key: api_key.text().to_string(),
                }
            };
            app.update_settings(|s| s.transform = next);
        }
    };

    let f = save_backend.clone();
    mode_row.connect_selected_notify(move |_| f());
    let f = save_backend.clone();
    base_url.connect_changed(move |_| f());
    let f = save_backend.clone();
    model.connect_changed(move |_| f());
    let f = save_backend.clone();
    api_key.connect_changed(move |_| f());
    cli_cmd.connect_changed(move |_| save_backend());
    ai_group.add(&mode_row);
    ai_group.add(&provider_row);
    for row in [base_url, api_key, model, cli_cmd] {
        ai_group.add(&row);
    }
    ai_group
}

fn attach_provider_presets(
    provider_row: &adw::ComboRow,
    base_url: &adw::EntryRow,
    api_key: &adw::EntryRow,
    model: &adw::EntryRow,
) {
    let url = base_url.clone();
    let key = api_key.clone();
    let mdl = model.clone();
    provider_row.connect_selected_notify(move |row| {
        let preset = match row.selected() {
            1 => Some((
                "https://generativelanguage.googleapis.com/v1beta/openai",
                "$GEMINI_API_KEY",
                "gemini-flash-lite-latest",
            )),
            2 => Some((
                "https://api.deepseek.com/v1",
                "$DEEPSEEK_API_KEY",
                "deepseek-chat",
            )),
            3 => Some((
                "https://openrouter.ai/api/v1",
                "$OPENROUTER_API_KEY",
                "deepseek/deepseek-v4.1-flash",
            )),
            4 => Some((
                "https://integrate.api.nvidia.com/v1",
                "$NVIDIA_API_KEY",
                "qwen/qwen4-35b-a3b",
            )),
            5 => Some(("http://localhost:11434/v1", "", "llama3.2")),
            _ => None,
        };
        if let Some((u, k, m)) = preset {
            url.set_text(u);
            key.set_text(k);
            mdl.set_text(m);
        }
    });
}

fn attach_model_fetcher(
    app: &Rc<App>,
    base_url: &adw::EntryRow,
    api_key: &adw::EntryRow,
    model: &adw::EntryRow,
) {
    let fetch_btn = gtk::Button::builder()
        .label("Fetch models")
        .tooltip_text("Query GET /models from this provider for its current model list")
        .valign(gtk::Align::Center)
        .build();
    fetch_btn.add_css_class("flat");
    model.add_suffix(&fetch_btn);

    let weak = Rc::downgrade(app);
    let url_row = base_url.clone();
    let key_row = api_key.clone();
    let model_row = model.clone();
    fetch_btn.connect_clicked(move |btn| {
        let url = url_row.text().to_string();
        let key = key_row.text().to_string();
        btn.set_sensitive(false);
        btn.set_label("Fetching…");
        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let _ = tx.send_blocking(crate::transform::list_models(&url, &key));
        });
        let weak = weak.clone();
        let btn = btn.clone();
        let model_row = model_row.clone();
        glib::spawn_future_local(async move {
            let Ok(result) = rx.recv().await else { return };
            btn.set_sensitive(true);
            btn.set_label("Fetch models");
            match result {
                Ok(models) => show_model_picker(&btn, &model_row, &models),
                Err(e) => {
                    if let Some(app) = weak.upgrade() {
                        app.toast(&format!("Could not fetch models: {e}"));
                    }
                }
            }
        });
    });
}

fn show_model_picker(anchor: &gtk::Button, target: &adw::EntryRow, models: &[String]) {
    if anchor.root().is_none() {
        return;
    }
    let popover = gtk::Popover::new();
    popover.set_parent(anchor);
    let vbox = gtk::Box::new(gtk::Orientation::Vertical, 6);
    vbox.set_margin_top(8);
    vbox.set_margin_bottom(8);
    vbox.set_margin_start(8);
    vbox.set_margin_end(8);
    let search = gtk::SearchEntry::builder()
        .placeholder_text("Filter models…")
        .build();
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .build();
    let scroll = gtk::ScrolledWindow::builder()
        .min_content_width(320)
        .min_content_height(260)
        .max_content_height(340)
        .child(&list)
        .build();
    vbox.append(&search);
    vbox.append(&scroll);
    popover.set_child(Some(&vbox));

    let populate = {
        let list = list.clone();
        let target = target.clone();
        let popover_weak = popover.downgrade();
        let all: Vec<String> = models.to_vec();
        move |query: &str| {
            while let Some(child) = list.first_child() {
                list.remove(&child);
            }
            let needle = query.trim().to_lowercase();
            for id in all
                .iter()
                .filter(|id| needle.is_empty() || id.to_lowercase().contains(&needle))
                .take(80)
            {
                let btn = gtk::Button::builder()
                    .label(id)
                    .halign(gtk::Align::Fill)
                    .build();
                btn.add_css_class("flat");
                let target = target.clone();
                let popover_weak = popover_weak.clone();
                let chosen = id.clone();
                btn.connect_clicked(move |_| {
                    target.set_text(&chosen);
                    if let Some(popover) = popover_weak.upgrade() {
                        popover.popdown();
                    }
                });
                list.append(&btn);
            }
        }
    };
    populate("");
    search.connect_search_changed(move |entry| populate(&entry.text()));
    popover.connect_closed(gtk::prelude::WidgetExt::unparent);
    popover.popup();
}

fn bin_command_prefix(name: &str) -> String {
    let exe = std::env::current_exe().ok();
    let dir = exe.as_ref().and_then(|p| p.parent());
    let path_env = std::env::var_os("PATH");
    bin_command_for_env(name, dir, path_env.as_deref())
}

fn bin_command_for_env(
    name: &str,
    bin_dir: Option<&Path>,
    path_env: Option<&std::ffi::OsStr>,
) -> String {
    let Some(dir) = bin_dir else {
        return name.to_owned();
    };
    let in_path =
        path_env.is_some_and(|paths| std::env::split_paths(paths).any(|entry| entry == dir));
    if in_path {
        name.to_owned()
    } else {
        let full = dir.join(name).to_string_lossy().into_owned();
        if full.contains(char::is_whitespace) {
            format!("\"{}\"", full.replace('\\', "\\\\").replace('"', "\\\""))
        } else {
            full
        }
    }
}

fn shortcut_page(
    app: &Rc<App>,
) -> (
    adw::PreferencesPage,
    adw::PreferencesGroup,
    Vec<(String, adw::ActionRow)>,
) {
    let page = adw::PreferencesPage::builder()
        .title("Shortcut")
        .icon_name("preferences-desktop-keyboard-shortcuts-symbolic")
        .name("shortcut")
        .build();
    let mut portal_rows = Vec::new();
    let ctl = bin_command_prefix("yawp-ctl");
    let yawp_bin = bin_command_prefix("yawp");

    // Always build the portal shortcuts group and toggle its visibility from
    // refresh_portal_shortcuts() so it appears even if Preferences opens while
    // GlobalShortcuts finishes connecting on the idle callback.
    let native = adw::PreferencesGroup::builder()
        .title("Desktop shortcuts")
        .description(
            "Choose any key or key combination in your desktop's shortcut dialog. \
             Both hold-to-talk and press-to-start/stop are supported.",
        )
        .visible(app.has_global_shortcuts())
        .build();
    let configure_row = adw::ActionRow::builder()
        .title("Configure shortcuts")
        .subtitle("Bind hold-to-talk, press-to-toggle, note and cancel")
        .build();
    let button = gtk::Button::builder()
        .label("Choose…")
        .valign(gtk::Align::Center)
        .build();
    button.add_css_class("line");
    let weak = Rc::downgrade(app);
    button.connect_clicked(move |_| {
        if let Some(app) = weak.upgrade() {
            app.configure_shortcuts();
        }
    });
    configure_row.add_suffix(&button);
    native.add(&configure_row);
    for (id, title) in [
        (portal::SHORTCUT_HOLD, "Hold to talk"),
        (portal::SHORTCUT_TOGGLE, "Press to start, press to stop"),
        (portal::SHORTCUT_NOTE, "Record a note"),
        (portal::SHORTCUT_CANCEL, "Cancel dictation"),
    ] {
        let row = adw::ActionRow::builder()
            .title(title)
            .subtitle("Not set")
            .build();
        native.add(&row);
        portal_rows.push((id.to_owned(), row));
    }
    page.add(&native);

    add_desktop_shortcut_guide(&page, typing::desktop_family(), &ctl);

    let commands = adw::PreferencesGroup::builder()
        .title("Commands")
        .description(
            "Bind these in any desktop's keyboard settings. For hold-to-talk, run start when the \
             key goes down and stop when it comes up; for press-to-toggle, bind toggle.",
        )
        .build();
    for (title, command) in [
        ("Start listening (hold key down)", format!("{ctl} start")),
        ("Stop and type (hold key up)", format!("{ctl} stop")),
        ("Press to start, press to stop", format!("{ctl} toggle")),
        ("Throw the recording away", format!("{ctl} cancel")),
        (
            "Record a note into history, or stop it",
            format!("{ctl} note"),
        ),
        (
            "Paste the last dictation again",
            format!("{ctl} paste-last"),
        ),
        ("Open this window", yawp_bin),
    ] {
        commands.add(&command_row(title, &command));
    }
    page.add(&commands);
    (page, native, portal_rows)
}

fn add_desktop_shortcut_guide(page: &adw::PreferencesPage, desktop: Desktop, ctl: &str) {
    match desktop {
        Desktop::Gnome => {
            let gnome = adw::PreferencesGroup::builder()
                .title("Ubuntu / GNOME")
                .description(
                    "Open Settings › Keyboard › View and Customize Shortcuts › Custom Shortcuts \
                     and bind a key or combo to press-to-toggle. On GNOME 48+ (Ubuntu 26.04+), \
                     use Desktop shortcuts above for hold-to-talk too.",
                )
                .build();
            gnome.add(&command_row(
                "Press to start, press to stop",
                &format!("{ctl} toggle"),
            ));
            gnome.add(&command_row("Record a note", &format!("{ctl} note")));
            page.add(&gnome);
        }
        Desktop::Kde => {
            let kde = adw::PreferencesGroup::builder()
                .title("KDE Plasma")
                .description(
                    "Use Desktop shortcuts above for hold-to-talk and press-to-toggle, or add a \
                     command under System Settings › Keyboard › Shortcuts.",
                )
                .build();
            kde.add(&command_row(
                "Press to start, press to stop",
                &format!("{ctl} toggle"),
            ));
            page.add(&kde);
        }
        Desktop::Sway | Desktop::I3 => {
            let title = if desktop == Desktop::I3 { "i3" } else { "Sway" };
            let wm = adw::PreferencesGroup::builder()
                .title(title)
                .description("Hold F9 to talk, or press Shift+F9 to start and press again to stop.")
                .build();
            wm.add(&command_row(
                "Hold to talk (key down)",
                &format!("bindsym --no-repeat F9 exec {ctl} start"),
            ));
            wm.add(&command_row(
                "Hold to talk (key up)",
                &format!("bindsym --release F9 exec {ctl} stop"),
            ));
            wm.add(&command_row(
                "Press to start, press to stop",
                &format!("bindsym Shift+F9 exec {ctl} toggle"),
            ));
            page.add(&wm);
        }
        Desktop::Cinnamon | Desktop::Xfce | Desktop::Cosmic => {
            let group = adw::PreferencesGroup::builder()
                .title("Keyboard shortcuts")
                .description(
                    "Open your desktop's Keyboard › Custom Shortcuts settings and bind a key or \
                     combination to press-to-start/stop.",
                )
                .build();
            group.add(&command_row(
                "Press to start, press to stop",
                &format!("{ctl} toggle"),
            ));
            group.add(&command_row("Record a note", &format!("{ctl} note")));
            page.add(&group);
        }
        Desktop::Hyprland | Desktop::Other => {
            let hyprland = adw::PreferencesGroup::builder()
                .title("Hyprland")
                .description(
                    "Hold F9 (or a combo like SUPER, H) to talk, or press Shift+F9 to start and \
                     press again to stop.",
                )
                .build();
            hyprland.add(&command_row(
                "Hold to talk (key down)",
                &format!("bind = , F9, exec, {ctl} start"),
            ));
            hyprland.add(&command_row(
                "Hold to talk (key up)",
                &format!("bindr = , F9, exec, {ctl} stop"),
            ));
            hyprland.add(&command_row(
                "Press to start, press to stop",
                &format!("bind = SHIFT, F9, exec, {ctl} toggle"),
            ));
            page.add(&hyprland);
        }
    }
}

fn command_row(title: &str, command: &str) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(title)
        .subtitle(command)
        .subtitle_selectable(true)
        .build();
    row.add_css_class("command");
    let copy = gtk::Button::builder()
        .icon_name("edit-copy-symbolic")
        .tooltip_text("Copy")
        .valign(gtk::Align::Center)
        .build();
    copy.add_css_class("flat");
    copy.add_css_class("circular");
    copy.update_property(&[gtk::accessible::Property::Label("Copy command")]);
    let text = command.to_owned();
    copy.connect_clicked(move |button| {
        button.clipboard().set_text(&text);
        button.set_icon_name("object-select-symbolic");
        let restore = button.downgrade();
        glib::timeout_add_local_once(std::time::Duration::from_millis(1200), move || {
            if let Some(button) = restore.upgrade() {
                button.set_icon_name("edit-copy-symbolic");
            }
        });
    });
    row.add_suffix(&copy);
    row
}

fn size(bytes: u64) -> String {
    #[expect(clippy::cast_precision_loss, reason = "display only")]
    let megabytes = bytes as f64 / 1_000_000.0;
    if megabytes >= 1000.0 {
        format!("{:.1} GB", megabytes / 1000.0)
    } else {
        format!("{megabytes:.0} MB")
    }
}

fn fraction(done: u64, total: u64) -> f64 {
    #[expect(clippy::cast_precision_loss, reason = "a progress bar")]
    let fraction = done as f64 / total.max(1) as f64;
    fraction
}

/// How far a download is, as on Android.
fn downloading(done: u64, total: u64, left: Option<f64>) -> String {
    if done >= total {
        return "Checking and unpacking".to_owned();
    }
    let amount = format!("{} of {}", size(done), size(total));
    left.map_or(amount.clone(), |left| {
        format!("{amount} · {} left", about(left))
    })
}

/// A time to wait, no more exact than the guess it is.
fn about(seconds: f64) -> String {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "whole minutes, and a cast stops at the largest number"
    )]
    let minutes = (seconds / 60.0).ceil() as u64;
    match minutes {
        0 | 1 => "under a minute".to_owned(),
        2..60 => format!("about {minutes} min"),
        60..1440 => format!("about {} h {} min", minutes / 60, minutes % 60),
        _ => "more than a day".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::{downloading, size};

    #[test]
    fn a_download_says_how_far_it_is() {
        let at = |left| downloading(312_000_000, 661_000_000, left);
        assert_eq!(at(None), "312 MB of 661 MB");
        assert_eq!(at(Some(20.0)), "312 MB of 661 MB · under a minute left");
        assert_eq!(at(Some(200.0)), "312 MB of 661 MB · about 4 min left");
        assert_eq!(at(Some(3900.0)), "312 MB of 661 MB · about 1 h 5 min left");
        assert_eq!(
            at(Some(f64::MAX)),
            "312 MB of 661 MB · more than a day left"
        );
        assert_eq!(downloading(5, 5, Some(0.0)), "Checking and unpacking");
    }

    #[test]
    fn sizes_read_naturally() {
        assert_eq!(size(108_035_095), "108 MB");
        assert_eq!(size(2_476_376_064), "2.5 GB");
    }

    #[test]
    fn unlisted_language_is_shown_instead_of_auto() {
        assert_eq!(super::resolve_language_selection("auto"), (None, 0));
        let en = crate::models::STREAMING_LANGUAGES
            .iter()
            .position(|lang| lang.code == "en")
            .and_then(|i| u32::try_from(i).ok())
            .unwrap_or(0);
        assert_eq!(super::resolve_language_selection("en"), (None, en));
        assert_eq!(
            super::resolve_language_selection("zh-HK"),
            (
                Some("zh-HK".into()),
                u32::try_from(crate::models::STREAMING_LANGUAGES.len()).unwrap_or(0)
            )
        );
    }

    #[test]
    fn bin_command_uses_full_quoted_path_when_bin_dir_is_not_in_path() {
        let bin = std::path::Path::new("/home/a/.local/bin");
        assert_eq!(
            super::bin_command_for_env(
                "yawp-ctl",
                Some(bin),
                Some(std::ffi::OsStr::new("/usr/bin:/bin"))
            ),
            "/home/a/.local/bin/yawp-ctl"
        );
        assert_eq!(
            super::bin_command_for_env(
                "yawp-ctl",
                Some(bin),
                Some(std::ffi::OsStr::new("/home/a/.local/bin:/usr/bin"))
            ),
            "yawp-ctl"
        );
        let spaced = std::path::Path::new("/home/a b/.local/bin");
        assert_eq!(
            super::bin_command_for_env(
                "yawp-ctl",
                Some(spaced),
                Some(std::ffi::OsStr::new("/usr/bin"))
            ),
            "\"/home/a b/.local/bin/yawp-ctl\""
        );
    }
}
