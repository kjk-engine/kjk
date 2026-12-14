//! Navigation walker state carried on [`crate::combat::ai::Mind`].

use collision::UNIT;
use sim_core::SimId;

use crate::combat::ai;
use crate::input::Command;
use crate::math::{self, Vec3};
use crate::motion::{self, MotionState};

/// A character this close to a corner (units, seen from above) has reached it;
/// so has one this close to the way on from it.
pub const REACHED: f32 = rules::walking::route::REACHED;

/// Hard cap on active navigation link crossings persisted in snapshots.
pub const MAX_LINK_CROSSINGS: usize = 128;

/// How many stalled walks or bumps make a walker give up.
pub const STUCK_STALLS: u8 = rules::scripts::moves::STUCK_STALLS;

/// Whether `at` (actor origin, units) stands on the same floor height as `spot`
/// (origin, units), within the rule book's `floor_above_m` / `floor_below_m`
/// vertical search window.
#[inline]
pub fn on_floor_of(at: Vec3, spot: Vec3, book: &rules::RuleBook) -> bool {
    let over = (at[2] - spot[2]) * UNIT;
    let searches = &book.walking.searches;
    (-searches.floor_above_m..=searches.floor_below_m).contains(&over)
}

/// Converts a navigation-mesh floor point (metres) to a standing actor origin
/// (units).
#[inline]
pub fn floor_to_origin(floor_m: Vec3) -> Vec3 {
    let [x, y, z] = math::scale(floor_m, 1.0 / UNIT);
    [x, y, z - motion::SOLE_Z]
}

/// The command that runs `player` at `corner`, looking level at it.
#[inline]
pub fn toward(player: &MotionState, corner: Vec3) -> Command {
    let (_, yaw) = crate::muzzle::aim(player.origin, corner);
    Command {
        forward: 127,
        ..ai::looking(player, 0.0, yaw)
    }
}

/// The keys (forward, right) that move a character looking along `yaw`
/// (degrees) toward `dir` (flat), each the share of a full key the way has
/// along it (`G_UcmdMoveForDir`).
#[inline]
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
#[inline]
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

/// Phase of an active off-mesh navigation link crossing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkPhase {
    Approach,
    AlignAndRunUp,
    InTransit,
}

impl LinkPhase {
    pub fn from_u8(raw: u8) -> Option<Self> {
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
    pub leave: Vec3,
    pub land: Vec3,
    pub phase_since_ms: u64,
    pub arc_start: Vec3,
    pub arc_duration_ms: u32,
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

    pub fn encode(&self, out: &mut sim_core::wire::Writer) {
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

    pub fn decode(
        input: &mut sim_core::wire::ByteReader<'_>,
    ) -> Result<Self, sim_core::wire::DecodeError> {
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

    pub fn encode_list(list: &[(SimId, Self)], out: &mut sim_core::wire::Writer) {
        let count = list.len().min(MAX_LINK_CROSSINGS);
        out.u16(count as u16);
        for (actor, crossing) in &list[..count] {
            out.u32(actor.0);
            crossing.encode(out);
        }
    }

    pub fn decode_list(
        input: &mut sim_core::wire::ByteReader<'_>,
    ) -> Result<Vec<(SimId, Self)>, sim_core::wire::DecodeError> {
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

/// Fixed-size walker state kept on [`crate::combat::ai::Mind`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Walker {
    pub goal: Vec3,
    pub waypoint: Option<Vec3>,
    pub next: Option<Vec3>,
    pub best: f32,
    pub since_ms: u64,
    pub stalls: u8,
    pub aside_until_ms: u64,
    pub rounding: bool,
    pub bumps: u8,
    pub bumped: Option<(SimId, [f32; 2])>,
    pub arrived_beside: bool,
    pub avoid: [SimId; 2],
    pub left_best_mm: u32,
    pub progress_ms: u64,
    pub route_left_mm: u32,
    pub stage2_start_mm: u32,
    pub reroutes: u8,
    pub stage: u8,
    pub replanned_ms: u64,
    pub stage2_left_ms: u64,
    pub link: Option<LinkCrossing>,
}

impl Walker {
    pub const BLANK: Walker = Walker {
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
    #[inline]
    pub fn arrived(&self, player: &MotionState) -> bool {
        math::flat_distance(self.goal, player.origin)
            <= rules::DEFAULTS.walking.route.arrived * REACHED
    }

    /// Whether the walker is actively crossing a link past `Approach`.
    #[inline]
    pub fn is_crossing_link(&self) -> bool {
        self.link
            .is_some_and(|crossing| crossing.phase != LinkPhase::Approach)
    }

    /// Whether the walker is currently in [`LinkPhase::InTransit`].
    #[inline]
    pub fn in_link_transit(&self) -> bool {
        self.link
            .is_some_and(|crossing| crossing.phase == LinkPhase::InTransit)
    }

    /// Whether the walker is past `Approach` on a jump link.
    #[inline]
    pub fn crossing_jump_link(&self) -> bool {
        self.link.is_some_and(|crossing| {
            crossing.phase != LinkPhase::Approach && crossing.kind == collision::nav::LinkKind::Jump
        })
    }

    /// Unconditionally resets walker escalation and stall tracking.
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

    /// Aborts an active link crossing, resets escalation, increments `stalls`,
    /// and clears the waypoint.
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

    /// Whether the walk can come no nearer its goal.
    #[inline]
    pub fn stuck(&self) -> bool {
        self.stage == 0 && (self.stalls >= STUCK_STALLS || self.bumps >= STUCK_STALLS)
    }

    /// Whether KOTOR's walker gave up specifically on bumping into a body in
    /// the way.
    #[inline]
    pub fn bumped_stuck(&self) -> bool {
        self.stage == 0
            && self.bumps >= STUCK_STALLS
            && self.bumped.is_some()
            && self.stalls < STUCK_STALLS
    }

    /// A new move on the walk: its bumps counted afresh.
    pub fn count_bumps_afresh(&mut self) {
        self.bumps = 0;
        self.bumped = None;
        self.arrived_beside = false;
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
}
