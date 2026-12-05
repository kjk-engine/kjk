//! The co-op lobby on a guest (`docs/superpowers/specs/2026-11-15-coop-lobby-design.md`).
//!
//! The guest's join runs on the session's thread (`net_join::attempt`).
//! After the handshake, a host with a lobby sends its state instead of a
//! welcome. The join thread keeps the connection answered, puts each state
//! the host sends here, and sends what the guest's player chose. The
//! screens read the state each frame (`frame`) and show the lobby screen.
//!
//! When the host starts the game, the lobby screen closes and the loading
//! screen says "The host is loading the game." The join goes on as before:
//! the welcome, the level and the first snapshot follow once the host's
//! world is loaded. When the host closes the lobby, the join ends with the
//! host's reason, which the message screen shows over the main menu. When
//! the guest leaves, the join ends quietly and the main menu opens.

use std::sync::{Mutex, MutexGuard, PoisonError};

use bevy::prelude::*;
use session::lobby::{Lobby, Pick, Playing};
use ui::intent::{Intent, LobbyIntent, LobbyPick};

use crate::ui_view::{Ui, UiIntents};

/// The error a join ends with when its player left the lobby: the flow
/// opens the main menu without a message (`session_flow::finish`).
pub const LEFT: &str = "The player left the co-op lobby.";

/// What the join thread and the screens share.
#[derive(Default)]
struct Bridge {
    /// The lobby as the host last sent it, and this player's slot in it.
    lobby: Option<(u8, Lobby)>,
    /// The host started the game.
    starting: bool,
    /// What this player chose, for the join thread to send.
    outbox: Vec<Chosen>,
}

static BRIDGE: Mutex<Option<Bridge>> = Mutex::new(None);

/// What a guest with no player does in the lobby (`kjk join
/// --lobby-script`, the lobby's three-process run): marks Ready; or first
/// swaps characters with the other guest once one is there, then marks
/// Ready; or first swaps for the main character, then marks Ready.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Script {
    Ready,
    Swap,
    Hero,
}

/// The script, and the companion it swapped for once it did.
static SCRIPT: Mutex<Option<(Script, Option<u8>)>> = Mutex::new(None);

/// This run's guest follows `script` in the lobby.
pub fn script(script: Script) {
    *SCRIPT.lock().unwrap_or_else(PoisonError::into_inner) = Some((script, None));
}

/// What the script does with the lobby as the host sent it: its choices
/// put in the outbox, as a player's would be.
fn scripted(own: u8, lobby: &Lobby, outbox: &mut Vec<Chosen>) {
    let mut script = SCRIPT.lock().unwrap_or_else(PoisonError::into_inner);
    let Some((kind, swapped)) = script.as_mut() else {
        return;
    };
    let own = usize::from(own);
    if *kind == Script::Hero {
        let plays = lobby.playing(own) == Some(Playing::Hero);
        let ready = lobby
            .slots
            .get(own)
            .and_then(Option::as_ref)
            .is_some_and(|slot| slot.ready);
        outbox.push(match plays {
            false if swapped.is_none() => Chosen::Pick {
                pick: Pick::Hero,
                swap: true,
            },
            true if !ready => Chosen::Ready(true),
            _ => return,
        });
        // Asked once: the host's answer comes with the next lobby state.
        *swapped = Some(u8::MAX);
        return;
    }
    if *kind == Script::Swap && swapped.is_none() {
        let theirs = (lobby.seats().into_iter()).find_map(|(slot, _, playing)| match playing {
            Playing::Companion(npc) if slot != own && slot != 0 => Some(npc),
            _ => None,
        });
        if let Some(npc) = theirs {
            *swapped = Some(npc);
            outbox.push(Chosen::Pick {
                pick: Pick::Companion(npc),
                swap: true,
            });
        }
        return;
    }
    let done = swapped.is_none_or(|npc| lobby.playing(own) == Some(Playing::Companion(npc)));
    let ready = lobby
        .slots
        .get(own)
        .and_then(Option::as_ref)
        .is_some_and(|slot| slot.ready);
    if done && !ready {
        outbox.push(Chosen::Ready(true));
    }
}

fn bridge() -> MutexGuard<'static, Option<Bridge>> {
    BRIDGE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The join thread received the host's lobby, with this player's slot.
pub(crate) fn received(slot: u8, lobby: Lobby) {
    let mut shared = bridge();
    let shared = shared.get_or_insert_with(Bridge::default);
    scripted(slot, &lobby, &mut shared.outbox);
    shared.lobby = Some((slot, lobby));
}

/// The host started the game.
pub(crate) fn starting() {
    if let Some(shared) = bridge().as_mut() {
        shared.starting = true;
    }
}

/// The join left the lobby phase: the game began, or the join ended.
pub(crate) fn ended() {
    *bridge() = None;
}

/// What this player chose, as the join thread sends it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Chosen {
    /// The story's character, a companion, a saved Co-PC, or a new Co-PC, and
    /// whether another player plays them (the two swap).
    Pick {
        pick: Pick,
        swap: bool,
    },
    Ready(bool),
    SubmitCharacter(session::lobby::LobbyCharacter),
    Creating(bool),
    Leave,
}

/// The lobby's pick for the screen's.
pub(crate) fn pick_of(pick: LobbyPick) -> Pick {
    match pick {
        LobbyPick::Hero => Pick::Hero,
        LobbyPick::Companion(npc) => Pick::Companion(npc),
        LobbyPick::CustomPc(slot) => Pick::CustomPc(slot),
        LobbyPick::NewPc => Pick::NewPc,
    }
}

/// Whether the player in slot `own` asking for `pick` asks to swap: another
/// player plays it. The story's character always has a player.
pub(crate) fn swaps(lobby: &Lobby, own: u8, pick: Pick) -> bool {
    let wanted = match pick {
        Pick::Hero => Playing::Hero,
        Pick::Companion(npc) => Playing::Companion(npc),
        Pick::CustomPc(slot) => Playing::CustomPc(slot),
        Pick::NewPc => return false,
    };
    (lobby.seats().iter()).any(|(slot, _, playing)| *slot != usize::from(own) && *playing == wanted)
}

/// What this player chose since the join thread last asked.
pub(crate) fn chosen() -> Vec<Chosen> {
    let mut shared = bridge();
    let Some(shared) = shared.as_mut() else {
        return Vec::new();
    };
    std::mem::take(&mut shared.outbox)
}

/// The guest's lobby each frame: a new state shown, the lobby screen
/// opened over the loading screen, this player's choices taken for the join
/// thread, and the screen closed when the host starts the game.
pub(crate) fn frame(world: &mut World) {
    if world.contains_resource::<crate::lobby_host::LobbyHost>() {
        return;
    }
    let (state, starting) = {
        let shared = bridge();
        let Some(shared) = shared.as_ref() else {
            return;
        };
        (shared.lobby.clone(), shared.starting)
    };
    let taken: Vec<Intent> = std::mem::take(&mut world.resource_mut::<UiIntents>().0);
    let mut rest = Vec::new();
    let mut lobby_intents = Vec::new();
    for intent in taken {
        match intent {
            Intent::Lobby(intent) => lobby_intents.push(intent),
            other => rest.push(other),
        }
    }
    world.resource_mut::<UiIntents>().0 = rest;
    let leaving = lobby_intents.contains(&LobbyIntent::Leave);
    let open_chargen = lobby_intents.contains(&LobbyIntent::CreateCharacter);
    let mut ui = world.resource_mut::<Ui>();
    if let Some(shared) = bridge().as_mut() {
        let lobby_ref = shared.lobby.as_ref();
        for intent in lobby_intents {
            match intent {
                LobbyIntent::Choose(pick) => {
                    let pick = pick_of(pick);
                    shared.outbox.push(Chosen::Pick {
                        pick,
                        swap: lobby_ref.is_some_and(|(own, lobby)| swaps(lobby, *own, pick)),
                    });
                }
                LobbyIntent::Ready(on) => shared.outbox.push(Chosen::Ready(on)),
                LobbyIntent::Leave => shared.outbox.push(Chosen::Leave),
                LobbyIntent::CreateCharacter => shared.outbox.push(Chosen::Creating(true)),
                LobbyIntent::Creating(on) => shared.outbox.push(Chosen::Creating(on)),
                LobbyIntent::SubmitCharacter(desc) => {
                    let ch = crate::lobby_host::lobby_character(&desc, ui.assets.as_mut());
                    shared.outbox.push(Chosen::SubmitCharacter(ch));
                }
                _ => {}
            }
        }
    }
    if starting || leaving {
        let ui = &mut *ui;
        if ui.vm.lobby.take().is_some() {
            ui.stack.close("chargen");
            ui.stack.close("lobby");
            ui.vm.session.status = ui::strings::LOBBY_LOADING_HOST.to_string();
        }
        return;
    }
    let Some((slot, lobby)) = state else {
        return;
    };
    if open_chargen {
        let game = match lobby.summary.as_ref().map(|s| s.game) {
            Some(session::lobby::Game::Tsl) => vfs::Game::Kotor2,
            _ => vfs::Game::Kotor1,
        };
        crate::runtime::set_campaign(&mut ui, game);
        let ui = &mut *ui;
        ui.stack.open("chargen:lobby", &ui.vm);
    }
    let ui = &mut *ui;
    ui.vm.lobby = Some(crate::lobby_host::view(&lobby, usize::from(slot)));
    if !ui.stack.has("lobby") {
        ui.stack.open("lobby", &ui.vm);
    }
}
