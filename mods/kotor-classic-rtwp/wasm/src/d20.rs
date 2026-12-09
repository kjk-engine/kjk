//! Attack rolls, attacks per round, critical hits, Blaster Bolt Deflection &
//! Reflection, Sneak Attack, saves, and damage mitigation of KOTOR 1 and
//! KOTOR 2 (spec sections 2, 3, 4 and 5).
//!
//! Every roll comes from `rng_next_u32`, and every number is deterministic so
//! the same round produces identical results across machines and platforms.

use mod_abi::sim_v7::{
    CombatSheetView, SimActorSummary, WeaponView, cc_flags, sheet_flags, weapon_flags,
    weapon_flags_ext,
};
use mod_abi::{NO_ID, UNTYPED};

use crate::feats::{self, Family, Feat, FeatMods, rows as feat_rows};
use crate::forms_tsl;
use crate::host::{self, roll, roll_dice};
use crate::state::{Blow, MOST_BLOWS, blow_bits};

pub const K1: u8 = 0;
pub const TSL: u8 = 1;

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

/// The 13 damage types, as bit indices. Bludgeoning, piercing and slashing
/// are the physical ones.
const DAMAGE_TYPES: usize = 13;
const PHYSICAL: u16 = 0b111;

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

/// How far a ranged sneak attack and the close-range rules reach: 10 metres.
const CLOSE_CM: i32 = 1000;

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

pub fn has_force_jump(entity: u32) -> bool {
    feats::force_jump_rank(entity) > 0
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

/// Whether `att` stands within `target`'s rear 90-degree arc (`cos(theta) <= -sqrt(2)/2`),
/// using `target.yaw_deg` (0° = +X, 90° = +Y).
pub fn in_rear_arc(att: &SimActorSummary, target: &SimActorSummary) -> bool {
    let dx = att.pos_m[0] - target.pos_m[0];
    let dy = att.pos_m[1] - target.pos_m[1];
    let dist_sq = dx * dx + dy * dy;
    if dist_sq <= 1e-4 {
        return false;
    }
    let (sin_y, cos_y) = mod_abi::wasm::host::sin_cos_deg(target.yaw_deg);
    let dot = dx * cos_y + dy * sin_y;
    dot < 0.0 && (dot * dot * 2.0) >= dist_sq
}

/// The attack bonus of `hand` against `target` (spec sections 2.2 & 5.1),
/// without the active feat or Force Jump opening bonus.
pub fn attack_bonus(att: &Side, target: &Side, hand: usize, dist_cm: i32, game: u8) -> i32 {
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
    let single = present(w) && w.weapon_flags & weapon_flags::ONE_HANDED != 0 && !is_ranged;
    if hand == 0 && !dual(sheet) && (single || (game == TSL && unarmed)) {
        ab += i32::from(sheet.dueling_rank.min(3));
    }
    if dual(sheet) {
        ab += feats::two_weapon_mod(sheet, hand, game);
    }
    if !is_ranged && wields_ranged(target.sheet) {
        ab += feats::melee_vs_ranged_bonus(target.sheet.close_combat_rank, game);
    }
    if is_ranged && dist_cm <= CLOSE_CM {
        ab += feats::close_proximity_ranged_bonus(sheet.close_combat_rank, game);
    }
    if !is_ranged {
        ab += (2 * i32::from(sheet.flanking_allies)).min(4);
    }
    if game == TSL && sheet.flanking_allies > 0 {
        ab += 2 * i32::from(sheet.dual_strike_rank.min(3));
    }
    ab += forms_tsl::to_hit(sheet, target.sheet, game);
    let cap = if game == K1 { 20 } else { 60 };
    ab + (i32::from(sheet.attack_effect_mod) + i32::from(w.attack_bonus)).clamp(-cap, cap)
}

/// The defense of `target` against `attacker_id` (spec sections 2.4 & 5.1).
/// The sheet's defense already counts armour, class, effects and feats.
/// A helpless defender loses a positive Dexterity bonus and takes -4 more.
/// In TSL, the defender's active Lightsaber Form adds its target-vs-others
/// Defense modifier.
pub fn defense_against(target: &Side, attacker_id: u32, game: u8) -> i32 {
    let mut d = i32::from(target.sheet.defense);
    if debilitated(target.summary) {
        d -= i32::from(target.sheet.defense_dex).max(0) + 4;
    }
    let targeted = target.summary.target_id == attacker_id;
    d + forms_tsl::defense_mod(target.sheet, targeted, game)
}

/// Attacks per round `(main_hand, off_hand)` for one round (spec section 2.6):
/// - Base: `1` main-hand attack.
/// - Dual-wield / double-bladed: `+1` off-hand attack.
/// - Flurry / Rapid Shot (all ranks I–III): `+1` main-hand attack.
/// - Force Speed and Fury / Wookiee Rage are mutually exclusive (highest wins,
///   capped at `+2`).
/// - K1 quirk: Force Speed does NOT grant extra attacks during Power Blast or
///   Sniper Shot (fixed in TSL).
/// - TSL Juyo (Form VII with lightsaber): `+1` main-hand attack, stacking with
///   Speed/Fury, Flurry, and Dual-Wield.
/// - Hard caps: K1 **5 APR** (`4 main + 1 off`), TSL **6 APR** (`5 main + 1 off`).
pub fn attacks(
    sheet: &CombatSheetView,
    feat: Option<Feat>,
    mods: &FeatMods,
    game: u8,
    cap: u8,
) -> (usize, usize) {
    let off = usize::from(dual(sheet));
    // Speed and Fury/Wookiee Rage share the same mutual-exclusion slot (max +2).
    let k1_speed_blocked = game == K1
        && feat.is_some_and(|f| f.ranged && matches!(f.family, Family::Power | Family::Critical));
    let speed_fury = if k1_speed_blocked {
        0
    } else {
        usize::from(sheet.extra_attacks.min(2))
    };
    let juyo = forms_tsl::extra_attacks(sheet, game);
    let main = 1 + speed_fury + juyo + mods.extra_attacks.max(0) as usize;
    let game_max_main = if game == K1 { 4 } else { 5 };
    let cap = usize::from(cap.max(2)).min(MOST_BLOWS);
    let max_main = cap.saturating_sub(off).min(game_max_main);
    (main.min(max_main), off)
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
}

impl Mitigation {
    pub fn of(target: &Side, game: u8, difficulty_pct: u16) -> Self {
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
            improved_toughness: host::has_feat(target.id, feat_rows::IMPROVED_TOUGHNESS),
            wookiee: feats::rank_of(target.id, &feat_rows::WOOKIEE_TOUGHNESS),
            ignore_pain: feats::rank_of(target.id, &feat_rows::IGNORE_PAIN)
                .max(feats::rank_of(target.id, &feat_rows::INNER_STRENGTH)),
            difficulty_pct: i32::from(if difficulty_pct == 0 {
                100
            } else {
                difficulty_pct
            }),
            game,
        }
    }

    /// The damage `d` of type `t` that is left after the 5 steps, and what
    /// it drains from the target's energy shield. `apply` false only
    /// measures the damage and leaves the shield as it was.
    fn mitigate(&mut self, d: i32, t: u8, apply: bool) -> (i32, i32) {
        let typed = usize::from(t) < DAMAGE_TYPES;
        let bit = if typed { 1u16 << t } else { 0 };
        let mut d = d.max(0);
        // 1. Immunity and vulnerability in percent.
        if typed {
            let pct = i32::from(self.immunity_pct[usize::from(t)]);
            d = if pct >= 100 { 0 } else { d * (100 - pct) / 100 };
        }
        // 2. The energy shield.
        let mut drain = 0;
        if bit & self.shield_types != 0 && self.shield_left > 0 && d > 0 {
            let absorbed = d.min(self.shield_cap).min(self.shield_left);
            let rate = if bit & self.shield_vulnerable != 0 {
                2
            } else {
                1
            };
            drain = if self.shield_endless {
                0
            } else {
                (absorbed * rate).min(self.shield_left)
            };
            if apply && !self.shield_endless {
                self.shield_left = (self.shield_left - drain).max(0);
            }
            d -= absorbed;
        }
        // 3. Toughness and the prestige feats.
        if self.improved_toughness {
            if self.game == K1 {
                if bit & PHYSICAL != 0 {
                    d -= 2;
                }
            } else {
                d -= (d - 20).max(0) / 10;
            }
        }
        d -= match (self.wookiee, self.game) {
            (0, _) => 0,
            (1, _) | (_, K1) => 2,
            (2, _) => 5 + (d - 5).max(0) / 20,
            _ => 8 + (d - 8).max(0) / 10,
        };
        if self.game == TSL && self.ignore_pain > 0 {
            d -= d * 5 * i32::from(self.ignore_pain) / 100;
        }
        d = d.max(0);
        // 4. The highest flat resistance against the type.
        if typed {
            d = (d - i32::from(self.resist[usize::from(t)])).max(0);
        }
        // 5. The difficulty.
        (d * self.difficulty_pct / 100, drain)
    }

    /// The damage `d` of type `t` that is left after the 5 steps, and what it
    /// drains from the target's energy shield.
    pub fn apply(&mut self, d: i32, t: u8) -> (i32, i32) {
        self.mitigate(d, t, true)
    }

    /// The type of `types` (bits) that the target stops least of.
    fn best_type(&mut self, d: i32, types: u16) -> u8 {
        let mut best = (UNTYPED, -1);
        for t in 0..DAMAGE_TYPES as u8 {
            if types & (1 << t) != 0 {
                let (left, _) = self.mitigate(d, t, false);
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
    /// No critical hits: an enemy attacks a party member on Easy.
    pub no_crits: bool,
    /// The target is unaware of the attacker: it is not in combat.
    pub unaware: bool,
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
pub fn roll_round(att: &Side, target: &Side, input: &RoundInput, mit: &mut Mitigation) -> Round {
    let game = input.game;
    let mods = feats::feat_mods(input.feat, game, 0);
    let (main, off) = attacks(att.sheet, input.feat, &mods, game, input.apr_cap);
    let total = main + off;
    let defense = defense_against(target, att.id, game);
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
    let mut first_main_hit = true;
    let mut first_main_crit = true;
    for n in 0..total {
        // The off-hand attack comes second, after the first main-hand one.
        let hand = usize::from(off == 1 && n == 1);
        let opening_leap = n == 0 && hand == 0 && input.force_jump_rank > 0;
        let mut blow = roll_attack(att, target, hand, opening_leap, defense, input, &mods, mit);
        blow.hand = hand as u8;
        blow.due_ms = (first + spacing * n as u32) as u16;
        let landed = matches!(
            blow.outcome,
            outcome::HIT | outcome::CRITICAL | outcome::AUTOMATIC
        );
        if landed && hand == 0 && first_main_hit {
            first_main_hit = false;
            if input.feat.is_some_and(|f| f.family == Family::Critical) {
                blow.flags |= blow_bits::STUN;
            }
        }
        if blow.outcome == outcome::CRITICAL && hand == 0 && first_main_crit {
            first_main_crit = false;
            if mods.knockback_on_crit {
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
fn fortitude_save(target: &CombatSheetView, dc: i32) -> SaveRoll {
    let d20 = roll(20) as i32;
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
    att: &CombatSheetView,
    target_id: u32,
    target: &CombatSheetView,
    ranged: bool,
    dc_base: i32,
) -> Option<SaveRoll> {
    let immune = target.immunity_mask & (IMMUNE_MIND | IMMUNE_STUN) != 0
        || host::has_feat(target_id, feat_rows::FORCE_IMMUNITY_STUN);
    (!immune).then(|| fortitude_save(target, feats::crit_stun_dc(att, ranged, dc_base)))
}

/// Rolls a TSL Power Attack / Power Blast Knockback Fortitude save at delivery
/// time. Returns `None` when the target is immune to Knockdown.
pub fn roll_power_knockback_save(
    att: &CombatSheetView,
    target: &CombatSheetView,
    ranged: bool,
) -> Option<SaveRoll> {
    let immune = target.immunity_mask & IMMUNE_KNOCKDOWN != 0;
    (!immune).then(|| fortitude_save(target, feats::power_knockback_dc(att, ranged)))
}

/// Result of a Blaster Bolt Deflection check against an incoming ranged hit.
enum DeflectResult {
    None,
    Deflected { deflect_total: i32 },
    Reflected { deflect_total: i32 },
}

/// Checks Blaster Bolt Deflection and Reflection (spec section 4.2):
/// `DeflectTotal = d20 + BAB + JediDefense(0/3/6) + SaberDeflect + FormDeflect
///                 + WMDeflect - AttackerPreciseShot`.
/// - Deflects when `DeflectTotal >= attack_total`.
/// - Reflects back at shooter when `DeflectTotal >= attack_total + 10` and the
///   defender has a lightsaber with Jedi Defense / deflection OR TSL Force
///   Redirection (`163`).
fn check_bbd(att: &Side, target: &Side, attack_total: i32, game: u8) -> DeflectResult {
    if debilitated(target.summary) {
        return DeflectResult::None;
    }
    let w = &target.sheet.weapons[0];
    let saber = present(w) && w.weapon_flags_ext & weapon_flags_ext::LIGHTSABER != 0;
    let jd_rank = feats::rank_of(target.id, &feat_rows::JEDI_DEFENSE);
    let has_force_deflect = game == TSL && host::has_power(target.id, POWER_FORCE_DEFLECTION);
    let has_force_redirect = game == TSL && host::has_power(target.id, POWER_FORCE_REDIRECTION);
    let wm_deflect = if game == TSL
        && target.sheet.weapon_master_level > 0
        && host::has_feat(target.id, feat_rows::WM_DEFLECT)
    {
        1 + i32::from(target.sheet.weapon_master_level.saturating_sub(1)) / 2
    } else {
        0
    };
    let saber_eligible = saber && (jd_rank > 0 || w.deflect > 0 || wm_deflect > 0);
    if !saber_eligible && !has_force_deflect && !has_force_redirect {
        return DeflectResult::None;
    }
    let jd_bonus = if saber {
        [0, 0, 3, 6][usize::from(jd_rank.min(3))]
    } else {
        0
    };
    let saber_bonus = if saber { i32::from(w.deflect) } else { 0 };
    let form_bonus = forms_tsl::deflect_bonus(target.sheet, game);
    let precise_penalty = if game == TSL {
        feats::precise_shot_deflect_penalty(feats::precise_shot_rank(att.id))
    } else {
        0
    };
    let deflect_total = roll(20) as i32
        + i32::from(target.sheet.bab)
        + jd_bonus
        + saber_bonus
        + form_bonus
        + wm_deflect
        - precise_penalty;
    if deflect_total < attack_total {
        return DeflectResult::None;
    }
    let can_reflect = saber_eligible || has_force_redirect;
    if can_reflect && deflect_total >= attack_total + 10 {
        DeflectResult::Reflected { deflect_total }
    } else {
        DeflectResult::Deflected { deflect_total }
    }
}

#[allow(clippy::too_many_arguments)]
fn roll_attack(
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
    let w = weapon(att.sheet, hand);
    let (leap_atk, leap_dmg) = if opening_leap {
        feats::force_jump_bonuses(input.force_jump_rank)
    } else {
        (0, 0)
    };
    let ab = attack_bonus(att, target, hand, input.dist_cm, game) + mods.attack + leap_atk;
    let d20 = roll(20) as i32;
    let total = d20 + ab;
    let assured = att.sheet.sheet_flags & sheet_flags::ASSURED_HIT != 0;
    let mut blow = Blow {
        roll_bonus: ab.clamp(i16::MIN.into(), i16::MAX.into()) as i16,
        defense: defense.clamp(0, 255) as u8,
        d20: d20 as u8,
        damage_type: UNTYPED,
        ..Blow::default()
    };
    let hit = assured || d20 == 20 || (d20 != 1 && total >= defense);
    if !hit {
        blow.outcome = outcome::MISS;
        return blow;
    }
    if ranged(w) {
        match check_bbd(att, target, total, game) {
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
                let (raw, damage_type) = reflected_bolt(att, hand, game);
                blow.damage = raw.clamp(0, i32::from(i16::MAX)) as i16;
                blow.damage_type = damage_type;
                return blow;
            }
        }
    }
    // Critical threat (spec sections 4.1 & 5.1). `w.crit_threat` already
    // includes Keen's doubling; Keen and Critical Strike / Sniper Shot stack
    // additively on base width W_0, then TSL Form (Ataru +1 / Soresu -1) shifts.
    let width_with_keen = i32::from(w.crit_threat.max(1));
    let base = if w.weapon_flags & weapon_flags::KEEN != 0 {
        (width_with_keen / 2).max(1)
    } else {
        width_with_keen
    };
    let width =
        (width_with_keen + mods.threat_rank * base + forms_tsl::threat_delta(att.sheet, game))
            .clamp(1, 19);
    let threat =
        d20 >= 21 - width && !input.no_crits && target.sheet.immunity_mask & IMMUNE_CRIT == 0;
    let form_confirm = forms_tsl::crit_confirm_bonus(att.sheet, game);
    let crit = threat && {
        let confirm = roll(20) as i32;
        confirm == 20 || (confirm != 1 && confirm + ab + form_confirm >= defense)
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
    let (damage, drain, damage_type, sneak, ineffective) = damage(
        att,
        target,
        hand,
        opening_leap,
        leap_dmg,
        input,
        mods,
        mult,
        mit,
    );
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
/// least of. The shooter's immunities, energy shield, toughness, resistances
/// and the difficulty apply when the bolt hits ([`Mitigation::apply`]), so
/// the bolt drains the shooter's shield. A reflected bolt deals its damage
/// directly and is never deflected again.
fn reflected_bolt(shooter: &Side, hand: usize, game: u8) -> (i32, u8) {
    let w = weapon(shooter.sheet, hand);
    let dice = if present(w) && w.dice > 0 {
        roll_dice(u32::from(w.dice), u32::from(w.die))
    } else {
        roll_dice(1, 6)
    };
    let mut base = dice + i32::from(w.damage_bonus);
    base += roll_dice(u32::from(w.bonus_dice), u32::from(w.bonus_die));
    if game == TSL {
        base += feats::precise_shot_damage(feats::precise_shot_rank(shooter.id));
    }
    base = base.max(1);
    let types = if present(w) { w.damage_types } else { 1 };
    let main_type = Mitigation::of(shooter, game, 100).best_type(base, types);
    (base, main_type)
}

/// Evaluates whether Sneak Attack applies on this hit (spec sections 3.4 and
/// 4.3):
/// - Attacker has Sneak Attack ranks (`sneak_attack_dice > 0`).
/// - Target lacks `IMMUNITY_TYPE_SNEAK_ATTACK` and `IMMUNITY_TYPE_CRITICAL_HIT`.
/// - Within melee reach (for melee) or `<= 10.0 m` (for ranged).
/// - Any of: target debilitated, attacker stealthed, target unaware, the
///   opening Force Jump strike, or a strike from the target's rear 90° arc
///   while the target fights another foe. Uncanny Dodge negates the last
///   two.
pub fn sneak_eligible(
    att: &Side,
    target: &Side,
    is_ranged: bool,
    dist_cm: i32,
    unaware: bool,
    opening_leap: bool,
) -> bool {
    if att.sheet.sneak_attack_dice == 0 {
        return false;
    }
    if target.sheet.immunity_mask & (IMMUNE_SNEAK | IMMUNE_CRIT) != 0 {
        return false;
    }
    if is_ranged && dist_cm > CLOSE_CM {
        return false;
    }
    let stealth = att.sheet.sheet_flags & sheet_flags::STEALTH_ACTIVE != 0;
    let uncanny = target.sheet.sheet_flags & sheet_flags::UNCANNY_DODGE != 0;
    let fights_other = target.summary.target_id != NO_ID && target.summary.target_id != att.id;
    let rear_flank = fights_other && in_rear_arc(att.summary, target.summary);
    debilitated(target.summary) || stealth || unaware || (!uncanny && (opening_leap || rear_flank))
}

/// The damage of one hit after mitigation, shield drain, damage type, sneak
/// flag, and ineffective flag (`raw > 0 && mitigated == 0`).
#[allow(clippy::too_many_arguments)]
fn damage(
    att: &Side,
    target: &Side,
    hand: usize,
    opening_leap: bool,
    leap_dmg: i32,
    input: &RoundInput,
    mods: &FeatMods,
    mult: i32,
    mit: &mut Mitigation,
) -> (i32, i32, u8, bool, bool) {
    let game = input.game;
    let sheet = att.sheet;
    let w = weapon(sheet, hand);
    let is_ranged = ranged(w);
    let unarmed = !present(w) || w.weapon_flags_ext & weapon_flags_ext::UNARMED != 0;
    let dice = if present(w) && w.dice > 0 {
        roll_dice(u32::from(w.dice), u32::from(w.die))
    } else {
        roll_dice(1, 4)
    };
    let mut base = dice + i32::from(w.damage_bonus);
    base += roll_dice(u32::from(w.bonus_dice), u32::from(w.bonus_die));
    if unarmed {
        let extra_d4 = feats::unarmed_extra_d4(att.id, game);
        if extra_d4 > 0 {
            base += roll_dice(extra_d4, 4);
        }
    }
    if w.weapon_flags & weapon_flags::SPECIALIZATION != 0 {
        base += 2;
    }
    if !is_ranged {
        base += strength_damage(sheet, hand, game);
    } else if game == TSL {
        base += feats::precise_shot_damage(feats::precise_shot_rank(att.id));
    }
    base += feats::prestige_damage_bonus(att.id, is_ranged, game);
    base += forms_tsl::damage_bonus(sheet, game);
    base = (base + mods.damage + leap_dmg).max(1) * mult;
    if mult > 1 {
        base += roll_dice(u32::from(w.massive_dice), u32::from(w.massive_die))
            + i32::from(w.massive_bonus);
    }
    let sneak = sneak_eligible(
        att,
        target,
        is_ranged,
        input.dist_cm,
        input.unaware,
        opening_leap,
    );
    if sneak {
        base += roll_dice(u32::from(sheet.sneak_attack_dice), 6);
    }
    let mut raw_total = base;
    let types = if present(w) { w.damage_types } else { 1 };
    let main_type = mit.best_type(base, types);
    let (mut total, mut drain) = mit.mitigate(base, main_type, true);
    for extra in w.extras.iter().filter(|e| e.dice > 0 || e.bonus != 0) {
        let d = (roll_dice(u32::from(extra.dice), u32::from(extra.die)) + i32::from(extra.bonus))
            .max(0)
            * mult;
        raw_total += d;
        let (left, more) = mit.mitigate(d, extra.damage_type, true);
        total += left;
        drain += more;
    }
    let ineffective = raw_total > 0 && total == 0;
    (total, drain, main_type, sneak, ineffective)
}

/// The Strength modifier a melee hit adds (spec section 2.5). A negative
/// modifier always counts in full.
fn strength_damage(sheet: &CombatSheetView, hand: usize, game: u8) -> i32 {
    let s = i32::from(sheet.ability_mods[feats::STR]);
    if s <= 0 {
        return s;
    }
    let main = &sheet.weapons[0];
    let double = main.weapon_flags & weapon_flags::DOUBLE != 0;
    let unarmed = !present(main) || main.weapon_flags_ext & weapon_flags_ext::UNARMED != 0;
    if hand == 1 {
        s / 2
    } else if double || (game == TSL && !dual(sheet) && !unarmed) {
        s * 3 / 2
    } else {
        s
    }
}
