//! Phase B of the Classic mode rework: a mode mod's capabilities.
//!
//! A mode mod lists the engine stages it replaces in `[sim].replaces` and
//! the parts of the client it provides in `[client].provides`. The engine
//! checks these capabilities (`sim::hooks::ModeCaps`) to know which of its
//! own parts to turn off while a mode is on. It never checks the Classic
//! mod's id. The change does not alter what the game does.

use std::path::Path;

use record::{ClientCapability, ModManifest, SimStageKey, SolvedMod};
use sim::ActiveSimModes;
use sim::hooks::{ModeCaps, SimModeSpec};
use ui::bus::{BusValue, MODE_ACTIVE_KEY};
use ui::screens::hud;
use ui::vm::ViewModel;

/// The Classic KOTOR mode's id, which both of its packages declare.
const CLASSIC: &str = "kjk.kotor.classic_rtwp";

/// The Classic mode's two packages, for TSL and for K1.
const CLASSIC_PACKAGES: [&str; 2] = ["mods/kotor-classic-rtwp", "mods/kotor-classic-rtwp-k1"];

/// A `mod.toml` named `id` with a `[sim]` section that replaces `replaces`,
/// and a `[client]` section that provides `provides` when it is not empty.
fn toml(id: &str, replaces: &str, provides: &str, switchable: bool) -> String {
    let client = if provides.is_empty() {
        String::new()
    } else {
        format!("\n[client]\nprovides = [{provides}]\n")
    };
    format!(
        "[mod]\nid = \"{id}\"\nname = \"{id}\"\nversion = \"0.1.0\"\ngame = \"tsl\"\nengine_api = \"0.3\"\n\n[capabilities]\nsim_replace = true\n\n[sim]\nreplaces = [{replaces}]\nswitchable = {switchable}\n{client}"
    )
}

fn solved(manifest: ModManifest, root: &Path) -> SolvedMod {
    SolvedMod {
        manifest,
        root: root.to_path_buf(),
        profile_index: None,
    }
}

fn sim_mod(id: &str, replaces: &str, provides: &str, switchable: bool) -> SolvedMod {
    let manifest = ModManifest::from_toml(&toml(id, replaces, provides, switchable))
        .unwrap_or_else(|error| panic!("{id}: {error}"));
    solved(manifest, Path::new("."))
}

/// The sim mode specs of `mods`, as a profile with only these mods builds
/// them.
fn specs(mods: &[SolvedMod]) -> Result<Vec<SimModeSpec>, String> {
    session::mod_hooks::resolve_sim_modes(mods, &record::sim_mod_indices(mods))
}

/// Both packages of the real Classic mode, each as a profile with only that
/// package loads it.
fn classic_packages() -> Vec<(&'static str, SolvedMod)> {
    CLASSIC_PACKAGES
        .iter()
        .map(|package| {
            let root = approved_tests::workspace().join(package);
            let manifest = ModManifest::from_file(&root.join("mod.toml"))
                .unwrap_or_else(|error| panic!("{package}: {error}"));
            (*package, solved(manifest, &root))
        })
        .collect()
}

/// Every new capability name parses. An unknown name, a client part on a
/// mod that cannot be turned off, and KOTOR's HUD without the combat
/// actions are each refused with a message that names the mistake.
#[test]
fn every_capability_name_parses_and_mistakes_are_refused() {
    let parsed = sim_mod(
        "everything",
        "\"combat.action\", \"decide.combat_ai\", \"force.cast\", \"rules.kotor\", \"items.combat\"",
        "\"cursor.free\", \"ui.kotor_hud\", \"camera.kotor_rig\", \"input.kotor_controls\"",
        true,
    );
    let sim = parsed.manifest.sim.as_ref().expect("a [sim] section");
    assert_eq!(
        sim.replaces,
        SimStageKey::ALL.to_vec(),
        "every engine stage name parses"
    );
    assert_eq!(
        parsed.manifest.client_provides,
        ClientCapability::ALL.to_vec(),
        "every client part name parses, sorted"
    );
    for (caps, name) in ModeCaps::NAMED {
        assert_eq!(ModeCaps::named(name), Some(caps), "{name}");
    }

    let refused = [
        ("\"combat.dance\"", "", true, "unknown stage"),
        (
            "\"combat.action\"",
            "\"ui.kotor_radio\"",
            true,
            "unknown capability",
        ),
        (
            "\"combat.action\"",
            "\"cursor.free\", \"cursor.free\"",
            true,
            "twice",
        ),
        (
            "\"combat.action\"",
            "\"cursor.free\"",
            false,
            "switchable = true",
        ),
        (
            "\"decide.combat_ai\"",
            "\"ui.kotor_hud\"",
            true,
            "needs `[sim].replaces` to name \"combat.action\"",
        ),
    ];
    for (replaces, provides, switchable, wanted) in refused {
        let body = toml("mistake", replaces, provides, switchable);
        let error = ModManifest::from_toml(&body).expect_err(&body);
        assert!(error.contains(wanted), "{body}: {error}");
    }
    let unknown_section = format!(
        "{}\n[client]\nprovides = []\nshows = 1\n",
        toml("mistake", "\"combat.action\"", "", true)
    );
    let error = ModManifest::from_toml(&unknown_section).expect_err("an unknown key");
    assert!(error.contains("unknown key `shows`"), "{error}");
}

/// Two mods that are always active and share a capability are refused, and
/// so are a switchable mod and a mod that is always active. Two switchable
/// mods may share one, client parts included. Turning one on then turns the
/// other off.
#[test]
fn two_mods_with_the_same_capability_are_refused_unless_both_switch() {
    let force = "\"force.cast\"";
    let action = "\"combat.action\"";
    for (blitz, tactics, wanted) in [
        ((force, false), (force, false), Some("\"force.cast\"")),
        ((force, true), (force, false), Some("\"force.cast\"")),
        ((action, false), (force, false), None),
        ((force, true), (force, true), None),
    ] {
        let mods = [
            sim_mod("blitz", blitz.0, "", blitz.1),
            sim_mod("tactics", tactics.0, "", tactics.1),
        ];
        let resolved = session::mod_hooks::resolve_inputs(&mods);
        match wanted {
            Some(shared) => {
                let error = resolved.expect_err("two owners of one capability");
                assert!(
                    error.contains("blitz") && error.contains("tactics") && error.contains(shared),
                    "{error}"
                );
            }
            None => {
                resolved.expect("no capability has two owners");
            }
        }
    }

    let cursor = [
        sim_mod("blitz", "\"combat.action\"", "\"cursor.free\"", true),
        sim_mod("tactics", "\"decide.combat_ai\"", "\"cursor.free\"", true),
    ];
    let shared = specs(&cursor).expect("two switchable mods may share a client part");
    assert!(
        shared[0].overlaps(&shared[1]),
        "two modes that both provide a free pointer turn each other off"
    );
    let apart = [
        sim_mod("blitz", "\"combat.action\"", "", true),
        sim_mod("tactics", "\"decide.combat_ai\"", "\"cursor.free\"", true),
    ];
    let apart = specs(&apart).expect("two modes with nothing in common");
    assert!(
        !apart[0].overlaps(&apart[1]),
        "two modes with nothing in common can be on together"
    );
}

/// Both Classic packages replace the five engine stages and provide the
/// four client parts. With the mode on, the sim replaces the combat actions
/// and the combat AI as it did before. With it off, it replaces nothing.
#[test]
fn the_classic_mode_replaces_every_capability_only_while_on() {
    for (package, classic) in classic_packages() {
        assert_eq!(classic.manifest.id, CLASSIC, "{package}");
        let specs = specs(std::slice::from_ref(&classic)).expect(package);
        let [spec] = specs.as_slice() else {
            panic!("{package}: one sim mode, got {specs:?}");
        };
        assert!(spec.switchable, "{package} can be turned on and off");
        for (caps, name) in ModeCaps::NAMED {
            assert!(spec.caps.contains(caps), "{package} lists {name}");
        }
        assert!(spec.combat_action() && spec.combat_ai(), "{package}");

        let on = ActiveSimModes::new(vec![spec.mod_index], &specs);
        assert!(on.combat_action_replaced() && on.combat_ai_replaced());
        assert!(on.stage_replaced("combat.action") && on.stage_replaced("decide.combat_ai"));
        assert!(
            !on.combat_action_replaced_now(true),
            "a conversation's fight runs the game's own stages"
        );
        let off = ActiveSimModes::new(Vec::new(), &specs);
        for (caps, name) in ModeCaps::NAMED {
            assert!(on.replaced(caps), "{package} on replaces {name}");
            assert!(!off.replaced(caps), "{package} off replaces no {name}");
            assert!(!off.stage_replaced(name), "{package} off: {name}");
        }
        assert!(!off.combat_action_replaced() && !off.combat_ai_replaced());
    }
}

/// The HUD's view of the bus with the Classic mode on or off, as the game
/// publishes it each frame (`kjk_game::combat_modes::publish_modes`).
fn classic_vm(on: bool) -> ViewModel {
    let mut vm = ViewModel::default();
    let active: &[&str] = if on { &[CLASSIC] } else { &[] };
    vm.bus.populate_modes([CLASSIC], active.iter().copied());
    vm.bus.populate_mode_parts(on.then_some(CLASSIC), on);
    vm
}

/// The HUD checks the capabilities on the bus. It shows KOTOR's own
/// controls exactly while the old "a mode is active" key is true. KOTOR's
/// combat queue follows the mode's own `in_combat` key, even when the mode
/// sets the key after the frame's capabilities. The mode's banner hides
/// KOTOR's solo "Paused" line only while the mode is on.
#[test]
fn the_hud_reads_the_capabilities_as_it_read_the_mode() {
    for on in [false, true] {
        let mut vm = classic_vm(on);
        let old = vm.bus.get(MODE_ACTIVE_KEY).is_some_and(BusValue::as_bool);
        assert_eq!(hud::classic(&vm), old, "KOTOR's HUD, mode on: {on}");
        assert_eq!(vm.bus.hud_mod().as_deref(), on.then_some(CLASSIC));

        vm.bus.set_core("core.combat", BusValue::Bool(true));
        assert!(
            hud::classic_combat_shown(&vm),
            "until the mode says otherwise, the queue shows in combat (mode on: {on})"
        );
        assert!(vm.bus.set_mod(CLASSIC, "in_combat", BusValue::Bool(false)));
        assert_eq!(
            hud::classic_combat_shown(&vm),
            !on,
            "the mode's own in_combat key hides the queue only while it is on"
        );
        vm.bus.remove_mod(CLASSIC, "in_combat");
        assert!(hud::classic_combat_shown(&vm), "mode on: {on}");

        vm.calls.banner = Some("Paused".to_string());
        vm.calls.only_paused = true;
        assert!(vm.bus.set_mod(CLASSIC, "banner", BusValue::Bool(true)));
        assert_eq!(
            hud::calls_shown(&vm),
            !on,
            "the mode's banner takes the Paused line's place only while it is on"
        );
    }
}

/// The game's own parts check the capabilities of the active modes. With
/// the Classic mode on, every capability is there and the mode provides
/// KOTOR's HUD. With it off, or with no mode in the profile, every check
/// answers no.
#[test]
fn the_game_checks_capabilities_and_not_the_mod_id() {
    #[cfg(not(feature = "rig"))]
    println!("the_game_checks_capabilities_and_not_the_mod_id skipped: run with --features rig");
    #[cfg(feature = "rig")]
    {
        use kjk_game::combat_modes::{ActiveModeCapabilities, CombatModeIds};
        for (package, classic) in classic_packages() {
            let specs = specs(std::slice::from_ref(&classic)).expect(package);
            let ids = CombatModeIds([(specs[0].mod_index, CLASSIC.to_string())].into());
            for on in [false, true] {
                let active: Vec<u16> = if on { vec![specs[0].mod_index] } else { vec![] };
                let caps = ActiveModeCapabilities::of(&specs, &active, &ids);
                for (cap, name) in ModeCaps::NAMED {
                    assert_eq!(caps.has(cap), on, "{package} {name}, mode on: {on}");
                    assert_eq!(
                        caps.provider(cap),
                        on.then_some(CLASSIC),
                        "{package} {name}, mode on: {on}"
                    );
                }
            }
        }
        let none = ActiveModeCapabilities::of(&[], &[], &CombatModeIds::default());
        for (cap, name) in ModeCaps::NAMED {
            assert!(!none.has(cap) && none.provider(cap).is_none(), "{name}");
        }
    }
}

/// Whether the engine may name the Classic mod's id in `path`: the
/// approved tests, the probes, and the Classic mode's own crate and mod
/// folders may.
fn may_name_the_mod(path: &Path) -> bool {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("");
    name == "probes.rs"
        || name.ends_with("_probes.rs")
        || path.components().any(|part| {
            let part = part.as_os_str();
            part == "probes"
                || part == "approved_tests"
                || part == "combat_rtwp"
                || part == "combat_rtwp_types"
        })
}

fn rust_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

/// No engine source names the Classic mod's id, the launcher included.
/// Only the approved tests, the probes and the mod folders may.
#[test]
fn no_engine_source_names_the_classic_mod() {
    let crates = approved_tests::workspace().join("crates");
    let mut files = Vec::new();
    for entry in std::fs::read_dir(&crates)
        .expect("the crates folder")
        .flatten()
    {
        rust_files(&entry.path().join("src"), &mut files);
    }
    assert!(
        files
            .iter()
            .any(|file| file.ends_with("launcher/src/cli_play.rs")),
        "the scan covers the launcher"
    );
    let named: Vec<String> = files
        .iter()
        .filter(|file| !may_name_the_mod(file.strip_prefix(&crates).unwrap_or(file)))
        .filter(|file| (std::fs::read_to_string(file)).is_ok_and(|text| text.contains(CLASSIC)))
        .map(|file| file.display().to_string())
        .collect();
    assert!(
        named.is_empty(),
        "these engine sources name {CLASSIC}: {named:#?}"
    );
}
