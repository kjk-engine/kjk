//! In which of two cells a fight at a portal is.
//!
//! Fighters reach each other only in the same cell. Whoever is near an enemy at
//! a portal, or attacks near anybody there, is therefore taken into one of the
//! portal's two cells, its owner (`PortalSpec::band_owner`), if the owner has a
//! floor at that place. An enemy counts only when neither a wall nor a closed
//! door of the owner's level is between the two. Who is an enemy is decided as in
//! every other fight (`object::relation`), with the factions of the owner's
//! module.
//!
//! The same rule keeps a character in the owner cell, although it stands in the
//! doorway. Otherwise it would go through and be taken back again and again. The
//! players' clients expect the same as the host. They know of the enemies from
//! `interest::Doors::gates`, and of the own attacks from `goes_through`.
//!
//! A character that was kept can walk on and leave the doorway's box on the far
//! side. It goes to the other cell when nothing keeps it any more
//! (`Portal::passed`). So does one whose player's client loaded the cell late.
//!
//! A creature stays in its cell when the other cell's module lacks one of its
//! scripts or its conversation (`Libraries`). Its death script would never run
//! there.
//!
//! A bolt goes through when it flies towards the other cell. While somebody who
//! stays in the doorway is in front of it, it stays too, or it could never hit
//! that character.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use collision::UNIT;
use sim_core::math::{dot, sub};
use sim_core::universe::{CellFrame, Portal, RigidXform, frame_xform};
use sim_core::{CellId, CrossingEntry, SimId};
use sim_world::object::{Adjustments, Side, party_faction, relation};
use sim_world::world::{in_party, sheet_of, side_of};
use sim_world::{Avatar, Fighter, Fighting, Id, Object, Player, PlayerSheet};

use crate::cell_world::CellWorld;
use crate::combat::damage::Relation;
use crate::combat::sheet::{Sheet, factions};
use crate::motion::EYE_HEIGHT;
use crate::script::Library;
use crate::snapshot::{EntityState, Snapshot};
use crate::universe::{Universe, seam_engagement};
use crate::world::scripts::Scripts;
use crate::{Instances, Level};

/// A character that an enemy keeps in the owner cell goes when the enemy is so
/// many times as far away as when it was taken. Without a difference it would go
/// to and fro at that distance.
const LETS_GO: f32 = 1.25;

/// The components of a character that can fight.
pub(crate) type Body<'a> = (
    &'a Id,
    Option<&'a Avatar>,
    &'a Player,
    &'a Fighting,
    Option<&'a PlayerSheet>,
    Option<&'a Object>,
);

/// A character that can fight, as the rule at a portal reads it.
#[derive(Clone, Copy)]
pub(crate) struct Combatant<'a> {
    /// Its place in sim units.
    pub at: [f32; 3],
    pub fighter: &'a Fighter,
    pub side: Side,
}

impl<'a> Combatant<'a> {
    pub fn of_body((id, avatar, body, fighting, sheet, object): Body<'a>) -> Self {
        let fighter = &fighting.0;
        Self {
            at: body.0.origin,
            fighter,
            side: side_of(id.0, avatar, fighter, &sheet_of(sheet, object)),
        }
    }

    /// The same from a snapshot, if `entity` can fight. `instances` is
    /// `Instances::in_snapshot` of it.
    pub fn of_entity(
        snapshot: &Snapshot,
        instances: &Instances,
        entity: &'a EntityState,
    ) -> Option<Self> {
        let fighter = entity.fighter.as_ref()?;
        let sheet = instances.sheet_of(entity).unwrap_or_else(Sheet::commoner);
        Some(Self {
            at: entity.player.as_ref()?.origin,
            fighter,
            side: Side {
                id: entity.id.0,
                faction: fighter.faction.unwrap_or(sheet.faction),
                party: snapshot.in_party(entity),
            },
        })
    }
}

/// The scripts and conversations of each cell. A cell without a module runs none.
pub(crate) struct Libraries(BTreeMap<CellId, Arc<Library>>);

impl Libraries {
    pub fn of(cells: &BTreeMap<CellId, CellWorld>) -> Self {
        let of_one = |cell: &CellWorld| {
            let level = cell.sim().level();
            level.module().and_then(|_| level.scripts().cloned())
        };
        let all = cells.iter().map(|(id, cell)| Some((*id, of_one(cell)?)));
        Self(all.flatten().collect())
    }

    /// Whether a character can go from one cell to another with all that its
    /// scripts and its conversation do. A member of the party always can.
    pub fn go_along(
        &self,
        [from, to]: [CellId; 2],
        avatar: Option<&Avatar>,
        fighter: Option<&Fighting>,
        object: Option<&Object>,
    ) -> bool {
        let facts = object.and_then(|object| object.facts.as_deref());
        let (Some(facts), Some(here)) = (facts, self.0.get(&from)) else {
            return true;
        };
        fighter.is_some_and(|fighter| in_party(avatar, &fighter.0))
            || here.shares(facts, self.0.get(&to).map(Arc::as_ref))
    }
}

/// The owner of a portal, as the fight there needs it.
pub(crate) struct Place {
    pub level: Level,
    /// How its doors stand (`Level::states`).
    pub doors: Option<Vec<u8>>,
    /// What scripts changed about how the factions stand to each other.
    pub reputation: Arc<Adjustments>,
}

/// The fight at one portal in one tick.
pub(crate) struct Band<'a> {
    portal: &'a Portal,
    pub owner: CellId,
    pub other: CellId,
    /// The way from the other cell to the owner.
    way: RigidXform,
    place: Place,
    /// The place and the side of each living fighter of the owner near the
    /// portal.
    fighters: Vec<([f32; 3], Side)>,
    now_ms: u64,
}

impl<'a> Band<'a> {
    /// `place` is the owner cell, and `fighters` are the fighters there. There is
    /// no answer for a closed portal or an unknown cell.
    pub fn of<'b>(
        portal: &'a Portal,
        frames: &BTreeMap<CellId, CellFrame>,
        place: Place,
        fighters: impl Iterator<Item = Combatant<'b>>,
        now_ms: u64,
    ) -> Option<Self> {
        portal.spec.open.then_some(())?;
        let owner = portal.spec.band_owner();
        let other = portal.other_side(owner)?;
        let way = frame_xform(frames, other, owner)?;
        let near = fighters
            .filter(|one| one.fighter.alive() && portal.in_seam_band(owner, one.at))
            .map(|one| (one.at, one.side))
            .collect();
        Some(Self {
            portal,
            owner,
            other,
            way,
            place,
            fighters: near,
            now_ms,
        })
    }

    /// The fight at `portal`, whose owner is `cell`.
    pub fn in_cell(
        portal: &'a Portal,
        frames: &BTreeMap<CellId, CellFrame>,
        cell: &mut CellWorld,
        now_ms: u64,
    ) -> Option<Self> {
        let level = cell.sim().level().clone();
        let world = cell.peek();
        let mut objects = world.query::<&Object>();
        let doors = level.states(objects.iter(world).map(|one| (one.index, &one.state)));
        let mut bodies = world.query::<Body<'static>>();
        let fighters = bodies.iter(world).map(Combatant::of_body);
        let place = Place {
            level,
            doors,
            reputation: Arc::clone(&world.resource::<Scripts>().state.reputation),
        };
        Self::of(portal, frames, place, fighters, now_ms)
    }

    /// Whether the owner cell takes `who`, who is in the other cell.
    pub fn takes(&self, who: Combatant) -> bool {
        let there = self.way.apply_units(who.at);
        who.fighter.alive()
            && self.portal.in_seam_band(self.other, who.at)
            && (self.is_near(there, 1.0, |other| self.are_enemies(who.side, other))
                || seam_engagement(who.fighter, self.now_ms) && self.is_near(there, 1.0, |_| true))
            && has_floor(&self.place.level, there)
    }

    /// Whether the owner cell keeps `who`, who is in it.
    pub fn keeps(&self, who: Combatant) -> bool {
        self.enemy_keeps(who)
            || attack_keeps(
                self.portal,
                self.owner,
                &self.place.level,
                who.fighter,
                who.at,
                self.now_ms,
            )
    }

    /// Whether an enemy near `who` keeps it in the owner cell.
    pub fn enemy_keeps(&self, who: Combatant) -> bool {
        who.fighter.alive()
            && self.portal.in_seam_band(self.owner, who.at)
            && self.is_near(who.at, LETS_GO, |other| self.are_enemies(who.side, other))
            && has_floor(&self.place.level, who.at)
    }

    /// Whether one of the two is hostile to the other. In an area without a
    /// module, that is so for the party and the first hostile faction.
    fn are_enemies(&self, one: Side, other: Side) -> bool {
        let Some(module) = self.place.level.module() else {
            let both = [one, other].map(party_faction);
            return both.contains(&factions::PLAYER) && both.contains(&factions::HOSTILE_1);
        };
        let standing = module.repute.with(&self.place.reputation);
        [(one, other), (other, one)]
            .iter()
            .any(|(from, to)| relation(Some(standing), *from, *to) == Relation::Hostile)
    }

    /// Whether one of the owner's fighters that `counts`, by its side, is closer
    /// to `at` than `times` half of the band's depth, and in sight from there.
    /// The line of sight is asked for last, because it takes longest.
    fn is_near(&self, at: [f32; 3], times: f32, counts: impl Fn(Side) -> bool) -> bool {
        let near = times * self.portal.spec.band_half_depth_units;
        let sees = |place| {
            let eye = |[x, y, z]: [f32; 3]| [x, y, z + EYE_HEIGHT];
            (self.place.level).sees(self.place.doors.as_deref(), eye(at), eye(place))
        };
        self.fighters.iter().any(|&(place, side)| {
            let apart = sub(at, place);
            dot(apart, apart) <= near * near && counts(side) && sees(place)
        })
    }
}

/// Whether an attack or a lock keeps `fighter`, who is at `at` in `cell`, near
/// `portal`. The portal's owner lets nobody go in the middle of one.
fn attack_keeps(
    portal: &Portal,
    cell: CellId,
    level: &Level,
    fighter: &Fighter,
    at: [f32; 3],
    now_ms: u64,
) -> bool {
    cell == portal.spec.band_owner()
        && fighter.alive()
        && seam_engagement(fighter, now_ms)
        && portal.in_seam_band(cell, at)
        && (portal.crossing_target(cell, at).is_some() || has_floor(level, at))
}

/// The cell into which `own` goes from `cell` through `portal`, which is one of
/// the player's gates (`Doors::gates`). A client asks this for the character
/// that it moves ahead of the host. `level` is the level of `cell`.
///
/// The gates know nothing of the character's own attacks, because it can begin
/// and end one after the last snapshot.
pub fn goes_through(
    portal: &Portal,
    frames: &BTreeMap<CellId, CellFrame>,
    level: &Level,
    cell: CellId,
    own: &EntityState,
    now_ms: u64,
) -> Option<CellId> {
    let at = own.player.as_ref()?.origin;
    let attacks = |own| attack_keeps(portal, cell, level, own, at, now_ms);
    if own.fighter.as_ref().is_some_and(attacks) {
        return None;
    }
    leads_on(portal, frames, level, cell, at)
}

/// The cell on the other side of `portal`, when `at` in `cell` is in the doorway,
/// or behind it with nothing in between. `level` is the level of `cell`.
pub(crate) fn leads_on(
    portal: &Portal,
    frames: &BTreeMap<CellId, CellFrame>,
    level: &Level,
    cell: CellId,
    at: [f32; 3],
) -> Option<CellId> {
    let sees = |door| level.sees(None, door, at);
    let passed = || portal.passed(frames, cell, at);
    (portal.crossing_target(cell, at))
        .or_else(|| passed().filter(|_| portal.nearest(cell, at).is_some_and(sees)))
}

fn metres(at: [f32; 3]) -> [f32; 3] {
    at.map(|units| units * UNIT)
}

/// Whether `level` has a floor under `at`, from 1.5 m above it to 4 m below.
fn has_floor(level: &Level, at: [f32; 3]) -> bool {
    let [x, y, z] = metres(at);
    let floor = level.line(None, [x, y, z + 1.5], [x, y, z - 4.0]);
    !floor.start_solid && floor.fraction < 1.0
}

/// A body or a bolt that is in a doorway or behind it after a tick.
pub(crate) struct Candidate {
    pub entry: CrossingEntry,
    /// The place in the cell it comes from.
    pub at: [f32; 3],
    /// It has left the doorway's box on the far side.
    pub is_past: bool,
    /// It waits for a player's client, or was just taken into this cell.
    pub stays: bool,
    /// The velocity of a bolt.
    pub flies: Option<[f32; 3]>,
}

impl Candidate {
    /// Whether `other` is in front of this bolt in the same cell.
    fn flies_to(&self, other: &Candidate) -> bool {
        self.entry.source_cell == other.entry.source_cell
            && (self.flies).is_some_and(|flies| dot(flies, sub(other.at, self.at)) > 0.0)
    }
}

impl Universe {
    /// Which of the `candidates` go through. The others wait, are kept by a
    /// fight at the portal, or are not behind the doorway but behind a wall. A
    /// bolt stays when it flies back or to somebody who stays.
    pub(crate) fn who_goes(&mut self, candidates: Vec<Candidate>) -> Vec<CrossingEntry> {
        let mut by_portal: BTreeMap<u32, Vec<Candidate>> = BTreeMap::new();
        for one in candidates {
            by_portal.entry(one.entry.portal_id).or_default().push(one);
        }
        let mut goes = Vec::new();
        for (portal, mut candidates) in by_portal {
            let spec = |all: &&Portal| all.spec.id == portal;
            let Some(portal) = self.portals().iter().find(spec).cloned() else {
                continue;
            };
            candidates.retain(|one| {
                let way = portal.way_through(self.frames(), one.entry.source_cell);
                let back = way.zip(one.flies).is_some_and(|((axis, grows), flies)| {
                    if grows {
                        flies[axis] < 0.0
                    } else {
                        flies[axis] > 0.0
                    }
                });
                !back && (!one.is_past || self.is_behind(&portal, one))
            });
            let owner = portal.spec.band_owner();
            let can_be_kept = |one: &Candidate| {
                one.entry.source_cell == owner && !one.stays && one.flies.is_none()
            };
            let asked = candidates.iter().filter(|one| can_be_kept(one));
            let asked: BTreeSet<SimId> = asked.map(|one| one.entry.sim_id).collect();
            let kept = self.kept_at(&portal, &asked);
            let (stay, go): (Vec<Candidate>, Vec<Candidate>) = (candidates.into_iter())
                .partition(|one| one.stays || kept.contains(&one.entry.sim_id));
            let goes_now = |one: &Candidate| !stay.iter().any(|other| one.flies_to(other));
            goes.extend(go.into_iter().filter(goes_now).map(|one| one.entry));
        }
        goes.sort();
        goes
    }

    /// Whom of `asked`, who are in the owner cell, a fight at `portal` keeps
    /// there.
    fn kept_at(&mut self, portal: &Portal, asked: &BTreeSet<SimId>) -> BTreeSet<SimId> {
        if asked.is_empty() {
            return BTreeSet::new();
        }
        let now_ms = self.campaign().clock.time_ms;
        let frames = self.frames().clone();
        let Some(cell) = self.cell_mut(portal.spec.band_owner()) else {
            return BTreeSet::new();
        };
        let Some(band) = Band::in_cell(portal, &frames, cell, now_ms) else {
            return BTreeSet::new();
        };
        let world = cell.peek();
        let mut all = world.query::<Body<'static>>();
        (all.iter(world))
            .filter(|(id, ..)| asked.contains(&id.0))
            .filter(|body| band.keeps(Combatant::of_body(*body)))
            .map(|(id, ..)| id.0)
            .collect()
    }

    /// Whether nothing is between the doorway and `one`, who has left its box on
    /// the far side, in either of the two cells.
    fn is_behind(&self, portal: &Portal, one: &Candidate) -> bool {
        let CrossingEntry {
            source_cell,
            target_cell,
            ..
        } = one.entry;
        let Some(door) = portal.nearest(source_cell, one.at) else {
            return false;
        };
        let Some(way) = frame_xform(self.frames(), source_cell, target_cell) else {
            return false;
        };
        let sees = |cell: CellId, from: [f32; 3], to: [f32; 3]| {
            self.cell(cell)
                .is_some_and(|cell| cell.sim().level().sees(None, from, to))
        };
        sees(source_cell, door, one.at)
            && sees(target_cell, way.apply_units(door), way.apply_units(one.at))
    }
}
