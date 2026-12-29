//! The probes of the Force rebalance's first fixes (`kjk sim probes --only
//! <name>`), on the proving ground, no install:
//! - a full Force Jump costs the same number of Force points at each rank
//!   for a pool of 40 and a pool of 200, about 7, 5 and 3 points;
//! - Cure does nothing while the Jedi's hand is out, and shows the hand
//!   when it works;
//! - Force Pull costs what Force Push costs for a Jedi who knows Force Wave;
//! - a Jedi under Resist Force gains half of what a Force Push or one strike
//!   of Shock cost its caster;
//! - a target with a very high Force resistance is not thrown by Force Wave,
//!   and one with a very high Reflex save is thrown more slowly and stays on
//!   its feet;
//! - Force Wave's script asking `ResistForce` and `ReflexSave` of a target
//!   the throw rolled for gets the throw's answers;
//! - a target still knocked down by Force Wave's script, held by Force
//!   Whirlwind, or stunned by an effect of Force Whirlwind's script takes no
//!   damage from Force Wave, and the Jedi is still charged.

use crate::math::DetFloat as _;
use script_ncs::asm::{Expr, call, script};
use script_ncs::catalog::Catalog;

use super::super::{Fighting, Id, Player, SimWorld};
use crate::combat::effects::{self, Lasting, Modifies};
use crate::combat::force::{Gesture, PULL, ja};
use crate::combat::sheet::{Rows, factions, feats, flags};
use crate::combat::spells::{
    FORCE_POWER_CURE, FORCE_POWER_DRAIN_LIFE, FORCE_POWER_DROID_DESTROY, FORCE_POWER_FORCE_BREACH,
    FORCE_POWER_FORCE_PUSH, FORCE_POWER_FORCE_WAVE, FORCE_POWER_FORCE_WHIRLWIND, FORCE_POWER_KILL,
    FORCE_POWER_LIGHT_SABER_THROW, FORCE_POWER_LIGHTNING, FORCE_POWER_SHOCK,
};
use crate::combat::{Fighter, Sheet};
use crate::input::{Command, Seat, TickInput, buttons};
use crate::module::{ObjectData, ObjectKind, Placement, Repute, Toughness};
use crate::probe::{Checks, check};
use crate::script::effects::Hold;
use crate::script::{Talent, Talents};
use crate::snapshot::{Kind, SimId, Snapshot};
use crate::{StepReason, WorldConfig};

const MSEC: u32 = 8;

/// Where the Jedi stands (metres, the ground's own axes), facing +X, and
/// where the one creature it aims at stands, 2.5 m ahead: close enough for
/// Force Wave to knock it down.
const JEDI_AT: (f32, f32) = (-7.0, 0.0);
const FOE_AT: (f32, f32) = (-4.5, 0.0);

/// The probes' powers and their costs (whole Force points).
const COSTS: [(u16, u16); 5] = [
    (FORCE_POWER_FORCE_PUSH, 10),
    (FORCE_POWER_FORCE_WHIRLWIND, 15),
    (FORCE_POWER_FORCE_WAVE, 20),
    (FORCE_POWER_CURE, 10),
    (FORCE_POWER_SHOCK, 10),
];

/// What one power costs in the probes (hundredths of a Force point).
fn cost_of(row: u16) -> i32 {
    COSTS
        .iter()
        .find(|(known, _)| *known == row)
        .map_or(0, |(_, cost)| i32::from(*cost) * 100)
}

/// The damage Force Wave's probe script deals to each creature it reaches
/// (whole hit points), and how long it knocks each one down (seconds).
const WAVE_DAMAGE: i32 = 5;
const WAVE_DOWN_S: f32 = 6.0;

/// How long the Jedi waits between two Force Waves (ms): past the push's
/// delay and the time its hand is busy after the first, well inside the
/// script's knockdown.
const BETWEEN_WAVES_MS: u64 = 2500;

const CATALOG: &str = r#"
int DURATION_TYPE_INSTANT = 0;
int DURATION_TYPE_TEMPORARY = 1;
int DAMAGE_TYPE_UNIVERSAL = 8;
// 0
object GetFirstObjectInShape(int nShape, float fSize, location lTarget, int bLineOfSight = FALSE, int nObjectFilter = 1, vector vOrigin = [0.0,0.0,0.0]);
// 1
object GetNextObjectInShape(int nShape, float fSize, location lTarget, int bLineOfSight = FALSE, int nObjectFilter = 1, vector vOrigin = [0.0,0.0,0.0]);
// 2
location GetSpellTargetLocation();
// 3
void ApplyEffectToObject(int nDurationType, effect eEffect, object oTarget, float fDuration = 0.0f);
// 4
effect EffectDamage(int nDamageAmount, int nDamageType = DAMAGE_TYPE_UNIVERSAL, int nDamagePower = 0);
// 5
effect EffectKnockdown();
// 6
int ReflexSave(object oCreature, int nDC, int nSaveType = 0, object oSaveVersus = OBJECT_SELF);
// 7
int ResistForce(object oSource, object oTarget);
// 8
void SetCustomToken(int nCustomTokenNumber, string sTokenValue);
// 9
string IntToString(int nInteger);
// 10
int GetLastSpell();
// 11
void ChangeToStandardFaction(object oCreatureToChange, int nStandardFaction);
// 12
object GetObjectByTag(string sTag, int nNth = 0);
"#;

/// The custom tokens Force Wave's probe impact sets: what its own
/// `ResistForce` and `ReflexSave` answered for the first creature caught,
/// the save against `SCRIPT_DC`, which no roll can reach.
const RESIST_TOKEN: i32 = 8;
const SAVE_TOKEN: i32 = 9;
const SCRIPT_DC: i32 = 900;

/// Force Wave's probe impact: the first creature caught asked
/// `ResistForce` and `ReflexSave` (`RESIST_TOKEN`, `SAVE_TOKEN`), then
/// `WAVE_DAMAGE` to each creature the delivery caught, then a knockdown of
/// `WAVE_DOWN_S` on each, as K1's script holds its targets down. The
/// probe's assembler has no loops, so each walk over the caught creatures is
/// written out for the first four.
fn wave_impact() -> Result<fmt_odyssey::ncs::Ncs, String> {
    let catalog = Catalog::parse(CATALOG).map_err(|e| format!("{e:?}"))?;
    let shape = |routine: &str| {
        call(
            routine,
            [
                Expr::Int(4),
                Expr::Float(10.0),
                call("GetSpellTargetLocation", []),
                Expr::Int(0),
                Expr::Int(1),
                Expr::Vector([0.0; 3]),
            ],
        )
    };
    let walk = |effect: Expr, duration: (i32, f32)| {
        (0..4).map(move |n| {
            let routine = if n == 0 {
                "GetFirstObjectInShape"
            } else {
                "GetNextObjectInShape"
            };
            call(
                "ApplyEffectToObject",
                [
                    Expr::Int(duration.0),
                    effect.clone(),
                    shape(routine),
                    Expr::Float(duration.1),
                ],
            )
        })
    };
    let damage = call(
        "EffectDamage",
        [Expr::Int(WAVE_DAMAGE), Expr::Int(8), Expr::Int(0)],
    );
    let asked = |token: i32, answer: Expr| {
        call(
            "SetCustomToken",
            [Expr::Int(token), call("IntToString", [answer])],
        )
    };
    let first = || shape("GetFirstObjectInShape");
    let statements: Vec<Expr> = [
        asked(RESIST_TOKEN, call("ResistForce", [Expr::Me, first()])),
        asked(
            SAVE_TOKEN,
            call(
                "ReflexSave",
                [first(), Expr::Int(SCRIPT_DC), Expr::Int(0), Expr::Me],
            ),
        ),
    ]
    .into_iter()
    .chain(walk(damage, (0, 0.0)))
    .chain(walk(call("EffectKnockdown", []), (1, WAVE_DOWN_S)))
    .collect();
    script(&catalog, &statements)
}

/// A point of the ground (metres) as a body's origin there (units).
fn origin(at: (f32, f32)) -> crate::math::Vec3 {
    crate::script::standing(crate::determinism::ground_point(at.0, at.1, 0.0))
}

/// The proving ground with the Jedi `jedi` at `JEDI_AT` and, if given, one
/// creature `foe` at `FOE_AT`, the probes' costs, and with `scripted` Force
/// Wave's probe impact script.
pub(super) struct Ground {
    pub(super) world: SimWorld,
    pub(super) jedi: SimId,
    foe: Option<SimId>,
}

impl Ground {
    fn new(jedi: Sheet, foe: Option<Sheet>, scripted: bool) -> Result<Ground, String> {
        let size = usize::from(FORCE_POWER_SHOCK) + 1;
        let library = if scripted {
            let mut impacts = vec![String::new(); size];
            impacts[usize::from(FORCE_POWER_FORCE_WAVE)] = "probe_wave".into();
            let talents = Talents {
                spells: vec![Talent::default(); size],
                impacts,
                ..Talents::default()
            };
            Some(crate::probe::library_with(
                CATALOG,
                [("probe_wave", wave_impact()?)],
                talents,
            ))
        } else {
            None
        };
        Ground::with(jedi, foe, &COSTS, library)
    }

    /// The proving ground with the Jedi `jedi` at `JEDI_AT` and, if given,
    /// one creature `foe` at `FOE_AT`. Each power of `costs` costs its whole
    /// Force points, and every other row nothing. The level's script library
    /// is `library`, if given.
    pub(super) fn with(
        jedi: Sheet,
        foe: Option<Sheet>,
        costs: &[(u16, u16)],
        library: Option<crate::script::Library>,
    ) -> Result<Ground, String> {
        let ground = crate::determinism::proving_ground();
        let mut data = (**ground.module().ok_or("the ground has no module")?).clone();
        data.repute = Repute::at_war([factions::PLAYER, factions::HOSTILE_1]);
        let size = costs.iter().map(|&(row, _)| usize::from(row) + 1).max();
        data.force_costs = vec![0; size.unwrap_or(0)];
        for &(row, cost) in costs {
            data.force_costs[usize::from(row)] = cost;
        }
        if let Some(foe) = foe {
            data.placements.push(Placement::Own(ObjectData {
                sheet: Some(foe),
                template: "foe".into(),
                ..ObjectData::bare(
                    ObjectKind::Creature,
                    "foe",
                    crate::determinism::ground_point(FOE_AT.0, FOE_AT.1, 0.0),
                )
            }));
        }
        let mut level = ground.with_module(data);
        if let Some(library) = library {
            level = level.with_scripts(library);
        }
        let config = WorldConfig {
            sheet: jedi,
            ..WorldConfig::one_seat()
        };
        let mut world = SimWorld::new(config, level).map_err(|e| e.to_string())?;
        let start = world.snapshot();
        let jedi = start.body(Seat(0)).ok_or("no player")?.id;
        let foe = start
            .entities
            .iter()
            .find(|entity| matches!(entity.kind, Kind::Object(ObjectKind::Creature, _)))
            .map(|entity| entity.id);
        let mut bodies = world.world.query::<(&Id, &mut Player)>();
        for (id, mut body) in bodies.iter_mut(&mut world.world) {
            if id.0 == jedi {
                let at = origin(JEDI_AT);
                body.0.origin[0] = at[0];
                body.0.origin[1] = at[1];
            }
        }
        let mut ground = Ground { world, jedi, foe };
        ground.step(Command::default());
        Ok(ground)
    }

    pub(super) fn foe(&self) -> Result<SimId, String> {
        self.foe.ok_or_else(|| "no foe".to_string())
    }

    pub(super) fn step(&mut self, command: Command) {
        let mut input = TickInput::default();
        input.insert(Seat(0), command);
        let tick = self.world.tick() + 1;
        crate::step(&mut self.world, tick, &input, MSEC, StepReason::Authority);
    }

    /// `ms` of `command` held.
    fn hold(&mut self, command: Command, ms: u64) {
        for _ in 0..ms / u64::from(MSEC) {
            self.step(command);
        }
    }

    fn now(&self) -> u64 {
        self.world.world.resource::<super::super::Clock>().time_ms
    }

    pub(super) fn fighter(&mut self, who: SimId) -> Result<Fighter, String> {
        let mut fighters = self.world.world.query::<(&Id, &Fighting)>();
        fighters
            .iter(&self.world.world)
            .find(|(id, _)| id.0 == who)
            .map(|(_, fighting)| fighting.0)
            .ok_or_else(|| format!("no fighter {}", who.0))
    }

    fn alter(&mut self, who: SimId, change: impl FnOnce(&mut Fighter)) {
        let mut fighters = self.world.world.query::<(&Id, &mut Fighting)>();
        for (id, mut fighting) in fighters.iter_mut(&mut self.world.world) {
            if id.0 == who {
                change(&mut fighting.0);
                return;
            }
        }
    }

    pub(super) fn body(&mut self, who: SimId) -> Result<crate::motion::MotionState, String> {
        let mut bodies = self.world.world.query::<(&Id, &Player)>();
        bodies
            .iter(&self.world.world)
            .find(|(id, _)| id.0 == who)
            .map(|(_, body)| body.0)
            .ok_or_else(|| format!("no body {}", who.0))
    }

    /// Keeps `who`'s pool from regenerating until it is let go: the probes
    /// measure only what powers take and give.
    pub(super) fn no_regeneration(&mut self, who: SimId) {
        self.alter(who, |fighter| fighter.force.regen_at = u64::MAX);
    }

    /// The power button pressed once with `row` chosen, then released.
    fn press(&mut self, row: u16) {
        let press = Command {
            force: row,
            buttons: buttons::FORCE_POWER,
            ..Command::default()
        };
        self.step(press);
        self.step(press.idle());
    }
}

/// A Jedi of level 6 with every ability at 10, so its pool is its sheet's
/// Force points; `pool` of them, knowing `powers`; it cannot die.
pub(super) fn jedi(pool: u16, powers: &[u16]) -> Sheet {
    let mut sheet = Sheet::dev_jedi();
    sheet.abilities = [10; 6];
    sheet.max_fp = pool;
    sheet.powers = powers
        .iter()
        .fold(Rows::default(), |rows, row| rows.with(*row));
    sheet.flags |= flags::IMMORTAL;
    sheet
}

/// A neutral creature of `pool` Force points who knows no power and holds
/// no weapon (it neither fights nor casts), with Reflex `reflex` before
/// abilities and Force resistance `resist` from its items.
pub(super) fn target(pool: u16, reflex: i8, resist: u8) -> Sheet {
    let mut sheet = Sheet::dev_soldier();
    sheet.faction = factions::NEUTRAL;
    sheet.abilities = [10; 6];
    sheet.weapons = [None; 2];
    sheet.items = Default::default();
    sheet.max_fp = pool;
    sheet.max_hp = 100;
    sheet.saves[1] = reflex;
    sheet.gear.force_resist = resist;
    sheet.flags |= flags::IMMORTAL;
    sheet
}

/// What a full held Force Jump at `rank` costs a Jedi with `pool` Force
/// points (hundredths), with the highest it rose (units). The jump key is
/// held for 2.5 s, then let go until the Jedi lands.
fn jump_cost(rank: u8, pool: u16) -> Result<(i32, f32), String> {
    let mut sheet = jedi(pool, &[]);
    for feat in feats::FORCE_JUMP {
        sheet.feats.remove(feat);
    }
    for feat in &feats::FORCE_JUMP[..usize::from(rank)] {
        sheet.feats.insert(*feat);
    }
    let mut ground = Ground::new(sheet, None, false)?;
    let me = ground.jedi;
    let full = ground.fighter(me)?.fp;
    let floor = ground.body(me)?.origin[2];
    let jump = Command {
        up: 127,
        ..Command::default()
    };
    let mut peak = 0.0_f32;
    for (command, ms) in [(jump, 2500), (Command::default(), 3000)] {
        for _ in 0..ms / u64::from(MSEC) {
            ground.no_regeneration(me);
            ground.step(command);
            peak = peak.fmax(ground.body(me)?.origin[2] - floor);
        }
    }
    Ok((full - ground.fighter(me)?.fp, peak))
}

/// A full Force Jump costs the same at a pool of 40 and of 200, and about
/// 7, 5 and 3 Force points at ranks 1, 2 and 3 (within 1 point).
fn flat_jump_cost() -> Result<String, String> {
    const ABOUT: [i32; 3] = [700, 500, 300];
    let mut seen = Vec::new();
    let mut ok = true;
    for (rank, about) in (1..=3).zip(ABOUT) {
        let (small, peak) = jump_cost(rank, 40)?;
        let (large, _) = jump_cost(rank, 200)?;
        ok &= small == large && (small - about).abs() <= 100;
        seen.push(format!(
            "rank {rank}: {small} hundredths at 40 FP, {large} at 200 FP, {peak:.0} units up"
        ));
    }
    check(ok, seen.join("; "))
}

/// Cure pressed while the Jedi's hand is out does nothing. With the hand
/// free it costs its points, heals, and holds the hand out for the cast.
fn heal_needs_a_hand() -> Result<String, String> {
    let mut ground = Ground::new(jedi(100, &[FORCE_POWER_CURE]), None, false)?;
    let me = ground.jedi;
    let half = i32::from(Sheet::dev_jedi().max_hp) * 50;
    let busy = ground.now() + 10_000;
    ground.alter(me, |fighter| {
        fighter.hp = half;
        fighter.force.hand = Some((Gesture::Pull, busy));
    });
    let before = ground.fighter(me)?;
    ground.no_regeneration(me);
    ground.press(FORCE_POWER_CURE);
    let refused = ground.fighter(me)?;
    ground.alter(me, |fighter| fighter.force.hand = None);
    ground.no_regeneration(me);
    let pressed_at = ground.now();
    ground.press(FORCE_POWER_CURE);
    let healed = ground.fighter(me)?;
    let hand = healed.force.hand;
    let shown = hand.is_some_and(|(gesture, until)| {
        gesture == Gesture::Push && until > pressed_at + ja::TRICK_HAND_MS / 2
    });
    check(
        refused.hp == before.hp
            && refused.fp == before.fp
            && healed.hp > before.hp
            && before.fp - healed.fp == cost_of(FORCE_POWER_CURE)
            && shown,
        format!(
            "hand out: hp {} to {}, fp {} to {}; hand free: hp {}, fp {}, hand {hand:?}",
            before.hp, refused.hp, before.fp, refused.fp, healed.hp, healed.fp
        ),
    )
}

/// A Jedi who knows Force Push, Force Whirlwind and Force Wave pays what
/// Force Push costs for Force Pull.
fn pull_costs_push() -> Result<String, String> {
    let powers = [
        FORCE_POWER_FORCE_PUSH,
        FORCE_POWER_FORCE_WHIRLWIND,
        FORCE_POWER_FORCE_WAVE,
    ];
    let mut ground = Ground::new(jedi(100, &powers), Some(target(0, 0, 0)), false)?;
    let me = ground.jedi;
    ground.no_regeneration(me);
    let before = ground.fighter(me)?.fp;
    ground.press(PULL);
    let paid = before - ground.fighter(me)?.fp;
    let push = cost_of(FORCE_POWER_FORCE_PUSH);
    check(
        paid == push,
        format!("Force Pull cost {paid} hundredths; Force Push costs {push}"),
    )
}

/// A creature under Resist Force with an empty pool, hit by `row` (the
/// power button for a throw, its own button held for Shock): what it
/// gained (hundredths) and what it should have gained.
fn absorbed(row: u16) -> Result<(i32, i32), String> {
    let mut ground = Ground::new(jedi(100, &[row]), Some(target(100, 0, 0)), false)?;
    let (me, foe) = (ground.jedi, ground.foe()?);
    let until = ground.now() + 60_000;
    ground.alter(foe, |fighter| {
        fighter.fp = 0;
        fighter.force.absorb_until = until;
        fighter.force.absorb_level = 1;
    });
    let cost = cost_of(row);
    let want = if row == FORCE_POWER_SHOCK {
        // One strike, in the first run the cast paid for.
        let tick = i32::try_from(ja::TICK_MS).unwrap_or(0);
        let run = i32::try_from(ja::CHANNEL_MS).unwrap_or(1);
        cost * tick / run * ja::ABSORB_TICK / 100
    } else {
        cost * ja::ABSORB_THROW / 100
    };
    if row == FORCE_POWER_SHOCK {
        let shock = Command {
            buttons: buttons::FORCE_LIGHTNING,
            ..Command::default()
        };
        for command in [shock, shock, Command::default()] {
            ground.no_regeneration(me);
            ground.no_regeneration(foe);
            ground.step(command);
        }
    } else {
        ground.no_regeneration(foe);
        ground.press(row);
    }
    Ok((ground.fighter(foe)?.fp, want))
}

/// Absorbing a power gives half of what it cost: a Force Push, and one
/// strike of Shock.
fn absorb_gains_half_the_cost() -> Result<String, String> {
    let rows = [
        (FORCE_POWER_FORCE_PUSH, "Force Push"),
        (FORCE_POWER_SHOCK, "Shock"),
    ];
    let mut seen = Vec::new();
    let mut ok = true;
    for (row, name) in rows {
        let (gained, want) = absorbed(row)?;
        ok &= gained == want;
        seen.push(format!(
            "{name}: gained {gained} hundredths, {want} expected"
        ));
    }
    check(ok, seen.join("; "))
}

/// Force Wave at the creature `foe`: its horizontal speed (units/s) after
/// the throw, and whether it lies knocked down.
fn waved(foe: Sheet) -> Result<(f32, bool), String> {
    let mut ground = Ground::new(jedi(100, &[FORCE_POWER_FORCE_WAVE]), Some(foe), false)?;
    let them = ground.foe()?;
    let press = Command {
        force: FORCE_POWER_FORCE_WAVE,
        buttons: buttons::FORCE_POWER,
        ..Command::default()
    };
    ground.step(press);
    let velocity = ground.body(them)?.velocity;
    let floored = ground.fighter(them)?.saber.floored();
    let [x, y, _] = velocity;
    Ok(((x * x + y * y).sqrt(), floored))
}

/// Force Wave throws and knocks down a creature that fails its save. One
/// that resists the Force is not thrown and stays up. One that makes its
/// Reflex save is thrown more slowly and stays up.
fn throw_allows_a_save() -> Result<String, String> {
    let (full, down) = waved(target(0, -100, 0))?;
    let (resisted, resisted_down) = waved(target(0, -100, 200))?;
    let (saved, saved_down) = waved(target(0, 100, 0))?;
    check(
        down && full > 0.0
            && resisted < 1.0
            && !resisted_down
            && saved > 0.0
            && saved < full
            && !saved_down,
        format!(
            "failed: {full:.0} units/s, down {down}; resisted: {resisted:.0}, down \
             {resisted_down}; saved: {saved:.0}, down {saved_down}"
        ),
    )
}

/// How the creature is kept down before the second Force Wave.
#[derive(Clone, Copy, Debug)]
enum Down {
    /// A first Force Wave: its script knocks the creature down.
    Waved,
    /// Held by Force Whirlwind's own delivery (no script).
    Whirlwind,
    /// Stunned by a lasting effect of Force Whirlwind's script.
    WhirlwindEffect,
}

/// The creature kept down by `down`, then Force Wave cast at it: the
/// damage it took (hundredths) and what the Jedi paid for that Force Wave.
fn waved_while_down(down: Down) -> Result<(i32, i32), String> {
    let mut ground = Ground::new(
        jedi(200, &[FORCE_POWER_FORCE_WAVE]),
        Some(target(0, -100, 0)),
        true,
    )?;
    let (me, foe) = (ground.jedi, ground.foe()?);
    let now = ground.now();
    match down {
        Down::Waved => {
            ground.press(FORCE_POWER_FORCE_WAVE);
            ground.hold(Command::default(), BETWEEN_WAVES_MS);
        }
        Down::Whirlwind => ground.alter(foe, |fighter| {
            fighter.force.stunned_until = now + 3000;
            fighter.force.hold = Hold::Whirlwind;
        }),
        Down::WhirlwindEffect => ground.alter(foe, |fighter| {
            let held = Lasting {
                modifies: Modifies::State,
                amount: 0,
                of: effects::state::WHIRLWIND,
                until: now + 3000,
                spell: FORCE_POWER_FORCE_WHIRLWIND,
                by: me.0,
                id: 1,
                at: now,
                third: 0,
                subtype: Default::default(),
            };
            effects::add(fighter, held, now);
            effects::settle(fighter, now);
        }),
    }
    ground.no_regeneration(me);
    let (hp, fp) = (ground.fighter(foe)?.hp, ground.fighter(me)?.fp);
    ground.press(FORCE_POWER_FORCE_WAVE);
    ground.hold(Command::default(), 200);
    Ok((hp - ground.fighter(foe)?.hp, fp - ground.fighter(me)?.fp))
}

/// A creature still down from a throw takes no damage from Force Wave, and
/// the Jedi pays for it.
fn no_second_throw(down: Down) -> Result<String, String> {
    let (damage, paid) = waved_while_down(down)?;
    let cost = cost_of(FORCE_POWER_FORCE_WAVE);
    check(
        damage == 0 && paid == cost,
        format!("{down:?}: the creature took {damage} hundredths, the Jedi paid {paid} of {cost}"),
    )
}

/// The script's first Force Wave hurts a creature that is up (the probe's
/// impact script runs at all).
fn first_wave_hurts() -> Result<String, String> {
    let mut ground = Ground::new(
        jedi(200, &[FORCE_POWER_FORCE_WAVE]),
        Some(target(0, -100, 0)),
        true,
    )?;
    let foe = ground.foe()?;
    let hp = ground.fighter(foe)?.hp;
    ground.press(FORCE_POWER_FORCE_WAVE);
    ground.hold(Command::default(), 200);
    let after = ground.fighter(foe)?;
    check(
        after.hp == hp - WAVE_DAMAGE * 100 && after.saber.floored(),
        format!(
            "hp {hp} to {}, knocked down {}",
            after.hp,
            after.saber.floored()
        ),
    )
}

/// Force Wave's script asks its own `ResistForce` and `ReflexSave` of a
/// creature the throw already rolled for, and gets the throw's answers: it
/// did not resist, and its save stands as the throw rolled it, against a DC
/// (`SCRIPT_DC`) that a roll of its own could never make. A creature of
/// Reflex -100 fails, one of 100 saves.
fn script_shares_the_rolls() -> Result<String, String> {
    let mut seen = Vec::new();
    let mut ok = true;
    for (reflex, want) in [(-100, "0"), (100, "1")] {
        let mut ground = Ground::new(
            jedi(200, &[FORCE_POWER_FORCE_WAVE]),
            Some(target(0, reflex, 0)),
            true,
        )?;
        ground.press(FORCE_POWER_FORCE_WAVE);
        ground.hold(Command::default(), 200);
        let tokens = ground.world.snapshot().talk.tokens;
        let token = |n: i32| tokens.get(&n).cloned().unwrap_or_else(|| "-".into());
        let (resisted, saved) = (token(RESIST_TOKEN), token(SAVE_TOKEN));
        ok &= resisted == "0" && saved == want;
        seen.push(format!(
            "Reflex {reflex}: ResistForce {resisted}, ReflexSave {saved} (the throw's {want})"
        ));
    }
    check(ok, seen.join("; "))
}

pub fn probes() -> Checks {
    let downs = [
        ("no_second_wave_while_knocked_down", Down::Waved),
        ("no_second_wave_while_whirled", Down::Whirlwind),
        ("no_second_wave_while_stunned", Down::WhirlwindEffect),
    ];
    let mut checks: Checks = vec![
        ("flat_jump_cost", flat_jump_cost()),
        ("heal_needs_a_hand", heal_needs_a_hand()),
        ("pull_costs_push", pull_costs_push()),
        ("absorb_gains_half_the_cost", absorb_gains_half_the_cost()),
        ("throw_allows_a_save", throw_allows_a_save()),
        ("first_wave_hurts", first_wave_hurts()),
        ("script_shares_the_rolls", script_shares_the_rolls()),
        (
            "hostile_placeable_takes_powers_and_throw",
            hostile_placeable_takes_powers_and_throw(),
        ),
        ("object_faction_round_trips", object_faction_round_trips()),
        (
            "aimed_power_follows_crosshair",
            aimed_power_follows_crosshair(),
        ),
    ];
    checks.extend(downs.map(|(name, down)| (name, no_second_throw(down))));
    checks
}

/// Proving ground with a hostile-appearance `Plot` placeable (`tag = "husk"`)
/// directly ahead of the Jedi at `FOE_AT`, and a calm placeable (`tag = "calm"`)
/// off to the side, plus `OnSpellCastAt` and faction-switch probe scripts.
fn husk_ground(powers: &[u16], extra_cost: i32) -> Result<Ground, String> {
    let ground = crate::determinism::proving_ground();
    let mut data = (**ground.module().ok_or("the ground has no module")?).clone();
    data.repute = Repute::at_war([factions::PLAYER, factions::HOSTILE_1]);
    let all_rows = [
        FORCE_POWER_KILL,
        FORCE_POWER_DROID_DESTROY,
        FORCE_POWER_DRAIN_LIFE,
        FORCE_POWER_FORCE_BREACH,
        FORCE_POWER_LIGHTNING,
        FORCE_POWER_LIGHT_SABER_THROW,
    ];
    let size = usize::from(*all_rows.iter().max().unwrap_or(&0)) + 1;
    data.force_costs = vec![0; size];
    for row in all_rows {
        data.force_costs[usize::from(row)] = u16::try_from(extra_cost).unwrap_or(10);
    }
    let placeable = |tag: &str, at: (f32, f32), hook: &str| ObjectData {
        toughness: Toughness {
            plot: true,
            hostile: true,
            ..Toughness::default()
        },
        faction: factions::NEUTRAL,
        scripts: vec![("OnSpellCastAt".into(), hook.into())],
        ..ObjectData::bare(
            ObjectKind::Placeable,
            tag,
            crate::determinism::ground_point(at.0, at.1, 0.0),
        )
    };
    const HUSK_AT: (f32, f32) = (-3.5, 0.0);
    data.placements.push(Placement::Own(placeable(
        "husk",
        HUSK_AT,
        "probe_cast_husk",
    )));
    data.placements.push(Placement::Own(placeable(
        "calm",
        (-4.5, 2.5),
        "probe_cast_calm",
    )));
    let catalog = Catalog::parse(CATALOG).map_err(|e| format!("{e:?}"))?;
    let cast_token = |n: i32| {
        script(
            &catalog,
            &[call(
                "SetCustomToken",
                [
                    Expr::Int(n),
                    call("IntToString", [call("GetLastSpell", [])]),
                ],
            )],
        )
    };
    let set_husk_faction = |faction: u8| {
        script(
            &catalog,
            &[call(
                "ChangeToStandardFaction",
                [
                    call(
                        "GetObjectByTag",
                        [Expr::String("husk".into()), Expr::Int(0)],
                    ),
                    Expr::Int(i32::from(faction)),
                ],
            )],
        )
    };
    let talents = Talents {
        spells: vec![Talent::default(); size],
        ..Talents::default()
    };
    let library = crate::probe::library_with(
        CATALOG,
        [
            ("probe_cast_husk", cast_token(10)?),
            ("probe_cast_calm", cast_token(11)?),
            ("probe_husk_hostile", set_husk_faction(factions::HOSTILE_1)?),
            ("probe_husk_neutral", set_husk_faction(factions::NEUTRAL)?),
        ],
        talents,
    );
    let level = ground.with_module(data).with_scripts(library);
    let mut world = SimWorld::new(
        WorldConfig {
            sheet: jedi(200, powers),
            ..WorldConfig::one_seat()
        },
        level,
    )
    .map_err(|e| e.to_string())?;
    let start = world.snapshot();
    let jedi_id = start.body(Seat(0)).ok_or("no player")?.id;
    let mut bodies = world.world.query::<(&Id, &mut Player)>();
    for (id, mut body) in bodies.iter_mut(&mut world.world) {
        if id.0 == jedi_id {
            let at = origin(JEDI_AT);
            body.0.origin[0] = at[0];
            body.0.origin[1] = at[1];
            body.0.view = [0.0, 0.0, 0.0];
        }
    }
    let mut ground = Ground {
        world,
        jedi: jedi_id,
        foe: None,
    };
    ground.step(Command::default());
    Ok(ground)
}

fn run_script(ground: &mut Ground, name: &str) {
    let mut state = ground.world.script_state().clone();
    state.pending.push_back(crate::script::Pending::new(
        name,
        script_ncs::vm::ObjectId(ground.jedi.0),
    ));
    ground.world.set_script_state(state);
    ground.step(Command::default());
}

fn aim_angles(ground: &mut Ground, target: (f32, f32)) -> Result<[i16; 3], String> {
    let body = ground.body(ground.jedi)?;
    let eyes = crate::math::scale(
        crate::math::add(body.origin, [0.0, 0.0, body.eye_height]),
        collision::UNIT,
    );
    let [x, y, z] = crate::determinism::ground_point(target.0, target.1, 0.0);
    let middle = z + crate::target::PLACEABLE_HEIGHT * 0.65 - eyes[2];
    let (dx, dy) = (x - eyes[0], y - eyes[1]);
    let yaw = crate::math::atan2_deg(dy, dx);
    let pitch = -crate::math::atan2_deg(middle, (dx * dx + dy * dy).sqrt());
    let wanted = [pitch, yaw, 0.0].map(crate::math::degrees_to_short);
    Ok(std::array::from_fn(|axis| {
        wanted[axis].wrapping_sub(body.view_offset[axis])
    }))
}

/// Hostile `Plot` placeables (K1's Star Forge stasis tanks) receive offensive
/// Force powers (Kill, Destroy Droid, Drain Life, Force Breach, Lightning) and
/// Lightsaber Throw via `OnSpellCastAt`, while neutral placeables are skipped
/// and once turned neutral they stop reacting.
fn hostile_placeable_takes_powers_and_throw() -> Result<String, String> {
    let powers = [
        FORCE_POWER_KILL,
        FORCE_POWER_DROID_DESTROY,
        FORCE_POWER_DRAIN_LIFE,
        FORCE_POWER_FORCE_BREACH,
        FORCE_POWER_LIGHTNING,
        FORCE_POWER_LIGHT_SABER_THROW,
    ];
    let mut ground = husk_ground(&powers, 5)?;
    run_script(&mut ground, "probe_husk_hostile");
    let jedi = ground.jedi;
    let husk_angles = aim_angles(&mut ground, (-3.5, 0.0))?;
    let calm_angles = aim_angles(&mut ground, (-4.5, 2.5))?;
    let mut seen = Vec::new();
    // Aim toward `husk` first (`powers::force` runs before `move_actors` sets `view`).
    let aim_husk = Command {
        angles: husk_angles,
        ..Command::default()
    };
    ground.step(aim_husk);
    for row in powers {
        // Space casts past `damaged_every_ms` (6 s) so `OnSpellCastAt` runs for each.
        ground.hold(aim_husk, 6100);
        ground.alter(jedi, |fighter| {
            fighter.fp = 20000;
            fighter.force.grip_ready = 0;
            fighter.force.lightning_ready = 0;
            fighter.force.drain_ready = 0;
            fighter.force.hand = None;
            fighter.force.channel = None;
            fighter.saber.on = true;
            fighter.saber.thrown = None;
        });
        let cast_cmd = Command {
            angles: husk_angles,
            force: row,
            buttons: buttons::FORCE_POWER,
            ..Command::default()
        };
        if row == FORCE_POWER_LIGHT_SABER_THROW {
            ground.hold(cast_cmd, 500);
        } else {
            ground.step(cast_cmd);
            ground.step(aim_husk);
        }
        let got = ground
            .world
            .snapshot()
            .talk
            .tokens
            .get(&10)
            .map_or_else(String::new, Clone::clone);
        seen.push((row, got));
    }
    // Aim at the calm neutral placeable: Destroy Droid must ignore it.
    let aim_calm = Command {
        angles: calm_angles,
        ..Command::default()
    };
    ground.hold(aim_calm, 6100);
    ground.alter(jedi, |fighter| {
        fighter.force.hand = None;
        fighter.force.channel = None;
    });
    let calm_cmd = Command {
        angles: calm_angles,
        force: FORCE_POWER_DROID_DESTROY,
        buttons: buttons::FORCE_POWER,
        ..Command::default()
    };
    ground.step(calm_cmd);
    ground.step(aim_calm);
    let calm_token = ground.world.snapshot().talk.tokens.get(&11).cloned();
    // Look back at the husk, turn it neutral, and verify powers no longer reach it.
    ground.hold(aim_husk, 6100);
    run_script(&mut ground, "probe_husk_neutral");
    ground.alter(jedi, |fighter| {
        fighter.force.grip_ready = 0;
        fighter.force.hand = None;
        fighter.force.channel = None;
    });
    let neutral_cmd = Command {
        angles: husk_angles,
        force: FORCE_POWER_DROID_DESTROY,
        buttons: buttons::FORCE_POWER,
        ..Command::default()
    };
    ground.step(neutral_cmd);
    ground.step(aim_husk);
    let after_neutral = ground
        .world
        .snapshot()
        .talk
        .tokens
        .get(&10)
        .map_or_else(String::new, Clone::clone);
    let all_hit = seen.iter().all(|(row, got)| *got == row.to_string());
    // Note token 10 still holds the last pre-neutral value (49), not 13 from Destroy Droid.
    check(
        all_hit
            && calm_token.is_none()
            && after_neutral == FORCE_POWER_LIGHT_SABER_THROW.to_string(),
        format!("spells {seen:?}, calm {calm_token:?}, after neutral {after_neutral:?}"),
    )
}

/// Script-changed `ObjectState::faction` survives snapshot encode/decode and
/// drives `target::hostile_placeable` and `target::choices`.
fn object_faction_round_trips() -> Result<String, String> {
    let mut ground = husk_ground(&[], 5)?;
    run_script(&mut ground, "probe_husk_hostile");
    let snap = ground.world.snapshot();
    let bytes = snap.encode();
    let decoded = Snapshot::decode(&bytes).map_err(|e| format!("decode: {e:?}"))?;
    let level = ground.world.level();
    let module = level.module().ok_or("no module")?;
    let standing = Some(decoded.standings(module));
    let mut husk_state = None;
    let mut calm_state = None;
    for placement in &module.placements {
        if let Placement::Own(data) = placement {
            let entity = decoded.entities.iter().find(|e| {
                matches!(e.kind, Kind::Object(ObjectKind::Placeable, _))
                    && (e.position[0] - data.position[0]).abs() < 0.01
                    && (e.position[1] - data.position[1]).abs() < 0.01
            });
            if data.tag == "husk" {
                husk_state = entity.and_then(|e| {
                    let st = e.object?;
                    Some((
                        st.faction,
                        crate::target::hostile_placeable(data, &st, standing),
                        crate::target::choices(
                            ObjectKind::Placeable,
                            data,
                            st,
                            true,
                            false,
                            None,
                            None,
                        ),
                    ))
                });
            } else if data.tag == "calm" {
                calm_state = entity.and_then(|e| {
                    let st = e.object?;
                    Some((
                        st.faction,
                        crate::target::hostile_placeable(data, &st, standing),
                    ))
                });
            }
        }
    }
    check(
        husk_state == Some((Some(factions::HOSTILE_1), true, Vec::new()))
            && calm_state == Some((None, false)),
        format!("husk {husk_state:?}, calm {calm_state:?}"),
    )
}

/// An aimed single-target Force power (`Force Kill` / `Grip`) traces along the
/// player's third-person crosshair line (`mind::crosshair`) so an enemy centred
/// under an offset crosshair is hit even when the eye ray passes beside them.
fn aimed_power_follows_crosshair() -> Result<String, String> {
    let run = |aim: Option<()>| -> Result<bool, String> {
        let mut ground = Ground::with(
            jedi(200, &[FORCE_POWER_KILL]),
            Some(target(0, 0, 0)),
            &[(FORCE_POWER_KILL, 10)],
            None,
        )?;
        let foe = ground.foe()?;
        // Shift the foe 0.65 m (+25.6 JA units) to the Jedi's left (+Y), well
        // outside the zero-width eye ray along +X (`HALF_WIDTH = 15 units`).
        let mut bodies = ground.world.world.query::<(&Id, &mut Player)>();
        let mut jedi_ps = None;
        let mut foe_chest = None;
        for (id, mut body) in bodies.iter_mut(&mut ground.world.world) {
            if id.0 == foe {
                let at = origin((FOE_AT.0, FOE_AT.1 + 0.65));
                body.0.origin[0] = at[0];
                body.0.origin[1] = at[1];
                foe_chest = Some(crate::combat::mind::chest(&body.0));
            } else if id.0 == ground.jedi {
                jedi_ps = Some(body.0);
            }
        }
        let aim = match aim {
            Some(()) => {
                crate::combat::mind::aim_for(&jedi_ps.ok_or("no jedi")?, foe_chest.ok_or("no foe")?)
            }
            None => [0, 0, 0],
        };
        let cmd = Command {
            buttons: buttons::FORCE_POWER,
            force: FORCE_POWER_KILL,
            aim,
            ..Command::default()
        };
        ground.hold(cmd, 64);
        Ok(ground.fighter(foe)?.force.gripped_by == Some(ground.jedi))
    };
    let missed_without_offset = !run(None)?;
    let hit_with_crosshair = run(Some(()))?;
    check(
        missed_without_offset && hit_with_crosshair,
        format!(
            "without offset missed={missed_without_offset}, with crosshair hit={hit_with_crosshair}"
        ),
    )
}
