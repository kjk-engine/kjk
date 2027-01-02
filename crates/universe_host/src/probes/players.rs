//! Sessions with the game's own client: how it takes cells into the player's
//! set, keeps them, and gives them up.

use collision::UNIT;
use net::netem::Conditions;
use net::probes::Probes;
use net::session::client::cells::Stage;
use net::session::probes::conditions;
use net::session::{ClientConfig, ClientEvent};
use sim::action::Action;
use sim::interest::AddedInterest;
use sim::{CellId, Kind, Seat, SimRng};

use super::Session;
use super::drawn::Seen;
use super::player::{Frame, Player};
use super::rig::{Rig, Saved, Setup, begins};
use super::sessions::{A, B, C, DOOR, two_and_one};
use super::times::times;

/// Every session of this file with its name.
pub const SESSIONS: &[Session] = &[
    ("the game's client takes and gives up cells", stages),
    ("the game's client joins in the cell form", joins),
    ("the game's client over a break and a cut", breaks),
    ("the game's client gets another module", installs),
    ("a save from open space", goes_on_in_space),
    ("a save from an area beside another cell", goes_on_beside),
    ("1,000 crossings with lost cells", crossings),
    ("two players on their own", on_their_own),
];

/// Waits until the client of each player has these cells, and no others, and
/// the host knows it.
pub fn wait_ready(rig: &mut Rig, seat: u8, cells: &[CellId]) -> f64 {
    let what = format!("player {seat} has the cells {cells:?}");
    rig.wait_for(&what, |rig| {
        let mut players = rig.players.iter();
        let is_it = |player: &&Player| player.client.seat() == Some(Seat(seat));
        let player = players.find(is_it).expect("it plays");
        let mut has: Vec<CellId> = player.client.cells().iter().map(|one| one.cell).collect();
        has.sort();
        has == cells
            && (cells.iter()).all(|cell| player.is_ready(*cell) && rig.is_live(seat, *cell))
    })
}

fn stages(probes: &mut Probes) {
    let begins = 1200;
    let mut setup = two_and_one(2, [6, 6, 4], AddedInterest::default());
    setup.cells[2].from = begins;
    let mut rig = Rig::new(setup, |_| {});
    rig.gather_players(2, &Player::config());
    let classic = rig.players.iter().all(|one| one.client.cells().is_empty());
    rig.players[1].load_us = 500_000;
    let took = [
        wait_ready(&mut rig, 0, &[A, B]),
        wait_ready(&mut rig, 1, &[A, B]),
    ];
    let keyframes: Vec<u64> = (rig.players.iter())
        .map(|player| player.client.stats().keyframes)
        .collect();
    let window = |cells: Vec<CellId>| AddedInterest {
        windows: [(Seat(0), cells)].into(),
        ..AddedInterest::default()
    };
    // The third cell is prepared before the host runs it.
    rig.add_interest(window(vec![C]));
    rig.wait_for("the third cell is prepared", |rig| {
        rig.players[0].cell(C).is_some()
    });
    let early = rig.players[0]
        .cell(C)
        .map(|view| (view.stage, rig.host.tick()));
    wait_ready(&mut rig, 0, &[A, B, C]);
    rig.add_interest(window(vec![]));
    wait_ready(&mut rig, 0, &[A, B]);
    let left =
        rig.players[0].count(|event| matches!(event, ClientEvent::CellLeft { cell } if *cell == C));
    rig.walk(1, B);
    rig.walk(0, B);
    rig.walk(1, A);
    rig.run(2.0);
    let homes = [0, 1].map(|at| rig.players[at].client.home_cell());
    let plays: Vec<String> = rig.players.iter().map(Player::mismatches).collect();
    rig.end(
        probes,
        "the game's client takes and gives up cells",
        "goes on from its snapshots of the classic form, gets one keyframe for each other cell, and tells the host when it has loaded it",
        classic
            && matches!(early, Some((Stage::Preparing, tick)) if tick < begins)
            && keyframes == [2, 2]
            && left == 1
            && homes == [Some(B), Some(A)],
        &format!("prepared: {early:?}; the cells were loaded after {took:.2?} s; {keyframes:?} keyframes; predictions that differ: {plays:?}"),
    );
}

fn joins(probes: &mut Probes) {
    let mut rig = Rig::new(two_and_one(3, [6, 6, 0], AddedInterest::default()), |_| {});
    rig.gather_players(2, &Player::config());
    wait_ready(&mut rig, 0, &[A, B]);
    rig.walk(0, B);
    let begun = rig.now;
    let third = rig.join_player(Player::config());
    rig.wait_for("the third player plays", |rig| {
        rig.players[third].client.predicted().is_some()
    });
    let took = rig.now.since(begun) as f64 / 1e6;
    let asked = rig.players[third].count(|event| matches!(event, ClientEvent::NeedLevel(_)));
    wait_ready(&mut rig, 2, &[A, B]);
    rig.walk(2, B);
    rig.players[third].client.act(Action::SwitchWeapons);
    rig.run(1.0);
    let dropped = rig.connection(2).map(|view| view.stats.actions_dropped);
    rig.end(
        probes,
        "the game's client joins in the cell form",
        "gets no level of the classic form, plays in the cell of its character, and its actions reach the host",
        asked == 0 && dropped == Some(0),
        &format!("played after {took:.2} s; {asked} levels of the classic form; actions dropped: {dropped:?}"),
    );
}

fn breaks(probes: &mut Probes) {
    let mut rig = Rig::new(two_and_one(2, [6, 6, 0], AddedInterest::default()), |_| {});
    rig.gather_players(2, &Player::config());
    for seat in 0..2 {
        wait_ready(&mut rig, seat, &[A, B]);
    }
    let mut shown = true;
    for round in 0..3 {
        rig.players[1].goal = Some(if round % 2 == 0 { 0.0 } else { 200.0 });
        rig.run(0.3);
        rig.players[0].client.act(Action::Break);
        let is_held = |player: &Player| !player.client.running();
        rig.wait_for("everybody holds", |rig| rig.players.iter().all(is_held));
        rig.run(0.5);
        let tick = rig.host.tick();
        // What the players see during the break is the host's last tick.
        shown &= rig.players.iter().all(|player| {
            let same =
                |snapshot: Option<&sim::Snapshot>| snapshot.map(|one| one.tick) == Some(tick);
            same(player.client.predicted()) && same(player.client.authority())
        });
        rig.players[0].client.act(Action::Resume);
        rig.wait_for("everybody goes on", |rig| {
            rig.players.iter().all(|player| player.client.running())
        });
        rig.run(0.5);
    }
    // The bases of the first player leave the ring while its link is cut.
    let before = rig.players[0].client.stats().keyframes;
    rig.players[0].line.cut = true;
    rig.run(3.0);
    rig.players[0].line.cut = false;
    let again = rig.wait_for("the first player is back", |rig| {
        let newest = rig.players[0].client.authority().map(|one| one.tick);
        newest.is_some_and(|tick| tick + 60 > rig.host.tick())
    });
    rig.run(1.0);
    let more = rig.players[0].client.stats().keyframes - before;
    rig.end(
        probes,
        "the game's client over a break and a cut",
        "shows the host's last tick during a break; after 3 seconds without packets it gets new keyframes within 2.5 seconds",
        shown && again < 2.5 && (1..=4).contains(&more),
        &format!("shown: {shown}; back after {again:.2} s with {more} keyframes"),
    );
}

fn installs(probes: &mut Probes) {
    let config = ClientConfig {
        rejoin_us: 0,
        ..Player::config()
    };
    let mut rig = Rig::new(two_and_one(2, [6, 6, 0], AddedInterest::default()), |_| {});
    rig.gather_players(2, &config);
    wait_ready(&mut rig, 0, &[A, B]);
    rig.walk(1, B);
    // The first one does not come.
    rig.begin_install();
    rig.run(1.0);
    let stood = rig.players.iter().all(|player| !player.client.running());
    rig.server.abandon_install(rig.now);
    rig.run(1.0);
    let went_on = rig.players.iter().all(|player| player.client.running());

    rig.begin_install();
    rig.run(0.5);
    let tick = rig.host.tick();
    let mut second = two_and_one(2, [6, 6, 0], AddedInterest::default());
    second.cells[0].level = sim::determinism::proving_ground();
    for cell in &mut second.cells[1..] {
        cell.from = tick + 500;
    }
    rig.install(second);
    let classic = rig.wait_for("everybody plays in the classic form", |rig| {
        rig.players.iter().all(|player| {
            player.client.running()
                && player.client.home_cell().is_none()
                && player.count(|event| matches!(event, ClientEvent::Installed { .. })) == 1
        })
    });
    rig.run(1.0);
    rig.end(
        probes,
        "the game's client gets another module",
        "an install that is abandoned changes nothing, and one that comes ends the cell form",
        stood && went_on,
        &format!("stood during the first: {stood}, went on after it: {went_on}; in the classic form after {classic:.2} s"),
    );
}

/// Two players in one module, whose host begins to load a save. The second cell never runs. The tick
/// after the last one is none in which the host looks anew at what its players need. It does that in
/// every eighth one.
fn before_a_save() -> Rig {
    let cells = [(6, 0), (0, u64::MAX)];
    let mut rig = Rig::new(Setup::row(2, conditions(40, 5, 0, 0), &cells), |_| {});
    rig.gather_players(2, &Player::config());
    let away = |rig: &Rig| rig.host.tick() % 8 == 2;
    while !away(&rig) {
        rig.run(0.001);
    }
    rig.begin_install();
    rig
}

/// The save was made in open space, beside a room with six creatures.
fn goes_on_in_space(probes: &mut Probes) {
    let area = sim::determinism::proving_ground();
    let mut rig = before_a_save();
    let mut second = Setup::row(2, rig.link, &[(0, 0), (6, 0)]);
    second.cells[0].level = area.as_open_space();
    rig.load(Saved {
        area: Some(area),
        ..second.saved(false)
    });
    let took = [0, 1].map(|seat| wait_ready(&mut rig, seat, &[A, B]));
    rig.run(2.0);
    let homes = [0, 1].map(|at| rig.players[at].client.home_cell());
    let in_space = rig.players.iter().all(|player| {
        let level = player.client.cell_level(A);
        level.is_some_and(sim::Level::is_open_space)
    });
    let ahead = rig.players.iter().all(|player| {
        let seat = player.client.seat().expect("it plays");
        let world = player.client.predicted();
        world.is_some_and(|world| world.body(seat).is_some())
    });
    rig.end(
        probes,
        "a save from open space",
        "every client is told what its cells are, begins in open space and plays there with the level of open space, not with that of the area that it loaded first",
        homes == [Some(A); 2] && in_space && ahead,
        &format!("in the cells {homes:?} after {took:.2?} s, with the level of open space: {in_space}, with the own character: {ahead}"),
    );
}

/// The save was made in an area, and another cell runs beside it from the first tick.
fn goes_on_beside(probes: &mut Probes) {
    let mut rig = before_a_save();
    let mut second = Setup::row(2, rig.link, &[(0, 0), (6, 0)]);
    second.cells[0].level = sim::determinism::proving_ground();
    // The characters of this module are far from the doorway.
    second.added.windows = [0, 1].map(|seat| (Seat(seat), vec![B])).into();
    rig.load(second.saved(true));
    let took = [0, 1].map(|seat| wait_ready(&mut rig, seat, &[A, B]));
    let homes = [0, 1].map(|at| rig.players[at].client.home_cell());
    rig.end(
        probes,
        "a save from an area beside another cell",
        "every client is told what its cells are, also when the players begin with several at once",
        homes == [Some(A); 2],
        &format!("in the cells {homes:?} after {took:.2?} s"),
    );
}

/// Each player looks from now on at everything in the first two cells besides
/// its own character.
pub fn watch_others(rig: &mut Rig) {
    let worlds = [A, B].map(|cell| rig.world(cell).cloned());
    for player in &mut rig.players {
        let own = Kind::Avatar(player.client.seat().expect("it plays"));
        let entities = worlds.iter().flatten().flat_map(|world| &world.entities);
        let others = entities.filter(|entity| entity.kind != own);
        player.drawn.watched = others.map(|entity| entity.id).collect();
    }
}

/// Everybody walks through the doorway again and again, and often the pieces of
/// one cell do not reach a player.
fn crossings(probes: &mut Probes) {
    let mut rig = Rig::new(two_and_one(6, [4, 4, 0], AddedInterest::default()), |_| {});
    rig.gather(4);
    rig.gather_players(2, &Player::config());
    for seat in 4..6 {
        wait_ready(&mut rig, seat, &[A, B]);
    }
    // In the classic form with more than 4 seats a creature can be shown at an
    // old place.
    rig.run(1.0);
    watch_others(&mut rig);
    // First every piece arrives that the link lets through.
    cross(&mut rig, 300, |_| {});
    let good = seen(&mut rig);
    let mut random = SimRng::new(6, 0);
    let mut left = [0; 2];
    cross(&mut rig, 1300, |players| {
        for (player, left) in players.iter_mut().zip(&mut left) {
            if *left == 0 && random.below(8) == 0 {
                *left = 1 + random.below(6);
                let cell = [A, B][random.below(2) as usize];
                player.client.lose_cell(Some(cell));
            } else if *left > 0 {
                *left -= 1;
                if *left == 0 {
                    player.client.lose_cell(None);
                }
            }
        }
    });
    let lost = seen(&mut rig);
    let crossings = rig.crossings;
    let smooth = good.iter().all(Seen::is_smooth);
    rig.end(
        probes,
        "1,000 crossings with lost cells",
        "every frame has each character and creature exactly once, and nothing jumps while no cell is lost for long",
        crossings >= 1300 && smooth,
        &format!("{crossings} crossings; without lost cells: {good:.3?}; with one cell lost for 0.1 to 0.6 s again and again: {lost:.3?}"),
    );
}

/// Two players walk to and fro through five cells, each on its own. The second
/// one has a slow disk, and a slow link that loses packets.
fn on_their_own(probes: &mut Probes) {
    const SECONDS: u32 = 90;
    /// The players stay for so many ticks at each end, until the cells that they
    /// came through have left their sets.
    const REST: u32 = 750;
    /// The first one gets a snapshot every 16 ms, and up to 10 ms of jitter.
    const MOST_FRAMES: usize = 4;
    let good = conditions(40, 5, 0, 0);
    let mut rig = Rig::new(Setup::row(2, good, &[(40, 0); 5]), |_| {});
    rig.gather_players(1, &Player::config());
    rig.link = Conditions {
        rate_bps: Some(1_000_000),
        ..conditions(125, 10, 5, 1)
    };
    rig.gather_players(1, &Player::config());
    rig.players[1].load_us = 500_000;
    for player in &mut rig.players {
        player.log = Some(Vec::new());
        player.frames_us.clear();
    }
    rig.took.clear();
    let (last, begun) = (CellId(4), rig.host.tick());
    let (mut goals, mut rested) = ([last; 2], [0; 2]);
    let (mut homes, mut crossings, mut waited) = ([A; 2], [0; 2], [0; 2]);
    for _ in 0..SECONDS * 125 {
        rig.run(0.008);
        for (at, seat) in [0, 1].into_iter().enumerate() {
            let home = rig.home(seat).expect("its character is in a cell");
            crossings[at] += u32::from(home != homes[at]);
            homes[at] = home;
            if home == goals[at] {
                rested[at] += 1;
            }
            if rested[at] == REST {
                rested[at] = 0;
                goals[at] = if home == A { last } else { A };
            }
            let goal = begins(goals[at]);
            *rig.goal_of(seat) = Some(goal);
            // Who is in the next doorway and still in the old cell waits there.
            let body = rig.world(home).and_then(|world| world.body(Seat(seat)));
            let along = body.map_or(0.0, |body| body.position[0] / UNIT);
            let is_there = along * (goal - begins(home)).signum() >= 105.0;
            waited[at] += u32::from(is_there);
        }
    }
    let made = rig.host.tick() - begun;
    let late = rig.players[0]
        .log
        .as_deref()
        .map_or(0, longest_without_news);
    let slow = [0, 1].map(|at| times(rig.players[at].frames_us.iter().copied())[1]);
    let left = rig.players.iter().any(|player| player.ended.is_some());
    let took = rig.times();
    rig.end(
        probes,
        "two players on their own, one with a slow disk and a slow link",
        "the host makes 125 ticks in a second, the first player gets every snapshot in time and never waits, and the second one waits in front of a doorway and stays in the game",
        made.abs_diff(u64::from(SECONDS) * 125) <= 1
            && late <= MOST_FRAMES
            && waited[0] == 0
            && waited[1] > 0
            && crossings.iter().all(|times| *times >= 20)
            && !left,
        &format!("{made} ticks in {SECONDS} s, {took}; went through a doorway {crossings:?} times and waited there for {waited:?} ticks; at most {late} frames of the first player without a newer snapshot; the slowest 1% of their frames took {slow:.0?} us"),
    );
}

/// The most frames in a row in which the client's newest snapshot stayed the
/// same.
fn longest_without_news(log: &[Frame]) -> usize {
    let same = log.chunk_by(|one, next| one.host == next.host);
    same.map(<[Frame]>::len).max().unwrap_or(0)
}

/// Everybody walks through the doorway and back until there were `crossings`.
/// `each` is called ten times in a second.
pub fn cross(rig: &mut Rig, crossings: u32, mut each: impl FnMut(&mut [Player])) {
    let until = rig.host.tick() + 40_000;
    while rig.crossings < crossings && rig.host.tick() < until {
        for seat in 0..rig.server.seats() {
            let side = if rig.home(seat) == Some(A) {
                40.0
            } else {
                -40.0
            };
            *rig.goal_of(seat) = Some(DOOR + side);
        }
        each(&mut rig.players);
        rig.run(0.1);
    }
}

/// What the players saw since the last call.
pub fn seen(rig: &mut Rig) -> Vec<Seen> {
    let players = rig.players.iter_mut();
    players
        .map(|player| std::mem::take(&mut player.drawn.seen))
        .collect()
}
