//! Who wears a hero body, and which outfit stands for which item.
//!
//! A mod says both in two tables, `mpfb_gear/people.json` and
//! `mpfb_gear/equipment.json`. `docs/EQUIPMENT-BUILD.md` describes them.

use serde::Deserialize;

/// The version of the tables that this module reads.
const VERSION: u32 = 1;

/// A character of a game that wears a hero body.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Person {
    /// `k1` or `tsl`.
    pub game: String,
    /// The body that the character's row in `appearance.2da` names in the
    /// column `modela`.
    pub body: String,
    /// `female` or `male`. It picks the hero body.
    pub gender: String,
    /// The plain hero head of the person. The sliders of `character` move
    /// this head too. A head that already has the shape of the person, such
    /// as one from `character bake`, must not stand here.
    #[serde(default)]
    pub head: Option<String>,
    /// The name of the file `characters/<id>.json` with the sliders.
    #[serde(default)]
    pub character: Option<String>,
}

/// The outfit for an item of a game.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Item {
    /// `k1` or `tsl`.
    pub game: String,
    /// `bodyvar` of the item in `baseitems.2da`.
    pub letter: String,
    /// `female` or `male`.
    pub gender: String,
    /// The texture variation of the item.
    pub texture: i64,
    pub outfit: String,
    /// The name of the look. Without one the outfit has its usual look.
    #[serde(default)]
    pub look: String,
}

#[derive(Deserialize)]
struct PeopleFile {
    version: u32,
    people: Vec<Person>,
}

#[derive(Deserialize)]
struct ItemFile {
    version: u32,
    outfits: Vec<Item>,
}

fn known(version: u32) -> Result<(), String> {
    match version {
        VERSION => Ok(()),
        other => Err(format!(
            "it has version {other}, and only version {VERSION} can be read"
        )),
    }
}

/// Reads `people.json`.
pub fn people(text: &str) -> Result<Vec<Person>, String> {
    let file: PeopleFile = serde_json::from_str(text).map_err(|e| e.to_string())?;
    known(file.version)?;
    Ok(file.people)
}

/// Reads `equipment.json`.
pub fn items(text: &str) -> Result<Vec<Item>, String> {
    let file: ItemFile = serde_json::from_str(text).map_err(|e| e.to_string())?;
    known(file.version)?;
    Ok(file.outfits)
}

/// The person whose plain body is `body`. The first one in the list counts.
pub fn person<'a>(all: &'a [Person], game: &str, body: &str) -> Option<&'a Person> {
    (all.iter()).find(|person| {
        person.game.eq_ignore_ascii_case(game) && person.body.eq_ignore_ascii_case(body)
    })
}

/// The outfit for an item with the letter `letter` and the texture
/// variation `texture`. The first one in the list counts.
pub fn item<'a>(
    all: &'a [Item],
    game: &str,
    gender: &str,
    letter: char,
    texture: i64,
) -> Option<&'a Item> {
    (all.iter()).find(|item| {
        item.game.eq_ignore_ascii_case(game)
            && item.gender.eq_ignore_ascii_case(gender)
            && item.texture == texture
            && (item.letter.chars().next()).is_some_and(|own| own.eq_ignore_ascii_case(&letter))
    })
}
