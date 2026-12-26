//! The "Clothes" tab of the creator's panel: full sets, outfits by their
//! layer, hats, equipment, and the colours of what is worn.

use bevy_egui::egui;
use character_gen::wardrobe::{Layer, OutfitInfo, Tint};
use egui::Ui;

use super::clothes::SLOTS;
use super::commands::command;
use super::look::{self, Swatch};
use super::panel::Panel;
use super::widgets::{colors, group, paint};
use super::{Creator, file};
use crate::character::CharacterState;
use crate::state::EditorState;
use crate::theme;

/// The groups of the tab, in the order in which people dress. Each has an
/// outfit's kind and a title.
const KINDS: [(Kind, &str); 5] = [
    (Kind::Lower, "Lower body"),
    (Kind::Upper, "Upper body"),
    (Kind::Whole, "Whole body"),
    (Kind::Shoes, "Shoes"),
    (Kind::Outer, "Outer layer"),
];

/// Where an outfit stands in the tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Under,
    Lower,
    Upper,
    Whole,
    Shoes,
    Outer,
}

fn kind(info: &OutfitInfo) -> Kind {
    match (info.layer, info.place.as_str()) {
        (Layer::Skin | Layer::Under, _) => Kind::Under,
        (_, "feet") => Kind::Shoes,
        (Layer::Outer | Layer::Belt, _) => Kind::Outer,
        (_, "legs") => Kind::Lower,
        (_, "torso") => Kind::Upper,
        _ => Kind::Whole,
    }
}

/// The objects that the panel offers for the slots. Every one of them is in
/// both games. The command `character equip` takes any other model too.
pub(crate) const EQUIPMENT: [(&str, &str); 8] = [
    ("w_lghtsbr_001", "Lightsaber"),
    ("w_shortsbr_001", "Short lightsaber"),
    ("w_dblsbr_001", "Double-bladed lightsaber"),
    ("w_blstrpstl_001", "Blaster pistol"),
    ("w_hvyblstr_001", "Heavy blaster"),
    ("w_blstrcrbn_001", "Blaster carbine"),
    ("w_blstrrfl_001", "Blaster rifle"),
    ("w_vbroswrd_001", "Vibrosword"),
];

pub(super) fn clothes(
    ui: &mut Ui,
    panel: &mut Panel,
    state: &mut EditorState,
    cs: &mut CharacterState,
) {
    let mut run = |cs: &mut CharacterState, words: &[&str]| {
        let answer = command(words, state, cs);
        let text = answer.strip_prefix("ok: ").unwrap_or(&answer);
        state.say(text);
    };
    ui.horizontal(|ui| {
        let hint = "Chooses clothes, a hat and colours by chance.";
        if ui.button("Random outfit").on_hover_text(hint).clicked() {
            let seed = panel.next_seed();
            run(cs, &["outfit", "random", &seed.to_string()]);
        }
        let dressed = cs.creator.person().outfit.is_some();
        let undress = ui.add_enabled(dressed, egui::Button::new("Take everything off"));
        if undress.clicked() {
            run(cs, &["outfit", "none"]);
        }
    });
    let sets: Vec<(String, String)> = (cs.creator.sets())
        .map(|set| (set.name.clone(), set.label.clone()))
        .collect();
    if !sets.is_empty() {
        group(ui, "Full outfits", true, false, None, |ui| {
            ui.horizontal_wrapped(|ui| {
                for (name, label) in &sets {
                    if ui.button(label).clicked() {
                        run(cs, &["outfit", name]);
                    }
                }
            });
        });
    }
    underwear(ui, &mut cs.creator);
    let worn = cs
        .creator
        .person()
        .outfit
        .clone()
        .unwrap_or_else(file::Outfit::default)
        .worn();
    for (of, title) in KINDS {
        let on = (cs.creator.outfits()).any(|info| kind(info) == of && worn.contains(&info.name));
        let header = group(ui, title, true, on, None, |ui| {
            choices(ui, &mut cs.creator, of, &worn);
        });
        if header.reset {
            take_off(&mut cs.creator, of);
        }
    }
    hats(ui, &mut cs.creator);
    equipment(ui, cs, &mut run);
}

fn take_off(creator: &mut Creator, of: Kind) {
    let names: Vec<String> = (creator.outfits())
        .filter(|info| kind(info) == of)
        .map(|info| info.name.clone())
        .collect();
    for name in names {
        creator.take_off(&name);
    }
}

/// The outfits of one kind as buttons, and the colours of the worn one.
fn choices(ui: &mut Ui, creator: &mut Creator, of: Kind, worn: &[String]) {
    let found: Vec<OutfitInfo> = (creator.outfits())
        .filter(|info| kind(info) == of)
        .cloned()
        .collect();
    if found.is_empty() {
        if of != Kind::Under {
            ui.weak("This mod has no clothes of this kind.");
        }
        return;
    }
    ui.horizontal_wrapped(|ui| {
        for info in &found {
            let on = worn.contains(&info.name);
            let button = ui
                .selectable_label(on, &info.label)
                .on_hover_text(about(info));
            if button.clicked() {
                if on {
                    creator.take_off(&info.name);
                } else {
                    creator.put_on(&info.name);
                }
            }
        }
    });
    for info in found.iter().filter(|info| worn.contains(&info.name)) {
        tints(ui, creator, &info.name, &info.tints);
    }
}

/// Who made an outfit, and under which licence.
fn about(info: &OutfitInfo) -> String {
    let maker = if info.author.is_empty() {
        String::new()
    } else {
        format!("Made by {}. ", info.author)
    };
    if info.licence.is_empty() {
        maker
    } else {
        format!("{maker}Licence: {}.", info.licence)
    }
}

/// One row of colours for each part of an outfit or a hat.
fn tints(ui: &mut Ui, creator: &mut Creator, thing: &str, parts: &[Tint]) {
    for part in parts {
        let now =
            (creator.person().outfit.as_ref()).and_then(|outfit| outfit.tint(thing, &part.name));
        let mut new = None;
        ui.horizontal(|ui| {
            ui.label(super::panel::capital(&part.name));
            let own = egui::Button::new("Own colour").small();
            let own = ui.add_enabled(now.is_some(), own);
            if own.on_hover_text("Takes the colour off again").clicked() {
                new = Some(None);
            }
        });
        let shown = now.unwrap_or(part.color);
        if let Some(color) = colors(ui, &look::CLOTH_COLORS, shown, [1.0; 3]) {
            new = Some(Some(color));
        }
        if let Some(color) = new {
            let mut outfit = creator
                .person()
                .outfit
                .clone()
                .unwrap_or_else(file::Outfit::default);
            outfit.set_tint(thing, &part.name, color);
            creator.person_mut().set_outfit(outfit);
        }
    }
}

fn underwear(ui: &mut Ui, creator: &mut Creator) {
    let plain = file::Look::plain(creator.gender());
    let worn = creator
        .person()
        .outfit
        .clone()
        .unwrap_or_else(file::Outfit::default)
        .worn();
    let over =
        (creator.outfits()).any(|info| kind(info) == Kind::Under && worn.contains(&info.name));
    let look = &creator.person().look;
    let changed = over || look.underwear != plain.underwear || look.fit != plain.fit;
    let header = group(ui, "Underwear", true, changed, None, |ui| {
        ui.horizontal(|ui| {
            for (id, label, color) in look::UNDERWEAR {
                let swatch = Swatch {
                    id,
                    label,
                    value: color.map(|x| f32::from(x) / 255.0),
                };
                let now = creator.person().look.underwear == id;
                let button = egui::Button::new(swatch.label)
                    .fill(paint(swatch.value))
                    .stroke(egui::Stroke::new(
                        if now { 2.0 } else { 1.0 },
                        if now { theme::INK_BRIGHT } else { theme::LINE },
                    ));
                if ui.add(button).clicked() {
                    creator.person_mut().look.underwear = id.into();
                }
            }
        });
        if creator.gender().is_female() {
            fit(ui, creator);
        }
        choices(ui, creator, Kind::Under, &worn);
    });
    if header.reset {
        creator.person_mut().look.underwear = plain.underwear;
        creator.person_mut().look.fit = plain.fit;
        take_off(creator, Kind::Under);
    }
}

/// How the top holds the chest. Clothes that cover the chest choose it.
fn fit(ui: &mut Ui, creator: &mut Creator) {
    let set = creator.set_fit().map(str::to_string);
    ui.horizontal(|ui| {
        ui.label("Fit of the top");
        for (fit, label) in [
            ("natural", "Loose"),
            ("supported", "Firm"),
            ("compressed", "Tight"),
        ] {
            let own = &creator.person().look.fit;
            let now = set.as_ref().unwrap_or(own) == fit;
            let button = ui.add_enabled(set.is_none(), egui::Button::selectable(now, label));
            if button.clicked() {
                creator.person_mut().look.fit = fit.into();
            }
        }
    });
    if set.is_some() {
        ui.weak("The clothes hold the chest. Take them off to choose another fit.");
    }
}

fn hats(ui: &mut Ui, creator: &mut Creator) {
    let now = creator
        .person()
        .outfit
        .clone()
        .unwrap_or_else(file::Outfit::default)
        .hat;
    let header = group(ui, "Hat", true, !now.is_empty(), None, |ui| {
        let hats: Vec<_> = creator.hats().cloned().collect();
        if hats.is_empty() {
            ui.weak("This mod has no hats.");
        }
        ui.horizontal_wrapped(|ui| {
            for hat in &hats {
                let on = now == hat.name;
                if ui.selectable_label(on, &hat.label).clicked() {
                    let mut outfit = creator
                        .person()
                        .outfit
                        .clone()
                        .unwrap_or_else(file::Outfit::default);
                    outfit.hat = if on { String::new() } else { hat.name.clone() };
                    creator.person_mut().set_outfit(outfit);
                }
            }
        });
        for hat in hats.iter().filter(|hat| hat.name == now) {
            tints(ui, creator, &hat.name, &hat.tints);
        }
    });
    if header.reset {
        creator.take_off(&now);
    }
}

fn equipment(
    ui: &mut Ui,
    cs: &mut CharacterState,
    run: &mut impl FnMut(&mut CharacterState, &[&str]),
) {
    let held = cs
        .creator
        .person()
        .outfit
        .clone()
        .unwrap_or_else(file::Outfit::default)
        .equipment;
    let header = group(ui, "Equipment", true, !held.is_empty(), None, |ui| {
        for (slot, label) in SLOTS {
            let now = held.get(slot).map_or("", String::as_str);
            let known = EQUIPMENT.iter().find(|(name, _)| *name == now);
            let shown = match known {
                Some((_, label)) => label,
                None if now.is_empty() => "Nothing",
                None => now,
            };
            ui.horizontal(|ui| {
                ui.add_sized(
                    [150.0, 20.0],
                    egui::Label::new(label).halign(egui::Align::Min),
                );
                egui::ComboBox::from_id_salt(("equipment", slot))
                    .selected_text(shown)
                    .show_ui(ui, |ui| {
                        if ui.selectable_label(now.is_empty(), "Nothing").clicked() {
                            run(cs, &["equip", slot, "none"]);
                        }
                        for (name, label) in EQUIPMENT {
                            if ui.selectable_label(now == name, label).clicked() {
                                run(cs, &["equip", slot, name]);
                            }
                        }
                    });
            });
        }
    });
    if header.reset {
        let mut outfit = cs
            .creator
            .person()
            .outfit
            .clone()
            .unwrap_or_else(file::Outfit::default);
        outfit.equipment.clear();
        cs.creator.person_mut().set_outfit(outfit);
    }
}
