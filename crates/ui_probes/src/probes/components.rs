//! kjk's components (`crate::components`) painted on their own.

use fmt_odyssey::gui::{Border, Component as Placed, Control, Kind};

use super::paint::{Fake, button};
use super::{Check, check, expect};
use crate::draw::DrawList;
use crate::paint::{ControlState, Painter, Palette};

/// The slider in its look of squares (`components::slider`). Its sixteen
/// squares light from the left end to the value. With a normal value the
/// screen gives (`centre`), they light from the normal to the value on
/// either side of it. At the normal itself no square is lit, and a tick
/// across the squares marks the normal. A
/// greyed slider draws in the palette's greyed colour. The slider's
/// default look is KOTOR's wedge, which the painter draws and the
/// component leaves alone.
pub(super) fn slider() -> Vec<Check> {
    let mut fake = Fake::new();
    let mut painter = Painter::new(&mut fake, Palette::k1());
    let greyed_colour = painter.palette.disabled;
    let slider = |look: Option<&str>| Control {
        kind: Kind::Slider,
        border: Some(Border {
            fill: "slider_art".into(),
            ..Border::default()
        }),
        component: Some(Box::new(Placed {
            name: "slider".into(),
            options: look
                .map(|look| ("look".to_string(), look.to_string()))
                .into_iter()
                .collect(),
        })),
        ..button("SLI_ROW0", [0, 0, 160, 20], b"")
    };
    let state = |value: f32, centre: Option<f32>, greyed: bool| {
        let mut state = ControlState {
            value: Some(value),
            disabled: greyed,
            ..ControlState::default()
        };
        if let Some(centre) = centre {
            state.values.push(("centre", centre));
        }
        state
    };
    // The squares lit, by their left edges in order, and the colour of the
    // first quad drawn.
    let mut lit = |look: Option<&str>, state: &ControlState| {
        let mut out = DrawList::default();
        crate::components::paint(&slider(look), state, &mut painter, &mut out);
        let mut lefts: Vec<f32> = (out.quads.iter())
            .filter(|quad| (quad.color[3] - 0.42).abs() < 0.01)
            .map(|quad| quad.rect[0])
            .collect();
        lefts.sort_by(f32::total_cmp);
        let colour = out
            .quads
            .first()
            .map(|quad| [quad.color[0], quad.color[1], quad.color[2]]);
        // The middle of each quad drawn whole and as tall as the squares,
        // which only the tick at the normal is.
        let ticks: Vec<f32> = (out.quads.iter())
            .filter(|quad| quad.color[3] >= 0.99 && quad.rect[3] >= 15.0 && quad.rect[2] < 4.0)
            .map(|quad| quad.rect[0] + quad.rect[2] / 2.0)
            .collect();
        (lefts, colour, out.quads.len(), ticks)
    };
    let squares = Some("squares");
    let (half, _, _, _) = lit(squares, &state(0.5, None, false));
    let (above, _, _, off_normal) = lit(squares, &state(0.75, Some(0.5), false));
    let (below, _, _, _) = lit(squares, &state(0.25, Some(0.5), false));
    let (normal, _, _, tick) = lit(squares, &state(0.5, Some(0.5), false));
    let (_, greyed, _, _) = lit(squares, &state(0.5, None, true));
    let (_, _, wedge, _) = lit(None, &state(0.5, None, false));
    // At its normal under digits 40 pixels wide, the tick's two ends
    // above and below them, as the short whole quads near the middle.
    let mut under_digits = state(0.5, Some(0.5), false);
    under_digits.values.push(("underlay", 40.0));
    let stubs = {
        let mut out = DrawList::default();
        crate::components::paint(&slider(squares), &under_digits, &mut painter, &mut out);
        (out.quads.iter())
            .filter(|quad| quad.color[3] >= 0.99 && quad.rect[2] < 4.0 && quad.rect[3] < 6.0)
            .filter(|quad| (quad.rect[0] + quad.rect[2] / 2.0 - 80.0).abs() < 3.0)
            .filter(|quad| quad.rect[1] < 15.0)
            .count()
    };
    let side = |lefts: &[f32]| lefts.first().copied();
    vec![check("slider_squares", {
        expect(
            &format!("half way lights the first 8 squares: {half:?}"),
            half.len() == 8 && side(&half) == Some(0.0),
        )
        .and_then(|()| {
            expect(
                &format!("from a normal at the middle, three quarters lights 4 squares right of it: {above:?}"),
                above.len() == 4 && above.first() > half.last(),
            )
        })
        .and_then(|()| {
            expect(
                &format!("one quarter lights the 4 squares left of the middle: {below:?}"),
                below.len() == 4 && side(&below) == side(&half[4..]),
            )
        })
        .and_then(|()| {
            expect(
                &format!(
                    "at its normal no square is lit and one tick crosses the squares at the middle: {normal:?} {tick:?}, and none off it: {off_normal:?}"
                ),
                normal.is_empty()
                    && tick.len() == 1
                    && tick.iter().all(|x| (x - 80.0).abs() < 3.0)
                    && off_normal.is_empty(),
            )
        })
        .and_then(|()| {
            expect(
                &format!("under the digits the tick at the normal is two ends, above and below them: {stubs}"),
                stubs == 2,
            )
        })
        .and_then(|()| {
            expect(
                &format!("a greyed slider draws in the greyed colour: {greyed:?} {greyed_colour:?}"),
                greyed.is_some_and(|colour| {
                    (0..3).all(|at| (colour[at] - greyed_colour[at]).abs() < 0.01)
                }),
            )
        })
        .and_then(|()| {
            expect(
                &format!("KOTOR's wedge is left to the painter: {wedge} quads"),
                wedge == 0,
            )
        })
        .map(|()| "squares lit from the end and from a normal, a tick at the normal, greyed, KOTOR's wedge left alone".into())
    })]
}
