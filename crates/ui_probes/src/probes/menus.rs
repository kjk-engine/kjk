//! The game's own screens over layouts shaped like KOTOR's.

use fmt_odyssey::gui::{Control, Gui, Kind, MoveTo, Rect};

use super::paint::{Fake, button};
use super::{Check, check, expect};
use crate::input::{Key, UiInput};
use crate::intent::{GameAction, Intent, SessionIntent};
use crate::screen::Stack;
use crate::vm::ViewModel;

/// The rect reaches past the 640 × 480 frame on every side.
fn covers(rect: [f32; 4]) -> bool {
    rect[0] < 0.0 && rect[1] < 0.0 && rect[0] + rect[2] > 640.0 && rect[1] + rect[3] > 480.0
}

pub(super) fn root(width: i32, height: i32, controls: Vec<Control>) -> Gui {
    Gui {
        tag: "TGuiPanel".into(),
        extent: Rect {
            left: 0,
            top: 0,
            width,
            height,
        },
        border: None,
        color: None,
        alpha: None,
        controls,
        unread: Vec::new(),
    }
}

pub(super) fn linked(tag: &str, id: i32, top: i32, up: i32, down: i32) -> Control {
    Control {
        id,
        moveto: Some(MoveTo {
            up,
            down,
            left: -1,
            right: -1,
        }),
        ..button(tag, [300, top, 200, 40], b"?")
    }
}

pub(super) fn keys(keys: &[Key]) -> UiInput {
    UiInput {
        keys: keys.to_vec(),
        window: (800.0, 600.0),
        dt: 0.016,
        ..UiInput::default()
    }
}

fn main_menu() -> Gui {
    root(
        800,
        600,
        vec![
            Control {
                kind: Kind::ListBox,
                ..button("LB_MODULES", [20, 20, 200, 300], b"")
            },
            linked("BTN_LOADGAME", 6, 300, 7, 8),
            linked("BTN_NEWGAME", 7, 250, 13, 6),
            linked("BTN_MOVIES", 8, 350, 6, 10),
            linked("BTN_MUSIC", 10, 400, 8, 9),
            linked("BTN_OPTIONS", 9, 450, 10, 13),
            linked("BTN_WARP", 12, 550, 13, 7),
            linked("BTN_EXIT", 13, 500, 9, 7),
            Control {
                kind: Kind::Label,
                ..button("LBL_3DVIEW", [0, 0, 640, 480], b"")
            },
        ],
    )
}

pub(super) fn all() -> Vec<Check> {
    let mut assets = Fake::new();
    assets.layouts.insert("mainmenu16x12", main_menu());
    let vm = ViewModel::default();
    let mut stack = Stack::new(crate::screens::open);
    let opened = stack.open("main_menu", &vm);
    let mut path = Vec::new();
    let mut labels = Vec::new();
    stack.step(&mut assets, &vm, &keys(&[]));
    for step in 0..5 {
        let tag = stack.focused().unwrap_or("none").to_string();
        labels.push(
            String::from_utf8_lossy(&stack.text_of(&tag, &vm).unwrap_or(Vec::new())).into_owned(),
        );
        path.push(tag);
        if step < 4 {
            stack.step(&mut assets, &vm, &keys(&[Key::Down]));
        }
    }
    let hidden = ["BTN_WARP", "LB_MODULES", "BTN_EXIT"]
        .iter()
        .all(|tag| stack.hidden(tag, &vm));
    let quit = stack
        .step(&mut assets, &vm, &keys(&[Key::Activate]))
        .intents;
    // Down from the last shown button (Exit) goes round to Solo, and Up
    // from Solo goes round to Exit. Exit's own link down names KOTOR 2's
    // exit, which is hidden.
    let mut wraps = Vec::new();
    for key in [Key::Down, Key::Up] {
        stack.step(&mut assets, &vm, &keys(&[key]));
        wraps.push(stack.focused().unwrap_or("none").to_string());
    }
    let backdrop = stack
        .state_of("LBL_3DVIEW", &vm)
        .and_then(|state| state.scene);
    press(&mut stack, &mut assets, &vm, "BTN_NEWGAME");
    let solo = stack.top().map(|screen| screen.0);
    stack.pop();
    let stays = stack
        .step(&mut assets, &vm, &keys(&[Key::Back]))
        .intents
        .is_empty()
        && stack.is_open();
    let mut both_vm = ViewModel {
        campaigns: vec![vfs::Game::Kotor1, vfs::Game::Kotor2],
        ..ViewModel::default()
    };
    both_vm.session.campaign = Some(vfs::Game::Kotor1);
    let mut switched = Stack::new(crate::screens::open);
    switched.open("main_menu", &both_vm);
    switched.step(&mut assets, &both_vm, &keys(&[]));
    let mut both_labels = Vec::new();
    for _ in 0..6 {
        let tag = switched.focused().unwrap_or("none").to_string();
        both_labels.push(
            String::from_utf8_lossy(&switched.text_of(&tag, &both_vm).unwrap_or(Vec::new()))
                .into_owned(),
        );
        switched.step(&mut assets, &both_vm, &keys(&[Key::Down]));
    }
    let to_k2 = press(&mut switched, &mut assets, &both_vm, "BTN_OPTIONS");
    both_vm.session.campaign = Some(vfs::Game::Kotor2);
    let k2_label = String::from_utf8_lossy(
        &switched
            .text_of("BTN_OPTIONS", &both_vm)
            .unwrap_or(Vec::new()),
    )
    .into_owned();
    let to_k1 = press(&mut switched, &mut assets, &both_vm, "BTN_OPTIONS");
    let exit_sixth = press(&mut switched, &mut assets, &both_vm, "BTN_EXIT");
    vec![
        check("main_menu_buttons", {
            expect("opens", opened)
                .and_then(|()| {
                    expect(
                        &format!("Solo, Host, Join, Options, Exit in order: {path:?}"),
                        path == [
                            "BTN_NEWGAME",
                            "BTN_LOADGAME",
                            "BTN_MOVIES",
                            "BTN_MUSIC",
                            "BTN_OPTIONS",
                        ],
                    )
                })
                .and_then(|()| {
                    expect(
                        &format!("our labels: {labels:?}"),
                        labels == ["Solo", "Host", "Join", "Options", "Exit"],
                    )
                })
                .and_then(|()| expect("warp, the module list and KOTOR 2's exit hidden", hidden))
                .and_then(|()| expect(&format!("Exit quits: {quit:?}"), quit == vec![Intent::Quit]))
                .and_then(|()| {
                    expect(
                        &format!("Down on Exit and Up on Solo go round: {wraps:?}"),
                        wraps == ["BTN_NEWGAME", "BTN_OPTIONS"],
                    )
                })
                .and_then(|()| {
                    expect(
                        &format!("Solo opens its new-or-load step: {solo:?}"),
                        solo == Some("solo"),
                    )
                })
                .and_then(|()| expect("Back keeps the main menu", stays))
                .and_then(|()| {
                    expect(
                        &format!("the menu's model behind it: {backdrop:?}"),
                        backdrop == Some(crate::vm::SceneView::MainMenu),
                    )
                })
                .map(|()| "five buttons, ours, going round at the ends, the model behind".into())
        }),
        check("main_menu_campaign_switch", {
            expect(
                &format!("six buttons with both games installed: {both_labels:?}"),
                both_labels == ["Solo", "Host", "Join", "Options", "KOTOR 2", "Exit"],
            )
            .and_then(|()| {
                expect(
                    &format!("fifth button switches to KOTOR 2: {to_k2:?}"),
                    to_k2 == vec![Intent::Campaign(vfs::Game::Kotor2)],
                )
            })
            .and_then(|()| {
                expect(
                    &format!("on KOTOR 2, fifth button offers KOTOR 1: {k2_label:?}"),
                    k2_label == "KOTOR 1",
                )
            })
            .and_then(|()| {
                expect(
                    &format!("fifth button switches back to KOTOR 1: {to_k1:?}"),
                    to_k1 == vec![Intent::Campaign(vfs::Game::Kotor1)],
                )
            })
            .and_then(|()| {
                expect(
                    &format!("sixth button quits: {exit_sixth:?}"),
                    exit_sixth == vec![Intent::Quit],
                )
            })
            .map(|()| "six buttons, toggles K1 <-> TSL, Exit on sixth".into())
        }),
    ]
}

fn savename() -> Gui {
    Gui {
        extent: Rect {
            left: 109,
            top: 179,
            width: 412,
            height: 130,
        },
        ..root(
            640,
            480,
            vec![
                linked("BTN_OK", 0, 75, -1, 1),
                linked("BTN_CANCEL", 1, 100, 0, -1),
                Control {
                    kind: Kind::Label,
                    ..button("EDITBOX", [20, 41, 372, 29], b"")
                },
                Control {
                    kind: Kind::Label,
                    ..button("LBL_TITLE", [16, 7, 380, 32], b"")
                },
            ],
        )
    }
}

pub(super) fn typed(text: &str) -> UiInput {
    UiInput {
        text: text.into(),
        ..keys(&[])
    }
}

/// Clears the edit box, types `text`, presses OK.
fn enter(stack: &mut Stack, assets: &mut Fake, vm: &ViewModel, text: &str) -> Vec<Intent> {
    stack.step(assets, vm, &keys(&[Key::Backspace; 40]));
    stack.step(assets, vm, &typed(text));
    stack.step(assets, vm, &keys(&[Key::Activate])).intents
}

pub(super) fn join() -> Vec<Check> {
    let mut assets = Fake::new();
    assets.layouts.insert("savename", savename());
    let vm = ViewModel::default();
    let mut stack = Stack::new(crate::screens::open);
    stack.open("join", &vm);
    stack.step(&mut assets, &vm, &keys(&[]));
    let asks_address = stack.text_of("LBL_TITLE", &vm);
    let bad = enter(&mut stack, &mut assets, &vm, "no such:host:99999");
    let still_address = stack.text_of("LBL_TITLE", &vm) == asks_address;
    let advanced = enter(&mut stack, &mut assets, &vm, "[::1]:29170");
    let asks_name = stack.text_of("LBL_TITLE", &vm);
    let joined = enter(&mut stack, &mut assets, &vm, "Bastila");
    // A join code typed in small letters goes in as capitals. The name box
    // keeps the letters as typed.
    let mut coded = Stack::new(crate::screens::open);
    coded.open("join", &vm);
    coded.step(&mut assets, &vm, &keys(&[]));
    let code_taken = enter(&mut coded, &mut assets, &vm, "k4p-9tx");
    let code_joined = enter(&mut coded, &mut assets, &vm, "Bastila");
    let mut fresh = crate::edit::EditBox::with("Player", 16);
    fresh.type_text("Carth", fmt_odyssey::CodePage::Western);
    let mut erased = crate::edit::EditBox::with("Player", 16);
    erased.backspace();
    let mut popup = Stack::new(crate::screens::open);
    popup.open("main_menu", &vm);
    popup.open("join", &vm);
    assets.layouts.insert("mainmenu16x12", main_menu());
    let layers = popup.step(&mut assets, &vm, &keys(&[])).layers;
    let dimmed = layers
        .get(1)
        .and_then(|layer| layer.quads.first())
        .map(|quad| (quad.rect, quad.color));
    let valid: Vec<bool> = [
        "host",
        "host:29170",
        "[::1]:29170",
        "192.0.2.2",
        "steam:76561197960287930",
        "Bastila Shan",
        "STEAM:76561197960287930",
        "CODE:K4P-9TX",
        "",
        "  ",
        "a b:29170",
        "h:0",
        "h:70000",
        "steam:spacewar",
        "CODE:K4P-9TI",
    ]
    .iter()
    .map(|address| crate::screens::join::valid_address(address))
    .collect();
    vec![
        check("edit_default_replaced", {
            expect(
                &format!(
                    "typing replaces the default, Backspace clears it: {:?} {:?}",
                    fresh.as_str(),
                    erased.as_str()
                ),
                fresh.as_str() == "Carth" && erased.as_str().is_empty(),
            )
            .map(|()| "the default goes at the first key".into())
        }),
        check("popup_dims_below", {
            expect(
                &format!("a dark veil over the frame first: {dimmed:?}"),
                dimmed
                    .is_some_and(|(rect, color)| covers(rect) && color[3] > 0.3 && color[0] == 0.0),
            )
            .map(|()| "what is under a popup is dimmed".into())
        }),
        check("join_address_validates", {
            expect(
                &format!(
                    "host, host:port, [v6]:port, steam:<id>, a friend's name and code:<join code> only, the prefixes in any case: {valid:?}"
                ),
                valid
                    == [
                        true, true, true, true, true, true, true, true, false, false, false,
                        false, false, false, false,
                    ],
            )
            .and_then(|()| {
                expect(
                    &format!("a bad address stays on the address: {bad:?}"),
                    bad.is_empty() && still_address,
                )
            })
            .map(|()| "checked before joining".into())
        }),
        check("join_address_then_name", {
            expect(
                &format!("the address, then the name: {advanced:?} {asks_name:?}"),
                advanced.is_empty() && asks_name.is_some() && asks_name != asks_address,
            )
            .and_then(|()| {
                expect(
                    &format!("joins with both: {joined:?}"),
                    joined
                        == vec![Intent::Session(SessionIntent::Join {
                            address: "[::1]:29170".into(),
                            name: "Bastila".into(),
                        })],
                )
            })
            .map(|()| "address, name, join".into())
        }),
        check("join_code_capitals", {
            expect(
                &format!(
                    "a join code typed in small letters joins in capitals, the name as typed: {code_taken:?} {code_joined:?}"
                ),
                code_taken.is_empty()
                    && code_joined
                        == vec![Intent::Session(SessionIntent::Join {
                            address: "K4P-9TX".into(),
                            name: "Bastila".into(),
                        })],
            )
            .map(|()| "the address box types capitals".into())
        }),
    ]
}

fn saveload() -> Gui {
    root(
        640,
        480,
        vec![
            Control {
                kind: Kind::ListBox,
                proto: Some(Box::new(button("PROTOITEM", [48, 83, 272, 30], b""))),
                ..button("LB_GAMES", [48, 83, 272, 323], b"")
            },
            Control {
                kind: Kind::Label,
                ..button("LBL_PANELNAME", [48, 40, 544, 21], b"")
            },
            Control {
                kind: Kind::Label,
                ..button("LBL_PLANETNAME", [317, 64, 272, 20], b"")
            },
            Control {
                kind: Kind::Label,
                ..button("LBL_PM1", [410, 320, 82, 82], b"")
            },
            Control {
                kind: Kind::Label,
                ..button("LBL_PM2", [318, 320, 82, 82], b"")
            },
            Control {
                kind: Kind::Label,
                ..button("LBL_PM3", [502, 320, 82, 82], b"")
            },
            Control {
                kind: Kind::Label,
                ..button("LBL_SCREENSHOT", [317, 90, 272, 200], b"")
            },
            Control {
                kind: Kind::Label,
                ..button("LBL_TIMEPLAYED", [317, 296, 272, 20], b"")
            },
            Control {
                kind: Kind::Label,
                ..button("LBL_AREANAME", [317, 274, 272, 20], b"")
            },
            Control {
                kind: Kind::Label,
                ..button("LBL_PCNAME", [317, 322, 88, 20], b"")
            },
            linked("BTN_DELETE", 10, 410, -1, -1),
            linked("BTN_SAVELOAD", 11, 410, -1, -1),
            linked("BTN_BACK", 12, 410, -1, -1),
            // KOTOR 2's Switch Characters.
            linked("BTN_FILTER", 13, 410, -1, -1),
        ],
    )
}

/// A stack on screen `name`, one quiet frame stepped.
fn opened(name: &str, assets: &mut Fake, vm: &ViewModel) -> Stack {
    let mut stack = Stack::new(crate::screens::open);
    stack.open(name, vm);
    stack.step(assets, vm, &keys(&[]));
    stack
}

/// Presses `tag`, returning what the frame raised.
fn press(stack: &mut Stack, assets: &mut Fake, vm: &ViewModel, tag: &str) -> Vec<Intent> {
    stack.press(tag);
    stack.step(assets, vm, &keys(&[])).intents
}

/// Clicks the line of the key mapping's list that says `words`, wherever
/// its section puts it, and steps a frame.
fn click_line(stack: &mut Stack, assets: &mut Fake, vm: &ViewModel, words: &str) {
    let line = stack
        .state_of("LST_EventList", vm)
        .and_then(|state| state.list)
        .and_then(|list| {
            list.rows
                .iter()
                .position(|row| row.text == words.as_bytes())
        });
    if let Some(line) = line {
        stack.click_row("LST_EventList", line);
    }
    stack.step(assets, vm, &keys(&[]));
}

pub(super) fn new_or_load() -> Vec<Check> {
    let mut assets = Fake::new();
    assets.layouts.insert("saveload", saveload());
    super::chargen::layouts(&mut assets);
    let vm = super::chargen::chargen_vm();
    let mut solo = opened("solo", &mut assets, &vm);
    let no_delete = solo
        .state_of("BTN_DELETE", &vm)
        .is_some_and(|state| state.disabled && state.text.as_deref() == Some(&b"Delete"[..]));
    let first_row = solo
        .state_of("LB_GAMES", &vm)
        .and_then(|state| state.list)
        .and_then(|list| list.rows.first().cloned())
        .map(|row| String::from_utf8_lossy(&row.text).into_owned());
    press(&mut solo, &mut assets, &vm, "BTN_SAVELOAD");
    let solo_started = solo.top().map(|screen| screen.0);
    let mut host = opened("host", &mut assets, &vm);
    for _ in 0..2 {
        press(&mut host, &mut assets, &vm, "BTN_DELETE");
    }
    host.step(&mut assets, &vm, &keys(&[Key::Backspace; 8]));
    host.step(&mut assets, &vm, &typed("0"));
    let bad_port = press(&mut host, &mut assets, &vm, "BTN_SAVELOAD");
    host.step(&mut assets, &vm, &keys(&[Key::Backspace; 8]));
    host.step(&mut assets, &vm, &typed("29171"));
    press(&mut host, &mut assets, &vm, "BTN_SAVELOAD");
    let hosted = super::chargen::quick(&mut host, &mut assets, &vm);
    vec![check("new_or_load", {
        expect(
            &format!("New game first: {first_row:?}"),
            first_row.as_deref() == Some("New game"),
        )
        .and_then(|()| expect("alone, Delete in place of the seats, for a save", no_delete))
        .and_then(|()| {
            expect(
                &format!("Start makes a character to play alone: {solo_started:?}"),
                solo_started == Some("chargen"),
            )
        })
        .and_then(|()| {
            expect(
                &format!("port 0 refused: {bad_port:?}"),
                bad_port.is_empty(),
            )
        })
        .and_then(|()| {
            expect(
                &format!("two seats on 29171, as the character made: {hosted:?}"),
                hosted
                    == vec![Intent::Session(SessionIntent::Host {
                        save: None,
                        seats: 2,
                        port: 29171,
                        character: super::chargen::made(),
                        campaign: None,
                    })],
            )
        })
        .map(|()| "new game, seats, port".into())
    })]
}

/// `confirm`'s controls: the message's list, OK and Cancel.
fn confirm() -> Gui {
    let mut message = button("LB_MESSAGE", [20, 20, 300, 60], b"");
    message.kind = Kind::ListBox;
    message.proto = Some(Box::new(button("PROTOITEM", [20, 20, 300, 18], b"")));
    root(
        340,
        160,
        vec![
            message,
            button("BTN_OK", [120, 90, 100, 20], b""),
            button("BTN_CANCEL", [120, 120, 100, 20], b""),
        ],
    )
}

/// The menu's New Game with both games installed: the campaign asked
/// (The Sith Lords picked: the screens on its data, its character creation,
/// the session of it); backing out of its creation puts the screens on
/// K1's data again; with one game installed, no question.
pub(super) fn campaign() -> Vec<Check> {
    let mut assets = Fake::new();
    assets.layouts.insert("saveload", saveload());
    assets.layouts.insert("confirm", confirm());
    super::chargen::layouts(&mut assets);
    let both = ViewModel {
        campaigns: vec![vfs::Game::Kotor1, vfs::Game::Kotor2],
        ..super::chargen::chargen_vm()
    };
    let mut solo = opened("solo", &mut assets, &both);
    press(&mut solo, &mut assets, &both, "BTN_SAVELOAD");
    let asked = solo.top().map(|screen| screen.0);
    let picked = press(&mut solo, &mut assets, &both, "BTN_CANCEL");
    let creating = solo.top().map(|screen| screen.0);
    let backed = press(&mut solo, &mut assets, &both, "BTN_BACK");
    press(&mut solo, &mut assets, &both, "BTN_SAVELOAD");
    press(&mut solo, &mut assets, &both, "BTN_CANCEL");
    let played = super::chargen::quick(&mut solo, &mut assets, &both);
    let one = ViewModel {
        campaigns: vec![vfs::Game::Kotor1],
        ..super::chargen::chargen_vm()
    };
    let mut alone = opened("solo", &mut assets, &one);
    let unasked = press(&mut alone, &mut assets, &one, "BTN_SAVELOAD");
    let opened_alone = alone.top().map(|screen| screen.0);
    let made_k1 = super::chargen::quick(&mut alone, &mut assets, &one);
    let session = |campaign| {
        vec![Intent::Session(SessionIntent::Solo {
            save: None,
            character: super::chargen::made(),
            campaign: Some(campaign),
        })]
    };
    vec![check("campaign", {
        expect(
            &format!("both installed, New Game asks: {asked:?}"),
            asked == Some("campaign"),
        )
        .and_then(|()| {
            expect(
                &format!("The Sith Lords: its data, its creation: {picked:?}, {creating:?}"),
                picked == vec![Intent::Campaign(vfs::Game::Kotor2)] && creating == Some("chargen"),
            )
        })
        .and_then(|()| {
            expect(
                &format!("its creation backed out of: stays on campaign: {backed:?}"),
                backed.is_empty(),
            )
        })
        .and_then(|()| {
            expect(
                &format!("the character made plays The Sith Lords: {played:?}"),
                played == session(vfs::Game::Kotor2),
            )
        })
        .and_then(|()| {
            expect(
                &format!("one installed, no question: {unasked:?}, {opened_alone:?}, {made_k1:?}"),
                unasked == vec![Intent::Campaign(vfs::Game::Kotor1)]
                    && opened_alone == Some("chargen")
                    && made_k1 == session(vfs::Game::Kotor1),
            )
        })
        .map(|()| "asked, picked, backed out, one game".into())
    })]
}

/// Two saves, the latest first (the second a copy of Ana's), and the area
/// a save would be made in.
fn saves_vm() -> ViewModel {
    let save = |id: &str, name: &str, module: &str| crate::vm::SaveView {
        id: id.into(),
        name: name.into(),
        area: "Taris".into(),
        module: module.into(),
        when: "2026-10-02 18:25 UTC".into(),
        ..crate::vm::SaveView::default()
    };
    ViewModel {
        saves: vec![
            save("quick", "Quick save", "tar_m02aa"),
            crate::vm::SaveView {
                from: Some("Ana".into()),
                ..save("0001", "First steps", "end_m01aa")
            },
        ],
        here: Some(save("", "Upper City", "tar_m02ab")),
        load_in_play: true,
        ..ViewModel::default()
    }
}

/// The rows `LB_GAMES` shows.
fn games(stack: &Stack, vm: &ViewModel) -> Vec<String> {
    stack
        .state_of("LB_GAMES", vm)
        .and_then(|state| state.list)
        .map_or(Vec::new(), |list| {
            list.rows
                .iter()
                .map(|row| String::from_utf8_lossy(&row.text).into_owned())
                .collect()
        })
}

/// The top screen and the name its box offers.
fn named(stack: &mut Stack) -> (&'static str, String) {
    let name = stack.edited("EDITBOX").unwrap_or(Vec::new());
    (
        stack.top().map_or("", |id| id.0),
        String::from_utf8_lossy(&name).into_owned(),
    )
}

/// Saves of two characters with the same name and of a save that recorded
/// no character, the latest first. The first character's middle save is
/// bookmarked.
fn grouped_vm() -> ViewModel {
    let save = |id: &str, name: &str, character: Option<&str>| crate::vm::SaveView {
        id: id.into(),
        name: name.into(),
        area: "Taris".into(),
        module: "tar_m02aa".into(),
        character: character.map(String::from),
        pc: if character.is_some() {
            "Revan".into()
        } else {
            String::new()
        },
        ..crate::vm::SaveView::default()
    };
    ViewModel {
        saves: vec![
            save("a2", "Upper City", Some("id-a")),
            save("b1", "Endar Spire", Some("id-b")),
            crate::vm::SaveView {
                bookmarked: true,
                ..save("a1", "Lower City", Some("id-a"))
            },
            save("old", "Old one", None),
            save("a0", "Hideout", Some("id-a")),
        ],
        ..ViewModel::default()
    }
}

/// The words the top screen's `tag` shows.
fn words(stack: &Stack, vm: &ViewModel, tag: &str) -> String {
    stack
        .state_of(tag, vm)
        .and_then(|state| state.text)
        .map_or_else(String::new, |text| {
            String::from_utf8_lossy(&text).into_owned()
        })
}

/// Whether the top screen hides `tag`.
fn hidden_on(stack: &Stack, vm: &ViewModel, tag: &str) -> bool {
    stack.state_of(tag, vm).is_some_and(|state| state.hidden)
}

/// The rows `LB_GAMES` shows, each with whether it shows a bookmark.
fn marked_games(stack: &Stack, vm: &ViewModel) -> Vec<(String, bool)> {
    stack
        .state_of("LB_GAMES", vm)
        .and_then(|state| state.list)
        .map_or(Vec::new(), |list| {
            list.rows
                .iter()
                .map(|row| {
                    let words = String::from_utf8_lossy(&row.text).into_owned();
                    (words, row.mark.is_some())
                })
                .collect()
        })
}

/// A right click at layout point `at` (the 640 × 480 layouts here are
/// centred in the 800 × 600 window).
fn right_click(at: [f32; 2]) -> UiInput {
    UiInput {
        pointer: Some([at[0] + 80.0, at[1] + 60.0]),
        moved: true,
        raw: vec!["MouseRight".into()],
        ..keys(&[])
    }
}

/// A middle click, the mouse wheel pressed, at layout point `at`.
fn middle_click(at: [f32; 2]) -> UiInput {
    UiInput {
        raw: vec!["MouseMiddle".into()],
        ..right_click(at)
    }
}

/// A left click with Ctrl held at layout point `at`.
fn ctrl_click(at: [f32; 2]) -> UiInput {
    UiInput {
        click: true,
        held: true,
        ctrl: true,
        raw: Vec::new(),
        ..right_click(at)
    }
}

/// The save screens' characters, bookmarks, renames and select mode with
/// the mouse and the keys (`kjk_game::screens::save_groups`):
/// - on the main menu the list shows the saves of the latest save's
///   character, and in play the saves of the character played, also when it
///   has none yet;
/// - Switch Characters goes through the characters in the order of their
///   latest saves, two characters with the same name apart, and the saves
///   that recorded no character are "Old Save Game";
/// - a bookmarked save's row shows a bookmark, and a right click on a row
///   marks the save, or takes its bookmark away;
/// - a middle click on a row opens the save name box with the save's name,
///   and its OK gives the save the name typed;
/// - a Ctrl+click on a row turns select mode on and picks the save, a click
///   then picks another, Back reads Cancel and leaves select mode;
/// - Ctrl+A turns select mode on and picks the saves that are not
///   bookmarked, a click picks a bookmarked one by hand or lets a save go,
///   and Delete asks once before it deletes every save picked;
/// - Escape leaves select mode before it closes the screen;
/// - the Host screen has no select mode, because its Delete is the seats;
/// - kjk adds no buttons, and the list keeps its whole height.
pub(super) fn save_groups() -> Vec<Check> {
    let mut assets = Fake::new();
    assets.layouts.insert("saveload", saveload());
    assets.layouts.insert("confirm", confirm_box());
    assets.layouts.insert("savename", savename());
    let vm = grouped_vm();
    let shown = |stack: &Stack, vm: &ViewModel| (games(stack, vm), words(stack, vm, "LBL_PCNAME"));
    let mut load = opened("load", &mut assets, &vm);
    let marks = marked_games(&load, &vm);
    let mut characters = vec![shown(&load, &vm)];
    for _ in 0..3 {
        press(&mut load, &mut assets, &vm, "BTN_FILTER");
        characters.push(shown(&load, &vm));
    }
    let top = load.extent_of("LB_GAMES").map_or(0, |list| list.top) as f32;
    // The middle of the list's nth row, 30 pixels a row.
    let at = |row: f32| [100.0, top + 15.0 + 30.0 * row];
    let bookmarks = |intents: Vec<Intent>| -> Vec<Intent> {
        intents
            .into_iter()
            .filter(|intent| matches!(intent, Intent::BookmarkSave(..)))
            .collect()
    };
    // Bookmarks: the first row bookmarked, the bookmarked second row's
    // bookmark taken away, both by a right click.
    let marked = bookmarks(load.step(&mut assets, &vm, &right_click(at(0.0))).intents);
    let unmarked = bookmarks(load.step(&mut assets, &vm, &right_click(at(1.0))).intents);
    // Rename: a middle click opens the box with the save's name, and OK
    // renames it.
    load.step(&mut assets, &vm, &middle_click(at(1.0)));
    let renaming = named(&mut load);
    load.step(&mut assets, &vm, &keys(&[Key::Backspace; 40]));
    load.step(&mut assets, &vm, &typed("Swoop race"));
    let renamed: Vec<Intent> = press(&mut load, &mut assets, &vm, "BTN_OK")
        .into_iter()
        .filter(|intent| matches!(intent, Intent::RenameSave(..)))
        .collect();
    let after_rename = load.top().map(|screen| screen.0);
    // Select mode by a Ctrl+click, another save picked by a click, and
    // left by Cancel.
    load.step(&mut assets, &vm, &ctrl_click(at(0.0)));
    let by_ctrl = (
        words(&load, &vm, "BTN_DELETE"),
        words(&load, &vm, "BTN_BACK"),
    );
    load.click_row("LB_GAMES", 2);
    load.step(&mut assets, &vm, &keys(&[]));
    let by_click = words(&load, &vm, "BTN_DELETE");
    press(&mut load, &mut assets, &vm, "BTN_BACK");
    let cancelled = (
        load.top().map(|screen| screen.0),
        words(&load, &vm, "BTN_DELETE"),
        words(&load, &vm, "BTN_BACK"),
    );
    // Select mode by Ctrl+A: the saves that are not bookmarked picked, a
    // bookmarked save picked by hand and let go, Delete asked, OK.
    load.step(&mut assets, &vm, &keys(&[Key::SelectAll]));
    let red = |stack: &Stack| {
        stack
            .state_of("LB_GAMES", &vm)
            .and_then(|state| state.list)
            .map_or(Vec::new(), |list| {
                list.rows.iter().map(|row| row.look.refused).collect()
            })
    };
    let all = (words(&load, &vm, "BTN_DELETE"), red(&load));
    load.click_row("LB_GAMES", 1);
    load.step(&mut assets, &vm, &keys(&[]));
    let by_hand = words(&load, &vm, "BTN_DELETE");
    load.click_row("LB_GAMES", 1);
    load.step(&mut assets, &vm, &keys(&[]));
    let let_go = words(&load, &vm, "BTN_DELETE");
    press(&mut load, &mut assets, &vm, "BTN_DELETE");
    let asked = load.top().map(|screen| screen.0);
    let deleted: Vec<Intent> = press(&mut load, &mut assets, &vm, "BTN_OK")
        .into_iter()
        .filter(|intent| matches!(intent, Intent::DeleteSave(_)))
        .collect();
    let back_on = load.top().map(|screen| screen.0);
    load.step(&mut assets, &vm, &keys(&[Key::Back]));
    let first_back = (
        load.top().map(|screen| screen.0),
        words(&load, &vm, "BTN_BACK"),
    );
    load.step(&mut assets, &vm, &keys(&[Key::Back]));
    let second_back = load.top().map(|screen| screen.0);
    // In play: the character played, with saves, then without.
    let playing = |character: &str, pc: &str| ViewModel {
        here: Some(crate::vm::SaveView {
            name: "Upper City".into(),
            area: "Taris".into(),
            module: "tar_m02ab".into(),
            character: Some(character.into()),
            pc: pc.into(),
            ..crate::vm::SaveView::default()
        }),
        load_in_play: true,
        ..grouped_vm()
    };
    let played = playing("id-b", "Revan");
    let save = opened("save", &mut assets, &played);
    let in_play = shown(&save, &played);
    let fresh = playing("id-c", "Bastila");
    let save = opened("save", &mut assets, &fresh);
    let none_yet = (
        shown(&save, &fresh),
        save.state_of("BTN_FILTER", &fresh)
            .is_some_and(|state| !state.disabled),
    );
    // Hosting: neither a Ctrl+click nor Ctrl+A turns select mode on.
    let mut host = opened("host", &mut assets, &vm);
    host.step(&mut assets, &vm, &ctrl_click(at(1.0)));
    host.step(&mut assets, &vm, &keys(&[Key::SelectAll]));
    let hosting = words(&host, &vm, "BTN_BACK");
    // No buttons added, and the list keeps its whole height.
    let solo = opened("solo", &mut assets, &vm);
    let added = ["BTN_BOOKMARK", "BTN_SELECT", "BTN_RENAME", "BTN_SELECTALL"]
        .map(|tag| solo.extent_of(tag).is_some());
    let list = solo.extent_of("LB_GAMES");
    let rows = |rows: &[&str]| rows.iter().map(|row| row.to_string()).collect::<Vec<_>>();
    let revan = |saves: &[&str]| (rows(saves), "Revan".to_string());
    vec![check("save_groups", {
        expect(
            &format!("one character at a time, switched round: {characters:?}"),
            characters
                == vec![
                    revan(&["Upper City", "Lower City", "Hideout"]),
                    revan(&["Endar Spire"]),
                    (rows(&["Old one"]), "Old Save Game".to_string()),
                    revan(&["Upper City", "Lower City", "Hideout"]),
                ],
        )
        .and_then(|()| {
            expect(
                &format!("the bookmarked save's row alone shows a bookmark: {marks:?}"),
                marks.iter().map(|(_, mark)| *mark).collect::<Vec<_>>() == [false, true, false],
            )
        })
        .and_then(|()| {
            expect(
                &format!(
                    "a right click bookmarks, and takes a bookmark away: {marked:?} {unmarked:?}"
                ),
                marked == vec![Intent::BookmarkSave("a2".into(), true)]
                    && unmarked == vec![Intent::BookmarkSave("a1".into(), false)],
            )
        })
        .and_then(|()| {
            expect(
                &format!(
                    "a middle click renames in the save name box: {renaming:?} {renamed:?} \
                     {after_rename:?}"
                ),
                renaming == ("save_rename", "Lower City".to_string())
                    && renamed == vec![Intent::RenameSave("a1".into(), "Swoop race".into())]
                    && after_rename == Some("load"),
            )
        })
        .and_then(|()| {
            expect(
                &format!(
                    "a Ctrl+click picks a save in select mode, a click another, and Cancel \
                     leaves it: {by_ctrl:?} {by_click:?} {cancelled:?}"
                ),
                by_ctrl == ("Delete (1)".into(), "Cancel".into())
                    && by_click == "Delete (2)"
                    && cancelled == (Some("load"), "Delete".into(), "Back".into()),
            )
        })
        .and_then(|()| {
            expect(
                &format!("Ctrl+A passes the bookmarked save by: {all:?}"),
                all == ("Delete (2)".into(), vec![true, false, true]),
            )
        })
        .and_then(|()| {
            expect(
                &format!(
                    "a click picks the bookmarked save, a second lets it go: {by_hand:?} {let_go:?}"
                ),
                by_hand == "Delete (3)" && let_go == "Delete (2)",
            )
        })
        .and_then(|()| {
            expect(
                &format!(
                    "Delete asks, then deletes the saves picked: {asked:?} {deleted:?} {back_on:?}"
                ),
                asked == Some("save_delete")
                    && deleted
                        == vec![
                            Intent::DeleteSave("a2".into()),
                            Intent::DeleteSave("a0".into()),
                        ]
                    && back_on == Some("load"),
            )
        })
        .and_then(|()| {
            expect(
                &format!("Escape leaves select mode, then closes: {first_back:?} {second_back:?}"),
                first_back == (Some("load"), "Back".into()) && second_back.is_none(),
            )
        })
        .and_then(|()| {
            expect(
                &format!("in play, the character played: {in_play:?} {none_yet:?}"),
                in_play == (rows(&["New save", "Endar Spire"]), "Revan".into())
                    && none_yet == ((rows(&["New save"]), "Bastila".into()), true),
            )
        })
        .and_then(|()| {
            expect(
                &format!("hosting, no select mode: {hosting:?}"),
                hosting == "Back",
            )
        })
        .and_then(|()| {
            expect(
                &format!("no buttons added, the list at its own place: {added:?} {list:?}"),
                added == [false; 4] && list.is_some_and(|list| list.top == 83),
            )
        })
        .map(|()| "characters, bookmarks, rename, select mode, delete".into())
    })]
}

/// The picture a box of the top screen shows (`tab::image`), if it shows
/// one: "" for an empty box.
fn picture(stack: &Stack, vm: &ViewModel, tag: &str) -> Option<String> {
    stack.state_of(tag, vm).and_then(|state| state.fill)
}

/// The save screens' hints for the mouse and the keys: while no pad plays,
/// the Load screen's foot shows what a right click, a middle click, a
/// Ctrl+click and Ctrl+A do, each only where it does something, each input
/// as its icon (`icons::RIGHT_CLICK`), which the hint bar draws as it draws
/// the pad's buttons; while a pad plays, the pad's hints stand there
/// instead.
pub(super) fn save_mouse_hints() -> Vec<Check> {
    use crate::draw::TextureId;
    use crate::icons::{CTRL_A, CTRL_CLICK, MIDDLE_CLICK, RIGHT_CLICK};
    use crate::skin::Source;
    let mut assets = Fake::new();
    assets.layouts.insert("saveload", saveload());
    let vm = grouped_vm();
    let named = |stack: &Stack, assets: &mut Fake, vm: &ViewModel| -> Vec<(String, String)> {
        (stack.foot_hints(assets, vm).into_iter())
            .map(|hint| {
                let inputs = hint.inputs.join(" ");
                let words = String::from_utf8_lossy(&hint.words).into_owned();
                (inputs, words)
            })
            .collect()
    };
    let mut load = opened("load", &mut assets, &vm);
    let first = named(&load, &mut assets, &vm);
    // The bookmarked save under it.
    load.step(&mut assets, &vm, &keys(&[Key::Down]));
    let marked = named(&load, &mut assets, &vm);
    load.step(&mut assets, &vm, &keys(&[Key::SelectAll]));
    let selecting = named(&load, &mut assets, &vm);
    let mut damaged_vm = grouped_vm();
    damaged_vm.saves[0].damaged = true;
    let damaged_load = opened("load", &mut assets, &damaged_vm);
    let damaged = named(&damaged_load, &mut assets, &damaged_vm);
    let mut host = opened("host", &mut assets, &vm);
    // Past the "New game" row onto the first save.
    host.click_row("LB_GAMES", 1);
    host.step(&mut assets, &vm, &keys(&[]));
    let hosted = named(&host, &mut assets, &vm);
    let pad = ViewModel {
        pad_playing: true,
        ..grouped_vm()
    };
    let padded = opened("load", &mut assets, &pad);
    let pad_keys = (padded.foot_hints(&mut assets, &pad).into_iter())
        .all(|hint| hint.inputs.is_empty() && !hint.buttons.is_empty());
    // The bar draws each input's icon, as it draws a pad's button.
    let mut fake = Fake::new();
    let mut painter = crate::paint::Painter::new(&mut fake, crate::paint::Palette::k1());
    let mut out = crate::draw::DrawList::default();
    let icons = [RIGHT_CLICK, MIDDLE_CLICK, CTRL_CLICK, CTRL_A];
    let bar: Vec<crate::paint::Hint> = (icons.iter())
        .map(|input| crate::paint::Hint {
            buttons: Vec::new(),
            inputs: vec![input],
            words: b"Words".to_vec(),
            shorter: Vec::new(),
            progress: None,
        })
        .collect();
    painter.hint_bar(("xbox", None), (&bar, None), (800.0, 600.0), 0.0, &mut out);
    let drawn: Vec<&str> = (icons.iter().copied())
        .filter(|icon| {
            (fake.asked.iter()).any(|(source, name)| *source == Source::Campaign && name == icon)
        })
        .collect();
    let images = out
        .quads
        .iter()
        .filter(|quad| quad.texture != TextureId::WHITE)
        .count();
    let pair = |keys: &str, words: &str| (keys.to_string(), words.to_string());
    vec![check(
        "save_mouse_hints",
        expect(
            &format!("a save chosen, all four: {first:?}"),
            first
                == [
                    pair(RIGHT_CLICK, "Bookmark"),
                    pair(MIDDLE_CLICK, "Rename"),
                    pair(CTRL_CLICK, "Select Saves"),
                    pair(CTRL_A, "Select All"),
                ],
        )
        .and_then(|()| {
            expect(
                &format!("a bookmarked save: {marked:?}"),
                marked.first() == Some(&pair(RIGHT_CLICK, "Remove Bookmark")),
            )
        })
        .and_then(|()| {
            expect(
                &format!("in select mode, no rename or Ctrl+click: {selecting:?}"),
                selecting
                    == [
                        pair(RIGHT_CLICK, "Remove Bookmark"),
                        pair(CTRL_A, "Select All"),
                    ],
            )
        })
        .and_then(|()| {
            expect(
                &format!("a damaged save drops Rename: {damaged:?}"),
                damaged
                    == [
                        pair(RIGHT_CLICK, "Bookmark"),
                        pair(CTRL_CLICK, "Select Saves"),
                        pair(CTRL_A, "Select All"),
                    ],
            )
        })
        .and_then(|()| {
            expect(
                &format!("the host screen drops both Ctrl hints: {hosted:?}"),
                hosted == [pair(RIGHT_CLICK, "Bookmark"), pair(MIDDLE_CLICK, "Rename")],
            )
        })
        .and_then(|()| expect("while a pad plays, the pad's hints", pad_keys))
        .and_then(|()| {
            expect(
                &format!("the bar draws each input's icon: {drawn:?}, {images} pictures"),
                drawn == icons && images == icons.len(),
            )
        })
        .map(|()| {
            "the save screens show icons for what the mouse and the keys do while no pad plays"
                .into()
        }),
    )]
}

/// The hint bar's words take the colour a layout writes its buttons' words
/// in (`screen::hint_tint`), passing over a button lit in the highlight
/// colour, so the journal's hints are in the interface's own colour, as
/// every other screen's are, and not in the pale highlight (yellow in
/// KOTOR 1) its first button is written in.
pub(super) fn hint_colour() -> Vec<Check> {
    let stock = crate::tokens::UiTokens::embedded();
    let coloured = |tag: &str, color: [f32; 3]| {
        let mut control = button(tag, [20, 20, 100, 20], b"Words");
        if let Some(text) = control.text.as_mut() {
            text.color = Some(color);
        }
        control
    };
    let tint = |controls: Vec<Control>| crate::screen::hint_tint(&root(800, 600, controls));
    let (base, hilight) = (stock.tsl_layout.base, stock.tsl_layout.hilight);
    let lit_first = tint(vec![
        coloured("BTN_LIT", hilight),
        coloured("BTN_EXIT", base),
    ]);
    let engine_lit = tint(vec![
        coloured("BTN_LIT", stock.tsl_engine.hilight),
        coloured("BTN_EXIT", base),
    ]);
    let k1_lit = tint(vec![
        coloured("BTN_LIT", stock.k1.hilight),
        coloured("BTN_EXIT", stock.k1.base),
    ]);
    let all_lit = tint(vec![coloured("BTN_LIT", hilight)]);
    let plain = tint(vec![
        coloured("BTN_EXIT", base),
        coloured("BTN_LIT", hilight),
    ]);
    vec![check(
        "hint_colour",
        expect(
            &format!("a lit button first, the next one's colour: {lit_first:?}"),
            lit_first == Some(base) && engine_lit == Some(base),
        )
        .and_then(|()| {
            expect(
                &format!("KOTOR 1's yellow passed over too: {k1_lit:?}"),
                k1_lit == Some(stock.k1.base),
            )
        })
        .and_then(|()| {
            expect(
                &format!("only lit buttons, the palette's base: {all_lit:?}"),
                all_lit.is_none(),
            )
        })
        .and_then(|()| {
            expect(
                &format!("the first button's colour as before: {plain:?}"),
                plain == Some(base),
            )
        })
        .map(|()| "hints in the interface's colour, never the highlight".into()),
    )]
}

/// The save screens' party boxes and bumpers (`kjk_game::screens::save_groups`):
/// - the three boxes under the save's picture show the portraits of the
///   save's party, the leader's in `LBL_PM1`, and a box with no member
///   stays empty and is not hidden;
/// - for a new save, the Save screen's boxes show the party playing now;
/// - the pad's bumpers show the next and the previous character's saves,
///   with a click, and the pad's hints name them;
/// - the main menu's screen for a game alone is titled Single Player.
pub(super) fn save_party() -> Vec<Check> {
    let mut assets = Fake::new();
    assets.layouts.insert("saveload", saveload());
    let mut vm = grouped_vm();
    vm.saves[0].party = vec!["po_pmhc01".into(), "po_pcarth".into()];
    vm.saves[0].played = Some(6180);
    vm.saves[0].when = "13:41:07 - 20, 08, 2024".into();
    vm.saves[0].area = "Peragus - Administration Level".into();
    vm.saves[2].when = "21:46:51 - 05, 10, 2024".into();
    vm.pad_playing = true;
    let mut load = opened("load", &mut assets, &vm);
    let boxes = ["LBL_PM1", "LBL_PM2", "LBL_PM3"].map(|tag| picture(&load, &vm, tag));
    let rows = games(&load, &vm);
    let panel =
        ["LBL_PLANETNAME", "LBL_AREANAME", "LBL_TIMEPLAYED"].map(|tag| words(&load, &vm, tag));
    // The save under it, made before saves kept their time played.
    load.step(&mut assets, &vm, &keys(&[Key::Down]));
    let old_time = words(&load, &vm, "LBL_TIMEPLAYED");
    let shown = !["LBL_PM1", "LBL_PM2", "LBL_PM3"]
        .iter()
        .any(|tag| hidden_on(&load, &vm, tag));
    let hints: Vec<(String, String)> = load
        .hints(&mut assets, &vm)
        .into_iter()
        .map(|hint| {
            (
                hint.buttons.join("+"),
                String::from_utf8_lossy(&hint.words).into_owned(),
            )
        })
        .collect();
    let first = games(&load, &vm);
    let clicked = load
        .step(&mut assets, &vm, &keys(&[Key::NextTab]))
        .sounds
        .contains(&crate::intent::GuiSound::Clicked);
    let next = games(&load, &vm);
    let switched_cursor = load.cursor_shown("LB_GAMES");
    load.step(&mut assets, &vm, &keys(&[Key::PrevTab]));
    let back = games(&load, &vm);
    // A new save: the party playing now.
    let mut playing = grouped_vm();
    playing.here = Some(crate::vm::SaveView {
        area: "Taris".into(),
        module: "tar_m02aa".into(),
        ..crate::vm::SaveView::default()
    });
    playing.party = vec![crate::vm::MemberView {
        portrait: Some("po_pmhc01".into()),
        ..crate::vm::MemberView::default()
    }];
    let save = opened("save", &mut assets, &playing);
    let now = picture(&save, &playing, "LBL_PM1");
    let solo = opened("solo", &mut assets, &ViewModel::default());
    let title = words(&solo, &ViewModel::default(), "LBL_PANELNAME");
    let pair = |buttons: &str, words: &str| (buttons.to_string(), words.to_string());
    vec![check(
        "save_party",
        expect(
            &format!("the save's party in the boxes, the third empty: {boxes:?}, shown {shown}"),
            boxes
                == [
                    Some("po_pmhc01".to_string()),
                    Some("po_pcarth".to_string()),
                    Some(String::new()),
                ]
                && shown,
        )
        .and_then(|()| {
            expect(
                &format!("a new save shows the party now: {now:?}"),
                now.as_deref() == Some("po_pmhc01"),
            )
        })
        .and_then(|()| {
            expect(
                &format!("the time and day under each save's name: {rows:?}"),
                rows.first().map(String::as_str) == Some("Upper City\n13:41:07 - 20, 08, 2024")
                    && rows.get(1).map(String::as_str)
                        == Some("Lower City\n21:46:51 - 05, 10, 2024"),
            )
        })
        .and_then(|()| {
            expect(
                &format!(
                    "the planet, the area and the time played, or an old save's day: \
                     {panel:?} {old_time:?}"
                ),
                panel == ["Peragus", "Administration Level", "Time: 1H 43M"]
                    && old_time == "21:46:51 - 05, 10, 2024",
            )
        })
        .and_then(|()| {
            expect(
                &format!(
                    "RB shows the next character, LB the one before, and resets list cursor: \
                     {first:?} {next:?} {back:?}, clicked {clicked}, cursor {switched_cursor:?}"
                ),
                first != next
                    && !next.is_empty()
                    && back == first
                    && clicked
                    && switched_cursor == Some(0),
            )
        })
        .and_then(|()| {
            expect(
                &format!("the bumpers' hint: {hints:?}"),
                hints.contains(&pair("LeftTrigger+RightTrigger", "Switch Characters")),
            )
        })
        .and_then(|()| {
            expect(
                &format!("the solo screen's title: {title:?}"),
                title == "Single Player",
            )
        })
        .map(|()| "the party's portraits, the bumpers and the title".into()),
    )]
}

/// The save screens with a pad (`kjk_game::screens::save_groups`):
/// - the row of buttons is left out, and the list keeps its whole height;
/// - the row the pad's cursor is on shows as focused while the list has
///   the focus;
/// - X bookmarks the save pointed at and never loads it;
/// - Y turns select mode on, A then picks the save the cursor is on, the
///   next Y picks every save that is not bookmarked, and B leaves select
///   mode without closing the screen;
/// - the pad's hints name X, Y and the View button by what they do, and
///   with the focus on a button under the list no two hints say the same;
/// - the View button opens the rename box with the pad's keyboard under
///   it: A types the focused key, X takes away a letter, Y types a space,
///   and Menu renames the save;
/// - the list stays as it is when the mouse takes over from the pad.
pub(super) fn save_groups_pad() -> Vec<Check> {
    let mut assets = Fake::new();
    assets.layouts.insert("saveload", saveload());
    assets.layouts.insert("confirm", confirm_box());
    assets.layouts.insert("savename", savename());
    let pad = ViewModel {
        pad_playing: true,
        ..grouped_vm()
    };
    let mut load = opened("load", &mut assets, &pad);
    let no_row = load.extent_of("BTN_BOOKMARK").is_none()
        && load
            .extent_of("LB_GAMES")
            .is_some_and(|list| list.top == 83);
    // The list has the focus as the screen opens: the pad moves its cursor
    // down a row and back.
    load.step(&mut assets, &pad, &keys(&[Key::Down]));
    load.step(&mut assets, &pad, &keys(&[Key::Up]));
    let cursor = load.cursor_shown("LB_GAMES");
    let only = |intents: Vec<Intent>| -> Vec<Intent> {
        intents
            .into_iter()
            .filter(|intent| !matches!(intent, Intent::Sound(_)))
            .collect()
    };
    let x = only(load.step(&mut assets, &pad, &keys(&[Key::Primary])).intents);
    let hint_words = |stack: &Stack, assets: &mut Fake| {
        stack
            .hints(assets, &pad)
            .into_iter()
            .map(|hint| {
                (
                    hint.buttons.join("+"),
                    String::from_utf8_lossy(&hint.words).into_owned(),
                )
            })
            .collect::<Vec<_>>()
    };
    let hints = hint_words(&load, &mut assets);
    // The focus moved down to a button under the list: no two hints say
    // the same, so A's Select and Y's Select Saves stand apart.
    let mut below = opened("load", &mut assets, &pad);
    for _ in 0..6 {
        if below.focused().is_some_and(|tag| tag.starts_with("BTN_")) {
            break;
        }
        below.step(&mut assets, &pad, &keys(&[Key::Down]));
    }
    let on_button = below.focused().map(str::to_string);
    let button_hints = hint_words(&below, &mut assets);
    let distinct = {
        let mut said: Vec<&str> = button_hints
            .iter()
            .map(|(_, words)| words.as_str())
            .collect();
        let all = said.len();
        said.sort_unstable();
        said.dedup();
        said.len() == all
    };
    load.step(&mut assets, &pad, &keys(&[Key::Second]));
    load.step(&mut assets, &pad, &keys(&[Key::Activate]));
    let picked_one = words(&load, &pad, "BTN_DELETE");
    let select_hints = hint_words(&load, &mut assets);
    load.step(&mut assets, &pad, &keys(&[Key::Second]));
    let picked_all = words(&load, &pad, "BTN_DELETE");
    load.step(&mut assets, &pad, &keys(&[Key::Back]));
    let left = (
        load.top().map(|screen| screen.0),
        words(&load, &pad, "BTN_DELETE"),
    );
    // Rewinding the screen (for example after bulk delete) leaves select mode.
    load.step(&mut assets, &pad, &keys(&[Key::Second]));
    load.rewind("load");
    let rewound_delete = words(&load, &pad, "BTN_DELETE");
    // The View button: the rename box with the keyboard; Done disables when empty.
    load.step(&mut assets, &pad, &keys(&[Key::Third]));
    let opened_keys = (
        load.top().map(|screen| screen.0),
        load.extent_of("BTN_KEY10").is_some(),
    );
    let done_enabled = load
        .state_of(crate::keyboard::DONE, &pad)
        .is_some_and(|state| !state.disabled);
    load.step(&mut assets, &pad, &keys(&[Key::Activate]));
    let keyboard = (opened_keys, load.focused().map(str::to_string));
    let typed_q = named(&mut load).1;
    load.step(&mut assets, &pad, &keys(&[Key::Primary]));
    load.step(&mut assets, &pad, &keys(&[Key::Second]));
    let spaced = named(&mut load).1;
    // Empty the box to check Done disables, then restore the name and accept.
    load.step(&mut assets, &pad, &keys(&[Key::Backspace; 40]));
    let done_disabled_empty = load
        .state_of(crate::keyboard::DONE, &pad)
        .is_some_and(|state| state.disabled);
    load.step(&mut assets, &pad, &typed("Upper City "));
    let renamed: Vec<Intent> = load
        .step(&mut assets, &pad, &keys(&[Key::Accept]))
        .intents
        .into_iter()
        .filter(|intent| matches!(intent, Intent::RenameSave(..)))
        .collect();
    // The mouse takes over: the list stays as it is, with no buttons added.
    let mouse = grouped_vm();
    let mut back = opened("load", &mut assets, &pad);
    back.step(&mut assets, &mouse, &keys(&[]));
    back.step(&mut assets, &mouse, &keys(&[]));
    let same = back.extent_of("BTN_BOOKMARK").is_none()
        && back
            .extent_of("LB_GAMES")
            .is_some_and(|list| list.top == 83);
    let pair = |buttons: &str, words: &str| (buttons.to_string(), words.to_string());
    vec![check("save_groups_pad", {
        expect(
            &format!("no row of buttons, the list whole: {no_row}"),
            no_row,
        )
        .and_then(|()| {
            expect(
                &format!("the cursor's row shown: {cursor:?}"),
                cursor == Some(0),
            )
        })
        .and_then(|()| {
            expect(
                &format!("X bookmarks, and loads nothing: {x:?}"),
                x == vec![Intent::BookmarkSave("a2".into(), true)],
            )
        })
        .and_then(|()| {
            expect(
                &format!("the hints: {hints:?}"),
                [
                    pair("West", "Bookmark"),
                    pair("North", "Select Saves"),
                    pair("Select", "Rename"),
                ]
                .iter()
                .all(|hint| hints.contains(hint)),
            )
        })
        .and_then(|()| {
            expect(
                &format!(
                    "on a button ({on_button:?}), no two hints say the same: {button_hints:?}"
                ),
                on_button
                    .as_deref()
                    .is_some_and(|tag| tag.starts_with("BTN_"))
                    && distinct
                    && button_hints.contains(&pair("North", "Select Saves")),
            )
        })
        .and_then(|()| {
            expect(
                &format!(
                    "Y, then A picks, Y picks the rest, B leaves: {picked_one:?} \
                     {select_hints:?} {picked_all:?} {left:?}"
                ),
                picked_one == "Delete (1)"
                    && select_hints.contains(&pair("North", "Select All"))
                    && select_hints.contains(&pair("East", "Cancel"))
                    && picked_all == "Delete (2)"
                    && left == (Some("load"), "Delete".into()),
            )
        })
        .and_then(|()| {
            expect(
                &format!(
                    "the View button opens the keyboard, which types: {keyboard:?} \
                     {typed_q:?} {spaced:?} {renamed:?}, done {done_enabled}/{done_disabled_empty}, \
                     rewound {rewound_delete:?}"
                ),
                keyboard == ((Some("save_rename"), true), Some("BTN_KEY10".into()))
                    && typed_q == "Upper Cityq"
                    && spaced == "Upper City "
                    && renamed == vec![Intent::RenameSave("a2".into(), "Upper City".into())]
                    && done_enabled
                    && done_disabled_empty
                    && rewound_delete == "Delete",
            )
        })
        .and_then(|()| expect(&format!("the mouse leaves the list as it is: {same}"), same))
        .map(|()| "no row, X, Y, A, B, View, the keyboard".into())
    })]
}

/// A save made after a console command changed the game says "Cheats used"
/// on the Load Game, Save Game and Solo screens, and no other save does.
pub(super) fn save_cheats() -> Vec<Check> {
    let mut assets = Fake::new();
    assets.layouts.insert("saveload", saveload());
    let mut vm = saves_vm();
    vm.saves[0].cheats = true;
    // Each screen's label on its first row, then on the row under it.
    let shown = |stack: &Stack| {
        stack
            .state_of("LBL_TIMEPLAYED", &vm)
            .map(|state| (!state.hidden).then(|| state.text.unwrap_or_else(Vec::new)))
    };
    // The Solo screen's first key takes the focus to its list.
    let mut told = |screen: &str, moves: &[Key]| {
        let mut stack = opened(screen, &mut assets, &vm);
        let first = shown(&stack);
        stack.step(&mut assets, &vm, &keys(moves));
        [first, shown(&stack)]
    };
    // A save from before saves kept their time played shows when it was
    // saved, and "Cheats used" after it when cheats were used. A new save
    // and a new game show nothing there.
    let when = "2026-10-02 18:25 UTC";
    let used = Some(Some(crate::strings::bytes(&format!(
        "{when}, {}",
        crate::strings::CHEATS_USED
    ))));
    let plain = Some(Some(crate::strings::bytes(when)));
    // Saving and on the Solo screen, the list's first row is a new save or
    // a new game.
    let down = [Key::Down];
    let got = [
        told("load", &down),
        told("save", &down),
        told("solo", &[Key::Up, Key::Down]),
    ];
    let want = [
        [used.clone(), plain],
        [Some(None), used.clone()],
        [Some(None), used],
    ];
    vec![check(
        "save_cheats",
        expect(
            &format!("the label on two rows of load, save, solo: {got:?}"),
            got == want,
        )
        .map(|()| "Cheats used on the marked save alone".into()),
    )]
}

/// The bumpers switch the menu bar's tabs with the click that a press on
/// the bar's tab makes (`kjk_game::screens::tabs::key`).
pub(super) fn bar_bumper_click() -> Vec<Check> {
    let mut out = Vec::new();
    let vm = ViewModel::default();
    let taken = crate::screens::tabs::key(Key::NextTab, "inventory", &vm, &mut out);
    vec![check(
        "bar_bumper_click",
        expect(
            &format!("a click, then the next tab: {out:?}"),
            taken
                && out.first() == Some(&Intent::Sound(crate::intent::GuiSound::Clicked))
                && matches!(out.get(1), Some(Intent::Swap(_))),
        )
        .map(|()| format!("{out:?}")),
    )]
}

/// A save is chosen as the cursor comes to it, so a pad's A on it loads.
/// The pad's X bookmarks the save, and never loads it
/// (`kjk_game::screens::save_groups`).
pub(super) fn pad_saves() -> Vec<Check> {
    let mut assets = Fake::new();
    assets.layouts.insert("saveload", saveload());
    let vm = saves_vm();
    let mut by_a = opened("load", &mut assets, &vm);
    by_a.press("LB_GAMES");
    by_a.step(&mut assets, &vm, &keys(&[]));
    let a = by_a.step(&mut assets, &vm, &keys(&[Key::Activate])).intents;
    let mut by_x = opened("load", &mut assets, &vm);
    by_x.press("LB_GAMES");
    by_x.step(&mut assets, &vm, &keys(&[]));
    let x: Vec<Intent> = (by_x.step(&mut assets, &vm, &keys(&[Key::Primary])).intents)
        .into_iter()
        .filter(|intent| !matches!(intent, Intent::Sound(_)))
        .collect();
    let loaded = vec![Intent::Session(SessionIntent::Solo {
        save: Some("quick".into()),
        character: None,
        campaign: None,
    })];
    vec![check(
        "pad_saves",
        expect(
            &format!("A loads, X bookmarks: {a:?} / {x:?}"),
            a == loaded && x == vec![Intent::BookmarkSave("quick".into(), true)],
        )
        .map(|()| format!("{a:?}")),
    )]
}

pub(super) fn saves() -> Vec<Check> {
    let mut assets = Fake::new();
    assets.layouts.insert("saveload", saveload());
    assets.layouts.insert("savename", savename());
    assets.layouts.insert("confirm", confirm_box());
    let vm = saves_vm();
    // A new save: its name asked in KOTOR's box, the area's offered.
    let mut fresh = opened("save", &mut assets, &vm);
    let rows = games(&fresh, &vm);
    press(&mut fresh, &mut assets, &vm, "BTN_SAVELOAD");
    let offered = named(&mut fresh);
    press(&mut fresh, &mut assets, &vm, "BTN_CANCEL");
    let cancelled = fresh.top().map(|id| id.0);
    // An old save: overwriting it confirmed first, then its name offered,
    // typed over; OK saves.
    let mut save = opened("save", &mut assets, &vm);
    save.step(&mut assets, &vm, &keys(&[Key::Down]));
    let shot = save
        .state_of("LBL_SCREENSHOT", &vm)
        .and_then(|state| state.fill);
    press(&mut save, &mut assets, &vm, "BTN_SAVELOAD");
    let confirming = save.top().map(|id| id.0);
    press(&mut save, &mut assets, &vm, "BTN_OK");
    let over = named(&mut save);
    save.step(&mut assets, &vm, &typed("Mine"));
    let saved = press(&mut save, &mut assets, &vm, "BTN_OK");
    // A row chosen writes nothing until Save; a copy's name is offered
    // unmarked.
    let mut doomed = opened("save", &mut assets, &vm);
    doomed.step(&mut assets, &vm, &keys(&[Key::Down, Key::Down]));
    let chosen = doomed
        .step(&mut assets, &vm, &keys(&[Key::Activate]))
        .intents;
    let still = doomed.top().map(|id| id.0);
    press(&mut doomed, &mut assets, &vm, "BTN_SAVELOAD");
    press(&mut doomed, &mut assets, &vm, "BTN_OK");
    let over_copy = named(&mut doomed);
    press(&mut doomed, &mut assets, &vm, "BTN_CANCEL");
    let deleted = press(&mut doomed, &mut assets, &vm, "BTN_DELETE");
    let mut load = opened("load", &mut assets, &vm);
    let load_rows = games(&load, &vm);
    let loaded = press(&mut load, &mut assets, &vm, "BTN_SAVELOAD");
    let none = ViewModel::default();
    let empty = opened("load", &mut assets, &none);
    let nothing = empty
        .state_of("BTN_SAVELOAD", &none)
        .is_some_and(|state| state.disabled)
        && games(&empty, &none) == ["No saved games"];
    let mut solo = opened("solo", &mut assets, &vm);
    solo.step(&mut assets, &vm, &keys(&[Key::Up, Key::Down]));
    let menu = press(&mut solo, &mut assets, &vm, "BTN_SAVELOAD");
    // A save hosted for the seats chosen (I31: its guests take its
    // companions), the cycler not greyed while it is pointed at.
    let mut host = opened("host", &mut assets, &vm);
    host.step(&mut assets, &vm, &keys(&[Key::Up, Key::Down]));
    press(&mut host, &mut assets, &vm, "BTN_DELETE");
    let cycler = host.state_of("BTN_DELETE", &vm);
    let hosted = press(&mut host, &mut assets, &vm, "BTN_SAVELOAD");
    let load = |id: &str| {
        vec![Intent::Session(SessionIntent::Solo {
            save: Some(id.into()),
            character: None,
            campaign: None,
        })]
    };
    vec![check("save_load", {
        expect(
            &format!("a new save, then the saves, a copy marked: {rows:?}"),
            rows == [
                "New save",
                "Quick save\n2026-10-02 18:25 UTC",
                "First steps (from Ana)\n2026-10-02 18:25 UTC",
            ],
        )
        .and_then(|()| {
            let name = |name: &str| ("save_name", name.to_string());
            expect(
                &format!(
                    "the area's name offered, Cancel back to the list; overwriting \
                     confirmed, the save's name over it, a copy's unmarked: {offered:?} \
                     {cancelled:?} {confirming:?} {over:?} {over_copy:?}"
                ),
                offered == name("Upper City")
                    && cancelled == Some("save")
                    && confirming == Some("save_overwrite")
                    && over == name("Quick save")
                    && over_copy == name("First steps"),
            )
        })
        .and_then(|()| {
            expect(
                &format!("a row chosen writes nothing: {chosen:?} {still:?}"),
                chosen.is_empty() && still == Some("save"),
            )
        })
        .and_then(|()| {
            expect(
                &format!("the save's module's image: {shot:?}"),
                shot.as_deref() == Some("load_tar_m02aa"),
            )
        })
        .and_then(|()| {
            expect(
                &format!("OK writes over the save pointed at, as typed: {saved:?}"),
                saved
                    == vec![Intent::Save {
                        slot: Some("quick".into()),
                        name: "Mine".into(),
                    }],
            )
        })
        .and_then(|()| {
            expect(
                &format!("Delete the save pointed at: {deleted:?}"),
                deleted == vec![Intent::DeleteSave("0001".into())],
            )
        })
        .and_then(|()| {
            expect(
                &format!("loading lists the saves and loads one: {load_rows:?} {loaded:?}"),
                load_rows
                    == [
                        "Quick save\n2026-10-02 18:25 UTC",
                        "First steps (from Ana)\n2026-10-02 18:25 UTC",
                    ]
                    && loaded == load("quick"),
            )
        })
        .and_then(|()| expect("with no saves, nothing to load", nothing))
        .and_then(|()| {
            expect(
                &format!("the main menu loads the save pointed at: {menu:?}"),
                menu == load("quick"),
            )
        })
        .and_then(|()| {
            expect(
                &format!("a save hosted for the seats chosen: {hosted:?}"),
                cycler.is_some_and(|state| !state.disabled)
                    && hosted
                        == vec![Intent::Session(SessionIntent::Host {
                            save: Some("quick".into()),
                            seats: crate::screens::main_menu::SEATS % 3 + 1,
                            port: crate::intent::DEFAULT_PORT,
                            character: None,
                            campaign: None,
                        })],
            )
        })
        .map(|()| "save, overwrite, delete, load, host a save".into())
    })]
}

fn bar() -> Gui {
    let icon = |tag: &str, left: i32| Control {
        kind: Kind::ProtoItem,
        border: Some(fmt_odyssey::gui::Border {
            fill: format!("{}_dim", tag.to_ascii_lowercase()),
            ..fmt_odyssey::gui::Border::default()
        }),
        hilight: Some(fmt_odyssey::gui::Border {
            fill: format!("{}_lit", tag.to_ascii_lowercase()),
            ..fmt_odyssey::gui::Border::default()
        }),
        ..button(tag, [left, 32, 64, 64], b"")
    };
    root(
        640,
        480,
        vec![
            icon("LBLH_EQU", 71),
            icon("LBLH_OPT", 505),
            button("BTN_EQU", [77, 43, 52, 40], b""),
            button("BTN_OPT", [511, 43, 52, 40], b""),
            button("LBL_CHAR2", [400, 420, 32, 32], b""),
            button("BTN_CHANGE2", [400, 420, 32, 32], b""),
        ],
    )
}

fn options_in_game() -> Gui {
    root(
        640,
        480,
        vec![
            linked("BTN_SAVEGAME", 1, 120, -1, 2),
            linked("BTN_GAMEPLAY", 2, 160, 1, 6),
            linked("BTN_AUTOPAUSE", 6, 200, 2, 3),
            linked("BTN_QUIT", 3, 240, 6, 10),
            linked("BTN_EXIT", 10, 400, 3, -1),
        ],
    )
}

/// Presses `quit`, then `answer` in the box it opens: the box's name, and
/// what the answer raised.
fn quit_through(
    stack: &mut Stack,
    assets: &mut Fake,
    vm: &ViewModel,
    quit: &str,
    answer: &str,
) -> (Option<&'static str>, Vec<Intent>) {
    press(stack, assets, vm, quit);
    let asked = stack.top().map(|screen| screen.0);
    (asked, press(stack, assets, vm, answer))
}

pub(super) fn in_game() -> Vec<Check> {
    let mut assets = Fake::new();
    assets.layouts.insert("confirm", confirm_box());
    assets.layouts.insert("top", bar());
    assets.layouts.insert("optionsingame", options_in_game());
    assets.layouts.insert("map", root(640, 480, Vec::new()));
    let vm = ViewModel::default();
    let mut stack = opened("options_in_game", &mut assets, &vm);
    let frame = stack.step(&mut assets, &vm, &keys(&[]));
    let lit = stack
        .state_of("LBLH_OPT", &vm)
        .is_some_and(|state| state.selected);
    let dim = stack
        .state_of("LBLH_EQU", &vm)
        .is_some_and(|state| !state.selected);
    let drawn_bar = frame
        .layers
        .first()
        .is_some_and(|layer| layer.quads.len() >= 2);
    let breaks = {
        let mut menu = opened("options_in_game", &mut assets, &vm);
        press(&mut menu, &mut assets, &vm, "BTN_AUTOPAUSE")
    };
    let unsaved = stack
        .state_of("BTN_SAVEGAME", &vm)
        .is_some_and(|state| state.disabled);
    let mut kept = opened("options_in_game", &mut assets, &vm);
    let (_, cancelled) = quit_through(&mut kept, &mut assets, &vm, "BTN_QUIT", "BTN_CANCEL");
    let kept = cancelled.is_empty() && kept.top().map(|screen| screen.0) == Some("options_in_game");
    let (asked, quit) = quit_through(
        &mut opened("options_in_game", &mut assets, &vm),
        &mut assets,
        &vm,
        "BTN_QUIT",
        "BTN_OK",
    );
    let (_, desktop) = quit_through(
        &mut opened("options_in_game", &mut assets, &vm),
        &mut assets,
        &vm,
        "BTN_QUITDESKTOP",
        "BTN_OK",
    );
    let placed = {
        // From Gameplay (the first focus) down past Break to Quit, then on.
        let mut menu = opened("options_in_game", &mut assets, &vm);
        let mut down = |times: usize| {
            for _ in 0..times {
                menu.step(&mut assets, &vm, &keys(&[Key::Down]));
            }
            menu.focused().map(str::to_string)
        };
        (down(3), down(1))
    };
    stack.step(&mut assets, &vm, &keys(&[Key::PrevTab]));
    let swapped = stack.top().map(|screen| screen.0);
    stack.step(&mut assets, &vm, &keys(&[Key::NextTab]));
    press(&mut stack, &mut assets, &vm, "BTN_EXIT");
    let exited = !stack.is_open();
    let mut back = opened("options_in_game", &mut assets, &vm);
    back.veil_world = true;
    let veiled = back
        .step(&mut assets, &vm, &keys(&[]))
        .layers
        .first()
        .and_then(|layer| layer.quads.first())
        .is_some_and(|quad| covers(quad.rect) && quad.color[3] > 0.3);
    let switched = back.switch("join", &vm) && back.top().map(|screen| screen.0) == Some("join");
    back.switch("options_in_game", &vm);
    back.step(&mut assets, &vm, &keys(&[Key::Back]));
    // A companion beside the player: its small portrait, which shows it.
    let party = ViewModel {
        party: vec![
            crate::vm::MemberView::default(),
            crate::vm::MemberView {
                portrait: Some("po_ptrask".into()),
                ..crate::vm::MemberView::default()
            },
        ],
        ..ViewModel::default()
    };
    let mut with_trask = opened("options_in_game", &mut assets, &party);
    let small = with_trask
        .state_of("LBL_CHAR2", &party)
        .and_then(|state| state.fill);
    let alone = opened("options_in_game", &mut assets, &vm).hidden("LBL_CHAR2", &vm);
    let viewed = press(&mut with_trask, &mut assets, &party, "BTN_CHANGE2");
    vec![check("menu_bar_tabs", {
        expect("the bar drawn with the tab", drawn_bar)
            .and_then(|()| expect("the options' icon lit, the others not", lit && dim))
            .and_then(|()| {
                expect(
                    &format!("the break button calls a break: {breaks:?}"),
                    breaks.contains(&Intent::Game(GameAction::Break)),
                )
            })
            .and_then(|()| expect("no saving without a world here", unsaved))
            .and_then(|()| {
                expect(
                    &format!("quit asks, then goes back to the menu: {asked:?} {quit:?}"),
                    asked == Some("quit_confirm")
                        && quit == vec![Intent::Session(SessionIntent::ToMenu)],
                )
            })
            .and_then(|()| expect("Cancel keeps the game", kept))
            .and_then(|()| {
                expect(
                    &format!("the desktop button under Quit quits: {desktop:?} {placed:?}"),
                    desktop == vec![Intent::Quit]
                        && placed.0.as_deref() == Some("BTN_QUITDESKTOP")
                        && placed.1.as_deref() == Some("BTN_EXIT"),
                )
            })
            .and_then(|()| {
                expect(
                    &format!("the shoulder swaps to the map: {swapped:?}"),
                    swapped == Some("map"),
                )
            })
            .and_then(|()| expect("Exit closes the menu", exited))
            .and_then(|()| expect("the live world dimmed under it", veiled))
            .and_then(|()| expect("a hotkey switches the open tab", switched))
            .and_then(|()| expect("Back closes the menu", !back.is_open()))
            .and_then(|()| {
                expect(
                    &format!("a companion's portrait, which shows it: {small:?} {viewed:?}"),
                    alone && small.as_deref() == Some("po_ptrask") && viewed == [Intent::View(1)],
                )
            })
            .map(|()| {
                "the bar, the options, quit (asked, to the menu or the desktop), the party".into()
            })
    })]
}

/// The pad on the in-game pages: the page's own links between its buttons
/// lead to its buttons, even where the menu bar's layout gives one of its
/// tabs the same number (KOTOR 2's Map tab and Load Game are both 14), and
/// Y shows the next party member.
pub(super) fn pad_on_pages() -> Vec<Check> {
    let mut assets = Fake::new();
    let mut bar = bar();
    for control in &mut bar.controls {
        // Every tab numbered as Gameplay is.
        control.id = 2;
    }
    assets.layouts.insert("top", bar);
    assets.layouts.insert("optionsingame", options_in_game());
    let party = ViewModel {
        party: vec![crate::vm::MemberView::default(); 3],
        viewed: 2,
        here: Some(crate::vm::SaveView::default()),
        ..ViewModel::default()
    };
    let mut menu = opened("options_in_game", &mut assets, &party);
    let mut walked = Vec::new();
    // From Save Game, where the page opens.
    for key in [Key::Down, Key::Down, Key::Up] {
        menu.step(&mut assets, &party, &keys(&[key]));
        walked.push(menu.focused().map(str::to_string));
    }
    let next = menu
        .step(&mut assets, &party, &keys(&[Key::Second]))
        .intents;
    let alone = ViewModel::default();
    let mut lone = opened("options_in_game", &mut assets, &alone);
    let none = lone
        .step(&mut assets, &alone, &keys(&[Key::Second]))
        .intents;
    // Where the game may not be saved (nowhere to save from), the page
    // opens on the next of its first choices: Gameplay.
    let lone_focus = lone.focused().map(str::to_string);
    let tags = |tags: [&str; 3]| tags.map(|tag| Some(tag.to_string())).to_vec();
    vec![check("pad_on_pages", {
        expect(
            &format!("opens on Save Game, else Gameplay: {lone_focus:?}"),
            lone_focus.as_deref() == Some("BTN_GAMEPLAY"),
        )
        .and_then(|()| {
            expect(
                &format!("Up and Down follow the page's own links: {walked:?}"),
                walked == tags(["BTN_GAMEPLAY", "BTN_AUTOPAUSE", "BTN_GAMEPLAY"]),
            )
        })
        .and_then(|()| {
            expect(
                &format!("Y shows the next member, round to the first: {next:?}"),
                next.contains(&Intent::View(0)),
            )
        })
        .and_then(|()| {
            expect(
                &format!("Y does nothing alone: {none:?}"),
                !none.iter().any(|intent| matches!(intent, Intent::View(_))),
            )
        })
        .map(|()| "the page's links past the bar's numbers, Y for the next member".into())
    })]
}

/// `confirm` as the game places it: a popup, with Cancel beside OK.
fn confirm_box() -> Gui {
    let mut list = button("LB_MESSAGE", [6, 6, 278, 40], b"");
    list.kind = Kind::ListBox;
    list.proto = Some(Box::new(Control {
        kind: Kind::Label,
        ..button("PROTOITEM", [8, 8, 258, 18], b"")
    }));
    Gui {
        extent: Rect {
            left: 174,
            top: 210,
            width: 290,
            height: 87,
        },
        ..root(
            640,
            480,
            vec![
                list,
                linked("BTN_OK", 1, 60, -1, -1),
                linked("BTN_CANCEL", 2, 60, -1, -1),
            ],
        )
    }
}

pub(super) fn review() -> Vec<Check> {
    let mut assets = Fake::new();
    assets.layouts.insert("confirm", confirm_box());
    let vm = ViewModel {
        session: crate::vm::SessionView {
            error: Some("why".into()),
            ..crate::vm::SessionView::default()
        },
        ..ViewModel::default()
    };
    let mut broken = Stack::new(crate::screens::open);
    broken.push(Box::new(crate::screens::Layout("no_such_layout".into())));
    let refused = broken.step(&mut assets, &vm, &keys(&[])).refusals;
    let gone = !broken.is_open();
    let mut message = opened("message", &mut assets, &vm);
    let over_text = UiInput {
        // 20 px into the box (a short message leaves it as it is), the
        // layout at its own size 160 and 60 in.
        pointer: Some([160.0 + 174.0 + 20.0, 60.0 + 210.0 + 20.0]),
        moved: true,
        window: (960.0, 600.0),
        ..keys(&[])
    };
    message.step(&mut assets, &vm, &over_text);
    let still_ok = message.focused().map(str::to_string);
    let at = message.under_pointer(&vm, &over_text);
    vec![
        check("broken_layout_closes", {
            expect(
                &format!("refused once and closed: {refused:?}"),
                gone && refused.len() == 1,
            )
            .map(|()| "never a dead screen".into())
        }),
        check("message_text_not_focusable", {
            expect(
                &format!("the pointer over the message ({at:?}) leaves OK focused: {still_ok:?}"),
                still_ok.as_deref() == Some("BTN_OK") && at.as_deref() == Some("LB_MESSAGE"),
            )
            .map(|()| "OK keeps the focus".into())
        }),
        check("message_box_grows_as_kotors", message_box_grows()),
        check("message_box_grows_after_its_stretch", grows_stretched()),
        check("tutorial_pages_grow_each", pages_grow()),
        check("datapad_box_sized_as_kotor2", datapad_box()),
    ]
}

/// `confirm_box` grown to `words` at the text scale and physical pixel
/// `scales`: the box, its OK, how many lines the words wrap to and how many
/// rows the list shows.
fn grown(words: &str, scales: (f32, f32)) -> (Rect, Rect, usize, usize) {
    use crate::screen::Screen;
    let mut gui = confirm_box();
    let mut message = crate::screens::message::Message::new(words);
    let mut fake = Fake::new();
    fake.scales = scales;
    message.fit_drawn(&mut gui, &mut fake, crate::skin::Source::Campaign);
    let rows = message
        .state(
            gui.find("LB_MESSAGE").expect("the list"),
            &ViewModel::default(),
        )
        .list
        .map_or(0, |list| list.rows.len());
    let shown = crate::paint::rows_that_fit(gui.find("LB_MESSAGE").expect("the list"), None);
    let ok = gui.find("BTN_OK").expect("OK").extent;
    (gui.extent, ok, rows, shown)
}

/// A message too long for `confirm` grows it as KOTOR 2's message box
/// does. At a text size of 1 it grows a line taller at a time until it is
/// 161 tall. Then each step widens it by 40 and grows it a line taller, until
/// it is at least 440 wide (290 → 450) and 280 tall. The buttons go down
/// with the list, and what still overflows scrolls. At a text size of 1.5
/// the box grows to 660 wide (290 → 690) and 420 tall. A message that fits
/// after a few steps has grown as much wider as taller, step for step.
fn message_box_grows() -> Result<String, String> {
    let long_words = "\u{1}\u{2}\u{3} ".repeat(400);
    let (short, ..) = grown("why", (1.0, 1.0));
    // Words of the test font's four glyphs.
    let (long, ok, rows, shown) = grown(&long_words, (1.0, 1.0));
    let grown_by = long.height - 87;
    expect(
        &format!("short {short:?}; long {long:?}, OK at {ok:?}, {rows} rows in {shown}"),
        (short.width, short.height) == (290, 87)
            && long.width == 450
            && long.left == 174 - 80
            && long.height >= 280
            && (210 - grown_by / 2..210).contains(&long.top)
            && (ok.left, ok.top) == (300 + 80, 60 + grown_by)
            && rows > shown,
    )?;
    let (larger, ..) = grown(&long_words, (1.5, 1.0));
    expect(
        &format!("at a text size of 1.5: {larger:?}"),
        larger.width == 690 && larger.height >= 420,
    )?;
    // Each widening comes with a line more, once the box is 161 tall.
    let pitch = {
        use crate::draw::Textures;
        let (_, font) = Fake::new()
            .font(crate::skin::Source::Campaign, "grid")
            .ok_or("no test font")?;
        font.line_height().ceil() as i32
    };
    let first_tall = 87 + (161 - 87 + pitch - 1) / pitch * pitch;
    let steps: Vec<(i32, i32)> = (40..=160)
        .step_by(8)
        .map(|count| {
            let (grew, ..) = grown(&"\u{1}\u{2}\u{3} ".repeat(count), (1.0, 1.0));
            ((grew.width - 290) / 40, (grew.height - first_tall) / pitch)
        })
        .filter(|&(widened, _)| widened > 0 && widened < 4)
        .collect();
    expect(
        &format!("widenings and lines grown past 161 for middling words: {steps:?}"),
        !steps.is_empty()
            && steps
                .iter()
                .all(|&(widened, taller)| taller == widened || taller == widened - 1),
    )?;
    Ok(format!(
        "{long:?}, {rows} lines in {shown} rows; at 1.5 {larger:?}"
    ))
}

/// A message box opened in a 1280 × 720 window grows only once it is
/// stretched, as KOTOR 2's does. The stretch makes the 290 wide box 464 wide
/// (1.6 times), which is already wider than the 440 a box may widen to. So a
/// long message only grows it taller, to at least 280. Had it grown before
/// the stretch, it would be 450 × 1.6, 720 wide.
fn grows_stretched() -> Result<String, String> {
    let mut assets = Fake::new();
    assets.layouts.insert("confirm", confirm_box());
    let vm = ViewModel {
        session: crate::vm::SessionView {
            error: Some("\u{1}\u{2}\u{3} ".repeat(400)),
            ..crate::vm::SessionView::default()
        },
        ..ViewModel::default()
    };
    let mut stack = Stack::new(crate::screens::open);
    stack.open("message", &vm);
    let window = UiInput {
        window: (1280.0, 720.0),
        ..keys(&[])
    };
    stack.step(&mut assets, &vm, &window);
    stack.step(&mut assets, &vm, &window);
    // The box is measured by its list, which grows with it. Stretched, the
    // list is 20 narrower than the box and 56 shorter.
    let list = stack.extent_of("LB_MESSAGE").ok_or("no list")?;
    let (width, height) = (list.width + 20, list.height + 56);
    expect(
        &format!("list {list:?}: a box {width} × {height}"),
        width == 464 && height >= 280,
    )?;
    Ok(format!("a box {width} × {height}"))
}

/// A datapad's pages (`ViewModel::pages_datapad`) show in KOTOR 2's datapad
/// box. Whatever its layout says, at a text size of 1 the box is 400 × 300
/// about the layout's middle, its list 33 across and 27 down in it, 334 ×
/// 208, and its OK 120 × 28, 245 down and centred across. Words too long for it
/// widen it 40 at a time to 440, and it never grows taller. At a text size
/// of 1.5 every size is half again.
fn datapad_box() -> Result<String, String> {
    use crate::screen::Screen;
    use crate::screens::message::Pages;
    let vm = ViewModel {
        pages: vec![b"why".to_vec(), "\u{1}\u{2}\u{3} ".repeat(400).into_bytes()],
        pages_datapad: true,
        ..ViewModel::default()
    };
    let page = |at: &str, text: f32| {
        let mut gui = confirm_box();
        let mut page = Pages::new(at, &vm).expect("a page");
        let mut fake = Fake::new();
        fake.scales = (text, 1.0);
        page.fit_drawn(&mut gui, &mut fake, crate::skin::Source::Campaign);
        let extent = |tag: &str| gui.find(tag).map(|control| control.extent);
        (
            page.layout().to_string(),
            gui.extent,
            extent("LB_MESSAGE"),
            extent("BTN_OK"),
        )
    };
    let rect = |left, top, width, height| Rect {
        left,
        top,
        width,
        height,
    };
    let short = page("0", 1.0);
    let long = page("1", 1.0);
    let larger = page("0", 1.5);
    expect(
        &format!("short {short:?}; long {long:?}; at a text size of 1.5 {larger:?}"),
        short.0 == crate::screens::message::DATAPAD
            && short.1 == rect(119, 103, 400, 300)
            && short.2 == Some(rect(33, 27, 334, 208))
            && short.3 == Some(rect(140, 245, 120, 28))
            && long.1 == rect(99, 103, 440, 300)
            && larger.1 == rect(19, 28, 600, 450),
    )?;
    Ok(format!("box {:?}, widened to {:?}", short.1, long.1))
}

/// Each of a tutorial's pages is a box of its own grown to its words, OK
/// on one opens the next, and on the last only closes.
fn pages_grow() -> Result<String, String> {
    use crate::screen::Screen;
    use crate::screens::message::Pages;
    let vm = ViewModel {
        pages: vec![b"why".to_vec(), "\u{1}\u{2}\u{3} ".repeat(400).into_bytes()],
        ..ViewModel::default()
    };
    let page = |at: &str| {
        let mut gui = confirm_box();
        let mut page = Pages::new(at, &vm).expect("a page");
        page.fit_drawn(&mut gui, &mut Fake::new(), crate::skin::Source::Campaign);
        let mut out = Vec::new();
        page.press("BTN_OK", &vm, &mut out);
        (gui.extent.height, out)
    };
    let (short, turned) = page("0");
    let (long, closed) = page("1");
    expect(
        &format!("heights {short} then {long}; OK {turned:?}, then {closed:?}"),
        short == 87
            && long > 279
            && turned == [Intent::Close, Intent::OpenFor("pages", "1".into())]
            && closed == [Intent::Close],
    )?;
    Ok(format!("pages {short} then {long} tall"))
}

fn slider(tag: &str, id: i32, top: i32) -> Control {
    Control {
        kind: Kind::Slider,
        thumb: Some(fmt_odyssey::gui::Image {
            image: "thumb".into(),
            ..fmt_odyssey::gui::Image::default()
        }),
        ..linked(tag, id, top, -1, -1)
    }
}

fn check_box(tag: &str, id: i32, top: i32) -> Control {
    Control {
        kind: Kind::CheckBox,
        ..linked(tag, id, top, -1, -1)
    }
}

/// The key mapping's page and its entry, as the layouts have them.
pub(super) fn keymap_layouts(assets: &mut Fake) {
    assets.layouts.insert("optkeymapping", {
        let mut list = button("LST_EventList", [20, 60, 400, 300], b"");
        list.kind = Kind::ListBox;
        list.proto = Some(Box::new(button("PROTOITEM", [20, 60, 400, 30], b"")));
        root(
            640,
            480,
            vec![
                list,
                linked("BTN_Accept", 1, 400, -1, -1),
                linked("BTN_Cancel", 2, 440, -1, -1),
                linked("BTN_Default", 3, 460, -1, -1),
                linked("BTN_Filter_Move", 4, 20, -1, -1),
                linked("BTN_Filter_Game", 5, 30, -1, -1),
                linked("BTN_Filter_Mini", 6, 40, -1, -1),
            ],
        )
    });
    assets
        .layouts
        .insert("kjk:mouse_keyboard", mouse_keyboard_layout());
    assets.layouts.insert("confirm", confirm());
}

/// Mouse and Keyboard's own layout: the key mapping's page with its two
/// tabs and the Settings tab's controls.
pub(super) fn mouse_keyboard_layout() -> fmt_odyssey::gui::Gui {
    let mut list = button("LST_EventList", [20, 60, 400, 300], b"");
    list.kind = Kind::ListBox;
    list.proto = Some(Box::new(button("PROTOITEM", [20, 60, 400, 30], b"")));
    root(
        640,
        480,
        vec![
            list,
            linked("BTN_Accept", 1, 400, -1, -1),
            linked("BTN_Cancel", 2, 440, -1, -1),
            linked("BTN_Default", 3, 460, -1, -1),
            linked("BTN_TAB_BINDINGS", 4, 20, -1, -1),
            linked("BTN_TAB_SETTINGS", 5, 30, -1, -1),
            slider("SLI_MOUSESEN", 6, 147),
            check_box("CB_REVBUTTONS", 7, 200),
            super::vm_screens::label("LB_DESC", 300),
        ],
    )
}

/// Rebinding (`key_mapping`): the pad's tab drawn as its own buttons (the
/// unbound last), a
/// chord taken from the pad, a binding another action has named and then
/// swapped, one shared by design taken at once, Menu cancelling, a pad's
/// press let be by the keyboard's entry, and Default resetting the tab's
/// device alone.
pub(super) fn key_rebinding() -> Vec<Check> {
    use crate::vm::KeyRow;
    let mut assets = Fake::new();
    keymap_layouts(&mut assets);
    let row = |action: &str, label: &str, key: &str, shares: &[&str]| KeyRow {
        action: action.into(),
        label: label.into(),
        key: key.into(),
        movement: action == "jump",
        shares: shares.iter().map(|name| name.to_string()).collect(),
        ..Default::default()
    };
    let vm = ViewModel {
        keys: vec![
            row("jump", "Jump", "Space", &[]),
            row("use", "Use", "KeyE", &[]),
        ],
        pad_keys: vec![
            row("modifier", "Chord modifier", "LeftTrigger", &[]),
            row("jump", "Jump", "South", &[]),
            row("crouch", "Crouch", "East", &["leave_talk"]),
            row("use", "Use", "West", &[]),
            row("leave_talk", "Leave", "North", &["crouch"]),
            row("report", "Report a bug", "", &[]),
        ],
        pad_names: [
            ("South", "A"),
            ("East", "B"),
            ("West", "X"),
            ("North", "Y"),
            ("LeftTrigger", "LB"),
            ("LeftTrigger2", "LT"),
            ("Start", "Menu"),
        ]
        .map(|(button, name)| (button.to_string(), name.to_string()))
        .to_vec(),
        pad_kind: "xbox".into(),
        // As the game has it for bindings that match no preset.
        pad_base: "default".into(),
        ..ViewModel::default()
    };
    let pad = |button: &str| UiInput {
        raw: vec![format!("{}{button}", crate::screens::key_mapping::PAD_RAW)],
        keys: vec![Key::Activate],
        ..keys(&[])
    };
    let released = |button: &str| UiInput {
        raw: vec![format!(
            "{}{}{button}",
            crate::screens::key_mapping::RELEASED_RAW,
            crate::screens::key_mapping::PAD_RAW
        )],
        ..keys(&[])
    };
    // A button clicked: pressed on one frame and let go on the next. A pad
    // button binds as it is let go.
    let click = |page: &mut Stack, assets: &mut Fake, button: &str| {
        let mut intents = page.step(assets, &vm, &pad(button)).intents;
        intents.extend(page.step(assets, &vm, &released(button)).intents);
        intents
    };
    let on = |stack: &Stack, screen: &str| stack.top().map(|id| id.0) == Some(screen);
    let mut page = opened("pad_bindings", &mut assets, &vm);
    let rows: Vec<(String, Option<String>)> = page
        .state_of("LST_EventList", &vm)
        .and_then(|state| state.list)
        .map(|list| {
            list.rows
                .iter()
                .map(|row| {
                    (
                        String::from_utf8_lossy(&row.text).into_owned(),
                        row.badge.clone().or_else(|| {
                            let value = row.value.as_deref()?;
                            Some(String::from_utf8_lossy(value).into_owned())
                        }),
                    )
                })
                .collect()
        })
        .unwrap_or_else(Vec::new);
    // The first section's heading comes first (`pad_menu`), and the chord
    // modifier is the row after it.
    page.click_row(
        "LST_EventList",
        crate::screens::key_mapping::PAD_BINDINGS_FROM,
    );
    page.step(&mut assets, &vm, &keys(&[]));
    let mod_set = page.step(&mut assets, &vm, &pad("LeftTrigger2")).intents;
    let mod_closed = on(&page, "pad_bindings");
    // Step down to Jump, the next row.
    page.step(&mut assets, &vm, &keys(&[Key::Down, Key::Activate]));
    let chorded = page.step(&mut assets, &vm, &pad("LB+South")).intents;
    let chord_closed = on(&page, "pad_bindings");
    page.step(&mut assets, &vm, &keys(&[Key::Activate]));
    let first = click(&mut page, &mut assets, "West");
    let named = ask_says(&page, &vm);
    let swapped = click(&mut page, &mut assets, "West");
    page.step(&mut assets, &vm, &keys(&[Key::Down, Key::Activate]));
    let shared = click(&mut page, &mut assets, "North");
    // The modifier (LB here) waits. Holding it and clicking A binds LB+A.
    // Holding it and clicking Menu binds LB+Menu instead of cancelling.
    // Letting it go alone binds LB alone. Any other button, LT among them,
    // binds alone as it is let go.
    page.step(&mut assets, &vm, &keys(&[Key::Activate]));
    let lb_wait = page.step(&mut assets, &vm, &pad("LeftTrigger")).intents;
    let lb_chord = click(&mut page, &mut assets, "South");
    let lb_chord_closed = on(&page, "pad_bindings");
    page.step(&mut assets, &vm, &keys(&[Key::Activate]));
    page.step(&mut assets, &vm, &pad("LeftTrigger"));
    let lb_alone = page
        .step(&mut assets, &vm, &released("LeftTrigger"))
        .intents;
    page.step(&mut assets, &vm, &keys(&[Key::Activate]));
    page.step(&mut assets, &vm, &pad("LeftTrigger"));
    let lb_start = click(&mut page, &mut assets, "Start");
    page.step(&mut assets, &vm, &keys(&[Key::Activate]));
    let lt_alone = click(&mut page, &mut assets, "LeftTrigger2");
    page.step(&mut assets, &vm, &keys(&[Key::Activate]));
    let cancelled = click(&mut page, &mut assets, "Start");
    let cancel_closed = on(&page, "pad_bindings");
    let reset = press(&mut page, &mut assets, &vm, "BTN_Default");
    page.step(&mut assets, &vm, &keys(&[]));
    let reset_asks = on(&page, crate::screens::pad_presets::CONFIRM);
    page = opened("options_keymap", &mut assets, &vm);
    press(&mut page, &mut assets, &vm, "LST_EventList");
    let ignored = page.step(&mut assets, &vm, &pad("South")).intents;
    let still_open = on(&page, "key_entry");
    let shown_lt_chord = crate::screens::key_mapping::chord_name("LeftTrigger2+South", &vm);
    let setting = |key: &str, value: &str| Intent::Setting(key.into(), value.into());
    vec![check("key_rebinding", {
        expect(
            &format!("the pad's tab as its own buttons, in its own order: {rows:?}"),
            rows == [
                ("Chords".into(), None),
                ("Chord modifier".into(), Some("kjkpad_xbox_lefttrigger".into())),
                ("Movement".into(), None),
                ("Jump".into(), Some("kjkpad_xbox_south".into())),
                ("Crouch".into(), Some("kjkpad_xbox_east".into())),
                ("Interaction".into(), None),
                ("Use".into(), Some("kjkpad_xbox_west".into())),
                ("Leave".into(), Some("kjkpad_xbox_north".into())),
                ("Game".into(), None),
                ("Report a bug".into(), Some("-".into())),
            ],
        )
        .and_then(|()| {
            expect(
                &format!("modifier changed to LT: {mod_set:?} {mod_closed}"),
                mod_set == vec![setting("pad.modifier", "LeftTrigger2")] && mod_closed,
            )
        })
        .and_then(|()| {
            expect(
                &format!("an LB chord taken: {chorded:?} {chord_closed}"),
                chorded == vec![setting("pad.jump", "LB+South")] && chord_closed,
            )
        })
        .and_then(|()| {
            expect(
                &format!("another's binding named first: {first:?} {named:?}"),
                first
                    .iter()
                    .all(|intent| !matches!(intent, Intent::Setting(..)))
                    && named.starts_with(
                        "Use is already on X. Jump moves to X. Use moves to A.",
                    ),
            )
        })
        .and_then(|()| {
            expect(
                &format!("pressed again, the two swap: {swapped:?}"),
                swapped == vec![setting("pad.use", "South"), setting("pad.jump", "West")],
            )
        })
        .and_then(|()| {
            expect(
                &format!("one shared by design taken at once: {shared:?}"),
                shared == vec![setting("pad.crouch", "North")],
            )
        })
        .and_then(|()| {
            expect(
                &format!(
                    "LB chord, LB alone, LB+Menu, LT at once, name: wait {lb_wait:?}, chord {lb_chord:?} {lb_chord_closed}, alone {lb_alone:?}, start {lb_start:?}, LT {lt_alone:?}, shown {shown_lt_chord:?}"
                ),
                lb_wait.is_empty()
                    && lb_chord == vec![setting("pad.crouch", "LB+South")]
                    && lb_chord_closed
                    && lb_alone == vec![setting("pad.crouch", "LeftTrigger")]
                    && lb_start == vec![setting("pad.crouch", "LB+Start")]
                    && lt_alone == vec![setting("pad.crouch", "LeftTrigger2")]
                    && shown_lt_chord == "LT+A",
            )
        })
        .and_then(|()| {
            expect(
                &format!("Menu cancels: {cancelled:?} {cancel_closed}"),
                cancelled.is_empty() && cancel_closed,
            )
        })
        .and_then(|()| {
            expect(
                &format!("Default sets {reset:?} and asks first: {reset_asks}"),
                reset.is_empty() && reset_asks,
            )
        })
        .and_then(|()| {
            expect(
                &format!("the keyboard's entry lets a pad's press be: {ignored:?} {still_open}"),
                ignored.is_empty() && still_open,
            )
        })
        .map(|()| {
            "pad tab, modifier, LB/LT chords, named clash, swap, shared, cancel, default, devices apart".into()
        })
    })]
}

/// Backspace or Delete on an action's entry takes its binding away: Lock-On
/// is left with no key, so it is never pressed, and the page shows it
/// unbound.
pub(super) fn key_unbind() -> Vec<Check> {
    use crate::vm::KeyRow;
    let mut assets = Fake::new();
    keymap_layouts(&mut assets);
    let vm = ViewModel {
        keys: vec![KeyRow {
            action: "lock_on".into(),
            label: "Lock-On".into(),
            key: "MouseMiddle".into(),
            movement: false,
            shares: Vec::new(),
            ..Default::default()
        }],
        ..ViewModel::default()
    };
    let raw = |names: &[&str]| UiInput {
        raw: names.iter().map(|name| name.to_string()).collect(),
        ..keys(&[])
    };
    let mut page = opened("options_keymap", &mut assets, &vm);
    press(&mut page, &mut assets, &vm, "LST_EventList");
    let open = page.top().map(|id| id.0) == Some("key_entry");
    let backspace = page.step(&mut assets, &vm, &raw(&["Backspace"])).intents;
    let closed = page.top().map(|id| id.0) == Some("options_keymap");
    page.step(&mut assets, &vm, &keys(&[Key::Activate]));
    let delete = page.step(&mut assets, &vm, &raw(&["Delete"])).intents;
    let unbound = ViewModel {
        keys: vec![KeyRow {
            key: String::new(),
            ..vm.keys[0].clone()
        }],
        ..ViewModel::default()
    };
    let shown = page
        .state_of("LST_EventList", &unbound)
        .and_then(|state| state.list?.rows.pop()?.value)
        .map(|value| String::from_utf8_lossy(&value).into_owned());
    let wanted = vec![Intent::Setting("key.lock_on".into(), "none".into())];
    vec![check("key_unbind", {
        expect(
            &format!("Backspace on the entry: open {open}, {backspace:?}, closed {closed}"),
            open && backspace == wanted && closed,
        )
        .and_then(|()| {
            expect(
                &format!("Delete on the entry: {delete:?}"),
                delete == wanted,
            )
        })
        .and_then(|()| {
            expect(
                &format!("an unbound action shows as such: {shown:?}"),
                shown.as_deref() == Some(crate::strings::UNBOUND),
            )
        })
        .map(|()| "Backspace or Delete leaves Lock-On with no key".into())
    })]
}

/// Chords on the keyboard's entry. Shift held while Right mouse is pressed
/// binds Shift + Right mouse, whether the two come in one frame or two.
/// Left Ctrl pressed and let go alone binds Left Ctrl. The page names a
/// chord with its modifier first.
pub(super) fn key_chords() -> Vec<Check> {
    use crate::vm::KeyRow;
    let mut assets = Fake::new();
    keymap_layouts(&mut assets);
    let vm = ViewModel {
        keys: vec![KeyRow {
            action: "block".into(),
            label: "Block".into(),
            key: "Shift+KeyR".into(),
            movement: false,
            shares: Vec::new(),
            ..Default::default()
        }],
        ..ViewModel::default()
    };
    let raw = |names: &[&str]| UiInput {
        raw: names.iter().map(|name| name.to_string()).collect(),
        ..keys(&[])
    };
    let mut page = opened("options_keymap", &mut assets, &vm);
    let shown = page
        .state_of("LST_EventList", &vm)
        .and_then(|state| state.list?.rows.pop()?.value)
        .map(|value| String::from_utf8_lossy(&value).into_owned());
    press(&mut page, &mut assets, &vm, "LST_EventList");
    let mut entry = |steps: &[&[&str]]| {
        // Pressing the list opens the entry at first; after, Enter does.
        if page.top().map(|id| id.0) != Some("key_entry") {
            page.step(&mut assets, &vm, &keys(&[Key::Activate]));
        }
        let open = page.top().map(|id| id.0) == Some("key_entry");
        let intents: Vec<Intent> = steps
            .iter()
            .flat_map(|names| page.step(&mut assets, &vm, &raw(names)).intents)
            .collect();
        (open, intents)
    };
    let two_frames = entry(&[&["ShiftLeft"], &["MouseRight"]]);
    let one_frame = entry(&[&["ShiftRight", "MouseRight"]]);
    let alone = entry(&[&["ControlLeft"], &["Released:ControlLeft"]]);
    let setting = |value: &str| {
        (
            true,
            vec![Intent::Setting("key.block".into(), value.into())],
        )
    };
    vec![check("key_chords", {
        expect(
            &format!("a chord named on the page: {shown:?}"),
            shown.as_deref() == Some("Shift + R"),
        )
        .and_then(|()| {
            expect(
                &format!("Shift, then Right mouse: {two_frames:?}; in one frame: {one_frame:?}"),
                two_frames == setting("Shift+MouseRight")
                    && one_frame == setting("Shift+MouseRight"),
            )
        })
        .and_then(|()| {
            expect(
                &format!("Left Ctrl let go alone: {alone:?}"),
                alone == setting("ControlLeft"),
            )
        })
        .map(|()| "chord shown, taken in one frame or two, a modifier alone on release".into())
    })]
}

/// Block and the alternate attack on one mouse button, as the defaults
/// have them: the Game tab shows the button on both rows, and Block bound
/// back to it from another key takes it at once, with no clash named. When
/// Use is bound onto a button that Block, the alternate attack and Aim
/// share, the swap moves all three onto Use's old key, so no two actions
/// that may not share a button are left on one. The message names all
/// three. When Aim is bound onto Use's key, Use would move to the right
/// mouse button, where Block and the alternate attack stay, so Use is left
/// unbound instead. The message says so, and does not offer a swap.
pub(super) fn key_shared_button() -> Vec<Check> {
    use crate::vm::KeyRow;
    let mut assets = Fake::new();
    keymap_layouts(&mut assets);
    let row = |action: &str, label: &str, key: &str, shares: &str| KeyRow {
        action: action.into(),
        label: label.into(),
        key: key.into(),
        movement: false,
        shares: vec![shares.into()],
        ..Default::default()
    };
    let vm_with = |block: &str| ViewModel {
        keys: vec![
            row("block", "Block (Advanced rules)", block, "alt_attack"),
            row("alt_attack", "Alt attack", "MouseRight", "block"),
        ],
        ..ViewModel::default()
    };
    let (shared, rebound) = (vm_with("MouseRight"), vm_with("KeyR"));
    let page = opened("options_keymap", &mut assets, &shared);
    let rows: Vec<(String, String)> = page
        .state_of("LST_EventList", &shared)
        .and_then(|state| state.list)
        .map(|list| {
            list.rows
                .iter()
                .filter(|row| !row.section)
                .map(|row| {
                    let value = row.value.as_deref().unwrap_or(&[]);
                    (
                        String::from_utf8_lossy(&row.text).into_owned(),
                        String::from_utf8_lossy(value).into_owned(),
                    )
                })
                .collect()
        })
        .unwrap_or_else(Vec::new);
    let mut page = opened("options_keymap", &mut assets, &rebound);
    click_line(&mut page, &mut assets, &rebound, "Block (Advanced rules)");
    let back = UiInput {
        raw: vec!["MouseRight".into()],
        ..keys(&[Key::Activate])
    };
    let taken = page.step(&mut assets, &rebound, &back).intents;
    // Use on E, and Block, the alternate attack and Aim sharing the right
    // mouse button. A click on the row that says `first` opens its entry.
    // `raw` is then pressed twice: once to name the clash, and once to
    // swap. The clash's message and the swap's intents.
    let mut swap = |first: &str, raw: &str| {
        let shared = |action: &str, label: &str, others: [&str; 2]| KeyRow {
            shares: others.map(String::from).to_vec(),
            ..row(action, label, "MouseRight", "")
        };
        let vm = ViewModel {
            keys: vec![
                row("use", "Use", "KeyE", ""),
                shared("block", "Block (Advanced rules)", ["alt_attack", "aim"]),
                shared("alt_attack", "Alt attack", ["block", "aim"]),
                shared("aim", "Aim", ["block", "alt_attack"]),
            ],
            ..ViewModel::default()
        };
        let input = UiInput {
            raw: vec![raw.into()],
            ..keys(&[Key::Activate])
        };
        let mut page = opened("options_keymap", &mut assets, &vm);
        click_line(&mut page, &mut assets, &vm, first);
        page.step(&mut assets, &vm, &input);
        let named = page
            .state_of("LB_MESSAGE", &vm)
            .and_then(|state| state.list?.rows.pop())
            .map(|row| String::from_utf8_lossy(&row.text).into_owned())
            .unwrap_or_else(String::new);
        (named, page.step(&mut assets, &vm, &input).intents)
    };
    let settings = |pairs: &[(&str, &str)]| -> Vec<Intent> {
        pairs
            .iter()
            .map(|(key, value)| Intent::Setting((*key).into(), (*value).into()))
            .collect()
    };
    // Use bound onto the shared button: all three take Use's key.
    let moved = swap("Use", "MouseRight");
    let moved_wanted = (
        "Block (Advanced rules), Alt attack and Aim are already on Right mouse. Press Right mouse again to swap."
            .to_string(),
        settings(&[
            ("key.block", "KeyE"),
            ("key.alt_attack", "KeyE"),
            ("key.aim", "KeyE"),
            ("key.use", "MouseRight"),
        ]),
    );
    // Aim bound onto E: Block and the alternate attack stay on the right
    // mouse button and may not share it with Use, so Use is left unbound.
    let aimed = swap("Aim", "KeyE");
    let aimed_wanted = (
        "Use is already on E. Press E again to bind Aim to it. Use will be left without a key."
            .to_string(),
        settings(&[("key.use", "none"), ("key.aim", "KeyE")]),
    );
    let wanted_rows: Vec<(String, String)> = [
        ("Alt attack", "Right mouse"),
        ("Block (Advanced rules)", "Right mouse"),
    ]
    .map(|(label, key)| (label.to_string(), key.to_string()))
    .to_vec();
    let wanted = vec![Intent::Setting("key.block".into(), "MouseRight".into())];
    vec![check("key_shared_button", {
        expect(
            &format!("both rows on the right mouse button: {rows:?}"),
            rows == wanted_rows,
        )
        .and_then(|()| {
            expect(
                &format!("Block taken back onto it at once: {taken:?}"),
                taken == wanted,
            )
        })
        .and_then(|()| {
            expect(
                &format!("every action on the button moved off it: {moved:?}"),
                moved == moved_wanted,
            )
        })
        .and_then(|()| {
            expect(
                &format!("a moved action that may not share the old key is unbound: {aimed:?}"),
                aimed == aimed_wanted,
            )
        })
        .map(|()| {
            "shared row shown twice, rebinding onto it taken at once, a swap moves every action on it and unbinds one that would clash"
                .into()
        })
    })]
}

/// A pad on a screen (Mouse and Keyboard): its hints say what each button
/// does there, the bumpers step its own tabs (it has no menu bar), B goes
/// Back, and Menu leaves as Back does. Y is held to discard edits
/// (`pad_hunt5::kbm_save_discard`): with none a tap does nothing, where
/// it pressed Default.
pub(super) fn pad_menus() -> Vec<Check> {
    let mut assets = Fake::new();
    keymap_layouts(&mut assets);
    let vm = ViewModel {
        keys: vec![crate::vm::KeyRow {
            action: "jump".into(),
            label: "Jump".into(),
            key: "Space".into(),
            movement: true,
            ..crate::vm::KeyRow::default()
        }],
        pad_playing: true,
        ..ViewModel::default()
    };
    let mut page = opened("options_keymap", &mut assets, &vm);
    let hints: Vec<(Vec<&str>, String)> = page
        .hints(&mut assets, &vm)
        .into_iter()
        .map(|hint| {
            (
                hint.buttons,
                String::from_utf8_lossy(&hint.words).into_owned(),
            )
        })
        .collect();
    let defaulted = page.step(&mut assets, &vm, &keys(&[Key::Second])).intents;
    page.step(&mut assets, &vm, &keys(&[Key::NextTab]));
    // It opened on the first of its two tabs: on is the second.
    let tabbed = page
        .state_of(crate::screens::key_mapping::TAB_SETTINGS, &vm)
        .is_some_and(|state| state.selected);
    let accepted = page.step(&mut assets, &vm, &keys(&[Key::Accept]));
    let closed = !page.is_open();
    vec![check("pad_menus", {
        expect(
            &format!("its hints: {hints:?}"),
            hints
                .iter()
                .map(|(buttons, _)| buttons.clone())
                .collect::<Vec<_>>()
                == [
                    vec!["South"],
                    vec!["East"],
                    vec!["LeftTrigger", "RightTrigger"],
                ]
                && [0, 1, 2].map(|at| hints[at].1.as_str()) == ["Select", "Back", "Tabs"],
        )
        .and_then(|()| expect("the bumpers step its own tabs, around", tabbed))
        .and_then(|()| {
            expect(
                &format!("Y does nothing: {defaulted:?}"),
                defaulted.is_empty(),
            )
        })
        .and_then(|()| {
            expect(
                &format!("Menu leaves: {:?} closed {closed}", accepted.intents),
                closed,
            )
        })
        .map(|()| "hints, tabs, Y, Menu".into())
    })]
}

/// Every kind of input said as a player reads it.
pub(super) fn key_names() -> Vec<Check> {
    use crate::screens::key_mapping::key_name;
    let said = [
        ("KeyW", "W"),
        ("Digit1", "1"),
        ("ShiftLeft", "Left Shift"),
        ("ControlRight", "Right Ctrl"),
        ("BracketLeft", "["),
        ("Numpad5", "Num 5"),
        ("NumpadEnter", "Num Enter"),
        ("PageUp", "Page Up"),
        ("F12", "F12"),
        ("MouseLeft", "Left mouse"),
        ("MouseMiddle", "Middle mouse"),
        ("MouseBack", "Mouse 4"),
        ("MouseForward", "Mouse 5"),
        ("Mouse8", "Mouse 8"),
    ];
    let wrong: Vec<String> = said
        .iter()
        .filter(|(key, shown)| key_name(key) != *shown)
        .map(|(key, _)| format!("{key} as {}", key_name(key)))
        .collect();
    vec![check(
        "key_names",
        expect(&format!("misnamed: {wrong:?}"), wrong.is_empty())
            .map(|()| format!("{} keys and buttons named", said.len())),
    )]
}

pub(super) fn options() -> Vec<Check> {
    let mut assets = Fake::new();
    assets.layouts.insert(
        "optmouse",
        root(
            640,
            480,
            vec![
                slider("SLI_MOUSESEN", 4, 147),
                check_box("CB_REVBUTTONS", 6, 200),
                linked("BTN_BACK", 2, 400, -1, -1),
            ],
        ),
    );
    assets.layouts.insert(
        "optgameplay",
        root(
            640,
            480,
            vec![
                check_box("CB_INVERTCAM", 0, 100),
                check_box("CB_LEVELUP", 1, 140),
                check_box("CB_AUTOSAVE", 2, 180),
                check_box("CB_REVERSE", 5, 220),
                linked("BTN_DIFFICULTY", 6, 60, -1, -1),
                linked("BTN_DIFFLEFT", 3, 60, -1, -1),
                linked("BTN_DIFFRIGHT", 4, 60, -1, -1),
                linked("BTN_KEYMAP", 12, 300, -1, -1),
                linked("BTN_MOUSE", 13, 340, -1, -1),
                linked("BTN_BACK", 10, 400, -1, -1),
                super::vm_screens::label("LB_DESC", 440),
            ],
        ),
    );
    assets.layouts.insert(
        "optionsmain",
        root(
            640,
            480,
            vec![
                linked("BTN_AUTOPAUSE", 0, 100, -1, -1),
                linked("BTN_BACK", 1, 400, -1, -1),
            ],
        ),
    );
    assets.layouts.insert(
        "optgraphics",
        root(
            640,
            480,
            vec![
                linked("BTN_RESOLUTION", 0, 100, -1, -1),
                linked("BTN_ADVANCED", 1, 140, -1, -1),
                check_box("CB_SHADOWS", 2, 180),
                linked("BTN_BACK", 3, 400, -1, -1),
            ],
        ),
    );
    assets.layouts.insert("optfeedback", option_list_layout());
    keymap_layouts(&mut assets);
    let vm = ViewModel {
        settings: [
            ("mouse.sensitivity".to_string(), "0.5".to_string()),
            ("camera.invert".to_string(), "false".to_string()),
        ]
        .into_iter()
        .collect(),
        keys: vec![crate::vm::KeyRow {
            action: "forward".into(),
            label: "Forward".into(),
            key: "KeyW".into(),
            movement: true,
            ..crate::vm::KeyRow::default()
        }],
        ..ViewModel::default()
    };
    let mut mouse = opened("options_mouse", &mut assets, &vm);
    let slid = mouse.step(&mut assets, &vm, &keys(&[Key::Right])).intents;
    let thumb_drawn = mouse
        .step(&mut assets, &vm, &keys(&[]))
        .layers
        .first()
        .is_some_and(|layer| {
            layer
                .quads
                .iter()
                .any(|quad| quad.texture != crate::draw::TextureId::WHITE)
        });
    let gameplay = opened("options_gameplay", &mut assets, &vm);
    let combat_enabled = gameplay
        .state_of("CB_LEVELUP", &vm)
        .is_some_and(|state| !state.disabled);
    // The mouse's Invert look is on the Mouse Settings page.
    let mut mouse_page = opened("options_mouse", &mut assets, &vm);
    let inverted = press(&mut mouse_page, &mut assets, &vm, "CB_REVBUTTONS");
    // The gameplay page opens the controller's page from its difficulty
    // button, the sabers' from its reverse box, and the combat mode page
    // from its level-up box.
    let opens = ["BTN_DIFFICULTY", "CB_REVERSE", "CB_LEVELUP"].map(|tag| {
        let mut page = opened("options_gameplay", &mut assets, &vm);
        press(&mut page, &mut assets, &vm, tag);
        page.top().map(|screen| screen.0)
    });
    let mut keymap = opened("options_keymap", &mut assets, &vm);
    keymap.step(&mut assets, &vm, &keys(&[Key::Activate]));
    let entry_open = keymap.top().map(|screen| screen.0) == Some("key_entry");
    let rebound = keymap
        .step(
            &mut assets,
            &vm,
            &UiInput {
                raw: vec!["KeyZ".into()],
                keys: vec![Key::Activate],
                ..keys(&[])
            },
        )
        .intents;
    let entry_closed = keymap.top().map(|screen| screen.0) == Some("options_keymap");
    let mut main = opened("options", &mut assets, &vm);
    let debug_label = main
        .state_of("BTN_AUTOPAUSE", &vm)
        .and_then(|state| state.text);
    let debug = press(&mut main, &mut assets, &vm, "BTN_AUTOPAUSE");
    vec![check("options_pages", {
        expect(
            &format!("right from 0.5: {slid:?}"),
            slid == vec![Intent::Setting("mouse.sensitivity".into(), "0.55".into())],
        )
        .and_then(|()| expect("the slider's thumb drawn", thumb_drawn))
        .and_then(|()| expect("the combat mode box is enabled", combat_enabled))
        .and_then(|()| {
            expect(
                &format!("the camera inverted: {inverted:?}"),
                inverted == vec![Intent::Setting("camera.invert".into(), "true".into())],
            )
        })
        .and_then(|()| {
            expect(
                &format!("the controller's, sabers' and combat mode pages open: {opens:?}"),
                opens == [Some("pad_presets"), Some("options_sabers"), Some("options_combat")],
            )
        })
        .and_then(|()| expect("a row opens the key entry", entry_open))
        .and_then(|()| {
            expect(
                &format!(
                    "the next key is the action's, the entry closes: {rebound:?} {entry_closed}"
                ),
                rebound == vec![Intent::Setting("key.forward".into(), "KeyZ".into())]
                    && entry_closed,
            )
        })
        .and_then(|()| {
            expect(
                &format!("the main page's Debug closes the menus, starts the sandbox: {debug_label:?} {debug:?}"),
                debug_label == Some(crate::strings::bytes(crate::strings::DEBUG))
                    && debug == vec![Intent::Session(SessionIntent::Sandbox)]
                    && main.top().is_none(),
            )
        })
        .map(|()| "sliders, check boxes, the console, stepped choices, keys, Debug".into())
    })]
}

/// The sound sliders step by a twentieth. The graphics menu
/// (`kjk_game::screens::graphics`) has its three tabs, which the bumpers change too,
/// with the rows of each. The anti-aliasing is two rows: each value of
/// `display.msaa` is one method and one upscaling tier, and back again. A
/// step of the method passes the methods this machine does not offer and
/// keeps the tier between TAA, FSR and DLSS. DLSS has no Native tier, so
/// TAA or FSR at Native comes back at Native after DLSS left at Quality.
/// After FSR failed, the row's value says so, and the description says
/// what draws instead. A locked row
/// says "(locked)" after its name, changes nothing, and its description
/// first says why. The
/// window's mode and size change only when Apply is pressed. Apply shows
/// on every tab, greyed while no change waits. A change waits through a
/// change of tab. A slider steps its setting and lights its
/// squares from its normal value. Defaults resets the open tab. The
/// ray-traced rows show only on a card that traces rays. From the main
/// menu the menu is the page, and its view button is greyed. During play on
/// a wide window it is the datapad, docked to the left with the world
/// beside it. On a 4:3 window it is the page during play too. The flow
/// between them is `graphics_flow`'s.
pub(super) fn display_options() -> Vec<Check> {
    use crate::vm::DisplayChoice;
    let mut assets = Fake::new();
    assets.layouts.insert(
        "optsound",
        root(
            640,
            480,
            vec![
                slider("SLI_MUSIC", 0, 100),
                slider("SLI_VO", 1, 140),
                linked("BTN_BACK", 2, 400, -1, -1),
            ],
        ),
    );
    let loud = settings_vm(&[("sound.music", "1.00")]);
    let mut sound = opened("options_sound", &mut assets, &loud);
    let quieter = sound.step(&mut assets, &loud, &keys(&[Key::Left])).intents;
    let graphics_assets = || {
        let mut assets = Fake::new();
        assets
            .layouts
            .insert("kjk:graphics_page", graphics_layout());
        assets
            .layouts
            .insert("kjk:graphics_datapad", graphics_layout());
        assets
    };
    let setting = |key: &str, value: &str| (key.to_string(), value.to_string());
    let choice = |mode: &str, size: &str, current: bool| DisplayChoice {
        mode: mode.into(),
        size: size.into(),
        label: format!("{mode} {size}"),
        current,
    };
    let offered =
        |values: &[&str]| -> Vec<String> { values.iter().map(|value| value.to_string()).collect() };
    let taa_only = offered(&[
        "1",
        "2",
        "4",
        "taa",
        "taa_quality",
        "taa_balanced",
        "taa_performance",
        "taa_ultra_performance",
    ]);
    let vm_with = |pairs: &[(&str, &str)]| ViewModel {
        settings: pairs
            .iter()
            .map(|(key, value)| setting(key, value))
            .collect(),
        displays: vec![
            choice("window", "1280x720", true),
            choice("window", "1920x1080", false),
            choice("borderless", "", false),
        ],
        antialias: taa_only.clone(),
        ..ViewModel::default()
    };
    let words = |stack: &Stack, vm: &ViewModel, tag: &str| {
        stack.text_of(tag, vm).map_or_else(String::new, |text| {
            String::from_utf8_lossy(&text).into_owned()
        })
    };
    // The menu on `vm`, its tab `tab` open, the focus on row `row`. A
    // pressed tab keeps the focus, and Down takes it to the first row.
    let at_row = |vm: &ViewModel, tab: usize, row: usize| {
        let mut assets = graphics_assets();
        let mut menu = opened("options_graphics", &mut assets, vm);
        if tab > 0 {
            press(&mut menu, &mut assets, vm, &format!("BTN_TAB{tab}"));
            menu.step(&mut assets, vm, &keys(&[Key::Down]));
        }
        for _ in 0..row {
            menu.step(&mut assets, vm, &keys(&[Key::Down]));
        }
        (menu, assets)
    };
    let stepped = |vm: &ViewModel, tab: usize, row: usize, key: Key| {
        let (mut menu, mut assets) = at_row(vm, tab, row);
        settings_of(&menu.step(&mut assets, vm, &keys(&[key])).intents)
    };

    let plain = vm_with(&[]);
    let (menu, _) = at_row(&plain, 0, 0);
    let display_rows: Vec<String> = (0..6)
        .map(|row| words(&menu, &plain, &format!("LBL_NAME{row}")))
        .collect();
    let tabs: Vec<String> = (0..3)
        .map(|tab| words(&menu, &plain, &format!("BTN_TAB{tab}")))
        .collect();
    let (mut bumped, mut bumped_assets) = at_row(&plain, 0, 0);
    bumped.step(&mut bumped_assets, &plain, &keys(&[Key::NextTab]));
    let bumped_to = words(&bumped, &plain, "LBL_NAME0");

    let antialias = crate::antialias::round_trip_faults();
    let four = vm_with(&[("display.msaa", "4")]);
    let balanced_first = || vm_with(&[("display.msaa", "taa_balanced")]);
    let method_steps = [
        stepped(&four, 1, 2, Key::Right),
        stepped(&four, 1, 2, Key::Left),
    ];
    let (mut round, mut round_assets) = at_row(&balanced_first(), 1, 2);
    let round_trip = [
        settings_of(
            &round
                .step(&mut round_assets, &balanced_first(), &keys(&[Key::Left]))
                .intents,
        ),
        settings_of(
            &round
                .step(&mut round_assets, &four, &keys(&[Key::Right]))
                .intents,
        ),
    ];
    let (tier_menu, _) = at_row(&four, 1, 3);
    let tier_name = words(&tier_menu, &four, "LBL_SUB3");
    let tier_why = words(&tier_menu, &four, "LB_DESC");
    let tier_locked = stepped(&four, 1, 3, Key::Right);
    let balanced = vm_with(&[("display.msaa", "taa_balanced")]);
    let past_unoffered = stepped(&balanced, 1, 2, Key::Right);
    let tier_on = stepped(&balanced, 1, 3, Key::Right);
    let with_dlss = ViewModel {
        antialias: offered(&["1", "taa", "taa_balanced", "dlss_quality", "dlss_balanced"]),
        ..balanced.clone()
    };
    let to_dlss = stepped(&with_dlss, 1, 2, Key::Right);
    let all_tiers = |msaa: &str| ViewModel {
        antialias: offered(&[
            "1",
            "taa",
            "taa_quality",
            "taa_balanced",
            "fsr_native",
            "fsr_quality",
            "fsr_balanced",
            "dlaa",
            "dlss_quality",
            "dlss_balanced",
        ]),
        ..vm_with(&[("display.msaa", msaa)])
    };
    let (mut native, mut native_assets) = at_row(&all_tiers("taa"), 1, 2);
    let mut through_dlss = Vec::new();
    for (now, pressed) in [
        ("taa", vec![Key::Right]),
        ("fsr_native", vec![Key::Right]),
        ("dlaa", vec![Key::Right]),
        ("dlss_quality", vec![Key::Left]),
        ("dlaa", vec![Key::Left]),
        ("fsr_native", vec![Key::Left]),
        ("taa", vec![Key::Down, Key::Right, Key::Up]),
        ("taa_quality", vec![Key::Right]),
        ("fsr_quality", vec![Key::Right]),
        ("dlaa", vec![Key::Right]),
        ("dlss_quality", vec![Key::Down, Key::Right, Key::Up]),
        ("dlss_balanced", vec![Key::Left]),
        ("dlaa", vec![Key::Left]),
        ("fsr_balanced", vec![Key::Left]),
    ] {
        let vm = all_tiers(now);
        let intents: Vec<Intent> = (pressed.iter())
            .flat_map(|key| native.step(&mut native_assets, &vm, &keys(&[*key])).intents)
            .collect();
        through_dlss.push(settings_of(&intents));
    }
    let fsr_words = |failed: bool| {
        let vm = ViewModel {
            fsr_failed: failed,
            ..all_tiers("fsr_quality")
        };
        let (menu, _) = at_row(&vm, 1, 2);
        (
            words(&menu, &vm, "LBL_VAL2"),
            words(&menu, &vm, "LBL_VAL3"),
            words(&menu, &vm, "LB_DESC"),
        )
    };
    let (fsr_working, fsr_failed) = (fsr_words(false), fsr_words(true));

    let classic = vm_with(&[("display.lighting", "classic")]);
    let (locked, _) = at_row(&classic, 2, 0);
    let locked_name = words(&locked, &classic, "LBL_NAME0");
    let locked_why = words(&locked, &classic, "LB_DESC");
    let locked_step = stepped(&classic, 2, 0, Key::Right);

    let (mut display, mut display_assets) = at_row(&plain, 0, 0);
    let staged = settings_of(
        &display
            .step(&mut display_assets, &plain, &keys(&[Key::Right]))
            .intents,
    );
    let staged_shown = words(&display, &plain, "LBL_VAL0");
    let apply_ready = display
        .state_of("BTN_APPLY", &plain)
        .is_some_and(|state| !state.disabled && !state.hidden);
    let applied = press(&mut display, &mut display_assets, &plain, "BTN_APPLY");
    let (quality, _) = at_row(&plain, 1, 0);
    let apply_greyed = quality
        .state_of("BTN_APPLY", &plain)
        .is_some_and(|state| state.disabled && !state.hidden);
    let (mut waiting, mut waiting_assets) = at_row(&plain, 0, 0);
    waiting.step(&mut waiting_assets, &plain, &keys(&[Key::Right]));
    press(&mut waiting, &mut waiting_assets, &plain, "BTN_TAB1");
    let apply_lit = waiting
        .state_of("BTN_APPLY", &plain)
        .is_some_and(|state| !state.disabled && !state.hidden);
    let applied_later = press(&mut waiting, &mut waiting_assets, &plain, "BTN_APPLY");

    let gamma = stepped(&plain, 0, 4, Key::Right);
    let (gamma_menu, _) = at_row(&plain, 0, 4);
    let squares = gamma_menu
        .state_of("SLI_ROW4", &plain)
        .map(|state| (state.value, state.value_named("centre")));

    let (mut reset_menu, mut reset_assets) = at_row(&plain, 1, 0);
    let reset = press(&mut reset_menu, &mut reset_assets, &plain, "BTN_DEFAULT");

    let count = |vm: &ViewModel| {
        let (menu, _) = at_row(vm, 2, 0);
        menu.state_of("LB_ROWBOX", vm)
            .and_then(|state| state.value_named("count"))
    };
    let rays = ViewModel {
        ultra_shadows: true,
        ..plain.clone()
    };
    let rows_counted = (count(&plain), count(&rays));

    let from_menu = (
        menu.layouts().last().map(str::to_string),
        menu.state_of("BTN_VIEW", &plain)
            .map(|state| (state.disabled, state.text)),
    );
    let playing = ViewModel {
        hud: Some(Default::default()),
        ..plain.clone()
    };
    let window = |width: f32, height: f32| UiInput {
        window: (width, height),
        ..keys(&[])
    };
    let mut in_play = Stack::new(crate::screens::open);
    let mut play_assets = graphics_assets();
    in_play.open("options_in_game", &playing);
    in_play.open("options_graphics", &playing);
    in_play.step(&mut play_assets, &playing, &window(1920.0, 1080.0));
    let wide = in_play.step(&mut play_assets, &playing, &window(1920.0, 1080.0));
    let docked = (
        in_play.layouts().last().map(str::to_string),
        in_play.docked_width((1920.0, 1080.0)),
        in_play.covers_world(),
        // The black quads of a veil or of bars beside the frame, which the
        // datapad leaves out so the world shows.
        wide.layers.first().map(|layer| {
            (layer.quads.iter())
                .filter(|quad| quad.color[..3] == [0.0, 0.0, 0.0] && quad.color[3] > 0.0)
                .count()
        }),
    );
    in_play.step(&mut play_assets, &playing, &window(1440.0, 1080.0));
    let narrow = (
        in_play.layouts().last().map(str::to_string),
        in_play
            .state_of("BTN_VIEW", &playing)
            .map(|state| state.disabled),
    );

    vec![check("display_options", {
        expect(
                &format!("the music down from full: {quieter:?}"),
                quieter == vec![Intent::Setting("sound.music".into(), "0.95".into())],
            )
            .and_then(|()| {
                expect(
                    &format!("the three tabs: {tabs:?}"),
                    tabs == ["Display", "Quality", "Lighting and Effects"],
                )
            })
            .and_then(|()| {
                expect(
                    &format!("the Display tab's rows: {display_rows:?}"),
                    display_rows
                        == [
                            "Window Mode",
                            "Resolution",
                            "V-Sync",
                            crate::strings::FRAME_LIMIT,
                            "Gamma",
                            crate::strings::OVERLAY_KEY,
                        ],
                )
            })
            .and_then(|()| {
                expect(
                    &format!("a bumper opens the Quality tab: {bumped_to:?}"),
                    bumped_to == "Graphics Preset",
                )
            })
            .and_then(|()| {
                expect(
                    &format!("each anti-aliasing value is a method and a tier and back: {antialias:?}"),
                    antialias.is_empty()
                        && (crate::antialias::VALUES.iter())
                            .filter(|value| value.starts_with("fsr_"))
                            .count()
                            == 5,
                )
            })
            .and_then(|()| {
                expect(
                    &format!("4x steps on to TAA and back to 2x: {method_steps:?}"),
                    method_steps
                        == [
                            vec![setting("display.msaa", "taa")],
                            vec![setting("display.msaa", "2")],
                        ],
                )
            })
            .and_then(|()| {
                expect(
                    &format!("TAA at Balanced, down to 4x and back up, is TAA at Balanced again: {round_trip:?}"),
                    round_trip
                        == [
                            vec![setting("display.msaa", "4")],
                            vec![setting("display.msaa", "taa_balanced")],
                        ],
                )
            })
            .and_then(|()| {
                expect(
                    &format!(
                        "under 4x the tier is locked and says why: {tier_name:?} {tier_locked:?} {tier_why:?}"
                    ),
                    tier_name == "Upscaling Quality (locked)"
                        && tier_locked.is_empty()
                        && tier_why.starts_with(crate::strings::NEEDS_UPSCALER),
                )
            })
            .and_then(|()| {
                expect(
                    &format!(
                        "TAA steps past unoffered methods, and its tier steps on: {past_unoffered:?} {tier_on:?}"
                    ),
                    past_unoffered.is_empty()
                        && tier_on == vec![setting("display.msaa", "taa_performance")],
                )
            })
            .and_then(|()| {
                expect(
                    &format!(
                        "TAA at Native goes to FSR at Native, which comes back at Native through DLSS, and a tier is kept between TAA, FSR and DLSS: {through_dlss:?}"
                    ),
                    through_dlss
                        == [
                            vec![setting("display.msaa", "fsr_native")],
                            vec![setting("display.msaa", "dlaa")],
                            vec![setting("display.msaa", "dlss_quality")],
                            vec![setting("display.msaa", "dlaa")],
                            vec![setting("display.msaa", "fsr_native")],
                            vec![setting("display.msaa", "taa")],
                            vec![setting("display.msaa", "taa_quality")],
                            vec![setting("display.msaa", "fsr_quality")],
                            vec![setting("display.msaa", "dlaa")],
                            vec![setting("display.msaa", "dlss_quality")],
                            vec![setting("display.msaa", "dlss_balanced")],
                            vec![setting("display.msaa", "dlaa")],
                            vec![setting("display.msaa", "fsr_balanced")],
                            vec![setting("display.msaa", "taa_balanced")],
                        ],
                )
            })
            .and_then(|()| {
                expect(
                    &format!("FSR at Quality, working and failed: {fsr_working:?} {fsr_failed:?}"),
                    fsr_working.0 == "FSR"
                        && fsr_working.1 == "Quality"
                        && !fsr_working.2.contains("failed")
                        && fsr_failed.0 == "FSR (failed)"
                        && fsr_failed.1 == "Quality"
                        && fsr_failed.2.starts_with(
                            "FSR Quality failed, so the game draws with TAA Quality instead.",
                        ),
                )
            })
            .and_then(|()| {
                expect(
                    &format!("TAA Balanced goes to DLSS Balanced: {to_dlss:?}"),
                    to_dlss == vec![setting("display.msaa", "dlss_balanced")],
                )
            })
            .and_then(|()| {
                expect(
                    &format!(
                        "Classic lighting locks the tonemapper: {locked_name:?} {locked_step:?} {locked_why:?}"
                    ),
                    locked_name == "Tonemapper (locked)"
                        && locked_step.is_empty()
                        && locked_why.starts_with(crate::strings::NEEDS_ENHANCED),
                )
            })
            .and_then(|()| {
                expect(
                    &format!(
                        "the window mode waits for Apply: {staged:?} {staged_shown:?} {apply_ready} {applied:?}"
                    ),
                    staged.is_empty()
                        && staged_shown == "Borderless"
                        && apply_ready
                        && applied
                            == vec![
                                Intent::Setting("display.size".into(), String::new()),
                                Intent::Setting("display.mode".into(), "borderless".into()),
                            ],
                )
            })
            .and_then(|()| {
                expect(
                    &format!(
                        "Apply shows greyed on another tab, and lit there while a change waits: {apply_greyed} {apply_lit} {applied_later:?}"
                    ),
                    apply_greyed && apply_lit && applied_later == applied,
                )
            })
            .and_then(|()| {
                expect(
                    &format!("Gamma's slider steps and lights from 100%: {gamma:?} {squares:?}"),
                    gamma == vec![setting("display.gamma", "0.55")]
                        && squares == Some((Some(0.5), Some(0.5))),
                )
            })
            .and_then(|()| {
                expect(
                    &format!("Defaults resets the open tab: {reset:?}"),
                    reset
                        == [Intent::Setting(
                            "reset".into(),
                            "options_graphics_quality".into(),
                        )],
                )
            })
            .and_then(|()| {
                expect(
                    &format!("the ray-traced rows show on a card that traces rays: {rows_counted:?}"),
                    rows_counted == (Some(13.0), Some(17.0)),
                )
            })
            .and_then(|()| {
                expect(
                    &format!("from the main menu it is the page, its view button greyed: {from_menu:?}"),
                    from_menu
                        == (
                            Some("kjk:graphics_page".into()),
                            Some((true, Some(crate::strings::bytes("View in Game")))),
                        ),
                )
            })
            .and_then(|()| {
                expect(
                    &format!(
                        "during play it is the datapad, docked, the world shown and nothing under it drawn: {docked:?}"
                    ),
                    docked.0.as_deref() == Some("kjk:graphics_datapad")
                        && docked.1.is_some()
                        && !docked.2
                        && docked.3 == Some(0),
                )
            })
            .and_then(|()| {
                expect(
                    &format!("on a 4:3 window it is the page, its view button greyed: {narrow:?}"),
                    narrow == (Some("kjk:graphics_page".into()), Some(true)),
                )
            })
            .map(|()| {
                "tabs, anti-aliasing's two rows, locks, Apply, sliders, defaults, ray-traced rows, the datapad and the page"
                    .into()
            })
    })]
}

/// The graphics menu's layout as the probes make it: its title, tabs, the
/// rows' box, sixteen rows of a frame, a name, an indented name, two
/// arrows, a value, a slider and a slider's value, the description and the
/// four buttons, in an 800 by 600 frame.
fn graphics_layout() -> Gui {
    let label = |tag: &str, rect: [i32; 4]| Control {
        kind: Kind::Label,
        ..button(tag, rect, b"")
    };
    let mut controls = vec![
        label("LBL_TITLE", [80, 20, 600, 30]),
        button("BTN_TAB0", [80, 60, 190, 24], b""),
        button("BTN_TAB1", [290, 60, 190, 24], b""),
        button("BTN_TAB2", [500, 60, 190, 24], b""),
        Control {
            kind: Kind::Panel,
            ..button("LB_ROWBOX", [80, 100, 600, 380], b"")
        },
    ];
    for row in 0..17 {
        let top = 104 + row * 22;
        controls.extend([
            button(&format!("BTN_ROW{row}"), [84, top, 590, 20], b""),
            label(&format!("LBL_NAME{row}"), [88, top, 300, 20]),
            label(&format!("LBL_SUB{row}"), [104, top, 284, 20]),
            label(&format!("LBL_DEC{row}"), [400, top + 2, 12, 16]),
            label(&format!("LBL_VAL{row}"), [414, top, 240, 20]),
            label(&format!("SLI_ROW{row}"), [420, top, 228, 20]),
            label(&format!("LBL_SVAL{row}"), [414, top, 240, 20]),
            label(&format!("LBL_INC{row}"), [656, top + 2, 12, 16]),
        ]);
    }
    controls.extend([
        Control {
            kind: Kind::ListBox,
            ..button("LB_DESC", [80, 490, 600, 60], b"")
        },
        button("BTN_BACK", [80, 560, 140, 30], b""),
        button("BTN_DEFAULT", [230, 560, 140, 30], b""),
        button("BTN_APPLY", [380, 560, 140, 30], b""),
        button("BTN_QUIT", [540, 560, 140, 30], b""),
        button("BTN_VIEW", [540, 20, 140, 30], b""),
    ]);
    root(800, 600, controls)
}

/// `graphics_layout` with the rows as narrow as on KOTOR's options page
/// (`data/ui/layouts/graphics_page.toml`): the rows' box at the left,
/// 312 wide, and the description's box beside it.
fn graphics_narrow_layout() -> Gui {
    let mut gui = graphics_layout();
    for control in &mut gui.controls {
        let rect = &mut control.extent;
        let tag = control.tag.trim_end_matches(|c: char| c.is_ascii_digit());
        let (left, width) = match tag {
            "LB_ROWBOX" => (80, 312),
            "BTN_ROW" => (86, 302),
            "LBL_NAME" => (88, 160),
            "LBL_SUB" => (103, 145),
            "LBL_DEC" => (252, 12),
            "LBL_VAL" | "LBL_SVAL" => (266, 104),
            "SLI_ROW" => (269, 98),
            "LBL_INC" => (370, 12),
            "LB_DESC" => {
                *rect = Rect {
                    left: 400,
                    top: 100,
                    width: 320,
                    height: 380,
                };
                continue;
            }
            _ => continue,
        };
        rect.left = left;
        rect.width = width;
    }
    gui
}

/// The flow of the graphics menu during play, as decided on 6 December
/// 2026 (`kjk_game::screens::graphics`), on a 1920 by 1080 window:
/// - Graphics on the options page opens the datapad with its move: the
///   options page fades out over it, it slides in and its screen powers on.
/// - Fullscreen shows the page at once, and Graphics then opens the page
///   at once for the rest of the visit. Back on the page returns at once.
/// - View in Game brings the datapad back with its move, the page fading
///   out over it, and Graphics then opens the datapad again.
/// - Back to Menu plays the move back to the options page, which fades in.
/// - Quit plays the move to play: the camera moves back and the HUD fades
///   in, and every screen closes at the end.
/// - Close on the options page, and Quit, forget the choice of the page.
/// - A key pressed during a move is handled once it ends, one a frame.
/// - The pad's Menu quits from the datapad, and its X shows the page.
/// - The pad's hint for B says Back to Menu on the datapad and Back on the
///   page, as the button does.
/// - From the main menu, and on a 4:3 window, the page opens with no move.
/// - The setting the choice used to be saved in changes nothing.
pub(super) fn graphics_flow() -> Vec<Check> {
    use crate::motion::Move;
    use crate::screen::Frame;
    let mut assets = Fake::new();
    assets
        .layouts
        .insert("kjk:graphics_page", graphics_layout());
    assets
        .layouts
        .insert("kjk:graphics_datapad", graphics_layout());
    let mut options = options_in_game();
    options.controls.push(linked("BTN_GRAPHICS", 7, 280, 3, 10));
    assets.layouts.insert("optionsingame", options);
    let playing = ViewModel {
        hud: Some(Default::default()),
        ..ViewModel::default()
    };
    let wide = |pressed: &[Key]| UiInput {
        window: (1920.0, 1080.0),
        ..keys(pressed)
    };
    let top_layout_and_move = |stack: &Stack| {
        (
            stack.top().map(|screen| screen.0),
            stack.layouts().last().map(str::to_string),
            stack.motion().map(|motion| motion.kind),
        )
    };
    const PAGE: &str = "kjk:graphics_page";
    const DATAPAD: &str = "kjk:graphics_datapad";
    let at_rest = |top: &'static str, layout: &str| (Some(top), Some(layout.to_string()), None);
    let moving = |layout: &str, kind: Move| {
        (
            Some("options_graphics"),
            Some(layout.to_string()),
            Some(kind),
        )
    };
    let options_page = (
        Some("options_in_game"),
        Some("optionsingame".to_string()),
        None,
    );
    let arrive = Move::Arrive { from_page: false };
    let from_page = Move::Arrive { from_page: true };
    let mut stack = Stack::new(crate::screens::open);
    let mut step = |stack: &mut Stack, pressed: &[Key]| -> Frame {
        stack.step(&mut assets, &playing, &wide(pressed))
    };
    let last_of_quiet_seconds =
        |stack: &mut Stack, step: &mut dyn FnMut(&mut Stack, &[Key]) -> Frame, seconds: f32| {
            let mut last = step(stack, &[]);
            for _ in 1..(seconds / 0.016).ceil() as usize {
                last = step(stack, &[]);
            }
            last
        };
    let press =
        |stack: &mut Stack, step: &mut dyn FnMut(&mut Stack, &[Key]) -> Frame, tag: &str| {
            stack.press(tag);
            step(stack, &[])
        };

    stack.open("options_in_game", &playing);
    step(&mut stack, &[]);
    let opened = press(&mut stack, &mut step, "BTN_GRAPHICS");
    let opening = (
        top_layout_and_move(&stack),
        opened.over.is_some(),
        stack.motion(),
    );
    last_of_quiet_seconds(&mut stack, &mut step, 0.2);
    let sliding = stack.motion();
    let arrived_frame = last_of_quiet_seconds(&mut stack, &mut step, 0.4);
    let arrived = (top_layout_and_move(&stack), arrived_frame.over.is_some());

    press(&mut stack, &mut step, "BTN_VIEW");
    let fullscreen = (
        top_layout_and_move(&stack),
        stack.visit().page("options_graphics"),
    );
    press(&mut stack, &mut step, "BTN_BACK");
    let back_at_once = top_layout_and_move(&stack);
    press(&mut stack, &mut step, "BTN_GRAPHICS");
    let page_again = top_layout_and_move(&stack);

    let viewing_frame = press(&mut stack, &mut step, "BTN_VIEW");
    let viewing = (
        top_layout_and_move(&stack),
        viewing_frame.over.is_some(),
        stack.visit().page("options_graphics"),
    );
    let fading_frame = step(&mut stack, &[]);
    let fading = (top_layout_and_move(&stack), fading_frame.over.is_some());
    last_of_quiet_seconds(&mut stack, &mut step, 0.6);
    let viewed = top_layout_and_move(&stack);

    press(&mut stack, &mut step, "BTN_BACK");
    let leaving = top_layout_and_move(&stack);
    let fade_in = last_of_quiet_seconds(&mut stack, &mut step, 0.3);
    let fading_in = (
        fade_in.over.is_some(),
        stack.motion().map(|motion| motion.page),
    );
    last_of_quiet_seconds(&mut stack, &mut step, 0.2);
    let back_to_menu = top_layout_and_move(&stack);
    press(&mut stack, &mut step, "BTN_GRAPHICS");
    let datapad_again = top_layout_and_move(&stack);

    // Keys during the move wait for its end: Down, then Back.
    step(&mut stack, &[Key::Down]);
    step(&mut stack, &[Key::Back]);
    let waiting = top_layout_and_move(&stack);
    for _ in 0..60 {
        if stack.motion().is_none_or(|motion| motion.kind != arrive) {
            break;
        }
        step(&mut stack, &[]);
    }
    // They are handled one a frame.
    step(&mut stack, &[]);
    let after_keys = (
        top_layout_and_move(&stack),
        stack.focused().map(str::to_string),
    );
    last_of_quiet_seconds(&mut stack, &mut step, 0.5);

    press(&mut stack, &mut step, "BTN_GRAPHICS");
    last_of_quiet_seconds(&mut stack, &mut step, 0.6);
    let hints: Vec<(Vec<&str>, String)> = stack
        .hints(&mut Fake::new(), &playing)
        .into_iter()
        .map(|hint| {
            (
                hint.buttons,
                String::from_utf8_lossy(&hint.words).into_owned(),
            )
        })
        .collect();
    press(&mut stack, &mut step, "BTN_QUIT");
    let quitting = top_layout_and_move(&stack);
    last_of_quiet_seconds(&mut stack, &mut step, 0.3);
    let panning = stack.motion().map(|motion| (motion.beside, motion.live()));
    last_of_quiet_seconds(&mut stack, &mut step, 0.15);
    let hud = stack.motion().map(|motion| motion.hud);
    last_of_quiet_seconds(&mut stack, &mut step, 0.1);
    let quit = (stack.is_open(), stack.visit().clone());

    stack.open("options_in_game", &playing);
    step(&mut stack, &[]);
    press(&mut stack, &mut step, "BTN_GRAPHICS");
    last_of_quiet_seconds(&mut stack, &mut step, 0.6);
    press(&mut stack, &mut step, "BTN_VIEW");
    press(&mut stack, &mut step, "BTN_BACK");
    press(&mut stack, &mut step, "BTN_EXIT");
    let closed = (stack.is_open(), stack.visit().clone());
    stack.open("options_in_game", &playing);
    step(&mut stack, &[]);
    press(&mut stack, &mut step, "BTN_GRAPHICS");
    let new_visit = top_layout_and_move(&stack);

    let mut narrow = Stack::new(crate::screens::open);
    narrow.open("options_in_game", &playing);
    let four_three = UiInput {
        window: (1440.0, 1080.0),
        ..keys(&[])
    };
    narrow.step(&mut assets, &playing, &four_three);
    narrow.press("BTN_GRAPHICS");
    narrow.step(&mut assets, &playing, &four_three);
    let on_four_three = top_layout_and_move(&narrow);
    narrow.step(&mut assets, &playing, &wide(&[]));
    let widened = top_layout_and_move(&narrow);
    let widened_frame = narrow.step(&mut assets, &playing, &wide(&[]));
    let widened_fading = (top_layout_and_move(&narrow), widened_frame.over.is_some());
    let mut menu = Stack::new(crate::screens::open);
    let on_menu = ViewModel::default();
    menu.open("options_in_game", &on_menu);
    menu.open("options_graphics", &on_menu);
    menu.step(&mut assets, &on_menu, &wide(&[]));
    let menu_hints = menu.hints(&mut assets, &on_menu);
    let from_menu = (
        top_layout_and_move(&menu),
        menu_hints.iter().any(|hint| hint.buttons == ["West"]),
        menu_hints
            .iter()
            .any(|hint| hint.buttons == ["East"] && hint.words == b"Back"),
    );
    let motion_faults = crate::motion::faults();

    vec![check("graphics_flow", {
        expect(
            &format!("the move matches the flow page: {motion_faults:?}"),
            motion_faults.is_empty(),
        )
        .and_then(|()| {
            expect(
                &format!("Graphics opens the datapad with its move, the options page whole over it: {opening:?}"),
                opening.0 == moving(DATAPAD, arrive)
                    && opening.1
                    && opening.2.is_some_and(|motion| motion.page == 1.0 && motion.out == 1.0),
            )
        })
        .and_then(|()| {
            expect(
                &format!("at 200 ms the options page is gone and the datapad slides in: {sliding:?}"),
                sliding.is_some_and(|motion| motion.page == 0.0 && motion.out > 0.0 && motion.out < 0.3),
            )
        })
        .and_then(|()| {
            expect(
                &format!("after 540 ms the datapad stands still and nothing fades over it: {arrived:?}"),
                arrived == (at_rest("options_graphics", DATAPAD), false),
            )
        })
        .and_then(|()| {
            expect(
                &format!("Fullscreen shows the page at once and is remembered: {fullscreen:?}"),
                fullscreen == (at_rest("options_graphics", PAGE), true),
            )
        })
        .and_then(|()| {
            expect(
                &format!("Back on the page returns to the options page at once: {back_at_once:?}"),
                back_at_once == options_page,
            )
        })
        .and_then(|()| {
            expect(
                &format!("Graphics then opens the page at once: {page_again:?}"),
                page_again == at_rest("options_graphics", PAGE),
            )
        })
        .and_then(|()| {
            expect(
                &format!("View in Game keeps the page for one frame as its move starts, and forgets the page: {viewing:?}"),
                viewing == (moving(PAGE, from_page), false, false),
            )
        })
        .and_then(|()| {
            expect(
                &format!("the datapad then arrives with the page fading over it: {fading:?}"),
                fading == (moving(DATAPAD, from_page), true),
            )
        })
        .and_then(|()| {
            expect(
                &format!("and stands still once it has arrived: {viewed:?}"),
                viewed == at_rest("options_graphics", DATAPAD),
            )
        })
        .and_then(|()| {
            expect(
                &format!("Back to Menu plays the move back: {leaving:?}"),
                leaving == moving(DATAPAD, Move::ToMenu),
            )
        })
        .and_then(|()| {
            expect(
                &format!("with the options page fading in over the datapad after 250 ms: {fading_in:?}"),
                fading_in.0 && fading_in.1.is_some_and(|page| page > 0.0 && page < 1.0),
            )
        })
        .and_then(|()| {
            expect(
                &format!("and the options page alone after 410 ms: {back_to_menu:?}"),
                back_to_menu == options_page,
            )
        })
        .and_then(|()| {
            expect(
                &format!("Graphics then opens the datapad again: {datapad_again:?}"),
                datapad_again == moving(DATAPAD, arrive),
            )
        })
        .and_then(|()| {
            expect(
                &format!("keys pressed during the move wait: {waiting:?}"),
                waiting == moving(DATAPAD, arrive),
            )
        })
        .and_then(|()| {
            expect(
                &format!("and are handled at its end, Down moving the focus and Back starting the way back: {after_keys:?}"),
                after_keys == (moving(DATAPAD, Move::ToMenu), Some("BTN_ROW1".into())),
            )
        })
        .and_then(|()| {
            expect(
                &format!("on the datapad the pad's X shows the page, its Menu quits and its B is Back to Menu: {hints:?}"),
                hints.contains(&(vec!["West"], "Fullscreen".into()))
                    && hints.contains(&(vec!["Start"], "Quit".into()))
                    && hints.contains(&(vec!["East"], "Back to Menu".into())),
            )
        })
        .and_then(|()| {
            expect(
                &format!("Quit plays the move to play: {quitting:?}"),
                quitting == moving(DATAPAD, Move::ToPlay),
            )
        })
        .and_then(|()| {
            expect(
                &format!("the camera moves back while the datapad leaves: {panning:?}"),
                panning.is_some_and(|(beside, live)| beside > 0.0 && beside < 1.0 && live),
            )
        })
        .and_then(|()| {
            expect(
                &format!("the HUD fades in near the end: {hud:?}"),
                hud.is_some_and(|hud| hud > 0.0 && hud < 1.0),
            )
        })
        .and_then(|()| {
            expect(
                &format!("every screen closes at its end: {quit:?}"),
                quit == (false, crate::screen::Visit::default()),
            )
        })
        .and_then(|()| {
            expect(
                &format!("Close on the options page forgets the page: {closed:?}"),
                closed == (false, crate::screen::Visit::default()),
            )
        })
        .and_then(|()| {
            expect(
                &format!("so the next visit starts with the datapad: {new_visit:?}"),
                new_visit == moving(DATAPAD, arrive),
            )
        })
        .and_then(|()| {
            expect(
                &format!("on a 4:3 window Graphics opens the page with no move: {on_four_three:?}"),
                on_four_three == at_rest("options_graphics", PAGE),
            )
        })
        .and_then(|()| {
            expect(
                &format!("the window widened, the page stays for one frame as the datapad's move starts: {widened:?}"),
                widened == moving(PAGE, Move::Arrive { from_page: true }),
            )
        })
        .and_then(|()| {
            expect(
                &format!("the datapad then arrives with the page fading over it: {widened_fading:?}"),
                widened_fading == (moving(DATAPAD, Move::Arrive { from_page: true }), true),
            )
        })
        .and_then(|()| {
            expect(
                &format!("from the main menu it is the page with no move, X shows nothing and B is Back: {from_menu:?}"),
                from_menu == (at_rest("options_graphics", PAGE), false, true),
            )
        })
        .map(|()| {
            "the datapad's moves, Fullscreen, View in Game, Back to Menu, Back, Quit, Close, the visit's memory, keys during a move, the pad, 4:3 and the main menu"
                .into()
        })
    })]
}

/// The graphics menu opens on the tab it showed last, until the game
/// closes, on a 1920 by 1080 window:
/// - The Lighting and Effects tab chosen on the datapad shows again after
///   Back to Menu and Graphics.
/// - The pad's X keeps the tab and the focused row on the page, and again
///   on the datapad.
/// - Back on the page, then Graphics, shows the tab on the page.
/// - Quit, then the options page and Graphics, shows the tab on the
///   datapad.
/// - From the main menu the page shows the tab too. The Quality tab chosen
///   there shows on the datapad in play after every menu has closed.
pub(super) fn graphics_keeps_tab() -> Vec<Check> {
    let mut assets = Fake::new();
    assets
        .layouts
        .insert("kjk:graphics_page", graphics_layout());
    assets
        .layouts
        .insert("kjk:graphics_datapad", graphics_layout());
    let mut options = options_in_game();
    options.controls.push(linked("BTN_GRAPHICS", 7, 280, 3, 10));
    assets.layouts.insert("optionsingame", options);
    let playing = ViewModel {
        hud: Some(Default::default()),
        ..ViewModel::default()
    };
    let on_menu = ViewModel::default();
    let wide = |pressed: &[Key]| UiInput {
        window: (1920.0, 1080.0),
        ..keys(pressed)
    };
    let mut stack = Stack::new(crate::screens::open);
    let mut settle = |stack: &mut Stack, vm: &ViewModel, pressed: &[Key]| {
        stack.step(&mut assets, vm, &wide(pressed));
        for _ in 0..60 {
            stack.step(&mut assets, vm, &wide(&[]));
        }
    };
    let seen = |stack: &Stack, vm: &ViewModel| {
        (
            stack.layouts().last().map(str::to_string),
            (0..3).find(|tab| {
                stack
                    .state_of(&format!("BTN_TAB{tab}"), vm)
                    .is_some_and(|state| state.selected)
            }),
            stack.focused().map(str::to_string),
        )
    };
    const PAGE: &str = "kjk:graphics_page";
    const DATAPAD: &str = "kjk:graphics_datapad";
    let shows = |layout: &str, tab: usize| (Some(layout.to_string()), Some(tab));
    let layout_and_tab =
        |seen: &(Option<String>, Option<usize>, Option<String>)| (seen.0.clone(), seen.1);

    stack.open("options_in_game", &playing);
    settle(&mut stack, &playing, &[]);
    stack.press("BTN_GRAPHICS");
    settle(&mut stack, &playing, &[]);
    stack.press("BTN_TAB2");
    settle(&mut stack, &playing, &[]);
    stack.press("BTN_BACK");
    settle(&mut stack, &playing, &[]);
    stack.press("BTN_GRAPHICS");
    settle(&mut stack, &playing, &[]);
    let after_back_to_menu = seen(&stack, &playing);

    settle(&mut stack, &playing, &[Key::Down]);
    settle(&mut stack, &playing, &[Key::Primary]);
    let fullscreen = seen(&stack, &playing);
    settle(&mut stack, &playing, &[Key::Primary]);
    let viewed_in_game = seen(&stack, &playing);

    stack.press("BTN_VIEW");
    settle(&mut stack, &playing, &[]);
    stack.press("BTN_BACK");
    settle(&mut stack, &playing, &[]);
    stack.press("BTN_GRAPHICS");
    settle(&mut stack, &playing, &[]);
    let after_back = seen(&stack, &playing);

    stack.press("BTN_VIEW");
    settle(&mut stack, &playing, &[]);
    stack.press("BTN_QUIT");
    settle(&mut stack, &playing, &[]);
    let quit = stack.is_open();
    stack.open("options_in_game", &playing);
    settle(&mut stack, &playing, &[]);
    stack.press("BTN_GRAPHICS");
    settle(&mut stack, &playing, &[]);
    let after_quit = seen(&stack, &playing);
    stack.clear();

    stack.open("options_in_game", &on_menu);
    stack.open("options_graphics", &on_menu);
    settle(&mut stack, &on_menu, &[]);
    let from_menu = seen(&stack, &on_menu);
    stack.press("BTN_TAB1");
    settle(&mut stack, &on_menu, &[]);
    stack.clear();
    stack.open("options_in_game", &playing);
    settle(&mut stack, &playing, &[]);
    stack.press("BTN_GRAPHICS");
    settle(&mut stack, &playing, &[]);
    let in_play_after_menu = seen(&stack, &playing);

    vec![check("graphics_keeps_tab", {
        expect(
            &format!("Back to Menu, then Graphics, shows the tab on the datapad: {after_back_to_menu:?}"),
            layout_and_tab(&after_back_to_menu) == shows(DATAPAD, 2),
        )
        .and_then(|()| {
            expect(
                &format!("the pad's X shows the page with the tab and the focused row: {fullscreen:?}"),
                fullscreen == (Some(PAGE.into()), Some(2), Some("BTN_ROW1".into())),
            )
        })
        .and_then(|()| {
            expect(
                &format!("and again brings the datapad back with both: {viewed_in_game:?}"),
                viewed_in_game == (Some(DATAPAD.into()), Some(2), Some("BTN_ROW1".into())),
            )
        })
        .and_then(|()| {
            expect(
                &format!("Back on the page, then Graphics, shows the tab on the page: {after_back:?}"),
                layout_and_tab(&after_back) == shows(PAGE, 2),
            )
        })
        .and_then(|()| {
            expect(
                &format!("Quit closes every screen, and Graphics then shows the tab: {quit} {after_quit:?}"),
                !quit && layout_and_tab(&after_quit) == shows(DATAPAD, 2),
            )
        })
        .and_then(|()| {
            expect(
                &format!("from the main menu the page shows the tab: {from_menu:?}"),
                layout_and_tab(&from_menu) == shows(PAGE, 2),
            )
        })
        .and_then(|()| {
            expect(
                &format!("the tab chosen from the main menu shows in play: {in_play_after_menu:?}"),
                layout_and_tab(&in_play_after_menu) == shows(DATAPAD, 1),
            )
        })
        .map(|()| {
            "the tab after Back to Menu, the pad's X both ways, Back, Quit and the main menu".into()
        })
    })]
}

/// The windows the datapad's probes lay it out in: 16:10, 1080p and 4K.
const DATAPAD_WINDOWS: [(f32, f32); 3] = [(1280.0, 800.0), (1920.0, 1080.0), (3840.0, 2160.0)];

/// The graphics menu's layout file `name` (`kjk:graphics_datapad` or
/// `kjk:graphics_page`), each KOTOR part it copies a bare label.
fn graphics_file_layout(name: &str) -> Result<Gui, String> {
    use crate::layout_files::{Tokens, parse, standalone_gui, standalone_text};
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
    // KOTOR's list boxes stand in with a row and a scroll bar 12 wide.
    let part = |tag: &str| match tag {
        "LB_OPTIONS" | "LB_DESC" => Control {
            kind: Kind::ListBox,
            proto: Some(Box::new(Control {
                kind: Kind::Label,
                ..button("PROTOITEM", [0, 0, 10, 10], b"")
            })),
            scrollbar: Some(Box::new(Control {
                kind: Kind::ScrollBar,
                ..button("SCROLLBAR", [0, 0, 12, 10], b"")
            })),
            ..button(tag, [0, 0, 10, 10], b"")
        },
        _ => Control {
            kind: Kind::Label,
            ..button(tag, [0, 0, 10, 10], b"")
        },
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

/// A press beside a row's arrow, 7 pixels past its drawn edge on a 1280 by
/// 800 window, steps the row as the arrow does. On the first row of the
/// Quality tab, at Custom, the press left of the minus arrow steps back to
/// Ultra. The press right of the plus arrow does nothing, as Custom is the
/// last value, where a press on the row would wrap to Classic.
pub(super) fn graphics_arrow_reach() -> Vec<Check> {
    let datapad = match graphics_file_layout("kjk:graphics_datapad") {
        Ok(datapad) => datapad,
        Err(why) => return vec![check("graphics_arrow_reach", Err(why))],
    };
    let window = (1280.0, 800.0);
    let vm = ViewModel {
        hud: Some(Default::default()),
        ..settings_vm(&[("display.preset", "custom")])
    };
    let pressed = |plus: bool| {
        let mut assets = Fake::new();
        assets
            .layouts
            .insert("kjk:graphics_datapad", datapad.clone());
        let input = UiInput {
            window,
            ..keys(&[])
        };
        let mut stack = Stack::new(crate::screens::open);
        stack.mark_controls();
        stack.open("options_graphics", &vm);
        stack.press("BTN_TAB1");
        stack.step(&mut assets, &vm, &input);
        let frame = stack.step(&mut assets, &vm, &input);
        let at = frame.layers.iter().find_map(|layer| {
            let scale = window.1 / layer.size.1.max(1.0);
            let tag = if plus { "LBL_INC0" } else { "LBL_DEC0" };
            let [left, top, width, height] = layer.marks.iter().find(|mark| mark.tag == tag)?.rect;
            let x = if plus {
                (left + width) * scale + 7.0
            } else {
                left * scale - 7.0
            };
            Some([x, (top + height / 2.0) * scale])
        })?;
        let click = UiInput {
            window,
            pointer: Some(at),
            moved: true,
            click: true,
            ..keys(&[])
        };
        Some(settings_of(&stack.step(&mut assets, &vm, &click).intents))
    };
    let (minus, plus) = (pressed(false), pressed(true));
    vec![check(
        "graphics_arrow_reach",
        expect(
            &format!("beside the minus arrow steps back: {minus:?}"),
            minus == Some(vec![("display.preset".into(), "ultra".into())]),
        )
        .and_then(|()| {
            expect(
                &format!("beside the plus arrow stops at the last value: {plus:?}"),
                plus == Some(Vec::new()),
            )
        })
        .map(|()| "presses 7 pixels beside both arrows at 1280 by 800".into()),
    )]
}

/// The datapad keeps one grid inside its screen's glass, within 1 pixel of
/// the window, at 1280 by 800, 1920 by 1080 and 3840 by 2160, at text 1 and
/// 1.5, on the three tabs:
/// - The header, the row of tabs, the rows' box, the description's box and
///   the row of buttons have the same left edge and the same right edge.
/// - They are as far from the glass on the left as on the right, and as far
///   at the top as at the bottom.
/// - The gaps between neighbouring blocks are equal.
/// - The title, the first row's name and the description's words start at
///   the same place across.
/// - The gaps between the tabs are equal, and the four buttons are equally
///   wide.
pub(super) fn graphics_datapad_grid() -> Vec<Check> {
    use crate::components::datapad::{BODY, OPENING};
    let letters = asset_odyssey::font::Font {
        texture: "grid".into(),
        glyphs: vec![
            asset_odyssey::font::Glyph {
                uv: [0.0, 0.0, 1.0, 1.0],
                width: 8.0,
                height: 16.0,
            };
            256
        ],
        height: 16.0,
        spacing_r: 1.0,
        spacing_b: 2.0,
    };
    let datapad = match graphics_file_layout("kjk:graphics_datapad") {
        Ok(datapad) => datapad,
        Err(why) => return vec![check("graphics_datapad_grid", Err(why))],
    };
    let mut off = Vec::new();
    let mut measured = 0;
    for text in [1.0, 1.5] {
        for window in DATAPAD_WINDOWS {
            let mut assets = Fake::new();
            assets.font = std::sync::Arc::new(letters.scaled(text));
            assets
                .layouts
                .insert("kjk:graphics_datapad", datapad.clone());
            let vm = ViewModel {
                hud: Some(Default::default()),
                ..ViewModel::default()
            };
            let input = UiInput {
                window,
                ..keys(&[])
            };
            let mut stack = Stack::new(crate::screens::open);
            stack.mark_controls();
            stack.open("options_graphics", &vm);
            for tab in 0..3 {
                stack.press(&format!("BTN_TAB{tab}"));
                stack.step(&mut assets, &vm, &input);
                let frame = stack.step(&mut assets, &vm, &input);
                let Some(layer) = (frame.layers.iter())
                    .find(|layer| layer.marks.iter().any(|mark| mark.tag == "DATAPAD_BACK"))
                else {
                    off.push(format!("no datapad at text {text} in {window:?}"));
                    continue;
                };
                measured += 1;
                let scale = window.1 / layer.size.1.max(1.0);
                let rect = |tag: &str| {
                    (layer.marks.iter())
                        .find(|mark| mark.tag == tag)
                        .map(|mark| mark.rect.map(|at| at * scale))
                };
                let words_left = |tag: &str| {
                    (layer.marks.iter())
                        .find(|mark| mark.tag == tag && !mark.words.is_empty())
                        .map(|mark| mark.words[0].rect[0] * scale)
                };
                let case = format!("text {text} in {window:?} on tab {tab}");
                let (Some(back), Some(header), Some(tab0), Some(tab1), Some(tab2)) = (
                    rect("DATAPAD_BACK"),
                    rect("LBL_HEADER").or(rect("LBL_TITLE")),
                    rect("BTN_TAB0"),
                    rect("BTN_TAB1"),
                    rect("BTN_TAB2"),
                ) else {
                    off.push(format!("a block is missing at {case}"));
                    continue;
                };
                let (Some(rows), Some(desc), Some(buttons)) = (
                    rect("LB_ROWBOX"),
                    rect("LB_DESC"),
                    ["BTN_BACK", "BTN_DEFAULT", "BTN_APPLY", "BTN_QUIT"]
                        .iter()
                        .map(|tag| rect(tag))
                        .collect::<Option<Vec<_>>>(),
                ) else {
                    off.push(format!("a block is missing at {case}"));
                    continue;
                };
                let unit = back[3] / BODY[1];
                let glass = [
                    back[0] + OPENING[0] * unit,
                    back[1] + OPENING[1] * unit,
                    back[0] + OPENING[2] * unit,
                    back[1] + OPENING[3] * unit,
                ];
                let span = |first: [f32; 4], last: [f32; 4]| {
                    [first[0], first[1], last[0] + last[2], first[1] + first[3]]
                };
                let blocks = [
                    ("header", span(header, header)),
                    ("tabs", span(tab0, tab2)),
                    ("rows", span(rows, rows)),
                    ("description", span(desc, desc)),
                    ("buttons", span(buttons[0], buttons[3])),
                ];
                let mut near = |what: String, a: f32, b: f32| {
                    if (a - b).is_nan() || (a - b).abs() > 1.0 {
                        off.push(format!("{what}: {a:.1} and {b:.1} at {case}"));
                    }
                };
                for (name, [left, _, right, _]) in &blocks[1..] {
                    near(
                        format!("left edge of the header and the {name}"),
                        blocks[0].1[0],
                        *left,
                    );
                    near(
                        format!("right edge of the header and the {name}"),
                        blocks[0].1[2],
                        *right,
                    );
                }
                let [left, top, right, bottom] = glass;
                near(
                    "margins to the glass on the left and the right".into(),
                    blocks[0].1[0] - left,
                    right - blocks[0].1[2],
                );
                near(
                    "margins to the glass at the top and the bottom".into(),
                    blocks[0].1[1] - top,
                    bottom - blocks[4].1[3],
                );
                let gaps: Vec<f32> = blocks
                    .windows(2)
                    .map(|pair| pair[1].1[1] - pair[0].1[3])
                    .collect();
                for (at, gap) in gaps.iter().enumerate().skip(1) {
                    near(format!("gap {at} and gap 0 between blocks"), gaps[0], *gap);
                }
                let starts = [
                    ("title", words_left("LBL_TITLE")),
                    ("first row's name", words_left("LBL_NAME0")),
                    ("description", words_left("PROTOITEM")),
                ];
                for (name, start) in &starts[1..] {
                    near(
                        format!("start of the title and the {name}"),
                        starts[0].1.unwrap_or(f32::NAN),
                        start.unwrap_or(f32::NAN),
                    );
                }
                near(
                    "gaps between the tabs".into(),
                    tab1[0] - (tab0[0] + tab0[2]),
                    tab2[0] - (tab1[0] + tab1[2]),
                );
                // A button may be wider for its words, and the others are
                // then equally wide.
                let narrowest = buttons
                    .iter()
                    .map(|button| button[2])
                    .fold(f32::MAX, f32::min);
                let between = buttons[1][0] - buttons[0][0] - buttons[0][2];
                let even = (blocks[4].1[2] - blocks[4].1[0] - 3.0 * between) / 4.0;
                for (at, button) in buttons.iter().enumerate() {
                    if text == 1.0 || button[2] <= even + 1.0 {
                        near(
                            format!("widths of the narrowest button and button {at}"),
                            narrowest,
                            button[2],
                        );
                    }
                }
            }
        }
    }
    off.dedup();
    vec![check(
        "graphics_datapad_grid",
        expect(&format!("datapads were drawn: {measured}"), measured > 0)
            .and_then(|()| {
                expect(
                    &format!("the datapad keeps its grid: {off:?}"),
                    off.is_empty(),
                )
            })
            .map(|()| format!("{measured} datapads, text 1 and 1.5, three window sizes")),
    )]
}

/// Each slider's row of squares, and the value over it, is centred on the
/// line of its row's arrows, within 1 pixel of the window. This holds on
/// the datapad and on the page, at text 1 and 1.5, at 1280 by 800, 1920 by
/// 1080 and 3840 by 2160, on the three tabs.
pub(super) fn graphics_sliders_on_line() -> Vec<Check> {
    use crate::components::slider::SQUARE_DOWN;
    let letters = asset_odyssey::font::Font {
        texture: "grid".into(),
        glyphs: vec![
            asset_odyssey::font::Glyph {
                uv: [0.0, 0.0, 1.0, 1.0],
                width: 8.0,
                height: 16.0,
            };
            256
        ],
        height: 16.0,
        spacing_r: 1.0,
        spacing_b: 2.0,
    };
    let layouts = match (
        graphics_file_layout("kjk:graphics_datapad"),
        graphics_file_layout("kjk:graphics_page"),
    ) {
        (Ok(datapad), Ok(page)) => (datapad, page),
        (Err(why), _) | (_, Err(why)) => return vec![check("graphics_sliders_on_line", Err(why))],
    };
    let mut off = Vec::new();
    let mut measured = 0;
    for text in [1.0, 1.5] {
        for window in DATAPAD_WINDOWS {
            for in_play in [true, false] {
                let mut assets = Fake::new();
                assets.font = std::sync::Arc::new(letters.scaled(text));
                assets
                    .layouts
                    .insert("kjk:graphics_datapad", layouts.0.clone());
                assets
                    .layouts
                    .insert("kjk:graphics_page", layouts.1.clone());
                let vm = ViewModel {
                    hud: in_play.then(Default::default),
                    ..ViewModel::default()
                };
                let input = UiInput {
                    window,
                    ..keys(&[])
                };
                let mut stack = Stack::new(crate::screens::open);
                stack.mark_controls();
                stack.open("options_graphics", &vm);
                for tab in 0..3 {
                    stack.press(&format!("BTN_TAB{tab}"));
                    stack.step(&mut assets, &vm, &input);
                    let frame = stack.step(&mut assets, &vm, &input);
                    for layer in &frame.layers {
                        let scale = window.1 / layer.size.1.max(1.0);
                        let rect_of = |tag: &str| {
                            (layer.marks.iter())
                                .find(|mark| mark.tag == tag)
                                .map(|mark| mark.rect)
                        };
                        for mark in &layer.marks {
                            let Some(copy) = mark.tag.strip_prefix("SLI_ROW") else {
                                continue;
                            };
                            let (Some(minus), Some(value)) = (
                                rect_of(&format!("LBL_DEC{copy}")),
                                rect_of(&format!("LBL_SVAL{copy}")),
                            ) else {
                                continue;
                            };
                            measured += 1;
                            let [_, top, _, height] = mark.rect;
                            let line = minus[1] + minus[3] / 2.0;
                            let squares = top + height * SQUARE_DOWN / 2.0;
                            let words = value[1] + value[3] / 2.0;
                            for (what, centre) in [("squares", squares), ("value", words)] {
                                let by = (centre - line) * scale;
                                if by.abs() > 1.0 {
                                    off.push(format!(
                                        "{what} of {} {by:+.1} px at text {text} in {window:?}, {}",
                                        mark.tag,
                                        if in_play { "datapad" } else { "page" },
                                    ));
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    off.dedup();
    vec![check(
        "graphics_sliders_on_line",
        expect(&format!("sliders were drawn: {measured}"), measured > 0)
            .and_then(|()| {
                expect(
                    &format!("each slider is on its arrows' line: {off:?}"),
                    off.is_empty(),
                )
            })
            .map(|()| {
                format!(
                    "{measured} slider rows on the datapad and the page, text 1 and 1.5, three window sizes"
                )
            }),
    )]
}

/// Input that reaches the graphics menu's stack when nothing should take
/// it:
/// - A press sent while no screen is open is dropped. The options page that
///   Escape opens next does not take it.
/// - A press queued when every screen closes is dropped with them.
/// - In the frame the Quit move ends, the datapad takes no key. The pad's X
///   there does not remember the page, and its Y does not reset a tab.
/// - Back pressed during the move back to the options page is kept. The
///   options page takes it once the move ends, and play resumes.
pub(super) fn graphics_stray_input() -> Vec<Check> {
    let mut assets = Fake::new();
    assets
        .layouts
        .insert("kjk:graphics_page", graphics_layout());
    assets
        .layouts
        .insert("kjk:graphics_datapad", graphics_layout());
    let mut options = options_in_game();
    options.controls.push(linked("BTN_GRAPHICS", 7, 280, 3, 10));
    assets.layouts.insert("optionsingame", options);
    let playing = ViewModel {
        hud: Some(Default::default()),
        ..ViewModel::default()
    };
    let frame = |pressed: &[Key]| UiInput {
        window: (1920.0, 1080.0),
        ..keys(pressed)
    };
    let tops = |stack: &Stack| stack.screens().map(|screen| screen.0).collect::<Vec<_>>();

    let mut stack = Stack::new(crate::screens::open);
    let kept = (
        stack.press("BTN_GRAPHICS"),
        stack.press_after("BTN_GRAPHICS", 0.1),
    );
    stack.open("options_in_game", &playing);
    for _ in 0..20 {
        stack.step(&mut assets, &playing, &frame(&[]));
    }
    let with_none_open = (kept, tops(&stack));
    stack.press("BTN_GRAPHICS");
    stack.clear();
    stack.open("options_in_game", &playing);
    for _ in 0..20 {
        stack.step(&mut assets, &playing, &frame(&[]));
    }
    let after_close = tops(&stack);

    let mut quit_ends = Vec::new();
    for key in [Key::Primary, Key::Second] {
        let mut stack = Stack::new(crate::screens::open);
        stack.open("options_in_game", &playing);
        stack.step(&mut assets, &playing, &frame(&[]));
        stack.press("BTN_GRAPHICS");
        for _ in 0..60 {
            stack.step(&mut assets, &playing, &frame(&[]));
        }
        stack.press("BTN_QUIT");
        stack.step(&mut assets, &playing, &frame(&[]));
        let mut settings = Vec::new();
        for _ in 0..200 {
            if !stack.is_open() {
                break;
            }
            let frame = stack.step(&mut assets, &playing, &frame(&[key]));
            settings.extend(
                (frame.intents.into_iter()).filter(|intent| matches!(intent, Intent::Setting(..))),
            );
        }
        quit_ends.push((key, stack.is_open(), stack.visit().clone(), settings));
    }

    let mut back_in_move = Vec::new();
    for at in [1, 12, 25] {
        let mut stack = Stack::new(crate::screens::open);
        stack.open("options_in_game", &playing);
        stack.step(&mut assets, &playing, &frame(&[]));
        stack.press("BTN_GRAPHICS");
        for _ in 0..60 {
            stack.step(&mut assets, &playing, &frame(&[]));
        }
        stack.press("BTN_BACK");
        for step in 0..60 {
            let pressed: &[Key] = if step == at { &[Key::Back] } else { &[] };
            stack.step(&mut assets, &playing, &frame(pressed));
        }
        back_in_move.push((at, tops(&stack)));
    }

    vec![check("graphics_stray_input", {
        expect(
            &format!("a press with no screen open is dropped, and the options page Escape opens stays on top: {with_none_open:?}"),
            with_none_open == ((false, false), vec!["options_in_game"]),
        )
        .and_then(|()| {
            expect(
                &format!("a press queued when every screen closes is dropped: {after_close:?}"),
                after_close == ["options_in_game"],
            )
        })
        .and_then(|()| {
            expect(
                &format!("a key held through the Quit move, its last frame too, changes nothing: {quit_ends:?}"),
                quit_ends.iter().all(|(_, open, visit, settings)| {
                    !open && *visit == crate::screen::Visit::default() && settings.is_empty()
                }),
            )
        })
        .and_then(|()| {
            expect(
                &format!("Back during the move back to the options page closes the options page once the move ends: {back_in_move:?}"),
                back_in_move.iter().all(|(_, tops)| tops.is_empty()),
            )
        })
        .map(|()| {
            "presses with no screen open, presses at a close, X and Y in the frame Quit ends, and Back during the move back".into()
        })
    })]
}

/// During a conversation, which has its own camera and letterbox, the
/// graphics menu is the page with View in Game greyed, as on a 4:3 window.
/// A conversation that starts while the datapad is open turns it into the
/// page at once.
pub(super) fn graphics_in_conversation() -> Vec<Check> {
    let mut assets = Fake::new();
    assets
        .layouts
        .insert("kjk:graphics_page", graphics_layout());
    assets
        .layouts
        .insert("kjk:graphics_datapad", graphics_layout());
    let mut options = options_in_game();
    options.controls.push(linked("BTN_GRAPHICS", 7, 280, 3, 10));
    assets.layouts.insert("optionsingame", options);
    let playing = ViewModel {
        hud: Some(Default::default()),
        ..ViewModel::default()
    };
    let talking = ViewModel {
        dialog: Some(Default::default()),
        ..playing.clone()
    };
    let wide = UiInput {
        window: (1920.0, 1080.0),
        ..keys(&[])
    };
    let shown = |stack: &Stack, vm: &ViewModel| {
        (
            stack.layouts().last().map(str::to_string),
            stack.motion().is_some(),
            stack.state_of("BTN_VIEW", vm).map(|state| state.disabled),
        )
    };

    let mut stack = Stack::new(crate::screens::open);
    stack.open("options_in_game", &talking);
    stack.step(&mut assets, &talking, &wide);
    stack.press("BTN_GRAPHICS");
    stack.step(&mut assets, &talking, &wide);
    let opened_talking = shown(&stack, &talking);

    let mut stack = Stack::new(crate::screens::open);
    stack.open("options_in_game", &playing);
    stack.step(&mut assets, &playing, &wide);
    stack.press("BTN_GRAPHICS");
    for _ in 0..60 {
        stack.step(&mut assets, &playing, &wide);
    }
    let docked = shown(&stack, &playing);
    stack.step(&mut assets, &talking, &wide);
    let talk_began = shown(&stack, &talking);

    let page = Some("kjk:graphics_page".to_string());
    vec![check("graphics_in_conversation", {
        expect(
            &format!("Graphics during a conversation opens the page with no move, View in Game greyed: {opened_talking:?}"),
            opened_talking == (page.clone(), false, Some(true)),
        )
        .and_then(|()| {
            expect(
                &format!("the datapad shows during play: {docked:?}"),
                docked.0.as_deref() == Some("kjk:graphics_datapad"),
            )
        })
        .and_then(|()| {
            expect(
                &format!("a conversation that begins turns it into the page at once: {talk_began:?}"),
                talk_began == (page.clone(), false, Some(true)),
            )
        })
        .map(|()| "the page during a conversation, and a conversation beginning beside the datapad".into())
    })]
}

/// Every word of the graphics menu shows: the tabs' names, the rows'
/// names, the header's button and the bottom buttons, on each tab, with
/// the menus 4:3 wide, at three text sizes and three window sizes. A word
/// shows when the lines its words wrap to fit in the box they are set in,
/// as the painter drops the lines past the box (`Painter::text_sized`).
/// A row's value stays on one line, with a gap to each of its arrows. Each
/// case is also checked with FSR failed, whose value "FSR (failed)" is the
/// Anti-Aliasing row's longest.
pub(super) fn graphics_words_shown() -> Vec<Check> {
    let mut cut = Vec::new();
    let mut crowded = Vec::new();
    let mut seen = 0;
    // A font whose letters are as wide as KOTOR's menu font's, about half
    // their height, where the test font's are one pixel wide.
    let letters = asset_odyssey::font::Font {
        texture: "grid".into(),
        glyphs: vec![
            asset_odyssey::font::Glyph {
                uv: [0.0, 0.0, 1.0, 1.0],
                width: 8.0,
                height: 16.0,
            };
            256
        ],
        height: 16.0,
        spacing_r: 1.0,
        spacing_b: 2.0,
    };
    for (text, layout, failed) in [1.0, 1.5, 2.0].into_iter().flat_map(|text| {
        [false, true].into_iter().flat_map(move |failed| {
            [
                (text, graphics_layout(), failed),
                (text, graphics_narrow_layout(), failed),
            ]
        })
    }) {
        for window in [
            (1920.0, 1080.0),
            (1440.0, 1080.0),
            (1280.0, 800.0),
            (3440.0, 1440.0),
        ] {
            let mut assets = Fake::new();
            assets.font = std::sync::Arc::new(letters.scaled(text));
            assets.layouts.insert("kjk:graphics_page", layout.clone());
            let msaa = if failed { "fsr_quality" } else { "4" };
            let vm = ViewModel {
                settings: [
                    (
                        crate::draw::MenuWidth::SETTING.to_string(),
                        "4x3".to_string(),
                    ),
                    ("display.msaa".to_string(), msaa.to_string()),
                ]
                .into_iter()
                .collect(),
                fsr_failed: failed,
                displays: vec![crate::vm::DisplayChoice {
                    mode: "fullscreen".into(),
                    size: "3440x1440".into(),
                    label: "Full Screen 3440x1440".into(),
                    current: true,
                }],
                ..ViewModel::default()
            };
            let input = UiInput {
                window,
                ..keys(&[])
            };
            let mut stack = Stack::new(crate::screens::open);
            stack.mark_controls();
            stack.open("options_graphics", &vm);
            for tab in 0..3 {
                stack.press(&format!("BTN_TAB{tab}"));
                stack.step(&mut assets, &vm, &input);
                let frame = stack.step(&mut assets, &vm, &input);
                let marks: Vec<&crate::draw::Mark> =
                    frame.layers.iter().flat_map(|layer| &layer.marks).collect();
                let rect_of = |tag: &str| {
                    (marks.iter())
                        .find(|mark| mark.tag == tag)
                        .map(|mark| mark.rect)
                };
                for mark in &marks {
                    let Some(copy) = mark.tag.strip_prefix("LBL_VAL") else {
                        continue;
                    };
                    let (Some([minus, _, minus_width, _]), Some([plus, ..])) = (
                        rect_of(&format!("LBL_DEC{copy}")),
                        rect_of(&format!("LBL_INC{copy}")),
                    ) else {
                        continue;
                    };
                    for words in &mark.words {
                        let [left, _, width, _] = words.rect;
                        let wide = words.font.measure(&words.bytes);
                        let start = left + (width - wide) / 2.0;
                        let lines = crate::paint::wrap(&words.font, &words.bytes, width).len();
                        if lines > 1
                            || start < minus + minus_width + 2.0
                            || start + wide > plus - 2.0
                        {
                            crowded.push(format!(
                                "{} {:?} at text {text} in {window:?}: {lines} lines, {} to {} between arrows at {} and {plus}",
                                mark.tag,
                                String::from_utf8_lossy(&words.bytes),
                                start,
                                start + wide,
                                minus + minus_width,
                            ));
                        }
                    }
                }
                for mark in &marks {
                    for words in &mark.words {
                        seen += 1;
                        let [_, _, width, height] = words.rect;
                        let pitch = words.font.line_height().max(1.0);
                        let lines = crate::paint::wrap(&words.font, &words.bytes, width).len();
                        if lines > ((height / pitch).floor() as usize).max(1) {
                            cut.push(format!(
                                "{} {:?} at text {text} in {window:?}: {lines} lines in {height}",
                                mark.tag,
                                String::from_utf8_lossy(&words.bytes)
                            ));
                        }
                    }
                }
            }
        }
    }
    cut.dedup();
    crowded.dedup();
    vec![check(
        "graphics_words_shown",
        expect(&format!("words were drawn: {seen}"), seen > 0)
            .and_then(|()| expect(&format!("no line is cut: {cut:?}"), cut.is_empty()))
            .and_then(|()| {
                expect(
                    &format!("each value is one line between its arrows: {crowded:?}"),
                    crowded.is_empty(),
                )
            })
            .map(|()| format!("{seen} blocks of words on the three tabs at 4:3, text 1 to 2")),
    )]
}

/// The rows of an item list made seven ninths as tall as the layout gives
/// them (`kjk_game::screens::fit_item_rows`). The
/// list may stand inside another control. A KOTOR 1 item row (`ProtoItem`)
/// keeps its height, and so does a list that is not named.
pub(super) fn item_rows_shorter() -> Vec<Check> {
    let row = |kind: Kind| {
        Box::new(Control {
            kind,
            ..button("PROTOITEM", [0, 0, 200, 64], b"")
        })
    };
    let list = |tag: &str, kind: Kind| Control {
        kind: Kind::ListBox,
        proto: Some(row(kind)),
        ..button(tag, [0, 0, 200, 300], b"")
    };
    let mut panel = button("PANEL", [0, 0, 640, 480], b"");
    panel.children.push(list("LB_ITEMS", Kind::Button));
    let mut layout = root(
        640,
        480,
        vec![
            panel,
            list("LB_INVITEMS", Kind::ProtoItem),
            list("LB_OTHER", Kind::Button),
        ],
    );
    crate::screens::fit_item_rows(&mut layout, &["LB_ITEMS", "LB_INVITEMS"]);
    let height = |tag: &str| {
        layout
            .find(tag)
            .and_then(|list| list.proto.as_deref())
            .map(|proto| proto.extent.height)
    };
    let heights = (
        height("LB_ITEMS"),
        height("LB_INVITEMS"),
        height("LB_OTHER"),
    );
    vec![check("item_rows_shorter", {
        expect(
            &format!("rows of the item list, a KOTOR 1 item list and another list: {heights:?}"),
            heights == (Some(50), Some(64), Some(64)),
        )
        .map(|()| "item rows 64 tall made 50 tall, seven ninths".into())
    })]
}

/// The saves' screenshots (`assets::SHOT_PREFIX`):
/// - a save's screenshot is read from `screen.png` in its folder, and a
///   name that reaches out of the saves' folder reads nothing;
/// - a picture the game gives is drawn as it is, and a new one lets go of
///   the one before;
/// - the save screens' screenshots are let go once none is open, and the
///   picture the game gave stays;
/// - the save screens show a save's screenshot, else its area's loading
///   picture, and the Save screen's new save shows the picture taken as the
///   screens opened.
pub(super) fn save_shots() -> Vec<Check> {
    use crate::assets::{GuiAssets, PICTURE_PREFIX, SHOT_FILE, SHOT_PREFIX};
    use crate::draw::Textures;
    use crate::skin::Source;
    let root = std::env::temp_dir().join(format!("kjk-save-shots-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let read = (|| -> Result<String, String> {
        std::fs::create_dir_all(root.join("override")).map_err(|e| e.to_string())?;
        let mut key = vec![0u8; 64];
        key[..8].copy_from_slice(b"KEY V1  ");
        key[16..20].copy_from_slice(&64u32.to_le_bytes());
        key[20..24].copy_from_slice(&64u32.to_le_bytes());
        std::fs::write(root.join("chitin.key"), &key).map_err(|e| e.to_string())?;
        let saves = root.join("saves");
        std::fs::create_dir_all(saves.join("0001")).map_err(|e| e.to_string())?;
        let png = image::RgbaImage::from_pixel(4, 2, image::Rgba([200, 100, 50, 255]));
        png.save_with_format(saves.join("0001").join(SHOT_FILE), image::ImageFormat::Png)
            .map_err(|e| e.to_string())?;
        let install = vfs::Install {
            game: vfs::Game::Kotor2,
            root: root.clone(),
            data_root: root.clone(),
            source: vfs::Source::GogDefault,
            store: vfs::Store::Unknown,
            markers: Vec::new(),
            workshop: false,
            ja_mod: None,
        };
        let index =
            std::sync::Arc::new(vfs::DirIndex::of_install(&install).map_err(|e| e.to_string())?);
        let base = vfs::resolver::Resolver::base(
            vfs::Game::Kotor2,
            &index,
            vfs::resolver::TextureQuality::High,
        )
        .map_err(|e| e.to_string())?;
        let mut assets = GuiAssets::with(vfs::Game::Kotor2, index, base);
        assets.set_shots_folder(Some(saves.clone()));
        let shot = assets
            .texture(Source::Campaign, &format!("{SHOT_PREFIX}0001/77"))
            .ok_or("no screenshot for save 0001")?;
        let size = assets
            .pixels(shot)
            .map(|pixels| (pixels.width, pixels.height));
        let outside = assets
            .texture(Source::Campaign, &format!("{SHOT_PREFIX}../0001/77"))
            .is_some()
            || assets
                .texture(Source::Campaign, &format!("{SHOT_PREFIX}C:0001/77"))
                .is_some();
        assets.put_picture(format!("{PICTURE_PREFIX}1"), 2, 1, vec![9; 8]);
        let first = assets
            .texture(Source::Campaign, &format!("{PICTURE_PREFIX}1"))
            .ok_or("no picture 1")?;
        assets.put_picture(format!("{PICTURE_PREFIX}2"), 2, 1, vec![7; 8]);
        let second = assets
            .texture(Source::Campaign, &format!("{PICTURE_PREFIX}2"))
            .ok_or("no picture 2")?;
        let replaced = (
            assets.pixels(first).is_some(),
            assets.pixels(second).is_some(),
        );
        assets.release_shots();
        let released = (
            assets.pixels(shot).is_some(),
            assets.pixels(second).is_some(),
        );
        expect(
            &format!("the save's screenshot read from its folder: {size:?}"),
            size == Some((4, 2)),
        )?;
        expect(
            &format!("a name out of the saves' folder reads nothing: {outside}"),
            !outside,
        )?;
        expect(
            &format!("a new picture lets go of the one before: {replaced:?}"),
            replaced == (false, true),
        )?;
        expect(
            &format!("the saves' screenshots let go, the picture kept: {released:?}"),
            released == (false, true),
        )?;
        Ok("read, given, let go".into())
    })();
    let _ = std::fs::remove_dir_all(&root);
    // The screens' pictures.
    let mut fake = Fake::new();
    fake.layouts.insert("saveload", saveload());
    let mut vm = grouped_vm();
    vm.saves[0].shot = Some(format!("{SHOT_PREFIX}a2/77"));
    let mut load = opened("load", &mut fake, &vm);
    let shot = picture(&load, &vm, "LBL_SCREENSHOT");
    load.step(&mut fake, &vm, &keys(&[Key::Down]));
    let older = picture(&load, &vm, "LBL_SCREENSHOT");
    let mut playing = grouped_vm();
    playing.here = Some(crate::vm::SaveView {
        area: "Taris".into(),
        module: "tar_m02aa".into(),
        ..crate::vm::SaveView::default()
    });
    playing.shot_now = Some(format!("{PICTURE_PREFIX}3"));
    let save = opened("save", &mut fake, &playing);
    let now = picture(&save, &playing, "LBL_SCREENSHOT");
    playing.shot_now = None;
    let save = opened("save", &mut fake, &playing);
    let none_yet = picture(&save, &playing, "LBL_SCREENSHOT");
    let shown = expect(
        &format!(
            "a save's screenshot, an older save's loading picture, the picture now, \
             or the loading picture: {shot:?} {older:?} {now:?} {none_yet:?}"
        ),
        shot.as_deref() == Some("kjkshot/a2/77")
            && older.as_deref() == Some("load_tar_m02aa")
            && now.as_deref() == Some("kjkshot/now/3")
            && none_yet.as_deref() == Some("load_tar_m02aa"),
    );
    vec![check(
        "save_shots",
        read.and_then(|read| shown.map(|()| format!("{read}, and shown"))),
    )]
}

/// The datapad keeps one body, made for the window's height. A body for
/// another height lets go of the one before, and the options pages closing
/// let go of the last.
pub(super) fn datapad_one_body() -> Vec<Check> {
    use crate::assets::GuiAssets;
    use crate::components::datapad::{BODY_NAME, PREFIX};
    use crate::draw::Textures;
    use crate::skin::Source;
    let result = (|| -> Result<String, String> {
        let root = std::env::temp_dir().join(format!("kjk-datapad-bodies-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("override")).map_err(|e| e.to_string())?;
        let mut key = vec![0u8; 64];
        key[..8].copy_from_slice(b"KEY V1  ");
        key[16..20].copy_from_slice(&64u32.to_le_bytes());
        key[20..24].copy_from_slice(&64u32.to_le_bytes());
        std::fs::write(root.join("chitin.key"), &key).map_err(|e| e.to_string())?;
        let install = vfs::Install {
            game: vfs::Game::Kotor2,
            root: root.clone(),
            data_root: root.clone(),
            source: vfs::Source::GogDefault,
            store: vfs::Store::Unknown,
            markers: Vec::new(),
            workshop: false,
            ja_mod: None,
        };
        let index =
            std::sync::Arc::new(vfs::DirIndex::of_install(&install).map_err(|e| e.to_string())?);
        let base = vfs::resolver::Resolver::base(
            vfs::Game::Kotor2,
            &index,
            vfs::resolver::TextureQuality::High,
        )
        .map_err(|e| e.to_string())?;
        let mut assets = GuiAssets::with(vfs::Game::Kotor2, index, base);
        let body = |high: u32| format!("{PREFIX}{BODY_NAME}{high}");
        let first = assets
            .texture(Source::Campaign, &body(1080))
            .ok_or("no body for 1080 pixels")?;
        let second = assets
            .texture(Source::Campaign, &body(1440))
            .ok_or("no body for 1440 pixels")?;
        let kept = (
            assets.pixels(first).is_some(),
            assets.pixels(second).is_some(),
        );
        assets.release_datapad();
        let closed = assets.pixels(second).is_some();
        let _ = std::fs::remove_dir_all(&root);
        expect(
            &format!(
                "after a body for 1440 pixels, the 1080 one and the 1440 one are kept: {kept:?}"
            ),
            kept == (false, true),
        )?;
        expect(
            &format!("after the options pages close, the 1440 one is kept: {closed}"),
            !closed,
        )?;
        Ok("one body at a time, none once the options pages close".into())
    })();
    vec![check("datapad_one_body", result)]
}

/// The Feedback page's layout as the probes make it (`optfeedback`): the
/// list of option rows with a check box for its row, the description box,
/// Back and Default. Eight rows 43 tall overflow the list, as they can at a
/// large text size.
fn option_list_layout() -> Gui {
    let list = |tag: &str, left: i32, height: i32, kind: Kind| {
        let mut list = button(tag, [left, 100, 300, height], b"");
        list.kind = Kind::ListBox;
        list.proto = Some(Box::new(Control {
            kind,
            ..button("PROTOITEM", [left, 100, 300, 43], b"")
        }));
        list
    };
    root(
        800,
        600,
        vec![
            list("LB_OPTIONS", 70, 200, Kind::CheckBox),
            list("LB_DESC", 400, 360, Kind::Label),
            linked("BTN_BACK", 1, 520, -1, -1),
            linked("BTN_DEFAULT", 2, 520, -1, -1),
            Control {
                kind: Kind::Label,
                ..button("LBL_TITLE", [70, 20, 300, 30], b"Feedback Options")
            },
        ],
    )
}

/// The settings `pairs` as a view model holds them.
fn settings_vm(pairs: &[(&str, &str)]) -> ViewModel {
    ViewModel {
        settings: pairs
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect(),
        ..ViewModel::default()
    }
}

/// The rows of the top screen's list of option rows.
fn option_rows(page: &Stack, vm: &ViewModel) -> Vec<crate::paint::Row> {
    page.state_of("LB_OPTIONS", vm)
        .and_then(|state| state.list)
        .map_or(Vec::new(), |list| list.rows)
}

/// The settings among `intents`, as key and value.
fn settings_of(intents: &[Intent]) -> Vec<(String, String)> {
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

/// kjk's Interface page: the Display section of the unified graphics page opens
/// it from its `Interface` row. It is a list on the Feedback page's layout
/// under its own title, containing ONLY the six UI/HUD settings (`Menu width`,
/// `Maintain image aspect ratio`, `Text size`, `Text scale`, `Notifications in
/// the corner`, `Target block at the top centre`).
pub(super) fn interface_options() -> Vec<Check> {
    use crate::draw::{
        CORNER_NOTICES, IMAGE_ASPECT, MenuWidth, SmallFonts, TARGET_TOP, TextScale, image_aspect,
        kjk_option,
    };
    let mut assets = Fake::new();
    assets.layouts.insert("optfeedback", option_list_layout());
    let vm = settings_vm(&[
        (MenuWidth::SETTING, "16x9"),
        (IMAGE_ASPECT, "true"),
        (SmallFonts::SETTING, "auto"),
        (CORNER_NOTICES, "false"),
        (TARGET_TOP, "true"),
    ]);
    assets.layouts.insert(
        "optionsmain",
        root(
            800,
            600,
            vec![
                linked("BTN_GRAPHICS", 1, 100, -1, 2),
                linked("BTN_SOUND", 2, 150, 1, -1),
            ],
        ),
    );
    let mut options = opened("options", &mut assets, &vm);
    press(
        &mut options,
        &mut assets,
        &vm,
        crate::screens::options::INTERFACE_BUTTON,
    );
    options.step(&mut assets, &vm, &keys(&[]));
    let reached = options.top().map(|screen| screen.0);
    let mut page = opened("options_interface", &mut assets, &vm);
    let title = page
        .text_of("LBL_TITLE", &vm)
        .map(|text| String::from_utf8_lossy(&text).into_owned());
    let shown: Vec<_> = option_rows(&page, &vm)
        .iter()
        .map(|row| {
            (
                String::from_utf8_lossy(&row.text).into_owned(),
                row.checked,
                row.look.unmarked,
            )
        })
        .collect();
    let rows = [
        ("Menu width: Up to 16:9", false, true),
        ("Maintain image aspect ratio", true, false),
        ("Text size: Auto", false, true),
        ("Text scale: 100%", false, true),
        ("Notifications in the corner", false, false),
        ("Target block at the top centre", true, false),
    ]
    .map(|(words, checked, unmarked)| (words.to_string(), checked, unmarked));
    // Each row activated once over the settings above, from the first row
    // down, and what it sets.
    let wanted = [
        (MenuWidth::SETTING, "4x3"),
        (IMAGE_ASPECT, "false"),
        (SmallFonts::SETTING, "small"),
        (TextScale::SETTING, "110"),
        (CORNER_NOTICES, "true"),
        (TARGET_TOP, "false"),
    ]
    .map(|(key, value)| (key.to_string(), value.to_string()));
    let mut activated = Vec::new();
    let mut scale_help = None;
    for row in 0..wanted.len() {
        if row > 0 {
            page.step(&mut assets, &vm, &keys(&[Key::Down]));
        }
        if row == 3 {
            scale_help = page.state_of("LB_DESC", &vm).and_then(|state| state.text);
        }
        let raised = page.step(&mut assets, &vm, &keys(&[Key::Activate])).intents;
        activated.extend(settings_of(&raised));
    }
    let arrow = |setting: &str, value: Option<&str>, row: usize, key: Key| {
        let vm = settings_vm(&value.map_or(vec![], |value| vec![(setting, value)]));
        let mut assets = Fake::new();
        assets.layouts.insert("optfeedback", option_list_layout());
        let mut page = opened("options_interface", &mut assets, &vm);
        for _ in 0..row {
            page.step(&mut assets, &vm, &keys(&[Key::Down]));
        }
        settings_of(&page.step(&mut assets, &vm, &keys(&[key])).intents)
            .pop()
            .map(|(_, value)| value)
    };
    let on_check = [
        arrow(TARGET_TOP, None, 5, Key::Left),
        arrow(TARGET_TOP, None, 5, Key::Right),
    ];
    let arrows = [
        arrow(TextScale::SETTING, None, 3, Key::Left),
        arrow(TextScale::SETTING, None, 3, Key::Right),
        arrow(TextScale::SETTING, Some("150"), 3, Key::Right),
        arrow(TextScale::SETTING, Some("80"), 3, Key::Left),
    ];
    let reset = press(&mut page, &mut assets, &vm, "BTN_DEFAULT");
    let unset = std::collections::BTreeMap::new();
    let kotor2 = (
        MenuWidth::named(""),
        image_aspect(&unset),
        TextScale::of(&unset),
        kjk_option(&unset, CORNER_NOTICES),
        kjk_option(&unset, TARGET_TOP),
    );
    vec![check("interface_options", {
        expect(
            &format!("the main options page opens the Interface page: {reached:?}"),
            reached == Some("options_interface"),
        )
        .and_then(|()| {
            expect(
                &format!("the page's title is its own: {title:?}"),
                title.as_deref() == Some(crate::strings::INTERFACE),
            )
        })
        .and_then(|()| {
            expect(
                &format!("the six UI/HUD rows, their boxes ticked or left out: {shown:?}"),
                shown == rows,
            )
        })
        .and_then(|()| {
            expect(
                &format!("nothing set is KOTOR 2's way: {kotor2:?}"),
                kotor2 == (MenuWidth::Fill, false, 1.0, false, false),
            )
        })
        .and_then(|()| {
            expect(
                &format!("each row activated sets its setting: {activated:?}"),
                activated == wanted,
            )
        })
        .and_then(|()| {
            expect(
                "the text scale's help shows while the cursor is on its row",
                scale_help == Some(crate::strings::bytes(crate::strings::TEXT_SCALE_HELP)),
            )
        })
        .and_then(|()| {
            expect(
                &format!("Left and Right on a check box row set nothing: {on_check:?}"),
                on_check == [None, None],
            )
        })
        .and_then(|()| {
            expect(
                &format!("Left and Right step the text scale and wrap: {arrows:?}"),
                arrows == ["90", "110", "80", "150"].map(|value| Some(value.to_string())),
            )
        })
        .and_then(|()| {
            expect(
                &format!("Default puts the page back: {reset:?}"),
                reset == [Intent::Setting("reset".into(), "options_interface".into())],
            )
        })
        .map(|()| {
            "title, six UI/HUD rows, KOTOR 2 when unset, activate, help, Left and Right, default"
                .into()
        })
    })]
}

/// kjk's Reticle Settings page: the camera page's Reticle Settings button
/// opens it. It is a list on the Feedback page's layout under its own title.
/// Its twelve rows are Interaction Stepping, the interaction reticle and its
/// style on non-enemies, the reticle, its style and the lock-on style on
/// enemies, then whether the
/// crosshair shows with the weapons away, a melee weapon, a
/// blaster, a blaster aimed down its sights, a Force power and a grenade, and
/// whether first person shows the crosshair whatever is in hand.
/// With nothing set, Interaction Stepping, the non-enemies reticle, both rows of the games' look, the two blaster rows and the grenade's are ticked and the others not (`draw::RETICLES`), and the
/// game reads them so (`draw::reticle_on`). Activating each row turns its
/// setting the other way, and Default puts the page back.
pub(super) fn reticle_options() -> Vec<Check> {
    use crate::draw::{
        ENEMY_RETICLE, ENEMY_RETICLE_STYLE, INTERACT_RETICLE, INTERACT_RETICLE_STYLE,
        INTERACTION_STEPPING, LOCK_RETICLE_STYLE, RETICLE_AWAY, RETICLE_BLASTER,
        RETICLE_BLASTER_ADS, RETICLE_FIRST_PERSON, RETICLE_FORCE, RETICLE_GRENADE, RETICLE_MELEE,
        RETICLES, interact_reticle, interaction_stepping, kjk_option, reticle_on, vanilla_reticle,
    };
    let mut assets = Fake::new();
    assets.layouts.insert("optfeedback", option_list_layout());
    let vm = settings_vm(&[]);
    let mut page = opened("options_reticle", &mut assets, &vm);
    let title = page
        .text_of("LBL_TITLE", &vm)
        .map(|text| String::from_utf8_lossy(&text).into_owned());
    let shown: Vec<_> = option_rows(&page, &vm)
        .iter()
        .map(|row| (String::from_utf8_lossy(&row.text).into_owned(), row.checked))
        .collect();
    let rows = [
        (crate::strings::INTERACTION_STEPPING, true),
        (crate::strings::INTERACT_RETICLE, true),
        (crate::strings::INTERACT_RETICLE_STYLE, false),
        (crate::strings::ENEMY_RETICLE, false),
        (crate::strings::ENEMY_RETICLE_STYLE, false),
        (crate::strings::LOCK_RETICLE_STYLE, false),
        (crate::strings::RETICLE_AWAY, false),
        (crate::strings::RETICLE_MELEE, false),
        (crate::strings::RETICLE_BLASTER, true),
        (crate::strings::RETICLE_BLASTER_ADS, true),
        (crate::strings::RETICLE_FORCE, false),
        (crate::strings::RETICLE_GRENADE, true),
        (crate::strings::RETICLE_FIRST_PERSON, true),
    ]
    .map(|(words, checked)| (words.to_string(), checked));
    // The two style rows show their value after their name, Vanilla while
    // unset.
    let mut rows = rows;
    rows[2].0 = format!(
        "{}: {}",
        crate::strings::INTERACT_RETICLE_STYLE,
        crate::strings::INTERACT_RETICLE_VANILLA
    );
    rows[4].0 = format!(
        "{}: {}",
        crate::strings::ENEMY_RETICLE_STYLE,
        crate::strings::ENEMY_RETICLE_VANILLA
    );
    rows[5].0 = format!(
        "{}: {}",
        crate::strings::LOCK_RETICLE_STYLE,
        crate::strings::ENEMY_RETICLE_DOT
    );
    let unset = std::collections::BTreeMap::new();
    let read: Vec<bool> = RETICLES
        .iter()
        .map(|(key, _)| reticle_on(&unset, key))
        .collect();
    let interaction = (
        interaction_stepping(&unset),
        interact_reticle(&unset),
        kjk_option(&unset, ENEMY_RETICLE),
    );
    let vanilla = vanilla_reticle(&unset);
    let mut activated = Vec::new();
    for row in 0..rows.len() {
        if row > 0 {
            page.step(&mut assets, &vm, &keys(&[Key::Down]));
        }
        let raised = page.step(&mut assets, &vm, &keys(&[Key::Activate])).intents;
        activated.extend(settings_of(&raised));
    }
    let wanted = [
        (INTERACTION_STEPPING, "false"),
        (INTERACT_RETICLE, "false"),
        (INTERACT_RETICLE_STYLE, "glow"),
        (ENEMY_RETICLE, "true"),
        (ENEMY_RETICLE_STYLE, "glow"),
        (LOCK_RETICLE_STYLE, "vanilla"),
        (RETICLE_AWAY, "true"),
        (RETICLE_MELEE, "true"),
        (RETICLE_BLASTER, "false"),
        (RETICLE_BLASTER_ADS, "false"),
        (RETICLE_FORCE, "true"),
        (RETICLE_GRENADE, "false"),
        (RETICLE_FIRST_PERSON, "false"),
    ]
    .map(|(key, value)| (key.to_string(), value.to_string()));
    let reset = press(&mut page, &mut assets, &vm, "BTN_DEFAULT");
    // The camera page's Reticle Settings button, made under its preset
    // button as its other buttons are, opens the page.
    assets.layouts.insert(
        "optsound",
        root(
            640,
            480,
            vec![
                button("LBL_MUSIC", [300, 60, 200, 20], b"?"),
                slider("SLI_MUSIC", 0, 100),
                slider("SLI_MOVIE", 1, 140),
                linked("BTN_ADVANCED", 2, 200, -1, -1),
                linked("BTN_BACK", 3, 400, -1, -1),
            ],
        ),
    );
    let mut camera = opened("options_camera", &mut assets, &vm);
    let button_label = camera
        .text_of("BTN_RETICLE", &vm)
        .map(|text| String::from_utf8_lossy(&text).into_owned());
    press(&mut camera, &mut assets, &vm, "BTN_RETICLE");
    let reached = camera.top().map(|screen| screen.0);
    vec![check("reticle_options", {
        expect(
            &format!("the camera page's {button_label:?} button opens the page: {reached:?}"),
            button_label.as_deref() == Some(crate::strings::RETICLE)
                && reached == Some("options_reticle"),
        )
        .and_then(|()| {
            expect(
                &format!("the page's title is its own: {title:?}"),
                title.as_deref() == Some(crate::strings::RETICLE),
            )
        })
        .and_then(|()| {
            expect(
                &format!("the twelve rows, ticked as their defaults: {shown:?}"),
                shown == rows,
            )
        })
        .and_then(|()| {
            expect(
                &format!("the game reads the defaults while unset: {read:?}"),
                read == [false, false, true, true, false, true],
            )
        })
        .and_then(|()| {
            expect(
                &format!("stepping and the reticle on non-enemies are on, and the one on enemies off, while unset: {interaction:?}"),
                interaction == (true, true, false),
            )
        })
        .and_then(|()| {
            expect(
                &format!("the non-enemy reticle keeps the games' look while unset: {vanilla:?}"),
                vanilla,
            )
        })
        .and_then(|()| {
            expect(
                &format!("each row activated turns its setting the other way: {activated:?}"),
                activated == wanted,
            )
        })
        .and_then(|()| {
            expect(
                &format!("Default puts the page back: {reset:?}"),
                reset == [Intent::Setting("reset".into(), "options_reticle".into())],
            )
        })
        .map(|()| "the camera page opens it, title, twelve rows ticked as their defaults, activate, default".into())
    })]
}

/// The camera page and its three camera subpages: Default Camera, Melee
/// Camera, and Guns Camera. With nothing set, the melee camera uses the
/// default camera's settings (its sliders and preset grayed), and the
/// guns camera uses its own settings (its sliders and preset enabled).
/// With nothing set, the camera options are the camera overhaul's (#942)
/// with Always Face Forward on: Camera Glide Steady, Camera Follow Tight,
/// Camera Sway Off and Always Face Forward On.
/// Camera Glide steps through its three choices.
pub(super) fn camera_options() -> Vec<Check> {
    let mut assets = Fake::new();
    assets.layouts.insert(
        "optsound",
        root(
            640,
            480,
            vec![
                button("LBL_MUSIC", [300, 60, 200, 20], b"?"),
                slider("SLI_MUSIC", 0, 100),
                button("LBL_VO", [300, 110, 200, 20], b"?"),
                slider("SLI_VO", 1, 140),
                button("LBL_FX", [300, 150, 200, 20], b"?"),
                slider("SLI_FX", 2, 180),
                button("LBL_MOVIE", [300, 190, 200, 20], b"?"),
                slider("SLI_MOVIE", 3, 220),
                linked("BTN_ADVANCED", 4, 260, -1, -1),
                linked("BTN_DEFAULT", 5, 340, -1, -1),
                linked("BTN_BACK", 6, 400, -1, -1),
            ],
        ),
    );
    let vm = settings_vm(&[]);
    let mut opened_pages = Vec::new();
    for button_tag in ["BTN_DEFAULTCAM", "BTN_MELEE", "BTN_GUN"] {
        let mut camera = opened("options_camera", &mut assets, &vm);
        press(&mut camera, &mut assets, &vm, button_tag);
        opened_pages.push(camera.top().map(|screen| screen.0.to_string()));
    }
    let text = |page: &Stack, tag: &str| {
        page.text_of(tag, &vm)
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
    };
    let disabled =
        |page: &Stack, tag: &str| page.state_of(tag, &vm).is_some_and(|state| state.disabled);
    let melee = opened("options_camera_melee", &mut assets, &vm);
    let melee_same = text(&melee, "BTN_SAME");
    let melee_gated = ["SLI_MUSIC", "SLI_VO", "SLI_FX", "SLI_MOVIE", "BTN_ADVANCED"]
        .into_iter()
        .all(|tag| disabled(&melee, tag));
    let guns = opened("options_camera_guns", &mut assets, &vm);
    let guns_same = text(&guns, "BTN_SAME");
    let guns_enabled = ["SLI_MUSIC", "SLI_VO", "SLI_FX", "SLI_MOVIE", "BTN_ADVANCED"]
        .into_iter()
        .all(|tag| !disabled(&guns, tag));
    let camera = opened("options_camera", &mut assets, &vm);
    let unset: Vec<_> = ["BTN_GLIDE", "BTN_FOLLOW", "BTN_SWAY"]
        .into_iter()
        .map(|tag| text(&camera, tag))
        .collect();
    let face_forward = text(
        &opened("options_camera_default", &mut assets, &vm),
        "BTN_SAME",
    );
    let unset_defaults = [
        crate::strings::CAMERA_GLIDE_STEADY,
        crate::strings::CAMERA_LAG_TIGHT,
        crate::strings::CAMERA_SWAY_OFF,
    ]
    .map(|words| Some(words.to_string()));
    // Camera Glide steps from Steady to On, to Off and back to Steady.
    let glides: Vec<_> = ["steady", "true", "false"]
        .into_iter()
        .map(|glide| {
            let vm = settings_vm(&[("camera.glide", glide)]);
            let mut camera = opened("options_camera", &mut assets, &vm);
            settings_of(&press(&mut camera, &mut assets, &vm, "BTN_GLIDE"))
        })
        .collect();
    let stepped = ["true", "false", "steady"]
        .map(|next| vec![("camera.glide".to_string(), next.to_string())]);
    vec![check("camera_options", {
        expect(
            &format!("the camera page opens all three subpages: {opened_pages:?}"),
            opened_pages
                == [
                    Some("options_camera_default".into()),
                    Some("options_camera_melee".into()),
                    Some("options_camera_guns".into()),
                ],
        )
        .and_then(|()| {
            expect(
                &format!("melee defaults to Use Default Camera Settings On ({melee_same:?}) with sliders and preset grayed ({melee_gated})"),
                melee_same.as_deref() == Some(crate::strings::USE_DEFAULT_CAMERA_ON)
                    && melee_gated,
            )
        })
        .and_then(|()| {
            expect(
                &format!("guns defaults to Use Default Camera Settings Off ({guns_same:?}) with sliders and preset enabled ({guns_enabled})"),
                guns_same.as_deref() == Some(crate::strings::USE_DEFAULT_CAMERA_OFF)
                    && guns_enabled,
            )
        })
        .and_then(|()| {
            expect(
                &format!("unset, the camera is the overhaul's with Always Face Forward on: {unset:?}, {face_forward:?}"),
                unset == unset_defaults
                    && face_forward.as_deref() == Some(crate::strings::FACE_FORWARD_ON),
            )
        })
        .and_then(|()| {
            expect(
                &format!("Camera Glide steps Steady, On, Off: {glides:?}"),
                glides == stepped,
            )
        })
        .map(|()| "camera subpages open, melee gated on unset default, guns enabled on unset default, the overhaul's camera unset, glide steps".into())
    })]
}

/// kjk's sabers' page: the gameplay page opens it from its button in the
/// unused reverse box's place (`options`). It is a list on the Feedback
/// page's layout under its own title. Its seven rows are the saber rules,
/// the overhead duel bars, the unblockable warning, the
/// perfect block's slow motion, the hilt, the double-bladed hilt and the
/// stance sets. A stepped row shows its name and its value and has no check
/// box. With Movie Duels installed, activating each row sets its setting,
/// and Left steps the rules and the hilt back and wraps. Without Movie Duels
/// installed, a saved MDA shows Jedi Academy's rules, the rules' row is
/// greyed and sets nothing, the hilts step among KOTOR's and Jedi Academy's
/// alone, and a saved Movie Duels hilt shows KOTOR's. The description of
/// each of those rows then first says what needs Movie Duels, and the
/// description of any other row is its own. While a session runs, the rules'
/// row shows the session's rules greyed, sets nothing, and its description
/// first says that the rules are chosen before a game starts. Targeted
/// blocks are switched off, so the page has no row for them.
pub(super) fn saber_options() -> Vec<Check> {
    use crate::screens::options::SABER_RULES_KEY as RULES;
    use crate::screens::options::{DAMAGE_ENEMIES, DAMAGE_PARTY, JOIN_TALKS};
    use crate::strings;
    const HILT: &str = "saber.hilt.single";
    const STAFF: &str = "saber.hilt.double";
    let layouts = || {
        let mut assets = Fake::new();
        assets.layouts.insert("optfeedback", option_list_layout());
        assets
    };
    let mut assets = layouts();
    // A row's words, and whether it is ticked, without a box and greyed.
    let shown = |page: &Stack, vm: &ViewModel| -> Vec<(String, bool, bool, bool)> {
        option_rows(page, vm)
            .iter()
            .map(|row| {
                (
                    String::from_utf8_lossy(&row.text).into_owned(),
                    row.checked,
                    row.look.unmarked,
                    row.look.greyed,
                )
            })
            .collect()
    };
    let rows = |rows: [(&str, bool, bool, bool); 15]| {
        rows.map(|(words, checked, unmarked, greyed)| {
            (words.to_string(), checked, unmarked, greyed)
        })
    };
    // What `key` sets on the row `row` of a page just opened.
    let on_row = |vm: &ViewModel, row: usize, key: Key| {
        let mut assets = layouts();
        let mut page = opened("options_sabers", &mut assets, vm);
        for _ in 0..row {
            page.step(&mut assets, vm, &keys(&[Key::Down]));
        }
        settings_of(&page.step(&mut assets, vm, &keys(&[key])).intents)
    };
    // What the description box says with the cursor on the row `row`.
    let help = |vm: &ViewModel, row: usize| {
        let mut assets = layouts();
        let mut page = opened("options_sabers", &mut assets, vm);
        for _ in 0..row {
            page.step(&mut assets, vm, &keys(&[Key::Down]));
        }
        page.state_of("LB_DESC", vm).and_then(|state| state.text)
    };
    let begins = |vm: &ViewModel, row: usize, words: &str| {
        help(vm, row).is_some_and(|text| text.starts_with(&strings::bytes(words)))
    };
    let says =
        |vm: &ViewModel, row: usize, words: &str| help(vm, row) == Some(strings::bytes(words));
    let set = |pairs: &[(&str, &str)]| -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect()
    };
    let with = ViewModel {
        movie_duels: true,
        ..settings_vm(&[("game.duel_slow_motion", "true")])
    };
    let mut page = opened("options_sabers", &mut assets, &with);
    let title = page
        .text_of("LBL_TITLE", &with)
        .map(|text| String::from_utf8_lossy(&text).into_owned());
    let shown_with = shown(&page, &with);
    let rows_with = rows([
        ("Combat rules: Jedi Academy", false, true, false),
        ("Overhead Stamina bars", false, false, false),
        ("Unblockable warning", false, false, false),
        ("Perfect block slow motion", true, false, false),
        ("Hilt: KOTOR", false, true, false),
        ("Double-bladed hilt: KOTOR", false, true, false),
        ("Movie Duels stances", true, false, false),
        ("Damage taken by party: 100%", false, true, false),
        ("Damage taken by enemies: 100%", false, true, false),
        ("Join nearby conversations", true, false, false),
        ("Lightsaber dismemberment: Full", false, true, false),
        ("Dismemberment hit-stop", true, false, false),
        ("Combat camera shake", true, false, false),
        ("Aim down the sights", true, false, false),
        ("Automatic low ready: 4 seconds", false, true, false),
    ]);
    // Only the damage rows have minus and plus arrows.
    let arrows: Vec<bool> = option_rows(&page, &with)
        .iter()
        .map(|row| row.arrows)
        .collect();
    let activated: Vec<_> = (0..15)
        .flat_map(|row| on_row(&with, row, Key::Activate))
        .collect();
    let wanted = set(&[
        (RULES, "advanced"),
        ("game.duel_bars", "true"),
        ("game.duel_warning", "true"),
        ("game.duel_slow_motion", "false"),
        (HILT, "single_1"),
        (STAFF, "dual_1"),
        ("game.stance_sets", "false"),
        (DAMAGE_PARTY, "150"),
        (DAMAGE_ENEMIES, "150"),
        (JOIN_TALKS, "false"),
        ("game.dismemberment", "classic"),
        ("game.dismember_hitstop", "false"),
        ("game.camera_shake", "false"),
        ("game.aim_sights", "false"),
        ("game.low_ready_after", "6"),
    ]);
    let back = [
        on_row(&with, 0, Key::Left),
        on_row(&with, 4, Key::Left),
        on_row(&with, 7, Key::Left),
    ]
    .concat();
    let reset = press(&mut page, &mut assets, &with, "BTN_DEFAULT");
    // Without Movie Duels, with its rules and one of its hilts saved.
    let bare = settings_vm(&[(RULES, "advanced"), (HILT, "luke_ep6"), (STAFF, "dual_1")]);
    let page = opened("options_sabers", &mut assets, &bare);
    let shown_bare = shown(&page, &bare);
    let rows_bare = rows([
        ("Combat rules: Advanced", false, true, false),
        ("Overhead Stamina bars", false, false, false),
        ("Unblockable warning", false, false, false),
        ("Perfect block slow motion", false, false, false),
        ("Hilt: KOTOR", false, true, false),
        ("Double-bladed hilt: Jedi Academy", false, true, false),
        ("Movie Duels stances", false, false, true),
        ("Damage taken by party: 100%", false, true, false),
        ("Damage taken by enemies: 100%", false, true, false),
        ("Join nearby conversations", true, false, false),
        ("Lightsaber dismemberment: Full", false, true, false),
        ("Dismemberment hit-stop", true, false, false),
        ("Combat camera shake", true, false, false),
        ("Aim down the sights", true, false, false),
        ("Automatic low ready: 4 seconds", false, true, false),
    ]);
    let both_offered = [on_row(&bare, 0, Key::Activate), on_row(&bare, 0, Key::Left)].concat();
    let still = on_row(&bare, 6, Key::Activate);
    let hilts = [
        on_row(&bare, 4, Key::Activate),
        on_row(&bare, 4, Key::Left),
        on_row(&bare, 5, Key::Activate),
    ]
    .concat();
    let told = [
        begins(&bare, 6, strings::NEEDS_MOVIE_DUELS),
        begins(&bare, 4, strings::MOVIE_DUELS_HILTS),
        begins(&bare, 5, strings::MOVIE_DUELS_HILTS),
        says(&bare, 1, strings::DUEL_BARS_HELP),
        says(&with, 4, strings::HILT_HELP),
        says(&with, 6, strings::STANCE_SETS_HELP),
    ];
    let rules_help = help(&with, 0).map_or(String::new(), |text| {
        String::from_utf8_lossy(&text).into_owned()
    });
    let rules_told =
        rules_help.contains("\n\nAdvanced: Hold ") && !rules_help.contains("Movie Duels");
    // The rules' row by the session that runs: none (the main menu), MDA,
    // or JA's, with JA's rules saved and Movie Duels installed. Each gives
    // the row's words and whether it is greyed, what Activate and Left set,
    // and whether the description first says that the rules are fixed and
    // then still gives the rules' own description.
    let in_session = [
        (
            None,
            "Combat rules: Jedi Academy",
            false,
            vec![(RULES, "advanced"); 2],
            false,
        ),
        (
            Some("advanced"),
            "Combat rules: Advanced",
            true,
            vec![],
            true,
        ),
        (Some("ja"), "Combat rules: Jedi Academy", true, vec![], true),
    ];
    let sessions: Vec<String> = in_session
        .into_iter()
        .filter_map(|(running, words, greyed, sets, fixed)| {
            let vm = ViewModel {
                session_rules: running.map(str::to_string),
                ..with.clone()
            };
            let page = opened("options_sabers", &mut layouts(), &vm);
            let row = shown(&page, &vm).into_iter().next();
            let stepped = [on_row(&vm, 0, Key::Activate), on_row(&vm, 0, Key::Left)].concat();
            let note = strings::bytes(strings::SABER_RULES_FIXED);
            let told = help(&vm, 0).is_some_and(|text| {
                text.starts_with(&note) == fixed && text.len() > note.len() + 2
            });
            let right = row
                .as_ref()
                .is_some_and(|(shown, _, _, grey)| shown == words && *grey == greyed)
                && stepped == set(&sets)
                && told;
            (!right).then(|| format!("{running:?}: {row:?}, set {stepped:?}, told {told}"))
        })
        .collect();
    let saber = check("saber_options", {
        expect(
            &format!("the page's title is its own: {title:?}"),
            title.as_deref() == Some(strings::SABER_OPTIONS),
        )
        .and_then(|()| {
            expect(
                &format!("the fifteen rows with Movie Duels: {shown_with:?}"),
                shown_with == rows_with,
            )
        })
        .and_then(|()| {
            expect(
                &format!("only the two damage rows have arrows: {arrows:?}"),
                arrows == [[false; 7].as_slice(), &[true; 2], &[false; 6]].concat(),
            )
        })
        .and_then(|()| {
            expect(
                &format!("each row activated sets its setting: {activated:?}"),
                activated == wanted,
            )
        })
        .and_then(|()| {
            expect(
                &format!(
                    "Left steps the rules and the hilt back and wraps, and the party's \
                     damage down: {back:?}"
                ),
                back == set(&[
                    (RULES, "advanced"),
                    (HILT, "darksaber_reb"),
                    (DAMAGE_PARTY, "90"),
                ]),
            )
        })
        .and_then(|()| {
            expect(
                &format!("Default puts the page back: {reset:?}"),
                reset == [Intent::Setting("reset".into(), "options_sabers".into())],
            )
        })
        .and_then(|()| {
            expect(
                &format!("without Movie Duels only the stances are greyed: {shown_bare:?}"),
                shown_bare == rows_bare,
            )
        })
        .and_then(|()| {
            expect(
                &format!("both rules are offered without Movie Duels: {both_offered:?}"),
                both_offered == set(&[(RULES, "ja"), (RULES, "ja")]),
            )
        })
        .and_then(|()| {
            expect(
                &format!("the greyed stances row sets nothing: {still:?}"),
                still.is_empty(),
            )
        })
        .and_then(|()| {
            expect(
                &format!("the rules' help never names Movie Duels: {rules_help:?}"),
                rules_told,
            )
        })
        .and_then(|()| {
            expect(
                &format!("the hilts step among KOTOR's and Jedi Academy's: {hilts:?}"),
                hilts == set(&[(HILT, "single_1"), (HILT, "single_1"), (STAFF, "")]),
            )
        })
        .and_then(|()| {
            expect(
                &format!("the descriptions say what needs Movie Duels: {told:?}"),
                told == [true; 6],
            )
        })
        .and_then(|()| {
            expect(
                &format!("a running session keeps its rules: {sessions:?}"),
                sessions.is_empty(),
            )
        })
        .map(|()| {
            "title, seven rows, activate, Left, default; greyed and told why without Movie Duels and while a session runs"
                .into()
        })
    });
    vec![saber]
}

/// A page built as a list (`kjk_game::screens::options::sample_list`) with one row of
/// each kind. A check box row named by KOTOR 2's talk table has its box. A
/// stepped row named by the talk table shows its value at its right end and
/// has no box. A row that opens a page has no box. Activating the stepped
/// row steps it on, and Left steps it back. Left on the open row does
/// nothing, and activating it opens its page.
pub(super) fn option_list_rows() -> Vec<Check> {
    use crate::draw::SmallFonts;
    use crate::feedback::CHOICES;
    let mut assets = Fake::new();
    assets.layouts.insert("optfeedback", option_list_layout());
    assets.layouts.insert("optsound", root(640, 480, vec![]));
    let vm = ViewModel::default();
    let mut page = Stack::new(|name, vm| match name {
        "sample" => Some(crate::screens::options::sample_list(vm)),
        _ => crate::screens::open(name, vm),
    });
    page.open("sample", &vm);
    page.step(&mut assets, &vm, &keys(&[]));
    let shown: Vec<_> = option_rows(&page, &vm)
        .iter()
        .map(|row| {
            (
                row.told,
                String::from_utf8_lossy(&row.text).into_owned(),
                row.value
                    .as_ref()
                    .map(|value| String::from_utf8_lossy(value).into_owned()),
                row.checked,
                row.look.unmarked,
            )
        })
        .collect();
    let rows = [
        (Some(CHOICES[1].name), String::new(), None, true, false),
        (
            Some(CHOICES[3].name),
            String::new(),
            Some(crate::strings::TEXT_SIZE_AUTO.to_string()),
            false,
            true,
        ),
        (None, crate::strings::CAMERA.to_string(), None, false, true),
    ];
    page.step(&mut assets, &vm, &keys(&[Key::Down]));
    let on = settings_of(&page.step(&mut assets, &vm, &keys(&[Key::Activate])).intents);
    let back = settings_of(&page.step(&mut assets, &vm, &keys(&[Key::Left])).intents);
    page.step(&mut assets, &vm, &keys(&[Key::Down]));
    let left_on_open = page.step(&mut assets, &vm, &keys(&[Key::Left])).intents;
    page.step(&mut assets, &vm, &keys(&[Key::Activate]));
    let reached = page.top().map(|screen| screen.0);
    let set = |value: &str| vec![(SmallFonts::SETTING.to_string(), value.to_string())];
    vec![check("option_list_rows", {
        expect(
            &format!("a check box, a stepped row and an open row: {shown:?}"),
            shown == rows,
        )
        .and_then(|()| {
            expect(
                &format!("activating steps on and Left steps back: {on:?}, {back:?}"),
                on == set("small") && back == set("large"),
            )
        })
        .and_then(|()| {
            expect(
                &format!("Left on the open row does nothing: {left_on_open:?}"),
                left_on_open.is_empty(),
            )
        })
        .and_then(|()| {
            expect(
                &format!("activating the open row opens its page: {reached:?}"),
                reached == Some("options_sound"),
            )
        })
        .map(|()| "check box, stepped, open; activate, Left, open".into())
    })]
}

/// KOTOR 2's Feedback page (`optfeedback`): its eight check boxes in
/// KOTOR 2's order with KOTOR 2's words, ticked as KOTOR 2's defaults when
/// nothing is set, and only Subtitles greyed. The description box tells the
/// row the cursor comes to. Activating a row turns its option over, and a
/// greyed row does nothing. Default asks for the page's defaults. The rows
/// are as tall as the layout's row times the text size.
pub(super) fn feedback_options() -> Vec<Check> {
    use crate::feedback::{CHOICES, STATUS_SUMMARY};
    let layout = option_list_layout();
    let mut assets = Fake::new();
    assets.layouts.insert("optfeedback", layout.clone());
    // The first row's help is too long for its box.
    assets.texts.insert(CHOICES[0].help, b"help\n".repeat(60));
    let vm = ViewModel::default();
    let mut page = opened(crate::feedback::PAGE, &mut assets, &vm);
    let x_key = UiInput {
        raw: vec!["KeyX".into()],
        ..keys(&[])
    };
    let rows = option_rows(&page, &vm);
    let shown: Vec<_> = rows
        .iter()
        .map(|row| (row.told, row.checked, row.look.greyed))
        .collect();
    let kotor2: Vec<_> = CHOICES
        .iter()
        .map(|choice| {
            (
                Some(choice.name),
                choice.default,
                choice.key.ends_with("subtitles"),
            )
        })
        .collect();
    let described = |page: &Stack| page.state_of("LB_DESC", &vm).and_then(|state| state.strref);
    let first_help = described(&page);
    // The right stick scrolls the help, not the overflowing list.
    page.step(&mut assets, &vm, &keys(&[Key::ScrollDown]));
    let help_top = page.list_offset("LB_DESC");
    let list_top = page.list_at("LB_OPTIONS").map(|(first, _)| first);
    // Down to Subtitles, greyed: activating it or pressing X raises nothing.
    for _ in 0..2 {
        page.step(&mut assets, &vm, &keys(&[Key::Down]));
    }
    let mut greyed = page.step(&mut assets, &vm, &keys(&[Key::Activate])).intents;
    greyed.extend(page.step(&mut assets, &vm, &x_key).intents);
    // Down to Status Summary: its help, X turns it off, and so does
    // activating it.
    for _ in 0..3 {
        page.step(&mut assets, &vm, &keys(&[Key::Down]));
    }
    let summary_help = described(&page);
    let crossed = page.step(&mut assets, &vm, &x_key).intents;
    let toggled = page.step(&mut assets, &vm, &keys(&[Key::Activate])).intents;
    let reset = press(&mut page, &mut assets, &vm, "BTN_DEFAULT");
    // The row's height at the text size of a window 2560 pixels wide.
    let mut tall = Fake::new();
    tall.scales = (1.5, 1.0);
    let mut grown = layout;
    let mut screen =
        crate::screens::options::page(crate::feedback::PAGE, &vm).expect("the Feedback page opens");
    screen.fit_read(&mut grown, &mut tall, crate::skin::Source::Skin);
    let height = grown
        .find("LB_OPTIONS")
        .and_then(|list| list.proto.as_ref())
        .map(|proto| proto.extent.height);
    let setting = |key: &str, value: &str| Intent::Setting(key.into(), value.into());
    vec![check("feedback_options", {
        expect(
            &format!("KOTOR 2's eight rows, its defaults, Subtitles greyed: {shown:?}"),
            shown == kotor2,
        )
        .and_then(|()| {
            expect(
                &format!("the first row's help shows as the page opens: {first_help:?}"),
                first_help == Some(CHOICES[0].help),
            )
        })
        .and_then(|()| {
            expect(
                &format!("the stick scrolls the help: help {help_top:?}, list {list_top:?}"),
                help_top.is_some_and(|offset| offset > 0)
                    && list_top.is_none_or(|first| first == 0),
            )
        })
        .and_then(|()| {
            expect(
                &format!("a greyed row does nothing: {greyed:?}"),
                !greyed
                    .iter()
                    .any(|intent| matches!(intent, Intent::Setting(..))),
            )
        })
        .and_then(|()| {
            expect(
                &format!("the cursor's row is described: {summary_help:?}"),
                summary_help == Some(CHOICES[5].help),
            )
        })
        .and_then(|()| {
            expect(
                &format!("X and activating turn Status Summary off: {crossed:?}, {toggled:?}"),
                [&crossed, &toggled]
                    .iter()
                    .all(|intents| intents.contains(&setting(STATUS_SUMMARY, "false"))),
            )
        })
        .and_then(|()| {
            expect(
                &format!("Default puts the page back: {reset:?}"),
                reset == [setting("reset", crate::feedback::PAGE)],
            )
        })
        .and_then(|()| {
            expect(
                &format!("rows 1.5 times as tall at 2560 pixels wide: {height:?}"),
                height == Some(64),
            )
        })
        .map(|()| "rows, defaults, greyed, help, stick, X, toggle, default, row height".into())
    })]
}

pub(super) fn pages() -> Vec<Check> {
    use crate::vm::{CharacterView, Entry};
    let mut assets = Fake::new();
    let label = |tag: &str| Control {
        kind: Kind::Label,
        ..button(tag, [0, 0, 10, 10], b"")
    };
    let list = |tag: &str| Control {
        kind: Kind::ListBox,
        proto: Some(Box::new(button("PROTOITEM", [0, 0, 100, 20], b""))),
        ..button(tag, [0, 0, 100, 200], b"")
    };
    let mut top = bar();
    top.controls.push(Control {
        kind: Kind::Progress,
        ..label("PB_VIT1")
    });
    assets.layouts.insert("top", top);
    assets
        .layouts
        .insert("equip", root(640, 480, vec![label("LBL_INV_WEAP_R")]));
    assets
        .layouts
        .insert("inventory", root(640, 480, vec![list("LB_ITEMS")]));
    assets.layouts.insert(
        "character",
        root(640, 480, vec![label("LBL_STR"), label("LBL_STR_MOD")]),
    );
    assets.layouts.insert(
        "abilities",
        root(
            640,
            480,
            vec![list("LB_ABILITY"), linked("BTN_POWERS", 3, 400, -1, -1)],
        ),
    );
    assets
        .layouts
        .insert("messages", root(640, 480, vec![list("LB_MESSAGES")]));
    let named = |name: &str| Entry {
        name: name.as_bytes().to_vec(),
        ..Entry::default()
    };
    let vm = ViewModel {
        character: Some(CharacterView {
            hp: (7, 12),
            abilities: [14, 10, 10, 10, 10, 10],
            weapons: [
                Some(Entry {
                    icon: Some("iw_blstrpstl_001".into()),
                    ..named("Blaster pistol")
                }),
                None,
            ],
            owned: ["Medpac", "Stim"]
                .into_iter()
                .map(|name| crate::vm::Owned {
                    entry: named(name),
                    ..crate::vm::Owned::default()
                })
                .collect(),
            skills: vec![named("Repair")],
            powers: vec![named("Push"), named("Heal"), named("Stun")],
            ..CharacterView::default()
        }),
        feedback: vec!["one".into(), "two".into()],
        ..ViewModel::default()
    };
    let rows_of = |stack: &Stack, tag: &str| {
        stack
            .state_of(tag, &vm)
            .and_then(|state| state.list)
            .map_or(0, |list| list.rows.len())
    };
    let words = |stack: &Stack, tag: &str| {
        stack
            .text_of(tag, &vm)
            .map(|text| String::from_utf8_lossy(&text).into_owned())
    };
    let equip = opened("equip", &mut assets, &vm);
    let weapon = equip
        .state_of("LBL_INV_WEAP_R", &vm)
        .and_then(|state| state.fill);
    let vitality = equip.state_of("PB_VIT1", &vm).and_then(|state| state.value);
    let inventory = opened("inventory", &mut assets, &vm);
    let character = opened("character", &mut assets, &vm);
    let (strength, modifier) = (
        words(&character, "LBL_STR"),
        words(&character, "LBL_STR_MOD"),
    );
    let mut abilities = opened("abilities", &mut assets, &vm);
    let skills = rows_of(&abilities, "LB_ABILITY");
    press(&mut abilities, &mut assets, &vm, "BTN_POWERS");
    let powers = rows_of(&abilities, "LB_ABILITY");
    let messages = opened("messages", &mut assets, &vm);
    vec![check("pages_show_the_character", {
        expect(
            &format!("the right hand's icon: {weapon:?}"),
            weapon.as_deref() == Some("iw_blstrpstl_001"),
        )
        .and_then(|()| {
            expect(
                &format!("the bar's vitality {vitality:?}"),
                vitality.is_some_and(|share| (share - 7.0 / 12.0).abs() < 1e-6),
            )
        })
        .and_then(|()| expect("two items carried", rows_of(&inventory, "LB_ITEMS") == 2))
        .and_then(|()| {
            expect(
                &format!("strength and its modifier: {strength:?} {modifier:?}"),
                strength.as_deref() == Some("14") && modifier.as_deref() == Some("+2"),
            )
        })
        .and_then(|()| {
            expect(
                &format!("skills {skills}, then powers {powers}"),
                skills == 1 && powers == 3,
            )
        })
        .and_then(|()| expect("the feedback log", rows_of(&messages, "LB_MESSAGES") == 2))
        .map(|()| "equip, inventory, character, abilities, messages".into())
    })]
}

/// A character's own skill ranks and scores kept apart from what items,
/// effects and feats add, as KOTOR 2's character screens show them. The
/// character has 2 Computer Use ranks of its own and a total of 6, and 1
/// Demolitions rank with a total of 0. The skills page shows Computer Use's
/// rank 2, its bonus +4 in the bonus gold and its total 6, and Demolitions'
/// bonus −1 in red. Its rows are named by KOTOR 2's own lines "Skill Rank",
/// "Bonus" and "Total Rank", not by the layout's stand-in words. The
/// character page shows a Strength its items raise from 14 to 16 in gold,
/// and an unmoved Dexterity in the plain green.
pub(super) fn skill_bonuses() -> Vec<Check> {
    use crate::paint::bonus_colour;
    use crate::vm::{CharacterView, Entry};
    let mut assets = Fake::new();
    let label = |tag: &str| Control {
        kind: Kind::Label,
        ..button(tag, [0, 0, 10, 10], b"")
    };
    let mut list = button("LB_ABILITY", [0, 0, 100, 200], b"");
    list.kind = Kind::ListBox;
    list.proto = Some(Box::new(button("PROTOITEM", [0, 0, 100, 20], b"")));
    let values = ["LBL_RANKVAL", "LBL_BONUSVAL", "LBL_TOTALVAL"];
    let names = ["LBL_SKILLRANK", "LBL_BONUS", "LBL_TOTAL"];
    let mut controls = vec![list];
    controls.extend(values.map(label));
    controls.extend(names.map(label));
    assets.layouts.insert("abilities", root(640, 480, controls));
    let scores = ["LBL_STR", "LBL_STR_MOD", "LBL_DEX"];
    assets
        .layouts
        .insert("character", root(640, 480, scores.map(label).to_vec()));
    let named = |name: &str| Entry {
        name: name.as_bytes().to_vec(),
        ..Entry::default()
    };
    let vm = ViewModel {
        character: Some(CharacterView {
            abilities: [16, 12, 10, 10, 10, 10],
            own_abilities: [14, 12, 10, 10, 10, 10],
            skills: vec![named("Computer Use"), named("Demolitions")],
            own_skills: [2, 1, 0, 0, 0, 0, 0, 0],
            skill_totals: [6, 0, 0, 0, 0, 0, 0, 0],
            ..CharacterView::default()
        }),
        ..ViewModel::default()
    };
    let shown = |stack: &Stack, tag: &str| {
        let state = stack.state_of(tag, &vm);
        let tint = state.as_ref().and_then(|state| state.tint);
        let text = state.and_then(|state| state.text).unwrap_or(Vec::new());
        (String::from_utf8_lossy(&text).into_owned(), tint)
    };
    let mut skills = opened("abilities", &mut assets, &vm);
    press(&mut skills, &mut assets, &vm, "LB_ABILITY");
    let first = values.map(|tag| shown(&skills, tag));
    let row_names = names.map(|tag| {
        let state = skills.state_of(tag, &vm);
        state.and_then(|state| state.strref.filter(|_| state.skin_strref))
    });
    skills.step(&mut assets, &vm, &keys(&[Key::Down]));
    let second = shown(&skills, "LBL_BONUSVAL");
    let character = opened("character", &mut assets, &vm);
    let page = scores.map(|tag| shown(&character, tag));
    let gold = Some(bonus_colour(1));
    let expected_first = [
        ("2".to_string(), None),
        ("+4".to_string(), gold),
        ("6".to_string(), None),
    ];
    let expected_page = [
        ("16".to_string(), gold),
        ("+3".to_string(), gold),
        ("12".to_string(), Some(bonus_colour(0))),
    ];
    vec![check(
        "skill_bonuses",
        expect(
            &format!(
                "Computer Use {first:?}, rows named {row_names:?}, Demolitions' bonus {second:?}, \
                 scores {page:?}"
            ),
            first == expected_first
                && row_names == [1579, 32129, 41904].map(Some)
                && second == ("-1".to_string(), Some(bonus_colour(-1)))
                && page == expected_page,
        )
        .map(|()| "rank, bonus and total; scores coloured by their bonus".into()),
    )]
}

/// Page `page` (`buttons` and the list `LB_ITEMS`) opened on the host
/// looking at Trask, the second member, dressed (`dresses`) or played by
/// another seat, carrying `owned`: what pressing `tags` raises, and whether
/// `watched` is greyed.
fn on_trask(
    page: &'static str,
    buttons: &[&str],
    owned: crate::vm::Owned,
    dresses: bool,
    tags: &[&str],
    watched: &str,
) -> (Vec<Intent>, bool) {
    let (mut assets, vm) = trask_page(page, buttons, vec![owned], dresses);
    let mut stack = opened(page, &mut assets, &vm);
    let pressed = tags
        .iter()
        .flat_map(|tag| press(&mut stack, &mut assets, &vm, tag))
        .collect();
    let greyed = stack
        .state_of(watched, &vm)
        .is_some_and(|state| state.disabled);
    (pressed, greyed)
}

/// `on_trask`'s page and view: the layout (`buttons`, the list `LB_ITEMS`)
/// and Trask, the second member, carrying `owned`.
fn trask_page(
    page: &'static str,
    buttons: &[&str],
    owned: Vec<crate::vm::Owned>,
    dresses: bool,
) -> (Fake, ViewModel) {
    use crate::vm::{CharacterView, MemberView};
    let mut assets = Fake::new();
    assets.layouts.insert("top", bar());
    let mut controls: Vec<Control> = buttons
        .iter()
        .enumerate()
        .map(|(at, tag)| button(tag, [0, 60 * at as i32, 10, 10], b""))
        .collect();
    controls.push(Control {
        kind: Kind::ListBox,
        proto: Some(Box::new(button("PROTOITEM", [0, 0, 100, 20], b""))),
        ..button("LB_ITEMS", [100, 0, 100, 200], b"")
    });
    assets.layouts.insert(page, root(640, 480, controls));
    let vm = ViewModel {
        character: Some(CharacterView {
            id: 7,
            owned: owned.into(),
            ..CharacterView::default()
        }),
        party: vec![
            MemberView {
                dresses: true,
                ..MemberView::default()
            },
            MemberView {
                dresses,
                ..MemberView::default()
            },
        ],
        viewed: 1,
        ..ViewModel::default()
    };
    (assets, vm)
}

/// An item Trask may carry: object `item`, worn in `slots`, usable on
/// oneself or not.
fn trask_owns(item: u32, name: &[u8], slots: u32, usable: bool) -> crate::vm::Owned {
    crate::vm::Owned {
        item,
        slots,
        usable,
        entry: crate::vm::Entry {
            name: name.to_vec(),
            ..crate::vm::Entry::default()
        },
        ..crate::vm::Owned::default()
    }
}

/// The equip page dressing another party member (I30 P14): the member the
/// bar's portraits bring up (`viewed`) is dressed when the bar marks it
/// (`MemberView::dresses`, the host's companions nobody plays), and Equip
/// names it; one another seat plays is shown, its Equip greyed.
pub(super) fn equip_dresses_members() -> Vec<Check> {
    use crate::intent::GameAction;
    let robe = trask_owns(31, b"Robe", 1 << 1, false);
    let raised = |dresses: bool| {
        on_trask(
            "equip",
            &["BTN_INV_BODY", "BTN_EQUIP"],
            robe.clone(),
            dresses,
            &["BTN_INV_BODY", "LB_ITEMS", "BTN_EQUIP"],
            "BTN_EQUIP",
        )
    };
    let wanted = Intent::Game(GameAction::Equip {
        who: 7,
        item: 31,
        slot: 1,
    });
    let (dressed, _) = raised(true);
    let (played, greyed) = raised(false);
    vec![check("equip_dresses_members", {
        expect(&format!("raised {dressed:?}"), dressed.contains(&wanted))
            .and_then(|()| {
                expect(
                    &format!("one another seat plays: Equip greyed ({greyed}), {played:?}"),
                    greyed && !played.contains(&wanted),
                )
            })
            .map(|()| "the host equips a companion nobody plays, not one played".into())
    })]
}

/// A body slot's list as both games' equip screens fill it
/// (`CSWGuiInGameEquip`): "None" and what is worn, marked equipped, first;
/// an item for another race (a droid's plating on Trask) left out, one he
/// may not wear (armour without its proficiency) listed in red with why
/// over its description, one he may wear as any row. With KOTOR 2's
/// feedback option "Hide Unequippable" on, the armour is left out.
pub(super) fn equip_lists_as_kotor() -> Vec<Check> {
    use crate::vm::Owned;
    let body = 1 << 1;
    let robe = trask_owns(31, b"Robe", body, false);
    let plating = Owned {
        unfit: true,
        ..trask_owns(32, b"Plating", body, false)
    };
    let armour = Owned {
        refused: Some(b"Feat Required: Armor Proficiency: Heavy".to_vec()),
        ..trask_owns(33, b"Armour", body, false)
    };
    let (mut assets, mut vm) = trask_page(
        "equip",
        &["BTN_INV_BODY", "LB_DESC"],
        vec![armour, plating, robe],
        true,
    );
    if let Some(me) = vm.character.as_mut() {
        me.worn = vec![(1, trask_owns(30, b"Jacket", body, false))];
    }
    let mut stack = opened("equip", &mut assets, &vm);
    press(&mut stack, &mut assets, &vm, "BTN_INV_BODY");
    // Over to the list (on its first row), down to the armour's (after
    // "None" and the jacket).
    for _ in 0..4 {
        if stack.focused() == Some("LB_ITEMS") {
            break;
        }
        stack.step(&mut assets, &vm, &keys(&[Key::Down]));
    }
    for _ in 0..2 {
        stack.step(&mut assets, &vm, &keys(&[Key::Down]));
    }
    let rows_with = |vm: &ViewModel| -> Vec<(String, bool)> {
        stack
            .state_of("LB_ITEMS", vm)
            .and_then(|state| state.list)
            .map_or(Vec::new(), |list| {
                list.rows
                    .iter()
                    .map(|row| {
                        (
                            String::from_utf8_lossy(&row.text).into_owned(),
                            row.look.refused,
                        )
                    })
                    .collect()
            })
    };
    let rows = rows_with(&vm);
    let wanted = [
        ("None", false),
        ("Jacket\n(Equipped)", false),
        ("Armour", true),
        ("Robe", false),
    ]
    .map(|(name, red)| (name.to_string(), red));
    // KOTOR 2's feedback option "Hide Unequippable" leaves the armour out.
    let mut hiding = vm.clone();
    hiding
        .settings
        .insert(crate::feedback::HIDE_UNEQUIPPABLE.into(), "true".into());
    let hidden = rows_with(&hiding);
    let unhidden: Vec<_> = wanted.iter().filter(|(_, red)| !red).cloned().collect();
    // The armour's description: its refusal first, in red.
    let told = stack
        .state_of("LB_DESC", &vm)
        .and_then(|state| state.list)
        .and_then(|list| list.rows.first().cloned())
        .map(|row| {
            (
                String::from_utf8_lossy(&row.text).into_owned(),
                row.look.refused,
            )
        });
    vec![check("equip_lists_as_kotor", {
        expect(&format!("rows {rows:?}"), rows == wanted)
            .and_then(|()| {
                expect(
                    &format!("with Hide Unequippable on: {hidden:?}"),
                    hidden == unhidden,
                )
            })
            .and_then(|()| {
                expect(
                    &format!("description's first row {told:?}"),
                    told.as_ref().is_some_and(|(text, red)| {
                        *red && text.starts_with("Feat Required: Armor Proficiency: Heavy")
                    }),
                )
            })
            .map(|()| {
                "the worn item marked, another race's left out, a refused one in red or hidden, why told"
                    .into()
            })
    })]
}

/// An off hand's list (K1's pairing, `Owned::unpaired`): a weapon that does
/// not go with the main hand's is red, and its description says why, so
/// it is not taken for a proficiency missing (Discord, 2026-11-08: a
/// soldier's short sword red in the left hand, the right hand empty).
pub(super) fn equip_tells_off_hand() -> Vec<Check> {
    use crate::vm::Owned;
    let hands = 1 << 4 | 1 << 5;
    let sword = Owned {
        unpaired: [true, false],
        ..trask_owns(40, b"Short Sword", hands, false)
    };
    // The left hand's list and its description's first row, with `right`
    // worn in the right hand.
    let shown = |right: Option<Owned>| {
        let (mut assets, mut vm) = trask_page(
            "equip",
            &["BTN_INV_WEAP_L", "LB_DESC"],
            vec![sword.clone()],
            true,
        );
        if let Some(me) = vm.character.as_mut() {
            me.worn = right.into_iter().map(|owned| (4, owned)).collect();
        }
        let mut stack = opened("equip", &mut assets, &vm);
        press(&mut stack, &mut assets, &vm, "BTN_INV_WEAP_L");
        let red = stack
            .state_of("LB_ITEMS", &vm)
            .and_then(|state| state.list)
            .is_some_and(|list| list.rows.iter().any(|row| row.look.refused));
        let told = stack
            .state_of("LB_DESC", &vm)
            .and_then(|state| state.list)
            .and_then(|list| list.rows.first().cloned())
            .filter(|row| row.look.refused)
            .map(|row| String::from_utf8_lossy(&row.text).into_owned());
        (red, told)
    };
    let rifle = trask_owns(41, b"Blaster Rifle", 1 << 4, false);
    let cases = [
        (None, "Off hand: equip a weapon in the right hand first"),
        (
            Some(rifle),
            "Off hand: only a one-handed weapon of the right hand's kind",
        ),
    ];
    vec![check("equip_tells_off_hand", {
        cases
            .into_iter()
            .try_for_each(|(right, wanted)| {
                let (red, told) = shown(right);
                expect(
                    &format!("red {red}, told {told:?}, wanted {wanted:?}"),
                    red && told.is_some_and(|told| told.starts_with(wanted)),
                )
            })
            .map(|()| "an off hand's unpaired weapon red, and why told for both kinds".into())
    })]
}

/// The head slot's eye: kjk's own button in its top right corner, shown
/// only while something is worn there; open while the headgear shows,
/// struck through while hidden, and a press flips the member's setting.
pub(super) fn equip_headgear_eye() -> Vec<Check> {
    const SETTING: &str = "headgear.hidden.seat0";
    const EYE: &str = "BTN_HEADGEAR";
    let (mut assets, mut vm) = trask_page("equip", &["BTN_INV_HEAD"], Vec::new(), true);
    let mask = trask_owns(40, b"Mask", 1, false);
    if let Some(me) = vm.character.as_mut() {
        me.headgear_setting = Some(SETTING.into());
        me.worn = vec![(0, mask)];
    }
    let mut stack = opened("equip", &mut assets, &vm);
    let drawn = |stack: &Stack, vm: &ViewModel| {
        stack
            .state_of(EYE, vm)
            .and_then(|state| (!state.hidden).then_some(state.fill?))
    };
    let mut seen = Vec::new();
    let mut told = Vec::new();
    for hidden in [false, true] {
        vm.settings.insert(SETTING.into(), hidden.to_string());
        seen.push(drawn(&stack, &vm));
        told.push(press(&mut stack, &mut assets, &vm, EYE));
    }
    let flips = told.iter().zip([true, false]).all(|(raised, wanted)| {
        raised.contains(&Intent::Setting(SETTING.into(), wanted.to_string()))
    });
    let corner = (stack.extent_of("BTN_INV_HEAD"))
        .zip(stack.extent_of(EYE))
        .is_some_and(|(slot, eye)| {
            eye.left + eye.width == slot.left + slot.width
                && eye.top == slot.top
                && eye.width < slot.width
        });
    if let Some(me) = vm.character.as_mut() {
        me.worn.clear();
    }
    let bare = drawn(&stack, &vm);
    let wanted = [Some("kjkeye_shown".into()), Some("kjkeye_hidden".into())];
    vec![check("equip_headgear_eye", {
        expect(&format!("icons {seen:?}"), seen == wanted)
            .and_then(|()| expect(&format!("presses raised {told:?}"), flips))
            .and_then(|()| expect("the eye in the head slot's top right corner", corner))
            .and_then(|()| expect(&format!("with nothing worn {bare:?}"), bare.is_none()))
            .map(|()| "the eye shows over worn headgear and flips its setting".into())
    })]
}

/// The character page's Stance: kjk's own button beside Close. It shares
/// the row to the member's view's right edge with AI Style
/// (`character_ai_style`). It shows the set the member stands in or
/// waits for, and "Default" while it stands in none. Under MDA in a level
/// with stance sets, a press steps the member's saved pick on (its row's,
/// then each skeleton, back to its row's). Under JA's rules, or under MDA
/// without sets, it is greyed and a press does nothing. It is hidden for a
/// member this player may not pick for.
pub(super) fn character_stance() -> Vec<Check> {
    use crate::vm::CharacterView;
    const SETTING: &str = "saber.stance.seat0";
    const STANCE: &str = "BTN_STANCE";
    let mut assets = Fake::new();
    assets.layouts.insert("top", bar());
    let controls = vec![
        button("BTN_EXIT", [75, 516, 120, 28], b"Close"),
        button("LBL_3DCHAR", [84, 134, 310, 360], b""),
    ];
    assets.layouts.insert("character", root(800, 600, controls));
    let offered = [
        ("_humanoid_kotor", "KOTOR Jedi"),
        ("_humanoid_obi", "Obi-Wan"),
    ]
    .map(|(folder, name)| (folder.to_string(), name.to_string()))
    .to_vec();
    let vm_of = |rules: &str, sets: bool, saved: &str, stands: Option<&str>| ViewModel {
        character: Some(CharacterView {
            stance_setting: Some(SETTING.into()),
            stance: stands.map(str::to_string),
            ..CharacterView::default()
        }),
        stances: if sets { offered.clone() } else { Vec::new() },
        session_rules: Some(rules.to_string()),
        settings: [(SETTING.to_string(), saved.to_string())].into(),
        ..ViewModel::default()
    };
    let mut stack = opened("character", &mut assets, &vm_of("advanced", true, "", None));
    let shown = |stack: &Stack, vm: &ViewModel| {
        stack.state_of(STANCE, vm).map(|state| {
            let words = String::from_utf8_lossy(&state.text.unwrap_or(Vec::new())).into_owned();
            (words, state.look.greyed, state.hidden)
        })
    };
    // The session's rules, whether the level has sets, the saved pick and
    // the set stood in; then the words, whether greyed, and the pick a
    // press saves.
    let table = [
        (
            "advanced",
            true,
            "",
            Some("KOTOR Jedi"),
            "KOTOR Jedi",
            false,
            Some("_humanoid_kotor"),
        ),
        (
            "advanced",
            true,
            "_humanoid_kotor",
            Some("KOTOR Jedi"),
            "KOTOR Jedi",
            false,
            Some("_humanoid_obi"),
        ),
        (
            "advanced",
            true,
            "_humanoid_obi",
            Some("Obi-Wan"),
            "Obi-Wan",
            false,
            Some(""),
        ),
        ("ja", true, "_humanoid_obi", None, "Default", true, None),
        (
            "advanced",
            false,
            "_humanoid_obi",
            None,
            "Default",
            true,
            None,
        ),
    ];
    let mut wrong = Vec::new();
    for (rules, sets, saved, stands, words, greyed, next) in table {
        let vm = vm_of(rules, sets, saved, stands);
        let found = (
            shown(&stack, &vm),
            press(&mut stack, &mut assets, &vm, STANCE),
        );
        let wanted = (
            Some((format!("Stance: {words}"), greyed, false)),
            next.map_or_else(Vec::new, |next| {
                vec![Intent::Setting(SETTING.into(), next.into())]
            }),
        );
        if found != wanted {
            wrong.push(format!("{rules}, sets {sets}, saved {saved:?}: {found:?}"));
        }
    }
    let mut vm = vm_of("advanced", true, "", None);
    if let Some(me) = vm.character.as_mut() {
        me.stance_setting = None;
    }
    let unkept = shown(&stack, &vm).is_some_and(|(_, _, hidden)| hidden);
    let beside = (stack.extent_of("BTN_EXIT"))
        .zip(stack.extent_of(STANCE))
        .is_some_and(|(close, stance)| {
            stance.top == close.top
                && stance.left > close.left + close.width
                && stance.left + stance.width == 84 + 310
        });
    vec![check("character_stance", {
        expect(&format!("shown and stepped {wrong:?}"), wrong.is_empty())
            .and_then(|()| expect("hidden for a member not kept", unkept))
            .and_then(|()| {
                expect(
                    "beside Close, to the member's view's edge (no AI Style beside it)",
                    beside,
                )
            })
            .map(|()| {
                "the set a member stands in shown, its pick stepped under MDA with sets, greyed otherwise".into()
            })
    })]
}

/// The character page turns its member's figure:
/// - It starts facing the camera.
/// - The right stick pushed right for a quarter second turns it an eighth
///   of a turn (half a turn a second), and pushed left turns it back.
/// - A press on the figure's view, then the pointer moved 60 pixels right
///   with the button held, turns it by 60 times `DRAG_TURN`, a whole turn
///   to 480 pixels. Let go, the pointer moving turns it no more.
/// - Only a move over the view turns it: dragged out over the stats it
///   stops, and brought back in, still held, it goes on with no jump.
/// - A press off the view (on the stats) and a drag turn nothing.
/// - Another member shown starts facing the camera, and so does the first
///   shown again, though only the other was shown and not turned.
pub(super) fn character_turn() -> Vec<Check> {
    use crate::vm::CharacterView;
    use std::f32::consts::TAU;
    let mut assets = Fake::new();
    assets.layouts.insert("top", bar());
    let controls = vec![
        button("BTN_EXIT", [75, 516, 120, 28], b"Close"),
        button("LBL_3DCHAR", [84, 134, 310, 360], b""),
    ];
    assets.layouts.insert("character", root(800, 600, controls));
    let vm = ViewModel {
        character: Some(CharacterView::default()),
        ..ViewModel::default()
    };
    let window = (800.0, 600.0);
    let quiet = UiInput {
        window,
        dt: 0.016,
        ..UiInput::default()
    };
    let mut stack = opened("character", &mut assets, &vm);
    stack.step(&mut assets, &vm, &quiet);
    let turned = |stack: &Stack, vm: &ViewModel| {
        stack
            .state_of("LBL_3DCHAR", vm)
            .and_then(|state| state.scene_turn)
    };
    let near = |found: Option<f32>, wanted: f32| {
        found.is_some_and(|found| {
            let off = (found - wanted.rem_euclid(TAU)).rem_euclid(TAU);
            off.min(TAU - off) < 0.001
        })
    };
    let start = turned(&stack, &vm);
    let stick = |turn: f32| UiInput {
        turn,
        dt: 0.25,
        ..quiet.clone()
    };
    stack.step(&mut assets, &vm, &stick(1.0));
    let right = turned(&stack, &vm);
    stack.step(&mut assets, &vm, &stick(-1.0));
    let back = turned(&stack, &vm);
    // The pointer: in the view's middle, then 60 pixels to its right.
    let point = |at: [f32; 2], click: bool, held: bool| UiInput {
        pointer: Some(at),
        moved: true,
        click,
        held,
        ..quiet.clone()
    };
    let middle = [84.0 + 155.0, 134.0 + 180.0];
    stack.step(&mut assets, &vm, &point(middle, true, true));
    stack.step(
        &mut assets,
        &vm,
        &point([middle[0] + 60.0, middle[1]], false, true),
    );
    let dragged = turned(&stack, &vm);
    stack.step(
        &mut assets,
        &vm,
        &point([middle[0] + 60.0, middle[1]], false, false),
    );
    stack.step(
        &mut assets,
        &vm,
        &point([middle[0] + 200.0, middle[1]], false, false),
    );
    let let_go = turned(&stack, &vm);
    // A press on the stats, right of the view, then a drag.
    stack.step(&mut assets, &vm, &point([600.0, 300.0], true, true));
    stack.step(&mut assets, &vm, &point([700.0, 300.0], false, true));
    stack.step(&mut assets, &vm, &point([700.0, 300.0], false, false));
    let off_view = turned(&stack, &vm);
    // A press on the view, dragged out over the stats: no turn. Brought
    // back in, still held, at 30 pixels right of the middle: no jump. Then
    // 20 pixels more on the view: 20 pixels' turn.
    let at = |dx: f32| [middle[0] + dx, middle[1]];
    stack.step(&mut assets, &vm, &point(middle, true, true));
    stack.step(&mut assets, &vm, &point([600.0, middle[1]], false, true));
    stack.step(&mut assets, &vm, &point([700.0, middle[1]], false, true));
    let dragged_out = turned(&stack, &vm);
    stack.step(&mut assets, &vm, &point(at(30.0), false, true));
    let back_in = turned(&stack, &vm);
    stack.step(&mut assets, &vm, &point(at(50.0), false, true));
    stack.step(&mut assets, &vm, &point(at(50.0), false, false));
    let after_back_in = turned(&stack, &vm);
    let other = ViewModel {
        viewed: 1,
        ..vm.clone()
    };
    let other_start = turned(&stack, &other);
    // The first member, still turned, shown again after the other was
    // shown for a frame and not turned: it faces the camera.
    stack.step(&mut assets, &other, &quiet);
    stack.step(&mut assets, &vm, &quiet);
    let first_again = turned(&stack, &vm);
    stack.step(&mut assets, &other, &stick(1.0));
    let other_right = turned(&stack, &other);
    let drag = 60.0 * TAU / 480.0;
    vec![check("character_turn", {
        expect(
            &format!("start {start:?}, stick right {right:?}, left {back:?}"),
            near(start, 0.0) && near(right, TAU / 8.0) && near(back, 0.0),
        )
        .and_then(|()| {
            expect(
                &format!(
                    "dragged {dragged:?}, after letting go {let_go:?}, off the view {off_view:?}"
                ),
                near(dragged, drag) && near(let_go, drag) && near(off_view, drag),
            )
        })
        .and_then(|()| {
            expect(
                &format!(
                    "dragged out over the stats {dragged_out:?}, back in {back_in:?}, then 20 pixels {after_back_in:?}"
                ),
                near(dragged_out, drag)
                    && near(back_in, drag)
                    && near(after_back_in, drag + 20.0 * TAU / 480.0),
            )
        })
        .and_then(|()| {
            expect(
                &format!(
                    "another member {other_start:?}, the first again {first_again:?}, the other turned {other_right:?}"
                ),
                near(other_start, 0.0) && near(first_again, 0.0) && near(other_right, TAU / 8.0),
            )
        })
        .map(|()| "the right stick and a drag on the figure turn it; nothing else does".into())
    })]
}

/// The character page's AI Style: kjk's own button beside Stance, reaching
/// to the member's view's right edge. It shows the style a companion fights
/// in. A press sends the next of the five styles offered to the host, and a
/// style a script set that the list does not offer counts as the first. It
/// is hidden for a player's own character, and a press on it sends nothing.
pub(super) fn character_ai_style() -> Vec<Check> {
    use crate::vm::CharacterView;
    const AI_STYLE: &str = "BTN_AISTYLE";
    const WHO: u32 = 7;
    let mut assets = Fake::new();
    assets.layouts.insert("top", bar());
    let controls = vec![
        button("BTN_EXIT", [75, 516, 120, 28], b"Close"),
        button("LBL_3DCHAR", [84, 134, 310, 360], b""),
    ];
    assets.layouts.insert("character", root(800, 600, controls));
    let vm_of = |style: Option<u8>| ViewModel {
        character: Some(CharacterView {
            id: WHO,
            ai_style: style,
            ..CharacterView::default()
        }),
        ..ViewModel::default()
    };
    let mut stack = opened("character", &mut assets, &vm_of(Some(0)));
    // The style the companion fights in, the words shown, and the style a
    // press sends.
    let table = [
        (0, "Default Attack", 4),
        (4, "Grenadier", 5),
        (5, "Jedi Support", 1),
        (1, "Ranged", 12),
        (12, "Stationary", 0),
        (2, "2", 4),
    ];
    let mut wrong = Vec::new();
    for (style, words, next) in table {
        let vm = vm_of(Some(style));
        let shown = (stack.state_of(AI_STYLE, &vm)).map(|state| {
            String::from_utf8_lossy(state.text.as_deref().unwrap_or(&[])).into_owned()
        });
        let found = (shown, press(&mut stack, &mut assets, &vm, AI_STYLE));
        let wanted = (
            Some(format!("AI: {words}")),
            vec![Intent::Game(GameAction::AiStyle {
                who: WHO,
                style: next,
            })],
        );
        if found != wanted {
            wrong.push(format!("style {style}: {found:?}"));
        }
    }
    // The row as the companion's page has it: Stance and AI Style halves.
    let row = (stack.extent_of("BTN_STANCE"))
        .zip(stack.extent_of(AI_STYLE))
        .is_some_and(|(stance, style)| {
            style.top == stance.top
                && style.left > stance.left + stance.width
                && style.left + style.width == 84 + 310
        });
    let own = vm_of(None);
    let hidden = stack
        .state_of(AI_STYLE, &own)
        .is_some_and(|state| state.hidden);
    let silent = press(&mut stack, &mut assets, &own, AI_STYLE).is_empty();
    vec![check("character_ai_style", {
        expect(&format!("shown and stepped {wrong:?}"), wrong.is_empty())
            .and_then(|()| expect("hidden for a player's own character", hidden))
            .and_then(|()| expect("a hidden button sends nothing", silent))
            .and_then(|()| expect("beside Stance, to the member's view's edge", row))
            .map(|()| "a companion's AI style shown and stepped through the five styles".into())
    })]
}

/// A body's locked slots on the equip page (TSL's one-handed Kreia, her off
/// hands): their buttons in red, the main hand's not; one chosen opens no
/// list but TSL's "You cannot equip or remove an item from this slot.", so
/// Equip wears nothing there.
pub(super) fn equip_locks_slots() -> Vec<Check> {
    let blade = trask_owns(34, b"Blade", 1 << 4 | 1 << 5, false);
    let (mut assets, mut vm) = trask_page(
        "equip",
        &[
            "BTN_INV_WEAP_L",
            "BTN_INV_WEAP_R",
            "BTN_INV_WEAP_L2",
            "BTN_EQUIP",
        ],
        vec![blade],
        true,
    );
    assets.layouts.insert("confirm", confirm());
    if let Some(me) = vm.character.as_mut() {
        me.locked = 1 << 5;
    }
    let mut stack = opened("equip", &mut assets, &vm);
    let red = ["BTN_INV_WEAP_L", "BTN_INV_WEAP_L2", "BTN_INV_WEAP_R"].map(|tag| {
        stack
            .state_of(tag, &vm)
            .is_some_and(|state| state.look.refused)
    });
    let raised = press(&mut stack, &mut assets, &vm, "BTN_INV_WEAP_L");
    let told = stack.top().map(|screen| screen.0);
    vec![check("equip_locks_slots", {
        expect(&format!("red {red:?}"), red == [true, true, false])
            .and_then(|()| {
                expect(
                    &format!("chosen: on top {told:?}, raised {raised:?}"),
                    told == Some("message")
                        && !raised
                            .iter()
                            .any(|intent| matches!(intent, Intent::Game(_))),
                )
            })
            .map(|()| "both off hands red and refused with TSL's line, the main hand open".into())
    })]
}

/// A droid's slots on the equip page (issue 632). Both games show a droid
/// the same slots as a living character, with the droid's empty slot icons
/// and names. The hands slot of a droid shows `idhands` and is named
/// Utility (strref 41811). A living character's shows `ihands` and is named
/// Hands (strref 31383).
pub(super) fn equip_droid_slots() -> Vec<Check> {
    let seen = |droid: bool| {
        let (mut assets, mut vm) = trask_page(
            "equip",
            &[
                "BTN_INV_HANDS",
                "LBL_INV_HANDS",
                "LBL_INV_IMPLANT",
                "LBL_INV_HEAD",
                "LBL_SLOTNAME",
            ],
            Vec::new(),
            true,
        );
        if let Some(me) = vm.character.as_mut() {
            me.droid = droid;
        }
        let mut stack = opened("equip", &mut assets, &vm);
        let icons = ["LBL_INV_HANDS", "LBL_INV_IMPLANT", "LBL_INV_HEAD"]
            .map(|tag| stack.state_of(tag, &vm).and_then(|state| state.fill));
        press(&mut stack, &mut assets, &vm, "BTN_INV_HANDS");
        let name = stack
            .state_of("LBL_SLOTNAME", &vm)
            .and_then(|state| state.strref);
        (icons, name)
    };
    let shows =
        |icons: [&str; 3], name: u32| (icons.map(|icon| Some(icon.to_string())), Some(name));
    let (droid, living) = (seen(true), seen(false));
    vec![check("equip_droid_slots", {
        expect(
            &format!("a droid: {droid:?}"),
            droid == shows(["idhands", "idimplant", "idhead"], 41811),
        )
        .and_then(|()| {
            expect(
                &format!("a living character: {living:?}"),
                living == shows(["ihands", "iimplant", "ihead"], 31383),
            )
        })
        .map(|()| {
            "a droid's slots show the droid's icons, and its hands slot is named Utility".into()
        })
    })]
}

/// Each slot's list opens with its cursor at the top, though the slots
/// share one list (#269, #270): a pad scrolled far down the right hand's
/// list of every gun and sword, then in the shorter left hand's list, chose
/// nothing with A and crashed the game with Up. Here A on the left hand's
/// list wears its first row, as X and Equip do.
pub(super) fn equip_lists_open_at_top() -> Vec<Check> {
    use crate::intent::GameAction;
    let (right, both) = (1 << 4, 1 << 4 | 1 << 5);
    let owned = (0..8)
        .map(|n| trask_owns(40 + n, b"Rifle", right, false))
        .chain([
            trask_owns(50, b"Vibrosword", both, false),
            trask_owns(51, b"Pistol", both, false),
        ])
        .collect();
    let (mut assets, vm) = trask_page(
        "equip",
        &["BTN_INV_WEAP_R", "BTN_INV_WEAP_L", "BTN_BACK", "BTN_EQUIP"],
        owned,
        true,
    );
    let mut stack = opened("equip", &mut assets, &vm);
    press(&mut stack, &mut assets, &vm, "BTN_INV_WEAP_R");
    press(&mut stack, &mut assets, &vm, "LB_ITEMS");
    stack.step(&mut assets, &vm, &keys(&[Key::Down; 9]));
    press(&mut stack, &mut assets, &vm, "BTN_BACK");
    press(&mut stack, &mut assets, &vm, "BTN_INV_WEAP_L");
    press(&mut stack, &mut assets, &vm, "LB_ITEMS");
    // The cursor on the list's top row: Activate wears the first item.
    let raised = stack
        .step(&mut assets, &vm, &keys(&[Key::Activate]))
        .intents;
    let wanted = Intent::Game(GameAction::Equip {
        who: 7,
        item: 50,
        slot: 5,
    });
    vec![check("equip_lists_open_at_top", {
        expect(&format!("raised {raised:?}"), raised.contains(&wanted))
            .map(|()| "the left hand's list opens at its top after the right's end".into())
    })]
}

/// Escape (a pad's B) with a slot's list open on the equip page goes back
/// to the slots, as the page's Back button does there, and leaves the menu
/// open. Pressed again on the slots, it closes the menu, as Close does.
pub(super) fn equip_back_key_returns_to_slots() -> Vec<Check> {
    let owned = vec![trask_owns(40, b"Rifle", 1 << 4, false)];
    let (mut assets, vm) = trask_page(
        "equip",
        &["BTN_INV_WEAP_R", "BTN_BACK", "BTN_EQUIP"],
        owned,
        true,
    );
    let mut stack = opened("equip", &mut assets, &vm);
    press(&mut stack, &mut assets, &vm, "BTN_INV_WEAP_R");
    let listing = stack.top().map(|screen| screen.0);
    stack.step(&mut assets, &vm, &keys(&[Key::Back]));
    let after_one = stack.top().map(|screen| screen.0);
    // Back on the slots: a second slot opens as the first did, so the page
    // is on its slots again.
    press(&mut stack, &mut assets, &vm, "BTN_INV_WEAP_R");
    let reopened = stack.top().map(|screen| screen.0);
    stack.step(&mut assets, &vm, &keys(&[Key::Back]));
    stack.step(&mut assets, &vm, &keys(&[Key::Back]));
    let after_two = stack.top().map(|screen| screen.0);
    vec![check("equip_back_key_returns_to_slots", {
        expect(
            &format!("the slot's list is open on the page: {listing:?}"),
            listing == Some("equip"),
        )
        .and_then(|()| {
            expect(
                &format!("Back with the list open keeps the page: {after_one:?}"),
                after_one == Some("equip") && reopened == Some("equip"),
            )
        })
        .and_then(|()| {
            expect(
                &format!("Back on the slots closes the menu: {after_two:?}"),
                after_two.is_none(),
            )
        })
        .map(|()| "Back goes from a slot's list to the slots, then closes the menu".into())
    })]
}

/// TSL's second weapon set on the equip page, in both games: its right
/// slot lists what the first right hand takes and Equip wears it there
/// (slot 18); it shows what is worn there; the swap button exchanges the
/// sets of the member shown, greyed for one another seat plays.
pub(super) fn equip_swaps_sets() -> Vec<Check> {
    use crate::intent::GameAction;
    use crate::vm::CharacterView;
    let blaster = trask_owns(33, b"Blaster", 1 << 4, false);
    let raised = |dresses: bool| {
        on_trask(
            "equip",
            &["BTN_INV_WEAP_R2", "BTN_EQUIP", "BTN_SWAPWEAPONS"],
            blaster.clone(),
            dresses,
            &[
                "BTN_INV_WEAP_R2",
                "LB_ITEMS",
                "BTN_EQUIP",
                "BTN_SWAPWEAPONS",
            ],
            "BTN_SWAPWEAPONS",
        )
    };
    let equip = Intent::Game(GameAction::Equip {
        who: 7,
        item: 33,
        slot: 18,
    });
    let swap = Intent::Game(GameAction::SwitchWeapons { who: 7 });
    let (dressed, lit) = raised(true);
    let (played, greyed) = raised(false);
    let mut assets = Fake::new();
    assets.layouts.insert("top", bar());
    let slot = |tag: &str| Control {
        kind: Kind::Label,
        ..button(tag, [0, 0, 10, 10], b"")
    };
    assets.layouts.insert(
        "equip",
        root(
            640,
            480,
            vec![slot("LBL_INV_WEAP_R2"), slot("LBL_INV_WEAP_L2")],
        ),
    );
    let icon = |icon: &str| crate::vm::Entry {
        icon: Some(icon.into()),
        ..crate::vm::Entry::default()
    };
    let vm = ViewModel {
        character: Some(CharacterView {
            worn: vec![(
                18,
                crate::vm::Owned {
                    entry: icon("iw_blstrpstl_001"),
                    ..crate::vm::Owned::default()
                },
            )],
            ..CharacterView::default()
        }),
        ..ViewModel::default()
    };
    let page = opened("equip", &mut assets, &vm);
    let shown = |tag: &str| {
        page.state_of(tag, &vm)
            .filter(|state| !state.hidden)
            .and_then(|state| state.fill)
    };
    let (right, left) = (shown("LBL_INV_WEAP_R2"), shown("LBL_INV_WEAP_L2"));
    vec![check("equip_swaps_sets", {
        expect(
            &format!("raised {dressed:?}, swap greyed {lit}"),
            dressed.contains(&equip) && dressed.contains(&swap) && !lit,
        )
        .and_then(|()| {
            expect(
                &format!("one another seat plays: swap greyed ({greyed}), {played:?}"),
                greyed && !played.contains(&swap),
            )
        })
        .and_then(|()| {
            expect(
                &format!("the second set shown: right {right:?}, left {left:?}"),
                right.as_deref() == Some("iw_blstrpstl_001") && left.as_deref() == Some("iweap_l"),
            )
        })
        .map(|()| "slot 18 listed and worn, the sets swapped for the member shown".into())
    })]
}

/// The inventory's Use Item (the owner's bug of 2026-10-04): the chosen
/// item used on the member shown when it may use it on itself
/// (`Owned::usable`) and this player dresses that member; greyed for an
/// item it may not use (a grenade), and for a member another seat plays.
pub(super) fn inventory_uses_items() -> Vec<Check> {
    use crate::intent::GameAction;
    let raised = |usable: bool, dresses: bool| {
        on_trask(
            "inventory",
            &["BTN_USEITEM"],
            trask_owns(32, b"Medpac", 0, usable),
            dresses,
            &["LB_ITEMS", "BTN_USEITEM"],
            "BTN_USEITEM",
        )
    };
    let wanted = Intent::Game(GameAction::UseItem { who: 7, item: 32 });
    let (used, lit) = raised(true, true);
    let (grenade, unusable) = raised(false, true);
    let (played, not_his) = raised(true, false);
    vec![check("inventory_uses_items", {
        expect(
            &format!("raised {used:?}, greyed {lit}"),
            used.contains(&wanted) && !lit,
        )
        .and_then(|()| {
            expect(
                &format!("one it may not use: greyed ({unusable}), {grenade:?}"),
                unusable && !grenade.contains(&wanted),
            )
        })
        .and_then(|()| {
            expect(
                &format!("one another seat plays: greyed ({not_his}), {played:?}"),
                not_his && !played.contains(&wanted),
            )
        })
        .map(|()| "Use Item uses a medpac on the member shown; greyed for a grenade and for a member another plays".into())
    })]
}

/// The inventory page's list, description and Use Item button. The list
/// shows each item's name, icon and count. The description tells of the row
/// the cursor is on, then of the row chosen, as the filter counts them. Use
/// Item is lit only on an item the member may use on itself.
pub(super) fn inventory_describes_rows() -> Vec<Check> {
    use crate::vm::{Entry, ItemKind, Owned};
    let owns = |item: u32, name: &str, kind: ItemKind| Owned {
        entry: Entry {
            icon: Some(format!("i{item}")),
            count: Some(item),
            description: format!("About the {name}.").into_bytes(),
            kind: Some(kind),
            ..trask_owns(item, name.as_bytes(), 0, false).entry
        },
        ..trask_owns(item, name.as_bytes(), 0, kind == ItemKind::Useable)
    };
    let (mut assets, vm) = trask_page(
        "inventory",
        &["BTN_ALL", "BTN_WEAPONS", "BTN_USEITEM", "LB_DESCRIPTION"],
        vec![
            owns(41, "Medpac", ItemKind::Useable),
            owns(42, "Rifle", ItemKind::Weapon),
            owns(43, "Sword", ItemKind::Weapon),
        ],
        true,
    );
    let mut stack = opened("inventory", &mut assets, &vm);
    let seen = |stack: &Stack| {
        let list = |tag| stack.state_of(tag, &vm).and_then(|state| state.list);
        let rows: Vec<(String, Option<String>, Option<u32>)> =
            list("LB_ITEMS").map_or(Vec::new(), |list| {
                (list.rows.into_iter())
                    .map(|row| {
                        let name = String::from_utf8_lossy(&row.text).into_owned();
                        (name, row.icon, row.count)
                    })
                    .collect()
            });
        let told = list("LB_DESCRIPTION")
            .and_then(|list| list.rows.into_iter().next())
            .map_or(String::new(), |row| {
                String::from_utf8_lossy(&row.text).into_owned()
            });
        let greyed = (stack.state_of("BTN_USEITEM", &vm)).is_some_and(|state| state.disabled);
        (rows, told, greyed)
    };
    let opened = seen(&stack);
    press(&mut stack, &mut assets, &vm, "BTN_WEAPONS");
    let weapons = seen(&stack);
    stack.click_row("LB_ITEMS", 1);
    stack.step(&mut assets, &vm, &keys(&[]));
    let chosen = seen(&stack);
    let row = |name: &str, item: u32| (name.to_string(), Some(format!("i{item}")), Some(item));
    let told = |name: &str| format!("{name}\n\nAbout the {name}.");
    vec![check("inventory_describes_rows", {
        let all = vec![row("Medpac", 41), row("Rifle", 42), row("Sword", 43)];
        let of_weapons = vec![row("Rifle", 42), row("Sword", 43)];
        expect(
            &format!("as it opens: {opened:?}"),
            opened.0 == all && opened.1 == told("Medpac"),
        )
        .and_then(|()| {
            expect(
                &format!("the weapons: {weapons:?}"),
                weapons == (of_weapons.clone(), told("Rifle"), true),
            )
        })
        .and_then(|()| {
            expect(
                &format!("the second weapon chosen: {chosen:?}"),
                chosen == (of_weapons, told("Sword"), true),
            )
        })
        .map(|()| "names, icons, counts and the row's description, by the filter".into())
    })]
}

/// The body slot's list tells what each row would do. The "None" row and
/// the worn row tell of what is worn. A row of the party's tells how the
/// member's numbers change with it on, then its description.
pub(super) fn equip_describes_rows() -> Vec<Check> {
    use crate::vm::{Owned, Preview};
    let body = 1 << 1;
    let owns = |item: u32, name: &str| {
        let mut owned = trask_owns(item, name.as_bytes(), body, false);
        owned.entry.description = format!("About the {name}.").into_bytes();
        owned
    };
    let robe = Owned {
        previews: vec![Preview {
            slot: 1,
            defence: 15,
            ..Preview::default()
        }],
        ..owns(31, "Robe")
    };
    let (mut assets, mut vm) = trask_page("equip", &["BTN_INV_BODY", "LB_DESC"], vec![robe], true);
    if let Some(me) = vm.character.as_mut() {
        me.worn = vec![(1, owns(30, "Jacket"))];
        me.defence = 12;
    }
    let mut stack = opened("equip", &mut assets, &vm);
    press(&mut stack, &mut assets, &vm, "BTN_INV_BODY");
    let told: Vec<String> = (0..3)
        .map(|row| {
            stack.click_row("LB_ITEMS", row);
            stack.step(&mut assets, &vm, &keys(&[]));
            stack
                .state_of("LB_DESC", &vm)
                .and_then(|state| state.list?.rows.into_iter().next())
                .map_or(String::new(), |row| {
                    String::from_utf8_lossy(&row.text).into_owned()
                })
        })
        .collect();
    let wanted = [
        "Jacket\n\nAbout the Jacket.",
        "Jacket\n\nAbout the Jacket.",
        "Robe\n\nDefense: 12 -> 15\n\nAbout the Robe.",
    ];
    vec![check("equip_describes_rows", {
        expect(&format!("{told:?}"), told == wanted)
            .map(|()| "None and the worn row tell the worn item, a new one its changes".into())
    })]
}

/// With no member to show, as on a page's first frame, the pages that read
/// the member's items show empty lists and greyed buttons.
pub(super) fn pages_without_a_member() -> Vec<Check> {
    let shown = |page: &'static str, buttons: &[&str], watched: &str| {
        let (mut assets, mut vm) = trask_page(page, buttons, Vec::new(), true);
        vm.character = None;
        let mut stack = opened(page, &mut assets, &vm);
        for button in buttons {
            press(&mut stack, &mut assets, &vm, button);
        }
        let list = stack.state_of("LB_ITEMS", &vm).and_then(|state| state.list);
        let greyed = stack
            .state_of(watched, &vm)
            .is_some_and(|state| state.disabled);
        (list.map(|list| list.rows.len()), greyed)
    };
    let inventory = shown(
        "inventory",
        &["BTN_USEITEM", "LB_DESCRIPTION"],
        "BTN_USEITEM",
    );
    let equip = shown("equip", &["BTN_INV_BODY", "BTN_EQUIP"], "BTN_EQUIP");
    vec![check("pages_without_a_member", {
        expect(
            &format!("inventory {inventory:?}, equip {equip:?}"),
            inventory == (Some(0), true) && equip == (Some(0), true),
        )
        .map(|()| "no rows, and the buttons greyed".into())
    })]
}

/// The action bar setup page's checks.
pub(super) fn bar_setup() -> Vec<Check> {
    vec![
        put_by_key(),
        clear_slot(),
        hide_power(),
        pad_two_step(),
        drag_icon_to_slot(),
        drag_slot_to_slot(),
        bar_setup_layout(),
        bar_setup_cross(),
        info_box_follows_pointer(),
        member_change_forgets_choice(),
        others_bar_untouched(),
        hidden_icon_grey(),
        abilities_opens_bar_setup(),
        back_to_abilities(),
    ]
}

/// The abilities layout as the setup page reads it, shaped like KOTOR 2's
/// (`abilities_p`): the three tab buttons in a row, the list under them,
/// the name and the description at the right, and Close at the bottom. The
/// menu bar has the abilities tab.
fn setup_assets() -> Fake {
    let mut assets = Fake::new();
    let mut top = bar();
    top.controls.push(button("BTN_ABI", [291, 43, 52, 40], b""));
    assets.layouts.insert("top", top);
    let with_id = |id: i32, control: Control| Control {
        id,
        moveto: Some(MoveTo {
            up: -1,
            down: -1,
            left: -1,
            right: -1,
        }),
        ..control
    };
    let list = |tag: &str, rect: [i32; 4], row: i32| Control {
        kind: Kind::ListBox,
        proto: Some(Box::new(button(
            "PROTOITEM",
            [rect[0], rect[1], rect[2], row],
            b"",
        ))),
        ..button(tag, rect, b"")
    };
    let controls = vec![
        with_id(1, button("BTN_SKILLS", [186, 104, 130, 22], b"")),
        with_id(2, button("BTN_POWERS", [353, 104, 130, 22], b"")),
        with_id(3, button("BTN_FEATS", [533, 104, 130, 22], b"")),
        // KOTOR 2's own list has no focus links.
        Control {
            id: 4,
            ..list("LB_ABILITY", [78, 134, 318, 364], 24)
        },
        with_id(5, list("LB_DESC", [410, 183, 313, 221], 42)),
        Control {
            kind: Kind::Label,
            ..with_id(6, button("LBL_NAME", [410, 134, 300, 42], b""))
        },
        with_id(7, button("BTN_EXIT", [75, 516, 120, 28], b"")),
    ];
    assets.layouts.insert("abilities", root(800, 600, controls));
    assets
}

/// What the setup page offers a Jedi: Push, Lightning and Choke on the
/// bar's first three slots in the order the game lists attack powers, four
/// powers with Heal hidden from the wheel, Flurry, and medpacs. Each slot's
/// key is a number key.
fn jedi_setup() -> crate::vm::BarSetupView {
    use crate::intent::BarContent;
    use crate::vm::{BarSetupView, BarSlot, WheelEntry};
    let entry = |name: &str, icon: &str| WheelEntry {
        icon: icon.into(),
        name: name.as_bytes().to_vec(),
        ..WheelEntry::default()
    };
    // Every filled slot and Flurry say the character cannot use them now.
    // The setup page still draws them in full colour.
    let slot = |icon: Option<&str>| BarSlot {
        icon: icon.map(str::to_string),
        dim: icon.is_some(),
        ..BarSlot::default()
    };
    let attacks = [Some("ip_push"), Some("ip_lightning"), Some("ip_choke")];
    BarSetupView {
        who: 9,
        slots: attacks.into_iter().chain([None; 7]).map(slot).collect(),
        keys: (1..=10).map(|n| format!("Digit{}", n % 10)).collect(),
        contents: [10, 11, 12]
            .map(|row| Some(BarContent::Power(row)))
            .into_iter()
            .chain([None; 7])
            .collect(),
        powers: vec![
            (
                BarContent::Power(10),
                WheelEntry {
                    description: b"Pushes.".to_vec(),
                    ..entry("Force Push", "ip_push")
                },
                false,
            ),
            (
                BarContent::Power(11),
                entry("Force Lightning", "ip_lightning"),
                false,
            ),
            (
                BarContent::Power(12),
                entry("Force Choke", "ip_choke"),
                false,
            ),
            (
                BarContent::Power(13),
                WheelEntry {
                    description: b"Heals.".to_vec(),
                    ..entry("Heal", "ip_heal")
                },
                true,
            ),
        ],
        feats: vec![(
            BarContent::Feat(2),
            WheelEntry {
                dim: true,
                ..entry("Flurry", "ip_flurry")
            },
        )],
        items: vec![(
            BarContent::Item(0),
            WheelEntry {
                count: Some(3),
                ..entry("Medpac", "i_medeqpmnt01")
            },
        )],
    }
}

/// The page opened for the view `setup`, with the player's own character
/// shown.
fn setup_page(setup: crate::vm::BarSetupView) -> (Stack, Fake, ViewModel) {
    let mut assets = setup_assets();
    let vm = ViewModel {
        bar_setup: Some(setup),
        ..ViewModel::default()
    };
    let stack = opened("action_bar", &mut assets, &vm);
    (stack, assets, vm)
}

/// One frame of input: the keys `keys` and the presses by name `raw`.
fn raw_keys(keys_down: &[Key], raw: &[&str]) -> UiInput {
    UiInput {
        raw: raw.iter().map(|key| key.to_string()).collect(),
        ..keys(keys_down)
    }
}

/// One step of a setup page case: a frame of input, a control pressed as
/// the console's `ui press` presses it, or a frame with the pointer over a
/// control (none: over no control), the main button pressed this frame or
/// not, and held down or not.
enum SetupStep<'a> {
    Input(UiInput),
    Press(&'a str),
    Mouse(Option<&'a str>, bool, bool),
    /// The menu shows the party member of this id from now on.
    Member(u32),
    /// The menu shows a party member that another player dresses.
    Others,
    /// A frame of input with the pointer resting over a control (none:
    /// over no control). The pointer did not move this frame.
    Resting(Option<&'a str>, UiInput),
    /// The pointer arrives over a control (none: over no control) and the
    /// right button is pressed, in the same frame.
    RightClick(Option<&'a str>),
    /// The game puts this content in this slot, or empties it. The pointer
    /// stays where it was, and the main button stays as it was, so a drag
    /// goes on through this frame.
    Holds(usize, Option<crate::intent::BarContent>),
}

/// The pointer over the middle of `tag`, or over the frame's bottom right
/// corner, where the setup page has no control.
fn over(stack: &Stack, tag: Option<&str>) -> [f32; 2] {
    let rect = tag.and_then(|tag| stack.extent_of(tag));
    rect.map_or([795.0, 595.0], |rect| {
        let middle = |start: i32, size: i32| start as f32 + size as f32 / 2.0;
        [middle(rect.left, rect.width), middle(rect.top, rect.height)]
    })
}

/// The action bar edits that `steps` raised on the Jedi's page.
fn setup_edits(steps: &[SetupStep]) -> Vec<crate::intent::BarEdit> {
    run_setup(steps).2
}

/// The Jedi's page after `steps`, the view it shows, and the action bar
/// edits the steps raised.
fn run_setup(steps: &[SetupStep]) -> (Stack, ViewModel, Vec<crate::intent::BarEdit>) {
    let (mut stack, mut assets, mut vm) = setup_page(jedi_setup());
    let mut raised = Vec::new();
    let mut before = keys(&[]);
    for step in steps {
        let input = match step {
            SetupStep::Resting(tag, input) => UiInput {
                pointer: Some(over(&stack, *tag)),
                moved: false,
                ..input.clone()
            },
            SetupStep::RightClick(tag) => UiInput {
                pointer: Some(over(&stack, *tag)),
                moved: true,
                ..raw_keys(&[], &["MouseRight"])
            },
            SetupStep::Holds(slot, content) => {
                if let Some(view) = vm.bar_setup.as_mut() {
                    view.contents[*slot] = *content;
                }
                UiInput {
                    pointer: before.pointer,
                    held: before.held,
                    ..keys(&[])
                }
            }
            SetupStep::Others => {
                vm.party = vec![crate::vm::MemberView::default(); 2];
                vm.viewed = 1;
                keys(&[])
            }
            SetupStep::Member(who) => {
                if let Some(view) = vm.bar_setup.as_mut() {
                    view.who = *who;
                }
                keys(&[])
            }
            SetupStep::Input(input) => input.clone(),
            SetupStep::Press(tag) => {
                stack.press(tag);
                keys(&[])
            }
            SetupStep::Mouse(tag, press, held) => UiInput {
                pointer: Some(over(&stack, *tag)),
                moved: true,
                click: *press,
                held: *held,
                ..keys(&[])
            },
        };
        raised.extend(stack.step(&mut assets, &vm, &input).intents);
        before = input;
    }
    let edits = raised
        .into_iter()
        .filter_map(|intent| match intent {
            Intent::Game(GameAction::Bar { edit, .. }) => Some(edit),
            _ => None,
        })
        .collect();
    (stack, vm, edits)
}

/// One case of a setup page check: its name, its steps, and the edits it
/// must raise.
type SetupCase<'a> = (&'a str, Vec<SetupStep<'a>>, Vec<crate::intent::BarEdit>);

/// Checks each of `cases` (`SetupCase`).
fn setup_cases(name: &'static str, cases: &[SetupCase], done: &str) -> Check {
    let failed = cases.iter().find_map(|(case, steps, wanted)| {
        let edits = setup_edits(steps);
        (edits != *wanted).then(|| format!("{case}: raised {edits:?}, wanted {wanted:?}"))
    });
    check(name, failed.map_or(Ok(done.into()), Err))
}

/// A drag from `from` to `to`: pressed over `from`, moved to `to` with the
/// button held, and let go there.
fn dragged<'a>(from: &'a str, to: Option<&'a str>) -> Vec<SetupStep<'a>> {
    vec![
        SetupStep::Mouse(Some(from), true, true),
        SetupStep::Mouse(to, false, true),
        SetupStep::Mouse(to, false, false),
    ]
}

/// The pointer over the second power and the third slot's key pressed: one
/// edit puts Force Lightning in slot 3 (from 0, slot 2).
fn put_by_key() -> Check {
    use crate::intent::{BarContent, BarEdit};
    let put = BarEdit::Put {
        slot: 2,
        content: BarContent::Power(11),
    };
    setup_cases(
        "put_by_key",
        &[(
            "over the second power, then 3",
            vec![
                SetupStep::Mouse(Some("BTN_PICK0_1"), false, false),
                SetupStep::Input(raw_keys(&[], &["Digit3"])),
            ],
            vec![put],
        )],
        "the power under the pointer goes in the slot whose key was pressed",
    )
}

/// The second slot focused, then Delete, any slot's key, or a controller's
/// X: each clears the second slot.
fn clear_slot() -> Check {
    use crate::intent::BarEdit;
    let clear = vec![BarEdit::Clear { slot: 1 }];
    let then = |input: UiInput| vec![SetupStep::Press("BTN_BARSLOT1"), SetupStep::Input(input)];
    setup_cases(
        "clear_slot",
        &[
            ("Delete", then(raw_keys(&[], &["Delete"])), clear.clone()),
            (
                "the fifth slot's key",
                then(raw_keys(&[], &["Digit5"])),
                clear.clone(),
            ),
            (
                "a controller's X",
                then(keys(&[Key::Primary])),
                clear.clone(),
            ),
        ],
        "Delete, a slot key and X clear the focused slot",
    )
}

/// H on the keyboard, Y on a controller and a right click hide the focused
/// power from the wheel, or show a hidden one again. None of them does
/// anything on a feat attack or an item.
fn hide_power() -> Check {
    use crate::intent::BarEdit;
    let hide = |row, hide| vec![BarEdit::Hide { row, hide }];
    // The pointer moves onto the icon, then rests there for the press.
    let on = |tag, input: UiInput| {
        vec![
            SetupStep::Mouse(Some(tag), false, false),
            SetupStep::Resting(Some(tag), input),
        ]
    };
    setup_cases(
        "hide_power",
        &[
            (
                "H on Force Push",
                vec![SetupStep::Input(raw_keys(&[], &["KeyH"]))],
                hide(10, true),
            ),
            (
                "Y on the hidden Heal",
                on("BTN_PICK0_3", keys(&[Key::Second])),
                hide(13, false),
            ),
            (
                "a right click on Force Choke",
                on("BTN_PICK0_2", raw_keys(&[], &["MouseRight"])),
                hide(12, true),
            ),
            (
                "a right click on the hidden Heal",
                on("BTN_PICK0_3", raw_keys(&[], &["MouseRight"])),
                hide(13, false),
            ),
            (
                "H on Flurry",
                on("BTN_PICK1_0", raw_keys(&[], &["KeyH"])),
                Vec::new(),
            ),
            (
                "a right click on Flurry",
                on("BTN_PICK1_0", raw_keys(&[], &["MouseRight"])),
                Vec::new(),
            ),
            (
                "a right click on the medpacs",
                on("BTN_PICK2_0", raw_keys(&[], &["MouseRight"])),
                Vec::new(),
            ),
            (
                "a right click on empty space after hovering Force Choke",
                vec![
                    SetupStep::Mouse(Some("BTN_PICK0_2"), false, false),
                    SetupStep::RightClick(None),
                ],
                Vec::new(),
            ),
            (
                "a right click on the frame the pointer reaches Force Choke",
                vec![
                    SetupStep::Mouse(Some("BTN_PICK0_1"), false, false),
                    SetupStep::RightClick(Some("BTN_PICK0_2")),
                ],
                hide(12, true),
            ),
        ],
        "H, Y and a right click hide a power from the wheel and show a hidden one again",
    )
}

/// A controller's A on the first power, then A on the first slot: the power
/// goes there. B between the two lets go of the power, and the second A
/// then does nothing.
fn pad_two_step() -> Check {
    use crate::intent::{BarContent, BarEdit};
    let put = BarEdit::Put {
        slot: 0,
        content: BarContent::Power(10),
    };
    let choose = || SetupStep::Input(keys(&[Key::Activate]));
    let to_slot = || SetupStep::Press("BTN_BARSLOT0");
    setup_cases(
        "pad_two_step",
        &[
            (
                "A, then A on the first slot",
                vec![choose(), to_slot()],
                vec![put],
            ),
            (
                "A, B, then A on the first slot",
                vec![choose(), SetupStep::Input(keys(&[Key::Back])), to_slot()],
                Vec::new(),
            ),
        ],
        "A on an icon, then A on a slot, puts the icon there; B lets go of the icon",
    )
}

/// A grid icon dragged onto a slot goes in that slot, whether the slot is
/// empty or filled. Let go anywhere else, it puts nothing.
fn drag_icon_to_slot() -> Check {
    use crate::intent::{BarContent, BarEdit};
    let put = |slot| BarEdit::Put {
        slot,
        content: BarContent::Power(11),
    };
    setup_cases(
        "drag_icon_to_slot",
        &[
            (
                "Force Lightning onto the empty slot 4",
                dragged("BTN_PICK0_1", Some("BTN_BARSLOT3")),
                vec![put(3)],
            ),
            (
                "Force Lightning onto the filled slot 1",
                dragged("BTN_PICK0_1", Some("BTN_BARSLOT0")),
                vec![put(0)],
            ),
            (
                "Force Lightning onto nothing",
                dragged("BTN_PICK0_1", None),
                Vec::new(),
            ),
        ],
        "a power dragged onto a slot goes in that slot",
    )
}

/// A filled slot dragged onto another slot moves there with one put, which
/// the game turns into a swap when the other slot is filled. Dragged onto
/// itself it does nothing, and dragged off the slots it is cleared. When the
/// game changes the slot during the drag, letting go does nothing.
fn drag_slot_to_slot() -> Check {
    use crate::intent::{BarContent, BarEdit};
    let put = |slot| BarEdit::Put {
        slot,
        content: BarContent::Power(10),
    };
    setup_cases(
        "drag_slot_to_slot",
        &[
            (
                "slot 1 onto the filled slot 2",
                dragged("BTN_BARSLOT0", Some("BTN_BARSLOT1")),
                vec![put(1)],
            ),
            (
                "slot 1 onto the empty slot 5",
                dragged("BTN_BARSLOT0", Some("BTN_BARSLOT4")),
                vec![put(4)],
            ),
            (
                "slot 1 onto itself",
                dragged("BTN_BARSLOT0", Some("BTN_BARSLOT0")),
                Vec::new(),
            ),
            (
                "slot 1 off the slots",
                dragged("BTN_BARSLOT0", None),
                vec![BarEdit::Clear { slot: 0 }],
            ),
            (
                "the empty slot 5 onto slot 1",
                dragged("BTN_BARSLOT4", Some("BTN_BARSLOT0")),
                Vec::new(),
            ),
            (
                "slot 1 picked up, then changed by the game, then let go over slot 4",
                vec![
                    SetupStep::Mouse(Some("BTN_BARSLOT0"), true, true),
                    SetupStep::Holds(0, Some(BarContent::Power(13))),
                    SetupStep::Mouse(Some("BTN_BARSLOT3"), false, false),
                ],
                Vec::new(),
            ),
            (
                "slot 1 picked up, then emptied by the game, then let go off the slots",
                vec![
                    SetupStep::Mouse(Some("BTN_BARSLOT0"), true, true),
                    SetupStep::Holds(0, None),
                    SetupStep::Mouse(None, false, false),
                ],
                Vec::new(),
            ),
        ],
        "a slot dragged onto another moves or swaps, and dragged off the slots it is cleared",
    )
}

/// The info box's title and its first paragraph of text.
fn info_box(stack: &Stack, vm: &ViewModel) -> (String, String) {
    let words = |text: &[u8]| String::from_utf8_lossy(text).into_owned();
    let title = stack
        .text_of("LBL_NAME", vm)
        .map_or(String::new(), |text| words(&text));
    let body = stack
        .state_of("LB_DESC", vm)
        .and_then(|state| state.list)
        .and_then(|list| list.rows.first().map(|row| words(&row.text)));
    (title, body.unwrap_or(String::new()))
}

/// The info box tells of what is under the pointer. A power shows its name
/// and description. A hidden power's body starts with a sentence that says
/// so. A thing with no description shows only its name. A slot tells of
/// what it holds. Over nothing, the box holds the help. A key that moves
/// the focus while the pointer rests in the window moves the box with it.
fn info_box_follows_pointer() -> Check {
    let help = "Drag a power, feat attack or item onto a slot to put it on the action bar.";
    let hover = |tag| vec![SetupStep::Mouse(tag, false, false)];
    let cases = [
        (
            "Force Push",
            hover(Some("BTN_PICK0_0")),
            "Force Push",
            "Pushes.",
        ),
        (
            "the hidden Heal",
            hover(Some("BTN_PICK0_3")),
            "Heal",
            "This power is hidden from the wheel.\n\nHeals.",
        ),
        ("the medpacs", hover(Some("BTN_PICK2_0")), "Medpac", ""),
        (
            "the first slot",
            hover(Some("BTN_BARSLOT0")),
            "Force Push",
            "Pushes.",
        ),
        ("nothing", hover(None), "", help),
        (
            "Right with the pointer resting over Force Push",
            vec![
                SetupStep::Mouse(Some("BTN_PICK0_0"), false, false),
                SetupStep::Resting(Some("BTN_PICK0_0"), keys(&[Key::Right])),
                SetupStep::Resting(Some("BTN_PICK0_0"), keys(&[])),
            ],
            "Force Lightning",
            "",
        ),
    ];
    let failed = cases.into_iter().find_map(|(case, steps, title, body)| {
        let (stack, vm, _) = run_setup(&steps);
        let shown = info_box(&stack, &vm);
        (shown != (title.to_string(), body.to_string()))
            .then(|| format!("{case}: the box shows {shown:?}"))
    });
    check(
        "info_box_follows_pointer",
        failed.map_or(
            Ok(
                "the info box names what is under the pointer or has the focus, or holds the help"
                    .into(),
            ),
            Err,
        ),
    )
}

/// Showing another party member forgets an icon chosen with A and a drag
/// under way, so neither goes on the other member's bar.
fn member_change_forgets_choice() -> Check {
    setup_cases(
        "member_change_forgets_choice",
        &[
            (
                "A on an icon, another member, A on a slot",
                vec![
                    SetupStep::Input(keys(&[Key::Activate])),
                    SetupStep::Member(12),
                    SetupStep::Press("BTN_BARSLOT0"),
                ],
                Vec::new(),
            ),
            (
                "a drag begun, another member, let go over a slot",
                vec![
                    SetupStep::Mouse(Some("BTN_PICK0_1"), true, true),
                    SetupStep::Member(12),
                    SetupStep::Mouse(Some("BTN_BARSLOT3"), false, false),
                ],
                Vec::new(),
            ),
        ],
        "a chosen icon or a drag for one member never goes on another's bar",
    )
}

/// On a party member that another player dresses, nothing the player does
/// on the page sends an edit. That covers a drag onto a slot, a slot
/// dragged off the slots, a slot key, the controller's two-step put and a
/// right click.
fn others_bar_untouched() -> Check {
    let others = |rest: Vec<SetupStep<'static>>| {
        let mut steps = vec![SetupStep::Others];
        steps.extend(rest);
        steps
    };
    setup_cases(
        "others_bar_untouched",
        &[
            (
                "a drag onto a slot",
                others(dragged("BTN_PICK0_1", Some("BTN_BARSLOT3"))),
                Vec::new(),
            ),
            (
                "a slot dragged off the slots",
                others(dragged("BTN_BARSLOT0", None)),
                Vec::new(),
            ),
            (
                "a slot key over a power",
                others(vec![
                    SetupStep::Mouse(Some("BTN_PICK0_1"), false, false),
                    SetupStep::Input(raw_keys(&[], &["Digit3"])),
                ]),
                Vec::new(),
            ),
            (
                "A, then A on a slot",
                others(vec![
                    SetupStep::Input(keys(&[Key::Activate])),
                    SetupStep::Press("BTN_BARSLOT0"),
                ]),
                Vec::new(),
            ),
            (
                "a right click on a power",
                others(vec![
                    SetupStep::Mouse(Some("BTN_PICK0_2"), false, false),
                    SetupStep::Resting(Some("BTN_PICK0_2"), raw_keys(&[], &["MouseRight"])),
                ]),
                Vec::new(),
            ),
        ],
        "nothing is sent for a member another player dresses",
    )
}

/// On the setup page, the hidden Heal's grid icon is drawn faded and grey.
/// Force Push, and every slot, are drawn in full colour, although the view
/// says the slots cannot be used now.
fn hidden_icon_grey() -> Check {
    use crate::draw::Textures;
    let (mut stack, mut assets, vm) = setup_page(jedi_setup());
    let frame = stack.step(&mut assets, &vm, &keys(&[]));
    let quads: Vec<&crate::draw::Quad> =
        frame.layers.iter().flat_map(|layer| &layer.quads).collect();
    let mut looks = |name: &str| {
        let id = assets.texture(crate::skin::Source::Campaign, name);
        let drawn: Vec<_> = quads
            .iter()
            .filter(|quad| Some(quad.texture) == id)
            .collect();
        let grey = drawn.iter().filter(|quad| quad.grey).count();
        (drawn.len(), grey)
    };
    let heal = looks("ip_heal");
    let push = looks("ip_push");
    // Force Push is drawn twice: in slot 1 and in the grid.
    let ok = heal.0 > 0 && heal.1 == heal.0 && push.0 >= 2 && push.1 == 0;
    check(
        "hidden_icon_grey",
        expect(
            &format!("Heal quads (all, grey) {heal:?}, Force Push quads {push:?}"),
            ok,
        )
        .map(|()| "only the hidden power's grid icon is grey on the setup page".into()),
    )
}

/// One case of `bar_setup_layout`: its name, the view, how many icons each
/// group's grid shows, the six slots' icons and the info box's help.
type LayoutCase<'a> = (
    &'a str,
    crate::vm::BarSetupView,
    [usize; 3],
    [Option<&'a str>; 6],
    &'a str,
);

/// The page for the Jedi, for a Jedi with 40 powers and for a character
/// with nothing to put on the bar. It checks the slots above the grid, each
/// group's icons and label (none for an empty group), the slots' icons, and
/// the help in the info box. The grid starts at the slot row's left edge,
/// its icons touch, each row is filled up to the info box, and a long group
/// wraps under its first icon. Only the hidden Heal is drawn in the
/// disabled look. A slot and a feat attack whose view says `dim` are drawn
/// in full colour.
fn bar_setup_layout() -> Check {
    let jedi = jedi_setup();
    let nothing = crate::vm::BarSetupView {
        slots: vec![crate::vm::BarSlot::default(); 6],
        keys: jedi.keys.clone(),
        ..crate::vm::BarSetupView::default()
    };
    let help = "Drag a power, feat attack or item onto a slot to put it on the action bar.";
    let empty = "This character has nothing to put on the action bar.";
    let jedi_icons = [
        Some("ip_push"),
        Some("ip_lightning"),
        Some("ip_choke"),
        None,
        None,
        None,
    ];
    // A Jedi with 40 powers, so the grid wraps onto more rows.
    let many = crate::vm::BarSetupView {
        powers: (0..40)
            .map(|row| {
                let (content, entry, _) = jedi.powers[row % 3].clone();
                let content = match content {
                    crate::intent::BarContent::Power(at) => {
                        crate::intent::BarContent::Power(at + 100 * row as u16)
                    }
                    other => other,
                };
                (content, entry, false)
            })
            .collect(),
        ..jedi.clone()
    };
    let cases: [LayoutCase; 3] = [
        ("the Jedi", jedi, [4, 1, 1], jedi_icons, help),
        ("a Jedi with 40 powers", many, [40, 1, 1], jedi_icons, help),
        (
            "a character with nothing",
            nothing,
            [0; 3],
            [None; 6],
            empty,
        ),
    ];
    let failed = cases.into_iter().find_map(|(case, setup, counts, icons, said)| {
        let (stack, _, vm) = setup_page(setup);
        let shown = |tag: &str| stack.state_of(tag, &vm).filter(|state| !state.hidden);
        let grid: Vec<usize> = (0..3)
            .map(|group| (0..64).filter(|at| shown(&format!("BTN_PICK{group}_{at}")).is_some()).count())
            .collect();
        let labels: Vec<bool> = (0..3).map(|group| shown(&format!("LBL_GROUP{group}")).is_some()).collect();
        let slot_icons: Vec<Option<String>> = (0..6)
            .map(|at| shown(&format!("LBL_BARSLOT{at}"))?.fill)
            .collect();
        let wanted_icons: Vec<Option<String>> = icons.iter().map(|icon| icon.map(str::to_string)).collect();
        let slots_bottom = stack.extent_of("BTN_BARSLOT0").map(|rect| rect.top + rect.height);
        let grid_top = stack.extent_of("LBL_GROUP0").map(|rect| rect.top);
        let above = counts[0] == 0 || slots_bottom.zip(grid_top).is_some_and(|(bottom, top)| bottom < top);
        // Grey means hidden from the wheel, and nothing else, on this page.
        let dimmed = |tag: &str| shown(tag).is_some_and(|state| state.look.dimmed);
        let heal_dimmed = counts[0] == 0
            || (dimmed("LBL_PICK0_3") == (counts[0] == 4)
                && !dimmed("LBL_PICK0_0")
                && !dimmed("LBL_PICK1_0")
                && !dimmed("LBL_BARSLOT0"));
        let name = info_box(&stack, &vm).1;
        // The grid starts at the slot row's left edge, its icons touch, and
        // it stays clear of the info box.
        let left = |tag: &str| stack.extent_of(tag).map(|rect| rect.left);
        let right = |tag: &str| stack.extent_of(tag).map(|rect| rect.left + rect.width);
        // Every row holds as many icons as fit before the info box, and
        // the next row starts under the first icon.
        let top = |tag: &str| stack.extent_of(tag).map(|rect| rect.top);
        let bottom = |tag: &str| stack.extent_of(tag).map(|rect| rect.top + rect.height);
        let columns = (0..counts[0]).take_while(|at| top(&format!("BTN_PICK0_{at}")) == top("BTN_PICK0_0")).count();
        let row_end = right(&format!("BTN_PICK0_{}", columns.max(1) - 1));
        let side = stack.extent_of("BTN_PICK0_0").map_or(0, |rect| rect.width);
        let fills = counts[0] <= columns
            || row_end.zip(left("LB_DESC")).is_some_and(|(end, desc)| end < desc && desc - end < 2 * side);
        let wraps = counts[0] <= columns
            || (left(&format!("BTN_PICK0_{columns}")) == left("BTN_PICK0_0")
                && top(&format!("BTN_PICK0_{columns}")) == bottom("BTN_PICK0_0"));
        // The grid ends above Close.
        let last = (0..3).rev().find_map(|group| {
            let count = counts[group];
            (count > 0).then(|| bottom(&format!("BTN_PICK{group}_{}", count - 1))).flatten()
        });
        let inside = last.zip(top("BTN_EXIT")).is_none_or(|(end, close)| end <= close);
        let tight = inside
            && (counts[0] == 0
                || (left("BTN_PICK0_0") == left("BTN_BARSLOT0")
                    && left("BTN_PICK0_1") == right("BTN_PICK0_0")
                    && fills
                    && wraps));
        let ok = grid == counts
            && labels == counts.map(|count| count > 0)
            && slot_icons == wanted_icons
            && above
            && tight
            && heal_dimmed
            && name == said;
        (!ok).then(|| {
            format!(
                "{case}: icons {grid:?}, labels {labels:?}, slot icons {slot_icons:?}, slots above the grid \
                 {above}, grid tight and aligned {tight}, Heal dimmed {heal_dimmed}, info box {name:?}"
            )
        })
    });
    check(
        "bar_setup_layout",
        failed.map_or(
            Ok("the slots above the tight grouped icons, the hidden power dimmed, the help in the box".into()),
            Err,
        ),
    )
}

/// While a controller plays, the setup page shows only the slots its
/// bindings reach (`BarSlot::unreached`; here slots 1 to 8, as by default):
/// the first four in a cross like the face buttons, slot 0 (A) at the
/// bottom, slot 1 (B) at the right, slot 2 (X) at the left and slot 3 (Y)
/// at the top, and slots 4 to 7 in a cross of the same size to its right
/// (the HUD's smaller second set is the HUD's alone).
/// Slots 8 and 9 are not shown, and keep what they hold. The grid starts
/// below the whole cross. The page opens with the keyboard, switches to a controller and
/// then back, and it shows the row of ten again at the end. The row of ten
/// ends left of the info box.
fn bar_setup_cross() -> Check {
    let (mut stack, mut assets, mut vm) = setup_page(jedi_setup());
    if let Some(setup) = vm.bar_setup.as_mut() {
        for slot in setup.slots.iter_mut().skip(8) {
            slot.unreached = true;
        }
    }
    let mut playing = |pad: bool, stack: &mut Stack| {
        vm.pad_playing = pad;
        // The first frame notes the change, and the second shapes the page.
        for _ in 0..2 {
            stack.step(&mut assets, &vm, &keys(&[]));
        }
        vm.clone()
    };
    let slots_shown = |stack: &Stack, vm: &ViewModel| -> Vec<bool> {
        (0..10)
            .map(|at| {
                let state = stack.state_of(&format!("BTN_BARSLOT{at}"), vm);
                state.is_some_and(|state| !state.hidden)
            })
            .collect()
    };
    let pad_vm = playing(true, &mut stack);
    let slot = |at: usize| stack.extent_of(&format!("BTN_BARSLOT{at}"));
    let [a, b, x, y] = [0, 1, 2, 3].map(slot);
    let placed = match (a, b, x, y) {
        (Some(a), Some(b), Some(x), Some(y)) => {
            a.left == y.left
                && a.top > y.top
                && b.top == x.top
                && b.left > a.left
                && x.left < a.left
                && y.top < b.top
                && b.top < a.top
        }
        _ => false,
    };
    // The second set: the same size, right of the main cross, level
    // with it.
    let [a2, b2] = [4, 5].map(slot);
    let second = match (a, b, a2, b2) {
        (Some(a), Some(b), Some(a2), Some(b2)) => {
            a2.width == a.width
                && a2.height == a.height
                && a2.left > b.left + b.width
                && a2.top == a.top
                && b2.left > a2.left
        }
        _ => false,
    };
    let cross_bottom = a.map(|a| a.top + a.height);
    let grid_top = stack.extent_of("LBL_GROUP0").map(|rect| rect.top);
    let below = cross_bottom
        .zip(grid_top)
        .is_some_and(|(bottom, top)| bottom < top);
    let pad_slots = slots_shown(&stack, &pad_vm);
    let keyboard_vm = playing(false, &mut stack);
    let keyboard_slots = slots_shown(&stack, &keyboard_vm);
    let row_right = stack
        .extent_of("BTN_BARSLOT9")
        .map(|rect| rect.left + rect.width);
    let box_left = stack.extent_of("LB_DESC").map(|rect| rect.left);
    let fits = row_right
        .zip(box_left)
        .is_some_and(|(right, left)| right <= left);
    let pad_wanted: Vec<bool> = (0..10).map(|at| at < 8).collect();
    let ok = placed
        && second
        && below
        && fits
        && pad_slots == pad_wanted
        && keyboard_slots == [true; 10];
    check(
        "bar_setup_cross",
        if ok {
            Ok(
                "a controller sees the eight slots it reaches in two crosses above the grid, the keyboard ten in a row"
                    .into(),
            )
        } else {
            Err(format!(
                "cross placed {placed}, the second set as large at its right {second}, grid below the cross {below}, the row ends at \
                 {row_right:?} and the info box starts at {box_left:?}, slots shown with a \
                 controller {pad_slots:?}, with the keyboard {keyboard_slots:?}"
            ))
        },
    )
}

/// The abilities page's Action bar button, beside Close, turns the menu to
/// the setup page. Its words name no key, and it draws the same whether
/// the setup page's key is bound or not, so an unbound key draws no empty
/// key box. It overlaps neither Close nor the list.
fn abilities_opens_bar_setup() -> Check {
    use crate::vm::KeyRow;
    let bound = |key: &str| ViewModel {
        keys: vec![KeyRow {
            action: "bar_setup".into(),
            key: key.into(),
            ..KeyRow::default()
        }],
        ..ViewModel::default()
    };
    let mut assets = setup_assets();
    // The quads drawn over the button, with the key bound and unbound.
    let mut drawn = ["KeyK", ""].map(|key| {
        let vm = bound(key);
        let mut abilities = opened("abilities", &mut assets, &vm);
        let frame = abilities.step(&mut assets, &vm, &keys(&[]));
        let rect = abilities.extent_of("BTN_ACTIONBAR");
        let over = |quad: &&crate::draw::Quad| {
            rect.is_some_and(|rect| {
                let [x, y, w, h] = quad.rect;
                x < (rect.left + rect.width) as f32
                    && x + w > rect.left as f32
                    && y < (rect.top + rect.height) as f32
                    && y + h > rect.top as f32
            })
        };
        let layers = frame.layers.iter().flat_map(|layer| &layer.quads);
        layers.filter(over).count()
    });
    let vm = ViewModel::default();
    let mut abilities = opened("abilities", &mut assets, &vm);
    let words = abilities
        .text_of("BTN_ACTIONBAR", &vm)
        .map(|text| String::from_utf8_lossy(&text).into_owned());
    let picture = abilities
        .state_of("BTN_ACTIONBAR", &vm)
        .and_then(|state| state.fill);
    let apart = |a: Rect, b: Rect| {
        a.left + a.width <= b.left
            || b.left + b.width <= a.left
            || a.top + a.height <= b.top
            || b.top + b.height <= a.top
    };
    let button = abilities.extent_of("BTN_ACTIONBAR");
    let clear = ["BTN_EXIT", "LB_ABILITY"].iter().all(|tag| {
        let other = abilities.extent_of(tag);
        button
            .zip(other)
            .is_some_and(|(button, other)| apart(button, other))
    });
    press(&mut abilities, &mut assets, &vm, "BTN_ACTIONBAR");
    let top = abilities.top().map(|screen| screen.0);
    let same = drawn[0] == drawn[1];
    drawn.sort();
    check(
        "abilities_opens_bar_setup",
        expect(
            &format!(
                "the button says {words:?} with picture {picture:?}, draws {drawn:?} quads bound \
                 and unbound, clear of Close and the list {clear}, and the menu shows {top:?}"
            ),
            words.as_deref() == Some("Action bar")
                && picture.is_none()
                && same
                && clear
                && top == Some("action_bar"),
        )
        .map(|()| "the abilities page's Action bar button opens the setup page".into()),
    )
}

/// From the setup page, Back (Escape, or B with no icon chosen) and the menu
/// bar's abilities tab both return to the abilities page. B with an icon
/// chosen only lets go of the icon.
fn back_to_abilities() -> Check {
    let cases: [(&str, Vec<UiInput>, Option<&str>, &str); 3] = [
        ("Back", vec![keys(&[Key::Back])], None, "abilities"),
        (
            "the abilities tab",
            Vec::new(),
            Some("BTN_ABI"),
            "abilities",
        ),
        (
            "B with an icon chosen",
            vec![keys(&[Key::Activate]), keys(&[Key::Back])],
            None,
            "action_bar",
        ),
    ];
    let failed = cases.into_iter().find_map(|(case, input, tab, wanted)| {
        let (mut stack, mut assets, vm) = setup_page(jedi_setup());
        for frame in &input {
            stack.step(&mut assets, &vm, frame);
        }
        if let Some(tab) = tab {
            press(&mut stack, &mut assets, &vm, tab);
        }
        let top = stack.top().map(|screen| screen.0);
        (top != Some(wanted)).then(|| format!("{case}: the menu shows {top:?}, wanted {wanted}"))
    });
    check(
        "back_to_abilities",
        failed.map_or(
            Ok("Back and the abilities tab return to the abilities page".into()),
            Err,
        ),
    )
}

/// A window size chosen on the Display tab but not applied stays the one
/// chosen when the display's list changes under it, as it does when the
/// window is resized to a size of its own, which the list then puts first.
/// Apply then sends the size chosen.
pub(super) fn graphics_staged_display() -> Vec<Check> {
    use crate::vm::DisplayChoice;
    let choice = |size: &str, current: bool| DisplayChoice {
        mode: "window".into(),
        size: size.into(),
        label: size.into(),
        current,
    };
    let mut assets = Fake::new();
    for name in ["kjk:graphics_page", "kjk:graphics_datapad"] {
        assets.layouts.insert(name, graphics_layout());
    }
    let vm = ViewModel {
        displays: vec![choice("1280x720", true), choice("1920x1080", false)],
        ..ViewModel::default()
    };
    let mut menu = opened("options_graphics", &mut assets, &vm);
    menu.step(&mut assets, &vm, &keys(&[Key::Down]));
    menu.step(&mut assets, &vm, &keys(&[Key::Right]));
    let mut resized = vm.clone();
    resized.displays.insert(0, choice("1600x900", false));
    menu.step(&mut assets, &resized, &keys(&[]));
    let applied = settings_of(&press(&mut menu, &mut assets, &resized, "BTN_APPLY"));
    vec![check(
        "graphics_staged_display",
        expect(
            &format!("Apply after a size was put first sends {applied:?}"),
            applied.contains(&("display.size".to_string(), "1920x1080".to_string())),
        )
        .map(|()| "1920x1080 chosen, 1600x900 put first, Apply sends 1920x1080".into()),
    )]
}

/// Binding a held chord on the pad's tab (`KeyEntry`). Each binding is
/// asked for on Crouch's row, with Jump on A, Use held on X and the
/// modifier on LB:
/// - The A whose press opened the entry, let go in it, binds nothing, and
///   the entry stays open.
/// - B pressed waits, and the entry says a click or a hold can be bound.
///   Held for the hold time (`Held:Pad:`), it says the hold will be bound,
///   and let go it binds `East:Hold`.
/// - A held binds `South:Hold` at once: Jump's click on A is no clash.
/// - LB held for the hold time and let go alone binds `LeftTrigger`: the
///   modifier has no hold, and the entry never offers one.
///   LB held as long and then clicked with A binds the click `LB+South`.
///   LB with A held binds `LB+South:Hold`.
/// - Menu cancels as it goes down. LS and RS held together for the hold
///   time unbind. Let go before then, they bind nothing, and LS clicked
///   after binds it.
/// - X held is Use's hold: named first, and held again the two swap.
/// - The keyboard's entry lets a pad's hold be.
/// - Held chords show with "(hold)": `RightTrigger:Hold` as `RB (hold)`,
///   `LB+South:Hold` as `LB+A (hold)`.
pub(super) fn key_holds() -> Vec<Check> {
    use crate::screens::key_mapping::{HELD_RAW, PAD_RAW, RELEASED_RAW, chord_name};
    use crate::vm::KeyRow;
    let mut assets = Fake::new();
    keymap_layouts(&mut assets);
    let row = |action: &str, label: &str, key: &str| KeyRow {
        action: action.into(),
        label: label.into(),
        key: key.into(),
        movement: false,
        shares: Vec::new(),
        ..Default::default()
    };
    let vm = ViewModel {
        // Both on the Movement tab, which the keyboard's tab opens on.
        keys: [row("jump", "Jump", "Space"), row("use", "Use", "KeyE")]
            .map(|row| KeyRow {
                movement: true,
                ..row
            })
            .to_vec(),
        pad_keys: vec![
            row("modifier", "Chord modifier", "LeftTrigger"),
            row("crouch", "Crouch", "East"),
            row("jump", "Jump", "South"),
            row("use", "Use", "West:Hold"),
        ],
        pad_names: [
            ("South", "A"),
            ("East", "B"),
            ("West", "X"),
            ("LeftTrigger", "LB"),
            ("RightTrigger", "RB"),
            ("Start", "Menu"),
            ("LeftThumb", "LS"),
            ("RightThumb", "RS"),
        ]
        .map(|(button, name)| (button.to_string(), name.to_string()))
        .to_vec(),
        pad_kind: "xbox".into(),
        ..ViewModel::default()
    };
    let input = |prefix: &str, button: &str| UiInput {
        raw: vec![format!("{prefix}{PAD_RAW}{button}")],
        ..keys(&[])
    };
    let message = |page: &mut Stack, vm: &ViewModel| entry_says(page, vm);
    let on = |stack: &Stack, screen: &str| stack.top().map(|id| id.0) == Some(screen);
    let mut page = opened("pad_bindings", &mut assets, &vm);
    // Crouch's row, after the modifier, Movement's heading and Jump: a
    // click opens it, and Menu cancels it. It keeps the focus from now on.
    page.click_row(
        "LST_EventList",
        crate::screens::key_mapping::PAD_BINDINGS_FROM + 3,
    );
    page.step(&mut assets, &vm, &keys(&[]));
    page.step(&mut assets, &vm, &input("", "Start"));
    let open = |page: &mut Stack, assets: &mut Fake| {
        page.step(assets, &vm, &keys(&[Key::Activate]));
    };
    // A hold of `button`: pressed, held for the hold time, let go. The
    // messages after the press and after the hold, and the intents.
    let hold = |page: &mut Stack, assets: &mut Fake, button: &str| {
        let mut intents = page.step(assets, &vm, &input("", button)).intents;
        let waiting = message(page, &vm);
        intents.extend(page.step(assets, &vm, &input(HELD_RAW, button)).intents);
        let held = message(page, &vm);
        intents.extend(page.step(assets, &vm, &input(RELEASED_RAW, button)).intents);
        (waiting, held, intents)
    };
    open(&mut page, &mut assets);
    let stray = page
        .step(&mut assets, &vm, &input(RELEASED_RAW, "South"))
        .intents;
    let stray_open = on(&page, "key_entry");
    let (waiting, held, east) = hold(&mut page, &mut assets, "East");
    open(&mut page, &mut assets);
    let (.., south) = hold(&mut page, &mut assets, "South");
    open(&mut page, &mut assets);
    let (lb_waiting, lb_long, lb_alone) = hold(&mut page, &mut assets, "LeftTrigger");
    open(&mut page, &mut assets);
    page.step(&mut assets, &vm, &input("", "LeftTrigger"));
    page.step(&mut assets, &vm, &input(HELD_RAW, "LeftTrigger"));
    let mut lb_click = page.step(&mut assets, &vm, &input("", "South")).intents;
    lb_click.extend(
        page.step(&mut assets, &vm, &input(RELEASED_RAW, "South"))
            .intents,
    );
    page.step(&mut assets, &vm, &input(RELEASED_RAW, "LeftTrigger"));
    open(&mut page, &mut assets);
    page.step(&mut assets, &vm, &input("", "LeftTrigger"));
    let (.., lb_held) = hold(&mut page, &mut assets, "South");
    page.step(&mut assets, &vm, &input(RELEASED_RAW, "LeftTrigger"));
    // Menu cancels as it goes down.
    open(&mut page, &mut assets);
    let menu = page.step(&mut assets, &vm, &input("", "Start")).intents;
    let menu_cancelled = on(&page, "pad_bindings");
    // Both sticks' clicks held together for the hold time unbind.
    open(&mut page, &mut assets);
    let mut sticks = page.step(&mut assets, &vm, &input("", "LeftThumb")).intents;
    sticks.extend(
        page.step(&mut assets, &vm, &input("", "RightThumb"))
            .intents,
    );
    let sticks_told = message(&mut page, &vm);
    sticks.extend(
        page.step(&mut assets, &vm, &input(HELD_RAW, "LeftThumb"))
            .intents,
    );
    let sticks_unbound = on(&page, "pad_bindings");
    // Let go before the hold time, they bind nothing, and the entry waits
    // on: LS clicked alone after binds it.
    open(&mut page, &mut assets);
    let mut short = Vec::new();
    for raw in [
        input("", "LeftThumb"),
        input("", "RightThumb"),
        input(RELEASED_RAW, "RightThumb"),
        input(RELEASED_RAW, "LeftThumb"),
    ] {
        short.extend(page.step(&mut assets, &vm, &raw).intents);
    }
    let short_open = on(&page, "key_entry");
    let mut ls = page.step(&mut assets, &vm, &input("", "LeftThumb")).intents;
    ls.extend(
        page.step(&mut assets, &vm, &input(RELEASED_RAW, "LeftThumb"))
            .intents,
    );
    open(&mut page, &mut assets);
    let (.., first) = hold(&mut page, &mut assets, "West");
    // The button Use has asks (`bind_more::Ask`), and A swaps.
    let named = ask_says(&page, &vm);
    let swapped = page.step(&mut assets, &vm, &keys(&[Key::Activate])).intents;
    // The keyboard's tab: Use's entry, on the row the list keeps.
    page = opened("options_keymap", &mut assets, &vm);
    press(&mut page, &mut assets, &vm, "LST_EventList");
    let ignored = page
        .step(&mut assets, &vm, &input(HELD_RAW, "South"))
        .intents;
    let still_open = on(&page, "key_entry");
    let shown = [
        chord_name("RightTrigger:Hold", &vm),
        chord_name("LB+South:Hold", &vm),
    ];
    let setting = |value: &str| vec![Intent::Setting("pad.crouch".into(), value.into())];
    vec![check("key_holds", {
        expect(
            &format!("the opening press let go binds nothing: {stray:?} {stray_open}"),
            stray.is_empty() && stray_open,
        )
        .and_then(|()| {
            expect(
                &format!("B held: {waiting:?} then {held:?}, {east:?}"),
                waiting
                    == "Release now to bind [east]. Keep holding to bind [east] (hold)."
                    && held == "Release to bind [east] (hold)."
                    && east == setting("East:Hold"),
            )
        })
        .and_then(|()| {
            expect(
                &format!("A held beside Jump's click: {south:?}"),
                south == setting("South:Hold"),
            )
        })
        .and_then(|()| {
            expect(
                &format!(
                    "LB held alone {lb_alone:?} ({lb_waiting:?} then {lb_long:?}), LB held then A clicked {lb_click:?}, LB with A held {lb_held:?}"
                ),
                lb_alone == setting("LeftTrigger")
                    && lb_waiting == lb_long
                    && !lb_long.contains("(hold)")
                    && lb_click == setting("LB+South")
                    && lb_held == setting("LB+South:Hold"),
            )
        })
        .and_then(|()| {
            expect(
                &format!(
                    "Menu {menu:?} {menu_cancelled}; sticks held {sticks:?} {sticks_told:?} {sticks_unbound}; \
                     let go early {short:?} {short_open}, then LS {ls:?}"
                ),
                menu.is_empty()
                    && menu_cancelled
                    && sticks == setting("none")
                    && sticks_told == "Keep holding [leftthumb] and [rightthumb] clicks to unbind."
                    && sticks_unbound
                    && short.is_empty()
                    && short_open
                    && ls == setting("LeftThumb"),
            )
        })
        .and_then(|()| {
            expect(
                &format!("Use's hold named, then swapped: {first:?} {named:?} {swapped:?}"),
                first
                    .iter()
                    .all(|intent| !matches!(intent, Intent::Setting(..)))
                    && named
                        == "Use is already on X (hold). Crouch moves to X (hold). Use moves to B."
                    && swapped
                        == vec![
                            Intent::Setting("pad.use".into(), "East".into()),
                            Intent::Setting("pad.crouch".into(), "West:Hold".into()),
                        ],
            )
        })
        .and_then(|()| {
            expect(
                &format!("the keyboard's entry lets a pad's hold be: {ignored:?} {still_open}"),
                ignored.is_empty() && still_open,
            )
        })
        .and_then(|()| {
            expect(
                &format!("held chords shown: {shown:?}"),
                shown == ["RB (hold)".to_string(), "LB+A (hold)".to_string()],
            )
        })
        .map(|()| "stray release, B held, A held, LB held, LB chords, Menu, sticks unbind, Use's hold, keyboard, names".into())
    })]
}

/// With LT as the chord modifier, the entry speaks of LT and treats LB as
/// any other button, on Crouch's row:
/// - The instructions name LT for chords, and both sticks held to unbind.
/// - LB held binds `LeftTrigger:Hold`, a hold like any button's.
/// - LT with A held binds `LeftTrigger2+South:Hold`.
/// - LT held for the hold time and let go alone binds `LeftTrigger2`.
pub(super) fn key_modifier_moved() -> Vec<Check> {
    use crate::screens::key_mapping::{HELD_RAW, PAD_RAW, RELEASED_RAW};
    use crate::vm::KeyRow;
    let mut assets = Fake::new();
    keymap_layouts(&mut assets);
    let row = |action: &str, label: &str, key: &str| KeyRow {
        action: action.into(),
        label: label.into(),
        key: key.into(),
        movement: false,
        shares: Vec::new(),
        ..Default::default()
    };
    let vm = ViewModel {
        pad_keys: vec![
            row("modifier", "Chord modifier", "LeftTrigger2"),
            row("crouch", "Crouch", "East"),
        ],
        pad_names: [
            ("South", "A"),
            ("East", "B"),
            ("LeftTrigger", "LB"),
            ("LeftTrigger2", "LT"),
            ("Start", "Menu"),
            ("LeftThumb", "LS"),
            ("RightThumb", "RS"),
        ]
        .map(|(button, name)| (button.to_string(), name.to_string()))
        .to_vec(),
        pad_kind: "xbox".into(),
        ..ViewModel::default()
    };
    let input = |prefix: &str, button: &str| UiInput {
        raw: vec![format!("{prefix}{PAD_RAW}{button}")],
        ..keys(&[])
    };
    let lines = |page: &mut Stack| entry_lines(page, &vm);
    let mut page = opened("pad_bindings", &mut assets, &vm);
    // Crouch's row, after the modifier and Movement's heading: a click
    // opens it, and Menu cancels it. It keeps the focus from now on.
    page.click_row(
        "LST_EventList",
        crate::screens::key_mapping::PAD_BINDINGS_FROM + 2,
    );
    page.step(&mut assets, &vm, &keys(&[]));
    page.step(&mut assets, &vm, &input("", "Start"));
    let open = |page: &mut Stack, assets: &mut Fake| {
        page.step(assets, &vm, &keys(&[Key::Activate]));
    };
    let hold = |page: &mut Stack, assets: &mut Fake, button: &str| {
        let mut intents = page.step(assets, &vm, &input("", button)).intents;
        intents.extend(page.step(assets, &vm, &input(HELD_RAW, button)).intents);
        intents.extend(page.step(assets, &vm, &input(RELEASED_RAW, button)).intents);
        intents
    };
    open(&mut page, &mut assets);
    let told = lines(&mut page);
    let lb = hold(&mut page, &mut assets, "LeftTrigger");
    open(&mut page, &mut assets);
    page.step(&mut assets, &vm, &input("", "LeftTrigger2"));
    let chord = hold(&mut page, &mut assets, "South");
    page.step(&mut assets, &vm, &input(RELEASED_RAW, "LeftTrigger2"));
    open(&mut page, &mut assets);
    let alone = hold(&mut page, &mut assets, "LeftTrigger2");
    // The chord modifier's own entry: its points say what sets it apart,
    // and a button binds as it goes down.
    page.click_row(
        "LST_EventList",
        crate::screens::key_mapping::PAD_BINDINGS_FROM,
    );
    page.step(&mut assets, &vm, &keys(&[]));
    let modifier_told = lines(&mut page);
    let modifier_set = page
        .step(&mut assets, &vm, &input("", "RightTrigger"))
        .intents;
    let modifier_wanted = [
        "Chord modifier",
        "- Press a button to set it as the chord modifier.",
        "- Hold it with another button for chords.",
        "- It trades bindings with [lefttrigger2].",
        "- [start] cancels.",
        "Now: [lefttrigger2]",
    ];
    let setting = |value: &str| vec![Intent::Setting("pad.crouch".into(), value.into())];
    vec![check("key_modifier_moved", {
        expect(
            &format!("the instructions name LT: {told:?}"),
            told.iter()
                .any(|line| line == "- Hold [lefttrigger2] with a button for a chord.")
                && told
                    .iter()
                    .any(|line| line == "- Hold [leftthumb] + [rightthumb] to unbind.")
                && !told.iter().any(|line| line.contains("[lefttrigger]")),
        )
        .and_then(|()| {
            expect(
                &format!("LB held {lb:?}, LT with A held {chord:?}, LT held alone {alone:?}"),
                lb == setting("LeftTrigger:Hold")
                    && chord == setting("LeftTrigger2+South:Hold")
                    && alone == setting("LeftTrigger2"),
            )
        })
        .and_then(|()| {
            expect(
                &format!("the modifier's entry: {modifier_told:?}, a press {modifier_set:?}"),
                modifier_told
                    .iter()
                    .skip(1)
                    .map(String::as_str)
                    .eq(modifier_wanted.iter().skip(1).copied())
                    && modifier_set
                        == vec![Intent::Setting(
                            "pad.modifier".into(),
                            "RightTrigger".into(),
                        )],
            )
        })
        .map(|()| {
            "LT named, LB an ordinary button, LT chords, LT alone, the modifier's entry".into()
        })
    })]
}

/// The chord modifier unbound:
/// - Both sticks held on its entry unbind it (`pad.modifier` `none`), and a
///   stick's click alone binds as it is let go.
/// - Its row shows a dash, and a chord waiting on it shows
///   "(chord modifier unbound) +" left of its button.
/// - Another action's entry says no chords can be made, and the modifier's
///   says its waiting chords move onto the button chosen.
pub(super) fn key_modifier_unbound() -> Vec<Check> {
    use crate::screens::key_mapping::{
        HELD_RAW, HOLD_WORDS, PAD_BINDINGS_FROM, PAD_RAW, RELEASED_RAW, UNBOUND_MODIFIER_WORDS,
    };
    use crate::vm::KeyRow;
    let mut assets = Fake::new();
    keymap_layouts(&mut assets);
    let row = |action: &str, label: &str, key: &str| KeyRow {
        action: action.into(),
        label: label.into(),
        key: key.into(),
        movement: false,
        shares: Vec::new(),
        ..Default::default()
    };
    let names = [
        ("South", "A"),
        ("East", "B"),
        ("LeftTrigger", "LB"),
        ("Start", "Menu"),
        ("LeftThumb", "LS"),
        ("RightThumb", "RS"),
    ]
    .map(|(button, name)| (button.to_string(), name.to_string()))
    .to_vec();
    let bound = ViewModel {
        pad_keys: vec![
            row("modifier", "Chord modifier", "LeftTrigger"),
            row("crouch", "Crouch", "East"),
        ],
        pad_names: names.clone(),
        pad_kind: "xbox".into(),
        ..ViewModel::default()
    };
    let input = |prefix: &str, button: &str| UiInput {
        raw: vec![format!("{prefix}{PAD_RAW}{button}")],
        ..keys(&[])
    };
    // On the modifier's entry, both sticks held unbind it; one let go
    // first binds nothing, and LS clicked alone binds LS.
    let mut page = opened("pad_bindings", &mut assets, &bound);
    page.click_row("LST_EventList", PAD_BINDINGS_FROM);
    page.step(&mut assets, &bound, &keys(&[]));
    let mut unbind = Vec::new();
    for raw in [
        input("", "LeftThumb"),
        input("", "RightThumb"),
        input(HELD_RAW, "RightThumb"),
    ] {
        unbind.extend(page.step(&mut assets, &bound, &raw).intents);
    }
    let mut page = opened("pad_bindings", &mut assets, &bound);
    page.click_row("LST_EventList", PAD_BINDINGS_FROM);
    page.step(&mut assets, &bound, &keys(&[]));
    let mut ls = page
        .step(&mut assets, &bound, &input("", "LeftThumb"))
        .intents;
    let ls_down = ls.clone();
    ls.extend(
        page.step(&mut assets, &bound, &input(RELEASED_RAW, "LeftThumb"))
            .intents,
    );
    // Unbound: the modifier's row empty, Crouch waiting on it.
    let unbound = ViewModel {
        pad_keys: vec![
            row("modifier", "Chord modifier", "none+LeftTrigger"),
            row("crouch", "Crouch", "none+South:Hold"),
        ],
        pad_names: names,
        pad_kind: "xbox".into(),
        ..ViewModel::default()
    };
    // Cancel, once a binding has changed and Yes is chosen to leave without
    // saving, puts the modifier back unbound on the button it was, first.
    let mut page = opened("pad_bindings", &mut assets, &unbound);
    page.step(&mut assets, &bound, &keys(&[Key::Back]));
    let cancelled = press(&mut page, &mut assets, &bound, "BTN_OK");
    let mut page = opened("pad_bindings", &mut assets, &unbound);
    let shown: Vec<(String, Option<String>, Option<String>)> = page
        .state_of("LST_EventList", &unbound)
        .and_then(|state| state.list)
        .map(|list| {
            list.rows
                .iter()
                .skip(PAD_BINDINGS_FROM)
                .filter(|row| !row.section)
                .map(|row| {
                    (
                        String::from_utf8_lossy(&row.text).into_owned(),
                        row.value
                            .as_deref()
                            .map(|value| String::from_utf8_lossy(value).into_owned()),
                        row.badge.clone(),
                    )
                })
                .collect()
        })
        .unwrap_or_else(Vec::new);
    let waiting_words = format!("{UNBOUND_MODIFIER_WORDS} {HOLD_WORDS}");
    let rows_right = shown.len() == 2
        && shown[0].1.as_deref() == Some(crate::strings::UNBOUND)
        && shown[0].2.is_none()
        && shown[1].1.as_deref() == Some(waiting_words.as_str())
        && shown[1]
            .2
            .as_deref()
            .is_some_and(|badge| badge.ends_with("_south"));
    // Crouch is after the modifier and Movement's heading.
    page.click_row("LST_EventList", PAD_BINDINGS_FROM + 2);
    page.step(&mut assets, &unbound, &keys(&[]));
    let crouch_told = entry_lines(&page, &unbound);
    let mut page = opened("pad_bindings", &mut assets, &unbound);
    page.click_row("LST_EventList", PAD_BINDINGS_FROM);
    page.step(&mut assets, &unbound, &keys(&[]));
    let modifier_told = entry_lines(&page, &unbound);
    let modifier = |value: &str| vec![Intent::Setting("pad.modifier".into(), value.into())];
    vec![check("key_modifier_unbound", {
        expect(
            &format!("both sticks {unbind:?}, LS down {ls_down:?} then let go {ls:?}"),
            // The chord modifier cannot be unbound (review F6): both sticks
            // unbind nothing on its entry.
            !unbind.contains(&Intent::Setting("pad.modifier".into(), "none".into()))
                && ls_down.is_empty()
                && ls.starts_with(&modifier("LeftThumb")),
        )
        .and_then(|()| expect(&format!("rows {shown:?}"), rows_right))
        .and_then(|()| {
            expect(
                // The controller's Back asks what the Layout tab asks
                // (`pad_unsaved`), so no box of its own puts bindings back.
                &format!("Cancel {cancelled:?}"),
                cancelled.is_empty(),
            )
        })
        .and_then(|()| {
            expect(
                &format!("Crouch's entry {crouch_told:?}, the modifier's {modifier_told:?}"),
                crouch_told
                    .iter()
                    .any(|line| line == "- The chord modifier is unbound, so no chords.")
                    && crouch_told
                        .iter()
                        .any(|line| line == "Now: (chord modifier unbound) + [south] (hold)")
                    && modifier_told
                        .iter()
                        .any(|line| line == "- Its waiting chords move onto it.")
                    && modifier_told.iter().any(|line| line == "Now: -"),
            )
        })
        .map(|()| "sticks unbind it, rows and entries say it is unbound".into())
    })]
}

/// Mouse and Keyboard keeps its changes as they are made, and asks nothing
/// on leaving:
/// - With nothing changed, or with a change, Back (a pad's B, Escape) or
///   the Back button closes the page at once and sets nothing.
/// - Discard changes puts every binding back at once, the chord modifier
///   first, with no question, and the page stays.
pub(super) fn key_discard() -> Vec<Check> {
    use crate::vm::KeyRow;
    let mut assets = Fake::new();
    keymap_layouts(&mut assets);
    let row = |action: &str, label: &str, key: &str| KeyRow {
        action: action.into(),
        label: label.into(),
        key: key.into(),
        movement: false,
        shares: Vec::new(),
        ..Default::default()
    };
    let vm = ViewModel {
        keys: vec![row("jump", "Jump", "Space")],
        pad_keys: vec![
            row("modifier", "Chord modifier", "LeftTrigger"),
            row("jump", "Jump", "South"),
        ],
        ..ViewModel::default()
    };
    // The pad's Jump moved to X, and the keyboard's Jump unbound.
    let changed = ViewModel {
        keys: vec![row("jump", "Jump", "")],
        pad_keys: vec![
            row("modifier", "Chord modifier", "LeftTrigger"),
            row("jump", "Jump", "West"),
        ],
        ..ViewModel::default()
    };
    let top = |page: &Stack| page.top().map(|id| id.0);
    let put_back = vec![
        Intent::Setting("pad.modifier".into(), "LeftTrigger".into()),
        Intent::Setting("key.jump".into(), "Space".into()),
        Intent::Setting("pad.jump".into(), "South".into()),
    ];
    // Nothing changed: Back closes at once.
    let mut page = opened("options_keymap", &mut assets, &vm);
    let unchanged = page.step(&mut assets, &vm, &keys(&[Key::Back])).intents;
    let unchanged_top = top(&page);
    // Changed: Back closes at once too, and so does the Back button.
    let mut page = opened("options_keymap", &mut assets, &vm);
    page.step(&mut assets, &changed, &keys(&[]));
    let left = page
        .step(&mut assets, &changed, &keys(&[Key::Back]))
        .intents;
    let left_top = top(&page);
    let mut page = opened("options_keymap", &mut assets, &vm);
    page.step(&mut assets, &changed, &keys(&[]));
    let back_button = press(&mut page, &mut assets, &changed, "BTN_Cancel");
    let back_top = top(&page);
    // Discard changes puts back at once and stays.
    let mut page = opened("options_keymap", &mut assets, &vm);
    page.step(&mut assets, &changed, &keys(&[]));
    let discarded = press(&mut page, &mut assets, &changed, "BTN_Discard");
    let discarded_top = top(&page);
    vec![check("key_discard", {
        expect(
            &format!(
                "unchanged {unchanged:?} {unchanged_top:?}, changed {left:?} {left_top:?}, the Back button {back_button:?} {back_top:?}"
            ),
            unchanged.is_empty()
                && unchanged_top.is_none()
                && left.is_empty()
                && left_top.is_none()
                && back_button.is_empty()
                && back_top.is_none(),
        )
        .and_then(|()| {
            expect(
                &format!("Discard changes {discarded:?} {discarded_top:?}"),
                discarded == put_back && discarded_top == Some("options_keymap"),
            )
        })
        .map(|()| "Back leaves at once, Discard changes puts back at once and stays".into())
    })]
}

/// Rows keep their places, and the keyboard's entry is laid out as the
/// pad's is:
/// - On the Game tab and on the controller's, an action rebound or unbound
///   stays where it was in the list.
/// - The keyboard's entry has its action underlined, its points at the left,
///   a blank line, then what the action is on now.
/// - A mouse button pressed on it binds the mouse button, and Backspace
///   unbinds.
pub(super) fn key_rows_stay() -> Vec<Check> {
    use crate::vm::KeyRow;
    let mut assets = Fake::new();
    keymap_layouts(&mut assets);
    let row = |action: &str, label: &str, key: &str| KeyRow {
        action: action.into(),
        label: label.into(),
        key: key.into(),
        movement: false,
        shares: Vec::new(),
        ..Default::default()
    };
    let with = |jump: &str, crouch: &str, used: &str| ViewModel {
        keys: vec![
            row("jump", "Jump", jump),
            row("crouch", "Crouch", crouch),
            row("use", "Use", used),
        ],
        pad_keys: vec![
            row("modifier", "Chord modifier", "LeftTrigger"),
            row("jump", "Jump", jump),
            row("crouch", "Crouch", crouch),
            row("use", "Use", used),
        ],
        pad_kind: "xbox".into(),
        ..ViewModel::default()
    };
    let before = with("Space", "KeyC", "KeyE");
    // Jump unbound, Crouch moved: neither moves in the list.
    let after = with("", "MouseRight", "KeyE");
    let labels = |page: &Stack, vm: &ViewModel| -> Vec<String> {
        page.state_of("LST_EventList", vm)
            .and_then(|state| state.list)
            .map(|list| {
                list.rows
                    .iter()
                    .map(|row| String::from_utf8_lossy(&row.text).into_owned())
                    .collect()
            })
            .unwrap_or_else(Vec::new)
    };
    let mut page = opened("options_keymap", &mut assets, &before);
    let keys_before = labels(&page, &before);
    let keys_after = labels(&page, &after);
    // The keyboard's entry on Jump, its first row.
    press(&mut page, &mut assets, &before, "LST_EventList");
    let message: Vec<(String, bool, bool)> = page
        .state_of("LB_MESSAGE", &before)
        .and_then(|state| state.list)
        .map(|list| {
            list.rows
                .iter()
                .map(|row| {
                    (
                        String::from_utf8_lossy(&row.text).into_owned(),
                        row.underline,
                        row.left,
                    )
                })
                .collect()
        })
        .unwrap_or_else(Vec::new);
    let raw = |names: &[&str]| UiInput {
        raw: names.iter().map(|name| name.to_string()).collect(),
        ..keys(&[])
    };
    let mouse = page
        .step(&mut assets, &before, &raw(&["MouseRight"]))
        .intents;
    page.step(&mut assets, &before, &keys(&[Key::Activate]));
    let backspace = page
        .step(&mut assets, &before, &raw(&["Backspace"]))
        .intents;
    let page = opened("pad_bindings", &mut assets, &before);
    let pad_before = labels(&page, &before);
    let pad_after = labels(&page, &after);
    let shape_right = message
        .first()
        .is_some_and(|(text, underline, left)| text == "Jump" && *underline && !*left)
        && message
            .iter()
            .filter(|(text, ..)| text.starts_with("- "))
            .all(|(_, underline, left)| *left && !*underline)
        && message
            .iter()
            .filter(|(text, ..)| text.starts_with("- "))
            .count()
            == 3
        && message.iter().any(|(text, ..)| text.is_empty())
        && message.last().is_some_and(|(text, underline, left)| {
            text.starts_with("Now:") && !*underline && !*left
        });
    let setting = |value: &str| Intent::Setting("key.jump".into(), value.into());
    vec![check("key_rows_stay", {
        expect(
            &format!(
                "the Game tab {keys_before:?} then {keys_after:?}, the pad's {pad_before:?} \
                 then {pad_after:?}"
            ),
            !keys_before.is_empty()
                && keys_before == keys_after
                && pad_before.len() > 3
                && pad_before == pad_after,
        )
        .and_then(|()| expect(&format!("the keyboard's entry {message:?}"), shape_right))
        .and_then(|()| {
            expect(
                &format!("Right mouse {mouse:?}, Backspace {backspace:?}"),
                mouse.first() == Some(&setting("MouseRight"))
                    && backspace.first() == Some(&setting("none")),
            )
        })
        .map(|()| {
            "rows stay put; the keyboard's entry laid out, mouse binds, Backspace unbinds".into()
        })
    })]
}

/// On the controller, an action moved off a button it shares goes back onto
/// it beside the action that stayed: Alt attack moved to X, then bound to LT
/// again, binds LT with no clash to confirm, and Aim keeps LT. An action that
/// shares nothing with LT's (Use) is asked (`bind_more::Ask`); B there
/// changes nothing, and a free button then binds at once.
pub(super) fn key_shared_pad() -> Vec<Check> {
    use crate::screens::key_mapping::{PAD_BINDINGS_FROM, PAD_RAW, RELEASED_RAW};
    use crate::vm::KeyRow;
    let row = |action: &str, label: &str, key: &str, shares: &[&str]| KeyRow {
        action: action.into(),
        label: label.into(),
        key: key.into(),
        movement: false,
        shares: shares.iter().map(|share| share.to_string()).collect(),
        ..Default::default()
    };
    let vm = ViewModel {
        pad_keys: vec![
            row("modifier", "Chord modifier", "LeftTrigger", &[]),
            row("alt_attack", "Alt attack", "West", &["block", "aim"]),
            row("aim", "Aim", "LeftTrigger2", &["block", "alt_attack"]),
            row("use", "Use", "North", &[]),
        ],
        pad_kind: "xbox".into(),
        ..ViewModel::default()
    };
    let input = |prefix: &str, button: &str| UiInput {
        raw: vec![format!("{prefix}{PAD_RAW}{button}")],
        ..keys(&[])
    };
    let click = |page: &mut Stack, assets: &mut Fake, button: &str| {
        let mut intents = page.step(assets, &vm, &input("", button)).intents;
        intents.extend(page.step(assets, &vm, &input(RELEASED_RAW, button)).intents);
        intents
    };
    let open = |index: usize| {
        let mut assets = Fake::new();
        keymap_layouts(&mut assets);
        let mut page = opened("pad_bindings", &mut assets, &vm);
        page.click_row("LST_EventList", PAD_BINDINGS_FROM + index);
        page.step(&mut assets, &vm, &keys(&[]));
        (page, assets)
    };
    // Alt attack is after the modifier and Combat's heading, and Use after
    // Aim and Interaction's heading.
    let (mut page, mut assets_alt) = open(2);
    let alt = click(&mut page, &mut assets_alt, "LeftTrigger2");
    let alt_closed = page.top().map(|id| id.0) == Some("pad_bindings");
    let (mut page, mut assets_use) = open(5);
    let used = click(&mut page, &mut assets_use, "LeftTrigger2");
    let use_asks = page.top().map(|id| id.0) == Some(crate::screens::bind_more::ASK)
        && ask_says(&page, &vm).starts_with("Aim is already on");
    // B on the question changes nothing; a free button then binds at once.
    let other_first = page
        .step(&mut assets_use, &vm, &keys(&[Key::Back]))
        .intents
        .into_iter()
        .filter(|intent| matches!(intent, Intent::Setting(..)))
        .collect::<Vec<_>>();
    let other_asks = page.top().map(|id| id.0) == Some("pad_bindings");
    page.step(&mut assets_use, &vm, &keys(&[Key::Activate]));
    let other_again = click(&mut page, &mut assets_use, "South");
    vec![check("key_shared_pad", {
        expect(
            &format!("Alt attack back on LT: {alt:?}, closed {alt_closed}"),
            alt == [Intent::Setting(
                "pad.alt_attack".into(),
                "LeftTrigger2".into(),
            )] && alt_closed,
        )
        .and_then(|()| {
            expect(
                &format!("Use onto LT: {used:?}, asks to swap {use_asks}"),
                used.is_empty() && use_asks,
            )
        })
        .and_then(|()| {
            expect(
                &format!("A then: first {other_first:?}, asks {other_asks}, again {other_again:?}"),
                other_first.is_empty()
                    && other_asks
                    && other_again == [Intent::Setting("pad.use".into(), "South".into())],
            )
        })
        .map(|()| {
            "Alt attack goes back beside Aim; Use is asked to swap, and a different button after \
             is asked about too"
                .into()
        })
    })]
}

/// On the keyboard, a key other actions have is asked about, and once the
/// entry is asking, a different key is asked about too, even a free one:
/// only the same key pressed twice binds.
pub(super) fn key_confirm_twice() -> Vec<Check> {
    use crate::vm::KeyRow;
    let row = |action: &str, label: &str, key: &str| KeyRow {
        action: action.into(),
        label: label.into(),
        key: key.into(),
        movement: false,
        shares: Vec::new(),
        ..Default::default()
    };
    let vm = ViewModel {
        keys: vec![
            row("jump", "Jump", "Space"),
            row("crouch", "Crouch", "KeyC"),
            row("use", "Use", "KeyE"),
        ],
        ..ViewModel::default()
    };
    let mut assets = Fake::new();
    keymap_layouts(&mut assets);
    let mut page = opened("options_keymap", &mut assets, &vm);
    // The entry on Jump, the first row.
    press(&mut page, &mut assets, &vm, "LST_EventList");
    let lines = |page: &Stack| -> String {
        page.state_of("LB_MESSAGE", &vm)
            .and_then(|state| state.list)
            .map(|list| {
                list.rows
                    .iter()
                    .map(|row| String::from_utf8_lossy(&row.text).into_owned())
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .unwrap_or_else(String::new)
    };
    let mut steps = Vec::new();
    for key in ["KeyC", "KeyQ", "KeyE", "KeyQ", "KeyQ"] {
        let input = UiInput {
            raw: vec![key.to_string()],
            ..keys(&[])
        };
        let intents = page.step(&mut assets, &vm, &input).intents;
        steps.push((key, intents, lines(&page)));
    }
    let asked = |at: usize, words: &str| steps[at].1.is_empty() && steps[at].2.contains(words);
    let bound = steps[4].1 == [Intent::Setting("key.jump".into(), "KeyQ".into())];
    vec![check("key_confirm_twice", {
        expect(
            &format!("C, Q, E, Q, Q on Jump: {steps:?}"),
            asked(0, "again to swap")
                && asked(1, "is free")
                && asked(2, "again to swap")
                && asked(3, "is free")
                && bound,
        )
        .map(|()| "only the same key twice binds once the entry is asking".into())
    })]
}

/// The key entry's lines as words, each button's picture as its name in
/// brackets (`[east]`, `[lb+south]`) after its picture's. The blank line
/// between the instructions and what the entry says is left out.
fn entry_lines(page: &Stack, vm: &ViewModel) -> Vec<String> {
    page.state_of("LB_MESSAGE", vm)
        .and_then(|state| state.list)
        .map(|list| {
            list.rows
                .iter()
                .map(|row| {
                    let mut buttons = row
                        .buttons
                        .iter()
                        .map(|name| name.rsplit_once('_').map_or(name.as_str(), |(_, b)| b));
                    let mut line = String::new();
                    for letter in String::from_utf8_lossy(&row.text).chars() {
                        if letter == char::from(crate::paint::BUTTON_MARK) {
                            line += &format!("[{}]", buttons.next().unwrap_or("?"));
                        } else {
                            line.push(letter);
                        }
                    }
                    line
                })
                .filter(|line| !line.is_empty())
                .collect()
        })
        .unwrap_or_else(Vec::new)
}

/// What a pad's key entry says after its title and its five points.
/// What the question a button another action has asks says
/// (`bind_more::Ask`): its lines joined with spaces.
pub(super) fn ask_says(page: &Stack, vm: &ViewModel) -> String {
    let said = |tag: &str| {
        let Some(state) = page.state_of(tag, vm) else {
            return String::new();
        };
        match (state.list, state.text) {
            (Some(list), _) => (list.rows.iter())
                .map(|row| String::from_utf8_lossy(&row.text).into_owned())
                .collect::<Vec<_>>()
                .join(" "),
            (None, Some(text)) => String::from_utf8_lossy(&text).replace('\n', " "),
            _ => String::new(),
        }
    };
    // The question, then the result line under the answers.
    [said("LB_MESSAGE"), said(crate::screens::bind_more::RESULT)]
        .iter()
        .filter(|words| !words.is_empty())
        .cloned()
        .collect::<Vec<_>>()
        .join(" ")
}

fn entry_says(page: &Stack, vm: &ViewModel) -> String {
    entry_lines(page, vm)
        .get(6..)
        .map(|lines| lines.join(" "))
        .unwrap_or_else(String::new)
}

/// The character page opens on Close, and Stance's and AI Style's tips
/// show wherever the player steers the focus to them:
/// - Opened before the member's sheet has come, it rests on Close, and
///   stays there as the sheet comes. No tip shows.
/// - Right to Stance shows its tip, and Right to AI Style shows AI Style's.
/// - The player's own character shown (the pad's X), AI Style is hidden and
///   the focus goes to Close, where no tip shows.
/// - The mouse moved onto Stance shows its tip too.
pub(super) fn character_stance_tip() -> Vec<Check> {
    use crate::vm::CharacterView;
    let mut assets = Fake::new();
    // The tips' font, so that a tip is drawn.
    assets.fonts.insert("dialogfont16x16");
    assets.layouts.insert("top", bar());
    let controls = vec![
        button("BTN_EXIT", [75, 516, 120, 28], b"Close"),
        button("LBL_3DCHAR", [84, 134, 310, 360], b""),
    ];
    assets.layouts.insert("character", root(800, 600, controls));
    let vm_of = |style: Option<u8>| ViewModel {
        character: Some(CharacterView {
            id: 7,
            ai_style: style,
            stance_setting: Some("saber.stance.seat0".into()),
            ..CharacterView::default()
        }),
        stances: vec![("_humanoid_kotor".to_string(), "KOTOR Jedi".to_string())],
        session_rules: Some(crate::vm::DUEL_RULES.to_string()),
        ..ViewModel::default()
    };
    let (early, companion, own) = (ViewModel::default(), vm_of(Some(0)), vm_of(None));
    // The focus after a frame of `input`, and the quads drawn.
    let seen = |stack: &mut Stack, assets: &mut Fake, vm: &ViewModel, input: &UiInput| {
        let frame = stack.step(assets, vm, input);
        let count: usize = frame.layers.iter().map(|layer| layer.quads.len()).sum();
        (stack.focused().map(str::to_string), count)
    };
    let mut stack = opened("character", &mut assets, &early);
    let before = stack.focused().map(str::to_string);
    seen(&mut stack, &mut assets, &companion, &keys(&[]));
    let opened_on = seen(&mut stack, &mut assets, &companion, &keys(&[]));
    let stance = seen(&mut stack, &mut assets, &companion, &keys(&[Key::Right]));
    let style = seen(&mut stack, &mut assets, &companion, &keys(&[Key::Right]));
    seen(&mut stack, &mut assets, &own, &keys(&[]));
    let switched = seen(&mut stack, &mut assets, &own, &keys(&[]));
    // The mouse moved onto Stance's middle (the layout fills the window).
    let hovered = stack.extent_of("BTN_STANCE").map(|at| {
        let input = UiInput {
            pointer: Some([
                (at.left + at.width / 2) as f32,
                (at.top + at.height / 2) as f32,
            ]),
            moved: true,
            ..keys(&[])
        };
        seen(&mut stack, &mut assets, &own, &input)
    });
    let at = |tag: &str| Some(tag.to_string());
    vec![check("character_stance_tip", {
        expect(
            &format!("rests on Close before and after the sheet: {before:?} {opened_on:?}"),
            before == at("BTN_EXIT") && opened_on.0 == at("BTN_EXIT"),
        )
        .and_then(|()| {
            expect(
                &format!("Right to Stance, then AI Style, each with its tip: {stance:?} {style:?}, Close {opened_on:?}"),
                stance.0 == at("BTN_STANCE")
                    && style.0 == at("BTN_AISTYLE")
                    && stance.1 > opened_on.1
                    && style.1 > opened_on.1,
            )
        })
        .and_then(|()| {
            expect(
                &format!("AI Style hidden, to Close: {switched:?}"),
                switched.0 == at("BTN_EXIT"),
            )
        })
        .and_then(|()| {
            expect(
                &format!("the mouse onto Stance shows its tip: {hovered:?}"),
                hovered.is_some_and(|(focus, count)| focus == at("BTN_STANCE") && count > switched.1),
            )
        })
        .map(|()| "opens on Close, the tips shown where the player steers".into())
    })]
}

/// The abilities page opens on Action bar, its list's chosen row drawn
/// unlit and its right side (the chosen row's name) empty. From Action bar,
/// Up goes to the list's last row and Down round to its first, whichever
/// row was last chosen; the row lights and its name shows. With the focus
/// back on Action bar, the name stays. For a member with no skills, Up and
/// Down leave the focus on Action bar.
pub(super) fn abilities_bar_top() -> Vec<Check> {
    use crate::vm::{CharacterView, Entry};
    let mut assets = Fake::new();
    assets.layouts.insert("top", bar());
    let mut list = button("LB_ABILITY", [20, 20, 200, 240], b"");
    list.kind = Kind::ListBox;
    list.proto = Some(Box::new(button("PROTOITEM", [0, 0, 200, 40], b"")));
    let name = Control {
        kind: Kind::Label,
        ..button("LBL_NAME", [300, 20, 200, 30], b"")
    };
    let controls = vec![list, button("BTN_EXIT", [20, 400, 100, 28], b"Close"), name];
    assets.layouts.insert("abilities", root(640, 480, controls));
    let named = |name: &str| Entry {
        name: name.as_bytes().to_vec(),
        ..Entry::default()
    };
    let vm = ViewModel {
        character: Some(CharacterView {
            skills: ["Computer Use", "Demolitions", "Stealth"]
                .map(named)
                .to_vec(),
            ..CharacterView::default()
        }),
        ..ViewModel::default()
    };
    let lit = |stack: &Stack| {
        let list = stack
            .state_of("LB_ABILITY", &vm)
            .and_then(|state| state.list);
        let name = (stack.state_of("LBL_NAME", &vm))
            .and_then(|state| state.text)
            .map_or_else(String::new, |text| {
                String::from_utf8_lossy(&text).into_owned()
            });
        (
            stack.focused().map(str::to_string),
            list.and_then(|list| list.selected),
            name,
        )
    };
    let mut stack = opened("abilities", &mut assets, &vm);
    stack.step(&mut assets, &vm, &keys(&[]));
    let opening = lit(&stack);
    stack.step(&mut assets, &vm, &keys(&[Key::Up]));
    let up = lit(&stack);
    // Up a row to Demolitions, then down past Stealth out of the list, and
    // across to Action bar if that came to Close.
    for key in [Key::Up, Key::Down, Key::Down] {
        stack.step(&mut assets, &vm, &keys(&[key]));
    }
    if stack.focused() == Some("BTN_EXIT") {
        stack.step(&mut assets, &vm, &keys(&[Key::Right]));
    }
    let bar = lit(&stack);
    stack.step(&mut assets, &vm, &keys(&[Key::Down]));
    let down = lit(&stack);
    // A member with nine skills, six rows shown: Up from Action bar comes
    // to the ninth, scrolled into view.
    let nine = ViewModel {
        character: Some(CharacterView {
            skills: (1..=9).map(|n| named(&format!("Skill {n}"))).collect(),
            ..CharacterView::default()
        }),
        ..ViewModel::default()
    };
    let mut long = opened("abilities", &mut assets, &nine);
    long.step(&mut assets, &nine, &keys(&[]));
    long.step(&mut assets, &nine, &keys(&[Key::Up]));
    // The first row shown and the cursor's row, as the stack keeps them.
    let scrolled = long.list_at("LB_ABILITY");
    // A member with no skills: an empty list.
    let none = ViewModel {
        character: Some(CharacterView::default()),
        ..ViewModel::default()
    };
    let mut bare = opened("abilities", &mut assets, &none);
    bare.step(&mut assets, &none, &keys(&[]));
    let mut empty = Vec::new();
    for key in [Key::Up, Key::Down] {
        empty.push(bare.focused().map(str::to_string));
        bare.step(&mut assets, &none, &keys(&[key]));
    }
    empty.push(bare.focused().map(str::to_string));
    let at =
        |tag: &str, row: Option<usize>, name: &str| (Some(tag.to_string()), row, name.to_string());
    vec![check("abilities_bar_top", {
        expect(
            &format!("opens on Action bar, no row lit, nothing on the right: {opening:?}"),
            opening == at("BTN_ACTIONBAR", None, ""),
        )
        .and_then(|()| {
            expect(
                &format!("Up from Action bar comes to the last row: {up:?}"),
                up == at("LB_ABILITY", Some(2), "Stealth"),
            )
        })
        .and_then(|()| {
            expect(
                &format!("back on Action bar, no row lit, its name kept: {bar:?}"),
                bar == at("BTN_ACTIONBAR", None, "Stealth"),
            )
        })
        .and_then(|()| {
            expect(
                &format!("Down from Action bar comes round to the first row: {down:?}"),
                down == at("LB_ABILITY", Some(0), "Computer Use"),
            )
        })
        .and_then(|()| {
            expect(
                &format!("nine rows, six shown: the ninth chosen and in view: {scrolled:?}"),
                scrolled.is_some_and(|(first, row)| row == 8 && first > 0 && first <= 8),
            )
        })
        .and_then(|()| {
            expect(
                &format!("with no skills, Up and Down stay on Action bar: {empty:?}"),
                empty == vec![Some("BTN_ACTIONBAR".to_string()); 3],
            )
        })
        .map(|()| {
            "empty on the right until the list is reached; Up to its last row, Down to its first"
                .into()
        })
    })]
}

/// The triggers turn the abilities page's filter (Skills, Powers, Feats)
/// and leave the highlight where it was:
/// - On Action bar, it stays there.
/// - On a skill's row, it stays on the list, at the first power.
/// - Turned to Feats, which the member has none of, it goes to Action bar.
pub(super) fn abilities_filter_keeps_focus() -> Vec<Check> {
    use crate::vm::{CharacterView, Entry};
    let mut assets = Fake::new();
    assets.layouts.insert("top", bar());
    let mut list = button("LB_ABILITY", [20, 60, 200, 200], b"");
    list.kind = Kind::ListBox;
    list.proto = Some(Box::new(button("PROTOITEM", [0, 0, 200, 40], b"")));
    let name = Control {
        kind: Kind::Label,
        ..button("LBL_NAME", [300, 60, 200, 30], b"")
    };
    let controls = vec![
        button("BTN_SKILLS", [20, 20, 60, 20], b"Skills"),
        button("BTN_POWERS", [90, 20, 60, 20], b"Powers"),
        button("BTN_FEATS", [160, 20, 60, 20], b"Feats"),
        list,
        button("BTN_EXIT", [20, 400, 100, 28], b"Close"),
        name,
    ];
    assets.layouts.insert("abilities", root(640, 480, controls));
    let named = |name: &str| Entry {
        name: name.as_bytes().to_vec(),
        ..Entry::default()
    };
    let vm = ViewModel {
        character: Some(CharacterView {
            skills: ["Computer Use", "Demolitions", "Stealth"]
                .map(named)
                .to_vec(),
            powers: ["Force Push", "Heal"].map(named).to_vec(),
            ..CharacterView::default()
        }),
        ..ViewModel::default()
    };
    let seen = |stack: &Stack| {
        let filter = ["BTN_SKILLS", "BTN_POWERS", "BTN_FEATS"]
            .into_iter()
            .find(|tag| stack.state_of(tag, &vm).is_some_and(|state| state.selected));
        let row = (stack.state_of("LB_ABILITY", &vm))
            .and_then(|state| state.list)
            .and_then(|list| list.selected);
        let name = (stack.state_of("LBL_NAME", &vm))
            .and_then(|state| state.text)
            .map_or_else(String::new, |text| {
                String::from_utf8_lossy(&text).into_owned()
            });
        (filter, stack.focused().map(str::to_string), row, name)
    };
    let mut stack = opened("abilities", &mut assets, &vm);
    stack.step(&mut assets, &vm, &keys(&[]));
    stack.step(&mut assets, &vm, &keys(&[Key::NextPage]));
    let on_bar = seen(&stack);
    // Back to Skills, Up to its last row, then on to Powers.
    for key in [Key::PrevPage, Key::Up, Key::NextPage] {
        stack.step(&mut assets, &vm, &keys(&[key]));
    }
    let on_row = seen(&stack);
    stack.step(&mut assets, &vm, &keys(&[Key::NextPage]));
    let on_empty = seen(&stack);
    let at = |filter: &'static str, focus: &str, row: Option<usize>, name: &str| {
        (Some(filter), Some(focus.to_string()), row, name.to_string())
    };
    vec![check("abilities_filter_keeps_focus", {
        expect(
            &format!("on Action bar, Powers shown and the highlight kept: {on_bar:?}"),
            on_bar == at("BTN_POWERS", "BTN_ACTIONBAR", None, ""),
        )
        .and_then(|()| {
            expect(
                &format!("on a skill, Powers shown from its first row: {on_row:?}"),
                on_row == at("BTN_POWERS", "LB_ABILITY", Some(0), "Force Push"),
            )
        })
        .and_then(|()| {
            expect(
                &format!("on to Feats, none, the highlight to Action bar: {on_empty:?}"),
                on_empty == at("BTN_FEATS", "BTN_ACTIONBAR", None, ""),
            )
        })
        .map(|()| "the triggers turn the filter and keep the highlight off the filter".into())
    })]
}

/// On an in-game page, the pad never steps to the menu bar's tabs (the
/// bumpers turn the pages) nor to the character page's alignment bar,
/// which only shows the alignment: Up, Left and Right from Close leave the
/// focus on Close. The mouse still clicks a tab, which turns to its page.
pub(super) fn pad_skips_tab_bar() -> Vec<Check> {
    let mut assets = Fake::new();
    assets.layouts.insert("top", bar());
    let alignment = Control {
        kind: Kind::Slider,
        ..button("SLD_ALIGN", [100, 150, 40, 200], b"")
    };
    let controls = vec![button("BTN_EXIT", [75, 420, 120, 28], b"Close"), alignment];
    assets.layouts.insert("character", root(640, 480, controls));
    assets.layouts.insert("equip", root(640, 480, Vec::new()));
    let vm = ViewModel {
        character: Some(crate::vm::CharacterView::default()),
        ..ViewModel::default()
    };
    let mut stack = opened("character", &mut assets, &vm);
    stack.step(&mut assets, &vm, &keys(&[]));
    let mut seen = vec![stack.focused().map(str::to_string)];
    for key in [Key::Up, Key::Left, Key::Right, Key::Up] {
        stack.step(&mut assets, &vm, &keys(&[key]));
        seen.push(stack.focused().map(str::to_string));
    }
    // A click on the Equip tab (the 640 × 480 layout centred in the
    // 800 × 600 window).
    let click = UiInput {
        pointer: Some([77.0 + 26.0 + 80.0, 43.0 + 20.0 + 60.0]),
        moved: true,
        click: true,
        ..keys(&[])
    };
    stack.step(&mut assets, &vm, &click);
    stack.step(&mut assets, &vm, &keys(&[]));
    let page = stack.top().map(|screen| screen.0.to_string());
    vec![check("pad_skips_tab_bar", {
        expect(
            &format!("the focus stays on Close: {seen:?}"),
            seen.iter().all(|tag| tag.as_deref() == Some("BTN_EXIT")),
        )
        .and_then(|()| {
            expect(
                &format!("a click on the Equip tab turns to it: {page:?}"),
                page.as_deref() == Some("equip"),
            )
        })
        .map(|()| "the pad keeps off the tabs and the alignment bar; the mouse clicks a tab".into())
    })]
}

/// Another member shown on the character page (the pad's X) reshapes the
/// row in the same frame: Stance has the whole row for the player's own
/// character, which has no AI Style, and half of it beside a companion's
/// AI Style. The focus stays where it was, on Close here.
pub(super) fn character_member_switch() -> Vec<Check> {
    use crate::vm::CharacterView;
    let mut assets = Fake::new();
    assets.layouts.insert("top", bar());
    let controls = vec![
        button("BTN_EXIT", [75, 516, 120, 28], b"Close"),
        button("LBL_3DCHAR", [84, 134, 310, 360], b""),
    ];
    assets.layouts.insert("character", root(800, 600, controls));
    let vm_of = |style: Option<u8>| ViewModel {
        character: Some(CharacterView {
            id: 7,
            ai_style: style,
            stance_setting: Some("stance".into()),
            ..CharacterView::default()
        }),
        ..ViewModel::default()
    };
    let (own, companion) = (vm_of(None), vm_of(Some(0)));
    let mut stack = opened("character", &mut assets, &own);
    // The pointer moved off the page: the player has touched the menu, so
    // the focus is the player's.
    let moved = UiInput {
        moved: true,
        ..keys(&[])
    };
    stack.step(&mut assets, &own, &moved);
    let rest = stack.focused().map(str::to_string);
    let right = |stack: &Stack| {
        stack
            .extent_of("BTN_STANCE")
            .map(|stance| stance.left + stance.width)
    };
    let whole = right(&stack);
    stack.step(&mut assets, &companion, &keys(&[]));
    let (half, on_companion) = (right(&stack), stack.focused().map(str::to_string));
    stack.step(&mut assets, &own, &keys(&[]));
    let (back, on_own) = (right(&stack), stack.focused().map(str::to_string));
    let edge = Some(84 + 310);
    vec![check("character_member_switch", {
        expect(
            &format!("rests on Close: {rest:?}"),
            rest.as_deref() == Some("BTN_EXIT"),
        )
        .and_then(|()| expect(&format!("the whole row alone: {whole:?}"), whole == edge))
        .and_then(|()| {
            expect(
                &format!("half the row beside AI Style: {half:?}"),
                half.is_some_and(|right| right < 84 + 310),
            )
        })
        .and_then(|()| expect(&format!("the whole row again: {back:?}"), back == edge))
        .and_then(|()| {
            expect(
                &format!("the focus stays on Close: {on_companion:?}, {on_own:?}"),
                [&on_companion, &on_own]
                    .iter()
                    .all(|tag| tag.as_deref() == Some("BTN_EXIT")),
            )
        })
        .map(|()| "the row reshaped for each member, the focus kept".into())
    })]
}

/// Mouse and Keyboard's layout file, each KOTOR part it copies a bare
/// control where KOTOR 2 has it: the key mapping's tabs and the bar they
/// stand on, and the rest by their kind.
fn mouse_keyboard_file() -> Result<Gui, String> {
    use crate::layout_files::{Tokens, parse, standalone_gui, standalone_text};
    let name = "kjk:mouse_keyboard";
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
        let extent = match tag {
            "BTN_Filter_Move" => [144, 104, 140, 22],
            "BTN_Filter_Game" => [330, 104, 140, 22],
            "LBL_BAR1" => [61, 105, 678, 14],
            _ => [0, 0, 10, 10],
        };
        let mut control = button(tag, extent, b"");
        control.kind = match tag {
            "LST_EventList" | "LB_DESC" => Kind::ListBox,
            "SLI_MOUSESEN" => Kind::Slider,
            "CB_REVBUTTONS" => Kind::CheckBox,
            tag if tag.starts_with("BTN_") => Kind::Button,
            _ => Kind::Label,
        };
        control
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

/// Mouse and Keyboard (`key_mapping`), the one screen for the mouse's
/// settings and the keyboard's and mouse's bindings:
/// - The gameplay page has one button for it, the layout's Mouse Settings
///   button, worded "Keyboard and Mouse". The layout's Key Mapping button
///   is hidden. The button to the controller menu says "Controller".
/// - Its layout file has two tabs, Bindings and Settings, as far apart as
///   the controller menu's tabs are and centred on the tab row.
/// - It opens on Bindings. That tab lists every action once, each under a
///   section's heading, the headings in the table's order. A heading has a
///   rule under it and the focus passes over it.
/// - The controller's list has the same headings in the same order, after
///   its preset line and its Save row.
/// - The bumpers step the two tabs. Settings hides the list and shows the
///   mouse's rows, which set what the Mouse Settings page's set.
///   `options_mouse` opens the screen on Settings.
/// - Default resets the shown tab alone.
/// - After one of the mouse's settings changed, Discard changes puts the
///   setting back at once, and Back leaves with nothing asked.
pub(super) fn mouse_keyboard() -> Vec<Check> {
    use crate::screens::key_mapping::{SECTIONS, TAB_BINDINGS, TAB_SETTINGS};
    use crate::vm::KeyRow;
    let mut assets = Fake::new();
    keymap_layouts(&mut assets);
    assets.layouts.insert(
        "optgameplay",
        root(
            640,
            480,
            vec![
                linked("BTN_DIFFICULTY", 6, 60, -1, -1),
                linked("BTN_MOUSE", 13, 300, -1, -1),
                linked("BTN_KEYMAP", 12, 340, -1, -1),
                linked("BTN_BACK", 10, 400, -1, -1),
            ],
        ),
    );
    let row = |action: &str, key: &str| KeyRow {
        action: action.into(),
        label: action.into(),
        key: key.into(),
        ..KeyRow::default()
    };
    // The rows as the settings give them, out of the sections' order, and a
    // mod's name over its one binding.
    let mods = [
        KeyRow {
            label: "A mod".into(),
            ..KeyRow::default()
        },
        row("modkey.a.b", "KeyN"),
    ];
    let mut key_rows = vec![
        row("forward", "KeyW"),
        row("jump", "Space"),
        row("attack", "MouseLeft"),
        row("use", "KeyE"),
        row("stealth", "KeyX"),
        row("map", "KeyM"),
    ];
    key_rows.extend(mods.iter().cloned());
    let settings = |sensitivity: &str| {
        [
            ("mouse.sensitivity".to_string(), sensitivity.to_string()),
            ("camera.invert".to_string(), "false".to_string()),
        ]
        .into_iter()
        .collect()
    };
    let vm = ViewModel {
        settings: settings("0.5"),
        keys: key_rows,
        pad_keys: vec![
            row("modifier", "LeftTrigger"),
            row("jump", "South"),
            row("attack", "West"),
            row("use", "North"),
            row("map", "Select"),
        ],
        ..ViewModel::default()
    };
    // The gameplay page's one button.
    let mut gameplay = opened("options_gameplay", &mut assets, &vm);
    let button_words = gameplay
        .state_of("BTN_MOUSE", &vm)
        .and_then(|state| state.text)
        .map(|text| String::from_utf8_lossy(&text).into_owned());
    let controller_words = gameplay
        .state_of("BTN_DIFFICULTY", &vm)
        .and_then(|state| state.text)
        .map(|text| String::from_utf8_lossy(&text).into_owned());
    let keymap_hidden = gameplay.hidden("BTN_KEYMAP", &vm);
    press(&mut gameplay, &mut assets, &vm, "BTN_MOUSE");
    let button_opens = gameplay.top().map(|id| id.0);
    // The layout file's tabs.
    let file = mouse_keyboard_file();
    let tabs = file.as_ref().map(|gui| {
        let extent = |tag: &str| gui.find(tag).map(|control| control.extent);
        (
            extent(TAB_BINDINGS).map(|at| (at.left, at.width)),
            extent(TAB_SETTINGS).map(|at| (at.left, at.width)),
            extent("LBL_BAR1").map(|at| (at.left, at.width)),
        )
    });
    // KOTOR's key mapping has its tabs 186 pixels apart, as the controller
    // menu keeps them.
    let even = matches!(
        tabs,
        Ok((Some((first, wide)), Some((second, as_wide)), Some((bar, across))))
            if wide == as_wide
                && second - first == 330 - 144
                && first - bar == bar + across - (second + as_wide)
    );
    // The lists.
    let lines = |page: &Stack| -> Vec<(String, bool, bool)> {
        page.state_of("LST_EventList", &vm)
            .and_then(|state| state.list)
            .map(|list| {
                list.rows
                    .iter()
                    .map(|row| {
                        (
                            String::from_utf8_lossy(&row.text).into_owned(),
                            row.section,
                            row.rule,
                        )
                    })
                    .collect()
            })
            .unwrap_or_else(Vec::new)
    };
    let chosen = |page: &Stack| {
        [TAB_BINDINGS, TAB_SETTINGS]
            .map(|tag| page.state_of(tag, &vm).is_some_and(|state| state.selected))
    };
    let mut page = opened("options_keymap", &mut assets, &vm);
    let opens_on = chosen(&page);
    let key_lines = lines(&page);
    let pad_lines = lines(&opened("pad_bindings", &mut assets, &vm));
    let line = |words: &str, heading: bool| (words.to_string(), heading, heading);
    let keys_wanted = vec![
        line("Movement", true),
        line("forward", false),
        line("jump", false),
        line("stealth", false),
        line("Combat", true),
        line("attack", false),
        line("Interaction", true),
        line("use", false),
        line("Menus", true),
        line("map", false),
        line("A mod", true),
        line("modkey.a.b", false),
    ];
    let pad_wanted = vec![
        line("Chords", true),
        line("modifier", false),
        line("Movement", true),
        line("jump", false),
        line("Combat", true),
        line("attack", false),
        line("Interaction", true),
        line("use", false),
        line("Menus", true),
        line("map", false),
    ];
    let headings = |lines: &[(String, bool, bool)]| -> Vec<String> {
        lines
            .iter()
            .filter(|(_, _, rule)| *rule)
            .map(|(words, ..)| words.clone())
            .collect()
    };
    let table: Vec<&str> = SECTIONS.iter().map(|(heading, _)| *heading).collect();
    let shared = |lines: &[(String, bool, bool)], other: &[(String, bool, bool)]| -> Vec<String> {
        let other = headings(other);
        headings(lines)
            .into_iter()
            .filter(|heading| table.contains(&heading.as_str()) && other.contains(heading))
            .collect()
    };
    let same_headings = shared(&key_lines, &pad_lines) == shared(&pad_lines, &key_lines);
    // The focus starts on the first binding and passes over the headings:
    // three steps down from Forward reach Attack, past Combat's heading.
    page.step(&mut assets, &vm, &keys(&[Key::Down, Key::Down, Key::Down]));
    page.step(&mut assets, &vm, &keys(&[Key::Activate]));
    let entry = page.top().map(|id| id.0);
    let rebound = page
        .step(
            &mut assets,
            &vm,
            &UiInput {
                raw: vec!["KeyZ".into()],
                keys: vec![Key::Activate],
                ..keys(&[])
            },
        )
        .intents;
    let default_keys = press(&mut page, &mut assets, &vm, "BTN_Default");
    // The Settings tab.
    page.step(&mut assets, &vm, &keys(&[Key::NextTab]));
    page.step(&mut assets, &vm, &keys(&[]));
    let on_settings = chosen(&page);
    let list_hidden = page.hidden("LST_EventList", &vm);
    let rows_shown = !page.hidden("SLI_MOUSESEN", &vm) && !page.hidden("CB_REVBUTTONS", &vm);
    let focus = page.focused().map(str::to_string);
    let slid = page.step(&mut assets, &vm, &keys(&[Key::Right])).intents;
    let inverted = press(&mut page, &mut assets, &vm, "CB_REVBUTTONS");
    let default_mouse = press(&mut page, &mut assets, &vm, "BTN_Default");
    page.step(&mut assets, &vm, &keys(&[Key::NextTab]));
    let back_on = chosen(&page);
    let rows_hidden = page.hidden("SLI_MOUSESEN", &vm)
        && page.hidden("CB_REVBUTTONS", &vm)
        && page.hidden("LB_DESC", &vm);
    let mouse_route = chosen(&opened("options_mouse", &mut assets, &vm));
    // The sensitivity changed: Discard changes puts it back at once, and
    // Back leaves.
    let changed = ViewModel {
        settings: settings("0.8"),
        ..vm.clone()
    };
    let mut page = opened("options_keymap", &mut assets, &vm);
    page.step(&mut assets, &changed, &keys(&[]));
    let put_back = press(&mut page, &mut assets, &changed, "BTN_Discard");
    let stayed = page.top().map(|id| id.0);
    press(&mut page, &mut assets, &changed, "BTN_Cancel");
    let closed = page.top().map(|id| id.0);
    let setting = |key: &str, value: &str| Intent::Setting(key.into(), value.into());
    vec![check("mouse_keyboard", {
        expect(
            &format!(
                "the gameplay page's one button: {button_words:?} opens {button_opens:?}, Key Mapping hidden {keymap_hidden}, beside {controller_words:?}"
            ),
            button_words.as_deref() == Some("Keyboard and Mouse")
                && controller_words.as_deref() == Some("Controller")
                && button_opens == Some("options_keymap")
                && keymap_hidden,
        )
        .and_then(|()| {
            expect(
                &format!("two tabs, as far apart as the controller's and centred: {tabs:?}"),
                even,
            )
        })
        .and_then(|()| {
            expect(
                &format!("it opens on Bindings {opens_on:?}, its list {key_lines:?}"),
                opens_on == [true, false] && key_lines == keys_wanted,
            )
        })
        .and_then(|()| {
            expect(
                &format!("the controller's list has the same headings: {pad_lines:?}"),
                pad_lines == pad_wanted && same_headings,
            )
        })
        .and_then(|()| {
            expect(
                &format!("the focus passes over a heading: {entry:?} {rebound:?}"),
                entry == Some("key_entry") && rebound == vec![setting("key.attack", "KeyZ")],
            )
        })
        .and_then(|()| {
            expect(
                &format!(
                    "the Settings tab: {on_settings:?}, list hidden {list_hidden}, rows shown {rows_shown}, focus {focus:?}, slid {slid:?}, inverted {inverted:?}"
                ),
                on_settings == [false, true]
                    && list_hidden
                    && rows_shown
                    && focus.as_deref() == Some("SLI_MOUSESEN")
                    && slid == vec![setting("mouse.sensitivity", "0.55")]
                    && inverted == vec![setting("camera.invert", "true")],
            )
        })
        .and_then(|()| {
            expect(
                &format!(
                    "back on Bindings {back_on:?}, rows hidden {rows_hidden}; options_mouse opens on Settings {mouse_route:?}"
                ),
                back_on == [true, false] && rows_hidden && mouse_route == [false, true],
            )
        })
        .and_then(|()| {
            expect(
                &format!("Default resets the shown tab alone: {default_keys:?} {default_mouse:?}"),
                default_keys == vec![setting("reset", "keys")]
                    && default_mouse == vec![setting("reset", "options_mouse")],
            )
        })
        .and_then(|()| {
            expect(
                &format!("Discard changes puts back {put_back:?}, on {stayed:?}; Back then {closed:?}"),
                stayed == Some("options_keymap")
                    && put_back.contains(&setting("mouse.sensitivity", "0.5"))
                    && put_back.contains(&setting("camera.invert", "false"))
                    && closed.is_none(),
            )
        })
        .map(|()| {
            "one button, two tabs, the same headings on both lists, the mouse's rows, Default and Back".into()
        })
    })]
}

/// A binding another action has, asked for by an action that has no
/// binding now, on the Bindings list of the pad and of the keys: the
/// other action is left without one (it has no binding to swap into), and
/// the entry says so rather than offering a swap. On the pad the question
/// offers no Swap there, and a click of its dimmed answer sets nothing: it
/// takes the hold. An action that has a binding still swaps, and says so.
pub(super) fn unbound_clash() -> Vec<Check> {
    use crate::vm::KeyRow;
    let mut assets = Fake::new();
    keymap_layouts(&mut assets);
    let row = |action: &str, label: &str, key: &str| KeyRow {
        action: action.into(),
        label: label.into(),
        key: key.into(),
        movement: false,
        shares: Vec::new(),
        ..Default::default()
    };
    let vm = ViewModel {
        keys: vec![
            row("jump", "Jump", "Space"),
            row("use", "Use", "KeyE"),
            row("report", "Report a bug", ""),
        ],
        pad_keys: vec![
            row("modifier", "Chord modifier", "LeftTrigger"),
            row("jump", "Jump", "South"),
            row("use", "Use", "West"),
            row("report", "Report a bug", ""),
        ],
        pad_names: [("South", "A"), ("West", "X"), ("LeftTrigger", "LB")]
            .map(|(button, name)| (button.to_string(), name.to_string()))
            .to_vec(),
        pad_kind: "xbox".into(),
        ..ViewModel::default()
    };
    let settings = |intents: Vec<Intent>| -> Vec<(String, String)> {
        intents
            .into_iter()
            .filter_map(|intent| match intent {
                Intent::Setting(key, value) => Some((key, value)),
                _ => None,
            })
            .collect()
    };
    // The keys: a line clicked, then `raw` pressed twice.
    let mut keyed = |line: &str, raw: &str| {
        let input = UiInput {
            raw: vec![raw.into()],
            ..keys(&[Key::Activate])
        };
        let mut page = opened("options_keymap", &mut assets, &vm);
        click_line(&mut page, &mut assets, &vm, line);
        page.step(&mut assets, &vm, &input);
        let said = page
            .state_of("LB_MESSAGE", &vm)
            .and_then(|state| state.list?.rows.pop())
            .map(|row| String::from_utf8_lossy(&row.text).into_owned())
            .unwrap_or_else(String::new);
        (said, settings(page.step(&mut assets, &vm, &input).intents))
    };
    let keys_left = keyed("Report a bug", "Space");
    let keys_swap = keyed("Jump", "KeyE");
    // The pad: a line clicked, then the button clicked twice.
    let pad = |raw: String| UiInput {
        raw: vec![raw],
        keys: vec![Key::Activate],
        ..keys(&[])
    };
    let mut padded = |line: &str, button: &str| {
        use crate::screens::key_mapping::{PAD_RAW, RELEASED_RAW};
        let mut page = opened("pad_bindings", &mut assets, &vm);
        click_line(&mut page, &mut assets, &vm, line);
        let mut click = |page: &mut Stack| {
            let mut intents = page
                .step(&mut assets, &vm, &pad(format!("{PAD_RAW}{button}")))
                .intents;
            intents.extend(
                page.step(
                    &mut assets,
                    &vm,
                    &UiInput {
                        raw: vec![format!("{RELEASED_RAW}{PAD_RAW}{button}")],
                        ..keys(&[])
                    },
                )
                .intents,
            );
            intents
        };
        click(&mut page);
        // The button another action has asks (`bind_more::Ask`), and the
        // second click's A swaps; where a swap would leave the other with
        // no button there is no Swap, and a click of the dimmed answer
        // sets nothing (unbinding needs the hold).
        let said = ask_says(&page, &vm);
        (said, settings(click(&mut page)))
    };
    let pad_left = padded("Report a bug", "South");
    let last_words =
        "Jump is already on A. Jump will have no button. Hold Enter to replace anyway.";
    let pad_swap = padded("Use", "South");
    let pair = |key: &str, value: &str| (key.to_string(), value.to_string());
    let wanted = [
        (
            "Jump is already on Space. Press Space again to bind Report a bug to it. Jump will be left without a key.",
            vec![pair("key.jump", "none"), pair("key.report", "Space")],
        ),
        (
            "Use is already on E. Press E again to swap.",
            vec![pair("key.use", "Space"), pair("key.jump", "KeyE")],
        ),
        (last_words, Vec::new()),
        (
            "Jump is already on A. Use moves to A. Jump moves to X.",
            vec![pair("pad.jump", "West"), pair("pad.use", "South")],
        ),
    ];
    let got = [keys_left, keys_swap, pad_left, pad_swap];
    let wrong: Vec<_> = got
        .iter()
        .zip(&wanted)
        .filter(|((said, set), (want, want_set))| said != want || set != want_set)
        .collect();
    vec![check(
        "key_unbound_clash",
        expect(
            &format!("unlike what is wanted: {wrong:?}"),
            wrong.is_empty(),
        )
        .map(|()| "an action with no binding leaves the other without one, and says so; on the pad only by the hold".into()),
    )]
}
