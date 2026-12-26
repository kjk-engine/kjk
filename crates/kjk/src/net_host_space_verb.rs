//! `kjk net host-space`: a host without a picture for the space stage, whose ships can leave
//! the stage. The players are games of their own (`kjk join`).
//!
//! The landing pad of the stage is an area beside the waystation of Halvane. A ship takes off
//! from there, flies fast through the star system, jumps to other systems, and comes back to
//! the pad. `kjk play --stage space` plays the stage alone, and there no ship can leave it.
//!
//! With `--record` the run folder gets recordings of the universe, one for each minute.

use std::collections::{BTreeMap, BTreeSet};
use std::net::Ipv4Addr;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use kjk_game::lobby_host;
use kjk_game::run_files::create_run_folder;
use kjk_game::solo;
use kjk_game::space_arena;
use kjk_game::stage::SessionAssets;
use net::Transport;
use net::io::Udp;
use net::netem::Netem;
use net::session::cells_msg::CellPlace;
use net::session::msg::LevelRequest;
use net::session::server::{CellAbout, Server};
use sim::combat::Sheet;
use sim::interest::AddedInterest;
use sim::{Beginning, CellId, IdShare, Level, NewCharacter, Origin, Seat, Universe, WorldConfig};
use universe_host::host::{CellChange, Cells, UniverseHost, Used};
use universe_host::recorder::Recorder;

use crate::cli_play::player_sheet;
use crate::headless_net::{HostRun, listen};
use crate::netem_conditions;

/// The cell of the landing pad. The universe makes the cells in space.
pub(crate) const PAD: CellId = CellId(0);
/// So many cells can run at the same time.
const CELLS: u8 = sim::MAX_ACTIVE_CELLS as u8;
/// The players begin beside each other, so many metres apart.
const APART_M: f32 = 1.2;
/// The host waits at most so long for a datagram.
const WAIT: Duration = Duration::from_micros(400);
/// The ticks of one recording, and how many recordings are kept.
const RECORDING: (u64, usize) = (60 * 125, 60);

#[derive(clap::Args)]
pub(crate) struct HostSpaceArgs {
    /// The UDP port that players join on
    #[arg(long, default_value_t = kjk_game::net_join::PORT)]
    port: u16,
    /// Players on other computers can join too
    #[arg(long)]
    lan: bool,
    #[arg(long, default_value_t = 2)]
    seats: u8,
    /// The host ends earlier when every player has left
    #[arg(long, default_value_t = 7200)]
    seconds: u64,
    /// No other ships fly through the star systems
    #[arg(long)]
    no_traffic: bool,
    /// Keep recordings of the last hour in the run folder
    #[arg(long)]
    record: bool,
    /// Network conditions on what this side sends (overrides `KJK_NETEM`)
    #[arg(long)]
    netem: Option<String>,
}

impl HostSpaceArgs {
    fn spec(&self) -> Result<HostRun<'_>, String> {
        let address = match self.lan {
            true => Ipv4Addr::UNSPECIFIED,
            false => Ipv4Addr::LOCALHOST,
        };
        Ok(HostRun {
            stage: space_arena::NAME,
            arrive: None,
            seats: self.seats,
            guests: sim::Guests::Avatars,
            address: (address, self.port).into(),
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

/// Hosts the space stage until every player has left, or until the time is over.
pub(crate) fn host_space(args: &HostSpaceArgs) -> ExitCode {
    let discovery = crate::discover();
    let ja_assets = lobby_host::host_has_jedi_academy(&discovery, None);
    let made = args.spec().and_then(|spec| {
        let assets = SessionAssets::new(&discovery, None, ja_assets)?;
        let (name, players) = (space_arena::NAME, (args.seats, 1));
        let modes = crate::builtin_combat_modes();
        let stage = assets.stage(&discovery, name, None, players, &modes)?;
        let universe = begin((stage.level.clone(), stage.sheet), assets.rules(), args.seats, !args.no_traffic)?;
        Ok((spec, assets, stage, universe))
    });
    let (spec, assets, stage, universe) = match made {
        Ok(made) => made,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::from(2);
        }
    };
    let request = LevelRequest::Stage(stage.level.id());
    let link = match listen(&discovery, &spec, &stage.level, request, &assets, false) {
        Ok(link) => link,
        Err(code) => return code,
    };
    match play(args, &spec, (universe, stage.sheet), link) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

/// The universe of the space stage before its first tick. No player has a character yet.
pub(crate) fn begin(
    (level, sheet): (Level, Sheet),
    rules: Arc<rules::RuleBook>,
    seats: u8,
    traffic: bool,
) -> Result<Universe, String> {
    let mut universe = Universe::of_server(Beginning {
        share: IdShare { nth: 0, of: 1 },
        clock: (0, 0),
        max_active_cells: CELLS,
        seats,
        root: space_arena::frame(PAD),
        level,
        config: WorldConfig {
            sheet,
            ..WorldConfig::one_seat()
        },
        rules,
    })?;
    universe.set_space_lives(true);
    universe.set_space_traffic(traffic);
    universe.set_home_in_space(Some(Origin::At(space_arena::beside())));
    Ok(universe)
}

/// The pad always runs.
pub(crate) struct PadCells {
    pub sheet: Sheet,
}

impl Cells for PadCells {
    fn about(&mut self, _: CellId) -> Option<CellAbout> {
        Some(CellAbout {
            place: CellPlace::Record(space_arena::NAME.into()),
            level: None,
        })
    }

    fn choose(
        &mut self,
        _: u64,
        _: &BTreeMap<CellId, Used>,
        _: &BTreeSet<CellId>,
    ) -> Vec<CellChange> {
        Vec::new()
    }

    fn new_character(&mut self, seat: Seat, active: &BTreeSet<CellId>) -> Option<NewCharacter> {
        let [x, y, z] = space_arena::SPAWN;
        active.contains(&PAD).then(|| NewCharacter {
            cell: PAD,
            at: [x, y + f32::from(seat.0) * APART_M, z],
            yaw: space_arena::YAW,
            sheet: self.sheet,
        })
    }

    // The host says it too (`HostEvent::Failed`).
    fn failed(&mut self, _: CellId, _: &str) {}
}

fn play(
    args: &HostSpaceArgs,
    spec: &HostRun<'_>,
    (universe, sheet): (Universe, Sheet),
    (mut server, mut transport): (Server, Netem<Udp>),
) -> Result<(), String> {
    let text = |why: std::io::Error| format!("the run folder: {why}");
    let mut recorder = None;
    if args.record {
        let folder = create_run_folder().map_err(text)?;
        outln!("run folder: {}", folder.display());
        let (ticks, keeps) = RECORDING;
        recorder = Some(Recorder::start(folder, ticks, keeps).map_err(text)?);
    }
    let (cells, added) = (Box::new(PadCells { sheet }), AddedInterest::default());
    let mut host = UniverseHost::start(solo::now(), &mut server, universe, cells, added);
    outln!(
        "the space stage is open on port {} for {} players",
        spec.address.port(),
        spec.seats
    );

    let until = solo::now().plus(spec.seconds * 1_000_000);
    let mut had_players = false;
    let ended = loop {
        let now = solo::now();
        transport.poll(now);
        while let Some(datagram) = Transport::recv(&mut transport) {
            server.receive(now, datagram.from, &datagram.bytes);
        }
        let landed = host.turn(now, &mut server);
        if let Some(recorder) = &mut recorder {
            let tick = landed.last().map_or(host.tick(), |last| last.tick);
            recorder.note(landed);
            if recorder.wants(tick) {
                let (copy, landed) = host.with_universe(now, &mut server, Universe::checkpoint);
                recorder.note(landed);
                if let Some(copy) = copy {
                    recorder.begin(copy);
                }
            }
            while let Some(why) = recorder.poll_trouble() {
                eprintln!("a recording was not written: {why}");
            }
        }
        send(&mut server, &mut transport);
        while server.poll_event().is_some() {}
        while let Some(event) = host.poll_event() {
            outln!("{event:?}");
        }
        let has_players = !server.stats().connections.is_empty();
        had_players |= has_players;
        if host.is_over() {
            break Err("the universe stands still".to_string());
        }
        if now >= until || (had_players && !has_players) {
            break Ok(());
        }
        transport.inner().wait(WAIT);
    };
    let (_, landed) = host.stop(solo::now(), &mut server);
    if let Some(recorder) = &mut recorder {
        recorder.note(landed);
    }
    server.shutdown(solo::now());
    send(&mut server, &mut transport);
    ended
}

fn send(server: &mut Server, transport: &mut Netem<Udp>) {
    let now = solo::now();
    while let Some(job) = server.poll_encode_job(now) {
        server.finish_encode(now, job.run());
    }
    while let Some((to, bytes)) = server.poll_transmit(now) {
        Transport::send(transport, to, &bytes);
    }
    transport.poll(now);
}
