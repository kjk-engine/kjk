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

// A pair of the fine plan has a bit for each of the caster's capsules
// (`shade_limbs.rs`'s `LIMBS`). The last bit stands for all capsules from
// there on.
const LIMBS: u32 = 16u;
const ALL_LIMBS: u32 = 0xffffu;

// The first capsule from `at` on that `limbs` names, of the caster whose first
// capsule is `first`. It is past the end of the list when there is none.
fn limb_from(limbs: u32, first: u32, at: u32) -> u32 {
    let left = limbs >> min(at - first, LIMBS - 1u);
    return select(at + firstTrailingBit(left), CAPSULES, left == 0u);
}

// How far a character's shadow is traced past its bounding sphere
// (metres). Over the last `SHADOW_EASE` of that it eases away, so no edge
// shows where the trace stops. A shadow that far is faint already.
const SHADOW_REACH: f32 = 6.0;
const SHADOW_EASE: f32 = 2.0;

// How many cells the coarse plan of the ground has along each side
// (`shade_plan.rs`'s `COARSE`).
const COARSE: u32 = 32u;

// The casters near the ground under or over `position`, a bit for each. With
// `fights`, only those that a fight's light may shade it from. In a crowd the
// fine plan names the others, if there is one.
fn casters_about(position: vec3<f32>, fights: bool) -> u32 {
    let at = clamp(plan_place(position) * (f32(COARSE) / f32(FINE)), vec2<f32>(0.0), vec2<f32>(f32(COARSE) - 1.0));
    let cell = u32(at.y) * COARSE + u32(at.x);
    let two = shadows.plan_near[min(cell / 2u, COARSE * COARSE / 2u - 1u)];
    let near = select(two.xy, two.zw, (cell & 1u) != 0u);
    if !fights && shadows.planned.x != 0u {
        return casters_planned(position) | near.y;
    }
    return select(near.x, near.y, fights);
}

// How many cells the fine plan has along each side, how far from its middle
// they are twice as wide as there (metres), and how many steps to a metre a
// cell's height has (`shade_plan.rs`'s `FINE`, `STRETCH` and `HEIGHT_STEPS`).
// All of its lists together have `PAIRS` pairs.
const FINE: u32 = 192u;
const PAIRS: u32 = 32768u;
const STRETCH: f32 = 12.0;
const HEIGHT_STEPS: f32 = 16.0;

// How many cells of the fine plan `position` lies from its corner.
fn plan_place(position: vec3<f32>) -> vec2<f32> {
    let off = position.xz - shadows.ground.xy;
    return f32(FINE) * 0.5 + sign(off) * log(1.0 + abs(off) / STRETCH) * shadows.ground.z;
}

// The fine plan's list for the ground under or over `position`: where its
// pairs start and how many they are. It is empty higher up than any of them
// shades anything, as on a ceiling.
fn plan_list(position: vec3<f32>) -> vec2<u32> {
    let place = plan_place(position);
    // Asked this way round, a place that is no number has no list either.
    if !(all(place >= vec2<f32>(0.0)) && all(place < vec2<f32>(f32(FINE)))) {
        return vec2<u32>(0u);
    }
    let listed = shadows.fine.cells[min(u32(place.y) * FINE + u32(place.x), FINE * FINE - 1u)];
    if position.y > shadows.ground.w + f32(listed >> 21u) / HEIGHT_STEPS {
        return vec2<u32>(0u);
    }
    return vec2<u32>(listed & 0x7fffu, (listed >> 15u) & 0x3fu);
}

// The pair at `at` of the fine plan's lists. The lowest 6 bits are its lamp,
// the next 5 its caster, the next 5 its strength and the last 16 the capsules
// that shade the caster's own ground there (`shade_plan.rs`).
fn plan_pair(at: u32) -> u32 {
    return shadows.fine.pairs[min(at, PAIRS - 1u)];
}

// The capsules of the pair at `at` that shade anything over the ground there,
// if `position` is no higher than they do.
fn plan_over(at: u32, position: vec3<f32>) -> u32 {
    let over = shadows.fine.over[min(at, PAIRS - 1u)];
    return select(0u, over & ALL_LIMBS, position.y <= shadows.ground.w + f32(over >> 16u) / HEIGHT_STEPS);
}

// The casters that shade the ground under `position`, a bit for each. A
// shadow in the air lies between its caster and the ground that it reaches,
// so the cell below lists that caster too.
fn casters_planned(position: vec3<f32>) -> u32 {
    let list = plan_list(position);
    var casters = 0u;
    for (var i = 0u; i < list.y; i++) {
        if plan_over(list.x + i, position) != 0u {
            casters |= 1u << ((plan_pair(list.x + i) >> 6u) & 31u);
        }
    }
    return casters;
}

// The characters near a fragment whose shadows are traced there, by their
// place in `shadows.casters`. The placeables' boxes near it, by their place
// in `shadows.near_boxes`. The model the fragment is part of (`NO_OWNER`
// for a room), which a ray never stops at (`ray_blocks`).
struct Near {
    count: u32,
    at: array<u32, 6>,
    boxes: u32,
    box_at: array<u32, 4>,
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

// How many of `near.at` and of `near.box_at` are held, at most their
// lengths.
fn near_count(near: Near) -> u32 {
    return min(near.count, NEAR_CASTERS);
}

fn near_box_count(near: Near) -> u32 {
    return min(near.boxes, NEAR_BOX_SLOTS);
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
