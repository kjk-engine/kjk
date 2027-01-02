//! A game whose players are all alone and as far apart as they can be.
//!
//! Each player has a ship, and every ship is in open space of its own. All players leave their
//! seats and stand in the rooms of their ships. A game with 64 players then runs 128 cells, which
//! are the space around each ship and the room inside each ship. The number of cells that a game
//! can have at once follows from its seats (`sim_core::cells_for`), so there is a place for
//! everybody.
//!
//! A server can also have fewer cells than its players need. The ships with players then get
//! their rooms first ([`players_come_first`]).
//!
//! The program `alone` in `examples` measures how long the ticks of such a game take. It can add
//! areas with people for each player, as they run behind the doors of ships that are docked. It can
//! also add a campaign that has gone on for long. Every cell has a copy of the campaign, and a
//! change in one cell goes to all others.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use sim::action::{Action, CheatOrder, HostOrder};
use sim::interest::{AddedInterest, Doors};
use sim::inventory::{Catalog, Item};
use sim::probe::check;
use sim::script::State;
use sim::wire::{Reader, Writer};
use sim::{
    Command, Level, Seat, StepReason, TickInput, Universe, UniverseHead, UniverseLoadPolicy,
    WorldConfig, buttons, cells_for,
};
use sim_core::universe::{CellFrame, FrameMotion};
use sim_core::{CellId, InternId, SimId};

use crate::battle::spread;
use crate::docks::Voyage;
use crate::guns::put_as;
use crate::rooms::{drive_in, empty_space, ships_with_rooms};
use crate::{CELL as SPACE, COURIER, Drive, TICK_MS, TICKS_A_SECOND};

/// The players of the check. No game can have more.
pub const PLAYERS: u8 = sim::MAX_SEATS;

/// How far apart two ships are, in metres. Ships so far from each other are never in one cell.
const APART_M: f32 = 45_000.0;
/// The ships are in a block with so many of them along each side.
const SIDE: u8 = 4;

/// The cells of the areas for the players have the numbers from here on.
const FIRST_AREA: u32 = 1_000;

/// Where the ship of the player `nth` is, from the middle of the block, in metres.
fn place(nth: u8) -> [f32; 3] {
    let along = [nth % SIDE, nth / SIDE % SIDE, nth / SIDE / SIDE];
    along.map(|along| (f32::from(along) - f32::from(SIDE - 1) / 2.0) * APART_M)
}

/// Puts the player `seat` into the first seat of `ship`.
pub(crate) fn sits_in(drive: &mut Drive, seat: Seat, ship: SimId) -> Result<(), String> {
    let body = drive.snapshot()?.body(seat).map(|body| body.id);
    let sit = HostOrder::Seat {
        who: body.ok_or("a player is gone")?,
        craft: ship,
        seat: InternId::NONE,
    };
    let mut input = TickInput::default();
    input.act(seat, Action::Host(Box::new(sit)).in_cell(SPACE));
    drive.tick(&input);
    Ok(())
}

/// A game in which each player is in a ship of their own.
struct Alone {
    drive: Drive,
    players: u8,
    ships: Vec<SimId>,
}

impl Alone {
    /// All players stand in the rooms of their ships, when there are enough cells for it. At most
    /// `most` cells can be active.
    fn new(players: u8, most: u16) -> Result<Self, String> {
        // Every game has scripts, and a cell runs them in each tick.
        let scripts = sim::probe::library_of([], Catalog::new([]));
        let area = empty_space()?.with_module(crate::empty_module()?);
        let space = area.with_scripts(scripts).as_open_space();
        let mut drive = drive_in(&space, most, players)?;
        let mut ships = Vec::new();
        for nth in 0..players {
            let ship = put_as(&mut drive, COURIER, place(nth), (0.0, [0.0; 3]), |_| {})?;
            sits_in(&mut drive, Seat(nth), ship)?;
            ships.push(ship);
        }
        drive.universe.set_space_lives(true);
        let mut alone = Self {
            drive,
            players,
            ships,
        };
        // The ships are in one cell first, and they part after this time.
        let rules = rules::RuleBook::defaults();
        alone.waits(rules.space.cells.split_after_ms / 1_000 + 4);
        alone.everybody(buttons::USE, 5);
        alone.waits(4);
        Ok(alone)
    }

    /// All players press `buttons` for so many ticks.
    fn everybody(&mut self, buttons: u16, ticks: u64) {
        let input = self.presses(Command {
            buttons,
            ..Command::default()
        });
        for _ in 0..ticks {
            self.drive.tick(&input);
        }
    }

    fn presses(&self, command: Command) -> TickInput {
        let mut input = TickInput::default();
        for seat in (0..self.players).map(Seat) {
            input.insert(seat, command);
        }
        input
    }

    fn waits(&mut self, seconds: u64) {
        self.everybody(0, seconds * TICKS_A_SECOND);
    }

    /// How many players stand in the room of their own ship.
    fn standing(&self) -> usize {
        let universe = &self.drive.universe;
        let is_in = |seat, ship| {
            let home = universe.seat_cell(seat);
            let frame = home.and_then(|home| universe.frames().get(&home));
            frame.is_some_and(|frame| {
                matches!(frame.motion, FrameMotion::Anchored { entity, .. } if entity == ship)
            })
        };
        let own = (0..self.players).map(Seat).zip(&self.ships);
        own.filter(|(seat, ship)| is_in(*seat, **ship)).count()
    }

    /// The game goes on as one with this `campaign`.
    fn has_a_past(&mut self, campaign: Campaign) -> Result<(), String> {
        if campaign.variables + campaign.items == 0 {
            return Ok(());
        }
        let universe = &mut self.drive.universe;
        let mut head = universe.to_head();
        campaign.put_into(&mut head, self.players)?;
        let levels: BTreeMap<CellId, Level> = (universe.active_cell_ids().into_iter())
            .filter_map(|cell| Some((cell, universe.cell(cell)?.sim().level().clone())))
            .collect();
        let space = self.drive.level.clone();
        let level = |cell| levels.get(&cell).unwrap_or(&space).clone();
        let loaded = Universe::from_head(&head, level, UniverseLoadPolicy::default());
        self.drive.universe = loaded.map_err(|error| error.to_string())?.universe;
        let mut input = TickInput::default();
        let all = CheatOrder::Policy(sim::cheats::Rule::All);
        input.act(Seat(0), Action::Cheat(all));
        self.drive.tick(&input);
        Ok(())
    }

    /// Adds `each` areas with `people` who walk about for each player.
    fn add_areas(&mut self, each: u32, people: u32) -> Result<(), String> {
        let arena = Level::arena().with_stage_plugins(combat_builtin::stage_plugins());
        let config = WorldConfig {
            wanderers: people,
            ..WorldConfig::one_seat()
        };
        for nth in 0..each * u32::from(self.players) {
            let cell = CellId(FIRST_AREA + nth);
            let frame = CellFrame::at_units(cell, [0; 3]);
            let universe = &mut self.drive.universe;
            universe.activate_cell(cell, frame, arena.clone(), config)?;
        }
        Ok(())
    }
}

/// What the campaign of a long game has.
#[derive(Debug, Clone, Copy)]
pub struct Campaign {
    /// So many variables of scripts.
    pub variables: u32,
    /// So many items for each player.
    pub items: u32,
    /// A player gets a credit after so many ticks. With 0 nobody gets any.
    pub credit_every: u64,
}

impl Campaign {
    /// A new game.
    pub const NEW: Self = Self {
        variables: 0,
        items: 0,
        credit_every: 0,
    };
    /// A game with the variables of all of KOTOR and full packs. In every second tick somebody
    /// gets something.
    pub const LONG: Self = Self {
        variables: 1_000,
        items: 60,
        credit_every: 2,
    };

    /// Puts the variables and the items into a saved game.
    fn put_into(self, head: &mut UniverseHead, players: u8) -> Result<(), String> {
        let mut read = Reader::new("campaign", &head.campaign_scripts_bytes);
        let mut state = State::decode(&mut read).map_err(|error| error.to_string())?;
        for nth in 0..self.variables {
            state.numbers.insert(format!("variable_{nth}"), 1);
        }
        for nth in 0..self.items * u32::from(players) {
            let item = Item {
                template: format!("g_i_item{:03}", nth % self.items),
                holder: FIRST_HOLDER + nth / self.items,
                slot: None,
                stack: 1,
                charges: 0,
                droppable: true,
                plot: false,
                identified: true,
                infinite: false,
                non_equippable: false,
                upgrades: 0,
                fitted: Vec::new(),
            };
            state.items.insert(FIRST_ITEM + nth, item);
        }
        let mut bytes = Writer::default();
        state.encode(&mut bytes);
        head.campaign_scripts_bytes = bytes.0;
        Ok(())
    }
}

/// The items belong to numbers that no character has.
const FIRST_HOLDER: u32 = 3_000_000;
const FIRST_ITEM: u32 = 4_000_000;

/// 64 players fly to 64 places and stand up. Everybody has a room, although the game has a limit
/// for its cells. The limit follows from the number of seats.
pub fn everybody_has_a_place() -> Result<String, String> {
    let most = cells_for(PLAYERS);
    let alone = Alone::new(PLAYERS, most)?;
    let universe = &alone.drive.universe;
    let players = usize::from(PLAYERS);
    let (standing, rooms) = (alone.standing(), universe.rooms().len());
    let active = universe.active_cell_ids().len();
    check(
        standing == players && rooms == players && active == 2 * players,
        format!(
            "{standing} of {players} players stand in the rooms of their ships. {active} cells run, {rooms} of them are rooms, and {most} can run"
        ),
    )
}

/// A game can have only two rooms. One player sits in a ship that is docked at a station, and both
/// have a room. Then another player takes the helm of a ship nearby. This ship gets the room of
/// the station, because no player is in the station. A server that loads the game later has more
/// cells. The station then has a room again.
pub fn players_come_first() -> Result<String, String> {
    const FEW: u16 = 5;
    let space = empty_space()?;
    let mut voyage = Voyage::from_drive(drive_in(&space, FEW, 2)?, 3.0, 0.0)?;
    voyage.dock()?;
    let (ship, station, mut drive) = (voyage.drive.craft, voyage.station, voyage.drive);
    drive.universe.set_space_lives(true);
    let waits = |drive: &mut Drive| {
        for _ in 0..3 * TICKS_A_SECOND {
            drive.tick(&TickInput::default());
        }
        ships_with_rooms(&drive.universe)
    };
    let docked = waits(&mut drive);
    let other = put_as(&mut drive, COURIER, [400.0; 3], (0.0, [0.0; 3]), |_| {})?;
    sits_in(&mut drive, Seat(1), other)?;
    let few = waits(&mut drive);

    let head = drive.universe.to_head();
    let level = |_| space.clone();
    let loaded = Universe::from_head(&head, level, UniverseLoadPolicy::default());
    drive.universe = loaded.map_err(|error| error.to_string())?.universe;
    let before = drive.universe.mode().max_active_cells();
    (drive.universe.set_most_cells(cells_for(2))).map_err(|error| error.to_string())?;
    let after = drive.universe.mode().max_active_cells();
    let many = waits(&mut drive);
    check(
        docked == [ship, station].into()
            && few == [ship, other].into()
            && many == [ship, station, other].into()
            && (before, after) == (FEW, cells_for(2)),
        format!(
            "with {before} cells the rooms are in {docked:?}, and in {few:?} after the other player came. With {after} cells they are in {many:?}. The players have the ships {ship:?} and {other:?}, and the station is {station:?}"
        ),
    )
}

/// What is measured.
#[derive(Debug, Clone, Copy)]
pub struct Setup {
    pub players: u8,
    pub seconds: u64,
    /// So many areas run for each player, and so many people walk about in each of them.
    pub areas: u32,
    pub people: u32,
    pub campaign: Campaign,
    /// The threads that step the cells. Without it as many as the game uses.
    pub threads: Option<usize>,
}

/// How long the ticks took, in milliseconds.
#[derive(Debug, Clone)]
pub struct Measured {
    pub cells: usize,
    pub standing: usize,
    /// The mean, the middle one and the slowest 1% of the ticks. A tick has the snapshots of all
    /// cells and their hash.
    pub ticks: [f64; 3],
    /// The search for what each player is sent, which is done every eighth tick.
    pub interest: [f64; 3],
}

/// All players walk about in their rooms for some seconds.
pub fn measure(setup: Setup) -> Result<Measured, String> {
    let most = cells_for(setup.players);
    let mut alone = Alone::new(setup.players, most)?;
    alone.add_areas(setup.areas, setup.people)?;
    alone.has_a_past(setup.campaign)?;
    if let Some(threads) = setup.threads {
        alone.drive.universe.set_threads(threads);
    }
    alone.waits(2);
    let (mut ticks, mut interest) = (Vec::new(), Vec::new());
    let added = AddedInterest::default();
    for nth in 0..setup.seconds * TICKS_A_SECOND {
        // They walk two seconds in one direction and two seconds in the other.
        let forward = if (nth / (2 * TICKS_A_SECOND)).is_multiple_of(2) {
            127
        } else {
            -127
        };
        let mut input = alone.presses(Command {
            forward,
            ..Command::default()
        });
        let every = setup.campaign.credit_every;
        if every > 0 && nth.is_multiple_of(every) {
            let seat = Seat((nth / every % u64::from(setup.players)) as u8);
            input.act(seat, Action::Cheat(CheatOrder::Credits(1)));
        }
        let drive = &mut alone.drive;
        drive.tick += 1;
        let before = Instant::now();
        let step = (drive.universe).step(drive.tick, &input, TICK_MS, StepReason::Authority);
        std::hint::black_box(step.universe_hash());
        ticks.push(before.elapsed().as_secs_f64() * 1_000.0);
        if nth % 8 == 0 {
            let before = Instant::now();
            let doors = Doors::of(&drive.universe);
            let cells: BTreeSet<CellId> = (0..setup.players)
                .map(|seat| doors.interest(Seat(seat), &step.snapshots, &added))
                .flat_map(|seat| seat.cells.into_iter().map(|cell| cell.cell))
                .collect();
            std::hint::black_box(cells);
            interest.push(before.elapsed().as_secs_f64() * 1_000.0);
        }
    }
    let gets = match setup.campaign.credit_every {
        0 => 0,
        every => ticks.len().div_ceil(every as usize),
    };
    let got = alone.drive.universe.campaign().scripts.gold;
    if usize::try_from(got) != Ok(gets) {
        return Err(format!("the players got {got} of {gets} credits"));
    }
    for times in [&mut ticks, &mut interest] {
        times.sort_by(f64::total_cmp);
    }
    Ok(Measured {
        cells: alone.drive.universe.active_cell_ids().len(),
        standing: alone.standing(),
        ticks: spread(&ticks),
        interest: spread(&interest),
    })
}
