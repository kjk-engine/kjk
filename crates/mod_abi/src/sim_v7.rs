//! Sim ABI v7 flat types, flags, and command structs (`docs/WASM.md`, PR 5.2).
//!
//! Every struct here is `#[repr(C)]` with explicit padding, fixed-size integers
//! and floats, and compile-time size/alignment assertions so `wasm32` guests
//! and 64-bit hosts share the exact byte layout.

use core::mem::{align_of, size_of};

/// Flag bits in [`CombatStepCtx::flags`].
///
/// The host never runs `kjk_combat_tick` while the game is paused, while a
/// conversation or cutscene holds the world, or during a minigame or a game
/// of pazaak. A tick therefore has no flags for those states. Bits 1, 3 and
/// 4 stay unused so that a later version can add flags without moving
/// these.
pub mod combat_ctx_flags {
    /// Set while the party is in combat.
    pub const IN_COMBAT: u32 = 1 << 0;
    /// Set while the leader travels without the rest of the party.
    pub const SOLO: u32 = 1 << 2;
    /// Set on the step in which a player opened, unlocked or bashed a door.
    /// K1 delays its Enemy Sighted and Mine Sighted pauses for 5 seconds
    /// after the player uses, locks or bashes a door.
    pub const DOOR_USED: u32 = 1 << 3;
}

/// Flag bits in [`ModeChangeCtx::flags`].
pub mod mode_change_flags {
    /// Set when the mode is active as the world starts: a mod that is not
    /// switchable, or a switchable mod the profile turned on before the
    /// first step. It is clear for a switch made later in the session.
    pub const INITIAL: u32 = 1 << 0;
    /// Set when the mode switch occurred during a tactical pause.
    pub const PAUSED: u32 = 1 << 1;
}

/// Side and state classification bits in [`CombatantEntry::side_flags`].
pub mod combatant_flags {
    pub const PARTY: u16 = 1 << 0;
    pub const HOSTILE: u16 = 1 << 1;
    pub const NEUTRAL: u16 = 1 << 2;
    pub const ALIVE: u16 = 1 << 3;
    pub const DOWNED: u16 = 1 << 4;
    pub const IN_COMBAT: u16 = 1 << 5;
    /// A seat's commands move this character. It is the seat's own
    /// character, or the companion who leads the party in its place. While a
    /// companion leads, the seat's own character does not carry this flag.
    pub const PLAYER_CONTROLLED: u16 = 1 << 6;
    /// The character lies unconscious on the ground (`kjk.interact@1`).
    pub const UNCONSCIOUS: u16 = 1 << 7;
}

/// Actor state flags in [`SimActorSummary::actor_flags`].
pub mod actor_flags {
    pub const ALIVE: u32 = 1 << 0;
    pub const DOWNED: u32 = 1 << 1;
    pub const DEAD: u32 = 1 << 2;
    pub const BEAST: u32 = 1 << 3;
    pub const DROID: u32 = 1 << 4;
    pub const PLOT: u32 = 1 << 5;
    pub const MIN_ONE_HP: u32 = 1 << 6;
    pub const IN_PARTY: u32 = 1 << 7;
    pub const SOLO: u32 = 1 << 8;
    pub const BOSS: u32 = 1 << 9;
    pub const IN_CONVERSATION: u32 = 1 << 10;
    pub const STEALTH: u32 = 1 << 11;
    pub const MOVING: u32 = 1 << 12;
    pub const GROUNDED: u32 = 1 << 13;
    pub const HOSTILE_TO_PARTY: u32 = 1 << 14;
    pub const SHIELD_ACTIVE: u32 = 1 << 15;
    /// Controlling seat sent manual movement input (WASD / stick) on this tick.
    pub const MANUAL_MOVE: u32 = 1 << 16;
    /// The actor is in the party while the player restrict mode is on: the
    /// envirosuit on K1's Manaan sea floor, the space suit on the Leviathan
    /// and TSL's Peragus asteroid walk. Both games then give the party no
    /// attack, no Force power, no combat feat and no item but plot items.
    pub const RESTRICTED: u32 = 1 << 17;
    /// A bashable door or attackable placeable (`Object` without `Fighting`).
    /// Never listed in `list_active_combatants`, so Enemy Sighted and companion
    /// auto-aggro ignore it, while explicit Bash / Attack / Feat orders resolve
    /// rounds against it through the object bashing pipeline.
    pub const OBJECT_TARGET: u32 = 1 << 18;
    /// The character lies unconscious on the ground (`kjk.interact@1`).
    pub const UNCONSCIOUS: u32 = 1 << 19;
    /// An interaction of a mod holds the character (`kjk.interact@1`).
    pub const HELD: u32 = 1 << 20;
}

/// Crowd-control condition bits in [`SimActorSummary::cc_flags`].
pub mod cc_flags {
    pub const STUNNED: u32 = 1 << 0;
    pub const PARALYZED: u32 = 1 << 1;
    pub const FEAR: u32 = 1 << 2;
    pub const SLEEP: u32 = 1 << 3;
    pub const WHIRLWIND: u32 = 1 << 4;
    pub const CHOKE: u32 = 1 << 5;
    pub const FLOORED: u32 = 1 << 6;
    pub const GRIPPED: u32 = 1 << 7;
    pub const BLIND: u32 = 1 << 8;
    pub const CONFUSED: u32 = 1 << 9;
    pub const SLOWED: u32 = 1 << 10;
}

/// Weapon boolean flags in [`WeaponView::weapon_flags`].
pub mod weapon_flags {
    /// Set when the hand holds a weapon. Every other field is 0 without it.
    pub const PRESENT: u8 = 1 << 0;
    /// Set for a weapon that counts as balanced in the off hand: a small
    /// weapon (`baseitems.2da` `weaponsize` 1 or 2) or a double weapon.
    pub const BALANCED: u8 = 1 << 1;
    /// Set for a double weapon (`weaponwield` 3), such as a double-bladed
    /// lightsaber or a quarterstaff. The attack rolls treat it as its own
    /// off-hand weapon.
    pub const DOUBLE: u8 = 1 << 2;
    pub const ONE_HANDED: u8 = 1 << 3;
    pub const PROFICIENT: u8 = 1 << 4;
    pub const FOCUS: u8 = 1 << 5;
    pub const SPECIALIZATION: u8 = 1 << 6;
    /// Set when the weapon has the Keen property. [`WeaponView::crit_threat`]
    /// already includes the doubled threat range.
    pub const KEEN: u8 = 1 << 7;
}

/// Extended weapon flags in [`WeaponView::weapon_flags_ext`].
pub mod weapon_flags_ext {
    /// Low 2 bits store Superior Weapon Focus rank (`0..=3`).
    pub const SUPERIOR_FOCUS_MASK: u8 = 0x03;
    pub const RANGED: u8 = 1 << 2;
    pub const LIGHTSABER: u8 = 1 << 3;
    pub const UNARMED: u8 = 1 << 4;
    /// Set when the weapon has a bonus against one kind of foe. The
    /// `versus_*` fields of [`WeaponView`] describe it.
    pub const VERSUS: u8 = 1 << 5;
}

/// Sheet boolean flags in [`CombatSheetView::sheet_flags`].
pub mod sheet_flags {
    pub const FINESSE_LIGHTSABER: u16 = 1 << 0;
    pub const FINESSE_MELEE: u16 = 1 << 1;
    pub const WEAPON_FINESSE_VALID: u16 = 1 << 2;
    pub const STEALTH_ACTIVE: u16 = 1 << 3;
    pub const FLANKED: u16 = 1 << 4;
    pub const THREATENED: u16 = 1 << 5;
    pub const TSL: u16 = 1 << 6;
    pub const EVASION: u16 = 1 << 7;
    pub const UNCANNY_DODGE: u16 = 1 << 8;
    pub const ASSURED_HIT: u16 = 1 << 9;
    /// Set when the character's energy shield is up and has no limit on
    /// its points (`forceshields.2da` `amount` 0).
    /// [`CombatSheetView::shield_remaining`] is then 0.
    pub const SHIELD_ENDLESS: u16 = 1 << 10;
    /// Set when a test run made the character mighty (`--mighty`). The
    /// engine multiplies the damage of the character's blows. In KOTOR 2,
    /// the character's attacks also have the highest chance to hit, so a
    /// mod's own attack roll should hit on every roll but a natural 1.
    pub const MIGHTY: u16 = 1 << 11;
}

/// Relation codes returned by `"kjk_sim".check_relation`.
pub mod relation {
    pub const ITSELF: i32 = 0;
    pub const PARTY: i32 = 1;
    pub const HOSTILE: i32 = 2;
    pub const OUTSIDER: i32 = 3;
}

/// Consumable categories for `query_inventory_consumables`.
pub mod consumable_kind {
    pub const ALL: u8 = 0;
    pub const MEDPAC: u8 = 1;
    pub const STIM: u8 = 2;
    pub const SHIELD: u8 = 3;
    pub const GRENADE: u8 = 4;
    pub const REPAIR_KIT: u8 = 5;
    pub const ANTIDOTE: u8 = 6;
    pub const MINE: u8 = 7;
}

/// Action kinds in [`ScriptQueueHead::kind`].
pub mod script_action_kind {
    pub const NONE: u8 = 0;
    pub const ATTACK: u8 = 1;
    pub const TALENT_POWER: u8 = 2;
    pub const TALENT_FEAT: u8 = 3;
    pub const CAST: u8 = 4;
    pub const MOVE: u8 = 5;
    pub const SWITCH_WEAPONS: u8 = 6;
    pub const USE_OBJECT: u8 = 7;
    pub const DOOR: u8 = 8;
    pub const OTHER: u8 = 9;
}

/// Flag bits in [`ScriptQueueHead::flags`].
pub mod script_queue_flags {
    pub const IS_ATTACK: u8 = 1 << 0;
    pub const IS_TALENT: u8 = 1 << 1;
    pub const IS_CAST: u8 = 1 << 2;
    pub const IS_MOVE: u8 = 1 << 3;
    pub const IS_SWITCH_WEAPONS: u8 = 1 << 4;
    pub const PASSIVE: u8 = 1 << 5;
    pub const RUN: u8 = 1 << 6;
    pub const STARTED: u8 = 1 << 7;
}

/// Typed mod setting kinds in [`ModSettingHeader::kind`].
pub mod mod_setting_kind {
    pub const BOOL: u8 = 0;
    pub const INT: u8 = 1;
    pub const FLOAT: u8 = 2;
    pub const STRING: u8 = 3;
    pub const CHOICE: u8 = 4;
}

/// Command kind tags for `"kjk_sim".emit_sim_cmd`.
pub mod sim_cmd {
    pub const DEAL_COMBAT_BLOW: u16 = 1;
    pub const PLAY_COMBAT_EXCHANGE: u16 = 2;
    pub const START_CAST_POWER: u16 = 3;
    pub const USE_CONSUMABLE: u16 = 4;
    pub const SET_NAV_GOAL: u16 = 5;
    pub const CANCEL_NAV_GOAL: u16 = 6;
    pub const FORCE_LEAP: u16 = 7;
    pub const ADVANCE_SCRIPT_ACTION: u16 = 8;
    pub const FIRE_SCRIPT_EVENT: u16 = 9;
    pub const SET_FIGHTER_TARGET: u16 = 10;
    pub const SET_COMBAT_UNTIL: u16 = 11;
    pub const SWITCH_WEAPON_SET: u16 = 12;
    pub const APPLY_TEMP_ROUND_MOD: u16 = 13;
    pub const EMIT_COMBAT_LOG: u16 = 14;
    pub const EMIT_FLOATING_FEEDBACK: u16 = 15;
    pub const REQUEST_PAUSE: u16 = 16;
    pub const EMIT_MOD_NOTICE: u16 = 17;
    pub const LAY_MINE: u16 = 18;
}

/// Wire tag, flags, length, and codec for the fixed 14-byte `use_consumable`
/// `Action::Mod` payload shared by `items.combat` mods and `combat_rtwp_types`.
pub mod use_consumable_action {
    /// Fixed input tag (`14`) carrying exact `item_id` and `actor`.
    pub const TAG: u16 = 14;
    /// Byte length of the fixed `use_consumable` payload.
    pub const LEN: usize = 14;
    /// Flag bit marking a combat consumable used from the inventory screen.
    pub const FREE: u8 = 1 << 0;

    /// Encodes `(kind, flags, target, item_id, actor)` into the 14-byte wire payload.
    #[inline]
    pub const fn encode(kind: u8, flags: u8, target: u32, item_id: u32, actor: u32) -> [u8; LEN] {
        let t = target.to_le_bytes();
        let i = item_id.to_le_bytes();
        let a = actor.to_le_bytes();
        [
            kind, flags, t[0], t[1], t[2], t[3], i[0], i[1], i[2], i[3], a[0], a[1], a[2], a[3],
        ]
    }

    /// Decodes a 14-byte `use_consumable` wire payload into
    /// `(kind, flags, target, item_id, actor)`.
    #[inline]
    pub fn decode(payload: &[u8]) -> Option<(u8, u8, u32, u32, u32)> {
        if payload.len() != LEN {
            return None;
        }
        let target = u32::from_le_bytes([payload[2], payload[3], payload[4], payload[5]]);
        let item_id = u32::from_le_bytes([payload[6], payload[7], payload[8], payload[9]]);
        let actor = u32::from_le_bytes([payload[10], payload[11], payload[12], payload[13]]);
        Some((payload[0], payload[1], target, item_id, actor))
    }
}

/// Flags for [`SimCmdDealCombatBlow::flags`].
pub mod blow_flags {
    pub const WEAPON_LIKE: u16 = 1 << 0;
    pub const TRIGGERS_SHIELDS: u16 = 1 << 1;
    pub const STAGES_DEATH: u16 = 1 << 2;
    pub const SCALES_DIFFICULTY: u16 = 1 << 3;
    pub const CRIT_CONFIRMED: u16 = 1 << 4;
    pub const SNEAK_APPLIED: u16 = 1 << 5;
    /// Set when the mod already applied the target's damage immunities,
    /// damage resistances and energy shield to `damage`
    /// (`docs/rtwp-cleanroom-spec.md` section 4.5, steps 1 to 4). The host
    /// then skips those steps, deals `damage` as given, and takes
    /// [`SimCmdDealCombatBlow::shield_drain`] points off the target's energy
    /// shield. Without this flag the host applies the target's immunities,
    /// resistances and shield itself, and ignores `shield_drain`. The
    /// options' damage multipliers follow [`SCALES_DIFFICULTY`] either way.
    /// The combat sheet does not show a battle stim's extra vitality or
    /// the damage that Force Aura, Force Shield and Force Armor prevent, so
    /// the host still applies those two to every blow.
    pub const MITIGATED: u16 = 1 << 6;
    /// Set when this blow is attack index 0 of a Classic combat round (used to
    /// gate first-attack riders such as Assassin Protocol and unarmed knockback).
    pub const FIRST_ATTACK: u16 = 1 << 7;
    /// Set when this blow was made with the off-hand weapon.
    pub const OFF_HAND: u16 = 1 << 8;
    /// Set when the blow is no attack for anybody but its target. Nobody enters combat because of
    /// it, and nobody hears the target shout for help.
    pub const SILENT: u16 = 1 << 9;
}

/// Flags for [`SimCmdPlayCombatExchange::flags`].
pub mod exchange_flags {
    pub const RANGED_BOLT: u16 = 1 << 0;
    pub const ANSWER_GUARD: u16 = 1 << 1;
    pub const ANSWER_HURT: u16 = 1 << 2;
    /// A deflected blaster bolt was reflected back into the shooter's chest
    /// (as opposed to harmlessly deflected off to the side).
    pub const REFLECTED: u16 = 1 << 4;
}

/// Flags for [`SimCmdStartCastPower::flags`].
pub mod cast_flags {
    pub const AT_POINT: u16 = 1 << 0;
    pub const CHEAT_FREE: u16 = 1 << 1;
}

/// Flags for [`SimCmdUseConsumable::flags`].
pub mod consumable_flags {
    pub const FREE_ACTION: u16 = 1 << 0;
}

/// Flags for [`SimCmdLayMine::flags`].
pub mod lay_mine_flags {
    /// Place the mine at [`SimCmdLayMine::point_m`] instead of at the actor's feet.
    pub const AT_POINT: u16 = 1 << 0;
}

/// Flags for [`SimCmdSetNavGoal::flags`].
pub mod nav_flags {
    pub const RUN: u16 = 1 << 0;
    pub const FACE_TARGET: u16 = 1 << 1;
    pub const USE_TARGET_ENTITY: u16 = 1 << 2;
}

/// Status codes for [`SimCmdAdvanceScriptAction::status`].
pub mod advance_status {
    pub const COMPLETED: u8 = 0;
    pub const FAILED: u8 = 1;
    pub const CLEAR_ALL: u8 = 2;
}

/// Script event kinds for [`SimCmdFireScriptEvent::event_kind`].
pub mod script_event_kind {
    /// `OnCombatRoundEnd`. The actor's own round timer restarts when the
    /// event fires, so the game raises no second end-of-round event for
    /// the same actor until a full combat round has passed.
    pub const END_ROUND: u16 = 1;
    /// `OnPhysicalAttacked`. `other` is the attacker
    /// (`GetLastAttacker`).
    pub const PHYSICAL_ATTACKED: u16 = 2;
    pub const HEARTBEAT: u16 = 3;
    /// `OnUserDefined` with `user_event_number`.
    pub const USER_DEFINED: u16 = 4;
    /// `OnDamaged`. `other` is the character who dealt the damage
    /// (`GetLastDamager`).
    pub const DAMAGED: u16 = 5;
    /// `OnSpellCastAt`. `other` is the caster (`GetLastSpellCaster`),
    /// `spell_row` the `spells.2da` row (`GetLastSpell`), and the
    /// [`script_event_flags::HARMFUL`] flag says whether the power was
    /// harmful (`GetLastSpellHarmful`).
    pub const SPELL_CAST_AT: u16 = 6;
    /// `OnPerception`. `other` is the perceived object
    /// (`GetLastPerceived`) and `perception` says how it was perceived.
    pub const PERCEIVE: u16 = 7;
}

/// Flags for [`SimCmdFireScriptEvent::flags`].
pub mod script_event_flags {
    /// The power of a [`super::script_event_kind::SPELL_CAST_AT`] event was
    /// harmful. The target then also counts `other` as its last hostile
    /// actor.
    pub const HARMFUL: u16 = 1 << 0;
}

/// How a [`script_event_kind::PERCEIVE`] event perceived its object, for
/// [`SimCmdFireScriptEvent::perception`]. The values match the game's own
/// perception events.
pub mod perception_kind {
    pub const SEEN: u8 = 1;
    pub const VANISHED: u8 = 2;
    pub const HEARD: u8 = 3;
    pub const INAUDIBLE: u8 = 4;
}

/// Flags for [`SimCmdApplyTempRoundMod::flags`].
pub mod temp_mod_flags {
    /// Interpret `expires_ms` as a relative duration in milliseconds from `now_ms`.
    pub const DURATION_MS: u16 = 1 << 0;
    /// Stun the actor until expiry.
    pub const STUN: u16 = 1 << 1;
    /// Knock the actor down until expiry.
    pub const KNOCKDOWN: u16 = 1 << 2;
    /// Frighten the actor until expiry. A stun in the same command takes
    /// the place of the fear.
    pub const FEAR: u16 = 1 << 3;
}

/// Categories for [`SimCmdEmitCombatLog::category`].
pub mod combat_log_category {
    pub const ATTACK: u16 = 0;
    pub const DAMAGE: u16 = 1;
    pub const SAVE: u16 = 2;
    pub const DEFLECT: u16 = 3;
    pub const SHIELD: u16 = 4;
    pub const STATUS: u16 = 5;
    pub const SYSTEM: u16 = 6;
}

/// Kinds for [`SimCmdEmitFloatingFeedback::feedback_kind`].
pub mod feedback_kind {
    pub const STRREF: u16 = 0;
    pub const MISS: u16 = 1;
    pub const DODGED: u16 = 2;
    pub const PARRY: u16 = 3;
    pub const DEFLECT: u16 = 4;
    pub const CRIT: u16 = 5;
    pub const IMMUNITY: u16 = 6;
    pub const SAVED: u16 = 7;
    pub const RESISTED: u16 = 8;
}

/// Flags for [`SimCmdRequestPause::flags`].
pub mod pause_flags {
    /// Override an existing pause caller if already paused.
    pub const FORCE: u16 = 1 << 0;
    /// Clear the active pause instead of requesting one.
    pub const RESUME: u16 = 1 << 1;
}

/// Reserved `ModNotice::tag` values emitted by the host when forwarding
/// structured ABI v7 combat logs, floating feedback, and autopause reasons.
pub const MOD_NOTICE_TAG_COMBAT_LOG: u16 = 0xFF01;
pub const MOD_NOTICE_TAG_FLOATING_FEEDBACK: u16 = 0xFF02;
pub const MOD_NOTICE_TAG_PAUSE_REASON: u16 = 0xFF03;

/// Input header passed to `kjk_combat_tick(ctx_ptr, dt_ms)` (40 bytes, align 8).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CombatStepCtx {
    pub now_ms: u64,
    pub tick: u64,
    pub dt_ms: u32,
    pub flags: u32,
    pub active_count: u16,
    /// 0 for KOTOR, 1 for KOTOR 2.
    pub game: u8,
    /// The difficulty the party's damage setting matches: 0 for easy (75%
    /// or less), 1 for normal, 2 for difficult (150% or more).
    /// `party_damage_pct` has the exact value.
    pub difficulty: u8,
    /// 0 when friendly fire is off, 1 when only area attacks hit allies,
    /// 2 when every attack can hit allies.
    pub friendly_fire: u8,
    pub pad: u8,
    /// The options' "Damage taken by party" setting, in percent of the
    /// normal damage. A blow with `blow_flags::SCALES_DIFFICULTY` that hits
    /// a party member is scaled by this value.
    pub party_damage_pct: u16,
    /// The options' "Damage taken by enemies" setting, in percent of the
    /// normal damage. A blow with `blow_flags::SCALES_DIFFICULTY` that hits
    /// a character outside the party is scaled by this value.
    pub enemy_damage_pct: u16,
    pub pad2: u16,
    /// How many conversations have started in this game so far. The count
    /// grows by one each time a conversation or a bark starts, and it is
    /// saved with the game. The host does not run the combat step while a
    /// conversation holds the world, so a mod that must react to a
    /// conversation compares this count with the one it saw on its last
    /// step.
    pub conversations: u32,
}

/// Input header passed to `kjk_on_mode_change(ctx_ptr, is_active)` (24 bytes, align 8).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ModeChangeCtx {
    pub now_ms: u64,
    pub tick: u64,
    pub mod_index: u16,
    pub is_active: u8,
    pub game: u8,
    pub flags: u32,
}

/// One entry returned by `list_active_combatants` (8 bytes, align 4).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CombatantEntry {
    pub entity_id: u32,
    pub side_flags: u16,
    pub faction: u8,
    pub pad: u8,
}

/// Actor state summary returned by `read_actor_summary` (112 bytes, align 8).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SimActorSummary {
    pub pos_m: [f32; 3],
    pub vel_m: [f32; 3],
    pub yaw_deg: f32,
    pub personal_space_m: f32,
    pub combat_until_ms: u64,
    pub aware_at_ms: u64,
    pub entity_id: u32,
    pub target_id: u32,
    pub hp: i32,
    pub max_hp: i32,
    pub fp: i32,
    pub max_fp: i32,
    pub actor_flags: u32,
    pub cc_flags: u32,
    pub main_range_m: f32,
    pub off_range_m: f32,
    pub npc_ai_style: i32,
    pub faction: u8,
    pub life: u8,
    pub driver_seat: u8,
    pub weapon_set_active: u8,
    pub main_delivery: u8,
    pub off_delivery: u8,
    pub script_queue_len: u16,
    pub weapon_wait_ms: i32,
    pub reserved: u64,
}

/// Extra damage of another type that a weapon adds to each hit, inside
/// [`WeaponView::extras`] (4 bytes, align 1). An unused slot has `dice`,
/// `die` and `bonus` all 0.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ExtraDamageView {
    /// The damage type, a `DAMAGE_TYPE_*` bit index.
    pub damage_type: u8,
    pub dice: u8,
    pub die: u8,
    pub bonus: i8,
}

/// An on-hit property of a weapon (`iprp_onhit.2da`), inside
/// [`WeaponView::on_hits`] (6 bytes, align 1).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct OnHitView {
    /// 1 when the slot holds an on-hit property, 0 for an unused slot.
    pub present: u8,
    /// The `iprp_onhit.2da` row: 0 sleep, 1 stun, 2 paralyze, 3 confusion,
    /// 4 fear, 5 slow, 6 ability drain, and so on.
    pub kind: u8,
    /// The chance in percent that a hit triggers it.
    pub chance: u8,
    /// How long the effect lasts, in seconds.
    pub seconds: u8,
    /// The saving throw's DC.
    pub dc: u8,
    /// The property's parameter, such as the drained ability.
    pub param: u8,
}

/// One weapon slot inside [`CombatSheetView`] (64 bytes, align 4).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct WeaponView {
    pub base_item: u16,
    /// The weapon's own damage types (`baseitems.2da` `damageflags`), as
    /// `DAMAGE_TYPE_*` bits.
    pub damage_types: u16,
    /// How far the weapon reaches, in metres.
    pub range_m: f32,
    /// The damage types of every slot in `extras`, as bits.
    pub extra_damage_types: u16,
    /// The foe the weapon's versus bonus applies to: a race row, 128 plus
    /// a side, or 192 plus a creature type. Only valid with
    /// `weapon_flags_ext::VERSUS`.
    pub versus_race: u8,
    pub versus_attack: i8,
    pub versus_damage: i8,
    pub dice: u8,
    pub die: u8,
    pub bonus_dice: u8,
    pub bonus_die: u8,
    pub damage_bonus: i8,
    pub attack_bonus: i8,
    pub deflect: i8,
    /// How many die faces threaten a critical hit (1 for a natural 20, 2
    /// for 19 and 20), with Keen already applied.
    pub crit_threat: u8,
    pub crit_mult: u8,
    pub delivery: u8,
    pub wield_number: u8,
    pub enhancement: u8,
    pub weapon_flags: u8,
    pub weapon_flags_ext: u8,
    pub targeting_rank: u8,
    /// Massive Criticals: damage a critical hit adds, not multiplied.
    pub massive_dice: u8,
    pub massive_die: u8,
    pub massive_bonus: u8,
    /// The damage type of the versus bonus, a `DAMAGE_TYPE_*` bit index.
    pub versus_damage_type: u8,
    /// The dice of the versus damage bonus, besides `versus_damage`.
    pub versus_dice: u8,
    pub versus_die: u8,
    pub pad: [u8; 2],
    pub extras: [ExtraDamageView; 3],
    pub on_hits: [OnHitView; 2],
    pub reserved: u32,
}

/// Complete combat character sheet returned by `read_combat_sheet` (248 bytes, align 8).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CombatSheetView {
    /// `IMMUNITY_TYPE_*` bits: the immunities of the character's items and
    /// of the effects running on it.
    pub immunity_mask: u64,
    pub weapons: [WeaponView; 2],
    pub abilities: [u8; 6],
    pub ability_mods: [i8; 6],
    pub saves: [i16; 3],
    pub defense: i16,
    pub bab: u16,
    /// The points left in the character's energy shield, 0 when no shield
    /// is up or the shield has no limit (`sheet_flags::SHIELD_ENDLESS`).
    pub shield_remaining: u16,
    /// The damage types the shield absorbs, as `DAMAGE_TYPE_*` bits.
    pub shield_damage_type_mask: u16,
    /// The TSL form in use, a `spells.2da` row from 258 to 268, or 0 for
    /// none. KOTOR 2 allows one form at a time, a lightsaber form or a
    /// Force form.
    pub tsl_form: u16,
    /// The attack modifier from the effects running on the character: its
    /// lasting attack bonuses and penalties, a battle stim's bonus and
    /// Slow's penalty. It is not part of any weapon's `attack_bonus`.
    pub attack_effect_mod: i16,
    /// The damage modifier from the lasting effects running on the
    /// character. Each weapon's `damage_bonus` already includes it, so a
    /// mod adds one or the other to a blow, never both.
    pub damage_effect_mod: i16,
    pub force_resistance: u16,
    pub classes: [u8; 3],
    pub class_levels: [u8; 3],
    pub damage_resist: [u8; 13],
    pub damage_immunity_pct: [i8; 13],
    pub level_total: u8,
    /// The creature's size, a `CREATURE_SIZE_*` value (3 for medium).
    pub size: u8,
    pub race: u8,
    pub good_evil: u8,
    pub extra_attacks: u8,
    pub armor_dex_cap: u8,
    pub sneak_attack_dice: u8,
    pub dual_strike_rank: u8,
    pub close_combat_rank: u8,
    pub twf_rank: u8,
    pub superior_twf_rank: u8,
    pub dueling_rank: u8,
    pub sheet_flags: u16,
    pub flanking_allies: u8,
    pub threatened_by: u8,
    pub weapon_master_level: u8,
    pub mastery_mask: u8,
    pub defense_base: i16,
    pub defense_dex: i16,
    pub defense_effects: i16,
    /// The damage types that drain the shield twice as fast
    /// (`forceshields.2da` `vulnerflags`), as `DAMAGE_TYPE_*` bits.
    pub shield_vulnerable_mask: u16,
    /// The most damage the shield absorbs from one hit
    /// (`forceshields.2da` `resistance`). 65535 means no limit.
    pub shield_resist: u16,
    /// The shield's `spells.2da` row.
    pub shield_row: u16,
    /// When the shield ends, in sim milliseconds. 0 when no shield is up.
    pub shield_until_ms: u64,
    pub reserved: [u32; 2],
}

/// One usable consumable item returned by `query_inventory_consumables` (16 bytes, align 4).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ConsumableEntry {
    pub item_id: u32,
    pub label_hash: u32,
    pub spell_row: u16,
    pub base_item: u16,
    pub stack_count: u16,
    pub kind: u8,
    pub dc: u8,
}

/// Combat animation lookup and active phase returned by `query_round_anim` (16 bytes, align 4).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RoundAnimResult {
    pub swing_row: u16,
    pub answer_row: u16,
    pub hit_ms: u16,
    pub round_kind: u8,
    pub anim_phase: u8,
    pub acting_remaining_ms: u32,
    pub acting_row: u16,
    pub pad: u16,
}

/// Front entry of an actor's NWScript action queue returned by `read_script_queue_head` (40 bytes, align 8).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ScriptQueueHead {
    pub target_id: u32,
    pub target_pos: [f32; 3],
    pub param_a: i32,
    pub param_b: i32,
    pub spell_or_feat_row: u16,
    pub queue_len: u16,
    pub kind: u8,
    pub flags: u8,
    pub pad: u16,
    pub started_ms: u64,
}

/// Header written by `read_mod_setting`, followed by UTF-8 text for `STRING`/`CHOICE` (16 bytes, align 4).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ModSettingHeader {
    pub kind: u8,
    pub pad: [u8; 3],
    pub int_or_bits: i32,
    pub text_len: u32,
    pub reserved: u32,
}

/// Common 4-byte prefix of every `SimCmd*` record passed to `emit_sim_cmd`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SimCmdHeader {
    pub kind: u16,
    pub flags: u16,
}

/// `SimCmd::DealCombatBlow` (40 bytes, align 4).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SimCmdDealCombatBlow {
    pub kind: u16,
    pub flags: u16,
    pub attacker: u32,
    pub target: u32,
    pub damage: i32,
    pub roll_bonus: i16,
    pub target_dc: i16,
    pub damage_type: u8,
    pub outcome: u8,
    pub delivery: u8,
    pub roll_d20: u8,
    /// The points the blow drains from the target's energy shield. The host
    /// reads it only with `blow_flags::MITIGATED`.
    pub shield_drain: u16,
    pub pad: u16,
    pub reserved: [u32; 3],
}

/// `SimCmd::PlayCombatExchange` (24 bytes, align 4).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SimCmdPlayCombatExchange {
    pub kind: u16,
    pub flags: u16,
    pub attacker: u32,
    pub target: u32,
    pub swing_row: u16,
    pub answer_row: u16,
    pub hit_ms: u16,
    pub duration_ms: u16,
    pub bolt_style: u8,
    pub bolt_color: u8,
    pub pad: u16,
}

/// `SimCmd::StartCastPower` (28 bytes, align 4).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SimCmdStartCastPower {
    pub kind: u16,
    pub flags: u16,
    pub caster: u32,
    pub target: u32,
    pub target_pos: [f32; 3],
    pub spell_row: u16,
    pub pad: u16,
}

/// `SimCmd::UseConsumable` (20 bytes, align 4).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SimCmdUseConsumable {
    pub kind: u16,
    pub flags: u16,
    pub actor: u32,
    pub target: u32,
    pub item_id: u32,
    pub spell_row: u16,
    pub pad: u16,
}

/// `SimCmd::SetNavGoal` (28 bytes, align 4).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SimCmdSetNavGoal {
    pub kind: u16,
    pub flags: u16,
    pub actor: u32,
    pub target: u32,
    pub point_m: [f32; 3],
    pub range_m: f32,
}

/// `SimCmd::CancelNavGoal` (8 bytes, align 4).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SimCmdCancelNavGoal {
    pub kind: u16,
    pub flags: u16,
    pub actor: u32,
}

/// `SimCmd::ForceLeap` (16 bytes, align 4).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SimCmdForceLeap {
    pub kind: u16,
    pub flags: u16,
    pub actor: u32,
    pub target: u32,
    pub range_m: f32,
}

/// `SimCmd::AdvanceScriptAction` (12 bytes, align 4).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SimCmdAdvanceScriptAction {
    pub kind: u16,
    pub flags: u16,
    pub actor: u32,
    pub status: u8,
    pub pad: [u8; 3],
}

/// `SimCmd::FireScriptEvent` (24 bytes, align 4).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SimCmdFireScriptEvent {
    pub kind: u16,
    pub flags: u16,
    pub actor: u32,
    pub event_kind: u16,
    /// The `spells.2da` row of a `SPELL_CAST_AT` event, 0 for any other.
    pub spell_row: u16,
    pub user_event_number: i32,
    /// The other object of the event: the attacker, the damager, the
    /// caster or the perceived object. Set it to `NO_ID` when there is
    /// none, because 0 is a valid object id. A `PHYSICAL_ATTACKED` event
    /// with `NO_ID` uses the actor's last attacker as the game recorded it.
    pub other: u32,
    /// How a `PERCEIVE` event perceived `other` (`perception_kind`), 0 for
    /// any other event.
    pub perception: u8,
    pub pad: [u8; 3],
}

/// `SimCmd::SetFighterTarget` (12 bytes, align 4).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SimCmdSetFighterTarget {
    pub kind: u16,
    pub flags: u16,
    pub actor: u32,
    pub target: u32,
}

/// `SimCmd::SetCombatUntil` (16 bytes, align 8).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SimCmdSetCombatUntil {
    pub kind: u16,
    pub flags: u16,
    pub actor: u32,
    pub until_ms: u64,
}

/// `SimCmd::SwitchWeaponSet` (8 bytes, align 4).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SimCmdSwitchWeaponSet {
    pub kind: u16,
    pub flags: u16,
    pub actor: u32,
}

/// `SimCmd::ApplyTempRoundMod` (32 bytes, align 8).
///
/// Each nonzero delta becomes one effect on the actor that lasts until
/// `expires_ms`. The effects are saved with the game. Force Breach ends the
/// positive ones, and the host removes all of them when the mod's mode is
/// switched off.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SimCmdApplyTempRoundMod {
    pub kind: u16,
    pub flags: u16,
    pub actor: u32,
    pub expires_ms: u64,
    /// Defense, from -50 to 50.
    pub ac_delta: i16,
    /// Attack bonus, from -50 to 50.
    pub attack_delta: i16,
    /// All three saving throws, from -50 to 50.
    pub save_delta: i16,
    /// A positive value gives the actor an energy shield of that many
    /// points against every damage type, or adds the points to a shield
    /// this mod gave earlier, up to 500 points. The host leaves a shield
    /// from an item or a Force power alone. A negative value drains that
    /// many points from whatever shield the actor has.
    pub shield_delta: i16,
    /// Damage bonus of every weapon in hand, from -50 to 50.
    pub damage_delta: i16,
    /// Attacks per round, from -5 to 5.
    pub attacks_delta: i16,
    pub reserved: u32,
}

/// `SimCmd::EmitCombatLog` (44 bytes, align 4).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SimCmdEmitCombatLog {
    pub kind: u16,
    pub flags: u16,
    pub actor: u32,
    pub target: u32,
    pub strref_or_key: u32,
    pub category: u16,
    pub pad: u16,
    pub args: [i32; 6],
}

/// `SimCmd::EmitFloatingFeedback` (20 bytes, align 4).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SimCmdEmitFloatingFeedback {
    pub kind: u16,
    pub flags: u16,
    pub entity: u32,
    pub strref_or_key: u32,
    pub value: i32,
    pub feedback_kind: u16,
    pub pad: u16,
}

/// `SimCmd::RequestPause` (8 bytes, align 2).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SimCmdRequestPause {
    pub kind: u16,
    pub flags: u16,
    pub reason_tag: u16,
    pub caller_seat: u8,
    pub pad: u8,
}

/// `SimCmd::EmitModNotice` header (12 bytes, align 2), followed immediately by
/// `payload_len` bytes (`<= MAX_MOD_NOTICE_PAYLOAD`).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SimCmdEmitModNotice {
    pub kind: u16,
    pub flags: u16,
    pub seat: u8,
    pub pad0: u8,
    pub tag: u16,
    pub payload_len: u16,
    pub pad1: u16,
}

/// `SimCmd::LayMine` (24 bytes, align 4).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SimCmdLayMine {
    pub kind: u16,
    pub flags: u16,
    pub actor: u32,
    pub item_id: u32,
    pub point_m: [f32; 3],
}

const _: () = {
    assert!(size_of::<CombatStepCtx>() == 40 && align_of::<CombatStepCtx>() == 8);
    assert!(size_of::<ModeChangeCtx>() == 24 && align_of::<ModeChangeCtx>() == 8);
    assert!(size_of::<CombatantEntry>() == 8 && align_of::<CombatantEntry>() == 4);
    assert!(size_of::<SimActorSummary>() == 112 && align_of::<SimActorSummary>() == 8);
    assert!(size_of::<ExtraDamageView>() == 4 && align_of::<ExtraDamageView>() == 1);
    assert!(size_of::<OnHitView>() == 6 && align_of::<OnHitView>() == 1);
    assert!(size_of::<WeaponView>() == 64 && align_of::<WeaponView>() == 4);
    assert!(size_of::<CombatSheetView>() == 248 && align_of::<CombatSheetView>() == 8);
    assert!(size_of::<ConsumableEntry>() == 16 && align_of::<ConsumableEntry>() == 4);
    assert!(size_of::<RoundAnimResult>() == 16 && align_of::<RoundAnimResult>() == 4);
    assert!(size_of::<ScriptQueueHead>() == 40 && align_of::<ScriptQueueHead>() == 8);
    assert!(size_of::<ModSettingHeader>() == 16 && align_of::<ModSettingHeader>() == 4);
    assert!(size_of::<SimCmdHeader>() == 4 && align_of::<SimCmdHeader>() == 2);
    assert!(size_of::<SimCmdDealCombatBlow>() == 40 && align_of::<SimCmdDealCombatBlow>() == 4);
    assert!(
        size_of::<SimCmdPlayCombatExchange>() == 24 && align_of::<SimCmdPlayCombatExchange>() == 4
    );
    assert!(size_of::<SimCmdStartCastPower>() == 28 && align_of::<SimCmdStartCastPower>() == 4);
    assert!(size_of::<SimCmdUseConsumable>() == 20 && align_of::<SimCmdUseConsumable>() == 4);
    assert!(size_of::<SimCmdSetNavGoal>() == 28 && align_of::<SimCmdSetNavGoal>() == 4);
    assert!(size_of::<SimCmdCancelNavGoal>() == 8 && align_of::<SimCmdCancelNavGoal>() == 4);
    assert!(size_of::<SimCmdForceLeap>() == 16 && align_of::<SimCmdForceLeap>() == 4);
    assert!(
        size_of::<SimCmdAdvanceScriptAction>() == 12
            && align_of::<SimCmdAdvanceScriptAction>() == 4
    );
    assert!(size_of::<SimCmdFireScriptEvent>() == 24 && align_of::<SimCmdFireScriptEvent>() == 4);
    assert!(size_of::<SimCmdSetFighterTarget>() == 12 && align_of::<SimCmdSetFighterTarget>() == 4);
    assert!(size_of::<SimCmdSetCombatUntil>() == 16 && align_of::<SimCmdSetCombatUntil>() == 8);
    assert!(size_of::<SimCmdSwitchWeaponSet>() == 8 && align_of::<SimCmdSwitchWeaponSet>() == 4);
    assert!(
        size_of::<SimCmdApplyTempRoundMod>() == 32 && align_of::<SimCmdApplyTempRoundMod>() == 8
    );
    assert!(size_of::<SimCmdEmitCombatLog>() == 44 && align_of::<SimCmdEmitCombatLog>() == 4);
    assert!(
        size_of::<SimCmdEmitFloatingFeedback>() == 20
            && align_of::<SimCmdEmitFloatingFeedback>() == 4
    );
    assert!(size_of::<SimCmdRequestPause>() == 8 && align_of::<SimCmdRequestPause>() == 2);
    assert!(size_of::<SimCmdEmitModNotice>() == 12 && align_of::<SimCmdEmitModNotice>() == 2);
    assert!(size_of::<SimCmdLayMine>() == 24 && align_of::<SimCmdLayMine>() == 4);
};
