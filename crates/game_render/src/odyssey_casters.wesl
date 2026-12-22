// The lists of characters' capsules, placeables' boxes and shadow tiles: their
// limits, their lookups and the casters near a pixel. It is split out of the
// main surface shader, `odyssey.wesl`, which imports it.

import kjk::odyssey_bindings::{BOX_ROUND, GpuBox, GpuCapsule, GpuCaster, GpuTile, boxes, shadows};
import kjk::odyssey_helpers::{max3};

// `shadows.rs`'s limits. At most `CASTERS` characters cast at once. At
// most `NEAR_CASTERS` of them are traced at one fragment, the ones whose
// reach holds it.
const CASTERS: u32 = 32u;
const NEAR_CASTERS: u32 = 6u;
const NEAR_BOXES: u32 = 64u;
// The lengths of the other lists, as `shadows.rs` and `material.rs` have
// them. Every index into a list read from a buffer is clamped to its
// length here. Every loop whose count is read from a buffer is clamped
// too. A wrong index or count then draws a wrong shadow for a frame, and
// never reads past a list or runs away. On a GPU that does not check
// (NVIDIA under Vulkan with the shaders unchecked) that would lose the
// render device.
const CAPSULES: u32 = 512u;
const TILES: u32 = 64u;
const BOXES: u32 = 256u;
const KEPT_TILES: u32 = 256u;

fn caster_at(slot: u32) -> GpuCaster {
    return shadows.casters[min(slot, CASTERS - 1u)];
}

fn capsule_at(slot: u32) -> GpuCapsule {
    return shadows.capsules[min(slot, CAPSULES - 1u)];
}

fn tile_at(slot: u32) -> GpuTile {
    return shadows.tiles[min(slot, TILES - 1u)];
}

fn near_box_at(slot: u32) -> vec4<u32> {
    return shadows.near_boxes[min(slot, NEAR_BOXES - 1u)];
}

fn box_at(slot: u32) -> GpuBox {
    return boxes.boxes[min(slot, BOXES - 1u)];
}

fn kept_tile_at(slot: u32) -> GpuTile {
    return boxes.tiles[min(slot, KEPT_TILES - 1u)];
}

// Where a caster's capsules end in `shadows.capsules`: its first capsule
// plus its count, at most the list's length. The sum is clamped after it
// is added, so even a sum that wraps around ends the loop.
fn capsules_end(first: u32, count: u32) -> u32 {
    return min(first + min(count, CAPSULES), CAPSULES);
}
// How far a character's shadow is traced past its bounding sphere
// (metres). Over the last `SHADOW_EASE` of that it eases away, so no edge
// shows where the trace stops. A shadow that far is faint already.
const SHADOW_REACH: f32 = 6.0;
const SHADOW_EASE: f32 = 2.0;

// The characters near a fragment whose shadows are traced there, as a bitmask
// of slots in `shadows.casters` (`CASTERS <= 32`). The placeables' boxes near
// it, packed 4x8-bit (`NEAR_BOXES <= 64`) in `box_packed`. The model the
// fragment is part of (`NO_OWNER` for a room), which a ray never stops at
// (`ray_blocks`). Packing eliminates dynamically indexed arrays in registers.
struct Near {
    caster_mask: u32,
    boxes: u32,
    box_packed: u32,
    owner: u32,
}

// At most this many placeables' boxes are traced at one fragment.
const NEAR_BOX_SLOTS: u32 = 4u;
// A placeable's shadow is traced no farther than this past its sphere
// (metres). Placeables stand on the floor, and their shadows are short.
const BOX_REACH: f32 = 3.0;
// A placeable's base often sinks a little into the floor, so its box
// reaches below the floor. A point inside the box no higher than this above
// the box's lowest point (metres) is that floor, under the placeable.
const BOX_SINK: f32 = 0.15;

// How many characters and placeable boxes are held in `near`.
fn near_count(near: Near) -> u32 {
    return countOneBits(near.caster_mask);
}

fn near_box_count(near: Near) -> u32 {
    return min(near.boxes, NEAR_BOX_SLOTS);
}

fn near_box_slot(near: Near, slot: u32) -> u32 {
    return (near.box_packed >> (slot * 8u)) & 0xffu;
}

// How far `position` lies outside a box (metres). It is less than 0 inside.
fn box_distance(position: vec3<f32>, b: GpuBox) -> f32 {
    let d = position - b.centre.xyz;
    let local = vec3<f32>(dot(d, b.x.xyz), dot(d, b.y.xyz), dot(d, b.z.xyz));
    let half = vec3<f32>(b.x.w, b.y.w, b.z.w);
    if (b.tiles.z & BOX_ROUND) != 0u {
        // The rounded shape that fits in the box, to the first order.
        let k0 = length(local / half);
        let k1 = length(local / (half * half));
        if k1 < 1e-6 {
            return -min(half.x, min(half.y, half.z));
        }
        return k0 * (k0 - 1.0) / k1;
    }
    let out = abs(local) - half;
    return length(max(out, vec3<f32>(0.0))) + min(max3(out), 0.0);
}

// Whether box `b` leaves `position` unshaded because the point is inside
// it. Such a point is part of something set in the box, such as a
// character standing at a table. A point in the box's lowest `BOX_SINK`
// metres is the floor under the placeable, and the box shades it as it
// shades the floor beside it. Leaving that floor unshaded showed a light
// square at the foot of the placeable, where its box's corners stand
// beyond its model (issue 460).
fn inside_box(position: vec3<f32>, b: GpuBox) -> bool {
    if box_distance(position, b) > 0.0 {
        return false;
    }
    let lowest = b.centre.y - abs(b.x.y) * b.x.w - abs(b.y.y) * b.y.w - abs(b.z.y) * b.z.w;
    return position.y - lowest > BOX_SINK;
}

// A caster's reach beyond its sphere: `SHADOW_REACH` on the ground, extended
// proportionally when airborne above its supporting `floor_y` (`tiles.z`).
fn caster_reach(caster: GpuCaster) -> f32 {
    let floor_y = bitcast<f32>(caster.tiles.z);
    let aloft = max((caster.sphere.y - caster.sphere.w) - floor_y, 0.0);
    return SHADOW_REACH + min(aloft * 2.5, 14.0);
}
