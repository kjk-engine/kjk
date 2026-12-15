//! Melee feat attack style switching for single blades and Bao-Dur's Shield
//! Breaker toggle (`pre.feat_styles`).

use bevy_ecs::prelude::*;

use sim_world::combat::bar::FeatLine;
use sim_world::combat::picks::Picks;
use sim_world::{
    Avatar, CombatAction, Fighting, Id, Object, PartyLeader, PlayerSheet, SeatActions, keyed_by,
    sheet_of,
};

/// Applies each seat's `Feat` action to the acting body for single-blade
/// styles and Shield Breaker toggles.
#[allow(clippy::type_complexity)]
pub(super) fn feat_styles(
    actions: Res<SeatActions>,
    party_leader: Res<PartyLeader>,
    mut fighters: Query<(
        &Id,
        Option<&Avatar>,
        Option<&PlayerSheet>,
        Option<&Object>,
        &mut Fighting,
    )>,
) {
    let lent = party_leader.0;
    for (seat, action) in &actions.0 {
        let CombatAction::Feat { hand, line } = *action else {
            continue;
        };
        let Some((_, _, sheet, object, mut fighting)) = fighters
            .iter_mut()
            .find(|(id, avatar, ..)| keyed_by(avatar.map(|a| a.0), id.0, lent) == Some(*seat))
        else {
            continue;
        };
        if fighting.0.hand != hand {
            continue;
        }
        let sheet = sheet_of(sheet, object);
        if line == FeatLine::ShieldBreaker {
            if line.known(&sheet).is_some() && line.fits(&sheet, hand) {
                fighting.0.shield_breaker = !fighting.0.shield_breaker;
            }
        } else if let Some(style) = Picks::switches_to(&sheet, hand, line) {
            fighting.0.saber.queued = Some(style);
        }
    }
}
