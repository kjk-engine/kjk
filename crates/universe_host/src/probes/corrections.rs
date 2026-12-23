//! The corrections of a player's own character, sorted by what explains them.
//!
//! A client moves its character ahead of the host. It cannot know of a blow, of
//! the steps of the others, or of a player who stops the game before the host
//! tells it. When the host did not get the player's command in time, it repeated
//! the one before, and the client cannot know that either. A client whose clock
//! jumps makes no command for some of the ticks. What is left has no excuse.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use net::codec::CellRebuilt;
use net::session::Client;
use net::session::client::HORIZON;
use sim::{CellId, Command, EntityState, Seat, SimId, Snapshot};

use super::compared::World;
use super::player::commands_of;
use super::rig::Rig;

/// The largest correction that is allowed, in metres.
pub const ALLOWED_M: f32 = 0.25;
/// A client predicts a tick from a snapshot that is at most so many ticks
/// older. What happened in between explains a correction in that tick.
const AFTER: u64 = HORIZON;
/// Two characters that run towards each other come 4 m closer in the time that a
/// client predicts. One that is nearer than this, in metres, can be in the way
/// in the client's world and not in the host's.
const REACH_M: f32 = 5.0;
/// The largest correction that a fight explains, in metres. A character runs
/// 2 m in the time that a client predicts. The host can have it run one way, and
/// the client the other way.
const FARTHEST_M: f32 = 4.0;

/// One correction.
struct Correction {
    /// The tick of the host's snapshot that brought it.
    tick: u64,
    metres: f32,
    struck: bool,
    /// A player had stopped the game.
    stopped: bool,
    /// Another character was close.
    close: bool,
}

#[derive(Default)]
pub struct Corrections {
    made: Vec<Correction>,
    /// How often the client was sent a character close to its own, and in how
    /// many of these cases the character's state was an old one.
    pub close_rows: [u32; 2],
}

/// How many corrections there were, how many of them were over `ALLOWED_M`, and
/// the largest.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Worst {
    pub times: u32,
    pub large: u32,
    pub metres: f32,
}

impl Worst {
    pub fn add(&mut self, metres: f32) {
        self.times += 1;
        self.large += u32::from(metres > ALLOWED_M);
        self.metres = self.metres.max(metres);
    }

    /// Those of both.
    fn with(self, other: Worst) -> Worst {
        Worst {
            times: self.times + other.times,
            large: self.large + other.large,
            metres: self.metres.max(other.metres),
        }
    }

    /// Which part of them was over `ALLOWED_M`.
    fn large_part(self) -> f64 {
        f64::from(self.large) / f64::from(self.times.max(1))
    }

    /// Whether these are as good as those of a session that shows what cannot be
    /// better: at most a quarter more of them are over `ALLOWED_M`, and none is
    /// over `FARTHEST_M`. A part of a few corrections is uncertain, so it may be
    /// three standard errors higher.
    pub fn is_like(self, best: Worst) -> bool {
        let [mine, theirs] = [self, best].map(Worst::large_part);
        let both = self.with(best).large_part();
        let ways = 1.0 / f64::from(self.times.max(1)) + 1.0 / f64::from(best.times.max(1));
        let error = (both * (1.0 - both) * ways).sqrt();
        self.times > 0
            && best.times > 0
            && mine <= 1.25 * theirs + 3.0 * error
            && self.metres <= FARTHEST_M
    }
}

impl fmt::Display for Worst {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{:.1}% of {} corrections over 25 cm, {:.2} m at most",
            100.0 * self.large_part(),
            self.times,
            self.metres
        )
    }
}

/// The corrections by what explains them. Each is in the first list that fits.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Sorted {
    /// After a blow, a block, a push, a grab or a kick.
    pub struck: Worst,
    /// A player had stopped the game, so the character stood where it was.
    pub stopped: Worst,
    /// The host did not get the player's command in time.
    pub missed: Worst,
    /// Another character was close.
    pub close: Worst,
    pub others: Worst,
}

impl Sorted {
    /// The corrections of the player at `at` in the session's players, which
    /// has kept a log.
    pub fn of(rig: &Rig, at: usize) -> Sorted {
        let player = &rig.players[at];
        let made = commands_of(player.log.as_deref().unwrap_or(&[]));
        let seat = player.client.seat().expect("it plays");
        player.corrections.sorted(&made, &rig.used_commands(seat))
    }

    /// Those of both.
    pub fn with(self, other: Sorted) -> Sorted {
        Sorted {
            struck: self.struck.with(other.struck),
            stopped: self.stopped.with(other.stopped),
            missed: self.missed.with(other.missed),
            close: self.close.with(other.close),
            others: self.others.with(other.others),
        }
    }

    /// All of them besides those after a player stopped the game.
    pub fn while_running(self) -> Worst {
        let lists = [self.missed, self.close, self.others];
        lists.into_iter().fold(self.struck, Worst::with)
    }
}

impl fmt::Display for Sorted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let lists = [
            ("after a blow", self.struck),
            ("after a player stopped the game", self.stopped),
            ("after a command that came too late", self.missed),
            ("next to somebody", self.close),
            ("others", self.others),
        ];
        let lists = lists.map(|(what, one)| {
            format!(
                "{} {what} ({} over 25 cm, at most {:.2} m)",
                one.times, one.large, one.metres
            )
        });
        write!(f, "corrections: {}", lists.join(", "))
    }
}

impl Corrections {
    /// Takes the corrections that the client made since the last call.
    pub fn look(&mut self, client: &mut Client, past: &BTreeMap<CellId, World>) {
        let made = client.take_corrections();
        let Some(seat) = client.seat() else {
            return;
        };
        for one in made {
            // The character in the host's worlds of these ticks, and each world.
            let ticks = one.tick.saturating_sub(AFTER)..=one.tick;
            let then = ticks.filter_map(|tick| {
                let mut worlds = past.values().filter_map(|world| world.past.at(tick));
                worlds.find_map(|(_, world)| Some((world, world.body(seat)?)))
            });
            let then: Vec<(&Snapshot, &EntityState)> = then.collect();
            let is_struck = |(_, body): &(_, &EntityState)| was_struck(body, one.tick);
            let is_close = |&(world, body): &(_, _)| company(world, body).next().is_some();
            self.made.push(Correction {
                tick: one.tick,
                metres: one.metres,
                struck: then.iter().any(is_struck),
                stopped: then.iter().any(|(world, _)| world.paused_by.is_some()),
                close: then.iter().any(is_close),
            });
        }
    }

    /// Looks how old the states of the characters are that are close to the
    /// player's own one in `rebuilt`.
    pub fn look_around(&mut self, rebuilt: &CellRebuilt, seat: Seat) {
        let Some(body) = rebuilt.snapshot.body(seat) else {
            return;
        };
        let rows = &rebuilt.state.parts.entities;
        for one in company(&rebuilt.snapshot, body) {
            let at = rows.binary_search_by_key(&one.id, |row| row.id);
            let since = at.map_or(0, |at| rebuilt.state.since(at));
            self.close_rows[0] += 1;
            self.close_rows[1] += u32::from(since < rebuilt.state.tick);
        }
    }

    /// Sorts them. `made` has the player's commands as its client made them, and
    /// `used` has them as the host used them.
    fn sorted(&self, made: &BTreeMap<u64, Command>, used: &BTreeMap<u64, Command>) -> Sorted {
        let first = made.keys().next().copied().unwrap_or(u64::MAX);
        let missed = used.range(first..).filter(|(tick, used)| {
            let made = made.get(tick);
            made != Some(*used)
        });
        let missed: BTreeSet<u64> = missed.map(|(tick, _)| *tick).collect();
        let mut sorted = Sorted::default();
        for one in &self.made {
            let before = one.tick.saturating_sub(AFTER);
            let list = if one.struck {
                &mut sorted.struck
            } else if one.stopped {
                &mut sorted.stopped
            } else if missed.range(before..=one.tick).next().is_some() {
                &mut sorted.missed
            } else if one.close {
                &mut sorted.close
            } else {
                &mut sorted.others
            };
            list.add(one.metres);
        }
        sorted
    }
}

/// Whether somebody did something to `body` shortly before `tick`.
fn was_struck(body: &EntityState, tick: u64) -> bool {
    let after = tick.saturating_sub(AFTER);
    let other = |by: Option<SimId>| by.is_some_and(|by| by != body.id);
    body.fighter.as_ref().is_some_and(|fighter| {
        let mut events = fighter.events.iter().flatten();
        fighter.fallen.is_some()
            || fighter.grapple.is_some()
            || events.any(|event| event.tick > after && other(event.by))
    })
}

/// The other characters within `REACH_M` of `body`.
fn company<'a>(
    world: &'a Snapshot,
    body: &'a EntityState,
) -> impl Iterator<Item = &'a EntityState> {
    let others = world.entities.iter().filter(|one| one.fighter.is_some());
    others.filter(|one| one.id != body.id).filter(|one| {
        let way = (0..3).map(|axis| (one.position[axis] - body.position[axis]).powi(2));
        way.sum::<f32>() < REACH_M * REACH_M
    })
}
