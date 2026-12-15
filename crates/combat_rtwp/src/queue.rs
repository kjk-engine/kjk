//! Navigation tracking for ordered Classic combat walks.

use crate::state::ActorState;

/// Follows the walk the mode ordered, clearing navigation state after the
/// character stops moving or after `patience` stationary ticks
/// (`rules::rtwp::rounds::NAV_PATIENCE`).
pub fn follow_nav(st: &mut ActorState, moving: bool, patience: u8) {
    st.follow_nav_with_patience(moving, patience);
}
