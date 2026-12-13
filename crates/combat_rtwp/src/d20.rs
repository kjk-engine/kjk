//! Attack rolls, attacks per round, critical hits, Blaster Bolt Deflection &
//! Reflection, Sneak Attack, saves, and damage mitigation of KOTOR 1 and
//! KOTOR 2 (spec sections 2, 3, 4 and 5).
//!
//! Every roll comes from `rng_next_u32`, and every number is deterministic so
//! the same round produces identical results across machines and platforms.

use mod_abi::UNTYPED;
use mod_abi::sim_v7::{
    CombatSheetView, SimActorSummary, WeaponView, actor_flags, cc_flags, sheet_flags, weapon_flags,
    weapon_flags_ext,
};

use crate::Rules;
use crate::feats::{self, Family, Feat, FeatMods, rows as feat_rows};
use crate::forms_tsl;
use crate::host::Host;
use crate::state::{Blow, MOST_BLOWS, blow_bits};

pub const K1: u8 = 0;
pub const TSL: u8 = 1;

/// Extra weapon flags packed in [`WeaponView::reserved`].
pub const WF_NON_DEFLECTABLE: u32 = 1 << 0;
pub const WF_RAPID_SHOT_PROP: u32 = 1 << 1;
pub const WF_SNIPER_PROP: u32 = 1 << 2;

/// Extra sheet bits packed in [`CombatSheetView::reserved`].
const SHEET_RES0_WOOKIEE: u32 = 1 << 28;
const SHEET_RES1_ATTACK_SPLIT: u32 = 1 << 30;

/// The `DealCombatBlow` outcome codes.
pub mod outcome {
    pub const HIT: u8 = 1;
    pub const CRITICAL: u8 = 2;
    pub const AUTOMATIC: u8 = 3;
    pub const PARRIED: u8 = 4;
    pub const DEFLECTED: u8 = 5;
    pub const MISS: u8 = 8;
    pub const DODGED: u8 = 9;
}

/// TSL Force Deflection & Force Redirection `spells.2da` rows.
const POWER_FORCE_DEFLECTION: u16 = 162;
const POWER_FORCE_REDIRECTION: u16 = 163;

/// The 13 damage types, as bit indices.
const DAMAGE_TYPES: usize = 13;

/// `IMMUNITY_TYPE_*` bits of `CombatSheetView::immunity_mask`.
pub const IMMUNE_MIND: u64 = 1 << 1;
pub const IMMUNE_STUN: u64 = 1 << 12;
pub const IMMUNE_KNOCKDOWN: u64 = 1 << 28;
pub const IMMUNE_SNEAK: u64 = 1 << 30;
pub const IMMUNE_CRIT: u64 = 1 << 31;

/// The conditions that leave a defender helpless: stunned, paralyzed,
/// frightened, asleep, choked, knocked down, held or caught in a Force
/// whirlwind.
const DEBILITATED: u32 = cc_flags::STUNNED
    | cc_flags::PARALYZED
    | cc_flags::FEAR
    | cc_flags::SLEEP
    | cc_flags::CHOKE
    | cc_flags::FLOORED
    | cc_flags::GRIPPED
    | cc_flags::WHIRLWIND;

/// The conditions that KOTOR counts as stunned: stunned, paralyzed,
/// frightened, horrified, asleep, choked, confused or caught in a Force
/// whirlwind. A knockdown and a grapple are not among them.
const K1_STUNNED: u32 = cc_flags::STUNNED
    | cc_flags::PARALYZED
    | cc_flags::FEAR
    | cc_flags::SLEEP
    | cc_flags::CHOKE
    | cc_flags::WHIRLWIND
    | cc_flags::CONFUSED;

/// The delivery code of a stun baton (`WeaponView::delivery`: 1 unarmed,
/// 2 a stun baton, 3 another melee weapon, 4 a lightsaber, 5 a blaster).
const BATON: u8 = 2;

/// One side of an attack: its id, its summary and its character sheet.
pub struct Side<'a> {
    pub id: u32,
    pub summary: &'a SimActorSummary,
    pub sheet: &'a CombatSheetView,
}

fn present(w: &WeaponView) -> bool {
    w.weapon_flags & weapon_flags::PRESENT != 0
}

fn ranged(w: &WeaponView) -> bool {
    present(w) && w.weapon_flags_ext & weapon_flags_ext::RANGED != 0
}

pub fn wields_ranged(sheet: &CombatSheetView) -> bool {
    ranged(&sheet.weapons[0])
}

pub fn wields_lightsaber(sheet: &CombatSheetView) -> bool {
    let w = &sheet.weapons[0];
    present(w) && w.weapon_flags_ext & weapon_flags_ext::LIGHTSABER != 0
}

pub fn has_force_jump(host: &Host<'_>, entity: u32) -> bool {
    feats::force_jump_rank(host, entity) > 0
}

/// Whether the character fights with two weapons or a double-bladed one.
fn dual(sheet: &CombatSheetView) -> bool {
    present(&sheet.weapons[1]) || sheet.weapons[0].weapon_flags & weapon_flags::DOUBLE != 0
}

/// The weapon that makes the attacks of `hand`. The off-hand attacks of a
/// double-bladed weapon use the weapon itself.
fn weapon(sheet: &CombatSheetView, hand: usize) -> &WeaponView {
    if hand == 1 && !present(&sheet.weapons[1]) {
        &sheet.weapons[0]
    } else {
        &sheet.weapons[hand]
    }
}

pub fn debilitated(summary: &SimActorSummary) -> bool {
    summary.cc_flags & DEBILITATED != 0
}

/// Whether the character is helpless in the rules of `game`. In KOTOR a
/// character is helpless while it has one of the [`K1_STUNNED`] conditions,
/// and also while it is a party member lying at 0 vitality. KOTOR 2 keeps
/// kjk's [`DEBILITATED`] set.
pub fn helpless(summary: &SimActorSummary, game: u8) -> bool {
    if game != K1 {
        return debilitated(summary);
    }
    let dying = summary.actor_flags & actor_flags::DOWNED != 0;
    summary.cc_flags & K1_STUNNED != 0 || dying
}

/// Whether `att` stands within `target`'s front 180-degree hemisphere
/// (`dot(target_facing, att_pos - target_pos) >= 0.0`).
fn in_front_arc(att: &SimActorSummary, target: &SimActorSummary) -> bool {
    let dx = att.pos_m[0] - target.pos_m[0];
    let dy = att.pos_m[1] - target.pos_m[1];
    if dx * dx + dy * dy <= 1e-8 {
        return true;
    }
    let (sin_y, cos_y) = collision::trig::sin_cos_deg(target.yaw_deg);
    dx * cos_y + dy * sin_y >= 0.0
}

/// Whether `w`'s `versus_*` bonus applies against `target`.
fn versus_matches(w: &WeaponView, target: &CombatSheetView) -> bool {
    if w.weapon_flags_ext & weapon_flags_ext::VERSUS == 0 {
        return false;
    }
    if w.versus_race < 128 {
        target.race == w.versus_race
    } else if w.versus_race < 192 {
        match w.versus_race - 128 {
            0 => true,
            1 => target.good_evil > 40 && target.good_evil < 60,
            2 => target.good_evil >= 60,
            3 => target.good_evil <= 40,
            _ => false,
        }
    } else {
        false
    }
}

/// The attack bonus of `hand` against `target` (spec sections 2.2 & 5.1),
/// without the active feat or Force Jump opening bonus.
pub fn attack_bonus(
    att: &Side,
    target: &Side,
    hand: usize,
    dist_cm: i32,
    game: u8,
    rules: &Rules,
) -> i32 {
    let sheet = att.sheet;
    let w = weapon(sheet, hand);
    let ext = w.weapon_flags_ext;
    let is_ranged = ranged(w);
    let mut ab = i32::from(sheet.bab) + feats::attack_ability_mod(sheet, w, game);
    if present(w) {
        if w.weapon_flags & weapon_flags::FOCUS != 0 {
            ab += 1;
        }
        if game == TSL && ext & weapon_flags_ext::LIGHTSABER != 0 {
            ab += i32::from(ext & weapon_flags_ext::SUPERIOR_FOCUS_MASK);
        }
        if w.weapon_flags & weapon_flags::PROFICIENT == 0 {
            ab -= 4;
        }
        if game == TSL && is_ranged {
            ab += i32::from(w.targeting_rank);
        }
    }
    let unarmed = !present(w) || ext & weapon_flags_ext::UNARMED != 0;
    let one_handed = present(w) && w.weapon_flags & weapon_flags::ONE_HANDED != 0;
    // Dueling needs one one-handed blade or pistol (never a stun baton) with
    // nothing in the left hand, or two empty hands in KOTOR 2.
    let duels = if game == K1 {
        one_handed && w.delivery != BATON
    } else {
        (one_handed && w.delivery != BATON) || unarmed
    };
    if hand == 0 && !dual(sheet) && duels {
        ab += i32::from(sheet.dueling_rank.min(3));
    }
    if dual(sheet) {
        ab += feats::two_weapon_mod(sheet, hand, game);
    }
    if !is_ranged && wields_ranged(target.sheet) {
        ab += feats::melee_vs_ranged_bonus(target.sheet.close_combat_rank, game);
    }
    if is_ranged && dist_cm <= rules.ranged_close_cm[usize::from(game.min(1))] {
        ab += feats::close_proximity_ranged_bonus(sheet.close_combat_rank, game);
    }
    if game == TSL && sheet.flanking_allies > 0 && sheet.dual_strike_rank > 0 {
        let idx = usize::from(sheet.dual_strike_rank.min(3) - 1);
        ab += rules.dual_strike_attack[idx];
    }
    // TSL signed PC Charisma modifier added to active non-PC party companions.
    if game == TSL && rules.pc_cha_attack_bonus_tsl {
        let pc_cha = ((sheet.reserved[0] >> 16) & 0xFF) as u8 as i8;
        ab += i32::from(pc_cha);
    }
    // TSL non-stacking passive party auras: Inspire Followers (+1/+2 for party
    // attacks) and Crush Opposition (-1/-2 for enemy attacks against party).
    if game == TSL {
        let att_party = att.summary.actor_flags & actor_flags::IN_PARTY != 0;
        let tgt_party = target.summary.actor_flags & actor_flags::IN_PARTY != 0;
        if att_party {
            let inspire = ((sheet.reserved[0] >> 26) & 0x3) as usize;
            if inspire > 0 {
                ab += rules.inspire_followers_passive[(inspire - 1).min(1)];
            }
        } else if tgt_party {
            let crush = ((target.sheet.reserved[0] >> 24) & 0x3) as usize;
            if crush > 0 {
                ab -= rules.crush_opposition_passive[(crush - 1).min(1)];
            }
        }
    }
    ab += forms_tsl::to_hit(sheet, target.sheet, game);
    let cap = rules.attack_effect_cap[usize::from(game.min(1))];
    let mut weapon_atk = i32::from(w.attack_bonus);
    if versus_matches(w, target.sheet) {
        weapon_atk += i32::from(w.versus_attack);
    }
    let (mut pos, mut neg) = if sheet.reserved[1] & SHEET_RES1_ATTACK_SPLIT != 0 {
        let p = (sheet.reserved[1] & 0x7FFF) as i32;
        let n = ((sheet.reserved[1] >> 15) & 0x7FFF) as i32;
        (p, n)
    } else {
        let m = i32::from(sheet.attack_effect_mod);
        (m.max(0), (-m).max(0))
    };
    if weapon_atk >= 0 {
        pos += weapon_atk;
    } else {
        neg += -weapon_atk;
    }
    ab + pos.min(cap) - neg.min(cap)
}

/// The defense of `target` against `attacker` (spec sections 2.4 & 5.1) in
/// both KOTOR 1 and KOTOR 2. The defender's Dexterity bonus and dodge bonus
/// from effects depend on the attacker:
/// - Against an attacker in stealth or invisible, only a negative Dexterity
///   bonus counts, and the dodge bonus does not count.
/// - Against an attacker that the defender sees, both count. The dodge bonus
///   counts up to `dodge_cap` (+10); dodge penalties count in full.
/// - Against an attacker that the defender does not see, neither counts.
///
/// A helpless defender loses a positive Dexterity bonus and takes
/// `-helpless_ac_penalty` (-4). In TSL, the defender's active Lightsaber Form
/// adds its target-vs-others Defense modifier.
pub fn defense_against(host: &Host<'_>, target: &Side, attacker: &Side, game: u8) -> i32 {
    let rules = host.rules();
    let is_helpless = helpless(target.summary, game);
    let dex = i32::from(target.sheet.defense_dex);
    let dodge = i32::from(target.sheet.defense_effects);
    let base = i32::from(target.sheet.defense) - dex - dodge;
    let dex_bonus = if is_helpless { dex.min(0) } else { dex };
    let hidden = attacker.sheet.sheet_flags & sheet_flags::STEALTH_ACTIVE != 0;
    let counted = if hidden {
        dex_bonus.min(0)
    } else if host.seen(target.id, attacker.id) {
        dex_bonus + dodge.min(rules.dodge_cap)
    } else {
        0
    };
    let targeted = target.summary.target_id == attacker.id;
    let form = forms_tsl::defense_mod(target.sheet, targeted, game);
    base + counted + form
        - if is_helpless {
            rules.helpless_ac_penalty
        } else {
            0
        }
}

/// Ranged discharge shot cap from `weapondischarge.2da` (identical in K1 and
/// TSL) for the attacker's ranged stance and active combat feat.
fn ranged_discharge_shots(sheet: &CombatSheetView, feat: Option<Feat>) -> usize {
    let w = &sheet.weapons[0];
    let wookiee = sheet.reserved[0] & SHEET_RES0_WOOKIEE != 0;
    let wield = match w.wield_number {
        5 | 6 | 7 | 9 => w.wield_number,
        _ if dual(sheet) => 6,
        _ if w.weapon_flags & weapon_flags::ONE_HANDED != 0 => 5,
        _ => 7,
    };
    let family = feat.map(|f| f.family);
    match (wield, family, wookiee) {
        // Single pistol (5)
        (5, None, _) => 2,
        (5, Some(Family::Flurry), _) => 4,
        (5, Some(Family::Critical | Family::Power), _) => 1,
        // Dual pistols (6)
        (6, None, _) => 4,
        (6, Some(Family::Flurry), _) => 6,
        (6, Some(Family::Critical), _) => 2,
        (6, Some(Family::Power), true) => 1,
        (6, Some(Family::Power), false) => 2,
        // Blaster rifle (7)
        (7, None, _) => 3,
        (7, Some(Family::Flurry), _) => 6,
        (7, Some(Family::Critical | Family::Power), _) => 1,
        // Heavy weapon / repeating blaster (9)
        (9, None, true) => 3,
        (9, None, false) => 6,
        (9, Some(Family::Flurry), true) => 6,
        (9, Some(Family::Flurry), false) => 12,
        (9, Some(Family::Critical), true) => 1,
        (9, Some(Family::Critical), false) => 2,
        (9, Some(Family::Power), _) => 1,
        _ => MOST_BLOWS,
    }
}

/// Attacks per round `(main_hand, off_hand)` for one round (spec section 2.6):
/// - Base: `1` main-hand attack.
/// - Dual-wield / double-bladed: `+1` off-hand attack.
/// - Flurry / Rapid Shot (all ranks I–III): `+1` main-hand attack.
/// - Force Speed and Fury / Wookiee Rage share the same slot (capped at `+2`).
/// - TSL Juyo (Form VII with lightsaber): `+1` main-hand attack.
/// - Ranged attacks in both K1 and TSL are capped by `weapondischarge.2da`'s
///   `Shots` count for the stance and feat; when capped, main-hand attacks are
///   consumed before off-hand attacks (matching dual pistols + Force Speed).
/// - Hard caps: K1 **5 APR** (`4 main + 1 off`), TSL **6 APR** (`5 main + 1 off`).
pub fn attacks(
    sheet: &CombatSheetView,
    feat: Option<Feat>,
    mods: &FeatMods,
    game: u8,
    cap: u8,
) -> (usize, usize) {
    let off = usize::from(dual(sheet));
    let speed_fury = usize::from(sheet.extra_attacks.min(2));
    let juyo = forms_tsl::extra_attacks(sheet, game);
    let main = 1 + speed_fury + juyo + mods.extra_attacks.max(0) as usize;
    let game_max_main = if game == K1 { 4 } else { 5 };
    let cap = usize::from(cap.max(2)).min(MOST_BLOWS);
    let max_main = cap.saturating_sub(off).min(game_max_main);
    let main = main.min(max_main);
    if wields_ranged(sheet) {
        let shots = ranged_discharge_shots(sheet, feat);
        let actual = (main + off).min(shots);
        let capped_main = main.min(actual);
        let capped_off = actual.saturating_sub(capped_main);
        (capped_main, capped_off)
    } else {
        (main, off)
    }
}

/// What the target does to the damage of each blow, read once per round
/// (spec section 4.5).
pub struct Mitigation {
    immunity_pct: [i8; DAMAGE_TYPES],
    resist: [u8; DAMAGE_TYPES],
    shield_types: u16,
    shield_vulnerable: u16,
    shield_cap: i32,
    shield_left: i32,
    shield_endless: bool,
    improved_toughness: bool,
    wookiee: u8,
    ignore_pain: u8,
    /// The difficulty's damage multiplier in percent.
    difficulty_pct: i32,
    game: u8,
    rules: Rules,
}

impl Mitigation {
    pub fn of(host: &Host<'_>, target: &Side, game: u8, difficulty_pct: u16) -> Self {
        let sheet = target.sheet;
        let shield_up =
            target.summary.actor_flags & mod_abi::sim_v7::actor_flags::SHIELD_ACTIVE != 0;
        let endless = sheet.sheet_flags & sheet_flags::SHIELD_ENDLESS != 0;
        Mitigation {
            immunity_pct: sheet.damage_immunity_pct,
            resist: sheet.damage_resist,
            shield_types: if shield_up {
                sheet.shield_damage_type_mask
            } else {
                0
            },
            shield_vulnerable: sheet.shield_vulnerable_mask,
            shield_cap: if sheet.shield_resist == u16::MAX {
                i32::MAX
            } else {
                i32::from(sheet.shield_resist)
            },
            shield_left: if endless {
                i32::MAX
            } else {
                i32::from(sheet.shield_remaining)
            },
            shield_endless: endless,
            improved_toughness: host.has_feat(target.id, feat_rows::IMPROVED_TOUGHNESS),
            wookiee: feats::rank_of(host, target.id, &feat_rows::WOOKIEE_TOUGHNESS),
            ignore_pain: feats::rank_of(host, target.id, &feat_rows::IGNORE_PAIN)
                .max(feats::rank_of(host, target.id, &feat_rows::INNER_STRENGTH)),
            difficulty_pct: i32::from(if difficulty_pct == 0 {
                100
            } else {
                difficulty_pct
            }),
            game,
            rules: *host.rules(),
        }
    }

    /// The damage `d` of type `t` that is left after immunity, feats and
    /// resistance, and what it drains from the target's energy shield. `apply`
    /// false only measures the damage and leaves the shield as it was.
    ///
    /// In KOTOR 2:
    /// 1. Immunity / vulnerability in percent.
    /// 2. Find the single strongest resistance among flat resistance and the
    ///    energy shield (flat wins ties). If the shield wins, drain it (with
    ///    extra drain on TSL Power Attack). Set that resistance aside.
    /// 3. Starting from post-immunity damage, subtract Ignore Pain / Inner
    ///    Strength (5%/10%/15% truncated), then Improved Toughness
    ///    (`max(2, d / 10)`), then Wookiee Toughness.
    /// 4. Subtract the set-aside resistance and floor at 0.
    /// 5. Difficulty scales the whole blow once in [`Mitigation::scaled`].
    fn mitigate(&mut self, d: i32, t: u8, power_attack: bool, apply: bool) -> (i32, i32) {
        let typed = usize::from(t) < DAMAGE_TYPES;
        let bit = if typed { 1u16 << t } else { 0 };
        if self.game == K1 {
            return self.k1_mitigate(d, bit, apply);
        }
        let rules = self.rules;
        let mut d = d.max(0);
        // 1. Immunity and vulnerability in percent.
        if typed {
            let pct = i32::from(self.immunity_pct[usize::from(t)]);
            d = if pct >= 100 { 0 } else { d * (100 - pct) / 100 };
        }
        // 2. Single strongest resistance: flat resistance vs energy shield.
        let flat = if typed {
            i32::from(self.resist[usize::from(t)])
        } else {
            0
        };
        let shield_up =
            bit & self.shield_types != 0 && (self.shield_endless || self.shield_left > 0);
        let mut best = flat;
        let mut drain = 0;
        if shield_up && self.shield_cap > flat {
            best = self.shield_cap;
            if !self.shield_endless {
                let base_rate = if bit & self.shield_vulnerable != 0 {
                    2
                } else {
                    1
                };
                let extra = if power_attack {
                    rules.power_attack_shield_drain_tsl
                } else {
                    0
                };
                let absorbed = d.min(self.shield_cap);
                let loss = absorbed * (base_rate + extra);
                if self.shield_left >= loss {
                    drain = loss;
                } else {
                    best = self.shield_left;
                    drain = self.shield_left;
                }
                if apply {
                    self.shield_left = (self.shield_left - drain).max(0);
                }
            }
        }
        // 3. Feats in TSL order: Ignore Pain / Inner Strength, Improved
        //    Toughness, Wookiee Toughness.
        if self.ignore_pain > 0 {
            let pct = rules.ignore_pain_share[usize::from(self.ignore_pain.min(3) - 1)];
            d -= d * pct / 100;
        }
        if self.improved_toughness && d > 0 {
            d -= (d / 10).max(2);
            d = d.max(0);
        }
        d -= match self.wookiee {
            0 => 0,
            1 => 2,
            2 => 5 + (d - 5).max(0) / 20,
            _ => 8 + (d - 8).max(0) / 10,
        };
        d = d.max(0);
        // 4. Subtract the single strongest resistance set aside in step 2.
        (d.saturating_sub(best).max(0), drain)
    }

    /// KOTOR's steps for the damage `d` of the damage types `mask` (bits).
    /// It returns the damage that is left and what the damage drains from
    /// the target's energy shield. The difficulty is not part of them
    /// ([`Mitigation::scaled`]).
    ///
    /// 1. Immunity ([`Mitigation::k1_immunity`]). The target ignores that
    ///    percentage of the damage, rounded down, and always at least 1 point
    ///    when its immunity is above 0. A negative immunity adds damage.
    /// 2. Resistance. Only the strongest resistance counts. The candidates
    ///    are the flat resistance against any of the types and the energy
    ///    shield's resistance, such as 300 points for every shield of
    ///    KOTOR. The flat resistance wins a tie.
    ///
    ///    When the shield counts, it loses the damage left after step 1 from
    ///    its pool, or twice that damage when the type is one the shield is
    ///    weak against. When the pool does not cover that loss, the shield
    ///    blocks only what was left in its pool and then falls.
    /// 3. Improved Toughness takes 2 points off, and Wookiee Toughness takes
    ///    2 more, against every damage type. The resistance from step 2 then
    ///    comes off, and the damage stops at 0.
    fn k1_mitigate(&mut self, d: i32, mask: u16, apply: bool) -> (i32, i32) {
        let pct = self.k1_immunity(mask);
        let mut share = pct * d / 100;
        if pct > 0 {
            share = share.max(1);
        }
        let d = d - share;
        let flat = (0..DAMAGE_TYPES)
            .filter(|&t| mask & (1 << t) != 0)
            .map(|t| i32::from(self.resist[t]))
            .max()
            .unwrap_or(0);
        let shield_up =
            mask & self.shield_types != 0 && (self.shield_endless || self.shield_left > 0);
        let mut best = flat;
        let mut drain = 0;
        if shield_up && self.shield_cap > flat {
            best = self.shield_cap;
            if !self.shield_endless {
                let rate = if mask & self.shield_vulnerable != 0 {
                    2
                } else {
                    1
                };
                let loss = rate * d.max(0);
                if self.shield_left - loss > 0 {
                    drain = loss;
                } else {
                    best = self.shield_left;
                    drain = self.shield_left;
                }
                if apply {
                    self.shield_left -= drain;
                }
            }
        }
        let toughness = 2 * (i32::from(self.improved_toughness) + i32::from(self.wookiee > 0));
        // A shield with no limit blocks up to `i32::MAX`.
        (
            d.saturating_sub(toughness).saturating_sub(best).max(0),
            drain,
        )
    }

    /// KOTOR's immunity in percent against damage of the types `mask`. The
    /// first type sets it, and each later type with a lower immunity lowers
    /// it. A type that has no immunity is replaced by the next type, so a
    /// sword of two types meets the second type's immunity when the target
    /// has none against the first. The immunity stays between -100 and 100.
    fn k1_immunity(&self, mask: u16) -> i32 {
        let mut pct = 0;
        for t in (0..DAMAGE_TYPES).filter(|&t| mask & (1 << t) != 0) {
            let p = i32::from(self.immunity_pct[t]);
            if pct == 0 || p < pct {
                pct = p;
            }
        }
        pct.clamp(-100, 100)
    }

    /// The damage of a whole blow after the difficulty: scales the blow's
    /// total once and drops the fraction, in both KOTOR 1 and KOTOR 2.
    pub fn scaled(&self, total: i32) -> i32 {
        total * self.difficulty_pct / 100
    }

    /// The damage `d` of type `t` that is left after immunity, feats and
    /// resistance, and what it drains from the target's energy shield. The
    /// caller scales the damage for the difficulty with [`Mitigation::scaled`].
    pub fn apply(&mut self, d: i32, t: u8) -> (i32, i32) {
        self.mitigate(d, t, false, true)
    }

    /// The type of `types` (bits) that the target stops least of.
    fn best_type(&mut self, d: i32, types: u16) -> u8 {
        let mut best = (UNTYPED, -1);
        for t in 0..DAMAGE_TYPES as u8 {
            if types & (1 << t) != 0 {
                let (left, _) = self.mitigate(d, t, false, false);
                if left > best.1 {
                    best = (t, left);
                }
            }
        }
        best.0
    }
}

/// Everything a round needs besides the two characters.
pub struct RoundInput {
    pub game: u8,
    pub feat: Option<Feat>,
    pub dist_cm: i32,
    pub apr_cap: u8,
    /// Difficulty setting (`0` Easy, `1` Normal, `2` Difficult) for Easy
    /// damage-die weighting (`diffsettings.2da`).
    pub difficulty: u8,
    /// Force Jump rank (`1..=3`) when this round is the opening strike of a
    /// Force Jump leap; `0` otherwise.
    pub force_jump_rank: u8,
    /// When the first blow lands, in milliseconds after the round began.
    pub first_hit_ms: u16,
}

/// The rolled blows of one round and the active feat modifiers.
pub struct Round {
    pub blows: [Blow; MOST_BLOWS],
    pub len: usize,
    pub mods: FeatMods,
}

impl Round {
    /// Updates every blow's `due_ms` using the queried animation's `first_hit_ms`.
    pub fn retime(&mut self, first_hit_ms: u16) {
        if self.len == 0 {
            return;
        }
        let spacing = SWING_MS / self.len as u32;
        let first = match u32::from(first_hit_ms) {
            0 => spacing,
            hit_ms => hit_ms.min(spacing),
        };
        for n in 0..self.len {
            self.blows[n].due_ms = (first + spacing * n as u32) as u16;
        }
    }
}

/// The half of a round in which the attacker swings, in milliseconds.
const SWING_MS: u32 = 1500;

/// Rolls every attack of one round of `att` against `target` (spec sections
/// 2 to 5). The blows land spread over the first 1.5 seconds of the round.
pub fn roll_round(
    host: &mut Host<'_>,
    att: &Side,
    target: &Side,
    input: &RoundInput,
    mit: &mut Mitigation,
) -> Round {
    let game = input.game;
    let rules = *host.rules();
    let main_w = weapon(att.sheet, 0);
    let rapid_prop = main_w.reserved & WF_RAPID_SHOT_PROP != 0;
    let sniper_prop = main_w.reserved & WF_SNIPER_PROP != 0;
    let mods = feats::feat_mods(input.feat, game, rapid_prop, sniper_prop, &rules);
    let (main, off) = attacks(att.sheet, input.feat, &mods, game, input.apr_cap);
    let total = main + off;
    let defense = defense_against(host, target, att, game);
    let mut out = Round {
        blows: [Blow::default(); MOST_BLOWS],
        len: 0,
        mods,
    };
    let spacing = SWING_MS / total as u32;
    let first = match u32::from(input.first_hit_ms) {
        0 => spacing,
        hit_ms => hit_ms.min(spacing),
    };
    for n in 0..total {
        // The off-hand attack comes second, after the first main-hand one.
        let hand = usize::from(off == 1 && n == 1);
        let opening_leap = n == 0 && hand == 0 && input.force_jump_rank > 0;
        let hand_w = weapon(att.sheet, hand);
        let hand_mods = feats::feat_mods(
            input.feat,
            game,
            hand_w.reserved & WF_RAPID_SHOT_PROP != 0,
            hand_w.reserved & WF_SNIPER_PROP != 0,
            &rules,
        );
        let mut blow = roll_attack(
            host,
            att,
            target,
            hand,
            opening_leap,
            defense,
            input,
            &hand_mods,
            mit,
        );
        blow.hand = hand as u8;
        blow.due_ms = (first + spacing * n as u32) as u16;
        if n == 0 {
            blow.flags |= blow_bits::FIRST_ATTACK;
            let landed = matches!(
                blow.outcome,
                outcome::HIT | outcome::CRITICAL | outcome::AUTOMATIC
            );
            // C18: Stun and knockback riders are strictly gated on attack 0
            // in both KOTOR 1 and KOTOR 2.
            if landed && input.feat.is_some_and(|f| f.family == Family::Critical) {
                blow.flags |= blow_bits::STUN;
            }
            if blow.outcome == outcome::CRITICAL && hand_mods.knockback_on_crit {
                blow.flags |= blow_bits::KNOCKBACK;
            }
        }
        out.blows[n] = blow;
        out.len = n + 1;
    }
    out
}

/// Outcome of a Fortitude saving throw (`(d20, bonus, dc, saved)`).
pub struct SaveRoll {
    pub d20: i32,
    pub bonus: i32,
    pub dc: i32,
    pub saved: bool,
}

/// Rolls `target`'s Fortitude save against `dc` (spec section 4.4). A
/// natural 1 always fails and a natural 20 always succeeds.
fn fortitude_save(host: &mut Host<'_>, target: &CombatSheetView, dc: i32) -> SaveRoll {
    let d20 = host.roll(20) as i32;
    let bonus = i32::from(target.saves[0]);
    let saved = d20 == 20 || (d20 != 1 && d20 + bonus >= dc);
    SaveRoll {
        d20,
        bonus,
        dc,
        saved,
    }
}

/// Rolls a Critical Strike / Sniper Shot Stun Fortitude save at delivery time.
/// Returns `None` when the target is immune to Stun or Mind-Affecting effects.
pub fn roll_crit_stun_save(
    host: &mut Host<'_>,
    att: &CombatSheetView,
    target_id: u32,
    target: &CombatSheetView,
    ranged: bool,
    dc_base: i32,
) -> Option<SaveRoll> {
    let immune = target.immunity_mask & (IMMUNE_MIND | IMMUNE_STUN) != 0
        || host.has_feat(target_id, feat_rows::FORCE_IMMUNITY_STUN);
    (!immune).then(|| fortitude_save(host, target, feats::crit_stun_dc(att, ranged, dc_base)))
}

/// Rolls a TSL Power Attack / Power Blast Knockback Fortitude save at delivery
/// time. Returns `None` when the target is immune to Knockdown.
pub fn roll_power_knockback_save(
    host: &mut Host<'_>,
    att: &CombatSheetView,
    target: &CombatSheetView,
    ranged: bool,
) -> Option<SaveRoll> {
    let immune = target.immunity_mask & IMMUNE_KNOCKDOWN != 0;
    (!immune).then(|| fortitude_save(host, target, feats::power_knockback_dc(att, ranged)))
}

/// Result of a Blaster Bolt Deflection check against an incoming ranged hit.
enum DeflectResult {
    None,
    Deflected { deflect_total: i32 },
    Reflected { deflect_total: i32 },
}

/// Checks Blaster Bolt Deflection and Reflection (spec section 4.2):
/// Runs BEFORE natural-1 and AC miss checks in both games.
/// `DeflectTotal = d20 + BAB + JediDefense(0/3/6) + SaberDeflect + FormDeflect
///                 + WMDeflect + ForceRedirection(+3) - AttackerPreciseShot`.
/// - Requires front 180-degree hemisphere facing in both games, Jedi Defense
///   for lightsaber deflection, and deflectable weapon flag in TSL.
/// - Deflects when `DeflectTotal >= attack_total`.
/// - Reflects back at shooter when `DeflectTotal >= attack_total + 6` and the
///   defender has lightsaber BBD or TSL Force Redirection (`163`).
fn check_bbd(
    host: &mut Host<'_>,
    att: &Side,
    target: &Side,
    att_weapon: &WeaponView,
    attack_total: i32,
    game: u8,
) -> DeflectResult {
    if debilitated(target.summary) {
        return DeflectResult::None;
    }
    if game == TSL && att_weapon.reserved & WF_NON_DEFLECTABLE != 0 {
        return DeflectResult::None;
    }
    let rules = *host.rules();
    let w = &target.sheet.weapons[0];
    let saber = present(w) && w.weapon_flags_ext & weapon_flags_ext::LIGHTSABER != 0;
    let jd_rank = feats::rank_of(host, target.id, &feat_rows::JEDI_DEFENSE);
    let has_force_deflect = game == TSL && host.has_power(target.id, POWER_FORCE_DEFLECTION);
    let has_force_redirect = game == TSL && host.has_power(target.id, POWER_FORCE_REDIRECTION);
    let front_arc = in_front_arc(att.summary, target.summary);
    let saber_eligible = saber && jd_rank > 0 && front_arc;
    if !saber_eligible && !has_force_deflect && !has_force_redirect {
        return DeflectResult::None;
    }
    let wm_deflect = if game == TSL
        && saber
        && target.sheet.weapon_master_level > 0
        && host.has_feat(target.id, feat_rows::WM_DEFLECT)
    {
        1 + i32::from(target.sheet.weapon_master_level.saturating_sub(1)) / 2
    } else {
        0
    };
    let jd_bonus = if saber {
        [0, 0, 3, 6][usize::from(jd_rank.min(3))]
    } else {
        0
    };
    let saber_bonus = if saber { i32::from(w.deflect) } else { 0 };
    let form_bonus = forms_tsl::deflect_bonus(target.sheet, game);
    let redirect_bonus = if has_force_redirect {
        rules.bbd_force_redirection_bonus_tsl
    } else {
        0
    };
    let precise_penalty = if game == TSL {
        feats::precise_shot_deflect_penalty(feats::precise_shot_rank(host, att.id))
    } else {
        0
    };
    let deflect_total = host.roll(20) as i32
        + i32::from(target.sheet.bab)
        + jd_bonus
        + saber_bonus
        + form_bonus
        + wm_deflect
        + redirect_bonus
        - precise_penalty;
    if deflect_total < attack_total {
        return DeflectResult::None;
    }
    let can_reflect = saber_eligible || has_force_redirect;
    if can_reflect && deflect_total >= attack_total + rules.bbd_reflect_margin {
        DeflectResult::Reflected { deflect_total }
    } else {
        DeflectResult::Deflected { deflect_total }
    }
}

#[allow(clippy::too_many_arguments)]
fn roll_attack(
    host: &mut Host<'_>,
    att: &Side,
    target: &Side,
    hand: usize,
    opening_leap: bool,
    defense: i32,
    input: &RoundInput,
    mods: &FeatMods,
    mit: &mut Mitigation,
) -> Blow {
    let game = input.game;
    let rules = *host.rules();
    let w = weapon(att.sheet, hand);
    let (leap_atk, leap_dmg) = if opening_leap {
        feats::force_jump_bonuses(input.force_jump_rank, &rules)
    } else {
        (0, 0)
    };
    let ab = attack_bonus(att, target, hand, input.dist_cm, game, &rules) + mods.attack + leap_atk;
    let d20 = host.roll(20) as i32;
    let total = d20 + ab;
    let assured = att.sheet.sheet_flags & sheet_flags::ASSURED_HIT != 0;
    // A test run's mighty character (`--mighty`). In KOTOR 2 the engine
    // raises its chance to hit to the highest, 95%, so here it hits on every
    // roll but a natural 1. In K1 its chance to hit stays as it is. The
    // engine multiplies the damage of its blows in both games.
    let mighty = game == TSL && att.sheet.sheet_flags & sheet_flags::MIGHTY != 0;
    let mut blow = Blow {
        roll_bonus: ab.clamp(i16::MIN.into(), i16::MAX.into()) as i16,
        defense: defense.clamp(0, 255) as u8,
        d20: d20 as u8,
        damage_type: UNTYPED,
        ..Blow::default()
    };
    let is_object = target.summary.actor_flags & actor_flags::OBJECT_TARGET != 0;
    // Both K1 and TSL run Blaster Bolt Deflection BEFORE natural-1 and AC miss
    // checks, so shots that would miss AC can still be deflected or reflected.
    if ranged(w) && !is_object {
        match check_bbd(host, att, target, w, total, game) {
            DeflectResult::None => {}
            DeflectResult::Deflected { deflect_total } => {
                blow.outcome = outcome::DEFLECTED;
                blow.shield_drain = deflect_total.clamp(0, i32::from(u16::MAX)) as u16;
                return blow;
            }
            DeflectResult::Reflected { deflect_total } => {
                blow.outcome = outcome::DEFLECTED;
                blow.flags |= blow_bits::REFLECTED;
                blow.shield_drain = deflect_total.clamp(0, i32::from(u16::MAX)) as u16;
                let (raw, damage_type) = reflected_bolt(host, att, hand, game);
                blow.damage = raw.clamp(0, i32::from(i16::MAX)) as i16;
                blow.damage_type = damage_type;
                return blow;
            }
        }
    }
    let hit = is_object || assured || d20 == 20 || (d20 != 1 && (mighty || total >= defense));
    if !hit {
        blow.outcome = outcome::MISS;
        return blow;
    }
    // Critical threat (spec sections 4.1 & 5.1). `w.crit_threat` already
    // includes Keen's doubling; Keen and Critical Strike / Sniper Shot stack
    // additively on base width W_0, then TSL Form (Ataru +1 / Soresu -1) shifts.
    // Inanimate doors and placeables are immune to critical hits.
    let width_with_keen = i32::from(w.crit_threat.max(1));
    let base = if w.weapon_flags & weapon_flags::KEEN != 0 {
        (width_with_keen / 2).max(1)
    } else {
        width_with_keen
    };
    let width =
        (width_with_keen + mods.threat_rank * base + forms_tsl::threat_delta(att.sheet, game))
            .clamp(1, 19);
    let threat = !is_object && d20 >= 21 - width && target.sheet.immunity_mask & IMMUNE_CRIT == 0;
    // C1: Confirmation roll has no automatic result in either K1 or TSL: a 20
    // can fail and a 1 can confirm. TSL Juyo adds +4 (`crit_confirm_juyo_bonus_tsl`).
    let form_confirm = forms_tsl::crit_confirm_bonus(att.sheet, game, &rules);
    let crit = threat && {
        let confirm = host.roll(20) as i32;
        confirm + ab + form_confirm >= defense
    };
    blow.outcome = match (crit, d20 == 20 || assured) {
        (true, _) => outcome::CRITICAL,
        (false, true) => outcome::AUTOMATIC,
        (false, false) => outcome::HIT,
    };
    if crit {
        blow.flags |= blow_bits::CRIT;
    }
    let mult = if crit {
        i32::from(w.crit_mult.max(2)) + mods.crit_mult + forms_tsl::crit_mult_bonus(att.sheet, game)
    } else {
        1
    };
    let (damage, drain, damage_type, sneak, ineffective) =
        damage(host, att, target, hand, leap_dmg, input, mods, mult, mit);
    blow.damage = damage.clamp(0, i32::from(i16::MAX)) as i16;
    blow.shield_drain = drain.clamp(0, i32::from(u16::MAX)) as u16;
    blow.damage_type = damage_type;
    if sneak {
        blow.flags |= blow_bits::SNEAK;
    }
    if ineffective {
        blow.flags |= blow_bits::INEFFECTIVE;
    }
    blow
}

/// The damage and the damage type of a blaster bolt reflected back at the
/// shooter. The bolt deals the shooter's own weapon damage: its dice, its
/// flat bonus, its bonus dice and, in TSL, the shooter's Precise Shot bonus.
/// The damage type is the one of the weapon's types that the shooter stops
/// least of. The shooter's immunities, energy shield, toughness and
/// resistances apply when the bolt hits ([`Mitigation::apply`]), so the bolt
/// drains the shooter's shield. The difficulty then scales the damage
/// ([`Mitigation::scaled`]). A reflected bolt deals its damage
/// directly and is never deflected again.
fn reflected_bolt(host: &mut Host<'_>, shooter: &Side, hand: usize, game: u8) -> (i32, u8) {
    let w = weapon(shooter.sheet, hand);
    let dice = if present(w) && w.dice > 0 {
        host.roll_dice(u32::from(w.dice), u32::from(w.die))
    } else {
        host.roll_dice(1, 6)
    };
    let mut base = dice + i32::from(w.damage_bonus);
    base += host.roll_dice(u32::from(w.bonus_dice), u32::from(w.bonus_die));
    if game == TSL {
        base += feats::precise_shot_damage(feats::precise_shot_rank(host, shooter.id));
    }
    base = base.max(1);
    let types = if present(w) { w.damage_types } else { 1 };
    let main_type = Mitigation::of(host, shooter, game, 100).best_type(base, types);
    (base, main_type)
}

/// Evaluates whether Sneak Attack applies on this hit (spec sections 3.4 and
/// 4.3), using the same 3-case rule in both KOTOR 1 and KOTOR 2:
/// - The target is helpless (`helpless`).
/// - The target does not see the attacker (ranged must be `<= sneak_range_cm`).
/// - The attacker stands more than `sneak_facing_deg` (45°) off the target's
///   facing (ranged must be `<= sneak_range_cm`).
///
/// Immunity to sneak attacks or critical hits protects only in the first two
/// cases.
pub fn sneak_eligible(
    host: &Host<'_>,
    att: &Side,
    target: &Side,
    is_ranged: bool,
    dist_cm: i32,
    game: u8,
) -> bool {
    if att.sheet.sneak_attack_dice == 0
        || target.summary.actor_flags & actor_flags::OBJECT_TARGET != 0
    {
        return false;
    }
    let rules = host.rules();
    let in_range = !is_ranged || dist_cm <= rules.sneak_range_cm;
    if helpless(target.summary, game) || (in_range && !host.seen(target.id, att.id)) {
        return target.sheet.immunity_mask & (IMMUNE_SNEAK | IMMUNE_CRIT) == 0;
    }
    in_range && off_facing(att.summary, target.summary, rules.sneak_facing_deg)
}

/// Whether `att` stands more than `angle_deg` (0 to 90) off the direction
/// `target` faces, measured in 3D. An attacker in the target's own spot
/// counts as off its facing.
fn off_facing(att: &SimActorSummary, target: &SimActorSummary, angle_deg: f32) -> bool {
    let d = [
        att.pos_m[0] - target.pos_m[0],
        att.pos_m[1] - target.pos_m[1],
        att.pos_m[2] - target.pos_m[2],
    ];
    let len_sq = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
    let (sin_y, cos_y) = collision::trig::sin_cos_deg(target.yaw_deg);
    let (_, cos_limit) = collision::trig::sin_cos_deg(angle_deg);
    // dot / len < cos_limit, kept free of a square root.
    let dot = d[0] * cos_y + d[1] * sin_y;
    if len_sq <= 1e-8 {
        return true;
    }
    dot < 0.0 || dot * dot < cos_limit * cos_limit * len_sq
}

/// Rolls `count` dice of `sides` applying Easy difficulty damage-die weighting
/// (`diffsettings.2da`: `MinPCDamagePercent` for party attackers,
/// `MaxNPCDamagePercent` for enemies attacking party) in both games.
fn roll_damage_dice(
    host: &mut Host<'_>,
    count: u32,
    sides: u32,
    att_party: bool,
    target_party: bool,
    diff: u8,
) -> i32 {
    if count == 0 || sides == 0 {
        return 0;
    }
    let rules = *host.rules();
    let min_die = if diff == 0 && att_party && !target_party && rules.easy_min_pc_damage_pct > 0 {
        (sides * rules.easy_min_pc_damage_pct / 100).max(1)
    } else {
        1
    };
    let max_die = if diff == 0 && !att_party && target_party && rules.easy_max_npc_damage_pct < 100
    {
        (sides * rules.easy_max_npc_damage_pct / 100).max(1)
    } else {
        sides
    };
    let mut sum = 0i32;
    for _ in 0..count {
        let mut r = host.roll(sides);
        if r < min_die {
            r = min_die;
        }
        if r > max_die {
            r = max_die;
        }
        sum += r as i32;
    }
    sum
}

/// The damage of one hit after mitigation, shield drain, damage type, sneak
/// flag, and ineffective flag (`raw > 0 && mitigated == 0`).
#[allow(clippy::too_many_arguments)]
fn damage(
    host: &mut Host<'_>,
    att: &Side,
    target: &Side,
    hand: usize,
    leap_dmg: i32,
    input: &RoundInput,
    mods: &FeatMods,
    mult: i32,
    mit: &mut Mitigation,
) -> (i32, i32, u8, bool, bool) {
    let rules = *host.rules();
    let game = input.game;
    let sheet = att.sheet;
    let w = weapon(sheet, hand);
    let is_ranged = ranged(w);
    let att_party = att.summary.actor_flags & actor_flags::IN_PARTY != 0;
    let target_party = target.summary.actor_flags & actor_flags::IN_PARTY != 0;
    let power_attack = game == TSL
        && input
            .feat
            .is_some_and(|f| !f.ranged && f.family == Family::Power);
    let unarmed = !present(w) || w.weapon_flags_ext & weapon_flags_ext::UNARMED != 0;
    let extra_d4 = if unarmed {
        feats::unarmed_extra_d4(host, att.id, game)
    } else {
        0
    };
    let versus_hit = versus_matches(w, target.sheet);
    let versus_own_type = versus_hit && w.versus_damage_type == UNTYPED;
    // C9 & C20: Critical hits roll weapon dice, bonus dice, unarmed dice, and
    // weapon-bound versus dice once per step of `mult` in BOTH K1 and TSL.
    let rolls = mult.max(1);
    let mut dice = 0;
    for _ in 0..rolls {
        dice += if present(w) && w.dice > 0 {
            roll_damage_dice(
                host,
                u32::from(w.dice),
                u32::from(w.die),
                att_party,
                target_party,
                input.difficulty,
            )
        } else {
            roll_damage_dice(host, 1, 4, att_party, target_party, input.difficulty)
        };
        dice += roll_damage_dice(
            host,
            u32::from(w.bonus_dice),
            u32::from(w.bonus_die),
            att_party,
            target_party,
            input.difficulty,
        );
        dice += roll_damage_dice(host, extra_d4, 4, att_party, target_party, input.difficulty);
        if versus_own_type && w.versus_dice > 0 {
            dice += roll_damage_dice(
                host,
                u32::from(w.versus_dice),
                u32::from(w.versus_die),
                att_party,
                target_party,
                input.difficulty,
            );
        }
    }
    // Flat bonuses that multiply on critical hits.
    let mut mult_flat = 0;
    if w.weapon_flags & weapon_flags::SPECIALIZATION != 0 {
        mult_flat += 2;
    }
    if !is_ranged {
        mult_flat += strength_damage(sheet, hand, game, &rules);
    } else if game == TSL {
        mult_flat += feats::precise_shot_damage(feats::precise_shot_rank(host, att.id));
    }
    mult_flat += feats::prestige_damage_bonus(host, att.id, is_ranged, game);
    mult_flat += forms_tsl::damage_bonus(sheet, game);
    mult_flat += mods.damage + leap_dmg;

    // C20: Misc `EffectDamageIncrease`/`Decrease` (capped at ±36 K1 / ±108 TSL)
    // multiplies on crit in K1 only; added once in TSL.
    let dmg_cap = rules.damage_effect_cap[usize::from(game.min(1))];
    let misc_dmg = i32::from(sheet.damage_effect_mod).clamp(-dmg_cap, dmg_cap);
    // C20: Weapon-bound flat damage bonus (`w.damage_bonus`, `w.versus_damage`)
    // never multiplies on critical hits in either game.
    let mut once_flat = i32::from(w.damage_bonus);
    if versus_own_type {
        once_flat += i32::from(w.versus_damage);
    }
    if rules.misc_damage_crit_mult[usize::from(game.min(1))] {
        mult_flat += misc_dmg;
    } else {
        once_flat += misc_dmg;
    }

    let mut base = (dice + mult_flat * mult + once_flat).max(1);
    if mult > 1 {
        base += roll_damage_dice(
            host,
            u32::from(w.massive_dice),
            u32::from(w.massive_die),
            att_party,
            target_party,
            input.difficulty,
        ) + i32::from(w.massive_bonus);
    }
    let sneak = sneak_eligible(host, att, target, is_ranged, input.dist_cm, game);
    if sneak {
        base += roll_damage_dice(
            host,
            u32::from(sheet.sneak_attack_dice),
            6,
            att_party,
            target_party,
            input.difficulty,
        );
    }
    let mut raw_total = base;
    let types = if present(w) { w.damage_types } else { 1 };
    let main_type = mit.best_type(base, types);
    // KOTOR 1 resists the weapon's damage as one amount of all its types;
    // KOTOR 2 resolves the chosen damage type with single strongest resistance
    // and TSL feat order.
    let (mut total, mut drain) = if game == K1 {
        mit.k1_mitigate(base, types, true)
    } else {
        mit.mitigate(base, main_type, power_attack, true)
    };
    // Separate-type weapon-bound versus damage (dice crit-multiply, flat once).
    if versus_hit && !versus_own_type && (w.versus_dice > 0 || w.versus_damage != 0) {
        let mut v_dmg = 0;
        for _ in 0..rolls {
            v_dmg += roll_damage_dice(
                host,
                u32::from(w.versus_dice),
                u32::from(w.versus_die),
                att_party,
                target_party,
                input.difficulty,
            );
        }
        let d = (v_dmg + i32::from(w.versus_damage)).max(0);
        if d > 0 {
            raw_total += d;
            let (left, more) = mit.mitigate(d, w.versus_damage_type, power_attack, true);
            total += left;
            drain += more;
        }
    }
    // Each extra damage of another type: weapon dice roll `mult` times on crit,
    // flat `extra.bonus` does NOT multiply on crit.
    for extra in w.extras.iter().filter(|e| e.dice > 0 || e.bonus != 0) {
        let mut e_dice = 0;
        for _ in 0..rolls {
            e_dice += roll_damage_dice(
                host,
                u32::from(extra.dice),
                u32::from(extra.die),
                att_party,
                target_party,
                input.difficulty,
            );
        }
        let d = (e_dice + i32::from(extra.bonus)).max(0);
        raw_total += d;
        let (left, more) = mit.mitigate(d, extra.damage_type, power_attack, true);
        total += left;
        drain += more;
    }
    // Weapon Ineffective only triggers when damage is completely negated by
    // immunity/DR, never when an Energy Shield absorbs the hit (`drain > 0`).
    let ineffective = raw_total > 0 && total == 0 && drain == 0;
    (mit.scaled(total), drain, main_type, sneak, ineffective)
}

/// The Strength modifier a melee hit adds (spec section 2.5). A negative
/// modifier always counts in full. KOTOR 1 adds the full modifier to every
/// melee hit. KOTOR 2 adds `strength_offhand_share` (50%) off-hand, and
/// `strength_two_hand_share` (150%) only with a one-handed blade or two-handed
/// weapon and an empty off-hand (never a stun baton).
fn strength_damage(sheet: &CombatSheetView, hand: usize, game: u8, rules: &Rules) -> i32 {
    let s = i32::from(sheet.ability_mods[feats::STR]);
    if s <= 0 || game == K1 {
        return s;
    }
    let main = &sheet.weapons[0];
    let double = main.weapon_flags & weapon_flags::DOUBLE != 0;
    let unarmed = !present(main) || main.weapon_flags_ext & weapon_flags_ext::UNARMED != 0;
    if hand == 1 {
        s * rules.strength_offhand_share / 100
    } else if double || (!dual(sheet) && !unarmed && main.delivery != BATON) {
        s * rules.strength_two_hand_share / 100
    } else {
        s
    }
}
