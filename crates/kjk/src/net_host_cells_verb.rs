//! `kjk net host-cells`: a host without a picture, whose players walk through a
//! doorway from one module of a KOTOR game into another. Both modules are cells
//! of one universe. The players are games of their own (`kjk join`), and
//! `cargo xtask duo --cells` starts two of them.
//!
//! The doorway does not exist in the modules. A character walks from the entry
//! of each of them in the same direction, and the doorway is on its way.
//!
//! The run folder gets:
//! - `hashes.txt` with a line `cell <cell> <tick> <check>` for every cell in
//!   every tick. A player's `rebuilt.txt` has the checks that it computed.
//! - `inputs.kjkr`, the recording of the universe. It is replayed at the end.
//! - `facts.json` with the times of the ticks and the ways of the characters.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufWriter, Write as _};
use std::net::Ipv4Addr;
use std::path::Path;
use std::process::ExitCode;
use std::sync::{Arc, mpsc};
use std::time::Duration;

use collision::UNIT;
use kjk_game::cell_loader::HostLoader;
use kjk_game::host_cells::{GameCells, KnownCell};
use kjk_game::lifecycle::Installer;
use kjk_game::lobby_host;
use kjk_game::run_files::{create_run_folder, write_facts_in};
use kjk_game::solo;
use kjk_game::stage::SessionAssets;
use kjk_game::stream_loader::CellKey;
use kjk_game::stream_policy::StreamPolicyConfig;
use net::Transport;
use net::codec::CellState;
use net::io::Udp;
use net::netem::Netem;
use net::probes::worked_us;
use net::session::cells_msg::CellPlace;
use net::session::msg::{InstallRequest, LevelRequest};
use net::session::server::{CellAbout, Server};
use serde_json::{Value, json};
use sim::interest::AddedInterest;
use sim::{
    Announcement, CellFrame, CellId, Command, Level, PortalSpec, Seat, SimWorld, Snapshot,
    StepReason, TickInput, TickRate, Universe, UniverseRecording, WorldConfig,
};
use universe_host::host::{Landed, UniverseHost};

use crate::cli_play::player_sheet;
use crate::headless_net::{HostRun, listen, percentile_ms};
use crate::levels::Installers;
use crate::netem_conditions;

/// The cells of the two modules.
const CELLS: [CellId; 2] = [CellId(0), CellId(1)];
/// The directions in which the doorway can lead: a yaw in degrees, and the way
/// that a character walks with it.
const WAYS: [(i32, [f32; 3]); 4] = [
    (0, [1.0, 0.0, 0.0]),
    (90, [0.0, 1.0, 0.0]),
    (180, [-1.0, 0.0, 0.0]),
    (270, [0.0, -1.0, 0.0]),
];
/// How long a character walks to find a place for the doorway.
const WALK_TICKS: u64 = 375;
/// How far the character has to get in both modules, in metres.
const FREE_M: f32 = 5.0;
/// How far the doorway is from the entry of the first module and of the second
/// one, in metres.
const DOORWAY_M: [f32; 2] = [3.0, 2.0];
/// A character goes through between these distances behind the middle of the
/// doorway, in sim units.
const THROUGH: [f32; 2] = [5.0, 40.0];
/// The host waits at most so long for a datagram.
const WAIT: Duration = Duration::from_micros(400);
/// A tick that takes longer makes the next one late.
const MOST_TICK_US: u64 = 8_000;

#[derive(clap::Args)]
pub(crate) struct HostCellsArgs {
    /// `k1` or `tsl`
    #[arg(long, default_value = "k1")]
    game: String,
    /// The two modules. The players begin in the first one
    #[arg(long, value_delimiter = ',', default_value = "korr_m33ab,tat_m17aa")]
    modules: Vec<String>,
    /// The UDP port that players join on
    #[arg(long, default_value_t = kjk_game::net_join::PORT)]
    port: u16,
    #[arg(long, default_value_t = 2)]
    seats: u8,
    /// The host ends earlier when every player has left
    #[arg(long, default_value_t = 600)]
    seconds: u64,
    /// Network conditions on what this side sends (overrides `KJK_NETEM`)
    #[arg(long)]
    netem: Option<String>,
}

impl HostCellsArgs {
    fn spec(&self) -> Result<HostRun<'_>, String> {
        let stage = self.modules.first().ok_or("--modules is empty")?;
        Ok(HostRun {
            stage,
            arrive: None,
            seats: self.seats,
            guests: sim::Guests::Avatars,
            address: (Ipv4Addr::LOCALHOST, self.port).into(),
            sheet: player_sheet("jedi")?,
            conditions: netem_conditions(self.netem.as_deref())?,
            seconds: self.seconds,
            quorum: None,
            aim: None,
            password: None,
            profile: None,
            allow_client_mods: None,
        })
    }
}

/// Hosts the two modules until every player has left, or until the time is over.
pub(crate) fn host_cells(args: &HostCellsArgs) -> ExitCode {
    let discovery = crate::discover();
    let ja_assets = lobby_host::host_has_jedi_academy(&discovery, None);
    let planned = args.spec().and_then(|spec| {
        let assets = SessionAssets::new(&discovery, None, ja_assets)?;
        let installer = Installers::of_session(&assets).get(&discovery, &args.game)?;
        let planned = Planned::new(&spec, &installer, &args.modules)?;
        Ok((spec, assets, planned))
    });
    let (spec, assets, planned) = match planned {
        Ok(planned) => planned,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::from(2);
        }
    };
    let request = LevelRequest::Module(planned.announced[0].clone());
    let level = &planned.levels[0];
    let link = listen(&discovery, &spec, level, request, &assets, false);
    match link.map(|link| play(&spec, planned, link)) {
        Ok(Ok(true)) => ExitCode::SUCCESS,
        Ok(Ok(false)) => ExitCode::FAILURE,
        Ok(Err(error)) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
        Err(code) => code,
    }
}

/// Two modules with a doorway between them.
struct Planned {
    levels: [Level; 2],
    announced: [Announcement; 2],
    doorway: Doorway,
    /// Before its first tick. Only the first module runs.
    universe: Universe,
    cells: GameCells,
}

impl Planned {
    fn new(
        spec: &HostRun<'_>,
        installer: &Arc<Installer>,
        modules: &[String],
    ) -> Result<Planned, String> {
        let config = WorldConfig {
            seats: spec.seats,
            sheet: spec.sheet,
            guests: spec.guests,
            ..WorldConfig::one_seat()
        };
        let level = |module: &String| {
            let request = installer.request(module, None, spec.seats);
            Ok(installer.prepare(&request, false)?.plan.level)
        };
        let levels = modules
            .iter()
            .map(level)
            .collect::<Result<Vec<_>, String>>()?;
        let levels: [Level; 2] = (levels.try_into())
            .map_err(|_| "--modules needs the names of two modules".to_string())?;
        let doorway = Doorway::between(&levels, config)?;
        let frames = doorway.frames();

        let [first, second] = &levels;
        let mut universe = Universe::new_multi_cell(2, CELLS[0], frames[0], config, first.clone())
            .map_err(text)?;
        // A portal needs the place of both cells, so the second one runs for a
        // moment.
        universe.activate_cell(CELLS[1], frames[1], second.clone(), config)?;
        universe.add_portal(doorway.portal()).map_err(text)?;
        universe.demote_cell(CELLS[1])?;

        let announce = |level: &Level| {
            let mut world = SimWorld::new(config, level.clone()).map_err(text)?;
            Announcement::new(level, None, &world.snapshot()).ok_or("not a module".to_string())
        };
        let announced = [announce(first)?, announce(second)?];
        let known = |at: usize| KnownCell {
            key: CellKey::module(installer.game, &announced[at].module),
            frame: frames[at],
            about: CellAbout {
                place: CellPlace::Module(InstallRequest::of(&announced[at])),
                level: Some(announced[at].clone()),
            },
        };
        let to_load = |at: usize| (InstallRequest::of(&announced[at]), config);
        let loader = HostLoader::new(
            installer.clone(),
            [0, 1].map(|at| (CELLS[at], to_load(at))).into(),
            config,
        );
        let cells = GameCells::new(
            StreamPolicyConfig::default(),
            [0, 1].map(|at| (CELLS[at], known(at))).into(),
            &CELLS[..1],
            Box::new(loader),
        );
        Ok(Planned {
            levels,
            announced,
            doorway,
            universe,
            cells,
        })
    }
}

fn text(error: impl ToString) -> String {
    error.to_string()
}

/// The doorway between the two modules.
struct Doorway {
    yaw: i32,
    way: [f32; 3],
    /// Its middle at the feet of a character, in sim units of each module.
    middles: [[f32; 3]; 2],
}

impl Doorway {
    /// A place for the doorway in the first direction that is free in both
    /// modules.
    fn between(levels: &[Level; 2], config: WorldConfig) -> Result<Doorway, String> {
        let mut walked = Vec::new();
        for (yaw, way) in WAYS {
            let mut middles = [[0.0; 3]; 2];
            let mut far_m = [0.0f32; 2];
            for (at, level) in levels.iter().enumerate() {
                let places = walk(level, config, yaw)?;
                let far = |place: &[f32; 3]| along(place, &places[0], way) * UNIT;
                far_m[at] = places.iter().map(far).fold(0.0, f32::max);
                let middle = places.iter().find(|place| far(place) >= DOORWAY_M[at]);
                middles[at] = *middle.unwrap_or(&places[0]);
            }
            if far_m.iter().all(|metres| *metres >= FREE_M) {
                return Ok(Doorway { yaw, way, middles });
            }
            walked.push(format!(
                "{:.1} and {:.1} m at yaw {yaw}",
                far_m[0], far_m[1]
            ));
        }
        let [first, second] = levels.each_ref().map(Level::name);
        Err(format!(
            "no direction is free for {FREE_M} m at the entries of {first} and {second}: {}",
            walked.join(", ")
        ))
    }

    /// The second module is where the doorway of both is at the same place.
    fn frames(&self) -> [CellFrame; 2] {
        let [a, b] = self.middles;
        let begins = [0, 1, 2].map(|axis| (a[axis] - b[axis]).round() as i32);
        [
            CellFrame::root(CELLS[0]),
            CellFrame::at_units(CELLS[1], begins),
        ]
    }

    fn portal(&self) -> PortalSpec {
        let [near, far] = THROUGH;
        let (into_b, into_a) = (self.space(0, near, far), self.space(1, -far, -near));
        PortalSpec {
            id: 1,
            cell_a: CELLS[0],
            cell_b: CELLS[1],
            a_to_b_min_units: into_b[0],
            a_to_b_max_units: into_b[1],
            b_to_a_min_units: into_a[0],
            b_to_a_max_units: into_a[1],
            band_half_depth_units: 160.0,
            open: true,
        }
    }

    /// The space of the doorway between two distances behind its middle, in the
    /// units of one module: its lowest and its highest corner.
    fn space(&self, module: usize, from: f32, to: f32) -> [[f32; 3]; 2] {
        const HALF_WIDTH: f32 = 120.0;
        let corner = |pick: fn(f32, f32) -> f32, up: f32| {
            [0, 1, 2].map(|axis| {
                let middle = self.middles[module][axis];
                match (axis, self.way[axis]) {
                    (2, _) => middle + up,
                    (_, 0.0) => middle + pick(-HALF_WIDTH, HALF_WIDTH),
                    (_, way) => middle + pick(way * from, way * to),
                }
            })
        };
        [corner(f32::min, -64.0), corner(f32::max, 256.0)]
    }

    /// Whether a character of the first module stands where it goes through.
    fn is_in(&self, at: &[f32; 3]) -> bool {
        let [low, high] = self.space(0, THROUGH[0], THROUGH[1]);
        (0..3).all(|axis| (low[axis]..=high[axis]).contains(&at[axis]))
    }

    /// How far a character is behind the doorway in metres, when it is at one of
    /// `places` in the two modules.
    fn behind(&self, places: [Option<[f32; 3]>; 2]) -> Option<f32> {
        let mut places = places.iter().zip(&self.middles);
        places.find_map(|(at, middle)| Some(along(at.as_ref()?, middle, self.way) * UNIT))
    }
}

/// How far `place` is from `from` in the direction `way`.
fn along(place: &[f32; 3], from: &[f32; 3], way: [f32; 3]) -> f32 {
    (0..3)
        .map(|axis| (place[axis] - from[axis]) * way[axis])
        .sum()
}

/// Where the first player's character is in each tick when it walks from the
/// entry of `level`.
fn walk(level: &Level, config: WorldConfig, yaw: i32) -> Result<Vec<[f32; 3]>, String> {
    let mut world = SimWorld::new(config, level.clone()).map_err(text)?;
    let mut input = TickInput::default();
    let command = Command {
        angles: [0, (yaw * 65_536 / 360) as i16, 0],
        forward: 127,
        ..Command::default()
    };
    input.insert(Seat(0), command);
    let begun = world.snapshot();
    let rate = TickRate::default();
    let steps = (begun.tick + 1..).take(WALK_TICKS as usize).map(|tick| {
        sim::step(
            &mut world,
            tick,
            &input,
            rate.msec(tick),
            StepReason::Authority,
        )
    });
    let places = std::iter::once(begun).chain(steps);
    let places = places.map(|snapshot| place(&snapshot, Seat(0)));
    places
        .collect::<Option<_>>()
        .ok_or(format!("{}: the player has no character", level.name()))
}

/// Where the character of `seat` stands, in sim units of its cell.
fn place(snapshot: &Snapshot, seat: Seat) -> Option<[f32; 3]> {
    Some(snapshot.body(seat)?.player.as_ref()?.origin)
}

/// Runs the session. Returns whether everything went as it should.
fn play(
    spec: &HostRun<'_>,
    planned: Planned,
    (mut server, mut transport): (Server, Netem<Udp>),
) -> Result<bool, String> {
    let Planned {
        levels,
        doorway,
        mut universe,
        cells,
        ..
    } = planned;
    let folder = create_run_folder().map_err(|error| format!("the run folder: {error}"))?;
    // The recording begins with the universe as the host's first tick finds it.
    universe.set_portals_wait(true);
    let recording = UniverseRecording::start(&mut universe);
    let added = AddedInterest {
        by_sensors: true,
        ..AddedInterest::default()
    };
    let cells = Box::new(cells);
    let mut host = UniverseHost::start(solo::now(), &mut server, universe, cells, added);
    let yaw = doorway.yaw;
    let mut kept = Kept::new(&folder, recording, doorway).map_err(text)?;
    let (landed, ticks) = mpsc::channel();
    let keeps = std::thread::spawn(move || {
        ticks.into_iter().for_each(|tick| kept.keep(tick));
        kept
    });
    outln!("run folder: {}", folder.display());
    outln!(
        "listening on port {}, the doorway is at yaw {yaw}",
        spec.address.port()
    );

    let _timer = net::io::FineTimer::start();
    let until = solo::now().plus(spec.seconds * 1_000_000);
    let (mut events, mut most) = (Vec::new(), 0);
    loop {
        let now = solo::now();
        transport.poll(now);
        while let Some(datagram) = Transport::recv(&mut transport) {
            server.receive(now, datagram.from, &datagram.bytes);
        }
        for tick in host.turn(now, &mut server) {
            let _ = landed.send(tick);
        }
        while let Some(job) = server.poll_encode_job(now) {
            server.finish_encode(now, job.run());
        }
        send(&mut server, &mut transport);
        while server.poll_event().is_some() {}
        events.extend(std::iter::from_fn(|| host.poll_event()).map(|event| {
            outln!("{event:?}");
            format!("{event:?}")
        }));
        let players = server.stats().connections.len();
        most = most.max(players);
        if now >= until || (most > 0 && players == 0) {
            break;
        }
        transport.inner().wait(WAIT);
    }
    for tick in host.stop(solo::now(), &mut server).1 {
        let _ = landed.send(tick);
    }
    drop(landed);
    server.shutdown(solo::now());
    send(&mut server, &mut transport);

    let kept = keeps
        .join()
        .map_err(|_| "a tick was not kept".to_string())?;
    let mut facts = kept.facts();
    let replayed = kept.replay(&folder, &levels);
    let is_good = replayed.is_ok() && events.is_empty();
    facts["players"] = most.into();
    facts["events"] = json!(events);
    facts["replay"] = replayed.unwrap_or_else(Value::from);
    write_facts_in(&folder, facts);
    Ok(is_good)
}

fn send(server: &mut Server, transport: &mut Netem<Udp>) {
    let now = solo::now();
    while let Some((to, bytes)) = server.poll_transmit(now) {
        Transport::send(transport, to, &bytes);
    }
    transport.poll(now);
}

/// What stays of a session. A thread of its own writes it, so the host does not
/// wait for it.
struct Kept {
    recording: UniverseRecording,
    doorway: Doorway,
    hashes: BufWriter<File>,
    states: BTreeMap<CellId, CellState>,
    /// The nanoseconds of each tick.
    took: Vec<u64>,
    /// The ticks that took too long, and what they did.
    late: Vec<Value>,
    /// How many ticks each cell ran.
    ran: BTreeMap<CellId, u64>,
    crossings: Vec<Value>,
    /// How many ticks each player's character stood in the doorway before it
    /// was let through.
    waited: BTreeMap<u8, u64>,
    /// How far each player's character is behind the doorway in each second, in
    /// metres.
    ways: BTreeMap<u8, Vec<f32>>,
}

impl Kept {
    fn new(folder: &Path, recording: UniverseRecording, doorway: Doorway) -> std::io::Result<Kept> {
        Ok(Kept {
            recording,
            doorway,
            hashes: BufWriter::new(File::create(folder.join("hashes.txt"))?),
            states: BTreeMap::new(),
            took: Vec::new(),
            late: Vec::new(),
            ran: BTreeMap::new(),
            crossings: Vec::new(),
            waited: BTreeMap::new(),
            ways: BTreeMap::new(),
        })
    }

    fn keep(&mut self, landed: Landed) {
        let stepped = landed.stepped;
        let step = &stepped.step;
        let took_us = stepped.step_us + stepped.view_us;
        self.took.push(took_us * 1_000);
        if took_us > MOST_TICK_US {
            self.late.push(json!({
                "tick": landed.tick,
                "step_us": stepped.step_us,
                "view_us": stepped.view_us,
                "cells_changed": !stepped.lifecycle.is_empty(),
                "crossings": step.crossings.len(),
            }));
        }
        let frames = self.doorway.frames();
        for (cell, snapshot) in &step.snapshots {
            let frame = frames.iter().find(|frame| frame.id == *cell);
            let bytes = frame.map_or_else(Vec::new, sim::cell_frame_bytes).into();
            let state = CellState::stepped(snapshot, bytes, self.states.get(cell));
            let check = u64::from_be_bytes(state.check.0);
            let _ = writeln!(self.hashes, "cell {} {} {check:016x}", cell.0, landed.tick);
            self.states.insert(*cell, state);
            *self.ran.entry(*cell).or_default() += 1;
        }
        for seat in 0..sim::MAX_SEATS {
            let place = |cell| place(step.snapshots.get(&cell)?, Seat(seat));
            let places = CELLS.map(place);
            if places[0].is_some_and(|at| self.doorway.is_in(&at)) {
                *self.waited.entry(seat).or_default() += 1;
            }
            let behind = self.doorway.behind(places);
            if let Some(metres) = behind.filter(|_| landed.tick.is_multiple_of(125)) {
                self.ways.entry(seat).or_default().push(metres.round());
            }
        }
        for crossing in &step.crossings {
            let there = &step.snapshots[&crossing.target_cell];
            let is_its = |seat: &u8| {
                (there.body(Seat(*seat))).is_some_and(|body| body.id == crossing.sim_id)
            };
            self.crossings.push(json!({
                "tick": landed.tick,
                "seat": (0..sim::MAX_SEATS).find(is_its),
                "from": crossing.source_cell.0,
                "to": crossing.target_cell.0,
            }));
        }
        let (tick, msec) = (landed.tick, landed.msec);
        self.recording
            .push_tick(tick, msec, landed.input, stepped.lifecycle, step);
    }

    fn facts(&self) -> Value {
        let ran = self.ran.iter().map(|(cell, ticks)| (cell.0, ticks));
        json!({
            "kind": "net-host-cells",
            "yaw": self.doorway.yaw,
            "ticks": self.took.len(),
            "tick_ms": told_ms(&mut self.took.clone()),
            "ticks_over_8_ms": self.late,
            "ticks_of_cells": ran.collect::<BTreeMap<_, _>>(),
            "crossings": self.crossings,
            "ticks_in_the_doorway": self.waited,
            "metres_behind_the_doorway": self.ways,
        })
    }

    /// Writes the recording, and plays what was written again. It tells how long
    /// the thread worked for each tick, without the time in which it waited for
    /// a free core. The session itself shares the machine with the games.
    fn replay(mut self, folder: &Path, levels: &[Level; 2]) -> Result<Value, String> {
        self.hashes.flush().map_err(text)?;
        let bytes = self.recording.encode();
        std::fs::write(folder.join("inputs.kjkr"), &bytes).map_err(text)?;
        let recording = UniverseRecording::decode(&bytes).map_err(text)?;
        let mut took = Vec::new();
        let mut begun = 0.0;
        let level = |cell: CellId| levels[cell.0 as usize].clone();
        recording.replay_each(level, |universe, tick| {
            // The next ticks step one cell after the other on this thread.
            universe.set_threads(1);
            let now = worked_us();
            took.push((tick, ((now - begun) * 1e3) as u64));
            begun = now;
        })?;
        // The first one has everything that this thread did before.
        took.remove(0);
        let late = took.iter().filter(|(_, ns)| *ns > MOST_TICK_US * 1_000);
        let late: Vec<Value> = late
            .map(|(tick, ns)| json!({ "tick": tick, "ms": *ns as f64 / 1e6 }))
            .collect();
        let mut took: Vec<u64> = took.iter().map(|(_, ns)| *ns).collect();
        Ok(json!({
            "ticks": recording.ticks.len(),
            "tick_ms": told_ms(&mut took),
            "ticks_over_8_ms": late,
        }))
    }
}

/// The median, the slowest 1% and the longest of some times in nanoseconds.
fn told_ms(took: &mut [u64]) -> Value {
    let ms = [50, 99, 100].map(|part| percentile_ms(took, part));
    json!({ "median": ms[0], "slowest_1_percent": ms[1], "longest": ms[2] })
}
