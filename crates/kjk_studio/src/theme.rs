//! The editor's look, taken from the kjk launcher: near-black panels, light
//! grey text, and white as the one accent. The picker, the Jedi Academy
//! room editor and the level editor all use it.
//!
//! The colors meet WCAG 2.2's contrast ratios on the panels: 4.5 : 1 for
//! text and 3 : 1 for the edges of controls. Green, amber and red are only
//! for status (valid, a warning, an error). The 3D view keeps its own
//! colors, because they say what a thing is (collision, markers, links).

use bevy_egui::egui;
use egui::{Color32, CornerRadius, FontFamily, FontId, Margin, Stroke, TextStyle, vec2};

/// The window behind the panels, and the field a text is typed in.
pub const BACKGROUND: Color32 = Color32::from_rgb(0x11, 0x11, 0x11);
/// The panels.
pub const PANEL: Color32 = Color32::from_rgb(0x1A, 0x1A, 0x1A);
/// A button at rest, a selected list row, a floating window.
pub const RAISED: Color32 = Color32::from_rgb(0x26, 0x26, 0x26);
/// A button under the pointer.
const RAISED_HOVER: Color32 = Color32::from_rgb(0x33, 0x33, 0x33);
/// A button being pressed.
const RAISED_PRESSED: Color32 = Color32::from_rgb(0x40, 0x40, 0x40);
/// Lines between parts of a panel. They only group things, so they are
/// quieter than a control's edge.
pub const DIVIDER: Color32 = Color32::from_rgb(0x2E, 0x2E, 0x2E);
/// The edge of a button or a field: 3.3 : 1 on the panels.
pub const BORDER: Color32 = Color32::from_rgb(0x6B, 0x6B, 0x6B);
/// A selected toggle (a tool, a stance): 3 : 1 on the panels, with white
/// text on it at 5.7 : 1.
const SELECTED: Color32 = Color32::from_rgb(0x66, 0x66, 0x66);
/// Body text: 14.7 : 1 on the panels.
pub const TEXT: Color32 = Color32::from_rgb(0xEC, 0xEC, 0xEC);
/// Secondary text, such as a level's module name: 6.7 : 1 on the panels.
pub const TEXT_DIM: Color32 = Color32::from_rgb(0xA0, 0xA0, 0xA0);
/// The accent: the main button's fill, the tab underline, the selected
/// row's bar.
pub const ACCENT: Color32 = Color32::WHITE;
/// Text on the accent.
pub const ON_ACCENT: Color32 = Color32::from_rgb(0x11, 0x11, 0x11);
/// Status: something worked or is valid.
pub const OK: Color32 = Color32::from_rgb(0x6F, 0xCF, 0x7F);
/// Status: something to look at before going on.
pub const WARN: Color32 = Color32::from_rgb(0xE8, 0xB4, 0x4C);
/// Status: something failed.
pub const ERROR: Color32 = Color32::from_rgb(0xF0, 0x70, 0x6A);

/// Body text's size, in points.
pub const BODY: f32 = 14.0;
/// The height of a button, a field and a list row.
pub const CONTROL: f32 = 26.0;
/// The top bar's height.
pub const BAR: f32 = 44.0;
/// Where a list row's details start, from the start of its name.
const DETAIL_COLUMN: f32 = 340.0;

const RADIUS: CornerRadius = CornerRadius::same(4);

/// The look set on the window's egui context, for every theme egui has.
pub fn apply(ctx: &egui::Context) {
    ctx.all_styles_mut(|style| {
        style.text_styles = [
            (
                TextStyle::Heading,
                FontId::new(17.0, FontFamily::Proportional),
            ),
            (TextStyle::Body, FontId::new(BODY, FontFamily::Proportional)),
            (
                TextStyle::Button,
                FontId::new(BODY, FontFamily::Proportional),
            ),
            (
                TextStyle::Small,
                FontId::new(12.0, FontFamily::Proportional),
            ),
            (
                TextStyle::Monospace,
                FontId::new(13.0, FontFamily::Monospace),
            ),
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

        let visuals = &mut style.visuals;
        visuals.dark_mode = true;
        visuals.override_text_color = None;
        visuals.panel_fill = PANEL;
        visuals.window_fill = RAISED;
        visuals.window_stroke = Stroke::new(1.0, BORDER);
        visuals.window_corner_radius = CornerRadius::same(8);
        visuals.menu_corner_radius = CornerRadius::same(6);
        visuals.window_shadow = egui::Shadow {
            offset: [0, 6],
            blur: 18,
            spread: 0,
            color: Color32::from_black_alpha(140),
        };
        visuals.popup_shadow = egui::Shadow {
            offset: [0, 4],
            blur: 12,
            spread: 0,
            color: Color32::from_black_alpha(120),
        };
        visuals.extreme_bg_color = BACKGROUND;
        visuals.text_edit_bg_color = Some(BACKGROUND);
        visuals.faint_bg_color = Color32::from_rgb(0x1F, 0x1F, 0x1F);
        visuals.code_bg_color = BACKGROUND;
        visuals.hyperlink_color = TEXT;
        visuals.warn_fg_color = WARN;
        visuals.error_fg_color = ERROR;
        visuals.weak_text_color = Some(TEXT_DIM);
        visuals.selection = egui::style::Selection {
            bg_fill: SELECTED,
            // The text on a selection, and a focused field's edge.
            stroke: Stroke::new(1.0, ACCENT),
        };

        let widgets = &mut visuals.widgets;
        // Labels, separators and frames: nothing to press.
        widgets.noninteractive.bg_fill = PANEL;
        widgets.noninteractive.weak_bg_fill = PANEL;
        widgets.noninteractive.bg_stroke = Stroke::new(1.0, DIVIDER);
        widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
        widgets.noninteractive.corner_radius = RADIUS;
        // A control at rest: a dark fill with a grey edge, like the
        // launcher's "Open the save editor".
        widgets.inactive.weak_bg_fill = RAISED;
        widgets.inactive.bg_fill = RAISED_HOVER;
        widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER);
        widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT);
        widgets.inactive.corner_radius = RADIUS;
        widgets.inactive.expansion = 0.0;
        widgets.hovered.weak_bg_fill = RAISED_HOVER;
        widgets.hovered.bg_fill = RAISED_PRESSED;
        widgets.hovered.bg_stroke = Stroke::new(1.0, TEXT_DIM);
        widgets.hovered.fg_stroke = Stroke::new(1.5, ACCENT);
        widgets.hovered.corner_radius = RADIUS;
        widgets.hovered.expansion = 0.0;
        widgets.active.weak_bg_fill = RAISED_PRESSED;
        widgets.active.bg_fill = RAISED_PRESSED;
        widgets.active.bg_stroke = Stroke::new(1.0, ACCENT);
        widgets.active.fg_stroke = Stroke::new(1.5, ACCENT);
        widgets.active.corner_radius = RADIUS;
        widgets.active.expansion = 0.0;
        widgets.open.weak_bg_fill = RAISED_HOVER;
        widgets.open.bg_fill = RAISED_HOVER;
        widgets.open.bg_stroke = Stroke::new(1.0, TEXT_DIM);
        widgets.open.fg_stroke = Stroke::new(1.0, ACCENT);
        widgets.open.corner_radius = RADIUS;
    });
}

/// The main action of a part of the window: white with dark text, like the
/// launcher's Play. A window shows one at a time where it can.
pub fn primary_button(text: impl Into<String>) -> egui::Button<'static> {
    egui::Button::new(egui::RichText::new(text.into()).color(ON_ACCENT).strong())
        .fill(ACCENT)
        .stroke(Stroke::NONE)
        .min_size(vec2(88.0, CONTROL))
}

/// A choice in a row of choices that filter a list (a game): outlined, and white with dark text while it is chosen.
pub fn chip(ui: &mut egui::Ui, chosen: bool, text: impl Into<String>) -> egui::Response {
    let text = egui::RichText::new(text.into());
    let button = if chosen {
        egui::Button::new(text.color(ON_ACCENT))
            .fill(ACCENT)
            .stroke(Stroke::new(1.0, ACCENT))
    } else {
        egui::Button::new(text.color(TEXT))
            .fill(PANEL)
            .stroke(Stroke::new(1.0, BORDER))
    };
    ui.add(button.corner_radius(CornerRadius::same(13)))
}

/// A list row: `name`, and `detail` dimmer in a column after it. A selected
/// row is lighter, with a white bar along its left edge.
pub fn row(ui: &mut egui::Ui, selected: bool, name: &str, detail: &str) -> egui::Response {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(vec2(width, CONTROL), egui::Sense::click());
    let painter = ui.painter_at(rect);
    if selected {
        painter.rect_filled(rect, RADIUS, RAISED_HOVER);
        let bar = egui::Rect::from_min_size(rect.min, vec2(2.0, rect.height()));
        painter.rect_filled(bar, 0.0, ACCENT);
    } else if response.hovered() {
        painter.rect_filled(rect, RADIUS, RAISED);
    }
    let font = FontId::new(BODY, FontFamily::Proportional);
    let y = rect.center().y;
    let name = painter.layout_no_wrap(name.to_string(), font.clone(), TEXT);
    let left = rect.left() + 10.0;
    // The details line up in a column, unless a name is longer than it.
    let column = left + (name.size().x + 32.0).max(DETAIL_COLUMN);
    painter.galley(egui::pos2(left, y - name.size().y / 2.0), name, TEXT);
    painter.text(
        egui::pos2(column, y),
        egui::Align2::LEFT_CENTER,
        detail,
        font,
        TEXT_DIM,
    );
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A row of two lines for a list of projects: `title`, and `under` it in
/// the secondary text color. The row is lighter under the pointer.
pub fn card_row(ui: &mut egui::Ui, title: &str, under: &str) -> egui::Response {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(vec2(width, 46.0), egui::Sense::click());
    let painter = ui.painter_at(rect);
    if response.hovered() {
        painter.rect_filled(rect, RADIUS, RAISED);
    }
    let left = rect.left() + 10.0;
    painter.text(
        egui::pos2(left, rect.top() + 6.0),
        egui::Align2::LEFT_TOP,
        title,
        FontId::new(BODY, FontFamily::Proportional),
        TEXT,
    );
    painter.text(
        egui::pos2(left, rect.top() + 26.0),
        egui::Align2::LEFT_TOP,
        under,
        FontId::new(12.0, FontFamily::Proportional),
        TEXT_DIM,
    );
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A heading over a part of a panel, in the secondary text color.
pub fn section(ui: &mut egui::Ui, text: &str) {
    ui.add_space(4.0);
    ui.label(egui::RichText::new(text).color(TEXT_DIM).strong());
}

/// The frame of a top bar: the window's background, with room for the
/// tabs' underline at its bottom edge.
pub fn bar_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(BACKGROUND)
        .inner_margin(Margin::symmetric(16, 0))
        .stroke(Stroke::new(1.0, DIVIDER))
}
