//! The rows of the clothes: every look of every garment on the usual man and
//! the usual woman, and once for each garment what it carries, how it is cut,
//! where its bones rest and where the plates on its helper joints lie.

use std::collections::BTreeMap;
use std::sync::Arc;

use asset_odyssey::creature::{CreatureLook, resolve_appearance};
use character_gen::people::Person;
use fmt_odyssey::ResType;
use fmt_odyssey::gff::Gff;
use serde_json::{Map, Value, json};

use super::cuts::{Stroke, Subject};
use super::weapons::{CLIPS, carried};
use super::{
    BODY_MOST, Found, OUTFIT, OUTFIT_BYTES, OUTFIT_COLOUR, OUTFIT_MAPS, Row, Shop, Sides, budget,
    items, mm, patiently, pictures, round, side_by_side,
};
use crate::remade::{Asked, Remade, is_garment, make};
use crate::stow_sweep::{WEAPONS, Weapon, clips, firm};

/// The man and the woman: the letter in the names of the outfits, the gender,
/// and the rows of `appearance.2da` of KOTOR 1 (Carth and Bastila) and of
/// KOTOR 2 (the usual player bodies).
const PEOPLE: [(&str, &str, usize, usize); 2] = [("m", "male", 6, 137), ("f", "female", 4, 92)];

/// The limbs that are cut, and the name of each cut in the file.
const LIMBS: [(&str, &str); 4] = [
    ("arm", "upper arm right"),
    ("forearm", "forearm left"),
    ("leg", "thigh left"),
    ("lower leg", "shin right"),
];

/// Cuts of a lightsaber through the whole body: from the shoulder to the hip,
/// from the head down between the legs, across the waist, and from each shoulder
/// down through the leg below it.
const WHOLE: [(&str, Stroke); 6] = [
    ("body from shoulder to hip", through("belly", 0.9, 0.0)),
    ("body from hip to shoulder", through("belly", 0.9, 3.0)),
    ("body from head to leg", through("belly", 1.45, 0.3)),
    ("waist", through("belly", 0.15, 0.6)),
    ("left side of the body", through("thigh left", 1.5, 1.57)),
    ("right side of the body", through("thigh right", 1.5, 1.57)),
];

const fn through(part: &'static str, lean: f32, around: f32) -> Stroke {
    Stroke {
        part,
        place: 0.5,
        lean,
        around,
        whole: true,
    }
}

/// Where the game cuts a limb when the blade does not tell it
/// (`ragdolls::build_blade_slice_plane`), and a usual lean of the plane.
const PLACE: f32 = 0.42;
const LEAN: f32 = 0.15;

/// The largest hole in a closed end, in square metres, and the longest piece of
/// an edge without a closed end, in metres.
const HOLE: f32 = 0.5e-4;
const BARE: f32 = 0.01;

/// How much of a closed end may reach from one arm, leg or loose piece to
/// another one, in square metres.
const STRETCHED: f32 = 1.0e-4;

/// How much of the clothes may not move with their own loose piece of the body
/// after a cut, in square metres.
const ADRIFT: f32 = 5.0e-4;

/// How much of the edge of a garment may leave its closed end when the body falls
/// apart, in metres. The line between two pieces is not exact.
const PARTED: f32 = 0.05;

/// The usual person of the side `side`, without sliders.
fn person(shop: &Shop, side: usize, look: &CreatureLook) -> Person {
    Person {
        game: shop.game.into(),
        body: look.plain_body.clone().unwrap_or_else(String::new),
        gender: PEOPLE[side].1.into(),
        head: None,
        character: None,
    }
}

/// How a person looks who wears the item `item`, when the original game shows
/// it as the model `model`. The usual person comes first. Another row of
/// `appearance.2da` steps in when that person has another model for the item.
fn look(shop: &Shop, item: &str, side: usize, model: &str) -> Result<CreatureLook, String> {
    let usual = match shop.game {
        "k1" => PEOPLE[side].2,
        _ => PEOPLE[side].3,
    };
    shop.with_item(item, |source, tables| {
        let file = source
            .read(item, ResType::UTI)
            .and_then(|bytes| Gff::parse(&bytes).ok())
            .ok_or(format!("the item {item} cannot be read"))?;
        let base = (file.root.int("BaseItem")).and_then(|base| usize::try_from(base).ok());
        let letter = base
            .and_then(|base| tables.get(source, "baseitems")?.text(base, "bodyvar"))
            .filter(|letter| !letter.is_empty())
            .ok_or(format!("the item {item} is not worn on the body"))?;
        let rows = (tables.get(source, "appearance")).ok_or("there is no appearance.2da")?;
        let column = format!("model{}", letter.to_ascii_lowercase());
        let shows = |row: &usize| {
            (rows.resref(*row, &column)).is_some_and(|own| own.eq_ignore_ascii_case(model))
        };
        let row = std::iter::once(usual)
            .chain(0..rows.cells.len())
            .find(shows)
            .ok_or(format!("nobody wears {item} as the model {model}"))?;
        resolve_appearance(source, row as u32, Some(item.to_string()), tables)
            .map_err(|why| format!("{item} cannot be worn: {why:?}"))
    })?
}

/// One row on one side.
struct Worn {
    found: Found,
    /// The name of its outfit, and what makes the body with it again.
    outfit: Option<(String, Person, Asked)>,
}

fn wear(shop: &Shop, row: &Row, side: usize) -> Worn {
    let mut found = Found::default();
    let outfit = match dress(shop, row, side, &mut found) {
        Ok(Some(outfit)) => Some(outfit),
        Ok(None) => {
            found = Found::missing();
            None
        }
        Err(why) => {
            found.wrong(why);
            None
        }
    };
    Worn { found, outfit }
}

fn dress(
    shop: &Shop,
    row: &Row,
    side: usize,
    found: &mut Found,
) -> Result<Option<(String, Person, Asked)>, String> {
    let texture = (row.places.iter())
        .find(|(game, _)| game == shop.game)
        .and_then(|(_, texture)| texture.as_i64())
        .ok_or("the row names no texture")?;
    // A row for one gender alone has one model.
    let model = match (row.models.as_slice(), side) {
        ([man, _], 0) => man,
        ([_, woman] | [woman], 1) => woman,
        _ => return Ok(None),
    };
    let mut usual = None;
    let mut worn = Map::new();
    for item in items(row, shop.game) {
        let own = match look(shop, item, side, model) {
            Ok(own) => own,
            Err(why) => {
                found.wrong(why);
                continue;
            }
        };
        // KOTOR shows the first texture when the one of the item does not exist.
        let shown = (own.body_texture.as_deref())
            .is_some_and(|name| name.ends_with(&format!("{texture:02}")));
        if own.variation != texture && !shown {
            found.wrong(format!(
                "the item {item} has the texture {}, and the row has {texture}",
                own.variation
            ));
            continue;
        }
        worn.insert(item.to_string(), own.appearance.into());
        usual.get_or_insert(own);
    }
    let look = usual.ok_or("no item of the row can be worn")?;
    let person = person(shop, side, &look);
    let asked = Asked::of(&look).ok_or("the person has no plain body")?;
    let Some(body) = patiently(|| make(shop.resolver, &person, &asked))? else {
        return Ok(None);
    };
    found.fact("rows of appearance.2da", worn);

    let garment = &body.worn.first().ok_or("the body wears nothing")?.garment;
    let info = &garment.file.info;
    let wanted = format!("kotor_{}_{}", row.design, PEOPLE[side].0);
    if !info.name.eq_ignore_ascii_case(&wanted) {
        found.wrong(format!("it wears {}, and the row is {wanted}", info.name));
    }
    let look = &body.worn[0].look;
    if !(info.looks.iter()).any(|own| own.name.eq_ignore_ascii_case(look)) {
        found.wrong(format!("{} has no look {look:?}", info.name));
    }
    found.fact("outfit", info.name.as_str());
    found.fact("look", look.as_str());
    for ending in ["kjkgear", "mpfbm", "kjkphys"] {
        let file = format!("mpfb_gear/{}.{ending}", info.name.to_ascii_lowercase());
        if let Some((_, place)) = shop.resolver.mod_location(&file) {
            Shop::note(found, &place);
        }
    }
    for ending in ["", "_lod1", "_lod2"] {
        let file = format!("{}{ending}", info.model);
        if !shop.note_model(found, &file) {
            found.wrong(format!("the model {file} was not found"));
        }
    }

    let count = |level: &character_gen::person::Dressed, all: bool| -> usize {
        (level.ir.meshes.iter())
            .filter(|mesh| all || is_garment(&level.ir.nodes[mesh.node].name))
            .map(|mesh| mesh.indices.len() / 3)
            .sum()
    };
    let own: Vec<usize> = body
        .levels
        .iter()
        .map(|level| count(level, false))
        .collect();
    let all: Vec<usize> = body.levels.iter().map(|level| count(level, true)).collect();
    budget(found, "the garment", &own, &OUTFIT);
    for (level, (count, most)) in all.iter().zip(BODY_MOST).enumerate() {
        if *count > most {
            found.wrong(format!(
                "the body has {count} triangles at level {level}, and the limit is {most}"
            ));
        }
    }
    found.fact("triangles", json!(own));
    found.fact("triangles with the body", json!(all));

    let mut bytes = Vec::new();
    for (level, dressed) in body.levels.iter().enumerate() {
        let mut names: Vec<&str> = (dressed.ir.meshes.iter())
            .filter(|mesh| is_garment(&dressed.ir.nodes[mesh.node].name))
            .filter_map(|mesh| mesh.texture.as_deref())
            .collect();
        names.sort_unstable();
        names.dedup();
        if names.is_empty() {
            found.wrong(format!("the garment has no texture at level {level}"));
        }
        let most = Sides {
            colour: OUTFIT_COLOUR[level.min(2)],
            maps: OUTFIT_MAPS[level.min(2)],
        };
        let own: u64 = (names.iter())
            .map(|name| pictures(shop, found, name, &most))
            .sum();
        bytes.push(own);
        if own > OUTFIT_BYTES {
            found.wrong(format!(
                "the textures of level {level} need {:.1} MB, and the limit is {:.0} MB",
                own as f64 / 1e6,
                OUTFIT_BYTES as f64 / 1e6
            ));
        }
        for note in &dressed.notes {
            found.wrong(note.as_str());
        }
    }
    found.fact("bytes of the textures", json!(bytes));
    Ok(Some((info.name.clone(), person, asked)))
}

/// What does not change with the look of an outfit.
#[derive(Default, Clone)]
struct Shape {
    wrong: Vec<String>,
    facts: Map<String, Value>,
}

/// Carries the usual weapons on the outfit, and cuts its limbs.
fn shape(shop: &Shop, weapons: &[Weapon], body: &Remade) -> Result<Shape, String> {
    let mut shape = Shape::default();
    let ir = &body.levels[0].ir;
    let names: Vec<String> = CLIPS.iter().map(ToString::to_string).collect();
    let clips = clips(shop.discovery, shop.resolver, ir, &names)?;
    let mut places = Map::new();
    let firm = firm(body);
    for (weapon, measured) in weapons
        .iter()
        .zip(carried((ir, firm.as_ref()), weapons, &clips))
    {
        let (facts, wrong) = measured;
        shape.wrong.extend(wrong);
        places.insert(weapon.label.clone(), facts);
    }
    shape.facts.insert("carries".into(), places.into());

    let (rests, wrong) = super::rests::check(shop, body)?;
    shape.wrong.extend(wrong);
    shape.facts.insert("bones at rest".into(), rests.into());

    let (joints, wrong) = super::joints::check(shop, body)?;
    shape.wrong.extend(wrong);
    if !joints.is_empty() {
        shape.facts.insert("helper joints".into(), joints.into());
    }

    let (_, worlds) = clips[0].pose(ir, 0.0);
    let subject = Subject::new(body, &worlds)?;
    let mut cuts = Map::new();
    let limbs = LIMBS.map(|(name, part)| {
        let stroke = Stroke {
            part,
            place: PLACE,
            lean: LEAN,
            around: 0.6,
            whole: false,
        };
        (name, stroke)
    });
    for (name, stroke) in limbs.into_iter().chain(WHOLE) {
        let Some(cut) = subject.cut(stroke)? else {
            shape.wrong.push(format!("the {name} cannot be cut off"));
            continue;
        };
        if cut.hole > HOLE {
            shape.wrong.push(format!(
                "a hole of {:.1} square centimetres is in the cut {name}",
                cut.hole * 1e4
            ));
        }
        if cut.stretched > STRETCHED {
            shape.wrong.push(format!(
                "{:.0} square centimetres of the end of the cut {name} are pulled out between two parts",
                cut.stretched * 1e4
            ));
        }
        if cut.adrift > ADRIFT {
            shape.wrong.push(format!(
                "{:.0} square centimetres of the clothes do not stay with their piece of the body after the cut {name}",
                cut.adrift * 1e4
            ));
        }
        for end in cut.ends.iter().filter(|end| end.parted > PARTED) {
            shape.wrong.push(format!(
                "{:.0} mm of the edge of {} leave their closed end after the cut {name}",
                end.parted * 1e3,
                end.name
            ));
        }
        for end in cut.ends.iter().filter(|end| end.bare > BARE) {
            shape.wrong.push(format!(
                "{:.0} mm of the edge of {} have no closed end in the cut {name}",
                end.bare * 1e3,
                end.name
            ));
        }
        let off = cut.ends.iter().map(|end| end.off).fold(0.0, f32::max);
        let [rim, bent] = [0, 1].map(|which| -> f32 {
            (cut.ends.iter())
                .map(|end| [end.rim, end.bent][which])
                .sum()
        });
        cuts.insert(
            name.into(),
            json!({
                "closed square cm": round(f64::from(cut.area) * 1e4),
                "hole square cm": round(f64::from(cut.hole) * 1e4),
                "pulled out square cm": round(f64::from(cut.stretched) * 1e4),
                "adrift square cm": round(f64::from(cut.adrift) * 1e4),
                "edge without an end mm": mm(cut.ends.iter().map(|end| end.bare).sum()),
                "edge apart from its end mm": mm(cut.ends.iter().map(|end| end.parted).sum()),
                "edge off the plane mm": mm(off),
                "edge off the plane percent": round(f64::from(bent / rim.max(1e-6)) * 100.0),
                "plane moved mm": mm(cut.moved),
                "plane turned degrees": round(f64::from(cut.turned)),
            }),
        );
    }
    shape.facts.insert("cuts".into(), cuts.into());
    Ok(shape)
}

pub(super) fn check(
    shop: &Shop,
    rows: &[&Row],
    threads: usize,
) -> Result<BTreeMap<String, Found>, String> {
    let jobs: Vec<(&Row, usize)> = (rows.iter())
        .flat_map(|row| {
            let sides = if row.models.len() == 1 { 1..2 } else { 0..2 };
            sides.map(|side| (*row, side))
        })
        .collect();
    let worn = side_by_side(threads, &jobs, |(row, side)| wear(shop, row, *side))?;

    // The looks of an outfit have the same form.
    let outfits: BTreeMap<&str, (&Person, &Asked)> = (worn.iter())
        .filter_map(|worn| worn.outfit.as_ref())
        .map(|(name, person, asked)| (name.as_str(), (person, asked)))
        .collect();
    let mut weapons = Vec::new();
    if !outfits.is_empty() {
        for one in WEAPONS {
            weapons.extend(Weapon::read(shop.resolver, one)?);
        }
    }
    let outfits: Vec<(&str, (&Person, &Asked))> = outfits.into_iter().collect();
    let shapes = side_by_side(threads, &outfits, |(_, (person, asked))| {
        patiently(|| make(shop.resolver, person, asked))
            .and_then(|body: Option<Arc<Remade>>| body.ok_or("the body is gone".into()))
            .and_then(|body| shape(shop, &weapons, &body))
            .unwrap_or_else(|why| Shape {
                wrong: vec![why],
                facts: Map::new(),
            })
    })?;
    let shapes: BTreeMap<&str, Shape> = (outfits.iter().map(|(name, _)| *name))
        .zip(shapes)
        .collect();

    let mut all: BTreeMap<String, Found> = BTreeMap::new();
    let mut lacking: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for ((row, side), one) in jobs.iter().zip(&worn) {
        let who = ["man", "woman"][*side];
        let whole = all.entry(row.row.clone()).or_default();
        if one.found.missing {
            lacking.entry(&row.row).or_default().push(who);
            continue;
        }
        let shape = (one.outfit.as_ref())
            .and_then(|(name, ..)| shapes.get(name.as_str()))
            .cloned()
            .unwrap_or_else(Shape::default);
        for fault in one.found.wrong.iter().chain(&shape.wrong) {
            whole.wrong(format!("{who}: {fault}"));
        }
        let mut facts = one.found.facts.clone();
        facts.extend(shape.facts);
        whole.newest = whole.newest.max(one.found.newest);
        whole.fact(who, facts);
    }
    // A row is finished only when each of its people has the garment.
    for (row, who) in lacking {
        if let Some(whole) = all.get_mut(row) {
            whole.missing = true;
            whole.fact("nothing for", json!(who));
        }
    }
    Ok(all)
}
