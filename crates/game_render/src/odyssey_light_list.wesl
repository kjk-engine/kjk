// The light list and the mesh tags. It is split out of the main surface shader,
// `odyssey.wesl`, which imports it.

import bevy_pbr::render::mesh_view_bindings::{view, globals};
import bevy_pbr::render::mesh_functions::{get_world_from_local, get_tag};
import kjk::odyssey_bindings::{GpuLight, MAX_LIGHTS, VIS_ROOMS, lights, shadows};

fn light_at(slot: u32) -> GpuLight {
    return lights.lights[min(slot, MAX_LIGHTS - 1u)];
}

// How many lights the list holds, at most its length.
fn light_count() -> u32 {
    return min(lights.count, MAX_LIGHTS);
}

// How many leading combat lights the list holds, at most its length.
fn combat_light_count() -> u32 {
    return min(lights.combat_count, MAX_LIGHTS);
}

// A mesh's `MeshTag` with this bit set carries the model it is part of
// (`shadows.rs`'s `OWNER_TAG`). `NO_OWNER` stands for none.
const OWNER_TAG: u32 = 0x80000000u;
const NO_OWNER: u32 = 0xffffffffu;
// A mesh's `MeshTag` with this bit set is part of the own body that the
// first-person view looks from (`first_person::NEAR_CUT_TAG`). It is no part
// of the model's number. What of the mesh stands near the eye is cut away
// (`near_cut`).
const NEAR_CUT_TAG: u32 = 0x40000000u;
// Everything of the own body within this many metres of the eye is cut
// away. Within `NEAR_CUT_SIDE` metres, everything that stands more than 55°
// off the way the eye looks is cut away as well (`NEAR_CUT_CONE` is the
// cosine of 55°). That reaches the edges of a wide view.
const NEAR_CUT_ALL: f32 = 0.13;
const NEAR_CUT_SIDE: f32 = 0.22;
const NEAR_CUT_CONE: f32 = 0.5736;
const NEAR_CUT_ALL_SQ: f32 = NEAR_CUT_ALL * NEAR_CUT_ALL;
const NEAR_CUT_SIDE_SQ: f32 = NEAR_CUT_SIDE * NEAR_CUT_SIDE;
const NEAR_CUT_CONE_SQ: f32 = NEAR_CUT_CONE * NEAR_CUT_CONE;

// The model a mesh is part of, from its tag (`scene::owner_tag`).
// `NO_OWNER` for a room's mesh or a mesh with no tag.
fn mesh_owner(instance_index: u32) -> u32 {
    let tag = get_tag(instance_index);
    return select(NO_OWNER, tag & ~(OWNER_TAG | NEAR_CUT_TAG), (tag & OWNER_TAG) != 0u);
}

// Whether the fragment at `position` of the mesh drawn as `instance_index`
// is cut away: it is part of the own body that the first-person view looks
// from (`NEAR_CUT_TAG`), and it stands near the eye. The eye is the view's
// own place, and only a view with a perspective cuts. The shadow maps are
// drawn from the lights, so the shadow keeps the whole body
// (`first_person::NEAR_CUT_TAG`). `odyssey_prepass.wesl` cuts the same.
fn near_cut(instance_index: u32, position: vec3<f32>) -> bool {
    if (get_tag(instance_index) & NEAR_CUT_TAG) == 0u || view.clip_from_view[3][3] != 0.0 {
        return false;
    }
    let offset = position - view.world_position;
    let dist_sq = dot(offset, offset);
    if dist_sq >= NEAR_CUT_SIDE_SQ {
        return false;
    }
    if dist_sq < NEAR_CUT_ALL_SQ {
        return true;
    }
    let ahead = dot(offset, -view.world_from_view[2].xyz);
    return ahead < 0.0 || ahead * ahead < NEAR_CUT_CONE_SQ * dist_sq;
}

// The trial of the fitted lights that this fragment is drawn under: 7 for
// the light kinds' trial, 8 for the baked one (Enhanced Lightmaps), 9 for
// the fitted lights alone (the level editor's Lamps only), and 0 for none. A run that can show neither compiles the trials out of its
// shaders (`FITTED_LIGHTS`, `fitted_lights::in_shaders`). Their code cost
// GPU time under Classic and Enhanced lighting too, where none of it runs.
fn light_trial() -> u32 {
@if(FITTED_LIGHTS) {
    return select(0u, shadows.debug, shadows.debug >= 7u && shadows.debug <= 9u);
} @else {
    return 0u;
}
}

// The point of a fight's light nearest `position`. For a light on a line
// (a flying bolt), it is the nearest point of the line. For any other light
// it is the light itself.
fn fight_point(light: GpuLight, position: vec3<f32>) -> vec3<f32> {
    let at = light.position_radius.xyz;
    let half = light.way.w;
    if half <= 0.0 {
        return at;
    }
    let along = clamp(dot(position - at, light.way.xyz), -half, half);
    return at + light.way.xyz * along;
}

// The room a mesh instance is part of. The mesh's `MeshTag` is the room's
// index plus 1 (`scene::room_tag`). A mesh with no tag is in no room, and
// every fight's light reaches it.
fn mesh_room(instance_index: u32) -> u32 {
    let tag = get_tag(instance_index) & ~NEAR_CUT_TAG;
    return select(VIS_ROOMS, tag - 1u, tag != 0u && (tag & OWNER_TAG) == 0u);
}

// Whether a fight's light reaches the surfaces of room `room`. It reaches
// only the rooms linked with its own (`GpuLight::unseen`), so it stops at
// a wall.
fn reaches_room(light: GpuLight, room: u32) -> bool {
    if room >= VIS_ROOMS {
        return true;
    }
    return (light.unseen[room / 32u] & (1u << (room % 32u))) == 0u;
}
