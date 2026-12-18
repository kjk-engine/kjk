//! A computer's conversation (`computer`): the line in the upper screen,
//! the replies numbered below it, the player's Computer Use and Repair
//! with the spikes and parts the scripts count. A reply is taken by its
//! row (pointer, Up and Down, Enter) or by its number; with none offered,
//! Enter or a click ends the line. While the conversation may be left (R6), a Leave
//! row stands under the replies. The game opens and closes it with the
//! conversation; Back does nothing.

use fmt_odyssey::gui::Control;

use crate::input::Key;
use crate::intent::Intent;
use crate::paint::{ControlState, ListView, Look, Row};
use crate::screen::{ListMode, Screen, ScreenId};
use crate::screens::pages::description;
use crate::screens::tab::text;
use crate::strings;
use crate::vm::{ComputerView, ViewModel};

const REPLIES: &str = "LB_REPLIES";

static NONE: ComputerView = ComputerView {
    message: Vec::new(),
    replies: Vec::new(),
    computer_use: 0,
    spikes: 0,
    repair: 0,
    parts: 0,
    leave: None,
    leave_key: Vec::new(),
};

pub struct Computer;

fn view(vm: &ViewModel) -> &ComputerView {
    vm.computer.as_ref().unwrap_or(&NONE)
}

/// The replies as the list shows them: "1. …", each row as tall as its
/// words; the Leave row under them while the conversation may be left
/// (faded while it is locked, R6).
fn replies(computer: &ComputerView) -> ControlState {
    let leave = computer.leave.map(|offered| Row {
        text: strings::leave(&computer.leave_key),
        look: Look {
            dimmed: !offered,
            ..Look::default()
        },
        ..Row::default()
    });
    ControlState {
        list: Some(ListView {
            rows: computer
                .replies
                .iter()
                .enumerate()
                .map(|(nth, reply)| Row {
                    text: strings::reply(nth, reply),
                    ..Row::default()
                })
                .chain(leave)
                .collect(),
            fit: true,
            pick: true,
            ..ListView::default()
        }),
        ..ControlState::default()
    }
}

impl Screen for Computer {
    fn id(&self) -> ScreenId {
        ScreenId("computer")
    }

    fn layout(&self) -> &str {
        "computer"
    }

    fn list_mode(&self, list: &str) -> ListMode {
        if list == REPLIES {
            ListMode::Instant
        } else {
            ListMode::Scroll
        }
    }

    fn state(&self, control: &Control, vm: &ViewModel) -> ControlState {
        let computer = view(vm);
        match control.tag.as_str() {
            "LB_MESSAGE" => description(&computer.message),
            REPLIES => replies(computer),
            "LBL_COMP_SKILL_VAL" => text(computer.computer_use),
            "LBL_COMP_SPIKES_VAL" => text(computer.spikes),
            "LBL_REP_SKILL_VAL" => text(computer.repair),
            "LBL_REP_UNITS_VAL" => text(computer.parts),
            _ => ControlState::default(),
        }
    }

    fn press(&mut self, _: &str, _: &ViewModel, _: &mut Vec<Intent>) {}

    fn row(&mut self, list: &str, index: usize, vm: &ViewModel, out: &mut Vec<Intent>) {
        if list != REPLIES {
            return;
        }
        let computer = view(vm);
        if index == computer.replies.len() {
            if computer.leave == Some(true) {
                out.push(Intent::Leave);
            }
        } else if let Ok(nth) = u8::try_from(index) {
            out.push(Intent::Answer(Some(nth)));
        }
    }

    fn back(&mut self, _: &mut Vec<Intent>) {}

    /// A click skips a line with no reply to take, as Enter does.
    fn clicked(&mut self, vm: &ViewModel, out: &mut Vec<Intent>) -> bool {
        let skip = view(vm).replies.is_empty();
        if skip {
            out.push(Intent::Answer(None));
        }
        skip
    }

    fn key(&mut self, key: Key, vm: &ViewModel, out: &mut Vec<Intent>) -> bool {
        let skip = key == Key::Activate && view(vm).replies.is_empty();
        if skip {
            out.push(Intent::Answer(None));
        }
        skip
    }

    fn raw(&mut self, key: &str, vm: &ViewModel, out: &mut Vec<Intent>) -> bool {
        let offered = view(vm).replies.len();
        let nth = key
            .strip_prefix("Digit")
            .or_else(|| key.strip_prefix("Numpad"))
            .and_then(|n| n.parse::<u8>().ok())
            .and_then(|n| n.checked_sub(1))
            .filter(|nth| *nth < 9 && usize::from(*nth) < offered);
        if let Some(nth) = nth {
            out.push(Intent::Answer(Some(nth)));
        }
        nth.is_some()
    }

    fn first_focus(&self) -> Option<&str> {
        Some(REPLIES)
    }
}

/// The Sandbox terminal uses the native computer layout and Sandbox orders.
pub struct SandboxComputer {
    game: vfs::Game,
    page: SandboxPage,
}

#[derive(Clone, Copy, Default)]
enum SandboxPage {
    #[default]
    Main,
    Jedi,
    Alignment,
    Levels,
}

impl SandboxComputer {
    pub fn new(game: vfs::Game) -> Self {
        Self {
            game,
            page: SandboxPage::Main,
        }
    }

    fn class_choices(&self, vm: &ViewModel) -> &'static [(&'static str, Option<u8>)] {
        if self.game != vfs::Game::Kotor2 {
            return &[
                ("Guardian", Some(3)),
                ("Sentinel", Some(5)),
                ("Consular", Some(4)),
                ("None", None),
            ];
        }
        match vm
            .debug_character
            .as_ref()
            .and_then(|view| view.starting_class)
        {
            Some(3) => &[
                ("Jedi Weapon Master", Some(11)),
                ("Sith Marauder", Some(14)),
                ("None", None),
            ],
            Some(4) => &[
                ("Jedi Master", Some(12)),
                ("Sith Lord", Some(15)),
                ("None", None),
            ],
            Some(5) => &[
                ("Jedi Watchman", Some(13)),
                ("Sith Assassin", Some(16)),
                ("None", None),
            ],
            _ => &[("None", None)],
        }
    }

    fn options(&self, vm: &ViewModel) -> Vec<&'static str> {
        let options: &[&str] = match self.page {
            SandboxPage::Main => &[
                if self.game == vfs::Game::Kotor2 {
                    "Prestige class"
                } else {
                    "Jedi class"
                },
                "Alignment",
                "Level progression",
                "Log out",
                "Change Map",
            ],
            SandboxPage::Jedi => {
                return self
                    .class_choices(vm)
                    .iter()
                    .map(|(label, _)| *label)
                    .chain(["Back"])
                    .collect();
            }
            SandboxPage::Alignment => &["-10", "-1", "+1", "+10", "Back"],
            SandboxPage::Levels => &["Undo one level", "Reset to level 1", "Back"],
        };
        options.to_vec()
    }

    fn choose(&mut self, index: usize, vm: &ViewModel, out: &mut Vec<Intent>) {
        use SandboxPage::*;
        let action = match (self.page, index) {
            (Main, 0) => {
                self.page = Jedi;
                None
            }
            (Main, 1) => {
                self.page = Alignment;
                None
            }
            (Main, 2) => {
                self.page = Levels;
                None
            }
            (Main, 3) => {
                out.push(Intent::Close);
                None
            }
            (Main, 4) => {
                out.push(Intent::OpenFor("sandbox_travel", self.game.key().into()));
                None
            }
            (Jedi, index) => {
                if let Some((_, class)) = self.class_choices(vm).get(index) {
                    out.push(Intent::SandboxJedi(*class));
                } else {
                    self.page = Main;
                }
                None
            }
            (Alignment, 0..=3) => Some((if index == 0 || index == 3 { 5 } else { 4 }, index < 2)),
            (Levels, 0..=1) => Some((2 + index as u8, true)),
            (Levels, 2) | (Alignment, 4) => {
                self.page = Main;
                None
            }
            _ => None,
        };
        if let Some((row, back)) = action {
            out.push(Intent::DebugStep { row, back });
        }
    }

    fn computer(&self, vm: &ViewModel) -> ComputerView {
        let value = |row: usize| {
            vm.debug_character
                .as_ref()
                .and_then(|view| view.rows.get(row))
                .map_or_else(
                    || String::from("..."),
                    |row| String::from_utf8_lossy(&row.value).into_owned(),
                )
        };
        let message = match self.page {
            SandboxPage::Main => "Sandbox Computer".into(),
            SandboxPage::Jedi => format!(
                "Starting class: {}\n{}: {}\nUndo levels in the second class before changing or clearing it.",
                value(0),
                if self.game == vfs::Game::Kotor2 {
                    "Prestige class"
                } else {
                    "Jedi class"
                },
                value(1)
            ),
            SandboxPage::Alignment => format!(
                "Current alignment: {}\nDark side: 0. Light side: 100.",
                value(4)
            ),
            SandboxPage::Levels => format!(
                "Current level: {}\nUndo or reset levels while keeping your XP.",
                value(2)
            ),
        };
        ComputerView {
            message: strings::bytes(&message),
            replies: self
                .options(vm)
                .iter()
                .map(|label| strings::bytes(label))
                .collect(),
            computer_use: 0,
            spikes: 0,
            repair: 0,
            parts: 0,
            leave: None,
            leave_key: Vec::new(),
        }
    }
}

impl Screen for SandboxComputer {
    fn id(&self) -> ScreenId {
        ScreenId("sandbox_computer")
    }
    fn layout(&self) -> &str {
        "computer"
    }
    fn list_mode(&self, list: &str) -> ListMode {
        Computer.list_mode(list)
    }
    fn first_focus(&self) -> Option<&str> {
        Some(REPLIES)
    }

    fn state(&self, control: &Control, vm: &ViewModel) -> ControlState {
        match control.tag.as_str() {
            "LB_MESSAGE" => description(&self.computer(vm).message),
            REPLIES => replies(&self.computer(vm)),
            tag if tag.starts_with("LBL_COMP_") || tag.starts_with("LBL_REP_") => {
                crate::screens::tab::hidden()
            }
            _ => ControlState::default(),
        }
    }

    fn press(&mut self, _: &str, _: &ViewModel, _: &mut Vec<Intent>) {}

    fn row(&mut self, list: &str, index: usize, vm: &ViewModel, out: &mut Vec<Intent>) {
        if list == REPLIES {
            self.choose(index, vm, out);
        }
    }

    fn raw(&mut self, key: &str, vm: &ViewModel, out: &mut Vec<Intent>) -> bool {
        let index = key
            .strip_prefix("Digit")
            .or_else(|| key.strip_prefix("Numpad"))
            .and_then(|number| number.parse::<usize>().ok())
            .and_then(|number| number.checked_sub(1))
            .filter(|index| *index < self.options(vm).len());
        if let Some(index) = index {
            self.choose(index, vm, out);
        }
        index.is_some()
    }

    fn back(&mut self, out: &mut Vec<Intent>) {
        match self.page {
            SandboxPage::Main => out.push(Intent::Close),
            _ => self.page = SandboxPage::Main,
        }
    }
}
