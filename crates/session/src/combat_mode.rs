//! Switching between the game's combat and a mod's switchable combat mode
//! during play (PR 5.3).
//!
//! The Options page's Combat Mode row and the Switch Combat Mode key both
//! end in `sim::action::Action::SetModMode` actions, which the first seat
//! sends (PR 5.1). The simulation turns a switchable `[sim]` mod on or off
//! between two steps, in a solo game and in co-op alike. Every character
//! keeps their health, Force points, effects, items and targets.

use sim::action::Action;
use sim::hooks::SimModeSpec;

/// Whether the switchable `[sim]` mod at `mod_index` is turned on.
/// `active` is `Snapshot::active_sim_modes`. A mod that is not switchable
/// never counts, because a view mod reads `MODE_ACTIVE` only for a mode the
/// player can turn on and off.
pub fn mode_active(mod_index: u16, specs: &[SimModeSpec], active: &[u16]) -> bool {
    active.contains(&mod_index)
        && (specs.iter()).any(|spec| spec.mod_index == mod_index && spec.switchable)
}

/// Whether any switchable `[sim]` mod is turned on.
pub fn any_mode_active(specs: &[SimModeSpec], active: &[u16]) -> bool {
    (active.iter()).any(|&mod_index| mode_active(mod_index, specs, active))
}

/// The switchable modes, by `mod_index`, in load order.
pub fn switchable(specs: &[SimModeSpec]) -> impl Iterator<Item = u16> + '_ {
    (specs.iter())
        .filter(|spec| spec.switchable)
        .map(|spec| spec.mod_index)
}

/// The actions that leave `target` as the only switchable mode turned on,
/// or none turned on when `target` is `None`. A `target` that is not a
/// switchable mode turns every mode off. Nothing is sent for a mode that is
/// already as wanted.
pub fn set_mode_actions(target: Option<u16>, specs: &[SimModeSpec], active: &[u16]) -> Vec<Action> {
    let target = target.filter(|index| switchable(specs).any(|known| known == *index));
    let mut actions: Vec<Action> = (active.iter())
        .filter(|&&on| Some(on) != target && mode_active(on, specs, active))
        .map(|&mod_index| Action::SetModMode {
            mod_index,
            active: false,
        })
        .collect();
    if let Some(mod_index) = target.filter(|index| !active.contains(index)) {
        actions.push(Action::SetModMode {
            mod_index,
            active: true,
        });
    }
    actions
}

/// The actions of the Switch Combat Mode key. While a switchable mode is
/// on, the key turns every mode off, back to the game's own combat. While
/// none is on, it turns on `preferred` (the Combat Mode option's mod), or
/// the first switchable mode when the option names none.
pub fn switch_mode_actions(
    preferred: Option<u16>,
    specs: &[SimModeSpec],
    active: &[u16],
) -> Vec<Action> {
    if any_mode_active(specs, active) {
        return set_mode_actions(None, specs, active);
    }
    let preferred = preferred.filter(|index| switchable(specs).any(|known| known == *index));
    set_mode_actions(
        preferred.or_else(|| switchable(specs).next()),
        specs,
        active,
    )
}
