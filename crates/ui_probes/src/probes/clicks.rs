//! Keys and clicks over screens: a tab swap drawn the frame it happens, the
//! loot's Take-all key, a terminal's line skipped by a click, an equip slot's
//! double click, a store row's double click buying and selling (K1's
//! question before a dear trade), and the controls' sounds.

use super::chargen::presses;
use super::menus::{keys, root};
use super::paint::{Fake, button};
use super::vm_screens::list;
use super::{Check, check, expect};
use crate::draw::TextureId;
use crate::input::{Key, UiInput};
use crate::intent::{GameAction, GuiSound, Intent, SessionIntent};
use crate::screen::{Frame, Stack};
use crate::vm::{
    CharacterView, ComputerView, Entry, LootRow, LootView, MemberView, Owned, QuestView, SaveView,
    StoreView, ViewModel, Ware,
};

/// Pointer motion at a layout point (the 640 × 480 layouts here are centred in
/// the 800 × 600 window).
pub(super) fn hover(x: f32, y: f32) -> UiInput {
    UiInput {
        pointer: Some([x + 80.0, y + 60.0]),
        moved: true,
        ..keys(&[])
    }
}

/// A click at a layout point (the 640 × 480 layouts here are centred in the
/// 800 × 600 window).
fn click(x: f32, y: f32) -> UiInput {
    UiInput {
        pointer: Some([x + 80.0, y + 60.0]),
        moved: true,
        click: true,
        ..keys(&[])
    }
}

fn opened(name: &str, assets: &mut Fake, vm: &ViewModel) -> Stack {
    let mut stack = Stack::new(crate::screens::open);
    stack.open(name, vm);
    stack.step(assets, vm, &keys(&[]));
    stack
}

fn tab_swap() -> Check {
    let mut assets = Fake::new();
    let vm = ViewModel::default();
    let bar = vec![
        button("BTN_EQU", [400, 0, 40, 20], b""),
        button("BTN_INV", [450, 0, 40, 20], b""),
    ];
    assets.layouts.insert("top", root(640, 480, bar));
    assets.layouts.insert("equip", root(640, 480, vec![]));
    let credits = super::vm_screens::label("LBL_CREDITS_VALUE", 0);
    assets
        .layouts
        .insert("inventory", root(640, 480, vec![credits]));
    let mut stack = opened("equip", &mut assets, &vm);
    stack.press("BTN_INV");
    stack.step(&mut assets, &vm, &keys(&[]));
    let (top, drawn) = (
        stack.top().map(|screen| screen.0),
        stack.state_of("LBL_CREDITS_VALUE", &vm).is_some(),
    );
    check("tab_swap", {
        expect(
            &format!("the tab is swapped and laid out in the same frame: {top:?}, {drawn}"),
            top == Some("inventory") && drawn,
        )
        .map(|()| "a swapped tab is drawn the frame it opens".into())
    })
}

fn take_all() -> Check {
    let mut assets = Fake::new();
    assets.layouts.insert(
        "container",
        root(
            640,
            480,
            vec![
                list("LB_ITEMS", 0),
                button("BTN_OK", [0, 300, 80, 20], b""),
                button("BTN_CANCEL", [100, 300, 80, 20], b""),
            ],
        ),
    );
    let vm = ViewModel {
        loot: Some(LootView {
            container: 7,
            ..LootView::default()
        }),
        ..ViewModel::default()
    };
    let mut stack = opened("container", &mut assets, &vm);
    let key = UiInput {
        raw: vec!["KeyA".into()],
        ..keys(&[])
    };
    let intents = stack.step(&mut assets, &vm, &key).intents;
    check("loot_take_all_key", {
        expect(
            &format!("A takes everything and closes: {intents:?}"),
            intents
                == vec![
                    Intent::Game(GameAction::TakeAll(7)),
                    Intent::Game(GameAction::Close(7)),
                ]
                && !stack.is_open(),
        )
        .map(|()| "A takes all".into())
    })
}

/// K1's container screen moves the pointer to the middle of its item list
/// when it opens (R3). The stack finds that middle in window pixels. Here
/// the screen is a 640 by 480 layout centred in an 800 by 600 window, and
/// the middle must lie over its item list.
fn container_list_middle() -> Check {
    let mut assets = Fake::new();
    assets
        .layouts
        .insert("container", root(640, 480, vec![list("LB_ITEMS", 40)]));
    let vm = ViewModel {
        loot: Some(LootView {
            container: 7,
            ..LootView::default()
        }),
        ..ViewModel::default()
    };
    let stack = opened("container", &mut assets, &vm);
    let middle = stack.middle_of("LB_ITEMS", (800.0, 600.0));
    let input = UiInput {
        pointer: middle,
        ..keys(&[])
    };
    let under = stack.under_pointer(&vm, &input);
    check("container_list_middle", {
        expect(
            &format!("the item list's middle {middle:?} is over {under:?}"),
            middle == Some([130.0, 150.0]) && under.as_deref() == Some("LB_ITEMS"),
        )
        .map(|()| "the item list's middle is found in window pixels".into())
    })
}

/// A pad on a container: X takes everything (A the row chosen), Menu only
/// closes.
fn pad_take_all() -> Check {
    use crate::input::Key;
    let mut assets = Fake::new();
    assets.layouts.insert(
        "container",
        root(
            640,
            480,
            vec![
                list("LB_ITEMS", 0),
                button("BTN_OK", [0, 300, 80, 20], b""),
                button("BTN_CANCEL", [100, 300, 80, 20], b""),
            ],
        ),
    );
    let vm = ViewModel {
        loot: Some(LootView {
            container: 7,
            ..LootView::default()
        }),
        ..ViewModel::default()
    };
    let mut by_x = opened("container", &mut assets, &vm);
    let x = by_x.step(&mut assets, &vm, &keys(&[Key::Primary])).intents;
    let mut by_menu = opened("container", &mut assets, &vm);
    let menu = by_menu
        .step(&mut assets, &vm, &keys(&[Key::Accept]))
        .intents;
    check("loot_pad", {
        expect(
            &format!("X takes all: {x:?}; Menu closes: {menu:?}"),
            x == vec![
                Intent::Game(GameAction::TakeAll(7)),
                Intent::Game(GameAction::Close(7)),
            ] && menu == vec![Intent::Game(GameAction::Close(7))],
        )
        .map(|()| "X takes all, Menu closes".into())
    })
}

/// The container's give mode (KOTOR's): its button lists the party's items,
/// a row of one item puts it in, A and OK take nothing there, and the
/// button again lists the container's.
fn give_mode() -> Check {
    let mut assets = Fake::new();
    assets.layouts.insert(
        "container",
        root(
            640,
            480,
            vec![
                list("LB_ITEMS", 0),
                button("BTN_OK", [0, 300, 80, 20], b""),
                button("BTN_CANCEL", [100, 300, 80, 20], b""),
                button("BTN_GIVEITEMS", [200, 300, 80, 20], b""),
            ],
        ),
    );
    let row = |items: Vec<u32>, pending: bool| crate::vm::LootRow {
        count: items.len() as u32,
        items,
        pending,
        ..crate::vm::LootRow::default()
    };
    let vm = ViewModel {
        loot: Some(LootView {
            container: 7,
            rows: vec![row(vec![1], false)],
            give: vec![row(vec![5], false), row(vec![9], true)],
            ..LootView::default()
        }),
        ..ViewModel::default()
    };
    let shown = |stack: &Stack| {
        stack
            .state_of("LB_ITEMS", &vm)
            .and_then(|state| state.list)
            .map_or(0, |list| list.rows.len())
    };
    let mut stack = opened("container", &mut assets, &vm);
    stack.press("BTN_GIVEITEMS");
    stack.step(&mut assets, &vm, &keys(&[]));
    let party = shown(&stack);
    stack.double("LB_ITEMS", 0);
    let put = stack.step(&mut assets, &vm, &keys(&[])).intents;
    stack.double("LB_ITEMS", 1);
    let faded = stack.step(&mut assets, &vm, &keys(&[])).intents;
    let key = UiInput {
        raw: vec!["KeyA".into()],
        ..keys(&[])
    };
    let unkeyed = stack.step(&mut assets, &vm, &key).intents;
    stack.press("BTN_OK");
    let unpressed = stack.step(&mut assets, &vm, &keys(&[])).intents;
    stack.press("BTN_GIVEITEMS");
    stack.step(&mut assets, &vm, &keys(&[]));
    let back = shown(&stack);
    let puts = [Intent::Game(GameAction::Put {
        container: 7,
        item: 5,
        count: None,
    })];
    check("loot_give_mode", {
        expect(
            &format!(
                "party rows {party}, put {put:?}, a pending one {faded:?}, A {unkeyed:?}, \
                 OK {unpressed:?}, back to {back} rows"
            ),
            party == 2
                && puts.iter().all(|intent| put.contains(intent))
                && !put
                    .iter()
                    .any(|intent| matches!(intent, Intent::Game(GameAction::Take { .. })))
                && faded.is_empty()
                && unkeyed.is_empty()
                && unpressed.is_empty()
                && back == 1
                && stack.is_open(),
        )
        .map(|()| "the party's items listed, a stack put in, back to the contents".into())
    })
}

/// kjk's number box: a stack of more than one opens it, in either mode.
/// Giving starts at one: more three times asks for 4 of a stack of 3 and
/// 2, the first item whole and 1 of the second. Taking starts at the whole
/// stack, so OK takes both items whole. Back closes it and asks nothing.
fn how_many() -> Check {
    use crate::screens::container::HOW_MANY;
    let mut assets = Fake::new();
    assets.layouts.insert(
        "container",
        root(
            640,
            480,
            vec![
                list("LB_ITEMS", 0),
                button("BTN_GIVEITEMS", [200, 300, 80, 20], b""),
            ],
        ),
    );
    assets.layouts.insert(
        "pazaakwager",
        root(
            640,
            480,
            ["BTN_LESS", "BTN_MORE", "BTN_WAGER", "BTN_QUIT"]
                .iter()
                .enumerate()
                .map(|(at, tag)| button(tag, [at as i32 * 100, 300, 80, 20], b""))
                .collect(),
        ),
    );
    let stack_of = |items: Vec<u32>, stacks: Vec<u16>| crate::vm::LootRow {
        count: stacks.iter().map(|&each| u32::from(each)).sum(),
        items,
        stacks,
        ..crate::vm::LootRow::default()
    };
    let vm = ViewModel {
        loot: Some(LootView {
            container: 7,
            rows: vec![stack_of(vec![1, 2], vec![2, 2])],
            give: vec![stack_of(vec![5, 6], vec![3, 2])],
            ..LootView::default()
        }),
        ..ViewModel::default()
    };
    let game = |intents: Vec<Intent>| -> Vec<GameAction> {
        intents
            .into_iter()
            .filter_map(|intent| match intent {
                Intent::Game(game) => Some(game),
                _ => None,
            })
            .collect()
    };
    let mut giving = opened("container", &mut assets, &vm);
    giving.press("BTN_GIVEITEMS");
    giving.step(&mut assets, &vm, &keys(&[]));
    giving.double("LB_ITEMS", 0);
    let asked = game(giving.step(&mut assets, &vm, &keys(&[])).intents);
    let boxed = giving.top() == Some(crate::screen::ScreenId(HOW_MANY));
    for _ in 0..3 {
        giving.press("BTN_MORE");
        giving.step(&mut assets, &vm, &keys(&[]));
    }
    giving.press("BTN_WAGER");
    let given = game(giving.step(&mut assets, &vm, &keys(&[])).intents);
    let closed = giving.top();
    let mut taking = opened("container", &mut assets, &vm);
    taking.double("LB_ITEMS", 0);
    taking.step(&mut assets, &vm, &keys(&[]));
    taking.press("BTN_WAGER");
    let taken = game(taking.step(&mut assets, &vm, &keys(&[])).intents);
    taking.double("LB_ITEMS", 0);
    taking.step(&mut assets, &vm, &keys(&[]));
    let backed = game(
        taking
            .step(&mut assets, &vm, &keys(&[crate::input::Key::Back]))
            .intents,
    );
    let put = |item, count| GameAction::Put {
        container: 7,
        item,
        count,
    };
    let take = |item| GameAction::Take {
        container: 7,
        item,
        count: None,
    };
    check("loot_how_many", {
        expect(
            &format!(
                "asked {asked:?} (the box up: {boxed}), given {given:?} (top {closed:?}), \
                 taken {taken:?}, Back {backed:?} (top {:?})",
                taking.top()
            ),
            asked.is_empty()
                && boxed
                && given == [put(5, None), put(6, Some(1))]
                && closed == Some(crate::screen::ScreenId("container"))
                && taken == [take(1), take(2)]
                && backed.is_empty()
                && taking.top() == Some(crate::screen::ScreenId("container")),
        )
        .map(|()| {
            "a stack asks how many: 4 given in part, a whole stack taken, Back asks nothing".into()
        })
    })
}

fn terminal_click() -> Check {
    let on = |replies: Vec<Vec<u8>>| {
        let mut assets = Fake::new();
        assets.layouts.insert(
            "computer",
            root(
                640,
                480,
                vec![list("LB_REPLIES", 0), list("LB_MESSAGE", 200)],
            ),
        );
        let vm = ViewModel {
            computer: Some(ComputerView {
                replies,
                ..ComputerView::default()
            }),
            ..ViewModel::default()
        };
        let mut stack = opened("computer", &mut assets, &vm);
        stack.step(&mut assets, &vm, &click(50.0, 250.0)).intents
    };
    let (alone, offered) = (on(Vec::new()), on(vec![b"Yes".to_vec()]));
    check("terminal_click_skips", {
        expect(
            &format!("a click ends a line with no reply: {alone:?}"),
            alone == vec![Intent::Answer(None)],
        )
        .and_then(|()| {
            expect(
                &format!("and leaves one with replies be: {offered:?}"),
                offered.is_empty(),
            )
        })
        .map(|()| "a click skips a terminal line".into())
    })
}

fn equip_double() -> Check {
    let mut assets = Fake::new();
    assets.layouts.insert("top", root(640, 480, vec![]));
    assets.layouts.insert(
        "equip",
        root(
            640,
            480,
            vec![
                button("BTN_INV_BODY", [100, 100, 40, 40], b""),
                list("LB_ITEMS", 200),
                button("BTN_EQUIP", [0, 400, 80, 20], b""),
            ],
        ),
    );
    let vm = ViewModel {
        character: Some(CharacterView {
            id: 5,
            worn: vec![(
                1,
                Owned {
                    item: 9,
                    slots: 1 << 1,
                    ..Owned::default()
                },
            )],
            ..CharacterView::default()
        }),
        ..ViewModel::default()
    };
    let mut stack = opened("equip", &mut assets, &vm);
    let first = stack.step(&mut assets, &vm, &click(120.0, 120.0)).intents;
    let second = stack.step(&mut assets, &vm, &click(120.0, 120.0)).intents;
    check("equip_double_click", {
        expect(
            &format!("one click only looks at the slot: {first:?}"),
            first.is_empty(),
        )
        .and_then(|()| {
            expect(
                &format!("a double click takes off what it wears: {second:?}"),
                second == vec![Intent::Game(GameAction::Unequip { who: 5, slot: 1 })],
            )
        })
        .map(|()| "a double click on a worn slot unequips".into())
    })
}

/// The equip page as KOTOR 2's: the slot under the pointer is
/// named in the bar above the list (`LBL_SLOTNAME`), and the list shows
/// what that slot can equip, never the whole inventory. Its list stays when
/// the pointer leaves the slots. The "None" row shows KOTOR's slashed
/// circle (`inone`).
fn equip_slot_hover() -> Check {
    let mut assets = Fake::new();
    assets.layouts.insert("top", root(640, 480, vec![]));
    assets.layouts.insert(
        "equip",
        root(
            640,
            480,
            vec![
                button("BTN_INV_HEAD", [300, 100, 40, 40], b""),
                button("BTN_INV_HANDS", [300, 200, 40, 40], b""),
                super::vm_screens::label("LBL_SLOTNAME", 20),
                list("LB_ITEMS", 200),
                button("BTN_EQUIP", [0, 400, 80, 20], b""),
            ],
        ),
    );
    let owns = |item: u32, name: &[u8], slot: u32| Owned {
        item,
        slots: 1 << slot,
        entry: Entry {
            name: name.to_vec(),
            icon: Some(format!("i{item}")),
            ..Entry::default()
        },
        ..Owned::default()
    };
    let vm = ViewModel {
        character: Some(CharacterView {
            id: 5,
            worn: vec![(0, owns(9, b"Helmet", 0))],
            owned: [
                owns(10, b"Visor", 0),
                owns(11, b"Gloves", 3),
                owns(12, b"Robe", 1),
            ]
            .into(),
            ..CharacterView::default()
        }),
        ..ViewModel::default()
    };
    let seen = |stack: &Stack| {
        let name = stack
            .state_of("LBL_SLOTNAME", &vm)
            .and_then(|state| state.strref);
        let rows: Vec<(String, Option<String>)> = stack
            .state_of("LB_ITEMS", &vm)
            .and_then(|state| state.list)
            .map(|list| {
                list.rows
                    .iter()
                    .map(|row| {
                        (
                            String::from_utf8_lossy(&row.text).into_owned(),
                            row.icon.clone(),
                        )
                    })
                    .collect()
            })
            .unwrap_or(Vec::new());
        (name, rows)
    };
    let row = |name: &str, icon: &str| (name.to_string(), Some(icon.to_string()));
    let mut stack = opened("equip", &mut assets, &vm);
    stack.step(&mut assets, &vm, &hover(320.0, 120.0));
    let head = seen(&stack);
    stack.step(&mut assets, &vm, &hover(320.0, 220.0));
    let hands = seen(&stack);
    stack.step(&mut assets, &vm, &hover(500.0, 420.0));
    let away = seen(&stack);
    stack.step(&mut assets, &vm, &click(320.0, 120.0));
    let chosen = seen(&stack);
    let robe = [&head, &hands, &away, &chosen]
        .iter()
        .any(|(_, rows)| rows.iter().any(|(name, _)| name == "Robe"));
    check("equip_slot_hover", {
        expect(
            &format!("the head slot under the pointer: {head:?}"),
            head == (
                Some(31375),
                vec![
                    row("None", "inone"),
                    row("Helmet\n(Equipped)", "i9"),
                    row("Visor", "i10"),
                ],
            ),
        )
        .and_then(|()| {
            expect(
                &format!("the hands slot under the pointer: {hands:?}"),
                hands == (Some(31383), vec![row("Gloves", "i11")]),
            )
        })
        .and_then(|()| {
            expect(
                &format!("the pointer off the slots keeps the hands: {away:?}"),
                away == hands,
            )
        })
        .and_then(|()| expect(&format!("the head slot chosen: {chosen:?}"), chosen == head))
        .and_then(|()| expect("the robe, for no slot looked at, never listed", !robe))
        .map(|()| {
            "a hovered slot is named and lists what it can equip, the None row with its icon".into()
        })
    })
}

/// An item row's icon stands in KOTOR 2's own frame (`uibit_eqp_itm1`), as
/// tall and wide as the row, in place of a square drawn as the row's
/// border; where the art lacks the frame, the square is drawn. A stack
/// stands in the frame with a box for its count (`uibit_eqp_itm2`,
/// `uibit_eqp_itm3` for three digits), its count written in the box.
fn item_icon_frame() -> Check {
    use fmt_odyssey::gui::Border;
    let drawn = |lacks: bool, count: Option<u32>| {
        let mut assets = Fake::new();
        if lacks {
            assets.missing.insert("uibit_eqp_itm1");
        }
        let mut items = list("LB_SHOPITEMS", 0);
        if let Some(proto) = items.proto.as_deref_mut() {
            proto.extent.height = 36;
            proto.border = Some(Border {
                corner: "sq_c".into(),
                edge: "sq_e".into(),
                fill: "sq_f".into(),
                dimension: 2,
                color: Some([1.0; 3]),
                ..Border::default()
            });
        }
        assets.layouts.insert(
            "store",
            root(
                640,
                480,
                vec![
                    items,
                    list("LB_INVITEMS", 200),
                    button("BTN_Accept", [0, 400, 80, 20], b""),
                    button("BTN_Examine", [100, 400, 80, 20], b""),
                    button("BTN_Cancel", [200, 400, 80, 20], b""),
                ],
            ),
        );
        let ware = Ware {
            item: 1,
            entry: Entry {
                name: b"Medpac".to_vec(),
                icon: Some("i_medpac".into()),
                count,
                ..Entry::default()
            },
            price: 40,
        };
        let vm = ViewModel {
            store: Some(StoreView {
                store: 1,
                stock: vec![ware],
                credits: 500,
                sells: true,
                buys: true,
                ..StoreView::default()
            }),
            ..ViewModel::default()
        };
        let mut stack = opened("store", &mut assets, &vm);
        stack.mark_controls();
        let frame = stack.step(&mut assets, &vm, &keys(&[]));
        // The first row of the list at the top left: 28 tall, its icon's
        // square 28 wide (the frame's quads are in the layout's pixels).
        let quads: Vec<(String, [f32; 4])> = frame
            .layers
            .iter()
            .flat_map(|layer| &layer.quads)
            .filter(|quad| quad.rect[1] >= -0.5 && quad.rect[1] < 28.0 && quad.rect[0] < 28.5)
            .filter_map(|quad| Some((assets.named(quad.texture)?, quad.rect)))
            .collect();
        let shaped: Vec<(String, [f32; 4])> = quads
            .iter()
            .filter(|(name, _)| name.starts_with("uibit_eqp_itm"))
            .cloned()
            .collect();
        let square = quads.iter().any(|(name, _)| name.starts_with("sq_"));
        let icon = quads.iter().any(|(name, _)| name == "i_medpac");
        // The count's words, where they stand.
        let said: Vec<[f32; 4]> = (frame.layers.iter())
            .flat_map(|layer| &layer.marks)
            .flat_map(|mark| &mark.words)
            .filter(|words| {
                count.is_some_and(|count| words.bytes == count.to_string().into_bytes())
            })
            .map(|words| words.rect)
            .collect();
        (shaped, square, icon, said)
    };
    let (framed, fallback) = (drawn(false, None), drawn(true, None));
    let (few, many) = (drawn(false, Some(5)), drawn(false, Some(120)));
    // The art's count box, from 32 (16 for three digits) to 58 of its 64
    // pixels across and from 32 to 58 down, on a 28 pixel frame.
    let boxed = |said: &[[f32; 4]], left: f32| {
        let at = |px: f32| px / 64.0 * 28.0;
        said.len() == 1
            && (said[0][0] - at(left)).abs() < 0.5
            && (said[0][1] - at(32.0)).abs() < 0.5
            && (said[0][2] - at(58.0 - left)).abs() < 0.5
    };
    let only = |shaped: &[(String, [f32; 4])], name: &str| shaped.len() == 1 && shaped[0].0 == name;
    check("item_icon_frame", {
        expect(
            &format!("the frame round the icon, no square: {framed:?}"),
            only(&framed.0, "uibit_eqp_itm1")
                && (framed.0[0].1[2] - 28.0).abs() < 0.5
                && (framed.0[0].1[3] - 28.0).abs() < 0.5
                && !framed.1
                && framed.2,
        )
        .and_then(|()| {
            expect(
                &format!("without the frame's art, the square: {fallback:?}"),
                fallback.0.is_empty() && fallback.1 && fallback.2,
            )
        })
        .and_then(|()| {
            expect(
                &format!("a stack of 5 in the frame with a count box, its count in it: {few:?}"),
                only(&few.0, "uibit_eqp_itm2") && boxed(&few.3, 32.0),
            )
        })
        .and_then(|()| {
            expect(
                &format!("a stack of 120 in the wide box's frame: {many:?}"),
                only(&many.0, "uibit_eqp_itm3") && boxed(&many.3, 16.0),
            )
        })
        .map(|()| {
            "an item icon stands in KOTOR 2's frame (a stack's with its count box, its count \
             in it), else in the square"
                .into()
        })
    })
}

/// A pad on the equip page: on the slots, X switches weapons;
/// in a slot's list, A wears the item it is on, as X does.
fn equip_pad_buttons() -> Check {
    let mut assets = Fake::new();
    assets.layouts.insert("top", root(640, 480, vec![]));
    // TSL's frame, its slot under the description box, which hides it
    // while a slot's list is open.
    assets.layouts.insert(
        "equip",
        root(
            800,
            600,
            vec![
                button("BTN_INV_BODY", [450, 200, 40, 40], b""),
                list("LB_ITEMS", 200),
                button("BTN_EQUIP", [0, 400, 80, 20], b""),
                button("BTN_SWAPWEAPONS", [100, 400, 80, 20], b"Switch Weapons"),
            ],
        ),
    );
    let owns = |item: u32| Owned {
        item,
        slots: 1 << 1,
        entry: Entry {
            name: format!("Armour {item}").into_bytes(),
            ..Entry::default()
        },
        ..Owned::default()
    };
    let vm = ViewModel {
        character: Some(CharacterView {
            id: 5,
            owned: [owns(12)].into(),
            ..CharacterView::default()
        }),
        ..ViewModel::default()
    };
    let pad = ViewModel {
        pad_playing: true,
        ..vm.clone()
    };
    let games = |intents: Vec<Intent>| -> Vec<GameAction> {
        intents
            .into_iter()
            .filter_map(|intent| match intent {
                Intent::Game(action) => Some(action),
                _ => None,
            })
            .collect()
    };
    let hint_x = |stack: &Stack, assets: &mut Fake| {
        stack
            .hints(assets, &pad)
            .into_iter()
            .find(|hint| hint.buttons == ["West"])
            .map(|hint| String::from_utf8_lossy(&hint.words).into_owned())
    };
    let mut stack = opened("equip", &mut assets, &pad);
    let slots_hint = hint_x(&stack, &mut assets);
    let swapped = games(
        stack
            .step(&mut assets, &pad, &keys(&[Key::Primary]))
            .intents,
    );
    // The page opens on the body slot; A chooses it, the focus going to
    // its list, then `key` on the armour's row.
    let worn_by = |key: Key, assets: &mut Fake| {
        let mut stack = opened("equip", assets, &pad);
        let start = stack.focused().map(str::to_string);
        stack.step(assets, &pad, &keys(&[Key::Activate]));
        stack.step(assets, &pad, &keys(&[]));
        let rows: Vec<String> = (stack.state_of("LB_ITEMS", &pad))
            .and_then(|state| state.list)
            .map(|list| {
                (list.rows.iter())
                    .map(|row| String::from_utf8_lossy(&row.text).into_owned())
                    .collect()
            })
            .unwrap_or(Vec::new());
        let at = rows.iter().position(|row| row == "Armour 12");
        let focus = stack.focused().map(str::to_string);
        for _ in 0..at.unwrap_or(0) {
            stack.step(assets, &pad, &keys(&[Key::Down]));
        }
        let done = games(stack.step(assets, &pad, &keys(&[key])).intents);
        (start, rows, focus, done)
    };
    let worn = worn_by(Key::Activate, &mut assets);
    let worn_x = worn_by(Key::Primary, &mut assets);
    let equip = GameAction::Equip {
        who: 5,
        item: 12,
        slot: 1,
    };
    check("equip_pad_buttons", {
        expect(
            &format!("X on the slots switches weapons: {swapped:?}, its hint {slots_hint:?}"),
            swapped == vec![GameAction::SwitchWeapons { who: 5 }]
                && slots_hint.as_deref() == Some("Switch Weapons"),
        )
        .and_then(|()| {
            expect(
                &format!("A in the body slot's list wears the armour: {worn:?}"),
                worn.0.as_deref() == Some("BTN_INV_BODY")
                    && worn.2.as_deref() == Some("LB_ITEMS")
                    && worn.3 == vec![equip.clone()],
            )
        })
        .and_then(|()| {
            expect(
                &format!("X there wears it too: {worn_x:?}"),
                worn_x.3 == vec![equip.clone()],
            )
        })
        .map(|()| "X switches weapons on the slots; A and X wear an item in a slot's list".into())
    })
}

fn journal_opens_on_a_quest() -> Check {
    let mut assets = Fake::new();
    assets.layouts.insert("top", root(640, 480, vec![]));
    let buttons = [
        "BTN_SWAPTEXT",
        "BTN_FILTER_TIME",
        "BTN_FILTER_NAME",
        "BTN_FILTER_PRIORITY",
        "BTN_FILTER_PLANET",
    ];
    let mut controls = vec![list("LB_ITEMS", 0), list("LBL_ITEM_DESCRIPTION", 200)];
    controls.extend(
        (0..)
            .zip(buttons)
            .map(|(at, tag)| button(tag, [400, 20 + at * 40, 100, 30], b"")),
    );
    assets.layouts.insert("journal", root(640, 480, controls));
    // The latest updated first: two active quests, two done.
    let quest = |name: &str, done: bool, planet: i32| QuestView {
        name: name.as_bytes().to_vec(),
        description: format!("{name} log").into_bytes(),
        done,
        planet,
    };
    let vm = ViewModel {
        journal: vec![
            quest("Latest", false, 2),
            quest("Done late", true, -1),
            quest("Older", false, 5),
            quest("Arrival", false, 2),
            quest("Done early", true, 3),
        ],
        ..ViewModel::default()
    };
    let mut stack = opened("journal", &mut assets, &vm);
    let shown = |stack: &Stack| -> Vec<String> {
        let rows = stack.state_of("LB_ITEMS", &vm).and_then(|state| state.list);
        rows.map_or(Vec::new(), |list| {
            list.rows
                .iter()
                .map(|row| String::from_utf8_lossy(&row.text).into_owned())
                .collect()
        })
    };
    let selected = stack
        .state_of("LB_ITEMS", &vm)
        .and_then(|state| state.list)
        .and_then(|list| list.selected);
    let log = stack
        .state_of("LBL_ITEM_DESCRIPTION", &vm)
        .and_then(|state| state.list)
        .and_then(|list| list.rows.first().map(|row| row.text.clone()));
    let mut after = |stack: &mut Stack, tag: &str| {
        presses(stack, &mut assets, &vm, &[tag]);
        shown(stack)
    };
    let by_time = shown(&stack);
    let by_name = after(&mut stack, "BTN_FILTER_NAME");
    let by_planet = after(&mut stack, "BTN_FILTER_PLANET");
    let lit = stack
        .state_of("BTN_FILTER_PLANET", &vm)
        .is_some_and(|state| state.selected);
    let done = after(&mut stack, "BTN_SWAPTEXT");
    let swap_line = stack
        .state_of("BTN_SWAPTEXT", &vm)
        .and_then(|state| state.strref);
    let done_by_time = after(&mut stack, "BTN_FILTER_TIME");
    let priority_hidden = stack
        .state_of("BTN_FILTER_PRIORITY", &vm)
        .is_some_and(|state| state.hidden);
    // A pad's triggers step the sorts, around, as on the Abilities page.
    let mut pulled = |stack: &mut Stack, key: Key| {
        stack.step(&mut assets, &vm, &keys(&[key]));
        let lit = ["BTN_FILTER_TIME", "BTN_FILTER_NAME", "BTN_FILTER_PLANET"]
            .into_iter()
            .find(|tag| stack.state_of(tag, &vm).is_some_and(|state| state.selected));
        (lit, shown(stack))
    };
    let r2 = pulled(&mut stack, Key::NextPage);
    let r2_again = pulled(&mut stack, Key::NextPage);
    let r2_round = pulled(&mut stack, Key::NextPage);
    let l2 = pulled(&mut stack, Key::PrevPage);
    check("journal_first_quest", {
        expect(
            &format!("the first quest chosen and its log shown at once: {selected:?}, {log:?}"),
            selected == Some(0) && log == Some(b"Latest log".to_vec()),
        )
        .and_then(|()| {
            expect(
                &format!(
                    "active by time {by_time:?}, by name {by_name:?}, by planet {by_planet:?} \
                     (lit {lit}); completed {done:?} under line {swap_line:?}, by time \
                     {done_by_time:?}; Priority hidden {priority_hidden}"
                ),
                by_time == ["Latest", "Older", "Arrival"]
                    && by_name == ["Arrival", "Latest", "Older"]
                    && by_planet == ["Older", "Latest", "Arrival"]
                    && lit
                    && done == ["Done early", "Done late"]
                    && swap_line == Some(49_146)
                    && done_by_time == ["Done late", "Done early"]
                    && priority_hidden,
            )
        })
        .and_then(|()| {
            expect(
                &format!(
                    "R2 steps Time, Name, Planet, round to Time, L2 back: {r2:?} {r2_again:?} \
                     {r2_round:?} {l2:?}"
                ),
                r2.0 == Some("BTN_FILTER_NAME")
                    && r2.1 == ["Done early", "Done late"]
                    && r2_again.0 == Some("BTN_FILTER_PLANET")
                    && r2_round.0 == Some("BTN_FILTER_TIME")
                    && r2_round.1 == ["Done late", "Done early"]
                    && l2.0 == Some("BTN_FILTER_PLANET"),
            )
        })
        .map(|()| {
            "the journal opens on its first quest, lists the active or the completed quests, \
             and sorts them by time, name or planet as KOTOR 2's does, a pad's triggers \
             stepping the sorts"
                .into()
        })
    })
}

/// A store of a medpac (40), a stim (300) and a rifle (900), 500 credits,
/// a blaster to sell (260), its leader of level 4 (a trade of 200 asks).
fn store_vm() -> ViewModel {
    let ware = |item: u32, name: &str, price: i32| Ware {
        item,
        entry: Entry {
            name: name.as_bytes().to_vec(),
            ..Entry::default()
        },
        price,
    };
    ViewModel {
        store: Some(StoreView {
            store: 7,
            stock: vec![
                ware(11, "Medpac", 40),
                ware(12, "Stim", 300),
                ware(13, "Rifle", 900),
            ],
            offers: vec![ware(21, "Blaster", 260)],
            credits: 500,
            sells: true,
            buys: true,
        }),
        party: vec![MemberView {
            level: 4,
            ..MemberView::default()
        }],
        ..ViewModel::default()
    }
}

/// An item list at the top whose rows are 36 tall in the layout. The
/// store draws them seven ninths as tall, 28 (`kjk_game::screens::fit_item_rows`).
fn item_list(tag: &str) -> fmt_odyssey::gui::Control {
    let mut list = list(tag, 0);
    if let Some(proto) = list.proto.as_deref_mut() {
        proto.extent.height = 36;
    }
    list
}

fn store_assets() -> Fake {
    let mut assets = Fake::new();
    let confirm = vec![
        list("LB_MESSAGE", 0),
        button("BTN_OK", [0, 300, 80, 20], b""),
        button("BTN_CANCEL", [100, 300, 80, 20], b""),
    ];
    assets.layouts.insert("confirm", root(640, 480, confirm));
    assets.layouts.insert(
        "store",
        root(
            640,
            480,
            vec![
                item_list("LB_SHOPITEMS"),
                item_list("LB_INVITEMS"),
                button("BTN_Accept", [0, 400, 80, 20], b""),
                button("BTN_Examine", [100, 400, 80, 20], b""),
                button("BTN_Cancel", [200, 400, 80, 20], b""),
            ],
        ),
    );
    assets
}

fn games(frames: &[Frame]) -> Vec<GameAction> {
    frames
        .iter()
        .flat_map(|frame| &frame.intents)
        .filter_map(|intent| match intent {
            Intent::Game(action) => Some(action.clone()),
            _ => None,
        })
        .collect()
}

fn store_double() -> Check {
    let mut assets = store_assets();
    let vm = store_vm();
    let mut stack = opened("store", &mut assets, &vm);
    // Row n of a list at the top: 28 high from 0.
    let twice = |stack: &mut Stack, assets: &mut Fake, row: f32| -> Vec<Frame> {
        let at = click(50.0, 14.0 + 28.0 * row);
        vec![stack.step(assets, &vm, &at), stack.step(assets, &vm, &at)]
    };
    // The medpac, under the asking price: its first click only chooses
    // it, the second buys it.
    let bought = twice(&mut stack, &mut assets, 0.0);
    let first = games(&bought[..1]);
    let medpac = games(&bought);
    let heard: Vec<GuiSound> = bought
        .iter()
        .flat_map(|frame| frame.sounds.clone())
        .collect();
    // The stim, dearer than 200: K1 asks; OK buys it.
    let asked = games(&twice(&mut stack, &mut assets, 1.0));
    let question = (
        stack.top().map(|screen| screen.0),
        stack
            .state_of("LB_MESSAGE", &vm)
            .map(|state| (state.strref, state.tokens)),
    );
    stack.press("BTN_OK");
    let stim = games(&[stack.step(&mut assets, &vm, &keys(&[]))]);
    // The rifle, past the credits: told so, nothing bought.
    let rifle = games(&twice(&mut stack, &mut assets, 2.0));
    let short = stack.top().map(|screen| screen.0);
    stack.press("BTN_OK");
    stack.step(&mut assets, &vm, &keys(&[]));
    // The sell list's blaster, worth more than 200: asked, then sold.
    stack.press("BTN_Examine");
    stack.step(&mut assets, &vm, &keys(&[]));
    twice(&mut stack, &mut assets, 0.0);
    stack.press("BTN_OK");
    let sale = stack.step(&mut assets, &vm, &keys(&[]));
    let blaster = (games(std::slice::from_ref(&sale)), sale.sounds.clone());
    check("store_double_click", {
        expect(
            &format!("one click only chooses a row: {first:?}"),
            first.is_empty(),
        )
        .and_then(|()| {
            expect(
                &format!(
                    "a double click buys the medpac, clicked and heard bought: {medpac:?} {heard:?}"
                ),
                medpac == [GameAction::Buy { store: 7, item: 11 }]
                    && heard
                        .iter()
                        .filter(|sound| **sound == GuiSound::Clicked)
                        .count()
                        == 2
                    && heard.last() == Some(&GuiSound::InventoryAdd),
            )
        })
        .and_then(|()| {
            expect(
                &format!("the stim asks first ({question:?}) and OK buys it: {asked:?} {stim:?}"),
                asked.is_empty()
                    && question
                        == (
                            Some("store_confirm"),
                            Some((Some(42020), vec![("CUSTOM0", b"200".to_vec())])),
                        )
                    && stim == [GameAction::Buy { store: 7, item: 12 }],
            )
        })
        .and_then(|()| {
            expect(
                &format!("the rifle is past the credits: {rifle:?} {short:?}"),
                rifle.is_empty() && short == Some("message"),
            )
        })
        .and_then(|()| {
            expect(
                &format!("the blaster asked and sold, heard dropped: {blaster:?}"),
                blaster.0 == [GameAction::Sell { store: 7, item: 21 }]
                    && blaster.1.contains(&GuiSound::InventoryDrop),
            )
        })
        .map(|()| "a double click on a store's row buys or sells it, as Accept".into())
    })
}

fn control_sounds() -> Check {
    let mut assets = Fake::new();
    let mut check_box = button("CB_ONE", [0, 100, 40, 20], b"");
    check_box.kind = fmt_odyssey::gui::Kind::CheckBox;
    assets.layouts.insert(
        "layout_a",
        root(
            640,
            480,
            vec![
                button("BTN_A", [0, 0, 80, 20], b""),
                button("BTN_B", [0, 40, 80, 20], b""),
                check_box,
            ],
        ),
    );
    let vm = ViewModel::default();
    let mut stack = Stack::new(crate::screens::open);
    stack.push(Box::new(crate::screens::Layout("layout_a".into())));
    let opened = stack.step(&mut assets, &vm, &keys(&[])).sounds;
    let hover = UiInput {
        pointer: Some([80.0 + 20.0, 60.0 + 50.0]),
        moved: true,
        ..keys(&[])
    };
    let entered = stack.step(&mut assets, &vm, &hover).sounds;
    let clicked = stack.step(&mut assets, &vm, &click(20.0, 50.0)).sounds;
    let checked = stack.step(&mut assets, &vm, &click(20.0, 110.0)).sounds;
    check("control_sounds", {
        expect(
            &format!("a screen's first focus is silent: {opened:?}"),
            opened.is_empty(),
        )
        .and_then(|()| {
            expect(
                &format!("the pointer coming to a button enters it: {entered:?}"),
                entered == [GuiSound::Entered],
            )
        })
        .and_then(|()| {
            expect(
                &format!("a click on it clicks: {clicked:?}"),
                clicked == [GuiSound::Clicked],
            )
        })
        .and_then(|()| {
            expect(
                &format!("a check box enters and checks: {checked:?}"),
                checked == [GuiSound::Entered, GuiSound::Check],
            )
        })
        .map(|()| "controls sound as K1's: Entered_Default, Clicked_Default, Checkbox_Check".into())
    })
}

fn save_load_click_select() -> Check {
    let mut assets = Fake::new();
    let mut games = list("LB_GAMES", 0);
    games.extent = fmt_odyssey::gui::Rect {
        left: 48,
        top: 83,
        width: 272,
        height: 323,
    };
    let mut proto = button("PROTOITEM", [48, 83, 272, 30], b"");
    proto.kind = fmt_odyssey::gui::Kind::Button;
    games.proto = Some(Box::new(proto));
    assets.layouts.insert(
        "saveload",
        root(
            640,
            480,
            vec![
                games,
                button("BTN_SAVELOAD", [400, 410, 100, 30], b""),
                button("BTN_DELETE", [200, 410, 100, 30], b""),
                button("BTN_BACK", [50, 410, 100, 30], b""),
            ],
        ),
    );
    let save = |id: &str, name: &str| SaveView {
        id: id.into(),
        name: name.into(),
        ..SaveView::default()
    };
    let vm = ViewModel {
        saves: vec![save("quick", "Quick"), save("0001", "Save 1")],
        ..ViewModel::default()
    };
    let selected = |stack: &Stack| {
        stack
            .state_of("LB_GAMES", &vm)
            .and_then(|state| state.list)
            .and_then(|list| list.selected)
    };
    let mut stack = opened("load", &mut assets, &vm);
    let initial = selected(&stack);
    // Hovering row 1 does not change selection or play Entered sound.
    let hovered_frame = stack.step(&mut assets, &vm, &hover(100.0, 128.0));
    let after_hover = (
        selected(&stack),
        stack.hovered_row().map(|(tag, row)| (tag.to_string(), row)),
        hovered_frame.sounds.clone(),
    );
    // Clicking row 1 selects it.
    stack.step(&mut assets, &vm, &click(100.0, 128.0));
    let after_click = selected(&stack);
    // Moving mouse back across row 0 onto Load preserves row 1's selection.
    stack.step(&mut assets, &vm, &hover(100.0, 98.0));
    stack.step(&mut assets, &vm, &hover(450.0, 425.0));
    let on_load_button = (selected(&stack), stack.hovered().map(str::to_string));
    let loaded = stack.step(&mut assets, &vm, &click(450.0, 425.0)).intents;
    // Moving onto empty space clears hover completely.
    stack.step(&mut assets, &vm, &hover(10.0, 10.0));
    let cleared = (
        stack.hovered().map(str::to_string),
        stack.hovered_row().map(|(tag, row)| (tag.to_string(), row)),
    );
    // Double clicking row 0 loads save "quick".
    stack.step(&mut assets, &vm, &click(100.0, 98.0));
    let dbl = stack.step(&mut assets, &vm, &click(100.0, 98.0)).intents;
    let load_intent = |id: &str| {
        vec![Intent::Session(SessionIntent::Solo {
            save: Some(id.into()),
            character: None,
            campaign: None,
        })]
    };
    check("save_load_click_select", {
        expect("row 0 selected on open", initial == Some(0))
            .and_then(|()| {
                expect(
                    &format!("hovering row 1 preserves selection and is silent: {after_hover:?}"),
                    after_hover.0 == Some(0)
                        && after_hover.1 == Some(("LB_GAMES".into(), 1))
                        && after_hover.2.is_empty(),
                )
            })
            .and_then(|()| {
                expect(
                    &format!("clicking row 1 selects it: {after_click:?}"),
                    after_click == Some(1),
                )
            })
            .and_then(|()| {
                expect(
                    &format!("crossing row 0 to Load keeps row 1 selected: {on_load_button:?}"),
                    on_load_button == (Some(1), Some("BTN_SAVELOAD".into())),
                )
            })
            .and_then(|()| {
                expect(
                    &format!("Load acts on clicked save: {loaded:?}"),
                    loaded == load_intent("0001"),
                )
            })
            .and_then(|()| {
                expect(
                    &format!("empty space clears hover: {cleared:?}"),
                    cleared == (None, None),
                )
            })
            .and_then(|()| {
                expect(
                    &format!("double click loads row 0: {dbl:?}"),
                    dbl == load_intent("quick"),
                )
            })
            .map(|()| "click selects save, hover never steals selection, double click loads".into())
    })
}

fn select_list_hover_tint() -> Check {
    use fmt_odyssey::gui::Border;
    let mut assets = Fake::new();
    // 36 tall in the layout, drawn 28 tall as the store's item rows are
    // (`kjk_game::screens::fit_item_rows`).
    let mut proto = button("PROTOITEM", [0, 0, 200, 36], b"");
    proto.border = Some(Border {
        corner: "base_c".into(),
        edge: "base_e".into(),
        fill: "base_f".into(),
        dimension: 2,
        color: Some([1.0; 3]),
        ..Border::default()
    });
    proto.hilight = Some(Border {
        corner: "hi_c".into(),
        edge: "hi_e".into(),
        fill: "hi_f".into(),
        dimension: 2,
        color: Some([1.0; 3]),
        ..Border::default()
    });
    let mut shop = list("LB_SHOPITEMS", 0);
    shop.extent.width = 200;
    shop.extent.height = 100;
    shop.proto = Some(Box::new(proto));
    assets.layouts.insert(
        "store",
        root(
            640,
            480,
            vec![
                shop,
                list("LB_INVITEMS", 0),
                list("LB_DESCRIPTION", 120),
                button("BTN_Accept", [0, 400, 80, 20], b""),
                button("BTN_Examine", [100, 400, 80, 20], b""),
                button("BTN_Cancel", [200, 400, 80, 20], b""),
            ],
        ),
    );
    let ware = |item: u32, name: &str, desc: &str, price: i32| Ware {
        item,
        entry: Entry {
            name: name.as_bytes().to_vec(),
            description: desc.as_bytes().to_vec(),
            ..Entry::default()
        },
        price,
    };
    let vm = ViewModel {
        store: Some(StoreView {
            store: 1,
            stock: vec![
                ware(1, "Medpac", "Heals.", 40),
                ware(2, "Stim", "Boosts.", 60),
            ],
            credits: 500,
            sells: true,
            buys: true,
            ..StoreView::default()
        }),
        ..ViewModel::default()
    };
    let mut stack = opened("store", &mut assets, &vm);
    let sel0 = stack
        .state_of("LB_SHOPITEMS", &vm)
        .and_then(|s| s.list)
        .and_then(|l| l.selected);
    let hover_frame = stack.step(&mut assets, &vm, &hover(50.0, 42.0));
    let sel_after_hover = stack
        .state_of("LB_SHOPITEMS", &vm)
        .and_then(|s| s.list)
        .and_then(|l| l.selected);
    let last = hover_frame.layers.last();
    let row1_wash = last.is_some_and(|layer| {
        layer.quads.iter().any(|quad| {
            quad.texture == TextureId::WHITE && quad.rect[1] >= 28.0 && quad.rect[1] < 56.0
        })
    });
    let row1_soft_glow = last.is_some_and(|layer| {
        layer.quads.iter().any(|quad| {
            quad.rect[1] >= 28.0
                && quad.rect[1] < 56.0
                && assets.named(quad.texture).as_deref() == Some("hi_c")
                && (quad.color[3] - 0.35).abs() < 1e-3
        })
    });
    let row1_full_hilight = last.is_some_and(|layer| {
        layer.quads.iter().any(|quad| {
            quad.rect[1] >= 28.0
                && quad.rect[1] < 56.0
                && assets.named(quad.texture).as_deref() == Some("hi_c")
                && quad.color[3] >= 0.99
        })
    });
    let row1_hi_fill = last.is_some_and(|layer| {
        layer.quads.iter().any(|quad| {
            quad.rect[1] >= 28.0
                && quad.rect[1] < 56.0
                && assets.named(quad.texture).as_deref() == Some("hi_f")
        })
    });
    let row0_full = last.is_some_and(|layer| {
        layer.quads.iter().any(|quad| {
            quad.rect[1] < 28.0
                && assets.named(quad.texture).as_deref() == Some("hi_c")
                && quad.color[3] >= 0.99
        })
    });
    // Arrow Down steps selection immediately and updates LB_DESCRIPTION.
    stack.step(&mut assets, &vm, &keys(&[Key::Down]));
    let sel1 = stack
        .state_of("LB_SHOPITEMS", &vm)
        .and_then(|s| s.list)
        .and_then(|l| l.selected);
    let desc = stack
        .state_of("LB_DESCRIPTION", &vm)
        .and_then(|s| s.list)
        .and_then(|l| l.rows.first().map(|r| r.text.clone()));
    check("select_list_hover_tint", {
        expect("row 0 auto-selected on open", sel0 == Some(0))
            .and_then(|()| {
                expect(
                    &format!("hovering row 1 keeps row 0 full and shows soft native glow on row 1: {sel_after_hover:?} row0={row0_full} wash={row1_wash} glow={row1_soft_glow} full={row1_full_hilight} fill={row1_hi_fill}"),
                    sel_after_hover == Some(0)
                        && row0_full
                        && !row1_wash
                        && row1_soft_glow
                        && !row1_full_hilight
                        && !row1_hi_fill,
                )
            })
            .and_then(|()| {
                expect(
                    &format!("Down updates selection and description immediately: {sel1:?} {desc:?}"),
                    sel1 == Some(1) && desc == Some(b"Boosts.".to_vec()),
                )
            })
            .map(|()| "Select list shows soft native border glow and updates on Up/Down".into())
    })
}

fn instant_list_hover() -> Check {
    let mut assets = Fake::new();
    let mut lb = list("LB_ITEMS", 0);
    lb.extent.width = 200;
    lb.extent.height = 100;
    assets.layouts.insert(
        "container",
        root(640, 480, vec![lb, button("BTN_OK", [0, 300, 80, 20], b"")]),
    );
    let vm = ViewModel {
        loot: Some(LootView {
            container: 7,
            rows: vec![LootRow {
                items: vec![42],
                count: 1,
                ..LootRow::default()
            }],
            ..LootView::default()
        }),
        ..ViewModel::default()
    };
    let mut stack = opened("container", &mut assets, &vm);
    stack.step(&mut assets, &vm, &hover(500.0, 400.0));
    let hovered = stack.step(&mut assets, &vm, &hover(50.0, 10.0)).sounds;
    let on_row = stack.hovered_row().map(|(tag, row)| (tag.to_string(), row));
    stack.step(&mut assets, &vm, &hover(500.0, 400.0));
    let off = (
        stack.hovered().map(str::to_string),
        stack.hovered_row().map(|(tag, row)| (tag.to_string(), row)),
    );
    let taken = stack.step(&mut assets, &vm, &click(50.0, 10.0)).intents;
    check("instant_list_hover", {
        expect(
            &format!("hovering row 0 sounds Entered and tracks row: {hovered:?} {on_row:?}"),
            hovered == [GuiSound::Entered] && on_row == Some(("LB_ITEMS".into(), 0)),
        )
        .and_then(|()| {
            expect(
                &format!("leaving clears hover: {off:?}"),
                off == (None, None),
            )
        })
        .and_then(|()| {
            expect(
                &format!("single click immediately takes item: {taken:?}"),
                taken
                    == vec![Intent::Game(GameAction::Take {
                        container: 7,
                        item: 42,
                        count: None,
                    })],
            )
        })
        .map(|()| "Instant list highlights on hover, clears on leave, activates on click".into())
    })
}

fn equip_eye_hover_clears() -> Check {
    let mut assets = Fake::new();
    assets.fonts.insert("dialogfont16x16");
    assets.layouts.insert("top", root(640, 480, vec![]));
    assets.layouts.insert(
        "equip",
        root(
            640,
            480,
            vec![button("BTN_INV_HEAD", [100, 100, 60, 60], b"")],
        ),
    );
    let vm = ViewModel {
        character: Some(CharacterView {
            headgear_setting: Some("headgear.hidden".into()),
            worn: vec![(0, Owned::default())],
            ..CharacterView::default()
        }),
        ..ViewModel::default()
    };
    let mut stack = opened("equip", &mut assets, &vm);
    let over_eye = stack.step(&mut assets, &vm, &hover(150.0, 110.0));
    let on_eye = (
        stack.hovered().map(str::to_string),
        over_eye.layers.last().map_or(0, |l| l.quads.len()),
    );
    let off_eye = stack.step(&mut assets, &vm, &hover(10.0, 10.0));
    let left_eye = (
        stack.hovered().map(str::to_string),
        off_eye.layers.last().map_or(0, |l| l.quads.len()),
    );
    check("equip_eye_hover_clears", {
        expect(
            &format!("hovering eye shows tooltip ({on_eye:?}), leaving empty space hides it ({left_eye:?})"),
            on_eye.0.as_deref() == Some("BTN_HEADGEAR")
                && left_eye.0.is_none()
                && on_eye.1 > left_eye.1,
        )
        .map(|()| "headgear eye tooltip appears on hover and clears on empty space".into())
    })
}

pub(super) fn all() -> Vec<Check> {
    vec![
        store_double(),
        control_sounds(),
        save_load_click_select(),
        select_list_hover_tint(),
        instant_list_hover(),
        equip_eye_hover_clears(),
        tab_swap(),
        take_all(),
        container_list_middle(),
        pad_take_all(),
        give_mode(),
        how_many(),
        terminal_click(),
        equip_double(),
        equip_slot_hover(),
        item_icon_frame(),
        journal_opens_on_a_quest(),
        equip_pad_buttons(),
    ]
}
