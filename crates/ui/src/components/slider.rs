//! A slider for any value, not only a volume. KOTOR's slider is a wedge
//! that grows from quiet to loud, which reads wrong for a value with no
//! low and high, such as an exposure or a strength whose normal is in the
//! middle. The `volume` look keeps KOTOR's wedge. The other looks draw the
//! same slider's art without its wedge. `level` and `centred` draw the frame's
//! rim, a flat bar cut from the wedge's full end, and KOTOR's thumb. `squares`
//! draws a row of squares cut from the wedge's full end, lit up to the value,
//! over a row of ticks.

use fmt_odyssey::gui::{Component as Placed, Control};

use super::{Component, Opt};
use crate::draw::{DrawList, Quad};
use crate::paint::{ControlState, Painter, rect_of, rgba};

pub struct Slider;

/// How the slider shows its value.
#[derive(PartialEq)]
enum Look {
    /// KOTOR's wedge, from quiet to loud.
    Volume,
    /// A flat bar from the left end to the value, for an amount from none
    /// to full.
    Level,
    /// A flat bar from a mark (the option `centre`) to the value, for a
    /// value with a normal in the middle.
    Centred,
    /// A row of squares, lit from the left end to the value, or from the
    /// screen's `centre` to the value when the screen gives one.
    Squares,
}

impl Look {
    fn of(placed: &Placed, state: &ControlState) -> Look {
        match placed.option("look") {
            Some("squares") => Look::Squares,
            _ if state.value_named("centre").is_some() => Look::Centred,
            Some("level") => Look::Level,
            Some("centred") => Look::Centred,
            _ => Look::Volume,
        }
    }
}

/// The share of the slider's art, along its height, that its rim takes at
/// the top and at the bottom, and along its width at each end.
const RIM_DOWN: f32 = 0.16;
const RIM_ACROSS: f32 = 0.008;
/// Where the wedge is full, near the art's right end, and the band of its
/// height the bar is cut from.
const FULL: [f32; 4] = [0.94, 0.32, 0.96, 0.68];
/// The bar's height, as a share of the slider's.
const BAR: f32 = 0.36;
/// The alpha of the thumb drawn at the centre mark.
const MARK_ALPHA: f32 = 0.45;
/// The `squares` look: how many squares, the gap between two as a share of a
/// square's width, the share of the slider's height the squares take, and the
/// alpha of an unlit square's outline and of a tick.
const SQUARES: usize = 16;
const GAP: f32 = 0.3;
pub(crate) const SQUARE_DOWN: f32 = 0.8;
const UNLIT_ALPHA: f32 = 0.4;
/// The alpha of a lit square's fill. Its outline is drawn whole. The fill is
/// partial so that a value laid over the squares stays readable.
const LIT_FILL: f32 = 0.42;
/// The alpha of the dark plate drawn under a value laid over the squares.
const UNDERLAY: f32 = 0.45;
/// How much of the squares' height each end of the tick at the normal
/// takes, where the value's digits stand over the normal.
const TICK_STUB: f32 = 0.2;
/// The thinnest a square's outline or a tick is drawn, in layout pixels, so it
/// stays whole at 1080p.
const MIN_LINE: f32 = 0.5;
/// The ticks under the squares, as shares of the slider's width.
const TICKS: [f32; 5] = [0.0, 0.25, 0.5, 0.75, 1.0];

impl Component for Slider {
    fn name(&self) -> &'static str {
        "slider"
    }

    fn options(&self) -> &'static [Opt] {
        &[
            Opt {
                name: "look",
                sets: "how the value shows: `volume` (KOTOR's wedge, the default), `level` (a flat bar from the left), `centred` (a flat bar from the mark at `centre`) or `squares` (a row of squares lit up to the value)",
                read: |value, _| match value.as_str() {
                    Some(look @ ("volume" | "level" | "centred" | "squares")) => {
                        Ok(look.to_string())
                    }
                    _ => Err("a look is `volume`, `level`, `centred` or `squares`".to_string()),
                },
            },
            Opt {
                name: "gap",
                sets: "the share of the `squares` look's width left empty in the middle, for a label laid over the slider; the squares then stand in two halves; 0 by default",
                read: |value, _| match value.as_float().or(value.as_integer().map(|n| n as f64)) {
                    Some(gap) if (0.0..=0.8).contains(&gap) => Ok(gap.to_string()),
                    _ => Err("a gap is a number from 0 to 0.8".to_string()),
                },
            },
            Opt {
                name: "centre",
                sets: "where the `centred` look's mark sits, from 0 (the left end) to 1 (the right end); 0.5 by default",
                read: |value, _| match value.as_float().or(value.as_integer().map(|n| n as f64)) {
                    Some(at) if (0.0..=1.0).contains(&at) => Ok(at.to_string()),
                    _ => Err("a centre is a number from 0 to 1".to_string()),
                },
            },
        ]
    }

    fn values(&self) -> &'static [(&'static str, &'static str)] {
        &[
            (
                "underlay",
                "the width, in layout pixels, of a dark plate drawn over the middle of the `squares` look, for a value the screen lays over the squares",
            ),
            (
                "centre",
                "where the mark sits, from 0 to 1, for a value whose normal the screen knows; it draws the `centred` look unless the option `look` is `squares`, whose squares then light from the mark",
            ),
        ]
    }

    fn draws_whole(&self, placed: &Placed, state: &ControlState) -> bool {
        Look::of(placed, state) != Look::Volume
    }

    fn paint(
        &self,
        control: &Control,
        placed: &Placed,
        state: &ControlState,
        painter: &mut Painter,
        out: &mut DrawList,
    ) {
        let look = Look::of(placed, state);
        if look == Look::Volume {
            return;
        }
        let Some(border) = control.border.as_ref() else {
            return;
        };
        let [l, t, w, h] = rect_of(control);
        let tint = if state.disabled || state.look.greyed {
            painter.palette.disabled
        } else {
            painter.color(border.color)
        };
        let source = painter.source;
        if look == Look::Squares {
            let Some(art) = painter.textures.texture(source, &border.fill) else {
                return;
            };
            let mut full = |rect: [f32; 4], alpha: f32| {
                out.quads.push(Quad {
                    uv: FULL,
                    ..Quad::image(rect, art, rgba(tint, alpha))
                });
            };
            let value = state.value.unwrap_or(0.0).clamp(0.0, 1.0);
            let from = state.value_named("centre").unwrap_or(0.0).clamp(0.0, 1.0);
            let count = SQUARES as f32;
            let centred = state.value_named("centre").is_some();
            let (a, b) = (
                (from.min(value) * count).round(),
                (from.max(value) * count).round(),
            );
            // A value at its normal lights no square. A tick across the
            // squares marks it, so the row never reads as empty.
            let at_normal = centred && a == b;
            // With a gap, the squares stand in two halves and the label sits between them.
            let gap =
                (placed.option("gap").and_then(|gap| gap.parse::<f32>().ok())).unwrap_or(0.0) * w;
            let per = if gap > 0.0 { count / 2.0 } else { count };
            let run = if gap > 0.0 { (w - gap) / 2.0 } else { w };
            let side = run / (per + GAP * (per - 1.0));
            let (down, line) = (h * SQUARE_DOWN, (side * 0.16).max(MIN_LINE));
            for at in 0..SQUARES {
                let (start, nth) = if (at as f32) < per {
                    (l, at as f32)
                } else {
                    (l + run + gap, at as f32 - per)
                };
                let x = start + nth * side * (1.0 + GAP);
                let lit = (at as f32) >= a && (at as f32) < b;
                if lit {
                    full([x, t, side, down], LIT_FILL);
                }
                let edge = if lit { 1.0 } else { UNLIT_ALPHA };
                full([x, t, side, line], edge);
                full([x, t + down - line, side, line], edge);
                full([x, t + line, line, down - 2.0 * line], edge);
                full([x + side - line, t + line, line, down - 2.0 * line], edge);
            }
            // Where a share of the value sits along the slider. None is under the label.
            let along = |share: f32| {
                if gap <= 0.0 {
                    Some(l + (w - line) * share)
                } else if share < 0.5 {
                    Some(l + (run - line) * share * 2.0)
                } else if share > 0.5 {
                    Some(l + run + gap + (run - line) * (share - 0.5) * 2.0)
                } else {
                    None
                }
            };
            for x in TICKS.into_iter().filter_map(along) {
                full(
                    [x, t + down + line, line, h - down - 2.0 * line],
                    UNLIT_ALPHA,
                );
            }
            // The value the screen lays over the middle squares, as wide as
            // its digits, on a dark plate of that width. The squares beside
            // the digits stay in sight.
            let digits = state
                .value_named("underlay")
                .map(|width| width.clamp(0.0, w.max(0.0)))
                .map(|width| (l + (w - width) / 2.0, width));
            if let Some(x) = along(from).filter(|_| centred) {
                full([x, t + down + line, line, h - down - line], 1.0);
                if at_normal {
                    let tick = [x - line, t - 1.0, 3.0 * line, down + 2.0];
                    let crosses = digits.is_some_and(|(left, width)| {
                        tick[0] < left + width && tick[0] + tick[2] > left
                    });
                    if crosses {
                        // Above and below the digits only, never across them.
                        let stub = down * TICK_STUB;
                        full([tick[0], tick[1], tick[2], stub], 1.0);
                        full([tick[0], tick[1] + tick[3] - stub, tick[2], stub], 1.0);
                    } else {
                        full(tick, 1.0);
                    }
                }
            }
            if let Some((left, width)) = digits {
                out.quads.push(Quad::solid(
                    [left, t - 1.0, width, down + 2.0],
                    [0.0, 0.0, 0.0, UNDERLAY],
                ));
            }
            return;
        }
        if let Some(art) = painter.textures.texture(source, &border.fill) {
            let mut cut = |rect: [f32; 4], uv: [f32; 4]| {
                out.quads.push(Quad {
                    uv,
                    ..Quad::image(rect, art, rgba(tint, 1.0))
                });
            };
            let (down, across) = (h * RIM_DOWN, w * RIM_ACROSS);
            cut([l, t, w, down], [0.0, 0.0, 1.0, RIM_DOWN]);
            cut([l, t + h - down, w, down], [0.0, 1.0 - RIM_DOWN, 1.0, 1.0]);
            cut(
                [l, t + down, across, h - 2.0 * down],
                [0.0, RIM_DOWN, RIM_ACROSS, 1.0 - RIM_DOWN],
            );
            cut(
                [l + w - across, t + down, across, h - 2.0 * down],
                [1.0 - RIM_ACROSS, RIM_DOWN, 1.0, 1.0 - RIM_DOWN],
            );
            let value = state.value.unwrap_or(0.0).clamp(0.0, 1.0);
            let from = match look {
                Look::Centred => centre(placed, state),
                _ => 0.0,
            };
            let (inner, span) = (l + across, w - 2.0 * across);
            let (a, b) = (from.min(value), from.max(value));
            if b > a {
                cut(
                    [
                        inner + span * a,
                        t + h * (1.0 - BAR) / 2.0,
                        span * (b - a),
                        h * BAR,
                    ],
                    FULL,
                );
            }
        }
        let Some(thumb) = control.thumb.as_ref() else {
            return;
        };
        let Some(id) = painter.textures.texture(source, &thumb.image) else {
            return;
        };
        let (tw, th) = painter.textures.size(id);
        let width = (h * tw.max(1) as f32 / th.max(1) as f32).min(w);
        let at = |share: f32| [l + (w - width) * share, t, width, h];
        if look == Look::Centred {
            out.quads.push(Quad::image(
                at(centre(placed, state)),
                id,
                [1.0, 1.0, 1.0, MARK_ALPHA],
            ));
        }
        let value = state.value.unwrap_or(0.0).clamp(0.0, 1.0);
        out.quads.push(Quad::image(at(value), id, [1.0; 4]));
    }
}

fn centre(placed: &Placed, state: &ControlState) -> f32 {
    (state.value_named("centre"))
        .or_else(|| placed.option("centre").and_then(|at| at.parse().ok()))
        .unwrap_or(0.5)
}
