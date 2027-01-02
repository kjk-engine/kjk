//! Which kind of item each key uses, from the player's side
//! (`sim::combat::picks`). An item kind's key is the key of the action bar
//! slot that holds the kind (`keys`). Hold that key and the mouse wheel (a
//! pad's Previous item and Next item, the D-pad's left and right by
//! default, `pad::PICKING`) moves through the kinds carried, sending
//! `Action::PickItem`, and a label over the slot names the one chosen. Let
//! go having moved, and nothing is used.
//!
//! A key is used on a press, which leaves no time to scroll, so with two
//! kinds or more the press is held back and a tap uses the kind as it is let
//! go. A grenade's tap readies the grenade or puts it away (`bar_view`), and
//! a grenade picked with the wheel is readied (the sim's `ready_grenades`).

use std::sync::Arc;

use bevy::input::mouse::MouseWheel;
use bevy::prelude::*;
use kjk_game::hud_api::{
    ActionPickState, Actions, BAR, KeyAction as Key, MovieShowing as Showing, Outgoing, OwnSeat,
    Picked, PresentedSnapshot, ReplyInput, SceneSwap, ScriptedPlayApplied, ScriptedPlayInput, Ui,
    body_sheet, input_busy, wheel_turned, words,
};
use sim::action::Action;
use sim::combat::bar::{Bar, Content};
use sim::combat::items::Shelf;
use sim::combat::{Fighter, Sheet};
use sim::inventory::PARTY;
use sim::notice::Notice;
use sim::{SimId, Snapshot};

/// How many item kinds have a key, one for each `Shelf`.
const SHELVES: usize = Shelf::ALL.len();

/// Each item kind's key, by `Shelf`: the key of the bar slot that holds
/// the kind, if a slot does.
pub fn keys(bar: &Bar) -> [Option<Key>; SHELVES] {
    Shelf::ALL.map(|shelf| bar.slot_of(Content::Item(shelf)).map(|slot| BAR[slot]))
}

/// How long a tap's press is held down for the sim to see it (seconds: some
/// of its steps, whatever the frame rate).
pub(crate) const TAP: f32 = 0.04;
/// How long a pick not yet seen in a snapshot is believed (seconds).
const BELIEVED: f32 = 1.0;
/// How long a label shows after the last change, and the fade at its end
/// (seconds).
const SHOWN: f32 = 1.5;
const FADE: f32 = 0.5;

/// A kind of item a key can use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kind {
    /// Its `spells.2da` row.
    pub row: u16,
    pub left: u32,
    /// An item that casts it; none where the goods don't say (an arena's
    /// sheet).
    pub template: Option<String>,
}

/// What a label stands over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LabelOn {
    /// A kind's slot, and the kind the label names (its `spells.2da`
    /// row), whose uses left the HUD counts as it shows it (`counted`).
    Item(Shelf, u16),
    Feat,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Hold {
    shelf: Shelf,
    moved: bool,
    /// Its press is held back until it is let go.
    deferred: bool,
    /// It has kinds to choose among.
    choice: bool,
    /// A screen or another body came between: the key does nothing more
    /// until it is let go.
    cancelled: bool,
}

/// A frame of the keys, for `Picking::frame`.
#[derive(Debug, Clone, Copy, Default)]
struct Frame {
    held: [bool; SHELVES],
    pressed: [bool; SHELVES],
    /// How many kinds each key has.
    counts: [usize; SHELVES],
    steps: i32,
    seconds: f32,
}

/// What `Picking::frame` makes of it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Keyed {
    /// A key with kinds to choose among was pressed, or is moving.
    shelf: Option<Shelf>,
    steps: i32,
    /// Each key's state where it differs from the device's.
    set: [Option<bool>; SHELVES],
}

/// The item key held, the presses due, what the player picked and what the
/// label says.
#[derive(Resource, Debug, Default)]
pub struct Picking {
    hold: Option<Hold>,
    tap: [f32; SHELVES],
    /// What the wheel has turned short of a notch.
    spare: f32,
    /// A pick the snapshots don't show yet: its row and when (seconds).
    sent: [Option<(u16, f32)>; SHELVES],
    /// The body the keys last played.
    body: Option<SimId>,
    label: Option<(LabelOn, Vec<u8>, f32)>,
    /// Each item kind's key on the bar of the body the keys last played
    /// (`keys`).
    keys: [Option<Key>; SHELVES],
}

impl Picking {
    /// An item key is held: it has the wheel.
    pub fn holding(&self) -> bool {
        self.hold.is_some()
    }

    /// The key held that has kinds to choose among. `pad` keeps this key
    /// held whatever the bumpers do, and its item steps (`pad::PICKING`, the
    /// D-pad's left and right by default) step through the kinds.
    pub(crate) fn choosing(&self) -> Option<Key> {
        let hold = self.hold.filter(|hold| hold.choice && !hold.cancelled)?;
        self.keys[hold.shelf as usize]
    }

    /// Nothing is going on: no key held, no press due, no pick on its way.
    fn idle(&self, actions: &Actions) -> bool {
        self.hold.is_none()
            && self.tap.iter().all(|tap| *tap <= 0.0)
            && self.sent.iter().all(Option::is_none)
            && BAR.iter().all(|key| !actions.held(*key))
    }

    /// The item kind whose key is held, while a screen or another body has
    /// not come between. While the player picks among two or more items of
    /// the kind, the key's press is held back from the bar, and the HUD
    /// uses this to show the kind's bar slot as pressed.
    pub fn held_shelf(&self) -> Option<Shelf> {
        let hold = self.hold.filter(|hold| !hold.cancelled)?;
        Some(hold.shelf)
    }

    /// The kind just picked for `shelf`, while the snapshots catch up.
    pub fn pending(&self, shelf: Shelf) -> Option<u16> {
        self.sent[shelf as usize].map(|(row, _)| row)
    }

    /// `words` over `on`, from `now` (seconds of the real clock).
    pub fn say(&mut self, on: LabelOn, words: Vec<u8>, now: f32) {
        self.label = Some((on, words, now));
    }

    /// The label at `now`: over what, its words and opacity.
    pub fn label(&self, now: f32) -> Option<(LabelOn, Vec<u8>, f32)> {
        let (on, words, at) = self.label.as_ref()?;
        let alpha = ((at + SHOWN - now) / FADE).clamp(0.0, 1.0);
        (alpha > 0.0).then(|| (*on, words.clone(), alpha))
    }

    /// A screen or another body came between: what is due is dropped, and a
    /// key scrolled or held back does nothing more until it is let go.
    fn cancel(&mut self) {
        self.hold = self
            .hold
            .filter(|hold| hold.deferred || hold.moved)
            .map(|hold| Hold {
                cancelled: true,
                ..hold
            });
        self.tap = Default::default();
        self.spare = 0.0;
    }

    /// One frame of the keys. `shut` says that the power wheel is open and
    /// has the keys. While it does, whatever is due is dropped (`cancel`)
    /// and no key is read. A key pressed meanwhile starts no hold, so
    /// letting it go after the wheel closes makes no tap.
    fn step(&mut self, shut: bool, frame: Frame) -> Keyed {
        if shut {
            self.cancel();
            return Keyed::default();
        }
        self.frame(frame)
    }

    fn frame(&mut self, frame: Frame) -> Keyed {
        let mut out = Keyed::default();
        for (tap, set) in self.tap.iter_mut().zip(&mut out.set) {
            if *tap > 0.0 {
                *set = Some(true);
                *tap -= frame.seconds;
            }
        }
        match self.hold {
            Some(hold) if hold.cancelled => {
                let at = hold.shelf as usize;
                if frame.held[at] {
                    out.set[at] = Some(false);
                } else {
                    self.hold = None;
                }
            }
            Some(mut hold) => {
                let at = hold.shelf as usize;
                if frame.held[at] {
                    if frame.steps != 0 && frame.counts[at] >= 2 {
                        hold.moved = true;
                        out.steps = frame.steps;
                    }
                    if hold.deferred {
                        out.set[at] = Some(false);
                    }
                    out.shelf = (frame.counts[at] >= 2).then_some(hold.shelf);
                    self.hold = Some(hold);
                } else {
                    if hold.deferred && !hold.moved {
                        self.tap[at] = TAP;
                        out.set[at] = Some(true);
                    }
                    self.hold = None;
                }
            }
            None => {
                if let Some(shelf) = Shelf::ALL
                    .into_iter()
                    .find(|shelf| frame.pressed[*shelf as usize])
                {
                    let at = shelf as usize;
                    let choice = frame.counts[at] >= 2;
                    self.hold = Some(Hold {
                        shelf,
                        moved: false,
                        deferred: choice,
                        choice,
                        cancelled: false,
                    });
                    if choice {
                        out.set[at] = Some(false);
                    }
                    out.shelf = choice.then_some(shelf);
                }
            }
        }
        out
    }
}

/// The kinds each key can use (by `Shelf`), in the order the goods hold them:
/// what its holder carries or it wears, for its race (as
/// `sim::inventory::kinds` has them, of which `Sheet::items` holds some),
/// and any more its sheet shows, its uses not yet taken from them left out.
pub fn kinds(
    snapshot: &Snapshot,
    body: SimId,
    sheet: &Sheet,
    fighter: &Fighter,
    library: Option<&Arc<sim::script::Library>>,
) -> [Vec<Kind>; SHELVES] {
    let held: Vec<_> = library.map_or_else(Vec::new, |library| {
        let catalog = library.items();
        snapshot
            .goods
            .items
            .iter()
            .filter(|(_, item)| item.holder == PARTY || item.holder == body.0)
            .filter_map(|(_, item)| {
                let facts = snapshot.goods.facts(catalog, &item.template)?;
                facts.ready(item.slot.is_some()).then_some((
                    item.uses(facts),
                    facts,
                    item.template.as_str(),
                ))
            })
            .collect()
    });
    let carried = library.map_or_else(Vec::new, |library| {
        sim::inventory::kinds(
            sheet.race,
            held.iter().map(|(uses, facts, _)| (*uses, *facts)),
            |row| library.item_row(row),
        )
    });
    let shown = sheet.items.iter().flatten().copied();
    let rows = carried.iter().copied().chain(
        shown
            .clone()
            .filter(|kind| carried.iter().all(|known| known.row != kind.row)),
    );
    let mut out: [Vec<Kind>; SHELVES] = Default::default();
    for kind in rows {
        let on = kind.kind();
        if on == sim::combat::items::Use::Launcher
            && !sheet.gear.has(sim::combat::gear::traits::WRIST_LAUNCHER)
        {
            continue;
        }
        let slot = sheet
            .items
            .iter()
            .position(|item| item.is_some_and(|item| item.row == kind.row));
        let spent = slot.map_or(0, |at| fighter.pack.used[at]);
        let left = u32::from(kind.count.saturating_sub(spent));
        if left == 0 {
            continue;
        }
        let template = held
            .iter()
            .find(|(_, facts, _)| facts.combat_row() == Some(kind.row))
            .map(|(_, _, template)| template.to_string());
        out[on.shelf() as usize].push(Kind {
            row: kind.row,
            left,
            template,
        });
    }
    out
}

/// Which of `kinds[shelf]` the key uses now: the one just picked, or what the
/// sim's key would take (`Pack::keyed`), else its first.
pub fn chosen(
    kinds: &[Vec<Kind>; SHELVES],
    sheet: &Sheet,
    fighter: &Fighter,
    shelf: Shelf,
    pending: Option<u16>,
    now_ms: u64,
) -> Option<usize> {
    let list = &kinds[shelf as usize];
    pending
        .or_else(|| {
            let (_, kind) = fighter.pack.keyed(sheet, shelf, now_ms)?;
            Some(kind.row)
        })
        .and_then(|row| list.iter().position(|kind| kind.row == row))
        .or((!list.is_empty()).then_some(0))
}

/// What the label over a kind's slot says (`LabelOn::Item`): the item's
/// `name` and the uses left of the kind whose row is `row`, as the slot
/// uses it now (`now`, `chosen`), so that it counts down as they are used.
/// None are left where the slot uses another kind now, or none.
pub fn counted(mut name: Vec<u8>, row: u16, now: Option<&Kind>) -> Vec<u8> {
    let left = now
        .filter(|kind| kind.row == row)
        .map_or(0, |kind| kind.left);
    name.extend(format!("  x{left}").into_bytes());
    name
}

/// The name of `kind`'s item, else the name of the power it casts.
pub(crate) fn item_name(ui: &mut Ui, kind: &Kind) -> Option<Vec<u8>> {
    let name = kind.template.as_ref().and_then(|template| {
        let look = ui.assets.as_mut()?.item_ref(template)?;
        Some(look.name.clone())
    });
    name.or_else(|| table_name(ui, "spells", usize::from(kind.row)))
}

/// The talk table's line that row `row` of the 2DA table `table` names in
/// its `name` column (`spells`, `feat`, `skills`).
pub(crate) fn table_name(ui: &mut Ui, table: &str, row: usize) -> Option<Vec<u8>> {
    let strref = ui.assets.as_mut()?.cell(table, row, "name")?.parse().ok()?;
    Some(fmt_odyssey::code_page_bytes(&words(
        &Notice::Line(strref),
        Some(ui),
    )))
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn pick(
    mut actions: ResMut<Actions>,
    mut wheel: MessageReader<MouseWheel>,
    (replies, showing): (Option<Res<ReplyInput>>, Option<Res<Showing>>),
    (presented, own, swap): (
        Option<Res<PresentedSnapshot>>,
        Option<Res<OwnSeat>>,
        Option<Res<SceneSwap>>,
    ),
    (mut picking, mut pick_state, mut outgoing, mut ui): (
        ResMut<Picking>,
        Option<ResMut<ActionPickState>>,
        Option<ResMut<Outgoing>>,
        Option<ResMut<Ui>>,
    ),
    (time, power_wheel, scripted): (
        Res<Time<Real>>,
        Option<Res<crate::wheel_view::Wheel>>,
        Option<Res<ScriptedPlayInput>>,
    ),
) {
    let sync = |picking: &Picking, state: &mut Option<ResMut<ActionPickState>>| {
        if let Some(state) = state.as_deref_mut() {
            state.holding = picking.holding();
            state.choosing = picking.choosing();
        }
    };
    let turned = wheel_turned(&mut wheel) + scripted.as_ref().map_or(0.0, |s| s.wheel_this_frame);
    let busy = input_busy(ui.as_deref(), replies.as_deref(), showing.as_deref());
    let body = (!busy)
        .then_some(())
        .and_then(|()| Some((presented?, own?, swap?)));
    let body = body.as_ref().and_then(|(presented, own, swap)| {
        let snapshot = presented.0.current();
        let (body, sheet) = body_sheet(snapshot, own.0, &swap.level)?;
        Some((
            snapshot,
            body.id,
            sheet,
            body.fighter?,
            swap.level.scripts(),
        ))
    });
    if let Some((_, _, sheet, ..)) = &body {
        picking.keys = keys(&sheet.bar);
    }
    if picking.idle(&actions) {
        sync(&picking, &mut pick_state);
        return;
    }
    let Some((snapshot, id, sheet, fighter, library)) = body else {
        picking.cancel();
        sync(&picking, &mut pick_state);
        return;
    };
    let now_ms = snapshot.time_ms;
    let kinds = kinds(snapshot, id, &sheet, &fighter, library);
    if picking.body.replace(id).is_some_and(|was| was != id) {
        picking.cancel();
    }
    let now = time.elapsed_secs();
    for shelf in Shelf::ALL {
        let sent = &mut picking.sent[shelf as usize];
        if let Some((row, at)) = *sent
            && (sheet.picks.item(shelf) == Some(row) || now - at > BELIEVED)
        {
            *sent = None;
        }
    }
    picking.spare = if picking.holding() {
        picking.spare + turned
    } else {
        0.0
    };
    // The wheel up goes back, as on the target's actions (`target_view`).
    let notches = picking.spare.trunc();
    picking.spare -= notches;
    let frame = Frame {
        held: picking
            .keys
            .map(|key| key.is_some_and(|key| actions.held(key))),
        pressed: picking
            .keys
            .map(|key| key.is_some_and(|key| actions.pressed(key))),
        counts: std::array::from_fn(|at| kinds[at].len()),
        steps: i32::from(actions.pick_step) - notches as i32,
        seconds: time.delta_secs(),
    };
    // The power wheel open has the item keys too, so a key pressed then
    // starts nothing.
    let wheeling = power_wheel.is_some_and(|wheel| wheel.open);
    let keyed = picking.step(wheeling, frame);
    for (key, set) in picking.keys.into_iter().zip(keyed.set) {
        if let (Some(key), Some(on)) = (key, set) {
            actions.set_held(key, on);
        }
    }
    sync(&picking, &mut pick_state);
    let Some(shelf) = keyed.shelf else {
        return;
    };
    let list = &kinds[shelf as usize];
    let pending = picking.pending(shelf);
    let Some(at) = chosen(&kinds, &sheet, &fighter, shelf, pending, now_ms) else {
        return;
    };
    let at = (at as i32 + keyed.steps).rem_euclid(list.len() as i32) as usize;
    let kind = &list[at];
    if keyed.steps != 0
        && let Some(outgoing) = outgoing.as_mut()
    {
        outgoing.0.push(Action::PickItem { row: kind.row });
        picking.sent[shelf as usize] = Some((kind.row, now));
    }
    if let Some(words) = ui.as_mut().and_then(|ui| item_name(ui, kind)) {
        picking.say(LabelOn::Item(shelf, kind.row), words, now);
    }
}

pub struct PickViewPlugin;

impl Plugin for PickViewPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Picking>()
            .init_resource::<ActionPickState>()
            .add_systems(PreUpdate, pick.in_set(Picked).after(ScriptedPlayApplied));
    }
}

/// The keys' rules, no window (`kjk sim probes`, group "item_keys").
#[cfg(feature = "probes")]
pub fn probes() -> sim::probe::Checks {
    vec![
        ("one kind uses on the press", one_kind_on_press()),
        ("two kinds use on the let-go", two_kinds_on_let_go()),
        ("scrolling uses nothing", scrolling_uses_nothing()),
        ("one kind has nothing to scroll", one_kind_no_scroll()),
        ("the label fades", label_fades()),
        ("the label counts the uses left now", label_counts()),
        ("a cancelled hold does nothing more", cancelled_hold()),
        ("a bar slot is its item kind's key", bar_slot_keys()),
        (
            "a slot key while the wheel is open",
            slot_key_while_wheel_open(),
        ),
    ]
}

/// A key of medpacs with two kinds, pressed while the power wheel is open
/// and held for 3 frames, then held 3 frames more after the wheel closes,
/// then let go for 3 frames, is never held down for the sim, so no medpac
/// is used.
#[cfg(feature = "probes")]
fn slot_key_while_wheel_open() -> Result<String, String> {
    let at = Shelf::Medpac as usize;
    let script = [(true, true, true)]
        .into_iter()
        .chain([(true, true, false); 2])
        .chain([(false, true, false); 3])
        .chain([(false, false, false); 3]);
    let mut picking = Picking::default();
    let seen: Vec<bool> = script
        .map(|(shut, held, pressed)| {
            let mut frame = Frame {
                seconds: 0.01,
                ..Frame::default()
            };
            frame.held[at] = held;
            frame.pressed[at] = pressed;
            frame.counts[at] = 2;
            picking.step(shut, frame).set[at] == Some(true)
        })
        .collect();
    sim::probe::check(
        seen.iter().all(|held| !held),
        format!("the medpac key held down for the sim each frame {seen:?}"),
    )
}

/// Grenades put in bar slot 3 and medpacs in slot 1 make those slots'
/// keys the two kinds' keys, and the other kinds have none. A run's
/// `key hold grenade` then holds and presses slot 3's key, and
/// `key hold stim` holds nothing. `key hold slot 5` holds and presses slot
/// 5's key, whatever the slot holds, and `key hold slot 11` is refused.
/// `key hold aim` and `key hold attack` hold and press [Aim] and [Attack].
#[cfg(feature = "probes")]
fn bar_slot_keys() -> Result<String, String> {
    let mut bar = Bar::default();
    bar.put(2, Content::Item(Shelf::Grenade));
    bar.put(0, Content::Item(Shelf::Medpac));
    let mut picking = ScriptedPlayInput::default();
    picking.shelf_keys = keys(&bar);
    let want = [Some(BAR[0]), None, None, Some(BAR[2]), None];
    let commands: [&[&str]; 4] = [
        &["key", "hold", "grenade"],
        &["key", "hold", "stim"],
        &["key", "hold", "slot", "5"],
        &["key", "hold", "slot", "11"],
    ];
    let scripted = commands.map(|words| picking.script(words));
    let mut actions = Actions::default();
    picking.apply_to(&mut actions);
    let held = BAR.map(|key| actions.held(key));
    let pressed = BAR.map(|key| actions.pressed(key));
    let third_and_fifth = |seen: [bool; sim::combat::bar::SLOTS]| {
        seen == std::array::from_fn(|slot| [2, 4].contains(&slot))
    };
    let mut fighting = ScriptedPlayInput::default();
    let fights: [&[&str]; 2] = [&["key", "hold", "aim"], &["key", "hold", "attack"]];
    let fought = fights.map(|words| fighting.script(words));
    let mut fight = Actions::default();
    fighting.apply_to(&mut fight);
    let fight = [Key::Aim, Key::Attack].map(|key| (fight.held(key), fight.pressed(key)));
    sim::probe::check(
        picking.shelf_keys == want
            && scripted == [true, true, true, false]
            && third_and_fifth(held)
            && third_and_fifth(pressed)
            && fought == [true, true]
            && fight == [(true, true); 2],
        format!(
            "keys {:?}, held {held:?}, pressed {pressed:?}, aim and attack (held, pressed) {fight:?}",
            picking.shelf_keys
        ),
    )
}

/// Runs `script` (the key's state, the wheel's steps) on `shelf`'s key with
/// `count` kinds, then two frames with the key up: what the sim sees of the
/// key each frame, and the steps taken.
#[cfg(feature = "probes")]
fn run(shelf: Shelf, count: usize, script: &[(bool, i32)]) -> (Vec<bool>, Vec<i32>) {
    let mut picking = Picking::default();
    let (mut seen, mut moved) = (Vec::new(), Vec::new());
    let at = shelf as usize;
    let mut was = false;
    for (held, steps) in script.iter().chain(&[(false, 0); 2]) {
        let mut frame = Frame {
            steps: *steps,
            seconds: 0.01,
            ..Frame::default()
        };
        frame.held[at] = *held;
        frame.pressed[at] = *held && !was;
        frame.counts[at] = count;
        let keyed = picking.frame(frame);
        seen.push(keyed.set[at].unwrap_or(*held));
        moved.push(keyed.steps);
        was = *held;
    }
    (seen, moved)
}

/// How many separate presses the sim sees.
#[cfg(feature = "probes")]
fn presses(seen: &[bool]) -> usize {
    let was = std::iter::once(&false).chain(seen);
    seen.iter()
        .zip(was)
        .filter(|(on, was)| **on && !**was)
        .count()
}

#[cfg(feature = "probes")]
const TAPPED: [(bool, i32); 2] = [(true, 0), (true, 0)];
#[cfg(feature = "probes")]
const SCROLLED: [(bool, i32); 3] = [(true, 0), (true, 1), (true, 0)];

/// Runs `script` with `count` kinds on every kind's key, grenades
/// included: the kinds whose run `right` refuses, with what the sim saw
/// of the key and the steps taken.
#[cfg(feature = "probes")]
fn every_kind(
    count: usize,
    script: &[(bool, i32)],
    right: impl Fn(&[bool], &[i32]) -> bool,
) -> Result<String, String> {
    let wrong: Vec<String> = Shelf::ALL
        .into_iter()
        .filter_map(|shelf| {
            let (seen, moved) = run(shelf, count, script);
            (!right(&seen, &moved)).then(|| format!("{shelf:?}: {seen:?} {moved:?}"))
        })
        .collect();
    sim::probe::check(
        wrong.is_empty(),
        format!("{} kinds, wrong {wrong:?}", Shelf::ALL.len()),
    )
}

/// A key with one kind is pressed for the sim as it goes down. For the
/// grenades the press readies the grenade (`bar_view`).
#[cfg(feature = "probes")]
fn one_kind_on_press() -> Result<String, String> {
    every_kind(1, &TAPPED, |seen, _| seen[0] && presses(seen) == 1)
}

/// A key with two kinds is pressed for the sim as it is let go, since
/// holding it lets the player scroll to another kind.
#[cfg(feature = "probes")]
fn two_kinds_on_let_go() -> Result<String, String> {
    every_kind(2, &TAPPED, |seen, _| {
        !seen[0] && !seen[1] && seen[2] && presses(seen) == 1
    })
}

/// A key held while the mouse wheel scrolls is never pressed for the sim.
#[cfg(feature = "probes")]
fn scrolling_uses_nothing() -> Result<String, String> {
    every_kind(3, &SCROLLED, |seen, moved| {
        presses(seen) == 0 && moved == [0, 1, 0, 0, 0]
    })
}

#[cfg(feature = "probes")]
fn one_kind_no_scroll() -> Result<String, String> {
    let (seen, moved) = run(Shelf::Stim, 1, &SCROLLED);
    sim::probe::check(
        presses(&seen) == 1 && moved.iter().all(|step| *step == 0),
        format!("{seen:?} {moved:?}"),
    )
}

/// Scrolled, then a screen comes between: the key still down is up to the sim,
/// and letting it go uses nothing. One with nothing to hold back stays as ever.
#[cfg(feature = "probes")]
fn cancelled_hold() -> Result<String, String> {
    let at = Shelf::Medpac as usize;
    let frame = |held: bool, pressed: bool, count: usize| {
        let mut frame = Frame {
            seconds: 0.01,
            ..Frame::default()
        };
        frame.held[at] = held;
        frame.pressed[at] = pressed;
        frame.counts[at] = count;
        frame
    };
    let mut picking = Picking::default();
    picking.frame(frame(true, true, 2));
    picking.cancel();
    let back = picking.frame(frame(true, false, 2)).set[at];
    let let_go = picking.frame(frame(false, false, 2)).set[at];
    let free = picking.hold.is_none();
    let mut plain = Picking::default();
    plain.frame(frame(true, true, 1));
    plain.cancel();
    sim::probe::check(
        back == Some(false) && let_go.is_none() && free && plain.hold.is_none(),
        format!(
            "back {back:?}, let go {let_go:?}, free {free}, plain {:?}",
            plain.hold
        ),
    )
}

#[cfg(feature = "probes")]
fn label_fades() -> Result<String, String> {
    let mut picking = Picking::default();
    picking.say(LabelOn::Feat, b"x".to_vec(), 10.0);
    let alpha = |now| picking.label(now).map(|(_, _, alpha)| alpha);
    let (full, fading, gone) = (alpha(10.5), alpha(11.25), alpha(11.6));
    sim::probe::check(
        full == Some(1.0) && fading.is_some_and(|alpha| alpha < 1.0) && gone.is_none(),
        format!("{full:?} {fading:?} {gone:?}"),
    )
}

/// The label over a medpac slot counts the uses left as the slot has them
/// now, not as they were when it was said: one used while it shows counts
/// down, and a kind used up, or put aside for another, has none left.
#[cfg(feature = "probes")]
fn label_counts() -> Result<String, String> {
    let kind = |row, left| Kind {
        row,
        left,
        template: None,
    };
    let said = |now: Option<&Kind>| {
        String::from_utf8_lossy(&counted(b"Medpac".to_vec(), 7, now)).into_owned()
    };
    let seen = [
        said(Some(&kind(7, 10))),
        said(Some(&kind(7, 9))),
        said(Some(&kind(8, 3))),
        said(None),
    ];
    let want = ["Medpac  x10", "Medpac  x9", "Medpac  x0", "Medpac  x0"];
    sim::probe::check(seen == want, format!("{seen:?}"))
}
