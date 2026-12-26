//! A character: everything that the creator changes. It is stored as
//! `characters/<id>.json` in the mod folder. `tools/hero_human/character.py`
//! reads the same file.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::hair::StyleKind;
use super::look::{Finished, SKIN_TONE};
use super::skin::{Layer, Recipe};

/// Numbers by the name of their slider or face.
pub(crate) type Weights = BTreeMap<String, f32>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Gender {
    #[default]
    Female,
    Male,
}

impl Gender {
    pub(crate) fn is_female(self) -> bool {
        self == Self::Female
    }

    /// The start of the names of this body's bank and textures.
    pub(crate) fn prefix(self) -> &'static str {
        match self {
            Self::Female => "mpfbf",
            Self::Male => "mpfbm",
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Female => "female",
            Self::Male => "male",
        }
    }
}

/// The value of a material key: one number, or a colour.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub(crate) enum KeyValue {
    Number(f32),
    Color([f32; 3]),
}

/// Material keys by their names, such as `hair_tint`.
pub(crate) type Keys = BTreeMap<String, KeyValue>;

/// The parts and the material keys of a character.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Look {
    pub(crate) eye: String,
    pub(crate) brow: String,
    pub(crate) lash: String,
    /// The hair style. An empty text is a head without hair.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) hair: String,
    /// The beard. An empty text is a shaved face.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) beard: String,
    #[serde(skip_serializing_if = "Keys::is_empty")]
    pub(crate) eye_keys: Keys,
    #[serde(skip_serializing_if = "Keys::is_empty")]
    pub(crate) brow_keys: Keys,
    #[serde(skip_serializing_if = "Keys::is_empty")]
    pub(crate) lash_keys: Keys,
    #[serde(skip_serializing_if = "Keys::is_empty")]
    pub(crate) hair_keys: Keys,
    #[serde(skip_serializing_if = "Keys::is_empty")]
    pub(crate) beard_keys: Keys,
    #[serde(skip_serializing_if = "Keys::is_empty")]
    pub(crate) skin_keys: Keys,
    /// The colour of the sports underwear.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) underwear: String,
    /// How the underwear holds the chest: `supported`, `natural` or
    /// `compressed`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) fit: String,
    /// Keys that other tools wrote.
    #[serde(flatten)]
    pub(crate) others: Map<String, Value>,
}

/// The parts of a look that have material keys of their own.
pub(crate) const KEY_PARTS: [&str; 6] = ["eye", "brow", "lash", "hair", "beard", "skin"];

impl Look {
    /// The look that the heads have without a character file, as
    /// `tools/hero_human/stage.py` gives it to them.
    pub(crate) fn plain(gender: Gender) -> Self {
        let (eye, brow, lash, tint) = match gender {
            Gender::Female => (
                "eye_blue_grey_color",
                "brow_natural",
                "lash_natural",
                [0.36, 0.25, 0.19],
            ),
            Gender::Male => (
                "eye_hazel_color",
                "brow_male",
                "lash_short",
                [0.27, 0.19, 0.15],
            ),
        };
        Self {
            eye: eye.into(),
            brow: brow.into(),
            lash: lash.into(),
            brow_keys: Keys::from([("hair_tint".into(), KeyValue::Color(tint))]),
            underwear: "charcoal".into(),
            fit: "supported".into(),
            ..Self::default()
        }
    }

    pub(crate) fn keys(&self, part: &str) -> Option<&Keys> {
        Some(match part {
            "eye" => &self.eye_keys,
            "brow" => &self.brow_keys,
            "lash" => &self.lash_keys,
            "hair" => &self.hair_keys,
            "beard" => &self.beard_keys,
            "skin" => &self.skin_keys,
            _ => return None,
        })
    }

    pub(crate) fn keys_mut(&mut self, part: &str) -> Option<&mut Keys> {
        Some(match part {
            "eye" => &mut self.eye_keys,
            "brow" => &mut self.brow_keys,
            "lash" => &mut self.lash_keys,
            "hair" => &mut self.hair_keys,
            "beard" => &mut self.beard_keys,
            "skin" => &mut self.skin_keys,
            _ => return None,
        })
    }

    /// The style of a kind that is worn, or an empty text.
    pub(crate) fn style(&self, kind: StyleKind) -> &String {
        match kind {
            StyleKind::Hair => &self.hair,
            StyleKind::Beard => &self.beard,
        }
    }

    /// Colours the hair, the beard, the brows or the lashes. The picture keeps
    /// its light and dark strands and takes on the colour.
    fn set_hair_color(&mut self, part: &str, value: [f32; 3]) {
        if let Some(keys) = self.keys_mut(part) {
            keys.insert("hair_color".into(), KeyValue::Color(value));
            keys.insert("hair_tint".into(), KeyValue::Color([1.0; 3]));
        }
    }
}

/// The colours of clothes: for each outfit or hat, the colour of each of its
/// parts as a screen shows it.
pub(crate) type Tints = BTreeMap<String, BTreeMap<String, [f32; 3]>>;

/// What a character wears over the sports underwear.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Outfit {
    /// The outfit that lies closest to the skin.
    pub(crate) id: String,
    /// The outfits over it, from the inside out.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) over: Vec<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) hat: String,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) tints: Tints,
    /// For each slot in use, the model of the object on it.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) equipment: BTreeMap<String, String>,
    /// Keys that other tools wrote.
    #[serde(flatten)]
    pub(crate) settings: Map<String, Value>,
}

impl Outfit {
    /// The outfits that are worn, from the inside out.
    pub(crate) fn worn(&self) -> Vec<String> {
        (std::iter::once(&self.id).chain(&self.over))
            .filter(|name| !name.is_empty())
            .cloned()
            .collect()
    }

    pub(crate) fn set_worn(&mut self, worn: Vec<String>) {
        let mut worn = worn.into_iter();
        self.id = worn.next().unwrap_or_else(String::new);
        self.over = worn.collect();
    }

    /// Whether another choice has the same outfits, hat and equipment. The
    /// colours may differ.
    pub(crate) fn same_things(&self, other: &Self) -> bool {
        self.id == other.id
            && self.over == other.over
            && self.hat == other.hat
            && self.equipment == other.equipment
    }

    /// The colour of a part of an outfit or a hat. None when the part has the
    /// colour of its picture.
    pub(crate) fn tint(&self, thing: &str, part: &str) -> Option<[f32; 3]> {
        self.tints.get(thing)?.get(part).copied()
    }

    /// Colours a part of an outfit or a hat, or takes the colour away.
    pub(crate) fn set_tint(&mut self, thing: &str, part: &str, color: Option<[f32; 3]>) {
        let parts = self.tints.entry(thing.into()).or_default();
        match color {
            Some(color) => {
                parts.insert(part.into(), color.map(short));
            }
            None => {
                parts.remove(part);
            }
        }
        if parts.is_empty() {
            self.tints.remove(thing);
        }
    }
}

/// One character, as its file has it.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Person {
    pub(crate) id: String,
    /// The name that people read.
    pub(crate) label: String,
    pub(crate) gender: Gender,
    /// The sliders that are not at rest.
    pub(crate) sliders: Weights,
    /// Complete faces and how much of each the character has.
    pub(crate) shapes: Weights,
    /// Faces for single regions, such as the nose of one face and the eyes
    /// of another.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) regions: BTreeMap<String, Weights>,
    pub(crate) look: Look,
    pub(crate) skin: Recipe,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) outfit: Option<Outfit>,
    /// Keys that other tools wrote, such as `face` and `expression`.
    #[serde(flatten)]
    pub(crate) others: Map<String, Value>,
}

impl Person {
    pub(crate) fn new(gender: Gender) -> Self {
        Self {
            gender,
            look: Look::plain(gender),
            ..Self::default()
        }
    }

    /// Puts on what `outfit` says. A character that wears nothing over the
    /// underwear keeps no empty entry.
    pub(crate) fn set_outfit(&mut self, outfit: Outfit) {
        self.outfit = (outfit != Outfit::default()).then_some(outfit);
    }

    /// Whether two characters have the same shape of head and body.
    pub(crate) fn same_shape(&self, other: &Self) -> bool {
        self.sliders == other.sliders
            && self.shapes == other.shapes
            && self.regions == other.regions
            && self.look.fit == other.look.fit
    }

    /// What the pale base skin is multiplied by, with the recipe's tone `tone`
    /// and the key `skin_tone`. Both multiply the colour as the picture stores
    /// it.
    fn skin_color_in(&self, tone: [f32; 3]) -> [f32; 3] {
        let rest = match self.look.skin_keys.get("skin_tone") {
            Some(KeyValue::Color(own)) => *own,
            _ => SKIN_TONE,
        };
        std::array::from_fn(|c| rest[c] * tone[c])
    }

    /// The colour of the skin, in the numbers of `look::SKIN_TONES`.
    pub(crate) fn skin_color(&self) -> [f32; 3] {
        self.skin_color_in(self.skin.tone)
    }

    /// Colours the skin of the face and the body. The recipe's tone takes the
    /// colour, because the makeup is painted on top of that tone and keeps its
    /// own colour.
    pub(crate) fn set_skin_color(&mut self, color: [f32; 3]) {
        self.look.skin_keys.remove("skin_tone");
        self.skin.tone = std::array::from_fn(|c| short(color[c] / SKIN_TONE[c]));
    }

    /// Starts from a finished skin in its natural colour, or from the plain
    /// skin. The colour can be changed afterwards.
    pub(crate) fn set_base(&mut self, skin: Option<&Finished>) {
        self.look.skin_keys.remove("skin_tone");
        self.skin.base = skin
            .map(|skin| skin.name.clone())
            .unwrap_or_else(String::new);
        self.skin.tone = skin.map_or([1.0; 3], |skin| skin.tone);
        match skin.map_or(0.0, |skin| skin.folds) {
            folds if folds > 0.0 => {
                let folds = KeyValue::Number(folds);
                self.look.skin_keys.insert("wrinkles".into(), folds);
            }
            _ => drop(self.look.skin_keys.remove("wrinkles")),
        }
    }

    /// The material keys of the body's bare skin. They are the keys of the
    /// face. The tone that the recipe paints the face with is in their
    /// `skin_tone`, because nothing paints the body's pictures. The keys that
    /// the file has for the body alone (`body_keys`) come last.
    pub(crate) fn body_keys(&self) -> Keys {
        self.body_keys_in(self.skin.tone)
    }

    /// The body's keys beside a face that is painted with the tone `tone`.
    pub(crate) fn body_keys_in(&self, tone: [f32; 3]) -> Keys {
        let mut keys = self.look.skin_keys.clone();
        if tone != [1.0; 3] {
            let color = KeyValue::Color(self.skin_color_in(tone));
            keys.insert("skin_tone".into(), color);
        }
        let own = self.look.others.get("body_keys").cloned();
        if let Some(own) = own.and_then(|own| serde_json::from_value::<Keys>(own).ok()) {
            keys.extend(own);
        }
        keys
    }

    /// Sets a slider. A slider at rest is not kept.
    pub(crate) fn set_slider(&mut self, id: &str, value: f32, rest: f32) {
        if (value - rest).abs() < 1e-4 {
            self.sliders.remove(id);
        } else {
            self.sliders.insert(id.into(), value);
        }
    }

    /// Colours the hair, the beard, the brows or the lashes. The paint on the
    /// skin below takes the colour of the hair.
    pub(crate) fn set_hair_color(&mut self, part: &str, value: [f32; 3]) {
        self.look.set_hair_color(part, value);
        let kind = StyleKind::ALL.into_iter().find(|kind| kind.part() == part);
        if let Some(kind) = kind
            && !(kind == StyleKind::Beard && self.look.beard.is_empty())
            && let Some(paint) = self.skin.layers.get_mut(paint_of(kind))
        {
            paint.set_color(scalp_color(value));
        }
    }

    /// Puts on a hair style, or takes the hair off with an empty text. The
    /// scalp under a style is painted in the colour of the hair.
    pub(crate) fn set_hair(&mut self, style: &str) {
        style.clone_into(&mut self.look.hair);
        self.paint_below(StyleKind::Hair);
    }

    /// Puts on a beard, or shaves the face with an empty text. A first beard
    /// takes the colour of the hair.
    pub(crate) fn set_beard(&mut self, style: &str) {
        if self.look.beard.is_empty() {
            if style.is_empty() {
                return;
            }
            // The stubble of a shaved face has another mask and another
            // strength than the paint below a beard.
            self.skin.layers.remove(paint_of(StyleKind::Beard));
        }
        style.clone_into(&mut self.look.beard);
        if !style.is_empty()
            && self.look.beard_keys.is_empty()
            && let Some(KeyValue::Color(c)) = self.look.hair_keys.get("hair_color").copied()
        {
            self.look.set_hair_color("beard", c);
        }
        self.paint_below(StyleKind::Beard);
    }

    pub(crate) fn set_style(&mut self, kind: StyleKind, style: &str) {
        match kind {
            StyleKind::Hair => self.set_hair(style),
            StyleKind::Beard => self.set_beard(style),
        }
    }

    /// Paints the skin below the styles that are worn, where the character's
    /// recipe does not say how.
    pub(crate) fn paint_styles(&mut self) {
        for kind in StyleKind::ALL {
            if !self.look.style(kind).is_empty() {
                self.paint_below(kind);
            }
        }
    }

    /// Paints the skin below a style in the colour of its hair, or takes the
    /// paint away with the style.
    fn paint_below(&mut self, kind: StyleKind) {
        let layer = paint_of(kind);
        if self.look.style(kind).is_empty() {
            self.skin.layers.remove(layer);
        } else if !self.skin.layers.contains_key(layer) {
            let mut paint = Layer::Amount(0.85);
            let keys = self.look.keys(kind.part());
            paint.set_color(match keys.and_then(|keys| keys.get("hair_color")) {
                Some(KeyValue::Color(c)) => scalp_color(*c),
                _ => [0.12, 0.085, 0.07],
            });
            self.skin.layers.insert(layer.into(), paint);
        }
    }
}

/// The layer of the skin that is painted below a style.
pub(crate) fn paint_of(kind: StyleKind) -> &'static str {
    match kind {
        StyleKind::Hair => "scalp_hair",
        StyleKind::Beard => "stubble",
    }
}

/// The colour of the paint on the scalp under hair of the colour `hair`.
fn scalp_color(hair: [f32; 3]) -> [f32; 3] {
    hair.map(|x| short(x * 0.9))
}

/// A number with six decimals, as a character file stores it.
fn short(x: f32) -> f32 {
    ((f64::from(x) * 1e6).round() / 1e6) as f32
}

/// Whether `id` can be the name of a character and of its files.
pub(crate) fn good_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 32
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

pub(crate) fn path_of(mod_dir: &Path, id: &str) -> PathBuf {
    mod_dir.join("characters").join(format!("{id}.json"))
}

/// The names of the characters in a mod folder.
pub(crate) fn list(mod_dir: &Path) -> Vec<String> {
    let Ok(files) = std::fs::read_dir(mod_dir.join("characters")) else {
        return Vec::new();
    };
    let mut ids: Vec<String> = files
        .flatten()
        .filter_map(|file| {
            let path = file.path();
            (path.extension()? == "json").then_some(())?;
            Some(path.file_stem()?.to_str()?.to_string())
        })
        .filter(|id| good_id(id))
        .collect();
    ids.sort();
    ids
}

pub(crate) fn to_text(person: &Person) -> Result<String, String> {
    // `hair` stands beside `look.hair`, so that other tools find the style
    // without knowing the rest of the look.
    let mut text = serde_json::to_value(person).map_err(|e| e.to_string())?;
    if let Value::Object(map) = &mut text {
        map.insert("hair".into(), Value::String(person.look.hair.clone()));
        map.insert("version".into(), Value::from(1));
    }
    rounded(&mut text);
    serde_json::to_string_pretty(&text).map_err(|e| e.to_string())
}

/// Rounds numbers to six decimals, because a 32 bit number shows a long tail
/// when it is written as a 64 bit one.
fn rounded(value: &mut Value) {
    match value {
        Value::Number(n) if n.is_f64() => {
            if let Some(x) = n.as_f64() {
                *value = Value::from((x * 1e6).round() / 1e6);
            }
        }
        Value::Array(items) => items.iter_mut().for_each(rounded),
        Value::Object(map) => map.values_mut().for_each(rounded),
        _ => {}
    }
}

pub(crate) fn from_text(text: &str) -> Result<Person, String> {
    let mut person: Person = serde_json::from_str(text).map_err(|e| e.to_string())?;
    person.others.remove("version");
    if let Some(Value::String(style)) = person.others.remove("hair")
        && person.look.hair.is_empty()
    {
        person.look.hair = style;
    }
    // A file may leave out the parts that are the same as on the plain head.
    let plain = Look::plain(person.gender);
    let look = &mut person.look;
    for (own, plain) in [
        (&mut look.eye, plain.eye),
        (&mut look.brow, plain.brow),
        (&mut look.lash, plain.lash),
        (&mut look.underwear, plain.underwear),
        (&mut look.fit, plain.fit),
    ] {
        if own.is_empty() {
            *own = plain;
        }
    }
    if look.brow_keys.is_empty() {
        look.brow_keys = plain.brow_keys;
    }
    Ok(person)
}

pub(crate) fn save(mod_dir: &Path, person: &Person) -> Result<PathBuf, String> {
    if !good_id(&person.id) {
        return Err(format!(
            "\"{}\" cannot be a character's name. Use 1 to 32 small letters, digits and underscores.",
            person.id
        ));
    }
    let path = path_of(mod_dir, &person.id);
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    }
    odyssey_mdl::write_file_atomic(&path, to_text(person)?.as_bytes())?;
    Ok(path)
}

pub(crate) fn load(path: &Path) -> Result<Person, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut person = from_text(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    if person.id.is_empty()
        && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
    {
        person.id = stem.to_ascii_lowercase();
    }
    Ok(person)
}
