//! A controller action on more than one button (`key_mapping::MAX_BUTTONS`,
//! `bind_more`): what a button pressed for it sets, the question when the
//! button is another action's, and how the Bindings list shows them.

use super::menus::keys;
use super::pad_presets::{layouts, row, set, top, view};
use super::pad_sections::verdict;
use super::paint::Fake;
use super::{Check, check};
use crate::input::{Key, UiInput};
use crate::screen::Stack;
use crate::screens::bind_more;
use crate::screens::key_mapping::{Asking, At, Device, MAX_BUTTONS, Refused, Taken, row_cap};
use crate::screens::{key_mapping, pad_menu};
use crate::vm::{KeyRow, ViewModel};

/// One frame with the presses by name `raw`.
fn raw(names: &[&str]) -> UiInput {
    UiInput {
        raw: names.iter().map(|name| name.to_string()).collect(),
        ..keys(&[])
    }
}

/// `row` with more buttons (`KeyRow::more`).
fn more(mut row: KeyRow, more: &[&str]) -> KeyRow {
    row.more = more.iter().map(|key| key.to_string()).collect();
    row
}

/// A few rows: Jump on A and the D-pad's up, Kick on RB alone, Lock-On
/// on RS, Saber style on the D-pad's down and LS, Block on the chord
/// modifier's LB.
fn rows() -> Vec<KeyRow> {
    vec![
        row("modifier", "Chord modifier", "LeftTrigger"),
        more(row("jump", "Jump", "South"), &["DPadUp"]),
        row("kick", "Kick", "RightTrigger"),
        row("lock_on", "Lock-On", "RightThumb"),
        more(
            row("saber_style", "Saber style", "DPadDown"),
            &["LeftThumb"],
        ),
        row("block", "Block", "LeftTrigger"),
        row("crouch", "Crouch (hold)", "East"),
    ]
}

fn asking<'a>(rows: &'a [KeyRow], action: &'a str, at: At) -> Asking<'a> {
    let current = (rows.iter())
        .find(|row| row.action == action)
        .and_then(|row| match at {
            At::Box(0) => Some(row.key.as_str()),
            At::Box(at) => row.more.get(at - 1).map(String::as_str),
            At::Add => None,
        })
        .unwrap_or("");
    Asking {
        device: Device::Pad,
        action,
        current,
        rows,
        gun: false,
        at,
    }
}

/// What a button pressed for an action sets (`Asking::settings_as`):
/// - Swap on a box gives the other action that box's old button alone,
///   and leaves the action's other buttons as they were.
/// - Replace moves the button: in a box it takes that box's place, on
///   the `+` the action has it beside its others; the other has it no
///   more.
/// - It is refused where the button is the other's only one (that reason
///   first) or the action has `MAX_BUTTONS` already.
/// - A free button on the `+` is added at once, and in a box it replaces
///   that box's.
/// - Unbinding a box clears it alone; the last leaves none.
/// - Block and the chord modifier never ask, either way, and the chord
///   modifier has one button.
pub(super) fn settings() -> Vec<Check> {
    let rows = rows();
    let mut seen = Vec::new();
    let mut ok = true;
    let mut case = |name: &str, got: Vec<(String, String)>, want: &[(&str, &str)]| {
        let good = got.len() == want.len()
            && got
                .iter()
                .zip(want)
                .all(|((key, value), (k, v))| key == k && value == v);
        ok &= good;
        seen.push(format!("{name}: {got:?}"));
    };
    // Jump's first box pressed with RB, Kick's only.
    let jump = asking(&rows, "jump", At::Box(0));
    let others = jump.others("RightTrigger");
    let kick_only = jump.add_refused("RightTrigger", &others);
    case(
        "swap jump box 0 with kick",
        jump.settings_as("RightTrigger", &others, Taken::Swap),
        &[("pad.kick", "South"), ("pad.jump", "RightTrigger,DPadUp")],
    );
    // Saber style's second box pressed with RS: Lock-On takes LS alone.
    let style = asking(&rows, "saber_style", At::Box(1));
    let others = style.others("RightThumb");
    case(
        "swap saber style box 1 with lock-on",
        style.settings_as("RightThumb", &others, Taken::Swap),
        &[
            ("pad.lock_on", "LeftThumb"),
            ("pad.saber_style", "DPadDown,RightThumb"),
        ],
    );
    // Kick on two buttons: Replace on Jump's first box puts RB in its
    // place and takes it from Kick; on the `+` Jump keeps its buttons.
    let mut two = rows.clone();
    two[2] = more(row("kick", "Kick", "RightTrigger"), &["North"]);
    let jump = asking(&two, "jump", At::Box(0));
    let others = jump.others("RightTrigger");
    let free_to_add = jump.add_refused("RightTrigger", &others);
    case(
        "replace in jump's box 0 takes kick's RB",
        jump.settings_as("RightTrigger", &others, Taken::Replace),
        &[("pad.kick", "North"), ("pad.jump", "RightTrigger,DPadUp")],
    );
    let jump_add = asking(&two, "jump", At::Add);
    case(
        "replace on + adds kick's RB to jump",
        jump_add.settings_as(
            "RightTrigger",
            &jump_add.others("RightTrigger"),
            Taken::Replace,
        ),
        &[
            ("pad.kick", "North"),
            ("pad.jump", "South,DPadUp,RightTrigger"),
        ],
    );
    // Jump at three buttons: full, unless the button is the other's last.
    let mut full = two.clone();
    full[1] = more(row("jump", "Jump", "South"), &["DPadUp", "DPadLeft"]);
    let jump_full = asking(&full, "jump", At::Box(0));
    let refused_full = jump_full.add_refused("RightTrigger", &jump_full.others("RightTrigger"));
    let mut both = rows.clone();
    both[1] = full[1].clone();
    let jump_both = asking(&both, "jump", At::Box(0));
    let refused_both = jump_both.add_refused("RightTrigger", &jump_both.others("RightTrigger"));
    // A free button: on the `+` added, in a box in its place.
    let jump = asking(&rows, "jump", At::Add);
    let others = jump.others("DPadRight");
    case(
        "free button on +",
        jump.settings_as("DPadRight", &others, Taken::Swap),
        &[("pad.jump", "South,DPadUp,DPadRight")],
    );
    let jump = asking(&rows, "jump", At::Box(1));
    case(
        "free button in box 1",
        jump.settings("DPadRight", &[]),
        &[("pad.jump", "South,DPadRight")],
    );
    // Unbinding: the box alone, and the last leaves none.
    case(
        "unbind jump box 0",
        asking(&rows, "jump", At::Box(0)).settings("", &[]),
        &[("pad.jump", "DPadUp")],
    );
    case(
        "unbind kick's last",
        asking(&rows, "kick", At::Box(0)).settings("", &[]),
        &[("pad.kick", "none")],
    );
    // Block and the chord modifier, both ways: no question.
    let block = asking(&rows, "block", At::Box(0));
    let modifier = asking(&rows, "modifier", At::Box(0));
    let pair = block.others("LeftTrigger").is_empty()
        && modifier.others("LeftTrigger").is_empty()
        && block.others("RightTrigger").len() == 1
        && modifier.others("RightTrigger").is_empty();
    let caps = (
        row_cap(&rows[0], Device::Pad),
        row_cap(&rows[1], Device::Pad),
    );
    let refusals = kick_only == Some(Refused::Last("Kick".to_string()))
        && free_to_add.is_none()
        && refused_full == Some(Refused::Full)
        && refused_both == Some(Refused::Last("Kick".to_string()));
    ok &= refusals && pair && caps == (1, MAX_BUTTONS);
    seen.push(format!(
        "refused: kick's only {kick_only:?}, kick's second {free_to_add:?}, jump full \
         {refused_full:?}, both {refused_both:?}; Block/modifier no question {pair}; caps {caps:?}"
    ));
    vec![check("pad_dup_settings", verdict(ok, seen.join("; ")))]
}

/// The default view with Jump on A and the D-pad's up, in the "Guns"
/// view where `gun`.
fn dup_view(gun: bool) -> ViewModel {
    let mut vm = view("default");
    for row in &mut vm.pad_keys {
        if row.action == "jump" {
            row.more = vec!["DPadUp".to_string()];
        }
    }
    vm.gun_view = gun;
    vm
}

/// The stack with `screen` open on `vm`, two frames taken.
fn opened(screen: &str, vm: &ViewModel, assets: &mut Fake) -> Stack {
    let mut stack = Stack::new(crate::screens::open);
    stack.open(screen, vm);
    stack.step(assets, vm, &keys(&[]));
    stack.step(assets, vm, &keys(&[]));
    stack
}

fn list_rows(stack: &Stack, vm: &ViewModel) -> Vec<crate::paint::Row> {
    stack
        .state_of("LST_EventList", vm)
        .and_then(|state| state.list)
        .map_or_else(Vec::new, |list| list.rows)
}

fn at(rows: &[crate::paint::Row], label: &str) -> Option<usize> {
    rows.iter()
        .position(|row| String::from_utf8_lossy(&row.text) == label)
}

/// The Bindings list's question when the key entry for one more button of
/// an action on two (`bind_more::ASK`) is given a button Kick has: where Kick's RB is its only button, no Swap (it would
///   leave Kick with none, as "+" gives nothing back), Replace
///   focused and dimmed for a hold with its reason, a tap of A sets
///   nothing, and Back sets nothing.
pub(super) fn rows_and_question() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_dup_rows", Err(why))];
    }
    let mut seen = Vec::new();
    let mut ok = true;
    let vm = dup_view(false);
    // The key entry for one more, a button of Kick's pressed: the question.
    let mut entry = Stack::new(crate::screens::open);
    entry.open(pad_menu::BINDINGS, &vm);
    entry.step(&mut assets, &vm, &keys(&[]));
    entry.open("key_entry:pad.jump@+", &vm);
    entry.step(&mut assets, &vm, &keys(&[]));
    let mut frames = Vec::new();
    for frame in [
        raw(&["Pad:RightTrigger"]),
        raw(&["Released:Pad:RightTrigger"]),
        keys(&[]),
    ] {
        frames.extend(entry.step(&mut assets, &vm, &frame).intents);
    }
    let asked = top(&entry) == bind_more::ASK && set(&frames).is_empty();
    ok &= asked;
    seen.push(format!("entry for + on RB: top {}", top(&entry)));
    if asked {
        let cancel = entry.state_of("BTN_CANCEL", &vm);
        // Dimmed for a hold (`question::Question::holds`), not greyed out.
        let greyed = cancel
            .as_ref()
            .is_some_and(|state| state.look.greyed && !state.disabled);
        let words = super::menus::ask_says(&entry, &vm);
        let focus = entry.focused().map(str::to_string);
        let swap_hidden = entry
            .state_of("BTN_OK", &vm)
            .is_none_or(|state| state.hidden);
        // A tap of the dimmed answer sets nothing.
        let mut tapped = entry
            .step(&mut assets, &vm, &keys(&[crate::input::Key::Activate]))
            .intents;
        tapped.extend(entry.step(&mut assets, &vm, &keys(&[])).intents);
        let tapped = set(&tapped);
        let backed = set(&entry
            .step(&mut assets, &vm, &keys(&[crate::input::Key::Back]))
            .intents);
        let question_ok = greyed
            && words.contains("Kick is already on")
            && words.ends_with("Kick will have no button. Hold [south] to replace anyway.")
            && focus.as_deref() == Some("BTN_CANCEL")
            && swap_hidden
            && tapped.is_empty()
            && backed.is_empty()
            && top(&entry) != bind_more::ASK;
        ok &= question_ok;
        seen.push(format!(
            "question: greyed {greyed}, words {words:?}, focus {focus:?}, swap hidden {swap_hidden}, a tap {tapped:?}, back {backed:?}"
        ));
    }
    vec![check("pad_dup_rows", verdict(ok, seen.join("; ")))]
}

/// The words of `stack`'s control `tag`, its rows' joined where it is a
/// list.
fn words_of(stack: &Stack, tag: &str, vm: &ViewModel) -> String {
    stack
        .state_of(tag, vm)
        .and_then(|state| {
            state.text.or(state
                .list
                .map(|list| list.rows.iter().flat_map(|row| row.text.clone()).collect()))
        })
        .map(|words| String::from_utf8_lossy(&words).into_owned())
        .unwrap_or(String::new())
}

/// The Bindings list's rows of an action on several buttons:
/// - an action on two buttons shows them as pictures of the buttons, unboxed
///   (`Row::commas`, `Shown::badge`, no words), two of them while its row
///   is not selected;
/// - selected, "+ Add" after them, the highlight on the first; Right moves
///   it to the second, then onto "+ Add";
/// - Right from "+ Add" goes to the section box, and Left from there back
///   to the row; Left from the first button goes to the presets' box
///   ("Using:"), and Right from there back to the row;
/// - A there opens the key entry for one more, headed "Jump: Add a button"
///   with no "Now:" line;
/// - in the "Guns" view the buttons from Any weapon are faded, and A
///   on one binds nothing (its hint says where it is set).
pub(super) fn commas_rows() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_comma_rows", Err(why))];
    }
    let mut seen = Vec::new();
    let mut ok = true;
    let words = |row: &crate::paint::Row| {
        (row.boxes.iter())
            .map(|shown| {
                String::from_utf8_lossy(shown.words.as_deref().unwrap_or(b"")).into_owned()
            })
            .collect::<Vec<_>>()
    };
    let chosen = |row: &crate::paint::Row| row.boxes.iter().position(|shown| shown.chosen);
    let to_jump = |stack: &mut Stack, vm: &ViewModel, assets: &mut Fake, jump: Option<usize>| {
        for _ in 0..40 {
            let on = stack.list_at("LST_EventList").map(|(_, row)| row);
            if on.is_none() || on == jump {
                break;
            }
            let step = if on < jump { Key::Down } else { Key::Up };
            stack.step(assets, vm, &keys(&[step]));
        }
        stack.step(assets, vm, &keys(&[]));
    };
    for gun in [false, true] {
        let vm = dup_view(gun);
        let mut stack = opened(pad_menu::BINDINGS, &vm, &mut assets);
        let rows = list_rows(&stack, &vm);
        let jump = at(&rows, "Jump");
        let unselected = jump.map(|jump| {
            let row = &rows[jump];
            (
                row.commas,
                words(row),
                row.boxes.iter().all(|shown| shown.badge.is_some()),
            )
        });
        to_jump(&mut stack, &vm, &mut assets, jump);
        let mut steps = Vec::new();
        for key in [None, Some(Key::Right), Some(Key::Right)] {
            if let Some(key) = key {
                stack.step(&mut assets, &vm, &keys(&[key]));
                stack.step(&mut assets, &vm, &keys(&[]));
            }
            let rows = list_rows(&stack, &vm);
            steps.push(jump.and_then(|jump| chosen(&rows[jump])));
        }
        let rows = list_rows(&stack, &vm);
        let selected = jump.map(|jump| (words(&rows[jump]), rows[jump].boxes_open));
        let faded = jump.map(|jump| {
            (rows[jump].boxes.iter())
                .map(|shown| shown.faded)
                .collect::<Vec<_>>()
        });
        if gun {
            // Back to the first button, faded: A binds nothing there.
            for _ in 0..2 {
                stack.step(&mut assets, &vm, &keys(&[Key::Left]));
            }
            stack.step(&mut assets, &vm, &keys(&[]));
            let intents = stack
                .step(&mut assets, &vm, &keys(&[Key::Activate]))
                .intents;
            let opened_nothing = !intents
                .iter()
                .any(|intent| matches!(intent, crate::intent::Intent::OpenFor(..)));
            let good = unselected
                .as_ref()
                .is_some_and(|(commas, shown, pictured)| {
                    *commas && shown.len() == 2 && shown.iter().all(String::is_empty) && *pictured
                })
                && faded
                    .as_ref()
                    .is_some_and(|faded| faded.len() == 3 && faded[0] && faded[1])
                && opened_nothing;
            ok &= good;
            seen.push(format!(
                "with guns: unselected {unselected:?}, faded {faded:?}, A on a faded one opened nothing {opened_nothing}"
            ));
            continue;
        }
        let good = unselected
            .as_ref()
            .is_some_and(|(commas, shown, pictured)| {
                *commas && shown.len() == 2 && shown.iter().all(String::is_empty) && *pictured
            })
            && steps == [Some(0), Some(1), Some(2)]
            && selected.as_ref().is_some_and(|(shown, open)| {
                *open && shown.len() == 3 && shown[2] == key_mapping::ADD_WORDS
            });
        ok &= good;
        seen.push(format!(
            "all weapons: unselected {unselected:?}, highlight {steps:?}, selected {selected:?}"
        ));
        // A on "+ Add": the key entry for one more, with its own heading.
        let intents = stack
            .step(&mut assets, &vm, &keys(&[Key::Activate]))
            .intents;
        let asked = intents.iter().any(|intent| {
            matches!(intent, crate::intent::Intent::OpenFor(screen, setting)
                if *screen == "key_entry" && setting == "pad.jump@+")
        });
        stack.step(&mut assets, &vm, &keys(&[]));
        let asked = asked || top(&stack) == "key_entry";
        let mut entry = Stack::new(crate::screens::open);
        entry.open(pad_menu::BINDINGS, &vm);
        entry.step(&mut assets, &vm, &keys(&[]));
        entry.open("key_entry:pad.jump@+", &vm);
        entry.step(&mut assets, &vm, &keys(&[]));
        let prompt = words_of(&entry, "LB_MESSAGE", &vm);
        let headed = prompt.contains("Jump: Add a button") && !prompt.contains("Now:");
        ok &= asked && headed;
        seen.push(format!(
            "A on + Add opens the entry {asked}; its words {prompt:?}"
        ));
        // The ends of the row: Right from "+ Add" and Left from the first
        // button stay on the row, at its end: neither dropdown's box takes
        // the focus while a pad plays (Y opens them).
        let mut ends = opened(pad_menu::BINDINGS, &vm, &mut assets);
        to_jump(&mut ends, &vm, &mut assets, jump);
        let mut walk = |stack: &mut Stack, key: Key| {
            stack.step(&mut assets, &vm, &keys(&[key]));
            stack.step(&mut assets, &vm, &keys(&[]));
            (
                stack.focused().unwrap_or("").to_string(),
                stack.list_at("LST_EventList").map(|(_, row)| row),
                jump.and_then(|jump| chosen(&list_rows(stack, &vm)[jump])),
            )
        };
        let walked: Vec<_> = [
            Key::Right,
            Key::Right,
            Key::Right,
            Key::Left,
            Key::Left,
            Key::Left,
            Key::Left,
            Key::Right,
        ]
        .into_iter()
        .map(|key| walk(&mut ends, key))
        .collect();
        let back_on = |at: usize| {
            walked
                .get(at)
                .is_some_and(|(focus, row, _)| focus == "LST_EventList" && *row == jump)
        };
        let cells: Vec<Option<usize>> = walked.iter().map(|(.., cell)| *cell).collect();
        let ends_good = (0..walked.len()).all(back_on)
            && cells
                == [
                    Some(1),
                    Some(2),
                    Some(2),
                    Some(1),
                    Some(0),
                    Some(0),
                    Some(0),
                    Some(1),
                ];
        ok &= ends_good;
        seen.push(format!("ends of the row {walked:?}"));
    }
    vec![check("pad_comma_rows", verdict(ok, seen.join("; ")))]
}

/// A row's "+ Add" (`paint::comma_tint`, `key_mapping`), with all
/// weapons and in the "Guns" view:
/// - on the row selected with the highlight on a button, "+ Add" is in the
///   dim colour (`Palette::disabled`); with the highlight on it, in the
///   focus colour;
/// - at the cap (`MAX_BUTTONS` buttons) there is no "+ Add" at all, not a
///   greyed one.
pub(super) fn commas_add() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_comma_add", Err(why))];
    }
    let palette = crate::paint::Palette::k1();
    let mut seen = Vec::new();
    let mut ok = true;
    for gun in [false, true] {
        let mut vm = dup_view(gun);
        let mut tints = Vec::new();
        let mut stack = opened(pad_menu::BINDINGS, &vm, &mut assets);
        let jump = at(&list_rows(&stack, &vm), "Jump");
        for _ in 0..40 {
            let on = stack.list_at("LST_EventList").map(|(_, row)| row);
            if on.is_none() || on == jump {
                break;
            }
            let step = if on < jump { Key::Down } else { Key::Up };
            stack.step(&mut assets, &vm, &keys(&[step]));
        }
        stack.step(&mut assets, &vm, &keys(&[]));
        for key in [None, Some(Key::Right), Some(Key::Right)] {
            if let Some(key) = key {
                stack.step(&mut assets, &vm, &keys(&[key]));
                stack.step(&mut assets, &vm, &keys(&[]));
            }
            let rows = list_rows(&stack, &vm);
            let add = jump
                .and_then(|jump| rows[jump].boxes.iter().find(|shown| shown.adds))
                .map(|shown| crate::paint::comma_tint(shown, shown.chosen, None, palette));
            tints.push(add);
        }
        let dim = Some(Some(palette.disabled));
        let lit = Some(Some(palette.hilight));
        let good = tints == [dim, dim, lit];
        // Three buttons: no "+ Add".
        for row in &mut vm.pad_keys {
            if row.action == "jump" {
                row.more = vec!["DPadUp".to_string(), "DPadLeft".to_string()];
            }
        }
        stack.step(&mut assets, &vm, &keys(&[]));
        let rows = list_rows(&stack, &vm);
        let capped = jump.map(|jump| {
            (
                rows[jump].boxes.len(),
                rows[jump].boxes.iter().any(|shown| shown.adds),
            )
        });
        let at_cap = capped == Some((MAX_BUTTONS, false));
        ok &= good && at_cap;
        seen.push(format!(
            "{}: + Add's colour {tints:?}, at the cap (boxes, + Add) {capped:?}",
            if gun { "with guns" } else { "all weapons" }
        ));
    }
    vec![check("pad_comma_add", verdict(ok, seen.join("; ")))]
}

/// In the controller's Bindings list an underline marks the focused button
/// or "+ Add" alone (`paint::Painter::comma_words`, `paint::Row::aside`):
/// a row with a gun note not yet saved (`Row::aside_marked`, drawn gold)
/// and gun and gold buttons, none of them focused, draws no underline in
/// the accent or the guns' colour; the same row with the cursor on its
/// gun button draws one, under that button.
pub(super) fn underline_focus_only() -> Vec<Check> {
    use crate::paint::{BindBox, ListView, Painter, Palette, Row};
    use fmt_odyssey::gui::Kind;
    let gun = [0.9, 0.1, 0.1];
    let accent = crate::paint::accent();
    let underlines = |chosen: bool| {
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
        let words = |words: &str, tint: Option<[f32; 3]>, chosen: bool| BindBox {
            words: Some(words.as_bytes().to_vec()),
            tint,
            chosen,
            ..BindBox::default()
        };
        let row = Row {
            text: b"Jump".to_vec(),
            aside: vec![b"(Guns: also RS)".to_vec()],
            aside_tint: Some(gun),
            aside_marked: true,
            commas: true,
            boxes_open: true,
            boxes: vec![
                words("A", None, false),
                words("Y", Some(gun), chosen),
                words("RS", Some(accent), false),
                BindBox {
                    adds: true,
                    ..words(key_mapping::ADD_WORDS, Some(gun), false)
                },
            ],
            ..Row::default()
        };
        let state = crate::paint::ControlState {
            list: Some(ListView {
                rows: vec![row],
                selected: chosen.then_some(0),
                focused: chosen.then_some(0),
                ..ListView::default()
            }),
            focused: chosen,
            ..crate::paint::ControlState::default()
        };
        let mut out = crate::draw::DrawList::default();
        painter.control(&list, &state, &mut out);
        (out.quads.iter())
            .filter(|quad| {
                quad.texture == crate::draw::TextureId::WHITE
                    && quad.rect[3] <= 3.0
                    && [gun, accent]
                        .iter()
                        .any(|colour| quad.color[..3] == colour[..])
            })
            .count()
    };
    let (resting, focused) = (underlines(false), underlines(true));
    vec![check(
        "pad_underline_focus_only",
        verdict(
            resting == 0 && focused == 1,
            format!(
                "underlines with no focus {resting}, with the cursor on a gun button {focused}"
            ),
        ),
    )]
}

/// A click on a row's gun note in the controller's Bindings list
/// (`paint::on_aside`, `KeyMapping`'s `Screen::aside`), and the focused
/// button across a switch of views:
/// - the note's words, between the row's own and its first button, are the
///   note's; the row's words and its buttons are not;
/// - on the Any weapon view the click switches to "Guns", as X does;
///   on the "Guns" view, and on Mouse and Keyboard's list, it does
///   nothing;
/// - the highlight on Jump's second button stays on its second button
///   after X switches views, and back, never past the row's last.
pub(super) fn gun_note_click() -> Vec<Check> {
    use crate::paint::{BindBox, Row};
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_gun_note_click", Err(why))];
    }
    let mut seen = Vec::new();
    let mut ok = true;
    // Where the note is.
    let proto = super::paint::button("PROTOITEM", [0, 0, 700, 24], b"");
    let row = Row {
        text: b"Jump".to_vec(),
        aside: vec![b"(Guns: also Y (hold))".to_vec()],
        commas: true,
        boxes: vec![BindBox {
            words: Some(b"A".to_vec()),
            ..BindBox::default()
        }],
        ..Row::default()
    };
    let (places, _) =
        crate::paint::box_places(&mut assets, crate::skin::Source::Campaign, &proto, &row);
    let first = places.first().map_or(0.0, |(_, [left, ..])| *left);
    let on = |assets: &mut Fake, x: f32| {
        crate::paint::on_aside(assets, crate::skin::Source::Campaign, &proto, &row, x)
    };
    let zones = [
        on(&mut assets, 2.0),
        on(&mut assets, first - 30.0),
        on(&mut assets, first + 2.0),
    ];
    ok &= zones == [false, true, false];
    seen.push(format!(
        "on the row's words, the note, the button: {zones:?}"
    ));
    // The click.
    let clicked = |gun: bool, screen: &str| {
        let mut vm = view("default");
        vm.gun_view = gun;
        let mut out = Vec::new();
        let took = crate::screens::open(screen, &vm)
            .is_some_and(|mut screen| screen.aside("LST_EventList", 3, &vm, &mut out));
        let switched = set(&out)
            .into_iter()
            .find(|(key, _)| key == key_mapping::GUN_VIEW)
            .map(|(_, value)| value);
        (took, switched)
    };
    let clicks = [
        clicked(false, pad_menu::BINDINGS),
        clicked(true, pad_menu::BINDINGS),
        clicked(false, "key_mapping"),
    ];
    ok &= clicks[0] == (true, Some("true".to_string()))
        && clicks[1] == (false, None)
        && clicks[2] == (false, None);
    seen.push(format!("all weapons, with guns, keyboard: {clicks:?}"));
    // The highlight across the switch.
    let views = [false, true, false].map(dup_view);
    let mut stack = opened(pad_menu::BINDINGS, &views[0], &mut assets);
    let jump = at(&list_rows(&stack, &views[0]), "Jump");
    for _ in 0..40 {
        let on = stack.list_at("LST_EventList").map(|(_, row)| row);
        if on.is_none() || on == jump {
            break;
        }
        let step = if on < jump { Key::Down } else { Key::Up };
        stack.step(&mut assets, &views[0], &keys(&[step]));
    }
    stack.step(&mut assets, &views[0], &keys(&[Key::Right]));
    stack.step(&mut assets, &views[0], &keys(&[]));
    let mut cells = Vec::new();
    for vm in &views {
        stack.step(&mut assets, vm, &keys(&[]));
        stack.step(&mut assets, vm, &keys(&[]));
        let rows = list_rows(&stack, vm);
        cells.push(jump.and_then(|jump| rows[jump].boxes.iter().position(|shown| shown.chosen)));
    }
    ok &= cells == [Some(1), Some(1), Some(1)];
    seen.push(format!(
        "the highlight on Jump's second button, all weapons, with guns, all weapons: {cells:?}"
    ));
    vec![check("pad_gun_note_click", verdict(ok, seen.join("; ")))]
}

/// The Layout tab's picker (`pad_presets::pick_answer`, `bind_more`):
/// - Jump picked for a free button is added beside A;
/// - picked for Crouch's B (its last), the question: Replace dimmed for a
///   hold, Swap offered (Jump on one button);
/// - with Jump on two buttons, no Swap;
/// - with Crouch on two buttons, Replace chosen as any answer;
/// - Leave picked for B, which Crouch shares, and Block for the chord
///   modifier's LB, are added with no question;
/// - Jump at its cap asks which button gives way first
///   (`bind_more::replacing_word`), each button an answer; replacing one
///   with a free button puts it in that one's place.
pub(super) fn picker_adds() -> Vec<Check> {
    use crate::screens::bind_more::{LIVE, ask, choose, pick_word, replacing_word};
    use crate::screens::key_mapping::{At, keys_value};
    use crate::screens::pad_presets::{PickAnswer, pick_answer};
    let mut seen = Vec::new();
    let mut ok = true;
    let with = |more: &[(&str, &[&str])]| {
        let mut vm = view("default");
        for row in &mut vm.pad_keys {
            if let Some((_, keys)) = more.iter().find(|(action, _)| *action == row.action) {
                row.more = keys.iter().map(|key| key.to_string()).collect();
            }
        }
        vm
    };
    let answer = |vm: &ViewModel, action: &str, binding: &str, at: At| {
        let rows = &vm.pad_keys;
        let row = rows.iter().find(|row| row.action == action && !row.also)?;
        Some(pick_answer(rows, row, binding, (false, at), vm, LIVE))
    };
    let free = "LB+LeftThumb:Hold";
    let vm = with(&[]);
    let added = answer(&vm, "jump", free, At::Add);
    let want = PickAnswer::Made(vec![("pad.jump".into(), keys_value(&["South", free]))]);
    ok &= added.as_ref() == Some(&want);
    seen.push(format!("free: {added:?}"));
    let asked = |answer: Option<PickAnswer>| match answer {
        Some(PickAnswer::Ask(word)) => {
            ask(&word, &vm).map(|ask| (ask.swaps(), ask.adds(), ask.holds()))
        }
        _ => None,
    };
    let last = asked(answer(&vm, "jump", "East", At::Add));
    ok &= last == Some((true, false, true));
    let two = asked(answer(
        &with(&[("jump", &["DPadUp"])]),
        "jump",
        "East",
        At::Add,
    ));
    ok &= two == Some((false, false, true));
    let theirs = asked(answer(
        &with(&[("crouch", &["LB+East"]), ("leave_talk", &["LB+East"])]),
        "jump",
        "East",
        At::Add,
    ));
    ok &= theirs == Some((true, true, false));
    seen.push(format!(
        "(swap, replace, held) last {last:?}, Jump on two {two:?}, Crouch on two {theirs:?}"
    ));
    // Leave and Crouch share (`KeyRow::shares`), and Block the chord
    // modifier's button.
    let mut sharing = with(&[]);
    for row in &mut sharing.pad_keys {
        match row.action.as_str() {
            "leave_talk" => {
                row.key = "North".into();
                row.shares = vec!["crouch".into()];
            }
            "crouch" => row.shares = vec!["leave_talk".into()],
            "block" => row.key = "LeftTrigger2".into(),
            _ => {}
        }
    }
    let shared = [
        answer(&sharing, "leave_talk", "East", At::Add),
        answer(&sharing, "block", "LeftTrigger", At::Add),
    ];
    ok &= shared
        .iter()
        .all(|shared| matches!(shared, Some(PickAnswer::Made(changes)) if !changes.is_empty()));
    seen.push(format!("shared: {shared:?}"));
    // At the cap.
    let full = with(&[("jump", &["DPadUp", "DPadLeft"])]);
    let boxed = answer(&full, "jump", free, At::Box(1));
    let want = PickAnswer::Made(vec![(
        "pad.jump".into(),
        keys_value(&["South", free, "DPadLeft"]),
    )]);
    ok &= boxed.as_ref() == Some(&want);
    let choices: Vec<(String, PickAnswer)> = ["South", "DPadUp", "DPadLeft"]
        .iter()
        .enumerate()
        .filter_map(|(at, key)| {
            Some((key.to_string(), answer(&full, "jump", "East", At::Box(at))?))
        })
        .collect();
    let word = replacing_word(("Jump", "East"), LIVE, &choices);
    let rows = choose(&word, &full).map(|choose| choose.choices());
    ok &= rows == Some(3)
        && choices
            .iter()
            .all(|(_, answer)| matches!(answer, PickAnswer::Ask(_)));
    seen.push(format!(
        "cap: box 1 {boxed:?}, the question's rows {rows:?}"
    ));
    let _ = pick_word;
    vec![check("pad_picker_adds", verdict(ok, seen.join("; ")))]
}

/// The question's dimmed answer where the button is the other action's
/// last (`bind_more::ask`, `CONFIRM_HOLD_SECONDS`): a tap does nothing but
/// flash its reason; A held its time unbinds the other action; let go
/// sooner, nothing; at the action's cap it stays greyed, with no hold.
pub(super) fn ask_hold() -> Vec<Check> {
    use crate::screen::Screen;
    use crate::screens::bind_more::{LIVE, ask, ask_word_via};
    use crate::screens::key_mapping::{Asking, At, Device};
    use crate::screens::pad_presets::{PickAnswer, pick_answer};
    use crate::screens::question::CONFIRM_HOLD_SECONDS;
    let mut seen = Vec::new();
    let vm = view("default");
    let rows = &vm.pad_keys;
    let Some(jump) = rows.iter().find(|row| row.action == "jump") else {
        return vec![check("pad_ask_hold", Err("no Jump".into()))];
    };
    let asked = || match pick_answer(rows, jump, "East", (false, At::Add), &vm, LIVE) {
        PickAnswer::Ask(word) => ask(&word, &vm),
        PickAnswer::Made(_) => None,
    };
    let (Some(mut tapped), Some(mut held), Some(mut early)) = (asked(), asked(), asked()) else {
        return vec![check("pad_ask_hold", Err("no question".into()))];
    };
    let mut out = Vec::new();
    tapped.focused("BTN_CANCEL", &vm);
    tapped.press("BTN_CANCEL", &vm, &mut out);
    tapped.advance(0.05, &mut out);
    let tap = (out.is_empty(), tapped.nudged());
    let mut done = Vec::new();
    held.focused("BTN_CANCEL", &vm);
    held.raw("Pad:South", &vm, &mut done);
    let mut progress = Vec::new();
    for _ in 0..12 {
        held.advance(CONFIRM_HOLD_SECONDS / 10.0, &mut done);
        progress.push(held.held());
    }
    let unbound = set(&done);
    let crouch = unbound
        .iter()
        .any(|(key, value)| key == "pad.crouch" && value.is_empty())
        || unbound
            .iter()
            .any(|(key, value)| key == "pad.crouch" && value == "none");
    let closed = done
        .iter()
        .any(|intent| matches!(intent, crate::intent::Intent::Close));
    let mut cancelled = Vec::new();
    early.focused("BTN_CANCEL", &vm);
    early.raw("Pad:South", &vm, &mut cancelled);
    early.advance(CONFIRM_HOLD_SECONDS / 2.0, &mut cancelled);
    early.raw("Released:Pad:South", &vm, &mut cancelled);
    early.advance(CONFIRM_HOLD_SECONDS, &mut cancelled);
    // At the cap: greyed, no hold.
    let full = {
        let mut vm = view("default");
        for row in &mut vm.pad_keys {
            if row.action == "jump" {
                row.more = vec!["DPadUp".into(), "DPadLeft".into()];
            }
            if row.action == "crouch" {
                row.more = vec!["LB+East".into()];
            }
        }
        vm
    };
    let asking = Asking {
        device: Device::Pad,
        action: "jump",
        current: "",
        rows: &full.pad_keys,
        gun: false,
        at: At::Add,
    };
    let others: Vec<_> = (full.pad_keys.iter())
        .filter(|row| row.action == "crouch")
        .cloned()
        .collect();
    let mut greyed = ask(
        &ask_word_via(&asking, "Jump", "East", &others, &full, LIVE),
        &full,
    );
    let cap = greyed.as_mut().map(|ask| {
        let mut out = Vec::new();
        ask.raw("Pad:South", &full, &mut out);
        ask.advance(CONFIRM_HOLD_SECONDS * 2.0, &mut out);
        (
            ask.holds(),
            ask.adds(),
            ask.takes_focus("BTN_CANCEL", &full),
            out.is_empty(),
        )
    });
    // There with no Swap either, as Crouch has no other button: it has the focus,
    // so that its line is read, and does nothing.
    let mut bare = full.clone();
    for row in bare
        .pad_keys
        .iter_mut()
        .filter(|row| row.action == "crouch")
    {
        row.more.clear();
    }
    let last: Vec<_> = (bare.pad_keys.iter())
        .filter(|row| row.action == "crouch")
        .cloned()
        .collect();
    let asking = Asking {
        rows: &bare.pad_keys,
        ..asking
    };
    let word = ask_word_via(&asking, "Jump", "East", &last, &bare, LIVE);
    let alone = ask(&word, &bare).map(|mut ask| {
        let mut out = Vec::new();
        ask.focused("BTN_CANCEL", &bare);
        ask.press("BTN_CANCEL", &bare, &mut out);
        ask.raw("Pad:South", &bare, &mut out);
        ask.advance(CONFIRM_HOLD_SECONDS * 2.0, &mut out);
        (
            ask.swaps(),
            ask.adds(),
            ask.takes_focus("BTN_CANCEL", &bare),
            ask.first_focus() == Some("BTN_CANCEL"),
            out.is_empty(),
        )
    });
    let ok = tap == (true, true)
        && crouch
        && closed
        && cancelled.is_empty()
        && cap == Some((false, false, false, true))
        && alone == Some((false, false, true, true, true));
    seen.push(format!(
        "tap (nothing, flashed) {tap:?}; held: Crouch unbound {crouch}, closed {closed}, {unbound:?}; let go early: {cancelled:?}; cap (held, adds, focus, nothing) {cap:?}, alone {alone:?}"
    ));
    vec![check("pad_ask_hold", verdict(ok, seen.join("; ")))]
}
