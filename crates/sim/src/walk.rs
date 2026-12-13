//! Walking a route (I27): from a character where it stands to a place,
//! over the level's navigation mesh (`collision::nav`), and the command
//! that walks it there, as a player's hands would (C14): look at the next
//! corner, run.
//!
//! Routes are worked out again whenever they are needed (a route across
//! the Endar Spire's corridors takes about 12 µs), so a walk keeps only
//! where it is going and the corner it is making for (`Walker`).

use std::sync::Arc;

use collision::UNIT;

use crate::combat::mind;
use crate::input::Command;
use crate::math::{self, Vec3};
use crate::module::{ObjectData, ObjectKind, TRIGGER_REACH_M, inside_outline};
use crate::motion::{self, Anim, MotionState};
use crate::script::{MoveRates, STUCK_STALLS};
use crate::snapshot::{ObjectState, SimId};
use crate::wire::{DecodeError, Reader, Writer, read_fixed, write_fixed};
use crate::world::{Level, near_door};

/// How far a route keeps a body's centre off the walls where it turns
/// (units): JA's half-width and a hand more, as KOTOR's walkmeshes run on
/// under the walls' feet. The navigation mesh is baked for it.
pub const CLEARANCE: f32 = rules::walking::route::CLEARANCE;

/// A character this close to a corner (units, seen from above) has
/// reached it; so has one this close to the way on from it.
pub const REACHED: f32 = rules::walking::route::REACHED;

fn pass_units(book: &rules::RuleBook) -> f32 {
    2.0 * motion::HALF_WIDTH + book.walking.route.pass_margin
}

/// The navigation mesh's face under a point (metres): its floor within
/// `floor_below_m` under it or `floor_above_m` over it (`JaBox`).
fn face_under(nav: &collision::nav::NavMesh, point: Vec3, book: &rules::RuleBook) -> Option<u32> {
    face_under_profile(nav, point, collision::nav::NavProfile::JaBox, book)
}

fn face_under_profile(
    nav: &collision::nav::NavMesh,
    point: Vec3,
    profile: collision::nav::NavProfile,
    book: &rules::RuleBook,
) -> Option<u32> {
    nav.locate_profile(
        point,
        book.walking.searches.floor_below_m,
        book.walking.searches.floor_above_m,
        profile,
    )
}

/// Narrow-gap cost parameters for [`collision::nav::NavProfile::Walkmesh`].
pub fn walkmesh_costs() -> collision::nav::WalkmeshCosts {
    walkmesh_costs_with_rules(&rules::DEFAULTS)
}

/// [`walkmesh_costs`] reading a live [`rules::RuleBook`].
pub fn walkmesh_costs_with_rules(book: &rules::RuleBook) -> collision::nav::WalkmeshCosts {
    collision::nav::WalkmeshCosts {
        preferred_clear_mm: book.walking.walkmesh.preferred_clear_mm,
        narrow_max_pct: book.walking.walkmesh.narrow_max_pct,
    }
}

/// Whole-millimetre off-mesh link penalties read from `book`.
pub fn link_penalties_with_rules(book: &rules::RuleBook) -> collision::nav::LinkPenalties {
    collision::nav::LinkPenalties {
        drop_penalty_mm: book.walking.links.drop_penalty_mm,
        jump_penalty_mm: book.walking.links.jump_penalty_mm,
    }
}

/// Whether `at` (actor origin, units) stands on the same floor height as `spot`
/// (origin, units), within the rule book's `floor_above_m` / `floor_below_m`
/// vertical search window.
pub fn on_floor_of(at: Vec3, spot: Vec3, book: &rules::RuleBook) -> bool {
    let over = (at[2] - spot[2]) * UNIT;
    let searches = &book.walking.searches;
    (-searches.floor_above_m..=searches.floor_below_m).contains(&over)
}

/// Converts a navigation-mesh floor point (metres) to a standing actor origin
/// (units).
pub fn floor_to_origin(floor_m: Vec3) -> Vec3 {
    let [x, y, z] = math::scale(floor_m, 1.0 / UNIT);
    [x, y, z - motion::SOLE_Z]
}

/// Hard cap on active navigation link crossings persisted in
/// [`crate::snapshot::Snapshot::link_crossings`].
pub const MAX_LINK_CROSSINGS: usize = 128;

/// Phase of an active off-mesh navigation link crossing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkPhase {
    /// Walking on-foot along the funnelled corridor toward `leave`.
    Approach,
    /// `JaDefault` jump only: lining up and accelerating along `leave -> land`
    /// until forward speed reaches `run_up` or the actor crosses the take-off
    /// lip.
    AlignAndRunUp,
    /// Airborne or stepping off the ledge toward `land`.
    InTransit,
}

impl LinkPhase {
    pub(crate) fn from_u8(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Approach),
            1 => Some(Self::AlignAndRunUp),
            2 => Some(Self::InTransit),
            _ => None,
        }
    }
}

/// Explicit deterministic state of an active off-mesh navigation link crossing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LinkCrossing {
    pub phase: LinkPhase,
    pub link_index: u32,
    pub reverse: bool,
    pub kind: collision::nav::LinkKind,
    /// Actor origin (units) at take-off.
    pub leave: Vec3,
    /// Actor origin (units) at landing.
    pub land: Vec3,
    /// Sim clock (ms) when the current phase started.
    pub phase_since_ms: u64,
    /// `GroundNav` deterministic arc start origin (units).
    pub arc_start: Vec3,
    /// `GroundNav` deterministic arc duration (ms).
    pub arc_duration_ms: u32,
    /// `GroundNav` deterministic arc apex height (world Z in units).
    pub arc_apex_units: f32,
}

impl LinkCrossing {
    /// Starts an [`LinkPhase::Approach`] crossing for `planned`.
    pub fn approach(
        planned: collision::nav::PlannedLink,
        leave: Vec3,
        land: Vec3,
        now_ms: u64,
    ) -> Self {
        Self {
            phase: LinkPhase::Approach,
            link_index: planned.link_index,
            reverse: planned.reverse,
            kind: planned.kind,
            leave,
            land,
            phase_since_ms: now_ms,
            arc_start: leave,
            arc_duration_ms: 0,
            arc_apex_units: leave[2].max(land[2]),
        }
    }

    /// Starts a [`LinkPhase::InTransit`] crossing immediately for `GroundNav`
    /// ballistic arc execution.
    #[allow(clippy::too_many_arguments)]
    pub fn in_transit_arc(
        link_index: u32,
        reverse: bool,
        kind: collision::nav::LinkKind,
        leave: Vec3,
        land: Vec3,
        arc_start: Vec3,
        now_ms: u64,
        effective_speed_mps: f32,
        book: &rules::RuleBook,
    ) -> Self {
        let (arc_duration_ms, arc_apex_units) =
            build_ground_nav_arc(kind, arc_start, land, effective_speed_mps, book);
        Self {
            phase: LinkPhase::InTransit,
            link_index,
            reverse,
            kind,
            leave,
            land,
            phase_since_ms: now_ms,
            arc_start,
            arc_duration_ms,
            arc_apex_units,
        }
    }

    fn encode(&self, out: &mut Writer) {
        out.u8(self.phase as u8);
        out.u32(self.link_index);
        out.u8(u8::from(self.reverse));
        out.u8(match self.kind {
            collision::nav::LinkKind::Jump => 0,
            collision::nav::LinkKind::Drop => 1,
        });
        for value in self
            .leave
            .into_iter()
            .chain(self.land)
            .chain(self.arc_start)
        {
            out.f32(value);
        }
        out.u64(self.phase_since_ms);
        out.u32(self.arc_duration_ms);
        out.f32(self.arc_apex_units);
    }

    fn decode(input: &mut Reader) -> Result<Self, DecodeError> {
        let phase_at = input.at();
        let phase = LinkPhase::from_u8(input.u8()?)
            .ok_or_else(|| input.invalid("link crossing phase", phase_at))?;
        let link_index = input.u32()?;
        let rev_at = input.at();
        let reverse = match input.u8()? {
            0 => false,
            1 => true,
            _ => return Err(input.invalid("link crossing reverse flag", rev_at)),
        };
        let kind_at = input.at();
        let kind = match input.u8()? {
            0 => collision::nav::LinkKind::Jump,
            1 => collision::nav::LinkKind::Drop,
            _ => return Err(input.invalid("link crossing kind", kind_at)),
        };
        let vec_at = input.at();
        let leave = [input.f32()?, input.f32()?, input.f32()?];
        let land = [input.f32()?, input.f32()?, input.f32()?];
        let arc_start = [input.f32()?, input.f32()?, input.f32()?];
        if !leave
            .into_iter()
            .chain(land)
            .chain(arc_start)
            .all(f32::is_finite)
        {
            return Err(input.invalid("link crossing coordinates", vec_at));
        }
        let phase_since_ms = input.u64()?;
        let arc_duration_ms = input.u32()?;
        let apex_at = input.at();
        let arc_apex_units = input.f32()?;
        if !arc_apex_units.is_finite() {
            return Err(input.invalid("link crossing arc apex", apex_at));
        }
        Ok(Self {
            phase,
            link_index,
            reverse,
            kind,
            leave,
            land,
            phase_since_ms,
            arc_start,
            arc_duration_ms,
            arc_apex_units,
        })
    }

    pub(crate) fn encode_list(list: &[(SimId, Self)], out: &mut Writer) {
        let count = list.len().min(MAX_LINK_CROSSINGS);
        out.u16(count as u16);
        for (actor, crossing) in &list[..count] {
            out.u32(actor.0);
            crossing.encode(out);
        }
    }

    pub(crate) fn decode_list(input: &mut Reader) -> Result<Vec<(SimId, Self)>, DecodeError> {
        let at = input.at();
        let count = usize::from(input.u16()?);
        if count > MAX_LINK_CROSSINGS {
            return Err(input.invalid("link crossings count", at));
        }
        let mut out = Vec::with_capacity(count);
        for _ in 0..count {
            let actor_at = input.at();
            let actor = SimId(input.u32()?);
            if out.last().is_some_and(|(last, _)| *last >= actor) {
                return Err(input.invalid("link crossings order", actor_at));
            }
            out.push((actor, Self::decode(input)?));
        }
        Ok(out)
    }
}

/// Computes deterministic `(duration_ms, apex_z_units)` for a `GroundNav` link
/// crossing arc from `arc_start` to `land`.
pub fn build_ground_nav_arc(
    kind: collision::nav::LinkKind,
    arc_start: Vec3,
    land: Vec3,
    effective_speed_mps: f32,
    book: &rules::RuleBook,
) -> (u32, f32) {
    let horiz_m = math::flat_distance(arc_start, land) * UNIT;
    let speed = effective_speed_mps.max(1.0);
    match kind {
        collision::nav::LinkKind::Jump => {
            let duration_ms = ((horiz_m / speed) * 1000.0).round().clamp(240.0, 1200.0) as u32;
            let apex_z = arc_start[2].max(land[2]) + book.walking.links.arc_lip_m / UNIT;
            (duration_ms, apex_z)
        }
        collision::nav::LinkKind::Drop => {
            let drop_m = ((arc_start[2] - land[2]) * UNIT).max(0.0);
            let g_mps2 = (book.movement.air.gravity * UNIT).max(1.0);
            let step_off_s = (horiz_m / speed) * 0.35;
            let fall_s = (2.0 * drop_m / g_mps2).sqrt();
            let horiz_min_s = horiz_m / speed;
            let total_s = (step_off_s + fall_s).max(horiz_min_s);
            let duration_ms = (total_s * 1000.0).round().clamp(180.0, 2000.0) as u32;
            (duration_ms, arc_start[2].max(land[2]))
        }
    }
}

/// Whether `player` has landed cleanly on the far side of `crossing`.
pub fn link_landed(
    level: &Level,
    player: &MotionState,
    crossing: &LinkCrossing,
    book: &rules::RuleBook,
) -> bool {
    if player.ground.is_none() {
        return false;
    }
    if (player.origin[2] - crossing.land[2]).abs() > motion::STEP_HEIGHT {
        return false;
    }
    if math::flat_distance(player.origin, crossing.land) <= book.walking.links.land_radius {
        return true;
    }
    let dir = [
        crossing.land[0] - crossing.leave[0],
        crossing.land[1] - crossing.leave[1],
    ];
    let past_lip = (player.origin[0] - crossing.leave[0]) * dir[0]
        + (player.origin[1] - crossing.leave[1]) * dir[1]
        > 0.0;
    if !past_lip {
        return false;
    }
    level.nav().is_some_and(|nav| {
        let Some(link) = nav.links.get(crossing.link_index as usize) else {
            return false;
        };
        let (leave_face, target_face) = if crossing.reverse {
            (link.to_face, link.from_face)
        } else {
            (link.from_face, link.to_face)
        };
        let (Some(leave_f), Some(target_f)) = (
            nav.faces.get(leave_face as usize),
            nav.faces.get(target_face as usize),
        ) else {
            return false;
        };
        if target_f.island == leave_f.island {
            return false;
        }
        let Some(here_face) = face_under_profile(
            nav,
            soles(player.origin),
            collision::nav::NavProfile::Walkmesh,
            book,
        ) else {
            return false;
        };
        nav.faces[here_face as usize].island == target_f.island
    })
}

#[cfg(feature = "probes")]
std::thread_local! {
    static REPLAN_COUNT: std::cell::Cell<u16> = const { std::cell::Cell::new(0) };
    static COUNTING_REPLANS: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
}

#[cfg(feature = "probes")]
fn note_replan() {
    if COUNTING_REPLANS.with(std::cell::Cell::get) {
        REPLAN_COUNT.with(|count| count.set(count.get().saturating_add(1)));
    }
}

#[cfg(not(feature = "probes"))]
fn note_replan() {}

/// Clears the thread's `NavMesh` search counter before stepping a mover.
#[cfg(feature = "probes")]
pub(crate) fn reset_replans() {
    REPLAN_COUNT.with(|count| count.set(0));
}

/// Reads and clears the `NavMesh` searches executed since `reset_replans`.
#[cfg(feature = "probes")]
pub(crate) fn take_replans() -> u16 {
    REPLAN_COUNT.with(|count| count.replace(0))
}

/// Runs `f` without counting its `NavMesh` searches as walker replans.
#[cfg(feature = "probes")]
pub(crate) fn without_replans<R>(f: impl FnOnce() -> R) -> R {
    let was = COUNTING_REPLANS.with(|flag| flag.replace(false));
    let out = f();
    COUNTING_REPLANS.with(|flag| flag.set(was));
    out
}

/// Flat distance (mm) between two points (origins, units).
fn flat_distance_mm(a: Vec3, b: Vec3) -> u32 {
    (f64::from(math::flat_distance(a, b) * UNIT) * 1000.0)
        .round()
        .clamp(0.0, f64::from(u32::MAX)) as u32
}

/// Flat polyline length (mm) from `from` through `corners` (origins, units).
pub fn polyline_mm(from: Vec3, corners: &[Vec3]) -> u32 {
    let mut at = from;
    let mut total_m = 0.0f64;
    for &corner in corners {
        total_m += f64::from(math::flat_distance(at, corner) * UNIT);
        at = corner;
    }
    (total_m * 1000.0).round().clamp(0.0, f64::from(u32::MAX)) as u32
}

/// A standing character's soles (metres) from its origin (units).
fn soles(origin: Vec3) -> Vec3 {
    let [x, y, z] = origin;
    math::scale([x, y, z + motion::SOLE_Z], UNIT)
}

/// Whether a walker may go where the level's entity `index` (the module's
/// placement of that number) stands in `state`: through a door that is
/// open or opens (a walker opens it, as a player does with use), a door
/// that leads out of the module too: its link is its use's, a player's
/// click (as reone has it), while a walker opens it as any
/// other (K1's cantinas keep the NPCs' way out, `p_exit` and the trigger
/// that takes them out of play, past their door to the Lower City); never
/// through a locked door or a placeable; always where one out of play stood.
pub fn passable(level: &Level, index: u32, state: ObjectState) -> bool {
    // Out of play (destroyed): nothing stands there.
    if state.state == collision::GONE {
        return true;
    }
    level.placed().get(index as usize).is_some_and(|object| {
        object.kind == ObjectKind::Door && (state.state != 0 || state.opens(object.opens))
    })
}

/// Whether the level's entity `index` is a door.
fn is_door(level: &Level, index: u32) -> bool {
    level
        .placed()
        .get(index as usize)
        .is_some_and(|object| object.kind == ObjectKind::Door)
}

/// The corners of a route from a character standing at `from` to one
/// standing at `to` (origins, units), where a standing character's origin
/// would be at each; the goal last; through the objects `state` says
/// (`passable` with each one's state). `None` without a navigation mesh,
/// off it, or when no way leads there.
pub fn route(
    level: &Level,
    from: Vec3,
    to: Vec3,
    state: &dyn Fn(u32) -> ObjectState,
) -> Option<Vec<Vec3>> {
    route_with_rules(level, from, to, state, &rules::DEFAULTS)
}

/// [`route`] reading a live [`rules::RuleBook`].
pub fn route_with_rules(
    level: &Level,
    from: Vec3,
    to: Vec3,
    state: &dyn Fn(u32) -> ObjectState,
    book: &rules::RuleBook,
) -> Option<Vec<Vec3>> {
    route_round_with_rules(level, from, to, state, &|_| false, book)
}

/// Whether a way leads a walker standing at `from` (its origin, units) to
/// `to` through the objects `state` says: a route from where it stands, or,
/// off the navigation mesh, from where it steps back on to it (`back_on`)
/// when that is within `REACHED`, as its walk goes (`Walker::plan`); one
/// farther off has no way (a Vulkar patrol droid told otherwise walked on
/// and on and never came to its fight). A level with no mesh is open.
pub fn leads(level: &Level, from: Vec3, to: Vec3, state: &dyn Fn(u32) -> ObjectState) -> bool {
    leads_with_rules(level, from, to, state, &rules::DEFAULTS)
}

/// [`leads`] reading a live [`rules::RuleBook`].
pub fn leads_with_rules(
    level: &Level,
    from: Vec3,
    to: Vec3,
    state: &dyn Fn(u32) -> ObjectState,
    book: &rules::RuleBook,
) -> bool {
    leads_profile(
        level,
        from,
        to,
        state,
        collision::nav::NavProfile::JaBox,
        collision::nav::LinkCaps::NONE,
        book,
    )
}

/// [`leads`] on [`collision::nav::NavProfile::Walkmesh`].
#[cfg_attr(not(feature = "probes"), allow(dead_code))]
pub fn leads_walkmesh(
    level: &Level,
    from: Vec3,
    to: Vec3,
    state: &dyn Fn(u32) -> ObjectState,
) -> bool {
    leads_walkmesh_with_rules(level, from, to, state, &rules::DEFAULTS)
}

/// [`leads_walkmesh`] reading a live [`rules::RuleBook`].
pub fn leads_walkmesh_with_rules(
    level: &Level,
    from: Vec3,
    to: Vec3,
    state: &dyn Fn(u32) -> ObjectState,
    book: &rules::RuleBook,
) -> bool {
    leads_profile(
        level,
        from,
        to,
        state,
        collision::nav::NavProfile::Walkmesh,
        collision::nav::LinkCaps::NONE,
        book,
    )
}

/// [`leads_walkmesh_with_rules`] using an actor's navigation link capabilities
/// (`LinkCaps`) when the level's mesh carries off-mesh links.
pub fn leads_walkmesh_with_links_rules(
    level: &Level,
    from: Vec3,
    to: Vec3,
    state: &dyn Fn(u32) -> ObjectState,
    caps: collision::nav::LinkCaps,
    book: &rules::RuleBook,
) -> bool {
    leads_profile(
        level,
        from,
        to,
        state,
        collision::nav::NavProfile::Walkmesh,
        caps,
        book,
    )
}

fn leads_profile(
    level: &Level,
    from: Vec3,
    to: Vec3,
    state: &dyn Fn(u32) -> ObjectState,
    profile: collision::nav::NavProfile,
    caps: collision::nav::LinkCaps,
    book: &rules::RuleBook,
) -> bool {
    let Some(nav) = level.nav() else {
        return true;
    };
    if !nav.links.is_empty() && caps.allows_any() {
        return route_round_avoid_with_links_rules(
            level,
            from,
            to,
            state,
            &|_| false,
            profile,
            0,
            &[],
            caps,
            &|_| true,
            book,
        )
        .is_some()
            || back_on_profile(level, from, profile, book)
                .filter(|on| math::flat_distance(*on, from) <= REACHED)
                .is_some_and(|on| {
                    route_round_avoid_with_links_rules(
                        level,
                        on,
                        to,
                        state,
                        &|_| false,
                        profile,
                        0,
                        &[],
                        caps,
                        &|_| true,
                        book,
                    )
                    .is_some()
                });
    }
    route_round_profile_with_rules(level, from, to, state, &|_| false, profile, book).is_some()
        || back_on_profile(level, from, profile, book)
            .filter(|on| math::flat_distance(*on, from) <= REACHED)
            .is_some_and(|on| {
                route_round_profile_with_rules(level, on, to, state, &|_| false, profile, book)
                    .is_some()
            })
}

/// `route`, keeping off the faces of the navigation mesh `walled` names (by
/// number) but the goal's: the floor under a trigger a walk goes round
/// (`faces_under`).
pub fn route_round(
    level: &Level,
    from: Vec3,
    to: Vec3,
    state: &dyn Fn(u32) -> ObjectState,
    walled: &dyn Fn(u32) -> bool,
) -> Option<Vec<Vec3>> {
    route_round_with_rules(level, from, to, state, walled, &rules::DEFAULTS)
}

/// [`route_round`] reading a live [`rules::RuleBook`].
pub fn route_round_with_rules(
    level: &Level,
    from: Vec3,
    to: Vec3,
    state: &dyn Fn(u32) -> ObjectState,
    walled: &dyn Fn(u32) -> bool,
    book: &rules::RuleBook,
) -> Option<Vec<Vec3>> {
    route_round_profile_with_rules(
        level,
        from,
        to,
        state,
        walled,
        collision::nav::NavProfile::JaBox,
        book,
    )
}

/// `route_round` parameterized by [`collision::nav::NavProfile`]. Under
/// `Walkmesh`, `walk::clear` and `fit_legs` are skipped so every leg stays
/// strictly on `.wok`.
pub fn route_round_profile(
    level: &Level,
    from: Vec3,
    to: Vec3,
    state: &dyn Fn(u32) -> ObjectState,
    walled: &dyn Fn(u32) -> bool,
    profile: collision::nav::NavProfile,
) -> Option<Vec<Vec3>> {
    route_round_profile_with_rules(level, from, to, state, walled, profile, &rules::DEFAULTS)
}

/// [`route_round_profile`] reading a live [`rules::RuleBook`].
pub fn route_round_profile_with_rules(
    level: &Level,
    from: Vec3,
    to: Vec3,
    state: &dyn Fn(u32) -> ObjectState,
    walled: &dyn Fn(u32) -> bool,
    profile: collision::nav::NavProfile,
    book: &rules::RuleBook,
) -> Option<Vec<Vec3>> {
    route_round_avoid_with_rules(level, from, to, state, walled, profile, 0, &[], book)
}

/// `route_round_profile` with optional entry-charged [`collision::nav::BlockerDisk`]
/// avoidance zones (`blocker_penalty_mm`).
#[allow(clippy::too_many_arguments)]
pub fn route_round_avoid(
    level: &Level,
    from: Vec3,
    to: Vec3,
    state: &dyn Fn(u32) -> ObjectState,
    walled: &dyn Fn(u32) -> bool,
    profile: collision::nav::NavProfile,
    blocker_penalty_mm: u32,
    blockers: &[collision::nav::BlockerDisk],
) -> Option<Vec<Vec3>> {
    route_round_avoid_with_rules(
        level,
        from,
        to,
        state,
        walled,
        profile,
        blocker_penalty_mm,
        blockers,
        &rules::DEFAULTS,
    )
}

/// [`route_round_avoid`] reading a live [`rules::RuleBook`].
#[allow(clippy::too_many_arguments)]
pub fn route_round_avoid_with_rules(
    level: &Level,
    from: Vec3,
    to: Vec3,
    state: &dyn Fn(u32) -> ObjectState,
    walled: &dyn Fn(u32) -> bool,
    profile: collision::nav::NavProfile,
    blocker_penalty_mm: u32,
    blockers: &[collision::nav::BlockerDisk],
    book: &rules::RuleBook,
) -> Option<Vec<Vec3>> {
    let nav = level.nav()?;
    let start = soles(from);
    let shut = face_under_profile(nav, start, profile, book)
        .and_then(|face| nav.faces[face as usize].entity)
        .filter(|index| {
            level.placed().get(*index as usize).is_some_and(|object| {
                object.kind == ObjectKind::Placeable
                    || object.kind == ObjectKind::Door && !passable(level, *index, state(*index))
            })
        });
    let mut starts = shut.map_or_else(Vec::new, |door| {
        outside_profile(nav, start, door, profile, book)
    });
    starts.push(start);
    let costs = match profile {
        collision::nav::NavProfile::JaBox => collision::nav::WalkmeshCosts::NONE,
        collision::nav::NavProfile::Walkmesh => walkmesh_costs_with_rules(book),
    };
    let finished = |raw: &[Vec3]| {
        let last = raw.len().saturating_sub(1);
        let mut corners: Vec<Vec3> = raw
            .iter()
            .enumerate()
            .map(|(at, corner)| {
                let [x, y, z] = math::scale(*corner, 1.0 / UNIT);
                let origin = [x, y, z - motion::SOLE_Z];
                if profile == collision::nav::NavProfile::Walkmesh || at == last {
                    origin
                } else {
                    clear_with_rules(level, origin, book)
                }
            })
            .collect();
        if profile == collision::nav::NavProfile::JaBox {
            fit_legs(level, from, &mut corners, book);
        }
        corners
    };
    // On `JaBox`, a route does not turn where a placeable leaves a standing
    // body no room. The mesh has floor between a placeable and a wall that the
    // placeable's own faces do not cover. A route over that floor sent a
    // player in Taris's Lower City into a rubble pile again and again. The
    // faces under such a corner are kept off and the route is planned again,
    // at most `placeable_tries` times. `Walkmesh` already bakes placeable
    // footprint clearance into its portals and plans once.
    let tries = match profile {
        collision::nav::NavProfile::JaBox => book.walking.searches.placeable_tries,
        collision::nav::NavProfile::Walkmesh => 0,
    };
    starts.into_iter().find_map(|start| {
        let mut kept_off: Vec<u32> = Vec::new();
        let mut first = None;
        for _ in 0..=tries {
            note_replan();
            let Some(raw) = nav.route_round_avoid(
                start,
                soles(to),
                false,
                &|index| passable(level, index, state(index)),
                &|face| walled(face) || kept_off.contains(&face),
                profile,
                costs,
                blocker_penalty_mm,
                blockers,
            ) else {
                break;
            };
            let corners = finished(&raw);
            if profile == collision::nav::NavProfile::Walkmesh {
                return Some(corners);
            }
            let turns = corners.len().saturating_sub(1);
            let inside = (0..turns).find(|at| level.in_placeable_with_rules(corners[*at], book));
            let faces: Vec<u32> = inside
                .into_iter()
                .flat_map(|at| faces_round(nav, soles(corners[at])))
                .filter(|face| !kept_off.contains(face))
                .collect();
            if faces.is_empty() {
                // No corner in a placeable, or nothing more to keep off.
                return Some(if inside.is_none() {
                    corners
                } else {
                    first.unwrap_or(corners)
                });
            }
            first.get_or_insert(corners);
            kept_off.extend(faces);
        }
        first
    })
}

/// [`route_round_avoid_with_rules`] extended with unified off-mesh navigation
/// links (`NavMesh::route_profile_with_links`). Short-circuits cleanly to
/// [`route_round_avoid_with_rules`] when `nav.links.is_empty()` or
/// `!link_caps.allows_any()`.
#[allow(clippy::too_many_arguments)]
pub fn route_round_avoid_with_links_rules(
    level: &Level,
    from: Vec3,
    to: Vec3,
    state: &dyn Fn(u32) -> ObjectState,
    walled: &dyn Fn(u32) -> bool,
    profile: collision::nav::NavProfile,
    blocker_penalty_mm: u32,
    blockers: &[collision::nav::BlockerDisk],
    link_caps: collision::nav::LinkCaps,
    link_ok: &dyn Fn(Vec3) -> bool,
    book: &rules::RuleBook,
) -> Option<(Vec<Vec3>, Option<collision::nav::PlannedLink>)> {
    let nav = level.nav()?;
    if nav.links.is_empty() || !link_caps.allows_any() {
        return route_round_avoid_with_rules(
            level,
            from,
            to,
            state,
            walled,
            profile,
            blocker_penalty_mm,
            blockers,
            book,
        )
        .map(|corners| (corners, None));
    }
    let start = soles(from);
    let shut = face_under_profile(nav, start, profile, book)
        .and_then(|face| nav.faces[face as usize].entity)
        .filter(|index| {
            level.placed().get(*index as usize).is_some_and(|object| {
                object.kind == ObjectKind::Placeable
                    || object.kind == ObjectKind::Door && !passable(level, *index, state(*index))
            })
        });
    let mut starts = shut.map_or_else(Vec::new, |door| {
        outside_profile(nav, start, door, profile, book)
    });
    starts.push(start);
    let costs = match profile {
        collision::nav::NavProfile::JaBox => collision::nav::WalkmeshCosts::NONE,
        collision::nav::NavProfile::Walkmesh => walkmesh_costs_with_rules(book),
    };
    let penalties = link_penalties_with_rules(book);
    let finished = |raw: &[Vec3]| {
        let last = raw.len().saturating_sub(1);
        let mut corners: Vec<Vec3> = raw
            .iter()
            .enumerate()
            .map(|(at, corner)| {
                let origin = floor_to_origin(*corner);
                if profile == collision::nav::NavProfile::Walkmesh || at == last {
                    origin
                } else {
                    clear_with_rules(level, origin, book)
                }
            })
            .collect();
        if profile == collision::nav::NavProfile::JaBox {
            fit_legs(level, from, &mut corners, book);
        }
        corners
    };
    let tries = match profile {
        collision::nav::NavProfile::JaBox => book.walking.searches.placeable_tries,
        collision::nav::NavProfile::Walkmesh => 0,
    };
    starts.into_iter().find_map(|start| {
        let mut kept_off: Vec<u32> = Vec::new();
        let mut first = None;
        for _ in 0..=tries {
            note_replan();
            let Some(planned) = nav.route_profile_with_links(
                start,
                soles(to),
                false,
                &|index| passable(level, index, state(index)),
                &|face| walled(face) || kept_off.contains(&face),
                profile,
                costs,
                blocker_penalty_mm,
                blockers,
                link_caps,
                penalties,
                link_ok,
            ) else {
                break;
            };
            let corners = finished(&planned.corners);
            if profile == collision::nav::NavProfile::Walkmesh {
                return Some((corners, planned.next_link));
            }
            let turns = corners.len().saturating_sub(1);
            let inside = (0..turns).find(|at| level.in_placeable_with_rules(corners[*at], book));
            let faces: Vec<u32> = inside
                .into_iter()
                .flat_map(|at| faces_round(nav, soles(corners[at])))
                .filter(|face| !kept_off.contains(face))
                .collect();
            if faces.is_empty() {
                return Some(if inside.is_none() {
                    (corners, planned.next_link)
                } else {
                    first.unwrap_or((corners, planned.next_link))
                });
            }
            first.get_or_insert((corners, planned.next_link));
            kept_off.extend(faces);
        }
        first
    })
}

/// Each leg of a route from `from` through `corners` (origins, units; the
/// last is the goal and stays) that a standing body does not walk straight
/// along (`Level::leg_fits_level`) shifted sideways, its corners moved
/// together (the start and the goal stay) to the nearest offset of the
/// `CLEAR_RINGS` where the box passes, each corner fitting and the floor
/// leading straight there, the leg before it passing too. KOTOR's walker is
/// a point, and a doorway's walkable floor may run on under the wall beside
/// it: Nar Shaddaa's refugee quad routed its upper level's doors at their
/// far ends, where the body met the wall and never touched the door.
fn fit_legs(level: &Level, from: Vec3, corners: &mut [Vec3], book: &rules::RuleBook) {
    let Some(nav) = level.nav() else {
        return;
    };
    let last = corners.len().saturating_sub(1);
    for at in 0..corners.len() {
        let point = |corners: &[Vec3], index: Option<usize>| index.map_or(from, |i| corners[i]);
        let before = at.checked_sub(1);
        let (start, end) = (point(corners, before), corners[at]);
        if level.leg_fits_level(start, end) {
            continue;
        }
        // The corners that may move: the leg's start unless it is `from`,
        // its end unless it is the goal.
        let (moves_start, moves_end) = (before.is_some(), at < last);
        if !moves_start && !moves_end {
            continue;
        }
        let (dx, dy) = (end[0] - start[0], end[1] - start[1]);
        let length = (dx * dx + dy * dy).sqrt();
        if length <= 0.0 {
            continue;
        }
        let side = [-dy / length, dx / length];
        let moved = |corner: Vec3, far: f32| {
            [
                corner[0] + side[0] * far,
                corner[1] + side[1] * far,
                corner[2],
            ]
        };
        let fits =
            |corner: Vec3, to: Vec3| level.fits_level(to) && nav.keeps_to(soles(corner), soles(to));
        let into = point(corners, before.and_then(|i| i.checked_sub(1)));
        let shifted = book
            .walking
            .searches
            .clear_rings
            .iter()
            .flat_map(|&far| [far, -far])
            .map(|far| {
                let new_start = if moves_start {
                    moved(start, far)
                } else {
                    start
                };
                let new_end = if moves_end { moved(end, far) } else { end };
                (new_start, new_end)
            })
            .find(|&(new_start, new_end)| {
                (!moves_end || fits(end, new_end))
                    && (!moves_start
                        || fits(start, new_start) && level.leg_fits_level(into, new_start))
                    && level.leg_fits_level(new_start, new_end)
            });
        if let Some((new_start, new_end)) = shifted {
            if let Some(i) = before {
                corners[i] = new_start;
            }
            corners[at] = new_end;
        }
    }
}

/// Whether each face of the navigation mesh (by number) lies under
/// `trigger`'s outline, seen from above, any part of it: a corner in the
/// outline, a point of the outline in the face, or their edges crossing;
/// on the trigger's floor (a corner within `TRIGGER_REACH_M` of its points'
/// heights). None without a mesh.
pub fn faces_under(level: &Level, trigger: &ObjectData) -> Vec<bool> {
    let Some(nav) = level.nav() else {
        return Vec::new();
    };
    if trigger.geometry.len() < 3 {
        return vec![false; nav.faces.len()];
    }
    let at = trigger.position;
    let outline: Vec<[f32; 2]> = trigger
        .geometry
        .iter()
        .map(|p| [at[0] + p[0], at[1] + p[1]])
        .collect();
    let (low, high) = trigger
        .geometry
        .iter()
        .fold((f32::MAX, f32::MIN), |(low, high), p| {
            (low.min(at[2] + p[2]), high.max(at[2] + p[2]))
        });
    let inside =
        |_: usize, p: [f32; 2]| inside_outline(&trigger.geometry, [p[0] - at[0], p[1] - at[1]]);
    faces_under_outlines(
        nav,
        &[outline],
        &inside,
        (low - TRIGGER_REACH_M, high + TRIGGER_REACH_M),
    )
}

/// The faces of the navigation mesh under the collision cells of a
/// placeable play made (`ObjectData::geometry`, pairs of corners in its own
/// frame, turned by its facing and stood at `at`, metres), by number: what a
/// walk plans round, as the mesh was baked before play made it.
pub fn faces_under_made(level: &Level, facts: &ObjectData, at: Vec3) -> Vec<bool> {
    level
        .nav()
        .map_or_else(Vec::new, |nav| made_faces(nav, facts, at))
}

/// The faces of the navigation mesh under the placeables play made
/// (`faces_under_made`, all of them at once), worked out again only when
/// the set of them changes: one made, moved or gone, or another level.
/// Derived from what the world shows (each made placeable's number, place
/// and facts), so a client works out the same as the authority.
#[derive(Debug, Default, Clone)]
pub struct MadeWalls {
    /// Each made placeable's number and place (bits), after the level's
    /// placements count and mesh size.
    key: Vec<(u32, [u32; 3])>,
    faces: Arc<[bool]>,
}

impl MadeWalls {
    /// The faces under the placeables `made` names (each one's number and
    /// where it stands, metres) in `level`, their facts asked of `facts`
    /// only when the set changed; empty when none stands on a face.
    pub fn faces(
        &mut self,
        level: &Level,
        made: &[(u32, Vec3)],
        facts: &dyn Fn(u32) -> Option<Arc<ObjectData>>,
    ) -> &Arc<[bool]> {
        let size = level.nav().map_or(0, |nav| nav.faces.len() as u32);
        let same = self.key.first() == Some(&(u32::MAX, [level.placed().len() as u32, size, 0]))
            && self.key.len() == made.len() + 1
            && self.key[1..]
                .iter()
                .zip(made)
                .all(|(key, (index, at))| *key == (*index, at.map(f32::to_bits)));
        if !same {
            let mut under: Vec<bool> = Vec::new();
            for (index, at) in made {
                let Some(data) = facts(*index) else {
                    continue;
                };
                let faces = faces_under_made(level, &data, *at);
                under.resize(faces.len().max(under.len()), false);
                for (wall, face) in under.iter_mut().zip(faces) {
                    *wall |= face;
                }
            }
            self.faces = if under.contains(&true) {
                under.into()
            } else {
                Arc::new([])
            };
            self.key = std::iter::once((u32::MAX, [level.placed().len() as u32, size, 0]))
                .chain(
                    made.iter()
                        .map(|(index, at)| (*index, at.map(f32::to_bits))),
                )
                .collect();
        }
        &self.faces
    }

    /// `faces` for the placeables play made that `snapshot` shows in
    /// `level`: what a view or the playthrough, which hold snapshots, plan
    /// round as the sim's walks do.
    pub fn of_snapshot(
        &mut self,
        level: &Level,
        snapshot: &crate::snapshot::Snapshot,
    ) -> &Arc<[bool]> {
        let placed = level.placed().len() as u32;
        let made: Vec<(u32, Vec3)> = snapshot
            .entities
            .iter()
            .filter_map(|entity| match entity.kind {
                crate::snapshot::Kind::Object(ObjectKind::Placeable, index) if index >= placed => {
                    Some((index, entity.position))
                }
                _ => None,
            })
            .collect();
        let objects = std::cell::OnceCell::new();
        let facts = |index: u32| {
            objects
                .get_or_init(|| crate::instance::Instances::in_snapshot(level, snapshot))
                .facts(index)
                .cloned()
        };
        self.faces(level, &made, &facts)
    }
}

/// What a walk plans through: the doors (each object's state by its
/// placement, `passable`) and the faces it keeps off (`route_round`): the
/// faces under the placeables play made (`MadeWalls`); and the ways out
/// of the module a walk to a target stops before (`target::KeptIn`).
pub trait Ways {
    fn door(&self, index: u32) -> ObjectState;
    fn walls(&self, _face: u32) -> bool {
        false
    }
    /// Whether a body at `body` (metres, its movement box's origin) stands
    /// in a way out the walk is not to take.
    fn leads_out(&self, _body: Vec3) -> bool {
        false
    }
    /// Whether a walk that finds no way plans through the doors that will
    /// not open for it, walks up to the first and waits there until it
    /// opens (`ThroughShut`).
    fn waits_at_shut(&self) -> bool {
        false
    }
    /// Off-mesh navigation link abilities for this character.
    fn link_caps(&self) -> collision::nav::LinkCaps {
        collision::nav::LinkCaps::NONE
    }
    /// Optional filter on off-mesh link landing spots (metres, floor point),
    /// e.g. duel-ring boundary guards.
    fn link_ok(&self, _land_m: Vec3) -> bool {
        true
    }
    /// Whether locomotion runs in `LocomotionMode::GroundNav` (entering
    /// `InTransit` directly at `leave` for swept arc execution instead of
    /// `JaDefault` `AlignAndRunUp`).
    fn ground_nav(&self) -> bool {
        false
    }
    /// Actor's effective running speed (m/s) for `AlignAndRunUp` run-up checks
    /// and `GroundNav` arc duration.
    fn effective_run_mps(&self) -> f32 {
        let cap = self.link_caps().max_run_mps;
        if cap > 0.0 {
            cap
        } else {
            collision::jumps::KOTOR_RUN_SPEED_MPS
        }
    }
}

/// Wraps any [`Ways`] with actor link capabilities, `GroundNav` mode flag,
/// effective running speed, and an optional link landing filter.
pub struct WithLinks<'a> {
    pub ways: &'a dyn Ways,
    pub caps: collision::nav::LinkCaps,
    pub ground_nav: bool,
    pub run_mps: f32,
    pub allow_land: Option<&'a dyn Fn(Vec3) -> bool>,
}

impl<'a> WithLinks<'a> {
    pub fn new(
        ways: &'a dyn Ways,
        caps: collision::nav::LinkCaps,
        ground_nav: bool,
        run_mps: f32,
    ) -> Self {
        Self {
            ways,
            caps,
            ground_nav,
            run_mps,
            allow_land: None,
        }
    }

    pub fn with_allow_land(mut self, allow_land: &'a dyn Fn(Vec3) -> bool) -> Self {
        self.allow_land = Some(allow_land);
        self
    }
}

impl Ways for WithLinks<'_> {
    fn door(&self, index: u32) -> ObjectState {
        self.ways.door(index)
    }
    fn walls(&self, face: u32) -> bool {
        self.ways.walls(face)
    }
    fn leads_out(&self, body: Vec3) -> bool {
        self.ways.leads_out(body)
    }
    fn waits_at_shut(&self) -> bool {
        self.ways.waits_at_shut()
    }
    fn link_caps(&self) -> collision::nav::LinkCaps {
        self.caps
    }
    fn link_ok(&self, land_m: Vec3) -> bool {
        self.ways.link_ok(land_m) && self.allow_land.is_none_or(|f| f(land_m))
    }
    fn ground_nav(&self) -> bool {
        self.ground_nav
    }
    fn effective_run_mps(&self) -> f32 {
        if self.run_mps > 0.0 {
            self.run_mps
        } else if self.caps.max_run_mps > 0.0 {
            self.caps.max_run_mps
        } else {
            collision::jumps::KOTOR_RUN_SPEED_MPS
        }
    }
}

/// `ways`, and whether the walk waits at a shut door: true for a script's
/// move to an object (`script::actions::walks_to_doors`). Such a walk with
/// no way past the doors as they stand plans through those that will not
/// open for it (a locked door), walks up to the door and waits there, never
/// passing it, and walks on once it opens. TSL's `ActionMoveToObject` keeps
/// its move going until the mover is in range. TSLRCM sends Atris to her
/// meditation chamber at the Telos academy so, before its locked door opens.
pub struct ThroughShut<'a>(pub &'a dyn Ways, pub bool);

impl Ways for ThroughShut<'_> {
    fn door(&self, index: u32) -> ObjectState {
        self.0.door(index)
    }
    fn walls(&self, face: u32) -> bool {
        self.0.walls(face)
    }
    fn leads_out(&self, body: Vec3) -> bool {
        self.0.leads_out(body)
    }
    fn waits_at_shut(&self) -> bool {
        self.1
    }
    fn link_caps(&self) -> collision::nav::LinkCaps {
        self.0.link_caps()
    }
    fn link_ok(&self, land_m: Vec3) -> bool {
        self.0.link_ok(land_m)
    }
    fn ground_nav(&self) -> bool {
        self.0.ground_nav()
    }
    fn effective_run_mps(&self) -> f32 {
        self.0.effective_run_mps()
    }
}

/// Doors alone: no face kept off.
impl<F: Fn(u32) -> ObjectState> Ways for F {
    fn door(&self, index: u32) -> ObjectState {
        self(index)
    }
}

/// The doors as `doors` says, off the faces `walled` names (by number).
pub struct Walled<'a> {
    pub doors: &'a dyn Fn(u32) -> ObjectState,
    pub walled: &'a [bool],
}

impl Ways for Walled<'_> {
    fn door(&self, index: u32) -> ObjectState {
        (self.doors)(index)
    }

    fn walls(&self, face: u32) -> bool {
        self.walled.get(face as usize).copied().unwrap_or(false)
    }
}

/// `route` through `ways`: off the faces it keeps off where a way round
/// them leads, else through them.
pub fn route_ways(level: &Level, from: Vec3, to: Vec3, ways: &dyn Ways) -> Option<Vec<Vec3>> {
    route_ways_with_rules(level, from, to, ways, &rules::DEFAULTS)
}

/// [`route_ways`] reading a live [`rules::RuleBook`].
pub fn route_ways_with_rules(
    level: &Level,
    from: Vec3,
    to: Vec3,
    ways: &dyn Ways,
    book: &rules::RuleBook,
) -> Option<Vec<Vec3>> {
    let profile = collision::nav::NavProfile::JaBox;
    route_round_avoid_with_links_rules(
        level,
        from,
        to,
        &|index| ways.door(index),
        &|face| ways.walls(face),
        profile,
        0,
        &[],
        ways.link_caps(),
        &|land| ways.link_ok(land),
        book,
    )
    .or_else(|| {
        route_round_avoid_with_links_rules(
            level,
            from,
            to,
            &|index| ways.door(index),
            &|_| false,
            profile,
            0,
            &[],
            ways.link_caps(),
            &|land| ways.link_ok(land),
            book,
        )
    })
    .map(|(corners, _)| corners)
}

/// [`route_ways`] on [`collision::nav::NavProfile::Walkmesh`].
#[cfg_attr(not(feature = "probes"), allow(dead_code))]
pub fn route_ways_walkmesh(
    level: &Level,
    from: Vec3,
    to: Vec3,
    ways: &dyn Ways,
) -> Option<Vec<Vec3>> {
    route_ways_walkmesh_with_rules(level, from, to, ways, &rules::DEFAULTS)
}

/// [`route_ways_walkmesh`] reading a live [`rules::RuleBook`].
pub fn route_ways_walkmesh_with_rules(
    level: &Level,
    from: Vec3,
    to: Vec3,
    ways: &dyn Ways,
    book: &rules::RuleBook,
) -> Option<Vec<Vec3>> {
    let profile = collision::nav::NavProfile::Walkmesh;
    route_round_avoid_with_links_rules(
        level,
        from,
        to,
        &|index| ways.door(index),
        &|face| ways.walls(face),
        profile,
        0,
        &[],
        ways.link_caps(),
        &|land| ways.link_ok(land),
        book,
    )
    .or_else(|| {
        route_round_avoid_with_links_rules(
            level,
            from,
            to,
            &|index| ways.door(index),
            &|_| false,
            profile,
            0,
            &[],
            ways.link_caps(),
            &|land| ways.link_ok(land),
            book,
        )
    })
    .map(|(corners, _)| corners)
}

/// The faces of the navigation mesh a body standing at `at` (its origin,
/// units) keeps a walker off: those within `pass` of it, seen from above, on
/// its floor. KOTOR's planner tests each line of a way for creatures on it
/// (`CSWSArea::PathPointDFSGenerateSuccessors` calls `NoCreaturesOnLine`),
/// so a way is planned past one standing in a gap, not through it.
pub fn faces_under_body(level: &Level, at: Vec3) -> Vec<bool> {
    faces_under_body_with_rules(level, at, &rules::DEFAULTS)
}

/// [`faces_under_body`] reading a live [`rules::RuleBook`].
pub fn faces_under_body_with_rules(level: &Level, at: Vec3, book: &rules::RuleBook) -> Vec<bool> {
    let Some(nav) = level.nav() else {
        return Vec::new();
    };
    let [x, y, z] = soles(at);
    let radius = pass_units(book) * UNIT;
    let outline: Vec<[f32; 2]> = (0..8)
        .map(|k| {
            let (sin, cos) = math::sin_cos_deg(k as f32 * 45.0);
            [x + radius * cos, y + radius * sin]
        })
        .collect();
    let inside =
        |_: usize, p: [f32; 2]| math::flat_distance([p[0], p[1], 0.0], [x, y, 0.0]) < radius;
    faces_under_outlines(
        nav,
        &[outline],
        &inside,
        (
            z - book.walking.searches.floor_below_m,
            z + book.walking.searches.floor_above_m,
        ),
    )
}

/// `faces_under_made` on `nav`.
pub fn made_faces(nav: &collision::nav::NavMesh, facts: &ObjectData, at: Vec3) -> Vec<bool> {
    made_faces_with_rules(nav, facts, at, &rules::DEFAULTS)
}

/// [`made_faces`] reading a live [`rules::RuleBook`].
pub fn made_faces_with_rules(
    nav: &collision::nav::NavMesh,
    facts: &ObjectData,
    at: Vec3,
    book: &rules::RuleBook,
) -> Vec<bool> {
    let (sin, cos) = math::sin_cos_deg(facts.yaw);
    let place = |x: f32, y: f32| [at[0] + x * cos - y * sin, at[1] + x * sin + y * cos];
    let outlines: Vec<Vec<[f32; 2]>> = facts
        .geometry
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&[least, most]| {
            // The box round the turned cell, as play makes its collision
            // (`world::made_bodies`).
            let turned = [
                place(least[0], least[1]),
                place(most[0], least[1]),
                place(most[0], most[1]),
                place(least[0], most[1]),
            ];
            let (low, high) =
                turned
                    .iter()
                    .fold(([f32::MAX; 2], [f32::MIN; 2]), |(low, high), p| {
                        (
                            [low[0].min(p[0]), low[1].min(p[1])],
                            [high[0].max(p[0]), high[1].max(p[1])],
                        )
                    });
            vec![low, [high[0], low[1]], high, [low[0], high[1]]]
        })
        .collect();
    let cells: Vec<Vec<[f32; 3]>> = outlines
        .iter()
        .map(|outline| outline.iter().map(|p| [p[0], p[1], 0.0]).collect())
        .collect();
    let inside = |cell: usize, p: [f32; 2]| inside_outline(&cells[cell], p);
    let below = book.walking.searches.floor_below_m;
    faces_under_outlines(nav, &outlines, &inside, (at[2] - below, at[2] + below))
}

/// The faces of `nav` with a corner within `low..=high` (metres) that any of
/// `outlines` (closed, seen from above, metres; `inside` says whether a
/// point is in the one numbered) overlaps.
fn faces_under_outlines(
    nav: &collision::nav::NavMesh,
    outlines: &[Vec<[f32; 2]>],
    inside: &dyn Fn(usize, [f32; 2]) -> bool,
    (low, high): (f32, f32),
) -> Vec<bool> {
    let edges = |points: &[[f32; 2]]| -> Vec<([f32; 2], [f32; 2])> {
        (0..points.len())
            .map(|k| (points[k], points[(k + 1) % points.len()]))
            .collect()
    };
    nav.faces
        .iter()
        .map(|face| {
            if !face.corners.iter().any(|c| c[2] >= low && c[2] <= high) {
                return false;
            }
            let corners = face.corners.map(|c| [c[0], c[1]]);
            outlines.iter().enumerate().any(|(cell, outline)| {
                corners.iter().any(|c| inside(cell, *c))
                    || outline.iter().any(|p| in_triangle(&corners, *p))
                    || edges(&corners).iter().any(|(a, b)| {
                        edges(outline)
                            .iter()
                            .any(|(c, d)| segments_cross(*a, *b, *c, *d))
                    })
            })
        })
        .collect()
}

/// Whether `p` lies in the triangle `corners`, seen from above.
fn in_triangle(corners: &[[f32; 2]; 3], p: [f32; 2]) -> bool {
    let side =
        |a: [f32; 2], b: [f32; 2]| (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
    let [a, b, c] = *corners;
    let sides = [side(a, b), side(b, c), side(c, a)];
    sides.iter().all(|s| *s >= 0.0) || sides.iter().all(|s| *s <= 0.0)
}

/// Whether the segments `a`–`b` and `c`–`d` cross, seen from above.
fn segments_cross(a: [f32; 2], b: [f32; 2], c: [f32; 2], d: [f32; 2]) -> bool {
    let turn = |p: [f32; 2], q: [f32; 2], r: [f32; 2]| {
        (q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0])
    };
    let (d1, d2) = (turn(c, d, a), turn(c, d, b));
    let (d3, d4) = (turn(a, b, c), turn(a, b, d));
    (d1 > 0.0) != (d2 > 0.0) && (d3 > 0.0) != (d4 > 0.0)
}

fn outside_profile(
    nav: &collision::nav::NavMesh,
    at: Vec3,
    door: u32,
    profile: collision::nav::NavProfile,
    book: &rules::RuleBook,
) -> Vec<Vec3> {
    let mut faces = std::collections::BTreeSet::new();
    let doorway_reach = book.walking.searches.doorway_reach;
    let doorway_step = book.walking.searches.doorway_step;
    (1..=(doorway_reach / doorway_step) as u32)
        .flat_map(|ring| ring_round(at, ring as f32 * doorway_step))
        .filter(|p| {
            face_under_profile(nav, *p, profile, book)
                .filter(|face| nav.faces[*face as usize].entity != Some(door))
                .is_some_and(|face| faces.insert(face))
        })
        .collect()
}

/// The 16 points (metres) on the ring `far` round `at`, a 16th of a turn
/// apart.
fn ring_round(at: Vec3, far: f32) -> impl Iterator<Item = Vec3> {
    (0..16).map(move |k| {
        let (sin, cos) = math::sin_cos_deg(k as f32 * 22.5);
        [at[0] + cos * far, at[1] + sin * far, at[2]]
    })
}

/// The faces of the mesh under `at` (metres) and under the ring round it
/// that is half a body's width away, each once. A corner of a route lies
/// where several faces meet, so every face a body standing there is over
/// is named.
fn faces_round(nav: &collision::nav::NavMesh, at: Vec3) -> Vec<u32> {
    let mut faces: Vec<u32> = std::iter::once(at)
        .chain(ring_round(at, motion::HALF_WIDTH * UNIT))
        .filter_map(|point| face_under(nav, point, &rules::DEFAULTS))
        .collect();
    faces.sort_unstable();
    faces.dedup();
    faces
}

/// Where a character's origin (units) would be to stand at `to` on the
/// floor (`JaBox`).
pub fn on_floor(level: &Level, to: Vec3) -> Vec3 {
    on_floor_with_rules(level, to, &rules::DEFAULTS)
}

/// [`on_floor`] reading a live [`rules::RuleBook`].
pub fn on_floor_with_rules(level: &Level, to: Vec3, book: &rules::RuleBook) -> Vec3 {
    floor_within(
        level,
        to,
        book.walking.searches.goal_column_m,
        collision::nav::NavProfile::JaBox,
        book,
    )
}

/// [`on_floor`] on [`collision::nav::NavProfile::Walkmesh`].
pub fn on_floor_walkmesh(level: &Level, to: Vec3) -> Vec3 {
    on_floor_walkmesh_with_rules(level, to, &rules::DEFAULTS)
}

/// [`on_floor_walkmesh`] reading a live [`rules::RuleBook`].
pub fn on_floor_walkmesh_with_rules(level: &Level, to: Vec3, book: &rules::RuleBook) -> Vec3 {
    floor_within(
        level,
        to,
        book.walking.searches.goal_column_m,
        collision::nav::NavProfile::Walkmesh,
        book,
    )
}

/// Where a body in the air at `to` comes down (`JaBox`).
#[cfg_attr(not(feature = "probes"), allow(dead_code))]
pub fn floor_under(level: &Level, to: Vec3) -> Vec3 {
    floor_under_with_rules(level, to, &rules::DEFAULTS)
}

/// [`floor_under`] reading a live [`rules::RuleBook`].
pub fn floor_under_with_rules(level: &Level, to: Vec3, book: &rules::RuleBook) -> Vec3 {
    floor_within(
        level,
        to,
        book.walking.searches.floor_above_m,
        collision::nav::NavProfile::JaBox,
        book,
    )
}

fn floor_within(
    level: &Level,
    to: Vec3,
    above: f32,
    profile: collision::nav::NavProfile,
    book: &rules::RuleBook,
) -> Vec3 {
    let Some(nav) = level.nav() else {
        return to;
    };
    let goal = soles(to);
    if face_under_profile(nav, goal, profile, book).is_some() {
        return to;
    }
    match nav.height_profile(goal, book.walking.searches.goal_column_m, above, profile) {
        Some(height) => [to[0], to[1], height / UNIT - motion::SOLE_Z],
        None => to,
    }
}

/// Safe spot near `to` on [`collision::nav::NavProfile::JaBox`].
pub fn safe_spot(level: &Level, from: Vec3, to: Vec3) -> Option<Vec3> {
    safe_spot_profile(
        level,
        from,
        to,
        collision::nav::NavProfile::JaBox,
        &rules::DEFAULTS,
    )
}

/// [`safe_spot`] on [`collision::nav::NavProfile::Walkmesh`].
#[cfg_attr(not(feature = "probes"), allow(dead_code))]
pub fn safe_spot_walkmesh(level: &Level, from: Vec3, to: Vec3) -> Option<Vec3> {
    safe_spot_walkmesh_with_rules(level, from, to, &rules::DEFAULTS)
}

/// [`safe_spot_walkmesh`] reading a live [`rules::RuleBook`].
pub fn safe_spot_walkmesh_with_rules(
    level: &Level,
    from: Vec3,
    to: Vec3,
    book: &rules::RuleBook,
) -> Option<Vec3> {
    safe_spot_profile(level, from, to, collision::nav::NavProfile::Walkmesh, book)
}

fn safe_spot_profile(
    level: &Level,
    from: Vec3,
    to: Vec3,
    profile: collision::nav::NavProfile,
    book: &rules::RuleBook,
) -> Option<Vec3> {
    let nav = level.nav()?;
    let goal = soles(to);
    let goal_column = book.walking.searches.goal_column_m;
    if nav
        .locate_profile(goal, goal_column, goal_column, profile)
        .is_some()
    {
        return None;
    }
    let window = (
        book.walking.searches.floor_below_m,
        book.walking.searches.floor_above_m,
    );
    let island = if nav.links.is_empty() {
        nav.island_at_profile(soles(from), window.0, window.1, profile)
    } else {
        None
    };
    let [x, y, z] = nav.nearest_point_profile(
        goal,
        window,
        book.walking.searches.safe_spot_m,
        island,
        profile,
    )?;
    Some(math::scale([x, y, z], 1.0 / UNIT)).map(|[x, y, z]| [x, y, z - motion::SOLE_Z])
}

/// Where a character standing at `from` (its origin, units) off the
/// navigation mesh steps back to (`JaBox`).
pub fn back_on(level: &Level, from: Vec3) -> Option<Vec3> {
    back_on_with_rules(level, from, &rules::DEFAULTS)
}

/// [`back_on`] reading a live [`rules::RuleBook`].
pub fn back_on_with_rules(level: &Level, from: Vec3, book: &rules::RuleBook) -> Option<Vec3> {
    back_on_profile(level, from, collision::nav::NavProfile::JaBox, book)
}

fn back_on_profile(
    level: &Level,
    from: Vec3,
    profile: collision::nav::NavProfile,
    book: &rules::RuleBook,
) -> Option<Vec3> {
    if level
        .nav()
        .is_none_or(|nav| face_under_profile(nav, soles(from), profile, book).is_some())
    {
        return None;
    }
    let nav = level.nav()?;
    let back_on_m = book.walking.searches.back_on_m;
    let [x, y, z] = nav.nearest_profile(soles(from), back_on_m, back_on_m, back_on_m, profile)?;
    Some(math::scale([x, y, z], 1.0 / UNIT)).map(|[x, y, z]| [x, y, z - motion::SOLE_Z])
}

/// Where a character standing at `from` (its origin, units) on an island
/// of the navigation mesh its `goal` (an origin, units) is not on steps
/// down to (`JaBox`).
pub fn down_to(level: &Level, from: Vec3, goal: Vec3) -> Option<Vec3> {
    let book = &rules::DEFAULTS;
    let nav = level.nav()?;
    let (here, there) = (soles(from), soles(goal));
    let island =
        |point: Vec3| face_under(nav, point, book).map(|face| nav.faces[face as usize].ja_island);
    let goal_island = island(there)?;
    if island(here)? == goal_island {
        return None;
    }
    let back_on_m = book.walking.searches.back_on_m;
    let origin = |[x, y, z]: Vec3| [x / UNIT, y / UNIT, z / UNIT - motion::SOLE_Z];
    nav.faces
        .iter()
        .filter(|face| !face.steep && face.ja_island == goal_island && !face.covered)
        .filter(|face| collision::nav::flat_length(face.centre, here) <= back_on_m)
        .map(|face| {
            let spot = origin(face.centre);
            (
                !level.passes(from, spot),
                collision::nav::flat_length(face.centre, there),
                spot,
            )
        })
        .min_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)))
        .map(|(.., spot)| spot)
}

/// Where a character standing at `from` (its origin, units) stands to be as
/// near as it can to `perch` (an origin, units) that is off the navigation
/// mesh, on a crate or a piece of furniture: the origin over the point of the
/// mesh nearest it within `back_on_m`, on the character's own island and not
/// under furniture. None with no mesh, or when none is that near.
#[cfg_attr(not(feature = "probes"), allow(dead_code))]
pub fn below_perch(level: &Level, from: Vec3, perch: Vec3) -> Option<Vec3> {
    below_perch_with_rules(level, from, perch, &rules::DEFAULTS)
}

/// [`below_perch`] reading a live [`rules::RuleBook`].
pub fn below_perch_with_rules(
    level: &Level,
    from: Vec3,
    perch: Vec3,
    book: &rules::RuleBook,
) -> Option<Vec3> {
    let nav = level.nav()?;
    let island = nav.island_at(
        soles(from),
        book.walking.searches.floor_below_m,
        book.walking.searches.floor_above_m,
    );
    // The point asked about lies a little toward the character, so that of
    // the edges alike in distance the character's own side is found.
    let mut toward = math::sub(soles(from), soles(perch));
    toward[2] = 0.0;
    math::normalize(&mut toward);
    let asked = math::mad(soles(perch), BESIDE_SHIFT_M, toward);
    let back_on_m = book.walking.searches.back_on_m;
    let [x, y, z] = nav.nearest_point(
        asked,
        (back_on_m, book.walking.searches.floor_above_m),
        back_on_m,
        island,
    )?;
    Some(math::scale([x, y, z], 1.0 / UNIT)).map(|[x, y, z]| [x, y, z - motion::SOLE_Z])
}

/// How far (metres) toward the character `below_perch` shifts the point it
/// looks for the nearest floor to.
const BESIDE_SHIFT_M: f32 = 0.5;

/// Whether a character standing at `from` (its origin, units) is on the
/// navigation mesh: off it, no route leads anywhere from where it stands,
/// and `back_on` finds none to step back to beyond `BACK_ON_M`. A level
/// with no mesh has nothing to be off.
pub fn on_mesh(level: &Level, from: Vec3) -> bool {
    on_mesh_with_rules(level, from, &rules::DEFAULTS)
}

/// [`on_mesh`] reading a live [`rules::RuleBook`].
pub fn on_mesh_with_rules(level: &Level, from: Vec3, book: &rules::RuleBook) -> bool {
    level
        .nav()
        .is_none_or(|nav| face_under(nav, soles(from), book).is_some())
}

/// What shuts in the faces a character standing at `from` (its origin,
/// units) reaches, through the objects `state` says: each face's centre
/// (metres) and the entity standing there (`None`: the level's furniture).
pub fn frontier(
    level: &Level,
    from: Vec3,
    state: &dyn Fn(u32) -> ObjectState,
) -> Vec<(Vec3, Option<u32>)> {
    level.nav().map_or(Vec::new(), |nav| {
        nav.frontier(soles(from), &|index| passable(level, index, state(index)))
    })
}

/// `corner`, or, where a body standing there would be inside the level's
/// solid (a pillar or pipe drawn over walkable floor, or the foot of a wall
/// leaning out over it, which KOTOR's walker passes under and move_body
/// does not), the nearest spot within `clear_rings` where it fits and a
/// straight leg over the mesh leads from the corner (not across a gap or
/// a wall to the floor beyond); else as it is. Nar Shaddaa's landing pad
/// (301NAR): the mesh runs on 1.3 m under a slanting wall west of the
/// docks, and a corner there, stepped off the mesh's edge, held the walk
/// west against a lamp post on the wall's foot.
#[cfg_attr(not(feature = "probes"), allow(dead_code))]
pub(crate) fn clear(level: &Level, corner: Vec3) -> Vec3 {
    clear_with_rules(level, corner, &rules::DEFAULTS)
}

/// [`clear`] reading a live [`rules::RuleBook`].
pub(crate) fn clear_with_rules(level: &Level, corner: Vec3, book: &rules::RuleBook) -> Vec3 {
    if level.fits_level(corner) {
        return corner;
    }
    let on_mesh = |at: Vec3| {
        level
            .nav()
            .is_some_and(|nav| nav.keeps_to(soles(corner), soles(at)))
    };
    book.walking
        .searches
        .clear_rings
        .iter()
        .flat_map(|&far| {
            (0..8).map(move |k| {
                let (sin, cos) = math::sin_cos_deg(45.0 * k as f32);
                [corner[0] + cos * far, corner[1] + sin * far, corner[2]]
            })
        })
        .find(|&at| level.fits_level(at) && on_mesh(at))
        .unwrap_or(corner)
}

/// Why `route` found no way (for reports): the start or the goal off the
/// mesh, on different islands (each face's, the mesh's count), or every
/// way shut (doors, exits).
pub fn why_none(level: &Level, from: Vec3, to: Vec3) -> String {
    let book = &rules::DEFAULTS;
    let Some(nav) = level.nav() else {
        return "no navigation mesh".into();
    };
    let face = |at: Vec3| face_under(nav, soles(at), book);
    match (face(from), face(to)) {
        (None, _) => match back_on_with_rules(level, from, book) {
            Some([x, y, z]) => format!(
                "the start is off the mesh (back on at ({:.2}, {:.2}, {:.2}))",
                x * UNIT,
                y * UNIT,
                z * UNIT
            ),
            None => format!(
                "the start is off the mesh (no face within {} m)",
                book.walking.searches.back_on_m
            ),
        },
        (_, None) => "the goal is off the mesh".into(),
        (Some(a), Some(b)) => {
            let (a, b) = (
                nav.faces[a as usize].ja_island,
                nav.faces[b as usize].ja_island,
            );
            if a == b {
                format!("island {a}: every way shut")
            } else {
                format!("the start on island {a}, the goal on {b}")
            }
        }
    }
}

/// The first corner of `corners` (from `route`) a character at `at` has
/// neither reached nor passed, if any; with `skip`, also one it is within
/// a body and a half of (a corner a wall keeps it from, or a body standing
/// on it: Anchorhead's commoner on the way to the gate). Past one is on the
/// way on from it already: within as near of the stretch to the next
/// corner, beyond the corner (a route from beside a corner may turn back
/// round it first). One it only stands beside, short of the way on, is
/// still to be gone round.
#[allow(clippy::too_many_arguments)]
fn next_corner_index_profile(
    level: &Level,
    corners: &[Vec3],
    at: Vec3,
    skip: bool,
    fresh: bool,
    state: &dyn Fn(u32) -> ObjectState,
    walled: &dyn Fn(u32) -> bool,
    profile: collision::nav::NavProfile,
    book: &rules::RuleBook,
) -> Option<usize> {
    let near = if skip {
        book.walking.route.skip_passes * pass_units(book)
    } else {
        REACHED
    };
    let last = corners.len().saturating_sub(1);
    let can_advance_to = |next: Vec3, corner: Vec3| -> bool {
        if profile == collision::nav::NavProfile::JaBox
            || math::flat_distance(corner, at) <= 0.04 / UNIT
        {
            return true;
        }
        level.nav().is_none_or(|nav| {
            nav.keeps_to_through_profile(
                soles(at),
                soles(next),
                &|idx| is_door(level, idx) || passable(level, idx, state(idx)),
                walled,
                profile,
            )
        })
    };
    let has_links = level.nav().is_some_and(|nav| !nav.links.is_empty());
    let done = |index: usize| {
        let corner = corners[index];
        if has_links && !on_floor_of(at, corner, book) {
            return false;
        }
        let near = if fresh && index == last {
            REACHED
        } else {
            near
        };
        if math::flat_distance(corner, at) <= near {
            return corners
                .get(index + 1)
                .is_none_or(|&next| can_advance_to(next, corner));
        }
        corners.get(index + 1).is_some_and(|next| {
            let way = math::sub(*next, corner);
            let from = math::sub(at, corner);
            let length = way[0] * way[0] + way[1] * way[1];
            let t = (way[0] * from[0] + way[1] * from[1]) / length.max(f32::EPSILON);
            t > 0.0
                && math::flat_distance(from, math::scale(way, t.min(1.0))) <= near
                && can_advance_to(*next, corner)
        })
    };
    (0..corners.len()).find(|&index| !done(index))
}

/// The command that runs `player` at `corner`, looking level at it.
pub fn toward(player: &MotionState, corner: Vec3) -> Command {
    let (_, yaw) = mind::aim(player.origin, corner);
    Command {
        forward: 127,
        ..mind::looking(player, 0.0, yaw)
    }
}

/// Whether `player` may move by its keys `forward`, `right` without
/// walking into a wall or off a drop: JA probes a
/// share of the keys' worth of units along the way and stops short of
/// anything within a share of it, or a drop of more than a few steps
/// (`rules::walking::route::PROBE`, `DROP_STEPS`); here the spot that far
/// along must hold a standing body and lie over the navigation mesh within
/// such a drop. Other bodies are not looked at [verify].
pub fn way_clear(level: &Level, player: &MotionState, forward: i8, right: i8) -> bool {
    way_clear_with_rules(level, player, forward, right, &rules::DEFAULTS)
}

/// [`way_clear`] reading a live [`rules::RuleBook`].
pub fn way_clear_with_rules(
    level: &Level,
    player: &MotionState,
    forward: i8,
    right: i8,
    book: &rules::RuleBook,
) -> bool {
    forward == 0 && right == 0
        || stands_with_rules(level, ahead_of(player, forward, right, book), book)
}

/// Whether a character standing on a perch (a crate no mesh covers) stays on
/// it when it takes the keys `forward` and `right`: the point `way_clear`
/// looks at has a solid or a shape under it.
pub fn way_aloft(level: &Level, player: &MotionState, forward: i8, right: i8) -> bool {
    way_aloft_with_rules(level, player, forward, right, &rules::DEFAULTS)
}

/// [`way_aloft`] reading a live [`rules::RuleBook`].
pub fn way_aloft_with_rules(
    level: &Level,
    player: &MotionState,
    forward: i8,
    right: i8,
    book: &rules::RuleBook,
) -> bool {
    forward == 0 && right == 0 || level.supports(ahead_of(player, forward, right, book))
}

/// The point (an origin, units) a character looks at to see whether the way
/// of the keys `forward` and `right` is clear.
fn ahead_of(player: &MotionState, forward: i8, right: i8, book: &rules::RuleBook) -> Vec3 {
    let (ahead, side, _) = math::angle_vectors([0.0, player.view[1], 0.0]);
    let [share, looked] = book.walking.route.probe;
    let along = |key: i8| f32::from(key) * share * looked;
    math::mad(
        math::mad(player.origin, along(forward), ahead),
        along(right),
        side,
    )
}

/// Whether a standing body fits at `at` (an origin, units) over the
/// navigation mesh within `drop_steps` steps' drop.
pub fn stands(level: &Level, at: Vec3) -> bool {
    stands_with_rules(level, at, &rules::DEFAULTS)
}

/// [`stands`] reading a live [`rules::RuleBook`].
pub fn stands_with_rules(level: &Level, at: Vec3, book: &rules::RuleBook) -> bool {
    let drop = (book.walking.route.drop_steps * motion::STEP_HEIGHT + 1.0) * UNIT;
    level.fits_level(at)
        && level
            .nav()
            .is_none_or(|nav| nav.locate(soles(at), drop, 0.5).is_some())
}

/// Whether a character standing at `from` can walk straight to `to`
/// (origins, units; `Jedi_ClearPathToSpot`): a standing body fits, over the
/// navigation mesh within a drop (`stands`), at every `straight_step` along
/// the line.
pub fn straight(level: &Level, from: Vec3, to: Vec3) -> bool {
    straight_with_rules(level, from, to, &rules::DEFAULTS)
}

/// [`straight`] reading a live [`rules::RuleBook`].
pub fn straight_with_rules(level: &Level, from: Vec3, to: Vec3, book: &rules::RuleBook) -> bool {
    let way = math::sub(to, from);
    let length = (way[0] * way[0] + way[1] * way[1]).sqrt();
    let steps = (length / book.walking.searches.straight_step)
        .ceil()
        .max(1.0) as u32;
    (1..=steps).all(|step| {
        stands_with_rules(
            level,
            math::mad(from, step as f32 / steps as f32, way),
            book,
        )
    })
}

/// The keys (forward, right) that move a character looking along `yaw`
/// (degrees) toward `dir` (flat), each the share of a full key the way has
/// along it (`G_UcmdMoveForDir`).
pub fn keys_toward(yaw: f32, dir: Vec3) -> (i8, i8) {
    let (ahead, side, _) = math::angle_vectors([0.0, yaw, 0.0]);
    let mut dir = [dir[0], dir[1], 0.0];
    if math::normalize(&mut dir) <= f32::EPSILON {
        return (0, 0);
    }
    let key = |axis: Vec3| (math::dot(axis, dir) * 127.0).round().clamp(-127.0, 127.0) as i8;
    (key(ahead), key(side))
}

/// The keys that make `command` (a walker's: it looks where it goes) move
/// `player` the same way while it looks along `yaw` instead.
pub fn rebased(player: &MotionState, command: &Command, yaw: f32) -> (i8, i8) {
    let looks = math::short_to_degrees(command.angles[1].wrapping_add(player.view_offset[1]));
    let (ahead, side, _) = math::angle_vectors([0.0, looks, 0.0]);
    let way = math::mad(
        math::scale(ahead, f32::from(command.forward)),
        f32::from(command.right),
        side,
    );
    keys_toward(yaw, way)
}

/// How long a walker may go without getting closer to its waypoint
/// before it plans again (ms).
pub const STALL_MS: u64 = rules::walking::route::STALL_MS;

/// How long a stalled walker steps aside (ms).
pub const SIDESTEP_MS: u64 = rules::walking::route::SIDESTEP_MS;

/// How long a walker that found no way stands before it looks again (ms):
/// KOTOR's pathfinding wait, put before the move when `PlotPath` fails, of
/// 2 s and (rand() % 100) / 50 s more (TSL's
/// `CSWSCreature::AIActionMoveToPoint`, `AddPathfindingWaitActionToFront`;
/// its `HandlePathfindError` only logs, so it waits and looks on and on).
/// Its roll is the walk's own: the step's time and the goal.
fn pathfind_wait_ms(now_ms: u64, goal: Vec3, book: &rules::RuleBook) -> u64 {
    let stream = (u64::from(goal[0].to_bits()) << 32) | u64::from(goal[1].to_bits());
    let steps = crate::rng::SimRng::new(now_ms, stream).below(100);
    book.walking.walker.pathfind_wait_ms
        + u64::from(steps) * book.walking.walker.pathfind_wait_step_ms
}

/// A walk under way: where to, the corner it is making for, the nearest
/// it has been to that corner and since when, how often it has stalled on
/// the way there and until when it steps aside, and the bodies KOTOR's
/// walker met on it (`kotor_step`). A walker keeps to its
/// waypoint until it reaches it (then plans the next from where it
/// stands) or stalls (then plans again, passing over a corner it cannot
/// get near, and every other time steps aside, to the right and the left
/// by turns, off what its box catches on; KOTOR's walkers never jump):
/// planning every step instead would let two near-equal ways take turns
/// and the walker dither between them. A body standing in its way it goes
/// round (`around`). Fixed-size, so a mind can keep it in a snapshot.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Walker {
    pub goal: Vec3,
    pub waypoint: Option<Vec3>,
    pub next: Option<Vec3>,
    pub best: f32,
    pub since_ms: u64,
    pub stalls: u8,
    pub aside_until_ms: u64,
    /// Making for a body's side (`around`), not a corner of the route.
    pub rounding: bool,
    /// How many bodies KOTOR's walker has bumped into on this walk
    /// (`STUCK_STALLS` once it gives up), and the last: who, and where the
    /// walker stood (units, from above).
    pub bumps: u8,
    pub bumped: Option<(SimId, [f32; 2])>,
    /// Stopped beside an unpushable body on a non-trigger goal (or inside a
    /// trigger goal's outline) within `walking.walker.arrive_beside_m`.
    pub arrived_beside: bool,
    /// Last two blocking bodies remembered across replans (`SimId(0)` = empty).
    pub avoid: [SimId; 2],
    /// Smallest `(flat_distance_mm(origin, waypoint) + route_left_mm)` achieved.
    pub left_best_mm: u32,
    /// Sim ms when `left_best_mm` last improved by `>= HEADWAY`.
    pub progress_ms: u64,
    /// Remaining polyline length from `waypoint` to `goal` (mm).
    pub route_left_mm: u32,
    /// `left_best_mm` recorded when entering `stage == 2`.
    pub stage2_start_mm: u32,
    /// Count of baseline resets from newly avoided blockers.
    pub reroutes: u8,
    /// `0` = normal, `1` = rerouted, `2` = non-hostile pass-through.
    pub stage: u8,
    /// Sim ms of last body-triggered replan.
    pub replanned_ms: u64,
    /// Sim ms when the walker last returned from `stage == 2` to `stage == 0`.
    pub stage2_left_ms: u64,
    /// Active off-mesh navigation link crossing state. Persisted via
    /// `Snapshot::link_crossings` (outside `Walker::encode` and
    /// `first_party_hash()`).
    pub link: Option<LinkCrossing>,
}

impl Walker {
    pub fn new(goal: Vec3) -> Walker {
        Walker {
            goal,
            waypoint: None,
            next: None,
            best: f32::MAX,
            since_ms: 0,
            stalls: 0,
            aside_until_ms: 0,
            rounding: false,
            bumps: 0,
            bumped: None,
            arrived_beside: false,
            avoid: [SimId(0); 2],
            left_best_mm: u32::MAX,
            progress_ms: 0,
            route_left_mm: 0,
            stage2_start_mm: 0,
            reroutes: 0,
            stage: 0,
            replanned_ms: 0,
            stage2_left_ms: 0,
            link: None,
        }
    }

    /// Whether `player` stands at the goal (within `REACHED` `arrived` times over).
    pub fn arrived(&self, player: &MotionState) -> bool {
        math::flat_distance(self.goal, player.origin)
            <= rules::DEFAULTS.walking.route.arrived * REACHED
    }

    /// [`Self::arrived`] reading a live [`rules::RuleBook`] and checking height
    /// (`on_floor_of`) whenever `level` carries navigation links (Finding 22).
    pub fn arrived_with_rules(
        &self,
        level: &Level,
        player: &MotionState,
        book: &rules::RuleBook,
    ) -> bool {
        if math::flat_distance(self.goal, player.origin) > book.walking.route.arrived * REACHED {
            return false;
        }
        if level.nav().is_some_and(|nav| !nav.links.is_empty()) {
            on_floor_of(player.origin, self.goal, book)
        } else {
            true
        }
    }

    /// Whether the walker is actively crossing a link past `Approach`
    /// (`AlignAndRunUp` or `InTransit`).
    pub fn is_crossing_link(&self) -> bool {
        self.link
            .is_some_and(|crossing| crossing.phase != LinkPhase::Approach)
    }

    /// Whether the walker is currently in [`LinkPhase::InTransit`].
    pub fn in_link_transit(&self) -> bool {
        self.link
            .is_some_and(|crossing| crossing.phase == LinkPhase::InTransit)
    }

    /// Whether the walker is past `Approach` on a [`collision::nav::LinkKind::Jump`]
    /// link (used to temporarily allow running speed on walking moves).
    pub fn crossing_jump_link(&self) -> bool {
        self.link.is_some_and(|crossing| {
            crossing.phase != LinkPhase::Approach && crossing.kind == collision::nav::LinkKind::Jump
        })
    }

    /// Unconditionally resets walker escalation and stall tracking (Finding 16).
    pub fn reset_escalation(&mut self, now_ms: u64) {
        self.stage = 0;
        self.progress_ms = now_ms;
        self.left_best_mm = u32::MAX;
        self.avoid = [SimId(0); 2];
        self.stalls = 0;
        self.bumps = 0;
        self.bumped = None;
        self.rounding = false;
        self.aside_until_ms = 0;
        self.since_ms = now_ms;
        self.best = f32::MAX;
    }

    /// Aborts an active link crossing (timeout, wall hit, or pit fall),
    /// resets escalation, increments `stalls`, and clears the waypoint so the
    /// walker replans cleanly from its current position.
    pub fn abort_link_crossing(&mut self, now_ms: u64) {
        let next_stalls = self.stalls.saturating_add(1).min(127);
        self.link = None;
        self.reset_escalation(now_ms);
        self.stalls = next_stalls;
        self.waypoint = None;
        self.next = None;
    }

    /// Completes an active link crossing cleanly after landing on the far side.
    pub fn finish_link_crossing(&mut self, now_ms: u64) {
        self.link = None;
        self.reset_escalation(now_ms);
        self.waypoint = None;
        self.next = None;
    }

    /// Whether a body at `at` (its origin) has reached the corner it makes
    /// for short of the goal, where the walk plans on.
    fn turns_at(&self, level: &Level, at: Vec3, book: &rules::RuleBook) -> bool {
        let has_links = level.nav().is_some_and(|nav| !nav.links.is_empty());
        let at_goal = math::flat_distance(self.goal, at) <= book.walking.route.arrived * REACHED
            && (!has_links || on_floor_of(at, self.goal, book));
        !at_goal
            && self.waypoint.is_some_and(|corner| {
                math::flat_distance(corner, at) <= REACHED
                    && (!has_links || on_floor_of(at, corner, book))
            })
    }

    /// Whether the walk can come no nearer its goal: it stalled again and
    /// again, or KOTOR's walker gave it up (`kotor_step`).
    pub fn stuck(&self) -> bool {
        self.stage == 0 && (self.stalls >= STUCK_STALLS || self.bumps >= STUCK_STALLS)
    }

    /// Whether KOTOR's walker gave up specifically on bumping into a body in
    /// the way (not on static geometry, an unpushable body on the goal, a
    /// locked door, or zero speed).
    pub fn bumped_stuck(&self) -> bool {
        self.stage == 0
            && self.bumps >= STUCK_STALLS
            && self.bumped.is_some()
            && self.stalls < STUCK_STALLS
    }

    /// A new move on the walk: its bumps counted afresh, a walk given up on
    /// them taken up again.
    pub fn count_bumps_afresh(&mut self) {
        self.bumps = 0;
        self.bumped = None;
        self.arrived_beside = false;
    }

    /// A new move on the walk: a walk of its own, its bumps and stalls
    /// counted afresh, so a move sent again to the spot a walk stalled out
    /// short of is walked, not given up at once (Taris's North Apartments,
    /// the raid's commander sent on and on to the same mark).
    pub fn begin_anew(&mut self) {
        self.count_bumps_afresh();
        self.waypoint = None;
        self.next = None;
        self.stalls = 0;
        self.rounding = false;
        self.avoid = [SimId(0); 2];
        self.left_best_mm = u32::MAX;
        self.progress_ms = 0;
        self.route_left_mm = 0;
        self.stage2_start_mm = 0;
        self.reroutes = 0;
        self.stage = 0;
        self.replanned_ms = 0;
        self.stage2_left_ms = 0;
        self.link = None;
    }

    /// Given up, as KOTOR's walker gives up a walk.
    pub fn give_up(&mut self) {
        self.stage = 0;
        self.bumps = STUCK_STALLS;
        self.bumped = None;
        self.arrived_beside = false;
    }

    /// Stopped on bumping into a body that may not be passed through (e.g. a
    /// hostile target or combat blocker), keeping `self.bumped` so
    /// [`Walker::bumped_stuck`] still recognizes bodies that `will_clear`.
    fn stop_on_bump(&mut self) {
        self.stage = 0;
        self.bumps = STUCK_STALLS;
        self.arrived_beside = false;
    }

    /// KOTOR's walker carried `player` on: it never steps aside, and its
    /// headway is kept as it gets nearer its corner (`command`'s own rule,
    /// taken before the stall is judged), so a walk going nowhere, whatever
    /// moves it, still stalls.
    pub fn keep_headway(&mut self, now_ms: u64, player: &MotionState) {
        self.keep_headway_with_rules(now_ms, player, &rules::DEFAULTS);
    }

    /// [`Self::keep_headway`] reading a live [`rules::RuleBook`].
    pub fn keep_headway_with_rules(
        &mut self,
        now_ms: u64,
        player: &MotionState,
        book: &rules::RuleBook,
    ) {
        self.aside_until_ms = 0;
        if let Some(corner) = self.waypoint {
            let distance = math::flat_distance(corner, player.origin);
            if distance < self.best - book.walking.route.headway {
                self.best = distance;
                self.since_ms = now_ms;
            }
        }
    }

    /// The body cannot walk this step (stunned, knocked back, airborne,
    /// grappled): hold the stall clock so waiting it out does not count as
    /// stalling.
    pub fn pause_stall(&mut self, now_ms: u64) {
        self.since_ms = now_ms;
        if self.progress_ms > 0 {
            self.progress_ms = now_ms;
        }
    }

    /// This step's command for `player` at sim time `now_ms`, planning
    /// through the objects `state` says (`route`) when it must; standing
    /// still at the goal or when no way leads there.
    pub fn command(
        &mut self,
        level: &Level,
        player: &MotionState,
        now_ms: u64,
        ways: &dyn Ways,
    ) -> Command {
        self.command_with_rules(level, player, now_ms, ways, &rules::DEFAULTS)
    }

    /// [`Self::command`] reading a live [`rules::RuleBook`].
    pub fn command_with_rules(
        &mut self,
        level: &Level,
        player: &MotionState,
        now_ms: u64,
        ways: &dyn Ways,
        book: &rules::RuleBook,
    ) -> Command {
        self.command_profile_with_rules(
            level,
            player,
            now_ms,
            ways,
            collision::nav::NavProfile::JaBox,
            book,
        )
    }

    /// [`Walker::command`] on [`collision::nav::NavProfile::Walkmesh`].
    #[cfg_attr(not(feature = "probes"), allow(dead_code))]
    pub fn command_walkmesh(
        &mut self,
        level: &Level,
        player: &MotionState,
        now_ms: u64,
        ways: &dyn Ways,
    ) -> Command {
        self.command_walkmesh_avoid_with_rules(
            level,
            player,
            now_ms,
            ways,
            SimId(0),
            &[],
            &rules::DEFAULTS,
        )
    }

    /// [`Walker::command_walkmesh`] preserving blocker avoidance disks when a
    /// moving target rebuilds `Walker` (`Mind::walk_to`).
    #[cfg_attr(not(feature = "probes"), allow(dead_code))]
    pub fn command_walkmesh_avoid(
        &mut self,
        level: &Level,
        player: &MotionState,
        now_ms: u64,
        ways: &dyn Ways,
        me: SimId,
        avoid_bodies: &[AvoidBody],
    ) -> Command {
        self.command_walkmesh_avoid_with_rules(
            level,
            player,
            now_ms,
            ways,
            me,
            avoid_bodies,
            &rules::DEFAULTS,
        )
    }

    /// [`Self::command_walkmesh_avoid`] reading a live [`rules::RuleBook`].
    #[allow(clippy::too_many_arguments)]
    pub fn command_walkmesh_avoid_with_rules(
        &mut self,
        level: &Level,
        player: &MotionState,
        now_ms: u64,
        ways: &dyn Ways,
        me: SimId,
        avoid_bodies: &[AvoidBody],
        book: &rules::RuleBook,
    ) -> Command {
        let mut blockers = Vec::new();
        if self.stage == 1 && self.avoid != [SimId(0); 2] {
            let (_, unentered_at) = trigger_goal_state(level, ways, player.origin, self.goal);
            let avoid_r = book.walking.avoid.radius_m;
            let pass = pass_units(book);
            for b in avoid_bodies {
                if b.who == me {
                    continue;
                }
                let in_avoid = b.who != SimId(0) && self.avoid.contains(&b.who);
                let still_blocker = b.still_unpushable
                    && (unentered_at || math::flat_distance(b.at, self.goal) >= pass);
                if in_avoid || still_blocker {
                    blockers.push(collision::nav::BlockerDisk {
                        centre: soles(b.at),
                        radius: avoid_r + b.space,
                        body_space: b.space,
                    });
                }
            }
        }
        let penalty = if blockers.is_empty() {
            0
        } else {
            book.walking.avoid.blocker_penalty_mm
        };
        let link_ctx = LinkStepCtx {
            caps: ways.link_caps(),
            link_ok: &|land| ways.link_ok(land),
            ground_nav: ways.ground_nav(),
            effective_run_mps: ways.effective_run_mps(),
        };
        self.command_round_avoid(
            level,
            player,
            now_ms,
            &|index| ways.door(index),
            &|face| ways.walls(face),
            (true, ways.waits_at_shut()),
            collision::nav::NavProfile::Walkmesh,
            penalty,
            &blockers,
            &link_ctx,
            book,
        )
    }

    /// [`Walker::command`] parameterized by [`collision::nav::NavProfile`].
    pub fn command_profile(
        &mut self,
        level: &Level,
        player: &MotionState,
        now_ms: u64,
        ways: &dyn Ways,
        profile: collision::nav::NavProfile,
    ) -> Command {
        self.command_profile_with_rules(level, player, now_ms, ways, profile, &rules::DEFAULTS)
    }

    /// [`Self::command_profile`] reading a live [`rules::RuleBook`].
    pub fn command_profile_with_rules(
        &mut self,
        level: &Level,
        player: &MotionState,
        now_ms: u64,
        ways: &dyn Ways,
        profile: collision::nav::NavProfile,
        book: &rules::RuleBook,
    ) -> Command {
        let link_ctx = LinkStepCtx {
            caps: ways.link_caps(),
            link_ok: &|land| ways.link_ok(land),
            ground_nav: ways.ground_nav(),
            effective_run_mps: ways.effective_run_mps(),
        };
        self.command_round_avoid(
            level,
            player,
            now_ms,
            &|index| ways.door(index),
            &|face| ways.walls(face),
            (true, ways.waits_at_shut()),
            profile,
            0,
            &[],
            &link_ctx,
            book,
        )
    }

    /// `command` for a walk a player steers (the playthrough harness's), not
    /// KOTOR's mover: one that finds no way looks again the next step, with
    /// no pathfinding wait.
    pub fn command_eager(
        &mut self,
        level: &Level,
        player: &MotionState,
        now_ms: u64,
        ways: &dyn Ways,
    ) -> Command {
        let link_ctx = LinkStepCtx {
            caps: ways.link_caps(),
            link_ok: &|land| ways.link_ok(land),
            ground_nav: ways.ground_nav(),
            effective_run_mps: ways.effective_run_mps(),
        };
        self.command_round_avoid(
            level,
            player,
            now_ms,
            &|index| ways.door(index),
            &|face| ways.walls(face),
            (false, false),
            collision::nav::NavProfile::JaBox,
            0,
            &[],
            &link_ctx,
            &rules::DEFAULTS,
        )
    }

    /// `command`, planning off the faces `walled` names (`route_round`);
    /// with `waits`, a walk that finds no way waits KOTOR's pathfinding wait
    /// before it looks again (`pathfind_wait_ms`); with `through_shut`, one
    /// with no way plans through the doors that will not open for it
    /// (`ThroughShut`).
    pub fn command_round(
        &mut self,
        level: &Level,
        player: &MotionState,
        now_ms: u64,
        state: &dyn Fn(u32) -> ObjectState,
        walled: &dyn Fn(u32) -> bool,
        (waits, through_shut): (bool, bool),
    ) -> Command {
        self.command_round_profile(
            level,
            player,
            now_ms,
            state,
            walled,
            (waits, through_shut),
            collision::nav::NavProfile::JaBox,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn command_round_profile(
        &mut self,
        level: &Level,
        player: &MotionState,
        now_ms: u64,
        state: &dyn Fn(u32) -> ObjectState,
        walled: &dyn Fn(u32) -> bool,
        (waits, through_shut): (bool, bool),
        profile: collision::nav::NavProfile,
    ) -> Command {
        self.command_round_profile_with_rules(
            level,
            player,
            now_ms,
            state,
            walled,
            (waits, through_shut),
            profile,
            &rules::DEFAULTS,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn command_round_profile_with_rules(
        &mut self,
        level: &Level,
        player: &MotionState,
        now_ms: u64,
        state: &dyn Fn(u32) -> ObjectState,
        walled: &dyn Fn(u32) -> bool,
        (waits, through_shut): (bool, bool),
        profile: collision::nav::NavProfile,
        book: &rules::RuleBook,
    ) -> Command {
        let link_ctx = LinkStepCtx::NONE;
        self.command_round_avoid(
            level,
            player,
            now_ms,
            state,
            walled,
            (waits, through_shut),
            profile,
            0,
            &[],
            &link_ctx,
            book,
        )
    }

    /// Evaluates active link crossing phases (`AlignAndRunUp`, `InTransit`) and
    /// transitions out of `Approach` once the walker reaches `leave`.
    fn step_link_state(
        &mut self,
        level: &Level,
        player: &MotionState,
        now_ms: u64,
        link_ctx: &LinkStepCtx<'_>,
        book: &rules::RuleBook,
    ) -> LinkStep {
        let Some(mut crossing) = self.link else {
            return LinkStep::KeepWalking;
        };
        if level.nav().is_none_or(|nav| nav.links.is_empty()) {
            self.link = None;
            return LinkStep::KeepWalking;
        }
        let link_dir = |leave: Vec3, land: Vec3| -> [f32; 2] {
            let dx = land[0] - leave[0];
            let dy = land[1] - leave[1];
            let len = (dx * dx + dy * dy).sqrt().max(f32::EPSILON);
            [dx / len, dy / len]
        };

        if crossing.phase == LinkPhase::Approach {
            let dist_leave = math::flat_distance(player.origin, crossing.leave);
            let same_floor = on_floor_of(player.origin, crossing.leave, book);
            let dir = link_dir(crossing.leave, crossing.land);
            let rel_x = player.origin[0] - crossing.leave[0];
            let rel_y = player.origin[1] - crossing.leave[1];
            let lip_proj = rel_x * dir[0] + rel_y * dir[1];
            let lateral = (rel_x * dir[1] - rel_y * dir[0]).abs();
            let fwd_speed = player.velocity[0] * dir[0] + player.velocity[1] * dir[1];
            let eff_run_units = link_ctx.effective_run_mps / UNIT;
            // Only enter smooth jump take-off once right at `leave` (not a full
            // `take_off` radius behind it, which would shorten jump reach by 0.6 m).
            let smooth_jump_entry = !link_ctx.ground_nav
                && crossing.kind == collision::nav::LinkKind::Jump
                && player.ground.is_some()
                && (player.origin[2] - crossing.leave[2]).abs() <= motion::STEP_HEIGHT
                && dist_leave <= book.walking.links.take_off
                && lip_proj >= -REACHED * 0.5
                && lateral <= REACHED
                && fwd_speed >= book.walking.links.run_up * eff_run_units;
            let at_leave = dist_leave <= REACHED && same_floor;
            if !at_leave && !smooth_jump_entry {
                return LinkStep::KeepWalking;
            }
            // Leaving `Approach`: unconditionally reset escalation (Finding 16).
            self.reset_escalation(now_ms);
            self.waypoint = Some(crossing.land);
            self.next = None;
            if link_ctx.ground_nav {
                let (dur, apex) = build_ground_nav_arc(
                    crossing.kind,
                    player.origin,
                    crossing.land,
                    link_ctx.effective_run_mps,
                    book,
                );
                crossing.phase = LinkPhase::InTransit;
                crossing.phase_since_ms = now_ms;
                crossing.arc_start = player.origin;
                crossing.arc_duration_ms = dur;
                crossing.arc_apex_units = apex;
                self.link = Some(crossing);
                return LinkStep::Steer(toward(player, crossing.land));
            }
            match crossing.kind {
                collision::nav::LinkKind::Drop => {
                    crossing.phase = LinkPhase::InTransit;
                    crossing.phase_since_ms = now_ms;
                    self.link = Some(crossing);
                    return LinkStep::Steer(toward(player, crossing.land));
                }
                collision::nav::LinkKind::Jump => {
                    crossing.phase = LinkPhase::AlignAndRunUp;
                    crossing.phase_since_ms = now_ms;
                    self.link = Some(crossing);
                    // Fall through immediately to evaluate AlignAndRunUp on this tick.
                }
            }
        }

        if crossing.phase == LinkPhase::AlignAndRunUp {
            if link_landed(level, player, &crossing, book) {
                self.finish_link_crossing(now_ms);
                return LinkStep::Landed;
            }
            let fell_pit = player.ground.is_some()
                && (player.origin[2] - crossing.leave[2]) * UNIT
                    < -book.walking.searches.floor_below_m
                && (player.origin[2] - crossing.land[2]) * UNIT
                    < -book.walking.searches.floor_below_m;
            if fell_pit || now_ms >= crossing.phase_since_ms + book.walking.links.align_timeout_ms {
                self.abort_link_crossing(now_ms);
                return LinkStep::Aborted;
            }
            self.waypoint = Some(crossing.land);
            self.next = None;
            // If already airborne (e.g. stepped off lip), enter InTransit.
            if player.ground.is_none() {
                crossing.phase = LinkPhase::InTransit;
                crossing.phase_since_ms = now_ms;
                self.link = Some(crossing);
                return LinkStep::Steer(toward(player, crossing.land));
            }
            let dir = link_dir(crossing.leave, crossing.land);
            let fwd_speed = player.velocity[0] * dir[0] + player.velocity[1] * dir[1];
            let eff_run_units = link_ctx.effective_run_mps / UNIT;
            let lip_proj = (player.origin[0] - crossing.leave[0]) * dir[0]
                + (player.origin[1] - crossing.leave[1]) * dir[1];
            let near_leave = math::flat_distance(player.origin, crossing.leave)
                <= book.walking.links.take_off
                && (player.origin[2] - crossing.leave[2]).abs() <= motion::STEP_HEIGHT;
            let at_lip = lip_proj >= -REACHED * 0.5;
            let speed_ready = fwd_speed >= book.walking.links.run_up * eff_run_units;
            if near_leave && at_lip && (speed_ready || lip_proj >= 0.0) {
                crossing.phase = LinkPhase::InTransit;
                crossing.phase_since_ms = now_ms;
                self.link = Some(crossing);
                let mut cmd = toward(player, crossing.land);
                cmd.up = i8::MAX;
                return LinkStep::Steer(cmd);
            }
            return LinkStep::Steer(toward(player, crossing.land));
        }

        // LinkPhase::InTransit
        if link_landed(level, player, &crossing, book) {
            self.finish_link_crossing(now_ms);
            return LinkStep::Landed;
        }
        let timeout_ms = match crossing.kind {
            collision::nav::LinkKind::Jump => book.walking.links.jump_timeout_ms,
            collision::nav::LinkKind::Drop => book.walking.links.drop_timeout_ms,
        };
        let timed_out = now_ms >= crossing.phase_since_ms + timeout_ms;
        let fell_pit = player.ground.is_some()
            && (player.origin[2] - crossing.leave[2]) * UNIT < -book.walking.searches.floor_below_m
            && (player.origin[2] - crossing.land[2]) * UNIT < -book.walking.searches.floor_below_m;
        let short_jump_landed = !link_ctx.ground_nav
            && crossing.kind == collision::nav::LinkKind::Jump
            && player.ground.is_some()
            && now_ms >= crossing.phase_since_ms + 250
            && math::flat_distance(player.origin, crossing.leave)
                < math::flat_distance(player.origin, crossing.land);
        if timed_out || fell_pit || short_jump_landed {
            self.abort_link_crossing(now_ms);
            return LinkStep::Aborted;
        }
        self.waypoint = Some(crossing.land);
        self.next = None;
        let mut cmd = toward(player, crossing.land);
        // Retry take-off press if still grounded right at take-off on a JaDefault jump.
        if !link_ctx.ground_nav
            && crossing.kind == collision::nav::LinkKind::Jump
            && player.ground.is_some()
            && now_ms <= crossing.phase_since_ms + 150
            && math::flat_distance(player.origin, crossing.leave) <= book.walking.links.take_off
        {
            cmd.up = i8::MAX;
        }
        LinkStep::Steer(cmd)
    }

    #[allow(clippy::too_many_arguments)]
    fn command_round_avoid(
        &mut self,
        level: &Level,
        player: &MotionState,
        now_ms: u64,
        state: &dyn Fn(u32) -> ObjectState,
        walled: &dyn Fn(u32) -> bool,
        (waits, through_shut): (bool, bool),
        profile: collision::nav::NavProfile,
        blocker_penalty_mm: u32,
        blockers: &[collision::nav::BlockerDisk],
        link_ctx: &LinkStepCtx<'_>,
        book: &rules::RuleBook,
    ) -> Command {
        let idle = mind::looking(player, player.view[0], player.view[1]);
        if self.arrived_with_rules(level, player, book) || self.arrived_beside {
            self.waypoint = None;
            self.next = None;
            self.link = None;
            return idle;
        }
        if self.link.is_some() {
            match self.step_link_state(level, player, now_ms, link_ctx, book) {
                LinkStep::Steer(cmd) => return cmd,
                LinkStep::Aborted => return idle,
                LinkStep::KeepWalking | LinkStep::Landed => {}
            }
        }
        let flat = |corner: Vec3| math::flat_distance(corner, player.origin);
        let kotor_escalating = profile == collision::nav::NavProfile::Walkmesh && self.stage >= 1;
        let stalled = !kotor_escalating && now_ms >= self.since_ms + book.walking.route.stall_ms;
        let reached = self.turns_at(level, player.origin, book);
        // A walk that reaches its corner counts its stalls afresh, and a
        // sidestep it took on a stall ends there. The side of a sidestep is
        // read from the count of stalls, so a sidestep left running after
        // the count went back to 0 turned to the other side. In the Sith base
        // on Taris (`tar_m09aa`), a walk west of the elevator stalled against
        // a wall and stepped aside to its corner. The rest of the sidestep
        // then took the body 0.9 m back east along the wall, where the walk
        // stalled again, and the walk swung so for good.
        if reached && !self.rounding {
            self.stalls = 0;
            self.aside_until_ms = 0;
        }
        if stalled && self.waypoint.is_some() {
            self.stalls = self.stalls.saturating_add(1).min(127);
            if self.stalls % 2 == 1 {
                self.aside_until_ms = now_ms + book.walking.route.sidestep_ms;
            }
        }
        let waiting = self.waypoint.is_none() && now_ms < self.since_ms;
        if !waiting && (self.waypoint.is_none() || (!kotor_escalating && (reached || stalled))) {
            let (kept, best, since_ms) = (self.waypoint, self.best, self.since_ms);
            let _ = self.plan_avoid(
                level,
                player.origin,
                (state, through_shut),
                walled,
                stalled,
                profile,
                blocker_penalty_mm,
                blockers,
                link_ctx,
                now_ms,
                book,
            );
            self.since_ms = match self.waypoint {
                None if waits => now_ms + pathfind_wait_ms(now_ms, self.goal, book),
                _ => now_ms,
            };
            // A plan that keeps the corner the walk made for leaves the
            // walk's progress as it was, so a walk held short of that corner
            // still counts a stall. A walk that stood within reach of a
            // corner it could not leave planned again on every step. Each
            // plan started the stall's clock again, and the player stood
            // still for good in Anchorhead on Tatooine (`tat_m17aa`).
            if !stalled && self.waypoint.is_some() && self.waypoint == kept {
                self.best = best;
                self.since_ms = since_ms;
            }
            // If planning just selected a link whose take-off point the actor
            // is already standing on, enter the crossing immediately.
            if self.link.is_some() {
                match self.step_link_state(level, player, now_ms, link_ctx, book) {
                    LinkStep::Steer(cmd) => return cmd,
                    LinkStep::Aborted => return idle,
                    LinkStep::KeepWalking | LinkStep::Landed => {}
                }
            }
        }
        let Some(corner) = self.waypoint else {
            return idle;
        };
        let distance = flat(corner);
        if distance < self.best - book.walking.route.headway {
            self.best = distance;
            self.since_ms = now_ms;
        }
        let mut command = toward(player, corner);
        if !kotor_escalating && now_ms < self.aside_until_ms {
            command.right = if self.stalls % 4 == 1 { 127 } else { -127 };
        }
        command
    }

    #[allow(clippy::too_many_arguments)]
    fn plan_avoid(
        &mut self,
        level: &Level,
        at: Vec3,
        (state, through_shut): (&dyn Fn(u32) -> ObjectState, bool),
        walled: &dyn Fn(u32) -> bool,
        skip: bool,
        profile: collision::nav::NavProfile,
        blocker_penalty_mm: u32,
        blockers: &[collision::nav::BlockerDisk],
        link_ctx: &LinkStepCtx<'_>,
        now_ms: u64,
        book: &rules::RuleBook,
    ) -> bool {
        self.rounding = false;
        let back = back_on_profile(level, at, profile, book);
        let under = back.filter(|on| math::flat_distance(*on, at) <= REACHED);
        let route = |state: &dyn Fn(u32) -> ObjectState| {
            route_round_avoid_with_links_rules(
                level,
                at,
                self.goal,
                state,
                walled,
                profile,
                blocker_penalty_mm,
                blockers,
                link_ctx.caps,
                link_ctx.link_ok,
                book,
            )
            .or_else(|| {
                route_round_avoid_with_links_rules(
                    level,
                    under?,
                    self.goal,
                    state,
                    walled,
                    profile,
                    blocker_penalty_mm,
                    blockers,
                    link_ctx.caps,
                    link_ctx.link_ok,
                    book,
                )
            })
        };
        let opened = |index: u32| match state(index) {
            shut if !passable(level, index, shut) && is_door(level, index) => {
                ObjectState { state: 1, ..shut }
            }
            stands => stands,
        };
        let primary = route(state);
        let used_opened = primary.is_none() && through_shut;
        let active_state: &dyn Fn(u32) -> ObjectState = if used_opened { &opened } else { state };
        let chosen = primary.or_else(|| route(&opened).filter(|_| through_shut));
        let has_route = if let Some((corners, next_link)) = chosen {
            // Finding 21: when approaching a link's take-off point, keep
            // `leave` (the last corner of `corners`) with `fresh = true` so a
            // stall 12..54 units before `leave` never skips it or triggers
            // `pathfind_wait_ms`.
            let keep_terminal = self.since_ms == 0 || next_link.is_some();
            if let Some(idx) = next_corner_index_profile(
                level,
                &corners,
                at,
                skip,
                keep_terminal,
                active_state,
                walled,
                profile,
                book,
            ) {
                self.waypoint = Some(corners[idx]);
                self.next = (profile == collision::nav::NavProfile::Walkmesh)
                    .then(|| corners.get(idx + 1).copied())
                    .flatten();
                self.route_left_mm = polyline_mm(corners[idx], &corners[idx + 1..]);
                self.link = next_link.map(|planned| {
                    LinkCrossing::approach(
                        planned,
                        floor_to_origin(planned.leave),
                        floor_to_origin(planned.land),
                        now_ms,
                    )
                });
                true
            } else if let Some(planned) = next_link {
                // Already within `REACHED` of `leave`: keep `leave` and record
                // `Approach` so `step_link_state` enters the crossing at once.
                let leave = floor_to_origin(planned.leave);
                let land = floor_to_origin(planned.land);
                self.waypoint = Some(leave);
                self.next = None;
                self.route_left_mm = 0;
                self.link = Some(LinkCrossing::approach(planned, leave, land, now_ms));
                true
            } else if profile == collision::nav::NavProfile::Walkmesh
                && let Some(&end) = corners.last()
            {
                // Already within `REACHED` of the final corner (e.g. a move
                // with `range < REACHED` replanning after a bump): keep
                // heading straight for the goal rather than declaring no route.
                self.waypoint = Some(end);
                self.next = None;
                self.route_left_mm = 0;
                self.link = None;
                true
            } else {
                self.waypoint = back.filter(|_| under.is_none());
                self.next = None;
                self.route_left_mm = 0;
                self.link = None;
                false
            }
        } else {
            self.waypoint = back.filter(|_| under.is_none());
            self.next = None;
            self.route_left_mm = 0;
            self.link = None;
            false
        };
        self.best = f32::MAX;
        has_route
    }

    /// After a stall, a body standing in the way to the corner (`bodies`:
    /// the others' origins, units) is gone round: the walker makes for the
    /// side of it a body fits on and the navigation mesh holds (`beside`),
    /// and plans on from there. Not one at the walk's
    /// goal (whom it follows or fights), nor again while it makes for a
    /// side of that body. The navigation mesh knows only the level; KOTOR's
    /// walkers step round a creature in their way. The body gone round, if
    /// any.
    pub fn around(&mut self, level: &Level, player: &MotionState, bodies: &[Vec3]) -> Option<Vec3> {
        self.around_with_rules(level, player, bodies, &rules::DEFAULTS)
    }

    /// [`Self::around`] reading a live [`rules::RuleBook`].
    pub fn around_with_rules(
        &mut self,
        level: &Level,
        player: &MotionState,
        bodies: &[Vec3],
        book: &rules::RuleBook,
    ) -> Option<Vec3> {
        let corner = self.waypoint.filter(|_| self.stalls > 0)?;
        let at = player.origin;
        let way = [corner[0] - at[0], corner[1] - at[1]];
        let length = (way[0] * way[0] + way[1] * way[1]).sqrt();
        if length < 1.0 {
            return None;
        }
        let dir = [way[0] / length, way[1] / length];
        let pass = pass_units(book);
        let blocking = bodies
            .iter()
            .filter_map(|body| {
                let rel = [body[0] - at[0], body[1] - at[1]];
                let ahead = rel[0] * dir[0] + rel[1] * dir[1];
                let side = rel[0] * dir[1] - rel[1] * dir[0];
                let at_goal = math::flat_distance(*body, self.goal) < pass;
                let touching = math::flat_distance(*body, at) < pass;
                ((ahead > 0.0 || touching)
                    && ahead < (length + pass).min(book.walking.route.ahead_passes * pass)
                    && side.abs() < pass
                    && !at_goal)
                    .then_some((ahead, *body))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0));
        // Not while already making for a side of one.
        let (_, body) = blocking.filter(|_| !self.rounding)?;
        let beside = beside(level, at, corner, body, bodies, book)?;
        self.round(beside);
        Some(body)
    }

    /// A walk that its player's keys steer in the Classic mode runs into a
    /// body in its way, and goes round it as KOTOR's walker does.
    ///
    /// The walker stands as `player`, with a personal space of `space`
    /// metres. `bodies` are the others, and none of them is hostile to the
    /// walker. The walker runs into the nearest body that stands in its way.
    /// A body stands in its way when it is ahead of the walker on the way to
    /// the corner it makes for, when it is less than the passing room
    /// (`pass_units`) off that way, and when its box is less than the
    /// passing room from the walker's box. The walk does not run into the
    /// body at its goal, nor into the one it is already going round
    /// (`passes`), nor into any body while it makes for a side of one.
    ///
    /// The walk then goes round the body it ran into (`bump`, which picks
    /// a side with `beside_kotor`). A player pushes no one aside. K1's
    /// walker plots a path round a creature that blocks its step, on the
    /// side whose way is clear (`CAvoidCreature::PlotPathAroundCreature`).
    /// The game's own walks, the Classic mode's click to move among them,
    /// meet bodies this way (`move_actors`).
    ///
    /// The ground movement keeps a body's box out of the others. A walk
    /// steered by keys found no other way past a companion that stood beside
    /// a corner of its route. On the Ebon Hawk's outer hull in TSL's
    /// prologue (`002ebo`), a corner of the route stood 0.56 m from 3C-FD.
    /// T3-M4 slid along the droid and back for good.
    ///
    /// Returns where the body gone round stands (its origin, units), if the
    /// walk went round one.
    pub fn meet_in_way(
        &mut self,
        level: &Level,
        player: &MotionState,
        space: f32,
        bodies: &[Met],
        ways: &dyn Ways,
    ) -> Option<Vec3> {
        self.meet_in_way_with_rules(level, player, space, bodies, ways, &rules::DEFAULTS)
    }

    /// [`Self::meet_in_way`] reading a live [`rules::RuleBook`].
    pub fn meet_in_way_with_rules(
        &mut self,
        level: &Level,
        player: &MotionState,
        space: f32,
        bodies: &[Met],
        ways: &dyn Ways,
        book: &rules::RuleBook,
    ) -> Option<Vec3> {
        if self.rounding {
            return None;
        }
        let corner = self.waypoint?;
        let at = player.origin;
        let way = [corner[0] - at[0], corner[1] - at[1]];
        let length = math::flat_length([way[0], way[1], 0.0]);
        if length < 1.0 {
            return None;
        }
        let dir = [way[0] / length, way[1] / length];
        let pass = pass_units(book);
        let met = bodies
            .iter()
            .filter(|met| !met.hostile && !self.passes_with_rules(met, book))
            .filter(|met| {
                let rel = [met.at[0] - at[0], met.at[1] - at[1]];
                let ahead = rel[0] * dir[0] + rel[1] * dir[1];
                let off = rel[0] * dir[1] - rel[1] * dir[0];
                ahead > 0.0 && off.abs() < pass && box_apart(at, met.at) < pass
            })
            .min_by(|a, b| {
                math::flat_distance(a.at, at).total_cmp(&math::flat_distance(b.at, at))
            })?;
        let met = Met { push: None, ..*met };
        self.meet_with_rules(level, player, space, &met, bodies, ways, book);
        self.rounding.then_some(met.at)
    }

    /// Making for `beside`, a side of a body in its way, and planning on
    /// from there.
    fn round(&mut self, beside: Vec3) {
        self.waypoint = Some(beside);
        self.next = None;
        self.rounding = true;
        self.best = f32::MAX;
    }

    /// KOTOR's walker standing as `player` (its personal space `space`,
    /// metres) running into `met`, the others standing as `bodies` (`met`
    /// among them): one it may push it puts aside (`pushed_aside`) and walks
    /// on, giving where; any other it bumps into (`bump`).
    #[cfg_attr(not(feature = "probes"), allow(dead_code))]
    pub fn meet(
        &mut self,
        level: &Level,
        player: &MotionState,
        space: f32,
        met: &Met,
        bodies: &[Met],
        ways: &dyn Ways,
    ) -> Option<Vec3> {
        self.meet_with_rules(level, player, space, met, bodies, ways, &rules::DEFAULTS)
    }

    /// [`Self::meet`] reading a live [`rules::RuleBook`].
    #[allow(clippy::too_many_arguments)]
    pub fn meet_with_rules(
        &mut self,
        level: &Level,
        player: &MotionState,
        space: f32,
        met: &Met,
        bodies: &[Met],
        ways: &dyn Ways,
        book: &rules::RuleBook,
    ) -> Option<Vec3> {
        let toward = self.heading();
        let pushed = met.push.and_then(|theirs| {
            let rest: Vec<Vec3> = bodies
                .iter()
                .filter(|other| other.who != met.who)
                .map(|other| other.at)
                .chain(std::iter::once(player.origin))
                .collect();
            pushed_aside_with_rules(
                level,
                player.origin,
                toward,
                met.at,
                space + theirs,
                &rest,
                book,
            )
        });
        if pushed.is_none() {
            self.bump(level, player, space, met, bodies, ways, book);
        }
        pushed
    }

    /// Where the walk heads past the bodies it meets: the corner it makes
    /// for, or its goal while it goes round a body or has no corner.
    pub fn heading(&self) -> Vec3 {
        self.waypoint
            .filter(|_| !self.rounding)
            .unwrap_or(self.goal)
    }

    /// A walk whose `command` moves it at `speed_mps` none (a body that
    /// cannot walk) is given up [verify: what KOTOR's walker does then].
    pub fn give_up_unable(&mut self, command: &Command, speed_mps: f32) {
        if (command.forward != 0 || command.right != 0) && speed_mps <= 0.0 {
            self.give_up();
        }
    }

    /// Whether `met` is one this walk does not bump into: the body at its
    /// goal (whom it follows or fights, `pass` from it), or the one it is
    /// going round.
    #[cfg_attr(not(feature = "probes"), allow(dead_code))]
    pub fn passes(&self, met: &Met) -> bool {
        self.passes_with_rules(met, &rules::DEFAULTS)
    }

    /// [`Self::passes`] reading a live [`rules::RuleBook`].
    pub fn passes_with_rules(&self, met: &Met, book: &rules::RuleBook) -> bool {
        math::flat_distance(met.at, self.goal) < pass_units(book)
            || (self.rounding && self.bumped.is_some_and(|(was, _)| was == met.who))
    }

    /// A bump into `met` by KOTOR's walker standing as `player`, the others
    /// standing at `bodies`: the walk goes round it (`beside_kotor`), or gives
    /// up on its 6th bump, on meeting the same body where it met it last
    /// unless that one `walks` on, or with no side to go round by. It never
    /// waits for a body to clear (TSL's `CSWSCreature::WalkUpdateLocationDistance`).
    #[allow(clippy::too_many_arguments)]
    fn bump(
        &mut self,
        level: &Level,
        player: &MotionState,
        space: f32,
        met: &Met,
        bodies: &[Met],
        ways: &dyn Ways,
        book: &rules::RuleBook,
    ) {
        let spot = [player.origin[0], player.origin[1]];
        let again = !met.walks
            && self.bumped.is_some_and(|(was, there)| {
                was == met.who
                    && math::flat_length([there[0] - spot[0], there[1] - spot[1], 0.0]) <= REACHED
            });
        self.bumps = self.bumps.saturating_add(1).min(STUCK_STALLS);
        self.bumped = Some((met.who, spot));
        let corner = self
            .waypoint
            .filter(|_| !self.rounding)
            .unwrap_or(self.goal);
        let side = (!again && self.bumps < STUCK_STALLS)
            .then(|| beside_kotor(level, player.origin, corner, space, met, bodies, ways, book))
            .flatten();
        match side {
            Some(side) => self.round(side),
            None => self.bumps = STUCK_STALLS,
        }
    }
}

/// The side of a body standing at `body` (its origin, units) in the way
/// of one at `at` making for `corner` that it goes round by: a spot a body
/// fits on (`Level::fits_put_down`, standing on the mesh's floor there as
/// KOTOR's walker holds it, `lift` over it) over the navigation mesh, clear
/// of every body at `bodies`, beside the body across the way, one the
/// corner lies straight on from (`straight`) before one a wall stands
/// between, then the nearer the corner; the wider when a crowd takes both near
/// ones (the nearer of IT-31's two sides was the pocket the walk had slid
/// into, round a wall's end from its corner). `None` when none
/// is. Tested at the walker's own height, a floor a few millimetres
/// higher beside it (Chuundar's wooden throne room) had put every side in
/// the floor, and the player stood pressed into Freyyr for good.
fn beside(
    level: &Level,
    at: Vec3,
    corner: Vec3,
    body: Vec3,
    bodies: &[Vec3],
    book: &rules::RuleBook,
) -> Option<Vec3> {
    let way = [corner[0] - at[0], corner[1] - at[1]];
    let way = if math::flat_length([way[0], way[1], 0.0]) < 1.0 {
        [body[0] - at[0], body[1] - at[1]]
    } else {
        way
    };
    let length = math::flat_length([way[0], way[1], 0.0]).max(f32::EPSILON);
    let across = [-way[1] / length, way[0] / length];
    let flat_to = |p: Vec3| ((p[0] - corner[0]).powi(2) + (p[1] - corner[1]).powi(2)).sqrt();
    let walled = |p: Vec3| !straight_with_rules(level, p, corner, book);
    let pass = pass_units(book);
    let clear = |p: &Vec3| {
        bodies
            .iter()
            .all(|b| math::flat_length([b[0] - p[0], b[1] - p[1], 0.0]) >= pass)
    };
    let floor_below = book.walking.searches.floor_below_m;
    let floor_above = book.walking.searches.floor_above_m;
    let lift = book.walking.walker.lift;
    book.walking.route.sides.into_iter().find_map(|wide| {
        [1.0, -1.0]
            .map(|side| {
                [
                    body[0] + across[0] * side * pass * wide,
                    body[1] + across[1] * side * pass * wide,
                    at[2],
                ]
            })
            .into_iter()
            .filter_map(|p| match level.nav() {
                None => Some(p),
                Some(nav) => {
                    nav.locate(soles(p), 0.5, 0.5)?;
                    if !nav.keeps_to(soles(at), soles(p)) {
                        return None;
                    }
                    let floor = nav.height(soles(p), floor_below, floor_above)?;
                    Some([p[0], p[1], floor / UNIT + lift - motion::SOLE_Z])
                }
            })
            .filter(|p| clear(p) && level.fits_put_down_with_rules(*p, book))
            .min_by(|a, b| {
                walled(*a)
                    .cmp(&walled(*b))
                    .then(flat_to(*a).total_cmp(&flat_to(*b)))
            })
    })
}

/// Validated side target for KOTOR's walkmesh walker (`kotor_step`): rejects
/// any candidate whose straight leg from `at` crosses a `.wok` hole, a
/// `.pwk` placeable footprint, a shut unopenable door, or a `MadeWalls` face
/// (`NavMesh::keeps_to_through`). In narrow hallways where `sides` lie past the
/// corridor walls, tries circular personal-space passing (`tight_pass`, and
/// `half_pass` when `met.walks` is oncoming so both walkers take opposite
/// lanes).
#[allow(clippy::too_many_arguments)]
fn beside_kotor(
    level: &Level,
    at: Vec3,
    corner: Vec3,
    space: f32,
    met: &Met,
    bodies: &[Met],
    ways: &dyn Ways,
    book: &rules::RuleBook,
) -> Option<Vec3> {
    let body = met.at;
    let way = [corner[0] - at[0], corner[1] - at[1]];
    let way = if math::flat_length([way[0], way[1], 0.0]) < 1.0 {
        [body[0] - at[0], body[1] - at[1]]
    } else {
        way
    };
    let length = math::flat_length([way[0], way[1], 0.0]).max(f32::EPSILON);
    let across = [-way[1] / length, way[0] / length];
    let flat_to = |p: Vec3| ((p[0] - corner[0]).powi(2) + (p[1] - corner[1]).powi(2)).sqrt();
    let walled_to_corner = |p: Vec3| !straight_with_rules(level, p, corner, book);
    let tight_pass = (space + met.space + book.walking.walker.push_margin_m) / UNIT;
    let pass = pass_units(book);
    let sides = book.walking.route.sides;
    let mut offsets: Vec<(f32, bool, bool)> = vec![
        (pass * sides[0], true, false),
        (pass * sides[1], true, false),
        (tight_pass, false, false),
    ];
    if met.walks {
        offsets.push((0.55 * tight_pass, false, true));
    }
    let can_pass = |index: u32| passable(level, index, ways.door(index));
    let face_walled = |face: u32| ways.walls(face);
    let floor_below = book.walking.searches.floor_below_m;
    let floor_above = book.walking.searches.floor_above_m;
    let lift = book.walking.walker.lift;
    offsets
        .into_iter()
        .find_map(|(offset, check_box, oncoming_lane)| {
            [1.0f32, -1.0]
                .map(|side| {
                    [
                        body[0] + across[0] * side * offset,
                        body[1] + across[1] * side * offset,
                        at[2],
                    ]
                })
                .into_iter()
                .filter_map(|p| match level.nav() {
                    None => Some(p),
                    Some(nav) => {
                        let profile = collision::nav::NavProfile::Walkmesh;
                        nav.locate_profile(soles(p), 0.5, 0.5, profile)?;
                        if !nav.keeps_to_through_profile(
                            soles(at),
                            soles(p),
                            &can_pass,
                            &face_walled,
                            profile,
                        ) {
                            return None;
                        }
                        let floor =
                            nav.height_profile(soles(p), floor_below, floor_above, profile)?;
                        Some([p[0], p[1], floor / UNIT + lift - motion::SOLE_Z])
                    }
                })
                .filter(|p| {
                    let clear_bodies = bodies.iter().all(|other| {
                        if oncoming_lane && other.who == met.who {
                            return true;
                        }
                        math::flat_distance(*p, other.at) >= (space + other.space) / UNIT
                    });
                    clear_bodies && (!check_box || level.fits_put_down_with_rules(*p, book))
                })
                .min_by(|a, b| {
                    walled_to_corner(*a)
                        .cmp(&walled_to_corner(*b))
                        .then(flat_to(*a).total_cmp(&flat_to(*b)))
                })
        })
}

/// [`floor_rise`] reading a live [`rules::RuleBook`].
pub(crate) fn floor_rise_with_rules(level: &Level, at: Vec3, book: &rules::RuleBook) -> f32 {
    let Some(nav) = level.nav() else {
        return 0.0;
    };
    let floor = |p: Vec3| {
        nav.height(
            soles(p),
            book.walking.searches.floor_below_m,
            book.walking.searches.floor_above_m,
        )
    };
    let Some(here) = floor(at) else {
        return 0.0;
    };
    let half = motion::HALF_WIDTH;
    [[-half, -half], [-half, half], [half, -half], [half, half]]
        .into_iter()
        .filter_map(|[x, y]| floor([at[0] + x, at[1] + y, at[2]]))
        .fold(0.0, |rise: f32, corner| rise.max(corner - here))
        / UNIT
}

/// A body a walker may run into: who, where it stands (its origin, units),
/// where KOTOR's walker pushes it aside rather than bumping into it (it is
/// idle, not hostile to the walker, and neither is a player), its personal
/// space (metres), and whether a walk of its own not given up carries it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Met {
    pub who: SimId,
    pub at: Vec3,
    pub space: f32,
    pub push: Option<f32>,
    pub walks: bool,
    pub hostile: bool,
    pub still: bool,
}

pub fn pushed_aside(
    level: &Level,
    at: Vec3,
    toward: Vec3,
    body: Vec3,
    spaces: f32,
    bodies: &[Vec3],
) -> Option<Vec3> {
    pushed_aside_with_rules(level, at, toward, body, spaces, bodies, &rules::DEFAULTS)
}

/// [`pushed_aside`] reading a live [`rules::RuleBook`].
pub fn pushed_aside_with_rules(
    level: &Level,
    at: Vec3,
    toward: Vec3,
    body: Vec3,
    spaces: f32,
    bodies: &[Vec3],
    book: &rules::RuleBook,
) -> Option<Vec3> {
    let way = [toward[0] - at[0], toward[1] - at[1]];
    let length = math::flat_length([way[0], way[1], 0.0]).max(f32::EPSILON);
    let dir = [way[0] / length, way[1] / length];
    let off_way = |p: Vec3| {
        let along = ((p[0] - at[0]) * dir[0] + (p[1] - at[1]) * dir[1]).clamp(0.0, length);
        [
            p[0] - (at[0] + dir[0] * along),
            p[1] - (at[1] + dir[1] * along),
        ]
    };
    let out = off_way(body);
    let off = math::flat_length([out[0], out[1], 0.0]);
    let out = if off < 1e-3 {
        [dir[1], -dir[0]]
    } else {
        [out[0] / off, out[1] / off]
    };
    let apart = ((spaces + book.walking.walker.push_margin_m) / UNIT).max(CONTACT);
    let near = [body[0] - out[0] * off, body[1] - out[1] * off];
    let first = [near[0] + out[0] * apart, near[1] + out[1] * apart, body[2]];
    let facing = math::atan2_deg(out[1], out[0]);
    let rings = book.walking.walker.push_rings.into_iter().flat_map(|ring| {
        (0..8).map(move |k| {
            let (sin, cos) = math::sin_cos_deg(facing + k as f32 * 45.0);
            [first[0] + ring * cos, first[1] + ring * sin, first[2]]
        })
    });
    let nav = level.nav()?;
    let floor_below = book.walking.searches.floor_below_m;
    let floor_above = book.walking.searches.floor_above_m;
    let lift = book.walking.walker.lift;
    std::iter::once(first)
        .chain(rings)
        .filter(|p| {
            let off = off_way(*p);
            math::flat_length([off[0], off[1], 0.0]) >= CONTACT
                && bodies.iter().all(|other| box_apart(*p, *other) >= CONTACT)
                && stands_with_rules(level, *p, book)
                && straight_with_rules(level, body, *p, book)
        })
        .find_map(|p| {
            let height = nav.height(soles(p), floor_below, floor_above)?;
            Some([p[0], p[1], height / UNIT + lift - motion::SOLE_Z])
        })
}

/// What a step of KOTOR's walker did (`kotor_step`): where the body stands
/// after it (its origin, units), its velocity (units a second: the step
/// over the time, none once it stands), its yaw (degrees: the step's way),
/// its legs' animation (a walk, a run, or a stand when it arrives, meets a
/// body or a shut door), the body it bumped into, the shut door (the
/// level's entity) it stopped at, which a creature opens as one move_body walks
/// runs into a door, and the body it pushed aside and where to (`Met`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stepped {
    pub origin: Vec3,
    pub velocity: Vec3,
    pub yaw: f32,
    pub legs: Anim,
    pub bumped: Option<SimId>,
    pub door: Option<u32>,
    pub pushed: Option<(SimId, Vec3)>,
    pub slid: bool,
    pub pass_through: bool,
}

/// Whether the walk `walker` of a body standing at `origin` (units) goes
/// through the door `door` (the level's entity, placed as `panel`): its next corner stands
/// on the far side of the door's panel, or the corner is in the doorway
/// (on a face of the navigation mesh that is the door's) and the walk's
/// goal stands on the far side. KOTOR's creatures open a door only where
/// their path leads through it. A body pushed against a door's panel from
/// its own side does not open it. On the Endar Spire, a Sith fighting
/// beside end_door10_cut2 was knocked back against it and opened it. The
/// room-5 scene waits for a party member to open that door
/// (`k_pend_room5_02`), so it never played (#397).
pub fn heads_through(
    level: &Level,
    walker: &Walker,
    origin: Vec3,
    (door, panel): (u32, &ObjectData),
) -> bool {
    let (sin, cos) = math::sin_cos_deg(panel.yaw);
    let side = |p: Vec3| {
        let off = [
            p[0] * UNIT - panel.position[0],
            p[1] * UNIT - panel.position[1],
        ];
        cos * off[1] - sin * off[0] > 0.0
    };
    let across = |p: Vec3| side(p) != side(origin);
    let corner = walker.waypoint.unwrap_or(walker.goal);
    let in_doorway = level.nav().is_some_and(|nav| {
        face_under_profile(
            nav,
            soles(corner),
            collision::nav::NavProfile::Walkmesh,
            &rules::DEFAULTS,
        )
        .and_then(|face| nav.faces[face as usize].entity)
            == Some(door)
    });
    across(corner) || in_doorway && across(walker.goal)
}

/// How near (units, along either axis) two bodies' origins come before
/// their boxes touch: their widths.
const CONTACT: f32 = 2.0 * motion::HALF_WIDTH;

/// How far apart two bodies' boxes stand (units): their origins' farther
/// apart along x or y, as the boxes are square to the axes.
fn box_apart(a: Vec3, b: Vec3) -> f32 {
    (a[0] - b[0]).abs().max((a[1] - b[1]).abs())
}

/// Whether `goal` (origin, units) lies inside any active `OnEnter` / linked
/// trigger of `level` (`has_goal_trigger`), and whether `at` (origin, units)
/// has not yet entered all such triggers (`any_unentered`).
fn trigger_goal_state(level: &Level, ways: &dyn Ways, at: Vec3, goal: Vec3) -> (bool, bool) {
    let at_m = math::scale(at, UNIT);
    let goal_m = math::scale(goal, UNIT);
    let mut has_goal_trigger = false;
    let mut any_unentered = false;
    for (idx, obj) in level.placed().iter().enumerate() {
        if obj.kind != ObjectKind::Trigger
            || obj.geometry.is_empty()
            || ways.door(idx as u32).state == collision::GONE
        {
            continue;
        }
        let fires_enter = obj.link.is_some()
            || obj
                .scripts
                .iter()
                .any(|(hook, script)| hook == "ScriptOnEnter" && !script.is_empty());
        if !fires_enter || !level.in_trigger(obj, goal_m) {
            continue;
        }
        has_goal_trigger = true;
        if !level.in_trigger(obj, at_m) {
            any_unentered = true;
        }
    }
    (has_goal_trigger, any_unentered)
}

/// Body candidate passed to [`Walker::command_walkmesh_avoid`] so rebuilt
/// walkers on moving targets see the same blocker mask as [`kotor_step_at`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AvoidBody {
    pub who: SimId,
    pub at: Vec3,
    pub space: f32,
    pub still_unpushable: bool,
}

/// Escalation context passed to [`kotor_step_at`] by authority and client
/// prediction (`move_actors`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct KotorStepCtx {
    pub now_ms: u64,
    pub allow_reroute: bool,
    pub allow_stage2: bool,
}

fn build_blocker_disks(
    route: &Walker,
    bodies: &[Met],
    unentered_at: bool,
    book: &rules::RuleBook,
) -> Vec<collision::nav::BlockerDisk> {
    let avoid_r = book.walking.avoid.radius_m;
    let pass = pass_units(book);
    bodies
        .iter()
        .filter(|b| {
            let in_avoid = b.who != SimId(0) && route.avoid.contains(&b.who);
            let still_blocker = b.still
                && b.push.is_none()
                && (unentered_at || math::flat_distance(b.at, route.goal) >= pass);
            in_avoid || still_blocker
        })
        .map(|b| collision::nav::BlockerDisk {
            centre: soles(b.at),
            radius: avoid_r + b.space,
            body_space: b.space,
        })
        .collect()
}

#[cfg_attr(not(feature = "probes"), allow(dead_code))]
#[allow(clippy::too_many_arguments)]
pub fn kotor_step(
    level: &Level,
    player: &MotionState,
    route: &mut Walker,
    speed_mps: f32,
    msec: u32,
    run: bool,
    space: f32,
    bodies: &[Met],
    ways: &dyn Ways,
) -> Option<Stepped> {
    kotor_step_at_with_rules(
        level,
        player,
        route,
        speed_mps,
        msec,
        run,
        space,
        bodies,
        ways,
        KotorStepCtx::default(),
        &rules::DEFAULTS,
    )
}

#[cfg_attr(not(feature = "probes"), allow(dead_code))]
#[allow(clippy::too_many_arguments)]
pub fn kotor_step_at(
    level: &Level,
    player: &MotionState,
    route: &mut Walker,
    speed_mps: f32,
    msec: u32,
    run: bool,
    space: f32,
    bodies: &[Met],
    ways: &dyn Ways,
    ctx: KotorStepCtx,
) -> Option<Stepped> {
    kotor_step_at_with_rules(
        level,
        player,
        route,
        speed_mps,
        msec,
        run,
        space,
        bodies,
        ways,
        ctx,
        &rules::DEFAULTS,
    )
}

/// [`kotor_step_at`] reading a live [`rules::RuleBook`].
#[allow(clippy::too_many_arguments)]
pub fn kotor_step_at_with_rules(
    level: &Level,
    player: &MotionState,
    route: &mut Walker,
    speed_mps: f32,
    msec: u32,
    run: bool,
    space: f32,
    bodies: &[Met],
    ways: &dyn Ways,
    ctx: KotorStepCtx,
    book: &rules::RuleBook,
) -> Option<Stepped> {
    let pass = pass_units(book);
    let headway_mm = (f64::from(book.walking.route.headway * UNIT) * 1000.0).round() as u32;
    let pass_mm = (f64::from(pass * UNIT) * 1000.0).round() as u32;
    let floor_below = book.walking.searches.floor_below_m;
    let floor_above = book.walking.searches.floor_above_m;
    let lift = book.walking.walker.lift;
    let at = player.origin;
    if route.is_crossing_link() {
        return None;
    }
    let nav = level.nav()?;
    let link_ctx = LinkStepCtx {
        caps: ways.link_caps(),
        link_ok: &|land| ways.link_ok(land),
        ground_nav: ways.ground_nav(),
        effective_run_mps: ways.effective_run_mps(),
    };
    nav.locate_profile(
        soles(at),
        floor_below,
        floor_above,
        collision::nav::NavProfile::Walkmesh,
    )?;
    let stand = |bumped: Option<SimId>, door: Option<u32>, pass_through: bool| Stepped {
        origin: at,
        velocity: [0.0; 3],
        yaw: player.view[1],
        legs: Anim::BOTH_STAND1,
        bumped,
        door,
        pushed: None,
        slid: false,
        pass_through,
    };
    if route.arrived_beside {
        return Some(stand(None, None, false));
    }
    let arrive_beside_units = book.walking.walker.arrive_beside_m / UNIT;
    let goal_pt = route.goal;
    let occupies_goal =
        |met: &Met| math::flat_distance(met.at, goal_pt) < (space + met.space) / UNIT;
    let unpushable_on_goal = bodies
        .iter()
        .any(|met| met.push.is_none() && met.still && !met.walks && occupies_goal(met));
    let (has_goal_trigger, unentered_at) = trigger_goal_state(level, ways, at, route.goal);
    if has_goal_trigger
        && !unentered_at
        && unpushable_on_goal
        && math::flat_distance(at, route.goal) <= arrive_beside_units
    {
        route.arrived_beside = true;
        route.waypoint = None;
        route.next = None;
        route.stage = 0;
        return Some(stand(None, None, false));
    }
    if (ctx.allow_reroute || ctx.allow_stage2)
        && !route.rounding
        && let Some(wp) = route.waypoint
    {
        let cur_left = flat_distance_mm(at, wp).saturating_add(route.route_left_mm);
        if route.left_best_mm == u32::MAX {
            route.left_best_mm = cur_left;
            if route.progress_ms == 0 {
                route.progress_ms = ctx.now_ms;
            }
            if route.stage == 2 && route.stage2_start_mm == u32::MAX {
                route.stage2_start_mm = cur_left;
            }
        }
    }
    // Stage-2 stall escalation: after `pass_through_stall_ms` without route
    // progress, replan on the clean static walkmesh; if a static route exists,
    // enter non-hostile pass-through (`stage = 2`).
    if ctx.allow_stage2
        && route.stage < 2
        && route.progress_ms > 0
        && ctx.now_ms >= route.progress_ms + book.walking.escalation.pass_through_stall_ms
        && speed_mps > 0.0
    {
        let has_static = route.plan_avoid(
            level,
            at,
            (&|index| ways.door(index), ways.waits_at_shut()),
            &|face| ways.walls(face),
            false,
            collision::nav::NavProfile::Walkmesh,
            0,
            &[],
            &link_ctx,
            ctx.now_ms,
            book,
        );
        if has_static && let Some(wp) = route.waypoint {
            let cur_left = flat_distance_mm(at, wp).saturating_add(route.route_left_mm);
            route.left_best_mm = cur_left;
            route.stage2_start_mm = cur_left;
            route.progress_ms = ctx.now_ms;
            route.stage = 2;
        }
    }
    // Safety net for stage 1 / stage 2: while escalated (`stage > 0`), the
    // stage-0 stall counter is paused; if route progress stalls for the full
    // give-up budget (e.g. sliding along static geometry without getting
    // closer), give up so queued script actions behind this move can run.
    if route.stage > 0
        && route.progress_ms > 0
        && ctx.now_ms >= route.progress_ms + book.walking.route.stall_ms * u64::from(STUCK_STALLS)
        && speed_mps > 0.0
    {
        route.give_up();
        return Some(stand(None, None, false));
    }
    let arrived = route.arrived_with_rules(level, player, book);
    // No way found (`Walker::command_round` looks again after KOTOR's
    // pathfinding wait): it stands, its walk kept.
    if route.waypoint.is_none() && !arrived {
        return Some(stand(None, None, route.stage == 2));
    }
    let can_step_face =
        |index: u32| is_door(level, index) || passable(level, index, ways.door(index));
    let is_walled_face = |face: u32| ways.walls(face);
    let blend_units = book.walking.steering.corner_blend_m / UNIT;
    #[derive(Clone, Copy)]
    struct SteeredStep {
        raw_target: Vec3,
        origin: Vec3,
        far: f32,
        advance: f32,
        dir: [f32; 2],
        slid: bool,
    }
    // Doorway floor faces remain step-walkable so `near_doors` below meets the
    // closed door panel (`#501`), while `.wok` edges, `.pwk` placeables, and
    // `MadeWalls` clamp cleanly onto the walkmesh.
    let steer_step = |route: &Walker| -> Result<SteeredStep, bool> {
        let raw_target = match route.waypoint {
            Some(corner) if !arrived => corner,
            _ => route.goal,
        };
        let target = if !arrived
            && !route.rounding
            && raw_target != route.goal
            && math::flat_distance(at, raw_target) <= blend_units
            && let Some(next_corner) = route.next
        {
            let leg = [
                next_corner[0] - raw_target[0],
                next_corner[1] - raw_target[1],
            ];
            let leg_len = math::flat_length([leg[0], leg[1], 0.0]);
            if leg_len > f32::EPSILON {
                let pull = blend_units.min(REACHED * 0.9).min(leg_len * 0.5);
                let cand = [
                    raw_target[0] + leg[0] / leg_len * pull,
                    raw_target[1] + leg[1] / leg_len * pull,
                    next_corner[2],
                ];
                if let Some(cand_h) = nav.height_profile(
                    soles(cand),
                    floor_below,
                    floor_above,
                    collision::nav::NavProfile::Walkmesh,
                ) {
                    let cand_origin = [cand[0], cand[1], cand_h / UNIT + lift - motion::SOLE_Z];
                    if nav.keeps_to_through_profile(
                        soles(at),
                        soles(cand_origin),
                        &can_step_face,
                        &is_walled_face,
                        collision::nav::NavProfile::Walkmesh,
                    ) {
                        cand_origin
                    } else {
                        raw_target
                    }
                } else {
                    raw_target
                }
            } else {
                raw_target
            }
        } else {
            raw_target
        };
        let way = [target[0] - at[0], target[1] - at[1]];
        let far = math::flat_length([way[0], way[1], 0.0]);
        if route.stuck() || speed_mps <= 0.0 || far <= f32::EPSILON {
            return Err(true);
        }
        let dir = [way[0] / far, way[1] / far];
        let reach = speed_mps / UNIT * msec as f32 / 1000.0;
        let advance = reach.min(far);
        let (x, y) = (at[0] + dir[0] * advance, at[1] + dir[1] * advance);
        let (stepped_soles, slid) = nav
            .clamp_step_profile(
                soles(at),
                soles([x, y, at[2]]),
                (floor_below, floor_above),
                &can_step_face,
                &is_walled_face,
                collision::nav::NavProfile::Walkmesh,
            )
            .ok_or(false)?;
        let origin = [
            stepped_soles[0] / UNIT,
            stepped_soles[1] / UNIT,
            stepped_soles[2] / UNIT + lift - motion::SOLE_Z,
        ];
        Ok(SteeredStep {
            raw_target,
            origin,
            far,
            advance,
            dir,
            slid,
        })
    };
    let mut cur_step = match steer_step(route) {
        Ok(step) => step,
        Err(true) => return Some(stand(None, None, route.stage == 2)),
        Err(false) => return None,
    };
    let blocking_at = |route: &Walker, test_origin: Vec3| {
        bodies
            .iter()
            .filter(|met| {
                if route.stage == 2 && !met.hostile {
                    return false;
                }
                let passes_kotor = occupies_goal(met)
                    || (route.rounding && route.bumped.is_some_and(|(was, _)| was == met.who));
                let touch = (space + met.space) / UNIT;
                let near = math::flat_distance(test_origin, met.at);
                near < touch && near < math::flat_distance(at, met.at) && !passes_kotor
            })
            .min_by(|a, b| math::flat_distance(at, a.at).total_cmp(&math::flat_distance(at, b.at)))
    };
    let on_goal_at = |route: &Walker, test_origin: Vec3| {
        bodies.iter().find(|met| {
            if route.stage == 2
                && !met.hostile
                && (unentered_at
                    || !met.still
                    || met.walks
                    || math::flat_distance(at, route.goal) > arrive_beside_units)
            {
                return false;
            }
            let touch = (space + met.space) / UNIT;
            let near = math::flat_distance(test_origin, met.at);
            near < touch && near < math::flat_distance(at, met.at) && occupies_goal(met)
        })
    };
    let handle_bump = |route: &mut Walker, met: &Met| -> Option<Option<(SimId, Vec3)>> {
        let toward = route.heading();
        let pushed = met.push.and_then(|theirs| {
            let rest: Vec<Vec3> = bodies
                .iter()
                .filter(|other| other.who != met.who)
                .map(|other| other.at)
                .chain(std::iter::once(player.origin))
                .collect();
            pushed_aside_with_rules(
                level,
                player.origin,
                toward,
                met.at,
                space + theirs,
                &rest,
                book,
            )
        });
        if let Some(spot) = pushed {
            return Some(Some((met.who, spot)));
        }
        // Crowd re-entry: bumping another unpushable non-hostile body within
        // `reenter_ms` of leaving Stage 2 re-enters Stage 2 immediately.
        let non_goal_or_unentered = unentered_at || !occupies_goal(met);
        if ctx.allow_stage2
            && !met.hostile
            && non_goal_or_unentered
            && route.stage2_left_ms > 0
            && ctx.now_ms <= route.stage2_left_ms + book.walking.escalation.reenter_ms
        {
            let has_static = route.plan_avoid(
                level,
                at,
                (&|index| ways.door(index), ways.waits_at_shut()),
                &|face| ways.walls(face),
                false,
                collision::nav::NavProfile::Walkmesh,
                0,
                &[],
                &link_ctx,
                ctx.now_ms,
                book,
            );
            if has_static && let Some(wp) = route.waypoint {
                let cur_left = flat_distance_mm(at, wp).saturating_add(route.route_left_mm);
                route.left_best_mm = cur_left;
                route.stage2_start_mm = cur_left;
                route.stage = 2;
                return Some(None);
            }
        }
        let spot = [at[0], at[1]];
        let again = !met.walks
            && route.bumped.is_some_and(|(was, there)| {
                was == met.who
                    && math::flat_length([there[0] - spot[0], there[1] - spot[1], 0.0]) <= REACHED
            });
        route.bumps = route.bumps.saturating_add(1).min(STUCK_STALLS);
        route.bumped = Some((met.who, spot));
        let corner = route
            .waypoint
            .filter(|_| !route.rounding)
            .unwrap_or(route.goal);
        let side = (!again && route.bumps < STUCK_STALLS && !route.avoid.contains(&met.who))
            .then(|| beside_kotor(level, at, corner, space, met, bodies, ways, book))
            .flatten();
        if let Some(side) = side {
            route.round(side);
            return None;
        }
        if !ctx.allow_reroute {
            route.bumps = STUCK_STALLS;
            return None;
        }
        let added_new = if met.who != SimId(0) && !route.avoid.contains(&met.who) {
            route.avoid = [met.who, route.avoid[0]];
            true
        } else {
            false
        };
        let can_replan = (route.stage == 0 && route.replanned_ms == 0)
            || ctx.now_ms >= route.replanned_ms + book.walking.avoid.replan_gap_ms;
        let can_hold_for_stage2 = ctx.allow_stage2 && !met.hostile;
        if can_replan {
            if route.stage == 0 {
                route.stage = 1;
            }
            route.replanned_ms = ctx.now_ms;
            let blockers = build_blocker_disks(route, bodies, unentered_at, book);
            let has_route = route.plan_avoid(
                level,
                at,
                (&|index| ways.door(index), ways.waits_at_shut()),
                &|face| ways.walls(face),
                false,
                collision::nav::NavProfile::Walkmesh,
                book.walking.avoid.blocker_penalty_mm,
                &blockers,
                &link_ctx,
                ctx.now_ms,
                book,
            );
            match route.waypoint.filter(|_| has_route) {
                None => {
                    route.give_up();
                }
                Some(new_wp) => {
                    if added_new && route.reroutes < book.walking.avoid.reroute_limit {
                        route.reroutes += 1;
                        route.left_best_mm =
                            flat_distance_mm(at, new_wp).saturating_add(route.route_left_mm);
                    }
                    if !can_hold_for_stage2 {
                        let new_dir = [new_wp[0] - at[0], new_wp[1] - at[1]];
                        let to_met = [met.at[0] - at[0], met.at[1] - at[1]];
                        let heads_into_met = new_dir[0] * to_met[0] + new_dir[1] * to_met[1] > 0.0;
                        if heads_into_met && (again || route.bumps >= STUCK_STALLS) {
                            route.stop_on_bump();
                        }
                    }
                }
            }
        } else if route.stage == 0 && can_hold_for_stage2 {
            route.stage = 1;
        } else if !can_hold_for_stage2 && (again || route.bumps >= STUCK_STALLS) {
            route.stop_on_bump();
        }
        None
    };
    let mut step_bumped: Option<SimId> = None;
    let try_deflect = |route: &Walker| -> Option<SteeredStep> {
        if route.stuck() || route.waypoint.is_none() {
            return None;
        }
        let next_step = steer_step(route).ok()?;
        let origin2 = next_step.origin;
        if math::flat_distance(at, origin2) > 1e-4
            && blocking_at(route, origin2).is_none()
            && on_goal_at(route, origin2).is_none()
        {
            Some(next_step)
        } else {
            None
        }
    };
    let pushed = match blocking_at(route, cur_step.origin) {
        Some(met) => match handle_bump(route, met) {
            Some(pushed) => pushed,
            None => match try_deflect(route) {
                Some(next_step) => {
                    cur_step = next_step;
                    step_bumped = Some(met.who);
                    None
                }
                None => return Some(stand(Some(met.who), None, route.stage == 2)),
            },
        },
        None => match on_goal_at(route, cur_step.origin) {
            Some(met)
                if !unentered_at
                    && met.still
                    && !met.walks
                    && met.push.is_none()
                    && math::flat_distance(at, route.goal) <= arrive_beside_units =>
            {
                route.arrived_beside = true;
                route.waypoint = None;
                route.next = None;
                route.stage = 0;
                return Some(stand(None, None, false));
            }
            Some(met) => match handle_bump(route, met) {
                Some(pushed) => pushed,
                None => match try_deflect(route) {
                    Some(next_step) => {
                        cur_step = next_step;
                        step_bumped = Some(met.who);
                        None
                    }
                    None => {
                        if !unentered_at
                            && met.still
                            && !met.walks
                            && math::flat_distance(at, route.goal) <= arrive_beside_units
                        {
                            route.arrived_beside = true;
                            route.waypoint = None;
                            route.next = None;
                            route.stage = 0;
                            return Some(stand(None, None, false));
                        }
                        return Some(stand(Some(met.who), None, route.stage == 2));
                    }
                },
            },
            None => None,
        },
    };
    let SteeredStep {
        raw_target,
        origin,
        far,
        advance,
        dir,
        slid,
    } = cur_step;
    // A door shut across the step: a closed door whose closed shape the body
    // touches at the step's end and did not touch at its start. KOTOR's
    // walker meets a door only through the door's own walkmesh
    // (`CSWSCreature::WalkUpdateLocationTestDistance`). The floor faces
    // under its doorway stay walkable, and a walk may end on them short of
    // the panel (Tatooine's docking bay clerk, #501).
    let touches = |p: Vec3, index: u32| near_door(level, index, p, player.maxs_z, 0.0);
    // The doors come lowest first, so the door found is the one that a
    // search of every door of the level, in order, finds.
    let at_origin = crate::world::near_doors(level, origin, player.maxs_z);
    let shut = (at_origin.iter().copied())
        .find(|&index| ways.door(index).state == 0 && !touches(at, index));
    if let Some(door) = shut {
        if !passable(level, door, ways.door(door)) {
            if ways.waits_at_shut() {
                route.stalls = 0;
                if route.progress_ms > 0 {
                    route.progress_ms = ctx.now_ms;
                }
            } else {
                route.give_up();
            }
        } else if route.progress_ms > 0 {
            // Waiting for an openable door to finish opening does not count
            // toward Stage-2 body pass-through.
            route.progress_ms = ctx.now_ms;
        }
        return Some(stand(None, shut, false));
    }
    let in_stage2 = route.stage == 2;
    let entered_occupied_trigger = has_goal_trigger
        && unpushable_on_goal
        && math::flat_distance(origin, route.goal) <= arrive_beside_units
        && !trigger_goal_state(level, ways, origin, route.goal).1;
    if entered_occupied_trigger {
        route.arrived_beside = true;
        route.waypoint = None;
        route.next = None;
        route.stage = 0;
    }
    let arrived = entered_occupied_trigger || (!slid && advance >= far && raw_target == route.goal);
    if arrived {
        route.stage = 0;
    }
    if (ctx.allow_reroute || ctx.allow_stage2)
        && !route.rounding
        && let Some(wp) = route.waypoint
    {
        let left_mm = flat_distance_mm(origin, wp).saturating_add(route.route_left_mm);
        if route.left_best_mm == u32::MAX {
            route.left_best_mm = left_mm;
            if route.progress_ms == 0 {
                route.progress_ms = ctx.now_ms;
            }
            if route.stage == 2 && route.stage2_start_mm == u32::MAX {
                route.stage2_start_mm = left_mm;
            }
        } else if left_mm.saturating_add(headway_mm) <= route.left_best_mm {
            route.left_best_mm = left_mm;
            route.progress_ms = ctx.now_ms;
        }
    }
    if !entered_occupied_trigger && route.turns_at(level, origin, book) {
        if !route.rounding {
            route.stalls = 0;
        }
        let blockers = if route.stage == 1 && ctx.allow_reroute {
            build_blocker_disks(route, bodies, unentered_at, book)
        } else {
            Vec::new()
        };
        let penalty = if blockers.is_empty() {
            0
        } else {
            book.walking.avoid.blocker_penalty_mm
        };
        let _ = route.plan_avoid(
            level,
            origin,
            (&|index| ways.door(index), ways.waits_at_shut()),
            &|face| ways.walls(face),
            false,
            collision::nav::NavProfile::Walkmesh,
            penalty,
            &blockers,
            &link_ctx,
            ctx.now_ms,
            book,
        );
    }
    if route.stage == 2 {
        let overlaps_any = bodies
            .iter()
            .any(|met| math::flat_distance(origin, met.at) < (space + met.space) / UNIT);
        if !overlaps_any && route.left_best_mm.saturating_add(pass_mm) <= route.stage2_start_mm {
            route.stage = 0;
            route.bumps = 0;
            route.bumped = None;
            route.stalls = 0;
            route.stage2_left_ms = ctx.now_ms;
            route.since_ms = ctx.now_ms;
            route.best = f32::MAX;
        }
    }
    let seconds = msec as f32 / 1000.0;
    let moved_xy = [origin[0] - at[0], origin[1] - at[1]];
    let yaw = if slid && math::flat_length([moved_xy[0], moved_xy[1], 0.0]) > 1e-3 {
        math::atan2_deg(moved_xy[1], moved_xy[0])
    } else {
        math::atan2_deg(dir[1], dir[0])
    };
    Some(Stepped {
        origin,
        velocity: if arrived {
            [0.0; 3]
        } else {
            math::scale(math::sub(origin, at), 1.0 / seconds)
        },
        yaw,
        legs: match (arrived, run) {
            (true, _) => Anim::BOTH_STAND1,
            (false, true) => Anim::BOTH_RUN1,
            (false, false) => Anim::BOTH_WALK1,
        },
        bumped: step_bumped,
        door: None,
        pushed,
        slid,
        pass_through: in_stage2,
    })
}

/// Steps an idle bystander smoothly toward its yield spot `to` (origin, units)
/// at `speed_mps` over `msec`, clamped to [`collision::nav::NavProfile::Walkmesh`]
/// and preserving its facing (`player.view[1]`) so conversation listeners do
/// not spin away from speakers. Returns `(stepped, done)`.
#[cfg_attr(not(feature = "probes"), allow(dead_code))]
pub fn yield_step_walkmesh(
    level: &Level,
    player: &MotionState,
    to: Vec3,
    speed_mps: f32,
    msec: u32,
    ways: &dyn Ways,
) -> (Stepped, bool) {
    yield_step_walkmesh_with_rules(level, player, to, speed_mps, msec, ways, &rules::DEFAULTS)
}

/// [`yield_step_walkmesh`] reading a live [`rules::RuleBook`].
pub fn yield_step_walkmesh_with_rules(
    level: &Level,
    player: &MotionState,
    to: Vec3,
    speed_mps: f32,
    msec: u32,
    ways: &dyn Ways,
    book: &rules::RuleBook,
) -> (Stepped, bool) {
    let at = player.origin;
    let way = [to[0] - at[0], to[1] - at[1]];
    let far = math::flat_length([way[0], way[1], 0.0]);
    let stand = Stepped {
        origin: at,
        velocity: [0.0; 3],
        yaw: player.view[1],
        legs: Anim::BOTH_STAND1,
        bumped: None,
        door: None,
        pushed: None,
        slid: false,
        pass_through: false,
    };
    if far <= 1e-3 || speed_mps <= 0.0 || msec == 0 {
        return (stand, true);
    }
    let dir = [way[0] / far, way[1] / far];
    let reach = speed_mps / UNIT * msec as f32 / 1000.0;
    let advance = reach.min(far);
    let next_xy = [at[0] + dir[0] * advance, at[1] + dir[1] * advance, to[2]];
    let (origin, slid) = match level.nav() {
        Some(nav) => match nav.clamp_step_profile(
            soles(at),
            soles([next_xy[0], next_xy[1], at[2]]),
            (
                book.walking.searches.floor_below_m,
                book.walking.searches.floor_above_m,
            ),
            &|index| is_door(level, index) || passable(level, index, ways.door(index)),
            &|face| ways.walls(face),
            collision::nav::NavProfile::Walkmesh,
        ) {
            Some((stepped_soles, slid)) => (
                [
                    stepped_soles[0] / UNIT,
                    stepped_soles[1] / UNIT,
                    stepped_soles[2] / UNIT + book.walking.walker.lift - motion::SOLE_Z,
                ],
                slid,
            ),
            None => return (stand, true),
        },
        None => (next_xy, false),
    };
    let moved = math::flat_distance(at, origin);
    let done = advance >= far || moved <= 1e-4;
    let seconds = msec as f32 / 1000.0;
    (
        Stepped {
            origin,
            velocity: if done {
                [0.0; 3]
            } else {
                math::scale(math::sub(origin, at), 1.0 / seconds)
            },
            yaw: player.view[1],
            legs: if done {
                Anim::BOTH_STAND1
            } else {
                Anim::BOTH_WALK1
            },
            bumped: None,
            door: None,
            pushed: None,
            slid,
            pass_through: false,
        },
        done,
    )
}

/// The objects as `state` says them for a mover that opens no door (a
/// party member while the world is held): a closed door shut to it, as
/// locked (`passable`), so its route goes round, or nowhere.
pub fn opening_none(state: ObjectState) -> ObjectState {
    if state.state == 0 {
        ObjectState {
            lock: crate::snapshot::lock::LOCKED,
            ..state
        }
    } else {
        state
    }
}

/// A body's walk and run rates (m/s) on KOTOR's walker: a player's the
/// table's `PLAYER` row (it has no template), its walk its appearance's
/// `driveanimwalk` (`drive_walk`, where known) as KOTOR walks the body its
/// player drives, a creature's its own row (`module::Body`); one read as
/// nothing (a row the table lacks) that is not `NOMOVE` the `DEFAULT`
/// row's, as no creature is left frozen by missing data. `None` where none
/// is known: the body steps through move_body.
pub fn rates(
    body: Option<&crate::module::Body>,
    player: bool,
    drive_walk: Option<f32>,
    table: MoveRates,
) -> Option<(f32, f32)> {
    match body {
        _ if player => table
            .player
            .map(|(walk, run)| (drive_walk.unwrap_or(walk), run)),
        Some(body) if body.walk_mps > 0.0 || body.run_mps > 0.0 || body.immobile() => {
            Some((body.walk_mps, body.run_mps))
        }
        _ => table.default,
    }
}

/// KOTOR's speed (m/s) for `rates` (`rates`) at `multiplier`, the body's
/// speed as its effects and powers set it (clamped, `rules::walking::pace`),
/// running or walking: too slow a walk is none, a run has a floor. An
/// immobile body (both rates none) moves not at all [verify: the exe marks
/// rate 1 apart, and what a walk of one does was not read].
pub fn kotor_speed(rates: (f32, f32), multiplier: f32, running: bool) -> f32 {
    kotor_speed_with_rules(rates, multiplier, running, &rules::DEFAULTS)
}

/// [`kotor_speed`] reading a live [`rules::RuleBook`].
pub fn kotor_speed_with_rules(
    (walk, run): (f32, f32),
    multiplier: f32,
    running: bool,
    book: &rules::RuleBook,
) -> f32 {
    let p = &book.walking.pace;
    let multiplier = multiplier.clamp(p.least_multiplier, p.most_multiplier);
    match (walk, run) {
        (0.0, 0.0) => 0.0,
        _ if running => (run * multiplier).max(p.least_run),
        _ => Some(walk * multiplier)
            .filter(|walk| *walk >= p.least_walk)
            .unwrap_or(0.0),
    }
}

/// How long (ms) a body leaving a fight takes to slow from JA's pace to
/// KOTOR's (`paced`).
pub const PACE_EASE_MS: u64 = rules::walking::pace::EASE_MS;

/// The base speed (units/s) the step of the body standing as `ps` moves
/// at so move_body's speed for `command`'s keys (base speed times the longest
/// key over 127) is KOTOR's pace (`speed_mps`, `kotor_speed`), or `keep`
/// (0 to 1) of the way from it back to JA's for those keys (a body easing
/// out of a fight). Faster than JA's run where KOTOR's is; the keys and
/// their way are kept.
pub fn paced(command: &Command, ps: &MotionState, speed_mps: f32, keep: f32) -> f32 {
    let longest = command
        .forward
        .unsigned_abs()
        .max(command.right.unsigned_abs());
    if longest == 0 {
        return ps.run_speed;
    }
    let asked = ps.run_speed * f32::from(longest) / 127.0;
    let speed = speed_mps / UNIT;
    let allowed = speed + (asked - speed) * keep.clamp(0.0, 1.0);
    allowed * 127.0 / f32::from(longest)
}

/// How much of JA's pace a body that left its fight `since_ms` ago keeps
/// (`paced`): all of it at once, none `PACE_EASE_MS` after, falling evenly.
pub fn pace_kept(since_ms: u64) -> f32 {
    pace_kept_with_rules(since_ms, &rules::DEFAULTS)
}

/// [`pace_kept`] reading a live [`rules::RuleBook`].
pub fn pace_kept_with_rules(since_ms: u64, book: &rules::RuleBook) -> f32 {
    let ease = book.walking.pace.ease_ms;
    1.0 - since_ms.min(ease) as f32 / ease as f32
}

impl Walker {
    pub(crate) const BLANK: Walker = Walker {
        goal: [0.0; 3],
        waypoint: None,
        next: None,
        best: 0.0,
        since_ms: 0,
        stalls: 0,
        aside_until_ms: 0,
        rounding: false,
        bumps: 0,
        bumped: None,
        arrived_beside: false,
        avoid: [SimId(0); 2],
        left_best_mm: u32::MAX,
        progress_ms: 0,
        route_left_mm: 0,
        stage2_start_mm: 0,
        reroutes: 0,
        stage: 0,
        replanned_ms: 0,
        stage2_left_ms: 0,
        link: None,
    };

    pub(crate) fn encode(&self, out: &mut Writer) {
        for value in self.goal {
            out.f32(value);
        }
        write_fixed(out, self.waypoint.as_ref(), &[0.0; 3], |p, out| {
            for value in p {
                out.f32(*value);
            }
        });
        out.f32(self.best);
        out.u64(self.since_ms);
        // Whether it is rounding a body in the stalls' top bit.
        out.u8(self.stalls.min(127) | u8::from(self.rounding) << 7);
        out.u64(self.aside_until_ms);
        // Whether it arrived beside an occupied mark in the bumps' top bit.
        out.u8(self.bumps.min(127) | u8::from(self.arrived_beside) << 7);
        write_fixed(
            out,
            self.bumped.as_ref(),
            &(SimId(0), [0.0; 2]),
            |(who, at), out| {
                out.u32(who.0);
                out.f32(at[0]);
                out.f32(at[1]);
            },
        );
        out.u32(self.avoid[0].0);
        out.u32(self.avoid[1].0);
        out.u32(self.left_best_mm);
        out.u64(self.progress_ms);
        out.u32(self.route_left_mm);
        out.u32(self.stage2_start_mm);
        out.u8(self.reroutes);
        out.u8(self.stage);
        out.u64(self.replanned_ms);
        out.u64(self.stage2_left_ms);
        write_fixed(out, self.next.as_ref(), &[0.0; 3], |p, out| {
            for value in p {
                out.f32(*value);
            }
        });
    }

    pub(crate) fn decode(input: &mut Reader) -> Result<Walker, DecodeError> {
        let goal = [input.f32()?, input.f32()?, input.f32()?];
        let waypoint = read_fixed(
            input,
            &[0.0; 3],
            |input| Ok([input.f32()?, input.f32()?, input.f32()?]),
            "waypoint flag",
        )?;
        let (best, since_ms, stalls) = (input.f32()?, input.u64()?, input.u8()?);
        let aside_until_ms = input.u64()?;
        let bumps = input.u8()?;
        let bumped = read_fixed(
            input,
            &(SimId(0), [0.0; 2]),
            |input| Ok((SimId(input.u32()?), [input.f32()?, input.f32()?])),
            "bumped flag",
        )?;
        let (
            avoid,
            left_best_mm,
            progress_ms,
            route_left_mm,
            stage2_start_mm,
            reroutes,
            stage,
            replanned_ms,
            stage2_left_ms,
        ) = if input.since(crate::since::snapshot::SCRIPTED_NAVIGATION_OVERHAUL) {
            let avoid = [SimId(input.u32()?), SimId(input.u32()?)];
            let left_best_mm = input.u32()?;
            let progress_ms = input.u64()?;
            let route_left_mm = input.u32()?;
            let stage2_start_mm = input.u32()?;
            let reroutes = input.u8()?;
            let at = input.at();
            let stage = input.u8()?;
            if stage > 2 {
                return Err(input.invalid("walker stage", at));
            }
            let replanned_ms = input.u64()?;
            let stage2_left_ms = input.u64()?;
            (
                avoid,
                left_best_mm,
                progress_ms,
                route_left_mm,
                stage2_start_mm,
                reroutes,
                stage,
                replanned_ms,
                stage2_left_ms,
            )
        } else {
            ([SimId(0); 2], u32::MAX, 0, 0, 0, 0, 0, 0, 0)
        };
        let next = if input.since(crate::since::snapshot::SCRIPTED_NAVIGATION_OVERHAUL) {
            read_fixed(
                input,
                &[0.0; 3],
                |input| Ok([input.f32()?, input.f32()?, input.f32()?]),
                "next corner flag",
            )?
        } else {
            None
        };
        Ok(Walker {
            goal,
            waypoint,
            next,
            best,
            since_ms,
            stalls: stalls & 127,
            aside_until_ms,
            rounding: stalls & 128 != 0,
            bumps: bumps & 127,
            bumped,
            arrived_beside: bumps & 128 != 0,
            avoid,
            left_best_mm,
            progress_ms,
            route_left_mm,
            stage2_start_mm,
            reroutes,
            stage,
            replanned_ms,
            stage2_left_ms,
            link: None,
        })
    }
}

/// Internal context bundling link planning and crossing parameters for
/// [`Walker::command_round_avoid`] and [`Walker::plan_avoid`].
/// Outcome of one step of [`Walker::step_link_state`].
enum LinkStep {
    KeepWalking,
    Steer(Command),
    Landed,
    Aborted,
}

struct LinkStepCtx<'a> {
    caps: collision::nav::LinkCaps,
    link_ok: &'a dyn Fn(Vec3) -> bool,
    ground_nav: bool,
    effective_run_mps: f32,
}

impl LinkStepCtx<'static> {
    const NONE: Self = Self {
        caps: collision::nav::LinkCaps::NONE,
        link_ok: &|_| true,
        ground_nav: false,
        effective_run_mps: collision::jumps::KOTOR_RUN_SPEED_MPS,
    };
}
