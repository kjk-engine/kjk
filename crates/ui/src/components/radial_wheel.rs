//! A general-purpose declarative radial wheel component (`component = "radial_wheel"`).
//!
//! Reads choices from `UiDataBus` under `bind_prefix` (for example `core.dialog`),
//! arranges up to `slots` choices around a circular hub using shared polar math
//! (`crate::radial`), supports turning-ring pagination when `reply_count > slots`,
//! applies tone tinting for `[Persuade]` / `[Dark Side]` / `[Light Side]` / skill
//! tags, dims co-op `host_only` wedges, displays green co-op peer marks, and
//! provides exact polar hit-testing for pointer hover and clicks.

use fmt_odyssey::gui::{Component as Placed, Control, align};

use super::{Component, Opt, colour_of, colour_text};
use crate::bus::{BusValue, UiDataBus};
use crate::draw::{DrawList, Quad};
use crate::paint::{ControlState, Painter};
use crate::radial::{PolarHit, direction, polar_hit, uniform_angles};

pub struct RadialWheel;

const DEFAULT_SLOTS: usize = 6;
const DEFAULT_INNER_RATIO: f32 = 0.24;
const DEFAULT_FONT: &str = "fnt_d16x16b";
const DEFAULT_ON_SELECT: &str = "@dialog:reply:#";
const DEFAULT_ON_PAGE_NEXT: &str = "@dialog:page_next";
const MARKED_COLOR: [f32; 4] = [0.55, 1.0, 0.55, 1.0];

/// Returns the configured `slots` count of the first `radial_wheel` component
/// found in `gui`, if any.
pub(crate) fn slots_of(gui: &fmt_odyssey::gui::Gui) -> Option<usize> {
    for control in gui.walk() {
        if let Some(placed) = control.component.as_deref()
            && placed.name == "radial_wheel"
        {
            let slots = placed
                .option("slots")
                .and_then(|s| s.parse::<usize>().ok())
                .map_or(DEFAULT_SLOTS, |n| n.clamp(2, 8));
            return Some(slots);
        }
    }
    None
}

fn prefix_sep(prefix: &str) -> &'static str {
    if prefix.ends_with('.') || prefix.ends_with(':') {
        ""
    } else if let Some(rest) = prefix.strip_prefix("mod:")
        && !rest.contains(':')
    {
        ":"
    } else {
        "."
    }
}

fn expand_slot_action(template: &str, idx: usize) -> String {
    if template.contains('#') {
        template.replace('#', &idx.to_string())
    } else {
        template.to_string()
    }
}

struct WheelGeom {
    center: [f32; 2],
    inner_r: f32,
    outer_r: f32,
    slots: usize,
    angles: Vec<f32>,
}

fn geom_of(control: &Control, placed: &Placed) -> WheelGeom {
    let rect = [
        control.extent.left as f32,
        control.extent.top as f32,
        control.extent.width as f32,
        control.extent.height as f32,
    ];
    let center = [rect[0] + rect[2] * 0.5, rect[1] + rect[3] * 0.5];
    let outer_r = (rect[2].min(rect[3]) * 0.5).max(24.0);
    let inner_r = placed
        .option("inner_radius")
        .and_then(|s| s.parse::<f32>().ok())
        .map_or(outer_r * DEFAULT_INNER_RATIO, |r| {
            r.clamp(8.0, outer_r * 0.75)
        });
    let slots = placed
        .option("slots")
        .and_then(|s| s.parse::<usize>().ok())
        .map_or(DEFAULT_SLOTS, |n| n.clamp(2, 8));
    // Place slot 0 at upper-right (30° clockwise from up for 6 slots: 30, 90, 150, 210, 270, 330)
    // so choices split cleanly into right (paragon/upper) and left (investigate/lower) flanks.
    let start_deg = if slots == 6 { 30.0 } else { 0.0 };
    let angles = uniform_angles(slots, start_deg);
    WheelGeom {
        center,
        inner_r,
        outer_r,
        slots,
        angles,
    }
}

fn bus_int(bus: &UiDataBus, key: &str) -> i64 {
    match bus.get(key) {
        Some(BusValue::Int(v)) => *v,
        _ => 0,
    }
}

fn bus_bool(bus: &UiDataBus, key: &str) -> bool {
    match bus.get(key) {
        Some(BusValue::Bool(b)) => *b,
        _ => false,
    }
}

fn bus_str<'a>(bus: &'a UiDataBus, key: &str) -> &'a str {
    match bus.get(key) {
        Some(BusValue::Text(s)) => s.as_str(),
        _ => "",
    }
}

fn tag_tint(tag: &str, base: [f32; 3]) -> [f32; 3] {
    if tag.is_empty() {
        return base;
    }
    let lower = tag.to_ascii_lowercase();
    if lower.contains("dark") {
        [0.95, 0.28, 0.24]
    } else if lower.contains("light") {
        [0.98, 0.88, 0.42]
    } else if lower.contains("persuade") || lower.contains("charm") || lower.contains("force") {
        [0.32, 0.85, 1.0]
    } else {
        // Skill / attribute tags ([Awareness], [Repair], [Computer], etc.)
        [0.98, 0.72, 0.26]
    }
}

fn truncate_label(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let taken: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{}...", taken.trim_end())
    } else {
        taken
    }
}

impl Component for RadialWheel {
    fn name(&self) -> &'static str {
        "radial_wheel"
    }

    fn options(&self) -> &'static [Opt] {
        &[
            Opt {
                name: "bind_prefix",
                sets: "data bus prefix to read wheel entries from (default `core.dialog`)",
                read: |value, _| {
                    let s = value
                        .as_str()
                        .ok_or_else(|| "`bind_prefix` must be a string".to_string())?;
                    if s.is_empty() {
                        return Err("`bind_prefix` must not be empty".to_string());
                    }
                    Ok(s.to_string())
                },
            },
            Opt {
                name: "slots",
                sets: "number of wedges per ring page, from 2 to 8 (default 6)",
                read: |value, _| {
                    let n = value
                        .as_integer()
                        .filter(|n| (2..=8).contains(n))
                        .ok_or_else(|| "`slots` must be an integer from 2 to 8".to_string())?;
                    Ok(n.to_string())
                },
            },
            Opt {
                name: "inner_radius",
                sets: "radius of the centre hub in layout pixels",
                read: |value, _| {
                    let r = value
                        .as_float()
                        .or_else(|| value.as_integer().map(|n| n as f64))
                        .filter(|r| (8.0..=400.0).contains(r))
                        .ok_or_else(|| {
                            "`inner_radius` must be a number from 8 to 400".to_string()
                        })?;
                    Ok(format!("{r}"))
                },
            },
            Opt {
                name: "fill_color",
                sets: "base fill colour of each radial wedge",
                read: |value, tokens| tokens.colour(value).map(colour_text),
            },
            Opt {
                name: "highlight_color",
                sets: "accent colour of the focused radial wedge",
                read: |value, tokens| tokens.colour(value).map(colour_text),
            },
            Opt {
                name: "on_select",
                sets: "action template fired when a wedge is selected (`#` expands to the 0-based index; default `@dialog:reply:#`)",
                read: |value, _| {
                    let s = value
                        .as_str()
                        .ok_or_else(|| "`on_select` must be a string".to_string())?;
                    let sample = expand_slot_action(s, 0);
                    if crate::bus::parse_ui_action(&sample).is_none() {
                        return Err(format!(
                            "`on_select` is {s:?}; expected `@dialog:*` or `<mod_id>:<input_id>` (with optional `#` index placeholder)"
                        ));
                    }
                    Ok(s.to_string())
                },
            },
            Opt {
                name: "on_page_next",
                sets: "action fired when the centre hub is clicked with multiple pages (default `@dialog:page_next`)",
                read: |value, _| {
                    let s = value
                        .as_str()
                        .ok_or_else(|| "`on_page_next` must be a string".to_string())?;
                    if crate::bus::parse_ui_action(s).is_none() {
                        return Err(format!(
                            "`on_page_next` is {s:?}; expected `@dialog:*` or `<mod_id>:<input_id>`"
                        ));
                    }
                    Ok(s.to_string())
                },
            },
        ]
    }

    fn paint(
        &self,
        control: &Control,
        placed: &Placed,
        state: &ControlState,
        painter: &mut Painter,
        out: &mut DrawList,
    ) {
        self.paint_with_bus(control, placed, state, None, painter, out);
    }

    fn paint_with_bus(
        &self,
        control: &Control,
        placed: &Placed,
        _state: &ControlState,
        bus: Option<&UiDataBus>,
        painter: &mut Painter,
        out: &mut DrawList,
    ) {
        use std::fmt::Write as _;

        let Some(bus) = bus else {
            return;
        };
        let prefix = placed.option("bind_prefix").unwrap_or("core.dialog");
        let sep = prefix_sep(prefix);
        let mut key = String::with_capacity(prefix.len() + 24);
        let _ = write!(key, "{prefix}{sep}reply_count");
        let count = bus_int(bus, &key).max(0) as usize;
        if count == 0 {
            return;
        }
        let geom = geom_of(control, placed);
        key.clear();
        let _ = write!(key, "{prefix}{sep}focus");
        let focus = bus_int(bus, &key).max(0) as usize;
        let page = focus / geom.slots;
        let page_start = page * geom.slots;
        let total_pages = count.div_ceil(geom.slots);

        let fill_rgb = placed
            .option("fill_color")
            .and_then(colour_of)
            .unwrap_or([0.05, 0.09, 0.14]);
        let hi_rgb = placed
            .option("highlight_color")
            .and_then(colour_of)
            .unwrap_or(painter.palette.hilight);
        let font = control
            .text
            .as_ref()
            .map(|t| t.font.as_str())
            .filter(|f| !f.is_empty())
            .unwrap_or(DEFAULT_FONT)
            .to_string();

        // Central hub ring (rotated octagon approximation using 2 overlaid squares).
        let hub_d = geom.inner_r * 1.5;
        let hub_rect = [
            geom.center[0] - hub_d * 0.5,
            geom.center[1] - hub_d * 0.5,
            hub_d,
            hub_d,
        ];
        out.quads.push(Quad::solid(
            hub_rect,
            [fill_rgb[0], fill_rgb[1], fill_rgb[2], 0.85],
        ));
        let mut hub_rot = Quad::solid(hub_rect, [fill_rgb[0], fill_rgb[1], fill_rgb[2], 0.85]);
        hub_rot.spin = std::f32::consts::FRAC_PI_4;
        out.quads.push(hub_rot);

        if total_pages > 1 {
            let page_label = format!("{}/{}", page + 1, total_pages);
            painter.text(
                &font,
                page_label.as_bytes(),
                hub_rect,
                align::CENTRE | align::MIDDLE,
                [hi_rgb[0], hi_rgb[1], hi_rgb[2], 0.95],
                out,
            );
        }

        // Draw each wedge card around the ring.
        let spoke_r = (geom.inner_r + geom.outer_r) * 0.56;
        let pill_w = (geom.outer_r * 1.35).clamp(132.0, 260.0);
        let pill_h = 34.0;

        for (slot, &angle) in geom.angles.iter().enumerate() {
            let idx = page_start + slot;
            if idx >= count {
                continue;
            }
            key.clear();
            let _ = write!(key, "{prefix}{sep}reply.{idx}.visible");
            if !bus_bool(bus, &key) {
                continue;
            }
            key.clear();
            let _ = write!(key, "{prefix}{sep}reply.{idx}.focused");
            let focused = bus_bool(bus, &key) || idx == focus;
            key.clear();
            let _ = write!(key, "{prefix}{sep}reply.{idx}.host_only");
            let host_only = bus_bool(bus, &key);
            key.clear();
            let _ = write!(key, "{prefix}{sep}reply.{idx}.tag");
            let tag = bus_str(bus, &key);
            let mut body_key = String::with_capacity(prefix.len() + 24);
            let _ = write!(body_key, "{prefix}{sep}reply.{idx}.text");
            let body = bus_str(bus, &body_key);
            let mut marks_key = String::with_capacity(prefix.len() + 24);
            let _ = write!(marks_key, "{prefix}{sep}reply.{idx}.marks");
            let marks = bus_str(bus, &marks_key);

            let [dx, dy] = direction(angle);
            let anchor_x = geom.center[0] + dx * spoke_r;
            let anchor_y = geom.center[1] + dy * spoke_r;
            // Anchor right-side wedges outward to the right, left-side outward to the left,
            // and top/bottom wedges centered.
            let left = if dx > 0.25 {
                anchor_x - 16.0
            } else if dx < -0.25 {
                anchor_x - pill_w + 16.0
            } else {
                anchor_x - pill_w * 0.5
            };
            let top = anchor_y - pill_h * 0.5;
            let pill = [left, top, pill_w, pill_h];

            let accent = tag_tint(
                tag,
                if focused {
                    hi_rgb
                } else {
                    painter.palette.base
                },
            );
            let alpha = if host_only { 0.42 } else { 0.92 };
            let bg = if focused {
                [
                    (fill_rgb[0] + accent[0] * 0.22).min(1.0),
                    (fill_rgb[1] + accent[1] * 0.22).min(1.0),
                    (fill_rgb[2] + accent[2] * 0.22).min(1.0),
                    0.92,
                ]
            } else {
                [
                    fill_rgb[0],
                    fill_rgb[1],
                    fill_rgb[2],
                    if host_only { 0.55 } else { 0.78 },
                ]
            };
            out.quads.push(Quad::solid(pill, bg));

            // Accent edge bar on the inner side pointing toward the hub.
            let bar_x = if dx < -0.25 {
                left + pill_w - 4.0
            } else {
                left
            };
            out.quads.push(Quad::solid(
                [bar_x, top, 4.0, pill_h],
                [accent[0], accent[1], accent[2], alpha],
            ));

            // Spoke connector dot on the inner hub perimeter.
            let dot_x = geom.center[0] + dx * (geom.inner_r * 0.95);
            let dot_y = geom.center[1] + dy * (geom.inner_r * 0.95);
            let dot_s = if focused { 7.0 } else { 4.0 };
            let mut dot = Quad::solid(
                [dot_x - dot_s * 0.5, dot_y - dot_s * 0.5, dot_s, dot_s],
                [accent[0], accent[1], accent[2], alpha],
            );
            dot.spin = std::f32::consts::FRAC_PI_4;
            out.quads.push(dot);

            let label = if tag.is_empty() {
                format!("{}. {}", idx + 1, truncate_label(body, 36))
            } else {
                format!("{}. [{}] {}", idx + 1, tag, truncate_label(body, 28))
            };
            let text_align = if dx < -0.25 {
                align::RIGHT | align::MIDDLE
            } else if dx > 0.25 {
                align::LEFT | align::MIDDLE
            } else {
                align::CENTRE | align::MIDDLE
            };
            let text_rect = [left + 8.0, top + 2.0, pill_w - 16.0, pill_h - 4.0];
            let text_color = if focused {
                [hi_rgb[0], hi_rgb[1], hi_rgb[2], alpha]
            } else {
                [accent[0], accent[1], accent[2], alpha]
            };
            painter.text(
                &font,
                label.as_bytes(),
                text_rect,
                text_align,
                text_color,
                out,
            );

            if !marks.is_empty() {
                let mark_rect = [left + 6.0, top - 14.0, pill_w - 12.0, 14.0];
                painter.text(
                    &font,
                    marks.as_bytes(),
                    mark_rect,
                    align::RIGHT | align::BOTTOM,
                    MARKED_COLOR,
                    out,
                );
            }
        }
    }

    fn hit_test(
        &self,
        control: &Control,
        placed: &Placed,
        bus: &UiDataBus,
        point: [f32; 2],
    ) -> Option<String> {
        use std::fmt::Write as _;

        let prefix = placed.option("bind_prefix").unwrap_or("core.dialog");
        let sep = prefix_sep(prefix);
        let on_select = placed.option("on_select").unwrap_or(DEFAULT_ON_SELECT);
        let on_page_next = placed
            .option("on_page_next")
            .unwrap_or(DEFAULT_ON_PAGE_NEXT);
        let mut key = String::with_capacity(prefix.len() + 24);
        let _ = write!(key, "{prefix}{sep}reply_count");
        let count = bus_int(bus, &key).max(0) as usize;
        if count == 0 {
            return None;
        }
        let geom = geom_of(control, placed);
        key.clear();
        let _ = write!(key, "{prefix}{sep}focus");
        let focus = bus_int(bus, &key).max(0) as usize;
        let page = focus / geom.slots;
        let page_start = page * geom.slots;
        let total_pages = count.div_ceil(geom.slots);

        // First check extended pill rectangles so clicking text outside the outer
        // circle still selects that wedge cleanly.
        let spoke_r = (geom.inner_r + geom.outer_r) * 0.56;
        let pill_w = (geom.outer_r * 1.35).clamp(132.0, 260.0);
        let pill_h = 34.0;
        for (slot, &angle) in geom.angles.iter().enumerate() {
            let idx = page_start + slot;
            if idx >= count {
                continue;
            }
            let [dx, dy] = direction(angle);
            let anchor_x = geom.center[0] + dx * spoke_r;
            let anchor_y = geom.center[1] + dy * spoke_r;
            let left = if dx > 0.25 {
                anchor_x - 16.0
            } else if dx < -0.25 {
                anchor_x - pill_w + 16.0
            } else {
                anchor_x - pill_w * 0.5
            };
            let top = anchor_y - pill_h * 0.5;
            if point[0] >= left
                && point[0] <= left + pill_w
                && point[1] >= top
                && point[1] <= top + pill_h
            {
                return Some(expand_slot_action(on_select, idx));
            }
        }

        match polar_hit(
            geom.center,
            geom.inner_r,
            geom.outer_r * 1.25,
            &geom.angles,
            point,
        )? {
            PolarHit::Hub => (total_pages > 1).then(|| on_page_next.to_string()),
            PolarHit::Slot(slot) => {
                let idx = page_start + slot;
                (idx < count).then(|| expand_slot_action(on_select, idx))
            }
        }
    }
}
