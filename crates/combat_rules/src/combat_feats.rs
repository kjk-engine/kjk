//! Active and passive combat feat rules shared between real-time combat (`sim`)
//! and Classic combat (`combat_rtwp`).
//!
//! Where both modes compute the same rule, one implementation lives here.
//! Where they differ (Keen + Critical Strike stacking, Critical Strike defense
//! and stun, Sniper Shot attack bonus, TSL Power Attack/Blast scaling, TWF tier
//! counting and dual pistols, close-proximity ranged and melee-vs-ranged
//! bonuses, TSL-only gating, and Wookiee Toughness tier counting), both
//! versions live side by side with explicit names so neither mode changes
//! behaviour.

use crate::rows::{Delivery, Feats, Game, best_tier, by_rank, by_tier, count_tier, feats};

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
#[inline]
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
#[inline]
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
    (Family::Power, false, feats::POWER_ATTACK),
    (Family::Power, true, feats::POWER_BLAST),
    (Family::Flurry, false, feats::FLURRY_RANKS),
    (Family::Flurry, true, feats::RAPID_SHOT),
    (Family::Critical, false, feats::CRITICAL_STRIKE),
    (Family::Critical, true, feats::SNIPER_SHOT),
];

/// Converts a compact 1-byte active feat tag (`encode_feat`) back to its
/// `feat.2da` row ID for HUD queue icon display (0 when none).
#[inline]
pub fn feat_row(code: u8) -> u16 {
    let Some(feat) = decode_feat(code) else {
        return 0;
    };
    let idx = usize::from(feat.rank.saturating_sub(1)).min(2);
    FEAT_ROWS
        .iter()
        .find_map(|&(family, ranged, rows)| {
            (family == feat.family && ranged == feat.ranged).then_some(rows[idx])
        })
        .unwrap_or(0)
}

/// The active combat feat of `feat.2da` row `row`.
#[inline]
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

/// What an active feat changes in one Classic combat round.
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

/// Rulebook-driven Classic combat active feat parameters.
#[derive(Clone, Copy, Debug)]
pub struct ClassicFeatRules {
    pub rapid_shot_attack: [i32; 3],
    pub rapid_shot_defense: [i32; 3],
    pub rapid_shot_property_ease: i32,
    pub special_attack_defense: [i32; 3],
    pub sniper_property_attack_tsl: i32,
}

impl ClassicFeatRules {
    /// Builds [`ClassicFeatRules`] from a live [`rules::RuleBook`].
    #[inline]
    pub fn from_book(book: &rules::RuleBook) -> Self {
        let f = &book.rtwp.feats;
        Self {
            rapid_shot_attack: [
                f.rapid_shot_attack_1,
                f.rapid_shot_attack_2,
                f.rapid_shot_attack_3,
            ],
            rapid_shot_defense: [
                f.rapid_shot_defense_1,
                f.rapid_shot_defense_2,
                f.rapid_shot_defense_3,
            ],
            rapid_shot_property_ease: f.rapid_shot_property_ease,
            special_attack_defense: [
                f.special_attack_defense_1,
                f.special_attack_defense_2,
                f.special_attack_defense_3,
            ],
            sniper_property_attack_tsl: f.sniper_property_attack_tsl,
        }
    }
}

/// Computes Classic (`combat_rtwp`) K1 vs TSL active feat modifiers.
#[inline]
pub fn feat_mods_classic(
    feat: Option<Feat>,
    game: Game,
    rapid_shot_prop: bool,
    sniper_prop: bool,
    rules: &ClassicFeatRules,
) -> FeatMods {
    let Some(feat) = feat else {
        return FeatMods::default();
    };
    let idx = usize::from(feat.rank.clamp(1, 3) - 1);
    let tsl = game == Game::Tsl;
    match feat.family {
        Family::Power => FeatMods {
            attack: -3,
            defense: 0,
            damage: if tsl {
                [3, 7, 12][idx]
            } else {
                [5, 8, 10][idx]
            },
            crit_mult: i32::from(tsl),
            knockback_on_crit: tsl,
            ..FeatMods::default()
        },
        Family::Flurry => {
            let (attack, defense) = if feat.ranged {
                let ease = if rapid_shot_prop {
                    rules.rapid_shot_property_ease
                } else {
                    0
                };
                let atk = (-rules.rapid_shot_attack[idx] + ease).min(0);
                let def = -rules.rapid_shot_defense[idx];
                (atk, def)
            } else if tsl {
                ([-4, -2, 0][idx], [-2, -1, 0][idx])
            } else {
                ([-4, -2, -1][idx], [-4, -2, -1][idx])
            };
            FeatMods {
                attack,
                defense,
                extra_attacks: 1,
                ..FeatMods::default()
            }
        }
        Family::Critical => FeatMods {
            attack: if tsl && feat.ranged && sniper_prop {
                rules.sniper_property_attack_tsl
            } else {
                0
            },
            defense: -rules.special_attack_defense[idx],
            threat_rank: i32::from(feat.rank),
            ..FeatMods::default()
        },
    }
}

/// Classic (`combat_rtwp`) critical threat range width (`1..=19`).
///
/// `crit_threat_with_keen` already includes Keen's doubling; Keen and Critical
/// Strike / Sniper Shot stack additively on base width `W_0`, then TSL Form
/// (`form_threat_delta`) shifts the final width.
#[inline]
pub fn threat_width_classic(
    crit_threat_with_keen: u8,
    has_keen: bool,
    threat_rank: i32,
    form_threat_delta: i32,
) -> i32 {
    let width_with_keen = i32::from(crit_threat_with_keen.max(1));
    let base = if has_keen {
        (width_with_keen / 2).max(1)
    } else {
        width_with_keen
    };
    (width_with_keen + threat_rank * base + form_threat_delta).clamp(1, 19)
}

/// Real-time (`sim`) melee Power Attack `(damage_bonus, attack_penalty)` for a
/// 1-based tier (`0` returns `None`).
#[inline]
pub fn power_attack_realtime_with_rules(tier: u8, book: &rules::RuleBook) -> Option<(i8, i8)> {
    let idx = usize::from(tier.min(3)).checked_sub(1)?;
    let styles = &book.saber_moves.styles;
    Some((styles.power_attack[idx], styles.power_attack_penalty))
}

/// Real-time (`sim`) melee Critical Strike threat width: multiplies
/// `crit_threat` (already including Keen if present) by `2x / 3x / 4x` for
/// tier `1 / 2 / 3` (`0` leaves `crit_threat` unchanged).
#[inline]
pub fn critical_strike_threat_realtime_with_rules(
    crit_threat: u8,
    tier: u8,
    book: &rules::RuleBook,
) -> u8 {
    let Some(idx) = usize::from(tier.min(3)).checked_sub(1) else {
        return crit_threat;
    };
    crit_threat
        .max(1)
        .saturating_mul(idx as u8 + book.saber_moves.styles.critical_threat)
}

/// Melee Flurry attack penalty (positive magnitude) for a 1-based `rank` in
/// `game` (`0` returns `0`). Matches both K1 (`4 / 2 / 1`) and TSL (`4 / 2 / 0`).
#[inline]
pub fn flurry_attack_penalty_with_rules(rank: u8, game: Game, book: &rules::RuleBook) -> i8 {
    let Some(idx) = usize::from(rank.min(3)).checked_sub(1) else {
        return 0;
    };
    let styles = &book.saber_moves.styles;
    match game {
        Game::K1 => styles.flurry_penalty[idx],
        Game::Tsl => styles.flurry_penalty_tsl[idx],
    }
}

/// Melee Flurry defence penalty (positive magnitude) for a 1-based `rank` in
/// `game` (`0` returns `0`). Matches both K1 (`4 / 2 / 1`) and TSL (`2 / 1 / 0`).
#[inline]
pub fn flurry_defence_penalty_with_rules(rank: u8, game: Game, book: &rules::RuleBook) -> i8 {
    let Some(idx) = usize::from(rank.min(3)).checked_sub(1) else {
        return 0;
    };
    let styles = &book.saber_moves.styles;
    match game {
        Game::K1 => styles.flurry_defence[idx],
        Game::Tsl => styles.flurry_defence_tsl[idx],
    }
}

/// Real-time (`sim`) Power Blast `(damage_bonus, attack_penalty)` for tier
/// `1..=3`.
#[inline]
pub fn power_blast_realtime_with_rules(tier: u8, book: &rules::RuleBook) -> (i8, i8) {
    let pb = &book.feats.specials.power_blast;
    let idx = usize::from(tier.clamp(1, 3) - 1);
    (pb.damage[idx], pb.attack_penalty)
}

/// Real-time (`sim`) Rapid Shot `(attack_delta, defence_delta)` exposure for
/// tier `1..=3` (signed penalties as stored in `rules`).
#[inline]
pub fn rapid_shot_exposure_realtime_with_rules(tier: u8, book: &rules::RuleBook) -> (i8, i8) {
    let penalty = book.feats.specials.rapid_shot.penalty[usize::from(tier.clamp(1, 3) - 1)];
    (penalty, penalty)
}

/// Real-time (`sim`) Sniper Shot `(threat_times, attack_bonus, defence_delta)`
/// for tier `1..=3`.
#[inline]
pub fn sniper_shot_realtime_with_rules(tier: u8, book: &rules::RuleBook) -> (u8, i8, i8) {
    let ss = &book.feats.specials.sniper_shot;
    let idx = usize::from(tier.clamp(1, 3) - 1);
    (
        ss.threat_times[idx],
        ss.attack_bonus[idx],
        ss.defence_penalty,
    )
}

/// Classic (`combat_rtwp`) opening Force Jump strike `(attack, damage)`
/// bonuses (`0 / +2 / +4` for Force Jump I, II and III in both games).
#[inline]
pub fn force_jump_bonuses_classic(rank: u8, attack: &[i32; 3], damage: &[i32; 3]) -> (i32, i32) {
    if rank == 0 {
        return (0, 0);
    }
    let idx = usize::from(rank.min(3) - 1);
    (attack[idx], damage[idx])
}

/// Precise Shot I to V ranged damage bonus (`+1/+2/+4/+6/+8`), by 1-based rank.
#[inline]
pub fn precise_shot_damage_by_rank_with_rules(rank: u8, book: &rules::RuleBook) -> i64 {
    by_rank(rank, &book.feats.precise_shot.damage, 0)
}

/// Precise Shot I to V ranged damage bonus from `feats`.
#[inline]
pub fn precise_shot_damage_with_rules(
    feats: &Feats,
    is_ranged: bool,
    book: &rules::RuleBook,
) -> i64 {
    if !is_ranged {
        return 0;
    }
    by_tier(
        feats,
        &feats::PRECISE_SHOT,
        &book.feats.precise_shot.damage,
        0,
    )
}

/// Increase Combat Damage I–III (all weapons) and Increase Melee Damage I–III
/// (non-ranged weapons): highest non-stacking flat damage bonus from ranks.
#[inline]
pub fn increase_damage_by_ranks_with_rules(
    combat_rank: u8,
    melee_rank: u8,
    is_ranged: bool,
    book: &rules::RuleBook,
) -> i64 {
    let inc = &book.feats.increase_damage;
    let combat = by_rank(combat_rank, &inc.combat, 0);
    let melee = if is_ranged {
        0
    } else {
        by_rank(melee_rank, &inc.melee, 0)
    };
    combat.max(melee)
}

/// Real-time (`sim`) Increase Combat / Melee Damage bonus from `feats` (applies
/// in both games when TSL feats are lent).
#[inline]
pub fn increase_damage_with_rules(feats: &Feats, is_ranged: bool, book: &rules::RuleBook) -> i64 {
    let combat_rank = best_tier(feats, &feats::INCREASE_COMBAT_DAMAGE) as u8;
    let melee_rank = best_tier(feats, &feats::INCREASE_MELEE_DAMAGE) as u8;
    increase_damage_by_ranks_with_rules(combat_rank, melee_rank, is_ranged, book)
}

/// Classic (`combat_rtwp`) prestige weapon damage bonus (TSL-only).
#[inline]
pub fn prestige_damage_classic_with_rules(
    combat_rank: u8,
    melee_rank: u8,
    is_ranged: bool,
    game: Game,
    book: &rules::RuleBook,
) -> i32 {
    if game != Game::Tsl {
        return 0;
    }
    increase_damage_by_ranks_with_rules(combat_rank, melee_rank, is_ranged, book) as i32
}

/// Unarmed Specialist I to VIII extra `d4` dice count.
#[inline]
pub fn unarmed_dice_with_rules(feats: &Feats, is_unarmed: bool, book: &rules::RuleBook) -> u8 {
    if !is_unarmed {
        return 0;
    }
    by_tier(
        feats,
        &feats::UNARMED_SPECIALIST,
        &book.feats.unarmed_specialist.dice,
        0,
    )
}

/// Echani Strike I to III extra `d4` dice count.
#[inline]
pub fn echani_strike_dice_with_rules(
    feats: &Feats,
    is_unarmed: bool,
    book: &rules::RuleBook,
) -> u8 {
    if !is_unarmed {
        return 0;
    }
    by_tier(
        feats,
        &feats::ECHANI_STRIKE,
        &book.feats.echani_strike.dice,
        0,
    )
}

/// Echani Strike I to III knockdown chance percentage on an unarmed hit.
#[inline]
pub fn echani_strike_knockdown_with_rules(
    feats: &Feats,
    is_unarmed: bool,
    book: &rules::RuleBook,
) -> u8 {
    if !is_unarmed {
        return 0;
    }
    by_tier(
        feats,
        &feats::ECHANI_STRIKE,
        &book.feats.echani_strike.chance,
        0,
    )
}

/// Classic (`combat_rtwp`) TSL-only Unarmed Specialist + Echani Strike total
/// extra `d4` dice count.
#[inline]
pub fn unarmed_extra_d4_classic_with_rules(
    unarmed_rank: u8,
    echani_rank: u8,
    game: Game,
    book: &rules::RuleBook,
) -> u32 {
    if game != Game::Tsl {
        return 0;
    }
    u32::from(by_rank(
        unarmed_rank,
        &book.feats.unarmed_specialist.dice,
        0,
    )) + u32::from(by_rank(echani_rank, &book.feats.echani_strike.dice, 0))
}

/// Repulsor, Electrical and Gravitonic Strike extra electrical dice on an
/// unarmed attack.
#[inline]
pub fn repulsor_strike_dice_with_rules(
    feats: &Feats,
    is_unarmed: bool,
    book: &rules::RuleBook,
) -> u8 {
    if !is_unarmed {
        return 0;
    }
    by_tier(
        feats,
        &feats::REPULSOR_STRIKE,
        &book.feats.repulsor_strike.dice,
        0,
    )
}

/// Repulsor, Electrical and Gravitonic Strike Slow chance percentage on an
/// unarmed attack.
#[inline]
pub fn repulsor_strike_slow_with_rules(
    feats: &Feats,
    is_unarmed: bool,
    book: &rules::RuleBook,
) -> u8 {
    if !is_unarmed {
        return 0;
    }
    by_tier(
        feats,
        &feats::REPULSOR_STRIKE,
        &book.feats.repulsor_strike.chance,
        0,
    )
}

/// Assassin Protocols I to III critical hit remaining-vitality divisor (`4 / 3 / 2`).
#[inline]
pub fn assassin_protocol_divisor_with_rules(feats: &Feats, book: &rules::RuleBook) -> Option<i32> {
    let divisor = by_tier(
        feats,
        &feats::ASSASSIN_PROTOCOLS,
        &book.feats.assassin_protocols.divisor,
        0,
    );
    (divisor > 0).then_some(divisor)
}

/// Targeting I to VIII ranged attack bonus.
#[inline]
pub fn targeting_with_rules(feats: &Feats, is_ranged: bool, book: &rules::RuleBook) -> i32 {
    if !is_ranged {
        return 0;
    }
    by_tier(feats, &feats::TARGETING, &book.feats.targeting.attack, 0)
}

/// Whether a feat in `feats` allows Stealth Mode without a stealth field
/// generator in `game`. The feat is KOTOR 1's Force Camouflage (`97`) or
/// KOTOR 2's Personal Cloaking Shield (`201`). This is only the feat half of
/// the rule. KOTOR 2's Force Camouflage powers also allow it, and
/// `sim_world::combat::passive::stealth_without_unit` checks both halves.
#[inline]
pub fn stealth_feat_without_unit(feats: &Feats, game: Game) -> bool {
    match game {
        Game::K1 => feats.has(feats::FORCE_CAMOUFLAGE),
        Game::Tsl => feats.has(feats::PERSONAL_CLOAKING_SHIELD),
    }
}

/// Real-time (`sim`) Weapon Finesse check: in KOTOR 1 lightsabers always use
/// Dexterity when higher; in KOTOR 2 they require Finesse: Lightsabers.
/// Finesse: Melee Weapons applies to other melee weapons (not unarmed) in both
/// games (for lent TSL feats).
#[inline]
pub fn finesse_realtime(feats: &Feats, delivery: Delivery, game: Game) -> bool {
    match delivery {
        Delivery::Saber(_) => game == Game::K1 || feats.has(feats::FINESSE_LIGHTSABERS),
        Delivery::Melee | Delivery::Baton => feats.has(feats::FINESSE_MELEE_WEAPONS),
        Delivery::Unarmed | Delivery::Blaster(_) => false,
    }
}

/// Classic (`combat_rtwp`) attack ability modifier: unarmed uses `STR`, ranged
/// uses `DEX`, lightsabers use `max(STR, DEX)` in K1 or with Finesse:
/// Lightsabers in TSL, and other melee/baton weapons use `max(STR, DEX)` with
/// Finesse: Melee Weapons in TSL only.
#[inline]
#[allow(clippy::too_many_arguments)]
pub const fn attack_ability_mod_classic(
    str_mod: i32,
    dex_mod: i32,
    present: bool,
    unarmed: bool,
    ranged: bool,
    lightsaber: bool,
    finesse_lightsaber: bool,
    finesse_melee: bool,
    game: Game,
) -> i32 {
    if !present || unarmed {
        return str_mod;
    }
    if ranged {
        return dex_mod;
    }
    let finesse = if lightsaber {
        matches!(game, Game::K1) || finesse_lightsaber
    } else {
        matches!(game, Game::Tsl) && finesse_melee
    };
    if finesse && dex_mod > str_mod {
        dex_mod
    } else {
        str_mod
    }
}

/// Classic (`combat_rtwp`) Two-Weapon Fighting and TSL-only Superior TWF
/// attack modifier for `hand` (`0` main, `1` off-hand).
#[inline]
pub fn two_weapon_mod_classic_with_rules(
    twf_rank: u8,
    superior_twf_rank: u8,
    balanced: bool,
    hand: usize,
    game: Game,
    book: &rules::RuleBook,
) -> i32 {
    let tw = &book.feats.two_weapon;
    let rank = usize::from(twf_rank.min(3));
    let superior = if game == Game::Tsl {
        if hand == 0 {
            by_rank(superior_twf_rank, &tw.superior_main, 0)
        } else {
            by_rank(superior_twf_rank, &tw.superior_off, 0)
        }
    } else {
        0
    };
    let base = if hand == 0 {
        tw.main_hand[rank] + if balanced { tw.balanced } else { 0 }
    } else {
        tw.off_hand[rank]
    };
    base + superior
}

/// Real-time (`sim`) Two-Weapon Fighting attack modifier when dual-wielding or
/// using a double-bladed weapon: counts TWF rows (`count_tier`), applies
/// Superior TWF in both games (for lent TSL feats), and adds `pair_aim` for
/// dual pistols (capped at `0` so dual pistols never gain a net bonus above a
/// single pistol).
#[inline]
pub fn two_weapon_mod_realtime_with_rules(
    feats: &Feats,
    balanced: bool,
    pistol_pair: bool,
    hand: u8,
    book: &rules::RuleBook,
) -> i32 {
    let tier = count_tier(feats, &feats::TWO_WEAPON_FIGHTING).min(3) as usize;
    let tw = &book.feats.two_weapon;
    let base = if hand == 1 {
        let superior = by_tier(feats, &feats::SUPERIOR_TWO_WEAPON, &tw.superior_off, 0);
        tw.off_hand[tier] + superior
    } else {
        let superior = by_tier(feats, &feats::SUPERIOR_TWO_WEAPON, &tw.superior_main, 0);
        let balanced_bonus = if balanced { tw.balanced } else { 0 };
        tw.main_hand[tier] + balanced_bonus + superior
    };
    if pistol_pair {
        (base + book.weapons.pistol.pair_aim).min(0)
    } else {
        base
    }
}

/// Dueling attack/defense bonus (`0..=3`) when eligible.
#[inline]
pub const fn dueling_bonus(rank: u8, eligible: bool) -> i32 {
    if !eligible {
        return 0;
    }
    if rank > 3 { 3 } else { rank as i32 }
}

/// Classic (`combat_rtwp`) melee-vs-ranged attacker bonus: `+10` in K1;
/// `+6 -> +4 -> +2` in TSL based on defender's Close Combat rank.
#[inline]
pub const fn melee_vs_ranged_bonus_classic(defender_close_combat_rank: u8, game: Game) -> i32 {
    if matches!(game, Game::K1) {
        10
    } else {
        let rank = if defender_close_combat_rank > 2 {
            2
        } else {
            defender_close_combat_rank as i32
        };
        let bonus = 6 - 2 * rank;
        if bonus < 2 { 2 } else { bonus }
    }
}

/// Classic (`combat_rtwp`) close-proximity ranged bonus (`<= 5.0 m`): `+10` in
/// K1; `0 -> +1 -> +2` in TSL based on attacker's Close Combat rank.
#[inline]
pub const fn close_proximity_ranged_bonus_classic(
    attacker_close_combat_rank: u8,
    game: Game,
) -> i32 {
    if matches!(game, Game::K1) {
        10
    } else if attacker_close_combat_rank > 2 {
        2
    } else {
        attacker_close_combat_rank as i32
    }
}

/// Real-time (`sim`) Close Combat ranged attack bonus within `short_range_m`
/// (`10 m` in both games).
#[inline]
pub fn close_combat_realtime_with_rules(
    feats: &Feats,
    is_ranged: bool,
    distance_m: f32,
    book: &rules::RuleBook,
) -> i32 {
    let cc = &book.feats.close_combat;
    if !is_ranged || distance_m > cc.short_range_m {
        return 0;
    }
    by_tier(feats, &feats::CLOSE_COMBAT, &cc.attack, 0)
}

/// Dual Strike, Improved and Master flanking attack bonus (`+2 / +4 / +6`).
#[inline]
pub fn dual_strike_with_rules(feats: &Feats, book: &rules::RuleBook) -> i32 {
    by_tier(
        feats,
        &feats::DUAL_STRIKE,
        &book.feats.dual_strike.attack,
        0,
    )
}

/// Superior Weapon Focus: Lightsaber I to III attack bonus (`+1 / +2 / +3`).
#[inline]
pub fn superior_weapon_focus_with_rules(
    feats: &Feats,
    is_saber: bool,
    book: &rules::RuleBook,
) -> i32 {
    if !is_saber {
        return 0;
    }
    by_tier(
        feats,
        &feats::SUPERIOR_WEAPON_FOCUS_LIGHTSABER,
        &book.feats.superior_focus.attack,
        0,
    )
}

/// Whether Evasion spares `feats`' holder half damage on a successful Reflex
/// save against a blast.
#[inline]
pub fn evades(feats: &Feats) -> bool {
    feats.has(feats::EVASION)
}

/// Conditioning, Improved, Master: `+1 / +2 / +3` to every save.
#[inline]
pub fn save_bonus(feats: &Feats) -> i32 {
    count_tier(feats, &feats::CONDITIONING)
}

/// Uncanny Dodge 1 and 2 grenade Reflex save bonus.
#[inline]
pub fn grenade_save_bonus_with_rules(feats: &Feats, book: &rules::RuleBook) -> i32 {
    book.feats.saves.uncanny_dodge * count_tier(feats, &feats::UNCANNY_DODGE)
}

/// Passive feat bonus to `skill` (`skills` row).
#[inline]
pub fn skill_bonus_with_rules(feats: &Feats, skill: usize, book: &rules::RuleBook) -> i32 {
    let per_tier = &book.feats.skills.line_per_tier;
    let lines: i32 = feats::SKILL_LINES
        .iter()
        .enumerate()
        .filter(|(_, (_, _, raised))| raised.contains(&skill))
        .map(|(index, (line, _, _))| per_tier[index] * count_tier(feats, line))
        .sum();
    let focus = feats::SKILL_FOCUS
        .iter()
        .filter(|(row, of)| *of == skill && feats.has(*row))
        .count() as i32;
    lines + book.feats.skills.skill_focus * focus
}

/// Whether `feats` satisfies every required feat in `needs` (Proficiency All
/// satisfies every weapon and armour proficiency in `feats::PROFICIENCIES`).
#[inline]
pub fn may_equip(feats: &Feats, needs: &[u16]) -> bool {
    let all = feats.has(feats::PROFICIENCY_ALL);
    needs
        .iter()
        .all(|need| feats.has(*need) || (all && feats::PROFICIENCIES.contains(need)))
}

/// HP added per level from Toughness, Master Toughness, and Wookiee Toughness.
#[inline]
pub fn hp_per_level_with_rules(feats: &Feats, book: &rules::RuleBook) -> i32 {
    let wookiee = count_tier(feats, &feats::WOOKIEE_TOUGHNESS).min(3) as usize;
    count_tier(feats, &feats::TOUGHNESS) + book.feats.toughness.wookiee_hp[wookiee]
}

/// Ignore Pain I to III and Inner Strength I to III: higher percentage
/// reduction across both lines (`0` when neither is held).
#[inline]
pub fn damage_reduction_percent_with_rules(feats: &Feats, book: &rules::RuleBook) -> i64 {
    let percents = &book.feats.damage_reduction.percent;
    let pain = by_tier(feats, &feats::IGNORE_PAIN, percents, 0);
    let inner = by_tier(feats, &feats::INNER_STRENGTH, percents, 0);
    pain.max(inner)
}

/// KOTOR 1 flat damage reduction from Improved Toughness and Wookiee Toughness.
#[inline]
pub fn toughness_k1_flat_with_rules(
    improved_toughness: bool,
    has_wookiee_toughness: bool,
    book: &rules::RuleBook,
) -> i64 {
    let t = &book.feats.toughness;
    let improved = if improved_toughness { t.improved_k1 } else { 0 };
    let wookiee = if has_wookiee_toughness {
        t.wookiee_flat[0]
    } else {
        0
    };
    improved + wookiee
}

/// KOTOR 2 feat damage reduction in verified TSL order:
/// (1) Ignore Pain / Inner Strength (`dr_pct`%, truncated),
/// (2) Improved Toughness (`max(improved_tsl_least, left / improved_tsl_share)`),
/// (3) Wookiee Toughness I / II / III (`wookiee_rank`).
#[inline]
pub fn toughness_tsl_reduction_with_rules(
    improved_toughness: bool,
    wookiee_rank: u8,
    dr_pct: i64,
    points: i64,
    book: &rules::RuleBook,
) -> i64 {
    if points <= 0 {
        return 0;
    }
    let t = &book.feats.toughness;
    let [one, two, three] = t.wookiee_flat;
    let [two_share, three_share] = t.wookiee_share;
    let mut left = points;
    if dr_pct > 0 {
        left = (left - left * dr_pct / 100).max(0);
    }
    if improved_toughness && left > 0 {
        let cut = (left / t.improved_tsl_share).max(t.improved_tsl_least);
        left = (left - cut).max(0);
    }
    if left > 0 {
        let wookiee = match wookiee_rank {
            0 => 0,
            1 => one,
            2 => two + (left - two).max(0) / two_share,
            _ => three + (left - three).max(0) / three_share,
        };
        left = (left - wookiee).max(0);
    }
    (points - left).clamp(0, points)
}

/// Real-time (`sim`) feat damage reduction for `points` in `game` (uses
/// `feats.count(&feats::WOOKIEE_TOUGHNESS)` for Wookiee Toughness rank).
#[inline]
pub fn toughness_realtime_with_rules(
    feats: &Feats,
    game: Game,
    points: i64,
    book: &rules::RuleBook,
) -> i64 {
    if points <= 0 {
        return 0;
    }
    let wookiee_count = feats.count(&feats::WOOKIEE_TOUGHNESS);
    let improved = feats.has(feats::IMPROVED_TOUGHNESS);
    match game {
        Game::K1 => toughness_k1_flat_with_rules(improved, wookiee_count > 0, book).min(points),
        Game::Tsl => {
            let dr_pct = damage_reduction_percent_with_rules(feats, book);
            toughness_tsl_reduction_with_rules(improved, wookiee_count, dr_pct, points, book)
        }
    }
}

/// Classic (`combat_rtwp`) Critical Strike / Sniper Shot Fortitude save DC
/// against 6.0 s Stun (`dc_base + level_total + ability_mod`).
#[inline]
pub const fn crit_stun_dc_classic(level_total: u8, ability_mod: i8, dc_base: i32) -> i32 {
    dc_base + level_total as i32 + ability_mod as i32
}

/// Classic (`combat_rtwp`) TSL Power Attack / Power Blast Knockback Fortitude
/// save DC (`level_total + 2 * ability_mod`).
#[inline]
pub const fn power_knockback_dc_classic(level_total: u8, ability_mod: i8) -> i32 {
    level_total as i32 + 2 * ability_mod as i32
}
