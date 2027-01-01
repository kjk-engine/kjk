//! Character creation, one screen whose layout follows its step:
//!
//! - class (`classsel`): six buttons, male scoundrel, scout, soldier, then
//!   female soldier, scout, scoundrel; the focused one's gender and class
//!   and its description shown; choosing one takes its recommended scores
//!   and the portrait its tile shows. Each tile shows a random player
//!   portrait of its sex, and no two tiles show the same one while the sex
//!   has enough. The focused tile grows 10 layout pixels on every side in
//!   0.25 seconds while the others shrink back, as in KOTOR 2;
//! - quick or custom (`qorcpnl` over `maincg`), each described when
//!   focused; quick takes the class's scores and recommended skills;
//! - the path (`quickpnl`: portrait, name, play; `custpnl`: portrait,
//!   abilities, skills, feats, name, play over `maincg`): only the next
//!   step is open; Back undoes the last step done, Cancel all of them;
//! - the pickers, each accepted (the path moves on) or backed out of (what
//!   it changed undone): portrait (`portcust`, cycling the sex's
//!   portraits), abilities (`abchrgen`, the rulebook's creation points
//!   and score range, a raise costing the score's modifier within
//!   `RAISE_COST`, as the host checks them), skills
//!   (`skchrgen`, `rules::skill_points`, class skill costs 1 a rank up to 4, another 2 up to 2; recommended:
//!   the class's skills in its order, each as high as the points go),
//!   feats (`ftchrgen`: the class's first level's picks, listed as KOTOR's
//!   feat chart, a chain a row (`sim::levels::Classes::chart`), each feat
//!   had, picked, open to pick or not; the chosen one named over its
//!   description; Add picks or drops it, Recommended takes the first it
//!   may, recommended first), name (`name`;
//!   Random draws one from the letter tables, `fmt_odyssey::ltr`);
//! - `maincg` shows the class, name, portrait, the character in 3D
//!   (`MODEL_LBL`), and once scores are set vitality, defence, scores and
//!   saves; the portrait picker shows its head in 3D (`LBL_HEAD`).
//!
//! Play starts the game this creation was opened for (`chargen:solo`,
//! `chargen:host:<seats>:<port>`, the campaign's key after it when the menu
//! picked one: `chargen:solo:tsl`) as the character made.
//!
//! Level-up (`levelup`, a script's `ShowLevelUpGUI`) is the same screen
//! on the player's character, titled Level Up: `leveluppnl` over `maincg`,
//! abilities every fourth level (one point, a point a raise, past
//! creation's 18), skills (`rules::skill_points`; up to the level and 3 ranks, half for
//! another class's), feats and powers (`pwrlvlup`) as the level offers
//! them (hidden when it offers none), one needing another pick of the
//! level open once that pick is made; nothing goes below what the
//! character has, its own scores and ranks without what items and effects
//! add. Back from the first step and Finish close it. Accept on the feat
//! or power page keeps it open with the game's message while a pick is
//! left and the level still offers something to pick (`picks_owed`), as
//! both games' pages do. A pick with nothing left to take is dropped.

use fmt_odyssey::gui::{Control, Gui};
use rules::progression::creation::{HIGHEST, LOWEST, POINTS, RAISE_COST};

use crate::edit::EditBox;
use crate::input::Key;
use crate::intent::{CharacterDesc, GameAction, Intent, LobbyIntent, SessionIntent};
use crate::keyboard::{Keyboard, Pressed, ShapedFor};
use crate::paint::{Cell, CellLook, ControlState, Look};
use crate::screen::{Grow, Screen, ScreenId, grown_extent};
use crate::screens::tab::{enabled, hidden, image, shown, signed, skin_line, text, told};
use crate::vm::{CharacterView, ClassView, Entry, PicksView, SceneView, ViewModel};

/// "You have gained new feats. You must use "Add Feat" to select your new
/// feats before continuing." KOTOR's line, and KOTOR 2's.
const K1_NEW_FEATS: u32 = 48215;
const TSL_NEW_FEATS: u32 = 48730;
/// "You have gained new powers. You must ... select your new powers before
/// continuing." KOTOR's line, and KOTOR 2's.
const K1_NEW_POWERS: u32 = 48210;
const TSL_NEW_POWERS: u32 = 125861;

/// A class button: its tag, female, its `classes.2da` row, its tagline (a
/// strref).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Offer {
    pub button: &'static str,
    pub female: bool,
    pub row: u8,
    pub tagline: u32,
}

const fn offer(button: &'static str, female: bool, (row, tagline): (u8, u32)) -> Offer {
    Offer {
        button,
        female,
        row,
        tagline,
    }
}

/// The classes character creation offers, by game. The executable picks
/// them and their taglines (`classes.2da` `playerclass` is set on every
/// TSL row; no table or layout names a tagline), as reone
/// and xoreos do: the men's three, then the women's mirrored.
/// K1 Scoundrel, Scout, Soldier; TSL Consular, Sentinel, Guardian.
pub const K1_OFFER: [Offer; 6] = {
    let (scoundrel, scout, soldier) = ((2, 32109), (1, 32110), (0, 32111));
    [
        offer("BTN_SEL1", false, scoundrel),
        offer("BTN_SEL2", false, scout),
        offer("BTN_SEL3", false, soldier),
        offer("BTN_SEL4", true, soldier),
        offer("BTN_SEL5", true, scout),
        offer("BTN_SEL6", true, scoundrel),
    ]
};
pub const TSL_OFFER: [Offer; 6] = {
    let (consular, sentinel, guardian) = ((4, 48031), (5, 48032), (3, 48033));
    [
        offer("BTN_SEL1", false, consular),
        offer("BTN_SEL2", false, sentinel),
        offer("BTN_SEL3", false, guardian),
        offer("BTN_SEL4", true, guardian),
        offer("BTN_SEL5", true, sentinel),
        offer("BTN_SEL6", true, consular),
    ]
};

/// The offer of `game`'s character creation.
pub fn offer_of(game: vfs::Game) -> &'static [Offer] {
    match game {
        vfs::Game::Kotor2 => &TSL_OFFER,
        _ => &K1_OFFER,
    }
}

/// Class selection's tiles, in the offer's order: each one's button and
/// the 3D view inside it.
const TILES: [(&str, &str); 6] = [
    ("BTN_SEL1", "3D_MODEL1"),
    ("BTN_SEL2", "3D_MODEL2"),
    ("BTN_SEL3", "3D_MODEL3"),
    ("BTN_SEL4", "3D_MODEL4"),
    ("BTN_SEL5", "3D_MODEL5"),
    ("BTN_SEL6", "3D_MODEL6"),
];
/// How far a class tile grows on every side while its button has the
/// focus (layout pixels), and how long the whole change takes (seconds).
/// KOTOR 2's executable moves a tile's top between 167 and 157 at a steady
/// rate, and its left, width and height with it, so the tile grows about
/// its centre.
const TILE_GROWTH: f32 = 10.0;
const TILE_TIME: f32 = 0.25;
/// A tile's timer while the tile is at rest.
const TILE_IDLE: f32 = -1.0;
/// How far each tile has grown as the screen opens: the first one fully,
/// as KOTOR 2's layout lays it out, because the focus starts on it.
const TILES_AT_OPEN: [f32; 6] = [TILE_GROWTH, 0.0, 0.0, 0.0, 0.0, 0.0];

/// One frame of a class tile, as KOTOR 2's executable moves it: how far it
/// has grown (whole layout pixels) and its timer, after `dt` seconds with
/// or without the focus (`focused`).
///
/// A tile at its size for the focus (fully grown, or not grown at all)
/// rests, and its timer is idle. A tile away from that size with an idle
/// timer starts its timer and does not move this frame. The timer starts
/// at the share of the full change still to go, times 0.25 seconds.
/// Otherwise the timer runs down by `dt`. A focused tile has then grown 40
/// pixels a second for the time the timer has run since 0.25 seconds, cut
/// to whole pixels. A tile without the focus has shrunk the same amount
/// from fully grown. When the timer reaches 0, or the tile reaches its
/// size, the tile stands at its size and the timer is idle.
///
/// The timer does not start again when the focus moves. So a tile that
/// loses the focus while it is still growing first jumps to the size it
/// would have if it had been shrinking from fully grown all along, and then
/// shrinks. A tile that gets the focus back while it is shrinking jumps the
/// same way.
fn tile_step((grown, timer): (f32, f32), focused: bool, dt: f32) -> (f32, f32) {
    let size = if focused { TILE_GROWTH } else { 0.0 };
    if grown == size {
        return (grown, TILE_IDLE);
    }
    if timer == TILE_IDLE {
        let to_go = (size - grown).abs();
        return (grown, to_go / TILE_GROWTH * TILE_TIME);
    }
    let timer = timer - dt;
    let moved = if timer > 0.0 {
        ((TILE_TIME - timer) * (1.0 / TILE_TIME) * TILE_GROWTH).trunc()
    } else {
        TILE_GROWTH
    };
    let grown = if focused { moved } else { TILE_GROWTH - moved };
    if (focused && grown >= TILE_GROWTH) || (!focused && grown <= 0.0) {
        return (size, TILE_IDLE);
    }
    (grown, timer)
}

/// Quick and custom's descriptions: the same strrefs in both games' talk
/// tables, each in its own words (the layout's `LB_DESC` names none).
const PATH_TEXT: [u32; 2] = [241, 242];
/// The abilities' tag prefixes and descriptions, strength to charisma (the
/// same strrefs in both games' talk tables).
const ABILITIES: [(&str, u32); 6] = [
    ("STR", 222),
    ("DEX", 223),
    ("CON", 224),
    ("INT", 226),
    ("WIS", 225),
    ("CHA", 227),
];
/// The skills' tags (rank, buttons), by `skills.2da` row.
const SKILLS: [(&str, &str); 8] = [
    ("COMPUTER_USE", "COM"),
    ("DEMOLITIONS", "DEM"),
    ("STEALTH", "STE"),
    ("AWARENESS", "AWA"),
    ("PERSUADE", "PER"),
    ("REPAIR", "REP"),
    ("SECURITY", "SEC"),
    ("TREAT_INJURY", "TRE"),
];
/// The path panels' step buttons, first to last.
const STEP_BUTTONS: [&str; 6] = [
    "BTN_STEPNAME1",
    "BTN_STEPNAME2",
    "BTN_STEPNAME3",
    "BTN_STEPNAME4",
    "BTN_STEPNAME5",
    "BTN_STEPNAME6",
];
/// An offer: what may be picked, how many, those picked.
type PickList<'a> = (&'a [(u16, Entry)], u8, &'a [u16]);
/// The ability points a level up gives to spend, on a level that raises
/// an ability.
const LEVEL_POINTS: u8 = 1;
/// "Level Up", the pickers' title levelling up (the same strref in both
/// games' talk tables).
const LEVEL_UP_TITLE: u32 = 1071;
const NAME_LONGEST: usize = 18;
/// The most letters Random gives a first or last name.
const NAME_LETTERS: usize = 8;
const QUICK: [Step; 3] = [Step::Portrait, Step::Name, Step::Play];
/// Level-up's steps (`leveluppnl`): abilities only every fourth level;
/// feats and powers when the level offers some.
const LEVEL_UP: [Step; 5] = [
    Step::Abilities,
    Step::Skills,
    Step::Feats,
    Step::Powers,
    Step::Play,
];
const CUSTOM: [Step; 6] = [
    Step::Portrait,
    Step::Abilities,
    Step::Skills,
    Step::Feats,
    Step::Name,
    Step::Play,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Class,
    QuickOrCustom,
    Path,
    Portrait,
    Abilities,
    Skills,
    Feats,
    Powers,
    Name,
    Play,
}

/// What the steps chose, kept to undo a picker backed out of.
#[derive(Debug, Clone, Default)]
struct Choices {
    portrait: usize,
    abilities: [u8; 6],
    /// Ability points left.
    points: u8,
    skills: [u8; 8],
    name: EditBox,
    feats: Vec<u16>,
    powers: Vec<u16>,
}

/// What the description shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Described {
    Text(u32),
    Skill(usize),
}

/// The game started once the character is made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Then {
    Solo,
    Host {
        seats: u8,
        port: u16,
    },
    /// Parallel character creation inside the co-op lobby.
    Lobby,
    /// Mid-game drop-in character creation.
    MidGame,
    /// Not a new character: party member `who`, taking `level`.
    LevelUp {
        who: u32,
        level: u8,
    },
}

pub struct Chargen {
    then: Then,
    /// The campaign the new game starts (none: K1's).
    campaign: Option<vfs::Game>,
    step: Step,
    quick: bool,
    /// Path steps done.
    done: usize,
    female: bool,
    class: u8,
    /// Pending K1 Jedi or TSL Prestige class choices `(class_row, name)` while
    /// levelling up (`LevelUpView::pending_tier > 0`).
    multiclass: Vec<(u8, Vec<u8>)>,
    choices: Choices,
    kept: Choices,
    /// The description shown: the focused control's.
    described: Option<Described>,
    /// The scores and ranks it cannot go below.
    floor: ([u8; 6], [u8; 8]),
    /// The portrait it has, levelling up.
    portrait_fixed: Option<String>,
    /// Levelling up: the level offers no feats, no powers.
    offers_none: (bool, bool),
    /// The row chosen in the feats' or powers' list, and the feat chosen
    /// in a chart row.
    row: Option<usize>,
    cell: usize,
    /// The row and cell clicked (or entered): what Add acts on, outlined.
    /// `row` and `cell` are where the pointer or the cursor rests, read
    /// but not chosen.
    chosen: Option<(usize, usize)>,
    /// Random's draws so far (a name a press).
    draws: u64,
    /// How far each class tile has grown now, in whole layout pixels from
    /// 0 to `TILE_GROWTH`, and each tile's timer (seconds left of its
    /// change, `TILE_IDLE` at rest), in `TILES`' order.
    tiles: [f32; 6],
    timers: [f32; 6],
    /// The tile whose button has the focus (`TILES`), if one has.
    lit: Option<usize>,
    /// The pad's keyboard under the name box (`keyboard`), while a pad
    /// plays (`pad`, as last told), and whom the name step's layout was
    /// last shaped for.
    keys: Keyboard,
    pad: bool,
    shaped: ShapedFor,
}

/// An ability score's modifier.
fn modifier(score: u8) -> i32 {
    (i32::from(score) - 10).div_euclid(2)
}

/// `row` dropped from `picked` if there, else added while fewer than
/// `most` are.
fn flip(picked: &mut Vec<u16>, row: u16, most: usize) {
    match picked.iter().position(|had| *had == row) {
        Some(at) => {
            picked.remove(at);
        }
        None if picked.len() < most => picked.push(row),
        None => {}
    }
}

/// What raising a score from `score` costs (lowering to it refunds).
fn cost(score: u8) -> u8 {
    let [least, most] = RAISE_COST;
    modifier(score).clamp(least, most) as u8
}

/// Whether a level offers no feats, and whether it offers no powers.
fn offers_none(picks: &PicksView) -> (bool, bool) {
    (
        picks.feat_count == 0 || picks.feats.is_empty(),
        picks.power_count == 0 || picks.powers.is_empty(),
    )
}

/// The class buttons `vm` offers (KOTOR's before it has said).
fn offered(vm: &ViewModel) -> &'static [Offer] {
    vm.chargen
        .as_ref()
        .map_or(&K1_OFFER, |chargen| chargen.offer)
}

fn offer_at(vm: &ViewModel, button: &str) -> Option<Offer> {
    offered(vm)
        .iter()
        .find(|offer| offer.button == button)
        .copied()
}

/// The player portraits of a sex, by texture.
fn portraits_of(vm: &ViewModel, female: bool) -> Vec<String> {
    vm.chargen.as_ref().map_or(Vec::new(), |chargen| {
        chargen
            .portraits
            .iter()
            .filter(|portrait| portrait.female == female)
            .map(|portrait| portrait.texture.clone())
            .collect()
    })
}

/// The next draw of splitmix64 from `state`.
fn splitmix(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

impl Chargen {
    /// For `solo`, or `host:<seats>:<port>`, each with the campaign's key
    /// after it when it names one (`solo:tsl`).
    pub fn new(then: &str) -> Option<Chargen> {
        let mut words: Vec<&str> = then.split(':').collect();
        let campaign = words.last().and_then(|key| vfs::Game::from_key(key));
        if campaign.is_some() {
            words.pop();
        }
        let then = match words[..] {
            ["solo"] => Then::Solo,
            ["host", seats, port] => Then::Host {
                seats: seats.parse().ok()?,
                port: port.parse().ok()?,
            },
            ["lobby"] => Then::Lobby,
            ["midgame"] => Then::MidGame,
            _ => return None,
        };
        Some(Chargen {
            then,
            campaign,
            step: Step::Class,
            quick: true,
            done: 0,
            female: false,
            class: 0,
            multiclass: Vec::new(),
            choices: Choices::default(),
            kept: Choices::default(),
            described: None,
            floor: ([LOWEST; 6], [0; 8]),
            portrait_fixed: None,
            offers_none: (false, false),
            row: None,
            cell: 0,
            chosen: None,
            draws: 0,
            tiles: TILES_AT_OPEN,
            timers: [TILE_IDLE; 6],
            lit: None,
            keys: Keyboard::default(),
            pad: false,
            shaped: ShapedFor::default(),
        })
    }

    /// The party member shown taking the level `vm.levelup` says, from its
    /// scores and ranks.
    pub fn level_up(vm: &ViewModel) -> Option<Chargen> {
        let up = vm.levelup.as_ref()?;
        let me = vm.character.clone().unwrap_or(CharacterView::default());
        let choices = Choices {
            abilities: up.abilities,
            points: LEVEL_POINTS,
            skills: up.skills,
            name: EditBox::with(&fmt_odyssey::code_page(&me.name), NAME_LONGEST),
            ..Choices::default()
        };
        let multiclass = if up.pending_tier > 0 && !up.multiclass_options.is_empty() {
            up.multiclass_options.clone()
        } else {
            Vec::new()
        };
        let mut chargen = Chargen {
            then: Then::LevelUp {
                who: up.who,
                level: up.level,
            },
            campaign: None,
            step: if multiclass.is_empty() {
                Step::Path
            } else {
                Step::Class
            },
            quick: false,
            done: 0,
            female: false,
            class: up.class,
            multiclass,
            kept: choices.clone(),
            choices,
            described: None,
            floor: (up.abilities, up.skills),
            portrait_fixed: me.portrait,
            offers_none: offers_none(&up.picks),
            row: None,
            cell: 0,
            chosen: None,
            draws: 0,
            tiles: TILES_AT_OPEN,
            timers: [TILE_IDLE; 6],
            lit: None,
            keys: Keyboard::default(),
            pad: false,
            shaped: ShapedFor::default(),
        };
        chargen.skip();
        Some(chargen)
    }

    fn levelling(&self) -> bool {
        matches!(self.then, Then::LevelUp { .. })
    }

    fn level(&self) -> u8 {
        match self.then {
            Then::LevelUp { level, .. } => level,
            _ => 1,
        }
    }

    /// Whether the path's step at `index` is left out.
    fn skipped(&self, index: usize) -> bool {
        match self.path().get(index) {
            Some(Step::Abilities) if self.levelling() => !self.level().is_multiple_of(4),
            Some(Step::Feats) => self.levelling() && self.offers_none.0,
            Some(Step::Powers) => self.levelling() && self.offers_none.1,
            _ => false,
        }
    }

    /// On past the steps left out.
    fn skip(&mut self) {
        while self.skipped(self.done) {
            self.done += 1;
        }
    }

    /// What raising a score from `score` costs here.
    fn raise_cost(&self, score: u8) -> u8 {
        if self.levelling() { 1 } else { cost(score) }
    }

    /// The class chosen; levelling, its class skills those of the level's
    /// picks (with the character's Class Skill feats).
    fn class(&self, vm: &ViewModel) -> ClassView {
        let mut class = vm
            .chargen
            .as_ref()
            .and_then(|chargen| chargen.classes.get(usize::from(self.class)))
            .cloned()
            .unwrap_or(ClassView::default());
        if let Some(up) = vm.levelup.as_ref().filter(|_| self.levelling()) {
            for (own, picked) in class.class_skills.iter_mut().zip(up.picks.class_skills) {
                *own |= picked;
            }
        }
        class
    }

    fn path(&self) -> &'static [Step] {
        match (self.levelling(), self.quick) {
            (true, _) => &LEVEL_UP,
            (false, true) => &QUICK,
            (false, false) => &CUSTOM,
        }
    }

    /// The portraits of the chosen sex.
    fn portraits(&self, vm: &ViewModel) -> Vec<String> {
        portraits_of(vm, self.female)
    }

    /// The portrait the class tile of button `button` shows, as an index
    /// into its sex's portraits (`portraits_of`). KOTOR 2's executable gives
    /// each tile a random player portrait of its sex and takes that portrait
    /// out of the draw, so no two tiles show the same one. Here the sex's
    /// portraits are shuffled with creation's seed, and the sex's tiles take
    /// them in turn, starting again from the first when the sex has fewer
    /// portraits than tiles.
    fn tile_portrait(vm: &ViewModel, button: &str) -> Option<usize> {
        let chargen = vm.chargen.as_ref()?;
        let offer = offer_at(vm, button)?;
        let nth = (chargen.offer.iter())
            .take_while(|other| other.button != button)
            .filter(|other| other.female == offer.female)
            .count();
        let count = portraits_of(vm, offer.female).len();
        let mut order: Vec<usize> = (0..count).collect();
        let mut state = chargen.seed ^ u64::from(offer.female);
        for at in (1..count).rev() {
            order.swap(at, (splitmix(&mut state) % (at as u64 + 1)) as usize);
        }
        order.get(nth % count.max(1)).copied()
    }

    fn portrait(&self, vm: &ViewModel) -> Option<String> {
        self.portrait_fixed
            .clone()
            .or_else(|| self.portraits(vm).get(self.choices.portrait).cloned())
    }

    /// The character being made as the 3D views show it: whole, or its
    /// head; none levelling up (its portrait is its body's).
    fn figure(&self, vm: &ViewModel, head: bool) -> Option<SceneView> {
        (!self.levelling()).then_some(())?;
        Some(SceneView::Made {
            portrait: self.portrait(vm)?,
            class: self.class,
            head,
        })
    }

    /// What this level may pick.
    fn picks(&self, vm: &ViewModel) -> PicksView {
        if self.levelling() {
            vm.levelup
                .as_ref()
                .map_or(PicksView::default(), |up| up.picks.clone())
        } else {
            self.class(vm).picks
        }
    }

    /// The feats' or the powers' offer: what may be picked, how many, and
    /// those picked.
    fn offer<'a>(&'a self, picks: &'a PicksView, powers: bool) -> PickList<'a> {
        if powers {
            (&picks.powers, picks.power_count, &self.choices.powers)
        } else {
            (&picks.feats, picks.feat_count, &self.choices.feats)
        }
    }

    /// The feat chart, or the power chart drawn as it (KOTOR's `pwrlvlup`):
    /// a chain a row.
    fn chart(picks: &PicksView, powers: bool) -> &[[Option<(u16, Entry)>; 3]] {
        if powers {
            &picks.power_chart
        } else {
            &picks.chart
        }
    }

    /// The feats or powers the level offers only once others of its picks
    /// are made, each with those it needs.
    fn needs(picks: &PicksView, powers: bool) -> &[(u16, Vec<u16>)] {
        if powers {
            &picks.power_needs
        } else {
            &picks.feat_needs
        }
    }

    /// Whether the level offers the feat or power `row` with `picked`
    /// picked: one that needs another pick of the level opens once that
    /// one is picked, as in both games' level-up screens.
    fn offered(picks: &PicksView, row: u16, powers: bool, picked: &[u16]) -> bool {
        let offered = if powers { &picks.powers } else { &picks.feats };
        offered.iter().any(|(at, _)| *at == row)
            && Chargen::needs(picks, powers)
                .iter()
                .filter(|(at, _)| *at == row)
                .all(|(_, needs)| needs.iter().all(|need| picked.contains(need)))
    }

    /// The feat or power chosen in the chart.
    fn chosen_pick(&self, picks: &PicksView, powers: bool) -> Option<(u16, Entry)> {
        let (row, cell) = self.chosen?;
        Chargen::chart(picks, powers).get(row)?.get(cell)?.clone()
    }

    /// The feat or power read: under the pointer, else the chosen one.
    fn read_pick(&self, picks: &PicksView, powers: bool) -> Option<(u16, Entry)> {
        let (row, cell) = self.row.map(|row| (row, self.cell)).or(self.chosen)?;
        Chargen::chart(picks, powers).get(row)?.get(cell)?.clone()
    }

    /// The chart: a chain a row, each feat or power as it stands.
    fn chart_rows(&self, vm: &ViewModel, powers: bool) -> ControlState {
        let picks = self.picks(vm);
        let (_, _, picked) = self.offer(&picks, powers);
        let known = if powers {
            &picks.known_powers
        } else {
            &picks.known
        };
        let look = |row: u16| {
            if known.contains(&row) {
                CellLook::Known
            } else if picked.contains(&row) {
                CellLook::Picked
            } else if Chargen::offered(&picks, row, powers, picked) {
                CellLook::Open
            } else {
                CellLook::Closed
            }
        };
        let rows = Chargen::chart(&picks, powers)
            .iter()
            .map(|chain| crate::paint::Row {
                cells: chain
                    .iter()
                    .flatten()
                    .map(|(row, entry)| Cell {
                        icon: entry.icon.clone(),
                        look: look(*row),
                    })
                    .collect(),
                ..crate::paint::Row::default()
            })
            .collect();
        ControlState {
            list: Some(crate::paint::ListView {
                rows,
                selected: self.chosen.map(|(row, _)| row),
                cell: self.chosen.map_or(0, |(_, cell)| cell),
                hover: self.row.map(|row| (row, self.cell)),
                ..crate::paint::ListView::default()
            }),
            ..ControlState::default()
        }
    }

    /// Whether Add may act on the chosen feat or power: it is picked (and
    /// may be dropped), or the level offers it.
    fn may_toggle(&self, vm: &ViewModel, powers: bool) -> bool {
        let picks = self.picks(vm);
        let (_, _, picked) = self.offer(&picks, powers);
        self.chosen_pick(&picks, powers).is_some_and(|(row, _)| {
            picked.contains(&row) || Chargen::offered(&picks, row, powers, picked)
        })
    }

    /// Add on the chosen feat or power: dropped if picked, else picked when
    /// the level offers it and picks are left. A pick dropped takes with it
    /// the picks that needed it (Force Whirlwind with Force Push).
    fn toggle(&mut self, vm: &ViewModel, powers: bool) {
        let picks = self.picks(vm);
        let Some((row, _)) = self.chosen_pick(&picks, powers) else {
            return;
        };
        let (_, count, picked) = self.offer(&picks, powers);
        let most = match Chargen::offered(&picks, row, powers, picked) {
            true => usize::from(count),
            false => 0,
        };
        let picked = if powers {
            &mut self.choices.powers
        } else {
            &mut self.choices.feats
        };
        flip(picked, row, most);
        let needs = Chargen::needs(&picks, powers);
        while let Some(at) = picked.iter().position(|had| {
            needs
                .iter()
                .any(|(at, needs)| at == had && needs.iter().any(|need| !picked.contains(need)))
        }) {
            picked.remove(at);
        }
    }

    /// Picks left to make.
    fn picks_left(&self, vm: &ViewModel, powers: bool) -> usize {
        let picks = self.picks(vm);
        let (_, count, picked) = self.offer(&picks, powers);
        usize::from(count).saturating_sub(picked.len())
    }

    /// Whether picks are left and the level still offers a feat or power
    /// to make one with. Both games then keep the feat or power page open
    /// on Accept and say why, so no pick is left unmade while one may be
    /// made. A pick with nothing left to take it on is dropped, as in both
    /// games: a character has no store of unspent feats or powers.
    fn picks_owed(&self, vm: &ViewModel, powers: bool) -> bool {
        let picks = self.picks(vm);
        let (offered, _, picked) = self.offer(&picks, powers);
        self.picks_left(vm, powers) > 0
            && offered.iter().any(|(row, _)| {
                !picked.contains(row) && Chargen::offered(&picks, *row, powers, picked)
            })
    }

    /// Accept on the feat or power page: the page moves on, or it stays
    /// open with the game's message while picks are owed.
    fn accept_picks(&mut self, vm: &ViewModel, powers: bool, out: &mut Vec<Intent>) {
        if !self.picks_owed(vm, powers) {
            self.accept();
            return;
        }
        let tsl = vm.session.campaign == Some(vfs::Game::Kotor2);
        let strref = match (powers, tsl) {
            (false, false) => K1_NEW_FEATS,
            (true, false) => K1_NEW_POWERS,
            (false, true) => TSL_NEW_FEATS,
            (true, true) => TSL_NEW_POWERS,
        };
        out.push(Intent::OpenFor("message_box", strref.to_string()));
    }

    /// The feat's or power's read name.
    fn pick_name(&self, vm: &ViewModel, powers: bool) -> ControlState {
        self.read_pick(&self.picks(vm), powers)
            .map_or(ControlState::default(), |(_, entry)| ControlState {
                text: Some(entry.name),
                ..ControlState::default()
            })
    }

    /// The feat's or power's read description.
    fn pick_text(&self, vm: &ViewModel, powers: bool) -> ControlState {
        let entry = self.read_pick(&self.picks(vm), powers);
        crate::screens::pages::description(
            entry
                .as_ref()
                .map_or(&[][..], |(_, entry)| &entry.description),
        )
    }

    /// Recommended: the first it may pick, as many as it may, each with the
    /// picks before it made.
    fn recommend_picks(&mut self, vm: &ViewModel, powers: bool) {
        let picks = self.picks(vm);
        let (offered, count, _) = self.offer(&picks, powers);
        let mut chosen = Vec::new();
        for (row, _) in offered {
            if chosen.len() < usize::from(count) && Chargen::offered(&picks, *row, powers, &chosen)
            {
                chosen.push(*row);
            }
        }
        if powers {
            self.choices.powers = chosen;
        } else {
            self.choices.feats = chosen;
        }
    }

    /// Random: a first name of the sex's table and a last name, eight
    /// letters at most each (reone's name entry), from the next draws of
    /// creation's seed.
    fn random_name(&mut self, vm: &ViewModel) {
        let Some((names, seed)) = vm
            .chargen
            .as_ref()
            .and_then(|chargen| Some((chargen.names.as_ref()?, chargen.seed)))
        else {
            return;
        };
        self.draws += 1;
        let mut state = seed ^ self.draws.wrapping_mul(0x9e37_79b9_7f4a_7c15);
        // A draw's top 24 bits, in [0, 1).
        let mut draw = || (splitmix(&mut state) >> 40) as f32 / (1u64 << 24) as f32;
        let first = if self.female {
            &names.female
        } else {
            &names.male
        };
        let name = format!(
            "{} {}",
            first.name(NAME_LETTERS, &mut draw),
            names.last.name(NAME_LETTERS, &mut draw)
        );
        self.choices.name = EditBox::with(&name, NAME_LONGEST);
    }

    /// Skill points to spend, and those spent.
    fn skill_points(&self, vm: &ViewModel) -> (i32, i32) {
        let class = self.class(vm);
        let int = modifier(self.choices.abilities[3]);
        let whole = vm
            .chargen
            .as_ref()
            .is_some_and(|chargen| chargen.whole_skill_points);
        let mut total = rules::skill_points(
            class.skill_points,
            int,
            whole,
            !self.levelling(),
            rules::progression::levels::K1_POINTS_DIVISOR,
            rules::progression::levels::LEAST_SKILL_POINTS,
            rules::progression::levels::FIRST_LEVEL_TIMES,
        );
        if let Some(up) = vm.levelup.as_ref().filter(|_| self.levelling()) {
            total += i32::from(up.unspent);
        }
        let spent = (0..SKILLS.len())
            .map(|skill| {
                let bought = self.choices.skills[skill].saturating_sub(self.floor.1[skill]);
                i32::from(bought) * self.skill_cost(&class, skill)
            })
            .sum();
        (total, spent)
    }

    fn skill_cost(&self, class: &ClassView, skill: usize) -> i32 {
        if class.class_skills[skill] { 1 } else { 2 }
    }

    /// The most ranks at this level: the level and 3, half that for
    /// another class's skill.
    fn skill_cap(&self, class: &ClassView, skill: usize) -> u8 {
        let most = self.level() + 3;
        if class.class_skills[skill] {
            most
        } else {
            most / 2
        }
    }

    fn can_lower_skill(&self, skill: usize) -> bool {
        self.choices.skills[skill] > self.floor.1[skill]
    }

    fn can_raise_skill(&self, vm: &ViewModel, skill: usize) -> bool {
        let class = self.class(vm);
        let (total, spent) = self.skill_points(vm);
        self.choices.skills[skill] < self.skill_cap(&class, skill)
            && spent + self.skill_cost(&class, skill) <= total
    }

    /// Creation's ceiling is not levelling's: a level's point may raise
    /// any score, however high.
    fn can_raise(&self, ability: usize) -> bool {
        let score = self.choices.abilities[ability];
        (self.levelling() || score < HIGHEST) && self.raise_cost(score) <= self.choices.points
    }

    fn can_lower(&self, ability: usize) -> bool {
        self.choices.abilities[ability] > self.floor.0[ability]
    }

    /// Scores, vitality, defence and saves are known (`maincg`).
    fn scored(&self) -> bool {
        match self.step {
            Step::Class | Step::QuickOrCustom => false,
            _ => self.quick || self.levelling() || self.done >= 2,
        }
    }

    /// The class of `offer` chosen, as its tile shows it: KOTOR 2's
    /// executable makes the character from the figure on the tile, so the
    /// tile's portrait is the character's.
    fn choose_class(&mut self, offer: Offer, vm: &ViewModel) {
        self.female = offer.female;
        self.class = offer.row;
        self.choices = Choices {
            abilities: self.class(vm).abilities,
            name: EditBox::new(NAME_LONGEST),
            portrait: Chargen::tile_portrait(vm, offer.button).unwrap_or(0),
            ..Choices::default()
        };
        self.step = Step::QuickOrCustom;
    }

    fn start_path(&mut self, quick: bool, vm: &ViewModel) {
        self.quick = quick;
        self.done = 0;
        let class = self.class(vm);
        self.choices.skills = [0; 8];
        if quick {
            self.choices.abilities = class.abilities;
            self.choices.points = 0;
            self.recommend(vm);
        } else {
            self.choices.abilities = [LOWEST; 6];
            self.choices.points = POINTS;
        }
        self.step = Step::Path;
    }

    fn open_step(&mut self, step: Step, vm: &ViewModel, out: &mut Vec<Intent>) {
        if step == Step::Play && self.levelling() {
            out.push(Intent::Game(self.level_taken()));
            out.push(Intent::Close);
            return;
        }
        if step == Step::Play {
            match self.then {
                Then::Lobby => {
                    out.push(Intent::Lobby(LobbyIntent::SubmitCharacter(
                        self.character_desc(vm),
                    )));
                    out.push(Intent::Close);
                }
                Then::MidGame => {
                    out.push(Intent::Game(GameAction::CreateCharacter(
                        self.character_desc(vm),
                    )));
                    out.push(Intent::Close);
                }
                _ => out.push(self.session(vm).map_or(Intent::Close, Intent::Session)),
            }
            return;
        }
        self.kept = self.choices.clone();
        self.described = None;
        // A chart opens on its first feat or power, as KOTOR's.
        self.row = matches!(step, Step::Feats | Step::Powers).then_some(0);
        self.cell = 0;
        self.chosen = None;
        self.step = step;
        // Both games put a random name in the box when the name step opens
        // and no name has been given yet. A name the player gave stays.
        // Back restores the empty name, so the next opening draws again.
        if step == Step::Name && self.choices.name.as_str().trim().is_empty() {
            self.random_name(vm);
        }
    }

    /// The class's recommended skills, each as high as the points go in
    /// turn. Levelling up, the ranks bought start over from the
    /// character's own ranks, and the level's class (a companion's own)
    /// recommends them.
    fn recommend(&mut self, vm: &ViewModel) {
        self.choices.skills = self.floor.1;
        for skill in self.class(vm).skill_order {
            while skill < SKILLS.len() && self.can_raise_skill(vm, skill) {
                self.choices.skills[skill] += 1;
            }
        }
    }

    /// The description's strref.
    fn description(&self, vm: &ViewModel) -> Option<u32> {
        match self.described? {
            Described::Text(strref) => Some(strref),
            Described::Skill(skill) => vm
                .chargen
                .as_ref()
                .and_then(|chargen| chargen.skill_text.get(skill).copied()),
        }
    }

    /// A picker accepted: the path moves on.
    fn accept(&mut self) {
        if self.step == Step::Abilities {
            self.choices.skills = self.floor.1;
        }
        self.done += 1;
        self.skip();
        self.step = Step::Path;
    }

    /// The level chosen: its class, the ability raised, the ranks added;
    /// the host checks it and picks the feats and powers the screen does
    /// not offer yet.
    fn level_taken(&self) -> GameAction {
        let (scores, ranks) = self.floor;
        let ability = (0..6).find(|&at| self.choices.abilities[at] > scores[at]);
        let who = match self.then {
            Then::LevelUp { who, .. } => who,
            _ => 0,
        };
        GameAction::LevelUp {
            who,
            class: self.class,
            ability: ability.map(|at| at as u8),
            skills: std::array::from_fn(|at| self.choices.skills[at].saturating_sub(ranks[at])),
            feats: self.choices.feats.clone(),
            powers: self.choices.powers.clone(),
        }
    }

    fn character_desc(&self, vm: &ViewModel) -> CharacterDesc {
        CharacterDesc {
            class: self.class,
            female: self.female,
            portrait: self.portrait(vm).unwrap_or(String::new()),
            abilities: self.choices.abilities,
            skills: self.choices.skills,
            name: self.choices.name.as_str().to_string(),
            feats: self.choices.feats.clone(),
            // The game gives the character its number as the new game
            // starts.
            id: None,
        }
    }

    /// The game to start as the character made; none levelling up.
    fn session(&self, vm: &ViewModel) -> Option<SessionIntent> {
        let character = Some(self.character_desc(vm));
        Some(match self.then {
            Then::Solo => SessionIntent::Solo {
                save: None,
                character,
                campaign: self.campaign,
            },
            Then::Host { seats, port } => SessionIntent::Host {
                save: None,
                seats,
                port,
                character,
                campaign: self.campaign,
            },
            Then::Lobby | Then::MidGame | Then::LevelUp { .. } => return None,
        })
    }

    fn back_out(&mut self, out: &mut Vec<Intent>) {
        match self.step {
            Step::Class => {
                if matches!(self.then, Then::Lobby) {
                    out.push(Intent::Lobby(LobbyIntent::Creating(false)));
                }
                out.push(Intent::Close);
            }
            Step::QuickOrCustom => self.step = Step::Class,
            Step::Path if self.levelling() => {
                match (0..self.done).rev().find(|index| !self.skipped(*index)) {
                    Some(index) => self.done = index,
                    None => out.push(Intent::Close),
                }
            }
            Step::Path if self.done > 0 => self.done -= 1,
            Step::Path => self.step = Step::QuickOrCustom,
            _ => {
                self.choices = self.kept.clone();
                self.step = Step::Path;
            }
        }
    }

    fn over_sheet(&self) -> bool {
        matches!(self.step, Step::QuickOrCustom | Step::Path | Step::Name)
    }

    /// `maincg`'s controls.
    fn sheet(&self, tag: &str, vm: &ViewModel) -> Option<ControlState> {
        let class = self.class(vm);
        let scores = self.choices.abilities;
        let scored = self.scored();
        if let Some(at) = ABILITIES
            .iter()
            .position(|(ability, _)| tag == format!("{ability}_AB_LBL"))
        {
            return Some(if scored { text(scores[at]) } else { hidden() });
        }
        let saves = [2, 1, 4].map(|ability| modifier(scores[ability]));
        let state = match tag {
            "PORTRAIT_LBL" => image(self.portrait(vm)),
            "MODEL_LBL" => ControlState {
                scene: self.figure(vm, false),
                ..ControlState::default()
            },
            "LBL_CLASS" => ControlState {
                text: Some(class.name.clone()),
                ..ControlState::default()
            },
            "LBL_NAME" => ControlState {
                text: Some(self.choices.name.text.clone()),
                ..ControlState::default()
            },
            "LBL_VIT" if scored => text(i32::from(class.hit_die) + modifier(scores[2])),
            "LBL_DEF" if scored => text(10 + modifier(scores[1])),
            "NEW_FORT_LBL" if scored => text(class.saves[0] + saves[0]),
            "NEW_REFL_LBL" if scored => text(class.saves[1] + saves[1]),
            "NEW_WILL_LBL" if scored => text(class.saves[2] + saves[2]),
            "LBL_VIT" | "LBL_DEF" | "NEW_FORT_LBL" | "NEW_REFL_LBL" | "NEW_WILL_LBL" => hidden(),
            "LBL_LEVEL_VAL" if self.levelling() => text(self.level()),
            "LBL_LEVEL_VAL" => hidden(),
            _ => return None,
        };
        Some(state)
    }

    fn class_state(&self, tag: &str, vm: &ViewModel) -> ControlState {
        if !self.multiclass.is_empty() {
            return match tag {
                "LBL_CLASS" => ControlState {
                    text: Some(self.class(vm).name),
                    ..ControlState::default()
                },
                "LBL_DESC" => told(self.description(vm)),
                tag if tag.starts_with("BTN_SEL") => {
                    let at = TILES.iter().position(|(button, _)| *button == tag);
                    match at.and_then(|i| self.multiclass.get(i)) {
                        Some((_, label)) => ControlState {
                            text: Some(label.clone()),
                            look: Look {
                                pulsing: at == self.lit,
                                ..Look::default()
                            },
                            ..ControlState::default()
                        },
                        None => crate::screens::tab::hidden(),
                    }
                }
                tag if tag.starts_with("3D_MODEL") => {
                    let at = TILES.iter().position(|(_, view)| *view == tag);
                    match at.and_then(|i| self.multiclass.get(i)) {
                        Some((row, _)) => ControlState {
                            scene: self
                                .portrait_fixed
                                .clone()
                                .map(|portrait| SceneView::Class {
                                    portrait,
                                    class: *row,
                                }),
                            ..ControlState::default()
                        },
                        None => crate::screens::tab::hidden(),
                    }
                }
                _ => ControlState::default(),
            };
        }
        match tag {
            "LBL_CLASS" => {
                let mut text = vm.chargen.as_ref().map_or(Vec::new(), |chargen| {
                    chargen.genders[usize::from(self.female)].clone()
                });
                text.push(b' ');
                text.extend(self.class(vm).name);
                ControlState {
                    text: Some(text),
                    ..ControlState::default()
                }
            }
            "LBL_DESC" => told(self.description(vm)),
            // KOTOR 2's executable pulses each class button's highlight
            // border, which only the focused button shows.
            tag if tag.starts_with("BTN_SEL") => ControlState {
                look: Look {
                    pulsing: self.lit.is_some_and(|at| TILES[at].0 == tag),
                    ..Look::default()
                },
                ..ControlState::default()
            },
            // Each class button's figure.
            tag if tag.starts_with("3D_MODEL") => {
                let button = tag.replace("3D_MODEL", "BTN_SEL");
                let scene = (|| {
                    let offer = offer_at(vm, &button)?;
                    let at = Chargen::tile_portrait(vm, &button)?;
                    Some(SceneView::Class {
                        portrait: portraits_of(vm, offer.female).get(at)?.clone(),
                        class: offer.row,
                    })
                })();
                ControlState {
                    scene,
                    ..ControlState::default()
                }
            }
            _ => ControlState::default(),
        }
    }

    fn path_state(&self, tag: &str) -> ControlState {
        let Some(number) = tag
            .strip_prefix("BTN_STEPNAME")
            .and_then(|number| number.parse::<usize>().ok())
        else {
            return ControlState::default();
        };
        ControlState {
            hidden: self.skipped(number - 1),
            disabled: number != self.done + 1,
            selected: number == self.done + 1,
            ..ControlState::default()
        }
    }

    fn abilities_state(&self, tag: &str, vm: &ViewModel) -> ControlState {
        for (at, (ability, _)) in ABILITIES.iter().enumerate() {
            if tag.strip_prefix("LBL_BONUS_") == Some(ability) {
                return text(signed(modifier(self.choices.abilities[at])));
            }
            match tag.strip_prefix(ability) {
                Some("_POINTS_BTN") => {
                    return ControlState {
                        disabled: true,
                        ..text(self.choices.abilities[at])
                    };
                }
                Some("_PLUS_BTN") => return shown(self.can_raise(at)),
                Some("_MINUS_BTN") => return shown(self.can_lower(at)),
                _ => {}
            }
        }
        match tag {
            "REMAINING_SELECTIONS_LBL" => text(self.choices.points),
            "COST_POINTS_LBL" => ABILITIES
                .iter()
                .position(|(_, text)| self.described == Some(Described::Text(*text)))
                .map_or(ControlState::default(), |at| {
                    text(self.raise_cost(self.choices.abilities[at]))
                }),
            "LB_DESC" => told(self.description(vm)),
            "BTN_ACCEPT" => enabled(self.choices.points == 0),
            _ => ControlState::default(),
        }
    }

    fn skills_state(&self, tag: &str, vm: &ViewModel) -> ControlState {
        for (at, (long, short)) in SKILLS.iter().enumerate() {
            if tag.strip_prefix(long) == Some("_POINTS_BTN") {
                return ControlState {
                    disabled: true,
                    ..text(self.choices.skills[at])
                };
            }
            match tag.strip_prefix(short) {
                Some("_PLUS_BTN") => return shown(self.can_raise_skill(vm, at)),
                Some("_MINUS_BTN") => return shown(self.can_lower_skill(at)),
                _ => {}
            }
        }
        match tag {
            "REMAINING_SELECTIONS_LBL" => {
                let (total, spent) = self.skill_points(vm);
                text(total - spent)
            }
            "COST_POINTS_LBL" => match self.described {
                Some(Described::Skill(skill)) => text(self.skill_cost(&self.class(vm), skill)),
                _ => ControlState::default(),
            },
            "CLASSSKL_LBL" => {
                let class = self.class(vm);
                shown(matches!(
                    self.described,
                    Some(Described::Skill(skill)) if class.class_skills[skill]
                ))
            }
            "LB_DESC" => told(self.description(vm)),
            _ => ControlState::default(),
        }
    }

    fn press_abilities(&mut self, tag: &str, vm: &ViewModel) {
        for (at, (ability, _)) in ABILITIES.iter().enumerate() {
            let score = self.choices.abilities[at];
            match tag.strip_prefix(ability) {
                Some("_PLUS_BTN") if self.can_raise(at) => {
                    self.choices.points -= self.raise_cost(score);
                    self.choices.abilities[at] += 1;
                }
                Some("_MINUS_BTN") if self.can_lower(at) => {
                    self.choices.points += self.raise_cost(score - 1);
                    self.choices.abilities[at] -= 1;
                }
                _ => {}
            }
        }
        match tag {
            // A level's point goes to the class's primary ability, the
            // score the game's own level up raises.
            "BTN_RECOMMENDED" if self.levelling() => {
                let class = self.class(vm);
                self.choices.abilities = self.floor.0;
                self.choices.points = LEVEL_POINTS;
                let primary = usize::from(class.primary).min(ABILITIES.len() - 1);
                if self.can_raise(primary) {
                    self.choices.points -= self.raise_cost(self.choices.abilities[primary]);
                    self.choices.abilities[primary] += 1;
                }
            }
            "BTN_RECOMMENDED" => {
                self.choices.abilities = self.class(vm).abilities;
                self.choices.points = 0;
            }
            "BTN_ACCEPT" if self.choices.points == 0 => self.accept(),
            _ => {}
        }
    }

    fn press_skills(&mut self, tag: &str, vm: &ViewModel) {
        for (at, (_, short)) in SKILLS.iter().enumerate() {
            match tag.strip_prefix(short) {
                Some("_PLUS_BTN") if self.can_raise_skill(vm, at) => self.choices.skills[at] += 1,
                Some("_MINUS_BTN") if self.can_lower_skill(at) => self.choices.skills[at] -= 1,
                _ => {}
            }
        }
        match tag {
            "BTN_RECOMMENDED" => self.recommend(vm),
            "BTN_ACCEPT" => self.accept(),
            _ => {}
        }
    }
}

impl Screen for Chargen {
    fn id(&self) -> ScreenId {
        ScreenId(if self.levelling() {
            "levelup"
        } else {
            "chargen"
        })
    }

    fn layout(&self) -> &str {
        match self.step {
            Step::Class => "classsel",
            Step::QuickOrCustom => "qorcpnl",
            Step::Path if self.levelling() => "leveluppnl",
            Step::Path if self.quick => "quickpnl",
            Step::Path => "custpnl",
            Step::Portrait => "portcust",
            Step::Abilities => "abchrgen",
            Step::Skills => "skchrgen",
            Step::Feats => "ftchrgen",
            Step::Powers => "pwrlvlup",
            Step::Name | Step::Play => "name",
        }
    }

    /// The sheet (`maincg`) under the choice of path, the path, and the
    /// name.
    fn under(&self) -> Option<&str> {
        self.over_sheet().then_some("maincg")
    }

    /// Class selection's tiles each at their normal size, the smallest
    /// button's. KOTOR 2's layout lays out the first tile grown, its button
    /// 105 × 223 where the others' are 85 × 203. Here every tile grows from
    /// its normal size by how far `tiles` says, the first one fully from the
    /// start.
    fn shape(&self, gui: &mut Gui) {
        if self.step == Step::Name {
            self.shaped.set(self.pad);
            if self.pad {
                name_keys(gui);
            }
            return;
        }
        if self.step != Step::Class {
            return;
        }
        let width = |gui: &Gui, button: &str| gui.find(button).map(|button| button.extent.width);
        let Some(normal) = TILES
            .iter()
            .filter_map(|(button, _)| width(gui, button))
            .min()
        else {
            return;
        };
        for (button, view) in TILES {
            let Some(grown) = width(gui, button) else {
                continue;
            };
            let by = (normal - grown) as f32 / 2.0;
            for control in gui.controls.iter_mut() {
                if control.tag == button || control.tag == view {
                    control.extent = grown_extent(control.extent, by, (1.0, 1.0));
                }
            }
        }
    }

    /// Each class tile grows to its full size while its button has the
    /// focus and shrinks back while it has not, each on its own timer, as
    /// KOTOR 2's executable moves them (`tile_step`).
    fn animate(&mut self, dt: f32, focus: Option<&str>) {
        if self.step != Step::Class {
            self.tiles = TILES_AT_OPEN;
            self.timers = [TILE_IDLE; 6];
            self.lit = None;
            return;
        }
        // Before the screen's first frame nothing has the focus yet.
        let Some(focus) = focus else {
            return;
        };
        self.lit = TILES.iter().position(|(button, _)| focus == *button);
        for (at, (grown, timer)) in self.tiles.iter_mut().zip(&mut self.timers).enumerate() {
            (*grown, *timer) = tile_step((*grown, *timer), self.lit == Some(at), dt);
        }
    }

    /// The class tiles, buttons and 3D views, as far as they have grown,
    /// in whole layout pixels as KOTOR 2's executable moves them.
    fn grown(&self) -> Vec<(&'static str, Grow)> {
        if self.step != Step::Class {
            return Vec::new();
        }
        TILES
            .iter()
            .zip(self.tiles)
            .flat_map(|(&(button, view), grown)| {
                let grow = Grow {
                    by: grown.trunc(),
                    most: TILE_GROWTH,
                };
                [(button, grow), (view, grow)]
            })
            .collect()
    }

    fn state(&self, control: &Control, vm: &ViewModel) -> ControlState {
        let tag = control.tag.as_str();
        if self.step == Step::Name
            && let Some(state) = self
                .keys
                .state(tag, !self.choices.name.as_str().trim().is_empty())
        {
            return state;
        }
        // The pickers' title, levelling up, is Level Up's, not creation's.
        if self.levelling() && tag == "MAIN_TITLE_LBL" {
            return skin_line(LEVEL_UP_TITLE);
        }
        if self.over_sheet()
            && let Some(state) = self.sheet(tag, vm)
        {
            return state;
        }
        match self.step {
            Step::Class => self.class_state(tag, vm),
            Step::QuickOrCustom if tag == "LB_DESC" => told(self.description(vm)),
            Step::Path => self.path_state(tag),
            Step::Portrait if tag == "LBL_PORTRAIT" => image(self.portrait(vm)),
            Step::Portrait if tag == "LBL_HEAD" => ControlState {
                scene: self.figure(vm, true),
                ..ControlState::default()
            },
            Step::Abilities => self.abilities_state(tag, vm),
            Step::Skills => self.skills_state(tag, vm),
            Step::Feats => match tag {
                "LB_FEATS" => self.chart_rows(vm, false),
                "LB_DESC" => self.pick_text(vm, false),
                "LBL_NAME" => self.pick_name(vm, false),
                "STD_REMAINING_SELECTIONS_LBL" => text(self.picks_left(vm, false)),
                "BTN_SELECT" => enabled(self.may_toggle(vm, false)),
                _ => ControlState::default(),
            },
            Step::Powers => match tag {
                "LB_POWERS" => self.chart_rows(vm, true),
                "LB_DESC" => self.pick_text(vm, true),
                "LBL_POWER" => self.pick_name(vm, true),
                "REMAINING_SELECTIONS_LBL" => text(self.picks_left(vm, true)),
                "SELECT_BTN" => enabled(self.may_toggle(vm, true)),
                _ => ControlState::default(),
            },
            Step::Name => match tag {
                "NAME_BOX_EDIT" => ControlState {
                    text: Some(self.choices.name.text.clone()),
                    ..ControlState::default()
                },
                "END_BTN" => enabled(!self.choices.name.as_str().trim().is_empty()),
                "BTN_RANDOM" => enabled(
                    vm.chargen
                        .as_ref()
                        .is_some_and(|chargen| chargen.names.is_some()),
                ),
                _ => ControlState::default(),
            },
            _ => ControlState::default(),
        }
    }

    fn press(&mut self, tag: &str, vm: &ViewModel, out: &mut Vec<Intent>) {
        if tag == "BTN_BACK" {
            self.back_out(out);
            return;
        }
        if self.step == Step::Name
            && let Some(pressed) = self.keys.press(tag, &mut self.choices.name)
        {
            // Done does what OK does.
            if pressed == Pressed::Done && !self.choices.name.as_str().trim().is_empty() {
                self.accept();
            }
            return;
        }
        match self.step {
            Step::Class if !self.multiclass.is_empty() => {
                if let Some((row, _)) = TILES
                    .iter()
                    .position(|(button, _)| *button == tag)
                    .and_then(|i| self.multiclass.get(i))
                {
                    let row = *row;
                    self.class = row;
                    if let Then::LevelUp { who, .. } = self.then {
                        out.push(Intent::Game(GameAction::PickMulticlass { who, class: row }));
                    }
                    self.multiclass.clear();
                    self.step = Step::Path;
                }
            }
            Step::Class => {
                if let Some(offer) = offer_at(vm, tag) {
                    self.choose_class(offer, vm);
                }
            }
            Step::QuickOrCustom => match tag {
                "QUICK_CHAR_BTN" => self.start_path(true, vm),
                "CUST_CHAR_BTN" => self.start_path(false, vm),
                _ => {}
            },
            Step::Path => {
                let number = tag
                    .strip_prefix("BTN_STEPNAME")
                    .and_then(|number| number.parse::<usize>().ok());
                if number == Some(self.done + 1)
                    && let Some(step) = self.path().get(self.done)
                {
                    self.open_step(*step, vm, out);
                } else if tag == "BTN_CANCEL" {
                    self.done = 0;
                    self.step = Step::QuickOrCustom;
                }
            }
            Step::Portrait => {
                let count = self.portraits(vm).len().max(1);
                match tag {
                    "BTN_ARRL" => {
                        self.choices.portrait = (self.choices.portrait + count - 1) % count
                    }
                    "BTN_ARRR" => self.choices.portrait = (self.choices.portrait + 1) % count,
                    "BTN_ACCEPT" => self.accept(),
                    _ => {}
                }
            }
            Step::Abilities => self.press_abilities(tag, vm),
            Step::Skills => self.press_skills(tag, vm),
            Step::Feats => match tag {
                "BTN_SELECT" => self.toggle(vm, false),
                "BTN_RECOMMENDED" => self.recommend_picks(vm, false),
                "BTN_ACCEPT" => self.accept_picks(vm, false, out),
                _ => {}
            },
            Step::Powers => match tag {
                "SELECT_BTN" => self.toggle(vm, true),
                "RECOMMENDED_BTN" => self.recommend_picks(vm, true),
                "ACCEPT_BTN" => self.accept_picks(vm, true, out),
                "BACK_BTN" => self.back_out(out),
                _ => {}
            },
            Step::Name if tag == "END_BTN" && !self.choices.name.as_str().trim().is_empty() => {
                self.accept();
            }
            Step::Name if tag == "BTN_RANDOM" => self.random_name(vm),
            _ => {}
        }
    }

    fn row(&mut self, list: &str, index: usize, _: &ViewModel, _: &mut Vec<Intent>) {
        if matches!(list, "LB_FEATS" | "LB_POWERS") {
            self.row = Some(index);
            self.chosen = Some((index, self.cell));
        }
    }

    /// A double click on a feat or a power is Add on it.
    fn double(&mut self, tag: &str, vm: &ViewModel, _: &mut Vec<Intent>) {
        match tag {
            "LB_FEATS" => self.toggle(vm, false),
            "LB_POWERS" => self.toggle(vm, true),
            _ => {}
        }
    }

    /// The pointer went off the list: what it read gives way to the chosen.
    fn left(&mut self, list: &str) {
        if matches!(list, "LB_FEATS" | "LB_POWERS") {
            let (row, cell) = self.chosen.unwrap_or((0, 0));
            self.row = Some(row);
            self.cell = cell;
        }
    }

    fn select(&mut self, list: &str, index: usize, _: &ViewModel) {
        if matches!(list, "LB_FEATS" | "LB_POWERS") {
            self.row = Some(index);
        }
    }

    fn select_cell(&mut self, list: &str, index: usize, cell: usize, _: &ViewModel) {
        if matches!(list, "LB_FEATS" | "LB_POWERS") {
            self.row = Some(index);
            self.cell = cell;
        }
    }

    fn hover_cell(&mut self, list: &str, index: usize, cell: usize, _: &ViewModel) {
        if matches!(list, "LB_FEATS" | "LB_POWERS") {
            self.row = Some(index);
            self.cell = cell;
        }
    }

    fn back(&mut self, out: &mut Vec<Intent>) {
        self.back_out(out);
    }

    fn focused(&mut self, tag: &str, vm: &ViewModel) {
        if self.step == Step::Class && !self.multiclass.is_empty() {
            if let Some((row, _)) = TILES
                .iter()
                .position(|(button, _)| *button == tag)
                .and_then(|i| self.multiclass.get(i))
            {
                self.class = *row;
            }
            return;
        }
        if self.step == Step::Class
            && let Some(offer) = offer_at(vm, tag)
        {
            self.female = offer.female;
            self.class = offer.row;
            self.described = Some(Described::Text(offer.tagline));
            return;
        }
        let path = match tag {
            "QUICK_CHAR_BTN" => Some(PATH_TEXT[0]),
            "CUST_CHAR_BTN" => Some(PATH_TEXT[1]),
            _ => None,
        };
        let ability = ABILITIES
            .iter()
            .find(|(ability, _)| tag.starts_with(&format!("{ability}_")))
            .map(|(_, text)| *text);
        let skill = SKILLS.iter().position(|(long, short)| {
            tag.starts_with(&format!("{long}_")) || tag.starts_with(&format!("{short}_"))
        });
        let described = path
            .or(ability)
            .map(Described::Text)
            .or(skill.map(Described::Skill));
        if described.is_some() {
            self.described = described;
        }
    }

    fn edit(&mut self, tag: &str) -> Option<&mut EditBox> {
        (self.step == Step::Name && tag == "NAME_BOX_EDIT").then_some(&mut self.choices.name)
    }

    fn typing(&self) -> Option<&str> {
        (self.step == Step::Name).then_some("NAME_BOX_EDIT")
    }

    /// In the name step, while a pad plays, the pad's X takes away a letter
    /// and its Y types a space (`keyboard`).
    fn key(&mut self, key: Key, _: &ViewModel, _: &mut Vec<Intent>) -> bool {
        self.step == Step::Name && self.pad && self.keys.key(key, &mut self.choices.name)
    }

    fn pad_hints(&self, _: &ViewModel) -> Option<Vec<(&'static [&'static str], Vec<u8>)>> {
        (self.step == Step::Name && self.pad).then(Keyboard::hints)
    }

    fn window(&mut self, _: (f32, f32), vm: &ViewModel) {
        self.pad = vm.pad_playing;
        // A Jedi or prestige class chosen on this screen changes what the
        // level offers, once the game has made the character of that class.
        if let Some(up) = vm.levelup.as_ref().filter(|_| self.levelling()) {
            self.offers_none = offers_none(&up.picks);
        }
    }

    /// The name step's layout is shaped again when a pad starts or stops
    /// playing, for the keyboard under the name box.
    fn reshapes(&mut self) -> bool {
        self.step == Step::Name && self.shaped.stale(self.pad)
    }

    fn first_focus(&self) -> Option<&str> {
        Some(match self.step {
            Step::Class => "BTN_SEL1",
            Step::QuickOrCustom => "QUICK_CHAR_BTN",
            Step::Path => STEP_BUTTONS.get(self.done)?,
            Step::Abilities => "STR_PLUS_BTN",
            Step::Skills => "COM_PLUS_BTN",
            Step::Name | Step::Play => "END_BTN",
            Step::Portrait | Step::Feats => "BTN_ACCEPT",
            Step::Powers => "ACCEPT_BTN",
        })
    }
}

/// The name box's own controls: its edit box and its buttons.
const NAME_BOX_PARTS: [&str; 4] = ["NAME_BOX_EDIT", "BTN_RANDOM", "BTN_BACK", "END_BTN"];

/// The pad's keyboard under the name box (`keyboard`), as copies of the
/// box's OK button.
///
/// - KOTOR 2's name layout can reach well past the box that it draws. The
///   keys therefore stand under the box's lowest buttons, Cancel and OK,
///   clear of the frame drawn around them, and not under the layout's root.
///   A root smaller than its frame is the box itself, and then the keys
///   stand under the root.
/// - Each key is at most four fifths as tall as OK.
/// - The keys stand centred under the box, in an area half as wide again
///   as the box's edit box and buttons.
/// - The keys stay 40 pixels clear of the foot of the sheet under the box.
fn name_keys(gui: &mut Gui) {
    // The frame around the box's buttons, the gap over the keys, and the
    // sheet's frame at its foot, in layout pixels.
    const EDGE: i32 = 12;
    const GAP: i32 = 8;
    const MARGIN: i32 = 40;
    // The sheet's controls come first among the layout's (the stack's
    // `beneath`), so the box's own are the last of their names.
    let own = |tag: &str| {
        gui.walk()
            .filter(|control| control.tag == tag)
            .last()
            .map(|control| control.extent)
    };
    let parts: Vec<fmt_odyssey::gui::Rect> = NAME_BOX_PARTS.into_iter().filter_map(&own).collect();
    let Some(ok) = own("END_BTN") else {
        return;
    };
    let lowest = parts
        .iter()
        .map(|part| part.top + part.height)
        .max()
        .unwrap_or(ok.top + ok.height);
    let left = parts.iter().map(|part| part.left).min().unwrap_or(ok.left);
    let right = parts
        .iter()
        .map(|part| part.left + part.width)
        .max()
        .unwrap_or(ok.left + ok.width);
    let root = gui.extent;
    let (_, frame_high) = gui.frame();
    let box_foot = if root.height < frame_high {
        root.height.max(lowest)
    } else {
        lowest + EDGE
    };
    let floor = gui
        .walk()
        .map(|control| control.extent.top + control.extent.height)
        .max()
        .unwrap_or(frame_high)
        - MARGIN;
    let top = box_foot + GAP;
    let wide = (right - left) * 3 / 2;
    let area = fmt_odyssey::gui::Rect {
        left: (left + right - wide) / 2,
        top,
        width: wide,
        height: (floor - top).min(crate::keyboard::rows_height(ok.height * 4 / 5)),
    };
    crate::keyboard::shape(gui, "END_BTN", area);
}

/// Character creation's choices, as the game reads them from its tables,
/// for character creation and level up.
pub fn stand_in(
    source: &mut dyn crate::catalogue::Source,
    vm: &mut crate::vm::ViewModel,
) -> Result<(), String> {
    vm.chargen = Some(source.chargen());
    Ok(())
}
