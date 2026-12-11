//! Scene mode (`docs/DIALOGUE.md`): while a conversation holds
//! the world (S1), the area runs on KOTOR's rules rather than JA's. Every
//! creature fights as a scene's fighter, companions keep no formation, and
//! party members use nothing and roll no attacks (S4, `minds`, `interact`,
//! the scripts' queue). Nothing is paused, and nothing is restored when it
//! ends.

use bevy_ecs::prelude::*;
use script_ncs::vm::ObjectId;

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

/// Whether a conversation holds the world this step (`held`), answered as
/// the step begins (`hold`) for every system that asks, the scripts' too
/// (`script::View::held`), and again after the scripts for their changes
/// (`scripts::apply`), so a jump made by a conversation's first line lands
/// by the held rule and one made by its last by the free one. Not state: a
/// client works it out from the snapshot's conversations as the authority
/// does.
#[derive(Resource)]
pub(crate) struct Held {
    pub world: bool,
    /// Number of world-holding conversations started so far
    /// (`Snapshot::world_conversations`). Incremented only when `world`
    /// transitions from `false` to `true`, so a guest's private conversation
    /// never bumps it.
    pub world_conversations: u32,
    /// The host's two bodies (`host_bodies`), as the conversations count
    /// who takes part in them.
    host: [ObjectId; 2],
}

impl Default for Held {
    fn default() -> Held {
        Held {
            world: false,
            world_conversations: 0,
            host: [ObjectId::INVALID; 2],
        }
    }
}

impl Held {
    pub(crate) fn from_snapshot(
        snapshot: &crate::Snapshot,
        party: &crate::script::party::Party,
    ) -> Self {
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
        Self {
            world,
            world_conversations: snapshot.world_conversations,
            host,
        }
    }

    /// Whether `id` takes part in a conversation under way (`Told::with`).
    pub(crate) fn talks(&self, talking: &Told, id: SimId) -> bool {
        talking.with(ObjectId(id.0), self.host).is_some()
    }

    /// Whether `id` plays by KOTOR's rules (S1, S4): every creature while
    /// a conversation holds the world, else those taking part in one, a
    /// private conversation's speakers too. The one gate of the minds'
    /// scene fighting, a blow's push, flinch and death in place: KOTOR
    /// pushes no one and plays its own dying clip, in a conversation or
    /// out of one, so a fighter in a conversation that holds no world
    /// (a co-op guest's, a creature's own) is never JA's.
    pub(crate) fn scene(&self, talking: &Told, id: SimId) -> bool {
        self.world || self.talks(talking, id)
    }

    /// The saber rules `id` plays by: the session's (`rules`), but JA's in
    /// a scene (`scene`), whatever the session's. A scene's fight is its
    /// script's, played out by KOTOR's rounds the same under every rule
    /// set, as Movie Duels' NPCs take no guard in a cutscene.
    pub(crate) fn saber_rules(&self, talking: &Told, id: SimId, rules: SaberRules) -> SaberRules {
        if self.scene(talking, id) {
            SaberRules::Ja
        } else {
            rules
        }
    }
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
pub(super) fn hold(
    talking: Res<Talking>,
    scripts: Res<super::scripts::Scripts>,
    modes: Res<super::modes::ActiveSimModes>,
    avatars: Query<(&Id, &Avatar)>,
    mut fighters: Query<&mut super::Fighting>,
    mut bolts: Query<&mut super::Lifetime, With<super::Bolt>>,
    mut held: ResMut<Held>,
) {
    let was_held = held.world;
    let lent = super::lent(&scripts.state.party);
    let seat_0 = avatars
        .iter()
        .find(|(_, avatar)| avatar.0 == super::LEADER_SEAT)
        .map(|(id, _)| id.0);
    held.host = super::host_bodies(seat_0, lent);
    held.world = !talking.0.conversations.is_empty() && {
        let seats = seat_bodies(avatars.iter().map(|(id, avatar)| (avatar.0, id.0)), lent);
        self::held(&talking, &seats)
    };
    if !was_held && held.world {
        held.world_conversations = held.world_conversations.wrapping_add(1);
    }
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
