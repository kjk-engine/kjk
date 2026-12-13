//! Navigation tracking for ordered Classic combat walks.

use crate::state::ActorState;

/// How many steps the mode waits for an ordered walk to start moving.
const NAV_PATIENCE: u8 = 10;

/// Follows the walk the mode ordered, clearing navigation state after the
/// character stops moving or after `NAV_PATIENCE` stationary ticks.
pub fn follow_nav(st: &mut ActorState, moving: bool) {
    st.follow_nav_with_patience(moving, NAV_PATIENCE);
}
