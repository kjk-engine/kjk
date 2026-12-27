// Screen-space reflections on see-through water: pools, rivers, fountains
// and see-through liquids. They draw in the transparent pass, after the
// reflection pass (`ssr.wesl`) has run, so each marches its own rays through
// the depth pyramid (`ssr_march.wesl`) and reads what it mirrors from the
// copy of the frame that it already reads for what it shows through. That
// copy holds the opaque surfaces with their own reflections, and none of
// the transparent pass: not the water itself, its foam, its particles or
// the falls' sheets. With MSAA the depth prepass is multisampled, and the
// reflection pass, which makes the depth pyramid, does not run, so the water
// keeps its cube map.

@if(DEPTH_PREPASS && VIEW_TRANSMISSION_TEXTURE && !MULTISAMPLED) import bevy_pbr::render::mesh_view_bindings::{
    depth_prepass_texture, view, view_transmission_sampler, view_transmission_texture
};
@if(DEPTH_PREPASS && VIEW_TRANSMISSION_TEXTURE && !MULTISAMPLED) import kjk::odyssey_bindings::{SSR_BIT, lights};
@if(DEPTH_PREPASS && VIEW_TRANSMISSION_TEXTURE && !MULTISAMPLED) import kjk::ssr_march::{
    MARCH_HIDDEN, MARCH_HIT, MarchThickness, MarchView, march
};

@if(DEPTH_PREPASS && VIEW_TRANSMISSION_TEXTURE && !MULTISAMPLED) {

// The depth pyramid (`hiz.rs`). Every material binds it, and only
// see-through water in an area with water files reads it.
@group(constants::MATERIAL_BIND_GROUP) @binding(70) var hiz_texture: texture_2d<f32>;

// What the water mirrors from the screen. `weight` is 0 where the screen
// holds nothing the ray meets, and `hidden` is true where the ray meets a
// face that the screen does not hold, such as the underside of a bridge.
struct WaterMirror {
    colour: vec3<f32>,
    weight: f32,
    hidden: bool,
}

// Whether the reflections are on: under Enhanced lighting with the
// screen-space reflections set to anything but off.
fn water_mirror_on() -> bool {
    return (lights.enhanced & SSR_BIT) != 0u;
}

// What the water at `world`, with the normal `n`, mirrors toward the eye
// along `v_dir`, from `cam_dist` metres away. A reflected ray never dips
// below the horizon, as the sea's do.
fn water_mirror(world: vec3<f32>, n: vec3<f32>, v_dir: vec3<f32>, cam_dist: f32) -> WaterMirror {
    var out = WaterMirror(vec3<f32>(0.0), 0.0, false);
    var dir = reflect(-v_dir, n);
    dir.y = max(dir.y, 0.012);
    dir = normalize(dir);
    let origin = world + vec3<f32>(0.0, 0.02 + cam_dist * 0.001, 0.0);
    let vp = view.main_pass_viewport;
    let space = MarchView(
        view.clip_from_world,
        vec4<f32>(
            view.clip_from_view[3][2],
            view.clip_from_view[2][2],
            select(0.0, 1.0, view.clip_from_view[3][3] < 0.5),
            1e-6,
        ),
        vp,
    );
    let hit = march(
        depth_prepass_texture,
        hiz_texture,
        space,
        origin,
        dir,
        80.0,
        0.15,
        MarchThickness(0.3, 0.03, 3.0, false),
        64u,
    );
    if hit.kind == MARCH_HIDDEN {
        out.hidden = true;
        return out;
    }
    if hit.kind != MARCH_HIT {
        return out;
    }
    let size = max(vp.zw, vec2<f32>(1.0));
    let texel = clamp(vp.xy + hit.uv * size, vp.xy + 0.5, vp.xy + size - 0.5);
    let whole = max(vec2<f32>(textureDimensions(view_transmission_texture)), vec2<f32>(1.0));
    let seen = textureSampleLevel(view_transmission_texture, view_transmission_sampler, texel / whole, 0.0).rgb;
    let edge = smoothstep(0.0, 0.08, min(hit.uv.x, 1.0 - hit.uv.x))
        * smoothstep(0.0, 0.10, min(hit.uv.y, 1.0 - hit.uv.y));
    out.colour = clamp(seen, vec3<f32>(0.0), vec3<f32>(4.0));
    out.weight = edge * (1.0 - smoothstep(48.0, 80.0, hit.t));
    return out;
}
}
