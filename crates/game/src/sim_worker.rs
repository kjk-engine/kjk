//! Persistent background worker for authority world stepping (`sim_host`).

use std::ops::{Deref, DerefMut};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use sim::notice::Notice;
use sim::{Level, Seat, SimWorld, Snapshot, StepReason, TickInput, step};

use crate::net_thread::Shared;
use crate::solo::{Break, Hosted};

/// The world at home on the main thread, or checked out to the step thread
/// while keeping its last known level and dialogue log readable.
pub(crate) struct WorldSlot {
    world: Option<Box<SimWorld>>,
    level: Level,
    talk: Vec<sim::script::dialogue::Line>,
}

impl WorldSlot {
    pub(crate) fn new(world: SimWorld) -> WorldSlot {
        let level = world.level().clone();
        let talk = world.script_report().talk.clone();
        WorldSlot {
            world: Some(Box::new(world)),
            level,
            talk,
        }
    }

    pub(crate) fn home(&self) -> bool {
        self.world.is_some()
    }

    pub(crate) fn level(&self) -> &Level {
        match &self.world {
            Some(world) => world.level(),
            None => &self.level,
        }
    }

    pub(crate) fn talk(&self) -> &[sim::script::dialogue::Line] {
        match &self.world {
            Some(world) => &world.script_report().talk,
            None => &self.talk,
        }
    }

    fn take_world(&mut self) -> Box<SimWorld> {
        let world = self.world.take().expect("the world is home to be sent");
        if self.level.id() != world.level().id() {
            self.level = world.level().clone();
        }
        let report_talk = &world.script_report().talk;
        if report_talk.len() >= self.talk.len() && report_talk[..self.talk.len()] == self.talk[..] {
            self.talk.extend_from_slice(&report_talk[self.talk.len()..]);
        } else {
            self.talk = report_talk.clone();
        }
        world
    }

    fn put_world(&mut self, world: Box<SimWorld>) {
        self.world = Some(world);
    }

    fn append_talk(&mut self, stepped: &[Stepped]) {
        if self.world.is_some() {
            return;
        }
        for item in stepped {
            if !item.talk.is_empty() {
                self.talk.extend_from_slice(&item.talk);
            }
        }
    }
}

impl Deref for WorldSlot {
    type Target = SimWorld;

    fn deref(&self) -> &SimWorld {
        self.world.as_deref().expect("the world is being stepped")
    }
}

impl DerefMut for WorldSlot {
    fn deref_mut(&mut self) -> &mut SimWorld {
        self.world
            .as_deref_mut()
            .expect("the world is being stepped")
    }
}

pub(crate) struct Stepped {
    pub msec: u32,
    pub input: TickInput,
    pub snapshot: Arc<Snapshot>,
    pub notices: Vec<(Seat, Notice)>,
    /// The trades of mods that wait for the project after this tick.
    pub held_trades: std::collections::BTreeMap<u64, sim::script::mods::HeldTrade>,
    pub mod_combat_logs: Vec<sim::hooks::ModCombatLogEntry>,
    pub mod_floating_feedback: Vec<sim::hooks::ModFloatingFeedbackEntry>,
    pub for_net: Option<ForNet>,
    pub stepped_at: net::NetTime,
    pub talk: Vec<sim::script::dialogue::Line>,
    pub step_us: u64,
    /// Server install epoch when the worker already published this tick to `Hosted::server`.
    pub published_epoch: Option<u16>,
}

pub(crate) struct ForNet {
    pub hash: Option<sim::SnapshotHash>,
    pub split: Option<net::codec::Stepped>,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Prepare {
    pub hash: bool,
    pub split: bool,
    pub check: bool,
}

#[derive(Clone)]
pub(crate) struct HostLink {
    pub hosted: Shared<Hosted>,
    /// Present in async queue mode so the worker wakes `net_thread` immediately on publish.
    pub waker: Option<net::io::Waker>,
}

pub(crate) enum OrderInput {
    Fixed(TickInput),
    Live,
}

pub(crate) struct Order {
    pub tick: u64,
    pub input: OrderInput,
    pub msec: u32,
    pub prepare: Prepare,
}

pub(crate) struct Drained {
    pub stepped: Vec<Stepped>,
    pub unstepped: Vec<TickInput>,
    pub ended: bool,
}

impl Drained {
    fn empty() -> Self {
        Self {
            stepped: Vec::new(),
            unstepped: Vec::new(),
            ended: false,
        }
    }
}

enum StepCmd {
    RunAndReturn {
        world: Box<SimWorld>,
        orders: Vec<Order>,
        installs: bool,
        reset_checked: bool,
        paused_by: Break,
        host: Option<HostLink>,
    },
    CheckIn {
        world: Box<SimWorld>,
        installs: bool,
        generation: u64,
        reset_checked: bool,
        paused_by: Break,
        host: Option<HostLink>,
    },
    Orders {
        generation: u64,
        orders: Vec<Order>,
    },
    CheckOut,
}

enum StepEvent {
    Returned(Box<SimWorld>, Drained),
    Tick {
        generation: u64,
        stepped: Box<Stepped>,
        ended: bool,
    },
    Dropped {
        generation: u64,
        count: usize,
        unstepped: Vec<TickInput>,
    },
    CheckedOut(Box<SimWorld>),
}

struct CheckedInWorld {
    world: Box<SimWorld>,
    installs: bool,
    generation: u64,
    cut: bool,
    talk_sent: usize,
    paused_by: Break,
    host: Option<HostLink>,
}

enum Mode {
    Idle,
    Blocking,
    CheckedIn { generation: u64, in_flight: usize },
}

/// How long `Stepper::wait_landed` waits for ticks to land.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Wait {
    Unbounded,
    Until(Instant),
}

pub(crate) struct Stepper {
    jobs: Sender<StepCmd>,
    done: Mutex<Receiver<StepEvent>>,
    mode: Mode,
    next_generation: u64,
    issued_tick: Option<u64>,
}

fn raise_step_thread_priority() {
    #[cfg(target_os = "macos")]
    unsafe {
        libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_USER_INTERACTIVE, 0);
    }
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Threading::{
            GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL,
        };
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL);
    }
}

/// Whether a tick stops subsequent queued ticks (`paused_by` or an active module transition).
fn ends(snapshot: &Snapshot, installs: bool) -> bool {
    snapshot.paused_by.is_some() || (installs && snapshot.transition.is_some())
}

fn step_order(
    world: &mut SimWorld,
    order: Order,
    checked: &mut Option<net::codec::Stepped>,
    talk_sent: &mut usize,
    paused_by: &Break,
    host: Option<&HostLink>,
) -> Stepped {
    let Order {
        tick,
        input,
        msec,
        prepare,
    } = order;
    let is_live = matches!(input, OrderInput::Live);
    let (input, split, stepped_at) = match input {
        OrderInput::Live => {
            let host = host.expect("live order requires HostLink");
            let mut hosted = crate::net_thread::lock(&host.hosted);
            let input = hosted.commands_for(tick, paused_by);
            let split = hosted.server().sends_on(tick);
            drop(hosted);
            (input, split, crate::solo::now())
        }
        OrderInput::Fixed(input) => (input, prepare.split, crate::solo::now()),
    };
    let started = Instant::now();
    let snapshot = Arc::new(step(world, tick, &input, msec, StepReason::Authority));
    let mut notices = world.take_notices();
    let mod_combat_logs = world.take_mod_combat_logs();
    let mod_floating_feedback = world.take_mod_floating_feedback();
    let talk_all = &world.script_report().talk;
    let talk = if talk_all.len() > *talk_sent {
        talk_all[*talk_sent..].to_vec()
    } else {
        Vec::new()
    };
    *talk_sent = talk_all.len();
    let mut for_net = match (prepare.hash, split, prepare.check) {
        (_, true, _) => {
            let (split, hash) = net::codec::Stepped::new_hashed(&snapshot);
            Some(ForNet {
                hash: Some(hash),
                split: Some(split),
            })
        }
        (true, false, _) => Some(ForNet {
            hash: Some(snapshot.hash()),
            split: None,
        }),
        (false, false, true) => {
            let split = net::codec::Stepped::beside(snapshot.clone(), checked.as_ref());
            *checked = Some(split.clone());
            Some(ForNet {
                hash: None,
                split: Some(split),
            })
        }
        (false, false, false) => None,
    };
    let mut published_epoch = None;
    if is_live
        && let Some(host) = host
        && let Some(waker) = &host.waker
    {
        // Push screen, sound, and explosion notices onto the reliable stream
        // ahead of the snapshot so remote guests never process the snapshot first.
        let mut remaining = Vec::new();
        let mut to_publish = Vec::new();
        for (seat, notice) in notices {
            match notice {
                Notice::Show(_) | Notice::Sound(_) | Notice::Explosion(_) | Notice::Mod(_) => {
                    to_publish.push((seat, notice));
                }
                other => remaining.push((seat, other)),
            }
        }
        notices = remaining;
        let epoch = {
            let mut hosted = crate::net_thread::lock(&host.hosted);
            for (seat, notice) in to_publish {
                match notice {
                    Notice::Show(screen) => hosted.server_mut().screen(seat, screen),
                    Notice::Sound(sound) => hosted.server_mut().sound(seat, sound),
                    Notice::Explosion(explosion) => hosted.server_mut().explosion(seat, explosion),
                    Notice::Mod(mod_notice) => hosted.server_mut().mod_notice(seat, mod_notice),
                    _ => unreachable!(),
                }
            }
            match for_net.as_mut().and_then(|net| net.split.take()) {
                Some(split) => {
                    let server = hosted.server_mut();
                    server.stepped_split(stepped_at, &input, split);
                    server.tell_contacts(stepped_at, &snapshot);
                }
                None => hosted
                    .server_mut()
                    .stepped_shared(stepped_at, &input, snapshot.clone()),
            }
            hosted.server().epoch()
        };
        waker.wake();
        published_epoch = Some(epoch);
    }
    let step_us = started.elapsed().as_micros() as u64;
    Stepped {
        msec,
        input,
        snapshot,
        notices,
        held_trades: world.held_trades().clone(),
        mod_combat_logs,
        mod_floating_feedback,
        for_net,
        stepped_at,
        talk,
        step_us,
        published_epoch,
    }
}

fn collect_unstepped(orders: impl Iterator<Item = Order>) -> (usize, Vec<TickInput>) {
    let mut count = 0usize;
    let mut unstepped = Vec::new();
    for order in orders {
        count += 1;
        if let OrderInput::Fixed(input) = order.input {
            unstepped.push(input);
        }
    }
    (count, unstepped)
}

impl Stepper {
    fn new() -> Stepper {
        let (jobs, take) = channel::<StepCmd>();
        let (give, done) = channel::<StepEvent>();
        std::thread::Builder::new()
            .name("sim step".into())
            .spawn(move || {
                raise_step_thread_priority();
                let mut checked = None;
                let mut checked_in: Option<CheckedInWorld> = None;
                for cmd in take {
                    match cmd {
                        StepCmd::RunAndReturn {
                            mut world,
                            orders,
                            installs,
                            reset_checked,
                            paused_by,
                            host,
                        } => {
                            if reset_checked {
                                checked = None;
                            }
                            let mut talk_sent = world.script_report().talk.len();
                            let mut stepped = Vec::with_capacity(orders.len());
                            let mut orders = orders.into_iter();
                            let mut paused_by = paused_by;
                            let mut ended = false;
                            for order in orders.by_ref() {
                                let tick = step_order(
                                    &mut world,
                                    order,
                                    &mut checked,
                                    &mut talk_sent,
                                    &paused_by,
                                    host.as_ref(),
                                );
                                paused_by = Break::of(&tick.snapshot);
                                let last = ends(&tick.snapshot, installs);
                                stepped.push(tick);
                                if last {
                                    ended = true;
                                    break;
                                }
                            }
                            let (_, unstepped) = collect_unstepped(orders);
                            let away = Drained {
                                stepped,
                                unstepped,
                                ended,
                            };
                            if give.send(StepEvent::Returned(world, away)).is_err() {
                                break;
                            }
                        }
                        StepCmd::CheckIn {
                            world,
                            installs,
                            generation,
                            reset_checked,
                            paused_by,
                            host,
                        } => {
                            if reset_checked {
                                checked = None;
                            }
                            let talk_sent = world.script_report().talk.len();
                            checked_in = Some(CheckedInWorld {
                                world,
                                installs,
                                generation,
                                cut: false,
                                talk_sent,
                                paused_by,
                                host,
                            });
                        }
                        StepCmd::Orders { generation, orders } => {
                            let state = checked_in
                                .as_mut()
                                .expect("orders without a checked-in world");
                            if state.generation != generation || state.cut {
                                let (count, unstepped) = collect_unstepped(orders.into_iter());
                                if give
                                    .send(StepEvent::Dropped {
                                        generation,
                                        count,
                                        unstepped,
                                    })
                                    .is_err()
                                {
                                    break;
                                }
                                continue;
                            }
                            let mut iter = orders.into_iter();
                            while let Some(order) = iter.next() {
                                let stepped = step_order(
                                    &mut state.world,
                                    order,
                                    &mut checked,
                                    &mut state.talk_sent,
                                    &state.paused_by,
                                    state.host.as_ref(),
                                );
                                state.paused_by = Break::of(&stepped.snapshot);
                                let ended = ends(&stepped.snapshot, state.installs);
                                if ended {
                                    state.cut = true;
                                }
                                if give
                                    .send(StepEvent::Tick {
                                        generation,
                                        stepped: Box::new(stepped),
                                        ended,
                                    })
                                    .is_err()
                                {
                                    return;
                                }
                                if ended {
                                    let (count, unstepped) = collect_unstepped(iter);
                                    if count > 0
                                        && give
                                            .send(StepEvent::Dropped {
                                                generation,
                                                count,
                                                unstepped,
                                            })
                                            .is_err()
                                    {
                                        return;
                                    }
                                    break;
                                }
                            }
                        }
                        StepCmd::CheckOut => {
                            let state = checked_in.take().expect("checked-in world to check out");
                            if give.send(StepEvent::CheckedOut(state.world)).is_err() {
                                break;
                            }
                        }
                    }
                }
            })
            .expect("the sim's step thread");
        Stepper {
            jobs,
            done: Mutex::new(done),
            mode: Mode::Idle,
            next_generation: 1,
            issued_tick: None,
        }
    }

    pub(crate) fn submit_batched(
        slot: &mut WorldSlot,
        stepper: &mut Option<Stepper>,
        orders: Vec<Order>,
        installs: bool,
        reset_checked: bool,
        paused_by: Break,
        host: Option<HostLink>,
    ) {
        let stepper = stepper.get_or_insert_with(Stepper::new);
        debug_assert!(matches!(stepper.mode, Mode::Idle));
        let world = slot.take_world();
        stepper.issued_tick = orders.last().map(|order| order.tick);
        stepper
            .jobs
            .send(StepCmd::RunAndReturn {
                world,
                orders,
                installs,
                reset_checked,
                paused_by,
                host,
            })
            .expect("the sim's step thread runs");
        stepper.mode = Mode::Blocking;
    }

    pub(crate) fn submit_queued(
        slot: &mut WorldSlot,
        stepper: &mut Option<Stepper>,
        orders: Vec<Order>,
        installs: bool,
        reset_checked: bool,
        paused_by: Break,
        host: Option<HostLink>,
    ) {
        let stepper = stepper.get_or_insert_with(Stepper::new);
        let generation = match stepper.mode {
            Mode::Idle => {
                let generation = stepper.next_generation;
                stepper.next_generation += 1;
                let world = slot.take_world();
                stepper
                    .jobs
                    .send(StepCmd::CheckIn {
                        world,
                        installs,
                        generation,
                        reset_checked,
                        paused_by,
                        host,
                    })
                    .expect("the sim's step thread runs");
                stepper.mode = Mode::CheckedIn {
                    generation,
                    in_flight: 0,
                };
                generation
            }
            Mode::CheckedIn { generation, .. } => generation,
            Mode::Blocking => unreachable!("submit_queued while blocking step in progress"),
        };
        if orders.is_empty() {
            return;
        }
        if let Some(last) = orders.last() {
            stepper.issued_tick = Some(last.tick);
        }
        let Mode::CheckedIn { in_flight, .. } = &mut stepper.mode else {
            unreachable!();
        };
        *in_flight += orders.len();
        stepper
            .jobs
            .send(StepCmd::Orders { generation, orders })
            .expect("the sim's step thread runs");
    }

    pub(crate) fn is_checked_in(&self) -> bool {
        matches!(self.mode, Mode::CheckedIn { .. })
    }

    pub(crate) fn in_flight(&self) -> usize {
        match self.mode {
            Mode::CheckedIn { in_flight, .. } => in_flight,
            Mode::Idle | Mode::Blocking => 0,
        }
    }

    pub(crate) fn issued_tick(&self) -> Option<u64> {
        self.issued_tick
    }

    fn apply_event(mode: &mut Mode, event: StepEvent, out: &mut Drained) {
        let Mode::CheckedIn {
            generation: active_gen,
            in_flight,
        } = mode
        else {
            unreachable!("async event while not checked in");
        };
        match event {
            StepEvent::Tick {
                generation,
                stepped,
                ended,
            } if generation == *active_gen => {
                *in_flight = in_flight.checked_sub(1).expect("in_flight underflow");
                if ended {
                    out.ended = true;
                }
                out.stepped.push(*stepped);
            }
            StepEvent::Dropped {
                generation,
                count,
                unstepped,
            } if generation == *active_gen => {
                *in_flight = in_flight.checked_sub(count).expect("in_flight underflow");
                out.unstepped.extend(unstepped);
            }
            StepEvent::Tick { .. } | StepEvent::Dropped { .. } => {}
            StepEvent::Returned(..) | StepEvent::CheckedOut(..) => {
                unreachable!("unexpected lifecycle event while checked in");
            }
        }
    }

    fn drain_ready(&mut self, out: &mut Drained) {
        let rx = self.done.get_mut().expect("the step thread's channel");
        loop {
            match rx.try_recv() {
                Ok(event) => Self::apply_event(&mut self.mode, event, out),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => panic!("the sim's step thread exited"),
            }
        }
    }

    fn drain_cut(&mut self, out: &mut Drained) {
        while self.in_flight() > 0 {
            let event = self
                .done
                .get_mut()
                .expect("the step thread's channel")
                .recv()
                .expect("the sim's step thread answers");
            Self::apply_event(&mut self.mode, event, out);
        }
    }

    pub(crate) fn poll(slot: &mut WorldSlot, stepper: &mut Option<Stepper>) -> Drained {
        let mut out = Drained::empty();
        let Some(stepper) = stepper
            .as_mut()
            .filter(|stepper| matches!(stepper.mode, Mode::CheckedIn { .. }))
        else {
            return out;
        };
        stepper.drain_ready(&mut out);
        stepper.finish(slot, &mut out);
        out
    }

    pub(crate) fn wait_one(slot: &mut WorldSlot, stepper: &mut Option<Stepper>) -> Drained {
        let mut out = Drained::empty();
        let Some(stepper) = stepper
            .as_mut()
            .filter(|stepper| matches!(stepper.mode, Mode::CheckedIn { .. }))
        else {
            return out;
        };
        if stepper.in_flight() == 0 {
            return out;
        }
        if let Some(event) = stepper.next_event(Wait::Unbounded) {
            Self::apply_event(&mut stepper.mode, event, &mut out);
        }
        stepper.drain_ready(&mut out);
        stepper.finish(slot, &mut out);
        out
    }

    /// Takes the ticks in flight as they land, until none is left or `wait`
    /// runs out.
    pub(crate) fn wait_landed(
        slot: &mut WorldSlot,
        stepper: &mut Option<Stepper>,
        wait: Wait,
    ) -> Drained {
        let mut out = Drained::empty();
        let Some(stepper) = stepper
            .as_mut()
            .filter(|stepper| matches!(stepper.mode, Mode::CheckedIn { .. }))
        else {
            return out;
        };
        while stepper.in_flight() > 0 && !out.ended {
            let Some(event) = stepper.next_event(wait) else {
                break;
            };
            Self::apply_event(&mut stepper.mode, event, &mut out);
        }
        stepper.finish(slot, &mut out);
        out
    }

    /// The step thread's next event, or `None` once `Wait::Until` has passed.
    /// On macOS and Linux a timed block keeps the deadline to well under a
    /// millisecond, and the thread uses no processor time while it waits.
    /// On Windows the deadline is kept by yielding instead, because a timed
    /// block there is only as precise as the system timer. That timer ticks
    /// every 15.6 ms unless the process asks for 1 ms with `timeBeginPeriod`,
    /// which the game would then hold for its whole life and pay for in
    /// power. A frame waits only when its ticks are expected to land within
    /// the deadline, so the yielding usually lasts only as long as they take.
    fn next_event(&mut self, wait: Wait) -> Option<StepEvent> {
        let rx = self.done.get_mut().expect("the step thread's channel");
        let Wait::Until(deadline) = wait else {
            return Some(rx.recv().expect("the sim's step thread answers"));
        };
        #[cfg(not(windows))]
        {
            use std::sync::mpsc::RecvTimeoutError;
            let left = deadline.saturating_duration_since(Instant::now());
            match rx.recv_timeout(left) {
                Ok(event) => Some(event),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => panic!("the sim's step thread exited"),
            }
        }
        #[cfg(windows)]
        loop {
            match rx.try_recv() {
                Ok(event) => return Some(event),
                Err(TryRecvError::Empty) if Instant::now() >= deadline => return None,
                Err(TryRecvError::Empty) => std::thread::yield_now(),
                Err(TryRecvError::Disconnected) => panic!("the sim's step thread exited"),
            }
        }
    }

    fn finish(&mut self, slot: &mut WorldSlot, out: &mut Drained) {
        if out.ended {
            self.drain_cut(out);
            self.issued_tick = None;
        }
        slot.append_talk(&out.stepped);
    }

    pub(crate) fn home(slot: &mut WorldSlot, stepper: &mut Option<Stepper>) -> Drained {
        let Some(stepper) = stepper.as_mut() else {
            return Drained::empty();
        };
        match stepper.mode {
            Mode::Idle => Drained::empty(),
            Mode::Blocking => {
                let (world, away) = match stepper
                    .done
                    .get_mut()
                    .expect("the step thread's channel")
                    .recv()
                    .expect("the sim's step thread answers")
                {
                    StepEvent::Returned(world, away) => (world, away),
                    _ => unreachable!("blocking step returned non-blocking event"),
                };
                stepper.mode = Mode::Idle;
                stepper.issued_tick = None;
                slot.put_world(world);
                away
            }
            Mode::CheckedIn { .. } => {
                let mut out = Drained::empty();
                stepper
                    .jobs
                    .send(StepCmd::CheckOut)
                    .expect("the sim's step thread runs");
                loop {
                    let event = stepper
                        .done
                        .get_mut()
                        .expect("the step thread's channel")
                        .recv()
                        .expect("the sim's step thread answers");
                    match event {
                        StepEvent::CheckedOut(world) => {
                            debug_assert_eq!(stepper.in_flight(), 0);
                            stepper.mode = Mode::Idle;
                            stepper.issued_tick = None;
                            slot.put_world(world);
                            return out;
                        }
                        other => Self::apply_event(&mut stepper.mode, other, &mut out),
                    }
                }
            }
        }
    }
}

/// Probes for the persistent async step worker queue (`kjk sim probes --only "sim worker queue"`).
#[cfg(feature = "probes")]
pub fn queue_probes() -> sim::probe::Checks {
    use sim::action::{Action, Verb};
    use sim::determinism::{GROUND, pilot, proving_ground};
    use sim::probe::check;
    use sim::script::actions::{Action as ScriptAction, Queued};
    use sim::{Command, Level, WorldConfig};
    const TURN_DEGREES: f32 = 34.0;

    let setup = sim::determinism::Setup::pinned();
    let order = |tick: u64, input: TickInput| Order {
        tick,
        input: OrderInput::Fixed(input),
        msec: setup.rate.msec(tick),
        prepare: Prepare::default(),
    };

    let mut sync_world = SimWorld::new(setup.world, Level::arena()).expect("sync world");
    let mut async_slot =
        WorldSlot::new(SimWorld::new(setup.world, Level::arena()).expect("async world"));
    let mut stepper = None;
    let mut sync_hashes = Vec::with_capacity(200);
    let mut async_hashes = Vec::with_capacity(200);
    let mut next_tick = 1u64;
    while next_tick <= 200 {
        let end = (next_tick + 4).min(200);
        let mut batch = Vec::new();
        for tick in next_tick..=end {
            let input = pilot(setup.pilot, tick, setup.world.seats);
            let sync_snap = step(
                &mut sync_world,
                tick,
                &input,
                setup.rate.msec(tick),
                StepReason::Authority,
            );
            sync_hashes.push(sync_snap.hash());
            batch.push(order(tick, input));
        }
        Stepper::submit_queued(
            &mut async_slot,
            &mut stepper,
            batch,
            false,
            true,
            Break::default(),
            None,
        );
        let drained = Stepper::wait_one(&mut async_slot, &mut stepper);
        for item in drained.stepped {
            async_hashes.push(item.snapshot.hash());
        }
        next_tick = end + 1;
    }
    let rest = Stepper::home(&mut async_slot, &mut stepper);
    for item in rest.stepped {
        async_hashes.push(item.snapshot.hash());
    }
    let sync_match = async_hashes.len() == 200
        && async_hashes == sync_hashes
        && async_slot.home()
        && async_slot.snapshot().hash() == sync_world.snapshot().hash();

    let mut break_slot = WorldSlot::new(
        SimWorld::new(WorldConfig::one_seat(), Level::arena()).expect("break world"),
    );
    let mut break_stepper = None;
    let mut break_in = TickInput::default();
    break_in.act(Seat(0), Action::Break);
    let mut u1 = TickInput::default();
    u1.act(
        Seat(0),
        Action::Use {
            object: 1,
            verb: Verb::Open,
        },
    );
    let mut u2 = TickInput::default();
    u2.act(
        Seat(0),
        Action::Use {
            object: 2,
            verb: Verb::Open,
        },
    );
    let mut u3 = TickInput::default();
    u3.act(Seat(0), Action::Holster);
    Stepper::submit_queued(
        &mut break_slot,
        &mut break_stepper,
        vec![
            order(1, break_in),
            order(2, u1.clone()),
            order(3, u2.clone()),
            order(4, u3.clone()),
        ],
        false,
        true,
        Break::default(),
        None,
    );
    let first = Stepper::wait_one(&mut break_slot, &mut break_stepper);
    let tail = Stepper::home(&mut break_slot, &mut break_stepper);
    let mut recovered = first.unstepped;
    recovered.extend(tail.unstepped);
    let break_ok = first.ended
        && first.stepped.len() == 1
        && first.stepped[0].snapshot.paused_by == Some(Seat(0))
        && break_stepper.as_ref().is_some_and(|s| s.in_flight() == 0)
        && tail.stepped.is_empty()
        && recovered == vec![u1, u2, u3];

    let mut tr_world =
        SimWorld::new(WorldConfig::one_seat(), proving_ground()).expect("proving ground");
    let tr_snap0 = tr_world.snapshot();
    let player = tr_snap0
        .own(Seat(0))
        .and_then(|e| e.player)
        .expect("own player");
    let look_cmd = sim::combat::mind::looking(&player, 0.0, TURN_DEGREES);
    let walk_cmd = Command {
        forward: 127,
        ..look_cmd
    };
    let mut tr_slot = WorldSlot::new(tr_world);
    let mut tr_stepper = None;
    let mut marker_tail = Vec::new();
    let mut tr_hit = false;
    let mut tr_recovered = Vec::new();
    for tick_base in (1u64..=600).step_by(8) {
        let mut batch = Vec::new();
        let mut expected_inputs = Vec::new();
        for offset in 0..8u64 {
            let tick = tick_base + offset;
            let mut input = TickInput::default();
            input.insert(Seat(0), walk_cmd);
            if offset == 0 {
                input.act(
                    Seat(0),
                    Action::Use {
                        object: sim::determinism::DOOR,
                        verb: Verb::Open,
                    },
                );
            } else {
                input.act(Seat(0), Action::Holster);
            }
            expected_inputs.push(input.clone());
            batch.push(order(tick, input));
        }
        Stepper::submit_queued(
            &mut tr_slot,
            &mut tr_stepper,
            batch,
            true,
            true,
            Break::default(),
            None,
        );
        while tr_stepper.as_ref().is_some_and(|s| s.in_flight() > 0) {
            let d = Stepper::wait_one(&mut tr_slot, &mut tr_stepper);
            for item in &d.stepped {
                if item.snapshot.transition.is_some() {
                    tr_hit = true;
                    let step_idx = usize::try_from(item.snapshot.tick - tick_base).unwrap_or(0);
                    marker_tail = expected_inputs[step_idx + 1..].to_vec();
                }
            }
            if d.ended {
                tr_recovered.extend(d.unstepped);
                break;
            }
        }
        if tr_hit {
            break;
        }
    }
    let _ = Stepper::home(&mut tr_slot, &mut tr_stepper);
    let tr_ok = tr_hit
        && !marker_tail.is_empty()
        && tr_recovered == marker_tail
        && tr_snap0.place.is_some_and(|p| p.module == GROUND);

    let mut co_slot = WorldSlot::new(SimWorld::new(setup.world, Level::arena()).expect("co world"));
    let mut co_stepper = None;
    let batch = (1..=16u64)
        .map(|tick| order(tick, pilot(setup.pilot, tick, setup.world.seats)))
        .collect();
    Stepper::submit_queued(
        &mut co_slot,
        &mut co_stepper,
        batch,
        false,
        true,
        Break::default(),
        None,
    );
    let partial = Stepper::poll(&mut co_slot, &mut co_stepper);
    let drained = Stepper::home(&mut co_slot, &mut co_stepper);
    let mut co_ticks: Vec<u64> = partial
        .stepped
        .into_iter()
        .map(|s| s.snapshot.tick)
        .collect();
    co_ticks.extend(drained.stepped.into_iter().map(|s| s.snapshot.tick));
    let co_ok = co_slot.home()
        && co_ticks == (1..=16u64).collect::<Vec<_>>()
        && co_slot.snapshot().tick == 16;

    let talk_level =
        proving_ground().with_scripts(sim::probe::library_of(Vec::new(), Default::default()));
    let mut talk_world = SimWorld::new(WorldConfig::one_seat(), talk_level).expect("talk world");
    let speaker = talk_world.snapshot().own(Seat(0)).expect("own avatar").id.0;
    let mut state = talk_world.script_state().clone();
    state.actions.entry(speaker).or_default().push(Queued {
        action: ScriptAction::Bark { strref: 100 },
        started_ms: None,
    });
    talk_world.set_script_state(state);
    let mut talk_slot = WorldSlot::new(talk_world);
    let mut talk_stepper = None;
    Stepper::submit_queued(
        &mut talk_slot,
        &mut talk_stepper,
        vec![
            order(1, TickInput::default()),
            order(2, TickInput::default()),
        ],
        false,
        true,
        Break::default(),
        None,
    );
    let mut streamed = Vec::new();
    while talk_stepper.as_ref().is_some_and(|s| s.in_flight() > 0) {
        let d = Stepper::wait_one(&mut talk_slot, &mut talk_stepper);
        for item in d.stepped {
            streamed.extend(item.talk);
        }
    }
    let slot_talk_away = talk_slot.talk().to_vec();
    let tail = Stepper::home(&mut talk_slot, &mut talk_stepper);
    for item in tail.stepped {
        streamed.extend(item.talk);
    }
    let world_talk_len = talk_slot.script_report().talk.len();
    let talk_ok = streamed.len() == 1
        && world_talk_len == 1
        && slot_talk_away == talk_slot.script_report().talk
        && streamed == talk_slot.script_report().talk;

    let arena = Level::arena();
    let mut host_world = SimWorld::new(WorldConfig::one_seat(), arena.clone()).expect("host world");
    let host_start = host_world.snapshot();
    let mut solo = crate::solo::Solo::new(
        &arena,
        net::session::LevelRequest::Stage(arena.id()),
        setup.rate,
        &host_start,
        None,
        &std::env::temp_dir(),
    )
    .expect("solo");
    for _ in 0..8 {
        solo.hold(false);
        solo.pump();
        if solo.playing() {
            break;
        }
    }
    let hosted = solo.shared_hosted();
    let host_link = HostLink {
        hosted: hosted.clone(),
        waker: Some(net::io::Waker::new()),
    };
    let live_order = |tick: u64| Order {
        tick,
        input: OrderInput::Live,
        msec: setup.rate.msec(tick),
        prepare: Prepare::default(),
    };
    let mut host_slot = WorldSlot::new(host_world);
    let mut host_stepper = None;
    Stepper::submit_queued(
        &mut host_slot,
        &mut host_stepper,
        vec![live_order(1)],
        false,
        true,
        Break::default(),
        Some(host_link.clone()),
    );
    let d1 = Stepper::wait_one(&mut host_slot, &mut host_stepper);
    let ring_after_t1 = crate::net_thread::lock(&hosted).server().held();
    let host_t1_ok = d1.stepped.len() == 1
        && d1.stepped[0].published_epoch.is_some()
        && d1.stepped[0].snapshot.tick == 1
        && d1.stepped[0].snapshot.paused_by.is_none()
        && ring_after_t1 == 2;
    if let Some(first) = d1.stepped.first() {
        solo.published_stepped(
            &first.snapshot,
            None,
            first.published_epoch.expect("published epoch"),
        );
    }
    solo.act(Action::Break);
    Stepper::submit_queued(
        &mut host_slot,
        &mut host_stepper,
        vec![live_order(2), live_order(3), live_order(4)],
        false,
        true,
        Break::default(),
        Some(host_link),
    );
    let d2 = Stepper::wait_one(&mut host_slot, &mut host_stepper);
    let ring_after_t2 = crate::net_thread::lock(&hosted).server().held();
    let host_t2_cut_ok = d2.ended
        && d2.stepped.len() == 1
        && d2.stepped[0].published_epoch.is_some()
        && d2.stepped[0].snapshot.tick == 2
        && d2.stepped[0].snapshot.paused_by == Some(Seat(0))
        && d2.unstepped.is_empty()
        && host_stepper.as_ref().is_some_and(|s| s.in_flight() == 0)
        && ring_after_t2 >= 2;
    let host_tail = Stepper::home(&mut host_slot, &mut host_stepper);
    let host_ok = host_t1_ok
        && host_t2_cut_ok
        && host_tail.stepped.is_empty()
        && host_slot.home()
        && host_slot.snapshot().tick == 2;

    // 7. Hosted async transition & direct notice publishing before snapshot.
    let pg = proving_ground().with_scripts(sim::probe::library_of(Vec::new(), Default::default()));
    let mut tr_host_world = SimWorld::new(WorldConfig::one_seat(), pg.clone()).expect("tr host");
    let tr_speaker = tr_host_world.snapshot().own(Seat(0)).expect("avatar").id.0;
    let mut tr_state = tr_host_world.script_state().clone();
    tr_state
        .actions
        .entry(tr_speaker)
        .or_default()
        .push(Queued {
            action: ScriptAction::Sound {
                resref: "as_pl_chime".into(),
            },
            started_ms: None,
        });
    tr_host_world.set_script_state(tr_state);
    let tr_host_start = tr_host_world.snapshot();
    let mut tr_solo = crate::solo::Solo::new(
        &pg,
        net::session::LevelRequest::Stage(pg.id()),
        setup.rate,
        &tr_host_start,
        None,
        &std::env::temp_dir(),
    )
    .expect("tr solo");
    for _ in 0..8 {
        tr_solo.hold(false);
        tr_solo.pump();
        if tr_solo.playing() {
            break;
        }
    }
    let tr_host_link = HostLink {
        hosted: tr_solo.shared_hosted(),
        waker: Some(net::io::Waker::new()),
    };
    let mut tr_host_slot = WorldSlot::new(tr_host_world);
    let mut tr_host_stepper = None;
    tr_solo.command(1, None);
    Stepper::submit_queued(
        &mut tr_host_slot,
        &mut tr_host_stepper,
        vec![live_order(1)],
        true,
        true,
        Break::default(),
        Some(tr_host_link.clone()),
    );
    let d_sound = Stepper::wait_one(&mut tr_host_slot, &mut tr_host_stepper);
    let mut host_sounds_left_in_landed = d_sound
        .stepped
        .iter()
        .flat_map(|item| &item.notices)
        .filter(|(_, n)| matches!(n, Notice::Sound(_)))
        .count();
    tr_solo.pump();
    let mut host_sounds_direct = tr_solo.take_sounds().len();
    let mut host_tr_hit = false;
    for tick_base in (2u64..=600).step_by(8) {
        tr_solo.act(Action::Use {
            object: sim::determinism::DOOR,
            verb: Verb::Open,
        });
        for offset in 0..8u64 {
            tr_solo.command(tick_base + offset, Some(walk_cmd));
        }
        let batch: Vec<Order> = (0..8u64)
            .map(|offset| live_order(tick_base + offset))
            .collect();
        Stepper::submit_queued(
            &mut tr_host_slot,
            &mut tr_host_stepper,
            batch,
            true,
            true,
            Break::default(),
            Some(tr_host_link.clone()),
        );
        while tr_host_stepper.as_ref().is_some_and(|s| s.in_flight() > 0) {
            let d = Stepper::wait_one(&mut tr_host_slot, &mut tr_host_stepper);
            for item in &d.stepped {
                if item
                    .notices
                    .iter()
                    .any(|(_, n)| matches!(n, Notice::Sound(_)))
                {
                    host_sounds_left_in_landed += 1;
                }
                if item.snapshot.transition.is_some() {
                    host_tr_hit = item.published_epoch.is_some();
                }
            }
            tr_solo.pump();
            host_sounds_direct += tr_solo.take_sounds().len();
            if d.ended {
                break;
            }
        }
        if host_tr_hit {
            break;
        }
    }
    let _ = Stepper::home(&mut tr_host_slot, &mut tr_host_stepper);
    let host_notice_tr_ok =
        host_tr_hit && host_sounds_direct > 0 && host_sounds_left_in_landed == 0;

    // 8. WorldSlot::talk stays synced across direct main-thread steps (replay path).
    let direct_level =
        proving_ground().with_scripts(sim::probe::library_of(Vec::new(), Default::default()));
    let mut direct_world = SimWorld::new(WorldConfig::one_seat(), direct_level).expect("direct");
    let direct_speaker = direct_world.snapshot().own(Seat(0)).expect("avatar").id.0;
    let mut dstate = direct_world.script_state().clone();
    dstate
        .actions
        .entry(direct_speaker)
        .or_default()
        .push(Queued {
            action: ScriptAction::Bark { strref: 100 },
            started_ms: None,
        });
    direct_world.set_script_state(dstate);
    let mut direct_slot = WorldSlot::new(direct_world);
    step(
        &mut direct_slot,
        1,
        &TickInput::default(),
        8,
        StepReason::Replay,
    );
    let direct_talk_ok = direct_slot.home() && direct_slot.talk().len() == 1;

    vec![
        (
            "async_matches_sync",
            check(
                sync_match,
                format!(
                    "async hashes={}, sync_end={}",
                    async_hashes.len(),
                    sync_world.snapshot().tick
                ),
            ),
        ),
        (
            "cut_on_break_returns_unstepped_actions",
            check(break_ok, format!("break cut ok={break_ok}")),
        ),
        (
            "cut_on_transition_in_proving_ground",
            check(
                tr_ok,
                format!(
                    "tr_hit={tr_hit}, recovered={}, expected={}",
                    tr_recovered.len(),
                    marker_tail.len()
                ),
            ),
        ),
        (
            "checkout_drains_in_flight_before_save",
            check(
                co_ok,
                format!("ticks={co_ticks:?}, home={}", co_slot.home()),
            ),
        ),
        (
            "talk_streams_while_checked_in",
            check(
                talk_ok,
                format!("streamed={}, report={world_talk_len}", streamed.len()),
            ),
        ),
        (
            "host_async_publishes_directly_and_cuts_on_break",
            check(
                host_ok,
                format!(
                    "t1={host_t1_ok}, t2_cut={host_t2_cut_ok} (ended={}, len={}, paused={:?}, ring={ring_after_t2}, in_flight={:?}), home={}",
                    d2.ended,
                    d2.stepped.len(),
                    d2.stepped.first().and_then(|s| s.snapshot.paused_by),
                    host_stepper.as_ref().map(Stepper::in_flight),
                    host_slot.home()
                ),
            ),
        ),
        (
            "host_async_publishes_notices_before_snapshot_and_cuts_on_transition",
            check(
                host_notice_tr_ok,
                format!(
                    "tr={host_tr_hit}, direct_sounds={host_sounds_direct}, leftover={host_sounds_left_in_landed}"
                ),
            ),
        ),
        (
            "world_slot_talk_tracks_direct_steps_and_checked_in",
            check(direct_talk_ok, format!("len={}", direct_slot.talk().len())),
        ),
    ]
}
