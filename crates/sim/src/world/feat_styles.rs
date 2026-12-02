//! A melee feat attack chosen on the action bar for a single blade
//! (`Action::Feat`). A character with one sword, vibroblade or lightsaber
//! fights in a saber style, and each style uses a feat (`combat::picks`).
//! Choosing Flurry switches the blade to the fast style, Critical Strike to
//! the medium style and Power Attack to the strong style
//! (`Picks::switches_to`).
//!
//! The switch goes the way of the saber style key's: the style is queued,
//! and the saber step makes it the fighter's style once the weapon timer
//! has run out (`motion::saber`). A style the blade cannot fight in, or a
//! feat the character does not know, changes nothing. Two blades, a
//! double-bladed weapon, fists and a stun baton keep their feat choice
//! (`Picks::set`, `scripts::seats`).

use bevy_ecs::prelude::*;

use super::{Avatar, Fighting, Id, Inputs, Object, PlayerSheet, scripts, sheet_of};
use crate::action::Action;
use crate::combat::bar::FeatLine;
use crate::combat::picks::Picks;

/// The seats' melee feat attacks chosen for a single blade, plus toggling
/// Shield Breaker for the acting body's next melee or unarmed strike. A seat
/// chooses for the body it plays, in the hand that body fights with.
#[allow(clippy::type_complexity)]
pub(super) fn feat_styles(
    inputs: Res<Inputs>,
    scripts: Res<scripts::Scripts>,
    mut fighters: Query<(
        &Id,
        Option<&Avatar>,
        Option<&PlayerSheet>,
        Option<&Object>,
        &mut Fighting,
    )>,
) {
    let lent = super::lent(&scripts.state.party);
    for (seat, action) in inputs.0.actions() {
        let Action::Feat { hand, line } = *action else {
            continue;
        };
        let Some((_, _, sheet, object, mut fighting)) =
            fighters.iter_mut().find(|(id, avatar, ..)| {
                super::keyed_by(avatar.map(|a| a.0), id.0, lent) == Some(*seat)
            })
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
