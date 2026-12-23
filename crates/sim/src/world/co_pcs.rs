//! The guests' own characters in a multi-PC session (Co-PCs,
//! `Guests::PartyPcs`, `docs/superpowers/specs/2026-11-29-multi-pc-coop-design.md`).
//!
//! Each guest's character has a roster entry (`PcEntry`), which is the
//! truth about it: whose character it is (`PcEntry::player`), which seat
//! plays it now (`PcEntry::seat`), what it does (played, following the
//! party on its own mind, or parked out of the area) and whether the story
//! hides it right now. One function makes its body follow the entry
//! (`embody`): every change to an entry goes through it.
//!
//! - A guest's character is `Kind::Avatar(slot)` in the snapshot and carries
//!   `PcSlot(slot)`. Played, it carries `Avatar(seat)` of the seat that
//!   plays it. Following, it carries `Benched(slot)` and its mind follows
//!   the first seat. Out of the area (parked or hidden), it carries
//!   `Benched(slot)` and `Away`.
//! - The host tells the world which player sits in which seat when a
//!   player joins, when one leaves, and after every load: before the first
//!   step with `SimWorld::seat_player`, and after it with an order in a
//!   tick (`HostOrder::SeatPlayer`), which only the first seat may give. A
//!   player seated to play their own character is bound to the entry their
//!   id names, whatever seat they sit in now. A player owns at most one
//!   entry. A seat whose player left,
//!   or a seat the session no longer holds, loses its binding: its
//!   character follows the party until the next area change parks it.
//! - The story hides every guest's character while the first seat plays
//!   another character (`SwitchPlayerCharacter`) and while a minigame
//!   runs. KOTOR's solo mode does not hide them: it only stops the
//!   companions following. A character out of the area waits for a
//!   conversation that holds the world to end before it comes in, and then
//!   stands beside the first seat's body as a party arrival places it.
//! - No seat drives two bodies: a seat that takes a character lets go of
//!   every other one first (`bind`), and of a companion it drives
//!   (`release_seat`).
//! - A body that no seat plays any more ends what only its player could go
//!   on with: its own conversation, its Pazaak match and its trade
//!   (`drivers::let_go`).
//!
//! `world::multi_pc_probes` checks it (`kjk sim probes --only multi_pc`).

use bevy_ecs::prelude::*;
use bevy_ecs::query::Allow;
use sim_world::PcSeats;

use super::{
    Avatar, Away, Benched, Fighting, Id, InCombat, LEADER_SEAT, MAX_PARTY_PCS, Object, PcSlot,
    Player, PlayerSheet, Static,
};
use crate::combat::Fighter;
use crate::combat::sheet::flags;
use crate::input::Seat;
use crate::notice::{Notice, Notices, PcRefusal};
use crate::snapshot::{PcDoing, PcEntry, PlayerId, SeatPlayer, SimId, player_name};

/// The roster of the guests' characters, and who sits in which seat
/// (`Snapshot::multi_pc`, `pc_roster`, `seat_players`).
#[derive(Resource, Default)]
pub(crate) struct PcRoster {
    /// Whether the session is a multi-PC one (`Snapshot::multi_pc`).
    pub on: bool,
    pub entries: Vec<PcEntry>,
    pub players: Vec<SeatPlayer>,
    /// Whether the story hides the guests' characters this step, so one that
    /// is claimed or made later in the step waits too. `hide` works it out
    /// at the start of every step, so no snapshot keeps it.
    pub story_hides: bool,
}

impl PcRoster {
    pub(crate) fn entry(&self, slot: u8) -> Option<&PcEntry> {
        self.entries.iter().find(|entry| entry.slot == slot)
    }

    fn entry_mut(&mut self, slot: u8) -> Option<&mut PcEntry> {
        self.entries.iter_mut().find(|entry| entry.slot == slot)
    }

    /// The player the host says sits in `seat`: none if it said nothing.
    fn player_in(&self, seat: Seat) -> PlayerId {
        self.players
            .iter()
            .find(|sat| sat.seat == seat)
            .map_or(PlayerId::NONE, |sat| sat.player)
    }

    /// Whether `entry` is the own character of the player in `seat`: the
    /// player's id names it, or, for a player the host has not named, the
    /// seat plays an entry no player's id names.
    fn owned_by(&self, entry: &PcEntry, seat: Seat) -> bool {
        match self.player_in(seat) {
            PlayerId::NONE => entry.player.is_none() && entry.seat == Some(seat),
            player => entry.player == player,
        }
    }

    /// The slots bound to `seat`.
    fn bound_to(&self, seat: Seat) -> Vec<u8> {
        self.entries
            .iter()
            .filter(|entry| entry.seat == Some(seat))
            .map(|entry| entry.slot)
            .collect()
    }

    /// The seat bound to each slot's character, as the combat crates read
    /// it (`PcSeats`).
    pub(crate) fn seats(&self) -> PcSeats {
        let mut seats = PcSeats {
            on: self.on,
            ..PcSeats::default()
        };
        for entry in &self.entries {
            if let Some(bound) = seats.seats.get_mut(usize::from(entry.slot)) {
                *bound = entry.seat;
            }
        }
        seats
    }
}

/// The combat crates' copy of the bindings (`PcSeats`) made to match the
/// roster again. Every change to a binding ends in `embody`, which calls
/// this first, and `set_on` calls it for the session's flag. A world made
/// from a snapshot gets its copy in `state::populate_resources`.
fn sync_seats(world: &mut World) {
    let seats = world.resource::<PcRoster>().seats();
    world.insert_resource(seats);
}

/// `entry` unbound from its seat: one played follows the party.
fn unbind(entry: &mut PcEntry) {
    entry.seat = None;
    if entry.doing == PcDoing::Played {
        entry.doing = PcDoing::Following;
    }
}

/// The components of a guest's character's body, and its mind's leader,
/// as `entry` has it (see the module documentation). A world made from a
/// snapshot builds the body this way (`state::sync_entity`), and so does
/// `embody`.
pub(super) fn put_body(em: &mut EntityWorldMut, entry: &PcEntry) {
    let slot = PcSlot(entry.slot);
    let follows = entry.in_world() && entry.played_by().is_none();
    match (entry.in_world(), entry.played_by()) {
        (false, _) => {
            em.remove::<Avatar>();
            em.insert((Benched(slot), Away));
        }
        (true, Some(seat)) => {
            em.remove::<(Benched, Away)>();
            em.insert(Avatar(seat));
        }
        (true, None) => {
            em.remove::<(Avatar, Away)>();
            em.insert(Benched(slot));
        }
    }
    if let Some(mut fighting) = em.get_mut::<Fighting>() {
        let mind = &mut fighting.0.mind;
        mind.driver = None;
        mind.leader = follows.then_some(LEADER_SEAT);
    }
}

/// The persona of the player character `id`. It is kept under the
/// character's slot, whatever seat plays it. `None` for any other body.
pub(super) fn persona_of<'a>(
    personas: &'a super::Personas,
    slots: &Query<(&Id, &PcSlot)>,
    id: SimId,
) -> Option<&'a crate::persona::Persona> {
    let (_, slot) = slots.iter().find(|(of, _)| of.0 == id)?;
    crate::persona::of(&personas.0, *slot)
}

/// The body of the guest's character in `slot`.
fn body_of(world: &mut World, slot: u8) -> Option<Entity> {
    let mut bodies = world.query_filtered::<(Entity, &PcSlot), Allow<Away>>();
    bodies
        .iter(world)
        .find(|(_, at)| at.0 == slot)
        .map(|(entity, _)| entity)
}

/// The body of the guest's character in `slot` made to follow its entry
/// (`put_body`). A seat that now plays it lets go of every other body
/// first (`release_seat`). One that comes into the area stands beside the
/// first seat's body (`place_beside_leader`).
pub(super) fn embody(world: &mut World, slot: u8) {
    sync_seats(world);
    let Some(body) = body_of(world, slot) else {
        return;
    };
    let was_out = world.entity(body).contains::<Away>();
    let waits = was_out && (world.resource::<PcRoster>().story_hides || world_held(world));
    let Some(entry) = world
        .resource_mut::<PcRoster>()
        .entry_mut(slot)
        .map(|entry| {
            entry.hidden |= waits && entry.doing != PcDoing::Parked;
            entry.clone()
        })
    else {
        return;
    };
    if let Some(seat) = entry.played_by() {
        release_seat(world, seat, Some(body));
    }
    let was_played = world.entity(body).get::<Avatar>().map(|avatar| avatar.0);
    let angles = entry
        .played_by()
        .and_then(|seat| world.resource::<super::Inputs>().0.get(seat))
        .map(|command| command.angles);
    let mut em = world.entity_mut(body);
    put_body(&mut em, &entry);
    if entry.played_by() != was_played {
        if let Some(mut fighting) = em.get_mut::<Fighting>() {
            fighting.0.mind.task = crate::combat::ai::Task::Idle;
            fighting.0.target = None;
        }
        super::switch::look_on(&mut em, angles);
    }
    if was_played.is_some() && entry.played_by().is_none() {
        super::drivers::let_go(world, body, crate::script::dialogue::Release::Dropped);
    }
    if was_out && entry.in_world() {
        place_beside_leader(world, body);
    }
}

/// The guest's character in `slot` bound to `seat`, which plays it from
/// now on. A seat is bound to one character, so any other lets go first,
/// one that is out of the area too.
fn bind(world: &mut World, slot: u8, seat: Seat) {
    let mut others = world.resource::<PcRoster>().bound_to(seat);
    others.retain(|other| *other != slot);
    {
        let mut roster = world.resource_mut::<PcRoster>();
        for other in &others {
            if let Some(entry) = roster.entry_mut(*other) {
                unbind(entry);
            }
        }
        if let Some(entry) = roster.entry_mut(slot) {
            entry.seat = Some(seat);
            entry.doing = PcDoing::Played;
        }
    }
    for other in others {
        embody(world, other);
    }
    embody(world, slot);
}

/// Every companion `seat` drives but `keep` goes back to its own mind and
/// is no longer kept for the seat.
fn release_seat(world: &mut World, seat: Seat, keep: Option<Entity>) {
    let mut driven = world.query_filtered::<(Entity, &Fighting), With<Object>>();
    let companions: Vec<Entity> = driven
        .iter(world)
        .filter(|(entity, fighting)| fighting.0.mind.driver == Some(seat) && Some(*entity) != keep)
        .map(|(entity, _)| entity)
        .collect();
    for entity in companions {
        super::drivers::let_go(world, entity, crate::script::dialogue::Release::Dropped);
        let mut companion = world.entity_mut(entity);
        companion.remove::<Avatar>();
        if let Some(mut fighting) = companion.get_mut::<Fighting>() {
            fighting.0.mind.driver = None;
        }
    }
    world
        .resource_mut::<super::drivers::Kept>()
        .0
        .retain(|kept| kept.seat != seat);
}

/// A body's soles (metres) from its box origin (units).
fn soles(origin: [f32; 3]) -> [f32; 3] {
    let up = [origin[0], origin[1], origin[2] + crate::motion::SOLE_Z];
    crate::math::scale(up, collision::UNIT)
}

/// `mover` stood beside the first seat's body, facing its way, where the
/// safe-location search of a party arrival finds room
/// (`install::jump_place` with `install::PARTY`), clear of every other
/// body in the area. With no room found it stands where the first seat's
/// body stands.
fn place_beside_leader(world: &mut World, mover: Entity) {
    let mut seats = world.query::<(Entity, &Avatar, &Player)>();
    let Some((origin, view)) = seats
        .iter(world)
        .find(|(entity, avatar, _)| avatar.0 == LEADER_SEAT && *entity != mover)
        .map(|(_, _, player)| (player.0.origin, player.0.view))
    else {
        return;
    };
    let space = super::strikes::humanoid_space(0.0);
    let mut bodies = world.query::<(Entity, &Player)>();
    let taken: Vec<([f32; 3], f32)> = bodies
        .iter(world)
        .filter(|(entity, _)| *entity != mover)
        .map(|(_, player)| (player.0.origin, 2.0 * space / collision::UNIT))
        .collect();
    let mut objects = world.query::<&Object>();
    let object_states: std::collections::BTreeMap<u32, crate::snapshot::ObjectState> = objects
        .iter(world)
        .map(|object| (object.index, object.state))
        .collect();
    let state_of = |index: u32| {
        object_states
            .get(&index)
            .copied()
            .unwrap_or(crate::snapshot::ObjectState::GONE)
    };
    let level = &world.resource::<Static>().0;
    let rulebook = world.resource::<super::RuleBookRes>().0.clone();
    let states = level.states(
        objects
            .iter(world)
            .map(|object| (object.index, &object.state)),
    );
    let reachable =
        |spot: [f32; 3]| crate::walk::leads_with_rules(level, spot, origin, &state_of, &rulebook);
    let free = level.with(states.as_deref(), |collision| {
        let reach = (space, crate::install::PARTY);
        crate::install::jump_place_reachable(
            level,
            collision,
            soles(origin),
            &taken,
            reach,
            &reachable,
        )
    });
    if let Some(mut player) = world.get_mut::<Player>(mover) {
        let ps = &mut player.0;
        ps.origin = free.unwrap_or(origin);
        ps.velocity = [0.0; 3];
        ps.view = view;
    }
}

/// Whether the story hides the guests' characters now: the first seat
/// plays another character (`switched`), or a minigame runs.
fn story_hides(world: &World, switched: bool) -> bool {
    switched || world.resource::<super::minigame::Minigame>().0.is_some()
}

/// Whether a conversation or a cutscene holds the world now (S1).
fn world_held(world: &World) -> bool {
    world.resource::<super::scene::Held>().world
        || world
            .resource::<super::scripts::Scripts>()
            .state
            .talk
            .party()
            .is_some()
}

/// Each entry's `hidden` worked out again, first in each authority step
/// (`switch::sync`, which knows whether the first seat plays another
/// character): hidden while the story hides the guests' characters, and,
/// for one out of the area, while a conversation holds the world.
pub(super) fn hide(world: &mut World, switched: bool) {
    if !world.resource::<PcRoster>().on {
        return;
    }
    let hides = story_hides(world, switched);
    world.resource_mut::<PcRoster>().story_hides = hides;
    let held = world_held(world);
    let mut away = world.query_filtered::<&PcSlot, (With<Away>, Allow<Away>)>();
    let out: Vec<u8> = away.iter(world).map(|slot| slot.0).collect();
    let mut changed = Vec::new();
    for entry in &mut world.resource_mut::<PcRoster>().entries {
        let waits = held && out.contains(&entry.slot) && entry.doing != PcDoing::Parked;
        let hidden = hides || waits;
        if entry.hidden != hidden {
            entry.hidden = hidden;
            changed.push(entry.slot);
        }
    }
    for slot in changed {
        embody(world, slot);
    }
}

/// The bindings of the seats the session no longer holds let go (see the
/// module documentation), first in each authority step.
pub(super) fn let_go_unheld(world: &mut World, held: u8) {
    let gone: Vec<u8> = world
        .resource::<PcRoster>()
        .entries
        .iter()
        .filter(|entry| entry.seat.is_some_and(|seat| seat.0 >= held))
        .map(|entry| entry.slot)
        .collect();
    for slot in gone {
        if let Some(entry) = world.resource_mut::<PcRoster>().entry_mut(slot) {
            unbind(entry);
        }
        embody(world, slot);
    }
}

/// The host tells the world that `player` sits in `seat` (none: nobody
/// does, the player left), playing their own character there when `own`
/// is set. See `SimWorld::seat_player`.
pub(super) fn seat_player(
    world: &mut World,
    seat: Seat,
    player: Option<PlayerId>,
    name: &str,
    own: bool,
) {
    let player = player.filter(|player| !player.is_none());
    let name = player_name(name);
    let mut changed = Vec::new();
    // The player's own character, which they play from this seat, and the
    // seat that borrowed it until now.
    let mut takes = None;
    let mut borrower = None;
    {
        let mut roster = world.resource_mut::<PcRoster>();
        let before = roster.player_in(seat);
        // The same player in the same seat again changes nothing but the
        // name, so an order given twice does what it did once.
        if let Some(player) = player
            && player == before
        {
            for sat in roster.players.iter_mut().filter(|sat| sat.seat == seat) {
                sat.name = name.clone();
            }
            return;
        }
        let owns_one =
            player.is_some_and(|player| (roster.entries.iter()).any(|e| e.player == player));
        // The seat the player sat in before, if it moved.
        let moved_from = player.and_then(|player| {
            (roster.players.iter())
                .find(|sat| sat.player == player && sat.seat != seat)
                .map(|sat| sat.seat)
        });
        roster
            .players
            .retain(|sat| sat.seat != seat && player.is_none_or(|player| sat.player != player));
        // The seats whose characters are no longer played from them: the
        // one the player left, and this one when its player left or another
        // player sat down in it. A seat nobody was named for keeps what it
        // plays, which becomes its new player's (`claim` with no player).
        let mut lost: Vec<Seat> = moved_from.into_iter().collect();
        if player.is_none() || (!before.is_none() && player != Some(before)) {
            lost.push(seat);
        }
        for entry in &mut roster.entries {
            if entry.seat.is_some_and(|at| lost.contains(&at)) {
                unbind(entry);
                changed.push(entry.slot);
            } else if let Some(player) = player
                && before.is_none()
                && !owns_one
                && entry.seat == Some(seat)
                && entry.player.is_none()
            {
                entry.player = player;
                entry.name = name.clone();
            }
        }
        if let Some(player) = player {
            roster.players.push(SeatPlayer {
                seat,
                player,
                name: name.clone(),
            });
            roster.players.sort_by_key(|sat| sat.seat);
            if let Some(entry) = roster.entries.iter_mut().find(|e| e.player == player) {
                entry.name = name;
                if own && seat != LEADER_SEAT {
                    borrower = entry.seat.filter(|by| *by != seat);
                    takes = Some(entry.slot);
                }
            }
        }
    }
    for slot in changed {
        embody(world, slot);
    }
    if let Some(slot) = takes {
        bind(world, slot, seat);
    }
    if let Some(borrower) = borrower {
        taken_back(world, borrower);
    }
}

/// The seat `borrower` lost the character it borrowed, because its own
/// player took it back. The borrower's own character, if it has one that
/// no seat plays, is bound to the seat again. Otherwise the borrower is
/// told (`Notice::PcTakenBack`), and their game offers them the choice of
/// what to play, since they have no character of their own.
fn taken_back(world: &mut World, borrower: Seat) {
    let own = {
        let roster = world.resource::<PcRoster>();
        let player = roster.player_in(borrower);
        (roster.entries.iter())
            .find(|entry| !player.is_none() && entry.player == player && entry.seat.is_none())
            .map(|entry| entry.slot)
    };
    match own {
        Some(slot) => bind(world, slot, borrower),
        None => world
            .resource_mut::<Notices>()
            .0
            .push((borrower, Notice::PcTakenBack)),
    }
}

/// The first seat's own character (the story's protagonist): its sheet
/// and where it stands.
fn protagonist(
    world: &mut World,
) -> Option<(SimId, crate::combat::Sheet, crate::motion::MotionState)> {
    let mut pcs = world.query_filtered::<(&Id, &PcSlot, &PlayerSheet, &Player), Allow<Away>>();
    pcs.iter(world)
        .find(|(_, slot, ..)| **slot == PcSlot::PROTAGONIST)
        .map(|(id, _, sheet, player)| (id.0, sheet.0, player.0))
}

/// The classes the character `who` took up after their first, for which
/// each guest may pick one too (`PcEntry::pending_tier`): a KOTOR player
/// who became a Jedi, or a KOTOR 2 player with a prestige class.
fn later_classes(state: &crate::script::State, who: SimId) -> u8 {
    let career = state.careers.get(&who.0).map_or(0, Vec::len);
    u8::try_from(career.saturating_sub(1)).unwrap_or(u8::MAX)
}

/// A new guest's character made by `creation` in the lowest free slot,
/// played by `seat` if one is given (else parked), and owned by the player
/// the host says sits there. See `SimWorld::spawn_guest_pc`.
pub(super) fn spawn(
    world: &mut World,
    seat: Option<Seat>,
    creation: &crate::creation::Creation,
) -> Result<SimId, PcRefusal> {
    let roster = world.resource::<PcRoster>();
    if !roster.on {
        return Err(PcRefusal::NotMultiPc);
    }
    if seat == Some(LEADER_SEAT) {
        return Err(PcRefusal::FirstSeat);
    }
    if let Some(seat) = seat
        && roster
            .entries
            .iter()
            .any(|entry| roster.owned_by(entry, seat))
    {
        return Err(PcRefusal::HasOne);
    }
    let player = seat.map_or(PlayerId::NONE, |seat| roster.player_in(seat));
    let name = seat
        .and_then(|seat| roster.players.iter().find(|sat| sat.seat == seat))
        .map_or_else(
            || player_name(&creation.persona.name),
            |sat| sat.name.clone(),
        );
    let entered: Vec<u8> = roster.entries.iter().map(|entry| entry.slot).collect();
    // A slot is free when no entry names it and no body carries it: a body
    // of the slot from a session before this one, which no entry names yet,
    // keeps its slot.
    let slot = (1..MAX_PARTY_PCS)
        .find(|slot| !entered.contains(slot) && body_of(world, *slot).is_none())
        .ok_or(PcRefusal::NoSlot)?;
    let level = world.resource::<Static>().0.clone();
    let classes = level
        .scripts()
        .map(|library| library.classes().clone())
        .filter(|classes| !classes.classes.is_empty())
        .ok_or(PcRefusal::Creation)?;
    let (hero, protagonist, motion) = protagonist(world).ok_or(PcRefusal::NoSuchCharacter)?;
    let (mut made, career, unspent) =
        crate::creation::sheet_in(&classes, level.game(), creation, protagonist.faction)
            .map_err(|_| PcRefusal::Creation)?;
    // Alignment is the party's (shared alignment), and so are the test's aids.
    made.good_evil = protagonist.good_evil;
    made.flags |= protagonist.flags & (flags::TSL | flags::IMMORTAL | flags::MIGHTY);
    let mut fighter = Fighter::of(&made);
    fighter.stance_set = super::stances::made_with(
        world.resource::<super::Rules>().0,
        &level,
        super::stances::SEAT,
    );
    let id = {
        let mut next = world.resource_mut::<super::NextId>();
        let id = SimId(next.0);
        next.0 += 1;
        id
    };
    let pending_tier = {
        let mut scripts = world.resource_mut::<super::scripts::Scripts>();
        let state = &mut scripts.state;
        state.careers.insert(id.0, career);
        if unspent > 0 {
            state.unspent.insert(id.0, unspent);
        }
        let (saber, robe) = (state.pc_saber_mirrored, state.pc_robe_mirrored);
        if let Some(library) = level.scripts() {
            crate::script::items::grant_mirrored_pc_gear(state, library.items(), saber, robe, 1);
        }
        later_classes(state, hero)
    };
    let mut persona = creation.persona.clone();
    persona.slot = PcSlot(slot);
    crate::persona::put(
        std::sync::Arc::make_mut(&mut world.resource_mut::<super::Personas>().0),
        persona,
    );
    world.spawn((
        Id(id),
        PcSlot(slot),
        Player(motion),
        Fighting(fighter),
        PlayerSheet(made),
        Benched(PcSlot(slot)),
        Away,
    ));
    // Out of the area as it is made: `embody` leaves it there while the
    // story or a conversation keeps it out.
    {
        let mut roster = world.resource_mut::<PcRoster>();
        roster.entries.push(PcEntry {
            slot,
            player,
            name,
            seat: None,
            doing: PcDoing::Parked,
            hidden: false,
            pending_tier,
        });
        roster.entries.sort_by_key(|entry| entry.slot);
    }
    match seat {
        Some(seat) => bind(world, slot, seat),
        None => embody(world, slot),
    }
    Ok(id)
}

/// `seat` plays the guest's character in `slot`. See `SimWorld::claim_pc`.
pub(super) fn claim(world: &mut World, slot: u8, seat: Seat) -> Result<(), PcRefusal> {
    let borrower = {
        let mut roster = world.resource_mut::<PcRoster>();
        if !roster.on {
            return Err(PcRefusal::NotMultiPc);
        }
        if seat == LEADER_SEAT {
            return Err(PcRefusal::FirstSeat);
        }
        let player = roster.player_in(seat);
        let name = (roster.players.iter())
            .find(|sat| sat.seat == seat)
            .map(|sat| sat.name.clone());
        let entry = roster.entry(slot).ok_or(PcRefusal::NoSuchCharacter)?;
        let owner = !player.is_none() && entry.player == player;
        if !owner {
            if let Some(by) = entry.seat.filter(|by| *by != seat) {
                return Err(PcRefusal::Taken { by });
            }
            let owner_here = !entry.player.is_none()
                && (roster.players.iter()).any(|sat| {
                    // The host plays the protagonist, never a character
                    // of their own from an earlier session.
                    sat.player == entry.player && sat.seat != seat && sat.seat != LEADER_SEAT
                });
            if owner_here {
                return Err(PcRefusal::OwnerHere);
            }
        }
        // A character no player's id names becomes the claimer's, unless
        // the claimer has one of their own already: a player owns at most
        // one character, so it is then a loan. Another player's character
        // stays theirs (a loan too).
        let owns_one = !player.is_none() && (roster.entries.iter()).any(|e| e.player == player);
        let entry = roster.entry_mut(slot).ok_or(PcRefusal::NoSuchCharacter)?;
        // The owner takes their character back from a seat it was lent to.
        let borrower = entry.seat.filter(|by| *by != seat);
        if entry.player.is_none() && !player.is_none() && !owns_one {
            entry.player = player;
            entry.name = name.unwrap_or_else(String::new);
        }
        borrower
    };
    bind(world, slot, seat);
    if let Some(borrower) = borrower {
        taken_back(world, borrower);
    }
    Ok(())
}

/// The session made a multi-PC one, or not (`SimWorld::set_multi_pc`).
/// Turned on, every body of a guest seat that the roster does not list
/// (a guest's own body from a session in which each guest played a body
/// of their own, `Guests::Avatars`) becomes a parked roster entry of no
/// player, with its sheet, career and gear kept. A player who claims it
/// then owns it, and no new character is made in its slot.
///
/// The save may be one the protagonist played on alone, so what they
/// already have counts as unlocked for the guests: their later classes
/// (`later_classes`), and a basic lightsaber or robe each new guest's
/// character then starts with.
fn set_on(world: &mut World, on: bool) {
    world.resource_mut::<PcRoster>().on = on;
    sync_seats(world);
    if !on {
        return;
    }
    let mut bodies = world.query_filtered::<(&Id, &PcSlot), Allow<Away>>();
    let mut slots: Vec<(u8, SimId)> = (bodies.iter(world))
        .map(|(id, slot)| (slot.0, id.0))
        .filter(|(slot, _)| (1..MAX_PARTY_PCS).contains(slot))
        .collect();
    slots.sort_unstable();
    let hero = protagonist(world).map(|(id, ..)| id);
    let library = world.resource::<Static>().0.scripts().cloned();
    let tiers: Vec<(u8, u8)> = {
        let mut scripts = world.resource_mut::<super::scripts::Scripts>();
        let state = &mut scripts.state;
        if let (Some(hero), Some(library)) = (hero, &library) {
            crate::script::items::note_mirrored_pc_gear(state, library.items(), hero.0);
        }
        let first = hero.map_or(0, |hero| later_classes(state, hero));
        (slots.iter())
            .map(|&(slot, id)| (slot, first.saturating_sub(later_classes(state, id))))
            .collect()
    };
    let adopted: Vec<u8> = {
        let mut roster = world.resource_mut::<PcRoster>();
        let new: Vec<(u8, u8)> = (tiers.into_iter())
            .filter(|(slot, _)| roster.entry(*slot).is_none())
            .collect();
        for &(slot, pending_tier) in &new {
            roster.entries.push(PcEntry {
                slot,
                player: PlayerId::NONE,
                name: String::new(),
                seat: None,
                doing: PcDoing::Parked,
                hidden: false,
                pending_tier,
            });
        }
        roster.entries.sort_by_key(|entry| entry.slot);
        new.into_iter().map(|(slot, _)| slot).collect()
    };
    for slot in adopted {
        embody(world, slot);
    }
}

/// The parked guest's character in `slot` retired for good, which frees
/// its slot. See `SimWorld::retire_pc`.
pub(super) fn retire(world: &mut World, slot: u8) -> Result<(), PcRefusal> {
    let entry = world
        .resource::<PcRoster>()
        .entry(slot)
        .cloned()
        .ok_or(PcRefusal::NoSuchCharacter)?;
    if entry.doing != PcDoing::Parked || entry.seat.is_some() {
        return Err(PcRefusal::NotParked);
    }
    let body = body_of(world, slot).ok_or(PcRefusal::NoSuchCharacter)?;
    let id = world
        .get::<Id>(body)
        .map(|id| id.0)
        .ok_or(PcRefusal::NoSuchCharacter)?;
    {
        let mut scripts = world.resource_mut::<super::scripts::Scripts>();
        let state = &mut scripts.state;
        // What it wears and carries goes to the party, plot items too.
        for item in state.items.ids_held_by(id.0) {
            if let Some(mut held) = state.items.get_mut(&item) {
                held.holder = crate::inventory::PARTY;
                held.slot = None;
            }
        }
        state.careers.remove(&id.0);
        state.unspent.remove(&id.0);
    }
    std::sync::Arc::make_mut(&mut world.resource_mut::<super::Personas>().0)
        .retain(|persona| persona.slot != PcSlot(slot));
    world.despawn(body);
    world
        .resource_mut::<PcRoster>()
        .entries
        .retain(|entry| entry.slot != slot);
    Ok(())
}

/// The acting body of `seat`, a guest, stood beside the first seat's body
/// (`Action::WarpToLeader`): refused in combat, for a downed body, and
/// while a conversation or a cutscene holds the world or the body.
fn warp(world: &mut World, seat: Seat) -> Result<(), Notice> {
    if world.resource::<InCombat>().0 {
        return Err(Notice::InCombat);
    }
    let mut bodies = world.query::<(Entity, &Id, &Avatar, &Fighting)>();
    let (body, id, standing) = bodies
        .iter(world)
        .find(|(.., avatar, _)| avatar.0 == seat)
        .map(|(entity, id, _, fighting)| (entity, id.0, fighting.0.alive()))
        .ok_or(Notice::PcRefused(PcRefusal::NoSuchCharacter))?;
    if !standing {
        return Err(Notice::PcRefused(PcRefusal::Downed));
    }
    let talk = &world.resource::<super::scripts::Scripts>().state.talk;
    if world_held(world) || talk.holding(script_ncs::vm::ObjectId(id.0)).is_some() {
        return Err(Notice::PcRefused(PcRefusal::NotNow));
    }
    place_beside_leader(world, body);
    Ok(())
}

/// The seats' orders about their own characters this step: making one,
/// claiming one, and warping to the first seat. A refusal is told to the
/// seat that gave the order (`Notice::PcRefused`, or `Notice::InCombat`).
/// Only a seat the session holds that sent a command this step is heard.
pub(super) fn act(world: &mut World, inputs: &crate::input::TickInput, held: u8) {
    use crate::action::{Action, HostOrder};
    // The host's orders first, so a player who sits down this step is
    // seated before their own orders are heard. Only the first seat gives
    // them; any other seat is told no.
    for (seat, action) in inputs.actions() {
        let Action::Host(order) = action else {
            continue;
        };
        if *seat != LEADER_SEAT {
            let refused = Notice::PcRefused(PcRefusal::HostOnly);
            world.resource_mut::<Notices>().0.push((*seat, refused));
            continue;
        }
        match order {
            HostOrder::SeatPlayer {
                seat,
                player,
                name,
                own,
            } => seat_player(world, *seat, Some(*player), name, *own),
        }
    }
    let orders: Vec<(Seat, Action)> = inputs
        .actions()
        .iter()
        .filter(|(seat, action)| {
            seat.0 < held
                && inputs.get(*seat).is_some()
                && matches!(
                    action,
                    Action::CreateCharacter { .. } | Action::ClaimPc { .. } | Action::WarpToLeader
                )
        })
        .cloned()
        .collect();
    for (seat, action) in orders {
        let refused = match (seat, action) {
            (LEADER_SEAT, _) => Err(Notice::PcRefused(PcRefusal::FirstSeat)),
            (_, Action::CreateCharacter { creation }) => spawn(world, Some(seat), &creation)
                .map(|_| ())
                .map_err(Notice::PcRefused),
            (_, Action::ClaimPc { slot }) => claim(world, slot, seat).map_err(Notice::PcRefused),
            (_, Action::WarpToLeader) => warp(world, seat),
            _ => Ok(()),
        };
        if let Err(notice) = refused {
            world.resource_mut::<Notices>().0.push((seat, notice));
        }
    }
}

/// Every guest's character that no seat plays now parked, as an area
/// change parks it (`install::assemble`): one that followed the party
/// because its player left does not come along.
pub(crate) fn park_unbound(roster: &mut [PcEntry]) {
    for entry in roster.iter_mut().filter(|entry| entry.seat.is_none()) {
        entry.doing = PcDoing::Parked;
    }
}

/// Every binding of a roster cleared and every character parked, as a
/// load from a save leaves them (`Save::world`): nobody sits anywhere yet,
/// and the host binds the players again (`SimWorld::seat_player`).
pub(crate) fn unbind_all(roster: &mut [PcEntry], players: &mut Vec<SeatPlayer>) {
    players.clear();
    for entry in roster.iter_mut() {
        entry.seat = None;
        entry.hidden = false;
    }
    park_unbound(roster);
}

/// At most one body plays each guest seat (`Avatar`): checked in debug
/// builds after every assignment, and by the probes.
pub(crate) fn seats_played_once(world: &mut World) -> Result<(), String> {
    let mut avatars = world.query_filtered::<&Avatar, Allow<Away>>();
    let mut seats: Vec<u8> = avatars.iter(world).map(|avatar| avatar.0.0).collect();
    seats.sort_unstable();
    match seats
        .windows(2)
        .find(|pair| pair[0] == pair[1] && pair[0] != LEADER_SEAT.0)
    {
        Some(pair) => Err(format!("seat {} plays two bodies", pair[0])),
        None => Ok(()),
    }
}

impl super::SimWorld {
    /// Whether the session is a multi-PC one (`Snapshot::multi_pc`).
    pub fn multi_pc(&self) -> bool {
        self.world.resource::<PcRoster>().on
    }

    /// Makes the session a multi-PC one, or not, as the host's lobby chose
    /// before the world's first step. Turned on for a save in which each
    /// guest played a body of their own, each such body becomes a parked
    /// character of no player, which a player may claim and so own.
    pub fn set_multi_pc(&mut self, on: bool) {
        set_on(&mut self.world, on);
    }

    /// The guests' characters, by slot (`Snapshot::pc_roster`).
    pub fn pc_roster(&self) -> &[PcEntry] {
        &self.world.resource::<PcRoster>().entries
    }

    /// Which player the host said sits in which seat, by seat
    /// (`Snapshot::seat_players`).
    pub fn seat_players(&self) -> &[SeatPlayer] {
        &self.world.resource::<PcRoster>().players
    }

    /// The host tells the world that `player` sits in `seat`, named `name`
    /// (cut to `PLAYER_NAME_BYTES`); `None` when the seat's player left.
    /// This is one decision about the seat: with `own` set, a player whose
    /// id names a roster entry plays that character from this seat at once,
    /// taking it back from a seat it was lent to. That seat plays its own
    /// player's character again if it has one, and is told otherwise
    /// (`Notice::PcTakenBack`). Without `own` the player plays something
    /// else (a companion chosen in the lobby) and their character stays
    /// parked until they claim it. A seat whose player left or changed lets
    /// its character go: it follows the party until the next area change
    /// parks it. The same player told again for the same seat changes
    /// nothing. Clients never say who they are. The host calls this as it
    /// makes a world, before the first step; once the world steps, the
    /// host gives the same order in a tick (`HostOrder::SeatPlayer`), so a
    /// recording replays it.
    pub fn seat_player(&mut self, seat: Seat, player: Option<PlayerId>, name: &str, own: bool) {
        seat_player(&mut self.world, seat, player, name, own);
    }

    /// A new guest's character made by `creation` in the lowest free slot
    /// (1 to 3), owned by the player the host says sits in `seat`
    /// (`seat_player`) and played from `seat`; with no seat it is made
    /// parked. Refused outside a multi-PC session, for the first seat, when
    /// the seat's player already has a character, when no slot is free, and
    /// for a creation the game's own creation screen would not make
    /// (`creation::sheet_in`). The character comes into the area beside the
    /// first seat once no conversation holds the world. It takes the
    /// protagonist's alignment and the party's second-class unlocks, and the
    /// party is given its mirrored lightsaber and robe.
    pub fn spawn_guest_pc(
        &mut self,
        seat: Option<Seat>,
        creation: &crate::creation::Creation,
    ) -> Result<SimId, PcRefusal> {
        spawn(&mut self.world, seat, creation)
    }

    /// `seat` plays the guest's character in `slot`. Its own player's claim
    /// always succeeds, and takes the character back from a seat it was
    /// lent to (see `seat_player` for what that seat then plays). Anyone
    /// else's claim is refused for the first seat, for an empty slot, while
    /// another seat plays it, and while its own player is in the game at
    /// another seat (`PcRefusal::OwnerHere`). The seat lets go of any other
    /// body it plays first. A character of another player stays theirs (a
    /// loan). One no player's id names becomes the claimer's, unless the
    /// claimer owns a character already: a player owns at most one, so it
    /// is then a loan.
    pub fn claim_pc(&mut self, slot: u8, seat: Seat) -> Result<(), PcRefusal> {
        claim(&mut self.world, slot, seat)
    }

    /// The parked guest's character in `slot` retired for good, which frees
    /// its slot: what it wears goes to the party's inventory (plot items
    /// too), and its body, roster entry, persona and career are gone.
    /// Refused unless it is parked with no seat bound to it.
    pub fn retire_pc(&mut self, slot: u8) -> Result<(), PcRefusal> {
        retire(&mut self.world, slot)
    }

    /// Whether at most one body plays each guest seat (`Avatar`), as the
    /// debug builds check after every assignment. A probe that steps a
    /// world from outside the sim asks it after each step.
    pub fn seats_played_once(&mut self) -> Result<(), String> {
        seats_played_once(&mut self.world)
    }
}
