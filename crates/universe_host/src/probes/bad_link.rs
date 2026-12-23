//! Experiment E20 (`kjk net cells --only bad_link`): four players with a bad
//! connection fight in a module and on board a ship that flies above it.
//!
//! The players' packets need 125 ms in each direction, with 30 ms of jitter,
//! and 8% of them are lost in groups of 3. The first cell is a module with 12
//! creatures that attack. The second one is the inside of the ship, with 8 more
//! of them. Its place follows the ship's hull, which is in the first cell.
//!
//! The session is made of rounds. In each of them three players
//! - fight in the module for 30 seconds, while the ship flies away and comes
//!   back,
//! - go through the doorway of the docked ship,
//! - fight on board for 30 seconds, while the ship flies away and comes back,
//! - and go through the doorway back into the module.
//!
//! The fourth player stays on board and flies the synthetic craft of
//! experiment E3 (`craft`). The ship flies at 10 m/s in the first half of the
//! session, and at 300 m/s in the second.
//!
//! Nobody dies, so that everybody fights to the end.
//!
//! The corrections are compared with those of the same fights in the classic
//! form, in a session that has only the module.

use net::probes::Probes;
use net::session::probes::conditions;
use sim::combat::sheet::{Sheet, factions, flags};
use sim::{CellId, Command, Seat, Snapshot, buttons};

use super::corrections::{ALLOWED_M, Corrections, Sorted};
use super::craft;
use super::modules::{creature, module, plain};
use super::player::{Player, commands_of};
use super::players::wait_ready;
use super::rig::{Rig, Setup, Ship, begins, change_world};
use super::sessions::{A, B, DOOR};
use super::times::times;

/// How high the ship's hull hangs over the module's floor when it is docked, in
/// metres. Whatever is less than 15 m above the floor behind the doorway goes
/// through it (`Portal::passed`), and a hull would go into its own ship.
const HEIGHT: f32 = 16.0;
/// The player who flies.
const PILOT: u8 = 3;
const PLAYERS: u8 = 4;
/// How long a fight lasts, in seconds.
const FIGHT_S: f64 = 30.0;
/// The ship leaves when the players are away from its doorway, which nothing
/// closes. It turns after 12 seconds, and it is back after 12 more.
const LEAVE_S: f64 = 4.0;
const TURN_S: f64 = 16.0;
const DOCK_S: f64 = 28.0;
/// The players run to the other end of the fight after so many seconds.
const RUN_S: f64 = 2.0;
/// The creatures stand in the players' way to the doorway and knock them down.
/// After so many seconds everybody has to be through it.
const GO_S: f64 = 120.0;

/// Who is in the module and in the ship.
fn setup() -> Setup {
    let foe = |name: String, at: [f32; 3]| {
        let mut foe = creature(&name, 41, factions::HOSTILE_1, at);
        let sheet = foe.sheet.as_mut().expect("a creature that fights");
        sheet.flags |= flags::IMMORTAL;
        foe
    };
    // So many creatures in rows of 4, 2 m apart.
    let foes = |name: &'static str, count: u8, [x, y, z]: [f32; 3]| {
        let place = move |n: u8| [f32::from(n / 4), f32::from(n % 4)].map(|steps| steps * 2.0);
        let foe = move |n| {
            let [right, far] = place(n);
            foe(format!("{name} {n}"), [x + right, y + far, z])
        };
        (0..count).map(foe).collect()
    };
    // Where the creatures walk ends before the doorway, so they do not follow
    // the players into the other cell.
    let floor = |[left, right]: [f32; 2], z| ([left, -15.0], [right, 15.0], z);
    let raiders = foes("raider", 12, [-9.0, -3.0, 0.0]);
    let guards = foes("guard", 8, [6.0, 0.0, -HEIGHT]);
    let mut setup = Setup::row(PLAYERS, conditions(125, 30, 8, 3), &[(0, 0); 2]);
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
    setup.sheet = Sheet {
        flags: flags::IMMORTAL,
        ..Sheet::dev_jedi()
    };
    setup
}

/// What the ship does from now on.
#[derive(Clone, Copy)]
enum Flight {
    /// It flies upwards, in metres per second.
    Up(f32),
    /// It hangs where it began.
    Docked,
}

fn fly(rig: &mut Rig, flight: Flight) {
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
fn clear(cell: CellId) -> f32 {
    if cell == A { -330.0 } else { 330.0 }
}

/// The players who fight.
fn fighters(rig: &mut Rig) -> impl Iterator<Item = &mut Player> {
    rig.players.iter_mut().take(usize::from(PILOT))
}

/// The players fight in `cell`. A ship flies away with this speed and comes
/// back.
fn fight(rig: &mut Rig, cell: CellId, speed: Option<f32>) {
    let ends = [1.1, 1.6].map(|far| DOOR + far * clear(cell));
    for player in fighters(rig) {
        player.held.buttons = buttons::ATTACK;
    }
    let mut flights = speed.map_or(Vec::new(), |speed| {
        vec![
            (DOCK_S, Flight::Docked),
            (TURN_S, Flight::Up(-speed)),
            (LEAVE_S, Flight::Up(speed)),
        ]
    });
    for run in 0..(FIGHT_S / RUN_S) as usize {
        for (at, player) in fighters(rig).enumerate() {
            player.goal = Some(ends[(run + at) % 2]);
        }
        let since = run as f64 * RUN_S;
        if let Some((_, flight)) = flights.pop_if(|(from, _)| *from <= since) {
            fly(rig, flight);
        }
        rig.run(RUN_S);
    }
}

/// The players who fight go to `cell`, until they are clear of the doorway.
/// Returns how long it took.
fn go(rig: &mut Rig, cell: CellId) -> f64 {
    for player in fighters(rig) {
        player.held = Command::default();
        player.goal = Some(DOOR + 1.1 * clear(cell));
    }
    let is_clear = |rig: &Rig, seat| {
        let world = rig.world(cell).filter(|_| rig.home(seat) == Some(cell));
        let body = world.and_then(|world| world.body(Seat(seat)));
        body.is_some_and(|body| {
            let at = begins(cell) + body.position[0] / collision::UNIT;
            (at - DOOR) / clear(cell) >= 1.0
        })
    };
    let is_there = |rig: &Rig| (0..PILOT).all(|seat| is_clear(rig, seat));
    rig.until(GO_S, is_there).unwrap_or(GO_S)
}

/// How many creatures fight.
fn fighting(world: &Snapshot) -> usize {
    let creatures = world.entities.iter().filter(|one| one.object.is_some());
    let fighters = creatures.filter_map(|one| one.fighter.as_ref());
    fighters
        .filter(|fighter| fighter.combat_until > world.time_ms)
        .count()
}

/// Everything that is measured begins now.
fn begin(rig: &mut Rig) {
    for player in &mut rig.players {
        player.corrections = Corrections::default();
        player.log = Some(Vec::new());
        player.frames_us.clear();
    }
}

/// How many predictions of the players who fight were compared with the host,
/// and how many of them were wrong.
fn compared(rig: &Rig) -> [u64; 2] {
    let players = rig.players.iter().take(usize::from(PILOT));
    players.fold([0; 2], |sum, player| {
        let stats = player.client.stats();
        [sum[0] + stats.compared, sum[1] + stats.mismatches]
    })
}

/// The same fights in a session that has only the module. Returns the share of
/// the predictions that were wrong, in percent.
fn classic(probes: &mut Probes, fights: usize) -> f64 {
    let mut setup = setup();
    setup.cells.truncate(1);
    setup.portals.clear();
    let mut rig = Rig::new(setup, |_| {});
    rig.gather_players(PILOT.into(), &Player::config());
    begin(&mut rig);
    for _ in 0..fights {
        fight(&mut rig, A, None);
    }
    let [all, wrong] = compared(&rig);
    let is_classic = rig.players.iter().all(|one| one.client.cells().is_empty());
    let seen = (0..rig.players.len()).map(|at| format!("player {at}: {}", told(&rig, at)));
    let seen: Vec<String> = seen.collect();
    rig.end(
        probes,
        "a bad link in the classic form",
        "the same fight in a session with one cell",
        is_classic,
        &seen.join("; "),
    );
    100.0 * wrong as f64 / all.max(1) as f64
}

/// Plays so many rounds of the experiment, and at least two. Each of them is a
/// little longer than a minute.
pub fn bad_link(rounds: usize) -> Probes {
    let rounds = rounds.max(2);
    let mut probes = Probes::default();
    let mut rig = Rig::new(setup(), |_| {});
    rig.gather_players(PLAYERS.into(), &Player::config());
    for seat in 0..PLAYERS {
        wait_ready(&mut rig, seat, &[A, B]);
    }
    // The guards follow the pilot to the other end of the ship. Near the
    // doorway they would leave it.
    rig.walk(PILOT, B);
    *rig.goal_of(PILOT) = Some(begins(B) + 480.0);
    rig.run(5.0);
    rig.players[usize::from(PILOT)].flies = true;
    begin(&mut rig);

    let (begun, mut waited) = (rig.now, 0.0f64);
    let (mut fought, mut in_module) = (Vec::new(), [0; 2]);
    for round in 0..rounds {
        let speed = if 2 * round < rounds { 10.0 } else { 300.0 };
        for (here, there) in [(A, B), (B, A)] {
            let before = compared(&rig);
            fight(&mut rig, here, Some(speed));
            if here == A {
                let after = compared(&rig);
                in_module = std::array::from_fn(|at| in_module[at] + after[at] - before[at]);
            }
            fought.push(rig.world(here).map_or(0, |world| fighting(world)));
            waited = waited.max(go(&mut rig, there));
        }
    }
    report(&mut probes, &rig);
    let detail = format!(
        "{rounds} rounds in {:.1} minutes; at the end of the fights {fought:?} creatures fought; everybody was through the doorway after {waited:.1} s at most",
        rig.now.since(begun) as f64 / 60e6
    );
    rig.end(
        &mut probes,
        "a bad link",
        "nobody is removed, and every snapshot has the check that the host sent with it",
        waited < GO_S && fought.iter().all(|creatures| *creatures > 0),
        &detail,
    );

    let wrong = 100.0 * in_module[1] as f64 / in_module[0].max(1) as f64;
    let classic = classic(&mut probes, rounds);
    probes.check(
        "a bad link: wrong predictions in the fights in the module",
        "at most a quarter more than in the classic form",
        wrong <= 1.25 * classic,
        format!("{wrong:.1}% of the predictions, and {classic:.1}% in the classic form"),
    );
    probes
}

/// The corrections of a player, sorted.
fn sorted(rig: &Rig, at: usize) -> Sorted {
    let player = &rig.players[at];
    let made = commands_of(player.log.as_deref().unwrap_or(&[]));
    let used = rig.used_commands(Seat(at as u8));
    player.corrections.sorted(&made, &used)
}

/// The corrections of a player in words.
fn told(rig: &Rig, at: usize) -> String {
    let sorted = sorted(rig, at);
    let lists = [
        ("after a blow", sorted.struck),
        ("after a command that came too late", sorted.missed),
        ("next to somebody", sorted.close),
        ("others", sorted.others),
    ];
    let lists = lists.map(|(what, one)| {
        format!(
            "{} {what} ({} over 25 cm, at most {:.2} m)",
            one.times, one.large, one.metres
        )
    });
    format!("corrections: {}", lists.join(", "))
}

fn report(probes: &mut Probes, rig: &Rig) {
    for (at, player) in rig.players.iter().enumerate() {
        let stats = player.client.stats();
        let [median, slow] = times(player.frames_us.iter().copied());
        let longest = player
            .frames_us
            .iter()
            .fold(0.0f64, |most, us| most.max(*us));
        probes.check(
            &format!("a bad link: player {at}"),
            "no correction over 25 cm without a blow, a command that came too late, or somebody close",
            sorted(rig, at).others.metres < ALLOWED_M && player.ended.is_none(),
            format!(
                "{}; wrong predictions: {}; {} snapshots, {} keyframes; a frame took {median:.0} us in the median, {slow:.0} in the slowest 1% and {longest:.0} at most",
                told(rig, at), player.mismatches(), stats.rebuilt, stats.keyframes,
            ),
        );
    }
    let close = rig
        .players
        .iter()
        .map(|player| player.corrections.close_rows);
    let [all, old] = close.fold([0; 2], |sum, one| [sum[0] + one[0], sum[1] + one[1]]);
    probes.check(
        "a bad link: characters close to the player's own",
        "at most 5% of their states are old ones",
        all > 0 && f64::from(old) <= 0.05 * f64::from(all),
        format!("{old} of {all}"),
    );
    // The craft meets nobody, so a command that came too late is the only
    // reason for a correction.
    let log = rig.players[usize::from(PILOT)]
        .log
        .as_deref()
        .unwrap_or(&[]);
    let flown = craft::corrections(log, &rig.used_commands(Seat(PILOT)));
    probes.check(
        "a bad link: the craft of player 3",
        "a correction over 25 cm in fewer than 1% of the frames",
        !log.is_empty() && f64::from(flown.large) < 0.01 * log.len() as f64,
        format!(
            "{} corrections in {} frames, {} over 25 cm, {:.2} m at most",
            flown.times,
            log.len(),
            flown.large,
            flown.metres
        ),
    );
}
