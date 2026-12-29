//! A server program of a project that hears of every tick, and puts a ship into its universe.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use sim::action::HostOrder;
use sim::{CellId, DeferredModEvent, SimId, UniverseStep};
use sim_core::events::{fact, topics};

use super::{Player, Players, replay_all, settings};
use crate::{Ports, Program, run};

/// The program's own number for its ship.
const KEY: u32 = 1387;
/// The ship of the program stands so many metres behind the one that it is like.
const BEHIND_M: f64 = 60.0;
/// The hull of the program's ship is damaged.
const HULL: i32 = 5;

/// A program that has a ship like the first one in the port.
#[derive(Default)]
struct Depot {
    /// The tick of the first call and the one of the last call.
    first: u64,
    last: u64,
    /// The ticks that did not come right after the one before.
    out_of_order: Vec<u64>,
    has_ordered: bool,
    /// The ships that came with the program's own number.
    came: Vec<SimId>,
    /// The hull of the ship in the last tick.
    hull: Option<i32>,
    refused: Vec<String>,
}

impl Depot {
    fn hears(&mut self, event: &DeferredModEvent) {
        let key = fact(&event.payload, "key").and_then(|key| key.parse().ok());
        match event.topic.as_str() {
            topics::VEHICLE_CREATED if key == Some(KEY) => self.came.extend(event.actors[0]),
            topics::CHANGE_REFUSED => {
                let why = String::from_utf8_lossy(&event.payload);
                self.refused.push(why.into_owned());
            }
            _ => {}
        }
    }
}

impl Program for Depot {
    fn after(
        &mut self,
        step: &UniverseStep,
        events: &[DeferredModEvent],
    ) -> Vec<(Option<CellId>, HostOrder)> {
        if self.last == 0 {
            self.first = step.tick;
        } else if step.tick != self.last + 1 {
            self.out_of_order.push(step.tick);
        }
        self.last = step.tick;
        for event in events {
            self.hears(event);
        }
        let mut crafts = (step.snapshots.iter())
            .flat_map(|(cell, world)| world.crafts.iter().map(|(id, craft)| (*cell, *id, craft)));
        if self.has_ordered {
            let own = crafts.find(|(_, id, _)| self.came.contains(id));
            self.hull = own.and_then(|(_, _, craft)| Some(craft.systems.as_ref()?.hull));
            return Vec::new();
        }
        let Some((cell, _, craft)) = crafts.find(|(_, _, craft)| craft.systems.is_some()) else {
            return Vec::new();
        };
        let mut craft = craft.clone();
        let (Some(body), Some(systems)) = (&mut craft.body, &mut craft.systems) else {
            return Vec::new();
        };
        let [x, y, z] = body.body.pos.metres();
        let Some(behind) = sim_core::CraftPos::from_metres([x, y + BEHIND_M, z]) else {
            return Vec::new();
        };
        body.body.pos = behind;
        systems.hull = HULL;
        self.has_ordered = true;
        vec![(Some(cell), HostOrder::craft(KEY, &craft))]
    }
}

/// The program puts a damaged ship into the port, and the player sees it there. The recording has
/// the ship too, because the order is a part of it.
pub fn a_program_changes_its_universe(folder: &Path) -> Result<String, String> {
    let mut settings = settings(folder, 4)?;
    settings.universes.truncate(1);
    let world = Ports::new(&settings)?;
    let mut players = Players::default();
    let mut depot = Depot::default();
    let stops = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let (settings, world, stops, depot) = (&settings, &world, &stops, &mut depot);
        let say = |what: &str| eprintln!("{what}");
        let directory = scope.spawn(move || run::directory(settings, stops, &say));
        let server =
            scope.spawn(move || run::universe_with(settings, world, 0, depot, stops, &say));
        // The four ships of the port and the one of the program.
        let sees = |players: &[Player]| players[0].sees() == (5, 1);
        let played = (players.join(settings.universes[0].address, 1))
            .and_then(|()| players.until("the player sees the ship", 60, |_, _| {}, sees));
        stops.store(true, Ordering::Relaxed);
        for thread in [server, directory] {
            thread.join().map_err(|_| "a process panicked")??;
        }
        played
    })?;
    if !depot.out_of_order.is_empty() || depot.last <= depot.first {
        return Err(format!(
            "the program heard of the ticks {} to {}, and these came in a wrong order: {:?}",
            depot.first, depot.last, depot.out_of_order
        ));
    }
    if depot.came.len() != 1 || depot.hull != Some(HULL) || !depot.refused.is_empty() {
        return Err(format!(
            "the ships {:?} came with the hull {:?}, and these orders were refused: {:?}",
            depot.came, depot.hull, depot.refused
        ));
    }
    let replayed = replay_all(&settings, &world)?;
    Ok(format!(
        "the program heard of {} ticks without a gap, and its ship came. {replayed}",
        depot.last - depot.first + 1
    ))
}
