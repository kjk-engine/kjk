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

use combat_api::{
    CombatMode, CombatWorld, ComponentLifetime, ComponentSize, ComponentSync, ModeAnimDriver,
    ModeCaps, ModeComponentSpec, ModeDescription, ModeHudSlot, ModeInputSpec, ModeSettingSpec,
};
use combat_rtwp_types::{
    ACTOR_BYTES, COMP_ACTOR, COMP_ACTOR_ID, COMP_HUD, COMP_HUD_ID, COMP_PARTY, COMP_PARTY_ID,
    ClassicAction, HUD_BYTES, PARTY_BYTES, tag,
};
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

/// The Classic combat rule numbers, populated from `data/rules/rtwp.toml`
/// (with optional legacy `mods.kjk.kotor.classic_rtwp` overrides).
#[derive(Clone, Copy, Debug)]
pub struct Rules {
    pub round_ms: u64,
    pub swing_ms: u32,
    pub stagger_ms: u64,
    pub combat_hold_ms: u64,
    /// How far a character looks for its next target when its target falls
    /// (cm).
    pub sighted_cm: i32,
    /// The most attacks in one round, in KOTOR and in KOTOR 2.
    pub apr_cap: [u8; 2],
    /// Arrival distance when chasing a target without line of sight (m).
    pub out_of_sight_chase_m: f32,
    /// Number of stationary ticks waited before clearing an ordered walk.
    pub nav_patience: u8,
    pub max_blow: i32,
    /// An enemy pauses the game when it is less than this far from a
    /// character that a player controls (cm).
    pub pause_sight_cm: i32,
    /// Maximum distance at which a detected mine triggers Mine Sighted in
    /// KOTOR 2 (cm), matching `targeting.classic.keep_other_m_tsl`.
    pub tsl_mine_sight_cm: i32,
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
    /// KOTOR 2 Juyo critical confirmation bonus.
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
    /// Critical Strike and Sniper Shot stun duration (ms).
    pub stun_ms: u64,
    /// KOTOR 2 Power Attack and Power Blast critical knockback duration (ms).
    pub knockdown_ms: u64,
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
        Self::from_rule_book(&rules::DEFAULTS)
    }
}

impl Rules {
    /// Reads the Classic rule numbers from `book.rtwp` (and
    /// `book.targeting.classic.keep_other_m_tsl`), applying any legacy
    /// `mods.kjk.kotor.classic_rtwp` overrides on top when present.
    pub fn from_rule_book(book: &rules::RuleBook) -> Self {
        let rounds = &book.rtwp.rounds;
        let pauses = &book.rtwp.pauses;
        let rolls = &book.rtwp.rolls;
        let feats = &book.rtwp.feats;
        let party = &book.rtwp.party;
        let mut out = Rules {
            round_ms: rounds.round_ms,
            swing_ms: rounds.swing_ms,
            stagger_ms: rounds.stagger_ms,
            combat_hold_ms: rounds.combat_hold_ms,
            sighted_cm: (pauses.enemy_sighted_m * 100.0) as i32,
            apr_cap: [rounds.apr_cap_k1, rounds.apr_cap_tsl],
            out_of_sight_chase_m: rounds.out_of_sight_chase_m,
            nav_patience: rounds.nav_patience,
            max_blow: rolls.max_blow_damage,
            pause_sight_cm: (pauses.enemy_sighted_pause_m * 100.0) as i32,
            tsl_mine_sight_cm: (book.targeting.classic.keep_other_m_tsl * 100.0) as i32,
            enemy_seen_ms: pauses.enemy_seen_ms,
            door_delay_ms: pauses.door_delay_ms,
            door_recheck_ms: pauses.door_recheck_ms,
            ranged_close_cm: [
                (rolls.ranged_close_m * 100.0) as i32,
                (rolls.ranged_close_tsl_m * 100.0) as i32,
            ],
            sneak_range_cm: (rolls.sneak_range_m * 100.0) as i32,
            sneak_facing_deg: rolls.sneak_facing_deg,
            dodge_cap: rolls.dodge_cap,
            crit_confirm_juyo_bonus_tsl: rolls.crit_confirm_juyo_bonus_tsl,
            ignore_pain_share: [
                feats.ignore_pain_share_1,
                feats.ignore_pain_share_2,
                feats.ignore_pain_share_3,
            ],
            force_jump_attack: [
                feats.force_jump_attack_1,
                feats.force_jump_attack_2,
                feats.force_jump_attack_3,
            ],
            force_jump_damage: [
                feats.force_jump_damage_1,
                feats.force_jump_damage_2,
                feats.force_jump_damage_3,
            ],
            special_attack_defense: [
                feats.special_attack_defense_1,
                feats.special_attack_defense_2,
                feats.special_attack_defense_3,
            ],
            special_attack_defense_ms: feats.special_attack_defense_ms,
            stun_ms: feats.stun_ms,
            knockdown_ms: feats.knockdown_ms,
            rapid_shot_defense: [
                feats.rapid_shot_defense_1,
                feats.rapid_shot_defense_2,
                feats.rapid_shot_defense_3,
            ],
            rapid_shot_attack: [
                feats.rapid_shot_attack_1,
                feats.rapid_shot_attack_2,
                feats.rapid_shot_attack_3,
            ],
            rapid_shot_property_ease: feats.rapid_shot_property_ease,
            dual_strike_attack: [
                feats.dual_strike_attack_1,
                feats.dual_strike_attack_2,
                feats.dual_strike_attack_3,
            ],
            strength_offhand_share: rolls.strength_offhand_share,
            strength_two_hand_share: rolls.strength_two_hand_share,
            sniper_property_attack_tsl: feats.sniper_property_attack_tsl,
            bbd_reflect_margin: rolls.bbd_reflect_margin,
            bbd_force_redirection_bonus_tsl: rolls.bbd_force_redirection_bonus_tsl,
            attack_effect_cap: [rolls.attack_effect_cap_k1, rolls.attack_effect_cap_tsl],
            damage_effect_cap: [rolls.damage_effect_cap_k1, rolls.damage_effect_cap_tsl],
            misc_damage_crit_mult: [
                rolls.misc_damage_crit_mult_k1,
                rolls.misc_damage_crit_mult_tsl,
            ],
            helpless_ac_penalty: rolls.helpless_ac_penalty,
            power_attack_shield_drain_tsl: feats.power_attack_shield_drain_tsl,
            crush_opposition_passive: [
                party.crush_opposition_passive_1,
                party.crush_opposition_passive_2,
            ],
            inspire_followers_passive: [
                party.inspire_followers_passive_1,
                party.inspire_followers_passive_2,
            ],
            easy_min_pc_damage_pct: rolls.easy_min_pc_damage_pct,
            easy_max_npc_damage_pct: rolls.easy_max_npc_damage_pct,
            pc_cha_attack_bonus_tsl: party.pc_cha_attack_bonus_tsl,
            free_item_cooldown_ms: party.free_item_cooldown_ms,
        };
        let mut overrides = [f64::NAN; RULE_KEYS.len()];
        let mut any = false;
        for (slot, key) in overrides.iter_mut().zip(RULE_KEYS) {
            if let Some(value) = book.mod_number(MOD_ID, key) {
                *slot = value;
                any = true;
            }
        }
        if any {
            out.apply_numbers(&overrides);
        }
        out
    }

    /// Builds `Rules` from the rulebook defaults with overrides from an
    /// ordered slice matching [`RULE_KEYS`].
    pub fn from_numbers(init: &[f64]) -> Self {
        let mut out = Self::default();
        out.apply_numbers(init);
        out
    }

    fn apply_numbers(&mut self, init: &[f64]) {
        let pick = |i: usize, least: f64, most: f64| -> Option<f64> {
            let n = *init.get(i)?;
            (n.is_finite() && (least..=most).contains(&n)).then_some(n)
        };
        if let Some(n) = pick(0, 500.0, 60_000.0) {
            self.round_ms = n as u64;
        }
        if let Some(n) = pick(1, 0.0, 30_000.0) {
            self.stagger_ms = n as u64;
        }
        if let Some(n) = pick(2, 0.0, 600_000.0) {
            self.combat_hold_ms = n as u64;
        }
        if let Some(n) = pick(3, 0.0, 200.0) {
            self.sighted_cm = (n * 100.0) as i32;
        }
        if let Some(n) = pick(4, 1.0, 6.0) {
            self.apr_cap[0] = n as u8;
        }
        if let Some(n) = pick(5, 1.0, 6.0) {
            self.apr_cap[1] = n as u8;
        }
        if let Some(n) = pick(6, 1.0, 100_000.0) {
            self.max_blow = n as i32;
        }
        if let Some(n) = pick(7, 0.0, 200.0) {
            self.pause_sight_cm = (n * 100.0) as i32;
        }
        if let Some(n) = pick(8, 0.0, 600_000.0) {
            self.enemy_seen_ms = n as u64;
        }
        if let Some(n) = pick(9, 0.0, 60_000.0) {
            self.door_delay_ms = n as u64;
        }
        if let Some(n) = pick(10, 0.0, 60_000.0) {
            self.door_recheck_ms = n as u64;
        }
        if let Some(n) = pick(11, 0.0, 100.0) {
            self.ranged_close_cm[0] = (n * 100.0) as i32;
        }
        if let Some(n) = pick(12, 0.0, 100.0) {
            self.ranged_close_cm[1] = (n * 100.0) as i32;
        }
        if let Some(n) = pick(13, 0.0, 100.0) {
            self.sneak_range_cm = (n * 100.0) as i32;
        }
        if let Some(n) = pick(14, 0.0, 90.0) {
            self.sneak_facing_deg = n as f32;
        }
        if let Some(n) = pick(15, 0.0, 100.0) {
            self.dodge_cap = n as i32;
        }
        if let Some(n) = pick(16, 0.0, 20.0) {
            self.crit_confirm_juyo_bonus_tsl = n as i32;
        }
        for k in 0..3 {
            if let Some(n) = pick(17 + k, 0.0, 100.0) {
                self.ignore_pain_share[k] = n as i32;
            }
            if let Some(n) = pick(20 + k, 0.0, 20.0) {
                self.force_jump_attack[k] = n as i32;
            }
            if let Some(n) = pick(23 + k, 0.0, 50.0) {
                self.force_jump_damage[k] = n as i32;
            }
            if let Some(n) = pick(26 + k, 0.0, 50.0) {
                self.special_attack_defense[k] = n as i32;
            }
            if let Some(n) = pick(30 + k, 0.0, 50.0) {
                self.rapid_shot_defense[k] = n as i32;
            }
            if let Some(n) = pick(33 + k, 0.0, 50.0) {
                self.rapid_shot_attack[k] = n as i32;
            }
            if let Some(n) = pick(37 + k, 0.0, 20.0) {
                self.dual_strike_attack[k] = n as i32;
            }
        }
        if let Some(n) = pick(29, 0.0, 60_000.0) {
            self.special_attack_defense_ms = n as u64;
        }
        if let Some(n) = pick(36, 0.0, 10.0) {
            self.rapid_shot_property_ease = n as i32;
        }
        if let Some(n) = pick(40, 0.0, 200.0) {
            self.strength_offhand_share = n as i32;
        }
        if let Some(n) = pick(41, 0.0, 300.0) {
            self.strength_two_hand_share = n as i32;
        }
        if let Some(n) = pick(42, 0.0, 20.0) {
            self.sniper_property_attack_tsl = n as i32;
        }
        if let Some(n) = pick(43, 0.0, 30.0) {
            self.bbd_reflect_margin = n as i32;
        }
        if let Some(n) = pick(44, 0.0, 20.0) {
            self.bbd_force_redirection_bonus_tsl = n as i32;
        }
        if let Some(n) = pick(45, 0.0, 200.0) {
            self.attack_effect_cap[0] = n as i32;
        }
        if let Some(n) = pick(46, 0.0, 200.0) {
            self.attack_effect_cap[1] = n as i32;
        }
        if let Some(n) = pick(47, 0.0, 500.0) {
            self.damage_effect_cap[0] = n as i32;
        }
        if let Some(n) = pick(48, 0.0, 500.0) {
            self.damage_effect_cap[1] = n as i32;
        }
        if let Some(n) = pick(49, 0.0, 1.0) {
            self.misc_damage_crit_mult[0] = n >= 0.5;
        }
        if let Some(n) = pick(50, 0.0, 1.0) {
            self.misc_damage_crit_mult[1] = n >= 0.5;
        }
        if let Some(n) = pick(51, 0.0, 20.0) {
            self.helpless_ac_penalty = n as i32;
        }
        if let Some(n) = pick(52, 0.0, 10.0) {
            self.power_attack_shield_drain_tsl = n as i32;
        }
        if let Some(n) = pick(53, 0.0, 20.0) {
            self.crush_opposition_passive[0] = n as i32;
        }
        if let Some(n) = pick(54, 0.0, 20.0) {
            self.crush_opposition_passive[1] = n as i32;
        }
        if let Some(n) = pick(55, 0.0, 20.0) {
            self.inspire_followers_passive[0] = n as i32;
        }
        if let Some(n) = pick(56, 0.0, 20.0) {
            self.inspire_followers_passive[1] = n as i32;
        }
        if let Some(n) = pick(57, 0.0, 100.0) {
            self.easy_min_pc_damage_pct = n as u32;
        }
        if let Some(n) = pick(58, 0.0, 100.0) {
            self.easy_max_npc_damage_pct = n as u32;
        }
        if let Some(n) = pick(59, 0.0, 1.0) {
            self.pc_cha_attack_bonus_tsl = n >= 0.5;
        }
        if let Some(n) = pick(60, 0.0, 60_000.0) {
            self.free_item_cooldown_ms = n as u64;
        }
    }
}

/// Native [`CombatMode`] implementation of Classic KOTOR combat.
///
/// Carries the mode's rule numbers with no process-global or thread-local
/// state so multiple worlds can run in the same process.
#[derive(Clone, Copy, Debug, Default)]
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
            .with_name("Classic KOTOR Combat (Real Time with Pause)")
            .with_title("Classic KOTOR (RTwP)")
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
            .with_anim_driver(ModeAnimDriver::OdysseyNative)
            .with_hud_slots(ModeHudSlot::K1_DEFAULT, ModeHudSlot::TSL_DEFAULT)
            .with_component(ModeComponentSpec {
                component_id: COMP_ACTOR_ID.to_string(),
                local_index: COMP_ACTOR,
                size: ComponentSize::Variable(ACTOR_BYTES as u16),
                sync: ComponentSync::AuthorityOnly,
                lifetime: ComponentLifetime::Entity,
            })
            .with_component(ModeComponentSpec {
                component_id: COMP_HUD_ID.to_string(),
                local_index: COMP_HUD,
                size: ComponentSize::Fixed(HUD_BYTES as u16),
                sync: ComponentSync::AllPeers,
                lifetime: ComponentLifetime::Entity,
            })
            .with_component(ModeComponentSpec {
                component_id: COMP_PARTY_ID.to_string(),
                local_index: COMP_PARTY,
                size: ComponentSize::Fixed(PARTY_BYTES as u16),
                sync: ComponentSync::AuthorityOnly,
                lifetime: ComponentLifetime::Area,
            })
            .with_pause_action_tags(&[
                tag::QUEUE_PUSH,
                tag::QUEUE_CANCEL,
                tag::QUEUE_CLEAR,
                tag::CLICK_MOVE,
                tag::SET_TARGET,
                tag::SWAP_WEAPONS,
                tag::USE_POWER,
                tag::USE_FEAT,
                tag::MINE_SIGHTED,
                tag::TARGET_CHANGED,
                tag::MENU_USED,
                tag::USE_CONSUMABLE,
            ])
            .with_inputs(classic_inputs())
            .with_settings(classic_settings())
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

/// The 12 simulation actions and 3 client-side view inputs of Classic KOTOR
/// combat, with their default keyboard and gamepad bindings.
fn classic_inputs() -> Vec<ModeInputSpec> {
    use combat_rtwp_types::{tag, view_tag};
    vec![
        ModeInputSpec::action("queue_push", "Queue Action", tag::QUEUE_PUSH),
        ModeInputSpec::action("queue_cancel", "Cancel Queued Action", tag::QUEUE_CANCEL)
            .with_default_key("Backspace"),
        ModeInputSpec::action("queue_clear", "Clear Action Queue", tag::QUEUE_CLEAR)
            .with_default_key("Delete")
            .with_default_gamepad("X"),
        ModeInputSpec::action("click_move", "Move to Point", tag::CLICK_MOVE),
        ModeInputSpec::action("set_target", "Select Target", tag::SET_TARGET),
        ModeInputSpec::action("swap_weapons", "Swap Weapon Set", tag::SWAP_WEAPONS)
            .with_default_key("KeyB")
            .with_default_gamepad("Y")
            .tsl_only_defaults(),
        ModeInputSpec::action("use_consumable", "Use Item", tag::USE_CONSUMABLE),
        ModeInputSpec::action("use_power", "Use Force Power", tag::USE_POWER),
        ModeInputSpec::action("use_feat", "Use Combat Feat", tag::USE_FEAT),
        ModeInputSpec::action(
            "mine_sighted",
            "Mine Sighted Autopause Signal",
            tag::MINE_SIGHTED,
        ),
        ModeInputSpec::action(
            "target_changed",
            "Target Changed Autopause Signal",
            tag::TARGET_CHANGED,
        ),
        ModeInputSpec::action("menu_used", "Menu Used Autopause Signal", tag::MENU_USED),
        ModeInputSpec::view(
            "pad_target_prev",
            "Previous Combat Target",
            view_tag::TARGET_PREV,
        )
        .with_default_gamepad("LT"),
        ModeInputSpec::view(
            "pad_target_next",
            "Next Combat Target",
            view_tag::TARGET_NEXT,
        )
        .with_default_gamepad("RT"),
        ModeInputSpec::view("pad_cancel", "Cancel Front Queued Action", view_tag::CANCEL)
            .with_default_gamepad("B"),
    ]
}

/// The 14 player-facing settings of Classic KOTOR combat (9 autopauses,
/// Keep Attacking, combat log detail, floating outcome words, free item each
/// round, and stun save difficulty).
fn classic_settings() -> Vec<ModeSettingSpec> {
    vec![
        ModeSettingSpec::bool(
            "autopause_enemy_sighted",
            true,
            "Pause When an Enemy Is Sighted",
            "The game pauses when the party leader first sees an enemy while out of combat. It does not pause again for a new enemy until no enemy has been in view for 10 seconds or the fight has ended.",
        ),
        ModeSettingSpec::bool(
            "autopause_party_down",
            true,
            "Pause When a Party Member Falls",
            "The game pauses when a member of the party is knocked out or falls in combat.",
        ),
        ModeSettingSpec::bool(
            "autopause_round_end",
            false,
            "Pause at the End of Each Round",
            "The game pauses each time the party leader finishes a 3-second combat round.",
        ),
        ModeSettingSpec::bool(
            "autopause_mine_sighted",
            true,
            "Pause When a Mine Is Sighted",
            "The game pauses the first time the cursor points at a hostile mine that the party has found.",
        ),
        ModeSettingSpec::bool(
            "autopause_target_defeated",
            false,
            "Pause When Target Is Defeated",
            "The game pauses when the combat target of a party member is defeated.",
        ),
        ModeSettingSpec::bool(
            "autopause_weapon_ineffective",
            false,
            "Pause When Weapon Is Ineffective",
            "The game pauses the first time a hit of a party member deals no damage to its target. This happens when the target is immune to the damage, or when its energy shield or its damage resistance stops all of it.",
        ),
        ModeSettingSpec::bool(
            "autopause_party_injured",
            false,
            "Pause When a Party Member Is Injured",
            "The game pauses when a party member drops to 25% of its vitality or less. It pauses again only after the party member has healed above 25%.",
        ),
        ModeSettingSpec::bool(
            "autopause_target_changed",
            true,
            "Pause When the Target Changes",
            "The game pauses when the player presses the next target or the previous target key while the party leader is in combat.",
        ),
        ModeSettingSpec::bool(
            "autopause_menu_used",
            false,
            "Pause When a Menu Is Used",
            "The game pauses when the player scrolls a column of the target menu or a slot of the action bar to another entry.",
        ),
        ModeSettingSpec::bool(
            "auto_requeue",
            true,
            "Keep Attacking",
            "A party member with an empty queue and a living target attacks that target again in the next round.",
        ),
        ModeSettingSpec::choice(
            "combat_log",
            &["brief", "full"],
            "full",
            "Combat Log Detail",
            "Brief lists the attacks that hit, the deflected blaster bolts and the saving throws. Full also lists the attacks that miss.",
        ),
        ModeSettingSpec::bool(
            "outcome_words",
            false,
            "Show Dodged, Parried, Immune and Deflected",
            "The words Dodged, Parried, Immune or Deflected float over the target of an attack that it dodges, parries, is immune to or deflects. The original game shows none of these words. It floats only the word miss over the target when the player's own melee attack misses, and kjk always does the same.",
        ),
        ModeSettingSpec::bool(
            "free_item_per_round",
            true,
            "Free Item Each Round",
            "Each character may use one item from the inventory once per round without losing an attack.",
        ),
        ModeSettingSpec::choice(
            "crit_stun_dc_base",
            &["0", "10"],
            "0",
            "Stun Save Difficulty of Critical Strike and Sniper Shot",
            "The number added to the attacker's level and ability modifier to give the difficulty of the Fortitude save against the stun of Critical Strike and Sniper Shot. The modifier is Strength for Critical Strike and Intelligence for Sniper Shot. 0 matches the combat logs of the original games. 10 matches the tabletop d20 rules.",
        ),
    ]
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
