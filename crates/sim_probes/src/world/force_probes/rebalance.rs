//! The probes of the Force rebalance's powers (`kjk sim probes --only "tsl
//! force"`), in the placeholder arena with a module and scripts, no
//! install. A Jedi faces one hostile foe standing straight ahead:
//! - rank 2 and 3 lightning and drain powers (Force Storm, Death Field)
//!   whose script runs stay channeled while held, strike at once (retrying
//!   every 50 ms if no target is yet caught) and then every
//!   `force.channel.impact_every_ms` (2 s), paying their listed cost once
//!   for the first 0.5 s and the same amount again over each 2 s they
//!   continue, ending when FP runs out; a 1-tick tap still lands its first
//!   strike, rank 1 (Shock) stays a single 0.5 s use, and with no script
//!   the power stays held and is charged again each second (QUIRKS.md
//!   Q-0750);
//! - a scripted lightning or drain strike deals its damage, its healing
//!   and the Force points it drains in 8 equal parts, one every
//!   `force.channel.stream_every_ms` (250 ms), adding up to what the same
//!   effect deals whole from another power;
//! - a scripted Force Kill is charged its listed cost once, when the grip
//!   takes hold, and nothing while its script's deferred damage waits
//!   (Q-0751);
//! - each power reaches a foe 1 metre inside its range and misses a foe 1
//!   metre beyond it: 15 metres for Force Push, Force Wave, Force Lightning
//!   and Stun, 10 metres for Force Whirlwind, Force Storm, Death Field and
//!   Force Kill;
//! - a weapon hit under Knight Speed deals 1.5 times the damage of the same
//!   hit without it, and under Master Speed twice (Q-0752);
//! - Force Enlightenment beside Master Speed adds no more damage or running
//!   speed than Master Speed alone (Q-0870);
//! - a hit on a Jedi whose Force Armor script runs deals full damage and
//!   takes no Force points, and Jedi Academy's damage prevention still
//!   applies where no script runs (Q-0753).

use fmt_odyssey::ncs::{Const, Ncs, Op, Pair};
use script_ncs::probes::Asm;
use script_ncs::vm::ObjectId;

use super::super::{Clock, Fighting, Hit, Hits, Id, Player, SimWorld};
use crate::combat::force::{Power, ja};
use crate::combat::sheet::{Rows, factions, flags};
use crate::combat::spells::{
    FORCE_POWER_DEATH_FIELD, FORCE_POWER_DRAIN_FORCE, FORCE_POWER_DRAIN_LIFE,
    FORCE_POWER_FORCE_ARMOR, FORCE_POWER_FORCE_ENLIGHTENMENT, FORCE_POWER_FORCE_PUSH,
    FORCE_POWER_FORCE_STORM, FORCE_POWER_FORCE_WAVE, FORCE_POWER_FORCE_WHIRLWIND, FORCE_POWER_KILL,
    FORCE_POWER_LIGHTNING, FORCE_POWER_SHOCK, FORCE_POWER_SPEED_MASTERY, FORCE_POWER_STUN,
};
use crate::combat::{Fighter, Sheet};
use crate::input::{Command, Seat, TickInput, buttons};
use crate::module::{ObjectData, ObjectKind, Placement, Repute, Spot};
use crate::probe::{Checks, check};
use crate::script::effects::{Applied, Effect};
use crate::script::{Talent, Talents};
use crate::snapshot::SimId;
use crate::{Level, StepReason, WorldConfig};

const MSEC: u32 = 10;

/// Every power here costs this (whole FP).
const COST: i32 = 10;

/// The Jedi's pool (whole FP).
const POOL: u16 = 200;

/// Where the Jedi arrives in the arena (metres), facing +X with room ahead.
const ENTRY: [f32; 3] = [-17.0, -12.0, 0.0];

/// How long the scripted grip's deferred code waits (seconds).
const GRIP_DEFERS_S: f32 = 3.0;

const CATALOG: &str = r#"
// 0
void SetCustomToken(int nCustomTokenNumber, string sTokenValue);
// 1
string IntToString(int nInteger);
// 2
object GetFirstObjectInShape();
// 3
int GetIsObjectValid(object oObject);
// 4
void SetLocalNumber(object oObject, int nIdx, int nValue);
// 5
int GetLocalNumber(object oObject, int nIdx);
// 6
void DelayCommand(float fSeconds, action aActionToDelay);
"#;

/// The custom tokens the impact script sets: how many times it ran, and
/// whether its first one caught was a creature (1) or none (0).
const RUNS: i32 = 1;
const CAUGHT: i32 = 2;

fn call(routine: u16, args: u8) -> Op {
    Op::Action { routine, args }
}

fn int(value: i32) -> Op {
    Op::Const(Const::Int(value))
}

/// Custom token `n` set to the int the ops in `value` leave.
fn token(asm: &mut Asm, n: i32, value: &[Op]) {
    for op in value {
        asm.op(op.clone());
    }
    asm.op(call(1, 1)).op(int(n)).op(call(0, 2));
}

/// The impact script: counts its runs in the caster's local number 1 (token
/// `RUNS`) and tells whether it caught anyone (token `CAUGHT`). With
/// `defers`, it also leaves code to run `GRIP_DEFERS_S` later, as KOTOR's
/// grip scripts defer their damage.
fn impact(defers: bool) -> Ncs {
    let me = Op::Const(Const::Object(0));
    let mut asm = Asm::default();
    asm.op(int(RUNS))
        .op(me.clone())
        .op(call(5, 2))
        .op(int(1))
        .op(Op::Add(Pair::IntInt))
        .op(int(RUNS))
        .op(me.clone())
        .op(call(4, 3));
    token(&mut asm, RUNS, &[int(RUNS), me, call(5, 2)]);
    token(&mut asm, CAUGHT, &[call(2, 0), call(3, 1)]);
    if defers {
        asm.op(Op::StoreState { bp: 0, sp: 0 }).to(Op::Jmp, "delay");
        token(&mut asm, 3, &[int(1)]);
        asm.op(Op::Retn)
            .label("delay")
            .op(Op::Const(Const::Float(GRIP_DEFERS_S)))
            .op(call(6, 2));
    }
    asm.op(Op::Retn);
    asm.build()
}

/// The Jedi, its foe and the world they stand in.
struct Run {
    world: SimWorld,
    jedi: SimId,
    foe: SimId,
}

impl Run {
    /// The arena with the Jedi knowing only `row` (its impact script
    /// running when `scripted`) and a hostile soldier `ahead_m` metres
    /// straight ahead of it.
    fn new(row: u16, scripted: bool, ahead_m: f32) -> Result<Run, String> {
        let ground = crate::determinism::proving_ground();
        let mut data = (**ground.module().ok_or("the ground has no module")?).clone();
        data.entry = Spot {
            position: ENTRY,
            yaw: 0.0,
        };
        data.repute = Repute::at_war([factions::PLAYER, factions::HOSTILE_1]);
        let size = usize::from(FORCE_POWER_STUN.max(FORCE_POWER_LIGHTNING)) + 1;
        data.force_costs = vec![COST as u16; size];
        let foe = Sheet {
            faction: factions::HOSTILE_1,
            max_fp: 100,
            max_hp: 1000,
            ..Sheet::dev_soldier()
        };
        let [x, y, z] = ENTRY;
        data.placements = vec![Placement::Own(ObjectData {
            sheet: Some(foe),
            template: "foe".into(),
            ..ObjectData::bare(ObjectKind::Creature, "foe", [x + 3.0, y + 3.0, z])
        })];
        let mut impacts = vec![String::new(); size];
        let mut scripts = Vec::new();
        if scripted {
            impacts[usize::from(row)] = "probe_impact".into();
            scripts.push(("probe_impact", impact(row == FORCE_POWER_KILL)));
        }
        let talents = Talents {
            spells: vec![Talent::default(); size],
            impacts,
            ..Talents::default()
        };
        let library = crate::probe::library_with(CATALOG, scripts, talents);
        let level = Level::arena().with_module(data).with_scripts(library);
        let mut jedi = Sheet::dev_jedi();
        jedi.powers = Rows::default().with(row);
        jedi.max_fp = POOL;
        jedi.flags |= flags::IMMORTAL;
        let config = WorldConfig {
            sheet: jedi,
            ..WorldConfig::one_seat()
        };
        let mut world = SimWorld::new(config, level).map_err(|e| e.to_string())?;
        let start = world.snapshot();
        let jedi = start.body(Seat(0)).ok_or("no Jedi")?.id;
        let foe = start
            .entities
            .iter()
            .find(|entity| {
                matches!(
                    entity.kind,
                    crate::snapshot::Kind::Object(ObjectKind::Creature, _)
                )
            })
            .ok_or("no foe")?
            .id;
        let mut run = Run { world, jedi, foe };
        run.alter(jedi, |f| f.fp = i32::from(POOL) * 100);
        run.alter(foe, |f| {
            f.fp = 100 * 100;
            f.hp = 1000 * 100;
        });
        run.stand_ahead(ahead_m);
        Ok(run)
    }

    /// The foe moved to `ahead_m` metres straight ahead of the Jedi's eye
    /// line, on the same floor.
    fn stand_ahead(&mut self, ahead_m: f32) {
        let (jedi, foe) = (self.jedi, self.foe);
        let mut bodies = self.world.world.query::<(&Id, &mut Player)>();
        let Some(me) = bodies
            .iter(&self.world.world)
            .find(|(id, _)| id.0 == jedi)
            .map(|(_, player)| player.0)
        else {
            return;
        };
        let forward = crate::math::angle_vectors([0.0, me.view[1], 0.0]).0;
        let away = ahead_m / collision::UNIT;
        for (id, mut player) in bodies.iter_mut(&mut self.world.world) {
            if id.0 == foe {
                player.0.origin = [
                    me.origin[0] + forward[0] * away,
                    me.origin[1] + forward[1] * away,
                    me.origin[2],
                ];
            }
        }
    }

    fn step(&mut self, command: Command) {
        let mut input = TickInput::default();
        input.insert(Seat(0), command);
        let tick = self.world.tick() + 1;
        crate::step(&mut self.world, tick, &input, MSEC, StepReason::Authority);
    }

    fn now(&self) -> u64 {
        self.world.world.resource::<Clock>().time_ms
    }

    fn fighter(&mut self, who: SimId) -> Option<Fighter> {
        let mut fighters = self.world.world.query::<(&Id, &Fighting)>();
        fighters
            .iter(&self.world.world)
            .find(|(id, _)| id.0 == who)
            .map(|(_, fighting)| fighting.0)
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

    /// Custom token `n` as a number, 0 while unset.
    fn token(&mut self, n: i32) -> i32 {
        self.world
            .snapshot()
            .talk
            .tokens
            .get(&n)
            .and_then(|text| text.parse().ok())
            .unwrap_or(0)
    }

    /// `command` given for `ms`, then `rest_ms` with the keys up: the Force
    /// points the Jedi was charged (hundredths; regeneration not counted),
    /// and whether a channel still ran after `ms`.
    fn hold(&mut self, command: Command, ms: u64, rest_ms: u64) -> (i32, bool) {
        let jedi = self.jedi;
        let mut charged = 0;
        let mut last = self.fighter(jedi).map_or(0, |f| f.fp);
        let mut running = false;
        let mut watch = |run: &mut Run, command: Command| {
            run.step(command);
            let fighter = run.fighter(jedi);
            let fp = fighter.map_or(0, |f| f.fp);
            charged += (last - fp).max(0);
            last = fp;
            fighter.is_some_and(|f| f.force.channel.is_some())
        };
        for _ in 0..ms / u64::from(MSEC) {
            running = watch(self, command);
        }
        for _ in 0..rest_ms / u64::from(MSEC) {
            watch(self, command.idle());
        }
        (charged, running)
    }

    /// `effect` applied by the Jedi to `target` as `spell`'s, then the
    /// changes `read` saw on the target over the next `ms`: when each came
    /// (ms after the effect took hold) and by how much.
    fn changes(
        &mut self,
        (spell, effect, target): (u16, Effect, SimId),
        read: fn(&Fighter) -> i32,
        ms: u64,
    ) -> Vec<(u64, i32)> {
        let mut state = self.world.script_state().clone();
        state.applied.push(Applied {
            target: ObjectId(target.0),
            by: ObjectId(self.jedi.0),
            effect,
            until: None,
            spell,
            id: 1,
            at: None,
            save: None,
            laid: false,
        });
        self.world.set_script_state(state);
        let start = self.now();
        let mut last = self.fighter(target).map_or(0, |f| read(&f));
        let mut seen = Vec::new();
        for _ in 0..ms / u64::from(MSEC) {
            self.step(Command::default());
            let now = self.fighter(target).map_or(0, |f| read(&f));
            if now != last {
                seen.push((self.now() - start, now - last));
                last = now;
            }
        }
        seen
    }

    /// The Jedi strikes the foe with its lightsaber, a hit that cannot
    /// miss: the damage the foe took and the Force points it lost
    /// (hundredths).
    fn struck(&mut self) -> Result<(i32, i32), String> {
        let (jedi, foe) = (self.jedi, self.foe);
        let weapon = Sheet::dev_jedi().main_weapon();
        let before = self.fighter(foe).ok_or("no foe")?;
        self.world.world.resource_mut::<Hits>().0.push(Hit {
            attacker: jedi,
            target: foe,
            source: crate::combat::damage::Source::Weapon {
                weapon,
                cadence_ms: 1000,
                share: 1000,
                area: false,
                second: None,
                sure: true,
            },
            point: None,
            direction: None,
        });
        self.step(Command::default());
        let after = self.fighter(foe).ok_or("no foe")?;
        Ok((before.hp - after.hp, before.fp - after.fp))
    }
}

/// The key that uses `row`: its own button for a held power, else the
/// power button with the row selected.
fn key(row: u16) -> Command {
    let button = match crate::combat::force::Shapes::none().of_row(row) {
        Some((Power::Lightning, _)) => buttons::FORCE_LIGHTNING,
        Some((Power::Drain, _)) => buttons::FORCE_DRAIN,
        Some((Power::Grip, _)) => buttons::FORCE_GRIP,
        _ => buttons::FORCE_POWER,
    };
    Command {
        force: row,
        buttons: button,
        ..Command::default()
    }
}

/// Channeled lightning and drain behaviour (QUIRKS.md Q-0750):
/// - 1-tick tap lands the first strike and pays once;
/// - holding Force Storm or Death Field for 3.9 s keeps the channel
///   running, strikes twice (at start and 2 s), and pays cost + 3.4/2.0
///   of cost;
/// - holding until FP runs out ends the channel cleanly;
/// - missing on tick 0 retries every 50 ms and connects as soon as a foe
///   enters range;
/// - rank 1 (Shock) stops after 0.5 s with 1 strike and 1× cost;
/// - with no script, the power stays held and pays per second.
fn single_strikes() -> Result<String, String> {
    let cost = COST * 100;
    let mut seen = Vec::new();
    let mut ok = true;
    for row in [FORCE_POWER_FORCE_STORM, FORCE_POWER_DEATH_FIELD] {
        let mut tap = Run::new(row, true, 5.0)?;
        let (tap_paid, tap_started) = tap.hold(key(row), u64::from(MSEC), 500);
        let tap_ended = tap
            .fighter(tap.jedi)
            .is_some_and(|f| f.force.channel.is_none());
        let tap_runs = tap.token(RUNS);
        let mut held = Run::new(row, true, 5.0)?;
        let (held_paid, held_running) = held.hold(key(row), 3900, 0);
        let held_runs = held.token(RUNS);
        let mut depleted = Run::new(row, true, 5.0)?;
        let jedi = depleted.jedi;
        depleted.alter(jedi, |f| f.fp = 2 * cost);
        let (depleted_paid, depleted_running) = depleted.hold(key(row), 3000, 0);
        let depleted_fp = depleted.fighter(jedi).map_or(-1, |f| f.fp);
        let depleted_runs = depleted.token(RUNS);
        let mut sweep = Run::new(row, true, 15.0)?;
        let (_, _) = sweep.hold(key(row), 200, 0);
        let before_sweep = sweep.token(RUNS);
        sweep.stand_ahead(5.0);
        let (_, sweep_running) = sweep.hold(key(row), 100, 0);
        let after_sweep = sweep.token(RUNS);
        let mut native = Run::new(row, false, 5.0)?;
        let (native_paid, native_running) = native.hold(key(row), 2000, 0);
        let want_held_paid = cost + (3400 * cost / 2000);
        ok &= tap_runs == 1
            && tap_paid == cost
            && tap_started
            && tap_ended
            && held_runs == 2
            && held_running
            && held_paid == want_held_paid
            && !depleted_running
            && depleted_fp == 0
            && depleted_paid == 2 * cost
            && depleted_runs == 2
            && before_sweep == 0
            && after_sweep == 1
            && sweep_running
            && native_running
            && native_paid > cost;
        seen.push(format!(
            "row {row}: 1-tick tap ran {tap_runs} time(s) for {tap_paid} (started {tap_started}, ended {tap_ended}); \
             3.9 s held ran {held_runs} time(s) for {held_paid} (running {held_running}); \
             2x pool ran {depleted_runs} time(s) ending at {depleted_fp} (running {depleted_running}); \
             sweep {before_sweep}->{after_sweep} (running {sweep_running}); \
             unscripted running {native_running} for {native_paid}"
        ));
    }
    let mut shock = Run::new(FORCE_POWER_SHOCK, true, 5.0)?;
    let (shock_paid, shock_running) = shock.hold(key(FORCE_POWER_SHOCK), 1000, 0);
    let shock_runs = shock.token(RUNS);
    ok &= shock_runs == 1 && shock_paid == cost && !shock_running;
    seen.push(format!(
        "row {FORCE_POWER_SHOCK}: 1 s held ran {shock_runs} time(s) for {shock_paid} (running {shock_running})"
    ));
    check(ok, format!("{} (cost {cost})", seen.join("; ")))
}

/// A lightning strike's damage, a drain's healing of the Jedi and a
/// drain's Force points, each applied as the power's and as Force Push's:
/// the power's comes in 8 parts 250 ms apart, adding up to Force Push's,
/// which comes whole.
fn streamed_strikes() -> Result<String, String> {
    /// A case's name, the power, the effect, whether it lands on the Jedi,
    /// and the number it changes.
    type Case = (&'static str, u16, Effect, bool, fn(&Fighter) -> i32);
    const EVERY_MS: u64 = rules::force::channel::STREAM_EVERY_MS;
    let parts = (rules::force::channel::IMPACT_EVERY_MS / EVERY_MS) as usize;
    let hp = |f: &Fighter| f.hp;
    let fp = |f: &Fighter| f.fp;
    let cases: [Case; 3] = [
        (
            "Force Storm's damage",
            FORCE_POWER_FORCE_STORM,
            Effect::Damage {
                amount: 43,
                kind: 0,
            },
            false,
            hp,
        ),
        (
            "Drain Life's healing",
            FORCE_POWER_DRAIN_LIFE,
            Effect::Heal(43),
            true,
            hp,
        ),
        (
            "Drain Force's drain",
            FORCE_POWER_DRAIN_FORCE,
            Effect::DamageForcePoints(43),
            false,
            fp,
        ),
    ];
    let mut seen = Vec::new();
    let mut ok = true;
    for (name, row, effect, on_jedi, read) in cases {
        let mut dealt = [Vec::new(), Vec::new()];
        for (spell, changes) in [row, FORCE_POWER_FORCE_PUSH].into_iter().zip(&mut dealt) {
            let mut run = Run::new(row, false, 5.0)?;
            let target = if on_jedi { run.jedi } else { run.foe };
            if on_jedi {
                run.alter(target, |f| f.hp = 100);
            }
            run.step(Command::default());
            *changes = run.changes((spell, effect.clone(), target), read, 2500);
        }
        // Natural regeneration moves the other way between the parts.
        let sign = dealt[1].first().map_or(0, |(_, by)| by.signum());
        let [streamed, whole] = dealt.map(|changes| {
            changes
                .into_iter()
                .filter(|(_, by)| by.signum() == sign)
                .collect::<Vec<_>>()
        });
        let total = |changes: &[(u64, i32)]| changes.iter().map(|(_, by)| by).sum::<i32>();
        let apart = streamed
            .windows(2)
            .all(|pair| pair[1].0 - pair[0].0 == EVERY_MS);
        let even = streamed
            .iter()
            .all(|(_, by)| (by * parts as i32 - total(&streamed)).abs() <= parts as i32);
        ok &= streamed.len() == parts
            && whole.len() == 1
            && total(&streamed) == total(&whole)
            && total(&whole) != 0
            && apart
            && even;
        let times: Vec<String> = streamed
            .iter()
            .map(|(at, by)| format!("{by}@{at}"))
            .collect();
        seen.push(format!(
            "{name}: {} parts ({}) for {}, whole {}",
            streamed.len(),
            times.join(" "),
            total(&streamed),
            total(&whole)
        ));
    }
    check(ok, seen.join("; "))
}

/// A scripted Force Kill held for 4 seconds while its script's deferred
/// code waits 3: charged once, and the grip lasted past its first run.
fn grip_charged_once() -> Result<String, String> {
    let cost = COST * 100;
    let mut run = Run::new(FORCE_POWER_KILL, true, 5.0)?;
    let started = run.now();
    let mut gripped_until = started;
    let jedi = run.jedi;
    let mut paid = 0;
    let mut last = run.fighter(jedi).map_or(0, |f| f.fp);
    for _ in 0..4000 / MSEC {
        run.step(key(FORCE_POWER_KILL));
        let fighter = run.fighter(jedi).ok_or("no Jedi")?;
        paid += (last - fighter.fp).max(0);
        last = fighter.fp;
        if fighter.force.channel.is_some() {
            gripped_until = run.now();
        }
    }
    let runs = run.token(RUNS);
    let held_ms = gripped_until - started;
    check(
        runs == 1 && paid == cost && held_ms > 2 * ja::CHANNEL_MS,
        format!("script ran {runs} time(s); the grip held {held_ms} ms; charged {paid} of {cost}"),
    )
}

/// Each power at 1 metre inside and 1 metre beyond its reach: whether its
/// script caught the foe.
fn ranges() -> Result<String, String> {
    const CASES: [(u16, f32); 8] = [
        (FORCE_POWER_FORCE_PUSH, 15.0),
        (FORCE_POWER_FORCE_WAVE, 15.0),
        (FORCE_POWER_LIGHTNING, 15.0),
        (FORCE_POWER_STUN, 15.0),
        (FORCE_POWER_FORCE_WHIRLWIND, 10.0),
        (FORCE_POWER_FORCE_STORM, 10.0),
        (FORCE_POWER_DEATH_FIELD, 10.0),
        (FORCE_POWER_KILL, 10.0),
    ];
    let mut seen = Vec::new();
    let mut ok = true;
    for (row, reach_m) in CASES {
        let mut caught = [false; 2];
        for (at, ahead_m) in [reach_m - 1.0, reach_m + 1.0].into_iter().enumerate() {
            let mut run = Run::new(row, true, ahead_m)?;
            run.hold(key(row), 100, 100);
            caught[at] = run.token(CAUGHT) == 1;
        }
        ok &= caught == [true, false];
        seen.push(format!(
            "row {row} reaches {reach_m} m: {} m caught {}, {} m caught {}",
            reach_m - 1.0,
            caught[0],
            reach_m + 1.0,
            caught[1]
        ));
    }
    check(ok, seen.join("; "))
}

/// The same sure weapon hit with no Speed, Knight Speed and Master Speed
/// on the attacker (Jedi Academy's speed, no script).
fn speed_damage() -> Result<String, String> {
    let mut dealt = [0; 3];
    for (level, damage) in dealt.iter_mut().enumerate() {
        let mut run = Run::new(FORCE_POWER_FORCE_PUSH, false, 2.0)?;
        let (now, jedi) = (run.now(), run.jedi);
        if level > 0 {
            run.alter(jedi, |f| {
                f.force.speed_until = now + 60_000;
                f.force.speed_level = level as u8 + 1;
            });
        }
        run.step(Command::default());
        *damage = run.struck()?.0;
    }
    let [none, knight, master] = dealt;
    check(
        none > 0 && knight == none * 3 / 2 && master == none * 2,
        format!("damage with no Speed {none}, Knight Speed {knight}, Master Speed {master}"),
    )
}

/// A fighter under Master Speed, under Force Enlightenment (its script
/// applies Speed with its own row) and under both, which KOTOR 2's script
/// allows when Speed is cast last: a sure weapon hit deals the same damage
/// and the fighter runs at the same speed in all three.
fn enlightenment_and_speed() -> Result<String, String> {
    use crate::combat::effects::Modifies;
    let mut seen = Vec::new();
    for rows in [
        &[FORCE_POWER_SPEED_MASTERY][..],
        &[FORCE_POWER_FORCE_ENLIGHTENMENT],
        &[FORCE_POWER_FORCE_ENLIGHTENMENT, FORCE_POWER_SPEED_MASTERY],
    ] {
        let mut run = Run::new(FORCE_POWER_FORCE_PUSH, false, 2.0)?;
        let (now, jedi) = (run.now(), run.jedi);
        let mut state = run.world.script_state().clone();
        for &spell in rows {
            for (modifies, amount) in [(Modifies::Speed, 99), (Modifies::Attacks, 2)] {
                state.applied.push(Applied {
                    target: ObjectId(jedi.0),
                    by: ObjectId(jedi.0),
                    effect: Effect::Modifier {
                        modifies,
                        amount,
                        of: 0,
                    },
                    until: Some(now + 15_000),
                    spell,
                    id: u32::from(spell),
                    at: None,
                    save: None,
                    laid: false,
                });
            }
        }
        run.world.set_script_state(state);
        // The first step puts the effects on, the next one moves by them.
        run.step(Command::default());
        run.step(Command::default());
        let mut bodies = run.world.world.query::<(&Id, &Player)>();
        let speed = bodies
            .iter(&run.world.world)
            .find(|(id, _)| id.0 == jedi)
            .map(|(_, body)| body.0.run_speed)
            .ok_or("no Jedi")?;
        seen.push((run.struck()?.0, speed));
    }
    let base = rules::DEFAULTS.movement.ground.base_speed;
    check(
        seen[0].0 > 0 && seen[0].1 > base && seen.iter().all(|one| *one == seen[0]),
        format!("damage and speed of Master Speed, Force Enlightenment and both {seen:?}"),
    )
}

/// The same sure weapon hit on a foe with no protection, with Jedi
/// Academy's Force Armor, and with Force Armor whose script applied its
/// Defense bonus: the damage and the Force points each took.
fn scripted_armour() -> Result<String, String> {
    let mut seen = [(0, 0); 3];
    for (case, taken) in seen.iter_mut().enumerate() {
        let mut run = Run::new(FORCE_POWER_FORCE_PUSH, false, 2.0)?;
        let (now, foe) = (run.now(), run.foe);
        if case > 0 {
            run.alter(foe, |f| {
                f.force.protect_until = now + 60_000;
                f.force.protect_level = 3;
            });
        }
        if case == 2 {
            let mut state = run.world.script_state().clone();
            state.applied.push(Applied {
                target: ObjectId(foe.0),
                by: ObjectId(foe.0),
                effect: Effect::Modifier {
                    modifies: crate::combat::effects::Modifies::Defence,
                    amount: 6,
                    of: 0,
                },
                until: Some(now + 60_000),
                spell: FORCE_POWER_FORCE_ARMOR,
                id: 1,
                at: None,
                save: None,
                laid: false,
            });
            run.world.set_script_state(state);
        }
        // Every case steps once before the hit, so the script's effect
        // has taken hold and each hit draws the same rolls.
        run.step(Command::default());
        *taken = run.struck()?;
    }
    let [(bare, _), (native, native_fp), (scripted, scripted_fp)] = seen;
    check(
        bare > 0 && scripted == bare && scripted_fp == 0 && native < bare && native_fp > 0,
        format!(
            "damage unprotected {bare}; Jedi Academy's armour {native} for {native_fp} FP; \
             scripted armour {scripted} for {scripted_fp} FP"
        ),
    )
}

/// Under Advanced combat, holding block or crouching changes Stamina only and
/// neither stops nor speeds up Force point regeneration.
fn block_and_crouch_leave_force_regen_unchanged() -> Result<String, String> {
    let measure = |command: Command| -> Result<i32, String> {
        let mut run = Run::new(FORCE_POWER_FORCE_PUSH, false, 8.0)?;
        run.world
            .set_saber_rules(crate::combat::saber::SaberRules::DuelAdvanced);
        let jedi = run.jedi;
        run.alter(jedi, |f| {
            f.fp = 10 * 100;
            f.saber.on = true;
        });
        for _ in 0..3000 / MSEC {
            run.step(command);
        }
        Ok(run.fighter(jedi).ok_or("no Jedi")?.fp - 10 * 100)
    };
    let idle = measure(Command::default())?;
    let blocking = measure(Command {
        holds: crate::input::holds::BLOCK,
        ..Command::default()
    })?;
    let crouching = measure(Command {
        up: -127,
        ..Command::default()
    })?;
    check(
        idle > 0 && blocking == idle && crouching == idle,
        format!(
            "Force gained in 3 s (hundredths): idle {idle}, blocking {blocking}, crouching {crouching}"
        ),
    )
}

pub fn probes() -> Checks {
    vec![
        ("lightning_and_drain_strike_once", single_strikes()),
        ("lightning_and_drain_strikes_streamed", streamed_strikes()),
        ("scripted_grip_charged_once", grip_charged_once()),
        ("power_ranges", ranges()),
        ("speed_extra_attack_damage", speed_damage()),
        ("enlightenment_and_speed", enlightenment_and_speed()),
        ("scripted_force_armor", scripted_armour()),
        (
            "block_and_crouch_leave_force_regen_unchanged",
            block_and_crouch_leave_force_regen_unchanged(),
        ),
    ]
}
