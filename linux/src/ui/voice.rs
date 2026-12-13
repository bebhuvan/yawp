//! The voice line: yawp's one moving picture, shared by the recording pill and
//! the top of the main window. It is drawn as a single smooth stroke,
//! mirrored about its middle, tapered at both ends and faded toward older
//! speech.
//!
//! It is redrawn every frame rather than every microphone reading: readings
//! are gathered into a new point at a steady pace and every point eases toward
//! its height, so speech flows instead of flickering. At rest it breathes, so
//! it never looks frozen. Its colour is the widget's CSS `color`, which the
//! stylesheet changes per state with a transition.

use std::{cell::RefCell, collections::VecDeque, f64::consts::TAU, rc::Rc, time::Duration};

use gtk::{glib, prelude::*};

/// A new point enters this often while listening.
const PACE: Duration = Duration::from_millis(45);
/// How long the tick takes to draw once text is typed.
const TICK: f64 = 0.32;

/// What the line shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    /// Waiting: a slow, shallow swell drifts across.
    Resting,
    /// The line follows the voice.
    Listening,
    /// A soft swell travels across while the model writes.
    Writing,
    /// The line lies flat and a small tick draws itself at its end.
    Done,
    /// Flat and still: nothing to listen with.
    Off,
}

struct Wave {
    mode: Mode,
    /// Where each point is heading, 0 to 1.
    targets: VecDeque<f64>,
    /// Where each point is now, easing toward its target.
    shown: Vec<f64>,
    /// The loudest reading since the last point entered.
    pending: f64,
    last_point: Option<i64>,
    /// When the current mode began, in seconds, for the tick.
    since: Option<f64>,
    now: f64,
    /// How tall resting breaths are, as a share of the height.
    breath: f64,
}

#[derive(Clone)]
pub struct VoiceLine {
    area: gtk::DrawingArea,
    wave: Rc<RefCell<Wave>>,
}

impl VoiceLine {
    /// A line of `points` points. Its width comes from the layout or `width`.
    pub fn new(points: usize, width: i32, height: i32, breath: f64) -> Self {
        let wave = Rc::new(RefCell::new(Wave {
            mode: Mode::Resting,
            targets: VecDeque::from(vec![0.0; points]),
            shown: vec![0.0; points],
            pending: 0.0,
            last_point: None,
            since: None,
            now: 0.0,
            breath,
        }));
        let area = gtk::DrawingArea::builder()
            .content_width(width)
            .content_height(height)
            .valign(gtk::Align::Center)
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        area.add_css_class("voice");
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
        Self { area, wave }
    }

    pub fn widget(&self) -> &gtk::DrawingArea {
        &self.area
    }

    pub fn set_mode(&self, mode: Mode) {
        let mut wave = self.wave.borrow_mut();
        if wave.mode == mode {
            return;
        }
        if mode == Mode::Listening {
            wave.targets.iter_mut().for_each(|level| *level = 0.0);
            wave.pending = 0.0;
            wave.last_point = None;
        }
        wave.mode = mode;
        wave.since = None;
    }

    /// A microphone reading, 0 to 1.
    pub fn level(&self, level: f32) {
        let mut wave = self.wave.borrow_mut();
        wave.pending = wave.pending.max(f64::from(level));
    }
}

impl Wave {
    /// Moves the line on to the frame at `now` (microseconds).
    fn advance(&mut self, now: i64) {
        #[expect(clippy::cast_precision_loss, reason = "seconds for an animation")]
        let seconds = now as f64 / 1_000_000.0;
        self.now = seconds;
        self.since.get_or_insert(seconds);
        let pace = i64::try_from(PACE.as_micros()).unwrap_or(i64::MAX);
        if self.mode == Mode::Listening {
            let last = *self.last_point.get_or_insert(now);
            if now - last >= pace {
                self.last_point = Some(now);
                // Quiet speech still shows: loudness is lifted toward the top.
                let level = 0.78 * self.pending.clamp(0.0, 1.0).powf(0.85);
                self.pending = 0.0;
                self.targets.pop_front();
                self.targets.push_back(level);
            }
        }
        let count = self.shown.len();
        for (index, shown) in self.shown.iter_mut().enumerate() {
            #[expect(clippy::cast_precision_loss, reason = "a handful of points")]
            let along = index as f64 / (count - 1) as f64;
            let breathing = self.breath * (0.55 + 0.45 * (seconds * 1.6 - along * 4.0).sin());
            let target = match self.mode {
                Mode::Resting => breathing,
                Mode::Listening => self.targets[index].max(breathing * 0.8),
                Mode::Writing => {
                    let swell = 0.5 + 0.5 * (seconds * TAU * 0.8 - along * 6.0).sin();
                    0.05 + 0.32 * swell.powi(3)
                }
                Mode::Done | Mode::Off => 0.0,
            };
            // Rising is quick and falling slower, as a voice meter feels right.
            let ease = if target > *shown { 0.4 } else { 0.16 };
            *shown += (target - *shown) * ease;
        }
    }

    /// How far the tick has drawn, 0 to 1.
    fn tick(&self) -> f64 {
        if self.mode != Mode::Done {
            return 0.0;
        }
        let elapsed = self.now - self.since.unwrap_or(self.now) - 0.12;
        let t = (elapsed / TICK).clamp(0.0, 1.0);
        1.0 - (1.0 - t).powi(3)
    }
}

/// The line in the widget's colour, older speech fading out to the left.
fn draw(
    area: &gtk::DrawingArea,
    cairo: &gtk::cairo::Context,
    width: i32,
    height: i32,
    wave: &Wave,
) {
    let colour = area.color();
    let (red, green, blue, alpha) = (
        f64::from(colour.red()),
        f64::from(colour.green()),
        f64::from(colour.blue()),
        f64::from(colour.alpha()),
    );
    let (width, height) = (f64::from(width), f64::from(height));
    let tick = wave.tick();
    // A finished line makes room at its end for the tick.
    let room = if wave.mode == Mode::Done {
        height * 0.9 * tick
    } else {
        0.0
    };
    let length = width - room;
    let middle = height / 2.0;
    let count = wave.shown.len();
    // Never thinner than a hairline, so silence still reads as a line.
    let half = |level: f64| (level * height / 2.0).max(0.8);
    #[expect(clippy::cast_precision_loss, reason = "a handful of points")]
    let points: Vec<(f64, f64)> = wave
        .shown
        .iter()
        .enumerate()
        .map(|(index, level)| {
            let x = index as f64 * length / (count - 1) as f64;
            (x, half(level * taper(index, count)))
        })
        .collect();
    cairo.move_to(0.0, middle - points[0].1);
    smooth(cairo, &points, |(x, h)| (x, middle - h));
    let below: Vec<(f64, f64)> = points.iter().rev().copied().collect();
    cairo.line_to(below[0].0, middle + below[0].1);
    smooth(cairo, &below, |(x, h)| (x, middle + h));
    cairo.close_path();
    let fade = gtk::cairo::LinearGradient::new(0.0, 0.0, length, 0.0);
    let left = if wave.mode == Mode::Listening {
        0.14
    } else {
        0.55
    };
    fade.add_color_stop_rgba(0.0, red, green, blue, alpha * left);
    fade.add_color_stop_rgba(0.6, red, green, blue, alpha * (left + 1.0) / 2.0);
    fade.add_color_stop_rgba(1.0, red, green, blue, alpha);
    let mut drawn = cairo.set_source(&fade).and_then(|()| cairo.fill());
    if tick > 0.0 {
        // A small tick, drawn as one stroke from its short arm to its long one.
        let size = height * 0.42;
        let (x0, y0) = (length + room * 0.25, middle);
        let (x1, y1) = (x0 + size * 0.35, middle + size * 0.35);
        let (x2, y2) = (x0 + size * 1.0, middle - size * 0.45);
        cairo.set_source_rgba(red, green, blue, alpha);
        cairo.set_line_width(1.8);
        cairo.set_line_cap(gtk::cairo::LineCap::Round);
        cairo.set_line_join(gtk::cairo::LineJoin::Round);
        cairo.move_to(x0, y0);
        let first = (tick / 0.35).min(1.0);
        cairo.line_to(x0 + (x1 - x0) * first, y0 + (y1 - y0) * first);
        if tick > 0.35 {
            let second = (tick - 0.35) / 0.65;
            cairo.line_to(x1 + (x2 - x1) * second, y1 + (y2 - y1) * second);
        }
        drawn = drawn.and_then(|()| cairo.stroke());
    }
    if let Err(e) = drawn {
        eprintln!("yawp: drawing the voice line failed: {e}");
    }
}

/// Narrows the line to a point at both ends, more gently on the left.
fn taper(index: usize, count: usize) -> f64 {
    #[expect(clippy::cast_precision_loss, reason = "a handful of points")]
    let along = index as f64 / (count - 1) as f64;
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
