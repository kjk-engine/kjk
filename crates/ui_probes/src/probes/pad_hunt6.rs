//! Bugs found in the sixth round of testing the controller menu, each
//! checked here so that it stays fixed.

use super::pad_sections::verdict;
use super::paint::Fake;
use super::{Check, check};
use crate::screens::section_filter;

/// A section's name cut short in the section box (`section_filter::labels`)
/// leaves no space before its stop: at 800x600 with the "With guns" switch
/// beside it, "Only in the power wheel" read "Only in the .".
pub(super) fn section_cut_space() -> Vec<Check> {
    use fmt_odyssey::gui::Kind;
    let names = ["Only in the power wheel".to_string()];
    let source = crate::skin::Source::Campaign;
    let mut spaced = Vec::new();
    let mut cuts = 0;
    for width in 30..200 {
        let mut assets = Fake::new();
        let mut list = super::paint::button("LST_X", [20, 60, 300, 200], b"");
        list.kind = Kind::ListBox;
        list.proto = Some(Box::new(super::paint::button(
            "PROTOITEM",
            [20, 60, 300, 20],
            b"",
        )));
        let mut gui = super::menus::root(400, 300, vec![list]);
        section_filter::add(&mut gui, "LST_X", [20, 40, width], 5);
        let labels = section_filter::labels(&gui, &mut assets, source, &names);
        for label in labels {
            let words = String::from_utf8_lossy(&label).into_owned();
            if words.ends_with('.') {
                cuts += 1;
            }
            if words.ends_with(" .") {
                spaced.push(format!("{width}: {words:?}"));
            }
        }
    }
    vec![check(
        "pad_section_cut_space",
        verdict(
            cuts > 0 && spaced.is_empty(),
            format!("{cuts} cut; with a space before the stop: {spaced:?}"),
        ),
    )]
}

/// The pictures in the words beside a row of the controller's Bindings
/// list (`paint::Row::aside_buttons`, "(With guns: [LT] is Aim)") are as
/// tall as the pictures of the row's own buttons: they were drawn as tall
/// as the row, larger than the buttons beside them.
pub(super) fn aside_pictures_sized() -> Vec<Check> {
    use crate::paint::{BindBox, ListView, Painter, Palette, Row};
    use fmt_odyssey::gui::Kind;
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
        aside: vec![[b"(With guns: ".as_slice(), &[mark], b" is Aim)"].concat()],
        aside_buttons: vec!["kjkpad_xbox_lefttrigger2".to_string()],
        commas: true,
        boxes: vec![BindBox {
            badge: Some("kjkpad_xbox_lefttrigger2".to_string()),
            ..BindBox::default()
        }],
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
    let talls: Vec<f32> = (out.quads.iter())
        .filter(|quad| quad.texture != crate::draw::TextureId::WHITE && quad.rect[3] > 4.0)
        .map(|quad| quad.rect[3])
        .collect();
    let alike = talls.len() >= 2 && talls.iter().all(|tall| (tall - talls[0]).abs() < 0.5);
    vec![check(
        "pad_aside_pictures_sized",
        verdict(alike, format!("the pictures' heights {talls:?}")),
    )]
}

/// A's hint on a button the "With guns" view of the Bindings list inherits
/// ("Set under All weapons. X switches to it.") has shorter words for a
/// narrow hint bar, as the switch's own hint has: at 800x600 the bar cut
/// it off at its left edge ("weapons. X switches to it.").
pub(super) fn inherited_hint_shorter() -> Vec<Check> {
    use super::menus::keys;
    use super::pad_presets::{layouts, view};
    use crate::input::Key;
    use crate::screens::key_mapping::INHERITED_HINT;
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_inherited_hint_shorter", Err(why))];
    }
    let mut vm = view("default");
    vm.pad_playing = true;
    vm.gun_view = true;
    let mut stack = crate::screen::Stack::new(crate::screens::open);
    stack.open(crate::screens::pad_menu::BINDINGS, &vm);
    stack.step(&mut assets, &vm, &keys(&[]));
    let mut found = None;
    let mut seen = Vec::new();
    for _ in 0..12 {
        stack.step(&mut assets, &vm, &keys(&[Key::Down]));
        seen.extend(
            (stack.hints(&mut assets, &vm).into_iter())
                .filter(|hint| hint.buttons == ["South"])
                .map(|hint| String::from_utf8_lossy(&hint.words).into_owned()),
        );
        if let Some(hint) = (stack.hints(&mut assets, &vm).into_iter())
            .find(|hint| hint.buttons == ["South"] && hint.words == INHERITED_HINT.as_bytes())
        {
            found = Some(hint);
            break;
        }
    }
    let shorter: Option<Vec<String>> = found.map(|hint| {
        (hint.shorter.iter())
            .map(|words| String::from_utf8_lossy(words).into_owned())
            .collect()
    });
    vec![check(
        "pad_inherited_hint_shorter",
        verdict(
            shorter.as_ref().is_some_and(|shorter| !shorter.is_empty()),
            format!("A's hint's shorter words {shorter:?}; A's hints seen {seen:?}"),
        ),
    )]
}

/// Security's row in the controller's Bindings list says "(Hold X on a
/// lock)" only where a hold of Use's button picks a lock: with another
/// action on X held (Reload on "West:Hold"), X held is that action's
/// (`PadMap::security_hold`), and the row said so wrongly.
pub(super) fn security_note_honest() -> Vec<Check> {
    use super::menus::keys;
    use super::pad_presets::{layouts, row, view};
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_security_note_honest", Err(why))];
    }
    let note = |extra: Option<crate::vm::KeyRow>, assets: &mut Fake| {
        let mut vm = view("default");
        vm.pad_keys
            .retain(|row| !["use", "security", "reload"].contains(&row.action.as_str()));
        vm.pad_keys.push(row("use", "Use", "West"));
        vm.pad_keys.push(row("security", "Security", ""));
        vm.pad_keys.extend(extra);
        let mut stack = crate::screen::Stack::new(crate::screens::open);
        stack.open(crate::screens::pad_menu::BINDINGS, &vm);
        stack.step(assets, &vm, &keys(&[]));
        stack.step(assets, &vm, &keys(&[]));
        (stack.state_of("LST_EventList", &vm))
            .and_then(|state| state.list)
            .and_then(|list| list.rows.into_iter().find(|row| row.text == b"Security"))
            .map(|row| {
                (row.aside.iter())
                    .map(|words| String::from_utf8_lossy(words).into_owned())
                    .collect::<Vec<_>>()
            })
    };
    let free = note(None, &mut assets);
    let taken = note(Some(row("reload", "Reload", "West:Hold")), &mut assets);
    let says = |note: &Option<Vec<String>>| {
        note.as_ref()
            .is_some_and(|words| words.iter().any(|words| words.contains("on a lock")))
    };
    vec![check(
        "pad_security_note_honest",
        verdict(
            says(&free) && taken.is_some() && !says(&taken),
            format!("Security's note with X free {free:?}, with X held Reload's {taken:?}"),
        ),
    )]
}

/// The Layout tab's panel for a button names a long hold as one (Quick
/// load on LB with Start held long): "With LB, hold (long)", as its
/// callout says "long hold"; it said "With LB, hold", as for any hold.
pub(super) fn panel_long_hold() -> Vec<Check> {
    use super::menus::keys;
    use super::pad_presets::{layouts, row, view};
    use crate::screens::pad_presets;
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_panel_long_hold", Err(why))];
    }
    let mut vm = view("default");
    vm.pad_keys
        .retain(|row| !["quick_save", "quick_load"].contains(&row.action.as_str()));
    vm.pad_keys
        .push(row("quick_save", "Quick save", "LB+Start"));
    vm.pad_keys
        .push(row("quick_load", "Quick load", "LB+Start:Hold"));
    vm.pad_presets[0].1.clone_from(&vm.pad_keys);
    let mut stack = crate::screen::Stack::new(crate::screens::open);
    stack.open(pad_presets::NAME, &vm);
    stack.step(&mut assets, &vm, &keys(&[]));
    stack.press("BTN_PAD_Start");
    stack.step(&mut assets, &vm, &keys(&[]));
    stack.step(&mut assets, &vm, &keys(&[]));
    let rows: Vec<(String, String)> = (stack.state_of(pad_presets::SLOTS, &vm))
        .and_then(|state| state.list)
        .map_or_else(Vec::new, |list| {
            (list.rows.iter())
                .map(|row| {
                    (
                        String::from_utf8_lossy(&row.text).into_owned(),
                        String::from_utf8_lossy(row.value.as_deref().unwrap_or(b"")).into_owned(),
                    )
                })
                .collect()
        });
    let load = rows.iter().find(|(_, value)| value == "Quick load");
    vec![check(
        "pad_panel_long_hold",
        verdict(
            load.is_some_and(|(way, _)| way.ends_with("hold (long)")),
            format!("the panel's rows {rows:?}"),
        ),
    )]
}

/// The controller's key entry for Quick load, an action only on a long
/// hold, says any button pressed binds its long hold, and names its button
/// now as the list does, "(long hold)": it said "Click a button to bind a
/// click" and "(hold)", though a click binds the long hold too.
pub(super) fn long_hold_entry() -> Vec<Check> {
    use super::menus::keys;
    use super::pad_presets::{layouts, row, view};
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_long_hold_entry", Err(why))];
    }
    let mut vm = view("default");
    vm.pad_keys.retain(|row| row.action != "quick_load");
    vm.pad_keys
        .push(row("quick_load", "Quick load", "LB+Start:Hold"));
    vm.pad_playing = true;
    let mut entry = crate::screen::Stack::new(crate::screens::open);
    entry.open(crate::screens::pad_menu::BINDINGS, &vm);
    entry.step(&mut assets, &vm, &keys(&[]));
    entry.open("key_entry:pad.quick_load", &vm);
    entry.step(&mut assets, &vm, &keys(&[]));
    let words = (entry.state_of("LB_MESSAGE", &vm))
        .and_then(|state| {
            state.text.or(state
                .list
                .map(|list| list.rows.iter().flat_map(|row| row.text.clone()).collect()))
        })
        .map(|words| String::from_utf8_lossy(&words).into_owned())
        .unwrap_or_else(String::new);
    vec![check(
        "pad_long_hold_entry",
        verdict(
            words.contains("long hold") && !words.contains("bind a click"),
            format!("{words:?}"),
        ),
    )]
}

/// The chord modifier with the attack's button is named by what it makes
/// (`pad_presets::under_block`) by every button Block and the attack are
/// on, not their first alone: with Block on LT and on LB too, LB with RT
/// still blocks first, so it is the perfect block, not the kata; with the
/// attack on RB and on RT too, LB with RT is still the attack's.
pub(super) fn under_block_more() -> Vec<Check> {
    use super::pad_presets::row;
    use crate::screens::pad_presets::under_block;
    let with_more = |mut row: crate::vm::KeyRow, more: &str| {
        row.more = vec![more.to_string()];
        row
    };
    let rows = |block: crate::vm::KeyRow, attack: crate::vm::KeyRow| {
        vec![
            row("modifier", "Chord modifier", "LeftTrigger"),
            block,
            attack,
        ]
    };
    let blocked = under_block(
        &rows(
            with_more(row("block", "Block", "LeftTrigger2"), "LeftTrigger"),
            row("attack", "Attack", "RightTrigger2"),
        ),
        "LB+RightTrigger2",
    );
    let attacked = under_block(
        &rows(
            row("block", "Block", "LeftTrigger"),
            with_more(row("attack", "Attack", "RightTrigger"), "RightTrigger2"),
        ),
        "LB+RightTrigger2",
    );
    let kata = under_block(
        &rows(
            row("block", "Block", "LeftTrigger2"),
            row("attack", "Attack", "RightTrigger2"),
        ),
        "LB+RightTrigger2",
    );
    vec![check(
        "pad_under_block_more",
        verdict(
            blocked == Some(true) && attacked == Some(true) && kata == Some(false),
            format!(
                "Block on LT and LB {blocked:?}, the attack on RB and RT {attacked:?}, LT Block {kata:?}"
            ),
        ),
    )]
}

/// Unbinding an action always needs the hold: the question a button
/// another action has asks (`bind_more::ask_word`, `pick_word`) offers no
/// Swap where swapping would leave that action with no button (its only
/// button, with nothing given back: "+ Add", an empty box), and its other
/// answer is had by the hold alone. Where the box gives a button back,
/// Swap stays.
pub(super) fn swap_never_unbinds() -> Vec<Check> {
    use super::pad_presets::row;
    use crate::screens::bind_more::ask_word;
    use crate::screens::key_mapping::{Asking, At, Device};
    use crate::vm::ViewModel;
    let rows = vec![
        row("modifier", "Chord modifier", "LeftTrigger"),
        row("crouch", "Crouch", "East"),
        row("jump", "Jump", "South"),
        row("report", "Report a bug", ""),
    ];
    let vm = ViewModel {
        pad_keys: rows.clone(),
        pad_playing: true,
        pad_kind: "xbox".into(),
        ..ViewModel::default()
    };
    let word = |action: &str, at: At| {
        let asking = Asking {
            device: Device::Pad,
            action,
            current: rows
                .iter()
                .find(|row| row.action == action)
                .map_or("", |row| row.key.as_str()),
            rows: &rows,
            gun: false,
            at,
        };
        let others = asking.others("East");
        ask_word(&asking, "", "East", &others, &vm)
    };
    // The flags line: `N` no Swap, `H` the other answer held.
    let flags = |word: String| word.lines().nth(2).unwrap_or("").to_string();
    let added = flags(word("jump", At::Add));
    let empty = flags(word("report", At::Box(0)));
    let swapped = flags(word("jump", At::Box(0)));
    vec![check(
        "pad_swap_never_unbinds",
        verdict(
            added.contains('N')
                && added.contains('H')
                && empty.contains('N')
                && empty.contains('H')
                && !swapped.contains('N'),
            format!("flags: + Add {added:?}, an empty box {empty:?}, Jump's box {swapped:?}"),
        ),
    )]
}

/// The controller's action bar setup page tags each set of slots with
/// the buttons its chord holds before the face button, and no words
/// (`action_bar::group_heads`): "LB" over slots 1 to 4 and "LB + RB" over
/// 5 to 8, as bound, and no tag for a set the pad does not reach or
/// whose slots are bound apart. Each slot keeps its face button alone
/// (`action_bar::split_badge`).
pub(super) fn bar_setup_heads() -> Vec<Check> {
    use crate::screens::action_bar::{group_heads, split_badge};
    use crate::vm::{BarSetupView, BarSlot, KeyLabel};
    let faces = ["south", "east", "west", "north"];
    let slot = |badge: String| BarSlot {
        key: KeyLabel {
            badge: Some(badge),
            ..KeyLabel::default()
        },
        ..BarSlot::default()
    };
    let view = |second: &str| BarSetupView {
        slots: (faces
            .iter()
            .map(|face| slot(format!("kjkpad_xbox_lb+{face}"))))
        .chain(
            faces
                .iter()
                .map(|face| slot(format!("kjkpad_xbox_{second}+{face}"))),
        )
        .chain([BarSlot::default(), BarSlot::default()])
        .collect(),
        ..BarSetupView::default()
    };
    let bound = group_heads(&view("lb+rb"));
    let moved = group_heads(&view("lb+lt"));
    let mut unreached = view("lb+rb");
    for slot in unreached.slots.iter_mut().skip(4) {
        slot.unreached = true;
    }
    let unreached = group_heads(&unreached);
    let mut apart = view("lb+rb");
    if let Some(slot) = apart.slots.get_mut(5) {
        slot.key.badge = Some("kjkpad_xbox_rb+east".into());
    }
    let apart = group_heads(&apart);
    let face = split_badge("kjkpad_xbox_lb+rb+south");
    let single = split_badge("kjkpad_xbox_south");
    let head = |name: &str| Some(format!("kjkpad_xbox_{name}"));
    let ok = bound == [head("lb"), head("lb+rb")]
        && moved == [head("lb"), head("lb+lt")]
        && unreached == [head("lb"), None]
        && apart == [head("lb"), None]
        && face == Some(("kjkpad_xbox_lb+rb".into(), "kjkpad_xbox_south".into()))
        && single.is_none();
    vec![check(
        "pad_bar_setup_heads",
        verdict(
            ok,
            format!(
                "bound {bound:?}, moved {moved:?}, unreached {unreached:?}, apart {apart:?}, split {face:?}, single {single:?}"
            ),
        ),
    )]
}

/// The Layout tab's picker offers Second set (`pad_presets::picks`) on a
/// slot held with the chord modifier alone (`pad_presets::set_slot`), and
/// the second set's own slots (5 to 8) nowhere. Picked on another held
/// chord that an action has, and swapped, it moves there: slots 5 to 8
/// follow it in the callouts, and its old chord (LB with RB held) opens
/// them no more, as the action given it has it. Picked on a free held
/// chord, it is added beside the old one.
pub(super) fn picker_second_set() -> Vec<Check> {
    use super::pad_presets::{row, set_rows, view};
    use crate::screens::key_mapping::{Asking, At, Device, Taken, second_set_in};
    use crate::screens::pad_presets::{Pick, PickAnswer, Slot, callouts, pick_answer, picks};
    use crate::vm::KeyRow;
    let vm = view("default");
    let mut rows = set_rows(&vm.pad_keys);
    // Free look (hold) on LB with the D-pad's up held, as by default.
    if let Some(look) = rows.iter_mut().find(|row| row.action == "freelook") {
        look.key = "LB+DPadUp:Hold".into();
    } else {
        rows.push(row("freelook", "Free look (hold)", "LB+DPadUp:Hold"));
    }
    let offered = |rows: &[KeyRow], slot: Slot| -> Vec<String> {
        (picks(rows, slot).into_iter())
            .filter_map(|pick| match pick {
                Pick::Action(at) => Some(rows[at].action.clone()),
                _ => None,
            })
            .filter(|action| {
                ["second_set", "bar_5", "bar_6", "bar_7", "bar_8"].contains(&action.as_str())
            })
            .collect()
    };
    let shape = |chorded: bool, held: bool, wheel: bool| Slot {
        chorded,
        held,
        wheel,
    };
    let shapes = [
        ("tap", shape(false, false, false)),
        ("hold", shape(false, true, false)),
        ("with LB", shape(true, false, false)),
        ("with LB, hold", shape(true, true, false)),
        ("in the wheel", shape(false, false, true)),
    ]
    .map(|(name, slot)| (name, offered(&rows, slot)));
    let only_held_chord = shapes.iter().all(|(name, offered)| {
        if *name == "with LB, hold" {
            offered == &["second_set".to_string()]
        } else {
            offered.is_empty()
        }
    });
    let apply = |rows: &[KeyRow], changes: &[(String, String)]| -> Vec<KeyRow> {
        let mut rows = rows.to_vec();
        for (key, value) in changes {
            let Some(action) = key.strip_prefix("pad.") else {
                continue;
            };
            if let Some(row) = rows
                .iter_mut()
                .find(|row| row.action == action && !row.also)
            {
                let mut keys = value.split(',').map(str::to_string);
                row.key = keys.next().unwrap_or_else(String::new);
                row.more = keys.collect();
            }
        }
        rows
    };
    let set = rows
        .iter()
        .find(|row| row.action == "second_set")
        .cloned()
        .unwrap_or_else(|| row("second_set", "Second set", ""));
    // On Free look's chord: the question, and Swap.
    let new = "LB+DPadUp:Hold";
    let asked = matches!(
        pick_answer(&rows, &set, new, (false, At::Add), &vm, "Default"),
        PickAnswer::Ask(_)
    );
    let swapping = Asking {
        device: Device::Pad,
        action: "second_set",
        current: &set.key,
        rows: &rows,
        gun: false,
        at: At::Box(0),
    };
    let others = swapping.others(new);
    let changes = swapping.settings_as(new, &others, Taken::Swap);
    let moved = apply(&rows, &changes);
    let key_of = |rows: &[KeyRow], action: &str| {
        (rows.iter())
            .find(|row| row.action == action && !row.also)
            .map(|row| crate::screens::key_mapping::row_keys(row).join(","))
            .unwrap_or_else(String::new)
    };
    let set_now = key_of(&moved, "second_set");
    let look_now = key_of(&moved, "freelook");
    let chord = second_set_in(&moved).map(str::to_string);
    let line_of = |rows: &[KeyRow], button: &str, words: &str| {
        (callouts(rows, rows, &vm).iter())
            .filter(|callout| callout.button == button)
            .flat_map(|callout| callout.chorded.iter().chain(&callout.alone))
            .any(|segment| fmt_odyssey::code_page(&segment.words).contains(words))
    };
    let callouts_moved = line_of(&moved, "DPadUp", "Action bar 5-8")
        && !line_of(&moved, "RightTrigger", "Action bar 5-8")
        && line_of(&moved, "South", "Action bar slot 5");
    let swapped = asked
        && set_now == new
        && look_now == "LB+RightTrigger:Hold"
        && chord
            .as_deref()
            .is_some_and(|chord| chord.ends_with("DPadUp"));
    // On a free held chord: added beside the old one.
    let free = "LB+DPadRight:Hold";
    let added = match pick_answer(&rows, &set, free, (false, At::Add), &vm, "Default") {
        PickAnswer::Made(changes) => key_of(&apply(&rows, &changes), "second_set"),
        PickAnswer::Ask(_) => "asked".into(),
    };
    let ok = only_held_chord
        && swapped
        && callouts_moved
        && added == format!("LB+RightTrigger:Hold,{free}");
    vec![check(
        "pad_picker_second_set",
        verdict(
            ok,
            format!(
                "offered {shapes:?}; swapped onto {new}: asked {asked}, Second set {set_now:?} (chord {chord:?}), Free look {look_now:?}, callouts moved {callouts_moved}; on a free chord {added:?}"
            ),
        ),
    )]
}

/// Every label of the action bar's second set follows Second set wherever
/// it is bound: on LB with LT held, on LB with the D-pad's down held, on
/// both RB's chord and LT's, and unbound.
/// - The callout of each button holding it reads "With LB, keep held:
///   Action bar 5-8", and RB's no longer does where it has gone; RB's
///   "With LB: Next feat" stays.
/// - Each face button's line names the chord ("With LB + LT: Action bar
///   slot 5", shortened "LB+LT: Slot 5"), each chord where it has two,
///   and none while it is unbound.
/// - The Bindings list's row of slot 5 shows the chord's buttons.
pub(super) fn set_moved_labels() -> Vec<Check> {
    use super::pad_presets::{Fixed, set_rows, view};
    use crate::components::pad_diagram;
    use crate::screens::key_mapping::{pad_shown_of, spread};
    use crate::screens::pad_presets::callouts;
    let mut base = view("default");
    for (button, name) in [("DPadDown", "Down"), ("South", "A"), ("North", "Y")] {
        base.pad_names.push((button.into(), name.into()));
    }
    // Every line of the callouts, by button, full and shortened; the
    // Bindings list's slot 5 box; the lines cut short at 800x600 and
    // 1920x1080.
    let seen = |set: &str, more: &[&str]| {
        let mut rows = set_rows(&base.pad_keys);
        if let Some(row) = rows.iter_mut().find(|row| row.action == "second_set") {
            row.key = set.into();
            row.more = more.iter().map(|key| key.to_string()).collect();
        }
        // Taken from what had the chord (Replace).
        for row in rows
            .iter_mut()
            .filter(|row| row.action != "second_set" && row.key == set)
        {
            row.key = String::new();
        }
        let rows = spread(&rows);
        let vm = crate::vm::ViewModel {
            pad_keys: rows.clone(),
            ..base.clone()
        };
        let drawn = callouts(&rows, &rows, &vm);
        let short = pad_diagram::shortened(&drawn);
        let lines = |callouts: &[pad_diagram::Callout]| -> Vec<(String, String)> {
            (callouts.iter())
                .flat_map(|callout| {
                    (callout.alone.iter().chain(&callout.chorded)).map(|segment| {
                        (
                            callout.button.clone(),
                            fmt_odyssey::code_page(&segment.words),
                        )
                    })
                })
                .collect()
        };
        let slot5 = (rows.iter())
            .find(|row| row.action == "bar_5")
            .map(|row| pad_shown_of("bar_5", &row.key, &vm))
            .and_then(|(words, _)| words)
            .map(|words| fmt_odyssey::code_page(&words))
            .unwrap_or_else(String::new);
        let mut cut = Vec::new();
        for (width, height) in [(617.0, 242.0), (1480.0, 525.0)] {
            for kind in crate::icons::Kind::ALL {
                let mut measure = Fixed {
                    letter: 10.0,
                    line: 17.0,
                };
                let plan = pad_diagram::plan_kind(
                    [92.0, 186.0, width, height],
                    &drawn,
                    kind,
                    &mut measure,
                );
                for label in &plan.labels {
                    for (_, pieces) in &label.lines {
                        let words: Vec<u8> = (pieces.iter())
                            .flat_map(|piece| piece.words.iter().copied())
                            .collect();
                        let words = fmt_odyssey::code_page(&words);
                        if words.contains("...") && words.contains("Slot") {
                            cut.push(format!("{} {width}: {words}", kind.key()));
                        }
                    }
                }
            }
        }
        (lines(&drawn), lines(&short), slot5, cut)
    };
    let has = |lines: &[(String, String)], button: &str, words: &str| {
        lines.iter().any(|(on, line)| on == button && line == words)
    };
    let set_lines = |lines: &[(String, String)]| -> Vec<(String, String)> {
        (lines.iter())
            .filter(|(_, line)| line.contains("Action bar") || line.contains("Slot 5"))
            .cloned()
            .collect()
    };
    let rb_kept = |lines: &[(String, String)]| {
        has(lines, "RightTrigger", "With LB: Next feat") && has(lines, "RightTrigger", "Kick")
    };
    let mut wrong = Vec::new();
    let mut report = Vec::new();
    // Each case: its name, Second set's chord and its others, the
    // buttons holding it, and A's line, shortened line and slot 5 box.
    type Case<'a> = (
        &'a str,
        &'a str,
        &'a [&'a str],
        &'a [&'a str],
        &'a str,
        &'a str,
        &'a str,
    );
    let cases: [Case; 3] = [
        (
            "LB+LT held",
            "LB+LeftTrigger2:Hold",
            &[],
            &["LeftTrigger2"],
            "With LB + LT: Action bar slot 5",
            "LB+LT: Slot 5",
            "With LB+LT:",
        ),
        (
            "LB+Down held",
            "LB+DPadDown:Hold",
            &[],
            &["DPadDown"],
            "With LB + Down: Action bar slot 5",
            "LB+Down: Slot 5",
            "With LB+Down:",
        ),
        (
            "LB+RB and LB+LT held",
            "LB+RightTrigger:Hold",
            &["LB+LeftTrigger2:Hold"],
            &["RightTrigger", "LeftTrigger2"],
            "With LB + RB or LB + LT: Action bar slot 5",
            "LB+RB or LB+LT: Slot 5",
            "With LB+RB:",
        ),
    ];
    for (name, set, more, holders, face, face_short, slot5_words) in cases {
        let (lines, short, slot5, cut) = seen(set, more);
        let holds = |button: &str| has(&lines, button, "With LB, keep held: Action bar 5-8");
        let ok = holders.iter().all(|button| holds(button))
            && (holders.contains(&"RightTrigger") || !holds("RightTrigger"))
            && rb_kept(&lines)
            && has(&lines, "South", face)
            && has(&lines, "North", &face.replace("slot 5", "slot 8"))
            && has(&short, "South", face_short)
            // No stale "LB + RB" where Second set has left RB.
            && (holders.contains(&"RightTrigger")
                || !(lines.iter().chain(&short)).any(|(_, line)| {
                    line.contains("LB + RB") || line.contains("LB+RB")
                }))
            && slot5 == slot5_words
            && cut.is_empty();
        if !ok {
            wrong.push(name);
        }
        report.push(format!(
            "{name}: {:?}, short A {:?}, slot 5 {slot5:?}, cut {cut:?}",
            set_lines(&lines),
            set_lines(&short)
                .into_iter()
                .filter(|(on, _)| on == "South")
                .collect::<Vec<_>>()
        ));
    }
    let (lines, short, slot5, _) = seen("", &[]);
    let none = set_lines(&lines).is_empty() && set_lines(&short).is_empty();
    if !(none && slot5 == "With Second set:" && rb_kept(&lines)) {
        wrong.push("unbound");
    }
    report.push(format!(
        "unbound: {:?}, slot 5 {slot5:?}",
        set_lines(&lines)
    ));
    vec![check(
        "pad_set_moved_labels",
        verdict(
            wrong.is_empty(),
            format!("wrong {wrong:?}; {}", report.join("; ")),
        ),
    )]
}

/// A picture in the words beside a row of the controller's Bindings list
/// closes up to a closing bracket after it, as a word does: Aim's row read
/// "(With guns: [LT] )", a gap before the bracket (`paint::gap_after`). A
/// word after a picture keeps its room.
pub(super) fn aside_bracket_closes() -> Vec<Check> {
    use crate::paint::{ListView, Painter, Palette, Row};
    use fmt_odyssey::gui::Kind;
    let picture = "kjkpad_xbox_lefttrigger2";
    // Where the picture stands, its left.
    let gap = |after: &[u8]| {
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
            text: b"Aim".to_vec(),
            aside: vec![[b"(With guns: ".as_slice(), &[mark], after].concat()],
            aside_buttons: vec![picture.to_string()],
            commas: true,
            boxes: vec![crate::paint::BindBox {
                badge: Some("kjkpad_xbox_south".to_string()),
                ..crate::paint::BindBox::default()
            }],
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
        (out.quads.iter())
            .find(|quad| Some(quad.texture) == id)
            .map(|quad| quad.rect[0])
    };
    // The aside ends at the row's right, so the picture stands further
    // left by what follows it: before "x)" by the letter and its room more
    // than before ")".
    let letter = Fake::new().font.measure(b"x");
    let room = gap(b")")
        .zip(gap(b"x)"))
        .map(|(closed, worded)| closed - worded - letter);
    let fine = room.is_some_and(|room| (room - 4.0).abs() < 0.5);
    vec![check(
        "pad_aside_bracket_closes",
        verdict(
            fine,
            format!(
                "the room after the picture before a word, more than before a bracket: {room:?}"
            ),
        ),
    )]
}

/// A picture among a row's own words (`paint::Row::buttons`) closes up to
/// a stop or bracket after it as one in an aside does (`paint::gap_after`,
/// one rule for both): the key entry's prompt read "It trades bindings
/// with [LB] .", its words on a held button "You are holding [LB] .", and
/// a panel row's "With [LB] :". A word after a picture keeps its room. The
/// words after it start where `paint::row_wide`, which measures rows, puts
/// them, so measuring and drawing agree.
pub(super) fn row_stop_closes() -> Vec<Check> {
    use crate::paint::{ListView, Painter, Palette, Row};
    use fmt_odyssey::gui::Kind;
    // The room between the picture and the first letter after it.
    let gap = |words: &str| {
        let label = words.replace("{button}", "{LeftTrigger}");
        let vm = crate::vm::ViewModel {
            pad_kind: "xbox".into(),
            ..crate::vm::ViewModel::default()
        };
        let (text, buttons) = crate::screens::key_mapping::button_words(&label, &vm);
        let mut fake = Fake::new();
        let proto = super::paint::button("PROTOITEM", [0, 0, 700, 24], b"");
        let wide = crate::paint::row_wide(
            &mut fake,
            crate::skin::Source::Campaign,
            &proto,
            &text,
            &buttons,
        );
        let mut painter = Painter::new(&mut fake, Palette::k1());
        let list = fmt_odyssey::gui::Control {
            kind: Kind::ListBox,
            proto: Some(Box::new(proto)),
            ..super::paint::button("LST_EventList", [0, 0, 700, 200], b"")
        };
        let row = Row {
            text,
            buttons: buttons.clone(),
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
        let id = buttons.first().and_then(|name| {
            crate::draw::Textures::texture(&mut fake, crate::skin::Source::Campaign, name)
        });
        let right = (out.quads.iter())
            .find(|quad| Some(quad.texture) == id)
            .map(|quad| quad.rect[0] + quad.rect[2])?;
        // The words after the picture end the row, so they start their own
        // width before its end (`row_wide`, from the row's left at 0).
        let rest = label.rsplit_once('}').map_or("", |(_, rest)| rest);
        let rest = rest.strip_prefix(' ').unwrap_or(rest);
        let start = wide? - Fake::new().font.measure(rest.as_bytes());
        Some(start - right)
    };
    let prompt = gap("It trades bindings with {button}.");
    let held = gap("You are holding {button}. Press another button.");
    let with = gap(&crate::screens::key_mapping::WITH_WORDS.replace("{with}", "{button}"));
    let worded = gap("Hold {button} with a button.");
    let closed = |shown: Option<f32>| shown.is_some_and(|gap| gap.abs() < 0.5);
    let fine =
        closed(prompt) && closed(held) && closed(with) && worded.is_some_and(|gap| gap >= 3.5);
    vec![check(
        "pad_row_stop_closes",
        verdict(
            fine,
            format!(
                "the room after the picture: prompt {prompt:?}, \
                 held {held:?}, \"With [LB]:\" {with:?}, before a word {worded:?}"
            ),
        ),
    )]
}
