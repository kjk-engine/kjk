//! The probes of KOTOR 1's Force points (`kjk sim probes --only "force
//! points"`), on the proving ground with a script library and no install:
//! - in combat a character with Force points regenerates 1 point a second
//!   plus half a point for each point of its Wisdom modifier
//!   (`force::combat_rate`), and out of combat its pool refills in 15
//!   seconds;
//! - toggled powers and Force Jump pause regeneration while active, and a
//!   power paid for stops it for 1 second (`ForceState::cast_pause_until`);
//! - a character without the Force refills its Stamina tick for tick the
//!   same in combat as out of it, in 15 seconds;
//! - a Jedi level adds the Force die plus the Wisdom and Charisma
//!   modifiers to the pool (`Sheet::force_points`);
//! - a lightsaber special counts a Force pool as at most 40 points
//!   (`Kit::charged_pool`), and Stamina whole;
//! - Cure, Heal and Master Heal use their listed Force points;
//! - a party member in a module stays on in-combat regeneration while a
//!   hostile foe fights near the party even past `COMBAT_MS`, and switches
//!   to out-of-combat refill as soon as the foe falls.
//!
//! Each check says the Force points it saw.

use super::power_cycle_probes::{FORCE_BARRIER, world_with};
use super::{Fighting, Id, SimWorld};
use crate::StepReason;
use crate::combat::force::{self, ForceState};
use crate::combat::saber::Kit;
use crate::combat::sheet::Ability;
use crate::combat::{Fighter, Sheet};
use crate::input::{Command, Seat, TickInput, buttons};
use crate::probe::{Checks, check};
use crate::snapshot::SimId;
use rules::force::pool::REFILL_MS;
use rules::saber_moves::costs::KATA;

const MSEC: u32 = 8;

/// The dev Jedi at `level` with `wis` Wisdom, `cha` Charisma and a pool of
/// `pool` whole points (`Sheet::force_points`), knowing Force Barrier.
fn jedi(level: u8, wis: u8, cha: u8, pool: u16) -> Sheet {
    let mut sheet = Sheet {
        level,
        ..Sheet::dev_jedi()
    };
    sheet.abilities[Ability::Wisdom as usize] = wis;
    sheet.abilities[Ability::Charisma as usize] = cha;
    let per_level = sheet.modifier(Ability::Wisdom) + sheet.modifier(Ability::Charisma);
    sheet.max_fp = (i32::from(pool) - per_level * i32::from(level)) as u16;
    sheet.powers.insert(FORCE_BARRIER);
    sheet
}

/// The proving ground with Force Barrier costing 20 points, and one seat
/// with `sheet`.
fn world(sheet: Sheet) -> Result<SimWorld, String> {
    world_with(sheet, |menu| menu, |_| {})
}

fn step(world: &mut SimWorld, command: Command) {
    let mut input = TickInput::default();
    input.insert(Seat(0), command);
    let tick = world.tick() + 1;
    crate::step(world, tick, &input, MSEC, StepReason::Authority);
}

fn player(world: &mut SimWorld) -> Result<SimId, String> {
    Ok(world.snapshot().body(Seat(0)).ok_or("no player")?.id)
}

/// `change` on the player's fighter.
fn fight(world: &mut SimWorld, change: impl FnOnce(&mut Fighter)) -> Result<(), String> {
    let me = player(world)?;
    for (id, mut fighting) in world
        .world
        .query::<(&Id, &mut Fighting)>()
        .iter_mut(&mut world.world)
    {
        if id.0 == me {
            change(&mut fighting.0);
            return Ok(());
        }
    }
    Err("the player has no fighter".into())
}

/// The player's Force points now (hundredths).
fn fp(world: &mut SimWorld) -> Result<i32, String> {
    let mut fp = None;
    fight(world, |fighter| fp = Some(fighter.fp))?;
    fp.ok_or_else(|| "no Force points".into())
}

/// The player's Force points (hundredths) after each step of `ms`, from
/// empty, in combat throughout when `fighting`, with `force` changed by
/// `setup` first.
fn trace(
    sheet: Sheet,
    fighting: bool,
    setup: impl Fn(&mut ForceState),
    ms: u64,
) -> Result<Vec<i32>, String> {
    let mut world = world(sheet)?;
    step(&mut world, Command::default());
    fight(&mut world, |fighter| {
        fighter.fp = 0;
        if fighting {
            fighter.combat_until = u64::MAX;
        }
        setup(&mut fighter.force);
    })?;
    let mut seen = Vec::new();
    for _ in 0..ms / u64::from(MSEC) {
        step(&mut world, Command::default());
        seen.push(fp(&mut world)?);
    }
    Ok(seen)
}

/// The hundredths gained by the end of each whole second of `seen`.
fn by_second(seen: &[i32]) -> Vec<i32> {
    seen.chunks(1000 / MSEC as usize)
        .filter_map(|second| second.last().copied())
        .collect()
}

/// In combat, `sheet` gains `per_second` hundredths each second, exactly.
fn in_combat(sheet: Sheet, per_second: i32) -> Result<String, String> {
    let seconds = by_second(&trace(sheet, true, |_| {}, 5000)?);
    let want: Vec<i32> = (1..=5).map(|second| second * per_second).collect();
    check(
        seconds == want,
        format!("by second {seconds:?}, want {want:?}"),
    )
}

/// Out of combat a pool of 200 points refills from empty in the 15
/// seconds, one point at a time.
fn refills_out_of_combat() -> Result<String, String> {
    let seen = trace(jedi(20, 18, 10, 200), false, |_| {}, REFILL_MS + 1000)?;
    let full = seen.iter().position(|&fp| fp >= 200 * 100);
    let full_ms = full.map(|at| (at as u64 + 1) * u64::from(MSEC));
    let every = REFILL_MS / 200;
    check(
        full_ms.is_some_and(|ms| ms.abs_diff(REFILL_MS) <= every),
        format!("full after {full_ms:?} ms, want {REFILL_MS} give or take {every}"),
    )
}

/// What turns one toggled power on for good.
type Toggle = fn(&mut ForceState);

/// A running Force Speed, Force Armor, Force Immunity, Affect Mind, Fury or
/// Force Sight pauses Force point regeneration in combat (0 gained while active).
fn toggles_pause_regeneration() -> Result<String, String> {
    let toggles: [(&str, Toggle); 6] = [
        ("speed", |force| force.speed_until = u64::MAX),
        ("armor", |force| force.protect_until = u64::MAX),
        ("immunity", |force| force.absorb_until = u64::MAX),
        ("mind", |force| {
            force.trick_until = u64::MAX;
            force.tricked = 1;
        }),
        ("fury", |force| force.rage_until = u64::MAX),
        ("sight", |force| force.sight_until = u64::MAX),
    ];
    let mut seen = Vec::new();
    for (name, setup) in toggles {
        let gained = trace(jedi(5, 14, 10, 40), true, setup, 2000)?;
        seen.push((name, gained.last().copied().unwrap_or(0)));
    }
    check(
        seen.iter().all(|(_, fp)| *fp == 0),
        format!("after 2 s {seen:?}, want 0 each while toggled"),
    )
}

/// After Force Barrier (20 points) is paid for in combat, no point returns
/// for 1 second; then the rate resumes.
fn pause_after_power() -> Result<String, String> {
    let mut world = world(jedi(20, 18, 10, 200))?;
    step(&mut world, Command::default());
    fight(&mut world, |fighter| {
        fighter.fp = 5000;
        fighter.combat_until = u64::MAX;
    })?;
    let press = Command {
        force: FORCE_BARRIER,
        buttons: buttons::FORCE_POWER,
        ..Command::default()
    };
    let mut seen = Vec::new();
    for at in 0..2000 / MSEC {
        step(&mut world, if at == 0 { press } else { press.idle() });
        seen.push(fp(&mut world)?);
    }
    let paid = seen.iter().position(|&fp| fp < 5000).ok_or("never paid")?;
    let still = seen[paid..]
        .iter()
        .take_while(|&&fp| fp == seen[paid])
        .count();
    let still_ms = still as u64 * u64::from(MSEC);
    check(
        seen[paid] <= 5000 - 2000 && still_ms.abs_diff(force::CAST_PAUSE_MS) <= u64::from(MSEC),
        format!(
            "paid to {} at {} ms, no gain for {still_ms} ms, then {:?}",
            seen[paid],
            paid as u64 * u64::from(MSEC),
            seen.get(paid + still)
        ),
    )
}

/// A character without the Force refills its Stamina tick for tick the same
/// in combat as out of it, from empty in the 15 seconds.
fn stamina_unchanged() -> Result<String, String> {
    let soldier = Sheet::dev_soldier();
    let pool = i32::from(soldier.pool());
    let ms = REFILL_MS + 1000;
    let fighting = trace(soldier, true, |_| {}, ms)?;
    let calm = trace(soldier, false, |_| {}, ms)?;
    let full = fighting.iter().position(|&fp| fp >= pool * 100);
    let full_ms = full.map(|at| (at as u64 + 1) * u64::from(MSEC));
    let every = REFILL_MS / pool.max(1) as u64;
    check(
        fighting == calm && full_ms.is_some_and(|ms| ms.abs_diff(REFILL_MS) <= every),
        format!(
            "{} of {} ticks the same, Stamina {pool} full after {full_ms:?} ms",
            fighting.iter().zip(&calm).filter(|(a, b)| a == b).count(),
            fighting.len()
        ),
    )
}

/// A Consular with 18 Wisdom and 14 Charisma gains 14 Force points at a
/// level with a Force die of 8: the die, +4 and +2.
fn pool_per_level() -> Result<String, String> {
    use crate::levels::{Choices, Class, Classes, SKILLS};
    let class = Class {
        hit_die: 6,
        force_die: 8,
        skill_points: 4,
        bab: (0..20).collect(),
        saves: vec![[0, 0, 2]; 20],
        defence: vec![0; 20],
        feat_picks: vec![0; 20],
        power_picks: vec![0; 20],
        skill_order: (0..SKILLS as u8).collect(),
        ..Class::default()
    };
    let classes = Classes {
        classes: vec![class],
        levels: vec![0, 1000, 3000, 6000],
        ..Classes::default()
    };
    let consular = jedi(1, 18, 14, 14);
    let choices = Choices {
        class: 0,
        ability: None,
        skills: [0; SKILLS],
        feats: Vec::new(),
        powers: Vec::new(),
    };
    let (grown, ..) = classes
        .taken(&consular, &vec![(0, 1)], &choices, 0)
        .map_err(|why| format!("the level-up refused: {why:?}"))?;
    let (before, after) = (consular.force_points(), grown.force_points());
    check(
        after - before == 14,
        format!(
            "{before} at level {}, {after} at level {}",
            consular.level, grown.level
        ),
    )
}

/// A kata costs a Jedi with 200 points 20 of them and one with 30 points
/// 15; a soldier's half its whole Stamina.
fn kata_cost() -> Result<String, String> {
    let soldier = Sheet::dev_soldier();
    let cases = [
        (jedi(20, 18, 10, 200), 2000),
        (jedi(5, 10, 10, 30), 1500),
        (soldier, i32::from(soldier.pool()) * i32::from(KATA)),
    ];
    let seen: Vec<Option<i32>> = cases
        .iter()
        .map(|(sheet, _)| Kit::of(sheet).cost(KATA))
        .collect();
    let want: Vec<Option<i32>> = cases.iter().map(|(_, cost)| Some(*cost)).collect();
    check(seen == want, format!("kata {seen:?}, want {want:?}"))
}

/// Cure, Heal and Master Heal use their listed Force points (`cost_times = 1.0`),
/// matching other powers, before alignment and room adjustments.
fn heal_uses_listed_cost() -> Result<String, String> {
    use crate::combat::spells::{
        FORCE_POWER_CURE, FORCE_POWER_FORCE_BARRIER, FORCE_POWER_HEAL, FORCE_POWER_MASTER_HEAL,
    };
    let ground = crate::determinism::proving_ground();
    let mut module = (**ground.module().ok_or("no module")?).clone();
    let cases = [
        (FORCE_POWER_CURE, 30),
        (FORCE_POWER_HEAL, 30),
        (FORCE_POWER_MASTER_HEAL, 25),
        (FORCE_POWER_FORCE_BARRIER, 20),
    ];
    let max_row = cases
        .into_iter()
        .map(|(r, _)| usize::from(r))
        .max()
        .unwrap_or(0);
    module.force_costs = vec![0; max_row + 1];
    for (row, cost) in cases {
        module.force_costs[usize::from(row)] = cost;
    }
    let caster = Sheet::dev_jedi();
    let got: Vec<Option<i32>> = cases
        .into_iter()
        .map(|(row, _)| {
            module.power_cost(
                row,
                &caster,
                true,
                [0.0; 3],
                crate::combat::force::Shapes::none(),
            )
        })
        .collect();
    let want = vec![Some(30), Some(30), Some(25), Some(20)];
    check(got == want, format!("costs {got:?}, want {want:?}"))
}

/// In a module, a party member stays on `combat_rate` while a hostile foe
/// targets the party nearby even when `combat_until` is zero (kiting past
/// `COMBAT_MS`), and switches to the 15-second out-of-combat refill on the
/// step the foe dies even while `combat_until` is still running.
fn party_combat_state_gates_refill() -> Result<String, String> {
    use crate::WorldConfig;
    use crate::combat::fighter::Life;
    use crate::combat::sheet::factions;
    use crate::module::{ObjectData, ObjectKind, Placement, Repute};
    let ground = crate::determinism::proving_ground();
    let mut data = (**ground.module().ok_or("no module")?).clone();
    data.repute = Repute::at_war([factions::PLAYER, factions::HOSTILE_1]);
    let mut foe = Sheet::dev_soldier();
    foe.faction = factions::HOSTILE_1;
    data.placements.push(Placement::Own(ObjectData {
        sheet: Some(foe),
        template: "probe_foe".into(),
        ..ObjectData::bare(
            ObjectKind::Creature,
            "probe_foe",
            crate::determinism::ground_point(0.0, 4.0, 0.0),
        )
    }));
    let library = crate::probe::library("", std::iter::empty::<(String, _)>());
    let level = ground.with_module(data).with_scripts(library);
    let config = WorldConfig {
        sheet: jedi(20, 18, 10, 200),
        ..WorldConfig::one_seat()
    };
    let mut world = SimWorld::new(config, level).map_err(|e| e.to_string())?;
    let me = player(&mut world)?;
    let snap = world.snapshot();
    let objects = crate::Instances::in_snapshot(world.level(), &snap);
    let foe_id = snap
        .entities
        .iter()
        .find(|entity| {
            objects
                .of_entity(entity)
                .is_some_and(|data| data.tag == "probe_foe")
        })
        .map(|entity| entity.id)
        .ok_or("no foe")?;
    for (id, mut fighting) in world
        .world
        .query::<(&Id, &mut Fighting)>()
        .iter_mut(&mut world.world)
    {
        if id.0 == me {
            fighting.0.fp = 0;
            fighting.0.combat_until = 0;
        } else if id.0 == foe_id {
            fighting.0.target = Some(me);
            fighting.0.combat_until = u64::MAX;
            fighting.0.force.stunned_until = u64::MAX;
        }
    }
    // Step once so `party::combat` sets `InCombat(true)`, then clear FP and
    // measure 2 seconds of kiting (`combat_until == 0`): 3 FP/s -> 600.
    step(&mut world, Command::default());
    fight(&mut world, |fighter| {
        fighter.fp = 0;
        fighter.combat_until = 0;
    })?;
    for _ in 0..2000 / MSEC {
        step(&mut world, Command::default());
    }
    let kiting_fp = fp(&mut world)?;
    // Kill the foe while the player's `combat_until` is still `u64::MAX`:
    // `party::combat` clears `InCombat`, starting the 15-second refill (~26.7
    // FP in 2 s on a 200 FP pool = ~2600 hundredths).
    for (id, mut fighting) in world
        .world
        .query::<(&Id, &mut Fighting)>()
        .iter_mut(&mut world.world)
    {
        if id.0 == me {
            fighting.0.fp = 0;
            fighting.0.combat_until = u64::MAX;
        } else if id.0 == foe_id {
            fighting.0.life = Life::Dead;
            fighting.0.hp = 0;
        }
    }
    step(&mut world, Command::default());
    fight(&mut world, |fighter| fighter.fp = 0)?;
    for _ in 0..2000 / MSEC {
        step(&mut world, Command::default());
    }
    let calm_fp = fp(&mut world)?;
    check(
        kiting_fp == 600 && calm_fp >= 2500,
        format!(
            "kiting 2 s gained {kiting_fp} (want 600), after foe died gained {calm_fp} (want >= 2500)"
        ),
    )
}

pub fn probes() -> Checks {
    vec![
        ("padawan_in_combat", in_combat(jedi(5, 14, 10, 40), 200)),
        ("master_in_combat", in_combat(jedi(20, 18, 10, 200), 300)),
        ("low_wisdom_in_combat", in_combat(jedi(5, 6, 10, 40), 100)),
        ("refills_out_of_combat", refills_out_of_combat()),
        ("toggles_pause_regeneration", toggles_pause_regeneration()),
        ("pause_after_power", pause_after_power()),
        ("stamina_unchanged", stamina_unchanged()),
        ("pool_per_level", pool_per_level()),
        ("kata_cost", kata_cost()),
        ("heal_uses_listed_cost", heal_uses_listed_cost()),
        (
            "party_combat_state_gates_refill",
            party_combat_state_gates_refill(),
        ),
    ]
}
