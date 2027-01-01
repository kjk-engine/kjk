//! Checks of the doorways into other cells (`kjk sim probes`, group "people behind doorways").
//!
//! A courier is docked at a station, and both have rooms. The player walks out of the ship into the
//! station and back. A guard is in the station, and a companion stays in the ship. In each tick the
//! snapshots of the two cells go through [`bring_into`], as in each frame of the game. What comes out
//! is what every view draws.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use asset_odyssey::anim::{AnimationIr, NodeTrack};
use bevy::ecs::system::RunSystemOnce;
use bevy::prelude::*;
use collision::UNIT;
use fmt_odyssey::dlg::Dlg;
use fmt_odyssey::gff::GffStruct;
use level_data::area::Sun;
use net::session::cells_msg::CellPlace;
use net::session::client::CellPicture;
use net::session::{ClientEvent, InstallRequest};
use script_ncs::vm::ObjectId;
use sim::combat::Sheet;
use sim::inventory::Catalog;
use sim::module::{ObjectData, ObjectKind};
use sim::probe::{Checks, check, library_of};
use sim::script::dialogue::Conversation;
use sim::snapshot::Spawned;
use sim::target::{Look, Looker};
use sim::{
    CellId, Command, DetQuat, EntityState, InGalaxy, Instances, InternId, Kind, Level, ObjectState,
    Presented, Rebase, RigidXform, Seat, SimId, Snapshot, Universe, frame_xform,
};
use space_api::Spot;
use vehicle_fixtures::docks::{ABOARD, FLOOR_M, GAP_M, INSIDE, Voyage, level_at};

use crate::active_scenes::{ActiveScenes, CellRenderState, DormantCell, set_primary_scene_world};
use crate::ambience::TalkMusic;
use crate::behind::{Before, Brought, Cells, Expected, Kept, People, bring_into, mark};
use crate::campaign_view;
use crate::cast::BodyRoots;
use crate::cell_loader::{DressedScene, LoadedModule, LoadsModules, Progress, SpaceRequest};
use crate::doorway_walls::{Sights, WallsBehind};
use crate::doorways::{Behind, GoesWith, SeenDoorway, SeenDoorways, Step, affine};
use crate::left_scenes::ForNow;
use crate::lifecycle_view::doors_of_a_check;
use crate::lights::GpuLight;
use crate::net_cells::{NetCells, place_among_doorways};
use crate::play_view::stop_short_through;
use crate::scene::{
    ControlledAt, ControlledRoom, SceneLights, SceneModel, find_controlled, game_to_bevy,
};
use crate::sim_host::{OwnSeat, OwnView, PresentedSnapshot, SceneSwap};
use crate::stream_loader::StreamPriority;
use crate::vehicle_use::{DrawnCrafts, VehicleUse};
use crate::viewer::{DoorView, LoadedScene, Placed};

/// The records of the two people. Only the library of the cell that they are in has theirs.
const GUARD: &str = "guard";
const COMPANION: &str = "companion";

/// The guard is in the station, and the companion is in the ship.
const GUARD_ID: SimId = SimId(900_001);
const COMPANION_ID: SimId = SimId(900_002);

/// The dialogue of a conversation in the station, and its number there.
const TALK: &str = "station_talk";
const TALK_ID: u32 = 5;

/// How far somebody can move in one tick, in metres. The player runs with about 5 m/s.
const TICK_M: f32 = 0.09;

/// The sim moves a character into the other cell when it is this far behind the opening, in metres
/// (`BOX_M` in `crates/sim/src/universe_docks.rs`).
const CROSSED_M: f32 = 0.1;

/// The host sends a cell in which nothing changes only once in so many ticks.
const STILL_TICKS: u64 = 64;

/// How large the camera is for the walls, in units, and how far behind the head it is, in metres.
const CAMERA_UNITS: f32 = 4.0;
const CAMERA_M: f32 = 2.5;

/// The middle of a character is this far over its soles, in metres.
const MIDDLE_M: f32 = 0.6;

/// In the ship in front of its airlock, in its doorway, and in the station.
const IN_SHIP: [f32; 2] = [3.0, 0.6];
const OUT_OF_SHIP: [f32; 2] = [3.0, 4.0];
const IN_STATION: [f32; 2] = [35.0, 0.3];
const OUT_OF_STATION: [f32; 2] = [39.0, 0.0];

/// The cells that the client has.
struct Known {
    shown: CellId,
    levels: BTreeMap<CellId, Level>,
}

impl Cells for Known {
    fn shown(&self) -> Option<CellId> {
        Some(self.shown)
    }

    fn level(&self, cell: CellId) -> Option<&Level> {
        self.levels.get(&cell)
    }
}

/// The doorways of `from`. The frames of two docked ships say how the cells lie to each other, and
/// the portal rests in the frames of the two insides.
fn doorways(universe: &Universe, from: CellId) -> Vec<SeenDoorway> {
    let seen = |portal: &sim::Portal| {
        let cell = portal.other_side(from).filter(|_| portal.spec.open)?;
        let side = usize::from(from == portal.spec.cell_b);
        Some(SeenDoorway {
            portal: portal.spec.id,
            cell,
            way: frame_xform(universe.frames(), cell, from)?,
            at: affine(portal.rest[side]),
            half: Vec2::from([1, 2].map(|axis| portal.spec.a_to_b_max_units[axis] * UNIT)),
        })
    };
    universe.portals().iter().filter_map(seen).collect()
}

/// What the views get while the player walks between the two cells.
struct Walk {
    voyage: Voyage,
    me: SimId,
    cells: Known,
    own: OwnView,
    swap: SceneSwap,
    kept: Kept,
    presented: PresentedSnapshot,
    people: People,
    expected: Expected,
    walls: WallsBehind,
    before: Before,
    doors: Vec<SeenDoorway>,
    last: BTreeMap<CellId, Arc<Snapshot>>,
    /// The snapshots of the host are drawn so many ticks after the player's own steps. The first
    /// of `told` are those that are drawn.
    late: usize,
    told: VecDeque<BTreeMap<CellId, Arc<Snapshot>>>,
    /// The player stands still, and nothing changes in the shown cell. This is its last snapshot
    /// that the host sent, and the tick of the last one that the views got.
    is_still: bool,
    still: Option<Arc<Snapshot>>,
    given: u64,
    /// The doorway is shut, there is none, or the scene behind it is not ready.
    is_shut: bool,
    is_alone: bool,
    is_whole: bool,
}

/// `one` as the object `template` with the first number of `level`, with its soles at `at`.
fn put(
    snapshot: &mut Snapshot,
    level: &Level,
    pattern: &EntityState,
    (id, template, at): (SimId, &str, [f32; 2]),
) {
    let position = [at[0], at[1], FLOOR_M + MIDDLE_M];
    let mut one = EntityState {
        id,
        kind: Kind::Object(ObjectKind::Creature, level.placed().len() as u32),
        position,
        ..*pattern
    };
    if let Some(player) = &mut one.player {
        player.origin = position.map(|metres| metres / UNIT);
    }
    snapshot.entities.push(one);
    snapshot.entities.sort_by_key(|entity| entity.id);
    snapshot.spawned = Arc::new(vec![Spawned {
        kind: ObjectKind::Creature,
        template: template.to_string(),
        yaw: 0.0,
        holds: Vec::new(),
    }]);
}

impl Walk {
    /// The player stands in the docked ship.
    fn new() -> Result<Self, String> {
        let mut voyage = Voyage::new(GAP_M, 4.0)?.with_insides()?;
        voyage.dock()?;
        voyage.stands_up()?;
        voyage.walk(IN_SHIP)?;
        let space = voyage.drive.level().clone();
        let catalog = Arc::clone(space.vehicles());
        let with = |cell, template: &str| {
            let one = ObjectData {
                name: template.to_string(),
                ..ObjectData::creature(template, template, [0.0; 3], Sheet::commoner())
            };
            let talk = Dlg::read(&GffStruct {
                id: 0,
                fields: Vec::new(),
            });
            let library = library_of([one], Catalog::default());
            let library = match cell == INSIDE {
                true => library.with_dialogues([(TALK.into(), talk)].into(), BTreeMap::new()),
                false => library,
            };
            (cell, level_at(cell, &space, &catalog).with_scripts(library))
        };
        let levels = BTreeMap::from([with(ABOARD, COMPANION), with(INSIDE, GUARD)]);
        let nobody = Arc::new(voyage.drive.snapshot()?);
        let presented = Presented::shared(Arc::clone(&nobody));
        let mut walk = Self {
            me: voyage.drive.player(),
            voyage,
            own: OwnView {
                presented: presented.clone(),
                fresh: Vec::new(),
                correction: [0.0; 3],
                followed: None,
                contacts: None,
                place: None,
                has_flights: false,
                ports: Arc::default(),
                others: Vec::new(),
                moved: None,
                walkers: None,
            },
            swap: SceneSwap {
                generation: 1,
                session_generation: 1,
                cell_rev: 0,
                body: None,
                level: levels[&ABOARD].clone(),
                scene: true,
                resolver: None,
                step: None,
            },
            cells: Known {
                shown: ABOARD,
                levels,
            },
            kept: Kept::default(),
            presented: PresentedSnapshot(presented, Vec::new()),
            people: People::default(),
            expected: Expected::default(),
            walls: WallsBehind::default(),
            before: Before::default(),
            doors: Vec::new(),
            last: BTreeMap::new(),
            late: 0,
            told: VecDeque::new(),
            is_still: false,
            still: None,
            given: 0,
            is_shut: false,
            is_alone: false,
            is_whole: true,
        };
        walk.frame()?;
        Ok(walk)
    }

    /// The snapshots of the two cells in this tick. The guard walks to and fro.
    fn snapshots(&mut self) -> Result<BTreeMap<CellId, Arc<Snapshot>>, String> {
        let mut now = BTreeMap::new();
        for cell in [ABOARD, INSIDE] {
            let world = self.voyage.universe().cell_mut(cell).ok_or("no cell")?;
            now.insert(cell, world.snapshot());
        }
        let pattern = now.values().find_map(|now| now.get(self.me).copied());
        let pattern = pattern.ok_or("the player is gone")?;
        for (cell, snapshot) in &mut now {
            let level = &self.cells.levels[cell];
            let to_and_fro = (snapshot.time_ms as f32 / 1_000.0).sin();
            let one = match *cell == INSIDE {
                true => (GUARD_ID, GUARD, [33.0 + to_and_fro, -0.4]),
                false => (COMPANION_ID, COMPANION, [2.9, -1.0]),
            };
            put(snapshot, level, &pattern, one);
            if *cell == INSIDE {
                snapshot.talk.conversations = vec![Conversation {
                    id: TALK_ID,
                    dialog: TALK.into(),
                    owner: ObjectId(GUARD_ID.0),
                    speaker: ObjectId(GUARD_ID.0),
                    asking: ObjectId(GUARD_ID.0),
                    party: true,
                    ..Conversation::default()
                }];
            }
        }
        Ok((now.into_iter())
            .map(|(cell, snapshot)| (cell, Arc::new(snapshot)))
            .collect())
    }

    /// What the client does in a frame, up to the views.
    fn frame(&mut self) -> Result<(), String> {
        let newest = self.snapshots()?;
        let universe = self.voyage.universe();
        let shown = universe.entity_cell(self.me).ok_or("the player is gone")?;
        self.own.presented = Presented::shared(Arc::clone(&newest[&shown]));
        self.told.push_back(newest);
        while self.told.len() > self.late + 1 {
            self.told.pop_front();
        }
        let now = self.told.front().cloned().ok_or("no snapshots")?;
        let doors = match self.is_alone {
            true => Vec::new(),
            false => doorways(universe, shown),
        };
        if shown != self.cells.shown {
            self.cells.shown = shown;
            self.swap.generation += 1;
            self.swap.level = self.cells.levels[&shown].clone();
            self.swap.step = None;
        }
        let picture = |cell: CellId| {
            let current = &now[&cell];
            let previous = self.last.get(&cell).unwrap_or(current);
            Presented::between(Arc::clone(previous), Arc::clone(current), 1.0)
        };
        let frames = universe.frames();
        self.own.others = (now.keys().copied())
            .filter(|cell| *cell != shown)
            .filter_map(|cell| {
                Some(CellPicture {
                    cell,
                    shown: picture(cell),
                    way: frame_xform(frames, cell, shown)?,
                })
            })
            .collect();
        self.presented = match self.is_still {
            true => self.still_picture(&now[&shown], shown),
            false => PresentedSnapshot(picture(shown), vec![Arc::clone(&now[&shown])]),
        };
        self.doors = doors;
        self.bring();
        self.last = now;
        Ok(())
    }

    /// The picture of the shown cell at `now` while nothing changes in it. The client has a later
    /// snapshot of it only when the host has sent one already.
    fn still_picture(&mut self, now: &Arc<Snapshot>, shown: CellId) -> PresentedSnapshot {
        let is_sent = |one: &Arc<Snapshot>| one.tick.is_multiple_of(STILL_TICKS);
        if is_sent(now) || self.still.is_none() {
            self.still = Some(Arc::clone(now));
        }
        let from = Arc::clone(self.still.as_ref().unwrap_or(now));
        let mut told = self.told.iter().map(|told| &told[&shown]);
        let next = told.find(|one| one.tick > from.tick && is_sent(one));
        let to = Arc::clone(next.unwrap_or(&from));
        let ticks = to.tick - from.tick;
        let alpha = (now.tick - from.tick) as f32 / ticks.max(1) as f32;
        let is_new = to.tick > self.given;
        self.given = self.given.max(to.tick);
        let fresh = is_new.then(|| Arc::clone(&to)).into_iter().collect();
        PresentedSnapshot(Presented::between(from, to, alpha), fresh)
    }

    /// Puts the people behind the doorways into the snapshots that are there.
    fn bring(&mut self) {
        let (open, shut) = match self.is_shut {
            true => (&[][..], &self.doors[..]),
            false => (&self.doors[..], &[][..]),
        };
        let mut step = None;
        let to = Brought {
            presented: &mut self.presented,
            people: &mut self.people,
            step: &mut step,
            expected: &mut self.expected,
            walls: &mut self.walls,
            before: &mut self.before,
        };
        bring_into(
            &mut self.kept,
            (&self.cells, &self.own, &self.swap),
            (open, shut),
            (Seat(0), self.is_whole, 0.008),
            to,
        );
        if step.is_some() {
            self.swap.step = step;
        }
    }

    fn drawn(&self) -> &Snapshot {
        self.presented.0.current()
    }

    /// Where `who` is drawn, in metres.
    fn place(&self, who: SimId) -> Result<Vec3, String> {
        let entity = self.drawn().get(who);
        let entity = entity.ok_or_else(|| format!("nobody draws {who:?}"))?;
        Ok(Vec3::from_array(entity.position))
    }

    /// The way from the places of the ship to those of the shown cell.
    fn out_of_ship(&self) -> Result<RigidXform, String> {
        if self.cells.shown == ABOARD {
            return Ok(RigidXform::IDENTITY);
        }
        let back = self.doors.iter().find(|door| door.cell == ABOARD);
        Ok(back.ok_or("no doorway leads back into the ship")?.way)
    }

    /// Walks to `goal` and calls `each` after each frame. It stops when the player is there or in
    /// another cell.
    fn walk(
        &mut self,
        goal: [f32; 2],
        mut each: impl FnMut(&Self) -> Result<(), String>,
    ) -> Result<(), String> {
        let start = self.cells.shown;
        for _ in 0..2_000 {
            if self.cells.shown != start || self.voyage.walk_a_tick(goal)? {
                return Ok(());
            }
            self.frame()?;
            each(self)?;
        }
        Err(format!("the player does not get to {goal:?}"))
    }
}

/// The most that something changed between two frames, at a crossing and elsewhere.
#[derive(Default)]
struct Most {
    at_crossing: f32,
    elsewhere: f32,
}

impl Most {
    fn note(&mut self, is_crossing: bool, much: f32) {
        let most = match is_crossing {
            true => &mut self.at_crossing,
            false => &mut self.elsewhere,
        };
        *most = most.max(much);
    }
}

/// The player walks into the station and back. Everybody is drawn once in each frame, and nobody
/// jumps. Those in the other cell have the mark of the doorway, and those in the shown cell have
/// none. The player's own character never has it, also when the snapshots of the host are `late`
/// ticks older than the player's own steps and have the character still in the cell before.
fn everybody_once(late: usize) -> Result<String, String> {
    let mut walk = Walk::new()?;
    walk.late = late;
    let (mut most, mut crossings) = (Most::default(), 0);
    let mut comes = 0;
    let mut last: Option<(CellId, [f32; 2])> = None;
    let mut numbers: BTreeMap<(CellId, SimId), Vec<u32>> = BTreeMap::new();
    let mut wrong = Vec::new();
    for goal in [
        OUT_OF_SHIP,
        IN_STATION,
        OUT_OF_STATION,
        IN_SHIP,
        OUT_OF_SHIP,
    ] {
        walk.walk(goal, |walk| {
            let (shown, drawn) = (walk.cells.shown, walk.drawn());
            for who in [walk.me, GUARD_ID, COMPANION_ID] {
                let times = drawn.entities.iter().filter(|one| one.id == who).count();
                if times != 1 {
                    wrong.push(format!("{who:?} is drawn {times} times in {shown:?}"));
                }
                if let Some(Kind::Object(_, number)) = drawn.get(who).map(|one| one.kind) {
                    let had = numbers.entry((shown, who)).or_default();
                    if had.last() != Some(&number) {
                        had.push(number);
                    }
                }
            }
            let there = if shown == ABOARD {
                GUARD_ID
            } else {
                COMPANION_ID
            };
            let marked: Vec<SimId> = walk.people.behind.keys().copied().collect();
            comes += usize::from(walk.people.came_through.is_some());
            // Creatures of the game wander through the levels of this check too.
            let own = walk.last.get(&shown).ok_or("no snapshot")?;
            let is_own = |who: &SimId| *who == walk.me || own.get(*who).is_some();
            if !marked.contains(&there) || marked.iter().any(is_own) {
                wrong.push(format!("in {shown:?} the mark is on {marked:?}"));
            }
            let facts = Instances::in_snapshot(&walk.swap.level, drawn);
            for (who, name) in [(GUARD_ID, GUARD), (COMPANION_ID, COMPANION)] {
                let entity = drawn.get(who).ok_or("somebody is gone")?;
                if facts
                    .of_entity(entity)
                    .is_none_or(|facts| facts.name != name)
                {
                    wrong.push(format!("in {shown:?} the {name} has no name"));
                }
            }
            let me = walk.place(walk.me)?;
            let far = [
                me.distance(walk.place(GUARD_ID)?),
                me.distance(walk.place(COMPANION_ID)?),
            ];
            if let Some((before, was)) = last {
                crossings += usize::from(before != shown);
                for (far, was) in far.iter().zip(was) {
                    most.note(before != shown, (far - was).abs());
                }
            }
            last = Some((shown, far));
            Ok(())
        })?;
    }
    wrong.truncate(4);
    let is_kept = numbers.values().all(|numbers| numbers.len() == 1);
    let is_late = (comes > 0) == (late > 0);
    check(
        wrong.is_empty() && is_kept && is_late && crossings == 3 && most.at_crossing < TICK_M,
        format!(
            "{crossings} crossings, and in {comes} frames the host still has the player in the cell before. A distance between two people changes by at most {:.1} mm in the tick of a crossing and by {:.1} mm in another one. Everybody keeps one number in each cell: {is_kept}. {wrong:?}",
            most.at_crossing * 1_000.0,
            most.elsewhere * 1_000.0
        ),
    )
}

/// While the client joins the host again, it brings no new snapshots. Those of the last frame have the
/// people behind the doorway already. These people stay behind it, and nothing is added a second
/// time. When the doorway goes away meanwhile, they go too.
fn people_while_joining_again() -> Result<String, String> {
    let mut walk = Walk::new()?;
    walk.frame()?;
    let drawn = |walk: &Walk| {
        let PresentedSnapshot(presented, fresh) = &walk.presented;
        let both = [presented.previous_shared(), presented.current_shared()];
        both.into_iter().chain(fresh).cloned().collect::<Vec<_>>()
    };
    let is_same = |one: &[Arc<Snapshot>], other: &[Arc<Snapshot>]| {
        one.len() == other.len() && (one.iter().zip(other)).all(|(a, b)| Arc::ptr_eq(a, b))
    };
    let (before, people) = (drawn(&walk), walk.people.clone());
    walk.bring();
    walk.bring();
    let stays = is_same(&before, &drawn(&walk)) && walk.people == people;
    walk.doors.clear();
    walk.bring();
    let is_gone = walk.drawn().get(GUARD_ID).is_none() && walk.people == People::default();
    check(
        stays && people.behind.contains_key(&GUARD_ID) && is_gone,
        format!(
            "without new snapshots the picture stays the same: {stays}. Without the doorway the guard is gone: {is_gone}"
        ),
    )
}

/// The frame of a crossing says how the views go on. A scene that is not there yet, and a change
/// without a doorway, let them start over as before.
fn step_or_cut() -> Result<String, String> {
    let steps = |is_whole: bool, is_alone: bool| -> Result<_, String> {
        let mut walk = Walk::new()?;
        (walk.is_whole, walk.is_alone) = (is_whole, is_alone);
        walk.frame()?;
        let before = walk.place(walk.me)?;
        let (mut found, mut last) = (None, before);
        walk.walk(OUT_OF_SHIP, |walk| {
            let me = walk.place(walk.me)?;
            if walk.cells.shown == INSIDE {
                let goes_on = walk.swap.step_since(1);
                found = Some((goes_on, goes_on.map(|step| step.place(last).distance(me))));
            }
            last = me;
            Ok(())
        })?;
        let kept = walk.before.0.len();
        let (step, jump) = found.ok_or("the player did not come into the station")?;
        Ok::<(Option<Step>, Option<f32>, usize), String>((step, jump, kept))
    };
    let (step, jump, kept) = steps(true, false)?;
    let (unready, ..) = steps(false, false)?;
    let (without, ..) = steps(true, true)?;
    let from = step.map(|step| step.from);
    check(
        from == Some(ABOARD)
            && jump.is_some_and(|jump| jump < TICK_M)
            && kept > 0
            && unready.is_none()
            && without.is_none(),
        format!(
            "the step comes from {from:?}, moves the player by {jump:?} m and has {kept} snapshots from before. Without a scene: {unready:?}, and without a doorway: {without:?}"
        ),
    )
}

/// A cell without a doorway is drawn from the snapshots of the host themselves. Nothing is copied.
fn nothing_without_a_doorway() -> Result<String, String> {
    const FRAMES: u32 = 2_000;
    let time = |is_alone: bool| -> Result<(f64, bool), String> {
        let mut walk = Walk::new()?;
        walk.is_alone = is_alone;
        walk.frame()?;
        walk.frame()?;
        let own = Arc::clone(&walk.last[&ABOARD]);
        let is_same = Arc::ptr_eq(walk.presented.0.current_shared(), &own);
        let is_empty = walk.people == People::default() && walk.walls.is_empty();
        let mut spent = 0.0;
        for _ in 0..FRAMES {
            let doors = match is_alone {
                true => Vec::new(),
                false => walk.doors.clone(),
            };
            // Each frame has a new snapshot, so nothing is made ready from before.
            let own = Arc::new((*own).clone());
            walk.presented = PresentedSnapshot(Presented::shared(own), Vec::new());
            let (mut step, begun) = (None, Instant::now());
            let to = Brought {
                presented: &mut walk.presented,
                people: &mut walk.people,
                step: &mut step,
                expected: &mut walk.expected,
                walls: &mut walk.walls,
                before: &mut walk.before,
            };
            let cells = (&walk.cells, &walk.own, &walk.swap);
            bring_into(
                &mut walk.kept,
                cells,
                (&doors, &[]),
                (Seat(0), true, 0.008),
                to,
            );
            spent += begun.elapsed().as_secs_f64();
        }
        Ok((spent * 1e6 / f64::from(FRAMES), is_same && is_empty))
    };
    let (alone, is_same) = time(true)?;
    let (open, _) = time(false)?;
    check(
        is_same && alone < 5.0,
        format!(
            "without a doorway a frame takes {alone:.2} µs and draws the snapshot of the host: {is_same}. With one it takes {open:.1} µs"
        ),
    )
}

/// The camera behind the head of a player who walks through the doorway. It looks straight ahead or
/// `aside` degrees to the side. The answer has the most that the camera moved at the crossing and
/// elsewhere, and in how many frames a wall held it back in each of the two cells.
fn camera(aside: f32) -> Result<(Most, [usize; 2], [usize; 2]), String> {
    let mut walk = Walk::new()?;
    let (mut most, mut stopped, mut frames) = (Most::default(), [0; 2], [0; 2]);
    let mut last: Option<(CellId, Vec3)> = None;
    let back = Quat::from_rotation_z(aside.to_radians()) * Vec3::NEG_Y * CAMERA_M;
    let mut look = |walk: &Walk| -> Result<(), String> {
        let from_ship = walk.out_of_ship()?;
        let head = walk.place(walk.me)? + Vec3::Z * 0.8;
        let behind = Vec3::from_array(from_ship.turn((back + Vec3::Z * 0.2).to_array()));
        let ends = [head, head + behind].map(|at| (at / UNIT).to_array());
        let walls = ((&walk.swap.level, None), &walk.walls);
        let at = stop_short_through(walls, CAMERA_UNITS, ends[0], ends[1]);
        let at = Vec3::from_array(at) * UNIT;
        let shown = walk.cells.shown;
        let side = usize::from(shown == INSIDE);
        frames[side] += 1;
        stopped[side] += usize::from(at.distance(head + behind) > 0.01);
        let in_ship = Vec3::from_array(from_ship.inverse().apply_metres(at.to_array()));
        if let Some((before, was)) = last {
            most.note(before != shown, was.distance(in_ship));
        }
        last = Some((shown, in_ship));
        Ok(())
    };
    walk.walk(OUT_OF_SHIP, &mut look)?;
    walk.walk([37.0, 0.0], &mut look)?;
    Ok((most, stopped, frames))
}

/// The camera follows the player through the doorway. It stays where it was, seen from the ship.
/// The wall of the ship beside the doorway stops it before the crossing and after it.
fn camera_goes_through() -> Result<String, String> {
    let (straight, free, frames) = camera(0.0)?;
    let (aside, held, _) = camera(-55.0)?;
    check(
        straight.at_crossing < TICK_M
            && free == [0, 0]
            && frames[1] > 5
            && aside.at_crossing <= aside.elsewhere.max(TICK_M)
            && held[1] > 0,
        format!(
            "straight behind the player, the camera moves by {:.1} mm in the tick of the crossing and by at most {:.1} mm in another one, and nothing stops it: {free:?} of {frames:?} frames. To the side it moves by {:.1} mm and {:.1} mm, and a wall stops it in {held:?} frames in the ship and in the station",
            straight.at_crossing * 1_000.0,
            straight.elsewhere * 1_000.0,
            aside.at_crossing * 1_000.0,
            aside.elsewhere * 1_000.0
        ),
    )
}

/// The same for the camera that the Classic controls turn with keys. The other cell looks the other
/// way, as the second one of two docked ships does.
fn classic_camera_goes_through() -> Result<String, String> {
    crate::combat_modes::camera_after_a_step(RigidXform {
        from: sim::DetQuat::about([0.0, 0.0, 1.0], 1.0, 0.0),
        ..RigidXform::by_mm([6_000, 5_000, -300])
    })
}

/// The Classic controls turn the body apart from the camera: the player who runs towards the camera
/// looks the other way. The other cell is turned by a half circle and by a quarter circle. The body
/// and the heading of the player's keys both turn by as much, so the next step goes on in the same
/// direction.
fn heading_after_a_step() -> Result<String, String> {
    let apart = |from: f32, to: f32| ((to - from + 540.0).rem_euclid(360.0) - 180.0).abs();
    let mut most = 0.0_f32;
    for (z, w) in [(1.0, 0.0), (1.0, 1.0)] {
        let way = RigidXform {
            from: sim::DetQuat::about([0.0, 0.0, 1.0], z, w),
            ..RigidXform::by_mm([6_000, 5_000, -300])
        };
        let turned = crate::cast::yaw_of(way);
        for (camera, body) in [(-90.0, 90.0), (-90.0, -90.0), (20.0, 65.0)] {
            let mut player = sim::motion::MotionState::standing([0.0; 3], 0.0);
            player.set_view([0.0, camera, 0.0]);
            player.view[1] = body;
            player.rebase(way);
            most = most.max(apart(camera + turned, player.heading()[1]));
            most = most.max(apart(body + turned, player.view[1]));
        }
    }
    check(
        most < 0.02,
        format!("the camera and the body are at most {most:.3} degrees off after the step"),
    )
}

/// Whether the player who looks at the guard chooses them with the crosshair and with the target key.
fn chosen(walk: &Walk) -> Result<(bool, bool), String> {
    let (level, drawn) = (&walk.swap.level, walk.drawn());
    let candidates = sim::target::candidates(level, drawn, Some(walk.me));
    let guard = drawn.get(GUARD_ID).copied();
    let me = walk.place(walk.me)?;
    let eyes = me + Vec3::Z * 0.9;
    let to = (candidates.iter())
        .find(|one| Some(one.index) == guard.as_ref().and_then(sim::target::number))
        .ok_or("the guard is no candidate")?;
    let to = Vec3::from_array(to.up(0.5));
    let (feet, along) = (me - Vec3::Z * MIDDLE_M, (to - eyes).normalize());
    let facing = along.truncate().normalize().to_array();
    let mut world = World::new();
    world.insert_resource(OwnSeat(Seat(0)));
    world.insert_resource(walk.people.clone());
    world.insert_resource(walk.walls.clone());
    let level = level.clone();
    let drawn = Arc::clone(walk.presented.0.current_shared());
    let picks = move |sights: Sights| {
        let seeing = sights.of(&drawn, (&level, None), eyes.to_array());
        let elsewhere = |from, to, index| seeing.elsewhere(from, to, index);
        let sight = sim::target::Sight {
            level: &level,
            states: None,
            elsewhere: &elsewhere,
        };
        let look = Look {
            from: eyes.to_array(),
            forward: along.to_array(),
        };
        let looker = Looker {
            feet: feet.to_array(),
            facing,
        };
        let number = guard.as_ref().and_then(sim::target::number);
        let picked = sim::target::pick_in_sight(&sight, &look, &looker, &candidates);
        let stepped = sim::target::stepping_in_sight(&sight, &look, &looker, &candidates);
        let is_step = |(_, index): &(f32, u32)| Some(*index) == number;
        (
            picked.is_some() && picked == number,
            stepped.iter().any(is_step),
        )
    };
    world
        .run_system_once(picks)
        .map_err(|error| error.to_string())
}

/// The snapshots of the host are older than the player's own steps. Right after the step through the
/// doorway the character is still in the ship there. The character then counts as being where the
/// view draws it, and still sees the guard.
fn place_after_a_step() -> Result<String, String> {
    const LATE: usize = 50;
    let mut walk = Walk::new()?;
    walk.late = LATE;
    walk.walk(OUT_OF_SHIP, |_| Ok(()))?;
    let doorway = (walk.doors.iter()).find(|door| door.cell == ABOARD);
    let doorway = *doorway.ok_or("no doorway leads back into the ship")?;
    // How far a place is behind the opening, in the ship.
    let in_ship = |at: Vec3| doorway.at.inverse().transform_point3(at).x;
    let told = in_ship(walk.place(walk.me)?);
    let target = chosen(&walk)?;

    let mut world = World::new();
    set_primary_scene_world(&mut world, Box::<LoadedScene>::default());
    world.insert_resource(OwnSeat(Seat(0)));
    world.insert_resource(walk.presented);
    world.insert_resource(walk.own);
    world.init_resource::<ControlledAt>();
    world.init_resource::<ControlledRoom>();
    let place = |world: &mut World, doors: &[SeenDoorway]| -> Result<f32, String> {
        world.insert_resource(SeenDoorways(doors.to_vec()));
        (world.run_system_once(find_controlled)).map_err(|error| error.to_string())?;
        let at = world.resource::<ControlledAt>().0;
        Ok(in_ship(at.ok_or("the character is nowhere")?))
    };
    let at = place(&mut world, &walk.doors)?;
    let without = place(&mut world, &[])?;
    check(
        told > 5.0 * TICK_M
            && (-CROSSED_M - TICK_M..=-CROSSED_M).contains(&at)
            && (without - told).abs() < 0.001
            && target == (true, true),
        format!(
            "in the frame after the step the character is {told:.2} m inside of the ship in the snapshot of the host, and {at:.2} m for the views. Without a doorway it is {without:.2} m. The crosshair and the target key find the guard: {target:?}"
        ),
    )
}

/// The player stands still in the ship, and the guard walks in the station. The host sends the ship
/// only once in `STILL_TICKS` ticks then. The guard is still drawn at the right place in each
/// frame, and the views get each tick of the station once and in order.
fn still_player() -> Result<String, String> {
    const LATE: usize = 12;
    let mut walk = Walk::new()?;
    (walk.late, walk.is_still) = (LATE, true);
    let way = walk.doors.first().ok_or("there is no doorway")?.way;
    let (mut most, mut path) = (0.0_f32, 0.0_f32);
    let mut last: Option<Vec3> = None;
    let mut ticks: Vec<u64> = Vec::new();
    for frame in 0..300 {
        walk.voyage.drive.step(Command::default(), None);
        walk.frame()?;
        if frame <= LATE {
            continue;
        }
        ticks.extend(walk.presented.1.iter().map(|fresh| fresh.tick));
        let now = walk.told.front().ok_or("no snapshots")?;
        let guard = now[&INSIDE].get(GUARD_ID).ok_or("the guard is gone")?;
        let there = Vec3::from_array(way.apply_metres(guard.position));
        let mut drawn = walk.presented.0.entities();
        let drawn = drawn.find(|one| one.id == GUARD_ID);
        let drawn = Vec3::from_array(drawn.ok_or("nobody draws the guard")?.position);
        most = most.max(drawn.distance(there));
        path += last.map_or(0.0, |last| last.distance(there));
        last = Some(there);
    }
    let is_in_order = ticks.windows(2).all(|two| two[1] == two[0] + 1);
    check(
        most < 0.001 && path > 1.0 && is_in_order && ticks.len() > 250,
        format!(
            "the guard walks {path:.2} m and is drawn at most {:.1} mm away from the right place. The views get {} new snapshots, each tick once and in order: {is_in_order}",
            most * 1_000.0,
            ticks.len()
        ),
    )
}

/// The player in the ship looks for the guard in the station: through the open doorway, with the
/// wall of the ship between them, and with the door shut. The guard can be chosen only where the
/// player sees them.
fn guard_as_target() -> Result<String, String> {
    let mut walk = Walk::new()?;
    let open = chosen(&walk)?;
    walk.is_shut = true;
    walk.frame()?;
    let shut = chosen(&walk)?;
    walk.is_shut = false;
    walk.walk([-4.0, 0.6], |_| Ok(()))?;
    let beside = chosen(&walk)?;
    check(
        open == (true, true) && shut == (false, false) && beside == (false, false),
        format!(
            "the crosshair and the target key find the guard through the open doorway: {open:?}, through the shut one: {shut:?}, and through the wall: {beside:?}"
        ),
    )
}

/// The guard talks while the player is in the ship. The conversation is there with its dialogue
/// from the station. It is not one of the player's cell, it holds nobody there, and it asks nobody.
/// After the step it is the same conversation of the shown cell.
fn talk_behind_a_doorway() -> Result<String, String> {
    let mut walk = Walk::new()?;
    let look = |walk: &Walk| {
        let (talk, level) = (&walk.drawn().talk, &walk.swap.level);
        let seen = talk.conversations.first();
        let mut music = TalkMusic::default();
        music.look(talk.here().map(|talk| (talk.id, "music")));
        (
            talk.conversations.len(),
            talk.here().map(|talk| talk.id).collect::<Vec<_>>(),
            seen.is_some_and(|seen| talk.dialogue(seen, level).is_some()),
            seen.is_some_and(|seen| seen.asking != ObjectId::INVALID),
            talk.party().is_some() || talk.holds_world(&[ObjectId(walk.me.0)]),
            music.file.is_some(),
        )
    };
    let through = look(&walk);
    walk.walk(OUT_OF_SHIP, |_| Ok(()))?;
    let inside = look(&walk);
    check(
        through == (1, vec![], true, false, false, false)
            && inside == (1, vec![TALK_ID], true, true, true, true),
        format!(
            "conversations, those of the cell, the dialogue, whether it asks, whether it stops the player, and its music: {through:?} through the doorway, and {inside:?} in the station"
        ),
    )
}

/// The marks for the renderer. The body of the guard, a blade in the hand of the guard and an effect
/// in the station have the mark. An effect in the ship and one in front of a window have none. When
/// the doorway is gone, nothing has a mark.
fn marks() -> Result<String, String> {
    let mut walk = Walk::new()?;
    let doorway = *walk.doors.first().ok_or("there is no doorway")?;
    let (ship, station) = (walk.voyage.drive.vehicle(), walk.voyage.station);
    // The rooms from the records say where a room is.
    let mut class = |craft: SimId| -> Result<Level, String> {
        let craft = walk.voyage.universe().craft(craft);
        let body = craft.and_then(|craft| craft.body).ok_or("no ship")?;
        let level = walk.voyage.drive.level().inside_of(body.class);
        level.ok_or("a ship without rooms".to_string())
    };
    let (ship, station) = (class(ship)?, class(station)?);
    let through = |metres: Vec3| doorway.at.transform_point3(metres);
    let mut world = World::new();
    let root = world.spawn_empty().id();
    set_primary_scene_world(&mut world, Box::<LoadedScene>::default());
    let mut scenes = world.resource_mut::<ActiveScenes>();
    scenes.primary_entry_mut().ok_or("no scene")?.root = Some(root);
    let mut walls = WallsBehind::default();
    let there = Arc::clone(&walk.last[&INSIDE]);
    walls.show([(doorway, &station, there)]);
    walk.swap.level = ship;
    let mut effect = |at: Vec3| {
        let place = Transform::from_translation(at);
        world.spawn((place, ForNow, ChildOf(root))).id()
    };
    // The ship's own airlock is where the first metre behind the opening is.
    let near = effect(through(Vec3::new(0.5, 0.0, 0.0)));
    let behind = effect(through(Vec3::new(4.0, 0.0, 0.0)));
    let here = effect(through(Vec3::new(-1.5, 0.0, 0.0)));
    let outside = effect(through(Vec3::new(1.5, 30.0, 12.0)));
    let body = world.spawn(ChildOf(root)).id();
    let hand = world.spawn(ChildOf(body)).id();
    let blade = world.spawn((GoesWith(hand), ChildOf(root))).id();
    world.insert_resource(BodyRoots([(GUARD_ID, body)].into()));
    world.insert_resource(walk.people.clone());
    world.insert_resource(walls);
    world.insert_resource(walk.swap);
    let system = world.register_system(mark);
    let marked = |world: &mut World| -> Result<[bool; 6], String> {
        world
            .run_system(system)
            .map_err(|error| error.to_string())?;
        Ok([body, blade, near, behind, here, outside].map(|entity| {
            let mark = world.get::<Behind>(entity);
            mark.is_some_and(|mark| mark.0 == doorway.portal)
        }))
    };
    let open = marked(&mut world)?;
    world.insert_resource(People::default());
    world.insert_resource(WallsBehind::default());
    let gone = marked(&mut world)?;
    check(
        open == [true, true, true, true, false, false] && gone == [false; 6],
        format!(
            "the body, the blade, the two effects in the station, the one in the ship and the one outside: {open:?}, and without the doorway: {gone:?}"
        ),
    )
}

/// The player leaves the game while the doorway into the station is open, and begins an ordinary game
/// after that. Nobody fills the lists about doorways in an ordinary game, and nobody empties them.
/// Somebody there has the number of the guard. They have no mark, so they are drawn everywhere, and
/// the camera meets no walls of the station. Nothing else is left of the session: not the seat of
/// the player, not what the views drew, and not the autosave that a script asked for.
fn next_game() -> Result<String, String> {
    let mut walk = Walk::new()?;
    let doorway = *walk.doors.first().ok_or("there is no doorway")?;
    let station = walk.voyage.station;
    let craft = walk.voyage.universe().craft(station);
    let craft = craft.and_then(|craft| craft.body).ok_or("no station")?;
    let mut app = App::new();
    app.add_plugins((
        crate::behind::BehindPlugin,
        crate::sim_host::SimHostPlugin::dormant(),
        crate::hull_shake::HullShakePlugin,
    ));
    crate::system_probes::vehicles(&mut app);
    let world = app.world_mut();
    crate::session_flow::begin_for_probe(world);

    let presented = || PresentedSnapshot(walk.presented.0.clone(), Vec::new());
    // The body of the guard, or of somebody with the same number.
    let come = |world: &mut World| {
        let body = world.spawn_empty().id();
        world.insert_resource(BodyRoots([(GUARD_ID, body)].into()));
        world.insert_resource(presented());
        body
    };
    let [from, to] = [-1.0, 3.0].map(|x| doorway.at.transform_point3(Vec3::X * x) / UNIT);
    let look = |world: &mut World, body: Entity| -> Result<[bool; 7], String> {
        (world.run_system_cached(mark)).map_err(|error| error.to_string())?;
        let walls = world.resource::<WallsBehind>();
        Ok([
            world.get::<Behind>(body).is_some(),
            walls.through(from.to_array(), to.to_array()).is_some(),
            !world.resource::<SeenDoorways>().0.is_empty(),
            !world.resource::<Expected>().0.is_empty(),
            world.resource::<VehicleUse>().looks_out,
            !world.resource::<DrawnCrafts>().0.is_empty(),
            world.resource::<campaign_view::Asked>().autosave,
        ])
    };

    let guard = come(world);
    world.insert_resource(walk.people.clone());
    world.insert_resource(walk.walls.clone());
    world.insert_resource(walk.expected);
    world.insert_resource(SeenDoorways(walk.doors.clone()));
    world.resource_mut::<VehicleUse>().looks_out = true;
    let craft = crate::vehicle_use::DrawnCraft::around(&craft);
    (world.resource_mut::<DrawnCrafts>().0).insert(station, craft);
    world.resource_mut::<campaign_view::Asked>().autosave = true;
    let before = look(world, guard)?;

    crate::session_flow::uninstall(world, None);
    set_primary_scene_world(world, Box::<LoadedScene>::default());
    let somebody = come(world);
    let after = look(world, somebody)?;
    check(
        before == [true; 7] && after == [false; 7],
        format!(
            "the mark, a wall behind the doorway, the doorway, the scene behind it, the look out of a port, a drawn ship and an autosave that is asked for: {before:?} in the game with the doorway, and {after:?} in the next one"
        ),
    )
}

/// How far the door of the check has opened, from 0 to 1. The door begins to open in the station
/// while the player looks at it from the ship. The first number is from one second later, and the
/// second one is from half a second after that. `is_step` says whether the player has come into the
/// station meanwhile through the doorway, or in another way.
fn door_opens(is_step: bool) -> Result<[f32; 2], String> {
    const LEAF: &str = "leaf";
    const DOOR: u32 = 9_999;
    const OPENS_S: f32 = 2.0;
    const HEIGHT: f32 = 3.0;
    let walk = Walk::new()?;
    let doorway = *walk.doors.first().ok_or("there is no doorway")?;
    let opening = AnimationIr {
        name: "opening1".into(),
        length: OPENS_S,
        transition: 0.0,
        root: None,
        tracks: vec![NodeTrack {
            node: LEAF.into(),
            positions: vec![(0.0, [0.0; 3]), (OPENS_S, [0.0, 0.0, HEIGHT])],
            orientations: Vec::new(),
        }],
        settings: Vec::new(),
        events: Vec::new(),
    };
    let mut leaf = crate::course::model_of(LEAF, Vec::new());
    leaf.nodes[0].animated = true;
    let mut hall = LoadedScene::default();
    hall.models.push(Placed::at(leaf, [0.0; 3]));
    hall.doors.push(DoorView {
        object: DOOR,
        model: 0,
        opening: [Some(Arc::new(opening)), None],
        closing: [None, None],
        busted: None,
        fx: None,
    });

    let mut world = World::new();
    let ship = set_primary_scene_world(&mut world, Box::<LoadedScene>::default());
    let root = world.spawn_empty().id();
    let mut scenes = world.resource_mut::<ActiveScenes>();
    let cell = scenes.allocate_cell(None);
    scenes.mount_hidden(cell, None, Box::new(hall), [0; 3]);
    for (cell, of) in [(ship, ABOARD), (cell, INSIDE)] {
        let entry = scenes.entry_mut(cell).ok_or("no scene")?;
        (entry.sim_cell, entry.root) = (Some(of), Some(root));
    }
    scenes.entry_mut(cell).ok_or("no scene")?.state = CellRenderState::ResidentHidden;
    let node = world.spawn(Transform::default()).id();
    let model = SceneModel {
        cell,
        index: 0,
        nodes: vec![node],
    };
    let model = world.spawn((model, DormantCell)).id();

    // The snapshot of `of`, so many milliseconds after the first one. The door is in the station.
    let begun = walk.last[&INSIDE].time_ms;
    let snapshot = |of: CellId, after_ms: u64, is_open: bool| {
        let mut snapshot = Snapshot::clone(&walk.last[&of]);
        snapshot.time_ms = begun + after_ms;
        if of == INSIDE {
            snapshot.entities.push(EntityState {
                id: SimId(900_003),
                kind: Kind::Object(ObjectKind::Door, DOOR),
                player: None,
                object: Some(ObjectState {
                    state: u8::from(is_open),
                    ..ObjectState::default()
                }),
                ..snapshot.entities[0]
            });
        }
        Arc::new(snapshot)
    };
    let shows = |of: CellId, after_ms: u64| {
        PresentedSnapshot(Presented::shared(snapshot(of, after_ms, true)), Vec::new())
    };
    let levels = &walk.cells.levels;
    let through = |after_ms: u64, is_open: bool| {
        let mut walls = WallsBehind::default();
        let there = snapshot(INSIDE, after_ms, is_open);
        walls.show([(doorway, &levels[&INSIDE], there)]);
        walls
    };
    let system = doors_of_a_check(&mut world);
    let run = |world: &mut World| -> Result<f32, String> {
        (world.run_system(system)).map_err(|error| error.to_string())?;
        let at = world.get::<Transform>(node).ok_or("no door")?.translation;
        Ok(at.z / HEIGHT)
    };
    world.insert_resource(walk.swap);
    for (after_ms, is_open) in [(0, false), (100, true)] {
        world.insert_resource(shows(ABOARD, after_ms));
        world.insert_resource(through(after_ms, is_open));
        run(&mut world)?;
    }
    world.insert_resource(shows(ABOARD, 1_100));
    world.insert_resource(through(1_100, true));
    let seen = run(&mut world)?;

    let mut scenes = world.resource_mut::<ActiveScenes>();
    scenes.promote_primary(cell, None, true, false);
    world.entity_mut(model).remove::<DormantCell>();
    let mut swap = world.resource_mut::<SceneSwap>();
    swap.step = is_step.then_some(Step {
        before: swap.generation,
        portal: doorway.portal,
        from: ABOARD,
        way: doorway.way.inverse(),
    });
    swap.generation += 1;
    swap.level = levels[&INSIDE].clone();
    world.insert_resource(shows(INSIDE, 1_600));
    world.insert_resource(WallsBehind::default());
    Ok([seen, run(&mut world)?])
}

/// A door in the station opens while the player looks at it from the ship. It moves in the hidden
/// scene of the station, and it goes on opening when the player steps through the doorway. A player
/// who comes there in another way finds it open.
fn door_behind_a_doorway() -> Result<String, String> {
    let step = door_opens(true)?;
    let other = door_opens(false)?;
    let is_near = |a: [f32; 2], b: [f32; 2]| (0..2).all(|at| (a[at] - b[at]).abs() < 0.01);
    check(
        is_near(step, [0.5, 0.75]) && is_near(other, [0.5, 1.0]),
        format!(
            "the door is open by {step:?} before and after the step, and by {other:?} without a step"
        ),
    )
}

/// What a loader was asked for, and what it tells next.
#[derive(Default)]
struct Loads {
    /// The rooms of ships, with the place in the galaxy that each scene is made for.
    rooms: Vec<(CellId, Option<InGalaxy>)>,
    next: Progress,
}

/// Loads nothing by itself.
struct Loader(Arc<Mutex<Loads>>);

impl Loader {
    fn loads(&self) -> MutexGuard<'_, Loads> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl LoadsModules for Loader {
    fn start(&mut self, _: CellId, _: &InstallRequest, _: StreamPriority) {}

    fn start_space(&mut self, cell: CellId, space: &SpaceRequest, _: StreamPriority) {
        self.loads().rooms.push((cell, space.at));
    }

    fn start_port(&mut self, _: CellId, _: &str, _: StreamPriority) {}

    fn cancel(&mut self, _: CellId) {}

    fn poll(&mut self) -> Progress {
        std::mem::take(&mut self.loads().next)
    }
}

/// The host tells the place in the galaxy only of the cell with the character. The scene of
/// another ship at the doorway is made for the same place, and the place stays when the character
/// steps into that ship. In an area of the game it does not stay.
fn sky_of_the_other_ship() -> Result<String, String> {
    let walk = Walk::new()?;
    let like = InstallRequest {
        game: "kjk".into(),
        module: "port".into(),
        arrival: String::new(),
        seats: 1,
        players: 1,
    };
    let module = CellPlace::Module(like);
    let room = CellPlace::Inside {
        ship: InternId(1),
        like: Some(Box::new(module.clone())),
    };
    let place = |galaxy_ms| InGalaxy {
        spot: Some(Spot::Between([1, 2, 3])),
        rot: DetQuat::default(),
        galaxy_ms,
    };
    let after_a_step = |next: CellPlace| {
        let loader = Loader(Arc::default());
        let own = Loader(Arc::clone(&loader.0));
        let mut cells = NetCells::new(Some(Box::new(own)), false, 2);
        let level = walk.cells.levels[&ABOARD].clone();
        cells.begin_in(ABOARD, room.clone(), level.clone());
        cells.hear(&ClientEvent::Place(place(5)));
        cells.hear(&ClientEvent::NeedCell {
            cell: INSIDE,
            place: next,
            urgent: false,
        });
        let now = (&level, Instant::now());
        cells.follow(&[], Some(ABOARD), now, None);
        let loaded = LoadedModule {
            level: walk.cells.levels[&INSIDE].clone(),
            digest: [0; 32],
            scene: None,
            resolver: None,
            made: Vec::new(),
        };
        loader.loads().next.done.push((INSIDE, Ok(loaded)));
        let entered = cells.follow(&[], Some(INSIDE), now, None).1.is_some();
        let after = cells.in_galaxy();
        cells.hear(&ClientEvent::Place(place(9)));
        let rooms = std::mem::take(&mut loader.loads().rooms);
        (entered, rooms, after, cells.in_galaxy())
    };
    let ship = after_a_step(room.clone());
    let area = after_a_step(module);
    check(
        ship == (
            true,
            vec![(INSIDE, Some(place(5)))],
            Some(place(5)),
            Some(place(9)),
        ) && area == (true, Vec::new(), None, Some(place(9))),
        format!(
            "the step into a ship, its scene and its place: {ship:?}, and into an area: {area:?}"
        ),
    )
}

/// The scenes of a player who goes from the ship into the station: open space, the room of the ship
/// and that of the station.
struct Rooms {
    cells: NetCells,
    scenes: ActiveScenes,
    loader: Loader,
    level: Level,
}

impl Rooms {
    /// Open space around the two.
    const SPACE: CellId = CellId(900);

    /// The player is in the ship, on a computer that has at most two scenes, and one more behind a
    /// doorway.
    fn new(walk: &Walk) -> Self {
        let loader = Loader(Arc::default());
        let own = Loader(Arc::clone(&loader.0));
        let mut cells = NetCells::new(Some(Box::new(own)), true, 2);
        let mut scenes = ActiveScenes::default();
        let ship = scenes.allocate_cell(None);
        scenes.replace_primary(ship, None, Some(ABOARD), Box::default(), [0; 3]);
        let level = walk.cells.levels[&ABOARD].clone();
        let inside = |ship| CellPlace::Inside {
            ship: InternId(ship),
            like: None,
        };
        cells.begin_in(ABOARD, inside(1), level.clone());
        let others = [
            (Self::SPACE, CellPlace::Space { like: None }, true),
            (INSIDE, inside(2), false),
        ];
        for (cell, place, urgent) in others {
            cells.hear(&ClientEvent::NeedCell {
                cell,
                place,
                urgent,
            });
        }
        Self {
            cells,
            scenes,
            loader,
            level,
        }
    }

    /// `cell` is loaded.
    fn loaded(&self, cell: CellId) {
        let loaded = LoadedModule {
            level: self.level.clone(),
            digest: [0; 32],
            scene: Some(DressedScene::default()),
            resolver: None,
            made: Vec::new(),
        };
        self.loader.loads().next.done.push((cell, Ok(loaded)));
    }

    /// Some frames with the character in `home` at `at`, in front of `doors`. The answer is which of
    /// the three scenes are there.
    fn frames(&mut self, home: CellId, doors: &[SeenDoorway], at: Option<Vec3>) -> [bool; 3] {
        for _ in 0..3 {
            self.scenes.take_pending_teardowns();
            self.cells.look_into(&SeenDoorways(doors.to_vec()), at);
            let here = (&self.level, Instant::now());
            (self.cells).follow(&[], Some(home), here, Some(&mut self.scenes));
            for (_, entry) in self.scenes.iter_mut() {
                if let CellRenderState::PendingSpawn { hidden } = entry.state {
                    entry.state = match hidden {
                        true => CellRenderState::ResidentHidden,
                        false => CellRenderState::Active,
                    };
                }
            }
        }
        let facts = self.cells.facts();
        [Self::SPACE, ABOARD, INSIDE].map(|cell| {
            let is_it = |fact: &&serde_json::Value| fact["cell"] == cell.0;
            let fact = facts.iter().find(is_it);
            fact.is_some_and(|fact| fact["scene"] == "spawned" || fact["scene"] == "shown")
        })
    }
}

/// The airlock of the ship and that of the station have different places in their rooms, 35 m from
/// each other. The scene of the ship stays when the player steps into the station, so the player can
/// look back. It also comes back after it was taken down for another reason, although open space
/// around the ship is needed just as much.
fn room_that_was_left() -> Result<String, String> {
    let mut walk = Walk::new()?;
    let mut rooms = Rooms::new(&walk);
    let mut last = walk.own.drawn_feet(Seat(0));
    let doors = walk.doors.clone();
    rooms.frames(ABOARD, &doors, last);
    rooms.loaded(Rooms::SPACE);
    rooms.loaded(INSIDE);
    let before = rooms.frames(ABOARD, &doors, last);
    walk.walk(OUT_OF_SHIP, |walk| {
        if walk.cells.shown == ABOARD {
            last = walk.own.drawn_feet(Seat(0));
        }
        Ok(())
    })?;
    let at = place_among_doorways(&walk.own, Seat(0), last);
    let away = at.zip(last).map(|(at, last)| at.distance(last));
    let away = away.ok_or("the character is nowhere")?;
    let doors = walk.doors.clone();
    let after = rooms.frames(INSIDE, &doors, at);

    let ship = rooms.scenes.hidden_of(ABOARD);
    let ship = ship.ok_or("the ship has no hidden scene")?;
    rooms.scenes.evict_cell(ship, false);
    let without = rooms.frames(INSIDE, &doors, at);
    rooms.loaded(ABOARD);
    let again = rooms.frames(INSIDE, &doors, at);
    check(
        walk.cells.shown == INSIDE
            && away > 30.0
            && before == [true; 3]
            && after == [true; 3]
            && without == [true, false, true]
            && again == [true; 3],
        format!(
            "the numbers of the character's place change by {away:.1} m with the step. The scenes of space, the ship and the station are there before it: {before:?}, after it: {after:?}, without that of the ship: {without:?}, and when it is loaded again: {again:?}"
        ),
    )
}

/// The scene of a docked ship comes with the star as it was when the scene was made. The two ships do
/// not look the same way, so the star has to be turned for the ship that the player steps into. It
/// is turned again when the lights of that scene are put in later than the scene.
fn star_after_a_step() -> Result<String, String> {
    let star = |at: [f32; 3]| Sun {
        at,
        colour: [1.0; 3],
        multiplier: 1.0,
        radius: 1.0e9,
    };
    let made = || SceneLights {
        all: vec![GpuLight {
            position_radius: Vec4::new(0.0, 1.0e7, 0.0, 1.0e9),
            color_multiplier: Vec4::ONE,
            ..GpuLight::default()
        }],
        rooms: vec![None],
        active: None,
    };
    let mut world = World::new();
    let mut frame = |new: Option<SceneLights>| -> Result<Vec3, String> {
        if let Some(new) = new {
            world.insert_resource(new);
        }
        let shine = move |lights: ResMut<SceneLights>| {
            crate::space_view::shine(lights, &star([1.0e7, 0.0, 0.0]));
        };
        (world.run_system_once(shine)).map_err(|error| error.to_string())?;
        let at = world.resource::<SceneLights>().all[0].position_radius;
        Ok(at.truncate().normalize())
    };
    let ways = [frame(Some(made()))?, frame(None)?, frame(Some(made()))?];
    let right = game_to_bevy() * Vec3::X;
    check(
        ways.iter().all(|way| way.dot(right) > 0.999),
        format!("the star is along {ways:?}, and it has to be along {right:?}"),
    )
}

/// The probe group `people behind doorways`.
pub fn probes() -> Checks {
    vec![
        (
            "everybody behind a doorway is drawn once and does not jump",
            everybody_once(0),
        ),
        (
            "the same with a slow connection to the host",
            everybody_once(50),
        ),
        (
            "people behind a doorway while the client joins again",
            people_while_joining_again(),
        ),
        ("a step through a doorway is no cut", step_or_cut()),
        (
            "nobody has a second body after a step through a doorway",
            crate::play_view::one_body_after_a_step(),
        ),
        (
            "a cell without a doorway takes no time",
            nothing_without_a_doorway(),
        ),
        (
            "the camera goes through a doorway after the player",
            camera_goes_through(),
        ),
        (
            "the camera of the Classic controls goes through a doorway",
            classic_camera_goes_through(),
        ),
        (
            "the keys of the Classic controls go on in the same direction after a step",
            heading_after_a_step(),
        ),
        (
            "the player chooses a target through a doorway",
            guard_as_target(),
        ),
        (
            "a player who stands still sees the people behind a doorway walk smoothly",
            still_player(),
        ),
        (
            "the player's place is right after a step",
            place_after_a_step(),
        ),
        (
            "the sky stays when the player steps into another ship",
            sky_of_the_other_ship(),
        ),
        (
            "the star stays when the player steps into another ship",
            star_after_a_step(),
        ),
        (
            "the room that the player left can still be seen",
            room_that_was_left(),
        ),
        ("somebody talks behind a doorway", talk_behind_a_doorway()),
        (
            "a door behind a doorway opens and goes on",
            door_behind_a_doorway(),
        ),
        ("what is behind a doorway has its mark", marks()),
        ("nothing is left of a doorway in the next game", next_game()),
    ]
}
