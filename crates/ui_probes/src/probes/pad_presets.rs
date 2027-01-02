//! The controller presets: the key mapping's Presets row, the presets
//! screen it opens (`screens::pad_presets`), and the drawing of the
//! controller with its callouts (`components::pad_diagram`).

use fmt_odyssey::gui::{Control, Gui, Kind};

use super::menus::{keys, root};
use super::paint::{Fake, button};
use super::{Check, check, expect};
use crate::components::pad_diagram::{self, Callout, Measure, Side};
use crate::components::pad_words;
use crate::input::{Key, UiInput};
use crate::intent::Intent;
use crate::screen::Stack;
use crate::screens::key_mapping::{PAD_CUSTOM_MAX, PAD_PRESETS};
use crate::screens::{pad_menu, pad_presets, question};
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
    let vm = ViewModel {
        pad_playing: false,
        ..vm
    };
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
                    "LT Block".to_string(),
                    None,
                    true,
                    String::new(),
                ))
                && rows.get(1).map(|row| (row.0.as_str(), row.2)) == Some(("Chords", true))
                && rows.get(2).map(|row| row.0.as_str()) == Some("Chord modifier")
                && rows.iter().all(|row| !row.0.contains("Preset #")),
        )
        .and_then(|()| {
            expect(
                &format!("Custom while the bindings match none: {:?}", custom.first()),
                custom
                    .first()
                    .is_some_and(|row| row.0.starts_with("Custom bindings")),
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
                    && full_rows.iter().all(|row| !row.0.contains("Preset #")),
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
/// - It opens on the preset in use, and on the Custom bindings while the
///   bindings match none, with the focus on Apply.
/// - The pages are the built-in presets and the first empty slot alone
///   (`key_mapping::PAD_CUSTOM_MAX`). The triggers and the arrows step on
///   and back, round the ends. Left and Right only move the focus.
///   Stepping sets nothing, and asks nothing.
/// - Activate on Apply sets the preset shown, and the screen stays open.
///   Back closes it and sets nothing.
/// - On the Custom bindings' page the first button is Save as new preset,
///   which saves them into the first empty slot at once.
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
    // Six steps on, past the empty slot and the first built-in preset, go
    // round twice.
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
    // Back past the slot and the preset in use, round twice.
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
    // Save as new preset, the first button of the Custom bindings' page.
    let mut stack = open(&own, &mut assets);
    let first_button = words(&stack, "BTN_APPLY", &own);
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
                        "Preset #1 (empty)",
                        "Default",
                        "LT Block",
                        "Preset #1 (empty)",
                        "Default",
                        "LT Block",
                    ]
                    && not_in_use,
            )
        })
        .and_then(|()| {
            expect(
                &format!("steps back and round: {back:?}, the arrows {arrow_on:?} {arrow_back:?}"),
                back == ["Default", "Preset #1 (empty)"]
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
                own_first == "Custom bindings"
                    && asked.is_empty()
                    && asking == (pad_presets::NAME, "Default".to_string()),
            )
        })
        .and_then(|()| {
            expect(
                &format!("the Custom bindings' {first_button:?} sets {saved:?}, then {after_save:?}"),
                first_button == "Save as new preset"
                    && saved == vec![("pad.preset_save".to_string(), "custom_1".to_string())]
                    && after_save == pad_presets::NAME,
            )
        })
        .map(|()| {
            "opens on the preset in use; arrows, keys and bumpers step and wrap; Apply sets, Back does not; a step asks nothing, and the Custom bindings save into the first empty slot".into()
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
        pair("Block", "Chord modifier (LB)"),
        pair("Menu", "With LB: Quick save"),
        pair("Previous interaction", ""),
        pair(
            "Saber style",
            "With LB: Low ready or holster / With LB, hold: Free look",
        ),
        pair("Lock on", ""),
        pair("", "None"),
        pair("+Block", ""),
        // LB is the chord modifier alone: its heading, as large as the
        // others'.
        pair("Chord modifier (LB)", ""),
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
///   drawing has the one or the other, never both of one pair. With its words
///   under their own size it has the longer of all or the shorter of all:
///   only a drawing at that size shortens some alone, to stay there
///   (`full_size`).
/// - The power wheel's lines, for the D-pad's callouts with their default
///   wheel lines, all start "Power wheel:" or all "In wheel:", never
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
            // D-pad's, X's and B's callouts get the wheel's lines they
            // have by default.
            for callout in &mut callouts {
                let wheel = match callout.button.as_str() {
                    "DPadUp" | "West" => "Power wheel: Previous power",
                    "DPadDown" | "East" => "Power wheel: Next power",
                    "DPadLeft" => "Power wheel: Previous interaction",
                    "DPadRight" => "Power wheel: Next interaction",
                    "North" => "Power wheel: Switch leader",
                    "Select" => "Power wheel: Cancel",
                    _ => continue,
                };
                if callout.wheel.is_empty() {
                    callout.wheel = vec![pad_diagram::Segment {
                        shorter: Vec::new(),
                        slot: Vec::new(),
                        words: wheel.as_bytes().to_vec(),
                        accent: false,
                        preset: false,
                    }];
                }
            }
            callouts
        };
        // What a button does with a gun comes before its power wheel's lines.
        let mut armed = callouts_of(0);
        for callout in &mut armed {
            callout.gun = vec![pad_diagram::Segment {
                words: b"Guns: Aim".to_vec(),
                ..Default::default()
            }];
        }
        let measure = &mut Fixed {
            letter: 10.0,
            line: 17.0,
        };
        let plan = pad_diagram::plan([92.0, 186.0, 1480.0, 525.0], &armed, measure);
        let mut ordered = 0;
        for label in &plan.labels {
            let pieces = || label.lines.iter().flat_map(|(_, pieces)| pieces);
            let gun = pieces().position(|piece| piece.gun);
            if let Some(wheel) = pieces().position(|piece| piece.wheel) {
                if gun.is_none_or(|gun| gun > wheel) {
                    return Err("the power wheel's line stands before the guns'".to_string());
                }
                ordered += 1;
            }
        }
        // The left stick's leader is one slant, level into its icon, in every preset,
        // however many lines the callouts over it have, on the pads that have
        // the stick above the D-pad.
        // So is the shape of the Nintendo pad's D-pad right, its corner cut.
        let mut corners = std::collections::BTreeSet::new();
        for kind in [crate::icons::Kind::Xbox, crate::icons::Kind::Nintendo] {
            for index in 0..vm.pad_presets.len() {
                for lines in [0, 2, 3, 4] {
                    let mut callouts = callouts_of(index);
                    for callout in &mut callouts {
                        if lines > 0 && callout.button == "Select" {
                            callout.chorded.truncate(lines - 1);
                        }
                    }
                    let rect = [92.0, 186.0, 1480.0, 525.0];
                    let measure = &mut Fixed {
                        letter: 10.0,
                        line: 17.0,
                    };
                    let plan = pad_diagram::plan_kind(rect, &callouts, kind, measure);
                    let of = |button: &str| {
                        (plan.labels.iter())
                            .find(|label| label.button == button)
                            .map(|label| label.leader.clone())
                    };
                    if kind == crate::icons::Kind::Nintendo {
                        corners.insert(of("DPadRight").map_or(0, |leader| leader.len()));
                    }
                    let leader = of("LeftThumb");
                    if leader.as_ref().is_none_or(|leader| leader.len() > 3) {
                        return Err(format!(
                            "{} preset {index}, {lines}: the left stick's leader bends: {leader:?}",
                            kind.key()
                        ));
                    }
                }
            }
        }
        if corners.len() != 1 || corners.first().is_none_or(|count| *count < 5) {
            return Err(format!(
                "nintendo's D-pad right turns otherwise by preset: {corners:?}"
            ));
        }
        // No leader passes its words' level and turns back to it, on any pad.
        let mut bent = std::collections::BTreeSet::new();
        for kind in crate::icons::Kind::ALL {
            for index in 0..vm.pad_presets.len() {
                for (rect, letter) in [
                    ([92.0, 186.0, 1480.0, 525.0], 10.0),
                    ([92.0, 186.0, 988.0, 366.0], 7.0),
                ] {
                    let measure = &mut Fixed {
                        letter,
                        line: letter * 1.7,
                    };
                    let plan = pad_diagram::plan_kind(rect, &callouts_of(index), kind, measure);
                    for label in &plan.labels {
                        // The long slants run level into their icons.
                        let level = matches!(label.leader.as_slice(), [.., one, two]
                            if (one[1] - two[1]).abs() < 0.5);
                        let long = ["LeftThumb", "RightThumb", "DPadRight", "West"];
                        if pad_diagram::doubles_back(&label.leader)
                            || (long.contains(&label.button) && !level)
                        {
                            bent.insert(format!(
                                "{} {index} {} {}: {:?}",
                                kind.key(),
                                rect[2],
                                label.button,
                                label.leader
                            ));
                        }
                    }
                }
            }
        }
        if !bent.is_empty() {
            return Err(format!(
                "leaders that turn back, or slant into their icons: {bent:?}"
            ));
        }
        if ordered < 6 {
            return Err(format!(
                "{ordered} callouts with both a gun's line and the wheel's"
            ));
        }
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
                    // Never one's longer and shorter words on one drawing, nor,
                    // under their own size, any longer beside any shorter.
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
                    let mixed = pad_words::SHORTHANDS.iter().any(|name| has(name.words))
                        && pad_words::SHORTHANDS.iter().any(|name| has(name.shorter));
                    let both = pad_words::SHORTHANDS
                        .iter()
                        .any(|name| has(name.words) && has(name.shorter));
                    if both || (mixed && plan.size < 0.999) {
                        return Err(format!("{at}: longer and shorter words mixed: {words:?}"));
                    }
                    // Each line of the wheel's: whether it has the longer words.
                    let starts: Vec<Option<bool>> = (plan.labels.iter())
                        .flat_map(|label| &label.lines)
                        .flat_map(|(_, pieces)| pieces)
                        .filter(|piece| piece.wheel && piece.words.len() > 3)
                        .map(|piece| {
                            if piece.words.starts_with(b"Power wheel: ") {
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
                shorter: Vec::new(),
                slot: Vec::new(),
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
        // With D-pad down's hold as the game ships it ("Saber style or
        // pistol grip"), whose words are the widest a shorter form is made
        // for: the probes' preset has the older "Saber style".
        let mut narrow_callouts = callouts_of(0);
        // Without the power wheel's lines of Select and North, whose height
        // leaves the taps and holds alone in these boxes, with no words to shorten.
        for callout in &mut narrow_callouts {
            if matches!(callout.button.as_str(), "Select" | "North") {
                callout.wheel.clear();
            }
        }
        if let Some(down) = narrow_callouts
            .iter_mut()
            .find(|callout| callout.button == "DPadDown")
        {
            down.alone.push(pad_diagram::Segment {
                shorter: Vec::new(),
                slot: Vec::new(),
                words: b"Hold: Saber style or pistol grip".to_vec(),
                accent: false,
                preset: false,
            });
        }
        for width in (360..=900).step_by(20) {
            for letter in [6.5, 8.0, 10.0] {
                let rect = [92.0, 186.0, width as f32, 300.0];
                let measure = &mut Fixed {
                    letter,
                    line: letter * 2.0,
                };
                let plan = pad_diagram::plan(rect, &narrow_callouts, measure);
                // The power wheel's words have no shorter form ("Power wheel"),
                // so every word that has one (`SHORTHANDS`, the D-pad's names
                // aside, which the game's words keep) stands for them: each
                // piece with them, whether in the shorter words.
                let shorthands =
                    &pad_words::SHORTHANDS[..pad_words::SHORTHANDS.len() - pad_words::DPAD_NAMES];
                let starts: Vec<bool> = (plan.labels.iter())
                    .flat_map(|label| &label.lines)
                    .flat_map(|(_, pieces)| pieces)
                    .filter_map(|piece| {
                        let words = String::from_utf8_lossy(&piece.words);
                        if shorthands.iter().any(|name| words.contains(name.shorter)) {
                            Some(true)
                        } else if shorthands.iter().any(|name| words.contains(name.words)) {
                            Some(false)
                        } else {
                            None
                        }
                    })
                    .collect();
                let mixed = starts.contains(&true) && starts.contains(&false);
                if mixed && plan.size < 0.999 {
                    return Err(format!(
                        "in {width}x300, letters {letter}, the longer and shorter words mixed {starts:?}"
                    ));
                }
                if starts.first() == Some(&true) {
                    narrow.push(width);
                    short += 1;
                }
            }
        }
        if narrow.is_empty() {
            return Err("the words never shortened, in any box".to_string());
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
/// - After the built-in presets come the saved ones, then the first empty
///   slot alone. With the Custom bindings in use their page comes first.
///   An empty slot says so after its name, draws the controller faintly
///   with no callouts, and its button says Save current bindings here,
///   which sets `pad.preset_save` for that slot at once, as it replaces
///   nothing, and leaves the presets open.
/// - A saved preset has its slot's page. Apply sets it as it sets a
///   built-in one, at once, also over Custom bindings, which are kept.
/// - A saved preset's page has a Delete button, which the Delete key
///   presses too; the pad's X renames (`pad_rename`). Delete asks first.
///   Yes sets `pad.preset_delete` to the preset. No sets nothing.
/// - A built-in preset's page and an empty slot's have no Delete button,
///   and X and the Delete key do nothing there.
/// - The hint bar names Y Presets on every page, X Rename on a saved
///   preset's page alone, A Save current bindings here on an empty slot,
///   B Back and the bumpers Tabs.
/// - With ten saved (`key_mapping::PAD_CUSTOM_MAX`) no slot is empty.
/// - The Bindings tab's first row names a saved preset the bindings match.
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
    // Nothing saved, the player's own bindings: the empty slot, last.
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
    let save = set(&stack
        .step(&mut assets, &own, &keys(&[Key::Activate]))
        .intents);
    stack.step(&mut assets, &own, &keys(&[]));
    let after_save = (top(&stack), stack.focused().map(str::to_string));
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
    // The pad's X renames.
    let mut stack = open(&two, &mut assets);
    stack.step(&mut assets, &two, &keys(&[Key::Primary]));
    stack.step(&mut assets, &two, &keys(&[]));
    let x_opens = top(&stack);
    // Delete by the Delete key, refused, then by the button, agreed to.
    let mut stack = open(&two, &mut assets);
    let ask_delete = set(&stack.step(&mut assets, &two, &delete_key()).intents);
    stack.step(&mut assets, &two, &keys(&[]));
    let asking_delete = (top(&stack), stack.focused().map(str::to_string));
    let refused = set(&stack
        .step(&mut assets, &two, &keys(&[Key::Activate]))
        .intents);
    stack.step(&mut assets, &two, &keys(&[]));
    let after_no = (top(&stack), stack.focused().map(str::to_string));
    stack.press("BTN_DELETE");
    stack.step(&mut assets, &two, &keys(&[]));
    stack.step(&mut assets, &two, &keys(&[]));
    let asking_again = top(&stack);
    stack.press("BTN_OK");
    let delete = set(&stack.step(&mut assets, &two, &keys(&[])).intents);
    let after_delete = top(&stack);
    // The second gone, the preset in use: its bindings stay, and are the
    // Custom bindings now, whose page shows.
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
    // A saved preset applied over the Custom bindings: at once (they are
    // kept aside, `pad_live_edits`).
    let mut own_two = saved(2, "");
    own_two.pad_keys = own.pad_keys.clone();
    let mut stack = open(&own_two, &mut assets);
    for _ in 0..=PAD_PRESETS.len() {
        stack.step(&mut assets, &own_two, &keys(&[Key::NextPage]));
    }
    let own_on = words(&stack, "LBL_NAME", &own_two);
    let own_apply = set(&stack
        .step(&mut assets, &own_two, &keys(&[Key::Activate]))
        .intents);
    stack.step(&mut assets, &own_two, &keys(&[]));
    let own_after = top(&stack);
    // Four saved, and the most.
    let four = names(&saved(4, "default"), &mut assets);
    let most = names(&saved(PAD_CUSTOM_MAX, "default"), &mut assets);
    let setting = |key: &str, value: &str| vec![(key.to_string(), value.to_string())];
    let no_focus = Some("BTN_CANCEL".to_string());
    vec![check(
        "pad_presets_custom",
        expect(
            &format!("the Custom bindings, the built-in presets, then one empty slot: {none_saved:?}"),
            none_saved == ["Custom bindings", "Default", "LT Block", "Preset #1 (empty)"],
        )
        .and_then(|()| {
            expect(
                &format!(
                    "an empty slot: {empty:?}, drawn bare and faint {empty_bare}, no callouts' buttons {no_callouts}, X and Delete {nothing:?} {no_delete_here}"
                ),
                empty
                    == (
                        "Preset #1 (empty)".to_string(),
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
                &format!("Save sets {save:?}, then {after_save:?}"),
                save == setting("pad.preset_save", "custom_1") && after_save.0 == pad_presets::NAME,
            )
        })
        .and_then(|()| {
            expect(
                &format!("two saved: {two_saved:?}, opens on {opens_on:?}, the row {row:?}"),
                two_saved
                    == ["Preset #2", "Preset #3 (empty)", "Default", "LT Block", "Preset #1"]
                    && opens_on == ("Preset #2".to_string(), true, true)
                    && row.as_deref() == Some("Preset #2"),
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
                    "X opens {x_opens:?}; the Delete key asks {ask_delete:?} {asking_delete:?}, No {refused:?} {after_no:?}, the button asks {asking_again:?}, Yes {delete:?} {after_delete:?}, then on {moved_to:?}"
                ),
                x_opens == pad_presets::RENAME
                    && ask_delete.is_empty()
                    && asking_delete == (pad_presets::CONFIRM, no_focus)
                    && refused.is_empty()
                    && after_no.0 == pad_presets::NAME
                    && asking_again == pad_presets::CONFIRM
                    && delete == setting("pad.preset_delete", "custom_2")
                    && after_delete == pad_presets::NAME
                    && moved_to == "Custom bindings",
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
                &format!("over the Custom bindings on {own_on:?}: Apply sets {own_apply:?}, then {own_after:?}"),
                own_on == "Preset #1"
                    && own_apply == setting("pad.preset", "custom_1")
                    && own_after == pad_presets::NAME,
            )
        })
        .and_then(|()| {
            let has = |hints: &[String], hint: &str| hints.iter().any(|shown| shown == hint);
            expect(
                &format!(
                    "the hints by page: built-in {built_in_hints:?}, saved {saved_hints:?}, empty {empty_hints:?}"
                ),
                [&built_in_hints, &saved_hints, &empty_hints].iter().all(|hints| {
                    has(hints, "Select: Presets") && !hints.iter().any(|hint| hint.starts_with("North")) && has(hints, "East: Back") && has(hints, TABS_HINT)
                })
                    && has(&saved_hints, "West: Rename")
                    && !has(&built_in_hints, "West: Rename")
                    && !(saved_hints.iter().chain(&built_in_hints)).any(|hint| hint.contains("Delete"))
                    && has(&empty_hints, "South: Save current bindings here"),
            )
        })
        .and_then(|()| {
            expect(
                &format!("four saved {four:?}; ten {most:?}"),
                four.len() == PAD_PRESETS.len() + 5
                    && four.last().map(String::as_str) == Some("Preset #5 (empty)")
                    && most.len() == PAD_PRESETS.len() + PAD_CUSTOM_MAX
                    && !most.iter().any(|name| name.contains("(empty)")),
            )
        })
        .map(|()| {
            "the saved presets and one empty slot; an empty one saves the bindings in use; saved presets apply at once and delete asked first; no Delete on built-ins".into()
        }),
    )]
}

/// The controller type (`pad.kind`) is the Settings tab's alone: on the
/// Layout page the pad's Select sets nothing, no hint names the type,
/// and the page has no button for it, with a pad playing or the keys.
/// Every type's words keep shorter ones for the Settings tab's narrow
/// row, the shortest no longer than a narrow row holds (800x600).
pub(super) fn controller_type() -> Vec<Check> {
    use crate::screens::options::{PAD_TYPE, PAD_TYPES};
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_controller_type", Err(why))];
    }
    let select = || crate::input::UiInput {
        raw: vec!["Pad:Select".to_string()],
        ..keys(&[])
    };
    let mut seen = Vec::new();
    let mut ok = true;
    for playing in [true, false] {
        let mut vm = view("default");
        vm.pad_playing = playing;
        let mut stack = Stack::new(crate::screens::open);
        stack.open(pad_presets::NAME, &vm);
        stack.step(&mut assets, &vm, &keys(&[]));
        let sets = set(&stack.step(&mut assets, &vm, &select()).intents);
        let named = (stack.hints(&mut assets, &vm).iter())
            .chain(stack.key_hints(&vm).iter())
            .any(|hint| String::from_utf8_lossy(&hint.words).contains("Controller Type"));
        let button = stack
            .state_of("BTN_PADTYPE", &vm)
            .is_some_and(|state| !state.hidden);
        let good = sets.iter().all(|(key, _)| key != PAD_TYPE) && !named && !button;
        ok &= good;
        seen.push(format!(
            "pad playing {playing}: Select sets {sets:?}, a hint names it {named}, a button {button}"
        ));
    }
    let mut shortest = Vec::new();
    for (value, kind, _) in PAD_TYPES {
        for detected in PAD_TYPES.iter().skip(1).map(|(_, kind, _)| *kind) {
            let mut vm = view("default");
            vm.pad_kind = if value == "auto" { detected } else { kind }.to_string();
            vm.pad_detected = detected.to_string();
            vm.settings.insert(PAD_TYPE.to_string(), value.to_string());
            let forms = crate::screens::options::pad_type_shorter(&vm);
            shortest.push(forms.last().map_or(0, Vec::len));
        }
    }
    ok &= shortest.iter().all(|len| (1..=23).contains(len));
    vec![check(
        "pad_controller_type",
        expect(
            &format!("{}; shortest words {shortest:?}", seen.join("; ")),
            ok,
        )
        .map(|()| "the Layout page steps no controller type; the Settings tab does".into()),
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
/// - An action the row's own may not share with asks (`bind_more::ask`),
///   and Swap sets the swap at once, the bindings in use being the page's
///   preset's. Once the game has it the page is the Custom bindings'.
/// - None unbinds the row's action, on a saved preset's page in use as
///   on a built-in one, whatever slots are saved. An empty slot's page
///   has no callouts, and nothing is edited there.
/// - Back closes the picker, then the panel, then the menu, asking
///   nothing. The panel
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
    // The question (`bind_more::ask`) over the panel, and A swaps.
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
    let rows = vm.pad_presets[0].1.clone();
    let copied =
        super::pad_pending::pending(&vm, "default", &rows, &[("jump", "RightTrigger:Hold")]);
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
    let edit = |value: &str| -> Vec<(String, String)> {
        (value.lines())
            .filter_map(|line| line.split_once('\t'))
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect()
    };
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
                    && labels(&slots) == ["Tap", "Hold", "With LB", "With LB, hold", "Power wheel"]
                    && slots[0].1 == "Kick"
                    && slots[1].1 == "Power wheel"
                    // LB with RB is free, so the Kick comes through the
                    // block there (`pad_presets::through`).
                    && slots[2].1 == "Kick"
                    && labels(&modifier) == ["Tap", "Power wheel"]
                    && menu == ["With LB", "With LB, hold"],
            )
        })
        .and_then(|()| {
            expect(
                &format!("the picker: opening sets {opened:?}, starts {:?}, headings {headings:?}, marked {marked:?}", picks.first()),
                opened.is_empty()
                    && picks.first().map(|row| row.0.as_str()) == Some("None")
                    && headings == ["Movement", "Combat", "Weapons", "Power wheel", "Action bar", "Interaction", "Camera", "Game"]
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
                        == edit("pad.wheel\tSouth\npad.jump\tRightTrigger:Hold")
                    && after_pick == (0, 5),
            )
        })
        .and_then(|()| {
            expect(
                &format!("the copy: {on_copy:?}; Back {closed:?}, drawn {browsing:?}, again {left:?}; from the picker {picking} to {back_one:?}"),
                on_copy == ("Custom bindings".to_string(),)
                    && browsing == Some((Some("RightTrigger".to_string()), false, false))
                    && closed == (pad_presets::NAME, 0, Some("BTN_PAD_RightTrigger".to_string()))
                    && left.is_empty()
                    && picking > 5
                    && back_one.0 == 0
                    && back_one.1 == ["Tap", "Hold", "With LB", "With LB, hold", "Power wheel"],
            )
        })
        .and_then(|()| {
            expect(
                &format!("None {none:?}; a saved preset in place {in_place:?} {in_place_note:?}; an empty slot {from_own:?}; a built-in page with a slot saved {first_empty:?}"),
                none == edit("pad.jump\tnone")
                    && in_place == edit("pad.jump\tnone")
                    && in_place_note == "Active"
                    && from_own.is_empty()
                    && first_empty == edit("pad.jump\tnone"),
            )
        })
        .and_then(|()| {
            expect(
                &format!("four saved: {told:?}, sets {nothing:?}"),
                told.0 == pad_presets::NAME && told.1 > 0 && nothing.is_empty(),
            )
        })
        .map(|()| {
            "callouts take the focus and light; a panel of the button's rows, a picker in it, clashes asked; edits are in use at once; four saved edit as ever".into()
        }),
    )]
}

/// Leaving, and another preset applied over the Custom bindings:
/// - Back on the Layout, Bindings and Settings tabs, and the pad's Menu on
///   the Bindings tab, close the menu at once, the bindings unsaved or not:
///   they are in use as they are.
/// - Another preset applied while the bindings match no preset (the Custom
///   bindings) asks nothing: Apply sets it at once, and the game keeps the
///   Custom bindings aside on their page (`settings::keep_yours`).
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
    let mut left = Vec::new();
    for (tab, key) in leaves {
        for vm in [&own, &kept] {
            let mut stack = open(tab, vm, &mut assets);
            let sets = set(&stack.step(&mut assets, vm, &keys(&[key])).intents);
            stack.step(&mut assets, vm, &keys(&[]));
            left.push((top(&stack), sets));
        }
    }
    // LT Block's Apply, from the Custom bindings: two steps on past
    // Default.
    let mut stack = open(pad_menu::LAYOUT, &own, &mut assets);
    let mut shown = Vec::new();
    for _ in 0..2 {
        stack.step(&mut assets, &own, &keys(&[Key::NextPage]));
        shown.push(words(&stack, "LBL_NAME", &own));
    }
    let applied = set(&stack
        .step(&mut assets, &own, &keys(&[Key::Activate]))
        .intents);
    stack.step(&mut assets, &own, &keys(&[]));
    let after = top(&stack);
    vec![
        check(
            "pad_unsaved",
            expect(
                &format!("leaving, unsaved and not: {left:?}"),
                left.iter().all(|(top, sets)| top.is_empty() && sets.is_empty()),
            )
            .map(|()| "Back from every tab and the pad's Menu leave at once, asking nothing".into()),
        ),
        check(
            "pad_save_box",
            expect(
                &format!("from the Custom bindings, stepped to {shown:?}, Apply sets {applied:?}, then {after:?}"),
                shown == ["Default", "LT Block"]
                    && applied == vec![("pad.preset".to_string(), "lt_block".to_string())]
                    && after == pad_presets::NAME,
            )
            .map(|()| "another preset applied over the Custom bindings asks nothing".into()),
        ),
    ]
}

/// Presets that hold the same bindings (`ViewModel::pad_matched`):
/// - With the default bindings saved as Preset #1, the Default preset's
///   page and Preset #1's page both say Active, and Apply on either sets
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
                    ("Preset #1", true),
                    ("Preset #2", false),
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
/// - A description never has a second line: a mod's of its Default preset
///   (`PadSet::about`) takes the longest wording that fits, or its last cut
///   short, and the drawing stays where a short one leaves it.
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
    // The question (`bind_more::ask`) opens over the panel, its box as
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
    // switches the "Guns" view there).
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
    // The description's own font is measured as the list's is.
    if let Ok(layout) = file_layout()
        && let Some(words) = layout
            .find("LBL_DESC")
            .and_then(|label| label.text.as_ref())
    {
        assets.fonts.insert(words.font.to_string().leak());
    }
    let mut described = |about: &[&str]| {
        let mut vm = view("default");
        vm.pad_sets = vec![crate::vm::PadSet {
            id: "racer".into(),
            name: "Racer".into(),
            about: about.iter().map(|words| words.to_string()).collect(),
            binds: true,
            ..Default::default()
        }];
        vm.pad_set = "racer".into();
        let mut stack = Stack::new(crate::screens::open);
        stack.open(pad_presets::NAME, &vm);
        for _ in 0..2 {
            stack.step(&mut assets, &vm, &keys(&[]));
        }
        let words = (stack.state_of("LBL_DESC", &vm))
            .and_then(|state| state.text)
            .map_or_else(String::new, |words| {
                String::from_utf8_lossy(&words).into_owned()
            });
        let tall = stack.extent_of("LBL_DESC").map(|label| label.height);
        let drawing = stack.extent_of("PAD_DIAGRAM").map(|drawing| drawing.top);
        (words, tall, drawing)
    };
    let endless = "drive with the right hand ".repeat(40);
    let (short, long, cut) = (
        described(&["Drive."]),
        described(&[&endless, "Drive."]),
        described(&[&endless]),
    );
    let one_line = short.0 == "Drive."
        && long == short
        && cut.0.starts_with("drive with")
        && cut.0.ends_with("...")
        && (cut.1, cut.2) == (short.1, short.2);
    vec![
        check(
            "pad_presets_description_fits",
            expect(
                &format!("short {short:?}, long and short {long:?}, long alone {cut:?}"),
                one_line,
            )
            .map(|()| "a description keeps to one line, and the drawing to its place".into()),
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
/// (`bind_more::ask`) is as wide as its longest line, so the line that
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

/// A question with long words widens about the middle of the screen, its words
/// and its buttons still in the middle of it, whatever the size of the window
/// makes of each step it widens by.
/// Each line has the pictures of the buttons its own words name, however they
/// wrap.
pub(super) fn question_centred() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_question_centred", Err(why))];
    }
    let vm = view("default");
    let name = "Crouch under every beam a mod's new area has ".repeat(90);
    let word = format!(
        "{}:{name} is already on {{LB+East}}.\n{{South}} and {name} loses {{LB+East}}.\n1\nlive\nW\t\tJump moves to {{South}}.",
        crate::screens::bind_more::ASK
    );
    let mut seen = Vec::new();
    let mut pictures = Vec::new();
    for size in [
        (800.0, 600.0),
        (1280.0, 720.0),
        (1440.0, 1080.0),
        (1920.0, 1080.0),
    ] {
        let mut stack = Stack::new(crate::screens::open);
        stack.open(&word, &vm);
        for _ in 0..2 {
            stack.step(
                &mut assets,
                &vm,
                &crate::input::UiInput {
                    window: size,
                    ..keys(&[])
                },
            );
        }
        let middle = |stack: &Stack, tag: &str| {
            (stack.extent_of(tag)).map_or(0, |control| 2 * control.left + control.width)
        };
        // The question's lines, then Replace's, under the pointer's focus.
        stack.step(
            &mut assets,
            &vm,
            &crate::input::UiInput {
                window: size,
                ..keys(&[Key::Down])
            },
        );
        for (tag, wanted) in [
            ("LB_MESSAGE", vec!["kjkpad_xbox_lb+east"]),
            (
                question::RESULT,
                vec!["kjkpad_xbox_south", "kjkpad_xbox_lb+east"],
            ),
        ] {
            let rows = (stack.state_of(tag, &vm).and_then(|state| state.list))
                .map_or_else(Vec::new, |list| list.rows);
            let marks = |row: &crate::paint::Row| {
                (row.text.iter())
                    .filter(|byte| **byte == crate::paint::BUTTON_MARK)
                    .count()
            };
            let named: Vec<&str> = (rows.iter().flat_map(|row| &row.buttons))
                .map(String::as_str)
                .collect();
            if rows.len() < 2
                || named != wanted
                || rows.iter().any(|row| marks(row) != row.buttons.len())
            {
                pictures.push(format!("{size:?} {tag}: {} lines, {named:?}", rows.len()));
            }
        }
        let wide = stack.extent_of("LB_MESSAGE").map_or(0, |list| list.width);
        // Twice how far the words' middle is from the button's.
        seen.push((
            size,
            wide,
            (middle(&stack, "LB_MESSAGE") - middle(&stack, "BTN_OK")).abs(),
        ));
    }
    let ok = pictures.is_empty() && seen.iter().all(|(_, wide, off)| *wide > 0 && *off <= 6);
    vec![check(
        "pad_question_centred",
        expect(
            &format!("(window, width, off the middle twice): {seen:?}; pictures {pictures:?}"),
            ok,
        )
        .map(|()| format!("a long question keeps its middle: {seen:?}")),
    )]
}

/// Mods' actions on the drawing, and the pad's kind:
/// - A mod's action bound to a button the drawing shows is named on that
///   button's callout and in its panel, on every page.
/// - An action picked for a binding a mod's action has asks
///   (`bind_more::ask`), and Swap swaps the two, the mod's action by its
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
    // The mod's mode on, so that the callouts name its actions
    // (`pad_presets::callout_mod_rows`).
    vm.bus.populate_modes(["probe_mod"], ["probe_mod"]);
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
    // The question (`bind_more::ask`), and A swaps.
    let asked = format!("{} {}", top(&stack), super::menus::ask_says(&stack, &vm));
    let second = set(&stack
        .step(&mut assets, &vm, &keys(&[Key::Activate]))
        .intents);
    let swapped = second
        .iter()
        .any(|(key, value)| key == DASH && value == "South")
        && second
            .iter()
            .any(|(key, value)| key == "pad.jump" && value == "North");
    vec![check(
        "pad_presets_mods",
        expect(
            &format!(
                "kind {kind:?}; the button {button:?}, the hint {hint}; North on Default {on_default:?}, on the next page {on_next:?}, in the panel {slot:?}; first pick set {first:?} and asked {asked:?}; second set {second:?}"
            ),
            kind == "playstation"
                && button == "Active"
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
/// change on the Bindings list: the Custom bindings' page, first.
/// - The tab opens on it. It is named Custom bindings and says Active, and
///   its buttons are Save as new preset and Restore, of the preset they
///   come from (`ViewModel::pad_base`). It draws the bindings in use, with
///   only what differs from that preset in the accent colour. The Bindings
///   list's first line names it "Custom bindings (based on ...)".
/// - Save as new saves into the first empty slot at once, and after the
///   save the page is the saved preset's. Restore asks, and Yes applies
///   the preset they come from and lets the Custom bindings go. The pad's
///   X and a press of Y do nothing here.
/// - A step to another page asks nothing, and Apply there sets its preset
///   at once (the Custom bindings are kept aside). A step back shows them.
/// - An edit on their page, from a built-in preset or a saved one, changes
///   the bindings in use, as the Bindings list does. An edit on another
///   page applies that page's preset and makes the edit there. With Custom
///   bindings kept aside, an edit asks first (`question::replace_yours`).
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
    // Save as new, into the first empty slot at once. The game then says
    // the bindings match Custom #1.
    stack.press("BTN_APPLY");
    let saved = set(&stack.step(&mut assets, &vm, &keys(&[])).intents);
    stack.step(&mut assets, &vm, &keys(&[]));
    let after_save = top(&stack);
    let mut kept = view("custom_1");
    kept.pad_base = "custom_1".into();
    kept.pad_keys = vm.pad_keys.clone();
    kept.pad_customs = vec![vm.pad_keys.clone()];
    stack.step(&mut assets, &kept, &keys(&[]));
    stack.step(&mut assets, &kept, &keys(&[]));
    let saved_page = page(&stack, &kept);
    // Restore, by its button; the pad's Y does nothing here, tapped or
    // held.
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
    // A step on to Default, Apply there, and a step back again.
    let mut stack = open(&vm, &mut assets);
    let stepped = set(&stack
        .step(&mut assets, &vm, &keys(&[Key::NextPage]))
        .intents);
    stack.step(&mut assets, &vm, &keys(&[]));
    let next = (top(&stack), page(&stack, &vm));
    stack.press("BTN_APPLY");
    let applied = set(&stack.step(&mut assets, &vm, &keys(&[])).intents);
    stack.step(&mut assets, &vm, &keys(&[]));
    let after_apply = top(&stack);
    stack.step(&mut assets, &vm, &keys(&[Key::PrevPage]));
    stack.step(&mut assets, &vm, &keys(&[]));
    let back_on = (top(&stack), words(&stack, "LBL_NAME", &vm));
    // Quick save picked for a hold of the bottom face button.
    let edit = |vm: &ViewModel, steps: usize, assets: &mut Fake| {
        let mut stack = open(vm, assets);
        for _ in 0..steps {
            stack.step(assets, vm, &keys(&[Key::NextPage]));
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
    // Custom bindings kept aside, Default in use: an edit asks first.
    let mut aside = view("default");
    aside.pad_yours = Some(("lt_block".into(), vm.pad_keys.clone()));
    let aside_first = words(&open(&aside, &mut assets), "LBL_NAME", &aside);
    let asked_aside = edit(&aside, 0, &mut assets);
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
                        "Custom bindings",
                        "Active",
                        "Save as new preset",
                        "Restore LT Block",
                    ]
                    && matches == "Custom bindings (based on LT Block)"
                    && north.contains("*Hold: ")
                    && !stick.is_empty()
                    && !stick.contains('*')
                    && stored_stick.contains('+'),
            )
            .map(|()| "the Custom bindings' page draws the bindings in use and marks what differs from their preset".into()),
        ),
        check(
            "pad_modified_save",
            expect(
                &format!(
                    "X sets {primary:?} on {after_primary:?}; Save as new sets {saved:?}, then {after_save:?} {saved_page:?}"
                ),
                primary.is_empty()
                    && after_primary == pad_presets::NAME
                    && saved == [setting("pad.preset_save", "custom_1")]
                    && after_save == pad_presets::NAME
                    && saved_page[..3] == ["Preset #1", "Active", "Active"],
            )
            .map(|()| "Save as new saves into the first empty slot, and the page becomes the saved preset's".into()),
        ),
        check(
            "pad_modified_revert",
            expect(
                &format!(
                    "Y tapped leaves {tapped:?}, held {second:?}; Restore asks {revert:?}; Yes sets {reverted:?}, then {reverted_page:?}"
                ),
                tapped == pad_presets::NAME
                    && second == pad_presets::NAME
                    && revert
                        == (
                            pad_presets::CONFIRM,
                            "Restore LT Block? Your Custom bindings will be replaced."
                                .to_string(),
                        )
                    && reverted
                        == [
                            setting("pad.preset", "lt_block"),
                            setting("pad.yours_drop", ""),
                        ]
                    && reverted_page.0 == pad_presets::NAME
                    && reverted_page.1[..3] == ["LT Block", "Active", "Active"],
            )
            .map(|()| "Restore asks, and Yes puts the preset's own bindings back".into()),
        ),
        check(
            "pad_modified_apply",
            expect(
                &format!(
                    "a step sets {stepped:?} and shows {next:?}; Apply there sets {applied:?}, then {after_apply:?}; a step back {back_on:?}"
                ),
                stepped.is_empty()
                    && next.0 == pad_presets::NAME
                    && next.1[0] == "Default"
                    && next.1[2] == "Apply"
                    && applied == [setting("pad.preset", "default")]
                    && after_apply == pad_presets::NAME
                    && back_on == (pad_presets::NAME, "Custom bindings".to_string()),
            )
            .map(|()| "steps ask nothing, and Apply on another page sets it at once".into()),
        ),
        check(
            "pad_layout_shows_list",
            expect(
                &format!(
                    "an edit on the Custom bindings from a built-in preset sets {built_in:?}; from a saved one, on {custom_name:?}, {in_place:?}; on another page {elsewhere:?}; kept aside, on {aside_first:?}, {asked_aside:?}"
                ),
                built_in == wanted()
                    && custom_name == "Custom bindings"
                    && in_place == wanted()
                    && elsewhere == (question::REPLACE_YOURS, 0, Vec::new())
                    && aside_first == "Default"
                    && asked_aside.0 == question::REPLACE_YOURS,
            )
            .map(|()| "an edit on the Custom bindings changes them in use, one on another page, or over Custom bindings kept aside, asks".into()),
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
/// no focus, and Left and Right step along the controller menu's tabs while the
/// keys play (a pad's bumpers step them, `tabs_skipped`).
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

/// The box about Custom bindings kept aside (`question::replace_yours`)
/// and the questions with two answers, by the pad and the keys:
/// - The box opens with the focus on Cancel, and the focus stops at its
///   ends, as a question's answers do: Up from Cancel to Replace, then to
///   Save as new preset, and no further; Down back to Cancel, and no
///   further.
/// - A question with two answers (Delete, Quit) stops at its ends: a
///   second press the same way leaves the focus where the first put it.
/// - The pad's X does nothing on the box or on the Delete question.
pub(super) fn save_box_round() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_save_box_round", Err(why))];
    }
    let mut vm = view("default");
    vm.pad_yours = Some(("lt_block".into(), vm.pad_presets[1].1.clone()));
    vm.pad_customs = vec![vm.pad_presets[1].1.clone()];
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
    // Up three times from Cancel, then Down three times.
    let word = question::replace_word(None, &[("pad.jump".into(), "none".into())]);
    let mut stack = open(
        &format!("{}:{word}", question::REPLACE_YOURS),
        &vm,
        &mut assets,
    );
    stack.step(&mut assets, &vm, &keys(&[]));
    let rows = listing_of(&stack, &vm);
    let mut went = vec![at(&stack)];
    for key in [Key::Up; 3].into_iter().chain([Key::Down; 3]) {
        stack.step(&mut assets, &vm, &keys(&[key]));
        went.push(at(&stack));
    }
    let round = [
        "BTN_CANCEL",
        "row 2",
        "row 1",
        "row 1",
        "row 2",
        "BTN_CANCEL",
        "BTN_CANCEL",
    ];
    // Questions with two answers stop at their ends.
    let delete = format!("{}:delete:custom_1", pad_presets::CONFIRM);
    let questions = [
        ("delete", open(&delete, &vm, &mut assets)),
        ("quit_confirm", open("quit_confirm:menu", &vm, &mut assets)),
    ];
    let mut wrapped = Vec::new();
    for (name, mut stack) in questions {
        for key in [Key::Up, Key::Down, Key::Left, Key::Right] {
            stack.step(&mut assets, &vm, &keys(&[key]));
            let once = stack.focused().map(str::to_string);
            stack.step(&mut assets, &vm, &keys(&[key]));
            let twice = stack.focused().map(str::to_string);
            if once != twice {
                wrapped.push(format!("{name} {key:?}: {once:?} then {twice:?}"));
            }
        }
    }
    // The pad's X does nothing on the box and on the question.
    let mut x_set = Vec::new();
    let mut tops = Vec::new();
    for name in [format!("{}:{word}", question::REPLACE_YOURS), delete] {
        let mut stack = open(&name, &vm, &mut assets);
        for key in [Key::Primary, Key::Up, Key::Primary] {
            x_set.extend(set(&stack.step(&mut assets, &vm, &keys(&[key])).intents));
        }
        stack.step(&mut assets, &vm, &keys(&[]));
        tops.push(top(&stack));
    }
    vec![check(
        "pad_save_box_round",
        expect(
            &format!("the box {rows:?} went {went:?}"),
            rows.len() == 3 && went == round,
        )
        .and_then(|()| expect(&format!("wrapped {wrapped:?}"), wrapped.is_empty()))
        .and_then(|()| {
            expect(
                &format!("X sets {x_set:?}, leaving {tops:?}"),
                x_set.is_empty() && tops == [question::REPLACE_YOURS, pad_presets::CONFIRM],
            )
        })
        .map(|()| {
            "the box starts on Cancel and stops at its ends, as questions with two answers do"
                .into()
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
    // The presets' own questions.
    let words = [
        (format!("{}:delete:custom_1", pad_presets::CONFIRM), &some),
        (format!("{}:into:custom_1", pad_presets::CONFIRM), &some),
        (format!("{}:default:", pad_presets::CONFIRM), &some),
        (format!("{}:revert:custom_1", pad_presets::CONFIRM), &some),
        (format!("{}:discard:", pad_presets::CONFIRM), &some),
    ];
    for (word, vm) in words {
        let mut stack = Stack::new(crate::screens::open);
        stack.open(&word, vm);
        look(word, &mut stack, vm, &mut assets);
    }
    // The box about Custom bindings kept aside starts on Cancel too.
    let mut aside = some.clone();
    aside.pad_yours = Some(("lt_block".into(), some.pad_presets[1].1.clone()));
    let word = question::replace_word(None, &[("pad.jump".into(), "none".into())]);
    let mut stack = Stack::new(crate::screens::open);
    stack.open(&format!("{}:{word}", question::REPLACE_YOURS), &aside);
    look(
        "replace Custom bindings".into(),
        &mut stack,
        &aside,
        &mut assets,
    );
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

/// The box about Custom bindings kept aside (`question::replace_yours`):
/// - With every preset slot in use, Save as new preset is greyed, and
///   choosing it sets nothing and leaves the box open.
/// - With a slot empty, it saves them there, and then makes the edit.
/// - Replace lets them go, and then makes the edit, either way.
/// - On another preset's page that preset is applied first, which keeps aside
///   the Custom bindings in use, and then the answer and the edit.
pub(super) fn replace_box_slots() -> Vec<Check> {
    use crate::screens::key_mapping::{PAD_CUSTOM_MAX, PAD_YOURS_DROP, PAD_YOURS_SAVE};
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_replace_box_slots", Err(why))];
    }
    let change = [("pad.jump".to_string(), "none".to_string())];
    let mut chosen = |saved: usize, ups: usize, page: Option<&str>| {
        let word = question::replace_word(page, &change);
        let mut vm = view("default");
        vm.pad_yours = Some(("lt_block".into(), vm.pad_presets[1].1.clone()));
        vm.pad_customs = vec![vm.pad_presets[1].1.clone(); saved];
        let mut stack = Stack::new(crate::screens::open);
        stack.open(&format!("{}:{word}", question::REPLACE_YOURS), &vm);
        stack.step(&mut assets, &vm, &keys(&[]));
        stack.step(&mut assets, &vm, &keys(&[]));
        let greyed = (stack.state_of("LB_MESSAGE", &vm))
            .and_then(|state| state.list?.rows.get(1).map(|row| row.look.greyed));
        for _ in 0..ups {
            stack.step(&mut assets, &vm, &keys(&[Key::Up]));
        }
        let sets = set(&stack
            .step(&mut assets, &vm, &keys(&[Key::Activate]))
            .intents);
        (greyed, sets, stack.top().is_some())
    };
    let edit = |first: (&str, &str)| {
        vec![
            (first.0.to_string(), first.1.to_string()),
            ("pad.jump".to_string(), "none".to_string()),
        ]
    };
    let full_save = chosen(PAD_CUSTOM_MAX, 2, None);
    let full_replace = chosen(PAD_CUSTOM_MAX, 1, None);
    let save = chosen(1, 2, None);
    let paged = [2, 1].map(|ups| chosen(1, ups, Some("lt_block")).1);
    let first = |answer| {
        [
            vec![("pad.preset".to_string(), "lt_block".to_string())],
            edit(answer),
        ]
        .concat()
    };
    let ok = full_save == (Some(true), Vec::new(), true)
        && full_replace == (Some(true), edit((PAD_YOURS_DROP, "")), false)
        && save == (Some(false), edit((PAD_YOURS_SAVE, "custom_2")), false)
        && paged
            == [
                first((PAD_YOURS_SAVE, "custom_2")),
                first((PAD_YOURS_DROP, "")),
            ];
    vec![check(
        "pad_replace_box_slots",
        expect(
            &format!(
                "(greyed, set, open): full, Save {full_save:?}; full, Replace {full_replace:?}; one saved, Save {save:?}; on a page {paged:?}"
            ),
            ok,
        )
        .map(|()| "Save as new preset is greyed with every slot in use, and else saves first".into()),
    )]
}

/// Renaming a saved custom preset from the Layout tab:
/// - A saved preset's page has Rename, which the pad's X and F2 press too,
///   and the hint bar names X so. A built-in preset's page, an empty
///   slot's and the Custom bindings' have none, and X and F2 rename
///   nothing there.
/// - The box opens holding the preset's name, and letters typed go after
///   it (Steam's keyboard shows for it). OK
///   renames the preset by its slot's number. Back, Cancel and the pad's X
///   set nothing, and X leaves the box open (`rename_keyboard` has the
///   pad's keyboard). OK pressed over and over
///   renames once and presses nothing under the box.
/// - The name shows wherever the preset's does: the page's name, the
///   Custom bindings' Update and Restore, the Bindings list's first line,
///   the question before an update, and the delete question.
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
    for _ in 0..PAD_PRESETS.len() + 3 {
        let name = words(&stack, "LBL_NAME", &vm);
        let shown = !stack.hidden("BTN_RENAME", &vm);
        let hint = (stack.hints(&mut assets, &vm).iter())
            .find(|hint| hint.buttons == ["West"])
            .map(|hint| String::from_utf8_lossy(&hint.words).into_owned());
        let mut opened: Vec<&str> = Vec::new();
        for input in [
            keys(&[Key::Primary]),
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
        words(&stack, "BTN_APPLY", &modified),
        words(&stack, "BTN_DELETE", &modified),
        stack.hidden("BTN_RENAME", &modified),
    );
    let matches = matches_row(&modified);
    let asked = |word: String, assets: &mut Fake| {
        let mut stack = Stack::new(crate::screens::open);
        stack.open(&word, &modified);
        stack.step(assets, &modified, &keys(&[]));
        message(&stack, &modified)
    };
    let overwrite = asked(
        format!("{}:into:custom_1", pad_presets::CONFIRM),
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
    // The tab opens on the preset in use, My duels; the saved presets come
    // before the empty slot a new one takes, numbered after them.
    let want = vec![
        page("My duels", true, pad_presets::RENAME),
        page("Preset #3", true, pad_presets::RENAME),
        page("Preset #4 (empty)", false, pad_presets::NAME),
        page("Default", false, pad_presets::NAME),
        page("LT Block", false, pad_presets::NAME),
    ];
    let f2_same = pages.iter().all(|(_, _, _, opened)| opened[0] == opened[1]);
    let hinted = pages
        .iter()
        .all(|(_, shown, hint, _)| (hint.as_deref() == Some("Rename")) == *shown);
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
                        "the Custom bindings' page {modified_page:?}, the list {matches:?}, asked {overwrite:?} {delete:?} {revert:?}"
                    ),
                    modified_page
                        == (
                            "Custom bindings".to_string(),
                            "Update My duels".to_string(),
                            "Restore My duels".to_string(),
                            true,
                        )
                        && matches.ends_with("(based on My duels)")
                        && overwrite == "Replace My duels with your current bindings?"
                        && delete == "Delete My duels? This cannot be undone."
                        && revert.contains("Restore My duels?"),
                )
            })
            .map(|()| "a saved preset is renamed, and its name shows wherever it is named".into()),
    )]
}

/// The Layout tab with `button`'s panel open and the picker of its row
/// `slot` (a click, a hold, each with the chord modifier, and then the power
/// wheel's).
fn slot_picker(button: &str, slot: usize, vm: &ViewModel, assets: &mut Fake) -> Stack {
    let mut stack = Stack::new(crate::screens::open);
    stack.open(pad_presets::NAME, vm);
    stack.step(assets, vm, &keys(&[]));
    stack.step(assets, vm, &keys(&[]));
    stack.press(&format!("BTN_PAD_{button}"));
    stack.step(assets, vm, &keys(&[]));
    stack.step(assets, vm, &keys(&[]));
    stack.click_row(pad_presets::SLOTS, slot);
    stack.step(assets, vm, &keys(&[]));
    stack.step(assets, vm, &keys(&[]));
    stack
}

/// The picker's rows, each with whether it is marked Current.
fn picker_rows(stack: &Stack, vm: &ViewModel) -> Vec<(String, bool)> {
    stack
        .state_of(pad_presets::PICKS, vm)
        .and_then(|state| state.list)
        .map_or_else(Vec::new, |list| {
            (list.rows.iter())
                .map(|row| {
                    let current = row.value.as_deref() == Some(b"Current".as_slice());
                    (String::from_utf8_lossy(&row.text).into_owned(), current)
                })
                .collect()
        })
}

/// What a click on the picker's first row sets.
fn first_pick(stack: &mut Stack, vm: &ViewModel, assets: &mut Fake) -> Vec<(String, String)> {
    stack.click_row(pad_presets::PICKS, 0);
    set(&stack.step(assets, vm, &keys(&[])).intents)
}

/// "Same as any weapon" in the picker clears what this button has apart with
/// a gun, and nothing else:
/// - Saber style is on the D-pad's up held with any weapon, and on the right
///   stick too with a gun. The D-pad's up does the same with a gun already:
///   the row is Current there, and picking it changes nothing.
/// - Kick is there with a gun as well, and on another button. The row then
///   clears it there alone, and both actions keep their other buttons.
pub(super) fn picker_same_one_button() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_gun_same_one_button", Err(why))];
    }
    let with = |kicks: bool| {
        let mut vm = view("default");
        vm.gun_view = true;
        let rows = std::iter::once(&mut vm.pad_keys)
            .chain(vm.pad_presets.iter_mut().map(|(_, rows)| rows));
        for row in rows.flatten() {
            let (key, gun, gun_key) = match row.action.as_str() {
                "saber_style" if kicks => ("DPadUp:Hold", "RightThumb", "RightThumb"),
                "saber_style" => ("DPadUp:Hold", "RightThumb", "DPadUp:Hold,RightThumb"),
                "kick" if kicks => (
                    "RightTrigger",
                    "North:Hold,DPadUp:Hold",
                    "RightTrigger,North:Hold,DPadUp:Hold",
                ),
                _ => continue,
            };
            row.key = key.into();
            row.gun = Some(gun.into());
            row.gun_key = Some(gun_key.into());
        }
        vm
    };
    let mut seen = Vec::new();
    let mut ok = true;
    for (kicks, want) in [
        (false, Vec::new()),
        (
            true,
            vec![("pad_gun.kick".to_string(), "North:Hold".to_string())],
        ),
    ] {
        let vm = with(kicks);
        let mut stack = slot_picker("DPadUp", 1, &vm, &mut assets);
        let first = picker_rows(&stack, &vm).first().cloned();
        let sets: Vec<(String, String)> = first_pick(&mut stack, &vm, &mut assets)
            .into_iter()
            .filter(|(key, _)| key.starts_with("pad"))
            .collect();
        ok &= first
            .as_ref()
            .is_some_and(|(text, current)| text == "Same as any weapon" && *current != kicks)
            && sets == want;
        seen.push(format!(
            "Kick there {kicks}: first row {first:?}, sets {sets:?}"
        ));
    }
    vec![check(
        "pad_gun_same_one_button",
        expect(&seen.join("; "), ok)
            .map(|()| "Same as any weapon clears this button's gun binding alone".into()),
    )]
}

/// The picker opens with its cursor on the action its button has, also where
/// that is the action's second button: Previous power, on the D-pad's up and
/// on X, from X's row of the power wheel.
pub(super) fn picker_opens_on_action() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_picker_opens_on_action", Err(why))];
    }
    let mut vm = view("default");
    let rows =
        std::iter::once(&mut vm.pad_keys).chain(vm.pad_presets.iter_mut().map(|(_, rows)| rows));
    for rows in rows {
        rows.push(KeyRow {
            more: vec!["West".into()],
            ..row("previous_power", "Previous power", "DPadUp")
        });
    }
    let on = |button: &str, assets: &mut Fake| {
        let stack = slot_picker(button, 4, &vm, assets);
        let at = stack.list_at(pad_presets::PICKS).map(|(_, row)| row);
        at.and_then(|at| picker_rows(&stack, &vm).get(at).cloned())
    };
    let seen = ["DPadUp", "West"].map(|button| on(button, &mut assets));
    let ok = (seen.iter()).all(|row| *row == Some(("Previous power".to_string(), true)));
    vec![check(
        "pad_picker_opens_on_action",
        expect(&format!("on the D-pad's up, then on X: {seen:?}"), ok)
            .map(|()| "the picker opens on the action the button has".into()),
    )]
}

/// None in a mode's picker leaves alone an action that the mode leaves out.
/// Its picker on RB held, where the mode has nothing and the power wheel is
/// hidden, has None as Current, and picking it changes nothing. With Crouch
/// there too, None takes Crouch's button away and not the power wheel's.
pub(super) fn picker_none_keeps_hidden() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_picker_none_keeps_hidden", Err(why))];
    }
    let mut seen = Vec::new();
    let mut ok = true;
    for (crouches, want) in [
        (false, Vec::new()),
        (true, vec![("pad.crouch".to_string(), "none".to_string())]),
    ] {
        let mut vm = view("default");
        if crouches {
            let changed = [("crouch", "RightTrigger:Hold")];
            vm.pad_keys = rows(&changed);
            vm.pad_presets[0].1 = rows(&changed);
        }
        vm.pad_sets = vec![crate::vm::PadSet {
            id: "classic".into(),
            name: "Classic".into(),
            off: vec!["wheel".into()],
            ..Default::default()
        }];
        vm.pad_set = "classic".into();
        let mut stack = slot_picker("RightTrigger", 1, &vm, &mut assets);
        let first = picker_rows(&stack, &vm).first().cloned();
        let sets: Vec<(String, String)> = first_pick(&mut stack, &vm, &mut assets)
            .into_iter()
            .filter(|(key, _)| key.starts_with("pad"))
            .collect();
        ok &= first == Some(("None".to_string(), !crouches)) && sets == want;
        seen.push(format!(
            "Crouch there {crouches}: first row {first:?}, sets {sets:?}"
        ));
    }
    vec![check(
        "pad_picker_none_keeps_hidden",
        expect(&seen.join("; "), ok)
            .map(|()| "None leaves alone an action the mode leaves out".into()),
    )]
}

/// The Layout tab's picker asks as the Bindings list does
/// (`bind_more::ask`): an action with no button picked for the only button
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
        // The question (`bind_more::ask`), and A swaps.
        let said = super::menus::ask_says(&stack, &vm);
        let edit = set(&stack.step(assets, &vm, &keys(&[Key::Activate])).intents);
        (said, edit)
    };
    let (left_said, left_edit) = pick("Report a bug", &mut assets);
    let (swap_said, swap_edit) = pick("Lock-On", &mut assets);
    // Each change is a setting of its own, set at once.
    let edits = |edit: &[(String, String)], lines: &[(&str, &str)]| {
        (lines.iter()).all(|(key, value)| edit.iter().any(|(k, v)| k == key && v == value))
    };
    vec![check(
        "pad_picker_unbound_clash",
        expect(
            &format!(
                "Report a bug picked: {left_said:?} {left_edit:?}; Lock-On picked: {swap_said:?} {swap_edit:?}"
            ),
            left_said.starts_with("Jump is already on")
                && left_said.ends_with("Jump will have no button. Hold [south] to replace anyway.")
                && left_edit.is_empty()
                && swap_said.starts_with("Jump is already on")
                && edits(&swap_edit, &[("pad.jump", "RightThumb"), ("pad.lock_on", "South")]),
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
    let replaces = "Replaces power wheel while blocking";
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
        && kick_note.contains("Replaces kick while blocking")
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
        |note: &str, action: &str| note.contains(&format!("Replaces {action} while blocking"));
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
                && moved_note.contains("Replaces lock on while blocking")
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
///   wheel: Next interaction"; the left's "Power wheel: Previous
///   interaction", the up's "Power wheel: Next power" and the down's "In power
///   wheel: Previous power".
/// - The D-pad's right's panel ends with an Power wheel row (the wheel's Next
///   interaction), not faint, after its four rows. LB's panel has its Tap
///   (Chord modifier) and an Power wheel row (None).
/// - The Power wheel row's picker has None and the four alone, under "Only in
///   the power wheel", the wheel's Next interaction marked Current. The
///   Tap row's picker has none of them.
/// - The wheel's Next interaction chosen for LB's Power wheel row adds
///   LB alone to its buttons at once, with no question, and nothing else
///   moves: Block
///   stays on LB, and Swap to next interaction on the D-pad's right (the
///   wheel's actions share with the rest).
/// - Previous power chosen for the D-pad's right's Power wheel row, which is
///   the wheel's Next interaction's, is asked about first (the four may
///   not share), and then the two swap.
/// - The Power wheel rows and the Bindings tab's four rows are drawn in the
///   power wheel's colour (`pad_diagram::WHEEL_COLOUR`), and no other.
/// - The Bindings tab lists the four under "Power wheel", after the
///   wheel's own button, and its entry binds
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
    // A tap lists the power wheel's button under "Power wheel", and none
    // of what acts only in the wheel.
    let tap_powers =
        (tap_picks.iter()).any(|row| row.0.ends_with(" power") || row.0.ends_with("(wheel)"));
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
        .filter(|(key, _)| {
            key != crate::screens::key_mapping::PAD_PRESET
                && key != crate::screens::key_mapping::PAD_PAGE
        })
        .map(|(key, value)| format!("{key}\t{value}"))
        .collect();
    // Previous power onto the wheel's Next interaction's row: asked
    // (`bind_more::ask`), then swapped.
    let mut stack = opened(&mut assets);
    panel(&mut stack, &mut assets, "DPadRight");
    chosen(&mut stack, &mut assets, pad_presets::SLOTS, 4);
    let previous_at = listed(&stack, pad_presets::PICKS)
        .iter()
        .position(|row| row.0 == "Previous power")
        .unwrap_or(0);
    let first = chosen(&mut stack, &mut assets, pad_presets::PICKS, previous_at);
    // The question (`bind_more::ask`), and A swaps.
    let asked = super::menus::ask_says(&stack, &vm);
    let second = set(&stack
        .step(&mut assets, &vm, &keys(&[Key::Activate]))
        .intents);
    let mut swapped: Vec<String> = (second.iter())
        .filter(|(key, _)| {
            key != crate::screens::key_mapping::PAD_PRESET
                && key != crate::screens::key_mapping::PAD_PAGE
        })
        .map(|(key, value)| format!("{key}\t{value}"))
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
    let heading = lines.iter().position(|line| line == "Power wheel");
    // Under the heading the wheel's own button first, then the four.
    let under = heading
        .filter(|at| lines.get(at + 1).map(String::as_str) == Some("Power wheel"))
        .map(|at| lines[at + 2..].iter().take(4).cloned().collect::<Vec<_>>());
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
            strings(&["Power wheel: Next interaction"]),
        ))
        && left.as_ref().map(|(_, wheel)| wheel.clone())
            == Some(strings(&["Power wheel: Previous interaction"]))
        && up.as_ref().map(|(_, wheel)| wheel.clone())
            == Some(strings(&["Power wheel: Next power"]))
        && down.as_ref().map(|(_, wheel)| wheel.clone())
            == Some(strings(&["Power wheel: Previous power"]))
        && right_rows.len() == 5
        && right_rows.last() == Some(&("Power wheel".into(), "Next interaction".into(), false))
        && lb_rows
            == [
                ("Tap".into(), "Chord modifier".into(), false),
                ("Power wheel".into(), "None".into(), true),
            ]
        && wheel_picks
            == [
                ("None".into(), String::new(), false),
                ("Power wheel".into(), String::new(), true),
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
        && entered == [("pad.next_power".to_string(), "LeftTrigger".to_string())]
        && Some(list_tinted.clone()) == under
        && panel_tinted == ["Power wheel"];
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
/// - The D-pad's up's panel names its last row "Power wheel" and its
///   others Tap, Hold, With LB and With LB, hold.
/// - The panel says nothing under its rows wherever its cursor is, the In
///   power wheel row too, and keeps its size.
/// - The picker opened from the Power wheel row says "These only work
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
                 the Power wheel picker {wheel:?}; the Tap picker {tap:?}"
            ),
            names == ["Tap", "Hold", "With LB", "With LB, hold", "Power wheel"]
                && seen
                    .iter()
                    .all(|(words, high)| words.is_empty() && *high == tall)
                && tall.is_some()
                && wheel.contains(hint)
                && !tap.is_empty()
                && !tap.contains(hint),
        )
        .map(|()| "the hint in the Power wheel row's picker alone, not on the panel".into()),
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
///   D-pad's up held "Power wheel, with LT, hold: Next power".
/// - The D-pad's up's panel names its rows "With LT", "With LT, hold" and
///   "Power wheel, with LT, hold", and the picker of its "With LT,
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
            && up.contains(&format!("Power wheel, with {name}, hold: Next power"))
            && labels.contains(&with)
            && labels.contains(&format!("{with}, hold"))
            && labels.contains(&format!("Power wheel, with {name}, hold"))
            && heading
                .iter()
                .any(|line| line.contains(&format!("{with}, hold")))
            && note.contains("Replaces kick while blocking")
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
/// - While a pad plays, the pad's X on a saved preset's page opens the box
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
    // The Layout tab on My duels, and X pressed there.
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
        stack.step(assets, vm, &keys(&[Key::Primary]));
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
            &format!("X opens the box with the keys, the focus on the first: {opened:?}"),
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

/// The question before a saved preset is deleted names it as its page
/// does: "Delete Preset #1? This cannot be undone.", or by the name the
/// player gave it ("Delete Duel?"). The Delete key and the Delete button
/// each ask (the pad's X renames, `pad_rename`),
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
    let ways: [(&str, Ask); 2] = [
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
    for (title, slot) in [("Preset #1", "custom_1"), ("Duel", "custom_3")] {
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
        "Duel" => "Delete Duel? This cannot be undone.",
        _ => "Delete Preset #1? This cannot be undone.",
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
            &format!("every way asks, by name, No focused: {wrong:?}"),
            wrong.is_empty(),
        )
        .and_then(|()| {
            expect(
                &format!("nothing deleted before Yes, Yes deletes: {early:?}"),
                early.is_empty(),
            )
        })
        .map(|()| "X, the Delete key and the button ask first, by name".into()),
    )]
}

/// The Layout tab's item step lines ("LB + face button: Next item",
/// `pad_diagram::PICKING`) are drawn faint in the words' own colour, as
/// the chord modifier's "With LB:" lines are, and not in the power wheel's
/// lavender (`pad_diagram::WHEEL_COLOUR`), which the wheel's own lines
/// keep, in a wide box and a narrow one.
pub(super) fn item_steps_faint() -> Vec<Check> {
    let segment = |words: &str| pad_diagram::Segment {
        shorter: Vec::new(),
        slot: Vec::new(),
        words: words.as_bytes().to_vec(),
        accent: false,
        preset: false,
    };
    let callout = Callout {
        button: "DPadRight".into(),
        alone: vec![segment("Swap to next interaction")],
        chorded: vec![segment("With LB: Next feat")],
        wheel: vec![
            segment("Power wheel: Next interaction"),
            segment("LB + face button: Next item"),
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
            let step = colour_of(&["LB + face"])?;
            // The drawing says a chord's line without its "With".
            let chorded = colour_of(&["With LB", "LB:"])?;
            let wheel = colour_of(&["Power wheel", "In wheel"])?;
            let lavender = |colour: [f32; 4]| colour[..3] == pad_diagram::WHEEL_COLOUR[..];
            if lavender(step) {
                return Err(format!(
                    "in {width} wide, the item step line is the wheel's colour"
                ));
            }
            if step != chorded {
                return Err(format!(
                    "in {width} wide, the item step line is {step:?}, the With LB line {chorded:?}"
                ));
            }
            if !lavender(wheel) {
                return Err(format!("in {width} wide, the wheel's line is {wheel:?}"));
            }
        }
        Ok(format!("lines {seen:?}"))
    })();
    vec![check(
        "pad_item_steps_faint",
        result.map(|seen| {
            format!(
                "the item step line is as faint as the With LB line, not the wheel's lavender, which the wheel's line keeps, in a wide box and a narrow one: {seen}"
            )
        }),
    )]
}

/// The drawing takes each name's shorter wording from beside the name
/// (`pad_words`), and looks for no words of its own: every name in
/// `SHORTHANDS`, on a line with the chord modifier, clicked and held, and
/// every slot of the action bar, is shortened by it. A name with letters
/// past ASCII keeps them, whether or not something else on its line is
/// shortened.
pub(super) fn drawing_words() -> Vec<Check> {
    let mut wrong = Vec::new();
    for name in pad_words::SHORTHANDS {
        let clicked = pad_words::shorthand(&pad_words::with("LB", name.words));
        let held = pad_words::shorthand(&pad_words::with_hold("LB", name.words));
        if clicked != pad_words::with("LB", name.shorter)
            || held != format!("LB hold: {}", name.shorter)
        {
            wrong.push(format!("{}: {clicked}, {held}", name.words));
        }
    }
    for slot in pad_words::BAR_SLOTS {
        let line = pad_words::with("LB + RB", slot.words);
        let short = pad_words::shorthand(&line);
        if short != format!("LB+RB: {}", slot.shorter)
            || !pad_words::is_slot_line(&line)
            || pad_words::compact(&line).as_ref() != Some(&short)
        {
            wrong.push(format!("{line}: {short}"));
        }
    }
    // "für später", beside a button that is shortened.
    let foreign = "f\u{fc}r sp\u{e4}ter";
    let callout = Callout {
        button: "DPadUp".into(),
        alone: vec![pad_diagram::Segment {
            words: crate::strings::bytes(foreign),
            ..pad_diagram::Segment::default()
        }],
        chorded: vec![pad_diagram::Segment {
            words: crate::strings::bytes(&pad_words::with("D-pad up", foreign)),
            ..pad_diagram::Segment::default()
        }],
        ..Callout::default()
    };
    let short = pad_diagram::shortened(std::slice::from_ref(&callout));
    let said = fmt_odyssey::code_page(&short[0].chorded[0].words);
    if said != pad_words::with("Up", foreign) {
        wrong.push(said);
    }
    let mut measure = Fixed {
        letter: 4.0,
        line: 8.0,
    };
    let rect = [92.0, 186.0, 1200.0, 500.0];
    let plan = pad_diagram::plan(rect, std::slice::from_ref(&callout), &mut measure);
    let drawn: Vec<String> = (plan.labels.iter())
        .flat_map(|label| &label.lines)
        .flat_map(|(_, pieces)| pieces)
        .map(|piece| fmt_odyssey::code_page(&piece.words))
        .collect();
    if drawn.is_empty() || !drawn.iter().all(|words| words.ends_with(foreign)) {
        wrong.push(format!("drawn {drawn:?}"));
    }
    vec![check(
        "pad_drawing_words",
        expect(&format!("wrong: {wrong:?}"), wrong.is_empty()).map(|()| {
            "every name on the drawing shortens to its own shorter wording, and keeps its letters"
                .into()
        }),
    )]
}

/// Action bar setup's callout words take three steps, the longest that
/// fits: "Action bar setup", then "Action setup" with the drawing's
/// shorter words (`pad_words::SHORTHANDS`), then "Bar setup" where even
/// those run into another callout (`pad_words::tightest`).
pub(super) fn bar_setup_words() -> Vec<Check> {
    let callout = Callout {
        button: "Select".into(),
        chorded: vec![pad_diagram::Segment {
            shorter: Vec::new(),
            slot: Vec::new(),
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
        row(
            "second_set",
            "Action bar second set",
            "LB+RightTrigger:Hold",
        ),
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
    set_row(&mut unset, row("second_set", "Action bar second set", ""));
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
/// (`pad_menu::SHOW_BUTTON`): RB (or a right click on the row) on the
/// Layout tab's panel, picker or focused callout opens the Bindings tab
/// with its cursor on that action's row, its hint saying so. On the
/// Bindings list LB only steps to the Layout tab, as it changes tabs
/// everywhere else (review D12), and a right click on a row opens the
/// Layout tab on the callout of the action's button.
pub(super) fn show_links() -> Vec<Check> {
    const NAME: &str = "pad_show_links";
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check(NAME, Err(why))];
    }
    let (rb, lb) = (keys(&[Key::NextTab]), keys(&[Key::PrevTab]));
    // The left stick's click, which shows the cursor's action on the
    // other tab (`pad_menu::SHOW_BUTTON`); the bumpers only step the tabs.
    let show = super::pad_sections::raw(&[pad_menu::SHOW_DOWN]);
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
    if !hinted(
        &stack,
        &mut assets,
        &vm,
        pad_menu::SHOW_BUTTON,
        pad_menu::SHOW_IN_BINDINGS,
    ) {
        findings.push("the panel does not hint RS click Show in Bindings".to_string());
    }
    // RB under the panel carries nothing, and steps no tab either.
    stack.step(&mut assets, &vm, &rb);
    steps(&mut stack, &mut assets, &vm, 2);
    if top(&stack) != pad_presets::NAME {
        findings.push(format!("RB under the panel showed {}", top(&stack)));
    }
    stack.step(&mut assets, &vm, &show);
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
    // From that row LB only steps to the Layout tab, as it changes tabs
    // everywhere else in the menu (review D12), and hints Tabs.
    if hinted(&stack, &mut assets, &vm, LB, pad_menu::SHOW_ON_LAYOUT) {
        findings.push("the Bindings row hints LB Show on Layout".to_string());
    }
    stack.step(&mut assets, &vm, &lb);
    steps(&mut stack, &mut assets, &vm, 3);
    let back = (top(&stack), stack.focused().map(str::to_string));
    if back.0 != pad_presets::NAME || back.1.as_deref() == Some("BTN_PAD_RightTrigger") {
        findings.push(format!("Kick's row's LB showed {back:?}"));
    }
    // RB's callout focused: its panel opened and closed again.
    stack.press("BTN_PAD_RightTrigger");
    steps(&mut stack, &mut assets, &vm, 2);
    stack.step(&mut assets, &vm, &keys(&[Key::Back]));
    steps(&mut stack, &mut assets, &vm, 2);
    // The page's focused callout: the left stick's click shows its button's first action.
    if !hinted(
        &stack,
        &mut assets,
        &vm,
        pad_menu::SHOW_BUTTON,
        pad_menu::SHOW_IN_BINDINGS,
    ) || !(stack.hints(&mut assets, &vm).iter())
        .any(|hint| hint.buttons == [LB, RB] && hint.words == crate::strings::TABS.as_bytes())
    {
        findings.push(
            "the focused callout does not hint RS click Show in Bindings and the bumpers Tabs"
                .to_string(),
        );
    }
    stack.step(&mut assets, &vm, &show);
    steps(&mut stack, &mut assets, &vm, 3);
    let (screen, row) = (top(&stack), bindings_row(&stack, &vm));
    if screen != pad_menu::BINDINGS || !row.starts_with("Kick") {
        findings.push(format!(
            "RS click on RB's callout showed {screen} on {row:?}"
        ));
    }
    stack.step(&mut assets, &vm, &lb);
    steps(&mut stack, &mut assets, &vm, 3);
    // The picker: the action under its cursor.
    stack.press("BTN_PAD_RightTrigger");
    steps(&mut stack, &mut assets, &vm, 2);
    stack.click_row(pad_presets::SLOTS, 0);
    steps(&mut stack, &mut assets, &vm, 2);
    if !hinted(
        &stack,
        &mut assets,
        &vm,
        pad_menu::SHOW_BUTTON,
        pad_menu::SHOW_IN_BINDINGS,
    ) {
        findings.push("the picker does not hint RS click Show in Bindings".to_string());
    }
    let picked = stack
        .list_at(pad_presets::PICKS)
        .and_then(|(_, at)| {
            let list = stack.state_of(pad_presets::PICKS, &vm)?.list?;
            Some(String::from_utf8_lossy(&list.rows.get(at)?.text).into_owned())
        })
        .unwrap_or(String::new());
    stack.step(&mut assets, &vm, &show);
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
    // The left stick's click on a bound row shows it on the Layout tab,
    // its button's callout focused, as a right click does, and the row
    // hints it; on the row of no binding it hints nothing and does nothing.
    // View opens the presets there (`pad_menu::PRESETS_BUTTON`).
    const VIEW: &str = pad_menu::SHOW_BUTTON;
    let click = super::pad_sections::raw(&[pad_menu::SHOW_DOWN]);
    let mut viewed = Stack::new(crate::screens::open);
    viewed.open(&format!("{}:kick", pad_menu::BINDINGS), &vm);
    steps(&mut viewed, &mut assets, &vm, 3);
    let hint = hinted(&viewed, &mut assets, &vm, VIEW, pad_menu::SHOW_ON_LAYOUT);
    viewed.step(&mut assets, &vm, &click);
    steps(&mut viewed, &mut assets, &vm, 3);
    let shown = (top(&viewed), viewed.focused().map(str::to_string));
    if !hint || shown.0 != pad_presets::NAME || shown.1.as_deref() != Some("BTN_PAD_RightTrigger") {
        findings.push(format!(
            "Kick's row: RS click hinted {hint}, showed {shown:?}"
        ));
    }
    let mut unbound = Stack::new(crate::screens::open);
    unbound.open(&format!("{}:jump", pad_menu::BINDINGS), &vm);
    steps(&mut unbound, &mut assets, &vm, 3);
    let hint = hinted(&unbound, &mut assets, &vm, VIEW, pad_menu::SHOW_ON_LAYOUT);
    unbound.step(&mut assets, &vm, &click);
    steps(&mut unbound, &mut assets, &vm, 3);
    if hint || top(&unbound) != pad_menu::BINDINGS {
        findings.push(format!(
            "Jump unbound: RS click hinted {hint}, showed {}",
            top(&unbound)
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
    // LB steps to the Layout tab and lights no callout (review D12).
    if top(&second) != pad_presets::NAME
        || second
            .focused()
            .is_some_and(|tag| tag.starts_with("BTN_PAD_"))
    {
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

/// The chord modifier's callout names its button after "Chord modifier",
/// as the other callouts' "LB: ..." lines do: "Chord modifier (LB)" on LB
/// by default; rebound to LT, "Chord modifier (LT)" on LT's callout and
/// none on LB's.
pub(super) fn chord_named() -> Vec<Check> {
    let vm = view("default");
    let rows = set_rows(&vm.pad_keys);
    let chorded = |rows: &[KeyRow], button: &str| -> Vec<String> {
        (pad_presets::callouts(rows, rows, &vm).iter())
            .find(|callout| callout.button == button)
            .map(|callout| {
                (callout.alone.iter().chain(&callout.chorded))
                    .map(|segment| fmt_odyssey::code_page(&segment.words))
                    .collect()
            })
            .unwrap_or_else(Vec::new)
    };
    let has = |lines: &[String], words: &str| lines.iter().any(|line| line == words);
    let mut rebound = rows.clone();
    set_row(
        &mut rebound,
        row("modifier", "Chord modifier", "LeftTrigger2"),
    );
    let lb = chorded(&rows, "LeftTrigger");
    let lb_after = chorded(&rebound, "LeftTrigger");
    let lt_after = chorded(&rebound, "LeftTrigger2");
    vec![check(
        "pad_chord_named",
        if !has(&lb, "Chord modifier (LB)") {
            Err(format!("LB's lines {lb:?}"))
        } else if !has(&lt_after, "Chord modifier (LT)") {
            Err(format!("rebound to LT, LT's lines {lt_after:?}"))
        } else if lb_after
            .iter()
            .any(|line| line.starts_with("Chord modifier"))
        {
            Err(format!("rebound to LT, LB's lines {lb_after:?}"))
        } else {
            Ok("\"Chord modifier (LB)\", and \"(LT)\" on LT once rebound".into())
        },
    )]
}

/// The Layout shows one set of controls at a time (`control_sets`):
/// - Jedi Academy's has none of Classic's own actions, though Classic's
///   mod id has dots (`kjk.kotor.classic_rtwp`, once read as `kjk`, and so
///   shown in every set).
/// - Classic's has its own, and not the game's own it turns off: a button
///   with nothing else says None, as an unbound one does.
/// - A mod's own set (`[controls]`) that leaves out all the game's own has
///   only its mod's controls.
/// - The switch's pick (`ViewModel::pad_set_view`) shows its set whatever
///   set is in force.
pub(super) fn mode_controls() -> Vec<Check> {
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_layout_mode_controls", Err(why))];
    }
    const CLASSIC: &str = "kjk.kotor.classic_rtwp";
    const SHIP: &str = "starship";
    let mut vm = view("default");
    vm.pad_keys.push(row("", "Classic KOTOR", ""));
    vm.pad_keys.push(row(
        &format!("modpad.{CLASSIC}.queue_clear"),
        "Clear action queue",
        "East",
    ));
    vm.pad_keys.push(row("", "Starship", ""));
    vm.pad_keys
        .push(row(&format!("modpad.{SHIP}.boost"), "Boost", "South"));
    let set = |id: &str, name: &str, off: &[&str], all_off: bool| crate::vm::PadSet {
        id: id.into(),
        name: name.into(),
        off: off.iter().map(|name| name.to_string()).collect(),
        all_off,
        mods: if id == "ja" {
            Vec::new()
        } else {
            vec![id.into()]
        },
        ..Default::default()
    };
    vm.pad_sets = vec![
        set("ja", "Jedi Academy", &[], false),
        set(
            CLASSIC,
            "Classic KOTOR",
            &["jump", "crouch", "bar_1"],
            false,
        ),
        set(SHIP, "Starship", &[], true),
    ];
    vm.party = vec![Default::default()];
    let shown = |vm: &ViewModel, assets: &mut Fake| -> Vec<(String, String)> {
        let mut stack = Stack::new(crate::screens::open);
        stack.open(pad_presets::NAME, vm);
        stack.step(assets, vm, &keys(&[]));
        stack.step(assets, vm, &keys(&[]));
        stack
            .state_of("PAD_DIAGRAM", vm)
            .and_then(|state| state.text)
            .map(|text| pad_diagram::read(&text))
            .map_or_else(Vec::new, |shown| {
                (shown.callouts.iter())
                    .filter(|callout| ["East", "South"].contains(&callout.button.as_str()))
                    .map(|callout| {
                        let (one, two) = said(callout);
                        (
                            callout.button.clone(),
                            format!("{one} {two}").trim().to_string(),
                        )
                    })
                    .collect()
            })
    };
    let says = |shown: &[(String, String)], button: &str| {
        (shown.iter())
            .find(|(on, _)| on == button)
            .map(|(_, words)| words.clone())
            .unwrap_or_else(String::new)
    };
    let with = |set: &str, view: &str| {
        let mut vm = vm.clone();
        vm.pad_set = set.into();
        vm.pad_set_view = view.into();
        vm
    };
    let knight = shown(&with("ja", ""), &mut assets);
    let classic = shown(&with(CLASSIC, ""), &mut assets);
    let ship = shown(&with("ja", SHIP), &mut assets);
    let knight_ok = says(&knight, "East").contains("Crouch")
        && !says(&knight, "East").contains("Clear action queue")
        && says(&knight, "South").contains("Jump")
        && !says(&knight, "South").contains("Boost");
    let classic_ok = says(&classic, "East").contains("Clear action queue")
        && !says(&classic, "East").contains("Crouch")
        && says(&classic, "South") == "None";
    let ship_ok = says(&ship, "South") == "Boost" && says(&ship, "East") == "None";
    vec![check(
        "pad_layout_mode_controls",
        expect(
            &format!("Jedi Academy {knight:?}; Classic {classic:?}; Starship picked {ship:?}"),
            knight_ok && classic_ok && ship_ok,
        )
        .map(|()| "the Layout shows one set of controls at a time".into()),
    )]
}

/// The switch of sets of controls in the title bar (`control_sets`), on
/// the Layout tab and the Bindings tab alike:
/// - with one set it is hidden, and the right stick's click does nothing;
/// - with two or three it names the one shown, and its click and the
///   right stick's click open a dropdown of them all, whose row picks its
///   set (`PAD_SET_VIEW`), never the combat mode, and closes it;
/// - the Bindings list has only the set shown: Starship's has its Boost and
///   none of the game's own controls, Jedi Academy's the game's and not
///   Boost.
pub(super) fn set_switch() -> Vec<Check> {
    use crate::screens::control_sets::{BOX, DOWN, DROP};
    const CLASSIC: &str = "kjk.kotor.classic_rtwp";
    let set = |id: &str, name: &str, all_off: bool| crate::vm::PadSet {
        id: id.into(),
        binds: !all_off,
        name: name.into(),
        all_off,
        mods: if id == "ja" {
            Vec::new()
        } else {
            vec![id.into()]
        },
        ..Default::default()
    };
    let with = |sets: Vec<crate::vm::PadSet>, picked: &str| {
        let mut vm = view("default");
        vm.pad_keys.push(row("", "Starship", ""));
        vm.pad_keys
            .push(row("modpad.starship.boost", "Boost", "South"));
        vm.pad_sets = sets;
        vm.pad_set = "ja".into();
        vm.pad_set_view = picked.into();
        vm.pad_playing = true;
        vm
    };
    let two = || {
        vec![
            set("ja", "Jedi Academy", false),
            set(CLASSIC, "Classic", false),
        ]
    };
    let three = || {
        let mut sets = two();
        sets.push(set("starship", "Starship", true));
        sets
    };
    let mut seen = Vec::new();
    let mut good = true;
    for tab in [pad_presets::NAME, pad_menu::BINDINGS] {
        let open = |vm: &ViewModel| crate::screens::open(tab, vm);
        let state = |screen: &dyn crate::screen::Screen, tag: &str, vm: &ViewModel| {
            screen.state(&button(tag, [0, 0, 1, 1], b""), vm)
        };
        let words = |state: &crate::paint::ControlState| {
            (state.list.as_ref())
                .and_then(|list| list.rows.first())
                .map(|row| {
                    let aside = row.aside.first().cloned().unwrap_or_else(Vec::new);
                    let value = row.value.clone().unwrap_or_else(Vec::new);
                    String::from_utf8_lossy(&[aside, row.text.clone(), value].concat()).into_owned()
                })
                .unwrap_or_else(String::new)
        };
        // One set: hidden, and the right stick's click is not the switch's.
        let one = with(vec![set("ja", "Jedi Academy", false)], "");
        let Some(mut screen) = open(&one) else {
            return vec![check("pad_set_switch", Err(format!("{tab} did not open")))];
        };
        let hidden_one = state(screen.as_ref(), BOX, &one).hidden;
        let mut out = Vec::new();
        screen.raw(DOWN, &one, &mut out);
        let one_ok = hidden_one && set_of(&out).is_empty();
        // Two: the one shown named, and either way opens the dropdown, whose
        // row picks the other, never the combat mode.
        let pair = with(two(), "");
        let Some(mut screen) = open(&pair) else {
            return vec![check("pad_set_switch", Err(format!("{tab} did not open")))];
        };
        let box_two = state(screen.as_ref(), BOX, &pair);
        let mut by_stick = Vec::new();
        screen.raw(DOWN, &pair, &mut by_stick);
        let stick_opens = !state(screen.as_ref(), DROP, &pair).hidden;
        let mut picked = Vec::new();
        screen.row(DROP, 1, &pair, &mut picked);
        let stick_shut = state(screen.as_ref(), DROP, &pair).hidden;
        let mut by_click = Vec::new();
        screen.row(BOX, 0, &pair, &mut by_click);
        let click_opens = !state(screen.as_ref(), DROP, &pair).hidden;
        let two_ok = !box_two.hidden
            && words(&box_two).contains("Jedi Academy")
            && !words(&box_two).contains("Classic")
            && by_stick.is_empty()
            && by_click.is_empty()
            && stick_opens
            && stick_shut
            && click_opens
            && set_of(&picked) == picks(CLASSIC, CLASSIC);
        // Three: a dropdown, whose row picks its set and closes it.
        let trio = with(three(), "");
        let Some(mut screen) = open(&trio) else {
            return vec![check("pad_set_switch", Err(format!("{tab} did not open")))];
        };
        let closed = state(screen.as_ref(), DROP, &trio).hidden;
        let mut out = Vec::new();
        screen.raw(DOWN, &trio, &mut out);
        let opened = !state(screen.as_ref(), DROP, &trio).hidden
            && (state(screen.as_ref(), DROP, &trio).list.as_ref())
                .is_some_and(|list| list.rows.len() == 3);
        let mut chose = Vec::new();
        screen.row(DROP, 2, &trio, &mut chose);
        let shut = state(screen.as_ref(), DROP, &trio).hidden;
        let three_ok =
            closed && out.is_empty() && opened && set_of(&chose) == picks("starship", "ja") && shut;
        good &= one_ok && two_ok && three_ok;
        seen.push(format!(
            "{tab}: one {one_ok}, two {two_ok} ({:?}), three {three_ok} (closed {closed}, opened {opened}, shut {shut})",
            words(&box_two)
        ));
    }
    // The Bindings list has only the set shown.
    let listed = |vm: &ViewModel| -> Vec<String> {
        crate::screens::open(pad_menu::BINDINGS, vm)
            .map(|screen| screen.state(&button("LST_EventList", [0, 0, 1, 1], b""), vm))
            .and_then(|state| state.list)
            .map(|list| {
                (list.rows.iter())
                    .map(|row| String::from_utf8_lossy(&row.text).into_owned())
                    .collect()
            })
            .unwrap_or_else(Vec::new)
    };
    let ship = listed(&with(three(), "starship"));
    let academy = listed(&with(three(), ""));
    let has = |rows: &[String], words: &str| rows.iter().any(|row| row.contains(words));
    let list_ok = has(&ship, "Boost")
        && !has(&ship, "Jump")
        && has(&academy, "Jump")
        && !has(&academy, "Boost");
    good &= list_ok;
    seen.push(format!(
        "Bindings list: Starship {ship:?}, Jedi Academy has Jump {}",
        has(&academy, "Jump")
    ));
    vec![check(
        "pad_set_switch",
        expect(&seen.join("; "), good).map(|()| "the switch is a dropdown of two sets or more, hides with one, and the Bindings list follows it".into()),
    )]
}

/// The settings `intents` set, but the Layout tab's page told to the game.
fn set_of(intents: &[Intent]) -> Vec<(String, String)> {
    set(intents)
}

/// What picking the set `view` on the switch sets: the set shown, and the
/// one whose bindings are then in use.
fn picks(view: &str, live: &str) -> Vec<(String, String)> {
    use crate::screens::key_mapping::{PAD_SET_LIVE, PAD_SET_VIEW};
    vec![
        (PAD_SET_VIEW.to_string(), view.to_string()),
        (PAD_SET_LIVE.to_string(), live.to_string()),
    ]
}

/// The Custom bindings are named after their mode, as Default is, without the
/// brackets at its name's end. With one set, by themselves.
pub(super) fn custom_names_mode() -> Vec<Check> {
    const NAME: &str = "pad_custom_names_mode";
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check(NAME, Err(why))];
    }
    let mut said = |sets: &[(&str, &str)], shown: &str| {
        let mut vm = view("");
        vm.pad_keys = rows(&[("jump", "none")]);
        vm.pad_base = "default".into();
        vm.pad_matched = Vec::new();
        vm.pad_sets = (sets.iter())
            .map(|(id, name)| crate::vm::PadSet {
                id: (*id).into(),
                name: (*name).into(),
                binds: true,
                ..Default::default()
            })
            .collect();
        vm.pad_set = shown.into();
        let mut stack = Stack::new(crate::screens::open);
        stack.open(pad_presets::NAME, &vm);
        stack.step(&mut assets, &vm, &keys(&[]));
        words(&stack, "LBL_NAME", &vm)
    };
    let both = [("ja", "Advanced"), ("classic", "Classic (RTwP)")];
    let (academy, classic) = (said(&both, "ja"), said(&both, "classic"));
    let alone = said(&both[..1], "ja");
    let good =
        academy == "Advanced Custom" && classic == "Classic Custom" && alone == "Custom bindings";
    let seen = format!("{academy:?}; {classic:?}; {alone:?}");
    vec![check(NAME, expect(&seen, good).map(|()| seen.clone()))]
}

/// Mouse and Keyboard's Bindings tab has the switch of sets of controls too,
/// with keys of each set's own (`PadSet::keys`): the set picked leaves out
/// what a key does nothing for, names what another action does there, marks a
/// key one of the mode's own is on, and lists those, which open the key entry
/// as any does. The Settings tab has no switch, and the page opens on the mode in force.
pub(super) fn keys_switch() -> Vec<Check> {
    use crate::screens::control_sets::{BOX, DOWN, DROP};
    const NAME: &str = "keys_set_switch";
    let mut vm = view("default");
    vm.keys = vec![
        row("jump", "Jump", "Space"),
        row("left", "Strafe left", "KeyA"),
        row("use", "Use", "KeyE"),
        row("map", "Map", "KeyM"),
        row("", "Classic", ""),
        row("modkey.classic.key_pause", "Pause", "Space"),
        row("modkey.classic.key_next", "Next target", "KeyE"),
    ];
    let pair = |one: &str, two: &str| (one.to_string(), two.to_string());
    vm.pad_sets = vec![
        crate::vm::PadSet {
            id: "ja".into(),
            name: "Jedi Academy".into(),
            binds: true,
            ..Default::default()
        },
        crate::vm::PadSet {
            id: "classic".into(),
            name: "Classic".into(),
            binds: true,
            mods: vec!["classic".into()],
            sections: vec![("Game".into(), vec!["key_pause".into()])],
            keys: crate::vm::KeySet {
                off: vec!["jump".into()],
                named: vec![pair("left", "Turn camera left")],
                ..Default::default()
            },
            ..Default::default()
        },
    ];
    vm.pad_set = "ja".into();
    let open = |name: &str, vm: &ViewModel| crate::screens::open(name, vm);
    let (Some(mut keys), Some(mouse)) = (open("options_keymap", &vm), open("options_mouse", &vm))
    else {
        return vec![check(NAME, Err("Mouse and Keyboard did not open".into()))];
    };
    let state = |screen: &dyn crate::screen::Screen, tag: &str, vm: &ViewModel| {
        screen.state(&button(tag, [0, 0, 1, 1], b""), vm)
    };
    let list = |screen: &dyn crate::screen::Screen, vm: &ViewModel| -> Vec<String> {
        state(screen, "LST_EventList", vm)
            .list
            .map_or_else(Vec::new, |list| {
                (list.rows.iter())
                    .map(|row| {
                        let aside = row.aside.first().cloned().unwrap_or_else(Vec::new);
                        String::from_utf8_lossy(&[row.text.clone(), aside].concat()).into_owned()
                    })
                    .collect()
            })
    };
    let has = |rows: &[String], words: &str| rows.iter().any(|row| row.contains(words));
    let academy = list(keys.as_ref(), &vm);
    // Opened after the controller menu showed another mode: back on the one
    // in force, once; else nothing is sent.
    let mut fresh = Vec::new();
    keys.advance(0.0, &mut fresh);
    let quiet = fresh.is_empty();
    let mut left = vm.clone();
    left.pad_set_view = "classic".into();
    if let Some(mut again) = open("options_keymap", &left) {
        again.advance(0.0, &mut fresh);
        again.advance(0.0, &mut fresh);
    }
    let on_mode = set(&fresh) == [pair(crate::screens::key_mapping::PAD_SET_VIEW, "")];
    let mut out = Vec::new();
    keys.raw(DOWN, &vm, &mut out);
    let opens = !state(keys.as_ref(), DROP, &vm).hidden;
    keys.row(DROP, 1, &vm, &mut out);
    let picked = set_of(&out) == picks("classic", "classic");
    let mut classic_vm = vm.clone();
    classic_vm.pad_set_view = "classic".into();
    let classic = list(keys.as_ref(), &classic_vm);
    let mut pressed = Vec::new();
    if let Some(at) = classic.iter().position(|row| row == "Pause") {
        keys.row("LST_EventList", at, &classic_vm, &mut pressed);
    }
    let good = has(&academy, "Jump")
        && has(&academy, "Strafe left")
        && !has(&academy, "nothing")
        && !has(&academy, "Pause")
        && !has(&classic, "Jump")
        && has(&classic, "Turn camera left")
        && has(&classic, "Use(does nothing on this key)")
        && has(&classic, "Map")
        && has(&classic, "Pause")
        && matches!(&pressed[..], [Intent::OpenFor("key_entry", key)] if key == "modkey.classic.key_pause")
        && on_mode
        && quiet
        // Under its own section of the mode's.
        && classic.windows(2).any(|rows| rows == ["Game", "Pause"])
        && opens
        && picked
        && !state(keys.as_ref(), BOX, &vm).hidden
        && state(mouse.as_ref(), BOX, &vm).hidden;
    let seen = format!(
        "Jedi Academy {academy:?}, Classic {classic:?}; on the mode {on_mode}, opens {opens}, picked {picked}, Pause pressed {pressed:?}"
    );
    vec![check(NAME, expect(&seen, good).map(|()| seen.clone()))]
}

/// Default is named after the mode of the set shown, without what its name
/// has in brackets, and by itself with one set alone.
pub(super) fn default_names_mode() -> Vec<Check> {
    use crate::screens::key_mapping::preset_title;
    let mut vm = view("default");
    let alone = preset_title(&vm, "default");
    let set = |id: &str, name: &str| crate::vm::PadSet {
        id: id.into(),
        name: name.into(),
        binds: true,
        ..Default::default()
    };
    vm.pad_sets = vec![set("ja", "Jedi Academy"), set("classic", "Classic (RTwP)")];
    vm.pad_set = "ja".into();
    let academy = preset_title(&vm, "default");
    let other = preset_title(&vm, "lt_block");
    vm.pad_set_view = "classic".into();
    let classic = preset_title(&vm, "default");
    let seen = [alone, academy, classic, other];
    vec![check(
        "pad_default_names_mode",
        expect(
            &format!("{seen:?}"),
            seen.each_ref().map(|title| title.as_deref())
                == [
                    Some("Default"),
                    Some("Jedi Academy Default"),
                    Some("Classic Default"),
                    Some("LT Block"),
                ],
        )
        .map(|()| "each mode's Default by its mode's name".into()),
    )]
}

/// Co-op ready and Accept a join request have no line on a callout, beside another
/// action or alone.
pub(super) fn ready_gives_way() -> Vec<Check> {
    let words = |setup: &str| {
        let mut vm = view("default");
        let mut rows = vm.pad_keys.clone();
        for (action, label, key) in [
            ("ready", "Co-op ready", "LB+Select"),
            ("accept_call", "Accept a join request", "LB+Select"),
            ("bar_setup", "Action bar setup", setup),
        ] {
            rows.retain(|row| row.action != action);
            rows.push(row(action, label, key));
        }
        vm.pad_keys.clone_from(&rows);
        (pad_presets::callouts(&rows, &rows, &vm).iter())
            .filter(|callout| callout.button == "Select")
            .flat_map(|callout| callout.chorded.clone())
            .map(|segment| String::from_utf8_lossy(&segment.words).into_owned())
            .collect::<Vec<_>>()
            .join(" / ")
    };
    let (beside, alone) = (words("LB+Select"), words(""));
    let good = beside.contains("Action bar setup")
        && !beside.contains("ready")
        && !beside.contains("Accept")
        && !alone.contains("ready")
        && !alone.contains("Accept")
        && !alone.contains(" or ");
    let said = format!("beside it {beside:?}, alone {alone:?}");
    vec![check(
        "pad_ready_gives_way",
        expect(&said, good).map(|()| said.clone()),
    )]
}

/// The Mode box is as wide in every mode, on both tabs, at each window's size,
/// and its words fit it. A mod's name too long for it is cut, and shortens no
/// other mode's. Its dropdown is drawn after everything else, so that a list of
/// three modes covers the page's boxes under it.
pub(super) fn mode_box_keeps_size() -> Vec<Check> {
    use crate::screens::control_sets::{BOX, DROP, FILL};
    let mut under = Vec::new();
    let mut assets = Fake::new();
    let made = layouts(&mut assets);
    // Both tabs with a title bar with room for the box.
    let title = fmt_odyssey::gui::Control {
        tag: "LBL_TITLE".into(),
        extent: fmt_odyssey::gui::Rect {
            left: 0,
            top: 0,
            width: 760,
            height: 24,
        },
        ..Default::default()
    };
    for gui in assets.layouts.values_mut() {
        gui.controls.retain(|control| control.tag != title.tag);
        gui.controls.push(title.clone());
    }
    let mut vm = view("default");
    let sets = |third: &str| {
        [
            ("ja", "Jedi Academy"),
            ("classic", "Classic (RTwP)"),
            ("racer", third),
        ]
        .map(|(id, name)| crate::vm::PadSet {
            id: id.into(),
            name: name.into(),
            binds: true,
            ..Default::default()
        })
        .to_vec()
    };
    // The letters of the test's font are narrow.
    let long = &"The Outer Rim Swoop Bike Racing Championship ".repeat(20);
    let mut seen = Vec::new();
    for third in ["A racing mode", long.as_str()] {
        vm.pad_sets = sets(third);
        for page in [pad_presets::NAME, crate::screens::pad_menu::BINDINGS] {
            for window in [(1280.0, 720.0), (800.0, 600.0), (1920.0, 1080.0)] {
                let mut stack = Stack::new(crate::screens::open);
                let boxes = ["ja", "classic", "racer", "ja"].map(|mode| {
                    vm.pad_set = mode.into();
                    if !stack.is_open() {
                        stack.open(page, &vm);
                    }
                    let input = crate::input::UiInput {
                        window,
                        ..keys(&[])
                    };
                    for _ in 0..3 {
                        stack.step(&mut assets, &vm, &input);
                    }
                    let at = (stack.extent_of(BOX)).map_or((0, 0), |at| (at.left, at.width));
                    let row = (stack.state_of(BOX, &vm))
                        .and_then(|state| state.list?.rows.into_iter().next())
                        .map_or_else(Vec::new, |row| row.text);
                    (at, String::from_utf8_lossy(&row).into_owned())
                });
                let last: Vec<String> = (stack.layout_shown().into_iter())
                    .flat_map(|gui| gui.controls.iter().rev().take(2))
                    .map(|control| control.tag.clone())
                    .collect();
                if last != [DROP, FILL] {
                    under.push((page, window.0, last));
                }
                seen.push((page, window.0, third == long.as_str(), boxes));
            }
        }
    }
    let good = made.is_ok()
        && (seen.iter())
            .all(|(.., boxes)| boxes[0].0.1 > 0 && boxes.iter().all(|(at, _)| *at == boxes[0].0))
        // The built-in modes' words are the same beside a long name, which is cut.
        && (seen.iter()).all(|(page, window, long, boxes)| {
            (seen.iter())
                .filter(|(other, at, ..)| other == page && at == window)
                .all(|(.., beside)| (0..2).all(|mode| beside[mode].1 == boxes[mode].1))
                && boxes[2].1.ends_with("...") == *long
        });
    let good = good && under.is_empty();
    let said = format!("under others {under:?}; {seen:?}");
    vec![check(
        "pad_mode_box_keeps_size",
        expect(&said, good).map(|()| said.clone()),
    )]
}

/// A set's own sections (`PadSet::sections`): a new one before the game's, with
/// a control of the game's moved there; one of the game's with the set's first;
/// what none names under the mod's name. The picker has the list's order. A set
/// with none lists the game's as they are.
pub(super) fn own_sections() -> Vec<Check> {
    use crate::screens::key_mapping::listed_groups;
    let mut vm = view("default");
    vm.pad_keys.push(row("", "Racer", ""));
    for id in ["boost", "horn", "look_back"] {
        vm.pad_keys
            .push(row(&format!("modpad.racer.{id}"), id, "none"));
    }
    let set = |id: &str, mods: &[&str], sections: &[(&str, &[&str])]| crate::vm::PadSet {
        id: id.into(),
        name: id.into(),
        mods: mods.iter().map(|id| id.to_string()).collect(),
        sections: (sections.iter())
            .map(|(name, own)| {
                let own = own.iter().map(|id| id.to_string()).collect();
                (name.to_string(), own)
            })
            .collect(),
        ..Default::default()
    };
    vm.pad_sets = vec![
        set("ja", &[], &[]),
        set(
            "racer",
            &["racer"],
            &[("Driving", &["boost", "kick"]), ("camera", &["look_back"])],
        ),
    ];
    let of = |vm: &ViewModel| {
        let groups = listed_groups(vm);
        let tap = pad_presets::Slot {
            chorded: false,
            held: false,
            wheel: false,
        };
        let picked: Vec<String> = (pad_presets::shown_picks(vm, &vm.pad_keys, tap).iter())
            .filter_map(|pick| match pick {
                pad_presets::Pick::Heading(words) => Some(words.clone()),
                _ => None,
            })
            .collect();
        (groups, picked)
    };
    vm.pad_set = "ja".into();
    let (plain, _) = of(&vm);
    vm.pad_set = "racer".into();
    let (own, picked) = of(&vm);
    let at = |name: &str| own.iter().position(|(heading, _)| heading == name);
    let actions = |name: &str| at(name).map_or(&[][..], |at| &own[at].1);
    let kick = |groups: &[(String, Vec<String>)]| -> Vec<String> {
        (groups.iter())
            .filter(|(_, actions)| actions.iter().any(|action| action == "kick"))
            .map(|(heading, _)| heading.clone())
            .collect()
    };
    let headings: Vec<String> = own.iter().map(|(heading, _)| heading.clone()).collect();
    let good = actions("Driving") == ["modpad.racer.boost", "kick"]
        && actions("Racer") == ["modpad.racer.horn"]
        && actions("Camera").first().map(String::as_str) == Some("modpad.racer.look_back")
        && at("Racer") < at("Driving")
        && at("Driving") < at("Movement")
        && kick(&own) == ["Driving"]
        && kick(&plain) == ["Combat"]
        && !plain
            .iter()
            .any(|(heading, _)| heading == "Driving" || heading == "Racer")
        && picked == headings;
    vec![check(
        "pad_own_sections",
        expect(
            &format!("racer's {own:?}, picked {picked:?}; Jedi Academy's {plain:?}"),
            good,
        )
        .map(|()| format!("a mod's sections: {headings:?}")),
    )]
}

/// The Bindings list colours a mode's own control the preset has otherwise than
/// Default (in the presets' colour), as it does the game's, and not one it has
/// where Default does. The cursor's row says what Default has ("(Default: A)"),
/// a game's control or a mode's, and none that has the same.
pub(super) fn own_tinted() -> Vec<Check> {
    const NAME: &str = "pad_own_tinted";
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check(NAME, Err(why))];
    }
    let mut vm = view("lt_block");
    vm.pad_keys.clone_from(&vm.pad_presets[1].1);
    let own = |boost: &str| {
        [
            row("", "Racer", ""),
            row("modpad.racer.boost", "Boost", boost),
            row("modpad.racer.horn", "Horn", "Start"),
        ]
    };
    vm.pad_keys.extend(own("LB+North"));
    vm.pad_presets[0].1.extend(own("South"));
    vm.pad_presets[1].1.extend(own("LB+North"));
    let mut stack = Stack::new(crate::screens::open);
    stack.open(pad_menu::BINDINGS, &vm);
    for _ in 0..2 {
        stack.step(&mut assets, &vm, &keys(&[]));
    }
    let rows = (stack.state_of("LST_EventList", &vm))
        .and_then(|state| state.list)
        .map_or_else(Vec::new, |list| list.rows);
    let tint = |words: &str| -> Option<Option<[f32; 3]>> {
        (rows.iter())
            .find(|row| row.text == words.as_bytes())
            .map(|row| row.tint)
    };
    let preset = pad_presets::preset_tint(&vm);
    let seen = [tint("Boost"), tint("Horn")];
    // The words right after each row's own while it has the cursor, the
    // pictures as `#`. None stand among its buttons' (`Row::aside`).
    let mut among = false;
    let mut said = std::collections::BTreeMap::new();
    for _ in 0..rows.len() {
        let at = (stack.state_of("LST_EventList", &vm))
            .and_then(|state| state.list)
            .map_or_else(Vec::new, |list| list.rows);
        for (now, before) in at.iter().zip(&rows) {
            let shown = |words: &[u8]| {
                String::from_utf8_lossy(words).replace(char::from(crate::paint::BUTTON_MARK), "#")
            };
            among |= (now.aside.iter()).any(|words| shown(words).contains("Default"));
            if let Some(beside) = &now.beside {
                let name = String::from_utf8_lossy(&before.text).into_owned();
                said.insert(name, (shown(&beside.words), beside.buttons.last().cloned()));
            }
        }
        stack.step(&mut assets, &vm, &keys(&[Key::Down]));
        stack.step(&mut assets, &vm, &keys(&[]));
    }
    let has = |name: &str, button: &str| {
        said.get(name).is_some_and(|(words, last)| {
            words == "(Default: #)" && last.as_deref().is_some_and(|last| last.ends_with(button))
        })
    };
    let hinted = !among
        && has("Boost", "_south")
        && said.keys().any(|name| name.starts_with("Block"))
        && !said.contains_key("Horn")
        && !said.contains_key("Jump");
    vec![check(
        NAME,
        expect(
            &format!("{seen:?}; beside the cursor's row {said:?}"),
            seen == [Some(Some(preset)), Some(None)] && hinted,
        )
        .map(|()| "a control Default has otherwise is coloured, and says where".into()),
    )]
}

/// A save as a new preset opens the box that names it, on both tabs: one press
/// of A keeps the name it offers, Back changes nothing, and what is typed takes
/// its place. A save into a preset that has a name opens none.
pub(super) fn named_after_save() -> Vec<Check> {
    use crate::vm::PadSaved;
    const NAME: &str = "pad_named_after_save";
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check(NAME, Err(why))];
    }
    let mut seen = Vec::new();
    let mut good = true;
    for screen in [pad_presets::NAME, pad_menu::BINDINGS] {
        for (how, asks) in [
            (PadSaved::As, true),
            (PadSaved::New, true),
            (PadSaved::To, false),
            (PadSaved::Over, false),
        ] {
            for (key, sent) in [(Key::Activate, true), (Key::Back, false)] {
                let mut vm = view("default");
                let mut stack = Stack::new(crate::screens::open);
                stack.open(screen, &vm);
                stack.step(&mut assets, &vm, &keys(&[]));
                vm.pad_customs = vec![Vec::new(), vm.pad_presets[0].1.clone()];
                vm.pad_custom_names = vec![String::new(), "Preset #1".into()];
                vm.pad_saved = Some((1, how, "custom_2".into()));
                for _ in 0..4 {
                    stack.step(&mut assets, &vm, &keys(&[]));
                }
                let opened = top(&stack) == pad_presets::RENAME;
                let mut intents = Vec::new();
                if opened {
                    for keys_in in [&[key][..], &[], &[]] {
                        intents.extend(stack.step(&mut assets, &vm, &keys(keys_in)).intents);
                    }
                }
                let named = set_of(&intents)
                    .into_iter()
                    .filter(|(name, _)| name == crate::screens::key_mapping::PAD_PRESET_RENAME)
                    .map(|(_, value)| value)
                    .collect::<Vec<_>>();
                let right = opened == asks
                    && top(&stack) == screen
                    && if asks && sent {
                        named == ["custom_2\nPreset #1"]
                    } else {
                        named.is_empty()
                    };
                if !right {
                    seen.push(format!(
                        "{screen} {how:?} {key:?}: opened {opened}, named {named:?}, then {}",
                        top(&stack)
                    ));
                }
                good &= right;
            }
        }
    }
    // A key pressed as the box opens does nothing: X, which opens the same box,
    // opened two, and a bumper swapped the tab under it.
    for key in [Key::Primary, Key::NextTab, Key::Activate] {
        let mut vm = view("default");
        let mut stack = Stack::new(crate::screens::open);
        stack.open(pad_presets::NAME, &vm);
        stack.step(&mut assets, &vm, &keys(&[]));
        vm.pad_customs = vec![vm.pad_presets[0].1.clone()];
        vm.pad_preset = "custom_1".into();
        vm.pad_saved = Some((1, PadSaved::As, "custom_1".into()));
        stack.step(&mut assets, &vm, &keys(&[key]));
        stack.step(&mut assets, &vm, &keys(&[key]));
        let screens: Vec<&str> = stack.screens().map(|screen| screen.0).collect();
        let once = screens
            .iter()
            .filter(|name| **name == pad_presets::RENAME)
            .count()
            <= 1
            && screens.first() == Some(&pad_presets::NAME)
            && screens.len() <= 2;
        good &= once;
        if !once {
            seen.push(format!("{key:?} as it opens: {screens:?}"));
        }
        // Named, the note says that name.
        stack.step(&mut assets, &vm, &keys(&[Key::Back]));
        vm.pad_custom_names = vec!["Duels".into()];
        stack.step(&mut assets, &vm, &keys(&[]));
        let note = stack
            .hint_note()
            .map(|(words, _)| String::from_utf8_lossy(&words).into_owned());
        if note.as_deref().is_some_and(|note| !note.contains("Duels")) {
            good = false;
            seen.push(format!("named Duels, the note says {note:?}"));
        }
    }
    vec![check(
        NAME,
        expect(&format!("wrong: {seen:?}"), good).map(|()| {
            "a new preset is named as it is saved, and one press keeps its number".into()
        }),
    )]
}

/// A mode's slots on the drawing have their whole names where those cost it
/// nothing, else all of them what they are for alone: never both on one
/// drawing, and the words never smaller than with the short names.
pub(super) fn slot_names_together() -> Vec<Check> {
    const SLOTS: [(&str, bool, &str, &str); 5] = [
        ("RightTrigger2", false, "Left target action", "Attack"),
        ("LeftTrigger2", false, "Middle target action", "Force power"),
        ("RightTrigger", false, "Right target action", "Grenade"),
        ("South", true, "Bar slot 1", "Self power"),
        ("East", true, "Bar slot 2", "Medpac"),
    ];
    let vm = view("default");
    let with = |whole: bool| {
        let rows = &vm.pad_presets[0].1;
        let mut callouts = pad_presets::callouts(rows, rows, &vm);
        for (button, chorded, name, does) in SLOTS {
            let named = if whole {
                format!("{name} ({does})")
            } else {
                does.to_string()
            };
            let segment = |words: String| pad_diagram::Segment {
                shorter: Vec::new(),
                slot: if whole { name.into() } else { Vec::new() },
                words: words.into_bytes(),
                accent: false,
                preset: false,
            };
            for callout in (callouts.iter_mut()).filter(|callout| callout.button == button) {
                if chorded {
                    callout.chorded = vec![segment(format!("With LB: {named}"))];
                } else {
                    callout.alone = vec![segment(named.clone())];
                }
            }
        }
        callouts
    };
    let (whole, short) = (with(true), with(false));
    let (mut wholes, mut shorts) = (0, 0);
    let mut wrong = Vec::new();
    for (width, height) in [
        (617.0, 242.0),
        (789.0, 349.0),
        (988.0, 366.0),
        (1480.0, 525.0),
        (2400.0, 900.0),
    ] {
        for (letter, line) in [(4.0, 8.0), (6.5, 13.0), (10.0, 17.0)] {
            let rect = [92.0, 186.0, width, height];
            let mut measure = Fixed { letter, line };
            let mut plan = |callouts: &[pad_diagram::Callout]| {
                pad_diagram::plan_kind(rect, callouts, crate::icons::Kind::Xbox, &mut measure)
            };
            let (plan, least) = (plan(&whole), plan(&short));
            let drawn: Vec<String> = (plan.labels.iter())
                .flat_map(|label| &label.lines)
                .flat_map(|(_, pieces)| pieces)
                .map(|piece| String::from_utf8_lossy(&piece.words).into_owned())
                .collect();
            let long = (drawn.iter())
                .filter(|words| words.contains(" target action") || words.contains("Bar slot "))
                .count();
            let all = (drawn.iter())
                .filter(|words| SLOTS.iter().any(|(.., does)| words.contains(does)))
                .count();
            if long == 0 {
                shorts += 1;
            } else {
                wholes += 1;
            }
            if (long != 0 && long != all) || plan.size < least.size - 0.001 {
                wrong.push(format!(
                    "{width}x{height}, letters {letter}: {long} of {all} whole, size {} to {}",
                    plan.size, least.size
                ));
            }
        }
    }
    vec![check(
        "pad_slot_names_together",
        expect(
            &format!("whole on {wholes} drawings, short on {shorts}; wrong: {wrong:?}"),
            wrong.is_empty() && wholes > 0 && shorts > 0,
        )
        .map(|()| format!("whole on {wholes} drawings, short on {shorts}, never both")),
    )]
}

/// A button's panel says how to pick another of what a slot on it has: Jedi
/// Academy's slots on LB with a face button, stepped by the D-pad's left and
/// right; not where nothing steps them, nor for a button with no slot.
pub(super) fn slot_notes() -> Vec<Check> {
    const NAME: &str = "pad_slot_notes";
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check(NAME, Err(why))];
    }
    let mut vm = view("default");
    for (action, key) in [
        ("bar_1", "LB+South"),
        ("second_set", "LB+RightTrigger:Hold"),
        ("bar_5", "SecondSet+South"),
        ("previous_item", "DPadLeft"),
        ("next_item", "DPadRight"),
    ] {
        set_row(&mut vm.pad_keys, row(action, action, key));
    }
    // The preset in use, whose page shows.
    let shown = |mut vm: ViewModel| {
        vm.pad_presets[0].1.clone_from(&vm.pad_keys);
        vm
    };
    let mut unbound = vm.clone();
    set_row(&mut unbound.pad_keys, row("next_item", "next_item", "none"));
    // With no Second set, its slots have no button.
    let mut one = vm.clone();
    set_row(&mut one.pad_keys, row("second_set", "second_set", "none"));
    let mut says = |vm: &ViewModel, button: &str| {
        let mut stack = Stack::new(crate::screens::open);
        stack.open(pad_presets::NAME, vm);
        stack.step(&mut assets, vm, &keys(&[]));
        stack.press(&format!("BTN_PAD_{button}"));
        for _ in 0..2 {
            stack.step(&mut assets, vm, &keys(&[]));
        }
        let rows = (stack.state_of(pad_presets::NOTE, vm))
            .and_then(|state| state.list)
            .map_or_else(Vec::new, |list| list.rows);
        // The two lines' pictures.
        (rows.windows(2))
            .find(|two| String::from_utf8_lossy(&two[0].text).starts_with("To change item: hold"))
            .map(|two| [two[0].buttons.clone(), two[1].buttons.clone()].concat())
    };
    let vm = shown(vm);
    let (unbound, one) = (shown(unbound), shown(one));
    // The chord modifier moved to LT, as the settings move its chords.
    let mut moved = vm.clone();
    for (action, key) in [
        ("modifier", "LeftTrigger2"),
        ("bar_1", "LeftTrigger2+South"),
        ("second_set", "LeftTrigger2+RightTrigger:Hold"),
    ] {
        set_row(&mut moved.pad_keys, row(action, action, key));
    }
    let on_lt = says(&shown(moved), "South").unwrap_or_else(Vec::new);
    let named = |button: &str| on_lt.iter().filter(|name| name.contains(button)).count();
    let follows = named("lefttrigger2") == 2 && named("_lb") == 0;
    let seen = [
        says(&vm, "South"),
        says(&vm, "LeftThumb"),
        says(&unbound, "South"),
        says(&one, "South"),
    ]
    .map(|buttons| buttons.map(|buttons| buttons.len()));
    vec![check(
        NAME,
        expect(
            &format!("pictures in each: {seen:?}; the modifier on LT: {on_lt:?}"),
            seen == [Some(4), None, None, Some(3)] && follows,
        )
        .map(|()| "a slot's button says how to pick another item".into()),
    )]
}

/// While a pad plays, moving never reaches the preset's name on the Layout
/// tab, in any mode's controls: View opens its dropdown, as on the Bindings
/// tab. The keys, which have no View, reach it still.
pub(super) fn name_skipped() -> Vec<Check> {
    const NAME: &str = "pad_layout_name_skipped";
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check(NAME, Err(why))];
    }
    let mut seen = Vec::new();
    let mut good = true;
    for set in ["ja", "classic", "mod"] {
        for playing in [true, false] {
            let mut vm = view("default");
            vm.pad_sets = ["ja", "classic", "mod"]
                .map(|id| crate::vm::PadSet {
                    id: id.into(),
                    name: id.into(),
                    binds: true,
                    ..Default::default()
                })
                .to_vec();
            vm.pad_set = set.into();
            vm.pad_playing = playing;
            let mut stack = Stack::new(crate::screens::open);
            stack.open(pad_presets::NAME, &vm);
            stack.step(&mut assets, &vm, &keys(&[]));
            let mut stopped = false;
            let moves = [Key::Up, Key::Left, Key::Up, Key::Right, Key::Up, Key::Down];
            for key in moves.into_iter().cycle().take(60) {
                stack.step(&mut assets, &vm, &keys(&[key]));
                stack.step(&mut assets, &vm, &keys(&[]));
                stopped |= stack.focused() == Some(pad_presets::NAME_BOX);
            }
            let reached = crate::screens::open(pad_presets::NAME, &vm)
                .is_some_and(|page| page.takes_focus(pad_presets::NAME_BOX, &vm));
            good &= reached != playing && !(stopped && playing);
            seen.push(format!("{set}, pad {playing}: reached {reached}"));
        }
    }
    vec![check(
        NAME,
        expect(&seen.join("; "), good).map(|()| seen.join("; ")),
    )]
}

/// While a pad plays, moving never stops on a tab of the controller menu, nor
/// on the Layout tab's arrows or a section filter's, in the Bindings list or the
/// Layout tab's picker: the bumpers and the triggers step those, and still do.
/// The keys reach them.
pub(super) fn tabs_skipped() -> Vec<Check> {
    const NAME: &str = "pad_tabs_skipped";
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check(NAME, Err(why))];
    }
    let mut seen = Vec::new();
    let mut good = true;
    let arrows = [
        "BTN_PREV",
        "BTN_NEXT",
        crate::screens::section_filter::PREV_ARROW,
        crate::screens::section_filter::NEXT_ARROW,
        crate::screens::section_filter::BOX,
    ];
    let stops = |tag: &str| pad_menu::tags().contains(&tag) || arrows.contains(&tag);
    for screen in [pad_menu::LAYOUT, pad_menu::BINDINGS, pad_menu::SETTINGS] {
        for playing in [true, false] {
            let mut vm = view("default");
            vm.pad_playing = playing;
            let mut stack = Stack::new(crate::screens::open);
            stack.open(screen, &vm);
            stack.step(&mut assets, &vm, &keys(&[]));
            let mut on = std::collections::BTreeSet::new();
            let moves = [Key::Up, Key::Left, Key::Up, Key::Right, Key::Up, Key::Down];
            for key in moves.into_iter().cycle().take(90) {
                stack.step(&mut assets, &vm, &keys(&[key]));
                stack.step(&mut assets, &vm, &keys(&[]));
                on.extend(stack.focused().map(str::to_string));
            }
            let stopped: Vec<&String> = on.iter().filter(|tag| stops(tag)).collect();
            // The keys reach them, but on the Settings tab, whose rows Up and
            // Down keep to.
            good &= if playing {
                stopped.is_empty()
            } else {
                !stopped.is_empty() || screen == pad_menu::SETTINGS
            };
            seen.push(format!("{screen}, pad {playing}: stops on {stopped:?}"));
        }
    }
    // The Layout tab's picker, open on A's tap.
    for playing in [true, false] {
        let mut vm = view("default");
        vm.pad_playing = playing;
        let mut stack = Stack::new(crate::screens::open);
        stack.open(pad_menu::LAYOUT, &vm);
        stack.step(&mut assets, &vm, &keys(&[]));
        stack.press("BTN_PAD_South");
        for key in [&[][..], &[], &[Key::Activate], &[], &[]] {
            stack.step(&mut assets, &vm, &keys(key));
        }
        let open = !stack.hidden(pad_presets::PICKS, &vm);
        let mut on = std::collections::BTreeSet::new();
        for key in [Key::Up, Key::Left, Key::Right, Key::Up]
            .into_iter()
            .cycle()
            .take(60)
        {
            stack.step(&mut assets, &vm, &keys(&[key]));
            stack.step(&mut assets, &vm, &keys(&[]));
            on.extend(stack.focused().map(str::to_string));
        }
        let stopped: Vec<&String> = on.iter().filter(|tag| stops(tag)).collect();
        good &= open && (!playing || stopped.is_empty());
        seen.push(format!(
            "the picker (open {open}), pad {playing}: stops on {stopped:?}"
        ));
    }
    // The bumpers and the triggers.
    let vm = view("default");
    let went = |key: Key, assets: &mut Fake| {
        let mut stack = Stack::new(crate::screens::open);
        stack.open(pad_menu::LAYOUT, &vm);
        stack.step(assets, &vm, &keys(&[]));
        for key in [&[key][..], &[], &[]] {
            stack.step(assets, &vm, &keys(key));
        }
        (top(&stack), words(&stack, "LBL_NAME", &vm))
    };
    let (tab, _) = went(Key::NextTab, &mut assets);
    let (_, page) = went(Key::NextPage, &mut assets);
    good &= tab == pad_menu::BINDINGS && page == "LT Block";
    seen.push(format!("RB to {tab}, RT to {page}"));
    vec![check(
        NAME,
        expect(&seen.join("; "), good).map(|()| seen.join("; ")),
    )]
}

/// The pop-up that binds an action says what Default has it on, under "Now",
/// where that is something else, and nothing where it is the same; of a "Guns"
/// binding, what Default has it on with a gun.
pub(super) fn entry_default() -> Vec<Check> {
    const NAME: &str = "pad_entry_default";
    let mut vm = view("lt_block");
    vm.pad_keys.clone_from(&vm.pad_presets[1].1);
    let lines = |setting: &str| -> Vec<(String, Vec<String>)> {
        let Some(entry) = crate::screens::open(&format!("key_entry:{setting}"), &vm) else {
            return Vec::new();
        };
        (entry
            .state(&button("LB_MESSAGE", [0, 0, 1, 1], b""), &vm)
            .list)
            .map_or_else(Vec::new, |list| list.rows)
            .into_iter()
            .map(|row| (String::from_utf8_lossy(&row.text).into_owned(), row.buttons))
            .collect()
    };
    let default = |setting: &str| {
        (lines(setting).into_iter())
            .find(|(text, _)| text.starts_with("Default:"))
            .map(|(_, buttons)| buttons)
    };
    let (moved, same) = (default("pad.block"), default("pad.jump"));
    // Aim, on LT with a gun by Default, put on RB with one.
    let on = |button: &str| {
        let mut aim = row("aim", "Aim", "");
        aim.gun = Some(button.into());
        aim.gun_key = Some(button.into());
        aim
    };
    let mut guns = vm.clone();
    guns.gun_view = true;
    set_row(&mut guns.pad_presets[0].1, on("LeftTrigger2"));
    set_row(&mut guns.pad_keys, on("RightTrigger"));
    let with_gun = |vm: &ViewModel| {
        let entry = crate::screens::open("key_entry:pad_gun.aim", vm)?;
        (entry
            .state(&button("LB_MESSAGE", [0, 0, 1, 1], b""), vm)
            .list?
            .rows)
            .into_iter()
            .find(|row| row.text.starts_with(b"Default:"))
            .map(|row| row.buttons)
    };
    let gun_moved = with_gun(&guns);
    guns.pad_keys.retain(|row| row.action != "aim");
    guns.pad_keys.push(on("LeftTrigger2"));
    let gun_same = with_gun(&guns);
    let good = (moved.as_ref())
        .is_some_and(|buttons| buttons.len() == 1 && buttons[0].ends_with("_lefttrigger"))
        && same.is_none()
        && (gun_moved.as_ref())
            .is_some_and(|buttons| buttons.len() == 1 && buttons[0].ends_with("_lefttrigger2"))
        && gun_same.is_none()
        && lines("pad.jump")
            .iter()
            .any(|(text, _)| text.starts_with("Now:"));
    vec![check(
        NAME,
        expect(
            &format!(
                "Block's {moved:?}, Jump's {same:?}, Aim's with a gun {gun_moved:?} and {gun_same:?}; Block's lines {:?}",
                lines("pad.block")
            ),
            good,
        )
        .map(|()| "the pop-up says what Default has".into()),
    )]
}

/// A set of controls whose mode has inputs of its own, as Classic's has:
/// - an action of the game's on a button or chord of one of them is on no
///   callout, and the mode's own is;
/// - what the mode does with a button besides (`PadSet::notes`) is a line of
///   that button's, or of the one its action is on, wherever that is;
/// - Jedi Academy's controls are as they were.
pub(super) fn set_acts() -> Vec<Check> {
    use crate::screens::control_sets;
    const NAME: &str = "pad_set_acts";
    const CLASSIC: &str = "kjk.kotor.classic_rtwp";
    let mut vm = view("default");
    let mut rows = set_rows(&vm.pad_keys);
    for (action, label, key) in [
        ("kick", "Kick", "RightTrigger"),
        ("view", "First person", "LB+DPadUp"),
        ("holster", "Holster", "DPadDown:Hold"),
        (
            "switch_combat_mode",
            "Switch combat mode",
            "LB+DPadDown:Hold",
        ),
        ("map", "Map", "East:Hold"),
    ] {
        set_row(&mut rows, row(action, label, key));
    }
    rows.push(row("", "Classic", ""));
    rows.push(row(&format!("modpad.{CLASSIC}.cancel"), "Cancel", "East"));
    rows.push(row(
        &format!("modpad.{CLASSIC}.bar_up"),
        "Bar item up",
        "LB+DPadUp",
    ));
    rows.push(row(
        &format!("modpad.{CLASSIC}.bar_down"),
        "Bar item down",
        "LB+DPadDown",
    ));
    vm.pad_keys.clone_from(&rows);
    vm.pad_sets = vec![
        crate::vm::PadSet {
            id: "ja".into(),
            name: "Jedi Academy".into(),
            ..Default::default()
        },
        crate::vm::PadSet {
            id: CLASSIC.into(),
            name: "Classic".into(),
            off: vec!["kick".into(), "jump".into(), "holster".into()],
            mods: vec![CLASSIC.into()],
            notes: vec![
                crate::vm::PadNote {
                    on: "pad.use".into(),
                    words: "Enemy: Act on target".into(),
                    chorded: false,
                },
                crate::vm::PadNote {
                    on: "RightThumb".into(),
                    words: "With {with}, stick: Zoom".into(),
                    chorded: true,
                },
            ],
            ..Default::default()
        },
    ];
    vm.pad_set = "ja".into();
    let lines = |vm: &ViewModel, rows: &[KeyRow], button: &str| {
        let acts = control_sets::acting(vm, rows.to_vec());
        (pad_presets::callouts(&acts, &acts, vm).iter())
            .find(|callout| callout.button == button)
            .map(|callout| {
                let (one, two) = said(callout);
                format!("{one} {two}")
            })
            .unwrap_or_else(String::new)
    };
    let knight = lines(&vm, &rows, "RightTrigger");
    let knight_up = lines(&vm, &rows, "DPadUp");
    let mut classic = vm.clone();
    classic.pad_set = CLASSIC.into();
    let bumper = lines(&classic, &rows, "RightTrigger");
    let up = lines(&classic, &rows, "DPadUp");
    let down = lines(&classic, &rows, "DPadDown");
    let north = lines(&classic, &rows, "North");
    let stick = lines(&classic, &rows, "RightThumb");
    let mut on_x = rows.clone();
    set_row(&mut on_x, row("use", "Use", "West"));
    let x = lines(&classic, &on_x, "West");
    let mut moved_use = rows.clone();
    set_row(&mut moved_use, row("use", "Use", "LeftThumb"));
    let x_after = lines(&classic, &moved_use, "West");
    let ls_after = lines(&classic, &moved_use, "LeftThumb");
    let east = lines(&classic, &rows, "East");
    let mut bare = rows.clone();
    set_row(&mut bare, row("modifier", "Chord modifier", ""));
    let bare_up = lines(&classic, &bare, "DPadUp");
    let good = knight.contains("Kick")
        && !knight.contains("Pause")
        && knight_up.contains("First person")
        && !bumper.contains("Kick")
        && up.contains("Bar item up")
        && !up.contains("First person")
        && !down.contains("olster")
        && !north.contains("olster")
        // A hold beside the mode's own click on it acts, and is named.
        && down.contains("Combat mode")
        && stick.contains("With LB, stick: Zoom")
        && !lines(&vm, &rows, "RightThumb").contains("Zoom")
        && x.contains("Enemy: Act on target")
        && !x_after.contains("Enemy")
        && ls_after.contains("Enemy: Act on target")
        && east.contains("Cancel")
        && east.contains("Hold: Map")
        && !bare_up.contains("Zoom");
    vec![check(
        NAME,
        expect(
            &format!(
                "RB {knight:?} then {bumper:?}; Up {knight_up:?} then {up:?}, with no modifier {bare_up:?}; Down {down:?}; Y {north:?}; RS {stick:?}; X {x:?}, moved {x_after:?} {ls_after:?}; B {east:?}"
            ),
            good,
        )
        .map(|()| "a mode's own buttons and lines named, and the rest left out".into()),
    )]
}

/// Edits that would lose Custom bindings, by the ways the picker does not go:
/// - Unbound in the Bindings list's entry, with Custom bindings kept aside, the
///   question stays open, and sets nothing by itself.
/// - Replace on the page of the preset that the Custom bindings in use come
///   from asks about them too: it never writes that page's changes over them.
/// - Once such an edit is made, the Layout tab shows the Custom bindings' page,
///   which the game says is both tabs' (`ViewModel::pad_page`).
pub(super) fn edits_keep_yours() -> Vec<Check> {
    use crate::screens::{bind_more, key_mapping::PAD_YOURS};
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_edits_keep_yours", Err(why))];
    }
    let mut aside = view("default");
    aside.pad_yours = Some(("default".into(), aside.pad_keys.clone()));
    let mut unbound = |name: &str| {
        let mut stack = Stack::new(crate::screens::open);
        stack.open(pad_menu::BINDINGS, &aside);
        stack.open("key_entry:pad.jump", &aside);
        stack.step(&mut assets, &aside, &keys(&[]));
        let raw = UiInput {
            raw: vec![name.to_string()],
            ..keys(&[])
        };
        let sets = set(&stack.step(&mut assets, &aside, &raw).intents);
        (top(&stack), sets)
    };
    let unbinds = ["Backspace", "Delete"].map(&mut unbound);
    let mut live = view("");
    live.pad_base = "default".into();
    let word = "Jump is on A\nsays\n1\ndefault\nA\tpad.jump\tnone";
    let replaces = bind_more::ask(word, &live).is_some_and(|mut asked| {
        let mut out = Vec::new();
        crate::screen::Screen::press(&mut asked, "BTN_CANCEL", &live, &mut out);
        let asks = |intent: &Intent| matches!(intent, Intent::OpenFor(name, _) if *name == question::REPLACE_YOURS);
        out.iter().any(asks) && !out.iter().any(|intent| matches!(intent, Intent::Setting(..)))
    });
    let mut stack = Stack::new(crate::screens::open);
    live.pad_page = "default".into();
    stack.open(pad_presets::NAME, &live);
    stack.step(&mut assets, &live, &keys(&[]));
    let before = words(&stack, "LBL_NAME", &live);
    live.pad_page = PAD_YOURS.into();
    stack.step(&mut assets, &live, &keys(&[]));
    stack.step(&mut assets, &live, &keys(&[]));
    let after = words(&stack, "LBL_NAME", &live);
    vec![check(
        "pad_edits_keep_yours",
        expect(
            &format!(
                "unbound {unbinds:?}; Replace asks {replaces}; page {before:?}, then {after:?}"
            ),
            unbinds
                .iter()
                .all(|(top, sets)| *top == question::REPLACE_YOURS && sets.is_empty())
                && replaces
                && before == "Default"
                && after == "Custom bindings",
        )
        .map(|()| {
            "unbinding and Replace ask about Custom bindings, and their page shows after an edit"
                .into()
        }),
    )]
}

/// The key entry and the Layout tab's picker at their edges:
/// - Both sticks clicked in one frame and held unbind, as one after the other.
/// - With the chord modifier on a stick, an unbind let go early leaves it up: a
///   button pressed after binds alone.
/// - No swap moves Second set onto a face button, which its slots are on.
/// - None on the chord modifier's button unbinds nothing, as it names no Block.
/// - In the "Guns" view the rows that open an entry are those with a button for
///   guns of their own, in a set that leaves out an action before them.
pub(super) fn entry_edges() -> Vec<Check> {
    use crate::screens::key_mapping::{Asking, At, Device};
    let mut assets = Fake::new();
    if let Err(why) = layouts(&mut assets) {
        return vec![check("pad_entry_edges", Err(why))];
    }
    let raw = |names: &[&str]| UiInput {
        raw: names.iter().map(|name| name.to_string()).collect(),
        ..keys(&[])
    };
    let mut entered = |vm: &ViewModel, frames: &[&[&str]]| {
        let mut stack = Stack::new(crate::screens::open);
        stack.open(pad_menu::BINDINGS, vm);
        stack.open("key_entry:pad.jump", vm);
        stack.step(&mut assets, vm, &keys(&[]));
        let mut sets = Vec::new();
        for frame in frames {
            sets.extend(set(&stack.step(&mut assets, vm, &raw(frame)).intents));
        }
        sets
    };
    let vm = view("default");
    let both = entered(
        &vm,
        &[
            &["Pad:LeftThumb", "Pad:RightThumb"],
            &["Held:Pad:LeftThumb"],
        ],
    );
    let mut on_stick = vm.clone();
    for row in &mut on_stick.pad_keys {
        if row.action == "modifier" {
            row.key = "LeftThumb".into();
        }
    }
    let early = entered(
        &on_stick,
        &[
            &["Pad:LeftThumb"],
            &["Pad:RightThumb"],
            &["Released:Pad:LeftThumb"],
            &["Released:Pad:RightThumb"],
            &["Pad:DPadLeft"],
            &["Held:Pad:DPadLeft"],
            &["Released:Pad:DPadLeft"],
        ],
    );
    let second = [
        row("jump", "Jump", "South"),
        row("second_set", "Second set", "LB+RightTrigger:Hold"),
    ];
    let unbinds = |current: &str| {
        Asking {
            device: Device::Pad,
            action: "jump",
            current,
            rows: &[row("jump", "Jump", current), second[1].clone()],
            gun: false,
            at: At::Box(0),
        }
        .swap_unbinds("LB+RightTrigger:Hold", &second[1..])
    };
    let swaps = ["South", "LB+West:Hold", "DPadUp"].map(unbinds);
    let mut stack = Stack::new(crate::screens::open);
    stack.open(pad_presets::NAME, &vm);
    stack.step(&mut assets, &vm, &keys(&[]));
    stack.press("BTN_PAD_LeftTrigger");
    stack.step(&mut assets, &vm, &keys(&[]));
    stack.step(&mut assets, &vm, &keys(&[]));
    stack.click_row(pad_presets::SLOTS, 0);
    stack.step(&mut assets, &vm, &keys(&[]));
    stack.step(&mut assets, &vm, &keys(&[]));
    let picker = (stack.state_of(pad_presets::PICKS, &vm))
        .and_then(|state| state.list)
        .and_then(|list| {
            Some((
                list.rows.first()?.text.clone(),
                list.rows.first()?.look.greyed,
            ))
        });
    stack.click_row(pad_presets::PICKS, 0);
    let none = set(&stack.step(&mut assets, &vm, &keys(&[])).intents);
    let mut guns = vm.clone();
    guns.gun_view = true;
    for row in &mut guns.pad_keys {
        // The rest have their button with any weapon, which opens nothing here.
        if ["kick", "crouch"].contains(&row.action.as_str()) {
            row.gun = Some("LB+DPadUp".into());
            row.gun_key = Some("LB+DPadUp".into());
        }
    }
    guns.pad_set = "zed".into();
    guns.pad_sets = vec![crate::vm::PadSet {
        id: "zed".into(),
        name: "Zed".into(),
        binds: true,
        off: vec!["jump".into(), "modifier".into()],
        ..Default::default()
    }];
    let mut stack = Stack::new(crate::screens::open);
    stack.open(pad_menu::BINDINGS, &guns);
    stack.step(&mut assets, &guns, &keys(&[]));
    let list = (stack.state_of("LST_EventList", &guns))
        .and_then(|state| state.list)
        .map_or_else(Vec::new, |list| list.rows);
    let mut opened = Vec::new();
    for (at, shown) in list.iter().enumerate() {
        let label = fmt_odyssey::code_page(&shown.text);
        let Some(own) = guns.pad_keys.iter().find(|row| row.label == label) else {
            continue;
        };
        let mut stack = Stack::new(crate::screens::open);
        stack.open(pad_menu::BINDINGS, &guns);
        stack.step(&mut assets, &guns, &keys(&[]));
        stack.click_row("LST_EventList", at);
        stack.step(&mut assets, &guns, &keys(&[]));
        stack.step(&mut assets, &guns, &keys(&[]));
        if top(&stack) == "key_entry" {
            opened.push((own.label.clone(), own.key.clone()));
        }
    }
    let mut own: Vec<&str> = (opened.iter())
        .filter(|(_, key)| !key.is_empty())
        .map(|(label, _)| label.as_str())
        .collect();
    own.sort_unstable();
    vec![check(
        "pad_entry_edges",
        expect(
            &format!(
                "both sticks at once {both:?}; after an unbind let go {early:?}; swaps that unbind {swaps:?}; None on LB {picker:?} {none:?}; rows with guns that open {own:?}"
            ),
            both == [("pad.jump".to_string(), "none".to_string())]
                && early == [("pad.jump".to_string(), "DPadLeft:Hold".to_string())]
                && swaps == [true, true, false]
                && picker == Some((b"None".to_vec(), true))
                && none.is_empty()
                && own == ["Crouch (hold)", "Kick"],
        )
        .map(|()| "sticks at once, a stick as the modifier, Second set's swap, None on LB, rows with guns".into()),
    )]
}
