// Rain splashes (`rain_splashes.rs`), drawn after `main_opaque_pass_3d` and before
// the screen-space reflections.
//
// `place` gives each splash slot its spot for this frame. A slot lands a drop
// at a world-fixed point inside a square window around the camera, once per
// cycle, and finds the surface under that point from the depth prepass: it
// projects the point, reads the depth there, and moves the point to the
// height it found, until the surface it sees is the one straight under it.
// The drawn frame (before reflections) at that spot gives the splash its
// light, so a splash is as bright as the floor's lighting around it. The
// frame's alpha tag (`odyssey.wesl`, smooth and reflective surfaces) tells a
// puddle from a floor.
//
// `vertex` and `fragment` draw each placed splash from the splash sheet as two
// quads: the crown seen from the side, standing up from the surface and turned
// toward the camera, and the crown seen from above, flat on the surface with
// the puddle ring. The camera's angle to the surface shares the splash between
// them.

import bevy_render::view::View;
import kjk::rain_map;

struct SplashParams {
    // xyz: the camera (Bevy world space), w: the time in seconds.
    camera_time: vec4<f32>,
    // x: splashes per square metre per second, y: the window's half size in
    // metres, z: a splash's life in seconds, w: the slot count.
    rate: vec4<f32>,
    // x: the crown's height on a floor in metres, y: how bright a splash is
    // against the floor's light, z: the crown's height in a puddle, w: the
    // puddle ring's widest radius in metres.
    look: vec4<f32>,
    // rgb: the water's own tint, w: the least light a splash keeps in the dark.
    tint: vec4<f32>,
    // x: the rain zones in use (0: rain everywhere), y: the extra slots
    // after the own ones (`ExtraSplashes`), z and w (f32 bits): the share
    // of the own slots and of the extra ones that land now.
    zone_count: vec4<u32>,
    // Each rain zone as min, then max (Bevy world space).
    zones: array<vec4<f32>, 16>,
}

struct Splash {
    // xyz: where it landed, w: its age from 0 to 1, below 0 when unused.
    at: vec4<f32>,
    // xyz: the surface's normal, w: how much of a puddle it fell in, 0 to 1.
    normal: vec4<f32>,
    // rgb: the light around it, w: its own random number.
    light: vec4<f32>,
}

@group(0) @binding(0) var<uniform> view: View;
@group(0) @binding(1) var<uniform> params: SplashParams;
@group(0) @binding(2) var depth_tex: texture_depth_2d;
@group(0) @binding(3) var normal_tex: texture_2d<f32>;

@if(SPLASH_PLACE) @group(0) @binding(4) var scene_tex: texture_2d<f32>;
@if(SPLASH_PLACE) @group(0) @binding(5) var<storage, read_write> splashes: array<Splash>;
@if(!SPLASH_PLACE) @group(0) @binding(4) var<storage, read> splashes: array<Splash>;
@if(!SPLASH_PLACE) @group(0) @binding(5) var sheet_tex: texture_2d<f32>;
@if(!SPLASH_PLACE) @group(0) @binding(6) var sheet_sampler: sampler;

@if(SPLASH_PLACE) @group(0) @binding(6) var rain_map_texture: texture_2d<f32>;
@if(SPLASH_PLACE) @group(0) @binding(7) var<storage, read> rain_map_params: rain_map::RainMapParams;
// Two per extra slot: (where it lands, its period), (how far it strays,
// its phase, how much brighter it is than a raindrop's, 0).
@if(SPLASH_PLACE) @group(0) @binding(8) var<storage, read> extra: array<vec4<f32>>;

fn hash11(n: u32) -> f32 {
    var x = n * 747796405u + 2891336453u;
    x = ((x >> ((x >> 28u) + 4u)) ^ x) * 277803737u;
    x = (x >> 22u) ^ x;
    return f32(x) / 4294967295.0;
}

fn hash2(a: u32, b: u32) -> u32 {
    return (a * 1664525u) ^ (b * 1013904223u + 0x9E3779B9u);
}

fn view_distance(depth: f32) -> f32 {
    let projection = view.clip_from_view;
    if projection[3][3] < 0.5 {
        return projection[3][2] / max(depth, 1e-9);
    }
    return (projection[3][2] - depth) / projection[2][2];
}

// The texel of the drawn frame a world point falls on, or -1 off it.
fn texel_of(world: vec3<f32>) -> vec2<i32> {
    let clip = view.clip_from_world * vec4<f32>(world, 1.0);
    if clip.w <= 1e-4 {
        return vec2<i32>(-1);
    }
    let ndc = clip.xy / clip.w;
    let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    if any(uv <= vec2<f32>(0.0)) || any(uv >= vec2<f32>(1.0)) {
        return vec2<i32>(-1);
    }
    return vec2<i32>(view.main_pass_viewport.xy + uv * view.main_pass_viewport.zw);
}

// The world point the depth prepass holds at `texel`; w is 0 for the sky.
fn surface_at(texel: vec2<i32>) -> vec4<f32> {
    let depth = textureLoad(depth_tex, texel, 0);
    if depth <= 1e-7 {
        return vec4<f32>(0.0);
    }
    let uv = (vec2<f32>(texel) + 0.5 - view.main_pass_viewport.xy) / view.main_pass_viewport.zw;
    let ndc = vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    let world = view.world_from_clip * vec4<f32>(ndc, depth, 1.0);
    return vec4<f32>(world.xyz / world.w, 1.0);
}

fn in_rain_zone(p: vec3<f32>) -> bool {
    let count = min(params.zone_count.x, 8u);
    if count == 0u {
        return true;
    }
    for (var z = 0u; z < count; z += 1u) {
        let lo = params.zones[min(z * 2u, 14u)].xyz;
        let hi = params.zones[min(z * 2u + 1u, 15u)].xyz;
        if all(p >= lo) && all(p <= hi) {
            return true;
        }
    }
    return false;
}

// Whether (x, z) lies inside any rain zone horizontally, returning (lo_y, hi_y)
// when inside or (1.0, -1.0) when outside.
fn rain_zone_y_span(x: f32, z: f32, cam_y: f32) -> vec2<f32> {
    let count = min(params.zone_count.x, 8u);
    if count == 0u {
        return vec2<f32>(cam_y - 35.0, cam_y + 20.0);
    }
    var lo_y = 1.0e9;
    var hi_y = -1.0e9;
    for (var i = 0u; i < count; i += 1u) {
        let lo = params.zones[min(i * 2u, 14u)].xyz;
        let hi = params.zones[min(i * 2u + 1u, 15u)].xyz;
        if x >= lo.x && x <= hi.x && z >= lo.z && z <= hi.z {
            lo_y = min(lo_y, lo.y);
            hi_y = max(hi_y, hi.y);
        }
    }
    return vec2<f32>(lo_y, hi_y);
}

// Conservative frustum test for vertical segment (x, y_span.x..y_span.y, z).
fn column_in_frustum(x: f32, z: f32, y_span: vec2<f32>) -> bool {
    let c0 = view.clip_from_world * vec4<f32>(x, y_span.x, z, 1.0);
    let c1 = c0 + view.clip_from_world[1] * (y_span.y - y_span.x);
    if c0.w <= 1e-4 && c1.w <= 1e-4 {
        return false;
    }
    if c0.x < -c0.w && c1.x < -c1.w {
        return false;
    }
    if c0.x > c0.w && c1.x > c1.w {
        return false;
    }
    if c0.y < -c0.w && c1.y < -c1.w {
        return false;
    }
    if c0.y > c0.w && c1.y > c1.w {
        return false;
    }
    return true;
}

@if(SPLASH_PLACE)
@compute @workgroup_size(64)
fn place(@builtin(global_invocation_id) id: vec3<u32>) {
    let slot = id.x;
    let count = u32(params.rate.w);
    if slot >= count + params.zone_count.y {
        return;
    }
    var out: Splash;
    out.at = vec4<f32>(0.0, 0.0, 0.0, -1.0);
    out.normal = vec4<f32>(0.0, 1.0, 0.0, 0.0);
    out.light = vec4<f32>(0.0);
    splashes[min(slot, arrayLength(&splashes) - 1u)] = out;
    // The weather lets a share of the slots land (`zone_count.z` for the
    // rain's, `w` for the runoff's drips).
    if slot >= count {
        if hash11(slot * 5u + 3u) < bitcast<f32>(params.zone_count.w) {
            place_extra(slot, slot - count);
        }
        return;
    }
    if hash11(slot * 5u + 3u) >= bitcast<f32>(params.zone_count.z) {
        return;
    }

    let camera = params.camera_time.xyz;
    let t = params.camera_time.w;
    let half_size = params.rate.y;
    let span = half_size * 2.0;
    // Each slot lands one drop per cycle, so the slots together land `rate`
    // drops on each square metre of the window each second.
    let period = f32(count) / max(params.rate.x * span * span, 1e-3);
    let life = min(params.rate.z, period * 0.9);
    let phase = hash11(slot * 3u + 17u);
    let cycles = t / period + phase;
    let cycle = u32(floor(cycles));
    let age = fract(cycles) * period / life;
    if age >= 1.0 {
        return;
    }
    let seed = hash2(slot, cycle);
    let rx = hash11(seed);
    let rz = hash11(seed + 1u);
    let x = camera.x - half_size + ((rx * span - (camera.x - half_size)) % span + span) % span;
    let z = camera.z - half_size + ((rz * span - (camera.z - half_size)) % span + span) % span;
    let flat = length(vec2<f32>(x, z) - camera.xz);
    if flat > half_size {
        return;
    }
    let y_span = rain_zone_y_span(x, z, camera.y);
    if y_span.x > y_span.y {
        return;
    }
    if !column_in_frustum(x, z, y_span) {
        return;
    }

    // Find the surface straight under (x, z) that the camera sees. A first
    // guess can fall off the screen while the surface is on it, so several
    // heights below the camera are tried.
    var starts = array<f32, 4>(1.6, 4.0, 10.0, 25.0);
    var hit = vec4<f32>(0.0);
    var texel = vec2<i32>(-1);
    var found = false;
    for (var s = 0; s < 4 && !found; s += 1) {
        var y = camera.y - starts[s];
        var ok = true;
        var prev_texel = vec2<i32>(-2);
        for (var i = 0; i < 6; i += 1) {
            texel = texel_of(vec3<f32>(x, y, z));
            if texel.x < 0 {
                ok = false;
                break;
            }
            if all(texel == prev_texel) {
                break;
            }
            prev_texel = texel;
            hit = surface_at(texel);
            if hit.w < 0.5 {
                ok = false;
                break;
            }
            y = hit.y;
            let tol = 0.03 + 0.004 * length(hit.xyz - camera);
            if length(hit.xz - vec2<f32>(x, z)) <= tol {
                found = true;
                break;
            }
        }
        if !found && ok {
            let tolerance = 0.03 + 0.004 * length(hit.xyz - camera);
            found = length(hit.xz - vec2<f32>(x, z)) <= tolerance;
        }
    }
    if !found {
        return;
    }
    let dist = length(hit.xyz - camera);
    if dist >= half_size {
        return;
    }
    let at = vec3<f32>(x, hit.y, z);
    if !in_rain_zone(at) {
        return;
    }

    let n = normalize(textureLoad(normal_tex, texel, 0).xyz * 2.0 - vec3<f32>(1.0));
    // Rain falls straight down: a steep surface takes fewer drops, a wall none.
    let slope_keep = smoothstep(0.3, 0.7, n.y);
    let r_keep = hash11(seed + 2u);
    if r_keep >= slope_keep {
        return;
    }
    let keep = rain_map::exposure(rain_map_texture, rain_map_params, at) * slope_keep;
    if r_keep >= keep {
        return;
    }
    splashes[min(slot, arrayLength(&splashes) - 1u)] = dressed(at, texel, n, age, seed, dist);
}

// An extra slot: a splash at its own spot, once a period, where the camera
// sees the surface there.
@if(SPLASH_PLACE)
fn place_extra(slot: u32, e: u32) {
    let last = arrayLength(&extra) - 1u;
    let a = extra[min(e * 2u, last)];
    let b = extra[min(e * 2u + 1u, last)];
    let camera = params.camera_time.xyz;
    let period = max(a.w, 1e-3);
    let life = min(params.rate.z, period * 0.9);
    let cycles = params.camera_time.w / period + b.y;
    let cycle = u32(floor(cycles));
    let age = fract(cycles) * period / life;
    if age >= 1.0 {
        return;
    }
    let seed = hash2(slot, cycle);
    let stray = (vec2<f32>(hash11(seed), hash11(seed + 1u)) * 2.0 - 1.0) * b.x;
    let spot = a.xyz + vec3<f32>(stray.x, 0.0, stray.y);
    let dist = length(spot - camera);
    if dist > params.rate.y {
        return;
    }
    let texel = texel_of(spot);
    if texel.x < 0 {
        return;
    }
    let hit = surface_at(texel);
    if hit.w < 0.5 || abs(hit.y - spot.y) > 0.5 {
        return;
    }
    let n = normalize(textureLoad(normal_tex, texel, 0).xyz * 2.0 - vec3<f32>(1.0));
    var splash = dressed(vec3<f32>(spot.x, hit.y, spot.z), texel, n, age, seed, dist);
    splash.light = vec4<f32>(splash.light.rgb * b.z, splash.light.w);
    splashes[min(slot, arrayLength(&splashes) - 1u)] = splash;
}

// The splash at `at`, with its puddle share and the light around it.
@if(SPLASH_PLACE)
fn dressed(at: vec3<f32>, texel: vec2<i32>, n: vec3<f32>, age: f32, seed: u32, dist: f32) -> Splash {
    var out: Splash;

    // A puddle's roughness bin comes tagged (`odyssey.wesl`'s `PUDDLE_TAG`),
    // as 11 to 15.
    let tag = textureLoad(scene_tex, texel, 0).a;
    var puddle = 0.0;
    if tag > 2.5 {
        let packed = u32(round(tag - 2.0));
        let r_bin = (packed >> 4u) & 15u;
        let s_bin = packed & 15u;
        puddle = select(0.0, smoothstep(2.0, 6.0, f32(s_bin)), r_bin >= 11u);
    }

    // The light around the spot: the drawn frame at the spot and four texels
    // about 15 cm away, so one dark joint or bright fleck does not decide it.
    let reach = clamp(0.15 / max(dist, 0.5) * view.clip_from_view[1][1] * view.main_pass_viewport.w * 0.5, 1.0, 64.0);
    let lo = vec2<i32>(view.main_pass_viewport.xy);
    let hi = lo + vec2<i32>(view.main_pass_viewport.zw) - vec2<i32>(1);
    let r = i32(reach);
    var light = textureLoad(scene_tex, texel, 0).rgb;
    light += textureLoad(scene_tex, clamp(texel + vec2<i32>(r, 0), lo, hi), 0).rgb;
    light += textureLoad(scene_tex, clamp(texel - vec2<i32>(r, 0), lo, hi), 0).rgb;
    light += textureLoad(scene_tex, clamp(texel + vec2<i32>(0, r), lo, hi), 0).rgb;
    light += textureLoad(scene_tex, clamp(texel - vec2<i32>(0, r), lo, hi), 0).rgb;
    light = clamp(light * 0.2, vec3<f32>(0.0), vec3<f32>(64.0));

    out.at = vec4<f32>(at, age);
    out.normal = vec4<f32>(n, puddle);
    out.light = vec4<f32>(light, hash11(seed + 3u));
    return out;
}

// The splash sheet (`rain_splash_sheet.png`, simulated and rendered in
// Blender). Each texel holds the water's brightness in red, its normal's x
// and y in green and blue (x to the right, y up, z toward the camera) and
// its coverage in alpha. Two kinds of splash: 0 on a wet floor, 1 in a
// puddle. Side tiles show a splash from four sides, 12 degrees above the
// floor, with the floor 25% up from the tile's foot; top tiles show it
// from straight above. Both cover the same width.
const SHEET_SIZE: vec2<f32> = vec2<f32>(2048.0, 768.0);
const FRAMES: f32 = 16.0;
const SIDE_TILE: vec2<f32> = vec2<f32>(128.0, 64.0);
const TOP_TILE: vec2<f32> = vec2<f32>(128.0, 128.0);
const SIDE_FOOT: f32 = 0.25;
// The crown fills about a third of a side tile's height at its tallest, so a
// tile is drawn this many times the look's splash height.
const SHEET_SCALE: f32 = 2.0;

struct VertexOut {
    @builtin(position) position: vec4<f32>,
    // xy: the ground quad's point in metres from the splash, z: age, w: 0
    // for the ground quad, 1 for the crown.
    @location(0) local: vec4<f32>,
    // rgb: the light around the splash, a: its random number.
    @location(1) colour: vec4<f32>,
    // x: the puddle share, y: the camera's distance, z: how squarely the
    // camera looks down on the surface.
    @location(2) extra: vec3<f32>,
    // xy: where in the tile, 0 to 1 (y up), zw: the tile's first frame in
    // texels.
    @location(3) tile: vec4<f32>,
}

@if(!SPLASH_PLACE)
@vertex
fn vertex(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> VertexOut {
    var out: VertexOut;
    out.position = vec4<f32>(2.0, 2.0, 2.0, 1.0);
    out.local = vec4<f32>(0.0);
    out.colour = vec4<f32>(0.0);
    out.extra = vec3<f32>(0.0);
    out.tile = vec4<f32>(0.0);
    let s = splashes[min(ii, arrayLength(&splashes) - 1u)];
    let age = s.at.w;
    if age < 0.0 {
        return out;
    }
    let corner_ids = array<u32, 6>(0u, 1u, 2u, 0u, 2u, 3u);
    let corner = corner_ids[vi % 6u];
    let crown = vi >= 6u;
    let n = s.normal.xyz;
    let puddle = s.normal.w;
    let camera = params.camera_time.xyz;
    let to_cam_v = camera - s.at.xyz;
    let dist = length(to_cam_v);
    if dist >= params.rate.y {
        return out;
    }
    let to_camera = to_cam_v / max(dist, 1e-4);
    let top = abs(dot(n, to_camera));
    if !crown && puddle <= 0.001 && top <= 0.35 {
        return out;
    }
    if crown && top >= 0.97 {
        return out;
    }
    let q = vec2<f32>(select(-1.0, 1.0, corner == 1u || corner == 2u), select(-1.0, 1.0, corner >= 2u));
    let rnd = s.light.w;
    let seed = u32(rnd * 65536.0);
    let kind = select(0.0, 1.0, hash11(seed * 5u + 1u) < puddle);
    // A splash is at least about two pixels wide, so far ones still read.
    let pixel = dist * 2.0 / (view.clip_from_view[1][1] * view.main_pass_viewport.w);
    let height = max(mix(params.look.x, params.look.z, puddle) * mix(0.7, 1.3, hash11(seed * 3u + 2u)) * SHEET_SCALE, pixel * 8.0);
    let half_width = height;
    let mirrored = hash11(seed * 7u + 3u) < 0.5;
    var world: vec3<f32>;
    if crown {
        var side = cross(n, to_camera);
        if dot(side, side) < 1e-6 {
            side = cross(n, vec3<f32>(1.0, 0.0, 0.0));
        }
        side = normalize(side);
        let up = q.y * 0.5 + 0.5;
        world = s.at.xyz + side * q.x * half_width + n * (up - SIDE_FOOT) * height;
        let view_side = floor(hash11(seed * 11u + 4u) * 3.999);
        out.tile = vec4<f32>(select(q.x, -q.x, mirrored) * 0.5 + 0.5, up, 0.0, (kind * 4.0 + view_side) * SIDE_TILE.y);
        out.local = vec4<f32>(0.0, 0.0, age, 1.0);
    } else {
        var a = cross(n, vec3<f32>(0.0, 0.0, 1.0));
        if dot(a, a) < 1e-6 {
            a = cross(n, vec3<f32>(1.0, 0.0, 0.0));
        }
        a = normalize(a);
        let b = cross(n, a);
        let radius = max(half_width, params.look.w * puddle);
        world = s.at.xyz + (a * q.x + b * q.y) * radius + n * 0.004;
        let turn = hash11(seed * 13u + 5u) * 6.28318;
        let p = q * radius / half_width;
        let turned = vec2<f32>(p.x * cos(turn) - p.y * sin(turn), p.x * sin(turn) + p.y * cos(turn));
        out.tile = vec4<f32>(turned * 0.5 + 0.5, 0.0, 8.0 * SIDE_TILE.y + kind * TOP_TILE.y);
        out.local = vec4<f32>(q * radius, age, 0.0);
    }
    out.position = view.clip_from_world * vec4<f32>(world, 1.0);
    let light = max(s.light.rgb, vec3<f32>(params.tint.w));
    out.colour = vec4<f32>(light * params.tint.rgb, rnd);
    out.extra = vec3<f32>(puddle, dist, top);
    return out;
}

// A soft bright band around `r`, about `w` wide.
fn soft_band(x: f32, r: f32, w: f32) -> f32 {
    let d = (x - r) / max(w, 1e-4);
    return exp(-d * d * 2.0);
}

// The sheet at `uv` in a tile of `size` texels, blended between the two
// frames around `age`.
@if(!SPLASH_PLACE)
fn sheet(uv: vec2<f32>, origin: vec2<f32>, size: vec2<f32>, age: f32, dx: vec2<f32>, dy: vec2<f32>) -> vec4<f32> {
    let inside = clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0));
    let at = clamp(age * FRAMES - 0.5, 0.0, FRAMES - 1.0);
    let f0 = floor(at);
    let f1 = min(f0 + 1.0, FRAMES - 1.0);
    let texel = vec2<f32>(inside.x, 1.0 - inside.y) * size;
    let gx = dx * size / SHEET_SIZE;
    let gy = dy * size / SHEET_SIZE;
    let a = textureSampleGrad(sheet_tex, sheet_sampler, (origin + vec2<f32>(f0 * size.x, 0.0) + texel) / SHEET_SIZE, gx, gy);
    let b = textureSampleGrad(sheet_tex, sheet_sampler, (origin + vec2<f32>(f1 * size.x, 0.0) + texel) / SHEET_SIZE, gx, gy);
    let edge = step(0.0, uv.x) * step(uv.x, 1.0) * step(0.0, uv.y) * step(uv.y, 1.0);
    return mix(a, b, at - f0) * edge;
}

// What the water sends toward the camera and how much of the floor behind it
// it hides, from a sheet texel. `facing` is the normal's part toward the
// camera and `upward` how much the view reflected off the water points up,
// toward the sky and the lamps. Water is clear: its body only darkens the
// floor a little and takes the floor's colour, and the light is in its rim
// and in the highlights where it reflects what is above.
@if(!SPLASH_PLACE)
fn water_light(texel: vec4<f32>, facing: f32, upward: f32) -> vec2<f32> {
    let cover = texel.a;
    let fresnel = pow(1.0 - clamp(facing, 0.0, 1.0), 5.0);
    let highlight = pow(clamp(upward, 0.0, 1.0), 3.0);
    let glints = texel.r * 0.7 + (highlight * 1.6 + fresnel) * cover;
    let light = glints * params.look.y + cover * 0.12;
    return vec2<f32>(light, cover * 0.3);
}

@if(!SPLASH_PLACE)
@fragment
fn fragment(in: VertexOut) -> @location(0) vec4<f32> {
    let dx = dpdx(in.tile.xy);
    let dy = dpdy(in.tile.xy);
    // The splash hides behind what stands in front of it.
    let texel = vec2<i32>(in.position.xy);
    let scene_d = view_distance(textureLoad(depth_tex, texel, 0));
    let own_d = view_distance(in.position.z);
    let slack = 0.03 + 0.004 * own_d;
    let shown = 1.0 - smoothstep(slack, slack * 2.0, own_d - scene_d);
    if shown <= 0.0 {
        discard;
    }
    let age = in.local.z;
    let puddle = in.extra.x;
    let top = in.extra.z;
    var light = 0.0;
    var cover = 0.0;
    if in.local.w < 0.5 {
        // Seen from above: the top tile, and in a puddle a ring that
        // spreads and fades.
        let top_fade = smoothstep(0.35, 0.8, top);
        if top_fade > 0.0 {
            let t = sheet(in.tile.xy, in.tile.zw, TOP_TILE, age, dx, dy);
            let normal = vec3<f32>(t.g, t.b, 0.0) * 2.0 - vec3<f32>(1.0, 1.0, 0.0);
            let up = sqrt(max(1.0 - dot(normal.xy, normal.xy), 0.0));
            let slope = length(normal.xy);
            let facing = up * top + slope * sqrt(max(1.0 - top * top, 0.0)) * 0.5;
            // Seen from above, the slopes of the rim and the beads catch the
            // light from above and the flat water does not.
            let w = water_light(t, facing, slope * slope) * top_fade;
            light = w.x;
            cover = w.y;
        }
        if puddle > 0.001 {
            let r = length(in.local.xy);
            let ring_r = mix(0.15, 0.95, sqrt(age)) * params.look.w;
            let ring = soft_band(r, ring_r, mix(0.07, 0.035, age) * params.look.w) * (1.0 - age) * (1.0 - age) * puddle * 0.8;
            light += ring * params.look.y * 0.25;
        }
    } else {
        let t = sheet(in.tile.xy, in.tile.zw, SIDE_TILE, age, dx, dy);
        let normal = vec2<f32>(t.g, t.b) * 2.0 - vec2<f32>(1.0);
        let facing = sqrt(max(1.0 - dot(normal, normal), 0.0));
        let w = water_light(t, facing, 2.0 * facing * normal.y) * (1.0 - smoothstep(0.75, 0.97, top));
        light = w.x;
        cover = w.y;
    }
    // Far splashes fade out before the window's edge.
    let far = 1.0 - smoothstep(params.rate.y * 0.7, params.rate.y, in.extra.y);
    let fade = shown * far;
    return vec4<f32>(in.colour.rgb * light * fade, cover * fade);
}
