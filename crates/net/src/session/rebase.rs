//! A client's rewind as a job (issue 229): the world restored from an
//! authority snapshot and stepped again, with this seat's commands, to the
//! tick prediction had made when the job began. The job runs where the
//! client says (`Rebaser`): at once, in the caller (the probes, a session's
//! first frame), or on a thread of its own beside the frames, so a frame
//! never waits on it and the session's lock is never held across it. The
//! client lands its result at a frame's start (`client::land`): it
//! replaces the live world, and the next steps beside the frame (`Beside`)
//! bring it to the tick made meanwhile. A result made for a world since
//! replaced (a hold, an install, a new session) carries an old generation
//! and is dropped.
//!
//! The step is the same call with the same input either way, so where the
//! job runs changes when its result shows, never what it is.
//!
//! Only the ticks something will read get a whole snapshot: from
//! `Job::full_from` (the view's oldest own tick still drawn or followed)
//! on. The others keep this seat's body and the bolts in flight, which the
//! next authority snapshot is compared with; a snapshot costs about as much
//! as the step it records.

use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex, PoisonError};

use super::doorways::{Doorways, Spares, world_of};
use super::spots::{Framed, Spot};
use crate::worker::{NotifyOnDrop, PendingSignal, WaitSignal};

use sim::{
    CellFrame, CellId, Command, EntityState, Kind, Level, Seat, SimId, SimWorld, Snapshot,
    StepReason, TickInput, TickRate, WorkedOut, step,
};

/// Bolts in flight by who fired them: creatures (only the host's minds
/// fire, so prediction has none of theirs but those it restored), and
/// players.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Bolts {
    pub creatures: u32,
    pub players: u32,
}

impl Bolts {
    pub fn of(snapshot: &Snapshot) -> Bolts {
        Bolts::counted(
            snapshot
                .entities
                .iter()
                .filter(|entity| entity.missile.is_some()),
            |owner| snapshot.get(owner).map(|owner| owner.kind),
        )
    }

    /// The same count from a world, with no snapshot made.
    pub fn of_world(world: &mut SimWorld) -> Bolts {
        let missiles = world.missiles();
        Bolts::counted(missiles.iter(), |owner| {
            world.entity_state(owner).map(|owner| owner.kind)
        })
    }

    fn counted<'a>(
        missiles: impl Iterator<Item = &'a EntityState>,
        mut kind: impl FnMut(SimId) -> Option<Kind>,
    ) -> Bolts {
        let mut bolts = Bolts::default();
        for missile in missiles.filter_map(|entity| entity.missile) {
            match kind(missile.owner) {
                Some(Kind::Avatar(_)) => bolts.players += 1,
                _ => bolts.creatures += 1,
            }
        }
        bolts
    }
}

/// A worker thread's end: jobs go in, results come back (locked only so
/// the client can be shared as a resource is).
type Worker<J, R> = (Sender<J>, Mutex<Receiver<R>>);

/// A tick's input as predicted: this seat's command with the view lag it
/// was made with (the host rewinds its shots by it), and the others' last.
pub(super) fn tick_input(others: &TickInput, seat: Seat, own: Option<(Command, u16)>) -> TickInput {
    let mut input = others.clone();
    if let Some((command, lag)) = own {
        input.insert(seat, command);
        input.set_view_lag(seat, lag);
    }
    input
}

/// The world that prediction steps. In a session with several active cells it
/// also has the doorways around this seat's body, and `world` is another one
/// after the body went through one of them.
pub(super) struct Live {
    pub world: Box<SimWorld>,
    pub doorways: Option<Box<Doorways>>,
}

impl Live {
    /// The world of a session with one cell.
    pub fn alone(world: Box<SimWorld>) -> Live {
        Live {
            world,
            doorways: None,
        }
    }

    pub fn spot(&self) -> Spot {
        (self.doorways.as_ref()).map_or(Spot::default(), |doorways| doorways.spot())
    }

    /// One tick, and a snapshot after it.
    fn step(&mut self, tick: u64, input: &TickInput, msec: u32) -> Framed {
        let mut snapshot = step(&mut self.world, tick, input, msec, StepReason::Predict);
        if let Some(doorways) = &mut self.doorways
            && let Some(own) = doorways.own.and_then(|own| snapshot.get(own))
            && doorways.follow(&mut self.world, tick, own)
        {
            snapshot = self.world.snapshot();
        }
        Framed {
            spot: self.spot(),
            snapshot: Arc::new(snapshot),
        }
    }

    /// One tick with no snapshot made. Returns the state of `own` after it.
    fn advance(
        &mut self,
        tick: u64,
        input: &TickInput,
        msec: u32,
        own: Option<SimId>,
    ) -> Option<EntityState> {
        self.world
            .advance_only(tick, input, msec, StepReason::Predict);
        let state = self.world.entity_state(own?)?;
        if let Some(doorways) = &mut self.doorways
            && doorways.follow(&mut self.world, tick, &state)
        {
            return self.world.entity_state(state.id);
        }
        Some(state)
    }

    /// The worlds in it, for later rewinds.
    pub fn into_worlds(self) -> Spares {
        let mut worlds = vec![self.world];
        if let Some(doorways) = self.doorways {
            worlds.extend(doorways.rooms.into_iter().filter_map(|room| room.left));
            worlds.extend(doorways.spares);
        }
        worlds
    }
}

/// This seat's body after a predicted tick, and what else of that tick is
/// compared with the host's snapshot.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct OwnTick {
    pub tick: u64,
    pub spot: Spot,
    pub state: EntityState,
    pub bolts: Bolts,
    /// The hash of the body's rows of mod components that prediction writes.
    pub components: u64,
}

impl OwnTick {
    /// None when the snapshot does not have `own`. `mods` are the mods whose
    /// components prediction writes.
    pub fn of(made: &Framed, own: Option<SimId>, mods: &[String]) -> Option<OwnTick> {
        let Framed { spot, snapshot } = made;
        let state = *snapshot.get(own?)?;
        Some(OwnTick {
            tick: snapshot.tick,
            spot: *spot,
            bolts: Bolts::of(snapshot),
            components: sim::components::hash_entity_sections(
                &snapshot.mod_components,
                state.id,
                mods,
            ),
            state,
        })
    }
}

/// A rewind to make.
pub(super) struct Job {
    /// The world it is for (`Play::generation`).
    pub generation: u64,
    pub base: Framed,
    pub level: Level,
    /// Runtime rulebook used when rebuilding fallback prediction worlds.
    pub rules: Arc<sim::RuleBook>,
    /// The doorways around this seat's body, in a session with several active
    /// cells. The rewind then begins with what is near the body in `base`.
    pub doorways: Option<Box<Doorways>>,
    /// What the world it replaces worked out (`SimWorld::worked_out`),
    /// when that world was home.
    pub worked: Option<WorkedOut>,
    /// Recycled allocations of the prediction worlds replaced before.
    pub spares: Spares,
    pub seat: Seat,
    /// This seat's body in `base`.
    pub own_id: Option<SimId>,
    /// The other seats' commands as the host last used them.
    pub others: TickInput,
    /// This seat's commands, with their view lags, for the ticks after
    /// `base` up to `to`.
    pub own: Vec<(u64, Command, u16)>,
    pub to: u64,
    pub rate: TickRate,
    /// Mod IDs that export `kjk_move_tick` and declare `AllPeers` components;
    /// used to hash only predicted-written component rows into `history`.
    pub predicted_motion_mods: Arc<[String]>,
    /// Ticks from this one on get whole snapshots.
    pub full_from: u64,
    /// The probes' way to make the thread making it die, as a panic in a
    /// step would (`rewind_probes`).
    #[cfg(feature = "probes")]
    pub die: bool,
}

/// A rewind made.
pub(super) struct Done {
    pub generation: u64,
    pub base: Framed,
    pub others: TickInput,
    pub own_id: Option<SimId>,
    pub live: Live,
    /// The tick the world stands at: `to`, or the base's when it was newer.
    pub made: u64,
    /// This seat's body at each tick stepped.
    pub history: Vec<OwnTick>,
    /// The ticks from `full_from` on, in order.
    pub snapshots: Vec<Framed>,
}

/// Makes `job`: `None` when the snapshot does not restore in its level.
pub(super) fn run(mut job: Job) -> Option<Done> {
    #[cfg(feature = "probes")]
    assert!(!job.die, "a rewind's thread dies (the probes asked)");
    let world = match &mut job.doorways {
        Some(doorways) => {
            doorways.spares = job.spares;
            doorways.begin()?
        }
        None => {
            let base = &job.base.snapshot;
            // A session with one cell sends no frame. Things fall there as its level says.
            let frame = job
                .level
                .fill(CellFrame::root(CellId::ROOT).of_kind(job.level.kind()));
            world_of(base, (&job.level, &frame), &job.rules, &mut job.spares)?
        }
    };
    let mut live = Live {
        world,
        doorways: job.doorways,
    };
    if let Some(worked) = job.worked {
        live.world.use_worked_out(worked);
    }
    let base = job.base.snapshot.tick;
    let made = job.to.max(base);
    let own = |tick: u64| {
        job.own
            .binary_search_by_key(&tick, |(at, ..)| *at)
            .ok()
            .map(|at| (job.own[at].1, job.own[at].2))
    };
    let mut history = Vec::with_capacity((made - base) as usize);
    let mut snapshots = Vec::new();
    for tick in base + 1..=made {
        let input = tick_input(&job.others, job.seat, own(tick));
        let msec = job.rate.msec(tick);
        if tick >= job.full_from {
            let stepped = live.step(tick, &input, msec);
            let own = OwnTick::of(&stepped, job.own_id, &job.predicted_motion_mods);
            history.extend(own);
            snapshots.push(stepped);
        } else if let Some(state) = live.advance(tick, &input, msec, job.own_id) {
            history.push(OwnTick {
                tick,
                spot: live.spot(),
                bolts: Bolts::of_world(&mut live.world),
                components: sim::components::hash_entity_all_peers(
                    live.world.mod_components(),
                    state.id,
                    &job.predicted_motion_mods,
                ),
                state,
            });
        }
    }
    Some(Done {
        generation: job.generation,
        base: job.base,
        others: job.others,
        own_id: job.own_id,
        live,
        made,
        history,
        snapshots,
    })
}

/// The live world's ticks to step beside the frames (`Beside`): each with
/// its input and length.
pub(super) struct Steps {
    pub generation: u64,
    pub live: Live,
    pub ticks: Vec<(u64, TickInput, u32)>,
    /// As `Job::die`.
    #[cfg(feature = "probes")]
    pub die: bool,
}

/// Those ticks stepped: the world, and a whole snapshot of each (the view
/// draws and follows every one).
pub(super) struct Stepped {
    pub generation: u64,
    pub live: Live,
    pub snapshots: Vec<Framed>,
}

fn step_all(mut job: Steps) -> Stepped {
    #[cfg(feature = "probes")]
    assert!(!job.die, "a step thread dies (the probes asked)");
    let snapshots = (job.ticks.iter())
        .map(|(tick, input, msec)| job.live.step(*tick, input, *msec))
        .collect();
    Stepped {
        generation: job.generation,
        live: job.live,
        snapshots,
    }
}

/// The live world stepped beside the frames, as the host's is
/// (`game::sim_worker`): a frame hands it its new ticks, and the next
/// frame lands them, waiting for them if they are not done (they are a
/// tick or two: a frame's worth of time at the least). What the frame
/// shows of this seat is a frame behind, as the host's own is.
pub(super) struct Beside {
    on: RebaseOn,
    away: bool,
    ready: Option<Stepped>,
    thread: Option<Worker<(u64, Steps), Stepped>>,
    signal: WaitSignal,
    seq: u64,
    /// The thread died with the world (a panic in a step): the steps run
    /// in the caller from then on, and the world is made again.
    pub lost: bool,
}

impl Beside {
    pub fn new(on: RebaseOn) -> Beside {
        Beside {
            on,
            away: false,
            ready: None,
            thread: None,
            signal: WaitSignal::new(),
            seq: 0,
            lost: false,
        }
    }

    /// The world is away being stepped.
    pub fn away(&self) -> bool {
        self.away
    }

    /// If the background step job is still running, returns a signal that
    /// fires once it finishes.
    pub fn pending(&mut self) -> Option<PendingSignal> {
        if !self.away || self.ready.is_some() {
            return None;
        }
        if let Some((_, done)) = &self.thread {
            match done
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .try_recv()
            {
                Ok(stepped) => {
                    self.ready = Some(stepped);
                    return None;
                }
                Err(TryRecvError::Disconnected) => return None,
                Err(TryRecvError::Empty) => return Some(self.signal.pending(self.seq)),
            }
        }
        None
    }

    /// Steps `job`'s ticks (nothing may be away); in the caller, they are
    /// done on return, and land with the next `land`.
    pub fn send(&mut self, job: Steps) {
        debug_assert!(!self.away, "one step job at a time");
        self.away = true;
        if self.on == RebaseOn::Thread && !self.lost {
            if self.thread.is_none() {
                let (jobs, take) = channel::<(u64, Steps)>();
                let (give, done) = channel::<Stepped>();
                let signal = self.signal.clone();
                let spawned = std::thread::Builder::new()
                    .name("net predict".into())
                    .spawn(move || {
                        for (seq, job) in take {
                            let _notify = NotifyOnDrop {
                                signal: signal.clone(),
                                target: seq,
                            };
                            if give.send(step_all(job)).is_err() {
                                break;
                            }
                        }
                    });
                if spawned.is_ok() {
                    self.thread = Some((jobs, Mutex::new(done)));
                }
            }
            match &self.thread {
                Some((jobs, _)) => {
                    self.seq += 1;
                    match jobs.send((self.seq, job)) {
                        Ok(()) => return,
                        Err(returned) => {
                            self.lost = true;
                            self.thread = None;
                            self.ready = Some(step_all(returned.0.1));
                            return;
                        }
                    }
                }
                None => self.lost = true,
            }
        }
        self.ready = Some(step_all(job));
    }

    /// The ticks sent, stepped, and the world with them (waiting for
    /// them); `None` with nothing away, or when the thread died with them.
    pub fn land(&mut self) -> Option<Stepped> {
        if !self.away {
            return None;
        }
        self.away = false;
        if let Some(stepped) = self.ready.take() {
            return Some(stepped);
        }
        let (_, done) = self.thread.as_ref()?;
        let received = done.lock().unwrap_or_else(PoisonError::into_inner).recv();
        match received {
            Ok(stepped) => Some(stepped),
            Err(_) => {
                self.lost = true;
                self.thread = None;
                None
            }
        }
    }
}

/// The most worlds kept for later rewinds: one for the cell with this seat's
/// body, and one for the cell behind a doorway.
const MOST_SPARES: usize = 2;

/// Where a client's rewinds run.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum RebaseOn {
    /// In the caller, at once: what the probes run, in virtual time.
    #[default]
    Caller,
    /// On threads of the client's own, beside its frames: the rewinds on
    /// one, the live world's new ticks on another (`Beside`).
    Thread,
}

/// The rewind under way, if any, and its result.
pub(super) struct Rebaser {
    on: RebaseOn,
    /// The job given and not landed yet.
    busy: bool,
    ready: Option<Option<Done>>,
    /// At most `MOST_SPARES`.
    spares: Spares,
    thread: Option<Worker<(u64, Job), Option<Done>>>,
    signal: WaitSignal,
    seq: u64,
    /// The thread died (a panic in a step): rewinds run in the caller
    /// from then on.
    pub lost: bool,
}

impl Rebaser {
    pub fn new(on: RebaseOn) -> Rebaser {
        Rebaser {
            on,
            busy: false,
            ready: None,
            spares: Vec::new(),
            thread: None,
            signal: WaitSignal::new(),
            seq: 0,
            lost: false,
        }
    }

    /// Keeps the worlds of `old` for later rewinds.
    pub fn give_spares(&mut self, old: Live) {
        self.spares.extend(old.into_worlds());
        self.spares.truncate(MOST_SPARES);
    }

    pub fn take_spares(&mut self) -> Spares {
        std::mem::take(&mut self.spares)
    }

    /// A job is under way or its result not taken yet.
    pub fn busy(&self) -> bool {
        self.busy
    }

    /// If a rewind is actively running on the background thread, returns a
    /// signal that fires once it completes (without consuming its result).
    pub fn pending(&mut self) -> Option<PendingSignal> {
        if !self.busy || self.ready.is_some() {
            return None;
        }
        if let Some((_, done)) = &self.thread {
            match done
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .try_recv()
            {
                Ok(result) => {
                    self.ready = Some(result);
                    return None;
                }
                Err(TryRecvError::Disconnected) => return None,
                Err(TryRecvError::Empty) => return Some(self.signal.pending(self.seq)),
            }
        }
        None
    }

    /// Starts `job` (none may be under way); in the caller, it is done on
    /// return.
    pub fn start(&mut self, job: Job) {
        debug_assert!(!self.busy, "one rewind at a time");
        self.busy = true;
        if self.on == RebaseOn::Thread && !self.lost {
            let seq = self.seq + 1;
            let Some((jobs, _)) = self.thread() else {
                self.lost = true;
                self.ready = Some(run(job));
                return;
            };
            match jobs.send((seq, job)) {
                Ok(()) => {
                    self.seq = seq;
                    return;
                }
                Err(returned) => {
                    self.lost = true;
                    self.thread = None;
                    self.ready = Some(run(returned.0.1));
                    return;
                }
            }
        }
        self.ready = Some(run(job));
    }

    /// The thread, started the first time.
    fn thread(&mut self) -> Option<&Worker<(u64, Job), Option<Done>>> {
        if self.thread.is_none() {
            let (jobs, take) = channel::<(u64, Job)>();
            let (give, done) = channel::<Option<Done>>();
            let signal = self.signal.clone();
            std::thread::Builder::new()
                .name("net rewind".into())
                .spawn(move || {
                    for (seq, job) in take {
                        let _notify = NotifyOnDrop {
                            signal: signal.clone(),
                            target: seq,
                        };
                        if give.send(run(job)).is_err() {
                            break;
                        }
                    }
                })
                .ok()?;
            self.thread = Some((jobs, Mutex::new(done)));
        }
        self.thread.as_ref()
    }

    /// The finished job's result, once: `Some(None)` when it failed (the
    /// snapshot did not restore). `None` while it is under way, or with
    /// none given.
    pub fn take(&mut self) -> Option<Option<Done>> {
        if !self.busy {
            return None;
        }
        if self.ready.is_none()
            && let Some((_, done)) = &self.thread
        {
            let received = done
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .try_recv();
            match received {
                Ok(result) => self.ready = Some(result),
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => {
                    // The thread died with the job: nothing comes, and
                    // the next rewinds run here.
                    self.lost = true;
                    self.thread = None;
                    self.busy = false;
                    return Some(None);
                }
            }
        }
        let result = self.ready.take()?;
        self.busy = false;
        Some(result)
    }

    /// Waits for the job under way, if any (a session's first frame, the
    /// probes' end).
    pub fn wait(&mut self) -> Option<Option<Done>> {
        if !self.busy {
            return None;
        }
        if self.ready.is_none()
            && let Some((_, done)) = &self.thread
        {
            let result = done
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .recv()
                .ok();
            self.busy = false;
            return match result {
                Some(result) => Some(result),
                None => {
                    self.lost = true;
                    self.thread = None;
                    Some(None)
                }
            };
        }
        self.take()
    }
}
