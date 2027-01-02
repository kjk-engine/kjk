//! The probes of the bindings (`kjk sim probes`, group "bindings") and of
//! the settings' file (group "settings file").

use super::*;
use sim::probe::check;

pub(super) fn checks() -> sim::probe::Checks {
    vec![
        ("input names", input_names()),
        ("chord names", chord_names()),
        ("the action bar's second set", second_set_settings()),
        ("chords read", chords_read()),
        ("reversed mouse", reversed_mouse()),
        ("lock-on takes its buttons", lock_on_takes_buttons()),
        ("layout 15 kick and saber style", layout_15()),
        ("an update keeps the old controls", old_controls()),
        (
            "no layout step changes a saved controller preset",
            customs_kept_by_layouts(),
        ),
        (
            "an update that unbinds a controller action says so once",
            pad_unbound_notice(),
        ),
        ("controller presets", pad_presets()),
        (
            "Free look's old second key on the controller",
            free_look_merged(),
        ),
        ("controller actions on several buttons", pad_duplicates()),
        ("controller hold time", hold_time()),
        ("presets set every binding", presets_set_every_binding()),
        ("presets drawn", presets_drawn()),
        (
            "the chord under the block names what it makes",
            under_block_named(),
        ),
        ("custom controller presets", custom_presets()),
        ("controller preset edits", preset_edits()),
        (
            "controller edits changed back leave nothing modified",
            live_edits_back(),
        ),
        (
            "controller Default restores every binding",
            default_restores_all(),
        ),
        ("controller saves as new, kept in the file", save_flow()),
        ("Mouse and Keyboard's edits kept at once", keys_kept()),
        ("controller presets with the same bindings", preset_twins()),
        (
            "a hand-edited Second set on its own set",
            second_set_not_its_own(),
        ),
        (
            "a controller preset holds bindings alone",
            preset_holds_bindings_alone(),
        ),
        ("controller edits reach play", preset_edits_reach_play()),
        (
            "controller presets leave mods' bindings",
            presets_leave_mods(),
        ),
        (
            "a mod's buttons follow the chord modifier",
            mods_follow_modifier(),
        ),
        (
            "the list and the drawing share the bindings",
            list_and_drawing_share(),
        ),
        ("Default leaves the custom presets", default_keeps_customs()),
        ("the preset the bindings come from is kept", pad_base_kept()),
        ("custom controller presets renamed", preset_renames()),
        ("a mode without gun buttons", set_without_guns()),
        (
            "a mod's action on several buttons, kept",
            mod_buttons_kept(),
        ),
        ("one crouch on the controller", pad_one_crouch()),
        ("bindings refused", refused()),
        ("pad reset", pad_reset()),
        ("feedback defaults", feedback_reset()),
        ("pad rows", pad_rows()),
        ("block shares the right button", block_shares()),
        ("shared button", shared_button()),
        (
            "next feat key cycles a single blade's style",
            next_feat_style(),
        ),
        ("bar defaults", bar_defaults()),
        ("unbound menu and interface keys", unbound_defaults()),
        ("photo mode key", photo_mode_key()),
        ("aim defaults", aim_defaults()),
        ("aim command", aim_command()),
        ("layout 8", layout_8()),
        ("old layout file", old_layout_file()),
        ("mouse button binding", mouse_button_binding()),
        ("old layout 4 pad file", old_pad_file()),
        ("old files get slots 7 to 10", added_slots_file()),
        ("lb layer", lb_layer()),
        ("pad modifier", pad_modifier()),
        ("pad modifier unbound", pad_modifier_unbound()),
        ("default and cancel on both devices", reset_and_cancel()),
        ("automatic low ready times", low_ready_times()),
        ("numbers that are not numbers", not_numbers()),
        ("numbers that never end", not_finite()),
    ]
}

/// The camera's defaults are the camera overhaul's (#942) with Always Face
/// Forward on (`camera_tune::retire_old_defaults`): Camera Follow Tight,
/// Camera Sway off, Always Face Forward on, Camera Glide Steady and
/// Interaction Stepping on. Each older format drops only the values that
/// matched its own defaults, keeps player overrides, and is saved with
/// `camera.revision = 2`:
/// - v0.26.0 release candidates (no revision, names Camera Sway)
/// - v0.25.0 (no revision, no Camera Sway)
/// - revision 1 (v0.25.0's camera restored in #1282)
///
/// A file already at revision 2 keeps every value.
fn camera_defaults() -> Result<String, String> {
    use crate::camera_tune::{Glide, REVISION, Tracking};
    use ui::draw::INTERACTION_STEPPING;
    type File<'a> = &'a [(&'a str, &'a str)];
    type State = (Tracking, bool, bool, Glide, bool);
    let shown = |settings: &Settings| -> State {
        let camera = settings.camera();
        let stepping = settings.value(INTERACTION_STEPPING) == Some("true");
        (
            camera.tracking,
            camera.sway,
            camera.face_forward,
            camera.glide,
            stepping,
        )
    };
    let files: [(File<'_>, State); 7] = [
        // 1. v0.26 release candidate defaults
        (
            &[
                ("keys.layout", "15"),
                ("camera.glide", "true"),
                ("camera.tracking", "tight"),
                ("camera.sway", "false"),
                ("camera.face_forward", "false"),
                (INTERACTION_STEPPING, "true"),
            ],
            (Tracking::Tight, false, true, Glide::Steady, true),
        ),
        // 2. v0.26 release candidate with player overrides
        (
            &[
                ("keys.layout", "15"),
                ("camera.glide", "false"),
                ("camera.tracking", "off"),
                ("camera.sway", "true"),
                ("camera.face_forward", "false"),
                (INTERACTION_STEPPING, "false"),
            ],
            (Tracking::Off, true, true, Glide::Off, false),
        ),
        // 3. v0.25.0 file
        (
            &[("keys.layout", "8"), ("camera.tracking", "ja")],
            (Tracking::Tight, false, true, Glide::Steady, true),
        ),
        // 4. v0.25.0 file with player override
        (
            &[("keys.layout", "8"), ("camera.tracking", "off")],
            (Tracking::Off, false, true, Glide::Steady, true),
        ),
        // 5. Revision 1 file with revision 1 defaults
        (
            &[
                ("keys.layout", "15"),
                (REVISION.0, "1"),
                ("camera.glide", "true"),
                ("camera.tracking", "ja"),
                ("camera.sway", "true"),
                ("camera.face_forward", "true"),
                (INTERACTION_STEPPING, "false"),
            ],
            (Tracking::Tight, false, true, Glide::Steady, true),
        ),
        // 6. Revision 1 file with player overrides
        (
            &[
                ("keys.layout", "15"),
                (REVISION.0, "1"),
                ("camera.glide", "false"),
                ("camera.tracking", "off"),
                ("camera.sway", "false"),
                ("camera.face_forward", "false"),
                (INTERACTION_STEPPING, "true"),
            ],
            (Tracking::Off, false, false, Glide::Off, true),
        ),
        // 7. Revision 2 file with explicit v0.25/candidate choices
        (
            &[
                ("keys.layout", "15"),
                (REVISION.0, REVISION.1),
                ("camera.glide", "true"),
                ("camera.tracking", "ja"),
                ("camera.sway", "true"),
                ("camera.face_forward", "false"),
                (INTERACTION_STEPPING, "false"),
            ],
            (Tracking::Ja, true, false, Glide::On, false),
        ),
    ];
    let wrong: Vec<String> = files
        .iter()
        .enumerate()
        .filter_map(|(at, (file, wanted_state))| {
            let (settings, saved) = loaded(&format!("camera-defaults-{at}"), file);
            let got = (shown(&settings), saved.get(REVISION.0).cloned());
            let wanted = (*wanted_state, Some(REVISION.1.to_string()));
            (got != wanted).then(|| format!("file {at}: {got:?}, not {wanted:?}"))
        })
        .collect();
    let defaults = shown(&Settings::defaults());
    check(
        wrong.is_empty() && defaults == (Tracking::Tight, false, true, Glide::Steady, true),
        format!("defaults {defaults:?}; {wrong:?}"),
    )
}

/// The "Automatic low ready" option's waits (`Settings::low_ready_after_ms`):
/// 4 seconds by default, each value of the row as its seconds, `off` as no
/// wait, and a value that the row does not have as 4 seconds.
fn low_ready_times() -> Result<String, String> {
    let key = ui::screens::options::LOW_READY_AUTO;
    let read = |value: &str| loaded("low-ready", &[(key, value)]).0.low_ready_after_ms();
    let got = [
        Settings::defaults().low_ready_after_ms(),
        read("4"),
        read("6"),
        read("8"),
        read("10"),
        read("off"),
        read("12"),
    ];
    let wanted = [
        Some(4000),
        Some(4000),
        Some(6000),
        Some(8000),
        Some(10_000),
        None,
        Some(4000),
    ];
    let rows: Vec<&str> = ui::screens::options::LOW_READY_TIMES
        .iter()
        .map(|(value, _)| *value)
        .collect();
    check(
        got == wanted && rows == ["4", "6", "8", "10", "off"],
        format!("unset, 4, 6, 8, 10, off and 12 give {got:?}; the row steps through {rows:?}"),
    )
}

/// An update that leaves a controller action without a button says so
/// once (`note_pad_unbound`, `ui::screens::pad_menu::UNBOUND_NOTICE`). A
/// layout 16 file on the removed Souls-like preset with its own Jump, Lock
/// on and Style (`SOULS_16`) listed Next feat attack, whose new default
/// that file used for another action. A test build's file now takes
/// today's defaults (the review's E1), so it lists nothing, nor does the
/// same file with Next feat attack unbound by the player. A current file keeps the list it
/// has and adds nothing, and an emptied list stays empty. The box's words
/// name one action, two joined with "and", or more with commas.
/// A layout 16 file on the removed Souls-like preset with three bindings of
/// its own, as a player kept one (`pad_unbound_notice`).
const SOULS_16: &[(&str, &str)] = &[
    ("keys.layout", "16"),
    ("pad_base", "souls_like"),
    ("pad.jump", "DPadUp"),
    ("pad.lock_on", "RightThumb"),
    ("pad.saber_style", "RightTrigger"),
];

fn pad_unbound_notice() -> Result<String, String> {
    use ui::screens::pad_menu::{UNBOUND_NOTICE, unbound_words};
    let listed = |name: &str, file: &[(&str, &str)]| {
        let (settings, saved) = loaded(name, file);
        (
            settings.value(UNBOUND_NOTICE).unwrap_or("").to_string(),
            saved.get(UNBOUND_NOTICE).cloned().unwrap_or(String::new()),
        )
    };
    let moved = listed("unbound-moved", SOULS_16);
    let theirs = listed(
        "unbound-theirs",
        &[SOULS_16, &[("pad.next_feat", "none")]].concat(),
    );
    let kept = listed(
        "unbound-kept",
        &[(KEY_LAYOUT.0, KEY_LAYOUT.1), (UNBOUND_NOTICE, "next_feat")],
    );
    let emptied = listed(
        "unbound-emptied",
        &[(KEY_LAYOUT.0, KEY_LAYOUT.1), (UNBOUND_NOTICE, "")],
    );
    let names = |names: &[&str]| -> Vec<String> { names.iter().map(|n| n.to_string()).collect() };
    let words = [
        unbound_words(&names(&["Next feat attack"])),
        unbound_words(&names(&["Next feat attack", "Map"])),
        unbound_words(&names(&["Next feat attack", "Map", "View"])),
    ];
    check(
        moved == (String::new(), String::new())
            && theirs == (String::new(), String::new())
            && kept.0 == "next_feat"
            && emptied.0.is_empty()
            && words[0]
                == "After the update, Next feat attack has no button. Bind it on the Bindings tab."
            && words[1]
                == "After the update, Next feat attack and Map have no button. Bind them on the Bindings tab."
            && words[2]
                .starts_with("After the update, Next feat attack, Map and View have no button."),
        format!(
            "moved {moved:?}, the player's {theirs:?}, kept {kept:?}, emptied {emptied:?}; words {words:?}"
        ),
    )
}

/// The settings `file` holds, loaded as a start loads them, and the file as
/// the load saved it back. The file is written to a folder of its own named
/// `name`, which is removed afterwards.
pub(crate) fn loaded(name: &str, file: &[(&str, &str)]) -> (Settings, BTreeMap<String, String>) {
    let folder = std::env::temp_dir().join(format!("kjk-{name}-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&folder);
    let path = folder.join("settings.json");
    let values: BTreeMap<&str, &str> = file.iter().copied().collect();
    let _ = std::fs::write(
        &path,
        serde_json::to_string(&values).expect("strings serialize"),
    );
    let settings = Settings::load_from(Some(path.clone()));
    let saved = std::fs::read(&path)
        .ok()
        .and_then(|text| serde_json::from_slice(&text).ok())
        .unwrap_or_else(BTreeMap::new);
    let _ = std::fs::remove_dir_all(&folder);
    (settings, saved)
}

/// The settings of a player of main's layout who changed nothing, updated.
pub(crate) fn updated(name: &str) -> Settings {
    loaded(name, &[("keys.layout", "15")]).0
}

/// A preset saved as new is numbered one more than the last, in the order they
/// were saved, whatever slot it has: Old Controls takes no number, a deleted
/// one's is not given again while later ones stand, a renamed one still
/// counts, and an empty name gives a number no other has. The menu offers the
/// slot and the name the settings then give (`key_mapping::custom_free`,
/// `next_name`).
fn presets_count_up() -> Result<String, String> {
    use ui::screens::key_mapping::{PAD_PRESET_DELETE, custom_free, custom_name, next_name};
    let view = |settings: &Settings| ui::vm::ViewModel {
        settings: settings.values_shown(),
        pad_customs: settings.pad_custom_rows(),
        pad_custom_names: settings.pad_custom_names(),
        ..Default::default()
    };
    let shown = |settings: &Settings| -> Vec<String> {
        let vm = view(settings);
        (1..=PAD_CUSTOM_MAX)
            .filter(|number| settings.pad_custom_saved(*number))
            .map(|number| ui::screens::key_mapping::custom_title(&vm, number))
            .collect()
    };
    let mut wrong = Vec::new();
    let mut save = |settings: &mut Settings, chord: &str| {
        settings.apply("pad.kick", chord);
        let vm = view(settings);
        let (slot, name) = (custom_free(&vm), next_name(&vm));
        let slot = slot.map_or_else(String::new, custom_name);
        settings.apply(PAD_PRESET_SAVE, &slot);
        if shown(settings).last() != Some(&name) {
            wrong.push(format!(
                "{name} offered in {slot}, then {:?}",
                shown(settings)
            ));
        }
    };
    let rename = |settings: &mut Settings, number: usize, name: &str| {
        settings.apply(
            PAD_PRESET_RENAME,
            &format!("{}\n{name}", custom_name(number)),
        );
    };
    // New to the game: 1, 2, 3; the second deleted, the next is 4, last.
    let mut fresh = Settings::defaults();
    for chord in ["DPadUp", "DPadDown", "DPadLeft"] {
        save(&mut fresh, chord);
    }
    let three = shown(&fresh);
    fresh.apply(PAD_PRESET_DELETE, &custom_name(2));
    save(&mut fresh, "DPadRight");
    let four = shown(&fresh);
    // Updated, with Old Controls saved first.
    let mut old = updated("presets-count-up");
    let had = shown(&old);
    save(&mut old, "DPadUp");
    save(&mut old, "DPadDown");
    let beside_old = shown(&old);
    // The first renamed still counts; an empty name takes a number of its own.
    rename(&mut old, 2, "Duels");
    save(&mut old, "DPadLeft");
    let renamed = shown(&old);
    rename(&mut old, 2, "");
    let emptied = shown(&old);
    let mut apart = emptied.clone();
    apart.sort();
    apart.dedup();
    let good = three == ["Preset #1", "Preset #2", "Preset #3"]
        && four == ["Preset #1", "Preset #3", "Preset #4"]
        && had == ["Old Controls"]
        && beside_old == ["Old Controls", "Preset #1", "Preset #2"]
        && renamed == ["Old Controls", "Duels", "Preset #2", "Preset #3"]
        && apart.len() == emptied.len()
        && wrong.is_empty();
    check(
        good,
        format!(
            "{three:?}; one deleted {four:?}; updated {had:?}, {beside_old:?}, {renamed:?}, {emptied:?}; wrong {wrong:?}"
        ),
    )
}

/// The pairs of rows bound to one key or chord that `SHARES` does not let
/// share it. An unbound row clashes with nothing.
fn clashes(rows: &[KeyRow]) -> Vec<String> {
    rows.iter()
        .enumerate()
        .flat_map(|(at, row)| {
            rows[at + 1..]
                .iter()
                .filter(move |other| {
                    row.action != ui::screens::key_mapping::PAD_MODIFIER
                        && other.action != ui::screens::key_mapping::PAD_MODIFIER
                        && !row.key.is_empty()
                        && other.key == row.key
                        && !row.shares.contains(&other.action)
                })
                .map(move |other| format!("{} and {} on {}", row.action, other.action, row.key))
        })
        .collect()
}

/// The key and the chord of the row for the action named `action`, each
/// empty where none is bound, or none where no row has that name.
fn bound(settings: &Settings, action: &str) -> Option<(String, String)> {
    let find = |rows: Vec<KeyRow>| {
        rows.into_iter()
            .find(|row| row.action == action)
            .map(|row| row.key)
    };
    let key = find(settings.rows())?;
    Some((key, find(settings.pad_rows()).unwrap_or_else(String::new)))
}

/// The rows of `wanted` that `settings` does not show with that label, key
/// and chord. Each row of `wanted` is a settings name, a label, a key and a
/// chord, with an empty key or chord for none.
fn unlike_defaults(settings: &Settings, wanted: &[(&str, &str, &str, &str)]) -> Vec<String> {
    let rows = settings.rows();
    wanted
        .iter()
        .filter(|(name, label, key, chord)| {
            let labelled = rows
                .iter()
                .any(|row| row.action == *name && row.label == *label);
            !labelled || bound(settings, name) != Some((key.to_string(), chord.to_string()))
        })
        .map(|(name, ..)| format!("{name} {:?}", bound(settings, name)))
        .collect()
}

/// A fresh settings file leaves the keys that open the menu's Equipment,
/// Character and Messages pages, and the key that hides the interface,
/// with no key and no chord, but Equipment's chord, Select (layout 20). Each has a row of its own on the Controls
/// screen, so the player can bind it there, on the keyboard's tab and on
/// the controller's.
fn unbound_defaults() -> Result<String, String> {
    let settings = Settings::defaults();
    let wanted = [
        ("equipment", "Equipment", "", "Select"),
        ("character", "Character", "", ""),
        ("messages", "Messages", "", ""),
        ("hide_interface", "Hide interface", "", ""),
        ("kata", "Kata", "", ""),
    ];
    let wrong = unlike_defaults(&settings, &wanted);
    let pads = settings.pad_rows();
    let on_pad: Vec<&str> = wanted
        .iter()
        .map(|(name, ..)| *name)
        .filter(|name| !pads.iter().any(|row| row.action == *name))
        .collect();
    check(
        wrong.is_empty() && on_pad.is_empty(),
        format!("wrong {wrong:?}, no controller row {on_pad:?}"),
    )
}

/// A fresh settings file puts Photo mode on F2, with no chord on the
/// controller, and its row on both of the Controls screen's tabs. Every
/// action has a saved name of its own and a label.
fn photo_mode_key() -> Result<String, String> {
    let settings = Settings::defaults();
    let wrong = unlike_defaults(&settings, &[("photo_mode", "Photo mode", "F2", "")]);
    let names: std::collections::BTreeSet<&str> =
        ACTIONS.iter().map(|(_, name, ..)| *name).collect();
    let unlabelled: Vec<&str> = (ACTIONS.iter())
        .filter(|(_, name, label, ..)| name.is_empty() || label.is_empty())
        .map(|(_, name, ..)| *name)
        .collect();
    check(
        wrong.is_empty() && names.len() == ACTIONS.len() && unlabelled.is_empty(),
        format!(
            "wrong {wrong:?}, {} names for {} actions, unlabelled {unlabelled:?}",
            names.len(),
            ACTIONS.len()
        ),
    )
}

/// The pairs of rows of both devices bound to one key or chord that `SHARES`
/// does not let share it.
fn all_clashes(settings: &Settings) -> Vec<String> {
    let mut clashed = clashes(&settings.rows());
    clashed.extend(clashes(&settings.pad_rows()));
    clashed
}

/// A fresh settings file puts Aim on the right mouse button, where the
/// alternate attack and Block are too, and on no pad button with all weapons
/// (its left trigger is the alternate attack, and Aim with a gun). It
/// puts the saber throw, kata and ranged feat action on R and on LB with
/// the right trigger. No row of Feat attack is left. No key or chord is on
/// two actions unless `SHARES` lets them share it.
fn aim_defaults() -> Result<String, String> {
    let settings = Settings::defaults();
    let mut wrong = unlike_defaults(
        &settings,
        &[
            ("aim", "Aim", "MouseRight", ""),
            ("alt_attack", "Alt attack", "MouseRight", "LeftTrigger2"),
            (
                "duel_alt_attack",
                "Saber throw/kata/ranged feat",
                "KeyR",
                "LB+RightTrigger2",
            ),
        ],
    );
    if bound(&settings, "feat_attack").is_some() {
        wrong.push("a row of Feat attack".into());
    }
    let clashed = all_clashes(&settings);
    check(
        wrong.is_empty() && clashed.is_empty(),
        format!("wrong {wrong:?}, clashes {clashed:?}"),
    )
}

/// The command the player's held actions make (`sim_host::player_command`),
/// with a blaster, a lightsaber, a melee blade or nothing in hand. Aim held
/// sends the aim hold. The saber throw, kata and ranged feat action sends
/// the feat hold with a blaster and the alternate attack with anything
/// else. A pad's chord that is also the attack under the block
/// (`Actions::feat_under_block`) sends the feat hold with a blaster and
/// nothing with anything else. With the alternate attack, Block and Aim
/// held on one shared button and a blaster in hand, the command carries the
/// alternate attack and the aim and no block.
fn aim_command() -> Result<String, String> {
    use crate::sim_host::{InHand, Look, player_command};
    use sim::combat::saber::SaberRules::DuelAdvanced;
    #[derive(Debug, Clone, Copy)]
    enum Hand {
        Blaster,
        Lightsaber,
        Blade,
        Empty,
    }
    let command = |hand: Hand, held: &[Action], under_block: bool| {
        let mut actions = crate::pad::Actions::default();
        actions.block_shared = true;
        actions.feat_under_block = under_block;
        held.iter()
            .for_each(|action| actions.set_held(*action, true));
        let look = Look {
            pitch: 0.0,
            yaw: 0.0,
        };
        let uses = (&Default::default(), &Default::default());
        let in_hand = InHand {
            rules: DuelAdvanced,
            blade: matches!(hand, Hand::Lightsaber | Hand::Blade),
            saber: matches!(hand, Hand::Lightsaber),
            blaster: matches!(hand, Hand::Blaster),
            off_blaster: false,
            bare: false,
            single_blade: false,
        };
        let sent = player_command(&actions, look, uses, || in_hand);
        let has = |bits: u16, bit: u16| bits & bit != 0;
        [
            sent.buttons & sim::buttons::ALT_ATTACK != 0
                && (sent.buttons & sim::buttons::ATTACK != 0 || !held.contains(&Action::Kata)),
            has(sent.holds, sim::holds::AIM),
            has(sent.holds, sim::holds::FEAT),
            has(sent.holds, sim::holds::BLOCK),
        ]
    };
    // The kata's own button is both attacks, with a lightsaber alone, a block
    // held or not.
    let kata: &[Action] = &[Action::Kata];
    let kata_blocking: &[Action] = &[Action::Kata, Action::Block];
    let throw: &[Action] = &[Action::DuelAltAttack];
    let blocking: &[Action] = &[Action::Attack, Action::Block];
    // Each case: what is in hand, what is held, whether the pad's chord of
    // the attack under the block is held, and whether the command then
    // carries the alternate attack, the aim, the feat attack and the block.
    let cases: [(Hand, &[Action], bool, [bool; 4]); 16] = [
        (Hand::Lightsaber, kata, false, [true, false, false, false]),
        (
            Hand::Lightsaber,
            kata_blocking,
            false,
            [true, false, false, true],
        ),
        (Hand::Blade, kata, false, [false; 4]),
        (Hand::Blaster, kata, false, [false; 4]),
        (Hand::Empty, kata, false, [false; 4]),
        (
            Hand::Blaster,
            &[Action::Aim],
            false,
            [false, true, false, false],
        ),
        (Hand::Blaster, throw, false, [false, false, true, false]),
        (Hand::Lightsaber, throw, false, [true, false, false, false]),
        (Hand::Blade, throw, false, [true, false, false, false]),
        (Hand::Empty, throw, false, [true, false, false, false]),
        (Hand::Blaster, blocking, true, [false, false, true, true]),
        (
            Hand::Lightsaber,
            blocking,
            true,
            [false, false, false, true],
        ),
        (Hand::Blade, blocking, true, [false, false, false, true]),
        (Hand::Empty, blocking, true, [false, false, false, true]),
        (
            Hand::Blaster,
            &[Action::AltAttack, Action::Block, Action::Aim],
            false,
            [true, true, false, false],
        ),
        (
            Hand::Lightsaber,
            &[Action::DuelAltAttack, Action::Attack],
            false,
            [true, false, false, false],
        ),
    ];
    let wrong: Vec<String> = cases
        .iter()
        .filter_map(|(hand, held, under_block, wanted)| {
            let sent = command(*hand, held, *under_block);
            (sent != *wanted).then(|| {
                format!(
                    "{hand:?} {held:?} under block {under_block}: (alt, aim, feat, block) {sent:?}"
                )
            })
        })
        .collect();
    check(
        wrong.is_empty(),
        format!("{} cases, wrong {wrong:?}", cases.len()),
    )
}

/// The old files that `layout_8` loads, each with its name, its layout, its
/// bindings, and the bindings it then has: the keys of Aim, the alternate
/// attack and the saber throw, kata and ranged feat action, and the chords
/// of Aim and that action. An empty binding is none.
type OldFile = (
    &'static str,
    &'static str,
    &'static [(&'static str, &'static str)],
    [&'static str; 5],
);

/// The bindings an old file with nothing rebound on these rows ends with.
const UNTOUCHED: [&str; 5] = [
    "MouseRight",
    "MouseRight",
    "KeyR",
    "LeftTrigger2",
    "LB+RightTrigger2",
];

const OLD_FILES: [OldFile; 15] = [
    ("nothing rebound", "5", &[], UNTOUCHED),
    (
        "a removed action's key left on R",
        "5",
        &[("key.lightning", "KeyR")],
        UNTOUCHED,
    ),
    (
        "a reversed mouse",
        "5",
        &[
            ("key.attack", "MouseRight"),
            ("key.alt_attack", "MouseLeft"),
        ],
        [
            "MouseLeft",
            "MouseLeft",
            "KeyR",
            "LeftTrigger2",
            "LB+RightTrigger2",
        ],
    ),
    (
        "Kick on R",
        "5",
        &[("key.kick", "KeyR"), ("key.duel_alt_attack", "KeyG")],
        [
            "MouseRight",
            "MouseRight",
            "KeyG",
            "LeftTrigger2",
            "LB+RightTrigger2",
        ],
    ),
    (
        "Use on the right mouse button",
        "5",
        &[
            ("key.use", "MouseRight"),
            ("key.alt_attack", "none"),
            ("key.block", "none"),
        ],
        ["", "", "KeyR", "LeftTrigger2", "LB+RightTrigger2"],
    ),
    (
        "the alternate attack on Y",
        "5",
        &[("pad.alt_attack", "North"), ("pad.leader", "LeftTrigger2")],
        [
            "MouseRight",
            "MouseRight",
            "KeyR",
            "North",
            "LB+RightTrigger2",
        ],
    ),
    ("nothing rebound", "6", &[], UNTOUCHED),
    (
        "Feat attack on O, Saber throw and kata unbound",
        "6",
        &[("key.feat_attack", "KeyO"), ("key.duel_alt_attack", "none")],
        [
            "MouseRight",
            "MouseRight",
            "KeyO",
            "LeftTrigger2",
            "LB+RightTrigger2",
        ],
    ),
    (
        "both rebound",
        "6",
        &[
            ("key.feat_attack", "KeyO"),
            ("key.duel_alt_attack", "F3"),
            ("pad.feat_attack", "LB+DPadRight"),
            ("pad.duel_alt_attack", "LB+DPadLeft"),
        ],
        [
            "MouseRight",
            "MouseRight",
            "F3",
            "LeftTrigger2",
            "LB+DPadLeft",
        ],
    ),
    (
        "Feat attack's chord moved, Saber throw and kata without one",
        "6",
        &[
            ("pad.feat_attack", "LB+DPadLeft"),
            ("pad.duel_alt_attack", "none"),
        ],
        [
            "MouseRight",
            "MouseRight",
            "KeyR",
            "LeftTrigger2",
            "LB+DPadLeft",
        ],
    ),
    (
        "both unbound, Kick on R",
        "6",
        &[
            ("key.feat_attack", "none"),
            ("key.duel_alt_attack", "none"),
            ("key.kick", "KeyR"),
        ],
        [
            "MouseRight",
            "MouseRight",
            "",
            "LeftTrigger2",
            "LB+RightTrigger2",
        ],
    ),
    (
        "Saber throw and kata on R, Feat attack unbound, an old Force key on R",
        "6",
        &[
            ("key.duel_alt_attack", "KeyR"),
            ("pad.duel_alt_attack", "none"),
            ("key.feat_attack", "none"),
            ("key.lightning", "KeyR"),
        ],
        UNTOUCHED,
    ),
    (
        "the action bar's layout 6 with a reversed mouse",
        "6",
        &[
            ("key.attack", "MouseRight"),
            ("key.alt_attack", "MouseLeft"),
            ("key.bar_7", "Digit7"),
        ],
        [
            "MouseLeft",
            "MouseLeft",
            "KeyR",
            "LeftTrigger2",
            "LB+RightTrigger2",
        ],
    ),
    ("nothing rebound", "7", &[], UNTOUCHED),
    (
        "Aim on the left mouse button, the merged action unbound",
        "7",
        &[
            ("key.aim", "MouseLeft"),
            ("key.attack", "MouseRight"),
            ("key.alt_attack", "MouseLeft"),
            ("key.duel_alt_attack", "none"),
            ("pad.duel_alt_attack", "LB+DPadLeft"),
        ],
        ["MouseLeft", "MouseLeft", "", "LeftTrigger2", "LB+DPadLeft"],
    ),
];

/// A file of layout 5, 6 or 7 loads as layout 8 (`OLD_FILES`). The files
/// of layout 6 are the action bar's layout 6 and the test builds' layout 6,
/// which had Aim and Feat attack. The files of layout 7 are the test builds'
/// layout 7, which had Feat attack merged already and keep what they bind.
/// The alternate attack keeps its binding. Aim takes the alternate attack's
/// key or chord where a file of layout 5 or 6 names one and no Aim, and its
/// default otherwise. On each
/// device, the saber throw, kata and ranged feat action keeps the binding of
/// Saber throw and kata where the file names one that is not unbound. Then
/// it takes the binding of Feat attack where the file names one that is not
/// unbound, and its default otherwise. An action is left unbound where
/// another action of the file is on its default. The saved file names no
/// Feat attack. No key or chord ends on two actions unless `SHARES` lets
/// them share it.
fn layout_8() -> Result<String, String> {
    let wrong: Vec<String> = OLD_FILES
        .iter()
        .filter_map(|(name, old, bindings, wanted)| {
            let file: Vec<(&str, &str)> = [("keys.layout", *old)]
                .into_iter()
                .chain(bindings.iter().copied())
                .collect();
            let (settings, saved) = loaded("old-layout", &file);
            // The keys are in use; the pad's chords are Old Controls'
            // (`old_controls_of`), Default being in use.
            let pad = old_controls_of(&settings);
            let [aim, alt, merged] = ["aim", "alt_attack", "duel_alt_attack"].map(|name| {
                let key = bound(&settings, name).map_or_else(String::new, |(key, _)| key);
                let chord = bound(&pad, name).map_or_else(String::new, |(_, chord)| chord);
                (key, chord)
            });
            let seen = [
                aim.0.as_str(),
                alt.0.as_str(),
                merged.0.as_str(),
                aim.1.as_str(),
                merged.1.as_str(),
            ];
            let clashed = all_clashes(&settings);
            let layout = saved.get("keys.layout").cloned();
            let feat: Vec<&String> = saved.keys().filter(|key| key.ends_with(".feat_attack")).collect();
            (seen != *wanted
                || !clashed.is_empty()
                || !feat.is_empty()
                || layout.as_deref() != Some(KEY_LAYOUT.1))
            .then(|| {
                format!(
                    "{name} (layout {old}): bound {seen:?}, clashes {clashed:?}, left {feat:?}, saved layout {layout:?}"
                )
            })
        })
        .collect();
    check(
        wrong.is_empty(),
        format!("{} files, wrong {wrong:?}", OLD_FILES.len()),
    )
}

/// A fresh settings file puts the ten action bar slots on the keys 1 to 9
/// and 0,
/// the power wheel on F, and the hands and the next feat attack on the keys
/// the removed actions left. On the pad, LB with A, B, X and Y uses the
/// first four slots, RB held opens the wheel, LB alone blocks, and the
/// D-pad's up tapped is the next feat attack. The bar setup has no key; on
/// the pad it is LB with Select held. No key or chord is on two actions unless `SHARES` lets them
/// share it.
fn bar_defaults() -> Result<String, String> {
    let settings = Settings::defaults();
    let wanted = [
        ("bar_1", "Action bar slot 1", "Digit1", "LB+South"),
        ("bar_2", "Action bar slot 2", "Digit2", "LB+East"),
        ("bar_3", "Action bar slot 3", "Digit3", "LB+West"),
        ("bar_4", "Action bar slot 4", "Digit4", "LB+North"),
        ("bar_5", "Action bar slot 5", "Digit5", "SecondSet+South"),
        ("bar_6", "Action bar slot 6", "Digit6", "SecondSet+East"),
        ("bar_7", "Action bar slot 7", "Digit7", "SecondSet+West"),
        ("bar_8", "Action bar slot 8", "Digit8", "SecondSet+North"),
        ("bar_9", "Action bar slot 9", "Digit9", ""),
        ("bar_10", "Action bar slot 10", "Digit0", ""),
        ("wheel", "Power wheel", "KeyF", "RightTrigger:Hold"),
        ("bar_setup", "Action bar setup", "", "LB+Select"),
        ("right_hand", "Right hand", "BracketRight", ""),
        ("left_hand", "Left hand", "BracketLeft", ""),
        ("next_feat", "Next feat attack", "KeyT", "DPadUp"),
        (
            "block",
            "Block (Advanced rules)",
            "MouseRight",
            "LeftTrigger",
        ),
    ];
    let rows = settings.rows();
    let wrong = unlike_defaults(&settings, &wanted);
    let removed = [
        "power",
        "next_power",
        "previous_power",
        "medpac",
        "stim",
        "shield",
        "grenade",
        "lay_mine",
    ];
    let left: Vec<&str> = removed
        .into_iter()
        .filter(|name| rows.iter().any(|row| row.action == *name))
        .collect();
    let clashed = all_clashes(&settings);
    check(
        wrong.is_empty() && left.is_empty() && clashed.is_empty(),
        format!("wrong {wrong:?}, removed still listed {left:?}, clashes {clashed:?}"),
    )
}

/// A file of layout 3 that bound the medpac to 3, the selected power to F,
/// Use to 1 and the right hand to E loads. Use stays on 1, so the first bar
/// slot has no key; the third slot and the wheel take the keys the medpac
/// and the power left. The left hand and the next feat attack, kept on their
/// old defaults, move to the new ones. Layout 4 dropped the chords with RB
/// as their button, so Use, rebound to RB alone, gets back its default
/// chord, X, and Security, rebound to LB with RB, gets back its default, LB
/// with the D-pad's down. Layout 5 put the next feat attack on the D-pad's
/// up and the third bar slot on LB with X. So Jump, rebound to the D-pad's
/// up, and Low ready or holster weapon, rebound to LB with X, get back their
/// defaults, A and the D-pad's down. The wheel takes its default, RB held.
/// The controller's bindings are then kept as the saved preset Old
/// Controls, and those in use take today's defaults (`save_original`):
/// Security with no chord (Use's button held on a lock does it), and Low
/// ready or holster on the D-pad's down held. Nothing ends on two actions,
/// and the file is saved with the layout now (`KEY_LAYOUT`) and without
/// the removed actions.
fn old_layout_file() -> Result<String, String> {
    let (settings, saved) = loaded(
        "old-layout",
        &[
            ("keys.layout", "3"),
            ("key.medpac", "Digit3"),
            ("key.power", "KeyF"),
            ("key.use", "Digit1"),
            ("key.right_hand", "KeyE"),
            ("key.left_hand", "Digit2"),
            ("key.next_feat", "Digit6"),
            ("pad.jump", "DPadUp"),
            ("pad.next_power", "South"),
            ("pad.use", "RightTrigger"),
            ("pad.security", "LB+RightTrigger"),
            ("pad.holster", "LB+West"),
        ],
    );
    let wanted = [
        ("key.use", "Digit1"),
        ("key.bar_1", ""),
        ("key.bar_3", "Digit3"),
        ("key.wheel", "KeyF"),
        ("key.right_hand", "KeyE"),
        ("key.left_hand", "BracketLeft"),
        ("key.next_feat", "KeyT"),
        ("pad.jump", "South"),
        ("pad.wheel", "RightTrigger:Hold"),
        ("pad.use", "West"),
        ("pad.security", ""),
        ("pad.holster", "DPadDown:Hold"),
    ];
    let seen = wanted.map(|(setting, _)| {
        let (device, name) = setting.split_once('.').expect("a binding's setting");
        bound(&settings, name).map(|(key, chord)| if device == "key" { key } else { chord })
    });
    let wanted = wanted.map(|(_, binding)| Some(binding.to_string()));
    let clashed = all_clashes(&settings);
    let layout = saved.get("keys.layout").cloned();
    let retired = ["key.medpac", "key.power", "pad.next_power"]
        .iter()
        .all(|name| !saved.contains_key(*name));
    check(
        seen == wanted && clashed.is_empty() && layout.as_deref() == Some(KEY_LAYOUT.1) && retired,
        format!(
            "bound {seen:?}, clashes {clashed:?}, saved layout {layout:?}, removed ones dropped {retired}"
        ),
    )
}

/// The first bar slot on the mouse's back side button and the wheel on its
/// forward one load from a file and show in the key mapping's rows.
fn mouse_button_binding() -> Result<String, String> {
    let (settings, _) = loaded(
        "mouse-bar",
        &[
            ("keys.layout", "4"),
            ("key.bar_1", "MouseBack"),
            ("key.wheel", "MouseForward"),
        ],
    );
    let seen = ["bar_1", "wheel"].map(|name| bound(&settings, name).map(|(key, _)| key));
    check(
        seen == [Some("MouseBack".into()), Some("MouseForward".into())],
        format!("bound {seen:?}"),
    )
}

/// A file of layout 5, 6 or 7 that bound the map to 7 and names no slots
/// 7 to 10 loads. A file of layout 5 is older than the slots. The test
/// builds wrote files of layouts 6 and 7 without the slots. The map stays
/// on 7, so the seventh bar slot has no key. The eighth, ninth and tenth
/// slots take the keys 8, 9 and 0. No key ends on two actions, and the file
/// is saved with the layout now (`KEY_LAYOUT`).
fn added_slots_file() -> Result<String, String> {
    let wanted = [
        ("map", "Digit7"),
        ("bar_7", ""),
        ("bar_8", "Digit8"),
        ("bar_9", "Digit9"),
        ("bar_10", "Digit0"),
    ];
    let layouts = ["5", "6", "7"];
    let wrong: Vec<String> = layouts
        .iter()
        .filter_map(|old| {
            let (settings, saved) = loaded(
                "added-slots",
                &[("keys.layout", old), ("key.map", "Digit7")],
            );
            let seen = wanted.map(|(name, _)| bound(&settings, name).map(|(key, _)| key));
            let clashed = clashes(&settings.rows());
            let layout = saved.get("keys.layout").cloned();
            (seen != wanted.map(|(_, key)| Some(key.to_string()))
                || !clashed.is_empty()
                || layout.as_deref() != Some(KEY_LAYOUT.1))
            .then(|| {
                format!(
                    "layout {old}: bound {seen:?}, clashes {clashed:?}, saved layout {layout:?}"
                )
            })
        })
        .collect();
    check(
        wrong.is_empty(),
        format!("{} files, wrong {wrong:?}", layouts.len()),
    )
}

/// The bindings layout 5 leaves to a file of layout 4, each with its saved
/// chord (empty for none saved) and the chord it has after the load (empty
/// for none). The first bar slot's old default (RB with A) names no chord
/// now, and Low ready or holster weapon's old default (LB with A) is the first
/// bar slot's now, so both take their new defaults. Stealth, rebound to RB
/// with the left stick, gets back its default. Next Form, rebound to the
/// D-pad's down, which is now Low ready or holster weapon's default, gets back
/// its own. Jump, rebound to LB with Y, which is now the fourth bar slot's,
/// would get back A. Switch party leader was rebound to A, so Jump is left
/// unbound instead.
const LAYOUT_4_PADS: [(&str, &str, &str); 7] = [
    ("pad.bar_1", "RB+South", "LB+South"),
    ("pad.holster", "LB+South", "DPadDown"),
    ("pad.stealth", "RB+LeftThumb", "LeftThumb"),
    ("pad.next_form", "DPadDown", "LB+LeftThumb"),
    ("pad.jump", "LB+North", ""),
    ("pad.leader", "South", "South"),
    ("pad.bar_4", "", "LB+North"),
];

/// A file of layout 4 loads with its controller chords brought to layout 5
/// (`LAYOUT_4_PADS`), kept in Old Controls with Default in use
/// (`save_original`). No chord ends on two actions there, and the file is
/// saved with the layout now (`KEY_LAYOUT`).
fn old_pad_file() -> Result<String, String> {
    let file: Vec<(&str, &str)> = [("keys.layout", "4")]
        .into_iter()
        .chain(
            LAYOUT_4_PADS
                .iter()
                .filter(|(_, saved, _)| !saved.is_empty())
                .map(|(setting, saved, _)| (*setting, *saved)),
        )
        .collect();
    let (settings, saved) = loaded("layout-4-pad", &file);
    // The file's chords are kept in Old Controls (`old_controls_of`), Default
    // being in use.
    let kept = old_controls_of(&settings);
    let wrong: Vec<String> = LAYOUT_4_PADS
        .iter()
        .filter_map(|(setting, _, wanted)| {
            let name = setting.strip_prefix("pad.")?;
            let seen = bound(&kept, name).map(|(_, chord)| chord);
            (seen.as_deref() != Some(*wanted)).then(|| format!("{name} on {seen:?}"))
        })
        .collect();
    let clashed = clashes(&kept.pad_rows());
    let layout = saved.get("keys.layout").cloned();
    check(
        wrong.is_empty() && clashed.is_empty() && layout.as_deref() == Some(KEY_LAYOUT.1),
        format!("wrong {wrong:?}, clashes {clashed:?}, saved layout {layout:?}"),
    )
}

/// Through play's reading of the pad (`sample`): A with LB held uses the
/// first bar slot and does not jump, and A alone jumps. A with RB held
/// jumps too, because RB is no layer. A keeps the layer it went down on
/// until it is let go, so letting go of LB first never jumps. `LB+South`
/// reads back by its name.
fn lb_layer() -> Result<String, String> {
    use bevy::input::gamepad::GamepadButton::{LeftTrigger as Lb, RightTrigger as Rb, South as A};
    let (mut world, pad) = crate::pad::probes::PadWorld::sampling();
    let bar = pad_action("pad.bar_1");
    // Each case: its buttons pressed and let go in turn, whether each of the
    // first bar slot and Jump is pressed on some frame, and whether Jump is
    // held or pressed on some frame.
    type Case = (
        &'static str,
        &'static [(GamepadButton, bool)],
        [bool; 2],
        bool,
    );
    let cases: [Case; 4] = [
        (
            "LB with A",
            &[(Lb, true), (A, true), (A, false), (Lb, false)],
            [true, false],
            false,
        ),
        ("A alone", &[(A, true), (A, false)], [false, true], true),
        (
            "RB with A",
            &[(Rb, true), (A, true), (A, false), (Rb, false)],
            [false, true],
            true,
        ),
        (
            "LB let go before A",
            &[(Lb, true), (A, true), (Lb, false), (A, false)],
            [true, false],
            false,
        ),
    ];
    let watched = [bar, Some(Action::Jump)];
    let wrong: Vec<String> = cases
        .iter()
        .filter_map(|(name, steps, pressed, jumped)| {
            let frames: Vec<crate::pad::Actions> = steps
                .iter()
                .map(|(button, down)| {
                    world.button(pad, *button, *down);
                    world.actions()
                })
                .collect();
            let seen = watched.map(|action| {
                action.is_some_and(|action| frames.iter().any(|frame| frame.pressed(action)))
            });
            let jump = frames
                .iter()
                .any(|frame| frame.held(Action::Jump) || frame.pressed(Action::Jump));
            (seen != *pressed || jump != *jumped)
                .then(|| format!("{name}: pressed {seen:?}, jumped {jump}"))
        })
        .collect();
    let named = crate::pad::Chord::named("LB+South").map(crate::pad::Chord::name);
    check(
        wrong.is_empty() && named.as_deref() == Some("LB+South"),
        format!(
            "{} cases, wrong (bar slot 1, jump) {wrong:?}; LB+South read as {named:?}",
            cases.len()
        ),
    )
}

pub(super) fn file_checks() -> sim::probe::Checks {
    let folder = std::env::temp_dir().join(format!("kjk-settings-file-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let checks: sim::probe::Checks = [
        ("settings cut short", &b"{\"display.vsync\": \"tr"[..]),
        (
            "settings of the wrong type",
            &b"{\"display.vsync\": false}"[..],
        ),
        ("settings not text", &[0xff, 0xfe, 0x00][..]),
    ]
    .into_iter()
    .enumerate()
    .map(|(n, (name, bytes))| (name, unreadable(&folder.join(n.to_string()), bytes)))
    .collect();
    let _ = std::fs::remove_dir_all(&folder);
    let mut checks = checks;
    checks.extend([
        ("advanced_rules_need_no_mod", advanced_without_mod()),
        ("old_mda_setting_retired", old_mda_retired()),
        ("stance_sets_setting", stance_sets_setting()),
        ("targeted_blocks_setting_ignored", targeted_blocks_ignored()),
        (
            "menu tabs remembered across a reload",
            menu_tabs_remembered(),
        ),
        ("camera_defaults", camera_defaults()),
        ("edit_shows_custom_page", edit_shows_custom_page()),
        ("custom_never_lost", custom_never_lost()),
        ("custom_saved_beside_kept", custom_saved_beside_kept()),
        ("custom_kept_through_resend", custom_kept_through_resend()),
        ("base_kept_without_its_mod", base_kept_without_its_mod()),
        ("mode_default_on_several_buttons", mode_default_matches()),
        (
            "old_controls_follow_their_modifier",
            old_modifier_followed(),
        ),
        ("sets_rebuilt_reach_play", sets_rebuilt_reach_play()),
        ("keys_follow_the_modes_defaults", keys_follow_defaults()),
        ("walking_keys_win", walking_keys_win()),
        ("minigame_has_every_control", minigame_has_all()),
        ("mods_rows_stay_shown", mods_rows_stay()),
        ("new presets count up as they are saved", presets_count_up()),
        (
            "controller bindings kept per set of controls",
            pad_sets_apart(),
        ),
    ]);
    checks
}

/// A binding changed on the Bindings tab while both tabs show the preset
/// in use makes Custom bindings, and both tabs then show them: the page
/// shown moves to the Custom bindings' page (`PAD_YOURS`), so the tabs
/// never show the preset left behind as one to apply, with its old
/// bindings. A page shown of another preset (browsed) stays as it is. A
/// control of the mode's own (Classic's Queue clear) does the same.
fn edit_shows_custom_page() -> Result<String, String> {
    use ui::screens::key_mapping::{PAD_PAGE, PAD_YOURS};
    let mut settings = Settings::defaults();
    settings.apply(PAD_PAGE, "default");
    settings.apply("pad.crouch", "North");
    let moved = settings.pad_saved().1;
    let mut browsing = Settings::defaults();
    browsing.apply(PAD_PAGE, "lt_block");
    browsing.apply("pad.crouch", "North");
    let kept = browsing.pad_saved().1;
    let mut classic = Settings::defaults();
    classic.apply(PAD_LIVE, "kjk.kotor.classic_rtwp");
    classic.apply(PAD_PAGE, "default");
    classic.apply("modpad.kjk.kotor.classic_rtwp.queue_clear", "LB+East");
    let own = classic.pad_saved().1;
    check(
        moved == PAD_YOURS && kept == "lt_block" && own == PAD_YOURS,
        format!(
            "page after an edit on Default's page: {moved:?}; on LT Block's: {kept:?}; of Classic's own control: {own:?}"
        ),
    )
}

/// Custom bindings are never lost unasked:
/// - In use, with an edit made on another preset's page: what Save as new
///   preset in the question does (`question::replace_yours`) saves them, and
///   the edit is then made on that preset.
/// - Kept aside, with the preset in use deleted and another applied: they are
///   saved as a preset, and the deleted one's buttons are the ones kept.
fn custom_never_lost() -> Result<String, String> {
    use ui::screens::key_mapping::{PAD_PRESET_DELETE, PAD_YOURS, PAD_YOURS_SAVE};
    let lt_block = PAD_PRESETS[1].0;
    let value = |settings: &Settings, key: &str| settings.value(key).unwrap_or("").to_string();
    let mut edited = Settings::defaults();
    edited.apply("pad.jump", "North");
    edited.apply(PAD_PRESET, lt_block);
    edited.apply(PAD_YOURS_SAVE, "custom_1");
    edited.apply("pad.kick", "DPadUp");
    let on_page = (
        value(&edited, "pad.jump") != "North",
        value(&edited, "pad.kick"),
        edited.pad_base_name(),
    );
    edited.apply(PAD_PRESET, "custom_1");
    let saved = value(&edited, "pad.jump");
    let mut deleted = Settings::defaults();
    deleted.apply("pad.crouch", "none");
    deleted.apply(PAD_PRESET_SAVE, "custom_1");
    deleted.apply(PAD_PRESET, "default");
    deleted.apply("pad.jump", "North");
    deleted.apply(PAD_PRESET, "custom_1");
    deleted.apply(PAD_PRESET_DELETE, "custom_1");
    deleted.apply(PAD_PRESET, "default");
    let now = deleted.pad_preset_name();
    let mut theirs = deleted.clone();
    theirs.apply(PAD_PRESET, "custom_1");
    let rescued = value(&theirs, "pad.jump");
    deleted.apply(PAD_PRESET, PAD_YOURS);
    let kept = (
        value(&deleted, "pad.jump") != "North",
        value(&deleted, "pad.crouch"),
    );
    check(
        on_page == (true, "DPadUp".to_string(), lt_block.to_string())
            && saved == "North"
            && now == "default"
            && rescued == "North"
            && kept == (true, "none".to_string()),
        format!(
            "edited on LT Block's page {on_page:?}, saved Jump on {saved:?}; deleted, {now:?} in use, Jump saved on {rescued:?}, kept {kept:?}"
        ),
    )
}

/// Custom bindings in use beside others kept aside, as the saved preset in use
/// deleted leaves them, with an edit on LT Block's page answered by Save as new
/// preset: both are saved, and the edit is made. With one slot left, which the
/// older ones take, those in use stay kept and the edit is refused.
fn custom_saved_beside_kept() -> Result<String, String> {
    use ui::screens::key_mapping::{PAD_PRESET_DELETE, PAD_YOURS_SAVE, custom_name};
    let lt_block = PAD_PRESETS[1].0;
    let mut start = Settings::defaults();
    start.apply("pad.crouch", "none");
    start.apply(PAD_PRESET_SAVE, "custom_1");
    start.apply(PAD_PRESET, "default");
    start.apply("pad.jump", "North");
    start.apply(PAD_PRESET, "custom_1");
    start.apply(PAD_PRESET_DELETE, "custom_1");
    let answer = |settings: &mut Settings, slot: usize| {
        settings.apply(PAD_PRESET, lt_block);
        settings.apply(PAD_YOURS_SAVE, &custom_name(slot));
        settings.apply("pad.kick", "DPadUp");
    };
    let saved = |settings: &Settings, name: &str, value: &str| {
        (1..=PAD_CUSTOM_MAX).any(|slot| settings.value(&custom_key(slot, name)) == Some(value))
    };
    let mut both = start.clone();
    answer(&mut both, 1);
    let room = (
        saved(&both, "pad.jump", "North"),
        saved(&both, "pad.crouch", "none"),
        both.value("pad.kick") == Some("DPadUp"),
        both.pad_saved().0.map(|(_, _, preset)| preset),
    );
    let mut full = start;
    for slot in 1..PAD_CUSTOM_MAX {
        full.values
            .insert(custom_key(slot, PAD_MODIFIER), "LeftTrigger".into());
    }
    answer(&mut full, PAD_CUSTOM_MAX);
    let refused = (
        saved(&full, "pad.jump", "North"),
        full.yours_kept() && full.value(&yours_key("pad.crouch")) == Some("none"),
        full.value("pad.kick") != Some("DPadUp"),
    );
    // The next change is made again.
    full.apply(PAD_SNAPSHOT, "");
    full.apply("pad.kick", "DPadUp");
    let after = full.value("pad.kick") == Some("DPadUp");
    check(
        room == (true, true, true, Some("custom_2".to_string()))
            && refused == (true, true, true)
            && after,
        format!("with room {room:?}; with one slot {refused:?}, then edited {after}"),
    )
}

/// A controller binding sent again as it is, as Discard changes on Mouse and
/// Keyboard sends them, leaves the Custom bindings kept aside. One changed
/// replaces them.
fn custom_kept_through_resend() -> Result<String, String> {
    use ui::screens::key_mapping::PAD_PRESET_DELETE;
    let mut settings = Settings::defaults();
    settings.apply("pad.crouch", "none");
    settings.apply(PAD_PRESET_SAVE, "custom_1");
    settings.apply(PAD_PRESET, "default");
    settings.apply("pad.jump", "North");
    settings.apply(PAD_PRESET, "custom_1");
    settings.apply(PAD_PRESET_DELETE, "custom_1");
    let before = settings.yours_kept();
    for (name, value) in settings.pad_bindings() {
        settings.apply(&name, &value);
    }
    let resent = settings.yours_kept();
    settings.apply("pad.kick", "DPadUp");
    let edited = settings.yours_kept();
    check(
        (before, resent, edited) == (true, true, false),
        format!("kept {before}, sent again {resent}, after an edit {edited}"),
    )
}

/// The preset a mod adds to Jedi Academy's controls stays the one the Custom
/// bindings come from while its mod is not read, as at the main menu: through
/// the display's reset, the controller menu opening, a slider, an edit, and the
/// bindings kept aside and put back.
fn base_kept_without_its_mod() -> Result<String, String> {
    use ui::screens::key_mapping::PAD_YOURS;
    let ja = || ui::vm::PadSet {
        id: crate::combat_modes::PAD_SET_JA.into(),
        binds: true,
        ..Default::default()
    };
    let with = [ui::vm::PadSet {
        presets: vec![ui::vm::SetPreset {
            title: "Lefty".into(),
            binds: vec![("jump".into(), "North".into())],
            ..Default::default()
        }],
        ..ja()
    }];
    let mut settings = Settings::defaults();
    settings.note_pad_sets(&with);
    settings.apply(PAD_PRESET, "set_1");
    settings.apply("pad.crouch", "none");
    let first = settings.pad_base_name();
    settings.note_pad_sets(&[ja()]);
    let mut wrong = Vec::new();
    for (key, value) in [
        ("reset", "display"),
        (PAD_SNAPSHOT, ""),
        ("pad.deadzone", "20"),
        ("pad.kick", "none"),
        (PAD_PRESET, "default"),
        (PAD_PRESET, PAD_YOURS),
    ] {
        settings.apply(key, value);
        let mut back = settings.clone();
        back.note_pad_sets(&with);
        let base = if value == "default" {
            back.yours_base().unwrap_or_else(String::new)
        } else {
            back.pad_base_name()
        };
        if base != "set_1" {
            wrong.push(format!("{key} {value}: {base:?}"));
        }
    }
    check(
        first == "set_1" && wrong.is_empty(),
        format!("first {first:?}; lost by {wrong:?}"),
    )
}

/// A combat mode's default on several buttons, and one that replaces a default
/// on several (Next power's), are its Default's and LT Block's: each applied is
/// the preset in use, and no Custom bindings are kept for it.
fn mode_default_matches() -> Result<String, String> {
    let set = ui::vm::PadSet {
        id: "wing".into(),
        binds: true,
        defaults: vec![
            ("jump".into(), "South,RightThumb:Hold".into()),
            ("next_power".into(), "LB+North".into()),
        ],
        ..Default::default()
    };
    let mut settings = Settings::defaults();
    settings.note_pad_sets(&[set]);
    settings.apply(PAD_LIVE, "wing");
    let mut named = vec![settings.pad_preset_name()];
    for (preset, _) in PAD_PRESETS {
        settings.apply(PAD_PRESET, preset);
        named.push(settings.pad_preset_name());
    }
    let jumps = settings.pads().chords(Action::Jump).len();
    check(
        named == ["default", "default", "lt_block"] && !settings.yours_kept() && jumps == 2,
        format!(
            "named {named:?}, Custom bindings kept {}, Jump on {jumps} buttons",
            settings.yours_kept()
        ),
    )
}

/// Old Controls of a player who had the chord modifier on LT: Second set is on
/// LT with RB, so that LB held leaves RB to the power wheel, or on no button
/// where they had another action there.
fn old_modifier_followed() -> Result<String, String> {
    use bevy::input::gamepad::GamepadButton::{LeftTrigger, LeftTrigger2, RightTrigger};
    let on_lt = crate::pad::Chord {
        modifier: Some(LeftTrigger2),
        button: RightTrigger,
        held: false,
    };
    let taken_by = on_lt.name();
    let moved = [
        ("keys.layout", "15"),
        ("pad.modifier", "LeftTrigger2"),
        ("pad.block", "LeftTrigger2"),
        ("pad.aim", "LeftTrigger"),
        ("pad.alt_attack", "LeftTrigger"),
    ];
    let kept = |name: &str, more: &[(&str, &str)]| {
        let file: Vec<(&str, &str)> = moved.iter().chain(more).copied().collect();
        old_controls_of(&loaded(name, &file).0).pads()
    };
    let free = kept("old-modifier", &[]);
    let taken = kept("old-modifier-taken", &[("pad.map", &taken_by)]);
    let with_lb = (ACTIONS.iter()).any(|(action, ..)| {
        (free.chords(*action).iter())
            .any(|chord| chord.modifier == Some(LeftTrigger) && chord.button == RightTrigger)
    });
    let (own, theirs) = (
        free.chord(Action::SecondSet),
        taken.chord(Action::SecondSet),
    );
    check(
        own == Some(crate::pad::Chord {
            held: true,
            ..on_lt
        }) && !with_lb
            && theirs.is_none()
            && taken.chord(Action::Map) == Some(on_lt),
        format!("Second set {own:?}, LB with RB bound {with_lb}; with Map there {theirs:?}"),
    )
}

/// The sets of controls published again, as a session starts, reach play the
/// same frame: a mode's own button on the bumper, moved with the chord modifier,
/// is where the menu has it. An empty list, between two sessions, changes none.
fn sets_rebuilt_reach_play() -> Result<String, String> {
    use session::mod_hooks::{ModInputs, ResolvedModInput, ResolvedModInputKind};
    const GO: &str = "modpad.wing.go";
    let inputs = ActiveModInputs(ModInputs {
        entries: vec![ResolvedModInput {
            mod_id: "wing".into(),
            mod_name: "wing".into(),
            mod_index: 0,
            input_id: "go".into(),
            setting_key: "modkey.wing.go".into(),
            name: "Go".into(),
            default_key: None,
            default_gamepad: Some("LT".into()),
            default_gamepad_guns: None,
            kind: ResolvedModInputKind::Held { bit: 0 },
        }],
        ..Default::default()
    });
    let set = ui::vm::PadSet {
        id: "wing".into(),
        binds: true,
        mods: vec!["wing".into()],
        own: vec![(GO.into(), "LeftTrigger2".into())],
        stops: vec!["jump".into()],
        ..Default::default()
    };
    let mut settings = Settings::defaults();
    settings.note_pad_sets(std::slice::from_ref(&set));
    settings.apply(PAD_LIVE, "wing");
    settings.apply(PAD_MODIFIER, "LeftTrigger2");
    let wanted = settings.mod_pads(&inputs.0).chords(0);
    settings.pad_sets.clear();
    let stale = settings.mod_pads(&inputs.0).chords(0);
    let mut app = App::new();
    app.insert_resource(settings.played_keys())
        .insert_resource(settings.played_pads())
        .insert_resource(settings.mod_keys(&inputs.0))
        .insert_resource(settings.mod_pads(&inputs.0))
        .insert_resource(settings)
        .insert_resource(inputs)
        .insert_resource(Ui::new(
            ui::screen::Stack::new(ui::screens::open),
            None,
            ui::vm::ViewModel {
                pad_sets: vec![set],
                ..Default::default()
            },
            true,
        ))
        .add_systems(Update, note_pad_sets);
    app.update();
    let chords = |app: &App| app.world().resource::<ModPadMap>().chords(0);
    let jumps = |app: &App| {
        let world = app.world();
        (world.resource::<crate::pad::PadMap>().chord(Action::Jump)).is_some()
            || world.resource::<KeyMap>().binding(Action::Jump).is_some()
    };
    let now = (chords(&app), jumps(&app));
    app.world_mut().resource_mut::<Ui>().vm.pad_sets = Vec::new();
    app.update();
    let between = (chords(&app), jumps(&app));
    check(
        stale != wanted && now == (wanted.clone(), false) && between == now,
        format!("wanted {wanted:?}, stale {stale:?}, now {now:?}, with none published {between:?}"),
    )
}

/// A mode whose own keys change, as Classic's with the Controls option: Use and
/// Solo mode move from its old defaults to its new ones, in use and kept aside,
/// and back. A key the player chose stays.
fn keys_follow_defaults() -> Result<String, String> {
    let set = |keys: &[(&str, &str)]| {
        [ui::vm::PadSet {
            id: "wing".into(),
            binds: true,
            keys: ui::vm::KeySet {
                defaults: (keys.iter())
                    .map(|(action, key)| (action.to_string(), key.to_string()))
                    .collect(),
                ..Default::default()
            },
            ..Default::default()
        }]
    };
    let own = set(&[("use", UNBOUND), ("solo", "KeyV")]);
    let plain = set(&[]);
    let keys = |settings: &Settings| {
        ["use", "solo", "map"].map(|name| settings.value(&format!("key.{name}")).map(String::from))
    };
    let usual = Settings::defaults();
    let mut start = Settings::defaults();
    start.note_pad_sets(&own);
    start.apply(PAD_LIVE, "wing");
    start.apply("key.map", "KeyN");
    let original = keys(&start);
    let mut wrong = Vec::new();
    for aside in [false, true] {
        let mut settings = start.clone();
        for (sets, solo) in [(&plain, usual.value("key.solo")), (&own, Some("KeyV"))] {
            if aside {
                settings.apply(PAD_LIVE, crate::combat_modes::PAD_SET_JA);
            }
            settings.note_pad_sets(sets);
            settings.apply(PAD_LIVE, "wing");
            let used = if solo == Some("KeyV") {
                Some(UNBOUND)
            } else {
                usual.value("key.use")
            };
            let now = keys(&settings);
            if now != [used, solo, Some("KeyN")].map(|key| key.map(String::from)) {
                wrong.push(format!("kept aside {aside}: {now:?}"));
            }
        }
    }
    let mut chosen = start.clone();
    chosen.apply("key.solo", "KeyJ");
    // Use's key is another's now, so Use takes none.
    chosen.apply("key.map", usual.value("key.use").unwrap_or(""));
    chosen.note_pad_sets(&plain);
    let chosen = keys(&chosen);
    check(
        wrong.is_empty()
            && original[0].as_deref() == Some(UNBOUND)
            && chosen[0].as_deref() == Some(UNBOUND)
            && chosen[1].as_deref() == Some("KeyJ"),
        format!("at first {original:?}, wrong {wrong:?}; chosen {chosen:?}"),
    )
}

/// A mode's input by default on an arrow key has no key where the player walks
/// with that arrow, in play and in the list. It has it otherwise, or where the
/// player puts it there.
fn walking_keys_win() -> Result<String, String> {
    use session::mod_hooks::{ModInputs, ResolvedModInput, ResolvedModInputKind};
    let inputs = ModInputs {
        entries: ["ArrowUp", "ArrowDown"]
            .map(|key| ResolvedModInput {
                mod_id: "wing".into(),
                mod_name: "wing".into(),
                mod_index: 0,
                input_id: key.into(),
                setting_key: format!("modkey.wing.{key}"),
                name: key.into(),
                default_key: Some(key.into()),
                default_gamepad: None,
                default_gamepad_guns: None,
                kind: ResolvedModInputKind::Held { bit: 0 },
            })
            .to_vec(),
        ..Default::default()
    };
    let set = ui::vm::PadSet {
        id: "wing".into(),
        binds: true,
        mods: vec!["wing".into()],
        ..Default::default()
    };
    let keys = |settings: &Settings| -> Vec<(bool, bool)> {
        (settings.mod_keys(&inputs).entries.iter())
            .map(|(entry, binding)| {
                let listed = (settings.rows_with_mods(&inputs).iter())
                    .any(|row| row.action == entry.setting_key && !row.key.is_empty());
                (binding.is_some(), listed)
            })
            .collect()
    };
    let (has, none) = ((true, true), (false, false));
    let mut settings = Settings::defaults();
    settings.note_pad_sets(&[set]);
    settings.apply("key.forward", "ArrowUp");
    let elsewhere = keys(&settings);
    settings.apply(PAD_LIVE, "wing");
    let usual = keys(&settings);
    settings.apply("key.forward", "ArrowUp");
    let walking = keys(&settings);
    settings.apply("modkey.wing.ArrowUp", "ArrowUp");
    let chosen = keys(&settings);
    check(
        elsewhere == [has, has]
            && usual == [has, has]
            && walking == [none, has]
            && chosen == [has, has],
        format!(
            "in another mode {elsewhere:?}, by default {usual:?}, walking on the up arrow {walking:?}, chosen {chosen:?}"
        ),
    )
}

/// A minigame has every one of the game's own controls and the left stick,
/// though the mode in use leaves them out, and after it the mode does again.
fn minigame_has_all() -> Result<String, String> {
    let mut settings = Settings::defaults();
    settings.note_pad_sets(&[ui::vm::PadSet {
        id: "wing".into(),
        binds: true,
        stops: (ACTIONS.iter())
            .map(|(_, name, ..)| name.to_string())
            .collect(),
        still: true,
        ..Default::default()
    }]);
    settings.apply(PAD_LIVE, "wing");
    let plays = |settings: &Settings| {
        let (keys, pads) = (settings.played_keys(), settings.played_pads());
        (
            [Action::Forward, Action::Attack, Action::Jump]
                .iter()
                .all(|action| keys.binding(*action).is_some()),
            [Action::Attack, Action::Jump]
                .iter()
                .all(|action| pads.chord(*action).is_some()),
            pads.still,
        )
    };
    let before = plays(&settings);
    settings.minigame = true;
    let during = plays(&settings);
    settings.minigame = false;
    let after = plays(&settings);
    let out = (false, false, true);
    check(
        before == out && during == (true, true, false) && after == out,
        format!("keys, buttons, stick still: {before:?}, in a minigame {during:?}, then {after:?}"),
    )
}

/// The camera zoomed, or Alt+Enter, brings the settings' values up to date
/// (`Settings::shown`) and leaves a mod's controls in the lists of bindings.
fn mods_rows_stay() -> Result<String, String> {
    use session::mod_hooks::{ModInputs, ResolvedModInput, ResolvedModInputKind};
    let inputs = ModInputs {
        entries: vec![ResolvedModInput {
            mod_id: "horn".into(),
            mod_name: "Horn".into(),
            mod_index: u16::MAX,
            input_id: "go".into(),
            setting_key: "modkey.horn.go".into(),
            name: "Go".into(),
            default_key: Some("KeyO".into()),
            default_gamepad: Some("LB+Y".into()),
            default_gamepad_guns: None,
            kind: ResolvedModInputKind::Held { bit: 0 },
        }],
        ..Default::default()
    };
    let mut settings = Settings::defaults();
    let stack = ui::screen::Stack::new(ui::screens::open);
    let mut ui = Ui::new(stack, None, ui::vm::ViewModel::default(), true);
    settings.shown_with_mods(&mut ui, &inputs);
    let rows = |ui: &Ui| {
        let has = |rows: &[KeyRow], key: &str| rows.iter().any(|row| row.action == key);
        (
            has(&ui.vm.keys, "modkey.horn.go"),
            has(&ui.vm.pad_keys, "modpad.horn.go"),
        )
    };
    let before = rows(&ui);
    settings.apply("display.mode", "borderless");
    settings.shown(&mut ui);
    let after = rows(&ui);
    let mode = ui.vm.settings.get("display.mode").map(String::as_str);
    check(
        before == (true, true) && after == before && mode == Some("borderless"),
        format!("rows before {before:?}, after {after:?}, the window's mode shown {mode:?}"),
    )
}

/// The controller menu and Mouse and Keyboard open on the tab last open
/// (`ui::screens::pad_menu::remembered`, `key_mapping::remembered`). A
/// fresh file opens them on Layout and Bindings. A tab pressed is saved
/// with the other settings and read again after a restart, and it changes
/// nothing else.
fn menu_tabs_remembered() -> Result<String, String> {
    use ui::screens::{key_mapping, pad_menu};
    let folder = std::env::temp_dir().join(format!("kjk-menu-tabs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
    let path = folder.join("settings.json");
    let opens = |settings: &Settings| {
        let vm = ui::vm::ViewModel {
            settings: settings.values_shown(),
            ..ui::vm::ViewModel::default()
        };
        (pad_menu::remembered(&vm), key_mapping::remembered(&vm))
    };
    let mut settings = Settings::load_from(Some(path.clone()));
    let fresh = opens(&settings);
    let before = settings.values().clone();
    settings.apply(pad_menu::TAB_SETTING, pad_menu::BINDINGS);
    settings.apply(key_mapping::TAB_SETTING, key_mapping::MOUSE);
    let mut others = settings.values().clone();
    others.retain(|key, _| key != pad_menu::TAB_SETTING && key != key_mapping::TAB_SETTING);
    let reloaded = opens(&Settings::load_from(Some(path.clone())));
    settings.apply(pad_menu::TAB_SETTING, pad_menu::SETTINGS);
    settings.apply(key_mapping::TAB_SETTING, key_mapping::NAME);
    let again = opens(&Settings::load_from(Some(path.clone())));
    // A value no tab has opens the first tab.
    settings.apply(pad_menu::TAB_SETTING, "nonsense");
    settings.apply(key_mapping::TAB_SETTING, "nonsense");
    let unknown = opens(&Settings::load_from(Some(path.clone())));
    let _ = std::fs::remove_dir_all(&folder);
    let shown =
        format!("fresh {fresh:?}, reloaded {reloaded:?}, then {again:?}, unknown {unknown:?}");
    if fresh == (pad_menu::LAYOUT, key_mapping::NAME)
        && reloaded == (pad_menu::BINDINGS, key_mapping::MOUSE)
        && again == (pad_menu::SETTINGS, key_mapping::NAME)
        && unknown == (pad_menu::LAYOUT, key_mapping::NAME)
        && others == before
    {
        Ok(shown)
    } else {
        Err(format!("{shown}; other settings kept {}", others == before))
    }
}

/// Fresh default settings play by the Advanced combat rules, with no Movie
/// Duels to look for.
fn advanced_without_mod() -> Result<String, String> {
    let settings = Settings::defaults();
    let rules = settings.saber_rules();
    check(
        rules == SaberRules::DuelAdvanced && settings.value(SABER_RULES) == Some("advanced"),
        format!(
            "default game.saber_rules = {:?}, played as {}",
            settings.value(SABER_RULES),
            rules.name()
        ),
    )
}

/// A saved `mda` or `md` is rewritten at load: to `advanced` with Movie
/// Duels installed, to `ja` without it. A second load changes nothing.
fn old_mda_retired() -> Result<String, String> {
    let wrong: Vec<String> = [(true, "advanced"), (false, "ja")]
        .into_iter()
        .flat_map(|(movie_duels, wanted)| {
            ["mda", "md"].into_iter().filter_map(move |old| {
                let mut read = BTreeMap::from([(SABER_RULES.to_string(), old.to_string())]);
                let first = retire_mda(&mut read, movie_duels);
                let again = retire_mda(&mut read, movie_duels);
                let now = read.get(SABER_RULES).map(String::as_str);
                (!(first && !again && now == Some(wanted))).then(|| {
                    format!("{old} with Movie Duels {movie_duels}: {first}, {again}, {now:?}")
                })
            })
        })
        .collect();
    check(wrong.is_empty(), wrong.join("; "))
}

/// The stance sets setting turns the sets off, and Movie Duels is still
/// needed to turn them on.
fn stance_sets_setting() -> Result<String, String> {
    let cases = [
        (None, true, true),
        (Some("false"), true, false),
        (Some("true"), true, true),
        (Some("true"), false, false),
    ];
    let wrong: Vec<String> = cases
        .into_iter()
        .filter_map(|(setting, movie_duels, wanted)| {
            let got = crate::stance_sets::wanted_with(None, setting, movie_duels);
            (got != wanted).then(|| format!("{setting:?} with Movie Duels {movie_duels}: {got}"))
        })
        .collect();
    check(wrong.is_empty(), wrong.join("; "))
}

/// Targeted blocks follow only `KJK_TARGETED_BLOCKS`. Only the value 1
/// turns them on. The settings have no default for the key of the option
/// that was removed, so a value a settings file still stores there is never
/// read.
fn targeted_blocks_ignored() -> Result<String, String> {
    let env = [None, Some("1"), Some("0")];
    let got = env.map(|env| (env, targeted_blocks_by(env.map(std::ffi::OsStr::new))));
    let want = env.map(|env| (env, env == Some("1")));
    let unread = !Settings::defaults()
        .values
        .contains_key("game.targeted_blocks");
    check(
        got == want && unread,
        format!(
            "the variable's values and whether they turn targeted blocks on: {got:?}; the option's key has no default: {unread}"
        ),
    )
}

/// A settings' file holding `bytes`, which do not read: the defaults
/// stand, the file is kept as `settings.json.bad` byte for byte, and the
/// defaults saved in its place read back, with no temporary file left.
fn unreadable(folder: &std::path::Path, bytes: &[u8]) -> Result<String, String> {
    std::fs::create_dir_all(folder).map_err(|error| error.to_string())?;
    let path = folder.join("settings.json");
    std::fs::write(&path, bytes).map_err(|error| error.to_string())?;
    let loaded = Settings::load_from(Some(path.clone()));
    let kept = std::fs::read(folder.join("settings.json.bad")).ok();
    let again = std::fs::read(&path)
        .ok()
        .and_then(|text| serde_json::from_slice::<BTreeMap<String, String>>(&text).ok());
    let mut left: Vec<String> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    left.sort();
    check(
        loaded.display() == Settings::defaults().display()
            && kept.as_deref() == Some(bytes)
            && again.is_some_and(|again| again.contains_key(HOST_ID))
            && left == ["settings.json", "settings.json.bad"],
        format!("kept {}, left {left:?}", kept.is_some()),
    )
}

/// Every key a binding may use and the mouse's buttons, side and further
/// ones among them, read back by their names.
fn input_names() -> Result<String, String> {
    let mice = [
        MouseButton::Left,
        MouseButton::Right,
        MouseButton::Middle,
        MouseButton::Back,
        MouseButton::Forward,
        MouseButton::Other(8),
    ];
    let inputs: Vec<Input> = KEYS
        .iter()
        .map(|key| Input::Key(*key))
        .chain(mice.map(Input::Mouse))
        .collect();
    let wrong: Vec<String> = inputs
        .iter()
        .filter(|input| Input::named(&input.name()) != Some(**input))
        .map(|input| input.name())
        .collect();
    let refused = Input::named("Escape").is_none() && Input::named("MouseNope").is_none();
    check(
        wrong.is_empty() && refused,
        format!(
            "{} inputs, misread {wrong:?}, Escape refused: {refused}",
            inputs.len()
        ),
    )
}

/// Bindings with modifiers read back by their names, in any order of the
/// modifiers. A modifier named twice, one not known, and a modifier key
/// with modifiers are refused.
fn chord_names() -> Result<String, String> {
    let read = ["Shift+MouseRight", "Ctrl+Alt+KeyE", "Alt+Ctrl+KeyE", "KeyW"]
        .map(|name| Binding::named(name).map(Binding::name));
    let refused = ["Shift+Shift+KeyE", "Hyper+KeyE", "Ctrl+ShiftLeft", "Shift+"]
        .iter()
        .all(|name| Binding::named(name).is_none());
    let shown = ui::screens::key_mapping::key_name("Shift+MouseRight");
    check(
        read == [
            Some("Shift+MouseRight".into()),
            Some("Ctrl+Alt+KeyE".into()),
            Some("Ctrl+Alt+KeyE".into()),
            Some("KeyW".into()),
        ] && refused
            && shown == "Shift + Right mouse",
        format!("read {read:?}, refused {refused}, shown {shown:?}"),
    )
}

/// With Use on Shift + Right mouse, Right mouse alone is the other attack.
/// Shift held with Right mouse is Use and not the other attack, and Left
/// Shift still walks. Leave on Ctrl + L does not leave on L alone.
fn chords_read() -> Result<String, String> {
    let mut map = KeyMap::default();
    let chord = |name| Binding::named(name).expect("a chord");
    map.0.insert(Action::Use, chord("Shift+MouseRight"));
    map.0.insert(Action::LeaveTalk, chord("Ctrl+KeyL"));
    let on = |keys: &[KeyCode]| {
        let (mut board, mut mouse) = (ButtonInput::default(), ButtonInput::default());
        keys.iter().for_each(|key| board.press(*key));
        mouse.press(MouseButton::Right);
        let held: Vec<Action> = map
            .read(Some(&board), Some(&mouse))
            .into_iter()
            .filter(|(action, held, _)| {
                *held && [Action::Use, Action::AltAttack, Action::Walk].contains(action)
            })
            .map(|(action, _, _)| action)
            .collect();
        (held, map.key_pressed(Action::LeaveTalk, &board))
    };
    let alone = on(&[KeyCode::KeyL]);
    let shifted = on(&[KeyCode::ShiftLeft, KeyCode::ControlRight, KeyCode::KeyL]);
    check(
        alone == (vec![Action::AltAttack], false)
            && shifted.0.contains(&Action::Use)
            && shifted.0.contains(&Action::Walk)
            && !shifted.0.contains(&Action::AltAttack)
            && shifted.1,
        format!("alone {alone:?}, with Shift and Ctrl {shifted:?}"),
    )
}

/// Files of layout 14, each read as at `main`'s layout 15 (`as_15`). In one,
/// Saber style still on its old default (LB with the D-pad's right) and
/// Kick unbound both take their defaults: no setting left for them, so
/// Kick takes LB with the D-pad's right, and Saber style the orbit's LB
/// with the D-pad's left, which the two share on `main`, whose setting goes
/// too, the bindings being the defaults. In another, a Saber style
/// the player moved keeps its chord and Kick still takes its default. In a
/// third, a Kick the player bound keeps its chord.
fn layout_15() -> Result<String, String> {
    let file = |pairs: &[(&str, &str)]| -> BTreeMap<String, String> {
        let mut read: BTreeMap<String, String> = pairs
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect();
        relayout_steps(&mut read);
        as_15(&mut read);
        read
    };
    let old = file(&[
        ("keys.layout", "14"),
        ("pad.saber_style", "LB+DPadRight"),
        ("pad.kick", "none"),
        ("pad.orbit", "LB+DPadLeft"),
    ]);
    let moved = file(&[
        ("keys.layout", "14"),
        ("pad.saber_style", "LB+RB"),
        ("pad.kick", "none"),
    ]);
    let kick = file(&[
        ("keys.layout", "14"),
        ("pad.saber_style", "LB+DPadRight"),
        ("pad.kick", "LB+RB"),
    ]);
    let got = |read: &BTreeMap<String, String>, key: &str| read.get(key).cloned();
    let some = |value: &str| Some(value.to_string());
    let defaults = pads_15(&[]);
    let named = |action| defaults.chord(action).map(crate::pad::Chord::name);
    check(
        got(&old, "pad.saber_style").is_none()
            && got(&old, "pad.kick").is_none()
            && got(&old, "pad.orbit").is_none()
            && got(&old, "keys.layout") == some(KEY_LAYOUT.1)
            && got(&moved, "pad.saber_style") == some("LB+RB")
            && got(&moved, "pad.kick").is_none()
            && got(&kick, "pad.kick") == some("LB+RB")
            && got(&kick, "pad.saber_style").is_none()
            && named(Action::SaberStyle) == some("LB+DPadLeft")
            && named(Action::Orbit) == some("LB+DPadLeft")
            && named(Action::Kick) == some("LB+DPadRight"),
        format!("old {old:?}, moved {moved:?}, kick {kick:?}"),
    )
}

/// A file of layout 10 with Lock-On unbound, its buttons still on the old
/// actions: Lock-On takes the middle mouse button and the right stick's
/// click, and Swap camera shoulder, Saber style and the orbit take their
/// defaults (no setting). Layout 16 then moves Lock-On, still on the right
/// stick's click, to RB, its default now (no setting), and Saber style
/// takes the right stick's click. In a second file, a Swap camera shoulder
/// and a Saber style the player moved keep their bindings, and a Lock-On
/// the player bound keeps its key. In a third, of layout 11, a Crouch the player
/// put on the left Ctrl keeps it, Swap camera shoulder takes Caps Lock and
/// Crouch (toggle) takes C. In a fourth, of layout 12 (Swap camera shoulder
/// saved on the left Ctrl, Crouch on C), all three move to layout 13's
/// defaults: no setting left for them. In a fifth, of layout 12, with Use
/// moved to Caps Lock, the shoulder is left unbound and Use keeps it.
fn lock_on_takes_buttons() -> Result<String, String> {
    let file = |pairs: &[(&str, &str)]| -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect()
    };
    let mut old = file(&[
        ("keys.layout", "10"),
        ("key.lock_on", "none"),
        ("key.swap_shoulder", "MouseMiddle"),
        ("pad.lock_on", "none"),
        ("pad.saber_style", "RightThumb"),
        ("pad.orbit", "RightThumb"),
    ]);
    relayout_steps(&mut old);
    as_15(&mut old);
    let mut moved = file(&[
        ("keys.layout", "10"),
        ("key.lock_on", "KeyQ"),
        ("key.swap_shoulder", "MouseMiddle"),
        ("pad.lock_on", "none"),
        ("pad.saber_style", "LB+North"),
        ("pad.orbit", "RightThumb"),
    ]);
    relayout_steps(&mut moved);
    as_15(&mut moved);
    let mut ctrl = file(&[
        ("keys.layout", "11"),
        ("key.crouch", "ControlLeft"),
        ("key.swap_shoulder", "none"),
    ]);
    relayout_steps(&mut ctrl);
    as_15(&mut ctrl);
    let mut twelve = file(&[
        ("keys.layout", "12"),
        ("key.crouch", "KeyC"),
        ("key.swap_shoulder", "ControlLeft"),
    ]);
    relayout_steps(&mut twelve);
    as_15(&mut twelve);
    let mut caps = file(&[
        ("keys.layout", "12"),
        ("key.use", "CapsLock"),
        ("key.swap_shoulder", "ControlLeft"),
    ]);
    relayout_steps(&mut caps);
    as_15(&mut caps);
    let got = |read: &BTreeMap<String, String>, key: &str| read.get(key).cloned();
    let some = |value: &str| Some(value.to_string());
    check(
        got(&old, "key.lock_on") == some("MouseMiddle")
            && got(&old, "key.swap_shoulder").is_none()
            && got(&old, "pad.lock_on").is_none()
            && got(&old, "pad.saber_style").is_none()
            && got(&old, "pad.orbit").is_none()
            && got(&moved, "key.lock_on") == some("KeyQ")
            && got(&moved, "key.swap_shoulder") == some("MouseMiddle")
            && got(&moved, "pad.lock_on").is_none()
            && got(&moved, "pad.saber_style") == some("LB+North")
            && got(&moved, "pad.orbit").is_none()
            && got(&ctrl, "key.crouch") == some("ControlLeft")
            && got(&ctrl, "key.swap_shoulder").is_none()
            && got(&ctrl, "key.crouch_toggle").is_none()
            && ["key.crouch", "key.swap_shoulder", "key.crouch_toggle"]
                .iter()
                .all(|key| got(&twelve, key).is_none())
            && got(&caps, "key.use") == some("CapsLock")
            && got(&caps, "key.swap_shoulder") == some(UNBOUND),
        format!("old {old:?}; moved {moved:?}; ctrl {ctrl:?}; twelve {twelve:?}; caps {caps:?}"),
    )
}

/// A file from before the attacks were bindings, its mouse reversed: the
/// right button attacks, the left is the other mode and blocks, the old
/// switch gone.
fn reversed_mouse() -> Result<String, String> {
    let mut read: BTreeMap<String, String> = [("keys.layout", "2"), ("mouse.reverse", "true")]
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .into_iter()
        .collect();
    let changed = relayout_steps(&mut read).0 & block_on_alt(&mut read);
    let mut settings = Settings::defaults();
    settings.values.extend(read.clone());
    let keys = settings.keys();
    let [attack, alt, block] = [Action::Attack, Action::AltAttack, Action::Block]
        .map(|action| keys.input(action).map(Input::name));
    check(
        changed
            && attack == Some(Input::Mouse(MouseButton::Right).name())
            && alt == Some(Input::Mouse(MouseButton::Left).name())
            && block == alt
            && !read.contains_key("mouse.reverse"),
        format!("attack {attack:?}, alt {alt:?}, block {block:?}, {read:?}"),
    )
}

/// A key that is none, a chord that is none, a chord with RB as its layer
/// (RB is no layer now), and LB with itself are not taken. `none` unbinds a
/// key and a chord.
fn refused() -> Result<String, String> {
    let mut settings = Settings::defaults();
    settings.apply("key.jump", "Escape");
    settings.apply("key.stealth", "none");
    settings.apply("pad.jump", "Nonsense");
    settings.apply("pad.jump", "RB+South");
    settings.apply("pad.crouch", "LB+LeftTrigger");
    settings.apply("pad.use", "none");
    let (keys, pads) = (settings.keys(), settings.pads());
    check(
        keys.input(Action::Jump) == Some(Input::Key(KeyCode::Space))
            && keys.input(Action::Stealth).is_none()
            && pads
                .chord(Action::Jump)
                .map(crate::pad::Chord::name)
                .as_deref()
                == Some("South")
            && pads
                .chord(Action::Crouch)
                .map(crate::pad::Chord::name)
                .as_deref()
                == Some("East")
            && pads.chord(Action::Use).is_none(),
        format!(
            "jump {:?} / {:?}, stealth {:?}, crouch {:?}, use {:?}",
            keys.input(Action::Jump).map(Input::name),
            pads.chord(Action::Jump).map(crate::pad::Chord::name),
            keys.input(Action::Stealth).map(Input::name),
            pads.chord(Action::Crouch).map(crate::pad::Chord::name),
            pads.chord(Action::Use).map(crate::pad::Chord::name),
        ),
    )
}

/// The controller tab's Default puts the chords back and keeps the pad's
/// feel.
fn pad_reset() -> Result<String, String> {
    let mut settings = Settings::defaults();
    settings.apply("pad.jump", "LB+South");
    settings.apply("pad.sensitivity", "0.90");
    settings.apply("reset", "pad");
    let jump = settings
        .pads()
        .chord(Action::Jump)
        .map(crate::pad::Chord::name);
    let feel = settings.value("pad.sensitivity").map(str::to_string);
    check(
        jump.as_deref() == Some("South") && feel.as_deref() == Some("0.90"),
        format!("jump {jump:?}, sensitivity {feel:?}"),
    )
}

/// The Feedback page's options start as KOTOR 2's, and its Default puts
/// them back. As KOTOR 2's Default does, it also sets the text size back to
/// Auto, and it leaves the other pages' settings alone.
fn feedback_reset() -> Result<String, String> {
    use ui::feedback::{CHOICES, on};
    let fresh = Settings::defaults();
    let started: Vec<bool> = CHOICES.iter().map(|c| on(&fresh.values, c.key)).collect();
    let mut settings = Settings::defaults();
    for choice in CHOICES.iter().filter(|choice| choice.live) {
        settings.apply(choice.key, &(!choice.default).to_string());
    }
    settings.apply(ui::draw::SmallFonts::SETTING, "large");
    settings.apply("camera.invert", "true");
    settings.apply("reset", ui::feedback::PAGE);
    let reset: Vec<bool> = CHOICES
        .iter()
        .map(|c| on(&settings.values, c.key))
        .collect();
    let defaults: Vec<bool> = CHOICES.iter().map(|choice| choice.default).collect();
    let fonts = settings
        .value(ui::draw::SmallFonts::SETTING)
        .map(str::to_string);
    let kept = settings.on("camera.invert");
    check(
        started == defaults && reset == defaults && fonts.as_deref() == Some("auto") && kept,
        format!("started {started:?}, reset {reset:?}, text size {fonts:?}, camera kept {kept}"),
    )
}

/// The controller tab shows the chord modifier first, then every action
/// but the stick's.
fn pad_rows() -> Result<String, String> {
    let rows = Settings::defaults().pad_rows();
    let stick: Vec<&str> = rows
        .iter()
        .map(|row| row.action.as_str())
        .filter(|action| ["forward", "backward", "left", "right", "walk"].contains(action))
        .collect();
    let first = rows
        .first()
        .map(|row| (row.action.as_str(), row.key.as_str()));
    check(
        stick.is_empty()
            && rows.len() == ACTIONS.len() - STICK.len() - PAD_UNSHOWN.len() + 1
            && first == Some(("modifier", "LeftTrigger")),
        format!(
            "{} rows, first {first:?}, the stick's among them: {stick:?}",
            rows.len()
        ),
    )
}

/// Making LT the controller's chord modifier (`pad.modifier`) swaps LB and
/// LT in every binding. Every LB chord moves onto LT (Solo's `LB+LS` to
/// `LT+LS`), an action already on an LT chord moves to the LB chord, Block
/// moves to LT alone, and the alternate attack and Aim move to LB alone. No
/// clash remains, and the result persists across a save and a load. Making
/// RB the modifier moves the power wheel off RB, onto LB held. Start, chords and
/// unknown names are refused as a modifier, and `reset pad` brings LB back.
fn pad_modifier() -> Result<String, String> {
    let folder = std::env::temp_dir().join(format!("kjk-pad-modifier-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
    let path = folder.join("settings.json");

    let mut settings = Settings::load_from(Some(path.clone()));
    // Jump on LT+A must change places with bar slot 1's LB+A.
    settings.apply("pad.jump", "LeftTrigger2+South");
    settings.apply("pad.modifier", "LeftTrigger2");

    let pad_map = settings.pads();
    let named = |map: &crate::pad::PadMap, action| map.chord(action).map(crate::pad::Chord::name);
    let wrong: Vec<String> = [
        (Action::Bar1, "LeftTrigger2+South"),
        (Action::Jump, "LB+South"),
        (Action::Solo, "LeftTrigger2+LeftThumb"),
        (Action::DuelAltAttack, "LeftTrigger2+RightTrigger2"),
        (Action::QuickSave, "LeftTrigger2+Start"),
        (Action::Block, "LeftTrigger2"),
        (Action::AltAttack, "LeftTrigger"),
        (Action::Wheel, "RightTrigger:Hold"),
        (Action::Kick, "RightTrigger"),
        (Action::LockOn, "RightThumb"),
    ]
    .into_iter()
    .filter(|(action, want)| named(&pad_map, *action).as_deref() != Some(*want))
    .map(|(action, want)| format!("{action:?} {:?}, not {want}", named(&pad_map, action)))
    .collect();
    let migrated_ok = wrong.is_empty()
        && pad_map.modifier() == Some(bevy::input::gamepad::GamepadButton::LeftTrigger2);
    let clashed = clashes(&settings.pad_rows());

    // Persistence across save/load.
    let reloaded = Settings::load_from(Some(path.clone()));
    let persisted = reloaded.pads() == pad_map;

    // Invalid modifiers refused.
    settings.apply("pad.modifier", "Start");
    settings.apply("pad.modifier", "LB+South");
    settings.apply("pad.modifier", "Nonsense");
    let refused_ok =
        settings.pads().modifier() == Some(bevy::input::gamepad::GamepadButton::LeftTrigger2);

    // Reset puts pad.modifier and all chords back to LB defaults.
    settings.apply("reset", "pad");
    let reset_ok = settings.pads() == crate::pad::PadMap::default();

    // RB as the modifier takes the power wheel off RB.
    settings.apply("pad.modifier", "RightTrigger");
    let wheel = named(&settings.pads(), Action::Wheel);
    let wheel_ok = wheel.as_deref() == Some("LeftTrigger:Hold");

    let _ = std::fs::remove_dir_all(&folder);
    check(
        migrated_ok && clashed.is_empty() && persisted && refused_ok && reset_ok && wheel_ok,
        format!(
            "migrated={migrated_ok} {wrong:?}, clashes={clashed:?}, persisted={persisted}, refused={refused_ok}, reset={reset_ok}, wheel with RB as modifier={wheel:?}"
        ),
    )
}

/// Block and the alternate attack are both on the right mouse button by
/// default, and the key mapping lets them keep sharing it: neither row
/// names the other as a clash.
fn block_shares() -> Result<String, String> {
    let rows = Settings::defaults().rows();
    let row = |action: &str| rows.iter().find(|row| row.action == action).cloned();
    let (block, alt) = (row("block"), row("alt_attack"));
    let shared = block
        .as_ref()
        .zip(alt.as_ref())
        .is_some_and(|(block, alt)| {
            block.key == "MouseRight"
                && alt.key == "MouseRight"
                && block.shares.contains(&alt.action)
                && alt.shares.contains(&block.action)
        });
    // The alternate attack's own key is R. A file of the pre-release
    // v0.17.1-md-rc.1 holds Block on R, and its Block moves to the shared
    // button. A file that names both keys keeps them.
    let own = row("duel_alt_attack").map(|row| row.key);
    let block_of = |file: &[(&str, &str)]| {
        let mut read: BTreeMap<String, String> = file
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect();
        block_on_alt(&mut read);
        read.remove("key.block")
    };
    let moved = block_of(&[("key.block", "KeyR"), ("key.alt_attack", "MouseRight")]);
    let kept = block_of(&[
        ("key.block", "KeyR"),
        ("key.alt_attack", "MouseRight"),
        ("key.duel_alt_attack", "KeyV"),
    ]);
    check(
        shared
            && Settings::defaults().keys().input(Action::Block)
                == Some(Input::Mouse(MouseButton::Right))
            && own.as_deref() == Some("KeyR")
            && moved.as_deref() == Some("MouseRight")
            && kept.as_deref() == Some("KeyR"),
        format!(
            "block {:?}, alt attack {:?}, its own key {own:?}, an old file's block {moved:?}, a rebound file's {kept:?}",
            block.map(|row| (row.key, row.shares)),
            alt.map(|row| (row.key, row.shares))
        ),
    )
}

/// Who gets a press of the shared button (`sim_host::share_button`), as a
/// table: the rules, what the body the seat moves holds, whether Block shares the
/// button, and which of the alternate attack and the block the command
/// sends.
fn shared_button() -> Result<String, String> {
    use crate::sim_host::{InHand, share_button};
    use sim::combat::saber::SaberRules::{DuelAdvanced as Mda, Ja};
    let hand = |rules, blade: bool, bare: bool| InHand {
        rules,
        blade,
        saber: blade,
        blaster: !blade && !bare,
        off_blaster: false,
        bare,
        single_blade: false,
    };
    // A lightsaber, lit or put away, and a vibroblade are each a blade
    // (`InHand::of`), whether the player moves their own character or the
    // companion they lead.
    let rows = [
        (
            "MDA, lightsaber",
            hand(Mda, true, false),
            true,
            (false, true),
        ),
        ("MDA, blaster", hand(Mda, false, false), true, (true, false)),
        (
            "MDA, vibroblade",
            hand(Mda, true, false),
            true,
            (false, true),
        ),
        (
            "MDA, bare hands",
            hand(Mda, false, true),
            true,
            (false, true),
        ),
        ("JA, lightsaber", hand(Ja, true, false), true, (true, false)),
        ("JA, bare hands", hand(Ja, false, true), true, (true, false)),
        (
            "MDA, Block rebound",
            hand(Mda, true, false),
            false,
            (true, true),
        ),
        (
            "JA, Block rebound",
            hand(Ja, true, false),
            false,
            (true, true),
        ),
    ];
    let pressed = sim::Command {
        buttons: sim::buttons::ALT_ATTACK,
        holds: sim::holds::BLOCK,
        ..sim::Command::default()
    };
    let wrong: Vec<String> = rows
        .iter()
        .filter_map(|&(name, held, shared, wanted)| {
            let sent = share_button(pressed, shared, || held);
            let got = (
                sent.buttons & sim::buttons::ALT_ATTACK != 0,
                sent.holds & sim::holds::BLOCK != 0,
            );
            (got != wanted).then(|| format!("{name}: sent (alt, block) {got:?}, wanted {wanted:?}"))
        })
        .collect();
    check(
        wrong.is_empty(),
        format!("{} rows, wrong {wrong:?}", rows.len()),
    )
}

/// The next-feat key held sends the saber style button with a single blade
/// in hand (`InHand::single_blade`), as the saber style key does. With two
/// blades, a double-bladed weapon or a blaster it sends no style button.
/// The saber style key sends it with anything in hand.
fn next_feat_style() -> Result<String, String> {
    use crate::sim_host::{InHand, Look, player_command};
    let style_sent = |held: Action, single_blade: bool| {
        let mut actions = crate::pad::Actions::default();
        actions.set_held(held, true);
        let look = Look {
            pitch: 0.0,
            yaw: 0.0,
        };
        let uses = (&Default::default(), &Default::default());
        let in_hand = InHand {
            rules: sim::combat::saber::SaberRules::Ja,
            blade: single_blade,
            saber: single_blade,
            blaster: false,
            off_blaster: false,
            bare: false,
            single_blade,
        };
        let sent = player_command(&actions, look, uses, || in_hand);
        sent.buttons & sim::buttons::SABER_STYLE != 0
    };
    let seen = [
        style_sent(Action::NextFeat, true),
        style_sent(Action::NextFeat, false),
        style_sent(Action::SaberStyle, true),
        style_sent(Action::SaberStyle, false),
    ];
    check(
        seen == [true, false, true, true],
        format!(
            "style button sent by the next-feat key with one blade, with anything else, \
             by the saber style key with one blade, with anything else: {seen:?}"
        ),
    )
}

/// The controller tab has one Crouch row, named "Crouch", and no Crouch
/// (toggle): the controller options' "Toggle crouch" makes it hold or
/// toggle. A Crouch (toggle) an older file binds on the controller is left
/// unbound, so no row the player cannot see acts. The keyboard keeps both
/// of its rows.
///
/// An older file (with no layout) with Crouch (toggle) on the controller's
/// Y loses that binding as it loads, before its bindings move onto the
/// current layout: Leader keeps Y, the bindings still match Default, and
/// the file no longer has it. A Crouch (toggle) chosen for the controller
/// later is refused.
fn pad_one_crouch() -> Result<String, String> {
    // Crouch (toggle) alone bound: its button is the one Crouch's, toggling.
    let mut alone: BTreeMap<String, String> =
        [("pad.crouch", UNBOUND), ("pad.crouch_toggle", "North")]
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .into();
    pad_unshown(&mut alone);
    let toggles = alone.get(ui::screens::options::CROUCH_TOGGLE);
    if alone.get("pad.crouch").map(String::as_str) != Some("North")
        || toggles.map(String::as_str) != Some("true")
    {
        return Err(format!("Crouch (toggle) alone: {alone:?}"));
    }
    let folder = std::env::temp_dir().join(format!("kjk-one-crouch-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
    let path = folder.join("settings.json");
    std::fs::write(
        &path,
        r#"{ "pad.crouch": "East", "pad.crouch_toggle": "North" }"#,
    )
    .map_err(|error| error.to_string())?;
    let mut loaded = Settings::load_from(Some(path.clone()));
    let leader = loaded
        .pads()
        .chord(Action::Leader)
        .map(crate::pad::Chord::name);
    let loaded_preset = loaded.pad_preset();
    let kept = loaded.value("pad.crouch_toggle").map(str::to_string);
    let file = std::fs::read_to_string(&path).unwrap_or_else(|_| String::new());
    loaded.apply("pad.crouch_toggle", "South");
    let refused = loaded.value("pad.crouch_toggle").is_none()
        && loaded
            .pads()
            .chord(Action::Jump)
            .map(crate::pad::Chord::name)
            == Some("South".to_string());
    let _ = std::fs::remove_dir_all(&folder);
    if leader.as_deref() != Some("North")
        || loaded_preset != Some("default")
        || kept.is_some()
        || file.contains("pad.crouch_toggle")
        || !refused
    {
        return Err(format!(
            "older file: leader {leader:?}, preset {loaded_preset:?}, crouch (toggle) kept \
             {kept:?}, in the file {}, a new one refused {refused}",
            file.contains("pad.crouch_toggle")
        ));
    }

    let mut settings = Settings::load_from(None);
    settings
        .values
        .insert("pad.crouch_toggle".into(), "North".into());
    let rows = settings.pad_rows();
    let crouch_rows: Vec<(String, String)> = rows
        .iter()
        .filter(|row| row.action.starts_with("crouch"))
        .map(|row| (row.action.clone(), row.label.clone()))
        .collect();
    let toggle = settings.pads().chord(Action::CrouchToggle);
    let (keys, _) = key_rows();
    let key_crouch = keys
        .iter()
        .filter(|row| row.action.starts_with("crouch"))
        .count();
    check(
        crouch_rows == [("crouch".to_string(), "Crouch".to_string())]
            && toggle.is_none()
            && key_crouch == 2,
        format!(
            "controller crouch rows {crouch_rows:?}, crouch (toggle) on the pad {toggle:?}, \
             keyboard crouch rows {key_crouch}"
        ),
    )
}

/// Each controller preset sets every binding of the game's own actions,
/// not only the ones its description names. From a file with every pad
/// action moved to another button or unbound, the chord modifier moved to
/// RB and then unbound, and a mod's button binding, each preset leaves
/// exactly what it leaves in a fresh file: the same stored `pad.` values,
/// the same chords for every action, and LB as the chord modifier. The
/// mod's binding belongs to no preset and stays as it was.
fn presets_set_every_binding() -> Result<String, String> {
    let buttons = ["North", "LB+East", "DPadDown:Hold", "none"];
    let mut wrong = Vec::new();
    for (preset, _) in PAD_PRESETS {
        let mut fresh = Settings::load_from(None);
        fresh.apply(PAD_PRESET, preset);
        let mut messy = Settings::load_from(None);
        for (index, (_, name, ..)) in ACTIONS.iter().enumerate() {
            messy
                .values
                .insert(format!("pad.{name}"), buttons[index % buttons.len()].into());
        }
        messy
            .values
            .insert(PAD_MODIFIER.into(), "RightTrigger".into());
        messy
            .values
            .insert(PAD_MODIFIER_UNBOUND.into(), "true".into());
        messy
            .values
            .insert(format!("{MODPAD_PREFIX}some_mod.pause"), "Start".into());
        let scrambled = messy.pads();
        messy.apply(PAD_PRESET, preset);
        let mod_kept = messy.value(&format!("{MODPAD_PREFIX}some_mod.pause")) == Some("Start");
        let pad_values = |settings: &Settings| -> Vec<(String, String)> {
            settings
                .values
                .iter()
                .filter(|(key, _)| {
                    (key.starts_with("pad.") && pad_action(key).is_some())
                        || *key == PAD_MODIFIER
                        || *key == PAD_MODIFIER_UNBOUND
                })
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect()
        };
        let differs = ACTIONS
            .iter()
            .filter(|(action, ..)| messy.pads().chord(*action) != fresh.pads().chord(*action))
            .count();
        let moved = ACTIONS
            .iter()
            .filter(|(action, ..)| scrambled.chord(*action) != fresh.pads().chord(*action))
            .count();
        if pad_values(&messy) != pad_values(&fresh)
            || !mod_kept
            || differs != 0
            || messy.pads().modifier() != Some(crate::pad::DEFAULT_MODIFIER)
            || messy.pad_preset() != Some(preset)
            || moved < ACTIONS.len() / 2
        {
            wrong.push(format!(
                "{preset}: stored {:?} not {:?}, the mod's button kept {mod_kept}, \
                 {differs} actions differ, modifier {:?}, preset {:?}, {moved} moved before",
                pad_values(&messy),
                pad_values(&fresh),
                messy.pads().modifier(),
                messy.pad_preset()
            ));
        }
    }
    check(
        wrong.is_empty(),
        if wrong.is_empty() {
            format!(
                "{} presets each reset all {} pad actions and the chord modifier, and left a mod's button",
                PAD_PRESETS.len(),
                ACTIONS.len()
            )
        } else {
            wrong.join("; ")
        },
    )
}

/// The controller options' hold time (`pad.hold_ms`): 200 ms in a fresh
/// file, a chosen time kept across a save and a load, and one outside 25 to
/// 500 ms or not a number read as the nearest end or the default. A
/// preset chosen leaves the hold time, and a hold time chosen leaves the
/// preset: the bindings still match Default, not Custom.
fn hold_time() -> Result<String, String> {
    use ui::screens::options::HOLD_TIME;
    let folder = std::env::temp_dir().join(format!("kjk-hold-time-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
    let path = folder.join("settings.json");
    let mut settings = Settings::load_from(Some(path.clone()));
    let fresh = settings.pads().hold_ms();
    settings.apply(HOLD_TIME, "350");
    let chosen = settings.pads().hold_ms();
    let preset = settings.pad_preset();
    settings.apply("pad.preset", "lt_block");
    let after_preset = settings.pads().hold_ms();
    let reloaded = Settings::load_from(Some(path)).pads().hold_ms();
    let mut read = |value: &str| {
        settings.apply(HOLD_TIME, value);
        settings.pads().hold_ms()
    };
    let odd = [
        read("5"),
        read("9000"),
        read("soon"),
        read("NaN"),
        read("inf"),
        read("-50"),
        read(""),
        read("212.5"),
    ];
    let _ = std::fs::remove_dir_all(&folder);
    check(
        fresh == 200.0
            && chosen == 350.0
            && preset == Some("default")
            && after_preset == 350.0
            && reloaded == 350.0
            && odd == [25.0, 500.0, 200.0, 200.0, 200.0, 25.0, 200.0, 212.5],
        format!(
            "fresh {fresh}, chosen {chosen} (preset {preset:?}), after Souls-like \
             {after_preset}, reloaded {reloaded}; 5, 9000, soon, NaN, inf, -50, empty \
             and 212.5 read {odd:?}"
        ),
    )
}

/// The built-in controller presets (`PAD_PRESETS`), Default and LT Block,
/// and that each of the key mapping's lists has its bindings. A fresh file
/// is on Default (layout 21, `pad::PAD`): Kick on RB clicked and the power
/// wheel on it held, Next feat on the D-pad's up clicked and Saber style
/// on it held, Lock-On on the right stick's click, Switch weapons on the
/// D-pad's down and Draw or holster on it held, the next Form on LB with
/// the D-pad's right,
/// View on LB with the D-pad's up and the orbit on it held, Swap shoulder
/// on LB with the D-pad's down and Switch combat mode on it held, Solo on
/// LB with the left stick's click, Equipment on Select and the map on it
/// held, the action bar's setup on LB with Select held, Block on LB alone
/// and the alternate attack on LT; Security has no chord (Use's button
/// held on a lock does it), the inventory none, and Follow is on the D-pad's
/// right (beside Swap to next interaction, acting only while spectating),
/// with no clash among them. LT Block puts Block on LT and the alternate
/// attack on LB with LT, the rest as Default's, with no clash, and the
/// bindings then match it alone. A binding changed after matches no
/// preset. Default puts every binding back, the chord modifier too. An
/// unknown preset, a removed one (Quick Saber Style Swap) included,
/// changes nothing, and `pad.preset` is never kept.
fn pad_presets() -> Result<String, String> {
    let folder = std::env::temp_dir().join(format!("kjk-pad-presets-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
    let mut settings = Settings::load_from(Some(folder.join("settings.json")));
    let named =
        |settings: &Settings, action| settings.pads().chord(action).map(crate::pad::Chord::name);
    let watched = [
        Action::Kick,
        Action::Wheel,
        Action::NextFeat,
        Action::LockOn,
        Action::SwitchWeapons,
        Action::Holster,
        Action::SaberStyle,
        Action::Form,
        Action::View,
        Action::Orbit,
        Action::SwapShoulder,
        Action::SwitchCombatMode,
        Action::Solo,
        Action::Equipment,
        Action::Map,
        Action::BarSetup,
        Action::Block,
        Action::AltAttack,
        Action::Security,
        Action::Inventory,
        Action::Follow,
    ];
    let some = |value: &str| Some(value.to_string());
    let defaults = [
        some("RightTrigger"),
        some("RightTrigger:Hold"),
        some("DPadUp"),
        some("RightThumb"),
        some("DPadDown"),
        some("DPadDown:Hold"),
        some("DPadUp:Hold"),
        some("LB+DPadRight"),
        some("LB+DPadUp"),
        some("LB+DPadUp:Hold"),
        some("LB+DPadDown"),
        some("LB+Select:Hold"),
        some("LB+LeftThumb"),
        some("Select"),
        some("Select:Hold"),
        some("LB+Select"),
        some("LeftTrigger"),
        some("LeftTrigger2"),
        None,
        None,
        some("DPadRight"),
    ];
    let mut lt_block = defaults.clone();
    lt_block[16] = some("LeftTrigger2");
    lt_block[17] = some("LB+LeftTrigger2");
    let fresh = settings.pad_preset();
    let fresh_binds = watched.map(|action| named(&settings, action));
    let fresh_clashes = clashes(&settings.pad_rows());
    settings.apply("pad.preset", "lt_block");
    let lt = settings.pad_preset();
    let lt_binds = watched.map(|action| named(&settings, action));
    let lt_clashes = clashes(&settings.pad_rows());
    settings.apply("pad.preset", "quick_saber_style");
    let removed = settings.pad_preset();
    settings.apply("pad.jump", "North");
    let changed = settings.pad_preset();
    settings.apply("pad.modifier", "LeftTrigger2");
    settings.apply("pad.preset", "default");
    let back = settings.pad_preset();
    let modifier_back = settings.pads().modifier() == crate::pad::PadMap::default().modifier();
    settings.apply("pad.preset", "nonsense");
    let unknown = settings.pad_preset();
    let kept = settings.values.contains_key("pad.preset");
    let listed: Vec<&str> = ui::screens::key_mapping::PAD_PRESETS
        .iter()
        .map(|(name, _)| *name)
        .filter(|name| crate::settings::pad_preset_known(name))
        .collect();
    let _ = std::fs::remove_dir_all(&folder);
    check(
        fresh == Some("default")
            && fresh_binds == defaults
            && fresh_clashes.is_empty()
            && lt == Some("lt_block")
            && lt_binds == lt_block
            && lt_clashes.is_empty()
            && removed == Some("lt_block")
            && changed.is_none()
            && back == Some("default")
            && modifier_back
            && unknown == Some("default")
            && !kept
            && listed == ["default", "lt_block"],
        format!(
            "fresh {fresh:?} {fresh_binds:?} clashes {fresh_clashes:?}, LT Block {lt:?} \
             {lt_binds:?} clashes {lt_clashes:?}, quick saber style swap after it \
             {removed:?}, changed {changed:?}, back {back:?} modifier {modifier_back}, unknown \
             {unknown:?}, kept {kept}, listed with bindings {listed:?}"
        ),
    )
}

/// The chord modifier is never unbound (the review's F6): without it no
/// chord works. Unbinding it changes nothing, the bindings and the preset
/// in use as they were, and one unbound on a named button (`none+LB`, as
/// an older file or Cancel may name it) is that button. Choosing another
/// modifier moves its chords onto the new button, and that button's own
/// actions onto the old one.
fn pad_modifier_unbound() -> Result<String, String> {
    let mut settings = Settings::defaults();
    let key = |settings: &Settings, action: &str| {
        settings
            .pad_rows()
            .into_iter()
            .find(|row| row.action == action)
            .map_or_else(String::new, |row| row.key)
    };
    let chorded: Vec<(String, String)> = settings
        .pad_rows()
        .into_iter()
        .filter_map(|row| Some((row.action.clone(), row.key.strip_prefix("LB+")?.to_string())))
        .collect();
    let on_rt: Vec<String> = settings
        .pad_rows()
        .into_iter()
        .filter(|row| row.key == "RightTrigger" || row.key == "RightTrigger:Hold")
        .map(|row| row.action)
        .collect();
    let rows_before = settings.pad_rows();
    settings.apply("pad.modifier", "none");
    let unbound = settings.pads().modifier();
    let unchanged = settings.pad_rows() == rows_before;
    let preset = settings.pad_preset();
    settings.apply("pad.modifier", "none+LeftTrigger");
    let named = settings.pads().modifier();
    let named_same = settings.pad_rows() == rows_before;
    settings.apply("pad.modifier", "RightTrigger");
    let rebound = settings.pads().modifier();
    // A chord on RB itself (Kick's LB with RB) trades places: RB with LB.
    let moved = chorded.iter().all(|(action, button)| {
        // Held or not (Second set's LB with RB held).
        let (bare, hold) = match button.strip_suffix(":Hold") {
            Some(bare) => (bare, ":Hold"),
            None => (button.as_str(), ""),
        };
        let bare = if bare == "RightTrigger" {
            "LeftTrigger"
        } else {
            bare
        };
        key(&settings, action) == format!("RightTrigger+{bare}{hold}")
    });
    let traded = on_rt.iter().all(|action| {
        key(&settings, action)
            .strip_suffix(":Hold")
            .unwrap_or(&key(&settings, action))
            == "LeftTrigger"
    });
    let flag = settings.values.contains_key("pad.modifier_unbound");
    check(
        unbound == Some(bevy::input::gamepad::GamepadButton::LeftTrigger)
            && unchanged
            && preset == Some("default")
            && named == unbound
            && named_same
            && !chorded.is_empty()
            && rebound == Some(bevy::input::gamepad::GamepadButton::RightTrigger)
            && moved
            && !on_rt.is_empty()
            && traded
            && !flag,
        format!(
            "unbound: modifier {unbound:?}, unchanged {unchanged}, preset {preset:?}; \
             named none+LB: {named:?}, unchanged {named_same}; chords {chorded:?}, \
             rebound {rebound:?}, moved {moved}, RT's {on_rt:?} traded {traded}, flag {flag}"
        ),
    )
}

/// The key mapping's Default and Cancel, as its intents reach the settings:
/// - Cancel (`KeyMapping::back`) sends every row as it was when the page
///   opened, the chord modifier first. With the modifier bound then, and
///   unbound, a preset, a hold and a new modifier chosen since, the rows
///   come back as they were. With it unbound then (its row naming the
///   button it was), they come back too, its chords waiting on that button.
/// - Default on the controller's tab (`reset pad`) puts the pad back to its
///   defaults from any of these, the Default preset in use and the
///   modifier bound, and leaves the keys as they are. Default on a
///   keyboard tab (`reset keys`) puts the keys back, and leaves the pad.
fn reset_and_cancel() -> Result<String, String> {
    let defaults = Settings::defaults();
    let cancel = |settings: &mut Settings, rows: &[KeyRow]| {
        let sent: Vec<(String, String)> = rows
            .iter()
            .map(|row| {
                // Every button the action is on, as the menu sends them.
                let keys = ui::screens::key_mapping::row_keys(row);
                let value = if keys.is_empty() {
                    UNBOUND.to_string()
                } else if row.action == ui::screens::key_mapping::PAD_MODIFIER {
                    row.key.clone()
                } else {
                    ui::screens::key_mapping::keys_value(&keys)
                };
                (format!("pad.{}", row.action), value)
            })
            // And each "Guns" binding as it was, as the menu's Cancel
            // sends it (`key_mapping::bindings`).
            .chain(rows.iter().filter(|row| row.action != ui::screens::key_mapping::PAD_MODIFIER).map(|row| {
                (
                    format!("pad_gun.{}", row.action),
                    row.gun.clone().unwrap_or_else(|| GUN_SAME.to_string()),
                )
            }))
            .collect();
        let modifier = format!("pad.{}", ui::screens::key_mapping::PAD_MODIFIER);
        for (key, value) in sent
            .iter()
            .filter(|(key, _)| *key == modifier)
            .chain(sent.iter().filter(|(key, _)| *key != modifier))
        {
            settings.apply(key, value);
        }
    };
    // Bound when the page opened.
    let mut settings = Settings::defaults();
    let opened = settings.pad_rows();
    settings.apply("pad.modifier", "none");
    settings.apply("pad.preset", "lt_block");
    settings.apply("pad.jump", "North:Hold");
    settings.apply("pad.modifier", "RightTrigger");
    cancel(&mut settings, &opened);
    let bound_back = settings.pad_rows() == opened && settings.pads() == defaults.pads();
    // Unbound when the page opened, with a hold on the old modifier.
    settings.apply("pad.modifier", "none");
    settings.apply("pad.crouch", "LeftTrigger:Hold");
    let unbound_opened = settings.pad_rows();
    let unbound_pads = settings.pads();
    settings.apply("pad.modifier", "RightTrigger");
    settings.apply("pad.preset", "lt_block");
    settings.apply("pad.use", "none");
    cancel(&mut settings, &unbound_opened);
    let unbound_back = settings.pad_rows() == unbound_opened && settings.pads() == unbound_pads;
    // Choosing LB again then moves nothing onto RB.
    settings.apply("pad.modifier", "LeftTrigger");
    let block = settings
        .pads()
        .chord(Action::Block)
        .map(crate::pad::Chord::name);
    // Default on the controller's tab, the keys changed too.
    settings.apply("pad.modifier", "none");
    settings.apply("key.jump", "KeyJ");
    settings.apply("key.use", "none");
    settings.apply("reset", "pad");
    let pad_reset = settings.pads() == defaults.pads()
        && settings.pad_rows() == defaults.pad_rows()
        && settings.pad_preset() == Some("default")
        && !settings.values.contains_key("pad.modifier_unbound");
    let keys_kept = settings.keys() != defaults.keys();
    // Default on a keyboard tab, the pad changed too.
    settings.apply("pad.jump", "North");
    settings.apply("reset", "keys");
    let keys_reset = settings.keys() == defaults.keys();
    let pad_kept = settings
        .pads()
        .chord(Action::Jump)
        .map(crate::pad::Chord::name);
    check(
        bound_back
            && unbound_back
            && block.as_deref() == Some("LeftTrigger")
            && pad_reset
            && keys_kept
            && keys_reset
            && pad_kept.as_deref() == Some("North"),
        format!(
            "cancel from bound {bound_back}, from unbound {unbound_back}, Block then \
             {block:?}; pad reset {pad_reset} keys kept {keys_kept}; keys reset {keys_reset} \
             pad kept {pad_kept:?}"
        ),
    )
}

/// The presets screen's drawing of each preset (`ui::screens::pad_presets`):
/// - The rows it is given for a preset (`pad_preset_rows`) are the rows the
///   key mapping shows once the preset is applied, so the screen shows what
///   Apply sets.
/// - Every button a preset binds, alone or in a chord, has a callout, and
///   so has the menu button. Every click, hold and chord has a line of its
///   own on it.
/// - In boxes from 4:3 to 16:9, with words from small to large, every
///   callout is drawn, no two callouts' words overlap, and no two leaders
///   cross.
/// - The default preset has nothing in the presets' colour. Each other
///   preset has exactly the buttons whose function differs from the
///   default's in it, and none in the accent colour, which marks edits
///   not saved alone.
fn presets_drawn() -> Result<String, String> {
    use ui::components::pad_diagram::{self, Measure};
    struct Fixed(f32, f32);
    impl Measure for Fixed {
        fn width(&mut self, size: f32, words: &[u8]) -> f32 {
            words.len() as f32 * self.0 * size
        }
        fn line(&mut self, size: f32) -> f32 {
            self.1 * size
        }
    }
    let presets = pad_preset_rows();
    let vm = ui::vm::ViewModel {
        pad_names: crate::pad::PadKind::Xbox.names(),
        pad_presets: presets.clone(),
        ..ui::vm::ViewModel::default()
    };
    let default = presets
        .first()
        .map(|(_, rows)| rows.clone())
        .ok_or("no presets")?;
    let mut drawn = 0;
    for (name, rows) in &presets {
        let mut applied = Settings::load_from(None);
        applied.apply(PAD_PRESET, name);
        if applied.pad_rows() != *rows {
            return Err(format!("{name}: its rows are not what Apply sets"));
        }
        let callouts = ui::screens::pad_presets::callouts(rows, &default, &vm);
        let mut buttons: Vec<&str> = rows
            .iter()
            .filter(|row| !row.key.is_empty())
            .map(|row| {
                let key = row
                    .key
                    .strip_suffix(crate::pad::HOLD_SUFFIX)
                    .unwrap_or(&row.key);
                key.rsplit_once('+').map_or(key, |(_, button)| button)
            })
            .chain(["Start"])
            .collect();
        buttons.sort_unstable();
        buttons.dedup();
        let missing: Vec<&&str> = buttons
            .iter()
            .filter(|button| !callouts.iter().any(|callout| callout.button == **button))
            .collect();
        if !missing.is_empty() {
            return Err(format!("{name}: no callout for {missing:?}"));
        }
        // Every click, hold and chord has its own words on its button's
        // callout: a chord's among the words for the chord modifier, and a
        // hold's after Hold. Following while watching has none where it
        // shares its slot with an action of play.
        for row in rows {
            let Some(name) = ui::screens::pad_presets::callout_name(rows, row) else {
                continue;
            };
            if row.key.is_empty() {
                continue;
            }
            let watched = |row: &ui::vm::KeyRow| {
                ui::screens::key_mapping::SPECTATING_ONLY.contains(&row.action.as_str())
            };
            if watched(row) && (rows.iter()).any(|other| other.key == row.key && !watched(other)) {
                let named = (callouts.iter())
                    .flat_map(|callout| {
                        [&callout.alone, &callout.chorded, &callout.wheel].map(|part| part.iter())
                    })
                    .flatten()
                    .any(|segment| String::from_utf8_lossy(&segment.words).contains(name));
                if named {
                    return Err(format!("{name}: named beside an action of play"));
                }
                continue;
            }
            let held = row.key.ends_with(crate::pad::HOLD_SUFFIX);
            let key = row
                .key
                .strip_suffix(crate::pad::HOLD_SUFFIX)
                .unwrap_or(&row.key);
            let (chorded, button) = match key.rsplit_once('+') {
                Some((_, button)) => (true, button),
                None => (false, key),
            };
            let said = callouts
                .iter()
                .find(|callout| callout.button == button)
                .is_some_and(|callout| {
                    // The power wheel's own actions are on its lines, and the
                    // ones only while spectating (`pad::SPECTATING_ONLY`) or
                    // while an item slot is held (`pad::PICKING`) on theirs
                    // after them where they share their slot.
                    let action = pad_action(&format!("pad.{}", row.action));
                    let in_wheel = crate::pad::WHEEL_ONLY
                        .iter()
                        .any(|one| action == Some(*one));
                    let watching = (crate::pad::SPECTATING_ONLY.iter())
                        .any(|(one, _)| action == Some(*one))
                        || (crate::pad::PICKING.iter()).any(|(one, _)| action == Some(*one));
                    let own = if chorded {
                        &callout.chorded
                    } else {
                        &callout.alone
                    };
                    let segments: Vec<_> = if in_wheel {
                        callout.wheel.iter().collect()
                    } else if watching {
                        callout.wheel.iter().chain(own.iter()).collect()
                    } else {
                        own.iter().collect()
                    };
                    segments.iter().any(|segment| {
                        let words = String::from_utf8_lossy(&segment.words);
                        let lower = words.to_lowercase();
                        // The action bar's second set says it is kept held
                        // (`pad_presets::KEEP_HELD`).
                        let holds = lower.contains("hold: ")
                            || lower.contains("hold (long): ")
                            || lower.contains("keep held: ");
                        // A second set slot's line says "Action bar slot 5".
                        (words.contains(name) || lower.contains(&name.to_lowercase()))
                            && holds == held
                    })
                });
            if !said {
                return Err(format!(
                    "{name}: {} ({}) has no line on its callout",
                    row.label, row.key
                ));
            }
        }
        let accented: Vec<&str> = callouts
            .iter()
            .filter(|callout| callout.preset() && !callout.accent())
            .map(|callout| callout.button.as_str())
            .collect();
        let differs: &[&str] = match name.as_str() {
            // RT too: with LB it makes the kata, not the perfect block.
            "lt_block" => &["LeftTrigger2", "RightTrigger2"],
            _ => &[],
        };
        if accented != differs {
            return Err(format!(
                "{name}: {accented:?} in the presets' colour, {differs:?} differ from the default"
            ));
        }
        for (width, height) in [(617.0, 300.0), (740.0, 300.0), (823.0, 300.0)] {
            for (letter, line) in [(4.0, 8.0), (5.0, 10.0), (6.5, 13.0), (8.0, 16.0)] {
                let rect = [92.0, 186.0, width, height];
                let plan = pad_diagram::plan(rect, &callouts, &mut Fixed(letter, line));
                let at = format!("{name} in {width}x{height}, letters {letter}");
                if plan.labels.len() != callouts.len() {
                    return Err(format!(
                        "{at}: {} of {} callouts drawn",
                        plan.labels.len(),
                        callouts.len()
                    ));
                }
                pad_diagram::faults(&plan, rect).map_err(|why| format!("{at}: {why}"))?;
                drawn += 1;
            }
        }
    }
    Ok(format!(
        "{} presets, {drawn} drawings: every bound button has a callout, none overlap, no leaders cross",
        presets.len()
    ))
}

/// The custom controller presets a player saves (`PAD_PRESET_SAVE`):
/// - Saving keeps every binding in use as Preset #1: the bindings then
///   match it by name, its rows are the key mapping's rows, and a second
///   save of the same bindings is kept as Preset #2.
/// - Applying a saved preset puts its bindings back, the chord modifier
///   and an unbound action among them, whatever the bindings had become.
/// - Deleting one empties its slot, and the others keep their numbers.
///   An empty slot's preset is not applied.
/// - There are ten slots (`PAD_CUSTOM_MAX`), and a save into an eleventh,
///   or with no slot named, changes nothing.
/// - Presets saved past the tenth by an older build are dropped from the
///   file when it is read.
/// - A built-in preset's name is not a saved preset's to delete.
/// - The saved presets are in the settings' file and read back from it.
fn custom_presets() -> Result<String, String> {
    use ui::screens::key_mapping::{PAD_PRESET_DELETE, PAD_PRESET_SAVE};
    let folder = std::env::temp_dir().join(format!("kjk-pad-customs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
    let path = folder.join("settings.json");
    let mut settings = Settings::load_from(Some(path.clone()));
    let fresh = (settings.pad_customs(), settings.pad_preset_name());
    // The player's own bindings: a swap, an action unbound, LT the modifier.
    settings.apply("pad.jump", "East");
    settings.apply("pad.crouch", "South");
    settings.apply("pad.stealth", UNBOUND);
    settings.apply("pad.modifier", "LeftTrigger2");
    let own_rows = settings.pad_rows();
    let own_pads = settings.pads();
    let unnamed = settings.pad_preset_name();
    settings.apply(PAD_PRESET_SAVE, "custom_1");
    let saved = (
        settings.pad_customs(),
        settings.pad_preset_name(),
        settings.pad_custom_rows().first() == Some(&own_rows),
    );
    // A built-in preset applied and saved too, then the first again.
    settings.apply(PAD_PRESET, "lt_block");
    let wheel_rows = settings.pad_rows();
    settings.apply(PAD_PRESET_SAVE, "custom_2");
    settings.apply(PAD_PRESET_SAVE, "custom_3");
    let three = (settings.pad_customs(), settings.pad_preset_name());
    settings.apply(PAD_PRESET, "custom_1");
    let restored = settings.pads().same_bindings(&own_pads)
        && settings.pad_rows() == own_rows
        && settings.pad_preset_name() == "custom_1";
    // Read back from the file.
    let loaded = Settings::load_from(Some(path.clone()));
    let kept = loaded.pad_customs() == 3
        && loaded.pad_custom_rows() == settings.pad_custom_rows()
        && loaded.pad_preset_name() == "custom_1";
    // The first deleted: its slot is empty, the LT Block copies are
    // still Preset #2 and #3, and the bindings in use, which were the
    // first's, are saved nowhere.
    settings.apply(PAD_PRESET_DELETE, "default");
    let not_deleted = settings.pad_customs();
    settings.apply(PAD_PRESET_DELETE, "custom_1");
    let emptied = (
        settings.pad_customs(),
        settings.pad_custom_rows()
            == [
                vec![Vec::new(), wheel_rows.clone(), wheel_rows.clone()],
                vec![Vec::new(); ui::screens::key_mapping::PAD_CUSTOM_MAX - 3],
            ]
            .concat(),
        settings.pad_preset_name(),
        settings.pads().same_bindings(&own_pads),
    );
    // An empty slot's preset is not applied.
    settings.apply(PAD_PRESET, "custom_1");
    let empty_kept = settings.pads().same_bindings(&own_pads);
    settings.apply(PAD_PRESET, "custom_2");
    let applied_second =
        settings.pad_rows() == wheel_rows && settings.pad_preset() == Some("lt_block");
    // Every slot filled, then saves past the last and with no slot.
    let max = ui::screens::key_mapping::PAD_CUSTOM_MAX;
    settings.apply(PAD_PRESET_SAVE, "custom_1");
    for number in 4..=max {
        settings.apply(PAD_PRESET_SAVE, &format!("custom_{number}"));
    }
    settings.apply(PAD_PRESET_SAVE, &format!("custom_{}", max + 1));
    settings.apply(PAD_PRESET_SAVE, "");
    let full = settings.pad_customs();
    let last = format!("custom_{max}");
    settings.apply(PAD_PRESET_DELETE, &last);
    settings.apply(PAD_PRESET_DELETE, &last);
    let one_less = (
        settings.pad_customs(),
        settings.pad_custom_saved(max - 1),
        settings.pad_custom_saved(max),
    );
    // A file an older build wrote, with a preset saved past the last slot.
    let text = std::fs::read_to_string(&path).map_err(|error| error.to_string())?;
    let mut file: std::collections::BTreeMap<String, String> =
        serde_json::from_str(&text).map_err(|error| error.to_string())?;
    let sixth: Vec<(String, String)> = file
        .iter()
        .filter_map(|(name, value)| {
            let rest = name.strip_prefix("padpreset.2.")?;
            Some((format!("padpreset.{}.{rest}", max + 1), value.clone()))
        })
        .collect();
    let older = !sixth.is_empty();
    file.extend(sixth);
    let text = serde_json::to_string(&file).map_err(|error| error.to_string())?;
    std::fs::write(&path, text).map_err(|error| error.to_string())?;
    let read = Settings::load_from(Some(path.clone()));
    let reloaded = (
        read.pad_customs(),
        read.pad_custom_rows() == settings.pad_custom_rows(),
    );
    let past = format!("padpreset.{}.", max + 1);
    let dropped = std::fs::read_to_string(&path).is_ok_and(|text| !text.contains(&past));
    let _ = std::fs::remove_dir_all(&folder);
    check(
        fresh == (0, "default".to_string())
            && unnamed.is_empty()
            && saved == (1, "custom_1".to_string(), true)
            && three == (3, "lt_block".to_string())
            && restored
            && kept
            && not_deleted == 3
            && emptied == (2, true, String::new(), true)
            && empty_kept
            && applied_second
            && full == max
            && one_less == (max - 1, true, false)
            && older
            && reloaded == (max - 1, true)
            && dropped,
        format!(
            "fresh {fresh:?}, own {unnamed:?}, saved {saved:?}, three {three:?}, restored {restored}, kept in the file {kept}, a built-in not deleted {not_deleted}, emptied in place {emptied:?}, an empty slot not applied {empty_kept}, second applied {applied_second}, full {full}, then {one_less:?}, an older file's past the last written {older}, read back {reloaded:?}, dropped from the file {dropped}"
        ),
    )
}

/// The Layout tab's edits saved (`edit_saved`), saving over a preset, and
/// the bindings Discard goes back to:
/// - A built-in preset in use, edited and saved into Custom #1, makes it
///   that preset with the change, and the bindings in use become it.
/// - A built-in preset not in use, edited and saved, is applied first, as
///   every edit on its page applies it: it fills the slot named, and the
///   bindings in use become it.
/// - A saved preset's edits saved change that preset alone, and no other
///   setting of it, and it is in use after.
/// - Edits saved into a slot past the last (`PAD_CUSTOM_MAX`), or of a
///   preset that is not there, change nothing.
/// - Saving with a saved preset's name replaces that preset.
/// - The bindings are unsaved once they match no preset and differ from
///   what the menu opened with. Discard puts those back, a player's own
///   among them, and a save or an applied preset is what Discard goes
///   back to from then on.
fn preset_edits() -> Result<String, String> {
    use ui::screens::key_mapping::PAD_PRESET_SAVE;
    use ui::screens::question::PAD_SNAPSHOT;
    let folder = std::env::temp_dir().join(format!("kjk-pad-edits-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
    let path = folder.join("settings.json");
    let mut settings = Settings::load_from(Some(path.clone()));
    let key = |settings: &Settings, action: &str| {
        (settings.pad_rows().iter().find(|row| row.action == action))
            .map_or_else(String::new, |row| row.key.clone())
    };
    let custom_key = |settings: &Settings, number: usize, action: &str| {
        (settings.pad_custom_rows().get(number - 1))
            .and_then(|rows| rows.iter().find(|row| row.action == action))
            .map_or_else(String::new, |row| row.key.clone())
    };
    let default_rows = settings.pad_rows();
    let (jump, crouch) = (key(&settings, "jump"), key(&settings, "crouch"));
    // The default, in use, edited: jump and crouch swapped.
    settings.apply(PAD_SNAPSHOT, "");
    edit_saved(
        &mut settings,
        &format!("custom_1\ndefault\npad.jump\t{crouch}\npad.crouch\t{jump}"),
    );
    let copied = (
        settings.pad_customs(),
        settings.pad_preset_name(),
        key(&settings, "jump") == crouch && key(&settings, "crouch") == jump,
        settings.pad_unsaved(),
    );
    // A built-in preset that is not in use edited.
    settings.apply(PAD_PRESET, "lt_block");
    let wheel_rows = settings.pad_rows();
    settings.apply(PAD_PRESET, "custom_1");
    let own_rows = settings.pad_rows();
    edit_saved(
        &mut settings,
        &format!("custom_2\nlt_block\npad.stealth\t{UNBOUND}"),
    );
    let aside = (
        settings.pad_customs(),
        settings.pad_preset_name(),
        settings.pad_rows() != own_rows,
        custom_key(&settings, 2, "stealth").is_empty(),
        settings.pad_custom_rows().get(1).map(|rows| {
            rows.iter()
                .zip(&wheel_rows)
                .filter(|(now, was)| now != was)
                .count()
        }),
    );
    // The saved preset edited in place, Stealth put back as LT Block has
    // it.
    let stealth = (wheel_rows.iter())
        .find(|row| row.action == "stealth")
        .map_or_else(String::new, |row| row.key.clone());
    edit_saved(
        &mut settings,
        &format!("custom_2\ncustom_2\npad.stealth\t{stealth}"),
    );
    let in_place = (
        settings.pad_customs(),
        settings.pad_custom_rows().get(1) == Some(&wheel_rows),
        settings.pad_rows() == wheel_rows,
        settings.pad_unsaved(),
    );
    // Edits with nowhere to go.
    let before = settings.pad_custom_rows();
    let in_use = settings.pad_rows();
    let past = format!("custom_{}", ui::screens::key_mapping::PAD_CUSTOM_MAX + 1);
    edit_saved(&mut settings, &format!("{past}\ndefault\npad.jump\tNorth"));
    edit_saved(&mut settings, "custom_4\ncustom_3\npad.jump\tNorth");
    edit_saved(&mut settings, "custom_3\nnobody\npad.jump\tNorth");
    edit_saved(&mut settings, "custom_3");
    let refused = settings.pad_custom_rows() == before && settings.pad_rows() == in_use;
    // The player's own bindings, changed in the list, then restored
    // (Restore applies the preset they came from).
    settings.apply(PAD_SNAPSHOT, "");
    let at_open = settings.pad_unsaved();
    settings.apply("pad.jump", "North");
    let changed = (settings.pad_unsaved(), settings.pad_preset_name());
    settings.apply(PAD_PRESET, "custom_1");
    let dropped = (
        settings.pad_unsaved(),
        settings.pad_rows() == own_rows,
        settings.pad_preset_name(),
    );
    // Bindings that matched no preset when the menu opened are not
    // unsaved: they were not changed in this visit.
    settings.apply("pad.jump", "North");
    settings.apply(PAD_SNAPSHOT, "");
    let lone_open = settings.pad_unsaved();
    settings.apply("pad.crouch", "West");
    let lone = (lone_open, settings.pad_unsaved());
    // Saved over Custom #2: that preset is replaced, and nothing is
    // unsaved.
    let west_rows = settings.pad_rows();
    settings.apply(PAD_PRESET_SAVE, "custom_2");
    let over = (
        settings.pad_customs(),
        settings.pad_custom_rows().get(1) == Some(&west_rows),
        settings.pad_custom_rows().first() == Some(&own_rows),
        settings.pad_preset_name(),
        settings.pad_unsaved(),
    );
    settings.apply(PAD_PRESET_SAVE, &past);
    let no_gap = settings.pad_customs();
    // Restore applies the preset the bindings came from.
    settings.apply(PAD_PRESET, "default");
    settings.apply("pad.jump", "North");
    settings.apply(PAD_PRESET, &settings.pad_base_name());
    let applied = settings.pad_rows() == default_rows && settings.pad_preset_name() == "default";
    let reloaded = Settings::load_from(Some(path));
    let kept =
        reloaded.pad_customs() == 2 && reloaded.pad_custom_rows() == settings.pad_custom_rows();
    let _ = std::fs::remove_dir_all(&folder);
    check(
        copied == (1, "custom_1".to_string(), true, false)
            && aside == (2, "custom_2".to_string(), true, true, Some(1))
            && in_place == (2, true, true, false)
            && refused
            && !at_open
            && changed == (true, String::new())
            && dropped == (false, true, "custom_1".to_string())
            && lone == (false, true)
            && over == (2, true, true, "custom_2".to_string(), false)
            && no_gap == 2
            && applied
            && kept,
        format!(
            "a preset in use copied {copied:?}, one not in use {aside:?}, a saved one in place {in_place:?}, edits with nowhere to go refused {refused}, unsaved at open {at_open}, changed {changed:?}, dropped {dropped:?}, a player's own {lone:?}, saved over {over:?}, no gap {no_gap}, applied then dropped {applied}, kept in the file {kept}"
        ),
    )
}

/// Presets that hold the same bindings (`Settings::pad_preset_names`):
/// - The default bindings saved as Custom #1 match the Default preset and
///   Custom #1, and the Default preset is named first.
/// - An edit of Custom #1 on the Layout tab changes the bindings in use,
///   because they were that preset's bindings. They then match Custom #1
///   alone.
/// - The same bindings saved as Custom #2 match both saved presets. An
///   edit of Custom #2 changes the bindings in use too, and Custom #1 is
///   left as it was.
/// - An edit of a preset whose bindings are not in use applies it first,
///   as every edit on its page does: it is then in use, alone.
fn preset_twins() -> Result<String, String> {
    use ui::screens::key_mapping::PAD_PRESET_SAVE;
    let folder = std::env::temp_dir().join(format!("kjk-pad-twins-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
    let mut settings = Settings::load_from(Some(folder.join("settings.json")));
    let key = |settings: &Settings, action: &str| {
        (settings.pad_rows().iter().find(|row| row.action == action))
            .map_or_else(String::new, |row| row.key.clone())
    };
    let custom_key = |settings: &Settings, number: usize, action: &str| {
        (settings.pad_custom_rows().get(number - 1))
            .and_then(|rows| rows.iter().find(|row| row.action == action))
            .map_or_else(String::new, |row| row.key.clone())
    };
    settings.apply(PAD_PRESET_SAVE, "custom_1");
    let copy = (settings.pad_preset_names(), settings.pad_preset_name());
    edit_saved(
        &mut settings,
        &format!("custom_1\ncustom_1\npad.stealth\t{UNBOUND}"),
    );
    let followed = (
        key(&settings, "stealth"),
        custom_key(&settings, 1, "stealth"),
        settings.pad_preset_names(),
        settings.pad_unsaved(),
    );
    settings.apply(PAD_PRESET_SAVE, "custom_2");
    let twins = settings.pad_preset_names();
    edit_saved(
        &mut settings,
        &format!("custom_2\ncustom_2\npad.kick\t{UNBOUND}"),
    );
    let second = (
        key(&settings, "kick"),
        custom_key(&settings, 2, "kick"),
        custom_key(&settings, 1, "kick") == key(&Settings::defaults(), "kick"),
        settings.pad_preset_names(),
    );
    // Custom #1 is no longer in use: an edit of it stays in it.
    let jump = key(&settings, "jump");
    edit_saved(
        &mut settings,
        &format!("custom_1\ncustom_1\npad.jump\t{UNBOUND}"),
    );
    let aside = (
        key(&settings, "jump") == jump,
        custom_key(&settings, 1, "jump"),
        settings.pad_preset_names(),
    );
    let _ = std::fs::remove_dir_all(&folder);
    let names = |names: &[&str]| {
        names
            .iter()
            .map(|name| name.to_string())
            .collect::<Vec<_>>()
    };
    check(
        copy == (names(&["default", "custom_1"]), "default".to_string())
            && followed == (String::new(), String::new(), names(&["custom_1"]), false)
            && twins == names(&["custom_1", "custom_2"])
            && second == (String::new(), String::new(), true, names(&["custom_2"]))
            && aside == (false, String::new(), names(&["custom_1"])),
        format!(
            "the default saved {copy:?}, its copy edited {followed:?}, saved twice {twins:?}, the second edited {second:?}, the first edited aside {aside:?}"
        ),
    )
}

/// A saved preset's settings that are no controller binding
/// (`padpreset.1.display.grass`, as a file changed by hand may hold) are
/// not set when the preset is applied or edited: a preset sets the
/// controller's bindings and nothing else.
fn preset_holds_bindings_alone() -> Result<String, String> {
    let (mut settings, _) = loaded(
        "pad-preset-strays",
        &[
            ("padpreset.1.pad.modifier", "LeftTrigger"),
            ("padpreset.1.pad.jump", "East"),
            ("padpreset.1.display.grass", "false"),
            ("padpreset.1.game.autosave", "false"),
            ("padpreset.1.key.jump", "KeyP"),
            ("display.grass", "true"),
        ],
    );
    let before = (
        settings.value("display.grass").map(str::to_string),
        settings.value("game.autosave").map(str::to_string),
        settings.value("key.jump").map(str::to_string),
    );
    settings.apply(PAD_PRESET, "custom_1");
    let jump = (settings.pad_rows().iter().find(|row| row.action == "jump"))
        .map_or_else(String::new, |row| row.key.clone());
    let applied = (
        settings.value("display.grass").map(str::to_string),
        settings.value("game.autosave").map(str::to_string),
        settings.value("key.jump").map(str::to_string),
    );
    settings.apply(PAD_PRESET, "default");
    edit_saved(
        &mut settings,
        &format!("custom_1\ncustom_1\npad.stealth\t{UNBOUND}"),
    );
    let edited = (
        settings.value("display.grass").map(str::to_string),
        settings.value("game.autosave").map(str::to_string),
        settings.value("key.jump").map(str::to_string),
    );
    check(
        jump == "East" && applied == before && edited == before,
        format!(
            "the preset's Jump is on {jump}; before {before:?}, applied {applied:?}, edited {edited:?}"
        ),
    )
}

/// A mod's controller binding belongs to no preset. Applying a built-in
/// preset or a saved one leaves it as it is, even when an older file kept
/// one in the saved preset. A preset saved or edited holds none. A mod's
/// binding changed while a preset that is not in use is edited stays in
/// use, and that preset, applied by the edit, is in use after.
fn presets_leave_mods() -> Result<String, String> {
    use ui::screens::key_mapping::PAD_PRESET_SAVE;
    const DASH: &str = "modpad.probe_mod.dash";
    let (mut settings, _) = loaded(
        "pad-preset-mods",
        &[
            (DASH, "West"),
            ("padpreset.2.pad.modifier", "LeftTrigger"),
            ("padpreset.2.pad.jump", "East"),
            ("padpreset.2.modpad.probe_mod.dash", "East"),
        ],
    );
    let dash = |settings: &Settings| settings.value(DASH).map(str::to_string);
    let kept = |settings: &Settings, number: usize| {
        settings
            .value(&format!("padpreset.{number}.{DASH}"))
            .map(str::to_string)
    };
    let loaded = dash(&settings);
    settings.apply(PAD_PRESET, "lt_block");
    let built_in = dash(&settings);
    settings.apply(PAD_PRESET, "custom_2");
    let jump = (settings.pad_rows().iter().find(|row| row.action == "jump"))
        .map_or_else(String::new, |row| row.key.clone());
    let saved = dash(&settings);
    settings.apply(PAD_PRESET_SAVE, "custom_1");
    let in_slot = kept(&settings, 1);
    edit_saved(
        &mut settings,
        &format!("custom_3\ndefault\n{DASH}\tNorth\npad.stealth\t{UNBOUND}"),
    );
    let edited = (dash(&settings), kept(&settings, 3));
    let still = settings.pad_preset_names();
    let west = Some("West".to_string());
    check(
        loaded == west
            && built_in == west
            && saved == west
            && jump == "East"
            && in_slot.is_none()
            && edited == (Some("North".to_string()), None)
            && still.iter().any(|name| name == "custom_3"),
        format!(
            "loaded {loaded:?}, after a built-in preset {built_in:?}, after a saved one {saved:?} with Jump on {jump}, in a saved slot {in_slot:?}, after an edit {edited:?}, in use {still:?}"
        ),
    )
}

/// The controls of a mod that is no combat mode, which every mode shares, are
/// on the chord modifier of the mode in use:
/// - moved to LT, a chord on it goes with it, by default or bound, and a
///   button of LT's own is LB's;
/// - one bound then is shown where it was put, and back on LB is on LB;
/// - in a mode whose modifier is LB still, it is on LB.
fn mods_follow_modifier() -> Result<String, String> {
    use session::mod_hooks::{ModInputs, ResolvedModInput, ResolvedModInputKind};
    const MODIFIER: &str = "pad.modifier";
    let input = |id: &str, chord: &str| ResolvedModInput {
        mod_id: "probe_mod".into(),
        mod_name: "Probe".into(),
        mod_index: 0,
        input_id: id.into(),
        name: id.into(),
        setting_key: format!("modkey.probe_mod.{id}"),
        default_key: None,
        default_gamepad: Some(chord.into()),
        default_gamepad_guns: None,
        kind: ResolvedModInputKind::View { tag: 0 },
    };
    let inputs = ModInputs {
        entries: vec![
            input("dash", "LB+A"),
            input("spin", "LT"),
            input("wave", "Y"),
        ],
        ..Default::default()
    };
    let on = |settings: &Settings| -> Vec<String> {
        (settings.mod_pads(&inputs).entries.iter())
            .map(|(_, chord)| chord.map_or_else(String::new, crate::pad::Chord::name))
            .collect()
    };
    let set = |id: &str| ui::vm::PadSet {
        id: id.into(),
        binds: true,
        ..Default::default()
    };
    let mut settings = Settings::defaults();
    settings.note_pad_sets(&[set(crate::combat_modes::PAD_SET_JA), set("other")]);
    let usual = on(&settings);
    settings.apply(MODIFIER, "LeftTrigger2");
    let moved = on(&settings);
    settings.apply("modpad.probe_mod.wave", "LeftTrigger2+West");
    let bound = on(&settings);
    settings.apply(PAD_LIVE, "other");
    let other = on(&settings);
    settings.apply(PAD_LIVE, crate::combat_modes::PAD_SET_JA);
    let again = on(&settings);
    settings.apply(MODIFIER, "LeftTrigger");
    let back = on(&settings);
    // Updated from main with the modifier on LT and a button given there: it
    // stays on it, with the new controls and with the old ones, applied again
    // too.
    let was = [
        ("keys.layout", "15"),
        (MODIFIER, "LeftTrigger2"),
        ("modpad.probe_mod.wave", "LeftTrigger2+West"),
    ];
    let (mut updated, _) = loaded("mods-modifier-update", &was);
    updated.note_pad_sets(&[set(crate::combat_modes::PAD_SET_JA), set("other")]);
    let wave = |settings: &Settings| on(settings).pop().unwrap_or_else(String::new);
    let new_controls = wave(&updated);
    updated.apply(ui::screens::pad_menu::USE_OLD, "");
    let old_controls = (
        wave(&updated),
        crate::pad::button_name(updated.modifier_button()),
    );
    updated.apply(PAD_PRESET, "custom_1");
    let twice = wave(&updated);
    let stays = new_controls == "LeftTrigger2+West"
        && old_controls == (new_controls.clone(), "LeftTrigger2".to_string())
        && twice == new_controls;
    let on_lb = ["LB+South", "LeftTrigger2", "LB+West"];
    check(
        usual == ["LB+South", "LeftTrigger2", "North"]
            && moved == ["LeftTrigger2+South", "LeftTrigger", "North"]
            && bound == ["LeftTrigger2+South", "LeftTrigger", "LeftTrigger2+West"]
            && other == on_lb
            && again == bound
            && back == on_lb
            && stays,
        format!(
            "at first {usual:?}; the modifier on LT {moved:?}, one bound {bound:?}; in another mode {other:?}; again {again:?}; back on LB {back:?}; updated, new controls {new_controls:?}, old {old_controls:?}, again {twice:?}"
        ),
    )
}

/// The Bindings list and the Layout tab's drawing change the same
/// bindings:
/// - A binding changed on the list leaves the bindings matching no preset,
///   and they still come from the preset they matched
///   (`Settings::pad_base_name`).
/// - An edit on the drawing of that preset's modified page changes the
///   bindings in use, as the list does (`pad_presets::commit`). Saved into
///   a slot, the slot holds the list's change too, and the bindings then
///   match the slot.
/// - A second change on the list and a second edit on the drawing, saved
///   into the same slot, end in it, which holds all of them.
/// - Another preset's page edited applies that preset first, and the
///   edit saved into a slot is the bindings in use, which match it.
/// - Once the preset they come from is deleted, they come from Default.
fn list_and_drawing_share() -> Result<String, String> {
    use ui::screens::key_mapping::{PAD_PRESET_DELETE, PAD_PRESET_SAVE};
    let mut settings = Settings::load_from(None);
    settings.apply(PAD_PRESET, "lt_block");
    settings.apply(PAD_SNAPSHOT, "");
    settings.apply("pad.report", "North:Hold");
    let listed = (
        settings.pad_preset_name(),
        settings.pad_base_name(),
        settings.pad_unsaved(),
    );
    settings.apply("pad.right_hand", "West:Hold");
    settings.apply(PAD_PRESET_SAVE, "custom_1");
    let chord = |settings: &Settings, action: &str| {
        (settings.pad_rows().iter().find(|row| row.action == action))
            .map_or_else(String::new, |row| row.key.clone())
    };
    let slot = |settings: &Settings, number: usize, action: &str| {
        chord(&settings.with_custom(number), action)
    };
    let drawn = (
        settings.pad_preset_name(),
        settings.pad_base_name(),
        settings.pad_unsaved(),
        slot(&settings, 1, "report"),
        slot(&settings, 1, "right_hand"),
        slot(&settings, 1, "block"),
    );
    settings.apply("pad.left_hand", "DPadUp:Hold");
    let listed_again = (settings.pad_preset_name(), settings.pad_base_name());
    settings.apply("pad.bar_setup", "DPadDown:Hold");
    settings.apply(PAD_PRESET_SAVE, "custom_1");
    let both = ["report", "right_hand", "left_hand", "bar_setup"]
        .map(|action| (chord(&settings, action), slot(&settings, 1, action)));
    let matched = settings.pad_preset_name();
    // Another preset's page edited while the bindings match none: that
    // preset is applied first (asked about, `pad_presets::apply_preset`).
    settings.apply("pad.report", UNBOUND);
    settings.apply(PAD_PRESET, "lt_block");
    settings.apply("pad.report", "South:Hold");
    settings.apply(PAD_PRESET_SAVE, "custom_2");
    let other = (
        settings.pad_preset_name(),
        settings.pad_base_name(),
        slot(&settings, 2, "report"),
    );
    // Changed again, to match no preset, then the preset deleted.
    settings.apply("pad.report", "North:Hold");
    settings.apply(PAD_PRESET_DELETE, "custom_2");
    let orphaned = settings.pad_base_name();
    let text = |words: &str| words.to_string();
    check(
        listed == (String::new(), text("lt_block"), true)
            && drawn
                == (
                    text("custom_1"),
                    text("custom_1"),
                    false,
                    text("North:Hold"),
                    text("West:Hold"),
                    text("LeftTrigger2"),
                )
            && listed_again == (String::new(), text("custom_1"))
            && both
                == ["North:Hold", "West:Hold", "DPadUp:Hold", "DPadDown:Hold"]
                    .map(|chord| (text(chord), text(chord)))
            && matched == "custom_1"
            && other == (text("custom_2"), text("custom_2"), text("South:Hold"))
            && orphaned == "default",
        format!(
            "after the list's change {listed:?}; after the drawing's edit {drawn:?}; after the list's second change {listed_again:?}; in use and in the slot after the drawing's second edit {both:?}, matching {matched:?}; another preset's copy edited {other:?}; after the delete they come from {orphaned:?}"
        ),
    )
}

/// The controller's Default (`reset` = `pad`) puts the bindings in use back
/// to the Default preset's, and the mods' controller bindings back to their
/// own defaults. The custom presets stay saved as they are. The bindings
/// then match Default. Mouse and Keyboard's Default and the controller Settings tab's
/// Default change no preset and no controller binding.
fn default_keeps_customs() -> Result<String, String> {
    use ui::screens::key_mapping::PAD_PRESET_SAVE;
    const DASH: &str = "modpad.probe_mod.dash";
    let mut settings = Settings::load_from(None);
    settings.apply("pad.jump", "East");
    settings.apply("pad.crouch", "South");
    settings.apply(PAD_PRESET_SAVE, "custom_1");
    settings.apply(PAD_PRESET, "lt_block");
    settings.apply("pad.stealth", UNBOUND);
    settings.apply(PAD_PRESET_SAVE, "custom_3");
    settings.apply(PAD_MODIFIER, "RightTrigger");
    settings.values.insert(DASH.into(), "West".into());
    let slots = |settings: &Settings| -> Vec<(String, String)> {
        settings
            .values
            .iter()
            .filter(|(key, _)| key.starts_with(PAD_CUSTOM_PREFIX))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect()
    };
    let bindings = |settings: &Settings| -> Vec<(String, String)> {
        settings
            .pad_rows()
            .into_iter()
            .map(|row| (row.action, row.key))
            .collect()
    };
    let saved = slots(&settings);
    settings.apply(PAD_SNAPSHOT, "");
    settings.apply("reset", "pad");
    let mut fresh = Settings::load_from(None);
    fresh.apply(PAD_PRESET, "default");
    let reset =
        bindings(&settings) == bindings(&fresh) && settings.pads().same_bindings(&fresh.pads());
    let matched = settings.pad_preset_names();
    let dash = settings.value(DASH).map(str::to_string);
    let after_pad = slots(&settings) == saved;
    let unsaved = settings.pad_unsaved();
    let before = bindings(&settings);
    settings.apply("reset", "keys");
    let after_keys = slots(&settings) == saved && bindings(&settings) == before;
    settings.apply("reset", "options_controller");
    let after_page = slots(&settings) == saved && bindings(&settings) == before;
    check(
        saved.len() > 20
            && reset
            && matched == ["default"]
            && dash.is_none()
            && after_pad
            && !unsaved
            && after_keys
            && after_page,
        format!(
            "{} values in two slots; after Default the bindings are the Default preset's {reset}, they match {matched:?}, the mod's button is {dash:?}, the slots are kept {after_pad}, unsaved {unsaved}; kept after the keys' Default {after_keys} and the Settings tab's {after_page}",
            saved.len()
        ),
    )
}

/// Bindings changed on the controller menu's drawing are the bindings play
/// reads (`Settings::pads`), at once and after the settings file is read
/// again: Lock-On and Saber style changed places, an action on a held
/// button, and an action on a held chord.
fn preset_edits_reach_play() -> Result<String, String> {
    let folder = std::env::temp_dir().join(format!("kjk-pad-play-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
    let path = folder.join("settings.json");
    let mut settings = Settings::load_from(Some(path.clone()));
    edit_saved(
        &mut settings,
        "custom_1\ndefault\npad.lock_on\tRightThumb\npad.saber_style\tRightTrigger\npad.next_feat\tSouth:Hold\npad.map\tLB+South:Hold",
    );
    let wanted = [
        (Action::LockOn, "RightThumb"),
        (Action::SaberStyle, "RightTrigger"),
        (Action::NextFeat, "South:Hold"),
        (Action::Map, "LB+South:Hold"),
        (Action::Jump, "South"),
        (Action::Bar1, "LB+South"),
    ];
    let wrong = |settings: &Settings| -> Vec<String> {
        let map = settings.pads();
        wanted
            .iter()
            .filter(|(action, chord)| map.chord(*action) != crate::pad::Chord::named(chord))
            .map(|(action, chord)| format!("{action:?} is not on {chord}"))
            .collect()
    };
    let now = wrong(&settings);
    let again = wrong(&Settings::load_from(Some(path)));
    let held = crate::pad::Chord::named("LB+South:Hold")
        .is_some_and(|chord| chord.held && chord.modifier.is_some());
    let _ = std::fs::remove_dir_all(&folder);
    check(
        now.is_empty() && again.is_empty() && held,
        format!("after the edit {now:?}, after the file is read again {again:?}"),
    )
}

/// The preset the bindings come from is kept in the file (`PAD_BASE`):
/// - Bindings changed from a preset come from it after a reload, a saved
///   one's too, so the Layout tab says "Based on <that preset>".
/// - A file from before it was kept, and one naming no preset, give
///   Default. A deleted slot's name gives Default too.
/// - It is written only when it changes: further changes from the same
///   preset leave it as it was, and a setting of another kind never writes it.
fn pad_base_kept() -> Result<String, String> {
    use ui::screens::key_mapping::{PAD_PRESET_DELETE, PAD_PRESET_SAVE};
    let folder = std::env::temp_dir().join(format!("kjk-pad-base-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
    let path = folder.join("settings.json");
    let reload = || Settings::load_from(Some(path.clone()));
    let stored = |settings: &Settings| settings.value(PAD_BASE).map(str::to_string);
    let mut settings = reload();
    let fresh = stored(&settings);
    settings.apply(PAD_PRESET, "lt_block");
    settings.apply("pad.report", "North:Hold");
    let after_change = stored(&settings);
    settings.apply("pad.jump", "DPadUp:Hold");
    settings.apply("display.grass", "false");
    let kept = stored(&settings);
    let souls = (reload().pad_preset_name(), reload().pad_base_name());
    // A saved preset, then a change from it.
    settings.apply(PAD_PRESET_SAVE, "custom_1");
    settings.apply("pad.report", "West:Hold");
    let custom = (reload().pad_preset_name(), reload().pad_base_name());
    settings.apply(PAD_PRESET_DELETE, "custom_1");
    let deleted = reload().pad_base_name();
    // A file from before the preset was kept, and one naming nonsense.
    let mut values = settings.values().clone();
    values.remove(PAD_BASE);
    let write = |values: &BTreeMap<String, String>| {
        std::fs::write(
            &path,
            serde_json::to_string(values).expect("strings serialize"),
        )
    };
    write(&values).map_err(|error| error.to_string())?;
    let old = reload().pad_base_name();
    values.insert(PAD_BASE.into(), "nonsense".into());
    write(&values).map_err(|error| error.to_string())?;
    let nonsense = reload().pad_base_name();
    let _ = std::fs::remove_dir_all(&folder);
    let text = |words: &str| words.to_string();
    check(
        fresh.is_none()
            && after_change.as_deref() == Some("lt_block")
            && kept.as_deref() == Some("lt_block")
            && souls == (String::new(), text("lt_block"))
            && custom == (String::new(), text("custom_1"))
            && deleted == "default"
            && old == "default"
            && nonsense == "default",
        format!(
            "fresh {fresh:?}, after a change {after_change:?}, then {kept:?}; reloaded {souls:?}; from a saved one {custom:?}; deleted {deleted:?}; old file {old:?}; nonsense {nonsense:?}"
        ),
    )
}

/// A set of controls that says its buttons are the same with a gun
/// (`ui::vm::PadSet::guns`) has no "Guns" binding in play, in its rows or in its
/// presets, and its Default is still its Default; the others keep theirs.
fn set_without_guns() -> Result<String, String> {
    let set = |id: &str, guns| ui::vm::PadSet {
        id: id.into(),
        binds: true,
        guns,
        ..Default::default()
    };
    let sets = [
        set(crate::combat_modes::PAD_SET_JA, None),
        set("unsaid", None),
        set("with", Some(true)),
        set("without", Some(false)),
        ui::vm::PadSet {
            names: vec![("map".into(), "Star chart".into())],
            defaults: vec![("pad_gun.aim".into(), "LB+RightTrigger".into())],
            ..set("own", Some(true))
        },
    ];
    let mut settings = Settings::defaults();
    settings.note_pad_sets(&sets);
    let mut seen = Vec::new();
    let mut wrong = Vec::new();
    for (id, guns) in [
        ("unsaid", true),
        ("with", true),
        ("without", false),
        ("own", true),
        (crate::combat_modes::PAD_SET_JA, true),
    ] {
        settings.apply(PAD_LIVE, id);
        let gunned = |rows: &[KeyRow]| {
            rows.iter()
                .any(|row| row.gun.is_some() || row.gun_key.is_some())
        };
        let now = (
            settings.pads().has_gun(),
            gunned(&settings.pad_rows()),
            settings.preset_rows().iter().any(|(_, rows)| gunned(rows)),
            settings.pad_preset_name(),
        );
        if now != (guns, guns, guns, "default".to_string()) {
            wrong.push(id);
        }
        let label = |rows: &[KeyRow]| {
            (rows.iter()).any(|row| row.action == "map" && row.label == "Star chart" && row.renamed)
        };
        let aims = settings
            .pads()
            .gun_chords(Action::Aim)
            .first()
            .map(|chord| chord.name());
        let own = id == "own";
        if label(&settings.pad_rows()) != own
            || label(&settings.rows()) != own
            || (aims.as_deref() == Some("LB+RightTrigger")) != own
        {
            wrong.push("its own names and gun buttons");
        }
        seen.push((id, now));
    }
    check(wrong.is_empty(), format!("{seen:?}; wrong {wrong:?}"))
}

/// A combat mode's own action on several buttons, and on others with a gun:
/// - by default as its mod says, with a hold and the chord modifier, and in the
///   menu's rows, where a button a gun's takes is no other action's;
/// - bound anew, at most `MAX_BUTTONS`, and unbound with a gun;
/// - read back from the file, held by a saved preset, put back by Default, and
///   moved with the chord modifier;
/// - kept from every other mode.
fn mod_buttons_kept() -> Result<String, String> {
    use session::mod_hooks::{ModInputs, ResolvedModInput, ResolvedModInputKind};
    const FIRE: &str = "modpad.wing.fire";
    const GUNS: &str = "pad_gun.modpad.wing.fire";
    let input = |id: &str, on: &str, guns: Option<&str>| ResolvedModInput {
        mod_id: "wing".into(),
        mod_name: "Wing".into(),
        mod_index: 0,
        input_id: id.into(),
        name: id.into(),
        setting_key: format!("modkey.wing.{id}"),
        default_key: None,
        default_gamepad: Some(on.into()),
        default_gamepad_guns: guns.map(String::from),
        kind: ResolvedModInputKind::Held { bit: 16 },
    };
    let inputs = ModInputs {
        entries: vec![
            input("fire", "RT, LB+A:Hold", Some("RS")),
            input("look", "RS", None),
        ],
        ..Default::default()
    };
    let sets = [
        ui::vm::PadSet {
            id: crate::combat_modes::PAD_SET_JA.into(),
            binds: true,
            ..Default::default()
        },
        ui::vm::PadSet {
            id: "wing".into(),
            binds: true,
            guns: Some(true),
            mods: vec!["wing".into()],
            own: [
                (FIRE, "RT, LB+A:Hold"),
                (GUNS, "RS"),
                ("modpad.wing.look", "RS"),
                ("pad_gun.modpad.wing.look", "none"),
            ]
            .map(|(name, on)| (name.to_string(), on.to_string()))
            .to_vec(),
            ..Default::default()
        },
    ];
    let folder = std::env::temp_dir().join(format!("kjk-mod-buttons-{}", std::process::id()));
    std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
    let path = folder.join("settings.json");
    let mut settings = Settings::load_from(Some(path.clone()));
    settings.note_pad_sets(&sets);
    settings.apply(PAD_LIVE, "wing");
    // The action's buttons, those with a gun, and what each acts on then.
    let on = |settings: &Settings, id: &str| -> [String; 3] {
        let rows = settings.pad_rows_with_mods(&inputs);
        let row = rows
            .iter()
            .find(|row| row.action == format!("modpad.wing.{id}"));
        row.map_or_else(
            || [const { String::new() }; 3],
            |row| {
                [
                    ui::screens::key_mapping::keys_value(&ui::screens::key_mapping::row_keys(row)),
                    row.gun.clone().unwrap_or_else(String::new),
                    row.gun_key.clone().unwrap_or_else(|| "same".into()),
                ]
            },
        )
    };
    let mut wrong = Vec::new();
    let mut want = |what: &str, got: [String; 3], wanted: [&str; 3]| {
        if got != wanted {
            wrong.push(format!("{what}: {got:?}, not {wanted:?}"));
        }
    };
    let first = [
        "RightTrigger2,LB+South:Hold",
        "RightThumb",
        "RightTrigger2,LB+South:Hold,RightThumb",
    ];
    want("fire", on(&settings, "fire"), first);
    want("look", on(&settings, "look"), ["RightThumb", "", ""]);
    let named = |settings: &Settings| settings.pad_preset_name();
    let mut names = vec![named(&settings)];
    // Bound anew: a fourth button is dropped.
    settings.apply(FIRE, "North,West,DPadUp,East");
    settings.apply(GUNS, "LB+North,West:Hold");
    let bound = [
        "North,West,DPadUp",
        "LB+North,West:Hold",
        "North,West,DPadUp,LB+North,West:Hold",
    ];
    want("bound", on(&settings, "fire"), bound);
    want(
        "look, free",
        on(&settings, "look"),
        ["RightThumb", "", "same"],
    );
    names.push(named(&settings));
    settings.apply(PAD_PRESET_SAVE, "custom_1");
    names.push(named(&settings));
    let mut again = Settings::load_from(Some(path.clone()));
    again.note_pad_sets(&sets);
    want("read back", on(&again, "fire"), bound);
    // None with a gun, though its mod gives it one.
    settings.apply(GUNS, "same");
    want(
        "no gun's",
        on(&settings, "fire"),
        ["North,West,DPadUp", "", "same"],
    );
    settings.apply(PAD_PRESET, "default");
    want("default", on(&settings, "fire"), first);
    names.push(named(&settings));
    // Jedi Academy's page changes nothing of it.
    settings.apply(PAD_LIVE, crate::combat_modes::PAD_SET_JA);
    settings.apply("reset", "pad");
    settings.apply(PAD_LIVE, "wing");
    settings.apply(PAD_PRESET, "custom_1");
    want("the preset", on(&settings, "fire"), bound);
    names.push(named(&settings));
    settings.apply(PAD_PRESET, "default");
    // With the chord modifier on another button.
    settings.apply("pad.modifier", "West");
    want(
        "moved",
        on(&settings, "fire"),
        [
            "RightTrigger2,West+South:Hold",
            "RightThumb",
            "RightTrigger2,West+South:Hold,RightThumb",
        ],
    );
    let _ = std::fs::remove_dir_all(&folder);
    if names != ["default", "", "custom_1", "default", "custom_1"] {
        wrong.push(format!("presets {names:?}"));
    }
    check(wrong.is_empty(), format!("{names:?}; wrong {wrong:?}"))
}

/// Renaming a saved custom controller preset (`PAD_PRESET_RENAME`):
/// - The name is kept in the file with the slot (`padpreset.N.name`) and
///   read back after a restart. Spaces at its ends are dropped, and it is
///   cut to `PRESET_NAME_LONGEST` letters.
/// - An empty name, all spaces, or the slot's own name gives the slot's
///   name back, and keeps no name in the file.
/// - Saving over the preset (the save box) and an edit on its drawing keep
///   its name. Deleting it drops the name, and a preset saved into the slot
///   again takes the next number, after those that stand (`numbered_name`).
/// - An empty slot and a built-in preset cannot be renamed.
/// - The name never names the preset: two presets may share a name, or
///   have a built-in one's or another slot's, and the presets the bindings
///   match, applying and the preset they come from go by the slot's
///   number alone. Its bindings and the mods' stay as they were.
/// - A name changed by hand in the file is cleaned when the file is read,
///   and one left in an empty slot is dropped.
fn preset_renames() -> Result<String, String> {
    use ui::screens::key_mapping::{
        PAD_PRESET_DELETE, PAD_PRESET_RENAME, PAD_PRESET_SAVE, PRESET_NAME_LONGEST, rename_word,
    };
    const DASH: &str = "modpad.probe_mod.dash";
    let folder = std::env::temp_dir().join(format!("kjk-pad-rename-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
    let path = folder.join("settings.json");
    let reload = || Settings::load_from(Some(path.clone()));
    let names = |settings: &Settings| settings.pad_custom_names();
    let mut settings = reload();
    settings.apply(DASH, "West");
    settings.apply(PAD_PRESET, "lt_block");
    settings.apply("pad.report", "North:Hold");
    settings.apply(PAD_PRESET_SAVE, "custom_1");
    settings.apply(PAD_PRESET, "default");
    settings.apply(PAD_PRESET_SAVE, "custom_2");
    let bindings = settings.values().clone();
    settings.apply(PAD_PRESET_RENAME, &rename_word(1, "  My duels  "));
    settings.apply(PAD_PRESET_RENAME, &rename_word(2, "Default"));
    let renamed = (
        names(&reload()),
        reload().value("padpreset.1.name").map(str::to_string),
    );
    // Only the names changed: every binding and preset is as it was, and
    // the bindings in use still match Default and Preset #2.
    let mut without = settings.values().clone();
    without.retain(|key, _| !key.ends_with(".name"));
    let same_bindings = without == bindings;
    let matched = reload().pad_preset_names();
    let pad_base = reload().pad_base_name();
    // Two presets with one name, and a name that is another slot's.
    settings.apply(PAD_PRESET_RENAME, &rename_word(2, "My duels"));
    let twins = names(&reload());
    settings.apply(PAD_PRESET_RENAME, &rename_word(2, "Preset #1"));
    settings.apply(PAD_PRESET, "custom_1");
    let by_number = (reload().pad_preset_name(), reload().pad_base_name());
    let dash = reload().value(DASH).map(str::to_string);
    // Too long, then blank and the slot's own name.
    settings.apply(PAD_PRESET_RENAME, &rename_word(2, &"W".repeat(40)));
    let long = names(&reload())[1].clone();
    settings.apply(PAD_PRESET_RENAME, &rename_word(2, "    "));
    let blank = (
        names(&reload())[1].clone(),
        reload().value("padpreset.2.name").is_none(),
    );
    settings.apply(PAD_PRESET_RENAME, &rename_word(2, "Mine"));
    settings.apply(PAD_PRESET_RENAME, &rename_word(2, "Preset #2"));
    let own = reload().value("padpreset.2.name").is_none();
    // Saving over and editing keep the name; a delete drops it.
    settings.apply("pad.report", "West:Hold");
    settings.apply(PAD_PRESET_SAVE, "custom_1");
    let overwritten = names(&reload())[0].clone();
    edit_saved(&mut settings, "custom_1\ncustom_1\npad.jump\tNorth");
    let edited = names(&reload())[0].clone();
    settings.apply(PAD_PRESET_DELETE, "custom_1");
    let deleted = (
        names(&reload())[0].clone(),
        reload().value("padpreset.1.name").is_none(),
    );
    settings.apply(PAD_PRESET_SAVE, "custom_1");
    let saved_again = names(&reload())[0].clone();
    // An empty slot and a built-in preset are not renamed.
    settings.apply(PAD_PRESET_RENAME, &rename_word(3, "Ghost"));
    settings.apply(PAD_PRESET_RENAME, "default\nGhost");
    settings.apply(PAD_PRESET_RENAME, "custom_9\nGhost");
    let refused = !reload()
        .values()
        .iter()
        .any(|(key, value)| value == "Ghost" || key.starts_with("padpreset.3"));
    // A file changed by hand: a name too long with spaces, and a name left
    // in an empty slot, which the next save into the slot drops.
    let mut values = settings.values().clone();
    values.insert(
        "padpreset.1.name".into(),
        format!("  {}  ", "Q".repeat(PRESET_NAME_LONGEST + 10)),
    );
    values.insert("padpreset.4.name".into(), "Stale".into());
    std::fs::write(
        &path,
        serde_json::to_string(&values).expect("strings serialize"),
    )
    .map_err(|error| error.to_string())?;
    let mut by_hand = reload();
    let hand = names(&by_hand);
    let hand_kept = (
        by_hand.value("padpreset.1.name").map(str::to_string),
        by_hand.value("padpreset.4.name").is_none(),
    );
    by_hand.apply(PAD_PRESET_SAVE, "custom_4");
    let stale = (
        names(&reload())[3].clone(),
        reload().value("padpreset.4.name").is_none(),
    );
    let _ = std::fs::remove_dir_all(&folder);
    let text = |words: &str| words.to_string();
    let q = "Q".repeat(PRESET_NAME_LONGEST);
    check(
        renamed.0[..2] == [text("My duels"), text("Default")]
            && renamed.0[2..].iter().all(String::is_empty)
            && renamed.1.as_deref() == Some("My duels")
            && same_bindings
            && matched == [text("default"), text("custom_2")]
            && pad_base == "default"
            && twins[..2] == [text("My duels"), text("My duels")]
            && by_number == (text("custom_1"), text("custom_1"))
            && dash.as_deref() == Some("West")
            && long == "W".repeat(PRESET_NAME_LONGEST)
            && blank == (String::new(), true)
            && own
            && overwritten == "My duels"
            && edited == "My duels"
            && deleted == (String::new(), true)
            && saved_again == "Preset #3"
            && refused
            && hand[0] == q
            && hand[3].is_empty()
            && hand_kept == (Some(q.clone()), true)
            && stale == (text("Preset #3"), false),
        format!(
            "renamed {renamed:?}, bindings kept {same_bindings}, matched {matched:?} from {pad_base:?}; twins {twins:?}; applied by number {by_number:?}, dash {dash:?}; long {long:?}; blank {blank:?}; own name dropped {own}; saved over {overwritten:?}, edited {edited:?}, deleted {deleted:?}, saved again {saved_again:?}; refused {refused}; by hand {hand:?} kept as {hand_kept:?}, stale {stale:?}"
        ),
    )
}

/// A file of a saved custom controller preset (`padpreset.1.`) holding
/// `bindings`, named, of layout `layout`, with `in_use` the bindings in
/// use and `extra` other settings: every setting by its name and value.
fn custom_file(
    layout: &str,
    bindings: &BTreeMap<String, String>,
    in_use: &BTreeMap<String, String>,
    extra: &[(&str, &str)],
) -> Vec<(String, String)> {
    let mut file: Vec<(String, String)> = vec![
        ("keys.layout".into(), layout.into()),
        (custom_key(1, PAD_CUSTOM_NAME), "Mine".into()),
    ];
    file.extend(
        bindings
            .iter()
            .map(|(name, value)| (custom_key(1, name), value.clone())),
    );
    file.extend(
        in_use
            .iter()
            .map(|(name, value)| (name.clone(), value.clone())),
    );
    file.extend(
        extra
            .iter()
            .map(|(name, value)| (name.to_string(), value.to_string())),
    );
    file
}

/// `custom_file` loaded as a start loads it (`loaded`).
fn load_custom_file(name: &str, file: &[(String, String)]) -> (Settings, BTreeMap<String, String>) {
    let pairs: Vec<(&str, &str)> = file
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    loaded(name, &pairs)
}

/// The saved custom presets' settings (`padpreset.`) among `values`.
fn customs_of<'a>(
    values: impl IntoIterator<Item = (&'a String, &'a String)>,
) -> BTreeMap<String, String> {
    let mut customs: BTreeMap<String, String> = values
        .into_iter()
        .filter(|(name, _)| name.starts_with(PAD_CUSTOM_PREFIX))
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect();
    // Old Controls, which an update from before layout 16 adds
    // (`save_original`), is no preset the file held.
    let mark = format!(".{}", ui::screens::pad_menu::ORIGINAL_MARK);
    let added: Vec<String> = (customs.keys())
        .filter_map(|name| name.strip_suffix(&mark).map(|slot| format!("{slot}.")))
        .collect();
    customs.retain(|name, _| !added.iter().any(|slot| name.starts_with(slot)));
    customs
}

/// A saved custom controller preset is the player's: no step that brings
/// an older file to the bindings' layout changes it. A file of every
/// layout from 1 to 17 holds one with chords that older steps move, drop
/// or merge where the bindings in use have them (old defaults, a chord
/// on RB of layout 4, Feat attack, Kick on LB with the D-pad's right and
/// LB with RB taken), its bindings in use either the same or other ones,
/// a reversed mouse and an old dead zone. Each loads with the preset's
/// settings as they were, its name too, and saves them so.
fn customs_kept_by_layouts() -> Result<String, String> {
    let slot: BTreeMap<String, String> = [
        (PAD_MODIFIER, "LeftTrigger"),
        ("pad.kick", "LB+DPadRight"),
        ("pad.wheel", "RightTrigger"),
        ("pad.lock_on", "RightThumb"),
        ("pad.saber_style", "LB+DPadRight"),
        ("pad.orbit", "LB+DPadLeft"),
        ("pad.solo", "LB+RightTrigger"),
        ("pad.jump", "RightTrigger:Hold"),
        ("pad.alt_attack", "LeftTrigger2"),
        ("pad.feat_attack", "North"),
        ("pad.crouch_toggle", "East"),
    ]
    .iter()
    .map(|(name, value)| (name.to_string(), value.to_string()))
    .collect();
    let other: BTreeMap<String, String> = [("pad.jump", "South"), ("pad.solo", "West")]
        .iter()
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .collect();
    let extra = [
        ("mouse.reverse", "true"),
        ("pad.deadzone", "0.15"),
        ("modpad.some_mod.input", "LB+RightTrigger"),
    ];
    let mut changed = Vec::new();
    for layout in 1..=17 {
        for (how, in_use) in [("same", &slot), ("other", &other)] {
            let file = custom_file(&layout.to_string(), &slot, in_use, &extra);
            let (settings, saved) =
                load_custom_file(&format!("customs-kept-{layout}-{how}"), &file);
            let wanted = customs_of(file.iter().map(|(name, value)| (name, value)));
            let read = customs_of(settings.values());
            let written = customs_of(&saved);
            if read != wanted || written != wanted {
                changed.push(format!(
                    "layout {layout}, in use {how}: read {read:?}, saved {written:?}"
                ));
            }
        }
    }
    check(
        changed.is_empty(),
        format!("34 files; changed: {changed:?}"),
    )
}

/// `read`, brought by the older steps (`relayout_steps`) to `main`'s layout
/// 15: each binding on `main`'s default (`layout_15`) is dropped, so that a
/// binding left out is on `main`'s default, as the probes of the older
/// layouts read them.
fn as_15(read: &mut BTreeMap<String, String>) {
    for (setting, old) in super::layout_15() {
        if read.get(&setting).is_some_and(|chord| *chord == old) {
            read.remove(&setting);
        }
    }
}

/// `main`'s controller bindings (layout 15) with `changes` over them, as
/// the pad reads them (`layout_15`).
fn pads_15(changes: &[(&str, &str)]) -> crate::pad::PadMap {
    let mut settings = Settings::defaults();
    settings.values.extend(super::layout_15());
    for (name, value) in changes {
        settings.values.insert((*name).into(), (*value).into());
    }
    settings.pads()
}

/// An edit on the Layout tab, saved: `value` is the slot saved into, the
/// preset the page showed (none: that slot), then the changes, a line each
/// (`key\tvalue`). As the page does it (`pad_presets::PadPresets::commit`):
/// the preset shown is applied first where it is not the one in use, the
/// changes are made to the bindings in use at once, and Save saves those
/// into the slot (`PAD_PRESET_SAVE`). A slot or preset that is not there
/// takes nothing.
fn edit_saved(settings: &mut Settings, value: &str) {
    use ui::screens::key_mapping::PAD_PRESET_SAVE;
    let mut lines = value.split('\n');
    let into = lines.next().unwrap_or("");
    let from = lines.next().filter(|from| !from.is_empty()).unwrap_or(into);
    let changes: Vec<(&str, &str)> = lines.filter_map(|line| line.split_once('\t')).collect();
    let known = |name: &str| {
        pad_preset_bindings(name).is_some()
            || ui::screens::key_mapping::custom_number(name)
                .is_some_and(|number| settings.pad_custom_saved(number))
    };
    let slot = ui::screens::key_mapping::custom_number(into)
        .filter(|number| *number <= ui::screens::key_mapping::PAD_CUSTOM_MAX);
    if !known(from) || slot.is_none() || changes.is_empty() {
        return;
    }
    if !settings.pad_preset_names().iter().any(|name| name == from) {
        settings.apply(PAD_PRESET, from);
    }
    for (key, value) in changes {
        settings.apply(key, value);
    }
    settings.apply(PAD_PRESET_SAVE, into);
}

/// A hand-edited file's `NaN` (which reads as a number) in a setting of
/// numbers gives that setting's default, as a word that is no number
/// does: the stick's dead zone, the look speeds and the mouse's
/// sensitivity stay numbers, so a stick at rest stays still.
fn not_numbers() -> Result<String, String> {
    let (settings, _) = loaded(
        "not-numbers",
        &[
            ("pad.deadzone", "NaN"),
            ("pad.sensitivity", "nan"),
            ("mouse.sensitivity", "NaN"),
        ],
    );
    let pad = settings.pad();
    let mouse = settings.mouse();
    let usual = Settings::defaults().pad();
    let rest = crate::pad::rest(bevy::math::Vec2::ZERO, pad.dead);
    let drift = crate::pad::rest(bevy::math::Vec2::new(0.02, 0.0), pad.dead);
    check(
        pad.dead == usual.dead
            && pad.turn == usual.turn
            && mouse.scale.is_finite()
            && rest == bevy::math::Vec2::ZERO
            && drift == bevy::math::Vec2::ZERO,
        format!(
            "dead zone {} (default {}), look speed {} (default {}), mouse scale {}; \
             a stick at rest reads {rest:?}, a drift of 2% {drift:?}",
            pad.dead, usual.dead, pad.turn, usual.turn, mouse.scale
        ),
    )
}

/// An edit changed back to what the preset holds leaves nothing modified:
/// Jump unbound and bound again on Default, and Default applied over a
/// change (the Default button), leave the bindings matching Default, with
/// nothing saved nowhere.
fn live_edits_back() -> Result<String, String> {
    use ui::screens::question::PAD_SNAPSHOT;
    let folder = std::env::temp_dir().join(format!("kjk-pad-back-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
    let mut settings = Settings::load_from(Some(folder.join("settings.json")));
    settings.apply(PAD_SNAPSHOT, "");
    let jump = settings
        .pad_rows()
        .into_iter()
        .find(|row| row.action == "jump")
        .map(|row| row.key)
        .unwrap_or_else(String::new);
    settings.apply("pad.jump", UNBOUND);
    let edited = (
        settings.pad_preset_name(),
        settings.pad_base_name(),
        settings.pad_unsaved(),
    );
    settings.apply("pad.jump", &jump);
    let back = (settings.pad_preset_name(), settings.pad_unsaved());
    settings.apply("pad.crouch", "North");
    settings.apply(PAD_PRESET, "default");
    let reset = (settings.pad_preset_name(), settings.pad_unsaved());
    let _ = std::fs::remove_dir_all(&folder);
    check(
        edited == (String::new(), "default".to_string(), true)
            && back == ("default".to_string(), false)
            && reset == ("default".to_string(), false)
            && !jump.is_empty(),
        format!("edited {edited:?}, Jump ({jump}) back {back:?}, Default over a change {reset:?}"),
    )
}

/// Default applied (`key_mapping::defaults`, the Default button) puts back
/// every binding of the game's own actions: an action's second button, a
/// "Guns" binding and a moved chord modifier alike. A mod's binding
/// stays.
fn default_restores_all() -> Result<String, String> {
    let mut settings = Settings::load_from(None);
    let fresh = Settings::load_from(None);
    settings.apply("pad.next_power", "LeftTrigger2,DPadUp");
    settings.apply("pad_gun.bar_1", "North");
    settings.apply("pad.modifier", "LeftTrigger2");
    settings.apply("modpad.probe.jump", "South");
    let changed = !settings.pads().same_bindings(&fresh.pads());
    for intent in ui::screens::key_mapping::defaults() {
        if let ui::intent::Intent::Setting(key, value) = intent {
            settings.apply(&key, &value);
        }
    }
    let restored =
        settings.pads().same_bindings(&fresh.pads()) && settings.pad_preset_name() == "default";
    let modded = settings.value("modpad.probe.jump").map(str::to_string);
    check(
        changed && restored && modded.as_deref() == Some("South"),
        format!("changed {changed}, restored {restored}, the mod's binding {modded:?}"),
    )
}

/// The controller menu's saves (`ui::screens::pad_presets::Saving`), as
/// their intents set them, every edit being in use at once:
/// - Default changed and saved as new goes to the first empty slot, which
///   it then matches, and is noted as saved as.
/// - A custom preset changed and saved as new goes to the next empty slot;
///   the preset it came from keeps its bindings and its name.
/// - Save back into the custom preset changed; a save over a slot that
///   held a preset (the save box) is noted as over.
/// - A slot deleted is the first empty one again.
/// - The settings file read again has the presets and the bindings saved.
fn save_flow() -> Result<String, String> {
    use ui::screens::key_mapping::{PAD_PRESET_DELETE, PAD_PRESET_SAVE};
    use ui::screens::question::PAD_SNAPSHOT;
    use ui::vm::PadSaved;
    let folder = std::env::temp_dir().join(format!("kjk-pad-save-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
    let file = folder.join("settings.json");
    let mut settings = Settings::load_from(Some(file.clone()));
    settings.apply(PAD_SNAPSHOT, "");
    let jump = |settings: &Settings| {
        settings
            .pad_rows()
            .into_iter()
            .find(|row| row.action == "jump")
            .map(|row| row.key)
            .unwrap_or_else(String::new)
    };
    let custom_jump = |settings: &Settings, number: usize| {
        settings
            .pad_custom_rows()
            .get(number - 1)
            .and_then(|rows| rows.iter().find(|row| row.action == "jump").cloned())
            .map(|row| row.key)
    };
    let how = |settings: &Settings| settings.pad_saved().0.map(|(_, how, preset)| (how, preset));
    // Default changed and saved as new: Custom #1, in use.
    settings.apply("pad.jump", UNBOUND);
    let changed = (settings.pad_preset_name(), settings.pad_base_name());
    settings.apply(PAD_PRESET_SAVE, "custom_1");
    let first = (
        settings.pad_preset_name(),
        jump(&settings),
        how(&settings),
        settings.pad_unsaved(),
    );
    // Custom #1 renamed, changed, and saved as new: Custom #2.
    settings.apply(PAD_PRESET_RENAME, "custom_1\nDuel");
    let renamed = settings.pad_custom_names();
    settings.apply("pad.jump", "North");
    settings.apply(PAD_PRESET_SAVE, "custom_2");
    let second = (
        settings.pad_preset_name(),
        custom_jump(&settings, 1),
        custom_jump(&settings, 2),
        how(&settings),
        settings.pad_custom_names() == renamed,
    );
    // Custom #2 changed and saved back into itself.
    settings.apply("pad.jump", "West");
    let base = settings.pad_base_name();
    settings.apply(PAD_PRESET_SAVE, "custom_2");
    let into = (base, custom_jump(&settings, 2), how(&settings));
    // Default applied, changed and saved over Custom #1 from the save box.
    settings.apply(PAD_PRESET, "default");
    settings.apply("pad.jump", "East");
    settings.apply(PAD_PRESET_SAVE, "custom_1");
    let over = (settings.pad_preset_name(), how(&settings));
    // Custom #1 deleted: its slot is empty again.
    settings.apply(PAD_PRESET_DELETE, "custom_1");
    let gap = (settings.pad_custom_saved(1), settings.pad_custom_saved(2));
    // Read again from the file.
    let again = Settings::load_from(Some(file));
    let kept = (custom_jump(&again, 2), again.pad_custom_saved(1));
    let _ = std::fs::remove_dir_all(&folder);
    let as_slot = |slot: &str| slot.to_string();
    check(
        changed == (String::new(), "default".to_string())
            && first.0 == "custom_1"
            && first.1.is_empty()
            && first.2 == Some((PadSaved::As, as_slot("custom_1")))
            && !first.3
            && second.0 == "custom_2"
            && second.1.as_deref() == Some("")
            && second.2.as_deref() == Some("North")
            && second.3 == Some((PadSaved::New, as_slot("custom_2")))
            && second.4
            && into.0 == "custom_2"
            && into.1.as_deref() == Some("West")
            && into.2 == Some((PadSaved::To, as_slot("custom_2")))
            && over
                == (
                    "custom_1".to_string(),
                    Some((PadSaved::Over, as_slot("custom_1"))),
                )
            && gap == (false, true)
            && kept.0.as_deref() == Some("West")
            && !kept.1,
        format!(
            "changed {changed:?}; as new {first:?}; renamed {renamed:?}, as new from it {second:?}; into {into:?}; over {over:?}; deleted #1 {gap:?}; read again {kept:?}"
        ),
    )
}

/// Mouse and Keyboard's edits are kept as they are made: it has no Save.
/// The settings file read again has them.
fn keys_kept() -> Result<String, String> {
    let folder = std::env::temp_dir().join(format!("kjk-keys-kept-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
    let file = folder.join("settings.json");
    let mut settings = Settings::load_from(Some(file.clone()));
    let jump = |settings: &Settings| {
        (settings.rows().into_iter())
            .find(|row| row.action == "jump")
            .map(|row| row.key)
    };
    settings.apply("key.jump", "KeyJ");
    settings.apply("mouse.sensitivity", "0.80");
    let again = Settings::load_from(Some(file));
    let kept = (
        jump(&again),
        again.value("mouse.sensitivity").map(str::to_string),
    );
    let _ = std::fs::remove_dir_all(&folder);
    check(
        kept == (Some("KeyJ".to_string()), Some("0.80".to_string())),
        format!("read again {kept:?}"),
    )
}

/// A hand-edited file's `inf` (which reads as a number) for the stick's
/// dead zone gives its default, as the controller page shows it ("Stick
/// Dead Zone: 13%"), not a dead zone of the whole stick, which left the
/// sticks doing nothing while the page said 13%.
fn not_finite() -> Result<String, String> {
    let mut seen = Vec::new();
    let usual = Settings::defaults().pad();
    let mut ok = true;
    for value in ["inf", "-inf", "infinity"] {
        let (settings, _) = loaded("not-finite", &[("pad.deadzone", value)]);
        let pad = settings.pad();
        let pushed = crate::pad::rest(bevy::math::Vec2::new(0.5, 0.0), pad.dead);
        ok &= pad.dead == usual.dead && pushed != bevy::math::Vec2::ZERO;
        seen.push(format!(
            "{value}: dead zone {} (default {}), half pushed {pushed:?}",
            pad.dead, usual.dead
        ));
    }
    check(ok, seen.join("; "))
}

/// An action on more than one controller button (`pad.<action>` naming
/// them with commas, `MAX_BUTTONS` at most):
/// - the built-in presets give none more than one, but the power wheel's
///   steps (`PAD_MORE`);
/// - an old file's single chord loads and is written as it was;
/// - several load in order, the same one once, and past three the rest
///   are dropped; they are written back joined, and the file read again
///   gives them;
/// - a chord modifier moved moves every one of them (Block keeps its
///   others), and never gains a second button itself;
/// - bindings with one more button match no preset, and taken off again
///   match the default once more.
fn pad_duplicates() -> Result<String, String> {
    use crate::pad::Chord;
    let folder = std::env::temp_dir().join(format!("kjk-pad-dups-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
    let path = folder.join("settings.json");
    let one = |name: &str| Chord::named(name).expect("a chord");
    let built_in = (pad_preset_rows().iter()).all(|(_, rows)| {
        // But the power wheel's steps, on X and B too (`PAD_MORE`).
        (rows.iter()).all(|row| {
            row.more.is_empty() || matches!(row.action.as_str(), "next_power" | "previous_power")
        })
    });
    let mut settings = Settings::load_from(Some(path.clone()));
    let matched_before = settings.pad_preset_names();
    settings.apply("pad.jump", "South");
    let old = (
        settings.pads().chords(Action::Jump) == [one("South")],
        settings.pad_bindings().get("pad.jump").map(String::as_str) == Some("South"),
    );
    settings.apply("pad.jump", "South,DPadUp,South,LB+North,RightThumb");
    let kept = settings.pads().chords(Action::Jump);
    let read = kept == [one("South"), one("DPadUp"), one("LB+North")];
    let written = settings.pad_bindings().get("pad.jump").cloned();
    let row = (settings.pad_rows().into_iter()).find(|row| row.action == "jump");
    let rows = row.as_ref().map(|row| (row.key.clone(), row.more.clone()));
    let matched_with = settings.pad_preset_names();
    drop(settings);
    let mut reread = Settings::load_from(Some(path.clone()));
    let round = reread.pads().chords(Action::Jump) == kept;
    // Taken off again, the bindings are the default's once more.
    reread.apply("pad.jump", "South");
    let matched_after = reread.pad_preset_names();
    reread.apply("pad.jump", "South,DPadUp,LB+North");
    drop(reread);
    // The modifier moved to RB: each of Block's buttons and each chord
    // through it moves with it.
    let mut moved = Settings::load_from(Some(path.clone()));
    moved.apply("pad.block", "LeftTrigger,West");
    let block_before = moved.pads().chords(Action::Block);
    moved.apply("pad.modifier", "RightTrigger");
    let block_after = moved.pads().chords(Action::Block);
    let jump_after = moved.pads().chords(Action::Jump);
    let modifier_value = moved.values.get("pad.modifier").cloned();
    moved.apply("pad.modifier", "RightTrigger,West");
    let modifier_single = moved.values.get("pad.modifier") == modifier_value.as_ref();
    let block_moved = block_after == [one("RightTrigger"), one("West")]
        && jump_after == [one("South"), one("DPadUp"), one("RightTrigger+North")];
    let _ = std::fs::remove_dir_all(&folder);
    let matching = matched_before.contains(&"default".to_string())
        && !matched_with.contains(&"default".to_string())
        && matched_after.contains(&"default".to_string());
    check(
        built_in
            && old == (true, true)
            && read
            && written.as_deref() == Some("South,DPadUp,LB+North")
            && rows
                == Some((
                    "South".to_string(),
                    vec!["DPadUp".to_string(), "LB+North".to_string()],
                ))
            && round
            && block_moved
            && modifier_single
            && matching,
        format!(
            "built-ins one each {built_in}; old file {old:?}; read {kept:?}, written {written:?}, \
             row {rows:?}, read again {round}; Block {block_before:?} -> {block_after:?}, \
             jump {jump_after:?}, modifier kept single {modifier_single}; matched \
             {matched_before:?} / {matched_with:?} / {matched_after:?}"
        ),
    )
}

/// An older file's controller binding of Free look's old second key
/// (`pad.free_look`, `Action::FreeLook`) becomes one more button of Free
/// look's own (`pad.orbit`), within `MAX_BUTTONS`, in the bindings and in a
/// saved preset, and is dropped from the file; with Free look full it is
/// dropped alone. Each list has one row named "Free look (hold)"; the
/// keys keep the second key's row, "Free look (second key)", and the
/// controller has none.
fn free_look_merged() -> Result<String, String> {
    let orbit = |settings: &Settings| {
        (settings.pad_rows().into_iter())
            .find(|row| row.action == "orbit")
            .map(|row| {
                let mut keys = vec![row.key];
                keys.extend(row.more);
                keys
            })
    };
    let (merged, saved) = loaded(
        "free-look-merged",
        &[
            ("keys.layout", KEY_LAYOUT.1),
            ("pad.free_look", "RightThumb:Hold"),
            ("padpreset.1.pad.orbit", "LB+DPadDown:Hold"),
            ("padpreset.1.pad.free_look", "LB+West"),
        ],
    );
    let (full, full_saved) = loaded(
        "free-look-full",
        &[
            ("keys.layout", KEY_LAYOUT.1),
            ("pad.orbit", "LB+DPadDown:Hold,West:Hold,North:Hold"),
            ("pad.free_look", "RightThumb:Hold"),
        ],
    );
    // A file of layout 19 is a test build's: its bindings take today's
    // defaults once (the review's E1), its old second key with them.
    let (then, _) = loaded(
        "free-look-19",
        &[
            ("keys.layout", "19"),
            ("pad.free_look", "LB+DPadRight:Hold"),
        ],
    );
    let then_orbit = orbit(&then);
    let named = |settings: &Settings| {
        let count = |rows: Vec<KeyRow>| {
            rows.iter()
                .filter(|row| row.label == "Free look (hold)")
                .count()
        };
        (count(settings.rows()), count(settings.pad_rows()))
    };
    let merged_orbit = orbit(&merged);
    let second = (merged.rows().into_iter())
        .find(|row| row.action == "free_look")
        .map(|row| row.label);
    let full_orbit = orbit(&full);
    let preset = saved.get("padpreset.1.pad.orbit").cloned();
    let dropped = [&saved, &full_saved]
        .iter()
        .all(|saved| saved.keys().all(|name| !name.ends_with("pad.free_look")));
    check(
        merged_orbit
            == Some(vec![
                "LB+DPadUp:Hold".to_string(),
                "RightThumb:Hold".to_string(),
            ])
            && preset.as_deref() == Some("LB+DPadDown:Hold,LB+West")
            && full_orbit
                == Some(vec![
                    "LB+DPadDown:Hold".to_string(),
                    "West:Hold".to_string(),
                    "North:Hold".to_string(),
                ])
            && then_orbit == Some(vec!["LB+DPadUp:Hold".to_string()])
            && dropped
            && named(&merged) == (1, 1)
            && second.as_deref() == Some("Free look (second key)")
            && !merged
                .pad_rows()
                .iter()
                .any(|row| row.action == "free_look"),
        format!(
            "Free look's buttons {merged_orbit:?}, the preset's {preset:?}, full {full_orbit:?}; \
             layout 19's {then_orbit:?}; \
             free_look dropped {dropped}; rows named Free look (keys, pad) {:?}, the keys' second key {second:?}",
            named(&merged)
        ),
    )
}

/// RT's callout names what LB with RT makes, from the bindings: on
/// Default (Block on LB alone) "With LB: Perfect block", on LT Block (LB
/// only the chord modifier) "With LB: Kata", each with its own line "With
/// guns, LB: Ranged feat"; the controller's list names the action so too
/// ("Perfect block/ranged feat", "Kata/ranged feat"). A custom preset
/// with Block moved off LB names the kata, as the words follow the
/// bindings and not the preset.
/// Where the alternate attack is on a button of its own, RT says too that the
/// two together make the kata ("With LT: Kata", `pad_presets::kata_line`).
fn under_block_named() -> Result<String, String> {
    let presets = pad_preset_rows();
    let vm = ui::vm::ViewModel {
        pad_names: crate::pad::PadKind::Xbox.names(),
        pad_presets: presets.clone(),
        ..ui::vm::ViewModel::default()
    };
    let default = presets
        .first()
        .map(|(_, rows)| rows.clone())
        .ok_or("no presets")?;
    let rt = |rows: &[KeyRow]| {
        let callouts = ui::screens::pad_presets::callouts(rows, &default, &vm);
        let callout = (callouts.iter())
            .find(|callout| callout.button == "RightTrigger2")
            .cloned();
        let words = |segments: &[ui::components::pad_diagram::Segment]| -> Vec<String> {
            (segments.iter())
                .map(|segment| String::from_utf8_lossy(&segment.words).into_owned())
                .collect()
        };
        callout.map_or_else(Vec::new, |callout| {
            [callout.alone, callout.chorded, callout.gun]
                .iter()
                .flat_map(|segments| words(segments))
                .collect()
        })
    };
    let label = |rows: &[KeyRow]| {
        (rows.iter())
            .find(|row| row.action == "duel_alt_attack")
            .map(|row| row.label.clone())
    };
    let lines = |words: &[&str]| -> Vec<String> { words.iter().map(|w| w.to_string()).collect() };
    let mut seen = Vec::new();
    let mut ok = true;
    for (name, rows) in &presets {
        let (want, list) = match name.as_str() {
            "default" => (
                lines(&[
                    "Attack",
                    "With LT: Kata",
                    "With LB: Perfect block",
                    "Guns, LB: Ranged feat",
                ]),
                "Perfect block/ranged feat",
            ),
            "lt_block" => (
                lines(&["Attack", "With LB: Kata", "Guns, LB: Ranged feat"]),
                "Kata/ranged feat",
            ),
            _ => continue,
        };
        let got = rt(rows);
        ok &= got == want && label(rows).as_deref() == Some(list);
        seen.push(format!("{name}: {got:?} {:?}", label(rows)));
    }
    // Default with Block moved to LT: LB with RT is the kata.
    let mut moved = Settings::defaults();
    moved.apply("pad.block", "LeftTrigger2");
    let rows = moved.pad_rows();
    let got = rt(&rows);
    ok &= got == lines(&["Attack", "With LB: Kata", "Guns, LB: Ranged feat"])
        && label(&rows).as_deref() == Some("Kata/ranged feat");
    seen.push(format!("block on LT: {got:?}"));
    // The kata's line follows the alternate attack: on another button, on a
    // chord and on none.
    for (key, want) in [
        ("DPadUp", Some("With D-pad up: Kata")),
        ("LeftThumb", Some("With LS: Kata")),
        ("LB+DPadUp", None),
        ("none", None),
    ] {
        let mut moved = Settings::defaults();
        moved.apply("pad.alt_attack", key);
        let got = rt(&moved.pad_rows());
        let kata = got.iter().find(|line| line.ends_with("Kata"));
        ok &= kata.map(String::as_str) == want;
        seen.push(format!("alternate attack on {key}: {kata:?}"));
    }
    if ok {
        Ok(seen.join("; "))
    } else {
        Err(seen.join("; "))
    }
}

/// The action bar's second set (`pad::SECOND_SET`) in the settings:
/// - By default Second set is on LB with RB held, in the Bindings list's
///   power wheel and action bar section after slot 4, slots 5 to 8 on
///   it with A, B, X and Y (`SecondSet+South`), and Next feat is on the
///   D-pad's up, LB with RB tapped kicking; LT Block's the same.
/// - Moved (`pad.second_set`), the slots go with it: a file that names
///   no slot keeps them on Second set's chord, wherever it is.
/// - Slots 5 to 8 rebind as any action does, and their chords' names read
///   back as written.
/// - An older file that binds another action to LB with RB held, and
///   names no Second set, keeps that action there; Second set is left
///   unbound, and slots 5 to 8 are reached by no button. The file is not
///   changed for it.
fn second_set_settings() -> Result<String, String> {
    let with = |pairs: &[(&str, &str)]| {
        let mut settings = Settings::defaults();
        for (name, value) in pairs {
            settings.values.insert((*name).into(), (*value).into());
        }
        settings
    };
    let row = |settings: &Settings, action: &str| {
        settings
            .pad_rows()
            .into_iter()
            .find(|row| row.action == action)
            .map(|row| row.key)
    };
    let some = |value: &str| Some(value.to_string());
    let defaults = Settings::defaults();
    let set = row(&defaults, "second_set");
    let slots = ["bar_5", "bar_6", "bar_7", "bar_8"].map(|bar| row(&defaults, bar));
    let feat = row(&defaults, "next_feat");
    let presets = crate::settings::pad_preset_rows();
    let lt_block = (presets.iter())
        .find(|(name, _)| name == "lt_block")
        .and_then(|(_, rows)| rows.iter().find(|row| row.action == "second_set"))
        .map(|row| row.key.clone());
    let section = ui::screens::key_mapping::SECTIONS
        .iter()
        .find_map(|(_, actions)| {
            actions
                .iter()
                .position(|action| *action == "second_set")
                .map(|at| actions[at - 1])
        });
    let moved = with(&[("pad.second_set", "LB+DPadDown:Hold")]).pads();
    let moved_slot =
        (moved.chord(Action::Bar5)).map_or_else(String::new, |chord| moved.button_names(chord));
    let rebound = with(&[("pad.bar_6", "LB+DPadLeft")]);
    let rebound_slot = row(&rebound, "bar_6");
    let old = with(&[("pad.orbit", "LB+RightTrigger:Hold")]);
    let old_pads = old.pads();
    let old_set = row(&old, "second_set");
    let old_orbit = row(&old, "orbit");
    let reached = old_pads.reaches(Action::Bar5);
    let named_set = with(&[
        ("pad.orbit", "LB+RightTrigger:Hold"),
        ("pad.second_set", "LB+DPadDown:Hold"),
    ]);
    let kept = row(&named_set, "second_set");
    let unchanged = !old.values.contains_key("pad.second_set");
    check(
        set == some("LB+RightTrigger:Hold")
            && slots
                == ["South", "East", "West", "North"]
                    .map(|face| some(&format!("SecondSet+{face}")))
            && feat == some("DPadUp")
            && lt_block == set
            && section == Some("bar_4")
            && moved_slot == "LB+DPadDown+South"
            && rebound_slot == some("LB+DPadLeft")
            && old_set == some("")
            && old_orbit == some("LB+RightTrigger:Hold")
            && !reached
            && kept == some("LB+DPadDown:Hold")
            && unchanged,
        format!(
            "default {set:?}, slots 5 to 8 {slots:?}, Next feat {feat:?}, LT Block's {lt_block:?}, listed after {section:?}; moved, slot 5 on {moved_slot:?}; slot 6 rebound {rebound_slot:?}; an older file with Free look on it: Second set {old_set:?}, Free look {old_orbit:?}, slot 5 reached {reached}, file unchanged {unchanged}; with Second set named {kept:?}"
        ),
    )
}

/// A hand-edited file that puts Second set on a chord of its own set
/// ("pad.second_set": "SecondSet+South") names no chord for it: Second set
/// keeps its default (LB with RB held), and slots 5 to 8 stay on it. Read
/// as it was, the list named every slot "With SecondSet+A".
fn second_set_not_its_own() -> Result<String, String> {
    let (settings, _) = loaded(
        "second-set-own",
        &[
            ("keys.layout", KEY_LAYOUT.1),
            ("pad.second_set", "SecondSet+South"),
        ],
    );
    let set = settings
        .pads()
        .chord(Action::SecondSet)
        .map(crate::pad::Chord::name);
    check(
        set.as_deref() == Some("LB+RightTrigger:Hold"),
        format!("Second set {set:?}"),
    )
}

/// A file of layout 15 (main's, before the overhaul) takes today's
/// controller defaults, Default in use, and keeps the bindings it had as
/// the saved preset "Old Controls" (`save_original`), which the main menu
/// tells of once (`PAD_ORIGINAL_NOTICE`). On layout 15's defaults the
/// preset is main's default layout; with bindings of the player's own, it
/// holds those. Controller settings that are no binding stay. An unchanged
/// file of v0.25.0 (layout 8) keeps every action of `main` as `main` binds
/// it (`MAIN_PAD`; Aim on the left trigger), and every other action of
/// `main` on no button. A file of a test build (layouts 16 to 19) takes
/// today's defaults, nothing saved or told; one that holds a saved preset
/// already keeps it, and nothing is saved or told.
fn old_controls() -> Result<String, String> {
    let file = |pairs: &[(&str, &str)]| -> BTreeMap<String, String> {
        let mut read: BTreeMap<String, String> = (pairs.iter())
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect();
        relayout(&mut read);
        read
    };
    let got = |read: &BTreeMap<String, String>, key: &str| read.get(key).cloned();
    let some = |value: &str| Some(value.to_string());
    let slot = |name: &str| custom_key(1, &format!("pad.{name}"));
    let mut findings = Vec::new();
    let plain = file(&[("keys.layout", "15"), ("pad.deadzone", "20")]);
    // Main's defaults (`pad::PAD` on main), by their settings, the answers
    // to a join request's with them.
    for (name, chord) in MAIN_PAD {
        if got(&plain, &slot(name)) != some(chord) {
            findings.push(format!(
                "Old Controls' {name} is {:?}",
                got(&plain, &slot(name))
            ));
        }
    }
    let in_use = (plain.keys()).filter(|key| pad_binding(key)).count();
    if got(&plain, &custom_key(1, PAD_CUSTOM_NAME)) != some(ORIGINAL_NAME)
        || in_use != 0
        || plain.contains_key(PAD_BASE)
        // Nothing changed: told only once a controller plays (the review's
        // F1), not to one who plays with keys alone.
        || got(&plain, PAD_ORIGINAL_NOTICE) != some(ui::screens::pad_menu::ORIGINAL_ON_PAD)
        || got(&plain, &custom_key(1, ui::screens::pad_menu::ORIGINAL_MARK)) != some("1")
        || got(&plain, "pad.deadzone") != some("20")
    {
        findings.push(format!("on main's defaults: {plain:?}"));
    }
    // The player's own bindings are the preset's, and Default is in use.
    let own = file(&[
        ("keys.layout", "15"),
        ("pad.jump", "North"),
        ("pad.leader", "South"),
    ]);
    if got(&own, &slot("jump")) != some("North")
        || got(&own, &slot("leader")) != some("South")
        || got(&own, &slot("wheel")) != some("RightTrigger")
        || own.contains_key("pad.jump")
        || got(&own, PAD_ORIGINAL_NOTICE) != some("1")
    {
        findings.push(format!("with the player's own: {own:?}"));
    }
    // v0.25.0's layout 8, unchanged: every action of main as main has it.
    let released = file(&[("keys.layout", "8")]);
    let today = crate::pad::PadMap::defaults();
    for (action, name, ..) in ACTIONS {
        if ADDED_SINCE_15.contains(&name) {
            continue;
        }
        let wanted = (MAIN_PAD.iter())
            .find(|(main, _)| *main == name)
            .map(|(_, chord)| (*chord).to_string());
        let kept = got(&released, &slot(name));
        let unbound = kept.as_deref().is_none_or(|kept| kept == UNBOUND);
        let good = match &wanted {
            Some(chord) => kept.as_ref() == Some(chord),
            None => unbound || today.chord(action).is_none(),
        };
        if !good {
            findings.push(format!("v0.25.0's {name} is {kept:?}, main's {wanted:?}"));
        }
    }
    if got(&released, &custom_key(1, PAD_MODIFIER)) != some("LeftTrigger") {
        findings.push(format!(
            "v0.25.0's chord modifier {:?}",
            got(&released, &custom_key(1, PAD_MODIFIER))
        ));
    }
    // The launcher's, written before the game was played: nobody's old controls.
    let unplayed = file(&[("mods.profile.k1", "default-k1")]);
    if unplayed.contains_key(&custom_key(1, PAD_CUSTOM_NAME))
        || unplayed.contains_key(PAD_ORIGINAL_NOTICE)
        || got(&unplayed, KEY_LAYOUT.0).as_deref() != Some(KEY_LAYOUT.1)
    {
        findings.push(format!("a file with no bindings: {unplayed:?}"));
    }
    // A test build's layout 16 to 19: today's defaults, nothing saved or
    // told.
    for layout in ["16", "17", "18", "19"] {
        let later = file(&[("keys.layout", layout), ("pad.jump", "North")]);
        if later.contains_key(&custom_key(1, PAD_CUSTOM_NAME))
            || later.contains_key(PAD_ORIGINAL_NOTICE)
            || later.contains_key("pad.jump")
            || got(&later, KEY_LAYOUT.0).as_deref() != Some(KEY_LAYOUT.1)
        {
            findings.push(format!("layout {layout}: {later:?}"));
        }
    }
    // A file holding a saved preset already: nothing saved or told.
    let held = file(&[
        ("keys.layout", "15"),
        ("padpreset.1.pad.modifier", "LeftTrigger"),
        ("padpreset.1.name", "Mine"),
    ]);
    if got(&held, &custom_key(1, PAD_CUSTOM_NAME)) != some("Mine")
        || held.contains_key(&custom_key(2, PAD_CUSTOM_NAME))
        || held.contains_key(PAD_ORIGINAL_NOTICE)
    {
        findings.push(format!("holding a preset: {held:?}"));
    }
    // Saved over, Old Controls keeps its name but is the player's preset
    // now: its mark goes, and its page says what any saved one does.
    // Deleted, the slot is empty, mark and all.
    use ui::screens::key_mapping::{PAD_PRESET_DELETE, PAD_PRESET_SAVE};
    let mark = custom_key(1, ui::screens::pad_menu::ORIGINAL_MARK);
    let (mut over, _) = loaded("old-controls-over", &[("keys.layout", "15")]);
    let marked = over.value(&mark) == Some("1");
    over.apply(PAD_PRESET_SAVE, "custom_1");
    if !marked
        || over.value(&mark).is_some()
        || over.value(&custom_key(1, PAD_CUSTOM_NAME)) != Some(ORIGINAL_NAME)
    {
        findings.push(format!(
            "saved over: marked first {marked}, mark {:?}, name {:?}",
            over.value(&mark),
            over.value(&custom_key(1, PAD_CUSTOM_NAME))
        ));
    }
    let (mut gone, _) = loaded("old-controls-gone", &[("keys.layout", "15")]);
    gone.apply(PAD_PRESET_DELETE, "custom_1");
    if gone.value(&mark).is_some() || gone.pad_custom_saved(1) {
        findings.push(format!("deleted: mark {:?}", gone.value(&mark)));
    }
    check(
        findings.is_empty(),
        format!("Old Controls kept, Default in use; {}", findings.join("; ")),
    )
}

/// The bindings of the saved preset an update from before layout 16 kept
/// (`save_original`, slot 1 in a file that held none), as settings of
/// their own: what the file's controller bindings were as layout 15 had
/// them, while Default is in use.
fn old_controls_of(settings: &Settings) -> Settings {
    let mut kept = Settings::defaults();
    kept.values.extend(custom_bindings(&settings.values, 1));
    kept
}

/// Each set of controls has bindings of its own (`Settings::switch_pad_set`):
/// - a set used the first time starts as a copy of the set in use;
/// - a preset applied and a binding moved in Classic's change nothing of
///   Jedi Academy's, whose bindings and preset come back as they were;
/// - Classic's come back as they were left, preset and all;
/// - a mod's binding is every set's, untouched by a preset in either;
/// - the controller's own settings (its kind) are every set's;
/// - the set in use is kept in the file only where it is not Jedi Academy's.
fn pad_sets_apart() -> Result<String, String> {
    const CLASSIC: &str = "kjk.kotor.classic_rtwp";
    const MOD: &str = "modpad.kjk.kotor.classic_rtwp.queue_clear";
    const OTHER: &str = "modpad.other.go";
    let lt_block = PAD_PRESETS[1].0;
    let mut settings = Settings::defaults();
    settings.apply("pad.crouch", "North");
    settings.apply(OTHER, "LB+North");
    settings.apply("pad.kind", "ps5");
    settings.apply(PAD_PRESET_SAVE, "custom_3");
    let ja_crouch = settings.value("pad.crouch").map(str::to_string);
    settings.apply(PAD_LIVE, CLASSIC);
    // On its own defaults, not Jedi Academy's as the player has them.
    let own_start = settings.value("pad.crouch").map(str::to_string) != ja_crouch
        && settings.pad_preset_name() == "default";
    let own_presets = !settings.pad_custom_saved(3) && settings.pad_base_name() == "default";
    settings.apply(PAD_PRESET, lt_block);
    let classic_preset = settings.pad_preset_name();
    settings.apply("pad.stealth", "DPadUp");
    let classic_custom = settings.pad_preset_name();
    let classic_stealth = settings.value("pad.stealth").map(str::to_string);
    let in_file = settings.value(PAD_LIVE) == Some(CLASSIC);
    settings.apply(PAD_LIVE, crate::combat_modes::PAD_SET_JA);
    let ja_back = settings.value("pad.crouch").map(str::to_string) == ja_crouch
        && settings.value("pad.stealth") != Some("DPadUp")
        && settings.pad_preset_name() != lt_block;
    let ja_unmarked = settings.value(PAD_LIVE).is_none();
    let ja_presets = settings.pad_custom_saved(3);
    let shared =
        settings.value(OTHER) == Some("LB+North") && settings.value("pad.kind") == Some("ps5");
    settings.apply(PAD_LIVE, CLASSIC);
    let classic_back = settings.pad_preset_name() == classic_custom
        && settings.value("pad.stealth").map(str::to_string) == classic_stealth
        && settings.value(OTHER) == Some("LB+North");
    // Classic's own buttons are its presets': one moved is no preset's, saved
    // it is, and Default puts it back.
    settings.apply(PAD_PRESET, "default");
    let own_default = settings.value(MOD).is_none() && settings.pad_preset_name() == "default";
    settings.apply(MOD, "LB+East");
    let unnamed = settings.pad_preset_name().is_empty();
    settings.apply(PAD_PRESET_SAVE, "custom_1");
    settings.apply(PAD_PRESET, "default");
    settings.apply(PAD_PRESET, "custom_1");
    let own_saved =
        settings.value(MOD) == Some("LB+East") && settings.pad_preset_name() == "custom_1";
    settings.apply(PAD_LIVE, crate::combat_modes::PAD_SET_JA);
    settings.apply(PAD_PRESET, "default");
    let ja_leaves = settings.value(MOD) == Some("LB+East") && !settings.pad_custom_saved(1);
    // Discard's point is each set's own.
    settings.apply(PAD_SNAPSHOT, "");
    settings.apply("pad.crouch", "LeftThumb:Hold");
    let was = settings.pad_unsaved();
    settings.apply(PAD_LIVE, CLASSIC);
    settings.apply(PAD_LIVE, crate::combat_modes::PAD_SET_JA);
    let undo_kept = was && settings.pad_unsaved();
    // What Classic binds by default is in its Default, which it starts with,
    // and never in Jedi Academy's, whose changes it does not have.
    const MOVED: &str = "modpad.kjk.kotor.classic_rtwp.moved";
    const OWN_KEY: &str = "modkey.kjk.kotor.classic_rtwp.queue_cancel";
    let set = ui::vm::PadSet {
        id: CLASSIC.into(),
        binds: true,
        off: vec!["holster".into()],
        always: vec!["switch_combat_mode".into()],
        old: vec![
            (MOVED.into(), "LB+West".into()),
            (MOD.into(), "LB+North".into()),
        ],
        keys: ui::vm::KeySet {
            defaults: vec![("use".into(), "KeyF".into())],
            ..Default::default()
        },
        defaults: [
            ("journal", "LB+RightTrigger"),
            ("party", "North:Hold"),
            ("switch_combat_mode", "LB+RightThumb:Hold"),
        ]
        .map(|(action, chord)| (action.to_string(), chord.to_string()))
        .to_vec(),
        ..Default::default()
    };
    let started = |crouch: Option<&str>| {
        let mut settings = Settings::defaults();
        settings.note_pad_sets(std::slice::from_ref(&set));
        if let Some(crouch) = crouch {
            settings.apply("pad.crouch", crouch);
        }
        settings.apply(PAD_LIVE, CLASSIC);
        settings
    };
    let chord = |settings: &Settings, action: Action| {
        (settings.pads().chord(action)).map(crate::pad::Chord::name)
    };
    let mut fresh = started(None);
    let fresh_default = fresh.pad_preset_name() == "default"
        && chord(&fresh, Action::Journal).as_deref() == Some("LB+RightTrigger")
        && chord(&fresh, Action::Party).as_deref() == Some("North:Hold")
        && chord(&fresh, Action::SwitchCombatMode).as_deref() == Some("LB+RightThumb:Hold");
    let mut put_back = true;
    for how in [(PAD_PRESET, "default"), ("reset", "pad")] {
        fresh.apply("pad.journal", "none");
        put_back &= fresh.pad_preset_name().is_empty();
        fresh.apply(how.0, how.1);
        put_back &= fresh.pad_preset_name() == "default"
            && chord(&fresh, Action::Journal).as_deref() == Some("LB+RightTrigger");
    }
    fresh.apply(PAD_LIVE, crate::combat_modes::PAD_SET_JA);
    let ja_plain = fresh.pad_preset_name() == "default"
        && chord(&fresh, Action::Journal).is_none()
        && chord(&fresh, Action::SwitchCombatMode).as_deref() == Some("LB+Select:Hold");
    let theirs = started(Some("LB+RightTrigger"));
    let not_theirs = chord(&theirs, Action::Crouch).as_deref() == Some("East")
        && chord(&theirs, Action::Journal).as_deref() == Some("LB+RightTrigger");
    // After an update, Old Controls is a preset of each set: Classic's holds
    // its own buttons as they were too, whatever became of Jedi Academy's,
    // and Keep my old controls puts it in use in both.
    let marked =
        |settings: &Settings| (1..=PAD_CUSTOM_MAX).find(|number| settings.pad_custom_old(*number));
    let updated = |name: &str| {
        let was = [
            ("keys.layout", "15"),
            ("pad.stealth", "DPadUp"),
            (MOD, "LB+East"),
            ("key.map", "KeyN"),
            ("key.use", "KeyJ"),
            (OWN_KEY, "KeyO"),
        ];
        let (mut settings, _) = loaded(name, &was);
        settings.note_pad_sets(std::slice::from_ref(&set));
        settings
    };
    let mut old = updated("old-controls-sets");
    let ja_old = marked(&old) == Some(1) && old.pad_preset_name() == "default";
    old.apply(ui::screens::key_mapping::PAD_PRESET_DELETE, "custom_1");
    old.apply(PAD_LIVE, CLASSIC);
    let classic_old = marked(&old) == Some(1)
        && old.pad_preset_name() == "default"
        && old.value(MOD).is_none()
        && old.value(&custom_key(1, MOD)) == Some("LB+East")
        // One moved since, as it was; one the player bound, as they did.
        && old.value(&custom_key(1, MOVED)) == Some("LB+West")
        && old.value(MOVED).is_none()
        && old.value(&custom_key(1, PAD_CUSTOM_NAME)) == Some(ORIGINAL_NAME);
    // The keys the player set before the sets are Classic's too, but where it
    // has a default of its own.
    let keys_kept = old.value(OWN_KEY) == Some("KeyO")
        && old.value("key.map") == Some("KeyN")
        && old.value("key.use") == Some("KeyF");
    old.apply(PAD_PRESET, "custom_1");
    let old_applies = chord(&old, Action::Stealth).as_deref() == Some("DPadUp")
        && old.value(MOD) == Some("LB+East")
        && old.value(MOVED) == Some("LB+West")
        && chord(&old, Action::Journal).is_none();
    let is_old = |settings: &Settings| {
        marked(settings).is_some_and(|number| {
            settings.pad_preset_name() == ui::screens::key_mapping::custom_name(number)
        })
    };
    let in_both = [false, true].map(|used| {
        let mut settings = updated("old-controls-both");
        if used {
            settings.apply(PAD_LIVE, CLASSIC);
            settings.apply(PAD_LIVE, crate::combat_modes::PAD_SET_JA);
        }
        settings.apply(ui::screens::pad_menu::USE_OLD, "");
        let ja = is_old(&settings) && settings.value(PAD_LIVE).is_none();
        settings.apply(PAD_LIVE, CLASSIC);
        ja && is_old(&settings)
    });
    // The keys are each set's own too, and the reset of one leaves the
    // other's.
    let mut keyed = Settings::defaults();
    keyed.note_pad_sets(std::slice::from_ref(&set));
    keyed.apply(PAD_LIVE, CLASSIC);
    keyed.apply("key.map", "KeyJ");
    keyed.apply("modkey.kjk.kotor.classic_rtwp.key_pause", "KeyP");
    let map_key = |settings: &Settings| settings.keys().binding(Action::Map);
    let classic_map = map_key(&keyed);
    keyed.apply(PAD_LIVE, crate::combat_modes::PAD_SET_JA);
    let ja_map = map_key(&keyed);
    keyed.apply("reset", "keys");
    let ja_reset_leaves = keyed.value("modkey.kjk.kotor.classic_rtwp.key_pause") == Some("KeyP");
    keyed.apply(PAD_LIVE, CLASSIC);
    let keys_apart = classic_map != ja_map
        && map_key(&keyed) == classic_map
        && ja_map == map_key(&Settings::defaults());
    keyed.apply("reset", "keys");
    // Use on F in Classic, by default and as it starts, read back from its
    // file too, wherever Jedi Academy's is.
    let use_key = |settings: &Settings| settings.keys().binding(Action::Use);
    let named = |key: &str| crate::settings::Binding::named(key);
    let mut moved_use = Settings::defaults();
    moved_use.note_pad_sets(std::slice::from_ref(&set));
    moved_use.apply("key.use", "KeyJ");
    moved_use.apply(PAD_LIVE, CLASSIC);
    let file: Vec<(String, String)> = (keyed.values().iter())
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect();
    let (read_back, _) = load_custom_file("classic-use", &file);
    let use_ok = use_key(&keyed) == named("KeyF")
        && use_key(&started(None)) == named("KeyF")
        && use_key(&moved_use) == named("KeyF")
        && use_key(&read_back) == named("KeyF")
        && use_key(&Settings::defaults()) == named("KeyE");
    let keys_reset = map_key(&keyed) == ja_map
        && keyed
            .value("modkey.kjk.kotor.classic_rtwp.key_pause")
            .is_none();
    let seen = [
        ("the keys are each set's own", keys_apart),
        ("a reset leaves the other set's keys", ja_reset_leaves),
        ("a reset puts the set's own keys back", keys_reset),
        ("Use on F in Classic", use_ok),
        ("Old Controls in Jedi Academy's", ja_old),
        ("Old Controls in Classic's", classic_old),
        ("an update keeps the player's keys in Classic", keys_kept),
        ("Classic's Old Controls puts them back", old_applies),
        ("Keep my old controls in both", in_both == [true; 2]),
        ("a new set starts on its own defaults", own_start),
        ("with none of the other's presets", own_presets),
        ("which that keeps", ja_presets),
        ("Classic starts with its own defaults", fresh_default),
        ("Default and the reset put them back", put_back),
        ("Jedi Academy's has none of them", ja_plain),
        ("nor is a button the player moved there", not_theirs),
        ("Classic's preset", classic_preset == lt_block),
        ("the set in use is in the file", in_file),
        ("Jedi Academy's back as they were", ja_back),
        ("Jedi Academy's named by nothing", ja_unmarked),
        ("another mod's and the kind shared", shared),
        ("Classic's back as they were", classic_back),
        ("Default puts Classic's own back", own_default),
        ("Classic's own changed is no preset", unnamed),
        ("a saved preset holds Classic's own", own_saved),
        ("Jedi Academy's Default leaves them", ja_leaves),
        ("Discard's point kept a set", undo_kept),
    ];
    let bad: Vec<&str> = (seen.iter())
        .filter(|(_, good)| !good)
        .map(|(what, _)| *what)
        .collect();
    check(
        bad.is_empty(),
        format!("{} checks, wrong: {bad:?}", seen.len()),
    )
}
