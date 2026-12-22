//! Probes of what the host and the client send when the link is slow, cut
//! or full: messages that must not be lost, keyframes that must not repeat,
//! and queues that must stay short.
//!
//! `Table` plays a real host and real clients over a `SimNet`, a
//! millisecond of virtual time at a time. The probes of what a peer may do
//! that no client of ours does use a `Hand`.

use super::*;
use crate::probes::Probes;

/// The virtual time between two turns of a `Table`.
const TURN_US: u64 = 1_000;
/// The virtual time between two ticks of the host's world, and between two
/// frames of a guest.
const TICK_US: u64 = 8_000;

pub(super) fn run(probes: &mut Probes) {
    client_window_full(probes);
    stall_timer_progress(probes);
    effects_do_not_disconnect(probes);
    resync_flood(probes);
    resync_then_old_confirm(probes);
    loaded_unknown_tick(probes);
    seat_commands_unique(probes);
    views_last_as_long_as_the_ring(probes);
    no_busy_loop(probes);
    filtered_join_agrees(probes);
    action_flood(probes);
    reports_with_large_snapshots(probes);
}

// ---------------------------------------------------------------------------
// A host and its guests over a link.

/// A guest of a `Table`: where it is, its client, and what it heard.
struct Guest {
    at: Peer,
    link: Conditions,
    client: Client,
    /// How long it builds a level.
    loads_us: u64,
    /// The levels it builds, by when they are done.
    levels: VecDeque<(NetTime, String)>,
    heard: Vec<(NetTime, ClientEvent)>,
}

/// A host with its world and its guests, in virtual time.
struct Table {
    server: Server,
    net: SimNet,
    host_at: Peer,
    now: NetTime,
    guests: Vec<Guest>,
    world: SimWorld,
    tick: u64,
    /// The levels the world goes through, and which it is in.
    levels: Vec<Level>,
    level: usize,
    /// When the next tick is due; none while the world is stopped.
    steps_at: Option<NetTime>,
    /// When the host has built the level it installs.
    built_at: Option<NetTime>,
    happened: Vec<(NetTime, ServerEvent)>,
    /// The players' actions the host took.
    actions: Vec<(Seat, sim::action::Action)>,
}

/// How long a `Table`'s host builds a level.
const HOST_BUILDS_US: u64 = 100_000;

impl Table {
    /// A host of `seats` seats and `wanderers` creatures in the first of
    /// `levels`, which waits `load_wait_us` for a guest that loads.
    fn new(seats: u8, wanderers: u16, load_wait_us: u64, levels: Vec<Level>) -> Table {
        let mut setup = pinned::Setup::pinned().world;
        setup.seats = seats;
        setup.wanderers = wanderers.into();
        let world = SimWorld::new(setup, levels[0].clone())
            .unwrap_or_else(|error| panic!("the probe's world: {error}"));
        Table::of(world, seats, load_wait_us, levels)
    }

    /// A host of `world`, which is in the first of `levels`.
    fn of(mut world: SimWorld, seats: u8, load_wait_us: u64, levels: Vec<Level>) -> Table {
        let mut server = Server::new(
            ServerConfig {
                load_wait_us,
                ..config_of(seats)
            },
            LevelRequest::Stage(levels[0].id()),
        );
        let first = world.snapshot();
        server.stepped(NetTime(0), &TickInput::default(), &first);
        let mut net = SimNet::new(9);
        Table {
            server,
            host_at: net.endpoint(),
            net,
            now: NetTime(0),
            guests: Vec::new(),
            world,
            tick: first.tick,
            levels,
            level: 0,
            steps_at: Some(NetTime(TICK_US)),
            built_at: None,
            happened: Vec::new(),
            actions: Vec::new(),
        }
    }

    /// A guest connects over `link`; it builds a level in `loads_us`.
    fn join(&mut self, link: Conditions, loads_us: u64) -> usize {
        let at = self.net.endpoint();
        self.net.set_link(self.host_at, at, link);
        let index = self.guests.len();
        let client = Client::connect(
            credentials(&format!("guest {index}")),
            self.host_at,
            index as u64 + 1,
            self.now,
            ClientConfig::default(),
        )
        .unwrap_or_else(|error| panic!("the probe's guest: {error}"));
        self.guests.push(Guest {
            at,
            link,
            client,
            loads_us,
            levels: VecDeque::new(),
            heard: Vec::new(),
        });
        index
    }

    /// Cuts what `guest` sends (`up`) and what it is sent (`down`), or lets
    /// it through again.
    fn cut(&mut self, guest: usize, up: bool, down: bool) {
        let Guest { at, link, .. } = self.guests[guest];
        let of = |cut: bool| Conditions {
            loss_ppm: if cut { 1_000_000 } else { link.loss_ppm },
            ..link
        };
        self.net.set_path(at, self.host_at, of(up));
        self.net.set_path(self.host_at, at, of(down));
    }

    /// The host stops its world and starts on the next of `levels`.
    fn install(&mut self) {
        self.level += 1;
        self.server.installing(InstallRequest {
            game: "kjk".into(),
            module: self.levels[self.level].id().name,
            arrival: String::new(),
            seats: self.server.seats(),
            players: 1,
        });
        self.steps_at = None;
        self.built_at = Some(self.now.plus(HOST_BUILDS_US));
    }

    /// Plays `us` of virtual time. `each` is called before every tick.
    fn run(&mut self, us: u64, mut each: impl FnMut(&mut Table)) {
        let end = self.now.plus(us);
        while self.now < end {
            self.now = self.now.plus(TURN_US);
            self.receive();
            self.build();
            if self.steps_at.is_some_and(|at| self.now >= at) {
                self.steps_at = Some(self.now.plus(TICK_US));
                each(self);
                self.step();
            }
            self.play();
            self.send();
        }
    }

    fn receive(&mut self) {
        self.net.advance_to(self.now);
        while let Some(datagram) = self.net.recv(self.host_at) {
            (self.server).receive(datagram.at, datagram.from, &datagram.bytes);
        }
        for guest in &mut self.guests {
            while let Some(datagram) = self.net.recv(guest.at) {
                (guest.client).receive(datagram.at, datagram.from, &datagram.bytes);
            }
        }
    }

    /// Commits an install once the host has built its level, and starts the
    /// world again once the server lets it.
    fn build(&mut self) {
        if self.built_at.is_some_and(|at| self.now >= at) {
            self.built_at = None;
            let level = self.levels[self.level].clone();
            let after = (self.world.install(level.clone(), None))
                .unwrap_or_else(|error| panic!("the probe's install: {error}"));
            if let Some(announcement) = sim::Announcement::new(&level, None, &after) {
                self.server.installed(self.now, announcement, &after);
            }
        } else if self.built_at.is_none()
            && self.steps_at.is_none()
            && self.server.can_step(self.now)
        {
            self.steps_at = Some(self.now.plus(TICK_US));
        }
    }

    fn step(&mut self) {
        self.tick += 1;
        let input = self.server.commands_for(self.tick);
        self.actions.extend(self.server.actions());
        let msec = TickRate::default().msec(self.tick);
        let reason = StepReason::Authority;
        let snapshot = step(&mut self.world, self.tick, &input, msec, reason);
        self.server.stepped(self.now, &input, &snapshot);
    }

    /// The guests hear, build their levels and draw their frames.
    fn play(&mut self) {
        let now = self.now;
        while let Some(event) = self.server.poll_event() {
            self.happened.push((now, event));
        }
        for guest in &mut self.guests {
            while let Some(event) = guest.client.poll_event() {
                let level = match &event {
                    ClientEvent::NeedLevel(LevelRequest::Stage(id)) => Some(id.name.clone()),
                    ClientEvent::NeedLevel(LevelRequest::Module(asked)) => {
                        Some(asked.module.clone())
                    }
                    ClientEvent::Installing(request) => Some(request.module.clone()),
                    _ => None,
                };
                if let Some(level) = level {
                    guest.levels.push_back((now.plus(guest.loads_us), level));
                }
                guest.heard.push((now, event));
            }
            while let Some((_, name)) = guest.levels.pop_front_if(|(at, _)| now >= *at) {
                let level = (self.levels.iter())
                    .find(|level| level.id().name == name)
                    .cloned();
                (guest.client).provide_level(now, level.ok_or_else(|| format!("no level {name}")));
            }
            if now.0.is_multiple_of(TICK_US) {
                let _ = guest.client.frame(now, Command::default());
            }
        }
    }

    fn send(&mut self) {
        while let Some((to, bytes)) = self.server.poll_transmit(self.now) {
            self.net.send(self.host_at, to, &bytes);
        }
        for guest in &mut self.guests {
            while let Some((to, bytes)) = guest.client.poll_transmit(self.now) {
                self.net.send(guest.at, to, &bytes);
            }
        }
    }

    /// `guest`'s connection as the host counts it; none once it left.
    fn connection(&self, guest: usize) -> Option<super::super::server::ConnectionView> {
        let at = self.guests[guest].at;
        (self.server.stats().connections.into_iter()).find(|connection| connection.peer == at)
    }

    /// The keyframes the host sent `guest`.
    fn keyframes(&self, guest: usize) -> u64 {
        (self.connection(guest)).map_or(0, |connection| connection.stats.keyframes)
    }

    /// Why guests left, in order.
    fn left(&self) -> Vec<String> {
        (self.happened.iter())
            .filter_map(|(_, event)| match event {
                ServerEvent::Left { why, .. } => Some(why.to_string()),
                _ => None,
            })
            .collect()
    }

    /// Whether `guest` plays: its client has a next tick to predict.
    fn plays(&self, guest: usize) -> bool {
        let client = &self.guests[guest].client;
        client.running() && client.next_tick().is_some()
    }
}

/// The arena, then the proving ground.
fn arena_then_ground() -> Vec<Level> {
    vec![Level::arena(), pinned::proving_ground()]
}

/// A link that delays each packet `delay_ms`, and nothing else.
fn delayed(delay_ms: u64) -> Conditions {
    conditions(delay_ms, 0, 0, 1)
}

/// `bytes` bytes of explored map that no codec makes smaller. Two calls
/// with different seeds have nothing in common.
fn explored(bytes: usize, seed: u64) -> Arc<Vec<sim::fog::Explored>> {
    /// A grid of 7,905 bytes.
    const CELLS: [u8; 2] = [248, 255];
    const GRID: usize = CELLS[0] as usize * CELLS[1] as usize / 8;
    let grids = (0..bytes.div_ceil(GRID)).map(|index| {
        let mut bits = vec![0; GRID];
        blake3::Hasher::new()
            .update(&seed.to_le_bytes())
            .update(&index.to_le_bytes())
            .finalize_xof()
            .fill(&mut bits);
        sim::fog::Explored::from_cells(&format!("probe{index:06}"), CELLS, |column, row| {
            let at = row * usize::from(CELLS[0]) + column;
            bits[at / 8] & 1 << (at % 8) != 0
        })
    });
    Arc::new(grids.collect())
}

// ---------------------------------------------------------------------------
// Peers driven by hand.

/// Steps a hand-driven host's world, which changes nothing but its tick,
/// `ticks` times. `each` is called before every tick with the tick's number.
/// The host's packets reach the hands and the hands' packets reach the host
/// at once.
fn walk(
    (server, hands, snapshot): (&mut Server, &mut [Hand], &mut Snapshot),
    now: &mut NetTime,
    ticks: u64,
    mut each: impl FnMut(&mut Server, &mut [Hand], &mut Snapshot, NetTime),
) {
    for _ in 0..ticks {
        *now = now.plus(TICK_US);
        snapshot.tick += 1;
        snapshot.time_ms += TICK_US / 1_000;
        each(server, hands, snapshot, *now);
        server.stepped(*now, &TickInput::default(), snapshot);
        carry(server, hands, *now);
    }
}

/// Carries what the host and the hands have to send at `now`.
fn carry(server: &mut Server, hands: &mut [Hand], now: NetTime) {
    while let Some((to, bytes)) = server.poll_transmit(now) {
        if let Some(hand) = hands.iter_mut().find(|hand| hand.at == to) {
            hand.take(now, &bytes);
        }
    }
    for hand in hands {
        hand.keep(server, now);
    }
}

/// `hand` confirms the snapshot of `tick`, as a client's commands do.
fn confirm(server: &mut Server, hand: &mut Hand, now: NetTime, commands: &Commands) {
    let mut payload = Vec::new();
    commands.encode(&mut payload);
    let _ = hand.link.queue_unreliable(frame::COMMANDS, &payload);
    hand.keep(server, now);
}

/// The keyframes the host sent its first player.
fn keyframes(server: &Server) -> u64 {
    (server.stats().connections.first()).map_or(0, |connection| connection.stats.keyframes)
}

// ---------------------------------------------------------------------------
// The probes.

/// D1. A guest's own packets are lost for 3 s while it plays on. It takes
/// 300 actions meanwhile, more than its link's window has room for. Later it
/// does so again while the host changes the module.
fn client_window_full(probes: &mut Probes) {
    const ACTIONS: u32 = 300;
    let mut table = Table::new(1, 8, 30_000_000, arena_then_ground());
    let guest = table.join(delayed(20), 0);
    table.run(1_000_000, |_| {});
    let joined = table.plays(guest);
    let act = |table: &mut Table| {
        for n in 0..ACTIONS {
            table.guests[guest]
                .client
                .act(sim::action::Action::TakeAll(n));
        }
    };
    table.cut(guest, true, false);
    act(&mut table);
    table.run(3_000_000, |_| {});
    table.cut(guest, false, false);
    table.run(3_000_000, |_| {});
    let taken: Vec<sim::action::Action> = std::mem::take(&mut table.actions)
        .into_iter()
        .map(|(_, action)| action)
        .collect();
    let all: Vec<_> = (0..ACTIONS).map(sim::action::Action::TakeAll).collect();
    table.cut(guest, true, false);
    act(&mut table);
    table.install();
    table.run(3_000_000, |_| {});
    table.cut(guest, false, false);
    table.run(3_000_000, |_| {});
    let loaded = table.connection(guest).and_then(|c| c.loaded);
    probes.check(
        "a client's full window loses nothing",
        "the host takes all 300 actions of a player whose packets were lost for 3 s, in order, and hears that the player loaded a module installed meanwhile",
        joined && taken == all && loaded == Some(table.server.epoch()) && table.left().is_empty(),
        format!(
            "joined: {joined}, {} of {ACTIONS} actions (in order: {}), loaded epoch {loaded:?} of {}, left: {:?}",
            taken.len(),
            taken == all[..taken.len().min(all.len())],
            table.server.epoch(),
            table.left()
        ),
    );
}

/// D2 (c). The host tells a player more than the link's window has room for,
/// for 10 s, and every message arrives. The connection must stay open. When
/// the player's acks stop, the queue does not move, and the connection must
/// end.
fn stall_timer_progress(probes: &mut Probes) {
    let text = "n".repeat(900);
    let mut table = Table::new(1, 0, 1_000_000, arena_then_ground());
    let guest = table.join(delayed(50), 0);
    table.run(1_000_000, |_| {});
    let mut told = 0usize;
    let mut fill = |table: &mut Table| {
        while (table.connection(guest)).is_some_and(|c| c.control_queued < 40) {
            table.server.notice(Seat(0), &text);
            told += 1;
        }
    };
    table.run(10_000_000, &mut fill);
    let moving = table.left();
    let heard = (table.guests[guest].heard.iter())
        .filter(|(_, event)| matches!(event, ClientEvent::Notice(_)))
        .count();
    table.cut(guest, true, false);
    table.run(4_800_000, fill);
    let stopped = table.left();
    probes.check(
        "a control queue that moves does not end the connection",
        "with about 40 messages queued for 10 s the connection stays while they arrive; once none is acked it ends after 4 s",
        moving.is_empty() && heard > 256 && stopped.iter().any(|why| why.contains("stalled")),
        format!("{told} told, {heard} heard, left while moving: {moving:?}, then: {stopped:?}"),
    );
}

/// D2 (d). 400 mines go off in 0.8 s while the link is down for a second.
fn effects_do_not_disconnect(probes: &mut Probes) {
    let mut table = Table::new(1, 0, 1_000_000, arena_then_ground());
    let guest = table.join(delayed(20), 0);
    table.run(1_000_000, |_| {});
    table.cut(guest, true, true);
    let mut told = 0;
    table.run(1_000_000, |table| {
        for _ in 0..4 {
            if told < 400 {
                told += 1;
                let mine = sim::notice::Explosion::new(told, 1, [0.0; 3]);
                table.server.explosion(Seat(0), mine);
            }
        }
    });
    table.server.notice(Seat(0), "after");
    table.cut(guest, false, false);
    table.run(2_000_000, |_| {});
    let noticed = (table.guests[guest].heard.iter())
        .any(|(_, event)| matches!(event, ClientEvent::Notice(text) if text == "after"));
    probes.check(
        "sounds and explosions do not end a connection",
        "after 400 explosions during a second without a link the player is still there, and hears the notice sent after them",
        table.left().is_empty() && noticed && table.plays(guest),
        format!("{told} explosions, noticed: {noticed}, left: {:?}", table.left()),
    );
}

/// D6. A peer asks for a keyframe 1,000 times in 10 s.
fn resync_flood(probes: &mut Probes) {
    let Some((mut server, hand, mut snapshot)) = loaded_host() else {
        probes.check("resync flood", "a loaded host", false, "none".into());
        return;
    };
    let mut hands = [hand];
    let mut now = NetTime(0);
    let mut asked = 0;
    let at = (&mut server, &mut hands[..], &mut snapshot);
    walk(at, &mut now, 1_250, |server, hands, snapshot, now| {
        if !snapshot.tick.is_multiple_of(5) {
            asked += 1;
            hands[0].send(server, now, &Message::Resync);
        }
    });
    let sent = keyframes(&server);
    probes.check(
        "a flood of resyncs",
        "1,000 resyncs in 10 s start at most 6 keyframes",
        (1..=6).contains(&sent),
        format!("{asked} resyncs, {sent} keyframes"),
    );
}

/// D6. A commands frame sent before a `Resync` arrives after it and confirms
/// a snapshot from before it. The client waits for the keyframe it asked
/// for, so the host must send one, now and at the next `Resync`.
fn resync_then_old_confirm(probes: &mut Probes) {
    let Some((mut server, hand, mut snapshot)) = loaded_host() else {
        probes.check("resync, old confirm", "a loaded host", false, "none".into());
        return;
    };
    let mut hands = [hand];
    let mut now = NetTime(0);
    let mut sent = Vec::new();
    for _ in 0..2 {
        let at = (&mut server, &mut hands[..], &mut snapshot);
        walk(at, &mut now, 300, |server, hands, snapshot, now| {
            let newest = Commands::new(0, snapshot.tick.checked_sub(1));
            confirm(server, &mut hands[0], now, &newest);
        });
        let before = keyframes(&server);
        let old = Commands::new(0, Some(snapshot.tick));
        hands[0].send(&mut server, now, &Message::Resync);
        confirm(&mut server, &mut hands[0], now, &old);
        let at = (&mut server, &mut hands[..], &mut snapshot);
        walk(at, &mut now, 10, |_, _, _, _| {});
        sent.push(keyframes(&server) - before);
    }
    probes.check(
        "a resync, then an older confirmation",
        "each of two resyncs gets one keyframe, although a confirmation from before it arrives after it",
        sent == [1, 1],
        format!("keyframes after each resync: {sent:?}"),
    );
}

/// D8. A `Loaded` names a snapshot that left the host's ring, 300 ticks
/// back. The host cannot compare it, so it sends a keyframe, unless the
/// player has confirmed a newer snapshot of the same epoch since.
fn loaded_unknown_tick(probes: &mut Probes) {
    let after = |confirms: bool| -> Option<(u64, Option<u16>)> {
        let (mut server, mut snapshot) = one_seat();
        let mut now = NetTime(0);
        let hand = Hand::join(&mut server, now, Peer::Local(1), None).ok()?;
        let mut hands = [hand];
        let at = (&mut server, &mut hands[..], &mut snapshot);
        walk(at, &mut now, 310, |_, _, _, _| {});
        if confirms {
            let newest = Commands::new(0, Some(snapshot.tick));
            confirm(&mut server, &mut hands[0], now, &newest);
        }
        let before = keyframes(&server);
        let loaded = Message::Loaded {
            epoch: 0,
            tick: snapshot.tick - 300,
            check: crate::codec::Check([7; 8]),
        };
        hands[0].send(&mut server, now, &loaded);
        let at = (&mut server, &mut hands[..], &mut snapshot);
        walk(at, &mut now, 10, |_, _, _, _| {});
        let loaded = server.stats().connections.first()?.loaded;
        Some((keyframes(&server) - before, loaded))
    };
    let (unconfirmed, confirmed) = (after(false), after(true));
    probes.check(
        "a loaded world the host no longer has",
        "one keyframe when nothing newer is confirmed, none when a newer snapshot is; the player counts as loaded both times",
        unconfirmed == Some((1, Some(0))) && confirmed == Some((0, Some(0))),
        format!("keyframes and epoch: {unconfirmed:?}, with a newer one confirmed: {confirmed:?}"),
    );
}

/// D9. A guest joins a world that has left a module, so it knows only the
/// digest of the modules left. The next install ends in a keyframe of the
/// install's own tick.
fn seat_commands_unique(probes: &mut Probes) {
    let mut table = midgame(1, 8);
    let guest = table.join(delayed(20), 0);
    table.run(1_000_000, |_| {});
    let joined = table.plays(guest);
    table.install();
    let mut twice = 0;
    table.run(1_000_000, |table| {
        let ticks = table.guests[guest].client.seat_command_ticks();
        twice += usize::from(ticks.windows(2).any(|pair| pair[0] >= pair[1]));
    });
    probes.check(
        "seat commands kept once a tick",
        "after an install that ends in a keyframe no tick's seat commands are kept twice",
        joined && table.plays(guest) && twice == 0,
        format!(
            "joined: {joined}, plays: {}, frames with a tick twice: {twice}",
            table.plays(guest)
        ),
    );
}

/// A host whose world came to the proving ground from another module, so it
/// keeps the module it left. Its next install goes back there.
fn midgame(seats: u8, wanderers: u16) -> Table {
    let (first, second) = (
        pinned::proving_ground_named(STASHED_GROUND),
        pinned::proving_ground(),
    );
    let mut setup = pinned::Setup::pinned().world;
    setup.seats = seats;
    setup.wanderers = wanderers.into();
    let world = SimWorld::new(setup, first.clone()).and_then(|mut world| {
        world.install(second.clone(), None)?;
        Ok(world)
    });
    let world = world.unwrap_or_else(|error| panic!("the probe's world: {error}"));
    Table::of(world, seats, 5_000_000, vec![second, first])
}

/// D10. A guest of a session of five seats is not heard for 1.5 s. The host
/// still has the snapshot the guest confirmed last, so it needs no keyframe.
fn views_last_as_long_as_the_ring(probes: &mut Probes) {
    let mut table = Table::new(5, 8, 1_000_000, arena_then_ground());
    let guest = table.join(delayed(20), 0);
    table.run(3_000_000, |_| {});
    let (joined, before) = (table.plays(guest), table.keyframes(guest));
    table.cut(guest, true, false);
    table.run(1_500_000, |_| {});
    table.cut(guest, false, false);
    table.run(1_000_000, |_| {});
    let sent = table.keyframes(guest) - before;
    probes.check(
        "views last as long as the snapshots",
        "a guest in a session of 5 seats that is not heard for 1.5 s gets no new keyframe",
        joined && sent == 0 && table.plays(guest),
        format!(
            "joined: {joined}, {sent} new keyframes, left: {:?}",
            table.left()
        ),
    );
}

/// D11. A player's window is full, with messages waiting behind it, and the
/// host owes the player a keyframe. Two notices of 3 MiB fill the window's
/// bytes, and 256 short ones its messages.
fn no_busy_loop(probes: &mut Probes) {
    for (full, notices, len) in [("bytes", 3, 3 << 20), ("messages", 300, 20)] {
        let Some((mut server, hand, snapshot)) = loaded_host() else {
            probes.check("no busy loop", "a loaded host", false, "none".into());
            return;
        };
        for _ in 0..notices {
            server.notice(Seat(0), &"n".repeat(len));
        }
        let (idle, jobs) = net_thread_wakes(server, hand, snapshot);
        probes.check(
            &format!("a window full of {full} does not keep the net thread awake"),
            "in a second at most 2,000 wakes with nothing to do (a thread that never sleeps has 20,000), and 2 encoded keyframes",
            idle <= 2_000 && jobs <= 2,
            format!("{idle} wakes with nothing to do, {jobs} encode jobs"),
        );
    }
}

/// How often a host's net thread wakes with nothing to do, in a second in
/// which its player acks nothing and waits for a keyframe, and how many
/// snapshots it encodes. The thread sleeps until `next_deadline`, and at
/// least 50 µs.
fn net_thread_wakes(mut server: Server, mut hand: Hand, mut snapshot: Snapshot) -> (u32, u32) {
    const LEAST_SLEEP_US: u64 = 50;
    let mut now = NetTime(0);
    hand.send(&mut server, now, &Message::Resync);
    let (mut idle, mut jobs, end) = (0u32, 0u32, now.plus(1_000_000));
    let mut steps_at = now.plus(TICK_US);
    while now < end && jobs < 1_000 {
        let steps = now >= steps_at;
        if steps {
            steps_at = steps_at.plus(TICK_US);
            snapshot.tick += 1;
            snapshot.time_ms += TICK_US / 1_000;
            server.stepped(now, &TickInput::default(), &snapshot);
        }
        let started: Vec<_> = std::iter::from_fn(|| server.poll_encode_job(now)).collect();
        let mut busy = steps || !started.is_empty();
        for job in started {
            jobs += 1;
            server.finish_encode(now, job.run());
        }
        // The player hears nothing, so nothing is acked.
        while server.poll_transmit_prepared(now, None).is_some() {
            busy = true;
        }
        idle += u32::from(!busy);
        let wake = server.next_deadline().map_or(end, |at| at.min(steps_at));
        now = wake.max(now.plus(LEAST_SLEEP_US));
    }
    (idle, jobs)
}

/// D12. A guest joins a session of six seats with moving creatures, and
/// builds its level while filtered snapshots arrive. It starts from one of
/// those, which differs from the host's whole snapshot.
fn filtered_join_agrees(probes: &mut Probes) {
    let mut table = Table::new(6, 48, 1_000_000, arena_then_ground());
    let guest = table.join(delayed(20), 300_000);
    table.run(3_000_000, |_| {});
    let differs = (table.happened.iter())
        .filter(|(_, event)| matches!(event, ServerEvent::InstallDiffers { .. }))
        .count();
    let sent = table.keyframes(guest);
    probes.check(
        "a guest agrees in a session of six seats",
        "one keyframe for the whole join, and no difference reported",
        table.plays(guest) && differs == 0 && sent == 1,
        format!(
            "plays: {}, {differs} differences, {sent} keyframes",
            table.plays(guest)
        ),
    );
}

/// D13. While the host steps no tick, one player sends 100,000 actions, and
/// then another player acts.
fn action_flood(probes: &mut Probes) {
    const FLOOD: u32 = 100_000;
    let (mut server, snapshot) = host_of(2);
    let mut now = NetTime(0);
    let check = crate::codec::Stepped::new(&snapshot).check();
    let mut hands: Vec<Hand> = (1..=2)
        .filter_map(|at| Hand::join(&mut server, now, Peer::Local(at), None).ok())
        .collect();
    let both = hands.len() == 2;
    for hand in &mut hands {
        let loaded = Message::Loaded {
            epoch: 0,
            tick: snapshot.tick,
            check,
        };
        hand.send(&mut server, now, &loaded);
    }
    let mut sent = 0;
    while both && sent < FLOOD && now.0 < 60_000_000 {
        now = now.plus(TURN_US);
        let action = Message::Action(sim::action::Action::TakeAll(sent)).to_bytes();
        while sent < FLOOD && hands[0].link.send_reliable(&action).is_ok() {
            sent += 1;
        }
        carry(&mut server, &mut hands, now);
    }
    if let Some(other) = hands.get_mut(1) {
        for n in 0..5 {
            let action = Message::Action(sim::action::Action::TakeAll(n));
            other.send(&mut server, now, &action);
        }
    }
    let waiting = server.waiting().len();
    let others = (server.actions().into_iter())
        .filter(|(seat, _)| *seat == Seat(1))
        .count();
    probes.check(
        "a flood of actions",
        "of 100,000 actions of one player at most 320 wait for a tick, and the other player's 5 wait too",
        both && sent == FLOOD && waiting <= 325 && others == 5,
        format!("{sent} sent, {waiting} wait, {others} of the other player's"),
    );
}

/// D14. Every snapshot is too large for its fragments, and the player's
/// commands miss their ticks. The clock reports that say so must still go.
fn reports_with_large_snapshots(probes: &mut Probes) {
    let Some((mut server, hand, mut snapshot)) = loaded_host() else {
        probes.check("clock reports", "a loaded host", false, "none".into());
        return;
    };
    let mut hands = [hand];
    let mut now = NetTime(0);
    let at = (&mut server, &mut hands[..], &mut snapshot);
    walk(at, &mut now, 125, |server, hands, snapshot, now| {
        snapshot.explored = explored(24_000, snapshot.tick);
        // The seat has no command for the tick, which makes a report due.
        let _ = server.commands_for(snapshot.tick);
        hands[0].keep(server, now);
    });
    let (heard, whole) = (
        hands[0].reports,
        server
            .stats()
            .connections
            .first()
            .map(|c| c.stats.snapshots),
    );
    probes.check(
        "clock reports while every snapshot is large",
        "at least 10 reports in a second of snapshots over 16 fragments, and at most one for each of its 62 snapshots",
        (10..=63).contains(&heard),
        format!("{heard} reports, {whole:?} snapshots in fragments"),
    );
}
