//! What a profile does with the player's own files (plan section 7): Jedi
//! Academy, the combat mode, the Override folder and the Steam Workshop
//! items. The module at the end opens synthetic installs through the game
//! crate, which only the `rig` feature links.

use std::path::{Path, PathBuf};

use mod_manager::bus::CLASSIC_MODE;
use mod_manager::issues::{self, InstallCheck, Issue};
use mod_manager::pending::{Reason, Status};
use mod_manager::store::{self, Revision};
use mod_manager::{
    Caller, Computer, ErrorCode, Games, ModCommand, Place, Request, bus::Part, folders, live,
    query, text,
};
use record::{EngineInterfaces, ModEntry, ModManifest, SolveError, engine};
use serde_json::{Value, json};
use vfs::profile::{JediAcademy, LayerKind, Profile};
use vfs::{DirIndex, Game, Install};

use super::mod_manager_m1::{Kjk, Temp, add, kjk, write_files};
use super::mod_manager_m2::{
    Found, Mcp, SaveMods, by_ai, change_folders, delete_from_library, edit_json, install_check,
    move_to, on_profile, plan_status, serve_with, set_access, write_save,
};

/// The `mod.toml` of a mod with the sections `rest`. `id` is the mod's ID,
/// for a KOTOR II mod, or the ID after `k1:` for a KOTOR mod.
pub(crate) fn mod_toml(id: &str, rest: &str) -> String {
    let (game, id) = id.split_once(':').unwrap_or(("tsl", id));
    format!(
        "[mod]\nid = {id:?}\nname = {id:?}\nversion = \"1.0.0\"\ngame = {game:?}\nengine_api = \"0.4\"\n{rest}\n"
    )
}

/// The section of a mod that replaces the stage `combat.action`.
pub(crate) fn replaces_combat(switchable: bool) -> String {
    let title = if switchable {
        "switchable = true\nmode_title = \"A mode\"\n"
    } else {
        ""
    };
    format!(
        "[capabilities]\nsim_replace = true\n[sim]\nreplaces = [\"combat.action\"]\nlocomotion_mode = \"ground_nav\"\n{title}"
    )
}

pub(crate) const NEEDS_JA: &str = "[requires]\ngames = [\"ja\"]";
pub(crate) const JA_ASSETS: &str = "[capabilities]\nareas = true\nja_assets = true";

fn entries(mods: &[(&str, &str)]) -> Vec<ModEntry> {
    (mods.iter().enumerate())
        .map(|(index, (id, rest))| ModEntry {
            manifest: ModManifest::from_toml(&mod_toml(id, rest)).expect("a mod.toml"),
            root: PathBuf::from(id),
            profile_index: Some(index),
        })
        .collect()
}

/// The order that the solver found, and the code and the mod of each pause.
type Solved = (Vec<String>, Vec<(&'static str, String)>);

fn solve(mods: &[(&str, &str)], jedi_academy: JediAcademy) -> Solved {
    let entries = entries(mods);
    let interfaces = EngineInterfaces::new(Game::Kotor2, jedi_academy);
    let (solved, pauses) = record::solve_order_pausing(&entries, Some(Game::Kotor2), &interfaces);
    let order = (solved.mods.iter())
        .map(|solved| solved.manifest.id.clone())
        .collect();
    let paused = (pauses.iter())
        .map(|pause| {
            let mod_id = pause.entry.map(|entry| entries[entry].manifest.id.clone());
            (pause.error.code(), mod_id.expect("a paused mod"))
        })
        .collect();
    (order, paused)
}

/// The engine provides its own interfaces, each only when it is true, and no
/// mod may provide or replace one of them.
#[test]
fn the_engine_provides_its_own_interfaces() {
    use JediAcademy::{Missing, Off, On};
    let requires = |interface: &str| format!("[requires]\ninterfaces = [{interface:?}]");
    let provides =
        |interface: &str| format!("[[provides]]\ninterface = {interface:?}\noverridable = true");
    let overrides = |interface: &str| format!("overrides = [{interface:?}]");
    let cases: [(String, JediAcademy, Option<&str>); 17] = [
        (requires(engine::GAME_TSL), On, None),
        (requires(engine::GAME_K1), On, Some("M103")),
        (requires(engine::GAME_JA), On, None),
        (requires(engine::GAME_JA), Off, Some("M103")),
        (requires(engine::GAME_JA), Missing, Some("M103")),
        (requires(engine::COMBAT_REALTIME), On, None),
        (requires(engine::COMBAT_REALTIME), Off, Some("M103")),
        (requires(engine::COMBAT_CLASSIC), On, None),
        (requires(engine::COMBAT_CLASSIC), Off, None),
        (requires("combat.classic@2"), On, Some("M103")),
        ("[requires]\ngames = [\"tsl\"]".into(), Off, None),
        ("[requires]\ngames = [\"k1\"]".into(), On, Some("M103")),
        (NEEDS_JA.into(), Off, Some("M103")),
        (JA_ASSETS.into(), Off, Some("M103")),
        (provides(engine::GAME_JA), On, Some("M106")),
        (provides("combat.realtime@2"), On, Some("M106")),
        (overrides(engine::COMBAT_CLASSIC), On, Some("M106")),
    ];
    for (rest, state, code) in &cases {
        let (order, paused) = solve(&[("probe", rest), ("other", "")], *state);
        let codes: Vec<&str> = paused.iter().map(|(code, _)| *code).collect();
        assert_eq!(codes, Vec::from_iter(*code), "{state:?} {rest}");
        assert_eq!(order.len(), 2 - codes.len(), "{state:?} {rest}");
    }
    // The strict solve refuses with the same error.
    let probe = entries(&[("probe", NEEDS_JA)]);
    let off = EngineInterfaces::new(Game::Kotor2, Off);
    assert_eq!(
        record::solve_order(&probe, Some(Game::Kotor2), &off).err(),
        Some(SolveError::NeedsJediAcademy {
            mod_id: "probe".into(),
            jedi_academy: Off,
        })
    );
}

/// While Jedi Academy is off, a mod that needs it pauses and so does each
/// mod that requires it. The paused mod never pauses another mod that
/// conflicts with it.
#[test]
fn mods_wait_for_jedi_academy_with_the_mods_that_require_them() {
    let mods = [
        ("sabers", NEEDS_JA),
        ("hilts", "[requires]\nmods = [\"sabers\"]"),
        ("colours", "[requires]\nmods = [\"hilts\"]"),
        ("plain", ""),
        ("rival", "[requires]\nconflicts = [\"sabers\"]"),
    ];
    let waiting = ["sabers", "hilts", "colours"].map(|id| ("M103", id.to_string()));
    let (order, paused) = solve(&mods, JediAcademy::Off);
    assert_eq!(paused, waiting);
    assert_eq!(order, ["plain", "rival"]);
    let (order, paused) = solve(&mods, JediAcademy::On);
    assert_eq!(paused, [("M104", "rival".to_string())]);
    assert_eq!(order, ["sabers", "hilts", "colours", "plain"]);
}

/// Which mods wait for Jedi Academy does not depend on a mod that never
/// loads. A mod for the other game provides nothing, and neither does a mod
/// that claims one of the engine's own interfaces.
#[test]
fn a_mod_that_never_loads_makes_no_mod_wait() {
    use JediAcademy::{Off, On};
    let claims = format!("{NEEDS_JA}\n[[provides]]\ninterface = \"combat.classic@1\"");
    let claimed = [
        ("broken", claims.as_str()),
        ("tweaks", "[requires]\ninterfaces = [\"combat.classic@1\"]"),
    ];
    let hilts = ("hilts", "[requires]\nmods = [\"sabers\"]");
    let other_game = [("k1:sabers", ""), ("sabers", NEEDS_JA), hilts];
    let mut other_game_last = other_game;
    other_game_last.swap(0, 1);
    type Case<'a> = (
        &'a [(&'a str, &'a str)],
        JediAcademy,
        &'a [&'a str],
        &'a [(&'a str, &'a str)],
    );
    let waits: &[(&str, &str)] = &[("M101", "sabers"), ("M103", "hilts"), ("M103", "sabers")];
    let cases: [Case; 6] = [
        (&claimed, Off, &["tweaks"], &[("M103", "broken")]),
        (&claimed, On, &["tweaks"], &[("M106", "broken")]),
        (&other_game, Off, &[], waits),
        (&other_game, On, &["sabers", "hilts"], &waits[..1]),
        (&other_game_last, Off, &[], waits),
        (&other_game_last, On, &["sabers", "hilts"], &waits[..1]),
    ];
    for (at, (mods, state, loads, pauses)) in cases.into_iter().enumerate() {
        let (order, mut paused) = solve(mods, state);
        paused.sort();
        let paused: Vec<_> = (paused.iter())
            .map(|(code, id)| (*code, id.as_str()))
            .collect();
        assert_eq!(paused, pauses, "case {at}, {state:?}");
        assert_eq!(order, loads, "case {at}, {state:?}");
    }
}

/// The mods of a profile (each an ID and the rest of its `mod.toml`), the
/// mods that load, in order, and the mods that pause.
type StageCase<'a> = (&'a [(&'a str, &'a str)], &'a [&'a str], &'a [&'a str]);

/// Of two mods that replace the same stage, the one that loads later pauses.
/// Two modes that the player can switch between may replace the same stage.
#[test]
fn the_later_of_two_mods_that_replace_a_stage_pauses() {
    let fixed = replaces_combat(false);
    let mode = replaces_combat(true);
    let after_beta = format!("[order]\nafter = [\"beta\"]\n{fixed}");
    let cases: [StageCase; 4] = [
        (
            &[("alpha", &fixed), ("beta", &fixed)],
            &["alpha"],
            &["beta"],
        ),
        (
            &[("alpha", &after_beta), ("beta", &fixed)],
            &["beta"],
            &["alpha"],
        ),
        (&[("alpha", &mode), ("beta", &fixed)], &["alpha"], &["beta"]),
        (
            &[("alpha", &mode), ("beta", &mode)],
            &["alpha", "beta"],
            &[],
        ),
    ];
    for (mods, order, paused) in cases {
        let paused: Vec<_> = paused.iter().map(|id| ("M108", id.to_string())).collect();
        let (found, pauses) = solve(mods, JediAcademy::On);
        assert_eq!(pauses, paused, "{mods:?}");
        assert_eq!(found, order, "{mods:?}");
    }
}

/// Turns a file that belongs to no mod on or off.
fn foundation(part: Part, on: bool) -> ModCommand {
    ModCommand::Foundation { part, on }
}

/// A kjk folder whose KOTOR II profile has the mods `mods`, on a computer
/// with Jedi Academy in the state `state`.
fn with_mods(name: &str, mods: &[(&str, &str)], state: JediAcademy) -> Kjk {
    let mut kjk = kjk(name);
    kjk.service.paths.games = Games::Fixed(Computer {
        installs: Vec::new(),
        jedi_academy: state,
    });
    for (id, rest) in mods {
        let folder = kjk.download(id);
        write_files(&folder, &[("mod.toml", mod_toml(id, rest).as_bytes())]);
        kjk.run(vec![add(folder)]);
    }
    kjk
}

/// The issues that pause a mod of the profile.
fn found(kjk: &Kjk) -> Vec<Issue> {
    let mut found = issues::offline(&kjk.profile(), kjk.paths());
    found.retain(|issue| issue.paused.is_some());
    found
}

/// The two texts that tell the player why a mod waits for Jedi Academy, and
/// the command that turns it on.
#[test]
fn a_waiting_mod_says_how_to_bring_it_back() {
    for (state, title, fix) in [
        (
            JediAcademy::On,
            "sabers is paused while Jedi Academy is off.",
            Some("foundation ja on"),
        ),
        (
            JediAcademy::Missing,
            "sabers needs Jedi Academy, and kjk cannot find it.",
            None,
        ),
    ] {
        let kjk = with_mods("ja-texts", &[("sabers", NEEDS_JA)], state);
        assert_eq!(found(&kjk).is_empty(), state.is_on());
        kjk.run(vec![foundation(Part::Ja, false)]);
        let [issue] = &found(&kjk)[..] else {
            panic!("one issue: {:?}", found(&kjk));
        };
        assert_eq!((issue.code, issue.title.as_str()), ("M103", title));
        let commands: Vec<&str> = (issue.fixes.iter())
            .flat_map(|fix| fix.commands.iter().map(String::as_str))
            .collect();
        let turns_on = commands.contains(&"foundation ja on");
        assert_eq!(turns_on, fix.is_some(), "{commands:?}");
        kjk.run(vec![foundation(Part::Ja, true)]);
        assert_eq!(found(&kjk).is_empty(), state.is_on());
    }
}

/// A change that pauses a mod says so, also in a dry run, and so does the
/// change that brings the mod back. An AI's change that pauses a mod that
/// saves need waits for the player.
#[test]
fn a_change_lists_the_mods_that_it_pauses() {
    let mods = [
        ("sabers", NEEDS_JA),
        ("hilts", "[requires]\nmods = [\"sabers\"]"),
        ("plain", ""),
    ];
    let kjk = with_mods("pauses", &mods, JediAcademy::On);
    let waiting = json!(["sabers", "hilts"]);
    let asked = |commands: Vec<ModCommand>, dry_run: bool| {
        let request = Request {
            dry_run,
            ..kjk.request(commands)
        };
        serde_json::to_value(kjk.apply(request).expect("answers")).expect("JSON")
    };
    let before = kjk.profile();
    let dry = asked(vec![foundation(Part::Ja, false)], true);
    assert_eq!((&dry["pauses"], &dry["resumes"]), (&waiting, &Value::Null));
    assert_eq!(kjk.profile(), before, "a dry run writes nothing");
    write_save(
        kjk.paths(),
        "000001",
        "tsl",
        10,
        SaveMods::Layers,
        &[("hilts", "f1")],
    );
    let ai = by_ai(&kjk, vec![foundation(Part::Ja, false)]).expect("answers");
    let plan = ai.pending.expect("the change waits for the player");
    assert_eq!(plan.saves_count, Some(1), "{}", plan.message);
    let off = asked(vec![foundation(Part::Ja, false)], false);
    assert_eq!(off["pauses"], waiting);
    let on = asked(vec![foundation(Part::Ja, true)], false);
    assert_eq!((&on["pauses"], &on["resumes"]), (&Value::Null, &waiting));
    // A mod that the player turns off is not paused, and it does not resume.
    asked(vec![foundation(Part::Ja, false)], false);
    let disabled = ["sabers", "hilts"].map(super::mod_manager_m1::disable);
    let gone = asked(disabled.to_vec(), false);
    assert_eq!(
        (&gone["pauses"], &gone["resumes"]),
        (&Value::Null, &Value::Null)
    );
}

/// `jedi_academy.mods` names the mods that need Jedi Academy and the mods
/// that require them. Without Jedi Academy `rival` loads and pauses `third`,
/// but `third` does not need Jedi Academy.
#[test]
fn only_mods_that_need_jedi_academy_wait_for_it() {
    let mods = [
        ("sabers", NEEDS_JA),
        ("hilts", "[requires]\nmods = [\"sabers\"]"),
        ("rival", "[requires]\nconflicts = [\"sabers\"]"),
        ("third", "[requires]\nconflicts = [\"rival\"]"),
    ];
    let kjk = with_mods("ja-waiting", &mods, JediAcademy::On);
    let list = json!({ "op": "list", "id": 1, "game": "tsl" });
    for on in [true, false] {
        kjk.run(vec![foundation(Part::Ja, on)]);
        let answer = serve_with(&kjk.service, std::slice::from_ref(&list)).remove(0);
        let waiting = &answer["result"]["setup"]["jedi_academy"]["mods"];
        assert_eq!(*waiting, json!(["sabers", "hilts"]), "{on}: {answer}");
        let pauses_third = found(&kjk)
            .iter()
            .any(|issue| issue.paused.as_deref() == Some("third"));
        assert_eq!(pauses_third, !on);
    }
}

/// Files that come back can bring back a mod that pauses another one. An
/// AI's change that pauses a mod that saves need waits for the player, also
/// when the change edits no profile.
#[test]
fn a_returning_mod_that_pauses_another_one_waits_for_the_player() {
    let mods = [
        ("alpha", ""),
        ("beta", "[requires]\nconflicts = [\"alpha\"]"),
    ];
    let kjk = with_mods("returns", &mods, JediAcademy::On);
    let paused = || -> Vec<(&'static str, String)> {
        (found(&kjk).into_iter())
            .map(|issue| (issue.code, issue.paused.expect("a pause")))
            .collect()
    };
    let conflict = [("M104", "beta".to_string())];
    assert_eq!(paused(), conflict);
    set_access(&kjk, "allow");
    let files = delete_from_library(&kjk, "alpha");
    assert_eq!(paused(), [("M109", "alpha".to_string())]);
    let layers = SaveMods::Layers;
    write_save(kjk.paths(), "000001", "tsl", 10, layers, &[("beta", "f1")]);
    let again = || add(kjk.download("alpha"));
    let mode = ModCommand::CombatMode {
        mode: Some("advanced".into()),
    };
    for commands in [vec![again()], vec![again(), mode]] {
        let reply = by_ai(&kjk, commands.clone()).expect("answers");
        let plan = reply.pending.expect("the change waits for the player");
        assert_eq!(plan.reason, Reason::SavesNeedMod, "{commands:?}");
        assert_eq!(plan.saves_count, Some(1), "{}", plan.message);
        assert!(
            !files.exists(),
            "nothing changes before the player approves"
        );
    }
    assert_eq!(kjk.run(vec![again()]).restored, ["alpha"]);
    assert_eq!(paused(), conflict);
}

/// The library is the same for every profile, so files that come back through
/// another profile change the active profile too. A plan that waits goes stale
/// when the player edits the active profile. While kjk runs, the reply says
/// that the change applies at the next start.
#[test]
fn files_that_come_back_through_another_profile_change_the_active_one() {
    let mods = [
        ("alpha", ""),
        ("beta", "[requires]\nconflicts = [\"alpha\"]"),
    ];
    let kjk = with_mods("returns-elsewhere", &mods, JediAcademy::On);
    kjk.run(vec![ModCommand::ProfileNew {
        name: "Spare".into(),
        game: "tsl".into(),
        from: None,
    }]);
    set_access(&kjk, "allow");
    let layers = SaveMods::Layers;
    write_save(kjk.paths(), "000001", "tsl", 10, layers, &[("beta", "f1")]);
    delete_from_library(&kjk, "alpha");
    let again = |caller| {
        let request = on_profile(&kjk, "spare", vec![add(kjk.download("alpha"))]);
        kjk.apply(Request { caller, ..request }).expect("answers")
    };
    let plan = again(Caller::Ai).pending;
    let id = plan.expect("the change waits for the player").plan_id;
    assert_eq!(plan_status(&kjk, &id), Status::Waiting);
    kjk.run(vec![foundation(Part::Ja, false)]);
    assert_eq!(plan_status(&kjk, &id), Status::Stale);
    let _running = live::Running::hold(kjk.paths()).expect("takes the running lock");
    assert!(again(Caller::Person).applies_on_next_start);
}

/// Runs a full check that finds nothing. It counts for the profile as it is.
fn full_check(kjk: &Kjk) {
    let target = kjk.request(Vec::new()).target;
    query::issues(&kjk.service, &target, Some(&Found(Vec::new()))).expect("checks");
    assert_eq!(install_check(kjk).0, InstallCheck::Current);
}

/// The stored full check counts only while Jedi Academy is in the state that
/// it had at the check, because other mods load in another state. For a
/// profile without a mod that needs Jedi Academy, the state changes nothing.
#[test]
fn a_full_check_counts_for_one_state_of_jedi_academy() {
    for (mods, depends) in [([("sabers", NEEDS_JA)], true), ([("plain", "")], false)] {
        let mut kjk = with_mods("ja-check", &mods, JediAcademy::On);
        let changed = if depends {
            InstallCheck::Missing
        } else {
            InstallCheck::Current
        };
        full_check(&kjk);
        kjk.run(vec![foundation(Part::Ja, false)]);
        assert_eq!(install_check(&kjk).0, changed, "off, {mods:?}");
        full_check(&kjk);
        kjk.run(vec![foundation(Part::Ja, true)]);
        assert_eq!(install_check(&kjk).0, changed, "on again, {mods:?}");
        full_check(&kjk);
        kjk.service.paths.games = Games::Fixed(Computer {
            installs: Vec::new(),
            jedi_academy: JediAcademy::Missing,
        });
        assert_eq!(install_check(&kjk).0, changed, "missing, {mods:?}");
    }
}

/// A stored full check without a state of Jedi Academy did not read a mod
/// that needs it. The check counts as missing when the profile has such a mod
/// now: the files of the mod came back after the check, or an older version
/// of kjk stored the check.
#[test]
fn a_check_without_a_state_of_jedi_academy_counts_as_missing() {
    for older in [false, true] {
        let kjk = with_mods("ja-no-state", &[("sabers", NEEDS_JA)], JediAcademy::On);
        if older {
            full_check(&kjk);
            edit_json(&kjk.paths().scan("default-tsl"), |scan| {
                let state = (scan.as_object_mut().expect("an object")).remove("jedi_academy");
                assert_eq!(state, Some(json!("on")));
            });
        } else {
            delete_from_library(&kjk, "sabers");
            full_check(&kjk);
            let back = kjk.run(vec![add(kjk.download("sabers"))]);
            assert_eq!(back.restored, ["sabers"]);
        }
        let check = install_check(&kjk).0;
        assert_eq!(check, InstallCheck::Missing, "older: {older}");
        full_check(&kjk);
    }
}

/// Three Steam Workshop items, each with a copy of the same files.
const ITEMS: [u64; 3] = [11, 22, 33];

/// The files that each of [`ITEMS`] has. The game reads each kind in its own
/// way.
const ITEM_FILES: [&str; 4] = [
    "override/who.2da",
    "modules/001ebo.mod",
    "dialog.tlk",
    "streamvoice/who.wav",
];

/// Steam's file that names the account `7` as the one that subscribed to the
/// Workshop items of KOTOR II. Without it, kjk could read the subscriptions
/// of the computer that runs the test.
const SUBSCRIBER: &str =
    r#""AppWorkshop" { "WorkshopItemDetails" { "11" { "subscribedby" "7" } } }"#;

/// KOTOR II in a Steam library below `root`, with the Workshop items `items`
/// and the file `ours.2da` with the text `ours` in its Override folder. The
/// player subscribed to the items in the order of `items`.
fn steam_game(root: &Path, items: &[u64], ours: &str) -> Install {
    let game = root.join("steamapps/common/KOTOR II");
    write_files(
        &game,
        &[
            ("chitin.key", b"KEY V1  "),
            ("dialog.tlk", b"TLK V3.0"),
            ("swkotor2.exe", b"MZ"),
            ("modules/001ebo.rim", b"RIM V1.0"),
            ("Override/ours.2da", ours.as_bytes()),
            ("Override/.DS_Store", b"Finder"),
        ],
    );
    for item in items {
        let folder = root.join(format!("steamapps/workshop/content/208580/{item}"));
        let text = format!("item {item}");
        write_files(&folder, &ITEM_FILES.map(|file| (file, text.as_bytes())));
    }
    // Steam numbers the newest subscription 0.
    let subscribed: String = (items.iter().rev().enumerate())
        .map(|(number, item)| format!(r#""{number}" {{ "publishedfileid" "{item}" }} "#))
        .collect();
    let subscribed = format!(r#""subscribedfiles" {{ {subscribed} }}"#);
    write_files(
        root,
        &[
            (
                "steamapps/workshop/appworkshop_208580.acf",
                SUBSCRIBER.as_bytes(),
            ),
            (
                "userdata/7/ugc/208580_subscriptions.vdf",
                subscribed.as_bytes(),
            ),
        ],
    );
    let mut install = vfs::install_at(Game::Kotor2, &game).expect("a synthetic install");
    install.workshop = true;
    install
}

/// The digest of the game's files that a co-op host compares.
fn world(root: &Path, install: &Install, profile: &Profile) -> [u8; 32] {
    let index = DirIndex::of_install_for(install, profile).expect("reads the game");
    let cache = root.join("fingerprint");
    let _ = std::fs::remove_file(&cache);
    vfs::fingerprint::world_fingerprint(Game::Kotor2, &index, &cache, &mut |_, _| {})
        .expect("hashes the game")
        .world()
        .digest
}

fn ids(items: &[u64]) -> Vec<String> {
    items.iter().map(u64::to_string).collect()
}

/// A stock KOTOR II profile with `workshop_items` and `workshop_off`.
fn arranged(order: &[u64], off: &[u64]) -> Profile {
    let mut profile = Profile::stock("Test", Game::Kotor2);
    profile.foundation.workshop_items = Some(ids(order));
    profile.foundation.workshop_off = Some(ids(off));
    profile
}

/// The profile decides which Workshop items load and in which order. Every
/// kind of file follows it, and so does the digest that a co-op host
/// compares.
#[test]
fn a_profile_arranges_the_workshop_items() {
    let temp = Temp::new("workshop-order");
    let install = steam_game(&temp.0.join("a"), &ITEMS, "ours");
    // The order, the items that are off, and the items that load. An item in
    // neither list loads last, and an ID that is not installed is skipped.
    let cases: [(&[u64], &[u64], &[u64]); 6] = [
        (&[], &[], &[11, 22, 33]),
        (&[33, 11], &[], &[33, 11, 22]),
        (&[], &[22], &[11, 33]),
        (&[33], &[11], &[33, 22]),
        (&[99, 22], &[77], &[22, 11, 33]),
        (&[], &ITEMS, &[]),
    ];
    let mut digests = Vec::new();
    for (order, off, loads) in cases {
        let profile = arranged(order, off);
        let index = DirIndex::of_install_for(&install, &profile).expect("reads the game");
        for file in ITEM_FILES {
            let copies: Vec<u64> = (index.copies(file).iter())
                .filter_map(|copy| copy.item)
                .collect();
            assert_eq!(copies, loads, "{file} with {order:?} and {off:?}");
        }
        digests.push(world(&temp.0, &install, &profile));
        // A player who never subscribed to the items that are off plays the
        // same world.
        let other = temp.0.join(format!("b{}", digests.len()));
        let other = steam_game(&other, loads, "ours");
        let same_order = world(&temp.0, &other, &arranged(loads, &[]));
        assert_eq!(digests.last(), Some(&same_order), "{order:?} and {off:?}");
    }
    let different: std::collections::BTreeSet<_> = digests.iter().collect();
    assert_eq!(different.len(), digests.len());
    // Without the two lists, and with the Workshop off.
    let stock = Profile::stock("Test", Game::Kotor2);
    assert_eq!(world(&temp.0, &install, &stock), digests[0]);
    let mut none = arranged(&[33], &[]);
    (none.layers.iter_mut())
        .filter(|layer| layer.kind == LayerKind::Workshop)
        .for_each(|layer| layer.enabled = false);
    assert_eq!(world(&temp.0, &install, &none), digests[5]);
}

/// Two players whose Override folders differ play the same world when both
/// profiles skip the folder.
#[test]
fn a_skipped_override_folder_is_no_part_of_the_world() {
    let temp = Temp::new("override-off");
    let installs = ["one", "two"].map(|name| steam_game(&temp.0.join(name), &[], name));
    for (on, same) in [(true, false), (false, true)] {
        let mut profile = Profile::stock("Test", Game::Kotor2);
        (profile.layers.iter_mut())
            .filter(|layer| layer.kind == LayerKind::Override)
            .for_each(|layer| layer.enabled = on);
        let [one, two] = (installs.each_ref()).map(|game| world(&temp.0, game, &profile));
        assert_eq!(one == two, same, "Override on: {on}");
        let index = DirIndex::of_install_for(&installs[0], &profile).expect("reads the game");
        assert_eq!(index.get("override/ours.2da").is_some(), on);
    }
}

/// Installs KOTOR II on the computer of `kjk`, with the Workshop items
/// [`ITEMS`] and TSLRCM.
fn install_steam_game(kjk: &mut Kjk) {
    let items = [&ITEMS[..], &[485_537_937]].concat();
    let install = steam_game(&kjk.temp.0.join("steam"), &items, "ours");
    kjk.service.paths.games = Games::Fixed(Computer::with(vec![install]));
}

/// A kjk folder on a computer with [`install_steam_game`].
fn with_steam(name: &str) -> Kjk {
    let mut kjk = kjk(name);
    install_steam_game(&mut kjk);
    kjk
}

/// Turns the Workshop item `item` on or off.
fn workshop_item(item: &str, on: bool) -> ModCommand {
    ModCommand::WorkshopItem {
        item: item.into(),
        on,
    }
}

/// An ID that is not installed is a mistake when kjk finds the game. The
/// player can still turn on an item that the profile has off, because Steam
/// can remove an item after the player turned it off.
#[test]
fn a_workshop_item_that_is_not_installed_is_not_found() {
    let mut kjk = kjk("workshop-missing");
    for (item, on, changes) in [
        ("44", false, true),
        ("55", false, true),
        ("55", true, true),
        ("66", true, false),
    ] {
        let reply = kjk.run(vec![workshop_item(item, on)]);
        assert_eq!(reply.changed, changes, "without the game, {item} {on}");
    }
    install_steam_game(&mut kjk);
    assert!(kjk.run(vec![workshop_item("44", true)]).changed);
    assert_eq!(kjk.profile().foundation.workshop_off, None);
    for on in [true, false] {
        let refused = kjk.send(vec![workshop_item("44", on)], true, None);
        let code = refused.expect_err("refused").code;
        assert_eq!(code, ErrorCode::ModNotFound, "{on}");
    }
}

/// Every way to send a command for the Game setup makes the same change, and
/// a command that asks for what already is changes nothing.
#[test]
fn the_setup_commands_change_the_profile() {
    let kjk = with_steam("setup-commands");
    let mut mcp = Mcp::new(&kjk, None);
    let order = |ids: [u64; 4]| Some(self::ids(&ids));
    let item = workshop_item;
    let before = |item: &str, other: &str| ModCommand::WorkshopMove {
        item: item.into(),
        to: Place::Before(other.into()),
    };
    let after = |item: &str, other: &str| ModCommand::WorkshopMove {
        item: item.into(),
        to: Place::After(other.into()),
    };
    let mode = |mode: Option<&str>| ModCommand::CombatMode {
        mode: mode.map(str::to_string),
    };
    type Lists = (Option<String>, Option<Vec<String>>, Option<Vec<String>>);
    let steps: [(&str, Value, &str, Value, ModCommand, Lists); 7] = [
        (
            "combat-mode classic",
            json!({ "cmd": "combat_mode", "mode": "classic" }),
            "combat_mode",
            json!({ "mode": "classic" }),
            mode(Some("classic")),
            (Some(CLASSIC_MODE.into()), None, None),
        ),
        (
            "combat-mode advanced",
            json!({ "cmd": "combat_mode", "mode": "advanced" }),
            "combat_mode",
            json!({ "mode": "advanced" }),
            mode(Some("advanced")),
            (Some("advanced".into()), None, None),
        ),
        (
            "combat-mode settings",
            json!({ "cmd": "combat_mode" }),
            "combat_mode",
            json!({ "mode": "settings" }),
            mode(None),
            (None, None, None),
        ),
        (
            "workshop off 22",
            json!({ "cmd": "workshop_item", "item": "22", "on": false }),
            "workshop_item",
            json!({ "item": "22", "state": "off" }),
            item("22", false),
            (None, None, Some(ids(&[22]))),
        ),
        (
            "workshop move 33 --before 11",
            json!({ "cmd": "workshop_move", "item": "33", "to": { "before": "11" } }),
            "workshop_move",
            json!({ "item": "33", "place": "before", "other": "11" }),
            before("33", "11"),
            (None, order([33, 11, 22, 485_537_937]), Some(ids(&[22]))),
        ),
        (
            "workshop move 33 --after 22",
            json!({ "cmd": "workshop_move", "item": "33", "to": { "after": "22" } }),
            "workshop_move",
            json!({ "item": "33", "place": "after", "other": "22" }),
            after("33", "22"),
            (None, order([11, 22, 33, 485_537_937]), Some(ids(&[22]))),
        ),
        (
            "workshop on 22",
            json!({ "cmd": "workshop_item", "item": "22", "on": true }),
            "workshop_item",
            json!({ "item": "22", "state": "on" }),
            item("22", true),
            (None, order([11, 22, 33, 485_537_937]), None),
        ),
    ];
    for (line, message, tool, arguments, command, lists) in steps {
        assert_eq!(text::parse(line).expect(line), command);
        let read: ModCommand = serde_json::from_value(message).expect("a command");
        assert_eq!(read, command, "{line}");
        let sent = mcp.call(tool, arguments);
        assert_eq!(sent["structuredContent"]["changed"], true, "{line}: {sent}");
        let rev = store::State::read(kjk.paths()).expect("the state").rev;
        let stored = Revision::read(kjk.paths(), rev).expect("the revision");
        let by_tool: ModCommand =
            serde_json::from_value(stored.commands[0].clone()).expect("a command");
        assert_eq!(by_tool, command, "{line}");
        let found = kjk.profile().foundation;
        assert_eq!(
            (found.combat_mode, found.workshop_items, found.workshop_off),
            lists,
            "{line}"
        );
        assert!(!kjk.run(vec![command]).changed, "{line} again");
    }
    // The first item already loads before the second one, so the profile
    // needs no order of its own.
    let fresh = with_steam("setup-no-change");
    assert!(!fresh.run(vec![before("11", "22")]).changed);
    assert_eq!(fresh.profile().foundation.workshop_items, None);
    // A command that kjk cannot carry out names a stable error.
    for (command, code) in [
        (item("44", false), ErrorCode::ModNotFound),
        (before("44", "11"), ErrorCode::ModNotFound),
        (after("11", "44"), ErrorCode::ModNotFound),
        (item("tslrcm", false), ErrorCode::BadRequest),
        (mode(Some("no mode!")), ErrorCode::BadRequest),
    ] {
        let refused = kjk.send(vec![command.clone()], true, None);
        assert_eq!(refused.expect_err("refused").code, code, "{command:?}");
    }
    for line in [
        "workshop move 11",
        "workshop move 11 --before 22 --after 33",
        "workshop off 11 --before 22",
        "workshop off",
        "combat-mode",
    ] {
        assert!(text::parse(line).is_err(), "{line}");
    }
    // KOTOR reads no Workshop items.
    store::ensure_defaults(kjk.paths(), &[Game::Kotor1]).expect("makes a profile");
    let mut request = kjk.request(vec![item("11", false)]);
    request.target.game = Some("k1".into());
    let refused = kjk.apply(request).expect_err("refused");
    assert_eq!(refused.code, ErrorCode::BadRequest);
}

/// `list` says what the launcher's Game setup shows. The launcher reads these
/// exact names.
#[test]
fn list_answers_the_game_setup() {
    let mut kjk = with_steam("setup-list");
    let steam = kjk.paths().games.now().installs;
    let folder = kjk.download("sabers");
    write_files(
        &folder,
        &[("mod.toml", mod_toml("sabers", NEEDS_JA).as_bytes())],
    );
    kjk.run(vec![add(folder)]);
    let commands = ["workshop off 22", "workshop move 33 --before 11"];
    kjk.run(commands.map(|line| text::parse(line).expect(line)).into());
    let setup = |kjk: &Kjk| {
        let list = json!({ "op": "list", "id": 1, "game": "tsl" });
        serve_with(&kjk.service, &[list])[0]["result"]["setup"].clone()
    };
    let row = |id: &str, on: bool, place: usize| json!({ "id": id, "on": on, "loads": on, "place": place });
    // The title comes from the item's author, so an AI reads it as data.
    let mut tslrcm = row("485537937", true, 4);
    tslrcm["title"] = json!("The_Sith_Lords_Restored_Content_");
    tslrcm["untrusted_metadata"] = json!({
        "untrusted": true,
        "title": "The Sith Lords Restored Content Mod (TSLRCM)",
    });
    let mut expected = json!({
        "game": { "game": "tsl", "installed": true, "combat_mode": null },
        "jedi_academy": {
            "installed": false,
            "on": true,
            "state": "missing",
            "mods": ["sabers"],
        },
        "override": { "on": true, "files": 1 },
        "workshop": {
            "supported": true,
            "on": true,
            "items": [row("33", true, 1), row("11", true, 2), row("22", false, 3), tslrcm],
        },
    });
    assert_eq!(setup(&kjk), expected);
    // Jedi Academy is there now, and the profile turns every part off.
    let mut academy = steam[0].clone();
    academy.game = Game::JediAcademy;
    let installs = steam.into_iter().chain([academy]).collect();
    kjk.service.paths.games = Games::Fixed(Computer::with(installs));
    let mut commands = [Part::Ja, Part::Override, Part::Workshop]
        .map(|part| foundation(part, false))
        .to_vec();
    commands.push(ModCommand::CombatMode {
        mode: Some("ja".into()),
    });
    kjk.run(commands);
    expected["game"]["combat_mode"] = json!("ja");
    expected["jedi_academy"] =
        json!({ "installed": true, "on": false, "state": "off", "mods": ["sabers"] });
    expected["override"]["on"] = json!(false);
    expected["workshop"]["on"] = json!(false);
    for item in expected["workshop"]["items"].as_array_mut().expect("items") {
        item["loads"] = json!(false);
    }
    assert_eq!(setup(&kjk), expected);
}

/// kjk refuses to move the library away from a folder that is not there
/// while profiles use mods from it, and the player can go on without the old
/// files.
#[test]
fn a_missing_library_stays_until_the_player_goes_on_without_it() {
    let kjk = kjk("library-missing");
    let disk = kjk.temp.0.join("disk");
    let hello = json!({ "op": "hello", "id": 0, "client": "launcher", "actor": "You" });
    let ask = |message: Value| serve_with(&kjk.service, &[hello.clone(), message])[1].clone();
    // Before the first mod there is no library, and nothing to lose.
    assert_eq!(
        ask(json!({ "op": "folders", "id": 1 }))["result"]["library_exists"],
        false
    );
    change_folders(&kjk, Caller::Person, move_to(&disk))
        .0
        .expect("moves a library without mods");
    kjk.add("alpha");
    assert_eq!(
        ask(json!({ "op": "folders", "id": 1 }))["result"]["library_exists"],
        true
    );
    let away = kjk.temp.0.join("unplugged");
    std::fs::rename(&disk, &away).expect("the disk goes away");
    let before = kjk.profile();
    let to = kjk.temp.0.join("new");
    let missing = [false, true].map(|empty| {
        if empty {
            std::fs::create_dir_all(&disk).expect("an empty mount point");
        }
        let refused = change_folders(&kjk, Caller::Person, move_to(&to)).0;
        let refused = refused.expect_err("refused");
        assert_eq!(refused.code, ErrorCode::LibraryMissing);
        assert!(!to.exists() && kjk.profile() == before, "nothing changed");
        refused.message.to_string()
    });
    let folder = disk.display();
    let users = "and the profile default-tsl uses mods from it. The library stays where it is.";
    assert_eq!(
        missing,
        [
            format!("kjk cannot find the library folder {folder}, {users}"),
            format!("The library folder {folder} is empty, {users}"),
        ]
    );
    let request = json!({ "op": "folders", "id": 1, "library": to });
    assert_eq!(ask(request.clone())["error_code"], "LIBRARY_MISSING");
    let mut go_on = request;
    go_on["without_old_files"] = json!(true);
    let moved = ask(go_on);
    assert_eq!(moved["ok"], true, "{moved}");
    assert_eq!(moved["result"]["moved"]["profiles"], json!(["default-tsl"]));
    assert_eq!(folders::Folders::read(kjk.paths()).library, to);
    // The mod is paused until the player adds it again.
    let rev = store::State::read(kjk.paths()).expect("the state").rev;
    let codes: Vec<&str> = found(&kjk).iter().map(|issue| issue.code).collect();
    assert_eq!(codes, ["M109"]);
    let added = kjk.add("alpha");
    assert!(added.changed && found(&kjk).is_empty(), "{added:?}");
    assert_eq!(
        (added.restored, added.resumes),
        (vec!["alpha".into()], vec!["alpha".into()])
    );
    // The profile names the same files as before, so there is no revision.
    assert_eq!(added.rev, rev);
    assert!(!kjk.add("alpha").changed);
}

#[cfg(feature = "rig")]
pub(crate) mod game {
    use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

    use bevy_ecs::world::World;
    use fmt_odyssey::twoda::TwoDa;
    use kjk_game::installs;
    use kjk_game::lobby_host::host_has_jedi_academy;
    use kjk_game::play::{self, Options};
    use kjk_game::profile::LoadedProfile;
    use kjk_game::profile_mode::{ProfileMode, finish_saves};
    use kjk_game::screens;
    use kjk_game::session_flow::{RunContext, play_menu_profiles};
    use kjk_game::settings::Settings;
    use kjk_game::ui_view::Ui;
    use sim::combat::saber::SaberRules;
    use ui::assets::GuiAssets;
    use ui::screen::Stack;
    use ui::vm::ViewModel;

    use super::super::mod_manager_m1::game_profiles::{discovery, empty_chitin_key};
    use super::*;

    /// A profile of KOTOR II with the mod folders `mods` in `root`.
    pub(crate) fn profile(
        root: &Path,
        mods: &[(&str, &str)],
        jedi_academy: Option<bool>,
    ) -> Profile {
        profile_of(Game::Kotor2, root, mods, jedi_academy)
    }

    /// A profile of `game` with the mod folders `mods` in `root`.
    fn profile_of(
        game: Game,
        root: &Path,
        mods: &[(&str, &str)],
        jedi_academy: Option<bool>,
    ) -> Profile {
        let mut profile = Profile::stock("Test", game);
        profile.foundation.jedi_academy = jedi_academy;
        for (id, rest) in mods {
            let toml = mod_toml(&format!("{}:{id}", game.key()), rest);
            write_files(&root.join(id), &[("mod.toml", toml.as_bytes())]);
            profile.layers.push(vfs::profile::ProfileLayer {
                name: (*id).into(),
                kind: LayerKind::ModFolder,
                path: Some(PathBuf::from(id)),
                namespace: None,
                enabled: true,
                hidden_files: Vec::new(),
            });
        }
        profile
    }

    /// The code and the text of each pause, and the mods that load.
    fn paused(loaded: &LoadedProfile) -> (Vec<(&str, &str)>, Vec<&str>) {
        let pauses = (loaded.paused.iter())
            .map(|pause| (pause.code, pause.message.as_str()))
            .collect();
        let mods = (loaded.solved_mods.iter())
            .map(|solved| solved.manifest.id.as_str())
            .collect();
        (pauses, mods)
    }

    /// The game pauses the same mods as the mod manager reports, and a
    /// session with Jedi Academy loads them again.
    #[test]
    fn the_game_and_the_mod_manager_pause_the_same_mods() {
        approved_tests::init_stage_plugins();
        let fixed = replaces_combat(false);
        let mods = [
            ("sabers", JA_ASSETS),
            ("hilts", "[requires]\nmods = [\"sabers\"]"),
            ("one", fixed.as_str()),
            ("two", fixed.as_str()),
        ];
        let kjk = with_mods("game-and-manager", &mods, JediAcademy::On);
        kjk.run(vec![foundation(Part::Ja, false)]);
        let file = kjk.paths().profile("default-tsl");
        let loaded = LoadedProfile::from_file_here(&file, JediAcademy::On).expect("loads");
        let (pauses, loads) = paused(&loaded);
        let mut in_game: Vec<_> = (loaded.paused.iter())
            .map(|pause| (pause.code, pause.layer.clone()))
            .collect();
        let mut in_manager: Vec<_> = (found(&kjk).into_iter())
            .map(|issue| (issue.code, issue.paused))
            .collect();
        in_game.sort();
        in_manager.sort();
        assert_eq!(in_game, in_manager);
        assert_eq!(pauses.len(), 3, "{pauses:?}");
        assert_eq!(loads, ["one"]);
        assert!(loaded.turns_off_jedi_academy());
        // A guest whose host has Jedi Academy plays the same mods with it.
        let with = Arc::new(loaded).with_jedi_academy(JediAcademy::On);
        let with = with.expect("solves the mods again");
        assert_eq!(paused(&with).1, ["sabers", "hilts", "one"]);
        assert!(with.turns_off_jedi_academy());
    }

    /// What starts the proving ground with `profile`.
    pub(crate) fn options(profile: Arc<LoadedProfile>) -> Options<'static> {
        Options {
            aim: None,
            stage: "course",
            arrive: None,
            bodies: play::bodies("", "").expect("the bodies"),
            moves: None,
            camera: None,
            quirks: false,
            trace: None,
            hostile: &[],
            allies: &[],
            seats: 1,
            sheet: sim::combat::Sheet::dev_soldier(),
            guests: sim::Guests::Avatars,
            sim_blades: false,
            replay: None,
            seat: 0,
            globals: &[],
            quests: &[],
            scripts: &[],
            followers: &[],
            gold: None,
            xp: None,
            items: &[],
            equip: &[],
            talk: None,
            at: None,
            party: &[],
            save: None,
            inexact: None,
            story: None,
            made: None,
            profile: Some(profile),
            bake: None,
            combat_modes: approved_tests::combat_modes(),
            force_stand_in: false,
            pcs: None,
        }
    }

    /// A computer with a folder for Jedi Academy that has no archives in it.
    /// Whatever reads Jedi Academy's files there fails.
    pub(crate) fn empty_jedi_academy(temp: &Temp) -> vfs::Discovery {
        let root = temp.0.join("ja");
        vfs::Discovery {
            installs: vec![vfs::Install {
                game: Game::JediAcademy,
                root: root.clone(),
                data_root: root,
                source: vfs::Source::Env(Game::JediAcademy.env_var()),
                store: vfs::Store::Unknown,
                markers: Vec::new(),
                workshop: false,
                ja_mod: None,
            }],
            refusals: Vec::new(),
        }
    }

    /// `jedi_academy = false` starts a session on the stand-ins, without the
    /// mod that needs Jedi Academy, although Jedi Academy is installed. Only
    /// a session with it reads Jedi Academy's files.
    #[test]
    fn a_profile_without_jedi_academy_never_reads_it() {
        approved_tests::init_stage_plugins();
        let temp = Temp::new("ja-off");
        let discovery = empty_jedi_academy(&temp);
        for (on, reads) in [(Some(false), false), (Some(true), true), (None, true)] {
            let profile = profile(&temp.0, &[("sabers", JA_ASSETS)], on);
            let here = JediAcademy::On;
            let loaded = LoadedProfile::from_profile_here(profile, Some(&temp.0), here);
            let loaded = Arc::new(loaded.expect("loads the profile"));
            let (_, loads) = paused(&loaded);
            assert_eq!(loads.is_empty(), !reads, "{on:?}");
            // A lobby of the profile opens as one with or without it.
            let hosts = host_has_jedi_academy(&discovery, Some(&loaded));
            assert_eq!(hosts, reads, "{on:?}");
            let refused = play::load(&discovery, &options(loaded)).err();
            assert_eq!(refused.is_some(), reads, "{on:?}: {refused:?}");
        }
    }

    /// `--profile` takes the file of a profile, or the short name of one of
    /// the mod manager's profiles. The run keeps the file in both cases, so
    /// that the game can store the player's combat mode in the profile.
    #[test]
    fn a_profile_named_on_the_command_line_keeps_its_file() {
        approved_tests::init_stage_plugins();
        let kjk = kjk("flag-file");
        kjk.run(vec![
            ModCommand::CombatMode {
                mode: Some("advanced".into()),
            },
            ModCommand::ProfileCopy {
                from: "default-tsl".into(),
                name: "Flag profile".into(),
            },
        ]);
        let file = kjk.paths().profile("flag-profile");
        for named in [Path::new("flag-profile"), &file] {
            let found = LoadedProfile::from_flag(named, Some(kjk.paths()), JediAcademy::On);
            let found = found.expect("loads the profile");
            assert_eq!(found.0, file, "{}", named.display());
            let run = RunContext {
                profile: Some(found),
                ..RunContext::default()
            };
            let mode = run.profile_mode(Some(Game::Kotor2)).expect("a mode");
            assert_eq!(mode.file.as_ref(), Some(&file));
            let mut settings = Settings::load_from(Some(kjk.temp.0.join("settings.json")));
            let next = if named.is_absolute() {
                "ja"
            } else {
                CLASSIC_MODE
            };
            assert!(settings.follow(Some(mode)));
            settings.apply("game.combat_mode", next);
            finish_saves();
            let stored = Profile::from_file(&file).expect("reads the profile");
            assert_eq!(stored.foundation.combat_mode.as_deref(), Some(next));
        }
    }

    /// The right to change the profiles that the games play now. The whole
    /// program has one list of them (`installs::play_profiles`), so one test
    /// at a time changes it. The list is empty again when the test ends.
    struct Played {
        _turn: MutexGuard<'static, ()>,
    }

    impl Played {
        fn take() -> Played {
            static TURN: Mutex<()> = Mutex::new(());
            Played {
                _turn: TURN.lock().unwrap_or_else(PoisonError::into_inner),
            }
        }
    }

    impl Drop for Played {
        fn drop(&mut self) {
            installs::play_profiles(Vec::new());
            installs::keep_beside(Vec::new());
        }
    }

    /// The main menu of `game`, without a profile.
    fn menu(discovery: &vfs::Discovery, game: Game) -> Ui {
        let install = installs::open(discovery, game).expect("opens the game");
        let base = install.base().expect("the game's files").clone();
        let assets = GuiAssets::with(game, install.index.clone(), base);
        let assets = screens::skinned(assets, discovery).expect("the screens");
        let stack = Stack::new(ui::screens::open);
        Ui::new(stack, Some(assets), ViewModel::default(), true)
    }

    /// The game that the screens of `ui` show, and whether they have a
    /// profile's files.
    fn shown(ui: &Ui) -> (Game, bool) {
        let assets = ui.assets.as_ref().expect("the screens");
        assert_eq!(ui.vm.session.campaign, Some(assets.game));
        (assets.game, assets.has_active_profile())
    }

    /// A profile of `game` with one mod, whose files are below `root`.
    fn with_one_mod(root: &Path, game: Game) -> Arc<LoadedProfile> {
        let root = root.join(format!("{}-mods", game.key()));
        let profile = profile_of(game, &root, &[("look", "")], None);
        let loaded = LoadedProfile::from_profile_here(profile, Some(&root), JediAcademy::On);
        Arc::new(loaded.expect("loads the profile"))
    }

    /// Second review, finding 3: a session plays its own profile alone, or no
    /// profile. Back on the main menu, both games play the profiles that the
    /// run started with, and the screens read their files.
    #[test]
    fn the_main_menu_plays_the_profiles_of_the_start_again() {
        approved_tests::init_stage_plugins();
        let _played = Played::take();
        let temp = Temp::new("menu-again");
        let find = || discovery(&temp);
        let games = [Game::Kotor1, Game::Kotor2];
        let profiles = games.map(|game| with_one_mod(&temp.0, game));
        for session in [Vec::new(), vec![Arc::clone(&profiles[1])]] {
            let mut world = World::new();
            world.insert_resource(menu(&find(), Game::Kotor2));
            world.insert_resource(RunContext {
                active: (profiles.iter())
                    .map(|loaded| (PathBuf::from("a file"), Arc::clone(loaded)))
                    .collect(),
                ..RunContext::default()
            });
            installs::play_profiles(session);
            play_menu_profiles(&mut world, &find);
            let mut ui = world.resource_mut::<Ui>();
            assert_eq!(shown(&ui), (Game::Kotor2, true));
            for (game, loaded) in games.iter().zip(&profiles) {
                let played = installs::played(*game).expect("a profile");
                assert!(Arc::ptr_eq(&played, loaded));
                screens::set_campaign_of(&mut ui, &find, *game);
                assert_eq!(shown(&ui), (*game, true));
            }
        }
    }

    /// Second review, finding 5: a profile that does not open never keeps the
    /// main menu from the other game. The menu then shows the game without
    /// the profile.
    #[test]
    fn a_broken_profile_never_blocks_the_change_of_game() {
        approved_tests::init_stage_plugins();
        let _played = Played::take();
        let temp = Temp::new("menu-broken");
        let find = || discovery(&temp);
        let games = [Game::Kotor1, Game::Kotor2];
        for broken in games {
            let profiles = games.map(|game| with_one_mod(&temp.0, game));
            let files = temp.0.join(format!("{}-mods", broken.key()));
            std::fs::remove_dir_all(files).expect("deletes the mod");
            installs::play_profiles(profiles.to_vec());
            let mut ui = menu(&find(), Game::Kotor1);
            for game in [Game::Kotor2, Game::Kotor1, Game::Kotor2] {
                screens::set_campaign_of(&mut ui, &find, game);
                assert_eq!(shown(&ui), (game, game != broken), "{broken:?}");
            }
        }
    }

    /// The main menu, the music and the movies open the files of the profile
    /// that the game plays now.
    #[test]
    fn the_readers_outside_a_session_open_the_profile_that_plays() {
        approved_tests::init_stage_plugins();
        let _played = Played::take();
        let temp = Temp::new("played");
        let discovery = discovery(&temp);
        write_files(&temp.0.join("tsl"), &[("Override/ours.2da", b"ours")]);
        let with_override = |on: bool| {
            let mut profile = profile(&temp.0, &[("look", "")], None);
            (profile.layers.iter_mut())
                .filter(|layer| layer.kind == LayerKind::Override)
                .for_each(|layer| layer.enabled = on);
            let loaded = LoadedProfile::from_profile_here(profile, Some(&temp.0), JediAcademy::On);
            Arc::new(loaded.expect("loads the profile"))
        };
        for (played, reads) in [
            (Vec::new(), true),
            (vec![with_override(false)], false),
            (vec![with_override(true)], true),
        ] {
            installs::play_profiles(played);
            for (game, reads) in [(Game::Kotor2, reads), (Game::Kotor1, false)] {
                let install = installs::open_played(&discovery, game).expect("opens the game");
                let found = install.index.get("override/ours.2da").is_some();
                assert_eq!(found, reads, "{}", game.key());
            }
        }
    }

    /// A table with `columns` and `rows`.
    fn table<const N: usize>(columns: [&str; N], rows: &[[&str; N]]) -> Vec<u8> {
        let texts = |texts: &[&str; N]| texts.map(|text| text.as_bytes().to_vec()).to_vec();
        TwoDa {
            columns: texts(&columns),
            row_labels: (0..rows.len())
                .map(|row| row.to_string().into_bytes())
                .collect(),
            cells: rows.iter().map(texts).collect(),
            column_separator: b'\t',
            row_separator: b'\t',
        }
        .write()
    }

    /// A `spells.2da` with the power `shared`, whose impact script is
    /// `script`.
    fn spells(script: &str) -> Vec<u8> {
        table(
            ["label", "impactscript", "forcepoints"],
            &[["shared", script, "1"]],
        )
    }

    /// A `feat.2da` with KOTOR's own rows, and with the feat `lent` after
    /// them when there is one.
    fn feats(lent: Option<&str>) -> Vec<u8> {
        let own: Vec<String> = (0..rules::rows::Table::Feats.kotor1_rows())
            .map(|row| format!("OWN_{row}"))
            .collect();
        let rows: Vec<[&str; 4]> = (own.iter().map(String::as_str))
            .chain(lent)
            .map(|label| [label, "5", "ip_feat", "0"])
            .collect();
        table(["label", "name", "icon", "one_list"], &rows)
    }

    /// KOTOR 2 lends feats to KOTOR, and a co-op host compares them. Only the
    /// Workshop items that KOTOR 2's profile has on change them. A player who
    /// turned an item off is then the same as a player without the item.
    #[test]
    fn only_the_items_that_are_on_change_what_kotor_2_lends() {
        approved_tests::init_stage_plugins();
        let _played = Played::take();
        let temp = Temp::new("lent-items");
        let mut kotor = discovery(&temp).installs;
        kotor.retain(|install| install.game == Game::Kotor1);
        write_files(
            &kotor[0].root,
            &[
                ("Override/feat.2da", &feats(None)),
                (
                    "Override/classes.2da",
                    &table(["label", "featstable"], &[["Soldier", "one"]]),
                ),
                (
                    "Override/skills.2da",
                    &table(["label", "one_class"], &[["Repair", "1"]]),
                ),
            ],
        );
        let computer = |name: &str, items: &[u64]| {
            let steam = temp.0.join(name);
            let game = steam_game(&steam, items, "ours");
            let key = empty_chitin_key();
            let own = feats(Some("FEAT_OF_KOTOR_2"));
            write_files(
                &game.root,
                &[("chitin.key", &key), ("Override/feat.2da", &own)],
            );
            for item in items {
                let folder = steam.join(format!("steamapps/workshop/content/208580/{item}"));
                std::fs::remove_file(folder.join("dialog.tlk")).expect("removes the texts");
                let lent = feats(Some(&format!("FEAT_OF_ITEM_{item}")));
                write_files(&folder, &[("override/feat.2da", &lent)]);
            }
            vfs::Discovery {
                installs: vec![kotor[0].clone(), game],
                refusals: Vec::new(),
            }
        };
        let lent = |discovery: &vfs::Discovery| {
            let install = installs::open(discovery, Game::Kotor1).expect("opens KOTOR");
            let resolver = install.resolver(None).expect("reads KOTOR");
            resolver.lent_digest().expect("KOTOR 2 lends its feat")
        };
        let with_off = |off: &[u64]| {
            let profile = arranged(&[], off);
            let loaded = LoadedProfile::from_profile_here(profile, None, JediAcademy::On);
            Arc::new(loaded.expect("loads the profile"))
        };
        let without = lent(&computer("without", &[]));
        let subscribed = computer("subscribed", &ITEMS[..1]);
        assert_ne!(
            lent(&subscribed),
            without,
            "an item without a profile is on"
        );
        for (off, same) in [(&ITEMS[..1], true), (&ITEMS[1..2], false)] {
            let profile = with_off(off);
            // The run plays KOTOR 2's profile, or it plays another profile
            // and KOTOR 2's own is active beside it.
            for (run, beside) in [
                (vec![profile.clone()], Vec::new()),
                (Vec::new(), vec![profile]),
            ] {
                installs::play_profiles(run);
                installs::keep_beside(beside);
                assert_eq!(lent(&subscribed) == without, same, "off: {off:?}");
                // A session of KOTOR leaves KOTOR 2's profile as it is.
                installs::play_session(Some(Game::Kotor1), None);
                let session = lent(&subscribed) == without;
                assert_eq!(session, same, "off in a session: {off:?}");
            }
        }
    }

    /// `kjk mod check` reads the tables of the Workshop items that the
    /// profile has on. Only item 22 names an impact script that no file has.
    #[test]
    fn a_profile_check_reads_only_the_items_that_are_on() {
        use kjk::cli_mod::{OutputFormat, exec_check_with_discovery};
        approved_tests::init_stage_plugins();
        let temp = Temp::new("check-items");
        let steam = temp.0.join("steam");
        let game = steam_game(&steam, &ITEMS[..2], "ours");
        write_files(&game.root, &[("chitin.key", &empty_chitin_key())]);
        for (item, script) in [(11, "****"), (22, "k_gone")] {
            let folder = steam.join(format!("steamapps/workshop/content/208580/{item}"));
            std::fs::remove_file(folder.join("dialog.tlk")).expect("removes the texts");
            write_files(&folder, &[("override/spells.2da", &spells(script))]);
        }
        let discovery = vfs::Discovery {
            installs: vec![game],
            refusals: Vec::new(),
        };
        let mut profile = profile(
            &temp.0,
            &[("power", "[capabilities]\nrecords = true")],
            None,
        );
        write_files(
            &temp.0.join("power"),
            &[(
                "records/shared.rec.toml",
                b"record = \"tsl:2da/spells/shared\"\n[fields]\nforcepoints = \"9\"\n",
            )],
        );
        for (off, warns) in [("11", true), ("22", false)] {
            profile.foundation.workshop_off = Some(vec![off.into()]);
            let file = temp.0.join("check.toml");
            std::fs::write(&file, profile.to_toml()).expect("writes the profile");
            let (_, report) =
                exec_check_with_discovery(&file, OutputFormat::Json, false, &discovery);
            let read: Value = serde_json::from_str(&report).expect("JSON");
            assert!(!read["scripts_compiled"].is_null(), "{report}");
            assert_eq!(report.contains("k_gone"), warns, "without {off}: {report}");
        }
    }

    /// The combat mode of a profile comes before the one of `settings.json`.
    /// A change in the game's options goes to the profile, and
    /// `settings.json` keeps its own mode.
    #[test]
    fn the_options_change_the_combat_mode_of_the_profile() {
        const MODE: &str = "game.combat_mode";
        const RULES: &str = "game.saber_rules";
        let temp = Temp::new("profile-mode");
        let file = temp.0.join("test.toml");
        let settings_file = temp.0.join("settings.json");
        let mut settings = Settings::load_from(Some(settings_file.clone()));
        settings.apply(MODE, "ja");
        settings.apply(RULES, "ja");
        let shown = |settings: &Settings| {
            let mut shown = settings.values_shown();
            (
                shown.remove(MODE),
                shown.remove(RULES),
                settings.saber_rules(),
            )
        };
        let stored = || {
            let stored = Settings::load_from(Some(settings_file.clone()));
            let key = |key: &str| stored.value(key).map(str::to_string);
            (key(MODE), key(RULES))
        };
        let in_profile = || {
            finish_saves();
            let profile = Profile::from_file(&file).expect("reads the profile");
            profile.foundation.combat_mode
        };
        let named = |name: &str| Some(name.to_string());
        let ja = (named("ja"), named("ja"));
        let mut profile = Profile::stock("Test", Game::Kotor2);
        profile.foundation.combat_mode = named(CLASSIC_MODE);
        std::fs::write(&file, profile.to_toml()).expect("writes the profile");
        let mode = ProfileMode::of(&profile).expect("the profile has a mode");
        assert!(settings.follow(Some(ProfileMode {
            file: Some(file.clone()),
            ..mode
        })));
        // A mod's mode has no saber rules of its own.
        assert_eq!(
            shown(&settings),
            (named(CLASSIC_MODE), named("ja"), SaberRules::Ja)
        );
        // The Combat Mode page sends the mode and then the saber rules.
        settings.apply(MODE, "advanced");
        settings.apply(RULES, "advanced");
        assert_eq!(
            shown(&settings),
            (
                named("advanced"),
                named("advanced"),
                SaberRules::DuelAdvanced
            )
        );
        assert_eq!((in_profile(), stored()), (named("advanced"), ja.clone()));
        // Without a mode in the profile, everything goes to `settings.json`.
        assert!(settings.follow(None));
        assert_eq!(shown(&settings).0, named("ja"));
        settings.apply(MODE, CLASSIC_MODE);
        assert_eq!(in_profile(), named("advanced"));
        assert_eq!(stored(), (named(CLASSIC_MODE), named("ja")));
    }

    /// A profile that only chooses a combat mode or turns Jedi Academy off
    /// loads the same files as the game alone. The simulation, a save and a
    /// co-op host see no difference.
    #[test]
    fn a_combat_mode_is_no_part_of_the_games_files() {
        type Edit = fn(&mut Profile);
        approved_tests::init_stage_plugins();
        let temp = Temp::new("mode-digests");
        let discovery = discovery(&temp);
        let opened = std::cell::Cell::new(0);
        let digests = |edit: Edit| {
            let mut profile = Profile::stock("Test", Game::Kotor2);
            edit(&mut profile);
            let here = JediAcademy::On;
            let loaded = LoadedProfile::from_profile_here(profile, Some(&temp.0), here);
            let loaded = loaded.expect("loads");
            // kjk keeps an opened install for every profile that loads the
            // same files. With a store of its own, each profile here opens
            // the game again.
            opened.set(opened.get() + 1);
            let patches = temp.0.join(format!("patches-{}", opened.get()));
            let patches = ::store::Store::at(patches);
            let install = kjk_game::installs::open_with_profile_in_store(
                &discovery,
                Game::Kotor2,
                &loaded,
                None,
                &patches,
            )
            .expect("opens the install");
            (
                install.sim_profile_digest(),
                install.full_profile_digest(),
                install.fast_world_digest(),
                loaded.saved_layers.len(),
            )
        };
        let stock = digests(|_| ());
        assert_eq!((stock.0, stock.1), (None, None));
        let edits: [(Edit, bool); 4] = [
            (|p| p.foundation.combat_mode = Some("classic".into()), true),
            (|p| p.foundation.jedi_academy = Some(false), true),
            (|p| p.foundation.workshop_off = Some(Vec::new()), true),
            (
                |p| p.foundation.workshop_off = Some(vec!["11".into()]),
                false,
            ),
        ];
        for (at, (edit, same)) in edits.into_iter().enumerate() {
            let found = digests(edit);
            assert_eq!(found == stock, same, "edit {at}");
            assert_eq!(found.0, None, "edit {at}");
            // kjk loads such a profile, because it is not the stock one.
            let mut profile = Profile::stock("Test", Game::Kotor2);
            edit(&mut profile);
            assert!(!profile.is_stock_equivalent(), "edit {at}");
            assert_eq!(profile.loads_stock_files(), same, "edit {at}");
        }
    }
}
