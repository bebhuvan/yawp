//! The recording pill: a small overlay at the top of the screen with the squiggle
//! while yawp listens. It never takes keyboard focus, so typing goes on
//! landing in the user's own window. Needs the wlr layer-shell protocol
//! (Hyprland, Sway, KDE, …); where that is missing there is simply no pill.
//!
//! It keeps one width in every state, fades in and out, and crossfades its
//! words, so nothing jumps: it listens, writes, then settles into
//! one loop.

use std::{cell::Cell, rc::Rc, time::Duration};

use adw::prelude::*;
use gtk::glib;
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};

use super::voice::{Mode, VoiceLine};

pub struct Indicator {
    window: gtk::Window,
    pill: gtk::Box,
    line: VoiceLine,
    words: gtk::Stack,
    listening: gtk::Box,
    failed: gtk::Box,
    fade: adw::TimedAnimation,
    /// Bumped by every change, so a pending hide only acts if nothing happened since.
    generation: Rc<Cell<u64>>,
}

/// Whether this desktop supports the wlr layer-shell overlay. Checking GTK's
/// live Wayland backend avoids a `GLib` CRITICAL inside `gtk4-layer-shell` on
/// X11 or under `GDK_BACKEND=x11`.
pub fn is_supported() -> bool {
    gtk::gdk::Display::default().is_some_and(|display| display.backend().is_wayland())
        && gtk4_layer_shell::is_supported()
}

impl Indicator {
    pub fn new() -> Option<Self> {
        if !is_supported() {
            return None;
        }
        let window = gtk::Window::new();
        window.init_layer_shell();
        window.set_layer(Layer::Overlay);
        window.set_anchor(Edge::Top, true);
        window.set_margin(Edge::Top, 10);
        window.set_keyboard_mode(KeyboardMode::None);
        window.set_namespace(Some("yawp"));
        window.add_css_class("indicator");

        let line = VoiceLine::new(118, 32, false);
        let words = gtk::Stack::builder()
            .transition_type(gtk::StackTransitionType::Crossfade)
            .transition_duration(180)
            .hhomogeneous(true)
            .build();
        for (name, text) in [
            ("listening", "Listening"),
            ("waking", "Wait for it"),
            ("silence", "Still here"),
            ("writing", "Writing"),
            ("typed", "Typed"),
            ("saved", "Saved"),
            ("quiet", "Didn't catch that"),
        ] {
            let label = gtk::Label::builder().label(text).xalign(0.0).build();
            label.add_css_class("label");
            words.add_named(&label, Some(name));
        }
        // Only while listening: a pill that has moved on keeps its own words.
        let shown = words.downgrade();
        line.connect_quiet(move |quiet| {
            if let Some(words) = shown.upgrade() {
                words.set_visible_child_name(if quiet { "silence" } else { "listening" });
            }
        });
        let failed = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let heading = gtk::Label::new(Some("Couldn't finish"));
        heading.add_css_class("label");
        heading.add_css_class("bad");
        let note = gtk::Label::new(Some("Details in yawp"));
        note.add_css_class("note");
        failed.append(&heading);
        failed.append(&note);
        failed.set_halign(gtk::Align::Center);
        failed.set_hexpand(true);
        failed.set_visible(false);

        let listening = gtk::Box::new(gtk::Orientation::Horizontal, 14);
        listening.append(line.widget());
        listening.append(&words);
        let pill = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        pill.add_css_class("pill");
        pill.append(&listening);
        pill.append(&failed);
        pill.set_opacity(0.0);
        window.set_child(Some(&pill));
        let fade = adw::TimedAnimation::builder()
            .widget(&pill)
            .value_from(0.0)
            .value_to(1.0)
            .duration(220)
            .easing(adw::Easing::EaseOutCubic)
            .target(&adw::PropertyAnimationTarget::new(&pill, "opacity"))
            .build();
        // A finished fade-out takes the window away; a fade-in leaves it be.
        let hidden = window.downgrade();
        fade.connect_done(move |fade| {
            if fade.value_to() < 1.0
                && let Some(window) = hidden.upgrade()
            {
                window.set_visible(false);
            }
        });
        Some(Self {
            window,
            pill,
            line,
            words,
            listening,
            failed,
            fade,
            generation: Rc::new(Cell::new(0)),
        })
    }

    /// The microphone is open and gives no sound yet.
    pub fn waking(&self) {
        self.show("waking", Mode::Resting, None);
    }

    pub fn listening(&self) {
        self.show("listening", Mode::Listening, None);
    }

    pub fn level(&self, level: f32) {
        self.line.level(level);
    }

    pub fn transcribing(&self) {
        self.show("writing", Mode::Writing, Some("busy"));
    }

    pub fn done(&self, typed: bool) {
        if typed {
            self.show("typed", Mode::Done, Some("ok"));
        } else {
            self.show("quiet", Mode::Off, Some("quiet"));
        }
        self.hide_after(Duration::from_millis(1300));
    }

    /// A note went into history; nothing was typed.
    pub fn saved(&self) {
        self.show("saved", Mode::Done, Some("ok"));
        self.hide_after(Duration::from_millis(1300));
    }

    pub fn failed(&self) {
        self.show("failed", Mode::Off, Some("bad"));
        self.hide_after(Duration::from_millis(3200));
    }

    pub fn hide(&self) {
        self.generation.set(self.generation.get() + 1);
        fade_to(&self.fade, &self.pill, 0.0);
    }

    fn show(&self, words: &str, mode: Mode, mood: Option<&str>) {
        // The error replaces the line and its words within the same width.
        let failed = words == "failed";
        self.failed.set_visible(failed);
        self.listening.set_visible(!failed);
        self.generation.set(self.generation.get() + 1);
        for class in ["busy", "ok", "quiet", "bad"] {
            self.pill.remove_css_class(class);
        }
        if let Some(mood) = mood {
            self.pill.add_css_class(mood);
        }
        self.line.set_mode(mode);
        let appearing = !self.window.is_visible() || self.fade.value_to() < 1.0;
        // A pill that was away shows its words at once; one already up crossfades them.
        self.words.set_transition_type(if appearing {
            gtk::StackTransitionType::None
        } else {
            gtk::StackTransitionType::Crossfade
        });
        if !failed {
            self.words.set_visible_child_name(words);
        }
        self.window.set_visible(true);
        if appearing {
            fade_to(&self.fade, &self.pill, 1.0);
        }
    }

    fn hide_after(&self, delay: Duration) {
        let generation = Rc::clone(&self.generation);
        let expected = generation.get();
        let pill = self.pill.downgrade();
        let fade = self.fade.clone();
        glib::timeout_add_local_once(delay, move || {
            if let Some(pill) = pill.upgrade().filter(|_| generation.get() == expected) {
                fade_to(&fade, &pill, 0.0);
            }
        });
    }
}

/// Fades the pill from wherever it is now to `opacity`.
fn fade_to(fade: &adw::TimedAnimation, pill: &gtk::Box, opacity: f64) {
    fade.set_value_from(pill.opacity());
    fade.set_value_to(opacity);
    fade.play();
}
