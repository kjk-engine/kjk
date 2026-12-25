//! The rows of the weapons and masks: the model against the one of the game,
//! in the hand, and carried on the usual man and the usual woman.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use asset_odyssey::creature::{item_model_with, lightsaber};
use asset_odyssey::model::ModelIr;
use bevy::prelude::*;
use character_gen::people::Person;
use fmt_odyssey::ResType;
use fmt_odyssey::gff::Gff;
use serde_json::{Map, Value, json};
use vfs::resolver::Resolver;

use super::{
    Found, MASK, Row, Shop, Sides, Triangles, WEAPON, WEAPON_PICTURE, apart, box_of, budget, items,
    mm, patiently, pictures, side_by_side,
};
use crate::remade::{Asked, Remade, make};
use crate::scene::to_mat4;
use crate::stow_fit::Rests;
use crate::stow_sweep::{Clip, Seen, Weapon, clips, marks_of, sweep};
use crate::viewer::Placed;
use crate::weapons::{Held, Stow, arm};

/// The clips in which a weapon is carried here. `kjk stow-check` measures more
/// of them.
pub(super) const CLIPS: [&str; 2] = ["pause1", "walk"];

/// About how many frames of each clip are measured.
const MOMENTS: usize = 12;

/// How deep a weapon may lie in the clothes while a person stands and walks,
/// and how far off them its nearest point may be, in metres. The finished
/// clothes and weapons stayed a little below these numbers on 2026-12-24.
fn limits(stow: Stow) -> (f32, f32) {
    match stow {
        Stow::Hip => (0.005, 0.030),
        Stow::Thigh => (0.012, 0.030),
        Stow::Back => (0.010, 0.030),
        Stow::Staff => (0.013, 0.030),
    }
}

/// How far a mark of the model may be from the one of the game: the place where
/// a blade starts, the place where a shot starts, and any other place, such as
/// the end that rests against the shoulder, in metres. A direction has the
/// length 1.
const BLADE: f32 = 0.00001;
const SHOT: f32 = 0.0002;
const OTHER: f32 = 0.010;

/// How far the sides of the boxes round the whole model and round the part in
/// the hand may be apart, in metres, and half the side of the space that the
/// hand closes around.
const BOX: f32 = 0.002;
const HAND: f32 = 0.04;

/// The same for a mask. It has thickness, which a mask of the original does not
/// have, and it has to clear the noses of all heroes.
const MASK_BOX: f32 = 0.005;

/// Carries `weapons` on the body `ir` through `clips`, and says for each one
/// what was measured and what is wrong with it. `firm` is the body without its
/// loose cloth, when it has some.
pub(super) fn carried(
    (ir, firm): (&ModelIr, Option<&ModelIr>),
    weapons: &[Weapon],
    clips: &[Clip],
) -> Vec<(Value, Vec<String>)> {
    let rests = Rests::cached(ir);
    let seen: Vec<Vec<Option<Seen>>> = (clips.iter())
        .map(|clip| sweep((ir, firm), weapons, clip, rests, clip.every(MOMENTS)))
        .collect();
    (weapons.iter().enumerate())
        .map(|(number, weapon)| {
            let (deep, off) = limits(weapon.stow);
            let mut facts = Map::new();
            let mut wrong = Vec::new();
            for (clip, seen) in clips.iter().zip(&seen) {
                let Some(seen) = &seen[number] else {
                    wrong.push(format!("{} has no place in {}", weapon.label, clip.name));
                    continue;
                };
                if seen.deepest > deep {
                    wrong.push(format!(
                        "{} lies {:.1} mm deep in the clothes in {}, and the limit is {:.0} mm",
                        weapon.label,
                        seen.deepest * 1e3,
                        clip.name,
                        deep * 1e3
                    ));
                }
                if seen.off > off {
                    wrong.push(format!(
                        "{} is {:.1} mm off the clothes in {}, and the limit is {:.0} mm",
                        weapon.label,
                        seen.off * 1e3,
                        clip.name,
                        off * 1e3
                    ));
                }
                facts.insert(
                    clip.name.clone(),
                    json!({"deepest mm": mm(seen.deepest), "off mm": mm(seen.off)}),
                );
            }
            (facts.into(), wrong)
        })
        .collect()
}

/// A weapon as the game puts it into a hand.
struct Ready {
    /// The model without its blades.
    ir: ModelIr,
    held: Held,
    marks: Vec<(String, Vec3)>,
}

fn ready(resolver: &Resolver, name: &str, saber: bool) -> Result<Ready, String> {
    let ir = crate::viewer::model(resolver, name)?.ok_or(format!("there is no model {name}"))?;
    let mut models = vec![Placed::at(ir, [0.0; 3])];
    let mut blades = Vec::new();
    let [held, _] = arm(
        &mut models,
        &mut blades,
        [Some(0), None],
        [Some(saber), None],
        &crate::hilt_stow::plain_sabers(),
        &mut Vec::new(),
    );
    let held = held.ok_or(format!("{name} cannot be held"))?;
    let marks = marks_of(&held, &blades);
    let ir = models.remove(0).ir;
    Ok(Ready { ir, held, marks })
}

/// The triangles of the model `ir` without its effects, in its own space.
fn faces(ir: &ModelIr) -> Vec<[Vec3; 3]> {
    let is_effect = |texture: &str| texture.starts_with("fx_") || texture.starts_with("w_lsabre");
    let mut all = Vec::new();
    for mesh in &ir.meshes {
        if (mesh.texture.as_deref()).is_some_and(is_effect) {
            continue;
        }
        let place = to_mat4(&ir.nodes[mesh.node].world);
        let at = |corner: u32| place.transform_point3(mesh.positions[corner as usize].into());
        all.extend((mesh.indices.as_chunks::<3>().0.iter()).map(|corners| corners.map(at)));
    }
    all
}

/// The corners of what is left of `face` in the space of the hand.
fn in_hand(face: &[Vec3; 3]) -> Vec<Vec3> {
    let mut left = face.to_vec();
    for (axis, way) in [
        (0, 1.0),
        (0, -1.0),
        (1, 1.0),
        (1, -1.0),
        (2, 1.0),
        (2, -1.0),
    ] {
        let past = |at: Vec3| HAND - at[axis] * way;
        let mut next = Vec::with_capacity(left.len() + 1);
        for (number, &from) in left.iter().enumerate() {
            let to = left[(number + 1) % left.len()];
            let (a, b) = (past(from), past(to));
            if a >= 0.0 {
                next.push(from);
            }
            if (a >= 0.0) != (b >= 0.0) {
                next.push(from.lerp(to, a / (a - b)));
            }
        }
        left = next;
        if left.is_empty() {
            break;
        }
    }
    left
}

/// Looks at the textures and the triangles of a model and of its smaller ones.
fn model_facts(shop: &Shop, found: &mut Found, full: &ModelIr, limits: &Triangles) {
    crate::weapon_levels::note(shop.resolver, full);
    let smaller = crate::weapon_levels::of(full);
    let levels: Vec<&ModelIr> = std::iter::once(full)
        .chain(smaller.iter().flat_map(|smaller| smaller.iter()))
        .collect();
    let triangles: Vec<usize> = levels.iter().map(|ir| faces(ir).len()).collect();
    budget(found, "the model", &triangles, limits);
    found.fact("triangles", json!(triangles));
    let mut bytes = Vec::new();
    for (level, ir) in levels.iter().enumerate() {
        let most = WEAPON_PICTURE[level.min(2)];
        let names: BTreeSet<&str> = (ir.meshes.iter())
            .filter_map(|mesh| mesh.texture.as_deref())
            .filter(|name| !name.starts_with("fx_") && !name.starts_with("w_lsabre"))
            .collect();
        if names.is_empty() {
            found.wrong(format!("the model has no texture at level {level}"));
        }
        let most = Sides {
            colour: most,
            maps: Some(most),
        };
        let own: u64 = (names.iter())
            .map(|name| pictures(shop, found, name, &most))
            .sum();
        bytes.push(own);
    }
    found.fact("bytes of the textures", json!(bytes));
}

/// Reads the items of the row: whether they show the model `name`, whether they
/// are lightsabers, and how they are carried. None for the last one when
/// nobody carries them.
fn worn_as(shop: &Shop, found: &mut Found, row: &Row, name: &str) -> (bool, Option<Stow>) {
    let (mut is_saber, mut stow) = (name.contains("sbr_"), None);
    let all = items(row, shop.game);
    for item in &all {
        let read = shop.with_item(item, |source, tables| {
            let model = item_model_with(source, item, tables);
            let saber = lightsaber(source, item, tables).unwrap_or(false);
            let wield = source
                .read(item, ResType::UTI)
                .and_then(|bytes| Gff::parse(&bytes).ok())
                .and_then(|file| usize::try_from(file.root.int("BaseItem")?).ok())
                .and_then(|base| tables.get(source, "baseitems")?.int(base, "weaponwield"));
            (model, saber, wield)
        });
        let (model, saber, wield) = match read {
            Ok(read) => read,
            Err(why) => {
                found.wrong(why);
                continue;
            }
        };
        match model {
            Some(model) if model.eq_ignore_ascii_case(name) => {}
            other => found.wrong(format!(
                "the item {item} shows {}, and the row is {name}",
                other.unwrap_or_else(String::new)
            )),
        }
        is_saber = saber;
        if matches!(row.kind.as_str(), "hilt" | "blaster" | "melee") {
            stow = Some(match (saber, wield) {
                (true, _) => Stow::Hip,
                (_, Some(3)) => Stow::Staff,
                (_, Some(4)) => Stow::Thigh,
                _ => Stow::Back,
            });
        }
    }
    found.fact("items", all.len());
    (is_saber, stow)
}

/// Looks at the model of a row. The weapon comes back when somebody carries it.
fn look(shop: &Shop, row: &Row) -> Result<(Found, Option<Weapon>), String> {
    let mut found = Found::default();
    let name = (row.places.iter())
        .find(|(game, _)| game == shop.game)
        .and_then(|(_, name)| name.as_str())
        .ok_or("the row names no model")?;
    if !shop.note_model(&mut found, name) {
        return Ok((Found::missing(), None));
    }
    let settings = format!("models/{name}.toml");
    if let Some((_, place)) = shop.resolver.mod_location(&settings) {
        Shop::note(&mut found, &place);
    }
    let (is_saber, stow) = worn_as(shop, &mut found, row, name);
    if row.kind == "mask" {
        let read = |resolver: &Resolver| {
            crate::viewer::model(resolver, name)?.ok_or(format!("there is no model {name}"))
        };
        let (new, old) = (read(shop.resolver)?, read(&shop.stock)?);
        model_facts(shop, &mut found, &new, &MASK);
        // The bands of a mask end below the hair, so their length does not count.
        let front = [&old, &new].map(|one| {
            let [mut low, high] = box_of(faces(one).iter().flatten().copied());
            low.y = 0.0;
            [low, high]
        });
        same_box(&mut found, "the mask", front, MASK_BOX);
        return Ok((found, None));
    }
    let new = ready(shop.resolver, name, is_saber)?;
    let old = ready(&shop.stock, name, is_saber)?;
    model_facts(shop, &mut found, &new.ir, &WEAPON);
    let [old_faces, new_faces] = [&old, &new].map(|one| faces(&one.ir));
    let boxes = [&old_faces, &new_faces].map(|all| box_of(all.iter().flatten().copied()));
    same_box(&mut found, "the model", boxes, BOX);
    let grips = [&old_faces, &new_faces].map(|all| box_of(all.iter().flat_map(in_hand)));
    if grips[0][0].x > grips[0][1].x || grips[1][0].x > grips[1][1].x {
        found.wrong("nothing of the model lies in the hand");
    } else {
        let far = apart(grips[0], grips[1]);
        found.fact("in the hand mm", mm(far));
        if far > BOX {
            found.wrong(format!(
                "the part in the hand is {:.1} mm larger or smaller than the original, and the \
                 limit is {:.0} mm",
                far * 1e3,
                BOX * 1e3
            ));
        }
    }
    if old.marks.len() != new.marks.len() {
        found.wrong(format!(
            "the original has {} blades and marks, and the new model has {}",
            old.marks.len(),
            new.marks.len()
        ));
    }
    // Every model has the marks of a gun, but only a gun is aimed and fired.
    let counts = |what: &str| match row.kind.as_str() {
        "blaster" => true,
        "grenade" => false,
        _ => what.starts_with("blade") || what.starts_with("on the back"),
    };
    let mut moved: BTreeMap<&str, f32> = BTreeMap::new();
    let marks = old.marks.iter().zip(&new.marks);
    for ((what, old), (_, new)) in marks.filter(|((what, _), _)| counts(what)) {
        let far = old.distance(*new);
        let (kind, limit) = match what.as_str() {
            what if what.starts_with("blade") => ("blade", BLADE),
            "shots start at" => ("shot", SHOT),
            _ => ("hands, shoulder, sights and back", OTHER),
        };
        let most = moved.entry(kind).or_default();
        *most = most.max(far);
        if far > limit {
            found.wrong(format!(
                "{what}: moved by {:.2} mm, and the limit is {:.2} mm",
                far * 1e3,
                limit * 1e3
            ));
        }
    }
    let moved: Map<String, Value> = (moved.into_iter())
        .map(|(kind, far)| {
            (
                kind.to_string(),
                json!((f64::from(far) * 1e6).round() / 1e3),
            )
        })
        .collect();
    found.fact("moved mm", moved);
    let weapon = stow.map(|stow| Weapon::carried(name, new.held, stow, 0));
    Ok((found, weapon))
}

fn same_box(found: &mut Found, who: &str, [old, new]: [[Vec3; 2]; 2], most: f32) {
    let far = apart(old, new);
    found.fact("box mm", mm(far));
    if far > most {
        found.wrong(format!(
            "the box round {who} is {:.1} mm off the original, and the limit is {:.0} mm",
            far * 1e3,
            most * 1e3
        ));
    }
}

/// The usual man and the usual woman, in their underwear and in the heavy
/// armour of class 9 when the mods have it.
fn wearers(shop: &Shop) -> (Vec<(&'static str, Arc<Remade>)>, Vec<String>) {
    let (mut all, mut wrong) = (Vec::new(), Vec::new());
    for (gender, plain, names) in [
        ("male", "pmbam", ["man in underwear", "man in armor"]),
        ("female", "pfbam", ["woman in underwear", "woman in armor"]),
    ] {
        let person = Person {
            game: shop.game.into(),
            body: plain.into(),
            gender: gender.into(),
            head: None,
            character: None,
        };
        for (armoured, name) in [false, true].into_iter().zip(names) {
            let asked = Asked {
                body: plain.into(),
                letter: if armoured { 'h' } else { 'a' },
                variation: 1,
                armoured,
                shown: None,
            };
            match patiently(|| make(shop.resolver, &person, &asked)) {
                Ok(Some(body)) => all.push((name, body)),
                Ok(None) => {}
                Err(why) => wrong.push(format!("the {name} could not be made: {why}")),
            }
        }
    }
    (all, wrong)
}

pub(super) fn check(
    shop: &Shop,
    rows: &[&Row],
    threads: usize,
) -> Result<BTreeMap<String, Found>, String> {
    let looked = side_by_side(threads, rows, |row| {
        look(shop, row).unwrap_or_else(|why| {
            let mut found = Found::default();
            found.wrong(why);
            (found, None)
        })
    })?;
    let mut all = BTreeMap::new();
    let (mut names, mut weapons) = (Vec::new(), Vec::new());
    for (row, (found, weapon)) in rows.iter().zip(looked) {
        if let Some(weapon) = weapon {
            names.push(row.row.clone());
            weapons.push(weapon);
        }
        all.insert(row.row.clone(), found);
    }
    if weapons.is_empty() {
        return Ok(all);
    }

    // One body and one clip is a job for all weapons together.
    let (wearers, missing) = wearers(shop);
    for name in &names {
        if let Some(found) = all.get_mut(name) {
            missing.iter().for_each(|why| found.wrong(why.as_str()));
        }
    }
    let wanted: Vec<String> = CLIPS.iter().map(ToString::to_string).collect();
    let mut jobs = Vec::new();
    for (who, body) in &wearers {
        let ir = &body.levels[0].ir;
        for clip in clips(shop.discovery, shop.resolver, ir, &wanted)? {
            jobs.push((*who, ir, [clip]));
        }
    }
    let measured = side_by_side(threads, &jobs, |(_, ir, clip)| {
        carried((ir, None), &weapons, clip)
    })?;
    let mut places: Vec<Map<String, Value>> = vec![Map::new(); weapons.len()];
    for ((who, ..), measured) in jobs.iter().zip(measured) {
        for (number, (facts, wrong)) in measured.into_iter().enumerate() {
            let place = places[number].entry(*who).or_insert_with(|| json!({}));
            if let (Some(place), Value::Object(facts)) = (place.as_object_mut(), facts) {
                place.extend(facts);
            }
            if let Some(found) = all.get_mut(&names[number]) {
                for fault in wrong {
                    found.wrong(format!("{who}: {fault}"));
                }
            }
        }
    }
    for (number, facts) in places.into_iter().enumerate() {
        if let Some(found) = all.get_mut(&names[number]) {
            found.fact(
                "carried",
                format!("{:?}", weapons[number].stow).to_lowercase(),
            );
            found.fact("carried on", facts);
        }
    }
    Ok(all)
}
