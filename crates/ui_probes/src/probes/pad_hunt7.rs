//! Bugs found in the seventh round of testing the controller menu and the
//! controller HUD, each checked here so that it stays fixed.

use super::menus::keys;
use super::pad_presets::{layouts, top, view};
use super::pad_sections::verdict;
use super::paint::Fake;
use super::{Check, check};
use crate::components::pad_diagram::{self, Measure};
use crate::screen::Stack;
use crate::screens::pad_presets;

/// Letters as the game's small capitals stand: a capital twice as wide as
/// any other letter, so that words with many capitals ("LB+RB or LB+Down:
/// Slot 7") are wider than their letters' count says, as they are drawn.
struct Capitals;

impl Measure for Capitals {
    fn width(&mut self, size: f32, words: &[u8]) -> f32 {
        (words.iter())
            .map(|byte| {
                if byte.is_ascii_uppercase() {
                    20.0
                } else {
                    10.0
                }
            })
            .sum::<f32>()
            * size
    }

    fn line(&mut self, size: f32) -> f32 {
        17.0 * size
    }
}

/// The Layout tab's lines for the second set's slots are never cut short
/// while the game's own words fit: Second set on two chords ("LB+RB or
/// LB+Down: Slot 7") read "LB+RB or LB+Down: Slot..." at 1920x1080, as
/// they were left out of the column's width, and on one button ("With
/// Down: Action bar slot 5") "With Down: Action bar...", as they had no
/// shorter form.
pub(super) fn set_lines_whole() -> Vec<Check> {
    use super::pad_presets::set_rows;
    use crate::screens::key_mapping::spread;
    use crate::screens::pad_presets::callouts;
    let mut base = view("default");
    for (button, name) in [("DPadDown", "Down"), ("South", "A"), ("North", "Y")] {
        base.pad_names.push((button.into(), name.into()));
    }
    let cut = |set: &str, more: &[&str]| {
        let mut rows = set_rows(&base.pad_keys);
        if let Some(row) = rows.iter_mut().find(|row| row.action == "second_set") {
            row.key = set.into();
            row.more = more.iter().map(|key| key.to_string()).collect();
        }
        for row in (rows.iter_mut()).filter(|row| {
            row.action != "second_set" && (row.key == set || more.contains(&row.key.as_str()))
        }) {
            row.key = String::new();
        }
        let rows = spread(&rows);
        let vm = crate::vm::ViewModel {
            pad_keys: rows.clone(),
            ..base.clone()
        };
        let drawn = callouts(&rows, &rows, &vm);
        let mut cut = Vec::new();
        for (width, height) in [(617.0, 242.0), (1480.0, 525.0)] {
            let plan = pad_diagram::plan_kind(
                [92.0, 186.0, width, height],
                &drawn,
                crate::icons::Kind::Xbox,
                &mut Capitals,
            );
            for label in &plan.labels {
                for (_, pieces) in &label.lines {
                    let words: Vec<u8> = (pieces.iter())
                        .flat_map(|piece| piece.words.iter().copied())
                        .collect();
                    let words = fmt_odyssey::code_page(&words);
                    if words.contains("...") && words.to_lowercase().contains("slot") {
                        cut.push(format!("{width}: {words}"));
                    }
                }
            }
        }
        cut
    };
    let two = cut("LB+RightTrigger:Hold", &["LB+DPadDown:Hold"]);
    let one = cut("DPadDown:Hold", &[]);
    vec![check(
        "pad_set_lines_whole",
        verdict(
            two.is_empty() && one.is_empty(),
            format!("cut on two chords {two:?}, on one button {one:?}"),
        ),
    )]
}

/// The Layout tab's picker never offers Second set on a face button's
/// "With LB, hold": slots 5 to 8 are on A, B, X and Y with it held, so on
/// A, slot 5 could never be pressed ("LB+A: Slot 5"). It still does on the
/// D-pad's down.
pub(super) fn picker_set_off_faces() -> Vec<Check> {
    use super::pad_presets::set_rows;
    use crate::screens::pad_presets::{Pick, Slot, picks_on};
    let vm = view("default");
    let rows = set_rows(&vm.pad_keys);
    let held = Slot {
        chorded: true,
        held: true,
        wheel: false,
    };
    let offers = |button: &str| {
        (picks_on(&rows, button, held).into_iter())
            .any(|pick| matches!(pick, Pick::Action(at) if rows[at].action == "second_set"))
    };
    let faces = ["South", "East", "West", "North"].map(|face| (face, offers(face)));
    let down = offers("DPadDown");
    vec![check(
        "pad_picker_set_off_faces",
        verdict(
            faces.iter().all(|(_, offered)| !offered) && down,
            format!("offered on the face buttons {faces:?}, on the D-pad's down {down}"),
        ),
    )]
}

/// The Layout tab's picker, an action that takes one button alone picked
/// for a button (Chord modifier on the D-pad's right): its one gives way
/// by the rules of its box on the Bindings list, rather than "Chord
/// modifier is on 1 buttons. Which one does Right replace?".
pub(super) fn picker_cap_one() -> Vec<Check> {
    use crate::screens::key_mapping::PAD_MODIFIER;
    use crate::screens::pad_presets::{Pick, Slot, picks_on};
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_picker_cap_one", Err(why))];
    }
    let vm = view("default");
    let tap = Slot {
        chorded: false,
        held: false,
        wheel: false,
    };
    let at = (picks_on(&vm.pad_keys, "DPadRight", tap).into_iter()).position(
        |pick| matches!(pick, Pick::Action(at) if vm.pad_keys[at].action == PAD_MODIFIER),
    );
    let mut stack = Stack::new(crate::screens::open);
    stack.open(pad_presets::NAME, &vm);
    stack.step(&mut assets, &vm, &keys(&[]));
    stack.press("BTN_PAD_DPadRight");
    stack.step(&mut assets, &vm, &keys(&[]));
    stack.click_row("LST_EDIT", 0);
    stack.step(&mut assets, &vm, &keys(&[]));
    if let Some(at) = at {
        stack.click_row(pad_presets::PICKS, at);
        stack.step(&mut assets, &vm, &keys(&[]));
    }
    let shown = top(&stack);
    vec![check(
        "pad_picker_cap_one",
        verdict(
            at.is_some() && shown != crate::screens::bind_more::CHOOSE,
            format!("Chord modifier at {at:?} of the picker; then on top {shown}"),
        ),
    )]
}

/// The controller HUD: a tag of slot 9 or 10 lights with the main set only
/// where its chord is on the chord modifier (LB), and the slots of a set
/// bound apart (no tag) keep their whole chords through the swap.
pub(super) fn hud_tags_lit() -> Vec<Check> {
    use crate::screens::hud::{extra_tag_lit, glyphs_shown};
    let on_lb = extra_tag_lit("kjkpad_xbox_lb+rightthumb", 1.0, "lb");
    let alone = extra_tag_lit("kjkpad_xbox_dpadleft", 1.0, "lb");
    let other = extra_tag_lit("kjkpad_xbox_lt+dpadleft", 1.0, "lb");
    let heads = [Some("kjkpad_xbox_lb".to_string()), None];
    let tagged = [
        glyphs_shown(0, &heads, 0.0, true),
        glyphs_shown(0, &heads, 1.0, true),
    ];
    let apart = [
        glyphs_shown(4, &heads, 0.0, true),
        glyphs_shown(4, &heads, 1.0, true),
    ];
    vec![check(
        "hud_extra_tags_lit",
        verdict(
            on_lb == 1.0
                && alone == 0.0
                && other == 0.0
                && tagged == [1.0, 0.0]
                && apart == [1.0, 1.0],
            format!(
                "slot 9's tag lit on LB {on_lb}, alone {alone}, on LT {other}; the tagged set's buttons {tagged:?}, the set bound apart {apart:?}"
            ),
        ),
    )]
}

/// Slots 9 and 10 stand after the main set where the second set is left
/// out (Second set unbound), on the HUD and on the setup page, and on the
/// setup page never past its room: at 800x600 slot 10 stood over the info
/// box. The grid's icons are made smaller where the groups would run past
/// the list's foot (the items over the Close button).
pub(super) fn extras_placed() -> Vec<Check> {
    use crate::screens::action_bar::{fitted_side, setup_sets};
    use crate::screens::hud::two_sets;
    let (with_set, _) = two_sets([40, 80], 4, 0.0, (10, true));
    let (without, _) = two_sets([40, 80], 4, 0.0, (10, false));
    // The main cross, three slots and two gaps across.
    let main_right = 3.0 * 40.0 + 2.0 * 4.0;
    let hud_after = without.get(8).map(|rect| rect[0]);
    let hud_ok = hud_after.is_some_and(|left| left > main_right && left < main_right + 20.0)
        && with_set
            .get(8)
            .is_some_and(|rect| rect[0] > main_right + 40.0);
    let all = 0b11_1111_1111;
    let room = 600;
    let (fitted, _) = setup_sets([60, 120], [6, 10], (room, all));
    let right = fitted.iter().map(|[l, _, w, _]| l + w).max().unwrap_or(0);
    let no_set = 0b11_0000_1111;
    let (alone, _) = setup_sets([60, 120], [6, 10], (2000, no_set));
    let cross_right = 3 * 60 + 2 * 6;
    let setup_after = alone.get(8).map(|rect| rect[0]);
    let setup_ok = right <= room
        && setup_after.is_some_and(|left| left > cross_right && left <= cross_right + 10);
    let side = fitted_side([40, 400, 20, 10], [60, 10, 30], 400);
    let kept = fitted_side([40, 400, 20, 10], [6, 0, 3], 400);
    let grid_ok = side < 40 && kept == 40;
    vec![check(
        "bar_extras_placed",
        verdict(
            hud_ok && setup_ok && grid_ok,
            format!(
                "HUD slot 9 at {hud_after:?} (main set to {main_right}); setup: all ten to {right} in {room}, slot 9 without the second set at {setup_after:?} (cross to {cross_right}); grid icons {side} for many, {kept} for few"
            ),
        ),
    )]
}

/// A picture in the words beside a row of the Bindings list has as much
/// room after it as before it: the words after it dropped their leading
/// space when drawn, so "(Guns: [LT] is Aim)" read "[LT]is Aim" at
/// 800x600. And an opening bracket closes up to a picture after it, as a
/// closing one does: "( [RS] is Pistol grip)".
pub(super) fn aside_room_even() -> Vec<Check> {
    use crate::paint::{ListView, Painter, Palette, Row, gap_before};
    use fmt_odyssey::gui::Kind;
    let picture = "kjkpad_xbox_lefttrigger2";
    let mut fake = Fake::new();
    let mut painter = Painter::new(&mut fake, Palette::k1());
    let list = fmt_odyssey::gui::Control {
        kind: Kind::ListBox,
        proto: Some(Box::new(super::paint::button(
            "PROTOITEM",
            [0, 0, 700, 24],
            b"",
        ))),
        ..super::paint::button("LST_EventList", [0, 0, 700, 200], b"")
    };
    let mark = crate::paint::BUTTON_MARK;
    let row = Row {
        text: b"Alt attack".to_vec(),
        aside: vec![[b"(Guns: ".as_slice(), &[mark], b" is Aim)"].concat()],
        aside_buttons: vec![picture.to_string()],
        commas: true,
        ..Row::default()
    };
    let state = crate::paint::ControlState {
        list: Some(ListView {
            rows: vec![row],
            ..ListView::default()
        }),
        ..crate::paint::ControlState::default()
    };
    let mut out = crate::draw::DrawList::default();
    painter.control(&list, &state, &mut out);
    drop(painter);
    let id = crate::draw::Textures::texture(&mut fake, crate::skin::Source::Campaign, picture);
    let pic = (out.quads.iter())
        .find(|quad| Some(quad.texture) == id)
        .map(|quad| quad.rect);
    // The words after the picture start a space later than where they
    // stand in the measure, and are drawn without it.
    let font = Fake::new().font;
    let space = font.measure(b" ");
    let (lead, drawn) = crate::paint::part_drawn(b" is Aim)", &|words| font.measure(words));
    let rooms = pic.map(|_| (space, lead));
    let seen = String::from_utf8_lossy(drawn).into_owned();
    let even = drawn == b"is Aim)"
        && rooms.is_some_and(|(space, lead)| space > 0.0 && (space - lead).abs() < 0.01);
    let opening = [gap_before(b"("), gap_before(b"["), gap_before(b"guns: ")];
    vec![check(
        "pad_aside_room_even",
        verdict(
            even && opening[0] == 0.0 && opening[1] == 0.0 && opening[2] > 0.0,
            format!(
                "a space and the room the words after the picture start by {rooms:?}, drawn {seen:?}; room after an opening bracket, and a word {opening:?}"
            ),
        ),
    )]
}

/// With the chord modifier unbound, Second set waits on it
/// ("none+RightTrigger:Hold"), and so do its slots: the Bindings list
/// named their pictures "none+righttrigger+south", which do not exist,
/// and left their boxes empty. They read in words, as the other chords
/// waiting on it do.
pub(super) fn set_slots_wait_in_words() -> Vec<Check> {
    use crate::screens::key_mapping::{button_words, chord_name};
    let mut vm = view("default");
    vm.pad_keys = super::pad_presets::set_rows(&vm.pad_keys);
    if let Some(row) = vm
        .pad_keys
        .iter_mut()
        .find(|row| row.action == "second_set")
    {
        row.key = "none+RightTrigger:Hold".into();
    }
    let named = chord_name("SecondSet+South", &vm);
    let (words, pictures) = button_words("{SecondSet+South}", &vm);
    let words = fmt_odyssey::code_page(&words);
    vec![check(
        "pad_set_slots_wait_in_words",
        verdict(
            named.contains("unbound") && !named.contains("none") && pictures.is_empty(),
            format!("slot 5 named {named:?}; as words {words:?} with pictures {pictures:?}"),
        ),
    )]
}

/// The setup page with no slot reached (the chord modifier unbound) puts
/// its grid at the top, where the crosses would stand, rather than under
/// their empty room.
pub(super) fn setup_no_slots() -> Vec<Check> {
    use crate::screens::action_bar::first_label_top;
    let none = first_label_top(0);
    let all = first_label_top(0b11_1111_1111);
    vec![check(
        "bar_setup_no_slots",
        verdict(
            none == Some(0) && all.is_some_and(|top| top > 100),
            format!("the first label's top with no slot reached {none:?}, with all {all:?}"),
        ),
    )]
}

/// With the chord modifier unbound, Second set waits on it
/// ("none+RightTrigger:Hold") and opens nothing: the face buttons' lines
/// read "With none + RB: Action bar slot 5" and the description
/// "Hold none + RB to use action bar slots 5-8". Both leave it out now,
/// as they do for Second set unbound.
pub(super) fn set_none_words() -> Vec<Check> {
    use super::pad_presets::set_rows;
    use crate::screens::pad_presets::callouts;
    let mut vm = view("default");
    vm.pad_keys = set_rows(&vm.pad_keys);
    for row in vm.pad_keys.iter_mut() {
        if row.action == "second_set" {
            row.key = "none+RightTrigger:Hold".into();
        }
    }
    let rows = vm.pad_keys.clone();
    let words: Vec<String> = (callouts(&rows, &rows, &vm).iter())
        .flat_map(|callout| callout.alone.iter().chain(&callout.chorded))
        .map(|segment| fmt_odyssey::code_page(&segment.words))
        .filter(|words| words.contains("none") || words.contains("Action bar slot"))
        .collect();
    let described = crate::screens::pad_presets::described_for_probe(&vm);
    vec![check(
        "pad_set_none_words",
        verdict(
            words.is_empty() && !described.contains("none"),
            format!("lines {words:?}; description {described:?}"),
        ),
    )]
}

/// A click on a side of the "Any weapon | Guns" switch chooses that
/// side, and on the side chosen already does nothing: it flipped the
/// switch to the other. On the Bindings list, in both views.
pub(super) fn switch_side_clicks() -> Vec<Check> {
    use crate::input::UiInput;
    use crate::intent::Intent;
    use crate::screens::key_mapping::{GUN_SWITCH, GUN_VIEW};
    use crate::screens::pad_menu;
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_switch_side_clicks", Err(why))];
    }
    let window = (1280.0, 960.0);
    let mut seen = Vec::new();
    let mut ok = true;
    for gun in [false, true] {
        for side in ["all", "guns"] {
            let vm = crate::vm::ViewModel {
                gun_view: gun,
                pad_playing: true,
                ..view("default")
            };
            let input = UiInput {
                window,
                ..keys(&[])
            };
            let mut stack = Stack::new(crate::screens::open);
            stack.mark_controls();
            stack.open(pad_menu::BINDINGS, &vm);
            stack.step(&mut assets, &vm, &input);
            let frame = stack.step(&mut assets, &vm, &input);
            let Some(layer) = frame.layers.last() else {
                ok = false;
                continue;
            };
            let (scale, off) = layer.placed(window);
            let proto = stack
                .control_of(GUN_SWITCH)
                .and_then(|list| list.proto.map(|proto| *proto));
            let row = (stack.state_of(GUN_SWITCH, &vm))
                .and_then(|state| state.list)
                .and_then(|list| list.rows.into_iter().next());
            let (Some(proto), Some(row)) = (proto, row) else {
                ok = false;
                seen.push(format!("gun {gun}: no switch"));
                continue;
            };
            let [l, t, w, h] = [
                proto.extent.left,
                proto.extent.top,
                proto.extent.width,
                proto.extent.height,
            ]
            .map(|side| side as f32);
            let on = |x: f32, assets: &mut Fake| {
                if side == "all" {
                    crate::paint::on_aside(assets, crate::skin::Source::Campaign, &proto, &row, x)
                } else {
                    crate::paint::on_value(assets, crate::skin::Source::Campaign, &proto, &row, x)
                }
            };
            let x = (0..w as i32)
                .map(|at| l + at as f32)
                .find(|x| on(*x + 2.0, &mut assets))
                .map(|x| x + 2.0);
            let Some(x) = x else {
                ok = false;
                seen.push(format!("gun {gun}: no {side} words"));
                continue;
            };
            let click = UiInput {
                window,
                pointer: Some([off[0] + x * scale, off[1] + (t + h / 2.0) * scale]),
                moved: true,
                click: true,
                ..keys(&[])
            };
            let set: Vec<String> = (stack.step(&mut assets, &vm, &click).intents.iter())
                .filter_map(|intent| match intent {
                    Intent::Setting(key, value) if key == GUN_VIEW => Some(value.clone()),
                    _ => None,
                })
                .collect();
            let want: Vec<String> = match (gun, side) {
                (false, "guns") => vec!["true".into()],
                (true, "all") => vec!["false".into()],
                _ => Vec::new(),
            };
            ok &= set == want;
            seen.push(format!("gun {gun}, {side} at {x}: {set:?}"));
            // "Guns" alone, no room for "Any weapon |": no side to
            // choose, the click the row's (it switches, as X).
            if gun && side == "guns" {
                let alone = crate::paint::Row {
                    aside: vec![vec![b'W'; 400]],
                    ..row.clone()
                };
                let sides = (0..w as i32).map(|at| l + at as f32).any(|x| {
                    let source = crate::skin::Source::Campaign;
                    crate::paint::on_value(&mut assets, source, &proto, &alone, x)
                        || crate::paint::on_aside(&mut assets, source, &proto, &alone, x)
                });
                ok &= !sides;
                seen.push(format!("with guns alone, a side to click {sides}"));
            }
        }
    }
    vec![check(
        "pad_switch_side_clicks",
        verdict(ok, seen.join("; ")),
    )]
}

/// The controller HUD with the chord modifier (LB) held: a slot of the
/// main set lights only where its own chord is on the modifier, also with
/// the set's slots bound apart (no tag), where every one of them lit; and
/// a tag of slot 9 or 10 on the modifier lights then too, where it never
/// did with no main set's tag. A slot of the second set lights with Second
/// set as before.
pub(super) fn bound_apart_lit() -> Vec<Check> {
    use crate::screens::hud::{extra_tag_lit, slot_lit};
    let held = [1.0, 0.0];
    let main = [
        slot_lit(0, Some("kjkpad_xbox_lb+south"), held, "lb"),
        slot_lit(1, Some("kjkpad_xbox_lt+east"), held, "lb"),
        slot_lit(2, Some("kjkpad_xbox_west"), held, "lb"),
        slot_lit(3, None, held, "lb"),
    ];
    let second = slot_lit(
        4,
        Some("kjkpad_xbox_lb+righttrigger+south"),
        [0.0, 1.0],
        "lb",
    );
    let extra = slot_lit(8, Some("kjkpad_xbox_lb+rightthumb"), held, "lb");
    let tag = extra_tag_lit("kjkpad_xbox_lb+rightthumb", 1.0, "lb");
    vec![check(
        "hud_bound_apart_lit",
        verdict(
            main == [Some(1.0), Some(0.0), Some(0.0), Some(0.0)]
                && second == Some(1.0)
                && extra.is_none()
                && tag == 1.0,
            format!(
                "main set on LB, LT, alone, none {main:?}; second set {second:?}; slot 9 {extra:?}, its tag {tag}"
            ),
        ),
    )]
}

/// The question when a button pressed for an action is another's
/// (`bind_more::ask`) names only the actions an answer changes, and its
/// result line under the answers says what the focused one does, from the
/// settings it makes, in the Bindings list and in the Layout tab's picker
/// alike (with Crouch alone on B): Swap "Jump moves to B. Crouch moves to
/// A."; Replace, where B is Crouch's only button, "Crouch will have no
/// button. Hold A to replace anyway."; Replace where Crouch keeps another
/// button, on Jump's box "Jump moves from A to B. Crouch loses B." and on the
/// `+` "Jump is added to B. Crouch loses B."; at the cap a box's Replace
/// is had as any (it adds no button), and only one more is greyed ("Jump
/// already has 3 buttons."). Both answers read "Swap" and "Replace".
pub(super) fn ask_result_lines() -> Vec<Check> {
    use crate::screen::Screen;
    use crate::screens::bind_more::{LIVE, REPLACE, ask, ask_word_via};
    use crate::screens::key_mapping::{Asking, At, Device};
    use crate::screens::pad_presets::{PickAnswer, pick_answer};
    let mut seen = Vec::new();
    let read =
        |word: &str, vm: &crate::vm::ViewModel| -> Option<(String, String, String, String)> {
            let mut ask = ask(word, vm)?;
            let question = word.lines().next()?.to_string();
            let first = ask.says().to_string();
            ask.focused("BTN_CANCEL", vm);
            let other = ask.says().to_string();
            let control = fmt_odyssey::gui::Control {
                tag: "BTN_CANCEL".into(),
                ..fmt_odyssey::gui::Control::default()
            };
            let word = (ask.state(&control, vm).text)
                .map(|text| String::from_utf8_lossy(&text).into_owned())
                .unwrap_or_else(String::new);
            Some((question, first, other, word))
        };
    let with = |edit: &dyn Fn(&mut crate::vm::KeyRow)| {
        let mut vm = view("default");
        for row in &mut vm.pad_keys {
            // Leave a conversation off B, Crouch alone there.
            if row.action == "leave_talk" {
                row.key = "LB+RightThumb".into();
            }
            edit(row);
        }
        vm
    };
    let bindings = |vm: &crate::vm::ViewModel, at: At| {
        let current = (vm.pad_keys.iter())
            .find(|row| row.action == "jump")
            .map(|row| row.key.clone())
            .unwrap_or_else(String::new);
        let asking = Asking {
            device: Device::Pad,
            action: "jump",
            current: if at == At::Add { "" } else { &current },
            rows: &vm.pad_keys,
            gun: false,
            at,
        };
        let others = asking.others("East");
        read(
            &ask_word_via(&asking, "Jump", "East", &others, vm, LIVE),
            vm,
        )
    };
    let picked = |vm: &crate::vm::ViewModel| {
        let jump = vm.pad_keys.iter().find(|row| row.action == "jump")?;
        match pick_answer(&vm.pad_keys, jump, "East", (false, At::Add), vm, LIVE) {
            PickAnswer::Ask(word) => read(&word, vm),
            PickAnswer::Made(_) => None,
        }
    };
    let plain = with(&|_| {});
    // Crouch keeps LB + B as well.
    let kept = with(&|row| {
        if row.action == "crouch" {
            row.more = vec!["LB+East".into()];
        }
    });
    let full = with(&|row| {
        if row.action == "jump" {
            row.more = vec!["DPadUp".into(), "DPadLeft".into()];
        }
        if row.action == "crouch" {
            row.more = vec!["LB+East".into()];
        }
    });
    // At the cap with B Crouch's only button: Replace greyed, not held (a
    // hold would take B from Crouch and give Jump nothing).
    let full_last = with(&|row| {
        if row.action == "jump" {
            row.more = vec!["DPadUp".into(), "DPadLeft".into()];
        }
    });
    let swap_full = "Jump moves from {South} to {East}. Crouch (hold) moves to {South}.";
    let cases = [
        ("bindings box", bindings(&plain, At::Box(0))),
        ("picker", picked(&plain)),
        ("bindings box, Crouch kept", bindings(&kept, At::Box(0))),
        ("bindings box, at the cap", bindings(&full, At::Box(0))),
        (
            "bindings box, at the cap, B Crouch's last",
            bindings(&full_last, At::Box(0)),
        ),
        ("bindings +, Crouch kept", bindings(&kept, At::Add)),
        ("bindings +, at the cap", bindings(&full, At::Add)),
    ];
    for (name, said) in &cases {
        seen.push(format!("{name}: {said:?}"));
    }
    let is = |at: usize, want: [&str; 3]| {
        cases[at]
            .1
            .as_ref()
            .is_some_and(|(question, first, other, word)| {
                [question.as_str(), first.as_str(), other.as_str()] == want && word == REPLACE
            })
    };
    // The probes' bindings name the buttons as the settings do.
    let asked = "Crouch (hold) is already on {East}.";
    let hold = "Crouch (hold) will have no button. Hold {South} to replace anyway.";
    let swap = "Jump moves to {East}. Crouch (hold) moves to {South}.";
    let ok = is(0, [asked, swap, hold])
        && is(1, [asked, swap, hold])
        && is(2, [
            asked,
            "Jump moves to {East}. Crouch (hold) moves from {East} to {South}.",
            "Jump moves from {South} to {East}. Crouch (hold) loses {East}.",
        ])
        && is(3, [
            asked,
            "Jump moves from {South} to {East}. Crouch (hold) moves from {East} to {South}.",
            "Jump moves from {South} to {East}. Crouch (hold) loses {East}.",
        ])
        && is(4, [asked, swap_full, hold])
        && cases[5].1.as_ref().is_some_and(|(_, _, other, _)| {
            other == "Jump is added to {East}. Crouch (hold) loses {East}."
        })
        && cases[6]
            .1
            .as_ref()
            .is_some_and(|(_, _, other, _)| other == "Jump already has 3 buttons.")
        // At the cap with no Swap the question has no settings after its
        // flags, and still opens.
        && ask("Crouch is already on {East}.\nJump already has 3 buttons.\n0N\n", &plain).is_some();
    vec![check("pad_ask_result_lines", verdict(ok, seen.join("; ")))]
}

/// The chord modifier moved to another button (LT here) renames it on
/// every line of the Layout tab's drawing, for every controller type and
/// at a small and a large size: no line still says LB (the chord's lines,
/// its holds, the action bar's second set, a gun's chord line, the item
/// step's "LT + face button"), no words are cut short ("..."), and the
/// drawing has no fault (`pad_diagram::faults`).
pub(super) fn chord_renamed_everywhere() -> Vec<Check> {
    use super::pad_presets::set_rows;
    use crate::screens::pad_presets::callouts;
    let base = view("default");
    let mut rows = set_rows(&base.pad_keys);
    let Some(modifier) = rows.iter_mut().find(|row| row.action == "modifier") else {
        return vec![check(
            "pad_chord_renamed_everywhere",
            Err("no chord modifier row".into()),
        )];
    };
    modifier.key = "LeftTrigger2".into();
    // The item steps, which the sample bindings leave out, on the D-pad as
    // they ship.
    rows.push(super::pad_presets::row(
        "previous_item",
        "Previous item",
        "DPadLeft",
    ));
    rows.push(super::pad_presets::row(
        "next_item",
        "Next item",
        "DPadRight",
    ));
    let vm = crate::vm::ViewModel {
        pad_keys: rows.clone(),
        ..base.clone()
    };
    let drawn = callouts(&rows, &rows, &vm);
    let mut wrong = Vec::new();
    let mut face_line = 0;
    for kind in crate::icons::Kind::ALL {
        for (width, height) in [(617.0, 242.0), (1480.0, 525.0)] {
            let rect = [92.0, 186.0, width, height];
            let plan = pad_diagram::plan_kind(rect, &drawn, kind, &mut Capitals);
            if let Err(why) = pad_diagram::faults(&plan, rect) {
                wrong.push(format!("{kind:?} {width}: {why}"));
            }
            for label in &plan.labels {
                for (_, pieces) in &label.lines {
                    let words: Vec<u8> = (pieces.iter())
                        .flat_map(|piece| piece.words.iter().copied())
                        .collect();
                    let words = fmt_odyssey::code_page(&words);
                    let stale = words
                        .split(|letter: char| !letter.is_ascii_alphanumeric())
                        .any(|word| word == "LB");
                    if stale || words.contains("...") {
                        wrong.push(format!("{kind:?} {width}: {words}"));
                    }
                    if words.starts_with("LT + face button: ") {
                        face_line += 1;
                    } else if words.contains("face button") {
                        wrong.push(format!("{kind:?} {width}: {words}"));
                    }
                }
            }
        }
    }
    vec![check(
        "pad_chord_renamed_everywhere",
        verdict(
            wrong.is_empty() && face_line > 0,
            format!("{face_line} item step lines named LT; wrong: {wrong:?}"),
        ),
    )]
}
