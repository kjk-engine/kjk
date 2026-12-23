//! Experiment E23: every player's character is in a place of its own, and one
//! host steps all of these places (`kjk net places`).

use std::thread;
use std::time::{Duration, Instant};

use collision::UNIT;
use net::session::msg::Message;
use net::session::probes::conditions;
use sim::action::{Action, ArenaOrder, CheatOrder};
use sim::cheats::Rule;
use sim::combat::Fighter;
use sim::interest::AddedInterest;
use sim::module::{ObjectKind, Placement};
use sim::script::dialogue::Pick;
use sim::{CellId, Level, Seat, Snapshot, Universe, WorldConfig, buttons};

use super::rig::{Planned, Rig, Setup, change_world};
use super::times::{Times, times};

/// How far two places are apart in the universe, in sim units along x.
const APART: i32 = 40_000;
/// How often the players act, in seconds.
const ACTS_EVERY: f64 = 0.1;
/// The seconds before the measurement, in which the places fill.
const FILLS: f64 = 10.0;

/// How the places are played.
pub struct Plan {
    /// Each place has at least so many characters that are alive. The players
    /// call up more creatures of the place's own kinds, which attack them.
    pub characters: usize,
    /// How long the session is measured.
    pub seconds: f64,
    /// The threads that step the cells. None: as many as the game uses.
    pub threads: Option<usize>,
    /// Each tick begins when it would in a game, and not right after the one
    /// before it.
    pub at_real_speed: bool,
}

/// A place at the end of the session.
pub struct Place {
    pub alive: usize,
    pub fighting: usize,
    pub entities: usize,
}

/// What the host took, in microseconds.
pub struct PlacesTime {
    pub places: Vec<Place>,
    pub ticks: usize,
    pub step: Times,
    /// The search for what each player needs.
    pub interest: Times,
    /// Both of them, and the slowest one.
    pub tick: Times,
    pub slowest: f64,
    pub over_8_ms: usize,
    /// The encoding of one send to one player.
    pub encode: Times,
    /// How far the session was behind the real time at most.
    pub behind: Duration,
    pub faults: Vec<String>,
}

/// Plays a session with one player in each of `levels`, which are modules of
/// one game.
pub fn places(levels: &[Level], plan: &Plan) -> PlacesTime {
    let seats = levels.len() as u8;
    let mut rig = apart(levels);
    if let Some(threads) = plan.threads {
        rig.change(|universe| universe.set_threads(threads));
    }
    // It is for all cells, so it does not go to the cell of the player.
    let everybody_may = Action::Cheat(CheatOrder::Policy(Rule::All));
    rig.guests[0].client.send(&Message::Action(everybody_may));
    rig.run(0.5);
    for guest in &mut rig.guests {
        guest.client.act(Action::Arena(ArenaOrder::God));
        guest.held.buttons = buttons::ATTACK;
    }
    let foes: Vec<Vec<&str>> = levels.iter().map(creatures).collect();
    let play = |rig: &mut Rig, seconds: f64| {
        let begun = (Instant::now(), rig.now);
        let mut behind = Duration::ZERO;
        for turn in 0..(seconds / ACTS_EVERY) as usize {
            for (seat, foes) in (0..).zip(&foes) {
                act(rig, seat, foes, turn, plan.characters);
            }
            rig.until(ACTS_EVERY, |rig| {
                let due = Duration::from_micros(rig.now.since(begun.1));
                let since = begun.0.elapsed();
                behind = behind.max(since.saturating_sub(due));
                if plan.at_real_speed {
                    thread::sleep(due.saturating_sub(since));
                }
                false
            });
        }
        behind
    };
    play(&mut rig, FILLS);
    rig.took.clear();
    rig.jobs.clear();
    let behind = play(&mut rig, plan.seconds);
    let both = || (rig.took.iter()).map(|took| (took.step_us + took.view_us) as f64);
    PlacesTime {
        places: (0..seats).map(|seat| place(&rig, seat)).collect(),
        ticks: rig.took.len(),
        step: times(rig.took.iter().map(|took| took.step_us as f64)),
        interest: times(rig.took.iter().map(|took| took.view_us as f64)),
        tick: times(both()),
        slowest: both().fold(0.0, f64::max),
        over_8_ms: both().filter(|us| *us > 8_000.0).count(),
        encode: times(rig.jobs.iter().map(|(_, us)| *us)),
        behind,
        faults: rig.faults(),
    }
}

/// The place of the player in `seat`.
fn cell_of(seat: u8) -> CellId {
    CellId(seat.into())
}

/// A session in which every player's character stands at the entry of a place of
/// its own.
fn apart(levels: &[Level]) -> Rig {
    let seats = levels.len() as u8;
    let cells = (0..seats).zip(levels).map(|(seat, level)| Planned {
        id: cell_of(seat),
        wanderers: 0,
        from: 0,
        level: level.clone(),
        begins: APART * i32::from(seat),
        ship: None,
    });
    // The clients load their places before the characters are in them.
    let windows = (1..seats).map(|seat| (Seat(seat), vec![cell_of(seat)]));
    let setup = Setup {
        seats,
        link: conditions(40, 5, 0, 0),
        cells: cells.collect(),
        portals: Vec::new(),
        added: AddedInterest {
            windows: windows.collect(),
            ..AddedInterest::default()
        },
        moves: Vec::new(),
        sheet: WorldConfig::one_seat().sheet,
        room: usize::MAX,
    };
    let mut rig = Rig::new(setup, |_| {});
    rig.compares = false;
    rig.gather(levels.len());
    // The host sends differences to a keyframe before the client has it.
    for guest in &mut rig.guests {
        guest.client.cells.errors.remove("no baseline");
    }
    for seat in 1..seats {
        rig.wait_live(seat, cell_of(seat));
    }
    rig.change(|universe| {
        for (seat, level) in (0..seats).zip(levels).skip(1) {
            enter(universe, seat, level);
        }
    });
    rig.add_interest(AddedInterest::default());
    rig
}

/// Moves the character of `seat` from the first cell to the entry of its place.
fn enter(universe: &mut Universe, seat: u8, level: &Level) {
    let first = universe.cell_mut(CellId::ROOT).expect("it is active");
    let body = first.snapshot().body(Seat(seat)).expect("it plays").id;
    assert!(universe.rehome_entity(body, CellId::ROOT, cell_of(seat)));
    let entry = level.module().expect("a module").entry.position;
    change_world(universe, cell_of(seat), |world| {
        let mut entities = world.entities.iter_mut();
        let body = entities.find(|one| one.id == body);
        let player = body.and_then(|body| body.player.as_mut());
        player.expect("it came").origin = entry.map(|metres| metres / UNIT);
    });
}

/// The kinds of creatures that a module has.
fn creatures(level: &Level) -> Vec<&str> {
    let placements = &level.module().expect("a module").placements;
    let templates = placements.iter().filter_map(|placement| match placement {
        Placement::Template { template, .. } => Some(template.as_str()),
        Placement::Own(object) => {
            (object.kind == ObjectKind::Creature).then_some(object.template.as_str())
        }
    });
    templates.collect()
}

/// What the player in `seat` does besides fighting: it goes through every
/// conversation, and calls up a creature while its place has too few.
fn act(rig: &mut Rig, seat: u8, foes: &[&str], turn: usize, characters: usize) {
    let alive = place(rig, seat).alive;
    let client = &mut rig.guests[usize::from(seat)].client;
    if turn.is_multiple_of(5) {
        client.act(Action::DialogPick(Pick::Skip));
        client.act(Action::DialogPick(Pick::Reply(0)));
    }
    if let Some(foe) = foes.get(turn % foes.len().max(1))
        && alive < characters
    {
        client.act(Action::Arena(ArenaOrder::Spawn((*foe).into())));
    }
}

/// The place of the player in `seat` now.
fn place(rig: &Rig, seat: u8) -> Place {
    let count = |is: &dyn Fn(&Snapshot, &Fighter) -> bool| {
        rig.world(cell_of(seat)).map_or(0, |world| {
            let fighters = world.entities.iter().filter_map(|one| one.fighter.as_ref());
            fighters.filter(|fighter| is(world, fighter)).count()
        })
    };
    Place {
        alive: count(&|_, fighter| fighter.alive()),
        fighting: count(&|world, fighter| fighter.alive() && fighter.combat_until > world.time_ms),
        entities: (rig.world(cell_of(seat))).map_or(0, |world| world.entities.len()),
    }
}
