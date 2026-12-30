//! The host's side of the players' own characters in a multi-PC session
//! (docs/superpowers/specs/2026-11-29-multi-pc-coop-design.md). The world
//! keeps the roster of the guests' characters (`sim::world::co_pcs`). This
//! module tells the world who the players are and what the lobby chose,
//! checks the characters a guest's game sends, and answers the views'
//! questions about whose character is whose.
//!
//! - Every game sends a secret id as it joins (`own_secret`,
//!   `net::wire::Credentials::player`): the random id its install keeps in
//!   its settings (`Settings::player_secret`). The host's server gives the
//!   player a hash of it (`sim::PlayerId::of_install`), or of the Steam ID
//!   Steam vouches for, and keeps that id with the player's seat. Clients
//!   see only the hashes, which nobody can join as.
//! - The lobby's choices reach the world as a `Plan` once the world is made
//!   and before its first step (`Plan::apply`). Each refusal the world
//!   gives is told to the player it was for and to the host.
//! - Whenever a player joins, leaves or comes back, and after every load,
//!   the host seats the players in the world again (`reseat`), by orders it
//!   gives in the next tick, so a recording replays them. A load forgets
//!   who sat where, and a save's seat numbers are never used.

use session::portraits::Portraits;
use sim::creation::Creation;
use sim::{EntityState, Kind, PlayerId, Seat, SeatPlayer, SimWorld, Snapshot};
use ui::intent::CharacterDesc;

/// The secret id this game sends the hosts it joins
/// (`net::wire::Credentials::player`): the random id its install keeps in
/// its settings (`Settings::player_secret`), mixed with the saves folder a
/// run names (`KJK_SAVES`). Two games of one install that keep their saves
/// apart are two players, each with an id of its own that does not depend
/// on which joined first. Two games of one install with one saves folder
/// send the same id, and the host refuses the second while the first plays
/// (`net::wire::Refusal::SamePlayer`). A host that hears the player through
/// Steam takes the Steam ID instead. The secret is never shown or logged.
pub fn own_secret() -> u64 {
    let saves = std::env::var_os("KJK_SAVES");
    secret_of(
        crate::settings::Settings::load().player_secret(),
        saves.as_ref().map(|saves| saves.as_encoded_bytes()),
    )
}

/// The secret id of an install whose settings keep `install`, run with the
/// saves folder `saves` if one is named: the install's own id when none
/// is, else a hash of both, never 0.
fn secret_of(install: u64, saves: Option<&[u8]>) -> u64 {
    let Some(saves) = saves.filter(|_| install != 0) else {
        return install;
    };
    let mut hasher = blake3::Hasher::new_derive_key("kjk player secret per saves folder");
    hasher.update(&install.to_le_bytes());
    hasher.update(saves);
    let mut first = [0u8; 8];
    first.copy_from_slice(&hasher.finalize().as_bytes()[..8]);
    u64::from_le_bytes(first).max(1)
}

/// A player in a seat, as the host's server knows them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seated {
    pub seat: Seat,
    pub player: PlayerId,
    pub name: String,
}

/// The players in their seats as the host's server lists them
/// (`net::session::Server::players`).
pub fn seated(players: Vec<(Seat, u64, String)>) -> Vec<Seated> {
    (players.into_iter())
        .map(|(seat, player, name)| Seated {
            seat,
            player: PlayerId(player),
            name,
        })
        .collect()
}

/// What each player is told once the world is made: a refusal goes to the
/// seat it was for, and to the host.
pub type Told = Vec<(Seat, String)>;

/// What the lobby chose about the players' own characters, applied to the
/// world once it is made (`apply`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Plan {
    /// The lobby seats the players' own characters (`Lobby::multi_pc`).
    pub multi_pc: bool,
    /// Every guest in their seat.
    pub players: Vec<Seated>,
    /// The characters guests made in the lobby, by seat.
    pub made: Vec<(Seat, CharacterDesc)>,
    /// The saved characters guests took, by seat and character slot.
    pub claimed: Vec<(Seat, u8)>,
    /// The saved characters the host retired in the lobby, by slot.
    pub retired: Vec<u8>,
}

/// Added to each refusal of a character a player was to play: what the
/// player can do about it.
pub(crate) const CHOOSE_AGAIN: &str =
    "Open the menu and choose Your Character to make or take another.";

/// The words for a creation whose portrait is not a player's.
const NOT_A_PORTRAIT: &str = "That portrait is not one a player's character can have.";
/// The words for a creation whose body is not the one its portrait and
/// class give.
const NOT_THE_BODY: &str = "That body does not go with the portrait and the class chosen.";
/// The words for a creation that cannot be checked because the game's
/// portrait table did not read: the host's and the guest's games both
/// refuse it with these words, and never drop it unsaid.
pub(crate) const NO_PORTRAITS: &str =
    "The game could not read its portrait table, so the character cannot be checked.";

/// `why`, told to `seat` with what the player can do, and to the host with
/// whose it was.
fn tell(told: &mut Told, seat: Seat, why: &str) {
    told.push((seat, format!("{why} {CHOOSE_AGAIN}")));
    if seat != Seat(0) {
        told.push((Seat(0), format!("Player {}: {why}", seat.0 + 1)));
    }
}

impl Plan {
    /// The plan applied to `world`, which has not stepped yet, so the
    /// recording of the session starts from the world as the plan left it.
    /// The world becomes a multi-PC one or not, as the lobby was (`Plan::multi_pc`),
    /// the retired characters go (their worn items to the party's
    /// inventory), and every guest is seated. Each guest is seated without
    /// their own character: a guest who chose a companion keeps their
    /// character parked, and one who chose a character of their own takes
    /// it or makes it next. Every refusal is told (`Told`).
    pub fn apply(&self, world: &mut SimWorld, portraits: Option<&Portraits>) -> Told {
        let mut told = Told::new();
        world.set_multi_pc(self.multi_pc);
        for &slot in &self.retired {
            if let Err(why) = world.retire_pc(slot) {
                told.push((Seat(0), format!("A character was not retired: {why}")));
            }
        }
        for sat in &self.players {
            world.seat_player(sat.seat, Some(sat.player), &sat.name, false);
        }
        for &(seat, slot) in &self.claimed {
            if let Err(why) = world.claim_pc(slot, seat) {
                tell(&mut told, seat, &why.to_string());
            }
        }
        for (seat, desc) in &self.made {
            let made = portraits
                .ok_or(NO_PORTRAITS.to_string())
                .and_then(|portraits| creation(portraits, desc).map_err(str::to_string))
                .and_then(|creation| {
                    (world.spawn_guest_pc(Some(*seat), &creation))
                        .map(drop)
                        .map_err(|why| why.to_string())
                });
            if let Err(why) = made {
                tell(&mut told, *seat, &why);
            }
        }
        told
    }
}

/// The character `desc` describes, as the host checks it: its
/// portrait must be a player's, and its body the one the portrait and the
/// class give (`check`).
pub fn creation(portraits: &Portraits, desc: &CharacterDesc) -> Result<Creation, &'static str> {
    let creation = crate::persona::creation(portraits, desc).ok_or(NOT_A_PORTRAIT)?;
    check(portraits, &creation).map(|()| creation)
}

/// Whether `creation` is one the game's own creation screen could make, as
/// far as the tables the screen uses say. The world checks the rest
/// (`sim::creation::sheet_in`). Its portrait must be a player's of the
/// persona's gender, and its body the one that portrait gives the class.
pub fn check(portraits: &Portraits, creation: &Creation) -> Result<(), &'static str> {
    let persona = &creation.persona;
    let worn = portraits
        .worn(persona, persona.portrait, Some(creation.choices.class))
        .map_err(|_| NOT_A_PORTRAIT)?;
    (worn.appearance == persona.appearance)
        .then_some(())
        .ok_or(NOT_THE_BODY)
}

/// The host's orders that seat the players of `world` again,
/// for each of its `seats`: the player the host's server says sits in it
/// (`players`), or none when no player does. Only a seat whose player
/// changed since the world last heard gets an order
/// (`HostOrder::SeatPlayer`), and each player plays their own character
/// from the seat they sit in now. The host puts the orders in the next
/// tick it steps (`Solo::order`), so a recording replays them. None
/// outside a multi-PC session.
pub fn reseat(world: &SimWorld, seats: u8, players: &[Seated]) -> Vec<sim::action::Action> {
    if !world.multi_pc() {
        return Vec::new();
    }
    let now: &[SeatPlayer] = world.seat_players();
    (0..seats)
        .map(Seat)
        .filter_map(|seat| {
            let wanted = players.iter().find(|sat| sat.seat == seat);
            let sitting = (now.iter())
                .find(|sat| sat.seat == seat)
                .map(|sat| sat.player);
            (wanted.map(|sat| sat.player) != sitting).then(|| {
                sim::action::Action::Host(sim::action::HostOrder::SeatPlayer {
                    seat,
                    player: wanted.map_or(PlayerId::NONE, |sat| sat.player),
                    name: wanted.map_or_else(String::new, |sat| sat.name.clone()),
                    own: true,
                })
            })
        })
        .collect()
}

/// The slot of the guest's character `entity` is (1 to 3); none for any
/// other body, the protagonist's too.
pub fn guest_slot(entity: &EntityState) -> Option<u8> {
    match entity.kind {
        Kind::Avatar(slot) if slot.0 != 0 => Some(slot.0),
        _ => None,
    }
}

/// Whether `entity` is `seat`'s own character: the protagonist for the
/// first seat, the character bound to a guest's seat for a guest
/// (`Snapshot::slot_for_seat`).
pub fn is_own(snapshot: &Snapshot, seat: Seat, entity: &EntityState) -> bool {
    matches!(entity.kind, Kind::Avatar(slot) if snapshot.slot_for_seat(seat) == Some(slot))
}

/// Whether the player in `seat` has a character of their own in the roster
/// of a multi-PC session, bound to their seat or not.
pub fn has_own(snapshot: &Snapshot, seat: Seat) -> bool {
    snapshot.pc_of_seat(seat).is_some()
        || snapshot
            .player_of(seat)
            .is_some_and(|sat| (snapshot.pc_roster.iter()).any(|entry| entry.player == sat.player))
}

use session::lobby::MOST_GUEST_PCS;

/// What the guest in `seat` may play instead of what they play now
/// (`ui::screens::own_character`): a new character while they have none
/// and a slot is free; their own character while no seat plays it; the
/// character of a player who is not in the game, borrowed; and a companion
/// nobody plays. None for the first seat and outside a multi-PC session.
pub fn choices(snapshot: &Snapshot, seat: Seat) -> Option<ui::vm::OwnCharacterView> {
    use ui::vm::{OwnChoice, OwnPick};
    if seat == Seat(0) || !snapshot.multi_pc {
        return None;
    }
    let me = snapshot.player_of(seat).map(|sat| sat.player);
    // The host plays the protagonist, never a character of their own from
    // an earlier session, so theirs may be borrowed.
    let here = |player: PlayerId| {
        (snapshot.seat_players.iter()).any(|sat| sat.player == player && sat.seat != Seat(0))
    };
    let choice = |words: String, pick| OwnChoice {
        words: ui::strings::bytes(&words),
        pick,
    };
    let mut choices = Vec::new();
    if !has_own(snapshot, seat) && snapshot.pc_roster.len() < MOST_GUEST_PCS {
        choices.push(choice(ui::strings::LOBBY_NEW_PC.into(), OwnPick::Create));
    }
    for entry in snapshot
        .pc_roster
        .iter()
        .filter(|entry| entry.seat.is_none())
    {
        let name = sim::persona::of(&snapshot.personas, sim::PcSlot(entry.slot))
            .map_or(entry.name.as_str(), |persona| persona.name.as_str());
        let words = if me == Some(entry.player) {
            ui::strings::own_take(name)
        } else if !here(entry.player) {
            ui::strings::own_borrow(name, &entry.name)
        } else {
            continue;
        };
        choices.push(choice(words, OwnPick::Claim(entry.slot)));
    }
    if crate::leader_view::takes_companion(snapshot, seat).is_some() {
        choices.push(choice(
            ui::strings::OWN_PLAY_COMPANION.into(),
            OwnPick::Companion,
        ));
    }
    Some(ui::vm::OwnCharacterView { choices })
}

#[cfg(feature = "probes")]
pub use probes::probes;

#[cfg(feature = "probes")]
mod probes {
    use super::*;
    use sim::probe::check;

    /// The host's side of the players' own characters
    /// (`kjk sim probes --only "co-op characters"`).
    pub fn probes() -> sim::probe::Checks {
        vec![
            ("co-op characters: an install's id", install_ids()),
            (
                "co-op characters: a refusal reaches its seat",
                refusal_told(),
            ),
            (
                "co-op characters: a world's refusal reaches its seat",
                plan_refused(),
            ),
            ("co-op characters: players seated again", reseated()),
            ("co-op characters: the lobby's plan", plan_applied()),
            (
                "co-op characters: a line names whom it is said to",
                names_told(),
            ),
        ]
    }

    /// A four-seat world of the players' own characters on the arena.
    fn world() -> Result<SimWorld, String> {
        let config = sim::WorldConfig {
            seats: session::lobby::PARTY_PC_SEATS,
            guests: sim::Guests::PartyPcs,
            ..sim::WorldConfig::one_seat()
        };
        let mut world = SimWorld::new(config, sim::Level::arena()).map_err(|e| e.to_string())?;
        world.set_multi_pc(true);
        Ok(world)
    }

    /// The player in `seat` with id `id`, named `name`.
    fn sat(seat: u8, id: u64, name: &str) -> Seated {
        Seated {
            seat: Seat(seat),
            player: PlayerId(id),
            name: name.into(),
        }
    }

    /// A plan whose guest in seat 2 takes a character the save does not
    /// have: the refusal is told to seat 2 and to the host, and the plan
    /// seats both players, who share a name.
    fn plan_refused() -> Result<String, String> {
        let mut world = world()?;
        let plan = Plan {
            multi_pc: true,
            players: vec![sat(1, 7, "Mia"), sat(2, 8, "Mia")],
            claimed: vec![(Seat(2), 3)],
            ..Plan::default()
        };
        let told = plan.apply(&mut world, None);
        let seats: Vec<u8> = told.iter().map(|(seat, _)| seat.0).collect();
        let players: Vec<(u8, u64)> = (world.seat_players().iter())
            .map(|sat| (sat.seat.0, sat.player.0))
            .collect();
        check(
            seats == [2, 0] && players == [(1, 7), (2, 8)],
            format!("told {told:?}, seated {players:?}"),
        )
    }

    /// A four-seat world of the players' own characters on the arena, with
    /// a parked character for each of `owned` (its slot and its player).
    fn world_with(owned: &[(u8, u64)]) -> Result<SimWorld, String> {
        let mut world = world()?;
        let mut snapshot = world.snapshot();
        let protagonist = snapshot
            .avatar(sim::PcSlot::PROTAGONIST)
            .copied()
            .ok_or("the arena has no protagonist")?;
        for &(slot, player) in owned {
            let id = snapshot.take_id().ok_or("no id is left")?;
            snapshot.entities.push(EntityState {
                id,
                kind: Kind::Avatar(sim::PcSlot(slot)),
                ..protagonist
            });
            snapshot.pc_roster.push(sim::PcEntry {
                slot,
                player: PlayerId(player),
                name: format!("player {player}"),
                seat: None,
                doing: sim::PcDoing::Parked,
                hidden: false,
                pending_tier: 0,
            });
        }
        snapshot.entities.sort_by_key(|entity| entity.id);
        let level = world.level().clone();
        world = SimWorld::from_snapshot(&snapshot, level).map_err(|e| e.to_string())?;
        Ok(world)
    }

    /// `world` stepped once, with the host's `orders` in the tick.
    fn step_orders(world: &mut SimWorld, orders: Vec<sim::action::Action>) -> Snapshot {
        let mut input = sim::TickInput::default();
        for seat in 0..session::lobby::PARTY_PC_SEATS {
            input.insert(Seat(seat), sim::Command::default());
        }
        for order in orders {
            input.act(Seat(0), order);
        }
        let tick = world.snapshot().tick + 1;
        sim::step(world, tick, &input, 8, sim::StepReason::Authority)
    }

    /// The slot of the guest's character each of seats 1 to 3 plays, or 0.
    fn played(snapshot: &Snapshot) -> Vec<u8> {
        (1..session::lobby::PARTY_PC_SEATS)
            .map(|seat| snapshot.body(Seat(seat)).and_then(guest_slot).unwrap_or(0))
            .collect()
    }

    /// The players seated after a load, then again with nothing changed,
    /// then after the two guests came back in each other's seats, then
    /// after one more left. Player 7 owns slot 1 and player 8 slot 2. Each
    /// time the host's orders go through a tick, each seat holds the player
    /// the server lists and plays that player's own character, and a seat
    /// nobody sits in holds nobody and plays nothing. Nothing changed gives
    /// no order.
    fn reseated() -> Result<String, String> {
        let mut world = world_with(&[(1, 7), (2, 8)])?;
        let table = |world: &SimWorld| -> Vec<(u8, u64)> {
            (world.seat_players().iter())
                .map(|sat| (sat.seat.0, sat.player.0))
                .collect()
        };
        type Step = (Vec<Seated>, Vec<(u8, u64)>, Vec<u8>, usize);
        let steps: [Step; 4] = [
            (
                vec![sat(0, 1, "host"), sat(1, 7, "Mia"), sat(2, 8, "Kim")],
                vec![(0, 1), (1, 7), (2, 8)],
                vec![1, 2, 0],
                3,
            ),
            (
                vec![sat(0, 1, "host"), sat(1, 7, "Mia"), sat(2, 8, "Kim")],
                vec![(0, 1), (1, 7), (2, 8)],
                vec![1, 2, 0],
                0,
            ),
            (
                vec![sat(0, 1, "host"), sat(1, 8, "Kim"), sat(2, 7, "Mia")],
                vec![(0, 1), (1, 8), (2, 7)],
                vec![2, 1, 0],
                2,
            ),
            (
                vec![sat(0, 1, "host"), sat(2, 7, "Mia")],
                vec![(0, 1), (2, 7)],
                vec![0, 1, 0],
                1,
            ),
        ];
        let mut seen = Vec::new();
        for (players, want, plays, orders) in steps {
            let given = reseat(&world, session::lobby::PARTY_PC_SEATS, &players);
            let count = given.len();
            let snapshot = step_orders(&mut world, given);
            let got = (table(&world), played(&snapshot), count);
            if got != (want.clone(), plays.clone(), orders) {
                return Err(format!(
                    "after {seen:?}: {got:?}, not {:?}",
                    (want, plays, orders)
                ));
            }
            seen.push(got);
        }
        Ok(format!("{seen:?}"))
    }

    /// The name a line of a conversation is filled with, for each seat's
    /// character. Player 7's character in slot 1 is Mia's and player 8's in
    /// slot 2 is Kim's, and the two sit in each other's seats.
    fn names_told() -> Result<String, String> {
        let mut world = world_with(&[(1, 7), (2, 8)])?;
        for (slot, name) in [(0, "Revan"), (1, "Mia"), (2, "Kim")] {
            world.set_persona(sim::persona::Persona {
                slot: sim::PcSlot(slot),
                appearance: 0,
                gender: sim::persona::FEMALE,
                portrait: 0,
                name: name.into(),
            });
        }
        let players = [sat(0, 1, "host"), sat(1, 8, "Kim"), sat(2, 7, "Mia")];
        let orders = reseat(&world, session::lobby::PARTY_PC_SEATS, &players);
        let snapshot = step_orders(&mut world, orders);
        let names: Vec<Option<String>> = (0..3)
            .map(|seat| {
                let body = snapshot.body(Seat(seat))?;
                let to = script_ncs::vm::ObjectId(body.id.0);
                let persona = crate::dialogue_view::Fill::to(&snapshot, to).pc?;
                Some(persona.name.clone())
            })
            .collect();
        check(
            names == ["Revan", "Kim", "Mia"].map(|name| Some(name.to_string())),
            format!("{names:?}"),
        )
    }

    /// What the lobby's plan does to a world with player 7's character in
    /// slot 1 and player 8's in slot 2. A guest who chose a companion is
    /// seated with their character parked. A guest who chose their own
    /// character plays it. A character the host retired is gone, in a
    /// lobby of the players' own characters and in one of companions alone,
    /// and the world's flag is the lobby's either way.
    fn plan_applied() -> Result<String, String> {
        type Want = fn(&mut SimWorld) -> bool;
        let parked: Want = |world| {
            let entry = world.pc_roster().iter().find(|entry| entry.slot == 1);
            entry.is_some_and(|e| e.seat.is_none() && e.doing == sim::PcDoing::Parked)
                && played(&world.snapshot()) == [0, 0, 0]
                && world.multi_pc()
        };
        let plays_own: Want = |world| played(&world.snapshot()) == [1, 0, 0];
        let retired: Want =
            |world| world.multi_pc() && world.pc_roster().iter().all(|entry| entry.slot != 2);
        let off_retired: Want =
            |world| !world.multi_pc() && world.pc_roster().iter().all(|entry| entry.slot != 2);
        let guest = vec![sat(1, 7, "Mia")];
        let cases: [(&str, Plan, Want); 4] = [
            (
                "a companion chosen",
                Plan {
                    multi_pc: true,
                    players: guest.clone(),
                    ..Plan::default()
                },
                parked,
            ),
            (
                "their own character chosen",
                Plan {
                    multi_pc: true,
                    players: guest.clone(),
                    claimed: vec![(Seat(1), 1)],
                    ..Plan::default()
                },
                plays_own,
            ),
            (
                "a retirement",
                Plan {
                    multi_pc: true,
                    players: guest.clone(),
                    retired: vec![2],
                    ..Plan::default()
                },
                retired,
            ),
            (
                "a retirement in a lobby of companions",
                Plan {
                    multi_pc: false,
                    players: guest,
                    retired: vec![2],
                    ..Plan::default()
                },
                off_retired,
            ),
        ];
        let mut lines = Vec::new();
        let mut ok = true;
        for (name, plan, want) in cases {
            let mut world = world_with(&[(1, 7), (2, 8)])?;
            let told = plan.apply(&mut world, None);
            let fine = want(&mut world) && told.is_empty();
            ok &= fine;
            lines.push(format!("{name}: {fine} (told {told:?})"));
        }
        check(ok, lines.join("; "))
    }

    /// A game's secret id is its install's with no saves folder named, and
    /// one of its own for each saves folder, the same each time it is made.
    /// The id the host gives a player is none of these secrets.
    fn install_ids() -> Result<String, String> {
        let install = 0x0123_4567_89ab_cdef;
        let (host, guest) = (Some(&b"host-saves"[..]), Some(&b"player-saves"[..]));
        let secrets = [
            secret_of(install, None),
            secret_of(install, host),
            secret_of(install, guest),
        ];
        let stable = secret_of(install, host) == secrets[1];
        let apart = secrets[0] == install
            && secrets[1] != secrets[0]
            && secrets[2] != secrets[1]
            && secrets[2] != secrets[0];
        let hidden = (secrets.iter()).all(|secret| PlayerId::of_install(*secret).0 != *secret);
        let none = secret_of(0, host) == 0 && PlayerId::of_install(0).is_none();
        check(
            stable && apart && hidden && none,
            format!("stable {stable}, apart {apart}, hidden {hidden}, none for none {none}"),
        )
    }

    /// A refusal is told to the seat it was for, with what to do, and to
    /// the host with whose it was; one for the host is told once.
    fn refusal_told() -> Result<String, String> {
        let mut told = Told::new();
        tell(&mut told, Seat(2), "No room.");
        tell(&mut told, Seat(0), "Not now.");
        let seats: Vec<u8> = told.iter().map(|(seat, _)| seat.0).collect();
        let ok = seats == [2, 0, 0]
            && told[0].1.ends_with(CHOOSE_AGAIN)
            && told[1].1.starts_with("Player 3: No room.");
        check(ok, format!("{told:?}"))
    }
}
