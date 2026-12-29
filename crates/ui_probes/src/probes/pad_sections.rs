//! The section filter of the controller's lists (`screens::section_filter`):
//! on the Bindings tab, and in the Layout tab's picker.

use super::menus::keys;
use super::pad_presets::{layouts, set, top, view};
use super::paint::Fake;
use super::{Check, check};
use crate::input::{Key, UiInput};
use crate::screen::Stack;
use crate::screens::pad_presets::PICKS;
use crate::screens::{pad_menu, section_filter};
use crate::vm::ViewModel;

/// A frame of `raw` keys.
pub(super) fn raw(names: &[&str]) -> UiInput {
    UiInput {
        raw: names.iter().map(|name| name.to_string()).collect(),
        ..keys(&[])
    }
}

/// A tap of Y: down, then up a frame later.
pub(super) fn tap(stack: &mut Stack, vm: &ViewModel, assets: &mut Fake) -> Vec<(String, String)> {
    let mut sets = set(&stack.step(assets, vm, &raw(&[pad_menu::Y_DOWN])).intents);
    sets.extend(set(&stack
        .step(assets, vm, &raw(&[pad_menu::Y_UP]))
        .intents));
    stack.step(assets, vm, &keys(&[]));
    sets
}

fn step(stack: &mut Stack, vm: &ViewModel, assets: &mut Fake, pressed: &[Key]) {
    stack.step(assets, vm, &keys(pressed));
    stack.step(assets, vm, &keys(&[]));
}

/// The filter's words ("Combat") and whether its dropdown shows.
pub(super) fn filter(stack: &Stack, vm: &ViewModel) -> (String, bool, Option<String>) {
    let words = stack
        .state_of(section_filter::BOX, vm)
        .and_then(|state| state.list)
        .and_then(|list| list.rows.first().cloned())
        .map_or_else(String::new, |row| {
            String::from_utf8_lossy(&row.text).into_owned()
        });
    let badge = stack
        .state_of(section_filter::BOX, vm)
        .and_then(|state| state.list)
        .and_then(|list| list.rows.first().cloned())
        .and_then(|row| row.badge);
    let open = stack
        .state_of(section_filter::DROP, vm)
        .is_some_and(|state| !state.hidden);
    (words, open, badge)
}

/// The section filter:
/// - On the Bindings tab it names the first section ("Chords"),
///   with Y's picture for the pad played (a PlayStation pad's triangle),
///   and no picture while the keys play.
/// - A tap of Y opens its dropdown, which takes the focus; B closes it
///   and the list has the focus again, the Bindings tab still open.
/// - RT jumps to the next section and LT back; LT at the first section
///   stays there, and neither steps the menu's tabs.
/// - Down and A in the dropdown jump to the section chosen.
/// - A click on the filter opens it, and a click on a row jumps there.
/// - In the picker the filter does the same, and B closes the dropdown
///   before the picker.
/// - While a binding waits for its button (`KeyEntry`), Y and the
///   triggers bind: the filter stays shut and no section jumps.
pub(super) fn sections() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_sections", Err(why))];
    }
    let vm = view("default");
    let mut checks = Vec::new();

    // The Bindings tab.
    let mut stack = Stack::new(crate::screens::open);
    stack.open(pad_menu::BINDINGS, &vm);
    step(&mut stack, &vm, &mut assets, &[]);
    let (first, open, badge) = filter(&stack, &vm);
    checks.push(check(
        "pad_sections_named",
        verdict(
            first == "Chords" && !open && badge.is_some(),
            format!("{first:?} open {open} badge {badge:?}"),
        ),
    ));
    let ps = ViewModel {
        pad_kind: "ps5".into(),
        ..vm.clone()
    };
    let ps_badge = filter(&stack, &ps).2;
    let keys_vm = ViewModel {
        pad_playing: false,
        ..vm.clone()
    };
    let keys_badge = filter(&stack, &keys_vm).2;
    checks.push(check(
        "pad_sections_glyph",
        verdict(
            ps_badge.is_some() && ps_badge != badge && keys_badge.is_none(),
            format!("xbox {badge:?} ps {ps_badge:?} keys {keys_badge:?}"),
        ),
    ));
    tap(&mut stack, &vm, &mut assets);
    let (_, opened, _) = filter(&stack, &vm);
    let focus = stack.focused().map(str::to_string);
    step(&mut stack, &vm, &mut assets, &[Key::Back]);
    let (_, still, _) = filter(&stack, &vm);
    checks.push(check(
        "pad_sections_open_close",
        verdict(
            opened
                && focus.as_deref() == Some(section_filter::DROP)
                && !still
                && top(&stack) == pad_menu::BINDINGS
                && stack.focused() == Some("LST_EventList"),
            format!(
                "opened {opened} focus {focus:?}, after B open {still} top {} focus {:?}",
                top(&stack),
                stack.focused()
            ),
        ),
    ));
    step(&mut stack, &vm, &mut assets, &[Key::NextPage]);
    let after_rt = filter(&stack, &vm).0;
    step(&mut stack, &vm, &mut assets, &[Key::PrevPage]);
    let after_lt = filter(&stack, &vm).0;
    step(&mut stack, &vm, &mut assets, &[Key::PrevPage]);
    let at_start = filter(&stack, &vm).0;
    checks.push(check(
        "pad_sections_triggers",
        verdict(
            after_rt == "Movement"
                && after_lt == "Chords"
                && at_start == "Chords"
                && top(&stack) == pad_menu::BINDINGS,
            format!(
                "RT {after_rt:?} LT {after_lt:?} LT again {at_start:?} top {}",
                top(&stack)
            ),
        ),
    ));
    // Y again closes the dropdown: no jump, the list as it was.
    step(&mut stack, &vm, &mut assets, &[Key::NextPage]);
    let (before_y, _, _) = filter(&stack, &vm);
    let row_before = stack.list_at("LST_EventList");
    tap(&mut stack, &vm, &mut assets);
    let y_opened = filter(&stack, &vm).1;
    step(&mut stack, &vm, &mut assets, &[Key::Down]);
    tap(&mut stack, &vm, &mut assets);
    let (after_y, y_open, _) = filter(&stack, &vm);
    let row_after = stack.list_at("LST_EventList");
    checks.push(check(
        "pad_sections_y_closes",
        verdict(
            y_opened
                && !y_open
                && after_y == before_y
                && row_after == row_before
                && stack.focused() == Some("LST_EventList"),
            format!(
                "opened {y_opened}, after Y open {y_open}, {before_y:?} -> {after_y:?}, \
                 cursor {row_before:?} -> {row_after:?}, focus {:?}",
                stack.focused()
            ),
        ),
    ));
    step(&mut stack, &vm, &mut assets, &[Key::PrevPage]);
    tap(&mut stack, &vm, &mut assets);
    step(&mut stack, &vm, &mut assets, &[Key::Down]);
    step(&mut stack, &vm, &mut assets, &[Key::Down]);
    step(&mut stack, &vm, &mut assets, &[Key::Activate]);
    let (chosen, open, _) = filter(&stack, &vm);
    checks.push(check(
        "pad_sections_chosen",
        verdict(
            chosen == "Combat" && !open && stack.focused() == Some("LST_EventList"),
            format!("{chosen:?} open {open} focus {:?}", stack.focused()),
        ),
    ));
    stack.click_row(section_filter::BOX, 0);
    step(&mut stack, &vm, &mut assets, &[]);
    let clicked_open = filter(&stack, &vm).1;
    stack.click_row(section_filter::DROP, 0);
    step(&mut stack, &vm, &mut assets, &[]);
    let (clicked, open, _) = filter(&stack, &vm);
    checks.push(check(
        "pad_sections_mouse",
        verdict(
            clicked_open && clicked == "Chords" && !open,
            format!("opened {clicked_open}, then {clicked:?} open {open}"),
        ),
    ));

    // Key entry: Y binds, and the triggers too.
    step(&mut stack, &vm, &mut assets, &[Key::NextPage]);
    let before = filter(&stack, &vm).0;
    step(&mut stack, &vm, &mut assets, &[Key::Down]);
    step(&mut stack, &vm, &mut assets, &[Key::Activate]);
    let entry = top(&stack);
    let mut bound = Vec::new();
    for button in ["North", "RightTrigger2", "LeftTrigger2"] {
        let down = format!("{}{button}", crate::screens::key_mapping::PAD_RAW);
        let up = format!("{}{down}", crate::screens::key_mapping::RELEASED_RAW);
        let mut sets = set(&stack.step(&mut assets, &vm, &raw(&[&down])).intents);
        let pressed = match button {
            "RightTrigger2" => vec![Key::NextPage],
            "LeftTrigger2" => vec![Key::PrevPage],
            _ => vec![Key::Second],
        };
        sets.extend(set(&stack
            .step(
                &mut assets,
                &vm,
                &UiInput {
                    raw: vec![up],
                    keys: pressed,
                    ..keys(&[])
                },
            )
            .intents));
        stack.step(&mut assets, &vm, &keys(&[]));
        bound.push((button, sets, top(&stack)));
        if top(&stack) != pad_menu::BINDINGS || button == "LeftTrigger2" {
            break;
        }
        step(&mut stack, &vm, &mut assets, &[Key::Activate]);
    }
    step(&mut stack, &vm, &mut assets, &[]);
    let (after, open, _) = filter(&stack, &vm);
    checks.push(check(
        "pad_sections_key_entry",
        verdict(
            entry == "key_entry"
                && bound.len() == 3
                && bound
                    .iter()
                    .all(|(_, sets, top)| !sets.is_empty() && *top == pad_menu::BINDINGS)
                && !open
                && after == before,
            format!("entry {entry}, bound {bound:?}, filter {before:?} -> {after:?} open {open}"),
        ),
    ));

    // The picker.
    let mut stack = Stack::new(crate::screens::open);
    stack.open(pad_menu::LAYOUT, &vm);
    step(&mut stack, &vm, &mut assets, &[]);
    stack.press("BTN_PAD_South");
    step(&mut stack, &vm, &mut assets, &[]);
    stack.click_row("LST_EDIT", 0);
    step(&mut stack, &vm, &mut assets, &[]);
    let (named, open, badge) = filter(&stack, &vm);
    tap(&mut stack, &vm, &mut assets);
    let opened = filter(&stack, &vm).1;
    let focus = stack.focused().map(str::to_string);
    step(&mut stack, &vm, &mut assets, &[Key::Back]);
    let (_, still, _) = filter(&stack, &vm);
    let picker_kept = stack.focused() == Some("LST_PICK");
    step(&mut stack, &vm, &mut assets, &[Key::NextPage]);
    let jumped = filter(&stack, &vm).0;
    let row_before = stack.list_at(PICKS);
    tap(&mut stack, &vm, &mut assets);
    let y_opened = filter(&stack, &vm).1;
    step(&mut stack, &vm, &mut assets, &[Key::Down]);
    tap(&mut stack, &vm, &mut assets);
    let (after_y, y_open, _) = filter(&stack, &vm);
    let y_closes = y_opened
        && !y_open
        && after_y == jumped
        && stack.list_at(PICKS) == row_before
        && stack.focused() == Some(PICKS);
    checks.push(check(
        "pad_sections_picker",
        verdict(
            !named.is_empty()
                && !open
                && badge.is_some()
                && opened
                && focus.as_deref() == Some(section_filter::DROP)
                && !still
                && picker_kept
                && jumped != named
                && y_closes
                && top(&stack) == pad_menu::LAYOUT,
            format!(
                "{named:?} open {open} badge {badge:?}, tap opened {opened} focus {focus:?}, \
                 B open {still} picker kept {picker_kept}, RT {jumped:?}, Y opened \
                 {y_opened} then closed {}, {after_y:?}, focus {:?}",
                !y_open,
                stack.focused()
            ),
        ),
    ));

    // The dropdown opens on the section the box named, lit, every
    // section shown with no bar.
    let mut stack = Stack::new(crate::screens::open);
    stack.open(pad_menu::BINDINGS, &vm);
    step(&mut stack, &vm, &mut assets, &[]);
    step(&mut stack, &vm, &mut assets, &[Key::NextPage]);
    step(&mut stack, &vm, &mut assets, &[Key::NextPage]);
    let named = filter(&stack, &vm).0;
    tap(&mut stack, &vm, &mut assets);
    step(&mut stack, &vm, &mut assets, &[]);
    let drop = stack
        .state_of(section_filter::DROP, &vm)
        .and_then(|state| state.list);
    let rows: Vec<String> = drop
        .iter()
        .flat_map(|list| list.rows.iter())
        .map(|row| String::from_utf8_lossy(&row.text).into_owned())
        .collect();
    let lit = stack
        .list_at(section_filter::DROP)
        .and_then(|(_, at)| rows.get(at).cloned());
    let no_bar = drop.as_ref().is_some_and(|list| list.bar_while_scrolls);
    let tall = stack.control_of(section_filter::DROP).and_then(|drop| {
        let row = drop.proto.as_deref()?.extent.height;
        Some(drop.extent.height / row.max(1))
    });
    checks.push(check(
        "pad_sections_drop_opens_on_label",
        verdict(
            named == "Combat"
                && lit.as_deref() == Some("Combat")
                && no_bar
                && tall.is_some_and(|tall| tall as usize >= rows.len())
                && !rows.is_empty(),
            format!("the box {named:?}; the dropdown lights {lit:?} of {rows:?}, bar only while it scrolls {no_bar}, {tall:?} rows tall"),
        ),
    ));
    checks
}

/// A check's result: its detail, passed where `ok`.
pub(super) fn verdict(ok: bool, detail: String) -> Result<String, String> {
    if ok { Ok(detail) } else { Err(detail) }
}

/// The pad's Y pressed and held for `seconds`, in frames of a tenth of a
/// second, then a frame more, and let go only if `release`.
pub(super) fn hold_y(stack: &mut Stack, vm: &ViewModel, assets: &mut Fake, seconds: f32) {
    held_for(stack, vm, assets, seconds, true);
}

/// As `hold_y`, let go at the end where `release`.
pub(super) fn held_for(
    stack: &mut Stack,
    vm: &ViewModel,
    assets: &mut Fake,
    seconds: f32,
    release: bool,
) {
    let frame = |names: &[&str], dt: f32| UiInput { dt, ..raw(names) };
    stack.step(assets, vm, &frame(&[pad_menu::Y_DOWN], 0.016));
    let mut left = seconds;
    while left > 0.0 {
        stack.step(assets, vm, &frame(&[], left.min(0.1)));
        left -= 0.1;
    }
    stack.step(assets, vm, &frame(&[], 0.016));
    if release {
        stack.step(assets, vm, &frame(&[pad_menu::Y_UP], 0.016));
        stack.step(assets, vm, &frame(&[], 0.016));
    }
}

/// The triggers either side of the filter, as the Layout tab's pager:
/// - On the Bindings tab and in the picker: LT's picture, an arrow, the
///   box, an arrow and RT's picture, in that order in one row, RT's just
///   inside the Bindings frame's right edge, clear of its line
///   (`key_mapping::FRAME_CLEAR`). The pictures name the triggers
///   (`Own::prompt`), which the stack draws for the pad played and hides
///   while the keys play, as the pager's.
/// - At the first section LT's picture is dimmed and RT's not; at the
///   last, RT's.
/// - A click on an arrow jumps a section, as the triggers do.
/// - A jump lights the heading it lands on in the list's highlight
///   colour, faint, fading out within `FLASH_SECONDS`.
pub(super) fn pager() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_sections_pager", Err(why))];
    }
    let vm = view("default");
    let mut checks = Vec::new();
    let row_of = |stack: &Stack| {
        [
            section_filter::PREV_PROMPT,
            section_filter::PREV_ARROW,
            section_filter::BOX,
            section_filter::NEXT_ARROW,
            section_filter::NEXT_PROMPT,
        ]
        .map(|tag| stack.control_of(tag))
    };
    let ordered = |parts: &[Option<fmt_odyssey::gui::Control>; 5]| {
        let rects: Vec<_> = parts
            .iter()
            .flatten()
            .map(|control| control.extent)
            .collect();
        rects.len() == 5
            && rects
                .windows(2)
                .all(|pair| pair[0].left + pair[0].width <= pair[1].left)
            && rects.iter().all(|rect| {
                let middle = rect.top + rect.height / 2;
                (middle - (rects[2].top + rects[2].height / 2)).abs() <= 2
            })
    };
    let prompts = |parts: &[Option<fmt_odyssey::gui::Control>; 5]| {
        (
            parts[0]
                .as_ref()
                .and_then(|control| control.own.prompt.clone()),
            parts[4]
                .as_ref()
                .and_then(|control| control.own.prompt.clone()),
        )
    };
    let dimmed = |stack: &Stack| {
        [section_filter::PREV_PROMPT, section_filter::NEXT_PROMPT].map(|tag| {
            stack
                .state_of(tag, &vm)
                .is_some_and(|state| state.look.dimmed && !state.hidden)
        })
    };

    // The Bindings tab.
    let mut stack = Stack::new(crate::screens::open);
    stack.open(pad_menu::BINDINGS, &vm);
    step(&mut stack, &vm, &mut assets, &[]);
    let parts = row_of(&stack);
    let frame_right = stack
        .extent_of("LBL_LIST_FRAME")
        .map(|rect| rect.left + rect.width);
    let rt_right = parts[4]
        .as_ref()
        .map(|control| control.extent.left + control.extent.width);
    // RT's picture clear of the frame's line by its part of the box's
    // height (`key_mapping::FRAME_CLEAR`), not touching it.
    let clear = parts[2].as_ref().map(|control| {
        (control.extent.height as f32 * crate::screens::key_mapping::FRAME_CLEAR).round() as i32
    });
    let named = prompts(&parts);
    checks.push(check(
        "pad_sections_pager_row",
        verdict(
            ordered(&parts)
                && rt_right.is_some()
                && clear.is_some_and(|clear| clear > 0)
                && rt_right == frame_right.zip(clear).map(|(right, clear)| right - clear)
                && named == (Some("LeftTrigger2".into()), Some("RightTrigger2".into())),
            format!(
                "{:?}; RT ends at {rt_right:?}, the frame at {frame_right:?}; pictures {named:?}",
                parts
                    .iter()
                    .map(|part| part.as_ref().map(|c| c.extent))
                    .collect::<Vec<_>>()
            ),
        ),
    ));
    let at_first = dimmed(&stack);
    // The last section, by the dropdown.
    tap(&mut stack, &vm, &mut assets);
    for _ in 0..30 {
        step(&mut stack, &vm, &mut assets, &[Key::Down]);
    }
    step(&mut stack, &vm, &mut assets, &[Key::Activate]);
    step(&mut stack, &vm, &mut assets, &[]);
    let at_last = dimmed(&stack);
    let last_words = filter(&stack, &vm).0;
    // A click on the left arrow steps back one, and on the right on one.
    stack.press(section_filter::PREV_ARROW);
    step(&mut stack, &vm, &mut assets, &[]);
    let back_one = filter(&stack, &vm).0;
    stack.press(section_filter::NEXT_ARROW);
    step(&mut stack, &vm, &mut assets, &[]);
    let on_again = filter(&stack, &vm).0;
    checks.push(check(
        "pad_sections_pager_ends",
        verdict(
            at_first == [true, false]
                && at_last == [false, true]
                && !back_one.is_empty()
                && back_one != last_words
                && on_again == last_words,
            format!(
                "at the first {at_first:?}, at the last ({last_words:?}) {at_last:?}; a click on ◄ {back_one:?}, on ► {on_again:?}"
            ),
        ),
    ));

    // The lit heading: on as the jump lands, gone after FLASH_SECONDS.
    let mut stack = Stack::new(crate::screens::open);
    stack.open(pad_menu::BINDINGS, &vm);
    step(&mut stack, &vm, &mut assets, &[]);
    let row_wide = stack
        .control_of("LST_EventList")
        .and_then(|list| list.proto.map(|proto| proto.extent.width as f32));
    let lit = |frame: &crate::screen::Frame| -> Vec<f32> {
        (frame.layers.iter())
            .flat_map(|layer| layer.quads.iter())
            .filter(|quad| {
                quad.texture == crate::draw::TextureId::WHITE
                    && Some(quad.rect[2]) == row_wide
                    && quad.color[3] > 0.0
                    && quad.color[3] < 0.5
            })
            .map(|quad| quad.color[3])
            .collect()
    };
    let before = lit(&stack.step(&mut assets, &vm, &keys(&[])));
    stack.step(&mut assets, &vm, &keys(&[Key::NextPage]));
    let landed = lit(&stack.step(&mut assets, &vm, &keys(&[])));
    let mut later = Vec::new();
    let mut left = section_filter::FLASH_SECONDS / 2.0;
    while left > 0.0 {
        later = lit(&stack.step(
            &mut assets,
            &vm,
            &UiInput {
                dt: 0.05,
                ..keys(&[])
            },
        ));
        left -= 0.05;
    }
    let mut left = section_filter::FLASH_SECONDS / 2.0 + 0.1;
    let mut after = Vec::new();
    while left > 0.0 {
        after = lit(&stack.step(
            &mut assets,
            &vm,
            &UiInput {
                dt: 0.05,
                ..keys(&[])
            },
        ));
        left -= 0.05;
    }
    checks.push(check(
        "pad_sections_flash",
        verdict(
            before.is_empty()
                && landed.len() == 1
                && later.len() == 1
                && later[0] < landed[0]
                && after.is_empty(),
            format!("before {before:?}, landed {landed:?}, half way {later:?}, after {after:?}"),
        ),
    ));

    // The picker.
    let mut stack = Stack::new(crate::screens::open);
    stack.open(pad_menu::LAYOUT, &vm);
    step(&mut stack, &vm, &mut assets, &[]);
    stack.press("BTN_PAD_South");
    step(&mut stack, &vm, &mut assets, &[]);
    stack.click_row("LST_EDIT", 0);
    step(&mut stack, &vm, &mut assets, &[]);
    step(&mut stack, &vm, &mut assets, &[]);
    let parts = row_of(&stack);
    let named = prompts(&parts);
    // The picker opens on Jump's row, under Movement: neither end.
    let at_first = dimmed(&stack);
    let start = filter(&stack, &vm).0;
    stack.press(section_filter::NEXT_ARROW);
    step(&mut stack, &vm, &mut assets, &[]);
    let clicked = filter(&stack, &vm).0;
    let still = top(&stack);
    checks.push(check(
        "pad_sections_pager_picker",
        verdict(
            ordered(&parts)
                && named == (Some("LeftTrigger2".into()), Some("RightTrigger2".into()))
                && at_first == [false, false]
                && start == "Movement"
                && clicked == "Combat"
                && still == crate::screens::pad_presets::NAME,
            format!(
                "{:?}; pictures {named:?}; on {start:?} dimmed {at_first:?}; ► clicked {clicked:?} on {still:?}",
                parts.iter().map(|part| part.as_ref().map(|c| c.extent)).collect::<Vec<_>>()
            ),
        ),
    ));

    // The selected row's section, not the top row's.
    let mut stack = Stack::new(crate::screens::open);
    stack.open(pad_menu::BINDINGS, &vm);
    step(&mut stack, &vm, &mut assets, &[]);
    // Chord modifier, then Jump under Movement's heading.
    step(&mut stack, &vm, &mut assets, &[Key::Down]);
    let moved = filter(&stack, &vm).0;
    let cursor = stack.list_at("LST_EventList");
    for _ in 0..3 {
        step(&mut stack, &vm, &mut assets, &[Key::ScrollDown]);
    }
    let wheeled = (filter(&stack, &vm).0, stack.list_at("LST_EventList"));
    step(&mut stack, &vm, &mut assets, &[Key::NextPage]);
    let next = filter(&stack, &vm).0;
    // The picker's None, over the first heading: the first section.
    let mut none = Stack::new(crate::screens::open);
    none.open(pad_menu::LAYOUT, &vm);
    step(&mut none, &vm, &mut assets, &[]);
    none.press("BTN_PAD_West");
    step(&mut none, &vm, &mut assets, &[]);
    none.click_row("LST_EDIT", 0);
    step(&mut none, &vm, &mut assets, &[]);
    step(&mut none, &vm, &mut assets, &[]);
    for _ in 0..12 {
        step(&mut none, &vm, &mut assets, &[Key::Up]);
    }
    let on_none = (none.list_at(PICKS), filter(&none, &vm).0);
    checks.push(check(
        "pad_sections_selected",
        verdict(
            moved == "Movement"
                && wheeled.0 == "Movement"
                && wheeled.1.map(|at| at.1) == cursor.map(|at| at.1)
                && next == "Combat"
                && on_none.0.is_some_and(|(_, row)| row == 0)
                && on_none.1 == "Chords",
            format!(
                "Down to {cursor:?} names {moved:?}; the wheel leaves {wheeled:?}; RT then {next:?}; the picker's None {on_none:?}"
            ),
        ),
    ));
    checks
}

/// With the Layout tab's picker open the triggers are its sections' alone:
/// - The page's pager (its arrows and the triggers' pictures) is hidden,
///   and shows again once the picker closes.
/// - RT pressed past the last section and LT past the first, and held so
///   that they repeat, clicks on the picker's own arrows, and a click
///   where the page's arrows were (which closes the picker, as a click
///   outside it does) step no preset: nothing is set, the page is still
///   Default's and nothing asks about unsaved changes.
pub(super) fn picker_keeps_preset() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_sections_picker_keeps_preset", Err(why))];
    }
    let vm = view("default");
    let mut stack = Stack::new(crate::screens::open);
    stack.open(pad_menu::LAYOUT, &vm);
    step(&mut stack, &vm, &mut assets, &[]);
    let pager = ["BTN_PREV", "BTN_NEXT", "LBL_PROMPT_PREV", "LBL_PROMPT_NEXT"];
    let shown = |stack: &Stack| {
        pager.map(|tag| stack.state_of(tag, &vm).is_some_and(|state| !state.hidden))
    };
    let before = shown(&stack);
    let name = |stack: &Stack| super::pad_presets::words(stack, "LBL_NAME", &vm);
    let page = name(&stack);
    let spots: Vec<[f32; 2]> = ["BTN_PREV", "BTN_NEXT"]
        .iter()
        .filter_map(|tag| stack.extent_of(tag))
        .map(|rect| {
            [
                (rect.left + rect.width / 2) as f32,
                (rect.top + rect.height / 2) as f32,
            ]
        })
        .collect();
    stack.press("BTN_PAD_South");
    step(&mut stack, &vm, &mut assets, &[]);
    stack.click_row("LST_EDIT", 0);
    step(&mut stack, &vm, &mut assets, &[]);
    step(&mut stack, &vm, &mut assets, &[]);
    let hidden = shown(&stack);
    let mut sets = Vec::new();
    let mut tops = Vec::new();
    let mut note = |stack: &Stack, sets_now: Vec<(String, String)>, sets: &mut Vec<_>| {
        sets.extend(sets_now);
        tops.push(top(stack));
    };
    for key in [Key::NextPage, Key::PrevPage] {
        for _ in 0..20 {
            let now = set(&stack.step(&mut assets, &vm, &keys(&[key])).intents);
            note(&stack, now, &mut sets);
        }
        // Held: the stack's repeat, frames apart.
        for _ in 0..10 {
            let now = set(&stack
                .step(
                    &mut assets,
                    &vm,
                    &UiInput {
                        dt: 0.1,
                        ..keys(&[key])
                    },
                )
                .intents);
            note(&stack, now, &mut sets);
        }
    }
    for tag in [section_filter::PREV_ARROW, section_filter::NEXT_ARROW] {
        for _ in 0..12 {
            stack.press(tag);
            let now = set(&stack.step(&mut assets, &vm, &keys(&[])).intents);
            note(&stack, now, &mut sets);
        }
    }
    let still_picking = stack
        .state_of(PICKS, &vm)
        .is_some_and(|state| !state.hidden);
    // A click where the page's arrows were (outside the picker, which it
    // closes, as any click outside it does).
    for at in &spots {
        let now = set(&stack
            .step(
                &mut assets,
                &vm,
                &UiInput {
                    pointer: Some(*at),
                    moved: true,
                    click: true,
                    ..keys(&[])
                },
            )
            .intents);
        note(&stack, now, &mut sets);
        step(&mut stack, &vm, &mut assets, &[]);
    }
    let after = name(&stack);
    if stack
        .state_of(PICKS, &vm)
        .is_some_and(|state| !state.hidden)
    {
        step(&mut stack, &vm, &mut assets, &[Key::Back]);
    }
    let back = shown(&stack);
    vec![check(
        "pad_sections_picker_keeps_preset",
        verdict(
            before == [true; 4]
                && hidden == [false; 4]
                && back == [true; 4]
                && sets.is_empty()
                && tops
                    .iter()
                    .all(|top| *top == crate::screens::pad_presets::NAME)
                && after == page
                && still_picking
                && spots.len() == 2,
            format!(
                "pager shown {before:?}, under the picker {hidden:?}, after {back:?}; set {sets:?}; on top {:?}; the page {page:?} -> {after:?}; picker open {still_picking}",
                {
                    let mut seen = tops.clone();
                    seen.dedup();
                    seen
                }
            ),
        ),
    )]
}
