//! A mod profile's WASM mods, without Wasmtime (`docs/WASM.md`,
//! `docs/MODS.md`): the init numbers, the `[wasm]` section, the profile a
//! recording names, the rule book a replay plays by, the hooks a world takes
//! from its level's mods, the co-op groups, and the limits on a mod's ID and
//! module file. These tests need no game data, and the `ci` workflow runs
//! them. The tests that run a module are in `phase2a3_wasm_mods`.

use std::path::PathBuf;
use std::sync::Arc;

use net::handshake::Refusal;
use net::wire::{Credentials, GameFingerprint, Handshake, MAX_REFUSAL_GROUP_TEXT, MAX_TEXT};
use record::{MOST_MOD_ID_BYTES, MOST_WASM_BYTES, ModManifest, WasmSection};
use rules::RuleBook;
use sim::combat::Sheet;
use sim::hooks::{HookKey, Hooks, ModHooks};
use sim::{
    Command, Level, Recorder, Recording, Save, Seat, SimWorld, StepReason, TickInput, TickRate,
    WorldConfig, step,
};
use sim_core::hooks::wasm::{MOST_INIT_NUMBERS, init_numbers, put_init_numbers};
use sim_core::hooks::{DamageCtx, DamageMod, LastingView};
use vfs::fingerprint::{
    LENT_GROUP, MAX_WORLD_GROUPS, MORE_GROUPS, PROFILE_GROUP, WASM_GROUP, WorldData,
};

/// The init numbers a host writes at the start of a module's I/O buffer
/// read back the same, NaN included, and past `MOST_INIT_NUMBERS` the rest
/// are left out. (proposed 2026-12-05, awaiting approval)
#[test]
fn init_numbers_read_back() {
    approved_tests::init_stage_plugins();
    let many: Vec<f64> = (0..MOST_INIT_NUMBERS + 3).map(|n| n as f64 * 0.5).collect();
    let cases: [&[f64]; 4] = [&[], &[10.0, 282.0], &[f64::NAN, -0.0, f64::INFINITY], &many];
    for numbers in cases {
        let mut buffer = [0xAB; sim_core::hooks::wasm::IO_BYTES];
        put_init_numbers(&mut buffer, numbers);
        let read: Vec<u64> = init_numbers(&buffer).map(f64::to_bits).collect();
        let kept: Vec<u64> = numbers
            .iter()
            .take(MOST_INIT_NUMBERS)
            .map(|n| n.to_bits())
            .collect();
        assert_eq!(read, kept, "{} numbers", numbers.len());
    }
    assert_eq!(record::MOST_WASM_NUMBERS, MOST_INIT_NUMBERS);
}

/// A mod may name both KOTOR games, and it then loads in a profile of either
/// one as a mod of that game. A mod for one game still loads only there, and
/// Jedi Academy stays alone. (proposed 2026-12-23, awaiting approval)
#[test]
fn a_mod_for_both_games_loads_in_each() {
    use vfs::Game;
    let manifest = |game: &str| {
        ModManifest::from_toml(&format!(
            "[mod]\nid = \"hawk\"\nname = \"Hawk\"\nversion = \"0.1.0\"\ngame = {game}\nengine_api = \"0.4\"\n"
        ))
    };
    let solved = |manifest: &ModManifest, game: Game| {
        let entry = record::ModEntry { manifest: manifest.clone(), root: PathBuf::from("hawk"), profile_index: Some(0) };
        let engine = approved_tests::engine(Some(game));
        record::solve_order(&[entry], Some(game), &engine).map(|order| order.mods[0].manifest.game)
    };
    let both = manifest("[\"k1\", \"tsl\"]").expect("both games");
    assert_eq!(solved(&both, Game::Kotor1), Ok(Game::Kotor1));
    assert_eq!(solved(&both, Game::Kotor2), Ok(Game::Kotor2));
    assert!(solved(&both, Game::JediAcademy).is_err());
    for one in ["\"k1\"", "[\"k1\"]"] {
        let one = manifest(one).expect("one game");
        assert_eq!(solved(&one, Game::Kotor1), Ok(Game::Kotor1));
        assert!(solved(&one, Game::Kotor2).is_err());
    }
    for bad in ["[]", "[\"k1\", \"k1\"]", "[\"k1\", \"ja\"]", "[\"k1\", \"xbox\"]", "[\"k1\", 2]", "2"] {
        assert!(manifest(bad).is_err(), "{bad}");
    }
}

/// The start of every `mod.toml` in `WASM_SECTIONS`.
const HEAD: &str = "[mod]\nid = \"sith-bleed\"\nname = \"Sith Bleed\"\nversion = \"0.1.0\"\ngame = \"tsl\"\nengine_api = \"0.1\"\n\n";

/// A `mod.toml` after `HEAD`, and the words of its refusal (`None` for one
/// that reads).
const WASM_SECTIONS: [(&str, Option<&str>); 15] = [
    (
        "[capabilities]\nwasm = true\n[wasm]\nmodule = \"bleed.wasm\"\nrules = [\"saber_bonus\"]\nrows = [\"Spells.SITH_BLEED\"]\n[wasm.hooks]\nkjk_tick = 5\nkjk_on_damage = -1\n",
        None,
    ),
    ("[capabilities]\nwasm = true\n", Some("no `[wasm]` section")),
    (
        "[wasm]\nmodule = \"bleed.wasm\"\n[wasm.hooks]\nkjk_on_damage = 0\n",
        Some("`capabilities.wasm` is not true"),
    ),
    (
        "[capabilities]\nwasm = true\n[wasm]\nmodule = \"../bleed.wasm\"\n[wasm.hooks]\nkjk_on_damage = 0\n",
        Some("inside the mod's folder"),
    ),
    (
        "[capabilities]\nwasm = true\n[wasm]\nmodule = \"/bleed.wasm\"\n[wasm.hooks]\nkjk_on_damage = 0\n",
        Some("inside the mod's folder"),
    ),
    (
        "[capabilities]\nwasm = true\n[wasm]\nmodule = 'sub\\..\\..\\bleed.wasm'\n[wasm.hooks]\nkjk_on_damage = 0\n",
        Some("inside the mod's folder"),
    ),
    (
        "[capabilities]\nwasm = true\n[wasm]\nmodule = \"C:/bleed.wasm\"\n[wasm.hooks]\nkjk_on_damage = 0\n",
        Some("inside the mod's folder"),
    ),
    (
        "[capabilities]\nwasm = true\n[wasm]\nmodule = \"C:bleed.wasm\"\n[wasm.hooks]\nkjk_on_damage = 0\n",
        Some("inside the mod's folder"),
    ),
    (
        "[capabilities]\nwasm = true\n[wasm]\nmodule = \"bleed.dll\"\n[wasm.hooks]\nkjk_on_damage = 0\n",
        Some("must be a `.wasm` file"),
    ),
    (
        "[capabilities]\nwasm = true\n[wasm]\nmodule = \"bleed.wasm\"\n",
        Some("must be a table of hook functions"),
    ),
    (
        "[capabilities]\nwasm = true\n[wasm]\nmodule = \"bleed.wasm\"\n[wasm.hooks]\n",
        Some("lists no hook function"),
    ),
    (
        "[capabilities]\nwasm = true\n[wasm]\nmodule = \"bleed.wasm\"\n[wasm.hooks]\nkjk_on_hit = 0\n",
        Some("unknown hook function `kjk_on_hit`"),
    ),
    (
        "[capabilities]\nwasm = true\n[wasm]\nmodule = \"bleed.wasm\"\n[wasm.hooks]\nkjk_on_damage = \"first\"\n",
        Some("must be an integer priority"),
    ),
    (
        "[capabilities]\nwasm = true\n[wasm]\nmodule = \"bleed.wasm\"\nrows = [\"SITH_BLEED\"]\n[wasm.hooks]\nkjk_on_damage = 0\n",
        Some("must be a table and a label"),
    ),
    (
        "[capabilities]\nwasm = true\n[wasm]\nmodule = \"bleed.wasm\"\nfile = \"x\"\n[wasm.hooks]\nkjk_on_damage = 0\n",
        Some("unknown key `file`"),
    ),
];

/// A `mod.toml`'s `[wasm]` section reads, with its hooks in the order of
/// `record::WASM_HOOKS` and its rows' tables in lower case. Each mistake in
/// `WASM_SECTIONS` is refused with words that name it. (proposed
/// 2026-12-05, awaiting approval)
#[test]
fn wasm_sections_are_read_or_refused() {
    approved_tests::init_stage_plugins();
    for (body, refusal) in WASM_SECTIONS {
        let read = ModManifest::from_toml(&format!("{HEAD}{body}"));
        match refusal {
            None => {
                let wasm = read
                    .expect("the manifest reads")
                    .wasm
                    .expect("a `[wasm]` section");
                assert_eq!(wasm.module, "bleed.wasm");
                assert_eq!(
                    wasm.hooks,
                    [
                        ("kjk_on_damage".to_string(), -1),
                        ("kjk_tick".to_string(), 5)
                    ]
                );
                assert_eq!(wasm.rules, ["saber_bonus"]);
                assert_eq!(
                    wasm.rows,
                    [("spells".to_string(), "SITH_BLEED".to_string())]
                );
            }
            Some(words) => {
                let why = read.err().unwrap_or_else(|| panic!("{body} reads"));
                assert!(why.contains(words), "{body}: {why}");
            }
        }
    }
}

/// A mod whose module lists `kjk_on_event` and `kjk_service_call`, and nothing says what the two
/// are for.
const UNUSED_HOOKS: &str = "[capabilities]\nwasm = true\n[wasm]\nmodule = \"bleed.wasm\"\n[wasm.hooks]\nkjk_on_event = 0\nkjk_service_call = 0\n";

/// What the author of [`UNUSED_HOOKS`] is told.
const UNUSED: [&str; 2] = [
    "mod.toml lists the hook function `kjk_on_event`, but `[events.subscribe]` names no event for it",
    "mod.toml lists the hook function `kjk_service_call`, but `[[provides]]` names no interface for it",
];

/// A mod with a hook function that is never called still loads, as it did before kjk had events.
/// (proposed 2026-12-31, awaiting approval)
#[test]
fn a_mod_with_unused_hooks_loads() {
    approved_tests::init_stage_plugins();
    let read = |body: &str| ModManifest::from_toml(&format!("{HEAD}{body}"));
    let unused = read(UNUSED_HOOKS).expect("a mod with unused hooks loads");
    assert_eq!(unused.unused_hooks(), UNUSED);
    let hears = format!("[events.subscribe]\nmodule_enter = true\n{UNUSED_HOOKS}");
    let hears = read(&hears).expect("a mod that hears an event");
    assert_eq!(hears.unused_hooks(), UNUSED[1..]);
    let answers = format!("[[provides]]\ninterface = \"probe.bleed@1\"\n{UNUSED_HOOKS}");
    let answers = read(&answers).expect("a mod that answers other mods");
    assert_eq!(answers.unused_hooks(), UNUSED[..1]);
}

/// `kjk mod check` warns the author of a mod with unused hook functions. (proposed 2026-12-31,
/// awaiting approval)
#[cfg(feature = "rig")]
#[test]
fn a_check_warns_of_unused_hooks() {
    approved_tests::init_stage_plugins();
    let manifest = ModManifest::from_toml(&format!("{HEAD}{UNUSED_HOOKS}"));
    let manifest = manifest.expect("a mod with unused hooks loads");
    // The module and its crate are not there, so the check only reads the manifest.
    let nowhere = std::env::temp_dir().join("kjk-no-such-mod");
    let mut warnings = Vec::new();
    let hooks = kjk::cli_mod_wasm::mods_checked(
        &[(&manifest, nowhere.as_path())],
        &RuleBook::defaults(),
        &kjk::cli_mod_wasm::never,
        &mut warnings,
    );
    assert_eq!(hooks, Ok(Vec::new()));
    assert_eq!(warnings, UNUSED.map(|text| format!("sith-bleed: {text}")));
}

/// A level's mods with no hooks and the profile digest `0`.
struct Profiled([u8; 32]);

impl ModHooks for Profiled {
    fn hooks(&self) -> Hooks {
        Hooks::default()
    }

    fn digest(&self) -> [u8; 32] {
        self.0
    }
}

/// The arena, built with the profile of digest `digest`, or without one.
fn arena(digest: Option<u8>) -> Level {
    approved_tests::arena()
        .with_mods(digest.map(|byte| Arc::new(Profiled([byte; 32])) as Arc<dyn ModHooks>))
}

/// One player in the arena.
fn config() -> WorldConfig {
    WorldConfig {
        seed: 7,
        seats: 1,
        wanderers: 0,
        spawn: [0.0; 3],
        yaw: 90.0,
        sheet: Sheet::dev_soldier(),
        guests: sim::Guests::Avatars,
    }
}

/// 30 ticks of the arena built with the profile `digest`, recorded.
fn recorded(digest: Option<u8>) -> Recording {
    recorded_in(
        &arena(digest),
        Arc::new(RuleBook::defaults()),
        &TickInput::default(),
    )
}

/// 30 ticks of `level` with the rule book `rules` and the same `input` on
/// every tick, recorded.
fn recorded_in(level: &Level, rules: Arc<RuleBook>, input: &TickInput) -> Recording {
    let mut world = SimWorld::new_with_rules(config(), level.clone(), rules).expect("the arena");
    let rate = TickRate::default();
    let start = world.snapshot();
    let mut recorder = Recorder::new(rate.hz(), start.clone(), level, 10, world.stance_ids());
    let mut last = start;
    for tick in last.tick + 1..=last.tick + 30 {
        last = step(
            &mut world,
            tick,
            input,
            rate.msec(tick),
            StepReason::Authority,
        );
        recorder.record(rate.msec(tick), input, &last);
    }
    recorder.finish(&last)
}

/// The profile a recording was made with, the profile of the level it is
/// replayed in, and the words of the refusal (`None` when it replays).
const REPLAYS: [(Option<u8>, Option<u8>, Option<&str>); 5] = [
    (None, None, None),
    (Some(1), Some(1), None),
    (Some(1), Some(2), Some("made with the mod profile 0101")),
    (
        Some(1),
        None,
        Some("this level was built with no mod profile"),
    ),
    (None, Some(2), Some("made with no mod profile")),
];

/// A recording names the digest of the profile its level was built with,
/// and still does after it is written and read back. A recording made
/// without a profile is written as it was before profiles were recorded:
/// the same bytes as one whose profile is not known. A replay in a level
/// built with another profile, or without the recording's, stops before
/// the first step and says why. A level whose data and profile both differ
/// from the recording's is refused for the profile, because
/// `Recording::check_level` checks the profile first, and `kjk sim replay`
/// builds its level unchecked before that check. (proposed 2026-12-05,
/// changed 2026-12-06, awaiting approval)
#[test]
fn recordings_name_their_profile() {
    approved_tests::init_stage_plugins();
    let other_data = approved_tests::proving_ground().with_mods(Some(Arc::new(Profiled([2; 32]))));
    let made = recorded(Some(1));
    assert!(made.level.check(&other_data).is_err(), "the data differ");
    let why = made.check_level(&other_data);
    assert!(
        why.as_ref()
            .is_err_and(|why| why.contains("made with the mod profile 0101")),
        "a level of other data and another profile: {why:?}"
    );
    let ground = approved_tests::proving_ground();
    let placed = ground.clone().with_mods(Some(Arc::new(Profiled([1; 32]))));
    let placed_made = recorded_in(
        &placed,
        Arc::new(RuleBook::defaults()),
        &TickInput::default(),
    );
    assert!(
        placed_made.start.place.is_some(),
        "the start snapshot has a place"
    );
    let mut changed_module = (**ground.module().expect("the proving ground has a module")).clone();
    changed_module.name = "other_ground".to_string();
    let other_placed = ground
        .with_module(changed_module)
        .with_mods(Some(Arc::new(Profiled([2; 32]))));
    assert_ne!(
        other_placed.place(),
        placed_made.start.place,
        "the place differs"
    );
    assert!(
        SimWorld::from_snapshot(&placed_made.start, other_placed.clone()).is_err(),
        "from_snapshot refuses the different place"
    );
    let placed_why = placed_made.check_level(&other_placed);
    assert!(
        placed_why
            .as_ref()
            .is_err_and(|why| why.contains("made with the mod profile 0101")),
        "a placed level of other data and another profile: {placed_why:?}"
    );
    let replayed_why = placed_made
        .play(&other_placed)
        .err()
        .and_then(|divergence| divergence.reason)
        .unwrap_or_else(String::new);
    assert!(
        replayed_why.contains("made with the mod profile 0101"),
        "play refuses a placed level for its profile first: {replayed_why}"
    );
    for (made, played, refusal) in REPLAYS {
        let recording = recorded(made);
        let bytes = recording.encode();
        let read = Recording::decode(&bytes).expect("the recording reads back");
        assert_eq!(read.profile, Some(made.map(|byte| [byte; 32])), "{made:?}");
        if made.is_none() {
            let unknown = Recording {
                profile: None,
                ..recording.clone()
            };
            assert_eq!(
                unknown.encode(),
                bytes,
                "a recording without a profile has the old bytes"
            );
        }
        let replayed = read.play(&arena(played));
        match refusal {
            None => assert_eq!(
                replayed.map(|end| end.hash()),
                Ok(read.end),
                "{made:?} in {played:?}"
            ),
            Some(words) => {
                let why = replayed
                    .err()
                    .and_then(|divergence| divergence.reason)
                    .unwrap_or_else(String::new);
                assert!(why.contains(words), "{made:?} in {played:?}: {why}");
            }
        }
    }
}

/// Groups of a refusal of a peer's game data, and the sentence that names
/// them.
const REFUSALS: [(&[&str], &str); 3] = [
    (&["wasm"], "The WASM code of the profile's mods differs."),
    (
        &["profile", "wasm"],
        "The mod profile and WASM code of the profile's mods differ.",
    ),
    (
        &["Override", "more/data", "wasm"],
        "The Override folder, other game data and WASM code of the profile's mods differ.",
    ),
];

/// A co-op host's refusal of a peer whose WASM modules differ says that the
/// WASM code of the profile's mods differs, and names no mod. (proposed
/// 2026-12-05, awaiting approval)
#[test]
fn refusals_name_the_mods_module() {
    approved_tests::init_stage_plugins();
    for (groups, sentence) in REFUSALS {
        let refusal = Refusal::GameData {
            game: "tsl".to_string(),
            groups: groups.iter().map(ToString::to_string).collect(),
        };
        let text = refusal.to_string();
        assert!(text.contains(sentence), "{groups:?}: {text}");
    }
}

/// A level's mods whose only hook is a damage hook of the mod at the load
/// position `.0`.
struct Marked(u32);

impl ModHooks for Marked {
    fn hooks(&self) -> Hooks {
        let mut hooks = Hooks::default();
        let hook = |_: &DamageCtx, _: &[LastingView], _: &mut DamageMod| {};
        let key = HookKey {
            priority: 0,
            mod_index: self.0,
            entry: 0,
        };
        assert!(hooks.damage.insert(key, Box::new(hook)).is_ok());
        hooks
    }

    fn digest(&self) -> [u8; 32] {
        [self.0 as u8; 32]
    }
}

/// The load positions of the mods whose damage hooks `world` has.
fn marks(world: &SimWorld) -> Vec<u32> {
    world
        .hooks()
        .damage
        .keys()
        .map(|key| key.mod_index)
        .collect()
}

/// A world restored from a snapshot (`SimWorld::restore_from`) takes the
/// hooks of the level's mods whenever the level was built with other mods
/// than the world's level: from no mods to mods, from mods to no mods, and
/// from one profile's mods to another's. A level with the same mods, or
/// with none like the world's, leaves the world's hooks as they are, also
/// hooks a caller set. (proposed 2026-12-06, awaiting approval)
#[test]
fn hooks_follow_the_levels_mods() {
    approved_tests::init_stage_plugins();
    let first: Arc<dyn ModHooks> = Arc::new(Marked(1));
    let second: Arc<dyn ModHooks> = Arc::new(Marked(2));
    let level = |mods: Option<&Arc<dyn ModHooks>>| approved_tests::arena().with_mods(mods.cloned());
    let (bare, modded, again, other) = (
        level(None),
        level(Some(&first)),
        level(Some(&first)),
        level(Some(&second)),
    );
    let mut world = SimWorld::new(config(), bare.clone()).expect("the arena");
    let snapshot = world.snapshot();
    world.set_hooks(Marked(7).hooks());
    // The level the world moves to, and the hooks it has after.
    let moves: [(&Level, &[u32]); 7] = [
        (&bare, &[7]),
        (&modded, &[1]),
        (&again, &[1]),
        (&other, &[2]),
        (&bare, &[]),
        (&bare, &[]),
        (&modded, &[1]),
    ];
    for (at, (to, hooks)) in moves.into_iter().enumerate() {
        world.restore_from(&snapshot, to).expect("the same arena");
        assert_eq!(marks(&world), hooks, "move {at}");
    }
    world.set_hooks(Marked(7).hooks());
    world
        .restore_from(&snapshot, &again)
        .expect("the same arena");
    assert_eq!(marks(&world), [7], "a level with the same mods");
    let fresh = SimWorld::from_snapshot(&snapshot, other).expect("the arena");
    assert_eq!(marks(&fresh), [2], "a world built in a modded level");
}

/// A recording made with a profile whose rule book changes one rule (the
/// player's ground speed) replays with that rule book, in the first
/// module and after a module change, and diverges with the default rules.
/// `kjk sim replay --profile` passes the profile's rule book this way.
/// (proposed 2026-12-06, awaiting approval)
#[test]
fn replays_play_by_the_profiles_rules() {
    approved_tests::init_stage_plugins();
    let mut book = RuleBook::defaults();
    let doubled = format!(
        "[movement.ground]\nbase_speed = {}\n",
        book.movement.ground.base_speed * 2.0
    );
    book.apply_toml(&doubled).expect("one rule");
    let profiled = Arc::new(book);
    let mut input = TickInput::default();
    input.insert(
        Seat(0),
        Command {
            angles: sim::moves::view_angles(0.0, 90.0),
            forward: 127,
            ..Command::default()
        },
    );
    let level = approved_tests::arena();
    let recording = recorded_in(&level, Arc::clone(&profiled), &input);
    let defaults = Arc::new(RuleBook::defaults());
    let replay = |rules: &Arc<RuleBook>| {
        recording.play_checked(
            &level,
            &mut |announcement| Err(format!("no level for {}", announcement.module)),
            &mut |_| {},
            true,
            rules,
        )
    };
    assert_eq!(replay(&profiled).map(|end| end.hash()), Ok(recording.end));
    assert!(replay(&defaults).is_err(), "the default rules diverge");
    let mut world = SimWorld::new_with_rules(config(), level.clone(), Arc::clone(&profiled))
        .expect("the arena");
    world
        .install(approved_tests::proving_ground(), None)
        .expect("the proving ground");
    assert_eq!(
        world.rules().movement.ground.base_speed,
        profiled.movement.ground.base_speed,
        "a module change keeps the rule book"
    );
}

/// Loading a save with a non-default rule book keeps that rule book when the
/// world is built, so stepping after the load matches an uninterrupted session
/// and diverges from the default rules. (proposed 2026-12-06, awaiting
/// approval)
#[test]
fn save_world_with_rules_applies_the_rule_book() {
    approved_tests::init_stage_plugins();
    let mut book = RuleBook::defaults();
    let custom = format!(
        "[movement.ground]\nbase_speed = {}\n[party.switch]\nleaves_area_k1 = true\n",
        book.movement.ground.base_speed * 2.0
    );
    book.apply_toml(&custom).expect("custom rules");
    let profiled = Arc::new(book);
    let level = approved_tests::arena();
    let rate = TickRate::default();
    let mut input = TickInput::default();
    input.insert(
        Seat(0),
        Command {
            angles: sim::moves::view_angles(0.0, 90.0),
            forward: 127,
            ..Command::default()
        },
    );
    let mut unbroken =
        SimWorld::new_with_rules(config(), level.clone(), Arc::clone(&profiled)).expect("arena");
    let mut last = unbroken.snapshot();
    for tick in last.tick + 1..=last.tick + 10 {
        last = step(
            &mut unbroken,
            tick,
            &input,
            rate.msec(tick),
            StepReason::Authority,
        );
    }
    let save = Save {
        hz: rate.hz(),
        level: level.id(),
        snapshot: last.clone(),
        script: unbroken.script_state().clone(),
        stances: unbroken.stance_ids(),
        power_labels: unbroken.power_labels(),
        feat_labels: unbroken.feat_labels(),
        mods: unbroken.saved_mods(),
    };
    let mut with_rules = save
        .world_with_rules(&level, 1, None, Arc::clone(&profiled))
        .expect("save loads with custom rules");
    let mut as_saved = save
        .world_as_saved_with_rules(level.clone(), Arc::clone(&profiled))
        .expect("save restores with custom rules");
    let mut with_defaults = save
        .world(&level, 1, None)
        .expect("save loads with defaults");
    assert_eq!(
        with_rules.rules().movement.ground.base_speed,
        profiled.movement.ground.base_speed
    );
    assert!(with_rules.rules().party.switch.leaves_area_k1);
    assert_eq!(
        as_saved.rules().movement.ground.base_speed,
        profiled.movement.ground.base_speed
    );
    assert!(as_saved.rules().party.switch.leaves_area_k1);
    let mut end_unbroken = last.clone();
    let mut end_with_rules = last.clone();
    let mut end_as_saved = last.clone();
    let mut end_defaults = last;
    for tick in end_unbroken.tick + 1..=end_unbroken.tick + 20 {
        let msec = rate.msec(tick);
        end_unbroken = step(&mut unbroken, tick, &input, msec, StepReason::Authority);
        end_with_rules = step(&mut with_rules, tick, &input, msec, StepReason::Authority);
        end_as_saved = step(&mut as_saved, tick, &input, msec, StepReason::Authority);
        end_defaults = step(
            &mut with_defaults,
            tick,
            &input,
            msec,
            StepReason::Authority,
        );
    }
    assert_eq!(end_with_rules.hash(), end_unbroken.hash());
    assert_eq!(end_as_saved.hash(), end_unbroken.hash());
    assert_ne!(end_defaults.hash(), end_unbroken.hash());
}

/// `count` WASM mods, each an ID and the digest of its module.
fn wasm_mods(count: u8) -> Vec<(String, [u8; 32])> {
    (0..count)
        .map(|n| (format!("wasm-mod-{n:02}"), [n; 32]))
        .collect()
}

/// A game's world data with 8 folders, the lent data, a profile and `mods`.
fn full_world(mods: &[(String, [u8; 32])]) -> WorldData {
    let folders = [
        "data",
        "dialog.tlk",
        "lips",
        "modules",
        "override",
        "streammusic",
        "streamsounds",
        "texturepacks",
    ];
    WorldData {
        digest: [9; 32],
        groups: folders
            .iter()
            .map(|folder| (folder.to_string(), [folder.len() as u8; 32]))
            .collect(),
    }
    .with_lent(Some([1; 32]))
    .with_profile(Some([2; 32]))
    .with_wasm_mods(mods)
}

/// The names of `world`'s groups.
fn group_names(world: &WorldData) -> Vec<&str> {
    world.groups.iter().map(|(name, _)| name.as_str()).collect()
}

/// Twelve WASM mods on a game whose 8 groups are full take one group,
/// `wasm`, and the lent data and the profile keep groups of their own:
/// folders make room under `more/data`. A peer whose one WASM module
/// differs is refused with only the `wasm` group named, and so is a peer
/// with the mods in another order or with one mod fewer. The join request
/// of two such games fits one datagram with every group listed. (proposed
/// 2026-12-06, awaiting approval)
#[test]
fn wasm_mods_take_one_group() {
    approved_tests::init_stage_plugins();
    let mods = wasm_mods(12);
    let host = full_world(&mods);
    assert_eq!(
        group_names(&host),
        [
            "data",
            "dialog.tlk",
            "lips",
            "modules",
            MORE_GROUPS,
            LENT_GROUP,
            PROFILE_GROUP,
            WASM_GROUP
        ]
    );
    assert_eq!(host.groups.len(), MAX_WORLD_GROUPS);
    let mut changed = mods.clone();
    changed[11].1 = [99; 32];
    let mut reordered = mods.clone();
    reordered.swap(0, 1);
    let peers = [changed, reordered, mods[..11].to_vec()];
    let fingerprint = |world: &WorldData| GameFingerprint {
        game: "tsl".to_string(),
        digest: world.digest,
        groups: world.groups.clone(),
    };
    let credentials = |world: &WorldData| Credentials {
        build: "b".repeat(40),
        rules_edition: 0,
        combat_modes: Vec::new(),
        sync_capable: false,
        name: "n".repeat(32),
        reconnect: None,
        games: vec![
            fingerprint(world),
            GameFingerprint {
                game: "k1".to_string(),
                ..fingerprint(world)
            },
        ],
        client_mods: net::handshake::ClientModsSummary::default(),
        target: Default::default(),
    };
    for peer in &peers {
        let theirs = full_world(peer);
        let refusal = Credentials::check(&credentials(&host), &credentials(&theirs));
        assert_eq!(
            refusal,
            Err(Refusal::GameData {
                game: "tsl".to_string(),
                groups: vec![WASM_GROUP.to_string()],
            })
        );
    }
    let connect = Handshake::Connect {
        nonce: 1,
        expiry: 0,
        cookie: [0; net::wire::COOKIE_LEN],
        proof: Some([0; net::wire::PROOF_LEN]),
        credentials: credentials(&host),
    };
    assert!(connect.encode().is_ok(), "the join request fits");
}

/// A mod ID is at most `MOST_MOD_ID_BYTES` (64) bytes long, so an ID and a
/// group prefix fit in a co-op refusal and a join request. (proposed
/// 2026-12-06, awaiting approval)
#[test]
fn mod_ids_have_a_length_limit() {
    approved_tests::init_stage_plugins();
    const {
        assert!("workshop/".len() + MOST_MOD_ID_BYTES <= MAX_REFUSAL_GROUP_TEXT);
        assert!(MAX_REFUSAL_GROUP_TEXT <= MAX_TEXT);
    }
    for (length, reads) in [(MOST_MOD_ID_BYTES, true), (MOST_MOD_ID_BYTES + 1, false)] {
        let id = "a".repeat(length);
        let manifest = format!(
            "[mod]\nid = \"{id}\"\nname = \"Long\"\nversion = \"0.1.0\"\ngame = \"tsl\"\nengine_api = \"0.1\"\n"
        );
        let read = ModManifest::from_toml(&manifest);
        assert_eq!(read.is_ok(), reads, "{length} bytes: {read:?}");
        if let Err(why) = read {
            assert!(why.contains("at most 64 bytes"), "{why}");
        }
    }
}

/// A folder of its own for the test `name`, empty.
fn scratch(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("wasm-mods-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a scratch folder");
    dir
}

/// A `[wasm]` section with the module `module` and the damage hook.
fn section(module: &str) -> WasmSection {
    WasmSection {
        module: module.to_string(),
        hooks: vec![("kjk_on_damage".to_string(), 0)],
        rules: vec!["saber_bonus".to_string()],
        rows: vec![("spells".to_string(), "SITH_BLEED".to_string())],
        motion_require_feat: None,
        motion_require_component: None,
    }
}

/// How a module file is laid out in a mod folder, and the words of its
/// refusal (`None` when it reads).
#[derive(Clone, Copy, Debug)]
enum Layout {
    Plain,
    Largest,
    Larger,
    Missing,
    LinkOut,
    LinkIn,
}

const LAYOUTS: [(Layout, Option<&str>); 6] = [
    (Layout::Plain, None),
    (Layout::Largest, None),
    (Layout::Larger, Some("larger than 8388608 bytes")),
    (Layout::Missing, Some("cannot be read")),
    (Layout::LinkOut, Some("outside the mod's folder")),
    (Layout::LinkIn, None),
];

/// A mod's module is read only from inside the mod's folder, after links
/// are followed, and only up to `MOST_WASM_BYTES` (8 MiB). A larger file is
/// refused before more than that is read. (proposed 2026-12-06, awaiting
/// approval)
#[test]
fn modules_are_read_inside_the_mod_and_under_the_limit() {
    approved_tests::init_stage_plugins();
    let root = scratch("layouts");
    for (layout, refusal) in LAYOUTS {
        let folder = root.join(format!("{layout:?}"));
        let module = folder.join("out/bleed.wasm");
        std::fs::create_dir_all(module.parent().expect("a folder")).expect("the mod's folder");
        let sized = |path: &std::path::Path, len: u64| {
            let file = std::fs::File::create(path).expect("a module file");
            file.set_len(len).expect("its length");
        };
        let link = |target: &std::path::Path| {
            #[cfg(unix)]
            std::os::unix::fs::symlink(target, &module).expect("a link");
            #[cfg(not(unix))]
            std::fs::copy(target, &module).expect("a copy");
        };
        match layout {
            Layout::Plain => sized(&module, 100),
            Layout::Largest => sized(&module, MOST_WASM_BYTES),
            Layout::Larger => sized(&module, MOST_WASM_BYTES + 1),
            Layout::Missing => {}
            Layout::LinkOut => {
                let outside = root.join("outside.wasm");
                sized(&outside, 100);
                link(&outside);
            }
            Layout::LinkIn => {
                let inside = folder.join("real.wasm");
                sized(&inside, 100);
                link(&inside);
            }
        }
        let read = record::read_wasm_module("sith-bleed", &folder, &section("out/bleed.wasm"));
        match refusal {
            None => assert!(read.is_ok(), "{layout:?}: {read:?}"),
            Some(words) if cfg!(not(unix)) && matches!(layout, Layout::LinkOut) => {
                let _ = words;
            }
            Some(words) => {
                let why = read.expect_err("refused");
                assert!(why.contains(words), "{layout:?}: {why}");
            }
        }
    }
    let _ = std::fs::remove_dir_all(&root);
}

/// The stamp of a profile's folders (`vfs::profile::folders_stamp`), which
/// is part of the key of an opened install, changes when a mod's module is
/// rebuilt in place, and does not change when nothing is written. A new
/// stamp makes the next open read the mod again, so the rebuilt module is
/// served. (proposed 2026-12-06, awaiting approval)
#[test]
fn a_module_rebuilt_in_place_changes_the_stamp() {
    approved_tests::init_stage_plugins();
    let folder = scratch("stamp");
    let module = folder.join("bleed.wasm");
    std::fs::write(folder.join("mod.toml"), HEAD).expect("a manifest");
    std::fs::write(&module, b"\0asm one").expect("a module");
    let stamp = || vfs::profile::folders_stamp([folder.as_path()]);
    let first = stamp();
    assert_eq!(stamp(), first, "nothing written");
    std::fs::write(&module, b"\0asm two, longer").expect("the rebuilt module");
    let rebuilt = stamp();
    assert_ne!(rebuilt, first, "a rebuilt module");
    std::thread::sleep(std::time::Duration::from_millis(20));
    std::fs::write(&module, b"\0asm 3, longer!!").expect("the same length again");
    assert_ne!(
        stamp(),
        rebuilt,
        "a module of the same length written again"
    );
    let _ = std::fs::remove_dir_all(&folder);
}

/// The rule keys of `[wasm].rules` and the row labels of `[wasm].rows` that
/// `kjk mod check` refuses, and the words of each refusal (`None` when the
/// check passes).
const NUMBERS_CHECKED: [(&str, &str, Option<&str>); 4] = [
    ("saber_bonus", "SITH_BLEED", None),
    ("saber_bonsu", "SITH_BLEED", Some("the rule `saber_bonsu`")),
    (
        "saber_bonus",
        "SITH_BLED",
        Some("the row `spells.SITH_BLED`"),
    ),
    ("saber_bonsu", "SITH_BLED", Some("the rule `saber_bonsu`")),
];

/// A rule key or a row label that the mod's rule files or the merged
/// tables do not have fails `kjk mod check`, instead of reaching the module
/// as NaN. (proposed 2026-12-06, awaiting approval)
#[test]
fn unknown_rules_and_rows_fail_the_check() {
    approved_tests::init_stage_plugins();
    let mut book = RuleBook::defaults();
    book.apply_mod_toml("[mods.sith-bleed]\nsaber_bonus = 10\n", "sith-bleed")
        .expect("the mod's rule file");
    let find =
        |table: &str, label: &str| (table == "spells" && label == "SITH_BLEED").then_some(282);
    for (rule, row, refusal) in NUMBERS_CHECKED {
        let wasm = WasmSection {
            rules: vec![rule.to_string()],
            rows: vec![("spells".to_string(), row.to_string())],
            ..section("bleed.wasm")
        };
        let checked = wasm
            .rules_checked("sith-bleed", &book)
            .and_then(|()| wasm.rows_checked("sith-bleed", &find));
        match refusal {
            None => assert_eq!(checked, Ok(())),
            Some(words) => {
                let why = checked.expect_err("refused");
                assert!(why.contains(words), "{rule} {row}: {why}");
            }
        }
    }
}

/// Copies the folder `from` to `to`, files and folders.
#[cfg(feature = "rig")]
fn copy_folder(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).expect("a folder");
    for entry in std::fs::read_dir(from).expect("the folder").flatten() {
        let (from, to) = (entry.path(), to.join(entry.file_name()));
        match from.is_dir() {
            true => copy_folder(&from, &to),
            false => {
                std::fs::copy(&from, &to).expect("a file");
            }
        }
    }
}

/// The module path of a copy of Sith Bleed's `[wasm]` section, the hook
/// functions it lists, and the words of the refusal of `kjk mod build`
/// (`None` when it builds).
#[cfg(feature = "rig")]
const BUILDS: [(&str, &str, Option<&str>); 2] = [
    ("out/nested/sith_bleed.wasm", "kjk_on_damage = 0", None),
    (
        "sith_bleed.wasm",
        "kjk_on_damage = 0\nkjk_tick = 0",
        Some("lists the hook function `kjk_tick`"),
    ),
];

/// `kjk mod build` checks the module it built before it writes it, and
/// makes the folders of a nested module path. A module that fails the
/// check is not written. (proposed 2026-12-06, awaiting approval)
#[cfg(feature = "rig")]
#[test]
fn mod_build_checks_before_writing() {
    approved_tests::init_stage_plugins();
    let sample = approved_tests::workspace().join("samples/mods/sith-bleed");
    if let Err(why) = kjk::cli_mod_wasm::target_ready(&sample.join("wasm")) {
        eprintln!("skipped: {why}");
        return;
    }
    let manifest = std::fs::read_to_string(sample.join("mod.toml")).expect("the sample's manifest");
    for (at, (module, hooks, refusal)) in BUILDS.into_iter().enumerate() {
        let folder = scratch(&format!("build-{at}"));
        copy_folder(&sample.join("wasm"), &folder.join("wasm"));
        let edited = manifest
            .replace(
                "module = \"sith_bleed.wasm\"",
                &format!("module = \"{module}\""),
            )
            .replace("kjk_on_damage = 0", hooks);
        std::fs::write(folder.join("mod.toml"), edited).expect("the manifest");
        let built = kjk::cli_mod_wasm::build(&folder);
        let written = folder.join(module).is_file();
        match refusal {
            None => assert!(built.is_ok() && written, "{module}: {built:?}"),
            Some(words) => {
                let why = built.expect_err("refused");
                assert!(why.contains(words) && !written, "{module}: {why}");
            }
        }
        let _ = std::fs::remove_dir_all(&folder);
    }
}

/// Writing a built WASM module rejects any symbolic link folder along the
/// output path before creating nested folders. (proposed 2026-12-06, awaiting
/// approval)
#[cfg(all(feature = "rig", unix))]
#[test]
fn mod_build_rejects_symlink_folder_before_creating_dirs() {
    approved_tests::init_stage_plugins();
    let root = scratch("build-symlink-folder");
    let mod_dir = root.join("mod");
    let outside = root.join("outside");
    std::fs::create_dir_all(&mod_dir).expect("mod folder");
    std::fs::create_dir_all(&outside).expect("outside folder");
    std::os::unix::fs::symlink(&outside, mod_dir.join("out")).expect("folder symlink");

    let error = kjk::cli_mod_wasm::write_module(
        &mod_dir,
        "sith-bleed",
        "out/nested/sith_bleed.wasm",
        b"\0asm",
    )
    .expect_err("symlink folder must be rejected");
    assert!(error.contains("symbolic link"), "{error}");
    assert!(
        !outside.join("nested").exists(),
        "nested folder must not be created through a symbolic link"
    );

    std::fs::create_dir_all(mod_dir.join("real")).expect("real subfolder");
    std::os::unix::fs::symlink(&outside, mod_dir.join("real/link")).expect("nested symlink");
    let nested_error = kjk::cli_mod_wasm::write_module(
        &mod_dir,
        "sith-bleed",
        "real/link/deep/sith_bleed.wasm",
        b"\0asm",
    )
    .expect_err("nested symlink folder must be rejected");
    assert!(nested_error.contains("symbolic link"), "{nested_error}");
    assert!(
        !outside.join("deep").exists(),
        "deep folder must not be created through a nested symbolic link"
    );

    let _ = std::fs::remove_dir_all(&root);
}

/// Writing a built WASM module replaces a symbolic link at the final output
/// path instead of writing through it, so the target file outside the mod
/// stays untouched. (proposed 2026-12-06, awaiting approval)
#[cfg(all(feature = "rig", unix))]
#[test]
fn mod_build_replaces_symlink_at_module_path() {
    approved_tests::init_stage_plugins();
    let root = scratch("build-symlink-file");
    let mod_dir = root.join("mod");
    let outside = root.join("outside");
    std::fs::create_dir_all(&mod_dir).expect("mod folder");
    std::fs::create_dir_all(&outside).expect("outside folder");
    let victim = outside.join("victim.wasm");
    std::fs::write(&victim, b"original outside contents").expect("victim file");
    let link_path = mod_dir.join("sith_bleed.wasm");
    std::os::unix::fs::symlink(&victim, &link_path).expect("file symlink");

    let payload = b"\0asm\x01\x00\x00\x00";
    let written =
        kjk::cli_mod_wasm::write_module(&mod_dir, "sith-bleed", "sith_bleed.wasm", payload)
            .expect("rename replaces the symlink");
    assert_eq!(written, link_path);
    let meta = std::fs::symlink_metadata(&link_path).expect("written module metadata");
    assert!(
        !meta.file_type().is_symlink() && meta.is_file(),
        "the module path must now be a regular file"
    );
    assert_eq!(std::fs::read(&link_path).expect("module bytes"), payload);
    assert_eq!(
        std::fs::read(&victim).expect("victim bytes"),
        b"original outside contents",
        "the symlink target file must not be overwritten"
    );
    let leftover_tmp = std::fs::read_dir(&mod_dir)
        .expect("mod folder entries")
        .flatten()
        .any(|entry| entry.file_name().to_string_lossy().ends_with(".tmp"));
    assert!(
        !leftover_tmp,
        "temporary files must not remain in the mod folder"
    );

    let _ = std::fs::remove_dir_all(&root);
}

/// Removes scratch folders when a test returns or panics.
#[cfg(feature = "rig")]
struct TempCleanup(Vec<PathBuf>);

#[cfg(feature = "rig")]
impl Drop for TempCleanup {
    fn drop(&mut self) {
        for path in &self.0 {
            let _ = std::fs::remove_dir_all(path);
        }
    }
}

/// Escapes `path` for a double-quoted TOML string.
#[cfg(feature = "rig")]
fn toml_path(path: &std::path::Path) -> String {
    path.to_string_lossy()
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
}

/// Copies the sample mod into `dest` without its `Cargo.lock`, rewrites its
/// mod ID to `id`, and points its `mod_abi` dependency at `mod_abi_dep`.
#[cfg(feature = "rig")]
fn stage_external_mod(
    sample: &std::path::Path,
    dest: &std::path::Path,
    id: &str,
    mod_abi_dep: &str,
) {
    std::fs::create_dir_all(dest).expect("the external mod folder");
    copy_folder(&sample.join("wasm"), &dest.join("wasm"));
    let _ = std::fs::remove_file(dest.join("wasm/Cargo.lock"));
    copy_folder(&sample.join("rules"), &dest.join("rules"));

    let manifest = std::fs::read_to_string(sample.join("mod.toml"))
        .expect("the sample's manifest")
        .replace("id = \"sith-bleed\"", &format!("id = \"{id}\""))
        .replace("records = true", "records = false")
        .replace("assets = true", "assets = false")
        .replace("power = \"SITH_BLEED\"", "power = \"FORCE_POWER_WOUND\"")
        .replace("spells.SITH_BLEED", "spells.FORCE_POWER_WOUND");
    std::fs::write(dest.join("mod.toml"), manifest).expect("the external mod's manifest");

    let rules = std::fs::read_to_string(dest.join("rules/balance.toml"))
        .expect("the sample's rule file")
        .replace("[mods.sith-bleed]", &format!("[mods.{id}]"));
    std::fs::write(dest.join("rules/balance.toml"), rules).expect("the external mod's rule file");

    let cargo_toml = std::fs::read_to_string(dest.join("wasm/Cargo.toml"))
        .expect("the sample's module manifest")
        .replace("../../../../crates/mod_abi", mod_abi_dep);
    std::fs::write(dest.join("wasm/Cargo.toml"), cargo_toml)
        .expect("the external mod's module manifest");
}

/// `kjk mod build` builds a mod stored outside the kjk repository when it
/// depends on a standalone vendored copy of `mod_abi` or on an absolute path
/// to `crates/mod_abi`. Both builds start without a `Cargo.lock`, rebuild
/// cleanly once Cargo writes one, leave no `target` folder inside the mod
/// folder, pass `kjk mod check`, and produce identical module bytes.
/// (proposed 2026-12-06, awaiting approval)
#[cfg(feature = "rig")]
#[test]
fn mod_build_works_outside_the_repository() {
    approved_tests::init_stage_plugins();
    let workspace = approved_tests::workspace();
    let sample = workspace.join("samples/mods/sith-bleed");
    if let Err(why) = kjk::cli_mod_wasm::target_ready(&sample.join("wasm")) {
        eprintln!("skipped: {why}");
        return;
    }

    let vendored_id = format!("sith-bleed-ext-vendored-{}", std::process::id());
    let path_id = format!("sith-bleed-ext-path-{}", std::process::id());
    let root = std::env::temp_dir().join(format!("kjk-ext-mod-build-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("the external scratch folder");
    let mut cleanup = TempCleanup(vec![root.clone()]);

    let workspace_real = workspace.canonicalize().expect("the repository path");
    let root_real = root.canonicalize().expect("the external scratch path");
    assert!(
        !root_real.starts_with(&workspace_real),
        "scratch folder {} must sit outside the repository {}",
        root_real.display(),
        workspace_real.display()
    );

    let vendored_mod = root.join("vendored-mod");
    stage_external_mod(&sample, &vendored_mod, &vendored_id, "../vendor/mod_abi");
    cleanup.0.push(kjk::cli_mod_wasm::target_dir(
        &vendored_id,
        &vendored_mod.join("wasm"),
    ));
    copy_folder(
        &workspace.join("crates/mod_abi"),
        &vendored_mod.join("vendor/mod_abi"),
    );

    let first_build = kjk::cli_mod_wasm::build(&vendored_mod)
        .expect("external mod with vendored mod_abi builds without Cargo.lock");
    assert!(first_build.contains("kjk_on_damage"), "{first_build}");
    let vendored_wasm = vendored_mod.join("sith_bleed.wasm");
    assert!(vendored_wasm.is_file(), "the built module exists");
    assert!(
        vendored_mod.join("wasm/Cargo.lock").is_file(),
        "cargo wrote Cargo.lock on the first build"
    );
    assert!(
        !vendored_mod.join("target").exists() && !vendored_mod.join("wasm/target").exists(),
        "no target folder is created inside the vendored mod folder"
    );
    let vendored_bytes = std::fs::read(&vendored_wasm).expect("the vendored module's bytes");

    kjk::cli_mod_wasm::build(&vendored_mod)
        .expect("external mod with vendored mod_abi rebuilds with Cargo.lock");
    assert_eq!(
        std::fs::read(&vendored_wasm).expect("rebuilt module bytes"),
        vendored_bytes,
        "rebuilding with Cargo.lock produces the same module bytes"
    );

    let (check_code, check_output) =
        kjk::cli_mod::exec_check(&vendored_mod, kjk::cli_mod::OutputFormat::Text, true);
    assert_eq!(
        check_code,
        std::process::ExitCode::SUCCESS,
        "kjk mod check passes on the external vendored mod: {check_output}"
    );
    let manifest =
        ModManifest::from_file(&vendored_mod.join("mod.toml")).expect("the vendored mod manifest");
    let mut book = RuleBook::defaults();
    book.apply_mod_toml(
        &format!("[mods.{vendored_id}]\nsaber_bonus = 10\n"),
        &vendored_id,
    )
    .expect("the vendored mod rule");
    let always = &kjk::cli_mod_wasm::always;
    let checked = kjk::cli_mod_wasm::checked(&manifest, &vendored_mod, &book, always)
        .expect("wasm validation passes on the external vendored mod");
    assert_eq!(
        checked,
        Some((
            vec![
                "kjk_on_damage".to_string(),
                "kjk_component_tick".to_string(),
            ],
            "the module file"
        ))
    );

    let abs_mod_abi = workspace
        .join("crates/mod_abi")
        .canonicalize()
        .expect("crates/mod_abi path");
    let path_mod = root.join("another-external-mod");
    stage_external_mod(&sample, &path_mod, &path_id, &toml_path(&abs_mod_abi));
    cleanup.0.push(kjk::cli_mod_wasm::target_dir(
        &path_id,
        &path_mod.join("wasm"),
    ));

    let second_build = kjk::cli_mod_wasm::build(&path_mod)
        .expect("external mod with absolute mod_abi path builds");
    assert!(second_build.contains("kjk_on_damage"), "{second_build}");
    let path_wasm = path_mod.join("sith_bleed.wasm");
    assert!(path_wasm.is_file(), "the second built module exists");
    assert!(
        !path_mod.join("target").exists() && !path_mod.join("wasm/target").exists(),
        "no target folder is created inside the second external mod folder"
    );
    let path_bytes = std::fs::read(&path_wasm).expect("the second module's bytes");
    assert_eq!(
        vendored_bytes, path_bytes,
        "two external folders produce identical deterministic module bytes"
    );

    let (second_check_code, second_check_output) =
        kjk::cli_mod::exec_check(&path_mod, kjk::cli_mod::OutputFormat::Text, true);
    assert_eq!(
        second_check_code,
        std::process::ExitCode::SUCCESS,
        "kjk mod check passes on the second external mod: {second_check_output}"
    );
}
