//! Experiment E21 (`kjk net cells --only hostile_cells`): an honest and a
//! hostile player in the same session.
//!
//! The session has three cells in a row, with a doorway between each two
//! neighbours. In the first two there are 4 creatures each that attack the
//! players. The third one has 6 more. The hostile player may not know of them,
//! so every one of them is hidden from it, wherever it goes.
//!
//! The honest player has the game's client and the bad connection of experiment
//! E20. It goes from cell to cell and fights. The hostile one has a connection
//! that loses nothing, and a [`Liar`]. In two of three sessions its character
//! goes from cell to cell too. In the third its client never reports the second
//! cell, and the character stands in the doorway while the creatures attack it.

use std::collections::{BTreeMap, BTreeSet};
use std::iter::zip;
use std::num::NonZero;
use std::ops::RangeInclusive;
use std::thread::available_parallelism;

use net::codec::{CELL_RING, SERVER_RING};
use net::link::MAX_WINDOW_BYTES;
use net::probes::Probes;
use net::session::cells_client::Loads;
use net::session::cells_msg::{MAX_CELLS, admit_without_cell};
use net::session::crossings::MAX_LISTED;
use net::session::msg::MAX_FRAGMENTS;
use net::session::probes::conditions;
use net::session::server::{MAX_CONTROL_QUEUE, MAX_WAITING_ACTIONS};
use sim::action::Action;
use sim::interest::AddedInterest;
use sim::{CellId, Seat, SimId, SnapshotHash, TickInput, buttons};

use super::corrections::{ALLOWED_M, Sorted, Worst};
use super::liar::{Liar, Lies, is_of_one_cell, late_kinds};
use super::modules::{FOES, group, immortal, module, plain};
use super::player::Player;
use super::players::wait_ready;
use super::rig::{Judged, Rig, Setup, begins};
use super::sessions::{A, B, C, DOOR, name_beside_rows};
use super::waits::is_about;
use super::{Session, in_pool};

/// How long each session of the experiment lasts, in seconds.
const SECONDS: f64 = 300.0;
/// The same for the short sessions, in which everybody goes its whole way once.
const SHORT_S: f64 = 40.0;
/// Where the honest player goes to, one after the other, and how long it has for
/// each, in seconds. The hostile player is two steps ahead.
const WAY: [CellId; 4] = [B, A, B, C];
const STEP_S: f64 = 10.0;
/// The hostile player joins again so many ticks after the host removed it.
const AWAY: u32 = 125;
/// The seats of the honest and of the hostile player.
const HONEST: Seat = Seat(0);
const LIAR: Seat = Seat(1);
/// A tick, in milliseconds.
const TICK_MS: u16 = 8;
/// The longest action of the hostile player has to have more bytes than this.
const LONG_ACTION: usize = 1_000;
/// Each session whose times are compared is played so often. The shortest time
/// of each tick counts, because the other programs of this computer make some
/// ticks longer.
const TIMED: usize = 3;

/// What the host may keep, by name.
const LIMITS: [(&str, usize); 10] = [
    ("bytes to a player", MAX_WINDOW_BYTES),
    ("bytes from a player", MAX_WINDOW_BYTES),
    ("messages to a player", MAX_CONTROL_QUEUE),
    ("cells of a player", MAX_CELLS),
    ("snapshots of a cell", CELL_RING),
    ("crossings", MAX_LISTED),
    // One send, and a break with its end.
    ("datagrams of a player", MAX_CELLS * MAX_FRAGMENTS + 2),
    // With one `Resume`, which always has room.
    ("actions of a player", MAX_WAITING_ACTIONS + 1),
    ("actions in a break", 3 * MAX_WAITING_ACTIONS),
    ("snapshots in the classic form", SERVER_RING),
];

/// What the hostile player's character does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Does {
    /// It goes from cell to cell and fights.
    Goes,
    /// It stands in the first doorway, because its client never reports the
    /// second cell.
    Waits,
    /// It stands and fights. What its client does then does not follow from
    /// what the host sends.
    Stands,
}

/// One session.
#[derive(Debug, Clone, Copy)]
struct Plan {
    /// It decides what the liar does, and when the session begins on the
    /// honest player's bad connection.
    seed: u64,
    seconds: f64,
    does: Does,
    lies: Option<Lies>,
}

/// What a session showed.
#[derive(Default)]
struct Played {
    judged: Judged,
    honest: Sorted,
    /// The most that the host kept, in the order of `LIMITS`.
    most: [usize; LIMITS.len()],
    /// How often the hostile player joined.
    joins: u64,
    /// Its actions that the world took, and those that the host refused.
    taken: u64,
    refused: u64,
    /// The blows that its character got while it waited in the doorway.
    blows: u64,
    /// The snapshots that its client could not rebuild, so nobody looked for
    /// hidden entities in them.
    unread: u32,
    did: BTreeMap<&'static str, u32>,
    actions: BTreeSet<u8>,
    /// How many bytes its longest action had.
    longest: usize,
    /// What the players did in each tick, and the hash of the world after it.
    ticks: Vec<(TickInput, SnapshotHash)>,
    /// What each tick took on the host's thread for the world, and on the one
    /// for the network, in microseconds.
    took: Vec<[f64; 2]>,
}

fn setup() -> Setup {
    let mut setup = Setup::row(3, conditions(125, 30, 8, 3), &[(0, 0); 3]);
    let creatures = [("raider", 4), ("guard", 4), ("ghost", 6)];
    for (cell, (name, count)) in setup.cells.iter_mut().zip(creatures) {
        let floor = ([-8.0, -8.0], [8.0, 8.0], 0.0);
        let creatures = group(name, count, FOES, [-1.0, -3.0, 0.0]);
        cell.level = module(plain(0.0), &format!("m_{name}"), floor, creatures);
    }
    setup.sheet = immortal();
    setup
}

/// Watches the hostile player during a session.
struct Watch {
    secret: BTreeSet<SimId>,
    does: Does,
    played: Played,
    /// Since how many ticks it is gone.
    away: u32,
    /// How many of its actions the host had refused at the last look.
    refused: u64,
}

impl Watch {
    /// Looks at what the host keeps and what the hostile player got in the
    /// newest tick.
    fn look(&mut self, rig: &mut Rig) {
        let stats = rig.server.stats();
        let mut now = [0; LIMITS.len()];
        for view in &stats.connections {
            let waiting = rig.server.waiting().iter();
            let own = waiting.filter(|(seat, action)| {
                *seat == view.seat && !matches!(action, Action::CellReady { .. })
            });
            let kept = [
                view.window_bytes,
                view.held_bytes,
                view.control_queued,
                view.cells.len(),
                view.kept.views,
                view.kept.crossings,
                view.kept.waiting,
                own.count(),
                rig.host.waiting(),
                stats.ring,
            ];
            now = widest(&now, &kept);
        }
        self.played.most = widest(&self.played.most, &now);

        let (time, guest) = (rig.now, &mut rig.guests[0]);
        for (_, _, told) in guest.client.notices.drain(..) {
            if self.secret.iter().any(|id| is_about(&told, *id)) {
                guest.seen.fault("a notice about a hidden entity");
            }
        }
        let peer = guest.line.peer;
        let Some(view) = stats.connections.iter().find(|view| view.peer == peer) else {
            self.away += 1;
            if self.away == AWAY {
                self.away = 0;
                self.played.joins += 1;
                guest.connect_again(time, 1_000 * self.played.joins);
            }
            return;
        };
        self.away = 0;
        let refused = view.stats.actions_dropped;
        self.played.refused += refused.saturating_sub(self.refused);
        self.refused = refused;
        if self.does == Does::Waits {
            let seat = view.seat;
            if rig.home(seat.0) != Some(A) {
                let seen = &mut rig.guests[0].seen;
                seen.fault("the character went into a cell that the client did not report");
            } else if let Some(world) = rig.world(A) {
                let body = world
                    .body(seat)
                    .and_then(|body| Some((body.id, body.fighter.as_ref()?)));
                let events = body.iter().flat_map(|(id, fighter)| {
                    let events = fighter.events.iter().flatten();
                    events.filter(move |event| event.by.is_some_and(|by| by != *id))
                });
                let new = events.filter(|event| event.tick == world.tick);
                self.played.blows += new.count() as u64;
            }
        }
    }

    /// Looks at everything that the world took from the hostile player. It has
    /// one of the seats after the first.
    fn look_at_actions(&mut self, rig: &mut Rig) {
        let ticks = rig.recording().ticks.iter();
        let all = ticks.flat_map(|tick| tick.input.actions());
        let mut wrong = BTreeSet::new();
        for (_, action) in all.filter(|(seat, _)| *seat != HONEST) {
            let may = match action {
                // The host orders this.
                Action::CellReady { cell, ready } => {
                    !ready || *cell == A || self.does != Does::Waits
                }
                Action::InCell { cell, action } => {
                    self.played.taken += 1;
                    [A, B, C].contains(cell) && is_of_one_cell(action)
                }
                action => {
                    self.played.taken += 1;
                    admit_without_cell(action, true).is_ok()
                }
            };
            if !may {
                wrong.insert(format!("the world took {action:?}"));
            }
        }
        for wrong in wrong {
            rig.guests[0].seen.fault(&wrong);
        }
    }
}

fn widest<const N: usize>(one: &[usize; N], other: &[usize; N]) -> [usize; N] {
    std::array::from_fn(|at| one[at].max(other[at]))
}

fn play(plan: Plan) -> Played {
    let mut secret = BTreeSet::new();
    let mut rig = Rig::new(setup(), |universe| {
        let there = universe.cell_mut(C).expect("it is active").snapshot();
        let creatures = there.entities.iter().filter(|one| one.object.is_some());
        secret.extend(creatures.map(|one| one.id));
        name_beside_rows(universe, C, &secret);
    });
    let hidden = [1, 2].map(|seat| (Seat(seat), secret.clone().into()));
    rig.add_interest(AddedInterest {
        hidden: hidden.into(),
        ..AddedInterest::default()
    });
    rig.gather_players(1, &Player::config());
    rig.link = conditions(1, 0, 0, 0);
    rig.join();
    rig.guests[0].seen.hidden.clone_from(&secret);
    if plan.does == Does::Waits {
        rig.guests[0].client.loads = Loads::Only(A);
        rig.guests[0].goal = Some(DOOR);
    }
    wait_ready(&mut rig, 0, &[A, B]);
    rig.wait_for("the hostile player is told of the second cell", |rig| {
        rig.cells_of(1).iter().any(|cell| cell.cell == B)
    });
    if plan.does != Does::Waits {
        rig.wait_live(1, B);
    }
    rig.guests[0].liar = plan.lies.map(|lies| Liar::new(plan.seed, lies));
    rig.guests[0].held.buttons = buttons::ATTACK;
    rig.players[0].held.buttons = buttons::ATTACK;
    rig.run((plan.seed % 125) as f64 * 0.008);
    rig.players[0].log = Some(Vec::new());
    rig.took.clear();

    let mut watch = Watch {
        played: Played::default(),
        does: plan.does,
        secret,
        away: 0,
        refused: 0,
    };
    for step in 0..(plan.seconds / STEP_S) as usize {
        let goes_to = |ahead: usize| Some(begins(WAY[(step + ahead) % WAY.len()]));
        rig.players[0].goal = goes_to(0);
        if plan.does == Does::Goes {
            rig.guests[0].goal = goes_to(2);
        }
        for tick in 0..(STEP_S * 125.0) as u32 {
            // The hostile player may stop the game as everybody may. The first
            // player ends that.
            if tick % 25 == 0 {
                rig.players[0].client.act(Action::Resume);
            }
            rig.run(0.008);
            watch.look(&mut rig);
        }
    }
    watch.look_at_actions(&mut rig);
    let mut played = watch.played;
    played.judged = rig.judge();
    played.honest = Sorted::of(&rig, 0);
    let ticks = rig.recording().ticks.iter();
    played.ticks = ticks
        .map(|tick| (tick.input.clone(), tick.universe_hash))
        .collect();
    let took = rig.took.iter();
    played.took = took
        .map(|took| [(took.step_us + took.view_us) as f64, took.serve_us])
        .collect();
    let guest = &rig.guests[0];
    played.unread = guest.client.cells.errors.values().sum();
    if let Some(liar) = &guest.liar {
        played.did.clone_from(&liar.did);
        played.actions.clone_from(&liar.actions);
        played.longest = liar.longest;
    }
    played
}

/// Plays experiment E21 with these seeds.
pub fn hostile_cells(seeds: RangeInclusive<u64>) -> Probes {
    let mut probes = Probes::default();
    times(&mut probes, *seeds.start());
    let seeds: Vec<u64> = seeds.collect();
    let at_once = available_parallelism().map_or(1, NonZero::get) / 2;
    refused(&mut probes, &seeds[..seeds.len().min(20)], at_once);
    all_lies(&mut probes, &seeds, SECONDS, at_once);
    probes
}

/// The experiment in short.
pub const SESSIONS: &[Session] = &[("a hostile client", |probes| {
    refused(probes, &[1], 1);
    all_lies(probes, &[1, 2, 3], SHORT_S, 1);
})];

/// Plays a session with each of these seeds, `at_once` at a time.
fn all_lies(probes: &mut Probes, seeds: &[u64], seconds: f64, at_once: usize) {
    let played = in_pool(seeds.len(), at_once, |at| {
        let seed = seeds[at];
        play(Plan {
            seed,
            seconds,
            does: match seed % 3 {
                0 => Does::Waits,
                _ => Does::Goes,
            },
            lies: Some(Lies::All),
        })
    });
    let ended: Vec<(u64, Played)> = zip(seeds, played)
        .filter_map(|(seed, played)| Some((*seed, played?)))
        .collect();
    report(probes, seeds, &ended);

    // What the honest player sees beside a player who does not lie.
    let count = seeds.len().div_ceil(10).max(3);
    let without = in_pool(count, at_once, |at| {
        play(Plan {
            seed: seeds[0] + at as u64,
            seconds,
            does: Does::Goes,
            lies: None,
        })
    });
    let all = without.len() == count && without.iter().all(Option::is_some);
    let best = corrections(without.iter().flatten());
    let honest = corrections(ended.iter().map(|(_, played)| played));
    probes.check(
        "a hostile client: the honest player's corrections",
        "at most a quarter more of them are over 25 cm than beside a player who does not lie, and none is over 4 m, besides those after a break",
        all && honest.is_like(best),
        format!("{honest}; in {count} sessions without lies {best}"),
    );
}

/// The corrections of the honest player in these sessions, besides those after
/// a break.
fn corrections<'a>(played: impl Iterator<Item = &'a Played>) -> Worst {
    let sorted = played.map(|played| played.honest);
    (sorted.fold(Sorted::default(), Sorted::with)).while_running()
}

/// The seeds of the sessions that are not `right`, and what was wrong.
fn wrong(ended: &[(u64, Played)], why: impl Fn(&Played) -> Option<String>) -> Vec<String> {
    let wrong = ended.iter().filter_map(|(seed, played)| {
        let why = why(played)?;
        Some(format!("seed {seed}: {why}"))
    });
    wrong.collect()
}

fn report(probes: &mut Probes, seeds: &[u64], ended: &[(u64, Played)]) {
    let sum = |of: fn(&Played) -> u64| ended.iter().map(|(_, played)| of(played)).sum::<u64>();
    let lost: Vec<&u64> = seeds
        .iter()
        .filter(|seed| ended.iter().all(|(ended, _)| ended != *seed))
        .collect();
    let faults = wrong(ended, |played| {
        (!played.judged.is_right()).then(|| played.judged.to_string())
    });
    probes.check(
        "a hostile client: whole sessions",
        "no session panics, every snapshot of both clients is right and names no hidden entity, the world takes only what a player may ask for, and every recording replays to the same hashes",
        lost.is_empty() && faults.is_empty() && !ended.is_empty(),
        format!(
            "{} sessions, panics with the seeds {lost:?}, wrong: {faults:?}; {} snapshots compared, {} could not be rebuilt; {} ticks replayed; {} actions taken and {} refused",
            ended.len(),
            sum(|played| played.judged.compared.into()),
            sum(|played| played.unread.into()),
            sum(|played| played.judged.ticks as u64),
            sum(|played| played.taken),
            sum(|played| played.refused),
        ),
    );

    let mut did: BTreeMap<&str, u32> = BTreeMap::new();
    let mut actions: BTreeSet<u8> = BTreeSet::new();
    for (_, played) in ended {
        for (name, times) in &played.did {
            *did.entry(name).or_default() += times;
        }
        actions.extend(&played.actions);
    }
    let longest = ended.iter().map(|(_, played)| played.longest).max();
    let longest = longest.unwrap_or(0);
    let (joins, blows) = (sum(|played| played.joins), sum(|played| played.blows));
    probes.check(
        "a hostile client: what it did",
        "it sent every kind of lie and most kinds of actions, among them long ones and those that came last, and creatures struck its character in the doorway",
        did.len() == Liar::TRICKS
            && actions.len() > 60
            && actions.is_superset(&late_kinds())
            && longest > LONG_ACTION
            && blows > 0,
        format!("{did:?}; {} kinds of actions, of which the longest had {longest} bytes; not sent of the last kinds: {:?}; it joined again {joins} times; {blows} blows in the doorway", actions.len(), late_kinds().difference(&actions).collect::<Vec<_>>()),
    );

    let most = (ended.iter()).fold([0; LIMITS.len()], |most, (_, played)| {
        widest(&most, &played.most)
    });
    let kept = zip(LIMITS, most);
    let kept: Vec<String> = kept
        .map(|((name, limit), most)| format!("{most} of {limit} {name}"))
        .collect();
    probes.check(
        "a hostile client: what the host keeps",
        "every ring, queue and list stays within its limit",
        zip(LIMITS, most).all(|((_, limit), most)| most <= limit),
        kept.join(", "),
    );

    let far = wrong(ended, |played| {
        let metres = played.honest.others.metres;
        (metres >= ALLOWED_M).then(|| format!("{metres:.2} m"))
    });
    let all = ended.iter().map(|(_, played)| played.honest);
    let all = all.fold(Sorted::default(), Sorted::with);
    probes.check(
        "a hostile client: the honest player",
        "no correction over 25 cm without a blow, a break, a command that came too late, or somebody close",
        far.is_empty(),
        format!("{all}; over 25 cm: {far:?}"),
    );
}

/// In how many ticks the world was the same without the lies and with them, or
/// what the lies changed.
///
/// They may change when the honest player gets a few bytes. The host repeats a
/// quiet cell for one player if it looked at the cell in certain ticks for
/// another. The packet is then longer, and the honest player sees the world a
/// few milliseconds earlier or later. It can steer another way in the same tick,
/// and a blow can miss. From such a tick on the worlds are not the same. The
/// commands and the actions of the hostile player have to be, up to the end.
fn same_ticks(without: &Played, with: &Played) -> Result<usize, String> {
    let ticks = || zip(&without.ticks, &with.ticks);
    let of_liar = |input: &TickInput| {
        let mut actions = input.actions().to_vec();
        actions.retain(|(seat, _)| *seat == LIAR);
        (input.get(LIAR).copied(), actions)
    };
    if without.ticks.len() != with.ticks.len() {
        return Err("another number of ticks".into());
    }
    if let Some(at) = ticks().position(|(one, other)| of_liar(&one.0) != of_liar(&other.0)) {
        return Err(format!(
            "the hostile player does something else in tick {at}"
        ));
    }
    let same = ticks().take_while(|(one, other)| one == other).count();
    let Some(((one, _), (other, _))) = ticks().nth(same) else {
        return Ok(same);
    };
    let mut seen_later = other.clone();
    seen_later.set_view_lag(HONEST, one.view_lag(HONEST));
    if let Some(steered) = one.get(HONEST) {
        seen_later.insert(HONEST, *steered);
    }
    let differs = one.view_lag(HONEST).abs_diff(other.view_lag(HONEST));
    match (1..=TICK_MS).contains(&differs) && *one == seen_later {
        true => Ok(same),
        false => Err(format!("from tick {same} on, {one:?} and {other:?}")),
    }
}

/// The lies that the host has to refuse change nothing in the world.
fn refused(probes: &mut Probes, seeds: &[u64], at_once: usize) {
    let played = in_pool(seeds.len(), at_once, |at| {
        [None, Some(Lies::Refused)].map(|lies| {
            play(Plan {
                seed: seeds[at],
                seconds: SHORT_S,
                does: Does::Stands,
                lies,
            })
        })
    });
    let mut wrong = Vec::new();
    let (mut ticks, mut same, mut lies) = (0, 0, 0);
    for (seed, pair) in zip(seeds, &played) {
        let Some([without, with]) = pair else {
            wrong.push(format!("seed {seed}: it panicked"));
            continue;
        };
        ticks += with.ticks.len();
        lies += with.did.values().sum::<u32>();
        match same_ticks(without, with) {
            Ok(count) => same += count,
            Err(what) => wrong.push(format!("seed {seed}: {what}")),
        }
        for judged in [&without.judged, &with.judged] {
            if !judged.is_right() {
                wrong.push(format!("seed {seed}: {judged}"));
            }
        }
    }
    probes.check(
        "a hostile client: lies that the host has to refuse",
        "the world has the same hash in every tick as in the same session without them, at least until the honest player sees it a few milliseconds earlier or later",
        wrong.is_empty() && lies > 0 && 4 * same >= 3 * ticks,
        format!(
            "{} pairs of sessions with {ticks} ticks and {lies} lies, {same} ticks compared, wrong: {wrong:?}",
            seeds.len()
        ),
    );
}

/// The longest tick with and without the lies.
fn times(probes: &mut Probes, seed: u64) {
    let mut least: [Vec<[f64; 2]>; 2] = Default::default();
    for _ in 0..TIMED {
        for (least, lies) in zip(&mut least, [None, Some(Lies::All)]) {
            let played = play(Plan {
                seed,
                seconds: SHORT_S,
                does: Does::Goes,
                lies,
            });
            if least.is_empty() {
                least.clone_from(&played.took);
            }
            for (least, took) in zip(least, &played.took) {
                *least = std::array::from_fn(|at| least[at].min(took[at]));
            }
        }
    }
    let longest = |at: usize| {
        let of = |ticks: &Vec<[f64; 2]>| ticks.iter().map(|took| took[at]).fold(0.0, f64::max);
        [of(&least[0]), of(&least[1])]
    };
    for (what, [without, with]) in [("world", longest(0)), ("network", longest(1))] {
        probes.check(
            &format!("a hostile client: the longest tick of the host's {what}"),
            "at most 1.5 times as long as without the lies",
            with <= 1.5 * without,
            format!("{with:.0} us, and {without:.0} us without the lies"),
        );
    }
}
