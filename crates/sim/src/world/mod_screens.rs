//! Screens of mods, as the host sees them (`kjk.view_tables@1`, `sim_core::screens`): which
//! player has which one open, what the players do on them, and what the mods send there.
//!
//! What a mod sends goes to one player as a notice, and only while that player has a screen of
//! the mod open.

use std::collections::BTreeMap;

use bevy_ecs::prelude::*;
use sim_core::SimId;
use sim_core::campaign::Request;
use sim_core::events::topics;
use sim_core::screens::{MOST_PAGE_ROWS, MOST_TABLE_ROWS, ScreenRequest, is_name, screen_parts};

use super::mod_campaign::{Reader, SCRIPTS_ID, ask_for_scripts, tell};
use super::scripts::Scripts;
use super::{Avatar, Id};
use crate::action::{Action, ScreenUse, TableRow};
use crate::events::Told;
use crate::hooks::Hooks;
use crate::input::Seat;
use crate::notice::{ModScreen, Notice, Notices, Screen};
use crate::script::mods::{OpenScreen, Refusal, refusals};

/// The most uses of screens that the host takes from one player in a tick. More of them are
/// dropped.
const MOST_USES_OF_TICK: usize = 16;
/// The most bytes of pages and values that one player gets in a tick. It is room for four of the
/// largest pages.
const MOST_BYTES_OF_TICK: usize = 4 * sim_core::screens::MOST_PAGE_BYTES;

/// How many bytes each player got in this tick. It begins anew when the stage of the mods' events
/// begins.
#[derive(Resource, Debug, Default)]
pub(crate) struct Sent(BTreeMap<Seat, usize>);

fn screens(world: &World) -> &BTreeMap<u8, OpenScreen> {
    &world.resource::<Scripts>().state.mods.screens
}

fn screens_mut(world: &mut World) -> &mut BTreeMap<u8, OpenScreen> {
    let scripts = world.resource_mut::<Scripts>().into_inner();
    &mut scripts.state.mods.screens
}

/// The characters that players play in this area, with the seats of the players.
pub(super) fn players(world: &World) -> Vec<(Seat, SimId)> {
    let lent = super::lent(&world.resource::<Scripts>().state.party);
    // The components are known as soon as the world has done a tick.
    let Some(mut people) = world.try_query::<(&Id, Option<&Avatar>)>() else {
        return Vec::new();
    };
    let all = people.iter(world).filter_map(|(id, avatar)| {
        let seat = super::keyed_by(avatar.map(|avatar| avatar.0), id.0, lent)?;
        Some((seat, id.0))
    });
    let mut all: Vec<_> = all.collect();
    all.sort_unstable();
    all
}

/// The players who have the screen `name` open, for a mod that asks.
pub(super) fn viewers(reader: &Reader<'_>, name: &str) -> Vec<(SimId, Option<SimId>)> {
    let open = &reader.state().mods.screens;
    let mut open = open
        .iter()
        .filter(|(_, open)| open.screen == name)
        .peekable();
    if open.peek().is_none() {
        return Vec::new();
    }
    let here = reader.worlds.iter().flat_map(|world| players(world));
    let here: BTreeMap<Seat, SimId> = here.collect();
    open.filter_map(|(seat, open)| Some((*here.get(&Seat(*seat))?, open.about)))
        .collect()
}

/// What the mod of the screen `open` hears about it.
fn news(who: SimId, open: &OpenScreen, topic: &'static str, facts: &[(&str, &str)]) -> Told {
    let (mod_id, screen) = screen_parts(&open.screen).unwrap_or(("", &open.screen));
    let mut all = vec![("mod", mod_id), ("screen", screen)];
    all.extend(facts);
    let actors = [Some(who.0), open.about.map(|about| about.0)];
    Told::new(topic, actors, &all)
}

/// Forgets which screens are open. No mod hears of it.
pub(super) fn close_all(world: &mut World) {
    if !screens(world).is_empty() {
        screens_mut(world).clear();
    }
}

/// Whether a player did something on the screen of a mod in this tick.
pub(super) fn is_used(world: &World) -> bool {
    uses_screen(world.resource::<super::Inputs>())
}

fn uses_screen(inputs: &super::Inputs) -> bool {
    let is_use = |(_, action): &(Seat, Action)| matches!(action.bare(), Action::UseScreen(_));
    inputs.0.actions().iter().any(is_use)
}

/// Whether [`obey`] has something to do in this tick.
pub(super) fn has_work(scripts: &Scripts, inputs: &super::Inputs, sent: &Sent) -> bool {
    !sent.0.is_empty()
        || !scripts.screens.is_empty()
        || !scripts.state.mods.screens.is_empty()
        || uses_screen(inputs)
}

/// Carries out what the players did on screens of mods in this tick. The mods hear of it in the
/// stage that this is the start of.
pub(super) fn obey(world: &mut World) {
    if !world.resource::<Sent>().0.is_empty() {
        world.resource_mut::<Sent>().0.clear();
    }
    if !world.resource::<Scripts>().screens.is_empty() {
        let asked = std::mem::take(&mut world.resource_mut::<Scripts>().screens);
        for request in asked {
            ask_for_scripts(world, Request::Screen(request));
        }
    }
    let actions = world.resource::<super::Inputs>().0.actions().iter();
    let uses = actions.filter_map(|(seat, action)| match action.bare() {
        Action::UseScreen(used) => Some((*seat, used.clone())),
        _ => None,
    });
    let uses: Vec<(Seat, Box<ScreenUse>)> = uses.collect();
    if uses.is_empty() && screens(world).is_empty() {
        return;
    }
    let here = players(world);
    forget_the_gone(world, &here);
    let mut counts: BTreeMap<Seat, usize> = BTreeMap::new();
    let mut told = Vec::new();
    for (seat, used) in uses {
        let count = counts.entry(seat).or_default();
        *count += 1;
        let player = here.iter().find(|(of, _)| *of == seat);
        if let Some(player) = player.filter(|_| *count <= MOST_USES_OF_TICK) {
            use_screen(world, *player, *used, &mut told);
        }
    }
    world.resource_mut::<Scripts>().told.extend(told);
}

/// Forgets the screens of the players who left the game. A cell knows from the universe who is
/// still there.
fn forget_the_gone(world: &mut World, here: &[(Seat, SimId)]) {
    let elsewhere = world.get_resource::<sim_world::UniversePartyView>();
    let is_there = |seat: Seat| {
        here.iter().any(|(of, _)| *of == seat)
            || elsewhere.is_some_and(|view| view.seat_cells.contains_key(&seat))
    };
    let gone = screens(world).keys().filter(|seat| !is_there(Seat(**seat)));
    let gone: Vec<u8> = gone.copied().collect();
    for seat in gone {
        screens_mut(world).remove(&seat);
    }
}

fn use_screen(
    world: &mut World,
    (seat, who): (Seat, SimId),
    used: ScreenUse,
    told: &mut Vec<Told>,
) {
    if let ScreenUse::Opened { screen } = used {
        if is_known(world, &screen) {
            let open = OpenScreen {
                screen,
                about: None,
            };
            told.extend(put(world, (seat, who), open));
        }
        return;
    }
    let Some(open) = screens(world).get(&seat.0) else {
        return;
    };
    match used {
        ScreenUse::Opened { .. } => {}
        ScreenUse::Closed => {
            told.push(news(who, open, topics::SCREEN_CLOSED, &[]));
            screens_mut(world).remove(&seat.0);
        }
        ScreenUse::Ask { table, first, rows } => {
            let rows = usize::from(rows).min(MOST_PAGE_ROWS);
            if !is_name(&table) || first >= MOST_TABLE_ROWS || rows == 0 {
                return;
            }
            let (first, rows) = (first.to_string(), rows.to_string());
            let facts = [
                ("table", table.as_str()),
                ("first", first.as_str()),
                ("rows", rows.as_str()),
            ];
            told.push(news(who, open, topics::SCREEN_PAGE_ASKED, &facts));
        }
        ScreenUse::Press {
            control,
            row,
            number,
        } => {
            let row = row.filter(|row| is_name(&row.table));
            if !is_name(&control) {
                return;
            }
            let number = number.to_string();
            let mut facts = vec![("control", control.as_str()), ("number", number.as_str())];
            let key = row.as_ref().map(|row| row.key.to_string());
            if let (Some(TableRow { table, .. }), Some(key)) = (&row, &key) {
                facts.extend([("table", table.as_str()), ("key", key.as_str())]);
            }
            told.push(news(who, open, topics::SCREEN_PRESSED, &facts));
        }
    }
}

/// Whether the screen `name` belongs to a mod of this game. Which screens a mod has is only
/// known to the players' own games, because they are no part of the simulation.
fn is_known(world: &World, name: &str) -> bool {
    let mods = &world.resource::<Hooks>().mod_ids;
    screen_parts(name).is_some_and(|(owner, _)| mods.values().any(|mod_id| mod_id == owner))
}

/// The player has `open` open from now on, instead of the one before.
fn put(world: &mut World, (seat, who): (Seat, SimId), open: OpenScreen) -> Vec<Told> {
    let begun = news(who, &open, topics::SCREEN_OPENED, &[]);
    let before = screens_mut(world).insert(seat.0, open);
    let over = before.map(|open| news(who, &open, topics::SCREEN_CLOSED, &[]));
    over.into_iter().chain([begun]).collect()
}

/// Carries out a request of the mod `mod_id`.
pub(super) fn change(
    world: &mut World,
    mod_id: &str,
    request: ScreenRequest,
) -> Result<(), Refusal> {
    let who = request.who();
    let here = players(world);
    let player = here.iter().find(|(_, body)| *body == who);
    let seat = player.map(|(seat, _)| *seat).ok_or(refusals::PLAYER)?;
    // A script of the game can close every screen, because none belongs to it.
    let is_own = |open: &&OpenScreen| {
        mod_id == SCRIPTS_ID || screen_parts(&open.screen).is_some_and(|(owner, _)| owner == mod_id)
    };
    let own = screens(world).get(&seat.0).filter(is_own);
    let shown = match request {
        ScreenRequest::Open { screen, about, .. } => {
            if !is_known(world, &screen) {
                return Err(refusals::NAME);
            }
            let shown = ModScreen::Open {
                screen: screen.clone(),
            };
            for told in put(world, (seat, who), OpenScreen { screen, about }) {
                tell(world, told);
            }
            shown
        }
        ScreenRequest::Close { .. } => {
            let Some(open) = own else {
                return Ok(());
            };
            let told = news(who, open, topics::SCREEN_CLOSED, &[]);
            screens_mut(world).remove(&seat.0);
            tell(world, told);
            ModScreen::Close
        }
        // The player can close the screen before the answer comes, so that is no mistake of the
        // mod.
        ScreenRequest::Value { .. } | ScreenRequest::Page { .. } if own.is_none() => return Ok(()),
        ScreenRequest::Value { key, value, .. } => {
            pay(world, seat, key.len() + value.encoded_len())?;
            ModScreen::Value {
                mod_id: mod_id.to_string(),
                key,
                value,
            }
        }
        ScreenRequest::Page { page, .. } => {
            pay(world, seat, page.len())?;
            ModScreen::Page {
                mod_id: mod_id.to_string(),
                page,
            }
        }
    };
    let notice = Notice::Show(Screen::OfMod(shown));
    world.resource_mut::<Notices>().0.push((seat, notice));
    Ok(())
}

fn pay(world: &mut World, seat: Seat, bytes: usize) -> Result<(), Refusal> {
    let mut sent = world.resource_mut::<Sent>();
    let sum = sent.0.entry(seat).or_default();
    if *sum + bytes > MOST_BYTES_OF_TICK {
        return Err(refusals::FULL);
    }
    *sum += bytes;
    Ok(())
}
