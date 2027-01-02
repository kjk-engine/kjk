//! The controller's "Guns" bindings on the controller menu: the
//! switch, the Bindings list's two views, the picker's "Same as any
//! weapon" and the drawing's "Guns" lines.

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

/// `row` with its "Guns" binding: `gun` its override (None: none),
/// `gun_key` its binding with a gun where that is another.
fn gunned(mut row: KeyRow, gun: Option<&str>, gun_key: Option<&str>) -> KeyRow {
    row.gun = gun.map(str::to_string);
    row.gun_key = gun_key.map(str::to_string);
    row
}

/// A view as `view` gives it, and the alternate attack and Aim on LT as
/// the defaults have them: with a gun, LT aims (Aim's override) and the
/// alternate attack has nothing (its LT taken). Slot 1 (LB + A) is on Y
/// with a gun, and Saber style on RB, which Kick then has not. With `gun_view`, the "Guns" view.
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

/// A mode's own words for "Any weapon" and "Guns" (`PadSet::weapons`) stand
/// wherever the menu says either: the switch and its hints, the Bindings list in
/// both views, the Layout tab's lines and picker, and the question of a button
/// already taken. Jedi Academy's, picked again, says its own.
pub(super) fn own_weapon_words() -> Vec<Check> {
    use crate::screens::bind_more::{LIVE, add_gun_button, ask_word_via};
    use crate::screens::key_mapping::{Asking, At, Device, GUN_SWITCH, inherited_hint};
    use crate::screens::pad_menu::BINDINGS;
    let mut assets = Fake::new();
    let made = layouts(&mut assets);
    let mut seen = Vec::new();
    let mut wrong = Vec::new();
    for (own, gun) in [(true, false), (true, true), (false, false), (false, true)] {
        let mut vm = gun_view(gun);
        vm.pad_playing = true;
        vm.pad_sets = [("ja", ["", ""]), ("wing", ["Pilot", "Turret"])]
            .map(|(id, weapons)| crate::vm::PadSet {
                id: id.into(),
                name: id.into(),
                binds: true,
                guns: Some(true),
                weapons: weapons.map(String::from),
                ..Default::default()
            })
            .to_vec();
        vm.pad_set = "wing".into();
        vm.pad_set_view = if own { String::new() } else { "ja".into() };
        let mut said: Vec<String> = Vec::new();
        let mut say = |words: &[u8]| said.push(String::from_utf8_lossy(words).into_owned());
        for page in [BINDINGS, pad_presets::NAME] {
            let mut stack = Stack::new(crate::screens::open);
            stack.open(page, &vm);
            let input = UiInput {
                window: (1280.0, 720.0),
                ..keys(&[])
            };
            for _ in 0..3 {
                stack.step(&mut assets, &vm, &input);
            }
            for tag in [GUN_SWITCH, "LST_EventList"] {
                let list = stack.state_of(tag, &vm).and_then(|state| state.list);
                for row in list.into_iter().flat_map(|list| list.rows) {
                    say(&row.text);
                    row.aside.iter().for_each(|words| say(words));
                    row.value.iter().for_each(|words| say(words));
                }
            }
        }
        for callout in pad_presets::callouts(&vm.pad_keys, &vm.pad_keys, &vm) {
            callout.gun.iter().for_each(|line| say(&line.words));
        }
        say(inherited_hint(&vm).as_bytes());
        let asking = Asking {
            device: Device::Pad,
            action: "jump",
            current: "",
            rows: &vm.pad_keys,
            gun: true,
            at: At::Add,
        };
        let others: Vec<KeyRow> = (vm.pad_keys.iter())
            .filter(|row| row.action == "crouch")
            .cloned()
            .collect();
        say(ask_word_via(&asking, "Jump", "East", &others, &vm, LIVE).as_bytes());
        say(add_gun_button(&vm).as_bytes());
        let all = said.join("\n").to_lowercase();
        let has = |words: &str| all.contains(words);
        let good = if own {
            has("pilot")
                && has("turret")
                && !has("guns")
                && !has("gun button")
                && !has("any weapon")
        } else {
            has("any weapon") && has("guns") && !has("pilot") && !has("turret")
        };
        seen.push((own, gun, good));
        if !good {
            let odd: Vec<&String> = (said.iter())
                .filter(|words| {
                    let words = words.to_lowercase();
                    ["guns", "gun button", "any weapon", "pilot", "turret"]
                        .iter()
                        .any(|word| words.contains(word))
                })
                .collect();
            wrong.push(format!("own {own}, guns {gun}: {odd:?}"));
        }
    }
    let good = made.is_ok() && wrong.is_empty();
    vec![check(
        "pad_own_weapon_words",
        verdict(good, format!("{seen:?}; wrong {wrong:?}")),
    )]
}

/// A mod's names in their shorter wordings (`PadSet::shorter`):
/// - a line has each name in it shortened, a step at a time, and never a part of
///   another name;
/// - the Layout tab has the whole names where they stand at full size, and the
///   shorter where only those do;
/// - a list's row has the longest that leaves its buttons room.
pub(super) fn shorter_names() -> Vec<Check> {
    use crate::components::pad_diagram;
    use crate::screens::control_sets::forms;
    let names: Vec<(String, Vec<String>)> = [
        (
            "Raise the deflector shields",
            &["Raise shields", "Shields"][..],
        ),
        ("Turret mount", &["Turret"]),
        ("Pilot combat", &["Pilot"]),
        ("Fire", &["F"]),
    ]
    .into_iter()
    .map(|(name, forms)| {
        (
            name.into(),
            forms.iter().map(|form| form.to_string()).collect(),
        )
    })
    .collect();
    let mut wrong = Vec::new();
    for (line, want) in [
        (
            "Turret mount, LB: Raise the deflector shields",
            &["Turret, LB: Raise shields", "Turret, LB: Shields"][..],
        ),
        ("(same as pilot combat)", &["(same as pilot)"]),
        ("Fire cannons", &[]),
        ("LB: Fire", &["LB: F"]),
        ("Cease Fire", &[]),
        ("", &[]),
    ] {
        let got = forms(&names, line);
        if got != want {
            wrong.push(format!("{line:?} as {got:?}"));
        }
    }
    // The drawing, from a wide box to a narrow one.
    let mut vm = gun_view(false);
    let long = "Raise the deflector shields";
    for row in &mut vm.pad_keys {
        if ["jump", "crouch", "bar_1", "kick"].contains(&row.action.as_str()) {
            row.label = long.into();
        }
    }
    vm.pad_sets = vec![crate::vm::PadSet {
        id: "wing".into(),
        name: "Wing".into(),
        binds: true,
        shorter: names.clone(),
        ..Default::default()
    }];
    let callouts = pad_presets::callouts(&vm.pad_keys, &vm.pad_keys, &vm);
    let mut plain = callouts.clone();
    for segment in plain.iter_mut().flat_map(|callout| {
        (callout.alone.iter_mut())
            .chain(&mut callout.chorded)
            .chain(&mut callout.wheel)
            .chain(&mut callout.gun)
    }) {
        segment.shorter.clear();
    }
    let (mut whole, mut short, mut larger) = (0, 0, 0);
    for width in (500..1600_u16).step_by(50) {
        let rect = [0.0, 0.0, f32::from(width), 420.0];
        let plan = |callouts: &[pad_diagram::Callout]| {
            let mut measure = super::pad_presets::Fixed {
                letter: 8.0,
                line: 12.0,
            };
            pad_diagram::plan_kind(rect, callouts, crate::icons::Kind::Xbox, &mut measure)
        };
        let (own, without) = (plan(&callouts), plan(&plain));
        let has = |words: &str| {
            (own.labels.iter())
                .flat_map(|label| &label.lines)
                .flat_map(|(_, pieces)| pieces)
                .any(|piece| String::from_utf8_lossy(&piece.words).ends_with(words))
        };
        whole += usize::from(has(long));
        short += usize::from(!has(long) && (has("Raise shields") || has("Shields")));
        larger += usize::from(own.size > without.size + 0.001);
        // Shorter names only where the whole ones cost the drawing something.
        let cut = (without.labels.iter())
            .flat_map(|label| &label.lines)
            .flat_map(|(_, pieces)| pieces)
            .any(|piece| piece.words.ends_with(b"..."));
        if own.size < without.size - 0.001 && !cut {
            wrong.push(format!("{width}: {} under {}", own.size, without.size));
        }
        if without.size >= 0.999 && !cut && own != without {
            wrong.push(format!("{width}: shortened at full size"));
        }
    }
    if whole == 0 || short == 0 || larger == 0 {
        wrong.push("the drawing never changed its names".into());
    }
    // A row with a button at its right end.
    let mut assets = Fake::new();
    let mut seen = std::collections::BTreeSet::new();
    let source = crate::skin::Source::Campaign;
    let wide = {
        let proto = super::paint::button("PROTOITEM", [0, 0, 400, 20], b"");
        crate::paint::row_wide(&mut assets, source, &proto, long.as_bytes(), &[])
            .map_or(0, |wide| wide.ceil() as i32)
    };
    for width in 1..wide + 60 {
        let proto = super::paint::button("PROTOITEM", [0, 0, width, 20], b"");
        let row = crate::paint::Row {
            text: long.into(),
            shorter: vec!["Raise shields".into(), "Shields".into()],
            value: Some(b"LB".to_vec()),
            ..Default::default()
        };
        let fitted = crate::paint::fitted_row(&mut assets, source, &proto, &row);
        seen.insert(fitted.text.len());
    }
    if seen.len() != 3 {
        wrong.push(format!(
            "a row's wordings, by length: {seen:?}, {wide} wide"
        ));
    }
    // A row set to the left is as tall as its words wrap there, a little in.
    for width in wide..wide + 60 {
        let proto = super::paint::button("PROTOITEM", [0, 0, width, 1], b"");
        let row = crate::paint::Row {
            text: long.into(),
            left: true,
            ..Default::default()
        };
        let tall = crate::paint::row_tall(&mut assets, source, &proto, &row);
        let narrow = super::paint::button("PROTOITEM", [0, 0, width - 24, 1], b"");
        let want = crate::paint::row_height(&mut assets, source, &narrow, true, &row.text);
        if tall != want {
            wrong.push(format!(
                "a row to the left {tall} tall, not {want}, at {width}"
            ));
        }
    }
    let picker = picker_fits(&mut assets, &mut wrong);
    vec![check(
        "pad_shorter_names",
        verdict(
            wrong.is_empty(),
            format!(
                "{whole} whole, {short} shorter, {larger} larger; {seen:?}; {picker}; wrong {wrong:?}"
            ),
        ),
    )]
}

/// The Layout tab's picker, with a mode's switch names of every length and
/// actions with long names: nothing in its heading or its rows runs into what
/// is at their right. How many headings had the shorter names and how many a
/// cut one.
fn picker_fits(assets: &mut Fake, wrong: &mut Vec<String>) -> String {
    let source = crate::skin::Source::Campaign;
    if let Err(why) = layouts(assets) {
        wrong.push(why);
    }
    let (mut short, mut cut, mut rooms) = (0, 0, std::collections::BTreeSet::new());
    let sizes = [8.0_f32, 14.0, 18.0, 22.0];
    for (letters, wide) in (1..=12).flat_map(|letters| sizes.map(|wide| (letters, wide))) {
        assets.font = std::sync::Arc::new(asset_odyssey::font::Font {
            texture: "grid".into(),
            glyphs: vec![
                asset_odyssey::font::Glyph {
                    uv: [0.0, 0.0, 1.0, 1.0],
                    width: wide,
                    height: 16.0,
                };
                256
            ],
            height: 16.0,
            spacing_r: 0.0,
            spacing_b: 2.0,
        });
        for stepped in [false, true] {
            let [any, guns] = ["W", "M"].map(|letter| letter.repeat(letters));
            let mut vm = gun_view(false);
            vm.pad_playing = true;
            let tables = std::iter::once(&mut vm.pad_keys)
                .chain(vm.pad_presets.iter_mut().map(|(_, rows)| rows));
            for row in tables.flatten() {
                row.label = "Swing the forward laser cannons".into();
            }
            vm.pad_sets = vec![crate::vm::PadSet {
                id: "wing".into(),
                name: "Wing".into(),
                binds: true,
                guns: Some(true),
                weapons: [any.clone(), guns.clone()],
                shorter: if stepped && letters > 2 {
                    vec![(any, vec!["Al".into()]), (guns.clone(), vec!["Gu".into()])]
                } else {
                    Vec::new()
                },
                ..Default::default()
            }];
            vm.pad_set = "wing".into();
            let stack = lt_picker(&vm, assets);
            for tag in [pad_presets::HEAD, pad_presets::PICKS] {
                let rows = (stack.state_of(tag, &vm).and_then(|state| state.list))
                    .map_or_else(Vec::new, |list| list.rows);
                let proto = (stack.layout_shown())
                    .and_then(|gui| gui.find(tag))
                    .and_then(|list| list.proto.as_deref())
                    .cloned();
                let Some(proto) = proto.filter(|_| !rows.is_empty()) else {
                    wrong.push(format!("{letters}: no {tag}"));
                    continue;
                };
                let room = crate::paint::row_room(assets, &proto, false);
                rooms.insert(room.round() as i32);
                for row in &rows {
                    let words =
                        crate::paint::row_wide(assets, source, &proto, &row.text, &row.buttons)
                            .unwrap_or(f32::MAX);
                    let value = row.value.as_deref().unwrap_or(&[]);
                    let right = if value.is_empty() && row.badge.is_none() {
                        0.0
                    } else {
                        let badge = row.badge.as_deref();
                        crate::paint::aside_row_wide(assets, source, &proto, (b"", value, badge))
                            .map_or(f32::MAX, |wide| wide - crate::paint::ASIDE_GAP)
                    };
                    if words + right > room + 0.5 {
                        wrong.push(format!(
                            "{letters} at {wide}, {stepped}: {:?} {words} and {:?} {right} in {room}",
                            String::from_utf8_lossy(&row.text),
                            String::from_utf8_lossy(value),
                        ));
                    }
                    if tag == pad_presets::HEAD {
                        short += usize::from(value == b"Gu");
                        cut += usize::from(value.ends_with(b"..."));
                    }
                }
            }
        }
    }
    wrong.truncate(8);
    format!("the picker: {short} shorter, {cut} cut, {rooms:?} wide")
}

/// An action with no button of its own for guns, the game's or a mod's, stands in
/// the "Guns" view on every one of its buttons, not its first alone.
pub(super) fn same_on_every_button() -> Vec<Check> {
    let mut rows = vec![
        row("jump", "Jump", "South"),
        row("modpad.wing.fire", "Fire", "RightTrigger2"),
    ];
    for (own, more) in rows.iter_mut().zip(["DPadUp", "East"]) {
        own.more = vec![more.to_string()];
    }
    let spread = crate::screens::key_mapping::spread(&rows);
    let seen: Vec<(String, String)> = crate::screens::key_mapping::gun_rows(&spread)
        .into_iter()
        .map(|row| (row.action, row.key))
        .collect();
    let want = [
        ("jump", "South"),
        ("jump", "DPadUp"),
        ("modpad.wing.fire", "RightTrigger2"),
        ("modpad.wing.fire", "East"),
    ]
    .map(|(action, key)| (action.to_string(), key.to_string()));
    vec![check(
        "pad_guns_every_button",
        verdict(seen == want, format!("{seen:?}")),
    )]
}

/// The switch to the "Guns" view (`key_mapping::GunSwitch`):
/// - X on the Bindings tab sets it, and again clears it.
/// - X in the Layout tab's picker sets it, and so does Tab.
/// - X on the Layout tab's page does not (it is Delete there).
/// - While a binding waits for its button, X binds: on the "Guns"
///   view, the action's "Guns" binding.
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
    // The key entry from the "Guns" view, for Jump: X binds it.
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
        // Jump's A is from Any weapon, set there: "+ Add" after it adds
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
///   has it in the guns' colour beside its own, "(Guns: Y)", or
///   "(Guns: Y)" where that does not fit; a row the same has nothing, and
///   so has one left with nothing with a gun (never "none").
/// - In the "Guns" view, a row with an override is in the guns'
///   colour, its buttons each in a box (the one from Any weapon faded,
///   the gun's in the guns' colour), a row the same is faded and says
///   nothing, one a gun moves says what it has with any weapon, "(Any
///   weapon: LB+A)", and the alternate attack, which Aim presses with a gun, is faded
///   on Aim's binding, saying "(with Aim)".
/// - Unbinding a row in the "Guns" view clears its override.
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
    let dim = crate::screens::key_mapping::taken_words("Guns", (&rb, "Pistol grip"), false);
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
            format!("(Guns: {mark} is Pistol grip)"),
            "(Guns: Pistol grip)".to_string(),
        ]
        && kick.aside_tint.is_some()
        && kick.aside_tint != Some(red)
        && taken(&rows) == 1
        && dim.len() == 2;
    // The longer falls to the shorter where it does not fit, as a small
    // window's row has it.
    let measure = |words: &[u8]| words.len() as f32;
    let small = crate::paint::aside_fits(&dim, dim[1].len() as f32 + 1.0, measure);
    let small_ok = small == Some(&dim[1]);
    let base_ok = slot_words.len() == 1
        && slot_words[0].starts_with("(Guns: also ")
        && words(&find(&rows, "Saber style"))
            .first()
            .is_some_and(|words| words.starts_with("(Guns: also "))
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
        // Any weapon faded, the gun's in the guns' colour, no "(also RB)".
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
        && jump_gun.aside.is_empty()
        && find(&rows, "Action bar slot 1").aside.is_empty();
    // A gun's button in place of its own, which another action has with a
    // gun: its own beside it.
    let mut moved = gun_view(true);
    for row in &mut moved.pad_keys {
        if row.action == "bar_1" {
            row.gun_key = Some("North".to_string());
        }
    }
    let moved = words(&find(&rows_of(&moved, &mut assets), "Action bar slot 1"));
    let moved_ok = moved == [format!("(Any weapon: {mark})")];
    // The kata on no button of its own names the two that make it, with any
    // weapon alone.
    let [kata, kata_gun] = [false, true].map(|gun| {
        let mut vm = gun_view(gun);
        vm.pad_keys.retain(|row| !row.action.contains("attack"));
        vm.pad_keys.push(row("attack", "Attack", "RightTrigger2"));
        vm.pad_keys
            .push(row("alt_attack", "Alternate attack", "LeftTrigger2"));
        vm.pad_keys.push(row("kata", "Kata", ""));
        words(&find(&rows_of(&vm, &mut assets), "Kata"))
    });
    let kata_ok = kata == [format!("({mark} + {mark})")] && kata_gun.is_empty();
    // The form where it fits, else none.
    let forms = crate::screens::key_mapping::gun_words("Guns", "LT");
    let measure = |words: &[u8]| words.len() as f32;
    let fits = [100.0, 12.0, 5.0]
        .map(|room| crate::paint::aside_fits(&forms, room, measure).map(|words| words.len()));
    let fit_ok = fits == [Some(forms[0].len()), Some(forms[0].len()), None];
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
            base_ok && kick_ok && small_ok && gun_ok && moved_ok && kata_ok && fit_ok && unbind_ok,
            format!(
                "all weapons: kick {:?} {:?} small {small_ok}, slot {slot_words:?} {:?}, alt {:?}, jump {:?}, aim {:?}; with guns: alt {:?}, jump faded {} {:?}, aim {:?}, moved {moved:?}, kata {kata:?} {kata_gun:?}; fits {fits:?}; unbind {unbind:?}",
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

/// The drawing has a "Guns" line on the buttons whose binding with
/// a gun is another action: LT ("Guns: Aim"), Y (Slot 1) and RB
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
    let ok = on("LeftTrigger2") == Some(vec!["Guns: Aim".to_string()])
        && on("North").is_some_and(|lines| lines.len() == 1 && lines[0].starts_with("Guns"))
        && on("South").is_none()
        && on("RightTrigger").is_some_and(|lines| lines.len() == 1 && lines[0].starts_with("Guns"))
        && on("DPadDown").is_none()
        && lines.len() == 3
        && !(lines.iter()).any(|(_, lines)| lines.iter().any(|line| line.contains("None")));
    vec![check(
        "pad_gun_callout_lines",
        verdict(ok, format!("{lines:?}")),
    )]
}

/// The picker in the "Guns" view: its first row is "Same as any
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
    let cleared = (sets.iter()).any(|(key, value)| key == "pad_gun.aim" && value == "same");
    let ok = first.as_deref() == Some(SAME_AS_ALL)
        && no_none
        && note.starts_with("Guns: Aim. Default: Aim.")
        && cleared;
    vec![check(
        "pad_gun_picker",
        verdict(ok, format!("rows {texts:?}, note {note:?}, sets {sets:?}")),
    )]
}

/// The gun's colour washes the controller's lists in the "Guns" view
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
/// (`pad_diagram::shortened`): the right stick's "Guns: Pistol grip"
/// and "Guns, LB: Swap shoulder", and a button with all four ways
/// "Guns:", "Guns, hold:", "Guns, LB:" and "Guns, LB
/// hold:". Every gun line starts with the whole prefix (`GUN_PREFIX`).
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
        "Guns: Pistol grip".to_string(),
        "Guns, LB: Swap shoulder".to_string(),
    ];
    let four = vec![
        "Guns: Zoom in".to_string(),
        "Guns, hold: Zoom out".to_string(),
        "Guns, LB: Photo mode".to_string(),
        "Guns, LB hold: Hide interface".to_string(),
    ];
    let seen: Vec<_> = [&callouts, &short]
        .iter()
        .map(|drawn| (lines(drawn, "RightThumb"), lines(drawn, "DPadLeft")))
        .collect();
    let ok = seen
        .iter()
        .all(|(on_stick, on_left)| *on_stick == stick && *on_left == four)
        && (short.iter())
            .flat_map(|callout| callout.gun.iter())
            .all(|segment| {
                segment
                    .words
                    .starts_with(crate::components::pad_words::GUN_PREFIX.as_bytes())
            });
    vec![check(
        "pad_gun_callout_prefixes",
        verdict(ok, format!("{seen:?}")),
    )]
}

/// No gun's callout line of the Layout page is cut short ("...") at
/// 800x600 or 1920x1080, for every built-in preset and pad, with the lines
/// the game's own gun bindings make: the right stick's "Guns: Pistol
/// grip" and "Guns, LB: Swap shoulder". A gun's line keeps its whole
/// prefix and its action's whole name (`pad_words::GUN_PREFIX`), and the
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
                    .starts_with(crate::components::pad_words::GUN_PREFIX.as_bytes())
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
                        if words.contains("...")
                            && words.starts_with(crate::components::pad_words::GUN_PREFIX)
                        {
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
