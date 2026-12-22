//! The controller menu: three screens that share one row of tabs, as the
//! key mapping's tabs look, where the tabs of the key mapping stand.
//! - Layout (`pad_presets`): the presets, each drawn on a controller.
//! - Bindings (`pad_bindings`): the list of the controller's bindings.
//! - Settings (`options_controller`): the controller's options.
//!
//! A tab pressed swaps the screen for its own (`Intent::Swap`). The bumpers
//! step through the tabs (`Screen::tabs`), and a click presses one. Each of
//! the three screens gives its tabs' state, presses and tags from here.
//!
//! The menu opens on the tab the player last had open (`TAB_SETTING`). The
//! setting is written when a tab is pressed and read when the menu opens,
//! never while it stays open.

use fmt_odyssey::gui::{Control, Gui, Rect};

use crate::intent::Intent;
use crate::paint::ControlState;
use crate::strings;

/// The three screens' names (`screens::open`).
pub const LAYOUT: &str = "pad_presets";
pub const BINDINGS: &str = "pad_bindings";
pub const SETTINGS: &str = "options_controller";

/// The tabs in order: the control's tag, the screen it opens and its
/// words. The tags are the key mapping's tabs', which the Bindings tab has
/// from its layout.
pub const TABS: [(&str, &str, &str); 3] = [
    ("BTN_Filter_Move", LAYOUT, "Layout"),
    ("BTN_Filter_Game", BINDINGS, "Bindings"),
    ("BTN_Filter_Mini", SETTINGS, "Settings"),
];

/// The setting that remembers the tab last open: its screen's name. With
/// none set, or one not a tab's, the menu opens on Layout.
pub const TAB_SETTING: &str = "menu.controller_tab";

/// The screen the menu opens on: the tab last open (`TAB_SETTING`), else
/// Layout.
pub fn remembered(vm: &crate::vm::ViewModel) -> &'static str {
    let last = vm.settings.get(TAB_SETTING);
    TABS.iter()
        .map(|(_, screen, _)| *screen)
        .find(|screen| last.is_some_and(|last| last == screen))
        .unwrap_or(LAYOUT)
}

/// The setting that lists the controller actions an update left without a
/// button, by their settings' names joined with commas (`next_feat`): an
/// update's new default for one was already another's, so the action was
/// left unbound rather than take it. The menu says so once, as it next
/// opens (`unbound_notice`), and empties the setting.
pub const UNBOUND_NOTICE: &str = "notice.pad_unbound";
/// The box that says which actions an update left without a button
/// (`unbound_words`).
pub const UNBOUND_BOX: &str = "pad_unbound";

/// The setting that has the main menu say once that an update made the
/// controller's bindings Default and saved the ones before as a custom
/// preset (`ORIGINAL_NAME`): "1" until the box shows (`ORIGINAL_BOX`).
pub const ORIGINAL_NOTICE: &str = "notice.pad_original";
/// The name of that saved preset, short enough for a preset's name
/// (`key_mapping::PRESET_NAME_LONGEST`).
pub const ORIGINAL_NAME: &str = "Old Controls";
/// The setting under the saved preset's own (`padpreset.<number>.old`)
/// that marks it as the update's, so its page says what it is
/// (`ORIGINAL_DESC`). Saving over the preset or deleting it drops it.
pub const ORIGINAL_MARK: &str = "old";
/// What the page of that saved preset says (`original_kept`).
pub const ORIGINAL_DESC: &str = "Your controller controls from before the update to the new default layout, saved for you then. Apply this preset to go back to them. Delete or save over this as desired.";
/// The box over the main menu that says so (`original_words`).
pub const ORIGINAL_BOX: &str = "pad_original";

/// The words of `ORIGINAL_BOX`.
pub fn original_words() -> String {
    format!(
        "Your controller controls have a new default layout, and it is now in \
         use. Your previous controller controls are saved as the custom preset \
         \"{ORIGINAL_NAME}\". To go back to them, apply that preset on the \
         Layout tab of the Controller menu. Mouse and keyboard players can \
         ignore this."
    )
}

/// Whether the saved preset `number` (from 1) is the one an update kept
/// (`ORIGINAL_MARK`).
pub fn original_kept(vm: &crate::vm::ViewModel, number: usize) -> bool {
    (vm.settings
        .get(&format!("padpreset.{number}.{ORIGINAL_MARK}")))
    .is_some_and(|mark| mark == "1")
}

/// The intents that show `ORIGINAL_BOX` over the main menu, once: where
/// the setting asks for it, the box, and the setting emptied so it never
/// shows again. None otherwise.
pub fn original_notice(vm: &crate::vm::ViewModel) -> Vec<Intent> {
    if !vm
        .settings
        .get(ORIGINAL_NOTICE)
        .is_some_and(|asked| !asked.is_empty())
    {
        return Vec::new();
    }
    vec![
        Intent::Open(ORIGINAL_BOX),
        Intent::Setting(ORIGINAL_NOTICE.into(), String::new()),
    ]
}

/// The actions `UNBOUND_NOTICE` lists, by their names in the Bindings
/// list, in its order: none where it lists none, and a name the
/// Bindings list does not have is left out.
pub fn unbound_labels(vm: &crate::vm::ViewModel) -> Vec<String> {
    let listed = vm.settings.get(UNBOUND_NOTICE).map_or("", String::as_str);
    (listed.split(','))
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .filter_map(|name| {
            (vm.pad_keys.iter())
                .find(|row| row.action == name)
                .map(|row| row.label.clone())
        })
        .collect()
}

/// The words of the box that says which actions an update left without a
/// button (`UNBOUND_BOX`): "After the update, Next feat attack has no
/// button. Bind it in the Bindings list." For more than one, their names
/// joined ("A and B", "A, B and C") have none, and the list binds them.
pub fn unbound_words(labels: &[String]) -> String {
    let names = match labels {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    };
    if labels.len() > 1 {
        format!("After the update, {names} have no button. Bind them in the Bindings list.")
    } else {
        format!("After the update, {names} has no button. Bind it in the Bindings list.")
    }
}

/// The intents that open the menu on `screen`, and first, once after an
/// update left actions without a button (`UNBOUND_NOTICE`), the box that
/// says so over it, the setting emptied so it never shows again.
pub fn open_with_notice(screen: &'static str, vm: &crate::vm::ViewModel) -> Vec<Intent> {
    let mut out = vec![Intent::Open(screen)];
    if !unbound_labels(vm).is_empty() {
        out.push(Intent::Open(UNBOUND_BOX));
    }
    if vm
        .settings
        .get(UNBOUND_NOTICE)
        .is_some_and(|listed| !listed.is_empty())
    {
        out.push(Intent::Setting(UNBOUND_NOTICE.into(), String::new()));
    }
    out
}

/// A trial: the Layout and Bindings tabs link to each other, the same
/// bindings by button and by action. The bumper that steps to the other
/// tab carries the cursor's action there (`Screen::tab_carry`), and its
/// hint says so: RB from the Layout tab's panel, picker or focused callout
/// opens the Bindings list with its cursor on the action's row, and LB
/// from a bound row of the Bindings list opens the Layout tab with the
/// action's button's callout lit (`show`). A right click on the row does
/// the same. Off, the bumpers only step the tabs.
pub const SHOW_LINKS: bool = true;
/// The hint of the bumper that carries the action, on the Layout tab and
/// on the Bindings tab.
pub const SHOW_IN_BINDINGS: &str = "Show in Bindings";
pub const SHOW_ON_LAYOUT: &str = "Show on Layout";
/// Shorter words for the hints above, in turn, where the bar has no room
/// (`Screen::pad_hint_shorter`). Never the button alone, which would read as
/// the other bumper's Tabs.
pub const SHOW_SHORTER: [(&str, &[&str]); 2] = [
    (SHOW_IN_BINDINGS, &["In Bindings", "Bindings"]),
    (SHOW_ON_LAYOUT, &["On Layout", "Layout"]),
];

/// The intents that swap the menu to its tab `screen` showing `what`
/// there (`pad_bindings` for `next_feat`, `pad_presets` for
/// `next_feat:RightThumb`), remembered as the tab last open as a press of
/// the tab is.
pub fn show(screen: &'static str, what: &str) -> Vec<Intent> {
    vec![
        Intent::SwapFor(screen, what.to_string()),
        Intent::Setting(TAB_SETTING.into(), screen.into()),
    ]
}

/// The title the three screens share.
pub const TITLE: &str = strings::CONTROLLER;

/// The tabs' tags, for `Screen::tabs`.
pub fn tags() -> Vec<&'static str> {
    TABS.iter().map(|(tag, ..)| *tag).collect()
}

/// The state of the tab `tag` on the screen `own`, if `tag` is a tab: its
/// words, drawn as the chosen tab when it is `own`'s.
pub fn state(tag: &str, own: &str) -> Option<ControlState> {
    let (_, screen, words) = TABS
        .iter()
        .find(|(tab, ..)| tab.eq_ignore_ascii_case(tag))?;
    Some(ControlState {
        text: Some(strings::bytes(words)),
        selected: *screen == own,
        look: crate::paint::Look {
            tab: true,
            ..crate::paint::Look::default()
        },
        ..ControlState::default()
    })
}

/// The tab `tag` pressed on the screen `own`: another screen's tab swaps
/// to it, and the menu remembers it (`TAB_SETTING`). True when `tag` is a
/// tab.
pub fn press(tag: &str, own: &str, out: &mut Vec<Intent>) -> bool {
    let Some((_, screen, _)) = TABS.iter().find(|(tab, ..)| tab.eq_ignore_ascii_case(tag)) else {
        return false;
    };
    if *screen != own {
        out.push(Intent::Swap(screen));
        out.push(Intent::Setting(TAB_SETTING.into(), (*screen).into()));
    }
    true
}

/// Where the key mapping's layout has its three tabs (800 x 600): each
/// one's left, and the top, width and height they share.
const LEFTS: [i32; 3] = [144, 330, 508];
const ROW: (i32, i32, i32) = (104, 140, 22);

/// Adds the tabs to a layout that has none (the options' page), as copies
/// of its button `like` without a frame, where the key mapping has its
/// own.
pub fn add(gui: &mut Gui, like: &str) {
    let Some(original) = gui.find(like).cloned() else {
        return;
    };
    let mut id = gui
        .controls
        .iter()
        .map(|control| control.id)
        .max()
        .unwrap_or(0);
    for ((tag, ..), left) in TABS.iter().zip(LEFTS) {
        if gui.find(tag).is_some() {
            continue;
        }
        id += 1;
        let mut text = original.text.clone();
        if let Some(text) = text.as_mut() {
            text.strref = None;
            text.text.clear();
        }
        gui.controls.push(Control {
            id,
            tag: (*tag).into(),
            extent: Rect {
                left,
                top: ROW.0,
                width: ROW.1,
                height: ROW.2,
            },
            border: None,
            hilight: None,
            selected: None,
            hilight_selected: None,
            moveto: None,
            text,
            ..original.clone()
        });
    }
}

/// Links each tab to the tab beside it, so that Left and Right step along
/// the tabs. Up and Down go to the nearest control. Without the links,
/// Right from the first tab goes to the page's first row, which stands
/// nearer than the next tab. A page that clears its links (`unlink`)
/// calls this afterwards.
pub fn link(gui: &mut Gui) {
    let ids: Vec<Option<i32>> = TABS
        .iter()
        .map(|(tag, ..)| gui.find(tag).map(|control| control.id))
        .collect();
    let beside = |at: usize, by: isize| {
        at.checked_add_signed(by)
            .and_then(|to| ids.get(to).copied().flatten())
            .unwrap_or(-1)
    };
    for (at, (tag, ..)) in TABS.iter().enumerate() {
        let links = fmt_odyssey::gui::MoveTo {
            up: -1,
            down: -1,
            left: beside(at, -1),
            right: beside(at, 1),
        };
        for control in &mut gui.controls {
            if control.tag.eq_ignore_ascii_case(tag) {
                control.moveto = Some(links);
            }
        }
    }
}

/// How long the pad's Y is held to discard the edits not yet saved, or to
/// restore the preset the bindings came from (`Hold`).
pub const HOLD_SECONDS: f32 = 2.0;
/// A press of Y let go sooner than this is a tap: on the Bindings tab, and
/// in the Layout tab's picker, it opens the section filter.
pub const TAP_SECONDS: f32 = 0.3;
/// Y as the game sends it pressed and let go (`key_mapping::PAD_RAW`).
pub const Y_DOWN: &str = "Pad:North";
pub const Y_UP: &str = "Released:Pad:North";

/// What a press of Y came to (`Hold::raw`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Held {
    /// Y went down, and the hold started.
    Started,
    /// Y let go soon: a tap.
    Tapped,
    /// Y let go before the hold's end: nothing happens, and the ring empties.
    Cancelled,
}

/// A hold of the pad's Y for `HOLD_SECONDS`, timed in real time
/// (`Screen::animate`'s seconds), so that its ring fills alike at every
/// frame rate. It is done once (`due`); letting go sooner cancels it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Hold {
    /// Seconds Y has been held, while it is.
    held: Option<f32>,
    /// The hold reached its end and is waiting to be acted on.
    done: bool,
}

impl Hold {
    /// A raw key (`Screen::raw`): Y down starts the hold, and Y up ends it.
    /// None for any other key.
    pub fn raw(&mut self, key: &str) -> Option<Held> {
        match key {
            Y_DOWN => {
                self.held = Some(0.0);
                self.done = false;
                Some(Held::Started)
            }
            Y_UP => {
                let held = self.held.take()?;
                Some(if held < TAP_SECONDS {
                    Held::Tapped
                } else {
                    Held::Cancelled
                })
            }
            _ => None,
        }
    }

    /// Time passing: `dt` seconds more of the hold, while Y is held.
    pub fn tick(&mut self, dt: f32) {
        if let Some(held) = self.held.as_mut() {
            *held += dt.max(0.0);
            if *held >= HOLD_SECONDS {
                self.held = None;
                self.done = true;
            }
        }
    }

    /// Whether the hold reached its end since last asked.
    pub fn due(&mut self) -> bool {
        std::mem::take(&mut self.done)
    }

    /// How far the hold has gone, 0 to 1, while Y is held, and 1 once it
    /// reached its end until that is acted on (`due`): so the frame the
    /// warning opens follows one at the hold's end, as the game's rumble
    /// needs for its end's pulse.
    pub fn progress(&self) -> Option<f32> {
        if self.done {
            return Some(1.0);
        }
        self.held.map(|held| (held / HOLD_SECONDS).clamp(0.0, 1.0))
    }

    /// Stops a hold under way, as when the screen stops taking it.
    pub fn stop(&mut self) {
        self.held = None;
        self.done = false;
    }
}
