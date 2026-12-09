//! Grounded KOTOR locomotion (`LocomotionMode::GroundNav`), deterministic
//! `ForceLeap` ballistic arcs, `ModNavGoals` steering helpers, and replicated
//! paired combat choreography exchanges (`CombatExchange`, PR 5.4).

use std::collections::BTreeMap;

use bevy_ecs::prelude::*;
use collision::{CollisionWorld, Contents, Extents, Shape, UNIT};
use sim_core::hooks::{
    ModCombatExchangeEntry, NO_ID, SimCmdForceLeap, SimCmdPlayCombatExchange, exchange_flags,
};

use super::{Fighting, Object, Player, PlayerSheet, Static};
use crate::combat::Fighter;
use crate::combat::effects::{self, Modifies};
use crate::combat::idle::Acting;
use crate::combat::mind;
use crate::combat::rounds::{self, Table as RoundsTable};
use crate::combat::sheet::{Delivery, Sheet};
use crate::input::{Command, buttons, holds};
use crate::math::{self, Vec3};
use crate::motion::{self, Anim, Ground, MotionState, motion_flags};
use crate::script::actions::Goal;
use crate::script::effects::blows;
use crate::snapshot::SimId;
use crate::walk;
use crate::wire::{DecodeError, Reader, Writer};

/// Fallback KOTOR `PLAYER` walk speed (m/s) when a level carries no
/// `creaturespeed.2da` table (box/arena proving grounds).
pub const DEFAULT_KOTOR_WALK_MPS: f32 = 1.75;

/// Fallback KOTOR `PLAYER` run speed (m/s) when a level carries no
/// `creaturespeed.2da` table (box/arena proving grounds).
pub const DEFAULT_KOTOR_RUN_MPS: f32 = 4.0;

/// Smooth yaw turn speed in `ground_nav` mode (degrees/s).
pub const GROUND_NAV_TURN_DEG_S: f32 = 540.0;

/// Minimum horizontal step considered actual motion (units).
const GROUND_NAV_MOVE_EPS: f32 = 1e-4;

/// Maximum `ForceLeap` reach (metres).
const FORCE_LEAP_MAX_RANGE_M: f32 = 30.0;

/// Minimum `ForceLeap` reach (metres).
const FORCE_LEAP_MIN_RANGE_M: f32 = 0.5;

/// Horizontal speed of a deterministic `ForceLeap` ballistic arc (m/s).
const FORCE_LEAP_SPEED_MPS: f32 = 16.0;

/// Bounds on `ForceLeap` ballistic arc duration (ms).
const FORCE_LEAP_MIN_MS: u32 = 240;
const FORCE_LEAP_MAX_MS: u32 = 850;

/// Ballistic arc apex height as a share of horizontal distance, clamped to
/// `[FORCE_LEAP_MIN_APEX_M, FORCE_LEAP_MAX_APEX_M]`.
const FORCE_LEAP_APEX_RATIO: f32 = 0.22;
const FORCE_LEAP_MIN_APEX_M: f32 = 1.2;
const FORCE_LEAP_MAX_APEX_M: f32 = 3.2;

/// Preferred melee landing standoff distance from target centre (m).
const FORCE_LEAP_STANDOFF_M: f32 = 1.4;

/// Duration (ms) and hit moment (ms) of the replicated `ForceLeap` landing
/// choreography exchange.
const FORCE_LEAP_EXCHANGE_MS: u16 = 1_500;
const FORCE_LEAP_HIT_MS: u16 = 300;

/// Hard cap on replicated active combat choreography exchanges carried in
/// [`crate::snapshot::Snapshot::combat_exchanges`].
pub const MAX_REPLICATED_EXCHANGES: usize = 64;

/// Bit flag on [`CombatExchange::flags`] indicating a deflected blaster bolt.
pub const EXCHANGE_FLAG_DEFLECTED: u16 = 1 << 3;

/// Semantic kind of a paired combat choreography exchange replicated to solo
/// and co-op views in [`crate::snapshot::Snapshot::combat_exchanges`] (PR 5.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum CombatExchangeKind {
    #[default]
    MeleeStrike = 0,
    SaberClash = 1,
    Flurry = 2,
    PowerAttack = 3,
    CriticalStrike = 4,
    Parry = 5,
    Dodge = 6,
    BlasterFire = 7,
    BlasterDeflect = 8,
    ForceCast = 9,
    GrenadeThrow = 10,
    ItemUse = 11,
    ForceLeap = 12,
    KnockdownStun = 13,
    HitReact = 14,
    Death = 15,
}

impl CombatExchangeKind {
    const ALL: [CombatExchangeKind; 16] = [
        Self::MeleeStrike,
        Self::SaberClash,
        Self::Flurry,
        Self::PowerAttack,
        Self::CriticalStrike,
        Self::Parry,
        Self::Dodge,
        Self::BlasterFire,
        Self::BlasterDeflect,
        Self::ForceCast,
        Self::GrenadeThrow,
        Self::ItemUse,
        Self::ForceLeap,
        Self::KnockdownStun,
        Self::HitReact,
        Self::Death,
    ];

    pub fn from_u8(raw: u8) -> Option<Self> {
        Self::ALL.get(usize::from(raw)).copied()
    }
}

/// Weapon grip style for Odyssey-native supermodel stance and paired exchange
/// animation selection (PR 5.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum WeaponGripStyle {
    Creature = 0,
    StunBaton = 1,
    SingleMelee = 2,
    DoubleBladed = 3,
    DualMelee = 4,
    SinglePistol = 5,
    DualPistol = 6,
    Rifle = 7,
    #[default]
    Unarmed = 8,
    HeavyWeapon = 9,
    SingleSaber = 10,
    DualSaber = 11,
    DoubleSaber = 12,
}

impl WeaponGripStyle {
    const ALL: [WeaponGripStyle; 13] = [
        Self::Creature,
        Self::StunBaton,
        Self::SingleMelee,
        Self::DoubleBladed,
        Self::DualMelee,
        Self::SinglePistol,
        Self::DualPistol,
        Self::Rifle,
        Self::Unarmed,
        Self::HeavyWeapon,
        Self::SingleSaber,
        Self::DualSaber,
        Self::DoubleSaber,
    ];

    pub fn from_u8(raw: u8) -> Option<Self> {
        Self::ALL.get(usize::from(raw)).copied()
    }

    /// Infers the actor's weapon grip style from its effective [`Sheet`] and
    /// whether it uses a non-humanoid creature model.
    pub fn from_sheet(sheet: &Sheet, creature_model: bool) -> Self {
        if creature_model {
            return Self::Creature;
        }
        let main = sheet.main_weapon();
        let off = sheet.weapons[1];
        let main_saber = matches!(main.delivery, Delivery::Saber(_));
        let off_saber = off.is_some_and(|w| matches!(w.delivery, Delivery::Saber(_)));
        let wield = sheet.wield_number();
        match wield {
            0 => Self::Creature,
            1 => Self::StunBaton,
            2 if main_saber => Self::SingleSaber,
            2 => Self::SingleMelee,
            3 if main_saber => Self::DoubleSaber,
            3 => Self::DoubleBladed,
            4 if main_saber || off_saber => Self::DualSaber,
            4 => Self::DualMelee,
            5 => Self::SinglePistol,
            6 => Self::DualPistol,
            7 => Self::Rifle,
            9 => Self::HeavyWeapon,
            _ => Self::Unarmed,
        }
    }

    /// KOTOR `g<n>` / `b<n>` wield class (`0..=9`).
    pub const fn wield_number(self) -> u8 {
        match self {
            Self::Creature => 0,
            Self::StunBaton => 1,
            Self::SingleMelee | Self::SingleSaber => 2,
            Self::DoubleBladed | Self::DoubleSaber => 3,
            Self::DualMelee | Self::DualSaber => 4,
            Self::SinglePistol => 5,
            Self::DualPistol => 6,
            Self::Rifle => 7,
            Self::Unarmed => 8,
            Self::HeavyWeapon => 9,
        }
    }

    pub const fn is_saber(self) -> bool {
        matches!(
            self,
            Self::SingleSaber | Self::DualSaber | Self::DoubleSaber
        )
    }

    pub const fn is_ranged(self) -> bool {
        matches!(
            self,
            Self::SinglePistol | Self::DualPistol | Self::Rifle | Self::HeavyWeapon
        )
    }

    pub const fn is_creature(self) -> bool {
        matches!(self, Self::Creature)
    }
}

/// One active paired combat choreography exchange replicated to solo and co-op
/// views in [`crate::snapshot::Snapshot::combat_exchanges`] (PR 5.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CombatExchange {
    pub exchange_id: u32,
    pub kind: CombatExchangeKind,
    pub attacker: SimId,
    pub defender: Option<SimId>,
    pub swing_row: u16,
    pub answer_row: u16,
    pub attacker_grip: WeaponGripStyle,
    pub defender_grip: WeaponGripStyle,
    pub start_tick: u64,
    pub start_ms: u64,
    pub hit_ms: u16,
    pub duration_ms: u16,
    pub flags: u16,
    pub bolt_style: u8,
    pub bolt_color: u8,
}

impl CombatExchange {
    /// Whether this exchange is still active at simulation time `now_ms`.
    pub fn is_active_at(&self, now_ms: u64) -> bool {
        let len = u64::from(self.duration_ms.max(1));
        now_ms >= self.start_ms && now_ms < self.start_ms.saturating_add(len)
    }

    pub(crate) fn encode(&self, out: &mut Writer) {
        out.u32(self.exchange_id);
        out.u8(self.kind as u8);
        out.u32(self.attacker.0);
        match self.defender {
            Some(id) => {
                out.u8(1);
                out.u32(id.0);
            }
            None => out.u8(0),
        }
        out.u16(self.swing_row);
        out.u16(self.answer_row);
        out.u8(self.attacker_grip as u8);
        out.u8(self.defender_grip as u8);
        out.u64(self.start_tick);
        out.u64(self.start_ms);
        out.u16(self.hit_ms);
        out.u16(self.duration_ms);
        out.u16(self.flags);
        out.u8(self.bolt_style);
        out.u8(self.bolt_color);
    }

    pub(crate) fn decode(input: &mut Reader) -> Result<Self, DecodeError> {
        let exchange_id = input.u32()?;
        let kind_at = input.at();
        let kind = CombatExchangeKind::from_u8(input.u8()?)
            .ok_or_else(|| input.invalid("combat exchange kind", kind_at))?;
        let attacker = SimId(input.u32()?);
        let def_at = input.at();
        let defender = match input.u8()? {
            0 => None,
            1 => Some(SimId(input.u32()?)),
            _ => return Err(input.invalid("combat exchange defender flag", def_at)),
        };
        let swing_row = input.u16()?;
        let answer_row = input.u16()?;
        let ag_at = input.at();
        let attacker_grip = WeaponGripStyle::from_u8(input.u8()?)
            .ok_or_else(|| input.invalid("combat exchange attacker grip", ag_at))?;
        let dg_at = input.at();
        let defender_grip = WeaponGripStyle::from_u8(input.u8()?)
            .ok_or_else(|| input.invalid("combat exchange defender grip", dg_at))?;
        let start_tick = input.u64()?;
        let start_ms = input.u64()?;
        let hit_ms = input.u16()?;
        let duration_ms = input.u16()?;
        let flags = input.u16()?;
        let bolt_style = input.u8()?;
        let bolt_color = input.u8()?;
        Ok(Self {
            exchange_id,
            kind,
            attacker,
            defender,
            swing_row,
            answer_row,
            attacker_grip,
            defender_grip,
            start_tick,
            start_ms,
            hit_ms,
            duration_ms,
            flags,
            bolt_style,
            bolt_color,
        })
    }

    pub(crate) fn encode_list(list: &[Self], out: &mut Writer) {
        let count = list.len().min(MAX_REPLICATED_EXCHANGES);
        out.u16(count as u16);
        for item in &list[..count] {
            item.encode(out);
        }
    }

    pub(crate) fn decode_list(input: &mut Reader) -> Result<Vec<Self>, DecodeError> {
        let at = input.at();
        let count = usize::from(input.u16()?);
        if count > MAX_REPLICATED_EXCHANGES {
            return Err(input.invalid("combat exchanges count", at));
        }
        let mut out = Vec::with_capacity(count);
        for _ in 0..count {
            out.push(Self::decode(input)?);
        }
        Ok(out)
    }
}

/// Authority resource tracking active replicated combat exchanges for
/// [`crate::snapshot::Snapshot::combat_exchanges`].
#[derive(Resource, Debug, Clone, Default)]
pub(crate) struct ActiveCombatExchanges {
    pub entries: Vec<CombatExchange>,
}

impl ActiveCombatExchanges {
    pub fn from_snapshot(entries: &[CombatExchange]) -> Self {
        Self {
            entries: entries.to_vec(),
        }
    }

    /// Adds `exchange` and returns the id it was given.
    ///
    /// The id is one above the highest id among the exchanges still active.
    /// The snapshot stores those exchanges. A world restored from a snapshot
    /// (a load, or a co-op guest's prediction) therefore numbers its next
    /// exchange exactly as the world that made the snapshot does.
    pub fn push(&mut self, mut exchange: CombatExchange) -> u32 {
        let highest = self.entries.iter().map(|e| e.exchange_id).max();
        exchange.exchange_id = highest.unwrap_or(0).wrapping_add(1).max(1);
        // Supersede any older exchange initiated by the same attacker so an
        // actor has at most one active outgoing choreography at a time.
        self.entries.retain(|e| e.attacker != exchange.attacker);
        if self.entries.len() >= MAX_REPLICATED_EXCHANGES {
            self.entries.remove(0);
        }
        self.entries.push(exchange);
        exchange.exchange_id
    }

    pub fn prune_expired(&mut self, now_ms: u64) {
        self.entries.retain(|e| e.is_active_at(now_ms));
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

/// Infers [`CombatExchangeKind`] from a `SimCmd::PlayCombatExchange` command,
/// weapon grips, and optional `rounds::Table`.
pub(crate) fn classify_exchange_kind(
    c: &SimCmdPlayCombatExchange,
    attacker_grip: WeaponGripStyle,
    defender_grip: WeaponGripStyle,
    rounds_table: Option<&RoundsTable>,
) -> CombatExchangeKind {
    let ranged = c.flags & exchange_flags::RANGED_BOLT != 0 || attacker_grip.is_ranged();
    let answer_guard = c.flags & exchange_flags::ANSWER_GUARD != 0;
    let answer_hurt = c.flags & exchange_flags::ANSWER_HURT != 0;

    if ranged {
        if answer_guard && defender_grip.is_saber() {
            return CombatExchangeKind::BlasterDeflect;
        }
        return CombatExchangeKind::BlasterFire;
    }

    // Check if `swing_row` corresponds to a feat swing (`f*a1..4`) or cast/throw/inject in `rounds::Table`.
    if c.swing_row != rounds::NONE
        && let Some(table) = rounds_table
        && let Some((name, _)) = table.rows.iter().find(|&(_, &row)| row == c.swing_row)
    {
        let lower = name.as_str();
        if lower.starts_with('f') && lower.ends_with("a1") {
            return CombatExchangeKind::CriticalStrike;
        }
        if lower.starts_with('f') && lower.ends_with("a2") {
            return CombatExchangeKind::Flurry;
        }
        if lower.starts_with('f') && lower.ends_with("a3") {
            return CombatExchangeKind::PowerAttack;
        }
        if lower.starts_with('f') && lower.ends_with("a4") {
            return CombatExchangeKind::ForceLeap;
        }
        if lower.starts_with("castout") {
            return CombatExchangeKind::ForceCast;
        }
        if lower == "throwgren" {
            return CombatExchangeKind::GrenadeThrow;
        }
        if lower == "inject" {
            return CombatExchangeKind::ItemUse;
        }
        if lower == "die" || lower == "dead" || lower == "dead1" {
            return CombatExchangeKind::Death;
        }
    }

    if attacker_grip.is_saber() && defender_grip.is_saber() && answer_guard {
        return CombatExchangeKind::SaberClash;
    }
    if answer_guard {
        return CombatExchangeKind::Parry;
    }
    if !answer_hurt && c.answer_row != rounds::NONE {
        return CombatExchangeKind::Dodge;
    }
    CombatExchangeKind::MeleeStrike
}

/// Active ground-nav goal requested by a `[sim]` mod (`SimCmd::SetNavGoal`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NavGoalEntry {
    pub goal: Goal,
    pub target: Option<SimId>,
    pub face_target: bool,
}

/// Active deterministic `ForceLeap` ballistic arc tracked by the authority.
///
/// The arc is stored in [`crate::snapshot::Snapshot::force_leaps`]. A loaded
/// save or a co-op guest's prediction therefore finishes a leap that was in
/// the air when the snapshot was taken.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ForceLeapArc {
    pub actor: SimId,
    pub target: SimId,
    pub start_origin: Vec3,
    pub land_origin: Vec3,
    pub start_ms: u64,
    pub duration_ms: u32,
    pub apex_units: f32,
    pub yaw_deg: f32,
    /// The target's weapon grip when the leap started, for the landing
    /// exchange.
    pub defender_grip: WeaponGripStyle,
    /// The `[sim]` mod that asked for the leap, for the landing exchange's
    /// buffered record.
    pub mod_index: u16,
}

impl ForceLeapArc {
    fn encode(&self, out: &mut Writer) {
        out.u32(self.actor.0);
        out.u32(self.target.0);
        for value in self.start_origin.into_iter().chain(self.land_origin) {
            out.f32(value);
        }
        out.u64(self.start_ms);
        out.u32(self.duration_ms);
        out.f32(self.apex_units);
        out.f32(self.yaw_deg);
        out.u8(self.defender_grip as u8);
        out.u16(self.mod_index);
    }

    fn decode(input: &mut Reader) -> Result<Self, DecodeError> {
        let actor = SimId(input.u32()?);
        let target = SimId(input.u32()?);
        let start_origin = [input.f32()?, input.f32()?, input.f32()?];
        let land_origin = [input.f32()?, input.f32()?, input.f32()?];
        let start_ms = input.u64()?;
        let duration_ms = input.u32()?;
        let apex_units = input.f32()?;
        let yaw_deg = input.f32()?;
        let grip_at = input.at();
        let defender_grip = WeaponGripStyle::from_u8(input.u8()?)
            .ok_or_else(|| input.invalid("force leap defender grip", grip_at))?;
        let mod_index = input.u16()?;
        Ok(Self {
            actor,
            target,
            start_origin,
            land_origin,
            start_ms,
            duration_ms,
            apex_units,
            yaw_deg,
            defender_grip,
            mod_index,
        })
    }

    pub(crate) fn encode_list(list: &[Self], out: &mut Writer) {
        let count = list.len().min(MAX_FORCE_LEAPS);
        out.u16(count as u16);
        for arc in &list[..count] {
            arc.encode(out);
        }
    }

    pub(crate) fn decode_list(input: &mut Reader) -> Result<Vec<Self>, DecodeError> {
        let at = input.at();
        let count = usize::from(input.u16()?);
        if count > MAX_FORCE_LEAPS {
            return Err(input.invalid("force leaps count", at));
        }
        (0..count).map(|_| Self::decode(input)).collect()
    }
}

/// Hard cap on `ForceLeap` arcs in the air at once. It is also the most arcs
/// a snapshot stores in [`crate::snapshot::Snapshot::force_leaps`].
pub const MAX_FORCE_LEAPS: usize = 64;

/// Active `ForceLeap` arcs by actor `SimId.0`.
#[derive(Resource, Debug, Clone, Default)]
pub(crate) struct ActiveForceLeaps(pub BTreeMap<u32, ForceLeapArc>);

impl ActiveForceLeaps {
    pub fn from_snapshot(arcs: &[ForceLeapArc]) -> Self {
        Self(arcs.iter().map(|arc| (arc.actor.0, *arc)).collect())
    }

    /// The arcs in actor order, which is the order a snapshot stores them in.
    pub fn to_snapshot(&self) -> Vec<ForceLeapArc> {
        self.0.values().copied().collect()
    }
}

/// Whether `object` is drawn with a creature model rather than a humanoid
/// body that holds weapons: it has a natural attack, or a body bulk of its
/// own.
pub(super) fn creature_model(object: Option<&Object>) -> bool {
    object
        .and_then(|o| o.facts.as_deref())
        .is_some_and(|f| f.strike.is_some() || f.body.as_ref().is_some_and(|b| b.bulk.is_some()))
}

/// Strips JA shooter/saber controls when `LocomotionMode::GroundNav` is active:
/// no jump, crouch, crouch-slide, roll, wallrun, ledge-vault, or JA combat holds.
pub fn sanitize_ground_nav_command(command: &mut Command) {
    command.up = 0;
    command.buttons &= !(buttons::ATTACK | buttons::ALT_ATTACK | buttons::SABER_STYLE);
    command.holds &= !(holds::BLOCK | holds::KICK | holds::GRAB | holds::FEAT);
}

/// Shortest-arc wrap of `deg` into `(-180.0, 180.0]`.
pub fn wrap_deg(deg: f32) -> f32 {
    let mut d = deg % 360.0;
    if d > 180.0 {
        d -= 360.0;
    } else if d <= -180.0 {
        d += 360.0;
    }
    d
}

/// Smoothly turns `current_deg` toward `target_deg` over `dt_s` at
/// [`GROUND_NAV_TURN_DEG_S`].
pub fn turn_yaw_toward(current_deg: f32, target_deg: f32, dt_s: f32) -> f32 {
    let delta = wrap_deg(target_deg - current_deg);
    let max_step = GROUND_NAV_TURN_DEG_S * dt_s.max(0.0);
    wrap_deg(current_deg + delta.clamp(-max_step, max_step))
}

/// Computes the authentic KOTOR movement speed multiplier for `ground_nav`,
/// respecting Force Speed / Knight Speed / Master Speed, Fury / Rage,
/// Slow / Affliction / Plague, and `Modifies::Speed` lasting effects.
pub fn kotor_speed_multiplier(
    fighter: &Fighter,
    ps: &MotionState,
    now: u64,
    book: &rules::RuleBook,
) -> f32 {
    let ja = ps.run_speed / book.movement.ground.base_speed.max(1.0);
    let mut mult = effects::kotor_multiplier_with_rules(fighter, ja, now, book);

    // If `force.speed_until > now` without a scripted `Modifies::Speed` effect
    // (e.g. direct/arena Force Speed or mod-applied speed state), apply KOTOR's
    // speed ceiling (`most_multiplier`, 1.5x).
    if fighter.force.speed_until > now
        && !fighter
            .effects
            .scripted(crate::combat::force::Power::Speed, now)
    {
        let speed_boost = book.walking.pace.most_multiplier;
        mult = mult.max(speed_boost);
    }

    // Respect TSL `Modifies::Fury` movement speed boost even when applied
    // standalone without a paired `Modifies::Speed` effect.
    if fighter.effects.has(Modifies::Fury, now)
        && fighter.effects.speed_factor_with_rules(now, true, book) <= 1.0
    {
        mult *= book.force.rage.speed;
    }

    mult.clamp(
        book.walking.pace.least_multiplier,
        book.walking.pace.most_multiplier,
    )
}

/// Target KOTOR ground speed (m/s) for an actor in `LocomotionMode::GroundNav`.
pub fn target_speed_mps(
    rates: Option<(f32, f32)>,
    fighter: &Fighter,
    ps: &MotionState,
    running: bool,
    now: u64,
    book: &rules::RuleBook,
) -> f32 {
    let rates = rates.unwrap_or((DEFAULT_KOTOR_WALK_MPS, DEFAULT_KOTOR_RUN_MPS));
    let mult = kotor_speed_multiplier(fighter, ps, now, book);
    walk::kotor_speed_with_rules(rates, mult, running, book)
}

/// Whether `seat` sent manual directional input (`WASD` / stick) this tick.
pub(super) fn seat_has_manual_movement(inputs: &super::Inputs, seat: crate::Seat) -> bool {
    inputs
        .0
        .get(seat)
        .is_some_and(|cmd| cmd.forward != 0 || cmd.right != 0)
}

/// Checks if the controlling seat sent manual directional input (`WASD` / stick)
/// and immediately cancels any active `ModNavGoal` for `actor_id`.
pub(super) fn cancel_nav_goal_on_manual_input(
    actor_id: SimId,
    avatar: Option<&super::Avatar>,
    lent: Option<SimId>,
    inputs: &super::Inputs,
    mod_nav_goals: &mut super::sim_v7::ModNavGoals,
    fighter: &mut Fighter,
) -> bool {
    let seat = super::keyed_by(avatar.map(|a| a.0), actor_id, lent);
    let manual = seat.is_some_and(|s| seat_has_manual_movement(inputs, s));
    if manual && mod_nav_goals.0.remove(&actor_id.0).is_some() {
        fighter.mind.walker = None;
        return true;
    }
    false
}

/// Projects `origin` (units) onto the walkable floor height at `(origin[0], origin[1])`
/// using the level's `NavMesh` when present, else a downward upright trace.
fn floor_z_at(
    level: &super::Level,
    world: &dyn CollisionWorld,
    origin: Vec3,
    maxs_z: f32,
    book: &rules::RuleBook,
) -> Option<f32> {
    let step_up = motion::STEP_HEIGHT * UNIT;
    let step_down = (motion::STEP_HEIGHT * 2.0) * UNIT;
    if let Some(nav) = level.nav() {
        let soles_m = [
            origin[0] * UNIT,
            origin[1] * UNIT,
            (origin[2] + motion::SOLE_Z) * UNIT,
        ];
        if let Some(h_m) = nav.height(soles_m, step_down, step_up) {
            return Some(h_m / UNIT - motion::SOLE_Z);
        }
        return None;
    }
    let half = book.movement.body.half_width * UNIT;
    let shape = Shape::Upright(Extents {
        mins: [-half, -half, book.movement.body.sole_z * UNIT],
        maxs: [half, half, maxs_z * UNIT],
    });
    let start_m = [
        origin[0] * UNIT,
        origin[1] * UNIT,
        origin[2] * UNIT + step_up,
    ];
    let end_m = [
        origin[0] * UNIT,
        origin[1] * UNIT,
        origin[2] * UNIT - step_down,
    ];
    let trace = world.sweep(start_m, end_m, &shape, Contents::PLAYER_SOLID);
    if !trace.start_solid
        && trace.fraction < 1.0
        && trace.plane.normal[2] >= motion::WALKABLE_NORMAL_Z
    {
        Some(trace.end[2] / UNIT)
    } else if trace.start_solid {
        Some(origin[2])
    } else {
        None
    }
}

/// Attempts a horizontal step `[dx, dy]` (units) from `origin` with step-up,
/// collision sweep, and walkmesh clamping. Returns `(new_origin, hit_normal)` if
/// the step succeeds (possibly shortened by collision).
fn try_ground_step(
    level: &super::Level,
    world: &dyn CollisionWorld,
    origin: Vec3,
    dx: f32,
    dy: f32,
    maxs_z: f32,
    book: &rules::RuleBook,
) -> (Vec3, Option<Vec3>) {
    let half = book.movement.body.half_width * UNIT;
    let shape = Shape::Upright(Extents {
        mins: [-half, -half, book.movement.body.sole_z * UNIT],
        maxs: [half, half, maxs_z * UNIT],
    });
    let lift_m = motion::STEP_HEIGHT * UNIT;
    let from_m = [origin[0] * UNIT, origin[1] * UNIT, origin[2] * UNIT + 0.02];
    let to_m = [
        (origin[0] + dx) * UNIT,
        (origin[1] + dy) * UNIT,
        origin[2] * UNIT + 0.02,
    ];

    let mut trace = world.sweep(from_m, to_m, &shape, Contents::PLAYER_SOLID);
    // If flush against a solid wall plane (floating-point roundtrip), nudge
    // slightly toward the step direction so walking away from a wall succeeds.
    if trace.start_solid {
        let step_len = (dx * dx + dy * dy).sqrt();
        if step_len > GROUND_NAV_MOVE_EPS {
            let nx = dx / step_len;
            let ny = dy / step_len;
            let nudged = [from_m[0] + nx * 0.005, from_m[1] + ny * 0.005, from_m[2]];
            let retry = world.sweep(nudged, to_m, &shape, Contents::PLAYER_SOLID);
            if !retry.start_solid {
                trace = retry;
            }
        }
    }
    let mut hit_normal = (trace.fraction < 1.0).then_some(trace.plane.normal);

    // Try stepping up over stairs/curbs if blocked horizontally.
    if trace.fraction < 1.0 && !trace.start_solid {
        let up_from = [
            origin[0] * UNIT,
            origin[1] * UNIT,
            origin[2] * UNIT + lift_m,
        ];
        let up_to = [
            (origin[0] + dx) * UNIT,
            (origin[1] + dy) * UNIT,
            origin[2] * UNIT + lift_m,
        ];
        let up_trace = world.sweep(up_from, up_to, &shape, Contents::PLAYER_SOLID);
        if !up_trace.start_solid && up_trace.fraction > trace.fraction {
            trace = up_trace;
            hit_normal = (trace.fraction < 1.0).then_some(trace.plane.normal);
        }
    }

    // Keep a small clearance off blocked wall planes so `f32` unit/meter
    // roundtrips never embed into the plane on the next tick.
    let mut end_x_m = trace.end[0];
    let mut end_y_m = trace.end[1];
    if trace.fraction < 1.0 && !trace.start_solid {
        let n = trace.plane.normal;
        let n_xy = (n[0] * n[0] + n[1] * n[1]).sqrt();
        if n_xy > 0.01 {
            end_x_m += (n[0] / n_xy) * 0.002;
            end_y_m += (n[1] / n_xy) * 0.002;
        }
    }
    let cand_x = end_x_m / UNIT;
    let cand_y = end_y_m / UNIT;
    let cand = [cand_x, cand_y, origin[2]];

    if let Some(z) = floor_z_at(level, world, cand, maxs_z, book) {
        ([cand_x, cand_y, z], hit_normal)
    } else {
        // Target left the walkmesh or walkable floor — clamp back to origin.
        (origin, hit_normal.or(Some([0.0, 0.0, 1.0])))
    }
}

/// Executes one grounded KOTOR locomotion step (`LocomotionMode::GroundNav`)
/// for an actor not currently in a `ForceLeap` arc.
///
/// Produces a [`walk::Stepped`] fed directly into `motion::carry_with_rules`:
/// - Authentic KOTOR walk/run speeds (respecting Force Speed, Fury, Slow,
///   walk-toggle, and stealth walk penalties).
/// - Smooth yaw turning toward the movement direction. An idle actor keeps
///   the way it faces.
/// - Walkmesh-clamped horizontal stepping with wall-slide and zero jump,
///   crouch-slide, roll, wallrun, ledge-vault, or air-control drift.
///
/// `ps.run_speed` must be the body's own run speed (its effects' and powers'),
/// not a KOTOR pace written over it for the JA step: the speed multiplier is
/// read from it.
#[allow(clippy::too_many_arguments)]
pub(crate) fn step_grounded_actor(
    level: &super::Level,
    world: &dyn CollisionWorld,
    ps: &MotionState,
    fighter: &Fighter,
    command: &Command,
    rates: Option<(f32, f32)>,
    (msec, now): (u32, u64),
    book: &rules::RuleBook,
) -> walk::Stepped {
    let dt_s = msec as f32 / 1000.0;
    let maxs_z = motion::STAND_HEIGHT;
    let running = command.buttons & buttons::WALKING == 0;
    let forward = f32::from(command.forward) / 127.0;
    let right = f32::from(command.right) / 127.0;
    let input_mag = (forward * forward + right * right).sqrt();

    let cam_yaw = motion::view_of_with_rules(command.angles, ps.view_offset, book)[1];

    // If airborne on entering `GroundNav` (e.g. switched mid-jump), fall straight
    // down onto the walkmesh floor with zero horizontal air-control drift.
    if ps.ground.is_none()
        && floor_z_at(level, world, ps.origin, maxs_z, book).is_none()
        && dt_s > 0.0
    {
        let vz = (ps.velocity[2].min(0.0)) - ps.gravity * dt_s;
        let dz = vz * dt_s;
        let half = book.movement.body.half_width * UNIT;
        let shape = Shape::Upright(Extents {
            mins: [-half, -half, book.movement.body.sole_z * UNIT],
            maxs: [half, half, maxs_z * UNIT],
        });
        let from_m = math::scale(ps.origin, UNIT);
        let to_m = math::scale([ps.origin[0], ps.origin[1], ps.origin[2] + dz], UNIT);
        let trace = world.sweep(from_m, to_m, &shape, Contents::PLAYER_SOLID);
        let next = math::scale(trace.end, 1.0 / UNIT);
        let landed = trace.fraction < 1.0 && trace.plane.normal[2] >= motion::WALKABLE_NORMAL_Z;
        return walk::Stepped {
            origin: next,
            velocity: if landed { [0.0; 3] } else { [0.0, 0.0, vz] },
            yaw: ps.view[1],
            legs: Anim::BOTH_STAND1,
            bumped: None,
            door: None,
            pushed: None,
            slid: false,
            pass_through: false,
        };
    }

    if input_mag < GROUND_NAV_MOVE_EPS || dt_s <= 0.0 {
        let clamped_z = floor_z_at(level, world, ps.origin, maxs_z, book).unwrap_or(ps.origin[2]);
        return walk::Stepped {
            origin: [ps.origin[0], ps.origin[1], clamped_z],
            velocity: [0.0; 3],
            yaw: ps.view[1],
            legs: Anim::BOTH_STAND1,
            bumped: None,
            door: None,
            pushed: None,
            slid: false,
            pass_through: false,
        };
    }

    // Direction in world XY from camera heading + WASD axes (`forward` along
    // facing, `right` 90° clockwise in right-handed Z-up).
    let (sin_c, cos_c) = math::sin_cos_deg(cam_yaw);
    let mut dir_x = cos_c * forward + sin_c * right;
    let mut dir_y = sin_c * forward - cos_c * right;
    let dir_len = (dir_x * dir_x + dir_y * dir_y).sqrt();
    if dir_len > GROUND_NAV_MOVE_EPS {
        dir_x /= dir_len;
        dir_y /= dir_len;
    }

    let speed_mps = target_speed_mps(rates, fighter, ps, running, now, book);
    let max_axis = command
        .forward
        .unsigned_abs()
        .max(command.right.unsigned_abs()) as f32;
    let axis_denom = if running {
        127.0
    } else {
        f32::from(book.stealth.mode.walk_axis.max(1))
    };
    let stick_scale = (max_axis / axis_denom).clamp(0.0, 1.0);
    let speed_units = (speed_mps * stick_scale) / UNIT;
    let dx = dir_x * speed_units * dt_s;
    let dy = dir_y * speed_units * dt_s;

    let (mut next, hit_normal) = try_ground_step(level, world, ps.origin, dx, dy, maxs_z, book);
    let mut slid = false;

    // If blocked or walkmesh-clamped on full step, project onto wall tangent or
    // axis-aligned slide so movement glides smoothly along walls & mesh edges.
    let moved_sq = (next[0] - ps.origin[0]).powi(2) + (next[1] - ps.origin[1]).powi(2);
    let want_sq = dx * dx + dy * dy;
    if want_sq > GROUND_NAV_MOVE_EPS && moved_sq < want_sq * 0.25 {
        if let Some(n) = hit_normal {
            let n_flat_len = (n[0] * n[0] + n[1] * n[1]).sqrt();
            if n_flat_len > 0.01 {
                let nx = n[0] / n_flat_len;
                let ny = n[1] / n_flat_len;
                let dot = dx * nx + dy * ny;
                if dot < 0.0 {
                    let sdx = dx - dot * nx;
                    let sdy = dy - dot * ny;
                    let (slide_pos, _) =
                        try_ground_step(level, world, ps.origin, sdx, sdy, maxs_z, book);
                    let slide_sq = (slide_pos[0] - ps.origin[0]).powi(2)
                        + (slide_pos[1] - ps.origin[1]).powi(2);
                    if slide_sq > moved_sq {
                        next = slide_pos;
                        slid = true;
                    }
                }
            }
        }
        // Walkmesh edge fallback: try X-only and Y-only projections.
        let best_sq = (next[0] - ps.origin[0]).powi(2) + (next[1] - ps.origin[1]).powi(2);
        if best_sq < want_sq * 0.1 {
            let (cand_x, _) = try_ground_step(level, world, ps.origin, dx, 0.0, maxs_z, book);
            let (cand_y, _) = try_ground_step(level, world, ps.origin, 0.0, dy, maxs_z, book);
            let sq_x = (cand_x[0] - ps.origin[0]).powi(2) + (cand_x[1] - ps.origin[1]).powi(2);
            let sq_y = (cand_y[0] - ps.origin[0]).powi(2) + (cand_y[1] - ps.origin[1]).powi(2);
            if sq_x >= sq_y && sq_x > best_sq {
                next = cand_x;
                slid = true;
            } else if sq_y > best_sq {
                next = cand_y;
                slid = true;
            }
        }
    }

    let vx = (next[0] - ps.origin[0]) / dt_s;
    let vy = (next[1] - ps.origin[1]) / dt_s;
    let vz = (next[2] - ps.origin[2]) / dt_s;
    let actual_speed = (vx * vx + vy * vy).sqrt();

    let move_yaw = math::atan2_deg(dir_y, dir_x);
    let yaw = turn_yaw_toward(ps.view[1], move_yaw, dt_s);

    let legs = if actual_speed <= 1.0 {
        Anim::BOTH_STAND1
    } else if running {
        Anim::BOTH_RUN1
    } else {
        Anim::BOTH_WALK1
    };

    walk::Stepped {
        origin: next,
        velocity: [vx, vy, vz],
        yaw,
        legs,
        bumped: None,
        door: None,
        pushed: None,
        slid,
        pass_through: false,
    }
}

/// Starts a deterministic ballistic `ForceLeap` arc for `SimCmd::ForceLeap`
/// toward melee range of `c.target` along clear walkable LOS.
pub(crate) fn start_force_leap(
    world: &mut World,
    actors: &BTreeMap<u32, Entity>,
    mod_index: u32,
    c: SimCmdForceLeap,
    now: u64,
) -> bool {
    let Some(&att_ent) = actors.get(&c.actor) else {
        return false;
    };
    let Some(&tgt_ent) = actors.get(&c.target) else {
        return false;
    };
    if c.actor == c.target {
        return false;
    }
    let leaps = &world.resource::<ActiveForceLeaps>().0;
    if leaps.len() >= MAX_FORCE_LEAPS && !leaps.contains_key(&c.actor) {
        return false;
    }
    let Some(att_f) = world.get::<Fighting>(att_ent) else {
        return false;
    };
    let Some(tgt_f) = world.get::<Fighting>(tgt_ent) else {
        return false;
    };
    if !att_f.0.alive()
        || !tgt_f.0.alive()
        || att_f.0.force.stunned(now)
        || att_f.0.saber.floored()
        || att_f.0.grapple.is_some()
    {
        return false;
    }
    let (Some(att_p), Some(tgt_p)) = (world.get::<Player>(att_ent), world.get::<Player>(tgt_ent))
    else {
        return false;
    };
    let start_origin = att_p.0.origin;
    let target_origin = tgt_p.0.origin;
    let delta = math::sub(target_origin, start_origin);
    let flat_dist_units = math::flat_length(delta);
    let dist_m = flat_dist_units * UNIT;
    let max_range = if c.range_m > 0.0 && c.range_m.is_finite() {
        c.range_m.min(FORCE_LEAP_MAX_RANGE_M)
    } else {
        FORCE_LEAP_MAX_RANGE_M
    };
    if dist_m < FORCE_LEAP_MIN_RANGE_M || dist_m > max_range {
        return false;
    }

    let eye = mind::eye(&att_p.0);
    let chest = mind::chest_of(&tgt_p.0, super::object_bulk(world.get::<Object>(tgt_ent)));
    let doors = super::sim_v7::collect_door_states(world);
    let level = world.resource::<Static>().0.clone();
    let book = std::sync::Arc::clone(&world.resource::<super::RuleBookRes>().0);
    if !level.sees(doors.as_deref(), eye, chest) {
        return false;
    }

    let mut flat = [delta[0], delta[1], 0.0];
    let flat_len = math::normalize(&mut flat);
    if flat_len <= GROUND_NAV_MOVE_EPS {
        return false;
    }

    // Landing spot: melee standoff in front of target, clamped onto walkmesh.
    let standoff_units = (FORCE_LEAP_STANDOFF_M / UNIT).min(flat_len * 0.5);
    let raw_land = [
        target_origin[0] - flat[0] * standoff_units,
        target_origin[1] - flat[1] * standoff_units,
        target_origin[2],
    ];
    let land_origin = if let Some(nav) = level.nav() {
        let soles_m = [
            raw_land[0] * UNIT,
            raw_land[1] * UNIT,
            (raw_land[2] + motion::SOLE_Z) * UNIT,
        ];
        if let Some(h_m) = nav.height(soles_m, 2.0, 2.0) {
            [raw_land[0], raw_land[1], h_m / UNIT - motion::SOLE_Z]
        } else {
            walk::on_floor_with_rules(&level, target_origin, &book)
        }
    } else {
        level.with(doors.as_deref(), |cw| {
            let z = floor_z_at(&level, cw, raw_land, motion::STAND_HEIGHT, &book)
                .unwrap_or(target_origin[2]);
            [raw_land[0], raw_land[1], z]
        })
    };

    let travel_m = math::flat_distance(start_origin, land_origin) * UNIT;
    let duration_ms = ((travel_m / FORCE_LEAP_SPEED_MPS) * 1000.0)
        .round()
        .clamp(FORCE_LEAP_MIN_MS as f32, FORCE_LEAP_MAX_MS as f32) as u32;
    let apex_m =
        (travel_m * FORCE_LEAP_APEX_RATIO).clamp(FORCE_LEAP_MIN_APEX_M, FORCE_LEAP_MAX_APEX_M);
    let apex_units = apex_m / UNIT;
    let yaw_deg = math::atan2_deg(flat[1], flat[0]);

    let arc = ForceLeapArc {
        actor: SimId(c.actor),
        target: SimId(c.target),
        start_origin,
        land_origin,
        start_ms: now,
        duration_ms,
        apex_units,
        yaw_deg,
        defender_grip: grip_of_entity(world, tgt_ent, now, &book),
        mod_index: mod_index.min(u32::from(u16::MAX)) as u16,
    };

    world
        .resource_mut::<ActiveForceLeaps>()
        .0
        .insert(c.actor, arc);
    world
        .resource_mut::<super::sim_v7::ModNavGoals>()
        .0
        .remove(&c.actor);

    let dur_s = (duration_ms as f32 / 1000.0).max(0.05);
    let vx = (land_origin[0] - start_origin[0]) / dur_s;
    let vy = (land_origin[1] - start_origin[1]) / dur_s;
    let vz = (land_origin[2] - start_origin[2] + 4.0 * apex_units) / dur_s;

    if let Some(mut p) = world.entity_mut(att_ent).get_mut::<Player>() {
        p.0.velocity = [vx, vy, vz];
        p.0.ground = None;
        p.0.face(yaw_deg);
    }
    if let Some(mut f) = world.entity_mut(att_ent).get_mut::<Fighting>() {
        f.0.target = Some(SimId(c.target));
        f.0.combat_until = f.0.combat_until.max(now + crate::combat::COMBAT_MS);
        f.0.mind.walker = None;
    }
    true
}

/// Advances one tick of an active `ForceLeapArc`. Returns `true` on the exact
/// tick the leaper lands grounded on the walkmesh.
#[allow(clippy::too_many_arguments)]
pub(crate) fn step_force_leap(
    arc: ForceLeapArc,
    level: &super::Level,
    world: &dyn CollisionWorld,
    ps: &mut MotionState,
    fighter: &mut Fighter,
    now: u64,
    msec: u32,
    book: &rules::RuleBook,
) -> bool {
    let elapsed = now.saturating_sub(arc.start_ms);
    let dur = u64::from(arc.duration_ms.max(1));
    let t = (elapsed as f32 / dur as f32).clamp(0.0, 1.0);
    let dt_s = (msec as f32 / 1000.0).max(1e-4);

    let desired = [
        arc.start_origin[0] + (arc.land_origin[0] - arc.start_origin[0]) * t,
        arc.start_origin[1] + (arc.land_origin[1] - arc.start_origin[1]) * t,
        arc.start_origin[2]
            + (arc.land_origin[2] - arc.start_origin[2]) * t
            + 4.0 * arc.apex_units * t * (1.0 - t),
    ];

    let half = book.movement.body.half_width * UNIT;
    let shape = Shape::Upright(Extents {
        mins: [-half, -half, book.movement.body.sole_z * UNIT],
        maxs: [half, half, motion::STAND_HEIGHT * UNIT],
    });
    let trace = world.sweep(
        math::scale(ps.origin, UNIT),
        math::scale(desired, UNIT),
        &shape,
        Contents::PLAYER_SOLID,
    );
    let hit_wall = !trace.start_solid
        && trace.fraction < 1.0
        && trace.plane.normal[2] < motion::WALKABLE_NORMAL_Z;
    let next_pos = if hit_wall {
        math::scale(trace.end, 1.0 / UNIT)
    } else {
        desired
    };

    ps.face(arc.yaw_deg);
    ps.maxs_z = motion::STAND_HEIGHT;
    ps.flags &= !(motion_flags::DUCKED | motion_flags::KNOCKBACK_HOLD);

    if t >= 1.0 || hit_wall {
        let land_z = floor_z_at(level, world, next_pos, motion::STAND_HEIGHT, book)
            .unwrap_or(arc.land_origin[2]);
        ps.origin = [next_pos[0], next_pos[1], land_z];
        ps.velocity = [0.0; 3];
        ps.ground = Some(Ground::World);
        ps.in_air_anim = false;
        ps.takeoff_z = 0.0;
        ps.hold_ms = 0;
        ps.legs.anim = Anim::BOTH_STAND1;
        ps.flags |= motion_flags::CARRIED;
        fighter.combat_until = fighter.combat_until.max(now + crate::combat::COMBAT_MS);
        return true;
    }

    ps.velocity = [
        (next_pos[0] - ps.origin[0]) / dt_s,
        (next_pos[1] - ps.origin[1]) / dt_s,
        (next_pos[2] - ps.origin[2]) / dt_s,
    ];
    ps.origin = next_pos;
    ps.ground = None;
    ps.in_air_anim = true;
    ps.legs.anim = Anim::BOTH_JUMP1;
    false
}

/// Records the landing combat exchange and `Acting` event when the `ForceLeap`
/// `arc` finishes landing on the walkmesh. If the leaper died in the air, no
/// exchange is recorded.
pub(crate) fn record_force_leap_landing(
    arc: &ForceLeapArc,
    attacker_grip: WeaponGripStyle,
    rounds_table: Option<&RoundsTable>,
    fighter: &mut Fighter,
    (active_exchanges, exchange_buf): (
        &mut ActiveCombatExchanges,
        &mut Vec<ModCombatExchangeEntry>,
    ),
    (now, tick): (u64, u64),
) {
    if !fighter.alive() {
        return;
    }
    let swing_row = rounds_table
        .and_then(|table| {
            rounds::feat_swing(
                crate::combat::sheet::feats::FORCE_JUMP[0],
                attacker_grip.wield_number(),
            )
            .and_then(|name| table.row(&name))
        })
        .unwrap_or(rounds::NONE);

    if swing_row < blows::ROWS {
        fighter.acting = Some(Acting {
            animation: blows::SWING + swing_row,
            since: now,
            ms: u32::from(FORCE_LEAP_EXCHANGE_MS),
        });
    }

    let exchange = CombatExchange {
        exchange_id: 0,
        kind: CombatExchangeKind::ForceLeap,
        attacker: arc.actor,
        defender: Some(arc.target),
        swing_row,
        answer_row: rounds::NONE,
        attacker_grip,
        defender_grip: arc.defender_grip,
        start_tick: tick,
        start_ms: now,
        hit_ms: FORCE_LEAP_HIT_MS,
        duration_ms: FORCE_LEAP_EXCHANGE_MS,
        flags: 0,
        bolt_style: 0,
        bolt_color: 0,
    };
    active_exchanges.push(exchange);
    super::sim_v7::push_capped_exchange(
        exchange_buf,
        ModCombatExchangeEntry {
            mod_index: arc.mod_index,
            at_ms: now,
            attacker: arc.actor.0,
            target: arc.target.0,
            swing_row,
            answer_row: rounds::NONE,
            hit_ms: FORCE_LEAP_HIT_MS,
            duration_ms: FORCE_LEAP_EXCHANGE_MS,
            ranged_bolt: false,
            bolt_style: 0,
            bolt_color: 0,
        },
    );
}

/// Sanitizes physics and navigation state on a live mid-motion locomotion mode
/// transition (`GroundNav <-> JaDefault`).
///
/// Preserves position (`origin`), facing (`view[1]`), and grounded state,
/// cancels any pending `ModNavGoal` and `ForceLeapArc`, clamps/damps velocity
/// cleanly, and leaves zero stuck physics or crouch/air flags.
pub(crate) fn on_locomotion_mode_switch(world: &mut World, entering_ground_nav: bool) {
    world.resource_mut::<super::sim_v7::ModNavGoals>().0.clear();
    world.resource_mut::<ActiveForceLeaps>().0.clear();
    let book = std::sync::Arc::clone(&world.resource::<super::RuleBookRes>().0);
    let max_speed_units = if entering_ground_nav {
        (DEFAULT_KOTOR_RUN_MPS * book.walking.pace.most_multiplier) / UNIT
    } else {
        book.movement.ground.base_speed * book.walking.pace.most_multiplier
    };

    let mut q = world.query::<(&mut Player, &mut Fighting)>();
    for (mut player, mut fighting) in q.iter_mut(world) {
        let ps = &mut player.0;
        // Clamp horizontal velocity cleanly; zero vertical velocity when grounded.
        let horiz = (ps.velocity[0] * ps.velocity[0] + ps.velocity[1] * ps.velocity[1]).sqrt();
        if horiz > max_speed_units && horiz > GROUND_NAV_MOVE_EPS {
            let scale = max_speed_units / horiz;
            ps.velocity[0] *= scale;
            ps.velocity[1] *= scale;
        }
        if ps.ground.is_some() {
            ps.velocity[2] = 0.0;
        } else if entering_ground_nav && ps.velocity[2] > 0.0 {
            // Leaving a JA jump mid-air into `ground_nav`: stop upward lift so
            // gravity/floor clamp settles cleanly without lingering jump boost.
            ps.velocity[2] = 0.0;
        }
        // Clear transient crouch/jump/carry/knockback-hold state so neither mode
        // inherits stuck physics flags while preserving `ps.view` bit-exact.
        ps.flags &= !(motion_flags::CARRIED
            | motion_flags::DUCKED
            | motion_flags::JUMP_PRESSED
            | motion_flags::KNOCKBACK_HOLD);
        ps.maxs_z = motion::STAND_HEIGHT;
        ps.in_air_anim = false;
        ps.takeoff_z = 0.0;
        ps.hold_ms = 0;
        ps.jam = Default::default();
        if !entering_ground_nav {
            // In `ground_nav` the body turns (`view`) on its own, apart from
            // the heading in its commands. Jedi Academy's step sets the view
            // from the commands every tick, so without this the body would
            // snap to the camera's heading on the first JA tick. Recomputing
            // `view_offset` from the current view absorbs the difference, so
            // the body keeps facing the same way.
            ps.set_view(ps.view);
        }
        fighting.0.mind.walker = None;
    }
}

/// Convenience helper for converting `SimId` from `NO_ID`-sentinel `u32`.
pub(crate) fn opt_sim_id(raw: u32) -> Option<SimId> {
    (raw != NO_ID).then_some(SimId(raw))
}

/// Extracts `WeaponGripStyle` for `entity` in `world` (using effective `Sheet`).
pub(crate) fn grip_of_entity(
    world: &World,
    entity: Entity,
    now: u64,
    book: &rules::RuleBook,
) -> WeaponGripStyle {
    let worn = super::sheet_of(
        world.get::<PlayerSheet>(entity),
        world.get::<Object>(entity),
    );
    let effective = match world.get::<Fighting>(entity) {
        Some(f) => effects::sheet_now_with_rules(worn, &f.0, now, book),
        None => worn,
    };
    WeaponGripStyle::from_sheet(&effective, creature_model(world.get::<Object>(entity)))
}
