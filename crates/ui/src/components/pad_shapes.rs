//! The drawings of the controllers other than the Xbox one
//! (`pad_diagram`, whose own outline is drawn there and never changes):
//! the PlayStation 5's DualSense, the PlayStation 4's DualShock 4, the
//! Steam Deck (whole, and with the middle of its screen cut out behind an
//! engineering break line), the Steam Controller (2026) and Nintendo's
//! Pro Controller. Each is plain line art in the Xbox drawing's style, made
//! from distances to plain shapes: no maker's art, logo or words. Their
//! outlines and buttons were traced from photographs of the pads, in
//! proportion.
//!
//! As on the Xbox drawing, a bumper is a band on the shoulder (the body
//! grown along its top edge) and a trigger a rounded box behind it, whose
//! top shows above the bumper. The sticks are a rim and a cap well inside
//! the body.
//!
//! Every drawing has the sixteen buttons a binding can use, each with the
//! path its leader takes out of the drawing (`Spot`). The paths leave the
//! body well apart, their ends spread down the drawing's height as the
//! Xbox drawing's are. Its other parts (touch pads, trackpads, the PS,
//! Steam, Home and Capture buttons, the Deck's screen, seams) are drawn
//! with no callout: no binding uses them.

use super::pad_diagram::{REACH, Side, Spot};
use crate::icons::{Kind, STROKES, length, to_round_rect, to_segment};

/// Which drawing the Steam Deck has: false for the whole Deck (a), true for
/// the Deck with the middle of its screen cut out (b), which leaves the
/// Flip it to compare the two.
pub const DECK_CUT: bool = true;

/// A rounded box: its middle, its half size and its corners' radius.
#[derive(Clone, Copy)]
pub(crate) struct Rounded {
    pub middle: [f32; 2],
    pub half: [f32; 2],
    pub round: f32,
}

impl Rounded {
    fn to(&self, p: [f32; 2]) -> f32 {
        to_round_rect(p, self.middle, self.half, self.round)
    }

    fn mirrored(self) -> Rounded {
        Rounded {
            middle: mirrored(self.middle),
            ..self
        }
    }
}

const fn rounded(middle: [f32; 2], half: [f32; 2], round: f32) -> Rounded {
    Rounded {
        middle,
        half,
        round,
    }
}

/// A line of cubic curves: where it starts, and for each curve the two
/// points that pull it and its end, where the next starts.
pub(crate) struct Curves {
    pub start: [f32; 2],
    pub curves: &'static [[[f32; 2]; 3]],
    /// How many straight pieces each curve is drawn as (`CURVE_PIECES`
    /// but for the Xbox's outline, which has always had 12).
    pub pieces: usize,
}

/// The bumper, as the Xbox drawing's: a band on the shoulder, the body
/// grown by `thick`. It thins to nothing over `end.1` toward its inner end
/// at `end.0` across, and over `low.1` toward its outer end, `low.0` down.
pub(crate) struct Shoulder {
    pub thick: f32,
    pub end: (f32, f32),
    pub low: (f32, f32),
}

/// A D-pad: one cross (Xbox, Nintendo, Steam), or four keys apart
/// (PlayStation), each pointed toward the middle: how far from the middle
/// its point is, and how round its corners are.
pub(crate) enum Dpad {
    Cross,
    Keys { tip: f32, round: f32 },
}

/// What the D-pad sits in: nothing, a round recess, or a cross-shaped one
/// this much larger than the cross.
pub(crate) enum Recess {
    None,
    Cross(f32),
}

/// A line drawn with no callout.
pub(crate) enum Shape {
    Round(Rounded),
    Ring([f32; 2], f32),
    Dot([f32; 2], f32),
    Curve(Curves),
    Lines(&'static [[f32; 2]]),
}

/// A shape, at the left and mirrored at the right too (`both`), in the
/// finer line of a recess (`fine`) or the full one.
pub(crate) struct Mark {
    pub shape: Shape,
    pub both: bool,
    pub fine: bool,
}

/// A controller in the Xbox drawing's style.
pub(crate) struct Pad {
    /// Its height in units of its width.
    pub high: f32,
    /// The left half of its outline, from the middle of its top edge round
    /// to the middle of its underside; the right half mirrors it.
    pub body: Curves,
    /// The left bumper and trigger; the right ones mirror them.
    pub shoulder: Shoulder,
    pub trigger: Rounded,
    /// The sticks' middles, their rims' and caps' radii.
    pub sticks: [[f32; 2]; 2],
    pub rim: f32,
    pub cap: f32,
    /// The D-pad: its middle, an arm's reach and half its width, its kind
    /// and what it sits in.
    pub dpad: [f32; 2],
    pub arm: f32,
    pub arm_half: f32,
    pub keys: Dpad,
    pub recess: Recess,
    /// The face buttons: the diamond's middle, how far out each is, and its
    /// radius.
    pub face: [f32; 2],
    pub out: f32,
    pub radius: f32,
    /// Select (View, Create, Share, minus) and Start (Menu, Options, plus).
    pub select: Rounded,
    pub start: Rounded,
    /// The D-pad cross's corners' radius: two thirds of an arm's half
    /// width where none is given.
    pub cross_round: Option<f32>,
    /// A lit D-pad arm (`Pad::arm_lit`): how much shorter and narrower it
    /// is than the arm, and its corners' radius (`LIT`).
    pub lit: [f32; 3],
    /// Select and Start are discs (the Xbox's View and Menu), of the
    /// radius of their box's half width, not rounded boxes.
    pub discs: bool,
    /// The buttons' spots as given whole, the texture boxes too, in place
    /// of those made from `paths` (`Pad::spots`).
    pub own_spots: Option<&'static [Spot]>,
    /// What else is drawn.
    pub marks: &'static [Mark],
    /// Each button's leader path, a column after the other, each column
    /// from its top (`Spot::path`).
    pub paths: [(&'static str, Side, &'static [[f32; 2]]); 16],
}

fn mirrored([x, y]: [f32; 2]) -> [f32; 2] {
    [1.0 - x, y]
}

/// Half the width of the lines, as the Xbox drawing's.
const HALF_LINE: f32 = 0.0024;
/// How many straight pieces each curve is drawn as: enough that no corner
/// shows.
const CURVE_PIECES: usize = 20;

/// A line of curves as straight pieces: each curve's corners, the first
/// the last's end, and the box round them.
struct Flat {
    pieces: Vec<(Vec<[f32; 2]>, [f32; 4])>,
}

impl Flat {
    fn of(line: &Curves) -> Flat {
        let mut pieces = Vec::new();
        let mut from = line.start;
        for [first, second, to] in line.curves {
            let mut corners = vec![from];
            for piece in 1..=line.pieces {
                let t = piece as f32 / line.pieces as f32;
                let u = 1.0 - t;
                let at = |axis: usize| {
                    u * u * u * from[axis]
                        + 3.0 * u * u * t * first[axis]
                        + 3.0 * u * t * t * second[axis]
                        + t * t * t * to[axis]
                };
                corners.push([at(0), at(1)]);
            }
            let bounds = corners.iter().fold(
                [f32::MAX, f32::MAX, f32::MIN, f32::MIN],
                |[l, t, r, b], [x, y]| [l.min(*x), t.min(*y), r.max(*x), b.max(*y)],
            );
            pieces.push((corners, bounds));
            from = *to;
        }
        Flat { pieces }
    }

    /// How far `p` is from the line.
    fn distance(&self, p: [f32; 2]) -> f32 {
        let mut near = f32::MAX;
        for (corners, [l, t, r, b]) in &self.pieces {
            let outside = length(
                (l - p[0]).max(p[0] - r).max(0.0),
                (t - p[1]).max(p[1] - b).max(0.0),
            );
            if outside >= near {
                continue;
            }
            for pair in corners.windows(2) {
                near = near.min(to_segment(p, pair[0], pair[1]));
            }
        }
        near
    }

    /// Whether a line to the right of `p` crosses the line an odd number
    /// of times, counting the straight edge from its end back to its
    /// start.
    fn odd(&self, p: [f32; 2]) -> bool {
        let mut inside = false;
        let mut crossed = |a: [f32; 2], b: [f32; 2]| {
            if (a[1] > p[1]) != (b[1] > p[1])
                && p[0] < a[0] + (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1])
            {
                inside = !inside;
            }
        };
        for (corners, _) in &self.pieces {
            for pair in corners.windows(2) {
                crossed(pair[0], pair[1]);
            }
        }
        let first = self.pieces.first().and_then(|(corners, _)| corners.first());
        let last = self.pieces.last().and_then(|(corners, _)| corners.last());
        if let (Some(first), Some(last)) = (first, last) {
            crossed(*last, *first);
        }
        inside
    }
}

/// A line of curves made straight once, by its address.
fn flat(line: &'static Curves) -> &'static Flat {
    static MADE: std::sync::Mutex<Vec<(usize, &'static Flat)>> = std::sync::Mutex::new(Vec::new());
    let key = line as *const Curves as usize;
    let mut made = MADE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some((_, flat)) = made.iter().find(|(at, _)| *at == key) {
        return flat;
    }
    let leaked: &'static Flat = Box::leak(Box::new(Flat::of(line)));
    made.push((key, leaked));
    leaked
}

/// A polyline's distance from `p`.
fn along(p: [f32; 2], points: &[[f32; 2]]) -> f32 {
    points
        .windows(2)
        .map(|pair| to_segment(p, pair[0], pair[1]))
        .fold(f32::MAX, f32::min)
}

fn circle(p: [f32; 2], middle: [f32; 2], radius: f32) -> f32 {
    (length(p[0] - middle[0], p[1] - middle[1]) - radius).abs()
}

/// A filled dot, as a distance from a line (so that `- HALF_LINE` inks it).
fn dot(p: [f32; 2], middle: [f32; 2], radius: f32) -> f32 {
    (length(p[0] - middle[0], p[1] - middle[1]) - radius + HALF_LINE).max(0.0)
}

/// Eased from 0 at `share` 0 to 1 at `share` 1.
fn eased(share: f32) -> f32 {
    let share = share.clamp(0.0, 1.0);
    share * share * (3.0 - 2.0 * share)
}

/// The face buttons in `pad_diagram`'s order: settings name, way out, and
/// Xbox's letter.
const FACES: [(&str, [f32; 2], char); 4] = [
    ("North", [0.0, -1.0], 'Y'),
    ("East", [1.0, 0.0], 'B'),
    ("South", [0.0, 1.0], 'A'),
    ("West", [-1.0, 0.0], 'X'),
];
const NINTENDO_FACES: [char; 4] = ['X', 'A', 'B', 'Y'];
const ARMS: [(&str, [f32; 2]); 4] = [
    ("DPadUp", [0.0, -1.0]),
    ("DPadRight", [1.0, 0.0]),
    ("DPadDown", [0.0, 1.0]),
    ("DPadLeft", [-1.0, 0.0]),
];

/// A pad's parts made once, by the pad's address (`Pad::spots`).
type Made<T> = (usize, &'static [T]);

impl Pad {
    /// How far `p` is outside the body (negative inside).
    pub fn body(&'static self, p: [f32; 2]) -> f32 {
        let p = if p[0] > 0.5 { mirrored(p) } else { p };
        let outline = flat(&self.body);
        let near = outline.distance(p);
        if outline.odd(p) { -near } else { near }
    }

    /// How far `p` is outside a bumper (`right`: the right one), where
    /// `body` is how far it is outside the body.
    fn bumper(&self, p: [f32; 2], right: bool, body: f32) -> f32 {
        let p = if right { mirrored(p) } else { p };
        let Shoulder { thick, end, low } = self.shoulder;
        if p[0] >= end.0 || p[1] >= low.0 {
            return f32::MAX;
        }
        body - thick * eased((end.0 - p[0]) / end.1) * eased((low.0 - p[1]) / low.1)
    }

    fn trigger(&self, p: [f32; 2], right: bool) -> f32 {
        let p = if right { mirrored(p) } else { p };
        self.trigger.to(p)
    }

    /// A bumper's line where the body does not hide it.
    fn bumper_line(&self, p: [f32; 2], right: bool, half: f32, body: f32) -> f32 {
        (self.bumper(p, right, body).abs() - half).max(-body)
    }

    /// A trigger's line where neither the body nor its bumper hides it.
    fn trigger_line(&self, p: [f32; 2], right: bool, half: f32, body: f32) -> f32 {
        (self.trigger(p, right).abs() - half).max(-body.min(self.bumper(p, right, body)))
    }

    fn stick_line(&self, p: [f32; 2], middle: [f32; 2], half: f32) -> f32 {
        circle(p, middle, self.rim).min(circle(p, middle, self.cap)) - half
    }

    fn face_middle(&self, at: usize) -> [f32; 2] {
        let (_, [dx, dy], _) = FACES[at];
        [self.face[0] + dx * self.out, self.face[1] + dy * self.out]
    }

    /// PlayStation's shape on the face button `at` (triangle, circle,
    /// cross, square).
    fn shape_line(&self, p: [f32; 2], at: usize, [x, y]: [f32; 2]) -> f32 {
        let size = self.radius * 0.46;
        let closed = |corners: &[[f32; 2]]| {
            (0..corners.len())
                .map(|at| to_segment(p, corners[at], corners[(at + 1) % corners.len()]))
                .fold(f32::MAX, f32::min)
        };
        match at {
            0 => closed(&[
                [x, y - size * 1.05],
                [x + size * 1.05, y + size * 0.8],
                [x - size * 1.05, y + size * 0.8],
            ]),
            1 => circle(p, [x, y], size),
            2 => to_segment(p, [x - size, y - size], [x + size, y + size]).min(to_segment(
                p,
                [x + size, y - size],
                [x - size, y + size],
            )),
            _ => closed(&[
                [x - size * 0.9, y - size * 0.9],
                [x + size * 0.9, y - size * 0.9],
                [x + size * 0.9, y + size * 0.9],
                [x - size * 0.9, y + size * 0.9],
            ]),
        }
    }

    fn face_line(&self, p: [f32; 2], at: usize, half: f32, kind: Kind) -> f32 {
        let middle = self.face_middle(at);
        let mut near = circle(p, middle, self.radius);
        if kind.shapes() {
            return near.min(self.shape_line(p, at, middle)) - half;
        }
        let letter = match kind {
            Kind::Nintendo => NINTENDO_FACES[at],
            _ => FACES[at].2,
        };
        let tall = self.radius * 0.95;
        let origin = [middle[0] - tall * 0.32, middle[1] - tall / 2.0];
        let place = |[u, v]: [f32; 2]| [origin[0] + u * tall * 0.64, origin[1] + v * tall];
        if let Some((_, strokes)) = STROKES.iter().find(|(known, _)| *known == letter) {
            for stroke in *strokes {
                for pair in stroke.windows(2) {
                    near = near.min(to_segment(p, place(pair[0]), place(pair[1])));
                }
            }
        }
        near - half
    }

    /// The D-pad's cross, grown by `grow`, as a signed distance.
    fn cross(&self, p: [f32; 2], grow: f32) -> f32 {
        let (arm, half) = (self.arm + grow, self.arm_half + grow);
        let round = self.cross_round.unwrap_or(half * 0.66);
        to_round_rect(p, self.dpad, [half, arm], round).min(to_round_rect(
            p,
            self.dpad,
            [arm, half],
            round,
        ))
    }

    /// The key `at` of a D-pad of keys, as a signed distance: a box from
    /// the arm's end toward the middle, pointed there.
    fn key(&self, p: [f32; 2], at: usize, tip: f32, round: f32) -> f32 {
        let (_, [dx, dy]) = ARMS[at];
        // `p` in the key's own frame: along it outward, and across it.
        let (rx, ry) = (p[0] - self.dpad[0], p[1] - self.dpad[1]);
        let out = rx * dx + ry * dy;
        let across = (rx * -dy + ry * dx).abs();
        let (reach, half, point) = (self.arm - round, self.arm_half - round, tip + round);
        // Its right half: the point, the point's shoulder, the outer
        // corner; the left mirrors it.
        let corners = [[0.0, point], [half, point + half], [half, reach]];
        let q = [across, out];
        let mut near = to_segment(q, corners[0], corners[1])
            .min(to_segment(q, corners[1], corners[2]))
            .min(to_segment(q, corners[2], [0.0, reach]));
        let inside = out <= reach && across <= half && out >= point + across;
        if inside {
            near = -near;
        }
        near - round
    }

    fn dpad_line(&self, p: [f32; 2], half: f32) -> f32 {
        let mut near = match self.keys {
            Dpad::Cross => self.cross(p, 0.0).abs() - half,
            Dpad::Keys { tip, round } => (0..ARMS.len())
                .map(|at| self.key(p, at, tip, round).abs() - half)
                .fold(f32::MAX, f32::min),
        };
        if let Recess::Cross(grow) = self.recess {
            near = near.min(self.cross(p, grow).abs() - half * 0.6);
        }
        near
    }

    fn arm_lit(&self, p: [f32; 2], at: usize) -> f32 {
        if let Dpad::Keys { tip, round } = self.keys {
            return self.key(p, at, tip, round) + 0.004;
        }
        let (_, [dx, dy]) = ARMS[at];
        let out = (self.arm + self.arm_half) / 2.0 - 0.002;
        let middle = [self.dpad[0] + dx * out, self.dpad[1] + dy * out];
        let [shorter, narrower, round] = self.lit;
        let (along, across) = (
            (self.arm - self.arm_half) / 2.0 - shorter,
            self.arm_half - narrower,
        );
        let half = if dx == 0.0 {
            [across, along]
        } else {
            [along, across]
        };
        to_round_rect(p, middle, half, round)
    }

    /// Select's or Start's shape (`shape`), as a signed distance: a disc
    /// where the pad's are (`discs`), else the rounded box.
    fn small(&self, shape: &Rounded, p: [f32; 2]) -> f32 {
        if self.discs {
            length(p[0] - shape.middle[0], p[1] - shape.middle[1]) - shape.half[0]
        } else {
            shape.to(p)
        }
    }

    /// How far `p` is from the line of the marks.
    fn marks(&self, p: [f32; 2]) -> f32 {
        let mut near = f32::MAX;
        for mark in self.marks {
            let sides: &[bool] = if mark.both { &[false, true] } else { &[false] };
            for right in sides {
                let q = if *right { mirrored(p) } else { p };
                let distance = match &mark.shape {
                    Shape::Round(shape) => shape.to(q).abs(),
                    Shape::Ring(middle, radius) => circle(q, *middle, *radius),
                    Shape::Dot(middle, radius) => dot(q, *middle, *radius),
                    Shape::Curve(line) => flat(line).distance(q),
                    Shape::Lines(points) => along(q, points),
                };
                let half = if mark.fine {
                    HALF_LINE * 0.6
                } else {
                    HALF_LINE
                };
                near = near.min(distance - half);
            }
        }
        near
    }

    /// How far `p` is outside the ink of the whole controller.
    pub fn whole(&'static self, p: [f32; 2], kind: Kind) -> f32 {
        let half = HALF_LINE;
        let body = self.body(p);
        let mut near = body.abs() - half;
        for right in [false, true] {
            near = near
                .min(self.bumper_line(p, right, half, body))
                .min(self.trigger_line(p, right, half, body));
        }
        for stick in self.sticks {
            near = near.min(self.stick_line(p, stick, half));
        }
        near = near.min(self.dpad_line(p, half));
        for at in 0..FACES.len() {
            near = near.min(self.face_line(p, at, half, kind));
        }
        near = near
            .min(self.small(&self.select, p).abs() - half)
            .min(self.small(&self.start, p).abs() - half);
        near.min(self.marks(p))
    }

    /// How far `p` is outside the ink of one button alone, a little
    /// heavier than in `whole`.
    pub fn part(&'static self, button: &str, p: [f32; 2], kind: Kind) -> Option<f32> {
        let half = HALF_LINE * 1.25;
        if let Some(at) = FACES.iter().position(|(name, ..)| *name == button) {
            return Some(self.face_line(p, at, half, kind));
        }
        if let Some(at) = ARMS.iter().position(|(name, _)| *name == button) {
            return Some(self.arm_lit(p, at));
        }
        Some(match button {
            "LeftTrigger" => self.bumper_line(p, false, half, self.body(p)),
            "RightTrigger" => self.bumper_line(p, true, half, self.body(p)),
            "LeftTrigger2" => self.trigger_line(p, false, half, self.body(p)),
            "RightTrigger2" => self.trigger_line(p, true, half, self.body(p)),
            "LeftThumb" => self.stick_line(p, self.sticks[0], half),
            "RightThumb" => self.stick_line(p, self.sticks[1], half),
            "Select" => self.small(&self.select, p).abs() - half,
            "Start" => self.small(&self.start, p).abs() - half,
            _ => return None,
        })
    }

    /// How far `p` is outside one button's whole shape.
    pub fn solid(&'static self, button: &str, p: [f32; 2]) -> Option<f32> {
        let disc =
            |middle: [f32; 2], radius: f32| length(p[0] - middle[0], p[1] - middle[1]) - radius;
        if let Some(at) = FACES.iter().position(|(name, ..)| *name == button) {
            return Some(disc(self.face_middle(at), self.radius));
        }
        if let Some(at) = ARMS.iter().position(|(name, _)| *name == button) {
            return Some(self.arm_lit(p, at));
        }
        Some(match button {
            "LeftTrigger" | "RightTrigger" => {
                let body = self.body(p);
                self.bumper(p, button == "RightTrigger", body).max(-body)
            }
            "LeftTrigger2" | "RightTrigger2" => {
                let (right, body) = (button == "RightTrigger2", self.body(p));
                self.trigger(p, right)
                    .max(-body.min(self.bumper(p, right, body)))
            }
            "LeftThumb" => disc(self.sticks[0], self.rim),
            "RightThumb" => disc(self.sticks[1], self.rim),
            "Select" => self.small(&self.select, p),
            "Start" => self.small(&self.start, p),
            _ => return None,
        })
    }

    /// The box of one button's texture: left, top, right, bottom.
    pub fn part_box(&self, button: &str) -> [f32; 4] {
        let margin = 0.006;
        let around = |middle: [f32; 2], reach: [f32; 2]| {
            [
                middle[0] - reach[0] - margin,
                middle[1] - reach[1] - margin,
                middle[0] + reach[0] + margin,
                middle[1] + reach[1] + margin,
            ]
        };
        let boxed = |shape: Rounded| around(shape.middle, shape.half);
        if let Some(at) = FACES.iter().position(|(name, ..)| *name == button) {
            return around(self.face_middle(at), [self.radius; 2]);
        }
        if let Some(at) = ARMS.iter().position(|(name, _)| *name == button) {
            let (_, [dx, dy]) = ARMS[at];
            let near = match self.keys {
                Dpad::Keys { tip, .. } => tip,
                Dpad::Cross => self.arm_half,
            };
            let out = (self.arm + near) / 2.0;
            let middle = [self.dpad[0] + dx * out, self.dpad[1] + dy * out];
            let along = (self.arm - near) / 2.0;
            let reach = if dx == 0.0 {
                [self.arm_half, along]
            } else {
                [along, self.arm_half]
            };
            return around(middle, reach);
        }
        // A bumper's band: from the body's side to its inner end, and from
        // above the trigger's top to its lower end.
        let band = || {
            let Shoulder { thick, end, low } = self.shoulder;
            [
                -margin,
                self.trigger.middle[1] - self.trigger.half[1] - margin,
                end.0 + margin,
                low.0 + thick + margin,
            ]
        };
        match button {
            "LeftTrigger" => band(),
            "RightTrigger" => {
                let [l, t, r, b] = band();
                [1.0 - r, t, 1.0 - l, b]
            }
            "LeftTrigger2" => boxed(self.trigger),
            "RightTrigger2" => boxed(self.trigger.mirrored()),
            "LeftThumb" => around(self.sticks[0], [self.rim; 2]),
            "RightThumb" => around(self.sticks[1], [self.rim; 2]),
            "Select" => boxed(self.select),
            _ => boxed(self.start),
        }
    }

    /// Its buttons' spots.
    pub fn spots(&'static self) -> &'static [Spot] {
        if let Some(spots) = self.own_spots {
            return spots;
        }
        static MADE: std::sync::Mutex<Vec<Made<Spot>>> = std::sync::Mutex::new(Vec::new());
        let key = self as *const Pad as usize;
        let mut made = MADE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some((_, spots)) = made.iter().find(|(at, _)| *at == key) {
            return spots;
        }
        let spots: Vec<Spot> = self
            .paths
            .iter()
            .map(|(button, side, path)| Spot {
                button,
                side: *side,
                path,
                part: self.part_box(button),
            })
            .collect();
        let leaked: &'static [Spot] = Box::leak(spots.into_boxed_slice());
        made.push((key, leaked));
        leaked
    }
}

const L: Side = Side::Left;
const R: Side = Side::Right;

const fn curves(start: [f32; 2], curves: &'static [[[f32; 2]; 3]]) -> Curves {
    curves_in(start, curves, CURVE_PIECES)
}

/// A line of curves, each drawn as `pieces` straight pieces.
pub(crate) const fn curves_in(
    start: [f32; 2],
    curves: &'static [[[f32; 2]; 3]],
    pieces: usize,
) -> Curves {
    Curves {
        start,
        curves,
        pieces,
    }
}

/// A lit D-pad arm's insets and corners (`Pad::lit`) on every pad but the
/// Xbox.
const LIT: [f32; 3] = [0.003, 0.005, 0.003];

/// The leader paths of `spots`, as `Pad::paths` holds them.
pub(crate) const fn paths_of(
    spots: &'static [Spot; 16],
) -> [(&'static str, Side, &'static [[f32; 2]]); 16] {
    let mut paths: [(&'static str, Side, &'static [[f32; 2]]); 16] = [("", Side::Left, &[]); 16];
    let mut at = 0;
    while at < 16 {
        paths[at] = (spots[at].button, spots[at].side, spots[at].path);
        at += 1;
    }
    paths
}

const fn mark(shape: Shape) -> Mark {
    Mark {
        shape,
        both: false,
        fine: false,
    }
}

const fn both(shape: Shape) -> Mark {
    Mark {
        shape,
        both: true,
        fine: false,
    }
}

const fn fine(shape: Shape) -> Mark {
    Mark {
        shape,
        both: false,
        fine: true,
    }
}

const fn both_fine(shape: Shape) -> Mark {
    Mark {
        shape,
        both: true,
        fine: true,
    }
}

/// The PlayStation 5's DualSense: a wide round body whose grips flow
/// down from it, the touch pad across the top between light bars, keys
/// for the D-pad, and the seam where the light wings meet the dark middle.
pub(crate) static PS5: Pad = Pad {
    high: 0.672,
    body: curves(
        [0.5, 0.036],
        &[
            [[0.42, 0.036], [0.34, 0.036], [0.29, 0.038]],
            [[0.2, 0.042], [0.1, 0.052], [0.065, 0.102]],
            [[0.035, 0.147], [0.018, 0.312], [0.018, 0.432]],
            [[0.018, 0.542], [0.04, 0.632], [0.085, 0.652]],
            [[0.115, 0.664], [0.14, 0.66], [0.15, 0.64]],
            [[0.175, 0.572], [0.21, 0.472], [0.255, 0.44]],
            [[0.29, 0.424], [0.38, 0.422], [0.5, 0.422]],
        ],
    ),
    shoulder: Shoulder {
        thick: 0.018,
        end: (0.29, 0.05),
        low: (0.122, 0.05),
    },
    trigger: rounded([0.205, 0.027], [0.067, 0.027], 0.022),
    sticks: [[0.348, 0.322], [0.652, 0.322]],
    rim: 0.063,
    cap: 0.045,
    dpad: [0.2, 0.189],
    arm: 0.084,
    arm_half: 0.026,
    keys: Dpad::Keys {
        tip: 0.02,
        round: 0.011,
    },
    recess: Recess::None,
    face: [0.8, 0.189],
    out: 0.071,
    radius: 0.031,
    select: rounded([0.278, 0.089], [0.011, 0.02], 0.011),
    start: rounded([0.722, 0.089], [0.011, 0.02], 0.011),
    cross_round: None,
    lit: LIT,
    discs: false,
    own_spots: None,
    marks: &[
        mark(Shape::Curve(curves(
            [0.31, 0.036],
            &[
                [[0.3185, 0.102], [0.335, 0.172], [0.347, 0.199]],
                [[0.353, 0.212], [0.362, 0.218], [0.38, 0.218]],
                [[0.45, 0.218], [0.55, 0.218], [0.62, 0.218]],
                [[0.638, 0.218], [0.647, 0.212], [0.653, 0.199]],
                [[0.665, 0.172], [0.682, 0.102], [0.69, 0.036]],
            ],
        ))),
        both_fine(Shape::Curve(curves(
            [0.296, 0.048],
            &[[[0.305, 0.112], [0.3185, 0.172], [0.333, 0.207]]],
        ))),
        both(Shape::Curve(curves(
            [0.36, 0.227],
            &[
                [[0.31, 0.23], [0.275, 0.247], [0.262, 0.292]],
                [[0.245, 0.352], [0.205, 0.482], [0.15, 0.64]],
            ],
        ))),
        mark(Shape::Ring([0.5, 0.317], 0.017)),
        mark(Shape::Round(rounded([0.5, 0.37], [0.021, 0.0055], 0.0055))),
    ],
    paths: [
        ("LeftTrigger2", L, &[[0.205, 0.011], [-REACH, 0.002]]),
        ("LeftTrigger", L, &[[0.125, 0.052], [-REACH, 0.105]]),
        (
            "Select",
            Side::Top,
            &[
                [0.278, 0.069],
                [0.278, -0.02],
                [0.45, -0.02],
                [0.45, -REACH],
            ],
        ),
        ("DPadUp", L, &[[0.2, 0.107], [0.14, 0.118], [-REACH, 0.209]]),
        ("DPadLeft", L, &[[0.118, 0.189], [-REACH, 0.312]]),
        ("DPadDown", L, &[[0.2, 0.271], [-REACH, 0.415]]),
        (
            "DPadRight",
            L,
            &[[0.282, 0.189], [0.262, 0.282], [-REACH, 0.519]],
        ),
        ("LeftThumb", L, &[[0.289, 0.347], [-REACH, 0.622]]),
        ("RightTrigger2", R, &[[0.795, 0.011], [1.0 + REACH, 0.002]]),
        ("RightTrigger", R, &[[0.875, 0.052], [1.0 + REACH, 0.105]]),
        (
            "Start",
            Side::Top,
            &[
                [0.722, 0.069],
                [0.722, -0.02],
                [0.55, -0.02],
                [0.55, -REACH],
            ],
        ),
        ("North", R, &[[0.829, 0.107], [1.0 + REACH, 0.209]]),
        ("East", R, &[[0.902, 0.189], [1.0 + REACH, 0.312]]),
        ("South", R, &[[0.8, 0.291], [1.0 + REACH, 0.415]]),
        (
            "West",
            R,
            &[[0.76, 0.189], [0.785, 0.36], [1.0 + REACH, 0.519]],
        ),
        ("RightThumb", R, &[[0.711, 0.347], [1.0 + REACH, 0.622]]),
    ],
};

/// The PlayStation 4's DualShock 4: a flat-faced body with angled grips,
/// the touch pad hanging from the top edge with the light bar's edge
/// across its top, keys for the D-pad, and the underside dipping round
/// the sticks.
pub(crate) static PS4: Pad = Pad {
    high: 0.635,
    body: curves(
        [0.5, 0.06],
        &[
            [[0.43, 0.06], [0.35, 0.06], [0.3, 0.06]],
            [[0.28, 0.06], [0.27, 0.0498], [0.25, 0.049]],
            [[0.1801, 0.0462], [0.1169, 0.0442], [0.082, 0.08]],
            [[0.0611, 0.1015], [0.0489, 0.1405], [0.042, 0.19]],
            [[0.0254, 0.3088], [0.022, 0.37], [0.022, 0.47]],
            [[0.022, 0.54], [0.048, 0.623], [0.098, 0.623]],
            [[0.138, 0.623], [0.1811, 0.5865], [0.203, 0.52]],
            [[0.2187, 0.4725], [0.2337, 0.4349], [0.262, 0.425]],
            [[0.2903, 0.4151], [0.305, 0.436], [0.345, 0.436]],
            [[0.385, 0.436], [0.4002, 0.4196], [0.43, 0.416]],
            [[0.4598, 0.4124], [0.47, 0.412], [0.5, 0.412]],
        ],
    ),
    shoulder: Shoulder {
        thick: 0.022,
        end: (0.285, 0.05),
        low: (0.13, 0.05),
    },
    trigger: rounded([0.2, 0.03], [0.05, 0.03], 0.022),
    sticks: [[0.346, 0.322], [0.654, 0.322]],
    rim: 0.074,
    cap: 0.05,
    dpad: [0.19, 0.197],
    arm: 0.07,
    arm_half: 0.022,
    keys: Dpad::Keys {
        tip: 0.016,
        round: 0.007,
    },
    recess: Recess::None,
    face: [0.81, 0.198],
    out: 0.067,
    radius: 0.03,
    select: rounded([0.288, 0.107], [0.009, 0.021], 0.009),
    start: rounded([0.712, 0.107], [0.009, 0.021], 0.009),
    cross_round: None,
    lit: LIT,
    discs: false,
    own_spots: None,
    marks: &[
        mark(Shape::Curve(curves(
            [0.335, 0.06],
            &[
                [[0.335, 0.12], [0.338, 0.18], [0.342, 0.212]],
                [[0.345, 0.232], [0.355, 0.234], [0.375, 0.234]],
                [[0.45, 0.238], [0.55, 0.238], [0.625, 0.234]],
                [[0.645, 0.234], [0.655, 0.232], [0.658, 0.212]],
                [[0.662, 0.18], [0.665, 0.12], [0.665, 0.06]],
            ],
        ))),
        fine(Shape::Lines(&[[0.336, 0.074], [0.664, 0.074]])),
        mark(Shape::Ring([0.5, 0.3385], 0.017)),
    ],
    paths: [
        ("LeftTrigger2", L, &[[0.2, 0.012], [-REACH, 0.008]]),
        ("LeftTrigger", L, &[[0.12, 0.047], [-REACH, 0.11]]),
        (
            "Select",
            Side::Top,
            &[
                [0.288, 0.086],
                [0.288, -0.02],
                [0.45, -0.02],
                [0.45, -REACH],
            ],
        ),
        ("DPadUp", L, &[[0.19, 0.13], [0.14, 0.138], [-REACH, 0.212]]),
        ("DPadLeft", L, &[[0.125, 0.197], [-REACH, 0.314]]),
        ("DPadDown", L, &[[0.19, 0.262], [-REACH, 0.416]]),
        (
            "DPadRight",
            L,
            &[[0.255, 0.2], [0.24, 0.32], [-REACH, 0.518]],
        ),
        ("LeftThumb", L, &[[0.274, 0.345], [-REACH, 0.62]]),
        ("RightTrigger2", R, &[[0.8, 0.012], [1.0 + REACH, 0.008]]),
        ("RightTrigger", R, &[[0.88, 0.047], [1.0 + REACH, 0.11]]),
        (
            "Start",
            Side::Top,
            &[
                [0.712, 0.086],
                [0.712, -0.02],
                [0.55, -0.02],
                [0.55, -REACH],
            ],
        ),
        ("North", R, &[[0.84, 0.131], [1.0 + REACH, 0.212]]),
        ("East", R, &[[0.907, 0.198], [1.0 + REACH, 0.314]]),
        ("South", R, &[[0.81, 0.295], [1.0 + REACH, 0.416]]),
        (
            "West",
            R,
            &[[0.773, 0.2], [0.753, 0.305], [1.0 + REACH, 0.518]],
        ),
        ("RightThumb", R, &[[0.726, 0.345], [1.0 + REACH, 0.62]]),
    ],
};

/// The Steam Controller (2026): a broad body with short grips, the sticks
/// high between the D-pad and the face buttons, and two square trackpads
/// under them with the ••• button between.
pub(crate) static STEAM: Pad = Pad {
    high: 0.79,
    body: curves(
        [0.5, 0.046],
        &[
            [[0.38, 0.046], [0.28, 0.0488], [0.2, 0.048]],
            [[0.15, 0.0475], [0.1141, 0.0607], [0.092, 0.094]],
            [[0.0754, 0.119], [0.0678, 0.1608], [0.06, 0.2]],
            [[0.0365, 0.3177], [0.03, 0.43], [0.03, 0.55]],
            [[0.03, 0.63], [0.05, 0.77], [0.11, 0.77]],
            [[0.15, 0.77], [0.1982, 0.7291], [0.207, 0.685]],
            [[0.2129, 0.6556], [0.24, 0.5815], [0.27, 0.58]],
            [[0.3199, 0.5775], [0.4, 0.575], [0.5, 0.575]],
        ],
    ),
    shoulder: Shoulder {
        thick: 0.018,
        end: (0.31, 0.05),
        low: (0.12, 0.05),
    },
    trigger: rounded([0.2, 0.028], [0.075, 0.028], 0.022),
    sticks: [[0.35, 0.228], [0.65, 0.228]],
    rim: 0.062,
    cap: 0.044,
    dpad: [0.19, 0.177],
    arm: 0.07,
    arm_half: 0.024,
    keys: Dpad::Cross,
    recess: Recess::None,
    face: [0.807, 0.165],
    out: 0.056,
    radius: 0.027,
    select: rounded([0.315, 0.1], [0.03, 0.012], 0.012),
    start: rounded([0.685, 0.1], [0.03, 0.012], 0.012),
    cross_round: None,
    lit: LIT,
    discs: false,
    own_spots: None,
    marks: &[
        mark(Shape::Ring([0.5, 0.165], 0.032)),
        both(Shape::Curve(curves(
            [0.242, 0.3163],
            &[
                [[0.293, 0.3184], [0.344, 0.3206], [0.395, 0.3227]],
                [[0.4116, 0.3234], [0.4244, 0.3374], [0.4236, 0.354]],
                [[0.4212, 0.407], [0.4188, 0.46], [0.4164, 0.513]],
                [[0.4156, 0.5296], [0.4017, 0.5413], [0.3852, 0.5393]],
                [[0.3324, 0.5328], [0.2796, 0.5262], [0.2268, 0.5197]],
                [[0.2103, 0.5177], [0.198, 0.5026], [0.1992, 0.4861]],
                [[0.2027, 0.439], [0.2063, 0.392], [0.2098, 0.3449]],
                [[0.211, 0.3284], [0.2254, 0.3156], [0.242, 0.3163]],
            ],
        ))),
        mark(Shape::Round(rounded([0.5, 0.425], [0.036, 0.014], 0.014))),
        mark(Shape::Dot([0.486, 0.425], 0.0035)),
        mark(Shape::Dot([0.5, 0.425], 0.0035)),
        mark(Shape::Dot([0.514, 0.425], 0.0035)),
    ],
    paths: [
        ("LeftTrigger2", L, &[[0.16, 0.008], [-REACH, -0.01]]),
        ("LeftTrigger", L, &[[0.215, 0.039], [-REACH, 0.105]]),
        (
            "Select",
            Side::Top,
            &[[0.285, 0.1], [0.285, -0.02], [0.47, -0.02], [0.47, -REACH]],
        ),
        ("DPadUp", L, &[[0.172, 0.11], [0.12, 0.125], [-REACH, 0.22]]),
        ("DPadLeft", L, &[[0.12, 0.177], [-REACH, 0.335]]),
        ("DPadDown", L, &[[0.166, 0.228], [-REACH, 0.45]]),
        (
            "DPadRight",
            L,
            &[
                [0.26, 0.18],
                [0.248, 0.265],
                [0.172, 0.268],
                [-REACH, 0.565],
            ],
        ),
        ("LeftThumb", L, &[[0.306, 0.272], [-REACH, 0.68]]),
        ("RightTrigger2", R, &[[0.84, 0.008], [1.0 + REACH, -0.01]]),
        ("RightTrigger", R, &[[0.785, 0.039], [1.0 + REACH, 0.105]]),
        (
            "Start",
            Side::Top,
            &[[0.715, 0.1], [0.715, -0.02], [0.53, -0.02], [0.53, -REACH]],
        ),
        ("North", R, &[[0.828, 0.091], [1.0 + REACH, 0.22]]),
        ("East", R, &[[0.89, 0.165], [1.0 + REACH, 0.335]]),
        ("South", R, &[[0.807, 0.248], [1.0 + REACH, 0.45]]),
        (
            "West",
            R,
            &[[0.778, 0.165], [0.761, 0.258], [1.0 + REACH, 0.565]],
        ),
        ("RightThumb", R, &[[0.694, 0.272], [1.0 + REACH, 0.68]]),
    ],
};

/// Nintendo's Pro Controller: the sticks offset as the Xbox's, the D-pad
/// in a cross-shaped recess, minus and plus over Capture and Home, and the
/// grips' edges.
pub(crate) static PRO: Pad = Pad {
    high: 0.702,
    body: curves(
        [0.5, 0.046],
        &[
            [[0.4, 0.046], [0.35, 0.046], [0.27, 0.046]],
            [[0.17, 0.046], [0.136, 0.0488], [0.108, 0.084]],
            [[0.0893, 0.1075], [0.0847, 0.1426], [0.078, 0.182]],
            [[0.0579, 0.3003], [0.0256, 0.4121], [0.022, 0.532]],
            [[0.0202, 0.592], [0.055, 0.68], [0.1, 0.68]],
            [[0.14, 0.68], [0.1774, 0.6266], [0.2, 0.582]],
            [[0.2226, 0.5374], [0.2552, 0.4816], [0.285, 0.478]],
            [[0.3247, 0.4732], [0.4, 0.474], [0.5, 0.474]],
        ],
    ),
    shoulder: Shoulder {
        thick: 0.018,
        end: (0.33, 0.05),
        low: (0.132, 0.05),
    },
    trigger: rounded([0.225, 0.028], [0.077, 0.028], 0.022),
    sticks: [[0.235, 0.207], [0.635, 0.347]],
    rim: 0.068,
    cap: 0.046,
    dpad: [0.35, 0.347],
    arm: 0.064,
    arm_half: 0.021,
    keys: Dpad::Cross,
    recess: Recess::Cross(0.009),
    face: [0.758, 0.212],
    out: 0.074,
    radius: 0.034,
    select: rounded([0.385, 0.137], [0.018, 0.018], 0.018),
    start: rounded([0.615, 0.137], [0.018, 0.018], 0.018),
    cross_round: None,
    lit: LIT,
    discs: false,
    own_spots: None,
    marks: &[
        mark(Shape::Round(rounded([0.432, 0.217], [0.016, 0.016], 0.005))),
        mark(Shape::Ring([0.568, 0.217], 0.02)),
        both(Shape::Curve(curves(
            [0.0595, 0.282],
            &[
                [[0.105, 0.282], [0.15, 0.312], [0.185, 0.372]],
                [[0.215, 0.422], [0.24, 0.472], [0.262, 0.497]],
            ],
        ))),
    ],
    paths: [
        ("LeftTrigger2", L, &[[0.225, 0.011], [-REACH, 0.002]]),
        ("LeftTrigger", L, &[[0.13, 0.054], [-REACH, 0.105]]),
        (
            "Select",
            Side::Top,
            &[
                [0.385, 0.119],
                [0.385, -0.02],
                [0.45, -0.02],
                [0.45, -REACH],
            ],
        ),
        ("LeftThumb", L, &[[0.167, 0.207], [-REACH, 0.209]]),
        ("DPadUp", L, &[[0.35, 0.283], [-REACH, 0.312]]),
        ("DPadLeft", L, &[[0.286, 0.347], [-REACH, 0.415]]),
        ("DPadDown", L, &[[0.35, 0.411], [-REACH, 0.519]]),
        (
            "DPadRight",
            L,
            &[
                [0.414, 0.347],
                // The corner cut, so that the line turns smoothly.
                [0.392, 0.425],
                [0.36, 0.455],
                [0.19, 0.455],
                [-REACH, 0.622],
            ],
        ),
        ("RightTrigger2", R, &[[0.775, 0.011], [1.0 + REACH, 0.002]]),
        ("RightTrigger", R, &[[0.87, 0.054], [1.0 + REACH, 0.105]]),
        (
            "Start",
            Side::Top,
            &[
                [0.615, 0.119],
                [0.615, -0.02],
                [0.55, -0.02],
                [0.55, -REACH],
            ],
        ),
        ("North", R, &[[0.792, 0.138], [1.0 + REACH, 0.209]]),
        ("East", R, &[[0.866, 0.212], [1.0 + REACH, 0.312]]),
        ("South", R, &[[0.758, 0.32], [1.0 + REACH, 0.415]]),
        (
            "West",
            R,
            &[[0.718, 0.212], [0.712, 0.31], [1.0 + REACH, 0.519]],
        ),
        ("RightThumb", R, &[[0.703, 0.347], [1.0 + REACH, 0.622]]),
    ],
};

/// The Steam Deck whole (a): a long body with the screen in its middle,
/// the sticks over square trackpads, the Steam and ••• buttons and the
/// speakers' slots under them, and the seams of its grips.
pub(crate) static DECK: Pad = Pad {
    high: 0.436,
    body: curves(
        [0.5, 0.033],
        &[
            [[0.35, 0.033], [0.218, 0.033], [0.068, 0.033]],
            [[0.042, 0.033], [0.022, 0.054], [0.022, 0.08]],
            [[0.022, 0.16], [0.024, 0.256], [0.024, 0.336]],
            [[0.024, 0.376], [0.057, 0.421], [0.105, 0.421]],
            [[0.255, 0.421], [0.35, 0.421], [0.5, 0.421]],
        ],
    ),
    shoulder: Shoulder {
        thick: 0.015,
        end: (0.21, 0.04),
        low: (0.07, 0.03),
    },
    trigger: rounded([0.125, 0.021], [0.06, 0.021], 0.016),
    sticks: [[0.167, 0.114], [0.833, 0.114]],
    rim: 0.04,
    cap: 0.026,
    dpad: [0.0725, 0.0985],
    arm: 0.0375,
    arm_half: 0.0135,
    keys: Dpad::Cross,
    recess: Recess::None,
    face: [0.9275, 0.1005],
    out: 0.031,
    radius: 0.0128,
    select: rounded([0.122, 0.056], [0.016, 0.007], 0.007),
    start: rounded([0.878, 0.056], [0.016, 0.007], 0.007),
    cross_round: None,
    lit: LIT,
    discs: false,
    own_spots: None,
    marks: &[
        mark(Shape::Round(rounded([0.5, 0.2235], [0.283, 0.1775], 0.01))),
        fine(Shape::Round(rounded([0.5, 0.2235], [0.25, 0.155], 0.004))),
        both(Shape::Round(rounded(
            [0.157, 0.2215],
            [0.055, 0.0535],
            0.011,
        ))),
        both(Shape::Round(rounded(
            [0.1825, 0.3035],
            [0.0275, 0.0125],
            0.0125,
        ))),
        mark(Shape::Dot([0.8065, 0.3035], 0.0028)),
        mark(Shape::Dot([0.8175, 0.3035], 0.0028)),
        mark(Shape::Dot([0.8285, 0.3035], 0.0028)),
        both(Shape::Lines(&[[0.153, 0.336], [0.21, 0.336]])),
        both(Shape::Lines(&[[0.16, 0.346], [0.21, 0.346]])),
        both(Shape::Lines(&[[0.167, 0.356], [0.21, 0.356]])),
        both(Shape::Curve(curves(
            [0.023, 0.168],
            &[
                [[0.043, 0.168], [0.038, 0.168], [0.058, 0.168]],
                [[0.065, 0.168], [0.07, 0.174], [0.07, 0.181]],
                [[0.07, 0.211], [0.07, 0.238], [0.07, 0.268]],
                [[0.07, 0.288], [0.1328, 0.3681], [0.163, 0.42]],
            ],
        ))),
    ],
    paths: [
        ("LeftTrigger2", L, &[[0.11, 0.008], [-REACH, -0.01]]),
        ("LeftTrigger", L, &[[0.045, 0.031], [-REACH, 0.06]]),
        // Up from its top, just above the body, then toward the middle
        // (short of the cut screen) before it rises to its words: they
        // stand clear of the triggers' callouts, and it passes right of
        // where the left trigger's leader starts (`0.11`).
        (
            "Select",
            Side::Top,
            &[
                [0.122, 0.049],
                [0.122, -0.02],
                [0.36, -0.02],
                [0.36, -REACH],
            ],
        ),
        (
            "DPadUp",
            L,
            &[[0.0725, 0.061], [0.045, 0.066], [-REACH, 0.13]],
        ),
        ("DPadLeft", L, &[[0.035, 0.0985], [-REACH, 0.2]]),
        ("DPadDown", L, &[[0.0725, 0.136], [-REACH, 0.27]]),
        (
            "DPadRight",
            L,
            &[[0.11, 0.0985], [0.112, 0.155], [-REACH, 0.34]],
        ),
        (
            "LeftThumb",
            L,
            &[[0.135, 0.146], [0.15, 0.215], [-REACH, 0.41]],
        ),
        ("RightTrigger2", R, &[[0.89, 0.008], [1.0 + REACH, -0.01]]),
        ("RightTrigger", R, &[[0.955, 0.031], [1.0 + REACH, 0.06]]),
        (
            "Start",
            Side::Top,
            &[
                [0.878, 0.049],
                [0.878, -0.02],
                [0.64, -0.02],
                [0.64, -REACH],
            ],
        ),
        ("North", R, &[[0.9365, 0.0605], [1.0 + REACH, 0.13]]),
        ("East", R, &[[0.9713, 0.1005], [1.0 + REACH, 0.2]]),
        ("South", R, &[[0.9275, 0.1443], [1.0 + REACH, 0.27]]),
        (
            "West",
            R,
            &[[0.909, 0.1005], [0.9015, 0.152], [1.0 + REACH, 0.34]],
        ),
        (
            "RightThumb",
            R,
            &[[0.865, 0.146], [0.85, 0.215], [1.0 + REACH, 0.41]],
        ),
    ],
};

/// The Deck with the middle of its screen cut out (b): the whole Deck's
/// part left of `CUT.0` and right of `CUT.1`, pulled together with `GAP`
/// between them, where the break lines stand.
const CUT: (f32, f32) = (0.36, 0.64);
const GAP: f32 = 0.02;
/// The cut Deck's width in the whole Deck's units.
const CUT_WIDE: f32 = 1.0 - (CUT.1 - CUT.0) + 2.0 * GAP;

/// A drawing: one of these pads, or the Deck cut.
pub(crate) enum Art {
    Whole(&'static Pad),
    Cut(&'static Pad),
}

/// Where a point of the cut Deck is on the whole Deck, or None in the gap.
fn uncut(p: [f32; 2]) -> Option<[f32; 2]> {
    let q = [p[0] * CUT_WIDE, p[1] * CUT_WIDE];
    if q[0] <= CUT.0 {
        Some(q)
    } else if q[0] >= CUT.0 + 2.0 * GAP {
        Some([q[0] - 2.0 * GAP + (CUT.1 - CUT.0), q[1]])
    } else {
        None
    }
}

/// Where a point of the whole Deck is on the cut one (points beside the
/// drawing stay beside it).
fn cut_x(x: f32) -> f32 {
    if !(0.0..=1.0).contains(&x) {
        x
    } else if x <= CUT.0 {
        x / CUT_WIDE
    } else {
        (x - (CUT.1 - CUT.0) + 2.0 * GAP) / CUT_WIDE
    }
}

/// The two break lines across the cut, as an engineering drawing's long
/// break: each straight, a little longer than the body is tall, with one
/// sharp zigzag across its middle.
fn break_lines(p: [f32; 2], pad: &'static Pad) -> f32 {
    let underside = pad.body.curves.last().map_or(pad.high, |curve| curve[2][1]);
    let (top, bottom) = (pad.body.start[1] - BREAK_PAST, underside + BREAK_PAST);
    let middle = (top + bottom) / 2.0;
    let zig = 0.024;
    [CUT.0, CUT.0 + GAP * 2.0]
        .into_iter()
        .map(|x| {
            let x = x / CUT_WIDE;
            let (t, b, m) = (top / CUT_WIDE, bottom / CUT_WIDE, middle / CUT_WIDE);
            along(
                p,
                &[
                    [x, t],
                    [x, m - zig],
                    [x - zig * 0.55, m - zig * 0.3],
                    [x + zig * 0.55, m + zig * 0.3],
                    [x, m + zig],
                    [x, b],
                ],
            )
        })
        .fold(f32::MAX, f32::min)
}

/// How far past the body's top and underside the break lines reach.
const BREAK_PAST: f32 = 0.012;

impl Art {
    pub fn high(&self) -> f32 {
        match self {
            Art::Whole(pad) => pad.high,
            Art::Cut(pad) => pad.high / CUT_WIDE,
        }
    }

    /// How far `p` is outside the body.
    pub fn body(&self, p: [f32; 2]) -> f32 {
        match self {
            Art::Whole(pad) => pad.body(p),
            Art::Cut(pad) => uncut(p).map_or(1.0, |q| pad.body(q) / CUT_WIDE),
        }
    }

    pub fn whole(&self, p: [f32; 2], kind: Kind) -> f32 {
        match self {
            Art::Whole(pad) => pad.whole(p, kind),
            Art::Cut(pad) => {
                // The pad's lines end at the break lines, as thick as
                // the whole Deck's.
                let near = uncut(p).map_or(f32::MAX, |q| {
                    (pad.whole(q, kind) + HALF_LINE) / CUT_WIDE - HALF_LINE
                });
                near.min(break_lines(p, pad) - HALF_LINE)
            }
        }
    }

    pub fn part(&self, button: &str, p: [f32; 2], kind: Kind) -> Option<f32> {
        match self {
            Art::Whole(pad) => pad.part(button, p, kind),
            Art::Cut(pad) => Some(
                uncut(p)
                    .and_then(|q| pad.part(button, q, kind))
                    .map_or(f32::MAX, |d| (d + HALF_LINE) / CUT_WIDE - HALF_LINE),
            ),
        }
    }

    pub fn solid(&self, button: &str, p: [f32; 2]) -> Option<f32> {
        match self {
            Art::Whole(pad) => pad.solid(button, p),
            Art::Cut(pad) => Some(
                uncut(p)
                    .and_then(|q| pad.solid(button, q))
                    .map_or(f32::MAX, |d| d / CUT_WIDE),
            ),
        }
    }

    pub fn spots(&self) -> &'static [Spot] {
        match self {
            Art::Whole(pad) => pad.spots(),
            Art::Cut(pad) => {
                static MADE: std::sync::OnceLock<&'static [Spot]> = std::sync::OnceLock::new();
                MADE.get_or_init(|| {
                    let point = |[x, y]: [f32; 2]| [cut_x(x), y / CUT_WIDE];
                    let spots: Vec<Spot> = pad
                        .spots()
                        .iter()
                        .map(|spot| {
                            let path: Vec<[f32; 2]> =
                                spot.path.iter().map(|at| point(*at)).collect();
                            let [l, t, r, b] = spot.part;
                            Spot {
                                button: spot.button,
                                side: spot.side,
                                path: Box::leak(path.into_boxed_slice()),
                                part: [cut_x(l), t / CUT_WIDE, cut_x(r), b / CUT_WIDE],
                            }
                        })
                        .collect();
                    Box::leak(spots.into_boxed_slice())
                })
            }
        }
    }
}

/// The drawing of a pad of the kind `kind`.
pub(crate) fn art(kind: Kind) -> Art {
    match kind {
        Kind::Xbox => Art::Whole(&super::pad_diagram::XBOX),
        Kind::PlayStation => Art::Whole(&PS5),
        Kind::Ps4 => Art::Whole(&PS4),
        Kind::Steam => Art::Whole(&STEAM),
        Kind::Nintendo => Art::Whole(&PRO),
        Kind::Deck if DECK_CUT => Art::Cut(&DECK),
        Kind::Deck => Art::Whole(&DECK),
    }
}

/// Whether the Deck is drawn cut (`DECK_CUT`), for the probes, and the
/// Deck drawn the other way, to compare.
pub(crate) fn deck_other() -> Art {
    if DECK_CUT {
        Art::Whole(&DECK)
    } else {
        Art::Cut(&DECK)
    }
}
