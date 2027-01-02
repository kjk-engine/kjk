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
//
// A solid surface has no material here (`prepass_material.rs`). A new read of
// the material needs its switch in `main_shader::PREPASS_MATERIAL_READS`.

import bevy_pbr::prepass::io::VertexOutput;
@if(PREPASS_FRAGMENT && !(COMPUTE_SHADOW_RAYS && NORMAL_PREPASS && MOTION_VECTOR_PREPASS)) import bevy_pbr::prepass::io::FragmentOutput;
import bevy_pbr::render::mesh_view_bindings::view;
import bevy_pbr::render::mesh_functions::get_tag;
@if(COMPUTE_SHADOW_RAYS && PREPASS_FRAGMENT && NORMAL_PREPASS && MOTION_VECTOR_PREPASS) import bevy_pbr::render::mesh_functions::get_world_from_local;
@if(MOTION_VECTOR_PREPASS) import bevy_pbr::prepass::bindings::previous_view_uniforms;
@if(SAND_RELIEF) import kjk::sand_relief::{sand_bed, sand_depth, sand_normal, sand_found, sand_floor, sand_is_deep, sand_raised, sand_rise_slope};
@if(DOORWAY) import kjk::odyssey_doorway::{hidden_by_doorway};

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

@if(COMPUTE_SHADOW_RAYS && PREPASS_FRAGMENT && NORMAL_PREPASS && MOTION_VECTOR_PREPASS) {
const SR_HAS_LIGHTMAP: u32 = 8u;
const SR_STATIC: u32 = 16u;
const SR_UNLIT: u32 = 32u;
const SR_SHADOWED: u32 = 1024u;
const SR_ROOM: u32 = 2048u;
const SR_PROBED: u32 = 32768u;
const SR_LAMP_TEXELS: u32 = 65536u;
const SR_DARK_UNLIT: u32 = 131072u;
const SR_WATER: u32 = 4194304u;
const SR_ON_TOP: u32 = 8388608u;
const SR_OPAQUE_WATER: u32 = 1073741824u;
const SR_VIS_ROOMS: u32 = 128u;
const SR_OWNER_TAG: u32 = 0x80000000u;
const SR_CASTERS: u32 = 32u;
const SR_UNTAGGED_REACH: f32 = 0.3;

// Prefix of `odyssey_bindings.wesl::ShadowList` up to `casters`, bound at
// `MATERIAL_BIND_GROUP` binding 8 (already present on `OdysseyMaterial`) so
// untagged meshes resolve their owner from the exact mesh origin as inline
// `odyssey.wesl` does.
struct PrepassGpuCaster {
    sphere: vec4<f32>,
    lights: vec4<u32>,
    unseen: vec4<u32>,
    tiles: vec4<u32>,
}

struct PrepassShadowList {
    debug: u32,
    count: u32,
    box_count: u32,
    tile_count: u32,
    low: u32,
    rays: u32,
    reach: vec4<f32>,
    box_reach: vec4<f32>,
    casters: array<PrepassGpuCaster, 32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(8) var<storage, read> prepass_shadows: PrepassShadowList;

// Bit layout matching `shadow_rays.wesl::SURF_*`:
const SURF_VALID: u32 = 0x80000000u;
const SURF_ROOM: u32 = 0x40000000u;
const SURF_SHADOWED: u32 = 0x20000000u;
const SURF_UNLIT: u32 = 0x10000000u;
const SURF_FLAG27: u32 = 0x08000000u;
const SURF_HAS_NORMAL: u32 = 0x04000000u;
const SURF_FRONT_FACING: u32 = 0x02000000u;
const SURF_OPAQUE_WATER: u32 = 0x01000000u;
const SURF_ID_MASK: u32 = 0x000fffffu;

struct SurfaceIdFragmentOutput {
    @location(0) normal: vec4<f32>,
    @location(1) motion_vector: vec2<f32>,
    @location(2) surface_id: u32,
@if(UNCLIPPED_DEPTH_ORTHO_EMULATION)
    @builtin(frag_depth) frag_depth: f32,
}

fn prepass_untagged_owner(origin: vec3<f32>) -> u32 {
    var owner = SURF_ID_MASK;
    var best = 1e9;
    let nc = min(prepass_shadows.count, SR_CASTERS);
    for (var c = 0u; c < nc; c++) {
        let caster = prepass_shadows.casters[min(c, SR_CASTERS - 1u)];
        let apart = length(origin - caster.sphere.xyz);
        if apart < caster.sphere.w + SR_UNTAGGED_REACH && apart < best {
            best = apart;
            owner = caster.lights.w;
        }
    }
    return select(owner, SURF_ID_MASK, owner >= SURF_ID_MASK);
}

fn pack_shadow_surface_id(in: VertexOutput, front: bool) -> u32 {
    let is_room = (params.flags & SR_ROOM) != 0u;
    let shadowed = (params.flags & SR_SHADOWED) != 0u;
    let is_unlit = (params.flags & SR_UNLIT) != 0u;
    let is_opaque_water = (params.flags & SR_OPAQUE_WATER) != 0u;
    var flag27 = false;
    if is_room && is_unlit {
        var raw_self = params.self_illum.rgb;
        if params.slot != 0u {
            let moving = animated[min(params.slot, ANIMATED_SLOTS - 1u)];
            raw_self = select(raw_self, moving.illum_alpha.rgb, moving.uv.z > 0.5);
        }
        let self_bright = max(raw_self.r, max(raw_self.g, raw_self.b)) > 0.05;
        // Exact match to `odyssey.wesl::rt_direct_on` exclusions (`OPAQUE_WATER`
        // depends on `MODERN_WATER_BIT` and is passed separately via `SURF_OPAQUE_WATER`;
        // `SHORE_WATER` is intentionally NOT excluded).
        flag27 = ((params.flags & (SR_LAMP_TEXELS | SR_WATER | SR_ON_TOP | SR_PROBED)) != 0u) || self_bright;
    } else if !is_unlit {
        let enhanced_foliage = is_room
            && (params.flags & PUNCH_THROUGH) != 0u
            && (params.flags & SR_HAS_LIGHTMAP) == 0u
            && (params.flags & SR_DARK_UNLIT) == 0u;
        flag27 = (params.flags & SR_STATIC) != 0u && !enhanced_foliage;
    }
@if(VERTEX_NORMALS) {
    let has_normal = dot(in.world_normal, in.world_normal) > 1e-8;
} @else {
    let has_normal = false;
}
@if(VERTEX_OUTPUT_INSTANCE_INDEX) {
    let raw_tag = get_tag(in.instance_index);
} @else {
    let raw_tag = 0u;
}
    var id20 = SURF_ID_MASK;
    if is_room {
        let clean = raw_tag & ~NEAR_CUT_TAG;
        let room = select(SR_VIS_ROOMS, clean - 1u, clean != 0u && (clean & SR_OWNER_TAG) == 0u);
        id20 = min(room, SR_VIS_ROOMS);
    } else if (raw_tag & SR_OWNER_TAG) != 0u {
        let owner = raw_tag & ~(SR_OWNER_TAG | NEAR_CUT_TAG);
        id20 = select(owner, SURF_ID_MASK, owner >= SURF_ID_MASK);
    } else if !is_unlit && shadowed && prepass_shadows.count > 0u {
@if(VERTEX_OUTPUT_INSTANCE_INDEX) {
        let origin = get_world_from_local(in.instance_index)[3].xyz;
        id20 = prepass_untagged_owner(origin);
}
    }
    return SURF_VALID
        | select(0u, SURF_ROOM, is_room)
        | select(0u, SURF_SHADOWED, shadowed)
        | select(0u, SURF_UNLIT, is_unlit)
        | select(0u, SURF_FLAG27, flag27)
        | select(0u, SURF_HAS_NORMAL, has_normal)
        | select(0u, SURF_FRONT_FACING, front)
        | select(0u, SURF_OPAQUE_WATER, is_opaque_water)
        | id20;
}
}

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
@if(DOORWAY) {
    // A shadow map's view is not the camera, so it keeps the whole surface.
    if view.clip_from_view[3][3] == 0.0 && hidden_by_doorway(in.world_position.xyz) {
        discard;
    }
}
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
@if(COMPUTE_SHADOW_RAYS)
    @location(2) surface_id: u32,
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
    // The alpha marks the pixel as sand (`SAND_MARK` in `odyssey.wesl`), or as
    // sand far under the floor's mesh (`SAND_DEEP`).
    let mark = select(1.0 / 3.0, 2.0 / 3.0, sand_is_deep(point.xz));
    out.normal = vec4<f32>(sand_normal(point.xz, sand_raised(bed, slope)) * 0.5 + 0.5, mark);
}
@if(MOTION_VECTOR_PREPASS) {
    let now = view.unjittered_clip_from_world * vec4<f32>(point, 1.0);
    let then = previous_view_uniforms.unjittered_clip_from_world * vec4<f32>(point, 1.0);
    out.motion_vector = (now.xy / now.w - then.xy / then.w) * vec2<f32>(0.5, -0.5);
}
@if(COMPUTE_SHADOW_RAYS && NORMAL_PREPASS && MOTION_VECTOR_PREPASS) {
    out.surface_id = pack_shadow_surface_id(in, front);
}
    return out;
}
} @else {
@if(COMPUTE_SHADOW_RAYS && PREPASS_FRAGMENT && NORMAL_PREPASS && MOTION_VECTOR_PREPASS) {
@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) front: bool) -> SurfaceIdFragmentOutput {
    // Before the cut, so the slopes are taken where every fragment runs.
    let normal = seen_normal(in, front);
    cut(in, front);
    var out: SurfaceIdFragmentOutput;
    out.normal = vec4<f32>(normal * 0.5 + vec3<f32>(0.5), 1.0);
@if(UNCLIPPED_DEPTH_ORTHO_EMULATION) {
    out.frag_depth = in.unclipped_depth;
}
    let now = view.unjittered_clip_from_world * in.world_position;
    let then = previous_view_uniforms.unjittered_clip_from_world * in.previous_world_position;
    out.motion_vector = (now.xy / now.w - then.xy / then.w) * vec2<f32>(0.5, -0.5);
    out.surface_id = pack_shadow_surface_id(in, front);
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
}
