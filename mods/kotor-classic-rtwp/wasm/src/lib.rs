//! Classic KOTOR combat with real time and pause, as a Sim ABI v7 module.
//!
//! The module replaces the engine's combat actions and combat AI while its
//! mode is on. Each character fights in 3-second rounds with d20 rolls, and
//! the player can queue up to 4 actions per character, also while the game
//! is paused. The mode can be switched on and off in the middle of a fight.
//!
//! The host resets the module's memory before every call, so the module
//! keeps everything that must last in its two components (`state.rs`).
//! Every random number comes from the host's `rng_next_u32`.

#![no_std]

mod actions;
mod ai_bridge;
mod autopause;
mod cmd;
mod d20;
mod feats;
mod forms_tsl;
mod host;
mod player_pauses;
mod queue;
mod rounds;
mod sighted;
mod state;

use mod_abi::NO_ID;
use mod_abi::sim_v7::{
    CombatStepCtx, CombatantEntry, ModeChangeCtx, combat_ctx_flags, combatant_flags, relation,
};

use crate::autopause::{Pending, Triggers};
use crate::rounds::Cx;
use crate::state::{ActorState, flags};

mod_abi::export_io_buffer!();

/// The numbers of `rules/rtwp.toml`, in the order of `[wasm].rules`.
#[derive(Clone, Copy)]
pub struct Rules {
    pub round_ms: u64,
    pub stagger_ms: u64,
    pub combat_hold_ms: u64,
    /// How far a character looks for its next target when its target falls
    /// (cm).
    pub sighted_cm: i32,
    /// The most attacks in one round, in KOTOR and in KOTOR 2.
    pub apr_cap: [u8; 2],
    pub max_blow: i32,
    /// An enemy pauses the game when it is less than this far from a
    /// character that a player controls (cm).
    pub pause_sight_cm: i32,
    /// How long the party remembers that it saw an enemy, after the last one
    /// went out of view (ms).
    pub enemy_seen_ms: u64,
    /// How long a door action holds back the next Enemy Sighted or Mine
    /// Sighted pause (ms).
    pub door_delay_ms: u64,
    /// How long after it was held back such a pause fires (ms).
    pub door_recheck_ms: u64,
    /// A ranged attack gets the close-range bonus when its target is at
    /// most this far away, in KOTOR and in KOTOR 2 (cm).
    pub ranged_close_cm: [i32; 2],
    /// A ranged sneak attack needs its target at most this far away (cm).
    pub sneak_range_cm: i32,
    /// An attacker who stands more than this angle off its target's facing
    /// makes a sneak attack (degrees, 0 to 90) in both KOTOR 1 and KOTOR 2.
    pub sneak_facing_deg: f32,
    /// The Defense bonus that dodge effects add to a character counts up to
    /// this number in both KOTOR 1 and KOTOR 2. A dodge penalty counts in full.
    pub dodge_cap: i32,
    /// KOTOR 2 Juyo critical confirmation bonus (`+4`).
    pub crit_confirm_juyo_bonus_tsl: i32,
    /// KOTOR 2 Ignore Pain / Inner Strength I–III percent reduction.
    pub ignore_pain_share: [i32; 3],
    /// Force Jump I–III opening attack and damage bonuses.
    pub force_jump_attack: [i32; 3],
    pub force_jump_damage: [i32; 3],
    /// Critical Strike and Sniper Shot Defense penalties (positive magnitudes)
    /// and duration (ms).
    pub special_attack_defense: [i32; 3],
    pub special_attack_defense_ms: u64,
    /// Rapid Shot Defense and Attack penalties (positive magnitudes) and
    /// Rapid Shot weapon property attack ease.
    pub rapid_shot_defense: [i32; 3],
    pub rapid_shot_attack: [i32; 3],
    pub rapid_shot_property_ease: i32,
    /// KOTOR 2 Dual Strike I–III attack bonuses.
    pub dual_strike_attack: [i32; 3],
    /// KOTOR 2 Strength damage shares in percent (off-hand, single/2H blade).
    pub strength_offhand_share: i32,
    pub strength_two_hand_share: i32,
    /// KOTOR 2 Sniper Shot attack bonus from Sniper weapon property.
    pub sniper_property_attack_tsl: i32,
    /// Blaster Bolt Deflection reflection margin and TSL Force Redirection bonus.
    pub bbd_reflect_margin: i32,
    pub bbd_force_redirection_bonus_tsl: i32,
    /// Separate positive/negative effect + weapon attack caps (K1, TSL).
    pub attack_effect_cap: [i32; 2],
    /// Separate positive/negative misc damage effect caps (K1, TSL).
    pub damage_effect_cap: [i32; 2],
    /// Whether misc damage effects multiply on critical hits (K1, TSL).
    pub misc_damage_crit_mult: [bool; 2],
    /// Defense penalty on a helpless/debilitated defender.
    pub helpless_ac_penalty: i32,
    /// Extra energy shield drain per absorbed point on TSL Power Attack.
    pub power_attack_shield_drain_tsl: i32,
    /// KOTOR 2 passive Crush Opposition III/VI attack penalty magnitudes.
    pub crush_opposition_passive: [i32; 2],
    /// KOTOR 2 passive Inspire Followers III/VI attack bonus magnitudes.
    pub inspire_followers_passive: [i32; 2],
    /// Easy difficulty damage-die weighting percentages.
    pub easy_min_pc_damage_pct: u32,
    pub easy_max_npc_damage_pct: u32,
    /// Whether TSL adds the main PC's signed Charisma mod to companion attacks.
    pub pc_cha_attack_bonus_tsl: bool,
    /// Free instant item cooldown in combat (ms).
    #[allow(dead_code)]
    pub free_item_cooldown_ms: u64,
}

static mut RULES: Rules = Rules {
    round_ms: 3000,
    stagger_ms: 1500,
    combat_hold_ms: 3500,
    sighted_cm: 2000,
    apr_cap: [5, 6],
    max_blow: 999,
    pause_sight_cm: 3000,
    enemy_seen_ms: 10_000,
    door_delay_ms: 5000,
    door_recheck_ms: 1000,
    ranged_close_cm: [500, 500],
    sneak_range_cm: 1000,
    sneak_facing_deg: 45.0,
    dodge_cap: 10,
    crit_confirm_juyo_bonus_tsl: 4,
    ignore_pain_share: [5, 10, 15],
    force_jump_attack: [0, 2, 4],
    force_jump_damage: [0, 2, 4],
    special_attack_defense: [5, 5, 5],
    special_attack_defense_ms: 3000,
    rapid_shot_defense: [4, 2, 1],
    rapid_shot_attack: [4, 2, 1],
    rapid_shot_property_ease: 1,
    dual_strike_attack: [2, 4, 6],
    strength_offhand_share: 50,
    strength_two_hand_share: 150,
    sniper_property_attack_tsl: 4,
    bbd_reflect_margin: 6,
    bbd_force_redirection_bonus_tsl: 3,
    attack_effect_cap: [20, 60],
    damage_effect_cap: [36, 108],
    misc_damage_crit_mult: [true, false],
    helpless_ac_penalty: 4,
    power_attack_shield_drain_tsl: 1,
    crush_opposition_passive: [1, 2],
    inspire_followers_passive: [1, 2],
    easy_min_pc_damage_pct: 50,
    easy_max_npc_damage_pct: 50,
    pc_cha_attack_bonus_tsl: true,
    free_item_cooldown_ms: 3000,
};

/// The rules the module runs with.
pub fn rules() -> Rules {
    // SAFETY: the guest runs on one thread, and only `init_post_load`
    // writes the rules.
    unsafe { (&raw const RULES).read() }
}

/// Page size used when reading combatants via `list_active_combatants_from`.
const PAGE_SIZE: usize = 64;
/// Upper bound for one area's collected combatant slice (read in 64-entry pages).
const MOST_COMBATANTS: usize = 512;

#[unsafe(no_mangle)]
pub extern "C" fn init_post_load() {
    let mut numbers = [f64::NAN; 64];
    for (slot, value) in numbers.iter_mut().zip(kjk_init_numbers()) {
        *slot = value;
    }
    // A number that is missing or out of its range keeps the default.
    let pick = |i: usize, least: f64, most: f64, default: f64| {
        let n = numbers[i];
        if n.is_finite() && (least..=most).contains(&n) {
            n
        } else {
            default
        }
    };
    let rules = Rules {
        round_ms: pick(0, 500.0, 60_000.0, 3000.0) as u64,
        stagger_ms: pick(1, 0.0, 30_000.0, 1500.0) as u64,
        combat_hold_ms: pick(2, 0.0, 600_000.0, 3500.0) as u64,
        sighted_cm: (pick(3, 0.0, 200.0, 20.0) * 100.0) as i32,
        apr_cap: [pick(4, 1.0, 6.0, 5.0) as u8, pick(5, 1.0, 6.0, 6.0) as u8],
        max_blow: pick(6, 1.0, 100_000.0, 999.0) as i32,
        pause_sight_cm: (pick(7, 0.0, 200.0, 30.0) * 100.0) as i32,
        enemy_seen_ms: pick(8, 0.0, 600_000.0, 10_000.0) as u64,
        door_delay_ms: pick(9, 0.0, 60_000.0, 5000.0) as u64,
        door_recheck_ms: pick(10, 0.0, 60_000.0, 1000.0) as u64,
        ranged_close_cm: [
            (pick(11, 0.0, 100.0, 5.0) * 100.0) as i32,
            (pick(12, 0.0, 100.0, 5.0) * 100.0) as i32,
        ],
        sneak_range_cm: (pick(13, 0.0, 100.0, 10.0) * 100.0) as i32,
        sneak_facing_deg: pick(14, 0.0, 90.0, 45.0) as f32,
        dodge_cap: pick(15, 0.0, 100.0, 10.0) as i32,
        crit_confirm_juyo_bonus_tsl: pick(16, 0.0, 20.0, 4.0) as i32,
        ignore_pain_share: [
            pick(17, 0.0, 100.0, 5.0) as i32,
            pick(18, 0.0, 100.0, 10.0) as i32,
            pick(19, 0.0, 100.0, 15.0) as i32,
        ],
        force_jump_attack: [
            pick(20, 0.0, 20.0, 0.0) as i32,
            pick(21, 0.0, 20.0, 2.0) as i32,
            pick(22, 0.0, 20.0, 4.0) as i32,
        ],
        force_jump_damage: [
            pick(23, 0.0, 50.0, 0.0) as i32,
            pick(24, 0.0, 50.0, 2.0) as i32,
            pick(25, 0.0, 50.0, 4.0) as i32,
        ],
        special_attack_defense: [
            pick(26, 0.0, 50.0, 5.0) as i32,
            pick(27, 0.0, 50.0, 5.0) as i32,
            pick(28, 0.0, 50.0, 5.0) as i32,
        ],
        special_attack_defense_ms: pick(29, 0.0, 60_000.0, 3000.0) as u64,
        rapid_shot_defense: [
            pick(30, 0.0, 50.0, 4.0) as i32,
            pick(31, 0.0, 50.0, 2.0) as i32,
            pick(32, 0.0, 50.0, 1.0) as i32,
        ],
        rapid_shot_attack: [
            pick(33, 0.0, 50.0, 4.0) as i32,
            pick(34, 0.0, 50.0, 2.0) as i32,
            pick(35, 0.0, 50.0, 1.0) as i32,
        ],
        rapid_shot_property_ease: pick(36, 0.0, 10.0, 1.0) as i32,
        dual_strike_attack: [
            pick(37, 0.0, 20.0, 2.0) as i32,
            pick(38, 0.0, 20.0, 4.0) as i32,
            pick(39, 0.0, 20.0, 6.0) as i32,
        ],
        strength_offhand_share: pick(40, 0.0, 200.0, 50.0) as i32,
        strength_two_hand_share: pick(41, 0.0, 300.0, 150.0) as i32,
        sniper_property_attack_tsl: pick(42, 0.0, 20.0, 4.0) as i32,
        bbd_reflect_margin: pick(43, 0.0, 30.0, 6.0) as i32,
        bbd_force_redirection_bonus_tsl: pick(44, 0.0, 20.0, 3.0) as i32,
        attack_effect_cap: [
            pick(45, 0.0, 200.0, 20.0) as i32,
            pick(46, 0.0, 200.0, 60.0) as i32,
        ],
        damage_effect_cap: [
            pick(47, 0.0, 500.0, 36.0) as i32,
            pick(48, 0.0, 500.0, 108.0) as i32,
        ],
        misc_damage_crit_mult: [
            pick(49, 0.0, 1.0, 1.0) >= 0.5,
            pick(50, 0.0, 1.0, 0.0) >= 0.5,
        ],
        helpless_ac_penalty: pick(51, 0.0, 20.0, 4.0) as i32,
        power_attack_shield_drain_tsl: pick(52, 0.0, 10.0, 1.0) as i32,
        crush_opposition_passive: [
            pick(53, 0.0, 20.0, 1.0) as i32,
            pick(54, 0.0, 20.0, 2.0) as i32,
        ],
        inspire_followers_passive: [
            pick(55, 0.0, 20.0, 1.0) as i32,
            pick(56, 0.0, 20.0, 2.0) as i32,
        ],
        easy_min_pc_damage_pct: pick(57, 0.0, 100.0, 50.0) as u32,
        easy_max_npc_damage_pct: pick(58, 0.0, 100.0, 50.0) as u32,
        pc_cha_attack_bonus_tsl: pick(59, 0.0, 1.0, 1.0) >= 0.5,
        free_item_cooldown_ms: pick(60, 0.0, 60_000.0, 3000.0) as u64,
    };
    // SAFETY: the guest runs on one thread.
    unsafe { RULES = rules };
}

/// Every character of the area, with its side bits, read in 64-entry pages
/// via `list_active_combatants_from` so areas with >64 actors (e.g. 304nar's
/// 81 placed creatures) are never truncated.
fn combatants(out: &mut [(u32, u16); MOST_COMBATANTS]) -> &[(u32, u16)] {
    let mut page = [CombatantEntry::default(); PAGE_SIZE];
    let mut start = 0usize;
    let mut written = 0usize;
    loop {
        let (got, total) = host::combatants_page(start, &mut page);
        if got == 0 {
            break;
        }
        for entry in &page[..got] {
            if written >= out.len() {
                return &out[..written];
            }
            out[written] = (entry.entity_id, entry.side_flags);
            written += 1;
        }
        start += got;
        if start >= total {
            break;
        }
    }
    &out[..written]
}

/// Whether the character takes part in classic combat. A living party
/// member and a living character hostile to the party always do. A living
/// character on neither side does while it is in a fight, or while its
/// script orders an attack, a feat or a Force power. In KOTOR every
/// creature fights by the same rounds: on the Endar Spire a Jedi of the
/// Republic duels a Dark Jedi, and the scene goes on only when the duel ends.
fn fights(id: u32, side: u16) -> bool {
    if side & combatant_flags::ALIVE == 0 {
        return false;
    }
    side & (combatant_flags::PARTY | combatant_flags::HOSTILE) != 0
        || side & combatant_flags::IN_COMBAT != 0
        || ai_bridge::script_fights(id)
}

/// Whether a character on neither side has finished its fight: out of
/// combat, nothing queued, no round under way, no walk of the module's and
/// no attack ordered by its script. Its row is removed, so the game's own
/// rules move it again.
fn fight_over(id: u32, side: u16, st: &ActorState) -> bool {
    side & (combatant_flags::PARTY | combatant_flags::HOSTILE) == 0
        && side & combatant_flags::IN_COMBAT == 0
        && st.queue_len == 0
        && !st.has(flags::IN_ROUND | flags::NAV)
        && !ai_bridge::script_fights(id)
}

/// Returns an actor ID that holds an `rtwp_actor` component row while classic
/// combat is active (fast path checks `actor` first), or `None` when the mode
/// is off.
pub fn mode_active_actor(actor: u32) -> Option<u32> {
    if ActorState::load(actor).is_some() {
        return Some(actor);
    }
    let mut page = [CombatantEntry::default(); PAGE_SIZE];
    let mut start = 0usize;
    loop {
        let (got, total) = host::combatants_page(start, &mut page);
        if got == 0 {
            return None;
        }
        for entry in &page[..got] {
            if ActorState::load(entry.entity_id).is_some() {
                return Some(entry.entity_id);
            }
        }
        start += got;
        if start >= total {
            return None;
        }
    }
}

/// Runs one step of classic combat.
///
/// # Safety
/// The host calls it with the address of a `CombatStepCtx`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_combat_tick(ctx: *const u8, dt_ms: i32) -> i32 {
    // SAFETY: the host wrote the context at this address.
    let ctx = unsafe { ctx.cast::<CombatStepCtx>().read_unaligned() };
    let cx = Cx {
        now: ctx.now_ms,
        game: ctx.game.min(1),
        difficulty: ctx.difficulty,
        party_pct: ctx.party_damage_pct,
        enemy_pct: ctx.enemy_damage_pct,
        in_combat: ctx.flags & combat_ctx_flags::IN_COMBAT != 0,
        conversations: ctx.conversations,
        triggers: Triggers::read(),
        auto_requeue: host::setting_bool("auto_requeue", true),
        full_log: !host::setting_is("combat_log", "brief"),
        crit_stun_dc_base: host::setting_int("crit_stun_dc_base", 0).clamp(0, 20),
        outcome_words: host::setting_bool("outcome_words", false),
    };
    let mut list = [(NO_ID, 0); MOST_COMBATANTS];
    let others = combatants(&mut list);
    // A character who joined the fight after the mode turned on gets its
    // row now.
    for &(id, side) in others {
        match ActorState::load(id) {
            None if fights(id, side) => ActorState::new(cx.game).store(id, None),
            Some(st) if fight_over(id, side, &st) => ActorState::remove(id),
            _ => {}
        }
    }
    let mut pause = Pending::default();
    for &(id, side) in others {
        rounds::tick_actor(&cx, id, side, others, &mut pause);
    }
    // A step with no time passing runs while the game is paused.
    sighted::tick(&cx, others, &mut pause, &ctx, dt_ms <= 0);
    pause.emit();
    0
}

/// Turns classic combat on or off, also in the middle of a fight.
///
/// When the mode turns on, each fighting character gets its row. A party
/// member keeps the target it had, and keeps attacking it. An enemy that a
/// character of the players can already see does not pause the game
/// (`sighted::switch_on`), and neither does a party member who already has
/// 25% or less of its vitality. Every character may start its first round
/// at once.
///
/// When the mode turns off, the host has already removed every component row
/// of this module, its navigation and facing goals, its round spell shields,
/// and its pause reason, and leaves any active pause as it is.
///
/// # Safety
/// The host calls it with the address of a `ModeChangeCtx`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_on_mode_change(ctx: *const u8, is_active: i32) -> i32 {
    if is_active == 0 {
        return 0;
    }
    // SAFETY: the host wrote the context at this address.
    let ctx = unsafe { ctx.cast::<ModeChangeCtx>().read_unaligned() };
    let mut list = [(NO_ID, 0); MOST_COMBATANTS];
    let others = combatants(&mut list);
    for &(id, side) in others {
        if fights(id, side) {
            switch_on(&ctx, id, side);
        }
    }
    sighted::switch_on(ctx.now_ms, others);
    0
}

fn switch_on(ctx: &ModeChangeCtx, id: u32, side: u16) {
    let mut st = ActorState::new(ctx.game.min(1));
    st.next_round_ms = ctx.now_ms;
    if side & combatant_flags::PARTY != 0
        && let Some(summary) = host::summary(id)
    {
        st.set(flags::INJURED_SEEN, rounds::injured(&summary));
        if summary.target_id != NO_ID && host::relation(id, summary.target_id) == relation::HOSTILE
        {
            st.target = summary.target_id;
            st.set(flags::AUTO_ATTACK, true);
        }
    }
    st.store(id, None);
}

/// Runs one of the mod's inputs.
///
/// # Safety
/// The host calls it with the I/O buffer's addresses.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_on_action(
    input: *const u8,
    input_len: u32,
    output: *mut u8,
    output_len: u32,
) -> i32 {
    // SAFETY: these are the host's arguments.
    let Some(call) = (unsafe { mod_abi::action_call(input, input_len, output, output_len) }) else {
        return 0;
    };
    let ctx = *call.ctx();
    if !player_pauses::run(&ctx) {
        actions::run(&ctx, call.payload());
    }
    call.finish()
}

#[cfg(target_arch = "wasm32")]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    core::arch::wasm32::unreachable()
}
