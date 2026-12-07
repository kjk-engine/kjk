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
    for _ in 0..5 {
        let tag = stack.focused().unwrap_or("none").to_string();
        labels.push(
            String::from_utf8_lossy(&stack.text_of(&tag, &vm).unwrap_or(Vec::new())).into_owned(),
        );
        path.push(tag);
        stack.step(&mut assets, &vm, &keys(&[Key::Down]));
    }
    let hidden = ["BTN_WARP", "LB_MODULES", "BTN_EXIT"]
        .iter()
        .all(|tag| stack.hidden(tag, &vm));
    // Down from the last shown button (Exit) goes nowhere shown.
    let quit = stack
        .step(&mut assets, &vm, &keys(&[Key::Activate]))
        .intents;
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
                .map(|()| "five buttons, ours, the model behind".into())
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
        "",
        "  ",
        "a b:29170",
        "h:0",
        "h:70000",
        "steam:spacewar",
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
                    "host, host:port, [v6]:port, steam:<id> and a friend's name only: {valid:?}"
                ),
                valid
                    == [
                        true, true, true, true, true, true, false, false, false, false, false,
                        false,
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
                ..button("LBL_SCREENSHOT", [317, 90, 272, 200], b"")
            },
            Control {
                kind: Kind::Label,
                ..button("LBL_TIMEPLAYED", [317, 296, 272, 20], b"")
            },
            linked("BTN_DELETE", 10, 410, -1, -1),
            linked("BTN_SAVELOAD", 11, 410, -1, -1),
            linked("BTN_BACK", 12, 410, -1, -1),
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
    let used = Some(Some(crate::strings::bytes(crate::strings::CHEATS_USED)));
    // Saving and on the Solo screen, the list's first row is a new save or
    // a new game.
    let down = [Key::Down];
    let got = [
        told("load", &down),
        told("save", &down),
        told("solo", &[Key::Up, Key::Down]),
    ];
    let want = [
        [used.clone(), Some(None)],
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

/// A save is chosen as the cursor comes to it, so a pad's A on it loads,
/// as X (a double click) does.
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
    let x = by_x.step(&mut assets, &vm, &keys(&[Key::Primary])).intents;
    vec![check(
        "pad_saves",
        expect(
            &format!("A loads as X does: {a:?} / {x:?}"),
            !a.is_empty() && a == x,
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
            rows == ["New save", "Quick save", "First steps (from Ana)"],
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
                load_rows == ["Quick save", "First steps (from Ana)"] && loaded == load("quick"),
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
    for key in [Key::Up, Key::Down, Key::Down] {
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
    let tags = |tags: [&str; 3]| tags.map(|tag| Some(tag.to_string())).to_vec();
    vec![check("pad_on_pages", {
        expect(
            &format!("Up and Down follow the page's own links: {walked:?}"),
            walked == tags(["BTN_SAVEGAME", "BTN_GAMEPLAY", "BTN_AUTOPAUSE"]),
        )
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
fn keymap_layouts(assets: &mut Fake) {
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
    assets.layouts.insert("confirm", confirm());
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
    };
    let vm = ViewModel {
        keys: vec![
            row("jump", "Jump", "Space", &[]),
            row("use", "Use", "KeyE", &[]),
        ],
        pad_keys: vec![
            row("modifier", "Chord modifier", "LeftTrigger", &[]),
            row("report", "Report a bug", "", &[]),
            row("jump", "Jump", "South", &[]),
            row("crouch", "Crouch", "East", &["leave_talk"]),
            row("use", "Use", "West", &[]),
            row("leave_talk", "Leave", "North", &["crouch"]),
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
    let on = |stack: &Stack, screen: &str| stack.top().map(|id| id.0) == Some(screen);
    let mut page = opened("options_keymap", &mut assets, &vm);
    press(&mut page, &mut assets, &vm, "BTN_Filter_Mini");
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
    // The tab's button keeps the focus; row 0 is the chord modifier.
    press(&mut page, &mut assets, &vm, "LST_EventList");
    let mod_set = page.step(&mut assets, &vm, &pad("LeftTrigger2")).intents;
    let mod_closed = on(&page, "options_keymap");
    // Step down to Jump (row 1).
    page.step(&mut assets, &vm, &keys(&[Key::Down, Key::Activate]));
    let chorded = page.step(&mut assets, &vm, &pad("LB+South")).intents;
    let chord_closed = on(&page, "options_keymap");
    page.step(&mut assets, &vm, &keys(&[Key::Activate]));
    let first = page.step(&mut assets, &vm, &pad("West")).intents;
    let named = page
        .state_of("LB_MESSAGE", &vm)
        .and_then(|state| state.list?.rows.pop())
        .map(|row| String::from_utf8_lossy(&row.text).into_owned())
        .unwrap_or_else(String::new);
    let swapped = page.step(&mut assets, &vm, &pad("West")).intents;
    page.step(&mut assets, &vm, &keys(&[Key::Down, Key::Activate]));
    let shared = page.step(&mut assets, &vm, &pad("North")).intents;
    // The modifier (LB here) waits. Holding it and pressing A binds LB+A
    // across two frames. Holding it and pressing Menu binds LB+Menu instead
    // of cancelling. Letting it go alone binds LB alone. Any other button,
    // LT among them, binds alone as soon as it is pressed.
    page.step(&mut assets, &vm, &keys(&[Key::Activate]));
    let lb_wait = page.step(&mut assets, &vm, &pad("LeftTrigger")).intents;
    let lb_chord = page.step(&mut assets, &vm, &pad("South")).intents;
    let lb_chord_closed = on(&page, "options_keymap");
    page.step(&mut assets, &vm, &keys(&[Key::Activate]));
    page.step(&mut assets, &vm, &pad("LeftTrigger"));
    let lb_alone = page
        .step(&mut assets, &vm, &released("LeftTrigger"))
        .intents;
    page.step(&mut assets, &vm, &keys(&[Key::Activate]));
    page.step(&mut assets, &vm, &pad("LeftTrigger"));
    let lb_start = page.step(&mut assets, &vm, &pad("Start")).intents;
    page.step(&mut assets, &vm, &keys(&[Key::Activate]));
    let lt_alone = page.step(&mut assets, &vm, &pad("LeftTrigger2")).intents;
    page.step(&mut assets, &vm, &keys(&[Key::Activate]));
    let cancelled = page.step(&mut assets, &vm, &pad("Start")).intents;
    let cancel_closed = on(&page, "options_keymap");
    let reset = press(&mut page, &mut assets, &vm, "BTN_Default");
    press(&mut page, &mut assets, &vm, "BTN_Filter_Move");
    press(&mut page, &mut assets, &vm, "LST_EventList");
    let ignored = page.step(&mut assets, &vm, &pad("South")).intents;
    let still_open = on(&page, "key_entry");
    let shown_lt_chord = crate::screens::key_mapping::chord_name("LeftTrigger2+South", &vm);
    let setting = |key: &str, value: &str| Intent::Setting(key.into(), value.into());
    vec![check("key_rebinding", {
        expect(
            &format!("the pad's tab as its own buttons, the unbound last: {rows:?}"),
            rows == [
                ("Chord modifier".into(), Some("kjkpad_xbox_lefttrigger".into())),
                ("Jump".into(), Some("kjkpad_xbox_south".into())),
                ("Crouch".into(), Some("kjkpad_xbox_east".into())),
                ("Use".into(), Some("kjkpad_xbox_west".into())),
                ("Leave".into(), Some("kjkpad_xbox_north".into())),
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
                    && named == "X is Use's. Press X again to swap them.",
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
                &format!("Default resets the pad alone: {reset:?}"),
                reset == vec![setting("reset", "pad")],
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
        }],
        ..ViewModel::default()
    };
    let raw = |names: &[&str]| UiInput {
        raw: names.iter().map(|name| name.to_string()).collect(),
        ..keys(&[])
    };
    let mut page = opened("options_keymap", &mut assets, &vm);
    press(&mut page, &mut assets, &vm, "BTN_Filter_Game");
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
        }],
        ..ViewModel::default()
    };
    let raw = |names: &[&str]| UiInput {
        raw: names.iter().map(|name| name.to_string()).collect(),
        ..keys(&[])
    };
    let mut page = opened("options_keymap", &mut assets, &vm);
    press(&mut page, &mut assets, &vm, "BTN_Filter_Game");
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
    };
    let vm_with = |block: &str| ViewModel {
        keys: vec![
            row("block", "Block (Advanced rules)", block, "alt_attack"),
            row("alt_attack", "Alt attack", "MouseRight", "block"),
        ],
        ..ViewModel::default()
    };
    let (shared, rebound) = (vm_with("MouseRight"), vm_with("KeyR"));
    let mut page = opened("options_keymap", &mut assets, &shared);
    press(&mut page, &mut assets, &shared, "BTN_Filter_Game");
    let rows: Vec<(String, String)> = page
        .state_of("LST_EventList", &shared)
        .and_then(|state| state.list)
        .map(|list| {
            list.rows
                .iter()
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
    press(&mut page, &mut assets, &rebound, "BTN_Filter_Game");
    press(&mut page, &mut assets, &rebound, "LST_EventList");
    let back = UiInput {
        raw: vec!["MouseRight".into()],
        ..keys(&[Key::Activate])
    };
    let taken = page.step(&mut assets, &rebound, &back).intents;
    // Use on E, and Block, the alternate attack and Aim sharing the right
    // mouse button. The row of `first` is listed first, so the list's first
    // press opens its entry. `raw` is then pressed twice: once to name the
    // clash, and once to swap. The clash's message and the swap's intents.
    let mut swap = |first: &str, raw: &str| {
        let shared = |action: &str, label: &str, others: [&str; 2]| KeyRow {
            shares: others.map(String::from).to_vec(),
            ..row(action, label, "MouseRight", "")
        };
        let mut listed = vec![
            row("use", "Use", "KeyE", ""),
            shared("block", "Block (Advanced rules)", ["alt_attack", "aim"]),
            shared("alt_attack", "Alt attack", ["block", "aim"]),
            shared("aim", "Aim", ["block", "alt_attack"]),
        ];
        listed.sort_by_key(|row| row.action != first);
        let vm = ViewModel {
            keys: listed,
            ..ViewModel::default()
        };
        let input = UiInput {
            raw: vec![raw.into()],
            ..keys(&[Key::Activate])
        };
        let mut page = opened("options_keymap", &mut assets, &vm);
        press(&mut page, &mut assets, &vm, "BTN_Filter_Game");
        press(&mut page, &mut assets, &vm, "LST_EventList");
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
    let moved = swap("use", "MouseRight");
    let moved_wanted = (
        "Right mouse is Block (Advanced rules)'s, Alt attack's and Aim's. Press Right mouse again to swap them."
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
    let aimed = swap("aim", "KeyE");
    let aimed_wanted = (
        "E is Use's. Press E again to bind Aim to it. Use will be left without a key.".to_string(),
        settings(&[("key.use", "none"), ("key.aim", "KeyE")]),
    );
    let wanted_rows: Vec<(String, String)> = [
        ("Block (Advanced rules)", "Right mouse"),
        ("Alt attack", "Right mouse"),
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

/// A pad on a screen (the key mapping): its hints say what each button
/// does there, Menu presses OK, Y Default, the bumpers step its own tabs
/// (it has no menu bar), B cancels.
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
    page.step(&mut assets, &vm, &keys(&[Key::NextTab]));
    // A pad playing, it opened on the controller's tab, the last: on is
    // around, to the first.
    let tabbed = page
        .state_of("BTN_Filter_Move", &vm)
        .is_some_and(|state| state.selected);
    let defaulted = page.step(&mut assets, &vm, &keys(&[Key::Second])).intents;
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
                    vec!["North"],
                    vec!["East"],
                    vec!["Start"],
                    vec!["LeftTrigger", "RightTrigger"],
                ]
                && [0, 2, 4].map(|at| hints[at].1.as_str()) == ["Select", "Cancel", "Tabs"],
        )
        .and_then(|()| expect("the bumpers step its own tabs, around", tabbed))
        .and_then(|()| {
            expect(
                &format!("Y presses Default: {defaulted:?}"),
                defaulted == vec![Intent::Setting("reset".into(), "keys".into())],
            )
        })
        .and_then(|()| {
            expect(
                &format!("Menu presses OK: {:?} closed {closed}", accepted.intents),
                closed,
            )
        })
        .map(|()| "hints, tabs, Default, OK".into())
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
    let mut gameplay = opened("options_gameplay", &mut assets, &vm);
    let greyed = gameplay
        .state_of("CB_LEVELUP", &vm)
        .is_some_and(|state| state.disabled);
    let inverted = press(&mut gameplay, &mut assets, &vm, "CB_INVERTCAM");
    // The gameplay page opens the controller's page from its difficulty
    // button and the sabers' from its reverse box.
    let opens = ["BTN_DIFFICULTY", "CB_REVERSE"].map(|tag| {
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
        .and_then(|()| expect("the level-up box stays greyed", greyed))
        .and_then(|()| {
            expect(
                &format!("the camera inverted: {inverted:?}"),
                inverted == vec![Intent::Setting("camera.invert".into(), "true".into())],
            )
        })
        .and_then(|()| {
            expect(
                &format!("the controller's and sabers' pages open: {opens:?}"),
                opens == [Some("options_controller"), Some("options_sabers")],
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

/// The sound sliders, the unified graphics page's stepped anti-aliasing,
/// shadows, ambient occlusion, anisotropy, gamma, frame rate limit, sharpening,
/// section skipping, contextual greying, and the screen resolution's list.
pub(super) fn display_options() -> Vec<Check> {
    use crate::screens::options::{CLOTH_KEY, FRAME_LIMIT, SHARPENING};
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
    assets.layouts.insert("optfeedback", option_list_layout());
    assets.layouts.insert("optresolution", {
        let mut list = button("LB_RESOLUTIONS", [20, 60, 400, 300], b"");
        list.kind = Kind::ListBox;
        list.proto = Some(Box::new(button("PROTOITEM", [20, 60, 400, 30], b"")));
        root(
            640,
            480,
            vec![
                list,
                linked("BTN_OK", 1, 400, -1, -1),
                linked("BTN_CANCEL", 2, 440, -1, -1),
            ],
        )
    });
    let setting = |key: &str, value: &str| (key.to_string(), value.to_string());
    let choice = |mode: &str, size: &str| DisplayChoice {
        mode: mode.into(),
        size: size.into(),
        label: format!("{mode} {size}"),
        current: size == "1280x720",
    };
    let vm = ViewModel {
        settings: [
            setting("sound.music", "1.00"),
            setting("display.msaa", "4"),
            setting("display.vsync", "true"),
            setting("display.lighting", "enhanced"),
        ]
        .into_iter()
        .collect(),
        displays: vec![
            choice("window", "1920x1080"),
            choice("window", "1280x720"),
            choice("borderless", ""),
        ],
        // A machine without DLSS.
        antialias: [
            "1",
            "2",
            "4",
            "taa",
            "taa_quality",
            "taa_balanced",
            "taa_performance",
            "taa_ultra_performance",
        ]
        .map(String::from)
        .to_vec(),
        ..ViewModel::default()
    };
    let row_text = |page: &Stack, view: &ViewModel, row: usize| {
        option_rows(page, view)
            .get(row)
            .map(|r| String::from_utf8_lossy(&r.text).into_owned())
    };
    let on_row = |view: &ViewModel, row: usize, key: Key| {
        let mut local = Fake::new();
        local.layouts.insert("optfeedback", option_list_layout());
        let mut page = opened("options_graphics", &mut local, view);
        while page.list_at("LB_OPTIONS").map(|(_, r)| r) != Some(row) {
            let before = page.list_at("LB_OPTIONS").map(|(_, r)| r);
            page.step(&mut local, view, &keys(&[Key::Down]));
            if page.list_at("LB_OPTIONS").map(|(_, r)| r) == before {
                break;
            }
        }
        settings_of(&page.step(&mut local, view, &keys(&[key])).intents)
    };
    let mut sound = opened("options_sound", &mut assets, &vm);
    let quieter = sound.step(&mut assets, &vm, &keys(&[Key::Left])).intents;

    // Unified graphics page: row 13 is Anti-Aliasing.
    let graphics = opened("options_graphics", &mut assets, &vm);
    let title = graphics
        .text_of("LBL_TITLE", &vm)
        .map(|text| String::from_utf8_lossy(&text).into_owned());
    let initial_at = graphics.list_at("LB_OPTIONS");
    let shown = row_text(&graphics, &vm, 13);
    let on = on_row(&vm, 13, Key::Activate);
    let back = on_row(&vm, 13, Key::Left);
    let temporal = ViewModel {
        settings: [
            setting("display.msaa", "taa"),
            setting("display.lighting", "enhanced"),
        ]
        .into_iter()
        .collect(),
        ..vm.clone()
    };
    let to_upscaled = on_row(&temporal, 13, Key::Activate);
    let upscaled = ViewModel {
        settings: [setting("display.msaa", "taa_quality")]
            .into_iter()
            .collect(),
        ..temporal.clone()
    };
    let upscaled_shown = row_text(&graphics, &upscaled, 13);
    let smallest = ViewModel {
        settings: [setting("display.msaa", "taa_ultra_performance")]
            .into_iter()
            .collect(),
        ..temporal.clone()
    };
    let past_dlss = on_row(&smallest, 13, Key::Activate);

    // Ambient Occlusion (row 20) under Enhanced + TAA: Off -> Low -> Medium -> High.
    let occlusion_shown = row_text(&graphics, &temporal, 20);
    let occlusion_low = on_row(&temporal, 20, Key::Activate);

    // Anisotropic Filtering (row 35): 16x -> 8x.
    let sharpest = ViewModel {
        settings: [setting("display.anisotropy", "16")].into_iter().collect(),
        ..vm.clone()
    };
    let anisotropy_shown = row_text(&graphics, &sharpest, 35);
    let anisotropy_down = on_row(&sharpest, 35, Key::Left);

    // Shadows (row 18): High steps to Ultra only when ultra_shadows is true.
    let high = ViewModel {
        settings: [setting("display.shadows", "high")].into_iter().collect(),
        ..vm.clone()
    };
    let traces = ViewModel {
        ultra_shadows: true,
        ..high.clone()
    };
    let no_ultra = on_row(&high, 18, Key::Activate);
    let to_ultra = on_row(&traces, 18, Key::Activate);

    // Gamma (row 5): 0.50 -> 100%, steps in 5% (0.05).
    let gamma_shown = row_text(&graphics, &vm, 5);
    let gamma_steps = [on_row(&vm, 5, Key::Left), on_row(&vm, 5, Key::Right)];

    // Frame Limit (row 4) and Sharpening (row 14).
    let limits_shown = ["75", " 60 ", "fast"].map(|value| {
        let view = ViewModel {
            settings: [setting(FRAME_LIMIT, value)].into_iter().collect(),
            ..vm.clone()
        };
        row_text(&graphics, &view, 4)
    });
    let frame_arrows = [
        on_row(&vm, 4, Key::Left),
        on_row(
            &ViewModel {
                settings: [setting(FRAME_LIMIT, "75")].into_iter().collect(),
                ..vm.clone()
            },
            4,
            Key::Left,
        ),
        on_row(
            &ViewModel {
                settings: [setting(FRAME_LIMIT, "75")].into_iter().collect(),
                ..vm.clone()
            },
            4,
            Key::Right,
        ),
    ];
    let sharpen_under_msaa = option_rows(&graphics, &vm)
        .get(14)
        .is_some_and(|r| r.look.greyed)
        && on_row(&vm, 14, Key::Right).is_empty();
    let sharpen_under_taa = !option_rows(&graphics, &temporal)
        .get(14)
        .is_some_and(|r| r.look.greyed)
        && on_row(
            &ViewModel {
                settings: [setting("display.msaa", "taa"), setting(SHARPENING, "0.35")]
                    .into_iter()
                    .collect(),
                ..vm.clone()
            },
            14,
            Key::Right,
        ) == vec![setting(SHARPENING, "0.4")];
    let cloth_shown = row_text(&graphics, &vm, 36);
    let cloth_to_high = on_row(&vm, 36, Key::Right);

    let aa_help = |view: &ViewModel| {
        let mut local = Fake::new();
        local.layouts.insert("optfeedback", option_list_layout());
        let mut page = opened("options_graphics", &mut local, view);
        while page.list_at("LB_OPTIONS").map(|(_, r)| r) != Some(13) {
            let before = page.list_at("LB_OPTIONS").map(|(_, r)| r);
            page.step(&mut local, view, &keys(&[Key::Down]));
            if page.list_at("LB_OPTIONS").map(|(_, r)| r) == before {
                break;
            }
        }
        page.state_of("LB_DESC", view)
            .and_then(|s| s.text)
            .map_or_else(String::new, |b| String::from_utf8_lossy(&b).into_owned())
    };
    let temporal_ao_high = ViewModel {
        settings: [
            setting("display.msaa", "taa_quality"),
            setting("display.lighting", "enhanced"),
            setting("display.ambient_occlusion", "high"),
        ]
        .into_iter()
        .collect(),
        ..vm.clone()
    };
    let msaa_ao_high = ViewModel {
        settings: [
            setting("display.msaa", "4"),
            setting("display.lighting", "enhanced"),
            setting("display.ambient_occlusion", "high"),
        ]
        .into_iter()
        .collect(),
        ..vm.clone()
    };
    let ao_note_shown =
        aa_help(&temporal_ao_high).contains(crate::strings::ANTI_ALIASING_AO_ACTIVE_NOTE);
    let ao_note_hidden_when_ao_off =
        !aa_help(&upscaled).contains(crate::strings::ANTI_ALIASING_AO_ACTIVE_NOTE);
    let ao_note_hidden_when_msaa =
        !aa_help(&msaa_ao_high).contains(crate::strings::ANTI_ALIASING_AO_ACTIVE_NOTE);
    let aa_step_leaves_ao =
        on_row(&msaa_ao_high, 13, Key::Activate) == vec![setting("display.msaa", "taa")];

    // Section navigation + pointer hover/click on section row 0 must skip sections.
    let mut nav = opened("options_graphics", &mut assets, &vm);
    let mut visited = vec![nav.list_at("LB_OPTIONS").map(|(_, r)| r)];
    for _ in 0..8 {
        nav.step(&mut assets, &vm, &keys(&[Key::Down]));
        visited.push(nav.list_at("LB_OPTIONS").map(|(_, r)| r));
    }
    nav.step(&mut assets, &vm, &keys(&[Key::Up]));
    let up_from_7 = nav.list_at("LB_OPTIONS").map(|(_, r)| r);
    // Hover and click on section row 0 (y=115 inside LB_OPTIONS [70..370, 100..300]).
    let mut sec_click = opened("options_graphics", &mut assets, &vm);
    let hover_section = UiInput {
        pointer: Some([150.0, 115.0]),
        moved: true,
        window: (800.0, 600.0),
        ..keys(&[])
    };
    sec_click.step(&mut assets, &vm, &hover_section);
    let after_hover = sec_click.list_at("LB_OPTIONS").map(|(_, r)| r);
    let click_intents = sec_click
        .step(
            &mut assets,
            &vm,
            &UiInput {
                click: true,
                ..hover_section
            },
        )
        .intents;
    let stayed_on_graphics = sec_click.top().map(|s| s.0) == Some("options_graphics");

    // Contextual greying: Classic lighting greys Tonemapper (row 9), PBR (16), Water (27), etc.
    let classic = ViewModel {
        settings: [
            setting("display.lighting", "classic"),
            setting("display.msaa", "taa"),
        ]
        .into_iter()
        .collect(),
        ultra_shadows: true,
        ..vm.clone()
    };
    let classic_rows = option_rows(&graphics, &classic);
    let classic_greyed = [
        9, 16, 17, 19, 20, 21, 22, 23, 24, 25, 27, 28, 29, 30, 31, 32,
    ]
    .into_iter()
    .all(|idx| classic_rows[idx].look.greyed)
        && on_row(&classic, 9, Key::Activate).is_empty()
        && on_row(&classic, 16, Key::Activate).is_empty();
    // Under Enhanced lighting with Shadows at Ultra on a card that traces
    // rays, each anti-aliasing choice greys the rows whose passes it stops:
    // Ambient Occlusion (20), RT Direct Lighting (22), RT Global
    // Illumination (23), Screen-Space Reflections (28) and Volumetrics (30).
    let requirement_rows = [20, 22, 23, 28, 30];
    let greyed_under = |antialias: &str| {
        let view = ViewModel {
            settings: [
                setting("display.lighting", "enhanced"),
                setting("display.shadows", "ultra"),
                setting("display.msaa", antialias),
            ]
            .into_iter()
            .collect(),
            ultra_shadows: true,
            ..vm.clone()
        };
        let rows = option_rows(&graphics, &view);
        requirement_rows.map(|idx| rows[idx].look.greyed)
    };
    let requirements_greyed = [
        ("4", [true; 5]),
        ("1", [true, true, true, false, false]),
        ("taa", [false; 5]),
    ]
    .map(|(antialias, wanted)| greyed_under(antialias) == wanted);

    // Default reset on unified graphics page.
    let mut reset_page = opened("options_graphics", &mut assets, &vm);
    let reset = press(&mut reset_page, &mut assets, &vm, "BTN_DEFAULT");

    let mut resolution = opened("options_resolution", &mut assets, &vm);
    let current = resolution
        .state_of("LB_RESOLUTIONS", &vm)
        .and_then(|state| state.list)
        .and_then(|list| list.selected);
    resolution.step(&mut assets, &vm, &keys(&[Key::Down]));
    resolution.step(&mut assets, &vm, &keys(&[Key::Activate]));
    let applied = press(&mut resolution, &mut assets, &vm, "BTN_OK");
    let ok_closed = resolution.top().is_none();
    let mut pointing = opened("options_resolution", &mut assets, &vm);
    let over_first = UiInput {
        pointer: Some([200.0, 75.0]),
        moved: true,
        window: (640.0, 480.0),
        ..keys(&[])
    };
    let chosen = |stack: &Stack| {
        stack
            .state_of("LB_RESOLUTIONS", &vm)
            .and_then(|state| state.list)
            .and_then(|list| list.selected)
    };
    pointing.step(&mut assets, &vm, &over_first);
    let passed_over = chosen(&pointing);
    pointing.step(
        &mut assets,
        &vm,
        &UiInput {
            click: true,
            ..over_first
        },
    );
    let clicked = chosen(&pointing);
    vec![
        check("display_options", {
            expect(
                &format!("the music down from full: {quieter:?}"),
                quieter == vec![Intent::Setting("sound.music".into(), "0.95".into())],
            )
            .and_then(|()| {
                expect(
                    &format!("graphics title is Graphics: {title:?}"),
                    title.as_deref() == Some(crate::strings::GRAPHICS),
                )
            })
            .and_then(|()| {
                expect(
                    &format!("anti-aliasing shows its choice: {shown:?}"),
                    shown.as_deref() == Some("Anti-Aliasing: 4x"),
                )
            })
            .and_then(|()| {
                expect(
                    &format!("4x steps on to TAA, back to 2x: {on:?} {back:?}"),
                    on == vec![setting("display.msaa", "taa")]
                        && back == vec![setting("display.msaa", "2")],
                )
            })
            .and_then(|()| {
                expect(
                    &format!(
                        "TAA steps on to TAA Quality, which shows so: {to_upscaled:?} {upscaled_shown:?}"
                    ),
                    to_upscaled == vec![setting("display.msaa", "taa_quality")]
                        && upscaled_shown.as_deref() == Some("Anti-Aliasing: TAA Quality"),
                )
            })
            .and_then(|()| {
                expect(
                    &format!(
                        "TAA Ultra Performance steps past unoffered DLSS to Off: {past_dlss:?}"
                    ),
                    past_dlss == vec![setting("display.msaa", "1")],
                )
            })
            .and_then(|()| {
                let shadows = |value: &str| vec![setting("display.shadows", value)];
                expect(
                    &format!(
                        "High steps on to Ultra only where offered: {no_ultra:?} {to_ultra:?}"
                    ),
                    no_ultra == shadows("off") && to_ultra == shadows("ultra"),
                )
            })
            .and_then(|()| {
                expect(
                    &format!(
                        "Ambient Occlusion shows Off and steps to Low: {occlusion_shown:?} {occlusion_low:?}"
                    ),
                    occlusion_shown.as_deref() == Some("Ambient Occlusion: Off")
                        && occlusion_low == vec![setting("display.ambient_occlusion", "low")],
                )
            })
            .and_then(|()| {
                expect(
                    &format!(
                        "Anisotropic Filtering shows 16x and steps down to 8x: {anisotropy_shown:?} {anisotropy_down:?}"
                    ),
                    anisotropy_shown.as_deref() == Some("Anisotropic Filtering: 16x")
                        && anisotropy_down == vec![setting("display.anisotropy", "8")],
                )
            })
            .and_then(|()| {
                expect(
                    &format!("the window in use is chosen: {current:?}"),
                    current == Some(1),
                )
            })
            .and_then(|()| {
                expect(
                    &format!("a row chosen, OK shows it and closes: {applied:?}"),
                    applied
                        == vec![
                            Intent::Setting("display.size".into(), String::new()),
                            Intent::Setting("display.mode".into(), "borderless".into()),
                        ]
                        && ok_closed,
                )
            })
            .and_then(|()| {
                expect(
                    &format!(
                        "the pointer passing over a row leaves the choice, a click chooses it: {passed_over:?} {clicked:?}"
                    ),
                    passed_over == Some(1) && clicked == Some(0),
                )
            })
            .map(|()| {
                "volumes, unified graphics, anti-aliasing, shadows, AO, anisotropy, resolution"
                    .into()
            })
        }),
        check("graphics_sections_and_greying", {
            expect(
                &format!("opens on first non-section row 1: {initial_at:?}"),
                initial_at == Some((0, 1)),
            )
            .and_then(|()| {
                expect(
                    &format!("Down skips section row 6, Up skips back: {visited:?} {up_from_7:?}"),
                    visited == [1, 2, 3, 4, 5, 7, 8, 9, 10].map(Some)
                        && up_from_7 == Some(9),
                )
            })
            .and_then(|()| {
                expect(
                    &format!(
                        "hover/click on section header skips it: {after_hover:?} {click_intents:?} {stayed_on_graphics}"
                    ),
                    after_hover == Some(1) && click_intents.is_empty() && stayed_on_graphics,
                )
            })
            .and_then(|()| {
                expect(
                    &format!("Gamma shows 100% and steps in 5%: {gamma_shown:?} {gamma_steps:?}"),
                    gamma_shown.as_deref() == Some("Gamma: 100%")
                        && gamma_steps
                            == [
                                vec![setting("display.gamma", "0.45")],
                                vec![setting("display.gamma", "0.55")],
                            ],
                )
            })
            .and_then(|()| {
                expect(
                    &format!("Frame limit shown & stepped: {limits_shown:?} {frame_arrows:?}"),
                    limits_shown
                        == [
                            Some("Frame rate limit: 75 FPS".into()),
                            Some("Frame rate limit: 60 FPS".into()),
                            Some("Frame rate limit: Off".into()),
                        ]
                        && frame_arrows
                            == [
                                vec![setting(FRAME_LIMIT, "240")],
                                vec![setting(FRAME_LIMIT, "60")],
                                vec![setting(FRAME_LIMIT, "90")],
                            ],
                )
            })
            .and_then(|()| {
                expect(
                    &format!(
                        "Sharpening greyed under MSAA, active under TAA: {sharpen_under_msaa} {sharpen_under_taa}"
                    ),
                    sharpen_under_msaa && sharpen_under_taa,
                )
            })
            .and_then(|()| {
                expect(
                    &format!(
                        "Classic greys Enhanced rows, and each anti-aliasing greys the passes it stops: {classic_greyed} {requirements_greyed:?}"
                    ),
                    classic_greyed && requirements_greyed.iter().all(|ok| *ok),
                )
            })
            .and_then(|()| {
                expect(
                    &format!("Cloth Physics defaults to Medium and steps to High: {cloth_shown:?} {cloth_to_high:?}"),
                    cloth_shown.as_deref() == Some("Cloth Physics: Medium")
                        && cloth_to_high == vec![setting(CLOTH_KEY, "high")],
                )
            })
            .and_then(|()| {
                expect(
                    &format!("Default resets options_graphics: {reset:?}"),
                    reset == [Intent::Setting("reset".into(), "options_graphics".into())],
                )
            })
            .and_then(|()| {
                expect(
                    &format!(
                        "AA help notes active AO without changing it: shown={ao_note_shown} off={ao_note_hidden_when_ao_off} msaa={ao_note_hidden_when_msaa} leaves_ao={aa_step_leaves_ao}"
                    ),
                    ao_note_shown
                        && ao_note_hidden_when_ao_off
                        && ao_note_hidden_when_msaa
                        && aa_step_leaves_ao,
                )
            })
            .map(|()| "sections skipped, gamma, frame limit, sharpening, contextual greying, reset".into())
        }),
    ]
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
            Intent::Setting(key, value) => Some((key.clone(), value.clone())),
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
    let mut graphics = opened("options_graphics", &mut assets, &vm);
    graphics.step(&mut assets, &vm, &keys(&[Key::Down]));
    graphics.step(&mut assets, &vm, &keys(&[Key::Activate]));
    let reached = graphics.top().map(|screen| screen.0);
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
            &format!("the graphics page opens the Interface page: {reached:?}"),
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
                &format!("stepping and the reticle on non-enemies are on and the one on enemies off while unset: {interaction:?}"),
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
        .map(|()| "camera subpages open, melee gated on unset default, guns enabled on unset default".into())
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
    let rows = |rows: [(&str, bool, bool, bool); 10]| {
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
    ]);
    // Only the damage rows have minus and plus arrows.
    let arrows: Vec<bool> = option_rows(&page, &with)
        .iter()
        .map(|row| row.arrows)
        .collect();
    let activated: Vec<_> = (0..10)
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
                &format!("the nine rows with Movie Duels: {shown_with:?}"),
                shown_with == rows_with,
            )
        })
        .and_then(|()| {
            expect(
                &format!("only the two damage rows have arrows: {arrows:?}"),
                arrows == [[false; 7].as_slice(), &[true; 2], &[false]].concat(),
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

/// A page built as a list (`screens::options::sample_list`) with one row of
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
            owned,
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

/// The character page's Stance: kjk's own button beside Close, as wide as
/// the member's view reaches. It shows the set the member stands in or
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
            .and_then(|()| expect("beside Close, to the member's view's edge", beside))
            .map(|()| {
                "the set a member stands in shown, its pick stepped under MDA with sets, greyed otherwise".into()
            })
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
/// nothing with A and crashed the game with Up. Here the left hand's list
/// takes its first row with A, Up stays in it, and Equip wears that row.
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
    stack.step(&mut assets, &vm, &keys(&[Key::Up, Key::Activate]));
    let raised = press(&mut stack, &mut assets, &vm, "BTN_EQUIP");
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

/// While a controller plays, the setup page shows only the first four
/// slots, in a cross like the face buttons. Slot 0 (A) is at the bottom,
/// slot 1 (B) at the right, slot 2 (X) at the left and slot 3 (Y) at the
/// top. Slots 4 to 9 are not shown. The grid starts below the whole
/// cross. The page opens with the keyboard, switches to a controller and
/// then back, and it shows the row of ten again at the end. The row of ten
/// ends left of the info box.
fn bar_setup_cross() -> Check {
    let (mut stack, mut assets, mut vm) = setup_page(jedi_setup());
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
    let pad_wanted: Vec<bool> = (0..10).map(|at| at < 4).collect();
    let ok = placed && below && fits && pad_slots == pad_wanted && keyboard_slots == [true; 10];
    check(
        "bar_setup_cross",
        if ok {
            Ok(
                "a controller sees four slots in a cross above the grid, the keyboard ten in a row"
                    .into(),
            )
        } else {
            Err(format!(
                "cross placed {placed}, grid below the cross {below}, the row ends at \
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
