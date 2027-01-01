//! The creator's part of a repro line (`KJK-REPRO/1`): everything that makes
//! the character and that differs from the plain one. A line from before the
//! creator sets the same sliders, as far as they still exist.

use std::collections::BTreeMap;
use std::fmt::Write;

use super::bank::Bank;
use super::file::{KEY_PARTS, KeyValue, Keys, Look, Outfit, Person, Weights};
use super::skin::{Layer, Recipe, layer};
use super::{Creator, look};
use crate::repro::ReproSnapshot;

/// The keys of a line that only the creator reads.
pub(crate) const KEYS: [&str; 10] = [
    "shape", "region", "look", "keys", "tone", "paint", "outfit", "hat", "dye", "gear",
];

/// The names of the values in an old line's `macro`, in the order in which a
/// bank stores what its base has.
const OLD: [&str; 8] = [
    "gender",
    "age",
    "muscle",
    "weight",
    "proportions",
    "height",
    "cupsize",
    "firmness",
];

/// A number with at most three decimals.
fn short(x: f32) -> String {
    let text = format!("{x:.3}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" { "0" } else { text }.to_string()
}

fn three(c: [f32; 3]) -> String {
    c.map(short).join("/")
}

fn color(text: &str) -> Option<[f32; 3]> {
    let numbers: Vec<f32> = text.split('/').map(finite).collect::<Option<_>>()?;
    numbers.try_into().ok()
}

fn finite(text: &str) -> Option<f32> {
    text.parse::<f32>().ok().filter(|x| x.is_finite())
}

/// The pairs `name:value` of a list.
fn pairs(text: &str) -> impl Iterator<Item = (&str, &str)> {
    text.split(',').filter_map(|item| item.split_once(':'))
}

fn weights(list: &Weights) -> String {
    let items: Vec<String> = list
        .iter()
        .map(|(id, x)| format!("{id}:{}", short(*x)))
        .collect();
    items.join(",")
}

/// The parts of a look that are a name, by the word for them.
fn names(look: &mut Look) -> [(&'static str, &mut String); 5] {
    [
        ("eye", &mut look.eye),
        ("brow", &mut look.brow),
        ("lash", &mut look.lash),
        ("hair", &mut look.hair),
        ("beard", &mut look.beard),
    ]
}

/// The words of a repro line for a character, without spaces inside a word.
pub(super) fn words(person: &Person) -> Vec<String> {
    let mut out = Vec::new();
    let mut put = |key: &str, items: Vec<String>| {
        if !items.is_empty() {
            out.push("|".to_string());
            out.push(format!("{key}={}", items.join(",")));
        }
    };
    if !person.sliders.is_empty() {
        put("morph", vec![weights(&person.sliders)]);
    }
    if !person.shapes.is_empty() {
        put("shape", vec![weights(&person.shapes)]);
    }
    let regions = (person.regions.iter()).flat_map(|(region, faces)| {
        (faces.iter()).map(move |(id, x)| format!("{region}.{id}:{}", short(*x)))
    });
    put("region", regions.collect());

    let (mut look, mut plain) = (person.look.clone(), Look::plain(person.gender));
    let chosen = names(&mut look).into_iter().zip(names(&mut plain));
    put(
        "look",
        chosen
            .filter(|((_, own), (_, plain))| own != plain)
            .map(|((kind, own), _)| format!("{kind}:{own}"))
            .collect(),
    );
    let none = Keys::new();
    let mut keys = Vec::new();
    for part in KEY_PARTS {
        let own = look.keys(part).unwrap_or(&none);
        let plain = plain.keys(part).unwrap_or(&none);
        for (key, value) in own {
            if plain.get(key) != Some(value) {
                let value = match value {
                    KeyValue::Number(x) => short(*x),
                    KeyValue::Color(c) => three(*c),
                };
                keys.push(format!("{part}.{key}:{value}"));
            }
        }
        // A key of the plain look that the character does not have.
        let gone = plain.keys().filter(|key| !own.contains_key(*key));
        keys.extend(gone.map(|key| format!("{part}.{key}:none")));
    }
    put("keys", keys);

    let skin = &person.skin;
    let mut tone = Vec::new();
    if skin.tone != [1.0; 3] {
        tone.push(three(skin.tone));
    }
    if !skin.base.is_empty() {
        tone.push(skin.base.clone());
    }
    if skin.pores != 1.0 {
        tone.push(format!("pores:{}", short(skin.pores)));
    }
    put("tone", tone);
    let layers = skin.layers.iter().map(|(id, layer)| {
        let mut text = match layer {
            Layer::Amount(amount) => format!("{id}:{}", short(*amount)),
            Layer::Values { amount, .. } => {
                format!("{id}:{}", amount.map_or("-".into(), short))
            }
        };
        if let Layer::Values {
            color,
            rough,
            height,
            ..
        } = layer
        {
            if let Some(color) = color {
                let _ = write!(text, "/{}", three(*color));
            }
            for (mark, value) in [('r', rough), ('h', height)] {
                if let Some(value) = value {
                    let _ = write!(text, "/{mark}{}", short(*value));
                }
            }
        }
        text
    });
    put("paint", layers.collect());
    if let Some(outfit) = &person.outfit {
        put("outfit", outfit.worn());
        if !outfit.hat.is_empty() {
            put("hat", vec![outfit.hat.clone()]);
        }
        let dyes = (outfit.tints.iter()).flat_map(|(thing, parts)| {
            (parts.iter()).map(move |(part, color)| format!("{thing}.{part}:{}", three(*color)))
        });
        put("dye", dyes.collect());
        let gear = outfit
            .equipment
            .iter()
            .map(|(slot, name)| format!("{slot}:{name}"));
        put("gear", gear.collect());
    }
    out
}

fn read_layer(text: &str) -> Option<Layer> {
    let mut parts = text.split('/');
    let first = parts.next()?;
    let amount = if first == "-" {
        None
    } else {
        Some(finite(first)?)
    };
    let (mut numbers, mut rough, mut height) = (Vec::new(), None, None);
    for part in parts {
        if let Some(x) = part.strip_prefix('r') {
            rough = Some(finite(x)?);
        } else if let Some(x) = part.strip_prefix('h') {
            height = Some(finite(x)?);
        } else {
            numbers.push(finite(part)?);
        }
    }
    let color = <[f32; 3]>::try_from(numbers).ok();
    Some(match amount {
        Some(amount) if color.is_none() && rough.is_none() && height.is_none() => {
            Layer::Amount(amount)
        }
        _ => Layer::Values {
            color,
            amount,
            rough,
            height,
        },
    })
}

/// The character of a repro line. `person` has the gender that is loaded.
pub(super) fn read(line: &ReproSnapshot, bank: &Bank, mut person: Person) -> Person {
    let own = |key: &str| line.creator.get(key).map_or("", String::as_str);
    let mut set = |id: &str, value: f32| {
        if let Some(slider) = bank.slider(id) {
            // "Beyond natural" lets a slider go to 1.5 times its range.
            let reach = |end: f32| slider.default + (end - slider.default) * super::BEYOND;
            let value = value.clamp(reach(slider.min), reach(slider.max));
            person.set_slider(id, value, slider.default);
        }
    };
    for (name, value) in &line.macros {
        let Some(at) = OLD.iter().position(|old| old == name) else {
            continue;
        };
        set(name, from_old(name, *value, bank.baked_macro[at]));
    }
    for (id, value) in &line.morphs {
        set(id, *value);
    }
    let known = |id: &str| bank.shape(id).is_some();
    for (id, x) in pairs(own("shape")) {
        if let Some(x) = finite(x).filter(|_| known(id)) {
            person.shapes.insert(id.into(), x);
        }
    }
    for (name, x) in pairs(own("region")) {
        if let Some((region, id)) = name.split_once('.')
            && let Some(x) = finite(x).filter(|_| known(id))
        {
            let faces = person.regions.entry(region.into()).or_default();
            faces.insert(id.into(), x);
        }
    }
    for (kind, name) in pairs(own("look")) {
        let part = names(&mut person.look)
            .into_iter()
            .find(|(own, _)| *own == kind);
        if let Some((_, part)) = part {
            name.clone_into(part);
        }
    }
    for (name, value) in pairs(own("keys")) {
        let Some((part, key)) = name.split_once('.') else {
            continue;
        };
        let Some(keys) = person.look.keys_mut(part) else {
            continue;
        };
        let value =
            (finite(value).map(KeyValue::Number)).or_else(|| color(value).map(KeyValue::Color));
        match value {
            Some(value) => {
                keys.insert(key.into(), value);
            }
            None => {
                keys.remove(key);
            }
        }
    }
    // The lines from before the creator name three of the skin's keys.
    for (old, key) in [
        ("sss", "skin_sss"),
        ("oil", "skin_oil_strength"),
        ("micro", "skin_micro_strength"),
    ] {
        if let Some(value) = line.skin_overrides.get(old) {
            let keys = &mut person.look.skin_keys;
            keys.insert(key.into(), KeyValue::Number(value.clamp(0.0, 1.5)));
        }
    }
    for item in own("tone").split(',').filter(|item| !item.is_empty()) {
        match color(item) {
            Some(tone) => person.skin.tone = tone,
            None => match item.strip_prefix("pores:") {
                Some(pores) => person.skin.pores = pores.parse().unwrap_or(1.0),
                None => person.skin.base = item.into(),
            },
        }
    }
    for (id, value) in pairs(own("paint")) {
        if let Some(value) = read_layer(value).filter(|_| layer(id).is_some()) {
            person.skin.layers.insert(id.into(), value);
        }
    }
    if let Some(fit) = &line.chest_fit {
        person.look.fit.clone_from(fit);
    }
    if let Some(color) = &line.underwear_color
        && look::UNDERWEAR.iter().any(|(id, _, _)| id == color)
    {
        person.look.underwear.clone_from(color);
    }
    let mut outfit = Outfit::default();
    let worn = own("outfit").split(',').filter(|name| !name.is_empty());
    outfit.set_worn(worn.map(String::from).collect());
    own("hat").clone_into(&mut outfit.hat);
    for (name, value) in pairs(own("dye")) {
        if let Some((thing, part)) = name.split_once('.')
            && let Some(value) = color(value)
        {
            outfit.set_tint(thing, part, Some(value));
        }
    }
    for (slot, name) in pairs(own("gear")) {
        outfit.equipment.insert(slot.into(), name.into());
    }
    person.set_outfit(outfit);
    person
}

/// A slider's value for a value of the old bodies, which went from 0 to 1.
/// `base` is the value that the bank's own body has.
fn from_old(name: &str, value: f32, base: f32) -> f32 {
    // The old bodies were at least 0.28 on the scale of age.
    let lowest = if name == "age" { 0.28 } else { 0.0 };
    let room = if value > base {
        1.0 - base
    } else {
        base - lowest
    };
    if room.abs() < 1e-3 {
        return 0.0;
    }
    ((value - base) / room).clamp(-1.0, 1.0)
}

impl Creator {
    /// The words that the creator adds to a repro line. None when the loaded
    /// character is not one of the creator's.
    pub(crate) fn repro(&self) -> Option<Vec<String>> {
        self.is_active().then(|| words(self.person()))
    }

    /// Gives the edited character everything that a repro line says. It
    /// becomes the plain character first.
    pub(crate) fn take_repro(&mut self, line: &ReproSnapshot) {
        // The line has a camera of its own.
        self.aim = None;
        let Some(bank) = self.bank().cloned() else {
            return;
        };
        let mut plain = Person::new(self.gender());
        plain.id.clone_from(&self.person().id);
        plain.label.clone_from(&self.person().label);
        plain.skin = Recipe::default();
        *self.person_mut() = read(line, &bank, plain);
    }
}

/// The creator's words of a line, by their keys.
pub(crate) type Words = BTreeMap<String, String>;
