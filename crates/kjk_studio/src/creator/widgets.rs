//! The parts that the creator's panel is made of: a slider row, a group that
//! folds, colour swatches and buttons with pictures.

use bevy_egui::egui;
use egui::{Align2, Color32, FontId, Rect, Response, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

use super::look::Swatch;
use crate::theme;

const ROW: f32 = 24.0;
const LABEL: f32 = 134.0;
const FIELD: f32 = 52.0;

/// A slider with its name on the left and its number on the right. The bar is
/// filled from the value at rest to the present one.
pub(super) struct Row<'a> {
    pub(super) label: &'a str,
    pub(super) hint: &'a str,
    pub(super) low: f32,
    pub(super) high: f32,
    pub(super) rest: f32,
    /// The natural range. Marks show it when the slider may go further.
    pub(super) natural: (f32, f32),
}

impl<'a> Row<'a> {
    pub(super) fn new(label: &'a str, (low, high): (f32, f32), rest: f32) -> Self {
        Self {
            label,
            hint: "",
            low,
            high,
            rest,
            natural: (low, high),
        }
    }

    /// Draws the row and changes `value`. True when it changed. A double
    /// click on the bar or on the name puts it back to rest.
    pub(super) fn show(&self, ui: &mut Ui, value: &mut f32) -> bool {
        self.show_with(ui, value, LABEL)
    }

    /// The same row with less room for the name.
    pub(super) fn show_short(&self, ui: &mut Ui, value: &mut f32) -> bool {
        self.show_with(ui, value, 58.0)
    }

    fn show_with(&self, ui: &mut Ui, value: &mut f32, label: f32) -> bool {
        let before = *value;
        let (rect, all) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
        let name = Rect::from_min_size(rect.min, vec2(label, ROW));
        let field = Rect::from_min_max(pos2(rect.max.x - FIELD, rect.min.y), rect.max);
        let bar = Rect::from_min_max(
            pos2(name.max.x + 8.0, rect.min.y),
            pos2(field.min.x - 12.0, rect.max.y),
        );
        let id = all.id;
        let on_name = ui.interact(name, id.with("name"), Sense::click());
        let on_bar = ui.interact(bar, id.with("bar"), Sense::click_and_drag());
        let place = |x: f32| egui::remap_clamp(x, self.low..=self.high, bar.x_range());
        if on_name.double_clicked() || on_bar.double_clicked() {
            *value = self.rest;
        } else if (on_bar.dragged() || on_bar.clicked())
            && let Some(at) = on_bar.interact_pointer_pos()
        {
            *value = egui::remap_clamp(at.x, bar.x_range(), self.low..=self.high);
            // The value at rest is easy to find again.
            if (place(self.rest) - at.x).abs() < 3.0 {
                *value = self.rest;
            }
        }
        ui.put(
            field.shrink2(vec2(0.0, 2.0)),
            egui::DragValue::new(value)
                .range(self.low..=self.high)
                .speed((self.high - self.low) / 400.0)
                .max_decimals(2)
                .min_decimals(2)
                .update_while_editing(false),
        );
        if ui.is_rect_visible(rect) {
            let painter = ui.painter();
            let moved = (*value - self.rest).abs() > 1e-4;
            let color = if moved { theme::INK } else { theme::INK_MUTED };
            painter.with_clip_rect(name).text(
                name.left_center(),
                Align2::LEFT_CENTER,
                self.label,
                FontId::proportional(13.0),
                color,
            );
            let y = bar.center().y;
            let line = |from: f32, to: f32, half: f32| {
                Rect::from_min_max(pos2(from.min(to), y - half), pos2(from.max(to), y + half))
            };
            painter.rect_filled(line(bar.min.x, bar.max.x, 1.5), 1.5, theme::LINE);
            let tick = |x: f32, half: f32, color: Color32| {
                painter.vline(x, (y - half)..=(y + half), Stroke::new(1.0, color));
            };
            for edge in [self.natural.0, self.natural.1] {
                if edge > self.low && edge < self.high {
                    tick(place(edge), 5.0, theme::WARN);
                }
            }
            tick(place(self.rest), 4.0, theme::CONTROL_BORDER);
            let far = *value < self.natural.0 - 1e-4 || *value > self.natural.1 + 1e-4;
            let color = if far { theme::WARN } else { theme::INK_BRIGHT };
            painter.rect_filled(line(place(self.rest), place(*value), 1.5), 1.5, color);
            let held = on_bar.hovered() || on_bar.dragged();
            let handle = if moved || held {
                color
            } else {
                theme::INK_MUTED
            };
            painter.circle_filled(pos2(place(*value), y), if held { 6.5 } else { 5.5 }, handle);
        }
        if !self.hint.is_empty() {
            on_name.on_hover_text(self.hint);
        }
        *value != before
    }
}

/// What a click on a group's header asked for.
#[derive(Default)]
pub(super) struct Header {
    pub(super) reset: bool,
}

/// A group that folds. `changed` shows a mark and the button that puts the
/// group back. `lock` adds a box that keeps the group out of random faces.
pub(super) fn group(
    ui: &mut Ui,
    title: &str,
    open: bool,
    changed: bool,
    lock: Option<&mut bool>,
    body: impl FnOnce(&mut Ui),
) -> Header {
    let id = ui.make_persistent_id(("creator group", title));
    let state =
        egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, open);
    let mut out = Header::default();
    let mut toggled = false;
    let (_, header, _) = state
        .show_header(ui, |ui| {
            let text = egui::RichText::new(title).strong();
            let name = egui::Label::new(text)
                .sense(Sense::click())
                .selectable(false);
            toggled = ui.add(name).clicked();
            if changed {
                let (dot, _) = ui.allocate_exact_size(vec2(6.0, 6.0), Sense::hover());
                ui.painter()
                    .circle_filled(dot.center(), 3.0, theme::INK_BRIGHT);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if changed {
                    out.reset = ui
                        .small_button("Reset")
                        .on_hover_text("Puts every value of this group back.")
                        .clicked();
                }
                if let Some(lock) = lock {
                    ui.checkbox(lock, egui::RichText::new("Lock").small())
                        .on_hover_text("Random faces do not change a locked group.");
                }
            });
        })
        .body(|ui| {
            body(ui);
            ui.add_space(4.0);
        });
    drop(header);
    if toggled {
        let mut state =
            egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, open);
        state.toggle(ui);
        state.store(ui.ctx());
    }
    out
}

pub(super) fn paint(color: [f32; 3]) -> Color32 {
    let [r, g, b] = bytes(color);
    Color32::from_rgb(r, g, b)
}

fn bytes(color: [f32; 3]) -> [u8; 3] {
    color.map(|x| (x.clamp(0.0, 1.0) * 255.0).round() as u8)
}

/// Named colours and a picker for any other one. `base` is the colour that
/// the values are multiplied by before they are shown. Returns a new value.
pub(super) fn colors(
    ui: &mut Ui,
    names: &[Swatch],
    now: [f32; 3],
    base: [f32; 3],
) -> Option<[f32; 3]> {
    let shown = |value: [f32; 3]| [0, 1, 2].map(|i| value[i] * base[i]);
    let mut out = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
        for swatch in names {
            let (rect, on) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::click());
            let chosen = (0..3).all(|i| (swatch.value[i] - now[i]).abs() < 0.004);
            let edge = if chosen {
                Stroke::new(2.0, theme::INK_BRIGHT)
            } else if on.hovered() {
                Stroke::new(1.0, theme::INK_MUTED)
            } else {
                Stroke::new(1.0, theme::LINE)
            };
            ui.painter().rect(
                rect,
                4.0,
                paint(shown(swatch.value)),
                edge,
                StrokeKind::Inside,
            );
            if on.on_hover_text(swatch.label).clicked() {
                out = Some(swatch.value);
            }
        }
        let mut color = bytes(shown(now));
        if ui
            .color_edit_button_srgb(&mut color)
            .on_hover_text("Any other colour")
            .changed()
        {
            out = Some([0, 1, 2].map(|i| f32::from(color[i]) / 255.0 / base[i]));
        }
    });
    out
}

/// A button with a picture and a name under it.
pub(super) fn tile(
    ui: &mut Ui,
    size: egui::Vec2,
    picture: Option<&egui::TextureHandle>,
    label: &str,
    chosen: bool,
) -> Response {
    let line = 18.0;
    let (rect, on) = ui.allocate_exact_size(size + vec2(0.0, line), Sense::click());
    if !ui.is_rect_visible(rect) {
        return on;
    }
    let painter = ui.painter().with_clip_rect(rect.expand(1.0));
    let face = Rect::from_min_size(rect.min, size);
    painter.rect_filled(face, 4.0, theme::SURFACE_RAISED);
    if let Some(picture) = picture {
        let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        painter.image(picture.id(), face.shrink(1.0), whole, Color32::WHITE);
    }
    let edge = if chosen {
        Stroke::new(2.0, theme::INK_BRIGHT)
    } else if on.hovered() {
        Stroke::new(1.0, theme::INK)
    } else {
        Stroke::new(1.0, theme::LINE)
    };
    painter.rect_stroke(face, 4.0, edge, StrokeKind::Inside);
    let color = if chosen { theme::INK } else { theme::INK_MUTED };
    // A long name is written smaller, so that all of it can be read.
    let written = |size| painter.layout_no_wrap(label.into(), FontId::proportional(size), color);
    let mut text = written(12.0);
    if text.size().x > size.x + 4.0 {
        text = written((12.0 * size.x / text.size().x).max(8.0));
    }
    let middle = pos2(face.center().x, face.max.y + line * 0.5);
    painter.galley(middle - text.size() * 0.5, text, color);
    on
}
