//! Battles in several cells, stepped one cell after the other and then side by side.
//!
//! The program `parallel` in `examples` runs them. No probe group has them, because the times
//! depend on the computer and on what else runs there.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;

use collision::BoxWorld;
use sim::{StepReason, TickInput, Universe, WorldConfig};
use sim_core::universe::{CellFrame, CellKind, GravityField};
use sim_core::{CellId, InternId, Medium, SimId};
use sim_world::craft::CraftSystems;
use vehicle_api::VehicleCatalog;

use crate::battle::line_up;
use crate::docks::level_of;
use crate::guns::{Fight, WHOLE};
use crate::{CELL, COURIER, Drive, TICK_MS, TICKS_A_SECOND, vehicles};

/// One universe does so many ticks before it is the turn of the other one. Both therefore run
/// while the computer is equally busy. Their hashes are compared after each turn.
const TURN: u64 = 50;

/// How far apart two cells are, in millimetres.
const APART_MM: i64 = 1_000_000_000;

/// With so many cells the rule about the speed holds.
pub const JUDGED_CELLS: u16 = 8;
/// A computer needs so many processors for the rule about the speed.
pub const JUDGED_PROCESSORS: usize = 8;
/// The cells have to be so many times faster side by side.
pub const LEAST_GAIN: f64 = 3.0;

/// What the same ticks took in the two ways, in milliseconds for one tick.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Times {
    pub one_by_one: f64,
    pub side_by_side: f64,
}

impl Times {
    /// How many times faster the cells are side by side.
    pub fn gain(self) -> f64 {
        self.one_by_one / self.side_by_side
    }
}

/// A universe with a battle in each of its cells.
struct Battles {
    universe: Universe,
    /// The ships of each cell, each with all of its parts.
    ships: BTreeMap<CellId, Vec<(SimId, CraftSystems)>>,
    tick: u64,
}

impl Battles {
    fn new(cells: u16, ships: usize) -> Result<Self, String> {
        let catalog = Arc::new(vehicles()?);
        let space = level_of("void", BoxWorld::new(), &catalog);
        let drive = Drive::among_cells(cells, space.clone(), frame(CELL), 1)?;
        let mut fight = Fight::with(drive, WHOLE)?;
        let first = line_up(&mut fight, ships, 0.0)?;
        let mut universe = fight.drive.universe;
        let crafts: Result<Vec<_>, _> = (first.iter())
            .map(|(id, _)| universe.craft(*id).ok_or("a ship is gone"))
            .collect();
        let crafts = crafts?;
        let mut all: BTreeMap<_, _> = [(CELL, first.clone())].into();
        for cell in (1..u32::from(cells)).map(CellId) {
            universe.activate_cell(cell, frame(cell), space.clone(), WorldConfig::one_seat())?;
            let mut copies: Vec<(SimId, CraftSystems)> = Vec::new();
            for craft in &crafts {
                let mut craft = craft.clone();
                // The copy follows the copy of its leader.
                if let Some(wing) = craft.pilot.as_mut().and_then(|pilot| pilot.wing.as_mut()) {
                    let nth = first.iter().position(|(id, _)| *id == wing.leader);
                    let leader = nth.and_then(|nth| copies.get(nth));
                    wing.leader = leader.ok_or("a ship comes before its leader")?.0;
                }
                let id = universe.spawn_craft_in_cell(cell, &craft);
                let whole = craft.systems.ok_or("a ship has no systems")?;
                copies.push((id.ok_or("no number is left")?, whole));
            }
            all.insert(cell, copies);
        }
        Ok(Self {
            universe,
            ships: all,
            tick: fight.drive.tick,
        })
    }

    /// Does `ticks` ticks. The answer is how many milliseconds they took and the hash of the
    /// universe after the last one.
    fn run(&mut self, ticks: u64) -> Result<(f64, String), String> {
        let (mut took, mut hash) = (0.0, String::new());
        for nth in 1..=ticks {
            self.tick += 1;
            let input = TickInput::default();
            let before = Instant::now();
            let step = (self.universe).step(self.tick, &input, TICK_MS, StepReason::Authority);
            took += before.elapsed().as_secs_f64() * 1_000.0;
            if nth == ticks {
                hash = step.universe_hash().short();
            }
        }
        Ok((took, hash))
    }

    /// Gives the ships that are out of action all of their points back. The answer is how many
    /// there were.
    fn repair(&mut self, catalog: &VehicleCatalog) -> Result<usize, String> {
        let courier = (catalog.vehicle(InternId::of(COURIER))).ok_or("there is no courier")?;
        let mut repaired = 0;
        for (cell, ships) in &self.ships {
            let sim = self.universe.cell_mut(*cell).ok_or("a cell is gone")?;
            let now = sim.snapshot();
            for (id, whole) in ships {
                let craft = now.crafts.iter().find(|(own, _)| own == id);
                let (_, craft) = craft.ok_or("a ship is gone")?;
                if courier.is_disabled(craft.systems.as_ref()) {
                    (sim.sim_mut()).change_craft(*id, |craft| craft.systems = Some(whole.clone()));
                    repaired += 1;
                }
            }
        }
        Ok(repaired)
    }
}

/// Open space, far away from the space of every other cell.
fn frame(cell: CellId) -> CellFrame {
    let mut frame = CellFrame::root(cell).of_kind(CellKind::Space);
    (frame.gravity, frame.medium) = (GravityField::ZeroG, Medium::Vacuum);
    frame.origin_mm[0] = i64::from(cell.0) * APART_MM;
    frame
}

/// `ships` couriers fight in each of `cells` cells for `ticks` ticks, in one universe that steps
/// its cells one after the other and in one that steps them side by side. It is an error when
/// the two universes do not stay the same.
pub fn compare(cells: u16, ships: usize, ticks: u64) -> Result<Times, String> {
    let catalog = vehicles()?;
    let mut both = [Battles::new(cells, ships)?, Battles::new(cells, ships)?];
    both[0].universe.set_threads(1);
    // Half of a second is for the threads and the memory to be there.
    for battles in &mut both {
        battles.run(TICKS_A_SECOND / 2)?;
    }
    let mut all: [Vec<f64>; 2] = [Vec::new(), Vec::new()];
    for turn in 0..ticks.div_ceil(TURN) {
        let mut ends = [String::new(), String::new()];
        for (which, battles) in both.iter_mut().enumerate() {
            let (took, hash) = battles.run(TURN)?;
            all[which].push(took / TURN as f64);
            ends[which] = hash;
        }
        let tick = (turn + 1) * TURN;
        if ends[0] != ends[1] {
            return Err(format!(
                "with {cells} cells the two universes differ after {tick} ticks: {} and {}",
                ends[0], ends[1]
            ));
        }
        let [first, second] = &mut both;
        if first.repair(&catalog)? != second.repair(&catalog)? {
            return Err(format!("other ships are out of action after {tick} ticks"));
        }
    }
    // The middle turn, because other programs make single turns slow.
    let [one_by_one, side_by_side] = all.map(|mut times| {
        times.sort_by(f64::total_cmp);
        times.get(times.len() / 2).copied().unwrap_or(0.0)
    });
    Ok(Times {
        one_by_one,
        side_by_side,
    })
}
