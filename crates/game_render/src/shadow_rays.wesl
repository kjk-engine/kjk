// Full-resolution compute pass for Ultra RT shadow rays (`shadow_rays.rs`).
//
// Runs after `early prepass` and before `main_opaque_pass_3d` at `@workgroup_size(8, 8, 1)`.
// Reads hardware depth-tested surface metadata from `surface_id_tex` (`R32Uint`) and writes
// packed shadow visibility into `out_shadows` (runtime-sized, supporting arbitrary resolutions).
// Tracing ray queries in compute lets RADV RDNA 2 keep the BVH traversal stack in on-chip
// LDS (`0 B` VRAM scratch) at 2-3x higher occupancy than the main fragment shader, while
// letting `odyssey.wesl` compile out `RAY_QUERIES` and VRAM scratch spills completely.

import bevy_render::view::View;

enable wgpu_ray_query;

const MAX_LIGHTS: u32 = 32u;
const TILE_MASK_WORDS: u32 = 144u;
const CASTERS: u32 = 32u;
const CAPSULES: u32 = 512u;
const NEAR_BOXES: u32 = 64u;
const NEAR_BOX_SLOTS: u32 = 4u;
const BOXES: u32 = 256u;
const TILES: u32 = 64u;
const KEPT_TILES: u32 = 256u;
const PROBE_SLOTS: u32 = 1024u;
const VIS_ROOMS: u32 = 128u;
const NO_OWNER: u32 = 0xffffffffu;

// Bit layout of `surface_id_tex` (`R32Uint`, written by `odyssey_prepass.wesl`):
//   bit 31: valid Odyssey geometry (cleared sky = 0)
//   bit 30: is_room
//   bit 29: shadowed
//   bit 28: is_unlit
//   bit 27: rt_direct excluded (unlit room: emissive/water/on-top/probed) | static_only (lit non-room)
//   bit 26: has_normal
//   bit 25: front_facing (back faces negate prepass `seen_normal` back to unturned `world_normal`)
//   bit 24: opaque_water (excluded from `rt_direct` only when `MODERN_WATER_BIT` is active)
//   bits 0..19: room index (0..=128) or resolved owner model index (0xfffff = NO_OWNER)
const SURF_VALID: u32 = 0x80000000u;
const SURF_ROOM: u32 = 0x40000000u;
const SURF_SHADOWED: u32 = 0x20000000u;
const SURF_UNLIT: u32 = 0x10000000u;
const SURF_FLAG27: u32 = 0x08000000u;
const SURF_HAS_NORMAL: u32 = 0x04000000u;
const SURF_FRONT_FACING: u32 = 0x02000000u;
const SURF_OPAQUE_WATER: u32 = 0x01000000u;
const SURF_ID_MASK: u32 = 0x000fffffu;

const MODERN_WATER_BIT: u32 = 16u;
const LIGHT_COMBAT: u32 = 1u;
const LIGHT_DYNAMIC_TYPE_ALL: u32 = 1u;
const LIGHT_SOURCE_ROOM_ANIMATED: u32 = 1u;

const BOX_CASTS: u32 = 1u;
const BOX_ROUND: u32 = 2u;
const SHADOW_REACH: f32 = 6.0;
const SHADOW_EASE: f32 = 2.0;
const BOX_REACH: f32 = 3.0;
const BOX_SINK: f32 = 0.15;
const STOREY: f32 = 2.0;
const CONTACT_REACH: f32 = 0.35;
const CONTACT_DARKNESS: f32 = 0.7;
const BOX_CONTACT: f32 = 0.6;
const ROOM_KEPT: f32 = 0.2;
const FILL_WEIGHT: f32 = 0.05;
const SKY_FILL: f32 = 1.25;
const OVERHEAD_WEIGHT: f32 = 0.05;
const OVERHEAD_SOURCE: f32 = 0.45;
const ROOM_LIGHT_DISTANCE: f32 = 1e4;
const BOX_STEPS: u32 = 3u;
const FIGHT_CORE: f32 = 0.45;
const INV_FIGHT_CORE_SQ: f32 = 1.0 / (FIGHT_CORE * FIGHT_CORE);
const COMBAT_WRAP: f32 = 0.25;
const FAINT: f32 = 0.002;
const COMBAT_SHADOW_SKIP: f32 = 0.004;

const LAMP_SOURCE: f32 = 0.35;
const LEAST_SOURCE: f32 = 0.08;
const SUN_SOURCE: f32 = 0.03;
const SUN_RAY_SOURCE: f32 = 0.005;
const FIGHT_SOURCE: f32 = 0.15;
const SUN_RADIUS: f32 = 100.0;

const RAY_REACH: f32 = 40.0;
const RAY_START: f32 = 0.002;
const RAY_LIFT: f32 = 0.03;
const RAY_MODEL: u32 = 0x3ffu;
const RAY_PROP: u32 = 0x10000u;
const RAY_DOOR: u32 = 0x20000u;
const RAY_ROOM: u32 = 0x40000u;
const RAY_MERGED: u32 = 0x80000u;
const RAY_BASE: u32 = 0xffffu;
const RAY_HAIR: u32 = 0x100000u;
// The share of a light that one hair card stops. It must match
// `odyssey_ray_shadows.wesl`.
const HAIR_CARD: f32 = 0.36;
const RAY_PROPS: u32 = 4u;
const RAY_ROOM_DOORS: u32 = 10u;
const RAY_CHARS: u32 = 0xf0u;

const DDGI_NEAR_DIM_X: i32 = 16;
const DDGI_NEAR_DIM_Y: i32 = 8;
const DDGI_NEAR_DIM_Z: i32 = 16;
const DDGI_FAR_BASE: u32 = 2048u;
const DDGI_FAR_DIM_X: i32 = 16;
const DDGI_FAR_DIM_Y: i32 = 16;
const DDGI_FAR_DIM_Z: i32 = 16;
const DDGI_TOTAL_COUNT: u32 = 6144u;

struct ShadowRaysParams {
    vp_bounds: vec4<f32>,
    dims_flags: vec4<u32>,
    // z: the casters with hair on cards, one bit for each.
    tex_dims: vec4<u32>,
    // x: contact_kept, y: always 0.0 (uniform unroll guard for RADV VGPR budget).
    extra: vec4<f32>,
}

struct ShadowRaysOut {
    vp_bounds: vec4<f32>,
    dims_flags: vec4<u32>,
    pixels: array<vec4<u32>>,
}

// Must match `odyssey_bindings.wesl` and `kjk_game::lights::GpuLight` field order exactly.
struct GpuLight {
    position_radius: vec4<f32>,
    color_multiplier: vec4<f32>,
    kind: vec4<u32>,
    way: vec4<f32>,
    unseen: vec4<u32>,
    aim: vec4<f32>,
}

// Must match `odyssey_bindings.wesl` and `kjk_game::lights::LightList` exactly.
struct LightList {
    flash_at: vec4<f32>,
    flash_colour: vec4<f32>,
    sun_pos_valid: vec4<f32>,
    sun_color: vec4<f32>,
    count: u32,
    enhanced: u32,
    combat_count: u32,
    visual_scales: u32,
    lights: array<GpuLight, 32>,
    light_masks: vec4<u32>,
    tile_viewport: vec4<f32>,
    tile_masks: array<vec4<u32>, 144>,
    world_origin: vec4<f32>,
    world_phase_xz: vec4<f32>,
    linear_colors: array<vec4<f32>, 32>,
}

struct GpuCaster {
    sphere: vec4<f32>,
    lights: vec4<u32>,
    unseen: vec4<u32>,
    tiles: vec4<u32>,
}

struct GpuTile {
    view_proj: mat4x4<f32>,
    rect: vec4<f32>,
    span: vec4<f32>,
    depth: vec4<f32>,
}

struct GpuCapsule {
    a: vec4<f32>,
    b: vec4<f32>,
}

struct ShadowList {
    debug: u32,
    count: u32,
    box_count: u32,
    tile_count: u32,
    low: u32,
    rays: u32,
    reach: vec4<f32>,
    box_reach: vec4<f32>,
    casters: array<GpuCaster, 32>,
    capsules: array<GpuCapsule, 512>,
    near_boxes: array<vec4<u32>, 64>,
    tiles: array<GpuTile, 64>,
    tile_viewport: vec4<f32>,
    tile_casters: array<vec4<u32>, 144>,
    tile_boxes_lo: array<vec4<u32>, 144>,
    tile_boxes_hi: array<vec4<u32>, 144>,
}

struct GpuBox {
    centre: vec4<f32>,
    x: vec4<f32>,
    y: vec4<f32>,
    z: vec4<f32>,
    unseen: vec4<u32>,
    tiles: vec4<u32>,
}

struct BoxList {
    count: u32,
    tile_count: u32,
    boxes: array<GpuBox, 256>,
    tiles: array<GpuTile, 256>,
}

struct GpuProbe {
    light: array<vec4<f32>, 6>,
}

struct ProbeList {
    mode: u32,
    lamps_off: u32,
    sun_way: vec4<f32>,
    sun_colour: vec4<f32>,
    sun_curve: vec4<f32>,
    sun2_way: vec4<f32>,
    sun2_colour: vec4<f32>,
    entries: array<GpuProbe, 1024>,
    room_lights: array<vec4<f32>, 1024>,
}

// Must match `odyssey_bindings.wesl` and `rt_gi.rs` (`origin_blocks` for World Streaming).
struct DdgiHeader {
    near_origin_flags: vec4<i32>,
    near_spacing_frame: vec4<f32>,
    far_origin_unused: vec4<i32>,
    far_spacing_maxd: vec4<f32>,
    cam_center: vec4<f32>,
    sky_ambient: vec4<f32>,
    bounce_params: vec4<f32>,
    far_params: vec4<f32>,
    origin_blocks: vec4<i32>,
}

struct DdgiProbe {
    cell_state: vec4<i32>,
    reloc: vec4<f32>,
    vis: array<vec2<f32>, 6>,
    irrad: array<vec2<u32>, 6>,
}

struct DdgiDyn {
    faces: array<vec2<u32>, 6>,
}

struct DdgiVolume {
    header: DdgiHeader,
    probes: array<DdgiProbe, 6144>,
    dyn_irrad: array<DdgiDyn, 2048>,
}

@group(0) @binding(0) var<uniform> view: View;
@group(0) @binding(1) var<uniform> sr_params: ShadowRaysParams;
@group(0) @binding(2) var depth_tex: texture_depth_2d;
@group(0) @binding(3) var normal_tex: texture_2d<f32>;
@group(0) @binding(4) var surface_id_tex: texture_2d<u32>;
@group(0) @binding(5) var scene_rays: acceleration_structure;
@group(0) @binding(6) var<storage, read> ray_numbers: array<u32>;
@group(0) @binding(7) var<storage, read> lights: LightList;
@group(0) @binding(8) var<storage, read> shadows: ShadowList;
@group(0) @binding(9) var<storage, read> boxes: BoxList;
@group(0) @binding(10) var<storage, read> probe_list: ProbeList;
@group(0) @binding(11) var<storage, read> ddgi: DdgiVolume;
@group(0) @binding(12) var<storage, read_write> out_shadows: ShadowRaysOut;
@group(0) @binding(13) var<storage, read_write> near_cache: array<vec2<u32>>;

fn max3(v: vec3<f32>) -> f32 {
    return max(v.x, max(v.y, v.z));
}

fn min3(v: vec3<f32>) -> f32 {
    return min(v.x, min(v.y, v.z));
}

fn light_at(slot: u32) -> GpuLight {
    return lights.lights[min(slot, MAX_LIGHTS - 1u)];
}

fn caster_at(slot: u32) -> GpuCaster {
    return shadows.casters[min(slot, CASTERS - 1u)];
}

fn capsule_at(slot: u32) -> GpuCapsule {
    return shadows.capsules[min(slot, CAPSULES - 1u)];
}

fn near_box_at(slot: u32) -> vec4<u32> {
    return shadows.near_boxes[min(slot, NEAR_BOXES - 1u)];
}

fn box_at(slot: u32) -> GpuBox {
    return boxes.boxes[min(slot, BOXES - 1u)];
}

fn capsules_end(first: u32, count: u32) -> u32 {
    return min(first + min(count, CAPSULES), CAPSULES);
}

fn caster_reach(caster: GpuCaster) -> f32 {
    let floor_y = bitcast<f32>(caster.tiles.z);
    let aloft = max((caster.sphere.y - caster.sphere.w) - floor_y, 0.0);
    return SHADOW_REACH + min(aloft * 2.5, 14.0);
}

struct Near {
    caster_mask: u32,
    boxes: u32,
    box_packed: u32,
    owner: u32,
    owner_is_char: bool,
}

fn near_box_count(near: Near) -> u32 {
    return min(near.boxes, NEAR_BOX_SLOTS);
}

fn near_box_slot(near: Near, slot: u32) -> u32 {
    return (near.box_packed >> (slot * 8u)) & 0xffu;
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

fn tile_index_of(frag_xy: vec2<f32>) -> u32 {
    let drawn = sr_params.vp_bounds;
    let rel = (frag_xy - drawn.xy) / max(drawn.zw, vec2<f32>(1.0));
    let tx = u32(clamp(floor(rel.x * 32.0), 0.0, 31.0));
    let ty = u32(clamp(floor(rel.y * 18.0), 0.0, 17.0));
    return ty * 32u + tx;
}

fn tile_combat_mask(frag_xy: vec2<f32>) -> u32 {
    let full = lights.light_masks.x;
    if full == 0u || lights.tile_viewport.z <= 0.0 || lights.tile_viewport.w <= 0.0 {
        return full;
    }
    if abs(view.viewport.z - lights.tile_viewport.z) > 1.5
        || abs(view.viewport.w - lights.tile_viewport.w) > 1.5
    {
        return full;
    }
    let idx = tile_index_of(frag_xy);
    let word = lights.tile_masks[min(idx >> 2u, TILE_MASK_WORDS - 1u)];
    return tile_lane(word, idx & 3u) & full;
}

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
    let idx = tile_index_of(frag_xy);
    let word_idx = idx >> 2u;
    let lane = idx & 3u;
    return vec3<u32>(
        tile_lane(shadows.tile_casters[min(word_idx, TILE_MASK_WORDS - 1u)], lane) & full_c,
        tile_lane(shadows.tile_boxes_lo[min(word_idx, TILE_MASK_WORDS - 1u)], lane) & full_lo,
        tile_lane(shadows.tile_boxes_hi[min(word_idx, TILE_MASK_WORDS - 1u)], lane) & full_hi,
    );
}

fn near_casters(position: vec3<f32>, normal: vec3<f32>, room: u32, owner: u32, tile_masks: vec3<u32>) -> Near {
    var near = Near(0u, 0u, 0u, owner, false);
    var cmask = tile_masks.x;
    let all = position - shadows.reach.xyz;
    if cmask != 0u && dot(all, all) < shadows.reach.w * shadows.reach.w {
        var d0 = 1e30; var d1 = 1e30; var d2 = 1e30; var d3 = 1e30; var d4 = 1e30; var d5 = 1e30;
        var i0 = 0u; var i1 = 0u; var i2 = 0u; var i3 = 0u; var i4 = 0u; var i5 = 0u;
        while cmask != 0u {
            let c = countTrailingZeros(cmask);
            cmask = cmask & (cmask - 1u);
            if owner != NO_OWNER && shadows.casters[min(c, CASTERS - 1u)].lights.w == owner {
                near.owner_is_char = true;
                continue;
            }
            let sphere = shadows.casters[min(c, CASTERS - 1u)].sphere;
            let off = position - sphere.xyz;
            let apart2 = dot(off, off);
            let floor_y = bitcast<f32>(shadows.casters[min(c, CASTERS - 1u)].tiles.z);
            let aloft = max((sphere.y - sphere.w) - floor_y, 0.0);
            let reach = sphere.w + SHADOW_REACH + min(aloft * 2.5, 14.0);
            if apart2 >= reach * reach
                || floor_y - position.y > STOREY + 0.5
                || dot(normal, sphere.xyz - position) < -sphere.w
            {
                continue;
            }
            if room < VIS_ROOMS
                && (shadows.casters[min(c, CASTERS - 1u)].unseen[room / 32u] & (1u << (room % 32u))) != 0u
            {
                continue;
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

fn fight_point(light: GpuLight, position: vec3<f32>) -> vec3<f32> {
    let at = light.position_radius.xyz;
    let half = light.way.w;
    if half <= 0.0 {
        return at;
    }
    let along = clamp(dot(position - at, light.way.xyz), -half, half);
    return at + light.way.xyz * along;
}

fn fight_falloff_d2(dist2: f32, radius: f32) -> f32 {
    let inv_r2 = 1.0 / max(radius * radius, 1e-8);
    let edge2 = dist2 * inv_r2;
    let window = saturate(1.0 - edge2 * edge2);
    return (window * window) / (1.0 + edge2 * INV_FIGHT_CORE_SQ);
}

fn reaches_room(light: GpuLight, room: u32) -> bool {
    if room >= VIS_ROOMS {
        return true;
    }
    return (light.unseen[room / 32u] & (1u << (room % 32u))) == 0u;
}

fn box_distance(position: vec3<f32>, b: GpuBox) -> f32 {
    let d = position - b.centre.xyz;
    let local = vec3<f32>(dot(d, b.x.xyz), dot(d, b.y.xyz), dot(d, b.z.xyz));
    let half = vec3<f32>(b.x.w, b.y.w, b.z.w);
    if (b.tiles.z & BOX_ROUND) != 0u {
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

fn inside_box(position: vec3<f32>, b: GpuBox) -> bool {
    if box_distance(position, b) > 0.0 {
        return false;
    }
    let lowest = b.centre.y - abs(b.x.y) * b.x.w - abs(b.y.y) * b.y.w - abs(b.z.y) * b.z.w;
    return position.y - lowest > BOX_SINK;
}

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

fn capsule_occlusion(position: vec3<f32>, direction: vec3<f32>, distance: f32, cos_s: f32, sin_s: f32, inv_sin_s2: f32, capsule: GpuCapsule) -> f32 {
    let a = capsule.a.xyz - position;
    let ba = capsule.b.xyz - capsule.a.xyz;
    let da = dot(direction, a);
    let dba = dot(direction, ba);
    if max(da, da + dba) <= 0.0 || min(da, da + dba) >= distance {
        return 0.0;
    }
    let ba2 = dot(ba, ba);
    var s = 0.0;
    if ba2 > 1e-8 {
        let denom = ba2 - dba * dba;
        if denom > 1e-8 {
            s = saturate((da * dba - dot(a, ba)) / denom);
        } else {
            let ta = clamp(da, 0.0, distance);
            let tb = clamp(da + dba, 0.0, distance);
            let ca = a - direction * ta;
            let cb = a + ba - direction * tb;
            s = select(0.0, 1.0, dot(cb, cb) < dot(ca, ca));
        }
    }
    let centre = a + ba * s;
    let radius = capsule.a.w;
    let ahead = da + dba * s;
    if ahead <= 0.0 || ahead >= distance {
        return 0.0;
    }
    let gap2 = dot(centre, centre);
    let inv_gap = inverseSqrt(max(gap2, 1e-8));
    let sin_b = min(radius * inv_gap, 1.0);
    let cos_a = clamp(ahead * inv_gap, -1.0, 1.0);
    let cos_b = sqrt(max(1.0 - sin_b * sin_b, 0.0));
    let cos_sum = cos_b * cos_s - sin_b * sin_s;
    if cos_a <= cos_sum {
        return 0.0;
    }
    let cos_diff = cos_b * cos_s + sin_b * sin_s;
    let overlap = saturate((cos_a - cos_sum) / max(cos_diff - cos_sum, 1e-6));
    let covered = min(1.0, (sin_b * sin_b) * inv_sin_s2);
    let in_front = smoothstep(0.0, radius, ahead);
    return smoothstep(0.0, 1.0, overlap) * covered * in_front;
}

fn room_light_of(model: u32) -> vec4<f32> {
    if model < PROBE_SLOTS {
        let room = probe_list.room_lights[min(model, PROBE_SLOTS - 1u)];
        if room.w > 0.0 {
            return room;
        }
    }
    return vec4<f32>(0.0, 1.0, 0.0, OVERHEAD_SOURCE);
}

fn room_light_visibility(position: vec3<f32>, near: Near) -> f32 {
    var cm = near.caster_mask;
    var kept = 1.0;
    while cm != 0u {
        let ci = countTrailingZeros(cm);
        cm = cm & (cm - 1u);
        let caster = caster_at(ci);
        let room = room_light_of(caster.lights.w);
        let direction = room.xyz;
        let centre = caster.sphere.xyz - position;
        let ahead = dot(centre, direction);
        let perp = centre - direction * clamp(ahead, 0.0, ROOM_LIGHT_DISTANCE);
        let r_cone = caster.sphere.w + max(ahead, 0.0) * room.w;
        if ahead <= -caster.sphere.w || dot(perp, perp) > r_cone * r_cone {
            continue;
        }
        let cos_s = cos(room.w);
        let sin_s = sin(room.w);
        let inv_sin_s2 = 1.0 / max(sin_s * sin_s, 1e-6);
        var lit = 1.0;
        let first = caster.lights.y;
        let end = capsules_end(first, caster.lights.z);
        for (var j = first; j < end; j++) {
            lit *= 1.0 - capsule_occlusion(position, direction, ROOM_LIGHT_DISTANCE, cos_s, sin_s, inv_sin_s2, capsule_at(j));
            if lit <= 0.002 {
                break;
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
        let box_idx = near_box.x;
        let box_sphere = boxes.boxes[min(box_idx, BOXES - 1u)].centre;
        let room = room_light_of(near_box.z);
        let direction = room.xyz;
        let source = room.w;
        let centre = box_sphere.xyz - position;
        let ahead = dot(centre, direction);
        let perp = centre - direction * clamp(ahead, 0.0, ROOM_LIGHT_DISTANCE);
        let r_cone = box_sphere.w + max(ahead, 0.0) * source;
        if ahead <= -box_sphere.w || dot(perp, perp) > r_cone * r_cone {
            continue;
        }
        let b = box_at(box_idx);
        if (b.tiles.z & BOX_CASTS) == 0u || inside_box(position, b) {
            continue;
        }
        let gap = max(length(centre) - b.centre.w, 0.0);
        let ease = 1.0 - smoothstep(BOX_REACH - 1.0, BOX_REACH, gap);
        kept *= 1.0 - box_occlusion(position, direction, ROOM_LIGHT_DISTANCE, source, b) * ease;
        if kept <= 0.002 {
            return 0.0;
        }
    }
    return kept;
}

fn contact_shade(position: vec3<f32>, normal: vec3<f32>, near: Near) -> f32 {
    var cm = near.caster_mask;
    var kept = 1.0;
    while cm != 0u {
        let ci = countTrailingZeros(cm);
        cm = cm & (cm - 1u);
        let sphere = shadows.casters[min(ci, CASTERS - 1u)].sphere;
        let reach = sphere.w + CONTACT_REACH;
        let off = position - sphere.xyz;
        if dot(off, off) >= reach * reach {
            continue;
        }
        let c_lights = shadows.casters[min(ci, CASTERS - 1u)].lights;
        let first = c_lights.y;
        let end = capsules_end(first, c_lights.z);
        for (var j = first; j < end; j++) {
            let capsule = capsule_at(j);
            let a = capsule.a.xyz;
            let ba = capsule.b.xyz - a;
            let s = saturate(dot(position - a, ba) / max(dot(ba, ba), 1e-8));
            let to_body = a + ba * s - position;
            let facing_raw = dot(normal, to_body);
            if facing_raw <= 0.0 {
                continue;
            }
            let radius = capsule.a.w;
            let max_d = radius + CONTACT_REACH;
            let gap2 = dot(to_body, to_body);
            if gap2 >= max_d * max_d {
                continue;
            }
            let inv_gap = inverseSqrt(max(gap2, 1e-8));
            let gap = gap2 * inv_gap;
            let clearance = gap - radius;
            let facing = min(facing_raw * inv_gap, 1.0);
            let near_body = 1.0 - smoothstep(0.0, CONTACT_REACH, clearance);
            let seen = min(1.0, (radius * radius) / max(gap2, 1e-8));
            kept *= 1.0 - CONTACT_DARKNESS * facing * near_body * seen;
        }
    }
    for (var k = 0u; k < near_box_count(near); k++) {
        let box_idx = near_box_at(near_box_slot(near, k)).x;
        let centre = boxes.boxes[min(box_idx, BOXES - 1u)].centre;
        let reach = centre.w + CONTACT_REACH;
        let to_box = centre.xyz - position;
        if dot(to_box, to_box) >= reach * reach {
            continue;
        }
        let facing_raw = dot(normal, to_box);
        if facing_raw <= 0.0 {
            continue;
        }
        let b = box_at(box_idx);
        if (b.tiles.z & BOX_CASTS) == 0u {
            continue;
        }
        let clearance = box_distance(position, b);
        if clearance >= CONTACT_REACH || inside_box(position, b) {
            continue;
        }
        let facing = min(facing_raw * inverseSqrt(max(dot(to_box, to_box), 1e-8)), 1.0);
        let near_box = 1.0 - smoothstep(0.0, CONTACT_REACH, clearance);
        kept *= 1.0 - CONTACT_DARKNESS * BOX_CONTACT * facing * near_box;
    }
    return kept;
}

fn ray_number(custom: u32, geometry: u32) -> u32 {
    if (custom & RAY_MERGED) != 0u {
        return ray_numbers[min((custom & RAY_BASE) + geometry, max(arrayLength(&ray_numbers), 1u) - 1u)];
    }
    return custom;
}

// How much of a light is stopped past one more hit (`ray_layers` in
// `odyssey_ray_shadows.wesl`). Only a character's own instance, whose number
// is `custom`, has hair.
fn ray_layers(stopped: f32, block: f32, custom: u32) -> f32 {
    if (custom & (RAY_PROP | RAY_MERGED | RAY_ROOM)) == 0u && (custom & RAY_HAIR) != 0u {
        return min(stopped + HAIR_CARD * block, 1.0);
    }
    return max(stopped, block);
}

struct ConeEval {
    hits: u32,
    char_mask: u32,
    eligible_chars: u32,
    full_chars: u32,
    t_min: f32,
    t_max: f32,
}

fn near_cone_eval(
    position: vec3<f32>,
    direction: vec3<f32>,
    distance: f32,
    tan_s: f32,
    near: Near,
    light_bit: u32,
) -> ConeEval {
    var hits = 0u;
    var char_mask = 0u;
    var eligible_chars = 0u;
    var full_chars = 0u;
    var t_min = 1e30;
    var t_max = 0.0;
    let sec_s = sqrt(1.0 + tan_s * tan_s);
    var cm = near.caster_mask;
    while cm != 0u {
        let ci = countTrailingZeros(cm);
        cm = cm & (cm - 1u);
        let caster = caster_at(ci);
        if light_bit != 0u && (caster.lights.x & light_bit) == 0u {
            continue;
        }
        let centre = caster.sphere.xyz - position;
        let ahead = dot(centre, direction);
        let r_sph = caster.sphere.w + 0.15;
        if ahead > -r_sph && ahead < distance + r_sph {
            let perp = centre - direction * clamp(ahead, 0.0, distance);
            let r_cone = r_sph * sec_s + max(ahead, 0.0) * tan_s;
            if dot(perp, perp) <= r_cone * r_cone {
                let bit = 1u << ci;
                eligible_chars = eligible_chars | bit;
                char_mask = char_mask | (16u << (ci & 3u));
                hits = hits | 1u;
                let dist2 = dot(centre, centre);
                let full_r = caster.sphere.w + max(caster_reach(caster) - SHADOW_EASE, 0.0);
                if dist2 <= full_r * full_r {
                    full_chars = full_chars | bit;
                }
                let dist_c = sqrt(dist2);
                // Same 0.35 m skinned/cloth bounding slack as `odyssey_ray_shadows.wesl`.
                let r_bound = caster.sphere.w + 0.35;
                t_min = min(t_min, max(dist_c - r_bound, RAY_START));
                t_max = max(t_max, dist_c + r_bound);
            }
        }
    }
    for (var k = 0u; k < near_box_count(near); k++) {
        let near_box = near_box_at(near_box_slot(near, k));
        if light_bit != 0u && (near_box.y & light_bit) == 0u {
            continue;
        }
        let b = boxes.boxes[min(near_box.x, BOXES - 1u)].centre;
        let centre = b.xyz - position;
        let ahead = dot(centre, direction);
        let r_sph = b.w + 0.15;
        if ahead <= -r_sph || ahead >= distance + r_sph {
            continue;
        }
        let perp = centre - direction * clamp(ahead, 0.0, distance);
        let r_cone = r_sph * sec_s + max(ahead, 0.0) * tan_s;
        if dot(perp, perp) <= r_cone * r_cone {
            hits = hits | 2u;
            let dist_b = length(centre);
            let r_bound = b.w + 0.35;
            t_min = min(t_min, max(dist_b - r_bound, RAY_START));
            t_max = max(t_max, dist_b + r_bound);
        }
    }
    return ConeEval(hits, char_mask, eligible_chars, full_chars, t_min, t_max);
}

fn gradient_noise(pixel: vec2<f32>) -> f32 {
    return fract(52.9829189 * fract(dot(pixel, vec2<f32>(0.06711056, 0.00583715))));
}

fn ray_noise_xy(ray_pixel: vec2<f32>) -> vec2<f32> {
    let frame = sr_params.dims_flags.w % 1024u;
    let moved = vec2<f32>(5.588238 * f32(frame % 64u));
    return vec2<f32>(
        gradient_noise(ray_pixel + moved),
        gradient_noise(ray_pixel.yx + vec2<f32>(31.0, 7.0) + moved),
    );
}

fn ray_blocks_env(custom: u32, geometry: u32, position: vec3<f32>, near: Near, eligible_chars: u32, full_chars: u32, light_bit: u32) -> f32 {
    if (custom & (RAY_PROP | RAY_MERGED | RAY_ROOM)) == 0u {
        let slot = (custom >> 10u) & 63u;
        let bit = 1u << slot;
        if (eligible_chars & bit) == 0u {
            return 0.0;
        }
        if (full_chars & bit) != 0u {
            return 1.0;
        }
        let caster = caster_at(slot);
        let gap = max(length(caster.sphere.xyz - position) - caster.sphere.w, 0.0);
        let reach = caster_reach(caster);
        return 1.0 - smoothstep(reach - SHADOW_EASE, reach, gap);
    }
    let number = ray_number(custom, geometry);
    if (number & (RAY_ROOM | RAY_DOOR)) != 0u {
        return 0.0;
    }
    let model = number & RAY_MODEL;
    if near.owner != NO_OWNER && model == (near.owner & RAY_MODEL) {
        return 0.0;
    }
    for (var k = 0u; k < near_box_count(near); k++) {
        let near_box = near_box_at(near_box_slot(near, k));
        if (near_box.z & RAY_MODEL) != model {
            continue;
        }
        if light_bit != 0u && (near_box.y & light_bit) == 0u {
            return 0.0;
        }
        let b = box_at(near_box.x);
        let gap = max(length(b.centre.xyz - position) - b.centre.w, 0.0);
        return 1.0 - smoothstep(BOX_REACH - 1.0, BOX_REACH, gap);
    }
    return 0.0;
}

// Returns true when no non-full-shadow caster sharing a hardware TLAS bucket
// in `char_mask` intersects the ray cone on `[t_lo, t_hi]`, proving that every
// character hit inside `char_mask` is guaranteed opaque (`block == 1.0`). A
// character with hair on cards counts as one that is not in full shadow.
fn bucket_chars_opaque_safe(
    position: vec3<f32>,
    direction: vec3<f32>,
    distance: f32,
    tan_s: f32,
    char_mask: u32,
    full_chars: u32,
    t_lo: f32,
    t_hi: f32,
) -> bool {
    if char_mask == 0u {
        return true;
    }
    let nc = min(shadows.count, CASTERS);
    let valid_c = select((1u << nc) - 1u, 0xffffffffu, nc >= 32u);
    var bmask = 0u;
    if (char_mask & 16u) != 0u { bmask |= 0x11111111u; }
    if (char_mask & 32u) != 0u { bmask |= 0x22222222u; }
    if (char_mask & 64u) != 0u { bmask |= 0x44444444u; }
    if (char_mask & 128u) != 0u { bmask |= 0x88888888u; }
    var other = (bmask & valid_c) & ~(full_chars & ~sr_params.tex_dims.z);
    if other == 0u {
        return true;
    }
    let sec_s = sqrt(1.0 + tan_s * tan_s);
    while other != 0u {
        let ci = countTrailingZeros(other);
        other = other & (other - 1u);
        let s = shadows.casters[min(ci, CASTERS - 1u)].sphere;
        let c = s.xyz - position;
        let ahead = dot(c, direction);
        let r_sph = s.w + 0.35;
        if ahead > t_lo - r_sph && ahead < t_hi + r_sph {
            let perp = c - direction * clamp(ahead, 0.0, distance);
            let r_cone = r_sph * sec_s + max(ahead, 0.0) * tan_s;
            if dot(perp, perp) <= r_cone * r_cone {
                return false;
            }
        }
    }
    return true;
}

fn ray_visibility_env(
    position: vec3<f32>,
    direction: vec3<f32>,
    distance: f32,
    source: f32,
    near: Near,
    light_bit: u32,
    ray_samples: u32,
    noise: vec2<f32>,
) -> f32 {
    var query: ray_query;
    let tan_s = tan(source);
    let eval = near_cone_eval(position, direction, distance, tan_s, near, light_bit);
    let cone_hits = eval.hits;
    if cone_hits == 0u {
        return 1.0;
    }
    let eligible_chars = eval.eligible_chars;
    let full_chars = eval.full_chars;
    let ray_mask = eval.char_mask
        | select(0u, RAY_PROPS, (cone_hits & 2u) != 0u);
    let opaque_safe = (cone_hits & 2u) == 0u
        && eligible_chars == full_chars
        && bucket_chars_opaque_safe(
            position,
            direction,
            distance,
            tan_s,
            eval.char_mask,
            full_chars,
            max(RAY_START, eval.t_min),
            min(min(distance * sqrt(1.0 + tan_s * tan_s), RAY_REACH), eval.t_max),
        );
    let ray_flags = select(0u, RAY_FLAG_FORCE_OPAQUE, opaque_safe)
        | RAY_FLAG_TERMINATE_ON_FIRST_HIT;
    let side = normalize(select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 1.0, 0.0), abs(direction.x) > 0.9));
    let across = normalize(cross(direction, side));
    let up = cross(across, direction);
    // Uniform always-true guard (`extra.y == 0.0`) prevents LLVM/RADV from unrolling
    // `ray_samples` iterations of the `rayQueryProceed` loop into VGPR scratch spills.
    let n_samples = select(0u, ray_samples, sr_params.extra.y >= 0.0);
    var vis_sum = 0.0;
    for (var s = 0u; s < n_samples; s++) {
        let r = select(noise, vec2<f32>(1.0 - noise.x, fract(noise.y + 0.5)), s == 1u);
        let turn = 6.2831853 * r.y;
        let offset = (across * cos(turn) + up * sin(turn)) * (sqrt(r.x) * tan_s);
        let way = direction + offset;
        let length_of_way = max(length(way), 1e-6);
        let toward = way / length_of_way;
        let start = max(RAY_START, eval.t_min);
        let reach = min(min(distance * length_of_way, RAY_REACH), eval.t_max);
        if reach <= start {
            vis_sum = vis_sum + 1.0;
            continue;
        }
        var soft_block = 0.0;
        rayQueryInitialize(&query, scene_rays, RayDesc(ray_flags, ray_mask, start, reach, position, toward));
        while rayQueryProceed(&query) {
            let hit = rayQueryGetCandidateIntersection(&query);
            let block = ray_blocks_env(hit.instance_custom_data, hit.geometry_index, position, near, eligible_chars, full_chars, light_bit);
            soft_block = ray_layers(soft_block, block, hit.instance_custom_data);
            if soft_block >= 0.99 {
                rayQueryConfirmIntersection(&query);
            }
        }
        let hit = rayQueryGetCommittedIntersection(&query);
        vis_sum = vis_sum + select(1.0 - soft_block, 0.0, hit.kind != RAY_QUERY_INTERSECTION_NONE);
    }
    return vis_sum / f32(ray_samples);
}

fn light_visibility_env(index: u32, light: GpuLight, position: vec3<f32>, near: Near, ray_samples: u32, noise: vec2<f32>) -> f32 {
    if near.caster_mask == 0u && near.boxes == 0u {
        return 1.0;
    }
    let to_light = light.position_radius.xyz - position;
    let distance = length(to_light);
    if distance < 1e-3 {
        return 1.0;
    }
    let sun = light.position_radius.w >= SUN_RADIUS;
    let source = select(max(atan(LAMP_SOURCE / distance), LEAST_SOURCE), SUN_RAY_SOURCE, sun);
    return ray_visibility_env(
        position,
        to_light / distance,
        select(distance, RAY_REACH, sun),
        source,
        near,
        1u << index,
        ray_samples,
        noise,
    );
}

fn ray_blocks_combat(custom: u32, geometry: u32, position: vec3<f32>, near: Near, eligible_chars: u32, full_chars: u32, light_bit: u32) -> f32 {
    if (custom & (RAY_PROP | RAY_MERGED | RAY_ROOM)) == 0u {
        let slot = (custom >> 10u) & 63u;
        let bit = 1u << slot;
        if (eligible_chars & bit) == 0u {
            return 0.0;
        }
        if (full_chars & bit) != 0u {
            return 1.0;
        }
        let caster = caster_at(slot);
        let gap = max(length(caster.sphere.xyz - position) - caster.sphere.w, 0.0);
        let reach = caster_reach(caster);
        return 1.0 - smoothstep(reach - SHADOW_EASE, reach, gap);
    }
    let number = ray_number(custom, geometry);
    if (number & RAY_ROOM) != 0u {
        return 1.0;
    }
    let model = number & RAY_MODEL;
    if near.owner != NO_OWNER && model == (near.owner & RAY_MODEL) {
        return 0.0;
    }
    if (number & RAY_DOOR) != 0u {
        return 1.0;
    }
    for (var k = 0u; k < near_box_count(near); k++) {
        let near_box = near_box_at(near_box_slot(near, k));
        if (near_box.z & RAY_MODEL) != model {
            continue;
        }
        if light_bit != 0u && (near_box.y & light_bit) == 0u {
            return 0.0;
        }
        let b = box_at(near_box.x);
        let gap = max(length(b.centre.xyz - position) - b.centre.w, 0.0);
        return 1.0 - smoothstep(BOX_REACH - 1.0, BOX_REACH, gap);
    }
    return 0.0;
}

fn ray_visibility_combat(
    position: vec3<f32>,
    normal: vec3<f32>,
    direction: vec3<f32>,
    distance: f32,
    source: f32,
    near: Near,
    light_bit: u32,
    ray_samples: u32,
    noise: vec2<f32>,
) -> f32 {
    var query: ray_query;
    let tan_s = tan(source);
    let eval = near_cone_eval(position, direction, distance, tan_s, near, light_bit);
    let cone_hits = eval.hits;
    let eligible_chars = eval.eligible_chars;
    let full_chars = eval.full_chars;
    let opaque_safe = (near.owner == NO_OWNER || near.owner_is_char)
        && (cone_hits & 2u) == 0u
        && eligible_chars == full_chars
        && bucket_chars_opaque_safe(
            position,
            direction,
            distance,
            tan_s,
            eval.char_mask,
            full_chars,
            0.0,
            min(distance * sqrt(1.0 + tan_s * tan_s), RAY_REACH),
        );
    let ray_flags = select(0u, RAY_FLAG_FORCE_OPAQUE, opaque_safe)
        | RAY_FLAG_TERMINATE_ON_FIRST_HIT;
    let ray_mask = RAY_ROOM_DOORS
        | eval.char_mask
        | select(0u, RAY_PROPS, (cone_hits & 2u) != 0u);
    let side = normalize(select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 1.0, 0.0), abs(direction.x) > 0.9));
    let across = normalize(cross(direction, side));
    let up = cross(across, direction);
    let n_samples = select(0u, ray_samples, sr_params.extra.y >= 0.0);
    let has_n = dot(normal, normal) >= 1e-8;
    var vis_sum = 0.0;
    for (var s = 0u; s < n_samples; s++) {
        let r = select(noise, vec2<f32>(1.0 - noise.x, fract(noise.y + 0.5)), s == 1u);
        let turn = 6.2831853 * r.y;
        let offset = (across * cos(turn) + up * sin(turn)) * (sqrt(r.x) * tan_s);
        let way = direction + offset;
        let length_of_way = max(length(way), 1e-6);
        let raw_toward = way / length_of_way;
        let raw_reach = min(distance * length_of_way, RAY_REACH);
        let lift = normal * (RAY_LIFT * select(-1.0, 1.0, dot(normal, raw_toward) >= 0.0));
        let light_at_pt = position + raw_toward * raw_reach;
        let origin = position + lift;
        let path = light_at_pt - origin;
        let path_length = length(path);
        let toward = path / max(path_length, 1e-4);
        let reach = path_length - RAY_LIFT;
        let start = select(RAY_LIFT, RAY_START, has_n);
        if reach <= start {
            vis_sum = vis_sum + 1.0;
            continue;
        }
        var soft_block = 0.0;
        rayQueryInitialize(&query, scene_rays, RayDesc(ray_flags, ray_mask, start, reach, origin, toward));
        while rayQueryProceed(&query) {
            let hit = rayQueryGetCandidateIntersection(&query);
            let block = ray_blocks_combat(hit.instance_custom_data, hit.geometry_index, position, near, eligible_chars, full_chars, light_bit);
            soft_block = ray_layers(soft_block, block, hit.instance_custom_data);
            if soft_block >= 0.99 {
                rayQueryConfirmIntersection(&query);
            }
        }
        let hit = rayQueryGetCommittedIntersection(&query);
        vis_sum = vis_sum + select(1.0 - soft_block, 0.0, hit.kind != RAY_QUERY_INTERSECTION_NONE);
    }
    return vis_sum / f32(ray_samples);
}

fn light_visibility_combat(index: u32, light: GpuLight, position: vec3<f32>, normal: vec3<f32>, near: Near, ray_samples: u32, noise: vec2<f32>) -> f32 {
    let to_light = fight_point(light, position) - position;
    let distance = length(to_light);
    if distance < 1e-3 {
        return 1.0;
    }
    let sun = light.position_radius.w >= SUN_RADIUS;
    let source = select(max(atan((FIGHT_SOURCE + 0.5 * light.way.w) / distance), LEAST_SOURCE), SUN_RAY_SOURCE, sun);
    return ray_visibility_combat(
        position,
        normal,
        to_light / distance,
        select(distance, RAY_REACH, sun),
        source,
        near,
        1u << index,
        ray_samples,
        noise,
    );
}

fn room_light_weight(light: GpuLight, position: vec3<f32>, normal: vec3<f32>, room: u32) -> vec3<f32> {
    if light.kind.x != 0u
        || light.kind.z == LIGHT_COMBAT
        || light.kind.w == LIGHT_SOURCE_ROOM_ANIMATED
        || !reaches_room(light, room)
    {
        return vec3<f32>(0.0);
    }
    let radius = light.position_radius.w;
    let to_light = light.position_radius.xyz - position;
    let dist2 = dot(to_light, to_light);
    if dist2 >= radius * radius {
        return vec3<f32>(0.0);
    }
    let inv_dist = inverseSqrt(max(dist2, 1e-8));
    let facing = max(0.0, dot(normal, to_light * inv_dist));
    if facing <= 0.0 {
        return vec3<f32>(0.0);
    }
    let distance = dist2 * inv_dist;
    let falloff = (radius * radius) / ((radius + distance) * (radius + distance));
    let reach = 1.0 - smoothstep(0.9 * radius, radius, distance);
    let weight = light.color_multiplier.rgb * (light.color_multiplier.w * falloff * reach * facing);
    if max3(weight) < 1e-3 {
        return vec3<f32>(0.0);
    }
    return weight;
}

fn room_shadow_factor(position: vec3<f32>, normal: vec3<f32>, room: u32, near: Near, noise: vec2<f32>) -> vec3<f32> {
    if near.caster_mask == 0u && near.boxes == 0u {
        return vec3<f32>(1.0);
    }
    let up = OVERHEAD_WEIGHT * saturate(normal.y);
    let cast_mask = near_lights_mask(near) & lights.light_masks.y & lights.light_masks.w;
    var weights = vec3<f32>(FILL_WEIGHT + select(0.0, up, shadows.low == 0u));
    var active_cast = 0u;
    var env_mask = lights.light_masks.y & lights.light_masks.w;
    while env_mask != 0u {
        let i = countTrailingZeros(env_mask);
        env_mask = env_mask & (env_mask - 1u);
        let light = light_at(i);
        let weight = room_light_weight(light, position, normal, room);
        if max3(weight) == 0.0 {
            continue;
        }
        weights = weights + weight;
        if light.position_radius.w >= SUN_RADIUS {
            weights = weights + weight * SKY_FILL;
        }
        if (cast_mask & (1u << i)) != 0u {
            active_cast = active_cast | (1u << i);
        }
    }
    var blocked = vec3<f32>(0.0);
    var mask = active_cast;
    while mask != 0u {
        let i = countTrailingZeros(mask);
        mask = mask & (mask - 1u);
        let light = light_at(i);
        let weight = room_light_weight(light, position, normal, room);
        // Skip lights whose maximum shadow delta is under 0.45 LSB of the 8-bit output.
        if max3(weight / weights) < 0.0018 {
            continue;
        }
        blocked = blocked + weight * (1.0 - light_visibility_env(i, light, position, near, 2u, noise));
    }
    if up > 0.0 && shadows.low == 0u && (up / min3(weights)) >= 0.0018 {
        let overhead = room_light_visibility(position, near);
        blocked = blocked + vec3<f32>(up * (1.0 - overhead));
    }
    let contact = mix(1.0, contact_shade(position, normal, near), sr_params.extra.x);
    return max(vec3<f32>(1.0) - blocked / weights, vec3<f32>(ROOM_KEPT)) * contact;
}

fn ddgi_near_slot_of(cell: vec3<i32>) -> u32 {
    let sx = u32(cell.x) & 15u;
    let sy = u32(cell.y) & 7u;
    let sz = u32(cell.z) & 15u;
    return sx | (sy << 4u) | (sz << 7u);
}

fn ddgi_far_slot_of(cell: vec3<i32>) -> u32 {
    let sx = u32(cell.x) & 15u;
    let sy = u32(cell.y) & 15u;
    let sz = u32(cell.z) & 15u;
    return DDGI_FAR_BASE + (sx | (sy << 4u) | (sz << 8u));
}

fn ddgi_cascade_cov(is_far: bool, world_pos: vec3<f32>, geom_normal: vec3<f32>, view_dir: vec3<f32>) -> vec2<f32> {
    let origin = select(ddgi.header.near_origin_flags.xyz, ddgi.header.far_origin_unused.xyz, is_far);
    let spacing = max(
        select(ddgi.header.near_spacing_frame.xyz, ddgi.header.far_spacing_maxd.xyz, is_far),
        vec3<f32>(0.1),
    );
    let dims = select(
        vec3<i32>(DDGI_NEAR_DIM_X, DDGI_NEAR_DIM_Y, DDGI_NEAR_DIM_Z),
        vec3<i32>(DDGI_FAR_DIM_X, DDGI_FAR_DIM_Y, DDGI_FAR_DIM_Z),
        is_far,
    );
    let n_bias = select(0.12, 0.24, is_far);
    let v_bias = select(0.06, 0.10, is_far);
    let p_bias = world_pos + geom_normal * n_bias + view_dir * v_bias;
    let fade_end_cells = select(vec3<f32>(5.75, 2.15, 5.75), vec3<f32>(5.75, 5.75, 5.75), is_far);
    let d_rel = abs(p_bias - ddgi.header.cam_center.xyz) / (fade_end_cells * spacing);
    let r = max(length(d_rel.xz), d_rel.y);
    if r >= 1.06 {
        return vec2<f32>(r, 0.0);
    }
    let cell_bias = ddgi.header.origin_blocks.xyz * select(
        vec3<i32>(32, 12, 32),
        vec3<i32>(9, 6, 9),
        is_far,
    );
    let grid_f = p_bias / spacing - vec3<f32>(0.5);
    let base_cell = vec3<i32>(floor(grid_f));
    let frac = grid_f - vec3<f32>(base_cell);
    var cov_w = 0.0;
    let n_corners = select(0u, 8u, sr_params.extra.y >= 0.0);
    for (var corner = 0u; corner < n_corners; corner++) {
        let dx = i32(corner & 1u);
        let dy = i32((corner >> 1u) & 1u);
        let dz = i32(corner >> 2u);
        let cell = base_cell + vec3<i32>(dx, dy, dz);
        if cell.x < origin.x || cell.x >= origin.x + dims.x
            || cell.y < origin.y || cell.y >= origin.y + dims.y
            || cell.z < origin.z || cell.z >= origin.z + dims.z
        {
            continue;
        }
        let tri = select(1.0 - frac.x, frac.x, dx == 1)
            * select(1.0 - frac.y, frac.y, dy == 1)
            * select(1.0 - frac.z, frac.z, dz == 1);
        if tri <= 1e-4 {
            continue;
        }
        let abs_cell = cell + cell_bias;
        let slot = select(ddgi_near_slot_of(abs_cell), ddgi_far_slot_of(abs_cell), is_far);
        let cs = ddgi.probes[min(slot, DDGI_TOTAL_COUNT - 1u)].cell_state;
        if cs.w <= 0 || any(cs.xyz != abs_cell) {
            continue;
        }
        let back_r = unpack2x16float(ddgi.probes[min(slot, DDGI_TOTAL_COUNT - 1u)].irrad[0].y).y;
        let valid_w = 1.0 - smoothstep(0.25, 0.45, back_r);
        cov_w = cov_w + tri * valid_w;
    }
    return vec2<f32>(r, cov_w);
}

// Conservative full-coverage check across both near (C0) and far (C1) DDGI cascades,
// matching `odyssey_ray_gi.wesl::ddgi_sample` with safety margins for normal-map bias.
fn ddgi_full_coverage(world_pos: vec3<f32>, geom_normal: vec3<f32>) -> bool {
    let flags = ddgi.header.near_origin_flags.w;
    if (flags & 1) == 0 {
        return false;
    }
    let far_only = (flags & 64) != 0;
    let view_dir = normalize(view.world_position - world_pos);
    if !far_only {
        let c0 = ddgi_cascade_cov(false, world_pos, geom_normal, view_dir);
        if c0.x < 0.60 && c0.y >= 0.40 {
            return true;
        }
        if c0.x < 1.06 && c0.y < 0.40 {
            return false;
        }
    }
    let c1 = ddgi_cascade_cov(true, world_pos, geom_normal, view_dir);
    return c1.x < 0.56 && c1.y >= 0.40;
}

fn world_from_screen(frame_uv: vec2<f32>, depth_val: f32) -> vec3<f32> {
    let ndc = vec4<f32>(frame_uv.x * 2.0 - 1.0, 1.0 - frame_uv.y * 2.0, depth_val, 1.0);
    let world_h = view.world_from_clip * ndc;
    let w_sign = select(-1.0, 1.0, world_h.w >= 0.0);
    return world_h.xyz / (max(abs(world_h.w), 1e-6) * w_sign);
}

fn pack_u8(v: f32) -> u32 {
    return u32(round(clamp(v, 0.0, 1.0) * 255.0));
}

fn sr_tiled_idx(px: u32, py: u32, dims_x: u32) -> u32 {
    let tiles_x = (dims_x + 7u) >> 3u;
    return (((py >> 3u) * tiles_x + (px >> 3u)) << 6u) | ((py & 7u) << 3u) | (px & 7u);
}

fn write_near_cache(idx: u32, near: Near) {
    let ncap = max(arrayLength(&near_cache), 1u) - 1u;
    let b0 = near.box_packed & 63u;
    let b1 = (near.box_packed >> 8u) & 63u;
    let b2 = (near.box_packed >> 16u) & 63u;
    let b3 = (near.box_packed >> 24u) & 63u;
    let packed_b = b0
        | (b1 << 6u)
        | (b2 << 12u)
        | (b3 << 18u)
        | (min(near.boxes, NEAR_BOX_SLOTS) << 24u)
        | select(0u, 1u << 27u, near.owner_is_char);
    near_cache[min(idx, ncap)] = vec2<u32>(near.caster_mask, packed_b);
}

fn read_near_cache(idx: u32, owner: u32) -> Near {
    let ncap = max(arrayLength(&near_cache), 1u) - 1u;
    let v = near_cache[min(idx, ncap)];
    let boxes_cnt = (v.y >> 24u) & 7u;
    let owner_is_char = (v.y & (1u << 27u)) != 0u;
    let b0 = v.y & 63u;
    let b1 = (v.y >> 6u) & 63u;
    let b2 = (v.y >> 12u) & 63u;
    let b3 = (v.y >> 18u) & 63u;
    let bp = b0 | (b1 << 8u) | (b2 << 16u) | (b3 << 24u);
    return Near(v.x, boxes_cnt, bp, owner, owner_is_char);
}

@compute @workgroup_size(8, 8, 1)
fn main_env(@builtin(global_invocation_id) gid: vec3<u32>) {
    let dims = sr_params.dims_flags.xy;
    if gid.x >= dims.x || gid.y >= dims.y {
        return;
    }
    if gid.x == 0u && gid.y == 0u {
        out_shadows.vp_bounds = sr_params.vp_bounds;
        out_shadows.dims_flags = sr_params.dims_flags;
    }
    let out_cap = max(arrayLength(&out_shadows.pixels), 1u) - 1u;
    let idx = sr_tiled_idx(gid.x, gid.y, dims.x);
    let cache_near = (sr_params.dims_flags.z & 8u) != 0u;

    let vp_origin = sr_params.vp_bounds.xy;
    let tex_max = max(vec2<i32>(sr_params.tex_dims.xy), vec2<i32>(1)) - vec2<i32>(1);
    let tap = clamp(vec2<i32>(vp_origin) + vec2<i32>(gid.xy), vec2<i32>(0), tex_max);
    let packed = textureLoad(surface_id_tex, tap, 0i).r;
    if (packed & SURF_VALID) == 0u {
        out_shadows.pixels[min(idx, out_cap)] = vec4<u32>(0u);
        if cache_near {
            near_cache[min(idx, max(arrayLength(&near_cache), 1u) - 1u)] = vec2<u32>(0u);
        }
        return;
    }

    let frag_xy = vec2<f32>(tap) + vec2<f32>(0.5);
    let shadowed = (packed & SURF_SHADOWED) != 0u;
    let tile_masks = select(vec3<u32>(0u), shadow_tile_masks(frag_xy), shadowed && shadows.rays != 0u);
    if (tile_masks.x | tile_masks.y | tile_masks.z) == 0u {
        out_shadows.pixels[min(idx, out_cap)] = vec4<u32>(0xffffffffu, 0x00ffffffu, 0xffffffffu, 0xffffffffu);
        if cache_near {
            near_cache[min(idx, max(arrayLength(&near_cache), 1u) - 1u)] = vec2<u32>(0u);
        }
        return;
    }

    let depth_val = textureLoad(depth_tex, tap, 0i);
    if depth_val <= 1e-6 {
        out_shadows.pixels[min(idx, out_cap)] = vec4<u32>(0u);
        if cache_near {
            near_cache[min(idx, max(arrayLength(&near_cache), 1u) - 1u)] = vec2<u32>(0u);
        }
        return;
    }

    let is_room = (packed & SURF_ROOM) != 0u;
    let is_unlit = (packed & SURF_UNLIT) != 0u;
    let flag27 = (packed & SURF_FLAG27) != 0u;
    let has_normal = (packed & SURF_HAS_NORMAL) != 0u;
    let is_front = (packed & SURF_FRONT_FACING) != 0u;
    let is_opaque_water = (packed & SURF_OPAQUE_WATER) != 0u && (lights.enhanced & MODERN_WATER_BIT) != 0u;
    let id20 = packed & SURF_ID_MASK;

    let room = select(VIS_ROOMS, min(id20, VIS_ROOMS), is_room);
    let rt_excluded = is_room && is_unlit && (flag27 || is_opaque_water);
    let static_only = !is_unlit && flag27;

    let vp_size = max(sr_params.vp_bounds.zw, vec2<f32>(1.0));
    let tap_uv = (frag_xy - vp_origin) / vp_size;
    let world_pos = world_from_screen(tap_uv, depth_val);
    let raw_n = textureLoad(normal_tex, tap, 0i).rgb * 2.0 - vec3<f32>(1.0);
    var geom_normal = select(vec3<f32>(0.0, 1.0, 0.0), normalize(raw_n), dot(raw_n, raw_n) > 1e-6);
    if has_normal && !is_front {
        geom_normal = -geom_normal;
    }
    let surface_normal = select(vec3<f32>(0.0), geom_normal, has_normal);

    // Owner (including untagged meshes resolved from exact mesh origin) is packed in `odyssey_prepass.wesl`.
    let owner = select(select(id20, NO_OWNER, id20 == SURF_ID_MASK), NO_OWNER, is_room);

    let near = near_casters(world_pos, surface_normal, room, owner, tile_masks);
    if cache_near {
        write_near_cache(idx, near);
    }
    if near.caster_mask == 0u && near.boxes == 0u {
        out_shadows.pixels[min(idx, out_cap)] = vec4<u32>(0xffffffffu, 0x00ffffffu, 0xffffffffu, 0xffffffffu);
        return;
    }

    let noise = ray_noise_xy(vec2<f32>(tap));
    var w1 = 0x00ffffffu;
    var w2 = 0xffffffffu;
    var s1_vis7 = 127u;
    var s2_vis8 = 255u;

    let rt_direct_on = (sr_params.dims_flags.z & 2u) != 0u;
    let rt_gi_on = (sr_params.dims_flags.z & 4u) != 0u;

    if is_unlit {
        let rt_here = is_room && !rt_excluded && rt_direct_on;
        let skip_rs = rt_here && rt_gi_on && ddgi_full_coverage(world_pos, geom_normal);
        if has_normal && !skip_rs {
            let mult = room_shadow_factor(world_pos, geom_normal, room, near, noise);
            w1 = pack_u8(mult.x) | (pack_u8(mult.y) << 8u) | (pack_u8(mult.z) << 16u);
        }
        if rt_here && has_normal && near.caster_mask != 0u {
            let chars_near = Near(near.caster_mask, 0u, 0u, NO_OWNER, false);
            let sun_iters = select(0u, 2u, sr_params.extra.y >= 0.0);
            for (var si = 0u; si < sun_iters; si++) {
                let s_way = select(probe_list.sun_way, probe_list.sun2_way, si == 1u);
                if s_way.w > 0.5 && dot(geom_normal, s_way.xyz) > 0.0 {
                    let c_vis = ray_visibility_env(world_pos, s_way.xyz, 20.0, SUN_RAY_SOURCE, chars_near, 0u, 1u, noise);
                    if si == 0u {
                        s1_vis7 = u32(round(clamp(c_vis, 0.0, 1.0) * 127.0));
                    } else {
                        s2_vis8 = pack_u8(c_vis);
                    }
                }
            }
        }
    } else {
        // Rank shadowing env lights by irradiance contribution so the 4 packed
        // `(index, vis)` slots always hold the 4 strongest shadowing lamps even
        // in dense multi-lamp halls.
        var nmask = lights.light_masks.y & lights.light_masks.w & near_lights_mask(near);
        if static_only {
            nmask = nmask & lights.light_masks.z;
        }
        var ci0 = 0xffu; var ci1 = 0xffu; var ci2 = 0xffu; var ci3 = 0xffu;
        var cv0 = 255u; var cv1 = 255u; var cv2 = 255u; var cv3 = 255u;
        var cs0 = 0.0; var cs1 = 0.0; var cs2 = 0.0; var cs3 = 0.0;
        while nmask != 0u {
            let i = countTrailingZeros(nmask);
            nmask = nmask & (nmask - 1u);
            let light = light_at(i);
            let to_l = light.position_radius.xyz - world_pos;
            let d2 = dot(to_l, to_l);
            let rad = light.position_radius.w + 3.0;
            if d2 >= rad * rad {
                continue;
            }
            let dist = sqrt(max(d2, 1e-8));
            let ndotl = dot(geom_normal, to_l / dist);
            if has_normal && ndotl < -0.15 {
                continue;
            }
            let r = light.position_radius.w;
            let falloff = (r * r) / ((r + dist) * (r + dist));
            let score = lights.linear_colors[min(i, MAX_LIGHTS - 1u)].w * falloff * select(1.0, max(ndotl, 0.05), has_normal);
            var min_k = 0u;
            var min_s = cs0;
            if cs1 < min_s { min_s = cs1; min_k = 1u; }
            if cs2 < min_s { min_s = cs2; min_k = 2u; }
            if cs3 < min_s { min_s = cs3; min_k = 3u; }
            if score <= min_s {
                continue;
            }
            let vis = light_visibility_env(i, light, world_pos, near, 2u, noise);
            if vis < 0.999 {
                let v8 = pack_u8(vis);
                if min_k == 0u { ci0 = i; cv0 = v8; cs0 = score; }
                else if min_k == 1u { ci1 = i; cv1 = v8; cs1 = score; }
                else if min_k == 2u { ci2 = i; cv2 = v8; cs2 = score; }
                else { ci3 = i; cv3 = v8; cs3 = score; }
            }
        }
        w1 = cv0 | (cv1 << 8u) | (cv2 << 16u) | (cv3 << 24u);
        w2 = ci0 | (ci1 << 8u) | (ci2 << 16u) | (ci3 << 24u);
    }

    let w0 = 0x80ffffffu | (s1_vis7 << 24u);
    let w3 = 0x00ffffffu | (s2_vis8 << 24u);
    out_shadows.pixels[min(idx, out_cap)] = vec4<u32>(w0, w1, w2, w3);
}

@compute @workgroup_size(8, 8, 1)
fn main_combat(@builtin(global_invocation_id) gid: vec3<u32>) {
    let dims = sr_params.dims_flags.xy;
    if gid.x >= dims.x || gid.y >= dims.y || shadows.rays == 0u {
        return;
    }
    let vp_origin = sr_params.vp_bounds.xy;
    let tex_max = max(vec2<i32>(sr_params.tex_dims.xy), vec2<i32>(1)) - vec2<i32>(1);
    let tap = clamp(vec2<i32>(vp_origin) + vec2<i32>(gid.xy), vec2<i32>(0), tex_max);
    let frag_xy = vec2<f32>(tap) + vec2<f32>(0.5);
    let cmask = tile_combat_mask(frag_xy);
    if cmask == 0u {
        return;
    }

    let packed = textureLoad(surface_id_tex, tap, 0i).r;
    if (packed & SURF_VALID) == 0u {
        return;
    }
    let is_room = (packed & SURF_ROOM) != 0u;
    let is_unlit = (packed & SURF_UNLIT) != 0u;
    if !is_room && is_unlit {
        return;
    }

    let depth_val = textureLoad(depth_tex, tap, 0i);
    if depth_val <= 1e-6 {
        return;
    }

    let flag27 = (packed & SURF_FLAG27) != 0u;
    let static_only = !is_unlit && flag27;

    let vp_size = max(sr_params.vp_bounds.zw, vec2<f32>(1.0));
    let tap_uv = (frag_xy - vp_origin) / vp_size;
    let world_pos = world_from_screen(tap_uv, depth_val);

    var i0 = 0u; var i1 = 0u; var i2 = 0u;
    var s0 = 0.0; var s1 = 0.0; var s2 = 0.0;
    var rem = cmask;
    while rem != 0u {
        let i = countTrailingZeros(rem);
        rem = rem & (rem - 1u);
        let light = light_at(i);
        if !is_room && static_only && light.kind.y != LIGHT_DYNAMIC_TYPE_ALL {
            continue;
        }
        let radius = light.position_radius.w;
        let half_len = light.way.w;
        let center_off = light.position_radius.xyz - world_pos;
        let max_r = radius + max(half_len, 0.0);
        let center_d2 = dot(center_off, center_off);
        if center_d2 >= max_r * max_r {
            continue;
        }
        var d2 = center_d2;
        if half_len > 0.0 {
            let along = clamp(dot(-center_off, light.way.xyz), -half_len, half_len);
            let to_l = center_off + light.way.xyz * along;
            d2 = dot(to_l, to_l);
        }
        if d2 >= radius * radius {
            continue;
        }
        let score = lights.linear_colors[min(i, MAX_LIGHTS - 1u)].w * fight_falloff_d2(d2, radius);
        if score <= FAINT {
            continue;
        }
        var min_k = 0u;
        var min_s = s0;
        if s1 < min_s { min_s = s1; min_k = 1u; }
        if s2 < min_s { min_s = s2; min_k = 2u; }
        if score > min_s {
            if min_k == 0u { i0 = i; s0 = score; }
            else if min_k == 1u { i1 = i; s1 = score; }
            else { i2 = i; s2 = score; }
        }
    }
    if max(s0, max(s1, s2)) <= COMBAT_SHADOW_SKIP {
        return;
    }

    let idx = sr_tiled_idx(gid.x, gid.y, dims.x);
    let out_cap = max(arrayLength(&out_shadows.pixels), 1u) - 1u;
    let has_normal = (packed & SURF_HAS_NORMAL) != 0u;
    let is_front = (packed & SURF_FRONT_FACING) != 0u;
    let id20 = packed & SURF_ID_MASK;

    let raw_n = textureLoad(normal_tex, tap, 0i).rgb * 2.0 - vec3<f32>(1.0);
    var geom_normal = select(vec3<f32>(0.0, 1.0, 0.0), normalize(raw_n), dot(raw_n, raw_n) > 1e-6);
    if has_normal && !is_front {
        geom_normal = -geom_normal;
    }
    let surface_normal = select(vec3<f32>(0.0), geom_normal, has_normal);
    let noise = ray_noise_xy(vec2<f32>(tap));

    let owner = select(select(id20, NO_OWNER, id20 == SURF_ID_MASK), NO_OWNER, is_room);
    let near = read_near_cache(idx, owner);

    var best_s = s0;
    var primary = 0u;
    if s1 > best_s { best_s = s1; primary = 1u; }
    if s2 > best_s { best_s = s2; primary = 2u; }

    var cidx0 = 0xffu; var cidx1 = 0xffu; var cidx2 = 0xffu;
    var cvis0 = 255u; var cvis1 = 255u; var cvis2 = 255u;
    let slot_limit = select(0u, 3u, sr_params.extra.y >= 0.0);
    for (var k = 0u; k < slot_limit; k++) {
        let sk = select(select(s0, s1, k == 1u), s2, k == 2u);
        if sk <= COMBAT_SHADOW_SKIP {
            continue;
        }
        let ik = select(select(i0, i1, k == 1u), i2, k == 2u);
        let light = light_at(ik);
        // Back-facing pixels receive only `COMBAT_WRAP` (0.25x) diffuse and zero specular,
        // so skip tracing when the back-facing contribution cannot reach `COMBAT_SHADOW_SKIP`.
        if has_normal && light.kind.x == 0u && sk * COMBAT_WRAP <= COMBAT_SHADOW_SKIP {
            let to_c = light.position_radius.xyz - world_pos;
            let max_shift = max(light.way.w, 0.0);
            if dot(geom_normal, to_c) < -(0.35 * length(to_c) + max_shift) {
                continue;
            }
        }
        let samples = select(1u, 2u, k == primary);
        let vis = light_visibility_combat(ik, light, world_pos, surface_normal, near, samples, noise);
        let v8 = pack_u8(vis);
        if k == 0u { cidx0 = ik; cvis0 = v8; }
        else if k == 1u { cidx1 = ik; cvis1 = v8; }
        else { cidx2 = ik; cvis2 = v8; }
    }
    if cvis0 == 255u && cvis1 == 255u && cvis2 == 255u {
        return;
    }
    let prev_w0 = out_shadows.pixels[min(idx, out_cap)].x;
    let prev_w3 = out_shadows.pixels[min(idx, out_cap)].w;
    out_shadows.pixels[min(idx, out_cap)].x = (prev_w0 & 0xff000000u) | cvis0 | (cvis1 << 8u) | (cvis2 << 16u);
    out_shadows.pixels[min(idx, out_cap)].w = (prev_w3 & 0xff000000u) | cidx0 | (cidx1 << 8u) | (cidx2 << 16u);
}
