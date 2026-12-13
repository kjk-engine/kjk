// The fog grid (`fog_grid.rs`): light scattered by the air, held in a grid of
// 160 by 90 by 64 cells over the view.
//
// FOG_DEPTH     (`depth_bounds`): reduces the scene depth buffer to per-column
//                                 farthest slice indices so occluded slices are skipped.
// FOG_INJECT    (`inject`):       lights each active cell from the frustum-culled lamps
//                                 that reach its block, blended with the previous frame's grid.
// FOG_INTEGRATE (`integrate`):    sums the active cells along each column, front to back.
// FOG_COMPOSITE (`composite`):    adds the fog sum (and optional sky haze when
//                                 `FOG_WITH_SKY_HAZE` is enabled) to the scene in one pass.

import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput;
import kjk::rain_map;

@if(FOG_RAYS) enable wgpu_ray_query;

// Volumetrics at Low (`FOG_LOW`) draws a grid of half the cells each way.
@if(!FOG_LOW) const GRID_X: u32 = 160u;
@if(!FOG_LOW) const GRID_Y: u32 = 90u;
@if(!FOG_LOW) const GRID_Z: u32 = 64u;
@if(FOG_LOW) const GRID_X: u32 = 80u;
@if(FOG_LOW) const GRID_Y: u32 = 45u;
@if(FOG_LOW) const GRID_Z: u32 = 32u;
// 8 * 3 * 4 = 96 threads = 3 full SIMD-32 groups on Apple GPUs, dividing both full and low grids.
const BLOCK_X: u32 = 8u;
const BLOCK_Y: u32 = 3u;
const BLOCK_Z: u32 = 4u;
const BLOCK_CELLS: u32 = 96u;
const BLOCK_LIGHTS: u32 = 256u;
const PI: f32 = 3.14159265;
const MAX_POCKETS: u32 = 24u;
// At Ultra, the most lamps each cell traces a ray to: the brightest there.
// The others are cut by their beam maps, or not at all, as at High.
const RAY_LAMPS: u32 = 6u;

struct FogGrid {
    world_from_view: mat4x4<f32>,
    view_from_world: mat4x4<f32>,
    prev_view_from_world: mat4x4<f32>,
    // The projection's x scale, y scale, x offset and y offset.
    proj: vec4<f32>,
    prev_proj: vec4<f32>,
    // clip_from_view[3][2], [2][2] and [3][3], to turn depth into distance;
    // w: the core of a lamp's light on a drop (`air_light.rs`), in metres (<= 0 disables air_out).
    depth_proj: vec4<f32>,
    // xyz: the camera, w: 1 when the previous frame's grid can be used.
    cam_pos: vec4<f32>,
    // near, far, ln(far / near), this frame's depth jitter.
    grid: vec4<f32>,
    // density (extinction per metre), scattering scale, anisotropy, history weight.
    fog: vec4<f32>,
    // a plain lamp's core in metres (`drop_light`), jitter x, jitter y, the scattering's
    // gain times the Volumetric Strength.
    halo: vec4<f32>,
    bounds: vec4<u32>,
    // light count, frame, debug, pocket count.
    counts: vec4<u32>,
    // The area's air (`weather_air.rs`). rgb: the colour it gives to light.
    air_colour: vec4<f32>,
    // rgb: its own glow under open sky (linear), w: how much its density
    // wavers in the wind.
    air_ambient: vec4<f32>,
    // xyz: the way toward the sun.
    air_sun_way: vec4<f32>,
    // rgb: the sun's light the air scatters under open sky.
    air_sun: vec4<f32>,
    // x: the height (y) under which the air is densest, y: 1 over the
    // metres in which it halves above it (0: the same at every height),
    // z: the time in seconds.
    air_height: vec4<f32>,
    // xyz: the wind, metres a second.
    air_wind: vec4<f32>,
    // Each pocket: xyz its foot, w its radius; then x how far up it
    // reaches, y the density it adds.
    pockets: array<vec4<f32>, 48>,
}

struct FogLight {
    // xyz: world position, w: reach in the air.
    pos_radius: vec4<f32>,
    // rgb: linear colour times the light's air value, w: core radius.
    colour_core: vec4<f32>,
    // xyz: aim, w: cone threshold (0 = every way).
    aim: vec4<f32>,
    // xyz: the line a long lamp lies along, w: half its length (0 for a point).
    way: vec4<f32>,
}

// A face of a light's shadow map (`fog_beams.rs`).
struct BeamFace {
    // From the world to the face's frame: x right, y up, z along its look.
    from_world: mat4x4<f32>,
    // x: the scale to the map's -1 to 1, y: 1 for the sun's flat map,
    // z: the nearest depth it holds, w: the farthest.
    info: vec4<f32>,
}

struct FogBeams {
    // x: how many of the first lights have maps, y: 1 to trace rays toward
    // every lamp, z: the sun's face plus 1 (0: none), w: a map's size.
    counts: vec4<u32>,
    // For each light with maps: x its first face, y how many, z 1 when they
    // stand along the light's line.
    slots: array<vec4<u32>, 16>,
    faces: array<BeamFace, 24>,
}

@if(FOG_COMPOSITE && FOG_WITH_SKY_HAZE) {
struct SkyHaze {
    depth_proj: vec4<f32>,
    bounds: vec4<u32>,
    small: vec4<u32>,
    source: vec4<f32>,
    haze: vec4<f32>,
    tint: vec4<f32>,
    to_previous: mat4x4<f32>,
    proj: vec4<f32>,
    prev_proj: vec4<f32>,
}
}

@if(FOG_DEPTH) {
@group(0) @binding(0) var<uniform> fog: FogGrid;
@group(0) @binding(1) var depth_tex: texture_depth_2d;
@group(0) @binding(2) var depth_out: texture_storage_2d<r32float, write>;
}
@if(FOG_INJECT) {
@group(0) @binding(0) var<uniform> fog: FogGrid;
@group(0) @binding(1) var<storage, read> lights: array<FogLight>;
@group(0) @binding(2) var history_tex: texture_3d<f32>;
@group(0) @binding(3) var grid_sampler: sampler;
@group(0) @binding(4) var out_tex: texture_storage_3d<rgba16float, write>;
@group(0) @binding(5) var rain_heights: texture_2d<f32>;
@group(0) @binding(6) var<storage, read> rain_params: rain_map::RainMapParams;
@group(0) @binding(7) var air_out: texture_storage_3d<rgba16float, write>;
@group(0) @binding(8) var<storage, read> cull_lights: array<vec4<f32>>;
@group(0) @binding(9) var depth_bounds: texture_2d<f32>;
@group(1) @binding(0) var<uniform> beams: FogBeams;
@group(1) @binding(1) var beam_maps: texture_2d_array<f32>;
}
@if(FOG_INJECT && FOG_RAYS) {
@group(1) @binding(2) var scene_rays: acceleration_structure;
}
@if(FOG_INTEGRATE) {
@group(0) @binding(0) var<uniform> fog: FogGrid;
@group(0) @binding(1) var injected_tex: texture_3d<f32>;
@group(0) @binding(2) var out_tex: texture_storage_3d<rgba16float, write>;
@group(0) @binding(3) var depth_bounds: texture_2d<f32>;
}
@if(FOG_COMPOSITE) {
@group(0) @binding(0) var<uniform> fog: FogGrid;
@group(0) @binding(1) var integrated_tex: texture_3d<f32>;
@group(0) @binding(2) var grid_sampler: sampler;
@group(0) @binding(3) var depth_tex: texture_depth_2d;
}
@if(FOG_COMPOSITE && FOG_WITH_SKY_HAZE) {
@group(1) @binding(0) var<uniform> sky: SkyHaze;
@group(1) @binding(1) var sky_blurred: texture_2d<f32>;
@group(1) @binding(2) var sky_sampler: sampler;
}

// Distance along the view axis at slice coordinate `s` (0 at the near end, GRID_Z at the far end).
fn slice_depth(s: f32) -> f32 {
    return fog.grid.x * exp(s / f32(GRID_Z) * fog.grid.z);
}

fn depth_slice(z: f32) -> f32 {
    return (log2(max(z, 1e-4)) - log2(fog.grid.x)) * (f32(GRID_Z) / (fog.grid.z * 1.44269504));
}

fn view_distance(depth: f32) -> f32 {
    if fog.depth_proj.z < 0.5 {
        return fog.depth_proj.x / max(depth, 1e-9);
    }
    return (fog.depth_proj.x - depth) / fog.depth_proj.y;
}

// The view-space direction through `uv` (y down), scaled so its depth is 1.
fn view_ray(uv: vec2<f32>, proj: vec4<f32>) -> vec3<f32> {
    let ndc = vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    return vec3<f32>((ndc.x + proj.z) / proj.x, (ndc.y + proj.w) / proj.y, -1.0);
}

fn sanitize(c: vec3<f32>) -> vec3<f32> {
    let valid = (c >= vec3<f32>(0.0)) & (c < vec3<f32>(1e20));
    return select(vec3<f32>(0.0), clamp(c, vec3<f32>(0.0), vec3<f32>(60000.0)), valid);
}

@if(FOG_DEPTH) {
var<workgroup> depth_shared: array<f32, 32>;

@compute @workgroup_size(4, 8, 1)
fn depth_bounds(
    @builtin(workgroup_id) wid: vec3<u32>,
    @builtin(local_invocation_id) lid: vec3<u32>,
) {
    if wid.x >= GRID_X || wid.y >= GRID_Y {
        return;
    }
    let lane = lid.y * 4u + lid.x;
    if fog.depth_proj.z >= 0.5 {
        if lane == 0u {
            textureStore(depth_out, wid.xy, vec4<f32>(f32(GRID_Z), 0.0, 0.0, 0.0));
        }
        return;
    }
    let vp_origin = fog.bounds.xy;
    let vp_size = max(fog.bounds.zw - fog.bounds.xy, vec2<u32>(1u));
    let max_px = fog.bounds.zw - vec2<u32>(1u);
    let x0 = vp_origin.x + (wid.x * vp_size.x) / GRID_X;
    let x1 = max(vp_origin.x + ((wid.x + 1u) * vp_size.x + GRID_X - 1u) / GRID_X, x0 + 1u);
    let y0 = vp_origin.y + (wid.y * vp_size.y) / GRID_Y;
    let y1 = max(vp_origin.y + ((wid.y + 1u) * vp_size.y + GRID_Y - 1u) / GRID_Y, y0 + 1u);

    var min_d = 1.0;
    for (var py = y0 + lid.y; py < y1; py += 8u) {
        let cy = i32(min(py, max_px.y));
        for (var px = x0 + lid.x; px < x1; px += 4u) {
            let cx = i32(min(px, max_px.x));
            min_d = min(min_d, textureLoad(depth_tex, vec2<i32>(cx, cy), 0i));
        }
    }
    depth_shared[lane] = min_d;
    workgroupBarrier();
    if lane < 16u { depth_shared[lane] = min(depth_shared[lane], depth_shared[lane + 16u]); }
    workgroupBarrier();
    if lane < 8u { depth_shared[lane] = min(depth_shared[lane], depth_shared[lane + 8u]); }
    workgroupBarrier();
    if lane < 4u { depth_shared[lane] = min(depth_shared[lane], depth_shared[lane + 4u]); }
    workgroupBarrier();
    if lane < 2u { depth_shared[lane] = min(depth_shared[lane], depth_shared[lane + 2u]); }
    workgroupBarrier();
    if lane == 0u {
        let d = min(depth_shared[0], depth_shared[1]);
        var max_s = f32(GRID_Z);
        if d > 1e-6 {
            let z = view_distance(d);
            max_s = clamp(ceil(depth_slice(z)) + 2.0, 2.0, f32(GRID_Z));
        }
        textureStore(depth_out, wid.xy, vec4<f32>(max_s, 0.0, 0.0, 0.0));
    }
}
}

@if(FOG_INJECT) {
var<workgroup> block_lights: array<u32, 256>;
var<workgroup> block_count: atomic<u32>;
var<workgroup> block_max_s: atomic<u32>;
// Padded (BLOCK_X + 2) * (BLOCK_Y + 2) = 10 * 5 = 50 column max-slice values.
var<workgroup> tile_s: array<u32, 50>;

fn store_air(cell: vec3<u32>, value: vec4<f32>) {
@if(!FOG_LOW) {
    textureStore(air_out, cell, value);
}
@if(FOG_LOW) {
    for (var k = 0u; k < 8u; k++) {
        textureStore(air_out, cell * 2u + vec3<u32>(k & 1u, (k >> 1u) & 1u, k >> 2u), value);
    }
}
}

fn ign(p: vec2<f32>) -> f32 {
    return fract(52.9829189 * fract(dot(p, vec2<f32>(0.06711056, 0.00583715))));
}

// Whether the sky is open over `p`: nothing in the rain map stands over it.
fn sky_open(p: vec3<f32>) -> f32 {
    if rain_params.info.z < 0.5 {
        return 1.0;
    }
    let size = vec2<i32>(rain_params.info.xy);
    let cell = vec2<i32>(floor((p.xz - rain_params.bounds.xy) * rain_params.bounds.z));
    if any(cell < vec2<i32>(0)) || any(cell >= size) {
        return 1.0;
    }
    let top = textureLoad(rain_heights, cell, 0).r;
    return select(0.0, 1.0, top <= p.y + rain_params.extra.x);
}

fn hash3(p: vec3<f32>) -> f32 {
    return fract(sin(dot(p, vec3<f32>(127.1, 311.7, 74.7))) * 43758.5453);
}

// Smooth value noise from 0 to 1.
fn noise3(p: vec3<f32>) -> f32 {
    let i = floor(p);
    let f = p - i;
    let u = f * f * (3.0 - 2.0 * f);
    let a = mix(hash3(i), hash3(i + vec3<f32>(1.0, 0.0, 0.0)), u.x);
    let b = mix(hash3(i + vec3<f32>(0.0, 1.0, 0.0)), hash3(i + vec3<f32>(1.0, 1.0, 0.0)), u.x);
    let c = mix(hash3(i + vec3<f32>(0.0, 0.0, 1.0)), hash3(i + vec3<f32>(1.0, 0.0, 1.0)), u.x);
    let d = mix(hash3(i + vec3<f32>(0.0, 1.0, 1.0)), hash3(i + vec3<f32>(1.0, 1.0, 1.0)), u.x);
    return mix(mix(a, b, u.y), mix(c, d, u.y), u.z);
}

// How dense the air is at `p`: the area's density, thinned with height and
// wavering in the wind, and its pockets.
fn density_at(p: vec3<f32>) -> f32 {
    var d = fog.fog.x;
    if fog.air_height.y > 0.0 {
        d *= exp2(-max(p.y - fog.air_height.x, 0.0) * fog.air_height.y);
    }
    if fog.air_ambient.w > 0.0 {
        let drift = p - fog.air_wind.xyz * fog.air_height.z;
        let n = noise3(drift * 0.11) * 0.65 + noise3(drift * 0.29 + vec3<f32>(5.2, 1.3, 7.7)) * 0.35;
        d *= max(1.0 + fog.air_ambient.w * (n * 2.0 - 1.0) * 1.6, 0.0);
    }
    let pockets = min(fog.counts.w, MAX_POCKETS);
    for (var i = 0u; i < pockets; i++) {
        let foot = fog.pockets[min(i * 2u, 2u * MAX_POCKETS - 2u)];
        let shape = fog.pockets[min(i * 2u + 1u, 2u * MAX_POCKETS - 1u)];
        let up = clamp(p.y - foot.y, 0.0, shape.x);
        // A plume widens as it rises.
        let r = foot.w * (1.0 + up / max(shape.x, 1e-3) * 0.8);
        let q = p - (foot.xyz + vec3<f32>(0.0, up, 0.0));
        let e = saturate(1.0 - dot(q, q) / (r * r));
        d += shape.y * e * e;
    }
    return d;
}

// How much of a face's light reaches `world`: 1 where nothing in its map
// stands nearer, 0 behind a surface. Single-tap lookup filtered by the
// grid's XYZ jitter and temporal accumulation (`history = 0.9`).
fn face_lit(f: u32, world: vec3<f32>) -> f32 {
    let face = beams.faces[min(f, 23u)];
    let local = (face.from_world * vec4<f32>(world, 1.0)).xyz;
    let size = f32(beams.counts.w);
    var uv = local.xy * face.info.x;
    // A texel's width at this depth.
    var texel = 2.0 / (face.info.x * size);
    if face.info.y < 0.5 {
        if local.z <= face.info.z {
            return 1.0;
        }
        uv /= local.z;
        texel *= local.z;
    }
    if any(abs(uv) >= vec2<f32>(1.0)) || local.z >= face.info.w {
        return 1.0;
    }
    let st = vec2<f32>(uv.x * 0.5 + 0.5, 0.5 - uv.y * 0.5) * size;
    let z = local.z - (0.1 + texel * 2.0);
    let top = i32(beams.counts.w) - 1;
    let t = clamp(vec2<i32>(floor(st)), vec2<i32>(0), vec2<i32>(top));
    return select(0.0, 1.0, textureLoad(beam_maps, t, i32(f), 0).r >= z);
}

// How much of light `i`'s light reaches `world`, from its maps. A light
// with six faces looks down each axis of the world. A light along a line,
// such as a floodlight bank's strip, has maps spread along it, and the cell
// blends the two nearest to `along`, where on the line its light comes from.
fn beam_lit(i: u32, at: vec3<f32>, world: vec3<f32>, along: f32, half_length: f32) -> f32 {
    let slot = beams.slots[min(i, 15u)];
    if slot.y == 0u {
        return 1.0;
    }
    if slot.z == 1u {
        let n = f32(slot.y);
        let t = clamp((along / max(half_length, 1e-3) + 1.0) * 0.5 * n - 0.5, 0.0, n - 1.0);
        let k0 = u32(floor(t));
        let frac = t - f32(k0);
        let v0 = face_lit(slot.x + k0, world);
        if frac <= 1e-4 || k0 + 1u >= slot.y {
            return v0;
        }
        return mix(v0, face_lit(slot.x + k0 + 1u, world), frac);
    }
    var f = slot.x;
    if slot.y == 6u {
        let d = world - at;
        let a = abs(d);
        if a.x >= a.y && a.x >= a.z {
            f += select(1u, 0u, d.x > 0.0);
        } else if a.y >= a.z {
            f += select(3u, 2u, d.y > 0.0);
        } else {
            f += select(5u, 4u, d.z > 0.0);
        }
    }
    return face_lit(f, world);
}

@if(FOG_RAYS) {
// Whether `to` is seen from `start`: a ray against the scene's structures
// (`ray_structures.rs`) that stops short of the lamp's own housing.
fn ray_lit(start: vec3<f32>, to: vec3<f32>, stop_short: f32) -> f32 {
    let d = to - start;
    let len = length(d);
    if len <= stop_short + 0.1 {
        return 1.0;
    }
    var q: ray_query;
    rayQueryInitialize(
        &q,
        scene_rays,
        RayDesc(
            RAY_FLAG_FORCE_OPAQUE | RAY_FLAG_TERMINATE_ON_FIRST_HIT,
            3u,
            0.05,
            len - stop_short,
            start,
            d / len,
        ),
    );
    _ = rayQueryProceed(&q);
    let hit = rayQueryGetCommittedIntersection(&q);
    return select(1.0, 0.0, hit.kind != RAY_QUERY_INTERSECTION_NONE);
}
}

// Henyey-Greenstein, times 4 pi so that air scattering the same every way gives 1.
fn phase(cos_theta: f32, g: f32) -> f32 {
    let g2 = g * g;
    let denom = max(1.0 + g2 - 2.0 * g * cos_theta, 1e-4);
    return (1.0 - g2) * inverseSqrt(denom * denom * denom);
}

@compute @workgroup_size(8, 3, 4)
fn inject(
    @builtin(global_invocation_id) gid: vec3<u32>,
    @builtin(local_invocation_index) local: u32,
    @builtin(workgroup_id) block: vec3<u32>,
) {
    if local == 0u {
        atomicStore(&block_count, 0u);
        atomicStore(&block_max_s, 0u);
    }
    workgroupBarrier();

    if local < 50u {
        let dx = i32(local % 10u) - 1;
        let dy = i32(local / 10u) - 1;
        let sx = clamp(i32(block.x * BLOCK_X) + dx, 0, i32(GRID_X) - 1);
        let sy = clamp(i32(block.y * BLOCK_Y) + dy, 0, i32(GRID_Y) - 1);
        let s = u32(textureLoad(depth_bounds, vec2<i32>(sx, sy), 0i).r);
        tile_s[local] = s;
        atomicMax(&block_max_s, s);
    }
    workgroupBarrier();

    let write_air = fog.depth_proj.w > 0.0;
    if block.z * BLOCK_Z >= atomicLoad(&block_max_s) {
        textureStore(out_tex, gid, vec4<f32>(0.0, 0.0, 0.0, -100.0));
        if write_air {
            store_air(gid, vec4<f32>(0.0));
        }
        return;
    }

    // The block's box in view space, widened by a cell for the jitter.
    let x0 = f32(i32(block.x * BLOCK_X) - 1) / f32(GRID_X);
    let x1 = f32(block.x * BLOCK_X + BLOCK_X + 1u) / f32(GRID_X);
    let y0 = f32(i32(block.y * BLOCK_Y) - 1) / f32(GRID_Y);
    let y1 = f32(block.y * BLOCK_Y + BLOCK_Y + 1u) / f32(GRID_Y);
    let z0 = slice_depth(max(f32(block.z * BLOCK_Z) - 1.0, 0.0));
    let z1 = slice_depth(f32(block.z * BLOCK_Z + BLOCK_Z) + 1.0);
    let r00 = view_ray(vec2<f32>(x0, y0), fog.proj);
    let r11 = view_ray(vec2<f32>(x1, y1), fog.proj);
    let lo_xy = min(min(r00.xy * z0, r00.xy * z1), min(r11.xy * z0, r11.xy * z1));
    let hi_xy = max(max(r00.xy * z0, r00.xy * z1), max(r11.xy * z0, r11.xy * z1));
    let box_lo = vec3<f32>(lo_xy, -z1);
    let box_hi = vec3<f32>(hi_xy, -z0);

    let count = min(fog.counts.x, arrayLength(&cull_lights));
    for (var i = local; i < count; i += BLOCK_CELLS) {
        let cb = cull_lights[min(i, arrayLength(&cull_lights) - 1u)];
        let bound = cb.w;
        if bound <= 0.0 {
            continue;
        }
        let nearest = clamp(cb.xyz, box_lo, box_hi);
        let d = cb.xyz - nearest;
        if dot(d, d) < bound * bound {
            let slot = atomicAdd(&block_count, 1u);
            if slot < BLOCK_LIGHTS {
                block_lights[slot] = i;
            }
        }
    }
    workgroupBarrier();

    // Per-cell 3x3 column depth check from shared memory (zero extra texture loads).
    let lx = gid.x - block.x * BLOCK_X;
    let ly = gid.y - block.y * BLOCK_Y;
    var cell_max_s = 0u;
    for (var oy = 0u; oy < 3u; oy++) {
        let row = (ly + oy) * 10u + lx;
        cell_max_s = max(cell_max_s, max(tile_s[row], max(tile_s[row + 1u], tile_s[row + 2u])));
    }
    if gid.z >= cell_max_s {
        textureStore(out_tex, gid, vec4<f32>(0.0, 0.0, 0.0, -100.0));
        if write_air {
            store_air(gid, vec4<f32>(0.0));
        }
        return;
    }

    let listed = min(atomicLoad(&block_count), BLOCK_LIGHTS);
    let cell = gid;
    let spread = ign(vec2<f32>(cell.xy) + vec2<f32>(f32(cell.z) * 7.0, f32(cell.z) * 3.0));
    let jz = fract(fog.grid.w + spread) - 0.5;
    let uv = (vec2<f32>(cell.xy) + vec2<f32>(0.5) + fog.halo.yz * 0.5) / vec2<f32>(f32(GRID_X), f32(GRID_Y));
    let z = slice_depth(f32(cell.z) + 0.5 + jz);
    let ray = view_ray(uv, fog.proj);
    let world = (fog.world_from_view * vec4<f32>(ray * z, 1.0)).xyz;
    let to_cam = normalize(fog.cam_pos.xyz - world);
    let g = fog.fog.z;
    let drop_core2 = fog.depth_proj.w * fog.depth_proj.w;
    let plain_core = fog.halo.x;
    let beam_count = beams.counts.x;
    // A drop is lit at the cell's middle, not at the jittered point, so the
    // rain's light holds still from frame to frame.
    let middle_uv = (vec2<f32>(cell.xy) + vec2<f32>(0.5)) / vec2<f32>(f32(GRID_X), f32(GRID_Y));
    let middle = (fog.world_from_view * vec4<f32>(view_ray(middle_uv, fog.proj) * slice_depth(f32(cell.z) + 0.5), 1.0)).xyz;

    var light_in = vec3<f32>(0.0);
    var on_drop = vec3<f32>(0.0);
    // The lamps kept for rays (`RAY_LAMPS`): each one's light before the
    // ray, how bright it is, and what its beam maps need if it is dropped.
    var ray_light: array<vec3<f32>, RAY_LAMPS>;
    var ray_at: array<vec3<f32>, RAY_LAMPS>;
    var ray_weight: array<f32, RAY_LAMPS>;
    var ray_idx: array<u32, RAY_LAMPS>;
    var ray_along: array<vec2<f32>, RAY_LAMPS>;
    for (var r = 0u; r < RAY_LAMPS; r++) {
        ray_weight[r] = 0.0;
    }
    for (var k = 0u; k < listed; k++) {
        let idx = block_lights[k];
        let light = lights[min(idx, arrayLength(&lights) - 1u)];
        let rel = world - light.pos_radius.xyz;
        var along = 0.0;
        var d = rel;
        if light.way.w > 0.0 {
            along = clamp(dot(rel, light.way.xyz), -light.way.w, light.way.w);
            d = rel - light.way.xyz * along;
        }
        let d2 = dot(d, d);
        let r2 = light.pos_radius.w * light.pos_radius.w;
        let core = light.colour_core.w;
        let is_beam = idx < beam_count;
        if write_air {
            on_drop += drop_light(idx, light, middle, r2, drop_core2, plain_core, is_beam);
        }
        if d2 >= r2 {
            continue;
        }
        let inv_d = inverseSqrt(max(d2, 1e-6));
        let edge2 = d2 / r2;
        let window = saturate(1.0 - edge2 * edge2);
        let w2 = window * window;
        var cone = 1.0;
        if light.aim.w > 0.0 {
            let out_cos = dot(light.aim.xyz, d * inv_d);
            // A light with maps throws a beam with a firmer edge (`fog_beams.rs`).
            let soft = select(0.2, 0.04, is_beam);
            cone = smoothstep(light.aim.w - soft, light.aim.w + soft * 0.4, out_cos);
        }
        if cone <= 0.0 {
            continue;
        }
        let core2 = core * core;
        let atten = w2 * core2 / (core2 + d2);
        var vis = 1.0;
        let at = light.pos_radius.xyz + light.way.xyz * along;
        let light_here = light.colour_core.rgb * (atten * cone * phase(dot(d * inv_d, to_cam), g));
@if(FOG_RAYS) {
        if beams.counts.y != 0u && atten * cone > 0.002 {
            let weight = dot(light_here, vec3<f32>(0.2126, 0.7152, 0.0722));
            var low = 0u;
            for (var r = 1u; r < RAY_LAMPS; r++) {
                if ray_weight[r] < ray_weight[low] {
                    low = r;
                }
            }
            if weight > ray_weight[low] {
                // The dimmest kept lamp makes room, and is cut by its maps.
                if ray_weight[low] > 0.0 {
                    var dropped = 1.0;
                    if ray_idx[low] < beam_count {
                        dropped = beam_lit(ray_idx[low], ray_at[low], world, ray_along[low].x, ray_along[low].y);
                    }
                    light_in += ray_light[low] * dropped;
                }
                ray_light[low] = light_here;
                ray_at[low] = at;
                ray_weight[low] = weight;
                ray_idx[low] = idx;
                ray_along[low] = vec2<f32>(along, light.way.w);
                continue;
            }
        }
}
        if is_beam {
            vis = beam_lit(idx, at, world, along, light.way.w);
        }
        light_in += light_here * vis;
    }
@if(FOG_RAYS) {
    for (var r = 0u; r < RAY_LAMPS; r++) {
        if ray_weight[r] > 0.0 {
            light_in += ray_light[r] * ray_lit(world, ray_at[r], 0.5);
        }
    }
}
    // The sky's light where the sky is open, and the sun's where nothing
    // stands between it and the cell.
    let sun_light = fog.air_sun.rgb * phase(dot(-fog.air_sun_way.xyz, to_cam), g);
    let lit_by_sun = any(sun_light > vec3<f32>(0.0));
    if any(fog.air_ambient.rgb > vec3<f32>(0.0)) || lit_by_sun {
        let open = sky_open(world);
        light_in += fog.air_ambient.rgb * open;
        if lit_by_sun {
            var sun_seen = open;
            if beams.counts.z > 0u {
                sun_seen = face_lit(beams.counts.z - 1u, world);
            }
@if(FOG_RAYS) {
            if beams.counts.y != 0u {
                sun_seen = ray_lit(world, world + fog.air_sun_way.xyz * 160.0, 0.0);
            }
}
            light_in += sun_light * sun_seen;
        }
    }
    // The air here against the area's own density. Where they are the
    // same the grid scatters as it always has.
    let here = density_at(world);
    var share = fog.fog.y * (here / fog.fog.x);
    if fog.fog.x <= 0.0 {
        share = fog.halo.w * here;
    }
    var scatter = sanitize(light_in * fog.air_colour.rgb * share);

    // The previous frame's grid at the same place in the world.
    if fog.cam_pos.w > 0.5 && fog.fog.w > 0.0 {
        let prev_view = (fog.prev_view_from_world * vec4<f32>(world, 1.0)).xyz;
        let prev_z = -prev_view.z;
        if prev_z > fog.grid.x {
            let px = (fog.prev_proj.x * prev_view.x + fog.prev_proj.z * prev_view.z) / prev_z;
            let py = (fog.prev_proj.y * prev_view.y + fog.prev_proj.w * prev_view.z) / prev_z;
            let prev_uv = vec2<f32>(px * 0.5 + 0.5, 0.5 - py * 0.5);
            let prev_w = depth_slice(prev_z) / f32(GRID_Z);
            let uvw = vec3<f32>(prev_uv, prev_w);
            if all(uvw >= vec3<f32>(0.0)) && all(uvw <= vec3<f32>(1.0)) {
                let old = textureSampleLevel(history_tex, grid_sampler, uvw, 0.0);
                // Reject history when any touched neighbor was depth-culled (`a < 0`).
                if old.a >= 0.0 {
                    scatter = mix(scatter, sanitize(old.rgb), fog.fog.w);
                }
            }
        }
    }
    textureStore(out_tex, cell, vec4<f32>(scatter, here));
    if write_air {
        store_air(cell, vec4<f32>(sanitize(on_drop), 1.0));
    }
}

// The light `light` shines on a drop at `p`: the light's own strength (a
// plain lamp's colour times its core squared) spread over a core of
// `drop_core2` square metres instead, so it is the same as the air's away
// from the lamp. An aimed lamp's core in the air is wider and its colour
// dimmer by as much (`fog_grid.rs`'s `gather`), which keeps the light that a
// line of sight through its beam gathers. A drop is lit at one point, so it
// takes the lamp's own strength back: its colour times its core times
// `plain_core`, the core of a plain lamp. A light with maps lights a drop
// only where it reaches it (`fog_beams.rs`).
fn drop_light(idx: u32, light: FogLight, p: vec3<f32>, r2: f32, drop_core2: f32, plain_core: f32, is_beam: bool) -> vec3<f32> {
    let rel = p - light.pos_radius.xyz;
    let along = clamp(dot(rel, light.way.xyz), -light.way.w, light.way.w);
    let d = rel - light.way.xyz * along;
    let d2 = dot(d, d);
    if d2 >= r2 {
        return vec3<f32>(0.0);
    }
    let edge2 = d2 / r2;
    let window = saturate(1.0 - edge2 * edge2);
    let core = light.colour_core.w;
    var cone = 1.0;
    if light.aim.w > 0.0 {
        let out_cos = dot(light.aim.xyz, d * inverseSqrt(max(d2, 1e-6)));
        cone = smoothstep(light.aim.w - 0.2, light.aim.w + 0.08, out_cos);
    }
    var lit = light.colour_core.rgb * (window * window * cone * core * min(core, plain_core) / (drop_core2 + d2));
    if is_beam && any(lit > vec3<f32>(0.0)) {
        lit *= beam_lit(idx, light.pos_radius.xyz + light.way.xyz * along, p, along, light.way.w);
    }
    return lit;
}
}

@if(FOG_INTEGRATE) {
@compute @workgroup_size(8, 8, 1)
fn integrate(@builtin(global_invocation_id) gid: vec3<u32>) {
    if gid.x >= GRID_X || gid.y >= GRID_Y {
        return;
    }
    let hi = vec2<i32>(i32(GRID_X) - 1, i32(GRID_Y) - 1);
    let base = vec2<i32>(gid.xy);
    var stop_s = 0u;
    for (var dy = -1; dy <= 1; dy++) {
        for (var dx = -1; dx <= 1; dx++) {
            let p = clamp(base + vec2<i32>(dx, dy), vec2<i32>(0), hi);
            stop_s = max(stop_s, u32(textureLoad(depth_bounds, p, 0i).r));
        }
    }
    stop_s = min(stop_s, GRID_Z);
    let uv = (vec2<f32>(gid.xy) + vec2<f32>(0.5)) / vec2<f32>(f32(GRID_X), f32(GRID_Y));
    let stretch = length(view_ray(uv, fog.proj));
    var sum = vec3<f32>(0.0);
    var through = 1.0;
    var z_prev = fog.grid.x;
    let slice_ratio = exp(fog.grid.z / f32(GRID_Z));
    for (var s = 0u; s < stop_s; s++) {
        let cell = textureLoad(injected_tex, vec3<u32>(gid.xy, s), 0);
        let z_next = z_prev * slice_ratio;
        let ds = (z_next - z_prev) * stretch;
        z_prev = z_next;
        let extinction = max(cell.a, 1e-6);
        let kept = exp(-extinction * ds);
        sum += through * cell.rgb * ((1.0 - kept) / extinction);
        through *= kept;
        textureStore(out_tex, vec3<u32>(gid.xy, s), vec4<f32>(sum, through));
    }
}
}

@if(FOG_COMPOSITE) {
@fragment
fn composite(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let pixel = vec2<u32>(in.position.xy);
    if any(pixel < fog.bounds.xy) || any(pixel >= fog.bounds.zw) {
        discard;
    }
    let origin = vec2<f32>(fog.bounds.xy);
    let size = max(vec2<f32>(fog.bounds.zw - fog.bounds.xy), vec2<f32>(1.0));
    let uv = (in.position.xy - origin) / size;
    let depth = textureLoad(depth_tex, vec2<i32>(pixel), 0i);
    let is_sky = depth <= 1e-6;
    var s = f32(GRID_Z);
    var dist = 0.0;
    if !is_sky {
        dist = view_distance(depth);
        s = clamp(depth_slice(dist), 0.0, f32(GRID_Z));
    }
    let w = clamp((s - 0.5) / f32(GRID_Z), 0.0, 1.0);
    let sum = textureSampleLevel(integrated_tex, grid_sampler, vec3<f32>(uv, w), 0.0).rgb * saturate(s);
    var out_rgb = sanitize(sum);
    if fog.counts.z != 0u {
        return vec4<f32>(out_rgb * 4.0, 1.0);
    }
@if(FOG_WITH_SKY_HAZE) {
    let d_sky = select(dist, sky.source.z, is_sky);
    var alpha = 1.0;
    if d_sky > sky.haze.x {
        let cover = sky.haze.z * (1.0 - exp(-sky.haze.y * (d_sky - sky.haze.x)));
        if cover > 1e-4 {
            let covered = vec2<f32>(sky.small.xy * sky.small.z);
            let sky_uv = (in.position.xy - vec2<f32>(sky.bounds.xy)) / covered;
            let b = textureSampleLevel(sky_blurred, sky_sampler, sky_uv, 0.0);
            let light = b.rgb / max(b.a, sky.tint.w) * sky.tint.rgb;
            let haze = pow(max(light, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.2));
            out_rgb += haze * cover;
            alpha = 1.0 - cover * sky.haze.w;
        }
    }
    return vec4<f32>(out_rgb, alpha);
} @else {
    return vec4<f32>(out_rgb, 1.0);
}
}
}
