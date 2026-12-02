//! How much weight a blade carries into a clash.
//!
//! A style has a level (fast, medium, strong). A swing's **attack power**
//! is that level, raised while it attacks and by the hilt's travel over
//! the game's frame; the clash tree weighs one side's against the other's.
//! An animation lends **animation power** while it plays: the style
//! groups each their own, the guards theirs, and the special attacks and a
//! lock's super-break wins only inside their windows (the first and last
//! milliseconds of each are out). Also here: the two animation sets of a
//! super-break, and the single-saber katas' bonus.

use crate::motion::{Anim, AnimTable};

use super::{Blocked, Move, Style};
use Anim::*;

/// The hilt's travel between JA's two last saber updates (JA's server
/// frames) the swing bonus reads; the sim's tick is shorter, so the tick's
/// travel is scaled to that frame.
pub const JA_FRAME_MS: u32 = rules::sabers::ja::FRAME_MS;

/// [`JA_FRAME_MS`] reading a live [`rules::RuleBook`].
pub fn ja_frame_ms(book: &rules::RuleBook) -> u32 {
    book.sabers.ja.frame_ms
}

/// The style's level: fast, medium (the pair and the staff fight at it
/// too) or strong.
pub fn style_level(style: Style) -> i32 {
    style_level_with_rules(style, &rules::DEFAULTS)
}

/// [`style_level`] reading a live [`rules::RuleBook`].
pub fn style_level_with_rules(style: Style, book: &rules::RuleBook) -> i32 {
    let level = book.sabers.power.style_level;
    match style {
        Style::Fast => level[0],
        Style::Medium | Style::Dual | Style::Staff => level[1],
        Style::Strong => level[2],
    }
}

/// One of the eight deflections, the bottom one included (M2's `bounce`
/// leaves that one out).
pub fn deflecting(saber_move: Move) -> bool {
    (Move::D1_BR..=Move::D1_B_).contains(&saber_move)
}

/// Whether the blade attacks: never while it parries, reels, is
/// deflected, bounces or knocks away; a special always; a plain attack
/// while its weapon timer runs and nothing has blocked it.
pub fn attacking(saber_move: Move, blocked: Blocked, weapon_wait_ms: i32) -> bool {
    let reeling = saber_move.parry()
        || saber_move.broken()
        || deflecting(saber_move)
        || saber_move.bounce()
        || saber_move.knockaway();
    if reeling {
        return false;
    }
    saber_move.special() || (saber_move.attack() && weapon_wait_ms > 0 && blocked == Blocked::None)
}

/// How far a hilt may travel per bonus point, by style.
fn tolerance(style: Style, book: &rules::RuleBook) -> i32 {
    let tolerance = book.sabers.power.tolerance;
    match style {
        Style::Strong => tolerance[2],
        Style::Fast => tolerance[0],
        Style::Medium | Style::Dual | Style::Staff => tolerance[1],
    }
}

/// The attack power: the style's level, and while attacking that level
/// raised, plus a point for every stretch of the style's tolerance the
/// hilt travelled (counted in whole units, a started stretch counting
/// whole), kept within the book's bounds.
pub fn attack(style: Style, attacking: bool, hilt: Option<f32>) -> i32 {
    attack_with_rules(style, attacking, hilt, &rules::DEFAULTS)
}

/// [`attack`] reading a live [`rules::RuleBook`].
pub fn attack_with_rules(
    style: Style,
    attacking: bool,
    hilt: Option<f32>,
    book: &rules::RuleBook,
) -> i32 {
    let power = &book.sabers.power;
    let mut strength = style_level_with_rules(style, book);
    if attacking {
        strength = strength * power.attacking_times + power.attacking_plus;
        if let Some(travel) = hilt {
            // A float cast saturates, so even an endless travel stays a
            // number; dividing once keeps it from overflowing.
            let units = travel as i32;
            if units > 0 {
                strength += 1 + (units - 1) / tolerance(style, book);
            }
        }
    }
    strength.clamp(power.least, power.most)
}

/// The power of a style that is not attacking: its level, kept within
/// the book's bounds.
pub fn style_power(style: Style) -> i32 {
    style_power_with_rules(style, &rules::DEFAULTS)
}

/// [`style_power`] reading a live [`rules::RuleBook`].
pub fn style_power_with_rules(style: Style, book: &rules::RuleBook) -> i32 {
    attack_with_rules(style, false, None, book)
}

/// When a super-break win carries its power.
#[derive(Clone, Copy)]
enum Gate {
    Always,
    Within([i32; 2]),
    Never,
}

/// The super-break wins' gates, one per new lock block, in the blocks'
/// order: each class pair (mine against theirs) side then top.
fn win_gate(block: usize, book: &rules::RuleBook) -> Gate {
    let breaks = &book.sabers.breaks;
    match block {
        0 | 4 => Gate::Within(breaks.s_side),
        1 => Gate::Within(breaks.s_dl_t),
        2 => Gate::Within(breaks.s_st_s),
        3 | 5 => Gate::Within(breaks.s_top),
        6 | 8 => Gate::Within(breaks.dl_side),
        7 | 12 | 15 | 17 => Gate::Always,
        9 => Gate::Within(breaks.dl_st_t),
        10 => Gate::Within(breaks.dl_s_s),
        11 => Gate::Within(breaks.dl_s_t),
        13 => Gate::Never,
        14 | 16 => Gate::Within(breaks.st_side),
        _ => Gate::Never,
    }
}

/// The new locks' animations come in blocks of five, one per class pair
/// and way: the normal break lost and won, the lock, the super-break lost
/// and won. Which block `torso` is in and its place there, if it is one.
fn new_lock_place(torso: Anim) -> Option<(usize, usize)> {
    let first = BOTH_LK_S_DL_S_B_1_L;
    torso.between(first, BOTH_LK_ST_S_T_SB_1_W).then(|| {
        let at = usize::from(torso.index() - first.index());
        // From the first block's start to the second's.
        let size = usize::from(BOTH_LK_S_DL_T_B_1_L.index() - first.index());
        (at / size, at % size)
    })
}

/// The place of one of the first block's animations in its block.
fn place_of(anim: Anim) -> usize {
    usize::from(anim.index() - BOTH_LK_S_DL_S_B_1_L.index())
}

/// Any of the eighteen super-break wins.
pub fn final_break_won(torso: Anim) -> bool {
    new_lock_place(torso).is_some_and(|(_, place)| place == place_of(BOTH_LK_S_DL_S_SB_1_W))
}

/// A super-break, won or lost.
pub fn final_break(torso: Anim) -> bool {
    final_break_won(torso) || final_break_lost(torso)
}

/// Any of the eighteen super-break losses.
pub fn final_break_lost(torso: Anim) -> bool {
    new_lock_place(torso).is_some_and(|(_, place)| place == place_of(BOTH_LK_S_DL_S_SB_1_L))
}

/// The power `torso` lends at `timer` (milliseconds left of it) to its
/// swinger, or to a defender (`defending`): some specials give a defender
/// only the defended power. A window `[end, start]` holds while at least
/// `end` ms are left and at least `start` have passed.
pub fn animation(anims: &AnimTable, torso: Anim, timer: i32, defending: bool) -> i32 {
    animation_with_rules(anims, torso, timer, defending, &rules::DEFAULTS)
}

/// [`animation`] reading a live [`rules::RuleBook`].
pub fn animation_with_rules(
    anims: &AnimTable,
    torso: Anim,
    timer: i32,
    defending: bool,
    book: &rules::RuleBook,
) -> i32 {
    let power = &book.sabers.power;
    let back = &book.sabers.windows.back;
    let down = &book.sabers.windows.down;
    let katas = &book.sabers.windows.katas;
    let leaps = &book.sabers.windows.leaps;
    let pull = &book.sabers.windows.pull;
    let spins = &book.sabers.windows.spins;
    let two_weapons = &book.sabers.windows.two_weapons;
    let elapsed = anims.get(torso).length_ms() - timer;
    let open = |[end, start]: [i32; 2]| timer >= end && elapsed >= start;
    let within = |window: [i32; 2], strength: i32| if open(window) { strength } else { 0 };
    let special = |window: [i32; 2]| within(window, power.special);
    let defended = |otherwise: i32| {
        if defending { power.defended } else { otherwise }
    };
    let while_true = |held: bool| if held { power.special } else { 0 };

    if torso.between(BOTH_A1_T__B_, BOTH_D1_B____) {
        return power.groups[0];
    }
    if torso.between(BOTH_A2_T__B_, BOTH_D2_B____) {
        return power.groups[1];
    }
    if torso.between(BOTH_A3_T__B_, BOTH_D3_B____) {
        return power.groups[2];
    }
    if torso.between(BOTH_A6_T__B_, BOTH_D7_B____) {
        return power.groups[3];
    }
    if torso.between(BOTH_P1_S1_T_, BOTH_H1_S1_BR) {
        return power.groups[4];
    }
    match torso {
        BOTH_A2_STABBACK1 => defended(special(back.stabback)),
        BOTH_ATTACK_BACK => special(back.attack_back),
        BOTH_CROUCHATTACKBACK1 => special(back.crouch_back),
        BOTH_BUTTERFLY_LEFT | BOTH_BUTTERFLY_RIGHT | BOTH_BUTTERFLY_FL1 | BOTH_BUTTERFLY_FR1 => {
            power.special
        }
        BOTH_LUNGE2_B__T_ => defended(special(leaps.lunge)),
        BOTH_FORCELEAP2_T__B_ => special(leaps.force_leap),
        BOTH_VS_ATR_S | BOTH_VS_ATL_S | BOTH_VT_ATR_S | BOTH_VT_ATL_S => power.special,
        BOTH_JUMPFLIPSLASHDOWN1 => special(leaps.flip_slash),
        BOTH_JUMPFLIPSTABDOWN => special(leaps.flip_stab),
        BOTH_JUMPATTACK6 => {
            while_true(open(two_weapons.jump_dual_first) || open(two_weapons.jump_dual_second))
        }
        BOTH_JUMPATTACK7 => special(leaps.back_flip),
        BOTH_SPINATTACK6 => within(spins.spin_dual, power.spin),
        BOTH_SPINATTACK7 => within(spins.spin, power.spin),
        BOTH_FORCELONGLEAP_ATTACK => while_true(elapsed <= leaps.long_leap),
        BOTH_STABDOWN | BOTH_STABDOWN_DUAL => while_true(timer <= down.stab_down),
        BOTH_STABDOWN_STAFF => while_true(timer <= down.stab_down_staff),
        BOTH_A6_SABERPROTECT => special(two_weapons.saber_protect),
        BOTH_A7_SOULCAL => special(katas.soulcal),
        BOTH_A1_SPECIAL => special(katas.kata_fast),
        BOTH_A2_SPECIAL => special(katas.kata_medium),
        BOTH_A3_SPECIAL => special(katas.kata_strong),
        BOTH_FLIP_ATTACK7 => power.special,
        BOTH_PULL_IMPALE_STAB => defended(special(pull.pull_stab)),
        BOTH_PULL_IMPALE_SWING => special(pull.pull_swing),
        BOTH_ALORA_SPIN_SLASH => special(spins.alora_spin),
        BOTH_A6_FB | BOTH_A6_LR => defended(special(two_weapons.mirror)),
        BOTH_ROLL_STAB => defended(while_true(elapsed <= leaps.roll_stab)),
        _ if final_break_won(torso) => {
            let block = new_lock_place(torso).map_or(0, |(block, _)| block);
            match win_gate(block, book) {
                Gate::Always => power.super_break,
                Gate::Within(window) => within(window, power.super_break),
                Gate::Never => 0,
            }
        }
        _ => 0,
    }
}

/// The single-saber katas' bonus to animation power.
pub fn kata_bonus(torso: Anim) -> i32 {
    kata_bonus_with_rules(torso, &rules::DEFAULTS)
}

/// [`kata_bonus`] reading a live [`rules::RuleBook`].
pub fn kata_bonus_with_rules(torso: Anim, book: &rules::RuleBook) -> i32 {
    match torso {
        BOTH_A1_SPECIAL | BOTH_A2_SPECIAL | BOTH_A3_SPECIAL => book.sabers.power.kata_bonus,
        _ => 0,
    }
}
