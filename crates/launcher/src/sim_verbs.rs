//! `kjk sim …`: the sim funnel's evidence from the command line, with no
//! window. Every verb steps the placeholder world with scripted commands
//! (the pilot), prints what it found and writes it to `facts.json` in a run
//! folder under `kjk-artifacts/runs/`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use sim::{
    Accumulator, Level, Recorder, Recording, Save, ScriptVmState, SimRng, SimWorld, StepReason,
    TickRate, WorldConfig,
};

use crate::run_files::write_facts;
use sim::determinism::{RECORD_EVERY, ROLLBACK_TICKS, Run};
pub use sim::determinism::{Setup, pilot};

fn verdict(same: bool) -> &'static str {
    if same { "same" } else { "DIFFERENT" }
}

/// Steps the same inputs several ways and compares snapshot hashes tick by
/// tick (`sim::determinism`); exits 1 if any way that must agree does not.
/// With `expect`, the final hash must also start with it: the check that
/// another platform reaches the very same state.
pub fn determinism(setup: &Setup, ticks: u64, expect: Option<&str>) -> ExitCode {
    let started = Instant::now();
    let seats = setup.world.seats;
    let hz = setup.rate.hz();
    outln!(
        "determinism: {ticks} ticks at {hz} Hz; world seed {}, pilot seed {}, {seats} seats, {} wanderers",
        setup.world.seed,
        setup.pilot,
        setup.world.wanderers
    );
    let report = sim::determinism::run(setup, ticks);

    outln!("  {:>6}  {:<16}  {:<16}", "tick", "run A", "run B");
    for checkpoint in &report.checkpoints {
        outln!(
            "  {:>6}  {}  {}",
            checkpoint.tick,
            checkpoint.a.short(),
            checkpoint.b.short()
        );
    }
    outln!("  final  {}", report.final_hash);
    let total = report.total;
    outln!(
        "  B  fresh world, same inputs:            {} ({} of {total} tick hashes equal)",
        verdict(report.fresh_same()),
        report.fresh_equal
    );
    outln!(
        "  C  inputs handed over in reverse order: {} ({} of {ticks})",
        verdict(report.reversed_same()),
        report.reversed_equal
    );
    outln!(
        "  D  saved at tick {}, loaded, stepped on: {} ({} of {}); save {} bytes",
        report.middle,
        verdict(report.loaded_same()),
        report.loaded_equal,
        report.loaded_total,
        report.save_bytes
    );
    outln!(
        "  E  recording replayed:                  {}; recording {} bytes",
        match &report.replay {
            Ok(_) if report.replay_same() => "same".to_string(),
            Ok(_) => "DIFFERENT".to_string(),
            Err(divergence) => format!("DIVERGED at tick {}", divergence.tick),
        },
        report.recording_bytes
    );
    outln!(
        "  F  another world seed:                  {}",
        if report.other_seed_differs {
            "differs, as it must"
        } else {
            "SAME (the hash does not see the seed)"
        }
    );
    outln!(
        "  G  {} rollbacks predicting {ROLLBACK_TICKS} ticks: {} match the authority; \
         {} windows hold an authority-only event; unexpected: {}",
        report.rollbacks,
        report.rollbacks_matched,
        report.rollbacks - report.rollbacks_matched,
        report.rollbacks_unexpected.len()
    );
    let ground = &report.ground;
    outln!(
        "  {} installed after tick {} ({} brushes, collision {}): door opened {}; {} transition asks",
        sim::determinism::GROUND,
        ground.installed_after,
        ground.brushes,
        &ground.collision_digest[..16],
        ground
            .door_opened_at
            .map_or_else(|| "NEVER".to_string(), |tick| format!("at tick {tick}")),
        ground.asks
    );
    outln!(
        "  {} entities at the end; {:.1} s",
        report.entities_end,
        started.elapsed().as_secs_f64()
    );

    let final_hash = report.final_hash.to_string();
    if let Some(prefix) = expect {
        outln!(
            "  expected final {prefix}: {}",
            if report.reaches(prefix) {
                "reached"
            } else {
                "NOT reached"
            }
        );
    }
    let passed = report.passed(expect);
    write_facts(serde_json::json!({
        "verb": "sim determinism",
        "ticks": ticks,
        "hz": hz,
        "world_seed": setup.world.seed,
        "pilot_seed": setup.pilot,
        "seats": seats,
        "wanderers": setup.world.wanderers,
        "checkpoints": report.checkpoints.iter().map(|checkpoint| serde_json::json!({
            "tick": checkpoint.tick,
            "a": checkpoint.a.to_string(),
            "b": checkpoint.b.to_string(),
        })).collect::<Vec<_>>(),
        "final": final_hash,
        "expected": expect,
        "fresh_equal": report.fresh_equal,
        "reversed_equal": report.reversed_equal,
        "loaded_equal": report.loaded_equal,
        "loaded_total": report.loaded_total,
        "replay_same": report.replay_same(),
        "other_seed_differs": report.other_seed_differs,
        "rollbacks": report.rollbacks,
        "rollbacks_matched": report.rollbacks_matched,
        "rollbacks_unexpected": report.rollbacks_unexpected,
        "save_bytes": report.save_bytes,
        "recording_bytes": report.recording_bytes,
        "entities_end": report.entities_end,
        "ground": {
            "installed_after": report.ground.installed_after,
            "brushes": report.ground.brushes,
            "collision_digest": report.ground.collision_digest,
            "door_opened_at": report.ground.door_opened_at,
            "asks": report.ground.asks,
        },
        "passed": passed,
    }));
    if passed {
        outln!("determinism: passed");
        ExitCode::SUCCESS
    } else {
        outln!("determinism: FAILED");
        ExitCode::FAILURE
    }
}

/// Runs the pilot for `ticks` ticks and writes the recording to `file`.
pub fn record(setup: &Setup, ticks: u64, file: &Path) -> ExitCode {
    let mut run = Run::new(setup);
    let mut recorder = Recorder::new(
        setup.rate.hz(),
        run.last.clone(),
        &Level::arena(),
        RECORD_EVERY,
        run.world.stance_ids(),
    );
    for tick in 1..=ticks {
        let input = pilot(setup.pilot, tick, setup.world.seats);
        let snapshot = run.step(&input, StepReason::Authority);
        recorder.record(setup.rate.msec(tick), &input, snapshot);
    }
    let recording = recorder.finish(&run.last);
    let bytes = recording.encode();
    if let Err(error) = std::fs::write(file, &bytes) {
        eprintln!("{}: {error}", file.display());
        return ExitCode::FAILURE;
    }
    outln!(
        "recorded {ticks} ticks at {} Hz to {} ({} bytes); ends at {}",
        setup.rate.hz(),
        file.display(),
        bytes.len(),
        recording.end
    );
    write_facts(serde_json::json!({
        "verb": "sim record",
        "file": file.display().to_string(),
        "ticks": ticks,
        "hz": setup.rate.hz(),
        "bytes": bytes.len(),
        "end": recording.end.to_string(),
    }));
    ExitCode::SUCCESS
}

/// Magic header for LZ4-compressed checkpoint snapshots written by
/// `kjk sim replay --keep-checkpoints`.
const CHECKPOINT_LZ4_MAGIC: &[u8; 4] = b"KJKZ";

fn write_checkpoint_file(path: &Path, snapshot: &sim::Snapshot) -> Result<(), String> {
    let raw = snapshot.encode();
    let compressed = lz4_flex::compress_prepend_size(&raw);
    let mut out = Vec::with_capacity(CHECKPOINT_LZ4_MAGIC.len() + compressed.len());
    out.extend_from_slice(CHECKPOINT_LZ4_MAGIC);
    out.extend_from_slice(&compressed);
    std::fs::write(path, out).map_err(|error| format!("{}: {error}", path.display()))
}

fn read_checkpoint_file(path: &Path) -> Result<sim::Snapshot, String> {
    let bytes = std::fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
    if bytes.starts_with(CHECKPOINT_LZ4_MAGIC) {
        let raw = lz4_flex::decompress_size_prepended(&bytes[CHECKPOINT_LZ4_MAGIC.len()..])
            .map_err(|error| format!("{}: {error}", path.display()))?;
        sim::Snapshot::decode_any(&raw).map_err(|error| format!("{}: {error}", path.display()))
    } else {
        sim::Snapshot::decode_any(&bytes).map_err(|error| format!("{}: {error}", path.display()))
    }
}

/// Plays a recording back and compares it with the hashes it carries. Its
/// levels are built with `profile`, and a recording made with another mod
/// profile is refused (`Recording::check_profile`).
///
/// With `keep_checkpoints`, every `keep_every`th periodic checkpoint snapshot,
/// every post-install snapshot and the final snapshot are written into that
/// folder. With `converted`, the recording is decoded through
/// `Recording::decode_converting` and compared by `Snapshot::first_party_hash`
/// against converted snapshots in that folder (`docs/EQUIVALENCE.md`).
pub fn replay(
    discovery: &vfs::Discovery,
    file: &Path,
    profile: Option<std::sync::Arc<kjk_game::profile::LoadedProfile>>,
    keep_checkpoints: Option<&Path>,
    keep_every: usize,
    converted: Option<&Path>,
) -> ExitCode {
    if keep_checkpoints.is_some() && converted.is_some() {
        eprintln!("--keep-checkpoints and --converted cannot be used together");
        return ExitCode::FAILURE;
    }
    if let Some(dir) = keep_checkpoints
        && let Err(error) = std::fs::create_dir_all(dir)
    {
        eprintln!("{}: {error}", dir.display());
        return ExitCode::FAILURE;
    }
    let recording = match std::fs::read(file)
        .map_err(|error| error.to_string())
        .and_then(|bytes| {
            if converted.is_some() {
                Recording::decode_converting(&bytes).map_err(|error| error.to_string())
            } else {
                Recording::from_file(&bytes).map_err(|error| error.to_string())
            }
        }) {
        Ok(recording) => recording,
        Err(error) => {
            eprintln!("{}: {error}", file.display());
            return ExitCode::FAILURE;
        }
    };
    let started = Instant::now();
    // A recording made in a module replays in it, and in each module it
    // went to, planned here from its announcement.
    let mut installers = Installers::with_profile(profile.clone());
    let staged = std::env::var("KJK_REPLAY_STAGE").ok().map(|name| {
        let hostile: Vec<String> = std::env::var("KJK_REPLAY_HOSTILE")
            .map(|h| h.split(',').filter(|s| !s.is_empty()).map(String::from).collect())
            .unwrap_or(Vec::new());
        let anims = std::sync::Arc::new(kjk_game::stage::anims(discovery).0);
        let players = recording.start.place.as_ref().map_or(1, |place| place.players);
        kjk_game::stage::Stage::named_with_profile_and_modes(
            discovery,
            &name,
            None,
            anims,
            true,
            recording.start.seats(),
            players,
            profile.as_deref(),
            None,
            &crate::builtin_combat_modes(),
        )
        .map(|stage| stage.with_factions(&hostile, &[]).level)
    });
    let level = match staged {
        Some(Ok(level)) => level,
        Some(Err(error)) => {
            eprintln!("stage: {error}");
            return ExitCode::FAILURE;
        }
        None => match installers.recording_level(discovery, &recording) {
            Ok(level) => level,
            Err(error) => {
                eprintln!("{}: refused: {error}", file.display());
                return ExitCode::FAILURE;
            }
        },
    };
    let mut seats = BTreeMap::new();
    let mut times: Option<(String, Vec<(u64, u128)>)> = std::env::var("KJK_REPLAY_TIMES")
        .ok()
        .map(|path| (path, Vec::with_capacity(recording.ticks.len())));
    let mut stepped = Instant::now();
    let rules = profile.as_ref().map_or_else(
        || std::sync::Arc::new(rules::RuleBook::defaults()),
        |loaded| std::sync::Arc::clone(&loaded.rules),
    );
    let mut checkpoints_checked = 0usize;
    let result = if let Some(dir) = converted {
        recording
            .play_converted(
                &level,
                &mut |announcement| {
                    installers
                        .get(discovery, &announcement.game)?
                        .level_for(announcement)
                },
                &mut |snapshot| {
                    if let Some((_, times)) = &mut times {
                        times.push((snapshot.tick, stepped.elapsed().as_micros()));
                    }
                    watch_seats(&mut seats, snapshot);
                    stepped = Instant::now();
                },
                &mut |point| {
                    let path = dir.join(point.file_name());
                    if !path.exists() {
                        return Ok(None);
                    }
                    let base = read_checkpoint_file(&path)?;
                    Ok(Some(base.first_party_hash()))
                },
                true,
                &rules,
            )
            .map(|(last, count)| {
                checkpoints_checked = count;
                last
            })
    } else {
        let stride = keep_every.max(1);
        let mut tick_checkpoint_index = 0usize;
        recording.play_keeping_checkpoints(
            &level,
            &mut |announcement| {
                installers
                    .get(discovery, &announcement.game)?
                    .level_for(announcement)
            },
            &mut |snapshot| {
                if let Some((_, times)) = &mut times {
                    times.push((snapshot.tick, stepped.elapsed().as_micros()));
                }
                watch_seats(&mut seats, snapshot);
                stepped = Instant::now();
            },
            &mut |point, snapshot| {
                let Some(dir) = keep_checkpoints else {
                    return Ok(());
                };
                if matches!(point, sim::CheckpointPoint::Tick(_)) {
                    let keep = tick_checkpoint_index.is_multiple_of(stride);
                    tick_checkpoint_index += 1;
                    if !keep {
                        return Ok(());
                    }
                }
                write_checkpoint_file(&dir.join(point.file_name()), snapshot)
            },
            true,
            &rules,
        )
    };
    if let Some((path, times)) = &times {
        let lines: String = times
            .iter()
            .map(|(tick, us)| format!("{tick} {us}\n"))
            .collect();
        if let Err(error) = std::fs::write(path, lines) {
            eprintln!("{path}: {error}");
        }
    }
    let seconds = started.elapsed().as_secs_f64();
    let ticks = recording.ticks.len();
    let commands: usize = recording.ticks.iter().map(|tick| tick.input.len()).sum();
    let sim_ms: u64 = recording
        .ticks
        .iter()
        .map(|tick| u64::from(tick.msec))
        .sum();
    outln!(
        "replay: {ticks} ticks ({:.1} s of sim time at {} Hz, {commands} commands) from tick {}, {} checkpoints",
        sim_ms as f64 / 1000.0,
        recording.hz,
        recording.start.tick,
        recording.checkpoints.len()
    );
    for (seat, seen) in &seats {
        let taken: Vec<String> = seen
            .taken
            .iter()
            .map(|(result, count)| format!("{result} {count}"))
            .collect();
        outln!(
            "  seat {seat}: lowest HP {:.2}, lowest bar {:.2}; seen: {}; taken: {}; blows held for its grace: {}",
            f64::from(seen.lowest_hp) / 100.0,
            f64::from(seen.lowest_bar) / 100.0,
            if seen.seen.is_empty() {
                "nothing".to_string()
            } else {
                seen.seen.iter().cloned().collect::<Vec<_>>().join(", ")
            },
            if taken.is_empty() {
                "nothing".to_string()
            } else {
                taken.join(", ")
            },
            seen.held.len()
        );
    }
    let (verdict, end_hash, code) = match &result {
        Ok(last) => {
            let hash = if converted.is_some() {
                last.first_party_hash()
            } else {
                last.hash()
            };
            if converted.is_some() {
                outln!(
                    "  ends at {} (first-party, {checkpoints_checked} checkpoints); {seconds:.2} s",
                    hash
                );
            } else {
                outln!("  ends at {} as recorded; {seconds:.2} s", hash);
            }
            ("same", hash.to_string(), ExitCode::SUCCESS)
        }
        Err(divergence) => {
            outln!(
                "  DIVERGED by tick {}: recorded {}, replayed {}{}",
                divergence.tick,
                divergence.recorded,
                divergence.replayed,
                divergence
                    .reason
                    .as_ref()
                    .map_or_else(String::new, |reason| format!(" ({reason})"))
            );
            ("diverged", recording.end.to_string(), ExitCode::FAILURE)
        }
    };
    write_facts(serde_json::json!({
        "verb": "sim replay",
        "file": file.display().to_string(),
        "ticks": ticks,
        "hz": recording.hz,
        "commands": commands,
        "result": verdict,
        "end": end_hash,
        "converted": converted.is_some(),
        "checkpoints_checked": checkpoints_checked,
        "divergence_tick": result.as_ref().err().map(|divergence| divergence.tick),
        "seats": seats.iter().map(|(seat, seen)| serde_json::json!({
            "seat": seat, "lowest_hp": seen.lowest_hp, "lowest_bar": seen.lowest_bar,
            "seen": seen.seen, "taken": seen.taken, "held": seen.held.len(),
        })).collect::<Vec<_>>(),
    }));
    code
}

/// What a seat did in a replayed fight: its lowest hit points and bar
/// (hundredths), the powers and specials seen running, what was done to it
/// (its events by result, each once by sequence and tick), and the blows
/// held for its grace (I25, C19; by striker and tick).
struct Seen {
    lowest_hp: i32,
    lowest_bar: i32,
    seen: BTreeSet<String>,
    taken: BTreeMap<String, u32>,
    events: BTreeSet<(u16, u64)>,
    held: BTreeSet<(u32, u64)>,
}

/// Adds `snapshot`'s seats to what they were seen doing.
fn watch_seats(seats: &mut BTreeMap<u8, Seen>, snapshot: &sim::Snapshot) {
    let now = snapshot.time_ms;
    for entity in &snapshot.entities {
        let (sim::Kind::Avatar(seat), Some(fighter)) = (entity.kind, entity.fighter) else {
            continue;
        };
        let seen = seats.entry(seat.0).or_insert(Seen {
            lowest_hp: fighter.hp,
            lowest_bar: fighter.fp,
            seen: BTreeSet::new(),
            taken: BTreeMap::new(),
            events: BTreeSet::new(),
            held: BTreeSet::new(),
        });
        seen.lowest_hp = seen.lowest_hp.min(fighter.hp);
        seen.lowest_bar = seen.lowest_bar.min(fighter.fp);
        for event in fighter.events.iter().flatten() {
            if seen.events.insert((event.sequence, event.tick)) {
                let result = format!("{:?}", event.result).to_lowercase();
                *seen.taken.entry(result).or_insert(0) += 1;
            }
        }
        seen.held.extend(
            fighter
                .grace
                .iter()
                .flatten()
                .map(|blow| (blow.by.0, blow.tick)),
        );
        let force = &fighter.force;
        let shooting = &fighter.shooting;
        let running = [
            (force.speed_until > now, "speed"),
            (force.protect_until > now, "protect"),
            (force.absorb_until > now, "absorb"),
            (force.trick_until > now, "mind trick"),
            (force.raging(now) > 0, "rage"),
            (force.sight_until > now, "sight"),
            (force.jumping, "force jump"),
            (shooting.charging_from.is_some(), "Power Blast charge"),
            (shooting.burst > 0, "Rapid Shot burst"),
            (shooting.aiming, "Aim"),
            (shooting.steadying, "Sniper Shot steady"),
            (fighter.saber.in_special(), "saber special"),
        ];
        seen.seen.extend(
            running
                .iter()
                .filter(|(on, _)| *on)
                .map(|(_, name)| (*name).to_string()),
        );
        if let Some(channel) = force.channel {
            seen.seen
                .insert(format!("{:?}", channel.power).to_lowercase());
        }
        if let Some((gesture, _)) = force.hand.filter(|(_, until)| *until > now) {
            seen.seen.insert(format!("{gesture:?} hand").to_lowercase());
        }
    }
}

/// Runs the pilot for `ticks` ticks and saves; then steps `then` more ticks
/// and prints the hash a load of this save must reach after as many.
pub fn save(setup: &Setup, ticks: u64, then: u64, file: &Path) -> ExitCode {
    let mut run = Run::new(setup);
    for tick in 1..=ticks {
        run.step(
            &pilot(setup.pilot, tick, setup.world.seats),
            StepReason::Authority,
        );
    }
    let save = Save {
        hz: setup.rate.hz(),
        level: Level::arena().id(),
        snapshot: run.last.clone(),
        script: ScriptVmState::default(),
        stances: run.world.stance_ids(),
        power_labels: run.world.power_labels(),
        feat_labels: run.world.feat_labels(),
        mods: run.world.saved_mods(),
    };
    let bytes = save.encode();
    if let Err(error) = std::fs::write(file, &bytes) {
        eprintln!("{}: {error}", file.display());
        return ExitCode::FAILURE;
    }
    let saved = run.last.hash();
    for tick in ticks + 1..=ticks + then {
        run.step(
            &pilot(setup.pilot, tick, setup.world.seats),
            StepReason::Authority,
        );
    }
    outln!(
        "saved tick {ticks} to {} ({} bytes): {saved}",
        file.display(),
        bytes.len()
    );
    outln!("  {then} ticks later, without a load: {}", run.last.hash());
    write_facts(serde_json::json!({
        "verb": "sim save",
        "file": file.display().to_string(),
        "tick": ticks,
        "bytes": bytes.len(),
        "saved": saved.to_string(),
        "then": then,
        "then_hash": run.last.hash().to_string(),
    }));
    ExitCode::SUCCESS
}

pub(crate) use crate::levels::Installers;

/// What `kjk sim view --replay` runs a recording in. It returns the level the
/// recording starts in, the world at its start, and a lifecycle that plans
/// each module the recording went to. When `profile` is given, each module is
/// built with that profile's mods and the world plays by its rule book. A
/// recording made with another mod profile, or whose level data or stance
/// sets differ, is refused (`Recording::check_level`).
pub fn replay_setup(
    discovery: &vfs::Discovery,
    recording: &Recording,
    profile: Option<std::sync::Arc<kjk_game::profile::LoadedProfile>>,
) -> Result<(Level, SimWorld, Option<crate::sim_host::Lifecycle>), String> {
    let rules = profile.as_ref().map_or_else(
        || std::sync::Arc::new(rules::RuleBook::defaults()),
        |loaded| std::sync::Arc::clone(&loaded.rules),
    );
    let mut installers = Installers::with_profile(profile);
    let level = installers.recording_level(discovery, recording)?;
    let game = recording
        .start
        .place
        .as_ref()
        .map(|place| place.game.clone())
        .or_else(|| recording.installs.first().map(|a| a.game.clone()));
    let lifecycle = match game {
        None => None,
        Some(game) => {
            if recording.installs.iter().any(|a| a.game != game) {
                return Err("the recording installs modules of two games".into());
            }
            Some(crate::sim_host::Lifecycle {
                installer: installers.get(discovery, &game)?,
                body: None,
                first: None,
            })
        }
    };
    let mut start = SimWorld::from_snapshot_with_rules(&recording.start, level.clone(), rules)
        .map_err(|error| error.to_string())?;
    start.set_script_state(recording.script.clone());
    Ok((level, start, lifecycle))
}

/// Loads a save, checks it encodes back to the same bytes, and steps on
/// with the pilot.
pub fn load(
    discovery: &vfs::Discovery,
    file: &Path,
    then: u64,
    pilot_seed: u64,
    seats: u8,
) -> ExitCode {
    let bytes = match std::fs::read(file) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("{}: {error}", file.display());
            return ExitCode::FAILURE;
        }
    };
    let save = match Save::decode(&bytes) {
        Ok(save) => save,
        Err(error) => {
            eprintln!("{}: {error}", file.display());
            return ExitCode::FAILURE;
        }
    };
    let Some(rate) = TickRate::new(save.hz) else {
        eprintln!("{}: tick rate {} is out of range", file.display(), save.hz);
        return ExitCode::FAILURE;
    };
    let round_trip = save.encode() == bytes;
    let level = match Installers::default().level_named(
        discovery,
        &save.level,
        save.snapshot.place.as_ref(),
        save.snapshot.seats(),
    ) {
        Ok(level) => level,
        Err(error) => {
            eprintln!("{}: refused: {error}", file.display());
            return ExitCode::FAILURE;
        }
    };
    let mut run = match save.world_as_saved(level) {
        Ok(world) => Run {
            world,
            rate,
            last: save.snapshot.clone(),
        },
        Err(error) => {
            eprintln!("{}: refused: {error}", file.display());
            return ExitCode::FAILURE;
        }
    };
    let loaded = run.last.hash();
    let from = run.last.tick;
    for tick in from + 1..=from + then {
        run.step(&pilot(pilot_seed, tick, seats), StepReason::Authority);
    }
    outln!(
        "loaded tick {from} at {} Hz from {} (level {}): {loaded}",
        save.hz,
        file.display(),
        save.level.name
    );
    outln!(
        "  encodes back to the same bytes: {}",
        if round_trip { "yes" } else { "NO" }
    );
    outln!("  {then} ticks later: {}", run.last.hash());
    write_facts(serde_json::json!({
        "verb": "sim load",
        "file": file.display().to_string(),
        "tick": from,
        "hz": save.hz,
        "loaded": loaded.to_string(),
        "round_trip": round_trip,
        "then": then,
        "then_hash": run.last.hash().to_string(),
    }));
    if round_trip {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// How `rates` measures each cell: the sim time of one round, the rounds,
/// and the seed of the scripted commands.
pub struct Measure {
    pub seconds: u64,
    pub rounds: u32,
    pub pilot_seed: u64,
}

/// One round's step times of a cell, in microseconds, and the mean size of
/// the snapshots sampled.
struct Round {
    mean: f64,
    p99: f64,
    max: f64,
    snapshot: usize,
}

/// One second of sim time stepped before the timed steps, so that the
/// world's first ticks (its scripts and caches starting) are not timed.
const WARM_UP_SECONDS: u64 = 1;

/// Every this many ticks the snapshot is encoded to measure its size. The
/// step after an encoding is not timed, because the encoding leaves the
/// processor's caches full of the snapshot instead of the world.
const SIZE_EVERY: u64 = 50;

/// One round of a cell: a fresh world of `count` entities stepped at `rate`.
fn round(count: u32, rate: TickRate, measure: &Measure) -> Round {
    let seats = 4u8;
    let setup = Setup {
        world: WorldConfig {
            seed: 1,
            seats,
            wanderers: count.saturating_sub(u32::from(seats)),
            spawn: [0.0; 3],
            yaw: 90.0,
            sheet: sim::combat::Sheet::dev_soldier(),
            guests: sim::Guests::Avatars,
        },
        rate,
        pilot: measure.pilot_seed,
    };
    let mut run = Run::new(&setup);
    let warm = u64::from(rate.hz()) * WARM_UP_SECONDS;
    let ticks = u64::from(rate.hz()) * measure.seconds;
    let mut times: Vec<Duration> = Vec::with_capacity(ticks as usize);
    let (mut bytes, mut sizes) = (0, 0);
    let mut after_encode = false;
    for tick in 1..=warm + ticks {
        let input = pilot(measure.pilot_seed, tick, seats);
        let started = Instant::now();
        run.step(&input, StepReason::Authority);
        let took = started.elapsed();
        if tick > warm && !after_encode {
            times.push(took);
        }
        after_encode = tick > warm && tick % SIZE_EVERY == 0;
        if after_encode {
            bytes += run.last.encode().len();
            sizes += 1;
        }
    }
    times.sort();
    let micros = |duration: Duration| duration.as_secs_f64() * 1e6;
    Round {
        mean: times.iter().map(|time| micros(*time)).sum::<f64>() / times.len() as f64,
        p99: micros(times[times.len() * 99 / 100]),
        max: micros(times[times.len() - 1]),
        snapshot: bytes / sizes.max(1),
    }
}

/// The median of `values` (the upper one of an even count).
fn median(mut values: Vec<f64>) -> f64 {
    values.sort_by(f64::total_cmp);
    values[values.len() / 2]
}

/// Timing of candidate tick rates: what a step costs at several entity
/// counts, how many whole milliseconds each rate's ticks cover, and how the
/// fixed step meets display frames.
pub fn rates(rates: &[TickRate], entities: &[u32], measure: Measure) -> ExitCode {
    let Measure {
        seconds,
        rounds,
        pilot_seed,
    } = measure;
    let profile = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    outln!(
        "tick rates ({profile} build; {WARM_UP_SECONDS} s of sim time to warm up, then {seconds} s timed per round, {rounds} rounds per cell)"
    );

    outln!("milliseconds per tick (the first 12 ticks):");
    let mut schedules = Vec::new();
    for rate in rates {
        let msecs: Vec<u32> = (1..=12).map(|tick| rate.msec(tick)).collect();
        let uneven = msecs.iter().any(|&msec| msec != msecs[0]);
        outln!(
            "  {:>4} Hz: {}{}",
            rate.hz(),
            msecs
                .iter()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join(" "),
            if uneven { "  (uneven)" } else { "" }
        );
        schedules.push(serde_json::json!({ "hz": rate.hz(), "msec": msecs, "uneven": uneven }));
    }

    outln!(
        "step cost (step + snapshot), microseconds, the median of the rounds; core share = mean x rate:"
    );
    outln!(
        "  {:>8} {:>5} {:>8} {:>8} {:>8} {:>7} {:>9} {:>11}",
        "entities",
        "Hz",
        "mean",
        "p99",
        "max",
        "core%",
        "snap B",
        "full kB/s"
    );
    let mut costs = Vec::new();
    for &count in entities {
        for rate in rates {
            let measured: Vec<Round> = (0..rounds).map(|_| round(count, *rate, &measure)).collect();
            let of = |figure: fn(&Round) -> f64| median(measured.iter().map(figure).collect());
            let (mean, p99, max) = (of(|r| r.mean), of(|r| r.p99), of(|r| r.max));
            let share = mean * f64::from(rate.hz()) / 1e4;
            let snapshot = measured[0].snapshot;
            let rate_kb = snapshot as f64 * f64::from(rate.hz()) / 1000.0;
            outln!(
                "  {count:>8} {:>5} {mean:>8.1} {p99:>8.1} {max:>8.1} {share:>7.3} {snapshot:>9} {rate_kb:>11.1}",
                rate.hz()
            );
            costs.push(serde_json::json!({
                "entities": count,
                "hz": rate.hz(),
                "mean_us": mean,
                "p99_us": p99,
                "max_us": max,
                "round_means_us": measured.iter().map(|r| r.mean).collect::<Vec<_>>(),
                "core_percent": share,
                "snapshot_bytes": snapshot,
                "full_snapshot_kb_per_s": rate_kb,
            }));
        }
    }

    outln!("fixed step against display frames (10 s, frame times jittered +-20%):");
    outln!(
        "  {:>5} {:>7} {:>10} {:>10} {:>10} {:>10}",
        "Hz",
        "display",
        "0 ticks",
        "1 tick",
        "2+ ticks",
        "max/frame"
    );
    let mut frames_report = Vec::new();
    let mut jitter = SimRng::new(pilot_seed, 99);
    for rate in rates {
        for display in [30u32, 60, 144, 240] {
            let mut clock = Accumulator::new(*rate, 0);
            let mut counts = [0u64; 3];
            let mut most = 0;
            let frame = 1.0 / f64::from(display);
            let mut wall = 0.0;
            while wall < 10.0 {
                let elapsed = frame * f64::from(jitter.range(0.8, 1.2));
                wall += elapsed;
                let due = clock.advance(Duration::from_secs_f64(elapsed)).len();
                counts[due.min(2)] += 1;
                most = most.max(due);
            }
            let frames: u64 = counts.iter().sum();
            let percent = |count: u64| count as f64 * 100.0 / frames as f64;
            outln!(
                "  {:>5} {display:>7} {:>9.1}% {:>9.1}% {:>9.1}% {most:>10}",
                rate.hz(),
                percent(counts[0]),
                percent(counts[1]),
                percent(counts[2]),
            );
            frames_report.push(serde_json::json!({
                "hz": rate.hz(),
                "display_hz": display,
                "frames_without_tick_percent": percent(counts[0]),
                "frames_one_tick_percent": percent(counts[1]),
                "frames_two_plus_percent": percent(counts[2]),
                "max_ticks_in_a_frame": most,
            }));
        }
    }

    outln!(
        "per rate: tick length, mean wait for the next tick, ticks to re-predict at 100 / 200 ms:"
    );
    let mut derived = Vec::new();
    for rate in rates {
        let tick_ms = 1000.0 / f64::from(rate.hz());
        let resim = |rtt: f64| (rtt / tick_ms).ceil() as u32;
        outln!(
            "  {:>5} Hz: {tick_ms:>6.2} ms, {:>5.2} ms, {:>3} / {:>3}",
            rate.hz(),
            tick_ms / 2.0,
            resim(100.0),
            resim(200.0)
        );
        derived.push(serde_json::json!({
            "hz": rate.hz(),
            "tick_ms": tick_ms,
            "mean_input_wait_ms": tick_ms / 2.0,
            "repredict_ticks_100ms": resim(100.0),
            "repredict_ticks_200ms": resim(200.0),
        }));
    }

    write_facts(serde_json::json!({
        "verb": "sim rates",
        "profile": profile,
        "seconds": seconds,
        "warm_up_seconds": WARM_UP_SECONDS,
        "rounds": rounds,
        "schedules": schedules,
        "costs": costs,
        "frames": frames_report,
        "derived": derived,
    }));
    ExitCode::SUCCESS
}
