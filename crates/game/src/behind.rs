//! The people behind the doorways, and the step through a doorway.
//!
//! The game draws the snapshots of the cell with the player's character. While a doorway leads
//! into another cell ([`SeenDoorways`]), the people in there are put into these snapshots
//! ([`bring`]). They have the places at which they are seen from here. So every view draws them as
//! it draws the people of the shown cell, with their clothes, their weapons, their wounds, their
//! names, their shots and their sounds, and the player can aim at them.
//!
//! The renderer has to know who they are, because it draws them only where they are seen through
//! the opening. [`People`] says it, and the bodies get [`Behind`]. Their blades get it too, and so
//! does every shot, blast and effect whose place is in the cell behind a doorway ([`mark`]).
//!
//! **The step through a doorway.** The player's character goes into the other cell, and this cell
//! is the one that is shown from then on. The people whom the player saw behind the doorway are
//! then those of the shown cell, and the people around the player are those behind the doorway.
//! Nobody of them changes. Only the places are counted from the origin of the other cell. [`Step`]
//! has the way from the old places to the new ones. The views move what they keep along this way
//! and go on.
//!
//! The scene of a cell behind a doorway is spawned already. Its creatures, the clothes and the
//! weapons in it are made ready while the player only sees it ([`Expected`]), so that nothing is
//! missing after the step.

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use sim::{CellId, Level, Presented, SeenCell, SeenPeople, SimId, Snapshot};

use crate::active_scenes::{
    ActiveScenes, CellRenderState, CellSceneEntry, PrimaryScene, RenderCell,
};
use crate::cast::BodyRoots;
use crate::doorway_walls::{BehindDoorway, WallsBehind};
use crate::doorways::{
    Behind, DrawnOpen, GoesWith, SeenDoorway, SeenDoorways, ShutDoorways, Step, Twins,
};
use crate::left_scenes::{Away, ForNow};
use crate::net_join::Joined;
use crate::scene::Culling;
use crate::sim_host::{Loading, OwnSeat, OwnView, PresentedSnapshot, SceneSwap};
use crate::teardown::SessionResources;
use crate::viewer::LoadedScene;

/// So many snapshots of each cell are kept, so that those of the same tick are found.
const KEPT: usize = 24;

/// So many of them are drawn from after a step through a doorway.
const BEFORE: usize = 12;

/// A scene behind a doorway is made ready for the people who can come into it at most this often,
/// in seconds.
const EXPECTED_S: f32 = 0.2;

/// So far behind an opening everything in front of it belongs to the other cell, in metres. The
/// airlock of a small ship reaches 1.3 m behind the opening.
const PASSAGE_M: f32 = 2.0;

/// So far beside the opening the passage behind it goes on, in metres.
const PASSAGE_ASIDE_M: f32 = 0.2;

/// Who is drawn in the shown cell but is in another one.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct People {
    /// These people, each with the portal of the doorway behind which they are.
    pub behind: BTreeMap<SimId, u32>,
    /// The portal through which the player's own character just came. The snapshots of the host are
    /// older than the player's own steps, and the character is still in the other cell there. The
    /// character is drawn in the shown cell and is not one of those behind the doorway.
    pub came_through: Option<u32>,
}

impl People {
    pub fn is_empty(&self) -> bool {
        self.behind.is_empty()
    }
}

/// In the frame of a step through a doorway, these are the last snapshots of the cell that is shown
/// from now on, by rising tick, with those who are seen from it. A view that draws a moment
/// between two snapshots has them from here. What happened in them was seen and heard already.
#[derive(Resource, Default)]
pub struct Before(pub Vec<Arc<Snapshot>>);

/// How a cell behind a doorway will be drawn after a step into it.
pub struct Coming {
    pub level: Level,
    /// Its own snapshot, with those who are then seen from there.
    pub snapshot: Arc<Snapshot>,
}

/// The cells behind the doorways, as they will be drawn after a step into them.
///
/// It changes a few times in a second. A view that asks for the change does nothing in the frames
/// between.
#[derive(Resource, Default)]
pub struct Expected(pub BTreeMap<CellId, Coming>);

impl Expected {
    /// The hidden scenes of these cells that have their entities, with the roots of the scenes.
    pub fn scenes<'a>(&'a self, scenes: &ActiveScenes) -> Vec<(RenderCell, Entity, &'a Coming)> {
        if self.0.is_empty() {
            return Vec::new();
        }
        let coming = |entry: &CellSceneEntry| {
            let coming = self.0.get(&entry.sim_cell?)?;
            let is_hidden = entry.state == CellRenderState::ResidentHidden;
            Some((entry.cell, entry.root.filter(|_| is_hidden)?, coming))
        };
        (scenes.iter())
            .filter_map(|(_, entry)| coming(entry))
            .collect()
    }

    /// The level `shown` and those of these cells. None without a doorway.
    pub fn levels(&self, shown: &Level) -> Vec<Level> {
        if self.0.is_empty() {
            return Vec::new();
        }
        let behind = self.0.values().map(|coming| &coming.level);
        std::iter::once(shown).chain(behind).cloned().collect()
    }
}

/// A snapshot with the people of other cells, and what it was made from.
struct Made {
    own: Arc<Snapshot>,
    doors: Vec<SeenDoorway>,
    theirs: Vec<Arc<Snapshot>>,
    all: Arc<Snapshot>,
}

impl Made {
    /// It was made for a tick for which the cell itself has no snapshot.
    fn is_between(&self) -> bool {
        self.all.tick != self.own.tick
    }
}

/// A tick and its time in milliseconds. All cells have the same clock.
type Moment = (u64, u64);

fn moment(snapshot: &Snapshot) -> Moment {
    (snapshot.tick, snapshot.time_ms)
}

/// How many ticks are between the two snapshots of a picture. A picture with only one snapshot
/// stands still, so it has the most.
fn gap(shown: &Presented) -> u64 {
    match shown.current().tick.abs_diff(shown.previous().tick) {
        0 => u64::MAX,
        ticks => ticks,
    }
}

/// The snapshots of one cell with the people of others.
#[derive(Default)]
struct Shown {
    people: SeenPeople,
    made: VecDeque<Made>,
}

impl Shown {
    /// The snapshot from which `all` was made. None when `all` has nobody from another cell.
    fn plain(&self, all: &Arc<Snapshot>) -> Option<Arc<Snapshot>> {
        let made = self.made.iter().find(|made| Arc::ptr_eq(&made.all, all))?;
        Some(Arc::clone(&made.own))
    }

    /// `own` of `level` with the people of `others`, for the moment `at`. Each snapshot is a copy,
    /// which takes time, so it is made once.
    fn with(
        &mut self,
        (own, level): (&Arc<Snapshot>, &Level),
        others: &[(SeenDoorway, &Level, Arc<Snapshot>)],
        at: Moment,
    ) -> Arc<Snapshot> {
        if others.is_empty() {
            return Arc::clone(own);
        }
        let is_it = |made: &&Made| {
            let theirs = made.doors.iter().zip(&made.theirs);
            Arc::ptr_eq(&made.own, own)
                && moment(&made.all) == at
                && made.doors.len() == others.len()
                && (theirs.zip(others)).all(|((door, theirs), other)| {
                    *door == other.0 && Arc::ptr_eq(theirs, &other.2)
                })
        };
        if let Some(made) = self.made.iter().find(is_it) {
            return Arc::clone(&made.all);
        }
        let cells: Vec<SeenCell<'_>> = (others.iter())
            .map(|(door, level, snapshot)| SeenCell {
                level,
                snapshot,
                way: door.way,
            })
            .collect();
        let mut all = self.people.with((own, level), &cells);
        (all.tick, all.time_ms) = at;
        let all = Arc::new(all);
        if self.made.len() >= KEPT {
            self.made.pop_front();
        }
        self.made.push_back(Made {
            own: Arc::clone(own),
            doors: others.iter().map(|(door, ..)| *door).collect(),
            theirs: others
                .iter()
                .map(|(.., theirs)| Arc::clone(theirs))
                .collect(),
            all: Arc::clone(&all),
        });
        all
    }
}

/// What [`bring`] keeps between two frames.
#[derive(Resource, Default)]
pub(crate) struct Kept {
    cells: BTreeMap<CellId, Shown>,
    /// The last snapshots of the shown cell and of each cell behind a doorway, by rising tick.
    seen: BTreeMap<CellId, VecDeque<Arc<Snapshot>>>,
    /// The new snapshots of the shown cell that are later than the picture.
    later: Vec<Arc<Snapshot>>,
    /// The tick of the last new snapshot that the views got.
    told: u64,
    /// The shown cell in the last frame, and the doorways that it had then.
    last: Option<(CellId, u32, Vec<SeenDoorway>)>,
    expected_s: f32,
}

impl Kept {
    /// Takes the people of other cells out of the snapshots that are drawn. While the client joins
    /// the host again, it brings no new snapshots, and those of the last frame have these people
    /// already.
    fn take_out(&self, presented: &mut PresentedSnapshot) {
        let plain = |all: &Arc<Snapshot>| self.cells.values().find_map(|shown| shown.plain(all));
        let shown = &presented.0;
        let [from, to] = [shown.previous_shared(), shown.current_shared()];
        let (own_from, own_to) = (plain(from), plain(to));
        if own_from.is_some() || own_to.is_some() {
            let own = |own: Option<_>, all: &Arc<Snapshot>| own.unwrap_or_else(|| Arc::clone(all));
            let (from, to) = (own(own_from, from), own(own_to, to));
            presented.0 = Presented::between(from, to, shown.alpha());
        }
        let is_between = |all: &Arc<Snapshot>| {
            let mut made = self.cells.values().flat_map(|shown| &shown.made);
            made.any(|made| made.is_between() && Arc::ptr_eq(&made.all, all))
        };
        presented.1.retain(|fresh| !is_between(fresh));
        for fresh in &mut presented.1 {
            if let Some(own) = plain(fresh) {
                *fresh = own;
            }
        }
    }

    /// The snapshot of `cell` for `tick`. The host sends a cell in which nothing changes less often.
    /// So the last one before `tick` is right while there is none of the same tick.
    fn at(&self, cell: CellId, tick: u64) -> Option<&Arc<Snapshot>> {
        let seen = self.seen.get(&cell)?;
        let after = seen.partition_point(|seen| seen.tick <= tick);
        seen.get(after.saturating_sub(1))
    }

    /// The new snapshots for the views, each with the moment for which it counts, by rising tick.
    /// `fresh` are those of the shown cell. `between` is the cell with the snapshots that the
    /// picture is drawn from, when it is not the shown one. The shown cell counts as unchanged for
    /// each new tick of that cell. `last` is the later tick of the picture.
    fn tell(
        &mut self,
        (shown, fresh): (CellId, &mut Vec<Arc<Snapshot>>),
        between: Option<CellId>,
        last: u64,
    ) -> Vec<(Arc<Snapshot>, Moment)> {
        self.later.append(fresh);
        let Some(cell) = between else {
            let all = self.later.drain(..);
            let all: Vec<_> = all.map(|own| (Arc::clone(&own), moment(&own))).collect();
            self.told = all.last().map_or(self.told, |(_, (tick, _))| *tick);
            return all;
        };
        let due = self.later.extract_if(.., |own| own.tick <= last);
        let mut all: Vec<_> = due.map(|own| (Arc::clone(&own), moment(&own))).collect();
        let theirs = self.seen.get(&cell).into_iter().flatten();
        for at in theirs.map(|theirs| moment(theirs)) {
            let is_new = at.0 > self.told && at.0 <= last;
            if is_new
                && all.iter().all(|(_, (tick, _))| *tick != at.0)
                && let Some(own) = self.at(shown, at.0)
            {
                all.push((Arc::clone(own), at));
            }
        }
        all.sort_by_key(|(_, (tick, _))| *tick);
        self.told = all.last().map_or(self.told, |(_, (tick, _))| *tick);
        all
    }

    fn note(&mut self, cell: CellId, shown: &Presented) {
        let seen = self.seen.entry(cell).or_default();
        for snapshot in [shown.previous_shared(), shown.current_shared()] {
            let at = seen.partition_point(|seen| seen.tick < snapshot.tick);
            match seen.get_mut(at) {
                Some(seen) if seen.tick == snapshot.tick => *seen = Arc::clone(snapshot),
                _ => seen.insert(at, Arc::clone(snapshot)),
            }
        }
        while seen.len() > KEPT {
            seen.pop_front();
        }
    }
}

/// The step that the player's character made since the last frame, if it went through one of the
/// doorways that it saw then.
fn step(
    last: Option<&(CellId, u32, Vec<SeenDoorway>)>,
    shown: CellId,
    generation: u32,
) -> Option<(Step, SeenDoorway)> {
    let (from, was, doors) = last?;
    if *from == shown || *was == generation {
        return None;
    }
    let through = doors.iter().find(|door| door.cell == shown)?;
    let step = Step {
        before: *was,
        portal: through.portal,
        from: *from,
        way: through.way.inverse(),
    };
    Some((step, through.from_behind(*from)))
}

/// The cells of a player's game, for [`bring`].
pub(crate) trait Cells {
    fn shown(&self) -> Option<CellId>;
    fn level(&self, cell: CellId) -> Option<&Level>;
}

impl Cells for Joined {
    fn shown(&self) -> Option<CellId> {
        self.cells.shown()
    }

    fn level(&self, cell: CellId) -> Option<&Level> {
        self.cells.level(cell)
    }
}

/// What [`bring_into`] tells the views.
pub(crate) struct Brought<'a> {
    pub presented: &'a mut PresentedSnapshot,
    pub people: &'a mut People,
    /// `SceneSwap::step`, when the player's character stepped through a doorway in this frame.
    pub step: &'a mut Option<Step>,
    pub expected: &'a mut Expected,
    pub walls: &'a mut WallsBehind,
    pub before: &'a mut Before,
}

/// Puts the people behind the doorways into the snapshots that are drawn. These are the open ones
/// and the shut ones. `is_whole` says that the scene of the shown cell is there, so that a step
/// into it is no cut. Returns whether `Expected` changed.
pub(crate) fn bring_into(
    kept: &mut Kept,
    (cells, own, swap): (&impl Cells, &OwnView, &SceneSwap),
    (open, shut): (&[SeenDoorway], &[SeenDoorway]),
    (seat, is_whole, passed_s): (sim::Seat, bool, f32),
    to: Brought<'_>,
) -> bool {
    if !kept.cells.is_empty() {
        kept.take_out(to.presented);
    }
    let Some(shown) = cells.shown() else {
        *kept = Kept::default();
        *to.people = People::default();
        let had = !to.expected.0.is_empty();
        to.expected.0.clear();
        to.walls.clear();
        to.before.0.clear();
        return had;
    };
    let mut back = None;
    if kept
        .last
        .as_ref()
        .is_some_and(|(_, was, _)| *was != swap.generation)
    {
        let through = step(kept.last.as_ref(), shown, swap.generation).filter(|_| is_whole);
        *to.step = through.map(|(step, _)| step);
        back = through.map(|(_, back)| back);
        kept.later.clear();
    }
    if !to.before.0.is_empty() {
        to.before.0.clear();
    }
    let is_step = back.is_some();
    if open.is_empty() && shut.is_empty() && !is_step {
        // Nothing here takes time in a cell without a doorway.
        let had = !kept.cells.is_empty();
        if had {
            kept.cells.clear();
            kept.seen.clear();
            *to.people = People::default();
            to.expected.0.clear();
            to.walls.clear();
            let mut later = std::mem::take(&mut kept.later);
            later.append(&mut to.presented.1);
            to.presented.1 = later;
        }
        kept.told = to.presented.0.current().tick;
        kept.last = Some((shown, swap.generation, Vec::new()));
        return had;
    }
    // Somebody can be seen through two doorways into the same cell. The nearer one counts.
    let me = to.presented.0.current().body(seat);
    let me = me.map(|body| Vec3::from_array(body.position));
    let away = |doorway: &SeenDoorway| {
        me.map_or(0.0, |me| {
            Vec3::from(doorway.at.translation).distance_squared(me)
        })
    };
    let mut doors: Vec<(f32, SeenDoorway)> = (open.iter().chain(shut))
        .filter(|doorway| doorway.cell != shown)
        .map(|doorway| (away(doorway), *doorway))
        .collect();
    doors.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut doors: Vec<SeenDoorway> = doors.into_iter().map(|(_, door)| door).collect();
    // In the frame of a step, the doorways can still be those of the cell before.
    if let Some(back) = back.filter(|back| doors.iter().all(|door| door.cell != back.cell)) {
        doors.push(back);
    }
    let pictures = |cell: CellId| own.others.iter().find(|picture| picture.cell == cell);
    let is_near = |cell: CellId| cell == shown || doors.iter().any(|door| door.cell == cell);
    (kept.seen).retain(|cell, _| is_near(*cell));
    (kept.cells).retain(|cell, _| is_near(*cell));
    kept.note(shown, &to.presented.0);
    for door in &doors {
        if let Some(picture) = pictures(door.cell) {
            kept.note(door.cell, &picture.shown);
        }
    }
    // The host sends a cell in which nothing changes only a few times in a second. The picture
    // follows the cell whose snapshots are closest together, so that the people behind a doorway
    // also move smoothly while nobody moves on this side.
    let own_shown = to.presented.0.clone();
    let finest = (doors.iter())
        .filter(|door| cells.level(door.cell).is_some())
        .filter_map(|door| pictures(door.cell))
        .min_by_key(|picture| gap(&picture.shown))
        .filter(|picture| gap(&picture.shown) < gap(&own_shown));
    let drawn = finest.map_or(&own_shown, |picture| &picture.shown);
    let now = drawn.current().tick;
    let fresh = kept.tell(
        (shown, &mut to.presented.1),
        finest.map(|picture| picture.cell),
        now,
    );
    let mut here = kept.cells.remove(&shown).unwrap_or_else(Default::default);
    let mut with_people = |own: &Arc<Snapshot>, at: Moment| {
        let others: Vec<(SeenDoorway, &Level, Arc<Snapshot>)> = (doors.iter())
            .filter_map(|door| {
                let theirs = kept.at(door.cell, at.0)?;
                Some((*door, cells.level(door.cell)?, Arc::clone(theirs)))
            })
            .collect();
        here.with((own, &swap.level), &others, at)
    };
    let own_ends = [own_shown.previous_shared(), own_shown.current_shared()];
    let own_ends = match finest {
        Some(_) => [drawn.previous(), drawn.current()]
            .map(|end| kept.at(shown, end.tick).unwrap_or(own_ends[1])),
        None => own_ends,
    };
    let own_now = Arc::clone(own_ends[1]);
    let from = with_people(own_ends[0], moment(drawn.previous()));
    let current = with_people(own_ends[1], moment(drawn.current()));
    to.people.behind.clear();
    for door in &doors {
        let Some(theirs) = kept.at(door.cell, now) else {
            continue;
        };
        for entity in theirs.all_drawn() {
            if own_now.get(entity.id).is_none() && current.drawn(entity.id).is_some() {
                (to.people.behind.entry(entity.id)).or_insert(door.portal);
            }
        }
    }
    let me = current.body(seat).map(|body| body.id);
    to.people.came_through = me.and_then(|me| to.people.behind.remove(&me));
    if is_step && let Some(seen) = kept.seen.get(&shown) {
        let first = seen.len().saturating_sub(BEFORE);
        let before = seen.range(first..);
        to.before.0 = before.map(|own| with_people(own, moment(own))).collect();
    }
    to.presented.0 = Presented::between(from, current, drawn.alpha());
    let fresh = fresh.iter().map(|(own, at)| with_people(own, *at));
    to.presented.1.extend(fresh);
    let is_open = |door: &&SeenDoorway| shut.iter().all(|shut| shut.portal != door.portal);
    to.walls
        .show(doors.iter().filter(is_open).filter_map(|door| {
            let theirs = Arc::clone(kept.at(door.cell, now)?);
            Some((*door, cells.level(door.cell)?, theirs))
        }));
    kept.expected_s += passed_s;
    let is_known = |door: &SeenDoorway| to.expected.0.contains_key(&door.cell);
    let is_due = kept.expected_s >= EXPECTED_S || !doors.iter().all(is_known);
    if is_due {
        kept.expected_s = 0.0;
        (to.expected.0).retain(|cell, _| doors.iter().any(|door| door.cell == *cell));
        for door in &doors {
            let level = cells.level(door.cell);
            let theirs = kept.at(door.cell, now).cloned();
            let (Some(level), Some(theirs)) = (level, theirs) else {
                continue;
            };
            let back = door.from_behind(shown);
            let there = kept.cells.entry(door.cell).or_default();
            let own = Arc::clone(&own_now);
            let at = moment(&theirs);
            let all = there.with((&theirs, level), &[(back, &swap.level, own)], at);
            let coming = Coming {
                level: level.clone(),
                snapshot: all,
            };
            to.expected.0.insert(door.cell, coming);
        }
    }
    kept.cells.insert(shown, here);
    kept.last = Some((shown, swap.generation, doors));
    is_due
}

/// Those of `seen` through which the player can look, and all that are shut. The picture can have a
/// shut door in a doorway that is open for the host.
fn open_and_shut(
    seen: &SeenDoorways,
    shut: &ShutDoorways,
    drawn: Option<&DrawnOpen>,
) -> (Vec<SeenDoorway>, Vec<SeenDoorway>) {
    let is_open = |door: &SeenDoorway| drawn.is_none_or(|drawn| drawn.contains(door.portal));
    let (open, mut closed): (Vec<_>, Vec<_>) = seen.0.iter().copied().partition(is_open);
    closed.extend(&shut.0);
    (open, closed)
}

/// Puts the people behind the doorways into the snapshots that are drawn, after the frame of the
/// client.
#[allow(clippy::too_many_arguments)]
pub(crate) fn bring(
    (joined, own, mut swap, loading): (Res<Joined>, Res<OwnView>, ResMut<SceneSwap>, Res<Loading>),
    (seen, shut, drawn): (Res<SeenDoorways>, Res<ShutDoorways>, Option<Res<DrawnOpen>>),
    (seat, time): (Res<OwnSeat>, Res<Time<Real>>),
    mut presented: ResMut<PresentedSnapshot>,
    (mut people, mut expected): (ResMut<People>, ResMut<Expected>),
    (mut walls, mut before): (ResMut<WallsBehind>, ResMut<Before>),
    mut kept: ResMut<Kept>,
) {
    let (open, shut) = open_and_shut(&seen, &shut, drawn.as_deref());
    let mut step = None;
    let to = Brought {
        presented: &mut presented,
        people: &mut people,
        step: &mut step,
        expected: expected.bypass_change_detection(),
        walls: &mut walls,
        before: &mut before,
    };
    let is_new = bring_into(
        &mut kept,
        (&*joined, &own, &swap),
        (&open, &shut),
        (seat.0, !loading.active, time.delta_secs()),
        to,
    );
    if is_new {
        expected.set_changed();
    }
    if let Some(step) = step {
        info!(target: "net", portal = step.portal, "a step through a doorway, the views go on");
        swap.step = Some(step);
    }
}

/// The fact `doorways` of a dump: each doorway of the shown cell with its cell, its place and its
/// size in metres, whether it is open, and whether the scene behind it is there. `people` has the
/// numbers of those who are drawn behind a doorway, each with the number of the portal.
fn tell(
    (due, mut facts): (Res<console::DumpDue>, ResMut<console::DumpFacts>),
    (seen, shut, drawn): (Res<SeenDoorways>, Res<ShutDoorways>, Option<Res<DrawnOpen>>),
    people: Res<People>,
    scenes: Option<Res<ActiveScenes>>,
) {
    if !due.0 {
        return;
    }
    let has_scene = |cell: CellId| {
        let scenes = scenes.as_deref().into_iter().flat_map(ActiveScenes::iter);
        { scenes }.any(|(_, entry)| entry.sim_cell == Some(cell) && entry.root.is_some())
    };
    let door = |door: &SeenDoorway, is_open: bool| {
        serde_json::json!({
            "portal": door.portal,
            "cell": door.cell.0,
            "at": door.at.translation.to_array(),
            "half": door.half.to_array(),
            "open": is_open,
            "scene": has_scene(door.cell),
        })
    };
    let (open, shut) = open_and_shut(&seen, &shut, drawn.as_deref());
    let open = open.iter().map(|open| door(open, true));
    let shut = shut.iter().map(|shut| door(shut, false));
    let people: Vec<[u32; 2]> = (people.behind.iter())
        .map(|(who, portal)| [who.0, *portal])
        .collect();
    let doorways: Vec<_> = open.chain(shut).collect();
    let fact = serde_json::json!({ "doorways": doorways, "people": people });
    facts.0.insert("doorways".into(), fact);
}

/// The models that are right under the scene's root and can be on either side of a doorway.
type Roaming = (Or<(With<ForNow>, With<Away>)>, Without<GoesWith>);

/// What [`mark`] looks through.
#[derive(SystemParam)]
pub(crate) struct Marked<'w, 's> {
    marked: Query<'w, 's, &'static Behind>,
    roaming: Query<'w, 's, (Entity, &'static Transform, &'static ChildOf), Roaming>,
    belonging: Query<'w, 's, (Entity, &'static GoesWith)>,
    parents: Query<'w, 's, &'static ChildOf>,
}

/// Whether `at` (metres of that cell) is in a room of the cell with this level and this scene.
fn is_in_cell(level: &Level, scene: Option<(&LoadedScene, &Culling)>, at: Vec3) -> bool {
    crate::ship_inside::is_in_rooms(level, at)
        .or_else(|| scene.map(|(scene, culling)| culling.holds(&scene.rooms, at)))
        .unwrap_or(false)
}

/// Whether `at` (metres) is in the passage right behind `doorway`. A ship's own airlock is there
/// too, but whoever looks through the opening sees the other cell in its place.
fn is_in_passage(doorway: &SeenDoorway, at: Vec3) -> bool {
    let at = doorway.at.inverse().transform_point3(at);
    let half = doorway.half + PASSAGE_ASIDE_M;
    (0.0..PASSAGE_M).contains(&at.x) && at.yz().abs().cmple(half).all()
}

/// The doorway behind which something at `at` (metres) is. It has to be in the passage right behind
/// the opening or in a room of the cell behind the doorway. What flies in front of a window is not,
/// and it stays seen through the window. `is_here` says whether the place is in a room of the shown
/// cell.
fn portal_at(
    at: Vec3,
    (walls, scenes): (&WallsBehind, Option<&ActiveScenes>),
    is_here: impl Fn(Vec3) -> bool,
) -> Option<u32> {
    let is_there = |behind: &&BehindDoorway| {
        let cell = behind.doorway().cell;
        let scene = scenes.and_then(|scenes| {
            let (_, entry) = (scenes.iter()).find(|(_, entry)| entry.sim_cell == Some(cell))?;
            Some((&*entry.scene, &entry.area_data.as_ref()?.culling))
        });
        let there = Vec3::from_array(behind.there_metres(at));
        is_in_cell(behind.walls().0, scene, there)
    };
    let mut beyond = walls
        .iter()
        .filter(|behind| behind.doorway().is_beyond(at))
        .peekable();
    beyond.peek()?;
    let mut doorways = walls.iter().map(BehindDoorway::doorway);
    if let Some(doorway) = doorways.find(|doorway| is_in_passage(doorway, at)) {
        return Some(doorway.portal);
    }
    if is_here(at) {
        return None;
    }
    let found = beyond.find(is_there)?;
    Some(found.doorway().portal)
}

/// Marks everything that is drawn in the shown scene and is behind a doorway: the bodies of the
/// people there, their blades, and the shots, the blasts and the effects at places in that cell.
/// Takes the mark from what came into the shown cell.
pub(crate) fn mark(
    (people, roots, walls): (Res<People>, Res<BodyRoots>, Res<WallsBehind>),
    (primary, culling, swap): (PrimaryScene, Option<Res<Culling>>, Option<Res<SceneSwap>>),
    things: Marked,
    mut had: Local<BTreeMap<Entity, u32>>,
    mut commands: Commands,
) {
    if people.is_empty() && walls.is_empty() && had.is_empty() {
        return;
    }
    let mut now: BTreeMap<Entity, u32> = (people.behind.iter())
        .filter_map(|(id, portal)| Some((*roots.0.get(id)?, *portal)))
        .collect();
    if let Some(swap) = swap.as_deref().filter(|_| !walls.is_empty()) {
        let scene = primary.get().zip(culling.as_deref());
        let is_here = |at: Vec3| is_in_cell(&swap.level, scene, at);
        for (entity, place, parent) in &things.roaming {
            if Some(parent.parent()) != primary.root() {
                continue;
            }
            let there = (&*walls, primary.scenes());
            if let Some(portal) = portal_at(place.translation, there, is_here) {
                now.insert(entity, portal);
            }
        }
    }
    if !now.is_empty() {
        let belongs = |(entity, of): (Entity, &GoesWith)| {
            let mut above = std::iter::once(of.0).chain(things.parents.iter_ancestors(of.0));
            Some((entity, above.find_map(|above| now.get(&above).copied())?))
        };
        let belonging: Vec<_> = things.belonging.iter().filter_map(belongs).collect();
        now.extend(belonging);
    }
    for entity in had.keys().filter(|entity| !now.contains_key(entity)) {
        if things.marked.contains(*entity) {
            commands.entity(*entity).try_remove::<Behind>();
        }
    }
    for (entity, portal) in &now {
        let marked = things.marked.get(*entity);
        if !marked.is_ok_and(|behind| behind.0 == *portal) {
            commands.entity(*entity).try_insert(Behind(*portal));
        }
    }
    *had = now;
}

pub struct BehindPlugin;

impl Plugin for BehindPlugin {
    fn build(&self, app: &mut App) {
        app.init_session_resource::<SeenDoorways>()
            .init_session_resource::<ShutDoorways>()
            .init_session_resource::<People>()
            .init_session_resource::<Expected>()
            .init_session_resource::<Before>()
            .init_session_resource::<WallsBehind>()
            .init_session_resource::<Twins>()
            .init_session_resource::<Kept>()
            .add_systems(
                PostUpdate,
                (
                    mark.after(crate::play_view::Drawn)
                        .before(bevy::transform::TransformSystems::Propagate)
                        .run_if(resource_exists::<BodyRoots>),
                    tell.run_if(resource_exists::<console::DumpFacts>),
                ),
            );
    }
}
