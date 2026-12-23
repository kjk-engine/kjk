//! The Layout tab's edits not yet saved, and the custom presets saved from
//! them but not applied (`screens::pad_presets`, `screens::pad_unsaved::Ask`),
//! the colours of the drawing (`components::pad_diagram::preset_colour`)
//! and the panel's words about them, and how many rows the picker shows.

use super::menus::keys;
use super::pad_presets::{layouts, listing_of, rows, set, top, view, words};
use super::paint::Fake;
use super::{Check, check, expect};
use crate::components::pad_diagram::{self, Shown};
use crate::input::{Key, UiInput};
use crate::screen::Stack;
use crate::screens::key_mapping::{
    PAD_PENDING_DISCARD, PAD_PENDING_SAVE, PAD_PRESET, PAD_PRESET_EDIT,
};
use crate::screens::{pad_menu, pad_presets, pad_unsaved};
use crate::vm::{KeyRow, ViewModel};

/// The view: Default in use, Custom #1 saved with LT Block's
/// bindings and Custom #2 with Crouch on North.
pub(super) fn saved() -> ViewModel {
    let mut vm = view("default");
    vm.pad_matched = vec!["default".into()];
    vm.pad_customs = vec![vm.pad_presets[1].1.clone(), rows(&[("crouch", "North")])];
    vm
}

/// `vm` with the edits not yet saved of `preset`: its rows with `changed`.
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
        pad_pending: Some((preset.to_string(), rows)),
        ..vm.clone()
    }
}

/// An answer to a question: its box's lines, where its focus started,
/// what the answer set, and the screen on top after.
type Answered = (
    Vec<String>,
    Option<String>,
    Vec<(String, String)>,
    &'static str,
);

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

/// The edits not yet saved (`screens::pad_presets`):
/// - An edit on a saved preset's page sets the edit alone
///   (`pad.preset_edit`, `custom_2` and the change), and nothing in use.
/// - With edits the page is "Custom #2 (modified)", with Save and Discard
///   changes, and no Rename. Save saves them into it
///   (`pad.preset_pending_save`). Discard changes asks, and Yes drops them.
/// - On a built-in page the button is Save to a custom preset, which opens
///   the save box. An empty slot chosen there saves the edits into it, and
///   the page steps to that slot once the game has it.
/// - The tab opens on the page with the edits, and a switch to the
///   Bindings tab asks nothing and keeps them.
pub(super) fn pending_edits() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_pending_edits", Err(why))];
    }
    let vm = saved();
    // An edit on Custom #2's page (the fourth).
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
        stack
            .state_of("BTN_RENAME", &with)
            .is_some_and(|state| state.hidden),
    );
    stack.press("BTN_APPLY");
    let saved_in = frame(&mut stack, &with, &mut assets, &[]);
    // Discard changes asks, and Yes drops the edits.
    stack.press("BTN_DELETE");
    frame(&mut stack, &with, &mut assets, &[]);
    let revert = (top(&stack), super::pad_presets::message(&stack, &with));
    stack.press("BTN_OK");
    let dropped = frame(&mut stack, &with, &mut assets, &[]);
    // A built-in page's edits: Save as new, into the first empty slot,
    // applied, and the page steps to it.
    let default = vm.pad_presets[0].1.clone();
    let built = pending(&vm, "default", &default, &[("jump", "")]);
    let mut stack = open(pad_presets::NAME, &built, &mut assets);
    let built_page = (
        words(&stack, "LBL_NAME", &built),
        words(&stack, "BTN_APPLY", &built),
    );
    stack.press("BTN_APPLY");
    let into = frame(&mut stack, &built, &mut assets, &[]);
    let save_box = top(&stack);
    let mut after = saved();
    after.pad_customs.push(default.clone());
    after.pad_unapplied = vec!["custom_3".into()];
    frame(&mut stack, &after, &mut assets, &[]);
    let stepped = (top(&stack), words(&stack, "LBL_NAME", &after));
    // The tab opens on the edits' page; a switch of tabs asks nothing.
    let mut stack = open(pad_presets::NAME, &with, &mut assets);
    let opened = words(&stack, "LBL_NAME", &with);
    stack.press("BTN_Filter_Game");
    frame(&mut stack, &with, &mut assets, &[]);
    let swapped = top(&stack);
    stack.press("BTN_Filter_Move");
    frame(&mut stack, &with, &mut assets, &[]);
    let back = (top(&stack), words(&stack, "LBL_NAME", &with));
    let setting = |key: &str, value: &str| vec![(key.to_string(), value.to_string())];
    vec![check(
        "pad_pending_edits",
        expect(
            &format!("the edit sets {edited:?}; the page {page:?}"),
            edited == setting(PAD_PRESET_EDIT, "custom_2\npad.jump\tnone")
                && page
                    == (
                        "Custom #2 (modified)".to_string(),
                        "Save".to_string(),
                        "Discard changes".to_string(),
                        true,
                    ),
        )
        .and_then(|()| {
            expect(
                &format!("Save sets {saved_in:?}; Discard asks {revert:?}, Yes sets {dropped:?}"),
                saved_in == setting(PAD_PENDING_SAVE, "custom_2")
                    && revert
                        == (
                            pad_presets::CONFIRM,
                            "Discard your changes to Custom #2?".to_string(),
                        )
                    && dropped == setting(PAD_PENDING_DISCARD, ""),
            )
        })
        .and_then(|()| {
            expect(
                &format!("a built-in page {built_page:?} opens {save_box:?}, the third slot sets {into:?}, then {stepped:?}"),
                built_page == ("Default (modified)".to_string(), "Save as new preset".to_string())
                    && save_box == pad_presets::NAME
                    && into
                        == [
                            setting(PAD_PENDING_SAVE, "custom_3"),
                            setting(crate::screens::key_mapping::PAD_PRESET, "custom_3"),
                        ]
                        .concat()
                    && stepped == (pad_presets::NAME, "Custom #3".to_string()),
            )
        })
        .and_then(|()| {
            expect(
                &format!("opened on {opened:?}; the Bindings tab {swapped:?}; back {back:?}"),
                opened == "Custom #2 (modified)"
                    && swapped == pad_menu::BINDINGS
                    && back == (pad_presets::NAME, "Custom #2 (modified)".to_string()),
            )
        })
        .map(|()| "edits wait for Save: Save, Discard, a built-in page's Save as new, tabs keep them".into()),
    )]
}

/// The question about edits not yet saved (`pad_unsaved::Ask`, `PENDING`):
/// - Back, Menu and the Back button on the Layout tab, Back and the Back
///   button on the Bindings tab and Back on the Settings tab ask it, and so do the
///   triggers and the arrows, which do not step until it is answered.
/// - Its focus starts on Cancel. A custom preset not in use has Save and
///   apply, Save, Save as new and Discard changes; one in use Save, Save
///   as new and Discard; a built-in one Save as new and Discard. Each
///   answer sets
///   what it says and leaves; Cancel stays on the page with the edits.
/// - Asked by a trigger, Discard drops the edits and the page steps once
///   they are gone.
/// - With bindings saved nowhere too, leaving asks about those alone.
pub(super) fn pending_asks() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_pending_asks", Err(why))];
    }
    let vm = saved();
    let two = vm.pad_customs[1].clone();
    let with = pending(&vm, "custom_2", &two, &[("jump", "")]);
    let routes: [(&str, Option<Key>, Option<&str>); 9] = [
        (pad_menu::LAYOUT, Some(Key::Back), None),
        (pad_menu::LAYOUT, Some(Key::Accept), None),
        (pad_menu::LAYOUT, None, Some("BTN_BACK")),
        (pad_menu::LAYOUT, Some(Key::NextPage), None),
        (pad_menu::LAYOUT, Some(Key::PrevPage), None),
        (pad_menu::LAYOUT, None, Some("BTN_NEXT")),
        (pad_menu::BINDINGS, Some(Key::Back), None),
        (pad_menu::BINDINGS, None, Some("BTN_Cancel")),
        (pad_menu::SETTINGS, Some(Key::Back), None),
    ];
    let mut asked = Vec::new();
    for (tab, key, button) in routes {
        let mut stack = open(tab, &with, &mut assets);
        if let Some(button) = button {
            stack.press(button);
        }
        let keys: Vec<Key> = key.into_iter().collect();
        frame(&mut stack, &with, &mut assets, &keys);
        asked.push((top(&stack), words(&stack, "LBL_NAME", &with)));
    }
    // The answers, by Back on the Layout tab.
    let answer = |vm: &ViewModel, row: Option<usize>, assets: &mut Fake| {
        let mut stack = open(pad_presets::NAME, vm, assets);
        frame(&mut stack, vm, assets, &[Key::Back]);
        let listing = listing_of(&stack, vm);
        let focus = stack.focused().map(str::to_string);
        match row {
            Some(row) => stack.click_row("LB_MESSAGE", row),
            None => {
                stack.press("BTN_CANCEL");
            }
        }
        let sets = set(&stack.step(assets, vm, &keys(&[])).intents);
        stack.step(assets, vm, &keys(&[]));
        (listing, focus, sets, top(&stack))
    };
    let (listing, focus, ..) = answer(&with, Some(1), &mut assets);
    let save_apply = answer(&with, Some(1), &mut assets);
    let save = answer(&with, Some(2), &mut assets);
    let discard = answer(&with, Some(4), &mut assets);
    let cancel = answer(&with, None, &mut assets);
    let mut in_use = with.clone();
    in_use.pad_matched = vec!["custom_2".into()];
    in_use.pad_preset = "custom_2".into();
    let in_use = answer(&in_use, Some(1), &mut assets);
    let default = vm.pad_presets[0].1.clone();
    let built = pending(&vm, "default", &default, &[("jump", "")]);
    let built = answer(&built, Some(1), &mut assets);
    // A trigger's question: Discard, and the page steps once the edits are
    // gone.
    let mut stack = open(pad_presets::NAME, &with, &mut assets);
    frame(&mut stack, &with, &mut assets, &[Key::NextPage]);
    stack.click_row("LB_MESSAGE", 4);
    let step_sets = set(&stack.step(&mut assets, &with, &keys(&[])).intents);
    frame(&mut stack, &vm, &mut assets, &[]);
    let stepped = (top(&stack), words(&stack, "LBL_NAME", &vm));
    // Bindings saved nowhere too: their box alone.
    let both = ViewModel {
        pad_unsaved: true,
        pad_preset: String::new(),
        pad_matched: Vec::new(),
        ..with.clone()
    };
    let mut stack = open(pad_menu::BINDINGS, &both, &mut assets);
    frame(&mut stack, &both, &mut assets, &[Key::Back]);
    let first = top(&stack);
    stack.click_row("LB_MESSAGE", 5);
    frame(&mut stack, &both, &mut assets, &[]);
    let then = top(&stack);
    let setting = |key: &str, value: &str| (key.to_string(), value.to_string());
    let left =
        |answer: &Answered, sets: Vec<(String, String)>| answer.2 == sets && answer.3.is_empty();
    vec![check(
        "pad_pending_asks",
        expect(
            &format!("every route asks {asked:?}"),
            asked.iter().all(|(top, _)| *top == pad_unsaved::PENDING)
                && asked
                    .iter()
                    .filter(|(_, name)| !name.is_empty())
                    .all(|(_, name)| name == "Custom #2 (modified)"),
        )
        .and_then(|()| {
            expect(
                &format!("the question {listing:?}, focus {focus:?}"),
                listing
                    == [
                        "You have unsaved changes to Custom #2. Save them?",
                        "Save and apply",
                        "Save",
                        "Save as new preset",
                        "Discard changes",
                    ]
                    && focus.as_deref() == Some("BTN_CANCEL"),
            )
        })
        .and_then(|()| {
            expect(
                &format!("Save and apply {save_apply:?}; Save {save:?}; Discard {discard:?}; Cancel {cancel:?}"),
                left(
                    &save_apply,
                    vec![
                        setting(PAD_PENDING_SAVE, "custom_2"),
                        setting(PAD_PRESET, "custom_2"),
                    ],
                ) && left(&save, vec![setting(PAD_PENDING_SAVE, "custom_2")])
                    && left(&discard, vec![setting(PAD_PENDING_DISCARD, "")])
                    && cancel.2.is_empty()
                    && cancel.3 == pad_presets::NAME,
            )
        })
        .and_then(|()| {
            expect(
                &format!("in use {in_use:?}; built-in {built:?}"),
                in_use.0[1..] == ["Save", "Save as new preset", "Discard changes"]
                    && left(&in_use, vec![setting(PAD_PENDING_SAVE, "custom_2")])
                    && built.0[1..] == ["Save as new preset", "Discard changes"]
                    && left(
                        &built,
                        vec![
                            setting(PAD_PENDING_SAVE, "custom_3"),
                            setting(PAD_PRESET, "custom_3"),
                        ],
                    ),
            )
        })
        .and_then(|()| {
            expect(
                &format!("a trigger's Discard sets {step_sets:?}, then {stepped:?}; with bindings saved nowhere {first:?} then {then:?}"),
                step_sets == [setting(PAD_PENDING_DISCARD, "")]
                    && stepped == (pad_presets::NAME, "Custom #3 (empty)".to_string())
                    && first == pad_unsaved::SAVE_AS
                    && then.is_empty(),
            )
        })
        .map(|()| "every way out asks about edits not yet saved, once, and each answer does what it says".into()),
    )]
}

/// The question about a custom preset saved but not applied
/// (`pad_unsaved::Ask`, `UNAPPLIED`):
/// - Leaving by Back on the Layout tab with Custom #2 saved from edits and
///   not in use asks "You changed Custom #2 but didn't apply it. Apply it
///   now?", and the page shows Custom #2 under it. A renamed preset is
///   named as the delete question names it.
/// - Its focus starts on Cancel. Apply and leave sets `pad.preset` and
///   leaves; Leave without applying sets nothing and leaves; Cancel stays
///   on Custom #2's page.
/// - Nothing is asked once it is in use, or after it was applied (the game
///   drops it from `pad_unapplied`), nor on a switch of tabs. The Bindings
///   and Settings tabs ask it too, after the bindings saved nowhere alone.
/// - Of two, the one shown is asked about, else the last saved.
pub(super) fn unapplied() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_unapplied", Err(why))];
    }
    let mut vm = saved();
    vm.pad_unapplied = vec!["custom_2".into()];
    let answer = |vm: &ViewModel, row: Option<usize>, assets: &mut Fake| {
        let mut stack = open(pad_presets::NAME, vm, assets);
        frame(&mut stack, vm, assets, &[Key::Back]);
        let listing = listing_of(&stack, vm);
        let focus = stack.focused().map(str::to_string);
        match row {
            Some(row) => stack.click_row("LB_MESSAGE", row),
            None => {
                stack.press("BTN_CANCEL");
            }
        }
        let sets = set(&stack.step(assets, vm, &keys(&[])).intents);
        stack.step(assets, vm, &keys(&[]));
        (
            listing,
            focus,
            sets,
            top(&stack),
            words(&stack, "LBL_NAME", vm),
        )
    };
    let (listing, focus, ..) = answer(&vm, None, &mut assets);
    let apply = answer(&vm, Some(1), &mut assets);
    let leave = answer(&vm, Some(2), &mut assets);
    let cancel = answer(&vm, None, &mut assets);
    let mut named = vm.clone();
    named.pad_custom_names = vec![String::new(), "Duel".into()];
    let (named, ..) = answer(&named, None, &mut assets);
    // In use: nothing asked.
    let mut live = vm.clone();
    live.pad_matched = vec!["custom_2".into()];
    live.pad_preset = "custom_2".into();
    let mut stack = open(pad_presets::NAME, &live, &mut assets);
    frame(&mut stack, &live, &mut assets, &[Key::Back]);
    let unasked = top(&stack);
    // Tabs ask nothing; the Bindings and Settings tabs ask it on leaving.
    let mut stack = open(pad_presets::NAME, &vm, &mut assets);
    stack.press("BTN_Filter_Mini");
    frame(&mut stack, &vm, &mut assets, &[]);
    let swapped = top(&stack);
    frame(&mut stack, &vm, &mut assets, &[Key::Back]);
    let from_settings = top(&stack);
    let mut stack = open(pad_menu::BINDINGS, &vm, &mut assets);
    frame(&mut stack, &vm, &mut assets, &[Key::Back]);
    let from_bindings = top(&stack);
    let unsaved = ViewModel {
        pad_unsaved: true,
        pad_preset: String::new(),
        pad_matched: Vec::new(),
        ..vm.clone()
    };
    let mut stack = open(pad_menu::BINDINGS, &unsaved, &mut assets);
    frame(&mut stack, &unsaved, &mut assets, &[Key::Back]);
    let precedence = top(&stack);
    // Two: the one shown, else the last.
    let mut two = vm.clone();
    two.pad_unapplied = vec!["custom_1".into(), "custom_2".into()];
    let (last, ..) = answer(&two, None, &mut assets);
    let mut stack = open(pad_presets::NAME, &two, &mut assets);
    to_page(&mut stack, &two, &mut assets, 2);
    frame(&mut stack, &two, &mut assets, &[Key::Back]);
    let shown = listing_of(&stack, &two);
    let setting = |key: &str, value: &str| vec![(key.to_string(), value.to_string())];
    vec![check(
        "pad_unapplied",
        expect(
            &format!("the question {listing:?}, focus {focus:?}; renamed {named:?}"),
            listing
                == [
                    "You changed Custom #2 but didn't apply it. Apply it now?",
                    "Apply and leave",
                    "Leave without applying",
                ]
                && focus.as_deref() == Some("BTN_CANCEL")
                && named.first().map(String::as_str)
                    == Some("You changed custom preset #2, \"Duel\" but didn't apply it. Apply it now?"),
        )
        .and_then(|()| {
            expect(
                &format!("Apply {apply:?}; Leave {leave:?}; Cancel {cancel:?}"),
                apply.2 == setting(PAD_PRESET, "custom_2")
                    && apply.3.is_empty()
                    && leave.2.is_empty()
                    && leave.3.is_empty()
                    && cancel.2.is_empty()
                    && cancel.3 == pad_presets::NAME
                    && cancel.4 == "Custom #2",
            )
        })
        .and_then(|()| {
            expect(
                &format!("in use {unasked:?}; a tab {swapped:?}, Settings' Back {from_settings:?}, Bindings' {from_bindings:?}, with bindings saved nowhere {precedence:?}"),
                unasked.is_empty()
                    && swapped == pad_menu::SETTINGS
                    && from_settings == pad_unsaved::UNAPPLIED
                    && from_bindings == pad_unsaved::UNAPPLIED
                    && precedence == pad_unsaved::SAVE_AS,
            )
        })
        .and_then(|()| {
            expect(
                &format!("of two, from Default {:?}, from Custom #1 {:?}", last.first(), shown.first()),
                last.first().is_some_and(|line| line.contains("Custom #2"))
                    && shown.first().is_some_and(|line| line.contains("Custom #1")),
            )
        })
        .map(|()| "leaving with a saved preset not applied asks once, on its page, and each answer does what it says".into()),
    )]
}

/// The drawing's colours and the panel's words about them:
/// - Default's page has neither colour. LT Block's has the
///   presets' colour on the button it moves Block to (LT), and no accent. So has a
///   saved custom preset with its bindings.
/// - One edit not yet saved there turns that button alone to the accent.
///   Saved, it has the presets' colour (it differs from Default); dropped,
///   the page is as it was.
/// - The panel of the edited button says "Unsaved change to Tap (was:
///   Jump). Save to keep it." in the accent; of a button the preset moves,
///   "Different from Default: Tap (Default: Kick)." in the presets' colour; of a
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
    after.pad_customs[0] = with
        .pad_pending
        .clone()
        .map_or_else(Vec::new, |(_, rows)| rows);
    frame(&mut stack, &after, &mut assets, &[]);
    let saved_marks = marked(&drawn(&stack, &after));
    frame(&mut stack, &vm, &mut assets, &[]);
    let dropped = marked(&drawn(&stack, &vm));
    let moved: Vec<String> = vec!["LeftTrigger2".to_string()];
    let sorted = |mut list: Vec<String>| {
        list.sort();
        list
    };
    let tint = pad_diagram::preset_colour(crate::paint::Palette::k1().base);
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
                    && preset_note.0.starts_with("Different from Default: ")
                    && preset_note.1 == Some(tint)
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
        let lit_gold = inked(&edited, "DPadDown", true).is_some_and(|drawn| {
            pieces(&drawn)
                .iter()
                .all(|(_, colour, chip)| *colour == palette.panel && !chip)
        });
        let one_preset = inked(&quick, "DPadDown", false).is_some_and(|drawn| {
            let pieces = pieces(&drawn);
            pieces.len() == 2
                && pieces[0].1 == preset
                && pieces[1].0.starts_with("With LB, hold:")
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
        seen.push((one_gold, lit_gold, one_preset, whole_preset));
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

/// The Apply button of the preset in use reads "Preset active", greyed
/// (`Look::greyed`), the hints name no A on it, and a press of it sets
/// nothing, in KOTOR and KOTOR 2:
/// - Default in use: its page says Preset active, and a press sets nothing.
/// - The next page says Apply, live, and its Apply sets `pad.preset`.
/// - With that preset in use its page says Preset active, Default's Apply,
///   and back on it Preset active again.
/// - An edit not yet saved on the page in use makes it Save to a custom
///   preset, live.
/// - Bindings that match no preset (a change on the Bindings list) make
///   the preset's page the modified one, with Save to a custom preset,
///   and the next page Apply, both live.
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
        let active = ("Preset active".to_string(), true);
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
            && modified == live("Save to a custom preset")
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

/// The Bindings tab's buttons with edits not yet saved, as the Layout
/// tab's (`key_mapping::pad_saving`, `pad_undo`):
/// - With none, Save reads Preset active, greyed; Cancel reads Back.
/// - With edits to a custom preset, Save saves them into it
///   (`pad.preset_pending_save`), and the line over the list says the
///   preset is modified; Discard changes shows beside Default.
/// - With edits to a built-in one, Save as new saves them into the first
///   empty slot, and applies it.
/// - Default asks first; Yes sets the preset's edits to Default's rows
///   (`pad.preset_edit`), saving nothing.
pub(super) fn bindings_save() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_bindings_save", Err(why))];
    }
    let vm = saved();
    let button = |stack: &Stack, vm: &ViewModel, tag: &str| {
        let state = stack.state_of(tag, vm);
        (
            words(stack, tag, vm),
            state
                .as_ref()
                .is_some_and(|state| state.disabled || state.look.greyed),
            state.as_ref().is_some_and(|state| state.hidden),
        )
    };
    let stack = open(pad_menu::BINDINGS, &vm, &mut assets);
    let active = (
        button(&stack, &vm, "BTN_Accept"),
        button(&stack, &vm, "BTN_Cancel").0,
        button(&stack, &vm, "BTN_Discard").2,
    );
    let two = vm.pad_customs[1].clone();
    let with = pending(&vm, "custom_2", &two, &[("jump", "")]);
    let mut stack = open(pad_menu::BINDINGS, &with, &mut assets);
    let edited = (
        button(&stack, &with, "BTN_Accept"),
        button(&stack, &with, "BTN_Discard").0,
        stack
            .state_of("LST_MATCHES", &with)
            .and_then(|state| state.list)
            .and_then(|list| list.rows.first().cloned())
            .map(|row| String::from_utf8_lossy(&row.text).into_owned()),
    );
    stack.press("BTN_Accept");
    let saved_in = frame(&mut stack, &with, &mut assets, &[]);
    let default = vm.pad_presets[0].1.clone();
    let built = pending(&vm, "default", &default, &[("jump", "")]);
    let mut stack = open(pad_menu::BINDINGS, &built, &mut assets);
    let built_words = button(&stack, &built, "BTN_Accept").0;
    stack.press("BTN_Accept");
    let built_sets = frame(&mut stack, &built, &mut assets, &[]);
    let built_box = top(&stack);
    let mut stack = open(pad_menu::BINDINGS, &with, &mut assets);
    stack.press("BTN_Default");
    frame(&mut stack, &with, &mut assets, &[]);
    let asked = (top(&stack), super::pad_presets::message(&stack, &with));
    stack.press("BTN_OK");
    let reset = frame(&mut stack, &with, &mut assets, &[]);
    vec![check(
        "pad_bindings_save",
        expect(
            &format!(
                "with none: Save {:?}, Cancel {:?}, Discard hidden {}",
                active.0, active.1, active.2
            ),
            active.0 == ("Preset active".to_string(), true, false)
                && active.1 == "Back"
                && active.2,
        )
        .and_then(|()| {
            expect(
                &format!("with edits to Custom #2 {edited:?}; Save sets {saved_in:?}"),
                edited.0.0 == "Save"
                    && !edited.0.1
                    && edited.1 == "Discard changes"
                    && edited.2.as_deref() == Some("Matches: Custom #2 (modified)")
                    && saved_in == [(PAD_PENDING_SAVE.to_string(), "custom_2".to_string())],
            )
        })
        .and_then(|()| {
            expect(
                &format!(
                    "with edits to Default: {built_words:?} sets {built_sets:?}, then {built_box:?}"
                ),
                built_words == "Save as new preset"
                    && built_box == pad_menu::BINDINGS
                    && built_sets
                        == [
                            (PAD_PENDING_SAVE.to_string(), "custom_3".to_string()),
                            ("pad.preset".to_string(), "custom_3".to_string()),
                        ],
            )
        })
        .and_then(|()| {
            expect(
                &format!("Default asks {asked:?}; Yes sets {reset:?}"),
                asked.0 == pad_presets::CONFIRM
                    && asked.1.contains("Custom #2")
                    && reset.len() == 1
                    && reset[0].0 == PAD_PRESET_EDIT
                    && reset[0].1.starts_with("custom_2\n"),
            )
        })
        .map(|()| "the Bindings tab saves, discards and resets as the Layout tab does".into()),
    )]
}

/// The hold of Y that discards edits not yet saved, on the Layout tab and
/// the Bindings tab alike:
/// - Held a second, its ring is half full (`Stack::held`), and let go
///   then nothing opens and the ring is gone.
/// - Held past two seconds the warning opens, "Discard your changes to
///   Custom #2?", its focus on No; the ring is gone. No keeps the edits:
///   nothing is set and the tab is on top again.
pub(super) fn y_hold() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_y_hold", Err(why))];
    }
    let vm = saved();
    let two = vm.pad_customs[1].clone();
    let with = pending(&vm, "custom_2", &two, &[("jump", "")]);
    let up = |stack: &mut Stack, assets: &mut Fake| {
        stack.step(
            assets,
            &with,
            &UiInput {
                raw: vec![pad_menu::Y_UP.to_string()],
                ..keys(&[])
            },
        );
        stack.step(assets, &with, &keys(&[]));
    };
    let mut checks = Vec::new();
    for (name, screen) in [
        ("pad_y_hold_layout", pad_presets::NAME),
        ("pad_y_hold_bindings", pad_menu::BINDINGS),
    ] {
        let mut stack = open(screen, &with, &mut assets);
        super::pad_sections::held_for(&mut stack, &with, &mut assets, 1.0, false);
        let half = (stack.held(), top(&stack));
        up(&mut stack, &mut assets);
        let let_go = (stack.held(), top(&stack));
        let mut stack = open(screen, &with, &mut assets);
        super::pad_sections::held_for(&mut stack, &with, &mut assets, 2.1, false);
        let warned = (
            top(&stack),
            super::pad_presets::message(&stack, &with),
            stack.focused().map(str::to_string),
            stack.held(),
        );
        stack.press("BTN_CANCEL");
        let mut kept = frame(&mut stack, &with, &mut assets, &[]);
        up(&mut stack, &mut assets);
        kept.extend(frame(&mut stack, &with, &mut assets, &[]));
        let after = top(&stack);
        checks.push(check(
            name,
            expect(
                &format!(
                    "a second {half:?}, let go {let_go:?}; past two {warned:?}; No sets {kept:?}, then {after:?}"
                ),
                half.0.is_some_and(|ring| (0.4..=0.6).contains(&ring))
                    && half.1 == screen
                    && let_go == (None, screen)
                    && warned.0 == pad_presets::CONFIRM
                    && warned.1 == "Discard your changes to Custom #2?"
                    && warned.2.as_deref() == Some("BTN_CANCEL")
                    && warned.3.is_none()
                    && kept.is_empty()
                    && after == screen,
            )
            .map(|()| "a hold of Y discards after a warning, and letting go early does nothing".into()),
        ));
    }
    checks
}

/// The power wheel's steps on LB and LT, buttons Default has beside Previous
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
        previous.more = vec!["LeftTrigger".into()];
        let mut stepping = super::pad_presets::row("next_power", "Next power", "DPadDown");
        stepping.more = vec![next.into()];
        rows.extend([previous, stepping]);
    };
    let mut vm = saved();
    steps(&mut vm.pad_keys, "LeftTrigger2");
    for (_, rows) in &mut vm.pad_presets {
        steps(rows, "LeftTrigger2");
    }
    steps(&mut vm.pad_customs[0], "LeftTrigger2");
    // Custom #2 steps on with RB in place of LT.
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
        && !two.iter().any(|button| button == "LeftTrigger");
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
