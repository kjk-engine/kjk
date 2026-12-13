//! K1 and TSL active and passive combat feats (spec sections 2 and 3).
//!
//! Covers Power Attack / Power Blast, Flurry / Rapid Shot, Critical Strike /
//! Sniper Shot, Force Jump, Precise Shot, Close Combat, Dueling, Two-Weapon
//! Fighting / Superior TWF, Weapon Focus / Superior Focus / Specialization /
//! Finesse, and TSL prestige melee/unarmed damage feats.
//!
//! Shared feat logic lives in [`combat_rules::combat_feats`]; this module
//! adapts `CombatSheetView`, `WeaponView`, `Host`, and `Rules`.

use combat_rules::combat_feats::{self, ClassicFeatRules};
use combat_rules::rows::{Ability, Game};
use mod_abi::sim_v7::{CombatSheetView, WeaponView, sheet_flags, weapon_flags, weapon_flags_ext};

use crate::Rules;
use crate::d20::TSL;
use crate::host::Host;

pub const STR: usize = Ability::Strength as usize;
pub const DEX: usize = Ability::Dexterity as usize;
pub const INT: usize = Ability::Intelligence as usize;
#[allow(dead_code)]
pub const WIS: usize = Ability::Wisdom as usize;
#[allow(dead_code)]
pub const CHA: usize = Ability::Charisma as usize;

/// `feat.2da` rows for passive and active combat feats, re-exported from
/// [`combat_rules::rows::feats`].
pub mod rows {
    #[allow(dead_code)]
    pub use combat_rules::rows::feats::FORCE_FOCUS;
    pub use combat_rules::rows::feats::{
        CRITICAL_STRIKE, DEFLECT as WM_DEFLECT, ECHANI_STRIKE, FLURRY_RANKS as FLURRY,
        FORCE_IMMUNITY_STUN, FORCE_JUMP, IGNORE_PAIN, IMPROVED_TOUGHNESS, INCREASE_COMBAT_DAMAGE,
        INCREASE_MELEE_DAMAGE, INNER_STRENGTH, JEDI_DEFENSE, POWER_ATTACK, POWER_BLAST,
        PRECISE_SHOT, RAPID_SHOT, SNIPER_SHOT, UNARMED_SPECIALIST, WOOKIEE_TOUGHNESS,
    };
}

pub use combat_rules::combat_feats::{
    Family, Feat, FeatMods, decode_feat, encode_feat, feat_of, feat_row,
};

#[inline]
fn game_of(game: u8) -> Game {
    if game == TSL { Game::Tsl } else { Game::K1 }
}

/// The highest rank of `list` that `entity` has (`0..=list.len()`).
pub fn rank_of(host: &Host<'_>, entity: u32, list: &[u16]) -> u8 {
    list.iter()
        .rposition(|&row| host.has_feat(entity, row))
        .map_or(0, |i| i as u8 + 1)
}

/// Base Force power save DC computed by the engine (`GetSpellSaveDC`), read
/// through `CombatSheetView` instead of repeating K1/TSL literals in the mod.
#[allow(dead_code)]
pub fn base_force_dc(sheet: &CombatSheetView) -> i32 {
    i32::from((sheet.reserved[0] & 0xFFFF) as i16)
}

/// Force Jump rank (`0..=3`) of `entity`.
pub fn force_jump_rank(host: &Host<'_>, entity: u32) -> u8 {
    rank_of(host, entity, &rows::FORCE_JUMP)
}

/// Opening Force Jump strike attack bonus (`0 / +2 / +4`) and damage bonus
/// (`0 / +2 / +4`) for Force Jump I, II and III in both games.
pub fn force_jump_bonuses(rank: u8, rules: &Rules) -> (i32, i32) {
    combat_feats::force_jump_bonuses_classic(
        rank,
        &rules.force_jump_attack,
        &rules.force_jump_damage,
    )
}

/// Precise Shot rank (`0..=5`) of `entity`.
pub fn precise_shot_rank(host: &Host<'_>, entity: u32) -> u8 {
    rank_of(host, entity, &rows::PRECISE_SHOT)
}

/// Precise Shot I–V ranged damage bonus (`+1/+2/+4/+6/+8`, `data/rules/feats.toml`).
pub fn precise_shot_damage(rank: u8) -> i32 {
    combat_feats::precise_shot_damage_by_rank_with_rules(rank, &rules::DEFAULTS) as i32
}

/// Precise Shot I–V penalty to enemy blaster bolt deflection (`-2/-4/-6/-8/-10`).
pub fn precise_shot_deflect_penalty(rank: u8) -> i32 {
    i32::from(
        combat_rules::deflect::precise_shot_penalty_by_rank_with_rules(rank, &rules::DEFAULTS),
    )
}

/// TSL prestige weapon damage bonus: highest rank of Increase Combat Damage
/// I–III (`153..=155`, all weapons) or Increase Melee Damage I–III (`172..=174`,
/// melee only). The two feat lines do not stack.
pub fn prestige_damage_bonus(host: &Host<'_>, entity: u32, is_ranged: bool, game: u8) -> i32 {
    let combat_rank = rank_of(host, entity, &rows::INCREASE_COMBAT_DAMAGE);
    let melee_rank = if is_ranged {
        0
    } else {
        rank_of(host, entity, &rows::INCREASE_MELEE_DAMAGE)
    };
    combat_feats::prestige_damage_classic_with_rules(
        combat_rank,
        melee_rank,
        is_ranged,
        game_of(game),
        &rules::DEFAULTS,
    )
}

/// TSL Unarmed Specialist I–VIII (`1d4..8d4`) + Echani Strike I–III (`1d4..3d4`)
/// total `d4` dice count for unarmed attacks.
pub fn unarmed_extra_d4(host: &Host<'_>, entity: u32, game: u8) -> u32 {
    combat_feats::unarmed_extra_d4_classic_with_rules(
        rank_of(host, entity, &rows::UNARMED_SPECIALIST),
        rank_of(host, entity, &rows::ECHANI_STRIKE),
        game_of(game),
        &rules::DEFAULTS,
    )
}

/// Computes exact K1 vs TSL active feat modifiers.
pub fn feat_mods(
    feat: Option<Feat>,
    game: u8,
    rapid_shot_prop: bool,
    sniper_prop: bool,
    rules: &Rules,
) -> FeatMods {
    let classic = ClassicFeatRules {
        rapid_shot_attack: rules.rapid_shot_attack,
        rapid_shot_defense: rules.rapid_shot_defense,
        rapid_shot_property_ease: rules.rapid_shot_property_ease,
        special_attack_defense: rules.special_attack_defense,
        sniper_property_attack_tsl: rules.sniper_property_attack_tsl,
    };
    combat_feats::feat_mods_classic(feat, game_of(game), rapid_shot_prop, sniper_prop, &classic)
}

/// Ability modifier used for an attack roll with `w` (spec section 2.2).
pub fn attack_ability_mod(sheet: &CombatSheetView, w: &WeaponView, game: u8) -> i32 {
    let ext = w.weapon_flags_ext;
    combat_feats::attack_ability_mod_classic(
        i32::from(sheet.ability_mods[STR]),
        i32::from(sheet.ability_mods[DEX]),
        w.weapon_flags & weapon_flags::PRESENT != 0,
        ext & weapon_flags_ext::UNARMED != 0,
        ext & weapon_flags_ext::RANGED != 0,
        ext & weapon_flags_ext::LIGHTSABER != 0,
        sheet.sheet_flags & sheet_flags::FINESSE_LIGHTSABER != 0,
        sheet.sheet_flags & sheet_flags::FINESSE_MELEE != 0,
        game_of(game),
    )
}

/// Two-Weapon Fighting and Superior TWF attack modifier for `hand` (`0` main,
/// `1` off-hand) (spec section 2.3).
pub fn two_weapon_mod(sheet: &CombatSheetView, hand: usize, game: u8) -> i32 {
    let balanced = sheet.weapons[1].weapon_flags & weapon_flags::BALANCED != 0
        || sheet.weapons[0].weapon_flags & weapon_flags::DOUBLE != 0;
    combat_feats::two_weapon_mod_classic_with_rules(
        sheet.twf_rank,
        sheet.superior_twf_rank,
        balanced,
        hand,
        game_of(game),
        &rules::DEFAULTS,
    )
}

/// Melee-vs-ranged attacker bonus: `+10` in K1; `+6 -> +4 -> +2` in TSL based
/// on the defender's Close Combat / Improved Close Combat rank.
pub fn melee_vs_ranged_bonus(defender_close_combat_rank: u8, game: u8) -> i32 {
    combat_feats::melee_vs_ranged_bonus_classic(defender_close_combat_rank, game_of(game))
}

/// Close proximity ranged bonus (`<= 5.0 m`): `+10` in K1; `0 -> +1 -> +2` in
/// TSL based on the attacker's Close Combat / Improved Close Combat rank.
pub fn close_proximity_ranged_bonus(attacker_close_combat_rank: u8, game: u8) -> i32 {
    combat_feats::close_proximity_ranged_bonus_classic(attacker_close_combat_rank, game_of(game))
}

/// Critical Strike / Sniper Shot Fortitude save DC against 6.0 s Stun:
/// `dc_base + level_total + STR_mod` (Critical Strike) or
/// `dc_base + level_total + INT_mod` (Sniper Shot).
pub fn crit_stun_dc(sheet: &CombatSheetView, ranged: bool, dc_base: i32) -> i32 {
    let key = if ranged { INT } else { STR };
    combat_feats::crit_stun_dc_classic(sheet.level_total, sheet.ability_mods[key], dc_base)
}

/// TSL Power Attack / Power Blast Knockback Fortitude save DC on first
/// main-hand critical hit: `level_total + 2 * STR_mod` (Power Attack) or
/// `level_total + 2 * DEX_mod` (Power Blast).
pub fn power_knockback_dc(sheet: &CombatSheetView, ranged: bool) -> i32 {
    let key = if ranged { DEX } else { STR };
    combat_feats::power_knockback_dc_classic(sheet.level_total, sheet.ability_mods[key])
}
