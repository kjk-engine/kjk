//! A controller drawn as a line drawing, with a callout for each button:
//! a thin leader from the button, with a dot at the button's end, out to
//! a short shelf beside the words that say what the button does. The
//! controller presets screen (`screens::pad_presets`) shows a preset's
//! bindings with it.
//!
//! The controller is drawn as the pad in use is shaped (`Shown::kind`): a
//! generic one in the Xbox layout, seen from the front, with the bumpers
//! and the triggers along its top edge, drawn here; the PlayStation 5's
//! and 4's, the Steam Deck's, the Steam Controller's and Nintendo's Pro
//! Controller's in `pad_shapes`. None is a maker's art: every line is
//! drawn from distances to plain shapes (`made`), as the pad's button
//! pictures are (`icons`).
//!
//! The left buttons' callouts stand in a column at the controller's left,
//! the right buttons' in a column at its right, and the two middle
//! buttons' above it. The leaders never cross: each leaves the controller
//! along a path of its own (`SPOTS`) to a point beside it, and the words
//! of a column keep the order of those points.

use fmt_odyssey::gui::{Component as Placed, Control, align};

use super::{Component, Opt};
use crate::draw::{DrawList, Quad, TextureId};
use crate::icons::{Drawn, Kind, STROKES, length, to_round_rect, to_segment};
use crate::paint::{ControlState, Painter, rect_of, rgba};
use crate::skin::Source;

use super::pad_shapes;

pub struct PadDiagram;

/// The start of the names of the textures made here: `kjkpadline_body` is
/// the whole controller, `kjkpadline_fill` the inside of its body,
/// `kjkpadline_bar` a leader's line, and
/// `kjkpadline_<button>` one button alone (`kjkpadline_south`), drawn over
/// the controller in the accent colour.
pub const PREFIX: &str = "kjkpadline_";
const BODY: &str = "body";
const FILL: &str = "fill";
const BAR: &str = "bar";
/// What ends the name of the texture of one button filled
/// (`kjkpadline_south_solid`).
const SOLID: &str = "_solid";

/// The controller's height. All its shapes are in units of its width,
/// from its left edge and its top (the triggers' top).
pub const HIGH: f32 = 0.7;
/// Half the width of the controller's lines.
const HALF_LINE: f32 = 0.0024;
/// The pixels of a texture made here for each unit.
const TEXELS: f32 = 960.0;

/// The left half of the body's outline, from the middle of its top edge
/// round to the middle of its underside, as cubic curves that each start
/// where the one before ends: two points that pull the curve, and its end.
/// The top edge is flat across the middle and rolls into a wide round
/// shoulder. The side leans out from the shoulder down to the grip, which
/// ends in a rounded point at the bottom outer corner. The grip's inner
/// edge climbs to a wide arch between the grips. The right half mirrors
/// it.
const OUTLINE_START: [f32; 2] = [0.5, 0.066];
const OUTLINE: [[[f32; 2]; 3]; 7] = [
    [[0.43, 0.066], [0.36, 0.066], [0.295, 0.066]],
    [[0.232, 0.066], [0.185, 0.088], [0.165, 0.14]],
    [[0.149, 0.182], [0.06, 0.385], [0.046, 0.495]],
    [[0.036, 0.585], [0.064, 0.668], [0.126, 0.668]],
    [[0.152, 0.668], [0.2, 0.61], [0.25, 0.558]],
    [[0.28, 0.527], [0.31, 0.501], [0.36, 0.501]],
    [[0.41, 0.501], [0.45, 0.501], [0.5, 0.501]],
];
/// How many straight pieces each curve of the outline is drawn as.
const CURVE_PIECES: usize = 12;
/// The left bumper: a band on the shoulder, the body grown by
/// `BUMPER_THICK`. It thins to nothing over `BUMPER_END.1` toward its
/// inner end, across at `BUMPER_END.0`, and over `BUMPER_LOW.1` toward its
/// outer end, at the corner of the shoulder (`BUMPER_LOW.0` down), so that
/// all of it sits on the top edge. The right one mirrors
/// it.
const BUMPER_THICK: f32 = 0.022;
const BUMPER_END: (f32, f32) = (0.35, 0.06);
const BUMPER_LOW: (f32, f32) = (0.105, 0.055);
/// The left trigger behind its bumper, as a rounded box.
const TRIGGER: ([f32; 2], [f32; 2], f32) = ([0.262, 0.04], [0.042, 0.028], 0.022);

/// The sticks: where they are, their rim and their cap.
const LEFT_STICK: [f32; 2] = [0.26, 0.222];
const RIGHT_STICK: [f32; 2] = [0.622, 0.36];
const STICK_RIM: f32 = 0.06;
const STICK_CAP: f32 = 0.04;
/// The D-pad: its middle, how far an arm reaches, half an arm's width,
/// and the round recess it sits in.
const DPAD: [f32; 2] = [0.379, 0.371];
const ARM: f32 = 0.052;
const ARM_HALF: f32 = 0.018;
const RECESS: f32 = 0.072;
/// The face buttons: the diamond's middle, how far out each is, and its
/// radius.
const FACE: [f32; 2] = [0.739, 0.222];
const FACE_OUT: f32 = 0.062;
const FACE_RADIUS: f32 = 0.029;
/// The small buttons in the middle: View and Menu level with each other,
/// the guide button over them, with nothing drawn in it, and the share
/// button under them.
const VIEW: [f32; 2] = [0.433, 0.22];
const MENU: [f32; 2] = [0.567, 0.22];
const SMALL_RADIUS: f32 = 0.017;
const GUIDE: [f32; 2] = [0.5, 0.1265];
const GUIDE_RADIUS: f32 = 0.034;
const SHARE: [f32; 2] = [0.5, 0.27];
const SHARE_RADIUS: f32 = 0.011;

/// Where a button's callout stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    Top,
}

/// A button's place in the drawing.
pub struct Spot {
    /// The button's name in the settings (`South`, `LeftTrigger`).
    pub button: &'static str,
    pub side: Side,
    /// The leader's path in the controller's units: from the button to the
    /// point where it leaves the controller, `REACH` beside it for a side
    /// column, or above it for the top.
    pub path: &'static [[f32; 2]],
    /// The box of the button's own texture, in the controller's units:
    /// left, top, right, bottom.
    pub part: [f32; 4],
}

/// How far beside the controller, in its units, the side columns' leaders
/// end (`Spot::path`).
pub const REACH: f32 = 0.05;

/// Every button, a column after the other, each column from its top.
pub const SPOTS: [Spot; 16] = [
    Spot {
        button: "LeftTrigger2",
        side: Side::Left,
        path: &[[0.25, 0.02], [-0.05, 0.02]],
        part: [0.205, 0.0, 0.315, 0.08],
    },
    Spot {
        button: "LeftTrigger",
        side: Side::Left,
        path: &[[0.24, 0.056], [-0.05, 0.1]],
        part: [0.13, 0.03, 0.345, 0.16],
    },
    Spot {
        button: "LeftThumb",
        side: Side::Left,
        path: &[[0.2, 0.222], [-0.05, 0.195]],
        part: [0.192, 0.154, 0.328, 0.29],
    },
    Spot {
        button: "DPadUp",
        side: Side::Left,
        path: &[[0.379, 0.331], [-0.05, 0.29]],
        part: [0.351, 0.309, 0.407, 0.365],
    },
    Spot {
        button: "DPadLeft",
        side: Side::Left,
        path: &[[0.34, 0.371], [-0.05, 0.375]],
        part: [0.317, 0.343, 0.373, 0.399],
    },
    Spot {
        button: "DPadDown",
        side: Side::Left,
        path: &[[0.379, 0.411], [-0.05, 0.46]],
        part: [0.351, 0.377, 0.407, 0.433],
    },
    Spot {
        button: "DPadRight",
        side: Side::Left,
        path: &[[0.419, 0.373], [0.412, 0.45], [-0.05, 0.545]],
        part: [0.385, 0.343, 0.441, 0.399],
    },
    Spot {
        button: "RightTrigger2",
        side: Side::Right,
        path: &[[0.75, 0.02], [1.05, 0.02]],
        part: [0.685, 0.0, 0.795, 0.08],
    },
    Spot {
        button: "RightTrigger",
        side: Side::Right,
        path: &[[0.76, 0.056], [1.05, 0.1]],
        part: [0.655, 0.03, 0.87, 0.16],
    },
    Spot {
        button: "North",
        side: Side::Right,
        path: &[[0.7595, 0.1395], [1.05, 0.18]],
        part: [0.703, 0.124, 0.775, 0.196],
    },
    Spot {
        button: "East",
        side: Side::Right,
        path: &[[0.83, 0.222], [1.05, 0.26]],
        part: [0.765, 0.186, 0.837, 0.258],
    },
    Spot {
        button: "West",
        side: Side::Right,
        path: &[[0.706, 0.226], [0.772, 0.2535], [1.05, 0.34]],
        part: [0.641, 0.186, 0.713, 0.258],
    },
    Spot {
        button: "South",
        side: Side::Right,
        path: &[[0.7595, 0.3045], [1.05, 0.42]],
        part: [0.703, 0.248, 0.775, 0.32],
    },
    Spot {
        button: "RightThumb",
        side: Side::Right,
        path: &[[0.682, 0.36], [1.05, 0.5]],
        part: [0.554, 0.292, 0.69, 0.428],
    },
    Spot {
        button: "Select",
        side: Side::Top,
        path: &[[0.433, 0.203], [0.433, -0.05]],
        part: [0.406, 0.193, 0.46, 0.247],
    },
    Spot {
        button: "Start",
        side: Side::Top,
        path: &[[0.567, 0.203], [0.567, -0.05]],
        part: [0.54, 0.193, 0.594, 0.247],
    },
];

/// The spot of the button `name` names, in any case.
pub fn spot(name: &str) -> Option<&'static Spot> {
    SPOTS
        .iter()
        .find(|spot| spot.button.eq_ignore_ascii_case(name))
}

fn mirrored([x, y]: [f32; 2]) -> [f32; 2] {
    [1.0 - x, y]
}

/// The corners of the left half of the body's outline (`OUTLINE`), in
/// order, each curve as straight pieces.
fn outline() -> &'static [[f32; 2]] {
    static CORNERS: std::sync::OnceLock<Vec<[f32; 2]>> = std::sync::OnceLock::new();
    CORNERS.get_or_init(|| {
        let mut corners = vec![OUTLINE_START];
        let mut from = OUTLINE_START;
        for [first, second, to] in OUTLINE {
            for piece in 1..=CURVE_PIECES {
                let t = piece as f32 / CURVE_PIECES as f32;
                let u = 1.0 - t;
                let at = |axis: usize| {
                    u * u * u * from[axis]
                        + 3.0 * u * u * t * first[axis]
                        + 3.0 * u * t * t * second[axis]
                        + t * t * t * to[axis]
                };
                corners.push([at(0), at(1)]);
            }
            from = to;
        }
        corners
    })
}

/// How far `p` is outside the body (negative inside it). The body is the
/// same at both sides, so a point at the right is measured as its mirror
/// at the left.
fn body(p: [f32; 2]) -> f32 {
    let p = if p[0] > 0.5 { mirrored(p) } else { p };
    let corners = outline();
    let mut near = f32::MAX;
    let mut inside = false;
    // A line to the right of `p` leaves the half through its outline, or
    // through the straight edge down the body's middle that closes it.
    let mut crossed = |a: [f32; 2], b: [f32; 2]| {
        if (a[1] > p[1]) != (b[1] > p[1])
            && p[0] < a[0] + (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1])
        {
            inside = !inside;
        }
    };
    for pair in corners.windows(2) {
        near = near.min(to_segment(p, pair[0], pair[1]));
        crossed(pair[0], pair[1]);
    }
    if let (Some(first), Some(last)) = (corners.first(), corners.last()) {
        crossed(*last, *first);
    }
    if inside { -near } else { near }
}

/// Eased from 0 at `share` 0 to 1 at `share` 1.
fn eased(share: f32) -> f32 {
    let share = share.clamp(0.0, 1.0);
    share * share * (3.0 - 2.0 * share)
}

/// How far `p` is outside a bumper (`right`: the right one), where `body`
/// is how far it is outside the body: the body grown by the bumper's
/// thickness there, which follows the shoulder round.
fn bumper(p: [f32; 2], right: bool, body: f32) -> f32 {
    let p = if right { mirrored(p) } else { p };
    let (end, ending) = BUMPER_END;
    let (low, lowering) = BUMPER_LOW;
    if p[0] >= end || p[1] >= low {
        return f32::MAX;
    }
    body - BUMPER_THICK * eased((end - p[0]) / ending) * eased((low - p[1]) / lowering)
}

fn trigger(p: [f32; 2], right: bool) -> f32 {
    let p = if right { mirrored(p) } else { p };
    to_round_rect(p, TRIGGER.0, TRIGGER.1, TRIGGER.2)
}

/// How far `p` is from a circle's line.
fn circle(p: [f32; 2], middle: [f32; 2], radius: f32) -> f32 {
    (length(p[0] - middle[0], p[1] - middle[1]) - radius).abs()
}

/// How far `p` is from the line of a bumper where the body does not hide
/// it, less `half`, the line's half width.
fn bumper_line(p: [f32; 2], right: bool, half: f32, body: f32) -> f32 {
    (bumper(p, right, body).abs() - half).max(-body)
}

/// As `bumper_line`, for a trigger, which its bumper hides too.
fn trigger_line(p: [f32; 2], right: bool, half: f32, body: f32) -> f32 {
    (trigger(p, right).abs() - half).max(-body.min(bumper(p, right, body)))
}

fn stick_line(p: [f32; 2], middle: [f32; 2], half: f32) -> f32 {
    circle(p, middle, STICK_RIM).min(circle(p, middle, STICK_CAP)) - half
}

/// The face buttons: the settings' name, the way from the diamond's middle
/// and the letter.
const FACES: [(&str, [f32; 2], char); 4] = [
    ("North", [0.0, -1.0], 'Y'),
    ("East", [1.0, 0.0], 'B'),
    ("South", [0.0, 1.0], 'A'),
    ("West", [-1.0, 0.0], 'X'),
];

/// Nintendo's letters on the face buttons, in `FACES`' order. They sit
/// across from Xbox's.
const NINTENDO_FACES: [char; 4] = ['X', 'A', 'B', 'Y'];

/// How far `p` is from the line of PlayStation's shape on the face button
/// `at` (`FACES`' order: triangle, circle, cross, square), about `middle`.
fn shape_line(p: [f32; 2], at: usize, [x, y]: [f32; 2]) -> f32 {
    let size = FACE_RADIUS * 0.46;
    let along = |corners: &[[f32; 2]]| {
        (0..corners.len())
            .map(|at| to_segment(p, corners[at], corners[(at + 1) % corners.len()]))
            .fold(f32::MAX, f32::min)
    };
    match at {
        0 => along(&[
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
        _ => along(&[
            [x - size * 0.9, y - size * 0.9],
            [x + size * 0.9, y - size * 0.9],
            [x + size * 0.9, y + size * 0.9],
            [x - size * 0.9, y + size * 0.9],
        ]),
    }
}

/// A face button's line: its circle and the mark the pad `kind` has on
/// it. That is Xbox's letter, Nintendo's letter, or PlayStation's shape.
/// The Steam Deck has Xbox's letters.
fn face_line(p: [f32; 2], at: usize, half: f32, kind: Kind) -> f32 {
    let (_, [dx, dy], letter) = FACES[at];
    let middle = [FACE[0] + dx * FACE_OUT, FACE[1] + dy * FACE_OUT];
    let mut near = circle(p, middle, FACE_RADIUS);
    let letter = match kind {
        Kind::PlayStation | Kind::Ps4 => return near.min(shape_line(p, at, middle)) - half,
        Kind::Nintendo => NINTENDO_FACES[at],
        Kind::Xbox | Kind::Deck | Kind::Steam => letter,
    };
    let tall = FACE_RADIUS * 0.95;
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

/// The D-pad's arms: the settings' name and the way from its middle.
const ARMS: [(&str, [f32; 2]); 4] = [
    ("DPadUp", [0.0, -1.0]),
    ("DPadRight", [1.0, 0.0]),
    ("DPadDown", [0.0, 1.0]),
    ("DPadLeft", [-1.0, 0.0]),
];

/// A D-pad arm lit: a filled box inside the arm.
fn arm_lit(p: [f32; 2], at: usize) -> f32 {
    let (_, [dx, dy]) = ARMS[at];
    let out = (ARM + ARM_HALF) / 2.0 - 0.002;
    let middle = [DPAD[0] + dx * out, DPAD[1] + dy * out];
    let (along, across) = ((ARM - ARM_HALF) / 2.0 - 0.004, ARM_HALF - 0.007);
    let half = if dx == 0.0 {
        [across, along]
    } else {
        [along, across]
    };
    to_round_rect(p, middle, half, 0.004)
}

/// How far `p` is outside the ink of the whole controller, with the face
/// buttons marked as the pad `kind` marks them.
fn whole(p: [f32; 2], kind: Kind) -> f32 {
    let half = HALF_LINE;
    let body = body(p);
    let mut near = body.abs() - half;
    for right in [false, true] {
        near = near
            .min(bumper_line(p, right, half, body))
            .min(trigger_line(p, right, half, body));
    }
    near = near
        .min(stick_line(p, LEFT_STICK, half))
        .min(stick_line(p, RIGHT_STICK, half));
    let cross = to_round_rect(p, DPAD, [ARM_HALF, ARM], 0.012).min(to_round_rect(
        p,
        DPAD,
        [ARM, ARM_HALF],
        0.012,
    ));
    near = near.min(cross.abs() - half);
    // The recess is a finer line, so that the cross stands out in it.
    near = near.min(circle(p, DPAD, RECESS) - half * 0.6);
    for at in 0..FACES.len() {
        near = near.min(face_line(p, at, half, kind));
    }
    for (middle, radius) in [
        (VIEW, SMALL_RADIUS),
        (MENU, SMALL_RADIUS),
        (GUIDE, GUIDE_RADIUS),
        (SHARE, SHARE_RADIUS),
    ] {
        near = near.min(circle(p, middle, radius) - half);
    }
    near
}

/// How far `p` is outside the ink of one button alone, drawn a little
/// heavier than in `whole` so that it covers the line under it.
fn part(button: &str, p: [f32; 2], kind: Kind) -> Option<f32> {
    let half = HALF_LINE * 1.25;
    if let Some(at) = FACES.iter().position(|(name, ..)| *name == button) {
        return Some(face_line(p, at, half, kind));
    }
    if let Some(at) = ARMS.iter().position(|(name, _)| *name == button) {
        return Some(arm_lit(p, at));
    }
    Some(match button {
        "LeftTrigger" => bumper_line(p, false, half, body(p)),
        "RightTrigger" => bumper_line(p, true, half, body(p)),
        "LeftTrigger2" => trigger_line(p, false, half, body(p)),
        "RightTrigger2" => trigger_line(p, true, half, body(p)),
        "LeftThumb" => stick_line(p, LEFT_STICK, half),
        "RightThumb" => stick_line(p, RIGHT_STICK, half),
        "Select" => circle(p, VIEW, SMALL_RADIUS) - half,
        "Start" => circle(p, MENU, SMALL_RADIUS) - half,
        _ => return None,
    })
}

/// How far `p` is outside one button's whole shape, which the lit button
/// is filled with.
fn solid(button: &str, p: [f32; 2]) -> Option<f32> {
    let disc = |middle: [f32; 2], radius: f32| length(p[0] - middle[0], p[1] - middle[1]) - radius;
    if let Some((_, [dx, dy], _)) = FACES.iter().find(|(name, ..)| *name == button) {
        let middle = [FACE[0] + dx * FACE_OUT, FACE[1] + dy * FACE_OUT];
        return Some(disc(middle, FACE_RADIUS));
    }
    if let Some(at) = ARMS.iter().position(|(name, _)| *name == button) {
        return Some(arm_lit(p, at));
    }
    Some(match button {
        "LeftTrigger" | "RightTrigger" => {
            let body = body(p);
            bumper(p, button == "RightTrigger", body).max(-body)
        }
        "LeftTrigger2" | "RightTrigger2" => {
            let (right, body) = (button == "RightTrigger2", body(p));
            trigger(p, right).max(-body.min(bumper(p, right, body)))
        }
        "LeftThumb" => disc(LEFT_STICK, STICK_RIM),
        "RightThumb" => disc(RIGHT_STICK, STICK_RIM),
        "Select" => disc(VIEW, SMALL_RADIUS),
        "Start" => disc(MENU, SMALL_RADIUS),
        _ => return None,
    })
}

/// White pixels over the box `[left, top, right, bottom]` (the
/// controller's units), each as opaque as `outside` says it is inked.
fn inked(bounds: [f32; 4], outside: impl Fn([f32; 2]) -> f32) -> Drawn {
    let [left, top, right, bottom] = bounds;
    let width = ((right - left) * TEXELS).round().max(1.0) as u32;
    let height = ((bottom - top) * TEXELS).round().max(1.0) as u32;
    let mut bytes = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let p = [
                left + (x as f32 + 0.5) / TEXELS,
                top + (y as f32 + 0.5) / TEXELS,
            ];
            let cover = (0.5 - outside(p) * TEXELS).clamp(0.0, 1.0);
            bytes.extend([255, 255, 255, (cover * 255.0).round() as u8]);
        }
    }
    (width, height, bytes)
}

/// A leader's line: a white band across the middle half of its texture,
/// with soft edges.
const BAR_SIZE: (u32, u32) = (4, 32);

/// What a texture's name ends with for a pad other than the Xbox's
/// (`kjkpadline_body-playstation`): each has its own drawing.
fn marked(kind: Kind) -> String {
    match kind {
        Kind::Xbox => String::new(),
        other => format!("{KIND_MARK}{}", other.key()),
    }
}

/// What stands between a texture's name and its pad's kind.
const KIND_MARK: char = '-';

/// The made texture `name` names, if it is one of these.
pub fn made(name: &str, _recoloured: bool) -> Option<Drawn> {
    let name = name.strip_prefix(PREFIX)?;
    let (name, kind) = match name.rsplit_once(KIND_MARK) {
        Some((name, kind)) => (name, Kind::named(kind)?),
        None => (name, Kind::Xbox),
    };
    if let Some(art) = pad_shapes::art(kind) {
        return made_by(&art, name, kind);
    }
    match name {
        BODY => Some(inked([0.0, 0.0, 1.0, HIGH], |p| whole(p, kind))),
        FILL => Some(inked([0.0, 0.0, 1.0, HIGH], body)),
        BAR => {
            let (width, height) = BAR_SIZE;
            let middle = height as f32 / 2.0;
            let bytes = (0..height)
                .flat_map(|y| {
                    let away = (y as f32 + 0.5 - middle).abs() - middle / 2.0;
                    let cover = (0.5 - away).clamp(0.0, 1.0);
                    [255, 255, 255, (cover * 255.0).round() as u8].repeat(width as usize)
                })
                .collect();
            Some((width, height, bytes))
        }
        button => {
            if let Some(button) = button.strip_suffix(SOLID) {
                let spot = spot(button)?;
                return Some(inked(spot.part, |p| {
                    solid(spot.button, p).unwrap_or(f32::MAX)
                }));
            }
            let spot = spot(button)?;
            Some(inked(spot.part, |p| {
                part(spot.button, p, kind).unwrap_or(f32::MAX)
            }))
        }
    }
}

/// A texture of a drawing of `pad_shapes`, as `made` makes the Xbox's.
fn made_by(art: &pad_shapes::Art, name: &str, kind: Kind) -> Option<Drawn> {
    let high = art.high();
    match name {
        BODY => Some(inked([0.0, 0.0, 1.0, high], |p| art.whole(p, kind))),
        FILL => Some(inked([0.0, 0.0, 1.0, high], |p| art.body(p))),
        BAR => made(&format!("{PREFIX}{BAR}"), false),
        button => {
            let spots = art.spots();
            let find = |name: &str| {
                spots
                    .iter()
                    .find(|spot| spot.button.eq_ignore_ascii_case(name))
            };
            if let Some(button) = button.strip_suffix(SOLID) {
                let spot = find(button)?;
                return Some(inked(spot.part, |p| {
                    art.solid(spot.button, p).unwrap_or(f32::MAX)
                }));
            }
            let spot = find(button)?;
            Some(inked(spot.part, |p| {
                art.part(spot.button, p, kind).unwrap_or(f32::MAX)
            }))
        }
    }
}

/// Each button's spot on the drawing of the pad `kind`.
pub fn spots(kind: Kind) -> &'static [Spot] {
    pad_shapes::art(kind).map_or(&SPOTS[..], |art| art.spots())
}

/// The drawing's height for the pad `kind`, in units of its width.
pub fn high(kind: Kind) -> f32 {
    pad_shapes::art(kind).map_or(HIGH, |art| art.high())
}

/// The texture of the inside of the body of the pad `kind`.
pub fn fill_texture(kind: Kind) -> String {
    format!("{PREFIX}{FILL}{}", marked(kind))
}

/// The texture of the whole controller, as the pad `kind` marks it.
pub fn body_texture(kind: Kind) -> String {
    format!("{PREFIX}{BODY}{}", marked(kind))
}

/// The texture of one button alone, as the pad `kind` marks it.
pub fn button_texture(button: &str, kind: Kind) -> String {
    format!("{PREFIX}{}{}", button.to_ascii_lowercase(), marked(kind))
}

/// The texture of one button filled, on the drawing of the pad `kind`.
pub fn solid_texture(button: &str, kind: Kind) -> String {
    format!(
        "{PREFIX}{}{SOLID}{}",
        button.to_ascii_lowercase(),
        marked(kind)
    )
}

/// Words of a callout: what one press of the button does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment {
    pub words: Vec<u8>,
    /// Drawn in the accent colour: the player changed it, and it is not
    /// saved yet.
    pub accent: bool,
    /// Drawn in the presets' colour (`preset_colour`): the preset has it
    /// otherwise than Default does. The accent comes first.
    pub preset: bool,
}

/// A button's callout: what the button does alone, what it does with the
/// chord modifier held, and what it does while the power wheel is open.
/// Each is a line while it fits, and a line a segment where it does not.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Callout {
    pub button: String,
    pub alone: Vec<Segment>,
    pub chorded: Vec<Segment>,
    pub wheel: Vec<Segment>,
    /// What the button does otherwise with a gun equipped ("With guns:
    /// Aim", `key_mapping::WITH_GUNS`), a line each, in the guns' colour
    /// (`gun_colour`): only on a button whose "With guns" binding differs.
    pub gun: Vec<Segment>,
}

impl Callout {
    /// Whether any of its words are in the accent colour.
    pub fn accent(&self) -> bool {
        self.alone
            .iter()
            .chain(&self.chorded)
            .chain(&self.wheel)
            .chain(&self.gun)
            .any(|segment| segment.accent)
    }

    /// Whether any of its words are in the presets' colour.
    pub fn preset(&self) -> bool {
        self.alone
            .iter()
            .chain(&self.chorded)
            .chain(&self.wheel)
            .chain(&self.gun)
            .any(|segment| segment.preset)
    }

    fn segments(&self) -> impl Iterator<Item = &Segment> {
        (self.alone.iter())
            .chain(&self.chorded)
            .chain(&self.wheel)
            .chain(&self.gun)
    }

    /// Whether every one of its rows is in the accent colour: its leader
    /// and its button on the drawing are then too. A callout with one row
    /// changed of several has the colour on that row's words alone.
    pub fn whole_accent(&self) -> bool {
        self.segments().next().is_some() && self.segments().all(|segment| segment.accent)
    }

    /// Whether every one of its rows is coloured, some in the presets'
    /// colour and the rest in the accent: its leader and its button are
    /// then in the presets' colour, where not all in the accent.
    pub fn whole_preset(&self) -> bool {
        !self.whole_accent()
            && self.segments().next().is_some()
            && self
                .segments()
                .all(|segment| segment.accent || segment.preset)
    }
}

/// What a drawing shows: its callouts, the button whose callout is lit
/// (the one with the focus), and whether the whole is dimmed, as it is
/// under a panel that edits a button.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Shown {
    pub callouts: Vec<Callout>,
    pub lit: Option<String>,
    pub dimmed: bool,
    /// The box of a panel the screen draws its own controls in, over the
    /// drawing: left, top, width and height, the height of its heading's
    /// band, and where its notch points to, across and down. The notch
    /// is on the box's side toward a point beside the box, and otherwise
    /// on its top or its bottom, whichever that point is nearer.
    pub panel: Option<[i32; 7]>,
    /// The kind of pad whose marks the face buttons have
    /// (`icons::Kind::key`). Xbox's when it names none.
    pub kind: String,
}

/// What starts the line that names the lit button, and the line that
/// says the drawing is dimmed.
const KIND_LINE: &str = "*kind";
const LIT_LINE: &str = "*lit";
const DIMMED_LINE: &str = "*dimmed";
const PANEL_LINE: &str = "*panel";

/// What a screen gives the component as its words (`ControlState::text`):
/// a callout a line, its fields a tab apart. The first field is the
/// button. Each other field is a segment: a letter and its words, where
/// the letter is `a` for the button alone, `b` for the button with the
/// chord modifier and `c` for the button in the power wheel, and a capital
/// letter is the accent colour, and a `+` before the letter the presets'
/// colour. Before the
/// callouts come a line for the lit button and a line for a dimmed
/// drawing, where there is one.
pub fn written(shown: &Shown) -> Vec<u8> {
    let mut bytes = Vec::new();
    if !shown.kind.is_empty() {
        bytes.extend(format!("{KIND_LINE}\t{}\n", shown.kind).as_bytes());
    }
    if let Some(lit) = &shown.lit {
        bytes.extend(format!("{LIT_LINE}\t{lit}\n").as_bytes());
    }
    if shown.dimmed {
        bytes.extend(format!("{DIMMED_LINE}\n").as_bytes());
    }
    if let Some(panel) = shown.panel {
        let numbers = panel.map(|number| number.to_string()).join("\t");
        bytes.extend(format!("{PANEL_LINE}\t{numbers}\n").as_bytes());
    }
    for callout in &shown.callouts {
        bytes.extend(callout.button.as_bytes());
        let lines = [
            (b'a', &callout.alone),
            (b'b', &callout.chorded),
            (b'c', &callout.wheel),
            (b'd', &callout.gun),
        ];
        for (letter, segments) in lines {
            for segment in segments {
                bytes.push(b'\t');
                if segment.preset {
                    bytes.push(PRESET_MARK);
                }
                bytes.push(if segment.accent {
                    letter.to_ascii_uppercase()
                } else {
                    letter
                });
                bytes.extend(&segment.words);
            }
        }
        bytes.push(b'\n');
    }
    bytes
}

/// What `written` wrote.
pub fn read(bytes: &[u8]) -> Shown {
    let mut shown = Shown::default();
    for line in bytes
        .split(|byte| *byte == b'\n')
        .filter(|line| !line.is_empty())
    {
        let mut fields = line.split(|byte| *byte == b'\t');
        let first = String::from_utf8_lossy(fields.next().unwrap_or(&[])).into_owned();
        if first == LIT_LINE {
            shown.lit = fields
                .next()
                .map(|button| String::from_utf8_lossy(button).into_owned());
            continue;
        }
        if first == KIND_LINE {
            shown.kind = fields
                .next()
                .map(|kind| String::from_utf8_lossy(kind).into_owned())
                .unwrap_or_else(String::new);
            continue;
        }
        if first == DIMMED_LINE {
            shown.dimmed = true;
            continue;
        }
        if first == PANEL_LINE {
            let numbers: Vec<i32> = fields
                .filter_map(|field| std::str::from_utf8(field).ok()?.parse().ok())
                .collect();
            shown.panel = numbers.try_into().ok();
            continue;
        }
        let mut callout = Callout {
            button: first,
            ..Callout::default()
        };
        for field in fields {
            let (preset, field) = match field.split_first() {
                Some((&PRESET_MARK, rest)) => (true, rest),
                _ => (false, field),
            };
            let Some((letter, words)) = field.split_first() else {
                continue;
            };
            let segment = Segment {
                words: words.to_vec(),
                accent: letter.is_ascii_uppercase(),
                preset,
            };
            if letter.eq_ignore_ascii_case(&b'a') {
                callout.alone.push(segment);
            } else if letter.eq_ignore_ascii_case(&b'c') {
                callout.wheel.push(segment);
            } else if letter.eq_ignore_ascii_case(&b'd') {
                callout.gun.push(segment);
            } else {
                callout.chorded.push(segment);
            }
        }
        shown.callouts.push(callout);
    }
    shown
}

/// What marks a segment in the presets' colour where `written` writes it.
const PRESET_MARK: u8 = b'+';

/// What stands between two segments on one line.
pub const BETWEEN: &[u8] = b" / ";
/// The mark in the middle of `BETWEEN`.
const MARK: &[u8] = b"/";

/// The sizes the callouts' words are tried at, of their font's own size,
/// largest first.
const SIZES: [f32; 9] = [1.4, 1.3, 1.2, 1.1, 1.0, 0.9, 0.8, 0.7, 0.6];
/// The share of the control's width the controller has before larger
/// words are worth more than a wider controller.
const FAIR: f32 = 0.4;
/// The widest and the narrowest the controller is drawn, in layout pixels.
const WIDEST: f32 = 460.0;
const NARROWEST: f32 = 120.0;
/// Layout pixels: between a column's leaders leaving the controller and
/// their shelves, a shelf's length, between a shelf and its words, between
/// two callouts of a column, and around the whole drawing.
const FAN: f32 = 18.0;
const SHELF: f32 = 10.0;
/// Between a shelf and its words, and between words side by side
/// (`faults`).
pub const GAP: f32 = 5.0;
const BETWEEN_CALLOUTS: f32 = 5.0;
const EDGE: f32 = 4.0;
/// The room under the top callouts, above the controller.
const UNDER_TOP: f32 = 8.0;
/// A leader's thickness and its dot's radius (layout pixels).
const LEADER: f32 = 1.2;
const DOT: f32 = 2.4;
/// How opaque the plain leaders and the words of a button with the chord
/// modifier are, so that what the button does alone stands out.
const LEADER_ALPHA: f32 = 0.7;
/// How a plain leader (neither lit nor in the accent colour) is coloured:
/// its line, its elbows and the dot at its button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Leaders {
    /// In the controller's colour, a little faint, the dot solid.
    Original,
    /// All in a cool, pale white.
    SoftWhite,
    /// All in the game's words colour, mixed most of the way to white.
    TintedWhite,
    /// All in a mid blue-grey.
    Steel,
}
/// The plain leaders' colouring.
pub const LEADERS: Leaders = Leaders::TintedWhite;
/// `Leaders::SoftWhite`'s colour and opacity.
const SOFT_WHITE: ([f32; 3], f32) = ([0.78, 0.84, 0.88], 0.55);
/// `Leaders::TintedWhite`: how far the words colour is mixed toward white,
/// and the opacity.
const TINTED_WHITE: (f32, f32) = (0.7, 0.55);
/// `Leaders::Steel`'s colour and opacity.
const STEEL: ([f32; 3], f32) = ([0.55, 0.64, 0.72], 0.68);

/// A plain leader's colour and opacity under `LEADERS`, all of it (line,
/// elbows and dot) the one colour; `None` for `Leaders::Original`.
fn plain_leader(words: [f32; 3]) -> Option<([f32; 3], f32)> {
    match LEADERS {
        Leaders::Original => None,
        Leaders::SoftWhite => Some(SOFT_WHITE),
        Leaders::TintedWhite => {
            let (mix, alpha) = TINTED_WHITE;
            Some((words.map(|c| c + (1.0 - c) * mix), alpha))
        }
        Leaders::Steel => Some(STEEL),
    }
}
/// How opaque the wash inside the controller's body is.
const FILL_ALPHA: f32 = 0.07;
/// How much of its usual opacity a dimmed drawing keeps.
const DIMMED: f32 = 0.35;
/// The lit callout: how far the band behind its words reaches past them
/// across and down (layout pixels), and how much thicker its leader and
/// its dot are.
pub const LIT_REACH: [f32; 2] = [5.0, 2.0];
const LIT_THICKER: f32 = 1.8;
/// A panel's box: how opaque the band behind its heading is, and half
/// the width of its notch's square (layout pixels).
const PANEL_BAND: f32 = 0.14;
const NOTCH: f32 = 6.0;
const CHORDED_ALPHA: f32 = 0.72;
/// The colour of what a button does while the power wheel is open, on its
/// callout, its panel's rows and the Bindings list: a muted lavender that
/// is neither game's words (K1's blue, KOTOR 2's green) nor the accent of
/// a changed binding (gold), so the wheel's lines stand apart from a
/// button's other lines at a glance, and no brighter than the lines for
/// the chord modifier ("With LB:").
pub const WHEEL_COLOUR: [f32; 3] = [0.56, 0.49, 0.73];
/// The colour of what a preset binds otherwise than Default does, on a
/// callout, its button and its leader: each game's own, a pale near
/// neighbour of its words colour that is neither gold (the accent, a
/// change not yet saved), the power wheel's lavender nor the leaders'
/// tinted white. KOTOR's blue words shifted toward green (mint), and
/// KOTOR 2's green words shifted toward blue (`TSL_PRESET`, one line to
/// switch among its candidates).
pub const K1_PRESET_COLOUR: [f32; 3] = [0.48, 0.82, 0.70];
/// KOTOR 2's candidates for its presets' colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TslPreset {
    Sky,
    Aqua,
    Ice,
}
/// KOTOR 2's presets' colour.
pub const TSL_PRESET: TslPreset = TslPreset::Sky;

impl TslPreset {
    pub const fn colour(self) -> [f32; 3] {
        match self {
            TslPreset::Sky => [0.52, 0.76, 0.92],
            TslPreset::Aqua => [0.45, 0.82, 0.86],
            TslPreset::Ice => [0.62, 0.80, 0.95],
        }
    }
}

/// The presets' colour beside the words colour `words`: KOTOR 2's where the
/// words are nearer KOTOR 2's colour than KOTOR's, else KOTOR's.
pub fn preset_colour(words: [f32; 3]) -> [f32; 3] {
    preset_colour_with(words, TSL_PRESET)
}

/// `preset_colour`, with `tsl` as KOTOR 2's.
pub fn preset_colour_with(words: [f32; 3], tsl: TslPreset) -> [f32; 3] {
    let away = |from: [f32; 3]| {
        (words.iter().zip(from))
            .map(|(a, b)| (a - b) * (a - b))
            .sum::<f32>()
    };
    if away(crate::paint::Palette::tsl().base) < away(crate::paint::Palette::k1().base) {
        tsl.colour()
    } else {
        K1_PRESET_COLOUR
    }
}

/// The colour of what a button does otherwise with a gun ("With guns:
/// Aim"), on a callout, the switch's "With guns" and the Bindings list's
/// rows with a gun binding apart: each game's own red, warm against its
/// words (K1's blue, KOTOR 2's green), and neither gold (a change not yet
/// saved), the power wheel's lavender, the presets' mint or sky, the
/// leaders' white nor the deep red of a warning or of health running out.
/// One line each switches among the candidates (`K1_GUN`, `TSL_GUN`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum K1Gun {
    /// A warm coral.
    Coral,
    /// Pinker and paler.
    Salmon,
    /// Deeper toward orange.
    Ember,
}
/// KOTOR's guns' colour.
pub const K1_GUN: K1Gun = K1Gun::Coral;

impl K1Gun {
    pub const fn colour(self) -> [f32; 3] {
        match self {
            K1Gun::Coral => [0.93, 0.52, 0.47],
            K1Gun::Salmon => [0.95, 0.60, 0.56],
            K1Gun::Ember => [0.92, 0.47, 0.36],
        }
    }
}

/// KOTOR 2's candidates for its guns' colour (`gun_colour`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TslGun {
    /// A rose, against KOTOR 2's green.
    Rose,
    /// Toward magenta.
    Raspberry,
    /// Toward coral.
    Blush,
}
/// KOTOR 2's guns' colour.
pub const TSL_GUN: TslGun = TslGun::Rose;

impl TslGun {
    pub const fn colour(self) -> [f32; 3] {
        match self {
            TslGun::Rose => [0.91, 0.47, 0.55],
            TslGun::Raspberry => [0.88, 0.44, 0.62],
            TslGun::Blush => [0.94, 0.55, 0.55],
        }
    }
}

/// The guns' colour beside the words colour `words`: KOTOR 2's where the
/// words are nearer KOTOR 2's colour than KOTOR's, else KOTOR's.
pub fn gun_colour(words: [f32; 3]) -> [f32; 3] {
    let away = |from: [f32; 3]| {
        (words.iter().zip(from))
            .map(|(a, b)| (a - b) * (a - b))
            .sum::<f32>()
    };
    if away(crate::paint::Palette::tsl().base) < away(crate::paint::Palette::k1().base) {
        TSL_GUN.colour()
    } else {
        K1_GUN.colour()
    }
}
/// What a callout's line of the power wheel starts with ("In power wheel:
/// Next power"), and the shorter words every such line of a drawing takes
/// where the longer would make the drawing's words smaller (`plan`).
pub const IN_WHEEL: &str = "In power wheel";
pub const IN_WHEEL_SHORT: &str = "In wheel";
/// What a callout's line for what the button does while the seat watches
/// starts with ("While spectating: Follow next", `key_mapping::SPECTATING_WORDS`),
/// and its shorter words (`SHORTHANDS`). Such lines come after the power
/// wheel's in `Callout::wheel`, but in the chord modifier's faint colour
/// rather than the wheel's (`laid`).
pub const SPECTATING: &str = "While spectating";
pub const SPECTATING_SHORT: &str = "Spectating";

/// Whether `segment` is a line for what the button does while the seat
/// watches (`SPECTATING`), its words long or short.
fn spectating(segment: &Segment) -> bool {
    [SPECTATING, SPECTATING_SHORT]
        .iter()
        .any(|start| segment.words.starts_with(start.as_bytes()))
}

/// Some words of a line, where they start across the line.
#[derive(Debug, Clone, PartialEq)]
pub struct Piece {
    pub words: Vec<u8>,
    pub left: f32,
    pub accent: bool,
    /// Drawn in the presets' colour (`preset_colour`), where not in the
    /// accent colour.
    pub preset: bool,
    /// Drawn fainter: words for the chord modifier's layer, or what stands
    /// between two segments.
    pub faint: bool,
    /// Drawn in the power wheel's colour (`WHEEL_COLOUR`): what the button
    /// does while the wheel is open.
    pub wheel: bool,
    /// Drawn in the guns' colour (`gun_colour`): what the button does
    /// otherwise with a gun.
    pub gun: bool,
}

/// The colours a drawing's callouts are drawn in: the lines', the words'
/// and the page's dark fill, which the lit callout's words are in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tones {
    pub line: [f32; 3],
    pub words: [f32; 3],
    pub dark: [f32; 3],
}

/// What colour a piece of a callout's words is, and whether a chip of the
/// page's dark fill stands behind it. On the lit callout's band every
/// piece is dark with no chip, changed or not; nothing draws a chip now,
/// and it stays for a later look.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ink {
    pub colour: [f32; 4],
    pub chip: bool,
}

/// The colours a callout is drawn in: its leader and the dot at the
/// button, its button on the drawing (where it is drawn over, and not
/// lit), and each of its pieces, line by line.
#[derive(Debug, Clone, PartialEq)]
pub struct Inks {
    pub leader: [f32; 4],
    pub dot: [f32; 4],
    pub button: Option<[f32; 4]>,
    pub pieces: Vec<Vec<Ink>>,
}

/// The colours of `label`, lit (with the focus) or not, in a drawing
/// dimmed or not. Each row's words have their own colour: the accent for
/// a change not yet saved, the presets' colour for what differs from
/// Default, else the words' own. The leader, its dot and the button are
/// coloured only where every row is (`Label::accent`, `Label::preset`).
pub fn inks(label: &Label, lit: bool, dimmed: bool, tones: Tones) -> Inks {
    let accent = crate::paint::accent();
    let preset = preset_colour(tones.words);
    let seen = if dimmed && !lit { DIMMED } else { 1.0 };
    let leader = if lit || label.accent {
        rgba(accent, seen)
    } else if label.preset {
        rgba(preset, seen)
    } else if let Some((rgb, alpha)) = plain_leader(tones.words) {
        rgba(rgb, alpha * seen)
    } else {
        rgba(tones.line, LEADER_ALPHA * seen)
    };
    let one_colour = !lit && !label.accent && !label.preset && LEADERS != Leaders::Original;
    let dot = if one_colour {
        leader
    } else {
        rgba([leader[0], leader[1], leader[2]], seen)
    };
    let button = if lit {
        None
    } else if label.accent {
        Some(rgba(accent, seen))
    } else if label.preset {
        Some(rgba(preset, seen))
    } else {
        None
    };
    let pieces = (label.lines.iter())
        .map(|(_, pieces)| {
            pieces
                .iter()
                .map(|piece| {
                    let faint = if piece.faint { CHORDED_ALPHA } else { 1.0 };
                    // On the lit callout's fill every line is dark alike,
                    // changed or not: the fill already says it is the one
                    // chosen, and the drawing's other callouts show what
                    // is changed.
                    if lit {
                        return Ink {
                            colour: rgba(tones.dark, 1.0),
                            chip: false,
                        };
                    }
                    let colour = if piece.accent {
                        rgba(accent, seen)
                    } else if piece.preset {
                        rgba(preset, faint * seen)
                    } else if piece.gun {
                        rgba(gun_colour(tones.words), seen)
                    } else if piece.wheel {
                        rgba(WHEEL_COLOUR, faint * seen)
                    } else {
                        rgba(tones.words, faint * seen)
                    };
                    Ink {
                        colour,
                        chip: false,
                    }
                })
                .collect()
        })
        .collect();
    Inks {
        leader,
        dot,
        button,
        pieces,
    }
}

/// How far a chip behind a lit callout's coloured words reaches past
/// them, across and down.
const CHIP_REACH: [f32; 2] = [3.0, 0.0];

/// A callout as it is drawn.
#[derive(Debug, Clone, PartialEq)]
pub struct Label {
    pub button: &'static str,
    pub side: Side,
    /// Every one of its rows is in the accent colour
    /// (`Callout::whole_accent`): the button and the leader are too.
    pub accent: bool,
    /// Every one of its rows is in the presets' colour or the accent, not
    /// all in the accent (`Callout::whole_preset`): the button and the
    /// leader are in the presets' colour. A callout with some of its rows
    /// plain has its colours on those rows' words alone.
    pub preset: bool,
    /// The box of its words: left, top, width, height.
    pub rect: [f32; 4],
    /// Its lines, each with its top and its pieces.
    pub lines: Vec<(f32, Vec<Piece>)>,
    /// Its leader, from the button to the shelf's end.
    pub leader: Vec<[f32; 2]>,
}

/// Where everything of a drawing goes.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    /// The controller's box.
    pub pad: [f32; 4],
    /// The words' size, of their font's own.
    pub size: f32,
    /// The height of a line of words.
    pub line: f32,
    pub labels: Vec<Label>,
}

/// How words measure at a size (`SIZES`): their width, and a line's height.
pub trait Measure {
    fn width(&mut self, size: f32, words: &[u8]) -> f32;
    fn line(&mut self, size: f32) -> f32;
}

/// A line of a callout before it is placed: its pieces from 0 and its width.
type Laid = (Vec<Piece>, f32);

/// The lines of `segments` no wider than `room`: one line while they fit
/// side by side, else a line each, a segment wider than the room cut short
/// to it (`cut`), and whether they took more than one line.
fn lines_of(
    segments: &[Segment],
    (faint, wheel, gun): (bool, bool, bool),
    room: f32,
    size: f32,
    measure: &mut dyn Measure,
) -> (Vec<Laid>, bool) {
    if segments.is_empty() {
        return (Vec::new(), false);
    }
    // The mark stands alone in the middle of its room, because words drawn
    // lose the spaces they start with.
    let between = measure.width(size, BETWEEN);
    let mark = measure.width(size, MARK);
    let mut pieces = Vec::new();
    let mut left = 0.0;
    for (at, segment) in segments.iter().enumerate() {
        if at > 0 {
            pieces.push(Piece {
                words: MARK.to_vec(),
                left: left + (between - mark) / 2.0,
                accent: false,
                preset: false,
                faint: true,
                wheel,
                gun,
            });
            left += between;
        }
        pieces.push(Piece {
            words: segment.words.clone(),
            left,
            accent: segment.accent,
            preset: segment.preset,
            faint,
            wheel,
            gun,
        });
        left += measure.width(size, &segment.words);
    }
    if left <= room {
        return (vec![(pieces, left)], false);
    }
    // A line each, a segment wider than the room (a mod's long name) cut
    // short to it.
    let laid = segments
        .iter()
        .map(|segment| {
            let (words, wide) = cut(&segment.words, room, size, measure);
            let piece = Piece {
                words,
                left: 0.0,
                accent: segment.accent,
                preset: segment.preset,
                faint,
                wheel,
                gun,
            };
            (vec![piece], wide)
        })
        .collect();
    (laid, true)
}

/// `words` no wider than `room`: as they are where they fit, else cut
/// short between words with `CUT` after them (a mod's long action name; the
/// button's panel has the whole of it), with its width.
fn cut(words: &[u8], room: f32, size: f32, measure: &mut dyn Measure) -> (Vec<u8>, f32) {
    let wide = measure.width(size, words);
    if wide <= room {
        return (words.to_vec(), wide);
    }
    // The game's own words that have a compact form (`compact`) take it
    // before they are cut.
    if let Some(compact) = compact(words) {
        let wide = measure.width(size, &compact);
        if wide <= room {
            return (compact, wide);
        }
    }
    let mut kept: Vec<u8> = Vec::new();
    for word in words
        .split(|byte| *byte == b' ')
        .filter(|word| !word.is_empty())
    {
        let longer = if kept.is_empty() {
            word.to_vec()
        } else {
            [kept.as_slice(), b" ", word].concat()
        };
        if measure.width(size, &[longer.as_slice(), CUT].concat()) > room {
            break;
        }
        kept = longer;
    }
    // A first word wider than the room is cut between letters.
    if kept.is_empty() {
        for byte in words {
            let longer = [kept.as_slice(), &[*byte]].concat();
            if measure.width(size, &[longer.as_slice(), CUT].concat()) > room {
                break;
            }
            kept = longer;
        }
    }
    kept.extend_from_slice(CUT);
    let wide = measure.width(size, &kept);
    (kept, wide)
}

/// The compact form of one of the action bar's second set's lines, for a
/// column too narrow for it (`cut`): a face button's "With LB + RB: Action
/// bar slot 5" as "LB+RB: Slot 5" (one button's, Second set moved there,
/// "With Down: Action bar slot 5" as "Down: Slot 5"), and RB's "With LB, keep held: Action bar
/// 5-8" as "LB, keep held: Bar 5-8". None for any other words.
fn compact(words: &[u8]) -> Option<Vec<u8>> {
    let text = fmt_odyssey::code_page(words);
    let rest = text.strip_prefix(WITH)?;
    if let Some((buttons, slot)) = rest.split_once(SET_SLOT) {
        return Some(fmt_odyssey::code_page_bytes(&format!(
            "{}{SET_SLOT_SHORT}{slot}",
            buttons.replace(" + ", "+")
        )));
    }
    let (button, set) = rest.split_once(KEEP_HELD)?;
    let set = set.strip_prefix("Action ")?;
    let set = format!("{}{}", set[..1].to_uppercase(), &set[1..]);
    Some(fmt_odyssey::code_page_bytes(&format!(
        "{button}{KEEP_HELD}{set}"
    )))
}

/// How RB's line for the second set's chord goes on after its modifier
/// (`pad_presets::KEEP_HELD`).
const KEEP_HELD: &str = ", keep held: ";

/// What stands after words cut short (`cut`).
const CUT: &[u8] = b"...";

/// The widest a column's words are before a segment of them is cut short
/// (`cut`): as wide as the longest words the game's own actions have (the
/// widest of these), so
/// that a mod's long action name is cut rather than narrowing the
/// controller until nothing fits.
const WRAP_AT: &[&[u8]] = &[
    b"In power wheel: Previous interaction",
    b"With LB: Saber style or pistol grip",
    b"With LB, hold (long): Quick load",
    b"While spectating: Follow previous",
];

/// A callout's lines no wider than `room`, and whether any had to wrap.
fn laid(callout: &Callout, room: f32, size: f32, measure: &mut dyn Measure) -> (Vec<Laid>, bool) {
    let (mut lines, wrapped) = lines_of(&callout.alone, (false, false, false), room, size, measure);
    let (more, wrapped_too) = lines_of(&callout.chorded, (true, false, false), room, size, measure);
    lines.extend(more);
    // The wheel's lines in its colour, and then those for what the button
    // does while the seat watches, faint as the chord modifier's.
    let (watching, in_wheel): (Vec<Segment>, Vec<Segment>) =
        callout.wheel.iter().cloned().partition(spectating);
    let (wheel, wrapped_wheel) = lines_of(&in_wheel, (false, true, false), room, size, measure);
    lines.extend(wheel);
    let (watched, wrapped_watching) =
        lines_of(&watching, (true, false, false), room, size, measure);
    lines.extend(watched);
    // A line each: one with a gun is no choice beside the others.
    let mut wrapped_gun = false;
    for segment in &callout.gun {
        let (gun, wrapped) = lines_of(
            std::slice::from_ref(segment),
            (false, false, true),
            room,
            size,
            measure,
        );
        lines.extend(gun);
        wrapped_gun |= wrapped;
    }
    (
        lines,
        wrapped || wrapped_too || wrapped_wheel || wrapped_watching || wrapped_gun,
    )
}

/// The width of the widest single segment of `callouts`, leaving out any
/// wider than `WRAP_AT`, which are cut to it. Two segments stand on one line
/// only while that line is no wider than this, so that a column is as
/// narrow as its longest words and no wider.
fn widest_segment<'a>(
    callouts: impl Iterator<Item = &'a Callout>,
    size: f32,
    measure: &mut dyn Measure,
) -> f32 {
    let segments: Vec<&Segment> = callouts
        .flat_map(|callout| {
            (callout.alone.iter())
                .chain(&callout.chorded)
                .chain(&callout.wheel)
                .chain(&callout.gun)
        })
        .collect();
    let widths: Vec<f32> = (segments.iter())
        .map(|segment| measure.width(size, &segment.words))
        .collect();
    // A gun's line keeps its whole prefix ("With guns, LB: ", `GUN_PREFIX`):
    // it widens the column as far as its action's name, after that, is no
    // longer than the game's own longest words. So the drawing takes
    // smaller words for it, rather than cutting it short. So does a slot of
    // the second set's line ("LB+RB or LB+Down: Slot 7"), whose buttons
    // are the line: cut, it loses the slot's number.
    let gun_names: Vec<Option<f32>> = (segments.iter())
        .map(|segment| {
            let words = segment.words.as_slice();
            let has = |part: &str| (words.windows(part.len())).any(|at| at == part.as_bytes());
            let named =
                words.starts_with(GUN_PREFIX.as_bytes()) || has(SET_SLOT) || has(SET_SLOT_SHORT);
            let after = named.then(|| {
                (words.windows(2))
                    .position(|pair| pair == b": ")
                    .map_or(words, |at| &words[at + 2..])
            })?;
            Some(measure.width(size, after))
        })
        .collect();
    // Words wider than the game's own longest (a mod's long name) are cut
    // to the column's other words, so they never widen it: the longest in
    // the longer words (`SHORTHANDS`) where the drawing has them, else in
    // the shorter.
    let long = (segments.iter()).any(|segment| {
        SHORTHANDS.iter().any(|(longer, _)| {
            segment
                .words
                .windows(longer.len())
                .any(|at| at == longer.as_bytes())
        })
    });
    let most = if long {
        (WRAP_AT.iter())
            .map(|words| measure.width(size, words))
            .fold(0.0, f32::max)
    } else {
        (WRAP_AT.iter())
            .map(|words| measure.width(size, &shorthand(words)))
            .fold(0.0, f32::max)
    };
    let widest = (widths.iter().zip(&gun_names))
        .filter(|(wide, gun_name)| gun_name.unwrap_or(**wide) <= most)
        .map(|(wide, _)| *wide)
        .fold(0.0, f32::max);
    if widest > 0.0 { widest } else { most }
}

/// The tops of a column's callouts, each as near the top it wants
/// (`wanted`) as the others let it, in order, `BETWEEN_CALLOUTS` apart and
/// inside `from` to `to`.
fn stacked(wanted: &[f32], heights: &[f32], (from, to): (f32, f32), between: f32) -> Vec<f32> {
    // Callouts that would overlap move together, as far up as down.
    let mut groups: Vec<(usize, usize, f32)> = Vec::new();
    let tall = |first: usize, last: usize| -> f32 {
        heights[first..=last].iter().sum::<f32>() + between * (last - first) as f32
    };
    let centred = |first: usize, last: usize| -> f32 {
        let mut before = 0.0;
        let mut sum = 0.0;
        for at in first..=last {
            sum += wanted[at] - before;
            before += heights[at] + between;
        }
        sum / (last - first + 1) as f32
    };
    for (at, wants) in wanted.iter().enumerate() {
        groups.push((at, at, *wants));
        while groups.len() > 1 {
            let (first, last, top) = groups[groups.len() - 2];
            let next = groups[groups.len() - 1];
            if top + tall(first, last) + between <= next.2 {
                break;
            }
            groups.pop();
            groups.pop();
            groups.push((first, next.1, centred(first, next.1)));
        }
    }
    let mut tops = vec![0.0; wanted.len()];
    for (first, last, top) in groups {
        let mut top = top;
        for at in first..=last {
            tops[at] = top;
            top += heights[at] + between;
        }
    }
    // Kept inside the room, from the top down and then from the bottom up.
    let mut least = from;
    for at in 0..tops.len() {
        tops[at] = tops[at].max(least);
        least = tops[at] + heights[at] + between;
    }
    let mut most = to;
    for at in (0..tops.len()).rev() {
        tops[at] = tops[at].min(most - heights[at]);
        most = tops[at] - between;
    }
    tops
}

/// Where the controller and each of `callouts` go in `rect`, on the Xbox
/// drawing (`plan_kind`).
pub fn plan(rect: [f32; 4], callouts: &[Callout], measure: &mut dyn Measure) -> Plan {
    plan_kind(rect, callouts, Kind::Xbox, measure)
}

/// One controller's drawing as a plan sees it: its buttons' spots, its
/// height in units of its width, and the widest and narrowest it is drawn
/// (layout pixels): a drawing of another shape than the Xbox's is about
/// as large in area (`WIDEST`, `NARROWEST`).
#[derive(Clone, Copy)]
pub struct Drawing {
    pub spots: &'static [Spot],
    pub high: f32,
    pub widest: f32,
    pub narrowest: f32,
}

impl Drawing {
    pub fn of(kind: Kind) -> Drawing {
        let high = high(kind);
        let scale = (HIGH / high).sqrt();
        Drawing {
            spots: spots(kind),
            high,
            widest: WIDEST * scale,
            narrowest: NARROWEST * scale,
        }
    }
}

/// How a plan stands its controller: in the middle of the control, or as
/// near it as the columns let it be; and the room between two callouts of
/// a column.
#[derive(Clone, Copy, PartialEq)]
struct Stand {
    centred: bool,
    between: f32,
}

const SIDED: Stand = Stand {
    centred: false,
    between: BETWEEN_CALLOUTS,
};
/// The room between two callouts of a column where nothing fits with
/// `BETWEEN_CALLOUTS`, in a small window.
const TIGHT: f32 = 2.0;

/// Where the controller of the kind `kind` and each of `callouts` go in
/// `rect`. Of the sizes of words that fit, the one used is the largest
/// beside a controller of a fair width (`FAIR`), or of the width the
/// control's height allows. Where no size leaves the controller that much,
/// the size used is the one with the best of both: the words' size times
/// the share of the fair width the controller has.
///
/// The callouts' longer words (`SHORTHANDS`: "In power wheel", "Previous
/// interaction") stand where they fit at the size the drawing has with the
/// shorter ones, or at a size no smaller than `LONG_SMALLER` of it, with
/// the controller still at least `LONG_KEEPS` as wide. Elsewhere every
/// callout of the drawing takes the shorter words, so that the two never
/// stand on one drawing.
///
/// With its words' size chosen, the controller stands in the middle of the
/// control where it keeps `CENTRED_KEEPS` of its width there, and the
/// columns' callouts stand further apart (`ROOMY`) where the height has
/// room for it.
///
/// Where words then still run into another callout's, or a leader runs
/// through them (`faults`: the top callouts' lines in a small window), the
/// shorter words are tried at each smaller size (`CLEAR_SIZES` past the
/// smallest of `SIZES`), the largest that leaves
/// every callout clear used; with none, the plan stays as it was.
pub fn plan_kind(
    rect: [f32; 4],
    callouts: &[Callout],
    kind: Kind,
    measure: &mut dyn Measure,
) -> Plan {
    let plan = plan_words(rect, callouts, kind, measure);
    if faults(&plan, rect).is_ok() {
        return plan;
    }
    // Words that run into another callout's, or a leader through them (the
    // top callouts', many lines long, in a small window): the shorter words
    // at smaller sizes, the largest first that leaves every callout clear.
    // The shortest words (`TIGHTEST`) are tried at the plan's own size
    // first, and after the shorter ones at each smaller size.
    let drawing = Drawing::of(kind);
    let short = shortened(callouts);
    let tightest = tightened(&short);
    let sizes = SIZES.iter().chain(&CLEAR_SIZES).copied();
    let tries = std::iter::once((plan.size, &tightest)).chain(
        sizes
            .filter(|size| *size < plan.size - 0.001)
            .flat_map(|size| [(size, &short), (size, &tightest)]),
    );
    for (size, words) in tries {
        if let Some((tried, true, _)) = planned(rect, words, &drawing, (size, SIDED), measure) {
            let (tried, _) = finished(rect, words, &drawing, tried, measure);
            if faults(&tried, rect).is_ok() {
                return tried;
            }
        }
    }
    plan
}

/// The callouts' shortest words, in place of their shorter ones
/// (`SHORTHANDS`) only where those still run into another callout's
/// (`plan_kind`): "Action bar setup" is "Action setup" where the drawing
/// shortens its words, and "Bar setup" where even that does not fit.
pub const TIGHTEST: [(&str, &str); 1] = [("Action setup", "Bar setup")];

/// `callouts`, with their shorter words, with their shortest
/// (`TIGHTEST`).
pub fn tightened(callouts: &[Callout]) -> Vec<Callout> {
    let tight = |segments: &[Segment]| -> Vec<Segment> {
        (segments.iter())
            .map(|segment| {
                let mut text = String::from_utf8_lossy(&segment.words).into_owned();
                for (shorter, shortest) in TIGHTEST {
                    text = text.replace(shorter, shortest);
                }
                Segment {
                    words: text.into_bytes(),
                    accent: segment.accent,
                    preset: segment.preset,
                }
            })
            .collect()
    };
    (callouts.iter())
        .map(|callout| Callout {
            button: callout.button.clone(),
            alone: tight(&callout.alone),
            chorded: tight(&callout.chorded),
            wheel: tight(&callout.wheel),
            gun: tight(&callout.gun),
        })
        .collect()
}

/// Sizes smaller than any of `SIZES`, tried only where the smallest of
/// those leaves words running into each other (`plan_kind`): the two
/// smallest for Default at 800x600, whose callouts have the second set's
/// and the wheel's shoulder lines under a description of four lines.
const CLEAR_SIZES: [f32; 4] = [0.55, 0.5, 0.45, 0.4];

/// `plan_kind`'s plan by the words' size and room alone, before it looks
/// for words that run into each other (`faults`).
fn plan_words(rect: [f32; 4], callouts: &[Callout], kind: Kind, measure: &mut dyn Measure) -> Plan {
    let drawing = Drawing::of(kind);
    let short_callouts = shortened(callouts);
    let (short, fits) = plan_sized(rect, &short_callouts, &drawing, measure);
    if short_callouts == callouts || !fits {
        return finished(rect, &short_callouts, &drawing, short, measure).0;
    }
    // The sizes from the shorter words' down to `LONG_SMALLER` of it, the
    // largest first. The longer words are kept where the controller still
    // stands in the middle with them.
    let mut sizes: Vec<f32> = (SIZES.iter().copied())
        .filter(|size| *size <= short.size + 0.001 && *size >= short.size * LONG_SMALLER - 0.001)
        .collect();
    sizes.sort_by(|a, b| b.total_cmp(a));
    let mut sided = None;
    for size in sizes {
        if let Some((long, true, _)) = planned(rect, callouts, &drawing, (size, SIDED), measure)
            && long.pad[2] >= short.pad[2] * LONG_KEEPS
        {
            let (long, centred) = finished(rect, callouts, &drawing, long, measure);
            if centred {
                return long;
            }
            sided.get_or_insert(long);
        }
    }
    let (short, centred) = finished(rect, &short_callouts, &drawing, short, measure);
    match sided {
        Some(long) if !centred => long,
        _ => short,
    }
}

/// The share of its width the controller keeps when it stands in the
/// middle of the control (`plan_kind`).
const CENTRED_KEEPS: f32 = 0.85;
/// How much smaller the words may be to stand the controller in the
/// middle (`finished`).
const CENTRED_SMALLER: f32 = 0.8;
/// The room between two callouts of a column where the height has it.
const ROOMY: [f32; 3] = [12.0, 9.0, 7.0];

/// `plan` stood in the middle and spaced out, where it can be, at its
/// words' size, and whether it stands in the middle.
fn finished(
    rect: [f32; 4],
    callouts: &[Callout],
    drawing: &Drawing,
    plan: Plan,
    measure: &mut dyn Measure,
) -> (Plan, bool) {
    if plan.labels.is_empty() && callouts.is_empty() {
        // The bare drawing of an empty slot: as the others stand.
        return planned(
            rect,
            callouts,
            drawing,
            (
                plan.size,
                Stand {
                    centred: true,
                    between: BETWEEN_CALLOUTS,
                },
            ),
            measure,
        )
        .map_or((plan, false), |(plan, ..)| (plan, true));
    }
    let keeps = plan.pad[2] * CENTRED_KEEPS;
    // In the middle at the words' size, else with words a little smaller,
    // which leave the controller more room there; else at the side.
    let smaller = (SIZES.iter().copied())
        .filter(|size| *size < plan.size - 0.001 && *size >= plan.size * CENTRED_SMALLER - 0.001);
    let tries = std::iter::once((plan.size, true))
        .chain(smaller.map(|size| (size, true)))
        .chain([(plan.size, false)]);
    for (size, centred) in tries {
        for between in ROOMY.into_iter().chain([BETWEEN_CALLOUTS, TIGHT]) {
            let stand = Stand { centred, between };
            if let Some((tried, true, _)) = planned(rect, callouts, drawing, (size, stand), measure)
                && tried.pad[2] >= keeps - 0.01
            {
                return (tried, centred);
            }
        }
    }
    // Nothing better fits: as planned.
    (plan, false)
}

/// Whether a top callout's words stand left of its button: where its path
/// turns, the way it turns, else the way to the nearer edge.
fn top_leftward(spot: &Spot) -> bool {
    let first = spot.path[0][0];
    let last = spot.path[spot.path.len() - 1][0];
    if (last - first).abs() > 0.001 {
        last < first
    } else {
        first < 0.5
    }
}

/// The share of its width the controller keeps when the callouts take
/// their longer words (`plan_kind`).
const LONG_KEEPS: f32 = 0.7;
/// How much smaller than with the shorter words the drawing's words may be
/// with the longer ones (`plan_kind`).
const LONG_SMALLER: f32 = 0.8;

/// The callouts' shorter words, each in place of its longer words wherever
/// a callout has them, all at once on a drawing (`plan_kind`). The
/// button's panel always has the longer.
pub const SHORTHANDS: [(&str, &str); 15] = [
    (IN_WHEEL, IN_WHEEL_SHORT),
    // The top callouts (Select's, Menu's), whose lines run into the
    // bumpers' in a small window (800x600) at their whole length.
    ("Action bar setup", "Action setup"),
    ("Switch combat mode", "Combat mode"),
    ("Quick save", "Save"),
    ("Quick load", "Load"),
    (SPECTATING, SPECTATING_SHORT),
    ("Previous interaction", "Prev. interaction"),
    ("Throw, kata or feat", "Throw/kata/feat"),
    ("Alt attack or Aim", "Alt attack/Aim"),
    ("Low ready or holster", "Lower/holster"),
    ("Saber style or pistol grip", "Style/grip"),
    // The D-pad's buttons, as its panel and the game's sentences name them
    // ("With LB + D-pad down: Action bar slot 5" as "LB+Down: Slot 5").
    ("D-pad up", "Up"),
    ("D-pad down", "Down"),
    ("D-pad left", "Left"),
    ("D-pad right", "Right"),
];

/// A face button's slot of the action bar's second set, "With LB + RB:
/// Action bar slot 5" (`pad_presets::set_lines`), which shortens to
/// "LB+RB: Slot 5".
const SET_SLOT: &str = ": Action bar slot ";
const SET_SLOT_SHORT: &str = ": Slot ";
/// A chord's hold, "With LB, hold: ...", which shortens to "LB hold: ...".
const WITH: &str = "With ";
const COMMA_HOLD: &str = ", hold: ";
const SHORT_HOLD: &str = " hold: ";
/// A chord's long hold (`key_mapping::LONG_HOLD`), "With LB, hold (long):
/// ...", which shortens to "LB long hold: ...".
const COMMA_LONG_HOLD: &str = ", hold (long): ";
const SHORT_LONG_HOLD: &str = " long hold: ";

/// How a callout's line for a gun's binding starts ("With guns:", "With
/// guns, LB hold:", `pad_presets::gun_line`). Such a line keeps its whole
/// prefix wherever it is drawn: a small window takes smaller words
/// (`CLEAR_SIZES`) rather than a shorter prefix.
pub const GUN_PREFIX: &str = "With guns";

/// `words` with their shorter words (`SHORTHANDS`, and a chord's hold).
fn shorthand(words: &[u8]) -> Vec<u8> {
    // In the game's code page, so that a letter past ASCII stays as it is.
    let mut text = fmt_odyssey::code_page(words);
    for (long, short) in SHORTHANDS {
        text = text.replace(long, short);
    }
    // A slot of the second set: "With LB + RB: Action bar slot 5" as
    // "LB+RB: Slot 5", and on one button ("With Down: Action bar slot 5",
    // Second set moved there) as "Down: Slot 5".
    if let Some(rest) = text.strip_prefix(WITH)
        && let Some((buttons, slot)) = rest.split_once(SET_SLOT)
    {
        text = format!("{}{SET_SLOT_SHORT}{slot}", buttons.replace(" + ", "+"));
    }
    if !text.starts_with(GUN_PREFIX)
        && let Some(rest) = text.strip_prefix(WITH)
        && let Some((button, action)) = rest.split_once(COMMA_HOLD)
        && !button.contains(' ')
    {
        text = format!("{button}{SHORT_HOLD}{action}");
    } else if !text.starts_with(GUN_PREFIX)
        && let Some(rest) = text.strip_prefix(WITH)
        && let Some((button, action)) = rest.split_once(COMMA_LONG_HOLD)
        && !button.contains(' ')
    {
        text = format!("{button}{SHORT_LONG_HOLD}{action}");
    }
    let shorter = fmt_odyssey::code_page_bytes(&text);
    if shorter == words {
        words.to_vec()
    } else {
        shorter
    }
}

/// `callouts` with their shorter words (`SHORTHANDS`).
pub fn shortened(callouts: &[Callout]) -> Vec<Callout> {
    let short = |segments: &[Segment]| {
        segments
            .iter()
            .map(|segment| Segment {
                words: shorthand(&segment.words),
                accent: segment.accent,
                preset: segment.preset,
            })
            .collect()
    };
    callouts
        .iter()
        .map(|callout| Callout {
            button: callout.button.clone(),
            alone: short(&callout.alone),
            chorded: short(&callout.chorded),
            wheel: short(&callout.wheel),
            gun: short(&callout.gun),
        })
        .collect()
}

/// `plan` with the words as they are, and whether they fit.
fn plan_sized(
    rect: [f32; 4],
    callouts: &[Callout],
    drawing: &Drawing,
    measure: &mut dyn Measure,
) -> (Plan, bool) {
    let fair = (rect[2] * FAIR).min(drawing.widest);
    let mut best: Option<(Plan, f32)> = None;
    let mut fallback = None;
    // The callouts closer together only where nothing fits without.
    let tight = Stand {
        centred: false,
        between: TIGHT,
    };
    let tries = (SIZES.iter())
        .map(|size| (*size, SIDED))
        .chain(SIZES.iter().map(|size| (*size, tight)));
    for (size, stand) in tries {
        if stand.between < SIDED.between && best.is_some() {
            break;
        }
        let Some((plan, fits, full)) = planned(rect, callouts, drawing, (size, stand), measure)
        else {
            continue;
        };
        if !fits {
            // The smallest words come nearest to fitting.
            fallback = Some(plan);
            continue;
        }
        let share = if full {
            1.0
        } else {
            (plan.pad[2] / fair).min(1.0)
        };
        let worth = share * size;
        if best.as_ref().is_none_or(|(_, most)| worth > *most + 0.001) {
            best = Some((plan, worth));
        }
    }
    match best {
        Some((plan, _)) => (plan, true),
        None => (
            fallback.unwrap_or(Plan {
                pad: rect,
                size: 1.0,
                line: 0.0,
                labels: Vec::new(),
            }),
            false,
        ),
    }
}

/// The plan at one size of words: the controller as wide as the words'
/// columns and the control's height leave it. With it, whether everything
/// fits the control, and whether the controller is as wide as the height
/// or the drawing's widest lets it be. None when the controller would be
/// too narrow to read.
fn planned(
    rect: [f32; 4],
    callouts: &[Callout],
    drawing: &Drawing,
    (size, stand): (f32, Stand),
    measure: &mut dyn Measure,
) -> Option<(Plan, bool, bool)> {
    let [x, y, w, h] = rect;
    let line = measure.line(size);
    let on = |side: Side| {
        drawing
            .spots
            .iter()
            .filter(move |spot| spot.side == side)
            .filter_map(|spot| {
                let callout = callouts
                    .iter()
                    .find(|callout| callout.button.eq_ignore_ascii_case(spot.button))?;
                Some((spot, callout))
            })
    };
    let widest_of = |lines: &[Laid]| lines.iter().map(|(_, wide)| *wide).fold(0.0, f32::max);
    // The top callouts, each as narrow as its own longest words.
    let top: Vec<(&Spot, &Callout, Vec<Laid>)> = on(Side::Top)
        .map(|(spot, callout)| {
            let widest = widest_segment(std::iter::once(callout), size, measure);
            let (lines, _) = laid(callout, widest, size, measure);
            (spot, callout, lines)
        })
        .collect();
    let band = top
        .iter()
        .map(|(.., lines)| lines.len() as f32 * line)
        .fold(0.0, f32::max);
    let over = if band > 0.0 { band + UNDER_TOP } else { 0.0 };
    // Each side's callouts, their lines, the height they need and their
    // width: a column is as narrow as its longest words.
    let mut columns = Vec::new();
    for side in [Side::Left, Side::Right] {
        let widest = widest_segment(on(side).map(|(_, callout)| callout), size, measure);
        let column: Vec<(&Spot, &Callout, Vec<Laid>)> = on(side)
            .map(|(spot, callout)| {
                let (lines, _) = laid(callout, widest, size, measure);
                (spot, callout, lines)
            })
            .collect();
        let heights: Vec<f32> = column
            .iter()
            .map(|(.., lines)| lines.len() as f32 * line)
            .collect();
        let needed: f32 =
            heights.iter().sum::<f32>() + stand.between * heights.len().saturating_sub(1) as f32;
        let across = column
            .iter()
            .map(|(.., lines)| widest_of(lines))
            .fold(0.0, f32::max);
        columns.push((side, column, heights, needed, across));
    }
    let (left_words, right_words) = (columns[0].4, columns[1].4);
    // What stands between a column's words and the controller, and at
    // the control's edge.
    let beside = FAN + SHELF + GAP + EDGE;
    // In the middle, the wider column's room is on both sides.
    let (left_room, right_room) = if stand.centred {
        let wider = left_words.max(right_words);
        (wider, wider)
    } else {
        (left_words, right_words)
    };
    let by_width = (w - left_room - right_room - 2.0 * beside) / (1.0 + 2.0 * REACH);
    let by_height = ((h - 2.0 * EDGE - over) / drawing.high).min(drawing.widest);
    let wide = by_width.min(by_height);
    if wide < drawing.narrowest {
        return None;
    }
    let full = wide >= by_height - 0.5;
    // The controller is in the middle of the control where the columns
    // let it be, else as near the middle as they do.
    let least = x + left_words + beside + REACH * wide;
    let most = x + w - right_words - beside - REACH * wide - wide;
    let left = (x + (w - wide) / 2.0).min(most).max(least);
    // The columns have the control's whole height. The top callouts and
    // the controller under them are one group, in the middle of the
    // height the columns take.
    let group = over + wide * drawing.high;
    let block = columns
        .iter()
        .map(|(.., needed, _)| *needed)
        .fold(group, f32::max);
    let mut fits = block <= h - 2.0 * EDGE + 0.5;
    let block_top = y + ((h - block) / 2.0).max(EDGE);
    let band_top = block_top + (block - group) / 2.0;
    let pad_top = band_top + over;
    let at = |[u, v]: [f32; 2]| [left + u * wide, pad_top + v * wide];
    let mut labels = Vec::new();
    for (spot, callout, lines) in top {
        let leftward = top_leftward(spot);
        let [across, _] = at(spot.path[0]);
        let shelf = band_top + line / 2.0;
        let end = if leftward {
            across - SHELF
        } else {
            across + SHELF
        };
        let widest = widest_of(&lines);
        let words_left = if leftward {
            end - GAP - widest
        } else {
            end + GAP
        };
        labels.push(Label {
            button: spot.button,
            side: Side::Top,
            accent: callout.whole_accent(),
            preset: callout.whole_preset(),
            rect: [words_left, band_top, widest, lines.len() as f32 * line],
            lines: placed(lines, words_left, widest, band_top, line, leftward),
            leader: vec![at(spot.path[0]), [across, shelf], [end, shelf]],
        });
    }
    for (side, column, heights, ..) in columns {
        let leftward = side == Side::Left;
        let ends: Vec<[f32; 2]> = column
            .iter()
            .map(|(spot, ..)| at(spot.path[spot.path.len() - 1]))
            .collect();
        let wanted: Vec<f32> = ends.iter().map(|end| end[1] - line / 2.0).collect();
        let tops = stacked(
            &wanted,
            &heights,
            (block_top, block_top + block),
            stand.between,
        );
        for (((spot, callout, lines), end), top) in column.into_iter().zip(ends).zip(tops) {
            let shelf = top + line / 2.0;
            let turn = if leftward { end[0] - FAN } else { end[0] + FAN };
            let shelf_end = if leftward { turn - SHELF } else { turn + SHELF };
            let widest = widest_of(&lines);
            let words_left = if leftward {
                shelf_end - GAP - widest
            } else {
                shelf_end + GAP
            };
            let mut leader: Vec<[f32; 2]> = spot.path.iter().map(|point| at(*point)).collect();
            leader.push([turn, shelf]);
            leader.push([shelf_end, shelf]);
            labels.push(Label {
                button: spot.button,
                side,
                accent: callout.whole_accent(),
                preset: callout.whole_preset(),
                rect: [words_left, top, widest, lines.len() as f32 * line],
                lines: placed(lines, words_left, widest, top, line, leftward),
                leader,
            });
        }
    }
    let plan = Plan {
        pad: [left, pad_top, wide, wide * drawing.high],
        size,
        line,
        labels,
    };
    // A top callout's words may reach over a column's, which the columns'
    // room does not count.
    fits &= faults(&plan, rect).is_ok();
    Some((plan, fits, full))
}

/// `lines` placed from `top` down in a box `widest` wide at `left`: at its
/// right edge when the words end at their shelf (`ending`), else at its
/// left edge.
fn placed(
    lines: Vec<Laid>,
    left: f32,
    widest: f32,
    top: f32,
    line: f32,
    ending: bool,
) -> Vec<(f32, Vec<Piece>)> {
    lines
        .into_iter()
        .enumerate()
        .map(|(row, (pieces, wide))| {
            let start = if ending { left + widest - wide } else { left };
            let pieces = pieces
                .into_iter()
                .map(|piece| Piece {
                    left: start + piece.left,
                    ..piece
                })
                .collect();
            (top + row as f32 * line, pieces)
        })
        .collect()
}

/// The painter's fonts as a `Measure`.
struct Fonts<'p, 'a> {
    painter: &'p mut Painter<'a>,
    font: &'p str,
}

impl Measure for Fonts<'_, '_> {
    fn width(&mut self, size: f32, words: &[u8]) -> f32 {
        self.painter
            .font_at(self.font, size)
            .map_or(0.0, |(_, font)| font.measure(words))
    }

    fn line(&mut self, size: f32) -> f32 {
        self.painter
            .font_at(self.font, size)
            .map_or(16.0, |(_, font)| font.line_height().max(1.0))
    }
}

/// The font of the callouts' words where the layout names none.
const FONT: &str = "dialogfont16x16";

/// A source's fonts as a `Measure`, for a screen that plans the drawing
/// outside a paint (`plan_of`).
struct Sheets<'t> {
    textures: &'t mut dyn crate::draw::Textures,
    source: Source,
    font: &'t str,
}

impl Measure for Sheets<'_> {
    fn width(&mut self, size: f32, words: &[u8]) -> f32 {
        crate::paint::font_at(&mut *self.textures, self.source, self.font, size)
            .map_or(0.0, |(_, font)| font.measure(words))
    }

    fn line(&mut self, size: f32) -> f32 {
        crate::paint::font_at(&mut *self.textures, self.source, self.font, size)
            .map_or(16.0, |(_, font)| font.line_height().max(1.0))
    }
}

/// The plan the component paints `callouts` by in `control`, for a screen
/// that puts controls of its own over the callouts' words.
pub fn plan_of(
    control: &Control,
    (callouts, kind): (&[Callout], Kind),
    textures: &mut dyn crate::draw::Textures,
    source: Source,
) -> Plan {
    let font = control
        .component
        .as_deref()
        .and_then(|component| component.option("font"))
        .unwrap_or(FONT)
        .to_string();
    plan_kind(
        rect_of(control),
        callouts,
        kind,
        &mut Sheets {
            textures,
            source,
            font: &font,
        },
    )
}

/// A line from `a` to `b`, `thick` across, drawn with the bar's texture.
fn stroke(bar: TextureId, a: [f32; 2], b: [f32; 2], thick: f32, colour: [f32; 4]) -> Quad {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let long = length(dx, dy);
    let middle = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
    Quad {
        spin: dy.atan2(dx),
        ..Quad::image(
            [middle[0] - long / 2.0, middle[1] - thick, long, thick * 2.0],
            bar,
            colour,
        )
    }
}

impl Component for PadDiagram {
    fn name(&self) -> &'static str {
        "pad_diagram"
    }

    fn options(&self) -> &'static [Opt] {
        &[Opt {
            name: "font",
            sets: "the font of the callouts' words, as a font token or the name of KOTOR's font resource; `font.body` by default",
            read: |value, tokens| {
                let name = value.as_str().ok_or("a font is a token or a font's name")?;
                tokens.font(name)
            },
        }]
    }

    fn paint(
        &self,
        control: &Control,
        placed: &Placed,
        state: &ControlState,
        painter: &mut Painter,
        out: &mut DrawList,
    ) {
        let Shown {
            callouts,
            lit,
            dimmed,
            panel,
            kind,
        } = read(state.text.as_deref().unwrap_or(&[]));
        let kind = Kind::named(&kind).unwrap_or(Kind::Xbox);
        let font = placed.option("font").unwrap_or(FONT).to_string();
        let drawn = spots(kind);
        let plan = plan_kind(
            rect_of(control),
            &callouts,
            kind,
            &mut Fonts {
                painter: &mut *painter,
                font: &font,
            },
        );
        let line_colour = painter.interface_colour();
        let words_colour = painter.palette.base;
        // The lit callout is in the accent colour, with its words dark on
        // a band of it.
        let lit_colour = crate::paint::accent();
        let dark = painter.palette.panel;
        let tones = Tones {
            line: line_colour,
            words: words_colour,
            dark,
        };
        // A dimmed drawing keeps a share of every opacity.
        let seen = if dimmed { DIMMED } else { 1.0 };
        let is_lit = |label: &Label| {
            lit.as_deref()
                .is_some_and(|lit| lit.eq_ignore_ascii_case(label.button))
        };
        let inked: Vec<Inks> = (plan.labels.iter())
            .map(|label| inks(label, is_lit(label), dimmed, tones))
            .collect();
        // The body is a shade lighter than the page, so that the controller
        // stands on it as one thing.
        if let Some(fill) = painter
            .textures
            .texture(Source::Campaign, &fill_texture(kind))
        {
            out.quads.push(Quad::image(
                plan.pad,
                fill,
                rgba(line_colour, FILL_ALPHA * seen),
            ));
        }
        if let Some(body) = painter
            .textures
            .texture(Source::Campaign, &body_texture(kind))
        {
            out.quads
                .push(Quad::image(plan.pad, body, rgba(line_colour, seen)));
        }
        let [left, top, wide, _] = plan.pad;
        // A button whose callout's rows all have a change not yet saved is
        // drawn over the controller in the accent colour, and one whose
        // rows the preset all binds otherwise than Default in the presets'
        // colour (`inks`). The lit one is filled with the accent, with its
        // own lines dark on the fill.
        for (label, ink) in plan.labels.iter().zip(&inked) {
            let lit = is_lit(label);
            if !lit && ink.button.is_none() {
                continue;
            }
            let Some(spot) = drawn
                .iter()
                .find(|spot| spot.button.eq_ignore_ascii_case(label.button))
            else {
                continue;
            };
            let [l, t, r, b] = spot.part;
            let rect = [
                left + l * wide,
                top + t * wide,
                (r - l) * wide,
                (b - t) * wide,
            ];
            let mut draw = |name: String, colour: [f32; 4]| {
                if let Some(id) = painter.textures.texture(Source::Campaign, &name) {
                    out.quads.push(Quad::image(rect, id, colour));
                }
            };
            if lit {
                draw(solid_texture(spot.button, kind), rgba(lit_colour, 1.0));
                draw(button_texture(spot.button, kind), rgba(dark, 1.0));
            } else if let Some(colour) = ink.button {
                draw(button_texture(spot.button, kind), colour);
            }
        }
        let bar = painter
            .textures
            .texture(Source::Campaign, &format!("{PREFIX}{BAR}"));
        let disc = painter
            .textures
            .texture(Source::Campaign, crate::icons::DISC);
        for (label, ink) in plan.labels.iter().zip(&inked) {
            let lit = is_lit(label);
            let thicker = if lit { LIT_THICKER } else { 1.0 };
            if lit {
                let [l, t, w, h] = label.rect;
                let [across, down] = LIT_REACH;
                out.quads.push(Quad::solid(
                    [l - across, t - down, w + 2.0 * across, h + 2.0 * down],
                    rgba(lit_colour, 1.0),
                ));
            }
            if let Some(bar) = bar {
                for pair in label.leader.windows(2) {
                    if length(pair[1][0] - pair[0][0], pair[1][1] - pair[0][1]) > 0.01 {
                        out.quads
                            .push(stroke(bar, pair[0], pair[1], LEADER * thicker, ink.leader));
                    }
                }
            }
            if let (Some(disc), Some(at)) = (disc, label.leader.first()) {
                let radius = DOT * thicker;
                out.quads.push(Quad::image(
                    [at[0] - radius, at[1] - radius, radius * 2.0, radius * 2.0],
                    disc,
                    ink.dot,
                ));
            }
        }
        for (label, ink) in plan.labels.iter().zip(&inked) {
            for ((top, pieces), inks) in label.lines.iter().zip(&ink.pieces) {
                for (piece, ink) in pieces.iter().zip(inks) {
                    if ink.chip {
                        let wide = Fonts {
                            painter: &mut *painter,
                            font: &font,
                        }
                        .width(plan.size, &piece.words);
                        let [across, down] = CHIP_REACH;
                        out.quads.push(Quad::solid(
                            [
                                piece.left - across,
                                *top - down,
                                wide + 2.0 * across,
                                plan.line + 2.0 * down,
                            ],
                            rgba(dark, 1.0),
                        ));
                    }
                    // Room to spare at the right, so that no rounding of
                    // the words' width wraps them.
                    let rect = [piece.left, *top, 4096.0, plan.line];
                    painter.text_sized(
                        (&font, plan.size),
                        &piece.words,
                        rect,
                        align::LEFT | align::TOP,
                        ink.colour,
                        out,
                    );
                }
            }
        }
        // The panel's box, under the frame the screen draws round it: the
        // page's dark fill, a lighter band behind its heading, and a notch
        // from its edge toward the callout it is for.
        if let Some([l, t, w, h, band, to_x, to_y]) =
            panel.map(|panel| panel.map(|number| number as f32))
        {
            // The notch is on the box's side edge toward a point beside the
            // box, and on its top or bottom edge toward any other.
            let [across, down] = if to_x < l || to_x > l + w {
                [
                    if to_x < l { l } else { l + w },
                    to_y.clamp(t + 2.0 * NOTCH, t + h - 2.0 * NOTCH),
                ]
            } else {
                let above = (to_y - t).abs() < (to_y - (t + h)).abs();
                [
                    to_x.clamp(l + 2.0 * NOTCH, l + w - 2.0 * NOTCH),
                    if above { t } else { t + h },
                ]
            };
            // A square turned on its corner, half of it under the box.
            out.quads.push(Quad {
                spin: std::f32::consts::FRAC_PI_4,
                ..Quad::solid(
                    [across - NOTCH, down - NOTCH, 2.0 * NOTCH, 2.0 * NOTCH],
                    rgba(line_colour, 1.0),
                )
            });
            out.quads.push(Quad::solid([l, t, w, h], rgba(dark, 1.0)));
            out.quads
                .push(Quad::solid([l, t, w, band], rgba(line_colour, PANEL_BAND)));
        }
    }
}

/// Whether the segments `a`â`b` and `c`â`d` cross or touch.
pub fn crossing(a: [f32; 2], b: [f32; 2], c: [f32; 2], d: [f32; 2]) -> bool {
    let side = |p: [f32; 2], q: [f32; 2], r: [f32; 2]| {
        (q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0])
    };
    let (d1, d2) = (side(c, d, a), side(c, d, b));
    let (d3, d4) = (side(a, b, c), side(a, b, d));
    (d1 * d2 < 0.0) && (d3 * d4 < 0.0)
}

/// The narrowest gap between the leaders of two callouts next to each
/// other in a side column (layout pixels): 0 where they cross.
pub fn leader_gap(plan: &Plan) -> f32 {
    leader_gap_at(plan).0
}

/// `leader_gap`, with the two buttons whose leaders come nearest.
pub fn leader_gap_at(plan: &Plan) -> (f32, &'static str, &'static str) {
    let apart = |a: [f32; 2], b: [f32; 2], c: [f32; 2], d: [f32; 2]| {
        if crossing(a, b, c, d) {
            0.0
        } else {
            to_segment(a, c, d)
                .min(to_segment(b, c, d))
                .min(to_segment(c, a, b))
                .min(to_segment(d, a, b))
        }
    };
    let mut least = (f32::MAX, "", "");
    for side in [Side::Left, Side::Right] {
        let column: Vec<&Label> = (plan.labels.iter())
            .filter(|label| label.side == side)
            .collect();
        for pair in column.windows(2) {
            for one in pair[0].leader.windows(2) {
                for two in pair[1].leader.windows(2) {
                    let gap = apart(one[0], one[1], two[0], two[1]);
                    if gap < least.0 {
                        least = (gap, pair[0].button, pair[1].button);
                    }
                }
            }
        }
    }
    least
}

/// What is wrong with `plan`, if anything: two callouts' words overlap
/// (or stand closer than `GAP` side by side),
/// two leaders cross, or words are outside `rect`.
pub fn faults(plan: &Plan, rect: [f32; 4]) -> Result<(), String> {
    // Words side by side keep `GAP` apart: a top callout's words ending
    // where a column's begin read as one ("With LB: Quick saveAttack" at
    // 800x600).
    let overlap = |a: [f32; 4], b: [f32; 4]| {
        a[0] < b[0] + b[2] + GAP
            && b[0] < a[0] + a[2] + GAP
            && a[1] < b[1] + b[3]
            && b[1] < a[1] + a[3]
    };
    for (at, label) in plan.labels.iter().enumerate() {
        let [l, t, w, h] = label.rect;
        if l < rect[0] - 0.5
            || t < rect[1] - 0.5
            || l + w > rect[0] + rect[2] + 0.5
            || t + h > rect[1] + rect[3] + 0.5
        {
            return Err(format!("{}'s words are outside the drawing", label.button));
        }
        for other in &plan.labels[at + 1..] {
            if overlap(label.rect, other.rect) {
                return Err(format!(
                    "{}'s and {}'s words overlap",
                    label.button, other.button
                ));
            }
            for one in label.leader.windows(2) {
                for two in other.leader.windows(2) {
                    if crossing(one[0], one[1], two[0], two[1]) {
                        return Err(format!(
                            "{}'s and {}'s leaders cross",
                            label.button, other.button
                        ));
                    }
                }
            }
        }
        // No leader runs through another callout's words.
        for other in plan
            .labels
            .iter()
            .filter(|other| other.button != label.button)
        {
            let [l, t, w, h] = other.rect;
            let corners = [[l, t], [l + w, t], [l + w, t + h], [l, t + h]];
            for one in label.leader.windows(2) {
                for side in 0..4 {
                    if crossing(one[0], one[1], corners[side], corners[(side + 1) % 4]) {
                        return Err(format!(
                            "{}'s leader runs through {}'s words",
                            label.button, other.button
                        ));
                    }
                }
            }
        }
    }
    Ok(())
}

/// Every texture is made and inked, and no two leaders' paths cross
/// inside the controller.
pub(crate) fn probe() -> Result<String, String> {
    let names = [BODY, FILL, BAR]
        .into_iter()
        .map(|name| format!("{PREFIX}{name}"))
        .chain(Kind::ALL.map(body_texture))
        .chain(Kind::ALL.map(fill_texture))
        .chain(Kind::ALL.into_iter().flat_map(|kind| {
            spots(kind).iter().flat_map(move |spot| {
                [
                    button_texture(spot.button, kind),
                    solid_texture(spot.button, kind),
                ]
            })
        }));
    let mut count = 0;
    for name in names {
        let (width, height, bytes) = made(&name, false).ok_or(format!("{name}: not made"))?;
        let inked = bytes.chunks(4).filter(|pixel| pixel[3] > 127).count();
        if bytes.len() != (width * height * 4) as usize || inked < 20 {
            return Err(format!("{name}: {width}x{height}, {inked} pixels inked"));
        }
        count += 1;
    }
    if made(&format!("{PREFIX}nonsense"), false).is_some() {
        return Err("a name not made here made a texture".into());
    }
    // The Xbox drawing is the one it always was: its textures hash to
    // what they did before the other drawings came.
    let mut hash: u64 = 0xcbf29ce484222325;
    let xbox = [BODY, FILL]
        .into_iter()
        .map(String::from)
        .chain(SPOTS.iter().flat_map(|spot| {
            let name = spot.button.to_ascii_lowercase();
            [name.clone(), format!("{name}{SOLID}")]
        }));
    for name in xbox {
        let (w, h, bytes) =
            made(&format!("{PREFIX}{name}"), false).ok_or(format!("{name}: not made"))?;
        for byte in w
            .to_le_bytes()
            .into_iter()
            .chain(h.to_le_bytes())
            .chain(bytes)
        {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3);
        }
    }
    if hash != XBOX_HASH {
        return Err(format!("the Xbox drawing changed (hash {hash:016x})"));
    }
    // Each kind of pad has its own drawing, and its own marks on the face
    // buttons.
    let bodies: Vec<_> = Kind::ALL
        .into_iter()
        .map(|kind| made(&body_texture(kind), false))
        .collect();
    for (at, body) in bodies.iter().enumerate() {
        if bodies[at + 1..].contains(body) {
            return Err(format!("{}'s drawing is another's", Kind::ALL[at].key()));
        }
    }
    let north = |kind: Kind| made(&button_texture("North", kind), false);
    let marks = [Kind::Xbox, Kind::PlayStation, Kind::Nintendo].map(north);
    if marks[0] == marks[1] || marks[0] == marks[2] || marks[1] == marks[2] {
        return Err("two kinds of pad have the same mark on the top face button".into());
    }
    let other = pad_shapes::deck_other();
    let arts = Kind::ALL
        .into_iter()
        .map(|kind| (kind.key(), spots(kind)))
        .chain([("the other deck", other.spots())]);
    for (name, drawn) in arts {
        if drawn.len() != SPOTS.len()
            || SPOTS
                .iter()
                .any(|spot| !drawn.iter().any(|other| other.button == spot.button))
        {
            return Err(format!("{name}: not every button has its spot"));
        }
        for (at, spot) in drawn.iter().enumerate() {
            for other in &drawn[at + 1..] {
                for one in spot.path.windows(2) {
                    for two in other.path.windows(2) {
                        if crossing(one[0], one[1], two[0], two[1]) {
                            return Err(format!(
                                "{name}: {}'s and {}'s paths cross",
                                spot.button, other.button
                            ));
                        }
                    }
                }
            }
        }
        // A column's paths end in its order, top to bottom.
        for side in [Side::Left, Side::Right] {
            let ends: Vec<f32> = (drawn.iter())
                .filter(|spot| spot.side == side)
                .map(|spot| spot.path[spot.path.len() - 1][1])
                .collect();
            if ends.windows(2).any(|pair| pair[0] >= pair[1]) {
                return Err(format!("{name}: a column's paths end out of order"));
            }
        }
    }
    Ok(format!(
        "{count} textures made, each inked; the Xbox drawing unchanged; {} drawings, each with its own spots for the {} buttons, whose paths never cross",
        Kind::ALL.len() + 1,
        SPOTS.len()
    ))
}

/// The hash of the Xbox drawing's textures (`probe`), as they were made
/// before the other pads' drawings came.
const XBOX_HASH: u64 = 0x49e9_3052_5b25_1458;
