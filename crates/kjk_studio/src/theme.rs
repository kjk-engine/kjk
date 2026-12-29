//! kjk Studio's look: the colors and the fonts of the kjk launcher. The
//! names of the colors are the launcher's too (`src/theme.rs` there). The
//! picker, the Jedi Academy room editor and the level editor all use it.
//!
//! The colors meet WCAG 2.2's contrast ratios on the panels: 4.5 : 1 for
//! text and 3 : 1 for the edges of controls. Green, amber and red are only
//! for status (valid, a warning, an error), and blue is only for AIs. The 3D
//! view keeps its own colors, because they say what a thing is (collision,
//! markers, links).

use std::sync::Arc;

use bevy_egui::egui;
use egui::{Color32, CornerRadius, FontFamily, FontId, Margin, Stroke, TextStyle, vec2};

/// The window behind the panels, and the field a text is typed in.
pub const GROUND: Color32 = Color32::from_rgb(0x12, 0x12, 0x12);
/// The panels.
pub const SURFACE: Color32 = Color32::from_rgb(0x1A, 0x1B, 0x1A);
/// A control under the pointer, a selected list row, a floating window.
pub const SURFACE_RAISED: Color32 = Color32::from_rgb(0x22, 0x24, 0x23);
/// Lines between parts of a panel. They only group things, so they are
/// quieter than a control's edge.
pub const LINE: Color32 = Color32::from_rgb(0x2A, 0x2C, 0x2B);
/// The edge of a control, and the fill of a selected toggle (a tool, a
/// stance).
pub const CONTROL_BORDER: Color32 = Color32::from_rgb(0x6B, 0x70, 0x6D);
/// Text, and the fill of the main button.
pub const INK: Color32 = Color32::from_rgb(0xE6, 0xE9, 0xE7);
/// Text on a control under the pointer and on a selected toggle.
pub const INK_BRIGHT: Color32 = Color32::from_rgb(0xF7, 0xF8, 0xF7);
/// Secondary text, such as a level's module name.
pub const INK_MUTED: Color32 = Color32::from_rgb(0xA3, 0xA8, 0xA5);
/// Text on `INK`.
pub const ON_INK: Color32 = Color32::from_rgb(0x12, 0x12, 0x12);
/// Status: something worked or is valid.
pub const OK: Color32 = Color32::from_rgb(0x73, 0xD1, 0x85);
/// Status: something to look at before going on.
pub const WARN: Color32 = Color32::from_rgb(0xF2, 0xAD, 0x4D);
/// Status: something failed.
pub const ERROR: Color32 = Color32::from_rgb(0xF2, 0x73, 0x6B);
/// AI blue. It marks the names of AIs and nothing else.
pub const AI: Color32 = Color32::from_rgb(0x8F, 0xB8, 0xFF);

/// The colors of the plans in the vehicle editor. They say what an item is, and
/// they are the same in the list and in the plans.
pub mod vehicle {
    use super::Color32;

    pub const HULL: Color32 = Color32::from_rgb(0x8F, 0xB4, 0xE8);
    pub const SEAT: Color32 = Color32::from_rgb(0x7F, 0xD6, 0x8C);
    pub const HARDPOINT: Color32 = Color32::from_rgb(0xF0, 0xA8, 0x50);
    pub const DOCK: Color32 = Color32::from_rgb(0x62, 0xD4, 0xDC);
    pub const WHEEL: Color32 = Color32::from_rgb(0xC9, 0x9C, 0xF0);
    pub const ROOM: Color32 = Color32::from_rgb(0xB5, 0xA6, 0x82);
    pub const WINDOW: Color32 = Color32::from_rgb(0xC6, 0xE6, 0xF2);
    pub const MODEL: Color32 = Color32::from_rgb(0x80, 0x80, 0x80);
    pub const PART: Color32 = Color32::from_rgb(0x9A, 0x76, 0x48);
    pub const GRID: Color32 = Color32::from_rgb(0x22, 0x22, 0x22);
    pub const AXIS: Color32 = Color32::from_rgb(0x3A, 0x3A, 0x3A);
}

/// Body text's size, in points.
pub const BODY: f32 = 14.0;
/// The size of labels and of secondary text.
const LABEL: f32 = 12.0;
/// The height of a button, a field and a list row.
pub const CONTROL: f32 = 26.0;
/// The top bar's height.
pub const BAR: f32 = 44.0;
/// The side of the sign that folds a list.
const CHEVRON: f32 = 8.0;
/// Where a list row's details start, from the start of its name.
const DETAIL_COLUMN: f32 = 340.0;

const RADIUS: CornerRadius = CornerRadius::same(4);
/// The corners of menus and floating windows.
const RADIUS_WINDOW: CornerRadius = CornerRadius::same(10);

const JOST_SEMIBOLD: &str = "Jost SemiBold";
const GEIST_REGULAR: &str = "Geist Regular";
const GEIST_SEMIBOLD: &str = "Geist SemiBold";
const GEIST_MONO: &str = "Geist Mono Regular";
/// The system's fonts, for a sign that the shipped fonts lack, such as a
/// Cyrillic name of a level.
const SYSTEM: [&str; 2] = ["system", "system mono"];

/// The fonts in the program: (family, file). Their licences are
/// `fonts/OFL-Jost.txt` and `fonts/OFL-Geist.txt`. The game has the fixed-width
/// one. They are in a function and not in a `const`, so that the crate's
/// metadata has no copy of them.
fn font_files() -> [(&'static str, &'static [u8]); 4] {
    [
        (JOST_SEMIBOLD, include_bytes!("../fonts/Jost-SemiBold.ttf")),
        (GEIST_REGULAR, include_bytes!("../fonts/Geist-Regular.ttf")),
        (
            GEIST_SEMIBOLD,
            include_bytes!("../fonts/Geist-SemiBold.ttf"),
        ),
        (
            GEIST_MONO,
            include_bytes!("../../game/fonts/GeistMono-Regular.ttf"),
        ),
    ]
}

/// The font `family` of [`font_files`] at `size` points.
fn font(family: &str, size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(family.into()))
}

/// Whether panels can be drawn. The first call for a window sets its fonts and
/// its look, and egui can write with new fonts from the next frame on.
pub fn ready(ctx: &egui::Context) -> bool {
    let heading = FontFamily::Name(JOST_SEMIBOLD.into());
    if ctx.fonts(|fonts| fonts.definitions().families.contains_key(&heading)) {
        return true;
    }
    install_fonts(ctx);
    ctx.all_styles_mut(style);
    ctx.request_repaint();
    false
}

/// Every font is a family of its own, and body and fixed-width text have
/// egui's two families. Behind each comes Geist, for the signs that Jost lacks,
/// and then the system's fonts.
fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::empty();
    let mut add = |name: &str, data: egui::FontData| {
        fonts.font_data.insert(name.to_string(), Arc::new(data));
    };
    for (name, bytes) in font_files() {
        add(name, egui::FontData::from_static(bytes));
    }
    let mut behind = vec![GEIST_REGULAR.to_string()];
    match ::fonts::system() {
        Ok(system) => {
            for (name, font) in SYSTEM.into_iter().zip([system.text, system.mono]) {
                add(name, egui::FontData::from_owned(font.bytes));
                behind.push(name.to_string());
            }
        }
        Err(why) => bevy::log::warn!("only the shipped fonts are used: {why}"),
    }
    let named = font_files().map(|(name, _)| (FontFamily::Name(name.into()), name));
    let usual = [
        (FontFamily::Proportional, GEIST_REGULAR),
        (FontFamily::Monospace, GEIST_MONO),
    ];
    for (family, first) in named.into_iter().chain(usual) {
        let rest = behind.iter().filter(|name| *name != first).cloned();
        let list = std::iter::once(first.to_string()).chain(rest).collect();
        fonts.families.insert(family, list);
    }
    ctx.set_fonts(fonts);
}

fn style(style: &mut egui::Style) {
    style.text_styles = [
        (TextStyle::Heading, font(JOST_SEMIBOLD, 18.0)),
        (TextStyle::Body, FontId::proportional(BODY)),
        (TextStyle::Button, FontId::proportional(BODY)),
        (TextStyle::Small, FontId::proportional(LABEL)),
        (TextStyle::Monospace, FontId::monospace(LABEL)),
    ]
    .into();

    let spacing = &mut style.spacing;
    spacing.item_spacing = vec2(8.0, 6.0);
    spacing.button_padding = vec2(10.0, 4.0);
    spacing.interact_size = vec2(40.0, CONTROL);
    spacing.window_margin = Margin::same(12);
    spacing.menu_margin = Margin::same(6);
    spacing.indent = 16.0;
    spacing.combo_height = 320.0;
    spacing.scroll.bar_width = 8.0;
    style.interaction.tooltip_delay = 0.3;

    let line = |color| Stroke::new(1.0, color);
    let visuals = &mut style.visuals;
    visuals.dark_mode = true;
    visuals.override_text_color = None;
    visuals.panel_fill = SURFACE;
    visuals.window_fill = SURFACE_RAISED;
    // Nothing is darkened behind a floating window, so its edge is as clear
    // as a control's.
    visuals.window_stroke = line(CONTROL_BORDER);
    visuals.window_corner_radius = RADIUS_WINDOW;
    visuals.menu_corner_radius = RADIUS_WINDOW;
    visuals.window_shadow = egui::Shadow::NONE;
    visuals.popup_shadow = egui::Shadow::NONE;
    visuals.extreme_bg_color = GROUND;
    visuals.text_edit_bg_color = Some(GROUND);
    visuals.faint_bg_color = SURFACE_RAISED;
    visuals.code_bg_color = GROUND;
    visuals.hyperlink_color = INK;
    visuals.warn_fg_color = WARN;
    visuals.error_fg_color = ERROR;
    visuals.weak_text_color = Some(INK_MUTED);
    visuals.selection = egui::style::Selection {
        bg_fill: CONTROL_BORDER,
        // The text on a selection, and a focused field's edge.
        stroke: line(INK_BRIGHT),
    };

    let widgets = &mut visuals.widgets;
    // Labels, separators and frames: nothing to press.
    widgets.noninteractive = widget(SURFACE, SURFACE, LINE, INK);
    // A control at rest has an edge and no fill. A slider's rail has the
    // second fill.
    widgets.inactive = widget(Color32::TRANSPARENT, LINE, CONTROL_BORDER, INK);
    widgets.hovered = widget(SURFACE_RAISED, SURFACE_RAISED, INK, INK_BRIGHT);
    widgets.active = widget(LINE, SURFACE_RAISED, INK, INK_BRIGHT);
    widgets.open = widgets.hovered;
}

/// A control's look: its fill, the fill of a part of it (a check box, a
/// slider's rail), its edge, and its text.
fn widget(fill: Color32, part: Color32, edge: Color32, ink: Color32) -> egui::style::WidgetVisuals {
    egui::style::WidgetVisuals {
        weak_bg_fill: fill,
        bg_fill: part,
        bg_stroke: Stroke::new(1.0, edge),
        fg_stroke: Stroke::new(1.0, ink),
        corner_radius: RADIUS,
        expansion: 0.0,
    }
}

/// The main action of a part of the window: light with dark text, like the
/// launcher's Play. A window shows one at a time where it can.
pub fn primary_button(text: impl Into<String>) -> egui::Button<'static> {
    let text = egui::RichText::new(text.into())
        .color(ON_INK)
        .font(font(GEIST_SEMIBOLD, BODY));
    egui::Button::new(text)
        .fill(INK)
        .stroke(Stroke::NONE)
        .min_size(vec2(88.0, CONTROL))
}

/// A choice in a row of choices that filter a list (a game): outlined, and
/// light with dark text while it is chosen.
pub fn chip(ui: &mut egui::Ui, chosen: bool, text: impl Into<String>) -> egui::Response {
    let (ink, fill, edge) = if chosen {
        (ON_INK, INK, INK)
    } else {
        (INK, SURFACE, CONTROL_BORDER)
    };
    let button = egui::Button::new(egui::RichText::new(text.into()).color(ink))
        .fill(fill)
        .stroke(Stroke::new(1.0, edge));
    ui.add(button.corner_radius(CornerRadius::same(13)))
}

/// The line that folds and unfolds a part of a list: a chevron and `label`.
/// The chevron is painted, because Geist has none.
pub fn fold(ui: &mut egui::Ui, open: bool, label: &str) -> egui::Response {
    let sign = egui::Id::new("fold");
    let text = egui::RichText::new(label).font(font(GEIST_SEMIBOLD, BODY));
    let sign_atom = egui::Atom::custom(sign, vec2(CHEVRON, CHEVRON));
    let shown = egui::Button::selectable(false, (sign_atom, text)).atom_ui(ui);
    if let Some(place) = shown.rect(sign) {
        let place = egui::Rect::from_center_size(place.center(), vec2(CHEVRON, CHEVRON));
        let color = ui.style().interact(&shown.response).fg_stroke.color;
        let points = if open {
            [place.left_top(), place.right_top(), place.center_bottom()]
        } else {
            [place.left_top(), place.right_center(), place.left_bottom()]
        };
        let shape = egui::Shape::convex_polygon(points.to_vec(), color, Stroke::NONE);
        ui.painter().add(shape);
    }
    shown.response
}

/// The part of a list row that lies in `rect`: `text` at `at`.
fn write(painter: &egui::Painter, at: egui::Pos2, text: &str, size: f32, color: Color32) {
    let font = FontId::proportional(size);
    painter.text(at, egui::Align2::LEFT_CENTER, text, font, color);
}

/// Room for a list row of `height`, and the row's fill while the pointer is
/// on it or `selected`.
fn row_room(ui: &mut egui::Ui, height: f32, selected: bool) -> (egui::Rect, egui::Response) {
    let room = vec2(ui.available_width(), height);
    let (rect, response) = ui.allocate_exact_size(room, egui::Sense::click());
    if selected || response.hovered() {
        ui.painter_at(rect)
            .rect_filled(rect, RADIUS, SURFACE_RAISED);
    }
    (
        rect,
        response.on_hover_cursor(egui::CursorIcon::PointingHand),
    )
}

/// A list row: `name`, and `detail` dimmer in a column after it. A selected
/// row is lighter, with a light bar along its left edge.
pub fn row(ui: &mut egui::Ui, selected: bool, name: &str, detail: &str) -> egui::Response {
    let (rect, response) = row_room(ui, CONTROL, selected);
    let painter = ui.painter_at(rect);
    if selected {
        let bar = egui::Rect::from_min_size(rect.min, vec2(2.0, rect.height()));
        painter.rect_filled(bar, 0.0, INK);
    }
    let name = painter.layout_no_wrap(name.to_string(), FontId::proportional(BODY), INK);
    let left = rect.left() + 10.0;
    let y = rect.center().y;
    // The details line up in a column, unless a name is longer than it.
    let column = left + (name.size().x + 32.0).max(DETAIL_COLUMN);
    painter.galley(egui::pos2(left, y - name.size().y / 2.0), name, INK);
    write(&painter, egui::pos2(column, y), detail, BODY, INK_MUTED);
    response
}

/// A row of two lines for a list of projects: `title`, and `under` it in
/// the secondary text color. The row is lighter under the pointer.
pub fn card_row(ui: &mut egui::Ui, title: &str, under: &str) -> egui::Response {
    let (rect, response) = row_room(ui, 46.0, false);
    let painter = ui.painter_at(rect);
    for (down, text, size, color) in [(15.0, title, BODY, INK), (33.0, under, LABEL, INK_MUTED)] {
        let at = rect.left_top() + vec2(10.0, down);
        write(&painter, at, text, size, color);
    }
    response
}

/// A heading over a part of a panel, in the secondary text color.
pub fn section(ui: &mut egui::Ui, text: &str) {
    ui.add_space(4.0);
    let text = egui::RichText::new(text).font(font(GEIST_SEMIBOLD, BODY));
    ui.label(text.color(INK_MUTED));
}

/// A sentence that starts with the name of who did it, `who`. The name of an
/// AI is blue.
pub fn by_ai(ui: &mut egui::Ui, who: &str, sentence: &str, color: Color32) -> egui::Response {
    let mut job = egui::text::LayoutJob::default();
    let mut add = |text: &str, color| {
        let format = egui::TextFormat::simple(FontId::proportional(BODY), color);
        job.append(text, 0.0, format);
    };
    match sentence.strip_prefix(who) {
        Some(rest) => {
            add(who, AI);
            add(rest, color);
        }
        None => add(sentence, color),
    }
    ui.label(job)
}

/// The frame of a top bar: the window's background, with room for the
/// tabs' underline at its bottom edge.
pub fn bar_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(GROUND)
        .inner_margin(Margin::symmetric(16, 0))
        .stroke(Stroke::new(1.0, LINE))
}
