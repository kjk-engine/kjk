//! Checks of what the mods of a profile hear and tell each other, in a running world without an
//! installed game: events with filters and limits, services, values in the save, and costs.
//!
//! The mods are folders that the checks write, and the samples Bounty Board and Bounty Prices.
//! The two WASM modules are built before (`Modules`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use mod_abi::view::{ViewEntity, ViewFrameInfo, ViewScreenPoint, screen_flags};
use mod_abi::view_vehicle::CraftCamera;
use mod_abi::wasm::{RPC_ERR_CYCLE, RPC_ERR_DEPTH_LIMIT, RPC_ERR_UNKNOWN_SERVICE};
use sim::events::ModCost;
use sim::hooks::ModHooks;
use sim::probe::{Checks, check};
use sim::{Command, Level, Seat, SimWorld, SnapshotHash, StepReason, TickInput, WorldConfig};
use sim_core::cold_cx::{DeferredModEvent, KvSync, KvValue};
use sim_core::events::{ENGINE, ENGINE_PRIORITY, MOST_FUEL_OF_EVENTS, MOST_WAITING_EVENTS, facts};
use sim_core::{CellId, SimId};

use crate::mod_hooks::{self, ProfileMods};
use crate::view_vehicles::Shown;

const TICK_MS: u32 = 8;
pub const SAMPLES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../samples/mods");

/// The built modules that the checks need.
pub struct Modules {
    /// The module of the sample Bounty Prices.
    pub prices: PathBuf,
    /// The module of the sample Faction Ledger.
    pub guilds: PathBuf,
    /// The test guest `relay` (`crates/wasm_host/guests/relay`).
    pub relay: PathBuf,
    /// The test guest `broker` (`crates/wasm_host/guests/broker`).
    pub broker: PathBuf,
    /// The test guest `arbiter` (`crates/wasm_host/guests/arbiter`).
    pub arbiter: PathBuf,
    /// The test guest `warden` (`crates/wasm_host/guests/warden`).
    pub warden: PathBuf,
    /// The test guest `usher` (`crates/wasm_host/guests/usher`).
    pub usher: PathBuf,
    /// The test guest `throng` (`crates/wasm_host/guests/throng`).
    pub throng: PathBuf,
    /// The test guest `painter` (`crates/wasm_host/guests/painter`).
    pub painter: PathBuf,
    /// The module of the sample Dynamic Economy.
    pub economy: PathBuf,
}

/// A folder for the mods of the checks. It is deleted at the end.
pub struct Scratch(PathBuf);

impl Scratch {
    pub fn new(name: &str) -> Result<Self, String> {
        let folder = std::env::temp_dir().join(format!("kjk-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).map_err(|why| why.to_string())?;
        Ok(Self(folder))
    }

    /// Writes a mod with this manifest and these files, and gives its folder.
    pub fn with(
        &self,
        id: &str,
        manifest: &str,
        files: &[(&str, &[u8])],
    ) -> Result<PathBuf, String> {
        let folder = self.0.join(id);
        let text = format!(
            "[mod]\nid = \"{id}\"\nname = \"{id}\"\nversion = \"1.0.0\"\ngame = \"tsl\"\nengine_api = \"0.2\"\n{manifest}\n[streaming]\nmulti_cell = true\n"
        );
        for (name, bytes) in [("mod.toml", text.as_bytes())].iter().chain(files) {
            let file = folder.join(name);
            let parent = file.parent().ok_or("a file has no folder")?;
            std::fs::create_dir_all(parent).map_err(|why| why.to_string())?;
            std::fs::write(&file, bytes).map_err(|why| why.to_string())?;
        }
        Ok(folder)
    }

    pub fn folder(&self) -> &Path {
        &self.0
    }

    /// A mod whose only file is a script.
    pub(crate) fn script(&self, id: &str, manifest: &str, script: &str) -> Result<PathBuf, String> {
        let has_components = manifest.contains("[components.");
        // The mods of a profile share 4,096 bytes for what every player's game knows, and one
        // check has 40 mods.
        let manifest = format!(
            "tier = 2\n[capabilities]\nkv = true\nscripts = true\ncomponents = {has_components}\n[kv]\nmax_bytes = 4096\nmax_keys = 64\nall_peers_max_bytes = 100\n{manifest}"
        );
        self.with(id, &manifest, &[("main.rhai", script.as_bytes())])
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The drawing module of a mod, which runs as in the game.
pub struct Screen {
    guest: wasm_host::ViewGuest,
    /// The keys that the module has written, each with its value as a text.
    pub keys: BTreeMap<String, String>,
    /// Where the module put the camera in the last frame.
    pub camera: Option<CraftCamera>,
    /// What the last frame cost.
    pub fuel: u64,
    screens: Vec<wasm_host::ViewScreenCommand>,
}

impl Screen {
    /// The module that `[view_wasm]` names in the manifest of the mod in `root`.
    pub fn of(root: &Path) -> Result<Screen, String> {
        let manifest: record::ModManifest = record::ModSource::open(root)?.manifest()?;
        let section = (manifest.view_wasm.as_ref()).ok_or("the mod has no `[view_wasm]`")?;
        let bytes = record::read_view_wasm_module(&manifest.id, root, section)?;
        let requires = &manifest.requires_interfaces;
        let validated = mod_hooks::validated_view(&manifest.id, &bytes, requires)?;
        let compiled = wasm_host::CompiledView::compile(mod_hooks::shared_host()?, &validated)
            .map_err(|fault| fault.to_string())?;
        let config = wasm_host::ViewGuestConfig {
            mod_id: manifest.id.clone(),
            components: section.components.clone(),
            ..Default::default()
        };
        let guest =
            wasm_host::ViewGuest::new(compiled, config).map_err(|fault| fault.to_string())?;
        Ok(Screen {
            guest,
            keys: BTreeMap::new(),
            camera: None,
            fuel: 0,
            screens: Vec::new(),
        })
    }

    /// Draws a frame. A place in the area is drawn at its first two numbers, and everything is in
    /// front of the camera.
    pub fn draw(&mut self, snapshot: &sim::Snapshot, shown: Shown) -> Result<(), String> {
        let mut input = frame_of(snapshot);
        shown.add_rows(&mut input.components, snapshot);
        input.vehicles = Some(Arc::new(shown));
        self.read(input)
    }

    /// Draws a frame with these characters. The player's character is `own`.
    pub fn draw_characters(
        &mut self,
        snapshot: &sim::Snapshot,
        own: SimId,
        characters: Vec<ViewEntity>,
    ) -> Result<(), String> {
        let mut input = frame_of(snapshot);
        input.info.own_entity = own.0;
        input.info.entity_count = characters.len() as u32;
        input.entities = characters;
        self.read(input)
    }

    /// Draws a frame while the player sees these screens of mods, and gives what the module does
    /// with those of its own mod.
    pub fn draw_screens(
        &mut self,
        snapshot: &sim::Snapshot,
        screens: wasm_host::ViewScreens,
    ) -> Result<Vec<wasm_host::ViewScreenCommand>, String> {
        let mut input = frame_of(snapshot);
        input.screens = Some(Arc::new(screens));
        self.read(input)?;
        Ok(std::mem::take(&mut self.screens))
    }

    fn read(&mut self, input: wasm_host::ViewFrameInput) -> Result<(), String> {
        let output = match self.guest.step(Arc::new(input)) {
            wasm_host::ViewStepResult::Ok(output) => output,
            wasm_host::ViewStepResult::Fault(fault) => return Err(fault.to_string()),
            wasm_host::ViewStepResult::Disabled => return Err("the module is turned off".into()),
        };
        for key in &output.bus_removals {
            self.keys.remove(key);
        }
        let texts = (output.bus_writes.into_iter()).map(|(key, value)| (key, as_text(value)));
        self.keys.extend(texts);
        (self.camera, self.fuel) = (output.craft_camera, output.fuel_used);
        self.screens = output.screens;
        Ok(())
    }

    /// What the module wrote to `key` the last time.
    pub fn key(&self, key: &str) -> &str {
        self.keys.get(key).map_or("", String::as_str)
    }
}

/// A frame of `snapshot` without anybody in it.
fn frame_of(snapshot: &sim::Snapshot) -> wasm_host::ViewFrameInput {
    wasm_host::ViewFrameInput {
        sim_tick: snapshot.tick,
        info: ViewFrameInfo {
            view_ms: snapshot.time_ms,
            dt_secs: 1.0 / 60.0,
            ..Default::default()
        },
        projector: Some(Arc::new(|at: [f32; 3]| {
            Some(ViewScreenPoint {
                x: at[0],
                y: at[1],
                depth: 1.0,
                flags: screen_flags::IN_FRONT,
                ..Default::default()
            })
        })),
        ..Default::default()
    }
}

fn as_text(value: wasm_host::ViewBusValue) -> String {
    use wasm_host::ViewBusValue as Value;
    match value {
        Value::Bool(is) => is.to_string(),
        Value::Int(number) => number.to_string(),
        Value::Float(number) => number.to_string(),
        Value::Ratio(part, whole) => format!("{part}/{whole}"),
        Value::Text(text) => text,
        Value::Color(color) => format!("{color:?}"),
        Value::Icon(icon) => icon.unwrap_or_else(String::new),
        Value::Vec2 { x, y, visible } if visible => format!("{x:.0},{y:.0}"),
        Value::Vec2 { .. } => "hidden".into(),
    }
}

/// What a profile with the mods in `roots` puts into a world, as the game does it.
pub(crate) fn opened(roots: &[PathBuf]) -> Result<ProfileMods, String> {
    mod_hooks::opened(roots, &rules::RuleBook::defaults())
}

/// A world with one player and the mods.
struct Run {
    level: Level,
    world: SimWorld,
    tick: u64,
    player: SimId,
    last: sim::Snapshot,
}

impl Run {
    fn new(roots: &[PathBuf]) -> Result<Self, String> {
        let mods: Arc<dyn ModHooks> = Arc::new(opened(roots)?);
        let library = sim::probe::library_of([], sim::inventory::Catalog::default());
        let level = sim::determinism::proving_ground()
            .with_scripts(library)
            .with_stage_plugins(Vec::new())
            .with_mods(Some(mods));
        let mut world =
            SimWorld::new(WorldConfig::one_seat(), level.clone()).map_err(|why| why.to_string())?;
        let mut run = Self {
            last: world.snapshot(),
            level,
            world,
            tick: 0,
            player: SimId(0),
        };
        run.step();
        let is_player = |entity: &&sim::EntityState| entity.kind == sim::Kind::Avatar(Seat(0));
        run.player = (run.last.entities.iter().find(is_player))
            .ok_or("there is no player")?
            .id;
        Ok(run)
    }

    fn step(&mut self) {
        self.tick += 1;
        let mut input = TickInput::default();
        input.insert(Seat(0), Command::default());
        self.last = sim::step(
            &mut self.world,
            self.tick,
            &input,
            TICK_MS,
            StepReason::Authority,
        );
    }

    /// Sends an event as the mod number `from` does (`ENGINE` for the engine), and goes on for
    /// one tick.
    fn tell(&mut self, from: u32, topic: &str, payload: &[u8], actors: [Option<SimId>; 2]) {
        self.queue(from, topic, payload, actors);
        self.step();
    }

    fn queue(&mut self, from: u32, topic: &str, payload: &[u8], actors: [Option<SimId>; 2]) {
        let tick = self.tick;
        let events = self.world.deferred_mod_events_mut();
        let sequence = events.len() as u32;
        events.push(DeferredModEvent {
            emitter_mod_index: from,
            emitter_priority: if from == ENGINE { ENGINE_PRIORITY } else { 0 },
            sequence,
            tick,
            cell: CellId::ROOT,
            actors,
            topic: topic.to_string(),
            payload: payload.to_vec(),
        });
    }

    fn value(&self, of: &str, key: &str) -> Option<&KvValue> {
        self.world.mod_kv().get(of, KvSync::AuthorityOnly, key)
    }

    fn int(&self, of: &str, key: &str) -> i64 {
        match self.value(of, key) {
            Some(KvValue::Int(value)) => *value,
            _ => 0,
        }
    }

    fn costs_of(&self, id: &str) -> Result<ModCost, String> {
        let costs = self.world.mod_costs();
        (costs.into_iter().find(|cost| cost.mod_id == id)).ok_or(format!("{id} is not counted"))
    }

    fn hash(&self) -> SnapshotHash {
        self.last.hash()
    }

    /// The game as a save has it, written and read again.
    fn saved(&self) -> Result<sim::Save, String> {
        let save = sim::Save {
            hz: sim::TICK_HZ,
            level: self.world.level().id(),
            snapshot: self.last.clone(),
            script: self.world.script_state().clone(),
            stances: self.world.stance_ids(),
            power_labels: self.world.power_labels(),
            feat_labels: self.world.feat_labels(),
            mods: self.world.saved_mods(),
        };
        sim::Save::decode(&save.encode()).map_err(|why| why.to_string())
    }

    /// The game goes on from a save of this moment.
    fn reload(&mut self) -> Result<(), String> {
        let save = self.saved()?;
        self.world = (save.world_as_saved(self.level.clone())).map_err(|why| why.to_string())?;
        Ok(())
    }
}

/// A script that counts what it hears.
const COUNTS: &str = r#"
fn on_event(ctx) {
    let key = "n." + ctx.topic;
    let seen = kv_get(key);
    kv_set(key, if seen == () { 1 } else { seen + 1 });
}
"#;

fn filters(scratch: &Scratch) -> Result<(bool, String), String> {
    let manifest = r#"
[components.mark]
size = 4
sync = "authority_only"
[scripts]
entry = "main.rhai"
[events.subscribe]
"test.player" = { with_player = true }
"test.marked" = { with_component = "mark" }
"test.both.*" = { with_player = true, with_component = "mark" }
"test.any" = true
"#;
    let manifest = manifest.trim_start();
    let root = scratch.script("listener", manifest, COUNTS)?;
    let mut run = Run::new(&[root])?;
    let (player, other) = (Some(run.player), Some(SimId(900)));
    let topics = [
        "test.player",
        "test.marked",
        "test.both.x",
        "test.any",
        "test.other",
    ];
    let round = |run: &mut Run| {
        for topic in topics {
            for actors in [[None, None], [other, None], [other, player]] {
                run.tell(0, topic, b"", actors);
            }
        }
        topics.map(|topic| run.int("listener", &format!("n.{topic}")))
    };
    let before = round(&mut run);
    let table = (run.world.mod_components().index_of(0, 0)).ok_or("the component has no table")?;
    let id = run.player;
    (run.world.mod_components_mut()).set(table, id, vec![1; 4]);
    let after = round(&mut run);
    let tally = run.costs_of("listener")?.events;
    Ok((
        before == [1, 0, 0, 3, 0]
            && after == [2, 1, 1, 6, 0]
            && tally.received == 10
            && tally.dropped == 0,
        format!(
            "Of 15 events the script heard {before:?} before the player had the component, and {after:?} after 15 more. It received {} and none was dropped.",
            tally.received
        ),
    ))
}

fn limits(scratch: &Scratch) -> Result<(bool, String), String> {
    let manifest = "[scripts]\nentry = \"main.rhai\"\n[events.subscribe]\n\"flood.*\" = true\n";
    let names = ["one", "two", "three", "four", "five"];
    let roots = (names.iter())
        .map(|name| scratch.script(name, manifest, COUNTS))
        .collect::<Result<Vec<_>, _>>()?;
    /// How many events each mod received at the end, how many ticks it took, and the most calls
    /// in one of them.
    #[derive(PartialEq, Debug)]
    struct Flooded {
        received: Vec<u64>,
        ticks: u32,
        most: u64,
        hash: SnapshotHash,
    }
    let flood = |roots: &[PathBuf], sent: u32, reloads: bool| -> Result<Flooded, String> {
        let mut run = Run::new(roots)?;
        for _ in 0..sent {
            run.queue(ENGINE, "flood.water", b"", [None, None]);
        }
        let counts = |run: &Run| -> Vec<u64> {
            let costs = run.world.mod_costs();
            costs.iter().map(|cost| cost.events.received).collect()
        };
        let mut before = 0;
        let mut flooded = Flooded {
            received: Vec::new(),
            ticks: 0,
            most: 0,
            hash: run.hash(),
        };
        for nth in 0..1_000 {
            run.step();
            let now: u64 = counts(&run).iter().sum();
            match now == before {
                // The first tick can only bring the events into the queue.
                true if nth == 0 => continue,
                true => break,
                false => {}
            }
            flooded.ticks += 1;
            flooded.most = flooded.most.max(now - before);
            before = now;
            if reloads && nth == 3 {
                // A loaded game counts from the beginning again.
                run.reload()?;
                before = 0;
            }
        }
        flooded.received = counts(&run);
        flooded.hash = run.hash();
        Ok(flooded)
    };
    let (few, many) = (300, MOST_WAITING_EVENTS as u32 + 300);
    let alone = flood(&roots[..1], few, false)?;
    let all = flood(&roots, few, false)?;
    let again = flood(&roots, few, false)?;
    let loaded = flood(&roots, few, true)?;
    let flooded = flood(&roots[..1], many, false)?;
    // A call counts at least `CALL_COST`, so this many are begun before the fuel is used up.
    let begun = MOST_FUEL_OF_EVENTS.div_ceil(script_host::limits::CALL_COST);
    let most_received = MOST_WAITING_EVENTS as u64 + begun;
    Ok((
        alone.received == [u64::from(few)]
            && alone.ticks > 1
            && alone.most <= begun
            && all.received == [u64::from(few); 5]
            && all.most <= begun
            && all == again
            && all.hash == loaded.hash
            && flooded.received[0] < u64::from(many)
            && (MOST_WAITING_EVENTS as u64..=most_received).contains(&flooded.received[0]),
        format!(
            "Of {few} events in one tick one mod got {:?} in {} ticks, at most {} in a tick. Five mods got {:?} in {} ticks, at most {} in a tick. A second run gave the same, and one with a loaded game ended with the same hash: {}. Of {many} events one mod got {:?}, because {MOST_WAITING_EVENTS} can wait.",
            alone.received,
            alone.ticks,
            alone.most,
            all.received,
            all.ticks,
            all.most,
            all.hash == loaded.hash,
            flooded.received
        ),
    ))
}

/// One event that more mods hear than there is fuel for in a tick. The others hear it in the next
/// ticks, before every event that came later, and nobody hears it twice.
fn half_heard(scratch: &Scratch) -> Result<(bool, String), String> {
    const LISTENS: &str = r#"
fn on_event(ctx) {
    let all = kv_get("all");
    kv_set("all", (if all == () { "" } else { all }) + ctx.data["nth"]);
}
"#;
    let manifest = "[scripts]\nentry = \"main.rhai\"\n[events.subscribe]\n\"call.*\" = true\n";
    let names: Vec<String> = (0..40).map(|nth| format!("mod-{nth:02}")).collect();
    let roots = (names.iter())
        .map(|name| scratch.script(name, manifest, LISTENS))
        .collect::<Result<Vec<_>, _>>()?;
    let told = |run: &mut Run, nth: &str| {
        run.queue(ENGINE, "call.all", &facts(&[("nth", nth)]), [None, None]);
    };
    let heard = |run: &Run| -> Vec<String> {
        let text = |name: &String| match run.value(name, "all") {
            Some(KvValue::Str(text)) => text.clone(),
            _ => String::new(),
        };
        names.iter().map(text).collect()
    };
    let listen = |reloads: bool| -> Result<_, String> {
        let mut run = Run::new(&roots)?;
        told(&mut run, "a");
        let mut course = Vec::new();
        for nth in 0..20 {
            // More events come while the first one is on its way.
            match nth {
                1 => told(&mut run, "b"),
                2 => told(&mut run, "c"),
                _ => {}
            }
            run.step();
            course.push(heard(&run).iter().map(String::len).sum::<usize>());
            if reloads && nth % 2 == 0 {
                run.reload()?;
            }
        }
        Ok((course, heard(&run), run.hash(), run.last.authority_hash()))
    };
    let once = listen(false)?;
    let again = listen(false)?;
    let loaded = listen(true)?;
    let (course, all, ..) = &once;
    let is_split = course[0] > 0 && course[0] < names.len();
    Ok((
        is_split && all.iter().all(|text| text == "abc") && once == again && once == loaded,
        format!(
            "Of 40 mods that hear three events, these many calls were done after each tick: {course:?}. All heard them once and in their order: {}. A second run was the same: {}, and so was one that was loaded in every second tick: {}",
            all.iter().all(|text| text == "abc"),
            once == again,
            once == loaded
        ),
    ))
}

/// The teller has two values. The relay reads the one that is exported.
fn teller(scratch: &Scratch) -> Result<PathBuf, String> {
    let manifest = "exported_prefixes = [\"open.\"]\n[scripts]\nentry = \"main.rhai\"\n";
    scratch.script(
        "teller",
        manifest,
        "fn on_module_enter(ctx) { kv_set(\"open.value\", 7); kv_set(\"own\", 8); }\nfn on_event(ctx) { kv_set(\"heard\", ctx.topic); }",
    )
}

fn relays(scratch: &Scratch, module: &Path, count: usize) -> Result<Vec<PathBuf>, String> {
    let bytes = std::fs::read(module).map_err(|why| format!("{}: {why}", module.display()))?;
    (0..count)
        .map(|nth| {
            let letter = char::from(b'a' + nth as u8);
            // Only the first one hears the events.
            let (topics, hook) = match nth {
                0 => ("[events.subscribe]\n\"test.*\" = true\n", "kjk_on_event = 0\n"),
                _ => ("", ""),
            };
            let manifest = format!(
                "tier = 1\n[[provides]]\ninterface = \"probe.{letter}@1\"\n[requires]\ninterfaces = [\"kjk.store@1\", \"kjk.interop@1\"]\n[capabilities]\nwasm = true\nkv = true\ncomponents = true\n[kv]\nmax_bytes = 2048\nmax_keys = 16\nall_peers_max_bytes = 256\n[components.mark]\nsize = 4\nsync = \"authority_only\"\n{topics}[wasm]\nmodule = \"relay.wasm\"\n[wasm.hooks]\nkjk_service_call = 0\n{hook}"
            );
            scratch.with(&format!("relay-{letter}"), &manifest, &[("relay.wasm", &bytes)])
        })
        .collect()
}

fn functions(scratch: &Scratch, modules: &Modules) -> Result<(bool, String), String> {
    let mut roots = relays(scratch, &modules.relay, 1)?;
    roots.push(teller(scratch)?);
    let mut run = Run::new(&roots)?;
    let player = run.player;
    run.tell(ENGINE, "test.all", b"", [Some(player), None]);
    let good = run.int("relay-a", "good");
    let table = (run.world.mod_components().index_of(0, 0)).ok_or("the component has no table")?;
    let row = run
        .world
        .mod_components()
        .get(table, player)
        .map(<[u8]>::to_vec);
    let heard = run.value("teller", "heard").cloned();
    let fault = run.costs_of("relay-a")?.events.last_fault;
    Ok((
        good == 18
            && row == Some(vec![9, 0, 0, 0])
            && heard == Some(KvValue::Str("relay.done".into())),
        format!(
            "{good} of 18 uses of the functions gave what they should. The component of the player is {row:?}. The other mod heard {heard:?}. The last fault is {fault:?}."
        ),
    ))
}

/// A script that keeps bytes that are no text in a value, in a table, in an event and in a
/// question to a service.
const PACKER: &str = r#"
fn packed() {
    let data = binary();
    data.push(255);
    data.push_u16(65535);
    data.push_i32(-2);
    data.push_i64(-3);
    data.push_f32(0.5);
    data.append("end");
    data
}

fn refused(name) {
    try { Fn(name).call(); } catch { return 1; }
    0
}

fn too_long() { binary(4097) }
fn no_byte() { let data = binary(1); data[0] = 256; }
fn no_place() { binary(2).read_u32(0) }
fn long_event() { emit_event("packer.long", binary(513)); }

fn on_event(ctx) {
    if ctx.topic == "packer.sent" {
        kv_set("heard", ctx.binary);
        kv_set("is_same", ctx.binary == packed());
        kv_set("actors", `${ctx.actors[0]} ${ctx.actors[1]}`);
        kv_set("back", entity_of(permanent_id(ctx.actors[0])) == ctx.actors[0]);
        return;
    }
    let data = packed();
    kv_set("raw", data);
    let raw = kv_get("raw");
    kv_set("read", `${raw.len} ${raw[0]} ${raw.read_u16(1)} ${raw.read_i32(3)} ${raw.read_i64(7)} ${raw.read_f32(15)} ${raw.slice(19, 3).to_text()}`);
    table_set("rows", "one", data);
    kv_set("row", table_get_binary("rows", "one") == data);
    kv_set("scan", table_scan_binary("rows", "", 5)[0].value == data);
    let answer = service_call("probe.a@1", "pass_on", binary("probe.b@1"));
    kv_set("answer", answer);
    let answer = service_call("probe.a@1", "pass_on", "probe.b@1");
    kv_set("text", answer);
    kv_set("refused", refused("too_long") + refused("no_byte") + refused("no_place") + refused("long_event"));
    emit_event("packer.sent", data, ctx.actors[0], ());
}
"#;

fn binaries(scratch: &Scratch, modules: &Modules) -> Result<(bool, String), String> {
    let mut roots = relays(scratch, &modules.relay, 2)?;
    let manifest = "[requires]\ninterfaces = [\"kjk.interop@1\", \"kjk.store@1\"]\n[tables.rows]\nkey = \"str32\"\nvalue = \"var:64\"\nmax_rows = 4\n[scripts]\nentry = \"main.rhai\"\ntopics = [\"probe.*\", \"packer.*\"]\n";
    roots.push(scratch.script("packer", manifest, PACKER)?);
    let mut run = Run::new(&roots)?;
    let player = run.player;
    run.tell(ENGINE, "probe.pack", b"", [Some(player), None]);
    run.reload()?;
    run.step();
    let mut bytes = vec![255, 255, 255];
    bytes.extend((-2_i32).to_le_bytes());
    bytes.extend((-3_i64).to_le_bytes());
    bytes.extend(0.5_f32.to_le_bytes());
    bytes.extend(b"end");
    let bytes = KvValue::Bytes(bytes);
    let text = |text: &str| KvValue::Str(text.to_string());
    let wanted = [
        ("raw", bytes.clone()),
        ("read", text("22 255 65535 -2 -3 0.5 end")),
        ("row", KvValue::Bool(true)),
        ("scan", KvValue::Bool(true)),
        ("answer", KvValue::Bytes(b">end".to_vec())),
        ("text", text(">end")),
        ("refused", KvValue::Int(4)),
        ("heard", bytes),
        ("is_same", KvValue::Bool(true)),
        ("actors", text(&format!("{} ", player.0))),
        ("back", KvValue::Bool(true)),
    ];
    let wrong = wanted.iter().filter_map(|(key, value)| {
        let is = run.value("packer", key);
        (is != Some(value)).then(|| format!("{key} is {is:?}"))
    });
    let wrong: Vec<String> = wrong.collect();
    let fault = run.costs_of("packer")?.events.last_fault;
    Ok((
        wrong.is_empty(),
        format!(
            "22 bytes that are no text came back from a value, a table, an event and a save. A service answered bytes to bytes and a text to a text. Wrong: {wrong:?}. The last fault is {fault:?}"
        ),
    ))
}

fn undone(scratch: &Scratch, modules: &Modules) -> Result<(bool, String), String> {
    let mut roots = relays(scratch, &modules.relay, 1)?;
    let manifest =
        "[requires]\ninterfaces = [\"kjk.interop@1\"]\n[scripts]\nentry = \"main.rhai\"\n";
    let fails = r#"
fn on_event(ctx) {
    if ctx.topic == "test.fail" {
        kv_set("lost", 1);
        emit_event("script.lost", "");
        throw "this always fails";
    }
    kv_set("heard." + ctx.topic, 1);
}
"#;
    roots.push(scratch.script("thrower", manifest, fails)?);
    let mut run = Run::new(&roots)?;
    run.tell(0, "test.fail", b"", [None, None]);
    run.tell(0, "test.spin", b"", [None, None]);
    run.tell(0, "test.last", b"", [None, None]);
    let script = run.costs_of("thrower")?;
    let module = run.costs_of("relay-a")?;
    let lost = ["relay-a", "thrower"].map(|of| run.value(of, "lost").is_some());
    let heard = ["relay.lost", "script.lost", "test.last"]
        .map(|topic| run.int("thrower", &format!("heard.{topic}")));
    Ok((
        lost == [false, false]
            && heard == [0, 0, 1]
            && script.events.faults == 1
            && module.events.faults == 2
            && module.cost.faults == 2,
        format!(
            "The script failed {} time ({}). The module failed {} times ({}). Nothing that they did stayed, and both heard the next event.",
            script.events.faults,
            script.events.last_fault.unwrap_or_else(String::new),
            module.events.faults,
            module.events.last_fault.unwrap_or_else(String::new),
        ),
    ))
}

/// Every function of a script sees the constants at its top, unless something else in the function
/// has the same name.
fn constants(scratch: &Scratch) -> Result<(bool, String), String> {
    let manifest = "[scripts]\nentry = \"main.rhai\"\n";
    let script = r#"
const REWARD = 40;
const NAMES = #{ first: "one", list: [1, 2, 3] };
const nth = 100;

fn deep(step) { if step == 0 { REWARD } else { deep(step - 1) } }
fn own(REWARD) { REWARD + 1 }
fn sum() { let all = 0; for nth in 0..4 { all += nth; } all }
fn caught() { try { throw "x"; } catch (nth) { return nth; } }
fn reads() { NAMES.first + NAMES.list.len() }
fn changes() { try { REWARD = 1; } catch { return "refused"; } "changed" }

fn on_event(ctx) {
    kv_set("said", `${deep(3)} ${own(1)} ${sum()} ${caught()} ${reads()} ${changes()} ${REWARD}`);
}
"#;
    let root = scratch.script("namer", manifest, script)?;
    let mut run = Run::new(&[root])?;
    run.tell(0, "test.any", b"", [None, None]);
    let said = run.value("namer", "said").cloned();
    let fault = run.costs_of("namer")?.events.last_fault;
    Ok((
        said == Some(KvValue::Str("40 2 6 x one3 refused 40".into())),
        format!("the script said {said:?}, and the last fault is {fault:?}"),
    ))
}

/// What a script makes at its top, outside of its functions, stays in memory for as long as the
/// game runs. So the work and the bytes there have limits.
fn top(scratch: &Scratch) -> Result<(bool, String), String> {
    let manifest = "[scripts]\nentry = \"main.rhai\"\n";
    let blocks = |count: usize| {
        format!(
            "let blocks = [];\nfor n in 0..{count} {{ blocks.push(binary(4096)); }}\nfn on_event(ctx) {{ kv_set(\"said\", blocks.len()); }}\n"
        )
    };
    let copies = |count: usize| {
        let copies: String = (0..count).map(|n| format!("let c{n} = all;\n")).collect();
        format!(
            "let all = [];\nfor n in 0..512 {{ all.push(n); }}\n{copies}fn on_event(ctx) {{ kv_set(\"said\", c1.len()); }}\n"
        )
    };
    let mut said = Vec::new();
    for (name, script) in [("blocks", blocks(100)), ("copies", copies(400))] {
        let mut run = Run::new(&[scratch.script(name, manifest, &script)?])?;
        run.tell(0, "test.any", b"", [None, None]);
        said.push(run.int(name, "said"));
    }
    let work = refusal(&[scratch.script("many-blocks", manifest, &blocks(200))?])?;
    let bytes = refusal(&[scratch.script("many-copies", manifest, &copies(600))?])?;
    Ok((
        said == [100, 512]
            && work.contains("50000 operations outside of its functions")
            && bytes.contains("more than 4194304 bytes together"),
        format!(
            "100 values of 4,096 bytes and 400 copies of a list stay, and the scripts read {said:?}. 200 such values: {work} | 600 copies: {bytes}"
        ),
    ))
}

/// `kjk mod test` plays a mod twice. A mod that remembers something outside of the game's state is
/// not equal the second time, neither in a new world nor after the game went back.
fn repeated(scratch: &Scratch) -> Result<(bool, String), String> {
    use crate::mod_trials::{Compared, played_again, played_twice};
    let honest = r#"
fn on_event(ctx) {
    let heard = kv_get("heard");
    kv_set("heard", if heard == () { 1 } else { heard + 1 });
    kv_set("random", rng_u32());
}
"#;
    let forgetful = r#"
let heard = 0;
fn on_event(ctx) {
    heard += 1;
    kv_set("heard", heard);
}
"#;
    let of_journal = r#"
let heard = 0;
fn on_event(ctx) {
    heard += 1;
    set_journal_stage("tale", heard);
}
"#;
    let manifest = "[requires]\ninterfaces = [\"kjk.world@1\"]\n[scripts]\nentry = \"main.rhai\"\n[events.subscribe]\n\"test.*\" = {}\n";
    let book = Arc::new(rules::RuleBook::defaults());
    let played = |id: &str, script: &str| -> Result<[Compared; 2], String> {
        let mods = Arc::new(opened(&[scratch.script(id, manifest, script)?])?);
        Ok([played_twice(&mods, &book)?, played_again(&mods, &book)?])
    };
    let honest = played("honest", honest)?;
    let forgetful = played("forgetful", forgetful)?;
    // The journal is only in the state of the campaign, which no snapshot has.
    let of_journal = played("of-journal", of_journal)?;
    let is_called = |of: &Compared| of.calls > 10 && of.faults == 0;
    Ok((
        honest.iter().all(|of| of.differs_at.is_none())
            && (forgetful.iter().chain(&of_journal)).all(|of| of.differs_at.is_some())
            && (honest.iter().chain(&forgetful).chain(&of_journal)).all(is_called),
        format!(
            "A script that keeps its numbers in values: {honest:?}. One that keeps a number in a variable: {forgetful:?}. One that does the same for a quest: {of_journal:?}"
        ),
    ))
}

fn services(scratch: &Scratch, modules: &Modules) -> Result<(bool, String), String> {
    let mut run = Run::new(&relays(scratch, &modules.relay, 5)?)?;
    let mut ask = |topic: &str, list: &str| {
        run.tell(ENGINE, topic, list.as_bytes(), [None, None]);
        match run.value("relay-a", "answer") {
            Some(KvValue::Bytes(answer)) => String::from_utf8_lossy(answer).into_owned(),
            Some(KvValue::Int(error)) => error.to_string(),
            _ => "nothing".to_string(),
        }
    };
    let chain = ask("test.chain", "probe.b@1 probe.c@1 probe.d@1");
    let own = ask("test.chain", "probe.a@1");
    let back = ask("test.chain", "probe.b@1 probe.a@1");
    let unknown = ask("test.chain", "probe.none@1");
    let write = ask("test.write", "");
    Ok((
        chain == ">>>end"
            && own == RPC_ERR_CYCLE.to_string()
            && unknown == RPC_ERR_UNKNOWN_SERVICE.to_string()
            && write.starts_with('-'),
        format!(
            "A chain of three services answers {chain:?}. A mod that asks itself gets {own}, one that is asked back gets {back} ({RPC_ERR_CYCLE} is a loop, {RPC_ERR_DEPTH_LIMIT} is too deep), and an unknown service gives {unknown}. A service that writes gets {write}."
        ),
    ))
}

/// The two samples in one profile.
fn samples(scratch: &Scratch, modules: &Modules) -> Result<Vec<PathBuf>, String> {
    let read =
        |path: PathBuf| std::fs::read(&path).map_err(|why| format!("{}: {why}", path.display()));
    let copy = |id: &str, files: &[(&str, Vec<u8>)]| -> Result<PathBuf, String> {
        let folder = scratch.0.join(id);
        let own = Path::new(SAMPLES).join(id);
        let manifest = [("mod.toml", read(own.join("mod.toml"))?)];
        for (name, bytes) in manifest.iter().chain(files) {
            let file = folder.join(name);
            std::fs::create_dir_all(file.parent().ok_or("no folder")?)
                .map_err(|why| why.to_string())?;
            std::fs::write(file, bytes).map_err(|why| why.to_string())?;
        }
        Ok(folder)
    };
    let script = "scripts/bounty_board.rhai";
    let board = read(Path::new(SAMPLES).join("bounty-board").join(script))?;
    Ok(vec![
        copy("bounty-board", &[(script, board)])?,
        copy(
            "bounty-prices",
            &[("bounty_prices.wasm", read(modules.prices.clone())?)],
        )?,
    ])
}

fn kill(run: &mut Run, nth: u32) {
    let payload = facts(&[("tag", "bounty_target_taris")]);
    let actors = [Some(SimId(900 + nth)), Some(run.player)];
    run.tell(ENGINE, "character.died", &payload, actors);
}

/// The fuel that the limits for all mods together count, with the calls themselves.
fn counted_fuel(of: &ModCost, is_script: bool) -> u64 {
    let calls = of.cost.calls.max(1);
    if is_script {
        use script_host::limits::{CALL_COST, OP_COST, TIER2_OP_FUEL_WEIGHT};
        calls * CALL_COST + of.cost.fuel / TIER2_OP_FUEL_WEIGHT * OP_COST
    } else {
        calls * mod_abi::interop::FUEL_CALL + of.cost.fuel
    }
}

/// The most time that the systems of all mods may take in one tick, in milliseconds.
pub const GOAL_MS: f64 = 0.4;

/// Experiment E11. A tick in which the systems use all of their fuel for work like that of the
/// mod has to stay below [`GOAL_MS`]. The times depend on the computer, so no other check uses it.
pub fn within_goal(of: &ModCost, is_script: bool) -> Result<String, String> {
    let limit = sim_core::systems::MOST_FUEL_OF_TICK;
    let each = of.cost.nanos as f64 / counted_fuel(of, is_script) as f64;
    let full = each * limit as f64 / 1e6;
    let says = format!(
        "{}. A tick with {limit} units would take {full:.2} ms, and the goal is {GOAL_MS} ms",
        cost_of_call(of, is_script)
    );
    check(of.cost.calls > 0 && full <= GOAL_MS, says)
}

/// What a call of the mod's functions takes on average, for the person who sets the numbers of
/// fuel. The fuel is what the limits for all mods together count, with the call itself.
pub fn cost_of_call(of: &ModCost, is_script: bool) -> String {
    let calls = of.cost.calls.max(1);
    let fuel = counted_fuel(of, is_script);
    format!(
        "{}: {} calls, {} fuel and {:.1} µs for a call, {:.3} ns for a unit",
        of.mod_id,
        of.cost.calls,
        fuel / calls,
        of.cost.nanos as f64 / calls as f64 / 1e3,
        of.cost.nanos as f64 / fuel as f64
    )
}

/// What the Bounty Board and Bounty Prices use for 400 bounties.
fn samples_run(modules: &Modules) -> Result<Vec<ModCost>, String> {
    let scratch = Scratch::new("costs")?;
    let mut run = Run::new(&samples(&scratch, modules)?)?;
    for nth in 0..400 {
        kill(&mut run, nth);
    }
    Ok(run.world.mod_costs())
}

/// What a call of the Bounty Board and of Bounty Prices takes.
pub fn cost_of_samples(modules: &Modules) -> Result<String, String> {
    let lines: Vec<String> = (samples_run(modules)?.iter())
        .map(|of| cost_of_call(of, of.mod_id == "bounty-board"))
        .collect();
    Ok(lines.join("\n  "))
}

/// Experiment E11 with the samples that need no vehicle. `vehicle_probes::mods` has the others.
pub fn fuel_goal(modules: &Modules) -> Checks {
    let costs = samples_run(modules).and_then(|mut costs| {
        costs.push(crate::campaign_probes::markets_run(modules)?);
        Ok(costs)
    });
    match costs {
        Ok(costs) => (costs.iter())
            .map(|of| {
                let is_script = of.mod_id == "bounty-board";
                ("the fuel of a real mod", within_goal(of, is_script))
            })
            .collect(),
        Err(why) => vec![("the fuel of a real mod", Err(why))],
    }
}

fn bounties(scratch: &Scratch, modules: &Modules) -> Result<(bool, String), String> {
    const BOARD: &str = "bounty-board";
    let roots = samples(scratch, modules)?;
    let paid = |roots: &[PathBuf],
                reloads: bool|
     -> Result<(Vec<i64>, i64, SnapshotHash, Vec<ModCost>), String> {
        let mut run = Run::new(roots)?;
        let mut rewards = Vec::new();
        for nth in 0..12 {
            let before = run.int(BOARD, "bounty.credits");
            kill(&mut run, nth);
            rewards.push(run.int(BOARD, "bounty.credits") - before);
            if reloads && nth == 5 {
                run.reload()?;
            }
        }
        // Another area makes the price rise by one step.
        run.tell(
            ENGINE,
            "module.entered",
            &facts(&[("module", "tar_m02aa")]),
            [None, None],
        );
        let claimed = run.int("bounty-prices", "claimed");
        Ok((rewards, claimed, run.hash(), run.world.mod_costs()))
    };
    let (alone, ..) = paid(&roots[..1], false)?;
    let (rewards, claimed, hash, costs) = paid(&roots, false)?;
    let (.., same, _) = paid(&roots, false)?;
    let (as_loaded, claimed_loaded, loaded, _) = paid(&roots, true)?;
    if hash != same || hash != loaded || rewards != as_loaded {
        return Err(format!(
            "The runs end with different hashes: {hash}, {same} the second time, and {loaded} with a loaded game. That one paid {as_loaded:?} and counts {claimed_loaded} bounties."
        ));
    }
    let expected: Vec<i64> = (alone.iter().zip(0..))
        .map(|(usual, nth)| usual * (100 - 5 * i64::min(nth, 10)) / 100)
        .collect();
    let mods: Vec<String> = (costs.iter())
        .map(|of| {
            let fault = of.events.last_fault.as_deref().unwrap_or("no");
            format!(
                "{} {} calls and {} fuel and {fault} fault",
                of.mod_id, of.cost.calls, of.cost.fuel
            )
        })
        .collect();
    Ok((
        rewards == expected && claimed == 9,
        format!(
            "The board alone paid {alone:?}. With the prices of the module it paid {rewards:?}, and the module counts {claimed} bounties at the end. A second run and a run with a loaded game end with the same hash {hash}. Costs: {}.",
            mods.join(", ")
        ),
    ))
}

fn conditions(scratch: &Scratch, modules: &Modules) -> Result<(bool, String), String> {
    let mut run = Run::new(&samples(scratch, modules)?)?;
    let condition = (run.world.hooks().conditions.get("has_bounty").cloned())
        .ok_or("no mod answers has_bounty")?;
    let ask = |run: &mut Run| {
        let (index, id) = (condition.mod_index, condition.mod_id.clone());
        let speaker = run.player;
        let said = run.world.run_cold_tx(&id, index, 0, true, |cx| {
            condition.hook.holds("has_bounty", [speaker; 2], cx)
        });
        said.map(|(said, _)| said)
    };
    let before = ask(&mut run)?;
    kill(&mut run, 0);
    let after = ask(&mut run)?;
    let other = "[scripts]\nentry = \"main.rhai\"\nconditions = [\"has_bounty\"]\n";
    let answers = "fn on_dialog_cond(ctx) { true }";
    let mut both = samples(scratch, modules)?;
    both.push(scratch.script("other-board", other, answers)?);
    let refused = refusal(&both)?;
    Ok((
        !before && after && refused.contains("bounty-board") && refused.contains("other-board"),
        format!(
            "The board says {before} before the first bounty and {after} after it. Two mods with the same condition are refused: {refused}"
        ),
    ))
}

/// Why a profile with these mods is refused.
pub(crate) fn refusal(roots: &[PathBuf]) -> Result<String, String> {
    match opened(roots) {
        Ok(_) => Err("the profile was not refused".to_string()),
        Err(why) => Ok(why),
    }
}

fn capabilities(scratch: &Scratch, modules: &Modules) -> Result<(bool, String), String> {
    let manifest =
        "[requires]\ninterfaces = [\"kjk.weather@1\"]\n[scripts]\nentry = \"main.rhai\"\n";
    let unknown = refusal(&[scratch.script("rain", manifest, COUNTS)?])?;
    let bytes = std::fs::read(&modules.relay).map_err(|why| why.to_string())?;
    let manifest = "tier = 1\n[[provides]]\ninterface = \"probe.a@1\"\n[capabilities]\nwasm = true\n[wasm]\nmodule = \"relay.wasm\"\n[wasm.hooks]\nkjk_service_call = 0\n";
    let silent = refusal(&[scratch.with("silent", manifest, &[("relay.wasm", &bytes)])?])?;
    let manifest = "[[provides]]\ninterface = \"kjk.store@1\"\n[scripts]\nentry = \"main.rhai\"\n";
    let stolen = refusal(&[scratch.script("thief", manifest, COUNTS)?])?;
    Ok((
        unknown.contains("kjk.weather@1")
            && silent.contains("kjk.store@1")
            && silent.contains("kjk.interop@1")
            && stolen.contains("kjk.store@1"),
        format!(
            "A capability that does not exist: {unknown} | A module that uses one without naming it: {silent} | A mod that offers one of the engine: {stolen}"
        ),
    ))
}

fn native(scratch: &Scratch) -> Result<(bool, String), String> {
    let manifest = "[scripts]\nentry = \"main.rhai\"\n[events.subscribe]\n\"test.player\" = { with_player = true }\n";
    let mut run = Run::new(&[scratch.script("picky", manifest, COUNTS)?])?;
    let quiet = run.world.take_mod_events().len();
    run.world.keep_mod_events(true);
    // The mod itself sends them, and the engine tells the host of its own events at once
    // (`sim::events::announce`).
    for _ in 0..300 {
        run.queue(0, "flood.water", b"", [None, None]);
    }
    run.step();
    run.step();
    let kept = run.world.take_mod_events();
    let received = run.costs_of("picky")?.events.received;
    let waiting = run.world.deferred_mod_events().len();
    Ok((
        quiet == 0 && kept.len() == 300 && received == 0 && waiting == 0,
        format!(
            "The host read {} events of 300 that no mod heard. {waiting} are left.",
            kept.len()
        ),
    ))
}

/// The checks of the group "mod events".
pub fn probes(modules: &Modules) -> Checks {
    let mut checks = Checks::new();
    #[allow(clippy::type_complexity)]
    let mut run = |name: &'static str, of: &dyn Fn(&Scratch) -> Result<(bool, String), String>| {
        let result = Scratch::new("interop")
            .and_then(|scratch| of(&scratch))
            .and_then(|(is_good, said)| check(is_good, said));
        checks.push((name, result));
    };
    run("filters of events", &filters);
    run("limits of events", &limits);
    run("an event that many mods hear", &half_heard);
    run("a native host reads every event", &native);
    run("constants of a script", &constants);
    run("limits at the top of a script", &top);
    run("a mod that is played twice", &repeated);
    run("the functions of a module", &|scratch| {
        functions(scratch, modules)
    });
    run("bytes that a script keeps and sends", &|scratch| {
        binaries(scratch, modules)
    });
    run("a failed call is undone", &|scratch| {
        undone(scratch, modules)
    });
    run("services that ask services", &|scratch| {
        services(scratch, modules)
    });
    run("the Bounty Board asks for prices", &|scratch| {
        bounties(scratch, modules)
    });
    run("conditions of conversations", &|scratch| {
        conditions(scratch, modules)
    });
    run("capabilities", &|scratch| capabilities(scratch, modules));
    checks
}
