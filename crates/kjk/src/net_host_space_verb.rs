//! `kjk net host-space`: a host without a picture for the space stage, whose ships can leave
//! the stage. The players are games of their own (`kjk join`).
//!
//! The landing pad of the stage is an area beside the waystation of Halvane. A ship takes off
//! from there, flies fast through the star system, jumps to other systems, and comes back to
//! the pad. `kjk play --stage space` does the same with a picture for a player alone
//! (`kjk_game::own_host`).
//!
//! With `--record` the run folder gets recordings of the universe, one for each minute.

use std::net::Ipv4Addr;
use std::process::ExitCode;
use std::time::Duration;

use kjk_game::lobby_host;
use kjk_game::own_host::{begin, cells_of, faces, send};
use kjk_game::run_files::create_run_folder;
use kjk_game::solo;
use kjk_game::space_arena;
use kjk_game::stage::SessionAssets;
use net::Transport;
use net::io::Udp;
use net::netem::Netem;
use net::session::msg::LevelRequest;
use net::session::server::Server;
use sim::interest::AddedInterest;
use sim::Universe;
use universe_host::host::{Cells, UniverseHost};
use universe_host::recorder::Recorder;

use crate::cli_play::player_sheet;
use crate::headless_net::{HostRun, listen};
use crate::netem_conditions;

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
        let mut universe = begin((stage.level.clone(), stage.sheet), assets.rules(), args.seats, !args.no_traffic)?;
        faces(&mut universe, &stage)?;
        Ok((spec, assets, stage, universe))
    });
    let (spec, assets, stage, universe) = match made {
        Ok(made) => made,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::from(2);
        }
    };
    let cells = cells_of(&stage);
    let request = LevelRequest::Stage(stage.level.id());
    let link = match listen(&discovery, &spec, &stage.level, request, &assets, false) {
        Ok(link) => link,
        Err(code) => return code,
    };
    match play(args, &spec, (universe, cells), link) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn play(
    args: &HostSpaceArgs,
    spec: &HostRun<'_>,
    (universe, cells): (Universe, Box<dyn Cells>),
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
    let added = AddedInterest::default();
    let mut host = UniverseHost::start(solo::now(), &mut server, universe, cells, added).stay();
    outln!(
        "the space stage is open on port {} for {} players",
        spec.address.port(),
        spec.seats
    );

    let _timer = net::io::FineTimer::start();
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
