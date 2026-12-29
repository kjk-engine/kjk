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
pub const ORIGINAL_DESC: &str = "Your controller bindings from before the update.";
/// The box over the main menu that says so (`Original`).
pub const ORIGINAL_BOX: &str = "pad_original";
/// `ORIGINAL_NOTICE`'s value for a player who had changed no controller
/// binding: the box waits for a controller to play (`original_notice`), so
/// a player who plays with keys alone is never told.
pub const ORIGINAL_ON_PAD: &str = "pad";
/// Its words and its two buttons: Keep my old controls applies Old
/// Controls at once; Use new controls, or Back, keeps the new ones.
pub const ORIGINAL_WORDS: &str = "Controller default controls have been updated. Your old ones are saved as the custom preset: \"Old Controls\".\n\nUse the new controller bindings menu to compare. You can freely switch at any later time.";
pub const KEEP_OLD: &str = "Keep my old controls";
/// The setting Keep my old controls sends: Old Controls in use in every
/// combat mode's controls. It is never kept.
pub const USE_OLD: &str = "pad_use_old";
pub const USE_NEW: &str = "Use new controls";

/// `ORIGINAL_BOX`: the update's message, with Keep my old controls, which
/// applies the preset the update saved (`ORIGINAL_MARK`), and Use new
/// controls, which closes it. Back keeps the new controls too.
pub struct Original(super::message::Message);

impl Default for Original {
    fn default() -> Original {
        Original(super::message::Message::new(ORIGINAL_WORDS))
    }
}

/// Whether the preset the update kept is there still (`original_kept`).
fn original_preset(vm: &crate::vm::ViewModel) -> bool {
    (1..=super::key_mapping::PAD_CUSTOM_MAX).any(|number| original_kept(vm, number))
}

impl crate::screen::Screen for Original {
    fn id(&self) -> crate::screen::ScreenId {
        crate::screen::ScreenId(ORIGINAL_BOX)
    }

    fn layout(&self) -> &str {
        "confirm"
    }

    fn state(&self, control: &Control, vm: &crate::vm::ViewModel) -> ControlState {
        let words = |words: &str| ControlState {
            text: Some(strings::bytes(words)),
            ..ControlState::default()
        };
        match control.tag.as_str() {
            "BTN_OK" => words(USE_NEW),
            "BTN_CANCEL" if original_preset(vm) => words(KEEP_OLD),
            "BTN_CANCEL" => ControlState {
                hidden: true,
                ..ControlState::default()
            },
            _ => self.0.state(control, vm),
        }
    }

    fn press(&mut self, tag: &str, vm: &crate::vm::ViewModel, out: &mut Vec<Intent>) {
        match tag {
            "BTN_OK" => out.push(Intent::Close),
            "BTN_CANCEL" => {
                out.push(Intent::Close);
                if original_preset(vm) {
                    out.push(Intent::Setting(USE_OLD.into(), String::new()));
                }
            }
            _ => {}
        }
    }

    /// Back keeps the new controls, as Use new controls does.
    fn back(&mut self, out: &mut Vec<Intent>) {
        out.push(Intent::Close);
    }

    fn first_focus(&self) -> Option<&str> {
        Some("BTN_OK")
    }

    fn fit_drawn(
        &mut self,
        gui: &mut Gui,
        textures: &mut dyn crate::draw::Textures,
        source: crate::skin::Source,
    ) {
        self.0.fit_drawn(gui, textures, source);
        // Both buttons as wide as the longer of their words, with a
        // fifth more and two buttons' heights of room about them, and no wider than the words
        // over them: a standard confirm button cut "Keep my old controls"
        // to "Keep my".
        let room = gui
            .find("LB_MESSAGE")
            .map_or(gui.extent.width, |list| list.extent.width);
        let wide = gui.find("BTN_OK").cloned().map_or(0.0, |button| {
            [USE_NEW, KEEP_OLD]
                .iter()
                .filter_map(|words| {
                    crate::paint::row_wide(textures, source, &button, &strings::bytes(words), &[])
                })
                .fold(0.0_f32, f32::max)
        });
        for control in &mut gui.controls {
            if matches!(control.tag.as_str(), "BTN_OK" | "BTN_CANCEL") {
                let wanted = ((wide * 1.2).ceil() as i32 + 2 * control.extent.height).min(room);
                control.extent.width = control.extent.width.max(wanted);
            }
        }
        // As much room under the last button as over the words.
        self.0.even(gui, textures, source);
    }
}

/// Whether the saved preset `number` (from 1) is the one an update kept
/// (`ORIGINAL_MARK`).
pub fn original_kept(vm: &crate::vm::ViewModel, number: usize) -> bool {
    (vm.settings
        .get(&format!("padpreset.{number}.{ORIGINAL_MARK}")))
    .is_some_and(|mark| mark == "1")
}

/// The intents that show `ORIGINAL_BOX` over the main menu, once: where
/// the setting asks for it (with `ORIGINAL_ON_PAD`, once a controller
/// plays), the box, and the setting emptied so it never shows again. None
/// otherwise.
pub fn original_notice(vm: &crate::vm::ViewModel) -> Vec<Intent> {
    let asked = vm.settings.get(ORIGINAL_NOTICE).map_or("", String::as_str);
    if asked.is_empty() || (asked == ORIGINAL_ON_PAD && !vm.pad_playing) {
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
/// button. Bind it on the Bindings tab." For more than one, their names
/// joined ("A and B", "A, B and C") have none, and the list binds them.
pub fn unbound_words(labels: &[String]) -> String {
    let names = match labels {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    };
    if labels.len() > 1 {
        format!("After the update, {names} have no button. Bind them on the Bindings tab.")
    } else {
        format!("After the update, {names} has no button. Bind it on the Bindings tab.")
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
/// bindings by button and by action, by one button on both (the left
/// stick's click, `SHOW_BUTTON`), and by a right click: on the Layout
/// tab's panel, picker or focused callout it opens the Bindings list with
/// its cursor on the action's row, and on a bound row of the Bindings list
/// it opens the Layout tab with the action's button's callout lit
/// (`show`). The bumpers only step the tabs. Off, nothing links them.
pub const SHOW_LINKS: bool = true;
/// The hint of the left stick's click that shows the action on the other
/// tab (`SHOW_BUTTON`), on the Layout tab and on the Bindings tab.
pub const SHOW_IN_BINDINGS: &str = "Show in Bindings";
pub const SHOW_ON_LAYOUT: &str = "Show on Layout";
/// Shorter words for the hints above, in turn, where the bar has no room
/// (`Screen::pad_hint_shorter`). Never the button alone, which names
/// nothing.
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

/// Whether moving passes the tab `tag`, the controller menu's or Mouse and
/// Keyboard's, by: while a pad plays its bumpers step
/// the tabs, so the cursor never stops on one. The keys reach them, and the
/// mouse clicks them.
pub fn passes(tag: &str, vm: &crate::vm::ViewModel) -> bool {
    use super::key_mapping::{TAB_BINDINGS, TAB_SETTINGS};
    vm.pad_playing
        && (TABS.iter().any(|(tab, ..)| *tab == tag) || [TAB_BINDINGS, TAB_SETTINGS].contains(&tag))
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

/// How long a hold of the pad's Y lasts (`Hold`). A press let go before
/// then and after `TAP_SECONDS` is no tap, and does nothing.
pub const HOLD_SECONDS: f32 = 2.0;
/// A press of Y let go sooner than this is a tap: on the Bindings tab, and
/// in the Layout tab's picker, it opens the section filter.
pub const TAP_SECONDS: f32 = 0.3;
/// Y as the game sends it pressed and let go (`key_mapping::PAD_RAW`).
/// The pad's button that opens the presets' dropdown on the Layout tab
/// and on the Bindings tab alike (View, `Key::Third`), and the one that
/// shows a binding's row on the other tab (the left stick's click; the
/// right stick's works the switch of sets of controls, `control_sets`).
pub const PRESETS_BUTTON: &str = "Select";
pub const SHOW_BUTTON: &str = "LeftThumb";
pub const SHOW_DOWN: &str = "Pad:LeftThumb";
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
    /// How long it lasts, where not `HOLD_SECONDS` (`lasting`).
    length: Option<f32>,
}

impl Hold {
    /// A hold that lasts `seconds`, in place of `HOLD_SECONDS`.
    pub fn lasting(seconds: f32) -> Self {
        Self {
            length: Some(seconds),
            ..Self::default()
        }
    }

    fn length(&self) -> f32 {
        self.length.unwrap_or(HOLD_SECONDS)
    }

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
        let length = self.length();
        if let Some(held) = self.held.as_mut() {
            *held += dt.max(0.0);
            if *held >= length {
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
        self.held.map(|held| (held / self.length()).clamp(0.0, 1.0))
    }

    /// Stops a hold under way, as when the screen stops taking it.
    pub fn stop(&mut self) {
        self.held = None;
        self.done = false;
    }
}
