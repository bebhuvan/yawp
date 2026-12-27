//! The voice line: yawp's one moving picture, shared by the recording pill and
//! the main window (DECISIONS.md D55). While you speak it writes loops
//! (`squiggle.rs`); while the model writes, one loop runs along it; at rest it
//! is a flat line with a single loop, the app's mark.
//!
//! It is redrawn every frame while something moves and not at all once it is
//! still. Its colour is the widget's CSS `color`. With animations switched off
//! in the desktop's settings it keeps still and the words say what happens.

use std::{cell::RefCell, rc::Rc};

use gtk::{glib, prelude::*};

use super::squiggle::{Knot, Page, Voice, centre, ease, edges};

/// Silence for this long, in seconds, and yawp says it is still here.
const PATIENCE: f64 = 4.0;
/// Below this the voice counts as silent.
const SILENT: f64 = 0.16;

/// What the line shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    /// Waiting: flat, with one loop near the pen.
    Resting,
    /// The pen follows the voice.
    Listening,
    /// One loop runs along the line while the model writes.
    Writing,
    /// The line settles into a single loop in the middle.
    Done,
    /// Flat and still: nothing to listen with, or nothing heard.
    Off,
}

struct Line {
    mode: Mode,
    voice: Voice,
    /// The loudest reading since the last frame.
    loudest: f64,
    /// 1 while the written voice shows, easing to 0 as it goes flat.
    heard: f64,
    /// How much of the lone loop is there, easing to 0 or 1.
    knot: f64,
    /// Seconds since the current mode began.
    since: f64,
    last_frame: Option<i64>,
    /// Seconds of silence while listening.
    silence: f64,
    still: bool,
    /// Whether a GTK frame-clock tick callback is currently registered.
    ticking: bool,
}

type OnQuiet = Rc<RefCell<Option<Box<dyn Fn(bool)>>>>;

#[derive(Clone)]
pub struct VoiceLine {
    area: gtk::DrawingArea,
    line: Rc<RefCell<Line>>,
    on_quiet: OnQuiet,
}

impl VoiceLine {
    /// A line `height` tall. Its width comes from the layout or `width`; one
    /// that `bleeds` runs off the left edge.
    pub fn new(width: i32, height: i32, bleeds: bool) -> Self {
        let line = Rc::new(RefCell::new(Line {
            mode: Mode::Resting,
            voice: Voice::default(),
            loudest: 0.0,
            heard: 0.0,
            knot: 1.0,
            since: 0.0,
            last_frame: None,
            silence: 0.0,
            still: false,
            ticking: false,
        }));
        let area = gtk::DrawingArea::builder()
            .content_width(width)
            .content_height(height)
            .valign(gtk::Align::Center)
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        area.add_css_class("voice");
        let drawn = Rc::clone(&line);
        area.set_draw_func(move |area, cairo, width, height| {
            draw(area, cairo, width, height, bleeds, &drawn.borrow());
        });
        let on_quiet: OnQuiet = Rc::default();
        let voice = Self {
            area,
            line,
            on_quiet,
        };
        voice.ensure_ticking();
        voice
    }

    /// Registers a frame-clock tick callback only while animation is active,
    /// stopping it once the line settles so GTK's frame clock stays idle at rest.
    fn ensure_ticking(&self) {
        {
            let mut line = self.line.borrow_mut();
            if line.ticking || line.still {
                return;
            }
            line.ticking = true;
        }
        let (ticking, tell) = (Rc::clone(&self.line), Rc::clone(&self.on_quiet));
        self.area.add_tick_callback(move |area, clock| {
            let (moved, quiet, still) = {
                let mut line = ticking.borrow_mut();
                let (moved, quiet) = line.advance(clock.frame_time());
                if line.still {
                    line.ticking = false;
                    line.last_frame = None;
                }
                (moved, quiet, line.still)
            };
            if moved {
                area.queue_draw();
            }
            if let (Some(quiet), Some(tell)) = (quiet, tell.borrow().as_ref()) {
                tell(quiet);
            }
            if still {
                glib::ControlFlow::Break
            } else {
                glib::ControlFlow::Continue
            }
        });
    }

    pub fn widget(&self) -> &gtk::DrawingArea {
        &self.area
    }

    /// Calls `tell` with true after a long silence while listening, and with
    /// false when the voice comes back.
    pub fn connect_quiet(&self, tell: impl Fn(bool) + 'static) {
        self.on_quiet.replace(Some(Box::new(tell)));
    }

    pub fn set_mode(&self, mode: Mode) {
        let mut line = self.line.borrow_mut();
        if line.mode == mode {
            return;
        }
        if mode == Mode::Listening {
            line.voice = Voice::default();
            line.loudest = 0.0;
            line.silence = 0.0;
        }
        line.mode = mode;
        line.since = 0.0;
        line.still = false;
        drop(line);
        self.ensure_ticking();
        self.area.queue_draw();
    }

    /// A microphone reading, 0 to 1.
    pub fn level(&self, level: f32) {
        let mut line = self.line.borrow_mut();
        line.loudest = line.loudest.max(f64::from(level));
    }
}

impl Line {
    /// Moves the line on to the frame at `now` (microseconds). Returns whether
    /// anything moved, and whether the speaker just went quiet or came back.
    fn advance(&mut self, now: i64) -> (bool, Option<bool>) {
        let last = self.last_frame.replace(now).unwrap_or(now);
        if self.still {
            return (false, None);
        }
        #[expect(clippy::cast_precision_loss, reason = "a fraction of a second")]
        // A window that was hidden for a while does not catch up all at once.
        let passed = ((now - last) as f64 / 1_000_000.0).clamp(0.0, 0.1);
        let animated =
            gtk::Settings::default().is_none_or(|settings| settings.is_gtk_enable_animations());
        self.since += passed;
        let mut quiet = None;
        if self.mode == Mode::Listening {
            // Kept until a new reading arrives, which is less often than a frame.
            let loudest = self.loudest;
            self.voice.listen(passed, loudest);
            self.loudest *= (1.0 - passed * 14.0).max(0.0);
            let was_quiet = self.silence >= PATIENCE;
            self.silence = if self.voice.now() < SILENT {
                self.silence + passed
            } else {
                0.0
            };
            let is_quiet = self.silence >= PATIENCE;
            quiet = (is_quiet != was_quiet).then_some(is_quiet);
        }
        let heard = f64::from(u8::from(self.mode == Mode::Listening && animated));
        let knot = f64::from(u8::from(match self.mode {
            Mode::Resting | Mode::Writing | Mode::Done => true,
            Mode::Listening => !animated,
            Mode::Off => false,
        }));
        let follow = if animated {
            1.0 - (-passed * 9.0).exp()
        } else {
            1.0
        };
        self.heard += (heard - self.heard) * follow;
        self.knot += (knot - self.knot) * follow;
        let settled = (heard - self.heard).abs() < 0.002 && (knot - self.knot).abs() < 0.002;
        if settled {
            (self.heard, self.knot) = (heard, knot);
        }
        let ongoing = match self.mode {
            Mode::Listening => true,
            Mode::Writing => animated,
            Mode::Resting | Mode::Done | Mode::Off => false,
        };
        self.still = settled && !ongoing;
        (animated || !settled || self.still, quiet)
    }

    /// Where the lone loop is, and how much of it.
    fn knot(&self, page: &Page) -> Knot {
        let (start, pen, half) = (page.start(), page.pen(), page.knot_width() / 2.0);
        let resting = if page.bleeds {
            pen - page.knot_width() * 1.2
        } else {
            f64::midpoint(start, pen)
        };
        let animated =
            gtk::Settings::default().is_none_or(|settings| settings.is_gtk_enable_animations());
        if self.mode != Mode::Writing || !animated {
            return Knot {
                middle: resting,
                amount: self.knot,
            };
        }
        // It runs from one end to the other, growing in and shrinking out.
        let length = pen - start - half * 2.0;
        let speed = (page.height * 2.6).max(length / 2.4);
        let along = (self.since * speed) % length;
        Knot {
            middle: start + half + along,
            amount: self.knot * ease(along / half) * ease((length - along) / half),
        }
    }
}

/// Draws the inked line in the widget's colour.
fn draw(
    area: &gtk::DrawingArea,
    cairo: &gtk::cairo::Context,
    width: i32,
    height: i32,
    bleeds: bool,
    line: &Line,
) {
    let colour = area.color();
    let height = f64::from(height);
    let page = Page {
        width: f64::from(width),
        height,
        // A small line needs a relatively heavier pen to stay readable.
        nib: (height * 0.047).max(2.2),
        bleeds,
    };
    let points = centre(&page, &line.voice, line.heard, line.knot(&page));
    let (above, below) = edges(&points, page.nib);
    let (Some(first), Some(last)) = (points.first(), points.last()) else {
        return;
    };
    cairo.set_source_rgba(
        f64::from(colour.red()),
        f64::from(colour.green()),
        f64::from(colour.blue()),
        f64::from(colour.alpha()),
    );
    for &(x, y) in above.iter().chain(below.iter().rev()) {
        cairo.line_to(x, y);
    }
    cairo.close_path();
    let mut drawn = cairo.fill();
    // Round ends, each as wide as the line is there.
    for (middle, edge) in [(first, above.first()), (last, above.last())] {
        let radius = edge.map_or(0.0, |edge| (edge.0 - middle.0).hypot(edge.1 - middle.1));
        cairo.arc(middle.0, middle.1, radius, 0.0, std::f64::consts::TAU);
        drawn = drawn.and_then(|()| cairo.fill());
    }
    if let Err(e) = drawn {
        eprintln!("yawp: drawing the voice line failed: {e}");
    }
}
