//! Attack rolls, attacks per round, critical hits and damage mitigation of
//! KOTOR 1 and KOTOR 2 (spec sections 2, 3 and 4).
//!
//! Every roll comes from `rng_next_u32`, and every number is a whole
//! number, so the same round gives the same result on every machine.

use mod_abi::UNTYPED;
use mod_abi::sim_v7::{
    CombatSheetView, SimActorSummary, WeaponView, cc_flags, sheet_flags, weapon_flags,
    weapon_flags_ext,
};

use crate::host::{roll, roll_dice};
use crate::state::{Blow, MOST_BLOWS, blow_bits};

pub const K1: u8 = 0;
pub const TSL: u8 = 1;

/// The `DealCombatBlow` outcome codes.
pub mod outcome {
    pub const HIT: u8 = 1;
    pub const CRITICAL: u8 = 2;
    pub const AUTOMATIC: u8 = 3;
    pub const DEFLECTED: u8 = 5;
    pub const MISS: u8 = 8;
}

const STR: usize = 0;
const DEX: usize = 1;
const INT: usize = 3;

/// The 13 damage types, as bit indices. Bludgeoning, piercing and slashing
/// are the physical ones.
const DAMAGE_TYPES: usize = 13;
const PHYSICAL: u16 = 0b111;

/// `IMMUNITY_TYPE_*` bits of `CombatSheetView::immunity_mask`.
const IMMUNE_MIND: u64 = 1 << 1;
const IMMUNE_STUN: u64 = 1 << 12;
const IMMUNE_SNEAK: u64 = 1 << 30;
const IMMUNE_CRIT: u64 = 1 << 31;

/// The feats that change the defense of a character (`feat.2da` rows).
const IMPROVED_TOUGHNESS: u16 = 123;
const WOOKIEE_TOUGHNESS: [u16; 3] = [95, 224, 225];
const IGNORE_PAIN: [u16; 3] = [150, 151, 152];
const INNER_STRENGTH: [u16; 3] = [169, 170, 171];
const JEDI_DEFENSE: [u16; 3] = [55, 1, 24];
const FORCE_JUMP: [u16; 3] = [101, 102, 103];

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

/// How far a sneak attack and the close-range rules reach: 10 metres.
const CLOSE_CM: i32 = 1000;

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

/// The `feat.2da` rows of the active combat feats, ranks 1 to 3.
const FEAT_ROWS: [(Family, bool, [u16; 3]); 6] = [
    (Family::Power, false, [28, 17, 83]),
    (Family::Power, true, [29, 18, 82]),
    (Family::Flurry, false, [11, 91, 53]),
    (Family::Flurry, true, [30, 92, 26]),
    (Family::Critical, false, [8, 19, 81]),
    (Family::Critical, true, [31, 20, 77]),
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
}

pub fn feat_mods(feat: Option<Feat>, game: u8) -> FeatMods {
    let Some(feat) = feat else {
        return FeatMods::default();
    };
    let r = usize::from(feat.rank.clamp(1, 3) - 1);
    let tsl = game == TSL;
    match feat.family {
        Family::Power => FeatMods {
            attack: -3,
            damage: if tsl { [3, 7, 12][r] } else { [5, 8, 10][r] },
            crit_mult: i32::from(tsl),
            ..FeatMods::default()
        },
        Family::Flurry => {
            let (attack, defense) = match (tsl, feat.ranged) {
                (false, _) => ([-4, -2, -1][r], [-4, -2, -1][r]),
                (true, false) => ([-4, -2, 0][r], [-2, -1, 0][r]),
                (true, true) => ([-4, -2, 0][r], [-2, -1, -1][r]),
            };
            FeatMods {
                attack,
                defense,
                extra_attacks: 1,
                ..FeatMods::default()
            }
        }
        Family::Critical => FeatMods {
            defense: -5,
            threat_rank: i32::from(feat.rank),
            ..FeatMods::default()
        },
    }
}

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
    rank_of(entity, &FORCE_JUMP) > 0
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

fn ability(sheet: &CombatSheetView, which: usize) -> i32 {
    i32::from(sheet.ability_mods[which])
}

/// The ability modifier that the weapon in `hand` adds to the attack roll
/// (spec section 2.2).
fn attack_ability(sheet: &CombatSheetView, hand: usize, game: u8) -> i32 {
    let w = weapon(sheet, hand);
    let (s, d) = (ability(sheet, STR), ability(sheet, DEX));
    let ext = w.weapon_flags_ext;
    if !present(w) || ext & weapon_flags_ext::UNARMED != 0 {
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

/// The two-weapon fighting modifier of `hand` (spec section 2.3).
fn two_weapon(sheet: &CombatSheetView, hand: usize, game: u8) -> i32 {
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

/// The attack bonus of `hand` against `target` (spec section 2.2), without
/// the active feat.
pub fn attack_bonus(att: &Side, target: &Side, hand: usize, dist_cm: i32, game: u8) -> i32 {
    let sheet = att.sheet;
    let w = weapon(sheet, hand);
    let ext = w.weapon_flags_ext;
    let is_ranged = ranged(w);
    let mut ab = i32::from(sheet.bab) + attack_ability(sheet, hand, game);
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
        ab += two_weapon(sheet, hand, game);
    }
    if !is_ranged && wields_ranged(target.sheet) {
        ab += if game == K1 {
            10
        } else {
            (6 - 2 * i32::from(target.sheet.close_combat_rank.min(2))).max(0)
        };
    }
    if is_ranged && dist_cm <= CLOSE_CM {
        ab += if game == K1 {
            10
        } else {
            i32::from(sheet.close_combat_rank.min(2))
        };
    }
    if !is_ranged {
        ab += (2 * i32::from(sheet.flanking_allies)).min(4);
    }
    if game == TSL && sheet.flanking_allies > 0 {
        ab += 2 * i32::from(sheet.dual_strike_rank.min(3));
    }
    let cap = if game == K1 { 20 } else { 60 };
    ab + (i32::from(sheet.attack_effect_mod) + i32::from(w.attack_bonus)).clamp(-cap, cap)
}

/// The defense of `target` (spec section 2.4). The sheet's defense already
/// counts armour, class, effects and feats. A helpless defender loses a
/// positive Dexterity bonus and takes -4 more.
pub fn defense(target: &Side) -> i32 {
    let mut d = i32::from(target.sheet.defense);
    if debilitated(target.summary) {
        d -= i32::from(target.sheet.defense_dex).max(0) + 4;
    }
    d
}

/// The attacks of one round in each hand (spec section 2.6). Every
/// character makes 1 main-hand attack, plus the extra attacks of its
/// effects and its feat, plus 1 off-hand attack with two weapons. The total
/// is held to the game's cap.
pub fn attacks(sheet: &CombatSheetView, mods: &FeatMods, cap: u8) -> (usize, usize) {
    let off = usize::from(dual(sheet));
    let main = 1 + usize::from(sheet.extra_attacks) + mods.extra_attacks.max(0) as usize;
    let cap = usize::from(cap.max(2)).min(MOST_BLOWS);
    (main.min(cap - off), off)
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

/// The highest rank of `rows` that `entity` has, from 0 to 3.
fn rank_of(entity: u32, rows: &[u16]) -> u8 {
    (rows
        .iter()
        .rposition(|&row| crate::host::has_feat(entity, row)))
    .map_or(0, |i| i as u8 + 1)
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
            improved_toughness: crate::host::has_feat(target.id, IMPROVED_TOUGHNESS),
            wookiee: rank_of(target.id, &WOOKIEE_TOUGHNESS),
            ignore_pain: rank_of(target.id, &IGNORE_PAIN).max(rank_of(target.id, &INNER_STRENGTH)),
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
    /// When the first blow lands, in milliseconds after the round began.
    pub first_hit_ms: u16,
}

/// The rolled blows of one round, and the attack bonus of the first.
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

/// Rolls every attack of one round of `att` against `target` (spec
/// sections 2 to 4). The blows land spread over the first 1.5 seconds of
/// the round.
pub fn roll_round(att: &Side, target: &Side, input: &RoundInput, mit: &mut Mitigation) -> Round {
    let game = input.game;
    let mods = feat_mods(input.feat, game);
    let (main, off) = attacks(att.sheet, &mods, input.apr_cap);
    let total = main + off;
    let defense = defense(target);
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
    for n in 0..total {
        // The off-hand attack comes second, after the first main-hand one.
        let hand = usize::from(off == 1 && n == 1);
        let mut blow = roll_attack(att, target, hand, defense, input, &mods, mit);
        blow.hand = hand as u8;
        blow.due_ms = (first + spacing * n as u32) as u16;
        let landed = matches!(
            blow.outcome,
            outcome::HIT | outcome::CRITICAL | outcome::AUTOMATIC
        );
        if landed && hand == 0 && first_main_hit {
            first_main_hit = false;
            if stuns(att, target, input) {
                blow.flags |= blow_bits::STUN;
            }
        }
        out.blows[n] = blow;
        out.len = n + 1;
    }
    out
}

/// Whether the first main-hand hit of Critical Strike or Sniper Shot stuns
/// its target: the target fails a Fortitude save against the attacker's
/// level plus its Strength (Critical Strike) or Intelligence (Sniper Shot)
/// modifier.
fn stuns(att: &Side, target: &Side, input: &RoundInput) -> bool {
    let Some(feat) = input.feat.filter(|f| f.family == Family::Critical) else {
        return false;
    };
    if target.sheet.immunity_mask & (IMMUNE_MIND | IMMUNE_STUN) != 0 {
        return false;
    }
    let key = if feat.ranged { INT } else { STR };
    let dc = i32::from(att.sheet.level_total) + ability(att.sheet, key);
    let d20 = roll(20) as i32;
    let save = d20 + i32::from(target.sheet.saves[0]);
    !(d20 == 20 || (d20 != 1 && save >= dc))
}

fn roll_attack(
    att: &Side,
    target: &Side,
    hand: usize,
    defense: i32,
    input: &RoundInput,
    mods: &FeatMods,
    mit: &mut Mitigation,
) -> Blow {
    let game = input.game;
    let w = weapon(att.sheet, hand);
    let ab = attack_bonus(att, target, hand, input.dist_cm, game) + mods.attack;
    let d20 = roll(20) as i32;
    let total = d20 + ab;
    let mut blow = Blow {
        roll_bonus: ab.clamp(i16::MIN.into(), i16::MAX.into()) as i16,
        defense: defense.clamp(0, 255) as u8,
        d20: d20 as u8,
        damage_type: UNTYPED,
        ..Blow::default()
    };
    let hit = d20 == 20 || (d20 != 1 && total >= defense);
    if !hit {
        blow.outcome = outcome::MISS;
        return blow;
    }
    if ranged(w) && deflects(target, total) {
        blow.outcome = outcome::DEFLECTED;
        return blow;
    }
    // A critical threat (spec section 4.1). The sheet's threat range
    // already counts Keen, which doubles the weapon's base range.
    let width = i32::from(w.crit_threat.max(1));
    let base = if w.weapon_flags & weapon_flags::KEEN != 0 {
        (width / 2).max(1)
    } else {
        width
    };
    let width = (width + mods.threat_rank * base).clamp(1, 19);
    let threat =
        d20 >= 21 - width && !input.no_crits && target.sheet.immunity_mask & IMMUNE_CRIT == 0;
    let crit = threat && {
        let confirm = roll(20) as i32;
        confirm == 20 || (confirm != 1 && confirm + ab >= defense)
    };
    blow.outcome = match (crit, d20 == 20) {
        (true, _) => outcome::CRITICAL,
        (false, true) => outcome::AUTOMATIC,
        (false, false) => outcome::HIT,
    };
    if crit {
        blow.flags |= blow_bits::CRIT;
    }
    let mult = if crit {
        i32::from(w.crit_mult.max(2)) + mods.crit_mult
    } else {
        1
    };
    let (damage, drain, damage_type, sneak) = damage(att, target, hand, input, mods, mult, mit);
    blow.damage = damage.clamp(0, i32::from(i16::MAX)) as i16;
    blow.shield_drain = drain.clamp(0, i32::from(u16::MAX)) as u16;
    blow.damage_type = damage_type;
    if sneak {
        blow.flags |= blow_bits::SNEAK;
    }
    blow
}

/// Whether a defender with a lightsaber and Jedi Defense turns a blaster
/// bolt aside (spec section 4.2). The defender rolls a d20 and adds its base
/// attack bonus, 0, 3 or 6 for the rank of Jedi Defense, and its
/// lightsaber's deflection bonus, against the attack's total.
fn deflects(target: &Side, attack_total: i32) -> bool {
    let w = &target.sheet.weapons[0];
    let saber = present(w) && w.weapon_flags_ext & weapon_flags_ext::LIGHTSABER != 0;
    if !saber || debilitated(target.summary) {
        return false;
    }
    let rank = rank_of(target.id, &JEDI_DEFENSE);
    if rank == 0 {
        return false;
    }
    let bonus = [0, 0, 3, 6][usize::from(rank)];
    let total = roll(20) as i32 + i32::from(target.sheet.bab) + bonus + i32::from(w.deflect);
    total >= attack_total
}

/// The damage of one hit after mitigation, the points it drains from the
/// target's shield, its damage type and whether it was a sneak attack.
fn damage(
    att: &Side,
    target: &Side,
    hand: usize,
    input: &RoundInput,
    mods: &FeatMods,
    mult: i32,
    mit: &mut Mitigation,
) -> (i32, i32, u8, bool) {
    let game = input.game;
    let sheet = att.sheet;
    let w = weapon(sheet, hand);
    let dice = if present(w) && w.dice > 0 {
        roll_dice(u32::from(w.dice), u32::from(w.die))
    } else {
        roll_dice(1, 4)
    };
    let mut base = dice + i32::from(w.damage_bonus);
    base += roll_dice(u32::from(w.bonus_dice), u32::from(w.bonus_die));
    if w.weapon_flags & weapon_flags::SPECIALIZATION != 0 {
        base += 2;
    }
    if !ranged(w) {
        base += strength_damage(sheet, hand, game);
    }
    base = (base + mods.damage).max(1) * mult;
    if mult > 1 {
        base += roll_dice(u32::from(w.massive_dice), u32::from(w.massive_die))
            + i32::from(w.massive_bonus);
    }
    let sneak = sheet.sneak_attack_dice > 0
        && input.dist_cm <= CLOSE_CM
        && target.sheet.immunity_mask & (IMMUNE_SNEAK | IMMUNE_CRIT) == 0
        && (debilitated(target.summary)
            || sheet.sheet_flags & sheet_flags::STEALTH_ACTIVE != 0
            || input.unaware);
    if sneak {
        base += roll_dice(u32::from(sheet.sneak_attack_dice), 6);
    }
    let types = if present(w) { w.damage_types } else { 1 };
    let main_type = mit.best_type(base, types);
    let (mut total, mut drain) = mit.mitigate(base, main_type, true);
    for extra in w.extras.iter().filter(|e| e.dice > 0 || e.bonus != 0) {
        let d = (roll_dice(u32::from(extra.dice), u32::from(extra.die)) + i32::from(extra.bonus))
            .max(0)
            * mult;
        let (left, more) = mit.mitigate(d, extra.damage_type, true);
        total += left;
        drain += more;
    }
    (total, drain, main_type, sneak)
}

/// The Strength modifier a melee hit adds (spec section 2.5). A negative
/// modifier always counts in full.
fn strength_damage(sheet: &CombatSheetView, hand: usize, game: u8) -> i32 {
    let s = ability(sheet, STR);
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
