//! Who wears the remade clothing. Companions have clothing of their own in the
//! original games and keep it. The bodies that a player can choose show the
//! clothing that everybody shares, and they get the remade one.
//!
//! Both cases go through the real tables of the game that the profile names.

use asset_odyssey::creature::{CreatureLook, resolve_appearance};
use character_gen::people::Person;
use serde_json::{Map, Value, json};

use super::{Found, Shop, patiently};
use crate::remade::{Asked, make};

/// The item that every game calls clothing, and one light armor.
const CLOTHING: &str = "g_a_clothes01";
const ARMOR: [(&str, &str); 2] = [("k1", "g_a_class4001"), ("tsl", "a_light_02")];

/// The companions with clothing of their own: the game, the name of the row in
/// `appearance.2da`, the gender, and the body that the original game shows.
const COMPANIONS: [(&str, &str, &str, &str); 11] = [
    ("k1", "Party_NPC_Bastila", "female", "p_bastilabb"),
    ("k1", "Party_NPC_Cand", "male", "p_candbb"),
    ("k1", "Party_NPC_Carth", "male", "p_carthbb"),
    ("k1", "Party_NPC_Jolee", "male", "p_joleebb"),
    ("k1", "Party_NPC_Juhani", "female", "p_juhanibb"),
    ("k1", "Party_NPC_Mission", "female", "p_missionbb"),
    ("tsl", "Party_NPC_Atton", "male", "p_attonbb"),
    ("tsl", "Party_NPC_Handmaiden", "female", "p_handmaidenbb"),
    ("tsl", "Party_NPC_Mira", "female", "p_mirabb"),
    ("tsl", "Party_NPC_Visas", "female", "p_visasbb"),
    ("tsl", "Party_NPC_Discipile", "male", "p_disciplebb"),
];

/// What the names of the rows of the player's characters start with, and their
/// gender.
const PLAYERS: [(&str, &str); 2] = [("p_mal_", "male"), ("p_fem_", "female")];

/// The rows of `appearance.2da` whose names `wanted` takes.
fn rows(shop: &Shop, wanted: impl Fn(&str) -> bool) -> Result<Vec<(usize, String)>, String> {
    shop.with_item(CLOTHING, |source, tables| {
        let all = (tables.get(source, "appearance")).ok_or("there is no appearance.2da")?;
        Ok((0..all.cells.len())
            .filter_map(|row| Some((row, all.text(row, "label")?.to_ascii_lowercase())))
            .filter(|(_, label)| wanted(label))
            .collect())
    })?
}

fn look(shop: &Shop, row: usize, item: &str) -> Result<CreatureLook, String> {
    shop.with_item(item, |source, tables| {
        resolve_appearance(source, row as u32, Some(item.to_string()), tables)
            .map_err(|why| format!("row {row} cannot wear {item}: {why:?}"))
    })?
}

/// The outfit that the person of `look` gets, and None when the body of the
/// game stays.
fn outfit(shop: &Shop, look: &CreatureLook, gender: &str) -> Result<Option<String>, String> {
    let asked = Asked::of(look).ok_or("the person has no plain body")?;
    let person = Person {
        game: shop.game.into(),
        body: asked.body.clone(),
        gender: gender.into(),
        head: None,
        character: None,
    };
    let made = patiently(|| make(shop.resolver, &person, &asked))?;
    Ok(made.and_then(|body| Some(body.worn.first()?.garment.file.info.name.clone())))
}

/// Every companion keeps the clothing of its own, and wears the light armor
/// that everybody shares.
fn companions(shop: &Shop) -> Found {
    let mut found = Found::default();
    let armor = (ARMOR.iter()).find_map(|(game, item)| (*game == shop.game).then_some(*item));
    let mut seen = Map::new();
    for (_, label, gender, own) in COMPANIONS.iter().filter(|one| one.0 == shop.game) {
        let mut try_one = || -> Result<(), String> {
            let known = rows(shop, |name| name.eq_ignore_ascii_case(label))?;
            let (row, _) = known.first().ok_or("appearance.2da has no such row")?;
            let clothed = look(shop, *row, CLOTHING)?;
            if !clothed.body.eq_ignore_ascii_case(own) {
                return Err(format!(
                    "the game shows {}, and {own} was expected",
                    clothed.body
                ));
            }
            if let Some(outfit) = outfit(shop, &clothed, gender)? {
                return Err(format!("{own} was replaced by {outfit}"));
            }
            let armored = look(shop, *row, armor.ok_or("no armor is known")?)?;
            let armor = outfit(shop, &armored, gender)?;
            seen.insert(
                (*label).into(),
                json!({"clothing": own, "light armor": armor.unwrap_or(armored.body)}),
            );
            Ok(())
        };
        if let Err(why) = try_one() {
            found.wrong(format!("{label}: {why}"));
        }
    }
    found.fact("shown", seen);
    found
}

/// Every body that a player can choose wears the remade clothing. Bodies with
/// the same model for the clothing get the same outfit, so each one is made
/// once.
fn players(shop: &Shop) -> Found {
    let mut found = Found::default();
    let mut seen: Map<String, Value> = Map::new();
    for (start, gender) in PLAYERS {
        let known = match rows(shop, |name| name.starts_with(start)) {
            Ok(known) if !known.is_empty() => known,
            Ok(_) => {
                found.wrong(format!("appearance.2da has no row {start}"));
                continue;
            }
            Err(why) => {
                found.wrong(why);
                continue;
            }
        };
        for (row, label) in known {
            let clothed = match look(shop, row, CLOTHING) {
                Ok(clothed) => clothed,
                Err(why) => {
                    found.wrong(why);
                    continue;
                }
            };
            let shown = clothed.body.to_ascii_lowercase();
            if seen.contains_key(&shown) {
                continue;
            }
            match outfit(shop, &clothed, gender) {
                Ok(Some(outfit)) => {
                    seen.insert(shown, outfit.into());
                }
                Ok(None) => found.wrong(format!("{label} keeps {shown} of the original game")),
                Err(why) => found.wrong(format!("{label}: {why}")),
            }
        }
    }
    found.fact("outfits", seen);
    found
}

/// Both cases with their results. The second one makes bodies, so it runs only
/// when `clothing` is among the rows of the run.
pub(super) fn check(shop: &Shop, clothing: bool) -> Vec<(&'static str, Found)> {
    let mut all = vec![("companions keep clothing of their own", companions(shop))];
    if clothing {
        all.push(("players wear the remade clothing", players(shop)));
    }
    all
}
