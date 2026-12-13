//! The recording pill: a small overlay at the top of the screen with a live
//! waveform while yawp listens. It never takes keyboard focus, so typing goes
//! on landing in the user's own window. Needs the wlr layer-shell protocol
//! (Hyprland, Sway, KDE, …); where that is missing there is simply no pill.

use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    f64::consts::PI,
    rc::Rc,
    time::Duration,
};

use gtk::{glib, prelude::*};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};

/// Waveform bars, newest on the right.
const BARS: usize = 22;

pub struct Indicator {
    window: gtk::Window,
    pill: gtk::Box,
    label: gtk::Label,
    wave: gtk::DrawingArea,
    levels: Rc<RefCell<VecDeque<f32>>>,
    /// Bumped by every change, so a pending hide only acts if nothing happened since.
    generation: Rc<Cell<u64>>,
}

impl Indicator {
    pub fn new(_app: &adw::Application) -> Option<Self> {
        if !gtk4_layer_shell::is_supported() {
            return None;
        }
        let window = gtk::Window::new();
        window.init_layer_shell();
        window.set_layer(Layer::Overlay);
        window.set_anchor(Edge::Top, true);
        window.set_margin(Edge::Top, 14);
        window.set_keyboard_mode(KeyboardMode::None);
        window.set_namespace(Some("yawp"));
        window.add_css_class("indicator");

        let levels = Rc::new(RefCell::new(VecDeque::from(vec![0.0; BARS])));
        let wave = gtk::DrawingArea::builder()
            .content_width(i32::try_from(BARS * 5).unwrap_or(110))
            .content_height(22)
            .valign(gtk::Align::Center)
            .build();
        let drawn = Rc::clone(&levels);
        wave.set_draw_func(move |_, cairo, width, height| {
            draw_wave(cairo, width, height, &drawn.borrow());
        });
        let dot = gtk::Box::builder().valign(gtk::Align::Center).build();
        dot.add_css_class("dot");
        let label = gtk::Label::new(Some("Listening"));
        let pill = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        pill.add_css_class("pill");
        pill.append(&dot);
        pill.append(&label);
        pill.append(&wave);
        window.set_child(Some(&pill));
        Some(Self {
            window,
            pill,
            label,
            wave,
            levels,
            generation: Rc::new(Cell::new(0)),
        })
    }

    pub fn listening(&self) {
        self.levels
            .borrow_mut()
            .iter_mut()
            .for_each(|level| *level = 0.0);
        self.show("Listening", None);
        self.wave.set_visible(true);
        self.wave.queue_draw();
    }

    pub fn level(&self, level: f32) {
        let mut levels = self.levels.borrow_mut();
        levels.pop_front();
        levels.push_back(level);
        drop(levels);
        self.wave.queue_draw();
    }

    pub fn transcribing(&self) {
        self.show("Writing", Some("busy"));
        self.wave.set_visible(false);
    }

    pub fn done(&self, typed: bool) {
        if typed {
            self.show("Typed", Some("ok"));
        } else {
            self.show("Didn't catch that", Some("quiet"));
        }
        self.wave.set_visible(false);
        self.hide_after(Duration::from_millis(900));
    }

    pub fn failed(&self) {
        self.show("Something went wrong", Some("bad"));
        self.wave.set_visible(false);
        self.hide_after(Duration::from_millis(2500));
    }

    pub fn hide(&self) {
        self.generation.set(self.generation.get() + 1);
        self.window.set_visible(false);
    }

    fn show(&self, text: &str, mood: Option<&str>) {
        self.generation.set(self.generation.get() + 1);
        for class in ["busy", "ok", "quiet", "bad"] {
            self.pill.remove_css_class(class);
        }
        if let Some(mood) = mood {
            self.pill.add_css_class(mood);
        }
        self.label.set_text(text);
        self.window.set_visible(true);
    }

    fn hide_after(&self, delay: Duration) {
        let window = self.window.downgrade();
        let generation = Rc::clone(&self.generation);
        let expected = generation.get();
        glib::timeout_add_local_once(delay, move || {
            if let Some(window) = window.upgrade().filter(|_| generation.get() == expected) {
                window.set_visible(false);
            }
        });
    }
}

/// Rounded bars from peach to lilac, growing with loudness.
fn draw_wave(cairo: &gtk::cairo::Context, width: i32, height: i32, levels: &VecDeque<f32>) {
    let (width, height) = (f64::from(width), f64::from(height));
    #[expect(clippy::cast_precision_loss, reason = "a handful of bars")]
    let step = width / levels.len().max(1) as f64;
    let bar = (step * 0.6).max(2.0);
    let radius = bar / 2.0;
    #[expect(clippy::cast_precision_loss, reason = "a handful of bars")]
    for (index, level) in levels.iter().enumerate() {
        let along = index as f64 / (BARS - 1) as f64;
        cairo.set_source_rgb(1.0 - 0.28 * along, 0.62 + 0.06 * along, 0.62 + 0.38 * along);
        let tall = (f64::from(*level) * height).clamp(bar, height);
        let left = index as f64 * step + (step - bar) / 2.0;
        let top = (height - tall) / 2.0;
        cairo.new_sub_path();
        cairo.arc(left + radius, top + radius, radius, PI, 0.0);
        cairo.arc(left + radius, top + tall - radius, radius, 0.0, PI);
        cairo.close_path();
        if let Err(e) = cairo.fill() {
            eprintln!("yawp: drawing the indicator failed: {e}");
            return;
        }
    }
}
