// The fog grid (`fog_grid.rs`): light scattered by the air, held in a grid of
// 160 by 90 by 64 cells over the view.
//
// FOG_INJECT    (`inject`):    lights each cell from the lamps that reach its block,
//                              blended with the previous frame's grid.
// FOG_INTEGRATE (`integrate`): sums the cells along each column, front to back.
// FOG_COMPOSITE (`composite`): adds the sum up to each pixel's depth to the scene.

import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput;
import kjk::rain_map;

const GRID_X: u32 = 160u;
const GRID_Y: u32 = 90u;
const GRID_Z: u32 = 64u;
const BLOCK_X: u32 = 5u;
const BLOCK_Y: u32 = 5u;
const BLOCK_Z: u32 = 4u;
const BLOCK_CELLS: u32 = 100u;
const BLOCK_LIGHTS: u32 = 256u;
const PI: f32 = 3.14159265;
const MAX_POCKETS: u32 = 24u;

struct FogGrid {
    world_from_view: mat4x4<f32>,
    view_from_world: mat4x4<f32>,
    prev_view_from_world: mat4x4<f32>,
    // The projection's x scale, y scale, x offset and y offset.
    proj: vec4<f32>,
    prev_proj: vec4<f32>,
    // clip_from_view[3][2], [2][2] and [3][3], to turn depth into distance;
    // w: the core of a lamp's light on a drop (`air_light.rs`), in metres.
    depth_proj: vec4<f32>,
    // xyz: the camera, w: 1 when the previous frame's grid can be used.
    cam_pos: vec4<f32>,
    // near, far, ln(far / near), this frame's depth jitter.
    grid: vec4<f32>,
    // density (extinction per metre), scattering scale, anisotropy, history weight.
    fog: vec4<f32>,
    // core share (unused here), jitter x, jitter y, the scattering's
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

@if(FOG_INJECT) {
@group(0) @binding(0) var<uniform> fog: FogGrid;
@group(0) @binding(1) var<storage, read> lights: array<FogLight>;
@group(0) @binding(2) var history_tex: texture_3d<f32>;
@group(0) @binding(3) var grid_sampler: sampler;
@group(0) @binding(4) var out_tex: texture_storage_3d<rgba16float, write>;
@group(0) @binding(5) var rain_heights: texture_2d<f32>;
@group(0) @binding(6) var<storage, read> rain_params: rain_map::RainMapParams;
@group(0) @binding(7) var air_out: texture_storage_3d<rgba16float, write>;
}
@if(FOG_INTEGRATE) {
@group(0) @binding(0) var<uniform> fog: FogGrid;
@group(0) @binding(1) var injected_tex: texture_3d<f32>;
@group(0) @binding(2) var out_tex: texture_storage_3d<rgba16float, write>;
}
@if(FOG_COMPOSITE) {
@group(0) @binding(0) var<uniform> fog: FogGrid;
@group(0) @binding(1) var integrated_tex: texture_3d<f32>;
@group(0) @binding(2) var grid_sampler: sampler;
@group(0) @binding(3) var depth_tex: texture_depth_2d;
}

// Distance along the view axis at slice coordinate `s` (0 at the near end, 64 at the far end).
fn slice_depth(s: f32) -> f32 {
    return fog.grid.x * exp(s / f32(GRID_Z) * fog.grid.z);
}

fn depth_slice(z: f32) -> f32 {
    return log(max(z, 1e-4) / fog.grid.x) / fog.grid.z * f32(GRID_Z);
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

@if(FOG_INJECT) {
var<workgroup> block_lights: array<u32, 256>;
var<workgroup> block_count: atomic<u32>;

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
        let foot = fog.pockets[i * 2u];
        let shape = fog.pockets[i * 2u + 1u];
        let up = clamp(p.y - foot.y, 0.0, shape.x);
        // A plume widens as it rises.
        let r = foot.w * (1.0 + up / max(shape.x, 1e-3) * 0.8);
        let q = p - (foot.xyz + vec3<f32>(0.0, up, 0.0));
        let e = saturate(1.0 - dot(q, q) / (r * r));
        d += shape.y * e * e;
    }
    return d;
}

// Henyey-Greenstein, times 4 pi so that air scattering the same every way gives 1.
fn phase(cos_theta: f32, g: f32) -> f32 {
    let g2 = g * g;
    let denom = max(1.0 + g2 - 2.0 * g * cos_theta, 1e-4);
    return (1.0 - g2) * inverseSqrt(denom * denom * denom);
}

@compute @workgroup_size(5, 5, 4)
fn inject(
    @builtin(global_invocation_id) gid: vec3<u32>,
    @builtin(local_invocation_index) local: u32,
    @builtin(workgroup_id) block: vec3<u32>,
) {
    if local == 0u {
        atomicStore(&block_count, 0u);
    }
    workgroupBarrier();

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

    let count = fog.counts.x;
    for (var i = local; i < count; i += BLOCK_CELLS) {
        let light = lights[i].pos_radius;
        let bound = light.w + max(lights[i].way.w, 0.0);
        let c = (fog.view_from_world * vec4<f32>(light.xyz, 1.0)).xyz;
        let nearest = clamp(c, box_lo, box_hi);
        let d = c - nearest;
        if dot(d, d) < bound * bound {
            let slot = atomicAdd(&block_count, 1u);
            if slot < BLOCK_LIGHTS {
                block_lights[slot] = i;
            }
        }
    }
    workgroupBarrier();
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
    let middle_uv = (vec2<f32>(cell.xy) + vec2<f32>(0.5)) / vec2<f32>(f32(GRID_X), f32(GRID_Y));
    let middle = (fog.world_from_view * vec4<f32>(view_ray(middle_uv, fog.proj) * slice_depth(f32(cell.z) + 0.5), 1.0)).xyz;
    let drop_core2 = fog.depth_proj.w * fog.depth_proj.w;

    var light_in = vec3<f32>(0.0);
    var on_drop = vec3<f32>(0.0);
    for (var k = 0u; k < listed; k++) {
        let light = lights[block_lights[k]];
        let rel = world - light.pos_radius.xyz;
        let along = clamp(dot(rel, light.way.xyz), -light.way.w, light.way.w);
        let d = rel - light.way.xyz * along;
        let d2 = dot(d, d);
        let r2 = light.pos_radius.w * light.pos_radius.w;
        on_drop += drop_light(light, middle, r2, drop_core2);
        if d2 >= r2 {
            continue;
        }
        let inv_d = inverseSqrt(max(d2, 1e-6));
        let edge2 = d2 / r2;
        let window = saturate(1.0 - edge2 * edge2);
        let core = light.colour_core.w;
        let atten = window * window * (core * core) / (core * core + d2);
        var cone = 1.0;
        if light.aim.w > 0.0 {
            let out_cos = dot(light.aim.xyz, d * inv_d);
            cone = smoothstep(light.aim.w - 0.2, light.aim.w + 0.08, out_cos);
        }
        light_in += light.colour_core.rgb * (atten * cone * phase(dot(d * inv_d, to_cam), g));
    }
    // The sky's and the sun's light, where the sky is open.
    let open_light = fog.air_ambient.rgb + fog.air_sun.rgb * phase(dot(-fog.air_sun_way.xyz, to_cam), g);
    if any(open_light > vec3<f32>(0.0)) {
        light_in += open_light * sky_open(world);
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
                let old = textureSampleLevel(history_tex, grid_sampler, uvw, 0.0).rgb;
                scatter = mix(scatter, sanitize(old), fog.fog.w);
            }
        }
    }
    textureStore(out_tex, cell, vec4<f32>(scatter, here));
    textureStore(air_out, cell, vec4<f32>(sanitize(on_drop), 1.0));
}

// The light `light` shines on a drop at `p`: the light's own strength in
// the air (its colour times its core squared) spread over a core of
// `drop_core2` square metres instead, so it is the same as the air's away
// from the lamp.
fn drop_light(light: FogLight, p: vec3<f32>, r2: f32, drop_core2: f32) -> vec3<f32> {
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
    return light.colour_core.rgb * (window * window * cone * core * core / (drop_core2 + d2));
}
}

@if(FOG_INTEGRATE) {
@compute @workgroup_size(8, 8, 1)
fn integrate(@builtin(global_invocation_id) gid: vec3<u32>) {
    if gid.x >= GRID_X || gid.y >= GRID_Y {
        return;
    }
    let uv = (vec2<f32>(gid.xy) + vec2<f32>(0.5)) / vec2<f32>(f32(GRID_X), f32(GRID_Y));
    let stretch = length(view_ray(uv, fog.proj));
    var sum = vec3<f32>(0.0);
    var through = 1.0;
    var z_prev = fog.grid.x;
    for (var s = 0u; s < GRID_Z; s++) {
        let cell = textureLoad(injected_tex, vec3<u32>(gid.xy, s), 0);
        let z_next = slice_depth(f32(s + 1u));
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
fn view_distance(depth: f32) -> f32 {
    if fog.depth_proj.z < 0.5 {
        return fog.depth_proj.x / max(depth, 1e-9);
    }
    return (fog.depth_proj.x - depth) / fog.depth_proj.y;
}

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
    var s = f32(GRID_Z);
    if depth > 1e-6 {
        s = clamp(depth_slice(view_distance(depth)), 0.0, f32(GRID_Z));
    }
    let w = clamp((s - 0.5) / f32(GRID_Z), 0.0, 1.0);
    let sum = textureSampleLevel(integrated_tex, grid_sampler, vec3<f32>(uv, w), 0.0).rgb * saturate(s);
    if fog.counts.z != 0u {
        return vec4<f32>(sanitize(sum) * 4.0, 1.0);
    }
    return vec4<f32>(sanitize(sum), 1.0);
}
}
