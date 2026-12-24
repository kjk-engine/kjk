//! The creator's text commands. The panel's buttons and an agent's lines
//! (`inbox.txt`) run the same code. Each answer starts with `ok` when the
//! command worked.

use super::check::Check;
use super::clothes::SLOTS;
use super::file::{self, Gender, KeyValue, Person};
use super::hair::StyleKind;
use super::skin::{self, Layer, Recipe};
use super::{Creator, bake, look, random};
use crate::character::{CharacterState, MannequinPreset, show_mannequin};
use crate::state::EditorState;

/// What the creator answers to, and how each command is written.
const COMMANDS: [(&str, &str); 44] = [
    ("sliders", "sliders [face|body]"),
    ("slider", "slider <id> [value]"),
    ("beyond", "beyond <on|off>"),
    ("reset", "reset <all|shape|look|skin|face|body|group name>"),
    ("shape", "shape <face> <weight>"),
    (
        "region",
        "region <region> <face> <weight>, or region <region> reset",
    ),
    ("preset", "preset <id>"),
    ("random", "random <number> [strength] [face|body]"),
    ("lock", "lock <group name> <on|off>"),
    ("hair", "hair <style|none>"),
    ("beard", "beard <style|none>"),
    ("eye", "eye <picture>"),
    ("brow", "brow <picture>"),
    ("lash", "lash <picture>"),
    ("underwear", "underwear <charcoal|navy|burgundy|olive|sand>"),
    ("fit", "fit <supported|natural|compressed>"),
    (
        "color",
        "color <hair|beard|brow|lash|eye|skin|layer name> <name, or three numbers>",
    ),
    (
        "key",
        "key <eye|brow|lash|hair|beard|skin> <key> <numbers|reset>",
    ),
    ("tone", "tone <red> <green> <blue>"),
    ("pores", "pores <0 to 1.5>"),
    ("layer", "layer <name> <amount|off> [red green blue]"),
    ("base", "base <finished skin|plain>"),
    ("undo", "undo"),
    ("redo", "redo"),
    ("new", "new"),
    ("gender", "gender <female|male>"),
    ("save", "save <id> [name]"),
    ("load", "load <id or file>"),
    ("list", "list"),
    ("looks", "looks"),
    (
        "bake",
        "bake <id> [folder] [body=<name>] [head=<name>] [tex=<name>]",
    ),
    ("viseme", "viseme <0 to 15|off>"),
    ("camera", "camera <face|eyes|mouth|profile|bust|full>"),
    ("times", "times"),
    ("clothes", "clothes, or clothes check"),
    ("wear", "wear <clothes>"),
    ("undress", "undress [clothes or hat]"),
    ("hat", "hat <hat|none>"),
    ("equip", "equip <slot> <model|none>"),
    (
        "tint",
        "tint <clothes or hat> <part> <colour name, three numbers, or reset>",
    ),
    (
        "outfit",
        "outfit <full outfit|none>, or outfit random <number>",
    ),
    (
        "soft",
        "soft <off|subtle|natural|expressive|0 to 1.5|status|freeze|live>",
    ),
    (
        "cloth",
        "cloth <on|off|live|freeze|step <seconds>|reset|guide <on|off>|status>",
    ),
    (
        "panel",
        "panel <face|body|skin|hair|style|clothes|expression>",
    ),
];

/// Whether the words after `character` belong to the creator.
pub(crate) fn is_command(words: &[&str]) -> bool {
    words
        .first()
        .is_some_and(|word| COMMANDS.iter().any(|(name, _)| name == word))
}

/// Whether the creator can run the words after `character` before the
/// commands that already wait in Studio's queue. `viseme` and `camera` change
/// the same things as the queued commands `face` and `camera`, so they must
/// stay behind them. The same is true for `cloth`, because the queued command
/// `clip` changes the pose. The commands behind `cloth step` and
/// `cloth reset` have to wait until the cloth has moved, so these two always
/// go through the queue.
pub(crate) fn runs_at_once(words: &[&str], state: &EditorState) -> bool {
    match words {
        ["cloth", "step" | "reset", ..] => false,
        ["viseme" | "camera" | "cloth", ..] => state.pending_char_commands.is_empty(),
        _ => is_command(words),
    }
}

/// Runs the words after `character` and says what happened.
pub(crate) fn command(words: &[&str], state: &mut EditorState, cs: &mut CharacterState) -> String {
    let done = match words {
        ["gender", which] => MannequinPreset::parse(which)
            .map(|preset| show_mannequin(cs, preset))
            .ok_or_else(|| usage("gender")),
        _ if !cs.creator.is_active() => Err(
            "The loaded character has no version 2 slider bank, so the creator cannot change it."
                .into(),
        ),
        ["load", rest @ ..] if !rest.is_empty() => load(&rest.join(" "), cs),
        ["bake", id, names @ ..] => bake::start(id, names, state, cs),
        ["equip", slot, name] => equip(slot, name, state, &mut cs.creator),
        ["soft", how @ ..] if !how.is_empty() => soft(how, cs),
        ["cloth", how @ ..] => cs.creator.cloth_command(how, cs.physics_enabled),
        ["viseme", which] => viseme(which, cs),
        ["camera", name] => super::view::look(name, state, cs),
        _ => run(words, &mut cs.creator),
    };
    match done {
        Ok(text) => format!("ok: {text}"),
        Err(why) => why,
    }
}

pub(super) fn usage(name: &str) -> String {
    let form = COMMANDS.iter().find(|(id, _)| *id == name);
    format!("Write: character {}", form.map_or(name, |(_, form)| form))
}

/// How strongly the chest and the buttocks swing. Studio's older characters
/// have the same setting, so one command serves both.
fn soft(how: &[&str], cs: &mut CharacterState) -> Result<String, String> {
    let words = [&["mpfb", "physics"], how].concat();
    let answer = crate::mpfb::handle_mpfb_command(&words, cs);
    match answer.strip_prefix("ok: ") {
        Some(text) => Ok(text.replace("mpfb physics", "soft")),
        None => Err(usage("soft")),
    }
}

/// Holds the mouth in one of the 16 shapes of a `.lip` file, or lets go of
/// it.
fn viseme(which: &str, cs: &mut CharacterState) -> Result<String, String> {
    let face = cs.creator.face_file().ok_or("this head has no face file")?;
    let shape = match which {
        "off" => None,
        number => {
            let shape = number.parse().ok().and_then(|at: usize| face.viseme(at));
            Some(shape.ok_or_else(|| usage("viseme"))?)
        }
    };
    let set: Vec<String> = cs
        .face
        .controls()
        .map(|(name, _)| name.to_string())
        .collect();
    for (at, control) in face.controls.iter().enumerate() {
        let amount = shape.map_or(0.0, |shape| shape[at].clamp(0.0, 1.0));
        if amount > 0.0 || set.contains(control) {
            let words = ["control", control, &format!("{amount:.3}")];
            crate::face_cmd::order(&words, cs, Some(&face));
        }
    }
    cs.creator.panel.shape = shape.and(which.parse().ok());
    Ok(format!("viseme {which}"))
}

/// Puts the character of a file in the place of the edited one, and shows the
/// body of its gender.
fn load(name: &str, cs: &mut CharacterState) -> Result<String, String> {
    let creator = &mut cs.creator;
    let path = if file::good_id(name) {
        file::path_of(creator.mod_dir().ok_or("no mod folder is open")?, name)
    } else {
        name.into()
    };
    let person = file::load(&path)?;
    let (gender, label) = (person.gender, path.display().to_string());
    let missing = creator.missing_parts(&person);
    let turn = gender != creator.gender();
    creator.set_person(person);
    if turn {
        show_mannequin(
            cs,
            match gender {
                Gender::Female => MannequinPreset::Female,
                Gender::Male => MannequinPreset::Male,
            },
        );
    }
    Ok(if missing.is_empty() {
        format!("loaded {label}")
    } else {
        format!(
            "loaded {label}. The creator does not have {}",
            missing.join(", ")
        )
    })
}

pub(super) fn number(word: &str) -> Result<f32, String> {
    word.parse::<f32>()
        .ok()
        .filter(|x| x.is_finite())
        .ok_or_else(|| format!("\"{word}\" is not a number"))
}

fn color(words: &[&str], names: &[look::Swatch]) -> Result<[f32; 3], String> {
    match words {
        [r, g, b] => Ok([number(r)?, number(g)?, number(b)?]),
        [name] => (names.iter())
            .find(|swatch| swatch.id.eq_ignore_ascii_case(name))
            .map(|swatch| swatch.value)
            .ok_or_else(|| {
                let names: Vec<&str> = names.iter().map(|swatch| swatch.id).collect();
                format!(
                    "\"{name}\" is not a known colour. Write three numbers, or one of: {}",
                    names.join(", ")
                )
            }),
        _ => Err("A colour is a name or three numbers.".into()),
    }
}

pub(super) fn toggled(word: &str) -> Result<bool, String> {
    match word {
        "on" | "1" => Ok(true),
        "off" | "0" => Ok(false),
        _ => Err(format!("Write on or off in place of \"{word}\"")),
    }
}

fn run(words: &[&str], creator: &mut Creator) -> Result<String, String> {
    let bank = creator.bank().cloned().ok_or("no slider bank is loaded")?;
    let first = words.first().copied().unwrap_or("");
    match words {
        ["sliders", tab @ ..] => {
            let person = creator.person();
            let rows: Vec<String> = (bank.sliders.iter())
                .filter(|s| tab.first().is_none_or(|tab| s.tab == *tab))
                .map(|s| {
                    let value = person.sliders.get(&s.id).copied().unwrap_or(s.default);
                    format!("{}={value:.2}", s.id)
                })
                .collect();
            Ok(rows.join(" "))
        }
        ["slider", id, value @ ..] => {
            let slider =
                (bank.slider(id)).ok_or_else(|| format!("There is no slider \"{id}\"."))?;
            if let [value] = value {
                let value = creator.within(slider, number(value)?);
                creator
                    .person_mut()
                    .set_slider(&slider.id, value, slider.default);
            }
            let now = (creator.person().sliders.get(&slider.id)).copied();
            Ok(format!(
                "{} {:.3}",
                slider.id,
                now.unwrap_or(slider.default)
            ))
        }
        ["beyond", on] => {
            creator.set_beyond(toggled(on)?);
            Ok(format!("beyond natural {on}"))
        }
        ["reset", what @ ..] if !what.is_empty() => {
            let what = what.join(" ");
            creator.reset(&what)?;
            Ok(format!("reset {what}"))
        }
        ["shape", id, weight] => {
            let shape = (bank.shape(id)).ok_or_else(|| format!("There is no face \"{id}\"."))?;
            let weight = number(weight)?.clamp(0.0, 1.5);
            set_weight(&mut creator.person_mut().shapes, &shape.id, weight)?;
            Ok(format!("face {} {weight:.2}", shape.id))
        }
        ["region", region, "reset"] => {
            creator.person_mut().regions.remove(*region);
            Ok(format!("region {region} follows the whole face"))
        }
        ["region", region, id, weight] => {
            if !creator.regions().contains(region) {
                return Err(format!("There is no region \"{region}\"."));
            }
            let shape = (bank.shape(id)).ok_or_else(|| format!("There is no face \"{id}\"."))?;
            let weight = number(weight)?.clamp(0.0, 1.5);
            let person = creator.person_mut();
            let faces = person.regions.entry((*region).into()).or_default();
            set_weight(faces, &shape.id, weight)?;
            Ok(format!("region {region}: {} {weight:.2}", shape.id))
        }
        ["preset", id] => {
            creator.take_preset(id)?;
            Ok(format!("preset {id}"))
        }
        ["random", seed, rest @ ..] => {
            let seed: u64 = seed
                .parse()
                .map_err(|_| format!("\"{seed}\" is not a whole number"))?;
            let (mut strength, mut tab) = (1.0, "face");
            for word in rest {
                match *word {
                    "face" | "body" => tab = *word,
                    other => strength = number(other)?.clamp(0.0, 3.0),
                }
            }
            let locked = creator.locked.clone();
            let values = &mut creator.person_mut().sliders;
            random::face(&bank, tab, seed, strength, &locked, values);
            Ok(format!("random {tab} {seed} with strength {strength:.2}"))
        }
        ["lock", group @ .., on] if !group.is_empty() => {
            let group = group.join(" ");
            let name = (bank.sliders.iter())
                .map(|s| &s.group)
                .find(|name| name.eq_ignore_ascii_case(&group))
                .ok_or_else(|| format!("There is no group \"{group}\"."))?;
            if toggled(on)? {
                creator.locked.insert(name.clone());
            } else {
                creator.locked.remove(name);
            }
            Ok(format!("lock {name} {on}"))
        }
        ["hair", style] => {
            let style = if *style == "none" { "" } else { style };
            let known = style.is_empty()
                || creator.has_style(StyleKind::Hair, style)
                || creator.library.scalp(style).is_some();
            if !known {
                return Err(format!(
                    "There is no hair style \"{style}\". The styles are: {}",
                    creator.style_names(StyleKind::Hair).join(", ")
                ));
            }
            creator.person_mut().set_hair(style);
            Ok(format!("hair {style}"))
        }
        ["beard", style] => {
            let style = if *style == "none" { "" } else { style };
            if !style.is_empty() && !creator.has_style(StyleKind::Beard, style) {
                return Err(format!(
                    "There is no beard \"{style}\". The beards are: {}",
                    creator.style_names(StyleKind::Beard).join(", ")
                ));
            }
            creator.person_mut().set_beard(style);
            Ok(format!("beard {style}"))
        }
        [kind @ ("eye" | "brow" | "lash"), name] => {
            let names = creator.library.pictures(kind);
            let short = |full: &str| {
                full.trim_start_matches(&format!("{kind}_"))
                    .trim_end_matches("_color")
                    .to_string()
            };
            let name = names
                .iter()
                .find(|full| *full == name || short(full) == *name)
                .ok_or_else(|| {
                    format!(
                        "There is no picture \"{name}\". The pictures are: {}",
                        names
                            .iter()
                            .map(|n| short(n))
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                })?;
            let look = &mut creator.person_mut().look;
            let part = match *kind {
                "eye" => &mut look.eye,
                "brow" => &mut look.brow,
                _ => &mut look.lash,
            };
            part.clone_from(name);
            Ok(format!("{kind} {name}"))
        }
        ["underwear", id] => {
            if !look::UNDERWEAR.iter().any(|(name, _, _)| name == id) {
                return Err(usage(first));
            }
            creator.person_mut().look.underwear = (*id).into();
            Ok(format!("underwear {id}"))
        }
        ["fit", fit @ ("supported" | "natural" | "compressed")] => {
            if let Some(set) = creator.set_fit() {
                return Err(format!(
                    "The clothes hold the chest with the fit \"{set}\". Take them off to choose \
                     another fit."
                ));
            }
            creator.person_mut().look.fit = (*fit).into();
            Ok(format!("fit {fit}"))
        }
        ["color", what, value @ ..] => {
            let person = creator.person_mut();
            match *what {
                "hair" | "beard" | "brow" | "lash" => {
                    let value = color(value, &look::HAIR_COLORS)?;
                    person.set_hair_color(what, value);
                }
                "eye" => {
                    let value = color(value, &[])?;
                    let keys = &mut person.look.eye_keys;
                    keys.insert("eye_tint".into(), KeyValue::Color(value));
                }
                "skin" => {
                    person.set_skin_color(color(value, &look::SKIN_TONES)?);
                }
                name => {
                    let def = skin::layer(name).ok_or_else(|| usage(first))?;
                    let value = color(value, look::layer_swatches(name))?;
                    (person.skin.layers.entry(name.into()))
                        .or_insert(Layer::Amount(def.amount))
                        .set_color(value);
                }
            }
            Ok(format!("color {}", words[1..].join(" ")))
        }
        ["key", part, key, value @ ..] => {
            let keys = (creator.person_mut().look.keys_mut(part)).ok_or_else(|| usage(first))?;
            let known = kjk_game::material_maps::KEYS.contains(key);
            if !known {
                return Err(format!("There is no material key \"{key}\"."));
            }
            let is_color = kjk_game::material_maps::COLOUR_KEYS.contains(key);
            match value {
                ["reset"] => {
                    keys.remove(*key);
                }
                [x] if !is_color => {
                    keys.insert((*key).into(), KeyValue::Number(number(x)?));
                }
                [_, _, _] if is_color => {
                    keys.insert((*key).into(), KeyValue::Color(color(value, &[])?));
                }
                _ => {
                    return Err(format!(
                        "The key {key} takes {}.",
                        if is_color {
                            "three numbers"
                        } else {
                            "one number"
                        }
                    ));
                }
            }
            Ok(format!("key {}", words[1..].join(" ")))
        }
        ["tone", value @ ..] => {
            creator.person_mut().skin.tone = color(value, &look::SKIN_TONES)?;
            Ok(format!("tone {}", value.join(" ")))
        }
        ["pores", depth] => {
            creator.person_mut().skin.pores = number(depth)?.clamp(0.0, 1.5);
            Ok(format!("pores {depth}"))
        }
        ["layer", name, "off"] => {
            creator.person_mut().skin.layers.remove(*name);
            Ok(format!("layer {name} off"))
        }
        ["layer", name, amount, paint @ ..] => {
            let def = skin::layer(name).ok_or_else(|| {
                let names: Vec<&str> = skin::LAYERS.iter().map(|def| def.id).collect();
                format!(
                    "There is no layer \"{name}\". The layers are: {}",
                    names.join(", ")
                )
            })?;
            let amount = number(amount)?.clamp(0.0, 2.0);
            let layers = &mut creator.person_mut().skin.layers;
            let layer = (layers.entry((*name).into())).or_insert(Layer::Amount(def.amount));
            layer.set_amount(amount);
            if !paint.is_empty() {
                layer.set_color(color(paint, look::layer_swatches(name))?);
            }
            Ok(format!("layer {}", words[1..].join(" ")))
        }
        ["base", name] => {
            let skin = creator.library.finished(name);
            if *name != "plain" && skin.is_none() {
                return Err(format!(
                    "There is no finished skin \"{name}\". The skins are: {}",
                    creator.skin_names().join(", ")
                ));
            }
            creator.person_mut().set_base(skin.as_ref());
            Ok(format!("base {name}"))
        }
        ["undo"] => (creator.undo())
            .then(|| "undone".into())
            .ok_or_else(|| "There is nothing to undo.".into()),
        ["redo"] => (creator.redo())
            .then(|| "done again".into())
            .ok_or_else(|| "There is nothing to do again.".into()),
        ["new"] => {
            let gender = creator.gender();
            *creator.person_mut() = Person::new(gender);
            Ok(format!("new {} character", gender.label()))
        }
        ["save", id, label @ ..] => {
            let folder = creator
                .mod_dir()
                .ok_or("no mod folder is open")?
                .to_path_buf();
            let person = creator.person_mut();
            let mut saved = person.clone();
            (*id).clone_into(&mut saved.id);
            if !label.is_empty() {
                saved.label = label.join(" ");
            }
            let path = file::save(&folder, &saved)?;
            *person = saved;
            Ok(format!("saved {}", path.display()))
        }
        ["list"] => {
            let folder = creator.mod_dir().ok_or("no mod folder is open")?;
            Ok(file::list(folder).join(" "))
        }
        ["looks"] => {
            let pictures = |kind| creator.library.pictures(kind).join(" ");
            Ok(format!(
                "hair: {}; beards: {}; eyes: {}; brows: {}; lashes: {}; skins: {}",
                creator.style_names(StyleKind::Hair).join(" "),
                creator.style_names(StyleKind::Beard).join(" "),
                pictures("eye"),
                pictures("brow"),
                pictures("lash"),
                creator.skin_names().join(" ")
            ))
        }
        ["clothes"] => Ok(creator.clothes_text()),
        ["clothes", "check"] => {
            creator.check = Check {
                asked: true,
                found: String::new(),
            };
            Ok("the clothes are measured. Write character clothes to see the result".into())
        }
        ["wear", name] => {
            if !creator.outfits().any(|info| info.name == *name) {
                let names: Vec<&str> = creator.outfits().map(|info| info.name.as_str()).collect();
                return Err(format!(
                    "There are no clothes \"{name}\" for this body. The clothes are: {}",
                    names.join(", ")
                ));
            }
            let gone = creator.put_on(name);
            Ok(if gone.is_empty() {
                format!("wear {name}")
            } else {
                format!(
                    "wear {name}. These clothes came off, because they cannot be worn with it: {}",
                    gone.join(", ")
                )
            })
        }
        ["undress"] | ["outfit", "none"] => {
            creator.person_mut().outfit = None;
            Ok("nothing is worn over the underwear".into())
        }
        ["undress", name] => {
            let outfit = creator.person().outfit.clone().unwrap_or_default();
            if outfit.hat != *name && !outfit.worn().iter().any(|worn| worn == name) {
                return Err(format!("The character does not wear \"{name}\"."));
            }
            creator.take_off(name);
            Ok(format!("undress {name}"))
        }
        ["hat", name] => {
            let mut outfit = creator.person().outfit.clone().unwrap_or_default();
            outfit.hat = if *name == "none" { "" } else { name }.into();
            if *name != "none" && !creator.hats().any(|hat| hat.name == *name) {
                let names: Vec<&str> = creator.hats().map(|hat| hat.name.as_str()).collect();
                return Err(format!(
                    "There is no hat \"{name}\" for this head. The hats are: {}",
                    names.join(", ")
                ));
            }
            creator.person_mut().set_outfit(outfit);
            Ok(format!("hat {name}"))
        }
        ["tint", thing, part, value @ ..] if !value.is_empty() => {
            let parts: Vec<String> = (creator.outfits())
                .map(|info| (&info.name, &info.tints))
                .chain(creator.hats().map(|hat| (&hat.name, &hat.tints)))
                .filter(|(name, _)| name == thing)
                .flat_map(|(_, tints)| tints.iter().map(|tint| tint.name.clone()))
                .collect();
            if parts.is_empty() {
                return Err(format!("There are no clothes \"{thing}\" for this body."));
            }
            if !parts.iter().any(|name| name == part) {
                return Err(format!(
                    "{thing} has no part \"{part}\". Its parts are: {}",
                    parts.join(", ")
                ));
            }
            let color = match value {
                ["reset"] => None,
                value => Some(color(value, &look::CLOTH_COLORS)?.map(|x| x.clamp(0.0, 1.0))),
            };
            let mut outfit = creator.person().outfit.clone().unwrap_or_default();
            outfit.set_tint(thing, part, color);
            creator.person_mut().set_outfit(outfit);
            Ok(format!("tint {}", words[1..].join(" ")))
        }
        ["outfit", "random", seed] => {
            let seed: u64 = seed
                .parse()
                .map_err(|_| format!("\"{seed}\" is not a whole number"))?;
            creator.random_outfit(seed)?;
            Ok(format!("outfit random {seed}: {}", creator.worn_text()))
        }
        ["outfit", name] => {
            let set = creator.sets().find(|set| set.name == *name).cloned();
            let set = set.ok_or_else(|| {
                let names: Vec<&str> = creator.sets().map(|set| set.name.as_str()).collect();
                format!(
                    "There is no full outfit \"{name}\" for this body. The outfits are: {}",
                    names.join(", ")
                )
            })?;
            creator.wear_set(&set);
            Ok(format!("outfit {name}"))
        }
        ["times"] => {
            let t = creator.times;
            let memory: Vec<String> = (creator.memory().iter())
                .map(|(name, bytes)| format!("{name} {:.1} MB", *bytes as f64 / 1048576.0))
                .collect();
            Ok(format!(
                "last shape change {:.2} ms for {} channels and {} meshes, last change of clothes \
                 {:.0} ms, quick skin {:.0} ms, full skin {:.0} ms; {}",
                t.shape_ms,
                t.shape_channels,
                t.shape_meshes,
                t.clothes_ms,
                t.skin_quick_ms,
                t.skin_full_ms,
                memory.join(", ")
            ))
        }
        ["panel", tab] => {
            creator.panel.open(tab)?;
            Ok(format!("panel {tab}"))
        }
        _ => Err(usage(first)),
    }
}

/// Hangs an object on a slot, or takes it away.
fn equip(
    slot: &str,
    name: &str,
    state: &EditorState,
    creator: &mut Creator,
) -> Result<String, String> {
    if !SLOTS.iter().any(|(id, _)| *id == slot) {
        return Err(format!(
            "There is no slot \"{slot}\". The slots are: {}",
            SLOTS.map(|(id, _)| id).join(", ")
        ));
    }
    let mut outfit = creator.person().outfit.clone().unwrap_or_default();
    if name == "none" {
        outfit.equipment.remove(slot);
    } else {
        super::clothes::gear_model(&state.setup.resolver, name)?;
        outfit.equipment.insert(slot.into(), name.into());
    }
    creator.person_mut().set_outfit(outfit);
    Ok(format!("equip {slot} {name}"))
}

/// Sets the weight of a face. A weight of zero takes the face out, and at
/// most four faces are mixed.
fn set_weight(faces: &mut file::Weights, id: &str, weight: f32) -> Result<(), String> {
    if weight < 1e-3 {
        faces.remove(id);
        return Ok(());
    }
    if faces.len() >= super::MOST_FACES && !faces.contains_key(id) {
        return Err(format!(
            "At most {} faces can be mixed. Take one out first.",
            super::MOST_FACES
        ));
    }
    faces.insert(id.into(), weight);
    Ok(())
}

impl Creator {
    /// Puts back what `what` names: `all`, `shape`, `look`, `skin`, a tab of
    /// the slider panel, or one of its groups.
    pub(crate) fn reset(&mut self, what: &str) -> Result<(), String> {
        let gender = self.gender();
        let bank = self.bank().cloned().ok_or("no slider bank is loaded")?;
        let plain = Person::new(gender);
        let person = self.person_mut();
        match what.to_ascii_lowercase().as_str() {
            "all" => {
                let (id, label) = (person.id.clone(), person.label.clone());
                *person = Person { id, label, ..plain };
            }
            "shape" => {
                person.sliders.clear();
                person.shapes.clear();
                person.regions.clear();
            }
            "look" => person.look = plain.look,
            "skin" => person.skin = Recipe::default(),
            name => {
                let mut found = false;
                for slider in &bank.sliders {
                    if slider.tab == name || slider.group.eq_ignore_ascii_case(name) {
                        person.sliders.remove(&slider.id);
                        found = true;
                    }
                }
                if !found {
                    return Err(format!("There is no group \"{what}\"."));
                }
            }
        }
        Ok(())
    }

    /// Takes over the sliders, faces, look and skin of a preset of the bank.
    pub(crate) fn take_preset(&mut self, id: &str) -> Result<(), String> {
        let mut taken = self.preset(id)?;
        let person = self.person_mut();
        taken.id.clone_from(&person.id);
        taken.label.clone_from(&person.label);
        taken.outfit.clone_from(&person.outfit);
        *person = taken;
        Ok(())
    }

    /// The character of a preset of the bank.
    pub(super) fn preset(&self, id: &str) -> Result<Person, String> {
        let bank = self.bank().ok_or("no slider bank is loaded")?;
        let preset = (bank.presets.iter())
            .find(|p| p.id.eq_ignore_ascii_case(id))
            .ok_or_else(|| format!("There is no preset \"{id}\"."))?;
        let mut whole = serde_json::json!({
            "gender": self.gender(),
            "sliders": preset.values,
            "shapes": preset.shapes,
            "look": preset.look,
        });
        if let Some(skin) = &preset.skin {
            whole["skin"] = skin.clone();
        }
        let mut taken = file::from_text(&whole.to_string())?;
        // Most presets name only what they change, and hair needs its paint on
        // the skin.
        taken.paint_styles();
        Ok(taken)
    }

    /// The names of the styles of a kind that have a mesh.
    fn style_names(&self, kind: StyleKind) -> Vec<&str> {
        (self.styles.iter())
            .filter(|style| style.kind == kind)
            .map(|style| style.id.as_str())
            .collect()
    }

    /// The names of the finished skins for this gender.
    fn skin_names(&self) -> Vec<String> {
        (self.library.skins(self.gender()).into_iter())
            .map(|skin| skin.name)
            .collect()
    }

    fn has_style(&self, kind: StyleKind, id: &str) -> bool {
        self.style_names(kind).contains(&id)
    }

    /// What a character names and the creator does not have.
    pub(crate) fn missing_parts(&self, person: &Person) -> Vec<String> {
        let look = &person.look;
        let mut missing = Vec::new();
        for name in [&look.eye, &look.brow, &look.lash] {
            if self.library.picture(name).is_none() {
                missing.push(format!("the picture {name}"));
            }
        }
        let base = &person.skin.base;
        if !base.is_empty() && self.library.finished(base).is_none() {
            missing.push(format!("the skin {base}"));
        }
        let style = &look.hair;
        let known = style.is_empty()
            || self.has_style(StyleKind::Hair, style)
            || self.library.scalp(style).is_some();
        if !known {
            missing.push(format!("the hair style {style}"));
        }
        let beard = &look.beard;
        if !beard.is_empty() && !self.has_style(StyleKind::Beard, beard) {
            missing.push(format!("the beard {beard}"));
        }
        if let Some(outfit) = &person.outfit {
            for name in outfit.worn() {
                if self.wardrobe.outfit(&name).is_none() {
                    missing.push(format!("the clothes {name}"));
                }
            }
            if !outfit.hat.is_empty() && self.wardrobe.hat(&outfit.hat).is_none() {
                missing.push(format!("the hat {}", outfit.hat));
            }
        }
        missing
    }
}
