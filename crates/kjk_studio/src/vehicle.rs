//! The vehicle editor of kjk Studio (`kjk-studio vehicle <mod folder>`).
//!
//! The window shows a vehicle of the mod from above, from the side and from the front,
//! with the lines of its model behind it. Hull boxes, wheels, seats, exits and
//! hardpoints can be moved with the mouse. A form next to the plans has every field of
//! the record. It also changes the other records of the mod, such as parts, sets of
//! parts and handling.
//!
//! What the editor changes is the text of the mod's record files
//! (`studio_core::records`). The window says at once what is wrong with them.

mod form;
mod plans;
mod wires;

use std::path::{Path, PathBuf};

use bevy::prelude::*;
use bevy_egui::{EguiContexts, EguiPlugin, EguiPrimaryContextPass, egui};
use kjk_game::scene::FlyControls;
use record_types::{Shape, Value as Json};
use session::mod_plugins::Plugins;
use studio_core::records::{ContentMod, Entry, inside};

use crate::engine::engine;
use crate::theme;
use form::{Change, Form};
use plans::{Drag, Item, Placed, Plan, Shown, Sight, What};
use wires::Wires;

const VEHICLE: &str = "vehicle";
/// The kinds of records in the list, in this order.
const KINDS: [(&str, &str); 15] = [
    (VEHICLE, "Vehicles"),
    ("loadout", "Sets of parts"),
    ("part", "Parts"),
    ("object", "Objects in space"),
    ("handling", "Handling"),
    ("shot", "Shots"),
    ("damage_type", "Damage"),
    ("guidance", "Guidance of missiles"),
    ("pilot", "Pilots"),
    ("gunner", "Gunners"),
    ("formation", "Formations"),
    ("encounter", "Ship fights"),
    ("duel", "Fights that nobody sees"),
    ("path", "Paths"),
    ("furniture", "Furniture of ships"),
];
/// The lists of a vehicle's record that are in the plans, each with the heading of its
/// items and the name of one of them.
const LISTS: [(&str, &str, &str); 6] = [
    ("hull", "Hull boxes", "box"),
    ("wheels", "Wheels", "wheel"),
    ("seats", "Seats", "seat"),
    ("hardpoints", "Hardpoints", "hardpoint"),
    (WALLS, "Boxes of the room", "box"),
    ("inside.windows", "Windows of the room", "window"),
];
/// The boxes of the room inside. A vehicle without any has no such room.
const WALLS: &str = "inside.walls";
/// Places are multiples of this unless Alt is held, in metres.
const SNAP: f32 = 0.05;

/// The mod that the window shows.
#[derive(Resource)]
pub(crate) struct Workshop {
    held: ContentMod,
    entry: Option<Entry>,
    /// The path of the item that is picked, such as `seats.pilot`.
    picked: Option<String>,
    sight: Option<Sight>,
    drag: Option<Drag>,
    /// The plans leave out the room inside.
    hides_room: bool,
    wires: Wires,
    /// The name that is typed for the picked item.
    name: String,
    new: Option<New>,
    message: Option<String>,
    /// The window was closed while there are changes that are not saved.
    asks_to_close: bool,
}

/// The record that is about to be made.
struct New {
    kind: &'static str,
    name: String,
    like: String,
}

/// The ways to drive and to fly of kjk and of the modules in the folders `mods`.
fn models_of(own: &Plugins, mods: &[PathBuf]) -> Result<vehicle_api::VehicleModels, String> {
    let solved = (mods.iter())
        .map(|root| {
            Ok(record::SolvedMod {
                manifest: record::ModSource::open(root)?.manifest()?,
                root: root.clone(),
                profile_index: None,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let rules = rules::RuleBook::defaults();
    Ok(own.with_mods(&solved, &rules)?.vehicles)
}

impl Workshop {
    /// Opens the mod in `folder`. Its records can use those of `others`.
    pub fn open(folder: &Path, others: Vec<PathBuf>) -> Result<Self, String> {
        let mut mods = others.clone();
        mods.push(folder.to_path_buf());
        // A module that is not built yet is no reason to refuse the mod. The check then says
        // which records name a model that is not there.
        let own = Plugins::of(engine());
        let (models, message) = match models_of(&own, &mods) {
            Ok(models) => (models, None),
            Err(why) => (own.vehicles, Some(why)),
        };
        let records = engine().registry::<record::ContentRecords>().cloned();
        let records = records.unwrap_or_else(record::ContentRecords::default);
        let held = ContentMod::open(folder, &others, (records, models))?;
        let wires = Wires::start(held.game(), mods);
        let entries = held.entries();
        let first = entries.iter().find(|entry| entry.kind == VEHICLE);
        Ok(Self {
            entry: first.or(entries.first()).cloned(),
            held,
            picked: None,
            sight: None,
            drag: None,
            hides_room: false,
            wires,
            name: String::new(),
            new: None,
            message,
            asks_to_close: false,
        })
    }

    fn show(&mut self, entry: Entry) {
        self.entry = Some(entry);
        self.pick(None);
        self.sight = None;
    }

    fn pick(&mut self, path: Option<String>) {
        let name = path.as_deref().and_then(|path| path.rsplit('.').next());
        self.name = name.unwrap_or("").to_string();
        self.picked = path;
        self.drag = None;
    }

    fn fields(&self) -> Option<&Json> {
        self.held.checked.fields.get(&self.entry.as_ref()?.id)
    }

    fn items(&self) -> Vec<Item> {
        let is_vehicle = self
            .entry
            .as_ref()
            .is_some_and(|entry| entry.kind == VEHICLE);
        let fields = self.fields().filter(|_| is_vehicle);
        fields.map_or_else(Vec::new, plans::items)
    }

    /// Does what a part of the window asks for. A refusal is shown.
    fn change(&mut self, change: impl FnOnce(&mut ContentMod, &Entry) -> Result<(), String>) {
        let Some(entry) = self.entry.clone() else {
            return;
        };
        self.message = change(&mut self.held, &entry).err();
        // The picked item may be gone now.
        let is_gone =
            (self.picked.as_deref()).is_some_and(|path| self.held.get(&entry, path).is_none());
        if is_gone {
            self.pick(None);
        }
    }

    fn undo(&mut self) {
        self.held.undo();
        self.after_undo();
    }

    fn redo(&mut self) {
        self.held.redo();
        self.after_undo();
    }

    fn after_undo(&mut self) {
        self.change(|_, _| Ok(()));
    }

    fn save(&mut self) -> bool {
        match self.held.save() {
            Ok(written) => {
                self.message = Some(format!("{written} files saved."));
                true
            }
            Err(says) => {
                self.message = Some(says);
                false
            }
        }
    }

    /// Adds an item to one of the lists of the vehicle and picks it.
    fn add(&mut self, list: &str) {
        let one = LISTS.iter().find(|(known, ..)| *known == list);
        let Some(((_, _, one), fields)) = one.zip(self.fields()) else {
            return;
        };
        let held = studio_core::records::at(fields, list);
        let count = match held {
            Some(Json::Array(items)) => items.len(),
            Some(Json::Object(items)) => items.len(),
            _ => 0,
        };
        let middle = [0.0, 0.0, 0.0];
        let new = match list {
            "hull" => serde_json::json!({ "at": middle, "half": [1.0, 1.0, 1.0] }),
            "wheels" => serde_json::json!({ "at": middle, "radius_m": 0.4 }),
            "seats" if count == 0 => serde_json::json!({
                "order": 0, "kind": "pilot", "at": middle, "channels": ["flight"],
            }),
            "seats" => serde_json::json!({ "order": count, "kind": "passenger", "at": middle }),
            WALLS | "inside.windows" => {
                serde_json::json!({ "from": [-1.0, -1.0, -1.0], "to": [1.0, 1.0, -0.5] })
            }
            _ => serde_json::json!({
                "order": count, "kinds": ["weapon"], "size": 1, "at": middle,
            }),
        };
        let is_boxes = list == "hull" || list.starts_with("inside.");
        let path = if is_boxes {
            format!("{list}[{count}]")
        } else {
            free_name(fields, list, one)
        };
        // The first box starts the list.
        let is_first_box = is_boxes && held.is_none();
        self.change(|held, entry| {
            if is_first_box {
                held.set(entry, list, &Json::Array(vec![new]))
            } else {
                held.set(entry, &path, &new)
            }
        });
        self.held.end_step();
        self.pick(Some(path));
    }

    /// Adds a copy of the picked item. With `is_mirrored` it is on the other side of
    /// the vehicle.
    fn copy(&mut self, is_mirrored: bool) {
        let Some((path, fields)) = self.picked.clone().zip(self.fields()) else {
            return;
        };
        let Some(mut new) = studio_core::records::at(fields, &path).cloned() else {
            return;
        };
        if is_mirrored {
            mirror(&mut new);
        }
        let to = match path
            .strip_suffix(']')
            .and_then(|path| path.rsplit_once('['))
        {
            Some((list, _)) => {
                let list_of = studio_core::records::at(fields, list).and_then(Json::as_array);
                format!("{list}[{}]", list_of.map_or(0, Vec::len))
            }
            None => {
                let (list, name) = path.rsplit_once('.').unwrap_or(("", &path));
                if let Some(table) = new.as_object_mut()
                    && table.contains_key("order")
                {
                    let count = studio_core::records::at(fields, list).and_then(Json::as_object);
                    table.insert(
                        "order".into(),
                        Json::from(count.map_or(0, |held| held.len())),
                    );
                }
                let other = other_side(name).filter(|_| is_mirrored);
                let other = other.map(|name| inside(list, &name));
                other
                    .filter(|path| studio_core::records::at(fields, path).is_none())
                    .unwrap_or_else(|| free_name(fields, list, name))
            }
        };
        let part = path.strip_prefix("hardpoints.").and_then(|name| {
            let part = studio_core::records::at(fields, &inside("loadout", name))?.clone();
            Some((inside("loadout", to.strip_prefix("hardpoints.")?), part))
        });
        self.change(|held, entry| {
            held.set(entry, &to, &new)?;
            match part {
                Some((path, part)) => held.set(entry, &path, &part),
                None => Ok(()),
            }
        });
        self.held.end_step();
        self.pick(Some(to));
    }

    /// Takes the picked item away, and the part in a hardpoint with it.
    fn remove(&mut self) {
        let Some(path) = self.picked.clone() else {
            return;
        };
        let part = path
            .strip_prefix("hardpoints.")
            .map(|name| inside("loadout", name));
        let walls = self
            .fields()
            .and_then(|fields| studio_core::records::at(fields, WALLS))
            .and_then(Json::as_array);
        // A room without a floor is a mistake, so the last box takes the room with it.
        let is_last_wall = path.starts_with(WALLS) && walls.is_some_and(|walls| walls.len() == 1);
        self.change(|held, entry| {
            held.remove(entry, if is_last_wall { "inside" } else { &path })?;
            match part.filter(|part| held.get(entry, part).is_some()) {
                Some(part) => held.remove(entry, &part),
                None => Ok(()),
            }
        });
        self.held.end_step();
        self.pick(None);
    }

    fn rename(&mut self, name: &str) {
        let Some(path) = self.picked.clone() else {
            return;
        };
        self.change(|held, entry| held.rename(entry, &path, name));
        self.held.end_step();
        if self.message.is_none() {
            let list = path.rsplit_once('.').map_or("", |(list, _)| list);
            self.pick(Some(inside(list, name)));
        }
    }

    /// The models of the vehicle and of its parts, as far as they are read.
    fn models(&mut self) -> Vec<Placed> {
        let Some((entry, fields)) = self.entry.clone().zip(self.fields().cloned()) else {
            return Vec::new();
        };
        if entry.kind != VEHICLE {
            return Vec::new();
        }
        let mut found = Vec::new();
        let vector = |fields: &Json, path: &str| plans::vector(fields, path).unwrap_or([0.0; 3]);
        let name = fields.get("model").and_then(Json::as_str).unwrap_or("");
        let mut nodes = None;
        if !name.is_empty()
            && let Some(wire) = self.wires.get(name)
        {
            let hull = Placed {
                wire,
                at: vector(&fields, "model_at"),
                turn_deg: vector(&fields, "model_turn_deg"),
                scale: 1.0,
                hardpoint: None,
            };
            let places = hull.wire.nodes.iter();
            nodes = Some(
                places
                    .map(|(name, at)| (name.clone(), hull.of(*at)))
                    .collect::<std::collections::BTreeMap<_, _>>(),
            );
            found.push(hull);
        }
        let parts = fields.get("loadout").and_then(Json::as_object);
        for (hardpoint, part) in parts.into_iter().flatten() {
            let part = part.as_str().and_then(|id| self.held.checked.fields_of(id));
            let Some(part) = part else { continue };
            let model = part.get("model").and_then(Json::as_str);
            let Some(wire) = model.and_then(|model| self.wires.get(model)) else {
                continue;
            };
            let path = inside("hardpoints", hardpoint);
            let socket = studio_core::records::at(&fields, &format!("{path}.socket"))
                .and_then(Json::as_str)
                .and_then(|socket| nodes.as_ref()?.get(&socket.to_ascii_lowercase()));
            let place = socket
                .copied()
                .unwrap_or_else(|| vector(&fields, &format!("{path}.at")));
            let turn = vector(&fields, &format!("{path}.turn_deg"));
            found.push(Placed {
                wire,
                at: vector(&part, "model_at"),
                turn_deg: vector(&part, "model_turn_deg"),
                scale: (part.get("model_scale").and_then(Json::as_f64)).unwrap_or(1.0) as f32,
                hardpoint: Some((place, turn)),
            });
        }
        found
    }

    /// The paths of the fields of the shown record that have a problem.
    fn wrong(&self) -> Vec<String> {
        let id = self.entry.as_ref().map(|entry| entry.id.as_str());
        let problems = self.held.checked.problems.iter();
        problems
            .filter(|problem| Some(problem.error.record.as_str()) == id)
            .map(|problem| problem.error.field.path.clone())
            .collect()
    }

    /// The paths of the items with a wrong field.
    fn wrong_items(&self, items: &[Item]) -> Vec<String> {
        let wrong = self.wrong();
        let found = wrong.iter().filter_map(|path| item_of(items, path));
        found.map(|item| item.path.clone()).collect()
    }

    /// The commands of a run without a window (`--cmds 'edit pick seats.pilot'`).
    fn command(&mut self, words: &[&str]) {
        self.held.end_step();
        match words {
            ["show", id] => {
                let entries = self.held.entries();
                match entries.into_iter().find(|entry| entry.id == *id) {
                    Some(entry) => self.show(entry),
                    None => self.message = Some(format!("the mod has no record `{id}`")),
                }
            }
            ["pick", path] => {
                let is_there = |entry: &Entry| self.held.get(entry, path).is_some();
                if self.entry.as_ref().is_some_and(is_there) {
                    self.pick(Some((*path).to_string()));
                } else {
                    self.message = Some(format!("the record has no `{path}`"));
                }
            }
            ["pick"] => self.pick(None),
            ["set", path, value @ ..] => {
                // What is no JSON is a text.
                let text = value.join(" ");
                let value = serde_json::from_str(&text).unwrap_or(Json::from(text));
                self.change(|held, entry| held.set(entry, path, &value));
            }
            ["add", list] => self.add(list),
            ["copy"] => self.copy(false),
            ["mirror"] => self.copy(true),
            ["rename", name] => self.rename(name),
            ["remove"] => self.remove(),
            ["create", kind, name, like @ ..] => {
                match self.held.create(kind, name, like.first().copied()) {
                    Ok(entry) => self.show(entry),
                    Err(says) => self.message = Some(says),
                }
            }
            ["undo"] => self.undo(),
            ["redo"] => self.redo(),
            ["save"] => {
                self.save();
            }
            _ => {
                let words = words.join(" ");
                self.message = Some(format!(
                    "edit {words}: the vehicle editor has no such command"
                ));
            }
        }
        self.held.end_step();
    }
}

/// A name in `list` that is not used, such as `seat_2`.
fn free_name(fields: &Json, list: &str, one: &str) -> String {
    let one = one.trim_end_matches(|end: char| end.is_ascii_digit() || end == '_');
    let names = (1..).map(|nth| inside(list, &format!("{one}_{nth}")));
    let mut free = names.filter(|path| studio_core::records::at(fields, path).is_none());
    free.next().unwrap_or_else(String::new)
}

/// The name of the same thing on the other side of the vehicle.
fn other_side(name: &str) -> Option<String> {
    if name.contains("left") {
        Some(name.replace("left", "right"))
    } else if name.contains("right") {
        Some(name.replace("right", "left"))
    } else {
        None
    }
}

/// Puts an item on the other side of the vehicle. A place is a list of three numbers,
/// and a turn to the left becomes one to the right.
fn mirror(item: &mut Json) {
    let flip = |value: &mut Json| {
        if let Some(number) = value.as_f64() {
            // There is no -0 in a file.
            *value = Json::from(if number == 0.0 { 0.0 } else { -number });
        }
    };
    match item {
        Json::Array(place) => place.iter_mut().skip(1).take(1).for_each(flip),
        // The right side of a box of the room becomes its left side.
        Json::Object(fields) if fields.contains_key("from") => {
            let side = |fields: &serde_json::Map<String, Json>, corner: &str| {
                fields.get(corner)?.get(1).cloned()
            };
            let (right, left) = (side(fields, "from"), side(fields, "to"));
            for (corner, side) in [("from", left), ("to", right)] {
                let place = fields.get_mut(corner).and_then(|place| place.get_mut(1));
                if let Some((place, mut side)) = place.zip(side) {
                    flip(&mut side);
                    *place = side;
                }
            }
        }
        Json::Object(fields) => {
            for (name, value) in fields {
                match (name.as_str(), value) {
                    ("at", Json::Array(place)) => place.iter_mut().skip(1).take(1).for_each(flip),
                    ("exits", Json::Array(exits)) => exits.iter_mut().for_each(mirror),
                    // The yaw and the roll change, and the pitch stays.
                    ("turn_deg", Json::Array(turn)) => turn.iter_mut().step_by(2).for_each(flip),
                    ("facing_deg", facing) => flip(facing),
                    _ => {}
                }
            }
        }
        _ => {}
    }
}

/// Adds the vehicle editor to the app.
pub(crate) fn install(app: &mut App, workshop: Workshop, headless: bool) {
    app.insert_resource(workshop)
        .insert_resource(crate::file::Headless(headless))
        .insert_resource(kjk_game::rolloff::LightingMode::Enhanced)
        .insert_resource(FlyControls {
            keys_need_look: true,
            paused: true,
            keys: None,
        })
        .insert_resource(bevy_egui::EguiGlobalSettings {
            auto_create_primary_context: false,
            ..default()
        })
        .add_plugins(EguiPlugin::default())
        .add_systems(Startup, crate::ui::egui_writes_gamma)
        .add_systems(
            Update,
            (crate::ui::attach_egui, commands, publish, close).chain(),
        )
        .add_systems(EguiPrimaryContextPass, window);
}

fn commands(mut workshop: ResMut<Workshop>, mut requests: ResMut<console::EditRequests>) {
    for words in std::mem::take(&mut requests.0) {
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        workshop.command(&words);
    }
}

fn close(
    mut workshop: ResMut<Workshop>,
    mut events: MessageReader<bevy::window::WindowCloseRequested>,
    mut exit: MessageWriter<AppExit>,
) {
    if events.read().next().is_none() {
        return;
    }
    if workshop.held.is_changed() {
        workshop.asks_to_close = true;
    } else {
        exit.write(AppExit::Success);
    }
}

fn publish(workshop: Res<Workshop>, mut facts: ResMut<console::DumpFacts>) {
    if !facts.wanted() {
        return;
    }
    let checked = &workshop.held.checked;
    let numbers = workshop
        .entry
        .as_ref()
        .map(|entry| workshop.held.numbers(entry));
    facts.0.insert(
        "vehicle_editor".into(),
        serde_json::json!({
            "mod": workshop.held.manifest.id,
            "records": workshop.held.entries().iter().map(|entry| &entry.id).collect::<Vec<_>>(),
            "shown": workshop.entry.as_ref().map(|entry| &entry.id),
            "picked": workshop.picked,
            "fields": workshop.fields(),
            "numbers": numbers,
            "problems": checked.problems.iter().map(ToString::to_string).collect::<Vec<_>>(),
            "warnings": checked.warnings,
            "changed": workshop.held.is_changed(),
            "message": workshop.message,
            "models": { "read": workshop.wires.is_quiet(), "problem": workshop.wires.problem },
        }),
    );
}

fn window(
    mut contexts: EguiContexts,
    mut workshop: ResMut<Workshop>,
    mut exit: MessageWriter<AppExit>,
) {
    let Ok(ctx) = contexts.ctx_mut() else { return };
    let ctx = ctx.clone();
    let workshop = &mut *workshop;
    if !theme::ready(&ctx) {
        return;
    }
    // The plans fit the model as soon as it is read.
    if workshop.wires.take() {
        workshop.sight = None;
    }
    keys(&ctx, workshop);
    let mut root = egui::Ui::new(
        ctx.clone(),
        "vehicle editor".into(),
        egui::UiBuilder::new()
            .layer_id(egui::LayerId::background())
            .max_rect(ctx.viewport_rect()),
    );
    let panel = egui::Frame::new().fill(theme::SURFACE).inner_margin(12);
    egui::Panel::top("bar")
        .exact_size(theme::BAR)
        .frame(theme::bar_frame())
        .show(&mut root, |ui| bar(ui, workshop));
    egui::Panel::bottom("problems")
        .resizable(true)
        // Its size stays the same when a problem comes or goes, or the plans would jump.
        .default_size(118.0)
        .min_size(118.0)
        .frame(panel)
        .show(&mut root, |ui| problems(ui, workshop));
    egui::Panel::left("records")
        .resizable(true)
        .default_size(270.0)
        .frame(panel)
        .show(&mut root, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| lists(ui, workshop));
        });
    let is_vehicle = (workshop.entry.as_ref()).is_some_and(|entry| entry.kind == VEHICLE);
    if is_vehicle {
        egui::Panel::right("fields")
            .resizable(true)
            .default_size(430.0)
            .frame(panel)
            .show(&mut root, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| fields(ui, workshop));
            });
    }
    egui::CentralPanel::default()
        .frame(panel)
        .show(&mut root, |ui| {
            if is_vehicle {
                views(ui, workshop);
            } else {
                egui::ScrollArea::vertical().show(ui, |ui| fields(ui, workshop));
            }
        });
    if workshop.new.is_some() {
        new_record(&ctx, workshop);
    }
    if workshop.asks_to_close {
        ask_to_close(&ctx, workshop, &mut exit);
    }
    // One drag and one text are one step of undo.
    let is_busy = ctx.input(|input| input.pointer.any_down()) || ctx.egui_wants_keyboard_input();
    if !is_busy {
        workshop.held.end_step();
    }
}

fn keys(ctx: &egui::Context, workshop: &mut Workshop) {
    use egui::{Key, Modifiers};
    let pressed = |modifiers, key| ctx.input_mut(|input| input.consume_key(modifiers, key));
    if pressed(Modifiers::COMMAND, Key::S) {
        workshop.save();
    }
    if ctx.egui_wants_keyboard_input() {
        return;
    }
    if pressed(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z) || pressed(Modifiers::COMMAND, Key::Y)
    {
        workshop.redo();
    }
    if pressed(Modifiers::COMMAND, Key::Z) {
        workshop.undo();
    }
    if pressed(Modifiers::COMMAND, Key::D) {
        workshop.copy(false);
    }
    if pressed(Modifiers::NONE, Key::Delete) {
        workshop.remove();
    }
}

fn bar(ui: &mut egui::Ui, workshop: &mut Workshop) {
    ui.horizontal_centered(|ui| {
        ui.label(egui::RichText::new(&workshop.held.manifest.name).strong());
        let folder = workshop.held.folder().display().to_string();
        ui.label(egui::RichText::new(folder).color(theme::INK_MUTED));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let is_changed = workshop.held.is_changed();
            let save = ui.add_enabled(is_changed, theme::primary_button("Save"));
            if save
                .on_hover_text("Write the changed files (Ctrl+S).")
                .clicked()
            {
                workshop.save();
            }
            let redo = ui.add_enabled(workshop.held.can_redo(), egui::Button::new("Redo"));
            if redo.on_hover_text("Ctrl+Y").clicked() {
                workshop.redo();
            }
            let undo = ui.add_enabled(workshop.held.can_undo(), egui::Button::new("Undo"));
            if undo.on_hover_text("Ctrl+Z").clicked() {
                workshop.undo();
            }
            if ui.button("Fit the view").clicked() {
                workshop.sight = None;
            }
            let has_room = workshop
                .fields()
                .is_some_and(|fields| studio_core::records::at(fields, WALLS).is_some());
            if has_room {
                let mut is_shown = !workshop.hides_room;
                if ui.checkbox(&mut is_shown, "Show the room").changed() {
                    workshop.hides_room = !is_shown;
                }
            }
        });
    });
}

/// The records of the mod, and the items of the vehicle that is shown.
fn lists(ui: &mut egui::Ui, workshop: &mut Workshop) {
    ui.spacing_mut().item_spacing.y = 2.0;
    let entries = workshop.held.entries();
    let shown = workshop.entry.clone();
    for (kind, heading) in KINDS {
        let own: Vec<&Entry> = entries.iter().filter(|entry| entry.kind == kind).collect();
        let is_common = matches!(kind, VEHICLE | "loadout" | "part" | "handling");
        if own.is_empty() && !is_common {
            continue;
        }
        if heading_with_button(ui, heading, "New") {
            workshop.new = Some(New {
                kind,
                name: format!("my_{kind}"),
                like: String::new(),
            });
        }
        for entry in own {
            let name = entry.id.rsplit('/').next().unwrap_or("");
            let is_shown = shown.as_ref() == Some(entry);
            let has_problem = (workshop.held.checked.problems.iter())
                .any(|problem| problem.error.record == entry.id);
            let color = if has_problem {
                theme::ERROR
            } else {
                theme::INK
            };
            if row(ui, is_shown, name, "", color).clicked() {
                workshop.show(entry.clone());
            }
        }
    }
    let items = workshop.items();
    if (shown.as_ref()).is_none_or(|entry| entry.kind != VEHICLE) {
        return;
    }
    ui.add_space(8.0);
    ui.separator();
    if row(
        ui,
        workshop.picked.is_none(),
        "The whole vehicle",
        "",
        theme::INK,
    )
    .clicked()
    {
        workshop.pick(None);
    }
    let wrong = workshop.wrong_items(&items);
    for (list, heading, _) in LISTS {
        if heading_with_button(ui, heading, "Add") {
            workshop.add(list);
        }
        for item in items.iter().filter(|item| item.path.starts_with(list)) {
            let is_picked = workshop.picked.as_deref() == Some(item.path.as_str());
            let is_wrong = wrong.contains(&item.path);
            let color = if is_wrong { theme::ERROR } else { item.color() };
            let part = item.path.strip_prefix("hardpoints.").and_then(|name| {
                let part = studio_core::records::at(workshop.fields()?, &inside("loadout", name))?;
                Some(part.as_str()?.rsplit('/').next()?.to_string())
            });
            let name = if item.what == What::Exit {
                format!("    {}", item.name)
            } else {
                item.name.clone()
            };
            if row(
                ui,
                is_picked,
                &name,
                &part.unwrap_or_else(String::new),
                color,
            )
            .clicked()
            {
                workshop.pick(Some(item.path.clone()));
            }
        }
    }
}

fn heading_with_button(ui: &mut egui::Ui, heading: &str, button: &str) -> bool {
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        theme::section(ui, heading);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.push_id(heading, |ui| ui.small_button(button).clicked())
                .inner
        })
        .inner
    })
    .inner
}

/// A row of a list with a colour in front of its name and `detail` at its end.
fn row(
    ui: &mut egui::Ui,
    is_picked: bool,
    name: &str,
    detail: &str,
    color: egui::Color32,
) -> egui::Response {
    let size = egui::vec2(ui.available_width(), 22.0);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let painter = ui.painter_at(rect);
    if is_picked || response.hovered() {
        painter.rect_filled(rect, 4.0, theme::SURFACE_RAISED);
    }
    let bar = egui::Rect::from_min_size(rect.min, egui::vec2(3.0, rect.height()));
    painter.rect_filled(bar, 0.0, if is_picked { theme::INK_BRIGHT } else { color });
    let font = egui::FontId::proportional(theme::BODY);
    let middle = rect.center().y;
    painter.text(
        egui::pos2(rect.right() - 6.0, middle),
        egui::Align2::RIGHT_CENTER,
        detail,
        egui::FontId::proportional(12.0),
        theme::INK_MUTED,
    );
    painter.text(
        egui::pos2(rect.left() + 10.0, middle),
        egui::Align2::LEFT_CENTER,
        name,
        font,
        theme::INK,
    );
    response
}

/// The item that the field at `path` belongs to. A part belongs to its hardpoint.
fn item_of<'a>(items: &'a [Item], path: &str) -> Option<&'a Item> {
    let hardpoint = (path.strip_prefix("loadout.")).map(|name| inside("hardpoints", name));
    let path = hardpoint.as_deref().unwrap_or(path);
    let holds = |item: &&Item| {
        path.strip_prefix(item.path.as_str())
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(['.', '[']))
    };
    items
        .iter()
        .filter(holds)
        .max_by_key(|item| item.path.len())
}

/// The three plans.
fn views(ui: &mut egui::Ui, workshop: &mut Workshop) {
    let room = ui.available_rect_before_wrap();
    let mut items = workshop.items();
    let picked = workshop.picked.clone();
    if workshop.hides_room {
        items.retain(|item| !item.is_of_room() || Some(&item.path) == picked.as_ref());
    }
    let models = workshop.models();
    let mut sight = (workshop.sight).unwrap_or_else(|| plans::fit(&items, &models, room.size()));
    let gap = 8.0;
    let (left, right) = room.split_left_right_at_fraction(0.46);
    let left = left.with_max_x(left.max.x - gap / 2.0);
    let right = right.with_min_x(right.min.x + gap / 2.0);
    let (above, below) = right.split_top_bottom_at_fraction(0.5);
    let wrong = workshop.wrong_items(&items);
    let snap = if ui.input(|input| input.modifiers.alt) {
        0.0
    } else {
        SNAP
    };
    let shown = Shown {
        items: &items,
        models: &models,
        picked: picked.as_deref(),
        wrong: &wrong,
        snap,
    };
    for (rect, plan) in [
        (left, Plan::Top),
        (above.with_max_y(above.max.y - gap / 2.0), Plan::Side),
        (below.with_min_y(below.min.y + gap / 2.0), Plan::Front),
    ] {
        let done = plans::show(ui, rect, plan, &shown, &mut sight, &mut workshop.drag);
        if let Some(path) = done.picked {
            let drag = workshop.drag.take();
            workshop.pick(path);
            workshop.drag = drag;
        }
        for (path, place) in done.changed {
            let place: Json = (place.iter())
                .map(|number| Json::from(plans::snapped(*number, 0.0)))
                .collect();
            let is_new = (workshop.entry.as_ref())
                .is_some_and(|entry| workshop.held.get(entry, &path) != Some(&place));
            if is_new {
                workshop.change(|held, entry| held.set(entry, &path, &place));
            }
        }
    }
    workshop.sight = Some(sight);
}

/// The form of the picked item, or of the whole record.
fn fields(ui: &mut egui::Ui, workshop: &mut Workshop) {
    let Some(entry) = workshop.entry.clone() else {
        ui.label("This mod has no vehicles yet. Make one with the button New on the left.");
        return;
    };
    let shape = workshop.held.shape(&entry);
    let Some(Shape::Fields { fields, .. }) = &shape else {
        ui.label("Change this record in its file.");
        return;
    };
    let picked = workshop.picked.clone();
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(&entry.id).strong());
        let file = workshop.held.file_of(&entry);
        ui.label(egui::RichText::new(file).color(theme::INK_MUTED));
    });
    let wrong = workshop.wrong();
    let model = (workshop.held.get(&entry, "model").and_then(Json::as_str)).map(str::to_string);
    let nodes: Vec<String> = (model.filter(|_| entry.kind == VEHICLE))
        .and_then(|model| workshop.wires.get(&model))
        .map_or_else(Vec::new, |wire| wire.nodes.keys().cloned().collect());
    if picked.is_some() {
        head(ui, workshop);
    }
    let mut form = Form {
        held: &workshop.held,
        entry: &entry,
        nodes: &nodes,
        wrong: &wrong,
        changes: Vec::new(),
    };
    match &picked {
        None => {
            let skip: &[&str] = if entry.kind == VEHICLE {
                &["hull", "wheels", "seats", "hardpoints", "inside"]
            } else {
                &[]
            };
            form.fields(ui, "", fields, skip);
        }
        Some(path) => {
            let room = path.strip_prefix("inside.").and_then(|path| {
                let room = fields.iter().find(|field| field.name == "inside")?;
                match &room.shape {
                    Shape::Fields { fields, .. } => Some((fields, path)),
                    _ => None,
                }
            });
            let (fields, below) = room.unwrap_or((fields, path.as_str()));
            let list = below.split(['.', '[']).next().unwrap_or("");
            let of = fields.iter().find(|field| field.name == list);
            let item = of.and_then(|field| match &field.shape {
                Shape::List(item) | Shape::Named(item) => Some(&**item),
                _ => None,
            });
            if path.contains(".exits[") {
                let place = Shape::Fixed(Box::new(Shape::Number), 3);
                let summary = "Where the character stands, in metres forward, to the left and up.";
                form.row(ui, path, "at", summary, &place, true);
            } else if let Some(Shape::Fields { fields, .. }) = item {
                if let Some(name) = path.strip_prefix("hardpoints.") {
                    let part = inside("loadout", name);
                    let summary = "The part that a new vehicle has here.";
                    form.row(ui, &part, "part", summary, &Shape::Text, false);
                }
                form.fields(ui, path, fields, &[]);
            }
        }
    }
    for change in form.changes {
        workshop.change(|held, entry| match &change {
            Change::Set(path, value) => held.set(entry, path, value),
            Change::Remove(path) => held.remove(entry, path),
        });
    }
}

/// The name of the picked item, and what can be done with it.
fn head(ui: &mut egui::Ui, workshop: &mut Workshop) {
    let path = workshop.picked.clone().unwrap_or_else(String::new);
    ui.horizontal(|ui| {
        if path.ends_with(']') {
            ui.label(egui::RichText::new(&path).strong());
        } else {
            let name = ui.add(egui::TextEdit::singleline(&mut workshop.name).desired_width(120.0));
            if name.lost_focus() {
                let typed = workshop.name.clone();
                workshop.rename(&typed);
            }
        }
        if ui.button("Copy").on_hover_text("Ctrl+D").clicked() {
            workshop.copy(false);
        }
        let mirror = ui.button("Mirror");
        if mirror
            .on_hover_text("Add a copy on the other side of the vehicle.")
            .clicked()
        {
            workshop.copy(true);
        }
        if ui.button("Remove").on_hover_text("Delete").clicked() {
            workshop.remove();
        }
    });
    ui.separator();
}

/// What is wrong, and the numbers of the vehicle.
fn problems(ui: &mut egui::Ui, workshop: &mut Workshop) {
    let numbers = (workshop.entry.as_ref()).map(|entry| workshop.held.numbers(entry));
    let mut go = None;
    egui::ScrollArea::vertical().show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        if let Some(message) = &workshop.message {
            ui.label(egui::RichText::new(message).color(theme::WARN));
        }
        if let Some(problem) = &workshop.wires.problem {
            ui.label(egui::RichText::new(problem).color(theme::WARN));
        }
        let checked = &workshop.held.checked;
        for problem in &checked.problems {
            let says = egui::RichText::new(problem.to_string()).color(theme::ERROR);
            let label = egui::Label::new(says).sense(egui::Sense::click());
            if ui.add(label).on_hover_text("Go to this record").clicked() {
                go = Some(problem.error.clone());
            }
        }
        for warning in &checked.warnings {
            ui.label(egui::RichText::new(warning).color(theme::WARN));
        }
        if checked.problems.is_empty() {
            ui.label(egui::RichText::new("The records are correct.").color(theme::OK));
        }
        ui.horizontal_wrapped(|ui| {
            for (name, says) in numbers.unwrap_or_else(Vec::new) {
                // The name and its number are one label, which a new line does not part.
                let mut text = egui::text::LayoutJob::default();
                let name = egui::RichText::new(format!("{name}   ")).color(theme::INK_MUTED);
                let says = egui::RichText::new(says).color(theme::INK);
                for part in [name, says] {
                    let font = egui::FontSelection::Default;
                    part.append_to(&mut text, ui.style(), font, egui::Align::Center);
                }
                ui.add(egui::Label::new(text).extend());
                ui.add_space(12.0);
            }
        });
    });
    if let Some(error) = go {
        let entries = workshop.held.entries();
        if let Some(entry) = entries.into_iter().find(|entry| entry.id == error.record) {
            workshop.show(entry);
            let items = workshop.items();
            if let Some(item) = item_of(&items, &error.field.path) {
                workshop.pick(Some(item.path.clone()));
            }
        }
    }
}

fn new_record(ctx: &egui::Context, workshop: &mut Workshop) {
    let Some(mut new) = workshop.new.take() else {
        return;
    };
    let known = workshop.held.checked.ids_of(new.kind);
    let (mut makes, mut leaves) = (false, false);
    let modal = egui::Modal::new(egui::Id::new("new record")).show(ctx, |ui| {
        ui.heading(format!("New {}", new.kind.replace('_', " ")));
        ui.horizontal(|ui| {
            ui.label("Name");
            ui.text_edit_singleline(&mut new.name);
        });
        ui.horizontal(|ui| {
            ui.label("Copy of");
            let now = if new.like.is_empty() {
                "nothing"
            } else {
                &new.like
            };
            egui::ComboBox::from_id_salt("like")
                .width(300.0)
                .selected_text(now.to_string())
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut new.like, String::new(), "nothing");
                    for id in &known {
                        ui.selectable_value(&mut new.like, id.clone(), id);
                    }
                });
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            makes = ui.add(theme::primary_button("Make it")).clicked();
            leaves = ui.button("Cancel").clicked();
        });
    });
    if makes {
        let like = (!new.like.is_empty()).then_some(new.like.as_str());
        match workshop.held.create(new.kind, &new.name, like) {
            Ok(entry) => {
                workshop.message = None;
                workshop.show(entry);
            }
            Err(says) => {
                workshop.message = Some(says);
                workshop.new = Some(new);
            }
        }
    } else if !leaves && !modal.should_close() {
        workshop.new = Some(new);
    }
}

fn ask_to_close(ctx: &egui::Context, workshop: &mut Workshop, exit: &mut MessageWriter<AppExit>) {
    egui::Modal::new(egui::Id::new("unsaved")).show(ctx, |ui| {
        ui.heading("Save the changes?");
        ui.label("Some files have changes that are not saved.");
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui.add(theme::primary_button("Save")).clicked() {
                workshop.asks_to_close = false;
                if workshop.save() {
                    exit.write(AppExit::Success);
                }
            }
            if ui.button("Do not save").clicked() {
                exit.write(AppExit::Success);
            }
            if ui.button("Cancel").clicked() {
                workshop.asks_to_close = false;
            }
        });
    });
}
