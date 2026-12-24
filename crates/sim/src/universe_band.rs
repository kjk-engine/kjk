//! In which of two cells a fight at a portal is.
//!
//! Fighters reach each other only in the same cell. Whoever is near an enemy at
//! a portal, or attacks near anybody there, is therefore taken into one of the
//! portal's two cells, its owner (`PortalSpec::band_owner`), if the owner has a
//! floor at that place. An enemy counts only when neither a wall nor a closed
//! door of the owner's level is between the two.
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
//! A bolt goes through when it flies towards the other cell. While somebody who
//! stays in the doorway is in front of it, it stays too, or it could never hit
//! that character.

use std::collections::{BTreeMap, BTreeSet};
use std::f32::consts::SQRT_2;

use collision::UNIT;
use sim_core::math::{dot, flat_length, sub};
use sim_core::universe::{CellFrame, Portal, RigidXform, frame_xform};
use sim_core::{CellId, CrossingEntry, SimId};
use sim_world::{Fighter, Fighting, Id, Object, Player};

use crate::Level;
use crate::cell_world::CellWorld;
use crate::motion::EYE_HEIGHT;
use crate::snapshot::EntityState;
use crate::universe::{Universe, seam_engagement};

/// A character that an enemy keeps in the owner cell goes when the enemy is so
/// many times as far away as when it was taken. Without a difference it would go
/// to and fro at that distance.
const LETS_GO: f32 = 1.25;

/// The fight at one portal in one tick.
pub(crate) struct Band<'a> {
    portal: &'a Portal,
    pub owner: CellId,
    pub other: CellId,
    /// The way from the other cell to the owner.
    way: RigidXform,
    /// The level of the owner, and how its doors stand (`Level::states`).
    level: Level,
    doors: Option<Vec<u8>>,
    /// The place and the faction of each living fighter of the owner near the
    /// portal.
    fighters: Vec<([f32; 3], u8)>,
    now_ms: u64,
}

impl<'a> Band<'a> {
    /// `level` is the level of the owner cell with the states of its doors, and
    /// `fighters` are the fighters there, with their places in sim units. There
    /// is no answer for a closed portal or an unknown cell.
    pub fn of<'b>(
        portal: &'a Portal,
        frames: &BTreeMap<CellId, CellFrame>,
        (level, doors): (Level, Option<Vec<u8>>),
        fighters: impl Iterator<Item = ([f32; 3], &'b Fighter)>,
        now_ms: u64,
    ) -> Option<Self> {
        portal.spec.open.then_some(())?;
        let owner = portal.spec.band_owner();
        let other = portal.other_side(owner)?;
        let way = frame_xform(frames, other, owner)?;
        let near = fighters
            .filter(|(at, fighter)| fighter.alive() && portal.in_seam_band(owner, *at))
            .map(|(at, fighter)| (at, faction(fighter)))
            .collect();
        Some(Self {
            portal,
            owner,
            other,
            way,
            level,
            doors,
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
        let mut bodies = world.query::<(&Player, &Fighting)>();
        let fighters = (bodies.iter(world)).map(|(body, fighter)| (body.0.origin, &fighter.0));
        Self::of(portal, frames, (level, doors), fighters, now_ms)
    }

    /// Whether the owner cell takes `fighter`, who is at `at` in the other cell.
    pub fn takes(&self, fighter: &Fighter, at: [f32; 3]) -> bool {
        let there = self.way.apply_units(at);
        fighter.alive()
            && self.portal.in_seam_band(self.other, at)
            && (self.is_near(there, 1.0, |other| are_enemies(fighter, other))
                || seam_engagement(fighter, self.now_ms) && self.is_near(there, 1.0, |_| true))
            && has_floor(&self.level, there)
    }

    /// Whether the owner cell keeps `fighter`, who is at `at` in it.
    pub fn keeps(&self, fighter: &Fighter, at: [f32; 3]) -> bool {
        self.enemy_keeps(fighter, at)
            || attack_keeps(
                self.portal,
                self.owner,
                &self.level,
                fighter,
                at,
                self.now_ms,
            )
    }

    /// Whether an enemy near `fighter` keeps it in the owner cell.
    pub fn enemy_keeps(&self, fighter: &Fighter, at: [f32; 3]) -> bool {
        fighter.alive()
            && self.portal.in_seam_band(self.owner, at)
            && self.is_near(at, LETS_GO, |other| are_enemies(fighter, other))
            && has_floor(&self.level, at)
    }

    /// Whether one of the owner's fighters that `counts`, by its faction, is
    /// closer to `at` than `times` half of the band's depth, and in sight from
    /// there. The line of sight is asked for last, because it takes longest.
    fn is_near(&self, at: [f32; 3], times: f32, counts: impl Fn(u8) -> bool) -> bool {
        let near = times * self.portal.spec.band_half_depth_units;
        let sees = |place| {
            let eye = |[x, y, z]: [f32; 3]| [x, y, z + EYE_HEIGHT];
            (self.level).sees(self.doors.as_deref(), eye(at), eye(place))
        };
        self.fighters.iter().any(|&(place, faction)| {
            let apart = sub(at, place);
            counts(faction) && dot(apart, apart) <= near * near && sees(place)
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

/// The place of a character in sim units, if it can fight.
pub(crate) fn fighter_of(entity: &EntityState) -> Option<([f32; 3], &Fighter)> {
    Some((entity.player.as_ref()?.origin, entity.fighter.as_ref()?))
}

fn faction(fighter: &Fighter) -> u8 {
    fighter.faction.unwrap_or(0)
}

/// Whether `fighter` and somebody of the faction `other` are enemies. The hostile
/// faction and the players' one are.
fn are_enemies(fighter: &Fighter, other: u8) -> bool {
    [(1, 0), (0, 1)].contains(&(faction(fighter), other))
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
    /// It waits for a player's client, was just taken into this cell, or is a
    /// ship in front of its own inside.
    pub stays: bool,
    /// It is a ship in the doorway to its own inside, or is locked together with
    /// one. It stays for as long as it is there.
    pub is_ship: bool,
    /// The velocity of a bolt.
    pub flies: Option<[f32; 3]>,
    /// Half of its width, in sim units.
    pub half: f32,
}

impl Candidate {
    /// Whether `other` is a character in front of this bolt in the same cell. A
    /// ship has to be in the bolt's way, as seen from above. It never leaves its
    /// own doorway, and would keep every bolt out of its inside.
    fn flies_to(&self, other: &Candidate) -> bool {
        let Some(flies) = self.flies.filter(|_| other.flies.is_none()) else {
            return false;
        };
        let to = sub(other.at, self.at);
        let beside = (flies[0] * to[1] - flies[1] * to[0]).abs();
        let reach = SQRT_2 * (self.half + other.half) * flat_length(flies);
        self.entry.source_cell == other.entry.source_cell
            && dot(flies, to) > 0.0
            && (!other.is_ship || beside <= reach)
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
        let mut all = world.query::<(&Id, &Player, &Fighting)>();
        (all.iter(world))
            .filter(|(id, ..)| asked.contains(&id.0))
            .filter(|(_, body, fighter)| band.keeps(&fighter.0, body.0.origin))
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
