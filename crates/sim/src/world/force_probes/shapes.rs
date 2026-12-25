//! The probes of a mod's power shapes on the proving ground, no install
//! (`kjk sim probes --only "power shapes"`). A mod's `spells.2da` row past
//! KOTOR 2's own rows casts as Force Lightning at level 2 (`force::Shapes`).
//! Each cast of it spends 15 Force points, and each cast of Force Lightning
//! spends 20.
//!
//! - A Jedi who knows both rows and channels the mod's row, chosen with the
//!   power button or by the lightning button, spends as many Force points
//!   as a Jedi who knows only the mod's row. A Jedi who knows both and
//!   chooses Force Lightning spends as many as a Jedi who knows only Force
//!   Lightning.
//! - A creature's script leaves a hostile mod row with a shape to the
//!   engine's chooser, as it leaves the first-party powers
//!   (`script::chooser_casts`).
//! - A power hook runs once when a Jedi starts channeling the mod's row at
//!   the foe, and the cast it sees aims at the foe. It never runs for Force
//!   Lightning, a first-party row with no impact script.
//! - The script of a mod's row pushes the foe away with `EffectForcePushed`
//!   and pulls it closer with `EffectForceJump`. The push does nothing in the
//!   script of a row that KOTOR 2 has.

use std::sync::{Arc, Mutex};

use script_ncs::asm::{Expr, call, script};
use script_ncs::catalog::Catalog;

use super::fixes::{Ground, jedi, target};
use crate::combat::force::{Power, Shapes};
use crate::combat::sheet::{Sheet, factions};
use crate::combat::spells::{FORCE_POWER_CRUSH_OPPOSITION_I, FORCE_POWER_LIGHTNING};
use crate::hooks::{CastCtx, EffectCmds, HookKey};
use crate::input::{Command, buttons};
use crate::probe::{Checks, check};
use crate::script::{Menu, Talent, Talents};

/// The mod's row, the first row past KOTOR 2's own rows.
const MOD_ROW: u16 = rules::rows::spells::K2_ROWS;

/// The Force points each cast of the two rows spends.
const COSTS: [(u16, u16); 2] = [(FORCE_POWER_LIGHTNING, 20), (MOD_ROW, 15)];

/// How long a channel is held (ms). This is longer than the first run of
/// the channel, so the channel spends Force points a second time.
const HOLD_MS: u64 = 2500;

/// The level's script library. Its `spells.2da` facts make the mod's row a
/// hostile damaging power, as Storm Bolt's row is. With `shaped`, its table
/// of shapes casts the mod's row as Force Lightning at level 2.
fn library_with(shaped: bool) -> crate::script::Library {
    let mut spells = vec![Talent::default(); usize::from(MOD_ROW) + 1];
    spells[usize::from(MOD_ROW)] = Talent {
        hostile: true,
        category: 0x8101,
        ..Talent::default()
    };
    let talents = Talents {
        spells,
        ..Talents::default()
    };
    let shapes = match shaped {
        true => Shapes::from_rows([(MOD_ROW, Power::Lightning, 2)]),
        false => Shapes::new(),
    };
    crate::probe::library_with(
        "",
        std::iter::empty::<(String, fmt_odyssey::ncs::Ncs)>(),
        talents,
    )
    .with_shapes(shapes)
}

fn library() -> crate::script::Library {
    library_with(true)
}

/// What a Jedi who knows `known` spends (hundredths of a Force point)
/// holding `command` for `HOLD_MS`, with its pool kept from regenerating.
fn spent(known: &[u16], command: Command) -> Result<i32, String> {
    let mut ground = Ground::with(jedi(200, known), None, &COSTS, Some(library()))?;
    let me = ground.jedi;
    ground.no_regeneration(me);
    let before = ground.fighter(me)?.fp;
    for _ in 0..HOLD_MS / 8 {
        ground.no_regeneration(me);
        ground.step(command);
    }
    ground.step(Command::default());
    Ok(before - ground.fighter(me)?.fp)
}

/// The power button held with `row` chosen.
fn chosen(row: u16) -> Command {
    Command {
        force: row,
        buttons: buttons::FORCE_POWER,
        ..Command::default()
    }
}

/// A channel keeps the row it started with. Each case is a Jedi who knows
/// both rows, the command held, and the one row known by a Jedi who spends
/// the same Force points. The lightning button channels the best row of the line, which is
/// the higher row of the two at the same level.
fn channel_keeps_its_row() -> Result<String, String> {
    let lightning_button = Command {
        buttons: buttons::FORCE_LIGHTNING,
        ..Command::default()
    };
    let cases = [
        ("the mod's row chosen", chosen(MOD_ROW), MOD_ROW),
        (
            "Force Lightning chosen",
            chosen(FORCE_POWER_LIGHTNING),
            FORCE_POWER_LIGHTNING,
        ),
        ("the lightning button", lightning_button, MOD_ROW),
    ];
    let both = [FORCE_POWER_LIGHTNING, MOD_ROW];
    let mut seen = Vec::new();
    let mut ok = true;
    for (what, command, alone) in cases {
        let (got, want) = (spent(&both, command)?, spent(&[alone], command)?);
        ok &= got == want && got > 0;
        seen.push(format!(
            "{what}: {got} hundredths, {want} knowing only row {alone}"
        ));
    }
    check(ok, seen.join("; "))
}

/// A creature's script that asks for the mod's row leaves it to the
/// engine's chooser, as it leaves Force Lightning, once the row has a shape
/// (`Engine::leaves_talent_to_chooser`). Without a shape and without an
/// impact script the chooser cannot cast the row, so the script keeps it.
fn chooser_takes_shaped_rows() -> Result<String, String> {
    let cases = [
        ("Force Lightning", true, FORCE_POWER_LIGHTNING, true),
        ("the shaped mod row", true, MOD_ROW, true),
        ("the mod row without a shape", false, MOD_ROW, false),
    ];
    let got: Vec<String> = cases
        .iter()
        .filter_map(|&(what, shaped, row, want)| {
            let casts = crate::script::chooser_casts(&library_with(shaped), row);
            (casts != want).then(|| format!("{what}: the chooser casts it {casts}"))
        })
        .collect();
    check(
        got.is_empty(),
        format!("{} cases; wrong: {got:?}", cases.len()),
    )
}

/// The casts (row and the character aimed at) that a test power hook saw
/// while a Jedi who knows only `row` held the power button at the foe for
/// `HOLD_MS`, and the foe's ID.
fn hooked_casts(row: u16) -> Result<(Vec<(u16, u32)>, u32), String> {
    // The mod's row is hostile, so it is cast only at a hostile.
    let foe_sheet = Sheet {
        faction: factions::HOSTILE_1,
        ..target(100, 0, 0)
    };
    let mut ground = Ground::with(jedi(200, &[row]), Some(foe_sheet), &COSTS, Some(library()))?;
    let foe = ground.foe()?;
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&seen);
    let hook = move |ctx: &CastCtx, _: &mut EffectCmds| {
        if let Ok(mut log) = log.lock() {
            log.push((ctx.row, ctx.target));
        }
    };
    let mut hooks = crate::hooks::Hooks::default();
    let key = HookKey {
        priority: 0,
        mod_index: 0,
        entry: 0,
    };
    hooks
        .power
        .insert(key, Box::new(hook))
        .map_err(|key| format!("two hooks at {key:?}"))?;
    ground.world.set_hooks(hooks);
    for _ in 0..HOLD_MS / 8 {
        ground.step(chosen(row));
    }
    ground.step(Command::default());
    let seen = seen
        .lock()
        .map_err(|_| "the hook's log was poisoned")?
        .clone();
    Ok((seen, foe.0))
}

/// A power hook runs for a mod's row that has a shape and no impact script,
/// once, when the channel starts, aimed at the foe. It runs for no cast of
/// Force Lightning, a first-party row with no impact script.
fn power_hook_on_shaped_row() -> Result<String, String> {
    let (shaped, foe) = hooked_casts(MOD_ROW)?;
    let (lightning, _) = hooked_casts(FORCE_POWER_LIGHTNING)?;
    check(
        shaped == [(MOD_ROW, foe)] && lightning.is_empty(),
        format!(
            "the hook saw {shaped:?} for the mod's row and {lightning:?} for Force Lightning. \
             The foe is {foe}."
        ),
    )
}

/// The routines of the scripts of `script_pushes`.
const CATALOG: &str = r#"
// 0
object GetSpellTargetObject();
// 1
void ApplyEffectToObject(int nDurationType, effect eEffect, object oTarget, float fDuration = 0.0f);
// 2
effect EffectForcePushed();
// 3
effect EffectForceJump(object oTarget, int nAdvanced = 0);
"#;

/// How much farther from the Jedi (metres) the foe is a second after the
/// Jedi cast `row` at it. The row casts as `shape`, and its impact script
/// applies `effect` to the foe.
fn moved(row: u16, shape: Option<Power>, effect: Expr) -> Result<f32, String> {
    let catalog = Catalog::parse(CATALOG).map_err(|error| format!("{error:?}"))?;
    let foe = call("GetSpellTargetObject", []);
    let apply = [Expr::Int(0), effect, foe, Expr::Float(0.0)];
    let impact = script(&catalog, &[call("ApplyEffectToObject", apply)])?;
    let size = usize::from(MOD_ROW) + 1;
    let (mut spells, mut impacts) = (vec![Talent::default(); size], vec![String::new(); size]);
    spells[usize::from(row)] = Talent {
        hostile: true,
        category: 0x8101,
        menu: Menu::Hostile,
        reach_dm: 200,
        ..Talent::default()
    };
    impacts[usize::from(row)] = "probe_moves".into();
    let talents = Talents {
        spells,
        impacts,
        ..Talents::default()
    };
    let library = crate::probe::library_with(CATALOG, [("probe_moves", impact)], talents)
        .with_shapes(Shapes::from_rows(shape.map(|power| (row, power, 1))));
    let foe_sheet = Sheet {
        faction: factions::HOSTILE_1,
        ..target(100, 0, 0)
    };
    let costs = [(row, 15)];
    let mut ground = Ground::with(jedi(200, &[row]), Some(foe_sheet), &costs, Some(library))?;
    let (me, foe) = (ground.jedi, ground.foe()?);
    let apart = |ground: &mut Ground| -> Result<f32, String> {
        let [from, to] = [ground.body(me)?.origin, ground.body(foe)?.origin];
        Ok(crate::math::length(crate::math::sub(to, from)) * collision::UNIT)
    };
    let before = apart(&mut ground)?;
    for _ in 0..10 {
        ground.step(chosen(row));
    }
    for _ in 0..125 {
        ground.step(Command::default());
    }
    Ok(apart(&mut ground)? - before)
}

/// The script of a mod's power moves the one it is cast at: a push away
/// from the Jedi, and a jump to the Jedi, which is how a script pulls. The
/// push does nothing in a row of the games' own.
fn mods_script_moves_its_target() -> Result<String, String> {
    let push = || call("EffectForcePushed", []);
    let pull = || call("EffectForceJump", [Expr::Me, Expr::Int(0)]);
    let own = FORCE_POWER_CRUSH_OPPOSITION_I;
    type Fits = fn(f32) -> bool;
    let cases: [(&str, f32, Fits); 4] = [
        (
            "a mod's power pushes",
            moved(MOD_ROW, None, push())?,
            |far| far > 1.0,
        ),
        (
            "a mod's power that grips pushes",
            moved(MOD_ROW, Some(Power::Grip), push())?,
            |far| far > 1.0,
        ),
        (
            "a mod's power pulls",
            moved(MOD_ROW, None, pull())?,
            |far| far < -0.5,
        ),
        (
            "the push of a game's own power",
            moved(own, None, push())?,
            |far| far.abs() < 0.1,
        ),
    ];
    let seen: Vec<String> = (cases.iter())
        .map(|(what, far, _)| format!("{what}: {far:.2} m"))
        .collect();
    check(
        cases.iter().all(|(_, far, fits)| fits(*far)),
        seen.join("; "),
    )
}

pub fn probes() -> Checks {
    vec![
        ("channel_keeps_its_row", channel_keeps_its_row()),
        ("chooser_takes_shaped_rows", chooser_takes_shaped_rows()),
        ("power_hook_on_shaped_row", power_hook_on_shaped_row()),
        (
            "mods_script_moves_its_target",
            mods_script_moves_its_target(),
        ),
    ]
}
