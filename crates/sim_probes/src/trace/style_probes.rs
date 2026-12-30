//! The sim's checks of mod lightsaber styles (`combat::saber::styles`), run
//! in the `kjk sim probes --only "saber styles"` group with the checks of
//! the sample mod. Each duel here is a duel of the `m6` trace's made-up
//! fighters (`duels::play`) under the Advanced rules, on the made-up stance
//! sets (`stances::synthetic`). A mod style is declared with the trace's
//! `style` directive. The style copies the set "synthetic_a", so a fighter
//! in the style's set plays the same animations as one in set 1, and only
//! the style's multipliers differ.
//!
//! The checks show these things. A player's character stands in the
//! style's set, and an enemy that a `tags` row names stands in it too. A
//! blow of a style with 900 thousandths of damage deals 90% of the base
//! style's damage. A swing of a style with 1100 thousandths of swing time
//! takes 110% of the base style's time. A block of a style with 800
//! thousandths of block cost spends 80% of the base style's block points.
//! A style whose skeleton names no stance set binds no character. The
//! hooks that code registers and the styles run in the order of their keys,
//! and the result is held within its bounds.

use std::sync::Arc;

use super::duels::{duel_skeleton, play};
use super::stances;
use crate::combat::Fighter;
use crate::combat::damage::FriendlyFire;
use crate::combat::mind;
use crate::combat::saber::duel::tap::{self, Tapped};
use crate::combat::saber::moves::Move;
use crate::combat::saber::styles::{Bound, ModStyle, ModStyles, Who};
use crate::combat::saber::{SaberRules, Style};
use crate::combat::sheet::Sheet;
use crate::hooks::{HookKey, HookList, MoveMod, MoveSite, SaberMove};
use crate::motion::{AnimInfo, AnimTable, MotionState};
use crate::probe::{Checks, check};
use crate::snapshot::{Kind, SimId, Snapshot};
use crate::{
    Command, Level, Seat, SimWorld, StepReason, TickInput, TickRate, WorldConfig, buttons,
};

/// The ticks that light both blades and wait until both fighters stand
/// ready. The made-up draw takes about 170 ticks.
const LIGHT: &str = "tick 1 b0=attack b1=attack\ntick 200";

/// The number of the style's own set: after "synthetic_a" (1) and
/// "synthetic_b" (2).
const STYLE_SET: u8 = 3;

/// A duel of two medium fighters 45 units apart, facing each other, under
/// the Advanced rules on the made-up sets. `style` is a `style` directive
/// (or nothing). Seat `plain` is put in set 1, so only the other seat takes
/// the style. `then` follows the lighting of the blades.
fn fight(style: &str, plain: u8, then: &str) -> String {
    format!(
        "scenario probe\nrules advanced\nseed 7\nstances synthetic\n{style}\n\
         fighter 0 medium x=0 defence=2 tiers=2 fp=100 hp=400\n\
         fighter 1 medium x=45 yaw=180 defence=2 tiers=2 fp=100 hp=400\n\
         stance {plain} 1\nbegin\n{LIGHT}\n{then}\n"
    )
}

/// A style directive for the style "form_zero" of the medium style, in a
/// copy of "synthetic_a", taken by every player, with `keys` (such as
/// `damage=900`).
fn form_zero(keys: &str) -> String {
    format!("style form_zero medium synthetic_a player=1 {keys}")
}

/// Seat `n`'s fighter at every tick of `ticks`.
fn seat(ticks: &[Snapshot], n: u8) -> Vec<Fighter> {
    ticks
        .iter()
        .filter_map(|tick| tick.own(Seat(n)).and_then(|entity| entity.fighter))
        .collect()
}

/// The first placed creature's fighter in `snapshot`.
fn creature(snapshot: &Snapshot) -> Option<Fighter> {
    snapshot.entities.iter().find_map(|entity| {
        (entity.kind == Kind::Object(crate::module::ObjectKind::Creature, 0))
            .then_some(entity.fighter)
            .flatten()
    })
}

/// The first fall of `fighters`' vitality (hundredths), from one tick to
/// the next.
fn first_damage(fighters: &[Fighter]) -> Option<i32> {
    fighters
        .windows(2)
        .map(|pair| pair[0].hp - pair[1].hp)
        .find(|fall| *fall > 0)
}

/// How many ticks the first swing of `fighters` takes: the ticks of the
/// first unbroken run in which its move is a start or an attack.
fn first_swing(fighters: &[Fighter]) -> usize {
    let swinging = |f: &Fighter| f.saber.current_move.start() || f.saber.current_move.attack();
    fighters
        .iter()
        .skip_while(|f| !swinging(f))
        .take_while(|f| swinging(f))
        .count()
}

/// What the blocker's block points changed by on the tick of the first
/// exchange its block stopped, and that tick's number.
fn first_block(text: &str) -> Result<(i32, u64), String> {
    tap::listen();
    let ticks = play(text);
    let stopped = tap::take().into_iter().find_map(|tapped| match tapped {
        Tapped::Exchange { tick, stopped, .. } if stopped => Some(tick),
        _ => None,
    });
    tap::stop();
    let ticks = ticks?;
    let tick = stopped.ok_or("no block stopped a swing")?;
    let points = |at: u64| {
        ticks
            .iter()
            .find(|snapshot| snapshot.tick == at)
            .and_then(|snapshot| snapshot.own(Seat(1)))
            .and_then(|entity| entity.fighter)
            .map(|f| i32::from(f.saber.duel.points))
            .ok_or(format!("no blocker at tick {at}"))
    };
    Ok((points(tick)? - points(tick - 1)?, tick))
}

/// One single swing of seat 0, at a seat 1 that stands still.
const SWING: &str = "tick 1 b0=attack\ntick 300";

/// One single swing of seat 0, at a seat 1 that holds block.
const BLOCKED: &str = "tick 1 b0=attack h1=block\ntick 300 h1=block";

/// A player's character stands in the style's own set, number 3. Without
/// the style it stands in set 1.
fn player_takes_style() -> Result<String, String> {
    let set = |style: &str| -> Result<Option<u8>, String> {
        let ticks = play(&fight(style, 1, "tick 1"))?;
        Ok(seat(&ticks, 0).last().map(|f| f.stance_set))
    };
    let (with, without) = (set(&form_zero(""))?, set("")?);
    check(
        with == Some(STYLE_SET) && without == Some(1),
        format!("seat 0 stands in set {with:?} with the style and in set {without:?} without it"),
    )
}

/// An enemy whose tag a style's `tags` row names stands in the style's set.
/// Without the style the made-up table puts it in set 2.
fn enemy_takes_style() -> Result<String, String> {
    let set = |style: &str| -> Result<Option<u8>, String> {
        let text = format!(
            "scenario probe\nrules advanced\nseed 7\nstances synthetic\n{style}\n\
             fighter 0 medium x=0 defence=2 tiers=2 fp=100 hp=400\n\
             creature medium x=45 yaw=180 defence=2 tiers=2 fp=100 tag=dark_sith_1\n\
             begin\ntick 10\n"
        );
        Ok(play(&text)?
            .iter()
            .rev()
            .find_map(creature)
            .map(|f| f.stance_set))
    };
    let style = "style form_zero medium synthetic_a tags=*sith*";
    let (with, without) = (set(style)?, set("")?);
    check(
        with == Some(STYLE_SET) && without == Some(2),
        format!(
            "the enemy tagged dark_sith_1 stands in set {with:?} with the style and in set {without:?} without it"
        ),
    )
}

/// A style whose skeleton names no stance set binds nothing: the player
/// stays in set 1 and its swing deals the base style's damage.
fn unknown_skeleton_binds_nothing() -> Result<String, String> {
    let run = |style: &str| -> Result<(Option<u8>, Option<i32>), String> {
        let ticks = play(&fight(style, 1, SWING))?;
        Ok((
            seat(&ticks, 0).last().map(|f| f.stance_set),
            first_damage(&seat(&ticks, 1)),
        ))
    };
    let ghost = run("style ghost medium no_such_skeleton player=1 damage=500")?;
    let plain = run("")?;
    check(
        ghost == plain && ghost.0 == Some(1),
        format!("with the style (set, damage) {ghost:?}; without it {plain:?}"),
    )
}

/// The first blow of a style with 900 thousandths of damage deals 90% of
/// the base style's first blow, rounded toward zero. The blow's damage
/// follows its cadence, and the style scales the cadence.
fn damage_scaled() -> Result<String, String> {
    let damage = |style: &str| -> Result<i32, String> {
        let ticks = play(&fight(style, 1, SWING))?;
        first_damage(&seat(&ticks, 1)).ok_or("the swing dealt no damage".into())
    };
    let (styled, plain) = (damage(&form_zero("damage=900"))?, damage("")?);
    let want = MoveMod::apply(i64::from(plain), 900) as i32;
    check(
        (styled - want).abs() <= 1 && styled < plain,
        format!(
            "the first blow dealt {styled} hundredths with the style and {plain} without it; 90% is {want}"
        ),
    )
}

/// The first swing of a style with 1100 thousandths of swing time takes
/// 110% of the base style's ticks, give or take one tick.
fn swing_time_scaled() -> Result<String, String> {
    let ticks = |style: &str| -> Result<usize, String> {
        Ok(first_swing(&seat(&play(&fight(style, 1, SWING))?, 0)))
    };
    let (styled, plain) = (ticks(&form_zero("time=1100"))?, ticks("")?);
    let want = plain * 11 / 10;
    check(
        plain > 0 && styled.abs_diff(want) <= 1 && styled > plain,
        format!(
            "the first swing took {styled} ticks with the style and {plain} without it; 110% is {want}"
        ),
    )
}

/// A level with uniform 320 ms animations on the duel skeleton and synthetic
/// stance sets so chained attacks follow within 750 ms, as real Jedi Academy
/// lightsaber animations do.
fn short_chain_level(style: Option<ModStyle>) -> Result<Level, String> {
    let skeleton = Arc::new(duel_skeleton()?);
    let table = AnimTable::from_lookup(|_| {
        Some(AnimInfo {
            first_frame: 8,
            frames: 16,
            frame_lerp: 20,
            feet: Some([[2.0, 6.0], [-2.0, -6.0]]),
            looping: false,
        })
    })
    .with_skeleton(skeleton);
    let table = stances::synthetic(table)?;
    let arena = Level::arena();
    let level = Level::new("m6", arena.collision().clone(), Arc::new(table))
        .with_friendly_fire(FriendlyFire::Full);
    Ok(match style {
        Some(style) => level.with_styles(&ModStyles::of([style])),
        None => level,
    })
}

/// Runs chained attacks by seat 0 against a still seat 1 on `short_chain_level`
/// with fixed-damage blades (no dice or critical variance) and returns the
/// second (chained) swing's cadence (ms) and total damage dealt (hundredths).
fn run_chained_swing(style: Option<ModStyle>) -> Result<(u32, i32), String> {
    let level = short_chain_level(style)?;
    let config = WorldConfig {
        seed: 7,
        seats: 2,
        ..WorldConfig::one_seat()
    };
    let mut world = SimWorld::new(config, level.clone()).map_err(|e| e.to_string())?;
    let mut start = world.snapshot();
    start.saber_rules = SaberRules::DuelAdvanced;
    let mut sheet = Sheet::dev_jedi();
    sheet.max_hp = 800;
    sheet.defence = 2;
    sheet.bab = 20;
    if let Some(weapon) = sheet.weapons[0].as_mut() {
        weapon.dice = 1;
        weapon.die = 1;
        weapon.bonus_dice = 0;
        weapon.bonus_die = 0;
        weapon.crit_threat = 0;
        weapon.crit_mult = 1;
        weapon.attack_bonus = 20;
        weapon.damage_bonus = 19;
    }
    sheet.weapons[1] = None;
    for (seat, origin, yaw) in [
        (0u8, [0.0, 0.0, 0.0], 0.0f32),
        (1u8, [26.0, 0.0, 0.0], 180.0),
    ] {
        let entity = start
            .entities
            .iter_mut()
            .find(|e| e.kind == Kind::Avatar(crate::PcSlot(seat)))
            .ok_or("missing avatar seat")?;
        entity.player = Some(MotionState::standing(origin, yaw));
        let mut seat_sheet = sheet;
        if seat == 1 {
            seat_sheet.weapons[0] = None;
        }
        entity.sheet = Some(seat_sheet);
        entity.fighter = Some(Fighter::of(&seat_sheet));
    }
    crate::world::stances::restance_snapshot(&mut start, &level);
    if let Some(target) = start
        .entities
        .iter_mut()
        .find(|e| e.kind == Kind::Avatar(crate::PcSlot(1)))
        .and_then(|e| e.fighter.as_mut())
    {
        target.stance_set = 1;
    }
    let mut book = rules::RuleBook::defaults();
    book.combat.location.head = 1000;
    book.combat.location.arm = 1000;
    book.combat.location.leg = 1000;
    book.combat.location.hand = 1000;
    book.combat.location.foot = 1000;
    book.combat.location.body = 1000;
    let mut world = SimWorld::from_snapshot_with_rules(&start, level, Arc::new(book))
        .map_err(|e| e.to_string())?;
    let rate = TickRate::default();
    let mut ticks = Vec::with_capacity(420);
    let mut last = start;
    // Light seat 0's blade and let it settle before chaining swings.
    for step in 1..=80u64 {
        let mut input = TickInput::default();
        if step == 1 {
            input.insert(
                Seat(0),
                Command {
                    buttons: buttons::ATTACK,
                    ..Command::default()
                },
            );
        }
        let tick = last.tick + 1;
        last = crate::step(
            &mut world,
            tick,
            &input,
            rate.msec(tick),
            StepReason::Authority,
        );
    }
    // Hold attack and alternate light right/left keys whenever an attack move
    // changes so swings chain directly back and forth within 750 ms.
    let mut right: i8 = 1;
    let mut prev_move = Move::NONE;
    for _ in 0..340u64 {
        let p0 = last
            .own(Seat(0))
            .and_then(|e| e.player)
            .ok_or("missing seat 0 player")?;
        let p1 = last
            .own(Seat(1))
            .and_then(|e| e.player)
            .ok_or("missing seat 1 player")?;
        let current = last
            .own(Seat(0))
            .and_then(|e| e.fighter)
            .map_or(Move::NONE, |f| f.saber.current_move);
        if current != prev_move && current.attack() {
            right = -right;
        }
        prev_move = current;
        let (pitch0, yaw0) = mind::aim(mind::eye(&p0), mind::chest(&p1));
        let mut input = TickInput::default();
        input.insert(
            Seat(0),
            Command {
                right,
                buttons: buttons::ATTACK,
                ..mind::looking(&p0, pitch0, yaw0)
            },
        );
        let tick = last.tick + 1;
        last = crate::step(
            &mut world,
            tick,
            &input,
            rate.msec(tick),
            StepReason::Authority,
        );
        ticks.push(last.clone());
    }
    // Group each damage drop under the attack swing (`struck_ms`) that delivered
    // it: a delivery on the tick a new swing begins belongs to the swing that
    // just ended (`pair[0]`).
    let mut by_swing: Vec<(u64, u32, i32)> = Vec::new();
    for pair in ticks.windows(2) {
        let (Some(f0_prev), Some(f0_now), Some(f1_prev), Some(f1_now)) = (
            pair[0].own(Seat(0)).and_then(|e| e.fighter),
            pair[1].own(Seat(0)).and_then(|e| e.fighter),
            pair[0].own(Seat(1)).and_then(|e| e.fighter),
            pair[1].own(Seat(1)).and_then(|e| e.fighter),
        ) else {
            continue;
        };
        let drop = f1_prev.hp - f1_now.hp;
        if drop <= 0 {
            continue;
        }
        let swing = if f0_prev.swing.struck_ms != f0_now.swing.struck_ms
            && f0_prev.swing.saber_move.attack()
        {
            f0_prev.swing
        } else {
            f0_now.swing
        };
        if let Some(entry) = by_swing.iter_mut().find(|entry| entry.0 == swing.struck_ms) {
            entry.2 += drop;
        } else {
            by_swing.push((swing.struck_ms, swing.cadence_ms, drop));
        }
    }
    let &(_, cadence, damage) = by_swing.get(1).ok_or(format!(
        "fewer than two swings landed in chain: {by_swing:?}"
    ))?;
    Ok((cadence, damage))
}

/// On chained swings that follow within 750 ms, changing the swing-time factor
/// keeps each blow's cadence and damage at the base style's level. A 150%
/// slower style and a 60% faster style both keep the base style's chained
/// cadence and per-blow damage, and combining 150% or 60% swing time with 90%
/// damage deals 90% of the base style's damage on the chained blow.
fn chained_swing_damage() -> Result<String, String> {
    let make = |damage_permille: u32, swing_time_permille: u32| ModStyle {
        id: "form_zero".to_string(),
        base: Style::Medium,
        skeleton: "synthetic_a".to_string(),
        moves: MoveMod {
            damage_permille,
            swing_time_permille,
            block_cost_permille: 1000,
        },
        who: Who {
            player: true,
            ..Who::default()
        },
        key: HookKey {
            priority: 0,
            mod_index: 0,
            entry: 0,
        },
        unlock_feat_rows: Vec::new(),
        display_name: None,
        hud_color: None,
    };
    let (plain_cadence, plain_hit) = run_chained_swing(None)?;
    let (slow_cadence, slow_hit) = run_chained_swing(Some(make(1000, 1500)))?;
    let (fast_cadence, fast_hit) = run_chained_swing(Some(make(1000, 600)))?;
    let (slow90_cadence, slow90_hit) = run_chained_swing(Some(make(900, 1500)))?;
    let (fast90_cadence, fast90_hit) = run_chained_swing(Some(make(900, 600)))?;
    let want90 = MoveMod::apply(i64::from(plain_hit), 900) as i32;
    let chained = plain_cadence < 750;
    let cadence_ok = slow_cadence.abs_diff(plain_cadence) <= 25
        && fast_cadence.abs_diff(plain_cadence) <= 25
        && slow90_cadence.abs_diff(plain_cadence) <= 25
        && fast90_cadence.abs_diff(plain_cadence) <= 25;
    let damage_ok = (slow_hit - plain_hit).abs() <= plain_hit / 20
        && (fast_hit - plain_hit).abs() <= plain_hit / 20
        && (slow90_hit - want90).abs() <= plain_hit / 20
        && (fast90_hit - want90).abs() <= plain_hit / 20;
    check(
        chained && cadence_ok && damage_ok,
        format!(
            "second swing cadence/damage: plain {plain_cadence}ms/{plain_hit}, \
             slow(1500) {slow_cadence}ms/{slow_hit}, fast(600) {fast_cadence}ms/{fast_hit}, \
             slow+90% {slow90_cadence}ms/{slow90_hit}, fast+90% {fast90_cadence}ms/{fast90_hit} \
             (expected ~{want90})"
        ),
    )
}

/// The first block of a style with 800 thousandths of block cost spends
/// 80% of the base style's block points. The style is the blocker's, seat
/// 1's. The attacker, seat 0, stands in set 1.
fn block_cost_scaled() -> Result<String, String> {
    let (styled, at) = first_block(&fight(&form_zero("block=800"), 0, BLOCKED))?;
    let (plain, plain_at) = first_block(&fight("", 0, BLOCKED))?;
    let want = MoveMod::apply(i64::from(plain), 800) as i32;
    check(
        plain < 0 && (styled - want).abs() <= 1 && at == plain_at,
        format!(
            "the first block changed the blocker's points by {styled} with the style (tick {at}) and \
             by {plain} without it (tick {plain_at}); 80% is {want}"
        ),
    )
}

/// A style bound to set 3 of the medium style, with `moves`, and the key
/// `(0, 0, 0)`.
fn bound(moves: MoveMod) -> Bound {
    Bound {
        key: HookKey {
            priority: 0,
            mod_index: 0,
            entry: 0,
        },
        set: STYLE_SET,
        style: Style::Medium as u8,
        moves,
        unlock_bit: None,
    }
}

/// A code hook that sets the damage factor to 1200, whatever it was.
fn sets_damage(_: &crate::hooks::MoveActor, out: &mut MoveMod) {
    out.damage_permille = 1200;
}

/// A code hook that triples every factor.
fn triples(_: &crate::hooks::MoveActor, out: &mut MoveMod) {
    out.scale_by(MoveMod {
        damage_permille: 3000,
        swing_time_permille: 3000,
        block_cost_permille: 3000,
    });
}

/// The damage factor `eval` gives an actor in the style's set, with the
/// hook `hook` at priority `priority` and the style at priority 0.
fn ordered(hook: fn(&crate::hooks::MoveActor, &mut MoveMod), priority: i32) -> Option<MoveMod> {
    let mut hooks: HookList<dyn SaberMove> = HookList::new();
    let key = HookKey {
        priority,
        mod_index: 1,
        entry: 0,
    };
    hooks.insert(key, Box::new(hook)).ok()?;
    let styles = [bound(MoveMod {
        damage_permille: 900,
        ..MoveMod::default()
    })];
    let no_unlocks = crate::combat::saber::styles::StyleUnlocks::new();
    let site = MoveSite {
        hooks: &hooks,
        styles: &styles,
        unlocks: &no_unlocks,
        input_ranges: &[],
        components: None,
    };
    site.eval(SimId(1), Some(Style::Medium), STYLE_SET, Move::A_TL2BR, 0)
}

/// The site runs the styles and the code hooks in the order of their keys,
/// and holds the result within 500 and 2000 thousandths. A hook before the
/// style that sets damage to 1200 is then scaled to 1080 by the style. A
/// hook after the style sets it to 1200. A hook that triples every factor
/// is held to 2000 for swing time and block cost, and the style's 900
/// tripled is held to 2000 too. A site with no style and no hook gives
/// nothing. A character outside the style's set or style gives nothing.
fn order_and_bounds() -> Result<String, String> {
    let damage = |moves: Option<MoveMod>| moves.map(|moves| moves.damage_permille);
    let before = damage(ordered(sets_damage, -1));
    let after = damage(ordered(sets_damage, 1));
    let tripled = ordered(triples, 1);
    let empty = MoveSite::none().eval(SimId(1), Some(Style::Medium), STYLE_SET, Move::A_TL2BR, 0);
    let styles = [bound(MoveMod {
        damage_permille: 900,
        ..MoveMod::default()
    })];
    let no_unlocks = crate::combat::saber::styles::StyleUnlocks::new();
    let only_styles = MoveSite {
        hooks: &HookList::new(),
        styles: &styles,
        unlocks: &no_unlocks,
        input_ranges: &[],
        components: None,
    };
    let outside = [
        only_styles.eval(SimId(1), Some(Style::Medium), 1, Move::A_TL2BR, 0),
        only_styles.eval(SimId(1), Some(Style::Strong), STYLE_SET, Move::A_TL2BR, 0),
    ];
    let most = MoveMod {
        damage_permille: 2000,
        swing_time_permille: 2000,
        block_cost_permille: 2000,
    };
    check(
        before == Some(1080)
            && after == Some(1200)
            && tripled == Some(most)
            && empty.is_none()
            && outside == [None, None],
        format!(
            "damage with a hook before the style {before:?}, after it {after:?}; a tripling hook \
             {tripled:?}; an empty site {empty:?}; outside the set or the style {outside:?}"
        ),
    )
}

/// One check of the group.
type Case = fn() -> Result<String, String>;

const CASES: [(&str, Case); 8] = [
    ("player_takes_style", player_takes_style),
    ("enemy_takes_style", enemy_takes_style),
    (
        "unknown_skeleton_binds_nothing",
        unknown_skeleton_binds_nothing,
    ),
    ("damage_scaled", damage_scaled),
    ("swing_time_scaled", swing_time_scaled),
    ("chained_swing_damage", chained_swing_damage),
    ("block_cost_scaled", block_cost_scaled),
    ("order_and_bounds", order_and_bounds),
];

pub fn probes() -> Checks {
    CASES.iter().map(|&(name, case)| (name, case())).collect()
}
