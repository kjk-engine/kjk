//! Bugs found in the ninth round of testing the two bindings screens, each
//! checked here so that it stays fixed.

use super::menus::keys;
use super::pad_presets::{layouts, row, set, set_rows, top, view};
use super::pad_sections::{raw, verdict};
use super::paint::Fake;
use super::{Check, check};
use crate::input::{Key, UiInput};
use crate::paint::Row;
use crate::screen::{Screen, Stack};
use crate::screens::{control_sets, key_mapping, pad_menu};
use crate::vm::{KeyRow, PadSet, ViewModel};

/// Jedi Academy's set of controls and Classic's, whose mod is `classic`.
fn two_sets() -> Vec<PadSet> {
    [("ja", "Jedi Academy"), ("classic", "Classic")]
        .map(|(id, name)| PadSet {
            id: id.into(),
            name: name.into(),
            binds: true,
            mods: if id == "ja" {
                Vec::new()
            } else {
                vec![id.into()]
            },
            ..Default::default()
        })
        .to_vec()
}

fn open(screen: &str, vm: &ViewModel, assets: &mut Fake) -> Stack {
    let mut stack = Stack::new(crate::screens::open);
    stack.open(screen, vm);
    stack.step(assets, vm, &keys(&[]));
    stack
}

/// The Bindings list's row named `label`.
fn listed(stack: &Stack, label: &str, vm: &ViewModel) -> Option<Row> {
    (stack.state_of("LST_EventList", vm)?.list?.rows.into_iter())
        .find(|row| row.text == label.as_bytes())
}

/// The Bindings tab's "Guns" view of the Custom bindings kept aside has
/// their bindings with a gun, as every other preset's page has: Pistol grip
/// on RB, its own, after the D-pad's down, faded.
pub(super) fn guns_of_kept() -> Vec<Check> {
    const NAME: &str = "pad_guns_of_kept";
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check(NAME, Err(why))];
    }
    let mut vm = super::gun_binds::gun_view(true);
    vm.pad_yours = Some(("default".into(), vm.pad_keys.clone()));
    vm.pad_page = key_mapping::PAD_YOURS.into();
    let list = open(pad_menu::BINDINGS, &vm, &mut assets);
    let boxes: Vec<(Option<String>, bool)> = listed(&list, "Pistol grip", &vm)
        .map_or_else(Vec::new, |row| row.boxes)
        .into_iter()
        .map(|own| (own.badge, own.faded))
        .collect();
    let button = |name: &str, faded: bool| (Some(format!("kjkpad_xbox_{name}")), faded);
    let ok = boxes.starts_with(&[button("dpaddown", true), button("righttrigger", false)]);
    vec![check(
        NAME,
        verdict(ok, format!("Pistol grip on {boxes:?}")),
    )]
}

/// A preset looked at in another mode than Jedi Academy's has its own rows
/// marked as doing nothing, by the mode's controls in that preset, not in the
/// one in use. Every button of a mode's control counts, and an action with
/// one free button left is not marked.
pub(super) fn idle_by_preset() -> Vec<Check> {
    const NAME: &str = "pad_idle_by_preset";
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check(NAME, Err(why))];
    }
    let mut vm = view("lt_block");
    vm.pad_sets = two_sets();
    vm.pad_set = "classic".into();
    vm.pad_page = "default".into();
    let with = |rows: &mut Vec<KeyRow>, button: &str, more: &[&str]| {
        rows.push(row("", "Classic", ""));
        rows.push(KeyRow {
            more: more.iter().map(|key| key.to_string()).collect(),
            ..row("modpad.classic.third", "Third target", button)
        });
    };
    // In use, the mode has RB. In Default, looked at, it has the D-pad's left
    // and the right stick.
    with(&mut vm.pad_keys, "RightTrigger", &[]);
    for (name, rows) in &mut vm.pad_presets {
        if name == "default" {
            for row in rows.iter_mut().filter(|row| row.action == "crouch") {
                row.more = vec!["DPadLeft".into()];
            }
            with(rows, "DPadLeft", &["RightThumb"]);
        } else {
            with(rows, "RightTrigger", &[]);
        }
    }
    let list = open(pad_menu::BINDINGS, &vm, &mut assets);
    let faded = |label: &str| listed(&list, label, &vm).map(|row| row.look.faded);
    let seen = ["Kick", "Lock-On", "Crouch (hold)"].map(faded);
    vec![check(
        NAME,
        verdict(
            seen == [Some(false), Some(true), Some(false)],
            format!("Kick, Lock-On and Crouch marked {seen:?}"),
        ),
    )]
}

/// The mode dropdown open on Mouse and Keyboard's Bindings tab closes as a
/// bumper steps to Settings, whose slider then has the focus and moves. Left
/// open there, unseen, it kept the focus from every control.
pub(super) fn mode_drop_closes_with_tab() -> Vec<Check> {
    const NAME: &str = "kbm_mode_drop_closes_with_tab";
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check(NAME, Err(why))];
    }
    (assets.layouts).insert("kjk:mouse_keyboard", super::menus::mouse_keyboard_layout());
    let mut vm = view("default");
    vm.keys = vec![row("jump", "Jump", "Space")];
    vm.pad_sets = two_sets();
    vm.pad_set = "ja".into();
    (vm.settings).insert(key_mapping::MOUSE_SENSITIVITY.into(), "0.50".into());
    let mut page = open(key_mapping::NAME, &vm, &mut assets);
    page.step(&mut assets, &vm, &raw(&[control_sets::DOWN]));
    let opened = !page.hidden(control_sets::DROP, &vm);
    page.step(&mut assets, &vm, &keys(&[Key::NextTab]));
    page.step(&mut assets, &vm, &keys(&[]));
    let focus = page.focused().map(str::to_string);
    let slid = set(&page.step(&mut assets, &vm, &keys(&[Key::Right])).intents);
    let ok = opened
        && focus.as_deref() == Some("SLI_MOUSESEN")
        && (slid.iter()).any(|(key, _)| key == key_mapping::MOUSE_SENSITIVITY);
    vec![check(
        NAME,
        verdict(
            ok,
            format!("opened {opened}; on Settings the focus is on {focus:?}, Right sets {slid:?}"),
        ),
    )]
}

/// While the mode dropdown is open on the controller's Bindings tab, X, the
/// triggers and Y do nothing to the list behind it. View closes it, and a
/// second press opens the presets'.
pub(super) fn mode_drop_waits() -> Vec<Check> {
    const NAME: &str = "pad_mode_drop_waits";
    const PRESETS: &str = "LST_BIND_PRESETS";
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check(NAME, Err(why))];
    }
    let mut vm = view("default");
    vm.pad_sets = two_sets();
    vm.pad_set = "ja".into();
    let mut list = open(pad_menu::BINDINGS, &vm, &mut assets);
    list.step(&mut assets, &vm, &raw(&[control_sets::DOWN]));
    let section = super::pad_sections::filter(&list, &vm).0;
    let mut made = Vec::new();
    for key in [Key::Primary, Key::NextPage] {
        made.extend(set(&list.step(&mut assets, &vm, &keys(&[key])).intents));
    }
    super::pad_sections::tap(&mut list, &vm, &mut assets);
    list.step(&mut assets, &vm, &keys(&[]));
    let after = super::pad_sections::filter(&list, &vm);
    let waits =
        made.is_empty() && !after.1 && after.0 == section && !list.hidden(control_sets::DROP, &vm);
    let mut view_pressed = || {
        list.step(&mut assets, &vm, &keys(&[Key::Third]));
        list.step(&mut assets, &vm, &keys(&[]));
        [control_sets::DROP, PRESETS].map(|drop| !list.hidden(drop, &vm))
    };
    let (once, twice) = (view_pressed(), view_pressed());
    let ok = waits && once == [false, false] && twice == [false, true];
    vec![check(
        NAME,
        verdict(
            ok,
            format!(
                "set {made:?}, section {section:?} then {after:?}; modes and presets open after View {once:?}, after another {twice:?}"
            ),
        ),
    )]
}

/// Discard changes on Mouse and Keyboard puts the sensitivity back after the
/// mode was switched too: the mouse's settings belong to no mode. The mode's
/// own keys stay as it had them.
pub(super) fn discard_after_mode() -> Vec<Check> {
    const NAME: &str = "kbm_discard_after_mode";
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check(NAME, Err(why))];
    }
    (assets.layouts).insert("kjk:mouse_keyboard", super::menus::mouse_keyboard_layout());
    let with = |set: &str, sensitivity: &str, jump: &str, horn: &str| {
        let mut vm = view("default");
        vm.keys = vec![
            row("jump", "Jump", jump),
            row("", "Horn", ""),
            row("modkey.horn.sound", "Horn", horn),
        ];
        vm.pad_sets = two_sets();
        vm.pad_set = "ja".into();
        vm.pad_set_view = set.into();
        for (key, value) in [
            (key_mapping::PAD_SET_LIVE, set),
            (key_mapping::MOUSE_SENSITIVITY, sensitivity),
        ] {
            vm.settings.insert(key.into(), value.into());
        }
        vm
    };
    let mut page = open(
        key_mapping::NAME,
        &with("ja", "0.50", "Space", "KeyH"),
        &mut assets,
    );
    page.step(
        &mut assets,
        &with("ja", "0.80", "Space", "KeyJ"),
        &keys(&[]),
    );
    let classic = with("classic", "0.80", "KeyK", "KeyJ");
    page.step(&mut assets, &classic, &keys(&[]));
    page.press("BTN_Discard");
    let back = set(&page.step(&mut assets, &classic, &keys(&[])).intents);
    let has = |key: &str, value: &str| back.iter().any(|(own, to)| own == key && to == value);
    let ok = has(key_mapping::MOUSE_SENSITIVITY, "0.50")
        && has("modkey.horn.sound", "KeyH")
        && has("key.jump", "KeyK");
    vec![check(NAME, verdict(ok, format!("Discard sets {back:?}")))]
}

/// Slots 5 to 8 are named by Second set's buttons in the preset looked at,
/// and its key entry takes those buttons for the second set: with Second set
/// on LB + LT there, LB + LT + A is slot 5's. Words elsewhere name the
/// bindings in use. Where Second set is on two chords, the entry takes
/// either.
pub(super) fn set_of_preset() -> Vec<Check> {
    const NAME: &str = "pad_set_of_preset";
    const PRESSES: [&str; 4] = [
        "Pad:LeftTrigger",
        "Pad:LeftTrigger2",
        "Pad:South",
        "Released:Pad:South",
    ];
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check(NAME, Err(why))];
    }
    let on_lt = "LB+LeftTrigger2:Hold";
    let mut browsing = view("default");
    browsing.pad_keys = set_rows(&browsing.pad_keys);
    let mut both = browsing.clone();
    let mut saved = browsing.pad_keys.clone();
    for row in saved.iter_mut().filter(|row| row.action == "second_set") {
        row.key = on_lt.into();
    }
    browsing.pad_customs = vec![saved];
    browsing.pad_page = key_mapping::custom_name(1);
    for row in (both.pad_keys.iter_mut()).filter(|row| row.action == "second_set") {
        row.more = vec![on_lt.into()];
    }
    let mut asked = |vm: &ViewModel| {
        let mut entry = open("key_entry:pad.saber_style", vm, &mut assets);
        for name in PRESSES {
            entry.step(&mut assets, vm, &raw(&[name]));
        }
        (top(&entry), super::menus::ask_says(&entry, vm))
    };
    let says = [asked(&browsing), asked(&both)];
    let shown = key_mapping::chord_name("SecondSet+South", &browsing);
    let in_use = key_mapping::with_bindings("{bar_5}", &browsing);
    let ok = shown == "LB+LT+South"
        && in_use == "LB+RB+South"
        && says.iter().all(|(top, says)| {
            *top == crate::screens::bind_more::ASK && says.contains("Action bar slot 5")
        });
    vec![check(
        NAME,
        verdict(
            ok,
            format!("slot 5 shown {shown:?}, in use {in_use:?}; the entry asks {says:?}"),
        ),
    )]
}

/// A held on Replace, which would leave Crouch with no button, stops counting
/// as the focus moves to Swap with A still down: nothing is replaced.
pub(super) fn hold_ends_off_replace() -> Vec<Check> {
    use crate::screens::bind_more::{LIVE, ask};
    use crate::screens::key_mapping::At;
    use crate::screens::pad_presets::{PickAnswer, pick_answer};
    use crate::screens::question::CONFIRM_HOLD_SECONDS;
    const NAME: &str = "pad_hold_ends_off_replace";
    let vm = view("default");
    let rows = &vm.pad_keys;
    let question =
        (rows.iter())
            .find(|row| row.action == "jump")
            .and_then(
                |jump| match pick_answer(rows, jump, "East", (false, At::Add), &vm, LIVE) {
                    PickAnswer::Ask(word) => ask(&word, &vm),
                    PickAnswer::Made(_) => None,
                },
            );
    let Some(mut question) = question else {
        return vec![check(NAME, Err("no question".into()))];
    };
    let mut made = Vec::new();
    question.focused("BTN_CANCEL", &vm);
    question.raw("Pad:South", &vm, &mut made);
    question.advance(CONFIRM_HOLD_SECONDS / 2.0, &mut made);
    let held = question.held().is_some();
    question.focused("BTN_OK", &vm);
    question.advance(CONFIRM_HOLD_SECONDS, &mut made);
    let ok = question.swaps() && held && question.held().is_none() && made.is_empty();
    vec![check(
        NAME,
        verdict(
            ok,
            format!(
                "Swap offered {}, held on Replace {held}, then made {made:?}",
                question.swaps()
            ),
        ),
    )]
}

/// The box after an update opens over the main menu alone: the controller's
/// press that makes it show, A on Solo, opens nothing over it.
pub(super) fn notice_takes_press() -> Vec<Check> {
    const NAME: &str = "pad_notice_takes_press";
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check(NAME, Err(why))];
    }
    (assets.layouts).insert("mainmenu16x12", super::menus::main_menu());
    let mut vm = ViewModel::default();
    (vm.settings).insert(
        pad_menu::ORIGINAL_NOTICE.into(),
        pad_menu::ORIGINAL_ON_PAD.into(),
    );
    let mut stack = open("main_menu", &vm, &mut assets);
    let before = (top(&stack), stack.focused().map(str::to_string));
    vm.pad_playing = true;
    let press = UiInput {
        raw: vec!["Pad:South".into()],
        ..keys(&[Key::Activate])
    };
    stack.step(&mut assets, &vm, &press);
    let shown = top(&stack);
    stack.pop();
    let under = top(&stack);
    let ok = before == ("main_menu", Some("BTN_NEWGAME".to_string()))
        && shown == pad_menu::ORIGINAL_BOX
        && under == "main_menu";
    vec![check(
        NAME,
        verdict(
            ok,
            format!("from {before:?}, A shows {shown}, over {under}"),
        ),
    )]
}
