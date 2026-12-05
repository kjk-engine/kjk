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

use super::fixes::{Ground, jedi};
use crate::combat::force::{Power, Shapes};
use crate::combat::spells::FORCE_POWER_LIGHTNING;
use crate::input::{Command, buttons};
use crate::probe::{Checks, check};
use crate::script::{Talent, Talents};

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

pub fn probes() -> Checks {
    vec![
        ("channel_keeps_its_row", channel_keeps_its_row()),
        ("chooser_takes_shaped_rows", chooser_takes_shaped_rows()),
    ]
}
