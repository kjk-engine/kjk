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
        ("layout 16 held chords", layout_16()),
        ("layout 17 kick on the bumpers", layout_17()),
        (
            "layout 17 kick from before layout 15",
            layout_17_from_before_15(),
        ),
        (
            "no layout step changes a saved controller preset",
            customs_kept_by_layouts(),
        ),
        (
            "layout 17 leaves a saved controller preset in use",
            layout_17_custom_in_use(),
        ),
        (
            "layout 18 adds the power wheel's steps",
            layout_18_wheel_steps(),
        ),
        ("layout 19 new defaults", layout_19()),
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
        ("controller edits wait for Save", pending_edits()),
        (
            "controller edits changed back wait for nothing",
            pending_edits_back(),
        ),
        ("controller saves as new, applied and kept", save_flow()),
        ("Mouse and Keyboard's Save noted and kept", keys_save_kept()),
        (
            "layout 20 keeps a removed preset as a saved one",
            removed_presets_kept(),
        ),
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
            "the list and the drawing share the bindings",
            list_and_drawing_share(),
        ),
        ("Default leaves the custom presets", default_keeps_customs()),
        ("the preset the bindings come from is kept", pad_base_kept()),
        ("custom controller presets renamed", preset_renames()),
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
/// once (`note_pad_unbound`, `ui::screens::pad_menu::UNBOUND_NOTICE`): a
/// layout 16 file on the removed Souls-like preset with its own Jump, Lock
/// on and Style (`SOULS_16`) lists Next feat attack, whose new default
/// that file already uses for another action. The same file with Next feat attack
/// unbound by the player lists nothing. A current file keeps the list it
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
    let has = |(now, saved): &(String, String), name: &str| {
        now.split(',').any(|listed| listed == name) && now == saved
    };
    check(
        has(&moved, "next_feat")
            && !theirs.0.split(',').any(|listed| listed == "next_feat")
            && kept.0 == "next_feat"
            && emptied.0.is_empty()
            && words[0]
                == "After the update, Next feat attack has no button. Bind it in the Bindings list."
            && words[1]
                == "After the update, Next feat attack and Map have no button. Bind them in the Bindings list."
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
            blaster: matches!(hand, Hand::Blaster),
            off_blaster: false,
            bare: false,
            single_blade: false,
        };
        let sent = player_command(&actions, look, uses, || in_hand);
        let has = |bits: u16, bit: u16| bits & bit != 0;
        [
            sent.buttons & sim::buttons::ALT_ATTACK != 0,
            has(sent.holds, sim::holds::AIM),
            has(sent.holds, sim::holds::FEAT),
            has(sent.holds, sim::holds::BLOCK),
        ]
    };
    let throw: &[Action] = &[Action::DuelAltAttack];
    let blocking: &[Action] = &[Action::Attack, Action::Block];
    // Each case: what is in hand, what is held, whether the pad's chord of
    // the attack under the block is held, and whether the command then
    // carries the alternate attack, the aim, the feat attack and the block.
    let cases: [(Hand, &[Action], bool, [bool; 4]); 11] = [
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
const UNTOUCHED: [&str; 5] = ["MouseRight", "MouseRight", "KeyR", "", "LB+RightTrigger2"];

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
        ["MouseLeft", "MouseLeft", "KeyR", "", "LB+RightTrigger2"],
    ),
    (
        "Kick on R",
        "5",
        &[("key.kick", "KeyR"), ("key.duel_alt_attack", "KeyG")],
        ["MouseRight", "MouseRight", "KeyG", "", "LB+RightTrigger2"],
    ),
    (
        "Use on the right mouse button",
        "5",
        &[
            ("key.use", "MouseRight"),
            ("key.alt_attack", "none"),
            ("key.block", "none"),
        ],
        ["", "", "KeyR", "", "LB+RightTrigger2"],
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
        ["MouseRight", "MouseRight", "KeyO", "", "LB+RightTrigger2"],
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
        ["MouseRight", "MouseRight", "F3", "", "LB+DPadLeft"],
    ),
    (
        "Feat attack's chord moved, Saber throw and kata without one",
        "6",
        &[
            ("pad.feat_attack", "LB+DPadLeft"),
            ("pad.duel_alt_attack", "none"),
        ],
        ["MouseRight", "MouseRight", "KeyR", "", "LB+DPadLeft"],
    ),
    (
        "both unbound, Kick on R",
        "6",
        &[
            ("key.feat_attack", "none"),
            ("key.duel_alt_attack", "none"),
            ("key.kick", "KeyR"),
        ],
        ["MouseRight", "MouseRight", "", "", "LB+RightTrigger2"],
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
        ["MouseLeft", "MouseLeft", "KeyR", "", "LB+RightTrigger2"],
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
        ["MouseLeft", "MouseLeft", "", "", "LB+DPadLeft"],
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
/// first four slots, RB held opens the wheel, LB alone blocks, and LB
/// with RB tapped is the next feat attack. The bar setup has no key; on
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
        ("bar_setup", "Action bar setup", "", "LB+Select:Hold"),
        ("right_hand", "Right hand", "BracketRight", ""),
        ("left_hand", "Left hand", "BracketLeft", ""),
        ("next_feat", "Next feat attack", "KeyT", "LB+RightTrigger"),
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
/// The controller's bindings are then layout 18's defaults, so layout 19
/// gives them today's (`new_defaults`): Security with no chord (Use's button
/// held on a lock does it), and layout 20 its own: Low ready or holster on
/// the D-pad's up held. Nothing ends on two
/// actions, and the file is saved with the layout now
/// (`KEY_LAYOUT`) and without the removed actions.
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
        ("pad.holster", "DPadUp:Hold"),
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
    ]);
    checks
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

/// Files of layout 14, each read as at layout 18 (`as_18`). In one, Saber
/// style still on its old default (LB with the D-pad's right) and Kick
/// unbound both take their defaults: no setting left for them, so Kick
/// takes LB with the D-pad's right, and Saber style the right stick's
/// click, where layout 16 put it, beside the orbit's LB with the D-pad's
/// left, whose setting goes too, the bindings being the defaults. In another, a Saber style
/// the player moved keeps its chord and Kick still takes its default. In a
/// third, a Kick the player bound keeps its chord.
fn layout_15() -> Result<String, String> {
    let file = |pairs: &[(&str, &str)]| -> BTreeMap<String, String> {
        let mut read: BTreeMap<String, String> = pairs
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect();
        relayout_steps(&mut read);
        as_18(&mut read);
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
    let defaults = pads_18(&[]);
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
            && named(Action::SaberStyle) == some("RightThumb")
            && named(Action::Orbit) == some("LB+DPadLeft")
            && defaults.chord(Action::Kick).is_some()
            && defaults.chord(Action::Kick) != defaults.chord(Action::SaberStyle),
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
    as_18(&mut old);
    let mut moved = file(&[
        ("keys.layout", "10"),
        ("key.lock_on", "KeyQ"),
        ("key.swap_shoulder", "MouseMiddle"),
        ("pad.lock_on", "none"),
        ("pad.saber_style", "LB+North"),
        ("pad.orbit", "RightThumb"),
    ]);
    relayout_steps(&mut moved);
    as_18(&mut moved);
    let mut ctrl = file(&[
        ("keys.layout", "11"),
        ("key.crouch", "ControlLeft"),
        ("key.swap_shoulder", "none"),
    ]);
    relayout_steps(&mut ctrl);
    as_18(&mut ctrl);
    let mut twelve = file(&[
        ("keys.layout", "12"),
        ("key.crouch", "KeyC"),
        ("key.swap_shoulder", "ControlLeft"),
    ]);
    relayout_steps(&mut twelve);
    as_18(&mut twelve);
    let mut caps = file(&[
        ("keys.layout", "12"),
        ("key.use", "CapsLock"),
        ("key.swap_shoulder", "ControlLeft"),
    ]);
    relayout_steps(&mut caps);
    as_18(&mut caps);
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

/// Layout 16's held chords, each file read as at layout 18 (`as_18`). Layout
/// 18's defaults: the power wheel on RB held, Lock-On on RB clicked, Saber
/// style on the right stick's click and the orbit on LB with the D-pad's
/// left; and today's defaults have no clash. Files of layout 15:
/// - All three on their old defaults (the wheel on RB, Lock-On on the right
///   stick's click, Saber style on the orbit's chord) take the new ones: no
///   setting is left for them, nor for the orbit on its default.
/// - A Lock-On the player moved to Y keeps it, and the wheel and Saber style
///   still move.
/// - With Use moved to the right stick's click, Saber style finds it taken
///   and is left unbound, and Use keeps it.
/// - A Saber style the player unbound stays unbound.
/// - A file of layout 16 that keeps the wheel on RB clicked is not moved.
fn layout_16() -> Result<String, String> {
    let file = |pairs: &[(&str, &str)]| -> BTreeMap<String, String> {
        let mut read: BTreeMap<String, String> = pairs
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect();
        relayout_steps(&mut read);
        as_18(&mut read);
        read
    };
    let olds = [
        ("pad.wheel", "RightTrigger"),
        ("pad.lock_on", "RightThumb"),
        ("pad.saber_style", "LB+DPadLeft"),
    ];
    let with = |extra: &[(&'static str, &'static str)]| {
        let mut pairs = vec![("keys.layout", "15"), ("pad.orbit", "LB+DPadLeft")];
        pairs.extend(olds);
        for (key, value) in extra {
            pairs.retain(|(other, _)| other != key);
            pairs.push((key, value));
        }
        file(&pairs)
    };
    let old = with(&[]);
    let moved = with(&[("pad.lock_on", "North")]);
    let used = with(&[("pad.use", "RightThumb")]);
    let unbound = with(&[("pad.saber_style", "none")]);
    let kept = file(&[("keys.layout", "16"), ("pad.wheel", "RightTrigger")]);
    let got = |read: &BTreeMap<String, String>, key: &str| read.get(key).cloned();
    let some = |value: &str| Some(value.to_string());
    let defaults = Settings::defaults();
    let pads = pads_18(&[]);
    let named = |action| pads.chord(action).map(crate::pad::Chord::name);
    let clashed = all_clashes(&defaults);
    check(
        named(Action::Wheel) == some("RightTrigger:Hold")
            && named(Action::LockOn) == some("RightTrigger")
            && named(Action::SaberStyle) == some("RightThumb")
            && named(Action::Orbit) == some("LB+DPadLeft")
            && clashed.is_empty()
            && ["pad.wheel", "pad.lock_on", "pad.saber_style"]
                .iter()
                .all(|key| got(&old, key).is_none())
            && got(&old, "pad.orbit").is_none()
            && got(&old, "keys.layout") == some(KEY_LAYOUT.1)
            && got(&moved, "pad.lock_on") == some("North")
            && got(&moved, "pad.wheel").is_none()
            && got(&moved, "pad.saber_style").is_none()
            && got(&used, "pad.use") == some("RightThumb")
            && got(&used, "pad.saber_style") == some(UNBOUND)
            && got(&unbound, "pad.saber_style") == some(UNBOUND)
            && got(&kept, "pad.wheel") == some("RightTrigger"),
        format!(
            "defaults wheel {:?}, lock-on {:?}, style {:?}, orbit {:?}, clashes {clashed:?}; \
             old {old:?}; moved {moved:?}; used {used:?}; unbound {unbound:?}; kept {kept:?}",
            named(Action::Wheel),
            named(Action::LockOn),
            named(Action::SaberStyle),
            named(Action::Orbit),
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
/// is on Default (layout 20, `pad::PAD`): Kick on RB clicked and the power
/// wheel on it held, Next feat on LB with RB clicked, Lock-On on the right
/// stick's click, Switch weapons on the D-pad's up and Draw or holster on
/// it held, Saber style on the D-pad's down and the next Form on it held,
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
        some("LB+RightTrigger"),
        some("RightThumb"),
        some("DPadUp"),
        some("DPadUp:Hold"),
        some("DPadDown"),
        some("DPadDown:Hold"),
        some("LB+DPadUp"),
        some("LB+DPadUp:Hold"),
        some("LB+DPadDown"),
        some("LB+DPadDown:Hold"),
        some("LB+LeftThumb"),
        some("Select"),
        some("Select:Hold"),
        some("LB+Select:Hold"),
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

/// Unbinding the chord modifier leaves its chords unbound in play and shown
/// as waiting (`none+South`), its button an ordinary one (a hold may be bound
/// to it), and a chord a swap moves kept on it. Choosing a modifier again
/// moves the waiting chords onto the new button, and that button's own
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
    settings.apply("pad.modifier", "none");
    let unbound = settings.pads().modifier();
    let modifier_row = key(&settings, ui::screens::key_mapping::PAD_MODIFIER);
    let waiting = chorded.iter().all(|(action, button)| {
        key(&settings, action) == format!("none+{button}")
            && pad_action(&format!("pad.{action}"))
                .is_some_and(|action| settings.pads().chord(action).is_none())
    });
    let preset = settings.pad_preset();
    settings.apply("pad.jump", "none+North");
    let swapped = key(&settings, "jump");
    let swapped_off = settings.pads().chord(Action::Jump);
    settings.apply("pad.crouch", "LeftTrigger:Hold");
    let held = key(&settings, "crouch");
    settings.apply("pad.modifier", "RightTrigger");
    let rebound = settings.pads().modifier();
    // A chord on RB itself (Kick's LB with RB) trades places: RB with LB.
    let moved = chorded
        .iter()
        .filter(|(action, _)| action != "jump")
        .all(|(action, button)| {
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
        unbound.is_none()
            && modifier_row == "none+LeftTrigger"
            && !chorded.is_empty()
            && waiting
            && preset.is_none()
            && swapped == "none+North"
            && swapped_off.is_none()
            && held == "LeftTrigger:Hold"
            && rebound == Some(bevy::input::gamepad::GamepadButton::RightTrigger)
            && moved
            && !on_rt.is_empty()
            && traded
            && !flag,
        format!(
            "unbound {unbound:?}, its row {modifier_row:?}, chords {chorded:?} waiting \
             {waiting}, preset {preset:?}, jump {swapped:?} ({swapped_off:?}), crouch \
             {held:?}, rebound {rebound:?}, moved {moved}, RT's {on_rt:?} traded {traded}, \
             flag {flag}"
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
            // And each "With guns" binding as it was, as the menu's Cancel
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
        // hold's after Hold.
        for row in rows {
            let Some(name) = ui::screens::pad_presets::callout_name(rows, row) else {
                continue;
            };
            if row.key.is_empty() {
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
                    // ones only while spectating (`pad::SPECTATING_ONLY`) on
                    // theirs after them where they share their slot.
                    let action = pad_action(&format!("pad.{}", row.action));
                    let in_wheel = crate::pad::WHEEL_ONLY
                        .iter()
                        .any(|one| action == Some(*one));
                    let watching =
                        (crate::pad::SPECTATING_ONLY.iter()).any(|(one, _)| action == Some(*one));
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
/// - Saving keeps every binding in use as Custom #1: the bindings then
///   match it by name, its rows are the key mapping's rows, and a second
///   save of the same bindings is kept as Custom #2.
/// - Applying a saved preset puts its bindings back, the chord modifier
///   and an unbound action among them, whatever the bindings had become.
/// - Deleting one empties its slot, and the others keep their numbers.
///   An empty slot's preset is not applied.
/// - There are four slots, and a save into a fifth changes nothing.
/// - Presets saved past the fourth by an older build are dropped from
///   the file when it is read.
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
    // The first deleted: its slot is empty, the wheel-first copies are
    // still Custom #2 and #3, and the bindings in use, which were the
    // first's, are saved nowhere.
    settings.apply(PAD_PRESET_DELETE, "default");
    let not_deleted = settings.pad_customs();
    settings.apply(PAD_PRESET_DELETE, "custom_1");
    let emptied = (
        settings.pad_customs(),
        settings.pad_custom_rows()
            == vec![
                Vec::new(),
                wheel_rows.clone(),
                wheel_rows.clone(),
                Vec::new(),
            ],
        settings.pad_preset_name(),
        settings.pads().same_bindings(&own_pads),
    );
    // An empty slot's preset is not applied.
    settings.apply(PAD_PRESET, "custom_1");
    let empty_kept = settings.pads().same_bindings(&own_pads);
    settings.apply(PAD_PRESET, "custom_2");
    let applied_second =
        settings.pad_rows() == wheel_rows && settings.pad_preset() == Some("lt_block");
    // The four slots filled, then saves with no slot.
    settings.apply(PAD_PRESET_SAVE, "custom_4");
    settings.apply(PAD_PRESET_SAVE, "custom_1");
    settings.apply(PAD_PRESET_SAVE, "custom_5");
    settings.apply(PAD_PRESET_SAVE, "");
    let full = settings.pad_customs();
    settings.apply(PAD_PRESET_DELETE, "custom_4");
    settings.apply(PAD_PRESET_DELETE, "custom_4");
    let three_left = (
        settings.pad_customs(),
        settings.pad_custom_saved(3),
        settings.pad_custom_saved(4),
    );
    // A file an older build wrote, with a preset saved past the fourth.
    let text = std::fs::read_to_string(&path).map_err(|error| error.to_string())?;
    let mut file: std::collections::BTreeMap<String, String> =
        serde_json::from_str(&text).map_err(|error| error.to_string())?;
    let sixth: Vec<(String, String)> = file
        .iter()
        .filter_map(|(name, value)| {
            let rest = name.strip_prefix("padpreset.2.")?;
            Some((format!("padpreset.6.{rest}"), value.clone()))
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
    let dropped = std::fs::read_to_string(&path).is_ok_and(|text| !text.contains("padpreset.6."));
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
            && full == ui::screens::key_mapping::PAD_CUSTOM_MAX
            && three_left == (3, true, false)
            && older
            && reloaded == (3, true)
            && dropped,
        format!(
            "fresh {fresh:?}, own {unnamed:?}, saved {saved:?}, three {three:?}, restored {restored}, kept in the file {kept}, a built-in not deleted {not_deleted}, emptied in place {emptied:?}, an empty slot not applied {empty_kept}, second applied {applied_second}, full {full}, then {three_left:?}, an older file's sixth written {older}, read back {reloaded:?}, dropped from the file {dropped}"
        ),
    )
}

/// The Layout tab's edits saved (`edit_saved`), saving over a preset, and
/// the bindings Discard goes back to:
/// - A built-in preset in use, edited and saved into Custom #1, makes it
///   that preset with the change, and the bindings in use become it.
/// - A built-in preset not in use, edited and saved, fills the slot named
///   and leaves the bindings in use as they were.
/// - A saved preset's edits saved change that preset alone, and no other
///   setting of it.
/// - Edits saved into a slot past the fourth, or of a preset that is not
///   there, change nothing.
/// - Saving with a saved preset's name replaces that preset.
/// - The bindings are unsaved once they match no preset and differ from
///   what the menu opened with. Discard puts those back, a player's own
///   among them, and a save or an applied preset is what Discard goes
///   back to from then on.
fn preset_edits() -> Result<String, String> {
    use ui::screens::key_mapping::PAD_PRESET_SAVE;
    use ui::screens::pad_unsaved::{PAD_RESTORE, PAD_SNAPSHOT};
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
        settings.pad_rows() == own_rows,
        custom_key(&settings, 2, "stealth").is_empty(),
        settings.pad_custom_rows().get(1).map(|rows| {
            rows.iter()
                .zip(&wheel_rows)
                .filter(|(now, was)| now != was)
                .count()
        }),
    );
    // The saved preset that is not in use edited in place.
    let stealth = key(&settings, "stealth");
    edit_saved(
        &mut settings,
        &format!("custom_2\ncustom_2\npad.stealth\t{stealth}"),
    );
    let in_place = (
        settings.pad_customs(),
        settings.pad_custom_rows().get(1) == Some(&wheel_rows),
        settings.pad_rows() == own_rows,
        settings.pad_unsaved(),
    );
    // Edits with nowhere to go.
    let before = settings.pad_custom_rows();
    edit_saved(&mut settings, "custom_5\ndefault\npad.jump\tNorth");
    edit_saved(&mut settings, "custom_4\ncustom_3\npad.jump\tNorth");
    edit_saved(&mut settings, "custom_3\nnobody\npad.jump\tNorth");
    edit_saved(&mut settings, "custom_3");
    let refused = settings.pad_custom_rows() == before && settings.pad_rows() == own_rows;
    // The player's own bindings, changed in the list, then dropped.
    settings.apply(PAD_SNAPSHOT, "");
    let at_open = settings.pad_unsaved();
    settings.apply("pad.jump", "North");
    let changed = (settings.pad_unsaved(), settings.pad_preset_name());
    settings.apply(PAD_RESTORE, "");
    let dropped = (
        settings.pad_unsaved(),
        settings.pad_rows() == own_rows,
        settings.pad_preset_name(),
    );
    // Bindings that matched no preset when the menu opened are what
    // Discard goes back to.
    settings.apply("pad.jump", "North");
    let lone_rows = settings.pad_rows();
    settings.apply(PAD_SNAPSHOT, "");
    let lone_open = settings.pad_unsaved();
    settings.apply("pad.crouch", "West");
    let lone_changed = settings.pad_unsaved();
    settings.apply(PAD_RESTORE, "");
    let lone = (
        lone_open,
        lone_changed,
        settings.pad_rows() == lone_rows,
        settings.pad_unsaved(),
    );
    // Saved over Custom #2: that preset is replaced, and it is what
    // Discard goes back to.
    settings.apply("pad.crouch", "West");
    let west_rows = settings.pad_rows();
    settings.apply(PAD_PRESET_SAVE, "custom_2");
    let over = (
        settings.pad_customs(),
        settings.pad_custom_rows().get(1) == Some(&west_rows),
        settings.pad_custom_rows().first() == Some(&own_rows),
        settings.pad_preset_name(),
        settings.pad_unsaved(),
    );
    settings.apply(PAD_PRESET_SAVE, "custom_7");
    let no_gap = settings.pad_customs();
    // A preset applied is what Discard goes back to.
    settings.apply(PAD_PRESET, "default");
    settings.apply("pad.jump", "North");
    settings.apply(PAD_RESTORE, "");
    let applied = settings.pad_rows() == default_rows && settings.pad_preset_name() == "default";
    let reloaded = Settings::load_from(Some(path));
    let kept =
        reloaded.pad_customs() == 2 && reloaded.pad_custom_rows() == settings.pad_custom_rows();
    let _ = std::fs::remove_dir_all(&folder);
    check(
        copied == (1, "custom_1".to_string(), true, false)
            && aside == (2, "custom_1".to_string(), true, true, Some(1))
            && in_place == (2, true, true, false)
            && refused
            && !at_open
            && changed == (true, String::new())
            && dropped == (false, true, "custom_1".to_string())
            && lone == (false, true, true, false)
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
/// - An edit of a preset whose bindings are not in use leaves the bindings
///   in use alone.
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
            && aside == (true, String::new(), names(&["custom_2"])),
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
/// use.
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
            && still.iter().any(|name| name == "custom_2"),
        format!(
            "loaded {loaded:?}, after a built-in preset {built_in:?}, after a saved one {saved:?} with Jump on {jump}, in a saved slot {in_slot:?}, after an edit {edited:?}, in use {still:?}"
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
/// - Another preset's edits saved into a slot leave the bindings in use
///   and the preset they come from as they were.
/// - Once the preset they come from is deleted, they come from Default.
fn list_and_drawing_share() -> Result<String, String> {
    use ui::screens::key_mapping::{
        PAD_PENDING_SAVE, PAD_PRESET_DELETE, PAD_PRESET_EDIT, PAD_PRESET_SAVE,
    };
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
    // Another preset's copy edited while the bindings match none.
    settings.apply("pad.report", UNBOUND);
    let in_use = settings.pad_bindings();
    settings.apply(PAD_PRESET_EDIT, "lt_block\npad.report\tSouth:Hold");
    settings.apply(PAD_PENDING_SAVE, "custom_2");
    let other = (
        settings.pad_bindings() == in_use,
        settings.pad_preset_name(),
        settings.pad_base_name(),
        slot(&settings, 2, "report"),
    );
    settings.apply(PAD_PRESET_DELETE, "custom_1");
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
            && other == (true, String::new(), text("custom_1"), text("South:Hold"))
            && orphaned == "default",
        format!(
            "after the list's change {listed:?}; after the drawing's edit {drawn:?}; after the list's second change {listed_again:?}; in use and in the slot after the drawing's second edit {both:?}, matching {matched:?}; another preset's copy edited {other:?}; after the delete they come from {orphaned:?}"
        ),
    )
}

/// The controller's Default (`reset` = `pad`) puts the bindings in use back
/// to the Default preset's, and the mods' controller bindings back to their
/// own defaults. The custom presets stay saved as they are. The bindings
/// then match Default, and Discard still puts back what the menu opened
/// with. Mouse and Keyboard's Default and the controller Settings tab's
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
    let opened = (
        bindings(&settings),
        settings.value(DASH).map(str::to_string),
    );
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
    settings.apply(PAD_RESTORE, "");
    let discarded = (
        bindings(&settings),
        settings.value(DASH).map(str::to_string),
    ) == opened;
    let after_discard = slots(&settings) == saved;
    settings.apply("reset", "pad");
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
            && discarded
            && after_discard
            && after_keys
            && after_page,
        format!(
            "{} values in two slots; after Default the bindings are the Default preset's {reset}, they match {matched:?}, the mod's button is {dash:?}, the slots are kept {after_pad}, unsaved {unsaved}; Discard puts back what was open {discarded} with the slots kept {after_discard}; kept after the keys' Default {after_keys} and the Settings tab's {after_page}",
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
///   one's too, so the Layout tab shows "<that preset> (modified)".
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

/// Renaming a saved custom controller preset (`PAD_PRESET_RENAME`):
/// - The name is kept in the file with the slot (`padpreset.N.name`) and
///   read back after a restart. Spaces at its ends are dropped, and it is
///   cut to `PRESET_NAME_LONGEST` letters.
/// - An empty name, all spaces, or the slot's own name gives the slot's
///   name back, and keeps no name in the file.
/// - Saving over the preset (the save box) and an edit on its drawing keep
///   its name. Deleting it drops the name, and a preset saved into the slot
///   again has the slot's name.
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
    // the bindings in use still match Default and Custom #2.
    let mut without = settings.values().clone();
    without.retain(|key, _| !key.ends_with(".name"));
    let same_bindings = without == bindings;
    let matched = reload().pad_preset_names();
    let pad_base = reload().pad_base_name();
    // Two presets with one name, and a name that is another slot's.
    settings.apply(PAD_PRESET_RENAME, &rename_word(2, "My duels"));
    let twins = names(&reload());
    settings.apply(PAD_PRESET_RENAME, &rename_word(2, "Custom #1"));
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
    settings.apply(PAD_PRESET_RENAME, &rename_word(2, "Custom #2"));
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
    values.insert("padpreset.1.name".into(), format!("  {}  ", "Q".repeat(30)));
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
        renamed.0 == [text("My duels"), text("Default"), text(""), text("")]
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
            && saved_again.is_empty()
            && refused
            && hand[0] == q
            && hand[3].is_empty()
            && hand_kept == (Some(q.clone()), true)
            && stale == (String::new(), true),
        format!(
            "renamed {renamed:?}, bindings kept {same_bindings}, matched {matched:?} from {pad_base:?}; twins {twins:?}; applied by number {by_number:?}, dash {dash:?}; long {long:?}; blank {blank:?}; own name dropped {own}; saved over {overwritten:?}, edited {edited:?}, deleted {deleted:?}, saved again {saved_again:?}; refused {refused}; by hand {hand:?} kept as {hand_kept:?}, stale {stale:?}"
        ),
    )
}

/// Layout 17 moved Kick to LB with RB clicked (`kick_on_bumpers`), each file
/// read as at layout 18 (`as_18`). Kick's default at layout 18 is LB with
/// RB, LB with the D-pad's right is free, and today's defaults have no
/// clash. Files of layout 16:
/// - Kick on its old default (left out, or written out as LB with the
///   D-pad's right) takes the new one: no setting is left for it.
/// - A Kick the player moved (to Y) or unbound stays.
/// - With another action on LB with RB (Solo), or a mod's binding there,
///   Kick keeps its old chord, written out, and the other keeps LB with RB.
/// - With the power wheel on RB clicked (Wheel-first), or the bindings from
///   Wheel-first (alt) (`pad_base`), Kick keeps its old chord, written out.
/// - Run again on its own result, nothing changes (a file of layout 17).
/// - A file of layout 17 read by the code before it (layout 16 then) gives
///   Kick its default there, LB with the D-pad's right, since no setting
///   names it: the steps of layouts before 17 leave a file of 17 alone.
fn layout_17() -> Result<String, String> {
    let file = |pairs: &[(&str, &str)]| -> BTreeMap<String, String> {
        let mut read: BTreeMap<String, String> = std::iter::once(("keys.layout", "16"))
            .chain(pairs.iter().copied())
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect();
        relayout_steps(&mut read);
        as_18(&mut read);
        read
    };
    let got = |read: &BTreeMap<String, String>, key: &str| read.get(key).cloned();
    let some = |value: &str| Some(value.to_string());
    let left_out = file(&[]);
    let written = file(&[("pad.kick", "LB+DPadRight")]);
    let moved = file(&[("pad.kick", "North")]);
    let unbound = file(&[("pad.kick", UNBOUND)]);
    let taken = file(&[("pad.solo", "LB+RightTrigger")]);
    let modded = file(&[("modpad.some_mod.input", "LB+RightTrigger")]);
    let wheel_first = file(&[("pad.wheel", "RightTrigger"), ("pad.lock_on", "RightThumb")]);
    let based = file(&[("pad_base", "wheel_first_alt")]);
    let wheel_on_y = file(&[("pad.wheel", "North")]);
    let mut again = written.clone();
    let changed_again = relayout_steps(&mut again).0;
    let defaults = Settings::defaults();
    let pads = pads_18(&[]);
    let kick = pads.chord(Action::Kick).map(crate::pad::Chord::name);
    let right_free = !pads
        .bindings
        .values()
        .any(|chord| chord.name() == "LB+DPadRight");
    let clashed = all_clashes(&defaults);
    check(
        kick == some("LB+RightTrigger")
            && right_free
            && clashed.is_empty()
            && got(&left_out, "pad.kick").is_none()
            && got(&left_out, "keys.layout") == some(KEY_LAYOUT.1)
            && got(&written, "pad.kick").is_none()
            && got(&moved, "pad.kick") == some("North")
            && got(&unbound, "pad.kick") == some(UNBOUND)
            && got(&taken, "pad.kick") == some("LB+DPadRight")
            && got(&taken, "pad.solo") == some("LB+RightTrigger")
            && got(&modded, "pad.kick") == some("LB+DPadRight")
            && got(&wheel_first, "pad.kick") == some("LB+DPadRight")
            && got(&based, "pad.kick") == some("LB+DPadRight")
            && got(&wheel_on_y, "pad.kick").is_none()
            && !changed_again
            && again == written,
        format!(
            "default kick {kick:?}, LB + D-pad right free {right_free}, clashes {clashed:?}; \
             left out {:?}, written {:?}, moved {:?}, unbound {:?}, taken {:?}, modded {:?}, \
             wheel-first {:?}, based {:?}, wheel on Y clicked {:?}; again changed \
             {changed_again}",
            got(&left_out, "pad.kick"),
            got(&written, "pad.kick"),
            got(&moved, "pad.kick"),
            got(&unbound, "pad.kick"),
            got(&taken, "pad.kick"),
            got(&modded, "pad.kick"),
            got(&wheel_first, "pad.kick"),
            got(&based, "pad.kick"),
            got(&wheel_on_y, "pad.kick"),
        ),
    )
}

/// A file from before layout 15 had no Kick, and layout 15's step gives it
/// today's default (LB with RB clicked) where nothing of the file is on
/// it. Where something is (Solo, put there by the player), Kick takes the
/// chord layout 15 gave it, LB with the D-pad's right, as before layout
/// 17, and is left unbound only where that one is taken too. A file of
/// layout 15 or 16 with Kick unbound keeps it so.
fn layout_17_from_before_15() -> Result<String, String> {
    let file = |layout: &str, pairs: &[(&str, &str)]| -> BTreeMap<String, String> {
        let mut read: BTreeMap<String, String> = std::iter::once(("keys.layout", layout))
            .chain(pairs.iter().copied())
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect();
        relayout_steps(&mut read);
        read
    };
    let kick = |read: &BTreeMap<String, String>| read.get("pad.kick").cloned();
    let some = |value: &str| Some(value.to_string());
    let free = file("14", &[]);
    let taken = file("14", &[("pad.solo", "LB+RightTrigger")]);
    let both = file(
        "14",
        &[
            ("pad.solo", "LB+RightTrigger"),
            ("pad.bar_5", "LB+DPadRight"),
        ],
    );
    let unbound_16 = file("16", &[("pad.kick", UNBOUND)]);
    let unbound_15 = file("15", &[("pad.kick", UNBOUND)]);
    check(
        kick(&free).is_none()
            && kick(&taken) == some("LB+DPadRight")
            && kick(&both) == some(UNBOUND)
            && kick(&unbound_16) == some(UNBOUND)
            && kick(&unbound_15) == some(UNBOUND),
        format!(
            "layout 14: free {:?}, LB + RB taken {:?}, both taken {:?}; unbound in layout 16 \
             {:?}, in 15 {:?}",
            kick(&free),
            kick(&taken),
            kick(&both),
            kick(&unbound_16),
            kick(&unbound_15),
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

/// A file of layout 16 whose bindings in use are a saved custom preset
/// (the controller's menu named them "Custom #1") keeps them, Kick on LB
/// with the D-pad's right with the rest: they are still that preset, not
/// "Custom #1 (modified)". So it is where they leave Kick out, on its
/// default then, while the preset names it. Where they differ from every
/// saved preset, Kick moves to LB with RB as before, and so it does where
/// they are a built-in preset (Default as of layout 16) that a saved one
/// holds too: the menu named them Default, and they stay Default. The
/// saved preset keeps Kick on LB with the D-pad's right in every case.
/// Layout 18 added Previous power and Next power, which step the open
/// power wheel, and the wheel's own Previous and Next interaction
/// (`ADDED_18`). A file of layout 17 and one of layout 4 load with the
/// powers on the D-pad's up and down (as the defaults have them now),
/// which they share with other actions there, and the wheel's swaps on its left and right,
/// which they share with the interaction swaps, still match Default, and
/// are saved as layout 18 without writing any of them. A saved custom
/// preset of layout 17 names none, here with Draw or holster on LB with the D-pad's right: it is kept as
/// saved, its rows have them on their defaults, and the same bindings in
/// use still match it, not shown as modified.
fn layout_18_wheel_steps() -> Result<String, String> {
    // The settings names of the wheel's four actions, as `ADDED_18` has
    // them.
    const WHEEL_NAMES: [&str; 4] = [
        "previous_power",
        "next_power",
        "wheel_previous_interaction",
        "wheel_next_interaction",
    ];
    use ui::screens::key_mapping::custom_name;
    // The wheel's four actions' chords in use, the preset the bindings
    // match, whether the file was saved with layout 18, and whether it was
    // saved with any of their chords written.
    let read = |settings: &Settings, saved: &BTreeMap<String, String>| {
        let pads = settings.pads();
        let chord = |action| pads.chord(action).map(crate::pad::Chord::name);
        (
            [
                Action::PreviousPower,
                Action::NextPower,
                Action::WheelPreviousInteraction,
                Action::WheelNextInteraction,
            ]
            .map(chord),
            settings.pad_preset_name(),
            saved.get("keys.layout").map(String::as_str) == Some(KEY_LAYOUT.1),
            WHEEL_NAMES
                .iter()
                .any(|name| saved.contains_key(&format!("pad.{name}"))),
        )
    };
    let (fresh, fresh_saved) = loaded("wheel-steps-17", &[("keys.layout", "17")]);
    let fresh = read(&fresh, &fresh_saved);
    // Layout 4's step gives every action its default unless that is taken:
    // the D-pad's buttons alone are Next feat's, Draw or holster's and the
    // interaction swaps', and the wheel's actions share them.
    let (old, old_saved) = loaded("wheel-steps-4", &[("keys.layout", "4")]);
    let old = read(&old, &old_saved);
    // A saved preset of layout 17, which names neither power, in use.
    let mut chosen = Settings::defaults();
    chosen.values.insert("pad.jump".into(), "North".into());
    chosen
        .values
        .insert("pad.holster".into(), "LB+DPadRight".into());
    let mut slot = chosen.pad_bindings();
    for name in WHEEL_NAMES {
        slot.remove(&format!("pad.{name}"));
    }
    let file = custom_file("17", &slot, &slot, &[(PAD_BASE, "custom_1")]);
    let (custom, custom_saved) = load_custom_file("wheel-steps-custom", &file);
    let wanted = customs_of(file.iter().map(|(name, value)| (name, value)));
    let kept = customs_of(custom.values()) == wanted && customs_of(&custom_saved) == wanted;
    let in_slot: Vec<String> = custom
        .pad_custom_rows()
        .first()
        .map(|rows| {
            rows.iter()
                .filter(|row| WHEEL_NAMES.contains(&row.action.as_str()))
                .map(|row| format!("{} {}", row.action, row.key))
                .collect()
        })
        .unwrap_or_else(Vec::new);
    let custom = read(&custom, &custom_saved);
    let some = |value: &str| Some(value.to_string());
    let on_defaults = ["DPadUp", "DPadDown", "DPadLeft", "DPadRight"].map(some);
    check(
        fresh == (on_defaults.clone(), "default".to_string(), true, false)
            && old == (on_defaults.clone(), "default".to_string(), true, false)
            && custom == (on_defaults, custom_name(1), true, false)
            && kept
            && in_slot
                == [
                    "previous_power DPadUp",
                    "next_power DPadDown",
                    "wheel_previous_interaction DPadLeft",
                    "wheel_next_interaction DPadRight",
                ],
        format!(
            "([previous, next power, the wheel's previous, next interaction], matched, saved as layout 18, written): a file of layout 17 \
             {fresh:?}, of layout 4 {old:?}, on a saved preset of layout 17 {custom:?}, that \
             preset kept {kept}, its rows {in_slot:?}"
        ),
    )
}

fn layout_17_custom_in_use() -> Result<String, String> {
    use ui::screens::key_mapping::custom_name;
    // Layout 16's defaults: layout 18's (`layout_18`), Kick on LB with the
    // D-pad's right.
    let mut chosen = Settings::defaults();
    chosen.values.extend(layout_18());
    chosen
        .values
        .insert("pad.kick".into(), "LB+DPadRight".into());
    let old_default = chosen.pad_bindings();
    chosen.values.insert("pad.jump".into(), "North".into());
    let slot = chosen.pad_bindings();
    let only = |pairs: &[(&str, &str)]| -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .collect()
    };
    let base = [(PAD_BASE, "custom_1")];
    // What a load makes of each: Kick's chord in use, the preset the
    // bindings match, and whether the saved preset came through as saved.
    let run = |name: &str, slot: &BTreeMap<String, String>, in_use: &BTreeMap<String, String>| {
        let file = custom_file("16", slot, in_use, &base);
        let (settings, saved) = load_custom_file(name, &file);
        let kick = settings
            .pads()
            .chord(Action::Kick)
            .map(crate::pad::Chord::name);
        let wanted = customs_of(file.iter().map(|(name, value)| (name, value)));
        let kept = customs_of(settings.values()) == wanted && customs_of(&saved) == wanted;
        (kick, settings.pad_preset_name(), kept)
    };
    let in_use_whole = run("custom-whole", &slot, &slot);
    let in_use_short = run("custom-short", &slot, &only(&[("pad.jump", "North")]));
    let mut other = slot.clone();
    other.insert("pad.jump".into(), "West".into());
    let differs = run("custom-differs", &slot, &other);
    let on_default = run("custom-default", &old_default, &only(&[]));
    let some = |value: &str| Some(value.to_string());
    let custom = custom_name(1);
    check(
        in_use_whole == (some("LB+DPadRight"), custom.clone(), true)
            && in_use_short == (some("LB+DPadRight"), custom.clone(), true)
            && differs == (some("LB+RightTrigger"), String::new(), true)
            // The bindings in use were layout 16's defaults, so they take
            // today's (`new_defaults`), Kick on RB clicked.
            && on_default == (some("RightTrigger"), "default".to_string(), true),
        format!(
            "(kick, matched, preset kept): in use the saved preset {in_use_whole:?}, the same \
             with Kick left out {in_use_short:?}, Jump changed {differs:?}, Default as of \
             layout 16 {on_default:?}"
        ),
    )
}

/// `read`, brought to layout 20, as it was at layout 18: each binding layout
/// 19 or 20 moved (`layout_18`) that the file keeps on its old default,
/// written out by `new_defaults` or `new_defaults_20`, is dropped again, so that a binding left out is
/// on layout 18's default, as the probes of the older layouts read them.
fn as_18(read: &mut BTreeMap<String, String>) {
    for (setting, old) in layout_18() {
        if read.get(&setting).is_some_and(|chord| *chord == old) {
            read.remove(&setting);
        }
    }
}

/// Layout 18's controller bindings with `changes` over them, as the pad
/// reads them: the defaults with the bindings layouts 19 and 20 moved on
/// their old ones (`layout_18`).
fn pads_18(changes: &[(&str, &str)]) -> crate::pad::PadMap {
    let mut settings = Settings::defaults();
    settings.values.extend(layout_18());
    for (name, value) in changes {
        settings.values.insert((*name).into(), (*value).into());
    }
    settings.pads()
}

/// Layout 19 made new controller defaults (`new_defaults`). A file whose
/// bindings in use are the old defaults exactly takes the new ones and
/// writes none of the moved chords: one of layout 18 with no binding, one
/// with the old defaults written out, one whose pad_base is a removed
/// preset but whose bindings are the old defaults, the old defaults saved
/// in a slot too (the slot kept as it was), and an empty file of every
/// older layout (1 to 17, so main's layout 15 too). A file with any other
/// bindings keeps every one of them as it was, each moved chord written
/// out: Jump changed on layout 18 or layout 16, the chord
/// modifier moved, the removed presets Brawler, Brawler (alt), Wheel-first
/// and Souls-like with their pad_base, which is forgotten (the page shown
/// is Default's, modified). Bindings in use that are a saved slot stay
/// that slot.
fn layout_19() -> Result<String, String> {
    use ui::screens::key_mapping::custom_name;
    let defaults = crate::pad::PadMap::defaults().clone();
    let pairs = |file: &[(&str, &str)]| -> Vec<(String, String)> {
        file.iter()
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .collect()
    };
    // What a load makes of `file`: whether the bindings in use are
    // `wanted`, the preset they match, the preset the page shows, the
    // pad_base saved, the moved chords saved, and the saved slots kept.
    let run = |name: &str, file: &[(String, String)], wanted: &crate::pad::PadMap| {
        let (settings, saved) = load_custom_file(name, file);
        let written: Vec<String> = MOVED_19
            .iter()
            .filter_map(|(moved, _)| saved.get(&format!("pad.{moved}")).cloned())
            .collect();
        let slots = customs_of(file.iter().map(|(name, value)| (name, value)));
        let kept = customs_of(settings.values()) == slots && customs_of(&saved) == slots;
        (
            settings.pads().same_bindings(wanted),
            settings.pad_preset_name(),
            settings.pad_base_name(),
            saved.get(PAD_BASE).cloned(),
            written.len(),
            kept,
        )
    };
    let moved = |name: &str, file: &[(&str, &str)]| {
        let mut file = pairs(file);
        file.push(("keys.layout".into(), "18".into()));
        run(name, &file, &defaults)
    };
    let kept = |name: &str, layout: &str, file: &[(&str, &str)], wanted: &[(&str, &str)]| {
        let mut file = pairs(file);
        file.push(("keys.layout".into(), layout.into()));
        run(name, &file, &pads_18(wanted))
    };
    let to_new = (
        true,
        "default".to_string(),
        "default".to_string(),
        None,
        0,
        true,
    );
    let as_was = |base: Option<&str>| {
        (
            true,
            String::new(),
            "default".to_string(),
            base.map(str::to_string),
            MOVED_19.len(),
            true,
        )
    };
    let mut wrong = Vec::new();
    let mut seen = Vec::new();
    let mut look = |what: String,
                    got: (bool, String, String, Option<String>, usize, bool),
                    want: &(bool, String, String, Option<String>, usize, bool)| {
        if got != *want {
            wrong.push(format!("{what}: {got:?}, wanted {want:?}"));
        }
        seen.push(what);
    };
    look(
        "layout 18, nothing bound".into(),
        moved("l19-none", &[]),
        &to_new,
    );
    let old_written: Vec<(String, String)> = MOVED_19
        .iter()
        .map(|(name, old)| (format!("pad.{name}"), old.to_string()))
        .collect();
    let old_pairs: Vec<(&str, &str)> = old_written
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    look(
        "layout 18, old defaults written".into(),
        moved("l19-written", &old_pairs),
        &to_new,
    );
    look(
        "layout 18, old defaults with Brawler's pad_base".into(),
        moved("l19-base", &[(PAD_BASE, "brawler")]),
        &to_new,
    );
    for layout in 1..=17 {
        let file = pairs(&[("keys.layout", &layout.to_string())]);
        look(
            format!("empty file of layout {layout}"),
            run(&format!("l19-empty-{layout}"), &file, &defaults),
            &to_new,
        );
    }
    // The old defaults in use and saved in slot 1 as well.
    let mut old = Settings::defaults();
    old.values.extend(layout_18());
    let slot = old.pad_bindings();
    let file = custom_file("18", &slot, &BTreeMap::new(), &[(PAD_BASE, "default")]);
    let (on_slot, slot_name) = {
        let got = run("l19-slot-old", &file, &defaults);
        (got.0 && got.5, got.1)
    };
    look(
        format!("layout 18, old defaults in use and in a slot ({slot_name})"),
        (on_slot, slot_name.clone(), "default".into(), None, 0, true),
        &(true, "default".into(), "default".into(), None, 0, true),
    );
    // Bindings in use that are a saved slot (old defaults and Jump on Y).
    old.values.insert("pad.jump".into(), "North".into());
    let slot = old.pad_bindings();
    let file = custom_file("18", &slot, &slot, &[(PAD_BASE, "custom_1")]);
    let got = run("l19-slot-mine", &file, &pads_18(&[("pad.jump", "North")]));
    look(
        "layout 18, a saved slot in use".into(),
        (got.0, got.1, got.2, got.3, usize::from(got.4 > 0), got.5),
        &(
            true,
            custom_name(1),
            custom_name(1),
            Some("custom_1".into()),
            1,
            true,
        ),
    );
    let jump = [("pad.jump", "North")];
    look(
        "layout 18, Jump on Y".into(),
        kept("l19-jump", "18", &jump, &jump),
        &as_was(None),
    );
    look(
        "layout 16, Jump on Y".into(),
        kept("l19-jump16", "16", &jump, &jump),
        &as_was(None),
    );
    // Main's file takes Default, its Jump kept in Old Controls
    // (`save_original`, probe "an update keeps the old controls").
    look(
        "layout 15 (main), Jump on Y".into(),
        run(
            "l19-jump15",
            &pairs(&[("pad.jump", "North"), ("keys.layout", "15")]),
            &defaults,
        ),
        &to_new,
    );
    // The modifier alone moved, its chords left on LB, as a hand edit
    // leaves them: the modifier goes back to LB (`Settings::stray_modifier`),
    // and the moved chords are kept as they were.
    let modifier = [("pad.modifier", "LeftTrigger2")];
    look(
        "layout 18, the chord modifier on LT".into(),
        kept("l19-modifier", "18", &modifier, &[]),
        &as_was(None),
    );
    let brawler = [
        ("pad.kick", "RightTrigger"),
        ("pad.lock_on", "RightThumb"),
        ("pad.saber_style", "LB+DPadLeft"),
        ("pad.orbit", "LB+DPadLeft:Hold"),
    ];
    let mut file = brawler.to_vec();
    file.push((PAD_BASE, "brawler"));
    look(
        "Brawler".into(),
        kept("l19-brawler", "18", &file, &brawler),
        &as_was(None),
    );
    let brawler_alt = [
        ("pad.kick", "RightTrigger"),
        ("pad.lock_on", "LB+RightTrigger"),
    ];
    let mut file = brawler_alt.to_vec();
    file.push((PAD_BASE, "brawler_alt"));
    look(
        "Brawler (alt)".into(),
        kept("l19-brawler-alt", "18", &file, &brawler_alt),
        &as_was(None),
    );
    let wheel_first = [
        ("pad.lock_on", "RightThumb"),
        ("pad.wheel", "RightTrigger"),
        ("pad.saber_style", "LB+DPadLeft"),
        ("pad.orbit", "LB+DPadLeft:Hold"),
        ("pad.kick", "LB+DPadRight"),
    ];
    let mut file = wheel_first.to_vec();
    file.push((PAD_BASE, "wheel_first"));
    look(
        "Wheel-first".into(),
        kept("l19-wheel-first", "18", &file, &wheel_first),
        &as_was(None),
    );
    let souls = [
        ("pad.lock_on", "RightThumb"),
        ("pad.saber_style", "RightTrigger"),
    ];
    let mut file = souls.to_vec();
    file.push((PAD_BASE, "souls_like"));
    look(
        "Souls-like".into(),
        kept("l19-souls", "18", &file, &souls),
        &as_was(None),
    );
    check(
        wrong.is_empty(),
        if wrong.is_empty() {
            format!(
                "(in use as wanted, matched, page, pad_base, moved written, slots kept): {} files: {}",
                seen.len(),
                seen.join("; ")
            )
        } else {
            wrong.join("; ")
        },
    )
}

/// An edit on the Layout tab, saved: `value` is the slot saved into, the
/// preset the page showed (none: that slot), then the changes, a line each
/// (`key\tvalue`). The edit waits (`PAD_PRESET_EDIT`) until Save saves it
/// into the slot (`PAD_PENDING_SAVE`).
fn edit_saved(settings: &mut Settings, value: &str) {
    use ui::screens::key_mapping::{PAD_PENDING_DISCARD, PAD_PENDING_SAVE, PAD_PRESET_EDIT};
    let mut lines = value.split('\n');
    let into = lines.next().unwrap_or("");
    let from = lines.next().filter(|from| !from.is_empty()).unwrap_or(into);
    let changes: Vec<&str> = lines.collect();
    settings.apply(
        PAD_PRESET_EDIT,
        &[from]
            .into_iter()
            .chain(changes)
            .collect::<Vec<_>>()
            .join("\n"),
    );
    settings.apply(PAD_PENDING_SAVE, into);
    // What could not be saved is dropped, as the page drops it on leaving.
    settings.apply(PAD_PENDING_DISCARD, "");
}

/// The Layout tab's edits wait for Save (`PAD_PRESET_EDIT`,
/// `PAD_PENDING_SAVE`, `PAD_PENDING_DISCARD`):
/// - An edit changes neither the bindings in use nor the preset it is
///   for, saved in the file or not; it is the page's alone
///   (`Settings::pad_pending`). A second edit adds to the first.
/// - Saved into a custom preset in use, the edits are the bindings in use
///   and nothing is unsaved. Saved into one not in use, the bindings stay
///   as they were and that preset is one saved but not applied
///   (`Settings::pad_unapplied`), until it is applied.
/// - A built-in preset's edits saved into a slot fill it, and are in use
///   where the built-in preset was.
/// - Discard drops the edits, and so does the menu opening again.
fn pending_edits() -> Result<String, String> {
    use ui::screens::key_mapping::{
        PAD_PENDING_DISCARD, PAD_PENDING_SAVE, PAD_PRESET_EDIT, PAD_PRESET_SAVE,
    };
    use ui::screens::pad_unsaved::PAD_SNAPSHOT;
    let folder = std::env::temp_dir().join(format!("kjk-pad-pending-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
    let path = folder.join("settings.json");
    let mut settings = Settings::load_from(Some(path.clone()));
    let key = |rows: &[KeyRow], action: &str| {
        (rows.iter().find(|row| row.action == action))
            .map_or_else(String::new, |row| row.key.clone())
    };
    settings.apply(PAD_SNAPSHOT, "");
    settings.apply(PAD_PRESET_SAVE, "custom_1");
    let live = settings.pad_rows();
    let stored = settings.pad_custom_rows();
    // Custom #1, in use, edited twice.
    settings.apply(PAD_PRESET_EDIT, &format!("custom_1\npad.jump\t{UNBOUND}"));
    settings.apply(PAD_PRESET_EDIT, "custom_1\npad.crouch\tNorth");
    let waiting = (
        settings.pad_rows() == live,
        settings.pad_custom_rows() == stored,
        Settings::load_from(Some(path.clone())).pad_custom_rows() == stored,
        settings
            .pad_pending()
            .map(|(preset, rows)| (preset, key(&rows, "jump"), key(&rows, "crouch"))),
    );
    settings.apply(PAD_PENDING_SAVE, "custom_1");
    let in_use = (
        key(&settings.pad_rows(), "jump"),
        key(&settings.pad_rows(), "crouch"),
        settings.pad_preset_names(),
        settings.pad_unsaved(),
        settings.pad_pending().is_none(),
        settings.pad_unapplied(),
    );
    // Default's edits saved into Custom #2, not in use.
    let live = settings.pad_rows();
    settings.apply(PAD_PRESET_EDIT, "default\npad.kick\tNorth");
    settings.apply(PAD_PENDING_SAVE, "custom_2");
    let aside = (
        settings.pad_rows() == live,
        settings
            .pad_custom_rows()
            .get(1)
            .map(|rows| key(rows, "kick")),
        settings.pad_unapplied(),
    );
    settings.apply(PAD_PRESET, "custom_2");
    let applied = (settings.pad_preset_name(), settings.pad_unapplied());
    // Dropped: by Discard, and by the menu opening again.
    let live = settings.pad_rows();
    settings.apply(PAD_PRESET_EDIT, "custom_2\npad.kick\tSouth");
    settings.apply(PAD_PENDING_DISCARD, "");
    let discarded = settings.pad_pending().is_none() && settings.pad_rows() == live;
    settings.apply(PAD_PRESET_EDIT, "custom_2\npad.kick\tSouth");
    settings.apply(PAD_SNAPSHOT, "");
    let reopened = settings.pad_pending().is_none() && settings.pad_rows() == live;
    // A built-in preset in use: its edits saved into a slot are in use.
    settings.apply(PAD_PRESET, "default");
    settings.apply(PAD_PRESET_EDIT, "default\npad.map\tNorth");
    settings.apply(PAD_PENDING_SAVE, "custom_3");
    let built = (
        key(&settings.pad_rows(), "map"),
        settings.pad_preset_name(),
        settings.pad_unapplied(),
    );
    let _ = std::fs::remove_dir_all(&folder);
    let strings = |names: &[&str]| {
        names
            .iter()
            .map(|name| name.to_string())
            .collect::<Vec<_>>()
    };
    check(
        waiting
            == (
                true,
                true,
                true,
                Some(("custom_1".to_string(), String::new(), "North".to_string())),
            )
            && in_use
                == (
                    String::new(),
                    "North".to_string(),
                    strings(&["custom_1"]),
                    false,
                    true,
                    Vec::new(),
                )
            && aside == (true, Some("North".to_string()), strings(&["custom_2"]))
            && applied == ("custom_2".to_string(), Vec::new())
            && discarded
            && reopened
            && built == ("North".to_string(), "custom_3".to_string(), Vec::new()),
        format!(
            "edited {waiting:?}, saved in use {in_use:?}, saved aside {aside:?}, then applied {applied:?}, discarded {discarded}, reopened {reopened}, a built-in one's {built:?}"
        ),
    )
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

/// An edit of a preset changed back to what the preset holds leaves no
/// edits waiting: Jump unbound and bound again on Default, and Default's
/// own bindings set over Default (the Bindings tab's Default on the
/// preset in use), leave the page "Default" with nothing to save or ask.
fn pending_edits_back() -> Result<String, String> {
    use ui::screens::key_mapping::PAD_PRESET_EDIT;
    use ui::screens::pad_unsaved::PAD_SNAPSHOT;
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
    settings.apply(PAD_PRESET_EDIT, &format!("default\npad.jump\t{UNBOUND}"));
    let edited = settings.pad_pending().is_some();
    settings.apply(PAD_PRESET_EDIT, &format!("default\npad.jump\t{jump}"));
    let back = settings.pad_pending().map(|(preset, _)| preset);
    let defaults: Vec<String> = settings
        .pad_rows()
        .into_iter()
        .filter(|row| !row.action.is_empty() && !row.action.starts_with("modpad."))
        .map(|row| {
            // Every button it is on, as the menu sends them.
            let keys = ui::screens::key_mapping::row_keys(&row);
            let value = if keys.is_empty() {
                "none".to_string()
            } else if row.action == ui::screens::key_mapping::PAD_MODIFIER {
                row.key.clone()
            } else {
                ui::screens::key_mapping::keys_value(&keys)
            };
            format!("pad.{}\t{value}", row.action)
        })
        .collect();
    settings.apply(
        PAD_PRESET_EDIT,
        &format!("default\n{}", defaults.join("\n")),
    );
    let reset = settings.pad_pending().map(|(preset, _)| preset);
    let _ = std::fs::remove_dir_all(&folder);
    check(
        edited && back.is_none() && reset.is_none() && !jump.is_empty(),
        format!("edited {edited}, Jump ({jump}) back {back:?}, Default's over Default {reset:?}"),
    )
}

/// The controller menu's saves (`ui::screens::pad_presets::Saving`), as
/// their intents set them:
/// - A built-in preset's edits saved as new go to the first empty slot,
///   which is applied and shown on both tabs, and are noted as saved as.
/// - A custom preset's edits saved as new go to the next empty slot; the
///   preset edited keeps its bindings and its name.
/// - Save into the custom preset edited; a save over a slot that held a
///   preset (the save box) is applied too.
/// - A slot deleted is the first empty one again.
/// - The settings file read again has the presets and the bindings saved.
fn save_flow() -> Result<String, String> {
    use ui::screens::key_mapping::{PAD_PENDING_SAVE, PAD_PRESET_DELETE, PAD_PRESET_EDIT};
    use ui::screens::pad_unsaved::PAD_SNAPSHOT;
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
    let save_new = |settings: &mut Settings, slot: &str| {
        settings.apply(PAD_PENDING_SAVE, slot);
        settings.apply(PAD_PRESET, slot);
    };
    // Default's edit saved as new: Custom #1, applied.
    settings.apply(PAD_PRESET_EDIT, &format!("default\npad.jump\t{UNBOUND}"));
    save_new(&mut settings, "custom_1");
    let first = (
        settings.pad_preset_name(),
        jump(&settings),
        how(&settings),
        settings.pad_saved().1,
        settings.pad_pending().is_none(),
    );
    // Custom #1 renamed, edited, and saved as new: Custom #2.
    settings.apply(PAD_PRESET_RENAME, "custom_1\nDuel");
    let renamed = settings.pad_custom_names();
    settings.apply(PAD_PRESET_EDIT, "custom_1\npad.jump\tNorth");
    save_new(&mut settings, "custom_2");
    let second = (
        settings.pad_preset_name(),
        custom_jump(&settings, 1),
        custom_jump(&settings, 2),
        how(&settings),
        settings.pad_custom_names() == renamed,
    );
    // Custom #2 edited and saved into itself.
    settings.apply(PAD_PRESET_EDIT, "custom_2\npad.jump\tWest");
    settings.apply(PAD_PENDING_SAVE, "custom_2");
    let into = (custom_jump(&settings, 2), how(&settings));
    // Default edited and saved over Custom #1 from the save box.
    settings.apply(PAD_PRESET_EDIT, "default\npad.jump\tEast");
    save_new(&mut settings, "custom_1");
    let over = (settings.pad_preset_name(), how(&settings));
    // Custom #1 deleted: its slot is empty again.
    settings.apply(PAD_PRESET_DELETE, "custom_1");
    let gap = (settings.pad_custom_saved(1), settings.pad_custom_saved(2));
    // Read again from the file.
    let again = Settings::load_from(Some(file));
    let kept = (
        again.pad_preset_name(),
        custom_jump(&again, 2),
        again.pad_custom_saved(1),
    );
    let _ = std::fs::remove_dir_all(&folder);
    let as_slot = |slot: &str| slot.to_string();
    check(
        first.0 == "custom_1"
            && first.1.is_empty()
            && first.2 == Some((PadSaved::As, as_slot("custom_1")))
            && first.3 == "custom_1"
            && first.4
            && second.0 == "custom_2"
            && second.1.as_deref() == Some("")
            && second.2.as_deref() == Some("North")
            && second.3 == Some((PadSaved::New, as_slot("custom_2")))
            && second.4
            && into.0.as_deref() == Some("West")
            && into.1 == Some((PadSaved::To, as_slot("custom_2")))
            && over
                == (
                    "custom_1".to_string(),
                    Some((PadSaved::Over, as_slot("custom_1"))),
                )
            && gap == (false, true)
            && kept.1.as_deref() == Some("West")
            && !kept.2,
        format!(
            "as new {first:?}; renamed {renamed:?}, as new from it {second:?}; into {into:?}; over {over:?}; deleted #1 {gap:?}; read again {kept:?}"
        ),
    )
}

/// Mouse and Keyboard's Save (`KEYS_SAVED`): its edits, in the settings
/// already, are noted saved (`PadSaved::Keys`, a count on, for its note
/// and the pad's pulse) and kept in the file, so the settings read again
/// have them. Each Save counts again.
fn keys_save_kept() -> Result<String, String> {
    use ui::screens::key_mapping::KEYS_SAVED;
    use ui::vm::PadSaved;
    let folder = std::env::temp_dir().join(format!("kjk-keys-save-{}", std::process::id()));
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
    settings.apply(KEYS_SAVED, "");
    let first = settings.pad_saved().0;
    settings.apply(KEYS_SAVED, "");
    let second = settings.pad_saved().0;
    let again = Settings::load_from(Some(file));
    let kept = (
        jump(&again),
        again.value("mouse.sensitivity").map(str::to_string),
    );
    let _ = std::fs::remove_dir_all(&folder);
    check(
        first == Some((1, PadSaved::Keys, String::new()))
            && second == Some((2, PadSaved::Keys, String::new()))
            && kept == (Some("KeyJ".to_string()), Some("0.80".to_string())),
        format!("noted {first:?} then {second:?}; read again {kept:?}"),
    )
}

/// Layout 20 cut the built-in presets to Default and LT Block
/// (`REMOVED_20`, `carry_removed`). A file of layout 19 whose bindings
/// were Quick Saber Style Swap (by its pad_base) keeps them, and the
/// preset as a saved one in the first empty slot, named "Quick Saber
/// Swap", which they then match: Lock-On on RB clicked, Kick on LB with
/// RB, Saber style on the right stick's click and Draw or holster on the
/// D-pad's down, the rest layout 19's defaults (Next feat on the D-pad's
/// up, the inventory on Select). The Alt one's bindings, with no
/// pad_base, are found by the bindings alone, as "Quick Saber Swap Alt",
/// and so are Quick Saber Style Swap's, which name no "With guns" binding
/// (no file of layout 19 does).
/// Changed bindings from Quick Saber Style Swap stay changed, the slot
/// their preset (the modified page). With slot 1 taken, slot 2 holds it.
/// A file on layout 19's defaults takes the new Default, no slot saved.
fn removed_presets_kept() -> Result<String, String> {
    use ui::screens::key_mapping::custom_name;
    let quick: Vec<(&str, &str)> = vec![
        ("keys.layout", "19"),
        ("pad.lock_on", "RightTrigger"),
        ("pad.kick", "LB+RightTrigger"),
        ("pad.saber_style", "RightThumb"),
        ("pad.holster", "DPadDown"),
    ];
    let named =
        |settings: &Settings, action| settings.pads().chord(action).map(crate::pad::Chord::name);
    // The slot saved, its name, the preset matched, the page's preset, and
    // the chords of Lock-On, Kick, Next feat, the inventory and Jump.
    let read = |name: &str, file: &[(&str, &str)]| {
        let (settings, _) = loaded(name, file);
        let slots: Vec<usize> = (1..=PAD_CUSTOM_MAX)
            .filter(|number| settings.pad_custom_saved(*number))
            .collect();
        (
            slots,
            settings.pad_custom_names(),
            settings.pad_preset_name(),
            settings.pad_base_name(),
            [
                Action::LockOn,
                Action::Kick,
                Action::NextFeat,
                Action::Inventory,
                Action::Jump,
            ]
            .map(|action| named(&settings, action)),
        )
    };
    let some = |value: &str| Some(value.to_string());
    let names = |first: &str, second: &str| {
        vec![
            first.to_string(),
            second.to_string(),
            String::new(),
            String::new(),
        ]
    };
    let mut based = quick.clone();
    based.push((PAD_BASE, "quick_saber_style"));
    let on_quick = read("l20-quick", &based);
    // A file of layout 19 names no "With guns" binding: Quick Saber Swap's
    // is matched without it, by the bindings alone too.
    let unbased = read("l20-quick-unbased", &quick);
    let alt: Vec<(&str, &str)> = vec![
        ("keys.layout", "19"),
        ("pad.lock_on", "RightThumb"),
        ("pad.kick", "LB+RightTrigger"),
        ("pad.saber_style", "RightTrigger"),
        ("pad.holster", "DPadDown"),
    ];
    let on_alt = read("l20-alt", &alt);
    let mut changed = based.clone();
    changed.push(("pad.jump", "North"));
    let changed = read("l20-quick-changed", &changed);
    let mut full = based.clone();
    full.push(("padpreset.1.pad.modifier", "LeftTrigger"));
    full.push(("padpreset.1.pad.jump", "North"));
    let second = read("l20-quick-second", &full);
    let on_default = read("l20-default", &[("keys.layout", "19")]);
    let quick_chords = [
        some("RightTrigger"),
        some("LB+RightTrigger"),
        some("DPadUp"),
        some("Select"),
        some("South"),
    ];
    let mut changed_chords = quick_chords.clone();
    changed_chords[4] = some("North");
    let default_chords = [
        some("RightThumb"),
        some("RightTrigger"),
        some("LB+RightTrigger"),
        None,
        some("South"),
    ];
    let one = custom_name(1);
    check(
        on_quick
            == (
                vec![1],
                names("Quick Saber Swap", ""),
                one.clone(),
                one.clone(),
                quick_chords.clone(),
            )
            && unbased == on_quick
            && on_alt.0 == [1]
            && on_alt.1 == names("Quick Saber Swap Alt", "")
            && on_alt.2 == one
            && on_alt.4[0] == some("RightThumb")
            && changed
                == (
                    vec![1],
                    names("Quick Saber Swap", ""),
                    String::new(),
                    one,
                    changed_chords,
                )
            && second.0 == [1, 2]
            && second.1[1] == "Quick Saber Swap"
            && second.2 == custom_name(2)
            && on_default
                == (
                    Vec::new(),
                    names("", ""),
                    "default".to_string(),
                    "default".to_string(),
                    default_chords,
                ),
        format!(
            "(slots, names, matched, page, [lock, kick, feat, inventory, jump]): Quick \
             {on_quick:?}; no pad_base {unbased:?}; Alt {on_alt:?}; Quick changed {changed:?}; slot 1 taken \
             {second:?}; layout 19's defaults {on_default:?}"
        ),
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
        // But the power wheel's steps, on the shoulders too (`PAD_MORE`).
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
    // A file of layout 19 that names no Free look had its default then, LB
    // with the D-pad's down held: its old second key joins that one.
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
            && then_orbit
                == Some(vec![
                    "LB+DPadDown:Hold".to_string(),
                    "LB+DPadRight:Hold".to_string(),
                ])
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
    let lines = |words: [&str; 3]| words.map(str::to_string).to_vec();
    let mut seen = Vec::new();
    let mut ok = true;
    for (name, rows) in &presets {
        let (want, list) = match name.as_str() {
            "default" => (
                lines([
                    "Attack",
                    "With LB: Perfect block",
                    "With guns, LB: Ranged feat",
                ]),
                "Perfect block/ranged feat",
            ),
            "lt_block" => (
                lines(["Attack", "With LB: Kata", "With guns, LB: Ranged feat"]),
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
    ok &= got.contains(&"With LB: Kata".to_string())
        && label(&rows).as_deref() == Some("Kata/ranged feat");
    seen.push(format!("block on LT: {got:?}"));
    if ok {
        Ok(seen.join("; "))
    } else {
        Err(seen.join("; "))
    }
}

/// The action bar's second set (`pad::SECOND_SET`) in the settings:
/// - By default Second set is on LB with RB held, in the Bindings list's
///   power wheel and action bar section after slot 4, slots 5 to 8 on
///   it with A, B, X and Y (`SecondSet+South`), and Next feat stays its
///   own binding, LB with RB tapped; LT Block's the same.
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
            && feat == some("LB+RightTrigger")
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
/// holds those. Controller settings that are no binding stay. A file of
/// layout 16 or later, or one that holds a saved preset already, keeps its
/// bindings, and nothing is saved or told.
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
    // Main's defaults (`pad::PAD` on main), by their settings.
    let main = [
        ("wheel", "RightTrigger"),
        ("lock_on", "RightThumb"),
        ("kick", "LB+DPadRight"),
        ("saber_style", "LB+DPadLeft"),
        ("orbit", "LB+DPadLeft"),
        ("holster", "DPadDown"),
        ("inventory", "Select"),
        ("next_feat", "DPadUp"),
        ("switch_weapons", "LB+DPadUp"),
        ("security", "LB+DPadDown"),
        ("follow", "LB+RightThumb"),
        ("next_form", "LB+LeftThumb"),
        ("solo", "LB+LeftTrigger2"),
        ("jump", "South"),
        ("leader", "North"),
    ];
    for (name, chord) in main {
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
        || got(&plain, PAD_ORIGINAL_NOTICE) != some("1")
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
    // Layout 16 on: the bindings stay, nothing saved or told.
    let later = file(&[("keys.layout", "16"), ("pad.jump", "North")]);
    if later.contains_key(&custom_key(1, PAD_CUSTOM_NAME))
        || later.contains_key(PAD_ORIGINAL_NOTICE)
    {
        findings.push(format!("layout 16: {later:?}"));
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
