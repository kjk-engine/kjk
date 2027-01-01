//! The creator's panel, on the left side of the window: the character's file,
//! the tabs with everything that can be changed, and the cameras.

use std::collections::BTreeSet;
use std::sync::Arc;

use asset_odyssey::face::{FaceFile, LIP_SHAPES};
use bevy_egui::egui;
use egui::{Ui, vec2};
use kjk_game::face_rig::Emotion;

use super::bank::{Bank, Slider};
use super::file::{self, Gender, KeyValue};
use super::hair::StyleKind;
use super::look;
use super::skin::{self, Layer};
use super::tiles::{self, Tiles};
use super::widgets::{Row, colors, group, tile};
use super::{BEYOND, Creator, MOST_FACES, bake, closet, command};
use crate::character::CharacterState;
use crate::state::EditorState;
use crate::theme;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Tab {
    #[default]
    Face,
    Body,
    Skin,
    Hair,
    Style,
    Clothes,
    Expression,
}

const TABS: [(Tab, &str); 7] = [
    (Tab::Face, "Face"),
    (Tab::Body, "Body"),
    (Tab::Skin, "Skin"),
    (Tab::Hair, "Hair"),
    (Tab::Style, "Style"),
    (Tab::Clothes, "Clothes"),
    (Tab::Expression, "Expression"),
];

/// The average colour of the face picture. The swatches show a skin tone on
/// it.
const SKIN_BASE: [f32; 3] = [0.80, 0.62, 0.55];

/// What the mouth says in each shape of a `.lip` file.
pub(super) const LIP_NAMES: [&str; LIP_SHAPES] = [
    "ee", "eh", "uh", "ah", "oh", "oo", "y", "s", "f, v", "n", "th", "m, b, p", "t, d", "sh",
    "l, r", "k, g",
];

/// What the panel remembers between frames.
#[derive(Default)]
pub(crate) struct Panel {
    tab: Tab,
    search: String,
    /// The name in the field beside "Save".
    id: String,
    /// The character whose name the field shows.
    named: Option<String>,
    /// The number of the last random face.
    seed: u64,
    strength: Option<f32>,
    /// The region whose faces are mixed. None is the whole face.
    region: Option<&'static str>,
    tiles: Tiles,
    names: bake::Names,
    baking: bool,
    /// One slider moves the left and the right side of the face.
    one_side: bool,
    pub(super) shape: Option<usize>,
}

impl Panel {
    pub(crate) fn open(&mut self, name: &str) -> Result<(), String> {
        let found = TABS
            .iter()
            .find(|(_, label)| label.eq_ignore_ascii_case(name));
        let (tab, _) = found.ok_or_else(|| format!("There is no tab \"{name}\"."))?;
        self.tab = *tab;
        Ok(())
    }

    /// A new number for something random. It is short, so a person can write
    /// it down.
    pub(super) fn next_seed(&self) -> u64 {
        let time = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |time| time.as_nanos() as u64);
        super::random::Random::new(time ^ self.seed).number(100_000)
    }
}

/// Draws the panel when the loaded character belongs to the creator.
pub(crate) fn panel(root: &mut Ui, state: &mut EditorState, cs: &mut CharacterState) {
    let Some(bank) = cs.creator.bank().cloned() else {
        return;
    };
    let mut panel = std::mem::take(&mut cs.creator.panel);
    panel.tiles.collect(root.ctx());
    cs.creator.holding = root.ctx().input(|input| input.pointer.any_down());
    egui::Panel::left("character_creator_panel")
        .default_size(392.0)
        .show(root, |ui| {
            head(ui, &mut panel, state, cs);
            egui::Panel::bottom("character_creator_view").show(ui, |ui| view(ui, state, cs));
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt(("creator tab", panel.tab as usize))
                        .auto_shrink(false)
                        .show(ui, |ui| match panel.tab {
                            Tab::Face => face(ui, &mut panel, &bank, state, cs),
                            Tab::Body => body(ui, &mut panel, &bank, state, cs),
                            Tab::Skin => skin(ui, &mut cs.creator),
                            Tab::Hair => hair(ui, &mut panel, &mut cs.creator),
                            Tab::Style => style(ui, &mut panel, &mut cs.creator),
                            Tab::Clothes => closet::clothes(ui, &mut panel, state, cs),
                            Tab::Expression => expression(ui, &mut panel, state, cs),
                        });
                });
        });
    // A command may have opened another tab meanwhile.
    cs.creator.panel = panel;
}

/// Runs a command as if it had been typed, and says what happened.
fn run(state: &mut EditorState, cs: &mut CharacterState, words: &[&str]) {
    let answer = command(words, state, cs);
    let text = answer.strip_prefix("ok: ").unwrap_or(&answer);
    state.say(text);
}

/// The name, the file and the buttons that work on the whole character.
fn head(ui: &mut Ui, panel: &mut Panel, state: &mut EditorState, cs: &mut CharacterState) {
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.heading("Character creator");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let (back, forth) = cs.creator.history().steps();
            let redo = ui.add_enabled(forth > 0, egui::Button::new("Redo"));
            if redo.on_hover_text("Ctrl+Y").clicked() {
                cs.creator.redo();
            }
            let undo = ui.add_enabled(back > 0, egui::Button::new("Undo"));
            if undo.on_hover_text("Ctrl+Z").clicked() {
                cs.creator.undo();
            }
        });
    });
    if panel.named.as_deref() != Some(&cs.creator.person().id) {
        panel.id.clone_from(&cs.creator.person().id);
        panel.named = Some(panel.id.clone());
    }
    ui.horizontal(|ui| {
        for gender in [Gender::Female, Gender::Male] {
            let label = if gender.is_female() { "Woman" } else { "Man" };
            let now = cs.creator.gender() == gender;
            if ui.selectable_label(now, label).clicked() && !now {
                run(state, cs, &["gender", gender.label()]);
            }
        }
        let field = egui::TextEdit::singleline(&mut panel.id)
            .hint_text("name")
            .desired_width(110.0);
        ui.add(field).on_hover_text(
            "The name of the character's file. It has small letters, digits and underscores.",
        );
        let id = panel.id.trim().to_string();
        let good = file::good_id(&id);
        if ui.add_enabled(good, egui::Button::new("Save")).clicked() {
            run(state, cs, &["save", &id]);
        }
        ui.menu_button("Open", |ui| {
            let ids = cs.creator.mod_dir().map_or_else(Vec::new, file::list);
            if ids.is_empty() {
                ui.label("This mod has no saved characters.");
            }
            for id in ids {
                if ui.button(&id).clicked() {
                    run(state, cs, &["load", &id]);
                    ui.close();
                }
            }
            ui.separator();
            if ui.button("New character").clicked() {
                run(state, cs, &["new"]);
                ui.close();
            }
        });
        let bake = ui.selectable_label(panel.baking, "Bake");
        if bake
            .on_hover_text("Writes the character as files for the game.")
            .clicked()
        {
            panel.baking = !panel.baking;
        }
    });
    if panel.baking {
        baking(ui, panel, state, cs);
    }
    if let Some(problem) = &cs.creator.problem {
        let mut done = false;
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(theme::ERROR, problem);
            done = ui.small_button("Close").clicked();
        });
        if done {
            cs.creator.problem = None;
        }
    }
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        ui.spacing_mut().button_padding.x = 7.0;
        for (tab, label) in TABS {
            ui.selectable_value(&mut panel.tab, tab, label);
        }
    });
    ui.separator();
}

/// The names of the files that a bake writes.
fn baking(ui: &mut Ui, panel: &mut Panel, state: &mut EditorState, cs: &mut CharacterState) {
    egui::Frame::group(ui.style()).show(ui, |ui| {
        let id = panel.id.trim().to_string();
        let plain = bake::Names::of(&id);
        let field = |ui: &mut Ui, label: &str, value: &mut String, hint: &str, about: &str| {
            ui.horizontal(|ui| {
                ui.add_sized(
                    vec2(110.0, 20.0),
                    egui::Label::new(label).halign(egui::Align::LEFT),
                );
                let field = egui::TextEdit::singleline(value)
                    .hint_text(hint)
                    .desired_width(ui.available_width() - 8.0);
                ui.add(field).on_hover_text(about);
            });
        };
        let names = &mut panel.names;
        field(
            ui,
            "Mod folder",
            &mut names.folder,
            "the opened mod",
            "The mod folder that gets the files. An empty field is the mod that is open now.",
        );
        field(
            ui,
            "Body model",
            &mut names.body,
            &plain.body,
            "The name of the body's model. It has at most 11 characters.",
        );
        field(
            ui,
            "Head model",
            &mut names.head,
            &plain.head,
            "The name of the head's model. It has at most 11 characters.",
        );
        field(
            ui,
            "Texture names",
            &mut names.textures,
            &plain.textures,
            "The start of the names of the character's textures. It has at most 10 characters.",
        );
        let busy = cs.creator.bake.is_some();
        let good = file::good_id(&id) && !busy;
        ui.horizontal(|ui| {
            if ui
                .add_enabled(good, egui::Button::new("Bake now"))
                .clicked()
            {
                let words = panel.names.words(&id);
                let words: Vec<&str> = words.iter().map(String::as_str).collect();
                run(state, cs, &words);
            }
            if busy {
                ui.spinner();
                ui.label("The character is being written.");
            } else if id.is_empty() {
                ui.label("Give the character a name first.");
            }
        });
        match &cs.creator.baked {
            Some(Ok(report)) => {
                ui.label(egui::RichText::new(report.text()).small());
            }
            Some(Err(why)) => {
                ui.colored_label(theme::ERROR, why);
            }
            None => {}
        }
    });
}

/// The cameras and the lights.
fn view(ui: &mut Ui, state: &mut EditorState, cs: &mut CharacterState) {
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.spacing_mut().button_padding.x = 7.0;
        for (preset, label) in super::CAMERAS {
            if ui.button(label).clicked() {
                run(state, cs, &["camera", preset]);
            }
        }
    });
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.spacing_mut().button_padding.x = 7.0;
        for set in &crate::light_sets::SETS {
            let on = cs.light_set == set.name;
            if ui.selectable_label(on, set.label).clicked() && !on {
                (state.pending_commands).push(format!("light_set {}", set.name));
            }
        }
    });
}

fn face(
    ui: &mut Ui,
    panel: &mut Panel,
    bank: &Arc<Bank>,
    state: &mut EditorState,
    cs: &mut CharacterState,
) {
    if panel.search.is_empty() {
        presets(ui, panel, bank, state, cs);
        mix(ui, panel, bank, &mut cs.creator);
        random(ui, panel, "face", state, cs);
        ui.separator();
    }
    sliders(ui, panel, bank, "face", &mut cs.creator);
}

fn body(
    ui: &mut Ui,
    panel: &mut Panel,
    bank: &Arc<Bank>,
    state: &mut EditorState,
    cs: &mut CharacterState,
) {
    if panel.search.is_empty() {
        random(ui, panel, "body", state, cs);
        ui.separator();
    }
    sliders(ui, panel, bank, "body", &mut cs.creator);
}

/// The finished characters of the bank.
fn presets(
    ui: &mut Ui,
    panel: &mut Panel,
    bank: &Arc<Bank>,
    state: &mut EditorState,
    cs: &mut CharacterState,
) {
    if bank.presets.is_empty() {
        return;
    }
    // The groups come in the order of the bank. The first one is open.
    let mut names: Vec<&str> = Vec::new();
    for preset in &bank.presets {
        if !names.contains(&preset.group.as_str()) {
            names.push(&preset.group);
        }
    }
    for (at, name) in names.into_iter().enumerate() {
        let title = if name.is_empty() { "Characters" } else { name };
        group(ui, title, at == 0, false, None, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                for preset in bank.presets.iter().filter(|preset| preset.group == name) {
                    let picture = cs.creator.preset_picture(&mut panel.tiles, &preset.id);
                    let on = tile(ui, vec2(84.0, 84.0), picture, &preset.label, false);
                    if on.clicked() {
                        run(state, cs, &["preset", &preset.id]);
                    }
                }
            });
        });
    }
}

/// Mixes complete faces, for the whole head or for one region of it.
fn mix(ui: &mut Ui, panel: &mut Panel, bank: &Arc<Bank>, creator: &mut Creator) {
    if bank.shapes.is_empty() {
        return;
    }
    let person = creator.person();
    let changed = !person.shapes.is_empty() || !person.regions.is_empty();
    let header = group(ui, "Mix faces", true, changed, None, |ui| {
        let regions = creator.regions();
        if !regions.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                ui.selectable_value(&mut panel.region, None, "Whole face");
                for &region in regions {
                    let own = creator.person().regions.contains_key(region);
                    let tab = ui.selectable_value(&mut panel.region, Some(region), capital(region));
                    if own {
                        let dot = tab.rect.right_top() + egui::vec2(-4.0, 5.0);
                        ui.painter().circle_filled(dot, 2.5, theme::INK_BRIGHT);
                        tab.on_hover_text("This region has faces of its own.");
                    }
                }
            });
        }
        let region = panel.region.filter(|region| regions.contains(region));
        if let Some(region) = region
            && !creator.person().regions.contains_key(region)
        {
            ui.label("This region follows the whole face.");
            if ui.button("Mix it by itself").clicked() {
                let whole = creator.person().shapes.clone();
                creator.person_mut().regions.insert(region.into(), whole);
            }
            return;
        }
        let faces = match region {
            Some(region) => &creator.person().regions[region],
            None => &creator.person().shapes,
        };
        let mut next = faces.clone();
        let mut out = None;
        for (id, weight) in &mut next {
            let label = bank.shape(id).map_or(id.as_str(), |shape| &shape.label);
            ui.horizontal(|ui| {
                if ui
                    .small_button("×")
                    .on_hover_text("Takes this face out.")
                    .clicked()
                {
                    out = Some(id.clone());
                }
                Row::new(label, (0.0, 1.0), 0.0).show(ui, weight);
            });
        }
        if let Some(id) = out {
            next.remove(&id);
        }
        if next.len() < MOST_FACES {
            ui.menu_button("Add a face", |ui| {
                egui::ScrollArea::vertical()
                    .max_height(360.0)
                    .show(ui, |ui| {
                        let mut name = "";
                        for shape in bank.shapes.iter().filter(|s| !next.contains_key(&s.id)) {
                            if shape.group != name {
                                name = &shape.group;
                                ui.label(egui::RichText::new(name).small().strong());
                            }
                            if ui.button(&shape.label).clicked() {
                                let used: f32 = next.values().sum();
                                next.insert(shape.id.clone(), (1.0 - used).clamp(0.25, 1.0));
                                ui.close();
                                break;
                            }
                        }
                    });
            });
        }
        let total: f32 = next.values().sum();
        if total > 1.001 && ui.small_button("Share out to 100%").clicked() {
            next.values_mut().for_each(|x| *x /= total);
        }
        let person = creator.person_mut();
        let faces = match region {
            Some(region) => person.regions.entry(region.into()).or_default(),
            None => &mut person.shapes,
        };
        if *faces != next {
            *faces = next;
        }
        if let Some(region) = region
            && ui.button("Follow the whole face again").clicked()
        {
            person.regions.remove(region);
        }
    });
    if header.reset {
        let person = creator.person_mut();
        person.shapes.clear();
        person.regions.clear();
    }
}

pub(super) fn capital(name: &str) -> String {
    let mut letters = name.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

fn random(
    ui: &mut Ui,
    panel: &mut Panel,
    tab: &str,
    state: &mut EditorState,
    cs: &mut CharacterState,
) {
    ui.horizontal(|ui| {
        let next = panel.next_seed();
        let strength = panel.strength.get_or_insert(1.0);
        let label = if tab == "face" {
            "Random face"
        } else {
            "Random body"
        };
        let mut go = ui.button(label).clicked().then_some(next);
        let mut seed = panel.seed;
        let field = ui.add(
            egui::DragValue::new(&mut seed)
                .range(0..=99_999)
                .update_while_editing(false),
        );
        if field
            .on_hover_text("The same number always gives the same character.")
            .changed()
        {
            go = Some(seed);
        }
        let on = Row {
            label: "Strength",
            hint: "1 is the natural spread of faces.",
            low: 0.0,
            high: 2.0,
            rest: 1.0,
            natural: (0.0, 2.0),
        };
        if on.show_short(ui, strength) {
            go = Some(panel.seed);
        }
        if let Some(seed) = go {
            panel.seed = seed;
            let words = [seed.to_string(), format!("{strength:.2}")];
            run(state, cs, &["random", &words[0], &words[1], tab]);
        }
    });
}

/// The sliders of a tab in their groups, or everything that the search finds.
fn sliders(ui: &mut Ui, panel: &mut Panel, bank: &Bank, tab: &str, creator: &mut Creator) {
    ui.horizontal(|ui| {
        let search = egui::TextEdit::singleline(&mut panel.search)
            .hint_text("Search all sliders")
            .desired_width(170.0);
        ui.add(search);
        if !panel.search.is_empty() && ui.small_button("×").clicked() {
            panel.search.clear();
        }
        let mut beyond = creator.beyond;
        if ui
            .checkbox(&mut beyond, "Beyond natural")
            .on_hover_text(format!(
                "Lets every slider go to {BEYOND} times its natural range."
            ))
            .changed()
        {
            creator.set_beyond(beyond);
        }
    });
    let words: Vec<String> = (panel.search.split_whitespace())
        .map(str::to_lowercase)
        .collect();
    if !words.is_empty() {
        let found: Vec<&Slider> = (bank.sliders.iter())
            .filter(|slider| {
                let text = format!("{} {} {}", slider.label, slider.group, slider.id);
                let text = text.to_lowercase();
                words.iter().all(|word| text.contains(word.as_str()))
            })
            .collect();
        if found.is_empty() {
            ui.label("No slider has these words in its name.");
        }
        let mut last = "";
        for slider in found {
            if slider.group != last {
                ui.add_space(4.0);
                ui.label(egui::RichText::new(&slider.group).strong());
                last = &slider.group;
            }
            slider_row(ui, slider, creator);
        }
        return;
    }
    let mut groups: Vec<&str> = Vec::new();
    for slider in bank.sliders.iter().filter(|slider| slider.tab == tab) {
        if !groups.contains(&slider.group.as_str()) {
            groups.push(&slider.group);
        }
    }
    for name in groups {
        let own: Vec<&Slider> = (bank.sliders.iter())
            .filter(|slider| slider.tab == tab && slider.group == name)
            .collect();
        let values = &creator.person().sliders;
        let changed = own.iter().any(|slider| values.contains_key(&slider.id));
        let mut locked = creator.locked.contains(name);
        let was = locked;
        let header = group(ui, name, true, changed, Some(&mut locked), |ui| {
            for slider in &own {
                slider_row(ui, slider, creator);
            }
        });
        if header.reset {
            for slider in &own {
                creator.person_mut().sliders.remove(&slider.id);
            }
        }
        if locked != was {
            if locked {
                creator.locked.insert(name.to_string());
            } else {
                creator.locked.remove(name);
            }
        }
    }
}

fn slider_row(ui: &mut Ui, slider: &Slider, creator: &mut Creator) {
    let (low, high) = creator.range(slider);
    let row = Row {
        label: &slider.label,
        hint: "",
        low,
        high,
        rest: slider.default,
        natural: (slider.min, slider.max),
    };
    let sliders = &creator.person().sliders;
    let mut value = sliders.get(&slider.id).copied().unwrap_or(slider.default);
    if ui.push_id(&slider.id, |ui| row.show(ui, &mut value)).inner {
        creator
            .person_mut()
            .set_slider(&slider.id, value, slider.default);
    }
}

/// A slider for a material key. The value at rest is the one that the
/// texture's file has.
fn key_row(
    ui: &mut Ui,
    creator: &mut Creator,
    part: &'static str,
    key: &str,
    label: &str,
    range: (f32, f32),
) {
    let rest = match creator.file_key(part, key) {
        Some(KeyValue::Number(x)) => x,
        _ => return,
    };
    let Some(keys) = creator.person_mut().look.keys_mut(part) else {
        return;
    };
    let mut value = match keys.get(key) {
        Some(KeyValue::Number(x)) => *x,
        _ => rest,
    };
    let row = Row::new(label, range, rest);
    if ui.push_id((part, key), |ui| row.show(ui, &mut value)).inner {
        if (value - rest).abs() < 1e-4 {
            keys.remove(key);
        } else {
            keys.insert(key.into(), KeyValue::Number(value));
        }
    }
}

fn skin(ui: &mut Ui, creator: &mut Creator) {
    let own = creator.person();
    let toned = own.look.skin_keys.contains_key("skin_tone") || own.skin.tone != [1.0; 3];
    let header = group(ui, "Skin colour", true, toned, None, |ui| {
        let now = creator.person().skin_color();
        if let Some(color) = colors(ui, &look::SKIN_TONES, now, SKIN_BASE) {
            creator.person_mut().set_skin_color(color);
        }
        let skins = creator.library.skins(creator.gender());
        if !skins.is_empty() {
            let base = &creator.person().skin.base;
            let known = skins.iter().find(|skin| skin.name == *base);
            let text = match known {
                Some(skin) => &skin.label,
                None if base.is_empty() => "Plain skin",
                None => base,
            };
            let mut next = base.clone();
            egui::ComboBox::from_id_salt("creator skin base")
                .selected_text(text)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut next, String::new(), "Plain skin");
                    for skin in &skins {
                        ui.selectable_value(&mut next, skin.name.clone(), &skin.label);
                    }
                });
            if next != *base {
                let skin = skins.iter().find(|skin| skin.name == next);
                creator.person_mut().set_base(skin);
            }
        }
    });
    if header.reset {
        creator.person_mut().set_skin_color(look::SKIN_TONE);
    }
    let mut groups: Vec<&str> = Vec::new();
    for def in &skin::LAYERS {
        if !groups.contains(&def.group) {
            groups.push(def.group);
        }
    }
    for name in groups {
        let own = || skin::LAYERS.iter().filter(move |def| def.group == name);
        let layers = &creator.person().skin.layers;
        let changed = own().any(|def| layers.contains_key(def.id));
        let header = group(ui, name, true, changed, None, |ui| {
            for def in own() {
                layer_row(ui, def, creator);
            }
        });
        if header.reset {
            for def in own() {
                creator.person_mut().skin.layers.remove(def.id);
            }
        }
    }
    let surface: [(&str, &str, (f32, f32)); 6] = [
        ("skin_oil_strength", "Shine", (0.0, 1.0)),
        ("skin_oil_roughness", "Shine softness", (0.1, 0.6)),
        ("skin_micro_strength", "Fine grain", (0.0, 0.3)),
        ("skin_sss", "Light in the skin", (0.0, 1.0)),
        ("skin_sheen", "Soft edge light", (0.0, 1.0)),
        ("wrinkles", "Folds of a moving face", (0.0, 1.5)),
    ];
    let keys = &creator.person().look.skin_keys;
    let mut pores = creator.person().skin.pores;
    let changed = pores != 1.0 || surface.iter().any(|(key, _, _)| keys.contains_key(*key));
    let header = group(ui, "Surface", false, changed, None, |ui| {
        if Row::new("Pores and fine lines", (0.0, 1.5), 1.0).show(ui, &mut pores) {
            creator.person_mut().skin.pores = pores;
        }
        for (key, label, range) in surface {
            key_row(ui, creator, "skin", key, label, range);
        }
    });
    if header.reset {
        creator.person_mut().skin.pores = 1.0;
        for (key, _, _) in surface {
            creator.person_mut().look.skin_keys.remove(key);
        }
    }
}

fn layer_row(ui: &mut Ui, def: &'static skin::LayerDef, creator: &mut Creator) {
    let layer = creator.person().skin.layers.get(def.id).copied();
    let most = if creator.beyond { BEYOND } else { 1.0 };
    let mut row = Row::new(def.label, (0.0, most), 0.0);
    row.natural = (0.0, 1.0);
    let mut amount = layer.map_or(0.0, |layer| layer.amount(def));
    let layers = |creator: &mut Creator, set: &dyn Fn(&mut Layer)| {
        let layers = &mut creator.person_mut().skin.layers;
        let layer = layers.entry(def.id.into()).or_insert(Layer::Amount(0.0));
        set(layer);
    };
    ui.push_id(def.id, |ui| {
        if row.show(ui, &mut amount) {
            if amount < 1e-3 {
                creator.person_mut().skin.layers.remove(def.id);
            } else {
                layers(creator, &|layer| layer.set_amount(amount));
            }
        }
        if def.height.is_none()
            && let Some(layer) = layer
        {
            ui.horizontal(|ui| {
                ui.add_space(142.0);
                let names = look::layer_swatches(def.id);
                if let Some(color) = colors(ui, names, layer.color(def), [1.0; 3]) {
                    layers(creator, &|layer| layer.set_color(color));
                }
            });
        }
    });
}

/// The colour of hair, brows or lashes as it is now.
fn hair_color(creator: &Creator, part: &'static str) -> [f32; 3] {
    let key = |key: &str| {
        let own = creator.person().look.keys(part)?.get(key).copied();
        match own.or_else(|| creator.file_key(part, key))? {
            KeyValue::Color(c) => Some(c),
            KeyValue::Number(_) => None,
        }
    };
    let tint = key("hair_tint").unwrap_or([1.0; 3]);
    match key("hair_color") {
        Some(color) => [0, 1, 2].map(|i| color[i] * tint[i]),
        // The hair pictures are light grey, so the tint shows the colour.
        None => tint.map(|x| x * 0.7),
    }
}

fn hair_colors(ui: &mut Ui, creator: &mut Creator, part: &'static str) {
    let now = hair_color(creator, part);
    if let Some(color) = colors(ui, &look::HAIR_COLORS, now, [1.0; 3]) {
        creator.person_mut().set_hair_color(part, color);
    }
}

fn hair(ui: &mut Ui, panel: &mut Panel, creator: &mut Creator) {
    let worn = creator.person().look.hair.clone();
    let header = group(ui, "Hair style", true, !worn.is_empty(), None, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            let picture = creator.style_picture(&mut panel.tiles, StyleKind::Hair, "");
            if tile(ui, vec2(84.0, 84.0), picture, "No hair", worn.is_empty()).clicked() {
                creator.person_mut().set_hair("");
            }
        });
        for (title, styles) in creator.hair_choices() {
            ui.weak(title);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                for (id, label) in styles {
                    let picture = creator.style_picture(&mut panel.tiles, StyleKind::Hair, &id);
                    if tile(ui, vec2(84.0, 84.0), picture, &label, worn == id).clicked() {
                        creator.person_mut().set_hair(&id);
                    }
                }
            });
        }
    });
    if header.reset {
        creator.person_mut().set_hair("");
    }
    if !worn.is_empty() {
        strand_keys(ui, creator, "hair", "Hair colour");
    }
    beard(ui, panel, creator);
    for (part, title) in [("brow", "Brows"), ("lash", "Lashes")] {
        let names = creator.library.pictures(part);
        let plain = file::Look::plain(creator.gender());
        let look = &creator.person().look;
        let (now, rest) = match part {
            "brow" => (&look.brow, &plain.brow),
            _ => (&look.lash, &plain.lash),
        };
        let changed = now != rest || look.keys(part) != plain.keys(part);
        let now = now.clone();
        let header = group(ui, title, true, changed, None, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                for name in &names {
                    let label = short_name(part, name);
                    let picture = creator.library.picture(name).and_then(|path| {
                        panel.tiles.get(name, || {
                            let whole = if part == "brow" {
                                ([0.08, 0.25], [0.98, 0.75])
                            } else {
                                ([0.0, 0.1], [1.0, 0.52])
                            };
                            tiles::of_file(path, whole, [168, 84], [205, 164, 143])
                        })
                    });
                    let on = tile(ui, vec2(84.0, 42.0), picture, &label, now == *name);
                    if on.clicked() {
                        let look = &mut creator.person_mut().look;
                        match part {
                            "brow" => look.brow.clone_from(name),
                            _ => look.lash.clone_from(name),
                        }
                    }
                }
            });
            hair_colors(ui, creator, part);
        });
        if header.reset {
            let look = &mut creator.person_mut().look;
            if part == "brow" {
                (look.brow, look.brow_keys) = (plain.brow, plain.brow_keys);
            } else {
                (look.lash, look.lash_keys) = (plain.lash, plain.lash_keys);
            }
        }
    }
}

/// The colour and the shine of the hair or the beard.
fn strand_keys(ui: &mut Ui, creator: &mut Creator, part: &'static str, title: &str) {
    let keys = |creator: &Creator| creator.person().look.keys(part).cloned();
    let changed = keys(creator).is_some_and(|keys| !keys.is_empty());
    let header = group(ui, title, true, changed, None, |ui| {
        hair_colors(ui, creator, part);
        for (key, label, range) in [
            ("hair_shine", "Shine", (0.0, 1.0)),
            ("hair_rough", "Roughness", (0.1, 1.0)),
            ("hair_root", "Dark roots", (0.0, 1.0)),
            ("hair_vary", "Mixed strands", (0.0, 1.0)),
        ] {
            key_row(ui, creator, part, key, label, range);
        }
    });
    if header.reset
        && let Some(keys) = creator.person_mut().look.keys_mut(part)
    {
        keys.clear();
    }
}

fn beard(ui: &mut Ui, panel: &mut Panel, creator: &mut Creator) {
    let beards: Vec<(String, String)> = (creator.styles.iter())
        .filter(|style| style.kind == StyleKind::Beard)
        .map(|style| (style.id.clone(), style.label.clone()))
        .collect();
    if beards.is_empty() {
        return;
    }
    let worn = creator.person().look.beard.clone();
    let shaved = (String::new(), "No beard".to_string());
    let header = group(ui, "Beard", true, !worn.is_empty(), None, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            for (id, label) in std::iter::once(&shaved).chain(&beards) {
                let picture = creator.style_picture(&mut panel.tiles, StyleKind::Beard, id);
                if tile(ui, vec2(84.0, 84.0), picture, label, worn == *id).clicked() {
                    creator.person_mut().set_beard(id);
                }
            }
        });
    });
    if header.reset {
        creator.person_mut().set_beard("");
    }
    if !worn.is_empty() {
        strand_keys(ui, creator, "beard", "Beard colour");
    }
}

/// `eye_dark_brown_color` as `Dark brown`.
fn short_name(kind: &str, name: &str) -> String {
    let name = name.strip_prefix(kind).unwrap_or(name);
    let name = name.trim_start_matches('_').trim_end_matches("_color");
    capital(&name.replace('_', " "))
}

fn style(ui: &mut Ui, panel: &mut Panel, creator: &mut Creator) {
    let plain = file::Look::plain(creator.gender());
    let look = &creator.person().look;
    let changed = look.eye != plain.eye || !look.eye_keys.is_empty();
    let header = group(ui, "Eyes", true, changed, None, |ui| {
        let now = creator.person().look.eye.clone();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            for name in creator.library.pictures("eye") {
                let picture = creator.library.picture(&name).and_then(|path| {
                    let iris = ([0.33, 0.33], [0.67, 0.67]);
                    (panel.tiles).get(&name, || tiles::of_file(path, iris, [140, 140], [0; 3]))
                });
                let label = short_name("eye", &name);
                if tile(ui, vec2(70.0, 70.0), picture, &label, now == name).clicked() {
                    creator.person_mut().look.eye = name;
                }
            }
        });
        ui.label("Tint");
        let now = match creator.person().look.eye_keys.get("eye_tint") {
            Some(KeyValue::Color(c)) => *c,
            _ => [1.0; 3],
        };
        if let Some(tint) = colors(ui, &[], now, [1.0; 3]) {
            let keys = &mut creator.person_mut().look.eye_keys;
            keys.insert("eye_tint".into(), KeyValue::Color(tint));
        }
        key_row(ui, creator, "eye", "eye_pupil", "Pupil size", (0.2, 0.6));
    });
    if header.reset {
        let look = &mut creator.person_mut().look;
        look.eye = plain.eye;
        look.eye_keys.clear();
    }
}

/// The groups of the expression tab, and how the names of their controls
/// start.
const MOVES: [(&str, &[&str]); 6] = [
    ("Brows", &["brow_", "inner_brow", "outer_brow"]),
    ("Eyelids and eyes", &["eyes_", "lid_", "upper_lid"]),
    ("Cheeks and nose", &["cheek_", "nose_"]),
    ("Jaw and chin", &["jaw_", "chin_"]),
    (
        "Lips",
        &[
            "lip_",
            "lips_",
            "lower_lip",
            "upper_lip",
            "mouth_",
            "dimpler",
        ],
    ),
    ("Tongue", &["tongue_"]),
];

fn expression(ui: &mut Ui, panel: &mut Panel, state: &mut EditorState, cs: &mut CharacterState) {
    let Some(face) = cs.creator.face_file() else {
        ui.label("This head has no face file, so it has no expressions.");
        return;
    };
    let mut orders: Vec<String> = Vec::new();
    let shown = cs.face.emotion();
    let some = shown.is_some() || cs.face.controls().next().is_some();
    let header = group(ui, "Expressions", true, some, None, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
            for emotion in Emotion::ALL {
                let on = shown.is_some_and(|(now, _)| now == emotion);
                if ui.selectable_label(on, capital(emotion.name())).clicked() {
                    let amount = if on { 0.0 } else { 1.0 };
                    orders.push(format!("emotion {} {amount}", emotion.name()));
                }
            }
        });
        if let Some((emotion, mut amount)) = shown
            && Row::new("Strength", (0.0, 1.0), 1.0).show(ui, &mut amount)
        {
            orders.push(format!("emotion {} {amount:.3}", emotion.name()));
        }
        let mut awake = cs.face.awake();
        if ui.checkbox(&mut awake, "Blink and look around").changed() {
            orders.push(format!("life {}", if awake { "on" } else { "off" }));
        }
    });
    if header.reset {
        panel.shape = None;
        orders.push("clear".into());
    }
    group(ui, "Speech", true, cs.speech.is_some(), None, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
            for (at, name) in LIP_NAMES.iter().enumerate() {
                let on = panel.shape == Some(at);
                if ui.selectable_label(on, *name).clicked() {
                    let which = if on { "off".into() } else { at.to_string() };
                    let answer = command(&["viseme", &which], state, cs);
                    if !answer.starts_with("ok") {
                        state.say(answer);
                    }
                    panel.shape = (!on).then_some(at);
                }
            }
        });
        ui.horizontal(|ui| {
            let field = egui::TextEdit::singleline(&mut cs.talk_input)
                .hint_text("name of a voice line")
                .desired_width(170.0);
            ui.add(field)
                .on_hover_text("The name of a .lip file and its sound, such as nbasaa03017_");
            let line = cs.talk_input.trim().to_string();
            if ui
                .add_enabled(!line.is_empty(), egui::Button::new("Speak"))
                .clicked()
            {
                (state.pending_commands).push(format!("talk {line}"));
            }
            if cs.speech.is_some() && ui.button("Stop").clicked() {
                cs.speech = None;
            }
        });
        if let Some(speech) = &mut cs.speech {
            let end = speech.lip.length.max(0.01);
            let row = Row::new("Seconds", (0.0, end), 0.0);
            let mut time = speech.time;
            ui.horizontal(|ui| {
                let label = if speech.playing { "Pause" } else { "Play" };
                if ui.button(label).clicked() {
                    speech.playing = !speech.playing;
                }
                if row.show(ui, &mut time) {
                    (speech.time, speech.playing) = (time, false);
                }
            });
        }
    });
    ui.checkbox(&mut panel.one_side, "Move each side of the face by itself");
    let rows = control_rows(&face, panel.one_side);
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    for (title, starts) in MOVES {
        let own: Vec<&(String, Vec<String>)> = (rows.iter())
            .filter(|(name, _)| starts.iter().any(|start| name.starts_with(start)))
            .filter(|(name, _)| seen.insert(name))
            .collect();
        if own.is_empty() {
            continue;
        }
        let changed = (own.iter())
            .flat_map(|(_, controls)| controls)
            .any(|control| cs.face.control(control) > 0.0);
        let header = group(ui, title, title == "Brows", changed, None, |ui| {
            for (name, controls) in &own {
                let mut amount = cs.face.control(&controls[0]);
                let label = capital(&name.replace('_', " "));
                let row = Row::new(&label, (0.0, 1.0), 0.0);
                if ui.push_id(name, |ui| row.show(ui, &mut amount)).inner {
                    orders.extend((controls.iter()).map(|c| format!("control {c} {amount:.3}")));
                }
            }
        });
        if header.reset {
            let controls = own.iter().flat_map(|(_, controls)| controls);
            orders.extend(controls.map(|c| format!("control {c} 0")));
        }
    }
    for order in orders {
        let words: Vec<&str> = order.split(' ').collect();
        let answer = crate::face_cmd::order(&words, cs, Some(&face));
        if !answer.starts_with("ok") {
            state.say(answer);
        }
    }
}

/// The controls of a face, each with a name to show. The two sides of a
/// movement are one row, unless `one_side` is set.
fn control_rows(face: &FaceFile, one_side: bool) -> Vec<(String, Vec<String>)> {
    let mut rows: Vec<(String, Vec<String>)> = Vec::new();
    for control in &face.controls {
        // `lip_suck_lb` is the left side of the lower lip.
        let sides = [
            ("_l", "_r", ""),
            ("_lb", "_rb", "_lower"),
            ("_lt", "_rt", "_upper"),
        ];
        let pair = sides.iter().find_map(|(left, right, end)| {
            let start = (control.strip_suffix(left)).or_else(|| control.strip_suffix(right))?;
            Some(format!("{start}{end}"))
        });
        match pair.filter(|_| !one_side) {
            Some(name) => match rows.iter_mut().find(|(known, _)| *known == name) {
                Some((_, controls)) => controls.push(control.clone()),
                None => rows.push((name, vec![control.clone()])),
            },
            None => {
                let ends = [
                    ("_l", "_left"),
                    ("_r", "_right"),
                    ("_lb", "_lower_left"),
                    ("_rb", "_lower_right"),
                    ("_lt", "_upper_left"),
                    ("_rt", "_upper_right"),
                    ("_b", "_lower"),
                    ("_t", "_upper"),
                ];
                let name = (ends.iter())
                    .find_map(|(end, words)| Some(control.strip_suffix(end)?.to_string() + words))
                    .unwrap_or_else(|| control.clone());
                rows.push((name, vec![control.clone()]));
            }
        }
    }
    rows
}

impl Creator {
    /// The hair styles that can be chosen, under a title for the gender they
    /// were made for. Some have a mesh, and the others are only painted on the
    /// scalp. The character's own gender comes first.
    fn hair_choices(&self) -> Vec<(&'static str, Vec<(String, String)>)> {
        let mut groups = [
            (Gender::Female, "Made for women", Vec::new()),
            (Gender::Male, "Made for men", Vec::new()),
        ];
        groups.sort_by_key(|(gender, ..)| *gender != self.gender);
        let mut put = |of: Gender, id: String, label: String| {
            if let Some((.., styles)) = groups.iter_mut().find(|(gender, ..)| *gender == of) {
                styles.push((id, label));
            }
        };
        for style in self.styles.iter().filter(|s| s.kind == StyleKind::Hair) {
            let of = if style.gender == Gender::Female.label() {
                Gender::Female
            } else {
                Gender::Male
            };
            put(of, style.id.clone(), style.label.clone());
        }
        // The painted styles have no file of their own that says whom they
        // were made for. The names of the ones for women say it.
        for id in self.library.painted_hair() {
            if self.styles.iter().any(|style| style.id == id) {
                continue;
            }
            let (of, name) = match id.strip_suffix("_female") {
                Some(name) => (Gender::Female, name),
                None => (Gender::Male, id.as_str()),
            };
            let label = capital(&name.replace('_', " "));
            put(of, id, label);
        }
        (groups.into_iter())
            .filter(|(.., styles)| !styles.is_empty())
            .map(|(_, title, styles)| (title, styles))
            .collect()
    }
}
