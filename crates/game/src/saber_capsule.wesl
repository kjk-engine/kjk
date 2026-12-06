// A lightsaber blade as a round capsule (`saber_capsule.rs`). The mesh is a
// box around the blade. For each pixel, the eye's ray is met with the
// blade's line from the emitter to the tip, and the blade is drawn from
// JA's own core and glow textures, as JA's quads showed them:
// - the core: the core texture across the blade, by the distance from the
//   line, as JA's core quad showed it across its width;
// - the glow: the sum of JA's glow sprites along the blade, each the glow
//   texture by the distance from its centre, taken at a few points along
//   the blade near the ray.
// Both are hidden by what the depth prepass holds nearer, and the glow
// narrows to a rounded end at the emitter. Like the scene's other added surfaces
// (`odyssey.wesl`), it samples and outputs stored values.

import bevy_pbr::render::mesh_functions;
import bevy_pbr::render::forward_io::{Vertex, VertexOutput};
import bevy_pbr::render::mesh_view_bindings::view;
import bevy_pbr::render::view_transformations::{position_world_to_clip, position_ndc_to_world, frag_coord_to_ndc};
@if(DEPTH_PREPASS) import bevy_pbr::render::mesh_view_bindings::depth_prepass_texture;

struct Capsule {
    emitter: vec4<f32>,
    tip: vec4<f32>,
    tint: vec4<f32>,
    scale: vec4<f32>,
    growth: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> capsule: Capsule;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var glow_texture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var glow_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(3) var core_texture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(4) var core_sampler: sampler;

// How many points along the blade the glow's sprites are summed at.
const GLOW_TAPS: u32 = 8u;
// The glow's sprites are this share of their radius at the emitter, and
// grow to their full radius `GLOW_TAPER` radii along the blade. JA's
// full-sized sprites reached a radius back over the hilt and the hand, and
// cutting them off at the emitter left a flat end. Our chosen values.
const GLOW_START: f32 = 0.25;
const GLOW_TAPER: f32 = 2.0;
// Over how many glow radii a sprite fades out behind something nearer.
const GLOW_HIDE: f32 = 0.1;

// How far along the ray (metres from the eye) the scene's nearest surface
// is at this pixel, from the depth prepass; very far without one.
fn scene_distance(frag: vec4<f32>, eye: vec3<f32>) -> f32 {
    var far = 1.0e9;
@if(DEPTH_PREPASS) {
@if(!MULTISAMPLED) {
    let at = clamp(vec2<i32>(frag.xy), vec2<i32>(0), vec2<i32>(textureDimensions(depth_prepass_texture)) - 1);
    let depth = textureLoad(depth_prepass_texture, at, 0i);
    if depth > 1.0e-7 {
        let ndc = frag_coord_to_ndc(frag);
        far = length(position_ndc_to_world(vec3<f32>(ndc.xy, depth)) - eye);
    }
}
}
    return far;
}

// A texel as JA's blade material draws it: recoloured to the tint when the
// blade takes KOTOR's own colour (its whitest part stays white, the rest of
// its brightness takes the tint, as `odyssey.wesl` recolours).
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
    // The clip depth of what the pixel shows: where the ray enters the core,
    // or the glow's nearest point.
    depth: f32,
}

fn shade(in: VertexOutput) -> Shaded {
    let eye = view.world_position;
    let ray = normalize(in.world_position.xyz - eye);
    let a = capsule.emitter.xyz;
    let axis = capsule.tip.xyz - a;
    let len = max(length(axis), 1.0e-5);
    let along = axis / len;

    // The closest approach of the ray and the blade's line: `s` along the
    // blade from the emitter, `t` along the ray.
    let w0 = eye - a;
    let k = dot(ray, along);
    let d = dot(ray, w0);
    let e = dot(along, w0);
    let s_line = (e - k * d) / max(1.0 - k * k, 1.0e-5);
    var s = clamp(s_line, 0.0, len);
    var t = max(dot(a + along * s - eye, ray), 0.0);
    s = clamp(dot(eye + ray * t - a, along), 0.0, len);
    let q = a + along * s;
    t = max(dot(q - eye, ray), 0.0);
    let dist = length(eye + ray * t - q);

    let far = scene_distance(in.position, eye);

    // The core: JA's core quad was `width` to each side of the line, its
    // texture across it, from the tip (v 0) to `scale.w` behind the emitter
    // (v 1). It hides behind what is nearer than where the ray enters its
    // middle half.
    let width = capsule.emitter.w;
    var core = vec3<f32>(0.0);
    var core_seen = 0.0;
    var enter = t;
    if dist < width {
        let u = 0.5 + 0.5 * dist / width;
        let v = (len - s) / (len + capsule.scale.w);
        core = coloured(textureSampleLevel(core_texture, core_sampler, vec2<f32>(u, v), 0.0))
            * capsule.scale.x;
        // A growing blade is drawn thicker, but its middle stays as thick
        // as the lit blade's, so the hand around the emitter still hides it.
        let solid = 0.5 * width / max(capsule.growth.x, 1.0);
        enter = t - sqrt(max(solid * solid - dist * dist, 0.0));
        core_seen = smoothstep(-0.002, 0.002, far - enter);
    }

    // The glow: JA's sprites stood every 0.65 of their radius along the
    // blade, from the tip back to the emitter, each facing the eye. Their sum
    // at this pixel is taken at `GLOW_TAPS` points within a radius of the
    // ray's nearest point, each weighted for the stretch of blade it stands
    // for, or the share of it on the blade near its ends. Sprites near the
    // emitter are smaller (`GLOW_START`), and none counts where something
    // nearer than the sprite hides it.
    let r = capsule.tip.w;
    var glow = vec3<f32>(0.0);
    let stretch = 2.0 * r / f32(GLOW_TAPS);
    for (var i = 0u; i < GLOW_TAPS; i = i + 1u) {
        let y = (f32(i) + 0.5) / f32(GLOW_TAPS) * 2.0 - 1.0;
        let c = s + y * r;
        let on_blade = clamp((min(c + 0.5 * stretch, len) - max(c - 0.5 * stretch, 0.0)) / stretch, 0.0, 1.0);
        if on_blade <= 0.0 {
            continue;
        }
        let weight = on_blade * stretch / (0.65 * r);
        let centre = a + along * c;
        let depth = max(dot(centre - eye, ray), 0.0);
        let p = eye + ray * depth;
        let size = r * mix(GLOW_START, 1.0, smoothstep(0.0, GLOW_TAPER * r, c));
        let off = length(p - centre) / size;
        if off >= 1.0 {
            continue;
        }
        let seen = smoothstep(-GLOW_HIDE * r, GLOW_HIDE * r, far - depth);
        let texel = textureSampleLevel(glow_texture, glow_sampler, vec2<f32>(0.5 + 0.5 * off, 0.5), 0.0);
        glow += coloured(texel) * (weight * seen);
    }
    glow *= capsule.scale.y;

    var shown = select(t, enter, core_seen > 0.5);
@if(DEPTH_PREPASS && !MULTISAMPLED) {
    // The nearest depth anything above could show at, so that the depth
    // test only hides what the prepass would hide too, and still hides the
    // blade when the prepass is empty.
    shown = min(enter - 0.002, t - 1.25 * r);
}
    let clip = position_world_to_clip(eye + ray * max(shown, 1.0e-3));
    return Shaded(vec4<f32>(core * core_seen + glow, 1.0), clip.z / clip.w);
}

@if(LEGACY_BLEND) {
struct LegacyOut {
    @location(0) accum: vec4<f32>,
    @location(1) transmittance: vec4<f32>,
    @builtin(frag_depth) depth: f32,
}

@fragment
fn fragment(in: VertexOutput) -> LegacyOut {
    let shaded = shade(in);
    return LegacyOut(shaded.colour, shaded.colour, shaded.depth);
}
} @else {
// The depth test hides the blade too: the box's far faces, at the depth
// `shade` gives.
struct DepthOut {
    @location(0) colour: vec4<f32>,
    @builtin(frag_depth) depth: f32,
}

@fragment
fn fragment(in: VertexOutput) -> DepthOut {
    let shaded = shade(in);
    return DepthOut(shaded.colour, shaded.depth);
}
}

@vertex
fn vertex(vertex: Vertex) -> VertexOutput {
    var out: VertexOutput;
    let world_from_local = mesh_functions::get_world_from_local(vertex.instance_index);
    out.world_position = mesh_functions::mesh_position_local_to_world(
        world_from_local,
        vec4<f32>(vertex.position, 1.0)
    );
    out.position = position_world_to_clip(out.world_position.xyz);
@if(VERTEX_OUTPUT_INSTANCE_INDEX) {
    out.instance_index = vertex.instance_index;
}
    return out;
}
