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

/// Both terminal screens accept the same numbered reply shortcuts.
fn reply_key(key: &str, offered: usize) -> Option<u8> {
    key.strip_prefix("Digit")
        .or_else(|| key.strip_prefix("Numpad"))
        .and_then(|n| n.parse::<u8>().ok())
        .and_then(|n| n.checked_sub(1))
        .filter(|nth| *nth < 9 && usize::from(*nth) < offered)
}

static NONE: ComputerView = ComputerView {
    message: Vec::new(),
    replies: Vec::new(),
    host_only: Vec::new(),
    asking: false,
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
/// words (host-only story replies faded to a guest, R5); the Leave row under
/// them while the conversation may be left (faded while it is locked, R6).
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
                    look: Look {
                        dimmed: computer.host_only.get(nth).copied().unwrap_or(false),
                        ..Look::default()
                    },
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

/// The terminal's message pane, with a waiting line appended while the guest
/// waits for the host to approve a story reply (R5).
fn message(computer: &ComputerView) -> ControlState {
    if !computer.asking {
        return description(&computer.message);
    }
    let mut text = computer.message.clone();
    if !text.is_empty() {
        text.extend_from_slice(b"\n\n");
    }
    text.extend_from_slice(crate::strings::COMPUTER_WAITING_HOST.as_bytes());
    description(&text)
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
            "LB_MESSAGE" => message(computer),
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
        let nth = reply_key(key, view(vm).replies.len());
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
    alignment_guard: f32,
}

#[derive(Clone, Copy, Default)]
enum SandboxPage {
    #[default]
    Main,
    Jedi,
    Alignment,
    Levels,
    ConfirmReset,
}

impl SandboxComputer {
    pub fn new(game: vfs::Game) -> Self {
        Self {
            game,
            page: SandboxPage::Main,
            alignment_guard: 0.0,
        }
    }

    fn options(&self, vm: &ViewModel) -> Vec<(Vec<u8>, SandboxPage, Option<Intent>)> {
        use SandboxPage::*;
        use strings::sandbox as words;
        let page = |label, next| (strings::bytes(label), next, None);
        let action = |label, intent| (strings::bytes(label), self.page, Some(intent));
        match self.page {
            Main => vec![
                page(words::class_label(self.game), Jedi),
                page(words::ALIGNMENT, Alignment),
                page(words::LEVELS, Levels),
                action(words::REFILL, Intent::SandboxRefill),
                action(words::WORKBENCH, Intent::Open("upgrade_select")),
                action(words::LOG_OUT, Intent::Close),
            ],
            Jedi => {
                let terminal = &vm.sandbox.terminal;
                let select = |id| (!terminal.second_locked).then_some(Intent::SandboxJedi(id));
                terminal
                    .choices
                    .iter()
                    .map(|(row, name)| (name.clone(), Jedi, select(Some(*row))))
                    .chain([
                        (strings::bytes(words::NONE), Jedi, select(None)),
                        page(words::BACK, Main),
                    ])
                    .collect()
            }
            Alignment => {
                let adjust = |label, ten, decrease| {
                    action(label, Intent::SandboxAlignment { ten, decrease })
                };
                vec![
                    adjust("-10", true, true),
                    adjust("-1", false, true),
                    adjust("+1", false, false),
                    adjust("+10", true, false),
                    page(words::BACK, Main),
                ]
            }
            Levels => vec![
                action(words::UNDO, Intent::SandboxRewind { all: false }),
                page(words::RESET, ConfirmReset),
                page(words::BACK, Main),
            ],
            ConfirmReset => vec![
                page(words::NO, Levels),
                (
                    strings::bytes(words::YES),
                    Levels,
                    Some(Intent::SandboxRewind { all: true }),
                ),
            ],
        }
    }

    fn choose(&mut self, index: usize, vm: &ViewModel, out: &mut Vec<Intent>) {
        if let Some((_, next, intent)) = self.options(vm).into_iter().nth(index) {
            self.page = next;
            out.extend(intent);
        }
    }

    fn computer(&self, vm: &ViewModel) -> ComputerView {
        use strings::sandbox as words;
        let terminal = &vm.sandbox.terminal;
        let message = match self.page {
            SandboxPage::Main => strings::bytes(words::COMPUTER),
            SandboxPage::Jedi => words::class_status(self.game, terminal),
            SandboxPage::Alignment => words::alignment(terminal.alignment),
            SandboxPage::ConfirmReset => strings::bytes(words::RESET_QUESTION),
            SandboxPage::Levels => words::level(terminal.level),
        };
        ComputerView {
            message,
            replies: self
                .options(vm)
                .into_iter()
                .map(|(label, _, _)| label)
                .collect(),
            host_only: Vec::new(),
            asking: false,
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
            REPLIES => {
                let mut state = replies(&self.computer(vm));
                if matches!(self.page, SandboxPage::Jedi)
                    && vm.sandbox.terminal.second_locked
                    && let Some(list) = state.list.as_mut()
                {
                    for row in list
                        .rows
                        .iter_mut()
                        .take(vm.sandbox.terminal.choices.len() + 1)
                    {
                        row.look.dimmed = true;
                    }
                }
                state
            }
            tag if tag.starts_with("LBL_COMP_") || tag.starts_with("LBL_REP_") => {
                crate::screens::tab::hidden()
            }
            _ => ControlState::default(),
        }
    }

    fn press(&mut self, _: &str, _: &ViewModel, _: &mut Vec<Intent>) {}

    fn row(&mut self, list: &str, index: usize, vm: &ViewModel, out: &mut Vec<Intent>) {
        if list != REPLIES {
            return;
        }
        // The Alignment link and -1 occupy the same reply row.
        if index == 1 && matches!(self.page, SandboxPage::Alignment) && self.alignment_guard > 0.0 {
            return;
        }
        self.alignment_guard = if index == 1 && matches!(self.page, SandboxPage::Main) {
            0.3
        } else {
            0.0
        };
        self.choose(index, vm, out);
    }

    fn advance(&mut self, dt: f32, _: &mut Vec<Intent>) {
        self.alignment_guard = (self.alignment_guard - dt).max(0.0);
    }

    fn raw(&mut self, key: &str, vm: &ViewModel, out: &mut Vec<Intent>) -> bool {
        let index = reply_key(key, self.options(vm).len()).map(usize::from);
        if let Some(index) = index {
            self.choose(index, vm, out);
        }
        index.is_some()
    }

    fn back(&mut self, out: &mut Vec<Intent>) {
        match self.page {
            SandboxPage::Main => out.push(Intent::Close),
            SandboxPage::ConfirmReset => self.page = SandboxPage::Levels,
            _ => self.page = SandboxPage::Main,
        }
    }
}
