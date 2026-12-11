//! The free cursor, the picture it shows over each object, and the two
//! targeting reticles.
//!
//! As in KOTOR, the cursor shows the select picture over an object that is
//! not the selected target. Over the selected target, the cursor shows the
//! picture of the target's default action. That is a sword over a hostile
//! character, a speech bubble over a character the player can talk to, a
//! door over a door, and so on.
//!
//! The module draws two reticles. Corner brackets mark the object under the
//! cursor. A ring marks the selected target. While the party is in combat, a
//! hostile target gets KOTOR's four red triangles instead of the ring.
//!
//! In KOTOR 1 the HUD keeps both reticles inside its arrow area. When the
//! selected target is near the area's sides or behind the camera, the HUD
//! draws an arrow at the area's edge in place of the ring. The hover
//! brackets hide there instead. The module sends the HUD the target's
//! point, the arrow's texture and whether the point is behind the camera.

use mod_abi::NO_ID;
use mod_abi::view::{
    ViewEntity, ViewFrameInfo, ViewPointerState, WorldPickResult, cursor_icon, cursor_mode,
    frame_flags, host, pick_flags, pick_kind, pointer_flags, screen_flags,
};

/// How far the cursor picks objects, in metres.
const PICK_RANGE_M: f32 = 40.0;

/// The pointer of this frame and what lies under it.
pub struct Pointer {
    pub state: ViewPointerState,
    /// `None` when the cursor is over the HUD or over nothing.
    pub pick: Option<WorldPickResult>,
}

/// Hostile attack cursor / reticle texture for the active game: KOTOR 1 ships
/// `gui_mp_attacku` (and `gui_mp_killu`), whereas KOTOR 2 (TSL) ships only
/// `gui_mp_killu`.
fn hostile_icon(tsl: bool) -> &'static str {
    if tsl {
        cursor_icon::KILL
    } else {
        cursor_icon::ATTACK
    }
}

/// Picks what lies under the cursor and sets the cursor's picture.
pub fn update(frame: &ViewFrameInfo, tsl: bool) -> Option<Pointer> {
    let state = host::read_pointer_state_checked()?;
    let over_world = state.flags & pointer_flags::IN_WINDOW != 0 && !state.ui_captured_pointer();
    let own = host::read_entity_by_id_checked(frame.own_entity).map(|e| e.pos);
    let camera = host::read_view_inputs_checked().map(|inputs| inputs.camera_pos);
    let pick = if over_world {
        host::pick_world(state.cursor_x, state.cursor_y, PICK_RANGE_M)
            .filter(|p| p.entity_id != frame.own_entity && in_hover_range(own, camera, p, tsl))
    } else {
        None
    };
    let icon = if over_world {
        icon_for(pick.as_ref(), frame.target_entity, tsl)
    } else {
        cursor_icon::DEFAULT
    };
    host::set_cursor(cursor_mode::FREE_RMB_ORBIT, icon);
    Some(Pointer { state, pick })
}

/// KOTOR's corner brackets, which mark the object under the cursor. The
/// textures are in `swpc_tex_gui.erf` in both games.
const BRACKETS_HOSTILE: &str = "hostilereticle";
const BRACKETS_FRIENDLY: &str = "friendlyreticle";
/// KOTOR's rings, which mark the selected target outside combat.
const RING_HOSTILE: &str = "hostilereticle2";
const RING_FRIENDLY: &str = "friendlyreticle2";
/// KOTOR's four red triangles, which mark a hostile target in combat.
const TRIANGLES: &str = "combatreticle";

/// A reticle is `RETICLE_NEAR_PX` layout pixels wide on an object within
/// `RETICLE_NEAR_M` metres of the character. Between that distance and
/// `RETICLE_FAR_M` metres it shrinks evenly, down to `RETICLE_FAR_CREATURE_PX`
/// on a creature and `RETICLE_FAR_OBJECT_PX` on any other object.
const RETICLE_NEAR_PX: f32 = 64.0;
const RETICLE_NEAR_M: f32 = 5.0;
const RETICLE_FAR_M: f32 = 30.0;
const RETICLE_FAR_CREATURE_PX: f32 = 16.0;
const RETICLE_FAR_OBJECT_PX: f32 = 32.0;
/// After the target changes, the triangles start `ZOOM_PX` layout pixels
/// wider than their normal size and shrink to it over `ZOOM_SECS` seconds.
const ZOOM_PX: f32 = 64.0;
const ZOOM_SECS: f32 = 0.5;
/// Hover range for hostile creatures and hostile placeables in both games,
/// and for every object in KOTOR 1, measured across the ground in metres.
const HOVER_HOSTILE_M: f32 = 30.0;
/// Hover range for non-hostile objects (doors, containers, friendly or
/// neutral characters, non-hostile placeables, and mines) in KOTOR 2,
/// measured across the ground in metres.
const HOVER_OTHER_M_TSL: f32 = 10.0;
/// KOTOR 1's arrows, which the HUD shows at the edge of its arrow area in
/// place of the selected target's ring.
const ARROW_HOSTILE: &str = "hostilearrow";
const ARROW_FRIENDLY: &str = "friendlyarrow";

/// Where the reticle sits when the engine has no reticle point for an
/// object, such as before its model is drawn. The heights are measured from
/// the object's position. A character's position is the middle of its
/// movement box, 0.61 metres above its soles, so 1.0 metre over it is about
/// the height of a human's head.
const ACTOR_RETICLE_Z_M: f32 = 1.0;
const DOOR_RETICLE_Z_M: f32 = 1.15;
const OBJECT_RETICLE_Z_M: f32 = 0.85;

/// The bus keys of one reticle: its texture, its window position and its
/// size in layout pixels.
struct Keys {
    icon: &'static str,
    pos: &'static str,
    size: &'static str,
}

/// The corner brackets on the object under the cursor.
const HOVER: Keys = Keys {
    icon: "reticle_icon",
    pos: "reticle",
    size: "reticle_size",
};
/// The ring or the triangles on the selected target.
const TARGET: Keys = Keys {
    icon: "target_reticle_icon",
    pos: "target_reticle",
    size: "target_reticle_size",
};
/// The bus keys of the selected target's arrow texture, and of whether its
/// point is behind the camera. Only KOTOR 1's HUD layer reads them.
const TARGET_ARROW: &str = "target_reticle_arrow";
const TARGET_BEHIND: &str = "target_reticle_behind";

/// The selected target of the last frame, and how many seconds of the
/// triangles' zoom are left.
#[derive(Clone, Copy)]
struct Zoom {
    target: u32,
    left_secs: f32,
}

static mut ZOOM: Zoom = Zoom {
    target: NO_ID,
    left_secs: 0.0,
};

pub fn reset() {
    // SAFETY: the view module runs on one thread.
    unsafe {
        (&raw mut ZOOM).write(Zoom {
            target: NO_ID,
            left_secs: 0.0,
        })
    };
}

/// Draws both reticles. The selected target is the gamepad's soft-lock
/// target when there is one, and otherwise the engine's selected target.
/// Neither reticle is ever drawn on the controlled character. `tsl` is true
/// in KOTOR 2, whose HUD has no target arrow.
pub fn update_reticle(
    frame: &ViewFrameInfo,
    pointer: Option<&Pointer>,
    soft_target: u32,
    tsl: bool,
) {
    let selected = [soft_target, frame.target_entity]
        .into_iter()
        .find(|&id| id != NO_ID && id != frame.own_entity)
        .unwrap_or(NO_ID);
    let own = host::read_entity_by_id_checked(frame.own_entity).map(|e| e.pos);
    let camera = host::read_view_inputs_checked().map(|inputs| inputs.camera_pos);
    let combat = frame.flags & frame_flags::IN_COMBAT != 0;
    let zoom_px = zoom(selected, frame.dt_secs);

    let shown = host::read_entity_by_id_checked(selected).is_some_and(|entity| {
        let icon = match (entity.is_hostile(), combat) {
            (true, true) => TRIANGLES,
            (true, false) => RING_HOSTILE,
            (false, _) => RING_FRIENDLY,
        };
        let extra = if icon == TRIANGLES { zoom_px } else { 0.0 };
        let fallback = if entity.is_fighter() {
            ACTOR_RETICLE_Z_M
        } else {
            OBJECT_RETICLE_Z_M
        };
        let size = reticle_size(own, &entity, entity.is_fighter()) + extra;
        let point = reticle_point(&entity, fallback);
        if tsl {
            return show(&TARGET, icon, point, size);
        }
        let arrow = if entity.is_hostile() {
            ARROW_HOSTILE
        } else {
            ARROW_FRIENDLY
        };
        host::bus_icon(TARGET_ARROW, arrow);
        show_anywhere(icon, point, size, camera)
    });
    if !shown {
        host::bus_pos(TARGET.pos, 0.0, 0.0, false);
    }

    let hovered = pointer
        .and_then(|p| p.pick)
        .filter(|pick| selectable(pick) && pick.entity_id != frame.own_entity)
        // The scan that takes the head nearest the cursor leaves the
        // selected target without brackets.
        .filter(|pick| pick.flags & pick_flags::NEAREST == 0 || pick.entity_id != selected);
    let shown = hovered.is_some_and(|pick| {
        let Some(entity) = host::read_entity_by_id_checked(pick.entity_id) else {
            return false;
        };
        if own.is_some_and(|own| ground_distance(own, entity.pos) >= hover_range_m(&pick, tsl)) {
            return false;
        }
        if !tsl
            && own
                .zip(camera)
                .is_some_and(|(own, camera)| !ahead(camera, own, entity.pos))
        {
            return false;
        }
        let icon = if marked_hostile(&pick) {
            BRACKETS_HOSTILE
        } else {
            BRACKETS_FRIENDLY
        };
        let creature = pick.hit_kind == pick_kind::ACTOR;
        let fallback = match pick.hit_kind {
            pick_kind::ACTOR => ACTOR_RETICLE_Z_M,
            pick_kind::DOOR => DOOR_RETICLE_Z_M,
            _ => OBJECT_RETICLE_Z_M,
        };
        let size = reticle_size(own, &entity, creature);
        show(&HOVER, icon, reticle_point(&entity, fallback), size)
    });
    if !shown {
        host::bus_pos(HOVER.pos, 0.0, 0.0, false);
    }
}

/// Puts one reticle on the window over `point`. Returns false when the point
/// is not on the window.
fn show(keys: &Keys, icon: &str, point: [f32; 3], size: f32) -> bool {
    let Some(at) =
        host::project_to_screen(point).filter(|at| at.flags & screen_flags::ON_SCREEN != 0)
    else {
        return false;
    };
    host::bus_icon(keys.icon, icon);
    host::set_bus_f32(keys.size, size);
    host::bus_pos(keys.pos, at.x, at.y, true);
    true
}

/// Sends the selected target's reticle to KOTOR 1's HUD wherever `point`
/// is, even off the window. A point behind the camera at `camera` is sent
/// as its mirror image through the camera, which is where KOTOR 1's own
/// projection puts it. The HUD then decides between the reticle and the
/// arrow. Returns false when the point cannot be projected at all.
fn show_anywhere(icon: &str, point: [f32; 3], size: f32, camera: Option<[f32; 3]>) -> bool {
    let in_front = |at: &mod_abi::view::ViewScreenPoint| at.flags & screen_flags::IN_FRONT != 0;
    let (at, behind) = match host::project_to_screen(point).filter(in_front) {
        Some(at) => (at, false),
        None => {
            let Some(camera) = camera else {
                return false;
            };
            let mirrored: [f32; 3] = core::array::from_fn(|i| 2.0 * camera[i] - point[i]);
            let Some(at) = host::project_to_screen(mirrored).filter(in_front) else {
                return false;
            };
            (at, true)
        }
    };
    host::bus_icon(TARGET.icon, icon);
    host::set_bus_f32(TARGET.size, size);
    host::set_bus_bool(TARGET_BEHIND, behind);
    host::bus_pos(TARGET.pos, at.x, at.y, true);
    true
}

/// Whether `object` lies within 90 degrees of the direction from the camera
/// at `camera` to the character at `own`, seen from above. KOTOR 1 shows the
/// hover brackets only on such an object.
fn ahead(camera: [f32; 3], own: [f32; 3], object: [f32; 3]) -> bool {
    let to_own = [own[0] - camera[0], own[1] - camera[1]];
    let to_object = [object[0] - camera[0], object[1] - camera[1]];
    to_own[0] * to_object[0] + to_own[1] * to_object[1] >= 0.0
}

/// The engine's reticle point of `entity`: the `head_g` node of a creature's
/// posed model, or the `lookathook` node of a door or placeable. When the
/// engine has none, the point `fallback` metres above the entity's position.
fn reticle_point(entity: &ViewEntity, fallback: f32) -> [f32; 3] {
    host::reticle_point(entity.id).unwrap_or_else(|| {
        let [x, y, z] = entity.pos;
        [x, y, z + fallback]
    })
}

/// How wide a reticle on `entity` is, in layout pixels, by its distance from
/// the character at `own`.
fn reticle_size(own: Option<[f32; 3]>, entity: &ViewEntity, creature: bool) -> f32 {
    let far = if creature {
        RETICLE_FAR_CREATURE_PX
    } else {
        RETICLE_FAR_OBJECT_PX
    };
    let away = own.map_or(0.0, |own| ground_distance(own, entity.pos));
    let share = ((away - RETICLE_NEAR_M) / (RETICLE_FAR_M - RETICLE_NEAR_M)).clamp(0.0, 1.0);
    RETICLE_NEAR_PX + (far - RETICLE_NEAR_PX) * share
}

/// How many layout pixels wider the triangles are this frame. The zoom
/// starts again whenever the selected target changes.
fn zoom(selected: u32, dt_secs: f32) -> f32 {
    // SAFETY: the view module runs on one thread.
    let mut zoom = unsafe { (&raw const ZOOM).read() };
    if zoom.target != selected {
        zoom.target = selected;
        zoom.left_secs = ZOOM_SECS;
    }
    let extra = ZOOM_PX * (zoom.left_secs / ZOOM_SECS).clamp(0.0, 1.0);
    zoom.left_secs = (zoom.left_secs - dt_secs.max(0.0)).max(0.0);
    // SAFETY: the view module runs on one thread.
    unsafe { (&raw mut ZOOM).write(zoom) };
    extra
}

/// The distance between two points across the ground, in metres.
fn ground_distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    square_root(dx * dx + dy * dy)
}

/// The square root of `n`, by Newton's method, because the module has no
/// standard library. It starts from a guess made from the number's bits, so
/// four steps are enough for a reticle's size.
fn square_root(n: f32) -> f32 {
    if n <= 0.0 || !n.is_finite() {
        return 0.0;
    }
    let mut root = f32::from_bits((n.to_bits() >> 1) + 0x1fc0_0000);
    for _ in 0..4 {
        root = 0.5 * (root + n / root);
    }
    root
}

/// Whether the pick hit an object the player can select: a character, a
/// door, a placeable or a mine.
fn selectable(pick: &WorldPickResult) -> bool {
    pick.entity_id != NO_ID
        && matches!(
            pick.hit_kind,
            pick_kind::ACTOR | pick_kind::DOOR | pick_kind::PLACEABLE | pick_kind::MINE
        )
}

/// Whether the pick hit a hostile character.
pub fn hostile(pick: &WorldPickResult) -> bool {
    pick.hit_kind == pick_kind::ACTOR && pick.flags & pick_flags::HOSTILE != 0
}

/// Whether the pick hit a marked hostile object (a hostile character or a
/// hostile placeable). Doors, containers, friendly characters, and mines are
/// never marked.
fn marked_hostile(pick: &WorldPickResult) -> bool {
    matches!(pick.hit_kind, pick_kind::ACTOR | pick_kind::PLACEABLE)
        && pick.flags & pick_flags::HOSTILE != 0
}

/// Maximum ground distance in metres at which `pick` can be hovered (strict `<`).
fn hover_range_m(pick: &WorldPickResult, tsl: bool) -> f32 {
    if !tsl || marked_hostile(pick) {
        HOVER_HOSTILE_M
    } else {
        HOVER_OTHER_M_TSL
    }
}

/// Whether a selectable pick lies within the game's hover range across the
/// ground (and ahead of the player character as seen from the camera in K1).
fn in_hover_range(
    own: Option<[f32; 3]>,
    camera: Option<[f32; 3]>,
    pick: &WorldPickResult,
    tsl: bool,
) -> bool {
    if !selectable(pick) {
        return true;
    }
    let Some(own) = own else {
        return true;
    };
    let pos = host::read_entity_by_id_checked(pick.entity_id)
        .map(|e| e.pos)
        .unwrap_or(pick.world_pos);
    if ground_distance(own, pos) >= hover_range_m(pick, tsl) {
        return false;
    }
    if !tsl && camera.is_some_and(|camera| !ahead(camera, own, pos)) {
        return false;
    }
    true
}

/// The cursor's picture over `pick`. Over an object that is not the selected
/// target it is the select picture. Over the selected target it is the
/// picture of the target's default action.
fn icon_for(pick: Option<&WorldPickResult>, selected: u32, tsl: bool) -> &'static str {
    let Some(pick) = pick.filter(|pick| selectable(pick)) else {
        return cursor_icon::DEFAULT;
    };
    if pick.entity_id != selected {
        return cursor_icon::SELECT;
    }
    match pick.hit_kind {
        pick_kind::ACTOR if hostile(pick) => hostile_icon(tsl),
        pick_kind::ACTOR if pick.flags & pick_flags::TALKABLE != 0 => cursor_icon::TALK,
        pick_kind::DOOR => cursor_icon::DOOR,
        pick_kind::PLACEABLE if marked_hostile(pick) => hostile_icon(tsl),
        pick_kind::PLACEABLE if pick.flags & pick_flags::USABLE != 0 => cursor_icon::USE,
        pick_kind::MINE => cursor_icon::DISMINE,
        _ => cursor_icon::SELECT,
    }
}
