//! The box that asks "Keep these settings?" over the graphics menu
//! (https://github.com/kjk-engine/roadmap/issues/27), after a change that
//! slowed the game down or a new window mode or resolution. The game opens
//! and closes it (`game::graphics_guard`).

use fmt_odyssey::gui::{Control, Gui};

use crate::draw::Textures;
use crate::intent::Intent;
use crate::paint::ControlState;
use crate::screen::{Screen, ScreenId};
use crate::skin::Source;
use crate::strings;
use crate::vm::ViewModel;

/// The box that asks whether to keep a graphics change (`KeepSettings`).
pub const KEEP_SETTINGS: &str = "keep_graphics";

/// The box the game opens over the graphics menu when the frame rate falls
/// to less than half after a change, or when Apply changes the window mode
/// or resolution. It asks "Keep these settings?" in KOTOR's confirmation
/// box. Keep keeps the change. Undo, Back or the end of the
/// countdown puts the settings back as they were, and the Undo button counts
/// the seconds left down. The game closes the box once it has the
/// answer.
pub struct KeepSettings {
    asked: crate::screens::message::Message,
}

impl KeepSettings {
    pub fn new(vm: &ViewModel) -> KeepSettings {
        KeepSettings {
            asked: crate::screens::message::Message::new(if vm.keep_display {
                strings::KEEP_DISPLAY_ASK
            } else {
                strings::KEEP_SETTINGS_ASK
            }),
        }
    }
}

impl Screen for KeepSettings {
    fn id(&self) -> ScreenId {
        ScreenId(KEEP_SETTINGS)
    }

    fn layout(&self) -> &str {
        "confirm"
    }

    fn state(&self, control: &Control, vm: &ViewModel) -> ControlState {
        let words = |words: String| ControlState {
            text: Some(strings::bytes(&words)),
            ..ControlState::default()
        };
        match control.tag.as_str() {
            "BTN_OK" => words(strings::KEEP.into()),
            "BTN_CANCEL" => words(match vm.keep_graphics {
                Some(left) => format!("{} ({})", strings::UNDO, left.ceil().max(0.0) as u32),
                None => strings::UNDO.into(),
            }),
            _ => self.asked.state(control, vm),
        }
    }

    fn press(&mut self, tag: &str, _: &ViewModel, out: &mut Vec<Intent>) {
        match tag {
            "BTN_OK" => out.push(Intent::KeepGraphics(true)),
            "BTN_CANCEL" => out.push(Intent::KeepGraphics(false)),
            _ => {}
        }
    }

    fn first_focus(&self) -> Option<&str> {
        Some("BTN_CANCEL")
    }

    fn back_button(&self) -> Option<&str> {
        Some("BTN_CANCEL")
    }

    fn fit_drawn(&mut self, gui: &mut Gui, textures: &mut dyn Textures, source: Source) {
        self.asked.fit_drawn(gui, textures, source);
        self.asked.even(gui, textures, source);
    }
}

/// The box as the game opens it, with 12 seconds left.
pub fn keep_stand_in(
    _: &mut dyn crate::catalogue::Source,
    vm: &mut crate::vm::ViewModel,
) -> Result<(), String> {
    vm.keep_graphics = Some(12.0);
    Ok(())
}
