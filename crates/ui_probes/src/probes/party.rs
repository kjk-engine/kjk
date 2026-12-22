//! Party selection over a layout holding KOTOR's tags: the table's
//! portraits, what may be picked, and what Done sends.

use super::chargen::presses;
use super::menus::{keys, root};
use super::paint::{Fake, button};
use super::vm_screens::{disabled, opened, words};
use super::{Check, check, expect};
use crate::input::{Key, UiInput};
use crate::intent::{GameAction, Intent};
use crate::screen::Screen;
use crate::vm::{CompanionView, PartyChange, PartySelectionView, SceneView, ViewModel};
use fmt_odyssey::gui::{Control, Kind, MoveTo};

/// Three slots: Trask in the first, none in the second, Carth in the
/// third, in his clothes. A script's screen (`open`) forces Trask in, and
/// opens with him alone picked; the one opened in play opens with Carth,
/// in the party, picked, and may change the party as `change` says.
fn table(open: bool, change: PartyChange) -> ViewModel {
    let companion = |portrait: &str, name: &str, armour: &str| CompanionView {
        portrait: Some(portrait.into()),
        appearance: Some(6),
        armour: Some(armour.into()),
        good_evil: None,
        name: name.as_bytes().to_vec(),
        selectable: true,
    };
    ViewModel {
        party_selection: Some(PartySelectionView {
            slots: 9,
            companions: vec![
                Some(companion("po_ptrask", "Trask", "g_a_class4001")),
                None,
                Some(companion("po_pcarth", "Carth", "g_a_clothes01")),
            ],
            opening: if open { vec![0] } else { vec![2] },
            forced: if open { vec![0] } else { Vec::new() },
            open,
            cancel: !open,
            change,
        }),
        ..ViewModel::default()
    }
}

/// The talk-table lines of the screen's message boxes (`kjk_game::screens::party`):
/// one forced in must stay, Back refused, and KOTOR 2's "You are unable to
/// change your party at this time."
const MUST_STAY: u32 = 42406;
const CANNOT_CANCEL: u32 = 42405;
const UNABLE: u32 = 108_426;

/// `tags` pressed in turn on the party screen alone, over `vm`: what it
/// raised (a message box it asks for among them).
fn told(vm: &ViewModel, tags: &[&str]) -> Vec<Intent> {
    let mut screen = crate::screens::party::Party::default();
    let mut out = Vec::new();
    for tag in tags {
        screen.press(tag, vm, &mut out);
    }
    out
}

/// A message box asked for with talk-table line `strref`.
fn says(strref: u32) -> Vec<Intent> {
    vec![Intent::OpenFor("message_box", strref.to_string())]
}

pub(super) fn all() -> Vec<Check> {
    let mut assets = Fake::new();
    let tags: Vec<String> = ["BTN_NPC", "LBL_CHAR", "LBL_NA"]
        .iter()
        .flat_map(|prefix| (0..3).map(move |slot| format!("{prefix}{slot}")))
        .chain(
            [
                "LBL_COUNT",
                "LBL_NPC_NAME",
                "LBL_3D",
                "BTN_ACCEPT",
                "BTN_DONE",
                "BTN_BACK",
            ]
            .map(String::from),
        )
        .collect();
    let controls = tags
        .iter()
        .enumerate()
        .map(|(at, tag)| button(tag, [20, 10 + at as i32 * 12, 100, 10], b""))
        .collect();
    assets
        .layouts
        .insert("partyselection", root(640, 480, controls));

    let vm = table(true, PartyChange::May);
    let mut stack = opened("party", &mut assets, &vm);
    let shown = |stack: &crate::screen::Stack, tag: &str| {
        stack
            .state_of(tag, &vm)
            .map(|state| (state.fill, state.hidden, state.disabled))
    };
    let slots = [
        shown(&stack, "LBL_CHAR0"),
        shown(&stack, "LBL_NA0"),
        shown(&stack, "LBL_NA1"),
        shown(&stack, "BTN_NPC1"),
    ];
    let fresh = words(&stack, &vm, "LBL_COUNT");
    presses(&mut stack, &mut assets, &vm, &["BTN_NPC0"]);
    let name = words(&stack, &vm, "LBL_NPC_NAME");
    let forced = told(&vm, &["BTN_NPC0", "BTN_ACCEPT"]);
    // Back on a screen whose script allows no backing out.
    let back = told(&vm, &["BTN_BACK"]);
    presses(&mut stack, &mut assets, &vm, &["BTN_NPC2"]);
    let figure = stack.state_of("LBL_3D", &vm).and_then(|state| state.scene);
    presses(&mut stack, &mut assets, &vm, &["BTN_ACCEPT"]);
    let full = words(&stack, &vm, "LBL_COUNT");
    let done = (
        presses(&mut stack, &mut assets, &vm, &["BTN_DONE"]),
        stack.is_open(),
    );

    // A pad: the slot its focus is on, X (a double click) adds it.
    let mut pad = opened("party", &mut assets, &vm);
    presses(&mut pad, &mut assets, &vm, &["BTN_NPC2"]);
    pad.step(&mut assets, &vm, &keys(&[Key::Primary]));
    let pad_added = words(&pad, &vm, "LBL_COUNT");

    // Opened in play, Carth chosen, Add or Remove pressed, then Done.
    let in_play = |change: PartyChange, assets: &mut Fake| {
        let vm = table(false, change);
        let mut stack = opened("party", assets, &vm);
        presses(&mut stack, assets, &vm, &["BTN_NPC2"]);
        let greyed = disabled(&stack, &vm, "BTN_ACCEPT");
        (greyed, told(&vm, &["BTN_NPC2", "BTN_ACCEPT", "BTN_DONE"]))
    };
    let looking = in_play(PartyChange::LookOnly, &mut assets);
    let changing = in_play(PartyChange::May, &mut assets);
    let refused = in_play(PartyChange::Refused(UNABLE), &mut assets);
    let closed = |picks: [u8; 2]| vec![Intent::Game(GameAction::ChooseParty(Some(picks)))];
    let then_closed = |mut said: Vec<Intent>| {
        said.push(Intent::Close);
        said
    };

    vec![
        check("party_selection", {
            expect(
                &format!("Trask's portrait, Carth's slot, none in the second: {slots:?}"),
                slots
                    == [
                        Some((Some("po_ptrask".into()), false, false)),
                        Some((None, true, false)),
                        Some((None, false, false)),
                        Some((None, false, true)),
                    ],
            )
            .and_then(|()| expect(&format!("one more may come: {fresh:?}"), fresh == "1"))
            .and_then(|()| {
                expect(
                    &format!(
                        "Trask named, forced in, Remove says he must stay: {name:?} {forced:?}"
                    ),
                    name == "Trask" && forced == says(MUST_STAY),
                )
            })
            .and_then(|()| {
                expect(
                    &format!("Back says the party must be accepted: {back:?}"),
                    back == says(CANNOT_CANCEL),
                )
            })
            .and_then(|()| {
                expect(
                    &format!("Carth shown dressed in what he wears: {figure:?}"),
                    figure
                        == Some(SceneView::Dressed {
                            appearance: 6,
                            armour: Some("g_a_clothes01".into()),
                            good_evil: None,
                        }),
                )
            })
            .and_then(|()| expect(&format!("Carth added: {full:?}"), full == "0"))
            .and_then(|()| {
                expect(
                    &format!("a pad's X adds the slot it is on: {pad_added:?}"),
                    pad_added == "0",
                )
            })
            .and_then(|()| {
                expect(
                    &format!("Done sends both and closes: {done:?}"),
                    done == (closed([0, 2]), false),
                )
            })
            .and_then(|()| {
                expect(
                    &format!("in play in KOTOR 1 it only shows: {looking:?}"),
                    looking == (true, then_closed(Vec::new())),
                )
            })
            .and_then(|()| {
                expect(
                    &format!("in play in KOTOR 2 Carth is removed: {changing:?}"),
                    changing == (false, then_closed(closed([u8::MAX; 2]))),
                )
            })
            .and_then(|()| {
                expect(
                    &format!("in play where KOTOR 2 refuses, it says why: {refused:?}"),
                    refused == (false, then_closed(says(UNABLE))),
                )
            })
            .map(|()| "portraits, picks, the one chosen dressed, Done, Back, in play".into())
        }),
        check("party_stand_ins", stand_ins()),
        check("party_both_of_a_pair", both_of_a_pair(&KOTOR2_PLACES)),
        check("party_both_of_a_pair_moved", both_of_a_pair(&MOVED_PLACES)),
    ]
}

/// KOTOR 2's party selection layout: where each of its twelve places is.
/// Hanharr's (10) lies over Mira's (7), and the Disciple's (11) over the
/// Handmaiden's (4). The ten others form a ring with an empty middle row.
const KOTOR2_PLACES: [[i32; 2]; 12] = [
    [118, 135],
    [201, 135],
    [284, 135],
    [78, 218],
    [325, 218],
    [78, 301],
    [325, 301],
    [118, 384],
    [201, 384],
    [284, 384],
    [118, 384],
    [325, 218],
];

/// The free places KOTOR 2's layout has, in the middle of its ring.
const RING_MIDDLE: [[i32; 2]; 2] = [[161, 218], [244, 218]];

/// A mod's layout that already gives Hanharr and the Disciple places of
/// their own, in the ring's lower middle row.
const MOVED_PLACES: [[i32; 2]; 12] = {
    let mut places = KOTOR2_PLACES;
    places[10] = [161, 301];
    places[11] = [244, 301];
    places
};

/// All twelve of KOTOR 2's companions available, as a mod that recruits
/// both of each pair makes them, over a layout with the places `at`. Every
/// companion shows in a place of its own. On KOTOR 2's layout Hanharr and
/// the Disciple move to the free places in the ring's middle. On a layout
/// that already gives them places of their own, they keep those.
fn both_of_a_pair(at: &[[i32; 2]; 12]) -> Result<String, String> {
    let mut assets = Fake::new();
    let controls = (["BTN_NPC", "LBL_CHAR", "LBL_NA"].iter().enumerate())
        .flat_map(|(piece, prefix)| (0..12).map(move |npc| (piece, npc, prefix)))
        .map(|(piece, npc, prefix)| {
            let [left, top] = at[npc];
            let inset = if piece == 0 { 0 } else { INSET };
            let extent = [left + inset, top + inset, 80 - 2 * inset, 80 - 2 * inset];
            Control {
                id: (piece * 12 + npc) as i32,
                moveto: (piece == 0).then(|| ring_link(npc)),
                kind: if piece == 0 {
                    Kind::Button
                } else {
                    Kind::Label
                },
                ..button(&format!("{prefix}{npc}"), extent, b"")
            }
        })
        .collect();
    assets
        .layouts
        .insert("partyselection", root(800, 600, controls));
    let companions = (0..12)
        .map(|npc| {
            Some(CompanionView {
                portrait: Some(format!("po_p{npc}")),
                appearance: None,
                armour: None,
                good_evil: None,
                name: format!("Companion {npc}").into_bytes(),
                selectable: true,
            })
        })
        .collect();
    let vm = ViewModel {
        party_selection: Some(PartySelectionView {
            slots: 12,
            companions,
            opening: Vec::new(),
            forced: Vec::new(),
            open: true,
            cancel: false,
            change: PartyChange::May,
        }),
        ..ViewModel::default()
    };
    let mut stack = opened("party", &mut assets, &vm);
    stack.step(&mut assets, &vm, &keys(&[]));
    let hidden: Vec<String> = (0..12)
        .flat_map(|npc| [format!("BTN_NPC{npc}"), format!("LBL_CHAR{npc}")])
        .filter(|tag| stack.hidden(tag, &vm))
        .collect();
    expect(
        &format!("every companion shown, hidden: {hidden:?}"),
        hidden.is_empty(),
    )?;
    let places: Vec<[i32; 2]> = (0..12)
        .filter_map(|npc| stack.extent_of(&format!("BTN_NPC{npc}")))
        .map(|extent| [extent.left, extent.top])
        .collect();
    let want = match at[10] == at[7] {
        true => RING_MIDDLE,
        false => [at[10], at[11]],
    };
    expect(
        &format!("Hanharr and the Disciple in {want:?}: {places:?}"),
        places.get(10..) == Some(&want[..]) && places[..10] == at[..10],
    )?;
    let inset = (stack.extent_of("BTN_NPC10"), stack.extent_of("LBL_CHAR10"));
    expect(
        &format!("Hanharr's portrait inside his button: {inset:?}"),
        inset.0.zip(inset.1).is_some_and(|(button, portrait)| {
            portrait.left == button.left + INSET
                && portrait.top == button.top + INSET
                && portrait.width == 80 - 2 * INSET
        }),
    )?;
    let [left, top] = at[3];
    let hover = UiInput {
        pointer: Some([left as f32 + 40.0, top as f32 + 40.0]),
        moved: true,
        ..keys(&[])
    };
    stack.step(&mut assets, &vm, &hover);
    let from = stack.focused().map(str::to_string);
    stack.step(&mut assets, &vm, &keys(&[Key::Right]));
    let to = stack.focused().map(str::to_string);
    let next = if at[10] == at[7] {
        "BTN_NPC10"
    } else {
        "BTN_NPC4"
    };
    expect(
        &format!("Right from BTN_NPC3 reaches {next}: {from:?} to {to:?}"),
        from.as_deref() == Some("BTN_NPC3") && to.as_deref() == Some(next),
    )?;
    Ok(format!(
        "twelve places, Hanharr and the Disciple at {want:?}, Right from BTN_NPC3 reaches {next}"
    ))
}

/// How far the probe layouts set a portrait inside its button, on each side.
const INSET: i32 = 4;

/// A focus link of KOTOR 2's ring. The Right key from the middle row's left
/// place (3) goes across the ring to its right place (4).
fn ring_link(npc: usize) -> MoveTo {
    MoveTo {
        up: -1,
        down: -1,
        left: -1,
        right: if npc == 3 { 4 } else { -1 },
    }
}

/// KOTOR 2's stand-in slots: with Hanharr (10) available and the Disciple
/// (11) not, Hanharr's slot shows in place of Mira's (7), and the
/// Handmaiden's (4) shows, not the Disciple's.
fn stand_ins() -> Result<String, String> {
    let tags: Vec<String> = ["BTN_NPC", "LBL_CHAR", "LBL_NA"]
        .iter()
        .flat_map(|prefix| [4, 7, 10, 11].map(|slot| format!("{prefix}{slot}")))
        .collect();
    let mut assets = Fake::new();
    let controls = tags
        .iter()
        .enumerate()
        .map(|(at, tag)| button(tag, [20, 10 + at as i32 * 12, 100, 10], b""))
        .collect();
    assets
        .layouts
        .insert("partyselection", root(640, 480, controls));
    let mut companions = vec![None; 12];
    companions[10] = Some(CompanionView {
        portrait: Some("po_phanharr".into()),
        appearance: None,
        armour: None,
        good_evil: None,
        name: b"Hanharr".to_vec(),
        selectable: true,
    });
    let vm = ViewModel {
        party_selection: Some(PartySelectionView {
            slots: 12,
            companions,
            opening: Vec::new(),
            forced: Vec::new(),
            open: true,
            cancel: false,
            change: PartyChange::May,
        }),
        ..ViewModel::default()
    };
    let stack = opened("party", &mut assets, &vm);
    let hidden: Vec<&String> = tags
        .iter()
        .filter(|tag| stack.state_of(tag, &vm).is_some_and(|state| state.hidden))
        .collect();
    // LBL_NA10 is hidden too: Hanharr is available.
    let want = [
        "BTN_NPC7",
        "BTN_NPC11",
        "LBL_CHAR7",
        "LBL_CHAR11",
        "LBL_NA7",
        "LBL_NA10",
        "LBL_NA11",
    ];
    expect(&format!("hidden: {hidden:?}"), hidden == want)?;
    Ok("Hanharr's slot in Mira's place, the Handmaiden's shown".into())
}

/// Where the party screen opens: on the first slot with a companion
/// offered (the first slot, or the third with the first two empty), and
/// on OK with no table told yet.
pub(super) fn first_focus() -> Vec<Check> {
    let mut assets = Fake::new();
    let controls = (0..3)
        .map(|slot| format!("BTN_NPC{slot}"))
        .chain(["BTN_DONE".to_string()])
        .enumerate()
        .map(|(at, tag)| button(&tag, [20, 10 + at as i32 * 40, 100, 30], b""))
        .collect();
    assets
        .layouts
        .insert("partyselection", root(640, 480, controls));
    let mut opening = |vm: &ViewModel| {
        let mut stack = opened("party", &mut assets, vm);
        stack.step(&mut assets, vm, &keys(&[]));
        stack.focused().map(str::to_string)
    };
    let first = opening(&table(false, PartyChange::May));
    let mut gap = table(false, PartyChange::May);
    if let Some(table) = gap.party_selection.as_mut() {
        table.companions[0] = None;
    }
    let third = opening(&gap);
    let none = opening(&ViewModel::default());
    let at = |tag: &str| Some(tag.to_string());
    vec![check(
        "party_first_focus",
        expect(
            &format!("first offered slot, past empty ones, else OK: {first:?} {third:?} {none:?}"),
            first == at("BTN_NPC0") && third == at("BTN_NPC2") && none == at("BTN_DONE"),
        )
        .map(|()| "opens on the first companion offered, else OK".into()),
    )]
}
