// Shadows from characters' capsules, placeables' boxes and shadow tiles. It is
// split out of the main surface shader, `odyssey.wesl`, which imports it.

import bevy_pbr::render::mesh_view_bindings::{view};
import kjk::odyssey_bindings::{
    BOX_CASTS, CHAR_SELF_SHADOW_BIT, GpuBox, GpuCapsule, GpuCaster, GpuLight, GpuTile,
    LIGHT_COMBAT, NO_TILE, TILE_MASK_WORDS, VIS_ROOMS, boxes, lights, shadows
};
@if(!RAY_QUERIES) import kjk::odyssey_bindings::{tile_atlas, tile_sampler};
import kjk::odyssey_helpers::{max3};
@if(RAY_QUERIES) import kjk::odyssey_ray_shadows::{RAY_REACH, ray_visibility};
import kjk::odyssey_light_list::{NO_OWNER, fight_point};
import kjk::odyssey_casters::{
    BOXES, BOX_REACH, CASTERS, NEAR_BOXES, NEAR_BOX_SLOTS, NEAR_CASTERS, Near, SHADOW_EASE,
    SHADOW_REACH, TILES, box_at, box_distance, capsule_at, capsules_end, caster_at, caster_reach,
    inside_box, kept_tile_at, near_box_at, near_box_count, near_box_slot, tile_at
};

// How wide a light's source is, which sets how soft its shadows are. A
// lamp stands for a lamp or a light panel, not a point. Its source is
// `LAMP_SOURCE` metres across its half. The sun's source is an angle,
// `SUN_SOURCE` radians across its half. That is wider than the sun's own,
// for a shadow as soft as the games' lightmapped light. A fight's light is
// at least `FIGHT_SOURCE` metres across its half, and a bolt in flight is
// wider by half its line. No source is narrower than `LEAST_SOURCE`
// radians across its half. A lamp hung far above a ceiling lights the room
// through panels near it, and its shadow is as soft as theirs.
const LAMP_SOURCE: f32 = 0.35;
const LEAST_SOURCE: f32 = 0.08;
const SUN_SOURCE: f32 = 0.03;
// The sun's source for a shadow ray, in radians across its half. It is the
// sun's own width. A ray then keeps the shadow of a thin thing, such as a
// hilt or a hand, which `SUN_SOURCE` spreads until it cannot be seen.
const SUN_RAY_SOURCE: f32 = 0.005;
const FIGHT_SOURCE: f32 = 0.15;
// A light this wide (metres) is the area's sun (`shadows.rs`'s
// `SUN_RADIUS`).
const SUN_RADIUS: f32 = 100.0;
// Where a character's body nearly meets a surface, the body keeps the light
// bounced about the room off it. The darkening reaches `CONTACT_REACH`
// metres past a capsule's surface. It takes at most `CONTACT_DARKNESS` of
// the light.
const CONTACT_REACH: f32 = 0.35;
const CONTACT_DARKNESS: f32 = 0.7;
// A room keeps at least this share of its baked light under a shadow.
const ROOM_KEPT: f32 = 0.2;
fn baked_sun_visibility(position: vec3<f32>, normal: vec3<f32>, direction: vec3<f32>, near: Near) -> f32 {
    if near.caster_mask == 0u {
        return 1.0;
    }
@if(RAY_QUERIES) {
    if shadows.rays != 0u {
        return ray_visibility(position, normal, direction, RAY_REACH, SUN_RAY_SOURCE, near, 0u, false, 2u);
    }
    return 1.0;
} @else {
    return cone_visibility(position, direction, 100.0, SUN_SOURCE, near, 0u, false);
}
}

// A room's baked light is shared out among the lights that put it there
// (`room_shadow`). Each light weighs as much as it would light the point by
// fixed-function lighting. Light bounced about the room weighs
// `FILL_WEIGHT`, and no character blocks it.
const FILL_WEIGHT: f32 = 0.05;
// Outdoors, the sky lights a spot the sun does not reach. The sky weighs
// `SKY_FILL` times the sun. Tatooine's lightmaps have their shaded sand at
// some 56% of their sunlit sand, which this matches.
const SKY_FILL: f32 = 1.25;
// A room's baked light comes from its lamps and light panels, and many of
// those are not in the light list. So a character or a placeable also
// keeps part of the room's light off the floor under it. That light weighs
// `OVERHEAD_WEIGHT` on a floor. It comes from the strongest direction of
// the caster's probe light (`room_light_of`). A caster with no probe light
// keeps a source straight above, which spans `OVERHEAD_SOURCE` radians
// across its half.
const OVERHEAD_WEIGHT: f32 = 0.05;
const OVERHEAD_SOURCE: f32 = 0.45;
// How far away the room's light is traced (metres): far past any caster.
const ROOM_LIGHT_DISTANCE: f32 = 1e4;
// A caster whose lowest point stands more than this above a surface
// (metres) is on another floor, and its shadow does not fall there.
const STOREY: f32 = 2.0;
// A mesh without an owner in its tag (a weapon re-armed, a cut limb) is
// part of the character whose sphere holds its origin, within this many
// metres of the sphere's edge.
const UNTAGGED_REACH: f32 = 0.3;
// At most this many kept tiles of one placeable (`shadows.rs`'s
// `KEPT_LIGHTS`). Each has 6 bits of `near_boxes`' w.
const KEPT_LIGHTS: u32 = 3u;
// A box is traced at the points where the ray toward the light enters it,
// passes its middle and leaves it.
const BOX_STEPS: u32 = 3u;
// Contact darkening beside a box is this much of a capsule's.
const BOX_CONTACT: f32 = 0.6;

fn no_casters() -> Near {
    return Near(0u, 0u, 0u, NO_OWNER);
}

// Keep only character casters, dropping static placeable boxes when a baked
// room's lightmap already holds those placeables' static shadows.
fn characters_only(near: Near) -> Near {
    return Near(near.caster_mask, 0u, 0u, near.owner);
}

// Where the ray from `position` along `direction` enters and leaves box
// `b`, along it (metres). When it misses the box, the two are where it
// passes nearest, and the first is past the second.
fn box_span(position: vec3<f32>, direction: vec3<f32>, b: GpuBox) -> vec2<f32> {
    let d = position - b.centre.xyz;
    let start = vec3<f32>(dot(d, b.x.xyz), dot(d, b.y.xyz), dot(d, b.z.xyz));
    let way = vec3<f32>(dot(direction, b.x.xyz), dot(direction, b.y.xyz), dot(direction, b.z.xyz));
    let half = vec3<f32>(b.x.w, b.y.w, b.z.w);
    let inverse = vec3<f32>(1.0) / select(vec3<f32>(1e-6), way, abs(way) > vec3<f32>(1e-6));
    let a = (-half - start) * inverse;
    let c = (half - start) * inverse;
    let enter = max3(min(a, c));
    let leave = min(max(a.x, c.x), min(max(a.y, c.y), max(a.z, c.z)));
    return vec2<f32>(enter, leave);
}

// How much of a light's source a box hides from `position`. The light lies
// along `direction`, `distance` away, and its source spans `source`
// radians across its half. The ray is clipped against the box's three
// slabs. It is tested where it enters the box, at the middle and where it
// leaves, or around where it passes nearest when it misses. At each point,
// the box's distance from the ray, over the width of the light's cone
// there, says how much of the source shows. A thin box cannot fall between
// two tests.
fn box_occlusion(position: vec3<f32>, direction: vec3<f32>, distance: f32, source: f32, b: GpuBox) -> f32 {
    let span = box_span(position, direction, b);
    let first = clamp(min(span.x, span.y), 0.02, distance);
    let last = clamp(max(span.x, span.y), 0.02, distance);
    if max(span.x, span.y) <= 0.02 || min(span.x, span.y) >= distance {
        return 0.0;
    }
    var lit = 1.0;
    for (var k = 0u; k < BOX_STEPS; k++) {
        let t = mix(first, last, f32(k) / f32(BOX_STEPS - 1u));
        let clear = box_distance(position + direction * t, b);
        lit = min(lit, saturate(0.5 + clear / (2.0 * t * source)));
    }
    return smoothstep(0.0, 1.0, 1.0 - lit);
}

// The model of the character whose sphere holds `origin`, nearest its
// centre in metres. `NO_OWNER` when there is none. Only a mesh with no tag
// asks this.
fn untagged_owner(origin: vec3<f32>) -> u32 {
    var owner = NO_OWNER;
    var best = 1e9;
    for (var c = 0u; c < min(shadows.count, CASTERS); c++) {
        let caster = caster_at(c);
        let apart = length(origin - caster.sphere.xyz);
        if apart < caster.sphere.w + UNTAGGED_REACH && apart < best {
            best = apart;
            owner = caster.lights.w;
        }
    }
    return owner;
}

// Whether a caster in sphere `sphere`, kept from the rooms in `unseen`, may
// shade a surface at `position` of room `room` facing `normal`. Its room
// must be linked with the surface's. It must not stand a storey above the
// surface. It must not stand behind the surface. A zero normal faces every
// way.
fn may_shade(sphere: vec4<f32>, unseen: vec4<u32>, position: vec3<f32>, normal: vec3<f32>, room: u32) -> bool {
    if room < VIS_ROOMS && (unseen[room / 32u] & (1u << (room % 32u))) != 0u {
        return false;
    }
    if sphere.y - sphere.w - position.y > STOREY {
        return false;
    }
    return dot(normal, sphere.xyz - position) >= -sphere.w;
}

// Character-caster variant of `may_shade`: tests `STOREY` against the caster's
// supporting floor height (`tiles.z`) rather than its airborne feet, so jumping
// over outdoor dunes keeps its shadow while upper-storey balconies stay blocked.
fn may_shade_caster(caster: GpuCaster, position: vec3<f32>, normal: vec3<f32>, room: u32) -> bool {
    if room < VIS_ROOMS && (caster.unseen[room / 32u] & (1u << (room % 32u))) != 0u {
        return false;
    }
    let floor_y = bitcast<f32>(caster.tiles.z);
    if floor_y - position.y > STOREY + 0.5 {
        return false;
    }
    return dot(normal, caster.sphere.xyz - position) >= -caster.sphere.w;
}

@if(!RAY_QUERIES) {
// Whether `position` falls inside one of `caster`'s tiles, seen from its
// light, and within the light's reach (`tile.depth.w`) in front of its
// near plane (`clip.z > 0.0`). A point past the tile's far end still
// counts while inside the light's reach (`tile_visibility`).
fn in_tiles(position: vec3<f32>, caster: GpuCaster) -> bool {
    let count = min(countOneBits(caster.tiles.y), TILES);
    for (var t = 0u; t < count; t++) {
        let tile = tile_at(caster.tiles.x + t);
        let clip = tile.view_proj * vec4<f32>(position, 1.0);
        if clip.w > 1e-4 && clip.w < tile.depth.w && clip.z > 0.0
            && abs(clip.x) < clip.w && abs(clip.y) < clip.w {
            return true;
        }
    }
    return false;
}
}

fn tile_lane(word: vec4<u32>, lane: u32) -> u32 {
    if lane == 0u {
        return word.x;
    } else if lane == 1u {
        return word.y;
    } else if lane == 2u {
        return word.z;
    }
    return word.w;
}

// Screen-space 32x18 tile bitmasks of casters (`x`), boxes 0..32 (`y`), and
// boxes 32..64 (`z`) whose reach spheres overlap `frag_xy`. Falls back to full
// masks on auxiliary views whose viewport does not match the main camera.
// Matches `light_tile_mask` in assuming no auxiliary shadowed camera shares the
// exact physical viewport size of the main scene camera.
fn shadow_tile_masks(frag_xy: vec2<f32>) -> vec3<u32> {
    let nc = min(shadows.count, CASTERS);
    let full_c = select((1u << nc) - 1u, 0xffffffffu, nc >= 32u);
    let nb = min(shadows.box_count, NEAR_BOXES);
    let nb_lo = min(nb, 32u);
    let nb_hi = select(0u, nb - 32u, nb > 32u);
    let full_lo = select((1u << nb_lo) - 1u, 0xffffffffu, nb_lo >= 32u);
    let full_hi = select((1u << nb_hi) - 1u, 0xffffffffu, nb_hi >= 32u);
    if shadows.tile_viewport.z <= 0.0 || shadows.tile_viewport.w <= 0.0
        || abs(view.viewport.z - shadows.tile_viewport.z) > 1.5
        || abs(view.viewport.w - shadows.tile_viewport.w) > 1.5
    {
        return vec3<u32>(full_c, full_lo, full_hi);
    }
    let drawn = view.main_pass_viewport;
    let rel = (frag_xy - drawn.xy) / max(drawn.zw, vec2<f32>(1.0));
    let tx = u32(clamp(floor(rel.x * 32.0), 0.0, 31.0));
    let ty = u32(clamp(floor(rel.y * 18.0), 0.0, 17.0));
    let idx = ty * 32u + tx;
    let word_idx = idx >> 2u;
    let lane = idx & 3u;
    return vec3<u32>(
        tile_lane(shadows.tile_casters[min(word_idx, TILE_MASK_WORDS - 1u)], lane) & full_c,
        tile_lane(shadows.tile_boxes_lo[min(word_idx, TILE_MASK_WORDS - 1u)], lane) & full_lo,
        tile_lane(shadows.tile_boxes_hi[min(word_idx, TILE_MASK_WORDS - 1u)], lane) & full_hi,
    );
}

// The characters whose shadows may fall on `position`, the nearest
// `NEAR_CASTERS` of those within `SHADOW_REACH` of it. Also the placeables'
// boxes, the nearest `NEAR_BOX_SLOTS` of those within `BOX_REACH`. The
// mesh's own model `owner`, and any caster `may_shade` turns away, are left
// out. Uses screen-space tile bitmasks and scalar register tracking.
fn near_casters(position: vec3<f32>, normal: vec3<f32>, room: u32, owner: u32, frag_xy: vec2<f32>) -> Near {
    var near = no_casters();
    near.owner = owner;
@if(RAY_QUERIES) {
    let allow_self = (lights.enhanced & CHAR_SELF_SHADOW_BIT) != 0u && shadows.rays != 0u;
} @else {
    let allow_self = false;
}
    let tile_masks = shadow_tile_masks(frag_xy);
    var cmask = tile_masks.x;
    let all = position - shadows.reach.xyz;
    if cmask != 0u && dot(all, all) < shadows.reach.w * shadows.reach.w {
        var d0 = 1e30; var d1 = 1e30; var d2 = 1e30; var d3 = 1e30; var d4 = 1e30; var d5 = 1e30;
        var i0 = 0u; var i1 = 0u; var i2 = 0u; var i3 = 0u; var i4 = 0u; var i5 = 0u;
        while cmask != 0u {
            let c = countTrailingZeros(cmask);
            cmask = cmask & (cmask - 1u);
            let sphere = shadows.casters[min(c, CASTERS - 1u)].sphere;
            let off = position - sphere.xyz;
            let apart2 = dot(off, off);
            let floor_y = bitcast<f32>(shadows.casters[min(c, CASTERS - 1u)].tiles.z);
            let aloft = max((sphere.y - sphere.w) - floor_y, 0.0);
            let reach = sphere.w + SHADOW_REACH + min(aloft * 2.5, 14.0);
            let is_own = shadows.casters[min(c, CASTERS - 1u)].lights.w == owner;
            if !(allow_self && owner != NO_OWNER && is_own) {
                if apart2 >= reach * reach
                    || floor_y - position.y > STOREY + 0.5
                    || dot(normal, sphere.xyz - position) < -sphere.w
                {
                    continue;
                }
                if is_own {
                    continue;
                }
            }
            if room < VIS_ROOMS
                && (shadows.casters[min(c, CASTERS - 1u)].unseen[room / 32u] & (1u << (room % 32u))) != 0u
            {
                continue;
            }
@if(!RAY_QUERIES) {
            // With Shadows at Low a caster casts only inside its tiles,
            // and darkens surfaces within `CONTACT_REACH` of its sphere.
            // A point outside both leaves the caster out.
            let contact_reach = sphere.w + CONTACT_REACH;
            if shadows.low != 0u && apart2 >= contact_reach * contact_reach && !in_tiles(position, shadows.casters[min(c, CASTERS - 1u)]) {
                continue;
            }
}
            var w_d = d0;
            var w_k = 0u;
            if d1 > w_d { w_d = d1; w_k = 1u; }
            if d2 > w_d { w_d = d2; w_k = 2u; }
            if d3 > w_d { w_d = d3; w_k = 3u; }
            if d4 > w_d { w_d = d4; w_k = 4u; }
            if d5 > w_d { w_d = d5; w_k = 5u; }
            if apart2 < w_d {
                if w_k == 0u { d0 = apart2; i0 = c; }
                else if w_k == 1u { d1 = apart2; i1 = c; }
                else if w_k == 2u { d2 = apart2; i2 = c; }
                else if w_k == 3u { d3 = apart2; i3 = c; }
                else if w_k == 4u { d4 = apart2; i4 = c; }
                else { d5 = apart2; i5 = c; }
            }
        }
        var cm = 0u;
        if d0 < 1e29 { cm = cm | (1u << i0); }
        if d1 < 1e29 { cm = cm | (1u << i1); }
        if d2 < 1e29 { cm = cm | (1u << i2); }
        if d3 < 1e29 { cm = cm | (1u << i3); }
        if d4 < 1e29 { cm = cm | (1u << i4); }
        if d5 < 1e29 { cm = cm | (1u << i5); }
        near.caster_mask = cm;
    }
    let all_boxes = position - shadows.box_reach.xyz;
    if (tile_masks.y | tile_masks.z) != 0u && dot(all_boxes, all_boxes) < shadows.box_reach.w * shadows.box_reach.w {
        var bd0 = 1e30; var bd1 = 1e30; var bd2 = 1e30; var bd3 = 1e30;
        var bi0 = 0u; var bi1 = 0u; var bi2 = 0u; var bi3 = 0u;
        for (var half = 0u; half < 2u; half++) {
            var bmask = select(tile_masks.y, tile_masks.z, half == 1u);
            let base_k = half * 32u;
            while bmask != 0u {
                let k = base_k + countTrailingZeros(bmask);
                bmask = bmask & (bmask - 1u);
                let near_box = near_box_at(k);
                if near_box.z == owner {
                    continue;
                }
                let box_idx = near_box.x;
                let centre = boxes.boxes[min(box_idx, BOXES - 1u)].centre;
                let reach = centre.w + BOX_REACH;
                let off = position - centre.xyz;
                let apart2 = dot(off, off);
                if apart2 >= reach * reach
                    || centre.y - centre.w - position.y > STOREY
                    || dot(normal, centre.xyz - position) < -centre.w
                {
                    continue;
                }
                if room < VIS_ROOMS
                    && (boxes.boxes[min(box_idx, BOXES - 1u)].unseen[room / 32u] & (1u << (room % 32u))) != 0u
                {
                    continue;
                }
                var w_d = bd0;
                var w_k = 0u;
                if bd1 > w_d { w_d = bd1; w_k = 1u; }
                if bd2 > w_d { w_d = bd2; w_k = 2u; }
                if bd3 > w_d { w_d = bd3; w_k = 3u; }
                if apart2 < w_d {
                    if w_k == 0u { bd0 = apart2; bi0 = k; }
                    else if w_k == 1u { bd1 = apart2; bi1 = k; }
                    else if w_k == 2u { bd2 = apart2; bi2 = k; }
                    else { bd3 = apart2; bi3 = k; }
                }
            }
        }
        var bcount = 0u;
        var bpacked = 0u;
        if bd0 < 1e29 { bpacked = bpacked | (bi0 << (bcount * 8u)); bcount = bcount + 1u; }
        if bd1 < 1e29 { bpacked = bpacked | (bi1 << (bcount * 8u)); bcount = bcount + 1u; }
        if bd2 < 1e29 { bpacked = bpacked | (bi2 << (bcount * 8u)); bcount = bcount + 1u; }
        if bd3 < 1e29 { bpacked = bpacked | (bi3 << (bcount * 8u)); bcount = bcount + 1u; }
        near.boxes = bcount;
        near.box_packed = bpacked;
    }
    return near;
}

// How much of a light's source a capsule hides from `position`. The light
// lies along `direction`, `distance` away. Its source spans `source`
// radians across its half (`cos_s = cos(source)`, `sin_s = sin(source)`).
// The capsule's point nearest the ray to the light stands for the capsule,
// as a sphere. The share hidden is how much of the source's disc that
// sphere's disc covers, as seen from the point.
fn capsule_occlusion(position: vec3<f32>, direction: vec3<f32>, distance: f32, source: f32, cos_s: f32, sin_s: f32, capsule: GpuCapsule) -> f32 {
    let a = capsule.a.xyz - position;
    let ba = capsule.b.xyz - capsule.a.xyz;
    let radius = capsule.a.w;
    let along = dot(ba, direction);
    let span = dot(ba, ba);
    let across = span - along * along;
    var s = 0.0;
    if across > 1e-6 {
        s = clamp((along * dot(a, direction) - dot(a, ba)) / across, 0.0, 1.0);
    } else if span > 1e-8 {
        s = clamp(-dot(a, ba) / span, 0.0, 1.0);
    }
    let centre = a + ba * s;
    let ahead = dot(centre, direction);
    if ahead <= 0.0 || ahead >= distance {
        return 0.0;
    }
    let gap2 = dot(centre, centre);
    let inv_gap = inverseSqrt(max(gap2, 1e-8));
    let sin_b = min(radius * inv_gap, 1.0);
    let cos_a = clamp(ahead * inv_gap, -1.0, 1.0);
    let cos_b = sqrt(max(1.0 - sin_b * sin_b, 0.0));
    let cos_sum = cos_b * cos_s - sin_b * sin_s;
    // Exact angular cull: `apart >= blocker + source` iff `cos(apart) <= cos(blocker + source)`.
    if cos_a <= cos_sum {
        return 0.0;
    }
    // Exact inner boundary: `apart <= |blocker - source|` iff `cos(apart) >= cos(blocker - source)`.
    // Interpolating in cosine space preserves exact penumbra start/end boundaries
    // without `asin`/`acos` per capsule (producing a slightly firmer cosine-shaped mid-fade).
    let cos_diff = cos_b * cos_s + sin_b * sin_s;
    let overlap = saturate((cos_a - cos_sum) / max(cos_diff - cos_sum, 1e-6));
    let covered = min(1.0, (sin_b * sin_b) / max(sin_s * sin_s, 1e-6));
    // A capsule only just in front of the surface, toward the light, hides
    // little, so it does not end at a hard line where it passes behind.
    let in_front = smoothstep(0.0, radius, ahead);
    return smoothstep(0.0, 1.0, overlap) * covered * in_front;
}

@if(!RAY_QUERIES) {
// A surface this much nearer the light than a tile's depth (in the tile's
// depth range) is not shaded by it.
const TILE_BIAS: f32 = 0.002;

// 1: a tile lookup first searches for what casts there (`tile_visibility`).
// 0 spreads the edge by the caster's centre, for measuring the search.
const TILE_SEARCH: u32 = 1u;

// Where a tile lookup reads around its point, as shares of how far the
// edge spreads. No two of the eight share a column or a row, so the widest
// gap between them across either axis is a quarter of the spread. A limb
// thinner than the spread (a leg under a low lamp) then always meets some
// of them. Four reads at the corners stepped over such a limb, and its
// shadow was dark along its edges and lit down its middle.
const TILE_TAPS: u32 = 8u;
const TILE_SPREAD: array<vec2<f32>, 8> = array<vec2<f32>, 8>(
    vec2<f32>(0.125, -0.375),
    vec2<f32>(-0.125, 0.375),
    vec2<f32>(0.625, 0.125),
    vec2<f32>(-0.375, -0.625),
    vec2<f32>(-0.625, 0.625),
    vec2<f32>(-0.875, -0.125),
    vec2<f32>(0.375, 0.875),
    vec2<f32>(0.875, -0.875),
);

// A depth of `tile` as a distance from its light (metres).
fn tile_metres(tile: GpuTile, depth: f32) -> f32 {
    let near = tile.depth.x;
    let far = tile.depth.y;
    if tile.depth.z > 0.5 {
        return near + depth * (far - near);
    }
    return far * near / max(far - depth * (far - near), 1e-4);
}

// How much of a light reaches `position` past the caster in `tile`. The
// caster's centre lies `ahead` metres from `position` toward the light,
// whose source spans `source` radians across its half. First the depths
// around the point's place in the tile are read, as far apart as the
// light's source would spread the edge from the caster's centre. Those
// nearer the light than the point are what casts there, and their mean
// distance in front of the point sets how far the edge spreads. So a
// shadow is sharp where it meets what casts it (a foot, a plank on the
// sand) and softer farther away. Then depth comparisons are read that far
// apart, each filtered over 2 by 2 texels. Both readings are spread as
// `TILE_SPREAD` says.
fn tile_visibility(position: vec3<f32>, ahead: f32, tan_s: f32, tile: GpuTile) -> f32 {
    let clip = tile.view_proj * vec4<f32>(position, 1.0);
    if clip.w <= 1e-4 || clip.z <= 0.0 {
        return 1.0;
    }
    let inv_w = 1.0 / clip.w;
    let ndc = clip.xyz * inv_w;
    if abs(ndc.x) >= 1.0 || abs(ndc.y) >= 1.0 {
        return 1.0;
    }
    let uv = tile.rect.xy + vec2<f32>(ndc.x + 1.0, 1.0 - ndc.y) * 0.5 * tile.rect.zw;
    let depth = min(ndc.z, 1.0) - TILE_BIAS;
    let texel = tile.span.y;
    let low = tile.rect.xy + vec2<f32>(texel);
    let high = tile.rect.xy + tile.rect.zw - vec2<f32>(texel);
    let layer = i32(tile.span.z);
    // With Shadows at Low, one depth comparison at the point, filtered over
    // 2 by 2 texels, gives a hard edge.
    if shadows.low != 0u {
        return textureSampleCompareLevel(tile_atlas, tile_sampler, clamp(uv, low, high), layer, depth);
    }
    // How far the edge spreads behind a gap of `metres`, as a share of the
    // atlas.
    let widest = tile.rect.z * 0.125;
    let tan_over_span = tan_s / tile.span.x * tile.rect.z;
    let search = clamp(tan_over_span * max(ahead, 0.0), texel, widest);
    let point = tile_metres(tile, depth);
    var reach = search;
    let last = vec2<i32>(textureDimensions(tile_atlas)) - 1;
    let clamped_layer = clamp(layer, 0, i32(textureNumLayers(tile_atlas)) - 1);
    let inv_texel = 1.0 / texel;
    var blockers = 0.0;
    var gap = 0.0;
    for (var k = 0u; k < TILE_TAPS * TILE_SEARCH; k++) {
        let at = clamp(uv + TILE_SPREAD[k] * search, low, high);
        let found = textureLoad(tile_atlas, clamp(vec2<i32>(at * inv_texel), vec2<i32>(0), last), clamped_layer, 0);
        if found < depth {
            blockers += 1.0;
            gap += point - tile_metres(tile, found);
        }
    }
    if TILE_SEARCH == 1u {
        if blockers == 0.0 {
            return 1.0;
        }
        reach = clamp(tan_over_span * (gap / blockers), texel, widest);
    }
    var lit = 0.0;
    for (var k = 0u; k < TILE_TAPS; k++) {
        lit += textureSampleCompareLevel(tile_atlas, tile_sampler, clamp(uv + TILE_SPREAD[k] * reach, low, high), layer, depth);
    }
    return smoothstep(0.0, 1.0, lit * (1.0 / f32(TILE_TAPS)));
}

// The kept tile of `near_box`'s placeable under the light whose bit is
// `lights`, or `NO_TILE`.
fn kept_tile(near_box: vec4<u32>, b: GpuBox, lights: u32) -> u32 {
    let wanted = firstTrailingBit(lights) + 1u;
    let slots = b.tiles.y;
    for (var slot = 0u; slot < min(slots, KEPT_LIGHTS); slot++) {
        if ((near_box.w >> (6u * slot)) & 63u) == wanted {
            return b.tiles.x + slot;
        }
    }
    return NO_TILE;
}
}

fn near_lights_mask(near: Near) -> u32 {
    var mask = 0u;
    var cm = near.caster_mask;
    while cm != 0u {
        let ci = countTrailingZeros(cm);
        cm = cm & (cm - 1u);
        mask |= shadows.casters[min(ci, CASTERS - 1u)].lights.x;
    }
    for (var k = 0u; k < near_box_count(near); k++) {
        mask |= near_box_at(near_box_slot(near, k)).y;
    }
    return mask;
}

// How much of light `index` of the list reaches `position` past the
// characters near it. It is 1 when all of it does and 0 when none does.
// Only the characters the light casts from are traced
// (`GpuCaster::lights`). Under Shadows at Ultra it is one ray toward the
// light (`ray_visibility`) in the place of the capsules, boxes and tiles.
// A fight's light's ray is then traced against the rooms too, so it runs
// with no caster near. The surface faces `normal`, which is 0 for a mesh
// without normals. Only a fight's ray reads it.
fn light_visibility(index: u32, light: GpuLight, position: vec3<f32>, normal: vec3<f32>, near: Near) -> f32 {
    return light_visibility_samples(index, light, position, normal, near, select(2u, 1u, light.kind.z == LIGHT_COMBAT));
}

fn light_visibility_samples(index: u32, light: GpuLight, position: vec3<f32>, normal: vec3<f32>, near: Near, ray_samples: u32) -> f32 {
    let fight = light.kind.z == LIGHT_COMBAT;
    var walls = false;
@if(RAY_QUERIES) {
    walls = fight && shadows.rays != 0u;
}
    if !walls && near.caster_mask == 0u && near.boxes == 0u {
        return 1.0;
    }
    let to_light = fight_point(light, position) - position;
    let distance = length(to_light);
    if distance < 1e-3 {
        return 1.0;
    }
    var source = max(atan(LAMP_SOURCE / distance), LEAST_SOURCE);
    let sun = light.position_radius.w >= SUN_RADIUS;
    if sun {
        source = SUN_SOURCE;
    } else if fight {
        source = max(atan((FIGHT_SOURCE + 0.5 * light.way.w) / distance), LEAST_SOURCE);
    }
@if(RAY_QUERIES) {
    if shadows.rays != 0u {
        return ray_visibility(position, normal, to_light / distance, select(distance, RAY_REACH, sun), select(source, SUN_RAY_SOURCE, sun), near, 1u << index, fight, ray_samples);
    }
    return 1.0;
} @else {
    return cone_visibility(position, to_light / distance, distance, source, near, 1u << index, fight);
}
}

@if(!RAY_QUERIES) {
// How much of a source along `direction`, `distance` away and `source`
// radians across its half, reaches `position` past the characters `near`
// it. Only the characters with a bit of `lights` set in their
// `GpuCaster::lights` are traced. A fight's light (`fight`) reads no
// placeable's kept tile.
fn cone_visibility(position: vec3<f32>, direction: vec3<f32>, distance: f32, source: f32, near: Near, lights: u32, fight: bool) -> f32 {
    let cos_s = cos(source);
    let sin_s = sin(source);
    let tan_s = sin_s / max(cos_s, 1e-6);
    var kept = 1.0;
    var cm = near.caster_mask;
    while cm != 0u {
        let ci = countTrailingZeros(cm);
        cm = cm & (cm - 1u);
        let caster = caster_at(ci);
        if lights != 0u && (caster.lights.x & lights) == 0u {
            continue;
        }
        // The cone toward the light must pass through the caster's sphere.
        let centre = caster.sphere.xyz - position;
        let ahead = dot(centre, direction);
        let perp = centre - direction * clamp(ahead, 0.0, distance);
        let r_cone = caster.sphere.w + max(ahead, 0.0) * source;
        if ahead <= -caster.sphere.w || dot(perp, perp) > r_cone * r_cone {
            continue;
        }
        var lit = 1.0;
        if lights != 0u && (caster.tiles.y & lights) != 0u {
            // The light has a tile of this caster. The tiles of the lights
            // before it in the list come first. A fight's light has one only
            // with Shadows at Low.
            let tile = caster.tiles.x + countOneBits(caster.tiles.y & (lights - 1u));
            lit = tile_visibility(position, ahead, tan_s, tile_at(tile));
        } else {
            let first = caster.lights.y;
            let end = capsules_end(first, caster.lights.z);
            for (var j = first; j < end; j++) {
                lit *= 1.0 - capsule_occlusion(position, direction, distance, source, cos_s, sin_s, capsule_at(j));
                if lit <= 0.002 {
                    break;
                }
            }
        }
        if lit < 0.999 {
            let gap = max(length(centre) - caster.sphere.w, 0.0);
            let reach = caster_reach(caster);
            let ease = 1.0 - smoothstep(reach - SHADOW_EASE, reach, gap);
            kept *= 1.0 - (1.0 - lit) * ease;
            if kept <= 0.002 {
                return 0.0;
            }
        }
    }
    for (var k = 0u; k < near_box_count(near); k++) {
        let near_box = near_box_at(near_box_slot(near, k));
        if lights != 0u && (near_box.y & lights) == 0u {
            continue;
        }
        let box_idx = near_box.x;
        let box_sphere = boxes.boxes[min(box_idx, BOXES - 1u)].centre;
        let centre = box_sphere.xyz - position;
        let ahead = dot(centre, direction);
        let perp = centre - direction * clamp(ahead, 0.0, distance);
        let r_cone = box_sphere.w + max(ahead, 0.0) * source;
        if ahead <= -box_sphere.w || dot(perp, perp) > r_cone * r_cone {
            continue;
        }
        let b = box_at(box_idx);
        // A box does not shadow a light inside it: a kolto tank's or a Star
        // Map's own light. Its box shaded a wide ring of floor round it from
        // that light, which the owner saw on Manaan (21 November 2026).
        if box_distance(position + direction * distance, b) <= 0.0 {
            continue;
        }
        // A light with a kept tile of the placeable reads the tile. The
        // rest trace its box, unless it casts from its tiles alone.
        var tile = NO_TILE;
        if !fight {
            tile = kept_tile(near_box, b, lights);
        }
        // A point inside a box above its sunken base is not shaded by it
        // (`inside_box`).
        if tile == NO_TILE && ((b.tiles.z & BOX_CASTS) == 0u || inside_box(position, b)) {
            continue;
        }
        let gap = max(length(centre) - b.centre.w, 0.0);
        let ease = 1.0 - smoothstep(BOX_REACH - 1.0, BOX_REACH, gap);
        if tile != NO_TILE {
            let lit = tile_visibility(position, ahead, tan_s, kept_tile_at(tile));
            kept *= 1.0 - (1.0 - lit) * ease;
        } else {
            kept *= 1.0 - box_occlusion(position, direction, distance, source, b) * ease;
        }
        if kept <= 0.002 {
            return 0.0;
        }
    }
    return kept;
}
}
