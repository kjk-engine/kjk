//! `kjk gui monkey`: random input to the graphics menu's screens on a
//! game's own data, from fixed seeds, with the rules of the menu's flow
//! checked after every step. The game around the menu is played by hand:
//! Escape opens the options page, a setting is applied to the settings, a
//! window size applied resizes the window, and the box that asks to keep a
//! change is opened at random and answered as the game answers it.

use std::collections::{BTreeMap, BTreeSet};
use std::panic::AssertUnwindSafe;
use std::time::{Duration, Instant};

use kjk_game::settings::Settings;
use kjk_game::story_stage::{Scene, Staged};
use ui::input::{Key, UiInput};
use ui::intent::Intent;
use ui::screen::Stack;
use ui::screens::graphics::KEEP_SETTINGS;
use ui::vm::ViewModel;
use vfs::{Discovery, Game};

const GRAPHICS: &str = "options_graphics";
const IN_GAME: &str = "options_in_game";
const MAIN_OPTIONS: &str = "options";
const PAGE: &str = "kjk:graphics_page";
const DATAPAD: &str = "kjk:graphics_datapad";
const SIZES: [(u32, u32); 5] = [
    (1280, 800),
    (1920, 1080),
    (3840, 2160),
    (3440, 1440),
    (1440, 1080),
];
const TEXT_SCALES: [&str; 3] = ["100", "125", "150"];
const SLOW_STEP: Duration = Duration::from_secs(2);
const KEEP_FOR: f32 = 15.0;
const BUTTONS: [&str; 12] = [
    "BTN_TAB0",
    "BTN_TAB1",
    "BTN_TAB2",
    "BTN_VIEW",
    "BTN_BACK",
    "BTN_QUIT",
    "BTN_DEFAULT",
    "BTN_APPLY",
    "BTN_ROW0",
    "BTN_ROW3",
    "BTN_ROW7",
    "BTN_ROW11",
];
const KEYS: [Key; 14] = [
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
    Key::ScrollDown,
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

    fn share(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }

    fn chance(&mut self, share: f32) -> bool {
        self.share() < share
    }
}

/// One seed's run: the menu over play or over the main menu, its window,
/// the settings it changes and the box's countdown.
struct Run<'a> {
    staged: &'a mut Staged,
    vm: ViewModel,
    stack: Stack,
    settings: Settings,
    window: (f32, f32),
    playing: bool,
    pointer: [f32; 2],
    /// The settings as they were before the change the box asks about.
    asked_about: Option<BTreeMap<String, String>>,
    log: Vec<String>,
    breaks: Vec<String>,
    seen: BTreeMap<String, BTreeSet<String>>,
    refusals: BTreeSet<String>,
    unhandled: BTreeMap<String, usize>,
    /// Steps taken with each screen on top, the datapad and the page apart.
    tops: BTreeMap<String, usize>,
    /// Screens outside the menu's flow that a click or a key opened, which
    /// Back closed.
    detours: BTreeMap<String, usize>,
}

impl Run<'_> {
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

    fn graphics_keys() -> impl Iterator<Item = &'static str> {
        ui::screens::graphics::keys()
    }

    fn graphics_values(&self) -> BTreeMap<String, String> {
        Self::graphics_keys()
            .map(|key| {
                let value = self.vm.settings.get(key).cloned().unwrap_or_default();
                (key.to_string(), value)
            })
            .collect()
    }

    fn apply(&mut self, key: &str, value: &str) {
        self.settings.apply(key, value);
        self.vm.settings = self.settings.values_shown();
        if key == "display.size"
            && let Some((width, height)) = value.split_once('x')
            && let (Ok(width), Ok(height)) = (width.parse::<f32>(), height.parse::<f32>())
        {
            self.window = (width, height);
        }
    }

    /// One frame of `input`, its intents carried out as the game carries
    /// them out.
    fn frame(&mut self, input: &UiInput) {
        let assets = self.staged.assets_mut();
        let frame = self.stack.step(assets, &self.vm, input);
        for why in frame.refusals {
            self.refusals.insert(why);
        }
        let mut changed = false;
        for intent in frame.intents {
            match intent {
                Intent::Setting(key, value) => {
                    changed |= Self::graphics_keys().any(|known| known == key)
                        || key == "reset" && value.starts_with("options_graphics_");
                    self.apply(&key, &value);
                }
                Intent::KeepGraphics(keep) => self.answer(keep),
                Intent::Sound(_) | Intent::Remember(_) => {}
                other => {
                    let name = format!("{other:?}");
                    let name = name.split(['(', ' ', '{']).next().unwrap_or("").to_string();
                    *self.unhandled.entry(name).or_default() += 1;
                }
            }
        }
        if let Some(left) = self.vm.keep_graphics.as_mut() {
            *left -= input.dt;
            if *left <= 0.0 {
                self.answer(false);
            } else if !self.stack.has(KEEP_SETTINGS) {
                self.answer(false);
            }
        }
        if changed && self.vm.keep_graphics.is_none() {
            self.asked_about = None;
        }
    }

    /// The player's answer to the box, as the game's guard takes it.
    fn answer(&mut self, keep: bool) {
        if self.vm.keep_graphics.is_none() {
            return;
        }
        if !keep && let Some(before) = self.asked_about.take() {
            let now = self.vm.settings.clone();
            let (preset, rest): (Vec<_>, Vec<_>) = before
                .clone()
                .into_iter()
                .filter(|(key, value)| now.get(key).is_some_and(|now| now != value))
                .partition(|(key, _)| key == "display.preset");
            for (key, value) in rest.into_iter().chain(preset) {
                self.apply(&key, &value);
            }
            let back = self.graphics_values();
            let wrong: Vec<String> = before
                .iter()
                .filter(|(key, value)| back.get(*key) != Some(*value))
                .map(|(key, value)| format!("{key} {value:?} -> {:?}", back.get(key)))
                .collect();
            if !wrong.is_empty() {
                self.breaks.push(format!(
                    "undo did not put back: {} (before {:?}, after the change {:?})",
                    wrong.join(", "),
                    before.get("display.preset"),
                    now.get("display.preset")
                ));
            }
            self.vm.graphics_reverted = true;
        }
        self.asked_about = None;
        self.vm.keep_graphics = None;
        self.stack.sync(KEEP_SETTINGS, false, &self.vm);
    }

    fn ask(&mut self) {
        if self.vm.keep_graphics.is_some() || !self.stack.has(GRAPHICS) {
            return;
        }
        self.asked_about = Some(self.graphics_values());
        self.vm.keep_graphics = Some(KEEP_FOR);
        self.stack.sync(KEEP_SETTINGS, true, &self.vm);
    }

    fn screens(&self) -> Vec<&'static str> {
        self.stack.screens().map(|screen| screen.0).collect()
    }

    /// One random step, and the time it moves the clock by.
    fn step(&mut self, rng: &mut Rng) -> String {
        let dt = rng.below(301) as f32 / 1000.0;
        let pick = rng.below(100);
        let mut keys = Vec::new();
        let mut input;
        let said;
        if pick < 30 {
            let key = KEYS[rng.below(KEYS.len())];
            said = format!("key {key:?}");
            if !self.stack.is_open() && key == Key::Back {
                let options = if self.playing { IN_GAME } else { MAIN_OPTIONS };
                self.stack.open(options, &self.vm);
            } else {
                keys.push(key);
            }
            input = self.input(keys, dt);
        } else if pick < 50 {
            let tag = match self.stack.top().map(|screen| screen.0) {
                Some(GRAPHICS) => BUTTONS[rng.below(BUTTONS.len())],
                Some(KEEP_SETTINGS) => ["BTN_OK", "BTN_CANCEL"][rng.below(2)],
                Some(IN_GAME | MAIN_OPTIONS) => [
                    "BTN_GRAPHICS",
                    "BTN_GRAPHICS",
                    "BTN_GRAPHICS",
                    "BTN_EXIT",
                    "BTN_BACK",
                ][rng.below(5)],
                _ => "BTN_BACK",
            };
            if self.stack.is_open() {
                said = format!("press {tag}");
                self.stack.press(tag);
            } else {
                said = "escape".into();
                let options = if self.playing { IN_GAME } else { MAIN_OPTIONS };
                self.stack.open(options, &self.vm);
            }
            input = self.input(Vec::new(), dt);
        } else if pick < 66 {
            self.pointer = [rng.share() * self.window.0, rng.share() * self.window.1];
            let click = rng.chance(0.6);
            said = format!(
                "pointer {:.0} {:.0}{}",
                self.pointer[0],
                self.pointer[1],
                if click { " click" } else { "" }
            );
            input = self.input(Vec::new(), dt);
            input.moved = true;
            input.click = click;
            input.held = click || rng.chance(0.2);
        } else if pick < 72 {
            let notches = if rng.chance(0.5) { 1.0 } else { -1.0 } * (1 + rng.below(3)) as f32;
            said = format!("wheel {notches}");
            input = self.input(Vec::new(), dt);
            input.wheel = notches;
        } else if pick < 80 {
            let keys: Vec<&str> = Self::graphics_keys().collect();
            let key = keys[rng.below(keys.len())];
            let values: Vec<&String> = self
                .seen
                .get(key)
                .map(|seen| seen.iter().collect())
                .unwrap_or_default();
            if values.is_empty() {
                said = "nothing".into();
            } else {
                let value = values[rng.below(values.len())].clone();
                said = format!("set {key} {value}");
                self.apply(key, &value);
            }
            input = self.input(Vec::new(), dt);
        } else if pick < 84 {
            let (width, height) = SIZES[rng.below(SIZES.len())];
            said = format!("size {width}x{height}");
            self.window = (width as f32, height as f32);
            input = self.input(Vec::new(), dt);
        } else if pick < 87 {
            let scale = TEXT_SCALES[rng.below(TEXT_SCALES.len())];
            said = format!("text scale {scale}");
            self.apply("display.text_scale", scale);
            input = self.input(Vec::new(), dt);
        } else if pick < 91 {
            said = "keep box asks".into();
            self.ask();
            input = self.input(Vec::new(), dt);
        } else {
            said = format!("wait {:.0} ms", dt * 1000.0);
            input = self.input(Vec::new(), dt);
        }
        self.frame(&input);
        said
    }

    /// One step written out, as `KJK_MONKEY_STEPS` gives them: `escape`,
    /// `press TAG`, `key NAME [MS]`, `wait MS`, `click X Y [MS]`,
    /// `size WxH`, `set KEY VALUE`, `ask` or `rest`.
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
            ["escape"] => {
                let options = if self.playing { IN_GAME } else { MAIN_OPTIONS };
                self.stack.open(options, &self.vm);
                self.input(Vec::new(), 0.016)
            }
            ["press", tag] => {
                self.stack.press(tag);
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
                let total = ms(1, 0.0);
                let mut left = total;
                while left > 0.016 {
                    let input = self.input(Vec::new(), 0.016);
                    self.frame(&input);
                    left -= 0.016;
                }
                self.input(Vec::new(), left.max(0.0))
            }
            ["click", x, y, ..] => {
                self.pointer = [x.parse().unwrap_or(0.0), y.parse().unwrap_or(0.0)];
                let mut input = self.input(Vec::new(), ms(3, 16.0));
                input.moved = true;
                input.click = true;
                input.held = true;
                input
            }
            ["size", size] => {
                let (width, height) = size.split_once('x').ok_or("size WxH")?;
                self.window = (
                    width.parse().unwrap_or(1920.0),
                    height.parse().unwrap_or(1080.0),
                );
                self.input(Vec::new(), 0.016)
            }
            ["set", key, value] => {
                self.apply(key, value);
                self.input(Vec::new(), 0.016)
            }
            ["ask"] => {
                self.ask();
                self.input(Vec::new(), 0.016)
            }
            ["rest"] => {
                self.rest(step);
                return Ok(());
            }
            ["show", key] => {
                outln!("{key} = {:?}", self.vm.settings.get(*key));
                return Ok(());
            }
            _ => return Err(format!("{step}: not a step")),
        };
        self.frame(&input);
        Ok(())
    }

    /// The rules that hold after every step.
    fn check(&mut self, when: &str) {
        let options = if self.playing { IN_GAME } else { MAIN_OPTIONS };
        let flow = [options, GRAPHICS, KEEP_SETTINGS];
        let mut tries = 0;
        while let Some(top) = self.stack.top().map(|screen| screen.0)
            && !flow.contains(&top)
            && !self.stack.has(GRAPHICS)
        {
            *self.detours.entry(top.to_string()).or_default() += 1;
            let quiet = self.input(Vec::new(), 0.016);
            let back = self.stack.back(self.staged.assets_mut(), &self.vm, &quiet);
            for intent in back.intents {
                if let Intent::Setting(key, value) = intent {
                    self.apply(&key, &value);
                }
            }
            self.frame(&quiet);
            tries += 1;
            if tries > 5 {
                self.breaks
                    .push(format!("{when}: Back does not close {top}"));
                break;
            }
        }
        let top = match self.stack.top().map(|screen| screen.0) {
            Some(GRAPHICS) => self.stack.layouts().last().unwrap_or("").to_string(),
            Some(top) => top.to_string(),
            None => "play".to_string(),
        };
        *self.tops.entry(top).or_default() += 1;
        let screens = self.screens();
        let allowed = match screens.as_slice() {
            [] => true,
            [first] => *first == options,
            [first, GRAPHICS] => *first == options,
            [first, GRAPHICS, KEEP_SETTINGS] => *first == options,
            _ => false,
        };
        if !allowed {
            self.breaks.push(format!("{when}: stack {screens:?}"));
        }
        if !self.stack.is_open() && self.stack.visit().graphics_page {
            self.breaks
                .push(format!("{when}: play resumed with the page remembered"));
        }
        if self.vm.keep_graphics.is_some() != self.stack.has(KEEP_SETTINGS) {
            self.breaks.push(format!(
                "{when}: the box asks {:?} but the stack has it {}",
                self.vm.keep_graphics,
                self.stack.has(KEEP_SETTINGS)
            ));
        }
        let defaults = Settings::defaults().values_shown();
        for (key, value) in &self.vm.settings {
            let empty_by_default = defaults.get(key).is_none_or(String::is_empty);
            if value.is_empty() && key.starts_with("display.") && !empty_by_default {
                self.breaks.push(format!("{when}: {key} is empty"));
            }
        }
        for key in Self::graphics_keys() {
            if let Some(value) = self.vm.settings.get(key) {
                self.seen
                    .entry(key.to_string())
                    .or_default()
                    .insert(value.clone());
            }
        }
    }

    /// Two seconds with no input, then the rules of a screen at rest.
    fn rest(&mut self, when: &str) {
        for _ in 0..125 {
            let input = self.input(Vec::new(), 0.016);
            self.frame(&input);
        }
        if let Some(motion) = self.stack.motion() {
            self.breaks
                .push(format!("{when}: still moving after 2 s: {motion:?}"));
        }
        let top = self.stack.top().map(|screen| screen.0);
        let layout = self.stack.layouts().last().map(str::to_string);
        let under_box = self.stack.has(KEEP_SETTINGS);
        if top == Some(GRAPHICS) || under_box && self.stack.has(GRAPHICS) {
            let layout = self
                .stack
                .screens()
                .zip(self.stack.layouts())
                .find(|(screen, _)| screen.0 == GRAPHICS)
                .map(|(_, layout)| layout.to_string());
            let wide = self.window.0 / self.window.1 >= 1.5;
            let page = self.stack.visit().graphics_page;
            let want = if self.playing && wide && !page {
                DATAPAD
            } else {
                PAGE
            };
            if layout.as_deref() != Some(want) {
                self.breaks.push(format!(
                    "{when}: graphics at rest shows {layout:?}, the rules want {want} (playing {}, window {:?}, page chosen {page})",
                    self.playing, self.window
                ));
            }
            let docked = self.stack.docked_width(self.window).is_some();
            if docked != (want == DATAPAD) {
                self.breaks.push(format!(
                    "{when}: graphics shows {want} but docked is {docked}"
                ));
            }
        } else if layout.as_deref() == Some(DATAPAD) {
            self.breaks
                .push(format!("{when}: datapad layout on {top:?}"));
        }
    }
}

pub struct Totals {
    pub steps: usize,
    pub breaks: usize,
}

/// `seeds` runs from `first`, of `steps` steps each, on `game`.
pub fn monkey(
    discovery: &Discovery,
    game: &str,
    first: u64,
    seeds: u64,
    steps: usize,
) -> std::process::ExitCode {
    let Some(game) = Game::from_key(game) else {
        eprintln!("{game}: use k1 or tsl");
        return std::process::ExitCode::from(2);
    };
    let capture = match game {
        Game::Kotor1 => "taris-lower-city-target",
        _ => "nar-shaddaa-target",
    };
    let scene = Scene {
        game,
        screen: ui::catalogue::PLAY.into(),
        steps: Vec::new(),
        error: None,
        capture: Some(capture.into()),
    };
    let size = ui::catalogue::Size {
        name: "monkey",
        pixels: (1920, 1080),
        factor: 1.0,
    };
    let mut staged = match Staged::open(discovery, scene, size) {
        Ok(staged) => staged,
        Err(error) => {
            eprintln!("{error}");
            return std::process::ExitCode::FAILURE;
        }
    };
    let base = staged.vm().clone();
    outln!(
        "game {:?}, assets of {:?}",
        staged.game(),
        staged.assets().game
    );
    if let Ok(steps) = std::env::var("KJK_MONKEY_STEPS") {
        return replay_steps(&mut staged, base, game, first % 4 != 3, &steps);
    }
    let trace = std::env::var_os("KJK_MONKEY_TRACE").is_some();
    let mut totals = Totals {
        steps: 0,
        breaks: 0,
    };
    let mut seen_all: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut refusals_all = BTreeSet::new();
    let mut unhandled_all: BTreeMap<String, usize> = BTreeMap::new();
    for seed in first..first + seeds {
        let mut rng = Rng(seed ^ 0x6B6A_6B00);
        let playing = seed % 4 != 3;
        let mut vm = base.clone();
        let settings = Settings::defaults();
        vm.settings = settings.values_shown();
        if !playing {
            vm.hud = None;
        }
        let mut stack = Stack::new(ui::screens::open);
        stack.palette = ui::paint::Palette::of(game);
        let mut seen: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for preset in ["classic", "low", "medium", "high", "ultra"] {
            let mut each = Settings::defaults();
            each.apply("display.preset", preset);
            for (key, value) in each.values_shown() {
                seen.entry(key).or_default().insert(value);
            }
        }
        let mut run = Run {
            staged: &mut staged,
            vm,
            stack,
            settings,
            window: (1920.0, 1080.0),
            playing,
            pointer: [960.0, 540.0],
            asked_about: None,
            log: Vec::new(),
            breaks: Vec::new(),
            seen,
            refusals: BTreeSet::new(),
            unhandled: BTreeMap::new(),
            tops: BTreeMap::new(),
            detours: BTreeMap::new(),
        };
        let started = Instant::now();
        let mut ran = 0;
        let mut first_break = None;
        for at in 0..steps {
            let began = Instant::now();
            let result = std::panic::catch_unwind(AssertUnwindSafe(|| {
                let said = run.step(&mut rng);
                let when = format!("seed {seed} step {at} ({said})");
                if trace {
                    outln!(
                        "{at}: {said} -> {:?} {:?} page {} motion {:?} window {:?}",
                        run.screens(),
                        run.stack.layouts().last(),
                        run.stack.visit().graphics_page,
                        run.stack.motion().map(|motion| motion.kind),
                        run.window
                    );
                }
                run.log.push(said);
                if run.log.len() > 40 {
                    run.log.remove(0);
                }
                run.check(&when);
                if rng.chance(0.02) {
                    run.rest(&format!("{when}, at rest"));
                }
            }));
            ran += 1;
            if let Err(panic) = result {
                let why = panic
                    .downcast_ref::<String>()
                    .cloned()
                    .or_else(|| panic.downcast_ref::<&str>().map(|why| why.to_string()))
                    .unwrap_or_default();
                run.breaks
                    .push(format!("seed {seed} step {at}: panic {why}"));
            }
            let took = began.elapsed();
            if took > SLOW_STEP {
                run.breaks
                    .push(format!("seed {seed} step {at}: took {took:?}"));
            }
            let at_step = format!("seed {seed} step {at}: ");
            for why in run
                .breaks
                .iter_mut()
                .filter(|why| !why.starts_with("seed "))
            {
                why.insert_str(0, &at_step);
            }
            if !run.breaks.is_empty() && first_break.is_none() {
                first_break = Some((at, run.log.clone()));
            }
            if run.breaks.len() > 2000 {
                break;
            }
        }
        outln!(
            "seed {seed} ({}): {ran} steps in {:.1} s, {} breaks; on top {:?}; closed by Back {:?}",
            if playing { "play" } else { "main menu" },
            started.elapsed().as_secs_f32(),
            run.breaks.len(),
            run.tops,
            run.detours
        );
        let mut kinds: BTreeMap<String, (usize, &String)> = BTreeMap::new();
        for why in &run.breaks {
            let kind = why.split_once("): ").map_or(why.as_str(), |(_, kind)| kind);
            let kind: String = kind.chars().take(60).collect();
            kinds.entry(kind).or_insert((0, why)).0 += 1;
        }
        for (count, why) in kinds.values() {
            outln!("  BREAK x{count}, first: {why}");
        }
        if let Some((at, log)) = first_break {
            outln!(
                "  the steps up to the first break (step {at}): {}",
                log.join("; ")
            );
        }
        totals.steps += ran;
        totals.breaks += run.breaks.len();
        for (key, values) in run.seen {
            seen_all.entry(key).or_default().extend(values);
        }
        refusals_all.extend(run.refusals);
        for (name, count) in run.unhandled {
            *unhandled_all.entry(name).or_default() += count;
        }
    }
    outln!("{} steps, {} breaks", totals.steps, totals.breaks);
    for why in &refusals_all {
        outln!("refused: {why}");
    }
    for (name, count) in &unhandled_all {
        outln!("intent left to the game: {name} x{count}");
    }
    for (key, values) in seen_all
        .iter()
        .filter(|(key, _)| ui::screens::graphics::keys().any(|known| known == *key))
    {
        outln!(
            "values {key}: {}",
            values.iter().cloned().collect::<Vec<_>>().join(" | ")
        );
    }
    if totals.breaks == 0 {
        std::process::ExitCode::SUCCESS
    } else {
        std::process::ExitCode::FAILURE
    }
}

/// The steps of `steps`, split by `;`, each followed by the checks, with
/// the stack printed after each.
fn replay_steps(
    staged: &mut Staged,
    mut vm: ViewModel,
    game: Game,
    playing: bool,
    steps: &str,
) -> std::process::ExitCode {
    let settings = Settings::defaults();
    vm.settings = settings.values_shown();
    if !playing {
        vm.hud = None;
    }
    let mut stack = Stack::new(ui::screens::open);
    stack.palette = ui::paint::Palette::of(game);
    let mut run = Run {
        staged,
        vm,
        stack,
        settings,
        window: (1920.0, 1080.0),
        playing,
        pointer: [960.0, 540.0],
        asked_about: None,
        log: Vec::new(),
        breaks: Vec::new(),
        seen: BTreeMap::new(),
        refusals: BTreeSet::new(),
        unhandled: BTreeMap::new(),
        tops: BTreeMap::new(),
        detours: BTreeMap::new(),
    };
    for step in steps
        .split(';')
        .map(str::trim)
        .filter(|step| !step.is_empty())
    {
        if let Err(why) = run.replay(step) {
            eprintln!("{why}");
            return std::process::ExitCode::from(2);
        }
        run.check(step);
        if std::env::var_os("KJK_MONKEY_EXTENT").is_some() {
            for tag in ["BTN_GRAPHICS", "BTN_EXIT", "BTN_VIEW", "BTN_QUIT"] {
                outln!("  {tag} at {:?}", run.stack.extent_of(tag));
            }
        }
        outln!(
            "{step} -> {:?} {:?} page {} motion {:?}",
            run.screens(),
            run.stack.layouts().last(),
            run.stack.visit().graphics_page,
            run.stack
                .motion()
                .map(|motion| (motion.kind, motion.out, motion.beside, motion.hud))
        );
    }
    for why in &run.breaks {
        outln!("BREAK {why}");
    }
    if run.breaks.is_empty() {
        std::process::ExitCode::SUCCESS
    } else {
        std::process::ExitCode::FAILURE
    }
}
