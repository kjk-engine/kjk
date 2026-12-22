//! The controller's "With guns" bindings on the controller menu: the
//! switch, the Bindings list's two views, the picker's "Same as all
//! weapons" and the drawing's "With guns" lines.

use super::menus::keys;
use super::pad_presets::{layouts, row, set, top, view};
use super::pad_sections::verdict;
use super::paint::Fake;
use super::{Check, check};
use crate::input::{Key, UiInput};
use crate::screen::Stack;
use crate::screens::key_mapping::{GUN_VIEW, SAME_AS_ALL, gun_tint};
use crate::screens::{pad_menu, pad_presets};
use crate::vm::{KeyRow, ViewModel};

/// `row` with its "With guns" binding: `gun` its override (None: none),
/// `gun_key` its binding with a gun where that is another.
fn gunned(mut row: KeyRow, gun: Option<&str>, gun_key: Option<&str>) -> KeyRow {
    row.gun = gun.map(str::to_string);
    row.gun_key = gun_key.map(str::to_string);
    row
}

/// A view as `view` gives it, and the alternate attack and Aim on LT as
/// the defaults have them: with a gun, LT aims (Aim's override) and the
/// alternate attack has nothing (its LT taken). Slot 1 (LB + A) is on Y
/// with a gun, and Saber style on RB, which Kick then has not. With `gun_view`, the "With guns" view.
pub(super) fn gun_view(gun_view: bool) -> ViewModel {
    let mut vm = view("default");
    let add = |rows: &mut Vec<KeyRow>| {
        for row in rows.iter_mut() {
            match row.action.as_str() {
                "bar_1" => {
                    row.gun = Some("North".to_string());
                    row.gun_key = Some("LB+South,North".to_string());
                }
                // Saber style on RB with a gun, which Kick then has not.
                "saber_style" => {
                    row.gun = Some("RightTrigger".to_string());
                    row.gun_key = Some("DPadDown,RightTrigger".to_string());
                }
                "kick" => row.gun_key = Some(String::new()),
                _ => {}
            }
        }
        rows.push(gunned(
            row("alt_attack", "Alternate attack", "LeftTrigger2"),
            None,
            Some(""),
        ));
        rows.push(gunned(
            row("aim", "Aim", "LeftTrigger2"),
            Some("LeftTrigger2"),
            None,
        ));
    };
    add(&mut vm.pad_keys);
    for (_, rows) in &mut vm.pad_presets {
        add(rows);
    }
    vm.gun_view = gun_view;
    vm
}

/// One frame with the presses by name `raw`.
fn raw(names: &[&str]) -> UiInput {
    UiInput {
        raw: names.iter().map(|name| name.to_string()).collect(),
        ..keys(&[])
    }
}

/// The stack with `screen` open on `vm`, two frames taken.
fn opened(screen: &str, vm: &ViewModel, assets: &mut Fake) -> Stack {
    let mut stack = Stack::new(crate::screens::open);
    stack.open(screen, vm);
    stack.step(assets, vm, &keys(&[]));
    stack.step(assets, vm, &keys(&[]));
    stack
}

/// The Layout tab with LT's panel open and its Tap row's picker.
fn lt_picker(vm: &ViewModel, assets: &mut Fake) -> Stack {
    let mut stack = opened(pad_presets::NAME, vm, assets);
    stack.press("BTN_PAD_LeftTrigger2");
    stack.step(assets, vm, &keys(&[]));
    stack.step(assets, vm, &keys(&[]));
    stack.click_row(pad_presets::SLOTS, 0);
    stack.step(assets, vm, &keys(&[]));
    stack.step(assets, vm, &keys(&[]));
    stack
}

/// The switch to the "With guns" view (`key_mapping::GunSwitch`):
/// - X on the Bindings tab sets it, and again clears it.
/// - X in the Layout tab's picker sets it, and so does Tab.
/// - X on the Layout tab's page does not (it is Delete there).
/// - While a binding waits for its button, X binds: on the "With guns"
///   view, the action's "With guns" binding.
pub(super) fn switch() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_gun_switch", Err(why))];
    }
    let switched = |sets: &[(String, String)]| {
        sets.iter()
            .find(|(key, _)| key == GUN_VIEW)
            .map(|(_, value)| value.clone())
    };
    let mut seen = Vec::new();
    let mut ok = true;
    for (on, want) in [(false, "true"), (true, "false")] {
        let vm = gun_view(on);
        let mut stack = opened(pad_menu::BINDINGS, &vm, &mut assets);
        let got = switched(&set(&stack
            .step(&mut assets, &vm, &keys(&[Key::Primary]))
            .intents));
        ok &= got.as_deref() == Some(want);
        seen.push(format!("Bindings X from {on}: {got:?}"));
    }
    let vm = gun_view(false);
    let mut stack = opened(pad_presets::NAME, &vm, &mut assets);
    let page = switched(&set(&stack
        .step(&mut assets, &vm, &keys(&[Key::Primary]))
        .intents));
    ok &= page.is_none();
    seen.push(format!("Layout page X: {page:?}"));
    let mut stack = lt_picker(&vm, &mut assets);
    let picker = switched(&set(&stack
        .step(&mut assets, &vm, &keys(&[Key::Primary]))
        .intents));
    let tab = switched(&set(&stack.step(&mut assets, &vm, &raw(&["Tab"])).intents));
    ok &= picker.as_deref() == Some("true") && tab.as_deref() == Some("true");
    seen.push(format!("picker X: {picker:?}, Tab: {tab:?}"));
    // The key entry from the "With guns" view, for Jump: X binds it.
    let vm = gun_view(true);
    let mut stack = opened(pad_menu::BINDINGS, &vm, &mut assets);
    let mut entry = false;
    for _ in 0..40 {
        if top(&stack) == "key_entry" {
            entry = true;
            break;
        }
        let row = stack
            .state_of("LST_EventList", &vm)
            .and_then(|state| state.list)
            .and_then(|list| {
                list.rows
                    .iter()
                    .position(|row| String::from_utf8_lossy(&row.text) == "Jump")
            });
        let Some(row) = row else { break };
        stack.click_row("LST_EventList", row);
        stack.step(&mut assets, &vm, &keys(&[]));
        // Jump's A is from All weapons, set there: "+ Add" after it adds
        // a gun button.
        if top(&stack) != "key_entry" {
            stack.step(&mut assets, &vm, &keys(&[Key::Right]));
            stack.step(&mut assets, &vm, &keys(&[Key::Activate]));
        }
    }
    let mut bound = Vec::new();
    for frame in [raw(&["Pad:West"]), raw(&["Released:Pad:West"]), keys(&[])] {
        bound.extend(set(&stack.step(&mut assets, &vm, &frame).intents));
    }
    let binds = bound
        .iter()
        .any(|(_, value)| value.contains("pad_gun.jump\tWest") || value == "West");
    let entry_ok = entry && binds && switched(&bound).is_none();
    ok &= entry_ok;
    seen.push(format!("entry {entry}: {bound:?}"));
    vec![check("pad_gun_switch", verdict(ok, seen.join("; ")))]
}

/// The Bindings list's two views:
/// - With all weapons, a row whose binding with a gun is another action's
///   has it in the guns' colour beside its own, "(With guns: Y)", or
///   "(Guns: Y)" where that does not fit; a row the same has nothing, and
///   so has one left with nothing with a gun (never "none").
/// - In the "With guns" view, a row with an override is in the guns'
///   colour, its buttons each in a box (the one from All weapons faded,
///   the gun's in the guns' colour), a row the same is faded, saying
///   "(same as all weapons)",
///   and the alternate attack, which Aim presses with a gun, is faded
///   on Aim's binding, saying "(with Aim)".
/// - Unbinding a row in the "With guns" view clears its override.
pub(super) fn bindings_views() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_gun_bindings", Err(why))];
    }
    let rows_of = |vm: &ViewModel, assets: &mut Fake| {
        let stack = opened(pad_menu::BINDINGS, vm, assets);
        stack
            .state_of("LST_EventList", vm)
            .and_then(|state| state.list)
            .map_or_else(Vec::new, |list| list.rows)
    };
    let find = |rows: &[crate::paint::Row], label: &str| {
        rows.iter()
            .find(|row| String::from_utf8_lossy(&row.text) == label)
            .cloned()
            .unwrap_or_else(crate::paint::Row::default)
    };
    let words = |row: &crate::paint::Row| {
        (row.aside.iter())
            .map(|words| String::from_utf8_lossy(words).into_owned())
            .collect::<Vec<_>>()
    };
    let base = gun_view(false);
    let red = gun_tint(&base);
    let rows = rows_of(&base, &mut assets);
    let alt = find(&rows, "Alternate attack");
    let jump = find(&rows, "Jump");
    let aim = find(&rows, "Aim");
    let slot = find(&rows, "Action bar slot 1");
    let slot_words = words(&slot);
    // Kick, whose RB Saber style takes with a gun: dim, by name; no
    // other row says "taken".
    let rb = crate::screens::key_mapping::chord_name("RightTrigger", &base);
    let dim = crate::screens::key_mapping::taken_words(&rb, "Pistol grip", false);
    let kick = find(&rows, "Kick");
    let taken = |rows: &[crate::paint::Row]| {
        (rows.iter())
            .filter(|row| {
                (row.aside.iter())
                    .any(|words| String::from_utf8_lossy(words).contains(" is Pistol grip"))
            })
            .count()
    };
    // Its button as a picture (`paint::BUTTON_MARK`, `Row::aside_buttons`).
    let mark = char::from(crate::paint::BUTTON_MARK);
    let kick_ok = words(&kick)
        == [
            format!("(With guns: {mark} is Pistol grip)"),
            format!("(Guns: {mark} is Pistol grip)"),
            "(Guns: Pistol grip)".to_string(),
        ]
        && kick.aside_tint.is_some()
        && kick.aside_tint != Some(red)
        && taken(&rows) == 1
        && dim.len() == 3;
    // The longer falls to the shorter where it does not fit, as a small
    // window's row has it.
    let measure = |words: &[u8]| words.len() as f32;
    let small = crate::paint::aside_fits(&dim, dim[2].len() as f32 + 1.0, measure);
    let small_ok = small == Some(&dim[2]);
    let base_ok = slot_words.len() == 2
        && slot_words[0].starts_with("(With guns: also ")
        && slot_words[1].starts_with("(Guns: also ")
        && words(&find(&rows, "Saber style"))
            .first()
            .is_some_and(|words| words.starts_with("(With guns: also "))
        && slot.aside_tint == Some(red)
        && !slot.aside_marked
        && alt.aside.is_empty()
        && jump.aside.is_empty()
        && aim.aside.is_empty()
        && !(rows.iter()).any(|row| {
            (row.aside.iter()).any(|words| String::from_utf8_lossy(words).contains("none"))
        });
    let gun = gun_view(true);
    let rows = rows_of(&gun, &mut assets);
    let alt_gun = find(&rows, "Alternate attack");
    let jump_gun = find(&rows, "Jump");
    let aim_gun = find(&rows, "Aim");
    let kick_gun = find(&rows, "Kick");
    let grip_gun = find(&rows, "Pistol grip");
    let gun_ok = words(&kick_gun) == [format!("({mark} is Pistol grip)")]
        // Its buttons: the one from
        // All weapons faded, the gun's in the guns' colour, no "(also RB)".
        && grip_gun.aside.is_empty()
        && grip_gun.boxes.len() >= 2
        && grip_gun.boxes[0].faded
        && grip_gun.boxes[1].tint == Some(red)
        && !grip_gun.boxes[1].faded
        && kick_gun.aside_tint != Some(red)
        && taken(&rows) == 1
        && alt_gun.look.faded
        && words(&alt_gun) == ["(with Aim)"]
        // Aim's button, faded, as the rows the same as with all weapons
        // show theirs.
        && alt_gun.commas
        && alt_gun.boxes.len() == 1
        && alt_gun.boxes[0].faded
        && alt_gun.boxes[0].badge.is_some()
        && aim_gun.tint == Some(red)
        && jump_gun.look.faded
        && words(&jump_gun).first().map(String::as_str) == Some("(same as all weapons)");
    // The longest form that fits, else the shorter, else none.
    let forms = crate::screens::key_mapping::gun_words("LT");
    let measure = |words: &[u8]| words.len() as f32;
    let fits = [100.0, 12.0, 5.0]
        .map(|room| crate::paint::aside_fits(&forms, room, measure).map(|words| words.len()));
    let fit_ok = fits == [Some(forms[0].len()), Some(forms[1].len()), None];
    // Unbound with a gun is the same as with any weapon.
    let unbind = crate::screens::key_mapping::layer_setting(
        crate::screens::key_mapping::Device::Pad,
        true,
        "aim",
        "",
    );
    let unbind_ok = unbind == ("pad_gun.aim".to_string(), "same".to_string());
    vec![check(
        "pad_gun_bindings",
        verdict(
            base_ok && kick_ok && small_ok && gun_ok && fit_ok && unbind_ok,
            format!(
                "all weapons: kick {:?} {:?} small {small_ok}, slot {slot_words:?} {:?}, alt {:?}, jump {:?}, aim {:?}; with guns: alt {:?}, jump faded {} {:?}, aim {:?}; fits {fits:?}; unbind {unbind:?}",
                words(&kick),
                kick.aside_tint,
                slot.aside_tint,
                words(&alt),
                words(&jump),
                words(&aim),
                words(&alt_gun),
                jump_gun.look.faded,
                words(&jump_gun),
                aim_gun.tint,
            ),
        ),
    )]
}

/// The drawing has a "With guns" line on the buttons whose binding with
/// a gun is another action: LT ("With guns: Aim"), Y (Slot 1) and RB
/// (Saber style). A
/// way of pressing a button left with nothing with a gun has none (A
/// with LB, whose Slot 1 moved), and no line says "None".
pub(super) fn callout_lines() -> Vec<Check> {
    let vm = gun_view(false);
    let callouts = pad_presets::callouts(&vm.pad_keys, &vm.pad_presets[0].1, &vm);
    let lines: Vec<(String, Vec<String>)> = (callouts.iter())
        .filter(|callout| !callout.gun.is_empty())
        .map(|callout| {
            (
                callout.button.clone(),
                (callout.gun.iter())
                    .map(|segment| String::from_utf8_lossy(&segment.words).into_owned())
                    .collect(),
            )
        })
        .collect();
    let on = |button: &str| {
        (lines.iter())
            .find(|(at, _)| at == button)
            .map(|(_, lines)| lines.clone())
    };
    let ok = on("LeftTrigger2") == Some(vec!["With guns: Aim".to_string()])
        && on("North").is_some_and(|lines| lines.len() == 1 && lines[0].starts_with("With guns"))
        && on("South").is_none()
        && on("RightTrigger")
            .is_some_and(|lines| lines.len() == 1 && lines[0].starts_with("With guns"))
        && on("DPadDown").is_none()
        && lines.len() == 3
        && !(lines.iter()).any(|(_, lines)| lines.iter().any(|line| line.contains("None")));
    vec![check(
        "pad_gun_callout_lines",
        verdict(ok, format!("{lines:?}")),
    )]
}

/// The picker in the "With guns" view: its first row is "Same as all
/// weapons", in place of "None" (no row says "None"), its words say what the slot does with a gun now and in
/// Default, and choosing the first row clears Aim's override.
pub(super) fn picker_same() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_gun_picker", Err(why))];
    }
    let vm = gun_view(true);
    let mut stack = lt_picker(&vm, &mut assets);
    let texts: Vec<String> = stack
        .state_of(pad_presets::PICKS, &vm)
        .and_then(|state| state.list)
        .map_or_else(Vec::new, |list| {
            (list.rows.iter())
                .map(|row| String::from_utf8_lossy(&row.text).into_owned())
                .collect()
        });
    let first = texts.first().cloned();
    let no_none = !texts.iter().any(|text| text == "None");
    let note = stack
        .state_of(pad_presets::NOTE, &vm)
        .and_then(|state| state.list)
        .map_or_else(String::new, |list| {
            (list.rows.iter())
                .map(|row| String::from_utf8_lossy(&row.text).into_owned())
                .collect::<Vec<_>>()
                .join(" ")
        });
    stack.click_row(pad_presets::PICKS, 0);
    let sets = set(&stack.step(&mut assets, &vm, &keys(&[])).intents);
    let cleared = sets
        .iter()
        .any(|(_, value)| value.contains("pad_gun.aim\tsame"));
    let ok = first.as_deref() == Some(SAME_AS_ALL)
        && no_none
        && note.starts_with("With guns: Aim. Default: Aim.")
        && cleared;
    vec![check(
        "pad_gun_picker",
        verdict(ok, format!("rows {texts:?}, note {note:?}, sets {sets:?}")),
    )]
}

/// The gun's colour washes the controller's lists in the "With guns" view
/// alone (`key_mapping::gun_wash`): the Bindings list's frame and the
/// Layout tab's picker's panel, at `GUN_WASH`, and neither with all
/// weapons.
pub(super) fn wash() -> Vec<Check> {
    use crate::screens::key_mapping::{GUN_WASH, gun_wash};
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_gun_wash", Err(why))];
    }
    let mut seen = Vec::new();
    let mut ok = true;
    for on in [false, true] {
        let vm = gun_view(on);
        let want = on.then(|| gun_wash(&vm));
        let stack = opened(pad_menu::BINDINGS, &vm, &mut assets);
        let list = stack
            .state_of("LBL_LIST_FRAME", &vm)
            .and_then(|state| state.wash);
        let picker = lt_picker(&vm, &mut assets)
            .state_of(pad_presets::BOX, &vm)
            .and_then(|state| state.wash);
        let rows = stack
            .state_of("LST_EventList", &vm)
            .and_then(|state| state.wash);
        ok &= list == want && picker == want && rows.is_none();
        seen.push(format!(
            "gun view {on}: frame {list:?}, picker {picker:?}, rows {rows:?}"
        ));
    }
    ok &= gun_wash(&gun_view(true))[3] == GUN_WASH;
    vec![check("pad_gun_wash", verdict(ok, seen.join("; ")))]
}

/// Each gun binding of a button is a callout line of its own, with the
/// whole prefix, also where the drawing takes its shorter words
/// (`pad_diagram::shortened`): the right stick's "With guns: Pistol grip"
/// and "With guns, LB: Swap shoulder", and a button with all four ways
/// "With guns:", "With guns, hold:", "With guns, LB:" and "With guns, LB
/// hold:". No line says "Guns, ".
pub(super) fn callout_gun_prefixes() -> Vec<Check> {
    let mut vm = view("default");
    let extra = [
        (
            "saber_style",
            "Saber style",
            "DPadDown",
            "RightThumb",
            "DPadDown,RightThumb",
        ),
        (
            "swap_shoulder",
            "Swap shoulder",
            "LB+DPadDown",
            "LB+RightThumb",
            "LB+DPadDown,LB+RightThumb",
        ),
        ("lock_on", "Lock on", "RightThumb", "", ""),
        ("zoom_in", "Zoom in", "", "DPadLeft", "DPadLeft"),
        ("zoom_out", "Zoom out", "", "DPadLeft:Hold", "DPadLeft:Hold"),
        ("photo_mode", "Photo mode", "", "LB+DPadLeft", "LB+DPadLeft"),
        (
            "hide_interface",
            "Hide interface",
            "",
            "LB+DPadLeft:Hold",
            "LB+DPadLeft:Hold",
        ),
    ];
    let add = |rows: &mut Vec<KeyRow>| {
        // The D-pad's left left to the gun's four ways alone.
        let freed = [
            "previous_interaction",
            "wheel_previous_interaction",
            "follow_previous",
        ];
        rows.retain(|row| {
            !extra.iter().any(|(action, ..)| *action == row.action)
                && !freed.contains(&row.action.as_str())
        });
        for (action, label, key, gun, gun_key) in extra {
            let gun = (!gun.is_empty()).then_some(gun);
            rows.push(gunned(row(action, label, key), gun, Some(gun_key)));
        }
    };
    add(&mut vm.pad_keys);
    for (_, rows) in &mut vm.pad_presets {
        add(rows);
    }
    let callouts = pad_presets::callouts(&vm.pad_keys, &vm.pad_presets[0].1, &vm);
    let short = crate::components::pad_diagram::shortened(&callouts);
    let lines = |callouts: &[crate::components::pad_diagram::Callout], button: &str| {
        (callouts.iter())
            .find(|callout| callout.button == button)
            .map_or_else(Vec::new, |callout| {
                (callout.gun.iter())
                    .map(|segment| String::from_utf8_lossy(&segment.words).into_owned())
                    .collect::<Vec<_>>()
            })
    };
    let stick = vec![
        "With guns: Pistol grip".to_string(),
        "With guns, LB: Swap shoulder".to_string(),
    ];
    let four = vec![
        "With guns: Zoom in".to_string(),
        "With guns, hold: Zoom out".to_string(),
        "With guns, LB: Photo mode".to_string(),
        "With guns, LB hold: Hide interface".to_string(),
    ];
    let seen: Vec<_> = [&callouts, &short]
        .iter()
        .map(|drawn| (lines(drawn, "RightThumb"), lines(drawn, "DPadLeft")))
        .collect();
    let ok = seen
        .iter()
        .all(|(on_stick, on_left)| *on_stick == stick && *on_left == four)
        && !(short.iter())
            .flat_map(|callout| callout.gun.iter())
            .any(|segment| segment.words.starts_with(b"Guns"));
    vec![check(
        "pad_gun_callout_prefixes",
        verdict(ok, format!("{seen:?}")),
    )]
}

/// No gun's callout line of the Layout page is cut short ("...") at
/// 800x600 or 1920x1080, for every built-in preset and pad, with the lines
/// the game's own gun bindings make: the right stick's "With guns: Pistol
/// grip" and "With guns, LB: Swap shoulder". A gun's line keeps its whole
/// prefix and its action's whole name (`pad_diagram::GUN_PREFIX`), and the
/// drawing takes smaller words for it instead: at 1920x1080 it read "With
/// guns, LB: Swap...".
pub(super) fn gun_callouts_whole() -> Vec<Check> {
    use super::pad_presets::Fixed;
    use crate::components::pad_diagram;
    let mut vm = view("default");
    let extra = [
        ("saber_style", "Saber style", "DPadDown", Some("RightThumb")),
        (
            "swap_shoulder",
            "Swap shoulder",
            "LB+DPadDown",
            Some("LB+RightThumb"),
        ),
        ("lock_on", "Lock on", "RightThumb", None),
    ];
    let add = |rows: &mut Vec<KeyRow>| {
        rows.retain(|row| !extra.iter().any(|(action, ..)| *action == row.action));
        for (action, label, key, gun) in extra {
            let gun_key = gun.map(|gun| format!("{key},{gun}"));
            rows.push(gunned(row(action, label, key), gun, gun_key.as_deref()));
        }
    };
    add(&mut vm.pad_keys);
    for (_, rows) in &mut vm.pad_presets {
        add(rows);
    }
    let mut cut = Vec::new();
    let mut guns = 0;
    for (name, keys) in &vm.pad_presets {
        let preset = pad_presets::callouts(keys, &vm.pad_presets[0].1, &vm);
        guns += (preset.iter())
            .flat_map(|callout| &callout.gun)
            .filter(|segment| {
                segment
                    .words
                    .starts_with(pad_diagram::GUN_PREFIX.as_bytes())
            })
            .count();
        for (width, height) in [(617.0, 242.0), (1480.0, 525.0)] {
            for kind in crate::icons::Kind::ALL {
                let rect = [92.0, 186.0, width, height];
                let mut measure = Fixed {
                    letter: 10.0,
                    line: 17.0,
                };
                let plan = pad_diagram::plan_kind(rect, &preset, kind, &mut measure);
                for label in &plan.labels {
                    for (_, pieces) in &label.lines {
                        let words: Vec<u8> = (pieces.iter())
                            .flat_map(|piece| piece.words.iter().copied())
                            .collect();
                        let words = fmt_odyssey::code_page(&words);
                        if words.contains("...") && words.starts_with(pad_diagram::GUN_PREFIX) {
                            cut.push(format!("{} {name} {width}x{height}: {words}", kind.key()));
                        }
                    }
                }
            }
        }
    }
    vec![check(
        "pad_gun_callouts_whole",
        verdict(
            cut.is_empty() && guns > 0,
            format!("{guns} gun lines; cut {cut:?}"),
        ),
    )]
}
