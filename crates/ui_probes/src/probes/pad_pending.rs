//! The Layout tab's edits, which are the bindings in use at once, and the
//! modified page they make (`screens::pad_presets`), the colours of the
//! drawing (`components::pad_diagram::preset_colour`) and the panel's
//! words about them, and how many rows the picker shows.

use super::menus::keys;
use super::pad_presets::{layouts, rows, set, top, view, words};
use super::paint::Fake;
use super::{Check, check, expect};
use crate::components::pad_diagram::{self, Shown};
use crate::input::{Key, UiInput};
use crate::screen::Stack;
use crate::screens::key_mapping::{PAD_PRESET, PAD_PRESET_SAVE};
use crate::screens::{pad_menu, pad_presets};
use crate::vm::{KeyRow, ViewModel};

/// The view: Default in use, Custom #1 saved with LT Block's
/// bindings and Custom #2 with Crouch on North.
pub(super) fn saved() -> ViewModel {
    let mut vm = view("default");
    vm.pad_matched = vec!["default".into()];
    vm.pad_customs = vec![vm.pad_presets[1].1.clone(), rows(&[("crouch", "North")])];
    vm
}

/// `vm` with the bindings in use changed from `preset`'s: its rows with
/// `changed`, matching no preset and coming from `preset` (its modified
/// page), as the game has them after an edit on that preset's page.
pub(super) fn pending(
    vm: &ViewModel,
    preset: &str,
    base: &[KeyRow],
    changed: &[(&str, &str)],
) -> ViewModel {
    let mut rows = base.to_vec();
    for (action, key) in changed {
        if let Some(row) = rows.iter_mut().find(|row| row.action == *action) {
            row.key = (*key).to_string();
        }
    }
    ViewModel {
        pad_keys: rows,
        pad_preset: String::new(),
        pad_matched: Vec::new(),
        pad_base: preset.to_string(),
        pad_unsaved: true,
        ..vm.clone()
    }
}

/// The stack with `screen` open on `vm`, a frame taken.
fn open(screen: &str, vm: &ViewModel, assets: &mut Fake) -> Stack {
    let mut stack = Stack::new(crate::screens::open);
    stack.open(screen, vm);
    stack.step(assets, vm, &keys(&[]));
    stack
}

/// A frame of `keys`, then a quiet one, and the settings the first set.
fn frame(
    stack: &mut Stack,
    vm: &ViewModel,
    assets: &mut Fake,
    pressed: &[Key],
) -> Vec<(String, String)> {
    let sets = set(&stack.step(assets, vm, &keys(pressed)).intents);
    stack.step(assets, vm, &keys(&[]));
    sets
}

/// The Layout tab stepped to page `page` (from 0) by the triggers.
fn to_page(stack: &mut Stack, vm: &ViewModel, assets: &mut Fake, page: usize) {
    for _ in 0..page {
        frame(stack, vm, assets, &[Key::NextPage]);
    }
}

/// The drawing's callouts, each with its accent and preset marks.
fn drawn(stack: &Stack, vm: &ViewModel) -> Shown {
    stack
        .state_of("PAD_DIAGRAM", vm)
        .and_then(|state| state.text)
        .map_or_else(Shown::default, |text| pad_diagram::read(&text))
}

/// The buttons whose callouts have the accent, and those with the presets'
/// colour alone.
fn marked(shown: &Shown) -> (Vec<String>, Vec<String>) {
    let accent = (shown.callouts.iter())
        .filter(|callout| callout.accent())
        .map(|callout| callout.button.clone())
        .collect();
    let preset = (shown.callouts.iter())
        .filter(|callout| !callout.accent() && callout.preset())
        .map(|callout| callout.button.clone())
        .collect();
    (accent, preset)
}

/// The Layout tab's edits are the bindings in use at once
/// (`pad_presets::PadPresets::commit`):
/// - An edit on the page of a saved preset that is not in use applies that
///   preset, then makes the change.
/// - The bindings are then the Custom bindings, with Update and Restore
///   Preset #2. Update asks "Replace Preset #2 with your current
///   bindings?", and Yes saves them into it and leaves the page open.
///   Restore asks first, and Yes applies Preset #2 and lets the Custom
///   bindings go.
/// - Custom bindings from a built-in preset have Save as new preset,
///   which saves into the first empty slot at once.
/// - The tab opens on the Custom bindings, a switch to the Bindings tab
///   keeps them, and Back leaves with nothing asked or set.
pub(super) fn live_edits() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_live_edits", Err(why))];
    }
    let vm = saved();
    // An edit on Preset #2's page.
    let mut stack = open(pad_presets::NAME, &vm, &mut assets);
    to_page(&mut stack, &vm, &mut assets, 3);
    stack.press("BTN_PAD_South");
    frame(&mut stack, &vm, &mut assets, &[]);
    stack.click_row(pad_presets::SLOTS, 0);
    frame(&mut stack, &vm, &mut assets, &[]);
    stack.click_row(pad_presets::PICKS, 0);
    let edited = frame(&mut stack, &vm, &mut assets, &[]);
    frame(&mut stack, &vm, &mut assets, &[Key::Back]);
    let two = vm.pad_customs[1].clone();
    let with = pending(&vm, "custom_2", &two, &[("jump", "")]);
    frame(&mut stack, &with, &mut assets, &[]);
    let page = (
        words(&stack, "LBL_NAME", &with),
        words(&stack, "BTN_APPLY", &with),
        words(&stack, "BTN_DELETE", &with),
    );
    // Update asks, and Yes saves into Preset #2.
    stack.press("BTN_APPLY");
    frame(&mut stack, &with, &mut assets, &[]);
    let replace = (top(&stack), super::pad_presets::message(&stack, &with));
    stack.press("BTN_OK");
    let saved_in = frame(&mut stack, &with, &mut assets, &[]);
    let after_save = top(&stack);
    // Restore asks, and Yes applies Preset #2.
    stack.press("BTN_DELETE");
    frame(&mut stack, &with, &mut assets, &[]);
    let restore = (top(&stack), super::pad_presets::message(&stack, &with));
    stack.press("BTN_OK");
    let restored = frame(&mut stack, &with, &mut assets, &[]);
    // A built-in page's Save as new: the first empty slot, at once.
    let default = vm.pad_presets[0].1.clone();
    let built = pending(&vm, "default", &default, &[("jump", "")]);
    let mut stack = open(pad_presets::NAME, &built, &mut assets);
    let built_page = (
        words(&stack, "LBL_NAME", &built),
        words(&stack, "BTN_APPLY", &built),
    );
    stack.press("BTN_APPLY");
    let into = frame(&mut stack, &built, &mut assets, &[]);
    let after_new = top(&stack);
    // The tab opens on the modified page; a switch of tabs keeps it, and
    // Back leaves.
    let mut stack = open(pad_presets::NAME, &with, &mut assets);
    let opened = words(&stack, "LBL_NAME", &with);
    stack.press("BTN_Filter_Game");
    frame(&mut stack, &with, &mut assets, &[]);
    let swapped = top(&stack);
    stack.press("BTN_Filter_Move");
    frame(&mut stack, &with, &mut assets, &[]);
    let back = (top(&stack), words(&stack, "LBL_NAME", &with));
    let left = frame(&mut stack, &with, &mut assets, &[Key::Back]);
    let gone = top(&stack);
    let setting = |key: &str, value: &str| vec![(key.to_string(), value.to_string())];
    vec![check(
        "pad_live_edits",
        expect(
            &format!("the edit sets {edited:?}; the page {page:?}"),
            edited
                == [setting(PAD_PRESET, "custom_2"), setting("pad.jump", "none")].concat()
                && page
                    == (
                        "Custom bindings".to_string(),
                        "Update Preset #2".to_string(),
                        "Restore Preset #2".to_string(),
                    ),
        )
        .and_then(|()| {
            expect(
                &format!("Update asks {replace:?}, Yes sets {saved_in:?}, then {after_save:?}; Restore asks {restore:?}, Yes sets {restored:?}"),
                replace
                    == (
                        pad_presets::CONFIRM,
                        "Replace Preset #2 with your current bindings?".to_string(),
                    )
                    && saved_in == setting(PAD_PRESET_SAVE, "custom_2")
                    && after_save == pad_presets::NAME
                    && restore
                        == (
                            pad_presets::CONFIRM,
                            "Restore Preset #2? Your Custom bindings will be replaced.".to_string(),
                        )
                    && restored
                        == [setting(PAD_PRESET, "custom_2"), setting("pad.yours_drop", "")].concat(),
            )
        })
        .and_then(|()| {
            expect(
                &format!("a built-in page {built_page:?} sets {into:?}, then {after_new:?}"),
                built_page == ("Custom bindings".to_string(), "Save as new preset".to_string())
                    && into == setting(PAD_PRESET_SAVE, "custom_3")
                    && after_new == pad_presets::NAME,
            )
        })
        .and_then(|()| {
            expect(
                &format!("opened on {opened:?}; the Bindings tab {swapped:?}; back {back:?}; Back sets {left:?}, then {gone:?}"),
                opened == "Custom bindings"
                    && swapped == pad_menu::BINDINGS
                    && back == (pad_presets::NAME, "Custom bindings".to_string())
                    && left.is_empty()
                    && gone != pad_presets::NAME,
            )
        })
        .map(|()| "edits are in use at once: the Custom bindings' Update and Restore ask, Save as new saves at once, Back asks nothing".into()),
    )]
}

/// The drawing's colours and the panel's words about them:
/// - Default's page has neither colour. LT Block's has the
///   presets' colour on the button it moves Block to (LT), and no accent. So has a
///   saved custom preset with its bindings.
/// - One change there (the bindings in use, its modified page) turns that
///   button alone to the accent. Saved, it has the presets' colour (it
///   differs from Default); restored, the page is as it was.
/// - The panel of the edited button says "Unsaved change to Tap (was:
///   Jump). Save to keep it." in the accent; of a button the preset moves,
///   "Default: Kick" on its Tap row in the presets' colour; of a
///   plain button nothing.
pub(super) fn colours() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_preset_colours", Err(why))];
    }
    let vm = saved();
    let mut stack = open(pad_presets::NAME, &vm, &mut assets);
    let default = marked(&drawn(&stack, &vm));
    frame(&mut stack, &vm, &mut assets, &[Key::NextPage]);
    let quick = marked(&drawn(&stack, &vm));
    // Past LT Block.
    frame(&mut stack, &vm, &mut assets, &[Key::NextPage]);
    let custom = marked(&drawn(&stack, &vm));
    let one = vm.pad_customs[0].clone();
    let with = pending(&vm, "custom_1", &one, &[("jump", "North")]);
    frame(&mut stack, &with, &mut assets, &[]);
    let edited = marked(&drawn(&stack, &with));
    // The panels' words.
    let note = |stack: &mut Stack, button: &str, vm: &ViewModel, assets: &mut Fake| {
        stack.press(&format!("{}{button}", pad_presets::CALLOUT));
        frame(stack, vm, assets, &[]);
        let state = stack.state_of(pad_presets::NOTE, vm);
        let words: String = (state.iter())
            .flat_map(|state| state.list.iter())
            .flat_map(|list| list.rows.iter())
            .map(|row| String::from_utf8_lossy(&row.text).into_owned())
            .collect::<Vec<_>>()
            .join(" ");
        let tint = (state.iter())
            .flat_map(|state| state.list.iter())
            .flat_map(|list| list.rows.first())
            .find_map(|row| row.tint);
        frame(stack, vm, assets, &[Key::Back]);
        (words, tint)
    };
    let first = edited.0.first().cloned().unwrap_or_else(String::new);
    let unsaved_note = note(&mut stack, &first, &with, &mut assets);
    let preset_note = note(&mut stack, "LeftTrigger2", &with, &mut assets);
    let plain_note = note(&mut stack, "West", &with, &mut assets);
    // Saved, and dropped.
    let mut after = vm.clone();
    after.pad_customs[0] = with.pad_keys.clone();
    after.pad_keys = with.pad_keys.clone();
    after.pad_preset = "custom_1".into();
    after.pad_matched = vec!["custom_1".into()];
    after.pad_base = "custom_1".into();
    frame(&mut stack, &after, &mut assets, &[]);
    let saved_marks = marked(&drawn(&stack, &after));
    frame(&mut stack, &vm, &mut assets, &[]);
    let dropped = marked(&drawn(&stack, &vm));
    let moved: Vec<String> = vec!["LeftTrigger2".to_string()];
    let sorted = |mut list: Vec<String>| {
        list.sort();
        list
    };
    vec![check(
        "pad_preset_colours",
        expect(
            &format!("Default {default:?}; LT Block {quick:?}; Custom #1 {custom:?}"),
            default == (Vec::new(), Vec::new())
                && quick.0.is_empty()
                && sorted(quick.1.clone()) == sorted(moved.clone())
                && custom == quick,
        )
        .and_then(|()| {
            expect(
                &format!("one edit {edited:?}; saved {saved_marks:?}; dropped {dropped:?}"),
                edited.0 == ["North"]
                    && sorted(edited.1.clone()) == sorted(moved.clone())
                    && saved_marks.0.is_empty()
                    && saved_marks.1.contains(&"North".to_string())
                    && dropped == custom,
            )
        })
        .and_then(|()| {
            expect(
                &format!("the panels' words {unsaved_note:?}, {preset_note:?}, {plain_note:?}"),
                unsaved_note.0.starts_with("Unsaved change to ")
                    && unsaved_note.0.ends_with("). Save to keep it.")
                    && unsaved_note.1 == Some(crate::paint::accent())
                    && preset_note.0.starts_with("Default: ")
                    && preset_note.1
                        == Some(pad_diagram::preset_colour(crate::paint::Palette::k1().base))
                    && plain_note.0.is_empty(),
            )
        })
        .map(|()| "the accent marks changes not yet saved alone; the presets' colour what differs from Default; the panel says which".into()),
    )]
}

/// The picker opens beside its callout, toward the drawing, and shows as
/// many rows as the page's box and its buttons' row hold, from 5 to 14
/// (`pad_presets::picker_place`): the bottom and left face buttons' to
/// their callouts' left, the left trigger's and D-pad down's to their
/// right, and Menu's, over the controller, to either side. Each has 8 at
/// least at 800x600, and keeps its size as it scrolls. It ends at its usual
/// edge under its one line of words, with no blank strip. (The probes' layout is not
/// stretched by the window, and its page box and Back button are put
/// where the game's are at 800x600: with the game's layout, `kjk gui
/// monkey` shows the counts at 800x600 and 1920x1080.)
pub(super) fn picker_rows() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_picker_rows", Err(why))];
    }
    // The page's box and its Back button where the game's layout has them
    // at 800x600: the probes' copies of KOTOR's parts are bare.
    if let Some(gui) = assets.layouts.get_mut("kjk:pad_presets") {
        for control in &mut gui.controls {
            let [left, top, width, height] = match control.tag.as_str() {
                "LBL_BOX" => [78, 134, 645, 364],
                "BTN_BACK" => [75, 516, 120, 28],
                _ => continue,
            };
            control.extent = fmt_odyssey::gui::Rect {
                left,
                top,
                width,
                height,
            };
        }
    }
    let vm = saved();
    let mut seen = Vec::new();
    let mut placed = Vec::new();
    let mut feet = Vec::new();
    let window = (800.0, 600.0);
    // Each button with the side the picker opens to: toward the drawing,
    // and for a callout over the controller either side.
    let sides = [
        ("South", Some(false)),
        ("LeftTrigger2", Some(true)),
        ("DPadDown", Some(true)),
        ("West", Some(false)),
        ("Start", None),
    ];
    for (button, rightward) in sides {
        let at = |pressed: &[Key]| UiInput {
            keys: pressed.to_vec(),
            window,
            dt: 0.016,
            ..UiInput::default()
        };
        let mut stack = Stack::new(crate::screens::open);
        stack.open(pad_presets::NAME, &vm);
        stack.step(&mut assets, &vm, &at(&[]));
        stack.press(&format!("BTN_PAD_{button}"));
        stack.step(&mut assets, &vm, &at(&[]));
        stack.step(&mut assets, &vm, &at(&[]));
        let callout = stack.extent_of(&format!("BTN_PAD_{button}"));
        stack.click_row(pad_presets::SLOTS, 0);
        stack.step(&mut assets, &vm, &at(&[]));
        stack.step(&mut assets, &vm, &at(&[]));
        let list = stack.extent_of(pad_presets::PICKS);
        let row = stack
            .control_of(pad_presets::PICKS)
            .and_then(|list| list.proto.map(|proto| proto.extent.height));
        let panel = stack.extent_of(pad_presets::BOX);
        // The page's box, down to the foot of its buttons' row.
        let back = stack.extent_of("LBL_BOX").and(stack.extent_of("BTN_BACK"));
        let page = stack
            .extent_of("LBL_BOX")
            .or(stack.extent_of("PAD_DIAGRAM"));
        let drawing = page.map(|mut page| {
            if let Some(back) = back {
                page.height = page.height.max(back.top + back.height - page.top);
            }
            page
        });
        let first = list.zip(row).map(|(list, row)| list.height / row.max(1));
        // Every row's action and what it shows at its right fit the row.
        let picks = stack.control_of(pad_presets::PICKS);
        let rows_shown = (stack.state_of(pad_presets::PICKS, &vm))
            .and_then(|state| state.list)
            .map_or_else(Vec::new, |list| list.rows);
        let fit = picks.and_then(|picks| picks.proto).is_some_and(|proto| {
            let room = crate::paint::row_room(&assets, &proto, false);
            rows_shown
                .iter()
                .filter(|row| row.value.is_some())
                .all(|row| {
                    let value = row.value.clone().unwrap_or_else(Vec::new);
                    let (pictured, buttons): (&[u8], Vec<String>) = match &row.badge {
                        Some(badge) => (&[crate::paint::BUTTON_MARK], vec![badge.clone()]),
                        None => (&[], Vec::new()),
                    };
                    let words = [row.text.as_slice(), b"  ", &value, pictured].concat();
                    crate::paint::row_wide(
                        &mut assets,
                        crate::skin::Source::Campaign,
                        &proto,
                        &words,
                        &buttons,
                    )
                    .is_some_and(|wide| wide <= room)
                })
        });
        // Scrolled to the end, the panel keeps its size.
        stack.step(
            &mut assets,
            &vm,
            &at(&[Key::ScrollDown, Key::ScrollDown, Key::ScrollDown]),
        );
        let scrolled = stack.extent_of(pad_presets::BOX);
        let inside = panel.zip(drawing).is_some_and(|(panel, drawing)| {
            panel.left >= drawing.left
                && panel.top >= drawing.top
                && panel.left + panel.width <= drawing.left + drawing.width
                && panel.top + panel.height <= drawing.top + drawing.height
        });
        // Beside its callout, on the side toward the drawing.
        let clear = panel.zip(callout).is_some_and(|(panel, callout)| {
            let right = panel.left >= callout.left + callout.width;
            let left = panel.left + panel.width <= callout.left;
            match rightward {
                Some(true) => right,
                Some(false) => left,
                None => right || left,
            }
        });
        // The drawing, which draws the panel's dark fill, comes after the
        // page's other words and its buttons, which the picker may stand
        // over.
        let order = |tag: &str| {
            (stack.layout_shown())
                .and_then(|gui| gui.controls.iter().position(|control| control.tag == tag))
        };
        let under = ["BTN_APPLY", "BTN_BACK", "LBL_DESC", "LBL_NAME"]
            .iter()
            .all(|tag| order(tag) < order("PAD_DIAGRAM"));
        // No blank strip at the foot: the words under the rows end at the
        // panel's usual edge.
        let note = stack.extent_of(pad_presets::NOTE);
        let foot = panel
            .zip(note)
            .map(|(panel, note)| panel.top + panel.height - (note.top + note.height));
        seen.push((first, inside && clear && under && fit, panel == scrolled));
        feet.push(foot);
        placed.push((panel, drawing, callout));
    }
    vec![check(
        "pad_picker_rows",
        expect(
            &format!("rows, inside the page and clear of the callout, and steady, by the bottom face button and the left trigger: {seen:?} (panel, page, callout: {placed:?})"),
            seen.iter().all(|(rows, placed, steady)| {
                rows.is_some_and(|rows| (8..=14).contains(&rows)) && *placed && *steady
            }),
        )
        .and_then(|()| {
            expect(
                &format!("the room under the words at each panel's foot {feet:?}"),
                feet.iter().all(|foot| *foot == Some(pad_presets::PANEL_EDGE)),
            )
        })
        .map(|()| {
            "the picker shows 5 to 14 rows, as many as the page holds by its callout".into()
        }),
    )]
}

/// Each row of a callout has its own colour (`pad_diagram::inks`), in
/// KOTOR's palette and KOTOR 2's:
/// - An edit not yet saved that adds a hold to D-pad down, whose callout
///   has a tap, a chord and the chord's hold, turns the Hold row's words
///   alone to the accent. The other rows stay in the words' colour, and
///   its leader, the leader's dot and its button stay plain.
/// - Lit (with the focus), every row is dark on the accent's band, the
///   Hold row too, with no chip of the page's fill.
/// - A saved preset's D-pad down, whose tap alone differs from
///   Default, has that row in the presets' colour and its chord's hold in
///   the words' colour, its leader plain. Its right stick, whose one row
///   differs, is wholly in the presets' colour, leader and button too.
/// - The panel of a button with two rows changed names both, by their
///   rows' names, with what each had.
pub(super) fn row_colours() -> Vec<Check> {
    use super::pad_presets::Fixed;
    use pad_diagram::{Inks, Tones};
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_row_colours", Err(why))];
    }
    let vm = saved();
    let default_rows = vm.pad_presets[0].1.clone();
    let with = pending(
        &vm,
        "default",
        &default_rows,
        &[("report", "DPadDown:Hold")],
    );
    let mut stack = open(pad_presets::NAME, &with, &mut assets);
    frame(&mut stack, &with, &mut assets, &[]);
    let edited = drawn(&stack, &with);
    // Two rows changed: the hold added and the chord's tap taken away.
    let two = pending(
        &vm,
        "default",
        &default_rows,
        &[("report", "DPadDown:Hold"), ("holster", "")],
    );
    frame(&mut stack, &two, &mut assets, &[]);
    stack.press(&format!("{}DPadDown", pad_presets::CALLOUT));
    frame(&mut stack, &two, &mut assets, &[]);
    let note: String = (stack.state_of(pad_presets::NOTE, &two).iter())
        .flat_map(|state| state.list.iter())
        .flat_map(|list| list.rows.iter())
        .map(|row| String::from_utf8_lossy(&row.text).into_owned())
        .collect::<Vec<_>>()
        .join(" ");
    // A saved preset with Lock on on RB, Saber style on the right stick and
    // Draw or holster on the D-pad's down tapped (as the removed Quick
    // Saber Style Swap had), on its page, the third.
    let mut moved = vm.clone();
    moved.pad_customs[0] = super::pad_presets::rows(&[
        ("lock_on", "RightTrigger"),
        ("saber_style", "RightThumb"),
        ("holster", "DPadDown"),
    ]);
    let mut stack = open(pad_presets::NAME, &moved, &mut assets);
    to_page(&mut stack, &moved, &mut assets, 2);
    let quick = drawn(&stack, &moved);
    let rgb = |colour: [f32; 4]| [colour[0], colour[1], colour[2]];
    let mut seen = Vec::new();
    for palette in [crate::paint::Palette::k1(), crate::paint::Palette::tsl()] {
        let tones = Tones {
            line: palette.base,
            words: palette.base,
            dark: palette.panel,
        };
        let accent = crate::paint::accent();
        let preset = pad_diagram::preset_colour(palette.base);
        let inked = |shown: &Shown, button: &str, lit: bool| -> Option<(Inks, Vec<Vec<String>>)> {
            let rect = [92.0, 186.0, 1700.0, 700.0];
            let plan = pad_diagram::plan_kind(
                rect,
                &shown.callouts,
                crate::icons::Kind::Xbox,
                &mut Fixed {
                    letter: 6.5,
                    line: 13.0,
                },
            );
            let label = plan.labels.iter().find(|label| label.button == button)?;
            let words = (label.lines.iter())
                .map(|(_, pieces)| {
                    (pieces.iter())
                        .map(|piece| String::from_utf8_lossy(&piece.words).into_owned())
                        .collect()
                })
                .collect();
            Some((pad_diagram::inks(label, lit, false, tones), words))
        };
        // Each piece's words with its colour and chip, the marks between
        // them left out.
        let pieces = |(inks, words): &(Inks, Vec<Vec<String>>)| -> Vec<(String, [f32; 3], bool)> {
            (words.iter().flatten())
                .zip(inks.pieces.iter().flatten())
                .filter(|(words, _)| words.as_str() != "/")
                .map(|(words, ink)| (words.clone(), rgb(ink.colour), ink.chip))
                .collect()
        };
        let plain_leader = |inks: &Inks| {
            rgb(inks.leader) != accent && rgb(inks.leader) != preset && inks.button.is_none()
        };
        let one_gold = inked(&edited, "DPadDown", false).is_some_and(|drawn| {
            let pieces = pieces(&drawn);
            pieces.len() == 4
                && pieces.iter().all(|(words, colour, chip)| {
                    !chip
                        && if words.starts_with("Hold:") {
                            *colour == accent
                        } else {
                            *colour == palette.base
                        }
                })
                && plain_leader(&drawn.0)
        });
        // The lit callout, changed or not, is washed and led in the
        // presets' colour (not gold, a change not yet saved), its words in
        // the colours they have unlit: its gold row stays gold.
        let unlit = inked(&edited, "DPadDown", false).map(|drawn| pieces(&drawn));
        let lit = inked(&edited, "DPadDown", true).is_some_and(|drawn| {
            unlit.as_ref() == Some(&pieces(&drawn)) && rgb(drawn.0.leader) == preset
        });
        let one_preset = inked(&quick, "DPadDown", false).is_some_and(|drawn| {
            let pieces = pieces(&drawn);
            pieces.len() == 2
                && pieces[0].1 == preset
                // The drawing says a chord's line without its "With".
                && pieces[1].0.starts_with("LB hold:")
                && pieces[1].1 == palette.base
                && plain_leader(&drawn.0)
        });
        let whole_preset = inked(&quick, "RightThumb", false).is_some_and(|drawn| {
            pieces(&drawn)
                .iter()
                .all(|(_, colour, _)| *colour == preset)
                && rgb(drawn.0.leader) == preset
                && drawn.0.button.map(rgb) == Some(preset)
        });
        seen.push((one_gold, lit, one_preset, whole_preset));
    }
    vec![check(
        "pad_row_colours",
        expect(
            &format!("K1 and TSL (one gold row, lit, one preset row, whole preset) {seen:?}"),
            seen.iter().all(|four| *four == (true, true, true, true)),
        )
        .and_then(|()| {
            expect(
                &format!("the panel's words {note:?}"),
                note == "Unsaved changes to Hold (was: nothing) and With LB (was: Low ready or holster). Save to keep them.",
            )
        })
        .map(|()| {
            "a callout colours its changed rows alone; its leader and button only where every row is".into()
        }),
    )]
}

/// Left and Right on a callout move to the nearest callout wholly that
/// side of it, and on the column at that edge stay: the left trigger's
/// callout, top of the left column, stays on Left and goes right on Right;
/// the top face button's, in the right column, goes left on Left and
/// stays on Right. Neither moves up or down its own column.
pub(super) fn callout_sides() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_callout_sides", Err(why))];
    }
    let vm = saved();
    let mut seen = Vec::new();
    for button in ["LeftTrigger2", "North"] {
        let tag = format!("{}{button}", pad_presets::CALLOUT);
        let mut moved = Vec::new();
        for key in [Key::Left, Key::Right] {
            let mut stack = open(pad_presets::NAME, &vm, &mut assets);
            stack.press(&tag);
            frame(&mut stack, &vm, &mut assets, &[]);
            frame(&mut stack, &vm, &mut assets, &[Key::Back]);
            let from = stack.focused().map(str::to_string);
            let start = stack.extent_of(&tag);
            frame(&mut stack, &vm, &mut assets, &[key]);
            let to = stack.focused().map(str::to_string);
            let end = to.as_deref().and_then(|to| stack.extent_of(to));
            let side = start.zip(end).map(|(start, end)| {
                if end.left >= start.left + start.width {
                    "right"
                } else if end.left + end.width <= start.left {
                    "left"
                } else {
                    "same column"
                }
            });
            moved.push((
                from,
                to.clone(),
                if to.as_deref() == Some(tag.as_str()) {
                    Some("stayed")
                } else {
                    side
                },
            ));
        }
        seen.push(moved);
    }
    let sides: Vec<Vec<Option<&str>>> = seen
        .iter()
        .map(|moved| moved.iter().map(|(_, _, side)| *side).collect())
        .collect();
    vec![check(
        "pad_callout_sides",
        expect(
            &format!(
                "Left, Right from the left trigger's and the top face button's callouts: {seen:?}"
            ),
            sides
                == [
                    vec![Some("stayed"), Some("right")],
                    vec![Some("left"), Some("stayed")],
                ],
        )
        .map(|()| "Left and Right move across the callouts, never along a column".into()),
    )]
}

/// The Apply button of the preset in use reads "Active", greyed
/// (`Look::greyed`), the hints name no A on it, and a press of it sets
/// nothing, in KOTOR and KOTOR 2:
/// - Default in use: its page says Preset active, and a press sets nothing.
/// - The next page says Apply, live, and its Apply sets `pad.preset`.
/// - With that preset in use its page says Preset active, Default's Apply,
///   and back on it Preset active again.
/// - An edit on the page in use makes it the modified page, with Save as
///   new preset, live.
/// - So does a change on the Bindings list, and the next page says
///   Apply, live.
pub(super) fn preset_active() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_preset_active", Err(why))];
    }
    let apply = |stack: &Stack, vm: &ViewModel| {
        let state = stack.state_of("BTN_APPLY", vm);
        (
            words(stack, "BTN_APPLY", vm),
            state.is_some_and(|state| state.disabled || state.look.greyed),
        )
    };
    let mut seen = Vec::new();
    for game in [vfs::Game::Kotor1, vfs::Game::Kotor2] {
        let mut vm = saved();
        vm.session.campaign = Some(game);
        let quick = vm.pad_presets[1].0.clone();
        let mut stack = open(pad_presets::NAME, &vm, &mut assets);
        let opened = apply(&stack, &vm);
        let focused = stack.focused().map(str::to_string);
        let hints: Vec<String> = (stack.hints(&mut assets, &vm).iter())
            .map(|hint| String::from_utf8_lossy(&hint.words).into_owned())
            .collect();
        // A on it, and a click.
        let mut pressed = frame(&mut stack, &vm, &mut assets, &[Key::Activate]);
        stack.press("BTN_APPLY");
        pressed.extend(frame(&mut stack, &vm, &mut assets, &[]));
        let still = top(&stack);
        frame(&mut stack, &vm, &mut assets, &[Key::NextPage]);
        let next = apply(&stack, &vm);
        let next_hints: Vec<String> = (stack.hints(&mut assets, &vm).iter())
            .map(|hint| String::from_utf8_lossy(&hint.words).into_owned())
            .collect();
        stack.press("BTN_APPLY");
        let applied = frame(&mut stack, &vm, &mut assets, &[]);
        let mut now = vm.clone();
        now.pad_preset.clone_from(&quick);
        now.pad_matched = vec![quick.clone()];
        frame(&mut stack, &now, &mut assets, &[]);
        let after = apply(&stack, &now);
        frame(&mut stack, &now, &mut assets, &[Key::PrevPage]);
        let back = apply(&stack, &now);
        frame(&mut stack, &now, &mut assets, &[Key::NextPage]);
        let again = apply(&stack, &now);
        // An edit not yet saved on Default's page, Default in use.
        let rows = vm.pad_presets[0].1.clone();
        let edited = pending(&vm, "default", &rows, &[("report", "DPadDown:Hold")]);
        let stack = open(pad_presets::NAME, &edited, &mut assets);
        let pending_apply = apply(&stack, &edited);
        // The bindings changed on the Bindings list: they match no preset.
        let mut changed = vm.clone();
        changed.pad_preset = String::new();
        changed.pad_matched = Vec::new();
        changed.pad_base = "default".into();
        let mut stack = open(pad_presets::NAME, &changed, &mut assets);
        let modified = apply(&stack, &changed);
        frame(&mut stack, &changed, &mut assets, &[Key::NextPage]);
        let other = apply(&stack, &changed);
        let active = ("Active".to_string(), true);
        let live = |words: &str| (words.to_string(), false);
        let ok = opened == active
            && focused.as_deref() == Some("BTN_APPLY")
            && !hints.iter().any(|hint| hint.contains("Apply"))
            && pressed.is_empty()
            && still == pad_presets::NAME
            && next == live("Apply")
            && next_hints.iter().any(|hint| hint == "Apply preset")
            && applied == vec![("pad.preset".to_string(), quick.clone())]
            && after == active
            && back == live("Apply")
            && again == active
            && pending_apply == live("Save as new preset")
            && modified == live("Save as new preset")
            && other == live("Apply");
        seen.push((
            ok,
            format!(
                "{game:?}: opened {opened:?} focused {focused:?} hints {hints:?}, pressed {pressed:?} then {still:?}, next {next:?}, applied {applied:?}, after {after:?}, back {back:?}, again {again:?}, pending {pending_apply:?}, modified {modified:?}, other {other:?}"
            ),
        ));
    }
    vec![check(
        "pad_preset_active",
        expect(
            &format!(
                "{:?}",
                seen.iter().map(|(_, said)| said).collect::<Vec<_>>()
            ),
            seen.iter().all(|(ok, _)| *ok),
        )
        .map(|()| {
            "the preset in use says Preset active, greyed, until the page or the bindings change"
                .into()
        }),
    )]
}

/// The power wheel's steps on X and B, buttons Default has beside Previous
/// and Next power's own (the D-pad's up and down), are in the wheel's
/// colour on every page that has them as Default does: on Default's own
/// page they were in the presets' colour, as though they differed from
/// Default, because the page's rows stand an action on each of its buttons
/// and Default's did not (`key_mapping::spread`). A preset that steps the
/// wheel on another button has that button's line in the presets' colour.
pub(super) fn wheel_steps_match_default() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_wheel_steps_match_default", Err(why))];
    }
    let steps = |rows: &mut Vec<KeyRow>, next: &str| {
        let mut previous = super::pad_presets::row("previous_power", "Previous power", "DPadUp");
        previous.more = vec!["West".into()];
        let mut stepping = super::pad_presets::row("next_power", "Next power", "DPadDown");
        stepping.more = vec![next.into()];
        rows.extend([previous, stepping]);
    };
    let mut vm = saved();
    steps(&mut vm.pad_keys, "East");
    for (_, rows) in &mut vm.pad_presets {
        steps(rows, "East");
    }
    steps(&mut vm.pad_customs[0], "East");
    // Custom #2 steps on with RB in place of B.
    steps(&mut vm.pad_customs[1], "RightTrigger");
    // The buttons whose wheel lines are in the presets' colour.
    let wheel_marked = |shown: &Shown| -> Vec<String> {
        (shown.callouts.iter())
            .filter(|callout| callout.wheel.iter().any(|segment| segment.preset))
            .map(|callout| callout.button.clone())
            .collect()
    };
    let mut stack = open(pad_presets::NAME, &vm, &mut assets);
    let mut pages = Vec::new();
    for _ in 0..4 {
        pages.push(wheel_marked(&drawn(&stack, &vm)));
        frame(&mut stack, &vm, &mut assets, &[Key::NextPage]);
    }
    let (default, quick, one, two) = (&pages[0], &pages[1], &pages[2], &pages[3]);
    let fine = default.is_empty()
        && quick.is_empty()
        && one.is_empty()
        && two.iter().any(|button| button == "RightTrigger")
        && !two.iter().any(|button| button == "West");
    vec![check(
        "pad_wheel_steps_match_default",
        super::pad_sections::verdict(
            fine,
            format!(
                "wheel lines in the presets' colour: Default {default:?}, LT Block {quick:?}, \
                 Custom #1 {one:?}, Custom #2 {two:?}"
            ),
        ),
    )]
}

/// None picked for the D-pad's left tapped, on Default's page, unbinds
/// what the slot shows (Swap to previous interaction) alone: following
/// while watching and the item step, on lines of their own there, keep
/// the button.
pub(super) fn none_keeps_aside() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_none_keeps_aside", Err(why))];
    }
    let vm = view("default");
    let mut stack = open(pad_presets::NAME, &vm, &mut assets);
    stack.press("BTN_PAD_DPadLeft");
    frame(&mut stack, &vm, &mut assets, &[]);
    stack.click_row(pad_presets::SLOTS, 0);
    frame(&mut stack, &vm, &mut assets, &[]);
    let picked = (stack.state_of(pad_presets::PICKS, &vm))
        .and_then(|state| state.list)
        .and_then(|list| list.rows.first().cloned())
        .map(|row| String::from_utf8_lossy(&row.text).into_owned());
    stack.click_row(pad_presets::PICKS, 0);
    let sets = frame(&mut stack, &vm, &mut assets, &[]);
    let keys: Vec<&str> = sets.iter().map(|(key, _)| key.as_str()).collect();
    vec![check(
        "pad_none_keeps_aside",
        expect(
            &format!("{picked:?} sets {sets:?}"),
            picked.as_deref() == Some("None")
                && keys.contains(&"pad.previous_interaction")
                && !keys.contains(&"pad.previous_item")
                && !keys.contains(&"pad.follow_previous"),
        )
        .map(|()| {
            "None on the D-pad's left tapped leaves Follow previous and Previous item there".into()
        }),
    )]
}
