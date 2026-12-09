//! K1 and TSL active and passive combat feats (spec sections 2 and 3).
//!
//! Covers Power Attack / Power Blast, Flurry / Rapid Shot, Critical Strike /
//! Sniper Shot, Force Jump, Precise Shot, Close Combat, Dueling, Two-Weapon
//! Fighting / Superior TWF, Weapon Focus / Superior Focus / Specialization /
//! Finesse, and TSL prestige melee/unarmed damage feats.

use mod_abi::sim_v7::{CombatSheetView, WeaponView, sheet_flags, weapon_flags, weapon_flags_ext};

use crate::d20::{K1, TSL};
use crate::host;

pub const STR: usize = 0;
pub const DEX: usize = 1;
pub const INT: usize = 3;
pub const WIS: usize = 4;
pub const CHA: usize = 5;

/// `feat.2da` rows for passive and active combat feats.
pub mod rows {
    pub const POWER_ATTACK: [u16; 3] = [28, 17, 83];
    pub const POWER_BLAST: [u16; 3] = [29, 18, 82];
    pub const FLURRY: [u16; 3] = [11, 91, 53];
    pub const RAPID_SHOT: [u16; 3] = [30, 92, 26];
    pub const CRITICAL_STRIKE: [u16; 3] = [8, 19, 81];
    pub const SNIPER_SHOT: [u16; 3] = [31, 20, 77];
    pub const FORCE_JUMP: [u16; 3] = [101, 102, 103];
    pub const FORCE_FOCUS: [u16; 3] = [88, 89, 90];
    pub const JEDI_DEFENSE: [u16; 3] = [55, 1, 24];
    pub const FORCE_IMMUNITY_STUN: u16 = 99;
    pub const IMPROVED_TOUGHNESS: u16 = 123;
    pub const WOOKIEE_TOUGHNESS: [u16; 3] = [95, 224, 225];
    pub const IGNORE_PAIN: [u16; 3] = [150, 151, 152];
    pub const INNER_STRENGTH: [u16; 3] = [169, 170, 171];
    pub const INCREASE_COMBAT_DAMAGE: [u16; 3] = [153, 154, 155];
    pub const INCREASE_MELEE_DAMAGE: [u16; 3] = [172, 173, 174];
    pub const WM_DEFLECT: u16 = 168;
    pub const ECHANI_STRIKE: [u16; 3] = [209, 210, 211];
    pub const UNARMED_SPECIALIST: [u16; 8] = [212, 213, 214, 215, 216, 217, 218, 219];
    pub const PRECISE_SHOT: [u16; 5] = [240, 241, 242, 243, 244];
}

/// The kinds of active combat feat.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Family {
    /// Power Attack, or Power Blast with a ranged weapon.
    Power,
    /// Flurry, or Rapid Shot with a ranged weapon.
    Flurry,
    /// Critical Strike, or Sniper Shot with a ranged weapon.
    Critical,
}

/// An active combat feat: its kind, its rank from 1 to 3, and whether it is
/// the ranged form.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Feat {
    pub family: Family,
    pub rank: u8,
    pub ranged: bool,
}

/// Compact 1-byte encoding of an active feat (or 0 for none) for round state.
pub fn encode_feat(feat: Option<Feat>) -> u8 {
    let Some(f) = feat else {
        return 0;
    };
    let fam = match f.family {
        Family::Power => 1,
        Family::Flurry => 2,
        Family::Critical => 3,
    };
    let ranged = u8::from(f.ranged) << 4;
    fam | ((f.rank.clamp(1, 3) & 0x3) << 2) | ranged
}

/// Decodes a 1-byte active feat tag written by [`encode_feat`].
pub fn decode_feat(code: u8) -> Option<Feat> {
    let family = match code & 0x3 {
        1 => Family::Power,
        2 => Family::Flurry,
        3 => Family::Critical,
        _ => return None,
    };
    let rank = ((code >> 2) & 0x3).clamp(1, 3);
    let ranged = (code >> 4) & 1 != 0;
    Some(Feat {
        family,
        rank,
        ranged,
    })
}

/// The `feat.2da` rows of the active combat feats, ranks 1 to 3.
const FEAT_ROWS: [(Family, bool, [u16; 3]); 6] = [
    (Family::Power, false, rows::POWER_ATTACK),
    (Family::Power, true, rows::POWER_BLAST),
    (Family::Flurry, false, rows::FLURRY),
    (Family::Flurry, true, rows::RAPID_SHOT),
    (Family::Critical, false, rows::CRITICAL_STRIKE),
    (Family::Critical, true, rows::SNIPER_SHOT),
];

/// The active combat feat of `feat.2da` row `row`.
pub fn feat_of(row: u16) -> Option<Feat> {
    FEAT_ROWS.iter().find_map(|&(family, ranged, rows)| {
        let rank = rows.iter().position(|&r| r == row)?;
        Some(Feat {
            family,
            rank: rank as u8 + 1,
            ranged,
        })
    })
}

/// The highest rank of `list` that `entity` has (`0..=list.len()`).
pub fn rank_of(entity: u32, list: &[u16]) -> u8 {
    list.iter()
        .rposition(|&row| host::has_feat(entity, row))
        .map_or(0, |i| i as u8 + 1)
}

/// Force Focus / Advanced / Mastery DC bonus (`+1 / +2 / +4`, spec section 4.4).
pub fn force_focus_dc(entity: u32) -> i32 {
    [0, 1, 2, 4][usize::from(rank_of(entity, &rows::FORCE_FOCUS).min(3))]
}

/// Base Force power save DC before TSL Form adjustments (spec section 4.4):
/// `5 + caster_level + WIS_mod + CHA_mod + ForceFocus`.
pub fn base_force_dc(entity: u32, sheet: &CombatSheetView) -> i32 {
    5 + i32::from(sheet.level_total)
        + i32::from(sheet.ability_mods[WIS])
        + i32::from(sheet.ability_mods[CHA])
        + force_focus_dc(entity)
}

/// Force Jump rank (`0..=3`) of `entity`.
pub fn force_jump_rank(entity: u32) -> u8 {
    rank_of(entity, &rows::FORCE_JUMP)
}

/// Opening Force Jump strike attack bonus (`+4` for all ranks) and damage bonus
/// (`+1` Rank I, `+2` Improved, `+4` Master).
pub fn force_jump_bonuses(rank: u8) -> (i32, i32) {
    match rank {
        1 => (4, 1),
        2 => (4, 2),
        3.. => (4, 4),
        _ => (0, 0),
    }
}

/// Precise Shot rank (`0..=5`) of `entity`.
pub fn precise_shot_rank(entity: u32) -> u8 {
    rank_of(entity, &rows::PRECISE_SHOT)
}

/// Precise Shot I–V ranged damage bonus (`+1/+2/+4/+6/+8`, `data/rules/feats.toml`).
pub fn precise_shot_damage(rank: u8) -> i32 {
    [0, 1, 2, 4, 6, 8][usize::from(rank.min(5))]
}

/// Precise Shot I–V penalty to enemy blaster bolt deflection (`-2/-4/-6/-8/-10`).
pub fn precise_shot_deflect_penalty(rank: u8) -> i32 {
    [0, 2, 4, 6, 8, 10][usize::from(rank.min(5))]
}

/// TSL prestige weapon damage bonus: Increase Melee Damage I–III (`172..=174`,
/// melee only) and Increase Combat Damage I–III (`153..=155`, all weapons).
pub fn prestige_damage_bonus(entity: u32, is_ranged: bool, game: u8) -> i32 {
    if game != TSL {
        return 0;
    }
    let combat = i32::from(rank_of(entity, &rows::INCREASE_COMBAT_DAMAGE)) * 2;
    let melee = if is_ranged {
        0
    } else {
        i32::from(rank_of(entity, &rows::INCREASE_MELEE_DAMAGE)) * 2
    };
    combat + melee
}

/// TSL Unarmed Specialist I–VIII (`1d4..8d4`) + Echani Strike I–III (`1d4..3d4`)
/// total `d4` dice count for unarmed attacks.
pub fn unarmed_extra_d4(entity: u32, game: u8) -> u32 {
    if game != TSL {
        return 0;
    }
    u32::from(rank_of(entity, &rows::UNARMED_SPECIALIST))
        + u32::from(rank_of(entity, &rows::ECHANI_STRIKE))
}

/// What an active feat changes in one round.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct FeatMods {
    pub attack: i32,
    pub defense: i32,
    pub damage: i32,
    pub crit_mult: i32,
    pub extra_attacks: i32,
    /// Critical Strike and Sniper Shot widen the threat range by this many
    /// times the weapon's base range.
    pub threat_rank: i32,
    /// TSL Power Attack / Power Blast triggers Knockback on first main-hand crit.
    pub knockback_on_crit: bool,
}

/// Computes exact K1 vs TSL active feat modifiers.
///
/// - Power Attack / Power Blast:
///   - K1: `-3` attack, `0` defense, `+5 / +8 / +10` damage, `0` crit mult.
///   - TSL: `-3` attack, `0` defense, `+3 / +7 / +12` damage, `+1x` crit mult,
///     Knockback on first main-hand crit.
/// - Flurry / Rapid Shot:
///   - K1: `(-4/-4, -2/-2, -1/-1)` attack/defense, `+1` extra main-hand attack.
///   - TSL Flurry: `(-4/-2, -2/-1, 0/0)` attack/defense, `+1` extra attack.
///   - TSL Rapid Shot: `(-4/-2, -2/-1, 0/-1)` attack/defense (eased toward 0 by
///     `rapid_shot_item_bonus`), `+1` extra attack.
/// - Critical Strike / Sniper Shot:
///   - `0` attack, `-5` defense (except TSL Master Rank III which has `0`),
///     threat range multiplier `2x / 3x / 4x` (`threat_rank = 1 / 2 / 3`).
pub fn feat_mods(feat: Option<Feat>, game: u8, rapid_shot_item_bonus: i32) -> FeatMods {
    let Some(feat) = feat else {
        return FeatMods::default();
    };
    let r = usize::from(feat.rank.clamp(1, 3) - 1);
    let tsl = game == TSL;
    match feat.family {
        Family::Power => FeatMods {
            attack: -3,
            defense: 0,
            damage: if tsl { [3, 7, 12][r] } else { [5, 8, 10][r] },
            crit_mult: i32::from(tsl),
            knockback_on_crit: tsl,
            ..FeatMods::default()
        },
        Family::Flurry => {
            let (attack, defense) = match (tsl, feat.ranged) {
                (false, _) => ([-4, -2, -1][r], [-4, -2, -1][r]),
                (true, false) => ([-4, -2, 0][r], [-2, -1, 0][r]),
                (true, true) => {
                    let ease = rapid_shot_item_bonus.max(0);
                    let atk = ([-4, -2, 0][r] + ease).min(0);
                    let def = ([-2, -1, -1][r] + ease).min(0);
                    (atk, def)
                }
            };
            FeatMods {
                attack,
                defense,
                extra_attacks: 1,
                ..FeatMods::default()
            }
        }
        Family::Critical => FeatMods {
            attack: 0,
            defense: if tsl && feat.rank == 3 { 0 } else { -5 },
            threat_rank: i32::from(feat.rank),
            ..FeatMods::default()
        },
    }
}

/// Ability modifier used for an attack roll with `w` (spec section 2.2):
/// - Unarmed: always `STR`.
/// - Ranged: always `DEX`.
/// - Lightsaber: `max(STR, DEX)` automatically in K1; requires `Finesse: Lightsabers`
///   (`193`) in TSL.
/// - Other melee / baton: `STR`, or `max(STR, DEX)` with `Finesse: Melee Weapons`
///   (`194`) in TSL.
pub fn attack_ability_mod(sheet: &CombatSheetView, w: &WeaponView, game: u8) -> i32 {
    let s = i32::from(sheet.ability_mods[STR]);
    let d = i32::from(sheet.ability_mods[DEX]);
    let present = w.weapon_flags & weapon_flags::PRESENT != 0;
    let ext = w.weapon_flags_ext;
    if !present || ext & weapon_flags_ext::UNARMED != 0 {
        return s;
    }
    if ext & weapon_flags_ext::RANGED != 0 {
        return d;
    }
    let finesse = if ext & weapon_flags_ext::LIGHTSABER != 0 {
        game == K1 || sheet.sheet_flags & sheet_flags::FINESSE_LIGHTSABER != 0
    } else {
        game == TSL && sheet.sheet_flags & sheet_flags::FINESSE_MELEE != 0
    };
    if finesse { s.max(d) } else { s }
}

/// Two-Weapon Fighting and Superior TWF attack modifier for `hand` (`0` main,
/// `1` off-hand) (spec section 2.3).
pub fn two_weapon_mod(sheet: &CombatSheetView, hand: usize, game: u8) -> i32 {
    let rank = usize::from(sheet.twf_rank.min(3));
    let balanced = sheet.weapons[1].weapon_flags & weapon_flags::BALANCED != 0
        || sheet.weapons[0].weapon_flags & weapon_flags::DOUBLE != 0;
    let superior = if game == TSL {
        let s = usize::from(sheet.superior_twf_rank.min(3));
        if hand == 0 {
            [0, 1, 2, 2][s]
        } else {
            [0, 0, 0, 1][s]
        }
    } else {
        0
    };
    let base = match (hand, balanced) {
        (0, false) => [-6, -6, -4, -2][rank],
        (0, true) => [-4, -4, -2, 0][rank],
        _ => [-10, -6, -4, -2][rank],
    };
    base + superior
}

/// Melee-vs-ranged attacker bonus: `+10` in K1; `+6 -> +4 -> +2` in TSL based
/// on the defender's Close Combat / Improved Close Combat rank.
pub fn melee_vs_ranged_bonus(defender_close_combat_rank: u8, game: u8) -> i32 {
    if game == K1 {
        10
    } else {
        (6 - 2 * i32::from(defender_close_combat_rank.min(2))).max(2)
    }
}

/// Close proximity ranged bonus (`<= 10.0 m`): `+10` in K1; `0 -> +1 -> +2` in
/// TSL based on the attacker's Close Combat / Improved Close Combat rank.
pub fn close_proximity_ranged_bonus(attacker_close_combat_rank: u8, game: u8) -> i32 {
    if game == K1 {
        10
    } else {
        i32::from(attacker_close_combat_rank.min(2))
    }
}

/// Critical Strike / Sniper Shot Fortitude save DC against 6.0 s Stun:
/// `dc_base + level_total + STR_mod` (Critical Strike) or
/// `dc_base + level_total + INT_mod` (Sniper Shot).
pub fn crit_stun_dc(sheet: &CombatSheetView, ranged: bool, dc_base: i32) -> i32 {
    let key = if ranged { INT } else { STR };
    dc_base + i32::from(sheet.level_total) + i32::from(sheet.ability_mods[key])
}

/// TSL Power Attack / Power Blast Knockback Fortitude save DC on first
/// main-hand critical hit: `level_total + 2 * STR_mod` (Power Attack) or
/// `level_total + 2 * DEX_mod` (Power Blast).
pub fn power_knockback_dc(sheet: &CombatSheetView, ranged: bool) -> i32 {
    let key = if ranged { DEX } else { STR };
    i32::from(sheet.level_total) + 2 * i32::from(sheet.ability_mods[key])
}
