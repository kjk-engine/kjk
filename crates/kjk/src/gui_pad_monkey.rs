//! `kjk gui monkey --menu controller` and `--menu keys` send random input
//! to the controller menu and to Mouse and Keyboard on a game's own data,
//! from fixed seeds. The test stands in for the game around the menu: the
//! gameplay options page opens the menu, and every setting a screen sets
//! is applied to settings kept in a file of the test's own. The rules of
//! the menu are checked after every step. `KJK_MONKEY_STEPS` replays steps
//! written out instead of random ones, and `KJK_MONKEY_TRACE` prints the
//! stack after every random step. `KJK_MONKEY_SETTINGS` names a settings
//! file each run starts from, and `KJK_MONKEY_SHOTS` the folder a replayed
//! `shot` step writes its picture into.

use std::collections::BTreeMap;
use std::panic::AssertUnwindSafe;
use std::path::PathBuf;

use kjk_game::settings::Settings;
use kjk_game::story_stage::{Scene, Staged};
use ui::input::{Key, UiInput};
use ui::intent::Intent;
use ui::screens::key_mapping::PAD_CUSTOM_MAX;
use ui::screens::{pad_menu, pad_presets, pad_unsaved};
use vfs::{Discovery, Game};

/// The page the menus are opened from, and its buttons for them.
const GAMEPLAY: &str = "options_gameplay";
const OPEN_CONTROLLER: &str = "BTN_DIFFICULTY";
const OPEN_KEYS: &str = "BTN_MOUSE";
const KEYMAP: &str = "options_keymap";
const KEY_ENTRY: &str = "key_entry";
const AIM_ASSIST: &str = "options_aim_assist";

const SIZES: [(u32, u32); 5] = [
    (1280, 800),
    (1920, 1080),
    (3840, 2160),
    (3440, 1440),
    (1440, 1080),
];
const KEYS: [Key; 16] = [
    Key::Up,
    Key::Down,
    Key::Left,
    Key::Right,
    Key::Activate,
    Key::Back,
    Key::Primary,
    Key::NextTab,
    Key::PrevTab,
    Key::NextPage,
    Key::PrevPage,
    Key::Accept,
    Key::Second,
    Key::ScrollUp,
    Key::ScrollDown,
    Key::Backspace,
];
/// The controls the screens of the two menus have, which a step presses or
/// points at.
const TAGS: [&str; 36] = [
    "BTN_Filter_Move",
    "BTN_Filter_Game",
    "BTN_Filter_Mini",
    "BTN_PREV",
    "BTN_NEXT",
    "BTN_APPLY",
    "BTN_DELETE",
    "BTN_RENAME",
    "BTN_SHARE",
    "BTN_BACK",
    "EDITBOX",
    "BTN_OK",
    "BTN_CANCEL",
    "BTN_DISCARD",
    "BTN_Accept",
    "BTN_Cancel",
    "BTN_Default",
    "BTN_DEFAULT",
    "BTN_TAB_BINDINGS",
    "BTN_TAB_SETTINGS",
    "CB_REVBUTTONS",
    "SLI_MOUSESEN",
    "BTN_PAD_South",
    "BTN_PAD_East",
    "BTN_PAD_LeftTrigger",
    "BTN_PAD_RightTrigger",
    "BTN_PAD_RightThumb",
    "BTN_PAD_DPadLeft",
    "BTN_PAD_Start",
    "BTN_PAD_LeftTrigger2",
    "LST_EDIT",
    "LST_PICK",
    "LST_EventList",
    "LST_PAD_SET_BOX",
    "LST_PAD_SETS",
    "LB_MESSAGE",
];
/// Letters a step types.
const TYPED: [&str; 8] = [
    "a",
    "Mine",
    "   ",
    "WWWWWWWWWWWWWWWWWWWWWWWWW",
    "Custom #3",
    "Default",
    "Ünïcødé ok",
    " x ",
];
/// The lists whose rows a step clicks.
const LISTS: [&str; 6] = [
    "LST_EventList",
    "LST_EDIT",
    "LST_PICK",
    "LB_MESSAGE",
    "LST_PAD_SET_BOX",
    "LST_PAD_SETS",
];
/// The keys and buttons a step presses by name, for the key entry.
const RAW: [&str; 33] = [
    "Pad:South",
    "Released:Pad:South",
    "Held:Pad:South",
    "Pad:East",
    "Released:Pad:East",
    "Pad:LeftTrigger",
    "Released:Pad:LeftTrigger",
    "Held:Pad:LeftTrigger",
    "Pad:RightTrigger",
    "Released:Pad:RightTrigger",
    "Held:Pad:RightTrigger",
    "Pad:LeftTrigger2",
    "Released:Pad:LeftTrigger2",
    "Pad:LeftThumb",
    "Released:Pad:LeftThumb",
    "Held:Pad:LeftThumb",
    "Pad:RightThumb",
    "Released:Pad:RightThumb",
    "Pad:DPadLeft",
    "Released:Pad:DPadLeft",
    "Pad:Start",
    "Escape",
    "Backspace",
    "Delete",
    "F2",
    "Enter",
    "Home",
    "KeyW",
    "KeyE",
    "ShiftLeft",
    "Released:ShiftLeft",
    "MouseLeft",
    "MouseRight",
];

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    fn fraction(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }

    fn chance(&mut self, share: f32) -> bool {
        self.fraction() < share
    }
}

/// Which menu a run is on.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Menu {
    Controller,
    Keys,
    /// The controller menu with Classic's controls beside Jedi Academy's,
    /// and its switch of the two (`control_sets`).
    Modes,
}

impl Menu {
    pub fn named(name: &str) -> Option<Menu> {
        match name {
            "controller" => Some(Menu::Controller),
            "keys" => Some(Menu::Keys),
            "modes" => Some(Menu::Modes),
            _ => None,
        }
    }
}

struct Run<'a> {
    staged: &'a mut Staged,
    /// Where a replayed `shot` step writes its picture.
    shots: PathBuf,
    settings: Settings,
    path: PathBuf,
    menu: Menu,
    window: (f32, f32),
    pointer: [f32; 2],
    log: Vec<String>,
    breaks: Vec<String>,
    refusals: BTreeMap<String, usize>,
    unhandled: BTreeMap<String, usize>,
    tops: BTreeMap<String, usize>,
    /// The controls that had the focus, each with its screen, and how often.
    focuses: BTreeMap<String, usize>,
    /// How many times the menu was left, and how many settings were set.
    left: usize,
    set: BTreeMap<String, usize>,
    /// The mods' controls, and the sets the menu switches between
    /// (`Menu::Modes`): neither on the other menus.
    inputs: session::mod_hooks::ModInputs,
    sets: Vec<ui::vm::PadSet>,
    /// The bindings of each set of controls but the one in use, as they were
    /// after the last step, with the one in use then.
    kept: (String, BTreeMap<String, String>),
}

impl Run<'_> {
    /// The view's copy of the settings brought up to date, as the game
    /// brings it (`Settings::shown`).
    fn show(&mut self) {
        let settings = &self.settings;
        let (inputs, sets) = (&self.inputs, &self.sets);
        let vm = self.staged.vm_mut();
        vm.pad_sets.clone_from(sets);
        vm.pad_set_view = settings.pad_set_view().to_string();
        vm.settings = settings.values_shown();
        vm.keys = settings.rows();
        vm.pad_keys = settings.pad_rows_with_mods(inputs);
        vm.pad_matched = settings.pad_preset_names();
        vm.pad_preset = settings.pad_preset_name();
        vm.pad_base = settings.pad_base_name();
        settings.show_presets(vm, inputs);
        vm.pad_custom_names = settings.pad_custom_names();
        vm.pad_unsaved = settings.pad_unsaved();
        // The last save, for the tabs' note, and the page the Layout tab
        // shows, which the Bindings tab follows.
        (vm.pad_saved, vm.pad_page) = settings.pad_saved();
        vm.gun_view = settings.gun_view();
        (vm.key_defaults, vm.mouse_defaults) = settings.keys_defaults();
    }

    /// The bindings in use made those of the set of controls shown, as the
    /// game makes them (`settings::follow_pad_set`): the menu's pick while it
    /// is open, else the mode's.
    fn follow(&mut self) {
        if self.menu != Menu::Modes {
            return;
        }
        let view = self.settings.pad_set_view().to_string();
        let binds = self.sets.iter().any(|set| set.id == view && set.binds);
        let want = if self.in_menu() && binds {
            view
        } else {
            self.staged.vm().pad_set.clone()
        };
        self.settings.note_pad_sets(&self.sets);
        if want != self.settings.pad_set() {
            self.settings.apply("pad_set", &want);
        }
    }

    fn input(&self, keys: Vec<Key>, dt: f32) -> UiInput {
        UiInput {
            keys,
            pointer: Some(self.pointer),
            window: self.window,
            scale_factor: 1.0,
            dt,
            ..UiInput::default()
        }
    }

    /// The window made `width` by `height` pixels.
    fn resize(&mut self, width: u32, height: u32) {
        self.window = (width as f32, height as f32);
        self.staged.set_size(ui::catalogue::Size {
            name: "monkey",
            pixels: (width, height),
            factor: 1.0,
        });
    }

    fn screens(&self) -> Vec<&'static str> {
        self.staged
            .stack()
            .screens()
            .map(|screen| screen.0)
            .collect()
    }

    /// Whether one of the menu's own screens is open.
    fn in_menu(&self) -> bool {
        let tabs = [
            pad_menu::LAYOUT,
            pad_menu::BINDINGS,
            pad_menu::SETTINGS,
            KEYMAP,
        ];
        tabs.iter().any(|tab| self.staged.stack().has(tab))
    }

    /// One frame of `input`, its intents carried out as the game carries
    /// them out.
    fn frame(&mut self, input: &UiInput) {
        let frame = self.staged.live(input);
        for why in frame.refusals {
            *self.refusals.entry(why).or_default() += 1;
        }
        for intent in frame.intents {
            match intent {
                Intent::Setting(key, value) => {
                    *self.set.entry(key.clone()).or_default() += 1;
                    self.settings.apply(&key, &value);
                    self.follow();
                    self.show();
                }
                Intent::Sound(_) | Intent::Remember(_) => {}
                other => {
                    let name = format!("{other:?}");
                    let name = name.split(['(', ' ', '{']).next().unwrap_or("").to_string();
                    *self.unhandled.entry(name).or_default() += 1;
                }
            }
        }
    }

    /// The menu opened from the gameplay page, as a player opens it.
    fn open(&mut self) {
        if !self.staged.stack().is_open() {
            open_gameplay(self.staged);
            let quiet = self.input(Vec::new(), 0.016);
            self.frame(&quiet);
        }
        if self.staged.stack().top().map(|screen| screen.0) == Some(GAMEPLAY) {
            self.staged.stack_mut().0.press(match self.menu {
                Menu::Controller | Menu::Modes => OPEN_CONTROLLER,
                Menu::Keys => OPEN_KEYS,
            });
            let quiet = self.input(Vec::new(), 0.016);
            self.frame(&quiet);
            self.frame(&quiet);
        }
    }

    /// Whether a player could press the control `tag` now: it shows, and
    /// no panel of the Layout tab is open over it. Under a panel only the
    /// panel's list is pressed.
    fn pressable(&self, tag: &str) -> bool {
        let (stack, vm) = (self.staged.stack(), self.staged.vm());
        if stack
            .state_of(tag, vm)
            .is_none_or(|state| state.hidden || state.disabled)
        {
            return false;
        }
        let layout = stack.top().map(|screen| screen.0) == Some(pad_menu::LAYOUT);
        let panel = layout && !stack.hidden(pad_presets::BOX, vm);
        !panel || [pad_presets::SLOTS, pad_presets::PICKS].contains(&tag)
    }

    /// One random step, and the words that describe it.
    fn step(&mut self, rng: &mut Rng) -> String {
        let dt = rng.below(301) as f32 / 1000.0;
        let pick = rng.below(100);
        let mut input;
        let described;
        if !self.in_menu() {
            self.open();
            return "open".into();
        }
        if pick < 34 {
            let key = KEYS[rng.below(KEYS.len())];
            described = format!("key {key:?} {:.0}", dt * 1000.0);
            input = self.input(vec![key], dt);
        } else if pick < 50 {
            let tag = TAGS[rng.below(TAGS.len())];
            if self.pressable(tag) {
                described = format!("press {tag}");
                self.staged.stack_mut().0.press(tag);
            } else {
                described = "wait 0".into();
            }
            input = self.input(Vec::new(), dt);
        } else if pick < 60 {
            let list = LISTS[rng.below(LISTS.len())];
            let row = if rng.chance(0.5) {
                rng.below(8)
            } else {
                rng.below(70)
            };
            if self.pressable(list) {
                described = format!("row {list} {row}");
                self.staged.stack_mut().0.click_row(list, row);
            } else {
                described = "wait 0".into();
            }
            input = self.input(Vec::new(), dt);
        } else if pick < 72 {
            // Half the pointer's moves go to a control, the rest anywhere.
            let tag = TAGS[rng.below(TAGS.len())];
            let aimed = self
                .staged
                .stack()
                .middle_of(tag, self.window)
                .filter(|_| rng.chance(0.5));
            self.pointer = aimed.unwrap_or([
                rng.fraction() * self.window.0,
                rng.fraction() * self.window.1,
            ]);
            let click = rng.chance(0.6);
            described = format!(
                "{} {:.0} {:.0}",
                if click { "click" } else { "point" },
                self.pointer[0],
                self.pointer[1],
            );
            input = self.input(Vec::new(), dt);
            input.moved = true;
            input.click = click;
            input.held = click;
        } else if pick < 77 {
            let notches = if rng.chance(0.5) { 1.0 } else { -1.0 } * (1 + rng.below(3)) as f32;
            described = format!("wheel {notches}");
            input = self.input(Vec::new(), dt);
            input.wheel = notches;
        } else if pick < 90 {
            let raw = RAW[rng.below(RAW.len())];
            described = format!("raw {raw}");
            input = self.input(Vec::new(), dt);
            input.raw = vec![raw.to_string()];
        } else if pick < 93 {
            let (width, height) = SIZES[rng.below(SIZES.len())];
            described = format!("size {width}x{height}");
            self.resize(width, height);
            input = self.input(Vec::new(), dt);
        } else if pick < 96 {
            // Letters typed, which only the box that renames a preset
            // takes: names long, blank, a slot's own or a built-in one's.
            let text = TYPED[rng.below(TYPED.len())];
            described = format!("type {text}");
            input = self.input(Vec::new(), dt);
            input.text = text.to_string();
        } else {
            described = format!("wait {:.0}", dt * 1000.0);
            input = self.input(Vec::new(), dt);
        }
        self.frame(&input);
        described
    }

    /// One step written out, as `KJK_MONKEY_STEPS` gives them and the
    /// random steps describe themselves: `open`, `press TAG`,
    /// `key NAME [MS]`, `wait MS`, `click X Y`, `point X Y`, `wheel N`,
    /// `row LIST N`, `raw NAME`, `size WxH`, `set KEY VALUE`, `type TEXT`
    /// `time N` (N quiet frames timed), `mode SET` (the combat mode in force),
    /// (letters typed), `pad KIND` (`xbox`, `playstation`), `keys` (the keys played
    /// with) or `focus` (the
    /// top screen and its focus printed).
    fn replay(&mut self, step: &str) -> Result<(), String> {
        let words: Vec<&str> = step.split_whitespace().collect();
        let ms = |at: usize, or: f32| -> f32 {
            words
                .get(at)
                .and_then(|ms| ms.parse::<f32>().ok())
                .unwrap_or(or)
                / 1000.0
        };
        let input = match words.as_slice() {
            ["open"] => {
                self.open();
                return Ok(());
            }
            ["press", tag] => {
                self.staged.stack_mut().0.press(tag);
                self.input(Vec::new(), 0.016)
            }
            ["key", name, ..] => {
                let key = KEYS
                    .iter()
                    .find(|key| format!("{key:?}") == *name)
                    .ok_or(format!("no key {name}"))?;
                self.input(vec![*key], ms(2, 16.0))
            }
            ["wait", _] => {
                let mut left = ms(1, 0.0);
                while left > 0.016 {
                    let input = self.input(Vec::new(), 0.016);
                    self.frame(&input);
                    left -= 0.016;
                }
                self.input(Vec::new(), left.max(0.0))
            }
            [how @ ("click" | "point"), x, y] => {
                self.pointer = [x.parse().unwrap_or(0.0), y.parse().unwrap_or(0.0)];
                let mut input = self.input(Vec::new(), 0.016);
                input.moved = true;
                input.click = *how == "click";
                input.held = input.click;
                input
            }
            ["wheel", notches] => {
                let mut input = self.input(Vec::new(), 0.016);
                input.wheel = notches.parse().unwrap_or(0.0);
                input
            }
            ["row", list, row] => {
                self.staged
                    .stack_mut()
                    .0
                    .click_row(list, row.parse().unwrap_or(0));
                self.input(Vec::new(), 0.016)
            }
            ["raw", name] => {
                let mut input = self.input(Vec::new(), 0.016);
                input.raw = vec![(*name).to_string()];
                input
            }
            ["size", size] => {
                let (width, height) = size.split_once('x').ok_or("size WxH")?;
                self.resize(
                    width.parse().unwrap_or(1920),
                    height.parse().unwrap_or(1080),
                );
                self.input(Vec::new(), 0.016)
            }
            ["time", frames] => {
                // How long a frame takes with nothing pressed, the fastest
                // and the middle one.
                let mut took: Vec<f32> = Vec::new();
                for _ in 0..frames.parse().unwrap_or(60) {
                    let quiet = self.input(Vec::new(), 0.016);
                    let from = std::time::Instant::now();
                    self.frame(&quiet);
                    took.push(from.elapsed().as_secs_f32() * 1000.0);
                }
                took.sort_by(f32::total_cmp);
                outln!(
                    "  {}: fastest {:.2} ms, middle {:.2} ms",
                    self.staged.stack().top().map_or("", |screen| screen.0),
                    took[0],
                    took[took.len() / 2]
                );
                return Ok(());
            }
            ["mode", set] => {
                // The combat mode in force, by its set of controls.
                self.staged.vm_mut().pad_set = (*set).to_string();
                self.settings.apply("pad_set", set);
                self.show();
                self.input(Vec::new(), 0.016)
            }
            ["shot", name] => {
                let path = self.shots.join(format!("{name}.png"));
                let render = self.staged.shot();
                let (width, height) = render.window();
                crate::gui_verbs::save(&path, &render.rgba(), width, height)?;
                return Ok(());
            }
            ["rows", list] => {
                for (at, row) in self.rows_shown(list).iter().enumerate() {
                    outln!("  {at}: {row}");
                }
                return Ok(());
            }
            ["controls"] => {
                if let Some(gui) = self.staged.stack().layout_shown() {
                    outln!("  frame {:?}", gui.extent);
                    for control in &gui.controls {
                        outln!("  {} {:?}", control.tag, control.extent);
                    }
                }
                return Ok(());
            }
            ["extent", tag] => {
                outln!("  {tag}: {:?}", self.staged.stack().extent_of(tag));
                return Ok(());
            }
            ["text", tag] => {
                outln!("  {tag}: {:?}", self.text(tag));
                return Ok(());
            }
            ["focus"] => {
                let stack = self.staged.stack();
                outln!(
                    "  {} focus {:?}",
                    stack.top().map_or("", |screen| screen.0),
                    stack.focused()
                );
                return Ok(());
            }
            ["type", ..] => {
                let mut input = self.input(Vec::new(), 0.016);
                input.text = step
                    .split_once(' ')
                    .map_or("", |(_, text)| text)
                    .to_string();
                input
            }
            ["pad", kind] => {
                let kind = kjk_game::pad::PadKind::named(kind).ok_or(format!("no pad {kind}"))?;
                let vm = self.staged.vm_mut();
                // The pad played with, as the game names both (`pad_names`).
                vm.pad_kind = kind.key().to_string();
                vm.pad_detected = kind.key().to_string();
                vm.pad_names = kind.names();
                vm.pad_playing = true;
                self.input(Vec::new(), 0.016)
            }
            ["keys"] => {
                // The keys played with, not a pad.
                self.staged.vm_mut().pad_playing = false;
                self.input(Vec::new(), 0.016)
            }
            ["pads"] => {
                for row in self.settings.pad_rows() {
                    outln!("  {} = {}", row.action, row.key);
                }
                return Ok(());
            }
            ["set", key, value] => {
                // `\n` in the value is a new line, as a preset's rename takes,
                // and `\t` a tab, as a preset's edit takes.
                let value = value.replace("\\n", "\n").replace("\\t", "\t");
                self.settings.apply(key, &value);
                self.show();
                self.input(Vec::new(), 0.016)
            }
            _ => return Err(format!("{step}: not a step")),
        };
        self.frame(&input);
        Ok(())
    }

    fn text(&self, tag: &str) -> String {
        self.staged
            .stack()
            .text_of(tag, self.staged.vm())
            .map_or_else(String::new, |text| fmt_odyssey::code_page(&text))
    }

    /// The rows of the list `tag`, each with what stands at its right.
    fn rows_shown(&self, tag: &str) -> Vec<String> {
        self.staged
            .stack()
            .state_of(tag, self.staged.vm())
            .and_then(|state| state.list)
            .map_or_else(Vec::new, |list| {
                list.rows
                    .iter()
                    .map(|row| {
                        format!(
                            "{}{} | {} {}",
                            if row.section { "# " } else { "" },
                            fmt_odyssey::code_page(&row.text),
                            fmt_odyssey::code_page(row.value.as_deref().unwrap_or(&[])),
                            row.badge.as_deref().unwrap_or(""),
                        )
                    })
                    .collect()
            })
    }

    fn rows(&self, tag: &str) -> Vec<String> {
        self.staged
            .stack()
            .state_of(tag, self.staged.vm())
            .and_then(|state| state.list)
            .map_or_else(Vec::new, |list| {
                list.rows
                    .iter()
                    .map(|row| fmt_odyssey::code_page(&row.text))
                    .collect()
            })
    }

    /// The rules of the sets of controls (`Menu::Modes`): the bindings in
    /// use are those of the set shown, only a switch of set changes the
    /// other set's, and nothing is put on a button the mode has.
    fn check_sets(&mut self, when: &str) {
        if self.menu != Menu::Modes {
            return;
        }
        let vm = self.staged.vm();
        let live = self.settings.pad_set().to_string();
        if let Some(set) = ui::screens::control_sets::shown(vm)
            && self.in_menu()
            && set.id != live
        {
            self.breaks
                .push(format!("{when}: {} shown with {live}'s bindings", set.id));
        }
        let kept: BTreeMap<String, String> = (self.settings.values().iter())
            .filter(|(name, _)| name.starts_with("padset:"))
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect();
        if live == self.kept.0 && kept != self.kept.1 {
            self.breaks
                .push(format!("{when}: another set's bindings changed"));
        }
        self.kept = (live, kept);
        // The drawing never names an action the set leaves out.
        let vm = self.staged.vm();
        let Some(set) = ui::screens::control_sets::shown(vm) else {
            return;
        };
        let acting = ui::screens::control_sets::acting(vm, vm.pad_keys.clone());
        if let Some(row) = acting.iter().find(|row| set.off.contains(&row.action)) {
            self.breaks.push(format!(
                "{when}: {} acts, left out of {}",
                row.action, set.id
            ));
        }
    }

    /// The rules that hold after every step.
    fn check(&mut self, when: &str) {
        self.check_sets(when);
        let screens = self.screens();
        let top = screens.last().copied().unwrap_or("closed");
        *self.tops.entry(top.to_string()).or_default() += 1;
        let focus = self.staged.stack().focused().unwrap_or("none").to_string();
        *self.focuses.entry(format!("{top}/{focus}")).or_default() += 1;
        // The stack: the gameplay page, one of the menu's tabs, and over
        // it only the boxes that tab opens, each over what opens it.
        let tabs: &[&str] = match self.menu {
            Menu::Controller | Menu::Modes => {
                &[pad_menu::LAYOUT, pad_menu::BINDINGS, pad_menu::SETTINGS]
            }
            Menu::Keys => &[KEYMAP],
        };
        let allowed = match screens.as_slice() {
            [] | [GAMEPLAY] => true,
            [GAMEPLAY, tab, over @ ..] if tabs.contains(tab) => match over {
                [] => true,
                [KEY_ENTRY] => [pad_menu::BINDINGS, KEYMAP].contains(tab),
                [AIM_ASSIST, ..] => *tab == pad_menu::SETTINGS,
                [pad_presets::CONFIRM] => {
                    [pad_menu::LAYOUT, pad_menu::BINDINGS, KEYMAP].contains(tab)
                }
                // A name for a preset, a button already taken, and which of
                // an action's buttons to change.
                [
                    pad_presets::RENAME
                    | ui::screens::bind_more::ASK
                    | ui::screens::bind_more::CHOOSE,
                ] => [pad_menu::LAYOUT, pad_menu::BINDINGS].contains(tab),
                [KEY_ENTRY, ui::screens::bind_more::ASK] => *tab == pad_menu::BINDINGS,
                [pad_unsaved::REPLACE_YOURS] => {
                    [pad_menu::LAYOUT, pad_menu::BINDINGS].contains(tab)
                }
                _ => false,
            },
            _ => false,
        };
        if !allowed {
            self.breaks.push(format!("{when}: stack {screens:?}"));
        }
        // The question about Custom bindings kept aside opens only while
        // there are some.
        if top == pad_unsaved::REPLACE_YOURS && self.staged.vm().pad_yours.is_none() {
            self.breaks
                .push(format!("{when}: asked to replace no Custom bindings"));
        }
        // A built-in preset is never changed.
        let vm = self.staged.vm();
        let own = |rows: &[ui::vm::KeyRow]| -> Vec<ui::vm::KeyRow> {
            (rows.iter().take_while(|row| !row.action.is_empty()))
                .cloned()
                .collect()
        };
        if (vm.pad_presets.iter().map(|(_, rows)| own(rows))).ne((self
            .settings
            .preset_rows()
            .iter())
        .map(|(_, rows)| own(rows)))
        {
            self.breaks
                .push(format!("{when}: a built-in preset changed"));
        }
        if !self.in_menu() {
            self.left += 1;
        }
        // The focus is on a control that shows, once a screen just opened
        // has had a frame.
        let lost = |run: &Run<'_>| {
            let (stack, vm) = (run.staged.stack(), run.staged.vm());
            stack.focused().is_none_or(|tag| stack.hidden(tag, vm))
        };
        if self.staged.stack().is_open() && lost(self) {
            let quiet = self.input(Vec::new(), 0.0);
            self.frame(&quiet);
        }
        if self.staged.stack().is_open() && !screens.contains(&AIM_ASSIST) {
            match self.staged.stack().focused().map(str::to_string) {
                None => self.breaks.push(format!("{when}: no focus on {top}")),
                Some(tag) if self.staged.stack().hidden(&tag, self.staged.vm()) => self
                    .breaks
                    .push(format!("{when}: the focus is on hidden {tag} of {top}")),
                Some(_) => {}
            }
        }
        let name = self.settings.pad_preset_name();
        let saved: Vec<bool> = (1..=PAD_CUSTOM_MAX)
            .map(|number| self.settings.pad_custom_saved(number))
            .collect();
        // A name the player gave a preset is kept only with a saved
        // preset, as a rename makes it.
        for number in 1..=PAD_CUSTOM_MAX {
            let key = format!("padpreset.{number}.name");
            if let Some(kept) = self.settings.value(&key) {
                let clean = ui::screens::key_mapping::preset_name(kept);
                if !saved[number - 1] || kept.is_empty() || clean != kept {
                    self.breaks.push(format!(
                        "{when}: {key} = {kept:?} with the slot saved {}",
                        saved[number - 1]
                    ));
                }
            }
        }
        if top == pad_menu::LAYOUT {
            let title = self.text("LBL_NAME");
            // The Custom bindings' page, in use or kept aside, and the
            // dropdown's heading while it is open: no preset's.
            let custom = ui::screens::key_mapping::preset_title(
                self.staged.vm(),
                ui::screens::key_mapping::PAD_YOURS,
            )
            .is_some_and(|own| own == title);
            let listing = title == ui::screens::section_filter::PRESET_HEADING;
            let page = title.trim_end_matches(" (empty)").to_string();
            let empty = title.ends_with("(empty)");
            let slot = slot_of(self.staged.vm(), &page).filter(|_| !empty);
            // An empty slot's page has the name a preset saved next gets
            // (`next_name`), which no saved one has.
            if empty
                && (1..=PAD_CUSTOM_MAX).any(|number| {
                    saved[number - 1]
                        && ui::screens::key_mapping::custom_title(self.staged.vm(), number) == page
                })
            {
                self.breaks
                    .push(format!("{when}: {title:?}, the name of a saved preset"));
            }
            // A name the player gave a preset that another page has too says
            // nothing about which page this is.
            let ambiguous = custom
                || listing
                || title.ends_with("...")
                || slot.is_none()
                    && (1..=PAD_CUSTOM_MAX).any(|number| {
                        ui::screens::key_mapping::custom_title(self.staged.vm(), number) == page
                            || ui::screens::key_mapping::slot_name(number) == page
                    });
            if custom
                && self.settings.pad_preset_name().is_empty()
                && (self.text("LBL_USE") != "Active"
                    || self.staged.stack().hidden("LBL_USE", self.staged.vm()))
                && self.text("LBL_USE").is_empty()
            {
                self.breaks
                    .push(format!("{when}: Custom bindings in use, not said so"));
            }
            if title.is_empty() {
                self.breaks.push(format!("{when}: a page with no name"));
            }
            if let Some(number) = slot
                && saved.get(number - 1) == Some(&empty)
            {
                self.breaks.push(format!(
                    "{when}: {title:?} but the slot's saved is {:?}",
                    saved.get(number - 1)
                ));
            }
            let delete = !self.staged.stack().hidden("BTN_DELETE", self.staged.vm());
            if !ambiguous && delete != (slot.is_some() && !empty) {
                self.breaks
                    .push(format!("{when}: {title:?} with Delete shown {delete}"));
            }
            // Only a saved preset's page has Rename.
            let rename = !self.staged.stack().hidden("BTN_RENAME", self.staged.vm());
            if !ambiguous && rename != (slot.is_some() && !empty) {
                self.breaks
                    .push(format!("{when}: {title:?} with Rename shown {rename}"));
            }
            let used = self.text("LBL_USE");
            let marked =
                !self.staged.stack().hidden("LBL_USE", self.staged.vm()) && used == "Active";
            let matched: Vec<String> = (self.settings.pad_preset_names().iter())
                .filter_map(|name| ui::screens::key_mapping::preset_title(self.staged.vm(), name))
                .collect();
            // A note about an edit stands in the marker's place for a moment.
            let noted = !used.is_empty() && used != "Active";
            if !noted && !ambiguous && marked != (matched.contains(&page) && !empty) {
                self.breaks.push(format!(
                    "{when}: {title:?} marked in use {marked}, the bindings match {matched:?}"
                ));
            }
            // An open panel has the focus on its list, or on its section
            // filter: its dropdown, or its box and arrows, which the keys
            // reach (they have no Y to open it), and stands inside the
            // window.
            let panel = !self
                .staged
                .stack()
                .hidden(pad_presets::BOX, self.staged.vm());
            let focus = self.staged.stack().focused().unwrap_or("").to_string();
            if focus == pad_presets::NAME_BOX && self.staged.vm().pad_playing {
                self.breaks
                    .push(format!("{when}: a pad's focus is on the preset's name"));
            }
            if panel
                && ![
                    pad_presets::SLOTS,
                    pad_presets::PICKS,
                    ui::screens::section_filter::DROP,
                    ui::screens::section_filter::BOX,
                    ui::screens::section_filter::PREV_ARROW,
                    ui::screens::section_filter::NEXT_ARROW,
                ]
                .contains(&focus.as_str())
            {
                self.breaks
                    .push(format!("{when}: a panel is open with the focus on {focus}"));
            }
            if !panel && [pad_presets::SLOTS, pad_presets::PICKS].contains(&focus.as_str()) {
                self.breaks.push(format!(
                    "{when}: no panel is open with the focus on {focus}"
                ));
            }
            if empty && focus.starts_with(pad_presets::CALLOUT) {
                self.breaks
                    .push(format!("{when}: an empty slot with the focus on {focus}"));
            }
        }
        if top == pad_menu::BINDINGS {
            // The line over the list names the preset matched.
            let rows = self.rows("LST_MATCHES");
            let wanted = ui::screens::key_mapping::matches_row(self.staged.vm());
            if rows.first() != Some(&wanted) {
                self.breaks.push(format!(
                    "{when}: the line over the list says {:?}, the bindings match {name:?}",
                    rows.first()
                ));
            }
        }
        if top == pad_menu::BINDINGS || top == KEYMAP {
            let rows = self.rows("LST_EventList");
            let device = if top == KEYMAP {
                self.staged.vm().keys.as_slice()
            } else {
                // The page the list shows: a preset's browsed, else those in
                // use.
                ui::screens::key_mapping::pad_rows(self.staged.vm())
            };
            let listing = top == pad_menu::BINDINGS || !rows.is_empty();
            // The headings are left out: Party is a heading and an action.
            let shown: Vec<String> = (self.rows_shown("LST_EventList").iter())
                .filter(|row| !row.starts_with("# "))
                .filter_map(|row| row.split_once(" | ").map(|(label, _)| label.to_string()))
                .collect();
            let vm = self.staged.vm();
            let device: Vec<&ui::vm::KeyRow> = (device.iter())
                .filter(|row| top == KEYMAP || ui::screens::control_sets::shows(vm, row))
                // The "Guns" view names some actions as a gun's, and has no
                // mod's.
                .filter(|_| !vm.gun_view || top == KEYMAP)
                .collect();
            for row in device.iter().filter(|row| !row.action.is_empty()) {
                let times = shown.iter().filter(|shown| **shown == row.label).count();
                let same = device
                    .iter()
                    .filter(|other| other.label == row.label)
                    .count();
                if listing && times != same {
                    self.breaks
                        .push(format!("{when}: {} is listed {times} times", row.label));
                    break;
                }
            }
        }
        // The controller menu remembers the tab that shows, to open on it
        // next time.
        if [pad_menu::LAYOUT, pad_menu::BINDINGS, pad_menu::SETTINGS].contains(&top) {
            let kept = self
                .settings
                .value(pad_menu::TAB_SETTING)
                .unwrap_or(pad_menu::LAYOUT);
            if kept != top {
                self.breaks
                    .push(format!("{when}: on {top} with {kept:?} remembered"));
            }
        }
        if self.settings.pad_customs() > PAD_CUSTOM_MAX {
            self.breaks.push(format!("{when}: more presets than slots"));
        }
    }

    /// Each saved preset shared and added as a mod binds what it does here.
    fn check_shared(&mut self, when: &str) {
        if self.sets.is_empty() {
            return;
        }
        for number in 1..=PAD_CUSTOM_MAX {
            if !self.settings.pad_custom_saved(number) {
                continue;
            }
            let shared = kjk_game::control_share::round_trip(
                &self.settings,
                number,
                &self.inputs,
                &titles(),
            );
            if let Err(why) = shared {
                self.breaks
                    .push(format!("{when}: preset {number} shared: {why}"));
            }
        }
    }

    /// The settings read back from their file are the settings in use.
    fn check_file(&mut self, when: &str) {
        let mut loaded = Settings::load_from(Some(self.path.clone()));
        loaded.note_pad_sets(&self.sets);
        let same = loaded.pad_rows() == self.settings.pad_rows()
            && loaded.pad_set() == self.settings.pad_set()
            && loaded.pad_custom_rows() == self.settings.pad_custom_rows()
            && loaded.pad_preset_name() == self.settings.pad_preset_name()
            && loaded.pad_base_name() == self.settings.pad_base_name()
            && loaded.value(pad_menu::TAB_SETTING) == self.settings.value(pad_menu::TAB_SETTING)
            && loaded.rows() == self.settings.rows();
        if !same {
            self.breaks.push(format!(
                "{when}: the settings' file reads back otherwise: preset {:?} against {:?}, rows the same {}, customs the same {}",
                loaded.pad_preset_name(),
                self.settings.pad_preset_name(),
                loaded.pad_rows() == self.settings.pad_rows(),
                loaded.pad_custom_rows() == self.settings.pad_custom_rows()
            ));
        }
    }
}

/// The built-in combat modes by their titles.
fn titles() -> Vec<ui::vm::CombatModeView> {
    (crate::builtin_combat_modes().entries().iter())
        .map(|entry| ui::vm::CombatModeView {
            mod_id: entry.description().id.clone(),
            title: entry.description().title.clone(),
        })
        .collect()
}

/// What `kjk mod check` says of the presets a mod has for the game's own modes
/// (`control_share::mistakes`).
pub fn preset_mistakes(manifest: &record::ModManifest) -> Vec<String> {
    let given = (manifest.controls.iter()).flat_map(|controls| &controls.presets);
    if given.filter(|preset| !preset.mode.is_empty()).count() == 0 {
        return Vec::new();
    }
    let mut inputs = session::mod_hooks::ModInputs::default();
    inputs.merge_combat_modes(
        &crate::builtin_combat_modes(),
        // KOTOR 2's Classic has every control KOTOR's has.
        manifest.any_game || manifest.game == Game::Kotor2,
    );
    let sets = kjk_game::combat_modes::builtin_pad_sets(&inputs, &titles());
    kjk_game::control_share::mistakes(manifest, &sets)
}

/// Adds to `inputs` a mod's combat mode with controls of its own: actions on
/// several buttons, on others with a gun, on a hold and on the chord modifier,
/// names, sections and a preset, built on the game's controls.
fn add_modded(inputs: &mut session::mod_hooks::ModInputs) {
    use session::mod_hooks::{ResolvedControlSet, ResolvedModInput, ResolvedModInputKind};
    let index = 900;
    let pairs = |given: &[(&str, &str)]| -> Vec<(String, String)> {
        (given.iter())
            .map(|(name, on)| (name.to_string(), on.to_string()))
            .collect()
    };
    inputs.entries.extend(
        [
            (
                "fire",
                "Fire the forward laser cannons",
                Some("RT, A"),
                Some("LB+RB"),
            ),
            ("boost", "Boost", Some("LT"), None),
            (
                "shield",
                "Raise the deflector shields",
                Some("X:Hold, LB+A"),
                Some("RS"),
            ),
            ("scan", "Scan", None, None),
        ]
        .into_iter()
        .zip(40..)
        .map(|((id, name, on, guns), bit)| ResolvedModInput {
            mod_id: MODDED.into(),
            mod_name: "Test Starship".into(),
            mod_index: index,
            input_id: id.into(),
            setting_key: format!("modkey.{MODDED}.{id}"),
            name: name.into(),
            default_key: None,
            default_gamepad: on.map(String::from),
            default_gamepad_guns: guns.map(String::from),
            kind: ResolvedModInputKind::Held { bit },
        }),
    );
    inputs.sim_modes.push(sim::hooks::SimModeSpec {
        mod_index: index,
        switchable: true,
        caps: sim::hooks::ModeCaps::NONE,
        ground_nav: false,
    });
    // Another mod's presets for the game's own modes.
    let theirs =
        |mode: &str, name: &str, gamepad: &[(&str, &str)]| session::mod_hooks::ModePreset {
            mod_id: "test.presets".into(),
            mod_name: "Test Presets".into(),
            preset: record::ControlPreset {
                mode: mode.into(),
                name: name.into(),
                about: vec!["Controls from another player.".into()],
                gamepad: pairs(gamepad),
                gamepad_guns: Vec::new(),
            },
            shorter: Vec::new(),
        };
    inputs.mode_presets = vec![
        theirs(
            record::CONTROL_MODE_JA,
            "Zed's very own left-handed setup",
            &[("jump", "LS"), ("stealth", "A")],
        ),
        theirs(
            record::CONTROL_MODE_CLASSIC,
            "Zed's Classic",
            &[("queue_clear", "LB+Y"), ("stealth", "none")],
        ),
    ];
    inputs.control_sets.push(ResolvedControlSet {
        mod_id: MODDED.into(),
        name: "Starship".into(),
        leaves_out: record::LeavesOut::These(vec!["jump".into(), "wheel".into()]),
        guns: Some(true),
        gamepad: pairs(&[("map", "LB+Y"), ("view", "none")]),
        gamepad_guns: pairs(&[("aim", "LB+LT")]),
        names: pairs(&[
            ("map", "Star chart"),
            ("any_weapon", "Pilot"),
            ("guns", "Turret"),
        ]),
        presets: vec![record::ControlPreset {
            mode: String::new(),
            name: "Left-handed".into(),
            about: vec!["Fire on the left.".into()],
            gamepad: pairs(&[("fire", "LT, B"), ("boost", "RT")]),
            gamepad_guns: pairs(&[("fire", "none"), ("boost", "RS")]),
        }],
        sections: vec![record::ControlSection {
            name: "Flight".into(),
            controls: vec!["boost".into(), "map".into(), "fire".into()],
        }],
        shorter: vec![
            ("Starship".into(), vec!["Ship".into()]),
            ("Star chart".into(), vec!["Chart".into()]),
            (
                "Raise the deflector shields".into(),
                vec!["Raise shields".into(), "Shields".into()],
            ),
            (
                "Fire the forward laser cannons".into(),
                vec!["Fire cannons".into(), "Fire".into()],
            ),
            ("Turret".into(), vec!["Gun".into()]),
        ],
        ..Default::default()
    });
}

/// The mod of `add_modded`.
const MODDED: &str = "test.starship";

/// `game` by its key, with its Gameplay options open in a window of `pixels`.
fn staged(
    discovery: &Discovery,
    game: &str,
    pixels: (u32, u32),
) -> Result<(Game, Staged), std::process::ExitCode> {
    let Some(game) = Game::from_key(game) else {
        eprintln!("{game}: use k1 or tsl");
        return Err(std::process::ExitCode::from(2));
    };
    let scene = Scene {
        game,
        screen: GAMEPLAY.into(),
        steps: Vec::new(),
        error: None,
        capture: None,
    };
    let size = ui::catalogue::Size {
        name: "pads",
        pixels,
        factor: 1.0,
    };
    let staged = Staged::open(discovery, scene, size).map_err(|error| {
        eprintln!("{error}");
        std::process::ExitCode::FAILURE
    })?;
    Ok((game, staged))
}

/// The gameplay options page opened alone, where the menus are opened from.
fn open_gameplay(staged: &mut Staged) {
    let (stack, vm) = staged.stack_mut();
    stack.clear();
    stack.open(GAMEPLAY, vm);
}

/// `kjk gui monkey --menu sizes`: how large the Layout tab writes its words, of
/// their font's own size, on every controller, in each mode's built-in presets
/// and Old Controls, and in a mod's mode with shorter names (`add_modded`), at
/// each of `SIZES_MEASURED`, with the game's own font. A
/// line a preset and a window, a number a controller, with `*` where the
/// controller does not stand in the middle and how many lines there are.
/// It fails where any is under their own size at 1280x720.
pub fn layout_sizes(discovery: &Discovery, game: &str) -> std::process::ExitCode {
    use ui::components::pad_diagram;
    const SIZES_MEASURED: [(u32, u32); 4] = [(1280, 720), (1280, 800), (1920, 1080), (800, 600)];
    let (game, mut staged) = match staged(discovery, game, (1280, 720)) {
        Ok(opened) => opened,
        Err(code) => return code,
    };
    let mut inputs = session::mod_hooks::ModInputs::default();
    inputs.merge_combat_modes(&crate::builtin_combat_modes(), game == Game::Kotor2);
    add_modded(&mut inputs);
    let sets = kjk_game::combat_modes::builtin_pad_sets(&inputs, &titles());
    let path = std::env::temp_dir().join(format!("kjk-pad-sizes-{}.json", std::process::id()));
    let kinds = ui::icons::Kind::ALL;
    let mut small = 0;
    outln!(
        "{:44} {}",
        "",
        kinds.map(|kind| format!("{:>12}", kind.key())).join("")
    );
    for (width, height) in SIZES_MEASURED {
        for set in &sets {
            let own = (1..=set.presets.len()).map(ui::screens::key_mapping::set_preset_name);
            let presets: Vec<String> = ["default", "lt_block", "old"]
                .map(String::from)
                .into_iter()
                .filter(|preset| preset != "lt_block" || set.defaults.is_empty())
                .chain(own)
                .collect();
            for preset in presets {
                // Old Controls are those of a player of main's layout.
                let _ = std::fs::write(&path, r#"{"keys.layout":"15"}"#);
                let mut settings = Settings::load_from(Some(path.clone()));
                settings.note_pad_sets(&sets);
                settings.apply("pad_set", &set.id);
                if preset == "old" {
                    settings.apply(pad_menu::USE_OLD, "");
                } else {
                    settings.apply("pad.preset", &preset);
                }
                let mut run = Run {
                    staged: &mut staged,
                    shots: PathBuf::new(),
                    settings,
                    path: path.clone(),
                    menu: Menu::Modes,
                    window: (1280.0, 720.0),
                    pointer: [0.0; 2],
                    log: Vec::new(),
                    breaks: Vec::new(),
                    refusals: BTreeMap::new(),
                    unhandled: BTreeMap::new(),
                    tops: BTreeMap::new(),
                    focuses: BTreeMap::new(),
                    left: 0,
                    set: BTreeMap::new(),
                    inputs: inputs.clone(),
                    sets: sets.clone(),
                    kept: Default::default(),
                };
                run.resize(width, height);
                run.staged.vm_mut().pad_set.clone_from(&set.id);
                run.show();
                let mut cells = String::new();
                let mut title = preset.clone();
                for kind in kinds {
                    let vm = run.staged.vm_mut();
                    vm.pad_playing = true;
                    vm.pad_kind = kind.key().to_string();
                    vm.pad_names = (kjk_game::pad::PadKind::ALL.into_iter())
                        .find(|pad| pad.key() == kind.key())
                        .map_or_else(Vec::new, |pad| pad.names());
                    let (stack, vm) = run.staged.stack_mut();
                    stack.clear();
                    stack.open(pad_presets::NAME, vm);
                    let _ = pad_diagram::take_plans();
                    let quiet = run.input(Vec::new(), 0.016);
                    for _ in 0..3 {
                        run.frame(&quiet);
                    }
                    title = run.text("LBL_NAME");
                    let cell = pad_diagram::take_plans().pop().map_or_else(
                        || "none".to_string(),
                        |plan| {
                            let area = (run.staged.stack().extent_of("PAD_DIAGRAM"))
                                .map_or(0.0, |area| area.left as f32 + area.width as f32 / 2.0);
                            let aside = (plan.pad[0] + plan.pad[2] / 2.0 - area).abs() > 2.0;
                            if height == 720 && plan.size < 0.999 {
                                small += 1;
                            }
                            let lines: usize =
                                plan.labels.iter().map(|label| label.lines.len()).sum();
                            format!(
                                "{:.0}%{}/{lines}",
                                plan.size * 100.0,
                                if aside { "*" } else { "" }
                            )
                        },
                    );
                    cells.push_str(&format!("{cell:>12}"));
                }
                outln!(
                    "{:44} {cells}",
                    format!("{width}x{height} {}: {title}", set.name)
                );
            }
        }
    }
    let _ = std::fs::remove_file(&path);
    outln!("{small} drawings under 100% at 1280x720");
    if small == 0 {
        std::process::ExitCode::SUCCESS
    } else {
        std::process::ExitCode::FAILURE
    }
}

/// `seeds` runs from `first`, of `steps` steps each, on `game`.
pub fn monkey(
    discovery: &Discovery,
    game: &str,
    menu: Menu,
    first: u64,
    seeds: u64,
    steps: usize,
) -> std::process::ExitCode {
    let (game, mut staged) = match staged(discovery, game, (1920, 1080)) {
        Ok(opened) => opened,
        Err(code) => return code,
    };
    let base = staged.vm().clone();
    let folder = std::env::temp_dir().join(format!("kjk-pad-monkey-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    if let Err(error) = std::fs::create_dir_all(&folder) {
        eprintln!("{error}");
        return std::process::ExitCode::FAILURE;
    }
    let shots = std::env::var_os("KJK_MONKEY_SHOTS").map_or_else(|| folder.clone(), PathBuf::from);
    let replayed = std::env::var("KJK_MONKEY_STEPS").ok();
    let trace = std::env::var_os("KJK_MONKEY_TRACE").is_some();
    let mut total = (0, 0);
    let mut refusals: BTreeMap<String, usize> = BTreeMap::new();
    let mut unhandled: BTreeMap<String, usize> = BTreeMap::new();
    let mut set: BTreeMap<String, usize> = BTreeMap::new();
    for seed in first..first + seeds {
        let mut rng = Rng(seed ^ 0x7061_6400);
        let path = folder.join(format!("settings-{seed}.json"));
        // A run may start from a settings file given, which is copied.
        if let Some(given) = std::env::var_os("KJK_MONKEY_SETTINGS") {
            let _ = std::fs::copy(given, &path);
        }
        let mut run = Run {
            staged: &mut staged,
            shots: shots.clone(),
            settings: Settings::load_from(Some(path.clone())),
            path,
            menu,
            window: (1920.0, 1080.0),
            pointer: [960.0, 540.0],
            log: Vec::new(),
            breaks: Vec::new(),
            refusals: BTreeMap::new(),
            unhandled: BTreeMap::new(),
            tops: BTreeMap::new(),
            focuses: BTreeMap::new(),
            left: 0,
            set: BTreeMap::new(),
            inputs: session::mod_hooks::ModInputs::default(),
            sets: Vec::new(),
            kept: Default::default(),
        };
        *run.staged.vm_mut() = base.clone();
        run.staged.vm_mut().pad_playing = seed % 3 != 0;
        run.staged.stack_mut().0.clear();
        run.resize(1920, 1080);
        if menu == Menu::Modes {
            run.inputs
                .merge_combat_modes(&crate::builtin_combat_modes(), game == Game::Kotor2);
            add_modded(&mut run.inputs);
            run.sets = kjk_game::combat_modes::builtin_pad_sets(&run.inputs, &titles());
            // A third of the runs each in Classic, Jedi Academy's and a mod's.
            let classic = (run.sets.iter())
                .find(|set| !set.defaults.is_empty() && set.id != MODDED)
                .map_or_else(String::new, |set| set.id.clone());
            assert!(
                !classic.is_empty(),
                "no built-in mode gives KOTOR's controls"
            );
            run.staged.vm_mut().pad_set = match seed / 3 % 3 {
                0 => classic,
                1 => "ja".into(),
                _ => MODDED.into(),
            };
            let set = run.staged.vm().pad_set.clone();
            run.settings.note_pad_sets(&run.sets);
            run.settings.apply("pad_set", &set);
            run.kept.0 = set;
            run.kept.1 = (run.settings.values().iter())
                .filter(|(name, _)| name.starts_with("padset:"))
                .map(|(name, value)| (name.clone(), value.clone()))
                .collect();
        }
        run.show();
        let mut first_break = None;
        let script: Option<Vec<String>> = replayed.as_ref().map(|steps| {
            steps
                .split(';')
                .map(|step| step.trim().to_string())
                .filter(|step| !step.is_empty())
                .collect()
        });
        let count = script.as_ref().map_or(steps, Vec::len);
        for at in 0..count {
            let result = std::panic::catch_unwind(AssertUnwindSafe(|| {
                let described = match &script {
                    Some(script) => match run.replay(&script[at]) {
                        Ok(()) => script[at].clone(),
                        Err(why) => why,
                    },
                    None => run.step(&mut rng),
                };
                let when = format!("seed {seed} step {at} ({described})");
                if trace || script.is_some() {
                    outln!(
                        "{at}: {described} -> {:?} focus {:?} matches {:?} unsaved {} page {:?} {:?}",
                        run.screens(),
                        run.staged.stack().focused(),
                        run.staged.vm().pad_preset,
                        run.staged.vm().pad_unsaved,
                        run.text("LBL_NAME"),
                        run.text("LBL_USE"),
                    );
                }
                run.log.push(described);
                if run.log.len() > 60 {
                    run.log.remove(0);
                }
                // A rule broken on the frame a screen or a panel opens is
                // checked again after one more frame, which gives the new
                // screen its focus.
                let before = run.breaks.len();
                run.check(&when);
                if run.breaks.len() > before {
                    run.breaks.truncate(before);
                    let quiet = run.input(Vec::new(), 0.0);
                    run.frame(&quiet);
                    run.check(&when);
                }
                if script.is_some() || rng.chance(0.05) {
                    run.check_file(&when);
                    run.check_shared(&when);
                }
            }));
            if let Err(panic) = result {
                let why = panic
                    .downcast_ref::<String>()
                    .cloned()
                    .or_else(|| panic.downcast_ref::<&str>().map(|why| why.to_string()))
                    .unwrap_or(String::new());
                run.breaks
                    .push(format!("seed {seed} step {at}: panic {why}"));
            }
            if !run.breaks.is_empty() && first_break.is_none() {
                first_break = Some((at, run.log.clone()));
            }
            if run.breaks.len() > 500 {
                break;
            }
        }
        outln!(
            "seed {seed}: {count} steps, {} breaks; left the menu {} times; on top {:?}",
            run.breaks.len(),
            run.left,
            run.tops
        );
        let mut by_message: BTreeMap<String, (usize, &String)> = BTreeMap::new();
        for why in &run.breaks {
            let kind = why.split_once("): ").map_or(why.as_str(), |(_, kind)| kind);
            let kind: String = kind.chars().take(48).collect();
            by_message.entry(kind).or_insert((0, why)).0 += 1;
        }
        for (count, why) in by_message.values() {
            outln!("  BREAK x{count}, first: {why}");
        }
        if let Some((at, log)) = first_break {
            outln!(
                "  the steps up to the first break (step {at}): {}",
                log.join("; ")
            );
        }
        if trace {
            outln!("  the focus was on {:?}", run.focuses);
        }
        total.0 += count;
        total.1 += run.breaks.len();
        for (why, count) in run.refusals {
            *refusals.entry(why).or_default() += count;
        }
        for (name, count) in run.unhandled {
            *unhandled.entry(name).or_default() += count;
        }
        for (name, count) in run.set {
            *set.entry(name).or_default() += count;
        }
    }
    let _ = std::fs::remove_dir_all(&folder);
    outln!("{} steps, {} breaks", total.0, total.1);
    for (why, count) in &refusals {
        outln!("refused: {why} x{count}");
    }
    for (name, count) in &unhandled {
        outln!("intent left to the game: {name} x{count}");
    }
    let set: Vec<String> = set
        .iter()
        .map(|(name, count)| {
            let kind = match name.split_once('.') {
                Some((kind @ ("pad" | "key"), rest)) if !rest.starts_with("preset") => kind,
                _ => name.as_str(),
            };
            (kind.to_string(), *count)
        })
        .fold(
            BTreeMap::new(),
            |mut all: BTreeMap<String, usize>, (kind, count)| {
                *all.entry(kind).or_default() += count;
                all
            },
        )
        .into_iter()
        .map(|(kind, count)| format!("{kind} x{count}"))
        .collect();
    outln!("settings set: {}", set.join(", "));
    if total.1 == 0 {
        std::process::ExitCode::SUCCESS
    } else {
        std::process::ExitCode::FAILURE
    }
}

/// The custom preset's slot whose page is named `page` (its name without
/// "(empty)"), when that name is no other page's: the
/// player may give two presets one name, or a built-in preset's, or a
/// slot's own.
fn slot_of(vm: &ui::vm::ViewModel, page: &str) -> Option<usize> {
    use ui::screens::key_mapping::{PAD_PRESETS, builtin_title, custom_title, slot_name};
    let named = |number: usize| custom_title(vm, number) == page || slot_name(number) == page;
    let slots: Vec<usize> = (1..=PAD_CUSTOM_MAX)
        .filter(|number| named(*number))
        .collect();
    let own = (vm.pad_sets.iter()).flat_map(|set| &set.presets);
    let built_in = (PAD_PRESETS.iter().map(|(_, shown)| *shown))
        .chain(own.map(|preset| preset.title.as_str()))
        .any(|shown| builtin_title(vm, shown) == page)
        || ui::screens::key_mapping::preset_title(vm, PAD_PRESETS[0].0).as_deref() == Some(page);
    match slots.as_slice() {
        [number] if !built_in => Some(*number),
        _ => None,
    }
}
