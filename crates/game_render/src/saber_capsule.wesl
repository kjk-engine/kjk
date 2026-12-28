// One part of a lightsaber blade, the core or the glow, as a tube of glowing
// haze around the blade's line (`saber_capsule.rs`). The mesh is a box
// around the tube, placed by its transform. For each pixel the ray steps
// through the tube and adds up its density, JA's own core or glow texture by
// the distance from the line. Like the scene's other added surfaces
// (`odyssey.wesl`), it samples and outputs stored values.

import bevy_pbr::render::mesh_functions;
import bevy_pbr::render::forward_io::Vertex;
import bevy_pbr::render::mesh_view_bindings::view;
import bevy_pbr::render::view_transformations::{position_world_to_clip, position_ndc_to_world, frag_coord_to_ndc};
@if(DEPTH_PREPASS) import bevy_pbr::render::mesh_view_bindings::depth_prepass_texture;

struct Capsule {
    tint: vec4<f32>,
    brightness: f32,
    part: u32,
    behind: f32,
    linear: u32,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> capsule: Capsule;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var glow_texture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var glow_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(3) var core_texture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(4) var core_sampler: sampler;

// `saber_capsule::Part::Core`.
const PART_CORE: u32 = 1u;
// The outer glow steps 0.5 radii at a time (up to 12) with midpoint quadrature.
const GLOW_STEP: f32 = 0.5;
const MIN_STEPS: f32 = 4.0;
const GLOW_STEPS: f32 = 12.0;
// The glow's density is its texture over this many glow radii, how far
// apart JA's glow sprites stood. Seen from the side, the tube then adds up
// to the sum of the sprites.
const GLOW_SPACING: f32 = 0.65;
// Within how many core radii behind the emitter the inner core fades out so
// oblique rays right at the emitter mouth still integrate the full cylinder.
const CORE_BEHIND: f32 = 0.50;
// Within how many core radii behind the emitter the core's outer fringe fades
// out, matching the glow so it never outlines a narrow hilt.
const CORE_FRINGE_BEHIND: f32 = 0.15;
// Bottom of the full-width white shaft in JA's *_line textures (v > 0.85 fades
// into the texture's bottom black border, which pinches the blade base).
const CORE_BASE_V: f32 = 0.85;
// Within how many glow radii behind the emitter the glow fades out. The
// short fade keeps the glow's edge soft, inside the emitter's metal.
const GLOW_BEHIND: f32 = 0.15;
// Metres in one step of the mesh's tag, the length of the hilt's guard
// (`saber_capsule::guard_tag`).
const GUARD_STEP: f32 = 0.0001;
// How much nearer than where the ray enters the tube the pixel's depth is
// written (metres), so that a surface at that same depth does not hide it.
const ENTRY_BIAS: f32 = 0.002;

struct Varyings {
    @builtin(position) position: vec4<f32>,
    @location(0) world_position: vec3<f32>,
    // The emitter, and the tube's radius.
    @location(1) @interpolate(flat) emitter: vec4<f32>,
    // The tip, and how far past the emitter the hilt's guard reaches.
    @location(2) @interpolate(flat) tip: vec4<f32>,
}

// The stretch of the ray (metres from the eye) inside the tube `radius`
// around the blade's line from `back` behind the emitter to `radius` past
// `top`, ending at `far`. Empty when the ray misses it.
fn tube(eye: vec3<f32>, ray: vec3<f32>, a: vec3<f32>, along: vec3<f32>, top: f32, radius: f32, back: f32, far: f32) -> vec2<f32> {
    let w0 = eye - a;
    let k = dot(ray, along);
    let e = dot(along, w0);
    let side = w0 - along * e;
    let slant = ray - along * k;
    let a2 = max(dot(slant, slant), 1.0e-8);
    let b = dot(side, slant);
    let disc = b * b - a2 * (dot(side, side) - radius * radius);
    if disc <= 0.0 {
        return vec2<f32>(0.0, -1.0);
    }
    var lo = (-b - sqrt(disc)) / a2;
    var hi = (-b + sqrt(disc)) / a2;
    let to = top + radius;
    if abs(k) > 1.0e-5 {
        let t1 = (back - e) / k;
        let t2 = (to - e) / k;
        lo = max(lo, min(t1, t2));
        hi = min(hi, max(t1, t2));
    } else if e < back || e > to {
        return vec2<f32>(0.0, -1.0);
    }
    return vec2<f32>(max(lo, 0.0), min(hi, far));
}

// How far along the ray (metres from the eye) the scene's nearest surface
// is at this pixel, from the depth prepass. It is very far when the prepass
// is empty.
fn scene_distance(frag: vec4<f32>, eye: vec3<f32>) -> f32 {
    var far = 1.0e9;
@if(DEPTH_PREPASS) {
    let at = clamp(vec2<i32>(frag.xy), vec2<i32>(0), vec2<i32>(textureDimensions(depth_prepass_texture)) - 1);
    var depth = textureLoad(depth_prepass_texture, at, 0i);
@if(MULTISAMPLED) {
    // Bevy uses reverse-Z: taking the largest (nearest) depth across all MSAA
    // subsamples prevents a background sample 0 from bleeding blade glow onto
    // the hilt's anti-aliased silhouette edges.
    let samples = i32(textureNumSamples(depth_prepass_texture));
    for (var s = 1i; s < samples; s = s + 1i) {
        depth = max(depth, textureLoad(depth_prepass_texture, at, s));
    }
}
    if depth > 1.0e-7 {
        let ndc = frag_coord_to_ndc(frag);
        far = length(position_ndc_to_world(vec3<f32>(ndc.xy, depth)) - eye);
    }
}
    return far;
}

// A texel as JA's blade material draws it. When the blade takes KOTOR's own
// colour, its whitest part stays white and the rest of its brightness takes
// the tint, as `odyssey.wesl` recolours.
fn coloured(texel: vec4<f32>) -> vec3<f32> {
    if capsule.tint.w > 0.5 {
        let high = max(texel.r, max(texel.g, texel.b));
        let low = min(texel.r, min(texel.g, texel.b));
        return vec3<f32>(low) + (high - low) * capsule.tint.rgb;
    }
    return texel.rgb;
}

struct Shaded {
    colour: vec4<f32>,
    // The clip depth where the ray enters the tube.
    depth: f32,
}

// The core's texture runs from the tip (v 0) to `capsule.behind` behind the
// emitter (v 1), as on JA's core quad. The core's round end stops at the
// tip, where JA's core quad ended. The glow's texture is read across its
// middle, and its round end reaches a radius past the tip, as JA's last
// sprite did.
fn shade(in: Varyings) -> Shaded {
    let eye = view.world_position;
    let ray = normalize(in.world_position - eye);
    let a = in.emitter.xyz;
    let radius = in.emitter.w;
    let axis = in.tip.xyz - a;
    let len = max(length(axis), 1.0e-5);
    let along = axis / len;
    let core = capsule.part == PART_CORE;
    let top = select(len, max(len - radius, 0.0), core);
    // The glow and the core's coloured edge are wider than the hilt's guard,
    // so they start where the guard ends. The white inner core fits inside
    // the guard and runs from the emitter.
    let guard = min(in.tip.w, top);
    let back = select(guard - GLOW_BEHIND * radius, -CORE_BEHIND * radius, core);

    let span = tube(eye, ray, a, along, top, radius, back, scene_distance(in.position, eye));
    if span.y <= span.x {
        discard;
    }
    var colour = vec3<f32>(0.0);
    if core {
        // Evaluate the core once at the point of the visible span nearest the
        // blade's segment, matching JA's camera-facing core quad at every angle
        // without oblique path-length blow-out or outer-fringe bleed into the
        // white centre.
        let w0 = eye - a;
        let k = dot(ray, along);
        let d0 = dot(ray, w0);
        let e = dot(along, w0);
        let denom = 1.0 - k * k;
        var t = 0.5 * (span.x + span.y);
        if denom > 1.0e-4 {
            let s = clamp((e - k * d0) / denom, back, top);
            t = clamp(dot(a + along * s - eye, ray), span.x, span.y);
        }
        let x = eye + ray * t;
        let along_x = dot(x - a, along);
        // Keep the core cylindrical into the emitter (only rounding at the tip)
        // so the white shaft leaves the hilt at full width.
        let clamped = min(along_x, top);
        let off = length(x - (a + along * clamped)) / radius;
        if off < 1.0 {
            // When looking steeply down the blade from the tip, sample v deeper
            // along the visible span so the shaft reads brightly instead of
            // sampling the darkened tip fade at v ~= 0.
            let along_mid = dot(eye + ray * (0.5 * (span.x + span.y)) - a, along);
            let end_on = smoothstep(0.7, 0.95, abs(k));
            let along_v = mix(along_x, min(along_x, along_mid), end_on);
            let v = CORE_BASE_V * (len - clamp(along_v, 0.0, len)) / len;
            let texel = textureSampleLevel(core_texture, core_sampler, vec2<f32>(0.5 + 0.5 * off, v), 0.0);
            // Keep the narrow white inner core (off <= 0.30) at full brightness
            // slightly into the emitter bore for oblique views, while fading
            // the wider colored fringe right at the mouth.
            let inner = 1.0 - smoothstep(0.30, 0.55, off);
            let fade_end = mix(guard, -0.25 * radius, inner);
            let fade_start = mix(guard - CORE_FRINGE_BEHIND * radius, back, inner);
            let fade = smoothstep(fade_start, fade_end, along_x);
            colour = coloured(texel) * fade * capsule.brightness;
        }
    } else {
        let steps = u32(clamp(ceil((span.y - span.x) / (GLOW_STEP * radius)), MIN_STEPS, GLOW_STEPS));
        let step = (span.y - span.x) / f32(steps);
        var sum = vec3<f32>(0.0);
        for (var i = 0u; i < steps; i = i + 1u) {
            let x = eye + ray * (span.x + (f32(i) + 0.5) * step);
            let along_x = dot(x - a, along);
            // Keep the glow rounded at the base so its haze stays soft at the
            // emitter mouth.
            let clamped = clamp(along_x, guard, top);
            let off = length(x - (a + along * clamped)) / radius;
            if off < 1.0 {
                let texel = textureSampleLevel(glow_texture, glow_sampler, vec2<f32>(0.5 + 0.5 * off, 0.5), 0.0);
                let fade = smoothstep(back, guard, along_x);
                sum += coloured(texel) * fade;
            }
        }
        let spread = GLOW_SPACING * radius;
        colour = sum * (step / spread) * capsule.brightness;
    }
    if capsule.linear != 0u {
        colour = pow(max(colour, vec3<f32>(0.0)), vec3<f32>(2.2));
    }
    let clip = position_world_to_clip(eye + ray * max(span.x - ENTRY_BIAS, 1.0e-3));
    return Shaded(vec4<f32>(colour, 1.0), clip.z / clip.w);
}

@if(LEGACY_BLEND) {
struct LegacyOut {
    @location(0) accum: vec4<f32>,
    @location(1) transmittance: vec4<f32>,
    @builtin(frag_depth) depth: f32,
}

@fragment
fn fragment(in: Varyings) -> LegacyOut {
    let shaded = shade(in);
    return LegacyOut(shaded.colour, shaded.colour, shaded.depth);
}
} @else {
struct DepthOut {
    @location(0) colour: vec4<f32>,
    @builtin(frag_depth) depth: f32,
}

@fragment
fn fragment(in: Varyings) -> DepthOut {
    let shaded = shade(in);
    return DepthOut(shaded.colour, shaded.depth);
}
}

// The box is the unit cube scaled to the tube (`saber_capsule::placed`). Its
// x and y axes are the radius long, and its z axis half the blade's length
// plus the radius.
@vertex
fn vertex(vertex: Vertex) -> Varyings {
    var out: Varyings;
    let world_from_local = mesh_functions::get_world_from_local(vertex.instance_index);
    out.world_position = mesh_functions::mesh_position_local_to_world(
        world_from_local,
        vec4<f32>(vertex.position, 1.0)
    ).xyz;
    out.position = position_world_to_clip(out.world_position);
    let radius = length(world_from_local[0].xyz);
    let reach = world_from_local[2].xyz;
    let half = max(length(reach), 1.0e-6);
    let line = reach * (max(half - radius, 0.0) / half);
    out.emitter = vec4<f32>(world_from_local[3].xyz - line, radius);
    let guard = f32(mesh_functions::get_tag(vertex.instance_index)) * GUARD_STEP;
    out.tip = vec4<f32>(world_from_local[3].xyz + line, guard);
    return out;
}
