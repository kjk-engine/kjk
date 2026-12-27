//! The combat arena's panel in play: what its keys do, in a box in KOTOR 2's
//! frame (the rounded rim its option buttons wear, in the campaign's
//! colour) under the HUD's minimap at the top left. A title, then a row per
//! key: the key in the highlight colour, what it does, and its state on the
//! right (the foe it calls in, god mode on or off). Drawn over the HUD and
//! under the screens, and not a screen: nothing on it takes the focus.

use crate::draw::{DrawList, Quad};
use crate::paint::Painter;
use crate::skin::Source;
use crate::vm::ArenaPanelView;
use fmt_odyssey::gui::{Border, align};

const FONT: &str = "dialogfont16x16";
/// The HUD's control the panel stands under (its minimap's frame).
pub const UNDER: &str = "LBL_MAPBORDER";
/// The panel's width, the room inside its rim, the key column's width, the
/// gap under the minimap and between the title and the rows (layout pixels).
const WIDTH: f32 = 250.0;
const PAD: f32 = 12.0;
const KEY: f32 = 34.0;
const GAP: f32 = 6.0;
/// How far in from the rim's outer edge the dark fill starts (inside the
/// corners' curve), and how opaque it is. The fill takes the game's panel
/// colour (`Palette::panel`).
const INSET: f32 = 4.0;
const FILL_ALPHA: f32 = 0.8;
/// A state that is off, as a share of the words' colour.
const OFF: f32 = 0.55;

/// `panel` in a frame of `frame` layout pixels (the HUD's), its top left at
/// `at`.
pub fn draw(
    painter: &mut Painter,
    panel: &ArenaPanelView,
    frame: (f32, f32),
    at: [f32; 2],
) -> DrawList {
    let mut out = DrawList {
        size: frame,
        ..DrawList::default()
    };
    painter.source = Source::Skin;
    let line = painter
        .textures
        .font(Source::Skin, FONT)
        .map_or(16.0, |(_, font)| font.line_height().ceil());
    let rows = panel.rows.len() as f32;
    let tall = 2.0 * PAD + line + GAP + rows * line;
    let rect = [at[0], at[1] + GAP, WIDTH, tall];
    let [l, t, w, h] = rect;
    let [r, g, b] = painter.palette.panel;
    out.quads.push(Quad::solid(
        [l + INSET, t + INSET, w - 2.0 * INSET, h - 2.0 * INSET],
        [r, g, b, FILL_ALPHA],
    ));
    let palette = painter.palette;
    let rgba = |[r, g, b]: [f32; 3], a: f32| [r, g, b, a];
    let border = Border {
        color: Some(palette.base),
        ..painter.textures.tokens().border("rim").border()
    };
    painter.border(&border, rect, rgba(palette.base, 1.0), &mut out);
    let inner = w - 2.0 * PAD;
    let mut y = t + PAD;
    painter.text(
        FONT,
        &panel.title,
        [l + PAD, y, inner, line],
        align::CENTRE | align::MIDDLE,
        rgba(palette.hilight, 1.0),
        &mut out,
    );
    y += line + GAP / 2.0;
    out.quads.push(Quad::solid(
        [l + PAD, y - 1.0, inner, 1.0],
        rgba(palette.base, 0.6),
    ));
    y += GAP / 2.0;
    for row in &panel.rows {
        let cell = |x: f32, wide: f32| [x, y, wide, line];
        painter.text(
            FONT,
            &row.key,
            cell(l + PAD, KEY),
            align::LEFT | align::MIDDLE,
            rgba(palette.hilight, 1.0),
            &mut out,
        );
        painter.text(
            FONT,
            &row.words,
            cell(l + PAD + KEY, inner - KEY),
            align::LEFT | align::MIDDLE,
            rgba(palette.base, 1.0),
            &mut out,
        );
        let state = if row.on { 1.0 } else { OFF };
        painter.text(
            FONT,
            &row.state,
            cell(l + PAD + KEY, inner - KEY),
            align::RIGHT | align::MIDDLE,
            rgba([state; 3], 1.0),
            &mut out,
        );
        y += line;
    }
    out
}

/// The Sandbox button's bounds in the placed HUD, shared by drawing and clicks.
pub fn sandbox_button_rect(hud: &fmt_odyssey::gui::Gui, hint: Option<&str>) -> Option<[f32; 4]> {
    let map = &hud.find(UNDER)?.extent;
    let width = (178.0 + hint.map_or(0, |s| s.chars().count()) as f32 * 12.0).max(200.0);
    let available = hud.frame().0 as f32 * 0.225 - (map.left as f32).max(GAP) - GAP;
    Some([
        (map.left as f32).max(GAP),
        (map.top + map.height) as f32 + GAP,
        width.min(available),
        if width > available { 54.0 } else { 30.0 },
    ])
}

/// Draw the Sandbox menu binding and active toggles.
pub fn draw_sandbox_button(
    painter: &mut Painter,
    hud: &fmt_odyssey::gui::Gui,
    god: bool,
    hint: Option<&str>,
    flying: bool,
    tool: Option<&str>,
) -> Option<DrawList> {
    let rect = sandbox_button_rect(hud, hint)?;
    let [x, y, w, h] = rect;
    let status_area = [x, y + h, w, h];
    let (wide, tall) = hud.frame();
    let mut out = DrawList {
        size: (wide as f32, tall as f32),
        ..DrawList::default()
    };
    let status: &[u8] = match (god, flying) {
        (true, true) => crate::strings::sandbox::GOD_FLIGHT,
        (true, false) => b"God Mode",
        (false, true) => b"Noclip",
        _ => b"",
    };
    let rows = usize::from(!status.is_empty()) + usize::from(tool.is_some());
    if rows > 0 {
        let [r, g, b] = painter.palette.panel;
        out.quads.push(Quad::solid(
            [x, y + h, w, h * rows as f32],
            [r, g, b, FILL_ALPHA],
        ));
    }
    if !status.is_empty() {
        let [r, g, b] = painter.palette.hilight;
        painter.text(
            FONT,
            status,
            status_area,
            align::CENTRE | align::MIDDLE,
            [r, g, b, 1.0],
            &mut out,
        );
    }
    let key = hint;
    if let Some(mode) = tool {
        let [x, y, w, h] = status_area;
        let [r, g, b] = painter.palette.hilight;
        painter.text(
            FONT,
            mode.as_bytes(),
            [x, if status.is_empty() { y } else { y + h }, w, h],
            align::CENTRE | align::MIDDLE,
            [r, g, b, 1.0],
            &mut out,
        );
    }
    let label = crate::strings::sandbox::SPAWN_MENU;
    {
        let [x, y, width, height] = rect;
        let [r, g, b] = painter.palette.panel;
        out.quads.push(Quad::solid(
            [
                x + INSET,
                y + INSET,
                width - 2.0 * INSET,
                height - 2.0 * INSET,
            ],
            [r, g, b, FILL_ALPHA],
        ));
        let base = painter.palette.base;
        let border = Border {
            color: Some(base),
            ..crate::tokens::border::rim().border()
        };
        painter.border(&border, rect, [base[0], base[1], base[2], 1.0], &mut out);
        let [r, g, b] = base;
        let mut text = key
            .map(|key| {
                crate::strings::bytes(&format!(
                    "{key}{}",
                    if height > 30.0 { "\n" } else { " - " }
                ))
            })
            .unwrap_or_else(Vec::new);
        text.extend_from_slice(label);
        painter.text(
            FONT,
            &text,
            rect,
            align::CENTRE | align::MIDDLE,
            [r, g, b, 1.0],
            &mut out,
        );
    }
    Some(out)
}
