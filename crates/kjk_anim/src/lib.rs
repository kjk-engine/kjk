//! The animations that mods add to characters (`docs/modding-sdk/animations.md`).
//!
//! An animation is a record of the kind `anim`. The simulation only knows its number, which a
//! character plays as it plays an animation of the game (`sim_world::combat::idle::Acting`).
//! `game::mod_anims` makes the movement of a body from the record.

pub mod records;

use std::collections::BTreeMap;

use record_types::{CatalogError, FieldError, FromRecord, Value, join};

use records::{AnimRecord, KeyRecord};

/// The number of the first animation that plays once. The numbers below it are those of the
/// games.
const ONCE_AT: u16 = 45_000;
/// The number of the first animation that starts again at its end.
const LOOPS_AT: u16 = 55_000;
/// The most animations of a game, so that no number stands for two of them.
pub const MOST_ANIMATIONS: usize = 4_096;

/// The longest animation, in seconds.
pub const MOST_LENGTH_S: f32 = 600.0;
/// The longest time in which a character goes into an animation, in seconds.
pub const MOST_FADE_S: f32 = 5.0;
/// The most bones that an animation can move.
pub const MOST_BONES: usize = 128;
/// The most keys of a bone.
pub const MOST_KEYS: usize = 1_024;
/// The furthest that a key turns a bone around one axis, in degrees.
pub const MOST_TURN_DEG: f32 = 360.0;
/// The furthest that a key moves a bone along one axis, in metres.
pub const MOST_MOVE_M: f32 = 10.0;
/// The largest number in a direction. Only the direction counts, and not how large its numbers
/// are.
const MOST_WAY: f32 = 1_000.0;
/// A direction whose numbers are all smaller than this points nowhere.
const LEAST_WAY: f32 = 0.001;
/// The most bytes in the name of a bone, a model or a clip.
const MOST_NAME_BYTES: usize = 64;

/// Whether the animation with this number is one of a mod that plays once. Such an animation
/// stays at its last pose until the character stops it.
pub fn plays_once(number: u16) -> bool {
    (ONCE_AT..LOOPS_AT).contains(&number)
}

/// An animation with its record.
#[derive(Debug, Clone, PartialEq)]
pub struct AnimDef {
    /// The id of the record, such as `my_mod:anim/grab`. Mods name the animation so.
    pub name: String,
    /// The number that a character plays.
    pub number: u16,
    pub record: AnimRecord,
}

impl AnimDef {
    /// The model and the clip in it, when the movement comes from there.
    pub fn source(&self) -> Option<(&str, &str)> {
        self.record
            .model
            .as_deref()
            .zip(self.record.clip.as_deref())
    }
}

/// The animations of mods in a game, in the order of their names.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AnimCatalog(Vec<AnimDef>);

impl AnimCatalog {
    /// Makes the catalog from the records of the kind `anim`, each with its id. The error has
    /// everything that is wrong.
    pub fn build<'a>(
        records: impl IntoIterator<Item = (&'a str, &'a Value)>,
    ) -> Result<Self, Vec<CatalogError>> {
        let mut read: BTreeMap<&str, AnimRecord> = BTreeMap::new();
        let mut errors = Vec::new();
        for (name, value) in records {
            let mut fault = |field| {
                errors.push(CatalogError {
                    record: name.to_string(),
                    field,
                });
            };
            match AnimRecord::read(value, "") {
                Ok(record) => {
                    check(&record).into_iter().for_each(&mut fault);
                    read.insert(name, record);
                }
                Err(field) => fault(field),
            }
        }
        if let Some((name, _)) = read.iter().nth(MOST_ANIMATIONS) {
            errors.push(CatalogError {
                record: (*name).to_string(),
                field: FieldError::new(
                    "",
                    format!("the mods have more than {MOST_ANIMATIONS} animations"),
                ),
            });
        }
        if !errors.is_empty() {
            errors.sort_by(|a, b| a.record.cmp(&b.record));
            return Err(errors);
        }
        let numbered = read.into_iter().enumerate();
        let all = numbered.map(|(nth, (name, record))| AnimDef {
            name: name.to_string(),
            number: nth as u16 + if record.loops { LOOPS_AT } else { ONCE_AT },
            record,
        });
        Ok(Self(all.collect()))
    }

    /// Every animation, in the order of their names.
    pub fn iter(&self) -> impl Iterator<Item = &AnimDef> {
        self.0.iter()
    }

    pub fn get(&self, name: &str) -> Option<&AnimDef> {
        self.0.iter().find(|def| def.name == name)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// Whether `value` is from `least` to `most`.
fn is_within(value: f32, (least, most): (f32, f32)) -> bool {
    value.is_finite() && (least..=most).contains(&value)
}

/// What is wrong with a record that can be read.
fn check(record: &AnimRecord) -> Vec<FieldError> {
    let mut faults = Vec::new();
    let mut fault = |field: &str, says: String| faults.push(FieldError::new(field, says));
    if let Some(fade) = record.fade_s
        && !is_within(fade, (0.0, MOST_FADE_S))
    {
        fault("fade_s", format!("it has to be from 0 to {MOST_FADE_S}"));
    }
    let names = [("model", &record.model), ("clip", &record.clip)];
    for (field, name) in names {
        if name.as_deref().is_some_and(|name| !is_name(name)) {
            fault(field, format!("it needs 1 to {MOST_NAME_BYTES} letters"));
        }
    }
    let has_model = record.model.is_some() || record.clip.is_some();
    match (has_model, record.bones.is_empty()) {
        (true, false) => {
            let says = "an animation has either `bones`, or `model` and `clip`";
            fault("bones", says.to_string());
        }
        (false, true) => {
            let says = "the animation needs `bones`, or `model` and `clip`";
            fault("", says.to_string());
        }
        _ => {}
    }
    if has_model {
        for (field, name) in names {
            if name.is_none() {
                let says = "`model` and `clip` stand together. This one is missing";
                fault(field, says.to_string());
            }
        }
        if record.length_s.is_some() {
            let says = "the clip of the model says how long the animation is. Leave this out";
            fault("length_s", says.to_string());
        }
        return faults;
    }
    let Some(length) = record.length_s else {
        fault("length_s", "an animation with `bones` needs it".to_string());
        return faults;
    };
    if !is_within(length, (f32::MIN_POSITIVE, MOST_LENGTH_S)) {
        let says = format!("it has to be more than 0 and at most {MOST_LENGTH_S}");
        fault("length_s", says);
    }
    if record.bones.len() > MOST_BONES {
        fault("bones", format!("there are more than {MOST_BONES} bones"));
    }
    let mut seen: Vec<String> = Vec::new();
    for (bone, keys) in &record.bones {
        let path = join("bones", bone);
        if !is_name(bone) {
            fault(&path, format!("a bone has 1 to {MOST_NAME_BYTES} letters"));
        }
        let lower = bone.to_ascii_lowercase();
        if seen.contains(&lower) {
            let says = "the bone is there twice. Small and large letters make no difference";
            fault(&path, says.to_string());
        }
        seen.push(lower);
        if !(1..=MOST_KEYS).contains(&keys.len()) {
            fault(&path, format!("a bone has 1 to {MOST_KEYS} keys"));
        }
        let turns = keys.iter().any(|key| key.turn_deg.is_some());
        if turns && keys.iter().any(|key| key.points.is_some()) {
            let says = "the keys of a bone have either `turn_deg` or `points`";
            fault(&path, says.to_string());
        }
        for (nth, key) in keys.iter().enumerate() {
            let before = nth.checked_sub(1).map(|before| keys[before].at_s);
            for (field, says) in check_key(key, before, length) {
                fault(&format!("{path}[{nth}]{field}"), says);
            }
        }
    }
    faults
}

/// What is wrong with a key that stands behind the one at `before`, each with its field.
fn check_key(key: &KeyRecord, before: Option<f32>, length: f32) -> Vec<(&'static str, String)> {
    let mut faults = Vec::new();
    if !is_within(key.at_s, (0.0, length)) {
        let says = format!("it has to be from 0 to the length of {length} seconds");
        faults.push((".at_s", says));
    }
    if before.is_some_and(|before| key.at_s <= before) {
        let says = "the keys stand in the order of their times, each later than the one before";
        faults.push((".at_s", says.to_string()));
    }
    if key.turn_deg.is_none() && key.points.is_none() && key.move_m.is_none() {
        let says = "a key needs `turn_deg`, `points` or `move_m`";
        faults.push(("", says.to_string()));
    }
    if key
        .points
        .is_some_and(|to| to.iter().all(|way| way.abs() < LEAST_WAY))
    {
        let says = "one of the numbers has to be different from 0";
        faults.push((".points", says.to_string()));
    }
    let limits = [
        (".turn_deg", key.turn_deg, MOST_TURN_DEG),
        (".points", key.points, MOST_WAY),
        (".move_m", key.move_m, MOST_MOVE_M),
    ];
    for (field, values, most) in limits {
        let is_right = |value: &f32| is_within(*value, (-most, most));
        if values.is_some_and(|values| !values.iter().all(is_right)) {
            faults.push((
                field,
                format!("each number has to be from -{most} to {most}"),
            ));
        }
    }
    faults
}

fn is_name(name: &str) -> bool {
    (1..=MOST_NAME_BYTES).contains(&name.len()) && !name.chars().any(char::is_control)
}
