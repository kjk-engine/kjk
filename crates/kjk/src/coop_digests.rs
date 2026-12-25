//! `kjk coop digests`: prints the simulation digests that co-op compares for a
//! module, including split animation and script sub-digests, so two machines
//! can compare their built worlds without starting a session.

use std::fmt::Write as _;
use std::process::ExitCode;
use std::sync::Arc;

use kjk_game::lifecycle::Installer;
use serde_json::json;
use vfs::{Discovery, Game};

fn hex(bytes: &[u8; 32]) -> String {
    let mut out = String::with_capacity(64);
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// Plans `module` for `game` (`k1` or `tsl`) and prints its co-op digests.
pub(crate) fn run(
    discovery: &Discovery,
    game_key: &str,
    module: &str,
    arrival: Option<&str>,
    players: u8,
    no_ja: bool,
    as_json: bool,
) -> ExitCode {
    let game = match game_key.to_ascii_lowercase().as_str() {
        "k1" => Game::Kotor1,
        "tsl" | "k2" => Game::Kotor2,
        other => {
            eprintln!("{other}: use k1 or tsl");
            return ExitCode::FAILURE;
        }
    };
    let anims = if no_ja {
        Arc::new(sim::motion::AnimTable::stand_in())
    } else {
        Arc::new(kjk_game::stage::anims(discovery).0)
    };
    let installer = match Installer::open_with_profile(discovery, game, anims, true, None) {
        Ok(installer) => installer
            .with_combat_modes(crate::builtin_combat_modes())
            .with_stage_plugins(crate::builtin_stage_plugins()),
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    let players = players.max(1);
    let request = installer
        .request(module, arrival, players)
        .with_players(players);
    let prepared = match installer.prepare(&request, false) {
        Ok(prepared) => prepared,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    let level = &prepared.plan.level;
    let digests = level.digests();
    let module_data = hex(&digests.module);
    let nav = digests.nav.as_ref().map(hex);
    let anim_whole = hex(&digests.anims);
    let anim_parts = level.anims().digests();
    let anim_lengths = hex(&anim_parts.lengths);
    let anim_soles = hex(&anim_parts.soles);
    let anim_skeleton = anim_parts.skeleton.as_ref().map(hex);
    let target = net::wire::PeerTarget::current();
    let voice_count = level
        .scripts()
        .map_or(0, |scripts| scripts.referenced_voice_names().len());

    if as_json {
        let scripts = digests.scripts.as_deref().map(|scripts| {
            json!({
                "whole": hex(&scripts.whole),
                "code": hex(&scripts.code),
                "text": hex(&scripts.text),
                "voices": hex(&scripts.voices),
                "voice_count": voice_count,
            })
        });
        let value = json!({
            "target": {
                "os": target.os_name(),
                "arch": target.arch_name(),
            },
            "game": game.key(),
            "module": module,
            "players": players,
            "arrival": arrival,
            "module_data": module_data,
            "collision": digests.collision,
            "nav": nav,
            "anims": {
                "whole": anim_whole,
                "stand_in": anim_parts.stand_in,
                "lengths": anim_lengths,
                "soles": anim_soles,
                "skeleton": anim_skeleton,
            },
            "scripts": scripts,
        });
        outln!(
            "{}",
            serde_json::to_string_pretty(&value).expect("json serializes")
        );
        return ExitCode::SUCCESS;
    }

    outln!("target: {target}");
    outln!("game: {}", game.key());
    outln!("module: {module}");
    outln!("players: {players}");
    if let Some(arrival) = arrival {
        outln!("arrival: {arrival}");
    }
    outln!("module_data: {module_data}");
    outln!("collision: {}", digests.collision);
    outln!("nav: {}", nav.as_deref().unwrap_or("none"));
    outln!("anims.whole: {anim_whole}");
    outln!("anims.stand_in: {}", anim_parts.stand_in);
    outln!("anims.lengths: {anim_lengths}");
    outln!("anims.soles: {anim_soles}");
    outln!(
        "anims.skeleton: {}",
        anim_skeleton.as_deref().unwrap_or("none")
    );
    if let Some(scripts) = digests.scripts.as_deref() {
        outln!("scripts.whole: {}", hex(&scripts.whole));
        outln!("scripts.code: {}", hex(&scripts.code));
        outln!("scripts.text: {}", hex(&scripts.text));
        outln!("scripts.voices: {}", hex(&scripts.voices));
        outln!("scripts.voice_count: {voice_count}");
    } else {
        outln!("scripts: none");
    }
    ExitCode::SUCCESS
}
