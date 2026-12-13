//! The modules the save has visited into the story's `visited`. The save
//! has no template names and no placement numbers, so each saved object is
//! matched with a placement of kjk's install, kind by kind.
//!
//! - An object matches a placement only if both have the same kind and the
//!   same tag, ignoring case.
//! - Doors, placeables and triggers do not move. A match also needs the
//!   same place on the ground, within `STILL_M`. The height is left out,
//!   because kjk may set an object on the floor below it. When two
//!   placements tie, the nearer bearing and then the earlier placement
//!   decide.
//! - A creature matches a placement only if its appearance and its
//!   conversation are the placement's. Among those, saved creatures and
//!   placements are paired so that the total distance is the smallest, with
//!   no pair further apart than `REACH_M`.
//! - Body bags are not placements.
//!
//! The matching of a module is trusted when at least `TRUSTED` of its
//! saved doors and placeables match. A saved object whose tag no placement
//! of its kind has was made by a script, such as the air taxis of Nar
//! Shaddaa, so it is left out of that count.

use std::collections::{BTreeMap, BTreeSet};

use fmt_odyssey::save::{AreaObject, AreaState, Creature, ModuleArchive};
use saves::story::{MOVED_M, OriginKey, StoryCreature, StoryModule, StoryPlacement, TURNED_DEG};
use sim::module::ObjectKind;
use sim::{lock, look};

use crate::characters::{in_combat, story_locals};
use crate::install::{Install, ModuleFacts, Placed};
use crate::report::{Fact, Report};

/// How far (metres, along the ground) a saved door, placeable or trigger
/// may stand from its placement.
pub const STILL_M: f32 = 0.05;
/// How far (metres) a saved creature may stand from its placement.
pub const REACH_M: f32 = 20.0;
/// The fraction of a module's saved doors and placeables that must match
/// for its destroyed placements to be trusted.
pub const TRUSTED: f32 = 0.9;

/// What a module's matching found, beside its story entry.
#[derive(Debug, Default)]
pub(crate) struct Matched {
    pub module: StoryModule,
    /// The doors and placeables saved, and how many of them matched.
    pub saved: usize,
    pub matched: usize,
    /// Facts kjk keeps no story field for yet.
    pub spawned: usize,
    pub contents: usize,
    pub encounters: usize,
    pub stores: usize,
    /// The placements a mod in kjk's install added or changed.
    pub mod_added: usize,
    /// Whether a creature of the party in the module was in a combat
    /// round.
    pub combat: bool,
}

/// Whether a saved placeable is a body bag, which the game makes when a
/// creature dies with items. The games write `GroundPile` 1 on every saved
/// placeable, so it tells nothing.
fn is_bag(object: &AreaObject) -> bool {
    object.raw.int("IsBodyBag").unwrap_or(0) != 0
}

/// A saved door's or placeable's bearing, in degrees.
fn bearing(object: &AreaObject) -> f32 {
    object.raw.float("Bearing").unwrap_or(0.0).to_degrees()
}

/// How far apart two angles in degrees are, 0 to 180.
fn turned(a: f32, b: f32) -> f32 {
    ((a - b + 180.0).rem_euclid(360.0) - 180.0).abs()
}

fn flat(a: [f32; 3], b: [f32; 3]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// The placements of `kind`, by number.
fn of_kind(placements: &[Placed], kind: ObjectKind) -> Vec<usize> {
    (0..placements.len())
        .filter(|&number| placements[number].kind == kind)
        .collect()
}

/// For each of `saved` (doors, placeables or triggers), the placement it
/// matches, if any.
fn match_still(saved: &[&AreaObject], placements: &[Placed], kind: ObjectKind) -> Vec<Option<usize>> {
    let mut free: BTreeSet<usize> = of_kind(placements, kind).into_iter().collect();
    saved
        .iter()
        .map(|object| {
            let tag = object.tag.to_ascii_lowercase();
            let best = free
                .iter()
                .copied()
                .filter(|&number| {
                    let placed = &placements[number];
                    placed.tag == tag && flat(placed.position, object.position) <= STILL_M
                })
                .min_by(|&a, &b| {
                    let off = |number: usize| turned(placements[number].yaw, bearing(object));
                    off(a).total_cmp(&off(b)).then(a.cmp(&b))
                })?;
            free.remove(&best);
            Some(best)
        })
        .collect()
}

/// The facing of a saved creature, in degrees from +X.
pub(crate) fn facing(creature: &Creature) -> f32 {
    let [x, y, _] = creature.orientation;
    sim::math::atan2_deg(y, x)
}

/// For each of `saved` creatures, the creature placement it matches, if
/// any: the pairing of the smallest total distance among the pairs of the
/// same tag, appearance and conversation that stand within `REACH_M`.
fn match_creatures(saved: &[&Creature], placements: &[Placed]) -> Vec<Option<usize>> {
    let free = of_kind(placements, ObjectKind::Creature);
    let fits = |creature: &Creature, placed: &Placed| {
        let appearance = creature
            .raw
            .int("Appearance_Type")
            .and_then(|value| u16::try_from(value).ok());
        let conversation = creature
            .raw
            .resref("Conversation")
            .unwrap_or(String::new())
            .to_ascii_lowercase();
        placed.tag == creature.tag.to_ascii_lowercase()
            && (placed.appearance.is_none() || placed.appearance == appearance)
            && placed.conversation == conversation
    };
    // Each tag pairs on its own, as an assignment problem.
    let mut out = vec![None; saved.len()];
    let mut tags: BTreeMap<String, (Vec<usize>, Vec<usize>)> = BTreeMap::new();
    for (at, creature) in saved.iter().enumerate() {
        tags.entry(creature.tag.to_ascii_lowercase()).or_default().0.push(at);
    }
    for &number in &free {
        if let Some(group) = tags.get_mut(&placements[number].tag) {
            group.1.push(number);
        }
    }
    for (rows, columns) in tags.values() {
        if columns.is_empty() {
            continue;
        }
        let cost: Vec<Vec<Option<f32>>> = rows
            .iter()
            .map(|&at| {
                columns
                    .iter()
                    .map(|&number| {
                        let placed = &placements[number];
                        let apart = flat(saved[at].position, placed.position);
                        (fits(saved[at], placed) && apart <= REACH_M).then_some(apart)
                    })
                    .collect()
            })
            .collect();
        for (row, column) in assign(&cost).into_iter().enumerate() {
            out[rows[row]] = column.map(|column| columns[column]);
        }
    }
    out
}

/// The assignment of rows to columns that pairs the most rows, and among
/// those the one of the smallest total cost, where `None` forbids a pair.
/// The Hungarian method, with a forbidden pair costing more than any
/// pairing of allowed ones.
fn assign(cost: &[Vec<Option<f32>>]) -> Vec<Option<usize>> {
    let rows = cost.len();
    let columns = cost.first().map_or(0, Vec::len);
    if rows == 0 || columns == 0 {
        return vec![None; rows];
    }
    // Square, with dummy rows or columns at the forbidden cost.
    let size = rows.max(columns);
    let most = cost
        .iter()
        .flatten()
        .flatten()
        .fold(0.0f64, |most, &value| most.max(f64::from(value)));
    let forbidden = (most + 1.0) * size as f64 + 1.0;
    let at = |row: usize, column: usize| -> f64 {
        match cost.get(row).and_then(|row| row.get(column)) {
            Some(Some(value)) => f64::from(*value),
            _ => forbidden,
        }
    };
    // Potentials and the row matched to each column, 1-based, with 0 the
    // free one.
    let (mut u, mut v) = (vec![0.0f64; size + 1], vec![0.0f64; size + 1]);
    let mut matched = vec![0usize; size + 1];
    let mut way = vec![0usize; size + 1];
    for row in 1..=size {
        matched[0] = row;
        let mut column0 = 0;
        let mut least = vec![f64::INFINITY; size + 1];
        let mut used = vec![false; size + 1];
        loop {
            used[column0] = true;
            let row0 = matched[column0];
            let (mut delta, mut column1) = (f64::INFINITY, 0);
            for column in 1..=size {
                if used[column] {
                    continue;
                }
                let reduced = at(row0 - 1, column - 1) - u[row0] - v[column];
                if reduced < least[column] {
                    least[column] = reduced;
                    way[column] = column0;
                }
                if least[column] < delta {
                    delta = least[column];
                    column1 = column;
                }
            }
            for column in 0..=size {
                if used[column] {
                    u[matched[column]] += delta;
                    v[column] -= delta;
                } else {
                    least[column] -= delta;
                }
            }
            column0 = column1;
            if matched[column0] == 0 {
                break;
            }
        }
        loop {
            let column1 = way[column0];
            matched[column0] = matched[column1];
            column0 = column1;
            if column0 == 0 {
                break;
            }
        }
    }
    let mut out = vec![None; rows];
    for column in 1..=size {
        let row = matched[column];
        if row >= 1 && row <= rows && column <= columns && cost[row - 1][column - 1].is_some() {
            out[row - 1] = Some(column - 1);
        }
    }
    out
}

/// A placement's key, as a story names it.
fn key(number: usize, placed: &Placed) -> OriginKey {
    OriginKey {
        index: number as u32,
        template: placed.template.clone(),
        kind: placed.kind.name().to_string(),
        tag: placed.tag.clone(),
    }
}

/// The story entry of a module, its saved `archive` matched with the
/// install's `facts`. `here` is set for the module the party is in, with
/// the tags of the party's creatures, which the matching leaves alone.
pub(crate) fn module(
    archive: &ModuleArchive,
    git: &AreaState,
    facts: &ModuleFacts,
    install: &Install,
    here: Option<&[String]>,
) -> Matched {
    let placements = &facts.placements;
    let mut out = Matched {
        module: StoryModule {
            spawns_ran: true,
            roster: placements
                .iter()
                .map(|placed| StoryPlacement {
                    kind: placed.kind.name().to_string(),
                    template: placed.template.clone(),
                    tag: placed.tag.clone(),
                })
                .collect(),
            module_locals: archive
                .info
                .as_ref()
                .map_or(Vec::new(), |info| story_locals(&info.locals, install)),
            area_locals: story_locals(&git.locals, install),
            ..StoryModule::default()
        },
        ..Matched::default()
    };
    let party = here.unwrap_or(&[]);
    // The saved objects of each kind and the placement each matches.
    let doors: Vec<&AreaObject> = git.doors.iter().collect();
    let placeables: Vec<&AreaObject> = git.placeables.iter().filter(|object| !is_bag(object)).collect();
    let triggers: Vec<&AreaObject> = git.triggers.iter().collect();
    let creatures: Vec<&Creature> = git.creatures.iter().collect();
    let door_matches = match_still(&doors, placements, ObjectKind::Door);
    let placeable_matches = match_still(&placeables, placements, ObjectKind::Placeable);
    let trigger_matches = match_still(&triggers, placements, ObjectKind::Trigger);
    let creature_matches = match_creatures(&creatures, placements);
    // The score counts the saved objects whose tag the module places.
    let placed_tags: BTreeSet<(ObjectKind, &str)> = placements
        .iter()
        .map(|placed| (placed.kind, placed.tag.as_str()))
        .collect();
    let placed_tag = |kind: ObjectKind, object: &&AreaObject| {
        placed_tags.contains(&(kind, object.tag.to_ascii_lowercase().as_str()))
    };
    out.saved = doors.iter().filter(|door| placed_tag(ObjectKind::Door, door)).count()
        + placeables
            .iter()
            .filter(|placeable| placed_tag(ObjectKind::Placeable, placeable))
            .count();
    out.matched = door_matches.iter().chain(&placeable_matches).flatten().count();
    let trusted = out.saved == 0 || out.matched as f32 >= TRUSTED * out.saved as f32;
    // What became of each placement: matched and gone, or matched and
    // still there.
    let mut found = vec![false; placements.len()];
    let mut gone = vec![false; placements.len()];
    let keep_locals = |number: usize, locals: &fmt_odyssey::save::Locals, out: &mut Matched| {
        let key = key(number, &placements[number]);
        for (kind, index, value) in story_locals(locals, install) {
            out.module.locals.push((key.clone(), kind, index, value));
        }
    };
    for (objects, matches) in [(&doors, &door_matches), (&placeables, &placeable_matches)] {
        for (object, number) in objects.iter().zip(matches) {
            let Some(number) = *number else {
                continue;
            };
            found[number] = true;
            let placed = &placements[number];
            if object.current_hp.is_some_and(|hp| hp <= 0) {
                gone[number] = true;
                continue;
            }
            let state = if placed.kind == ObjectKind::Door {
                object.raw.int("OpenState").unwrap_or(0).clamp(0, 2) as u8
            } else if object.raw.int("Open").unwrap_or(0) != 0 {
                look::OPEN
            } else if placed.state == look::OPEN {
                look::CLOSED
            } else {
                placed.state
            };
            let locked = object.raw.int("Locked").unwrap_or(0) != 0;
            let lock = match (locked, placed.locked) {
                (true, false) => lock::LOCKED,
                (false, true) => lock::UNLOCKED,
                _ => lock::PLACED,
            };
            if state != placed.state || lock != lock::PLACED {
                out.module.doors.push((key(number, placed), state, lock));
            }
            keep_locals(number, &object.locals, &mut out);
            if placed.kind == ObjectKind::Placeable && !object.items.is_empty() {
                out.contents += 1;
            }
        }
    }
    for (object, number) in triggers.iter().zip(&trigger_matches) {
        if let Some(number) = *number {
            found[number] = true;
            keep_locals(number, &object.locals, &mut out);
        }
    }
    for (creature, number) in creatures.iter().zip(&creature_matches) {
        // Only the party's own fights count. Creatures of a module also
        // fight each other in scenes, such as the duel of two Jedi on the
        // Endar Spire.
        let tag = creature.tag.to_ascii_lowercase();
        if party.contains(&tag) {
            out.combat |= in_combat(&creature.raw);
        }
        let Some(number) = *number else {
            if !party.contains(&tag) {
                out.spawned += 1;
            }
            continue;
        };
        found[number] = true;
        let placed = &placements[number];
        if creature.current_hp() <= 0 {
            gone[number] = true;
            continue;
        }
        keep_locals(number, &creature.locals, &mut out);
        if here.is_some()
            && !party.contains(&placed.tag)
            && let Some(changed) = changed(creature, placed, key(number, placed))
        {
            out.module.creatures.push(changed);
        }
    }
    out.spawned += placeable_matches.iter().filter(|number| number.is_none()).count();
    out.encounters = git.encounters.len();
    out.stores = git.stores.iter().filter(|store| !store.items.is_empty()).count();
    // A placement nothing matched is destroyed, but not one of a kind the
    // matching leaves alone, one that kjk or a mod in kjk's install added,
    // or one of the party's own creatures.
    for (number, placed) in placements.iter().enumerate() {
        out.mod_added += usize::from(placed.mod_added);
        let matchable = matches!(
            placed.kind,
            ObjectKind::Creature | ObjectKind::Door | ObjectKind::Placeable | ObjectKind::Trigger
        );
        let destroyed = gone[number] || (matchable && !found[number]);
        let spared = placed.kjk_added || placed.mod_added || party.contains(&placed.tag);
        // When too few doors and placeables matched, the matching cannot
        // tell a destroyed placement from one it failed to find.
        if trusted && destroyed && !spared {
            out.module.destroyed.push(key(number, placed));
        }
    }
    out
}

/// How a living creature of the module the party is in differs from its
/// placement, if it does: moved, turned, hurt or put in another faction.
fn changed(creature: &Creature, placed: &Placed, key: OriginKey) -> Option<StoryCreature> {
    let feet = creature.position;
    let moved = flat(feet, placed.position) > MOVED_M;
    // As a short angle keeps it, so a story written again reads the same.
    let facing = sim::math::short_to_degrees(sim::math::degrees_to_short(facing(creature)));
    let turned = turned(facing, placed.yaw) > TURNED_DEG;
    let hurt = creature.current_hp() < creature.hit_points.max;
    let faction = creature
        .raw
        .int("FactionID")
        .and_then(|faction| u8::try_from(faction).ok())
        .filter(|&faction| placed.faction.is_some_and(|placed| placed != faction));
    let out = StoryCreature {
        key,
        at: (moved || turned).then(|| (feet.map(|metres| (metres * 1000.0).round() / 1000.0), facing)),
        hp: hurt.then(|| (creature.current_hp().clamp(1, i64::from(u16::MAX)) * 100) as i32),
        faction,
    };
    (out.at.is_some() || out.hp.is_some() || out.faction.is_some()).then_some(out)
}

/// Pushes the report's facts of a module's matching.
pub(crate) fn report_module(name: &str, matched: &Matched, report: &mut Report) {
    if matched.saved > 0 && (matched.matched as f32) < TRUSTED * matched.saved as f32 {
        report.push(Fact::PartlyReset {
            module: name.to_string(),
            matched: matched.matched,
            saved: matched.saved,
        });
    }
    if matched.mod_added > 0 {
        report.push(Fact::ModPlacements {
            module: name.to_string(),
            count: matched.mod_added,
        });
    }
}
