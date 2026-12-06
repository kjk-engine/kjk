// A lightsaber blade as two tubes of glowing haze around the blade's line
// (`saber_capsule.rs`): a thin core and a wide glow. The mesh is a box
// around the blade. For each pixel the ray steps through each tube and adds
// up its density, JA's own core or glow texture by the distance from the
// line. Seen from the side this adds up to JA's core quad and glow sprites.
// Seen from any other side the tubes stay round, and their ends round over
// at the tip and the emitter. Nothing glows behind the emitter, and the
// steps stop at what the depth prepass holds nearer. Like the scene's other
// added surfaces (`odyssey.wesl`), it samples and outputs stored values.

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
    part: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> capsule: Capsule;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var glow_texture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var glow_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(3) var core_texture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(4) var core_sampler: sampler;

// How many steps the ray takes through the glow's shell.
const GLOW_STEPS: u32 = 32u;
// How many steps the ray takes through the core's tube.
const CORE_STEPS: u32 = 16u;
// The core's density is its texture over this many core widths, so that
// seen from the side it matches JA's core quad. Measured against it.
const CORE_DEPTH: f32 = 0.7;
// Within how many core widths behind the emitter the core fades out.
const CORE_BEHIND: f32 = 0.25;
// Within how many glow radii behind the emitter the glow fades out. Our
// chosen value.
const GLOW_BEHIND: f32 = 0.15;

// The stretch of the ray (metres from the eye) inside the tube `radius`
// around the blade's line from `back` behind the emitter to `radius` past
// the tip, ending at `far`. Empty when the ray misses it.
fn tube(eye: vec3<f32>, ray: vec3<f32>, a: vec3<f32>, along: vec3<f32>, len: f32, radius: f32, back: f32, far: f32) -> vec2<f32> {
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
    let to = len + radius;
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
// is at this pixel, from the depth prepass; very far without one.
fn scene_distance(frag: vec4<f32>, eye: vec3<f32>) -> f32 {
    var far = 1.0e9;
@if(DEPTH_PREPASS) {
    // The first sample under multi-sample anti-aliasing.
    let at = clamp(vec2<i32>(frag.xy), vec2<i32>(0), vec2<i32>(textureDimensions(depth_prepass_texture)) - 1);
    let depth = textureLoad(depth_prepass_texture, at, 0i);
    if depth > 1.0e-7 {
        let ndc = frag_coord_to_ndc(frag);
        far = length(position_ndc_to_world(vec3<f32>(ndc.xy, depth)) - eye);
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

    // The core: a thin tube of glowing haze, `width` around the blade's
    // line, which the ray steps through. Its density at a point is JA's core
    // texture by the distance from the line: white in the middle, the blade's
    // colour at the edge. Looking through much of the tube gives white, and
    // grazing its edge gives a little colour that fades out softly. Along
    // the blade the texture runs from the tip (v 0) to `scale.w` behind the
    // emitter (v 1), as on JA's core quad.
    let width = capsule.emitter.w;
    let core_span = tube(eye, ray, a, along, len, width, -CORE_BEHIND * width, far);
    var core = vec3<f32>(0.0);
    if core_span.y > core_span.x {
        let step = (core_span.y - core_span.x) / f32(CORE_STEPS);
        for (var i = 0u; i < CORE_STEPS; i = i + 1u) {
            let x = eye + ray * (core_span.x + (f32(i) + 0.5) * step);
            let along_x = dot(x - a, along);
            let off = length(x - (a + along * clamp(along_x, 0.0, len))) / width;
            if off < 1.0 {
                let v = (len - clamp(along_x, 0.0, len)) / (len + capsule.scale.w);
                let texel = textureSampleLevel(core_texture, core_sampler, vec2<f32>(0.5 + 0.5 * off, v), 0.0);
                core += coloured(texel) * smoothstep(-CORE_BEHIND * width, 0.0, along_x);
            }
        }
        core *= step / (CORE_DEPTH * width);
    }
    core *= capsule.scale.x;

    // The glow: a shell of glowing haze around the blade, which the ray
    // steps through. Its density at a point is JA's glow texture by the
    // distance from the blade's line, over `0.65` of a sprite radius: JA's
    // sprites stood that far apart, so seen from the side the shell adds up
    // to their sum. Seen down the blade, the ray crosses more of the shell,
    // and the shell rounds over the blade's ends. Behind the emitter the
    // haze fades out within `GLOW_BEHIND` radii, so none reaches into the
    // hilt. The steps stop at what the depth prepass holds nearer.
    let r = capsule.tip.w;
    let back = -GLOW_BEHIND * r;
    let span = tube(eye, ray, a, along, len, r, back, far);
    var glow = vec3<f32>(0.0);
    if span.y > span.x {
        let step = (span.y - span.x) / f32(GLOW_STEPS);
        for (var i = 0u; i < GLOW_STEPS; i = i + 1u) {
            let x = eye + ray * (span.x + (f32(i) + 0.5) * step);
            let along_x = dot(x - a, along);
            let off = length(x - (a + along * clamp(along_x, 0.0, len))) / r;
            if off < 1.0 {
                let texel = textureSampleLevel(glow_texture, glow_sampler, vec2<f32>(0.5 + 0.5 * off, 0.5), 0.0);
                glow += coloured(texel) * smoothstep(back, 0.0, along_x);
            }
        }
        glow *= step / (0.65 * r);
    }
    glow *= capsule.scale.y;

    // Each part is depth tested on its own (`Part`).
    let glow_part = capsule.part.x > 1.5;
    // Each is tested where the ray enters its tube, so the depth test hides
    // it behind what is nearer even when the prepass is empty.
    let entry = select(core_span, span, glow_part);
    let shown = select(t, entry.x, entry.y > entry.x) - 0.002;
    let clip = position_world_to_clip(eye + ray * max(shown, 1.0e-3));
    let colour = select(core, glow, glow_part);
    return Shaded(vec4<f32>(colour, 1.0), clip.z / clip.w);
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
