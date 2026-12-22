//! The power wheel, drawn over the HUD and under the screens while the
//! player holds its key. It is not a screen, and nothing on it takes the
//! focus. Every part is a control of KOTOR 2's own HUD layout (`mipc28x6`),
//! cloned, moved and resized:
//!
//! - Each entry is an action slot's frame (`BTN_ACTION0`) with the entry's
//!   icon in the slot's icon label (`LBL_ACTION0`). The entries stand on a
//!   ring round the middle of the frame. Entry 0 is at the top and the
//!   others follow clockwise.
//! - The entries stand in their groups (`WheelEntry::group`), with a small
//!   gap between two groups. The ring grows with the number of entries, so
//!   up to `RING_SHOWN` entries stand on it at once (`Ring`).
//! - The highlighted entry is drawn 1.2 times as large, with the frame's
//!   focused border.
//! - A kind of item of which the character carries two or more different
//!   items has one or two more frames stacked behind its entry, standing
//!   out towards the arc. When that entry is highlighted, those items stand
//!   on an arc straight outside it. The arc item that letting go uses has
//!   the focused border.
//! - The centre label names what letting go uses, in the HUD's own label
//!   look (`hud::label`).
//! - When the list has more entries than the ring shows, KOTOR 2's action
//!   arrows (`BTN_ACTIONUP0` and `BTN_ACTIONDOWN0`) stand above and below
//!   the label, to say the ring turns.
//! - A small dot shows where the player points. It is drawn like the HUD's
//!   own crosshair dot (`hud::dot_at`), a little larger, at the pointer.
//!
//! All sizes are fractions of the frame's height, called H here.

use fmt_odyssey::gui::{Control, Gui, align};

use crate::draw::{DrawList, Quad};
use crate::paint::{ControlState, Look, Painter, intersect, rect_of};
use crate::screens::hud::{BADGE_TALL, dot_at, label, ringed};
use crate::vm::{WheelEntry, WheelView};

/// An entry's side (H).
pub const ENTRY: f32 = 0.056;
/// The distance between the centres of two neighbouring entries on the
/// ring (H). The highlighted entry, 1.2 times as large, just touches its
/// neighbours.
const PITCH: f32 = ENTRY * 1.12;
/// The extra room between the last entry of one group and the first of the
/// next, as a share of `PITCH`.
const GROUP_GAP: f32 = 0.7;
/// The smallest radius of the ring, to each entry's centre (H). A ring of
/// few entries has this radius. A ring of more grows so that its entries
/// stand `PITCH` apart.
const RING_LEAST: f32 = 0.15;
/// How much larger the highlighted entry is drawn than the others.
pub const LIT_SIZE: f32 = 1.2;
/// The pointer must be at least this long to highlight an entry (H). A
/// pointer closer to the centre than this is in the wheel's centre, where
/// nothing is highlighted and letting go uses nothing.
pub const DEAD_IN: f32 = 0.08;
/// A highlighted entry stays highlighted while the pointer is at least this
/// long (H). A pointer moved back closer than this clears the highlight.
pub const DEAD_OUT: f32 = 0.07;
/// How far the arc stands beyond the ring, from the ring's radius to each
/// arc item's centre (H).
const ARC_BEYOND: f32 = 0.10;
/// An arc item's side (H).
pub const ARC_ENTRY: f32 = 0.056;
/// The most arc items shown at once.
pub const ARC_SHOWN: usize = 7;
/// The pointer reaches the arc when it is this much longer than the ring's
/// radius (H).
const ARC_IN: f32 = 0.06;
/// The pointer leaves the arc when it is less than this much longer than
/// the ring's radius (H).
const ARC_OUT: f32 = 0.04;
/// How far past the arc the pointer may go (H).
const PAST_ARC: f32 = 0.05;
/// The most entries the ring shows at once. A longer list turns the ring.
pub const RING_SHOWN: usize = 28;
/// The most frames drawn stacked behind an item kind's entry, one for each
/// different item past the first.
const STACKED: usize = 2;
/// How far each stacked frame stands out from the one before it, as a share
/// of the entry's side.
const STACK_STEP: f32 = 0.16;

/// How far bearing `a` is from bearing `b`, from -180 to 180 degrees.
pub use crate::radial::apart;

/// Where the ring's entries stand. Each entry is `PITCH` from the next, and
/// a change of group adds `GROUP_GAP` between two entries, also between the
/// last entry and the first. Entry 0 is at the top and the others follow
/// clockwise.
#[derive(Debug, Clone, PartialEq)]
pub struct Ring {
    /// Each entry's angle, in degrees clockwise from straight up.
    pub angles: Vec<f32>,
    /// The radius to each entry's centre (H).
    pub radius: f32,
}

impl Ring {
    /// The ring of entries whose groups are `groups`, in order.
    pub fn new(groups: &[u8]) -> Ring {
        let entries = groups.len();
        let gap = |at: usize| {
            let before = groups[(at + entries - 1) % entries];
            if entries > 1 && before != groups[at] {
                GROUP_GAP
            } else {
                0.0
            }
        };
        let gaps: Vec<f32> = (0..entries).map(gap).collect();
        let units = entries as f32 + gaps.iter().sum::<f32>();
        let mut at = 0.0;
        let angles = (0..entries)
            .map(|nth| {
                // Entry 0's own gap stands before it, at the end of the turn.
                if nth > 0 {
                    at += gaps[nth];
                }
                let angle = at * 360.0 / units;
                at += 1.0;
                angle
            })
            .collect();
        let radius = (units * PITCH / std::f32::consts::TAU).max(RING_LEAST);
        Ring { angles, radius }
    }

    /// The ring of the `RING_SHOWN` entries from `first` on, of a list
    /// whose entries' groups are `groups`. The list wraps round to its
    /// start.
    pub fn shown(groups: &[u8], first: usize) -> Ring {
        let entries = groups.len();
        let window: Vec<u8> = (0..entries.min(RING_SHOWN))
            .map(|slot| groups[(first + slot) % entries])
            .collect();
        Ring::new(&window)
    }

    /// The slot nearest to `bearing`. None on an empty ring.
    pub fn nearest(&self, bearing: f32) -> Option<usize> {
        let far = |slot: &usize| apart(bearing, self.angles[*slot]).abs();
        (0..self.angles.len()).min_by(|a, b| far(a).total_cmp(&far(b)))
    }

    /// The angle halfway between slot `a` and slot `b`.
    pub fn between(&self, a: usize, b: usize) -> f32 {
        let (a, b) = (self.angles[a], self.angles[b]);
        a + apart(b, a) / 2.0
    }

    /// The arc's radius (H). The right stick pushed all the way moves the
    /// pointer this far from the centre, so a full push reaches the arc.
    pub fn arc(&self) -> f32 {
        self.radius + ARC_BEYOND
    }

    /// The pointer reaches the arc beyond this length (H).
    pub fn arc_in(&self) -> f32 {
        self.radius + ARC_IN
    }

    /// The pointer leaves the arc inside this length (H).
    pub fn arc_out(&self) -> f32 {
        self.radius + ARC_OUT
    }

    /// The pointer's greatest length (H).
    pub fn reach(&self) -> f32 {
        self.arc() + PAST_ARC
    }

    /// The angle between two arc items (degrees). Two arc items stand as
    /// far apart as two entries on the ring.
    pub fn arc_step(&self) -> f32 {
        (PITCH / self.arc()).to_degrees()
    }
}

/// What the centre label says when the wheel has nothing to offer. No line
/// of KOTOR 2 fits, so these are kjk's own words.
const EMPTY: &[u8] = b"Nothing to use";
/// The radius of the pointer's dot, in pixels at a 1080-high layout. It is
/// larger than the crosshair's dot, so it reads over the entries' icons.
const POINTER_RADIUS: f32 = 5.0;
/// The gap between an arrow and the label it stands by (layout pixels).
const ARROW_GAP: f32 = 2.0;
/// Beyond each end of an arc of two or more items, the steps (`Ring::arc_step`)
/// from the end item to the middle of the small arrow along the arc, and
/// to the middle of the buttons that step that way (`arc_ends`).
const END_ARROW_AT: f32 = 0.7;
const END_BADGE_AT: f32 = 1.5;
/// The end arrow's length and width, and the end buttons' height, as
/// shares of an arc item's side. The arrow is narrow, so its point reads.
const END_ARROW: f32 = 0.5;
const END_ARROW_WIDE: f32 = 0.3;
const END_BADGE: f32 = 0.6;
/// What the wheel says under an end's buttons when its chord is held.
const HOLD: &[u8] = b"Hold";

/// The ring slot that shows list entry `at`, when the ring shows the list
/// of `entries` from `first` on. None when the entry is not on the ring.
pub fn ring_slot(at: usize, first: usize, entries: usize) -> Option<usize> {
    if entries == 0 {
        return None;
    }
    let slot = (at % entries + entries - first % entries) % entries;
    (slot < entries.min(RING_SHOWN)).then_some(slot)
}

/// The first arc item shown, when the arc of `items` items shows
/// `ARC_SHOWN` of them and the item at `arc_at` should stay in view, in
/// the middle when it can.
pub fn arc_window(arc_at: usize, items: usize) -> usize {
    arc_at
        .saturating_sub(ARC_SHOWN / 2)
        .min(items.saturating_sub(ARC_SHOWN))
}

/// The angle of the arc item at place `place` of the `shown` arc items,
/// `step` degrees apart, when the arc stands beyond the entry at angle
/// `entry` (degrees).
pub fn arc_angle(entry: f32, place: usize, shown: usize, step: f32) -> f32 {
    entry + (place as f32 - (shown as f32 - 1.0) / 2.0) * step
}

/// The point `radius` from `centre` at `degrees` clockwise from straight
/// up, in frame pixels.
fn point([x, y]: [f32; 2], radius: f32, degrees: f32) -> [f32; 2] {
    let turn = degrees.to_radians();
    [x + radius * turn.sin(), y - radius * turn.cos()]
}

/// What the centre label says of `entry`: its name, and then its count as
/// "x3" two spaces after it.
fn named(entry: &WheelEntry) -> Vec<u8> {
    let mut words = entry.name.clone();
    if let Some(count) = entry.count {
        words.extend(format!("  x{count}").into_bytes());
    }
    words
}

/// `control` moved to `rect` (left, top, width, height).
fn placed(control: &Control, rect: [f32; 4]) -> Control {
    let mut control = control.clone();
    control.extent.left = rect[0].round() as i32;
    control.extent.top = rect[1].round() as i32;
    control.extent.width = rect[2].round() as i32;
    control.extent.height = rect[3].round() as i32;
    control
}

/// Draws the frames stacked behind a slot for a kind of item of which the
/// character carries `kinds` different items: one frame for each item past
/// the first, at most `STACKED`. `frame` is the slot's own frame control,
/// and `rect` is where the slot stands (left, top, width, height). Each
/// stacked frame stands a little further out along `outward` than the one
/// before it, so the slot looks like the top of a pile. Only the part of a
/// stacked frame outside the slot is drawn, and each is fainter than the
/// one before it (`STACK_FADE`). They are drawn dimmed when the slot is
/// (`dim`). The power wheel, the HUD's action bar and the action bar setup
/// screen all draw their stacks so. The slot itself is drawn over them
/// afterwards.
pub(crate) fn stacked(
    frame: &Control,
    (kinds, dim): (u8, bool),
    (rect, outward): ([f32; 4], [f32; 2]),
    painter: &mut Painter,
    out: &mut DrawList,
) {
    let behind = usize::from(kinds).saturating_sub(1).min(STACKED);
    let state = ControlState {
        look: Look {
            dimmed: dim,
            ..Look::default()
        },
        ..ControlState::default()
    };
    let [x, y, w, h] = rect;
    for nth in (1..=behind).rev() {
        let shift = w.min(h) * STACK_STEP * nth as f32;
        let moved = [x + outward[0] * shift, y + outward[1] * shift, w, h];
        // The slot's frame is open in the middle. A stacked frame drawn
        // whole would show its edges through the slot as a second border,
        // so it is drawn only in the parts of the screen outside the slot.
        for clip in outside(rect, moved) {
            let from = out.quads.len();
            painter.control(&placed(frame, moved), &state, out);
            for quad in &mut out.quads[from..] {
                quad.clip = Some(quad.clip.map_or(clip, |inner| intersect(inner, clip)));
                quad.color[3] *= STACK_FADE.powi(nth as i32);
            }
        }
    }
}

/// How opaque each stacked frame is, compared with the frame in front of
/// it. The farther back a frame stands, the fainter it is drawn.
const STACK_FADE: f32 = 0.6;

/// The parts of `moved` that lie outside `slot` (left, top, width, height),
/// as at most two rectangles that do not overlap. The first is the band
/// above or below the slot, as wide as `moved`. The second is the band left
/// or right of the slot, only as tall as the slot. A stacked frame is moved
/// from the slot by less than the slot's size, so these two bands hold all
/// of it that the slot does not cover.
fn outside(slot: [f32; 4], moved: [f32; 4]) -> Vec<[f32; 4]> {
    let [x, y, w, h] = slot;
    let [mx, my, mw, mh] = moved;
    let mut parts = Vec::new();
    if my < y {
        parts.push([mx, my, mw, y - my]);
    } else if my > y {
        parts.push([mx, y + h, mw, my + mh - (y + h)]);
    }
    let (top, bottom) = (my.max(y), (my + mh).min(y + h));
    if mx > x {
        parts.push([x + w, top, mx + mw - (x + w), bottom - top]);
    } else if mx < x {
        parts.push([mx, top, x - mx, bottom - top]);
    }
    parts.retain(|[_, _, w, h]| *w > 0.0 && *h > 0.0);
    parts
}

/// The two controls an entry is drawn with: an action slot's frame and its
/// icon label.
struct Slot<'a> {
    frame: &'a Control,
    icon: &'a Control,
}

impl Slot<'_> {
    /// Draws the frames stacked behind an item kind's entry of `side`
    /// pixels centred on `at` (`stacked`). They stand out along `outward`,
    /// the way the kind's arc opens.
    fn stack(
        &self,
        entry: &WheelEntry,
        (at, outward): ([f32; 2], [f32; 2]),
        side: f32,
        painter: &mut Painter,
        out: &mut DrawList,
    ) {
        let rect = [at[0] - side / 2.0, at[1] - side / 2.0, side, side];
        let marks = (entry.kinds, entry.dim);
        stacked(self.frame, marks, (rect, outward), painter, out);
    }

    /// Draws `entry` as a square of `side` pixels centred on `at`, its
    /// frame focused when `focused`, and its count at its bottom right.
    fn draw(
        &self,
        entry: &WheelEntry,
        at: [f32; 2],
        side: f32,
        focused: bool,
        painter: &mut Painter,
        out: &mut DrawList,
    ) {
        let [x, y] = [at[0] - side / 2.0, at[1] - side / 2.0];
        let frame = ControlState {
            focused,
            selected: entry.lit,
            look: Look {
                dimmed: entry.dim,
                ..Look::default()
            },
            ..ControlState::default()
        };
        painter.control(&placed(self.frame, [x, y, side, side]), &frame, out);
        // The icon's width is the same fraction of its frame's width as the
        // HUD's own icon label is of its slot's frame.
        let share = (rect_of(self.icon)[2] / rect_of(self.frame)[2].max(1.0)).min(1.0);
        let inner = side * share;
        let rect = [at[0] - inner / 2.0, at[1] - inner / 2.0, inner, inner];
        let icon = ControlState {
            fill: Some(entry.icon.clone()),
            text: Some(Vec::new()),
            look: Look {
                dimmed: entry.dim,
                ..Look::default()
            },
            ..ControlState::default()
        };
        painter.control(&placed(self.icon, rect), &icon, out);
        if let Some(count) = entry.count {
            let base = painter.palette.base;
            let words = count.to_string();
            let rect = [x, y + side - 20.0, side - 4.0, 18.0];
            ringed(
                painter,
                words.as_bytes(),
                rect,
                align::RIGHT | align::BOTTOM,
                base,
                out,
            );
        }
    }
}

/// Draws KOTOR 2's action arrows that say the ring turns: the arrow that
/// turns it back with its bottom at `above`, and the arrow that turns it on
/// with its top at `below`, both centred on `x`. While a controller plays,
/// the buttons of Previous power stand left of the upper arrow and those of
/// Next power left of the lower one (the D-pad's down and up by
/// default). An arrow whose action has no buttons has none beside it.
fn arrows(
    gui: &Gui,
    wheel: &WheelView,
    x: f32,
    (above, below): (f32, f32),
    painter: &mut Painter,
    out: &mut DrawList,
) {
    let tags = ["BTN_ACTIONUP0", "BTN_ACTIONDOWN0"];
    for (nth, tag) in tags.into_iter().enumerate() {
        let Some(arrow) = gui.find(tag) else {
            continue;
        };
        let [_, _, w, h] = rect_of(arrow);
        let top = if nth == 0 {
            above - ARROW_GAP - h
        } else {
            below + ARROW_GAP
        };
        let left = x - w / 2.0;
        let from = out.quads.len();
        painter.control(
            &placed(arrow, [left, top, w, h]),
            &ControlState::default(),
            out,
        );
        if nth == 1 {
            // Both of KOTOR 2's arrows draw the same picture, which points
            // up. The arrow that turns the ring on is turned upside down,
            // as `Painter::scrollbar` turns its lower arrow.
            for quad in &mut out.quads[from..] {
                let [u0, v0, u1, v1] = quad.uv;
                quad.uv = [u0, v1, u1, v0];
                quad.rect[1] = 2.0 * top + h - quad.rect[1] - quad.rect[3];
            }
        }
        let badge = (wheel.bumpers.as_ref())
            .map(|bumpers| &bumpers[nth])
            .filter(|badge| !badge.is_empty());
        if let Some(badge) = badge {
            // Measured at its own shape first, then moved flush to the arrow.
            let tall = [top + (h - BADGE_TALL) / 2.0, BADGE_TALL];
            let wide = painter.badge_left(
                badge,
                [0.0, tall[0], BADGE_TALL * 3.0, tall[1]],
                &mut DrawList::default(),
            );
            let area = [left - ARROW_GAP - wide, tall[0], wide, tall[1]];
            painter.badge_left(badge, area, out);
        }
    }
}

/// While a controller plays, the buttons that step the arc beyond each of
/// its ends, `ends` (degrees): Next power's beyond the clockwise end, the
/// way it steps, and Previous power's beyond the other, each upright with
/// a small arrow (KOTOR 2's action arrow) between it and the end item,
/// pointing along the arc the way the buttons step. A chord shows all its
/// buttons; a held one says "Hold" under them. An end whose action is
/// unbound shows nothing. `arc` is the arc's centre, radius (pixels) and
/// step (degrees); `side` an arc item's side (pixels).
fn arc_ends(
    gui: &Gui,
    wheel: &WheelView,
    (centre, radius, step): ([f32; 2], f32, f32),
    ends: [f32; 2],
    side: f32,
    painter: &mut Painter,
    out: &mut DrawList,
) {
    let Some(bumpers) = wheel.bumpers.as_ref() else {
        return;
    };
    for (nth, end) in ends.into_iter().enumerate() {
        let badge = &bumpers[nth];
        if badge.is_empty() {
            continue;
        }
        // Previous power steps anticlockwise, Next power clockwise.
        let way = if nth == 0 { -1.0 } else { 1.0 };
        if let Some(arrow) = gui.find("BTN_ACTIONUP0") {
            let angle = end + way * step * END_ARROW_AT;
            let middle = point(centre, radius, angle);
            let (long, wide) = (side * END_ARROW, side * END_ARROW_WIDE);
            let rect = [middle[0] - wide / 2.0, middle[1] - long / 2.0, wide, long];
            let from = out.quads.len();
            painter.control(&placed(arrow, rect), &ControlState::default(), out);
            // The picture points up: turned to the arc's way there.
            turn(
                &mut out.quads[from..],
                middle,
                (angle + way * 90.0).to_radians(),
            );
        }
        let [x, y] = point(centre, radius, end + way * step * END_BADGE_AT);
        let tall = side * END_BADGE;
        let wide = painter.badge_left(
            badge,
            [0.0, 0.0, tall * 6.0, tall],
            &mut DrawList::default(),
        );
        let held = wheel.bumpers_held[nth];
        let words = if held { tall * 0.8 } else { 0.0 };
        let top = y - (tall + words) / 2.0;
        painter.badge_left(badge, [x - wide / 2.0, top, wide, tall], out);
        if held {
            let base = painter.palette.base;
            let rect = [x - side, top + tall, side * 2.0, words];
            ringed(painter, HOLD, rect, align::CENTRE | align::TOP, base, out);
        }
    }
}

/// `quads` turned `spin` radians clockwise about `middle`, as one picture.
fn turn(quads: &mut [Quad], middle: [f32; 2], spin: f32) {
    let (sin, cos) = spin.sin_cos();
    for quad in quads {
        let [x, y, w, h] = quad.rect;
        let (dx, dy) = (x + w / 2.0 - middle[0], y + h / 2.0 - middle[1]);
        let (tx, ty) = (dx * cos - dy * sin, dx * sin + dy * cos);
        quad.rect = [middle[0] + tx - w / 2.0, middle[1] + ty - h / 2.0, w, h];
        quad.spin += spin;
    }
}

/// The wheel in the frame of the HUD's layout `gui`, as placed for the
/// window. `pixel` is one of the display's physical pixels in layout
/// pixels (`draw::Sizing::pixel`).
pub fn draw(gui: &Gui, wheel: &WheelView, pixel: f32, painter: &mut Painter) -> DrawList {
    let (width, height) = gui.frame();
    let mut out = DrawList {
        size: (width as f32, height as f32),
        ..DrawList::default()
    };
    let tall = height as f32;
    let centre = [width as f32 / 2.0, tall / 2.0];
    let entries = wheel.entries.len();
    let groups: Vec<u8> = wheel.entries.iter().map(|entry| entry.group).collect();
    let ring = Ring::shown(&groups, wheel.first);
    let shown = ring.angles.len();
    let [x, y] = wheel.pointer;
    let mut pointer = [centre[0] + x * tall, centre[1] - y * tall];
    let lit = wheel.at.and_then(|at| ring_slot(at, wheel.first, entries));
    if let (Some(frame), Some(icon)) = (gui.find("BTN_ACTION0"), gui.find("LBL_ACTION0")) {
        let slot = Slot { frame, icon };
        let on_ring = |at: usize| {
            let entry = &wheel.entries[(wheel.first + at) % entries];
            let angle = ring.angles[at];
            let outward = point([0.0, 0.0], 1.0, angle);
            (entry, (point(centre, ring.radius * tall, angle), outward))
        };
        for at in (0..shown).filter(|at| Some(*at) != lit) {
            let (entry, place) = on_ring(at);
            let side = ENTRY * tall;
            slot.stack(entry, place, side, painter, &mut out);
            slot.draw(entry, place.0, side, false, painter, &mut out);
        }
        if let Some(at) = lit {
            let (entry, place) = on_ring(at);
            let side = ENTRY * LIT_SIZE * tall;
            if wheel.arc.is_empty() {
                slot.stack(entry, place, side, painter, &mut out);
            }
            slot.draw(entry, place.0, side, true, painter, &mut out);
            let items = wheel.arc.len();
            let from = arc_window(wheel.arc_at.unwrap_or(0), items);
            let arc_shown = items.min(ARC_SHOWN);
            for place in 0..arc_shown {
                let angle = arc_angle(ring.angles[at], place, arc_shown, ring.arc_step());
                let item = from + place;
                let focused = wheel.arc_at == Some(item);
                let at = point(centre, ring.arc() * tall, angle);
                if focused && wheel.stick_in_arc {
                    pointer = at;
                }
                slot.draw(
                    &wheel.arc[item],
                    at,
                    ARC_ENTRY * tall,
                    focused,
                    painter,
                    &mut out,
                );
            }
            if arc_shown >= 2 {
                let end = |place| arc_angle(ring.angles[at], place, arc_shown, ring.arc_step());
                let arc = (centre, ring.arc() * tall, ring.arc_step());
                let ends = [end(0), end(arc_shown - 1)];
                arc_ends(gui, wheel, arc, ends, ARC_ENTRY * tall, painter, &mut out);
            }
        }
    }
    let words = if entries == 0 {
        Some(EMPTY.to_vec())
    } else if wheel.arc.is_empty() {
        wheel.at.and_then(|at| wheel.entries.get(at)).map(named)
    } else {
        wheel.arc_at.and_then(|at| wheel.arc.get(at)).map(named)
    };
    let centred = |[wide, high]: [f32; 2]| [centre[0] - wide / 2.0, centre[1] - high / 2.0];
    let said = words.and_then(|words| label(gui, &words, &centred, painter, &mut out));
    let (above, below) = said.map_or((centre[1], centre[1]), |[_, top, _, high]| {
        (top, top + high)
    });
    if entries > RING_SHOWN && wheel.arc.is_empty() {
        arrows(gui, wheel, centre[0], (above, below), painter, &mut out);
    }
    let tint = painter.interface_colour();
    out.quads
        .extend(dot_at(pointer, tall, POINTER_RADIUS, pixel, tint));
    out
}
