//! The recording pill: a small overlay at the top of the screen with a live
//! waveform while yawp listens. It never takes keyboard focus, so typing goes
//! on landing in the user's own window. Needs the wlr layer-shell protocol
//! (Hyprland, Sway, KDE, …); where that is missing there is simply no pill.
//!
//! The voice is drawn as one smooth line, mirrored above and below its middle,
//! every frame rather than every microphone reading: readings are gathered
//! into a new point at a steady pace and every point eases toward its height,
//! so speech flows across the pill instead of flickering. In silence the line
//! breathes a little, so a listening pill never looks frozen.

use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    f64::consts::TAU,
    rc::Rc,
    time::Duration,
};

use gtk::{glib, prelude::*};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};

/// Points along the voice line, newest on the right.
const BARS: usize = 40;
/// Pixels between points.
const STEP: f64 = 4.0;
/// A new point enters this often while listening.
const PACE: Duration = Duration::from_millis(45);

/// What the waveform shows.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// Bars follow the voice.
    Listening,
    /// A soft wave travels across, while the model writes.
    Writing,
    /// The bars settle into a quiet line.
    Resting,
}

struct Wave {
    mode: Mode,
    /// Where each bar is heading, 0 to 1.
    targets: VecDeque<f64>,
    /// Where each bar is now, easing toward its target.
    shown: Vec<f64>,
    /// The loudest reading since the last bar entered.
    pending: f64,
    last_bar: Option<i64>,
}

pub struct Indicator {
    window: gtk::Window,
    pill: gtk::Box,
    label: gtk::Label,
    note: gtk::Label,
    area: gtk::DrawingArea,
    wave: Rc<RefCell<Wave>>,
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
        window.set_margin(Edge::Top, 10);
        window.set_keyboard_mode(KeyboardMode::None);
        window.set_namespace(Some("yawp"));
        window.add_css_class("indicator");

        let wave = Rc::new(RefCell::new(Wave {
            mode: Mode::Listening,
            targets: VecDeque::from(vec![0.0; BARS]),
            shown: vec![0.0; BARS],
            pending: 0.0,
            last_bar: None,
        }));
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_precision_loss,
            reason = "a few hundred pixels"
        )]
        let width = ((BARS - 1) as f64 * STEP) as i32;
        let area = gtk::DrawingArea::builder()
            .content_width(width)
            .content_height(24)
            .valign(gtk::Align::Center)
            .build();
        area.add_css_class("wave");
        let drawn = Rc::clone(&wave);
        area.set_draw_func(move |area, cairo, width, height| {
            draw(area, cairo, width, height, &drawn.borrow());
        });
        let ticking = Rc::clone(&wave);
        area.add_tick_callback(move |area, clock| {
            ticking.borrow_mut().advance(clock.frame_time());
            area.queue_draw();
            glib::ControlFlow::Continue
        });
        let label = gtk::Label::new(None);
        label.add_css_class("label");
        let note = gtk::Label::new(None);
        note.add_css_class("note");
        let pill = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        pill.add_css_class("pill");
        pill.append(&area);
        pill.append(&label);
        pill.append(&note);
        window.set_child(Some(&pill));
        Some(Self {
            window,
            pill,
            label,
            note,
            area,
            wave,
            generation: Rc::new(Cell::new(0)),
        })
    }

    pub fn listening(&self) {
        {
            let mut wave = self.wave.borrow_mut();
            wave.mode = Mode::Listening;
            wave.targets.iter_mut().for_each(|level| *level = 0.0);
            wave.shown.iter_mut().for_each(|level| *level = 0.0);
            wave.pending = 0.0;
            wave.last_bar = None;
        }
        self.show(None, None, None);
    }

    pub fn level(&self, level: f32) {
        let mut wave = self.wave.borrow_mut();
        wave.pending = wave.pending.max(f64::from(level));
    }

    pub fn transcribing(&self) {
        self.wave.borrow_mut().mode = Mode::Writing;
        self.show(Some("busy"), Some("Writing"), None);
    }

    pub fn done(&self, typed: bool) {
        self.wave.borrow_mut().mode = Mode::Resting;
        if typed {
            self.show(Some("ok"), Some("Typed"), None);
        } else {
            self.show(Some("quiet"), Some("Didn't catch that"), None);
        }
        self.hide_after(Duration::from_millis(900));
    }

    /// A note went into history; nothing was typed.
    pub fn saved(&self) {
        self.wave.borrow_mut().mode = Mode::Resting;
        self.show(Some("ok"), Some("Saved"), None);
        self.hide_after(Duration::from_millis(900));
    }

    pub fn failed(&self) {
        self.show(
            Some("bad"),
            Some("Couldn't finish"),
            Some("Details in yawp"),
        );
        self.hide_after(Duration::from_millis(3200));
    }

    pub fn hide(&self) {
        self.generation.set(self.generation.get() + 1);
        self.window.set_visible(false);
    }

    fn show(&self, mood: Option<&str>, text: Option<&str>, note: Option<&str>) {
        self.generation.set(self.generation.get() + 1);
        for class in ["busy", "ok", "quiet", "bad"] {
            self.pill.remove_css_class(class);
        }
        if let Some(mood) = mood {
            self.pill.add_css_class(mood);
        }
        self.area.set_visible(mood != Some("bad"));
        self.label.set_visible(text.is_some());
        self.label.set_text(text.unwrap_or_default());
        self.note.set_visible(note.is_some());
        self.note.set_text(note.unwrap_or_default());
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

impl Wave {
    /// Moves the bars on to the frame at `now` (microseconds).
    fn advance(&mut self, now: i64) {
        let pace = i64::try_from(PACE.as_micros()).unwrap_or(i64::MAX);
        if self.mode == Mode::Listening {
            let last = *self.last_bar.get_or_insert(now);
            if now - last >= pace {
                self.last_bar = Some(now);
                // Quiet speech still shows: loudness is lifted toward the top.
                let level = self.pending.clamp(0.0, 1.0).powf(0.7);
                self.pending = 0.0;
                self.targets.pop_front();
                self.targets.push_back(level);
            }
        }
        #[expect(clippy::cast_precision_loss, reason = "seconds for an animation")]
        let seconds = now as f64 / 1_000_000.0;
        for (index, shown) in self.shown.iter_mut().enumerate() {
            #[expect(clippy::cast_precision_loss, reason = "a handful of bars")]
            let along = index as f64 / (BARS - 1) as f64;
            let target = match self.mode {
                // At rest the line breathes: a slow, shallow swell moving right.
                Mode::Listening => self.targets[index]
                    .max(0.07 + 0.05 * (0.5 + 0.5 * (seconds * 2.4 - along * 5.0).sin())),
                Mode::Writing => {
                    let swell = 0.5 + 0.5 * (seconds * TAU * 0.8 - along * 6.0).sin();
                    0.05 + 0.32 * swell.powi(3)
                }
                Mode::Resting => 0.0,
            };
            // Rising is quick and falling is slower, as a voice meter feels right.
            let ease = if target > *shown { 0.45 } else { 0.18 };
            *shown += (target - *shown) * ease;
        }
    }
}

/// The voice as a filled, mirrored line in the waveform colour. Older speech
/// fades out to the left, so the newest is the brightest.
fn draw(
    area: &gtk::DrawingArea,
    cairo: &gtk::cairo::Context,
    width: i32,
    height: i32,
    wave: &Wave,
) {
    let colour = area.color();
    let (width, height) = (f64::from(width), f64::from(height));
    let middle = height / 2.0;
    // Never thinner than a hairline, so silence still reads as a line.
    let half = |level: f64| (level * height / 2.0).max(0.75);
    #[expect(clippy::cast_precision_loss, reason = "a handful of points")]
    let x = |index: usize| index as f64 * (width / (BARS - 1) as f64);
    let points: Vec<(f64, f64)> = wave
        .shown
        .iter()
        .enumerate()
        .map(|(index, level)| (x(index), half(*level * taper(index))))
        .collect();
    cairo.move_to(0.0, middle - points[0].1);
    smooth(cairo, &points, |(x, h)| (x, middle - h));
    let below: Vec<(f64, f64)> = points.iter().rev().copied().collect();
    cairo.line_to(below[0].0, middle + below[0].1);
    smooth(cairo, &below, |(x, h)| (x, middle + h));
    cairo.close_path();
    let (red, green, blue, alpha) = (
        f64::from(colour.red()),
        f64::from(colour.green()),
        f64::from(colour.blue()),
        f64::from(colour.alpha()),
    );
    let fade = gtk::cairo::LinearGradient::new(0.0, 0.0, width, 0.0);
    let left = if wave.mode == Mode::Listening {
        0.12
    } else {
        1.0
    };
    fade.add_color_stop_rgba(0.0, red, green, blue, alpha * left);
    fade.add_color_stop_rgba(0.55, red, green, blue, alpha * (left + 1.0) / 2.0);
    fade.add_color_stop_rgba(1.0, red, green, blue, alpha);
    if let Err(e) = cairo.set_source(&fade).and_then(|()| cairo.fill()) {
        eprintln!("yawp: drawing the indicator failed: {e}");
    }
}

/// Narrows the line to a point at both ends, more gently on the left.
fn taper(index: usize) -> f64 {
    #[expect(clippy::cast_precision_loss, reason = "a handful of points")]
    let along = index as f64 / (BARS - 1) as f64;
    let ease = |t: f64| {
        let t = t.clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    ease(along / 0.3) * ease((1.0 - along) / 0.12)
}

/// Continues the path through `points` as a smooth curve (Catmull-Rom).
fn smooth(
    cairo: &gtk::cairo::Context,
    points: &[(f64, f64)],
    at: impl Fn((f64, f64)) -> (f64, f64),
) {
    let point = |index: usize| at(points[index.min(points.len() - 1)]);
    for index in 0..points.len() - 1 {
        let before = point(index.saturating_sub(1));
        let (from, to) = (point(index), point(index + 1));
        let after = point(index + 2);
        cairo.curve_to(
            from.0 + (to.0 - before.0) / 6.0,
            from.1 + (to.1 - before.1) / 6.0,
            to.0 - (after.0 - from.0) / 6.0,
            to.1 - (after.1 - from.1) / 6.0,
            to.0,
            to.1,
        );
    }
}
