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
// `vertex` and `fragment` draw each placed splash as two quads: a ring flat
// on the surface and a crown standing up from it, facing the camera, with
// droplets thrown off its rim.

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
    // after the own ones (`ExtraSplashes`).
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
    let count = params.zone_count.x;
    if count == 0u {
        return true;
    }
    for (var z = 0u; z < min(count, 8u); z += 1u) {
        let lo = params.zones[z * 2u].xyz;
        let hi = params.zones[z * 2u + 1u].xyz;
        if all(p >= lo) && all(p <= hi) {
            return true;
        }
    }
    return false;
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
    if slot >= count {
        place_extra(slot, slot - count);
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
        for (var i = 0; i < 6; i += 1) {
            texel = texel_of(vec3<f32>(x, y, z));
            if texel.x < 0 {
                ok = false;
                break;
            }
            hit = surface_at(texel);
            if hit.w < 0.5 {
                ok = false;
                break;
            }
            y = hit.y;
        }
        let tolerance = 0.03 + 0.004 * length(hit.xyz - camera);
        found = ok && length(hit.xz - vec2<f32>(x, z)) <= tolerance;
    }
    if !found {
        return;
    }
    let dist = length(hit.xyz - camera);
    let at = vec3<f32>(x, hit.y, z);
    if !in_rain_zone(at) {
        return;
    }

    let n = normalize(textureLoad(normal_tex, texel, 0).xyz * 2.0 - vec3<f32>(1.0));
    // Rain falls straight down: a steep surface takes fewer drops, a wall none.
    let keep = rain_map::exposure(rain_map_texture, rain_map_params, at) * smoothstep(0.3, 0.7, n.y);
    if hash11(seed + 2u) >= keep {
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

    // A puddle is tagged smooth (roughness bin 1 or 2) and reflective.
    let tag = textureLoad(scene_tex, texel, 0).a;
    var puddle = 0.0;
    if tag > 2.5 {
        let packed = u32(round(tag - 2.0));
        let r_bin = packed >> 4u;
        let s_bin = packed & 15u;
        puddle = select(0.0, smoothstep(2.0, 6.0, f32(s_bin)), r_bin <= 2u);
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

struct VertexOut {
    @builtin(position) position: vec4<f32>,
    // xy: where on the quad (-1 to 1 across, 0 to 1 up for the crown), z: age,
    // w: 0 for the ring, 1 for the crown.
    @location(0) local: vec4<f32>,
    // rgb: the splash's colour, a: its random number.
    @location(1) colour: vec4<f32>,
    // x: the puddle share, y: the camera's distance, z: how squarely the
    // camera looks down on the surface, w: the crown's height over the flat
    // quad's radius.
    @location(2) extra: vec4<f32>,
}

@if(!SPLASH_PLACE)
@vertex
fn vertex(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> VertexOut {
    var out: VertexOut;
    out.position = vec4<f32>(2.0, 2.0, 2.0, 1.0);
    out.local = vec4<f32>(0.0);
    out.colour = vec4<f32>(0.0);
    out.extra = vec4<f32>(0.0);
    let s = splashes[min(ii, arrayLength(&splashes) - 1u)];
    let age = s.at.w;
    if age < 0.0 {
        return out;
    }
    let corner_ids = array<u32, 6>(0u, 1u, 2u, 0u, 2u, 3u);
    let corner = corner_ids[vi % 6u];
    let crown = vi >= 6u;
    let q = vec2<f32>(select(-1.0, 1.0, corner == 1u || corner == 2u), select(-1.0, 1.0, corner >= 2u));
    let n = s.normal.xyz;
    let puddle = s.normal.w;
    let camera = params.camera_time.xyz;
    let dist = length(camera - s.at.xyz);
    // A splash is at least about two pixels wide, so far ones still read.
    let pixel = dist * 2.0 / (view.clip_from_view[1][1] * view.main_pass_viewport.w);
    let height = max(mix(params.look.x, params.look.z, puddle) * mix(0.7, 1.3, s.light.w), pixel * 4.0);
    let radius = max(mix(height * 1.1, max(params.look.w, height * 1.1), puddle), pixel * 3.0);
    var world: vec3<f32>;
    if crown {
        let to_camera = normalize(camera - s.at.xyz);
        var side = cross(n, to_camera);
        if dot(side, side) < 1e-6 {
            side = cross(n, vec3<f32>(1.0, 0.0, 0.0));
        }
        side = normalize(side);
        let width = height * 1.3;
        let up = q.y * 0.5 + 0.5;
        world = s.at.xyz + side * q.x * width + n * (up * height * 1.25 - height * 0.08);
        out.local = vec4<f32>(q.x, up, age, 1.0);
    } else {
        var a = cross(n, vec3<f32>(0.0, 0.0, 1.0));
        if dot(a, a) < 1e-6 {
            a = cross(n, vec3<f32>(1.0, 0.0, 0.0));
        }
        a = normalize(a);
        let b = cross(n, a);
        world = s.at.xyz + (a * q.x + b * q.y) * radius + n * 0.004;
        out.local = vec4<f32>(q, age, 0.0);
    }
    out.position = view.clip_from_world * vec4<f32>(world, 1.0);
    let light = max(s.light.rgb, vec3<f32>(params.tint.w));
    out.colour = vec4<f32>(light * params.tint.rgb * params.look.y, s.light.w);
    let top = abs(dot(n, normalize(camera - s.at.xyz)));
    out.extra = vec4<f32>(puddle, dist, top, height / radius);
    return out;
}

// A soft bright band around `r`, about `w` wide.
fn soft_band(x: f32, r: f32, w: f32) -> f32 {
    let d = (x - r) / max(w, 1e-4);
    return exp(-d * d * 2.0);
}

@if(!SPLASH_PLACE)
@fragment
fn fragment(in: VertexOut) -> @location(0) vec4<f32> {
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
    let rnd = in.colour.a;
    let puddle = in.extra.x;
    var shape = 0.0;
    if in.local.w < 0.5 {
        // On the surface: a small flash where the drop hits and, in a
        // puddle, a ring that spreads to the quad's edge and fades.
        let r = length(in.local.xy);
        let hit_r = mix(0.35, 0.18, puddle);
        let hit = exp(-r * r / (hit_r * hit_r) * 3.0) * exp(-age * 10.0) * 0.9;
        let ring_r = mix(0.15, 0.95, sqrt(age));
        let ring = soft_band(r, ring_r, mix(0.07, 0.035, age)) * (1.0 - age) * (1.0 - age);
        // The crown seen from above: its rim as a beaded ring and its
        // droplets flying out, in this quad's units.
        let to_quad = 1.3 * in.extra.w;
        let rise = sin(3.14159 * min(age * 1.7, 1.0));
        let rim_r = mix(0.14, 0.42, sqrt(age)) * 1.15 * to_quad;
        let angle = atan2(in.local.y, in.local.x);
        let beads = pow(max(cos(angle * 7.0 + rnd * 6.28), 0.0), 3.0);
        let fade = 1.0 - smoothstep(0.5, 1.0, age);
        let rim = soft_band(r, rim_r, 0.07 * to_quad) * (0.3 + 0.9 * beads) * fade * mix(0.4, 1.0, rise);
        var flying = 0.0;
        let fly = clamp((age - 0.15) / 0.85, 0.0, 1.0);
        for (var k = 0u; k < 6u; k += 1u) {
            let a = hash11(u32(rnd * 65536.0) * 7u + k) * 6.28318;
            let out_r = (0.3 + 0.6 * fly) * to_quad;
            let d = in.local.xy - vec2<f32>(cos(a), sin(a)) * out_r;
            flying += exp(-dot(d, d) / (to_quad * to_quad) * 800.0) * step(0.15, age);
        }
        shape = hit + ring * puddle * 0.8 + in.extra.z * in.extra.z * (rim + flying * (1.0 - fly * 0.6));
    } else {
        // The crown: a thin sheet of water that rises and flares out, seen
        // mostly as its two edges, where the camera looks along it, and the
        // beads on its rim; then the droplets it threw, as short streaks.
        let u = in.local.x;
        let v = in.local.y;
        let rise = sin(3.14159 * min(age * 1.7, 1.0));
        let top = mix(0.28, 0.5, rnd) * rise * mix(0.55, 1.0, puddle);
        let h = clamp(v / max(top, 1e-3), 0.0, 1.0);
        let spread = mix(0.14, 0.42, sqrt(age)) * (0.55 + 0.6 * h * h);
        let below = 1.0 - smoothstep(top * 0.9, top * 1.05, v);
        let sides = soft_band(abs(u), spread, 0.05 + 0.04 * h) * below * h * 0.7;
        let sheet = (1.0 - smoothstep(spread * 0.6, spread, abs(u))) * below * h * 0.06;
        var beads = 0.0;
        for (var k = 0u; k < 7u; k += 1u) {
            let bu = (f32(k) / 6.0 * 2.0 - 1.0) * spread * (0.92 + 0.1 * hash11(u32(rnd * 65536.0) + k));
            let bv = top * (1.0 + 0.12 * hash11(u32(rnd * 65536.0) * 3u + k));
            let d = vec2<f32>(u - bu, (v - bv) * 0.8);
            beads += exp(-dot(d, d) * 600.0);
        }
        var drops = 0.0;
        let fly = clamp((age - 0.15) / 0.85, 0.0, 1.0);
        for (var k = 0u; k < 6u; k += 1u) {
            let hk = hash11(u32(rnd * 65536.0) * 7u + k);
            let dir = (hk * 2.0 - 1.0);
            let speed = 0.6 + 0.6 * hash11(u32(rnd * 65536.0) * 13u + k);
            let start = vec2<f32>(dir * 0.3, 0.3);
            let p = start + vec2<f32>(dir * 0.55 * fly, speed * fly * 1.1 - 1.5 * fly * fly);
            let vel = vec2<f32>(dir * 0.55, speed * 1.1 - 3.0 * fly);
            // The droplet smeared along its path over a short exposure.
            let tail = p - vel * 0.06;
            let seg = p - tail;
            let w = clamp(dot(vec2<f32>(u, v) - tail, seg) / max(dot(seg, seg), 1e-6), 0.0, 1.0);
            let d = vec2<f32>(u, v) - (tail + seg * w);
            drops += exp(-dot(d, d) * 800.0) * (0.4 + 0.6 * w) * step(0.15, age) * step(0.0, p.y);
        }
        let fade = 1.0 - smoothstep(0.5, 1.0, age);
        let side_on = sqrt(max(1.0 - in.extra.z * in.extra.z, 0.0));
        shape = ((sides + sheet + beads * 0.9) * fade + drops * (1.0 - fly * 0.6)) * side_on;
    }
    // Far splashes fade out before the window's edge.
    let far = 1.0 - smoothstep(params.rate.y * 0.7, params.rate.y, in.extra.y);
    let colour = in.colour.rgb * shape * shown * far;
    return vec4<f32>(colour, 0.0);
}
