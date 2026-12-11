//! A guest's choice of what to play in a multi-PC session
//! (`own_character`, on KOTOR's `confirm` box): make a new character, play
//! their own parked character, borrow the parked character of a player who
//! is not there, or play a companion (`vm::OwnCharacterView`). The game
//! opens it once for a guest who has no character of their own, and the
//! in-game menu's Your Character opens it again. Cancel or Back leaves the
//! guest playing what they play now.

use fmt_odyssey::gui::Control;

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

pub struct OwnCharacter;

impl Screen for OwnCharacter {
    fn id(&self) -> ScreenId {
        ScreenId(NAME)
    }

    fn layout(&self) -> &str {
        "confirm"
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
        Some("BTN_CANCEL")
    }
}
