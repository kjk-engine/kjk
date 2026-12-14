//! Shared ground navigation goals, paired combat choreography exchanges, and
//! deterministic Force leap arc data types below `sim`.

use std::collections::BTreeMap;

use bevy_ecs::prelude::Resource;
use sim_core::SimId;
use sim_core::hooks::{NO_ID, SimCmdPlayCombatExchange, exchange_flags};
use sim_core::wire::{ByteReader, DecodeError, Writer};

use crate::combat::rounds::{self, Table as RoundsTable};
use crate::combat::sheet::{Delivery, Sheet};
use crate::math::Vec3;
use crate::motion::MotionState;
use crate::object::Object;

/// One movement goal: destination (units), arrival radius (units), and pace.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Goal {
    pub point: [f32; 3],
    pub range: f32,
    pub run: bool,
}

/// Hard cap on replicated active combat choreography exchanges in snapshots.
pub const MAX_REPLICATED_EXCHANGES: usize = 64;

/// Hard cap on active mode navigation goals stored in snapshots.
pub const MAX_MOD_NAV_GOALS: usize = 256;

/// Hard cap on active arrival-facing goals stored in snapshots.
pub const MAX_MOD_FACING_GOALS: usize = MAX_MOD_NAV_GOALS;

/// Hard cap on active `ForceLeap` arcs stored in snapshots.
pub const MAX_FORCE_LEAPS: usize = 64;

/// Bit flag on [`CombatExchange::flags`] marking a deflected blaster bolt.
pub const EXCHANGE_FLAG_DEFLECTED: u16 = 1 << 3;

/// Bit flag on [`CombatExchange::flags`] marking a reflected blaster bolt.
pub const EXCHANGE_FLAG_REFLECTED: u16 = 1 << 4;

/// Semantic kind of a paired combat choreography exchange replicated to views.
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

    #[inline]
    pub fn from_u8(raw: u8) -> Option<Self> {
        Self::ALL.get(usize::from(raw)).copied()
    }
}

/// Weapon grip style for Odyssey-native supermodel stance and exchange playback.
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

    #[inline]
    pub fn from_u8(raw: u8) -> Option<Self> {
        Self::ALL.get(usize::from(raw)).copied()
    }

    /// Infers the weapon grip style from `sheet` and `creature_model`.
    #[inline]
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
    #[inline]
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

    #[inline]
    pub const fn is_saber(self) -> bool {
        matches!(
            self,
            Self::SingleSaber | Self::DualSaber | Self::DoubleSaber
        )
    }

    #[inline]
    pub const fn is_ranged(self) -> bool {
        matches!(
            self,
            Self::SinglePistol | Self::DualPistol | Self::Rifle | Self::HeavyWeapon
        )
    }

    #[inline]
    pub const fn is_creature(self) -> bool {
        matches!(self, Self::Creature)
    }
}

/// One active paired combat choreography exchange replicated to views.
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
    /// Whether this exchange is active at `now_ms`.
    #[inline]
    pub fn is_active_at(&self, now_ms: u64) -> bool {
        let len = u64::from(self.duration_ms.max(1));
        now_ms >= self.start_ms && now_ms < self.start_ms.saturating_add(len)
    }

    pub fn encode(&self, out: &mut Writer) {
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

    pub fn decode(input: &mut ByteReader<'_>) -> Result<Self, DecodeError> {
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

    pub fn encode_list(list: &[Self], out: &mut Writer) {
        let count = list.len().min(MAX_REPLICATED_EXCHANGES);
        out.u16(count as u16);
        for item in &list[..count] {
            item.encode(out);
        }
    }

    pub fn decode_list(input: &mut ByteReader<'_>) -> Result<Vec<Self>, DecodeError> {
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

/// Authority resource tracking active replicated combat exchanges.
#[derive(Resource, Debug, Clone, Default)]
pub struct ActiveCombatExchanges {
    pub entries: Vec<CombatExchange>,
}

impl ActiveCombatExchanges {
    pub fn from_snapshot(entries: &[CombatExchange]) -> Self {
        Self {
            entries: entries.to_vec(),
        }
    }

    /// Appends `exchange`, superseding any older outgoing exchange by the same
    /// attacker, and returns its assigned identifier.
    pub fn push(&mut self, mut exchange: CombatExchange) -> u32 {
        let highest = self.entries.iter().map(|e| e.exchange_id).max();
        exchange.exchange_id = highest.unwrap_or(0).wrapping_add(1).max(1);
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

/// Infers [`CombatExchangeKind`] from a combat exchange request, weapon grips,
/// and optional `rounds::Table`.
pub fn classify_exchange_kind(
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

/// Active ground-nav goal requested by a combat mode.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NavGoalEntry {
    pub goal: Goal,
    pub target: Option<SimId>,
    pub face_target: bool,
    /// Index of the mode that set this goal.
    pub owner_mod: u16,
}

impl NavGoalEntry {
    pub fn encode(&self, out: &mut Writer) {
        for value in self.goal.point {
            out.f32(value);
        }
        out.f32(self.goal.range);
        let flags = u8::from(self.goal.run)
            | (u8::from(self.face_target) << 1)
            | (u8::from(self.target.is_some()) << 2);
        out.u8(flags);
        if let Some(target) = self.target {
            out.u32(target.0);
        }
        out.u16(self.owner_mod);
    }

    pub fn decode(input: &mut ByteReader<'_>, has_owner_mod: bool) -> Result<Self, DecodeError> {
        let point_at = input.at();
        let point = [input.f32()?, input.f32()?, input.f32()?];
        let range = input.f32()?;
        if !point.iter().all(|v| v.is_finite()) || !range.is_finite() || range < 0.0 {
            return Err(input.invalid("mod nav goal coordinates", point_at));
        }
        let flags_at = input.at();
        let flags = input.u8()?;
        if flags & !0b111 != 0 {
            return Err(input.invalid("mod nav goal flags", flags_at));
        }
        let target = if flags & (1 << 2) != 0 {
            Some(SimId(input.u32()?))
        } else {
            None
        };
        let owner_mod = if has_owner_mod { input.u16()? } else { 0 };
        Ok(Self {
            goal: Goal {
                point,
                range,
                run: flags & 1 != 0,
            },
            target,
            face_target: flags & (1 << 1) != 0,
            owner_mod,
        })
    }

    pub fn encode_list(list: &[(SimId, Self)], out: &mut Writer) {
        let count = list.len().min(MAX_MOD_NAV_GOALS);
        out.u16(count as u16);
        for (actor, entry) in &list[..count] {
            out.u32(actor.0);
            entry.encode(out);
        }
    }

    pub fn decode_list(
        input: &mut ByteReader<'_>,
        has_owner_mod: bool,
    ) -> Result<Vec<(SimId, Self)>, DecodeError> {
        let at = input.at();
        let count = usize::from(input.u16()?);
        if count > MAX_MOD_NAV_GOALS {
            return Err(input.invalid("mod nav goal count", at));
        }
        let mut out = Vec::with_capacity(count);
        for _ in 0..count {
            let actor_at = input.at();
            let actor = SimId(input.u32()?);
            if out.last().is_some_and(|(last, _)| *last >= actor) {
                return Err(input.invalid("mod nav goal order", actor_at));
            }
            out.push((actor, Self::decode(input, has_owner_mod)?));
        }
        Ok(out)
    }
}

/// Active ground-nav goals keyed by actor `SimId.0`.
#[derive(Resource, Debug, Clone, Default)]
pub struct ModNavGoals(pub BTreeMap<u32, NavGoalEntry>);

impl ModNavGoals {
    pub fn to_snapshot(&self) -> Vec<(SimId, NavGoalEntry)> {
        self.0
            .iter()
            .take(MAX_MOD_NAV_GOALS)
            .map(|(&actor, &entry)| (SimId(actor), entry))
            .collect()
    }

    pub fn from_snapshot(list: &[(SimId, NavGoalEntry)]) -> Self {
        Self(
            list.iter()
                .map(|&(actor, entry)| (actor.0, entry))
                .collect(),
        )
    }
}

/// Active arrival-facing goal owned by a combat mode.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FacingGoalEntry {
    pub yaw_deg: f32,
    pub owner_mod: u16,
}

impl FacingGoalEntry {
    pub fn encode(&self, out: &mut Writer) {
        out.f32(self.yaw_deg);
        out.u16(self.owner_mod);
    }

    pub fn decode(input: &mut ByteReader<'_>) -> Result<Self, DecodeError> {
        let yaw_at = input.at();
        let yaw_deg = input.f32()?;
        if !yaw_deg.is_finite() {
            return Err(input.invalid("mod facing goal yaw", yaw_at));
        }
        let owner_mod = input.u16()?;
        Ok(Self { yaw_deg, owner_mod })
    }

    pub fn encode_list(list: &[(SimId, Self)], out: &mut Writer) {
        let count = list.len().min(MAX_MOD_FACING_GOALS);
        out.u16(count as u16);
        for (actor, entry) in &list[..count] {
            out.u32(actor.0);
            entry.encode(out);
        }
    }

    pub fn decode_list(input: &mut ByteReader<'_>) -> Result<Vec<(SimId, Self)>, DecodeError> {
        let at = input.at();
        let count = usize::from(input.u16()?);
        if count > MAX_MOD_FACING_GOALS {
            return Err(input.invalid("mod facing goal count", at));
        }
        let mut out = Vec::with_capacity(count);
        for _ in 0..count {
            let actor_at = input.at();
            let actor = SimId(input.u32()?);
            if out.last().is_some_and(|(last, _)| *last >= actor) {
                return Err(input.invalid("mod facing goal order", actor_at));
            }
            out.push((actor, Self::decode(input)?));
        }
        Ok(out)
    }
}

/// Active arrival-facing goals keyed by actor `SimId.0`.
#[derive(Resource, Debug, Clone, Default)]
pub struct ModFacingGoals(pub BTreeMap<u32, FacingGoalEntry>);

impl ModFacingGoals {
    pub fn to_snapshot(&self) -> Vec<(SimId, FacingGoalEntry)> {
        self.0
            .iter()
            .take(MAX_MOD_FACING_GOALS)
            .map(|(&actor, &entry)| (SimId(actor), entry))
            .collect()
    }

    pub fn from_snapshot(list: &[(SimId, FacingGoalEntry)]) -> Self {
        Self(
            list.iter()
                .map(|&(actor, entry)| (actor.0, entry))
                .collect(),
        )
    }
}

/// Active deterministic `ForceLeap` ballistic arc tracked by the authority.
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
    pub defender_grip: WeaponGripStyle,
    pub mod_index: u16,
}

impl ForceLeapArc {
    pub fn encode(&self, out: &mut Writer) {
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

    pub fn decode(input: &mut ByteReader<'_>) -> Result<Self, DecodeError> {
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

    pub fn encode_list(list: &[Self], out: &mut Writer) {
        let count = list.len().min(MAX_FORCE_LEAPS);
        out.u16(count as u16);
        for arc in &list[..count] {
            arc.encode(out);
        }
    }

    pub fn decode_list(input: &mut ByteReader<'_>) -> Result<Vec<Self>, DecodeError> {
        let at = input.at();
        let count = usize::from(input.u16()?);
        if count > MAX_FORCE_LEAPS {
            return Err(input.invalid("force leaps count", at));
        }
        (0..count).map(|_| Self::decode(input)).collect()
    }
}

/// Active `ForceLeap` arcs keyed by actor `SimId.0`.
#[derive(Resource, Debug, Clone, Default)]
pub struct ActiveForceLeaps(pub BTreeMap<u32, ForceLeapArc>);

impl ActiveForceLeaps {
    pub fn from_snapshot(arcs: &[ForceLeapArc]) -> Self {
        Self(arcs.iter().map(|arc| (arc.actor.0, *arc)).collect())
    }

    pub fn to_snapshot(&self) -> Vec<ForceLeapArc> {
        self.0.values().copied().collect()
    }
}

/// Whether `object` uses a non-humanoid creature model.
#[inline]
pub fn creature_model(object: Option<&Object>) -> bool {
    object
        .and_then(|o| o.facts.as_deref())
        .is_some_and(|f| f.strike.is_some() || f.body.as_ref().is_some_and(|b| b.bulk.is_some()))
}

/// Converts a raw ABI entity identifier into `Option<SimId>`.
#[inline]
pub fn opt_sim_id(raw: u32) -> Option<SimId> {
    (raw != NO_ID).then_some(SimId(raw))
}

/// Whether `ps`'s legs are currently in a walk or run cycle (`BOTH_WALK1` or `is_run`).
#[inline]
pub fn walks_or_runs_motion(ps: &MotionState) -> bool {
    let legs = ps.legs.anim;
    legs == crate::motion::Anim::BOTH_WALK1 || crate::motion::is_run(legs)
}
