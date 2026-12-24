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
    /// `bodyvar` of the item in `baseitems.2da`. A second letter `s`, `m` or
    /// `l` names the player bodies of one class (`class_of`). Clothing of
    /// KOTOR 1 has another cut for each class. Anything else behind the first
    /// letter only tells two designs with the same letter apart.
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

/// The class that a player's plain body belongs to: `s` for the slim, `m` for
/// the usual and `l` for the large body, as in `pmbas`, `pmbam` and `pmbal`.
/// None for the body of any other character.
pub fn class_of(plain_body: &str) -> Option<char> {
    let name = plain_body.to_ascii_lowercase();
    let class = (name.strip_prefix("pmba")).or_else(|| name.strip_prefix("pfba"))?;
    let mut letters = class.chars();
    letters
        .next()
        .filter(|class| matches!(class, 's' | 'm' | 'l') && letters.next().is_none())
}

/// Whether the original games show the body `model` on many characters for an
/// item with the letter `letter`, as they show `pfbcm` for light armor. The
/// people of KOTOR 2 wear the clothes of the commoners as their clothing, and
/// these bodies are named `n_commm` and `n_commf`. Any other body belongs to one
/// character. Bastila has clothing of her own, for example, and its body is
/// named `p_bastilabb`.
pub fn is_common(letter: char, model: &str) -> bool {
    let name = model.to_ascii_lowercase();
    let letter = letter.to_ascii_lowercase();
    if letter == 'b' && matches!(name.as_str(), "n_commm" | "n_commf") {
        return true;
    }
    let of_letter = (name
        .strip_prefix("pmb")
        .or_else(|| name.strip_prefix("pfb")))
    .and_then(|rest| rest.strip_prefix(letter));
    matches!(of_letter, Some("" | "s" | "m" | "l"))
}

impl Item {
    /// The class whose bodies alone wear this outfit.
    fn class(&self) -> Option<char> {
        let mut letters = self.letter.chars().skip(1);
        let class = letters.next()?.to_ascii_lowercase();
        (matches!(class, 's' | 'm' | 'l') && letters.next().is_none()).then_some(class)
    }

    fn is_for(&self, game: &str, gender: &str) -> bool {
        self.game.eq_ignore_ascii_case(game) && self.gender.eq_ignore_ascii_case(gender)
    }

    fn shows(&self, letter: char, texture: i64) -> bool {
        self.texture == texture
            && (self.letter.chars().next()).is_some_and(|own| own.eq_ignore_ascii_case(&letter))
    }
}

/// The outfit for an item on the body that is named `plain_body` without
/// armour. An outfit for the class of that body goes before one for everybody.
/// An outfit for another class does not count. The class clothes of KOTOR have
/// one texture, and KOTOR shows it for the items with any other texture too. So
/// does this.
pub fn item_on<'a>(
    all: &'a [Item],
    (game, gender, plain_body): (&str, &str, &str),
    (letter, texture): (char, i64),
) -> Option<&'a Item> {
    let own = class_of(plain_body);
    let find = |class: Option<char>, texture: i64| {
        (all.iter()).find(|item| {
            item.class() == class && item.is_for(game, gender) && item.shows(letter, texture)
        })
    };
    own.and_then(|own| find(Some(own), texture).or_else(|| find(Some(own), 1)))
        .or_else(|| find(None, texture))
}

/// The outfit for an item with the letter `letter` and the texture
/// variation `texture`, whoever wears it. The first one in the list counts.
pub fn item<'a>(
    all: &'a [Item],
    game: &str,
    gender: &str,
    letter: char,
    texture: i64,
) -> Option<&'a Item> {
    (all.iter()).find(|item| item.is_for(game, gender) && item.shows(letter, texture))
}
