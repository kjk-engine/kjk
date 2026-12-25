//! The fields of a record as rows of a form. The rows come from the schema of the
//! record, so a new field of a record is in the form without any work here.

use bevy_egui::egui;
use record_types::{FieldShape, Shape, Value as Json};
use studio_core::records::{ContentMod, Entry, at, first_value, inside};

use crate::theme;

/// The width of the names in front of the fields.
const NAMES: f32 = 130.0;

/// What the form asks for.
#[derive(Clone, Debug)]
pub(super) enum Change {
    Set(String, Json),
    Remove(String),
}

pub(super) struct Form<'a> {
    pub held: &'a ContentMod,
    pub entry: &'a Entry,
    /// The nodes of the vehicle's model.
    pub nodes: &'a [String],
    /// The paths of the fields with a problem.
    pub wrong: &'a [String],
    pub changes: Vec<Change>,
}

/// The help of a field. Its lines come from the source of kjk, where a line has a
/// certain width.
fn help(summary: &str) -> String {
    summary.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A number as the file should have it, without the small errors of 32-bit numbers.
fn tidy(number: f64) -> Json {
    Json::from((number * 10_000.0).round() / 10_000.0)
}

impl Form<'_> {
    /// Every field of a table. `skip` are the fields that the window shows in another
    /// place.
    pub fn fields(&mut self, ui: &mut egui::Ui, path: &str, fields: &[FieldShape], skip: &[&str]) {
        for field in fields.iter().filter(|field| !skip.contains(&field.name)) {
            let path = inside(path, field.name);
            self.row(
                ui,
                &path,
                field.name,
                field.summary,
                &field.shape,
                field.required,
            );
        }
    }

    fn set(&mut self, path: &str, value: Json) {
        self.changes.push(Change::Set(path.to_string(), value));
    }

    /// The name of a field, what it holds, and a button that takes it away.
    pub fn row(
        &mut self,
        ui: &mut egui::Ui,
        path: &str,
        name: &str,
        summary: &str,
        shape: &Shape,
        is_needed: bool,
    ) {
        let value = self.held.get(self.entry, path).cloned();
        let is_wrong = self.wrong.iter().any(|wrong| wrong == path);
        let help = help(summary);
        let label = egui::RichText::new(name.replace('_', " ")).color(if is_wrong {
            theme::ERROR
        } else {
            theme::INK
        });
        if is_group(shape) {
            egui::CollapsingHeader::new(label)
                .id_salt(path)
                .default_open(value.is_some())
                .show(ui, |ui| self.group(ui, path, value.as_ref(), shape))
                .header_response
                .on_hover_text(help);
            return;
        }
        ui.horizontal(|ui| {
            let (rect, response) =
                ui.allocate_exact_size(egui::vec2(NAMES, theme::CONTROL), egui::Sense::hover());
            let mut names = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(rect)
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
            );
            names.add(egui::Label::new(label).truncate());
            response.on_hover_text(help);
            let Some(value) = value else {
                if ui.button("Set").clicked() {
                    self.set(path, first_value(shape));
                }
                return;
            };
            self.control(ui, path, &value, shape);
            if !is_needed
                && ui
                    .small_button("×")
                    .on_hover_text("Leave this out")
                    .clicked()
            {
                self.changes.push(Change::Remove(path.to_string()));
            }
        });
    }

    /// The fields of a table or the rows of a list.
    fn group(&mut self, ui: &mut egui::Ui, path: &str, value: Option<&Json>, shape: &Shape) {
        match shape {
            Shape::Fields { fields, .. } => {
                let is_there = value.is_some();
                let has_needed = fields.iter().any(|field| field.required);
                if !is_there && has_needed {
                    if ui.button("Set").clicked() {
                        self.set(path, first_value(shape));
                    }
                    return;
                }
                self.fields(ui, path, fields, &[]);
                if is_there && has_needed && ui.button("Leave this out").clicked() {
                    self.changes.push(Change::Remove(path.to_string()));
                }
            }
            Shape::List(item) => {
                let list = value
                    .and_then(Json::as_array)
                    .map_or(&[][..], Vec::as_slice);
                for (nth, held) in list.iter().enumerate() {
                    let path = format!("{path}[{nth}]");
                    ui.horizontal(|ui| {
                        if let Shape::Fields { fields, .. } = &**item {
                            ui.vertical(|ui| self.fields(ui, &path, fields, &[]));
                        } else {
                            self.control(ui, &path, held, item);
                        }
                        if ui
                            .small_button("×")
                            .on_hover_text("Take this away")
                            .clicked()
                        {
                            self.changes.push(Change::Remove(path.clone()));
                        }
                    });
                }
                if ui.button("Add").clicked() {
                    // A new one starts as the last one, which is often close to it.
                    let new = list.last().cloned().unwrap_or_else(|| first_value(item));
                    if value.is_some() {
                        self.set(&format!("{path}[{}]", list.len()), new);
                    } else {
                        self.set(path, Json::Array(vec![new]));
                    }
                }
            }
            Shape::Named(item) => {
                let table = value.and_then(Json::as_object);
                let names: Vec<String> =
                    table.map_or_else(Vec::new, |table| table.keys().cloned().collect());
                for name in &names {
                    let path = inside(path, name);
                    self.row(ui, &path, name, "", item, false);
                }
                let id = ui.id().with((path, "new name"));
                let mut name =
                    ui.data_mut(|data| data.get_temp::<String>(id).unwrap_or_else(String::new));
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut name)
                            .hint_text("name")
                            .desired_width(NAMES),
                    );
                    let is_new = !name.is_empty() && !names.contains(&name);
                    if ui.add_enabled(is_new, egui::Button::new("Add")).clicked() {
                        self.set(&inside(path, &name), first_value(item));
                        name.clear();
                    }
                });
                ui.data_mut(|data| data.insert_temp(id, name));
            }
            _ => {}
        }
    }

    fn control(&mut self, ui: &mut egui::Ui, path: &str, value: &Json, shape: &Shape) {
        match shape {
            Shape::Flag => {
                let mut flag = value.as_bool().unwrap_or(false);
                if ui.checkbox(&mut flag, "").changed() {
                    self.set(path, Json::from(flag));
                }
            }
            Shape::Whole(least, most) => {
                let mut number = value.as_i64().unwrap_or(0);
                let drag = egui::DragValue::new(&mut number)
                    .range(*least..=*most)
                    .update_while_editing(false);
                if ui.add(drag).changed() {
                    self.set(path, Json::from(number));
                }
            }
            Shape::Number => {
                if let Some(number) = number(ui, value) {
                    self.set(path, number);
                }
            }
            Shape::Choice(words) => {
                let now = value.as_str().unwrap_or("");
                egui::ComboBox::from_id_salt(path)
                    .selected_text(now)
                    .show_ui(ui, |ui| {
                        for word in *words {
                            if ui.selectable_label(*word == now, *word).clicked() {
                                self.set(path, Json::from(*word));
                            }
                        }
                    });
            }
            Shape::Fixed(item, _) if matches!(**item, Shape::Number) => {
                for (nth, held) in value.as_array().into_iter().flatten().enumerate() {
                    if let Some(number) = number(ui, held) {
                        self.set(&format!("{path}[{nth}]"), number);
                    }
                }
            }
            // Names in one line, with commas between them.
            Shape::List(item) if matches!(**item, Shape::Text) => {
                let names = value.as_array().into_iter().flatten();
                let names: Vec<&str> = names.filter_map(Json::as_str).collect();
                if let Some(text) = text(ui, path, &names.join(", "), 220.0) {
                    let names = text.split(',').map(str::trim);
                    let names = names.filter(|name| !name.is_empty());
                    self.set(path, names.map(Json::from).collect());
                }
            }
            Shape::Text | Shape::Either(..) => self.text(ui, path, value),
            _ => {
                ui.label(egui::RichText::new("Change this in the file.").color(theme::INK_MUTED));
            }
        }
    }

    fn text(&mut self, ui: &mut egui::Ui, path: &str, value: &Json) {
        let Some(now) = value.as_str() else {
            // A line of the game's talk table.
            let line = at(value, "strref").and_then(Json::as_u64);
            let says = line.map_or_else(|| value.to_string(), |line| format!("line {line}"));
            ui.label(egui::RichText::new(says).color(theme::INK_MUTED));
            return;
        };
        let is_node = path.ends_with(".socket") || path.ends_with(".node");
        let choices = if is_node {
            self.nodes.to_vec()
        } else {
            self.held.choices(self.entry, path)
        };
        let width = if choices.is_empty() { 220.0 } else { 180.0 };
        if let Some(text) = text(ui, path, now, width) {
            self.set(path, Json::from(text));
        }
        if choices.is_empty() {
            return;
        }
        egui::ComboBox::from_id_salt((path, "choices"))
            .selected_text("")
            .width(24.0)
            .show_ui(ui, |ui| {
                for choice in &choices {
                    if ui.selectable_label(choice == now, choice).clicked() {
                        self.set(path, Json::from(choice.as_str()));
                    }
                }
            });
    }
}

/// Whether a field needs more than one row.
fn is_group(shape: &Shape) -> bool {
    match shape {
        Shape::Fields { .. } | Shape::Named(_) => true,
        Shape::List(item) => !matches!(**item, Shape::Text),
        _ => false,
    }
}

/// A number that can be dragged or typed. It gives the new one.
fn number(ui: &mut egui::Ui, value: &Json) -> Option<Json> {
    let mut number = value.as_f64().unwrap_or(0.0);
    // A large number changes faster than a small one.
    let speed = (number.abs() * 0.01).clamp(0.01, 100.0);
    let drag = egui::DragValue::new(&mut number)
        .speed(speed)
        .max_decimals(4)
        .update_while_editing(false);
    ui.add(drag).changed().then(|| tidy(number))
}

/// A text that is done when the field loses the keys. It gives the new one.
fn text(ui: &mut egui::Ui, path: &str, now: &str, width: f32) -> Option<String> {
    let id = ui.id().with((path, "typed"));
    let mut typed = ui
        .data_mut(|data| data.get_temp::<String>(id))
        .unwrap_or_else(|| now.to_string());
    let response = ui.add(egui::TextEdit::singleline(&mut typed).desired_width(width));
    if response.has_focus() {
        ui.data_mut(|data| data.insert_temp(id, typed));
        return None;
    }
    ui.data_mut(|data| data.remove_temp::<String>(id));
    (response.lost_focus() && typed != now).then_some(typed)
}
