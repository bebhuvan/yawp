//! Preferences: dictation and history choices, the models to download and pick
//! from, and how to bind the shortcut.

use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
};

use adw::prelude::*;
use gtk::glib;

use crate::{
    app::App,
    login, models, paths,
    settings::{Appearance, Keep, PAUSE_RANGE, Settings, THREAD_RANGE},
};

pub struct Preferences {
    app: Weak<App>,
    dialog: adw::PreferencesDialog,
    models: Vec<ModelRow>,
    /// Failed dictations kept as audio; hidden when there are none.
    unfinished: adw::PreferencesGroup,
    unfinished_rows: RefCell<Vec<adw::ActionRow>>,
}

struct ModelRow {
    name: &'static str,
    row: adw::ActionRow,
    choose: gtk::CheckButton,
    download: gtk::Button,
    progress: gtk::ProgressBar,
    cancel: gtk::Button,
    size: gtk::Label,
    remove: gtk::Button,
}

impl Preferences {
    pub fn new(app: &Rc<App>) -> Self {
        let dialog = adw::PreferencesDialog::builder()
            .search_enabled(false)
            .build();
        let general = general(app);
        let unfinished = adw::PreferencesGroup::builder()
            .title("Unfinished recordings")
            .description(
                "Dictations that failed, kept so they are not lost. Trying again uses the \
                 model chosen now; the text goes to history.",
            )
            .build();
        general.add(&unfinished);
        dialog.add(&general);
        let (page, models) = models_page(app);
        dialog.add(&page);
        dialog.add(&super::words::page(app));
        dialog.add(&shortcut_page());
        let preferences = Self {
            app: Rc::downgrade(app),
            dialog,
            models,
            unfinished,
            unfinished_rows: RefCell::default(),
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
        let chosen = app.settings().model;
        let downloads = app.downloads();
        for row in &self.models {
            let installed = models::installed(row.name).unwrap_or(false);
            let download = downloads.get(row.name);
            row.choose.set_sensitive(installed);
            row.choose.set_active(installed && chosen == row.name);
            row.download.set_visible(!installed && download.is_none());
            // One install at a time: they share a lock.
            row.download.set_sensitive(downloads.is_empty());
            row.progress.set_visible(download.is_some());
            row.cancel.set_visible(download.is_some());
            if let Some(download) = download {
                row.progress.set_fraction(download.fraction);
            }
            row.size.set_visible(installed);
            if installed {
                row.size
                    .set_text(&models::disk_usage(row.name).map_or_else(|_| String::new(), size));
            }
            let summary = models::model(row.name).map_or("", |model| model.summary);
            match app.install_error(row.name) {
                Some(error) if !installed && download.is_none() => {
                    row.row.set_subtitle(&format!("Download failed. {error}"));
                    row.row.add_css_class("failed");
                }
                _ => {
                    row.row.set_subtitle(summary);
                    row.row.remove_css_class("failed");
                }
            }
            row.remove.set_visible(installed);
            row.remove.set_sensitive(chosen != row.name);
        }
    }
}

impl Preferences {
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
            delete.connect_clicked(move |_| {
                let Some(app) = weak.upgrade() else { return };
                if let Err(e) = crate::unfinished::remove(&path) {
                    app.toast(&format!("The recording could not be deleted. {e}"));
                }
                app.refresh_preferences();
            });
            row.add_suffix(&again);
            row.add_suffix(&delete);
            self.unfinished.add(&row);
            self.unfinished_rows.borrow_mut().push(row);
        }
    }
}

fn general(app: &Rc<App>) -> adw::PreferencesPage {
    let settings = app.settings();
    let page = adw::PreferencesPage::builder()
        .title("General")
        .icon_name("preferences-system-symbolic")
        .name("general")
        .build();

    page.add(&dictation_group(app, &settings));
    page.add(&history_group(app, &settings));
    page.add(&system_group(app, &settings));
    page
}

fn dictation_group(app: &Rc<App>, settings: &Settings) -> adw::PreferencesGroup {
    let dictation = adw::PreferencesGroup::builder().title("Dictation").build();
    let indicator = adw::SwitchRow::builder()
        .title("Recording indicator")
        .subtitle("A small pill at the top of the screen while yawp listens")
        .active(settings.indicator)
        .build();
    if !gtk4_layer_shell::is_supported() {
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
        .title("Sounds")
        .subtitle("A soft chime when recording starts and stops")
        .active(settings.sounds)
        .build();
    let weak = Rc::downgrade(app);
    sounds.connect_active_notify(move |row| {
        if let Some(app) = weak.upgrade() {
            app.update_settings(|s| s.sounds = row.is_active());
        }
    });
    dictation.add(&sounds);
    dictation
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
        .subtitle("When it is not connected, yawp uses the system default")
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
    history.add(&choice_row(
        app,
        "Keep dictations",
        "Starred dictations are always kept",
        &Keep::ALL.map(|keep| (keep, keep.label())),
        settings.keep,
        |s, keep| s.keep = keep,
    ));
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

fn models_page(app: &Rc<App>) -> (adw::PreferencesPage, Vec<ModelRow>) {
    let page = adw::PreferencesPage::builder()
        .title("Models")
        .icon_name("audio-input-microphone-symbolic")
        .name("models")
        .build();
    let group = adw::PreferencesGroup::builder()
        .title("Speech models")
        .description(
            "Everything runs on this computer; nothing you say leaves it. Downloads are checked against a recorded fingerprint before use.",
        )
        .build();
    // The first radio button anchors the group the others join.
    let rows: Vec<ModelRow> = models::MODELS
        .iter()
        .scan(None, |anchor: &mut Option<gtk::CheckButton>, model| {
            let row = model_row(app, model, anchor.as_ref());
            anchor.get_or_insert_with(|| row.choose.clone());
            Some(row)
        })
        .collect();
    for row in &rows {
        group.add(&row.row);
    }
    page.add(&group);
    (page, rows)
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
        .tooltip_text("Cancel download")
        .valign(gtk::Align::Center)
        .build();
    cancel.add_css_class("flat");
    cancel.add_css_class("circular");
    let size_label = gtk::Label::new(None);
    size_label.add_css_class("size");
    let remove = gtk::Button::builder()
        .icon_name("user-trash-symbolic")
        .tooltip_text("Remove from this computer")
        .valign(gtk::Align::Center)
        .build();
    remove.add_css_class("flat");
    remove.add_css_class("circular");
    remove.update_property(&[gtk::accessible::Property::Label("Remove model")]);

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
    cancel.connect_clicked(move |_| {
        if let Some(app) = weak.upgrade() {
            app.cancel_download(name);
        }
    });
    let weak = Rc::downgrade(app);
    remove.connect_clicked(move |_| {
        if let Some(app) = weak.upgrade() {
            app.remove_model(name);
        }
    });
    ModelRow {
        name,
        row: row.clone(),
        choose,
        download,
        progress,
        cancel,
        size: size_label,
        remove,
    }
}

/// The model's size with a download glyph; ink for the recommended model only.
fn download_button(model: &models::Model) -> gtk::Button {
    let bytes = models::asset(model.name).map_or(0, |asset| asset.bytes);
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

fn shortcut_page() -> adw::PreferencesPage {
    let page = adw::PreferencesPage::builder()
        .title("Shortcut")
        .icon_name("preferences-desktop-keyboard-shortcuts-symbolic")
        .name("shortcut")
        .build();
    let commands = adw::PreferencesGroup::builder()
        .title("Commands")
        .description("Bind these in your desktop's keyboard settings. For hold-to-talk, run start when the key goes down and stop when it comes up.")
        .build();
    for (title, command) in [
        ("Start listening", "yawp start"),
        ("Stop and type", "yawp stop"),
        ("Start or stop with one key", "yawp toggle"),
        ("Throw the recording away", "yawp cancel"),
        ("Record a note into history, or stop it", "yawp note"),
        ("Open this window", "yawp"),
    ] {
        commands.add(&command_row(title, command));
    }
    page.add(&commands);
    let hyprland = adw::PreferencesGroup::builder()
        .title("Hyprland")
        .description("Hold F9 to talk. Prefer a key without modifiers: text typed while one is still held can trigger other shortcuts.")
        .build();
    hyprland.add(&command_row("Key down", "bind = , F9, exec, yawp start"));
    hyprland.add(&command_row("Key up", "bindr = , F9, exec, yawp stop"));
    page.add(&hyprland);
    page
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

#[cfg(test)]
mod tests {
    use super::size;

    #[test]
    fn sizes_read_naturally() {
        assert_eq!(size(108_035_095), "108 MB");
        assert_eq!(size(2_476_376_064), "2.5 GB");
    }
}
