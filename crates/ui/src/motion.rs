//! How the graphics menu's datapad moves in and out during play
//! (https://github.com/kjk-engine/roadmap/issues/27), as decided on 6
//! December 2026. Every other change of screen is a cut.
//!
//! - Arriving takes 540 ms. The page it opens from fades out over the
//!   first 160 ms. The datapad slides in from the left over 280 ms from
//!   60 ms, and slows down as it arrives. Its screen then powers on like an
//!   old tube over 260 ms from 280 ms: a bright dot, then a bright line
//!   across the screen, then the menu opening from that line.
//! - Going back to the options page takes 410 ms. The screen powers off
//!   over 170 ms, the datapad slides out over 200 ms from 150 ms, and the
//!   options page fades in over 160 ms from 250 ms.
//! - Quitting to play takes 470 ms. The screen powers off and the datapad
//!   slides out as when going back. The camera moves back to the middle
//!   over 260 ms from 150 ms, and the HUD fades in over 140 ms from
//!   330 ms. Play resumes at the end.
//!
//! The timings and the easing curves are those of the flow page, an
//! animated mock-up of the menus that the owner approved with the
//! decisions of https://github.com/kjk-engine/roadmap/issues/27#issuecomment-7445248423.

use crate::draw::{DrawList, Quad};

/// One of the datapad's moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    /// The datapad arrives. `from_page` when what fades out is the
    /// full-screen page it replaces (View in Game), rather than the screen
    /// under it in the stack (the options page).
    Arrive { from_page: bool },
    /// The datapad leaves for the options page under it.
    ToMenu,
    /// The datapad leaves and every menu closes.
    ToPlay,
}

impl Move {
    /// How long the move takes, in seconds.
    pub fn length(self) -> f32 {
        match self {
            Move::Arrive { .. } => 0.54,
            Move::ToMenu => 0.41,
            Move::ToPlay => 0.47,
        }
    }

    /// Whether the screen that moves closes when the move ends.
    pub fn closes(self) -> bool {
        matches!(self, Move::ToMenu | Move::ToPlay)
    }
}

/// How the moving datapad and what is around it are drawn at one moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Motion {
    pub kind: Move,
    /// How far the datapad has slid out to the left: 0 in its place, 1
    /// out of the window with its shadow.
    pub out: f32,
    /// The opacity of the page drawn over the datapad: the page it
    /// arrives from, or the options page it leaves for.
    pub page: f32,
    /// The menu inside the datapad's screen: the share of the screen's
    /// width and height it is squashed to, about the screen's middle, how
    /// many times brighter it is drawn, and its opacity.
    pub squash: [f32; 2],
    pub bright: f32,
    pub shown: f32,
    /// The share of the docked datapad's width that the world beside it
    /// stays moved by: 1 beside the datapad, 0 back in the middle.
    pub beside: f32,
    /// The HUD's opacity.
    pub hud: f32,
}

impl Motion {
    /// Whether the camera is moving, so the world must be drawn each frame
    /// rather than kept as a still.
    pub fn live(&self) -> bool {
        self.beside < 1.0
    }
}

/// The datapad's motion `t` seconds into `kind`.
pub fn at(kind: Move, t: f32) -> Motion {
    let mut motion = Motion {
        kind,
        out: 0.0,
        page: 0.0,
        squash: [1.0, 1.0],
        bright: 1.0,
        shown: 1.0,
        beside: 1.0,
        hud: 0.0,
    };
    let screen = match kind {
        Move::Arrive { .. } => {
            motion.page = 1.0 - span(t, 0.0, 0.16);
            motion.out = 1.0 - eased(OUT, span(t, 0.06, 0.28));
            tube(&POWER_ON, eased(EASE_OUT, span(t, 0.28, 0.26)))
        }
        Move::ToMenu | Move::ToPlay => {
            motion.out = eased(IN, span(t, 0.15, 0.2));
            if kind == Move::ToMenu {
                motion.page = span(t, 0.25, 0.16);
            } else {
                motion.beside = 1.0 - eased(PAN, span(t, 0.15, 0.26));
                motion.hud = span(t, 0.33, 0.14);
            }
            tube(&POWER_OFF, span(t, 0.0, 0.17))
        }
    };
    (motion.shown, motion.squash, motion.bright) = screen;
    motion
}

/// How far, from 0 to 1, a part that starts `delay` seconds in and lasts
/// `length` seconds is at `t` seconds.
fn span(t: f32, delay: f32, length: f32) -> f32 {
    ((t - delay) / length).clamp(0.0, 1.0)
}

/// The easing curves, as CSS's `cubic-bezier`: the datapad sliding in
/// slows down, sliding out speeds up, the camera speeds up then slows
/// down, and the screen powering on slows down.
const OUT: [f32; 4] = [0.16, 0.84, 0.3, 1.0];
const IN: [f32; 4] = [0.6, 0.0, 0.9, 0.4];
const PAN: [f32; 4] = [0.4, 0.0, 0.2, 1.0];
const EASE_OUT: [f32; 4] = [0.0, 0.0, 0.58, 1.0];

/// The curve `[x1, y1, x2, y2]` at `x`, from 0 to 1.
fn eased([x1, y1, x2, y2]: [f32; 4], x: f32) -> f32 {
    if x <= 0.0 || x >= 1.0 {
        return x.clamp(0.0, 1.0);
    }
    let bezier = |a: f32, b: f32, s: f32| {
        let r = 1.0 - s;
        3.0 * r * r * s * a + 3.0 * r * s * s * b + s * s * s
    };
    // The curve's x rises with s, so halving finds the s of `x`.
    let (mut low, mut high) = (0.0_f32, 1.0_f32);
    for _ in 0..24 {
        let mid = (low + high) / 2.0;
        if bezier(x1, x2, mid) < x {
            low = mid;
        } else {
            high = mid;
        }
    }
    bezier(y1, y2, (low + high) / 2.0)
}

/// A moment of the screen powering on or off: how far through it is, and
/// the menu's opacity, its squash across and down, and its brightness.
type Frame = (f32, f32, [f32; 2], f32);

const DOT: [f32; 2] = [0.02, 0.004];
const LINE: [f32; 2] = [1.0, 0.004];
const WHOLE: [f32; 2] = [1.0, 1.0];
const POWER_ON: [Frame; 4] = [
    (0.0, 0.0, DOT, 6.0),
    (0.01, 1.0, DOT, 6.0),
    (0.35, 1.0, LINE, 6.0),
    (1.0, 1.0, WHOLE, 1.0),
];
const POWER_OFF: [Frame; 4] = [
    (0.0, 1.0, WHOLE, 1.0),
    (0.6, 1.0, LINE, 5.0),
    (0.98, 1.0, DOT, 5.0),
    (1.0, 0.0, DOT, 5.0),
];

/// The screen `p` of the way through `frames`, each value straight
/// between the moments either side.
fn tube(frames: &[Frame], p: f32) -> (f32, [f32; 2], f32) {
    let next = frames
        .iter()
        .position(|frame| frame.0 >= p)
        .unwrap_or(frames.len() - 1);
    let (a, b) = (frames[next.saturating_sub(1)], frames[next]);
    let k = if b.0 > a.0 {
        (p - a.0) / (b.0 - a.0)
    } else {
        1.0
    };
    let mix = |a: f32, b: f32| a + (b - a) * k.clamp(0.0, 1.0);
    (
        mix(a.1, b.1),
        [mix(a.2[0], b.2[0]), mix(a.2[1], b.2[1])],
        mix(a.3, b.3),
    )
}

/// How far the datapad slides to be out of the window, as a share of its
/// layout's width: the body and the shadow it throws to its right.
const HIDDEN: f32 = 1.06;

/// The datapad's layer `list` drawn as `motion` has it: the menu inside its
/// screen squashed, brightened and faded, with a glow in the colour of its
/// words while it is a dot or a line, then the whole layer slid to the left.
pub fn place(list: &mut DrawList, motion: &Motion) {
    if let Some(glass) = list.glass {
        let [left, top, width, height] = glass.rect;
        let middle = [left + width / 2.0, top + height / 2.0];
        let [across, down] = motion.squash;
        let squash = |[x, y, w, h]: [f32; 4]| {
            [
                middle[0] + (x - middle[0]) * across,
                middle[1] + (y - middle[1]) * down,
                w * across,
                h * down,
            ]
        };
        let to = glass.quads.1.min(list.quads.len());
        for quad in &mut list.quads[glass.quads.0.min(to)..to] {
            quad.rect = squash(quad.rect);
            quad.clip = quad.clip.map(squash);
            for channel in &mut quad.color[..3] {
                *channel *= motion.bright;
            }
            quad.color[3] *= motion.shown;
        }
        // The glow fades as soon as the line opens, so the opening menu
        // shows its own brightened words, not a band of colour.
        let line = (1.0 - down).max(0.0).powi(16);
        let glow = GLOW * motion.shown * line * ((motion.bright - 1.0) / 5.0).clamp(0.0, 1.0);
        if glow > 0.0 {
            list.quads.insert(
                to,
                Quad::solid(
                    squash(glass.rect),
                    [glass.glow[0], glass.glow[1], glass.glow[2], glow],
                ),
            );
        }
    }
    let by = -motion.out * list.size.0 * HIDDEN;
    for quad in &mut list.quads {
        quad.rect[0] += by;
        if let Some(clip) = &mut quad.clip {
            clip[0] += by;
        }
    }
}

/// The glow's opacity over the menu squashed to a dot or a line, at six
/// times its brightness. The flow page's line is thin and dim, because it
/// is the whole menu, mostly dark, squashed into a few pixels.
const GLOW: f32 = 0.45;

/// Every quad of `list` drawn at `opacity` of its own.
pub fn fade(list: &mut DrawList, opacity: f32) {
    for quad in &mut list.quads {
        quad.color[3] *= opacity;
    }
}

/// `list` with every quad drawn at `opacity` of its own.
pub fn faded(list: &DrawList, opacity: f32) -> DrawList {
    let mut list = list.clone();
    fade(&mut list, opacity);
    list
}

/// Whether the motion's parts start, end and pass where the flow page has
/// them, as a list of faults.
pub fn faults() -> Vec<String> {
    let mut faults = Vec::new();
    let mut want = |what: &str, ok: bool| {
        if !ok {
            faults.push(what.to_string());
        }
    };
    let arrive = Move::Arrive { from_page: false };
    let start = at(arrive, 0.0);
    want(
        "arriving starts with the page whole, the datapad out and its screen dark",
        start.page == 1.0 && start.out == 1.0 && start.shown == 0.0,
    );
    let middle = at(arrive, 0.2);
    want(
        "at 200 ms the page is gone, the datapad most of the way in and its screen still dark",
        middle.page == 0.0 && middle.out < 0.2 && middle.out > 0.0 && middle.shown == 0.0,
    );
    let line = at(arrive, 0.28 + 0.26 * 0.15);
    want(
        "early in the screen's power on the menu is a bright line or dot",
        line.squash[1] < 0.05 && line.bright > 5.0 && line.shown == 1.0,
    );
    let end = at(arrive, arrive.length());
    want(
        "arriving ends with the datapad in place and the menu whole",
        end.out == 0.0 && end.page == 0.0 && end.squash == WHOLE && end.bright == 1.0,
    );
    let back = at(Move::ToMenu, 0.166);
    want(
        "going back powers the screen off to a dot before the datapad leaves",
        back.squash[0] < 0.1 && back.out < 0.02 && back.page == 0.0,
    );
    let gone = at(Move::ToMenu, Move::ToMenu.length());
    want(
        "going back ends with the datapad out and the options page whole",
        gone.out == 1.0 && gone.page == 1.0 && gone.shown == 0.0,
    );
    let pan = at(Move::ToPlay, 0.28);
    want(
        "quitting moves the camera back while the datapad leaves, and draws no page",
        pan.live() && pan.beside > 0.0 && pan.beside < 1.0 && pan.page == 0.0,
    );
    let still = at(Move::ToPlay, 0.1);
    want(
        "quitting keeps the world still while the screen powers off",
        !still.live() && still.hud == 0.0,
    );
    let play = at(Move::ToPlay, Move::ToPlay.length());
    want(
        "quitting ends with the camera in the middle and the HUD whole",
        play.beside == 0.0 && play.hud > 0.999 && play.out == 1.0,
    );
    faults
}
