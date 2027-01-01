//! The in-game options (`optionsingame`, the menu bar's last tab), where
//! Escape opens the menu: saving and loading (`save_load`), the settings'
//! screens, quitting to the main menu, and a break (P10) in KOTOR's
//! autopause button's place. A guest cannot save or load. A
//! host loads for every player.
//!
//! Quit asks first, KOTOR's box (`CSWGuiInGameOptions::OnQuit`: its 42348,
//! OK and Cancel), and OK ends the game for the main menu (`ReallyQuit`).
//! A second button under it quits to the desktop, asking the same (issue
//! 48; the games leave that to the main menu's Exit).
//!
//! A guest of a multi-PC session has two more buttons under those: Your
//! Character opens their choice of what to play (`own_character`), and Go
//! to the Leader sends their character to stand beside the party's leader
//! (`GameAction::WarpToLeader`, which the host refuses in combat, for a
//! character who is down, and during a conversation).

use fmt_odyssey::gui::{Control, Gui};

use crate::draw::Textures;
use crate::intent::{GameAction, Intent, SessionIntent};
use crate::paint::ControlState;
use crate::screen::{Screen, ScreenId};
use crate::screens::message::Message;
use crate::screens::tab::{Page, enabled, text};
use crate::skin::Source;
use crate::strings;
use crate::vm::{BreakButton, ViewModel};

/// The button that quits to the desktop, made from `BTN_QUIT` (`shape`).
const DESKTOP: &str = "BTN_QUITDESKTOP";
/// The button to the Interface page, made from `BTN_SOUND` (`shape`).
const INTERFACE: &str = crate::screens::options::INTERFACE_BUTTON;
/// A multi-PC guest's buttons, made below `DESKTOP` in turn (`shape`).
const OWN: &str = "BTN_OWNCHARACTER";
const WARP: &str = "BTN_WARPTOLEADER";
/// The box that asks before quitting, and what it quits to.
const ASK: &str = "quit_confirm";
const TO_MENU: &str = "menu";
const TO_DESKTOP: &str = "desktop";
/// "Do you really want to quit?" (TSL adds that the progress is not saved).
const REALLY_QUIT: u32 = 42348;

pub struct OptionsInGame;

impl Page for OptionsInGame {
    const NAME: &'static str = "options_in_game";
    const LAYOUT: &'static str = "optionsingame";

    fn state(&self, control: &Control, vm: &ViewModel) -> ControlState {
        match control.tag.as_str() {
            "BTN_AUTOPAUSE" => match vm.calls.button {
                BreakButton::Break => text(strings::BREAK),
                BreakButton::Resume => text(strings::RESUME),
                BreakButton::Off => ControlState {
                    disabled: true,
                    ..text(strings::BREAK)
                },
            },
            "BTN_SAVEGAME" => enabled(vm.here.is_some()),
            "BTN_LOADGAME" => enabled(vm.load_in_play),
            "BTN_QUIT" => text(strings::QUIT_TO_MENU),
            DESKTOP => text(strings::QUIT_TO_DESKTOP),
            INTERFACE => text(strings::INTERFACE),
            OWN | WARP if vm.own_character.is_none() => crate::screens::tab::hidden(),
            OWN => ControlState {
                disabled: vm
                    .own_character
                    .as_ref()
                    .is_none_or(|view| view.choices.is_empty()),
                ..text(strings::OWN_CHARACTER)
            },
            WARP => text(strings::WARP_TO_LEADER),
            _ => ControlState::default(),
        }
    }

    fn press(&mut self, tag: &str, vm: &ViewModel, out: &mut Vec<Intent>) {
        match tag {
            "BTN_AUTOPAUSE" => {
                let action = match vm.calls.button {
                    BreakButton::Break => GameAction::Break,
                    BreakButton::Resume => GameAction::Resume,
                    BreakButton::Off => return,
                };
                out.extend([Intent::Game(action), Intent::CloseAll]);
            }
            "BTN_QUIT" => out.push(Intent::OpenFor(ASK, TO_MENU.into())),
            DESKTOP => out.push(Intent::OpenFor(ASK, TO_DESKTOP.into())),
            "BTN_SAVEGAME" => out.push(Intent::Open("save")),
            "BTN_LOADGAME" => out.push(Intent::Open("load")),
            OWN if vm
                .own_character
                .as_ref()
                .is_some_and(|view| !view.choices.is_empty()) =>
            {
                out.push(Intent::Open(crate::screens::own_character::NAME));
            }
            WARP if vm.own_character.is_some() => {
                out.extend([Intent::Game(GameAction::WarpToLeader), Intent::CloseAll]);
            }
            "BTN_GAMEPLAY" => out.push(Intent::Open("options_gameplay")),
            "BTN_FEEDBACK" => out.push(Intent::Open("options_feedback")),
            "BTN_GRAPHICS" => out.push(Intent::Open("options_graphics")),
            "BTN_SOUND" => out.push(Intent::Open("options_sound")),
            INTERFACE => out.push(Intent::Open("options_interface")),
            _ => {}
        }
    }

    fn first_focus(&self) -> Option<&str> {
        Some("BTN_GAMEPLAY")
    }

    /// Save Game; where the game may not be saved now, Load Game; where no
    /// game may be loaded either, Gameplay.
    fn first_focuses(&self, _: &ViewModel) -> Vec<String> {
        ["BTN_SAVEGAME", "BTN_LOADGAME", "BTN_GAMEPLAY"]
            .map(str::to_string)
            .to_vec()
    }

    /// `BTN_QUIT`'s copy one button's pitch below it (`copy_below`), the
    /// Interface page's button under Sound, as on the main options page (the
    /// two quit buttons move down a pitch to make room for it), and the
    /// guest's two buttons below `DESKTOP`.
    fn shape(&self, gui: &mut Gui) {
        crate::screens::copy_below(gui, "BTN_QUIT", DESKTOP);
        let (Some(sound), Some(graphics)) = (gui.find("BTN_SOUND"), gui.find("BTN_GRAPHICS"))
        else {
            return;
        };
        let (left, below, pitch) = (
            sound.extent.left,
            sound.extent.top,
            sound.extent.top - graphics.extent.top,
        );
        for control in &mut gui.controls {
            if control.extent.left == left && control.extent.top > below {
                control.extent.top += pitch;
            }
        }
        crate::screens::copy_below(gui, "BTN_SOUND", INTERFACE);
        crate::screens::copy_below(gui, DESKTOP, OWN);
        crate::screens::copy_below(gui, OWN, WARP);
        // The left column already fills from BTN_SAVEGAME down to BTN_EXIT, so
        // place the multi-PC guest buttons inside the right-hand panel when
        // LB_DESC is present (staying completely clear of Close and the frame).
        if let Some(panel) = gui.find("LB_DESC").map(|c| c.extent) {
            let pad = 14;
            let width = (panel.width - 2 * pad).max(120);
            for (index, tag) in [OWN, WARP].into_iter().enumerate() {
                if let Some(button) = gui.controls.iter_mut().find(|c| c.tag == tag) {
                    button.extent.left = panel.left + pad;
                    button.extent.top = panel.top + pad + pitch * index as i32;
                    button.extent.width = width;
                }
            }
        }
    }
}

/// KOTOR's box before quitting (`confirm`, 42348): OK quits to the main
/// menu or the desktop, Cancel goes back to the menu.
pub struct Quit {
    desktop: bool,
    asked: Message,
}

impl Quit {
    pub fn new(to: &str) -> Option<Quit> {
        match to {
            TO_MENU => Some(false),
            TO_DESKTOP => Some(true),
            _ => None,
        }
        .map(|desktop| Quit {
            desktop,
            asked: Message::strref(REALLY_QUIT, Vec::new()),
        })
    }
}

impl Screen for Quit {
    fn id(&self) -> ScreenId {
        ScreenId(ASK)
    }

    fn layout(&self) -> &str {
        "confirm"
    }

    fn state(&self, control: &Control, vm: &ViewModel) -> ControlState {
        match control.tag.as_str() {
            "LB_MESSAGE" => self.asked.state(control, vm),
            "BTN_OK" => text(strings::OK),
            "BTN_CANCEL" => text(strings::CANCEL),
            _ => ControlState::default(),
        }
    }

    fn press(&mut self, tag: &str, _: &ViewModel, out: &mut Vec<Intent>) {
        match tag {
            "BTN_OK" if self.desktop => out.push(Intent::Quit),
            "BTN_OK" => out.extend([Intent::CloseAll, Intent::Session(SessionIntent::ToMenu)]),
            "BTN_CANCEL" => out.push(Intent::Close),
            _ => {}
        }
    }

    fn first_focus(&self) -> Option<&str> {
        Some("BTN_CANCEL")
    }

    fn fit_drawn(&mut self, gui: &mut Gui, textures: &mut dyn Textures, source: Source) {
        self.asked.fit_drawn(gui, textures, source);
    }
}
