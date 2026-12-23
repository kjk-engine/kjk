//! Bugs found in the fifth round of testing the controller menu and
//! Mouse and Keyboard, each checked here so that it stays fixed.

use super::menus::keys;
use super::pad_pending::{pending, saved};
use super::pad_presets::{layouts, top, view};
use super::pad_sections::{held_for, verdict};
use super::paint::Fake;
use super::{Check, check};
use crate::input::Key;
use crate::intent::Intent;
use crate::screen::Stack;
use crate::screens::{pad_menu, pad_presets, section_filter};
use crate::vm::ViewModel;

/// The stack with `screen` open on `vm`, a frame taken.
fn open_screen(screen: &str, vm: &ViewModel, assets: &mut Fake) -> Stack {
    let mut stack = Stack::new(crate::screens::open);
    stack.open(screen, vm);
    stack.step(assets, vm, &keys(&[]));
    stack
}

/// The settings a frame's intents set.
fn sets(intents: &[Intent]) -> Vec<(String, String)> {
    super::pad_presets::set(intents)
}

/// The Settings tab's Look Speed slider shows the setting as the game
/// reads it (`Settings::fraction`, halfway by default): a hand-edited
/// "NaN" or "fast", or none, halfway, and 7 at its end. Right on it
/// from "NaN" sets a number, not "NaN" again, which left the slider stuck.
pub(super) fn look_speed_read() -> Vec<Check> {
    let mut assets = Fake::new();
    assets
        .layouts
        .insert("optgraphics", super::pad_settings::layout());
    let read = |value: Option<&str>, assets: &mut Fake| {
        let mut vm = ViewModel::default();
        if let Some(value) = value {
            vm.settings
                .insert("pad.sensitivity".into(), value.to_string());
        }
        let mut stack = open_screen(pad_menu::SETTINGS, &vm, assets);
        let shown = stack
            .state_of("SLI_GAMMA", &vm)
            .and_then(|state| state.value);
        let stepped = sets(&stack.step(assets, &vm, &keys(&[Key::Right])).intents);
        (shown, stepped)
    };
    let mut seen = Vec::new();
    let mut ok = true;
    for (value, want, stepped) in [
        (Some("NaN"), 0.5, "0.55"),
        (Some("fast"), 0.5, "0.55"),
        (Some("7"), 1.0, "1.00"),
        (None, 0.5, "0.55"),
    ] {
        let (shown, set) = read(value, &mut assets);
        let good = shown.is_some_and(|shown| (shown - want).abs() < 1e-4)
            && set == [("pad.sensitivity".to_string(), stepped.to_string())];
        ok &= good;
        seen.push(format!("{value:?}: {shown:?} then {set:?}"));
    }
    vec![check("pad_look_speed_read", verdict(ok, seen.join("; ")))]
}

/// The note after a built-in preset's edits are saved as a new preset
/// names the rename's button as the player plays: Y on an Xbox pad,
/// Triangle on a PlayStation pad, F2 while the keys play. It said "Press
/// Y" to all.
pub(super) fn save_note_button() -> Vec<Check> {
    use crate::vm::PadSaved;
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_save_note_button", Err(why))];
    }
    let mut notes = Vec::new();
    for (names, playing) in [
        (vec![("North", "Y")], true),
        (vec![("North", "Triangle")], true),
        (vec![("North", "Triangle")], false),
    ] {
        let mut before = view("custom_1");
        before.pad_customs = vec![before.pad_keys.clone()];
        before.pad_names = (names.iter())
            .map(|(button, name)| (button.to_string(), name.to_string()))
            .collect();
        before.pad_playing = playing;
        let mut stack = open_screen(pad_presets::NAME, &before, &mut assets);
        let mut after = before.clone();
        after.pad_saved = Some((1, PadSaved::As, "custom_1".into()));
        stack.step(&mut assets, &after, &keys(&[]));
        notes.push(
            stack
                .hint_note()
                .map(|(words, _)| String::from_utf8_lossy(&words).into_owned()),
        );
    }
    let wanted = [
        "Saved as Custom #1. Press Y to rename.",
        "Saved as Custom #1. Press Triangle to rename.",
        "Saved as Custom #1. Press F2 to rename.",
    ];
    let ok = notes
        .iter()
        .zip(wanted)
        .all(|(note, want)| note.as_deref() == Some(want));
    vec![check(
        "pad_save_note_button",
        verdict(ok, format!("{notes:?}")),
    )]
}

/// The picker's two soft rules are as thick as each other, on whole
/// pixels of the display: at 1080 lines (two thirds of a layout pixel to a
/// display pixel) the upper one, its middle between two pixels, drew one
/// pixel where the lower drew two.
pub(super) fn picker_rules_alike() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_picker_rules_alike", Err(why))];
    }
    let vm = view("default");
    let mut stack = open_screen(pad_presets::NAME, &vm, &mut assets);
    stack.press("BTN_PAD_South");
    stack.step(&mut assets, &vm, &keys(&[]));
    stack.click_row("LST_EDIT", 0);
    stack.step(&mut assets, &vm, &keys(&[]));
    stack.step(&mut assets, &vm, &keys(&[]));
    let Some(gui) = stack.layout_shown() else {
        return vec![check("pad_picker_rules_alike", Err("no layout".into()))];
    };
    let mut seen = Vec::new();
    let mut ok = true;
    for grain in [2.0 / 3.0, 600.0 / 1080.0, 0.5, 1.0, 600.0 / 2160.0] {
        let rules = pad_presets::pick_rules(gui, grain);
        let on_pixels = |at: f32| ((at / grain) - (at / grain).round()).abs() < 1e-3;
        let alike = rules.len() == 2
            && (rules[0][3] - rules[1][3]).abs() < 1e-4
            && rules
                .iter()
                .all(|rule| on_pixels(rule[1]) && on_pixels(rule[3]))
            && rules[0][3] / grain >= 0.99;
        ok &= alike;
        seen.push(format!("{grain:.3}: {rules:?}"));
    }
    vec![check(
        "pad_picker_rules_alike",
        verdict(ok, seen.join("; ")),
    )]
}

/// The Bindings tab keeps room on its top line for the preset's name
/// with "(modified)" in its shortest words: the section filter stands
/// right of them, its own words cut first. In a small window "Quick
/// Saber Swap (Alt) (modified)" lost its "(modified)".
pub(super) fn matches_room() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_matches_room", Err(why))];
    }
    let vm = view("lt_block");
    let with = pending(&vm, "lt_block", &vm.pad_presets[1].1, &[("jump", "")]);
    let mut stack = open_screen(pad_menu::BINDINGS, &with, &mut assets);
    stack.step(&mut assets, &with, &keys(&[]));
    let row = crate::screens::key_mapping::matches_row(&with);
    let shortest = crate::screens::key_mapping::matches_shorter(&row)
        .pop()
        .unwrap_or_else(Vec::new);
    let Some(gui) = stack.layout_shown() else {
        return vec![check("pad_matches_room", Err("no layout".into()))];
    };
    let Some(proto) = gui
        .find("LST_MATCHES")
        .and_then(|matches| matches.proto.as_deref())
        .cloned()
    else {
        return vec![check("pad_matches_room", Err("no line".into()))];
    };
    let source = crate::skin::Source::Campaign;
    let wide = crate::paint::row_wide(&mut assets, source, &proto, &shortest, &[]).unwrap_or(0.0);
    let room = crate::paint::row_room(&assets, &proto, false);
    vec![check(
        "pad_matches_room",
        verdict(
            wide <= room + 0.5,
            format!(
                "{:?} {wide} wide in {room}",
                String::from_utf8_lossy(&shortest)
            ),
        ),
    )]
}

/// On the Bindings tab the modified page's buttons are one width, as on
/// the Layout tab, inside the list's frame; Save to a custom preset and
/// Restore keep one line, taking their shorter words where they need
/// them.
pub(super) fn bindings_foot() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_bindings_foot", Err(why))];
    }
    // The buttons as far apart as the game's own: K1's at 800x600 are
    // 120 wide, 130 apart, under a 690-wide list.
    if let Some(gui) = assets.layouts.get_mut("optkeymapping") {
        for control in &mut gui.controls {
            match control.tag.as_str() {
                "BTN_Default" => control.extent.left = 110,
                "LST_EventList" => control.extent.width = 520,
                _ => {}
            }
        }
    }
    let mut modified = view("");
    modified.pad_base = "default".into();
    modified.pad_keys = super::pad_presets::rows(&[("jump", "")]);
    let mut stack = open_screen(pad_menu::BINDINGS, &modified, &mut assets);
    stack.step(&mut assets, &modified, &keys(&[]));
    stack.step(&mut assets, &modified, &keys(&[]));
    let extent = |tag: &str| stack.extent_of(tag);
    let (Some(save), Some(default), Some(undo), Some(list)) = (
        extent("BTN_Accept"),
        extent("BTN_Default"),
        extent("BTN_Discard"),
        extent("LST_EventList"),
    ) else {
        return vec![check("pad_bindings_foot", Err("no buttons".into()))];
    };
    let one_line = |tag: &str| {
        stack
            .state_of(tag, &modified)
            .is_some_and(|state| state.look.one_line && !state.shorter.is_empty())
    };
    let ids: Vec<String> = [
        "BTN_Accept",
        "BTN_Default",
        "BTN_Discard",
        "BTN_SaveNew",
        "BTN_Back",
    ]
    .iter()
    .map(|tag| format!("{tag} {:?}", stack.extent_of(tag)))
    .collect();
    // One width with the row's equal widths; with its natural ones Save
    // and Restore wider than Default.
    let widths_right = match pad_presets::FOOT_WIDTHS {
        pad_presets::FootWidths::Equal => {
            (save.width - default.width).abs() <= 1 && (undo.width - default.width).abs() <= 1
        }
        pad_presets::FootWidths::Natural => {
            save.width > default.width && undo.width > default.width
        }
        pad_presets::FootWidths::Weighted => weighted(&[default.width, save.width, undo.width], 1),
    };
    let ok = widths_right
        && save.left + save.width <= default.left
        && default.left + default.width <= undo.left
        && undo.left + undo.width <= list.left + list.width
        && one_line("BTN_Accept")
        && one_line("BTN_Discard");
    vec![check(
        "pad_bindings_foot",
        verdict(
            ok,
            format!(
                "save {save:?}, default {default:?}, restore {undo:?}, list {list:?}, one line {} {}; {ids:?}",
                one_line("BTN_Accept"),
                one_line("BTN_Discard")
            ),
        ),
    )]
}

/// On the Bindings tab, Y let go closes the open section dropdown however
/// long it was held. Held two seconds with edits, the hold ran its course
/// unseen and its letting go was spent on it: the dropdown stayed open.
pub(super) fn dropdown_long_y() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_dropdown_long_y", Err(why))];
    }
    let vm = saved();
    let two = vm.pad_customs[1].clone();
    let with = pending(&vm, "custom_2", &two, &[("jump", "")]);
    let mut stack = open_screen(pad_menu::BINDINGS, &with, &mut assets);
    super::pad_sections::tap(&mut stack, &with, &mut assets);
    let opened = super::pad_sections::filter(&stack, &with).1;
    held_for(&mut stack, &with, &mut assets, 2.5, true);
    let after = (super::pad_sections::filter(&stack, &with).1, top(&stack));
    vec![check(
        "pad_dropdown_long_y",
        verdict(
            opened && after == (false, pad_menu::BINDINGS),
            format!("opened {opened}, after the long press (open, top) {after:?}"),
        ),
    )]
}

/// A section's name that its dropdown's row has no room for, as at
/// 800x600 in the Layout tab's picker ("Power wheel and action bar"), is
/// cut ending in a full stop, not cut off unmarked at the row's end.
pub(super) fn dropdown_cut() -> Vec<Check> {
    use fmt_odyssey::gui::Kind;
    let mut assets = Fake::new();
    let mut list = super::paint::button("LST_X", [20, 60, 90, 200], b"");
    list.kind = Kind::ListBox;
    list.proto = Some(Box::new(super::paint::button(
        "PROTOITEM",
        [20, 60, 90, 20],
        b"",
    )));
    let mut gui = super::menus::root(400, 300, vec![list]);
    section_filter::add(&mut gui, "LST_X", [20, 40, 40], 5);
    let names = [
        "Party".to_string(),
        "Power wheel and action bar".to_string(),
    ];
    let source = crate::skin::Source::Campaign;
    let labels = section_filter::drop_labels(&gui, &mut assets, source, &names);
    let proto = gui
        .find(section_filter::DROP)
        .and_then(|drop| drop.proto.clone());
    let fits = |words: &[u8], assets: &mut Fake| {
        proto.as_ref().is_some_and(|proto| {
            crate::paint::row_wide(assets, source, proto, words, &[])
                .is_some_and(|wide| wide <= crate::paint::row_room(assets, proto, false))
        })
    };
    let shown: Vec<String> = (labels.iter())
        .map(|words| String::from_utf8_lossy(words).into_owned())
        .collect();
    let ok = shown.len() == 2
        && shown[0] == "Party"
        && shown[1].ends_with('.')
        && shown[1].len() < names[1].len()
        && labels.iter().all(|words| fits(words, &mut assets));
    let room = proto
        .as_ref()
        .map(|proto| crate::paint::row_room(&assets, proto, false));
    let wide = proto.as_ref().and_then(|proto| {
        crate::paint::row_wide(&mut assets, source, proto, names[1].as_bytes(), &[])
    });
    vec![check(
        "pad_dropdown_cut",
        verdict(ok, format!("{shown:?}, the name {wide:?} wide in {room:?}")),
    )]
}

/// A top callout's words and a column's keep `pad_diagram::GAP` apart
/// side by side, for every preset and pad in the Layout page's boxes:
/// at 800x600 "With LB: Quick save" ended a pixel short of "Attack",
/// reading as one line.
pub(super) fn callouts_apart() -> Vec<Check> {
    use crate::components::pad_diagram;
    let vm = view("default");
    let mut worst = (f32::MAX, String::new());
    for (index, (name, keys)) in vm.pad_presets.iter().enumerate() {
        let callouts = pad_presets::callouts(keys, &vm.pad_presets[0].1, &vm);
        for (width, height, letter, line) in [
            (617.0, 242.0, 10.0, 17.0),
            (617.0, 242.0, 9.0, 15.0),
            (617.0, 242.0, 11.0, 18.0),
            (617.0, 300.0, 8.0, 16.0),
            (789.0, 349.0, 10.0, 17.0),
            (740.0, 300.0, 6.5, 13.0),
        ] {
            for kind in crate::icons::Kind::ALL {
                let rect = [92.0, 186.0, width, height];
                let mut measure = super::pad_presets::Fixed { letter, line };
                let plan = pad_diagram::plan_kind(rect, &callouts, kind, &mut measure);
                for (at, one) in plan.labels.iter().enumerate() {
                    for two in &plan.labels[at + 1..] {
                        let [l1, t1, w1, h1] = one.rect;
                        let [l2, t2, w2, h2] = two.rect;
                        if t1 >= t2 + h2 || t2 >= t1 + h1 {
                            continue;
                        }
                        let apart = (l2 - (l1 + w1)).max(l1 - (l2 + w2));
                        if apart < worst.0 {
                            worst = (
                                apart,
                                format!(
                                    "{} {name} ({index}) in {width}x{height}, letters {letter}: {} and {}",
                                    kind.key(),
                                    one.button,
                                    two.button
                                ),
                            );
                        }
                    }
                }
            }
        }
    }
    vec![check(
        "pad_callouts_apart",
        verdict(
            worst.0 >= pad_diagram::GAP - 0.01,
            format!("closest {:.1} apart: {}", worst.0, worst.1),
        ),
    )]
}

/// The wheel turned outside the open section dropdown closes it, on the
/// Bindings tab and in the Layout tab's picker, as a click there does: it
/// scrolled the list under the dropdown, which stayed open naming a
/// section scrolled away. Turned over the dropdown, it stays open.
pub(super) fn dropdown_wheel() -> Vec<Check> {
    use crate::input::UiInput;
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_dropdown_wheel", Err(why))];
    }
    let vm = view("default");
    let wheel = |stack: &mut Stack, assets: &mut Fake, tag: &str| {
        let at = stack.middle_of(tag, keys(&[]).window);
        stack.step(
            assets,
            &vm,
            &UiInput {
                pointer: at,
                moved: true,
                wheel: -1.0,
                ..keys(&[])
            },
        );
        stack.step(assets, &vm, &keys(&[]));
        at.is_some()
    };
    let open = |stack: &Stack| super::pad_sections::filter(stack, &vm).1;
    let mut seen = Vec::new();
    // The Bindings tab.
    let mut stack = open_screen(pad_menu::BINDINGS, &vm, &mut assets);
    stack.click_row(section_filter::BOX, 0);
    stack.step(&mut assets, &vm, &keys(&[]));
    let opened = open(&stack);
    let over = wheel(&mut stack, &mut assets, section_filter::DROP) && open(&stack);
    let outside = wheel(&mut stack, &mut assets, "LST_MATCHES") && !open(&stack);
    seen.push(("bindings", opened, over, outside));
    // The picker.
    let mut stack = open_screen(pad_presets::NAME, &vm, &mut assets);
    stack.press("BTN_PAD_South");
    stack.step(&mut assets, &vm, &keys(&[]));
    stack.click_row("LST_EDIT", 0);
    stack.step(&mut assets, &vm, &keys(&[]));
    stack.click_row(section_filter::BOX, 0);
    stack.step(&mut assets, &vm, &keys(&[]));
    let opened = open(&stack);
    let over = wheel(&mut stack, &mut assets, section_filter::DROP) && open(&stack);
    let outside = wheel(&mut stack, &mut assets, pad_presets::HEAD)
        && !open(&stack)
        && stack
            .state_of(pad_presets::PICKS, &vm)
            .is_some_and(|state| !state.hidden);
    seen.push(("picker", opened, over, outside));
    vec![check(
        "pad_dropdown_wheel",
        verdict(
            seen.iter()
                .all(|(_, opened, over, outside)| *opened && *over && *outside),
            format!(
                "(where, opened, open after the wheel over it, shut after the wheel outside, picker still open) {seen:?}"
            ),
        ),
    )]
}

/// The Settings tab's check boxes read their settings as the game does:
/// Vibration and Aim Assist on unless `false` (a hand-edited `True` or
/// `1`), Invert look and Toggle crouch only at `true`. Vibration and Aim
/// Assist showed off at `True` while the game had them on.
pub(super) fn checks_read() -> Vec<Check> {
    let mut assets = Fake::new();
    assets
        .layouts
        .insert("optgraphics", super::pad_settings::layout());
    let mut vm = ViewModel::default();
    for (key, value) in [
        ("pad.rumble", "True"),
        (crate::screens::options::AIM_ASSIST, "1"),
        ("pad.invert", "True"),
        (crate::screens::options::CROUCH_TOGGLE, "yes"),
    ] {
        vm.settings.insert(key.into(), value.into());
    }
    let stack = open_screen(pad_menu::SETTINGS, &vm, &mut assets);
    let ticked = |tag: &str| stack.state_of(tag, &vm).map(|state| state.selected);
    let seen = [
        ticked("CB_GRASS"),
        ticked("CB_FORCESPEED"),
        ticked("CB_SHADOWS"),
        ticked("CB_CROUCH"),
    ];
    vec![check(
        "pad_checks_read",
        verdict(
            seen == [Some(true), Some(true), Some(false), Some(false)],
            format!("vibration, aim assist, invert, toggle crouch ticked: {seen:?}"),
        ),
    )]
}

/// A page whose bindings are Default's has its Default greyed on both
/// tabs: disabled, so A does nothing on it, no question opens and the
/// hints name no Default. On another preset's page it asks, as before.
pub(super) fn default_greyed() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_default_greyed", Err(why))];
    }
    let at_default = saved();
    let other = ViewModel {
        pad_preset: "lt_block".into(),
        pad_matched: vec!["lt_block".into()],
        ..saved()
    };
    // A custom preset holding Default's bindings greys it too.
    let copy = ViewModel {
        pad_page: "custom_2".into(),
        pad_customs: vec![
            at_default.pad_presets[1].1.clone(),
            at_default.pad_presets[0].1.clone(),
        ],
        ..saved()
    };
    let mut seen = Vec::new();
    let mut ok = true;
    for (vm, greyed, what) in [
        (&at_default, true, "Default"),
        (&copy, true, "Custom #2 as Default"),
        (&other, false, "LT Block"),
    ] {
        for (screen, tag) in [
            (pad_presets::NAME, "BTN_DEFAULT"),
            (pad_menu::BINDINGS, "BTN_Default"),
        ] {
            let drawn_grey = drawn_grey(screen, tag, vm);
            let mut stack = open_screen(screen, vm, &mut assets);
            stack.step(&mut assets, vm, &keys(&[]));
            let disabled = stack.state_of(tag, vm).is_some_and(|state| state.disabled);
            let hints = super::pad_hunt::hinted(&stack, vm, &mut assets);
            let hinted = hints.iter().any(|hint| hint.contains("Default"));
            stack.press(tag);
            stack.step(&mut assets, vm, &keys(&[]));
            let asked = top(&stack) == pad_presets::CONFIRM;
            let good = disabled == greyed
                && drawn_grey == Some(greyed)
                && !(greyed && hinted)
                && asked != greyed;
            ok &= good;
            seen.push(format!(
                "{what} on {screen}: disabled {disabled}, drawn grey {drawn_grey:?}, hinted {hinted}, asked {asked}"
            ));
        }
    }
    vec![check("pad_default_greyed", verdict(ok, seen.join("; ")))]
}

/// The Settings tab says Back, as the other two tabs do: its button and
/// B's hint, and the hints name no Menu's Close. Menu still goes back.
pub(super) fn settings_back() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_settings_back", Err(why))];
    }
    assets
        .layouts
        .insert("optgraphics", super::pad_settings::layout());
    let vm = ViewModel::default();
    let mut stack = open_screen(pad_menu::SETTINGS, &vm, &mut assets);
    let button = super::pad_presets::words(&stack, "BTN_BACK", &vm);
    let hints = super::pad_hunt::hinted(&stack, &vm, &mut assets);
    stack.step(&mut assets, &vm, &keys(&[Key::Accept]));
    let menu = top(&stack);
    let closes = menu != pad_menu::SETTINGS;
    let ok = button == "Back"
        && hints.iter().any(|hint| hint.ends_with(": Back"))
        && !hints.iter().any(|hint| hint.contains("Close"))
        && closes;
    vec![check(
        "pad_settings_back",
        verdict(
            ok,
            format!("button {button:?}, hints {hints:?}, Menu {menu:?}"),
        ),
    )]
}

/// The open dropdown's fill reaches the right end of the rows under it,
/// on the Bindings tab and in the picker, so no badge shows in halves
/// beside it; its rows' words keep their column.
pub(super) fn dropdown_fill() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_dropdown_fill", Err(why))];
    }
    let vm = view("default");
    let ends = |stack: &Stack, list: &str| {
        let fill = stack.extent_of(section_filter::FILL)?;
        let drop = stack.extent_of(section_filter::DROP)?;
        let proto = stack.control_of(list)?.proto?;
        Some((
            fill.left + fill.width,
            proto.extent.left + proto.extent.width,
            drop.left,
            fill.left,
        ))
    };
    let mut seen = Vec::new();
    let mut ok = true;
    let mut stack = open_screen(pad_menu::BINDINGS, &vm, &mut assets);
    stack.click_row(section_filter::BOX, 0);
    stack.step(&mut assets, &vm, &keys(&[]));
    let bindings = ends(&stack, "LST_EventList");
    ok &= bindings.is_some_and(|(fill, rows, drop, left)| fill == rows && drop == left);
    seen.push(format!("bindings {bindings:?}"));
    let mut stack = open_screen(pad_presets::NAME, &vm, &mut assets);
    stack.press("BTN_PAD_South");
    stack.step(&mut assets, &vm, &keys(&[]));
    stack.click_row("LST_EDIT", 0);
    stack.step(&mut assets, &vm, &keys(&[]));
    stack.click_row(section_filter::BOX, 0);
    stack.step(&mut assets, &vm, &keys(&[]));
    let picker = ends(&stack, pad_presets::PICKS);
    ok &= picker.is_some_and(|(fill, rows, drop, left)| fill == rows && drop == left);
    seen.push(format!("picker {picker:?}"));
    vec![check(
        "pad_dropdown_fill",
        verdict(
            ok,
            format!(
                "(fill's right, rows' right, drop's left, fill's left): {}",
                seen.join("; ")
            ),
        ),
    )]
}

/// The tabs' rows of buttons as the game places them: the frame's left
/// and width, Back's width and the gap after it, at 800x600, 1024x768 and
/// 1920x1080 (the same in both games).
const SIZES: [(&str, [i32; 4]); 3] = [
    ("800x600", [78, 645, 120, 10]),
    ("1024x768", [94, 773, 144, 12]),
    ("1920x1080", [125, 1032, 192, 16]),
];

/// The two tabs' layouts with their frames and first buttons where the
/// game has them at a size (`SIZES`).
fn sized(assets: &mut Fake, [left, width, back, gap]: [i32; 4]) {
    let top = 400;
    let place = |control: &mut fmt_odyssey::gui::Control, at: i32, wide: i32| {
        control.extent.left = at;
        control.extent.width = wide;
        control.extent.top = top;
        control.extent.height = 28;
    };
    for (name, frame, first, second, third) in [
        (
            "kjk:pad_presets",
            "LBL_BOX",
            "BTN_BACK",
            "BTN_APPLY",
            "BTN_DEFAULT",
        ),
        (
            "optkeymapping",
            "LST_EventList",
            "BTN_Cancel",
            "BTN_Accept",
            "BTN_Default",
        ),
        (
            "kjk:mouse_keyboard",
            "LST_EventList",
            "BTN_Cancel",
            "BTN_Accept",
            "BTN_Default",
        ),
    ] {
        let Some(gui) = assets.layouts.get_mut(name) else {
            continue;
        };
        for control in &mut gui.controls {
            let tag = control.tag.clone();
            if tag == frame {
                control.extent.left = left;
                control.extent.width = width;
                if let Some(proto) = control.proto.as_deref_mut() {
                    proto.extent.left = left;
                    proto.extent.width = width - 20;
                }
            } else if tag == first {
                place(control, left - 3, back);
            } else if tag == second {
                place(control, left - 3 + back + gap, back);
            } else if tag == third {
                place(control, left - 3 + 2 * (back + gap), back);
            }
        }
    }
}

/// The states of a page the rows are compared in.
fn foot_states() -> Vec<(&'static str, ViewModel)> {
    let base = saved();
    let default_rows = base.pad_presets[0].1.clone();
    let two = base.pad_customs[1].clone();
    let mut modified = ViewModel {
        pad_preset: String::new(),
        pad_matched: Vec::new(),
        pad_base: "default".into(),
        ..base.clone()
    };
    if let Some(row) = modified
        .pad_keys
        .iter_mut()
        .find(|row| row.action == "jump")
    {
        row.key = String::new();
    }
    vec![
        (
            "built-in with edits",
            pending(&base, "default", &default_rows, &[("jump", "")]),
        ),
        (
            "custom with edits",
            ViewModel {
                pad_page: "custom_2".into(),
                ..pending(&base, "custom_2", &two, &[("jump", "")])
            },
        ),
        ("preset active", base.clone()),
        (
            "custom preset",
            ViewModel {
                pad_page: "custom_2".into(),
                ..base.clone()
            },
        ),
        ("modified, restore", modified),
        (
            "empty slot",
            ViewModel {
                pad_page: "custom_3".into(),
                ..base.clone()
            },
        ),
    ]
}

/// The same button on the two tabs: the Layout tab's tag and the
/// Bindings tab's.
const FOOT_PAIRS: [(&str, &str); 6] = [
    ("BTN_BACK", "BTN_Cancel"),
    ("BTN_APPLY", "BTN_Accept"),
    ("BTN_SAVENEW", "BTN_SaveNew"),
    ("BTN_DEFAULT", "BTN_Default"),
    ("BTN_DELETE", "BTN_Discard"),
    ("BTN_RENAME", "BTN_Rename"),
];

/// A tab's row as it reads: each button that shows, left to right, with
/// its words as drawn, whether it is greyed, and where it stands from the
/// frame's left; and the frame.
type Row5 = (Vec<(String, bool, i32, i32)>, fmt_odyssey::gui::Rect);

fn foot_of(
    stack: &Stack,
    vm: &ViewModel,
    assets: &mut Fake,
    frame: &str,
    tags: &[&str],
    palette: crate::paint::Palette,
) -> Option<Row5> {
    let frame = stack.extent_of(frame)?;
    let mut row = Vec::new();
    for tag in tags {
        let Some(state) = stack.state_of(tag, vm) else {
            continue;
        };
        if state.hidden {
            continue;
        }
        let control = stack.control_of(tag)?;
        let words = crate::paint::Painter::new(assets, palette).shown_words(&control, &state);
        row.push((
            String::from_utf8_lossy(&words).into_owned(),
            state.disabled || state.look.greyed,
            control.extent.left - frame.left,
            control.extent.width,
        ));
    }
    row.sort_by_key(|(_, _, left, _)| *left);
    Some((row, frame))
}

/// Whether a row stands inside its frame with even margins (within a
/// pixel), its buttons one width and its gaps even (each within a
/// pixel), and the margins.
fn even((row, frame): &Row5) -> (bool, i32, i32) {
    let (Some(first), Some(last)) = (row.first(), row.last()) else {
        return (false, 0, 0);
    };
    let left = first.2;
    let right = frame.width - (last.2 + last.3);
    let gaps: Vec<i32> = row
        .windows(2)
        .map(|pair| pair[1].2 - (pair[0].2 + pair[0].3))
        .collect();
    let gaps_even = gaps
        .iter()
        .max()
        .zip(gaps.iter().min())
        .is_none_or(|(most, least)| most - least <= 1);
    let widths_even = (row.iter().map(|button| button.3).max())
        .zip(row.iter().map(|button| button.3).min())
        .is_some_and(|(most, least)| most - least <= 1);
    (
        left >= 0
            && right >= 0
            && (left - right).abs() <= 1
            && gaps_even
            && match pad_presets::FOOT_WIDTHS {
                pad_presets::FootWidths::Equal => widths_even,
                pad_presets::FootWidths::Natural => true,
                pad_presets::FootWidths::Weighted => weighted(
                    &row.iter().map(|button| button.3).collect::<Vec<_>>(),
                    saves_in(row),
                ),
            }
            && gaps.iter().all(|gap| *gap > 0),
        left,
        right,
    )
}

/// The Layout and Bindings tabs' rows of buttons read alike in every
/// state of a page, at 800x600, 1024x768 and 1080p, in K1's and TSL's
/// colours: the same buttons, the same words as drawn (short forms
/// alike), greyed alike, at the same widths and places. At 1024x768 the
/// Bindings tab said "Save new" where the Layout tab said "Save as new".
pub(super) fn rows_alike() -> Vec<Check> {
    let mut seen = Vec::new();
    let mut ok = true;
    for (size, geometry) in SIZES {
        for (game, palette) in [
            ("K1", crate::paint::Palette::k1()),
            ("TSL", crate::paint::Palette::tsl()),
        ] {
            let mut assets = Fake::new();
            if let Err(why) = layouts(&mut assets) {
                return vec![check("pad_rows_alike", Err(why))];
            }
            sized(&mut assets, geometry);
            for (state, vm) in foot_states() {
                let layout = open_screen(pad_presets::NAME, &vm, &mut assets);
                let bindings = open_screen(pad_menu::BINDINGS, &vm, &mut assets);
                let ours: Vec<&str> = FOOT_PAIRS.iter().map(|(tag, _)| *tag).collect();
                let theirs: Vec<&str> = FOOT_PAIRS.iter().map(|(_, tag)| *tag).collect();
                let one = foot_of(&layout, &vm, &mut assets, "LBL_BOX", &ours, palette);
                let two = foot_of(
                    &bindings,
                    &vm,
                    &mut assets,
                    "LST_EventList",
                    &theirs,
                    palette,
                );
                let alike = match (&one, &two) {
                    (Some(one), Some(two)) => one.0 == two.0 && one.0.len() >= 2,
                    _ => false,
                };
                if !alike {
                    ok = false;
                    seen.push(format!(
                        "{size} {game} {state}: Layout {one:?}, Bindings {two:?}"
                    ));
                } else if let Some(one) = &one {
                    let words: Vec<&str> = one.0.iter().map(|(words, ..)| words.as_str()).collect();
                    seen.push(format!("{size} {game} {state}: {words:?}"));
                }
            }
        }
    }
    vec![check("pad_rows_alike", verdict(ok, seen.join("; ")))]
}

/// Both tabs' rows stand inside their frame with the same margin either
/// side (within a pixel), their buttons one width and the gaps between
/// them even, the two tabs' rows alike to the pixel, in every state at
/// every size: the Layout tab's Back stood out past its panel's
/// left edge and its last button short of the right.
pub(super) fn rows_even() -> Vec<Check> {
    let mut seen = Vec::new();
    let mut ok = true;
    for (size, geometry) in SIZES {
        let mut assets = Fake::new();
        if let Err(why) = layouts(&mut assets) {
            return vec![check("pad_rows_even", Err(why))];
        }
        sized(&mut assets, geometry);
        for (state, vm) in foot_states() {
            let mut places = Vec::new();
            for (screen, frame, tags) in [
                (pad_presets::NAME, "LBL_BOX", FOOT_PAIRS.map(|(tag, _)| tag)),
                (
                    pad_menu::BINDINGS,
                    "LST_EventList",
                    FOOT_PAIRS.map(|(_, tag)| tag),
                ),
            ] {
                let stack = open_screen(screen, &vm, &mut assets);
                let row = foot_of(
                    &stack,
                    &vm,
                    &mut assets,
                    frame,
                    &tags,
                    crate::paint::Palette::k1(),
                );
                let (good, left, right) = row.as_ref().map_or((false, 0, 0), even);
                places.push(row.as_ref().map(|(row, _)| {
                    row.iter()
                        .map(|button| (button.2, button.3))
                        .collect::<Vec<_>>()
                }));
                ok &= good;
                if !good {
                    seen.push(format!(
                        "{size} {state} {screen}: margins {left} and {right}, {row:?}"
                    ));
                } else {
                    seen.push(format!("{size} {state} {screen}: {left}/{right}"));
                }
            }
            // The two tabs' rows alike to the pixel.
            let alike = places.len() == 2 && places[0] == places[1];
            ok &= alike;
            seen.push(format!(
                "{size} {state} alike {alike}: {:?}",
                places.first()
            ));
        }
    }
    vec![check("pad_rows_even", verdict(ok, seen.join("; ")))]
}

/// The question about edits not yet saved to a preset with a long name
/// widens before it wraps (up to four fifths of the screen), so its
/// heading takes no more than two lines where it took five; and the
/// heading's rule lies clear of its words.
pub(super) fn question_wide() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_question_wide", Err(why))];
    }
    // The box centred in an 800 wide screen, its words about as wide as
    // the game's at 800x600.
    if let Some(gui) = assets.layouts.get_mut("confirm") {
        gui.extent.left = 230;
        gui.extent.top = 220;
        for control in &mut gui.controls {
            if control.tag == "LB_MESSAGE" {
                control.extent.width = 40;
                if let Some(proto) = control.proto.as_deref_mut() {
                    proto.extent.width = 40;
                }
            }
        }
    }
    let mut vm = super::pad_pending::saved();
    vm.pad_custom_names = vec![
        String::new(),
        "Custom #2wwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwww".into(),
    ];
    let two = vm.pad_customs[1].clone();
    let with = ViewModel {
        pad_page: "custom_2".into(),
        ..pending(&vm, "custom_2", &two, &[("jump", "")])
    };
    let mut stack = open_screen(pad_presets::NAME, &with, &mut assets);
    stack.step(&mut assets, &with, &keys(&[Key::Back]));
    stack.step(&mut assets, &with, &keys(&[]));
    let on = top(&stack);
    let frame = stack.extent_of("LB_MESSAGE");
    let box_wide = stack.layout_shown().map(|gui| gui.extent.width);
    let heading = stack
        .state_of("LB_MESSAGE", &with)
        .and_then(|state| state.list)
        .and_then(|list| list.rows.first().map(|row| row.text.clone()))
        .unwrap_or_else(Vec::new);
    let lines = stack.control_of("LB_MESSAGE").and_then(|list| {
        let proto = list.proto?;
        let tall = crate::paint::row_height(
            &mut assets,
            crate::skin::Source::Campaign,
            &proto,
            true,
            &heading,
        );
        let one = crate::paint::row_height(
            &mut assets,
            crate::skin::Source::Campaign,
            &proto,
            true,
            b"A",
        );
        Some(tall / one.max(1))
    });
    let ok = on == crate::screens::pad_unsaved::PENDING
        && lines.is_some_and(|lines| lines <= 2)
        && frame.is_some_and(|frame| frame.width > 40)
        && box_wide.is_some_and(|wide| wide <= 640);
    // The question before a delete, a message box of its own, widens too.
    let page = ViewModel {
        pad_page: "custom_2".into(),
        ..vm.clone()
    };
    let mut stack = open_screen(pad_presets::NAME, &page, &mut assets);
    stack.press("BTN_DELETE");
    stack.step(&mut assets, &page, &keys(&[]));
    stack.step(&mut assets, &page, &keys(&[]));
    let asked = top(&stack);
    let delete = super::pad_presets::listing_of(&stack, &page);
    let delete_wide = stack.layout_shown().map(|gui| gui.extent.width);
    let ok = ok
        && asked == pad_presets::CONFIRM
        && (1..=2).contains(&delete.len())
        && delete_wide.is_some_and(|wide| wide <= 640);
    vec![check(
        "pad_question_wide",
        verdict(
            ok,
            format!(
                "on {on}, heading {:?} in {lines:?} lines, list {frame:?}, box {box_wide:?} wide; {asked}: {delete:?}, box {delete_wide:?} wide",
                String::from_utf8_lossy(&heading)
            ),
        ),
    )]
}

/// Whether `tag`'s words on `screen` are drawn in the greyed colour (the
/// palette's `disabled`, as Preset active's are), as the frame draws them:
/// some quad inside it in that colour, where Back has none.
fn drawn_grey(screen: &str, tag: &str, vm: &ViewModel) -> Option<bool> {
    // A font with glyphs, so the words are drawn.
    let mut fake = Fake::new();
    layouts(&mut fake).ok()?;
    fake.font = super::pad_settings::font(1.0);
    sized(&mut fake, SIZES[0].1);
    // The Layout tab's buttons, made from parts of a layout the probes do
    // not have, with the stand-in font's words.
    if let Some(gui) = fake.layouts.get_mut("kjk:pad_presets") {
        for control in &mut gui.controls {
            if control.tag.starts_with("BTN_") && control.text.is_none() {
                control.text = super::paint::button("", [0, 0, 1, 1], b"").text;
            }
        }
    }
    let assets = &mut fake;
    let mut stack = Stack::new(crate::screens::open);
    stack.mark_controls();
    stack.open(screen, vm);
    stack.step(assets, vm, &keys(&[]));
    let frame = stack.step(assets, vm, &keys(&[]));
    let layer = frame.layers.last()?;
    let greys = [
        crate::paint::Palette::k1().disabled,
        crate::paint::Palette::tsl().disabled,
    ];
    let grey_in = |tag: &str| {
        let [left, top, width, height] = layer.marks.iter().find(|mark| mark.tag == tag)?.rect;
        Some(
            (layer.quads.iter())
                .filter(|quad| {
                    let [x, y, w, h] = quad.rect;
                    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
                    cx >= left && cx <= left + width && cy >= top && cy <= top + height
                })
                .filter(|quad| {
                    greys
                        .iter()
                        .any(|grey| (0..3).all(|at| (quad.color[at] - grey[at]).abs() < 1e-3))
                })
                .count(),
        )
    };
    let back = if screen == pad_menu::BINDINGS {
        "BTN_Cancel"
    } else {
        "BTN_BACK"
    };
    Some(grey_in(tag)? > 0 && grey_in(back)? == 0)
}

/// The row placed every way (`pad_presets::FootWidths`), whichever the
/// game uses, so that the other does not rot: at the three sizes, with
/// three, four and five buttons of the widths their words want, both keep
/// inside the frame with even margins and even gaps; `Equal` makes them
/// one width, and `Natural` gives each the width it wants where there is
/// room, else shrinks the wider ones first, never below the others.
pub(super) fn foot_both_ways() -> Vec<Check> {
    use pad_presets::FootWidths;
    let mut seen = Vec::new();
    let mut ok = true;
    for (size, [left, width, back, _]) in SIZES {
        let gap = pad_presets::foot_gap(back);
        let wide = |tenths: i32| back * tenths / 10;
        let rows: [(&str, Vec<(&'static str, i32)>); 4] = [
            (
                "preset active",
                vec![("APPLY", wide(15)), ("DEFAULT", wide(10))],
            ),
            (
                "modified",
                vec![
                    ("APPLY", wide(21)),
                    ("DEFAULT", wide(10)),
                    ("UNDO", wide(18)),
                ],
            ),
            (
                "custom with edits",
                vec![
                    ("APPLY", wide(10)),
                    ("NEW", wide(14)),
                    ("DEFAULT", wide(10)),
                    ("UNDO", wide(18)),
                ],
            ),
            ("empty slot", vec![("APPLY", wide(30) + 2 * gap)]),
        ];
        for (state, wanted) in rows {
            // The first after Back the main action, and Save as new beside
            // it as much.
            let wanted: Vec<(&'static str, i32, i32)> = (wanted.iter().enumerate())
                .map(|(at, &(tag, width))| {
                    let weight = if at == 0 || tag == "NEW" {
                        pad_presets::MAIN_WEIGHT
                    } else {
                        pad_presets::PLAIN_WEIGHT
                    };
                    (tag, width, weight)
                })
                .collect();
            for widths in [FootWidths::Equal, FootWidths::Natural, FootWidths::Weighted] {
                let placed = pad_presets::place_foot_as(
                    widths,
                    [left, left + width],
                    ("BACK", back),
                    &wanted,
                    gap,
                );
                let (Some(first), Some(last)) = (placed.first(), placed.last()) else {
                    ok = false;
                    continue;
                };
                let margins = (first.1 - left, left + width - (last.1 + last.2));
                let gaps: Vec<i32> = placed
                    .windows(2)
                    .map(|pair| pair[1].1 - (pair[0].1 + pair[0].2))
                    .collect();
                let spread = |values: &[i32]| {
                    values
                        .iter()
                        .max()
                        .zip(values.iter().min())
                        .is_none_or(|(a, b)| a - b <= 1)
                };
                let sizes: Vec<i32> = placed.iter().map(|button| button.2).collect();
                let shaped = match widths {
                    FootWidths::Equal => spread(&sizes),
                    FootWidths::Weighted => weighted(
                        &sizes,
                        wanted
                            .iter()
                            .filter(|(_, _, weight)| *weight == pad_presets::MAIN_WEIGHT)
                            .count(),
                    ),
                    FootWidths::Natural => {
                        let wants: Vec<i32> = std::iter::once(back)
                            .chain(wanted.iter().map(|(_, w, _)| *w))
                            .collect();
                        let fits =
                            wants.iter().sum::<i32>() + gap * (wants.len() as i32 + 1) <= width;
                        if fits {
                            sizes == wants
                        } else {
                            // Shrunk, the wider never below the plain ones.
                            sizes.iter().zip(&wants).all(|(size, want)| size <= want)
                                && sizes.iter().all(|size| *size >= sizes[0].min(back) - 1)
                        }
                    }
                };
                let good = margins.0 >= 0
                    && margins.1 >= 0
                    && (margins.0 - margins.1).abs() <= 1
                    && spread(&gaps)
                    && gaps.iter().all(|gap| *gap > 0)
                    && shaped;
                ok &= good;
                if !good {
                    seen.push(format!("{size} {state} {widths:?}: {placed:?}"));
                }
            }
        }
    }
    let shown = if seen.is_empty() {
        format!(
            "both ways placed well; the game uses {:?}",
            pad_presets::FOOT_WIDTHS
        )
    } else {
        seen.join("; ")
    };
    vec![check("pad_foot_both_ways", verdict(ok, shown))]
}

/// Whether a row's widths (Back's first, then its `mains` save buttons:
/// Apply or Save, and Save as new beside Save) are as
/// `FootWidths::Weighted` makes them: each save button `MAIN_WEIGHT` times
/// as wide as the others within a pixel, the save buttons one width and
/// the others one width, each within a pixel.
fn weighted(sizes: &[i32], mains: usize) -> bool {
    let Some(&back) = sizes.first() else {
        return false;
    };
    let Some(saves) = sizes.get(1..=mains) else {
        return sizes.len() == 1;
    };
    let others: Vec<i32> = std::iter::once(back)
        .chain(sizes[mains + 1..].iter().copied())
        .collect();
    let even = |values: &[i32]| {
        (values.iter().max())
            .zip(values.iter().min())
            .is_some_and(|(most, least)| most - least <= 1)
    };
    even(&others)
        && even(saves)
        && saves.iter().all(|main| {
            (main * pad_presets::PLAIN_WEIGHT - back * pad_presets::MAIN_WEIGHT).abs()
                <= pad_presets::PLAIN_WEIGHT
        })
}

/// How many save buttons a row as drawn has (`weighted`): Apply or Save,
/// and Save as new where it shows beside Save, in any of its words (as the
/// one save, after Back, it is the main action alone).
fn saves_in(row: &[(String, bool, i32, i32)]) -> usize {
    1 + usize::from(row.iter().skip(2).any(|(words, ..)| {
        ["Save as new preset", "Save as new", "Save new", "As new"].contains(&words.as_str())
    }))
}

/// Mouse and Keyboard's page as it opens, on the keys' and the mouse's
/// defaults, and with the keyboard's Jump moved to J (an edit not yet
/// saved), with the defaults known.
fn kbm_views() -> (ViewModel, ViewModel) {
    let row = |action: &str, label: &str, key: &str| crate::vm::KeyRow {
        action: action.into(),
        label: label.into(),
        key: key.into(),
        movement: false,
        shares: Vec::new(),
        ..Default::default()
    };
    let rows = vec![
        row("forward", "Forward", "KeyW"),
        row("jump", "Jump", "Space"),
    ];
    let mouse = [("mouse.sensitivity", "0.50"), ("camera.invert", "false")];
    let base = ViewModel {
        keys: rows.clone(),
        key_defaults: rows,
        mouse_defaults: (mouse.iter())
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect(),
        settings: (mouse.iter())
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect(),
        pad_playing: true,
        ..ViewModel::default()
    };
    let mut changed = base.clone();
    changed.keys[1].key = "KeyJ".into();
    (base, changed)
}

/// The assets for Mouse and Keyboard: the controller tabs' with its own
/// layout, sized as the game has it at `geometry` (`sized`).
fn kbm_assets(geometry: [i32; 4]) -> Result<Fake, String> {
    let mut assets = Fake::new();
    layouts(&mut assets)?;
    assets
        .layouts
        .insert(KBM_LAYOUT, super::menus::mouse_keyboard_layout());
    sized(&mut assets, geometry);
    Ok(assets)
}

const KBM_LAYOUT: &str = "kjk:mouse_keyboard";
/// Mouse and Keyboard's row, left to right.
const KBM_ROW: [&str; 4] = ["BTN_Cancel", "BTN_Accept", "BTN_Default", "BTN_Discard"];

/// Each of Mouse and Keyboard's buttons as it reads: its words and
/// whether it is greyed (and does nothing).
fn kbm_buttons_of(stack: &Stack, vm: &ViewModel) -> Vec<(String, bool)> {
    KBM_ROW
        .iter()
        .map(|tag| {
            let state = stack
                .state_of(tag, vm)
                .unwrap_or_else(crate::paint::ControlState::default);
            (
                state
                    .text
                    .map(|text| String::from_utf8_lossy(&text).into_owned())
                    .unwrap_or_else(String::new),
                state.disabled && state.look.greyed && !state.hidden,
            )
        })
        .collect()
}

/// Mouse and Keyboard's row reads as the controller's: Back, Save,
/// Default and Discard changes. With no edits Save and Discard changes
/// are greyed; Default is greyed where the shown tab is at its defaults
/// already (the keys on Bindings, the mouse's settings on Settings); B's
/// hint says Back, and Y's is the hold that discards, with edits only.
pub(super) fn kbm_buttons() -> Vec<Check> {
    use crate::screens::key_mapping::{MOUSE, NAME};
    let mut assets = match kbm_assets(SIZES[2].1) {
        Ok(assets) => assets,
        Err(why) => return vec![check("kbm_buttons", Err(why))],
    };
    let (base, changed) = kbm_views();
    let grey = |words: &str, greyed: bool| (words.to_string(), greyed);
    let mut seen = Vec::new();
    let mut ok = true;
    type Buttons = Vec<(String, bool)>;
    let want =
        |ok: &mut bool, seen: &mut Vec<String>, what: &str, got: Buttons, wanted: Buttons| {
            let good = got == wanted;
            *ok &= good;
            seen.push(format!(
                "{what}: {got:?}{}",
                if good { "" } else { " (wrong)" }
            ));
        };
    // Bindings, at the defaults, then with Jump moved.
    let mut stack = open_screen(NAME, &base, &mut assets);
    want(
        &mut ok,
        &mut seen,
        "bindings, no edits",
        kbm_buttons_of(&stack, &base),
        vec![
            grey("Back", false),
            grey("Save", true),
            grey("Default", true),
            grey("Discard changes", true),
        ],
    );
    let hint_words = |stack: &Stack, vm: &ViewModel, assets: &mut Fake| {
        stack
            .hints(assets, vm)
            .into_iter()
            .map(|hint| {
                format!(
                    "{}={}",
                    hint.buttons.join("+"),
                    String::from_utf8_lossy(&hint.words)
                )
            })
            .collect::<Vec<_>>()
    };
    let calm = hint_words(&stack, &base, &mut assets);
    stack.step(&mut assets, &changed, &keys(&[]));
    want(
        &mut ok,
        &mut seen,
        "bindings, an edit",
        kbm_buttons_of(&stack, &changed),
        vec![
            grey("Back", false),
            grey("Save", false),
            grey("Default", false),
            grey("Discard changes", false),
        ],
    );
    let edited = hint_words(&stack, &changed, &mut assets);
    let hints_good = calm.iter().any(|hint| hint.ends_with("=Back"))
        && !calm
            .iter()
            .any(|hint| hint.contains("Cancel") || hint.contains("Discard"))
        && edited
            .iter()
            .any(|hint| hint == "North=Hold: Discard changes");
    ok &= hints_good;
    seen.push(format!("hints {calm:?} then {edited:?}"));
    // Opened on an edit that is not the default, then put back by hand to
    // the default: still an edit to save, with nothing for Default.
    let mut stack = open_screen(NAME, &changed, &mut assets);
    stack.step(&mut assets, &base, &keys(&[]));
    want(
        &mut ok,
        &mut seen,
        "bindings, edited to the default",
        kbm_buttons_of(&stack, &base),
        vec![
            grey("Back", false),
            grey("Save", false),
            grey("Default", true),
            grey("Discard changes", false),
        ],
    );
    // Settings: Default for the mouse's settings alone.
    let stack = open_screen(MOUSE, &changed, &mut assets);
    want(
        &mut ok,
        &mut seen,
        "settings, keys off their defaults",
        kbm_buttons_of(&stack, &changed),
        vec![
            grey("Back", false),
            grey("Save", true),
            grey("Default", true),
            grey("Discard changes", true),
        ],
    );
    let mut quick = base.clone();
    quick
        .settings
        .insert("mouse.sensitivity".into(), "0.80".into());
    let mut stack = open_screen(MOUSE, &base, &mut assets);
    stack.step(&mut assets, &quick, &keys(&[]));
    want(
        &mut ok,
        &mut seen,
        "settings, sensitivity changed",
        kbm_buttons_of(&stack, &quick),
        vec![
            grey("Back", false),
            grey("Save", false),
            grey("Default", false),
            grey("Discard changes", false),
        ],
    );
    // A press on a greyed button does nothing.
    let mut stack = open_screen(NAME, &base, &mut assets);
    let mut pressed = Vec::new();
    for tag in ["BTN_Accept", "BTN_Default", "BTN_Discard"] {
        stack.press(tag);
        pressed.extend(stack.step(&mut assets, &base, &keys(&[])).intents);
    }
    let quiet = pressed.is_empty() && top(&stack) == NAME;
    ok &= quiet;
    seen.push(format!("greyed presses {pressed:?}"));
    vec![check("kbm_buttons", verdict(ok, seen.join("; ")))]
}

/// Back on Mouse and Keyboard with edits not yet saved asks "You have
/// unsaved changes. Save them?" with Save, Discard changes and Cancel, the
/// focus on Cancel; Down from Cancel and Up from Save go nowhere. Save
/// keeps the edits and leaves, Discard changes puts back what the page
/// had and leaves, Cancel stays. With none Back leaves at once.
pub(super) fn kbm_leave() -> Vec<Check> {
    use crate::screens::key_mapping::{DISCARD, KEYS_SAVED, NAME};
    let mut assets = match kbm_assets(SIZES[2].1) {
        Ok(assets) => assets,
        Err(why) => return vec![check("kbm_leave_question", Err(why))],
    };
    let (base, changed) = kbm_views();
    let mut seen = Vec::new();
    let mut ok = true;
    // No edits: Back closes.
    let mut stack = open_screen(NAME, &base, &mut assets);
    stack.step(&mut assets, &base, &keys(&[Key::Back]));
    let plain = stack.top().is_none();
    ok &= plain;
    seen.push(format!("no edits, Back leaves {plain}"));
    let asked = |assets: &mut Fake| {
        let mut stack = open_screen(NAME, &base, assets);
        stack.step(assets, &changed, &keys(&[]));
        stack.step(assets, &changed, &keys(&[Key::Back]));
        stack.step(assets, &changed, &keys(&[]));
        stack
    };
    let mut stack = asked(&mut assets);
    let listing: Vec<String> = (stack.state_of("LB_MESSAGE", &changed))
        .and_then(|state| state.list)
        .map(|list| {
            (list.rows.iter())
                .map(|row| String::from_utf8_lossy(&row.text).into_owned())
                .collect()
        })
        .unwrap_or_else(Vec::new);
    let cancel = (stack.state_of("BTN_CANCEL", &changed))
        .and_then(|state| state.text)
        .map(|text| String::from_utf8_lossy(&text).into_owned());
    let focus = stack.focused().map(str::to_string);
    stack.step(&mut assets, &changed, &keys(&[Key::Down]));
    let after_down = stack.focused().map(str::to_string);
    let question = top(&stack) == DISCARD
        && listing
            == [
                "You have unsaved changes. Save them?",
                "Save",
                "Discard changes",
            ]
        && cancel.as_deref() == Some("Cancel")
        && focus.as_deref() == Some("BTN_CANCEL")
        && after_down.as_deref() == Some("BTN_CANCEL");
    ok &= question;
    seen.push(format!(
        "asked {:?} {listing:?}, {cancel:?}, focus {focus:?}, after Down {after_down:?}",
        top(&stack)
    ));
    // Up from Save, the first answer, stays on it.
    let mut stack = asked(&mut assets);
    let mut ups = Vec::new();
    for _ in 0..4 {
        stack.step(&mut assets, &changed, &keys(&[Key::Up]));
        ups.push(stack.focused().map(str::to_string));
    }
    let no_wrap = ups.last() == ups.get(ups.len() - 2)
        && !ups.iter().any(|up| up.as_deref() == Some("BTN_CANCEL"));
    ok &= no_wrap;
    seen.push(format!("Up and Up: {ups:?}"));
    // The answers.
    let answer = |row: Option<usize>, assets: &mut Fake| {
        let mut stack = asked(assets);
        match row {
            Some(row) => stack.click_row("LB_MESSAGE", row),
            None => {
                stack.press("BTN_CANCEL");
            }
        }
        let sets = sets(&stack.step(assets, &changed, &keys(&[])).intents);
        stack.step(assets, &changed, &keys(&[]));
        (sets, stack.top().map(|id| id.0))
    };
    let save = answer(Some(1), &mut assets);
    let discard = answer(Some(2), &mut assets);
    let stay = answer(None, &mut assets);
    let answers = save == (vec![(KEYS_SAVED.to_string(), String::new())], None)
        && discard.1.is_none()
        && discard
            .0
            .contains(&("key.jump".to_string(), "Space".to_string()))
        && stay == (Vec::new(), Some(NAME));
    ok &= answers;
    seen.push(format!(
        "Save {save:?}; Discard {discard:?}; Cancel {stay:?}"
    ));
    vec![check("kbm_leave_question", verdict(ok, seen.join("; ")))]
}

/// Mouse and Keyboard's Save keeps the edits and stays: the save noted
/// (`KEYS_SAVED`), Save and Discard changes greyed again and the row no
/// longer gold, "Saved." at the hint bar's left and Save lit a moment.
/// Discard changes, and a hold of the pad's Y, ask first; Yes puts back
/// what the page had and stays. The rows changed and not yet saved are
/// gold, those off the defaults in the presets' colour.
pub(super) fn kbm_save_discard() -> Vec<Check> {
    use crate::screens::key_mapping::{KEYS_SAVED, NAME};
    use crate::vm::PadSaved;
    let mut assets = match kbm_assets(SIZES[2].1) {
        Ok(assets) => assets,
        Err(why) => return vec![check("kbm_save_discard", Err(why))],
    };
    let (base, changed) = kbm_views();
    let mut seen = Vec::new();
    let mut ok = true;
    let tints = |stack: &Stack, vm: &ViewModel| -> Vec<Option<[f32; 3]>> {
        (stack.state_of("LST_EventList", vm))
            .and_then(|state| state.list)
            .map(|list| list.rows.iter().map(|row| row.tint).collect())
            .unwrap_or_else(Vec::new)
    };
    let gold = Some(crate::paint::accent());
    let mint = Some(pad_presets::preset_tint(&changed));
    // Edited: Jump's row gold.
    let mut stack = open_screen(NAME, &base, &mut assets);
    stack.step(&mut assets, &changed, &keys(&[]));
    let edited = tints(&stack, &changed);
    let edited_good =
        edited.contains(&gold) && edited.iter().filter(|tint| **tint == gold).count() == 1;
    ok &= edited_good;
    seen.push(format!("edited tints {edited:?}"));
    // Save: noted, and the page stays.
    stack.press("BTN_Accept");
    let saved = stack.step(&mut assets, &changed, &keys(&[])).intents;
    let mut noted = changed.clone();
    noted.pad_saved = Some((1, PadSaved::Keys, String::new()));
    stack.step(&mut assets, &noted, &keys(&[]));
    let note = stack
        .hint_note()
        .map(|(words, _)| String::from_utf8_lossy(&words).into_owned());
    let lit = stack
        .state_of("BTN_Accept", &noted)
        .is_some_and(|state| state.focused && !state.look.greyed);
    let after = kbm_buttons_of(&stack, &noted);
    let after_tints = tints(&stack, &noted);
    let save_good = sets(&saved) == [(KEYS_SAVED.to_string(), String::new())]
        && top(&stack) == NAME
        && note.as_deref() == Some("Saved.")
        && lit
        && after[3].1
        && !after_tints.contains(&gold)
        && after_tints.contains(&mint);
    ok &= save_good;
    seen.push(format!(
        "Save {:?}, note {note:?}, lit {lit}, then {after:?}, tints {after_tints:?}",
        sets(&saved)
    ));
    // The light goes out; Save greyed.
    for _ in 0..10 {
        stack.step(
            &mut assets,
            &noted,
            &crate::input::UiInput {
                dt: 0.1,
                ..keys(&[])
            },
        );
    }
    let out = kbm_buttons_of(&stack, &noted);
    ok &= out[1].1;
    seen.push(format!("later {out:?}"));
    // Discard changes asks first; Yes puts Jump back and stays.
    let mut stack = open_screen(NAME, &base, &mut assets);
    stack.step(&mut assets, &changed, &keys(&[]));
    stack.press("BTN_Discard");
    stack.step(&mut assets, &changed, &keys(&[]));
    stack.step(&mut assets, &changed, &keys(&[]));
    let asked = top(&stack);
    let question = (stack.state_of("LB_MESSAGE", &changed))
        .and_then(|state| state.list)
        .and_then(|list| list.rows.first().cloned())
        .map(|row| String::from_utf8_lossy(&row.text).into_owned());
    let focus = stack.focused().map(str::to_string);
    stack.press("BTN_OK");
    let put_back = sets(&stack.step(&mut assets, &changed, &keys(&[])).intents);
    stack.step(&mut assets, &base, &keys(&[]));
    let discard_good = asked == pad_presets::CONFIRM
        && focus.as_deref() == Some("BTN_CANCEL")
        && put_back.contains(&("key.jump".to_string(), "Space".to_string()))
        && top(&stack) == NAME
        && kbm_buttons_of(&stack, &base)[1].1;
    ok &= discard_good;
    seen.push(format!(
        "Discard asks {asked} {question:?} (focus {focus:?}), Yes sets {put_back:?}, then {}",
        top(&stack)
    ));
    // A hold of Y two seconds asks the same.
    let mut stack = open_screen(NAME, &base, &mut assets);
    stack.step(&mut assets, &changed, &keys(&[]));
    let ring = {
        let frame = |names: &[&str], dt: f32| crate::input::UiInput {
            dt,
            ..super::pad_sections::raw(names)
        };
        stack.step(&mut assets, &changed, &frame(&[pad_menu::Y_DOWN], 0.016));
        stack.step(&mut assets, &changed, &frame(&[], 0.5));
        stack.held()
    };
    held_for(&mut stack, &changed, &mut assets, 2.2, false);
    let held = top(&stack);
    let hold_good = held == pad_presets::CONFIRM && ring.is_some_and(|ring| ring > 0.0);
    ok &= hold_good;
    seen.push(format!("hold rings {ring:?}, asks {held}"));
    // Y on no edits does nothing (it pressed Default).
    let mut stack = open_screen(NAME, &changed, &mut assets);
    let tapped = stack
        .step(&mut assets, &changed, &keys(&[Key::Second]))
        .intents;
    ok &= tapped.is_empty();
    seen.push(format!("Y tap {tapped:?}"));
    vec![check("kbm_save_discard", verdict(ok, seen.join("; ")))]
}

/// Mouse and Keyboard's row stands as the controller tabs' do
/// (`even`): inside the list's frame with even margins and gaps, Save the
/// main action, at 800x600, 1024x768 and 1080p, on both tabs alike and
/// with or without edits.
pub(super) fn kbm_row_even() -> Vec<Check> {
    use crate::screens::key_mapping::{MOUSE, NAME};
    let (base, changed) = kbm_views();
    let mut seen = Vec::new();
    let mut ok = true;
    for (size, geometry) in SIZES {
        let mut assets = match kbm_assets(geometry) {
            Ok(assets) => assets,
            Err(why) => return vec![check("kbm_row_even", Err(why))],
        };
        let mut places = Vec::new();
        for (screen, vm) in [(NAME, &base), (NAME, &changed), (MOUSE, &base)] {
            let stack = open_screen(screen, vm, &mut assets);
            let row = foot_of(
                &stack,
                vm,
                &mut assets,
                "LST_EventList",
                &KBM_ROW,
                crate::paint::Palette::k1(),
            );
            let (good, left, right) = row.as_ref().map_or((false, 0, 0), even);
            let four = row.as_ref().is_some_and(|(row, _)| row.len() == 4);
            ok &= good && four;
            places.push(row.as_ref().map(|(row, _)| {
                row.iter()
                    .map(|button| (button.2, button.3))
                    .collect::<Vec<_>>()
            }));
            seen.push(format!(
                "{size} {screen}: {left}/{right} {:?}",
                row.as_ref().map(|(row, _)| row
                    .iter()
                    .map(|button| (button.0.clone(), button.3))
                    .collect::<Vec<_>>())
            ));
        }
        let alike = places.windows(2).all(|pair| pair[0] == pair[1]);
        ok &= alike;
    }
    vec![check("kbm_row_even", verdict(ok, seen.join("; ")))]
}

/// Where the row is short of room the save buttons give up weight, both
/// alike, just enough for every other button's words to fit whole
/// (`pad_presets::fit_foot`), and keep `MAIN_WEIGHT` elsewhere: with words
/// as wide as the game's, at 1080p and 1024x768 the saves are one and a
/// half times as wide as the rest, and at 800x600 the five-button row
/// (Save and Save as new) has its saves equal and wider than the rest,
/// with "Default" and "Discard" whole, not cut. Both tabs alike.
pub(super) fn foot_fits() -> Vec<Check> {
    let mut seen = Vec::new();
    let mut ok = true;
    let states = foot_states();
    for (size, geometry) in SIZES {
        let mut fake = Fake::new();
        if let Err(why) = layouts(&mut fake) {
            return vec![check("pad_foot_fits", Err(why))];
        }
        // Letters about as wide as the game's at its smallest window, so
        // that "Default" does not fit a plain button at 800x600 under one
        // and a half.
        fake.font = super::pad_settings::font(0.733);
        sized(&mut fake, geometry);
        for name in ["kjk:pad_presets", "optkeymapping"] {
            if let Some(gui) = fake.layouts.get_mut(name) {
                for control in &mut gui.controls {
                    if control.tag.starts_with("BTN_") {
                        control.text = super::paint::button("", [0, 0, 1, 1], b"").text;
                    }
                }
            }
        }
        for (state, vm) in &states {
            let mut rows = Vec::new();
            for (screen, frame, tags) in [
                (pad_presets::NAME, "LBL_BOX", FOOT_PAIRS.map(|(tag, _)| tag)),
                (
                    pad_menu::BINDINGS,
                    "LST_EventList",
                    FOOT_PAIRS.map(|(_, tag)| tag),
                ),
            ] {
                let stack = open_screen(screen, vm, &mut fake);
                rows.push(foot_of(
                    &stack,
                    vm,
                    &mut fake,
                    frame,
                    &tags,
                    crate::paint::Palette::k1(),
                ));
            }
            let places = |row: &Option<Row5>| {
                row.as_ref()
                    .map(|(row, _)| row.iter().map(|b| (b.2, b.3)).collect::<Vec<_>>())
            };
            let alike = places(&rows[0]) == places(&rows[1]);
            let Some((row, frame)) = rows[0].clone() else {
                ok = false;
                seen.push(format!("{size} {state}: no row"));
                continue;
            };
            let widths: Vec<i32> = row.iter().map(|button| button.3).collect();
            let mains = saves_in(&row);
            let words: Vec<String> = row.iter().map(|button| button.0.clone()).collect();
            let cut = words.iter().any(|words| words.ends_with('.'))
                || words.iter().any(|words| words == "Defaul");
            let left = row.first().map_or(0, |button| button.2);
            let right = row
                .last()
                .map_or(0, |button| frame.width - (button.2 + button.3));
            let gaps: Vec<i32> = row
                .windows(2)
                .map(|pair| pair[1].2 - (pair[0].2 + pair[0].3))
                .collect();
            let spread = |values: &[i32]| {
                (values.iter().max())
                    .zip(values.iter().min())
                    .is_none_or(|(most, least)| most - least <= 1)
            };
            let saves = &widths[1..=mains.min(widths.len() - 1)];
            let others: Vec<i32> = std::iter::once(widths[0])
                .chain(widths.iter().skip(mains + 1).copied())
                .collect();
            let shaped = if size == "800x600" && *state == "custom with edits" {
                spread(saves)
                    && spread(&others)
                    && saves.iter().all(|save| *save > others[0])
                    && words.contains(&"Default".to_string())
                    && words.contains(&"Discard".to_string())
            } else if size == "800x600" {
                // Less room: the saves lowered alike where they must be,
                // never below the rest.
                spread(saves) && spread(&others) && saves.iter().all(|save| *save >= others[0])
            } else {
                weighted(&widths, mains)
            };
            let good = alike && shaped && !cut && (left - right).abs() <= 1 && spread(&gaps);
            ok &= good;
            seen.push(format!(
                "{size} {state}{}: {:?}",
                if good { "" } else { " (wrong)" },
                words.iter().zip(&widths).collect::<Vec<_>>()
            ));
        }
    }
    vec![check("pad_foot_fits", verdict(ok, seen.join("; ")))]
}

/// "Save as new preset", the button that saves edits as a new preset, with
/// its shorter words "Save as new", "Save new" and "As new" in turn: on
/// both tabs, beside Save and as a built-in preset's one save, and A's
/// hint on it names it whole ("Save as new preset") where the bar has
/// room, as the unsaved question's answer does.
pub(super) fn save_new_words() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_save_new_words", Err(why))];
    }
    sized(&mut assets, SIZES[2].1);
    let states = foot_states();
    let mut seen = Vec::new();
    let mut ok = true;
    for (state, button) in [
        ("custom with edits", ("BTN_SAVENEW", "BTN_SaveNew")),
        ("built-in with edits", ("BTN_APPLY", "BTN_Accept")),
    ] {
        let Some((_, vm)) = states.iter().find(|(name, _)| *name == state) else {
            continue;
        };
        let mut vm = vm.clone();
        vm.pad_playing = true;
        for (screen, tag) in [
            (pad_presets::NAME, button.0),
            (pad_menu::BINDINGS, button.1),
        ] {
            let mut stack = open_screen(screen, &vm, &mut assets);
            let state_of = stack
                .state_of(tag, &vm)
                .unwrap_or_else(crate::paint::ControlState::default);
            let words = state_of
                .text
                .map(|text| String::from_utf8_lossy(&text).into_owned());
            let shorter: Vec<String> = (state_of.shorter.iter())
                .map(|words| String::from_utf8_lossy(words).into_owned())
                .collect();
            // The pad walks down to the bottom row, then along it.
            for _ in 0..40 {
                let now = stack.focused().unwrap_or("").to_string();
                if now == tag {
                    break;
                }
                let key = if now.starts_with("BTN_") {
                    Key::Right
                } else {
                    Key::Down
                };
                stack.step(&mut assets, &vm, &keys(&[key]));
            }
            let focus = stack.focused().map(str::to_string);
            let hint = (stack.hints(&mut assets, &vm).into_iter())
                .find(|hint| hint.buttons == ["South"])
                .map(|hint| String::from_utf8_lossy(&hint.words).into_owned());
            let good = words.as_deref() == Some("Save as new preset")
                && shorter == ["Save as new", "Save new", "As new"]
                && focus.as_deref() == Some(tag)
                && hint.as_deref() == Some("Save as new preset");
            ok &= good;
            seen.push(format!(
                "{state} {screen} {tag}{}: {words:?} {shorter:?}, focus {focus:?}, A {hint:?}",
                if good { "" } else { " (wrong)" }
            ));
        }
    }
    vec![check("pad_save_new_words", verdict(ok, seen.join("; ")))]
}
