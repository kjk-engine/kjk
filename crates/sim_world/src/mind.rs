//! Real-time combat AI pacing contract between `sim::world::minds` and
//! `combat_action::mind`.

use sim_core::SimId;

use crate::combat::ai::Mind;
use crate::combat::fighter::Fighter;
use crate::combat::missiles::Missile;
use crate::combat::pace::{Arms, Pace, Tier};
#[cfg(feature = "probes")]
use crate::combat::pace::{Dice, Keys, Reaction, Sight, Way};
use crate::combat::sheet::Blaster;
use crate::input::Command;
use crate::math::Vec3;
use crate::motion::MotionState;
use crate::saber::{Move, Style};

/// What a creature does this step about a target standing off the walkable floor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PerchPlan {
    /// The target is reachable on the floor.
    Floor,
    /// The creature strikes upward from the floor beside the perch.
    Strike(Option<Vec3>),
    /// The creature runs up and jumps onto the perch from the spot.
    Jump(Vec3),
    /// The creature moves to the spot and pushes the target off.
    Push(Vec3),
    /// The creature stands on the perch beside the target and fights there.
    Atop,
    /// The creature hides from the target.
    Hide,
}

impl PerchPlan {
    /// Returns true when the target is out of reach and Force powers are not delayed.
    #[inline]
    pub fn out_of_reach(self) -> bool {
        matches!(
            self,
            PerchPlan::Jump(_) | PerchPlan::Push(_) | PerchPlan::Hide
        )
    }

    /// Returns the floor spot a fighter stands at to strike upward, when any.
    #[inline]
    pub fn stand_at(self) -> Option<Vec3> {
        match self {
            PerchPlan::Strike(spot) => spot,
            _ => None,
        }
    }
}

/// Snapshot of a target read by [`ActionMind`] pacing steps.
#[derive(Debug, Clone, Copy)]
pub struct TargetView<'a> {
    pub id: SimId,
    pub ps: &'a MotionState,
    pub chest: Vec3,
    pub arms: Arms,
    pub target: Option<SimId>,
    pub hit_by: Option<(SimId, u64)>,
    pub stunned: bool,
    pub floored: bool,
    pub swinging: bool,
    pub special: bool,
    pub reeling: bool,
    pub swing_bounced: bool,
    pub blocking: bool,
    pub tired: bool,
    pub shot_at: u64,
}

/// Snapshot of a blade or gunner fighter read by [`ActionMind`] pacing steps.
#[derive(Debug, Clone, Copy)]
pub struct OwnMind {
    pub id: SimId,
    pub saber_move: Move,
    pub busy: bool,
    pub pain_until: u64,
    /// Its vitality points, and the share of the most it can have (0 to 1).
    pub health: f32,
    pub health_share: f32,
    pub ally: bool,
    pub duel: bool,
    pub points: i32,
    pub tier: Tier,
    pub kata_cost: Option<i32>,
    pub knows_push: bool,
    pub can_jump: bool,
    pub has_force: bool,
    pub gunner: bool,
    pub aware: bool,
    pub push_reach: Option<f32>,
    pub locked: bool,
    pub ducked: bool,
    pub ready: bool,
    pub free: bool,
    pub kicking: bool,
    pub style: Option<Style>,
    pub lunge_cost: i32,
    pub swinging: bool,
    pub others_charge: bool,
    pub deflects: bool,
    pub veteran: bool,
    pub restrained: bool,
    pub older: i32,
    pub pool: u16,
    pub side_cost: i32,
    pub running: bool,
    pub rolling: bool,
    pub drawn: bool,
}

/// Gunner weapon and context read by [`ActionMind::shoot`].
#[derive(Debug, Clone, Copy)]
pub struct GunSpec {
    /// Weapon reach in JA units.
    pub reach: f32,
    pub blaster: Blaster,
    /// True when wielding a pistol in each hand.
    pub pair: bool,
    pub ally: bool,
    /// True during a scene, where the gunner stands its ground.
    pub still: bool,
}

/// Level navigation, visibility, and walk callbacks supplied by `sim::world::minds`
/// to [`ActionMind`].
pub trait MindNav {
    fn has_links(&self) -> bool;
    fn sees(&self, from: Vec3, to: Vec3) -> bool;
    fn sees_static(&self, from: Vec3, to: Vec3) -> bool;
    fn shot_trace_clear(&self, muzzle: Vec3, end: Vec3, half_m: f32) -> bool;
    fn on_mesh(&self, at: Vec3) -> bool;
    fn below_perch(&self, from: Vec3, target: Vec3) -> Option<Vec3>;
    fn straight(&self, from: Vec3, goal: Vec3) -> bool;
    fn way_aloft(&self, ps: &MotionState, forward: i8, right: i8) -> bool;
    fn way_clear(&self, ps: &MotionState, forward: i8, right: i8) -> bool;
    fn walk_command(
        &self,
        mind: &mut Mind,
        goal: Vec3,
        replan: f32,
        ps: &MotionState,
        now: u64,
    ) -> Command;
    fn ring_allows(&self, origin: Vec3, target: Vec3, ahead: Vec3) -> bool;
    fn on_floor(&self, at: Vec3) -> Vec3;
    fn stands(&self, at: Vec3) -> bool;
    fn has_route(&self, from: Vec3, to: Vec3) -> bool;
}

/// Replan threshold for a walk toward a target or a perch floor spot.
#[inline]
pub fn replan_for(stand_at: Option<Vec3>, book: &::rules::RuleBook) -> f32 {
    if stand_at.is_some() {
        1.0
    } else {
        book.minds.tasks.replan
    }
}

/// Real-time combat AI pacing driver invoked from `sim::world::minds::think`.
pub trait ActionMind: Send + Sync {
    /// Updates charge marks and ends expired or retargeted charges.
    fn mark_charge(
        &self,
        fighter: &mut Fighter,
        me: SimId,
        now: u64,
        foe: Option<SimId>,
        book: &::rules::RuleBook,
    );

    /// Plans how a creature handles a target standing off the walkable floor.
    #[allow(clippy::too_many_arguments)]
    fn plan_perch(
        &self,
        mind: &mut Mind,
        me: SimId,
        ps: &MotionState,
        own: &OwnMind,
        target: &TargetView<'_>,
        blow_reach: Option<f32>,
        ranged_set: bool,
        now: u64,
        swaps: &mut Vec<SimId>,
        nav: &dyn MindNav,
        book: &::rules::RuleBook,
    ) -> PerchPlan;

    /// Produces a command for a creature jumping onto its target's perch.
    #[allow(clippy::too_many_arguments)]
    fn perch_jump(
        &self,
        mind: &mut Mind,
        ps: &MotionState,
        target: &TargetView<'_>,
        spot: Vec3,
        now: u64,
        msec: u32,
        nav: &dyn MindNav,
        book: &::rules::RuleBook,
    ) -> Command;

    /// Produces a command for a creature moving below a perch to Force Push its target off.
    #[allow(clippy::too_many_arguments)]
    fn perch_push(
        &self,
        mind: &mut Mind,
        ps: &MotionState,
        own: &OwnMind,
        target: &TargetView<'_>,
        spot: Vec3,
        now: u64,
        msec: u32,
        nav: &dyn MindNav,
        book: &::rules::RuleBook,
    ) -> Command;

    /// Produces a command for a creature hiding from an unreachable perched target.
    #[allow(clippy::too_many_arguments)]
    fn perch_hide(
        &self,
        mind: &mut Mind,
        ps: &MotionState,
        target: &TargetView<'_>,
        now: u64,
        msec: u32,
        nav: &dyn MindNav,
        book: &::rules::RuleBook,
    ) -> Command;

    /// Runs real-time gunner pacing (`troop`).
    #[allow(clippy::too_many_arguments)]
    fn shoot(
        &self,
        mind: &mut Mind,
        me: SimId,
        ps: &MotionState,
        target: &TargetView<'_>,
        gun: GunSpec,
        now: u64,
        msec: u32,
        others: &[Vec3],
        nav: &dyn MindNav,
        book: &::rules::RuleBook,
    ) -> Command;

    /// Runs real-time blade pacing (`pace`).
    #[allow(clippy::too_many_arguments)]
    fn fight(
        &self,
        mind: &mut Mind,
        me: SimId,
        ps: &MotionState,
        own: &OwnMind,
        target: &TargetView<'_>,
        aloft: PerchPlan,
        now: u64,
        msec: u32,
        missiles: &[Missile],
        nav: &dyn MindNav,
        book: &::rules::RuleBook,
    ) -> Command;

    /// Returns true when a target at `target_ps` is within blade reach of `ps`.
    fn within_reach(
        &self,
        ps: &MotionState,
        target_ps: &MotionState,
        book: &::rules::RuleBook,
    ) -> bool;

    /// Returns true when a spaced fighter may start a Force power at `now`.
    #[allow(clippy::too_many_arguments)]
    fn power_waited(
        &self,
        out_of_reach: bool,
        ps: &MotionState,
        own: &OwnMind,
        target_ps: Option<&MotionState>,
        now: u64,
        power_at: u64,
        book: &::rules::RuleBook,
    ) -> bool;

    /// Records the wait after a spaced fighter starts a Force power.
    fn start_power(
        &self,
        pace: &mut Pace,
        boss: bool,
        now: u64,
        me: SimId,
        book: &::rules::RuleBook,
    );

    /// Runs the post-decision Advanced-rules duelling stance and meditation step.
    #[allow(clippy::too_many_arguments)]
    fn fence(
        &self,
        fighter: &mut Fighter,
        ps: &MotionState,
        command: &mut Command,
        me: SimId,
        target: Option<&TargetView<'_>>,
        saber_foe: Option<f32>,
        cap: u8,
        now: u64,
        book: &::rules::RuleBook,
    );
}

/// Real-time action-combat AI probe helpers registered by `combat_action` when
/// compiled with its `probes` feature.
#[cfg(feature = "probes")]
pub trait ActionMindProbes: Send + Sync {
    /// Runs the first half of a `Pace` think for trace runners and probes.
    fn pace_decide(
        &self,
        pace: &mut Pace,
        sight: &Sight,
        now: u64,
        dice: &mut Dice,
        clear: &dyn Fn(i8, i8) -> bool,
        book: &::rules::RuleBook,
    ) -> (Way, Reaction);

    /// Runs the second half of a `Pace` think for trace runners and probes.
    #[allow(clippy::too_many_arguments)]
    fn pace_finish(
        &self,
        pace: &mut Pace,
        keys: Keys,
        sight: &Sight,
        reaction: Reaction,
        now: u64,
        dice: &mut Dice,
        clear: &dyn Fn(i8, i8) -> bool,
        turn: f32,
        from_foe: f32,
        book: &::rules::RuleBook,
    ) -> Keys;

    /// Returns true when a deflectable bolt from `shooter` is headed at `at`.
    fn bolt_headed_at(
        &self,
        missiles: &[Missile],
        shooter: SimId,
        now: u64,
        at: Vec3,
        book: &::rules::RuleBook,
    ) -> bool;

    /// Returns the swing chain limit for `tier` when `pressing` a tired target.
    fn chain_limit(&self, tier: Tier, pressing: bool, book: &::rules::RuleBook) -> u8;

    /// Returns true when a gunner at `(origin, eye_height)` has a clear eye and
    /// muzzle path to `chest`.
    #[allow(clippy::too_many_arguments)]
    fn shot_clear(
        &self,
        nav: &dyn MindNav,
        origin: Vec3,
        eye_height: f32,
        chest: Vec3,
        blaster: Blaster,
        pair: bool,
        book: &::rules::RuleBook,
    ) -> bool;

    /// Finds a repositioning combat spot for a gunner at `ps` against `target`.
    #[allow(clippy::too_many_arguments)]
    fn spot_for(
        &self,
        nav: &dyn MindNav,
        ps: &MotionState,
        target: &TargetView<'_>,
        clear: &dyn Fn(Vec3) -> bool,
        others: &[Vec3],
        book: &::rules::RuleBook,
    ) -> Option<Vec3>;
}
