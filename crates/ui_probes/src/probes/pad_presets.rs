//! The controller presets: the key mapping's Presets row, the presets
//! screen it opens (`screens::pad_presets`), and the drawing of the
//! controller with its callouts (`components::pad_diagram`).

use fmt_odyssey::gui::{Control, Gui, Kind};

use super::menus::{keys, root};
use super::paint::{Fake, button};
use super::{Check, check, expect};
use crate::components::pad_diagram::{self, Callout, Measure, Side};
use crate::input::{Key, UiInput};
use crate::intent::Intent;
use crate::screen::Stack;
use crate::screens::key_mapping::PAD_PRESETS;
use crate::screens::{pad_menu, pad_presets, pad_unsaved};
use crate::vm::{KeyRow, ViewModel};

/// The presets screen's layout file, each KOTOR part it copies a bare
/// control: a button or a list for a part named as one, else a label.
fn file_layout() -> Result<Gui, String> {
    use crate::layout_files::{Tokens, parse, standalone_gui, standalone_text};
    let name = "kjk:pad_presets";
    let (file, text) = standalone_text(name).ok_or(format!("no layout file {name}"))??;
    let tokens = Tokens::read()?;
    let parsed = parse(&file, &text, &tokens)?;
    let parts: Vec<(&str, &str)> = text
        .lines()
        .filter_map(|line| {
            line.trim()
                .strip_prefix("part = \"")?
                .strip_suffix('"')?
                .split_once(':')
        })
        .collect();
    let part = |tag: &str| {
        let list = tag.starts_with("LST_");
        Control {
            kind: if tag.starts_with("BTN_") {
                Kind::Button
            } else if list {
                Kind::ListBox
            } else {
                Kind::Label
            },
            proto: list.then(|| Box::new(button("PROTOITEM", [0, 0, 10, 10], b""))),
            ..button(tag, [0, 0, 10, 10], b"")
        }
    };
    standalone_gui(&file, &parsed, &tokens, &mut |layout| {
        Ok(root(
            800,
            600,
            (parts.iter())
                .filter(|(of, _)| *of == layout)
                .map(|(_, tag)| part(tag))
                .collect(),
        ))
    })
}

/// The key mapping's page, the message box and the presets screen.
pub(super) fn layouts(assets: &mut Fake) -> Result<(), String> {
    let mut list = button("LST_EventList", [20, 60, 400, 300], b"");
    list.kind = Kind::ListBox;
    list.proto = Some(Box::new(button("PROTOITEM", [20, 60, 400, 30], b"")));
    assets.layouts.insert(
        "optkeymapping",
        root(
            640,
            480,
            vec![
                list,
                button("BTN_Accept", [20, 400, 80, 20], b""),
                button("BTN_Cancel", [120, 400, 80, 20], b""),
                button("BTN_Default", [220, 400, 80, 20], b""),
                button("BTN_Filter_Move", [20, 20, 80, 20], b""),
                button("BTN_Filter_Game", [120, 20, 80, 20], b""),
                button("BTN_Filter_Mini", [220, 20, 80, 20], b""),
            ],
        ),
    );
    let mut message = button("LB_MESSAGE", [20, 20, 300, 60], b"");
    message.kind = Kind::ListBox;
    message.proto = Some(Box::new(button("PROTOITEM", [20, 20, 300, 18], b"")));
    assets.layouts.insert(
        "confirm",
        root(
            340,
            160,
            vec![
                message,
                button("BTN_OK", [120, 90, 100, 20], b""),
                button("BTN_CANCEL", [120, 120, 100, 20], b""),
            ],
        ),
    );
    // The options' page the Settings tab is on, with the controls its
    // rows are.
    assets.layouts.insert(
        "optgraphics",
        root(
            800,
            600,
            [
                "LBL_TITLE",
                "LBL_BAR4",
                "LBL_GAMMA",
                "SLI_GAMMA",
                "BTN_RESOLUTION",
                "CB_SHADOWS",
                "CB_GRASS",
                "CB_FORCESPEED",
                "BTN_ADVANCED",
                "BTN_BACK",
                "BTN_DEFAULT",
            ]
            .iter()
            .zip(0..)
            .map(|(tag, at)| button(tag, [20, 140 + at * 30, 200, 24], b""))
            .collect(),
        ),
    );
    // KOTOR's box for a save's name, which renames a preset.
    assets.layouts.insert(
        "savename",
        root(
            412,
            130,
            vec![
                Control {
                    kind: Kind::Label,
                    ..button("LBL_TITLE", [16, 7, 380, 32], b"")
                },
                Control {
                    kind: Kind::Label,
                    ..button("EDITBOX", [20, 41, 372, 29], b"")
                },
                button("BTN_OK", [150, 75, 100, 20], b""),
                button("BTN_CANCEL", [150, 100, 100, 20], b""),
            ],
        ),
    );
    assets.layouts.insert("kjk:pad_presets", file_layout()?);
    Ok(())
}

/// The Layout page's first hint: the pad's Select and the controller type.
const TYPE_HINT: &str = "Select: Controller type: Xbox (automatic)";
/// The hint for the bumpers, which step the controller menu's tabs.
const TABS_HINT: &str = "LeftTrigger+RightTrigger: Tabs";

pub(super) fn row(action: &str, label: &str, key: &str) -> KeyRow {
    KeyRow {
        action: action.into(),
        label: label.into(),
        key: key.into(),
        movement: false,
        shares: Vec::new(),
        ..Default::default()
    }
}

/// A few of the default preset's rows, with `changed` over them.
pub(super) fn rows(changed: &[(&str, &str)]) -> Vec<KeyRow> {
    let mut rows = vec![
        row("modifier", "Chord modifier", "LeftTrigger"),
        row("jump", "Jump", "South"),
        row("crouch", "Crouch (hold)", "East"),
        row("leave_talk", "Leave a conversation", "East"),
        row("block", "Block (Advanced rules)", "LeftTrigger"),
        row("kick", "Kick", "RightTrigger"),
        row("lock_on", "Lock-On", "RightThumb"),
        row("wheel", "Power wheel", "RightTrigger:Hold"),
        row("saber_style", "Saber style", "DPadDown"),
        row(
            "previous_interaction",
            "Swap to previous interaction",
            "DPadLeft",
        ),
        row("holster", "Low ready or holster weapon", "LB+DPadDown"),
        row("orbit", "Free look (hold)", "LB+DPadDown:Hold"),
        row("bar_1", "Action bar slot 1", "LB+South"),
        row("quick_save", "Quick save", "LB+Start"),
        row("report", "Report a bug", ""),
    ];
    for (action, key) in changed {
        if let Some(row) = rows.iter_mut().find(|row| row.action == *action) {
            row.key = (*key).to_string();
        }
    }
    rows
}

/// `new` put in `rows`: over the row of the same action, if there is one,
/// else after them.
pub(super) fn set_row(rows: &mut Vec<KeyRow>, new: KeyRow) {
    match rows
        .iter_mut()
        .find(|row| !row.action.is_empty() && row.action == new.action)
    {
        Some(row) => row.key = new.key,
        None => rows.push(new),
    }
}

/// The changes to `rows` that give the defaults of layout 18, before
/// layout 19 moved Lock on, Saber style, Free look and Draw or holster
/// (Kick and Follow, which `rows` leave out, are the probes' own).
const LAYOUT_18: [(&str, &str); 4] = [
    ("lock_on", "RightTrigger"),
    ("saber_style", "RightThumb"),
    ("orbit", "LB+DPadLeft"),
    ("holster", "DPadDown"),
];

/// The rows of a saved slot for the probes: LT Block's, and
/// then two of the player's own, each different (`at` from 0).
fn slot_rows(vm: &ViewModel, at: usize) -> Vec<KeyRow> {
    match at % 3 {
        0 => vm.pad_presets[1].1.clone(),
        1 => rows(&[("crouch", "North")]),
        _ => rows(&[("quick_save", "Select")]),
    }
}

/// A view with every preset's rows, as the game gives them, and the
/// bindings matching the preset `in_use` (none when it is empty).
pub(super) fn view(in_use: &str) -> ViewModel {
    let changes: [&[(&str, &str)]; 2] = [
        &[],
        &[("block", "LeftTrigger2"), ("alt_attack", "LB+LeftTrigger2")],
    ];
    ViewModel {
        pad_keys: rows(&[]),
        pad_presets: PAD_PRESETS
            .iter()
            .zip(changes)
            .map(|((name, _), changed)| (name.to_string(), rows(changed)))
            .collect(),
        pad_preset: in_use.into(),
        pad_names: [
            ("LeftTrigger", "LB"),
            ("RightTrigger", "RB"),
            ("LeftTrigger2", "LT"),
            ("RightTrigger2", "RT"),
            ("RightThumb", "RS"),
            ("Start", "Menu"),
        ]
        .map(|(button, name)| (button.to_string(), name.to_string()))
        .to_vec(),
        pad_kind: "xbox".into(),
        pad_playing: true,
        ..ViewModel::default()
    }
}

/// The words of the control `tag` on the top screen.
pub(super) fn words(stack: &Stack, tag: &str, vm: &ViewModel) -> String {
    stack
        .state_of(tag, vm)
        .and_then(|state| state.text)
        .map_or_else(String::new, |text| {
            String::from_utf8_lossy(&text).into_owned()
        })
}

/// The words of the top screen's message box, its lines joined.
pub(super) fn message(stack: &Stack, vm: &ViewModel) -> String {
    stack
        .state_of("LB_MESSAGE", vm)
        .and_then(|state| state.list)
        .map_or_else(String::new, |list| {
            (list.rows.iter())
                .map(|row| String::from_utf8_lossy(&row.text).into_owned())
                .collect::<Vec<_>>()
                .join(" ")
        })
}

/// The words of the rows of the top screen's message list.
pub(super) fn listing_of(stack: &Stack, vm: &ViewModel) -> Vec<String> {
    stack
        .state_of("LB_MESSAGE", vm)
        .and_then(|state| state.list)
        .map_or_else(Vec::new, |list| {
            (list.rows.iter())
                .map(|row| String::from_utf8_lossy(&row.text).into_owned())
                .collect()
        })
}

pub(super) fn top(stack: &Stack) -> &'static str {
    stack.top().map_or("", |id| id.0)
}

/// The settings a frame's intents set.
pub(super) fn set(intents: &[Intent]) -> Vec<(String, String)> {
    intents
        .iter()
        .filter_map(|intent| match intent {
            Intent::Setting(key, value)
                // The Layout tab's page told to the game changes nothing.
                if key != crate::screens::key_mapping::PAD_PAGE =>
            {
                Some((key.clone(), value.clone()))
            }
            _ => None,
        })
        .collect()
}

/// The controller menu (`screens::pad_menu`):
/// - The Bindings tab's list starts with the preset the bindings match, as
///   a heading (Custom while they match none), and then a row for each
///   of the four custom presets' slots, in the accent colour, an empty
///   one marked so at its right. The bindings follow under their
///   headings, and no other row has a colour of its own.
/// - Activating an empty slot's row sets `pad.preset_save` for it at
///   once, and the Bindings tab stays on top. A saved slot's row asks
///   first, and Yes sets `pad.preset_save` for that preset.
/// - The bumpers step through Layout, Bindings and Settings, and a click
///   on a tab opens it. Each tab marks itself as the one chosen.
/// - The Settings tab is the controller's options page, its rows as they
///   were.
/// - Mouse and Keyboard has its own two tabs and no controller rows.
pub(super) fn menu() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_menu", Err(why))];
    }
    let listed = |vm: &ViewModel, assets: &mut Fake| {
        let mut page = Stack::new(crate::screens::open);
        page.open(pad_menu::BINDINGS, vm);
        page.step(assets, vm, &keys(&[]));
        // The line over the list that names the preset matched, then the
        // list's rows.
        let rows: Vec<(String, Option<[f32; 3]>, bool, String)> = ["LST_MATCHES", "LST_EventList"]
            .iter()
            .filter_map(|tag| page.state_of(tag, vm).and_then(|state| state.list))
            .flat_map(|list| {
                list.rows
                    .into_iter()
                    .map(|row| {
                        (
                            String::from_utf8_lossy(&row.text).into_owned(),
                            row.tint,
                            row.section,
                            String::from_utf8_lossy(row.value.as_deref().unwrap_or(&[]))
                                .into_owned(),
                        )
                    })
                    .collect::<Vec<_>>()
            })
            .collect();
        (page, rows)
    };
    let vm = view("lt_block");
    let (mut page, rows) = listed(&vm, &mut assets);
    let (_, custom) = listed(&view(""), &mut assets);
    // The list's press lands on the first binding's row, as the headings
    // are passed over.
    let saved = set(&page.step(&mut assets, &vm, &keys(&[Key::Activate])).intents);
    page.step(&mut assets, &vm, &keys(&[]));
    let after_save = top(&page);
    let mut full = view("default");
    full.pad_customs = vec![full.pad_presets[1].1.clone(); 4];
    let (_, full_rows) = listed(&full, &mut assets);
    // The tabs, from Layout: the bumpers on and back, then clicks.
    let chosen = |stack: &Stack, vm: &ViewModel| -> Vec<bool> {
        pad_menu::TABS
            .iter()
            .map(|(tag, ..)| stack.state_of(tag, vm).is_some_and(|state| state.selected))
            .collect()
    };
    let mut stack = Stack::new(crate::screens::open);
    stack.open(pad_menu::LAYOUT, &vm);
    stack.step(&mut assets, &vm, &keys(&[]));
    let mut walked = vec![(top(&stack), chosen(&stack, &vm))];
    for key in [Key::NextTab, Key::NextTab, Key::PrevTab, Key::PrevTab] {
        stack.step(&mut assets, &vm, &keys(&[key]));
        stack.step(&mut assets, &vm, &keys(&[]));
        walked.push((top(&stack), chosen(&stack, &vm)));
    }
    let mut clicked = Vec::new();
    for tag in ["BTN_Filter_Mini", "BTN_Filter_Game", "BTN_Filter_Move"] {
        stack.press(tag);
        stack.step(&mut assets, &vm, &keys(&[]));
        stack.step(&mut assets, &vm, &keys(&[]));
        clicked.push(top(&stack));
    }
    // The Settings tab's rows.
    let mut settings = Stack::new(crate::screens::open);
    settings.open(pad_menu::SETTINGS, &vm);
    settings.step(&mut assets, &vm, &keys(&[]));
    let settings_rows: Vec<String> = [
        "LBL_GAMMA",
        "CB_SHADOWS",
        "CB_GRASS",
        "CB_FORCESPEED",
        "BTN_ADVANCED",
    ]
    .iter()
    .map(|tag| words(&settings, tag, &vm))
    .collect();
    // The key mapping.
    let mut keymap = Stack::new(crate::screens::open);
    assets
        .layouts
        .insert("kjk:mouse_keyboard", super::menus::mouse_keyboard_layout());
    keymap.open("options_keymap", &vm);
    keymap.step(&mut assets, &vm, &keys(&[]));
    let no_pad_tab = keymap
        .state_of("BTN_Filter_Mini", &vm)
        .is_none_or(|state| state.hidden);
    let mut keymap_tabs = Vec::new();
    for _ in 0..3 {
        keymap.step(&mut assets, &vm, &keys(&[Key::NextTab]));
        keymap_tabs.push(
            ["BTN_TAB_BINDINGS", "BTN_TAB_SETTINGS"]
                .iter()
                .position(|tag| {
                    keymap
                        .state_of(tag, &vm)
                        .is_some_and(|state| state.selected)
                }),
        );
    }
    let one = |at: usize| (0..3).map(|tab| tab == at).collect::<Vec<bool>>();
    vec![check(
        "pad_menu",
        expect(
            &format!("the Bindings tab's list: {rows:?}"),
            rows.first()
                == Some(&(
                    "Matches: LT Block".to_string(),
                    None,
                    true,
                    String::new(),
                ))
                && rows.get(1).map(|row| (row.0.as_str(), row.2)) == Some(("Chords", true))
                && rows.get(2).map(|row| row.0.as_str()) == Some("Chord modifier")
                && rows.iter().all(|row| !row.0.contains("Custom #")),
        )
        .and_then(|()| {
            expect(
                &format!("Custom while the bindings match none: {:?}", custom.first()),
                custom.first().map(|row| row.0.as_str()) == Some("Matches: Custom"),
            )
        })
        .and_then(|()| {
            expect(
                &format!(
                    "the first press sets {saved:?} and opens {after_save:?}; with four presets saved the list is {full_rows:?}"
                ),
                saved.is_empty()
                    && after_save == "key_entry"
                    && full_rows.len() == rows.len()
                    && full_rows.iter().all(|row| !row.0.contains("Custom #")),
            )
        })
        .and_then(|()| {
            expect(
                &format!("the bumpers step the tabs {walked:?}, clicks open them {clicked:?}"),
                walked
                    == [
                        (pad_menu::LAYOUT, one(0)),
                        (pad_menu::BINDINGS, one(1)),
                        (pad_menu::SETTINGS, one(2)),
                        (pad_menu::BINDINGS, one(1)),
                        (pad_menu::LAYOUT, one(0)),
                    ]
                    && clicked == [pad_menu::SETTINGS, pad_menu::BINDINGS, pad_menu::LAYOUT],
            )
        })
        .and_then(|()| {
            expect(
                &format!("the Settings tab's rows as they were: {settings_rows:?}"),
                settings_rows
                    == [
                        "Look Speed",
                        "Invert look",
                        "Vibration",
                        "Aim Assist",
                        "Aim Assist Tuning",
                    ],
            )
        })
        .and_then(|()| {
            expect(
                &format!("the key mapping has two tabs and no controller's: hidden {no_pad_tab}, stepped {keymap_tabs:?}"),
                no_pad_tab && keymap_tabs == [Some(1), Some(0), Some(1)],
            )
        })
        .map(|()| {
            "Layout, Bindings and Settings by the bumpers and by clicks; the Bindings tab names the preset matched and saves a custom one; the key mapping is the keyboard's".into()
        }),
    )]
}

/// The presets screen:
/// - It opens on the preset in use, and on Default while the bindings
///   match none, with the focus on Apply.
/// - Right, the right trigger and the right arrow step on, round the end.
///   Left, the left trigger and the left arrow step back, round the start.
///   Stepping sets nothing.
/// - Activate on Apply sets the preset shown, and the screen stays open.
///   Back closes it and sets nothing.
/// - With unsaved bindings, a step and Apply ask first
///   (`pad_unsaved::Unsaved`). Cancel stays on the page and sets nothing.
///   Discard before a step puts the bindings back, and the step goes on
///   once they are. Discard before Apply sets the preset alone. Save opens
///   the save box, and a new preset saved there is followed by the
///   preset applied.
pub(super) fn screen() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_presets_screen", Err(why))];
    }
    let open = |vm: &ViewModel, assets: &mut Fake| {
        let mut stack = Stack::new(crate::screens::open);
        stack.open(pad_presets::NAME, vm);
        stack.step(assets, vm, &keys(&[]));
        stack
    };
    let vm = view("lt_block");
    let mut stack = open(&vm, &mut assets);
    let first = (
        words(&stack, "LBL_NAME", &vm),
        stack.focused().map(str::to_string),
    );
    let in_use = stack
        .state_of("LBL_USE", &vm)
        .is_some_and(|state| !state.hidden);
    // Left and Right only move the focus: along the buttons under the
    // drawing, or among the callouts. The triggers alone change the preset.
    let stays = {
        let mut still = open(&vm, &mut assets);
        let mut names = Vec::new();
        for key in [
            Key::Right,
            Key::Right,
            Key::Left,
            Key::Up,
            Key::Left,
            Key::Right,
        ] {
            still.step(&mut assets, &vm, &keys(&[key]));
            names.push(words(&still, "LBL_NAME", &vm));
        }
        names
    };
    // Six steps on, past the four empty slots and the first built-in
    // preset, come back round to where it opened.
    let mut seen = Vec::new();
    let mut stepped = Vec::new();
    for key in [
        Key::NextPage,
        Key::NextPage,
        Key::NextPage,
        Key::NextPage,
        Key::NextPage,
        Key::NextPage,
    ] {
        stepped.extend(set(&stack.step(&mut assets, &vm, &keys(&[key])).intents));
        seen.push(words(&stack, "LBL_NAME", &vm));
    }
    let not_in_use = {
        stack.step(&mut assets, &vm, &keys(&[Key::NextPage]));
        let hidden = stack
            .state_of("LBL_USE", &vm)
            .is_some_and(|state| state.hidden);
        stack.step(&mut assets, &vm, &keys(&[Key::PrevPage]));
        hidden
    };
    let mut back = Vec::new();
    for key in [Key::PrevPage, Key::PrevPage] {
        stepped.extend(set(&stack.step(&mut assets, &vm, &keys(&[key])).intents));
        back.push(words(&stack, "LBL_NAME", &vm));
    }
    // The arrows, as a click presses them.
    stack.press("BTN_NEXT");
    stack.step(&mut assets, &vm, &keys(&[]));
    let arrow_on = words(&stack, "LBL_NAME", &vm);
    // Back past the four slots and the preset in use.
    for _ in 0..5 {
        stack.press("BTN_PREV");
        stack.step(&mut assets, &vm, &keys(&[]));
    }
    stack.press("BTN_PREV");
    stepped.extend(set(&stack.step(&mut assets, &vm, &keys(&[])).intents));
    let arrow_back = words(&stack, "LBL_NAME", &vm);
    // A click leaves the focus on its arrow. A step by a key puts it on
    // Apply again.
    let on_arrow = stack.focused().map(str::to_string);
    stack.step(&mut assets, &vm, &keys(&[Key::NextPage]));
    stack.step(&mut assets, &vm, &keys(&[Key::PrevPage]));
    // Default, not in use, is shown now. Activate on Apply
    // sets it.
    let focus = stack.focused().map(str::to_string);
    let applied = set(&stack
        .step(&mut assets, &vm, &keys(&[Key::Activate]))
        .intents);
    let after_apply = top(&stack);
    // Back from another preset sets nothing.
    let mut stack = open(&vm, &mut assets);
    stack.step(&mut assets, &vm, &keys(&[Key::NextPage]));
    let backed = set(&stack.step(&mut assets, &vm, &keys(&[Key::Back])).intents);
    let after_back = top(&stack);
    // Unsaved bindings, which match no preset.
    let own = ViewModel {
        pad_unsaved: true,
        ..view("")
    };
    let mut stack = open(&own, &mut assets);
    let own_first = words(&stack, "LBL_NAME", &own);
    let asked = set(&stack
        .step(&mut assets, &own, &keys(&[Key::NextPage]))
        .intents);
    stack.step(&mut assets, &own, &keys(&[]));
    let asking = (top(&stack), words(&stack, "LBL_NAME", &own));
    // Apply, on the first page.
    let mut stack = open(&own, &mut assets);
    stack.step(&mut assets, &own, &keys(&[Key::Activate]));
    stack.step(&mut assets, &own, &keys(&[]));
    stack.step(&mut assets, &own, &keys(&[]));
    let apply_asks = top(&stack);
    let last_row = listing_of(&stack, &own).pop().unwrap_or_else(String::new);
    stack.click_row("LB_MESSAGE", 5);
    let agreed = set(&stack.step(&mut assets, &own, &keys(&[])).intents);
    stack.step(&mut assets, &own, &keys(&[]));
    let after_yes = top(&stack);
    let mut stack = open(&own, &mut assets);
    stack.step(&mut assets, &own, &keys(&[Key::Activate]));
    stack.step(&mut assets, &own, &keys(&[]));
    stack.step(&mut assets, &own, &keys(&[]));
    let saved = set(&stack
        .step(&mut assets, &own, &keys(&[Key::Activate]))
        .intents);
    stack.step(&mut assets, &own, &keys(&[]));
    let after_save = top(&stack);
    let preset = |name: &str| vec![("pad.preset".to_string(), name.to_string())];
    vec![check(
        "pad_presets_screen",
        expect(
            &format!("opens on the preset in use, on Apply: {first:?}, in use {in_use}; Left and Right keep it: {stays:?}"),
            first == ("LT Block".to_string(), Some("BTN_APPLY".to_string())) && in_use
                && stays.iter().all(|name| name == "LT Block"),
        )
        .and_then(|()| {
            expect(
                &format!("steps on and round: {seen:?}; another is not in use: {not_in_use}"),
                seen
                    == [
                        "Custom #1 (empty)",
                        "Custom #2 (empty)",
                        "Custom #3 (empty)",
                        "Custom #4 (empty)",
                        "Default",
                        "LT Block",
                    ]
                    && not_in_use,
            )
        })
        .and_then(|()| {
            expect(
                &format!("steps back and round: {back:?}, the arrows {arrow_on:?} {arrow_back:?}"),
                back == ["Default", "Custom #4 (empty)"]
                    && arrow_on == "Default"
                    && arrow_back == "Default",
            )
        })
        .and_then(|()| {
            expect(
                &format!("stepping sets nothing: {stepped:?}"),
                stepped.is_empty(),
            )
        })
        .and_then(|()| {
            expect(
                &format!("Apply ({focus:?}) sets the preset shown: {applied:?}, then {after_apply:?}"),
                on_arrow.as_deref() == Some("BTN_PREV")
                    && focus.as_deref() == Some("BTN_APPLY")
                    && applied == preset("default")
                    && after_apply == pad_presets::NAME,
            )
        })
        .and_then(|()| {
            expect(
                &format!("Back sets nothing: {backed:?}, then {after_back:?}"),
                backed.is_empty() && after_back.is_empty(),
            )
        })
        .and_then(|()| {
            expect(
                &format!(
                    "unsaved bindings: opens on {own_first:?}, a step sets {asked:?} and shows {asking:?}"
                ),
                own_first == "Default"
                    && asked.is_empty()
                    && asking == (pad_presets::NAME, "LT Block".to_string()),
            )
        })
        .and_then(|()| {
            expect(
                &format!(
                    "Apply asks {apply_asks:?} with {last_row:?}, which sets {agreed:?} {after_yes:?}; a slot sets {saved:?} {after_save:?}"
                ),
                apply_asks == pad_unsaved::SAVE_AS
                    && last_row == "Discard and apply"
                    && agreed == preset("default")
                    && after_yes == pad_presets::NAME
                    && saved
                        == vec![
                            ("pad.preset_save".to_string(), "custom_1".to_string()),
                            ("pad.preset".to_string(), "default".to_string()),
                        ]
                    && after_save == pad_presets::NAME,
            )
        })
        .map(|()| {
            "opens on the preset in use; arrows, keys and bumpers step and wrap; Apply sets, Back does not; a step asks nothing, and Apply over bindings that match no preset opens the save box".into()
        }),
    )]
}

/// Words as wide as their letters, each `letter` wide, on lines `line`
/// tall.
pub(super) struct Fixed {
    pub(super) letter: f32,
    pub(super) line: f32,
}

impl Measure for Fixed {
    fn width(&mut self, size: f32, words: &[u8]) -> f32 {
        words.len() as f32 * self.letter * size
    }

    fn line(&mut self, size: f32) -> f32 {
        self.line * size
    }
}

/// The words of a callout, its segments joined.
fn said(callout: &Callout) -> (String, String) {
    let joined = |segments: &[pad_diagram::Segment]| {
        segments
            .iter()
            .map(|segment| {
                let words = String::from_utf8_lossy(&segment.words);
                if segment.accent {
                    format!("*{words}")
                } else if segment.preset {
                    format!("+{words}")
                } else {
                    words.into_owned()
                }
            })
            .collect::<Vec<_>>()
            .join(" / ")
    };
    (joined(&callout.alone), joined(&callout.chorded))
}

/// A preset's callouts say what each button does, clicked and held, alone
/// and with the chord modifier. What differs from the default preset is
/// marked for the presets' colour (a plus here), and nothing for the
/// accent colour, which marks only edits not saved. An action that only stands
/// in for another for a moment is left out, a button with nothing bound
/// says None, and the menu button says Menu.
pub(super) fn callouts() -> Vec<Check> {
    let vm = view("default");
    let of = |index: usize| {
        let callouts = pad_presets::callouts(&vm.pad_presets[index].1, &vm.pad_presets[0].1, &vm);
        move |button: &str| {
            callouts
                .iter()
                .find(|callout| callout.button == button)
                .map(said)
        }
    };
    let pair = |alone: &str, chorded: &str| Some((alone.to_string(), chorded.to_string()));
    let default = of(0);
    let lt_block = of(1);
    let shown = [
        default("RightTrigger"),
        default("East"),
        default("South"),
        default("LeftTrigger"),
        default("Start"),
        default("DPadLeft"),
        default("DPadDown"),
        default("RightThumb"),
        default("North"),
        lt_block("LeftTrigger2"),
        lt_block("LeftTrigger"),
        lt_block("RightTrigger"),
    ];
    let wanted = [
        pair("Kick / Hold: Power wheel", ""),
        pair("Crouch", ""),
        pair("Jump", "With LB: Slot 1"),
        pair("Block", "Chord modifier"),
        pair("Menu", "With LB: Quick save"),
        pair("Previous interaction", ""),
        pair(
            "Saber style",
            "With LB: Low ready or holster / With LB, hold: Free look",
        ),
        pair("Lock on", ""),
        pair("", "None"),
        pair("+Block", ""),
        // LB is the chord modifier alone.
        pair("", "Chord modifier"),
        pair("Kick / Hold: Power wheel", ""),
    ];
    // The buttons with anything in the presets' colour, for each preset,
    // and none in the accent colour.
    let accented: Vec<Vec<String>> = (0..vm.pad_presets.len())
        .map(|index| {
            pad_presets::callouts(&vm.pad_presets[index].1, &vm.pad_presets[0].1, &vm)
                .iter()
                .filter(|callout| callout.preset() && !callout.accent())
                .map(|callout| callout.button.clone())
                .collect()
        })
        .collect();
    let differ: [&[&str]; 2] = [&[], &["LeftTrigger2"]];
    vec![check(
        "pad_presets_callouts",
        expect(&format!("{shown:?}"), shown == wanted)
            .and_then(|()| {
                expect(
                    &format!("Default marks nothing, the others only what differs: {accented:?}"),
                    accented.len() == differ.len()
                        && accented
                            .iter()
                            .zip(differ)
                            .all(|(marked, differ)| marked == differ),
                )
            })
            .map(|()| "clicks, holds and chords named; changes marked; moments left out".into()),
    )]
}

/// How near the Xbox drawing's narrowest gap between neighbouring leaders
/// another drawing's may come, in the same box (`diagram_plan`).
const LEADER_GAP_SHARE: f32 = 0.25;

/// The drawing's plan, for every preset's callouts in boxes from 4:3 to
/// 21:9 and words from small to large:
/// - Every callout has its words and a leader.
/// - No two callouts' words overlap, none is outside the box, no two
///   leaders cross, and no leader runs through another's words.
/// - The left column's words all end at one line and the right column's
///   all start at one, and the controller is in the box's middle across
///   (never far from it; the plans where the columns keep it off the
///   middle are counted).
/// - All of this for every kind of pad's drawing, in the boxes the Layout
///   page has at 800x600, 1024x768, 1280x720, 1280x800, 1920x1080 and
///   2560x1080 as well.
/// - Where the callouts' longer words have a shorter (`SHORTHANDS`), a
///   drawing has the one or the other, never both.
/// - The power wheel's lines, for the D-pad's callouts with their default
///   wheel lines, all start "In power wheel:" or all "In wheel:", never
///   both on one drawing: the longer words where there is room (the
///   widest box with the smallest words), and the shorter in narrower
///   boxes with large words, as at 800x600.
/// - Neighbouring leaders on one side stay at least `LEADER_GAP_SHARE` of
///   the Xbox drawing's narrowest gap apart, in the same box.
pub(super) fn diagram_plan() -> Vec<Check> {
    let vm = view("default");
    let mut planned = 0;
    let mut long = 0;
    let mut short = 0;
    let mut sided = Vec::new();
    let mut narrowest = std::collections::BTreeMap::new();
    let result = (|| {
        let callouts_of = |index: usize| {
            // With the action bar's second set as by default (`set_rows`).
            let rows = set_rows(&vm.pad_presets[index].1);
            let mut callouts = pad_presets::callouts(&rows, &set_rows(&vm.pad_presets[0].1), &vm);
            // The probes' presets bind none of the wheel's actions: the
            // D-pad's, LB's and LT's callouts get the wheel's lines they
            // have by default.
            for callout in &mut callouts {
                let wheel = match callout.button.as_str() {
                    "DPadUp" | "LeftTrigger" => "In power wheel: Previous power",
                    "DPadDown" | "LeftTrigger2" => "In power wheel: Next power",
                    "DPadLeft" => "In power wheel: Previous interaction",
                    "DPadRight" => "In power wheel: Next interaction",
                    _ => continue,
                };
                if callout.wheel.is_empty() {
                    callout.wheel = vec![pad_diagram::Segment {
                        words: wheel.as_bytes().to_vec(),
                        accent: false,
                        preset: false,
                    }];
                }
            }
            callouts
        };
        // The Layout page's boxes (`PAD_DIAGRAM`) and their letters.
        let pages = [
            (617.0, 242.0, 10.0, 17.0),
            (789.0, 349.0, 10.0, 17.0),
            (987.0, 325.0, 10.0, 17.0),
            (988.0, 366.0, 10.0, 17.0),
            (1480.0, 525.0, 10.0, 17.0),
        ];
        let boxes = [(617.0, 300.0), (740.0, 300.0), (823.0, 300.0)]
            .into_iter()
            .flat_map(|(width, height)| {
                [(4.0, 8.0), (5.0, 10.0), (6.5, 13.0), (8.0, 16.0)]
                    .map(|(letter, line)| (width, height, letter, line))
            });
        for (index, (name, _)) in vm.pad_presets.iter().enumerate() {
            let callouts = callouts_of(index);
            for ((width, height, letter, line), kind) in boxes
                .clone()
                .chain(pages)
                .flat_map(|each| crate::icons::Kind::ALL.map(|kind| (each, kind)))
            {
                {
                    let rect = [92.0, 186.0, width, height];
                    let plan =
                        pad_diagram::plan_kind(rect, &callouts, kind, &mut Fixed { letter, line });
                    let at = format!(
                        "{} {name} ({index}) in {width}x{height}, letters {letter}",
                        kind.key()
                    );
                    if plan.labels.len() != callouts.len() {
                        return Err(format!(
                            "{at}: {} callouts, {} drawn",
                            callouts.len(),
                            plan.labels.len()
                        ));
                    }
                    pad_diagram::faults(&plan, rect).map_err(|why| format!("{at}: {why}"))?;
                    // The leaders of callouts next to each other keep as
                    // far apart as the Xbox drawing's do in the same box.
                    if kind != crate::icons::Kind::Xbox {
                        let xbox = pad_diagram::leader_gap(&pad_diagram::plan_kind(
                            rect,
                            &callouts,
                            crate::icons::Kind::Xbox,
                            &mut Fixed { letter, line },
                        ));
                        let (gap, one, two) = pad_diagram::leader_gap_at(&plan);
                        if gap < xbox * LEADER_GAP_SHARE {
                            return Err(format!(
                                "{at}: {one}'s and {two}'s leaders {gap:.1} apart, the Xbox drawing's {xbox:.1}"
                            ));
                        }
                        let worst = narrowest
                            .entry(kind.key())
                            .or_insert((f32::MAX, String::new()));
                        if gap / xbox < worst.0 {
                            *worst = (
                                gap / xbox,
                                format!("{at}, {one} and {two}: {gap:.1} to {xbox:.1}"),
                            );
                        }
                    }
                    let edges = |side: Side| -> Vec<f32> {
                        plan.labels
                            .iter()
                            .filter(|label| label.side == side)
                            .map(|label| match side {
                                Side::Left => label.rect[0] + label.rect[2],
                                _ => label.rect[0],
                            })
                            .collect()
                    };
                    for side in [Side::Left, Side::Right] {
                        let edges = edges(side);
                        if edges
                            .windows(2)
                            .any(|pair| (pair[0] - pair[1]).abs() > 0.01)
                        {
                            return Err(format!(
                                "{at}: a column's words are not in line: {edges:?}"
                            ));
                        }
                    }
                    // The controller is in the middle where the columns leave
                    // room for it there, and never far from it.
                    let middle = plan.pad[0] + plan.pad[2] / 2.0;
                    let off = (middle - (rect[0] + rect[2] / 2.0)).abs();
                    if off > rect[2] * 0.15 {
                        return Err(format!("{at}: the controller is far from the middle"));
                    }
                    if off > 0.5 {
                        sided.push(format!("{at}: {off:.0}"));
                    }
                    // Never a longer and a shorter word on one drawing.
                    let words: Vec<String> = (plan.labels.iter())
                        .flat_map(|label| &label.lines)
                        .map(|(_, pieces)| {
                            pieces
                                .iter()
                                .map(|piece| String::from_utf8_lossy(&piece.words))
                                .collect()
                        })
                        .collect();
                    let has = |part: &str| words.iter().any(|line| line.contains(part));
                    let mixed = pad_diagram::SHORTHANDS
                        .iter()
                        .any(|(longer, _)| has(longer))
                        && pad_diagram::SHORTHANDS
                            .iter()
                            .any(|(_, shorter)| has(shorter));
                    if mixed {
                        return Err(format!("{at}: longer and shorter words mixed: {words:?}"));
                    }
                    // Each line of the wheel's: whether it has the longer words.
                    let starts: Vec<Option<bool>> = (plan.labels.iter())
                        .flat_map(|label| &label.lines)
                        .flat_map(|(_, pieces)| pieces)
                        .filter(|piece| piece.wheel && piece.words.len() > 3)
                        .map(|piece| {
                            if piece.words.starts_with(b"In power wheel: ") {
                                Some(true)
                            } else if piece.words.starts_with(b"In wheel: ") {
                                Some(false)
                            } else {
                                None
                            }
                        })
                        .collect();
                    let longer = starts.iter().filter(|start| **start == Some(true)).count();
                    if starts.is_empty()
                        || starts.contains(&None)
                        || (longer > 0 && longer < starts.len())
                    {
                        return Err(format!(
                            "{at}: the wheel's lines' words are mixed or missing: {starts:?}"
                        ));
                    }
                    if longer > 0 {
                        long += 1;
                    } else {
                        short += 1;
                        if width == 823.0 && letter == 4.0 && kind == crate::icons::Kind::Xbox {
                            return Err(format!("{at}: the wheel's lines shortened with room"));
                        }
                    }
                    planned += 1;
                }
            }
        }
        // A mod's long action names, on a button alone and with the
        // modifier, on either side: still every callout drawn (the long
        // words cut short), inside the box, clear of the others, in the
        // page's boxes at every size.
        let mut modded = callouts_of(0);
        for callout in &mut modded {
            let long: &[u8] = match callout.button.as_str() {
                "DPadUp" => b"With LB: Summon the Ancient Holocron of the Sith Lords",
                "North" => b"Open the Very Long Named Mod Window",
                _ => continue,
            };
            let segment = pad_diagram::Segment {
                words: long.to_vec(),
                accent: false,
                preset: false,
            };
            // In the place of the game's action there.
            if callout.button == "North" {
                callout.alone = vec![segment];
            } else {
                callout.chorded = vec![segment];
            }
        }
        for ((width, height, letter, line), kind) in pages
            .into_iter()
            .flat_map(|each| crate::icons::Kind::ALL.map(|kind| (each, kind)))
        {
            let rect = [92.0, 186.0, width, height];
            let plan = pad_diagram::plan_kind(rect, &modded, kind, &mut Fixed { letter, line });
            let at = format!("{} with a mod's long names in {width}x{height}", kind.key());
            if plan.labels.len() != modded.len() {
                return Err(format!("{at}: {} callouts drawn", plan.labels.len()));
            }
            pad_diagram::faults(&plan, rect).map_err(|why| format!("{at}: {why}"))?;
            planned += 1;
        }
        // Boxes from narrow to wide, with large words, as at 800x600: never
        // the two words on one drawing, and the shorter in some.
        let mut narrow = Vec::new();
        for width in (360..=900).step_by(20) {
            for letter in [6.5, 8.0] {
                let rect = [92.0, 186.0, width as f32, 300.0];
                let measure = &mut Fixed {
                    letter,
                    line: letter * 2.0,
                };
                let plan = pad_diagram::plan(rect, &callouts_of(0), measure);
                let starts: Vec<bool> = (plan.labels.iter())
                    .flat_map(|label| &label.lines)
                    .flat_map(|(_, pieces)| pieces)
                    .filter(|piece| piece.wheel && piece.words.len() > 3)
                    .map(|piece| piece.words.starts_with(b"In wheel: "))
                    .collect();
                if starts.iter().any(|shorter| *shorter) && starts.iter().any(|shorter| !shorter) {
                    return Err(format!(
                        "in {width}x300, letters {letter}, the wheel's lines mixed {starts:?}"
                    ));
                }
                if starts.first() == Some(&true) {
                    narrow.push(width);
                    short += 1;
                }
            }
        }
        if narrow.is_empty() {
            return Err("the wheel's lines never shortened, in any box".into());
        }
        Ok(())
    })();
    vec![check(
        "pad_diagram_plan",
        result.map(|()| {
            format!(
                "{planned} drawings planned: every callout drawn, none overlapping, no leaders crossing, the columns in line; the wheel's lines long in {long}, short in {short}, never mixed; off the middle in {}: {:?}; neighbouring leaders' narrowest gap as a share of the Xbox drawing's: {}",
                sided.len(),
                sided.iter().take(8).collect::<Vec<_>>(),
                narrowest
                    .iter()
                    .map(|(kind, (share, at))| format!("{kind} {share:.2} ({at})"))
                    .collect::<Vec<_>>()
                    .join("; ")
            )
        }),
    )]
}

/// The custom presets a player saves, on the presets screen:
/// - After the built-in presets come the four custom presets' slots,
///   always. An empty one says so after its name, draws the controller
///   faintly with no callouts, and its button says Save current bindings
///   here. Save asks first, with No focused. Yes sets `pad.preset_save`
///   for that slot and leaves the presets open.
/// - A saved preset has its slot's page. Apply sets it as it sets a
///   built-in one. With the player's own bindings it asks first
///   (`pad_unsaved::Unsaved`), and Discard sets it.
/// - A saved preset's page has a Delete button, which the pad's X and the
///   Delete key press too. Delete asks first. Yes sets `pad.preset_delete`
///   to the preset, and the page stays on its slot, now empty. No sets
///   nothing.
/// - A built-in preset's page and an empty slot's have no Delete button,
///   and X and the Delete key do nothing there.
/// - The hint bar names A by the page: Apply preset, or Save current
///   bindings here on an empty slot. It names X Delete preset on a saved preset's page
///   alone. On every page it names B Back and the bumpers Tabs.
/// - With four saved no slot is empty, and there are as many pages.
/// - The key mapping's Presets row names a saved preset the bindings match.
pub(super) fn custom() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_presets_custom", Err(why))];
    }
    let open = |vm: &ViewModel, assets: &mut Fake| {
        let mut stack = Stack::new(crate::screens::open);
        stack.open(pad_presets::NAME, vm);
        stack.step(assets, vm, &keys(&[]));
        stack
    };
    let delete_key = || crate::input::UiInput {
        raw: vec!["Delete".to_string()],
        ..keys(&[])
    };
    let shown = |stack: &Stack, tag: &str, vm: &ViewModel| {
        stack.state_of(tag, vm).is_some_and(|state| !state.hidden)
    };
    let saved = |count: usize, in_use: &str| {
        let mut vm = view(in_use);
        vm.pad_customs = (0..count).map(|at| slot_rows(&vm, at)).collect();
        vm
    };
    // The hint bar's hints, each as its buttons and its words.
    let hinted = |stack: &Stack, vm: &ViewModel, assets: &mut Fake| -> Vec<String> {
        stack
            .hints(assets, vm)
            .iter()
            .map(|hint| {
                format!(
                    "{}: {}",
                    hint.buttons.join("+"),
                    String::from_utf8_lossy(&hint.words)
                )
            })
            .collect()
    };
    // Every page's name, from where the screen opens, once round.
    let names = |vm: &ViewModel, assets: &mut Fake| {
        let mut stack = open(vm, assets);
        let mut names = vec![words(&stack, "LBL_NAME", vm)];
        loop {
            stack.step(assets, vm, &keys(&[Key::NextPage]));
            let name = words(&stack, "LBL_NAME", vm);
            if name == names[0] || names.len() > 20 {
                return names;
            }
            names.push(name);
        }
    };
    // Nothing saved, the player's own bindings: the last empty slot.
    let mut own = view("");
    own.pad_keys = rows(&[("jump", "East"), ("crouch", "South")]);
    let none_saved = names(&own, &mut assets);
    let mut stack = open(&own, &mut assets);
    stack.step(&mut assets, &own, &keys(&[Key::PrevPage]));
    let empty = (
        words(&stack, "LBL_NAME", &own),
        words(&stack, "BTN_APPLY", &own),
        shown(&stack, "LBL_USE", &own),
        shown(&stack, "BTN_DELETE", &own),
    );
    let empty_hints = hinted(&stack, &own, &mut assets);
    let empty_bare = stack
        .state_of("PAD_DIAGRAM", &own)
        .and_then(|state| state.text)
        .is_some_and(|text| {
            let drawn = pad_diagram::read(&text);
            drawn.callouts.is_empty() && drawn.dimmed
        });
    let no_callouts = !shown(&stack, "BTN_PAD_South", &own);
    let mut nothing = set(&stack
        .step(&mut assets, &own, &keys(&[Key::Primary]))
        .intents);
    nothing.extend(set(&stack.step(&mut assets, &own, &delete_key()).intents));
    let no_delete_here = top(&stack) == pad_presets::NAME;
    let ask_save = set(&stack
        .step(&mut assets, &own, &keys(&[Key::Activate]))
        .intents);
    stack.step(&mut assets, &own, &keys(&[]));
    let asking_save = (top(&stack), stack.focused().map(str::to_string));
    stack.press("BTN_OK");
    let save = set(&stack.step(&mut assets, &own, &keys(&[])).intents);
    let after_save = top(&stack);
    // Two saved, the bindings matching the second.
    let two = saved(2, "custom_2");
    let two_saved = names(&two, &mut assets);
    let row = {
        let mut page = Stack::new(crate::screens::open);
        page.open(pad_menu::BINDINGS, &two);
        page.step(&mut assets, &two, &keys(&[]));
        page.state_of("LST_MATCHES", &two)
            .and_then(|state| state.list)
            .and_then(|list| list.rows.first().cloned())
            .map(|row| String::from_utf8_lossy(&row.text).into_owned())
    };
    let mut stack = open(&two, &mut assets);
    let opens_on = (
        words(&stack, "LBL_NAME", &two),
        shown(&stack, "LBL_USE", &two),
        shown(&stack, "BTN_DELETE", &two),
    );
    let saved_hints = hinted(&stack, &two, &mut assets);
    // Back to the first saved one: applied at once, as the bindings are a
    // saved preset's.
    stack.step(&mut assets, &two, &keys(&[Key::PrevPage]));
    let apply = set(&stack
        .step(&mut assets, &two, &keys(&[Key::Activate]))
        .intents);
    let after_apply = top(&stack);
    // Delete by the pad's X, refused, then by the Delete key, agreed to.
    let mut stack = open(&two, &mut assets);
    let ask_delete = set(&stack
        .step(&mut assets, &two, &keys(&[Key::Primary]))
        .intents);
    stack.step(&mut assets, &two, &keys(&[]));
    let asking_delete = (top(&stack), stack.focused().map(str::to_string));
    let refused = set(&stack
        .step(&mut assets, &two, &keys(&[Key::Activate]))
        .intents);
    stack.step(&mut assets, &two, &keys(&[]));
    let after_no = (top(&stack), stack.focused().map(str::to_string));
    stack.step(&mut assets, &two, &delete_key());
    stack.step(&mut assets, &two, &keys(&[]));
    let asking_again = top(&stack);
    stack.press("BTN_OK");
    let delete = set(&stack.step(&mut assets, &two, &keys(&[])).intents);
    let after_delete = top(&stack);
    // The second gone: the screen is still on its slot's page, now empty.
    let one = saved(1, "");
    stack.step(&mut assets, &one, &keys(&[]));
    let moved_to = words(&stack, "LBL_NAME", &one);
    // A built-in page with presets saved: nothing to delete.
    let mut stack = open(&saved(2, "default"), &mut assets);
    let two_default = saved(2, "default");
    let built_in_delete = shown(&stack, "BTN_DELETE", &two_default);
    let built_in_hints = hinted(&stack, &two_default, &mut assets);
    let mut built_in = set(&stack
        .step(&mut assets, &two_default, &keys(&[Key::Primary]))
        .intents);
    built_in.extend(set(&stack
        .step(&mut assets, &two_default, &delete_key())
        .intents));
    let built_in_top = top(&stack);
    // The player's own bindings over a saved preset: asked about.
    let mut own_two = saved(2, "");
    own_two.pad_keys = own.pad_keys.clone();
    let mut stack = open(&own_two, &mut assets);
    for _ in 0..PAD_PRESETS.len() {
        stack.step(&mut assets, &own_two, &keys(&[Key::NextPage]));
    }
    let own_on = words(&stack, "LBL_NAME", &own_two);
    let own_ask = set(&stack
        .step(&mut assets, &own_two, &keys(&[Key::Activate]))
        .intents);
    stack.step(&mut assets, &own_two, &keys(&[]));
    stack.step(&mut assets, &own_two, &keys(&[]));
    let own_asking = top(&stack);
    stack.click_row("LB_MESSAGE", 5);
    let own_apply = set(&stack.step(&mut assets, &own_two, &keys(&[])).intents);
    let own_after = top(&stack);
    // Four saved.
    let four = names(&saved(4, "default"), &mut assets);
    let setting = |key: &str, value: &str| vec![(key.to_string(), value.to_string())];
    let apply_focus = Some("BTN_APPLY".to_string());
    let no_focus = Some("BTN_CANCEL".to_string());
    vec![check(
        "pad_presets_custom",
        expect(
            &format!("four empty slots after the built-in presets: {none_saved:?}"),
            none_saved
                == [
                    "Default",
                    "LT Block",
                        "Custom #1 (empty)",
                    "Custom #2 (empty)",
                    "Custom #3 (empty)",
                    "Custom #4 (empty)",
                ],
        )
        .and_then(|()| {
            expect(
                &format!(
                    "an empty slot: {empty:?}, drawn bare and faint {empty_bare}, no callouts' buttons {no_callouts}, X and Delete {nothing:?} {no_delete_here}"
                ),
                empty
                    == (
                        "Custom #4 (empty)".to_string(),
                        "Save current bindings here".to_string(),
                        false,
                        false,
                    )
                    && empty_bare
                    && no_callouts
                    && nothing.is_empty()
                    && no_delete_here,
            )
        })
        .and_then(|()| {
            expect(
                &format!("Save asks {ask_save:?} {asking_save:?}, Yes saves {save:?}, then {after_save:?}"),
                ask_save.is_empty()
                    && asking_save == (pad_presets::CONFIRM, no_focus.clone())
                    && save == setting("pad.preset_save", "custom_4")
                    && after_save == pad_presets::NAME,
            )
        })
        .and_then(|()| {
            expect(
                &format!("two saved: {two_saved:?}, opens on {opens_on:?}, the row {row:?}"),
                two_saved
                    == [
                        "Custom #2",
                        "Custom #3 (empty)",
                        "Custom #4 (empty)",
                        "Default",
                        "LT Block",
                        "Custom #1",
                    ]
                    && opens_on == ("Custom #2".to_string(), true, true)
                    && row.as_deref() == Some("Matches: Custom #2"),
            )
        })
        .and_then(|()| {
            expect(
                &format!("a saved preset applied: {apply:?}, then {after_apply:?}"),
                apply == setting("pad.preset", "custom_1") && after_apply == pad_presets::NAME,
            )
        })
        .and_then(|()| {
            expect(
                &format!(
                    "X asks {ask_delete:?} {asking_delete:?}, No {refused:?} {after_no:?}, the Delete key asks {asking_again:?}, Yes {delete:?} {after_delete:?}, then on {moved_to:?}"
                ),
                ask_delete.is_empty()
                    && asking_delete == (pad_presets::CONFIRM, no_focus)
                    && refused.is_empty()
                    && after_no == (pad_presets::NAME, apply_focus)
                    && asking_again == pad_presets::CONFIRM
                    && delete == setting("pad.preset_delete", "custom_2")
                    && after_delete == pad_presets::NAME
                    && moved_to == "Custom #2 (empty)",
            )
        })
        .and_then(|()| {
            expect(
                &format!(
                    "no Delete on a built-in preset: button {built_in_delete}, X and Delete {built_in:?} {built_in_top:?}"
                ),
                !built_in_delete && built_in.is_empty() && built_in_top == pad_presets::NAME,
            )
        })
        .and_then(|()| {
            expect(
                &format!(
                    "own bindings over {own_on:?}: asks {own_ask:?} {own_asking:?}, Discard {own_apply:?} {own_after:?}"
                ),
                own_on == "Custom #1"
                    && own_ask.is_empty()
                    && own_asking == pad_unsaved::SAVE_AS
                    && own_apply == setting("pad.preset", "custom_1")
                    && own_after == pad_presets::NAME,
            )
        })
        .and_then(|()| {
            expect(
                &format!(
                    "the hints by page: built-in {built_in_hints:?}, saved {saved_hints:?}, empty {empty_hints:?}"
                ),
                built_in_hints == [TYPE_HINT, "East: Back", TABS_HINT]
                    && saved_hints
                        == [TYPE_HINT, "West: Delete preset", "North: Rename", "East: Back", TABS_HINT]
                    && empty_hints == [TYPE_HINT, "South: Save current bindings here", "East: Back", TABS_HINT],
            )
        })
        .and_then(|()| {
            expect(
                &format!("four saved, no empty slot: {four:?}"),
                four.len() == PAD_PRESETS.len() + 4
                    && four.last().map(String::as_str) == Some("Custom #4")
                    && !four.iter().any(|name| name.contains("(empty)")),
            )
        })
        .map(|()| {
            "four slots, always shown; an empty one saves the bindings in use; saved presets apply and delete in place, asked first; no Delete on built-ins".into()
        }),
    )]
}

/// The controller type on the Layout page (`pad.kind`):
/// - The pad's Select steps the setting to the type after the one drawn,
///   in the order Xbox, PlayStation 5, PlayStation 4, Steam Deck, Steam
///   Controller, Nintendo Pro Controller and Xbox again, never to
///   Automatic.
/// - The hint bar's first hint names Select and the type: "(automatic)"
///   after the pad found while the setting is Automatic.
/// - Under a button's panel Select sets no type.
/// - While the keys play, the words stand at the page's foot as a button
///   that steps the type, which never takes the focus; while a pad plays
///   the button is hidden.
pub(super) fn controller_type() -> Vec<Check> {
    use crate::screens::options::{PAD_TYPE, PAD_TYPES};
    const TYPE_BUTTON: &str = "BTN_PADTYPE";
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_controller_type", Err(why))];
    }
    let select = || crate::input::UiInput {
        raw: vec!["Pad:Select".to_string()],
        ..keys(&[])
    };
    let viewed = |chosen: &str, kind: &str, playing: bool| {
        let mut vm = view("default");
        vm.pad_kind = kind.to_string();
        vm.pad_detected = "xbox".to_string();
        vm.pad_playing = playing;
        vm.settings.insert(PAD_TYPE.to_string(), chosen.to_string());
        vm
    };
    let open = |vm: &ViewModel, assets: &mut Fake| {
        let mut stack = Stack::new(crate::screens::open);
        stack.open(pad_presets::NAME, vm);
        stack.step(assets, vm, &keys(&[]));
        stack
    };
    // The type each type steps to, by Select.
    let mut steps = Vec::new();
    for (chosen, kind) in [
        ("auto", "xbox"),
        ("xbox", "xbox"),
        ("ps5", "playstation"),
        ("ps4", "ps4"),
        ("deck", "deck"),
        ("steam", "steam"),
        ("nintendo", "nintendo"),
    ] {
        let vm = viewed(chosen, kind, true);
        let mut stack = open(&vm, &mut assets);
        let sets = set(&stack.step(&mut assets, &vm, &select()).intents);
        steps.push(sets.first().map_or_else(String::new, |(key, value)| {
            if key == PAD_TYPE {
                value.clone()
            } else {
                key.clone()
            }
        }));
    }
    let hint_of = |vm: &ViewModel, assets: &mut Fake| {
        let stack = open(vm, assets);
        stack
            .hints(assets, vm)
            .first()
            .map_or_else(String::new, |hint| {
                format!(
                    "{}: {}",
                    hint.buttons.join("+"),
                    String::from_utf8_lossy(&hint.words)
                )
            })
    };
    let automatic = hint_of(&viewed("auto", "xbox", true), &mut assets);
    let chosen = hint_of(&viewed("ps5", "playstation", true), &mut assets);
    let found = {
        let mut vm = viewed("auto", "nintendo", true);
        vm.pad_detected = "nintendo".to_string();
        hint_of(&vm, &mut assets)
    };
    // Under the right bumper's panel.
    let vm = viewed("auto", "xbox", true);
    let mut stack = open(&vm, &mut assets);
    stack.press("BTN_PAD_RightTrigger");
    stack.step(&mut assets, &vm, &keys(&[]));
    stack.step(&mut assets, &vm, &keys(&[]));
    let under_panel = set(&stack.step(&mut assets, &vm, &select()).intents);
    // The keys' button at the page's foot.
    let keys_vm = viewed("auto", "xbox", false);
    let mut stack = open(&keys_vm, &mut assets);
    // Its words stand on the hint bar's band and name no button; the
    // button that takes the click is shown and draws no words of its own.
    let shown = (stack.state_of(TYPE_BUTTON, &keys_vm))
        .is_some_and(|state| !state.hidden && state.text.as_ref().is_some_and(Vec::is_empty));
    let button = (stack.key_hints(&keys_vm).first())
        .filter(|hint| shown && hint.buttons.is_empty())
        .map(|hint| String::from_utf8_lossy(&hint.words).into_owned());
    let focusable = (stack.focus_links(&keys_vm).iter()).any(|(tag, _)| tag == TYPE_BUTTON);
    stack.press(TYPE_BUTTON);
    let clicked = set(&stack.step(&mut assets, &keys_vm, &keys(&[])).intents);
    let pad_vm = viewed("auto", "xbox", true);
    let stack = open(&pad_vm, &mut assets);
    let hidden_playing = stack
        .state_of(TYPE_BUTTON, &pad_vm)
        .is_none_or(|state| state.hidden);
    // Under a panel the keys' words are gone too.
    let mut stack = open(&keys_vm, &mut assets);
    stack.press("BTN_PAD_RightTrigger");
    stack.step(&mut assets, &keys_vm, &keys(&[]));
    let keys_under_panel = stack.key_hints(&keys_vm).len();
    // Every type's words have shorter ones for a narrow row or hint bar,
    // the shortest no longer than a narrow row holds (800x600).
    let mut shortest = Vec::new();
    for (value, kind, _) in PAD_TYPES {
        for detected in PAD_TYPES.iter().skip(1).map(|(_, kind, _)| *kind) {
            let mut vm = viewed(value, if value == "auto" { detected } else { kind }, true);
            vm.pad_detected = detected.to_string();
            let forms = crate::screens::options::pad_type_shorter(&vm);
            shortest.push(forms.last().map_or(0, Vec::len));
        }
    }
    // Before any pad says what it is, Automatic shows Xbox's, and Select
    // steps on from it.
    let unknown = {
        let mut vm = viewed("auto", "xbox", true);
        vm.pad_detected = String::new();
        crate::screens::options::next_pad_type(&vm)
    };
    vec![check(
        "pad_controller_type",
        expect(
            &format!(
                "shortest words {shortest:?}; from no pad Select sets {unknown}; Select steps {steps:?}; hints {automatic:?} {chosen:?} {found:?}; under a panel {under_panel:?}; the keys' button {button:?} focusable {focusable}, clicked {clicked:?}, hidden while a pad plays {hidden_playing}, the keys' words under a panel {keys_under_panel}"
            ),
            steps == ["playstation", "playstation", "ps4", "deck", "steam", "nintendo", "xbox"]
                .map(|key| {
                    PAD_TYPES
                        .iter()
                        .find(|(_, kind, _)| *kind == key)
                        .map_or(String::new(), |(value, ..)| value.to_string())
                })
                && automatic == "Select: Controller type: Xbox (automatic)"
                && chosen == "Select: Controller type: PlayStation 5"
                && found == "Select: Controller type: Nintendo Pro Controller (automatic)"
                && under_panel.iter().all(|(key, _)| key != PAD_TYPE)
                && button.as_deref() == Some("Controller type: Xbox (automatic)")
                && !focusable
                && clicked == [(PAD_TYPE.to_string(), "ps5".to_string())]
                && hidden_playing
                && keys_under_panel == 0
                && shortest.iter().all(|len| (1..=23).contains(len))
                && unknown == "ps5",
        )
        .map(|()| "Select and the keys' button step the type; hints named, with shorter words; no step under a panel".into()),
    )]
}

/// The Layout tab's editing (`screens::pad_presets`):
/// - Every button has a callout's button.
/// - A callout pressed opens its panel: the drawing lights the button,
///   dims the rest and has the panel's box, and the rows are Tap, Hold,
///   With LB and With LB, hold with what each does. The chord modifier's
///   button has Tap alone, and the Menu button the two rows with LB.
/// - A row opens the picker: None first, then the sections' headings and
///   their actions, with the row's own action marked.
/// - An action the row's own may not share with asks (`bind_more::Ask`),
///   and Swap sets the swap as one edit of the page's preset
///   (`pad.preset_edit`), which waits for Save. Once the game has it the
///   page is "Default (modified)".
/// - None unbinds the row's action. On a saved preset's page the edit
///   names that preset. An empty slot's page has no callouts, and nothing
///   is edited there. A built-in page's edit names the built-in preset
///   whatever slots are saved.
/// - Back closes the picker, then the panel, then asks about the edit not
///   saved (`pad_unsaved::PENDING`). The panel
///   closed leaves the focus on its callout, which the drawing lights,
///   with nothing dimmed.
/// - With four saved, a callout on a built-in page opens its panel as
///   ever, and nothing is set.
pub(super) fn edit() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_presets_edit", Err(why))];
    }
    let open = |vm: &ViewModel, assets: &mut Fake| {
        let mut stack = Stack::new(crate::screens::open);
        stack.open(pad_presets::NAME, vm);
        stack.step(assets, vm, &keys(&[]));
        stack
    };
    let drawn = |stack: &Stack, vm: &ViewModel| {
        stack
            .state_of("PAD_DIAGRAM", vm)
            .and_then(|state| state.text)
            .map(|text| pad_diagram::read(&text))
    };
    let listed = |stack: &Stack, tag: &str, vm: &ViewModel| -> Vec<(String, String, bool)> {
        stack
            .state_of(tag, vm)
            .filter(|state| !state.hidden)
            .and_then(|state| state.list)
            .map_or_else(Vec::new, |list| {
                (list.rows.iter())
                    .map(|row| {
                        (
                            String::from_utf8_lossy(&row.text).into_owned(),
                            String::from_utf8_lossy(row.value.as_deref().unwrap_or(&[]))
                                .into_owned(),
                            row.section,
                        )
                    })
                    .collect()
            })
    };
    let labels = |rows: &[(String, String, bool)]| -> Vec<String> {
        rows.iter().map(|row| row.0.clone()).collect()
    };
    // A click on a row of a list, and the settings it sets.
    let chosen = |stack: &mut Stack, tag: &str, row: usize, vm: &ViewModel, assets: &mut Fake| {
        stack.click_row(tag, row);
        let sets = set(&stack.step(assets, vm, &keys(&[])).intents);
        stack.step(assets, vm, &keys(&[]));
        sets
    };
    let vm = view("default");
    let mut stack = open(&vm, &mut assets);
    let callouts = pad_diagram::SPOTS
        .iter()
        .filter(|spot| {
            stack
                .state_of(&format!("{}{}", pad_presets::CALLOUT, spot.button), &vm)
                .is_some_and(|state| !state.hidden)
        })
        .count();
    // The right bumper's panel.
    stack.press("BTN_PAD_RightTrigger");
    stack.step(&mut assets, &vm, &keys(&[]));
    stack.step(&mut assets, &vm, &keys(&[]));
    let panel = drawn(&stack, &vm).map(|shown| (shown.lit, shown.dimmed, shown.panel.is_some()));
    let slots = listed(&stack, pad_presets::SLOTS, &vm);
    // Its Hold row's picker.
    let opened = chosen(&mut stack, pad_presets::SLOTS, 1, &vm, &mut assets);
    let picks = listed(&stack, pad_presets::PICKS, &vm);
    let marked: Vec<String> = (picks.iter())
        .filter(|row| row.1 == "Current")
        .map(|row| row.0.clone())
        .collect();
    let headings: Vec<String> = (picks.iter())
        .filter(|row| row.2)
        .map(|row| row.0.clone())
        .collect();
    let jump = picks.iter().position(|row| row.0 == "Jump").unwrap_or(0);
    let first = chosen(&mut stack, pad_presets::PICKS, jump, &vm, &mut assets);
    // The question (`bind_more::Ask`) over the panel, and A swaps.
    let asked = (top(&stack), super::menus::ask_says(&stack, &vm));
    let second = set(&stack
        .step(&mut assets, &vm, &keys(&[Key::Activate]))
        .intents);
    stack.step(&mut assets, &vm, &keys(&[]));
    let after_pick = (
        listed(&stack, pad_presets::PICKS, &vm).len(),
        listed(&stack, pad_presets::SLOTS, &vm).len(),
    );
    // The game has the edit, and the page shows it.
    let mut copied = view("default");
    copied.pad_pending = Some(("default".into(), copied.pad_presets[0].1.clone()));
    stack.step(&mut assets, &copied, &keys(&[]));
    let on_copy = (words(&stack, "LBL_NAME", &copied),);
    // Back closes the panel, then the menu.
    stack.step(&mut assets, &copied, &keys(&[Key::Back]));
    stack.step(&mut assets, &copied, &keys(&[]));
    let closed = (
        top(&stack),
        listed(&stack, pad_presets::SLOTS, &copied).len(),
        stack.focused().map(str::to_string),
    );
    let browsing =
        drawn(&stack, &copied).map(|shown| (shown.lit, shown.dimmed, shown.panel.is_some()));
    stack.step(&mut assets, &copied, &keys(&[Key::Back]));
    let left = top(&stack);
    // The picker closed by Back leaves the panel open.
    let mut stack = open(&vm, &mut assets);
    stack.press("BTN_PAD_South");
    stack.step(&mut assets, &vm, &keys(&[]));
    chosen(&mut stack, pad_presets::SLOTS, 0, &vm, &mut assets);
    let picking = listed(&stack, pad_presets::PICKS, &vm).len();
    stack.step(&mut assets, &vm, &keys(&[Key::Back]));
    stack.step(&mut assets, &vm, &keys(&[]));
    let back_one = (
        listed(&stack, pad_presets::PICKS, &vm).len(),
        labels(&listed(&stack, pad_presets::SLOTS, &vm)),
    );
    // None, on Jump's own row.
    chosen(&mut stack, pad_presets::SLOTS, 0, &vm, &mut assets);
    let none = chosen(&mut stack, pad_presets::PICKS, 0, &vm, &mut assets);
    // The chord modifier's button and the Menu button.
    let rows_of = |button: &str, assets: &mut Fake| {
        let mut stack = open(&vm, assets);
        stack.press(&format!("{}{button}", pad_presets::CALLOUT));
        stack.step(assets, &vm, &keys(&[]));
        stack.step(assets, &vm, &keys(&[]));
        listed(&stack, pad_presets::SLOTS, &vm)
    };
    let modifier = rows_of("LeftTrigger", &mut assets);
    let menu = labels(&rows_of("Start", &mut assets));
    // A saved preset's page, and the empty slot's.
    let mut two = view("custom_2");
    two.pad_customs = vec![slot_rows(&two, 0), slot_rows(&two, 1)];
    let mut stack = open(&two, &mut assets);
    stack.press("BTN_PAD_South");
    stack.step(&mut assets, &two, &keys(&[]));
    chosen(&mut stack, pad_presets::SLOTS, 0, &two, &mut assets);
    let in_place = chosen(&mut stack, pad_presets::PICKS, 0, &two, &mut assets);
    let in_place_note = words(&stack, "LBL_USE", &two);
    let own = view("");
    let mut stack = open(&own, &mut assets);
    stack.step(&mut assets, &own, &keys(&[Key::PrevPage]));
    stack.press("BTN_PAD_South");
    stack.step(&mut assets, &own, &keys(&[]));
    chosen(&mut stack, pad_presets::SLOTS, 0, &own, &mut assets);
    let from_own = chosen(&mut stack, pad_presets::PICKS, 0, &own, &mut assets);
    // The first slot saved, the second empty and the third saved.
    let mut gap = view("default");
    gap.pad_customs = vec![gap.pad_presets[1].1.clone(), Vec::new(), slot_rows(&gap, 1)];
    let mut stack = open(&gap, &mut assets);
    stack.press("BTN_PAD_South");
    stack.step(&mut assets, &gap, &keys(&[]));
    chosen(&mut stack, pad_presets::SLOTS, 0, &gap, &mut assets);
    let first_empty = chosen(&mut stack, pad_presets::PICKS, 0, &gap, &mut assets);
    // Four saved.
    let mut full = view("default");
    full.pad_customs = vec![full.pad_presets[1].1.clone(); 4];
    let mut stack = open(&full, &mut assets);
    stack.press("BTN_PAD_South");
    let nothing = set(&stack.step(&mut assets, &full, &keys(&[])).intents);
    stack.step(&mut assets, &full, &keys(&[]));
    let told = (top(&stack), listed(&stack, pad_presets::SLOTS, &full).len());
    let edit = |value: &str| vec![("pad.preset_edit".to_string(), value.to_string())];
    let lit = |button: &str| Some((Some(button.to_string()), true, true));
    vec![check(
        "pad_presets_edit",
        expect(
            &format!("{callouts} callouts' buttons"),
            callouts == pad_diagram::SPOTS.len(),
        )
        .and_then(|()| {
            expect(
                &format!("the panel: drawn {panel:?}, rows {slots:?}; the modifier's {modifier:?}, Menu's {menu:?}"),
                panel == lit("RightTrigger")
                    && labels(&slots) == ["Tap", "Hold", "With LB", "With LB, hold", "In power wheel"]
                    && slots[0].1 == "Kick"
                    && slots[1].1 == "Power wheel"
                    // LB with RB is free, so the Kick comes through the
                    // block there (`pad_presets::through`).
                    && slots[2].1 == "Kick"
                    && labels(&modifier) == ["Tap", "In power wheel"]
                    && menu == ["With LB", "With LB, hold"],
            )
        })
        .and_then(|()| {
            expect(
                &format!("the picker: opening sets {opened:?}, starts {:?}, headings {headings:?}, marked {marked:?}", picks.first()),
                opened.is_empty()
                    && picks.first().map(|row| row.0.as_str()) == Some("None")
                    && headings == ["Movement", "Combat", "Power wheel and action bar", "Interaction", "Camera", "Game"]
                    && marked == ["Power wheel"],
            )
        })
        .and_then(|()| {
            expect(
                &format!("an action another has: first {first:?} asks {asked:?}, again {second:?}, then {after_pick:?}"),
                first.is_empty()
                    && asked.0 == crate::screens::bind_more::ASK
                    && asked.1.starts_with("Power wheel is already on")
                    && second
                        == edit("default\npad.wheel\tSouth\npad.jump\tRightTrigger:Hold")
                    && after_pick == (0, 5),
            )
        })
        .and_then(|()| {
            expect(
                &format!("the copy: {on_copy:?}; Back {closed:?}, drawn {browsing:?}, again {left:?}; from the picker {picking} to {back_one:?}"),
                on_copy == ("Default (modified)".to_string(),)
                    && browsing == Some((Some("RightTrigger".to_string()), false, false))
                    && closed == (pad_presets::NAME, 0, Some("BTN_PAD_RightTrigger".to_string()))
                    && left == pad_unsaved::PENDING
                    && picking > 5
                    && back_one.0 == 0
                    && back_one.1 == ["Tap", "Hold", "With LB", "With LB, hold", "In power wheel"],
            )
        })
        .and_then(|()| {
            expect(
                &format!("None {none:?}; a saved preset in place {in_place:?} {in_place_note:?}; an empty slot {from_own:?}; a built-in page with a slot saved {first_empty:?}"),
                none == edit("default\npad.jump\tnone")
                    && in_place == edit("custom_2\npad.jump\tnone")
                    && in_place_note == "In use"
                    && from_own.is_empty()
                    && first_empty == edit("default\npad.jump\tnone"),
            )
        })
        .and_then(|()| {
            expect(
                &format!("four saved: {told:?}, sets {nothing:?}"),
                told.0 == pad_presets::NAME && told.1 > 0 && nothing.is_empty(),
            )
        })
        .map(|()| {
            "callouts take the focus and light; a panel of the button's rows, a picker in it, clashes asked; edits go to a custom preset; a box when all are in use".into()
        }),
    )]
}

/// The unsaved bindings' question from each tab (`screens::pad_unsaved`):
/// - Back on the Layout, Bindings and Settings tabs asks first while the
///   bindings are unsaved, and closes the menu at once while they are not.
/// - Cancel stays on the tab. Discard puts the bindings back
///   (`pad.preset_restore`) and closes the menu.
/// - Save opens the save box. Cancel there goes back to the question. A
///   The box lists the four slots, an empty one marked so. An empty one
///   chosen saves there and closes the menu too.
/// - With four saved the question says that saving replaces a preset.
pub(super) fn unsaved() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_unsaved", Err(why))];
    }
    let open = |name: &'static str, vm: &ViewModel, assets: &mut Fake| {
        let mut stack = Stack::new(crate::screens::open);
        stack.open(name, vm);
        stack.step(assets, vm, &keys(&[]));
        stack
    };
    let own = ViewModel {
        pad_unsaved: true,
        ..view("")
    };
    let kept = view("default");
    // Back on every tab, and the pad's Menu on the Bindings tab.
    let leaves = [
        (pad_menu::LAYOUT, Key::Back),
        (pad_menu::BINDINGS, Key::Back),
        (pad_menu::SETTINGS, Key::Back),
        (pad_menu::BINDINGS, Key::Accept),
    ];
    let mut asked = Vec::new();
    let mut unasked = Vec::new();
    for (tab, key) in leaves {
        let mut stack = open(tab, &own, &mut assets);
        stack.step(&mut assets, &own, &keys(&[key]));
        stack.step(&mut assets, &own, &keys(&[]));
        asked.push(top(&stack));
        let mut stack = open(tab, &kept, &mut assets);
        stack.step(&mut assets, &kept, &keys(&[key]));
        stack.step(&mut assets, &kept, &keys(&[]));
        unasked.push(top(&stack));
    }
    // Back on the Bindings tab (which has no OK: its Save button saves).
    // The cursor is on the first empty slot, and Activate saves there and
    // leaves.
    let ok = |vm: &ViewModel, assets: &mut Fake| {
        let mut stack = open(pad_menu::BINDINGS, vm, assets);
        stack.step(assets, vm, &keys(&[Key::Back]));
        stack.step(assets, vm, &keys(&[]));
        stack.step(assets, vm, &keys(&[]));
        stack
    };
    let mut stack = ok(&own, &mut assets);
    let ok_asks = top(&stack);
    let listing = listing_of(&stack, &own);
    let cancel = words(&stack, "BTN_CANCEL", &own);
    let saved = set(&stack
        .step(&mut assets, &own, &keys(&[Key::Activate]))
        .intents);
    stack.step(&mut assets, &own, &keys(&[]));
    let after_save = top(&stack);
    // Cancel stays and sets nothing.
    let mut stack = ok(&own, &mut assets);
    stack.press("BTN_CANCEL");
    let cancelled = set(&stack.step(&mut assets, &own, &keys(&[])).intents);
    stack.step(&mut assets, &own, &keys(&[]));
    let after_cancel = top(&stack);
    // The row after the slots leaves and sets nothing.
    let mut stack = ok(&own, &mut assets);
    stack.click_row("LB_MESSAGE", 5);
    let used = set(&stack.step(&mut assets, &own, &keys(&[])).intents);
    stack.step(&mut assets, &own, &keys(&[]));
    let after_use = top(&stack);
    // The first and third slots saved: the cursor is on the second.
    let mut some = own.clone();
    let preset = some.pad_presets[1].1.clone();
    some.pad_customs = vec![preset.clone(), Vec::new(), preset.clone()];
    let mut stack = ok(&some, &mut assets);
    let some_listing = listing_of(&stack, &some);
    let second = set(&stack
        .step(&mut assets, &some, &keys(&[Key::Activate]))
        .intents);
    // A saved slot is asked about. No keeps the box, and Yes saves and
    // leaves.
    let mut stack = ok(&some, &mut assets);
    stack.click_row("LB_MESSAGE", 1);
    let unasked_save = set(&stack.step(&mut assets, &some, &keys(&[])).intents);
    stack.step(&mut assets, &some, &keys(&[]));
    let overwrite = (top(&stack), message(&stack, &some));
    stack.press("BTN_CANCEL");
    stack.step(&mut assets, &some, &keys(&[]));
    stack.step(&mut assets, &some, &keys(&[]));
    let after_no = top(&stack);
    stack.click_row("LB_MESSAGE", 1);
    stack.step(&mut assets, &some, &keys(&[]));
    stack.step(&mut assets, &some, &keys(&[]));
    stack.press("BTN_OK");
    let replaced = set(&stack.step(&mut assets, &some, &keys(&[])).intents);
    stack.step(&mut assets, &some, &keys(&[]));
    let after_yes = top(&stack);
    // Four saved: the cursor is on the row that saves nothing.
    let mut full = own.clone();
    full.pad_customs = vec![preset; 4];
    let mut stack = ok(&full, &mut assets);
    let full_listing = listing_of(&stack, &full);
    let quick = set(&stack
        .step(&mut assets, &full, &keys(&[Key::Activate]))
        .intents);
    stack.step(&mut assets, &full, &keys(&[]));
    let after_quick = top(&stack);
    let save = |name: &str| vec![("pad.preset_save".to_string(), name.to_string())];
    vec![
        check(
            "pad_unsaved",
            expect(
                &format!("leaving with unsaved bindings {asked:?}, without {unasked:?}"),
                asked.iter().all(|top| *top == pad_unsaved::SAVE_AS)
                    && unasked.iter().all(|top| top.is_empty()),
            )
            .map(|()| "Back from every tab and the pad's Menu ask about unsaved bindings only".into()),
        ),
        check(
            "pad_save_box",
            expect(
                &format!("Back opens {ok_asks:?} {listing:?} over {cancel:?}"),
                ok_asks == pad_unsaved::SAVE_AS
                    && listing
                        == [
                            "Save your changes?",
                            "Custom #1 (empty)",
                            "Custom #2 (empty)",
                            "Custom #3 (empty)",
                            "Custom #4 (empty)",
                            "Use without saving as preset",
                            "Discard changes",
                        ]
                    && cancel == "Cancel",
            )
            .and_then(|()| {
                expect(
                    &format!(
                        "a quick press saves {saved:?} and leaves {after_save:?}; Cancel {cancelled:?} {after_cancel:?}; Use without saving {used:?} {after_use:?}"
                    ),
                    saved == save("custom_1")
                        && after_save.is_empty()
                        && cancelled.is_empty()
                        && after_cancel == pad_menu::BINDINGS
                        && used.is_empty()
                        && after_use.is_empty(),
                )
            })
            .and_then(|()| {
                expect(
                    &format!(
                        "with {some_listing:?} a quick press saves {second:?}; a saved slot sets {unasked_save:?} and asks {overwrite:?}, No {after_no:?}, Yes {replaced:?} {after_yes:?}"
                    ),
                    some_listing[1..4] == ["Custom #1", "Custom #2 (empty)", "Custom #3"]
                        && second == save("custom_2")
                        && unasked_save.is_empty()
                        && overwrite == (pad_presets::CONFIRM, "Overwrite Custom #1?".to_string())
                        && after_no == pad_unsaved::SAVE_AS
                        && replaced == save("custom_1")
                        && after_yes.is_empty(),
                )
            })
            .and_then(|()| {
                expect(
                    &format!(
                        "four saved {full_listing:?}: a quick press sets {quick:?} and leaves {after_quick:?}"
                    ),
                    full_listing[1..5] == ["Custom #1", "Custom #2", "Custom #3", "Custom #4"]
                        && quick.is_empty()
                        && after_quick.is_empty(),
                )
            })
            .map(|()| {
                "the save box lists the four slots, starts on the first empty one or on the row that saves nothing, and asks before it replaces a preset".into()
            }),
        ),
    ]
}

/// Presets that hold the same bindings (`ViewModel::pad_matched`):
/// - With the default bindings saved as Custom #1, the Default preset's
///   page and Custom #1's page both say In use, and Apply on either sets
///   nothing. A page whose preset the bindings do not match does not say
///   it.
pub(super) fn twins() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_presets_twins", Err(why))];
    }
    let mut vm = view("default");
    vm.pad_matched = vec!["default".to_string(), "custom_1".to_string()];
    vm.pad_customs = vec![vm.pad_presets[0].1.clone(), vm.pad_presets[1].1.clone()];
    let mut stack = Stack::new(crate::screens::open);
    stack.open(pad_presets::NAME, &vm);
    stack.step(&mut assets, &vm, &keys(&[]));
    let mut marked = Vec::new();
    let mut applied = Vec::new();
    for at in 0..PAD_PRESETS.len() + 2 {
        if at > 0 {
            stack.step(&mut assets, &vm, &keys(&[Key::NextPage]));
        }
        stack.step(&mut assets, &vm, &keys(&[]));
        let in_use = stack
            .state_of("LBL_USE", &vm)
            .is_some_and(|state| !state.hidden);
        marked.push((words(&stack, "LBL_NAME", &vm), in_use));
        stack.press("BTN_APPLY");
        applied.push(set(&stack.step(&mut assets, &vm, &keys(&[])).intents).len());
    }
    let marked: Vec<(&str, bool)> = marked
        .iter()
        .map(|(name, in_use)| (name.as_str(), *in_use))
        .collect();
    vec![check(
        "pad_presets_twins",
        expect(
            &format!("the pages marked In use {marked:?}, and what Apply set on each {applied:?}"),
            marked
                == [
                    ("Default", true),
                    ("LT Block", false),
                    ("Custom #1", true),
                    ("Custom #2", false),
                ]
                && applied == [0, 1, 0, 1],
        )
        .map(|()| "every preset that holds the bindings in use says In use".into()),
    )]
}

/// Back on the controller menu's Bindings tab after the bindings were
/// saved:
/// - The bindings changed in the list and then saved into a custom
///   preset's slot are saved. Back closes the menu and keeps them, and
///   does not ask whether to leave without saving.
/// - Bindings changed to match a built-in preset are kept too: Back asks
///   what the Layout tab's Back asks (`pad_unsaved`), and bindings that
///   match a preset leave nothing to ask about.
pub(super) fn saved_then_back() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_bindings_saved_back", Err(why))];
    }
    let before = view("default");
    let open = |assets: &mut Fake| {
        let mut stack = Stack::new(crate::screens::open);
        stack.open(pad_menu::BINDINGS, &before);
        stack.step(assets, &before, &keys(&[]));
        stack
    };
    // Jump unbound in the list, and the bindings saved as Custom #1.
    let mut saved = view("custom_1");
    saved.pad_keys = rows(&[("jump", "")]);
    saved.pad_customs = vec![saved.pad_keys.clone()];
    saved.pad_matched = vec!["custom_1".to_string()];
    let mut stack = open(&mut assets);
    stack.step(&mut assets, &saved, &keys(&[]));
    let put_back = set(&stack.step(&mut assets, &saved, &keys(&[Key::Back])).intents);
    stack.step(&mut assets, &saved, &keys(&[]));
    let after_saved = top(&stack);
    // The bindings changed to another built-in preset's.
    let mut other = view("lt_block");
    other.pad_keys = other.pad_presets[1].1.clone();
    let mut stack = open(&mut assets);
    stack.step(&mut assets, &other, &keys(&[]));
    stack.step(&mut assets, &other, &keys(&[Key::Back]));
    stack.step(&mut assets, &other, &keys(&[]));
    let after_other = top(&stack);
    vec![check(
        "pad_bindings_saved_back",
        expect(
            &format!(
                "Back after a change that matches a saved preset leaves {after_saved:?} on top and sets {put_back:?}; after a change to another preset {after_other:?}"
            ),
            after_saved.is_empty() && put_back.is_empty() && after_other.is_empty(),
        )
        .map(|()| {
            "Back with the list's bindings matching a preset keeps them, as the Layout tab's Back does"
                .into()
        }),
    )]
}

/// The edit panel and the pad's X on the Bindings tab:
/// - A click on the panel's own heading leaves the panel open. A click
///   outside the panel closes it.
/// - The picker's question about a binding another action has is as tall
///   as its lines, and the panel's box reaches under it.
/// - The pad's A on a row of the Bindings tab opens its box once.
/// - A description of several lines is as tall as its lines, and the
///   drawing starts under it.
pub(super) fn panel() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_presets_panel_click", Err(why))];
    }
    let vm = view("default");
    let mut stack = Stack::new(crate::screens::open);
    stack.open(pad_presets::NAME, &vm);
    stack.step(&mut assets, &vm, &keys(&[]));
    stack.press("BTN_PAD_RightTrigger");
    stack.step(&mut assets, &vm, &keys(&[]));
    stack.step(&mut assets, &vm, &keys(&[]));
    let open = |stack: &Stack| {
        stack
            .state_of(pad_presets::SLOTS, &vm)
            .is_some_and(|state| !state.hidden)
    };
    let click = |stack: &mut Stack, assets: &mut Fake, tag: &str| {
        let Some(at) = stack.middle_of(tag, (800.0, 600.0)) else {
            return;
        };
        let click = crate::input::UiInput {
            pointer: Some(at),
            moved: true,
            click: true,
            ..keys(&[])
        };
        stack.step(assets, &vm, &click);
        stack.step(assets, &vm, &keys(&[]));
    };
    let before = open(&stack);
    click(&mut stack, &mut assets, "LST_EDIT_HEAD");
    let on_heading = open(&stack);
    click(&mut stack, &mut assets, "LBL_NAME");
    let outside = open(&stack);
    // The picker's question, with a mod's long name for the power wheel.
    let mut vm = view("default");
    for row in &mut vm.pad_keys {
        if row.action == "wheel" {
            row.label = "Open the wheel of every power and every feat a mod adds ".repeat(6);
        }
    }
    vm.pad_presets[0].1.clone_from(&vm.pad_keys);
    stack.step(&mut assets, &vm, &keys(&[]));
    stack.press("BTN_PAD_RightTrigger");
    stack.step(&mut assets, &vm, &keys(&[]));
    stack.step(&mut assets, &vm, &keys(&[]));
    stack.click_row(pad_presets::SLOTS, 1);
    stack.step(&mut assets, &vm, &keys(&[]));
    stack.step(&mut assets, &vm, &keys(&[]));
    let jump = stack
        .state_of(pad_presets::PICKS, &vm)
        .and_then(|state| state.list)
        .and_then(|list| list.rows.iter().position(|row| row.text == b"Jump"))
        .unwrap_or(0);
    stack.click_row(pad_presets::PICKS, jump);
    stack.step(&mut assets, &vm, &keys(&[]));
    stack.step(&mut assets, &vm, &keys(&[]));
    stack.step(&mut assets, &vm, &keys(&[]));
    // The question (`bind_more::Ask`) opens over the panel, its box as
    // tall as its lines.
    let lines = stack
        .state_of("LB_MESSAGE", &vm)
        .and_then(|state| state.list)
        .map_or(0, |list| list.rows.len() as i32);
    let note = stack.extent_of("LB_MESSAGE");
    let frame = Some(top(&stack));
    let fits =
        frame == Some(crate::screens::bind_more::ASK) && note.is_some_and(|note| note.height > 44);
    // The Bindings tab, and the pad's A on its first binding's row (X
    // switches the "With guns" view there).
    let mut saved = view("default");
    saved.pad_customs = vec![saved.pad_presets[1].1.clone()];
    let mut list = Stack::new(crate::screens::open);
    list.open(pad_menu::BINDINGS, &saved);
    list.step(&mut assets, &saved, &keys(&[]));
    list.step(&mut assets, &saved, &keys(&[]));
    list.step(&mut assets, &saved, &keys(&[Key::Activate]));
    list.step(&mut assets, &saved, &keys(&[]));
    let asking = top(&list);
    list.step(&mut assets, &saved, &keys(&[Key::Back]));
    list.step(&mut assets, &saved, &keys(&[]));
    let under = top(&list);
    // The description with a long name for the right bumper, as a small
    // window's larger words are long.
    let mut long = view("default");
    for (button, name) in &mut long.pad_names {
        if button == "RightTrigger" {
            *name = "the right bumper of the controller in your hands ".repeat(20);
        }
    }
    let short = stack.extent_of("LBL_DESC").map_or(0, |label| label.height);
    // The description's own font is measured as the list's is.
    if let Ok(layout) = file_layout()
        && let Some(words) = layout
            .find("LBL_DESC")
            .and_then(|label| label.text.as_ref())
    {
        assets.fonts.insert(words.font.to_string().leak());
    }
    let mut wordy = Stack::new(crate::screens::open);
    wordy.open(pad_presets::NAME, &long);
    wordy.step(&mut assets, &long, &keys(&[]));
    wordy.step(&mut assets, &long, &keys(&[]));
    let described = wordy.extent_of("LBL_DESC");
    let drawing = wordy.extent_of("PAD_DIAGRAM");
    let lower = described.zip(drawing).is_some_and(|(words, drawing)| {
        words.height > short && drawing.top >= words.top + words.height
    });
    vec![
        check(
            "pad_presets_description_fits",
            expect(
                &format!(
                    "a long description is in {described:?} over the drawing in {drawing:?}; a short one is {short} tall"
                ),
                lower,
            )
            .map(|()| "the description grows to its lines and the drawing starts under it".into()),
        ),
        check(
            "pad_presets_panel_click",
            expect(
                &format!(
                    "the panel is open {before}, after a click on its heading {on_heading}, after a click outside {outside}"
                ),
                before && on_heading && !outside,
            )
            .map(|()| "a click inside the panel keeps it open; one outside closes it".into()),
        ),
        check(
            "pad_presets_note_fits",
            expect(
                &format!("the question has {lines} lines in {note:?}, inside {frame:?}"),
                lines >= 2 && fits,
            )
            .map(|()| "the picker's question is as tall as its lines".into()),
        ),
        check(
            "pad_bindings_x_once",
            expect(
                &format!("A on a binding's row puts {asking} on top, and {under} is under it"),
                asking == "key_entry" && under == pad_menu::BINDINGS,
            )
            .map(|()| "the pad's A on a row that opens a box opens it once".into()),
        ),
    ]
}

/// A pad's button another action has, pressed for an action: the question
/// (`bind_more::Ask`) is as wide as its longest line, so the line that
/// names the other action is not cut off, and as tall as its lines.
pub(super) fn entry() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_entry_fits", Err(why))];
    }
    let opened = |assets: &mut Fake, label: &str| {
        let mut vm = view("default");
        for row in &mut vm.pad_keys {
            if row.action == "crouch" {
                row.label = label.to_string();
            }
        }
        let mut stack = Stack::new(crate::screens::open);
        stack.open(pad_menu::BINDINGS, &vm);
        stack.step(assets, &vm, &keys(&[]));
        let jump = stack
            .state_of("LST_EventList", &vm)
            .and_then(|state| state.list)
            .and_then(|list| list.rows.iter().position(|row| row.text == b"Jump"))
            .unwrap_or(0);
        stack.click_row("LST_EventList", jump);
        stack.step(assets, &vm, &keys(&[]));
        stack.step(assets, &vm, &keys(&[]));
        // Crouch's button pressed for Jump: the entry names Crouch.
        for raw in ["Pad:East", "Released:Pad:East"] {
            let pressed = crate::input::UiInput {
                raw: vec![raw.to_string()],
                ..keys(&[])
            };
            stack.step(assets, &vm, &pressed);
        }
        for _ in 0..3 {
            stack.step(assets, &vm, &keys(&[]));
        }
        let wide = stack.extent_of("LB_MESSAGE").map_or(0, |list| list.width);
        let tall = stack.extent_of("LB_MESSAGE").map_or(0, |list| list.height);
        let hints = stack.hints(assets, &vm).len();
        let said = message(&stack, &vm).len();
        (top(&stack), wide, hints, said, tall)
    };
    let short = opened(&mut assets, "Crouch");
    let long = opened(
        &mut assets,
        &"Crouch under every beam a mod's new area has ".repeat(12),
    );
    // A name so long that its lines wrap past the box's own height.
    let huge = opened(
        &mut assets,
        &"Crouch under every beam a mod's new area has ".repeat(90),
    );
    vec![check(
        "pad_entry_fits",
        expect(
            &format!("a short name's entry {short:?}, a long name's {long:?}, {huge:?}"),
            short.0 == crate::screens::bind_more::ASK
                && long.0 == crate::screens::bind_more::ASK
                && long.1 > short.1
                && huge.4 > short.4,
        )
        .map(|()| "the question is as wide and as tall as its lines".into()),
    )]
}

/// Mods' actions on the drawing, and the pad's kind:
/// - A mod's action bound to a button the drawing shows is named on that
///   button's callout and in its panel, on every page.
/// - An action picked for a binding a mod's action has asks
///   (`bind_more::Ask`), and Swap swaps the two, the mod's action by its
///   own setting.
/// - The drawing is told the kind of pad, whose marks its face buttons
///   have.
/// - The button says Apply, and the hint says Apply preset.
pub(super) fn mods() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_presets_mods", Err(why))];
    }
    const DASH: &str = "modpad.probe_mod.dash";
    let mut vm = view("default");
    vm.pad_kind = "playstation".into();
    vm.pad_keys.push(row("", "Probe mod", ""));
    vm.pad_keys.push(row(DASH, "Dash", "North"));
    let mut stack = Stack::new(crate::screens::open);
    stack.open(pad_presets::NAME, &vm);
    stack.step(&mut assets, &vm, &keys(&[]));
    let drawn = |stack: &Stack| {
        stack
            .state_of("PAD_DIAGRAM", &vm)
            .and_then(|state| state.text)
            .map(|text| pad_diagram::read(&text))
    };
    let north = |stack: &Stack| {
        drawn(stack)
            .and_then(|shown| {
                (shown.callouts.into_iter()).find(|callout| callout.button == "North")
            })
            .map_or_else(String::new, |callout| said(&callout).0)
    };
    let kind = drawn(&stack).map_or_else(String::new, |shown| shown.kind);
    let button = words(&stack, "BTN_APPLY", &vm);
    let hint = stack
        .hints(&mut assets, &vm)
        .iter()
        .find(|hint| hint.buttons == ["South"])
        .map_or_else(String::new, |hint| {
            String::from_utf8_lossy(&hint.words).into_owned()
        });
    let on_default = north(&stack);
    // The next page, LT Block, has the mod's action too.
    stack.step(&mut assets, &vm, &keys(&[Key::NextPage]));
    stack.step(&mut assets, &vm, &keys(&[]));
    let on_next = north(&stack);
    stack.step(&mut assets, &vm, &keys(&[Key::PrevPage]));
    stack.step(&mut assets, &vm, &keys(&[]));
    // Jump picked for the button the mod's action has.
    let listed = |stack: &Stack, tag: &str| -> Vec<(String, String)> {
        stack
            .state_of(tag, &vm)
            .filter(|state| !state.hidden)
            .and_then(|state| state.list)
            .map_or_else(Vec::new, |list| {
                (list.rows.iter())
                    .map(|row| {
                        (
                            String::from_utf8_lossy(&row.text).into_owned(),
                            String::from_utf8_lossy(row.value.as_deref().unwrap_or(&[]))
                                .into_owned(),
                        )
                    })
                    .collect()
            })
    };
    stack.press("BTN_PAD_North");
    stack.step(&mut assets, &vm, &keys(&[]));
    stack.step(&mut assets, &vm, &keys(&[]));
    let mut chosen = |stack: &mut Stack, tag: &str, row: usize| {
        stack.click_row(tag, row);
        let sets = set(&stack.step(&mut assets, &vm, &keys(&[])).intents);
        stack.step(&mut assets, &vm, &keys(&[]));
        sets
    };
    let slot = listed(&stack, pad_presets::SLOTS)
        .first()
        .map_or_else(String::new, |row| row.1.clone());
    chosen(&mut stack, pad_presets::SLOTS, 0);
    let picks = listed(&stack, pad_presets::PICKS);
    let jump = picks.iter().position(|row| row.0 == "Jump").unwrap_or(0);
    let first = chosen(&mut stack, pad_presets::PICKS, jump);
    // The question (`bind_more::Ask`), and A swaps.
    let asked = format!("{} {}", top(&stack), super::menus::ask_says(&stack, &vm));
    let second = set(&stack
        .step(&mut assets, &vm, &keys(&[Key::Activate]))
        .intents);
    let swapped = second.iter().any(|(key, value)| {
        key == crate::screens::key_mapping::PAD_PRESET_EDIT
            && value.lines().any(|line| line == format!("{DASH}\tSouth"))
            && value.lines().any(|line| line == "pad.jump\tNorth")
    });
    vec![check(
        "pad_presets_mods",
        expect(
            &format!(
                "kind {kind:?}; the button {button:?}, the hint {hint}; North on Default {on_default:?}, on the next page {on_next:?}, in the panel {slot:?}; first pick set {first:?} and asked {asked:?}; second set {second:?}"
            ),
            kind == "playstation"
                && button == "Preset active"
                && !hint.contains("Apply")
                && on_default.contains("Dash")
                && on_next.contains("Dash")
                && slot.contains("Dash")
                && first.is_empty()
                && asked.contains("Dash")
                && swapped,
        )
        .map(|()| "a mod's action is on its button's callout and swaps as any other".into()),
    )]
}

/// The Layout tab while the bindings in use match no preset, as after a
/// change on the Bindings list. The page of the preset they come from
/// (`ViewModel::pad_base`) is the modified page:
/// - The tab opens on it. Its name ends with "(modified)", it says In use,
///   and its buttons are Save to a custom preset and Revert. It draws the
///   bindings in use, with only what differs from its own preset in the
///   accent colour. The Bindings list's first line names it the same way.
/// - Save opens the save box with the slots alone, and after the save the
///   page is the saved preset's. Revert asks, and Yes applies the page's
///   own preset. The pad's Y presses Revert, and its X does nothing.
/// - A step to another page asks nothing, and the modified page is still
///   there on the way back. Apply on another page opens the save box with
///   "Discard and apply".
/// - An edit on the modified page, of a built-in preset or a saved one,
///   changes the bindings in use, as the Bindings list does. An edit on
///   another page opens the save box first.
pub(super) fn modified() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_modified_page", Err(why))];
    }
    let mut vm = view("");
    vm.pad_base = "lt_block".into();
    vm.pad_unsaved = true;
    vm.pad_keys = rows(&[("block", "LeftTrigger2"), ("report", "North:Hold")]);
    let open = |vm: &ViewModel, assets: &mut Fake| {
        let mut stack = Stack::new(crate::screens::open);
        stack.open(pad_presets::NAME, vm);
        stack.step(assets, vm, &keys(&[]));
        stack
    };
    let callout = |stack: &Stack, vm: &ViewModel, button: &str| {
        stack
            .state_of("PAD_DIAGRAM", vm)
            .and_then(|state| state.text)
            .map(|text| pad_diagram::read(&text))
            .and_then(|shown| (shown.callouts.into_iter()).find(|callout| callout.button == button))
            .map_or_else(String::new, |callout| said(&callout).0)
    };
    let page = |stack: &Stack, vm: &ViewModel| {
        ["LBL_NAME", "LBL_USE", "BTN_APPLY", "BTN_DELETE"].map(|tag| words(stack, tag, vm))
    };
    let mut stack = open(&vm, &mut assets);
    let shown = page(&stack, &vm);
    let north = callout(&stack, &vm, "North");
    let stick = callout(&stack, &vm, "LeftTrigger2");
    // The stored preset's own page marks what differs from Default.
    let stored = ViewModel {
        pad_base: "lt_block".into(),
        pad_keys: vm.pad_presets[1].1.clone(),
        ..view("lt_block")
    };
    let stored_stick = callout(&open(&stored, &mut assets), &stored, "LeftTrigger2");
    let matches = {
        let mut list = Stack::new(crate::screens::open);
        list.open(pad_menu::BINDINGS, &vm);
        list.step(&mut assets, &vm, &keys(&[]));
        list.state_of("LST_MATCHES", &vm)
            .and_then(|state| state.list)
            .and_then(|list| list.rows.first().cloned())
            .map_or_else(String::new, |row| {
                String::from_utf8_lossy(&row.text).into_owned()
            })
    };
    // The pad's X does nothing here.
    let primary = set(&stack.step(&mut assets, &vm, &keys(&[Key::Primary])).intents);
    stack.step(&mut assets, &vm, &keys(&[]));
    let after_primary = top(&stack);
    // Save, into the first empty slot. The game then says the bindings
    // match Custom #1.
    stack.press("BTN_APPLY");
    let pressed = set(&stack.step(&mut assets, &vm, &keys(&[])).intents);
    stack.step(&mut assets, &vm, &keys(&[]));
    let save_box = (top(&stack), listing_of(&stack, &vm).len());
    let saved = set(&stack
        .step(&mut assets, &vm, &keys(&[Key::Activate]))
        .intents);
    stack.step(&mut assets, &vm, &keys(&[]));
    let after_save = top(&stack);
    let mut kept = view("custom_1");
    kept.pad_base = "custom_1".into();
    kept.pad_keys = vm.pad_keys.clone();
    kept.pad_customs = vec![vm.pad_keys.clone()];
    stack.step(&mut assets, &kept, &keys(&[]));
    stack.step(&mut assets, &kept, &keys(&[]));
    let saved_page = page(&stack, &kept);
    // Restore, by its button and by the pad's Y held; a tap of Y does
    // nothing here.
    let mut stack = open(&vm, &mut assets);
    stack.step(&mut assets, &vm, &keys(&[Key::Second]));
    stack.step(&mut assets, &vm, &keys(&[]));
    let tapped = top(&stack);
    let mut stack = open(&vm, &mut assets);
    super::pad_sections::hold_y(&mut stack, &vm, &mut assets, 2.1);
    let second = top(&stack);
    let mut stack = open(&vm, &mut assets);
    stack.press("BTN_DELETE");
    stack.step(&mut assets, &vm, &keys(&[]));
    stack.step(&mut assets, &vm, &keys(&[]));
    let revert = (top(&stack), message(&stack, &vm));
    stack.press("BTN_OK");
    let reverted = set(&stack.step(&mut assets, &vm, &keys(&[])).intents);
    stack.step(&mut assets, &stored, &keys(&[]));
    stack.step(&mut assets, &stored, &keys(&[]));
    let reverted_page = (top(&stack), page(&stack, &stored));
    // A step back to Default, Apply there, and a step on again.
    let mut stack = open(&vm, &mut assets);
    let stepped = set(&stack
        .step(&mut assets, &vm, &keys(&[Key::PrevPage]))
        .intents);
    stack.step(&mut assets, &vm, &keys(&[]));
    let next = (top(&stack), page(&stack, &vm));
    stack.press("BTN_APPLY");
    stack.step(&mut assets, &vm, &keys(&[]));
    stack.step(&mut assets, &vm, &keys(&[]));
    let apply_asks = (top(&stack), listing_of(&stack, &vm));
    stack.click_row("LB_MESSAGE", 5);
    let discarded = set(&stack.step(&mut assets, &vm, &keys(&[])).intents);
    stack.step(&mut assets, &vm, &keys(&[]));
    let after_discard = top(&stack);
    stack.press("BTN_APPLY");
    stack.step(&mut assets, &vm, &keys(&[]));
    stack.step(&mut assets, &vm, &keys(&[]));
    let save_apply = set(&stack
        .step(&mut assets, &vm, &keys(&[Key::Activate]))
        .intents);
    stack.step(&mut assets, &vm, &keys(&[]));
    stack.step(&mut assets, &vm, &keys(&[Key::NextPage]));
    stack.step(&mut assets, &vm, &keys(&[]));
    let back_on = (top(&stack), words(&stack, "LBL_NAME", &vm));
    // Quick save picked for a hold of the bottom face button.
    let edit = |vm: &ViewModel, steps: usize, assets: &mut Fake| {
        let mut stack = open(vm, assets);
        for _ in 0..steps {
            stack.step(assets, vm, &keys(&[Key::PrevPage]));
            stack.step(assets, vm, &keys(&[]));
        }
        stack.press("BTN_PAD_South");
        stack.step(assets, vm, &keys(&[]));
        stack.step(assets, vm, &keys(&[]));
        if top(&stack) != pad_presets::NAME {
            return (top(&stack), listing_of(&stack, vm).len(), Vec::new());
        }
        stack.click_row(pad_presets::SLOTS, 1);
        stack.step(assets, vm, &keys(&[]));
        stack.step(assets, vm, &keys(&[]));
        let quick = stack
            .state_of(pad_presets::PICKS, vm)
            .and_then(|state| state.list)
            .and_then(|list| list.rows.iter().position(|row| row.text == b"Quick save"))
            .unwrap_or(0);
        stack.click_row(pad_presets::PICKS, quick);
        let edit = set(&stack.step(assets, vm, &keys(&[])).intents);
        (top(&stack), 0, edit)
    };
    let built_in = edit(&vm, 0, &mut assets).2;
    let mut custom = vm.clone();
    custom.pad_base = "custom_2".into();
    custom.pad_customs = vec![slot_rows(&vm, 0), slot_rows(&vm, 1)];
    let custom_name = words(&open(&custom, &mut assets), "LBL_NAME", &custom);
    let in_place = edit(&custom, 0, &mut assets).2;
    let elsewhere = edit(&vm, 1, &mut assets);
    // The picker adds the button beside Quick save's own.
    let wanted = || {
        vec![(
            "pad.quick_save".to_string(),
            "LB+Start,South:Hold".to_string(),
        )]
    };
    let setting = |key: &str, value: &str| (key.to_string(), value.to_string());
    vec![
        check(
            "pad_modified_page",
            expect(
                &format!(
                    "the page {shown:?}; the list's first line {matches:?}; the top face button {north:?}, the left trigger {stick:?}, on the preset's own page {stored_stick:?}"
                ),
                shown
                    == [
                        "LT Block (modified)",
                        "In use",
                        "Save to a custom preset",
                        "Restore LT Block",
                    ]
                    && matches == "Matches: LT Block (modified)"
                    && north.contains("*Hold: ")
                    && !stick.is_empty()
                    && !stick.contains('*')
                    && stored_stick.contains('+'),
            )
            .map(|()| "the modified page draws the bindings in use and marks what differs from its preset".into()),
        ),
        check(
            "pad_modified_save",
            expect(
                &format!(
                    "X sets {primary:?} on {after_primary:?}; Save sets {pressed:?} and opens {save_box:?}; a slot saves {saved:?}, then {after_save:?} {saved_page:?}"
                ),
                primary.is_empty()
                    && after_primary == pad_presets::NAME
                    && pressed.is_empty()
                    && save_box == (pad_unsaved::SAVE_AS, 5)
                    && saved == [setting("pad.preset_save", "custom_1")]
                    && after_save == pad_presets::NAME
                    && saved_page[..3] == ["Custom #1", "In use", "Preset active"],
            )
            .map(|()| "Save opens the slots alone, and the page becomes the saved preset's".into()),
        ),
        check(
            "pad_modified_revert",
            expect(
                &format!(
                    "Y tapped leaves {tapped:?}, held opens {second:?}; Restore asks {revert:?}; Yes sets {reverted:?}, then {reverted_page:?}"
                ),
                tapped == pad_presets::NAME
                    && second == pad_presets::CONFIRM
                    && revert
                        == (
                            pad_presets::CONFIRM,
                            "Restore LT Block? Your current bindings will be lost."
                                .to_string(),
                        )
                    && reverted == [setting("pad.preset", "lt_block")]
                    && reverted_page.0 == pad_presets::NAME
                    && reverted_page.1[..3] == ["LT Block", "In use", "Preset active"],
            )
            .map(|()| "Revert asks, and Yes puts the preset's own bindings back".into()),
        ),
        check(
            "pad_modified_apply",
            expect(
                &format!(
                    "a step sets {stepped:?} and shows {next:?}; Apply there asks {apply_asks:?}; its last row sets {discarded:?}, then {after_discard:?}; a slot sets {save_apply:?}; a step back {back_on:?}"
                ),
                stepped.is_empty()
                    && next.0 == pad_presets::NAME
                    && next.1[0] == "Default"
                    && next.1[2] == "Apply"
                    && apply_asks.0 == pad_unsaved::SAVE_AS
                    && apply_asks.1.len() == 6
                    && apply_asks.1.last().map(String::as_str) == Some("Discard and apply")
                    && discarded == [setting("pad.preset", "default")]
                    && after_discard == pad_presets::NAME
                    && save_apply
                        == [
                            setting("pad.preset_save", "custom_1"),
                            setting("pad.preset", "default"),
                        ]
                    && back_on == (pad_presets::NAME, "LT Block (modified)".to_string()),
            )
            .map(|()| "steps ask nothing, and Apply on another page offers a save or Discard and apply".into()),
        ),
        check(
            "pad_layout_shows_list",
            expect(
                &format!(
                    "an edit on a built-in preset's modified page sets {built_in:?}; on {custom_name:?} {in_place:?}; on another page {elsewhere:?}"
                ),
                built_in == wanted()
                    && custom_name == "Custom #2 (modified)"
                    && in_place == wanted()
                    && elsewhere == (pad_unsaved::SAVE_AS, 5, Vec::new()),
            )
            .map(|()| "an edit on the modified page changes the bindings in use, and one elsewhere asks first".into()),
        ),
    ]
}

/// The picker's headings are the Bindings list's (`key_mapping::sectioned`):
/// - With mods' actions, the picker has the list's headings in the list's
///   order, each mod's name over its own actions, and nothing under Other.
/// - Its actions are in the list's order.
/// - A mod with no action for the pad has no heading in the picker, and
///   neither has the chord modifier's section for a slot that cannot be
///   the modifier.
pub(super) fn picker() -> Vec<Check> {
    use crate::screens::key_mapping::{OTHER_SECTION, headings, listed_actions};
    use pad_presets::{Pick, Slot, picks};
    const LONG: &str = "A mod with a name much longer than the panel is wide, as some have";
    let mut rows = rows(&[]);
    rows.push(row("", "Probe mod", ""));
    rows.push(row("modpad.probe_mod.dash", "Dash", "North"));
    rows.push(row("modpad.probe_mod.roll", "Roll", ""));
    rows.push(row("", LONG, ""));
    rows.push(row("modpad.long_mod.one", "Its one action", ""));
    let listed = headings(&rows);
    let read = |rows: &[KeyRow], slot: Slot| {
        let picks = picks(rows, slot);
        let headings: Vec<String> = (picks.iter())
            .filter_map(|pick| match pick {
                Pick::Heading(words) => Some(words.clone()),
                _ => None,
            })
            .collect();
        let actions: Vec<String> = (picks.iter())
            .filter_map(|pick| match pick {
                Pick::Action(at) => Some(rows[*at].action.clone()),
                _ => None,
            })
            .collect();
        (headings, actions)
    };
    let tap = Slot {
        chorded: false,
        held: false,
        wheel: false,
    };
    let (picked, actions) = read(&rows, tap);
    // A slot that cannot be the chord modifier.
    let (held, _) = read(
        &rows,
        Slot {
            chorded: false,
            held: true,
            wheel: false,
        },
    );
    let without_modifier: Vec<String> = (listed.iter())
        .filter(|heading| *heading != "Chords")
        .cloned()
        .collect();
    // A mod's name with no action after it.
    let mut bare = rows.clone();
    bare.push(row("", "A mod with no pad action", ""));
    let (bare_picked, _) = read(&bare, tap);
    vec![check(
        "pad_picker_headings",
        expect(
            &format!("the picker's headings {picked:?}, the list's {listed:?}"),
            picked == listed
                && picked.ends_with(&["Probe mod".to_string(), LONG.to_string()])
                && !picked.iter().any(|heading| heading == OTHER_SECTION),
        )
        .and_then(|()| {
            expect(
                &format!("the picker's actions {actions:?}"),
                actions == listed_actions(&rows),
            )
        })
        .and_then(|()| {
            expect(
                &format!("for a held slot {held:?}; with a mod that has no action {bare_picked:?}"),
                held == without_modifier && bare_picked == listed,
            )
        })
        .map(|()| {
            "the picker has the Bindings list's headings and order, with no empty heading".into()
        }),
    )]
}

/// The focus on the Settings tabs. The key mapping's description box takes
/// no focus, and Left and Right step along the controller menu's tabs.
pub(super) fn focus() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("keys_description_no_focus", Err(why))];
    }
    assets
        .layouts
        .insert("kjk:mouse_keyboard", super::menus::mouse_keyboard_layout());
    let vm = view("default");
    let mut keymap = Stack::new(crate::screens::open);
    keymap.open("options_keymap", &vm);
    keymap.step(&mut assets, &vm, &keys(&[]));
    keymap.step(&mut assets, &vm, &keys(&[Key::NextTab]));
    keymap.step(&mut assets, &vm, &keys(&[]));
    let links = keymap.focus_links(&vm);
    let to_box: Vec<&str> = links
        .iter()
        .filter(|(from, to)| from == "LB_DESC" || to.iter().flatten().any(|tag| tag == "LB_DESC"))
        .map(|(from, _)| from.as_str())
        .collect();
    let mut settings = Stack::new(crate::screens::open);
    settings.open(pad_menu::SETTINGS, &vm);
    settings.step(&mut assets, &vm, &keys(&[]));
    let links = settings.focus_links(&vm);
    let beside = |tag: &str| {
        links
            .iter()
            .find(|(from, _)| from == tag)
            .map(|(_, to)| (to[2].clone(), to[3].clone()))
    };
    let tabs = ["BTN_Filter_Move", "BTN_Filter_Game", "BTN_Filter_Mini"].map(beside);
    let tab = |tag: &str| Some(tag.to_string());
    vec![
        check(
            "keys_description_no_focus",
            expect(
                &format!("{} links, to the description from {to_box:?}", links.len()),
                !links.is_empty() && to_box.is_empty(),
            )
            .map(|()| "the description box takes no focus".into()),
        ),
        check(
            "pad_tabs_step",
            expect(
                &format!("left and right of each tab {tabs:?}"),
                tabs[0]
                    .as_ref()
                    .is_some_and(|to| to.1 == tab("BTN_Filter_Game"))
                    && tabs[1].as_ref().is_some_and(|to| {
                        to.0 == tab("BTN_Filter_Move") && to.1 == tab("BTN_Filter_Mini")
                    })
                    && tabs[2]
                        .as_ref()
                        .is_some_and(|to| to.0 == tab("BTN_Filter_Game")),
            )
            .map(|()| "Left and Right step along the Settings tab's tabs".into()),
        ),
    ]
}

/// The controller menu and Mouse and Keyboard open on the tab last open:
/// - With nothing remembered, the options' Controller button opens Layout
///   and Mouse and Keyboard opens on Bindings.
/// - A tab pressed (bumpers or a click) sets its setting once. Quiet
///   frames on any tab, and closing the menu, set nothing.
/// - With a tab remembered, the options' buttons open on it. The old
///   routes that name a tab (`options_mouse`, each tab's own screen) still
///   open that tab.
pub(super) fn tabs_remembered() -> Vec<Check> {
    use crate::screens::key_mapping;
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("menu_tabs_remembered", Err(why))];
    }
    assets
        .layouts
        .insert("kjk:mouse_keyboard", super::menus::mouse_keyboard_layout());
    assets.layouts.insert(
        "optgameplay",
        root(
            640,
            480,
            vec![
                button("BTN_DIFFICULTY", [20, 60, 200, 24], b""),
                button("BTN_MOUSE", [20, 300, 200, 24], b""),
                button("BTN_KEYMAP", [20, 340, 200, 24], b""),
                button("BTN_BACK", [20, 400, 200, 24], b""),
            ],
        ),
    );
    let remembering = |pad: Option<&str>, keys_tab: Option<&str>| {
        let mut vm = view("default");
        for (key, value) in [
            (pad_menu::TAB_SETTING, pad),
            (key_mapping::TAB_SETTING, keys_tab),
        ] {
            if let Some(value) = value {
                vm.settings.insert(key.into(), value.into());
            }
        }
        vm
    };
    // The screen each options button opens, and the Mouse and Keyboard tab
    // chosen.
    let opens = |vm: &ViewModel, assets: &mut Fake| {
        let mut opened = Vec::new();
        for button in ["BTN_DIFFICULTY", "BTN_MOUSE"] {
            let mut options = Stack::new(crate::screens::open);
            options.open("options_gameplay", vm);
            options.step(assets, vm, &keys(&[]));
            options.press(button);
            options.step(assets, vm, &keys(&[]));
            options.step(assets, vm, &keys(&[]));
            let on_settings = options
                .state_of(key_mapping::TAB_SETTINGS, vm)
                .is_some_and(|state| state.selected);
            opened.push((top(&options), on_settings));
        }
        opened
    };
    let fresh = opens(&remembering(None, None), &mut assets);
    let remembered = [
        (Some(pad_menu::BINDINGS), Some(key_mapping::MOUSE)),
        (Some(pad_menu::SETTINGS), Some(key_mapping::NAME)),
        (Some(pad_menu::LAYOUT), Some("nonsense")),
        (Some("nonsense"), None),
    ]
    .map(|(pad, keys_tab)| opens(&remembering(pad, keys_tab), &mut assets));
    // What a menu sets: quiet frames on each tab, a tab pressed, and Back.
    let vm = remembering(None, None);
    let quiet = |stack: &mut Stack, assets: &mut Fake| -> Vec<(String, String)> {
        (0..30)
            .flat_map(|_| set(&stack.step(assets, &vm, &keys(&[])).intents))
            .collect()
    };
    let mut pad = Stack::new(crate::screens::open);
    pad.open(pad_menu::LAYOUT, &vm);
    let mut pad_quiet = quiet(&mut pad, &mut assets);
    let mut pad_tabs = Vec::new();
    for key in [Key::NextTab, Key::NextTab, Key::PrevTab] {
        pad_tabs.push(set(&pad.step(&mut assets, &vm, &keys(&[key])).intents));
        pad_quiet.extend(quiet(&mut pad, &mut assets));
    }
    pad.press("BTN_Filter_Move");
    pad_tabs.push(set(&pad.step(&mut assets, &vm, &keys(&[])).intents));
    pad_quiet.extend(quiet(&mut pad, &mut assets));
    let pad_back = set(&pad.step(&mut assets, &vm, &keys(&[Key::Back])).intents);
    let pad_closed = top(&pad);
    let mut keymap = Stack::new(crate::screens::open);
    keymap.open(key_mapping::NAME, &vm);
    let mut keys_quiet = quiet(&mut keymap, &mut assets);
    let mut keys_tabs = Vec::new();
    for key in [Key::NextTab, Key::NextTab] {
        keys_tabs.push(set(&keymap.step(&mut assets, &vm, &keys(&[key])).intents));
        keys_quiet.extend(quiet(&mut keymap, &mut assets));
    }
    let keys_back = set(&keymap.step(&mut assets, &vm, &keys(&[Key::Back])).intents);
    // The old routes.
    let mut mouse = Stack::new(crate::screens::open);
    let vm_keys = remembering(None, Some(key_mapping::NAME));
    mouse.open(key_mapping::MOUSE, &vm_keys);
    mouse.step(&mut assets, &vm_keys, &keys(&[]));
    let mouse_route = mouse
        .state_of(key_mapping::TAB_SETTINGS, &vm_keys)
        .is_some_and(|state| state.selected);
    let tab = |key: &str, value: &str| vec![(key.to_string(), value.to_string())];
    let pad_tab = |screen: &str| tab(pad_menu::TAB_SETTING, screen);
    let keys_tab = |screen: &str| tab(key_mapping::TAB_SETTING, screen);
    let menu = |settings: &[(String, String)]| {
        settings
            .iter()
            .filter(|(key, _)| key.starts_with("menu."))
            .count()
    };
    vec![check(
        "menu_tabs_remembered",
        expect(
            &format!("a fresh file opens {fresh:?}"),
            fresh == [(pad_menu::LAYOUT, false), (key_mapping::NAME, false)],
        )
        .and_then(|()| {
            expect(
                &format!("remembered tabs open {remembered:?}"),
                remembered
                    == [
                        [(pad_menu::BINDINGS, false), (key_mapping::NAME, true)],
                        [(pad_menu::SETTINGS, false), (key_mapping::NAME, false)],
                        [(pad_menu::LAYOUT, false), (key_mapping::NAME, false)],
                        [(pad_menu::LAYOUT, false), (key_mapping::NAME, false)],
                    ],
            )
        })
        .and_then(|()| {
            expect(
                &format!("the controller's tabs set {pad_tabs:?}, Back {pad_back:?} closing it ({pad_closed:?})"),
                pad_tabs
                    == [
                        pad_tab(pad_menu::BINDINGS),
                        pad_tab(pad_menu::SETTINGS),
                        pad_tab(pad_menu::BINDINGS),
                        pad_tab(pad_menu::LAYOUT),
                    ]
                    && pad_back.is_empty()
                    && pad_closed.is_empty(),
            )
        })
        .and_then(|()| {
            expect(
                &format!("Mouse and Keyboard's tabs set {keys_tabs:?}, Back {keys_back:?}"),
                keys_tabs == [keys_tab(key_mapping::MOUSE), keys_tab(key_mapping::NAME)]
                    && keys_back.is_empty(),
            )
        })
        .and_then(|()| {
            expect(
                &format!("quiet frames set nothing: {pad_quiet:?} {keys_quiet:?}"),
                menu(&pad_quiet) == 0 && keys_quiet.is_empty() && pad_quiet.is_empty(),
            )
        })
        .and_then(|()| {
            expect(
                &format!("options_mouse still opens on Settings: {mouse_route}"),
                mouse_route,
            )
        })
        .map(|()| format!("remembered {remembered:?}, tabs set {pad_tabs:?} {keys_tabs:?}")),
    )]
}

/// The save box's rows and the questions with two answers, by the pad and
/// the keys:
/// - Back on any tab with unsaved bindings opens the save box with
///   "Discard changes" after "Use without saving as preset". It sets
///   `pad.preset_restore` and leaves the menu. OK on the Bindings tab has
///   no such row.
/// - The focus goes round the save box in every form of it: Down from the
///   last row to Cancel and from Cancel to the first slot, Up from the
///   first slot to Cancel and from Cancel to the last row.
/// - A question with two answers (Overwrite, the Bindings tab's "exit
///   without saving", Quit) stops at its ends: a second press the same way
///   leaves the focus where the first put it.
/// - The pad's X does nothing on the save box or on its overwrite question.
pub(super) fn save_box_round() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_save_box_round", Err(why))];
    }
    let own = ViewModel {
        pad_unsaved: true,
        ..view("")
    };
    let open = |name: &str, vm: &ViewModel, assets: &mut Fake| {
        let mut stack = Stack::new(crate::screens::open);
        stack.open(name, vm);
        stack.step(assets, vm, &keys(&[]));
        stack
    };
    let at = |stack: &Stack| {
        let focus = stack.focused().unwrap_or("").to_string();
        let row = stack.list_at("LB_MESSAGE").map_or(0, |(_, row)| row);
        if focus == "LB_MESSAGE" {
            format!("row {row}")
        } else {
            focus
        }
    };
    // Back on each tab, then the Discard row.
    let mut discards = Vec::new();
    for tab in [pad_menu::LAYOUT, pad_menu::BINDINGS, pad_menu::SETTINGS] {
        let mut stack = open(tab, &own, &mut assets);
        stack.step(&mut assets, &own, &keys(&[Key::Back]));
        stack.step(&mut assets, &own, &keys(&[]));
        let listing = listing_of(&stack, &own);
        let row = listing
            .iter()
            .position(|words| words == pad_unsaved::DISCARD);
        stack.click_row("LB_MESSAGE", row.unwrap_or(0));
        let sets = set(&stack.step(&mut assets, &own, &keys(&[])).intents);
        stack.step(&mut assets, &own, &keys(&[]));
        discards.push((tab, listing.last().cloned(), sets, top(&stack)));
    }
    // Save on the Bindings tab (once OK) opens the slots with no Discard
    // row.
    let mut stack = open(pad_menu::BINDINGS, &own, &mut assets);
    stack.press("BTN_Accept");
    stack.step(&mut assets, &own, &keys(&[]));
    stack.step(&mut assets, &own, &keys(&[]));
    let ok_listing = listing_of(&stack, &own);
    // Round the box: Down eight times, then Up twice, from where the
    // cursor starts, in each form of the box.
    let mut rounds = Vec::new();
    // The box is as tall as its rows: none scrolls out of sight.
    let mut scrolled = 0;
    for word in ["back", "leave", "apply:lt_block", ""] {
        let mut stack = open(
            &format!("{}:{word}", pad_unsaved::SAVE_AS),
            &own,
            &mut assets,
        );
        stack.step(&mut assets, &own, &keys(&[]));
        let rows = listing_of(&stack, &own).len() - 1;
        let mut went = vec![at(&stack)];
        for key in [Key::Down; 8].into_iter().chain([Key::Up; 3]) {
            stack.step(&mut assets, &own, &keys(&[key]));
            went.push(at(&stack));
            scrolled = scrolled.max(stack.list_at("LB_MESSAGE").map_or(0, |(first, _)| first));
        }
        let mut want = vec!["row 1".to_string()];
        for step in 0..8 {
            let place = (step + 1) % (rows + 1);
            want.push(if place == rows {
                "BTN_CANCEL".into()
            } else {
                format!("row {}", place + 1)
            });
        }
        // Down eight times from row 1 ends on a place; Up from there.
        let end = 8 % (rows + 1);
        for step in 1..=3 {
            let place = (end + 2 * (rows + 1) - step) % (rows + 1);
            want.push(if place == rows {
                "BTN_CANCEL".into()
            } else {
                format!("row {}", place + 1)
            });
        }
        rounds.push((word, went == want, went));
    }
    // Questions with two answers stop at their ends.
    let mut some = own.clone();
    some.pad_customs = vec![some.pad_presets[1].1.clone()];
    let mut overwrite = open(
        &format!("{}:leave", pad_unsaved::SAVE_AS),
        &some,
        &mut assets,
    );
    overwrite.click_row("LB_MESSAGE", 1);
    overwrite.step(&mut assets, &some, &keys(&[]));
    overwrite.step(&mut assets, &some, &keys(&[]));
    let overwrite_top = top(&overwrite);
    let questions = [
        (overwrite_top, overwrite),
        (
            "keys discard",
            open(
                "pad_preset_confirm:keys_discard:key.jump\tSpace",
                &own,
                &mut assets,
            ),
        ),
        ("quit_confirm", open("quit_confirm:menu", &own, &mut assets)),
    ];
    let mut wrapped = Vec::new();
    for (name, mut stack) in questions {
        for key in [Key::Up, Key::Down, Key::Left, Key::Right] {
            stack.step(&mut assets, &some, &keys(&[key]));
            let once = stack.focused().map(str::to_string);
            stack.step(&mut assets, &some, &keys(&[key]));
            let twice = stack.focused().map(str::to_string);
            if once != twice {
                wrapped.push(format!("{name} {key:?}: {once:?} then {twice:?}"));
            }
        }
    }
    // The pad's X does nothing on the box and on its question.
    let mut stack = open(
        &format!("{}:back", pad_unsaved::SAVE_AS),
        &some,
        &mut assets,
    );
    stack.step(&mut assets, &some, &keys(&[]));
    let mut x_box = set(&stack
        .step(&mut assets, &some, &keys(&[Key::Primary]))
        .intents);
    stack.step(&mut assets, &some, &keys(&[]));
    let x_box_top = top(&stack);
    stack.click_row("LB_MESSAGE", 1);
    stack.step(&mut assets, &some, &keys(&[]));
    stack.step(&mut assets, &some, &keys(&[]));
    for key in [Key::Primary, Key::Up, Key::Primary] {
        x_box.extend(set(&stack.step(&mut assets, &some, &keys(&[key])).intents));
    }
    stack.step(&mut assets, &some, &keys(&[]));
    let x_question_top = top(&stack);
    let restore = vec![(pad_unsaved::PAD_RESTORE.to_string(), String::new())];
    vec![
        check(
            "pad_discard_changes",
            expect(
                &format!("Back's box and its Discard row {discards:?}; Save's box {ok_listing:?}"),
                discards.iter().all(|(_, last, sets, closed)| {
                    last.as_deref() == Some(pad_unsaved::DISCARD)
                        && *sets == restore
                        && closed.is_empty()
                }) && ok_listing.iter().any(|words| words == "Custom #1 (empty)")
                    && !ok_listing.iter().any(|words| words == pad_unsaved::DISCARD),
            )
            .map(|()| "Back's save box discards and leaves; Save's has no Discard row".into()),
        ),
        check(
            "pad_save_box_round",
            expect(
                &format!("round the save box {rounds:?}, scrolled to row {scrolled}"),
                scrolled == 0 && rounds.iter().all(|(_, ok, _)| *ok),
            )
            .and_then(|()| {
                expect(
                    &format!("{overwrite_top:?} is the overwrite question; wrapped {wrapped:?}"),
                    overwrite_top == pad_presets::CONFIRM && wrapped.is_empty(),
                )
            })
            .and_then(|()| {
                expect(
                    &format!(
                        "X on the box sets {x_box:?}, leaving {x_box_top:?} then {x_question_top:?}"
                    ),
                    x_box.is_empty()
                        && x_box_top == pad_unsaved::SAVE_AS
                        && x_question_top == pad_presets::CONFIRM,
                )
            })
            .map(|()| {
                "the save box goes round; questions with two answers stop at their ends".into()
            }),
        ),
    ]
}

/// Each built-in preset's description names its bumpers as the pad in
/// use names them, every mark filled, with an Xbox pad and a PlayStation
/// pad, and both name the buttons they put Lock on and Saber style on.
pub(super) fn descriptions() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_presets_descriptions", Err(why))];
    }
    let mut said = Vec::new();
    for (kind, lb, rb, lt, rt) in [
        ("xbox", "LB", "RB", "LT", "RT"),
        ("playstation", "L1", "R1", "L2", "R2"),
    ] {
        let mut vm = view("default");
        vm.pad_kind = kind.into();
        vm.pad_names = [
            ("LeftTrigger", lb),
            ("RightTrigger", rb),
            ("LeftTrigger2", lt),
            ("RightTrigger2", rt),
        ]
        .map(|(button, name)| (button.to_string(), name.to_string()))
        .to_vec();
        let mut stack = Stack::new(crate::screens::open);
        stack.open(pad_menu::LAYOUT, &vm);
        stack.step(&mut assets, &vm, &keys(&[]));
        for _ in 0..PAD_PRESETS.len() {
            said.push((kind, lb, lt, rt, words(&stack, "LBL_DESC", &vm)));
            stack.step(&mut assets, &vm, &keys(&[Key::NextPage]));
            stack.step(&mut assets, &vm, &keys(&[]));
        }
    }
    let filled = said.iter().all(|(_, lb, lt, rt, words)| {
        !words.contains('{')
            && words.contains(lb)
            && words.contains(lt)
            && words.contains(rt)
            && !words.contains("Trigger")
    });
    let default = |(_, lb, lt, _, words): &(&str, &str, &str, &str, String)| {
        words.contains(&format!("Hold {lb} to block"))
            && words.contains(&format!("Press {lt} to throw your saber"))
            && words.contains(&format!("Hold {lb} + "))
            && words.ends_with("to use action bar slots 5-8.")
    };
    let lt_block = |(_, lb, lt, rt, words): &(&str, &str, &str, &str, String)| {
        words.contains(&format!("Hold {lt} to block"))
            && words.contains(&format!("{lb} + {rt} for a kata"))
    };
    let changes = said.iter().filter(|said| default(said)).count() == 2
        && said.iter().filter(|said| lt_block(said)).count() == 2;
    vec![check(
        "pad_presets_descriptions",
        expect(&format!("the descriptions {said:?}"), filled && changes).map(|()| {
            "every description names the pad's own bumpers and triggers and its changes".into()
        }),
    )]
}

/// Every question with two answers in the controller menu and on Mouse and
/// Keyboard starts on No, the answer that changes nothing: by the pad's
/// Back, by the keys' Back and by the Cancel button, and with the pointer
/// resting where Yes stands. A press of A or Enter at once then sets
/// nothing, and no question goes round its ends.
pub(super) fn questions_start_on_no() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_questions_start_on_no", Err(why))];
    }
    let own = ViewModel {
        pad_unsaved: true,
        ..view("")
    };
    let mut some = own.clone();
    some.pad_customs = vec![some.pad_presets[1].1.clone()];
    // The pointer rests where Yes stands, as the confirm box draws it.
    let mut probe = Stack::new(crate::screens::open);
    probe.open("quit_confirm:menu", &own);
    probe.step(&mut assets, &own, &keys(&[]));
    let yes = probe.middle_of("BTN_OK", (800.0, 600.0));
    let resting = |keys_: &[Key]| crate::input::UiInput {
        pointer: yes,
        ..keys(keys_)
    };
    let mut seen = Vec::new();
    let mut look = |name: String, stack: &mut Stack, vm: &ViewModel, assets: &mut Fake| {
        stack.step(assets, vm, &resting(&[]));
        stack.step(assets, vm, &resting(&[]));
        let focus = stack.focused().map(str::to_string);
        let asked = top(stack);
        let sets = set(&stack.step(assets, vm, &resting(&[Key::Activate])).intents);
        seen.push((name, asked, focus, sets));
    };
    // The Bindings tab's Back asks the Layout tab's questions
    // (`pad_unsaved`), which have more than two answers.
    // The presets' own questions and the Mouse and Keyboard one.
    let words = [
        (format!("{}:delete:custom_1", pad_presets::CONFIRM), &some),
        (format!("{}:save:custom_2", pad_presets::CONFIRM), &some),
        (format!("{}:revert:custom_1", pad_presets::CONFIRM), &some),
        (
            format!(
                "{}:{}",
                pad_presets::CONFIRM,
                pad_presets::overwrite_word(1, &pad_unsaved::Then::Leave)
            ),
            &some,
        ),
        ("keymap_discard:key.jump\tSpace".to_string(), &own),
    ];
    for (word, vm) in words {
        let mut stack = Stack::new(crate::screens::open);
        stack.open(&word, vm);
        look(word, &mut stack, vm, &mut assets);
    }
    // The overwrite question as the save box opens it.
    let mut stack = Stack::new(crate::screens::open);
    stack.open(&format!("{}:leave", pad_unsaved::SAVE_AS), &some);
    stack.step(&mut assets, &some, &resting(&[]));
    stack.click_row("LB_MESSAGE", 1);
    look("save box overwrite".into(), &mut stack, &some, &mut assets);
    let wrong: Vec<_> = seen
        .iter()
        .filter(|(_, asked, focus, sets)| {
            asked.is_empty() || focus.as_deref() != Some("BTN_CANCEL") || !sets.is_empty()
        })
        .collect();
    vec![check(
        "pad_questions_start_on_no",
        expect(
            &format!("questions that do not start on No: {wrong:?} (all {seen:?}, Yes at {yes:?})"),
            yes.is_some() && seen.len() == 6 && wrong.is_empty(),
        )
        .map(|()| "every question with two answers starts on No".into()),
    )]
}

/// Renaming a saved custom preset from the Layout tab:
/// - A saved preset's page has Rename, which the pad's Y and F2 press too,
///   and the hint bar names Y so. A built-in preset's page, an empty
///   slot's and the modified page have none, and Y and F2 rename nothing
///   there (Y reverts the modified page).
/// - The box opens holding the preset's name, and letters typed go after
///   it (Steam's keyboard shows for it). OK
///   renames the preset by its slot's number. Back, Cancel and the pad's X
///   set nothing, and X leaves the box open (`rename_keyboard` has the
///   pad's keyboard). OK pressed over and over
///   renames once and presses nothing under the box.
/// - The name shows wherever the preset's does: the page's name, its
///   modified page's name and Revert, the Bindings list's first line, the
///   save box's rows (every form of it) and its overwrite question, and the
///   delete question.
pub(super) fn rename() -> Vec<Check> {
    use crate::screens::key_mapping::{PAD_PRESET_RENAME, matches_row, rename_word};
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_rename", Err(why))];
    }
    let mut vm = view("custom_1");
    vm.pad_customs = vec![vm.pad_presets[1].1.clone(), Vec::new(), slot_rows(&vm, 1)];
    vm.pad_custom_names = vec!["My duels".into(), "Ghost".into(), String::new()];
    vm.pad_matched = vec!["custom_1".into()];
    let layout = |vm: &ViewModel, assets: &mut Fake| {
        let mut stack = Stack::new(crate::screens::open);
        stack.open(pad_menu::LAYOUT, vm);
        stack.step(assets, vm, &keys(&[]));
        stack.step(assets, vm, &keys(&[]));
        stack
    };
    // Each page: its name, whether Rename shows, and what Y and F2 open.
    let mut pages = Vec::new();
    let mut stack = layout(&vm, &mut assets);
    for _ in 0..PAD_PRESETS.len() + 4 {
        let name = words(&stack, "LBL_NAME", &vm);
        let shown = !stack.hidden("BTN_RENAME", &vm);
        let hint = (stack.hints(&mut assets, &vm).iter())
            .find(|hint| hint.buttons == ["North"])
            .map(|hint| String::from_utf8_lossy(&hint.words).into_owned());
        let mut opened: Vec<&str> = Vec::new();
        for input in [
            keys(&[Key::Second]),
            crate::input::UiInput {
                raw: vec!["F2".into()],
                ..keys(&[])
            },
        ] {
            stack.step(&mut assets, &vm, &input);
            stack.step(&mut assets, &vm, &keys(&[]));
            opened.push(top(&stack));
            if top(&stack) == pad_presets::RENAME {
                stack.step(&mut assets, &vm, &keys(&[Key::Back]));
                stack.step(&mut assets, &vm, &keys(&[]));
            }
        }
        pages.push((name, shown, hint, opened));
        stack.step(&mut assets, &vm, &keys(&[Key::NextPage]));
        stack.step(&mut assets, &vm, &keys(&[]));
    }
    // The box on Custom #1: its name, then typing, X, Back, Cancel, OK.
    let open_box = |assets: &mut Fake| {
        let mut stack = layout(&vm, assets);
        while words(&stack, "LBL_NAME", &vm) != "My duels" {
            stack.step(assets, &vm, &keys(&[Key::NextPage]));
            stack.step(assets, &vm, &keys(&[]));
        }
        stack.press("BTN_RENAME");
        stack.step(assets, &vm, &keys(&[]));
        stack.step(assets, &vm, &keys(&[]));
        stack
    };
    let mut stack = open_box(&mut assets);
    let typing = stack.typing();
    let offered = stack
        .edited("EDITBOX")
        .map(|text| String::from_utf8_lossy(&text).into_owned());
    let mut quiet = Vec::new();
    quiet.extend(set(&stack
        .step(&mut assets, &vm, &keys(&[Key::Primary]))
        .intents));
    let after_x = top(&stack);
    quiet.extend(set(&stack
        .step(&mut assets, &vm, &keys(&[Key::Back]))
        .intents));
    stack.step(&mut assets, &vm, &keys(&[]));
    let after_back = top(&stack);
    let mut stack = open_box(&mut assets);
    stack.press("BTN_CANCEL");
    quiet.extend(set(&stack.step(&mut assets, &vm, &keys(&[])).intents));
    stack.step(&mut assets, &vm, &keys(&[]));
    let after_cancel = top(&stack);
    // Typed on the keyboard, with the keys playing (no pad's keyboard, the
    // focus on OK).
    let mut stack = open_box(&mut assets);
    let mut typist = vm.clone();
    typist.pad_playing = false;
    stack.step(&mut assets, &typist, &super::menus::typed(" Duel"));
    let typed = stack
        .edited("EDITBOX")
        .map(|text| String::from_utf8_lossy(&text).into_owned());
    // Enter and A pressed in one frame, and Back with them.
    let renamed = set(&stack
        .step(&mut assets, &typist, &keys(&[Key::Activate; 3]))
        .intents);
    stack.step(&mut assets, &typist, &keys(&[]));
    let after_ok = top(&stack);
    let mut stack = open_box(&mut assets);
    let both = stack.step(
        &mut assets,
        &vm,
        &keys(&[Key::Back, Key::Activate, Key::Back]),
    );
    quiet.extend(set(&both.intents));
    stack.step(&mut assets, &vm, &keys(&[]));
    let after_both = top(&stack);
    // Where the name shows.
    let mut modified = vm.clone();
    modified.pad_preset = String::new();
    modified.pad_matched = Vec::new();
    modified.pad_base = "custom_1".into();
    modified.pad_unsaved = true;
    let stack = layout(&modified, &mut assets);
    let modified_page = (
        words(&stack, "LBL_NAME", &modified),
        words(&stack, "BTN_DELETE", &modified),
        stack.hidden("BTN_RENAME", &modified),
    );
    let matches = matches_row(&modified);
    let mut boxes = Vec::new();
    for word in ["back", "leave", "apply:lt_block", ""] {
        let mut stack = Stack::new(crate::screens::open);
        stack.open(&format!("{}:{word}", pad_unsaved::SAVE_AS), &modified);
        stack.step(&mut assets, &modified, &keys(&[]));
        boxes.push(listing_of(&stack, &modified)[1..4].to_vec());
    }
    let asked = |word: String, assets: &mut Fake| {
        let mut stack = Stack::new(crate::screens::open);
        stack.open(&word, &modified);
        stack.step(assets, &modified, &keys(&[]));
        message(&stack, &modified)
    };
    let overwrite = asked(
        format!(
            "{}:{}",
            pad_presets::CONFIRM,
            pad_presets::overwrite_word(1, &pad_unsaved::Then::Leave)
        ),
        &mut assets,
    );
    let delete = asked(
        format!("{}:delete:custom_1", pad_presets::CONFIRM),
        &mut assets,
    );
    let revert = asked(
        format!("{}:revert:custom_1", pad_presets::CONFIRM),
        &mut assets,
    );
    let page =
        |name: &str, shown: bool, opened: &str| (name.to_string(), shown, opened.to_string());
    let got: Vec<_> = (pages.iter())
        .map(|(name, shown, _, opened)| (name.clone(), *shown, opened[0].to_string()))
        .collect();
    // The tab opens on the preset in use, Custom #1.
    let want = vec![
        page("My duels", true, pad_presets::RENAME),
        page("Custom #2 (empty)", false, pad_presets::NAME),
        page("Custom #3", true, pad_presets::RENAME),
        page("Custom #4 (empty)", false, pad_presets::NAME),
        page("Default", false, pad_presets::NAME),
        page("LT Block", false, pad_presets::NAME),
    ];
    let f2_same = pages.iter().all(|(_, _, _, opened)| opened[0] == opened[1]);
    let hinted = pages
        .iter()
        .all(|(_, shown, hint, _)| (hint.as_deref() == Some("Rename")) == *shown);
    let rows = vec![
        "My duels".to_string(),
        "Custom #2 (empty)".to_string(),
        "Custom #3".to_string(),
    ];
    vec![check(
        "pad_rename",
        expect(&format!("the pages {got:?}, F2 alike {f2_same}, hints {pages:?}"), got == want && f2_same && hinted)
            .and_then(|()| {
                expect(
                    &format!(
                        "the box typing {typing}, offered {offered:?}, typed {typed:?}; X leaves {after_x:?}, Back {after_back:?}, Cancel {after_cancel:?}, all setting {quiet:?}; OK sets {renamed:?} and leaves {after_ok:?}; Back with OK leaves {after_both:?}"
                    ),
                    typing
                        && offered.as_deref() == Some("My duels")
                        && typed.as_deref() == Some("My duels Duel")
                        && after_x == pad_presets::RENAME
                        && after_back == pad_presets::NAME
                        && after_cancel == pad_presets::NAME
                        && quiet.is_empty()
                        && renamed == [(PAD_PRESET_RENAME.to_string(), rename_word(1, "My duels Duel"))]
                        && after_ok == pad_presets::NAME
                        && after_both == pad_presets::NAME,
                )
            })
            .and_then(|()| {
                expect(
                    &format!(
                        "the modified page {modified_page:?}, the list {matches:?}, the save boxes {boxes:?}, asked {overwrite:?} {delete:?} {revert:?}"
                    ),
                    modified_page
                        == (
                            "My duels (modified)".to_string(),
                            "Restore My duels".to_string(),
                            true,
                        )
                        && matches.ends_with("My duels (modified)")
                        && boxes.iter().all(|rows_| *rows_ == rows)
                        && overwrite.contains("Overwrite My duels?")
                        && delete.contains("delete custom preset #1, \"My duels\"?")
                        && revert.contains("Restore My duels?"),
                )
            })
            .map(|()| "a saved preset is renamed, and its name shows wherever it is named".into()),
    )]
}

/// The Layout tab's picker asks as the Bindings list does
/// (`bind_more::Ask`): an action with no button picked for the only button
/// another action has is offered no Swap, and A on Replace, which takes
/// a hold there, does nothing; one with a button swaps.
pub(super) fn picker_unbound_clash() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_picker_unbound_clash", Err(why))];
    }
    let vm = view("default");
    // The bottom face button's click, Jump's, given to `label`, picked
    // twice: what the picker says, and the edit.
    let pick = |label: &str, assets: &mut Fake| {
        let mut stack = Stack::new(crate::screens::open);
        stack.open(pad_menu::LAYOUT, &vm);
        stack.step(assets, &vm, &keys(&[]));
        stack.press("BTN_PAD_South");
        stack.step(assets, &vm, &keys(&[]));
        stack.step(assets, &vm, &keys(&[]));
        stack.click_row(pad_presets::SLOTS, 0);
        stack.step(assets, &vm, &keys(&[]));
        stack.step(assets, &vm, &keys(&[]));
        let at = stack
            .state_of(pad_presets::PICKS, &vm)
            .and_then(|state| state.list)
            .and_then(|list| {
                list.rows
                    .iter()
                    .position(|row| row.text == label.as_bytes())
            })
            .unwrap_or(0);
        stack.click_row(pad_presets::PICKS, at);
        stack.step(assets, &vm, &keys(&[]));
        stack.step(assets, &vm, &keys(&[]));
        // The question (`bind_more::Ask`), and A swaps.
        let said = super::menus::ask_says(&stack, &vm);
        let edit = set(&stack.step(assets, &vm, &keys(&[Key::Activate])).intents);
        (said, edit)
    };
    let (left_said, left_edit) = pick("Report a bug", &mut assets);
    let (swap_said, swap_edit) = pick("Lock-On", &mut assets);
    let edits = |edit: &[(String, String)], lines: &[&str]| {
        edit.first().is_some_and(|(_, value)| {
            lines
                .iter()
                .all(|line| value.lines().any(|have| have == *line))
        })
    };
    vec![check(
        "pad_picker_unbound_clash",
        expect(
            &format!(
                "Report a bug picked: {left_said:?} {left_edit:?}; Lock-On picked: {swap_said:?} {swap_edit:?}"
            ),
            left_said.starts_with("Jump is already on")
                && left_said.ends_with("Jump will have no button. Hold South to replace anyway.")
                && left_edit.is_empty()
                && swap_said.starts_with("Jump is already on")
                && edits(&swap_edit, &["pad.jump\tRightThumb", "pad.lock_on\tSouth"]),
        )
        .map(|()| "the picker swaps only an action with one button, and a tap never leaves one without".into()),
    )]
}

/// The power wheel's hold comes through the chord modifier (`THROUGH_BLOCK`
/// of `screens::pad_presets`, the game's `pad::THROUGH_BLOCK`): a button's
/// panel shows it faintly on the modifier's hold row while nothing is
/// bound there, and the picker of that row says a choice replaces it while
/// blocking. Default and a wheel moved to Y's hold show it on their button;
/// a clicked wheel (as the defaults before layout 16) does not come
/// through; a chord
/// bound to LB with the button held shows as itself, not faded.
pub(super) fn wheel_through() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_wheel_through", Err(why))];
    }
    // The panel of `button` in the bindings `keys`: each slot's label, what
    // it shows and whether it is faded; and the words of the picker of its
    // With LB, hold slot.
    let panel = |keys_in: Vec<KeyRow>, button: &str, assets: &mut Fake| {
        // The Default page shows `keys_in`, as the bindings in use.
        let mut vm = view("default");
        vm.pad_presets[0].1 = keys_in.clone();
        vm.pad_keys = keys_in;
        let mut stack = Stack::new(crate::screens::open);
        stack.open(pad_presets::NAME, &vm);
        stack.step(assets, &vm, &keys(&[]));
        stack.press(&format!("BTN_PAD_{button}"));
        stack.step(assets, &vm, &keys(&[]));
        stack.step(assets, &vm, &keys(&[]));
        let rows: Vec<(String, String, bool)> = stack
            .state_of(pad_presets::SLOTS, &vm)
            .and_then(|state| state.list)
            .map_or_else(Vec::new, |list| {
                (list.rows.iter())
                    .map(|row| {
                        (
                            String::from_utf8_lossy(&row.text).into_owned(),
                            String::from_utf8_lossy(row.value.as_deref().unwrap_or(&[]))
                                .into_owned(),
                            row.look.faded,
                        )
                    })
                    .collect()
            });
        let held = (rows.iter())
            .position(|row| row.0 == "With LB, hold")
            .unwrap_or(0);
        stack.click_row(pad_presets::SLOTS, held);
        stack.step(assets, &vm, &keys(&[]));
        stack.step(assets, &vm, &keys(&[]));
        // The cursor off None, onto the first action.
        stack.step(assets, &vm, &keys(&[Key::Down]));
        stack.step(assets, &vm, &keys(&[]));
        let note = stack
            .state_of(pad_presets::NOTE, &vm)
            .and_then(|state| state.list)
            .map_or_else(String::new, |list| {
                (list.rows.iter())
                    .map(|row| String::from_utf8_lossy(&row.text).into_owned())
                    .collect::<Vec<_>>()
                    .join(" ")
            });
        (rows, note)
    };
    let hold_row = |rows: &[(String, String, bool)]| {
        (rows.iter())
            .find(|row| row.0 == "With LB, hold")
            .cloned()
            .unwrap_or_else(|| (String::new(), String::new(), false))
    };
    let replaces = "replaces the power wheel while blocking";
    let (default, default_note) = panel(rows(&[]), "RightTrigger", &mut assets);
    let clicked = rows(&[("wheel", "RightTrigger"), ("kick", "LB+DPadRight")]);
    let (first, first_note) = panel(clicked, "RightTrigger", &mut assets);
    let (on_y, on_y_note) = panel(rows(&[("wheel", "North:Hold")]), "North", &mut assets);
    let (rb_after, _) = panel(
        rows(&[("wheel", "North:Hold")]),
        "RightTrigger",
        &mut assets,
    );
    let (taken, taken_note) = panel(
        rows(&[("bar_1", "LB+RightTrigger:Hold")]),
        "RightTrigger",
        &mut assets,
    );
    let through =
        |row: (String, String, bool)| row == ("With LB, hold".into(), "Power wheel".into(), true);
    // The default Kick on RB clicked comes through on RB's LB row.
    let kick_rows = rows(&[]);
    let (kick, _) = panel(kick_rows.clone(), "RightTrigger", &mut assets);
    let kick_note = {
        // The picker of the LB row (the third).
        let mut vm = view("default");
        vm.pad_presets[0].1 = kick_rows.clone();
        vm.pad_keys = kick_rows;
        let mut stack = Stack::new(crate::screens::open);
        stack.open(pad_presets::NAME, &vm);
        stack.step(&mut assets, &vm, &keys(&[]));
        stack.press("BTN_PAD_RightTrigger");
        stack.step(&mut assets, &vm, &keys(&[]));
        stack.step(&mut assets, &vm, &keys(&[]));
        stack.click_row(pad_presets::SLOTS, 2);
        stack.step(&mut assets, &vm, &keys(&[]));
        stack.step(&mut assets, &vm, &keys(&[]));
        stack.step(&mut assets, &vm, &keys(&[Key::Down]));
        stack.step(&mut assets, &vm, &keys(&[]));
        stack
            .state_of(pad_presets::NOTE, &vm)
            .and_then(|state| state.list)
            .map_or_else(String::new, |list| {
                (list.rows.iter())
                    .map(|row| String::from_utf8_lossy(&row.text).into_owned())
                    .collect::<Vec<_>>()
                    .join(" ")
            })
    };
    let kick_through = kick.get(2).cloned() == Some(("With LB".into(), "Kick".into(), true))
        && kick_note.contains("replaces the kick while blocking")
        && through(hold_row(&kick));
    let none = |row: (String, String, bool)| row.1 == "None" && row.2;
    vec![check(
        "pad_wheel_through",
        expect(
            &format!(
                "RB's hold row with LB: default {:?} ({default_note:?}), clicked wheel {:?} \
                 ({first_note:?}), wheel on Y: Y {:?} ({on_y_note:?}), RB {:?}, LB + RB held \
                 bound {:?} ({taken_note:?}); the default RB's {kick:?} ({kick_note:?})",
                hold_row(&default),
                hold_row(&first),
                hold_row(&on_y),
                hold_row(&rb_after),
                hold_row(&taken),
            ),
            kick_through
                && through(hold_row(&default))
                && default_note.contains(replaces)
                && none(hold_row(&first))
                && !first_note.contains(replaces)
                && through(hold_row(&on_y))
                && on_y_note.contains(replaces)
                && none(hold_row(&rb_after))
                && hold_row(&taken) == ("With LB, hold".into(), "Slot 1".into(), false)
                && !taken_note.contains(replaces),
        )
        .map(|()| "the wheel's hold shows faintly through LB where nothing is bound".into()),
    )]
}

/// The panel of `button` in the bindings `keys_in`, on the Default page:
/// each slot's label, what it shows and whether it is faded; and the words
/// of the picker of its slot `slot`, its cursor moved down once from the
/// row it opens on (off None, on a slot with nothing bound).
fn panel_with_picker(
    keys_in: Vec<KeyRow>,
    button: &str,
    slot: usize,
    assets: &mut Fake,
) -> (Vec<(String, String, bool)>, String) {
    panel_with_picker_at(keys_in, button, slot, 1, assets)
}

/// `panel_with_picker`, the picker's cursor moved down `downs` times.
fn panel_with_picker_at(
    keys_in: Vec<KeyRow>,
    button: &str,
    slot: usize,
    downs: usize,
    assets: &mut Fake,
) -> (Vec<(String, String, bool)>, String) {
    let mut vm = view("default");
    vm.pad_presets[0].1 = keys_in.clone();
    vm.pad_keys = keys_in;
    let mut stack = Stack::new(crate::screens::open);
    stack.open(pad_presets::NAME, &vm);
    stack.step(assets, &vm, &keys(&[]));
    stack.press(&format!("BTN_PAD_{button}"));
    stack.step(assets, &vm, &keys(&[]));
    stack.step(assets, &vm, &keys(&[]));
    let rows: Vec<(String, String, bool)> = stack
        .state_of(pad_presets::SLOTS, &vm)
        .and_then(|state| state.list)
        .map_or_else(Vec::new, |list| {
            (list.rows.iter())
                .map(|row| {
                    (
                        String::from_utf8_lossy(&row.text).into_owned(),
                        String::from_utf8_lossy(row.value.as_deref().unwrap_or(&[])).into_owned(),
                        row.look.faded,
                    )
                })
                .collect()
        });
    stack.click_row(pad_presets::SLOTS, slot);
    stack.step(assets, &vm, &keys(&[]));
    stack.step(assets, &vm, &keys(&[]));
    for _ in 0..downs {
        stack.step(assets, &vm, &keys(&[Key::Down]));
        stack.step(assets, &vm, &keys(&[]));
    }
    let note = stack
        .state_of(pad_presets::NOTE, &vm)
        .and_then(|state| state.list)
        .map_or_else(String::new, |list| {
            (list.rows.iter())
                .map(|row| String::from_utf8_lossy(&row.text).into_owned())
                .collect::<Vec<_>>()
                .join(" ")
        });
    (rows, note)
}

/// Lock on and Previous and Next interaction come through the chord
/// modifier as the game's `pad::THROUGH_BLOCK` has them: a button's panel
/// shows one faintly on its With LB row (clicked or held, as it is bound)
/// while nothing is bound there, and that row's picker says a choice
/// replaces it while blocking. A chord there that does something else
/// shows as itself and wins:
/// - Layout 18's defaults (Kick on LB with RB): RB's With LB row is Kick,
///   the D-pad's left's is Free look, the D-pad's right's is Next
///   interaction, faint.
/// - Kick moved to LB with the D-pad's right: RB's With LB row is Lock on,
///   faint, and the D-pad's right's is Kick.
/// - Follow on LB with the D-pad's right (as the defaults have it) shows
///   as itself.
/// - Lock-On on the D-pad's down held: its With LB, hold row is Lock on,
///   faint, while LB with it is free, and None while Security is on LB
///   with its click (a hold coming through gives way to a click there).
pub(super) fn lock_and_interactions_through() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_lock_and_interactions_through", Err(why))];
    }
    let with = |extra: &[(&str, &str, &str)], changed: &[(&str, &str)]| {
        let mut keys_in = rows(changed);
        for (action, label, key) in extra {
            set_row(&mut keys_in, row(action, label, key));
        }
        keys_in
    };
    let default = |kick: &str, follow: &str| {
        with(
            &[
                ("kick", "Kick", kick),
                ("next_interaction", "Swap to next interaction", "DPadRight"),
                ("follow", "Follow", follow),
            ],
            &LAYOUT_18,
        )
    };
    let lb_row = |rows: &[(String, String, bool)]| {
        rows.get(2)
            .cloned()
            .unwrap_or_else(|| (String::new(), String::new(), false))
    };
    let faint = |shown: &str| ("With LB".to_string(), shown.to_string(), true);
    let bound = |shown: &str| ("With LB".to_string(), shown.to_string(), false);
    let (rb, rb_note) = panel_with_picker(
        default("LB+RightTrigger", "LB+RightThumb"),
        "RightTrigger",
        2,
        &mut assets,
    );
    let (left, left_note) = panel_with_picker(
        default("LB+RightTrigger", "LB+RightThumb"),
        "DPadLeft",
        2,
        &mut assets,
    );
    let (right, right_note) = panel_with_picker(
        default("LB+RightTrigger", "LB+RightThumb"),
        "DPadRight",
        2,
        &mut assets,
    );
    let (free_rb, free_rb_note) = panel_with_picker(
        default("LB+DPadRight", "LB+RightThumb"),
        "RightTrigger",
        2,
        &mut assets,
    );
    let (free_right, _) = panel_with_picker(
        default("LB+DPadRight", "LB+RightThumb"),
        "DPadRight",
        2,
        &mut assets,
    );
    let (x2_right, x2_note) = panel_with_picker(
        default("RightTrigger", "LB+DPadRight"),
        "DPadRight",
        2,
        &mut assets,
    );
    let held_lock = |security: &str| {
        let mut changed = LAYOUT_18.to_vec();
        changed.push(("lock_on", "DPadDown:Hold"));
        with(&[("security", "Security", security)], &changed)
    };
    let (held_free, held_free_note) = panel_with_picker(held_lock(""), "DPadDown", 3, &mut assets);
    let (held_taken, held_taken_note) =
        panel_with_picker(held_lock("LB+DPadDown"), "DPadDown", 3, &mut assets);
    let hold_row = |rows: &[(String, String, bool)]| {
        rows.get(3)
            .cloned()
            .unwrap_or_else(|| (String::new(), String::new(), false))
    };
    let replaces =
        |note: &str, action: &str| note.contains(&format!("replaces the {action} while blocking"));
    let any_replaces = |note: &str| note.contains("while blocking");
    vec![check(
        "pad_lock_and_interactions_through",
        expect(
            &format!(
                "default: RB {rb:?} ({rb_note:?}), D-pad left {left:?} ({left_note:?}), D-pad \
                 right {right:?} ({right_note:?}); LB + RB free: RB {free_rb:?} \
                 ({free_rb_note:?}), D-pad right {free_right:?}; Follow's D-pad right \
                 {x2_right:?} ({x2_note:?}); Lock-On on D-pad down held: free {held_free:?} \
                 ({held_free_note:?}), Security on LB with it {held_taken:?} \
                 ({held_taken_note:?})"
            ),
            lb_row(&rb) == bound("Kick")
                && !any_replaces(&rb_note)
                && lb_row(&left) == bound("Free look")
                && !any_replaces(&left_note)
                && lb_row(&right) == faint("Next interaction")
                && replaces(&right_note, "next interaction")
                && lb_row(&free_rb) == faint("Lock on")
                && replaces(&free_rb_note, "lock on")
                && lb_row(&free_right) == bound("Kick")
                && lb_row(&x2_right) == bound("Follow next")
                && !any_replaces(&x2_note)
                && hold_row(&held_free) == ("With LB, hold".into(), "Lock on".into(), true)
                && replaces(&held_free_note, "lock on")
                && hold_row(&held_taken) == ("With LB, hold".into(), "None".into(), true)
                && !any_replaces(&held_taken_note),
        )
        .map(|()| "Lock on and the interaction swaps show faintly through LB where free".into()),
    )]
}

/// A mod's action bound to the chord modifier with a button takes that
/// button's With LB rows from what would come through the block, its
/// click and its hold both, as the game has a mod claim them: with a mod
/// on LB with the D-pad's right, that button's With LB row shows the mod's
/// action, not Next interaction; with one on LB with RB held by default,
/// RB's With LB row shows no Kick and its hold row no Power wheel. The
/// same rows without the mod show them faintly.
pub(super) fn mod_takes_through() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_mod_takes_through", Err(why))];
    }
    let with_mod = |changed: &[(&str, &str)], extra: &[(&str, &str, &str)], key: Option<&str>| {
        let mut keys_in = rows(changed);
        for (action, label, key) in extra {
            set_row(&mut keys_in, row(action, label, key));
        }
        if let Some(key) = key {
            set_row(&mut keys_in, row("", "Agent mod", ""));
            set_row(&mut keys_in, row("modpad.agent.mod.go", "Go", key));
        }
        keys_in
    };
    let default = |key: Option<&str>| {
        with_mod(
            &LAYOUT_18,
            &[
                ("kick", "Kick", "LB+RightTrigger"),
                ("next_interaction", "Swap to next interaction", "DPadRight"),
            ],
            key,
        )
    };
    let defaults = |key: Option<&str>| with_mod(&[], &[], key);
    let shown = |rows: &[(String, String, bool)], at: usize| {
        rows.get(at)
            .map(|(_, shown, faded)| (shown.clone(), *faded))
            .unwrap_or_else(|| (String::new(), false))
    };
    let (right_free, _) = panel_with_picker(default(None), "DPadRight", 2, &mut assets);
    let (right_mod, right_note) =
        panel_with_picker(default(Some("LB+DPadRight")), "DPadRight", 2, &mut assets);
    let (rb_free, _) = panel_with_picker(defaults(None), "RightTrigger", 2, &mut assets);
    let (rb_mod, rb_note) = panel_with_picker(
        defaults(Some("LB+RightTrigger:Hold")),
        "RightTrigger",
        2,
        &mut assets,
    );
    vec![check(
        "pad_mod_takes_through",
        expect(
            &format!(
                "D-pad right: free {right_free:?}, mod on LB with it {right_mod:?} \
                 ({right_note:?}); the default RB: free {rb_free:?}, mod on LB with RB held \
                 {rb_mod:?} ({rb_note:?})"
            ),
            shown(&right_free, 2) == ("Next interaction".into(), true)
                && shown(&right_mod, 2) != ("Next interaction".into(), true)
                && !right_note.contains("while blocking")
                && shown(&rb_free, 2) == ("Kick".into(), true)
                && shown(&rb_free, 3) == ("Power wheel".into(), true)
                && shown(&rb_mod, 2) == ("None".into(), true)
                && shown(&rb_mod, 3) != ("Power wheel".into(), true)
                && !rb_note.contains("while blocking"),
        )
        .map(|()| "a mod's chord on LB takes the block's let-through on its button".into()),
    )]
}

/// The picker's words on a faint With LB row (an action coming through
/// the block) say that a choice replaces it while blocking only while the
/// cursor is on an action: on None, which replaces nothing, they do not,
/// and they come back with the cursor on an action again. Nor do they
/// with Block moved off the chord modifier (to the right stick's click, or
/// unbound), where holding it blocks nothing. The row itself still shows
/// the action faintly in every case. Default's D-pad right (Next
/// interaction) and RB held (the power wheel) are tried.
pub(super) fn through_note_lit() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_through_note_lit", Err(why))];
    }
    let keys_with = |block: &str| {
        let mut keys_in = rows(&[("block", block)]);
        set_row(&mut keys_in, row("kick", "Kick", "LB+RightTrigger"));
        set_row(
            &mut keys_in,
            row("next_interaction", "Swap to next interaction", "DPadRight"),
        );
        keys_in
    };
    let says = |note: &str| note.contains("while blocking");
    let lb_row = |rows: &[(String, String, bool)], at: usize| {
        rows.get(at)
            .map(|(_, shown, faded)| (shown.clone(), *faded))
            .unwrap_or_else(|| (String::new(), false))
    };
    let faint = |shown: &str| (shown.to_string(), true);
    let mut seen = Vec::new();
    let mut wrong = Vec::new();
    for (button, at, action) in [
        ("DPadRight", 2, "Next interaction"),
        ("RightTrigger", 3, "Power wheel"),
    ] {
        // The cursor opens on None; down to an action; down and up again.
        let (none_rows, on_none) =
            panel_with_picker_at(keys_with("LeftTrigger"), button, at, 0, &mut assets);
        let (_, on_action) =
            panel_with_picker_at(keys_with("LeftTrigger"), button, at, 1, &mut assets);
        let (_, moved_off) =
            panel_with_picker_at(keys_with("RightThumb"), button, at, 1, &mut assets);
        let (off_rows, unbound) = panel_with_picker_at(keys_with(""), button, at, 1, &mut assets);
        let back_on_none = {
            let mut vm = view("default");
            vm.pad_presets[0].1 = keys_with("LeftTrigger");
            vm.pad_keys = keys_with("LeftTrigger");
            let mut stack = Stack::new(crate::screens::open);
            stack.open(pad_presets::NAME, &vm);
            stack.step(&mut assets, &vm, &keys(&[]));
            stack.press(&format!("BTN_PAD_{button}"));
            stack.step(&mut assets, &vm, &keys(&[]));
            stack.step(&mut assets, &vm, &keys(&[]));
            stack.click_row(pad_presets::SLOTS, at);
            stack.step(&mut assets, &vm, &keys(&[]));
            stack.step(&mut assets, &vm, &keys(&[]));
            for key in [Key::Down, Key::Up] {
                stack.step(&mut assets, &vm, &keys(&[key]));
                stack.step(&mut assets, &vm, &keys(&[]));
            }
            stack
                .state_of(pad_presets::NOTE, &vm)
                .and_then(|state| state.list)
                .map_or_else(String::new, |list| {
                    (list.rows.iter())
                        .map(|row| String::from_utf8_lossy(&row.text).into_owned())
                        .collect::<Vec<_>>()
                        .join(" ")
                })
        };
        let ok = lb_row(&none_rows, at) == faint(action)
            && lb_row(&off_rows, at) == faint(action)
            && !says(&on_none)
            && says(&on_action)
            && !says(&back_on_none)
            && !says(&moved_off)
            && !says(&unbound);
        if !ok {
            wrong.push(button);
        }
        seen.push(format!(
            "{button}: row {:?}, on None {on_none:?}, on an action {on_action:?}, back on None \
             {back_on_none:?}, Block on R3 {moved_off:?}, Block unbound {unbound:?} (row {:?})",
            lb_row(&none_rows, at),
            lb_row(&off_rows, at),
        ));
    }
    vec![check(
        "pad_through_note_lit",
        expect(&seen.join("; "), wrong.is_empty()).map(|()| {
            "the let-through's picker note shows on an action alone, with Block on LB".into()
        }),
    )]
}

/// An action only for a moment (Leave a conversation, as the game's
/// `pad::MOMENT_ONLY` has it) takes nothing from what comes through the
/// block: with Follow on LB with the D-pad's right and Leave alone on LB
/// with the right stick's click, that button's
/// With LB row shows Lock on faintly, not Leave, its picker saying a
/// choice replaces the lock on while blocking. With Follow still there
/// the row shows Follow ("Follow next"), not faint.
pub(super) fn moments_give_way() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_moments_give_way", Err(why))];
    }
    let with_follow = |follow: &str| {
        let mut keys_in = rows(&[]);
        set_row(&mut keys_in, row("follow", "Follow", follow));
        set_row(
            &mut keys_in,
            row("leave_talk", "Leave a conversation", "LB+RightThumb"),
        );
        keys_in
    };
    let shown = |rows: &[(String, String, bool)]| {
        rows.get(2)
            .map(|(_, shown, faded)| (shown.clone(), *faded))
            .unwrap_or_else(|| (String::new(), false))
    };
    let (moved, moved_note) =
        panel_with_picker(with_follow("LB+DPadRight"), "RightThumb", 2, &mut assets);
    let (kept, kept_note) =
        panel_with_picker(with_follow("LB+RightThumb"), "RightThumb", 2, &mut assets);
    vec![check(
        "pad_moments_give_way",
        expect(
            &format!(
                "Follow moved: {moved:?} ({moved_note:?}); Follow on LB + R3: {kept:?} \
                 ({kept_note:?})"
            ),
            shown(&moved) == ("Lock on".into(), true)
                && moved_note.contains("replaces the lock on while blocking")
                && shown(&kept) == ("Follow next".into(), false)
                && !kept_note.contains("while blocking"),
        )
        .map(|()| "Leave gives way to Lock on through LB".into()),
    )]
}

/// The four actions that act only in the power wheel
/// (`key_mapping::WHEEL_ONLY`): Previous and Next power and the wheel's
/// Previous and Next interaction, on the Layout tab and the Bindings tab,
/// bound as by default, beside Swap to next interaction on the D-pad's
/// right:
/// - The D-pad's right's callout says "Next interaction" for the button
///   alone and, on a line of its own after the chord modifier's, "In power
///   wheel: Next interaction"; the left's "In power wheel: Previous
///   interaction", the up's "In power wheel: Next power" and the down's "In power
///   wheel: Previous power".
/// - The D-pad's right's panel ends with an In power wheel row (the wheel's Next
///   interaction), not faint, after its four rows. LB's panel has its Tap
///   (Chord modifier) and an In power wheel row (None).
/// - The In power wheel row's picker has None and the four alone, under "Only in
///   the power wheel", the wheel's Next interaction marked Current. The
///   Tap row's picker has none of them.
/// - The wheel's Next interaction chosen for LB's In power wheel row adds
///   LB alone to its buttons at once, with no question, and nothing else
///   moves: Block
///   stays on LB, and Swap to next interaction on the D-pad's right (the
///   wheel's actions share with the rest).
/// - Previous power chosen for the D-pad's right's In power wheel row, which is
///   the wheel's Next interaction's, is asked about first (the four may
///   not share), and then the two swap.
/// - The In power wheel rows and the Bindings tab's four rows are drawn in the
///   power wheel's colour (`pad_diagram::WHEEL_COLOUR`), and no other.
/// - The Bindings tab lists the four under "Only in the power wheel",
///   after the power wheel and action bar's section, and its entry binds
///   Next power to LB alone (LB pressed and let go) at once, with no
///   question.
pub(super) fn wheel_steps() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_wheel_steps", Err(why))];
    }
    let mut keys_in = rows(&[]);
    set_row(
        &mut keys_in,
        row("next_interaction", "Swap to next interaction", "DPadRight"),
    );
    set_row(
        &mut keys_in,
        row("previous_power", "Previous power", "DPadDown"),
    );
    set_row(&mut keys_in, row("next_power", "Next power", "DPadUp"));
    set_row(
        &mut keys_in,
        row(
            "wheel_previous_interaction",
            "Previous interaction (wheel)",
            "DPadLeft",
        ),
    );
    set_row(
        &mut keys_in,
        row(
            "wheel_next_interaction",
            "Next interaction (wheel)",
            "DPadRight",
        ),
    );
    let mut vm = view("default");
    vm.pad_presets[0].1 = keys_in.clone();
    vm.pad_keys = keys_in;
    let listed = |stack: &Stack, tag: &str| -> Vec<(String, String, bool)> {
        stack
            .state_of(tag, &vm)
            .filter(|state| !state.hidden)
            .and_then(|state| state.list)
            .map_or_else(Vec::new, |list| {
                (list.rows.iter())
                    .map(|row| {
                        (
                            String::from_utf8_lossy(&row.text).into_owned(),
                            String::from_utf8_lossy(row.value.as_deref().unwrap_or(&[]))
                                .into_owned(),
                            row.section || row.look.faded,
                        )
                    })
                    .collect()
            })
    };
    let opened = |assets: &mut Fake| {
        let mut stack = Stack::new(crate::screens::open);
        stack.open(pad_presets::NAME, &vm);
        stack.step(assets, &vm, &keys(&[]));
        stack
    };
    let panel = |stack: &mut Stack, assets: &mut Fake, button: &str| {
        stack.press(&format!("BTN_PAD_{button}"));
        stack.step(assets, &vm, &keys(&[]));
        stack.step(assets, &vm, &keys(&[]));
    };
    let chosen = |stack: &mut Stack, assets: &mut Fake, tag: &str, at: usize| {
        stack.click_row(tag, at);
        let sets = set(&stack.step(assets, &vm, &keys(&[])).intents);
        stack.step(assets, &vm, &keys(&[]));
        sets
    };
    // The callouts.
    let stack = opened(&mut assets);
    let said = |button: &str| {
        stack
            .state_of("PAD_DIAGRAM", &vm)
            .and_then(|state| state.text)
            .map(|text| pad_diagram::read(&text))
            .and_then(|shown| {
                shown
                    .callouts
                    .into_iter()
                    .find(|callout| callout.button == button)
            })
            .map(|callout| {
                let joined = |segments: &[pad_diagram::Segment]| {
                    (segments.iter())
                        .map(|segment| String::from_utf8_lossy(&segment.words).into_owned())
                        .collect::<Vec<_>>()
                };
                (joined(&callout.alone), joined(&callout.wheel))
            })
    };
    let (right, left) = (said("DPadRight"), said("DPadLeft"));
    let (up, down) = (said("DPadUp"), said("DPadDown"));
    // The panels and their pickers.
    let mut stack = opened(&mut assets);
    panel(&mut stack, &mut assets, "DPadRight");
    let right_rows = listed(&stack, pad_presets::SLOTS);
    chosen(&mut stack, &mut assets, pad_presets::SLOTS, 4);
    let wheel_picks = listed(&stack, pad_presets::PICKS);
    let mut stack = opened(&mut assets);
    panel(&mut stack, &mut assets, "DPadRight");
    chosen(&mut stack, &mut assets, pad_presets::SLOTS, 0);
    let mut tap_picks = Vec::new();
    for _ in 0..80 {
        tap_picks.extend(listed(&stack, pad_presets::PICKS));
        stack.step(&mut assets, &vm, &keys(&[Key::Down]));
        stack.step(&mut assets, &vm, &keys(&[]));
    }
    let tap_powers = (tap_picks.iter()).any(|row| {
        row.0.ends_with(" power")
            || row.0.ends_with("(wheel)")
            || row.0 == "Only in the power wheel"
    });
    // The wheel's Next interaction onto LB's In wheel row.
    let mut stack = opened(&mut assets);
    panel(&mut stack, &mut assets, "LeftTrigger");
    let lb_rows = listed(&stack, pad_presets::SLOTS);
    chosen(&mut stack, &mut assets, pad_presets::SLOTS, 1);
    let next_at = listed(&stack, pad_presets::PICKS)
        .iter()
        .position(|row| row.0 == "Next interaction (wheel)")
        .unwrap_or(0);
    let on_lb = chosen(&mut stack, &mut assets, pad_presets::PICKS, next_at);
    let on_lb_edit: Vec<String> = (on_lb.iter())
        .filter(|(key, _)| key == crate::screens::key_mapping::PAD_PRESET_EDIT)
        .flat_map(|(_, value)| value.lines().skip(1).map(str::to_string))
        .collect();
    // Previous power onto the wheel's Next interaction's row: asked
    // (`bind_more::Ask`), then swapped.
    let mut stack = opened(&mut assets);
    panel(&mut stack, &mut assets, "DPadRight");
    chosen(&mut stack, &mut assets, pad_presets::SLOTS, 4);
    let previous_at = listed(&stack, pad_presets::PICKS)
        .iter()
        .position(|row| row.0 == "Previous power")
        .unwrap_or(0);
    let first = chosen(&mut stack, &mut assets, pad_presets::PICKS, previous_at);
    // The question (`bind_more::Ask`), and A swaps.
    let asked = super::menus::ask_says(&stack, &vm);
    let second = set(&stack
        .step(&mut assets, &vm, &keys(&[Key::Activate]))
        .intents);
    let mut swapped: Vec<String> = (second.iter())
        .filter(|(key, _)| key == crate::screens::key_mapping::PAD_PRESET_EDIT)
        .flat_map(|(_, value)| value.lines().skip(1).map(str::to_string))
        .collect();
    swapped.sort_unstable();
    // The Bindings tab.
    let mut list = Stack::new(crate::screens::open);
    list.open(pad_menu::BINDINGS, &vm);
    list.step(&mut assets, &vm, &keys(&[]));
    let lines: Vec<String> = listed(&list, "LST_EventList")
        .into_iter()
        .map(|row| row.0)
        .collect();
    let heading = lines
        .iter()
        .position(|line| line == "Only in the power wheel");
    let under = heading.map(|at| lines[at + 1..].iter().take(4).cloned().collect::<Vec<_>>());
    // The rows drawn in the power wheel's colour, in the list and in the
    // D-pad's right's panel.
    let tinted = |stack: &Stack, tag: &str| -> Vec<String> {
        (stack.state_of(tag, &vm).and_then(|state| state.list)).map_or_else(Vec::new, |list| {
            (list.rows.iter())
                .filter(|row| row.tint == Some(pad_diagram::WHEEL_COLOUR))
                .map(|row| String::from_utf8_lossy(&row.text).into_owned())
                .collect()
        })
    };
    let list_tinted = tinted(&list, "LST_EventList");
    let mut stack = opened(&mut assets);
    panel(&mut stack, &mut assets, "DPadRight");
    let panel_tinted = tinted(&stack, pad_presets::SLOTS);
    let next_row = lines
        .iter()
        .position(|line| line == "Next power")
        .unwrap_or(0);
    list.click_row("LST_EventList", next_row);
    list.step(&mut assets, &vm, &keys(&[]));
    list.step(&mut assets, &vm, &keys(&[]));
    let mut entered = Vec::new();
    for raw in ["Pad:LeftTrigger", "Released:Pad:LeftTrigger"] {
        let pressed = crate::input::UiInput {
            raw: vec![raw.to_string()],
            ..keys(&[])
        };
        entered.extend(set(&list.step(&mut assets, &vm, &pressed).intents));
    }
    let strings = |words: &[&str]| {
        words
            .iter()
            .map(|word| word.to_string())
            .collect::<Vec<_>>()
    };
    let ok = right
        == Some((
            strings(&["Next interaction"]),
            strings(&["In power wheel: Next interaction"]),
        ))
        && left.as_ref().map(|(_, wheel)| wheel.clone())
            == Some(strings(&["In power wheel: Previous interaction"]))
        && up.as_ref().map(|(_, wheel)| wheel.clone())
            == Some(strings(&["In power wheel: Next power"]))
        && down.as_ref().map(|(_, wheel)| wheel.clone())
            == Some(strings(&["In power wheel: Previous power"]))
        && right_rows.len() == 5
        && right_rows.last() == Some(&("In power wheel".into(), "Next interaction".into(), false))
        && lb_rows
            == [
                ("Tap".into(), "Chord modifier".into(), false),
                ("In power wheel".into(), "None".into(), true),
            ]
        && wheel_picks
            == [
                ("None".into(), String::new(), false),
                ("Only in the power wheel".into(), String::new(), true),
                ("Previous power".into(), String::new(), false),
                ("Next power".into(), String::new(), false),
                ("Previous interaction (wheel)".into(), String::new(), false),
                ("Next interaction (wheel)".into(), "Current".into(), false),
            ]
        && !tap_powers
        && on_lb_edit == ["pad.wheel_next_interaction\tDPadRight,LeftTrigger"]
        && first.is_empty()
        && asked.contains("Next interaction")
        && swapped
            == [
                "pad.previous_power\tDPadRight",
                "pad.wheel_next_interaction\tDPadDown",
            ]
        && under
            == Some(strings(&[
                "Previous power",
                "Next power",
                "Previous interaction (wheel)",
                "Next interaction (wheel)",
            ]))
        && entered
            == [(
                "pad.preset_edit".to_string(),
                "default\npad.next_power\tLeftTrigger".to_string(),
            )]
        && Some(list_tinted.clone()) == under
        && panel_tinted == ["In power wheel"];
    vec![check(
        "pad_wheel_steps",
        expect(
            &format!(
                "callouts: D-pad right {right:?}, left {left:?}, up {up:?}, down {down:?}; \
                 D-pad right's panel {right_rows:?}, its In wheel picker {wheel_picks:?}, the \
                 wheel's actions in its Tap picker {tap_powers}; LB's panel {lb_rows:?}, the \
                 wheel's Next interaction picked for its In wheel {on_lb:?}; Previous power \
                 picked for that row {first:?}, asked \
                 {asked:?}, again {second:?}; the Bindings tab's lines under the heading \
                 {under:?}, the entry's LB for Next power {entered:?}; in the wheel's colour: the list's \
                 {list_tinted:?}, the panel's {panel_tinted:?}"
            ),
            ok,
        )
        .map(|()| "the wheel's four actions show and bind in the wheel's own rows".into()),
    )]
}

/// The power wheel's hint (`pad_presets::WHEEL_HINT`), in the picker of a
/// slot of the wheel alone:
/// - The D-pad's up's panel names its last row "In power wheel" and its
///   others Tap, Hold, With LB and With LB, hold.
/// - The panel says nothing under its rows wherever its cursor is, the In
///   power wheel row too, and keeps its size.
/// - The picker opened from the In power wheel row says "These only work
///   while the power wheel is open."; the one opened from the Tap row
///   does not.
pub(super) fn wheel_hint() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_wheel_hint", Err(why))];
    }
    let mut keys_in = rows(&[]);
    set_row(
        &mut keys_in,
        row("previous_power", "Previous power", "DPadDown"),
    );
    set_row(&mut keys_in, row("next_power", "Next power", "DPadUp"));
    let mut vm = view("default");
    vm.pad_presets[0].1 = keys_in.clone();
    vm.pad_keys = keys_in;
    let note = |stack: &Stack| -> String {
        stack
            .state_of(pad_presets::NOTE, &vm)
            .filter(|state| !state.hidden)
            .and_then(|state| state.list)
            .map_or_else(String::new, |list| {
                (list.rows.iter())
                    .map(|row| String::from_utf8_lossy(&row.text).into_owned())
                    .collect::<Vec<_>>()
                    .join(" ")
            })
    };
    let labels = |stack: &Stack| -> Vec<String> {
        stack
            .state_of(pad_presets::SLOTS, &vm)
            .and_then(|state| state.list)
            .map_or_else(Vec::new, |list| {
                (list.rows.iter())
                    .map(|row| String::from_utf8_lossy(&row.text).into_owned())
                    .collect()
            })
    };
    let height = |stack: &Stack| stack.extent_of(pad_presets::BOX).map(|rect| rect.height);
    let open = |assets: &mut Fake, downs: usize| {
        let mut stack = Stack::new(crate::screens::open);
        stack.open(pad_presets::NAME, &vm);
        stack.step(assets, &vm, &keys(&[]));
        stack.press(&format!("{}DPadUp", pad_presets::CALLOUT));
        stack.step(assets, &vm, &keys(&[]));
        stack.step(assets, &vm, &keys(&[]));
        for _ in 0..downs {
            stack.step(assets, &vm, &keys(&[Key::Down]));
            stack.step(assets, &vm, &keys(&[]));
        }
        stack
    };
    let mut stack = open(&mut assets, 0);
    let names = labels(&stack);
    let mut seen = vec![(note(&stack), height(&stack))];
    for _ in 0..4 {
        stack.step(&mut assets, &vm, &keys(&[Key::Down]));
        stack.step(&mut assets, &vm, &keys(&[]));
        seen.push((note(&stack), height(&stack)));
    }
    let picked = |assets: &mut Fake, downs: usize| {
        let mut stack = open(assets, downs);
        stack.step(assets, &vm, &keys(&[Key::Activate]));
        stack.step(assets, &vm, &keys(&[]));
        note(&stack)
    };
    let (wheel, tap) = (picked(&mut assets, 4), picked(&mut assets, 0));
    let hint = "These only work while the power wheel is open.";
    let tall = seen[0].1;
    vec![check(
        "pad_wheel_hint",
        expect(
            &format!(
                "the D-pad's up's rows {names:?}; (panel note, box height) from Tap down {seen:?}; \
                 the In power wheel picker {wheel:?}; the Tap picker {tap:?}"
            ),
            names == ["Tap", "Hold", "With LB", "With LB, hold", "In power wheel"]
                && seen
                    .iter()
                    .all(|(words, high)| words.is_empty() && *high == tall)
                && tall.is_some()
                && wheel.contains(hint)
                && !tap.is_empty()
                && !tap.contains(hint),
        )
        .map(|()| "the hint in the In power wheel row's picker alone, not on the panel".into()),
    )]
}

/// Wherever the controller's screens name the chord modifier, they name
/// the button it is on, by the pad's name for it: with it on LT (Xbox),
/// on L2 (PlayStation, LT moved there) and on L1 (PlayStation, the
/// default LB):
/// - The D-pad's down's callout says "With LT, hold: Free look" for the
///   chord's hold beside its tap.
/// - The D-pad's left's callout says "With LT: Security", and the D-pad's
///   up's line of the power wheel for Next power on the modifier with the
///   D-pad's up held "In power wheel, with LT, hold: Next power".
/// - The D-pad's up's panel names its rows "With LT", "With LT, hold" and
///   "In power wheel, with LT, hold", and the picker of its "With LT,
///   hold" row says so in its heading.
/// - RB's "With LT" picker says the kick, which comes through the block
///   there, is replaced while blocking, and names no LB.
/// - The Bindings list shows Security "With LT:" and Next power "With
///   LT, hold:", before the button's picture.
pub(super) fn modifier_words() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_modifier_words", Err(why))];
    }
    let mut seen = Vec::new();
    let mut wrong = Vec::new();
    for (kind, button, name, other) in [
        ("xbox", "LeftTrigger2", "LT", "LB"),
        ("playstation", "LeftTrigger2", "L2", "L1"),
        ("playstation", "LeftTrigger", "L1", "L2"),
    ] {
        let prefix = if button == "LeftTrigger" {
            "LB+".to_string()
        } else {
            format!("{button}+")
        };
        let mut keys_in: Vec<KeyRow> = rows(&[])
            .into_iter()
            .map(|mut row| {
                if let Some(rest) = row.key.strip_prefix("LB+") {
                    row.key = format!("{prefix}{rest}");
                }
                if row.action == "modifier" || row.action == "block" {
                    row.key = button.to_string();
                }
                row
            })
            .collect();
        set_row(
            &mut keys_in,
            row("security", "Security", &format!("{prefix}DPadLeft")),
        );
        set_row(
            &mut keys_in,
            row("next_power", "Next power", &format!("{prefix}DPadUp:Hold")),
        );
        // The bindings in use, from Default and changed: the Layout tab
        // shows them on Default's page, modified.
        let mut vm = view("");
        vm.pad_base = "default".into();
        vm.pad_kind = kind.into();
        vm.pad_names = [
            ("LeftTrigger", if kind == "xbox" { "LB" } else { "L1" }),
            ("LeftTrigger2", if kind == "xbox" { "LT" } else { "L2" }),
            ("RightTrigger", if kind == "xbox" { "RB" } else { "R1" }),
            ("RightThumb", if kind == "xbox" { "RS" } else { "R3" }),
            ("Start", if kind == "xbox" { "Menu" } else { "Options" }),
        ]
        .map(|(button, name)| (button.to_string(), name.to_string()))
        .to_vec();
        vm.pad_keys = keys_in.clone();
        let texts = |stack: &Stack, tag: &str| -> Vec<(String, String)> {
            stack
                .state_of(tag, &vm)
                .filter(|state| !state.hidden)
                .and_then(|state| state.list)
                .map_or_else(Vec::new, |list| {
                    (list.rows.iter())
                        .map(|row| {
                            (
                                String::from_utf8_lossy(&row.text).into_owned(),
                                String::from_utf8_lossy(row.value.as_deref().unwrap_or(&[]))
                                    .into_owned(),
                            )
                        })
                        .collect()
                })
        };
        // The callouts.
        let callouts = pad_presets::callouts(&keys_in, &vm.pad_presets[0].1, &vm);
        let callout = |button: &str| -> Vec<String> {
            (callouts.iter())
                .filter(|callout| callout.button == button)
                .flat_map(|callout| {
                    callout
                        .alone
                        .iter()
                        .chain(&callout.chorded)
                        .chain(&callout.wheel)
                })
                .map(|segment| String::from_utf8_lossy(&segment.words).into_owned())
                .collect()
        };
        let left = callout("DPadLeft");
        let up = callout("DPadUp");
        let down = callout("DPadDown");
        // The panel, and the picker of its held chord.
        let open = |assets: &mut Fake, callout: &str| {
            let mut stack = Stack::new(crate::screens::open);
            stack.open(pad_presets::NAME, &vm);
            stack.step(assets, &vm, &keys(&[]));
            stack.press(&format!("{}{callout}", pad_presets::CALLOUT));
            stack.step(assets, &vm, &keys(&[]));
            stack.step(assets, &vm, &keys(&[]));
            stack
        };
        let mut stack = open(&mut assets, "DPadUp");
        let labels: Vec<String> = texts(&stack, pad_presets::SLOTS)
            .into_iter()
            .map(|(text, _)| text)
            .collect();
        let held = labels
            .iter()
            .position(|label| label == &format!("With {name}, hold"))
            .unwrap_or(0);
        stack.click_row(pad_presets::SLOTS, held);
        stack.step(&mut assets, &vm, &keys(&[]));
        stack.step(&mut assets, &vm, &keys(&[]));
        let heading: Vec<String> = texts(&stack, pad_presets::HEAD)
            .into_iter()
            .map(|(text, _)| text)
            .collect();
        // RB's chord's picker, its cursor on an action.
        let mut stack = open(&mut assets, "RightTrigger");
        let chorded = texts(&stack, pad_presets::SLOTS)
            .iter()
            .position(|(label, _)| label == &format!("With {name}"))
            .unwrap_or(0);
        stack.click_row(pad_presets::SLOTS, chorded);
        stack.step(&mut assets, &vm, &keys(&[]));
        stack.step(&mut assets, &vm, &keys(&[Key::Down]));
        stack.step(&mut assets, &vm, &keys(&[Key::Down]));
        stack.step(&mut assets, &vm, &keys(&[]));
        let note: String = texts(&stack, pad_presets::NOTE)
            .into_iter()
            .map(|(text, _)| text)
            .collect::<Vec<_>>()
            .join(" ");
        // The Bindings list.
        let mut page = Stack::new(crate::screens::open);
        page.open(pad_menu::BINDINGS, &vm);
        page.step(&mut assets, &vm, &keys(&[]));
        let listed = texts(&page, "LST_EventList");
        let value = |label: &str| {
            (listed.iter())
                .find(|(text, _)| text == label)
                .map(|(_, value)| value.trim().to_string())
        };
        let bound = (value("Security"), value("Next power"));
        let with = format!("With {name}");
        let ok = left.contains(&format!("{with}: Security"))
            && down.contains(&format!("{with}, hold: Free look"))
            && up.contains(&format!("In power wheel, with {name}, hold: Next power"))
            && labels.contains(&with)
            && labels.contains(&format!("{with}, hold"))
            && labels.contains(&format!("In power wheel, with {name}, hold"))
            && heading
                .iter()
                .any(|line| line.contains(&format!("{with}, hold")))
            && note.contains("replaces the kick while blocking")
            && !note.contains(other)
            && !note.contains(&format!(" {name} "))
            && bound == (Some(format!("{with}:")), Some(format!("{with}, hold:")))
            && !(left
                .iter()
                .chain(&up)
                .chain(&down)
                .chain(&labels)
                .chain(&heading))
            .any(|words| {
                words.contains(&format!("With {other}")) || words.contains(&format!("with {other}"))
            });
        seen.push(format!(
            "{kind} {name}: left {left:?}, up {up:?}, down {down:?}, panel {labels:?}, picker {heading:?}, note {note:?}, bindings {bound:?}"
        ));
        if !ok {
            wrong.push(format!("{kind} {name}"));
        }
    }
    vec![check(
        "pad_modifier_words",
        expect(&format!("{seen:?}; wrong {wrong:?}"), wrong.is_empty()).map(|()| {
            "the chord modifier named by its button and the pad's name for it everywhere".into()
        }),
    )]
}

/// The pad's keyboard in the box that renames a saved preset, as in the
/// save's rename box (`save_groups_pad`):
/// - While a pad plays, the pad's Y on a saved preset's page opens the box
///   with the keyboard's keys under it and the focus on the first letter
///   key. The hint bar names X Delete and Y Space.
/// - A opens on a key and types its letter after the preset's name, with
///   the click sound. X takes a letter away and Y types a space. Neither
///   sets anything, opens the delete question or presses a button under
///   the box.
/// - Done keeps the name, once, as OK does, and the focus goes back to
///   Rename on the page.
/// - With the keys playing, no keys stand under the box, the focus starts
///   on OK, and a pad's X and Y do nothing.
pub(super) fn rename_keyboard() -> Vec<Check> {
    use crate::screens::key_mapping::{PAD_PRESET_RENAME, rename_word};
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_preset_rename_keyboard", Err(why))];
    }
    let mut vm = view("custom_1");
    vm.pad_customs = vec![vm.pad_presets[1].1.clone()];
    vm.pad_custom_names = vec!["My duels".into()];
    vm.pad_matched = vec!["custom_1".into()];
    let mut keys_vm = vm.clone();
    keys_vm.pad_playing = false;
    // The Layout tab on My duels, and Y pressed there.
    let open_box = |vm: &ViewModel, assets: &mut Fake| {
        let mut stack = Stack::new(crate::screens::open);
        stack.open(pad_menu::LAYOUT, vm);
        stack.step(assets, vm, &keys(&[]));
        stack.step(assets, vm, &keys(&[]));
        for _ in 0..PAD_PRESETS.len() + 4 {
            if words(&stack, "LBL_NAME", vm) == "My duels" {
                break;
            }
            stack.step(assets, vm, &keys(&[Key::NextPage]));
            stack.step(assets, vm, &keys(&[]));
        }
        stack.step(assets, vm, &keys(&[Key::Second]));
        stack.step(assets, vm, &keys(&[]));
        stack
    };
    let name = |stack: &mut Stack| {
        stack
            .edited("EDITBOX")
            .map(|text| String::from_utf8_lossy(&text).into_owned())
            .unwrap_or_else(String::new)
    };
    let mut stack = open_box(&vm, &mut assets);
    let opened = (
        top(&stack),
        stack.extent_of("BTN_KEY10").is_some(),
        stack.extent_of(crate::keyboard::DONE).is_some(),
        stack.focused().map(str::to_string),
    );
    let hints: Vec<(String, String)> = (stack.hints(&mut assets, &vm).iter())
        .map(|hint| {
            (
                hint.buttons.join("+"),
                String::from_utf8_lossy(&hint.words).into_owned(),
            )
        })
        .collect();
    let mut seen = Vec::new();
    let typed = stack.step(&mut assets, &vm, &keys(&[Key::Activate]));
    let clicked = !typed.sounds.is_empty();
    seen.extend(typed.intents);
    let after_a = name(&mut stack);
    seen.extend(stack.step(&mut assets, &vm, &keys(&[Key::Primary])).intents);
    let after_x = name(&mut stack);
    seen.extend(stack.step(&mut assets, &vm, &keys(&[Key::Second])).intents);
    let after_y = name(&mut stack);
    seen.extend(stack.step(&mut assets, &vm, &keys(&[])).intents);
    let still = top(&stack);
    // Nothing set, opened or closed by A, X and Y.
    let stray: Vec<&Intent> = (seen.iter())
        .filter(|intent| !matches!(intent, Intent::Sound(_)))
        .collect();
    let stray = format!("{stray:?}");
    stack.press(crate::keyboard::DONE);
    let mut done = set(&stack.step(&mut assets, &vm, &keys(&[])).intents);
    // A second press of Done in the box closing renames nothing more.
    stack.press(crate::keyboard::DONE);
    done.extend(set(&stack.step(&mut assets, &vm, &keys(&[])).intents));
    stack.step(&mut assets, &vm, &keys(&[]));
    let closed = (top(&stack), stack.focused().map(str::to_string));
    // The keys playing: no keyboard, the focus on OK, X and Y inert.
    let mut plain = open_box(&keys_vm, &mut assets);
    let plain_opened = (
        top(&plain),
        plain.extent_of("BTN_KEY10").is_some(),
        plain.focused().map(str::to_string),
    );
    let mut plain_seen = plain
        .step(&mut assets, &keys_vm, &keys(&[Key::Primary, Key::Second]))
        .intents;
    plain_seen.extend(plain.step(&mut assets, &keys_vm, &keys(&[])).intents);
    let plain_after = (top(&plain), name(&mut plain));
    let plain_quiet = (plain_seen.iter()).all(|intent| matches!(intent, Intent::Sound(_)));
    let pair = |buttons: &str, words: &str| (buttons.to_string(), words.to_string());
    vec![check(
        "pad_preset_rename_keyboard",
        expect(
            &format!("Y opens the box with the keys, the focus on the first: {opened:?}"),
            opened
                == (
                    pad_presets::RENAME,
                    true,
                    true,
                    Some(crate::keyboard::first_key().to_string()),
                ),
        )
        .and_then(|()| {
            expect(
                &format!("the hints name X Delete and Y Space: {hints:?}"),
                hints.contains(&pair("West", "Delete")) && hints.contains(&pair("North", "Space")),
            )
        })
        .and_then(|()| {
            expect(
                &format!(
                    "A types after the name with a sound ({clicked}), X and Y edit it: \
                     {after_a:?} {after_x:?} {after_y:?}, still {still:?}, nothing else {stray}"
                ),
                clicked
                    && after_a == "My duelsq"
                    && after_x == "My duels"
                    && after_y == "My duels "
                    && still == pad_presets::RENAME
                    && stray == "[]",
            )
        })
        .and_then(|()| {
            expect(
                &format!("Done renames once and gives Rename the focus: {done:?} {closed:?}"),
                done == [(PAD_PRESET_RENAME.to_string(), rename_word(1, "My duels "))]
                    && closed == (pad_presets::NAME, Some("BTN_RENAME".to_string())),
            )
        })
        .and_then(|()| {
            expect(
                &format!(
                    "with the keys playing: {plain_opened:?}, X and Y leave {plain_after:?}, \
                     quiet {plain_quiet}"
                ),
                plain_opened == (pad_presets::RENAME, false, Some("BTN_OK".to_string()))
                    && plain_after == (pad_presets::RENAME, "My duels".to_string())
                    && plain_quiet,
            )
        })
        .map(|()| {
            "the pad's keyboard types into a preset's name; X, Y and Done as elsewhere".into()
        }),
    )]
}

/// A way of asking to delete: the frame's input, after anything it
/// presses itself.
type Ask = fn(&mut Stack) -> crate::input::UiInput;

/// The question before a saved preset is deleted names it by its slot's
/// number: "Are you sure you want to delete custom preset #1?", and with
/// the name the player gave it after the number: `... custom preset #3,
/// "Duel"?`. The pad's X, the Delete key and the Delete button each ask,
/// with No focused, and set nothing. No, Back and the pad's X in the
/// question delete nothing. Yes alone deletes.
pub(super) fn delete_asks() -> Vec<Check> {
    use crate::screens::key_mapping::PAD_PRESET_DELETE;
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_preset_delete_asks", Err(why))];
    }
    let mut vm = view("default");
    vm.pad_customs = vec![slot_rows(&vm, 0), Vec::new(), slot_rows(&vm, 2)];
    vm.pad_custom_names = vec![String::new(), String::new(), "Duel".into()];
    // The presets on the page `title`.
    let on = |title: &str, assets: &mut Fake| {
        let mut stack = Stack::new(crate::screens::open);
        stack.open(pad_presets::NAME, &vm);
        stack.step(assets, &vm, &keys(&[]));
        for _ in 0..PAD_PRESETS.len() + 4 {
            if words(&stack, "LBL_NAME", &vm) == title {
                break;
            }
            stack.step(assets, &vm, &keys(&[Key::NextPage]));
        }
        stack
    };
    let ways: [(&str, Ask); 3] = [
        ("X", |_| keys(&[Key::Primary])),
        ("Delete key", |_| crate::input::UiInput {
            raw: vec!["Delete".to_string()],
            ..keys(&[])
        }),
        ("button", |stack| {
            stack.press("BTN_DELETE");
            keys(&[])
        }),
    ];
    let mut asked = Vec::new();
    let mut deleted = Vec::new();
    for (title, slot) in [("Custom #1", "custom_1"), ("Duel", "custom_3")] {
        for (way, ask) in ways {
            let mut stack = on(title, &mut assets);
            let input = ask(&mut stack);
            let mut set_now = set(&stack.step(&mut assets, &vm, &input).intents);
            set_now.extend(set(&stack.step(&mut assets, &vm, &keys(&[])).intents));
            let question = (
                top(&stack),
                message(&stack, &vm),
                stack.focused().map(str::to_string),
            );
            // No, Back and X in the question.
            let mut kept = set_now;
            for answer in [Key::Primary, Key::Activate] {
                kept.extend(set(&stack.step(&mut assets, &vm, &keys(&[answer])).intents));
                kept.extend(set(&stack.step(&mut assets, &vm, &keys(&[])).intents));
            }
            let after_no = top(&stack);
            let input = ask(&mut stack);
            stack.step(&mut assets, &vm, &input);
            stack.step(&mut assets, &vm, &keys(&[]));
            kept.extend(set(&stack
                .step(&mut assets, &vm, &keys(&[Key::Back]))
                .intents));
            kept.extend(set(&stack.step(&mut assets, &vm, &keys(&[])).intents));
            let after_back = top(&stack);
            // Yes.
            let input = ask(&mut stack);
            stack.step(&mut assets, &vm, &input);
            stack.step(&mut assets, &vm, &keys(&[]));
            stack.press("BTN_OK");
            let yes = set(&stack.step(&mut assets, &vm, &keys(&[])).intents);
            asked.push((title, way, question, after_no, after_back));
            deleted.push((title, way, kept, yes, slot));
        }
    }
    let want = |title: &str| match title {
        "Duel" => "Are you sure you want to delete custom preset #3, \"Duel\"?",
        _ => "Are you sure you want to delete custom preset #1?",
    };
    let wrong: Vec<_> = (asked.iter())
        .filter(|(title, _, (top_, words_, focus), no, back)| {
            *top_ != pad_presets::CONFIRM
                || words_ != want(title)
                || focus.as_deref() != Some("BTN_CANCEL")
                || *no != pad_presets::NAME
                || *back != pad_presets::NAME
        })
        .collect();
    let early: Vec<_> = (deleted.iter())
        .filter(|(_, _, kept, yes, slot)| {
            !kept.is_empty() || *yes != [(PAD_PRESET_DELETE.to_string(), slot.to_string())]
        })
        .collect();
    vec![check(
        "pad_preset_delete_asks",
        expect(
            &format!("every way asks, by number and name, No focused: {wrong:?}"),
            wrong.is_empty(),
        )
        .and_then(|()| {
            expect(
                &format!("nothing deleted before Yes, Yes deletes: {early:?}"),
                early.is_empty(),
            )
        })
        .map(|()| "X, the Delete key and the button ask first, by number and name".into()),
    )]
}

/// The Layout tab's spectating lines ("While spectating: Follow next",
/// `pad_diagram::SPECTATING`) are drawn faint in the words' own colour, as
/// the chord modifier's "With LB:" lines are, and not in the power wheel's
/// lavender (`pad_diagram::WHEEL_COLOUR`), which the wheel's own lines
/// keep, in a wide box and a narrow one.
pub(super) fn spectating_faint() -> Vec<Check> {
    let segment = |words: &str| pad_diagram::Segment {
        words: words.as_bytes().to_vec(),
        accent: false,
        preset: false,
    };
    let callout = Callout {
        button: "DPadRight".into(),
        alone: vec![segment("Swap to next interaction")],
        chorded: vec![segment("With LB: Next feat")],
        wheel: vec![
            segment("In power wheel: Next interaction"),
            segment("While spectating: Follow next"),
        ],
        gun: Vec::new(),
    };
    let tones = pad_diagram::Tones {
        line: [0.2, 0.4, 0.6],
        words: [0.3, 0.6, 0.9],
        dark: [0.0; 3],
    };
    let result = (|| -> Result<String, String> {
        let mut seen = Vec::new();
        for (width, letter) in [(900.0, 6.5), (420.0, 8.0)] {
            let rect = [92.0, 186.0, width, 300.0];
            let measure = &mut Fixed {
                letter,
                line: letter * 2.0,
            };
            let plan = pad_diagram::plan(rect, std::slice::from_ref(&callout), measure);
            let label = (plan.labels.iter())
                .find(|label| label.button == "DPadRight")
                .ok_or("no callout for the D-pad's right")?;
            let inks = pad_diagram::inks(label, false, false, tones);
            let mut colour_of = |starts: &[&str]| -> Result<[f32; 4], String> {
                (label.lines.iter().zip(&inks.pieces))
                    .flat_map(|((_, pieces), inks)| pieces.iter().zip(inks))
                    .find(|(piece, _)| starts.iter().any(|s| piece.words.starts_with(s.as_bytes())))
                    .map(|(piece, ink)| {
                        seen.push(String::from_utf8_lossy(&piece.words).into_owned());
                        ink.colour
                    })
                    .ok_or(format!("in {width} wide, no line starting {starts:?}"))
            };
            let watching = colour_of(&["While spectating", "Spectating"])?;
            let chorded = colour_of(&["With LB"])?;
            let wheel = colour_of(&["In power wheel", "In wheel"])?;
            let lavender = |colour: [f32; 4]| colour[..3] == pad_diagram::WHEEL_COLOUR[..];
            if lavender(watching) {
                return Err(format!(
                    "in {width} wide, the spectating line is the wheel's colour"
                ));
            }
            if watching != chorded {
                return Err(format!(
                    "in {width} wide, the spectating line is {watching:?}, the With LB line {chorded:?}"
                ));
            }
            if !lavender(wheel) {
                return Err(format!("in {width} wide, the wheel's line is {wheel:?}"));
            }
        }
        Ok(format!("lines {seen:?}"))
    })();
    vec![check(
        "pad_spectating_faint",
        result.map(|seen| {
            format!(
                "the spectating line is as faint as the With LB line, not the wheel's lavender, which the wheel's line keeps, in a wide box and a narrow one: {seen}"
            )
        }),
    )]
}

/// Action bar setup's callout words take three steps, the longest that
/// fits: "Action bar setup", then "Action setup" with the drawing's
/// shorter words (`pad_diagram::SHORTHANDS`), then "Bar setup" where even
/// those run into another callout (`pad_diagram::TIGHTEST`).
pub(super) fn bar_setup_words() -> Vec<Check> {
    let callout = Callout {
        button: "Select".into(),
        chorded: vec![pad_diagram::Segment {
            words: b"With LB, hold: Action bar setup".to_vec(),
            accent: false,
            preset: false,
        }],
        ..Callout::default()
    };
    let said =
        |callouts: &[Callout]| String::from_utf8_lossy(&callouts[0].chorded[0].words).into_owned();
    let long = said(std::slice::from_ref(&callout));
    let short = pad_diagram::shortened(std::slice::from_ref(&callout));
    let shortest = pad_diagram::tightened(&short);
    let seen = [long, said(&short), said(&shortest)];
    let ok = seen
        == [
            "With LB, hold: Action bar setup",
            "LB hold: Action setup",
            "LB hold: Bar setup",
        ];
    vec![check(
        "pad_bar_setup_words",
        expect(&format!("the words {seen:?}"), ok)
            .map(|()| "Action bar setup, then Action setup, then Bar setup".into()),
    )]
}

/// `rows` with the action bar's second set as the defaults have it: Second
/// set on LB with RB held, Next feat on LB with RB tapped, and slots 5 to 8
/// on A, B, X and Y with Second set held.
pub(super) fn set_rows(rows: &[KeyRow]) -> Vec<KeyRow> {
    let mut rows = rows.to_vec();
    for new in [
        row("next_feat", "Next feat attack", "LB+RightTrigger"),
        row("second_set", "Second set", "LB+RightTrigger:Hold"),
        row("bar_5", "Action bar slot 5", "SecondSet+South"),
        row("bar_6", "Action bar slot 6", "SecondSet+East"),
        row("bar_7", "Action bar slot 7", "SecondSet+West"),
        row("bar_8", "Action bar slot 8", "SecondSet+North"),
    ] {
        set_row(&mut rows, new);
    }
    rows
}

/// The Layout tab's callouts of the action bar's second set
/// (`pad_presets::set_lines`), with it bound as by default:
/// - RB's: "Kick", "Hold: Power wheel", then "With LB: Next feat" and
///   "With LB, keep held: Action bar 5-8".
/// - Each face button's chord modifier lines end with its slot, "With LB +
///   RB: Action bar slot 5" (A) to 8 (Y), which the drawing shortens to
///   "LB+RB: Slot 5" where it is short of room.
/// - With Second set unbound, no face button has such a line.
///
/// - None of those lines is cut short at 800x600 or 1920x1080, in any
///   built-in preset or pad's drawing (the rest of the fit is
///   `pad_diagram_plan`'s).
pub(super) fn set_callouts() -> Vec<Check> {
    let vm = view("default");
    let rows = set_rows(&vm.pad_keys);
    let callouts = pad_presets::callouts(&rows, &rows, &vm);
    let lines = |button: &str| {
        (callouts.iter())
            .find(|callout| callout.button == button)
            .map(|callout| {
                let words = |segments: &[pad_diagram::Segment]| -> Vec<String> {
                    (segments.iter())
                        .map(|segment| fmt_odyssey::code_page(&segment.words))
                        .collect()
                };
                (words(&callout.alone), words(&callout.chorded))
            })
    };
    let strings = |words: &[&str]| {
        words
            .iter()
            .map(|word| word.to_string())
            .collect::<Vec<_>>()
    };
    let rb = lines("RightTrigger");
    let faces =
        ["South", "East", "West", "North"].map(|face| lines(face).map(|(_, chorded)| chorded));
    let short = pad_diagram::shortened(&callouts);
    let short_a = (short.iter())
        .find(|callout| callout.button == "South")
        .and_then(|callout| callout.chorded.last())
        .map(|segment| fmt_odyssey::code_page(&segment.words));
    let mut unset = rows.clone();
    set_row(&mut unset, row("second_set", "Second set", ""));
    let unset_lines = pad_presets::callouts(&unset, &unset, &vm);
    let none_unset = !(unset_lines.iter())
        .flat_map(|callout| &callout.chorded)
        .any(|segment| fmt_odyssey::code_page(&segment.words).contains("Action bar slot"));
    // None of RB's and the face buttons' lines cut short ("...") on the
    // Layout page at 800x600 and 1920x1080 (`PAD_DIAGRAM`'s boxes), for
    // every built-in preset and pad.
    let mut cut = Vec::new();
    for (name, keys) in &vm.pad_presets {
        let preset = pad_presets::callouts(keys, &vm.pad_presets[0].1, &vm);
        for (width, height) in [(617.0, 242.0), (1480.0, 525.0)] {
            for kind in crate::icons::Kind::ALL {
                let rect = [92.0, 186.0, width, height];
                let mut measure = Fixed {
                    letter: 10.0,
                    line: 17.0,
                };
                let plan = pad_diagram::plan_kind(rect, &preset, kind, &mut measure);
                for label in (plan.labels.iter()).filter(|label| {
                    ["RightTrigger", "South", "East", "West", "North"].contains(&label.button)
                }) {
                    for (_, pieces) in &label.lines {
                        let words: Vec<u8> = (pieces.iter())
                            .flat_map(|piece| piece.words.iter().copied())
                            .collect();
                        let words = fmt_odyssey::code_page(&words);
                        if words.contains("...") {
                            cut.push(format!("{} {name} {width}x{height}: {words}", kind.key()));
                        }
                    }
                }
            }
        }
    }
    let ok =
        rb == Some((
            strings(&["Kick", "Hold: Power wheel"]),
            strings(&["With LB: Next feat", "With LB, keep held: Action bar 5-8"]),
        )) && faces.iter().enumerate().all(|(at, chorded)| {
            chorded
                .as_ref()
                .and_then(|lines| lines.last())
                .map(String::as_str)
                == Some(&*format!("With LB + RB: Action bar slot {}", at + 5))
        }) && short_a.as_deref() == Some("LB+RB: Slot 5")
            && none_unset
            && cut.is_empty();
    vec![check(
        "pad_set_callouts",
        expect(
            &format!("RB {rb:?}; the faces' chord lines {faces:?}; A's shortened {short_a:?}; none with Second set unbound {none_unset}; cut {cut:?}"),
            ok,
        )
        .map(|()| "RB names Next feat and the second set, and each face button its slot".into()),
    )]
}

/// The Layout and Bindings tabs link to each other
/// (`pad_menu::SHOW_LINKS`): RB (or a right click on the row) on the
/// Layout tab's panel, picker or focused callout opens the Bindings tab
/// with its cursor on that action's row, and LB on a row of the Bindings
/// list opens the Layout tab with the focus on the callout of the action's
/// button, each bumper's hint saying so. A row of no binding hints Tabs,
/// and LB only steps to the Layout tab.
pub(super) fn show_links() -> Vec<Check> {
    const NAME: &str = "pad_show_links";
    if !pad_menu::SHOW_LINKS {
        return vec![check(NAME, Ok("links off".into()))];
    }
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check(NAME, Err(why))];
    }
    let (rb, lb) = (keys(&[Key::NextTab]), keys(&[Key::PrevTab]));
    let steps = |stack: &mut Stack, assets: &mut Fake, vm: &ViewModel, n: usize| {
        for _ in 0..n {
            stack.step(assets, vm, &keys(&[]));
        }
    };
    // The label of the Bindings list's cursor row.
    let bindings_row = |stack: &Stack, vm: &ViewModel| {
        let at = stack
            .list_at("LST_EventList")
            .map_or(usize::MAX, |(_, row)| row);
        stack
            .state_of("LST_EventList", vm)
            .and_then(|state| state.list)
            .and_then(|list| list.rows.get(at).cloned())
            .map_or_else(String::new, |row| {
                String::from_utf8_lossy(&row.text).into_owned()
            })
    };
    let hinted = |stack: &Stack, assets: &mut Fake, vm: &ViewModel, button: &str, words: &str| {
        (stack.hints(assets, vm).iter())
            .any(|hint| hint.buttons == [button] && hint.words == words.as_bytes())
    };
    const RB: &str = "RightTrigger";
    const LB: &str = "LeftTrigger";
    let mut vm = view("default");
    // Jump bound to nothing, for the Bindings row of no binding.
    for row in &mut vm.pad_keys {
        if row.action == "jump" {
            row.key = "none".into();
        }
    }
    let mut findings = Vec::new();
    // The panel of RB: its first row, Tap, is Kick.
    let mut stack = Stack::new(crate::screens::open);
    stack.open(pad_presets::NAME, &vm);
    steps(&mut stack, &mut assets, &vm, 1);
    stack.press("BTN_PAD_RightTrigger");
    steps(&mut stack, &mut assets, &vm, 2);
    if !hinted(&stack, &mut assets, &vm, RB, pad_menu::SHOW_IN_BINDINGS) {
        findings.push("the panel does not hint RB Show in Bindings".to_string());
    }
    stack.step(&mut assets, &vm, &rb);
    steps(&mut stack, &mut assets, &vm, 3);
    let (screen, row) = (top(&stack), bindings_row(&stack, &vm));
    if screen != pad_menu::BINDINGS || !row.starts_with("Kick") {
        findings.push(format!("the panel's Kick showed {screen} on {row:?}"));
    }
    if stack.focused() != Some("LST_EventList") {
        findings.push(format!(
            "Bindings opened with the focus on {:?}",
            stack.focused()
        ));
    }
    // From that row back: the Layout tab with RB's callout focused.
    if !hinted(&stack, &mut assets, &vm, LB, pad_menu::SHOW_ON_LAYOUT) {
        findings.push("the Bindings row does not hint LB Show on Layout".to_string());
    }
    stack.step(&mut assets, &vm, &lb);
    steps(&mut stack, &mut assets, &vm, 3);
    let back = (top(&stack), stack.focused().map(str::to_string));
    if back != (pad_presets::NAME, Some("BTN_PAD_RightTrigger".to_string())) {
        findings.push(format!("Kick's row showed {back:?}"));
    }
    // The page's focused callout: RB shows its button's first action.
    if !hinted(&stack, &mut assets, &vm, RB, pad_menu::SHOW_IN_BINDINGS)
        || (stack.hints(&mut assets, &vm).iter()).any(|hint| hint.buttons.contains(&LB))
    {
        findings.push("the focused callout does not hint RB Show in Bindings alone".to_string());
    }
    stack.step(&mut assets, &vm, &rb);
    steps(&mut stack, &mut assets, &vm, 3);
    let (screen, row) = (top(&stack), bindings_row(&stack, &vm));
    if screen != pad_menu::BINDINGS || !row.starts_with("Kick") {
        findings.push(format!("RB's callout showed {screen} on {row:?}"));
    }
    stack.step(&mut assets, &vm, &lb);
    steps(&mut stack, &mut assets, &vm, 3);
    // The picker: the action under its cursor.
    stack.press("BTN_PAD_RightTrigger");
    steps(&mut stack, &mut assets, &vm, 2);
    stack.click_row(pad_presets::SLOTS, 0);
    steps(&mut stack, &mut assets, &vm, 2);
    if !hinted(&stack, &mut assets, &vm, RB, pad_menu::SHOW_IN_BINDINGS) {
        findings.push("the picker does not hint RB Show in Bindings".to_string());
    }
    let picked = stack
        .list_at(pad_presets::PICKS)
        .and_then(|(_, at)| {
            let list = stack.state_of(pad_presets::PICKS, &vm)?.list?;
            Some(String::from_utf8_lossy(&list.rows.get(at)?.text).into_owned())
        })
        .unwrap_or(String::new());
    stack.step(&mut assets, &vm, &rb);
    steps(&mut stack, &mut assets, &vm, 3);
    let (screen, row) = (top(&stack), bindings_row(&stack, &vm));
    if screen != pad_menu::BINDINGS || picked.is_empty() || !row.starts_with(&picked) {
        findings.push(format!(
            "the picker's {picked:?} showed {screen} on {row:?}"
        ));
    }
    // A row of no binding: LB hints Tabs and only steps to the Layout tab.
    let mut unbound = Stack::new(crate::screens::open);
    unbound.open(&format!("{}:jump", pad_menu::BINDINGS), &vm);
    steps(&mut unbound, &mut assets, &vm, 3);
    let row = bindings_row(&unbound, &vm);
    if !row.starts_with("Jump")
        || hinted(&unbound, &mut assets, &vm, LB, pad_menu::SHOW_ON_LAYOUT)
        || !(unbound.hints(&mut assets, &vm).iter())
            .any(|hint| hint.buttons == [LB, RB] && hint.words == crate::strings::TABS.as_bytes())
    {
        findings.push(format!(
            "Jump unbound: on {row:?}, the bumpers do not hint Tabs alone"
        ));
    }
    unbound.step(&mut assets, &vm, &lb);
    steps(&mut unbound, &mut assets, &vm, 3);
    let lit = unbound
        .focused()
        .is_some_and(|tag| tag.starts_with("BTN_PAD_"));
    if top(&unbound) != pad_presets::NAME || lit {
        findings.push(format!(
            "Jump unbound's LB showed {} focused on {:?}",
            top(&unbound),
            unbound.focused()
        ));
    }
    // A slot of the second set (LB and RB held with A) lights A's callout,
    // where it shows ("LB+RB: Slot 5").
    let set_vm = ViewModel {
        pad_keys: set_rows(&vm.pad_keys),
        ..vm.clone()
    };
    let mut second = Stack::new(crate::screens::open);
    second.open(&format!("{}:bar_5", pad_menu::BINDINGS), &set_vm);
    steps(&mut second, &mut assets, &set_vm, 3);
    second.step(&mut assets, &set_vm, &lb);
    steps(&mut second, &mut assets, &set_vm, 3);
    if (top(&second), second.focused()) != (pad_presets::NAME, Some("BTN_PAD_South")) {
        findings.push(format!(
            "slot 5's LB showed {} focused on {:?}",
            top(&second),
            second.focused()
        ));
    }
    // The mouse's right click on a Bindings row.
    let mut clicked = Stack::new(crate::screens::open);
    clicked.open(pad_menu::BINDINGS, &vm);
    steps(&mut clicked, &mut assets, &vm, 2);
    // Down the list from its middle, past any heading, to a row bound.
    let middle = clicked.middle_of("LST_EventList", (800.0, 600.0));
    for down in 0..12 {
        let right = UiInput {
            pointer: middle.map(|[x, y]| [x, y + down as f32 * 6.0]),
            moved: true,
            raw: vec!["MouseRight".into()],
            ..keys(&[])
        };
        clicked.step(&mut assets, &vm, &right);
        steps(&mut clicked, &mut assets, &vm, 3);
        if top(&clicked) != pad_menu::BINDINGS {
            break;
        }
    }
    let lit = clicked
        .focused()
        .is_some_and(|tag| tag.starts_with("BTN_PAD_"));
    if top(&clicked) != pad_presets::NAME || !lit {
        findings.push(format!(
            "a right click showed {} focused on {:?}",
            top(&clicked),
            clicked.focused()
        ));
    }
    // And on a row of RB's panel, up from its middle to one bound.
    clicked.press("BTN_PAD_RightTrigger");
    steps(&mut clicked, &mut assets, &vm, 2);
    let open = clicked
        .state_of(pad_presets::SLOTS, &vm)
        .is_some_and(|state| !state.hidden);
    let middle = clicked.middle_of(pad_presets::SLOTS, (800.0, 600.0));
    for up in 0..8 {
        let right = UiInput {
            pointer: middle.map(|[x, y]| [x, y - up as f32 * 6.0]),
            moved: true,
            raw: vec!["MouseRight".into()],
            ..keys(&[])
        };
        clicked.step(&mut assets, &vm, &right);
        steps(&mut clicked, &mut assets, &vm, 3);
        if top(&clicked) != pad_presets::NAME {
            break;
        }
    }
    if top(&clicked) != pad_menu::BINDINGS {
        findings.push(format!(
            "a right click on the panel (open: {open}) showed {}",
            top(&clicked)
        ));
    }
    let result = if findings.is_empty() {
        Ok("both ways, by the bumpers and the mouse; unbound only steps".into())
    } else {
        Err(findings.join("; "))
    };
    vec![check(NAME, result)]
}
