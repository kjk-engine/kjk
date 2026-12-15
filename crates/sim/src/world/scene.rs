//! Scene mode (`docs/DIALOGUE.md`): while a conversation holds
//! the world (S1), the area runs on KOTOR's rules rather than JA's. Every
//! creature fights as a scene's fighter, companions keep no formation, and
//! party members use nothing and roll no attacks (S4, `minds`, `interact`,
//! the scripts' queue). Nothing is paused, and nothing is restored when it
//! ends.

use bevy_ecs::prelude::*;
use script_ncs::vm::ObjectId;
use sim_world::{
    BashableRegard, ConversationHold, FactionReputation, PartyLeader, SceneHeld, SceneStrike,
    SceneStrikes, ShootableMines,
};

use super::{Avatar, Id, Talking, acting_body};
use crate::combat::saber::SaberRules;
use crate::input::{Seat, buttons};
use crate::script::dialogue::Told;
use crate::snapshot::SimId;

#[cfg(feature = "probes")]
#[allow(
    clippy::disallowed_methods,
    reason = "checks and traces set up their own cases on one machine"
)]
pub mod probes;

/// Whether a conversation holds the world (S1): a party one, or one holding
/// every seat's body (`seat_bodies`, from `seat_bodies`).
pub(crate) fn held(talking: &Talking, seat_bodies: &[ObjectId]) -> bool {
    talking.0.holds_world(seat_bodies)
}

pub(crate) use sim_world::SceneHeld as Held;

fn to_object_host(host: [Option<SimId>; 2]) -> [ObjectId; 2] {
    host.map(|id| id.map_or(ObjectId::INVALID, |id| ObjectId(id.0)))
}

fn from_object_host(host: [ObjectId; 2]) -> [Option<SimId>; 2] {
    host.map(|id| (id != ObjectId::INVALID).then_some(SimId(id.0)))
}

pub(crate) trait HeldExt {
    fn from_snapshot(snapshot: &crate::Snapshot, party: &crate::script::party::Party) -> Held;
    fn talks(&self, talking: &Told, id: SimId) -> bool;
    fn scene(&self, talking: &Told, id: SimId) -> bool;
    fn saber_rules(&self, talking: &Told, id: SimId, rules: SaberRules) -> SaberRules;
}

impl HeldExt for Held {
    fn from_snapshot(snapshot: &crate::Snapshot, party: &crate::script::party::Party) -> Held {
        let lent = super::lent(party);
        let seat_0 = snapshot
            .entities
            .iter()
            .find(|e| e.kind == crate::Kind::Avatar(super::LEADER_SEAT))
            .map(|e| e.id);
        let host = super::host_bodies(seat_0, lent);
        let world = !snapshot.talk.conversations.is_empty() && {
            let avatars = snapshot.entities.iter().filter_map(|e| match e.kind {
                crate::Kind::Avatar(seat) => Some((seat, e.id)),
                _ => None,
            });
            let seats = seat_bodies(avatars, lent);
            snapshot.talk.holds_world(&seats)
        };
        SceneHeld {
            world,
            world_conversations: snapshot.world_conversations,
            host: from_object_host(host),
        }
    }

    /// Whether `id` takes part in a conversation under way (`Told::with`).
    fn talks(&self, talking: &Told, id: SimId) -> bool {
        talking
            .with(ObjectId(id.0), to_object_host(self.host))
            .is_some()
    }

    /// Whether `id` plays by KOTOR's rules (S1, S4).
    fn scene(&self, talking: &Told, id: SimId) -> bool {
        self.world || self.talks(talking, id)
    }

    /// The saber rules `id` plays by: the session's (`rules`), but JA's in a
    /// scene (`scene`), whatever the session's.
    fn saber_rules(&self, talking: &Told, id: SimId, rules: SaberRules) -> SaberRules {
        if self.scene(talking, id) {
            SaberRules::Ja
        } else {
            rules
        }
    }
}

/// Syncs the thin `sim_world` views (`ConversationHold`, `PartyLeader`,
/// `FactionReputation`, `BashableRegard`, `ShootableMines`, `SceneStrikes`)
/// from `Talking` and `scripts.state`.
#[allow(clippy::too_many_arguments)]
pub(super) fn sync_world_views(
    talking: &Told,
    host: [Option<SimId>; 2],
    state: &crate::script::State,
    talk_hold: &mut ConversationHold,
    party_leader: &mut PartyLeader,
    reputation: &mut FactionReputation,
    regard_factions: &mut BashableRegard,
    shootable_mines: &mut ShootableMines,
    scene_strikes: &mut SceneStrikes,
) {
    talk_hold.speakers.clear();
    if !talking.conversations.is_empty() {
        let host_ids = to_object_host(host);
        for c in &talking.conversations {
            let mut push = |id: ObjectId| {
                if id != ObjectId::INVALID {
                    talk_hold.speakers.push(SimId(id.0));
                }
            };
            push(c.owner);
            push(c.speaker);
            push(c.listener);
            for &joined in &c.joined {
                push(joined);
            }
            if host_ids.contains(&c.listener) {
                push(c.pc);
            }
        }
        talk_hold.speakers.sort_unstable();
        talk_hold.speakers.dedup();
    }
    party_leader.0 = super::lent(&state.party);
    reputation.0 = state.reputation.clone();
    regard_factions.0.clone_from(&state.factions);
    shootable_mines.0.clear();
    for mine in state.door_mines.values() {
        shootable_mines.0.insert(mine.mine);
    }
    scene_strikes.entries.clear();
    scene_strikes.removed.clear();
    scene_strikes
        .entries
        .extend(state.strikes.iter().map(|strike| SceneStrike {
            by: SimId(strike.by.0),
            target: SimId(strike.target.0),
            amount: strike.amount,
            answer: strike.answer,
            landed: strike.landed,
        }));
    scene_strikes.passive_intents.clear();
    for (&id, intent) in &state.intents {
        if intent.passive {
            scene_strikes.passive_intents.insert(SimId(id));
        }
    }
}

type WorldViews<'w> = (
    Res<'w, Talking>,
    Res<'w, super::scripts::Scripts>,
    Res<'w, Held>,
    ResMut<'w, ConversationHold>,
    ResMut<'w, PartyLeader>,
    ResMut<'w, FactionReputation>,
    ResMut<'w, BashableRegard>,
    ResMut<'w, ShootableMines>,
    ResMut<'w, SceneStrikes>,
);

/// Brings the combat views of the script state up to date between steps.
/// Loading a save or a replay sets the script state after the world is
/// built, and entering a module clears its strikes and conversations. Both
/// happen outside the schedule, so `hold` has not yet run for the new state.
#[allow(clippy::type_complexity)]
pub(super) fn resync_world_views(world: &mut World) {
    let mut views: bevy_ecs::system::SystemState<WorldViews<'static>> =
        bevy_ecs::system::SystemState::new(world);
    let Ok((
        talking,
        scripts,
        held,
        mut talk_hold,
        mut party_leader,
        mut reputation,
        mut regard_factions,
        mut shootable_mines,
        mut scene_strikes,
    )) = views.get_mut(world)
    else {
        return;
    };
    sync_world_views(
        &talking.0,
        held.host,
        &scripts.state,
        &mut talk_hold,
        &mut party_leader,
        &mut reputation,
        &mut regard_factions,
        &mut shootable_mines,
        &mut scene_strikes,
    );
}

/// `Held` from the conversations as they stand and the bodies of the seats
/// (their avatars and the companion leading).
///
/// While a conversation holds the world, the game's own combat runs in
/// place of an active mod's (`ActiveSimModes::combat_action_replaced_now`).
/// When the conversation lets the world go, the combat actions go back to
/// the mod. Every fighter's moves under way then stop, and every bolt in
/// flight is gone at the next step that runs, as at a switch of modes
/// (`modes::mode_switch`).
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(super) fn hold(
    talking: Res<Talking>,
    scripts: Res<super::scripts::Scripts>,
    modes: Res<super::modes::ActiveSimModes>,
    avatars: Query<(&Id, &Avatar)>,
    mut fighters: Query<&mut super::Fighting>,
    mut bolts: Query<&mut super::Lifetime, With<super::Bolt>>,
    mut held: ResMut<Held>,
    (
        mut talk_hold,
        mut party_leader,
        mut reputation,
        mut regard_factions,
        mut shootable_mines,
        mut scene_strikes,
    ): (
        ResMut<ConversationHold>,
        ResMut<PartyLeader>,
        ResMut<FactionReputation>,
        ResMut<BashableRegard>,
        ResMut<ShootableMines>,
        ResMut<SceneStrikes>,
    ),
) {
    let was_held = held.world;
    let lent = super::lent(&scripts.state.party);
    let seat_0 = avatars
        .iter()
        .find(|(_, avatar)| avatar.0 == super::LEADER_SEAT)
        .map(|(id, _)| id.0);
    held.host = from_object_host(super::host_bodies(seat_0, lent));
    held.world = !talking.0.conversations.is_empty() && {
        let seats = seat_bodies(avatars.iter().map(|(id, avatar)| (avatar.0, id.0)), lent);
        self::held(&talking, &seats)
    };
    if !was_held && held.world {
        held.world_conversations = held.world_conversations.wrapping_add(1);
    }
    sync_world_views(
        &talking.0,
        held.host,
        &scripts.state,
        &mut talk_hold,
        &mut party_leader,
        &mut reputation,
        &mut regard_factions,
        &mut shootable_mines,
        &mut scene_strikes,
    );
    if was_held && !held.world && modes.combat_action_replaced() {
        for mut fighting in &mut fighters {
            super::modes::end_combat_moves(&mut fighting.0);
        }
        for mut life in &mut bolts {
            life.left_ms = life.left_ms.min(1);
        }
    }
}

/// Each seat's body as the scripts' `View::seats` has it: the one it acts
/// through (`acting_body`), from the bodies holding the seats' avatars and
/// the companion leading (`lent`). A watching seat has none.
pub(crate) fn seat_bodies(
    avatars: impl IntoIterator<Item = (Seat, SimId)>,
    lent: Option<SimId>,
) -> Vec<ObjectId> {
    avatars
        .into_iter()
        .map(|(seat, own)| ObjectId(acting_body(seat, own, lent).0))
        .collect()
}

/// What a party member's command loses while the world is held (S4): its
/// attacks, its powers and its throws (KOTOR rolls no party attack in a
/// conversation; its powers and throws [verify]). A script's
/// `CutsceneAttack` keeps them, its shots being the script's.
pub(crate) const ROLLS: u16 = buttons::ATTACK
    | buttons::ALT_ATTACK
    | buttons::FORCE_POWER
    | buttons::FORCE_GRIP
    | buttons::FORCE_LIGHTNING
    | buttons::FORCE_DRAIN
    | buttons::GRENADE;
