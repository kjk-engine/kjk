//! The free cursor and the picture it shows over each kind of object.
//!
//! The cursor shows KOTOR's own pictures: a sword over a hostile character,
//! a speech bubble over a character the player can talk to, a hand over a
//! party member, and so on. A red reticle sits on the hostile character
//! under the cursor, or on the gamepad soft-lock target, or else on the
//! player's current target when it is hostile.

use mod_abi::NO_ID;
use mod_abi::view::{
    ViewFrameInfo, ViewPointerState, WorldPickResult, cursor_icon, cursor_mode, entity_flags, host,
    pick_flags, pick_kind, pointer_flags,
};

/// How far the cursor picks objects, in metres.
const PICK_RANGE_M: f32 = 40.0;

/// The pointer of this frame and what lies under it.
pub struct Pointer {
    pub state: ViewPointerState,
    /// `None` when the cursor is over the HUD or over nothing.
    pub pick: Option<WorldPickResult>,
}

pub fn update() -> Option<Pointer> {
    let state = host::read_pointer_state_checked()?;
    let over_world = state.flags & pointer_flags::IN_WINDOW != 0 && !state.ui_captured_pointer();
    let pick = if over_world {
        host::pick_world(state.cursor_x, state.cursor_y, PICK_RANGE_M)
    } else {
        None
    };
    let icon = if over_world {
        icon_for(pick.as_ref())
    } else {
        cursor_icon::DEFAULT
    };
    host::set_cursor(cursor_mode::FREE_RMB_ORBIT, icon);
    Some(Pointer { state, pick })
}

/// Places the reticle over the hovered hostile, else the gamepad soft-lock
/// hostile target, else `frame.target_entity`. Called after `controls::update`
/// so same-frame bumper target cycling updates the highlight immediately.
pub fn update_reticle(frame: &ViewFrameInfo, pointer: Option<&Pointer>, soft_target: u32) {
    host::bus_icon("reticle_icon", cursor_icon::ATTACK);
    let pick = pointer.and_then(|p| p.pick.as_ref());
    let marked = match pick {
        Some(pick) if hostile(pick) => pick.entity_id,
        _ if soft_target != NO_ID => soft_target,
        _ => frame.target_entity,
    };
    let point = (marked != NO_ID)
        .then(|| host::read_entity_by_id_checked(marked))
        .flatten()
        .filter(|entity| entity.flags & entity_flags::HOSTILE != 0)
        .and_then(|entity| host::project_to_screen(entity.pos))
        .filter(|point| point.in_front());
    match point {
        Some(point) => host::bus_pos("reticle", point.x, point.y, true),
        None => host::bus_pos("reticle", 0.0, 0.0, false),
    };
}

/// Whether the pick hit a hostile character.
pub fn hostile(pick: &WorldPickResult) -> bool {
    pick.hit_kind == pick_kind::ACTOR && pick.flags & pick_flags::HOSTILE != 0
}

fn icon_for(pick: Option<&WorldPickResult>) -> &'static str {
    let Some(pick) = pick else {
        return cursor_icon::INVALID;
    };
    match pick.hit_kind {
        pick_kind::ACTOR if hostile(pick) => cursor_icon::ATTACK,
        pick_kind::ACTOR if pick.flags & pick_flags::TALKABLE != 0 => cursor_icon::TALK,
        pick_kind::ACTOR if pick.flags & pick_flags::PARTY != 0 => cursor_icon::SELECT,
        pick_kind::DOOR => cursor_icon::DOOR,
        pick_kind::PLACEABLE if pick.flags & pick_flags::USABLE != 0 => cursor_icon::USE,
        pick_kind::MINE => cursor_icon::MINE,
        pick_kind::GROUND if pick.walkable != 0 => cursor_icon::DEFAULT,
        _ => cursor_icon::INVALID,
    }
}
