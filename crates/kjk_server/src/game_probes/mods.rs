//! A server with the mods of its settings, and players with the same mods, without any and with
//! other ones. Another check has the mods of a sample project. Nobody needs the files of a game.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use net::NetTime;
use net::io::Clock;
use net::wire::{GameFingerprint, SERVER_MODS};
use record::ContentRecords;
use server_port::cells::{FIRST, is_area};
use sim::action::Goal;
use sim::event_log::{LogEntry, LogFilter, LogPayload};
use sim::{CellId, SimWorld, UniverseRecording, WorldConfig};
use sim_core::InternId;
use sim_core::campaign::DefeatRule;
use universe_host::recorder::recordings;

use super::{GamePlayer, MadeUp, OwnMods, records, with_server};
use crate::probes::{replay_all, settings};
use crate::{Mods, Ports, Settings, World as _, replay};

/// The records, the rules of the game and the rules of the session.
const WORLD: &str = "check-world";
/// A module that counts what three shops earn. It is that of a template for new mods.
const SHOPS: &str = "check-shops";
/// A script that sends an event of its own when somebody boards a ship or flies somewhere.
const GREETS: &str = "check-greets";

/// The shops count in so many parts of a credit.
const PARTS: u64 = 3_600;

const SCRIPT: &str = r#"
fn on_event(ctx) {
    emit_event("greets.seen", `topic=${ctx.topic}`, ctx.actors[0], ());
}
"#;

type Failed = Result<(), String>;

fn write(file: &Path, bytes: impl AsRef<[u8]>) -> Failed {
    let named = |why: std::io::Error| format!("{}: {why}", file.display());
    fs::create_dir_all(file.parent().unwrap_or(file)).map_err(named)?;
    fs::write(file, bytes).map_err(named)
}

/// Writes the `mod.toml` of the mod `id` for the game `game` into its folder in `all`.
fn manifest(all: &Path, id: &str, game: &str, rest: &str) -> Failed {
    let text = format!(
        r#"
[mod]
id = "{id}"
name = "{id}"
version = "1.0.0"
schema_version = 1
redistributable = true
game = "{game}"
tier = 2
engine_api = "0.2"
authors = ["kjk-engine"]
description = "A mod for the check of a server."
{rest}"#
    );
    write(&all.join(id).join("mod.toml"), text)
}

/// Writes the mods of the server into the folder `all`.
fn write_mods(all: &Path) -> Failed {
    let world = r#"
[capabilities]
records = true
rules = true

[session]
seats = 8
guests = "character"
"#;
    manifest(all, WORLD, "k1", world)?;
    let fast = r#"
schema = 1
record = "kjk.space:travel/hyperdrive"
[fields]
charge_s = 1
light_years_per_s = 100000
well_radii = 0.01
"#;
    write(&all.join(WORLD).join("records/fast.rec.toml"), fast)?;
    let quick = "[force.pool]\nrefill_ms = 10000\n";
    write(&all.join(WORLD).join("rules/quick.toml"), quick)?;

    let shops = include_str!("../../../kjk/templates/mod/system/capabilities.toml");
    manifest(all, SHOPS, "k1", &format!("[capabilities]\n{shops}"))?;
    let module = include_bytes!("../../../kjk/templates/mod/system/system.wasm");
    write(&all.join(SHOPS).join("system.wasm"), module)?;

    let greets = r#"
[requires]
interfaces = ["kjk.interop@1"]
[capabilities]
scripts = true
[scripts]
entry = "greets.rhai"
[events.subscribe]
"vehicle.entered" = true
"space.cell.entered" = true
[streaming]
multi_cell = true
"#;
    manifest(all, GREETS, "k1", greets)?;
    write(&all.join(GREETS).join("greets.rhai"), SCRIPT)
}

/// The settings of a server with one universe, whose line about records is `line` instead.
fn settings_with(folder: &Path, line: &str) -> Result<Settings, String> {
    let _ = settings(folder, 4)?;
    let file = folder.join("server.toml");
    let text = fs::read_to_string(&file).map_err(|why| why.to_string())?;
    write(
        &file,
        text.replace("records = [\"fast.rec.toml\"]", line).as_str(),
    )?;
    let mut settings = Settings::read(&file)?;
    settings.universes.truncate(1);
    Ok(settings)
}

/// The line of the settings that names the three mods in the folder `all`.
fn line(all: &str) -> String {
    let names = [WORLD, SHOPS, GREETS].map(|id| format!("{all}/{id}"));
    format!("mods = {names:?}")
}

fn world(settings: &Settings) -> Result<Ports, String> {
    let mods = Mods::of(settings, None)?;
    Ports::with_files(settings, mods, Some(&|_, _| Ok(Arc::new(MadeUp))))
}

/// The game of a player with the mods of `settings`.
fn game_with(settings: &Settings) -> Result<(ContentRecords, OwnMods), String> {
    let mods = Mods::of(settings, None)?;
    let own = mods.profile.ok_or("the settings name no mods")?;
    let same = own.same.ok_or("no mod changes the simulation")?;
    let mods = OwnMods {
        game: own.game,
        hooks: mods.hooks,
        rules: own.rules,
        says: vec![GameFingerprint {
            game: SERVER_MODS.to_string(),
            digest: same.digest(),
            groups: Vec::new(),
        }],
    };
    Ok((own.records, mods))
}

/// A player with the game `game` cannot join `settings`. The player reads the text `why`.
fn is_refused(
    settings: &Settings,
    clock: &Clock,
    (nonce, game): (u64, (ContentRecords, OwnMods)),
    why: &str,
) -> Failed {
    let server = settings.universes[0].address;
    let mut player = GamePlayer::with_mods(server, Arc::clone(clock), nonce, game)?;
    let plays = |own: &GamePlayer| own.character().is_some();
    match player.until(("a player with other mods", 20), clock, |_, _| (), plays) {
        Err(says) if says.contains(why) => Ok(()),
        other => Err(format!(
            "a player with other mods has {other:?} instead of {why:?}"
        )),
    }
}

/// What the recordings of the server say about its mods. The answer has the cells in which the
/// script heard something, and the parts of credits in the table of the module when the last
/// recording began.
fn recorded(settings: &Settings, world: &Ports) -> Result<(BTreeSet<CellId>, u64), String> {
    let filter = LogFilter {
        topics: vec!["greets.*".to_string()],
        sender: Some(GREETS.to_string()),
        ..LogFilter::default()
    };
    let (mut cells, mut earned) = (BTreeSet::new(), 0);
    for file in recordings(&replay::folder(settings, 0)).map_err(|why| why.to_string())? {
        replay::audit(world, 0, &file, &filter, &mut |entry| {
            cells.insert(entry.cell);
        })?;
        let bytes = fs::read(&file).map_err(|why| why.to_string())?;
        let head = UniverseRecording::decode(&bytes);
        let head = head.map_err(|why| why.to_string())?.initial_head;
        let rows = head.mod_tables.named(SHOPS, "shops").into_iter();
        let values = rows.flat_map(|table| table.from(&[]).map(|(_, value)| value.to_vec()));
        let numbers = values.filter_map(|value| Some(u64::from_le_bytes(value.try_into().ok()?)));
        earned = earned.max(numbers.sum());
    }
    Ok((cells, earned))
}

/// A server has the records, the rules, the module and the script of the mods that its settings
/// name, in its ports and in an area of the game. A player with the same mods plays there, and is
/// still there after the server has stopped and started again. Players without mods or with another
/// version of one are told which mods the server has. A server without mods refuses the player who
/// has some. Wrong mods stop the server before it starts.
pub fn a_server_has_the_mods_of_its_settings(folder: &Path) -> Result<String, String> {
    write_mods(&folder.join("mods"))?;
    write_mods(&folder.join("others"))?;
    write(
        &folder.join("others").join(GREETS).join("greets.rhai"),
        format!("{SCRIPT}\n// Another version.\n"),
    )?;
    let settings = settings_with(folder, &line("mods"))?;
    let others = settings_with(&folder.join("other"), &line("../others"))?;
    let world = world(&settings)?;
    let first = world.level_of(0, FIRST, None, "")?;
    let first = SimWorld::new(WorldConfig::one_seat(), first).map_err(|why| why.to_string())?;
    let session = first.hooks().session;
    if (session.seats, session.defeat) != (Some(8), DefeatRule::SafePlace) {
        return Err(format!("the rules of the session are {session:?}"));
    }
    if world.rules().is_default() {
        return Err("the rules are those without the mods".to_string());
    }

    let started = Instant::now();
    let clock: Clock = Arc::new(move || NetTime(started.elapsed().as_micros() as u64 + 1));
    let server = settings.universes[0].address;
    let own = game_with(&settings)?;
    let mut player = GamePlayer::with_mods(server, Arc::clone(&clock), 1, own)?;
    let names = format!("{WORLD} 1.0.0, {SHOPS} 1.0.0, {GREETS} 1.0.0");
    let visited = with_server(&settings, &world, || {
        let plain = (records(None)?, OwnMods::default());
        is_refused(&settings, &clock, (2, plain), &names)?;
        is_refused(&settings, &clock, (3, game_with(&others)?), &names)?;
        player.until(("in a ship", 30), &clock, GamePlayer::boards, |own| {
            own.ship().is_some()
        })?;
        let launch = |own: &mut GamePlayer, now| own.travels(now, Goal::Launch);
        player.until(("in space", 40), &clock, launch, |own| {
            own.character().is_some() && !own.is_in_port()
        })?;
        let taris = ("kjk.space:body/taris", "kjk.space:system/taris");
        let undercity = ("kjk.space:site/taris_undercity", "tar_m04aa");
        player.visits(&clock, taris, undercity)
    })?;
    let before = (player.character(), player.ship());
    with_server(&settings, &world, || {
        player.comes_back(&clock, 4)?;
        let is_back = |own: &GamePlayer| own.character().is_some();
        player.until(("back", 60), &clock, |_, _| (), is_back)
    })?;
    if before != (player.character(), player.ship()) {
        return Err("the player came back as somebody else".to_string());
    }

    let (cells, earned) = recorded(&settings, &world)?;
    if !cells.contains(&FIRST) || !cells.iter().any(|cell| is_area(*cell)) || earned == 0 {
        return Err(format!(
            "the script heard something in the cells {cells:?}, and the shops earned {earned} parts of a credit"
        ));
    }
    let replayed = replay_all(&settings, &world)?;

    let plain = settings_with(&folder.join("plain"), "")?;
    with_server(&plain, &Ports::new(&plain)?, || {
        let why = "The server plays without mods";
        is_refused(&plain, &clock, (5, game_with(&settings)?), why)
    })?;
    let wrong = wrong_mods_are_named(&folder.join("wrong"))?;
    Ok(format!(
        "a player with the same mods was in a port and in an area {visited:.1} s after the start in space, and back after a new start. The script heard something in {} cells, and the shops had {:.2} credits in the save. {replayed}. Three players with other mods were refused. {wrong} wrong lists of mods were named",
        cells.len(),
        earned as f64 / PARTS as f64
    ))
}

/// The files of the sample project Wayfarers that a server reads.
macro_rules! wayfarers {
    ($($file:literal),*) => {
        [$(($file, include_str!(concat!("../../../../samples/projects/wayfarers/", $file)))),*]
    };
}

/// The settings of the sample project Wayfarers for a group of friends run on one server without a
/// window and without the files of a game. One friend flies to a wreck, gets the credits of the
/// project for it, and lands on the moon. The other one is on the planet meanwhile. The server stops
/// and starts again, and both go on where they were.
pub fn friends_play_a_sample_project(folder: &Path) -> Result<String, String> {
    let files = wayfarers![
        "server.toml",
        "mod.toml",
        "records/lantern.rec.toml",
        "records/ships.rec.toml",
        "scripts/wayfarers.rhai",
        "ui/screens/garage.toml",
        "rules/server/mod.toml"
    ];
    let project = folder.join("wayfarers");
    for (file, text) in files {
        write(&project.join(file), text)?;
    }
    // Everything else is as in the sample.
    let free = settings(&folder.join("free"), 4)?;
    let mut settings = Settings::read(&project.join("server.toml"))?;
    settings.build = free.build;
    settings.directory = free.directory;
    settings.recordings = free.recordings;
    settings.universes[0].listen = free.universes[0].listen;
    settings.universes[0].address = free.universes[0].address;
    let world = Ports::new(&settings)?;

    let started = Instant::now();
    let clock: Clock = Arc::new(move || NetTime(started.elapsed().as_micros() as u64 + 1));
    let server = settings.universes[0].address;
    let game = game_with(&settings)?;
    let new = |nonce| GamePlayer::with_mods(server, Arc::clone(&clock), nonce, game.clone());
    let (mut pilot, mut friend) = (new(1)?, new(2)?);
    let plays = |own: &GamePlayer| own.character().is_some();
    let landed = with_server(&settings, &world, || {
        beside(&mut friend, &clock, || finds_a_wreck(&mut pilot, &clock))
    })?;
    let places = |pilot: &GamePlayer, friend: &GamePlayer| {
        [pilot, friend].map(|own| (own.character(), own.ship(), own.client.home_cell()))
    };
    let before = places(&pilot, &friend);
    if before[0].2 == before[1].2 {
        return Err(format!("both friends are in one place: {before:?}"));
    }
    with_server(&settings, &world, || {
        pilot.comes_back(&clock, 3)?;
        friend.comes_back(&clock, 4)?;
        beside(&mut friend, &clock, || {
            pilot.until(("the pilot is back", 60), &clock, |_, _| (), plays)
        })?;
        friend.until(("the friend is back", 60), &clock, |_, _| (), plays)
    })?;
    let after = places(&pilot, &friend);
    if before != after {
        return Err(format!("{before:?} came back as {after:?}"));
    }

    let filter = LogFilter {
        topics: vec!["wayfarers.earned".to_string()],
        ..LogFilter::default()
    };
    let mut earned = Vec::new();
    for file in recordings(&replay::folder(&settings, 0)).map_err(|why| why.to_string())? {
        let each = &mut |entry: LogEntry| earned.push(entry.payload);
        replay::audit(&world, 0, &file, &filter, each)?;
    }
    let right = LogPayload::Text("why=found\ncredits=300".to_string());
    if earned != [right] {
        return Err(format!("the pilot earned {earned:?}"));
    }
    let replayed = replay_all(&settings, &world)?;
    Ok(format!(
        "one friend found the wreck and landed on the moon after {landed:.1} s, while the other one was on the planet. Both were there after a new start. {replayed}"
    ))
}

/// Lets `friend` stay in the game while `plays` runs.
fn beside<T>(
    friend: &mut GamePlayer,
    clock: &Clock,
    plays: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    let is_over = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let stays = scope.spawn(|| {
            let over = |_: &GamePlayer| is_over.load(Ordering::Relaxed);
            friend.until(("the friend stays", 600), clock, |_, _| (), over)
        });
        let played = plays();
        is_over.store(true, Ordering::Relaxed);
        stays.join().map_err(|_| "the friend panicked")??;
        played
    })
}

/// Flies from the planet Wick to the Silent Freighter and lands on the moon Tallow. The answer is
/// how many seconds it took.
fn finds_a_wreck(pilot: &mut GamePlayer, clock: &Clock) -> Result<f64, String> {
    let begun = Instant::now();
    let flies = |goal: Goal| move |own: &mut GamePlayer, now| own.travels(now, goal);
    pilot.until(("in a ship", 30), clock, GamePlayer::boards, |own| {
        own.ship().is_some()
    })?;
    pilot.until(("in space", 40), clock, flies(Goal::Launch), |own| {
        own.character().is_some() && !own.is_in_port()
    })?;
    let wreck = InternId::of("wayfarers:poi/silent_freighter");
    pilot.until(
        ("on the way", 20),
        clock,
        flies(Goal::Cruise(Some(wreck))),
        |own| own.is_going(),
    )?;
    pilot.until(
        ("at the wreck", 180),
        clock,
        |_, _| (),
        |own| own.ship().is_some() && !own.is_going(),
    )?;
    let moon = "wayfarers:body/tallow";
    let (body, site) = (InternId::of(moon), server_port::site(moon));
    let lands = |own: &mut GamePlayer, now| own.lands(now, body, site);
    pilot.until(("on the moon", 180), clock, lands, |own| {
        own.is_in_port() && own.ship().is_some()
    })?;
    Ok(begun.elapsed().as_secs_f64())
}

/// Each of these lists stops the server before it starts, and the answer names the mod and what is
/// wrong with it. The result is how many there are.
fn wrong_mods_are_named(folder: &Path) -> Result<usize, String> {
    let code = |more: &str| {
        format!(
            "[capabilities]\nwasm = true\n[wasm]\nmodule = \"system.wasm\"\n{more}\n[wasm.hooks]\nkjk_system_tick = 0\n[wasm.system]\ncadence = \"hz1\"\n"
        )
    };
    let several = "[streaming]\nmulti_cell = true\n";
    manifest(folder, "plain", "k1", "")?;
    manifest(folder, "of-two", "tsl", "")?;
    manifest(folder, "one-area", "k1", &code(""))?;
    let rows = code("rows = [\"feat.FEAT_JETPACK\"]") + several;
    manifest(folder, "has-rows", "k1", &rows)?;
    manifest(folder, "no-module", "k1", &(code("") + several))?;
    write(&folder.join("broken/mod.toml"), "[mod\n")?;
    let layer = |name: &str, kind: &str, rest: &str| {
        format!("\n[[layers]]\nname = {name:?}\nkind = {kind:?}\npath = {name:?}\n{rest}")
    };
    let profile = |name: &str, layers: String| {
        let text = format!("schema_version = 1\nname = {name:?}\ngame = \"k1\"\n{layers}");
        write(&folder.join(name), text)
    };
    profile("patch.toml", layer("a patch", "tsl_patch", ""))?;
    profile("gone.toml", layer("gone", "mod_folder", ""))?;
    let off = [
        layer("gone", "mod_folder", "enabled = false\n"),
        layer("plain", "mod_folder", ""),
    ];
    profile("right.toml", off.concat())?;

    let cases = [
        (r#"mods = ["gone"]"#, &["gone"][..]),
        (r#"mods = ["broken"]"#, &["broken"]),
        (r#"mods = ["plain", "of-two"]"#, &["of-two"]),
        (r#"mods = ["one-area"]"#, &["one-area", "multi_cell"]),
        (r#"mods = ["has-rows"]"#, &["has-rows", "`kotor1`"]),
        (r#"mods = ["no-module"]"#, &["no-module", "system.wasm"]),
        (r#"profile = "none.toml""#, &["none.toml"]),
        (r#"profile = "patch.toml""#, &["a patch", "TSLPatcher"]),
        (r#"profile = "gone.toml""#, &["gone", "it is not there"]),
        (
            "mods = [\"plain\"]\nprofile = \"right.toml\"",
            &["`profile`", "`mods`"],
        ),
        (
            "mods = [\"plain\"]\nrecords = [\"fast.rec.toml\"]",
            &["`records`"],
        ),
    ];
    for (line, names) in &cases {
        let made = settings_with(folder, line).and_then(|settings| Ports::new(&settings));
        let why = match made {
            Ok(_) => return Err(format!("a server started with {line}")),
            Err(why) => why,
        };
        if let Some(name) = names.iter().find(|name| !why.contains(**name)) {
            return Err(format!("{why:?} does not name {name} for {line}"));
        }
    }
    // A layer that is turned off does not count.
    Ports::new(&settings_with(folder, r#"profile = "right.toml""#)?)?;
    Ok(cases.len())
}
