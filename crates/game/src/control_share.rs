//! A saved controller preset shared with other players: Share on the
//! controller menu writes it as a mod (`[[controls.presets]]` in a `mod.toml`,
//! packed as a `.kjkmod`), which another player adds in the launcher as any
//! mod. It is then a preset of the mode it was saved in, under "From mods".
//! One for another mod's combat mode requires that mod (`[requires].mods`), so
//! the launcher names the mod to a player who does not have it.
//!
//! The mod holds the preset's name and buttons and nothing about the player.

use std::path::{Path, PathBuf};

use bevy::prelude::*;
use ui::intent::Intent;
use ui::screens::key_mapping::{PAD_PRESET_SHARE, custom_number};

use crate::settings::{ActiveModInputs, Settings};
use crate::ui_view::{Ui, UiIntents};

/// What the shared preset says it is for, in the menu's one line.
const ABOUT: &str = "Controls shared by another player.";
/// The folder of the shared presets, in the settings' own.
const FOLDER: &str = "shared-controls";

/// A preset written as a mod: its file's name and its `mod.toml`.
#[derive(Debug, Clone, PartialEq)]
pub struct SharedPreset {
    pub file: String,
    pub toml: String,
}

/// The saved preset `number` of the set of controls in use as a mod for both
/// games.
pub fn shared(settings: &Settings, number: usize) -> Result<SharedPreset, String> {
    let preset = settings
        .preset_shared(number)
        .ok_or("that preset is not saved")?;
    let title = preset.name.trim();
    // A string of JSON is one of TOML.
    let quoted = |words: &str| serde_json::Value::from(words).to_string();
    let table = |name: &str, binds: &[(String, String)]| {
        let lines: String = (binds.iter())
            .map(|(control, bound)| {
                // A mod's input may have a dot in its ID, which would be a table.
                let control = if control.contains('.') {
                    quoted(control)
                } else {
                    control.clone()
                };
                format!("{control} = {}\n", quoted(bound))
            })
            .collect();
        format!("\n[controls.presets.{name}]\n{lines}")
    };
    let short: String = (title.chars())
        .take(record::CONTROL_SHARED_LONGEST)
        .collect();
    let mut controls = format!(
        "[[controls.presets]]\nname = {}\nmode = {}\nabout = {}\n{}",
        quoted(short.trim()),
        quoted(&preset.mode),
        quoted(ABOUT),
        table("gamepad", &preset.gamepad)
    );
    if !preset.gamepad_guns.is_empty() {
        controls.push_str(&table("gamepad_guns", &preset.gamepad_guns));
    }
    // Two players' presets of one name are two mods.
    let mark: String = (blake3::hash(controls.as_bytes()).to_hex().chars())
        .take(6)
        .collect();
    let slug = mod_manager::slug::slug(title, "controls");
    let id = mod_manager::slug::with_suffix(&slug, &mark);
    let toml = format!(
        "[mod]\nid = {}\nname = {}\nversion = \"1.0.0\"\ngame = {}\nengine_api = {}\ndescription = \"A controller preset. Pick it on the controller menu's Layout tab.\"\nredistributable = true\n\n{controls}",
        quoted(&id),
        quoted(&format!("Controls: {title}")),
        quoted(record::BOTH_GAMES),
        quoted(record::CONTROLS_ENGINE_API),
    );
    let toml = match mode_mod(&preset.mode) {
        Some(needed) => format!("{toml}\n[requires]\nmods = [{}]\n", quoted(needed)),
        None => toml,
    };
    let file = record::package_name(&record::ModManifest::from_toml(&toml)?)?;
    Ok(SharedPreset { file, toml })
}

/// The mod whose combat mode a preset's `mode` names
/// (`record::ControlPreset::mode`). None for the game's own modes.
fn mode_mod(mode: &str) -> Option<&str> {
    (![record::CONTROL_MODE_JA, record::CONTROL_MODE_CLASSIC].contains(&mode)).then_some(mode)
}

/// What is wrong with the presets of `manifest` for the game's own modes, among
/// the sets of controls `sets`, for `kjk mod check`: a mode there is not, a
/// control or a button the game does not know (which the game leaves out), and
/// two controls on one button that the mode's Default has apart. A preset for
/// another mod's mode should require that mod.
pub fn mistakes(manifest: &record::ModManifest, sets: &[ui::vm::PadSet]) -> Vec<String> {
    let mut found = Vec::new();
    let presets = (manifest.controls.iter())
        .flat_map(|controls| &controls.presets)
        .filter(|preset| !preset.mode.is_empty());
    for preset in presets {
        let of = format!("the preset {:?}", preset.name);
        let id = crate::combat_modes::control_mode_id(&preset.mode);
        let Some(set) = sets.iter().find(|set| set.binds && set.id == id) else {
            // Another mod's mode has its ID, and that mod may be missing here.
            if manifest.requires_mods.contains(&preset.mode) {
                continue;
            }
            if preset.mode == manifest.id {
                found.push(format!(
                    "{of} names this mod's own ID as its `mode`: a combat mode's own preset has no `mode`"
                ));
            } else if preset.mode.contains(['.', '-']) {
                found.push(format!(
                    "{of} is for the combat mode of the mod {0:?}: add `mods = [{0:?}]` to `[requires]`, so that the launcher tells a player who does not have that mod",
                    preset.mode
                ));
            } else {
                found.push(format!(
                    "{of} is for the mode {0:?}, which kjk does not have: use {1:?} or {2:?}. If {0:?} is the ID of a mod with a combat mode, add `mods = [{0:?}]` to `[requires]`",
                    preset.mode,
                    record::CONTROL_MODE_JA,
                    record::CONTROL_MODE_CLASSIC
                ));
            }
            continue;
        };
        for (table, (name, bound)) in (preset.gamepad.iter().map(|bind| ("gamepad", bind))).chain(
            preset
                .gamepad_guns
                .iter()
                .map(|bind| ("gamepad_guns", bind)),
        ) {
            if !crate::settings::set_has_control(set, name) {
                found.push(format!(
                    "{of} has {name:?} in `{table}`, no control of the mode {:?}, so the game leaves it out",
                    preset.mode
                ));
            } else if !crate::settings::preset_button(name, bound) {
                found.push(format!(
                    "{of} has {name} = {bound:?} in `{table}`, no button the game knows, so it leaves it out"
                ));
            }
        }
        for (one, other, button) in crate::settings::preset_clashes(set, preset) {
            found.push(format!(
                "{of} has both {one} and {other} on {button}: move one of them, or set it to \"none\""
            ));
        }
    }
    found
}

/// `made` packed into `folder`; its path.
fn write(made: &SharedPreset, folder: &Path) -> Result<PathBuf, String> {
    let files = [("mod.toml".to_string(), made.toml.clone().into_bytes())];
    let packed = vfs::kjkm::KjkmArchive::pack_entries(&files, vfs::kjkm::Compression::Deflate)
        .map_err(|error| error.to_string())?;
    let folder = std::path::absolute(folder).map_err(|error| error.to_string())?;
    std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
    let path = folder.join(&made.file);
    std::fs::write(&path, packed).map_err(|error| error.to_string())?;
    Ok(path)
}

/// Whether Share was pressed (`share`'s condition).
pub(crate) fn asked(intents: Option<Res<UiIntents>>) -> bool {
    intents.is_some_and(|intents| intents.0.iter().any(is_share))
}

fn is_share(intent: &Intent) -> bool {
    matches!(intent, Intent::Setting(key, _) if key == PAD_PRESET_SHARE)
}

/// Share pressed: the preset is written, its folder opens with the file chosen
/// in a player's game, and the menu says so.
pub(crate) fn share(world: &mut World) {
    let Some(mut intents) = world.get_resource_mut::<UiIntents>() else {
        return;
    };
    let Some(at) = intents.0.iter().position(is_share) else {
        return;
    };
    let Intent::Setting(_, preset) = intents.0.remove(at) else {
        return;
    };
    let player = world
        .get_resource::<crate::crash::PlayerRun>()
        .is_some_and(|player| player.0);
    let folder = crate::settings::folder()
        .unwrap_or_else(|| crate::run_files::artifacts().to_path_buf())
        .join(FOLDER);
    let Some(settings) = world.get_resource::<Settings>() else {
        return;
    };
    let made = custom_number(&preset)
        .ok_or_else(|| format!("{preset}: not a saved preset"))
        .and_then(|number| shared(settings, number))
        .and_then(|made| Ok((write(&made, &folder)?, made.file)));
    match made {
        Ok((path, file)) => {
            info!(target: "controls", path = %path.display(), "controller preset shared");
            if player {
                crate::report::show_file(&path);
            }
            world.resource_scope(|world, mut settings: Mut<Settings>| {
                settings.note_saved(ui::vm::PadSaved::Shared, &file);
                let none = session::mod_hooks::ModInputs::default();
                world.resource_scope(|world, mut ui: Mut<Ui>| {
                    let inputs = world.get_resource::<ActiveModInputs>();
                    settings.shown_with_mods(&mut ui, inputs.map_or(&none, |inputs| &inputs.0));
                });
            });
        }
        Err(error) => {
            warn!(target: "controls", "controller preset not shared: {error}");
            let mut ui = world.resource_mut::<Ui>();
            let ui = &mut *ui;
            ui.vm.session.error = Some(format!("The preset could not be shared: {error}"));
            ui.stack.open("message", &ui.vm);
        }
    }
}

/// The saved preset `number` of `settings` shared, read as the mod another
/// player adds, and applied there: whether it binds what the preset does.
/// `inputs` are the modes' and `modes` their names (`builtin_pad_sets`).
#[cfg(feature = "probes")]
pub fn round_trip(
    settings: &Settings,
    number: usize,
    inputs: &session::mod_hooks::ModInputs,
    modes: &[ui::vm::CombatModeView],
) -> Result<String, String> {
    use ui::screens::key_mapping::{custom_name, set_preset_name};
    let made = shared(settings, number)?;
    let manifest = record::ModManifest::from_toml(&made.toml)
        .map_err(|error| format!("{error} in {}", made.toml))?;
    let preset = (manifest.controls.as_ref())
        .and_then(|controls| controls.presets.first())
        .ok_or("no preset in the mod")?;
    let mut theirs = inputs.clone();
    theirs.mode_presets = vec![session::mod_hooks::ModePreset {
        mod_id: manifest.id.clone(),
        mod_name: manifest.name.clone(),
        preset: preset.clone(),
        shorter: Vec::new(),
    }];
    let sets = crate::combat_modes::builtin_pad_sets(&theirs, modes);
    let live = settings.pad_set();
    let set = (sets.iter())
        .find(|set| set.id == live)
        .ok_or_else(|| format!("no set {live}"))?;
    let at = (set.presets.iter())
        .position(|preset| preset.from == manifest.name)
        .ok_or_else(|| format!("the preset is not in {live}: {}", made.toml))?;
    let mut fresh = Settings::defaults();
    fresh.note_pad_sets(&sets);
    fresh.apply(crate::settings::PAD_LIVE, live);
    let got = fresh.bound_with(&set_preset_name(at + 1));
    let want = settings.bound_with(&custom_name(number));
    if let Some((name, value)) = want
        .iter()
        .find(|(name, value)| got.get(*name) != Some(value))
    {
        return Err(format!(
            "{name} is {value:?}, and {:?} shared: {}",
            got.get(name),
            made.toml
        ));
    }
    Ok(made.toml)
}

/// Presets for the game's own modes (`record::ControlPreset::mode`):
/// - a mod of them alone needs no set, inputs or combat mode, names a mode for
///   each, and changes nothing two players must agree on;
/// - one is in its mode's list alone, applies and is matched there, the chord
///   modifier too;
/// - what the bindings come from is found by its title after another mod's
///   preset takes its number, and is Default once the mod is gone;
/// - `mistakes` says what the game would leave out, a clash, and a mod that a
///   preset needs and does not require.
#[cfg(feature = "probes")]
pub(crate) fn probe() -> Result<String, String> {
    use crate::combat_modes::PAD_SET_JA;
    use bevy::input::gamepad::GamepadButton;
    use ui::screens::key_mapping::{PAD_PRESET, PAD_PRESET_RENAME, PAD_PRESET_SAVE};
    let read = |controls: &str| {
        record::ModManifest::from_toml(&format!(
            "[mod]\nid = \"zed\"\nname = \"Zed\"\nversion = \"1.0.0\"\ngame = \"k1\"\nengine_api = \"0.5\"\n\n{controls}"
        ))
    };
    let preset = |name: &str, mode: &str, gamepad: &str| {
        format!(
            "[[controls.presets]]\nname = \"{name}\"\n{mode}\nabout = \"Zed's.\"\ngamepad = {{ {gamepad} }}\n"
        )
    };
    let ja = "mode = \"jedi_academy\"";
    let first = read(&preset(
        "Zed's",
        ja,
        "jump = \"LS\", stealth = \"A\", modifier = \"RB\", kick = \"LB\", quick_save = \"RB+Start\"",
    ))?;
    let own = (first.controls.as_ref()).ok_or("no controls")?;
    if !own.set.is_empty() || !first.controls_unsaid().is_empty() {
        return Err(format!("a set of its own: {own:?}"));
    }
    let nowhere = std::path::Path::new("no-such-mod");
    if record::classify_mod_sim_impact(&first, nowhere, None).is_sim_affecting() {
        return Err("a preset changes the simulation".into());
    }
    // One mod is for both games, and has nothing but presets then.
    let both = |controls: &str| {
        record::ModManifest::from_toml(&format!(
            "[mod]\nid = \"zed\"\nname = \"Zed\"\nversion = \"1.0.0\"\ngame = \"both\"\nengine_api = \"0.5\"\n\n{controls}"
        ))
    };
    let either = both(&preset("Zed's", ja, "jump = \"LS\""))?;
    if ![vfs::Game::Kotor1, vfs::Game::Kotor2]
        .map(|game| either.fits(game))
        .iter()
        .all(|fits| *fits)
        || either.fits(vfs::Game::JediAcademy)
        || first.fits(vfs::Game::Kotor2)
        || record::classify_mod_sim_impact(&either, nowhere, None).is_sim_affecting()
    {
        return Err("a mod for both games".into());
    }
    for more in ["[capabilities]\noverride = true\n", ""] {
        let text = if more.is_empty() {
            String::new()
        } else {
            format!("{more}\n{}", preset("Zed's", ja, "jump = \"LS\""))
        };
        if !both(&text).is_err_and(|error| !error.is_empty()) {
            return Err(format!("for both games with {text:?}"));
        }
    }
    for (text, why) in [
        (preset("Zed's", "", "jump = \"LS\""), "`mode`"),
        (
            preset("Zed's", "mode = 3", "jump = \"LS\""),
            "`[[controls.presets]]`",
        ),
    ] {
        match read(&text) {
            Err(error) if error.contains(why) => {}
            other => return Err(format!("{text}: {other:?}")),
        }
    }
    let modes = |mods: &[&record::ModManifest]| {
        let inputs = session::mod_hooks::ModInputs {
            mode_presets: (mods.iter())
                .flat_map(|manifest| {
                    (manifest.controls.iter())
                        .flat_map(|controls| &controls.presets)
                        .map(|preset| session::mod_hooks::ModePreset {
                            mod_id: manifest.id.clone(),
                            mod_name: manifest.name.clone(),
                            preset: preset.clone(),
                            shorter: Vec::new(),
                        })
                })
                .collect(),
            ..Default::default()
        };
        crate::combat_modes::builtin_pad_sets(&inputs, &[])
    };
    let sets = modes(&[&first]);
    let listed: Vec<(&str, usize)> = (sets.iter())
        .map(|set| (set.id.as_str(), set.presets.len()))
        .collect();
    if listed != [(PAD_SET_JA, 1)] {
        return Err(format!("listed in {listed:?}"));
    }
    let mut settings = Settings::defaults();
    settings.note_pad_sets(&sets);
    settings.apply(PAD_PRESET, "set_1");
    let applied = settings.value("pad.jump") == Some("LeftThumb")
        && settings.value("pad.stealth") == Some("South")
        && settings.pads().modifier() == Some(GamepadButton::RightTrigger)
        && settings.pad_preset_name() == "set_1";
    if !applied {
        return Err(format!(
            "applied as {:?}, jump {:?}, modifier {:?}",
            settings.pad_preset_name(),
            settings.value("pad.jump"),
            settings.pads().modifier()
        ));
    }
    // Shared, whatever the player calls it.
    for name in [
        "Bob's \"best\" \\ setup",
        "mode = 'classic' # ]]",
        "...",
        "con",
        "\u{c9}t\u{e9} \u{fc}ber alles 1234567890123456",
    ] {
        let mut named = settings.clone();
        named.apply(PAD_PRESET_SAVE, "custom_3");
        named.apply(PAD_PRESET_RENAME, &format!("custom_3\n{name}"));
        let made = shared(&named, 3).map_err(|error| format!("{name:?}: {error}"))?;
        let read = record::ModManifest::from_toml(&made.toml)?;
        let title = (read.controls.iter().flat_map(|own| &own.presets))
            .map(|preset| preset.name.as_str())
            .next();
        if title != Some(name) || made.file.contains(['/', '\\', '"', ':']) {
            return Err(format!("{name:?} shared as {title:?} in {:?}", made.file));
        }
        round_trip(&named, 3, &session::mod_hooks::ModInputs::default(), &[])?;
    }
    // The chord modifier moved, as the menu moves it, with the preset's holds and
    // chords.
    let mut moved = Settings::defaults();
    moved.note_pad_sets(&sets);
    moved.apply("pad.modifier", "RightTrigger");
    moved.apply(PAD_PRESET_SAVE, "custom_3");
    let made = round_trip(&moved, 3, &session::mod_hooks::ModInputs::default(), &[])?;
    if !made.contains("modifier = \"RightTrigger\"") {
        return Err(format!("the chord modifier moved is not shared: {made}"));
    }
    // An edit of it comes from it still, after another mod's is before it.
    settings.apply("pad.kick", "RightThumb");
    let second = read(&preset("Other", ja, "jump = \"RS\", lock_on = \"A\""))?;
    let mut bases = vec![settings.pad_base_name()];
    for mods in [&[&second, &first][..], &[&second], &[]] {
        settings.note_pad_sets(&modes(mods));
        bases.push(settings.pad_base_name());
    }
    if bases != ["set_1", "set_2", "default", "default"] {
        return Err(format!("come from {bases:?}"));
    }
    if settings.value("pad.kick") != Some("RightThumb")
        || settings.value("pad.jump") != Some("LeftThumb")
    {
        return Err("a mod taken out changed the buttons in use".into());
    }
    let wrong = read(&format!(
        "{}{}{}",
        preset("Zed's", ja, "jmp = \"LS\", crouch = \"Fire\", kick = \"A\""),
        preset("Lost", "mode = \"clasic\"", "jump = \"LS\""),
        preset("Fine", ja, "jump = \"LS\", stealth = \"A\"")
    ))?;
    let found = mistakes(&wrong, &sets);
    let said = |words: &[&str]| {
        (found.iter()).any(|mistake| words.iter().all(|word| mistake.contains(word)))
    };
    let ok = found.len() == 4
        && said(&["jmp", "no control"])
        && said(&["crouch", "Fire", "no button"])
        && said(&["jump", "kick", "South"])
        && said(&["clasic", "does not have", "[requires]"]);
    // A mode's own preset, which names its own ID.
    let own = read(&preset("Mine", "mode = \"me.controls\"", "jump = \"LS\""))?;
    let own_id = own.id.clone();
    let mut named = own;
    for preset in &mut named.controls.as_mut().expect("its controls").presets {
        preset.mode.clone_from(&own_id);
    }
    let own = mistakes(&named, &sets);
    let ok = ok && own.len() == 1 && own[0].contains("own ID");
    // For another mod's mode: what it needs is asked for once.
    let other = "mode = \"zed.duels\"";
    let unsaid = read(&preset("Duelist", other, "jump = \"LS\""))?;
    let asked = mistakes(&unsaid, &sets);
    let said = read(&format!(
        "{}\n[requires]\nmods = [\"zed.duels\"]\n",
        preset("Duelist", other, "jump = \"LS\"")
    ))?;
    let quiet = mistakes(&said, &sets);
    let ok = ok
        && asked.len() == 1
        && asked[0].contains("zed.duels")
        && asked[0].contains("[requires]")
        && quiet.is_empty();
    sim::probe::check(ok, format!("{found:?}, {asked:?}, {quiet:?}"))
}

/// A preset saved in the combat mode of a mod, shared:
/// - it binds the same for a player who has that mod, a control of the game's,
///   one of the mod's own and a button for guns alike; one with `-` or `.` in
///   its ID too, and one with the name of a control of the game's beside it;
/// - it requires that mod, and one for Jedi Academy or Classic requires none;
/// - with that mod it loads after it. Without it, it alone is paused, for the
///   missing mod, and changes nothing two players must agree on;
/// - its preset is in that mode's list alone.
#[cfg(feature = "probes")]
pub(crate) fn probe_modded() -> Result<String, String> {
    use ui::screens::key_mapping::PAD_PRESET_SAVE;
    let mode = record::ModManifest::from_toml(
        r#"[mod]
id = "zed.duels"
name = "Zed's Duels"
version = "1.0.0"
game = "k1"
engine_api = "0.5"

[capabilities]
inputs = true
sim_replace = true

[sim]
replaces = ["combat.action"]
switchable = true

[inputs.taunt]
name = "Taunt"
kind = "action"
tag = 1

[inputs.force-push]
name = "Push"
kind = "action"
tag = 2

[inputs."stance.low"]
name = "Low stance"
kind = "action"
tag = 3

[inputs.kick]
name = "Flying kick"
kind = "action"
tag = 4

[controls]
set = "Duels"
leaves_out = []
guns = true
"#,
    )?;
    let solved = |manifest: &record::ModManifest| record::SolvedMod {
        manifest: manifest.clone(),
        root: PathBuf::from("."),
        profile_index: None,
    };
    let inputs = session::mod_hooks::resolve_inputs(&[solved(&mode)])?;
    let sets = crate::combat_modes::builtin_pad_sets(&inputs, &[]);
    let mut settings = Settings::defaults();
    settings.note_pad_sets(&sets);
    settings.apply(PAD_PRESET_SAVE, "custom_1");
    let plain = shared(&settings, 1)?;
    settings.apply(crate::settings::PAD_LIVE, &mode.id);
    if settings.pad_set() != mode.id {
        return Err(format!("the controls in use are {:?}", settings.pad_set()));
    }
    settings.apply("pad.jump", "LeftThumb");
    settings.apply("modpad.zed.duels.taunt", "RightThumb");
    // As the menu's Replace leaves what had the two sticks' clicks.
    settings.apply("pad.stealth", "none");
    settings.apply("pad.lock_on", "none");
    settings.apply("pad_gun.aim", "DPadUp");
    settings.apply("modpad.zed.duels.force-push", "LB+DPadLeft:Hold");
    settings.apply("modpad.zed.duels.stance.low", "LB+DPadRight:Hold");
    settings.apply("modpad.zed.duels.kick", "LB+LeftThumb:Hold");
    settings.apply("pad.kick", "LB+RightThumb:Hold");
    settings.apply(PAD_PRESET_SAVE, "custom_2");
    let made = round_trip(&settings, 2, &inputs, &[])?;
    for bind in [
        "mode = \"zed.duels\"",
        "jump = \"LeftThumb\"",
        "taunt = \"RightThumb\"",
        "[controls.presets.gamepad_guns]",
        "aim = \"DPadUp\"",
        "\nforce-push = \"LB+DPadLeft:Hold\"",
        "\n\"stance.low\" = \"LB+DPadRight:Hold\"",
        "\n\"inputs.kick\" = \"LB+LeftThumb:Hold\"",
        "\nkick = \"LB+RightThumb:Hold\"",
    ] {
        if !made.contains(bind) {
            return Err(format!("no {bind} in {made}"));
        }
    }
    let preset = record::ModManifest::from_toml(&made)?;
    let own = record::ModManifest::from_toml(&plain.toml)?;
    if preset.requires_mods != [mode.id.clone()] || !own.requires_mods.is_empty() {
        return Err(format!(
            "requires {:?}, and Jedi Academy's {:?}",
            preset.requires_mods, own.requires_mods
        ));
    }
    if record::classify_mod_sim_impact(&preset, Path::new("no-such-mod"), None).is_sim_affecting() {
        return Err("a preset changes the simulation".into());
    }
    let wrong = mistakes(&preset, &sets);
    if !wrong.is_empty() {
        return Err(format!("`kjk mod check` of it: {wrong:?}"));
    }
    // The preset is first in the player's list, and loads after the mod still.
    let engine = record::EngineInterfaces::new(vfs::Game::Kotor1, vfs::profile::JediAcademy::On);
    let solve = |mods: &[&record::ModManifest]| {
        let entries: Vec<record::ModEntry> = (mods.iter().enumerate())
            .map(|(at, manifest)| record::ModEntry {
                manifest: (*manifest).clone(),
                root: PathBuf::from("."),
                profile_index: Some(at),
            })
            .collect();
        record::solve_order_pausing(&entries, Some(vfs::Game::Kotor1), &engine)
    };
    let (order, pauses) = solve(&[&preset, &mode]);
    let ids: Vec<&str> = (order.mods.iter())
        .map(|solved| solved.manifest.id.as_str())
        .collect();
    if ids != [&mode.id, &preset.id] || !pauses.is_empty() {
        return Err(format!("with the mod, loads {ids:?} and pauses {pauses:?}"));
    }
    let (without, pauses) = solve(&[&preset, &own]);
    let missing = record::SolveError::MissingDependency {
        mod_id: preset.id.clone(),
        requires: mode.id.clone(),
    };
    if without.mods.len() != 1
        || without.mods[0].manifest.id != own.id
        || pauses.len() != 1
        || pauses[0].error != missing
    {
        return Err(format!("without the mod, pauses {pauses:?}"));
    }
    let both = session::mod_hooks::resolve_inputs(&order.mods)?;
    let listed: Vec<(String, usize)> = crate::combat_modes::builtin_pad_sets(&both, &[])
        .into_iter()
        .map(|set| (set.id, set.presets.len()))
        .collect();
    let wanted = [
        (crate::combat_modes::PAD_SET_JA.to_string(), 0),
        (mode.id.clone(), 1),
    ];
    sim::probe::check(listed == wanted, format!("listed in {listed:?}"))
}
