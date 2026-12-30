//! The program of a project: a part that looks at its universe after each tick
//! ([`crate::Program`]), and a crate that takes part in the simulation ([`crate::engine`]).

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use server_port::cells::FIRST;
use sim::action::HostOrder;
use sim::interest::AddedInterest;
use sim::{Register, Seat, SimId, Snapshot};
use sim_core::{CraftPos, InternId, PartInstanceId};
use universe_host::Landed;

use super::{Player, Players, replay_all, settings};
use crate::{Mods, Ports, Program, Running, Settings, World as _, engine, ports, run};

/// The number that the program has for its ship.
const KEY: u32 = 7;
/// The hull of the ship that the program puts into the port.
const HULL: i32 = 11;
/// The player who does not see the ship later.
const PLAYER: Seat = Seat(0);

/// What the check asks of the program, and what the program has found out.
#[derive(Default)]
struct Desk {
    hides: AtomicBool,
    /// The new ship, when the program has heard of it. The first ship of the port is 0.
    ship: Mutex<Option<SimId>>,
    /// The hull of the ship in a finished tick.
    hull: Mutex<Option<i32>>,
    /// How many ticks the program was told, and which one was the last.
    told: AtomicU64,
    last: AtomicU64,
    /// How often a tick was not the one right after the last one.
    gaps: AtomicU64,
    /// The tick of the universe when the program read all of it.
    read: AtomicU64,
    /// Whether the program was told that the universe stops.
    has_ended: AtomicBool,
}

impl Desk {
    fn ship(&self) -> Option<SimId> {
        *self.ship.lock().expect("the check has not panicked")
    }
}

/// Puts one more ship into the port when somebody has come, and hides it when the check asks.
struct Yard {
    desk: Arc<Desk>,
    /// Where the ship stands.
    at: CraftPos,
    has_ordered: bool,
    has_hidden: bool,
}

impl Yard {
    /// The order for a ship like the first one of the port, with a damaged hull.
    fn order(&self, port: &Snapshot) -> Option<HostOrder> {
        let (_, like) = port.crafts.iter().find(|(_, craft)| craft.body.is_some())?;
        let mut new = like.clone();
        new.body.as_mut()?.body.pos = self.at;
        let systems = new.systems.as_mut()?;
        systems.hull = HULL;
        for part in &mut systems.parts {
            part.instance = PartInstanceId::default();
        }
        Some(HostOrder::craft(KEY, &new))
    }

    fn hear(&self, tick: &Landed) {
        let key = KEY.to_string();
        for event in &tick.events {
            let facts = String::from_utf8_lossy(&event.payload);
            let is_ours = facts.contains(&key) && facts.contains("Host");
            if let ("vehicle.created", true, Some(ship)) =
                (event.topic.as_str(), is_ours, event.actors[0])
            {
                *self.desk.ship.lock().expect("the check has not panicked") = Some(ship);
            }
        }
        self.desk.told.fetch_add(1, Ordering::Relaxed);
        let last = self.desk.last.swap(tick.tick, Ordering::Relaxed);
        if last > 0 && tick.tick != last + 1 {
            self.desk.gaps.fetch_add(1, Ordering::Relaxed);
        }
    }
}

impl Program for Yard {
    fn after(&mut self, landed: &[Landed], run: &mut Running<'_>) {
        let desk = Arc::clone(&self.desk);
        for tick in landed {
            self.hear(tick);
            let Some(port) = tick.stepped.step.snapshots.get(&FIRST) else {
                continue;
            };
            if !self.has_ordered
                && port.body(PLAYER).is_some()
                && let Some(order) = self.order(port)
            {
                self.has_ordered = true;
                run.order(Some(FIRST), order);
            }
            let ship = desk.ship();
            let new = port.crafts.iter().find(|(id, _)| Some(*id) == ship);
            if let Some(systems) = new.and_then(|(_, craft)| craft.systems.as_ref()) {
                let mut hull = desk.hull.lock().expect("the check has not panicked");
                hull.get_or_insert(systems.hull);
            }
        }
        if desk.hides.load(Ordering::Relaxed)
            && !self.has_hidden
            && let Some(ship) = desk.ship()
        {
            self.has_hidden = true;
            run.set_interest(AddedInterest {
                hidden: BTreeMap::from([(PLAYER, Arc::new(BTreeSet::from([ship])))]),
                ..AddedInterest::default()
            });
            let tick = run.read(|universe| {
                let port = universe.cell(FIRST);
                port.map_or(0, |port| port.sim().tick())
            });
            desk.read.store(tick.unwrap_or(0), Ordering::Relaxed);
        }
    }

    fn end(&mut self, landed: &[Landed]) {
        landed.iter().for_each(|tick| self.hear(tick));
        self.desk.has_ended.store(true, Ordering::Relaxed);
    }
}

/// The program of a project puts a damaged ship into the port and hears which number it has. A
/// player sees the ship until the program hides it. The recordings replay without the program.
pub fn a_program_changes_its_universe(folder: &Path) -> Result<String, String> {
    let settings = settings(folder, 2)?;
    let desk = Arc::new(Desk::default());
    let at = CraftPos::from_metres(ports::ship_at(settings.ships).map(f64::from));
    let at = at.ok_or("the place of the ship is out of reach")?;
    let of_program = Arc::clone(&desk);
    let world = Ports::new(&settings)?.with_program(move |_| {
        Ok(Box::new(Yard {
            desk: Arc::clone(&of_program),
            at,
            has_ordered: false,
            has_hidden: false,
        }))
    });
    let stops = AtomicBool::new(false);
    let mut players = Players::default();
    let played = std::thread::scope(|scope| {
        let (settings, world, stops) = (&settings, &world, &stops);
        let say = |what: &str| eprintln!("{what}");
        let directory = scope.spawn(move || run::directory(settings, stops, &say));
        let server = scope.spawn(move || run::universe(settings, world, 0, stops, &say));
        let played = sees_and_does_not(&mut players, settings, &desk);
        stops.store(true, Ordering::Relaxed);
        for thread in [directory, server] {
            thread.join().map_err(|_| "a process panicked")??;
        }
        played
    })?;
    let hull = *desk.hull.lock().map_err(|why| why.to_string())?;
    if hull != Some(HULL) {
        return Err(format!("the program found the hull {hull:?} in the ticks"));
    }
    let number = |of: &AtomicU64| of.load(Ordering::Relaxed);
    let (told, last, read) = (number(&desk.told), number(&desk.last), number(&desk.read));
    if read == 0 || last <= read || !desk.has_ended.load(Ordering::Relaxed) {
        return Err(format!(
            "the program read the universe at the tick {read}, and was told {told} ticks until {last}"
        ));
    }
    let gaps = number(&desk.gaps);
    if gaps > 0 {
        return Err(format!(
            "the program was told {told} ticks until {last}, and {gaps} times some were left out"
        ));
    }
    let errors: Vec<_> = players.all.iter().flat_map(Player::errors).collect();
    if !errors.is_empty() {
        return Err(format!("{played}, wrong packets: {errors:?}"));
    }
    // The second universe did not run, so it has no recordings.
    let first = Settings {
        universes: settings.universes[..1].to_vec(),
        ..settings.clone()
    };
    let replayed = replay_all(&first, &world)?;
    Ok(format!(
        "{played}. The program was told {told} ticks without a gap. {replayed}"
    ))
}

fn sees_and_does_not(
    players: &mut Players,
    settings: &Settings,
    desk: &Desk,
) -> Result<String, String> {
    let ships = usize::from(settings.ships);
    players.join(settings.universes[0].address, 1)?;
    let came = players.until(
        "the player sees the ship of the program",
        60,
        |_, _| {},
        |players| players[0].sees() == (ships + 1, 1),
    )?;
    if desk.ship().is_none() {
        return Err("the program did not hear of its ship".to_string());
    }
    desk.hides.store(true, Ordering::Relaxed);
    let went = players.until(
        "the ship is hidden from the player",
        20,
        |_, _| {},
        |players| players[0].sees() == (ships, 1),
    )?;
    // The game goes on after the program read the universe.
    let before = players.all[0].progress().0;
    players.until(
        "the game goes on",
        20,
        |_, _| {},
        |players| players[0].progress().0 > before + 60,
    )?;
    Ok(format!(
        "the ship came after {came:.1} s, and was hidden {went:.1} s after the order"
    ))
}

/// A server has the crate `register` of a project, which has the version `own` and the star system
/// `system`. A game that does not have the crate cannot join, and it is told why.
pub fn a_server_has_the_crate_of_a_project(
    folder: &Path,
    register: Register,
    own: (&str, &str),
    system: &str,
) -> Result<String, String> {
    let settings = settings(folder, 2)?;
    let mods = Mods {
        engine: Some(engine(&[register]).map_err(|why| why.to_string())?),
        ..Mods::default()
    };
    let world = Ports::with_mods(&settings, mods)?;
    let level = world.level_of(0, FIRST, None, "")?;
    let versions = level.combat_modes().mode_versions();
    let own = (own.0.to_string(), own.1.to_string());
    let has_system = level.universe().system(InternId::of(system)).is_some();
    if !versions.contains(&own) || !has_system {
        return Err(format!(
            "the versions are {versions:?}, and the star system is there: {has_system}"
        ));
    }
    let stops = AtomicBool::new(false);
    let mut players = Players::default();
    let refused = std::thread::scope(|scope| {
        let (settings, world, stops) = (&settings, &world, &stops);
        let say = |what: &str| eprintln!("{what}");
        let directory = scope.spawn(move || run::directory(settings, stops, &say));
        let server = scope.spawn(move || run::universe(settings, world, 0, stops, &say));
        let refused = players
            .join(settings.universes[0].address, 1)
            .and_then(|()| {
                players.until(
                    "a game without the crate is refused",
                    30,
                    |_, _| {},
                    |players| !players[0].told.is_empty(),
                )
            });
        stops.store(true, Ordering::Relaxed);
        for thread in [directory, server] {
            thread.join().map_err(|_| "a process panicked")??;
        }
        refused
    })?;
    let told = &players.all[0].told;
    match told.contains(&own.0) && players.all[0].character().is_none() {
        true => Ok(format!(
            "the server has {own:?}. After {refused:.1} s the game was told: {told}"
        )),
        false => Err(format!("the game without the crate was told {told:?}")),
    }
}
