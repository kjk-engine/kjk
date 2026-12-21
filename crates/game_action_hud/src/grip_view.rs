//! The pistol grip key from the player's side. In play, with no screen,
//! conversation or movie up, the saber style key switches a single pistol in
//! hand between one hand and two (`settings::Action::SaberStyle`). It is the
//! key that cycles a single blade's styles, R3 on a controller and L on the
//! keyboard.
//!
//! - A press switches the "Pistol grip" option, which holds the pistol so at
//!   the hip, in the low ready and at the sights alike. Raising the pistol
//!   to the eye or lowering it keeps the grip.
//! - The press changes the option as the options screen would, so the
//!   choice is kept (`settings::Settings::apply`).
//! - The press is sent before the settings' system runs in the same frame
//!   (`settings::Applied`). If the settings' system ran first, the press
//!   would wait until the end of the frame and be dropped there, so the key
//!   would do nothing. The view also takes the new grip at once, as the
//!   press is read.
//! - The first-person view then eases the hold and the left hand from one
//!   grip to the other (`fp_hands::Grip`).
//! - The key works in first person and in third person. A character seen
//!   from outside holds its single pistol in the grip the option says
//!   (`cast::gun_aim`).
//! - A pair of pistols is always held one in each hand, and the key leaves
//!   it alone. So does a weapon put away, a rifle, and a blade, whose styles
//!   the same key cycles in the sim.

use bevy::prelude::*;
use sim::combat::saber::{Held, Kit};
use ui::intent::Intent;
use ui::screens::options::PISTOL_GRIP;

use kjk_game::hud_api::{
    Actions, Busy, HudEventsDispatched, KeyAction as Key, OwnSeat, PresentedSnapshot, SceneSwap,
    SettingsApplied, UiIntents, body_sheet, leader_busy as busy, pistol_grip, set_pistol_grip,
};

use crate::pick_view::{LabelOn, Picking};

pub struct GripViewPlugin;

impl Plugin for GripViewPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            switch_grip
                .after(HudEventsDispatched)
                .before(SettingsApplied),
        );
    }
}

/// The option a press of the key switches and its new value, for the grip
/// the option has now (`both`: true for both hands).
pub(crate) fn switched(both: bool) -> (&'static str, &'static str) {
    (PISTOL_GRIP, if both { "one" } else { "two" })
}

/// A press of the key with a single pistol out (and an empty off hand)
/// switches its grip and announces the new grip on the HUD, in first person
/// and in third person alike.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn switch_grip(
    actions: Option<Res<Actions>>,
    taken: Busy,
    (presented, own, swap): (
        Option<Res<PresentedSnapshot>>,
        Option<Res<OwnSeat>>,
        Option<Res<SceneSwap>>,
    ),
    intents: Option<ResMut<UiIntents>>,
    mut picking: Option<ResMut<Picking>>,
    time: Res<Time<Real>>,
) {
    let busy = busy(taken);
    let Some(actions) = actions else {
        return;
    };
    if busy || !actions.pressed(Key::SaberStyle) {
        return;
    }
    let (Some(presented), Some(own), Some(swap), Some(mut intents)) =
        (presented, own, swap, intents)
    else {
        return;
    };
    let snapshot = presented.0.current();
    let Some((body, sheet)) = body_sheet(snapshot, own.0, &swap.level) else {
        return;
    };
    let Some(fighter) = body.fighter.as_ref() else {
        return;
    };
    if sheet.pistol_pair() || fighter.weapon_away(snapshot.time_ms) {
        return;
    }
    let hand = usize::from(fighter.hand.min(1));
    let kit = Kit::of(&sheet);
    let pistol = matches!(kit.hands[hand], Held::Blaster(gun) if gun.one_handed)
        && matches!(kit.hands[1 - hand], Held::Nothing);
    if !pistol {
        return;
    }
    // The view takes the new grip at once. The setting sent below keeps it,
    // and the settings' system puts the same grip in place again.
    let both = pistol_grip();
    let next = !both;
    set_pistol_grip(next);
    let (key, value) = switched(both);
    info!(target: "weapons", "pistol grip: {key} {value}");
    intents.0.push(Intent::Setting(key.into(), value.into()));
    if let Some(picking) = picking.as_deref_mut() {
        let label = if next {
            b"Pistol grip: two hands".to_vec()
        } else {
            b"Pistol grip: one hand".to_vec()
        };
        picking.say(LabelOn::Feat, label, time.elapsed_secs());
    }
}

/// The probe of the key (`kjk sim probes --only "pistol grip key"`). A
/// press switches the one grip option to the other hand count.
#[cfg(feature = "probes")]
pub fn probes() -> sim::probe::Checks {
    use sim::probe::check;
    let cases = [switched(true), switched(false)];
    let wanted = [(PISTOL_GRIP, "one"), (PISTOL_GRIP, "two")];
    vec![(
        "pistol grip key",
        check(
            cases == wanted,
            format!("from two hands {:?}; from one {:?}", cases[0], cases[1]),
        ),
    )]
}
