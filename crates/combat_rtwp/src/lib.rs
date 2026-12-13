//! Classic KOTOR combat with real time and pause.
//!
//! Classic combat replaces the engine's real-time combat actions and combat AI
//! while its mode is on. Each character fights in 3-second rounds with d20
//! rolls, and the player can queue up to 4 actions per character, also while
//! the game is paused. The mode can be switched on and off in the middle of a
//! fight.
//!
//! All state that must last across steps lives in the mode's component rows
//! (`state.rs`). Every random number comes from `CombatWorld::rng_next_u32`.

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

use combat_api::{CombatMode, CombatWorld, ModeCaps, ModeDescription};
use combat_rtwp_types::ClassicAction;
pub use combat_rtwp_types::{MOD_ID, MOD_INDEX};
use mod_abi::sim_v7::{CombatStepCtx, ModeChangeCtx, combat_ctx_flags, combatant_flags, relation};
use mod_abi::{ActionCtx, NO_ID};

use crate::autopause::{Pending, Triggers};
use crate::host::Host;
use crate::rounds::Cx;
use crate::state::{ActorState, flags};

/// Rule keys read from `rules/rtwp.toml` under `mods.kjk.kotor.classic_rtwp`.
pub const RULE_KEYS: [&str; 61] = [
    "round_ms",
    "stagger_ms",
    "combat_hold_ms",
    "enemy_sighted_m",
    "apr_cap_k1",
    "apr_cap_tsl",
    "max_blow_damage",
    "enemy_sighted_pause_m",
    "enemy_seen_ms",
    "door_delay_ms",
    "door_recheck_ms",
    "ranged_close_m",
    "ranged_close_tsl_m",
    "sneak_range_m",
    "sneak_facing_deg",
    "dodge_cap",
    "crit_confirm_juyo_bonus_tsl",
    "ignore_pain_share_1",
    "ignore_pain_share_2",
    "ignore_pain_share_3",
    "force_jump_attack_1",
    "force_jump_attack_2",
    "force_jump_attack_3",
    "force_jump_damage_1",
    "force_jump_damage_2",
    "force_jump_damage_3",
    "special_attack_defense_1",
    "special_attack_defense_2",
    "special_attack_defense_3",
    "special_attack_defense_ms",
    "rapid_shot_defense_1",
    "rapid_shot_defense_2",
    "rapid_shot_defense_3",
    "rapid_shot_attack_1",
    "rapid_shot_attack_2",
    "rapid_shot_attack_3",
    "rapid_shot_property_ease",
    "dual_strike_attack_1",
    "dual_strike_attack_2",
    "dual_strike_attack_3",
    "strength_offhand_share",
    "strength_two_hand_share",
    "sniper_property_attack_tsl",
    "bbd_reflect_margin",
    "bbd_force_redirection_bonus_tsl",
    "attack_effect_cap_k1",
    "attack_effect_cap_tsl",
    "damage_effect_cap_k1",
    "damage_effect_cap_tsl",
    "misc_damage_crit_mult_k1",
    "misc_damage_crit_mult_tsl",
    "helpless_ac_penalty",
    "power_attack_shield_drain_tsl",
    "crush_opposition_passive_1",
    "crush_opposition_passive_2",
    "inspire_followers_passive_1",
    "inspire_followers_passive_2",
    "easy_min_pc_damage_pct",
    "easy_max_npc_damage_pct",
    "pc_cha_attack_bonus_tsl",
    "free_item_cooldown_ms",
];

/// The numbers of `rules/rtwp.toml`, in the order of [`RULE_KEYS`].
#[derive(Clone, Copy, Debug)]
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

impl Default for Rules {
    fn default() -> Self {
        Self::from_numbers(&[])
    }
}

impl Rules {
    /// Reads the Classic rule numbers from `book` under `mods.kjk.kotor.classic_rtwp`,
    /// falling back to the built-in default for any missing or out-of-range value.
    pub fn from_rule_book(book: &rules::RuleBook) -> Self {
        let mut numbers = [f64::NAN; RULE_KEYS.len()];
        for (slot, key) in numbers.iter_mut().zip(RULE_KEYS) {
            *slot = book.mod_number(MOD_ID, key).unwrap_or(f64::NAN);
        }
        Self::from_numbers(&numbers)
    }

    /// Builds `Rules` from an ordered slice matching [`RULE_KEYS`].
    /// Missing or out-of-range entries keep their defaults.
    pub fn from_numbers(init: &[f64]) -> Self {
        let mut numbers = [f64::NAN; 64];
        for (slot, &value) in numbers.iter_mut().zip(init) {
            *slot = value;
        }
        let pick = |i: usize, least: f64, most: f64, default: f64| {
            let n = numbers[i];
            if n.is_finite() && (least..=most).contains(&n) {
                n
            } else {
                default
            }
        };
        Rules {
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
        }
    }
}

/// Native [`CombatMode`] implementation of Classic KOTOR combat.
///
/// Carries the mode's rule numbers with no process-global or thread-local
/// state so multiple worlds can run in the same process.
#[derive(Clone, Copy, Debug)]
pub struct ClassicMode {
    rules: Rules,
}

impl ClassicMode {
    pub const fn new(rules: Rules) -> Self {
        Self { rules }
    }

    pub fn from_rule_book(book: &rules::RuleBook) -> Self {
        Self {
            rules: Rules::from_rule_book(book),
        }
    }

    pub fn from_numbers(numbers: &[f64]) -> Self {
        Self {
            rules: Rules::from_numbers(numbers),
        }
    }
}

impl CombatMode for ClassicMode {
    fn description(&self) -> ModeDescription {
        ModeDescription::new(MOD_ID, "0.2.0")
            .with_caps(
                ModeCaps::COMBAT_ACTION
                    | ModeCaps::COMBAT_AI
                    | ModeCaps::FORCE_CAST
                    | ModeCaps::RULES_KOTOR
                    | ModeCaps::ITEMS_COMBAT
                    | ModeCaps::KOTOR_HUD
                    | ModeCaps::KOTOR_CONTROLS
                    | ModeCaps::KOTOR_RIG
                    | ModeCaps::FREE_CURSOR,
            )
            .with_ground_nav(true)
            .with_switchable(true)
    }

    fn tick(&mut self, ctx: &CombatStepCtx, world: &mut dyn CombatWorld) {
        let mut host = Host::new(world, self.rules);
        combat_tick(&mut host, ctx);
    }

    fn on_action(&mut self, ctx: &ActionCtx, payload: &[u8], world: &mut dyn CombatWorld) {
        let mut host = Host::new(world, self.rules);
        on_action(&mut host, ctx, payload);
    }

    fn on_mode_change(
        &mut self,
        ctx: &ModeChangeCtx,
        is_active: bool,
        world: &mut dyn CombatWorld,
    ) {
        if !is_active {
            return;
        }
        let mut host = Host::new(world, self.rules);
        on_mode_change(&mut host, ctx);
    }
}

/// Whether the character takes part in classic combat. A living party
/// member and a living character hostile to the party always do. A living
/// character on neither side does while it is in a fight, or while its
/// script orders an attack, a feat or a Force power. In KOTOR every
/// creature fights by the same rounds: on the Endar Spire a Jedi of the
/// Republic duels a Dark Jedi, and the scene goes on only when the duel ends.
fn fights(host: &Host<'_>, id: u32, side: u16) -> bool {
    if side & combatant_flags::ALIVE == 0 {
        return false;
    }
    side & (combatant_flags::PARTY | combatant_flags::HOSTILE) != 0
        || side & combatant_flags::IN_COMBAT != 0
        || ai_bridge::script_fights(host, id)
}

/// Whether a character on neither side has finished its fight: out of
/// combat, nothing queued, no round under way, no walk of the module's and
/// no attack ordered by its script. Its row is removed, so the game's own
/// rules move it again.
fn fight_over(host: &Host<'_>, id: u32, side: u16, st: &ActorState) -> bool {
    side & (combatant_flags::PARTY | combatant_flags::HOSTILE) == 0
        && side & combatant_flags::IN_COMBAT == 0
        && st.queue_len == 0
        && !st.has(flags::IN_ROUND | flags::NAV)
        && !ai_bridge::script_fights(host, id)
}

/// Returns an actor ID that holds an `rtwp_actor` component row while classic
/// combat is active (fast path checks `actor` first), or `None` when the mode
/// is off.
pub(crate) fn mode_active_actor(host: &Host<'_>, actor: u32) -> Option<u32> {
    if state::load_actor(host, actor).is_some() {
        return Some(actor);
    }
    host.combatants()
        .into_iter()
        .map(|(id, _)| id)
        .find(|&id| state::load_actor(host, id).is_some())
}

/// Runs one step of classic combat.
fn combat_tick(host: &mut Host<'_>, ctx: &CombatStepCtx) {
    let cx = Cx {
        now: ctx.now_ms,
        game: ctx.game.min(1),
        difficulty: ctx.difficulty,
        party_pct: ctx.party_damage_pct,
        enemy_pct: ctx.enemy_damage_pct,
        in_combat: ctx.flags & combat_ctx_flags::IN_COMBAT != 0,
        conversations: ctx.conversations,
        triggers: Triggers::read(host),
        auto_requeue: host.setting_bool("auto_requeue", true),
        full_log: !host.setting_is("combat_log", "brief"),
        crit_stun_dc_base: host.setting_int("crit_stun_dc_base", 0).clamp(0, 20),
        outcome_words: host.setting_bool("outcome_words", false),
    };
    let others = host.combatants();
    // A character who joined the fight after the mode turned on gets its
    // row now.
    for &(id, side) in &others {
        match state::load_actor(host, id) {
            None if fights(host, id, side) => {
                let st = ActorState::new(cx.game);
                state::store_actor(host, id, &st, None);
            }
            Some(st) if fight_over(host, id, side, &st) => state::remove_actor(host, id),
            _ => {}
        }
    }
    let mut pause = Pending::default();
    for &(id, side) in &others {
        rounds::tick_actor(host, &cx, id, side, &others, &mut pause);
    }
    // A step with no time passing runs while the game is paused.
    sighted::tick(host, &cx, &others, &mut pause, ctx, ctx.dt_ms == 0);
    pause.emit(host);
}

/// Turns classic combat on, also in the middle of a fight.
///
/// Each fighting character gets its row. A party member keeps the target it
/// had, and keeps attacking it. An enemy that a character of the players can
/// already see does not pause the game (`sighted::switch_on`), and neither
/// does a party member who already has 25% or less of its vitality. Every
/// character may start its first round at once.
///
/// When the mode turns off, the host has already removed every component row
/// of this mode, its navigation and facing goals, its round spell shields,
/// and its pause reason, and leaves any active pause as it is.
fn on_mode_change(host: &mut Host<'_>, ctx: &ModeChangeCtx) {
    let others = host.combatants();
    for &(id, side) in &others {
        if fights(host, id, side) {
            switch_on(host, ctx, id, side);
        }
    }
    sighted::switch_on(host, ctx.now_ms, &others);
}

fn switch_on(host: &mut Host<'_>, ctx: &ModeChangeCtx, id: u32, side: u16) {
    let mut st = ActorState::new(ctx.game.min(1));
    st.next_round_ms = ctx.now_ms;
    if side & combatant_flags::PARTY != 0
        && let Some(summary) = host.summary(id)
    {
        st.set(flags::INJURED_SEEN, rounds::injured(&summary));
        if summary.target_id != NO_ID && host.relation(id, summary.target_id) == relation::HOSTILE {
            st.target = summary.target_id;
            st.set(flags::AUTO_ATTACK, true);
        }
    }
    state::store_actor(host, id, &st, None);
}

/// Runs one of the mode's inputs.
fn on_action(host: &mut Host<'_>, ctx: &ActionCtx, payload: &[u8]) {
    let Some(action) = ClassicAction::decode_with_target(ctx.tag, payload, ctx.target) else {
        return;
    };
    if !player_pauses::run(host, ctx, action) {
        actions::run(host, ctx, action);
    }
}
