//! A ship that hangs above a module and flies. Its inside is the second cell of
//! a session, whose place follows the ship's hull. The hull is in the first cell.

use net::netem::Conditions;
use net::probes::Probes;
use net::session::probes::conditions;
use sim::{CellId, Seat};

use super::Session;
use super::drawn::Seen;
use super::modules::{NEUTRAL, group, immortal, module, plain};
use super::player::Player;
use super::players::{seen, wait_ready, watch_others};
use super::rig::{Rig, Setup, Ship, begins, change_world};
use super::sessions::{A, B, DOOR};

/// Every session of this file with its name.
pub const SESSIONS: &[Session] = &[("a ship that flies", flies)];

/// How high the ship's hull hangs over the module's floor when it is docked, in
/// metres. Whatever is less than 15 m above the floor behind the doorway goes
/// through it (`Portal::passed`), and a hull would go into its own ship.
const HEIGHT: f32 = 16.0;

/// A module with 12 creatures of `faction`, and a ship with 8 more of them.
pub fn module_and_ship(seats: u8, link: Conditions, faction: u8) -> Setup {
    // Where the creatures walk ends before the doorway, so they do not follow
    // the players into the other cell.
    let floor = |[left, right]: [f32; 2], z| ([left, -15.0], [right, 15.0], z);
    let raiders = group("raider", 12, faction, [-9.0, -3.0, 0.0]);
    let guards = group("guard", 8, faction, [6.0, 0.0, -HEIGHT]);
    let mut setup = Setup::row(seats, link, &[(0, 0); 2]);
    setup.cells[0].level = module(plain(0.0), "m_sand", floor([-15.0, 0.0], 0.0), raiders);
    let on_board = floor([1.0, 16.0], -HEIGHT);
    setup.cells[1].level = module(plain(-HEIGHT), "m_ship", on_board, guards);
    setup.cells[1].ship = Some(Ship {
        height: HEIGHT,
        hull: None,
    });
    // The doorway is at the feet of a character on both sides.
    let portal = &mut setup.portals[0];
    for corner in [&mut portal.b_to_a_min_units, &mut portal.b_to_a_max_units] {
        corner[2] -= HEIGHT / collision::UNIT;
    }
    setup.sheet = immortal();
    setup
}

/// What the ship does from now on.
#[derive(Clone, Copy)]
pub enum Flight {
    /// It flies upwards, in metres per second.
    Up(f32),
    /// It hangs where it began.
    Docked,
}

pub fn fly(rig: &mut Rig, flight: Flight) {
    let dock = begins(B);
    rig.change(|universe| {
        change_world(universe, A, |world| {
            let now = world.time_ms;
            let mut ships = (world.entities.iter_mut()).filter_map(|one| one.missile.as_mut());
            let hull = ships.next().expect("the ship is there");
            let (base, up) = match flight {
                Flight::Up(speed) => (hull.at(now), speed),
                Flight::Docked => ([dock, 0.0, HEIGHT / collision::UNIT], 0.0),
            };
            (hull.base, hull.from_ms) = (base, now);
            hull.velocity = [0.0, 0.0, up / collision::UNIT];
        });
        // A recording begins with the worlds as snapshots. Those lack where the
        // characters stood before, which the host needs for the blows of
        // players with a slow link. The ship's inside has to forget it too.
        change_world(universe, B, |_| {});
    });
}

/// How far from the doorway a character in `cell` is clear of it, in sim units
/// along x. A fight at the doorway takes characters from one cell into the
/// other, and up to 8 m behind it they still go through (`Portal::passed`).
/// Nothing closes the doorway of a ship that leaves, so somebody there would
/// come out under its floor.
pub fn clear(cell: CellId) -> f32 {
    if cell == A { -330.0 } else { 330.0 }
}

/// One player walks about below the ship, and another one on board. The ship
/// flies up, turns and comes back. Both players have a window, so each of them
/// sees the other cell also when its doorway is far away.
fn flies(probes: &mut Probes) {
    const STEP_S: f64 = 1.0;
    /// So long after a turn everybody has seen it.
    const TURN_S: f64 = 0.5;
    /// The time between two snapshots is 16 ms.
    const TWO_SNAPSHOTS_S: f64 = 0.032;
    let mut setup = module_and_ship(2, conditions(60, 5, 1, 1), NEUTRAL);
    setup.added.windows = [(Seat(0), vec![B]), (Seat(1), vec![A])].into();
    let mut rig = Rig::new(setup, |_| {});
    rig.gather_players(2, &Player::config());
    for seat in 0..2 {
        wait_ready(&mut rig, seat, &[A, B]);
    }
    rig.walk(1, B);
    let stroll = |rig: &mut Rig, steps: usize| {
        for step in 0..steps {
            let far = [1.1, 1.6][step % 2];
            for (seat, cell) in [(0, A), (1, B)] {
                *rig.goal_of(seat) = Some(DOOR + far * clear(cell));
            }
            rig.run(STEP_S);
        }
    };
    stroll(&mut rig, 5);
    watch_others(&mut rig);
    let mut flights = Vec::new();
    for speed in [10.0, 300.0] {
        for flight in [Flight::Up(speed), Flight::Up(-speed), Flight::Docked] {
            seen(&mut rig);
            fly(&mut rig, flight);
            rig.run(TURN_S);
            // The speed changed at once, between two snapshots.
            let turn = seen(&mut rig);
            stroll(&mut rig, 2);
            flights.push((speed, turn, seen(&mut rig)));
        }
    }
    let right = |(speed, turn, steady): &(f32, Vec<Seen>, Vec<Seen>)| {
        let most = f64::from(*speed) * TWO_SNAPSHOTS_S;
        turn.iter().all(|seen| seen.jump_m <= most) && steady.iter().all(Seen::is_smooth)
    };
    let jumps = |seen: &[Seen]| [seen[0].jump_m, seen[1].jump_m];
    let told = |(speed, turn, steady): &(f32, Vec<Seen>, Vec<Seen>)| {
        let (turn, steady) = (jumps(turn), jumps(steady));
        format!("{speed} m/s: {steady:.3?} m, and {turn:.2?} m in the turn before")
    };
    let homes = [0, 1].map(|seat| rig.home(seat));
    rig.end(
        probes,
        "a ship that flies",
        "from below and from on board, every frame has each character and creature once. None of them jumps, and in the moment in which the ship changes its speed none jumps farther than the ship flies between two snapshots and the next one",
        flights.iter().all(right) && homes == [Some(A), Some(B)],
        &format!(
            "the farthest jump that each of the two players saw: {:?}",
            flights.iter().map(told).collect::<Vec<_>>()
        ),
    );
}
