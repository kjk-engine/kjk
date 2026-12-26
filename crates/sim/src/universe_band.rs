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
//! A bolt goes through when it flies towards the other cell. While somebody who
//! stays in the doorway is in front of it, it stays too, or it could never hit
//! that character.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use bevy_ecs::prelude::Without;
use collision::UNIT;
use sim_core::math::{dot, sub};
use sim_core::universe::{CellFrame, FrameMotion, Portal, RigidXform, frame_xform};
use sim_core::{CellId, CrossingEntry, SimId};
use sim_world::craft::Attached;
use sim_world::object::{Adjustments, Side, party_faction, relation};
use sim_world::world::{faction_of, sheet_of, side_of};
use sim_world::{Avatar, Fighter, Fighting, Id, Object, Player, PlayerSheet};

use crate::cell_world::CellWorld;
use crate::combat::damage::Relation;
use crate::combat::sheet::{Sheet, factions};
use crate::motion::EYE_HEIGHT;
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
        let sheet = entity.sheet_in(instances).unwrap_or_else(Sheet::commoner);
        Some(Self {
            at: entity.player.as_ref()?.origin,
            fighter,
            side: Side {
                id: entity.id.0,
                faction: faction_of(fighter, &sheet),
                party: snapshot.in_party(entity),
            },
        })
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
        let mut bodies = world.query_filtered::<Body<'static>, Without<Attached>>();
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
    /// It waits for a player's client, was just taken into this cell, or is a
    /// ship in front of its own inside.
    pub stays: bool,
    /// The velocity of a bolt, as the doorway measures it.
    pub flies: Option<[f32; 3]>,
}

impl Candidate {
    /// Whether `other` is a character in front of this bolt in the same cell.
    fn flies_to(&self, other: &Candidate) -> bool {
        self.entry.source_cell == other.entry.source_cell
            && other.flies.is_none()
            && (self.flies).is_some_and(|flies| dot(flies, sub(other.at, self.at)) > 0.0)
    }
}

/// The transform of `portal`'s box in `cell`, from the box's local axes to
/// `cell`'s current axes (matching `Portal::ride`).
fn side_moved(
    portal: &Portal,
    frames: &BTreeMap<CellId, CellFrame>,
    cell: CellId,
) -> Option<RigidXform> {
    let (rest, other) = if cell == portal.spec.cell_a {
        (portal.rest[0], portal.spec.cell_b)
    } else if cell == portal.spec.cell_b {
        (portal.rest[1], portal.spec.cell_a)
    } else {
        return None;
    };
    let aboard = frames.get(&other).filter(|frame| {
        frame.parent == Some(cell) && matches!(frame.motion, FrameMotion::Anchored { .. })
    });
    let ride = match (aboard, frames.get(&cell)) {
        (Some(ship), _) => ship.way_to_parent(),
        (None, Some(frame)) => frame.since([0; 3]),
        (None, None) => RigidXform::IDENTITY,
    };
    rest.then(ride)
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
                    let local = side_moved(&portal, self.frames(), one.entry.source_cell)
                        .map_or(flies, |moved| moved.inverse().turn(flies));
                    if grows {
                        local[axis] < 0.0
                    } else {
                        local[axis] > 0.0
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
        let mut all = world.query_filtered::<Body<'static>, Without<Attached>>();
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

#[cfg(feature = "probes")]
pub mod probes {
    use collision::BoxWorld;
    use sim_core::universe::{CellKind, PortalSpec};
    use sim_core::{CraftPos, DetQuat, InternId};
    use sim_world::craft::{CraftBody, CraftState, RigidState};
    use sim_world::{Missile, Weapon};

    use super::*;
    use crate::input::TickInput;
    use crate::motion::AnimTable;
    use crate::world::{StepReason, WorldConfig};

    fn open_level() -> Level {
        Level::new(
            "band_test",
            Arc::new(BoxWorld::new()),
            Arc::new(AnimTable::stand_in()),
        )
        .with_stage_plugins(Vec::new())
    }

    fn bolt_candidate(
        portal_id: u32,
        source_cell: CellId,
        target_cell: CellId,
        sim_id: u32,
        at: [f32; 3],
        is_past: bool,
        flies: [f32; 3],
    ) -> Candidate {
        Candidate {
            entry: CrossingEntry {
                target_cell,
                source_cell,
                sim_id: SimId(sim_id),
                portal_id,
            },
            at,
            is_past,
            stays: false,
            flies: Some(flies),
        }
    }

    pub fn rotated_portal_accepts_forward_bolt_and_rejects_backward_bolt() {
        let cell_a = CellId(0);
        let cell_b = CellId(1);
        let config = WorldConfig::one_seat();
        let mut universe =
            Universe::new_multi_cell(3, cell_a, CellFrame::root(cell_a), config, open_level())
                .expect("universe starts");
        universe
            .activate_cell(cell_b, CellFrame::root(cell_b), open_level(), config)
            .expect("second cell activates");

        let quarter = std::f64::consts::FRAC_1_SQRT_2;
        let rot_90 = DetQuat::about([0.0, 0.0, 1.0], quarter, quarter);
        let rest_90 = CellFrame::root(cell_a)
            .at_craft(CraftPos::ORIGIN, rot_90)
            .expect("origin fits")
            .way_to_parent();

        let spec = PortalSpec {
            id: 1,
            cell_a,
            cell_b,
            a_to_b_min_units: [10.0, -40.0, -40.0],
            a_to_b_max_units: [50.0, 40.0, 40.0],
            b_to_a_min_units: [-50.0, -40.0, -40.0],
            b_to_a_max_units: [-10.0, 40.0, 40.0],
            band_half_depth_units: 160.0,
            open: true,
        };
        let mut portal_90 = Portal::new(spec.clone());
        portal_90.rest = [rest_90, rest_90];
        universe.replace_portals(vec![portal_90], |_| true);

        // Local +X rotated by +90 deg around Z points along +Y in cell_a.
        let went_90 = universe.who_goes(vec![
            bolt_candidate(
                1,
                cell_a,
                cell_b,
                10,
                [0.0, 30.0, 0.0],
                false,
                [-20.0, 500.0, 0.0],
            ),
            bolt_candidate(
                1,
                cell_a,
                cell_b,
                11,
                [0.0, 30.0, 0.0],
                false,
                [20.0, -500.0, 0.0],
            ),
            bolt_candidate(
                1,
                cell_a,
                cell_b,
                12,
                [0.0, 70.0, 0.0],
                true,
                [0.0, 500.0, 0.0],
            ),
            bolt_candidate(
                1,
                cell_a,
                cell_b,
                13,
                [0.0, 70.0, 0.0],
                true,
                [0.0, -500.0, 0.0],
            ),
        ]);
        let ids_90: Vec<u32> = went_90.iter().map(|entry| entry.sim_id.0).collect();
        assert_eq!(ids_90, vec![10, 12]);

        // 180 deg rotation: local +X points along -X in cell_a.
        let rot_180 = DetQuat::about([0.0, 0.0, 1.0], 1.0, 0.0);
        let rest_180 = CellFrame::root(cell_a)
            .at_craft(CraftPos::ORIGIN, rot_180)
            .expect("origin fits")
            .way_to_parent();
        let mut portal_180 = Portal::new(spec);
        portal_180.rest = [rest_180, rest_180];
        universe.replace_portals(vec![portal_180], |_| true);

        let went_180 = universe.who_goes(vec![
            bolt_candidate(
                1,
                cell_a,
                cell_b,
                20,
                [-30.0, 0.0, 0.0],
                false,
                [-500.0, 0.0, 0.0],
            ),
            bolt_candidate(
                1,
                cell_a,
                cell_b,
                21,
                [-30.0, 0.0, 0.0],
                false,
                [500.0, 0.0, 0.0],
            ),
        ]);
        let ids_180: Vec<u32> = went_180.iter().map(|entry| entry.sim_id.0).collect();
        assert_eq!(ids_180, vec![20]);
    }

    pub fn anchored_ship_rotated_portal_checks_bolt_in_local_frame() {
        let space = CellId(0);
        let ship = CellId(1);
        let config = WorldConfig::one_seat();
        let space_frame = CellFrame::root(space).of_kind(CellKind::Space);
        let mut universe = Universe::new_multi_cell(3, space, space_frame, config, open_level())
            .expect("space universe starts");

        let quarter = std::f64::consts::FRAC_1_SQRT_2;
        let rot_90 = DetQuat::about([0.0, 0.0, 1.0], quarter, quarter);
        let body = RigidState::at(CraftPos::ORIGIN, rot_90);
        let craft = CraftState {
            body: Some(CraftBody::new(
                InternId::of("test:vehicle/ship"),
                InternId::NONE,
                body,
            )),
            ..CraftState::default()
        };
        let ship_entity = universe
            .spawn_craft_in_cell(space, &craft)
            .expect("ship craft spawns");

        let mut ship_frame = CellFrame::root(ship).of_kind(CellKind::Interior);
        ship_frame.motion = FrameMotion::Anchored {
            cell: space,
            entity: ship_entity,
        };
        universe
            .activate_cell(ship, ship_frame, open_level(), config)
            .expect("ship interior activates");

        let portal = Portal::new(PortalSpec {
            id: 2,
            cell_a: space,
            cell_b: ship,
            a_to_b_min_units: [10.0, -40.0, -40.0],
            a_to_b_max_units: [50.0, 40.0, 40.0],
            b_to_a_min_units: [-50.0, -40.0, -40.0],
            b_to_a_max_units: [-10.0, 40.0, 40.0],
            band_half_depth_units: 160.0,
            open: true,
        });
        universe.replace_portals(vec![portal], |_| true);

        // Ship frame is rotated +90 deg in space, so portal local +X points along +Y in space.
        let went = universe.who_goes(vec![
            bolt_candidate(
                2,
                space,
                ship,
                30,
                [0.0, 30.0, 0.0],
                false,
                [-20.0, 500.0, 0.0],
            ),
            bolt_candidate(
                2,
                space,
                ship,
                31,
                [0.0, 30.0, 0.0],
                false,
                [20.0, -500.0, 0.0],
            ),
        ]);
        let ids: Vec<u32> = went.iter().map(|entry| entry.sim_id.0).collect();
        assert_eq!(ids, vec![30]);
    }

    fn test_bolt(base: [f32; 3], velocity: [f32; 3]) -> Missile {
        Missile {
            owner: SimId(999),
            weapon: Weapon::UNARMED,
            cadence_ms: 0,
            share: 0,
            base,
            from_ms: 0,
            velocity,
            half_size: 1.0,
            blockable: false,
            until_ms: 5_000,
            lob: None,
            held: None,
            scripted: false,
            power: false,
        }
    }

    pub fn spinning_anchored_ship_portal_accounts_for_tangential_velocity() {
        let space = CellId(0);
        let ship = CellId(1);
        let config = WorldConfig::one_seat();
        let portal_spec = PortalSpec {
            id: 3,
            cell_a: space,
            cell_b: ship,
            a_to_b_min_units: [10.0, 360.0, -40.0],
            a_to_b_max_units: [50.0, 440.0, 40.0],
            b_to_a_min_units: [-50.0, 360.0, -40.0],
            b_to_a_max_units: [-10.0, 440.0, 40.0],
            band_half_depth_units: 160.0,
            open: true,
        };

        // Case 1: unrotated ship spinning CW (`spin = [0, 0, -2.0] rad/s`).
        // At `r = [30, 400, 0]` units, `ω × r` moves the doorway at ~`+800 u/s` along `+X`.
        let space_frame = CellFrame::root(space).of_kind(CellKind::Space);
        let mut universe = Universe::new_multi_cell(3, space, space_frame, config, open_level())
            .expect("space universe starts");
        let body = RigidState {
            spin: [0.0, 0.0, -2.0],
            ..RigidState::at(CraftPos::ORIGIN, DetQuat::IDENTITY)
        };
        let craft = CraftState {
            body: Some(CraftBody::new(
                InternId::of("test:vehicle/ship"),
                InternId::NONE,
                body,
            )),
            ..CraftState::default()
        };
        let ship_entity = universe
            .spawn_craft_in_cell(space, &craft)
            .expect("ship craft spawns");
        let mut ship_frame = CellFrame::root(ship).of_kind(CellKind::Interior);
        ship_frame.motion = FrameMotion::Anchored {
            cell: space,
            entity: ship_entity,
        };
        universe
            .activate_cell(ship, ship_frame, open_level(), config)
            .expect("ship interior activates");
        universe.replace_portals(vec![Portal::new(portal_spec.clone())], |_| true);

        // Slow `+X` bolt (`+300 u/s`) lags the retreating doorway (`+800 u/s`) -> rejected.
        let bolt_slow = universe
            .spawn_bolt_in_cell(space, test_bolt([30.0, 400.0, 0.0], [300.0, 0.0, 0.0]))
            .expect("slow bolt spawns");
        // Fast `+X` bolt (`+1200 u/s`) overtakes the retreating doorway -> enters ship.
        let bolt_fast = universe
            .spawn_bolt_in_cell(space, test_bolt([30.0, 400.0, 0.0], [1200.0, 0.0, 0.0]))
            .expect("fast bolt spawns");
        // Inside the spinning ship, the doorway is stationary in ship axes: `-X` exits, `+X` stays.
        let bolt_exit = universe
            .spawn_bolt_in_cell(ship, test_bolt([-30.0, 400.0, 0.0], [-500.0, 0.0, 0.0]))
            .expect("exit bolt spawns");
        let bolt_back_in_ship = universe
            .spawn_bolt_in_cell(ship, test_bolt([-30.0, 400.0, 0.0], [500.0, 0.0, 0.0]))
            .expect("backward ship bolt spawns");

        universe.step(1, &TickInput::default(), 8, StepReason::Authority);
        assert_eq!(universe.entity_cell(bolt_slow), Some(space));
        assert_eq!(universe.entity_cell(bolt_fast), Some(ship));
        assert_eq!(universe.entity_cell(bolt_exit), Some(space));
        assert_eq!(universe.entity_cell(bolt_back_in_ship), Some(ship));

        // Case 2: ship rotated +90 deg about Z and spinning CCW (`spin = [0, 0, +2.0] rad/s`).
        // Local `+X` points along space `+Y`; local `r = [30, 400, 0]` sits at space `[-400, 30, 0]`
        // and sweeps along space `-Y` at ~`800 u/s`, sweeping a stationary space bolt into the ship.
        let mut rotated = Universe::new_multi_cell(3, space, space_frame, config, open_level())
            .expect("rotated universe starts");
        let quarter = std::f64::consts::FRAC_1_SQRT_2;
        let rot_90 = DetQuat::about([0.0, 0.0, 1.0], quarter, quarter);
        let body_rot = RigidState {
            spin: [0.0, 0.0, 2.0],
            ..RigidState::at(CraftPos::ORIGIN, rot_90)
        };
        let craft_rot = CraftState {
            body: Some(CraftBody::new(
                InternId::of("test:vehicle/ship"),
                InternId::NONE,
                body_rot,
            )),
            ..CraftState::default()
        };
        let ship_rot = rotated
            .spawn_craft_in_cell(space, &craft_rot)
            .expect("rotated ship spawns");
        let mut ship_rot_frame = CellFrame::root(ship).of_kind(CellKind::Interior);
        ship_rot_frame.motion = FrameMotion::Anchored {
            cell: space,
            entity: ship_rot,
        };
        rotated
            .activate_cell(ship, ship_rot_frame, open_level(), config)
            .expect("rotated ship interior activates");
        rotated.replace_portals(vec![Portal::new(portal_spec)], |_| true);

        let bolt_swept = rotated
            .spawn_bolt_in_cell(space, test_bolt([-400.0, 30.0, 0.0], [0.0, 0.0, 0.0]))
            .expect("stationary swept bolt spawns");
        let bolt_retreat = rotated
            .spawn_bolt_in_cell(space, test_bolt([-400.0, 30.0, 0.0], [0.0, -1200.0, 0.0]))
            .expect("retreating bolt spawns");

        rotated.step(1, &TickInput::default(), 8, StepReason::Authority);
        assert_eq!(rotated.entity_cell(bolt_swept), Some(ship));
        assert_eq!(rotated.entity_cell(bolt_retreat), Some(space));
    }
}
