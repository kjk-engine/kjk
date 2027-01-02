//! Steam in the menu's game: opened as the menu starts, so friends' lists
//! show this player in a game, and a friend's "Join Game" or invite (the
//! host's connect string, `net::io::steam::join_requests`) joins that host
//! from the main menu, as if its `steam:` address was typed on the Join
//! screen. During play it is refused with why: the game is left first.
//!
//! Steam Input is opened beside it, only to be asked what the controllers
//! are (`steam_pads`, `pad::SteamPads`): an assist to the controller type
//! Automatic, which works as before without it.

use bevy::prelude::*;
use net::io::steam;
use ui::intent::{Intent, SessionIntent};

use crate::ui_view::{Ui, UiIntents};

pub struct SteamJoinPlugin;

impl Plugin for SteamJoinPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, open)
            .add_systems(Update, (joins, steam_pads));
    }
}

fn open() {
    match steam::client() {
        Ok(client) => info!(
            target: "steam",
            id = client.user().steam_id().raw(),
            "Steam open: friends join this player's games, and this player theirs"
        ),
        Err(why) => info!(target: "steam", why, "no Steam: games are joined by address"),
    }
    // Steam Input, only to ask what each controller is (`steam_pads`).
    if steam::open_input() {
        info!(target: "pad", "Steam Input open: it is asked what the controllers are");
    }
}

pub(crate) fn clear_presence() {
    if let Ok(client) = steam::client() {
        client.friends().clear_rich_presence();
    }
}

/// Steam's join requests, as Join intents from the main menu.
fn joins(
    mut ui: ResMut<Ui>,
    mut intents: ResMut<UiIntents>,
    playing: Option<Res<crate::sim_host::OwnSeat>>,
) {
    let Ok(client) = steam::client() else {
        return;
    };
    let _ = steam::try_pump(client);
    for host in steam::join_requests() {
        if playing.is_some() {
            ui.vm
                .feedback
                .push("Return to the main menu to join a friend's game.".into());
            continue;
        }
        info!(target: "steam", host, "a friend's game, joined from Steam");
        intents.0.push(Intent::Session(SessionIntent::Join {
            address: net::steam_address(host),
            name: steam::persona_name().unwrap_or_else(|| ui::strings::DEFAULT_NAME.into()),
        }));
    }
}

/// How often Steam Input is asked what the controllers are (seconds).
const STEAM_PADS_EVERY: f64 = 0.5;

/// What Steam Input says the controllers are (`pad::SteamPads`), asked
/// every `STEAM_PADS_EVERY` and as a pad connects, and in the run's log as
/// it changes: Steam's list and the kind Automatic takes for Steam's
/// virtual pad, or why Steam gives no answer. Never waits for Steam: while
/// Steam's callbacks run on another thread, it asks on a later frame.
fn steam_pads(
    time: Res<Time>,
    connected: Query<(), Added<Gamepad>>,
    pads: Option<ResMut<crate::pad::SteamPads>>,
    mut asked: Local<Option<f64>>,
) {
    let Some(mut pads) = pads else {
        return;
    };
    let now = time.elapsed_secs_f64();
    let due = asked.is_none_or(|at| now - at >= STEAM_PADS_EVERY) || !connected.is_empty();
    if !due {
        return;
    }
    let Some(heard) = steam::input_types() else {
        return;
    };
    *asked = Some(now);
    let heard = crate::pad::SteamPads { heard };
    if *pads != heard {
        info!(target: "pad", steam = %heard.describe(), "Steam Input reports");
        *pads = heard;
    }
}
