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
use crate::icons::{Drawn, Kind, length, to_segment};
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
/// The lit callout's fade (`fade`): solid at its left end, clear at its
/// right; and the same solid at its bottom, clear at its top.
const FADE: &str = "fade";
const FADE_UP: &str = "fade_up";
/// What ends the name of the texture of one button filled
/// (`kjkpadline_south_solid`).
const SOLID: &str = "_solid";

/// The controller's height. All its shapes are in units of its width,
/// from its left edge and its top (the triggers' top).
pub const HIGH: f32 = 0.7;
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

/// The Xbox controller in the table the other pads' drawings are made
/// from (`pad_shapes::Pad`), of the numbers above, none changed: its
/// textures are guarded by `XBOX_HASH` (`probe`). Its
/// recess, guide and share buttons are its marks; its spots are `SPOTS`.
pub(crate) static XBOX: pad_shapes::Pad = pad_shapes::Pad {
    high: HIGH,
    body: pad_shapes::curves_in(OUTLINE_START, &OUTLINE, CURVE_PIECES),
    shoulder: pad_shapes::Shoulder {
        thick: BUMPER_THICK,
        end: BUMPER_END,
        low: BUMPER_LOW,
    },
    trigger: pad_shapes::Rounded {
        middle: TRIGGER.0,
        half: TRIGGER.1,
        round: TRIGGER.2,
    },
    sticks: [LEFT_STICK, RIGHT_STICK],
    rim: STICK_RIM,
    cap: STICK_CAP,
    dpad: DPAD,
    arm: ARM,
    arm_half: ARM_HALF,
    keys: pad_shapes::Dpad::Cross,
    recess: pad_shapes::Recess::None,
    face: FACE,
    out: FACE_OUT,
    radius: FACE_RADIUS,
    select: pad_shapes::Rounded {
        middle: VIEW,
        half: [SMALL_RADIUS; 2],
        round: SMALL_RADIUS,
    },
    start: pad_shapes::Rounded {
        middle: MENU,
        half: [SMALL_RADIUS; 2],
        round: SMALL_RADIUS,
    },
    cross_round: Some(0.012),
    lit: [0.004, 0.007, 0.004],
    discs: true,
    own_spots: Some(&SPOTS),
    marks: &[
        // The recess is a finer line, so that the cross stands out in it.
        pad_shapes::Mark {
            shape: pad_shapes::Shape::Ring(DPAD, RECESS),
            both: false,
            fine: true,
        },
        pad_shapes::Mark {
            shape: pad_shapes::Shape::Ring(GUIDE, GUIDE_RADIUS),
            both: false,
            fine: false,
        },
        pad_shapes::Mark {
            shape: pad_shapes::Shape::Ring(SHARE, SHARE_RADIUS),
            both: false,
            fine: false,
        },
    ],
    paths: pad_shapes::paths_of(&SPOTS),
};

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
        path: &[[0.2, 0.222], [-0.05, 0.222]],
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
        button: "South",
        side: Side::Right,
        path: &[[0.7595, 0.3045], [1.05, 0.34]],
        part: [0.703, 0.248, 0.775, 0.32],
    },
    Spot {
        button: "West",
        side: Side::Right,
        path: &[[0.706, 0.226], [0.69, 0.335], [1.05, 0.42]],
        part: [0.641, 0.186, 0.713, 0.258],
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
/// The length of the lit callout's fade (`fade`), in texels.
const FADE_LONG: u32 = 128;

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

/// The textures of one pad's drawing made ahead on another thread
/// (`prepare`), by name, each taken by the first `made` that asks for it.
/// The kind is the one last prepared, so that it is made once.
static AHEAD: std::sync::Mutex<Option<(Kind, std::collections::HashMap<String, Drawn>)>> =
    std::sync::Mutex::new(None);

/// Makes the textures of the pad `kind`'s drawing (its body, its fill, and
/// each button alone and filled) on another thread, so that the first
/// frame of the controller menu does not wait for them: each takes a
/// moment, and together they took a few tenths of a second. The game calls
/// it as the page the menu opens from opens. Called again for the same
/// kind, it does nothing. A texture asked for before its thread made it is
/// made then, as before.
pub fn prepare(kind: Kind) {
    {
        let Ok(mut ahead) = AHEAD.lock() else {
            return;
        };
        if ahead.as_ref().is_some_and(|(made, _)| *made == kind) {
            return;
        }
        *ahead = Some((kind, std::collections::HashMap::new()));
    }
    std::thread::spawn(move || {
        let names = [body_texture(kind), fill_texture(kind)].into_iter().chain(
            spots(kind).iter().flat_map(|spot| {
                [
                    button_texture(spot.button, kind),
                    solid_texture(spot.button, kind),
                ]
            }),
        );
        for name in names {
            let Some(drawn) = made_now(&name) else {
                continue;
            };
            let Ok(mut ahead) = AHEAD.lock() else {
                return;
            };
            // Another kind was asked for meanwhile: this one is not kept.
            match ahead.as_mut() {
                Some((made, kept)) if *made == kind => {
                    kept.insert(name, drawn);
                }
                _ => return,
            }
        }
    });
}

/// Lets go of the textures made ahead (`prepare`) and not yet taken, so
/// that the next `prepare` makes them again.
pub fn release() {
    if let Ok(mut ahead) = AHEAD.lock() {
        *ahead = None;
    }
}

/// The made texture `name` names, if it is one of these: made ahead
/// (`prepare`), or made now.
pub fn made(name: &str, _recoloured: bool) -> Option<Drawn> {
    let ahead = AHEAD
        .lock()
        .ok()
        .and_then(|mut ahead| ahead.as_mut()?.1.remove(name));
    ahead.or_else(|| made_now(name))
}

/// The made texture `name` names, drawn now.
fn made_now(name: &str) -> Option<Drawn> {
    let name = name.strip_prefix(PREFIX)?;
    let (name, kind) = match name.rsplit_once(KIND_MARK) {
        Some((name, kind)) => (name, Kind::named(kind)?),
        None => (name, Kind::Xbox),
    };
    made_by(&pad_shapes::art(kind), name, kind)
}

/// The texture of a leader's bar (`BAR`): a soft line across its middle.
fn bar() -> Drawn {
    let (width, height) = BAR_SIZE;
    let middle = height as f32 / 2.0;
    let bytes = (0..height)
        .flat_map(|y| {
            let away = (y as f32 + 0.5 - middle).abs() - middle / 2.0;
            let cover = (0.5 - away).clamp(0.0, 1.0);
            [255, 255, 255, (cover * 255.0).round() as u8].repeat(width as usize)
        })
        .collect();
    (width, height, bytes)
}

/// The texture of the lit callout's fade (`FADE`, `FADE_UP`): white, solid
/// at one end and clear at the other, easing out so that most of its
/// length is faint. Across (`up` false) it is solid at its left; up, at its
/// bottom.
fn fade(up: bool) -> Drawn {
    let cover = |at: u32| {
        let away = (at as f32 + 0.5) / FADE_LONG as f32;
        let left = 1.0 - away;
        [255, 255, 255, (left * left * 255.0).round() as u8]
    };
    if up {
        let bytes = (0..FADE_LONG)
            .flat_map(|y| cover(FADE_LONG - 1 - y).repeat(4))
            .collect();
        (4, FADE_LONG, bytes)
    } else {
        let row: Vec<u8> = (0..FADE_LONG).flat_map(cover).collect();
        (FADE_LONG, 4, row.repeat(4))
    }
}

/// A texture of a drawing of `pad_shapes`, as `made` makes the Xbox's.
fn made_by(art: &pad_shapes::Art, name: &str, kind: Kind) -> Option<Drawn> {
    let high = art.high();
    match name {
        BODY => Some(inked([0.0, 0.0, 1.0, high], |p| art.whole(p, kind))),
        FILL => Some(inked([0.0, 0.0, 1.0, high], |p| art.body(p))),
        BAR => Some(bar()),
        FADE => Some(fade(false)),
        FADE_UP => Some(fade(true)),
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
    pad_shapes::art(kind).spots()
}

/// The drawing's height for the pad `kind`, in units of its width.
pub fn high(kind: Kind) -> f32 {
    pad_shapes::art(kind).high()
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
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Segment {
    pub words: Vec<u8>,
    /// The same line with a mod's names in their shorter wordings, longest
    /// first (`control_sets::forms`): the drawing takes them before it makes
    /// its words smaller than their full size (`plan_kind`).
    pub shorter: Vec<Vec<u8>>,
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
    /// What the button does otherwise with a gun equipped ("Guns:
    /// Aim", `key_mapping::WITH_GUNS`), a line each, in the guns' colour
    /// (`gun_colour`): only on a button whose "Guns" binding differs.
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
/// colour; its shorter wordings follow its words, each after `SHORTER_MARK`.
/// Before the callouts come a line for the lit button and a line for a dimmed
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
                for words in &segment.shorter {
                    bytes.push(SHORTER_MARK);
                    bytes.extend(words);
                }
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
            let mut wordings = words
                .split(|byte| *byte == SHORTER_MARK)
                .map(<[u8]>::to_vec);
            let segment = Segment {
                words: wordings.next().unwrap_or_else(Vec::new),
                shorter: wordings.collect(),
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
/// What stands before each of a segment's shorter wordings, which no name has.
const SHORTER_MARK: u8 = b'\r';

/// The sizes the callouts' words are tried at, of their font's own size,
/// largest first: steps of 2.5%, so that any room the drawing leaves
/// goes to larger words rather than waiting for a whole tenth more.
const SIZES: [f32; 33] = [
    1.4, 1.375, 1.35, 1.325, 1.3, 1.275, 1.25, 1.225, 1.2, 1.175, 1.15, 1.125, 1.1, 1.075, 1.05,
    1.025, 1.0, 0.975, 0.95, 0.925, 0.9, 0.875, 0.85, 0.825, 0.8, 0.775, 0.75, 0.725, 0.7, 0.675,
    0.65, 0.625, 0.6,
];
/// How large the lines under a callout's header are (`Piece::small`), of
/// the header's size: so that what a button does stands out, and the rest
/// leave its words more room.
pub const SMALL: f32 = 0.78;
/// How close a callout's lines stand, of the font's own line: the game's
/// font keeps room under its letters that small capitals never use, and a
/// column of some 25 lines spends it many times over.
const LEADING: f32 = 0.88;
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
/// The room a trigger's leader keeps from the top callouts' words beside it,
/// and how the columns step out to give it (`planned`).
const WORDS_CLEAR: f32 = 4.0;
const CLEAR_STEP: f32 = 2.0;
const CLEAR_STEPS: usize = 8;
/// Between a shelf and its words, and between words side by side
/// (`faults`).
pub const GAP: f32 = 5.0;
const BETWEEN_CALLOUTS: f32 = 3.0;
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
/// The lit callout: how far the wash behind its words reaches past them
/// across and down (layout pixels), and how much thicker its leader and
/// its dot are.
pub const LIT_REACH: [f32; 2] = [5.0, 2.0];
const LIT_THICKER: f32 = 1.8;
/// How opaque the lit callout's wash is at its strongest, by the
/// controller (`fade`).
const LIT_WASH: f32 = 0.25;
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

/// The colour of what a button does otherwise with a gun ("Guns:
/// Aim"), on a callout, the switch's "Guns" and the Bindings list's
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
/// What a callout's line of the power wheel starts with ("Power wheel:
/// Next power"), and the panel's slot of it. Short enough that it has no
/// shorter words: `IN_WHEEL_SHORT` is the same.
pub const IN_WHEEL: &str = "Power wheel";
pub const IN_WHEEL_SHORT: &str = IN_WHEEL;
/// What a callout's line for an item step has after the chord modifier's
/// name ("LB + face button: Next item", `key_mapping::PICKING_WORDS`): an
/// item slot is held with the chord modifier and a face button. Such lines
/// come after the power wheel's in `Callout::wheel`, but in the chord
/// modifier's faint colour rather than the wheel's (`laid`).
pub const PICKING: &str = " + face button";

/// Whether `segment` is a line for what the button does while an item slot
/// is held (`PICKING`).
fn picking(segment: &Segment) -> bool {
    let head = segment
        .words
        .split(|byte| *byte == b':')
        .next()
        .unwrap_or(&[]);
    head.windows(PICKING.len())
        .any(|part| part == PICKING.as_bytes())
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
    /// Drawn smaller (`SMALL`): every line under a callout's first, its
    /// header.
    pub small: bool,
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
    let leader = if lit {
        rgba(preset, seen)
    } else if label.accent {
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
    /// The box of each of its lines, as `rect` is of them all: what
    /// another callout's words and leaders keep clear of.
    pub rows: Vec<[f32; 4]>,
    /// Its button's picture, beside its header between the words and the
    /// shelf's end (`ICON`): left, top, width, height.
    pub icon: [f32; 4],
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

/// The lines of `segments` no wider than `room`: always a line each, never
/// two side by side (a hard rule: "A / B" reads as one action), a segment
/// wider than the room cut short to it (`cut`), and whether they took more
/// than one line.
fn lines_of(
    segments: &[Segment],
    (faint, wheel, gun, small): (bool, bool, bool, bool),
    room: f32,
    size: f32,
    measure: &mut dyn Measure,
) -> (Vec<Laid>, bool) {
    let size = if small { size * SMALL } else { size };
    if segments.is_empty() {
        return (Vec::new(), false);
    }
    // A segment wider than the room (a mod's long name) cut short to it.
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
                small,
            };
            (vec![piece], wide)
        })
        .collect();
    (laid, segments.len() > 1)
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
    b"Power wheel: Previous interaction",
    b"With LB: Saber style or pistol grip",
    b"With LB, hold (long): Quick load",
    // The item step on the chord modifier, the button named:
    // "LB + face button: Previous item" (`PICKING`).
    b"LB + face button: Previous item",
];

/// A callout's lines no wider than `room`, and whether any had to wrap.
fn laid(callout: &Callout, room: f32, size: f32, measure: &mut dyn Measure) -> (Vec<Laid>, bool) {
    // The first line is the callout's header, at the drawing's size: the
    // button's tap (its hold where it has no tap). Every line under it is
    // smaller (`SMALL`): its hold always on a line of its own, the same on
    // every button and controller, then the chord modifier's.
    let (mut lines, wrapped) = lines_of(
        callout.alone.get(..1).unwrap_or(&[]),
        (false, false, false, false),
        room,
        size,
        measure,
    );
    for segment in callout.alone.iter().skip(1) {
        let (line, _) = lines_of(
            std::slice::from_ref(segment),
            (false, false, false, true),
            room,
            size,
            measure,
        );
        lines.extend(line);
    }
    let (more, wrapped_too) = lines_of(
        &callout.chorded,
        (true, false, false, true),
        room,
        size,
        measure,
    );
    lines.extend(more);
    // What it does with a gun, before the power wheel's lines. A line each: one
    // with a gun is no choice beside the others.
    let mut wrapped_gun = false;
    for segment in &callout.gun {
        let (gun, wrapped) = lines_of(
            std::slice::from_ref(segment),
            (false, false, true, true),
            room,
            size,
            measure,
        );
        lines.extend(gun);
        wrapped_gun |= wrapped;
    }
    // The wheel's lines in its colour, and then those for what the button
    // does while an item slot is held, faint as the chord modifier's.
    let (steps, in_wheel): (Vec<Segment>, Vec<Segment>) =
        callout.wheel.iter().cloned().partition(picking);
    let (wheel, wrapped_wheel) =
        lines_of(&in_wheel, (false, true, false, true), room, size, measure);
    lines.extend(wheel);
    let (stepped, wrapped_steps) =
        lines_of(&steps, (true, false, false, true), room, size, measure);
    lines.extend(stepped);
    (
        lines,
        wrapped || wrapped_too || wrapped_wheel || wrapped_steps || wrapped_gun,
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
    let segments: Vec<(&Segment, bool)> = callouts
        .flat_map(|callout| {
            (callout.alone.iter())
                .chain(&callout.chorded)
                .chain(&callout.wheel)
                .map(|segment| (segment, false))
                .chain(callout.gun.iter().map(|segment| (segment, true)))
        })
        .collect();
    let widths: Vec<f32> = (segments.iter())
        .map(|(segment, _)| measure.width(size, &segment.words))
        .collect();
    // A gun's line keeps its whole prefix ("Guns, LB: ", `GUN_PREFIX`):
    // it widens the column as far as its action's name, after that, is no
    // longer than the game's own longest words. So the drawing takes
    // smaller words for it, rather than cutting it short. So does a slot of
    // the second set's line ("LB+RB or LB+Down: Slot 7"), whose buttons
    // are the line: cut, it loses the slot's number.
    let gun_names: Vec<Option<f32>> = (segments.iter())
        .map(|(segment, gun)| {
            let words = segment.words.as_slice();
            let has = |part: &str| (words.windows(part.len())).any(|at| at == part.as_bytes());
            let named = *gun || has(SET_SLOT) || has(SET_SLOT_SHORT);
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
                .0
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
    /// Where each button's leader begins (`seen_middles`).
    pub middles: &'static [(&'static str, [f32; 2])],
    pub high: f32,
    pub widest: f32,
    pub narrowest: f32,
    /// The buttons whose leaders drop straight down past their neighbour
    /// (`stepped`): not the PS5's Square, whose path threads the gap
    /// between the grip's lines.
    pub drops: &'static [&'static str],
    /// The buttons whose leaders slant straight to beside their words where
    /// nothing is in the way, before any other shape: the left stick of the
    /// Xbox and Nintendo pads, above the D-pad, whose line leaves the stick on
    /// the slant to its icon in every preset.
    pub slants: &'static [&'static str],
}

impl Drawing {
    pub fn of(kind: Kind) -> Drawing {
        let high = high(kind);
        let scale = (HIGH / high).sqrt();
        Drawing {
            spots: spots(kind),
            middles: seen_middles(kind),
            high,
            widest: WIDEST * scale,
            narrowest: NARROWEST * scale,
            drops: if kind == Kind::PlayStation {
                &["DPadRight"]
            } else if kind == Kind::Nintendo {
                // D-pad right's path runs level over the grip's line, as drawn.
                &["West"]
            } else {
                &["DPadRight", "West"]
            },
            slants: if matches!(kind, Kind::Xbox | Kind::Nintendo) {
                &["LeftThumb"]
            } else {
                &[]
            },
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
/// The callouts' longer words (`SHORTHANDS`: "Previous
/// interaction") stand where they fit at the size the drawing has with the
/// shorter ones, or at a size no smaller than `LONG_SMALLER` of it, with
/// the controller still at least `LONG_KEEPS` as wide. Elsewhere every
/// callout of the drawing takes the shorter words, so that the two never
/// stand on one drawing: but as few as let every word stand at its own size
/// (`full_size`), where they would be smaller.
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
    // The words as this font measures them, which stand for the font (and
    // the game's) in the plans kept.
    let font = [measure.width(1.0, b"Mg Wy 08"), measure.line(1.0)].map(f32::to_bits);
    let key = PlanKey {
        rect: rect.map(f32::to_bits),
        kind,
        font,
        callouts: callouts.to_vec(),
    };
    if let Some(plan) = PLANS.with_borrow(|plans| {
        (plans.iter())
            .find(|(kept, _)| *kept == key)
            .map(|(_, plan)| plan.clone())
    }) {
        return plan;
    }
    let steps = (callouts.iter())
        .flat_map(Callout::segments)
        .map(|segment| segment.shorter.len())
        .max()
        .unwrap_or(0);
    let mut made = |step: usize| {
        let words = worded(&unwithed(&stepped(callouts, step)));
        plan_named(rect, &words, kind, measure)
    };
    let mut plan = made(0);
    // A mod's shorter names, a step at a time, only until every line stands
    // whole at `FULL`: the first that does, else the one that shows the most
    // lines whole, at the largest size.
    let lines = callouts.iter().flat_map(Callout::segments).count();
    for step in 1..=steps {
        let whole = whole_lines(&plan);
        if whole >= lines && plan.size >= FULL - 0.001 {
            break;
        }
        let next = made(step);
        let more = whole_lines(&next);
        if more > whole || (more == whole && next.size > plan.size + 0.001) {
            plan = next;
        }
    }
    PLANS.with_borrow_mut(|plans| {
        if plans.len() >= KEPT_PLANS {
            plans.remove(0);
        }
        plans.push((key, plan.clone()));
    });
    plan
}

/// `callouts` with each line in its `step`th shorter wording
/// (`Segment::shorter`, from 1), or its shortest; as they are at 0.
fn stepped(callouts: &[Callout], step: usize) -> Vec<Callout> {
    let mut callouts = callouts.to_vec();
    for segment in callouts.iter_mut().flat_map(|callout| {
        (callout.alone.iter_mut())
            .chain(&mut callout.chorded)
            .chain(&mut callout.wheel)
            .chain(&mut callout.gun)
    }) {
        let forms = std::mem::take(&mut segment.shorter);
        let at = step.min(forms.len());
        if let Some(words) = at.checked_sub(1).and_then(|at| forms.into_iter().nth(at)) {
            segment.words = words;
        }
    }
    callouts
}

/// How many of `plan`'s lines are whole, not cut short (`cut`).
fn whole_lines(plan: &Plan) -> usize {
    (plan.labels.iter())
        .flat_map(|label| &label.lines)
        .flat_map(|(_, pieces)| pieces)
        .filter(|piece| !piece.words.ends_with(CUT))
        .count()
}

/// How many plans are kept (`PLANS`): a page draws one controller, and the
/// Layout tab plans it once more outside the paint (`plan_of`).
const KEPT_PLANS: usize = 4;

/// What a plan was made of: the control's box, the controller, the font
/// (two of its measures, `plan_kind`) and the callouts.
#[derive(PartialEq)]
struct PlanKey {
    rect: [u32; 4],
    kind: Kind,
    font: [u32; 2],
    callouts: Vec<Callout>,
}

thread_local! {
    /// The plans made last (`plan_kind`), newest last: one is made again
    /// only when the bindings, the page's size, the controller or the font
    /// change, and not in every frame, as trying every size of words costs
    /// several milliseconds.
    static PLANS: std::cell::RefCell<Vec<(PlanKey, Plan)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// Takes the plans kept (`plan_kind`), newest last, for a check of what a page
/// has just drawn (`kjk gui monkey --menu sizes`): the next frame makes its own.
#[doc(hidden)]
pub fn take_plans() -> Vec<Plan> {
    PLANS.with_borrow_mut(|plans| plans.drain(..).map(|(_, plan)| plan).collect())
}

/// `plan_made`, with a mode's slots by their whole names ("Middle Target
/// Action (Force Power)") where those cost the drawing nothing, else every one
/// by what it is for alone ("Force Power", `slot_short`), so that the two never
/// stand on one drawing. They cost nothing where the words are as large, every
/// other line is there in the same words, and the controller stands as near the
/// middle and keeps `LONG_KEEPS` of its width.
fn plan_named(rect: [f32; 4], callouts: &[Callout], kind: Kind, measure: &mut dyn Measure) -> Plan {
    let shorter = reworded(callouts, slot_short);
    let short = plan_made(rect, &shorter, kind, measure);
    if shorter == callouts {
        return short;
    }
    let whole = plan_made(rect, callouts, kind, measure);
    let aside = |plan: &Plan| (plan.pad[0] + plan.pad[2] / 2.0 - rect[0] - rect[2] / 2.0).abs();
    let words = |plan: &Plan| -> Vec<Vec<u8>> {
        (plan.labels.iter())
            .flat_map(|label| &label.lines)
            .flat_map(|(_, pieces)| pieces)
            .map(|piece| slot_short(&piece.words))
            .collect()
    };
    let as_good = whole.size >= short.size - 0.001
        && whole.pad[2] >= short.pad[2] * LONG_KEEPS
        && aside(&whole) <= aside(&short) + 1.0
        && words(&whole) == words(&short);
    if as_good { whole } else { short }
}

/// The words' size a drawing keeps where any way of standing it does
/// (`full_size`): their font's own.
const FULL: f32 = 1.0;
/// How much of its width the controller keeps for words at `FULL`.
const FULL_KEEPS: f32 = 0.6;

/// `callouts` with every line at `FULL`, in place of `plan`, whose words are
/// smaller: with their own words, else with as few of them shorter as lets
/// them (one of `SHORTHANDS`, then `HOLD_ALONE`, then the first ones together,
/// each of those with `HOLD_ALONE` last), then the
/// callouts as far apart as they stand, the controller in the middle and as wide as that
/// leaves it. None where no way does, as in a small window.
fn full_size(
    rect: [f32; 4],
    callouts: &[Callout],
    kind: Kind,
    measure: &mut dyn Measure,
    plan: &Plan,
) -> Option<Plan> {
    let drawing = Drawing::of(kind);
    let with = |taken: &[(&str, &str)]| {
        reworded(callouts, |words| {
            let text = (taken.iter()).fold(fmt_odyssey::code_page(words), |text, (long, short)| {
                text.replace(long, short)
            });
            fmt_odyssey::code_page_bytes(&text)
        })
    };
    let short = shortened(callouts);
    let tries = (0..SHORTHANDS.len())
        .map(|at| at..at + 1)
        .map(|taken| with(&SHORTHANDS[taken]))
        .chain([with(&HOLD_ALONE)])
        .chain((2..SHORTHANDS.len()).map(|count| with(&SHORTHANDS[..count])))
        .chain((1..SHORTHANDS.len()).map(|count| {
            let taken: Vec<_> = (SHORTHANDS[..count].iter().chain(&HOLD_ALONE))
                .copied()
                .collect();
            with(&taken)
        }))
        .filter(|words| words.as_slice() != callouts);
    let tries = std::iter::once(callouts.to_vec())
        .chain(tries)
        .chain([short.clone(), tightened(&short)]);
    for words in tries {
        let words = words.as_slice();
        for between in ROOMY.into_iter().chain([BETWEEN_CALLOUTS, TIGHT]) {
            let stand = Stand {
                centred: true,
                between,
            };
            if let Some((tried, true, _)) = planned(rect, words, &drawing, (FULL, stand), measure)
                && tried.pad[2] >= plan.pad[2] * FULL_KEEPS
                && faults(&tried, rect).is_ok()
            {
                return Some(tried);
            }
        }
    }
    None
}

/// `words` with a mode's slot by what it is for alone: "LB: Bar slot 2
/// (Medpac)" as "LB: Medpac". Any other words as they are.
fn slot_short(words: &[u8]) -> Vec<u8> {
    let text = fmt_odyssey::code_page(words);
    let short = || {
        let (named, does) = text.strip_suffix(')')?.rsplit_once(" (")?;
        let at = named.rfind(": ").map_or(0, |colon| colon + 2);
        let slot = &named[at..];
        (slot.ends_with(" target action") || slot.starts_with("Bar slot "))
            .then(|| format!("{}{does}", &named[..at]))
    };
    short().map_or_else(
        || words.to_vec(),
        |short| fmt_odyssey::code_page_bytes(&short),
    )
}

/// `callouts` with each segment's words as `word` has them.
fn reworded(callouts: &[Callout], word: impl Fn(&[u8]) -> Vec<u8>) -> Vec<Callout> {
    let each = |segments: &[Segment]| {
        (segments.iter())
            .map(|segment| Segment {
                words: word(&segment.words),
                ..segment.clone()
            })
            .collect()
    };
    (callouts.iter())
        .map(|callout| Callout {
            button: callout.button.clone(),
            alone: each(&callout.alone),
            chorded: each(&callout.chorded),
            wheel: each(&callout.wheel),
            gun: each(&callout.gun),
        })
        .collect()
}

/// `plan_kind`, made anew: every line at a size from `SIZES` where that
/// leaves every callout clear, else, in a small window, the tap and hold
/// lines alone (`alone_only`), which the button panel says the rest of,
/// at the largest size that leaves them clear (`CLEAR_SIZES` last). The
/// words never shrink below `SIZES` with every line drawn.
fn plan_made(rect: [f32; 4], callouts: &[Callout], kind: Kind, measure: &mut dyn Measure) -> Plan {
    if let Some(plan) = plan_clear(rect, callouts, kind, measure, false) {
        let full = (plan.size < FULL - 0.001)
            .then(|| full_size(rect, callouts, kind, measure, &plan))
            .flatten();
        return full.unwrap_or(plan);
    }
    let bare = alone_only(callouts);
    plan_clear(rect, &bare, kind, measure, true)
        .unwrap_or_else(|| plan_words(rect, &bare, kind, measure))
}

/// `callouts` with only their tap and hold lines.
fn alone_only(callouts: &[Callout]) -> Vec<Callout> {
    (callouts.iter())
        .map(|callout| Callout {
            button: callout.button.clone(),
            alone: callout.alone.clone(),
            chorded: Vec::new(),
            wheel: Vec::new(),
            gun: Vec::new(),
        })
        .collect()
}

/// The plan of `callouts` that leaves every callout clear (`faults`), at
/// the sizes of `SIZES`, and with `smaller` at `CLEAR_SIZES` too. None
/// where none does.
fn plan_clear(
    rect: [f32; 4],
    callouts: &[Callout],
    kind: Kind,
    measure: &mut dyn Measure,
    smaller: bool,
) -> Option<Plan> {
    let plan = plan_words(rect, callouts, kind, measure);
    if faults(&plan, rect).is_ok() {
        return Some(plan);
    }
    // Words that run into another callout's, or a leader through them (the
    // top callouts', many lines long, in a small window): the shorter words
    // at smaller sizes, the largest first that leaves every callout clear.
    // The shortest words (`TIGHTEST`) are tried at the plan's own size
    // first, and after the shorter ones at each smaller size.
    let drawing = Drawing::of(kind);
    let short = shortened(callouts);
    let tightest = tightened(&short);
    let clear: &[f32] = if smaller { &CLEAR_SIZES } else { &[] };
    let sizes = SIZES.iter().chain(clear).copied();
    let tries = std::iter::once((plan.size, &tightest)).chain(
        sizes
            .filter(|size| *size < plan.size - 0.001)
            .flat_map(|size| [(size, &short), (size, &tightest)]),
    );
    for (size, words) in tries {
        if let Some((tried, true, _)) = planned(rect, words, &drawing, (size, SIDED), measure) {
            let (tried, _) = finished(rect, words, &drawing, tried, measure);
            if faults(&tried, rect).is_ok() {
                return Some(tried);
            }
        }
    }
    None
}

/// The callouts' shortest words, in place of their shorter ones
/// (`SHORTHANDS`) only where those still run into another callout's
/// (`plan_kind`): "Action bar setup" is "Action setup" where the drawing
/// shortens its words, and "Bar setup" where even that does not fit.
pub const TIGHTEST: [(&str, &str); 1] = [("Action setup", "Bar setup")];

/// `callouts`, with their shorter words, with their shortest
/// (`TIGHTEST`).
pub fn tightened(callouts: &[Callout]) -> Vec<Callout> {
    reworded(callouts, |words| replaced(words, &TIGHTEST))
}

/// `words` with the first of each of `pairs` as its second.
fn replaced(words: &[u8], pairs: &[(&str, &str)]) -> Vec<u8> {
    let mut text = String::from_utf8_lossy(words).into_owned();
    for (long, short) in pairs {
        text = text.replace(long, short);
    }
    text.into_bytes()
}

/// Sizes smaller than any of `SIZES`, tried only for the tap and hold
/// lines alone, where even those run into each other at the smallest of
/// `SIZES` (`plan_made`).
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
    // largest first. The longer words are kept, at the largest of these
    // they fit at.
    let mut sizes: Vec<f32> = (SIZES.iter().copied())
        .filter(|size| *size <= short.size + 0.001 && *size >= short.size * LONG_SMALLER - 0.001)
        .collect();
    sizes.sort_by(|a, b| b.total_cmp(a));
    for size in sizes {
        if let Some((long, true, _)) = planned(rect, callouts, &drawing, (size, SIDED), measure)
            && long.pad[2] >= short.pad[2] * LONG_KEEPS
        {
            // The largest size the longer words fit at, centred or not: the
            // words are never made smaller to stand the controller in the
            // middle.
            return finished(rect, callouts, &drawing, long, measure).0;
        }
    }
    finished(rect, &short_callouts, &drawing, short, measure).0
}

/// The share of its width the controller keeps when it stands in the
/// middle of the control (`plan_kind`): it gives up width to stand there,
/// so that the words need not.
const CENTRED_KEEPS: f32 = 0.6;
/// How much smaller the words may be to stand the controller in the middle
/// of the control (`finished`).
const CENTRED_SMALLER: f32 = 0.85;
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
    // In the middle at the largest size that stands it there, the words'
    // own size first and down by `SIZES`' small steps to `CENTRED_SMALLER`
    // of it, else at the side at the words' size: a centred controller
    // first, then the largest words.
    let centred_sizes = (SIZES.iter().copied())
        .filter(|size| *size < plan.size - 0.001 && *size >= plan.size * CENTRED_SMALLER - 0.001);
    let tries = std::iter::once((plan.size, true))
        .chain(centred_sizes.map(|size| (size, true)))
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

/// Whether a top callout's words stand left of where its leader rises:
/// toward the nearer edge of the drawing.
fn top_leftward(spot: &Spot) -> bool {
    spot.path[spot.path.len() - 1][0] < 0.5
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
pub const SHORTHANDS: [(&str, &str); 12] = [
    // The top callouts (Select's, Menu's), whose lines run into the
    // bumpers' in a small window (800x600) at their whole length.
    ("Action bar setup", "Action setup"),
    ("Quick save", "Save"),
    ("Quick load", "Load"),
    ("Previous interaction", "Prev. interaction"),
    ("Throw, kata or feat", "Throw/kata/feat"),
    ("Alt attack or Aim", "Alt attack/Aim"),
    ("Low ready or holster", "Lower/holster"),
    ("Saber style/pistol grip", "Style/grip"),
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

/// A long hold's line as any hold's, only where that lets every line stand at
/// `FULL` (`full_size`): the button's panel and the Bindings list still say it
/// is long, as its ring on the screen does.
const HOLD_ALONE: [(&str, &str); 1] = [(SHORT_LONG_HOLD, SHORT_HOLD)];

/// How a callout's line for a gun's binding starts ("Guns:", "Guns,
/// LB hold:", `pad_presets::gun_line`). Such a line keeps its whole
/// prefix wherever it is drawn: a small window takes smaller words
/// (`CLEAR_SIZES`) rather than a shorter prefix.
pub const GUN_PREFIX: &str = crate::screens::key_mapping::WITH_GUNS;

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
    if let Some((buttons, slot)) = text
        .strip_prefix(WITH)
        .unwrap_or(&text)
        .split_once(SET_SLOT)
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

/// A chord's line without its "With": "With LB: First person" as "LB:
/// First person", "With LB, hold: Free look" as "LB hold: Free look" and
/// "With LB + RB: Action bar slot 5" as "LB + RB: Action bar slot 5". A
/// gun's line keeps its prefix ("Guns, LB: Ranged feat"): a gun is
/// no button.
fn unwith(words: &[u8]) -> Vec<u8> {
    let text = fmt_odyssey::code_page(words);
    if text.starts_with(GUN_PREFIX) {
        return words.to_vec();
    }
    let Some(rest) = text.strip_prefix(WITH) else {
        return words.to_vec();
    };
    let rest = rest
        .replacen(COMMA_LONG_HOLD, SHORT_LONG_HOLD, 1)
        .replacen(COMMA_HOLD, SHORT_HOLD, 1)
        .replacen(", keep held: ", " keep held: ", 1);
    fmt_odyssey::code_page_bytes(&rest)
}

/// The drawing's own wording of some actions (`WORDING`), shorter than
/// the panels' and the bindings'.
fn worded(callouts: &[Callout]) -> Vec<Callout> {
    reworded(callouts, |words| replaced(words, &WORDING))
}

/// The drawing's wording of some actions, in place of their names (`worded`).
const WORDING: [(&str, &str); 1] = [("Saber style or pistol grip", "Saber style/pistol grip")];

/// `callouts` with every chord's line without its "With" (`unwith`).
fn unwithed(callouts: &[Callout]) -> Vec<Callout> {
    reworded(callouts, unwith)
}

/// `callouts` with their shorter words (`SHORTHANDS`).
pub fn shortened(callouts: &[Callout]) -> Vec<Callout> {
    reworded(callouts, shorthand)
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

/// `planned_at`, its columns further out where a column's leader would run by a
/// top callout's words with no room between (`WORDS_CLEAR`): both alike, as
/// little as gives it. Where the control has not that room, the triggers' leaders
/// pass the words straight under their pictures too (`plumb`); and where that gives
/// less as well, whichever gives the most.
fn planned(
    rect: [f32; 4],
    callouts: &[Callout],
    drawing: &Drawing,
    (size, stand): (f32, Stand),
    measure: &mut dyn Measure,
) -> Option<(Plan, bool, bool)> {
    let first = planned_at(
        rect,
        callouts,
        drawing,
        (size, stand, (FAN, false)),
        measure,
    )?;
    if !first.1 || words_clear(&first.0) >= WORDS_CLEAR {
        return Some(first);
    }
    let steps = |from: usize, plumb: bool| {
        (from..=CLEAR_STEPS).map(move |step| (FAN + step as f32 * CLEAR_STEP, plumb))
    };
    let mut best = (words_clear(&first.0), first);
    for way in steps(1, false).chain(steps(0, true)) {
        let Some(tried) = planned_at(rect, callouts, drawing, (size, stand, way), measure) else {
            continue;
        };
        let room = words_clear(&tried.0);
        if !tried.1 || room <= best.0 {
            continue;
        }
        best = (room, tried);
        if room >= WORDS_CLEAR {
            break;
        }
    }
    Some(best.1)
}

/// Each trigger's leader straight down from its picture past the top callouts'
/// words, then slanting to its bend, which moves toward the drawing as far as the
/// slant needs to clear the bumper's picture: the least of that, the lowest turn,
/// and both sides alike. As they were where there is no such place.
fn plumbed(labels: &mut [Label]) {
    let ways = [
        ("LeftTrigger2", "LeftTrigger", 1.0),
        ("RightTrigger2", "RightTrigger", -1.0),
    ];
    let rows: Vec<[f32; 4]> = (labels.iter())
        .filter(|label| label.side == Side::Top)
        .flat_map(|label| label.rows.iter().copied())
        .collect();
    let grown = |[l, t, w, h]: [f32; 4], by: f32| [l - by, t - by, l + w + by, t + h + by];
    // The two sides' leaders, their bends and tips, and the bumpers' pictures.
    let sides: Vec<_> = (ways.iter())
        .filter_map(|(trigger, bumper, toward)| {
            let at = labels.iter().position(|label| label.button == *trigger)?;
            let icon = (labels.iter().find(|label| label.button == *bumper)?).icon;
            let [.., knee, tip] = labels[at].leader[..] else {
                return None;
            };
            Some((at, *toward, knee, tip, grown(icon, ICON_CLEAR / 2.0)))
        })
        .collect();
    if sides.len() != ways.len() {
        return;
    }
    let bent = |(_, toward, knee, tip, _): &(usize, f32, [f32; 2], [f32; 2], [f32; 4]),
                inward: usize,
                down: usize| {
        [
            [knee[0] + toward * inward as f32, knee[1]],
            [tip[0], tip[1] + down as f32],
        ]
    };
    let clear = |inward: usize, down: usize| {
        sides.iter().all(|side| {
            let [knee, turn] = bent(side, inward, down);
            let (tip, icon) = (side.3, side.4);
            turn[1] < knee[1]
                && !through_box(knee, turn, icon)
                && !through_box(turn, tip, icon)
                && !rows.iter().any(|row| {
                    let words = grown(*row, WORDS_CLEAR);
                    through_box(knee, turn, words) || through_box(turn, tip, words)
                })
        })
    };
    let deepest = (sides.iter())
        .map(|(_, _, knee, tip, _)| (knee[1] - tip[1]).max(0.0) as usize)
        .min()
        .unwrap_or(0);
    let found = (0..=PLUMB_INWARD)
        .flat_map(|inward| (1..=deepest).rev().map(move |down| (inward, down)))
        .find(|(inward, down)| clear(*inward, *down));
    let Some((inward, down)) = found else {
        return;
    };
    let made: Vec<_> = (sides.iter())
        .map(|side| (side.0, bent(side, inward, down)))
        .collect();
    for (at, [knee, turn]) in made {
        let leader = &mut labels[at].leader;
        let last = leader.len() - 1;
        leader[last - 1] = knee;
        leader.insert(last, turn);
    }
}

/// How far a trigger's bend moves toward the drawing at most (`plumbed`).
const PLUMB_INWARD: usize = 24;

/// How near the columns' leaders come to the top callouts' words.
pub fn words_clear(plan: &Plan) -> f32 {
    let mut least = f32::MAX;
    let rows = (plan.labels.iter())
        .filter(|label| label.side == Side::Top)
        .flat_map(|label| label.rows.iter().copied());
    for [l, t, w, h] in rows {
        let corners = [[l, t], [l + w, t], [l + w, t + h], [l, t + h]];
        for label in plan.labels.iter().filter(|label| label.side != Side::Top) {
            for part in label.leader.windows(2) {
                for corner in corners {
                    least = least.min(point_to_segment(corner, part[0], part[1]));
                }
                for [x, y] in [part[0], part[1]] {
                    let dx = (l - x).max(x - l - w).max(0.0);
                    let dy = (t - y).max(y - t - h).max(0.0);
                    least = least.min(dx.hypot(dy));
                }
            }
        }
    }
    least
}

/// The plan at one size of words: the controller as wide as the words'
/// columns and the control's height leave it. With it, whether everything
/// fits the control, and whether the controller is as wide as the height
/// or the drawing's widest lets it be. None when the controller would be
/// too narrow to read. `fan` is how far the columns' leaders fan out (`FAN`),
/// and with `plumb` a trigger's leader falls straight from its picture past the
/// top callouts' words before its slant.
fn planned_at(
    rect: [f32; 4],
    callouts: &[Callout],
    drawing: &Drawing,
    (size, stand, (fan, plumb)): (f32, Stand, (f32, bool)),
    measure: &mut dyn Measure,
) -> Option<(Plan, bool, bool)> {
    let [x, y, w, h] = rect;
    // Headers at the font's own line, so that their underline stands
    // under their words; the smaller lines under them closer (`LEADING`).
    let line = measure.line(size);
    let small_line = line * LEADING * SMALL;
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
        .map(|(.., lines)| tall(lines, line, small_line))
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
            .map(|(.., lines)| tall(lines, line, small_line))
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
    let beside = fan + SHELF + GAP + EDGE;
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
    // The top callouts' line (and the triggers' on it) the same way
    // under the words above on every controller: the room left over
    // stands under the drawing.
    let block_top = y + EDGE;
    let band_top = block_top;
    let pad_top = band_top + over;
    let at = |[u, v]: [f32; 2]| [left + u * wide, pad_top + v * wide];
    // Each column leader's way by its path's turns (`unbent`).
    let mut arounds: Vec<(usize, Vec<[f32; 2]>)> = Vec::new();
    let mut labels = Vec::new();
    for (spot, callout, lines) in top {
        let leftward = top_leftward(spot);
        // The leader follows its path (a step aside first, the Deck's) and
        // rises from its last point to the words' shelf.
        let [across, _] = at(spot.path[spot.path.len() - 1]);
        let shelf = band_top + line / 2.0;
        let icon_w = icon_wide(spot.button, line);
        // The button's picture over the leader's rise, in its middle: the
        // leader is seen to end in the picture's middle, from under it.
        let reach = icon_w / 2.0 - GAP + 1.0;
        let end = if leftward {
            across - reach
        } else {
            across + reach
        };
        let widest = widest_of(&lines);
        // The button's picture over the shoulder, against the words: it
        // takes none of their room (the leader runs on under it).
        let words_left = if leftward {
            end - GAP - widest
        } else {
            end + GAP
        };
        let icon = [
            if leftward {
                end - GAP + 1.0
            } else {
                end + GAP - 1.0 - icon_w
            },
            band_top + line / 2.0 - line * ICON / 2.0,
            icon_w,
            line * ICON,
        ];
        // From the button's middle: straight up to the words' shelf where
        // the button is under it (Xbox's). Else one slant (45 degrees where
        // there is room) to beside the words, then straight up beside them
        // to the shoulder, crossing none of them.
        let button = at(middle(spot, drawing));
        let aside = (across - button[0]).abs();
        let leader = if aside < 0.5 {
            vec![button, [across, shelf], [end, shelf]]
        } else {
            // Beside the words, level with the bottom of the tallest top
            // callout's (so that Select's and Start's mirror): the slant
            // reaches the shoulder's side there and rises straight to the
            // shoulder by the first line, the main action, as every leader
            // ends.
            let under = band_top + band;
            let rise_at = under.min(button[1]).max(shelf);
            vec![button, [across, rise_at], [across, shelf], [end, shelf]]
        };
        labels.push(Label {
            button: spot.button,
            side: Side::Top,
            accent: callout.whole_accent(),
            preset: callout.whole_preset(),
            rect: [words_left, band_top, widest, tall(&lines, line, small_line)],
            rows: rows_of(
                &lines,
                words_left,
                widest,
                band_top,
                (line, small_line),
                leftward,
            ),
            icon,
            lines: placed(
                lines,
                words_left,
                widest,
                band_top,
                (line, small_line),
                leftward,
            ),
            leader,
        });
    }
    let mut laid_out = Vec::new();
    for (side, column, heights, ..) in columns {
        let leftward = side == Side::Left;
        let ends: Vec<[f32; 2]> = column
            .iter()
            .map(|(spot, ..)| at(spot.path[spot.path.len() - 1]))
            .collect();
        let wanted: Vec<f32> = ends.iter().map(|end| end[1] - line / 2.0).collect();
        let mut tops = stacked(
            &wanted,
            &heights,
            (block_top, block_top + block),
            stand.between,
        );
        // The trigger's callout, a column's first, on the top callouts'
        // line (Select's and Start's), as Xbox's stands: the four along
        // the controller's top edge read as one row. The rest of the
        // column stands in the room left under it.
        let trigger = (column.first())
            .is_some_and(|(spot, ..)| matches!(spot.button, "LeftTrigger2" | "RightTrigger2"));
        // Only where its words clear the top callouts' beside it, line by
        // line (a wide Select callout on the Steam Controller would meet
        // them; its widest line, under theirs, does not).
        let clear = (column.first())
            .zip(ends.first())
            .is_some_and(|((_, _, lines), end)| {
                let turn = if leftward { end[0] - fan } else { end[0] + fan };
                let shelf_end = if leftward { turn - SHELF } else { turn + SHELF };
                let widest = widest_of(lines);
                let left = if leftward {
                    shelf_end - GAP - widest
                } else {
                    shelf_end + GAP
                };
                let rows = rows_of(lines, left, widest, band_top, (line, small_line), leftward);
                !(labels.iter()).any(|other: &Label| rows_meet(&rows, &other.rows))
            });
        if trigger && clear && over > 0.0 && !tops.is_empty() {
            tops[0] = band_top;
            let below = band_top + heights[0] + stand.between;
            let rest = stacked(
                &wanted[1..],
                &heights[1..],
                (below.max(block_top), block_top + block),
                stand.between,
            );
            tops[1..].copy_from_slice(&rest);
        } else if over > 0.0 && !clear && !tops.is_empty() {
            // Its words would meet a top callout's (a wide Select callout,
            // the Steam Controller's): the column starts under the top
            // callouts instead.
            let under = (labels.iter())
                .filter(|other: &&Label| other.side == Side::Top)
                .map(|other: &Label| other.rect[1] + other.rect[3] + stand.between)
                .fold(block_top, f32::max);
            if tops[0] < under {
                tops = stacked(&wanted, &heights, (under, block_top + block), stand.between);
            }
        }
        laid_out.push((side, column, ends, tops, heights));
    }
    // The bumpers' callouts on one row, as the triggers' stand, so that
    // the top of the drawing mirrors: the lower one up to the higher, as
    // far as the callout over it lets it. Only up, so that nothing under
    // either moves down and the words stay as large; where the two cannot
    // meet so, each keeps its own row.
    if let [one, two] = laid_out.as_mut_slice() {
        let bumper = |column: &[(&Spot, &Callout, Vec<Laid>)]| {
            (column.iter())
                .position(|(spot, ..)| matches!(spot.button, "LeftTrigger" | "RightTrigger"))
        };
        if let (Some(a), Some(b)) = (bumper(&one.1), bumper(&two.1)) {
            let highest = |tops: &[f32], heights: &[f32], at: usize| {
                at.checked_sub(1)
                    .map_or(block_top, |over| tops[over] + heights[over] + stand.between)
            };
            let row = one.3[a].min(two.3[b]);
            if highest(&one.3, &one.4, a) <= row + 0.01 && highest(&two.3, &two.4, b) <= row + 0.01
            {
                one.3[a] = row;
                two.3[b] = row;
            }
        }
    }
    // Each column's callouts evenly apart, from its bumper's (else its
    // first) down to the bottom of the room the columns share: no gap
    // wider than another, and the two columns end level. Where a column
    // has not the room for that, it stays as stacked.
    let bottom = block_top + block;
    for (_, column, ends, tops, heights) in laid_out.iter_mut() {
        let from = (column.iter())
            .position(|(spot, ..)| matches!(spot.button, "LeftTrigger" | "RightTrigger"))
            .unwrap_or(0);
        let count = tops.len().saturating_sub(from);
        if count < 2 {
            continue;
        }
        let words: f32 = heights[from..].iter().sum();
        let gap = (bottom - tops[from] - words) / (count - 1) as f32;
        if gap < stand.between {
            continue;
        }
        let mut top = tops[from];
        for at in from..tops.len() {
            tops[at] = top;
            top += heights[at] + gap;
        }
        // A slanting leader (`Drawing::slants`) under the bumper's ends
        // clear of the bend in the bumper's, or it would take its path's
        // level way instead (`unbent`): its words a little lower, and those
        // under them evenly in the room left.
        let slanting = from + 1;
        let bumper = column[from].0;
        if matches!(bumper.button, "LeftTrigger" | "RightTrigger")
            && drawing.slants.contains(&column[slanting].0.button)
        {
            let bend = at(middle(bumper, drawing))[1];
            // Low enough too that the slant passes under the outer end of the
            // bumper itself, with a leader's room (`seg_blocked`).
            let start = at(middle(column[slanting].0, drawing));
            let [l, t, _, b] = bumper.part;
            let corner = at([l - BUTTON_CLEAR, t + (b - t) * BUMPER_SEEN + BUTTON_CLEAR]);
            let along = (start[0] - corner[0]) / (start[0] - ends[slanting][0]);
            let under = if along > 0.0 && along < 1.0 {
                start[1] - (start[1] - corner[1]) / along + 1.0
            } else {
                bend
            };
            let lowered = (bend + line * SLANT_UNDER).max(under) - line / 2.0;
            let words: f32 = heights[slanting..].iter().sum();
            let gaps = count - 2;
            let gap = (bottom - lowered - words) / gaps.max(1) as f32;
            if tops[slanting] < lowered && gap >= stand.between {
                let mut top = lowered;
                for at in slanting..tops.len() {
                    tops[at] = top;
                    top += heights[at] + gap;
                }
            }
        }
    }
    for (side, column, ends, tops, _) in laid_out {
        let leftward = side == Side::Left;
        for (((spot, callout, lines), end), top) in column.into_iter().zip(ends).zip(tops) {
            let shelf = top + line / 2.0;
            let turn = if leftward { end[0] - fan } else { end[0] + fan };
            let shelf_end = if leftward { turn - SHELF } else { turn + SHELF };
            let widest = widest_of(&lines);
            let icon_w = icon_wide(spot.button, line);
            // The button's picture over the shoulder, against the words: it
            // takes none of their room (the leader runs on under it).
            let words_left = if leftward {
                shelf_end - GAP - widest
            } else {
                shelf_end + GAP
            };
            // In the middle of where the slant meets the shelf, so that the
            // leader is seen to end in the picture's middle; never over the
            // words.
            let icon = [
                if leftward {
                    (turn - icon_w / 2.0).max(shelf_end - GAP + 1.0)
                } else {
                    (turn - icon_w / 2.0).min(shelf_end + GAP - 1.0 - icon_w)
                },
                shelf - line * ICON / 2.0,
                icon_w,
                line * ICON,
            ];
            // Out of the button flat, toward its words, then one short
            // slant by them to the shoulder (`ELBOW_REACH`): every leader
            // leaves its button the same way and the slants stand in one
            // band beside the words, so the drawing reads as laid out, not
            // strung. One that would pass over another button or another
            // callout's words takes its path's turns around them instead,
            // else one straight run to the shoulder.
            let mut start = at(middle(spot, drawing));
            // A trigger whose words' row crosses its shape: its leader leaves
            // it on that row, level all the way. (Not a bumper, a thin strip
            // whose dot stands in its middle, `seen_middles`.)
            if matches!(spot.button, "LeftTrigger2" | "RightTrigger2") {
                let [_, t, _, b] = spot.part;
                let (top, bottom) = (at([0.0, t])[1], at([0.0, b])[1]);
                let inset = (bottom - top) * 0.2;
                if shelf > top + inset && shelf < bottom - inset {
                    start[1] = shelf;
                }
            }
            // `seen`: past a bumper by its strip as it shows, not by the whole
            // of its box, which is empty under it (`BUMPER_SEEN`).
            let seg_blocked = |from: [f32; 2], to: [f32; 2], seen: bool| {
                (drawing.spots.iter())
                    .filter(|other| other.button != spot.button)
                    .any(|other| {
                        let [l, t, r, b] = other.part;
                        let bumper = matches!(other.button, "LeftTrigger" | "RightTrigger");
                        let b = if seen && bumper {
                            t + (b - t) * BUMPER_SEEN
                        } else {
                            b
                        };
                        // With room around it: a leader that skims a
                        // button reads as pointing at it.
                        let ([x0, y0], [x1, y1]) = (
                            at([l - BUTTON_CLEAR, t - BUTTON_CLEAR]),
                            at([r + BUTTON_CLEAR, b + BUTTON_CLEAR]),
                        );
                        let inside = |[x, y]: [f32; 2]| x > x0 && x < x1 && y > y0 && y < y1;
                        !inside(from) && through_box(from, to, [x0, y0, x1, y1])
                    })
                    // Nor through other callouts' words.
                    || (labels.iter()).any(|other: &Label| {
                        (other.rows.iter())
                            .any(|[l, t, w, h]| through_box(from, to, [*l, *t, l + w, t + h]))
                    })
            };
            let clear = |shape: &[[f32; 2]]| {
                shape
                    .windows(2)
                    .all(|run| !seg_blocked(run[0], run[1], false))
            };
            let toward = (turn - start[0]).signum();
            // Every leader's last bend on one line down the column, the
            // slants beside the words in one band (`ELBOW_REACH`).
            // Every leader's last bend on one line down the column: where
            // the paths end, just outside the drawing.
            let knee_x = end[0];
            // Where its slant would reach past another callout's words or a
            // button from there, its own bend: no wider than the slant's
            // height.
            let own_knee = turn - toward * (shelf - start[1]).abs().min(ELBOW_REACH * line);
            let elbow_at = |knee: f32| {
                let mut elbow = vec![start];
                if (knee - start[0]) * toward > 0.5 && (shelf - start[1]).abs() > 0.5 {
                    elbow.push([knee, start[1]]);
                }
                elbow.extend([[turn, shelf], [shelf_end, shelf]]);
                elbow
            };
            let around_at = |aligned: bool| {
                let mut around = vec![start];
                around.extend(spot.path[1..].iter().map(|point| at(*point)));
                // Its last turn on the column's line of bends, where that is
                // past the turn before it.
                if aligned && around.len() >= 2 {
                    let before = around[around.len() - 2][0];
                    if let Some(last) = around.last_mut()
                        && (knee_x - before) * toward > 0.5
                    {
                        last[0] = knee_x;
                        // At its words' level: level into the icon, no rise at the end.
                        last[1] = shelf;
                    }
                }
                // A trigger's or bumper's first run level, out of the button and
                // past its neighbour, then up or down to its words: no dip from
                // a path drawn for words that stood lower, and no slight slant.
                if let Some(first) = around.get_mut(1)
                    && matches!(
                        spot.button,
                        "LeftTrigger" | "RightTrigger" | "LeftTrigger2" | "RightTrigger2"
                    )
                {
                    first[1] = start[1];
                }
                around.extend([[turn, shelf], [shelf_end, shelf]]);
                around
            };
            let elbow = Some(elbow_at(knee_x))
                .filter(|elbow| clear(elbow))
                .unwrap_or_else(|| elbow_at(own_knee));
            let around = Some(around_at(true))
                .filter(|around| clear(around))
                .unwrap_or_else(|| around_at(false));
            // A long slant ends on the column's line of bends and runs level into
            // the icon from there, as the others leave their buttons level.
            let direct = vec![start, [knee_x, shelf], [turn, shelf], [shelf_end, shelf]];
            // A button whose path steps under its neighbour first (D-pad
            // right under Down, X under A): straight down to that step
            // where nothing is in the way, then level out under the
            // neighbour and the one short slant by its words every leader
            // ends with, crossing the drawing no more than it must.
            let stepped = drawing.drops.contains(&spot.button) && spot.path.len() > 2;
            // Whether a run misses every other button, a round one (face
            // buttons, sticks) by its circle (a box's corners around a round
            // button are empty), with room, but none it starts beside; and
            // every other callout's words.
            let run_clear_by = |from: [f32; 2], to: [f32; 2], room: f32| {
                (drawing.spots.iter())
                    .filter(|other| other.button != spot.button)
                    .all(|other| {
                        let [l, t, r, b] = other.part;
                        let ([x0, y0], [x1, y1]) = (at([l, t]), at([r, b]));
                        if matches!(
                            other.button,
                            "North" | "East" | "West" | "South" | "LeftThumb" | "RightThumb"
                        ) {
                            let centre = [(x0 + x1) / 2.0, (y0 + y1) / 2.0];
                            let radius = (x1 - x0).min(y1 - y0) / 2.0 + room;
                            let near =
                                |[x, y]: [f32; 2]| (x - centre[0]).hypot(y - centre[1]) <= radius;
                            near(from) || point_to_segment(centre, from, to) > radius
                        } else {
                            let grown = [x0 - room, y0 - room, x1 + room, y1 + room];
                            let inside = from[0] > grown[0]
                                && from[0] < grown[2]
                                && from[1] > grown[1]
                                && from[1] < grown[3];
                            inside || !through_box(from, to, grown)
                        }
                    })
                    && !(labels.iter()).any(|other: &Label| {
                        (other.rows.iter())
                            .any(|[l, t, w, h]| through_box(from, to, [*l, *t, l + w, t + h]))
                    })
            };
            let run_clear = |from, to| run_clear_by(from, to, line * DROP_ROOM);
            let via_clear =
                |shape: &[[f32; 2]]| shape.windows(2).all(|run| run_clear(run[0], run[1]));
            // Down to the level its path steps to, or the nearest one that
            // clears every button and word, then slanting straight on to its
            // words: no level run under the drawing.
            let via = stepped
                .then(|| {
                    let step = at(spot.path[1]);
                    let shaped = |level: f32, straight: bool| {
                        let mut via =
                            vec![start, [if straight { start[0] } else { step[0] }, level]];
                        via.extend([[knee_x, shelf], [turn, shelf], [shelf_end, shelf]]);
                        via
                    };
                    let fits = |k: i32| {
                        let via = shaped(step[1] + k as f32 * 2.0, true);
                        (via[1][1] > start[1] && via_clear(&via)).then_some(via)
                    };
                    let search = DROP_SEARCH as i32;
                    (0..=search)
                        .flat_map(|k| [k, -k])
                        .find(|k| fits(*k).is_some())
                        .map(|nearest| {
                            // Its path's own level where that clears: as drawn.
                            if nearest == 0 {
                                return 0;
                            }
                            // Away from whatever it is nearest, a little,
                            // where that still clears.
                            let (below, above) =
                                (fits(nearest + 1).is_some(), fits(nearest - 1).is_some());
                            if below == above {
                                return nearest;
                            }
                            let away = if below { 1 } else { -1 };
                            (1..=DROP_EASE)
                                .map(|step| nearest + away * step)
                                .take_while(|k| fits(*k).is_some())
                                .last()
                                .unwrap_or(nearest)
                        })
                        .and_then(fits)
                        .or_else(|| Some(shaped(step[1], false)).filter(|via| via_clear(via)))
                })
                .flatten();
            // A path of turns whose last is not at its words' level, past it or
            // short of it (X's on the PS5 and Nintendo pads): by its
            // path's turns but the last, moved up or down together to the nearest
            // place from which one slant reaches that level clear of every button
            // and word, and level into the icon.
            let off_level = (around.len().checked_sub(3))
                .is_some_and(|last| (around[last][1] - shelf).abs() > 0.5);
            let eased = (spot.path.len() > 2 && off_level)
                .then(|| {
                    let turns = &spot.path[1..spot.path.len() - 1];
                    let step = at(turns[0]);
                    let search = 2 * DROP_SEARCH as i32;
                    // With room round the buttons, else just clear of them, a
                    // little aside where the gap between two is narrow.
                    let asides = [0.0, 0.01, -0.01, 0.02, -0.02, 0.03, -0.03];
                    let clear_by = |shape: &[[f32; 2]], room: f32| {
                        (shape.windows(2)).all(|run| run_clear_by(run[0], run[1], room))
                    };
                    let shapes: Vec<Vec<[f32; 2]>> = (0..=search)
                        .flat_map(|k| [k, -k])
                        .flat_map(|k| asides.map(|aside| (step[0] + aside * wide, k)))
                        .map(|(across, k)| {
                            let mut shape = vec![start];
                            shape.extend(turns.iter().map(|point| {
                                let [x, y] = at(*point);
                                [x + across - step[0], y + k as f32 * 2.0]
                            }));
                            shape.extend([[knee_x, shelf], [turn, shelf], [shelf_end, shelf]]);
                            shape
                        })
                        .filter(|shape| {
                            let last = shape[turns.len()];
                            (shape[1][1] - start[1]) * (shelf - last[1]) > 0.0
                        })
                        .collect();
                    ([line * DROP_ROOM, 1.0].iter())
                        .find_map(|room| shapes.iter().find(|shape| clear_by(shape, *room)))
                        .cloned()
                })
                .flatten();
            let is_eased = eased.is_some();
            let around = eased.unwrap_or(around);
            // The triggers and bumpers by their paths first, which mirror
            // across the controller, so that each pair's leaders mirror
            // whatever stands near one of them.
            let shoulder = matches!(
                spot.button,
                "LeftTrigger" | "RightTrigger" | "LeftTrigger2" | "RightTrigger2"
            );
            // A button nearly level with its words: one level run to them,
            // not a slant too short to read as one (a kink by the words).
            let level = vec![start, [shelf_end, start[1]]];
            let nearly_level = (shelf - start[1]).abs() <= line * KINK_SNAP;
            let stick = matches!(spot.button, "LeftThumb" | "RightThumb");
            // A trigger's last way: level to beside its words, then straight
            // up to them (past another callout's words that reach near).
            let upright = vec![start, [turn, start[1]], [turn, shelf], [shelf_end, shelf]];
            let slants = drawing.slants.contains(&spot.button);
            let slant_clear = slants
                && direct
                    .windows(2)
                    .all(|run| !seg_blocked(run[0], run[1], true));
            let order = if slants {
                [Some(&direct), Some(&around), Some(&elbow)]
            } else if shoulder || stick {
                [Some(&around), Some(&elbow), Some(&direct)]
            } else {
                [via.as_ref(), Some(&elbow), Some(&around)]
            };
            let leader = (nearly_level.then_some(&level).into_iter())
                .chain(order.into_iter().flatten())
                .chain((!shoulder).then_some(&direct))
                .chain(shoulder.then_some(&upright))
                .find(|shape| {
                    via.as_ref().is_some_and(|via| std::ptr::eq(*shape, via))
                        || (slant_clear && std::ptr::eq(*shape, &direct))
                        || (is_eased && std::ptr::eq(*shape, &around))
                        || clear(shape)
                })
                .unwrap_or(&around)
                .clone();
            arounds.push((labels.len(), around));
            labels.push(Label {
                button: spot.button,
                side,
                accent: callout.whole_accent(),
                preset: callout.whole_preset(),
                rect: [words_left, top, widest, tall(&lines, line, small_line)],
                rows: rows_of(
                    &lines,
                    words_left,
                    widest,
                    top,
                    (line, small_line),
                    leftward,
                ),
                icon,
                lines: placed(lines, words_left, widest, top, (line, small_line), leftward),
                leader,
            });
        }
    }
    // A trigger's rise to its words clear of its bumper's picture beside
    // them, by `ICON_CLEAR`: its bend moves toward the drawing until it is
    // (on both sides alike, so the two still mirror).
    for trigger in ["LeftTrigger2", "RightTrigger2"] {
        let bumper = if trigger == "LeftTrigger2" {
            "LeftTrigger"
        } else {
            "RightTrigger"
        };
        let Some(icon) = (labels.iter())
            .find(|label| label.button == bumper)
            .map(|label| label.icon)
        else {
            continue;
        };
        let words: Vec<[f32; 4]> = (labels.iter())
            .filter(|label| label.button != trigger)
            .flat_map(|label| label.rows.iter().copied())
            .collect();
        let Some(label) = labels.iter().find(|label| label.button == trigger) else {
            continue;
        };
        let count = label.leader.len();
        if count < 3 {
            continue;
        }
        let grown = [
            icon[0] - ICON_CLEAR,
            icon[1] - ICON_CLEAR,
            icon[0] + icon[2] + ICON_CLEAR,
            icon[1] + icon[3] + ICON_CLEAR,
        ];
        let turn = label.leader[count - 2];
        let toward = if trigger == "LeftTrigger2" { 1.0 } else { -1.0 };
        // Never into any callout's words (`rows`) on the way.
        let near_words = |knee: [f32; 2]| {
            words.iter().any(|[l, t, w, h]| {
                through_box(knee, turn, [l - GAP, t - GAP, l + w + GAP, t + h + GAP])
            })
        };
        let mut knee = label.leader[count - 3];
        for _ in 0..40 {
            if !through_box(knee, turn, grown) {
                break;
            }
            let next = [knee[0] + toward, knee[1]];
            if near_words(next) {
                break;
            }
            knee = next;
        }
        if let Some(label) = labels.iter_mut().find(|label| label.button == trigger) {
            label.leader[count - 3] = knee;
        }
    }

    unbent(&mut labels, &arounds);
    // The triggers' leaders mirror: where one rises straight to its
    // words (`upright`), so does the other.
    let upright = |leader: &[[f32; 2]]| {
        let count = leader.len();
        count == 4
            && (leader[1][0] - leader[2][0]).abs() < 0.01
            && (leader[0][1] - leader[1][1]).abs() < 0.01
    };
    let risers: Vec<bool> = ["LeftTrigger2", "RightTrigger2"]
        .iter()
        .map(|button| {
            (labels.iter()).any(|label| label.button == *button && upright(&label.leader))
        })
        .collect();
    if risers[0] != risers[1] {
        for label in labels
            .iter_mut()
            .filter(|label| matches!(label.button, "LeftTrigger2" | "RightTrigger2"))
        {
            let count = label.leader.len();
            if count >= 3 && !upright(&label.leader) {
                let (start, turn, last) = (
                    label.leader[0],
                    label.leader[count - 2],
                    label.leader[count - 1],
                );
                label.leader = vec![start, [turn[0], start[1]], turn, last];
            }
        }
    }
    // Each side leader ends in its picture's middle, and the picture
    // stands on the line's end: the line meets it in the middle and
    // nothing of it shows past the picture.
    for label in labels.iter_mut().filter(|label| label.side != Side::Top) {
        let tip = label.icon[0] + label.icon[2] / 2.0;
        let count = label.leader.len();
        if count >= 3 && (label.leader[count - 1][1] - label.leader[count - 2][1]).abs() < 0.5 {
            label.leader.pop();
            // A straight rise stays straight: its foot moves with it.
            if count >= 4 && (label.leader[count - 3][0] - label.leader[count - 2][0]).abs() < 0.01
            {
                label.leader[count - 3][0] = tip;
            }
            label.leader[count - 2][0] = tip;
        } else if count == 2 {
            label.leader[1][0] = tip;
        }
        if let Some(last) = label.leader.last() {
            label.icon[1] = last[1] - label.icon[3] / 2.0;
        }
    }
    if plumb {
        plumbed(&mut labels);
    }
    let plan = Plan {
        pad: [left, pad_top, wide, wide * drawing.high],
        size,
        line,
        labels,
    };
    // A top callout's words may reach over a column's, which the columns'
    // room does not count.
    let fault = faults(&plan, rect);
    fits &= fault.is_ok();
    Some((plan, fits, full))
}

/// Whether a laid line is a situation's, drawn smaller (`Piece::small`).
fn is_small(pieces: &[Piece]) -> bool {
    pieces.first().is_some_and(|piece| piece.small)
}

/// How tall `lines` stand: a line of the button's own `line` high, and a
/// situation's `small_line`.
fn tall(lines: &[Laid], line: f32, small_line: f32) -> f32 {
    (lines.iter())
        .map(|(pieces, _)| if is_small(pieces) { small_line } else { line })
        .sum()
}

/// The box of each of `lines` as `placed` puts them.
fn rows_of(
    lines: &[Laid],
    left: f32,
    widest: f32,
    top: f32,
    (line, small_line): (f32, f32),
    ending: bool,
) -> Vec<[f32; 4]> {
    let mut down = top;
    (lines.iter())
        .map(|(pieces, wide)| {
            let at = down;
            let high = if is_small(pieces) { small_line } else { line };
            down += high;
            let start = if ending { left + widest - wide } else { left };
            [start, at, *wide, high]
        })
        .collect()
}

/// Whether two callouts' lines come nearer side by side than `GAP`: a top
/// callout's words ending where a column's begin read as one ("With LB:
/// Quick saveAttack" at 800x600).
fn rows_meet(one: &[[f32; 4]], two: &[[f32; 4]]) -> bool {
    one.iter().any(|a| {
        two.iter().any(|b| {
            a[0] < b[0] + b[2] + GAP
                && b[0] < a[0] + a[2] + GAP
                && a[1] < b[1] + b[3]
                && b[1] < a[1] + a[3]
        })
    })
}

/// `lines` placed from `top` down in a box `widest` wide at `left`: at its
/// right edge when the words end at their shelf (`ending`), else at its
/// left edge.
fn placed(
    lines: Vec<Laid>,
    left: f32,
    widest: f32,
    top: f32,
    (line, small_line): (f32, f32),
    ending: bool,
) -> Vec<(f32, Vec<Piece>)> {
    let mut down = top;
    lines
        .into_iter()
        .map(|(pieces, wide)| {
            let at = down;
            down += if is_small(&pieces) { small_line } else { line };
            let start = if ending { left + widest - wide } else { left };
            let pieces = pieces
                .into_iter()
                .map(|piece| Piece {
                    left: start + piece.left,
                    ..piece
                })
                .collect();
            (at, pieces)
        })
        .collect()
}

/// The size a piece of a callout's words is drawn at: the plan's, or a
/// situation's smaller (`SMALL`).
pub fn piece_size(plan: &Plan, piece: &Piece) -> f32 {
    if piece.small {
        plan.size * SMALL
    } else {
        plan.size
    }
}

/// The height of the line a piece stands on, as its size has it.
fn piece_line(plan: &Plan, piece: &Piece) -> f32 {
    if piece.small {
        plan.line * LEADING * SMALL
    } else {
        plan.line
    }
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
        // The lit callout is washed in the presets' colour (`preset_colour`),
        // its words in their own colours: not gold, which says a change is
        // not yet saved.
        let lit_colour = preset_colour(words_colour);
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
        // colour (`inks`). The lit one's button is filled with the presets' colour,
        // with its own lines dark on the fill.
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
                // A D-pad arm's own texture is filled, as its fill is (a
                // changed arm is coloured whole): over the fill it would hide
                // it, so a lit arm is the fill alone.
                if !spot.button.starts_with("DPad") {
                    draw(button_texture(spot.button, kind), rgba(dark, 1.0));
                }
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
                // A wash behind its words, strongest by the controller and
                // fading away from it: across for a column's callout, up
                // for one over the controller. Faint enough that the words
                // keep their own colours.
                let [l, t, w, h] = label.rect;
                let [across, down] = LIT_REACH;
                let rect = [l - across, t - down, w + 2.0 * across, h + 2.0 * down];
                let (name, uv) = match label.side {
                    Side::Right => (FADE, [0.0, 0.0, 1.0, 1.0]),
                    Side::Left => (FADE, [1.0, 0.0, 0.0, 1.0]),
                    Side::Top => (FADE_UP, [0.0, 0.0, 1.0, 1.0]),
                };
                if let Some(fade) =
                    (painter.textures).texture(Source::Campaign, &format!("{PREFIX}{name}"))
                {
                    out.quads.push(Quad {
                        uv,
                        ..Quad::image(rect, fade, rgba(lit_colour, LIT_WASH))
                    });
                }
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
            // Its button's picture by its header, as the hint bar shows
            // the buttons, so that it says at once which button it is.
            if let Some(id) = (painter.textures).texture(
                Source::Campaign,
                &crate::icons::pad_texture(kind.key(), label.button),
            ) {
                out.quads
                    .push(Quad::image(label.icon, id, [1.0, 1.0, 1.0, seen]));
            }
            for ((top, pieces), inks) in label.lines.iter().zip(&ink.pieces) {
                // The header underlined, in its words' colour, a little faint:
                // it stands apart from the lines under it.
                if std::ptr::eq(pieces, &label.lines[0].1)
                    && let (Some(first), Some(last), Some(ink)) =
                        (pieces.first(), pieces.last(), inks.first())
                {
                    let wide = Fonts {
                        painter: &mut *painter,
                        font: &font,
                    }
                    .width(piece_size(&plan, last), &last.words);
                    let under = *top + piece_line(&plan, first) * 0.95;
                    let [r, g, b, a] = ink.colour;
                    out.quads.push(Quad::solid(
                        [first.left, under, last.left + wide - first.left, 1.0],
                        [r, g, b, a * 0.7],
                    ));
                }
                for (piece, ink) in pieces.iter().zip(inks) {
                    if ink.chip {
                        let wide = Fonts {
                            painter: &mut *painter,
                            font: &font,
                        }
                        .width(piece_size(&plan, piece), &piece.words);
                        let [across, down] = CHIP_REACH;
                        out.quads.push(Quad::solid(
                            [
                                piece.left - across,
                                *top - down,
                                wide + 2.0 * across,
                                piece_line(&plan, piece) + 2.0 * down,
                            ],
                            rgba(dark, 1.0),
                        ));
                    }
                    // Room to spare at the right, so that no rounding of
                    // the words' width wraps them.
                    let rect = [piece.left, *top, 4096.0, piece_line(&plan, piece)];
                    painter.text_sized(
                        (&font, piece_size(&plan, piece)),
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
            if rows_meet(&label.rows, &other.rows) {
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
                    let apart = (point_to_segment(one[0], two[0], two[1]))
                        .min(point_to_segment(one[1], two[0], two[1]))
                        .min(point_to_segment(two[0], one[0], one[1]))
                        .min(point_to_segment(two[1], one[0], one[1]));
                    if label.side == other.side && apart < RUN_TOGETHER {
                        return Err(format!(
                            "{}'s and {}'s leaders run together",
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
            for [l, t, w, h] in other.rows.iter().copied() {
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
    }
    Ok(())
}

/// Every texture is made and inked, and no two leaders' paths cross
/// inside the controller.
pub(crate) fn probe() -> Result<String, String> {
    let names = [BODY, FILL, BAR, FADE, FADE_UP]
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
    // Made ahead on another thread, each texture is the one made now,
    // and is taken by the first that asks for it.
    prepare(Kind::Ps4);
    let all_made = || {
        AHEAD.lock().ok().and_then(|ahead| {
            let (_, kept) = ahead.as_ref()?;
            Some(kept.len() == 2 + 2 * spots(Kind::Ps4).len())
        })
    };
    let began = std::time::Instant::now();
    while all_made() != Some(true) {
        if began.elapsed() > std::time::Duration::from_secs(30) {
            return Err("the textures made ahead were not all made in 30 s".into());
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let ahead_body = made(&body_texture(Kind::Ps4), false);
    let taken = AHEAD
        .lock()
        .ok()
        .and_then(|ahead| Some(ahead.as_ref()?.1.contains_key(&body_texture(Kind::Ps4))));
    if ahead_body.is_none()
        || ahead_body != made_now(&body_texture(Kind::Ps4))
        || taken != Some(false)
    {
        return Err(format!(
            "the body made ahead is not the one made now, or was kept (kept {taken:?})"
        ));
    }
    // The Xbox drawing is the one it always was: its textures hash to
    // what they did before the other drawings came.
    // In the order its table first had, every button of it hashed.
    let mut listed: Vec<&str> = XBOX_TEXTURES.to_vec();
    let mut buttons: Vec<&str> = SPOTS.iter().map(|spot| spot.button).collect();
    listed.sort_unstable();
    buttons.sort_unstable();
    if listed != buttons {
        return Err(format!(
            "the Xbox textures hashed {listed:?} are not its buttons {buttons:?}"
        ));
    }
    let mut hash: u64 = 0xcbf29ce484222325;
    let xbox = [BODY, FILL]
        .into_iter()
        .map(String::from)
        .chain(XBOX_TEXTURES.iter().flat_map(|button| {
            let name = button.to_ascii_lowercase();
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
        "{count} textures made, each inked; the Xbox drawing unchanged, the shared table's the same byte for byte; {} drawings, each with its own spots for the {} buttons, whose paths never cross",
        Kind::ALL.len() + 1,
        SPOTS.len()
    ))
}

/// The hash of the Xbox drawing's textures (`probe`), as they were made
/// before the other pads' drawings came.
const XBOX_HASH: u64 = 0x49e9_3052_5b25_1458;
/// The Xbox buttons' textures in the order `XBOX_HASH` hashes them: its
/// table's first order (A now stands before X in the table, its
/// leaders ending in order down the column).
const XBOX_TEXTURES: [&str; 16] = [
    "LeftTrigger2",
    "LeftTrigger",
    "LeftThumb",
    "DPadUp",
    "DPadLeft",
    "DPadDown",
    "DPadRight",
    "RightTrigger2",
    "RightTrigger",
    "North",
    "East",
    "West",
    "South",
    "RightThumb",
    "Select",
    "Start",
];

/// Where a button's leader begins: at the middle of the button or stick
/// itself, not its edge (`seen_middles`).
fn middle(spot: &Spot, drawing: &Drawing) -> [f32; 2] {
    (drawing.middles.iter())
        .find(|(button, _)| *button == spot.button)
        .map_or_else(|| boxed_middle(spot), |(_, at)| *at)
}

/// The middle of a button's own texture (`Spot::part`).
fn boxed_middle(spot: &Spot) -> [f32; 2] {
    let [l, t, r, b] = spot.part;
    [(l + r) / 2.0, (t + b) / 2.0]
}

/// The middle of each button of the pad `kind` as it shows: a round
/// button's or stick's is its texture's middle, but a bumper is a curved
/// band and a trigger shows only above its bumper, so that their boxes'
/// middles fall beside them. Theirs is the point deepest inside what shows
/// of them (the band's middle line, the trigger's top), nearest the middle
/// of what shows. Worked out once a kind.
fn seen_middles(kind: Kind) -> &'static [(&'static str, [f32; 2])] {
    type Made = (Kind, &'static [(&'static str, [f32; 2])]);
    static MADE: std::sync::Mutex<Vec<Made>> = std::sync::Mutex::new(Vec::new());
    let mut made = MADE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some((_, middles)) = made.iter().find(|(at, _)| *at == kind) {
        return middles;
    }
    let art = pad_shapes::art(kind);
    const SHOULDERS: [&str; 4] = [
        "LeftTrigger",
        "RightTrigger",
        "LeftTrigger2",
        "RightTrigger2",
    ];
    const STEPS: usize = 64;
    let middles: Vec<(&'static str, [f32; 2])> = (spots(kind).iter())
        .map(|spot| {
            let boxed = boxed_middle(spot);
            if !SHOULDERS.contains(&spot.button) {
                return (spot.button, boxed);
            }
            let [l, t, r, b] = spot.part;
            // A bumper's strip can run on under its texture's box (the
            // Steam Controller's): looked for as far again below it.
            let b = if matches!(spot.button, "LeftTrigger" | "RightTrigger") {
                b + (b - t)
            } else {
                b
            };
            let mut inside = Vec::new();
            for i in 0..=STEPS {
                for j in 0..=STEPS {
                    let p = [
                        l + (r - l) * i as f32 / STEPS as f32,
                        t + (b - t) * j as f32 / STEPS as f32,
                    ];
                    // Only where it shows: a bumper's part behind its trigger
                    // (the Steam Controller's) is not where it is seen.
                    let trigger = match spot.button {
                        "LeftTrigger" => Some("LeftTrigger2"),
                        "RightTrigger" => Some("RightTrigger2"),
                        _ => None,
                    };
                    let hidden = trigger
                        .and_then(|trigger| art.solid(trigger, p))
                        .is_some_and(|out| out < 0.0);
                    if let Some(out) = art.solid(spot.button, p)
                        && out < 0.0
                        && !hidden
                    {
                        inside.push((p, -out));
                    }
                }
            }
            if inside.is_empty() {
                return (spot.button, boxed);
            }
            let count = inside.len() as f32;
            let centre = [
                inside.iter().map(|(p, _)| p[0]).sum::<f32>() / count,
                inside.iter().map(|(p, _)| p[1]).sum::<f32>() / count,
            ];
            // A bumper, a thin strip (curved on the Steam Controller, whose
            // middle of mass falls off the strip): across at its middle, and
            // down the middle of the strip there.
            if matches!(spot.button, "LeftTrigger" | "RightTrigger") {
                // Halfway between its two ends: the strip's mass gathers
                // where it curves down the side, which pulls its mean out.
                let (least, most) = (inside.iter()).fold((f32::MAX, f32::MIN), |(a, b), (p, _)| {
                    (a.min(p[0]), b.max(p[0]))
                });
                let across = (least + most) / 2.0;
                let step = (r - l) / STEPS as f32;
                let across = (inside.iter())
                    .map(|(p, _)| p[0])
                    .min_by(|a, b| (a - across).abs().total_cmp(&(b - across).abs()))
                    .unwrap_or(across);
                let column: Vec<f32> = (inside.iter())
                    .filter(|(p, _)| (p[0] - across).abs() <= step / 2.0 + 1e-6)
                    .map(|(p, _)| p[1])
                    .collect();
                if let (Some(top), Some(bottom)) = (
                    column.iter().copied().reduce(f32::min),
                    column.iter().copied().reduce(f32::max),
                ) {
                    return (spot.button, [across, (top + bottom) / 2.0]);
                }
            }
            let deepest = inside.iter().map(|(_, deep)| *deep).fold(0.0, f32::max);
            let near = |p: [f32; 2]| (p[0] - centre[0]).powi(2) + (p[1] - centre[1]).powi(2);
            let at = (inside.iter())
                .filter(|(_, deep)| *deep >= deepest * 0.7)
                .map(|(p, _)| *p)
                .min_by(|a, b| near(*a).total_cmp(&near(*b)))
                .unwrap_or(boxed);
            (spot.button, at)
        })
        .collect();
    let leaked: &'static [(&'static str, [f32; 2])] = Box::leak(middles.into_boxed_slice());
    made.push((kind, leaked));
    leaked
}

/// Whether the straight run from `a` to `b` passes through the box
/// `[left, top, right, bottom]` (its inside, not along an edge).
/// The distance from a point to a segment.
fn point_to_segment(point: [f32; 2], from: [f32; 2], to: [f32; 2]) -> f32 {
    let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
    let long = dx * dx + dy * dy;
    let along = if long > 0.0 {
        (((point[0] - from[0]) * dx + (point[1] - from[1]) * dy) / long).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (point[0] - from[0] - along * dx).hypot(point[1] - from[1] - along * dy)
}

fn through_box(a: [f32; 2], b: [f32; 2], [x0, y0, x1, y1]: [f32; 4]) -> bool {
    let (mut low, mut high) = (0.0f32, 1.0f32);
    let d = [b[0] - a[0], b[1] - a[1]];
    for (step, from, least, most) in [(d[0], a[0], x0, x1), (d[1], a[1], y0, y1)] {
        if step.abs() < 1e-6 {
            if from <= least || from >= most {
                return false;
            }
        } else {
            let (mut t0, mut t1) = ((least - from) / step, (most - from) / step);
            if t0 > t1 {
                std::mem::swap(&mut t0, &mut t1);
            }
            low = low.max(t0);
            high = high.min(t1);
        }
    }
    low < high
}

/// How far apart two leaders keep at the least, else one takes its
/// path's turns (`unbent`): leaders that touch read as one.
const LEADERS_APART: f32 = 3.0;

/// The room a do-leader keeps from other buttons, in the controller's
/// units (`Spot::part` boxes).
const BUTTON_CLEAR: f32 = 0.012;

/// How far down its box a bumper's strip shows: its box has the strip's bend
/// round the body too, and nothing under the strip at its outer end.
const BUMPER_SEEN: f32 = 0.6;

/// Whether a leader passes the level of its words on its way and turns back to
/// it: its last bend a dip or a hump that serves nothing.
pub fn doubles_back(leader: &[[f32; 2]]) -> bool {
    let rises: Vec<f32> = (leader.windows(2))
        .map(|run| run[1][1] - run[0][1])
        .filter(|rise| rise.abs() > 1.0)
        .collect();
    rises.windows(2).any(|pair| pair[0] * pair[1] < 0.0)
}

/// How near two leaders of one side may come and still read as two
/// (`faults`).
const RUN_TOGETHER: f32 = 1.0;

/// Leaders that cross or come within `LEADERS_APART` of another, each
/// taken by its path's turns instead (`arounds`, by label), the lower of
/// the two first, until none do or none is left to change.
fn unbent(labels: &mut [Label], arounds: &[(usize, Vec<[f32; 2]>)]) {
    let near = |one: &[[f32; 2]], two: &[[f32; 2]]| {
        (one.windows(2)).any(|a| {
            (two.windows(2)).any(|b| {
                crossing(a[0], a[1], b[0], b[1])
                    || to_segment(a[0], b[0], b[1])
                        .min(to_segment(a[1], b[0], b[1]))
                        .min(to_segment(b[0], a[0], a[1]))
                        .min(to_segment(b[1], a[0], a[1]))
                        < LEADERS_APART
            })
        })
    };
    let mut changed = vec![false; labels.len()];
    loop {
        let mut swap = None;
        'pairs: for (one, two) in
            (0..labels.len()).flat_map(|a| (a + 1..labels.len()).map(move |b| (a, b)))
        {
            if near(&labels[one].leader, &labels[two].leader) {
                for at in [two, one] {
                    if !changed[at] && arounds.iter().any(|(label, _)| *label == at) {
                        swap = Some(at);
                        break 'pairs;
                    }
                }
            }
        }
        let Some(at) = swap else {
            return;
        };
        changed[at] = true;
        if let Some((_, around)) = arounds.iter().find(|(label, _)| *label == at) {
            labels[at].leader = around.clone();
        }
    }
}

/// How far under the bend of the bumper's leader a slanting one ends, in
/// lines of words (`planned`).
const SLANT_UNDER: f32 = 0.8;

/// How far across a leader's slant by its words reaches at most, in
/// lines of words.
const ELBOW_REACH: f32 = 3.0;
/// The room a trigger's leader keeps from its bumper's picture.
const ICON_CLEAR: f32 = 4.0;
/// The room a straight drop (D-pad right's, X's) keeps from other
/// buttons, in lines.
const DROP_ROOM: f32 = 0.2;
/// How far, in steps of two pixels, a straight drop looks above and below
/// its path's level for one that clears everything.
const DROP_SEARCH: usize = 24;
/// How many more two-pixel steps a drop's level moves away from what it
/// is nearest.
const DROP_EASE: i32 = 3;

/// How far, in lines, a button may stand above or below its words' shelf
/// for its leader to run level to them (`planned`).
const KINK_SNAP: f32 = 0.4;

/// A callout's button picture's height, of its header's line
/// (`Label::icon`), as the hint bar draws the buttons (`icons::pad_icon`).
const ICON: f32 = 1.15;

/// How wide `button`'s picture stands beside a header of `line`: the
/// bumpers' and triggers' pictures are half as wide again
/// (`icons::pad_icon`).
fn icon_wide(button: &str, line: f32) -> f32 {
    let share = if matches!(
        button,
        "LeftTrigger" | "RightTrigger" | "LeftTrigger2" | "RightTrigger2"
    ) {
        1.5
    } else {
        1.0
    };
    line * ICON * share
}
