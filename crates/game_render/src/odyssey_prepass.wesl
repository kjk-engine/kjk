// An Odyssey mesh drawn before the main pass, into a camera's depth and
// motion when it resolves frames over time (`temporal`).
//
// The main pass tests against this depth, so a surface covers exactly what
// its main pass draws. An opaque surface covers all of itself, except where
// it discards alpha 0 (`CUT_ZERO_ALPHA`, as `odyssey.wesl` does). A motion
// proxy (`MOTION_PROXY`, `motion_proxy`) covers where its surface is solid.
// Each writes how far it moved on the screen since the last frame. While the
// camera has ambient occlusion (`ambient_occlusion`), each also writes its
// normal.

import bevy_pbr::prepass::io::VertexOutput;
@if(PREPASS_FRAGMENT) import bevy_pbr::prepass::io::FragmentOutput;
import bevy_pbr::render::mesh_view_bindings::view;
import bevy_pbr::render::mesh_functions::get_tag;
@if(MOTION_VECTOR_PREPASS) import bevy_pbr::prepass::bindings::previous_view_uniforms;
@if(SAND_RELIEF) import kjk::sand_relief::{sand_bed, sand_depth, sand_normal, sand_found, sand_floor, sand_raised, sand_rise_slope};

// As `odyssey.wesl` has them.
struct OdysseyParams {
    tint: vec4<f32>,
    self_illum: vec4<f32>,
    ambient: vec4<f32>,
    diffuse: vec4<f32>,
    world_ambient: vec4<f32>,
    fog_color: vec4<f32>,
    fog_range: vec4<f32>,
    uv_offset: vec2<f32>,
    flags: u32,
    slot: u32,
    glow: vec4<f32>,
}

struct Animated {
    illum_alpha: vec4<f32>,
    uv: vec4<f32>,
    sides: vec4<f32>,
}

// Flags: see `material.rs`.
const OPAQUE_ALPHA: u32 = 2u;
const ENVMAP: u32 = 4u;
const VERTEX_ALPHA: u32 = 64u;
const OPAQUE_TEXTURE: u32 = 256u;
// As `odyssey.wesl` has them (`material::PUNCH_THROUGH_CUT`).
const PUNCH_THROUGH: u32 = 2097152u;
const PUNCH_THROUGH_CUT: f32 = 0.35;

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> params: OdysseyParams;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var base_texture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var base_sampler: sampler;
// As `odyssey.wesl` has it (`material::ANIMATED_SLOTS`).
const ANIMATED_SLOTS: u32 = 1024u;
@group(constants::MATERIAL_BIND_GROUP) @binding(9) var<storage, read> animated: array<Animated, 1024>;

// The alpha `odyssey.wesl` draws a fragment with. It is the texture's alpha
// (read at its slot's offset), times the tint's and the slot's, times the
// vertex's where the surface fades by it. An env-mapped texture's alpha is
// its shine's mask, not coverage.
//
// The texture is read with the view's mip bias, as the main pass reads it.
// Under TAA and the upscalers the bias is -1 or less, so the main pass reads
// a sharper mip level than an unbiased read would. Read without the bias,
// the prepass covered texels that the main pass then discarded. The main
// pass drew nothing there and nothing behind passed the depth test, so the
// clear colour (the area's fog colour) showed through. Tatooine's shrubs
// looked white because of it (issues 443 and 515).
fn coverage(in: VertexOutput) -> f32 {
    let moving = animated[min(params.slot, ANIMATED_SLOTS - 1u)];
    let tint = params.tint.a * moving.illum_alpha.a;
@if(VERTEX_UVS_A) {
    let uv = in.uv + params.uv_offset + moving.uv.xy;
} @else {
    let uv = vec2<f32>(0.0);
}
    var texel = textureSampleBias(base_texture, base_sampler, uv, view.mip_bias).a;
    if (params.flags & OPAQUE_TEXTURE) != 0u {
        texel = 1.0;
    }
    var alpha = select(texel * tint, tint, (params.flags & ENVMAP) != 0u);
    alpha = select(alpha, 1.0, (params.flags & OPAQUE_ALPHA) != 0u);
@if(VERTEX_COLORS) {
    if (params.flags & VERTEX_ALPHA) != 0u {
        alpha = alpha * in.color.a;
    }
}
    return alpha;
}

// As `odyssey.wesl` has them: the own body that the first-person view looks
// from is cut away near the eye (`near_cut`).
const NEAR_CUT_TAG: u32 = 0x40000000u;
const NEAR_CUT_ALL: f32 = 0.13;
const NEAR_CUT_SIDE: f32 = 0.22;
const NEAR_CUT_CONE: f32 = 0.5736;
const NEAR_CUT_ALL_SQ: f32 = NEAR_CUT_ALL * NEAR_CUT_ALL;
const NEAR_CUT_SIDE_SQ: f32 = NEAR_CUT_SIDE * NEAR_CUT_SIDE;
const NEAR_CUT_CONE_SQ: f32 = NEAR_CUT_CONE * NEAR_CUT_CONE;

// Whether the fragment at `position` of the mesh drawn as `instance_index`
// is cut away, as `odyssey.wesl`'s `near_cut` says. A shadow map's view has
// no perspective or stands at its light, so it keeps the whole body.
fn near_cut(instance_index: u32, position: vec3<f32>) -> bool {
    if (get_tag(instance_index) & NEAR_CUT_TAG) == 0u || view.clip_from_view[3][3] != 0.0 {
        return false;
    }
    let offset = position - view.world_position;
    let dist_sq = dot(offset, offset);
    if dist_sq >= NEAR_CUT_SIDE_SQ {
        return false;
    }
    if dist_sq < NEAR_CUT_ALL_SQ {
        return true;
    }
    let ahead = dot(offset, -view.world_from_view[2].xyz);
    return ahead < 0.0 || ahead * ahead < NEAR_CUT_CONE_SQ * dist_sq;
}

// Leaves out what the surface's main pass does not draw. A solid
// surface that is neither near the first-person eye nor two-sided keeps no
// discard at all, so the early depth test stays on.
fn cut(in: VertexOutput, front: bool) {
@if(NEAR_CUT && VERTEX_OUTPUT_INSTANCE_INDEX) {
    let cut_away = near_cut(in.instance_index, in.world_position.xyz);
} @else {
    let cut_away = false;
}
@if(TWO_SIDED) {
    let moving = animated[min(params.slot, ANIMATED_SLOTS - 1u)];
    let side_off = select(moving.sides.y, moving.sides.x, front) <= 0.0;
} @else {
    let side_off = false;
}
@if(MOTION_PROXY) {
    if coverage(in) < f32(constants::PROXY_SOLID_PERMILLE) / 1000.0 || cut_away || side_off {
        discard;
    }
} @else {
@if(CUT_ZERO_ALPHA) {
    let alpha = coverage(in);
@if(A2C_PREPASS) {
    let sharpened = clamp(
        (alpha - PUNCH_THROUGH_CUT) / max(fwidth(alpha), 1e-4) + 0.5,
        0.0,
        1.0,
    );
    if cut_away || side_off || alpha == 0.0 || ((params.flags & PUNCH_THROUGH) != 0u && sharpened < 1.0) {
        discard;
    }
} @else {
    if cut_away || side_off || alpha == 0.0 || ((params.flags & PUNCH_THROUGH) != 0u && alpha <= PUNCH_THROUGH_CUT) {
        discard;
    }
}
} @else {
@if(NEAR_CUT || TWO_SIDED) {
    if cut_away || side_off {
        discard;
    }
}
}
}
}

@if(NORMAL_PREPASS) {
// The normal of the side the camera sees, for ambient occlusion
// (`ambient_occlusion`). A mesh without normals takes its face's own, from
// the slopes of its position over the screen. A face seen from behind (a
// mesh drawn from both sides) takes its normal turned round.
fn seen_normal(in: VertexOutput, front: bool) -> vec3<f32> {
    let flat = cross(dpdy(in.world_position.xyz), dpdx(in.world_position.xyz));
    let to_eye = view.world_position - in.world_position.xyz;
    var normal = select(flat, -flat, dot(flat, to_eye) < 0.0);
@if(VERTEX_NORMALS) {
    if dot(in.world_normal, in.world_normal) > 1e-8 {
        normal = select(-in.world_normal, in.world_normal, front);
    }
}
    return normalize(normal);
}
}

@if(SAND_RELIEF) {
// The sand's depth where the trace through the face meets it
// (`sand_relief.wesl`), so a boot sinks behind a crest. Its normal and
// motion are that point's too.
@if(!NORMAL_PREPASS && !MOTION_VECTOR_PREPASS) {
struct SandOut {
    @builtin(frag_depth) depth: f32,
}
}
@if(NORMAL_PREPASS && !MOTION_VECTOR_PREPASS) {
struct SandOut {
    @location(0) normal: vec4<f32>,
    @builtin(frag_depth) depth: f32,
}
}
@if(!NORMAL_PREPASS && MOTION_VECTOR_PREPASS) {
struct SandOut {
    @location(1) motion_vector: vec2<f32>,
    @builtin(frag_depth) depth: f32,
}
}
@if(NORMAL_PREPASS && MOTION_VECTOR_PREPASS) {
struct SandOut {
    @location(0) normal: vec4<f32>,
    @location(1) motion_vector: vec2<f32>,
    @builtin(frag_depth) depth: f32,
}
}
@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) front: bool) -> SandOut {
    let slope = sand_rise_slope(in.world_position.xyz);
@if(NORMAL_PREPASS) {
    let bed = sand_floor(sand_bed(in.world_position.xyz), in.world_normal, slope);
} @else {
    let bed = sand_raised(sand_bed(in.world_position.xyz), -slope);
}
    let point = sand_found(in.world_position.xyz, bed);
    cut(in, front);
    var out: SandOut;
    out.depth = sand_depth(point);
@if(NORMAL_PREPASS) {
    // The alpha marks the pixel as sand (`SAND_MARK` in `odyssey.wesl`).
    out.normal = vec4<f32>(sand_normal(point.xz, sand_raised(bed, slope)) * 0.5 + 0.5, 1.0 / 3.0);
}
@if(MOTION_VECTOR_PREPASS) {
    let now = view.unjittered_clip_from_world * vec4<f32>(point, 1.0);
    let then = previous_view_uniforms.clip_from_world * vec4<f32>(point, 1.0);
    out.motion_vector = (now.xy / now.w - then.xy / then.w) * vec2<f32>(0.5, -0.5);
}
    return out;
}
} @else {
@if(PREPASS_FRAGMENT) {
@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) front: bool) -> FragmentOutput {
@if(NORMAL_PREPASS) {
    // Before the cut, so the slopes are taken where every fragment runs.
    let normal = seen_normal(in, front);
}
    cut(in, front);
    var out: FragmentOutput;
@if(NORMAL_PREPASS) {
    out.normal = vec4<f32>(normal * 0.5 + vec3<f32>(0.5), 1.0);
}
@if(UNCLIPPED_DEPTH_ORTHO_EMULATION) {
    out.frag_depth = in.unclipped_depth;
}
@if(MOTION_VECTOR_PREPASS) {
    // Where it is now, unjittered, less where it was. The screen's span is
    // 2 in clip space and 1 in texture space, whose y runs down.
    let now = view.unjittered_clip_from_world * in.world_position;
    let then = previous_view_uniforms.unjittered_clip_from_world * in.previous_world_position;
    out.motion_vector = (now.xy / now.w - then.xy / then.w) * vec2<f32>(0.5, -0.5);
}
    return out;
}
} @else {
// A prepass of depth alone.
@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) front: bool) {
    cut(in, front);
}
}
}
