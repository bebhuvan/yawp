//! The shape of yawp's squiggle: a pen near the right edge writes loops, and
//! what it wrote slides away to the left (DECISIONS.md D55). Louder speech
//! makes bigger loops; quiet leaves a ripple; stopping lays the line flat.
//! One loop on its own, the knot, is the app's mark.
//!
//! Only arithmetic lives here; `voice.rs` draws it and moves it on. The phone
//! has the same rules in `Squiggle.kt`, with the same tests.

use std::{collections::VecDeque, f64::consts::TAU};

/// Loops written each second.
const LOOPS: f64 = 1.55;
/// Loudness readings kept each second.
pub const READINGS: f64 = 22.0;
/// Enough readings for the widest window.
const KEPT: usize = 900;
/// How far each loop leans forward, as a share of its height.
const LEAN: f64 = 0.24;
/// How far a loop reaches back and forth, as a share of the gap between loops.
const REACH: f64 = 0.36;
/// Points drawn for each loop.
const DETAIL: f64 = 48.0;

pub type Point = (f64, f64);

/// Eases 0 to 1, flat at both ends.
pub fn ease(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// What has been heard, oldest first, as one steady reading after another.
#[derive(Default)]
pub struct Voice {
    readings: VecDeque<f64>,
    /// Seconds listened.
    clock: f64,
    /// How many readings have been taken, including those since forgotten.
    taken: f64,
}

impl Voice {
    /// Listens for `seconds` more, during which `loudness` (0 to 1) was heard.
    pub fn listen(&mut self, seconds: f64, loudness: f64) {
        self.clock += seconds;
        while self.taken < self.clock * READINGS {
            let before = self.readings.back().copied().unwrap_or(0.0);
            let heard = lift(loudness);
            // Quick to rise and slow to fall, so a loop is never cut short
            // between two syllables.
            let follow = if heard > before { 0.24 } else { 0.12 };
            self.readings.push_back(before + (heard - before) * follow);
            self.taken += 1.0;
            if self.readings.len() > KEPT {
                self.readings.pop_front();
            }
        }
    }

    /// How loud it was `age` seconds ago; before the beginning, silent.
    fn at(&self, age: f64) -> f64 {
        let newest = self.taken - 1.0;
        let back = (newest - (self.clock - age) * READINGS).max(0.0);
        let reading = |back: f64| {
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "a small whole number, never negative"
            )]
            let back = back as usize;
            let index = self.readings.len().checked_sub(back + 1);
            index.map_or(0.0, |index| self.readings[index])
        };
        let (near, part) = (reading(back.floor()), back.fract());
        near + (reading(back.floor() + 1.0) - near) * part
    }

    /// The newest reading, 0 to 1.
    pub fn now(&self) -> f64 {
        self.readings.back().copied().unwrap_or(0.0)
    }
}

/// Room noise is nothing, and quiet speech still loops.
fn lift(loudness: f64) -> f64 {
    ((loudness.clamp(0.0, 1.0) - 0.05).max(0.0) / 0.95).powf(0.6)
}

/// Where the line is drawn and how.
#[derive(Clone, Copy)]
pub struct Page {
    pub width: f64,
    pub height: f64,
    /// Thickness of the pen.
    pub nib: f64,
    /// The line runs off the left edge; otherwise it starts within the page.
    pub bleeds: bool,
}

impl Page {
    /// Distance between two loops.
    pub fn gap(&self) -> f64 {
        self.height * 0.4
    }

    /// Width of the lone loop.
    pub fn knot_width(&self) -> f64 {
        self.height * 0.78
    }

    pub fn start(&self) -> f64 {
        if self.bleeds { -self.gap() } else { self.nib }
    }

    /// Where the pen is, with room to its right for the widest loop.
    pub fn pen(&self) -> f64 {
        let furthest = self.width - self.nib - self.height * 0.28;
        if self.bleeds {
            furthest.min(self.width * 0.9)
        } else {
            furthest
        }
    }
}

/// The lone loop: where its middle is, and how much of it is there (0 to 1).
#[derive(Clone, Copy)]
pub struct Knot {
    pub middle: f64,
    pub amount: f64,
}

/// The centre of the line from left to right. `heard` is how much of the
/// written voice shows: 1 while listening, 0 once the line has gone flat.
pub fn centre(page: &Page, voice: &Voice, heard: f64, knot: Knot) -> Vec<Point> {
    let (start, pen, gap) = (page.start(), page.pen(), page.gap());
    let room = page.height * 0.8 - page.nib;
    // The line sits low while it writes, and in the middle once it is flat.
    let base = page.height * (0.64 + 0.16 * heard);
    let step = gap / DETAIL;
    let mut points = Vec::new();
    let mut x = start;
    while x < pen + step {
        let along = x.min(pen);
        let (mut across, mut up) = (0.0, 0.0);
        if heard > 0.0 {
            let age = (pen - along) / (gap * LOOPS);
            let turns = (voice.clock - age) * LOOPS;
            // One loudness and one height for a whole loop, or it would come
            // out blotted. They change only between loops, where the line
            // touches its base; the loop being written still grows.
            let loop_number = turns.floor();
            let heard_then = voice.at(voice.clock - (loop_number + 0.55) / LOOPS);
            // A whisper of movement even in silence, so it never looks frozen.
            let loud = heard_then.max(if turns > 0.0 { 0.05 } else { 0.0 });
            let looped = ease((loud - 0.2) / 0.1);
            // No two loops are the same height, as in handwriting.
            let tall =
                0.74 + 0.2 * (loop_number * 2.1).sin() + 0.12 * (loop_number * 3.7 + 1.0).sin();
            let ripple = 0.16 * (loud * 4.0).min(1.0);
            let half =
                (page.height * 0.35 * tall * (ripple + 0.97 * looped * loud)).min(room / 2.0);
            // A line that starts within the page starts flat.
            let grown = if page.bleeds {
                heard
            } else {
                heard * ease((along - start) / gap)
            };
            let turn = turns * TAU;
            up += half * (1.0 - turn.cos()) * grown;
            across += gap * REACH * looped * turn.sin() * grown;
        }
        let from_knot = (along - knot.middle) / page.knot_width() + 0.5;
        if knot.amount > 0.0 && (0.0..1.0).contains(&from_knot) {
            let turn = from_knot * TAU;
            up += page.height * 0.23 * (1.0 - turn.cos()) * knot.amount;
            across += page.knot_width() * REACH * turn.sin() * knot.amount;
        }
        points.push((along + across + up * LEAN, base - up));
        x += step;
    }
    points
}

/// The two edges of the inked line along `centre`: a little heavier going
/// down and lighter going up, as a pen writes.
pub fn edges(centre: &[Point], nib: f64) -> (Vec<Point>, Vec<Point>) {
    let last = centre.len().saturating_sub(1);
    let mut weight = None;
    centre
        .iter()
        .enumerate()
        .map(|(index, &(x, y))| {
            let (before, after) = (
                centre[index.saturating_sub(1)],
                centre[(index + 1).min(last)],
            );
            let (dx, dy) = (after.0 - before.0, after.1 - before.1);
            let length = dx.hypot(dy).max(1e-9);
            let wanted = nib * (0.85 + 0.25 * dy / length);
            let half = weight.map_or(wanted, |now| now + (wanted - now) * 0.2);
            weight = Some(half);
            let (across, down) = (dy / length * half / 2.0, dx / length * half / 2.0);
            ((x - across, y + down), (x + across, y - down))
        })
        .unzip()
}

#[cfg(test)]
mod tests {
    use super::{Knot, Page, Point, Voice, centre, edges};

    const PAGE: Page = Page {
        width: 400.0,
        height: 100.0,
        nib: 5.0,
        bleeds: false,
    };
    const NO_KNOT: Knot = Knot {
        middle: 200.0,
        amount: 0.0,
    };

    fn heard(seconds: f64, loudness: f64) -> Voice {
        let mut voice = Voice::default();
        let mut left = seconds;
        while left > 0.0 {
            voice.listen(1.0 / 60.0, loudness);
            left -= 1.0 / 60.0;
        }
        voice
    }

    fn height(points: &[Point]) -> f64 {
        let ys = points.iter().map(|p| p.1);
        ys.clone().fold(f64::MIN, f64::max) - ys.fold(f64::MAX, f64::min)
    }

    /// A line that turns back on itself has written a loop.
    fn loops(points: &[Point]) -> usize {
        points
            .windows(3)
            .filter(|p| p[1].0 >= p[0].0 && p[2].0 < p[1].0)
            .count()
    }

    #[test]
    fn louder_speech_makes_bigger_loops() {
        let quiet = centre(&PAGE, &heard(20.0, 0.2), 1.0, NO_KNOT);
        let loud = centre(&PAGE, &heard(20.0, 0.9), 1.0, NO_KNOT);
        assert!(loops(&quiet) >= 4 && loops(&loud) >= 4);
        assert!(height(&loud) > height(&quiet) * 1.3);
    }

    #[test]
    fn silence_and_room_noise_leave_a_ripple_without_loops() {
        for loudness in [0.0, 0.05] {
            let points = centre(&PAGE, &heard(20.0, loudness), 1.0, NO_KNOT);
            assert_eq!(loops(&points), 0);
            assert!(height(&points) > 0.5 && height(&points) < 8.0);
        }
    }

    #[test]
    fn stopping_lays_the_line_flat() {
        let points = centre(&PAGE, &heard(20.0, 0.9), 0.0, NO_KNOT);
        assert!(height(&points) < 1e-9);
    }

    #[test]
    fn the_knot_is_one_loop() {
        let knot = Knot {
            middle: 200.0,
            amount: 1.0,
        };
        let points = centre(&PAGE, &Voice::default(), 0.0, knot);
        assert_eq!(loops(&points), 1);
    }

    #[test]
    fn even_shouting_stays_on_the_page() {
        // The second is a phone's listening page: narrow, tall and off the edge.
        let narrow = Page {
            width: 215.0,
            bleeds: true,
            ..PAGE
        };
        for page in [PAGE, narrow] {
            let mut voice = heard(3.0, 1.0);
            for _ in 0..600 {
                voice.listen(1.0 / 60.0, 1.0);
                let (above, below) = edges(&centre(&page, &voice, 1.0, NO_KNOT), page.nib);
                for (x, y) in above.into_iter().chain(below) {
                    assert!(x.is_finite() && x < page.width, "x {x}");
                    assert!(y > 0.0 && y < page.height, "y {y}");
                }
            }
        }
    }

    #[test]
    fn writing_slides_left_without_jumping() {
        let mut voice = heard(12.0, 0.6);
        let mut before = centre(&PAGE, &voice, 1.0, NO_KNOT);
        for frame in 0..240 {
            let loudness = if frame % 40 < 20 { 0.9 } else { 0.0 };
            voice.listen(1.0 / 60.0, loudness);
            let after = centre(&PAGE, &voice, 1.0, NO_KNOT);
            for (a, b) in before.iter().zip(&after) {
                assert!((a.0 - b.0).hypot(a.1 - b.1) < 14.0);
            }
            before = after;
        }
    }

    #[test]
    fn nothing_heard_yet_is_drawn_flat() {
        let voice = Voice::default();
        assert!(voice.now().abs() < f64::EPSILON);
        assert!(height(&centre(&PAGE, &voice, 1.0, NO_KNOT)) < 1e-9);
    }
}
