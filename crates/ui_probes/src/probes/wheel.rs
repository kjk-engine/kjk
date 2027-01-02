//! The power wheel's drawing (`kjk_game::screens::wheel`).

use fmt_odyssey::gui::{Border, Control, Gui};

use super::menus::root;
use super::paint::{Fake, button};
use super::{Check, check, expect};
use crate::draw::{DrawList, TextureId, Textures};
use crate::paint::{Painter, Palette};
use crate::screens::wheel::{ARC_ENTRY, Ring, draw};
use crate::skin::Source;
use crate::vm::{WheelEntry, WheelView};

/// The frame's height in the probe's layout (layout pixels).
const TALL: i32 = 600;
/// The textures of an entry's frame and of the label's backing.
const FRAME: &str = "lbl_mibox00";
const BACKING: &str = "lbl_mimidbot";

/// A control with `texture` as its border's corner, edge and fill.
fn bordered(tag: &str, rect: [i32; 4], texture: &str) -> Control {
    Control {
        border: Some(Border {
            corner: texture.into(),
            edge: texture.into(),
            fill: texture.into(),
            dimension: 4,
            ..Border::default()
        }),
        ..button(tag, rect, b"")
    }
}

/// The HUD layout's controls the wheel clones.
fn layout() -> Gui {
    root(
        800,
        TALL,
        vec![
            bordered("BTN_ACTION0", [100, 500, 40, 40], FRAME),
            button("LBL_ACTION0", [100, 500, 40, 40], b""),
            bordered("LBL_MOULDING3", [300, 500, 100, 20], BACKING),
            button("LBL_ACTIONDESC", [300, 500, 100, 20], b""),
            bordered("BTN_ACTIONUP0", [450, 500, 16, 16], "lbl_miarrow"),
            bordered("BTN_ACTIONDOWN0", [470, 500, 16, 16], "lbl_miarrow"),
        ],
    )
}

/// `count` entries whose icons are named `prefix` and their number.
fn entries(prefix: &str, count: usize) -> Vec<WheelEntry> {
    (0..count)
        .map(|n| WheelEntry {
            icon: format!("{prefix}{n}"),
            name: vec![(n % 4) as u8],
            count: Some(n as u32 + 1),
            ..WheelEntry::default()
        })
        .collect()
}

/// The wheel drawn, and the fake textures it was drawn with.
fn drawn(wheel: &WheelView) -> (DrawList, Fake) {
    let mut fake = Fake::new();
    let out = draw(
        &layout(),
        wheel,
        1.0,
        &mut Painter::new(&mut fake, Palette::tsl()),
    );
    (out, fake)
}

/// The middle of the solid quads drawn (the pointer's dot), in frame
/// pixels, and how many there are.
fn dot_of(out: &DrawList) -> Option<([f32; 2], usize)> {
    let solid: Vec<[f32; 4]> = out
        .quads
        .iter()
        .filter(|quad| quad.texture == TextureId::WHITE)
        .map(|quad| quad.rect)
        .collect();
    let left = solid.iter().map(|rect| rect[0]).reduce(f32::min)?;
    let right = solid
        .iter()
        .map(|rect| rect[0] + rect[2])
        .reduce(f32::max)?;
    let top = solid.iter().map(|rect| rect[1]).reduce(f32::min)?;
    let bottom = solid
        .iter()
        .map(|rect| rect[1] + rect[3])
        .reduce(f32::max)?;
    Some(([(left + right) / 2.0, (top + bottom) / 2.0], solid.len()))
}

/// The quads drawn with the texture `name`.
fn quads_of(out: &DrawList, fake: &mut Fake, name: &str) -> Vec<[f32; 4]> {
    let id = fake.texture(Source::Campaign, name);
    out.quads
        .iter()
        .filter(|quad| Some(quad.texture) == id)
        .map(|quad| quad.rect)
        .collect()
}

/// A wheel of 8 entries with entry 2 highlighted and a 5-item arc beyond
/// it draws entry 2's icon 1.2 times as large as the others, and the five
/// arc items beyond the ring's outer edge. A wheel with nothing to offer
/// draws its centre label and no entry. The pointer's dot stands where
/// the player points.
pub(super) fn all() -> Vec<Check> {
    let full = WheelView {
        entries: entries("e", 8),
        at: Some(2),
        arc: entries("a", 5),
        arc_at: Some(2),
        pointer: [0.1, -0.05],
        ..WheelView::default()
    };
    let (out, mut fake) = drawn(&full);
    let side = |name: &str, fake: &mut Fake| quads_of(&out, fake, name).first().map(|rect| rect[2]);
    let (plain, lit) = (side("e0", &mut fake), side("e2", &mut fake));
    let grown = plain
        .zip(lit)
        .is_some_and(|(plain, lit)| (lit / plain - 1.2).abs() < 0.03);
    let tall = TALL as f32;
    let inner_edge = (Ring::new(&[0; 8]).arc() - ARC_ENTRY / 2.0) * tall;
    let beyond = (0..5)
        .flat_map(|n| quads_of(&out, &mut fake, &format!("a{n}")))
        .filter(|[x, y, w, h]| {
            let (dx, dy) = (x + w / 2.0 - 400.0, y + h / 2.0 - tall / 2.0);
            (dx * dx + dy * dy).sqrt() - w / 2.0 >= inner_edge - 1.0
        })
        .count();
    // The pointer 0.1 H right of the centre and 0.05 H below it, on a frame
    // 800 wide and 600 tall.
    let pointed = dot_of(&out).map(|(middle, _)| middle);
    let want = [400.0 + 0.1 * tall, tall / 2.0 + 0.05 * tall];
    let dot_placed =
        pointed.is_some_and(|[x, y]| (x - want[0]).abs() < 1.0 && (y - want[1]).abs() < 1.0);
    let (pad, mut pad_fake) = drawn(&WheelView {
        stick_in_arc: true,
        arc_at: Some(1),
        ..full.clone()
    });
    let selected = quads_of(&pad, &mut pad_fake, "a1");
    let pad_dot = dot_of(&pad).map(|(middle, _)| middle);
    let over_selected = selected.iter().any(|[x, y, w, h]| {
        pad_dot.is_some_and(|[px, py]| {
            (px - x - w / 2.0).abs() < 1.0 && (py - y - h / 2.0).abs() < 1.0
        })
    });
    let (bare, mut bare_fake) = drawn(&WheelView::default());
    let frames = quads_of(&bare, &mut bare_fake, FRAME).len();
    let backing = quads_of(&bare, &mut bare_fake, BACKING).len();
    let dot = dot_of(&bare).map_or(0, |(_, quads)| quads);
    // Nothing else is drawn. The wheel's key no longer stands under the
    // label, so no words of a key are drawn.
    let letters = bare.quads.len() - backing - dot;
    let only_label = frames == 0 && backing > 0 && letters == 0 && dot > 0;
    // An entry the character cannot use is drawn faded and grey. The others
    // are drawn in full colour.
    let mut dimmed = entries("d", 3);
    dimmed[1].dim = true;
    let (out, mut fake) = drawn(&WheelView {
        entries: dimmed,
        ..WheelView::default()
    });
    let looks = |name: &str, fake: &mut Fake| {
        let id = fake.texture(Source::Campaign, name);
        let quads: Vec<_> = out
            .quads
            .iter()
            .filter(|quad| Some(quad.texture) == id)
            .collect();
        let grey = !quads.is_empty() && quads.iter().all(|quad| quad.grey && quad.color[3] < 1.0);
        let full = !quads.is_empty() && quads.iter().all(|quad| !quad.grey);
        (grey, full)
    };
    let greyed = [
        looks("d0", &mut fake),
        looks("d1", &mut fake),
        looks("d2", &mut fake),
    ];
    let grey_check = check(
        "power_wheel_dimmed_grey",
        expect(
            &format!("entries 0 to 2 as (grey, full colour): {greyed:?}"),
            greyed == [(false, true), (true, false), (false, true)],
        )
        .map(|()| {
            "an entry the character cannot use is drawn faded and grey, the others in full colour"
                .into()
        }),
    );
    let stick = check(
        "power_wheel_stick_arc_pointer",
        expect(
            "the stick pointer is over the selected arc icon",
            over_selected,
        )
        .map(|()| "stick pointer follows the selected arc item".into()),
    );
    let mut checks = vec![stick, grey_check, check(
        "power_wheel_drawn",
        expect(
            &format!(
                "entry side {plain:?}, highlighted {lit:?}, arc items beyond the ring {beyond}, pointer's dot at {pointed:?} for {want:?}, empty wheel frames {frames}, backing {backing}, letters {letters}, dot quads {dot}"
            ),
            grown && beyond == 5 && dot_placed && only_label,
        )
        .map(|()| {
            "the highlighted entry 1.2 times as large, 5 arc items beyond the ring, the pointer's dot where the player points, the empty wheel its label and the dot, with no key".into()
        }),
    )];
    checks.push(arc_ends());
    checks
}

/// The angle from `a` to `b` (degrees), from -180 to 180.
fn apart(a: f32, b: f32) -> f32 {
    (b - a + 540.0).rem_euclid(360.0) - 180.0
}

/// The buttons that step the arc, beyond its ends (`screens::wheel`,
/// `arc_ends`). A wheel of 8 entries with a 5-item arc beyond the entry at
/// the top, the right, the bottom and the left (entries 0, 2, 4 and 6):
/// - Next power's buttons beyond the clockwise end (past the last arc
///   item, under two steps on), Previous power's beyond the other, both
///   upright.
/// - An arrow by each, turned along the arc to point from the end item
///   toward its buttons: the way they step.
/// - A held chord says "Hold" under its buttons, which move up to make
///   room.
/// - Previous power unbound: Next power's end alone, one arrow; both
///   unbound or the keys playing (no buttons): nothing at the ends. An arc
///   of one item: nothing at its ends.
/// - Any name the game gives (a chord, a PlayStation glyph) is drawn.
fn arc_ends() -> Check {
    let tall = TALL as f32;
    let centre = [400.0, tall / 2.0];
    let (back, on) = ("kjkpad_xbox_dpaddown", "kjkpad_xbox_dpadup");
    let wheel = |at: usize, bumpers: Option<[&str; 2]>, held: [bool; 2]| WheelView {
        entries: entries("e", 8),
        at: Some(at),
        arc: entries("a", 5),
        arc_at: Some(2),
        bumpers: bumpers.map(|names| names.map(str::to_string)),
        bumpers_held: held,
        ..WheelView::default()
    };
    let middle = |rect: [f32; 4]| [rect[0] + rect[2] / 2.0, rect[1] + rect[3] / 2.0];
    let bearing = |[x, y]: [f32; 2]| (x - centre[0]).atan2(centre[1] - y).to_degrees();
    let arrows = |out: &DrawList, fake: &mut Fake| {
        let id = fake.texture(Source::Campaign, "lbl_miarrow");
        (out.quads.iter())
            .filter(|quad| Some(quad.texture) == id)
            .map(|quad| (middle(quad.rect), quad.spin))
            .collect::<Vec<_>>()
    };
    let mut wrong = Vec::new();
    let mut seen = Vec::new();
    let mut arrows_each = 0;
    for at in [0, 2, 4, 6] {
        let (out, mut fake) = drawn(&wheel(at, Some([back, on]), [false; 2]));
        let first = quads_of(&out, &mut fake, "a0").first().copied().map(middle);
        let last = quads_of(&out, &mut fake, "a4").first().copied().map(middle);
        let second = quads_of(&out, &mut fake, "a1").first().copied().map(middle);
        let badge = |name: &str, fake: &mut Fake| {
            let id = fake.texture(Source::Campaign, name);
            (out.quads.iter())
                .find(|quad| Some(quad.texture) == id)
                .copied()
        };
        let (Some(first), Some(last), Some(second), Some(back_quad), Some(on_quad)) = (
            first,
            last,
            second,
            badge(back, &mut fake),
            badge(on, &mut fake),
        ) else {
            wrong.push(format!("entry {at}: an arc item or a badge not drawn"));
            continue;
        };
        let step = apart(bearing(first), bearing(second));
        let (back_at, on_at) = (middle(back_quad.rect), middle(on_quad.rect));
        let past_last = apart(bearing(last), bearing(on_at));
        let before_first = apart(bearing(first), bearing(back_at));
        let upright = back_quad.spin == 0.0 && on_quad.spin == 0.0;
        let turned = arrows(&out, &mut fake);
        arrows_each = turned.len() / 2;
        // Each arrow quad points toward the badge nearer it.
        let pointing = !turned.is_empty()
            && turned.iter().all(|([x, y], spin)| {
                let to = |[bx, by]: [f32; 2]| (bx - x).hypot(by - y);
                let near = if to(back_at) < to(on_at) {
                    back_at
                } else {
                    on_at
                };
                let (dx, dy) = (spin.sin(), -spin.cos());
                (near[0] - x) * dx + (near[1] - y) * dy > 0.0
            });
        seen.push(format!(
            "entry {at}: step {step:.1}, next {past_last:.1} past the last, previous \
             {before_first:.1} before the first, upright {upright}, arrows {} pointing {pointing}",
            turned.len()
        ));
        let ok = step > 0.0
            && past_last > 0.0
            && past_last < 2.0 * step
            && before_first < 0.0
            && before_first > -2.0 * step
            && upright
            && pointing
            && turned.len() % 2 == 0;
        if !ok {
            wrong.push(format!("entry {at}"));
        }
    }
    let count = |view: &WheelView, name: &str| {
        let (out, mut fake) = drawn(view);
        (
            quads_of(&out, &mut fake, name).len(),
            arrows(&out, &mut fake).len(),
            out.quads.len(),
        )
    };
    // A held chord's buttons move up by half the "Hold" line under them
    // (the probe's fonts draw no letters).
    let top = |held: [bool; 2]| {
        let (out, mut fake) = drawn(&wheel(0, Some([back, on]), held));
        [back, on].map(|name| quads_of(&out, &mut fake, name).first().map(|rect| rect[1]))
    };
    let (plain, held) = (top([false; 2]), top([true, false]));
    let one = count(&wheel(0, Some(["", on]), [false; 2]), on);
    let one_back = count(&wheel(0, Some(["", on]), [false; 2]), back).0;
    let none = count(&wheel(0, Some(["", ""]), [false; 2]), back);
    let keys = count(&wheel(0, None, [false; 2]), back);
    let chord = count(
        &wheel(0, Some([back, "kjkpad_xbox_lb+dpadup"]), [false; 2]),
        "kjkpad_xbox_lb+dpadup",
    )
    .0;
    let ps = "kjkpad_playstation_dpaddown";
    let playstation = count(
        &wheel(0, Some([ps, "kjkpad_playstation_dpadup"]), [false; 2]),
        ps,
    )
    .0;
    let short = WheelView {
        arc: entries("a", 1),
        arc_at: Some(0),
        ..wheel(0, Some([back, on]), [false; 2])
    };
    let single = count(&short, back);
    seen.push(format!(
        "badge tops plain {plain:?}, Previous held {held:?}; one unbound {one:?} (back {one_back}); both {none:?}; \
         keys {keys:?}; chord {chord}; playstation {playstation}; one-item arc {single:?}"
    ));
    let lifted = matches!((plain, held), ([Some(a), Some(b)], [Some(c), Some(d)]) if c < a - 1.0 && (d - b).abs() < 0.01);
    let ok = lifted
        && one.0 == 1
        && one.1 == arrows_each
        && one_back == 0
        && none.0 == 0
        && none.1 == 0
        && keys.0 == 0
        && keys.1 == 0
        && chord == 1
        && playstation == 1
        && single.0 == 0
        && single.1 == 0;
    if !ok {
        wrong.push("bindings".into());
    }
    check(
        "power_wheel_arc_ends",
        expect(&format!("{seen:?}; wrong {wrong:?}"), wrong.is_empty()).map(|()| {
            "the arc's step buttons beyond its ends, upright, arrows pointing the way they step, \
             held marked, each end gone when unbound"
                .into()
        }),
    )
}
