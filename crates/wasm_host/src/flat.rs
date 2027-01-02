//! The bytes of the hooks' flat values, as a guest reads and writes them.
//!
//! The host writes each value field by field, little-endian, at the field's
//! offset, into bytes that start as zero. A padding byte is therefore
//! always 0, and a guest that reads one reads the same byte on every peer.
//! Copying the struct's memory whole would copy padding bytes whose content
//! Rust does not define.

use std::mem::{offset_of, size_of};

use mod_abi::interact::{ActorRow, ActorsCtx};
use mod_abi::pilots::{
    ChoiceRow, ChoicesCtx, GuideRow, GuideWay, GuidesCtx, GunnerRow, GunnersCtx, Plan, PlanRow,
    PlansCtx, PreyRow,
};
use mod_abi::providers::{
    Deal, DetailRow, GoodRow, GroupRow, LookRow, PlaceRow, Reading, RowsCtx, SectorCtx, SectorPart,
    ShelfRow, TraderCtx, TravelRow, VisitCtx, Visited, Way,
};
use mod_abi::space::{NewObject, ShipFacts};
use mod_abi::vehicle::{
    Cast, ContactFacts, CraftDamageCtx, CraftFacts, CraftHarm, HandlingCtx, HandlingOut, NewCraft,
    PartFacts, PartRow, PartsCtx, SeatFacts,
};
use mod_abi::view_vehicle::{CraftCamera, ViewCraft, ViewLane, ViewPlace, ViewSeat, ViewSpace};
use mod_abi::wasm::{ComponentRowHeader, ComponentStep, StatusStep};
use mod_abi::{
    ActionCtx, AiSeen, AiView, CastCtx, CombatSheetView, CombatStepCtx, CombatantEntry, CompHeader,
    CompWriteHeader, ConsumableEntry, DamageCtx, DamageMod, DeliveryKind, EffectCmd, EffectCmds,
    ExtraDamageView, LastingView, MOST_EFFECT_CMDS, MOST_TACTIC_BIDS, ModSettingHeader,
    ModeChangeCtx, MotionCtx, MotionOut, MoveActor, MoveMod, OnHitView, RoundAnimResult,
    ScriptQueueHead, SimActorSummary, SimCmdAdvanceScriptAction, SimCmdApplyTempRoundMod,
    SimCmdCancelNavGoal, SimCmdDealCombatBlow, SimCmdEmitCombatLog, SimCmdEmitFloatingFeedback,
    SimCmdEmitModNotice, SimCmdFireScriptEvent, SimCmdForceLeap, SimCmdLayMine,
    SimCmdPlayCombatExchange, SimCmdRequestPause, SimCmdSetCombatUntil, SimCmdSetFighterTarget,
    SimCmdSetNavGoal, SimCmdStartCastPower, SimCmdSwitchWeaponSet, SimCmdUseConsumable, SourceKind,
    StatDelta, StatusEntry, StatusRequest, TacticBid, TacticBids, WeaponView,
};

/// A value the host writes into a guest's memory.
pub(crate) trait Put {
    /// The number of bytes the value takes.
    fn size(&self) -> usize;
    /// Writes the value into `out`, which is `size()` bytes long and all 0.
    fn put(&self, out: &mut [u8]);
}

/// A value the host reads back from a guest's memory.
pub(crate) trait Take: Sized {
    /// The value whose bytes start `bytes`.
    fn take(bytes: &[u8]) -> Self;
}

/// A value a hook fills in. `valid` is false when the guest wrote something
/// the host refuses. `settled` is the value held within the hook's bounds,
/// which the host keeps after a call that succeeded.
pub(crate) trait Output: Put + Take {
    fn valid(&self) -> bool {
        true
    }
    fn settled(self) -> Self {
        self
    }
}

macro_rules! numbers {
    ($($ty:ty),*) => {$(
        impl Put for $ty {
            fn size(&self) -> usize {
                size_of::<$ty>()
            }
            fn put(&self, out: &mut [u8]) {
                out.copy_from_slice(&self.to_le_bytes());
            }
        }
        impl Take for $ty {
            fn take(bytes: &[u8]) -> Self {
                let mut own = [0; size_of::<$ty>()];
                own.copy_from_slice(&bytes[..size_of::<$ty>()]);
                <$ty>::from_le_bytes(own)
            }
        }
    )*};
}

numbers!(u8, i8, u16, i16, u32, i32, u64, i64, f32, f64);

impl Put for SourceKind {
    fn size(&self) -> usize {
        1
    }
    fn put(&self, out: &mut [u8]) {
        out[0] = *self as u8;
    }
}

impl Put for DeliveryKind {
    fn size(&self) -> usize {
        1
    }
    fn put(&self, out: &mut [u8]) {
        out[0] = *self as u8;
    }
}

impl<T: Put> Put for [T] {
    fn size(&self) -> usize {
        self.iter().map(Put::size).sum()
    }
    fn put(&self, out: &mut [u8]) {
        let mut at = 0;
        for item in self {
            let size = item.size();
            item.put(&mut out[at..at + size]);
            at += size;
        }
    }
}

impl<T: Put, const N: usize> Put for [T; N] {
    fn size(&self) -> usize {
        self.as_slice().size()
    }
    fn put(&self, out: &mut [u8]) {
        self.as_slice().put(out);
    }
}

impl<T: Take + Copy + Default, const N: usize> Take for [T; N] {
    fn take(bytes: &[u8]) -> Self {
        let mut out = [T::default(); N];
        let size = size_of::<T>();
        for (at, item) in out.iter_mut().enumerate() {
            *item = T::take(&bytes[at * size..]);
        }
        out
    }
}

impl<T: Put + ?Sized> Put for &T {
    fn size(&self) -> usize {
        (**self).size()
    }
    fn put(&self, out: &mut [u8]) {
        (**self).put(out);
    }
}

/// Two values one after the other. The size of the first is a multiple of
/// the alignment of the second in every pair the hooks use, so the second
/// starts where the guest's `#[repr(C)]` view expects it.
impl<A: Put, B: Put> Put for (A, B) {
    fn size(&self) -> usize {
        self.0.size() + self.1.size()
    }
    fn put(&self, out: &mut [u8]) {
        let (first, second) = out.split_at_mut(self.0.size());
        self.0.put(first);
        self.1.put(second);
    }
}

impl<A: Take, B: Take> Take for (A, B) {
    fn take(bytes: &[u8]) -> Self {
        let first = A::take(bytes);
        (first, B::take(&bytes[size_of::<A>()..]))
    }
}

/// `Put` for a struct, field by field at each field's offset, and `Take`
/// as well for a struct the guest fills in.
macro_rules! flat {
    (put $ty:ident { $($field:ident),* }) => {
        impl Put for $ty {
            fn size(&self) -> usize {
                size_of::<$ty>()
            }
            fn put(&self, out: &mut [u8]) {
                $(
                    let at = offset_of!($ty, $field);
                    let size = self.$field.size();
                    self.$field.put(&mut out[at..at + size]);
                )*
            }
        }
    };
    ($ty:ident { $($field:ident),* }) => {
        flat!(put $ty { $($field),* });
        impl Take for $ty {
            fn take(bytes: &[u8]) -> Self {
                $ty {
                    $($field: Take::take(&bytes[offset_of!($ty, $field)..]),)*
                }
            }
        }
    };
}

flat!(put DamageCtx {
    now_ms,
    attacker,
    target,
    damage,
    spell,
    source,
    delivery,
    damage_type,
    lasting_count,
    comp_count,
    reserved,
    pad
});
flat!(put CompHeader { entity, comp_index, len });
flat!(CompWriteHeader {
    comp_index,
    len,
    op,
    pad
});
flat!(put ComponentStep { now_ms, dt_ms, comp_index, count, stride, reserved, pad });
flat!(ComponentRowHeader { entity, len, flags });
flat!(put CastCtx { now_ms, at, caster, target, caught, row, caught_count });
flat!(put AiSeen {
    id,
    distance_m,
    vitality_permille,
    spell_count,
    spells,
    spells_left_ms,
    statuses,
    foe
});
flat!(put StatusStep { now_ms, dt_ms, count });
flat!(put AiView { now_ms, me, target, seen_count, seen });
flat!(put MoveActor { id, saber_move, stance_set, style, inputs });
flat!(put ActionCtx { now_ms, inputs, actor, target, tag, payload_len, reserved });
flat!(LastingView {
    until,
    by,
    id,
    third,
    spell,
    amount,
    modifies,
    of
});
flat!(StatusRequest {
    duration_ms,
    spell,
    amount,
    modifies,
    of,
    wanted
});
flat!(DamageMod {
    scale_permille,
    status
});
flat!(StatDelta {
    vitality,
    force_points
});
flat!(EffectCmd {
    who,
    amount,
    duration_ms,
    id,
    kind,
    modifies,
    of,
    damage_type
});
flat!(EffectCmds { len, cmds });
flat!(TacticBid {
    score_permille,
    row,
    tag
});
flat!(TacticBids { len, bids });
flat!(MoveMod {
    damage_permille,
    swing_time_permille,
    block_cost_permille
});
flat!(put MotionCtx {
    struct_size,
    comp_offset,
    cc_flags,
    motion_flags,
    now_ms,
    mod_inputs,
    feat_mask,
    origin,
    velocity,
    view,
    ground_normal,
    takeoff_z,
    gravity,
    run_speed,
    dt_ms,
    entity,
    fp,
    max_fp,
    buttons,
    holds,
    grounded,
    forward,
    right,
    up,
    comp_count,
    pad
});
flat!(put MotionOut {
    struct_size,
    writes_offset,
    notices_offset,
    claim_priority,
    pad_hdr,
    accel,
    impulse,
    gravity_permille,
    air_accel_permille,
    max_speed_permille,
    flags,
    legs_anim,
    torso_anim,
    pad
});

impl Take for MotionOut {
    fn take(bytes: &[u8]) -> Self {
        let mut out = MotionOut::default();
        let raw_size = if bytes.len() >= 2 {
            usize::from(u16::take(bytes))
        } else {
            0
        };
        let limit = if raw_size == 0 {
            size_of::<MotionOut>()
        } else {
            raw_size.min(size_of::<MotionOut>())
        }
        .min(bytes.len());
        macro_rules! read_field {
            ($field:ident) => {
                let off = offset_of!(MotionOut, $field);
                let sz = size_of_val(&out.$field);
                if off + sz <= limit {
                    out.$field = Take::take(&bytes[off..]);
                }
            };
        }
        read_field!(struct_size);
        read_field!(writes_offset);
        read_field!(notices_offset);
        read_field!(claim_priority);
        read_field!(pad_hdr);
        read_field!(accel);
        read_field!(impulse);
        read_field!(gravity_permille);
        read_field!(air_accel_permille);
        read_field!(max_speed_permille);
        read_field!(flags);
        read_field!(legs_anim);
        read_field!(torso_anim);
        read_field!(pad);
        out
    }
}

/// The host writes an entry's slot and bearer. `reserved` stays 0 whatever
/// the entry holds.
impl Put for StatusEntry {
    fn size(&self) -> usize {
        size_of::<StatusEntry>()
    }
    fn put(&self, out: &mut [u8]) {
        let slot = offset_of!(StatusEntry, slot);
        self.slot
            .put(&mut out[slot..slot + size_of::<LastingView>()]);
        let bearer = offset_of!(StatusEntry, bearer);
        self.bearer.put(&mut out[bearer..bearer + 4]);
    }
}

impl Output for DamageMod {
    fn settled(self) -> Self {
        self.bounded()
    }
}

impl Output for MoveMod {
    fn settled(self) -> Self {
        self.bounded()
    }
}

impl Output for EffectCmds {
    fn valid(&self) -> bool {
        self.len as usize <= MOST_EFFECT_CMDS
    }
}

impl Output for TacticBids {
    fn valid(&self) -> bool {
        self.len as usize <= MOST_TACTIC_BIDS
    }
    fn settled(self) -> Self {
        self.bounded()
    }
}

impl Output for MotionOut {
    fn settled(self) -> Self {
        self.bounded()
    }
}

// ============================================================================
// Sim ABI v7 flat marshaling (PR 5.2)
// ============================================================================

flat!(put CombatStepCtx {
    now_ms,
    tick,
    dt_ms,
    flags,
    active_count,
    game,
    difficulty,
    friendly_fire,
    pad,
    party_damage_pct,
    enemy_damage_pct,
    pad2,
    conversations
});

flat!(put ModeChangeCtx {
    now_ms,
    tick,
    mod_index,
    is_active,
    game,
    flags
});

flat!(put CombatantEntry {
    entity_id,
    side_flags,
    faction,
    pad
});

flat!(put SimActorSummary {
    pos_m,
    vel_m,
    yaw_deg,
    personal_space_m,
    combat_until_ms,
    aware_at_ms,
    entity_id,
    target_id,
    hp,
    max_hp,
    fp,
    max_fp,
    actor_flags,
    cc_flags,
    main_range_m,
    off_range_m,
    npc_ai_style,
    faction,
    life,
    driver_seat,
    weapon_set_active,
    main_delivery,
    off_delivery,
    script_queue_len,
    weapon_wait_ms,
    reserved
});

flat!(put ExtraDamageView {
    damage_type,
    dice,
    die,
    bonus
});

flat!(put OnHitView {
    present,
    kind,
    chance,
    seconds,
    dc,
    param
});

flat!(put WeaponView {
    base_item,
    damage_types,
    range_m,
    extra_damage_types,
    versus_race,
    versus_attack,
    versus_damage,
    dice,
    die,
    bonus_dice,
    bonus_die,
    damage_bonus,
    attack_bonus,
    deflect,
    crit_threat,
    crit_mult,
    delivery,
    wield_number,
    enhancement,
    weapon_flags,
    weapon_flags_ext,
    targeting_rank,
    massive_dice,
    massive_die,
    massive_bonus,
    versus_damage_type,
    versus_dice,
    versus_die,
    pad,
    extras,
    on_hits,
    reserved
});

flat!(put CombatSheetView {
    immunity_mask,
    weapons,
    abilities,
    ability_mods,
    saves,
    defense,
    bab,
    shield_remaining,
    shield_damage_type_mask,
    tsl_form,
    attack_effect_mod,
    damage_effect_mod,
    force_resistance,
    classes,
    class_levels,
    damage_resist,
    damage_immunity_pct,
    level_total,
    size,
    race,
    good_evil,
    extra_attacks,
    armor_dex_cap,
    sneak_attack_dice,
    dual_strike_rank,
    close_combat_rank,
    twf_rank,
    superior_twf_rank,
    dueling_rank,
    sheet_flags,
    flanking_allies,
    threatened_by,
    weapon_master_level,
    mastery_mask,
    defense_base,
    defense_dex,
    defense_effects,
    shield_vulnerable_mask,
    shield_resist,
    shield_row,
    shield_until_ms,
    reserved
});

flat!(put ConsumableEntry {
    item_id,
    label_hash,
    spell_row,
    base_item,
    stack_count,
    kind,
    dc
});

flat!(put RoundAnimResult {
    swing_row,
    answer_row,
    hit_ms,
    round_kind,
    anim_phase,
    acting_remaining_ms,
    acting_row,
    pad
});

flat!(put ScriptQueueHead {
    target_id,
    target_pos,
    param_a,
    param_b,
    spell_or_feat_row,
    queue_len,
    kind,
    flags,
    pad,
    started_ms
});

flat!(put ModSettingHeader {
    kind,
    pad,
    int_or_bits,
    text_len,
    reserved
});

flat!(SimCmdDealCombatBlow {
    kind,
    flags,
    attacker,
    target,
    damage,
    roll_bonus,
    target_dc,
    damage_type,
    outcome,
    delivery,
    roll_d20,
    shield_drain,
    pad,
    reserved
});

flat!(SimCmdPlayCombatExchange {
    kind,
    flags,
    attacker,
    target,
    swing_row,
    answer_row,
    hit_ms,
    duration_ms,
    bolt_style,
    bolt_color,
    pad
});

flat!(SimCmdStartCastPower {
    kind,
    flags,
    caster,
    target,
    target_pos,
    spell_row,
    pad
});

flat!(SimCmdUseConsumable {
    kind,
    flags,
    actor,
    target,
    item_id,
    spell_row,
    pad
});

flat!(SimCmdLayMine {
    kind,
    flags,
    actor,
    item_id,
    point_m
});

flat!(SimCmdSetNavGoal {
    kind,
    flags,
    actor,
    target,
    point_m,
    range_m
});

flat!(SimCmdCancelNavGoal { kind, flags, actor });

flat!(SimCmdForceLeap {
    kind,
    flags,
    actor,
    target,
    range_m
});

flat!(SimCmdAdvanceScriptAction {
    kind,
    flags,
    actor,
    status,
    pad
});

flat!(SimCmdFireScriptEvent {
    kind,
    flags,
    actor,
    event_kind,
    spell_row,
    user_event_number,
    other,
    perception,
    pad
});

flat!(SimCmdSetFighterTarget {
    kind,
    flags,
    actor,
    target
});

flat!(SimCmdSetCombatUntil {
    kind,
    flags,
    actor,
    until_ms
});

flat!(SimCmdSwitchWeaponSet { kind, flags, actor });

flat!(SimCmdApplyTempRoundMod {
    kind,
    flags,
    actor,
    expires_ms,
    ac_delta,
    attack_delta,
    save_delta,
    shield_delta,
    damage_delta,
    attacks_delta,
    reserved
});

flat!(SimCmdEmitCombatLog {
    kind,
    flags,
    actor,
    target,
    strref_or_key,
    category,
    pad,
    args
});

flat!(SimCmdEmitFloatingFeedback {
    kind,
    flags,
    entity,
    strref_or_key,
    value,
    feedback_kind,
    pad
});

flat!(SimCmdRequestPause {
    kind,
    flags,
    reason_tag,
    caller_seat,
    pad
});

flat!(SimCmdEmitModNotice {
    kind,
    flags,
    seat,
    pad0,
    tag,
    payload_len,
    pad1
});

// The values of `kjk.vehicle@1`.

flat!(put HandlingCtx {
    model,
    msec,
    medium,
    buttons,
    translate,
    throttle,
    rotate,
    mass_kg,
    vel,
    top_speed,
    spin,
    boost_speed,
    gravity,
    numbers,
    thrust,
    turn,
    reserved,
    state
});
flat!(HandlingOut {
    accel,
    is_grounded,
    spin_accel,
    reserved,
    state
});
flat!(put Cast { fraction, normal });
flat!(CraftHarm { shield, hull, part });
flat!(put CraftDamageCtx {
    now_ms,
    tick,
    vehicle,
    weapon,
    damage_type,
    craft,
    attacker,
    gunner,
    side,
    part,
    shots,
    at_cm,
    shield_left,
    hull_left,
    part_left,
    harm,
    reserved
});

flat!(put PartsCtx {
    now_ms,
    tick,
    rows,
    reserved
});
flat!(put ActorsCtx {
    now_ms,
    tick,
    rows,
    dt_ms
});

flat!(put ActorRow {
    who,
    component,
    state,
    reserved
});

flat!(put PartRow {
    instance,
    part,
    craft,
    hook,
    pilot,
    since_ms,
    wait_ms,
    state,
    integrity,
    heat
});
flat!(put CraftFacts {
    vehicle,
    craft,
    cell,
    state,
    pilot,
    faction,
    target,
    at,
    turn,
    vel,
    hull,
    hull_most,
    shield,
    shield_most,
    sides,
    sensors_m,
    signature,
    parts,
    seats
});
flat!(put PartFacts {
    instance,
    part,
    hardpoint,
    integrity,
    heat,
    wait_ms,
    state
});
flat!(put SeatFacts {
    seat,
    occupant,
    state,
    crew_skill,
    unused
});
flat!(put ShipFacts {
    system,
    near,
    site,
    goal,
    near_km,
    craft,
    journey,
    left_ms
});
flat!(put ViewSeat {
    vehicle,
    seat,
    craft,
    nth,
    state,
    target,
    lock,
    sensors_m,
    speed,
    top_speed,
    pips
});
flat!(put ViewCraft {
    vehicle,
    craft,
    level,
    state,
    at,
    turn,
    vel,
    reach_m,
    hull,
    shield,
    sides
});
flat!(put ViewSpace {
    ship,
    at_km,
    galaxy_ms,
    has_place,
    reserved
});
flat!(put ViewPlace {
    place,
    system,
    parent,
    at_km,
    radius_km,
    kind,
    state
});
flat!(put ViewLane { lane, from, to, danger, is_one_way });
flat!(CraftCamera {
    at,
    look,
    roll,
    fov,
    blend,
    axes
});
flat!(put ContactFacts {
    vehicle,
    craft,
    level,
    age_ms,
    is_enemy,
    at,
    vel,
    strength,
    hull
});
flat!(put PlansCtx {
    now_ms,
    tick,
    rows,
    reserved
});
flat!(put PlanRow {
    pilot,
    craft,
    planner,
    order,
    order_target,
    order_at,
    leader,
    target,
    state,
    hull,
    strength,
    plan,
    since_ms
});
flat!(Plan {
    plan,
    target,
    at,
    reserved
});
flat!(put ChoicesCtx { rows, reserved });
flat!(put ChoiceRow {
    pilot,
    choices,
    now,
    hull,
    odds,
    speed,
    state
});
flat!(put GunnersCtx { rows, prey });
flat!(put GunnerRow {
    gunner,
    policy,
    craft,
    now,
    first,
    count,
    reserved
});
flat!(put PreyRow {
    craft,
    far_share,
    hull_share,
    attacks_us
});
flat!(put GuidesCtx { now_ms, msec, rows });
flat!(put GuideRow {
    guidance,
    missile,
    guide,
    shooter,
    target,
    age_ms,
    to,
    vel,
    target_vel,
    turn_deg_s,
    seeker_deg
});
flat!(GuideWay { way, is_lost });
flat!(put RowsCtx { rows, reserved });
flat!(put LookRow {
    own_vehicle,
    other_vehicle,
    own,
    other,
    sensors_m,
    signature,
    at,
    since_ms,
    level_before,
    scan_before_ms,
    level,
    scan_ms,
    state,
    reserved
});
flat!(Reading { level, scan_ms });
flat!(put DetailRow {
    vehicle,
    craft,
    far_m,
    state,
    rank
});
flat!(Way {
    number,
    place,
    refusal,
    charge_ms,
    way_ms,
    stages
});
flat!(put TravelRow {
    ship,
    system,
    place,
    place_system,
    lane,
    near,
    galaxy_ms,
    near_m,
    what,
    nth,
    of,
    ships,
    light_years,
    drive,
    chance,
    reserved,
    so_far
});
flat!(put GoodRow {
    market,
    place,
    system,
    good,
    galaxy_ms,
    cost,
    so_far,
    most,
    per_hour
});
flat!(Deal {
    to,
    good,
    units,
    reserved
});
flat!(put TraderCtx {
    work,
    place,
    galaxy_ms,
    credits,
    cargo,
    cargo_units,
    hold,
    here,
    places,
    shelves,
    stay_s,
    so_far
});
flat!(put PlaceRow {
    place,
    first,
    count,
    way_s,
    reserved
});
flat!(put ShelfRow {
    good,
    stock,
    most,
    price
});
flat!(put VisitCtx {
    place,
    system,
    encounter,
    galaxy_ms,
    seed,
    times,
    groups
});
flat!(GroupRow {
    ship,
    pilot,
    formation,
    at,
    facing_deg,
    after_s,
    hull,
    count,
    side,
    adrift,
    faction,
    attacks
});
flat!(Visited {
    encounter,
    how,
    groups
});
flat!(put SectorCtx {
    galaxy,
    generator,
    version,
    seed,
    sector,
    cursor
});
flat!(SectorPart {
    cursor,
    bytes,
    more
});
flat!(NewObject {
    object,
    near,
    key,
    at,
    vel,
    turn_deg,
    stays_ms
});
flat!(NewCraft {
    vehicle,
    pilot,
    near,
    key,
    faction,
    turn_deg,
    at,
    reserved
});
