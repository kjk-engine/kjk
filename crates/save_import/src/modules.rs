//! The modules the save has visited into the story's `visited`. The save
//! has no template names and no placement numbers, so each saved object is
//! matched with a placement of kjk's install, kind by kind.
//!
//! - An object matches a placement only if both have the same kind and the
//!   same tag, ignoring case.
//! - Doors, placeables, triggers, stores, encounters and waypoints do not
//!   move. They match first with a placement at the same place on the
//!   ground, within `STILL_M`. The height is left out, because kjk may set
//!   an object on the floor below it. When two placements tie, the nearer
//!   facing and then the earlier placement decide. The objects left then
//!   match with the placements left of their tag, the nearest first,
//!   because a mod of the save's game or of kjk's install may have moved
//!   the placement.
//! - A creature matches a placement only if its appearance and its
//!   conversation are the placement's. Among those, saved creatures and
//!   placements are paired so that the total distance is the smallest, with
//!   no pair further apart than `REACH_M`.
//! - Body bags are not placements. kjk makes each again as the remains of
//!   a creature, with the items it held.
//!
//! The matching of a module is trusted when at least `TRUSTED` of its
//! saved doors and placeables match a placement at their place. A saved
//! object whose tag no placement of its kind has was made by a script, such
//! as the air taxis of Nar Shaddaa, so it is left out of that count.
//!
//! A saved object that no placement matches was made by a script. The
//! story keeps it in `spawned`, made again from a template with its tag.
//! A placeable, store or waypoint is kept so only when the matching is
//! trusted. Otherwise it may be a placement the matching failed to find.
//!
//! A mod in kjk's install may have added placements to a module, or
//! changed them. When the save's game had the same mod, those placements
//! are matched like any other, so an enemy the mod added stays dead. When
//! it did not, they never count as destroyed, because the player never met
//! them. The save tells which. The doors, placeables, waypoints, stores and
//! encounters that the mod put where the original game has none
//! (`Placed::mod_placed`) stand in the save at those places when the save's
//! game had the mod's version of the module. At least `HAD_MOD` of them
//! must. Triggers are left out, because many scripts destroy their trigger
//! once it fires. A module where the mod put no such object falls back on
//! the mods' fingerprints: the save's game had the mod's version when it
//! had the mod (`Visit::save_has_mod`). A save's game can have a mod and
//! still keep the original version of a module. That happens when the
//! player visited the module before installing the mod, because the game
//! then loads the module's saved state and never reads the mod's.

use std::collections::BTreeSet;

use fmt_odyssey::gff::GffStruct;
use fmt_odyssey::save::{AreaObject, AreaState, Creature, ModuleArchive};
use saves::story::{
    Flag, MOVED_M, OriginKey, StoryCreature, StoryEncounter, StoryModule, StoryPlacement,
    StorySpawned, TURNED_DEG,
};
use sim::module::ObjectKind;
use sim::{lock, look};

use crate::characters::{in_combat, story_locals};
use crate::flags;
use crate::install::{ModuleFacts, Placed};
use crate::items::Items;
use crate::report::{Fact, Report};
use crate::templates;

/// How far (metres, along the ground) a saved object that does not move
/// may stand from its placement.
pub const STILL_M: f32 = 0.05;
/// How far (metres) a saved creature may stand from its placement.
pub const REACH_M: f32 = 20.0;
/// The fraction of a module's saved doors and placeables that must match
/// for its destroyed placements to be trusted.
pub const TRUSTED: f32 = 0.9;
/// The fraction of the objects that do not move that a mod in kjk's
/// install put where the original game has none, which must stand at their
/// places in the save for the save's game to count as having had the mod's
/// version of the module. Over the public saves, a module of the mod's
/// version shows at least 85% of them, and a module of the original game
/// or of an older version of the mod shows at most 40%.
pub const HAD_MOD: f32 = 0.5;

/// The kinds of objects that do not move and that scripts seldom destroy,
/// whose places tell which version of a module the save's game had.
const STILL_KINDS: [ObjectKind; 5] = [
    ObjectKind::Door,
    ObjectKind::Placeable,
    ObjectKind::Waypoint,
    ObjectKind::Store,
    ObjectKind::Encounter,
];

/// A module of the save, as the import matches it.
pub(crate) struct Visit<'a> {
    pub name: &'a str,
    pub archive: &'a ModuleArchive,
    pub git: &'a AreaState,
    pub facts: &'a ModuleFacts,
    /// Set for the module the party is in, with the tags of the party's
    /// creatures, which the matching leaves alone.
    pub here: Option<&'a [String]>,
    /// The tags of every companion and puppet available. kjk makes them
    /// itself, so none of them is kept as an object that a script made.
    pub companions: &'a [String],
    /// Whether the save's game had the mod that changed the module in kjk's
    /// install, as the mods' fingerprints show it.
    pub save_has_mod: bool,
}

/// What a module's matching found, beside its story entry.
#[derive(Debug, Default)]
pub(crate) struct Matched {
    pub module: StoryModule,
    /// The doors and placeables saved, and how many of them matched.
    pub saved: usize,
    pub matched: usize,
    /// The placements a mod in kjk's install added or changed, which the
    /// save's game did not have, so none counts as destroyed.
    pub mod_spared: usize,
    /// Whether a creature of the party in the module was in a combat
    /// round.
    pub combat: bool,
    /// The tags of objects that scripts made whose template the install
    /// lacks.
    pub unmade: Vec<String>,
    /// The creatures of a module the party has left that were hurt, had
    /// moved or were put in another faction.
    pub left_changed: usize,
    /// The flags that scripts set on creatures of a module the party has
    /// left, which kjk cannot keep.
    pub left_flags: crate::flags::Unkept,
    /// The living creatures that carried items of their own.
    pub creature_items: usize,
    /// The encounters kept that waited to reset.
    pub resetting: usize,
}

/// Whether a saved placeable is a body bag, which the game makes when a
/// creature dies with items. `GroundPile` tells nothing, because the games
/// write it on placeables of every sort.
fn is_bag(object: &AreaObject) -> bool {
    object.raw.int("IsBodyBag").unwrap_or(0) != 0
}

/// Which way a saved object faces, in degrees from +X: a door's or
/// placeable's `Bearing`, and the others' orientation.
fn facing_of(node: &GffStruct) -> f32 {
    match node.float("Bearing") {
        Some(bearing) => bearing.to_degrees(),
        None => sim::math::atan2_deg(
            node.float("YOrientation").unwrap_or(0.0),
            node.float("XOrientation").unwrap_or(1.0),
        ),
    }
}

/// How far apart two angles in degrees are, 0 to 180.
fn turned(a: f32, b: f32) -> f32 {
    ((a - b + 180.0).rem_euclid(360.0) - 180.0).abs()
}

fn flat(a: [f32; 3], b: [f32; 3]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// A place to the millimetre, as a story keeps places, so a story written
/// again after a restore reads the same.
fn mm(at: [f32; 3]) -> [f32; 3] {
    at.map(|metres| (metres * 1000.0).round() / 1000.0)
}

/// A saved object that does not move: its tag, lowercase, its place and
/// its facing in degrees.
struct Still {
    tag: String,
    position: [f32; 3],
    facing: f32,
}

impl Still {
    fn of(object: &AreaObject) -> Still {
        Still {
            tag: object.tag.to_ascii_lowercase(),
            position: object.position,
            facing: facing_of(&object.raw),
        }
    }

    /// A saved waypoint, which the reader keeps only as a GFF struct.
    fn of_node(node: &GffStruct) -> Still {
        Still {
            tag: node.bytes("Tag").map_or(String::new(), |tag| {
                fmt_odyssey::code_page(tag).to_ascii_lowercase()
            }),
            position: crate::install::git_position(node),
            facing: facing_of(node),
        }
    }
}

/// The placements of `kind`, by number.
fn of_kind(placements: &[Placed], kind: ObjectKind) -> Vec<usize> {
    (0..placements.len())
        .filter(|&number| placements[number].kind == kind)
        .collect()
}

/// For each of `saved`, objects of `kind` that do not move, the placement
/// it matches, if any. The first pass matches the objects that stand at
/// their placement's place, by the nearest facing. The second pass matches
/// those left with a placement of their tag that stands somewhere else,
/// the nearest first: a mod of the save's game or of kjk's install moved
/// it.
fn match_still(saved: &[Still], placements: &[Placed], kind: ObjectKind) -> Vec<Option<usize>> {
    let mut free: BTreeSet<usize> = of_kind(placements, kind).into_iter().collect();
    let mut out = vec![None; saved.len()];
    for in_place in [true, false] {
        for (at, object) in saved.iter().enumerate() {
            if out[at].is_some() {
                continue;
            }
            let apart = |number: usize| flat(placements[number].position, object.position);
            let off = |number: usize| match in_place {
                true => turned(placements[number].yaw, object.facing),
                false => apart(number),
            };
            let best = free
                .iter()
                .copied()
                .filter(|&number| {
                    placements[number].tag == object.tag && (!in_place || apart(number) <= STILL_M)
                })
                .min_by(|&a, &b| off(a).total_cmp(&off(b)).then(a.cmp(&b)));
            if let Some(best) = best {
                free.remove(&best);
                out[at] = Some(best);
            }
        }
    }
    out
}

/// Marks in `stands` each placement that the saved object at the same
/// position of `at` matched and stands at the place of.
fn stands_at(
    stands: &mut [bool],
    at: impl Iterator<Item = [f32; 3]>,
    matches: &[Option<usize>],
    placements: &[Placed],
) {
    for (position, number) in at.zip(matches) {
        if let Some(number) = *number
            && flat(placements[number].position, position) <= STILL_M
        {
            stands[number] = true;
        }
    }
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
    let mut tags: std::collections::BTreeMap<String, (Vec<usize>, Vec<usize>)> =
        std::collections::BTreeMap::new();
    for (at, creature) in saved.iter().enumerate() {
        tags.entry(creature.tag.to_ascii_lowercase())
            .or_default()
            .0
            .push(at);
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

/// The story entry of a module of the save, its saved objects matched
/// with the install's placements. `items` brings over the items that
/// containers, stores and objects that scripts made hold.
pub(crate) fn module(visit: &Visit, items: &mut Items, report: &mut Report) -> Matched {
    let install = items.install;
    let git = visit.git;
    let placements = &visit.facts.placements;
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
            module_locals: visit
                .archive
                .info
                .as_ref()
                .map_or(Vec::new(), |info| story_locals(&info.locals, install)),
            area_locals: story_locals(&git.locals, install),
            ..StoryModule::default()
        },
        ..Matched::default()
    };
    let party = visit.here.unwrap_or(&[]);
    // The saved objects of each kind and the placement each matches.
    let doors: Vec<&AreaObject> = git.doors.iter().collect();
    let (bags, placeables): (Vec<&AreaObject>, Vec<&AreaObject>) =
        git.placeables.iter().partition(|object| is_bag(object));
    let triggers: Vec<&AreaObject> = git.triggers.iter().collect();
    let stores: Vec<&AreaObject> = git.stores.iter().collect();
    let encounters: Vec<&AreaObject> = git.encounters.iter().collect();
    let waypoints: Vec<Still> = git
        .raw
        .root
        .list("WaypointList")
        .iter()
        .map(Still::of_node)
        .collect();
    let creatures: Vec<&Creature> = git.creatures.iter().collect();
    let still = |objects: &[&AreaObject], kind: ObjectKind| {
        let saved: Vec<Still> = objects.iter().map(|object| Still::of(object)).collect();
        match_still(&saved, placements, kind)
    };
    let door_matches = still(&doors, ObjectKind::Door);
    let placeable_matches = still(&placeables, ObjectKind::Placeable);
    let trigger_matches = still(&triggers, ObjectKind::Trigger);
    let store_matches = still(&stores, ObjectKind::Store);
    let encounter_matches = still(&encounters, ObjectKind::Encounter);
    let waypoint_matches = match_still(&waypoints, placements, ObjectKind::Waypoint);
    let creature_matches = match_creatures(&creatures, placements);
    // The score counts the saved objects whose tag the module places.
    let placed_tags: BTreeSet<(ObjectKind, &str)> = placements
        .iter()
        .map(|placed| (placed.kind, placed.tag.as_str()))
        .collect();
    let placed_tag = |kind: ObjectKind, object: &&AreaObject| {
        placed_tags.contains(&(kind, object.tag.to_ascii_lowercase().as_str()))
    };
    out.saved = doors
        .iter()
        .filter(|door| placed_tag(ObjectKind::Door, door))
        .count()
        + placeables
            .iter()
            .filter(|placeable| placed_tag(ObjectKind::Placeable, placeable))
            .count();
    // The placements a saved object stands at.
    let mut stands = vec![false; placements.len()];
    for (objects, matches) in [
        (&doors, &door_matches),
        (&placeables, &placeable_matches),
        (&triggers, &trigger_matches),
        (&stores, &store_matches),
        (&encounters, &encounter_matches),
    ] {
        let at = objects.iter().map(|object| object.position);
        stands_at(&mut stands, at, matches, placements);
    }
    let at = waypoints.iter().map(|waypoint| waypoint.position);
    stands_at(&mut stands, at, &waypoint_matches, placements);
    out.matched = (0..placements.len())
        .filter(|&number| {
            stands[number]
                && matches!(
                    placements[number].kind,
                    ObjectKind::Door | ObjectKind::Placeable
                )
        })
        .count();
    let trusted = out.saved == 0 || out.matched as f32 >= TRUSTED * out.saved as f32;
    // Whether the save's game had the version of the module that a mod in
    // kjk's install made.
    let modded: Vec<usize> = (0..placements.len())
        .filter(|&number| {
            placements[number].mod_placed && STILL_KINDS.contains(&placements[number].kind)
        })
        .collect();
    let seen = modded.iter().filter(|&&number| stands[number]).count();
    let had_mod = if modded.is_empty() {
        visit.save_has_mod
    } else {
        seen as f32 >= HAD_MOD * modded.len() as f32
    };
    let mut maker = Maker {
        visit,
        items,
        report,
        out: &mut out,
    };
    // What became of each placement: matched and gone, or matched and
    // still there.
    let mut found = vec![false; placements.len()];
    let mut gone = vec![false; placements.len()];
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
            maker.door_or_placeable(object, number, placed);
        }
    }
    for (object, number) in triggers.iter().zip(&trigger_matches) {
        if let Some(number) = *number {
            found[number] = true;
            maker.keep_locals(number, &object.locals);
        }
    }
    for (object, number) in stores.iter().zip(&store_matches) {
        if let Some(number) = *number {
            maker.keep_locals(number, &object.locals);
            let held = maker.items.held(&[], &object.items, maker.report);
            maker
                .out
                .module
                .stores
                .push((key(number, &placements[number]), held));
        }
    }
    for (object, number) in encounters.iter().zip(&encounter_matches) {
        if let Some(number) = *number
            && let Some(encounter) = encounter(
                object,
                key(number, &placements[number]),
                &placements[number],
            )
        {
            maker.out.resetting += usize::from(encounter.resetting);
            maker.out.module.encounters.push(encounter);
        }
    }
    for (creature, number) in creatures.iter().zip(&creature_matches) {
        let tag = creature.tag.to_ascii_lowercase();
        // Only the party's own fights count. Creatures of a module also
        // fight each other in scenes, such as the duel of two Jedi on the
        // Endar Spire.
        if party.contains(&tag) {
            maker.out.combat |= in_combat(&creature.raw);
        }
        let alive = creature.current_hp() > 0;
        let ours = party.contains(&tag) || visit.companions.contains(&tag);
        if alive && !ours && !creature.items.is_empty() {
            maker.out.creature_items += 1;
        }
        let Some(number) = *number else {
            if alive && !ours {
                maker.made_creature(creature);
            }
            continue;
        };
        found[number] = true;
        let placed = &placements[number];
        if !alive {
            gone[number] = true;
            continue;
        }
        maker.keep_locals(number, &creature.locals);
        if party.contains(&placed.tag) {
            continue;
        }
        if let Some(changed) = changed(creature, placed, key(number, placed)) {
            // kjk keeps how a creature differs from its placement only in
            // the module the party is in.
            if visit.here.is_some() {
                maker.out.module.creatures.push(changed);
            } else {
                let placed_apart =
                    changed.at.is_some() || changed.hp.is_some() || changed.faction.is_some();
                maker.out.left_changed += usize::from(placed_apart);
                maker.out.left_flags.add(&changed.flags);
            }
        }
    }
    // The objects no placement matched, in the order the save has them.
    // When too few doors and placeables matched, an unmatched placeable,
    // store or waypoint may be a placement the matching failed to find.
    for (object, number) in placeables.iter().zip(&placeable_matches) {
        let tag = object.tag.to_ascii_lowercase();
        if trusted && number.is_none() && object.current_hp.is_none_or(|hp| hp > 0) {
            let appearance = object
                .raw
                .int("Appearance")
                .and_then(|row| u16::try_from(row).ok());
            let template = templates::made_object(
                install,
                visit.name,
                ObjectKind::Placeable,
                &tag,
                appearance,
            );
            maker.made_thing(ObjectKind::Placeable, template, object);
        }
    }
    for bag in &bags {
        let appearance = bag
            .raw
            .int("Appearance")
            .and_then(|row| u16::try_from(row).ok());
        let template = sim::remains::bag_template(install.bag_row(appearance));
        maker.made_thing(ObjectKind::Placeable, Some(template), bag);
    }
    for (object, number) in stores.iter().zip(&store_matches) {
        let tag = object.tag.to_ascii_lowercase();
        if trusted && number.is_none() {
            let template =
                templates::made_object(install, visit.name, ObjectKind::Store, &tag, None);
            maker.made_thing(ObjectKind::Store, template, object);
        }
    }
    for (waypoint, number) in waypoints.iter().zip(&waypoint_matches) {
        if trusted && number.is_none() {
            match templates::made_object(
                install,
                visit.name,
                ObjectKind::Waypoint,
                &waypoint.tag,
                None,
            ) {
                Some(template) => maker.out.module.spawned.push(StorySpawned {
                    kind: ObjectKind::Waypoint.name().to_string(),
                    template,
                    tag: waypoint.tag.clone(),
                    position: mm(waypoint.position),
                    facing: waypoint.facing,
                    ..StorySpawned::default()
                }),
                None => maker.out.unmade.push(waypoint.tag.clone()),
            }
        }
    }
    // A placement nothing matched is destroyed, but not one of a kind the
    // matching leaves alone, one that kjk added, one that a mod in kjk's
    // install added when the save's game did not have the mod, or one of
    // the party's own creatures. A companion who left a module with the
    // party is gone from it, so their placement there is destroyed.
    for (number, placed) in placements.iter().enumerate() {
        let mod_spared = placed.mod_added && !had_mod;
        out.mod_spared += usize::from(mod_spared);
        let matchable = matches!(
            placed.kind,
            ObjectKind::Creature | ObjectKind::Door | ObjectKind::Placeable | ObjectKind::Trigger
        );
        let destroyed = gone[number] || (matchable && !found[number]);
        let spared = placed.kjk_added || mod_spared || party.contains(&placed.tag);
        // When too few doors and placeables matched, the matching cannot
        // tell a destroyed placement from one it failed to find.
        if trusted && destroyed && !spared {
            out.module.destroyed.push(key(number, placed));
        }
    }
    out
}

/// What fills a module's story entry, object by object.
struct Maker<'v, 'i, 'x, 'a> {
    visit: &'v Visit<'v>,
    items: &'i mut Items<'x, 'a>,
    report: &'i mut Report,
    out: &'i mut Matched,
}

impl Maker<'_, '_, '_, '_> {
    fn keep_locals(&mut self, number: usize, locals: &fmt_odyssey::save::Locals) {
        let key = key(number, &self.visit.facts.placements[number]);
        for (kind, index, value) in story_locals(locals, self.items.install) {
            self.out
                .module
                .locals
                .push((key.clone(), kind, index, value));
        }
    }

    /// A door or placeable still standing that matched placement `number`:
    /// its state and lock where they differ from the placement's or are not
    /// 0, its locals, and the items a container holds.
    fn door_or_placeable(&mut self, object: &AreaObject, number: usize, placed: &Placed) {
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
        // A kjk story lists every door and placeable whose state or lock is
        // not 0, as placed or not, so the translation lists them the same way.
        if state != placed.state || lock != lock::PLACED || state != 0 {
            self.out
                .module
                .doors
                .push((key(number, placed), state, lock));
        }
        self.keep_locals(number, &object.locals);
        // Every container is kept, an empty one too: it was looted. A
        // placeable a script has made unusable (`HasInventory` 0) still
        // holds the items it lists.
        let container =
            object.raw.int("HasInventory").unwrap_or(0) != 0 || !object.items.is_empty();
        if placed.kind == ObjectKind::Placeable && container {
            let held = self.items.held(&[], &object.items, self.report);
            self.out.module.contents.push((key(number, placed), held));
        }
    }

    /// A living creature that a script made, if the install has a template
    /// with its tag.
    fn made_creature(&mut self, creature: &Creature) {
        let install = self.items.install;
        let tag = creature.tag.to_ascii_lowercase();
        let Some(template) = templates::made_creature(install, self.visit.name, creature) else {
            self.out.unmade.push(tag);
            return;
        };
        let faction = creature
            .raw
            .int("FactionID")
            .and_then(|faction| u8::try_from(faction).ok())
            .filter(|&faction| template.faction != Some(faction));
        // A creature still to be made in a module left has no sheet or
        // fighter of its own, so kjk keeps only the flags the scripts'
        // state keeps under its id.
        let mut flags = flags::changed(&creature.raw, template.flags);
        if self.visit.here.is_none() {
            self.out.left_flags.add(&flags.only(Flag::on_body));
            flags = flags.only(|flag| !flag.on_body());
        }
        self.out.module.spawned.push(StorySpawned {
            kind: ObjectKind::Creature.name().to_string(),
            template: template.template,
            tag,
            position: mm(creature.position),
            facing: short_facing(creature),
            hp: hurt(creature),
            faction,
            locals: story_locals(&creature.locals, install),
            flags,
            ..StorySpawned::default()
        });
    }

    /// A placeable or store that a script made, made again from `template`,
    /// with its state, its lock, its locals and its items.
    fn made_thing(&mut self, kind: ObjectKind, template: Option<String>, object: &AreaObject) {
        let tag = object.tag.to_ascii_lowercase();
        let Some(template) = template else {
            self.out.unmade.push(tag);
            return;
        };
        let opened = object.raw.int("Open").unwrap_or(0) != 0;
        let locked = object.raw.int("Locked").unwrap_or(0) != 0;
        let items = self.items.held(&[], &object.items, self.report);
        self.out.module.spawned.push(StorySpawned {
            kind: kind.name().to_string(),
            template,
            tag,
            position: mm(object.position),
            facing: facing_of(&object.raw),
            state: if opened { look::OPEN } else { look::DEFAULT },
            lock: if locked { lock::LOCKED } else { lock::UNLOCKED },
            locals: story_locals(&object.locals, self.items.install),
            items,
            ..StorySpawned::default()
        });
    }
}

/// A creature's hit points (hundredths) when it is hurt.
fn hurt(creature: &Creature) -> Option<i32> {
    (creature.current_hp() < creature.hit_points.max)
        .then(|| (creature.current_hp().clamp(1, i64::from(u16::MAX)) * 100) as i32)
}

/// A creature's facing as a short angle keeps it, so a story written again
/// reads the same.
fn short_facing(creature: &Creature) -> f32 {
    sim::math::short_to_degrees(sim::math::degrees_to_short(facing(creature)))
}

/// The state of a saved encounter that matched `placed`, when play has
/// woken it. The games write `Exhausted` and often `LastEntered` without
/// setting them, so neither is read. An encounter ran out when it is
/// neither active nor started and none of its creatures is alive. It waits
/// to reset when it has set off before, has `Reset` set and has resets
/// left. Its list of creatures still to make is empty in every save seen,
/// so it is not read.
fn encounter(object: &AreaObject, key: OriginKey, placed: &Placed) -> Option<StoryEncounter> {
    let int = |label: &str| object.raw.int(label).unwrap_or(0);
    let number = |label: &str| i32::try_from(int(label)).unwrap_or(0);
    let (active, started) = (int("Active") != 0, int("Started") != 0);
    let (respawns, current_spawns, number_spawned) = (
        number("Respawns"),
        number("CurrentSpawns"),
        number("NumberSpawned"),
    );
    let set_off = (int("LastSpawnDay"), int("LastSpawnTime")) != (0, 0);
    let resets_left = int("Reset") != 0 && (respawns < 0 || current_spawns < respawns);
    let resetting = !active && !started && number_spawned == 0 && set_off && resets_left;
    let woken = active != placed.active
        || started
        || number_spawned != 0
        || current_spawns != 0
        || resetting;
    woken.then(|| StoryEncounter {
        key,
        active,
        started,
        respawns,
        current_spawns,
        difficulty: number("Difficulty"),
        number_spawned,
        list: Vec::new(),
        resetting,
    })
}

/// How a living creature differs from its placement, if it does: moved,
/// turned, hurt, put in another faction, or with flags that differ from its
/// template's.
fn changed(creature: &Creature, placed: &Placed, key: OriginKey) -> Option<StoryCreature> {
    let feet = creature.position;
    let moved = flat(feet, placed.position) > MOVED_M;
    let facing = short_facing(creature);
    let turned = turned(facing, placed.yaw) > TURNED_DEG;
    let faction = creature
        .raw
        .int("FactionID")
        .and_then(|faction| u8::try_from(faction).ok())
        .filter(|&faction| placed.faction.is_some_and(|placed| placed != faction));
    let out = StoryCreature {
        key,
        at: (moved || turned).then(|| (mm(feet), facing)),
        hp: hurt(creature),
        faction,
        flags: flags::changed(&creature.raw, placed.flags),
    };
    let differs = out.at.is_some() || out.hp.is_some() || out.faction.is_some();
    (differs || !out.flags.is_empty()).then_some(out)
}

/// What the matching of every module found, for the report, which gives
/// each kind of fact one line for all modules.
#[derive(Debug, Default)]
pub(crate) struct Totals {
    containers: usize,
    stores: usize,
    made: usize,
    encounters: usize,
    resetting: usize,
    left_changed: usize,
    left_flags: crate::flags::Unkept,
    creature_items: usize,
    /// Objects that scripts made whose template the install lacks: how
    /// many, in which modules, and their tags.
    unmade: (usize, Vec<String>, BTreeSet<String>),
    /// Items on the floor: how many, and in which modules.
    floor: (usize, Vec<String>),
    /// Pending events: the module the party is in and how many it has,
    /// then how many the modules the party has left have, and which.
    events_here: (String, usize),
    events_left: (usize, Vec<String>),
    /// Visited modules the install lacks, by the known mod that adds them.
    missing: std::collections::BTreeMap<Option<crate::mods::Known>, Vec<String>>,
    spared: crate::mods::Spared,
}

impl Totals {
    /// Adds module `name`'s matching, whose mod-added placements belong
    /// to `by`.
    pub fn add(&mut self, name: &str, matched: &Matched, by: Option<crate::mods::Known>) {
        let module = &matched.module;
        self.containers += module.contents.len();
        self.stores += module.stores.len();
        self.made += module.spawned.len();
        self.encounters += module.encounters.len();
        self.resetting += matched.resetting;
        self.left_changed += matched.left_changed;
        self.left_flags.merge(&matched.left_flags);
        self.creature_items += matched.creature_items;
        if !matched.unmade.is_empty() {
            self.unmade.0 += matched.unmade.len();
            self.unmade.1.push(name.to_string());
            self.unmade.2.extend(matched.unmade.iter().cloned());
        }
        self.spared.add(by, name, matched.mod_spared);
    }

    /// Adds `count` items on the floor of module `name`.
    pub fn floor(&mut self, name: &str, count: usize) {
        if count > 0 {
            self.floor.0 += count;
            self.floor.1.push(name.to_string());
        }
    }

    /// Adds `count` pending events of module `name`, where the party is
    /// when `here`.
    pub fn events(&mut self, name: &str, count: usize, here: bool) {
        if here {
            self.events_here = (name.to_string(), count);
        } else if count > 0 {
            self.events_left.0 += count;
            self.events_left.1.push(name.to_string());
        }
    }

    /// Adds a visited module the install lacks, which `by` adds.
    pub fn missing(&mut self, name: &str, by: Option<crate::mods::Known>) {
        self.missing.entry(by).or_default().push(name.to_string());
    }

    /// Pushes the report's facts of every module's matching.
    pub fn report(self, report: &mut Report) {
        for (by, modules) in self.missing {
            report.push(Fact::MissingModules { by, modules });
        }
        let (module, current) = self.events_here;
        let (left, modules) = self.events_left;
        if current + left > 0 {
            report.push(Fact::Events {
                module,
                current,
                left,
                modules,
            });
        }
        let (count, modules) = self.floor;
        if count > 0 {
            report.push(Fact::FloorItems { count, modules });
        }
        let (count, modules, tags) = self.unmade;
        if count > 0 {
            report.push(Fact::Unmade {
                count,
                modules,
                tags: tags.into_iter().collect(),
            });
        }
        self.spared.report(report);
        if self.containers + self.stores + self.made + self.encounters > 0 {
            report.push(Fact::Objects {
                containers: self.containers,
                stores: self.stores,
                made: self.made,
                encounters: self.encounters,
            });
        }
        if self.encounters > 0 {
            report.push(Fact::EncounterMemory {
                count: self.encounters,
                resetting: self.resetting,
            });
        }
        if self.left_changed > 0 {
            report.push(Fact::LeftCreatures {
                count: self.left_changed,
            });
        }
        if self.left_flags.creatures > 0 {
            report.push(Fact::LeftFlags {
                count: self.left_flags.creatures,
                flags: self.left_flags.said(),
            });
        }
        if self.creature_items > 0 {
            report.push(Fact::CreatureItems {
                count: self.creature_items,
            });
        }
    }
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
}
