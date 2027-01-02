//! `kjk join`: its flags and its run.

use std::process::ExitCode;

use crate::{JoinSpec, discover, join_session, launch, netem_conditions};

#[derive(clap::Args)]
pub(crate) struct JoinArgs {
    /// The host: `address[:port]`, `code:XXX-XXX` / `XXX-XXX` join code,
    /// `steam:<id>`, or a Steam friend hosting now, by name
    host: String,
    /// The name the host sees
    #[arg(long, default_value = "player")]
    name: String,
    /// Network conditions on what this side sends (overrides KJK_NETEM)
    #[arg(long)]
    netem: Option<String>,
    /// Bring a character of your own, made by quick creation:
    /// CLASS:PORTRAIT[:NAME], as `kjk play --made`. The host makes it at the
    /// first level. It needs a host whose guests have characters of their own
    /// (`kjk host --guests avatars`, or a project with `guests = "character"`)
    #[arg(long, value_parser = crate::cli_play::parse_made)]
    made: Option<(u8, String, String)>,
    /// Bring the main character of this save of yours, by the save's id. It
    /// needs a host whose project allows it (`[session.newcomers]`)
    #[arg(long, conflicts_with = "made")]
    bring: Option<String>,
    /// Scripted input instead of the keyboard (see `moves.rs`)
    #[arg(long)]
    moves: Option<String>,
    /// Commands to run, e.g. 'wait 10s; quit'
    #[arg(long)]
    cmds: Option<String>,
    #[arg(long)]
    headless: bool,
    /// Draw the sim's blades (green) beside the drawn ones, and the
    /// gaps between their tips (yellow), measured into the dumps and
    /// `blade-gap.csv`
    #[arg(long)]
    sim_blades: bool,
    /// Seconds each of the host's modules takes longer to plan here
    /// (to try the host's load barrier and the late-loader path)
    #[arg(long, default_value_t = 0.0)]
    plan_delay: f64,
    /// Write the own body's pelvis, head, hands and feet every frame
    /// (CSV), as `kjk play --trace`
    #[arg(long)]
    trace: Option<std::path::PathBuf>,
    /// The host's join password (`kjk host --password`)
    #[arg(long)]
    password: Option<String>,
    /// In the host's co-op lobby (`kjk host --lobby`): `ready` marks Ready;
    /// `swap` first swaps characters with the other guest once one is
    /// there, then marks Ready; `hero` first swaps for the main character,
    /// then marks Ready
    #[arg(long, value_parser = parse_lobby_script)]
    lobby_script: Option<kjk_game::lobby_guest::Script>,
    /// Number of headless simulated bots to run in one process (used with `--headless`)
    #[arg(long, default_value_t = 1)]
    bots: u8,
    /// Headless bot duration in seconds (used with `--headless`)
    #[arg(long)]
    seconds: Option<u64>,
    /// Explicitly opt in to downloading verified redistributable `.kjkmod`
    /// archives offered by the host in lobby/idle sync (never overrides
    /// InvalidSignature, RevokedKey, or KeyMismatch hard-aborts)
    #[arg(long)]
    accept_mod_sync: bool,
    /// Override the join-code signaling Worker URL (default: `KJK_RELAY_URL`)
    #[arg(long)]
    relay_url: Option<String>,
}

fn parse_lobby_script(text: &str) -> Result<kjk_game::lobby_guest::Script, String> {
    match text {
        "ready" => Ok(kjk_game::lobby_guest::Script::Ready),
        "swap" => Ok(kjk_game::lobby_guest::Script::Swap),
        "hero" => Ok(kjk_game::lobby_guest::Script::Hero),
        other => Err(format!("{other}: ready, swap or hero")),
    }
}

/// `kjk join`: joins the host, loads its stage, and plays in it.
pub(crate) fn run(
    args: JoinArgs,
    size: (u32, u32),
    profile_flag: Option<&std::path::Path>,
    bake: Option<std::path::PathBuf>,
) -> ExitCode {
    let conditions = match netem_conditions(args.netem.as_deref()) {
        Ok(conditions) => conditions,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::from(2);
        }
    };
    if let Some(script) = args.lobby_script {
        kjk_game::lobby_guest::script(script);
    }
    kjk_game::net_join::configure_relay(args.relay_url.clone());
    if args.accept_mod_sync {
        eprintln!(
            "mod-sync: opt-in lobby mod sync enabled (`--accept-mod-sync`); invalid/revoked/mismatched signatures remain hard-aborted"
        );
    }
    let run_profile = match crate::cli_profile::load_flag_with_file(profile_flag) {
        Ok(loaded) => loaded,
        Err(code) => return code,
    };
    let profile = (run_profile.as_ref()).map(|(_, loaded)| std::sync::Arc::clone(loaded));
    let run_bake = bake.clone();
    if args.headless
        && args.cmds.is_none()
        && args.lobby_script.is_none()
        && (args.bots > 1 || args.seconds.is_some())
    {
        return crate::headless_net::run_bots(&crate::headless_net::BotsRun {
            host: &args.host,
            name: &args.name,
            password: args.password.as_deref(),
            conditions,
            bots: args.bots.max(1),
            seconds: args.seconds.unwrap_or(60),
            profile,
        });
    }
    // Only a player's game keeps its seat's token for the next start.
    let player =
        kjk_game::crash::PlayerRun::of(args.headless, args.cmds.as_deref().unwrap_or(""), false);
    let spec = JoinSpec {
        host: &args.host,
        name: &args.name,
        password: args.password.as_deref(),
        conditions,
        moves: args.moves.as_deref(),
        sim_blades: args.sim_blades,
        plan_delay: std::time::Duration::from_secs_f64(args.plan_delay.clamp(0.0, 600.0)),
        trace: args.trace.as_deref(),
        made: (args.made.as_ref())
            .map(|(class, portrait, name)| (*class, portrait.as_str(), name.as_str())),
        bring: args.bring.as_deref(),
        token: None,
        remember: player.0,
        // The log has it; stdout says only the end (`hashed … files`).
        status: &|_| {},
        profiles: profile.into_iter().collect(),
        bake,
        combat_modes: crate::builtin_combat_modes(),
    };
    // The host's module is known once it answers: the screen shows none.
    launch(
        args.cmds.as_deref().unwrap_or(""),
        args.headless,
        size,
        None,
        run_profile,
        run_bake,
        || join_session(&discover(), spec),
    )
}
