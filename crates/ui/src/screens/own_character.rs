//! A guest's choice of what to play in a multi-PC session
//! (`own_character`, on KOTOR's `confirm` box): make a new character, play
//! their own parked character, borrow the parked character of a player who
//! is not there, or play a companion (`vm::OwnCharacterView`). The game
//! opens it once for a guest who has no character of their own, and the
//! in-game menu's Your Character opens it again. Cancel or Back leaves the
//! guest playing what they play now.

use fmt_odyssey::gui::{Control, Gui};

use crate::intent::{GameAction, Intent};
use crate::paint::{ControlState, ListView, Row};
use crate::screen::{ListMode, Screen, ScreenId};
use crate::screens::tab::{hidden, text};
use crate::strings;
use crate::vm::{OwnPick, ViewModel};

/// The screen's name.
pub const NAME: &str = "own_character";
/// The list of the question and the choices.
const LIST: &str = "LB_MESSAGE";
/// Width and list height in layout pixels so the question plus up to four
/// character choices all fit without scrolling in a 1-line confirm box.
const BOX_WIDTH: i32 = 380;
const LIST_HEIGHT: i32 = 156;

pub struct OwnCharacter;

impl Screen for OwnCharacter {
    fn id(&self) -> ScreenId {
        ScreenId(NAME)
    }

    fn layout(&self) -> &str {
        "confirm"
    }

    fn shape(&self, gui: &mut Gui) {
        let Some(list) = gui.find(LIST) else {
            return;
        };
        let old_w = gui.extent.width;
        let new_w = old_w.max(BOX_WIDTH);
        let dw = new_w - old_w;
        let old_h = list.extent.height;
        let new_h = old_h.max(LIST_HEIGHT);
        let room = list.extent.top.max(10);
        let cancel_h = gui
            .find("BTN_CANCEL")
            .map_or(24, |control| control.extent.height);
        for control in &mut gui.controls {
            match control.tag.as_str() {
                LIST => {
                    control.extent.width += dw;
                    control.extent.height = new_h;
                    if let Some(proto) = control.proto.as_deref_mut() {
                        proto.extent.width += dw;
                    }
                    if let Some(bar) = control.scrollbar.as_deref_mut() {
                        bar.extent.left += dw;
                        bar.extent.height = new_h;
                    }
                }
                "BTN_CANCEL" => {
                    control.extent.left = (new_w - control.extent.width) / 2;
                    control.extent.top = room + new_h + room;
                }
                _ => {}
            }
        }
        let total_h = room + new_h + room + cancel_h + room;
        gui.extent.left -= dw / 2;
        gui.extent.width = new_w;
        gui.extent.top += (gui.extent.height - total_h) / 2;
        gui.extent.height = total_h;
    }

    fn state(&self, control: &Control, vm: &ViewModel) -> ControlState {
        match control.tag.as_str() {
            LIST => {
                let choices = vm.own_character.iter().flat_map(|view| &view.choices);
                let rows = std::iter::once(strings::bytes(strings::OWN_CHARACTER_ASK))
                    .chain(choices.map(|choice| choice.words.clone()))
                    .map(|text| Row {
                        text,
                        ..Row::default()
                    })
                    .collect();
                ControlState {
                    list: Some(ListView {
                        rows,
                        ..ListView::default()
                    }),
                    ..ControlState::default()
                }
            }
            "BTN_OK" => hidden(),
            "BTN_CANCEL" => text(strings::CANCEL),
            _ => ControlState::default(),
        }
    }

    fn list_mode(&self, _list: &str) -> ListMode {
        ListMode::Instant
    }

    fn press(&mut self, tag: &str, _: &ViewModel, out: &mut Vec<Intent>) {
        if tag == "BTN_CANCEL" {
            out.push(Intent::Close);
        }
    }

    /// The first row is the question; each row after it is a choice.
    fn row(&mut self, list: &str, index: usize, vm: &ViewModel, out: &mut Vec<Intent>) {
        let Some(choice) = (list == LIST)
            .then_some(index.checked_sub(1))
            .flatten()
            .and_then(|at| vm.own_character.as_ref()?.choices.get(at))
        else {
            return;
        };
        out.push(Intent::Close);
        out.push(match choice.pick {
            OwnPick::Create => Intent::Open("chargen:midgame"),
            OwnPick::Claim(slot) => Intent::Game(GameAction::ClaimPc(slot)),
            OwnPick::Companion => Intent::Game(GameAction::PlayCompanion),
        });
    }

    fn first_focus(&self) -> Option<&str> {
        Some(LIST)
    }
}
