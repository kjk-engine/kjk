//! A pad's buttons drawn as the screens show them (the key mapping's
//! controller tab): no game's art and no maker's, shapes of our own made
//! here. A texture named `kjkpad_<kind>_<chord>` (`kjkpad_xbox_lb+south`,
//! any case, as `Textures::texture` lowercases it) is the chord's buttons
//! side by side in that kind's look: Xbox's coloured A B X Y, PlayStation's
//! shapes (the PlayStation 5's and the PlayStation 4's alike but for the
//! Create and Share buttons), Nintendo's, the Steam Deck's and the Steam
//! Controller's lettered greys, each one's names for the shoulders, sticks
//! and middle buttons. The mouse's and the
//! keyboard's inputs are drawn in the same look (`INPUT_PREFIX`).

/// The prefix of the textures made here.
pub const PREFIX: &str = "kjkpad_";

/// The mouse's and the keyboard's inputs drawn as the pad's buttons are, in
/// their look (dark tiles with a light rim and light marks): a mouse with
/// the button pressed lit, a key's cap with its name on it. A texture named
/// `kjkinput_<parts>` (`kjkinput_ctrl+mouseleft`) is the parts side by side
/// with a `+` between them, as a pad's chord is (`input_icon`).
pub const INPUT_PREFIX: &str = "kjkinput_";
/// A right click: the mouse with its right button lit.
pub const RIGHT_CLICK: &str = "kjkinput_mouseright";
/// A middle click: the mouse with its wheel lit.
pub const MIDDLE_CLICK: &str = "kjkinput_mousemiddle";
/// A Ctrl+click: the Ctrl key's cap, then the mouse with its left button
/// lit.
pub const CTRL_CLICK: &str = "kjkinput_ctrl+mouseleft";
/// Ctrl+A: the Ctrl key's cap, then the A key's.
pub const CTRL_A: &str = "kjkinput_ctrl+a";

/// A family of textures that kjk draws itself in place of reading them,
/// such as a pad's buttons. The assets look a name up here before they
/// read it from the game (`made`), so a new family is one entry of `MADE`.
pub struct Made {
    /// The start of the names of the family's textures.
    pub prefix: &'static str,
    /// The texture a name names, drawn: its width, its height and its RGBA
    /// bytes. It is given whether KOTOR 2's art is recoloured for a KOTOR 1
    /// campaign, for a family drawn in the skin's colours.
    pub make: fn(&str, bool) -> Option<Drawn>,
    /// The family's probe, by name, which `kjk gui probes` runs.
    pub probe: Option<(&'static str, Probe)>,
}

/// A made texture: its width, its height and its RGBA bytes.
pub type Drawn = (u32, u32, Vec<u8>);
/// A probe's run, as `probes::Check` takes it.
pub type Probe = fn() -> Result<String, String>;

/// Every family of made textures.
pub const MADE: &[Made] = &[
    Made {
        prefix: PREFIX,
        make: |name, _| pad_icon(name),
        probe: Some(("pad_icons", probe)),
    },
    Made {
        prefix: LIT_PREFIX,
        make: |name, _| lit_icon(name),
        probe: None,
    },
    Made {
        prefix: EYE_PREFIX,
        make: |name, _| eye_icon(name),
        probe: None,
    },
    Made {
        prefix: KEY_PREFIX,
        make: |name, _| key_icon(name),
        probe: None,
    },
    Made {
        prefix: CHEVRON,
        make: |name, _| chevron_icon(name),
        probe: None,
    },
    Made {
        prefix: DISC,
        make: |name, _| disc_icon(name),
        probe: None,
    },
    Made {
        prefix: RING,
        make: |name, _| ring_icon(name),
        probe: None,
    },
    Made {
        prefix: BOOKMARK,
        make: |name, _| bookmark_icon(name),
        probe: None,
    },
    Made {
        prefix: INPUT_PREFIX,
        make: |name, _| input_icon(name),
        probe: Some(("input_icons", input_probe)),
    },
    Made {
        prefix: crate::components::datapad::PREFIX,
        make: crate::components::datapad::made,
        probe: Some(("datapad_textures", crate::components::datapad::probe)),
    },
    Made {
        prefix: crate::components::pad_diagram::PREFIX,
        make: crate::components::pad_diagram::made,
        probe: Some((
            "pad_diagram_textures",
            crate::components::pad_diagram::probe,
        )),
    },
];

/// The made texture `name` names, if it is one (`MADE`).
pub fn made(name: &str, recoloured: bool) -> Option<Drawn> {
    (MADE.iter())
        .filter(|family| name.starts_with(family.prefix))
        .find_map(|family| (family.make)(name, recoloured))
}

/// A button's height (pixels); the chord's `+` and the gap between.
const SIDE: u32 = 48;
const PLUS: u32 = 22;

type Rgba = [f32; 4];

const DARK: Rgba = [0.16, 0.18, 0.21, 1.0];
const EDGE: Rgba = [0.62, 0.66, 0.71, 1.0];
const INK: Rgba = [0.93, 0.94, 0.95, 1.0];

/// The texture `name` names (its lowercased name), if it is one made here:
/// its width, height and RGBA bytes.
pub fn pad_icon(name: &str) -> Option<(u32, u32, Vec<u8>)> {
    let (kind, chord) = name.strip_prefix(PREFIX)?.split_once('_')?;
    let kind = Kind::named(kind)?;
    let mut parts = Vec::new();
    for (at, button) in buttons(chord)?.into_iter().enumerate() {
        if at > 0 {
            parts.push(Part::Plus);
        }
        parts.push(Part::Button(button));
    }
    let width: u32 = parts.iter().map(|part| part.width()).sum();
    let mut canvas = Canvas::new(width, SIDE);
    let mut left = 0.0;
    for part in &parts {
        match part {
            Part::Button(button) => kind.draw(*button, &mut canvas, left),
            Part::Plus => canvas.text(
                "+",
                [left + PLUS as f32 / 2.0, SIDE as f32 / 2.0],
                14.0,
                INK,
            ),
        }
        left += part.width() as f32;
    }
    Some((width, SIDE, canvas.bytes()))
}

/// A pad's button just pressed: its picture white, its letters dark, for the
/// painter to give the light's colour (`paint::press_light`).
const LIT_PREFIX: &str = "kjklit_";
/// How light the cross of a D-pad just pressed is beside its pressed
/// arm and its rim.
const LIT_CROSS: f32 = 0.28;

/// The texture of the pad's button or chord whose own is `name`
/// (`pad_texture`), just pressed. None for a picture of no pad's button.
pub fn lit_texture(name: &str) -> Option<String> {
    name.starts_with(PREFIX)
        .then(|| format!("{LIT_PREFIX}{name}"))
}

fn lit_icon(name: &str) -> Option<Drawn> {
    let name = name.strip_prefix(LIT_PREFIX)?;
    let (width, height, mut bytes) = pad_icon(name)?;
    // A D-pad's picture shows which way by its one near white arm: that arm
    // and the cross's rim are the light, and the rest of it is dimmer.
    let cross = (name.rsplit(['_', '+']).next()).is_some_and(|button| button.starts_with("dpad"));
    let from = width.saturating_sub(SIDE);
    for (at, pixel) in bytes.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        // Its letters are the near white of it, whatever the button's colour.
        let ink = f32::from(pixel[0].min(pixel[1]).min(pixel[2])) / 255.0;
        let light = if cross && at as u32 % width >= from {
            LIT_CROSS + (1.0 - LIT_CROSS) * ((ink - 0.2) / 0.35).clamp(0.0, 1.0)
        } else {
            ((1.0 - ink) * 1.4).clamp(0.08, 1.0)
        };
        pixel[..3].fill((light * 255.0) as u8);
    }
    Some((width, height, bytes))
}

/// The buttons of a chord as the settings name it (`LB+South`,
/// `LeftTrigger2+South`, written in any case), in order: the buttons held
/// with it, if any, and the button. The action bar's second set's chords
/// name three (`LB+RightTrigger+South`).
fn buttons(chord: &str) -> Option<Vec<Button>> {
    let chord = chord.to_ascii_lowercase();
    let buttons: Option<Vec<Button>> = chord
        .split('+')
        .map(|part| match part {
            "lb" => Some(Button::LeftBumper),
            "rb" => Some(Button::RightBumper),
            other => Button::named(other),
        })
        .collect();
    buttons.filter(|buttons| !buttons.is_empty())
}

/// Whether `chord` names a pad's button or chord (`LeftTrigger`,
/// `LB+South`), as `pad_texture` takes it.
pub fn is_chord(chord: &str) -> bool {
    buttons(chord).is_some()
}

/// The equip page's headgear eye (`pages::Equip`): open while what is worn
/// on the head shows, struck through while it is hidden, on a pad
/// button's dark tile.
const EYE_PREFIX: &str = "kjkeye_";
const EYE_SIDE: u32 = 48;

/// The eye's texture: open (`shown`) or struck through.
pub fn eye_texture(shown: bool) -> String {
    format!("{EYE_PREFIX}{}", if shown { "shown" } else { "hidden" })
}

/// The eye texture `name` names (`eye_texture`), if it is one: its width,
/// height and RGBA bytes.
pub fn eye_icon(name: &str) -> Option<(u32, u32, Vec<u8>)> {
    let shown = match name.strip_prefix(EYE_PREFIX)? {
        "shown" => true,
        "hidden" => false,
        _ => return None,
    };
    let side = EYE_SIDE as f32;
    let middle = [side / 2.0, side / 2.0];
    let mut canvas = Canvas::new(EYE_SIDE, EYE_SIDE);
    canvas.round_rect(middle, [side / 2.0 - 1.0; 2], 9.0, DARK, EDGE);
    // The lids: where two discs above and below the middle overlap, an
    // almond 32 wide and 18 tall.
    let (half_wide, half_tall) = (16.0f32, 9.0f32);
    let radius = (half_wide * half_wide + half_tall * half_tall) / (2.0 * half_tall);
    let lids = move |p: [f32; 2]| {
        let up = length(p[0] - middle[0], p[1] - (middle[1] - half_tall + radius)) - radius;
        let down = length(p[0] - middle[0], p[1] - (middle[1] + half_tall - radius)) - radius;
        up.max(down)
    };
    canvas.fill(INK, move |p| lids(p).abs() - 1.5);
    canvas.disc(middle, 5.5, INK);
    if !shown {
        let (a, b) = ([12.0, 36.0], [36.0, 12.0]);
        canvas.line(a, b, 7.0, DARK);
        canvas.line(a, b, 3.0, INK);
    }
    Some((EYE_SIDE, EYE_SIDE, canvas.bytes()))
}

/// The off-screen arrow's chevron (">", `screens::hud::offscreen_arrow`):
/// white on a clear square, pointing right, with smooth edges. The HUD
/// tints it with the interaction reticle's own colour. It is drawn large
/// (`CHEVRON_SIDE`) so that it stays smooth at any size the HUD draws it.
pub const CHEVRON: &str = "kjkchevron";
/// The chevron texture's side (pixels).
pub const CHEVRON_SIDE: u32 = 128;
/// Where the chevron's tip is across its texture, as a share of the side
/// from the left edge, with the round end of its stroke. The HUD puts this
/// point where the arrow's tip belongs.
pub const CHEVRON_TIP: f32 = 0.72;

/// The chevron's texture (`CHEVRON`), if `name` names it: its width, height
/// and RGBA bytes. Its two arms meet at a right angle, and both are one
/// stroke with round ends, so the joint has no seam.
pub fn chevron_icon(name: &str) -> Option<(u32, u32, Vec<u8>)> {
    (name == CHEVRON).then_some(())?;
    let side = CHEVRON_SIDE as f32;
    let stroke = side * 0.13;
    let tip = [side * CHEVRON_TIP - stroke / 2.0, side / 2.0];
    let reach = side * 0.3;
    let (upper, lower) = (
        [tip[0] - reach, tip[1] - reach],
        [tip[0] - reach, tip[1] + reach],
    );
    let mut canvas = Canvas::new(CHEVRON_SIDE, CHEVRON_SIDE);
    canvas.fill([1.0; 4], move |p| {
        to_segment(p, upper, tip).min(to_segment(p, lower, tip)) - stroke / 2.0
    });
    Some((CHEVRON_SIDE, CHEVRON_SIDE, canvas.bytes()))
}

/// A smooth white disc filling its square (`DISC_SIDE` pixels): the enemy
/// reticle's Dot style is drawn from it, tinted, at any size
/// (`screens::hud::styled_reticle`), with no stepped edge.
pub const DISC: &str = "kjkdisc";

/// A smooth white ring filling its square (`DISC_SIDE` pixels), its hole
/// `RING_INNER` of its width: the thin glow round the Dot style's dot.
pub const RING: &str = "kjkring";

/// The side of the disc's and the ring's textures (pixels), far larger
/// than either is drawn, so they stay smooth.
pub const DISC_SIDE: u32 = 128;

/// The ring's hole as a share of the ring's width: the dot's dark edge
/// (`DOT_RADIUS` and one pixel) over the ring's reach past it
/// (`RETICLE_GLOW_REACH`), at a 1080-high layout.
pub const RING_INNER: f32 = (crate::screens::hud::DOT_RADIUS + 1.0)
    / (crate::screens::hud::DOT_RADIUS + 1.0 + crate::screens::hud::RETICLE_GLOW_REACH);

/// The disc's texture (`DISC`), if `name` names it.
pub fn disc_icon(name: &str) -> Option<(u32, u32, Vec<u8>)> {
    (name == DISC).then_some(())?;
    let half = DISC_SIDE as f32 / 2.0;
    let mut canvas = Canvas::new(DISC_SIDE, DISC_SIDE);
    canvas.fill([1.0; 4], move |p| {
        length(p[0] - half, p[1] - half) - (half - 1.0)
    });
    Some((DISC_SIDE, DISC_SIDE, canvas.bytes()))
}

/// The ring's texture (`RING`), if `name` names it.
pub fn ring_icon(name: &str) -> Option<(u32, u32, Vec<u8>)> {
    (name == RING).then_some(())?;
    let half = DISC_SIDE as f32 / 2.0;
    let outer = half - 1.0;
    let inner = half * RING_INNER;
    let (middle, width) = ((outer + inner) / 2.0, (outer - inner) / 2.0);
    let mut canvas = Canvas::new(DISC_SIDE, DISC_SIDE);
    canvas.fill([1.0; 4], move |p| {
        (length(p[0] - half, p[1] - half) - middle).abs() - width
    });
    Some((DISC_SIDE, DISC_SIDE, canvas.bytes()))
}

/// A bookmark: a white ribbon with a notch cut in its foot, on a clear
/// square (`BOOKMARK_SIDE` pixels), drawn large so that it stays smooth. A
/// save list draws it in the colour of its row's words (`paint::Row::mark`).
pub const BOOKMARK: &str = "kjkbookmark";
const BOOKMARK_SIDE: u32 = 128;

/// The bookmark's texture (`BOOKMARK`), if `name` names it.
pub fn bookmark_icon(name: &str) -> Option<(u32, u32, Vec<u8>)> {
    (name == BOOKMARK).then_some(())?;
    let corners = [
        [34.0, 10.0],
        [94.0, 10.0],
        [94.0, 118.0],
        [64.0, 90.0],
        [34.0, 118.0],
    ];
    let mut canvas = Canvas::new(BOOKMARK_SIDE, BOOKMARK_SIDE);
    canvas.fill([1.0; 4], move |p| polygon(&corners, p));
    Some((BOOKMARK_SIDE, BOOKMARK_SIDE, canvas.bytes()))
}

/// How far `p` is from the edge of the polygon `corners`: less than 0
/// inside it, more than 0 outside.
fn polygon(corners: &[[f32; 2]], p: [f32; 2]) -> f32 {
    let mut nearest = f32::MAX;
    let mut inside = false;
    for (at, a) in corners.iter().enumerate() {
        let b = corners[(at + corners.len() - 1) % corners.len()];
        let edge = [b[0] - a[0], b[1] - a[1]];
        let from = [p[0] - a[0], p[1] - a[1]];
        let along = ((from[0] * edge[0] + from[1] * edge[1])
            / (edge[0] * edge[0] + edge[1] * edge[1]))
            .clamp(0.0, 1.0);
        nearest = nearest.min(length(from[0] - edge[0] * along, from[1] - edge[1] * along));
        // A ray to the right of `p` crosses the edge.
        if (a[1] > p[1]) != (b[1] > p[1])
            && p[0] < a[0] + (p[1] - a[1]) * (b[0] - a[0]) / (b[1] - a[1])
        {
            inside = !inside;
        }
    }
    if inside { -nearest } else { nearest }
}

/// A keyboard key's empty cap, its key's name written over it by the
/// screen in the game's own font. `kjkkey_<n>` is a cap wide enough for a
/// name of n letters (1 for `J`, 2 for `F5`).
const KEY_PREFIX: &str = "kjkkey_";
/// How much wider a cap grows for each letter past the first (pixels).
const KEY_LETTER: u32 = 18;

/// The cap's texture for a key name of `letters` letters.
pub fn key_texture(letters: usize) -> String {
    format!("{KEY_PREFIX}{}", letters.clamp(1, 8))
}

/// The cap texture `name` names (`key_texture`), if it is one: its width,
/// height and RGBA bytes.
pub fn key_icon(name: &str) -> Option<(u32, u32, Vec<u8>)> {
    let letters: u32 = name.strip_prefix(KEY_PREFIX)?.parse().ok()?;
    let width = SIDE + KEY_LETTER * letters.clamp(1, 8).saturating_sub(1);
    let middle = [width as f32 / 2.0, SIDE as f32 / 2.0];
    let half = [width as f32 / 2.0 - 2.0, SIDE as f32 / 2.0 - 2.0];
    let mut canvas = Canvas::new(width, SIDE);
    canvas.round_rect(middle, half, 9.0, DARK, EDGE);
    Some((width, SIDE, canvas.bytes()))
}

/// The texture of a chord (`LB+South`, `RB+South`) on `kind`'s pad (`xbox`).
pub fn pad_texture(kind: &str, chord: &str) -> String {
    format!("{PREFIX}{kind}_{}", chord.to_ascii_lowercase())
}

enum Part {
    Button(Button),
    Plus,
}

impl Part {
    fn width(&self) -> u32 {
        match self {
            Part::Button(button) => button.width(),
            Part::Plus => PLUS,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Button {
    South,
    East,
    West,
    North,
    LeftBumper,
    RightBumper,
    LeftTrigger,
    RightTrigger,
    LeftStick,
    RightStick,
    Up,
    Down,
    Left,
    Right,
    Select,
    Start,
    Mode,
}

impl Button {
    /// By its name in the settings (`gamepad::GamepadButton`'s), lowercased.
    fn named(name: &str) -> Option<Button> {
        use Button::*;
        Some(match name {
            "south" => South,
            "east" => East,
            "west" => West,
            "north" => North,
            "lefttrigger" => LeftBumper,
            "righttrigger" => RightBumper,
            "lefttrigger2" => LeftTrigger,
            "righttrigger2" => RightTrigger,
            "leftthumb" => LeftStick,
            "rightthumb" => RightStick,
            "dpadup" => Up,
            "dpaddown" => Down,
            "dpadleft" => Left,
            "dpadright" => Right,
            "select" => Select,
            "start" => Start,
            "mode" => Mode,
            _ => return None,
        })
    }

    /// Shoulders and triggers are wide; the rest square.
    fn width(self) -> u32 {
        match self {
            Button::LeftBumper
            | Button::RightBumper
            | Button::LeftTrigger
            | Button::RightTrigger => SIDE * 3 / 2,
            _ => SIDE,
        }
    }
}

/// A kind of pad, by its maker: whose glyphs and button names are drawn.
/// `PlayStation` is the PlayStation 5's DualSense (its key stays
/// `playstation`, the name the textures had before the PlayStation 4 was
/// told apart), `Ps4` the PlayStation 4's DualShock 4, `Steam` the Steam
/// Controller (2026).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Xbox,
    PlayStation,
    Ps4,
    Nintendo,
    Deck,
    Steam,
}

/// The face buttons' colours on an Xbox pad (south, east, west, north).
const XBOX_FACE: [Rgba; 4] = [
    [0.25, 0.68, 0.29, 1.0],
    [0.88, 0.27, 0.23, 1.0],
    [0.18, 0.47, 0.88, 1.0],
    [0.95, 0.71, 0.11, 1.0],
];

/// PlayStation's shapes' colours (cross, circle, square, triangle).
const PS_FACE: [Rgba; 4] = [
    [0.48, 0.65, 1.0, 1.0],
    [1.0, 0.42, 0.42, 1.0],
    [0.94, 0.54, 0.84, 1.0],
    [0.25, 0.82, 0.63, 1.0],
];

impl Kind {
    pub const ALL: [Kind; 6] = [
        Kind::Xbox,
        Kind::PlayStation,
        Kind::Ps4,
        Kind::Nintendo,
        Kind::Deck,
        Kind::Steam,
    ];

    pub fn named(name: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|kind| kind.key() == name)
    }

    /// As the view model and the textures name it (`pad_texture`).
    pub fn key(self) -> &'static str {
        match self {
            Kind::Xbox => "xbox",
            Kind::PlayStation => "playstation",
            Kind::Nintendo => "nintendo",
            Kind::Deck => "deck",
            Kind::Ps4 => "ps4",
            Kind::Steam => "steam",
        }
    }

    /// Whether its face buttons carry PlayStation's shapes.
    pub fn shapes(self) -> bool {
        matches!(self, Kind::PlayStation | Kind::Ps4)
    }

    /// The words on a shoulder, a trigger, a stick (`LB`, `L2`, `ZL`, `LS`).
    fn label(self, button: Button) -> &'static str {
        use Button::*;
        use Kind::*;
        match (self, button) {
            (Xbox, LeftBumper) => "LB",
            (Xbox, RightBumper) => "RB",
            (Xbox, LeftTrigger) => "LT",
            (Xbox, RightTrigger) => "RT",
            (Xbox | Nintendo, LeftStick) => "LS",
            (Xbox | Nintendo, RightStick) => "RS",
            (Nintendo, LeftBumper) => "L",
            (Nintendo, RightBumper) => "R",
            (Nintendo, LeftTrigger) => "ZL",
            (Nintendo, RightTrigger) => "ZR",
            (_, LeftBumper) => "L1",
            (_, RightBumper) => "R1",
            (_, LeftTrigger) => "L2",
            (_, RightTrigger) => "R2",
            (_, LeftStick) => "L3",
            (_, RightStick) => "R3",
            _ => "",
        }
    }

    fn draw(self, button: Button, canvas: &mut Canvas, left: f32) {
        use Button::*;
        let width = button.width() as f32;
        let side = SIDE as f32;
        let middle = [left + width / 2.0, side / 2.0];
        let radius = side * 0.42;
        match button {
            South | East | West | North => {
                let at = [South, East, West, North]
                    .iter()
                    .position(|face| *face == button)
                    .unwrap_or(0);
                match self {
                    Kind::Xbox => {
                        canvas.disc(middle, radius, XBOX_FACE[at]);
                        canvas.text(["A", "B", "X", "Y"][at], middle, side * 0.42, INK);
                    }
                    Kind::PlayStation | Kind::Ps4 => {
                        canvas.ring(middle, radius, DARK, EDGE);
                        canvas.ps_shape(at, middle, side * 0.2, PS_FACE[at]);
                    }
                    Kind::Nintendo | Kind::Deck | Kind::Steam => {
                        canvas.ring(middle, radius, DARK, EDGE);
                        // Nintendo's letters sit across from Xbox's.
                        let letters = if self == Kind::Nintendo {
                            ["B", "A", "Y", "X"]
                        } else {
                            ["A", "B", "X", "Y"]
                        };
                        canvas.text(letters[at], middle, side * 0.42, INK);
                    }
                }
            }
            LeftBumper | RightBumper | LeftTrigger | RightTrigger => {
                let half = [width / 2.0 - 3.0, side * 0.3];
                let round = if matches!(button, LeftTrigger | RightTrigger) {
                    side * 0.22
                } else {
                    side * 0.14
                };
                canvas.round_rect(middle, half, round, DARK, EDGE);
                canvas.text(self.label(button), middle, side * 0.36, INK);
            }
            LeftStick | RightStick => {
                canvas.ring(middle, radius, DARK, EDGE);
                canvas.text(self.label(button), middle, side * 0.34, INK);
            }
            Up | Down | Left | Right => canvas.dpad(button, middle, radius),
            Select | Start | Mode => {
                canvas.ring(middle, radius, DARK, EDGE);
                self.middle_button(button, canvas, middle);
            }
        }
    }

    /// The middle buttons' marks: Xbox's, the Deck's and the Steam
    /// Controller's View (two windows) and Menu (three bars), the
    /// PlayStation 5's Create (three upright bars), the PlayStation 4's
    /// Share (a small upright pill) and both's Options (three bars),
    /// Nintendo's minus and plus; the guide a dot.
    fn middle_button(self, button: Button, canvas: &mut Canvas, [x, y]: [f32; 2]) {
        let s = SIDE as f32;
        let bars = |canvas: &mut Canvas, upright: bool| {
            for at in [-1.0, 0.0, 1.0] {
                let d = at * s * 0.12;
                let (a, b) = if upright {
                    ([x + d, y - s * 0.14], [x + d, y + s * 0.14])
                } else {
                    ([x - s * 0.15, y + d], [x + s * 0.15, y + d])
                };
                canvas.line(a, b, 1.6, INK);
            }
        };
        match (self, button) {
            (_, Button::Mode) => canvas.disc([x, y], s * 0.14, INK),
            (Kind::Nintendo, Button::Select) => canvas.text("-", [x, y], s * 0.4, INK),
            (Kind::Nintendo, _) => canvas.text("+", [x, y], s * 0.4, INK),
            (Kind::PlayStation, Button::Select) => bars(canvas, true),
            (Kind::Ps4, Button::Select) => {
                let middle = [x, y];
                let half = [s * 0.07, s * 0.15];
                canvas.fill(INK, move |p| {
                    to_round_rect(p, middle, half, s * 0.07).abs() - 0.9
                });
            }
            (Kind::PlayStation | Kind::Ps4, _) | (_, Button::Start) => bars(canvas, false),
            _ => {
                let w = s * 0.17;
                canvas.rect_line([x - w * 0.6, y - w * 0.6], w, 1.6, INK);
                canvas.rect_line([x + w * 0.6, y + w * 0.6], w, 1.6, INK);
            }
        }
    }
}

/// One part of an input's icon (`input_icon`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Input {
    /// The mouse, the button pressed lit.
    Mouse(MouseButton),
    /// A key's cap with its name (`Ctrl`, `A`).
    Key(&'static str),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MouseButton {
    Left,
    Right,
    Middle,
}

/// The keys an input's icon may show, by the name a texture gives each.
const INPUT_KEYS: &[(&str, &str)] = &[("ctrl", "CTRL"), ("a", "A"), ("c", "C")];

impl Input {
    fn named(name: &str) -> Option<Input> {
        Some(match name {
            "mouseleft" => Input::Mouse(MouseButton::Left),
            "mouseright" => Input::Mouse(MouseButton::Right),
            "mousemiddle" => Input::Mouse(MouseButton::Middle),
            key => Input::Key(INPUT_KEYS.iter().find(|(name, _)| *name == key)?.1),
        })
    }

    /// A mouse is as wide as a pad's face button; a key's cap as wide as
    /// its name needs, at least as wide as it is tall.
    fn width(self) -> u32 {
        match self {
            Input::Mouse(_) => SIDE,
            Input::Key(name) => {
                let letters = name.chars().count() as f32;
                let words = KEY_TEXT * (0.72 * (letters - 1.0) + 0.64);
                SIDE.max((words + 22.0).ceil() as u32)
            }
        }
    }

    fn draw(self, canvas: &mut Canvas, left: f32) {
        let width = self.width() as f32;
        let middle = [left + width / 2.0, SIDE as f32 / 2.0];
        match self {
            Input::Mouse(button) => canvas.mouse(button, middle),
            Input::Key(name) => {
                let half = [width / 2.0 - 3.0, SIDE as f32 * 0.42];
                canvas.round_rect(middle, half, 8.0, DARK, EDGE);
                canvas.text(name, middle, KEY_TEXT, INK);
            }
        }
    }
}

/// The height of the name on a key's cap (pixels).
const KEY_TEXT: f32 = SIDE as f32 * 0.34;

/// The input texture `name` names (`INPUT_PREFIX`), if it is one: its
/// width, height and RGBA bytes.
pub fn input_icon(name: &str) -> Option<(u32, u32, Vec<u8>)> {
    let names = name.strip_prefix(INPUT_PREFIX)?;
    let inputs: Vec<Input> = names.split('+').map(Input::named).collect::<Option<_>>()?;
    let width =
        inputs.iter().map(|input| input.width()).sum::<u32>() + PLUS * (inputs.len() as u32 - 1);
    let mut canvas = Canvas::new(width, SIDE);
    let mut left = 0.0;
    for (at, input) in inputs.iter().enumerate() {
        if at > 0 {
            canvas.text(
                "+",
                [left + PLUS as f32 / 2.0, SIDE as f32 / 2.0],
                14.0,
                INK,
            );
            left += PLUS as f32;
        }
        input.draw(&mut canvas, left);
        left += input.width() as f32;
    }
    Some((width, SIDE, canvas.bytes()))
}

/// Every input texture the screens name, each made and drawn; other
/// names refused.
pub(crate) fn input_probe() -> Result<String, String> {
    let names = [
        RIGHT_CLICK,
        MIDDLE_CLICK,
        CTRL_CLICK,
        CTRL_A,
        "kjkinput_mouseleft",
    ];
    for name in names {
        let (width, height, rgba) = input_icon(name).ok_or_else(|| format!("{name}: not made"))?;
        let drawn = rgba.chunks(4).filter(|pixel| pixel[3] > 0).count();
        if rgba.len() != (width * height * 4) as usize || height != SIDE || drawn < 400 {
            return Err(format!("{name}: {width}x{height}, {drawn} pixels drawn"));
        }
    }
    // The pressed button is lit: the mice differ where their buttons are.
    let lit = |name: &str, at: [u32; 2]| {
        input_icon(name).is_some_and(|(width, _, rgba)| {
            let pixel = &rgba[((at[1] * width + at[0]) * 4) as usize..][..4];
            pixel[0] > 200 && pixel[3] > 200
        })
    };
    let (left, right, wheel) = ([17, 12], [31, 12], [24, 11]);
    let buttons = [
        ("kjkinput_mouseleft", [true, false, false]),
        (RIGHT_CLICK, [false, true, false]),
        (MIDDLE_CLICK, [false, false, true]),
    ];
    for (name, wanted) in buttons {
        let seen = [left, right, wheel].map(|at| lit(name, at));
        if seen != wanted {
            return Err(format!("{name}: lit {seen:?} at left, right, wheel"));
        }
    }
    let refused = input_icon("kjkinput_mousefourth").is_none()
        && input_icon("kjkinput_").is_none()
        && input_icon("kjkpad_xbox_south").is_none();
    if !refused {
        return Err("a name not made here made one".into());
    }
    Ok(format!(
        "{} mouse and key icons made in the pad's look, the pressed button lit",
        names.len()
    ))
}

/// Pixels being drawn, each a colour with its coverage, shapes laid over
/// one another with anti-aliased edges (a shape's coverage from its signed
/// distance).
struct Canvas {
    width: u32,
    height: u32,
    pixels: Vec<Rgba>,
}

pub(crate) fn length(x: f32, y: f32) -> f32 {
    (x * x + y * y).sqrt()
}

/// The distance from `p` to the segment `a`–`b`.
pub(crate) fn to_segment(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let along = ((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / (dx * dx + dy * dy).max(1e-6);
    let t = along.clamp(0.0, 1.0);
    length(p[0] - a[0] - t * dx, p[1] - a[1] - t * dy)
}

/// A rounded box's signed distance (`half` its half size, `round` its
/// corners' radius).
pub(crate) fn to_round_rect(p: [f32; 2], middle: [f32; 2], half: [f32; 2], round: f32) -> f32 {
    let qx = (p[0] - middle[0]).abs() - half[0] + round;
    let qy = (p[1] - middle[1]).abs() - half[1] + round;
    length(qx.max(0.0), qy.max(0.0)) + qx.max(qy).min(0.0) - round
}

impl Canvas {
    fn new(width: u32, height: u32) -> Canvas {
        Canvas {
            width,
            height,
            pixels: vec![[0.0; 4]; (width * height) as usize],
        }
    }

    /// `color` laid over every pixel by the coverage of the shape whose
    /// signed distance (pixels, negative inside) `distance` gives.
    fn fill(&mut self, color: Rgba, distance: impl Fn([f32; 2]) -> f32) {
        for y in 0..self.height {
            for x in 0..self.width {
                let p = [x as f32 + 0.5, y as f32 + 0.5];
                let cover = (0.5 - distance(p)).clamp(0.0, 1.0) * color[3];
                if cover <= 0.0 {
                    continue;
                }
                let under = &mut self.pixels[(y * self.width + x) as usize];
                let alpha = cover + under[3] * (1.0 - cover);
                for c in 0..3 {
                    under[c] =
                        (color[c] * cover + under[c] * under[3] * (1.0 - cover)) / alpha.max(1e-6);
                }
                under[3] = alpha;
            }
        }
    }

    fn disc(&mut self, middle: [f32; 2], radius: f32, color: Rgba) {
        self.fill(color, |p| {
            length(p[0] - middle[0], p[1] - middle[1]) - radius
        });
    }

    /// A disc of `fill` with an `edge` rim.
    fn ring(&mut self, middle: [f32; 2], radius: f32, fill: Rgba, edge: Rgba) {
        self.disc(middle, radius, edge);
        self.disc(middle, radius - 2.0, fill);
    }

    fn circle_line(&mut self, middle: [f32; 2], radius: f32, width: f32, color: Rgba) {
        self.fill(color, |p| {
            (length(p[0] - middle[0], p[1] - middle[1]) - radius).abs() - width / 2.0
        });
    }

    fn round_rect(&mut self, middle: [f32; 2], half: [f32; 2], round: f32, fill: Rgba, edge: Rgba) {
        self.fill(edge, |p| to_round_rect(p, middle, half, round));
        self.fill(fill, |p| {
            to_round_rect(
                p,
                middle,
                [half[0] - 2.0, half[1] - 2.0],
                (round - 2.0).max(0.0),
            )
        });
    }

    fn line(&mut self, a: [f32; 2], b: [f32; 2], width: f32, color: Rgba) {
        self.fill(color, |p| to_segment(p, a, b) - width / 2.0);
    }

    /// The outline of a square `side` wide around `middle`.
    fn rect_line(&mut self, middle: [f32; 2], side: f32, width: f32, color: Rgba) {
        let h = side / 2.0;
        let [x, y] = middle;
        let corners = [
            [x - h, y - h],
            [x + h, y - h],
            [x + h, y + h],
            [x - h, y + h],
        ];
        for at in 0..4 {
            self.line(corners[at], corners[(at + 1) % 4], width, color);
        }
    }

    /// PlayStation's cross, circle, square or triangle, `size` across.
    fn ps_shape(&mut self, at: usize, [x, y]: [f32; 2], size: f32, color: Rgba) {
        let width = 3.0;
        match at {
            0 => {
                self.line([x - size, y - size], [x + size, y + size], width, color);
                self.line([x + size, y - size], [x - size, y + size], width, color);
            }
            1 => self.circle_line([x, y], size, width, color),
            2 => self.rect_line([x, y], size * 1.8, width, color),
            _ => {
                let corners = [
                    [x, y - size * 1.05],
                    [x + size * 1.05, y + size * 0.8],
                    [x - size * 1.05, y + size * 0.8],
                ];
                for at in 0..3 {
                    self.line(corners[at], corners[(at + 1) % 3], width, color);
                }
            }
        }
    }

    /// The D-pad, the arm pressed lit.
    fn dpad(&mut self, button: Button, middle: [f32; 2], radius: f32) {
        let arm = radius * 0.95;
        let thick = radius * 0.36;
        let cross = |p: [f32; 2]| {
            to_round_rect(p, middle, [thick, arm], 3.0).min(to_round_rect(
                p,
                middle,
                [arm, thick],
                3.0,
            ))
        };
        self.fill(EDGE, cross);
        self.fill(DARK, |p| cross(p) + 2.0);
        let (dx, dy) = match button {
            Button::Up => (0.0, -1.0),
            Button::Down => (0.0, 1.0),
            Button::Left => (-1.0, 0.0),
            _ => (1.0, 0.0),
        };
        let lit = [middle[0] + dx * arm * 0.58, middle[1] + dy * arm * 0.58];
        let (along, across) = (arm * 0.38, thick - 3.5);
        let half = if dx == 0.0 {
            [across, along]
        } else {
            [along, across]
        };
        self.fill(INK, |p| to_round_rect(p, lit, half, 2.0));
    }

    /// A mouse seen from above, centred on `middle`: a dark body with a
    /// light rim, its two buttons split by a line, and the wheel between
    /// them; the button `pressed` filled light, as the D-pad's pressed arm
    /// is.
    fn mouse(&mut self, pressed: MouseButton, middle: [f32; 2]) {
        let s = SIDE as f32;
        let half = [s * 0.33, s * 0.46];
        let round = half[0];
        let body = move |p: [f32; 2]| to_round_rect(p, middle, half, round);
        self.fill(EDGE, body);
        self.fill(DARK, move |p| body(p) + 2.2);
        let [x, y] = middle;
        // Where the buttons end, a little above the middle.
        let split = y - s * 0.04;
        let gap = 1.8;
        let inside = move |p: [f32; 2]| body(p) + 3.4;
        // The wheel, between the buttons.
        let wheel = [x, y - s * 0.22];
        let (wheel_half, wheel_round) = ([s * 0.05, s * 0.095], s * 0.05);
        let wheel_gap = move |p: [f32; 2]| {
            to_round_rect(
                p,
                wheel,
                [wheel_half[0] + gap, wheel_half[1] + gap],
                wheel_round + gap,
            )
        };
        match pressed {
            MouseButton::Left => self.fill(INK, move |p| {
                (inside(p).max(p[1] - split + gap).max(p[0] - x + gap)).max(-wheel_gap(p))
            }),
            MouseButton::Right => self.fill(INK, move |p| {
                (inside(p).max(p[1] - split + gap).max(x - p[0] + gap)).max(-wheel_gap(p))
            }),
            MouseButton::Middle => {}
        }
        // The line under the buttons and the one between them.
        self.fill(EDGE, move |p| {
            (body(p) + 1.0).max((p[1] - split).abs() - 1.0)
        });
        self.fill(EDGE, move |p| {
            (body(p) + 1.0)
                .max((p[0] - x).abs() - 1.0)
                .max(p[1] - split)
                .max(-wheel_gap(p))
        });
        // The wheel itself: lit when it is the button pressed.
        let color = if pressed == MouseButton::Middle {
            INK
        } else {
            EDGE
        };
        self.fill(color, move |p| {
            to_round_rect(p, wheel, wheel_half, wheel_round)
        });
    }

    /// `words` in strokes (`STROKES`), `height` tall, centred on `middle`.
    fn text(&mut self, words: &str, middle: [f32; 2], height: f32, color: Rgba) {
        let advance = height * 0.72;
        let start = middle[0] - advance * (words.chars().count() as f32 - 1.0) / 2.0;
        for (at, letter) in words.chars().enumerate() {
            let Some((_, strokes)) = STROKES.iter().find(|(c, _)| *c == letter) else {
                continue;
            };
            let origin = [
                start + at as f32 * advance - height * 0.32,
                middle[1] - height / 2.0,
            ];
            let place = |[u, v]: [f32; 2]| [origin[0] + u * height * 0.64, origin[1] + v * height];
            for stroke in *strokes {
                for pair in stroke.windows(2) {
                    self.line(place(pair[0]), place(pair[1]), height * 0.14, color);
                }
            }
        }
    }

    fn bytes(&self) -> Vec<u8> {
        self.pixels
            .iter()
            .flat_map(|pixel| pixel.map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8))
            .collect()
    }
}

/// The letters the icons say, as strokes in a unit box (y down).
pub(crate) const STROKES: &[(char, &[&[[f32; 2]]])] = &[
    (
        'A',
        &[
            &[[0.1, 1.0], [0.5, 0.0], [0.9, 1.0]],
            &[[0.27, 0.6], [0.73, 0.6]],
        ],
    ),
    (
        'B',
        &[
            &[[0.2, 0.0], [0.2, 1.0]],
            &[
                [0.2, 0.0],
                [0.62, 0.0],
                [0.78, 0.12],
                [0.78, 0.38],
                [0.62, 0.5],
                [0.2, 0.5],
            ],
            &[
                [0.62, 0.5],
                [0.82, 0.62],
                [0.82, 0.88],
                [0.64, 1.0],
                [0.2, 1.0],
            ],
        ],
    ),
    (
        'X',
        &[&[[0.12, 0.0], [0.88, 1.0]], &[[0.88, 0.0], [0.12, 1.0]]],
    ),
    (
        'Y',
        &[
            &[[0.12, 0.0], [0.5, 0.5], [0.88, 0.0]],
            &[[0.5, 0.5], [0.5, 1.0]],
        ],
    ),
    (
        'C',
        &[&[
            [0.86, 0.14],
            [0.68, 0.0],
            [0.34, 0.0],
            [0.14, 0.18],
            [0.14, 0.82],
            [0.34, 1.0],
            [0.68, 1.0],
            [0.86, 0.86],
        ]],
    ),
    ('L', &[&[[0.22, 0.0], [0.22, 1.0], [0.82, 1.0]]]),
    (
        'R',
        &[
            &[
                [0.2, 1.0],
                [0.2, 0.0],
                [0.62, 0.0],
                [0.8, 0.13],
                [0.8, 0.37],
                [0.62, 0.5],
                [0.2, 0.5],
            ],
            &[[0.5, 0.5], [0.84, 1.0]],
        ],
    ),
    (
        'S',
        &[&[
            [0.82, 0.12],
            [0.66, 0.0],
            [0.3, 0.0],
            [0.16, 0.12],
            [0.16, 0.38],
            [0.3, 0.5],
            [0.7, 0.5],
            [0.84, 0.62],
            [0.84, 0.88],
            [0.7, 1.0],
            [0.32, 1.0],
            [0.16, 0.88],
        ]],
    ),
    ('T', &[&[[0.1, 0.0], [0.9, 0.0]], &[[0.5, 0.0], [0.5, 1.0]]]),
    (
        'Z',
        &[&[[0.14, 0.0], [0.86, 0.0], [0.14, 1.0], [0.86, 1.0]]],
    ),
    (
        '1',
        &[
            &[[0.28, 0.2], [0.56, 0.0], [0.56, 1.0]],
            &[[0.28, 1.0], [0.82, 1.0]],
        ],
    ),
    (
        '2',
        &[&[
            [0.18, 0.18],
            [0.34, 0.0],
            [0.68, 0.0],
            [0.84, 0.15],
            [0.84, 0.38],
            [0.18, 1.0],
            [0.86, 1.0],
        ]],
    ),
    (
        '3',
        &[&[
            [0.18, 0.04],
            [0.82, 0.04],
            [0.5, 0.42],
            [0.68, 0.45],
            [0.84, 0.6],
            [0.84, 0.85],
            [0.66, 1.0],
            [0.32, 1.0],
            [0.16, 0.9],
        ]],
    ),
    (
        '+',
        &[&[[0.5, 0.15], [0.5, 0.85]], &[[0.12, 0.5], [0.88, 0.5]]],
    ),
    ('-', &[&[[0.12, 0.5], [0.88, 0.5]]]),
];

pub(crate) fn probe() -> Result<String, String> {
    let kinds = Kind::ALL.map(Kind::key);
    let buttons = [
        "south",
        "east",
        "west",
        "north",
        "lefttrigger",
        "righttrigger",
        "lefttrigger2",
        "righttrigger2",
        "leftthumb",
        "rightthumb",
        "dpadup",
        "dpaddown",
        "dpadleft",
        "dpadright",
        "select",
        "start",
        "mode",
    ];
    let mut made = 0;
    for kind in kinds {
        for button in buttons {
            for chord in [
                button.to_string(),
                format!("lb+{button}"),
                format!("lefttrigger2+{button}"),
            ] {
                let name = format!("{PREFIX}{kind}_{chord}");
                let (width, height, rgba) =
                    pad_icon(&name).ok_or_else(|| format!("{name}: not made"))?;
                let drawn = rgba.chunks(4).filter(|pixel| pixel[3] > 0).count();
                if rgba.len() != (width * height * 4) as usize || drawn < 200 {
                    return Err(format!("{name}: {width}x{height}, {drawn} pixels drawn"));
                }
                made += 1;
            }
        }
    }
    let refused = pad_icon("kjkpad_xbox_nonsense").is_none() && pad_icon("other").is_none();
    if !refused {
        return Err("a name not made here made one".into());
    }
    // The two PlayStations differ only where their buttons do: Create on
    // the 5, Share on the 4.
    let icon = |kind: &str, button: &str| pad_icon(&format!("{PREFIX}{kind}_{button}"));
    for button in buttons {
        let same = icon("playstation", button) == icon("ps4", button);
        if same != (button != "select") {
            return Err(format!(
                "the PlayStations' {button} icons differ where they should not, or not where they should"
            ));
        }
    }
    if icon("steam", "south") != icon("deck", "south")
        || icon("steam", "start") != icon("deck", "start")
    {
        return Err("the Steam Controller's icons are not the Deck's".into());
    }
    Ok(format!("{made} icons made, each drawn; others refused"))
}
