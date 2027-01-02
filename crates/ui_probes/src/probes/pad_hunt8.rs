//! Bugs found in the eighth round of testing the controller menu and the
//! controller HUD, each checked here so that it stays fixed.

use super::menus::keys;
use super::pad_presets::{layouts, message, set, set_rows, top, view};
use super::pad_sections::verdict;
use super::paint::Fake;
use super::{Check, check};
use crate::screen::Stack;
use crate::screens::pad_menu;
use crate::vm::ViewModel;

/// The words of the rows of the list `tag` on the top screen.
fn rows(stack: &Stack, tag: &str, vm: &ViewModel) -> Vec<String> {
    (stack.state_of(tag, vm).and_then(|state| state.list)).map_or_else(Vec::new, |list| {
        (list.rows.iter())
            .map(|row| String::from_utf8_lossy(&row.text).into_owned())
            .collect()
    })
}

/// The Bindings list opened on `vm`, with its row named `label` pressed
/// (its entry open, `key_mapping::KeyEntry`).
fn entry_of(label: &str, vm: &ViewModel, assets: &mut Fake) -> Stack {
    let mut list = Stack::new(crate::screens::open);
    list.open(pad_menu::BINDINGS, vm);
    list.step(assets, vm, &keys(&[]));
    let at = (rows(&list, "LST_EventList", vm).iter())
        .position(|row| row == label)
        .unwrap_or(0);
    list.click_row("LST_EventList", at);
    list.step(assets, vm, &keys(&[]));
    list.step(assets, vm, &keys(&[]));
    list
}

/// The settings raw pad inputs (`Pad:South`, `Released:Pad:South`) make
/// on `stack`, one frame each.
fn pressed(
    stack: &mut Stack,
    raws: &[&str],
    vm: &ViewModel,
    assets: &mut Fake,
) -> Vec<(String, String)> {
    let mut made = Vec::new();
    for raw in raws {
        let input = crate::input::UiInput {
            raw: vec![raw.to_string()],
            ..keys(&[])
        };
        made.extend(set(&stack.step(assets, vm, &input).intents));
    }
    made
}

/// The Bindings list never binds Second set to a face button: its slots
/// are on A, B, X and Y with it held, so on LB + A held slot 5 read
/// "LB+A+A" and could never be pressed (the Layout tab's picker never
/// offered it there). A face button pressed binds nothing, alone or with
/// LB, and LB let go after it does not bind LB alone; the entry says why
/// and still binds another button.
pub(super) fn second_set_no_face() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_second_set_no_face", Err(why))];
    }
    let mut vm = view("default");
    vm.pad_keys = set_rows(&vm.pad_keys);
    let mut entry = entry_of("Action bar second set", &vm, &mut assets);
    let opened = top(&entry);
    let says = message(&entry, &vm);
    let face = pressed(
        &mut entry,
        &[
            "Pad:LeftTrigger",
            "Pad:South",
            "Held:Pad:South",
            "Released:Pad:South",
            "Released:Pad:LeftTrigger",
            "Pad:North",
            "Released:Pad:North",
        ],
        &vm,
        &mut assets,
    );
    let waiting = top(&entry);
    let other = pressed(
        &mut entry,
        &["Pad:Mode", "Released:Pad:Mode"],
        &vm,
        &mut assets,
    );
    let ok = opened == "key_entry"
        && says.contains("because they are slots 5 to 8")
        && face.is_empty()
        && waiting == "key_entry"
        && other.iter().any(|(key, value)| {
            (key == "pad.second_set" && value == "Mode")
                || value.lines().any(|line| line == "pad.second_set\tMode")
        });
    vec![check(
        "pad_second_set_no_face",
        if ok { Ok } else { Err }(format!(
            "opened {opened}; says {says:?}; face presses set {face:?}; then {waiting}; Guide sets {other:?}"
        )),
    )]
}

/// The question before Quick load (only on a long hold) takes another
/// action's held button names its long hold as its row does: Swap's
/// line said "Quick load moves to RB (hold)." for the hold of RB, which
/// is Power wheel's, though Quick load acts only on RB held 1.5 seconds.
/// Now it says "Quick load moves to RB (long hold).", and the other's
/// own hold stays "(hold)".
pub(super) fn quick_load_long_words() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_quick_load_long_words", Err(why))];
    }
    let mut vm = view("default");
    super::pad_presets::set_row(
        &mut vm.pad_keys,
        super::pad_presets::row("quick_load", "Quick load", "LB+Start:Hold"),
    );
    let mut entry = entry_of("Quick load", &vm, &mut assets);
    let made = pressed(
        &mut entry,
        &[
            "Pad:RightTrigger",
            "Held:Pad:RightTrigger",
            "Released:Pad:RightTrigger",
        ],
        &vm,
        &mut assets,
    );
    let says = super::menus::ask_says(&entry, &vm);
    let ok = made.is_empty()
        && top(&entry) == crate::screens::bind_more::ASK
        && says.contains("Quick load moves to [righttrigger] (long hold).")
        && says.contains("Power wheel moves to [lb+start] (hold).");
    vec![check(
        "pad_quick_load_long_words",
        if ok { Ok } else { Err }(format!("top {}; says {says:?}; set {made:?}", top(&entry))),
    )]
}

/// The HUD lights the main set with the chord modifier held wherever the
/// modifier is bound: moved to LT, slots 1 to 4 are on LT ("LT + A",
/// `kjkpad_xbox_lefttrigger2+south`), and LT held lit nothing, as only a
/// chord on "lb" counted as the modifier's. LB's chords stay lit by LB,
/// and with the modifier on LT a chord on LB (now an ordinary button) is
/// not.
pub(super) fn hud_lit_moved_modifier() -> Vec<Check> {
    use crate::screens::hud::{extra_tag_lit, modifier_name, slot_lit};
    let mut vm = view("default");
    let on_lb = modifier_name(&vm);
    super::pad_presets::set_row(
        &mut vm.pad_keys,
        super::pad_presets::row("modifier", "Chord modifier", "LeftTrigger2"),
    );
    let on_lt = modifier_name(&vm);
    let held = [1.0, 0.0];
    let lt_slot = slot_lit(0, Some("kjkpad_xbox_lefttrigger2+south"), held, &on_lt);
    let lb_slot = slot_lit(0, Some("kjkpad_xbox_lb+south"), held, &on_lt);
    let lt_tag = extra_tag_lit("kjkpad_xbox_lefttrigger2+rightthumb", 1.0, &on_lt);
    let lb_kept = slot_lit(0, Some("kjkpad_xbox_lb+south"), held, &on_lb);
    let ok = on_lb == "lb"
        && on_lt == "lefttrigger2"
        && lt_slot == Some(1.0)
        && lb_slot == Some(0.0)
        && lt_tag == 1.0
        && lb_kept == Some(1.0);
    vec![check(
        "pad_hud_lit_moved_modifier",
        if ok { Ok } else { Err }(format!(
            "names {on_lb}/{on_lt}; LT slot {lt_slot:?}; LB slot {lb_slot:?}; LT tag {lt_tag}; LB at default {lb_kept:?}"
        )),
    )]
}

/// The Bindings list shows a chord as its buttons' picture:
/// Kick on LB + RB read "With LB:" in words beside RB's picture, which a
/// 1280x720 window cut to "With [RB]".
pub(super) fn boxes_chord_pictures() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_boxes_chord_pictures", Err(why))];
    }
    let mut vm = view("default");
    super::pad_presets::set_row(
        &mut vm.pad_keys,
        super::pad_presets::row("kick", "Kick", "LB+RightTrigger"),
    );
    let mut list = Stack::new(crate::screens::open);
    list.open(pad_menu::BINDINGS, &vm);
    list.step(&mut assets, &vm, &keys(&[]));
    let kick = (list
        .state_of("LST_EventList", &vm)
        .and_then(|state| state.list))
    .and_then(|list| {
        (list.rows.into_iter()).find(|row| String::from_utf8_lossy(&row.text) == "Kick")
    })
    .map(|row| row.boxes);
    let first = kick.as_ref().and_then(|boxes| boxes.first().cloned());
    let ok = first.as_ref().is_some_and(|first| {
        first.words.is_none() && first.badge.as_deref() == Some("kjkpad_xbox_lb+righttrigger")
    });
    vec![check(
        "pad_boxes_chord_pictures",
        if ok { Ok } else { Err }(format!("Kick's first box {first:?}")),
    )]
}

/// The "Guns" view asks as Any weapon does: a button another action
/// has with a gun, pressed for an action's "Guns" binding, opened the
/// Swap/Replace question nowhere. The Bindings list bound it at once and
/// took it from the other in silence (Crouch's gun "+" then RS left
/// Pistol grip without RS), and the Layout tab's picker added it the same
/// way. Now both ask, the question ending "with guns", its result line
/// naming the action by its row ("Jump is added to RB.", not "Jump, with
/// guns"). Leave a conversation, which a gun's binding never takes, is
/// not asked about.
pub(super) fn gun_view_asks() -> Vec<Check> {
    use crate::screens::bind_more::ASK;
    use crate::screens::key_mapping::{At, gun_rows};
    use crate::screens::pad_presets::{PickAnswer, pick_answer};
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_gun_view_asks", Err(why))];
    }
    let vm = super::gun_binds::gun_view(true);
    let mut entry = Stack::new(crate::screens::open);
    entry.open("key_entry:pad_gun.jump@+", &vm);
    entry.step(&mut assets, &vm, &keys(&[]));
    let made = pressed(
        &mut entry,
        &["Pad:RightTrigger", "Released:Pad:RightTrigger"],
        &vm,
        &mut assets,
    );
    let says = super::menus::ask_says(&entry, &vm);
    let list_asks = made.is_empty()
        && top(&entry) == ASK
        && says.contains("with guns.")
        && says.contains("Jump is added to [righttrigger].")
        && !says.contains("Jump, with guns");
    let mut on_b = Stack::new(crate::screens::open);
    on_b.open("key_entry:pad_gun.jump@+", &vm);
    on_b.step(&mut assets, &vm, &keys(&[]));
    pressed(
        &mut on_b,
        &["Pad:East", "Released:Pad:East"],
        &vm,
        &mut assets,
    );
    let b_says = super::menus::ask_says(&on_b, &vm);
    let leave_kept = top(&on_b) == ASK && !b_says.contains("Leave a conversation");
    let rows = gun_rows(&vm.pad_keys);
    let picked = rows
        .iter()
        .find(|row| row.action == "jump")
        .map(|jump| pick_answer(&rows, jump, "RightTrigger", (true, At::Add), &vm, ""));
    let picker_asks = matches!(&picked, Some(PickAnswer::Ask(word)) if word.contains("with guns."));
    vec![check(
        "pad_gun_view_asks",
        if list_asks && leave_kept && picker_asks {
            Ok
        } else {
            Err
        }(format!(
            "list: top {}, set {made:?}, says {says:?}; on B {b_says:?}; picker {picked:?}",
            top(&entry)
        )),
    )]
}

/// The question with no Swap (the button is the other's last, from `+`)
/// left Swap's row empty over Replace: a hole the height of an answer
/// between the question and the one answer. Replace now stands in Swap's
/// place, and the box is as much shorter.
pub(super) fn ask_no_swap_gap() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_ask_no_swap_gap", Err(why))];
    }
    let vm = view("default");
    let mut entry = Stack::new(crate::screens::open);
    entry.open("key_entry:pad.crouch@+", &vm);
    entry.step(&mut assets, &vm, &keys(&[]));
    pressed(
        &mut entry,
        &["Pad:South", "Released:Pad:South"],
        &vm,
        &mut assets,
    );
    entry.step(&mut assets, &vm, &keys(&[]));
    let swap = entry.extent_of("BTN_OK");
    let other = entry.extent_of("BTN_CANCEL");
    let ok = top(&entry) == crate::screens::bind_more::ASK
        && swap
            .zip(other)
            .is_some_and(|(swap, other)| swap.top == other.top);
    vec![check(
        "pad_ask_no_swap_gap",
        if ok { Ok } else { Err }(format!(
            "top {}; Swap {swap:?}; Replace {other:?}",
            top(&entry)
        )),
    )]
}

/// The pad's Menu presses a question's OK, and on the in-game menu's
/// "Do you really want to quit?" OK quits: a press of Menu (the button
/// that opened the menu) quit the game. There Menu now cancels, as Back
/// does, for either quit (to the desktop, to the main menu); Menu still
/// presses OK on the other questions (the Swap or Replace question).
pub(super) fn quit_menu_cancels() -> Vec<Check> {
    use crate::input::Key;
    use crate::intent::Intent;
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_quit_menu_cancels", Err(why))];
    }
    let vm = view("default");
    let menu_on = |name: &str, assets: &mut Fake| {
        let mut stack = Stack::new(crate::screens::open);
        stack.open(name, &vm);
        stack.step(assets, &vm, &keys(&[]));
        let intents = stack.step(assets, &vm, &keys(&[Key::Accept])).intents;
        (
            intents
                .iter()
                .any(|intent| matches!(intent, Intent::Quit | Intent::Session(_))),
            !stack.is_open(),
        )
    };
    let desktop = menu_on("quit_confirm:desktop", &mut assets);
    let to_menu = menu_on("quit_confirm:menu", &mut assets);
    let ok = desktop == (false, true) && to_menu == (false, true);
    vec![check(
        "pad_quit_menu_cancels",
        if ok { Ok } else { Err }(format!(
            "(quits, closes) on Menu: to the desktop {desktop:?}; to the main menu {to_menu:?}"
        )),
    )]
}

/// The Custom bindings' page (the bindings in use changed from Default's,
/// or from Preset #1's) says what they are based on and how many actions
/// they change, and the preset's own description is back on the very next
/// frame once the change is gone: restored (the bindings match the preset
/// again), saved over Preset #1 (they match it), or saved as a new custom
/// preset (Preset #2, its page shown).
pub(super) fn modified_description_returns() -> Vec<Check> {
    use super::pad_presets::{rows, words};
    use crate::screens::pad_presets::MODIFIED_DESC;
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_modified_description_returns", Err(why))];
    }
    let base = view("default");
    let changed = rows(&[("jump", "none")]);
    let said = |based: &str| {
        MODIFIED_DESC
            .replace("{based}", &format!("Based on {based}"))
            .replace("{count}", "1 change")
    };
    let (from_default, from_custom) = (said("Default"), said("Preset #1"));
    let modified = |vm: &ViewModel, base_name: &str| {
        let mut vm = vm.clone();
        vm.pad_keys.clone_from(&changed);
        vm.pad_preset = String::new();
        vm.pad_matched = Vec::new();
        vm.pad_base = base_name.into();
        vm
    };
    let mut customs = base.clone();
    customs.pad_customs = vec![base.pad_presets[0].1.clone()];
    let mut custom_own = customs.clone();
    custom_own.pad_preset = "custom_1".into();
    custom_own.pad_matched = vec!["custom_1".into()];
    custom_own.pad_base = "custom_1".into();
    let mut saved_new = modified(&customs, "custom_1");
    saved_new.pad_customs.push(changed.clone());
    saved_new.pad_preset = "custom_2".into();
    saved_new.pad_matched = vec!["custom_2".into()];
    saved_new.pad_base = "custom_2".into();
    let mut overwritten = modified(&customs, "custom_1");
    overwritten.pad_customs = vec![changed.clone()];
    overwritten.pad_preset = "custom_1".into();
    overwritten.pad_matched = vec!["custom_1".into()];
    let mut own = base.clone();
    own.pad_matched = vec!["default".into()];
    let default_words = crate::screens::pad_presets::described_for_probe(&base);
    let saved_words = "Your saved controller bindings.";
    // Each: the page before, what it says, the page after, what it says.
    let runs = [
        (
            "restored",
            modified(&base, "default"),
            from_default.as_str(),
            own,
            default_words.as_str(),
        ),
        (
            "overwritten",
            modified(&customs, "custom_1"),
            from_custom.as_str(),
            overwritten,
            saved_words,
        ),
        (
            "saved as new",
            modified(&customs, "custom_1"),
            from_custom.as_str(),
            saved_new,
            saved_words,
        ),
        (
            "custom restored",
            modified(&customs, "custom_1"),
            from_custom.as_str(),
            custom_own,
            saved_words,
        ),
    ];
    let mut seen = Vec::new();
    let mut ok = true;
    for (name, before, said, after, says) in runs {
        let mut stack = Stack::new(crate::screens::open);
        stack.mark_controls();
        stack.open(crate::screens::pad_presets::NAME, &before);
        stack.step(&mut assets, &before, &keys(&[]));
        stack.step(&mut assets, &before, &keys(&[]));
        let was = words(&stack, "LBL_DESC", &before);
        stack.step(&mut assets, &after, &keys(&[]));
        let now = words(&stack, "LBL_DESC", &after);
        let right = was == said && now == says;
        ok &= right;
        seen.push(format!("{name}: {was:?} then {now:?}"));
    }
    vec![check(
        "pad_modified_description_returns",
        verdict(ok, seen.join("; ")),
    )]
}

/// The Bindings tab's shortcuts never take a button the entry is waiting
/// for: View (the presets' dropdown), the left stick's click (Show on
/// Layout), the right stick's click (the switch of sets of controls) and
/// Y (the sections) pressed to bind, each as the game sends
/// it (its key and its raw press in one frame, then its release), bind
/// that button or ask about it, and leave the screen as it was: the
/// Bindings tab on top, or the entry's question, with neither dropdown
/// open and the Layout tab not shown.
pub(super) fn shortcuts_bind() -> Vec<Check> {
    use crate::input::Key;
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_shortcuts_bind", Err(why))];
    }
    let mut vm = view("default");
    // Two sets of controls, so that the right stick's click has a switch
    // to work.
    vm.pad_sets = ["ja", "kjk.kotor.classic_rtwp"]
        .map(|id| crate::vm::PadSet {
            id: id.into(),
            name: id.into(),
            ..Default::default()
        })
        .to_vec();
    vm.pad_set = "ja".into();
    let mut seen = Vec::new();
    let mut good = true;
    for (button, key) in [
        ("Select", Some(Key::Third)),
        ("LeftThumb", None),
        ("RightThumb", None),
        ("North", Some(Key::Second)),
    ] {
        let mut entry = entry_of("Jump", &vm, &mut assets);
        let opened = top(&entry).to_string();
        let press = crate::input::UiInput {
            raw: vec![format!("Pad:{button}")],
            ..keys(&key.into_iter().collect::<Vec<_>>())
        };
        let mut made = set(&entry.step(&mut assets, &vm, &press).intents);
        made.extend(pressed(
            &mut entry,
            &[&format!("Released:Pad:{button}")],
            &vm,
            &mut assets,
        ));
        made.extend(set(&entry.step(&mut assets, &vm, &keys(&[])).intents));
        let after = top(&entry).to_string();
        let open = |tag: &str| entry.state_of(tag, &vm).is_some_and(|state| !state.hidden);
        let dropdowns = after == pad_menu::BINDINGS
            && (open("LST_BIND_PRESETS") || open("LST_SECTIONS") || open("LST_PAD_SETS"));
        let switched =
            (made.iter()).any(|(key, _)| key == crate::screens::key_mapping::PAD_SET_VIEW);
        let bound = made.iter().any(|(_, value)| value.contains(button));
        let asked = after != pad_menu::BINDINGS && after != "key_entry";
        let ok = opened == "key_entry"
            && after != crate::screens::pad_presets::NAME
            && !dropdowns
            && !switched
            && (bound || asked);
        good &= ok;
        seen.push(format!(
            "{button}: from {opened} to {after}, dropdowns {dropdowns}, sets {made:?}"
        ));
    }
    vec![check("pad_shortcuts_bind", verdict(good, seen.join("; ")))]
}

/// The question before a quick load by a tap (`options_in_game::QuickLoad`):
/// No is under the cursor, so A twice, Back and Menu load nothing, and Yes
/// loads the save it was opened for.
pub(super) fn quick_load_asks() -> Vec<Check> {
    use crate::input::Key;
    use crate::intent::{Intent, SessionIntent};
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("quick_load_asks", Err(why))];
    }
    let vm = view("default");
    let name = format!("{}:quick", crate::screens::options_in_game::LOAD_ASK);
    let mut by = |key: Option<Key>| {
        let mut stack = Stack::new(crate::screens::open);
        stack.open(&name, &vm);
        stack.step(&mut assets, &vm, &keys(&[]));
        let focus = stack.focused().map(str::to_string);
        let intents = match key {
            Some(key) => stack.step(&mut assets, &vm, &keys(&[key])).intents,
            None => {
                stack.press("BTN_OK");
                stack.step(&mut assets, &vm, &keys(&[])).intents
            }
        };
        let loads: Vec<Option<String>> = (intents.into_iter())
            .filter_map(|intent| match intent {
                Intent::Session(SessionIntent::Solo { save, .. }) => Some(save),
                _ => None,
            })
            .collect();
        (focus, loads, stack.is_open())
    };
    let kept: Vec<_> = [Key::Activate, Key::Back, Key::Accept]
        .into_iter()
        .map(|key| by(Some(key)))
        .collect();
    let yes = by(None);
    vec![check(
        "quick_load_asks",
        verdict(
            kept.iter().all(|(focus, loads, open)| {
                focus.as_deref() == Some("BTN_CANCEL") && loads.is_empty() && !open
            }) && yes.1 == [Some("quick".to_string())],
            format!("A, Back and Menu: {kept:?}; Yes: {yes:?}"),
        ),
    )]
}
