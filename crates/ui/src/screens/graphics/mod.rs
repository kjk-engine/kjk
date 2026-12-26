//! The graphics menu (https://github.com/kjk-engine/roadmap/issues/27): the
//! graphics settings in three tabs, Display, Quality and Lighting and
//! Effects.
//!
//! During play the menu sits in a datapad docked to the window's left edge
//! (`kjk:graphics_datapad`), so the player sees the world change beside it.
//! From the main menu, on a window narrower than 3:2, or when the player
//! chose it, the menu is KOTOR's own options page (`kjk:graphics_page`).
//! Both layouts have the same rows, so one screen draws both.
//!
//! The flow during play, as decided on 6 December 2026:
//! - Graphics on the options page opens the datapad, which arrives with its
//!   move (`crate::motion`). If the player chose Fullscreen earlier in the
//!   same visit to the menus, it opens the full-screen page at once.
//! - Fullscreen, at the right end of the datapad's header, shows the page
//!   at once. View in Game, in the same place on the page, brings the
//!   datapad back with its move.
//! - Back to Menu, Escape or the pad's B on the datapad play its move
//!   backwards to the options page. Back on the page returns at once.
//! - Quit on the datapad closes every menu: the datapad leaves, the camera
//!   moves back and the HUD returns.
//!
//! The choice of the page lasts for one visit to the menus (`Visit`). Each
//! visit starts with the datapad. The menu opens on the tab it showed last,
//! until the game closes. Fullscreen and View in Game keep the tab and the
//! focused row.
//!
//! On a pad, X presses Fullscreen or View in Game, and Menu presses Quit on
//! the datapad and Back on the page.
//!
//! Each row is a copy of a row of the layout: a frame that takes the focus
//! (`BTN_ROW#`), the row's name, a minus and a plus arrow, and between them
//! the value or a slider of squares. The rows scroll when there are more
//! than fit. A row whose setting depends on another stays in its place and
//! is locked, and its description says why.
//!
//! The window mode and the resolution change only when the player presses
//! Apply. Every other row changes its setting at once.

use std::collections::BTreeMap;

use fmt_odyssey::gui::{Control, Gui, Rect};

use crate::antialias::{self, DLSS, FSR, TAA, lowest_tier, tiered};
use crate::draw::Textures;
use crate::input::Key;
use crate::intent::{GuiSound, Intent};
use crate::layout_files::Numbered;
use crate::motion::{Motion, Move};
use crate::paint::{ControlState, ListView, Look, Row as ListRow};
use crate::screen::{Pointer, Remembered, Screen, ScreenId, Visit};
use crate::screens::key_mapping;
use crate::screens::options::{
    ANISOTROPY_KEY, ANTIALIAS, AO_KEY, BAKED, CHARACTER_DETAIL_KEY, CLOTH_KEY, FRAME_LIMIT,
    LIGHTING_KEY, SHADOWS_KEY, SHARPENING, TEXTURE_BODIES_KEY, TEXTURE_DETAIL_KEY,
    TEXTURE_HAIR_KEY, TEXTURE_HEADS_KEY, ULTRA, Values, antialias_label, offered, set_or, setting,
};
use crate::skin::Source;
use crate::strings;
use crate::vm::{DisplayChoice, ViewModel};

mod layout;
mod rows;

use layout::*;
pub use rows::keys;
use rows::*;

/// The graphics menu's screen.
pub const GRAPHICS: &str = "options_graphics";

const DATAPAD: &str = "kjk:graphics_datapad";
const PAGE: &str = "kjk:graphics_page";

pub use crate::components::datapad::docks;

/// The tabs, their buttons, and what each one's Defaults button resets
/// (`game::settings`).
const TABS: [(&str, &str, &str); 3] = [
    ("BTN_TAB0", strings::TAB_DISPLAY, "options_graphics_display"),
    ("BTN_TAB1", strings::TAB_QUALITY, "options_graphics_quality"),
    (
        "BTN_TAB2",
        strings::TAB_LIGHTING,
        "options_graphics_lighting",
    ),
];

/// The row copies of the layouts and their parts.
const COPIES: usize = 19;
const ROWS: Numbered = Numbered::new("BTN_ROW#", COPIES);
const NAMES: Numbered = Numbered::new("LBL_NAME#", COPIES);
const SUBS: Numbered = Numbered::new("LBL_SUB#", COPIES);
const MINUS: Numbered = Numbered::new("LBL_DEC#", COPIES);
const PLUS: Numbered = Numbered::new("LBL_INC#", COPIES);
const VALUES: Numbered = Numbered::new("LBL_VAL#", COPIES);
const SLIDERS: Numbered = Numbered::new("SLI_ROW#", COPIES);
const SLID: Numbered = Numbered::new("LBL_SVAL#", COPIES);
const PARTS: [Numbered; 8] = [ROWS, NAMES, SUBS, MINUS, PLUS, VALUES, SLIDERS, SLID];

/// The box the rows are in, which draws their scroll bar.
const ROW_BOX: &str = "LB_ROWBOX";
const DESCRIPTION: &str = "LB_DESC";
/// The datapad's header box, which holds the title and Fullscreen.
const HEADER: &str = "LBL_HEADER";
const TITLE: &str = "LBL_TITLE";
const BACK: &str = "BTN_BACK";

/// How the menu shows now.
#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    /// In the datapad, docked to the left of the world.
    Datapad,
    /// On KOTOR's options page, during play, by the player's choice or for
    /// a window narrower than `DATAPAD_SHAPE`.
    PageInPlay,
    /// On KOTOR's options page, from the main menu.
    PageFromMenu,
}

/// Where the rows' parts are, as `fit_drawn` laid them out, for the
/// pointer: each row copy's minus arrow, plus arrow and slider, and the
/// box the rows scroll in with its scroll bar.
#[derive(Clone, Default)]
struct Places {
    minus: Vec<Rect>,
    plus: Vec<Rect>,
    sliders: Vec<Rect>,
    rows: Rect,
    bar: Option<Rect>,
}

pub struct Graphics {
    view: View,
    tab: usize,
    /// The row the description tells, of the open tab.
    row: usize,
    /// The first row shown.
    first: usize,
    /// How many rows fit in the box (`fit_drawn`).
    shown: usize,
    /// The window mode and size chosen but not applied yet. They are kept
    /// by name, since `vm.displays` changes as the window does.
    staged: Option<(String, String)>,
    /// The card traces rays, so the ray-traced rows show, and the area has
    /// a fog grid, so Volumetrics offers Ultra
    /// (`ViewModel::ultra_shadows`, `ViewModel::ultra_volumetrics`).
    rays: (bool, bool),
    /// The datapad may show: the window is wide enough for it
    /// (`DATAPAD_SHAPE`), and no conversation or cutscene holds the screen
    /// with its own camera.
    docks: bool,
    /// The row copy the focus is on, if one has it.
    focus: Option<usize>,
    places: Places,
    /// The width of each slider value's words (`fit_drawn`), for the dark
    /// plate under them.
    widths: BTreeMap<String, f32>,
    /// The pointer pressed an arrow or a slider this frame, so the row's
    /// own press does not step it again (`clicked`).
    took_click: bool,
    /// The row copy whose slider the pointer drags.
    dragging: Option<usize>,
    /// The scroll bar held down by the pointer: direction (`-1` up, `1` down),
    /// seconds until the next repeat, and whether the pointer is still over it.
    held_bar: Option<(i32, f32, bool)>,
    /// The control the focus goes to when the layout is loaded again.
    refocus: &'static str,
    /// The focus goes back to the row `row` when the layout is loaded again
    /// (`fit_drawn`), as a pad's X swapped the view from it.
    refocus_row: bool,
    /// What `fit_drawn` measured with changed (the ray-traced rows came or
    /// went), so the layout is laid out again.
    reshape: bool,
    /// The player chose the page over the datapad in this visit to the
    /// menus (`Visit::graphics_page`).
    page_chosen: bool,
    /// It opened over another screen, so the datapad arrives with its move.
    over: bool,
    /// The view has been chosen once, when the screen opened.
    placed: bool,
    /// The datapad's move, and how far into it it is, in seconds.
    moving: Option<(Move, f32)>,
    /// The upscaling tier of the last TAA, FSR or DLSS chosen while the
    /// screen is open. A method with no tiers keeps it for the next that
    /// has.
    tier: usize,
    /// The width the description's scroll bar takes from its words and the
    /// room kept under them (`fit_under`), on the datapad.
    desc_room: Under,
}

/// The tier to remember on leaving `method` at `tier`, when `kept` was
/// remembered before. DLSS has no Native tier and shows Quality in its
/// place, so DLSS left at Quality keeps a Native that TAA or FSR had.
fn tier_left(method: usize, tier: usize, kept: usize) -> usize {
    if method == DLSS && tier == 1 && kept == 0 {
        kept
    } else {
        tier
    }
}

impl Graphics {
    pub fn new(vm: &ViewModel) -> Graphics {
        Graphics {
            view: View::PageFromMenu,
            tab: 0,
            row: 0,
            first: 0,
            shown: COPIES,
            staged: None,
            rays: (vm.ultra_shadows, vm.ultra_volumetrics),
            docks: true,
            focus: None,
            places: Places::default(),
            widths: BTreeMap::new(),
            took_click: false,
            dragging: None,
            held_bar: None,
            refocus: "BTN_ROW0",
            refocus_row: false,
            reshape: false,
            page_chosen: false,
            over: false,
            placed: false,
            moving: None,
            tier: antialias::split(antialias(vm)).1,
            desc_room: Under::default(),
        }
    }

    /// The datapad's move `kind` starts.
    fn start(&mut self, kind: Move) {
        self.moving = Some((kind, 0.0));
    }

    /// Back on the datapad plays its move back to the options page. Back on
    /// the page returns at once.
    fn back_to_menu(&mut self, out: &mut Vec<Intent>) {
        match self.view {
            View::Datapad => self.start(Move::ToMenu),
            View::PageInPlay | View::PageFromMenu => out.push(Intent::Close),
        }
    }

    /// The open tab's rows, without those this card cannot use.
    fn rows(&self) -> Vec<&'static Row> {
        rows_of(self.tab, self.rays.0)
    }

    /// The row a copy shows, and where it is in the tab, if it shows one.
    fn row_of(&self, copy: usize) -> Option<(usize, &'static Row)> {
        let at = self.first + copy;
        (copy < self.shown)
            .then(|| {
                (PAGES[self.tab].iter())
                    .filter(|row| self.rays.0 || !row.rays)
                    .nth(at)
                    .map(|row| (at, row))
            })
            .flatten()
    }

    fn open_tab(&mut self, tab: usize) {
        self.tab = tab;
        self.row = 0;
        self.first = 0;
        self.dragging = None;
        self.held_bar = None;
    }

    /// Scrolls the rows `by` rows down, or up when negative. A slider being
    /// dragged is let go, since another row takes its place.
    fn scroll(&mut self, by: i32) {
        let last = self.rows().len().saturating_sub(self.shown);
        let first = (self.first as i32 + by).clamp(0, last as i32) as usize;
        if first != self.first {
            self.dragging = None;
        }
        self.first = first;
    }

    /// The place in `vm.displays` of the staged window mode and size, if
    /// the display still offers them.
    fn staged_at(&self, vm: &ViewModel) -> Option<usize> {
        let (mode, size) = self.staged.as_ref()?;
        vm.displays
            .iter()
            .position(|choice| choice.mode == *mode && choice.size == *size)
    }

    /// Stages the window mode and size at `at` in `vm.displays`.
    fn stage(&mut self, at: usize, vm: &ViewModel) {
        self.staged = vm
            .displays
            .get(at)
            .map(|choice| (choice.mode.clone(), choice.size.clone()));
    }

    /// The display the window mode and resolution rows show: the staged
    /// one, else the window's own.
    fn display<'a>(&self, vm: &'a ViewModel) -> Option<(usize, &'a DisplayChoice)> {
        let at = self
            .staged_at(vm)
            .or_else(|| vm.displays.iter().position(|choice| choice.current))?;
        vm.displays.get(at).map(|choice| (at, choice))
    }

    /// Whether the staged window mode and size differ from the window's.
    fn staged(&self, vm: &ViewModel) -> bool {
        self.staged_at(vm)
            .is_some_and(|at| vm.displays.get(at).is_some_and(|choice| !choice.current))
    }

    /// The upscaling tier the Upscaling Quality row shows: that of TAA,
    /// FSR or DLSS, or the one kept while another method is chosen.
    fn tier(&self, vm: &ViewModel) -> usize {
        match antialias::split(antialias(vm)) {
            (method, tier) if tiered(method) => tier,
            _ => self.tier,
        }
    }

    /// `row`'s value as the row shows it.
    fn shown(&self, vm: &ViewModel, row: &Row) -> String {
        match row.kind {
            Kind::Step(values) | Kind::Slide(values, _) => values.shown(vm, row.key),
            Kind::Toggle(default) => if set_or(vm, row.key, default) {
                strings::ON
            } else {
                strings::OFF
            }
            .to_string(),
            // Before the game has listed the window's modes, the saved
            // ones show.
            Kind::WindowMode => (self.display(vm))
                .map_or_else(
                    || match setting(vm, "display.mode") {
                        "" => "",
                        mode => mode_name(mode),
                    },
                    |(_, choice)| mode_name(&choice.mode),
                )
                .to_string(),
            Kind::Resolution => self.display(vm).map_or_else(
                || setting(vm, "display.size").replacen('x', " x ", 1),
                |(_, choice)| size_name(choice),
            ),
            Kind::Method => match antialias::split(antialias(vm)).0 {
                FSR if vm.fsr_failed => strings::ANTI_ALIASING_FSR_FAILED.to_string(),
                method => METHODS[method].to_string(),
            },
            Kind::Tier => TIERS[self.tier(vm)].to_string(),
        }
    }

    /// Steps the row at `at` of the open tab, `back` or on. A stepped row
    /// wraps when `wraps`, as a press on the row does, and stops at its
    /// ends otherwise, as the arrows do. A locked row does not change.
    /// Returns whether it changed.
    fn step(
        &mut self,
        at: usize,
        back: bool,
        wraps: bool,
        vm: &ViewModel,
        out: &mut Vec<Intent>,
    ) -> bool {
        let Some(row) = self.rows().get(at).copied() else {
            return false;
        };
        if lock(vm, row).is_some() {
            return false;
        }
        let mut set = |value: String| {
            out.push(Intent::Setting(row.key.into(), value));
            true
        };
        match row.kind {
            Kind::Step(values) => {
                let Some(next) = values.stepped(vm, row.key, back) else {
                    return false;
                };
                let (now, _) = values.chosen(vm, row.key);
                let wrapped = if back { next > now } else { next < now };
                if wrapped && !wraps {
                    return false;
                }
                set(values.value(next).into())
            }
            Kind::Slide(values, _) => {
                let (now, _) = values.chosen(vm, row.key);
                let next = if back {
                    now.checked_sub(1)
                } else {
                    Some(now + 1).filter(|next| *next < values.count())
                };
                next.is_some_and(|next| set(values.value(next).into()))
            }
            Kind::Toggle(default) => set((!set_or(vm, row.key, default)).to_string()),
            Kind::Method => {
                let (method, tier) = antialias::split(antialias(vm));
                if tiered(method) {
                    self.tier = tier_left(method, tier, self.tier);
                }
                let tier = self.tier;
                let count = METHODS.len();
                let next = (1..count)
                    .map(|steps| {
                        let by = if back { count - steps } else { steps };
                        (method + by) % count
                    })
                    .filter(|next| wraps || (*next < method) == back)
                    .map(|next| antialias::join(next, tier))
                    .find(|value| offered(vm, ANTIALIAS, value));
                next.is_some_and(set)
            }
            Kind::Tier => {
                let (method, tier) = antialias::split(antialias(vm));
                let lowest = lowest_tier(method);
                let count = TIERS.len();
                let next = (1..count)
                    .map(|steps| {
                        let by = if back { count - steps } else { steps };
                        (tier + by) % count
                    })
                    .filter(|next| *next >= lowest)
                    .filter(|next| wraps || (*next < tier) == back)
                    .find(|next| offered(vm, ANTIALIAS, &antialias::join(method, *next)));
                let Some(next) = next else {
                    return false;
                };
                self.tier = next;
                set(antialias::join(method, next))
            }
            Kind::WindowMode => {
                let Some((at, choice)) = self.display(vm) else {
                    return false;
                };
                let modes = modes(vm);
                let Some(now) = modes.iter().position(|mode| *mode == choice.mode) else {
                    return false;
                };
                let next = if back {
                    now.checked_sub(1).or(wraps.then(|| modes.len() - 1))
                } else {
                    Some(now + 1)
                        .filter(|next| *next < modes.len())
                        .or(wraps.then_some(0))
                };
                let Some(mode) = next
                    .and_then(|next| modes.get(next))
                    .filter(|_| modes.len() > 1)
                else {
                    return false;
                };
                // The same size in the new mode where it has it, else its
                // first.
                let same = |other: &DisplayChoice| other.mode == *mode && other.size == choice.size;
                let next = (vm.displays.iter().position(same))
                    .or_else(|| vm.displays.iter().position(|other| other.mode == *mode))
                    .unwrap_or(at);
                self.stage(next, vm);
                true
            }
            Kind::Resolution => {
                let Some((at, choice)) = self.display(vm) else {
                    return false;
                };
                let sizes: Vec<usize> = (0..vm.displays.len())
                    .filter(|other| vm.displays[*other].mode == choice.mode)
                    .collect();
                let Some(now) = sizes.iter().position(|other| *other == at) else {
                    return false;
                };
                let next = if back {
                    now.checked_sub(1).or(wraps.then(|| sizes.len() - 1))
                } else {
                    Some(now + 1)
                        .filter(|next| *next < sizes.len())
                        .or(wraps.then_some(0))
                };
                match next.filter(|next| *next != now) {
                    Some(next) => {
                        self.stage(sizes[next], vm);
                        true
                    }
                    None => false,
                }
            }
        }
    }

    /// Moves the slider of the row at `at` to `share` of its length, at the
    /// nearest of its values.
    fn slide_to(&self, at: usize, share: f32, vm: &ViewModel, out: &mut Vec<Intent>) {
        let Some(row) = self.rows().get(at).copied() else {
            return;
        };
        let Kind::Slide(values, _) = row.kind else {
            return;
        };
        if lock(vm, row).is_some() {
            return;
        }
        let last = values.count().saturating_sub(1);
        let next = (share.clamp(0.0, 1.0) * last as f32).round() as usize;
        if next != values.chosen(vm, row.key).0 {
            out.push(Intent::Setting(row.key.into(), values.value(next).into()));
        }
    }

    /// The description box's words: why the row is locked, that the last
    /// change went back, what the area has of what it changes, its own
    /// help, and from the main menu that a setting judged by eye is best
    /// set during play.
    fn description(&self, vm: &ViewModel) -> String {
        let Some(row) = self.rows().get(self.row).copied() else {
            return String::new();
        };
        let mut parts: Vec<String> = lock(vm, row).map(str::to_string).into_iter().collect();
        let value = antialias(vm);
        let (method, tier) = antialias::split(value);
        if row.key == ANTIALIAS && method == FSR && vm.fsr_failed {
            parts.push(strings::fsr_failed_help(
                antialias_label(value),
                antialias_label(&antialias::join(TAA, tier)),
            ));
        }
        if vm.graphics_reverted {
            parts.push(
                if vm.keep_display {
                    strings::DISPLAY_REVERTED
                } else {
                    strings::GRAPHICS_REVERTED
                }
                .into(),
            );
        }
        let area = vm.area_has.filter(|_| self.view != View::PageFromMenu);
        match row.key {
            "display.water" if area.is_some_and(|area| !area.water) => {
                parts.push(strings::NO_WATER.into())
            }
            "display.grass" if area.is_some_and(|area| !area.grass) => {
                parts.push(strings::NO_GRASS.into())
            }
            _ => {}
        }
        let help = match row.key {
            LIGHTING_KEY if vm.baked_lighting => strings::LIGHTING_BAKED_HELP,
            _ => row.help,
        };
        parts.push(key_mapping::with_bindings(help, vm));
        if row.key == ANTIALIAS
            && matches!(row.kind, Kind::Method)
            && ao_can_run(vm)
            && !turned_off(vm, AO_KEY, true)
        {
            parts.push(strings::ANTI_ALIASING_AO_ACTIVE_NOTE.into());
        }
        let shows = match row.key {
            "display.volumetrics" => Some(strings::VOLUMETRICS_SHOWN),
            "display.effects" => Some(strings::EFFECTS_SHOWN),
            "display.soft_particles" => Some(strings::SOFT_PARTICLES_SHOWN),
            _ => None,
        };
        parts.extend(shows.map(str::to_string));
        if self.view == View::PageFromMenu && row.seen {
            parts.push(strings::SEEN_IN_PLAY.into());
        }
        parts.join("\n\n")
    }

    /// The Defaults button's page of settings, the open tab's
    /// (`game::settings`).
    fn defaults(&self) -> &'static str {
        TABS[self.tab].2
    }
}

/// The window sizes a display offers, as the game reads them, for the
/// catalogue's stories.
pub fn stand_in(
    source: &mut dyn crate::catalogue::Source,
    vm: &mut crate::vm::ViewModel,
) -> Result<(), String> {
    vm.displays = source.displays();
    Ok(())
}

/// The gap, in layout pixels, between a row's name and its minus arrow,
/// between an arrow and the value, and around a value's dark plate.
const GAP: f32 = 6.0;
/// Room above and below a row's words, in layout pixels.
const PAD: f32 = 2.0;
/// The width, in layout pixels, that a press on an arrow may land in,
/// centred on the arrow and as tall as the row. The arrow is drawn 14
/// wide, which is about 16 pixels on a 1280 by 800 window, and the area is
/// about 33 pixels there.
const ARROW_REACH: i32 = 30;

impl Screen for Graphics {
    fn id(&self) -> ScreenId {
        ScreenId(GRAPHICS)
    }

    fn layout(&self) -> &str {
        match self.view {
            View::Datapad => DATAPAD,
            View::PageInPlay | View::PageFromMenu => PAGE,
        }
    }

    fn opened(&mut self, over: bool) {
        self.over = over;
    }

    fn recall(&mut self, visit: &Visit) {
        self.page_chosen = visit.page(GRAPHICS);
        if !self.placed {
            self.tab = visit.tab(GRAPHICS).min(TABS.len() - 1);
        }
    }

    fn window(&mut self, window: (f32, f32), vm: &ViewModel) {
        self.docks = docks(window, vm);
        let view = match (vm.hud.is_some(), self.docks && !self.page_chosen) {
            (false, _) => View::PageFromMenu,
            (true, true) => View::Datapad,
            (true, false) => View::PageInPlay,
        };
        // Opened over the options page, the datapad arrives with its move.
        // The page in play turning into it, as a window widens past
        // `DATAPAD_SHAPE`, plays the move from the page.
        let from_page = self.placed
            && self.view == View::PageInPlay
            && view == View::Datapad
            && self.moving.is_none();
        if !self.placed && self.over && view == View::Datapad {
            self.start(Move::Arrive { from_page: false });
        } else if from_page {
            self.start(Move::Arrive { from_page: true });
        }
        // The datapad turning into the page stops its arrival, which would
        // hold the page's input until it ends.
        if view != View::Datapad && matches!(self.moving, Some((Move::Arrive { .. }, _))) {
            self.moving = None;
        }
        if view != self.view {
            self.dragging = None;
        }
        self.placed = true;
        // The page stays this frame, as after View in Game, so the stack
        // keeps it to fade out over the datapad as it arrives.
        if !from_page {
            self.view = view;
        }
        if self.rays != (vm.ultra_shadows, vm.ultra_volumetrics) {
            self.rays = (vm.ultra_shadows, vm.ultra_volumetrics);
            self.reshape = true;
            self.open_tab(self.tab);
        }
    }

    fn reshapes(&mut self) -> bool {
        std::mem::take(&mut self.reshape)
    }

    fn state(&self, control: &Control, vm: &ViewModel) -> ControlState {
        let tag = control.tag.as_str();
        let text = |words: &str| ControlState {
            text: Some(strings::bytes(words)),
            ..ControlState::default()
        };
        if let Some(at) = TABS.iter().position(|(tab, ..)| *tab == tag) {
            return ControlState {
                selected: at == self.tab,
                look: Look {
                    chosen_words: true,
                    tab: true,
                    ..Look::default()
                },
                ..text(TABS[at].1)
            };
        }
        match tag {
            TITLE => return text(strings::GRAPHICS),
            DESCRIPTION => {
                let Under {
                    bar: bar_room,
                    foot,
                    ..
                } = self.desc_room;
                return ControlState {
                    list: Some(ListView {
                        rows: vec![ListRow {
                            text: strings::bytes(&self.description(vm)),
                            ..ListRow::default()
                        }],
                        fit: true,
                        bar_room,
                        foot,
                        whole_lines: true,
                        ..ListView::default()
                    }),
                    ..text(&self.description(vm))
                };
            }
            ROW_BOX => {
                return ControlState {
                    values: vec![
                        ("count", self.rows().len() as f32),
                        ("shown", self.shown as f32),
                        ("first", self.first as f32),
                    ],
                    ..ControlState::default()
                };
            }
            BACK => {
                return text(match self.view {
                    View::Datapad => strings::BACK_TO_MENU,
                    View::PageInPlay | View::PageFromMenu => strings::BACK,
                });
            }
            "BTN_QUIT" => {
                return ControlState {
                    hidden: self.view != View::Datapad,
                    ..text(strings::QUIT)
                };
            }
            "BTN_DEFAULT" => return text(strings::DEFAULTS),
            "BTN_APPLY" => {
                return ControlState {
                    disabled: !self.staged(vm),
                    ..text(strings::APPLY)
                };
            }
            "BTN_VIEW" => {
                return match self.view {
                    View::Datapad => text(strings::FULLSCREEN),
                    View::PageInPlay => ControlState {
                        disabled: !self.docks,
                        ..text(strings::VIEW_IN_GAME)
                    },
                    View::PageFromMenu => ControlState {
                        disabled: true,
                        ..text(strings::VIEW_IN_GAME)
                    },
                };
            }
            _ => {}
        }
        let Some((copy, part)) = crate::layout_files::copy_of(tag, &PARTS) else {
            return ControlState::default();
        };
        let hidden = ControlState {
            hidden: true,
            ..ControlState::default()
        };
        let Some((at, row)) = self.row_of(copy) else {
            return hidden;
        };
        let locked = lock(vm, row).is_some();
        let look = Look {
            greyed: locked,
            ..Look::default()
        };
        let slider = matches!(row.kind, Kind::Slide(..));
        let name = || {
            let name = if locked {
                format!("{} {}", row.name, strings::LOCKED)
            } else {
                row.name.to_string()
            };
            ControlState {
                selected: at == self.row,
                look,
                ..text(&name)
            }
        };
        match PARTS[part].tag {
            "BTN_ROW#" => ControlState {
                selected: at == self.row,
                look: Look {
                    chosen_words: true,
                    ..Look::default()
                },
                ..ControlState::default()
            },
            "LBL_NAME#" if !row.sub => name(),
            "LBL_SUB#" if row.sub => name(),
            "LBL_DEC#" | "LBL_INC#" => ControlState {
                disabled: locked,
                ..ControlState::default()
            },
            "LBL_VAL#" if !slider => ControlState {
                look,
                ..text(&self.shown(vm, row))
            },
            "LBL_SVAL#" if slider => ControlState {
                look,
                ..text(&self.shown(vm, row))
            },
            "SLI_ROW#" => match row.kind {
                Kind::Slide(values, normal) => {
                    let (now, _) = values.chosen(vm, row.key);
                    let last = values.count().saturating_sub(1).max(1) as f32;
                    let words = self.shown(vm, row);
                    let width = self.widths.get(&words).copied().unwrap_or(0.0);
                    let mut values_named = vec![("underlay", width)];
                    values_named.extend(centre(values, normal).map(|at| ("centre", at)));
                    ControlState {
                        value: Some(now as f32 / last),
                        values: values_named,
                        look,
                        ..ControlState::default()
                    }
                }
                _ => hidden,
            },
            _ => hidden,
        }
    }

    fn press(&mut self, tag: &str, vm: &ViewModel, out: &mut Vec<Intent>) {
        if let Some(tab) = TABS.iter().position(|(button, ..)| *button == tag) {
            if tab != self.tab {
                self.open_tab(tab);
                out.push(Intent::Remember(Remembered {
                    screen: GRAPHICS,
                    page: self.page_chosen,
                    tab,
                }));
            }
            return;
        }
        if let Some(copy) = ROWS.copy(tag) {
            if let Some((at, _)) = self.row_of(copy) {
                self.row = at;
                self.step(at, false, true, vm, out);
            }
            return;
        }
        match tag {
            "BTN_APPLY" => {
                if let Some(choice) = self.staged_at(vm).and_then(|at| vm.displays.get(at)) {
                    out.extend([
                        Intent::Setting("display.size".into(), choice.size.clone()),
                        Intent::Setting("display.mode".into(), choice.mode.clone()),
                    ]);
                }
                self.staged = None;
            }
            "BTN_DEFAULT" => {
                out.push(Intent::Setting("reset".into(), self.defaults().into()));
                if self.tab == 0 {
                    self.staged = None;
                }
            }
            "BTN_VIEW" => {
                let page = match self.view {
                    View::Datapad => true,
                    View::PageInPlay if self.docks => false,
                    View::PageInPlay | View::PageFromMenu => return,
                };
                self.refocus = "BTN_VIEW";
                self.refocus_row = self.focus.is_some();
                self.page_chosen = page;
                out.push(Intent::Remember(Remembered {
                    screen: GRAPHICS,
                    page,
                    tab: self.tab,
                }));
                if page {
                    self.view = View::PageInPlay;
                } else {
                    // The page stays this frame, so the stack keeps it to
                    // fade out over the datapad as it arrives.
                    self.start(Move::Arrive { from_page: true });
                }
            }
            BACK => self.back_to_menu(out),
            "BTN_QUIT" if self.view == View::Datapad => self.start(Move::ToPlay),
            _ => {}
        }
    }

    fn back(&mut self, out: &mut Vec<Intent>) {
        self.back_to_menu(out);
    }

    fn advance(&mut self, dt: f32, out: &mut Vec<Intent>) {
        if let Some((by, next, true)) = &mut self.held_bar {
            let mut steps = 0;
            *next -= dt;
            while *next <= 0.0 {
                steps += 1;
                *next += crate::screen::ARROW_REPEAT;
            }
            if steps > 0 {
                let by = *by;
                self.scroll(by * steps);
            }
        }
        let Some((kind, t)) = &mut self.moving else {
            return;
        };
        *t += dt;
        if *t < kind.length() {
            return;
        }
        match kind {
            Move::Arrive { .. } => {}
            Move::ToMenu => out.push(Intent::Close),
            Move::ToPlay => out.push(Intent::CloseAll),
        }
        self.moving = None;
    }

    fn motion(&self) -> Option<Motion> {
        self.moving.map(|(kind, t)| crate::motion::at(kind, t))
    }

    /// The pointer on a row's arrows steps it back or on, and on its slider
    /// moves the slider to it and drags it while the button is held. The
    /// wheel over the rows scrolls them, and a press on the scroll bar's
    /// arrows does too.
    fn pointer(&mut self, pointer: Pointer<'_>, vm: &ViewModel, out: &mut Vec<Intent>) {
        self.took_click = false;
        if !pointer.held {
            self.dragging = None;
            self.held_bar = None;
        }
        let Some([x, y]) = pointer.at else {
            if let Some((_, _, over)) = &mut self.held_bar {
                *over = false;
            }
            return;
        };
        let inside = |rect: &Rect| {
            x >= rect.left as f32
                && x <= (rect.left + rect.width) as f32
                && y >= rect.top as f32
                && y <= (rect.top + rect.height) as f32
        };
        if pointer.notches != 0.0 && inside(&self.places.rows) {
            self.scroll(-pointer.notches.signum() as i32 * pointer.notches.abs().ceil() as i32);
        }
        let share = |rect: &Rect| (x - rect.left as f32) / rect.width.max(1) as f32;
        if let Some(copy) = self.dragging {
            if pointer.moved
                && let (Some(rect), Some((at, _))) =
                    (self.places.sliders.get(copy), self.row_of(copy))
            {
                self.slide_to(at, share(rect), vm, out);
            }
            return;
        }
        if !pointer.press {
            if let Some((by, _, over)) = &mut self.held_bar {
                *over = self.places.bar.is_some_and(|bar| {
                    let half = bar.top as f32 + bar.height as f32 / 2.0;
                    inside(&bar) && ((y < half) == (*by < 0))
                });
            }
            return;
        }
        if let Some(bar) = self.places.bar.filter(|bar| inside(bar)) {
            let half = bar.top as f32 + bar.height as f32 / 2.0;
            let by = if y < half { -1 } else { 1 };
            self.scroll(by);
            self.held_bar = pointer
                .held
                .then_some((by, crate::screen::ARROW_FIRST_REPEAT, true));
            self.took_click = true;
            return;
        }
        for copy in 0..self.shown.min(COPIES) {
            let Some((at, row)) = self.row_of(copy) else {
                continue;
            };
            let slider = matches!(row.kind, Kind::Slide(..));
            let arrow = if self.places.minus.get(copy).is_some_and(inside) {
                Some(true)
            } else if self.places.plus.get(copy).is_some_and(inside) {
                Some(false)
            } else {
                None
            };
            if let Some(back) = arrow {
                self.row = at;
                if self.step(at, back, false, vm, out) {
                    out.push(Intent::Sound(GuiSound::Clicked));
                }
                self.took_click = true;
                return;
            }
            if slider && let Some(rect) = self.places.sliders.get(copy).filter(|rect| inside(rect))
            {
                self.row = at;
                self.slide_to(at, share(rect), vm, out);
                self.dragging = Some(copy);
                self.took_click = true;
                return;
            }
        }
    }

    fn clicked(&mut self, _vm: &ViewModel, _out: &mut Vec<Intent>) -> bool {
        std::mem::take(&mut self.took_click)
    }

    fn focused(&mut self, tag: &str, _vm: &ViewModel) {
        self.focus = ROWS.copy(tag);
        if let Some((at, _)) = self.focus.and_then(|copy| self.row_of(copy)) {
            self.row = at;
        }
    }

    /// Left and Right step the focused row back and on. Down on the last
    /// row shown, and Up on the first, scroll the rows while there are more
    /// that way. The bumpers change the tab (`tabs`).
    fn key(&mut self, key: Key, vm: &ViewModel, out: &mut Vec<Intent>) -> bool {
        let Some(copy) = self.focus else {
            return false;
        };
        let Some((at, _)) = self.row_of(copy) else {
            return false;
        };
        match key {
            Key::Left | Key::Right => {
                self.row = at;
                if self.step(at, key == Key::Left, false, vm, out) {
                    out.push(Intent::Sound(GuiSound::Clicked));
                }
                true
            }
            Key::Down if copy + 1 == self.shown && at + 1 < self.rows().len() => {
                self.scroll(1);
                self.row = at + 1;
                out.push(Intent::Sound(GuiSound::Entered));
                true
            }
            Key::Up if copy == 0 && self.first > 0 => {
                self.scroll(-1);
                self.row = at - 1;
                out.push(Intent::Sound(GuiSound::Entered));
                true
            }
            _ => false,
        }
    }

    /// The rows laid out for the size the words are drawn at. A row is as
    /// tall as its words and the room around them, and never shorter than
    /// the layout's. The column of values is as wide as the widest value
    /// with its arrows, and never narrower than the layout's. A name too
    /// long for what is left of the row wraps onto a second line, and every
    /// row is then two lines tall. As many rows as fit in the box are
    /// shown, and the rest scroll, with the box's scroll bar beside them.
    fn fit_drawn(&mut self, gui: &mut Gui, textures: &mut dyn Textures, source: Source) {
        fit_tabs(gui, textures, source, self.view);
        let find = |gui: &Gui, tag: &str| gui.find(tag).map(|control| control.extent);
        let (Some(row), Some(name), Some(sub), Some(minus), Some(value), Some(plus), Some(slider)) = (
            find(gui, "BTN_ROW0"),
            find(gui, "LBL_NAME0"),
            find(gui, "LBL_SUB0"),
            find(gui, "LBL_DEC0"),
            find(gui, "LBL_VAL0"),
            find(gui, "LBL_INC0"),
            find(gui, "SLI_ROW0"),
        ) else {
            return;
        };
        let step = find(gui, "BTN_ROW1").map_or(row.height + 2, |next| next.top - row.top);
        let Some(boxed) = find(gui, ROW_BOX) else {
            return;
        };
        let font_of = |gui: &Gui, tag: &str| {
            gui.find(tag)
                .and_then(|control| control.text.as_ref())
                .map_or_else(String::new, |text| text.font.clone())
        };
        let Some((_, names)) = textures.font(source, &font_of(gui, "LBL_NAME0")) else {
            return;
        };
        let Some((_, values)) = textures.font(source, &font_of(gui, "LBL_VAL0")) else {
            return;
        };
        let pitch = names.line_height().max(values.line_height());
        let every: Vec<&Row> = (0..TABS.len())
            .flat_map(|tab| rows_of(tab, self.rays.0))
            .collect();
        let widest_value = every
            .iter()
            .flat_map(|row| every_value(row))
            .map(|words| values.measure(words.as_bytes()))
            .fold(0.0_f32, f32::max);
        self.widths = every
            .iter()
            .filter(|row| matches!(row.kind, Kind::Slide(..)))
            .flat_map(|row| every_value(row))
            .map(|words| {
                let width = values.measure(words.as_bytes());
                (words, width)
            })
            .collect();
        // The rows scroll when the longest tab has more rows than fit at
        // the layout's height, and then leave room for the scroll bar.
        let most = (0..TABS.len())
            .map(|tab| rows_of(tab, self.rays.0).len())
            .max()
            .unwrap_or(0);
        let bar_width = gui
            .find(ROW_BOX)
            .and_then(|boxed| boxed.scrollbar.as_ref())
            .map_or(0, |bar| bar.extent.width);
        let right = (plus.left + plus.width) as f32;
        // The row's frame reaches past its plus arrow by as much as the
        // layout has it.
        let margin = (row.left + row.width - (plus.left + plus.width)).max(0);
        let arrow = minus.width as f32;
        let names_of: Vec<(String, f32)> = every
            .iter()
            .map(|row| {
                let indent = if row.sub {
                    (sub.left - name.left) as f32
                } else {
                    0.0
                };
                (format!("{} {}", row.name, strings::LOCKED), indent)
            })
            .collect();
        // How many words are wider than a width, and so broken inside a
        // part between hyphens, and how many lines the words take in it.
        let lines = |font: &asset_odyssey::font::Font, words: &str, width: f32| {
            let broken = words
                .split(' ')
                .flat_map(|word| word.split_inclusive('-'))
                .filter(|part| font.measure(part.as_bytes()) > width)
                .count();
            (
                broken,
                crate::paint::wrap(font, words.as_bytes(), width).len(),
            )
        };
        // The values need no look, as the column is never narrower than
        // the widest of them.
        let most_lines = |column: f32, reserve: f32| {
            let room = right - reserve - 2.0 * arrow - 3.0 * GAP - column - name.left as f32;
            names_of
                .iter()
                .map(|(words, indent)| lines(&names, words, room - indent))
                .fold((0, 1), |(broken, most), (more, lines)| {
                    (broken + more, most.max(lines))
                })
        };
        // The column of values keeps the width the layout gives it, or
        // widens to the widest value, when the names still fit beside it.
        // Otherwise it takes the width that breaks the fewest words, then
        // needs the fewest lines in each row, as near to that width as it
        // can. It is never narrower than the widest value, so every value
        // stays on one line. Every line a row needs shows. A wider column
        // never breaks fewer words or needs fewer lines, so the widths that
        // do as well as the narrowest end where a halving search finds.
        let preferred = (value.width as f32).max(widest_value + 2.0 * GAP);
        let choose = |reserve: f32| {
            let span = right - reserve - 2.0 * arrow - 3.0 * GAP - name.left as f32;
            let narrowest = (2.0 * GAP + arrow).max((widest_value + 2.0 * GAP).min(span - 1.0));
            if narrowest >= span {
                return (0, 2, preferred.min(span / 2.0));
            }
            let fewest = most_lines(narrowest, reserve);
            let (mut good, mut bad) = (narrowest, span);
            while bad - good > 1.0 {
                let middle = ((good + bad) / 2.0).floor();
                if most_lines(middle, reserve) == fewest {
                    good = middle;
                } else {
                    bad = middle;
                }
            }
            let column = preferred.clamp(narrowest, good);
            (fewest.0, fewest.1, column)
        };
        // The rows' box takes width from the description's box beside it
        // while a word of the rows would break. That box keeps half its
        // width, and room for the longest word of the descriptions beside
        // its scroll bar.
        let beside = find(gui, DESCRIPTION).filter(|desc| desc.left >= boxed.left + boxed.width);
        let described = gui.find(DESCRIPTION).and_then(|desc| {
            let text = desc
                .proto
                .as_ref()
                .map_or(desc.text.as_ref(), |proto| proto.text.as_ref());
            let font = textures.font(source, &text?.font)?.1;
            let bar = desc.scrollbar.as_ref().map_or(0, |bar| bar.extent.width);
            let longest = every
                .iter()
                .flat_map(|row| row.help.split([' ', '\n']))
                .map(|word| font.measure(word.as_bytes()))
                .fold(0.0_f32, f32::max);
            Some(longest + bar as f32 + 4.0 * GAP)
        });
        let spare = beside.map_or(0.0, |desc| {
            let width = desc.width as f32;
            (width / 2.0)
                .min(width - described.unwrap_or(width / 2.0))
                .max(0.0)
        });
        let with_bar = if bar_width > 0 {
            bar_width as f32 + GAP
        } else {
            0.0
        };
        let mut widen = 0.0;
        let mut fewest = choose(with_bar).0;
        let mut wider = 0.0;
        while fewest > 0 && wider < spare {
            wider = (wider + 8.0_f32).min(spare);
            let broken = choose(with_bar - wider).0;
            if broken < fewest {
                (fewest, widen) = (broken, wider);
            }
        }
        let fit = |reserve: f32| (right - reserve + widen, 0.0);
        let layout_for = |reserve: f32| {
            let (_, lines, column) = choose(reserve - widen);
            let height = (row.height as f32)
                .max(lines as f32 * pitch + 2.0 * PAD)
                .ceil() as i32;
            let step = step.max(height + (step - row.height).max(1));
            let room_down = (boxed.top + boxed.height) - row.top - (row.top - boxed.top).max(0);
            let shown = ((room_down + step - height) / step).max(1) as usize;
            (height, step, shown, column)
        };
        let (mut height, mut step, mut shown, mut column) = layout_for(0.0);
        let mut reserve = 0.0;
        if most > shown && bar_width > 0 {
            reserve = bar_width as f32 + GAP;
            (height, step, shown, column) = layout_for(reserve);
        }
        let shown = shown.min(COPIES);
        let (right, _): (f32, f32) = fit(reserve);
        let plus_left = right - arrow;
        let value_left = plus_left - GAP - column;
        let minus_left = value_left - GAP - arrow;
        let slider_width =
            (slider.width as f32).min(column - 2.0 * (slider.left - value.left) as f32);
        let slider_left = value_left + (column - slider_width) / 2.0;
        let round = |at: f32| at.round() as i32;
        let widen = round(widen);
        if widen > 0 {
            if let Some(control) = crate::layout_files::find_mut(&mut gui.controls, ROW_BOX) {
                control.extent.width += widen;
            }
            if let Some(control) = crate::layout_files::find_mut(&mut gui.controls, DESCRIPTION) {
                control.extent.left += widen;
                control.extent.width -= widen;
                if let Some(proto) = control.proto.as_deref_mut() {
                    proto.extent.left += widen;
                    proto.extent.width -= widen;
                }
            }
        }
        let mut places = Places {
            rows: Rect {
                width: boxed.width + widen,
                ..boxed
            },
            ..Places::default()
        };
        // The squares take the top of the slider's height, over its ticks
        // (`components::slider`). They and the value over them are centred
        // on the row, as the arrows and the name are, and the ticks hang
        // below that line.
        let squares = (slider.height as f32 * 0.8).round() as i32;
        for copy in 0..COPIES {
            let top = row.top + copy as i32 * step;
            let middle = |tall: i32| top + (height - tall) / 2;
            let mut place = |tag: &str, left: i32, top: i32, width: i32, tall: i32| {
                if let Some(control) = crate::layout_files::find_mut(&mut gui.controls, tag) {
                    control.extent = Rect {
                        left,
                        top,
                        width,
                        height: tall,
                    };
                }
            };
            place(
                ROWS.tag(copy),
                row.left,
                top,
                round(right) + margin - row.left,
                height,
            );
            place(
                NAMES.tag(copy),
                name.left,
                top,
                round(minus_left - GAP) - name.left,
                height,
            );
            place(
                SUBS.tag(copy),
                sub.left,
                top,
                round(minus_left - GAP) - sub.left,
                height,
            );
            place(
                MINUS.tag(copy),
                round(minus_left),
                middle(minus.height),
                minus.width,
                minus.height,
            );
            place(
                PLUS.tag(copy),
                round(plus_left),
                middle(plus.height),
                plus.width,
                plus.height,
            );
            place(
                VALUES.tag(copy),
                round(value_left),
                top,
                round(column),
                height,
            );
            place(
                SLID.tag(copy),
                round(value_left),
                middle(squares),
                round(column),
                squares,
            );
            place(
                SLIDERS.tag(copy),
                round(slider_left),
                middle(squares),
                round(slider_width),
                slider.height,
            );
            places.minus.push(Rect {
                left: round(minus_left) + (minus.width - ARROW_REACH) / 2,
                top,
                width: ARROW_REACH,
                height,
            });
            places.plus.push(Rect {
                left: round(plus_left) + (plus.width - ARROW_REACH) / 2,
                top,
                width: ARROW_REACH,
                height,
            });
            places.sliders.push(Rect {
                left: round(slider_left),
                top,
                width: round(slider_width),
                height,
            });
        }
        // The scroll bar takes the room the rows gave up, and ends where
        // their frames end without it.
        if let Some(bar) = crate::layout_files::find_mut(&mut gui.controls, ROW_BOX)
            .and_then(|boxed| boxed.scrollbar.as_deref_mut())
        {
            bar.extent.left = round(right) + margin + round(GAP);
            bar.extent.top = row.top;
            bar.extent.height = shown as i32 * step - (step - height);
            places.bar = (reserve > 0.0).then_some(bar.extent);
        }
        self.desc_room = Under::default();
        if let Some(desc) =
            find(gui, DESCRIPTION).filter(|desc| desc.top >= boxed.top + boxed.height)
        {
            let pixel = textures.sizing().pixel;
            let room = fit_under(
                gui,
                boxed,
                desc,
                row,
                name.left,
                (shown, step, height),
                pixel,
            );
            places.rows.height = room.rows;
            self.desc_room = room;
        }
        self.shown = shown;
        self.places = places;
        self.scroll(0);
        if std::mem::take(&mut self.refocus_row) {
            self.first = (self.first.min(self.row)).max((self.row + 1).saturating_sub(shown));
            self.refocus = ROWS.tag(self.row - self.first);
        }
        fit_buttons(gui, textures, source, self.view);
        fit_view_button(gui, textures, source);
    }

    fn takes_focus(&self, tag: &str, _vm: &ViewModel) -> bool {
        ROWS.copy(tag).is_some()
            || TABS.iter().any(|(tab, ..)| *tab == tag)
            || matches!(
                tag,
                BACK | "BTN_DEFAULT" | "BTN_APPLY" | "BTN_VIEW" | "BTN_QUIT"
            )
    }

    fn first_focus(&self) -> Option<&str> {
        Some(self.refocus)
    }

    /// The pad's Menu quits to play from the datapad. The page names no
    /// button for it, so Menu goes back there as B does, and the hint bar
    /// shows Back once.
    fn accept(&self) -> Option<&str> {
        match self.view {
            View::Datapad => Some("BTN_QUIT"),
            View::PageInPlay | View::PageFromMenu => None,
        }
    }

    fn back_button(&self) -> Option<&str> {
        Some(BACK)
    }

    /// The pad's X presses Fullscreen or View in Game.
    fn pad_x(&self) -> Option<&str> {
        Some("BTN_VIEW")
    }

    fn second(&self) -> Option<&str> {
        Some("BTN_DEFAULT")
    }

    fn tabs(&self) -> Vec<&'static str> {
        TABS.iter().map(|(tab, ..)| *tab).collect()
    }

    fn scrolls(&self) -> Option<&str> {
        Some(DESCRIPTION)
    }
}
