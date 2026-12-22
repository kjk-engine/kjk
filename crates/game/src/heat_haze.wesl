// A distortion (`heat_haze`), as the executable draws its distortion-class
// models: where the particle's art passes the alpha test (GREATER 0) the
// frame is shown displaced by the executable's ring texture
// (`ring_distort.wesl`).

import bevy_pbr::render::forward_io::VertexOutput;
import bevy_pbr::render::mesh_view_bindings::{view, globals};
import kjk::screen_copy::{on_frame, frame_at};
import kjk::ring_distort::behind_rings;

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var art: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var art_sampler: sampler;

@group(constants::MATERIAL_BIND_GROUP) @binding(2) var<uniform> dune: u32;

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
@if(VERTEX_UVS_A) {
    let uv = in.uv;
} @else {
    let uv = vec2<f32>(0.5);
}
@if(VERTEX_COLORS) {
    let fade = in.color.a;
} @else {
    let fade = 1.0;
}
    let mask = textureSampleBias(art, art_sampler, uv, view.mip_bias).a;
    if dune == 2u {
        let across = 1.0 - abs(uv.x * 2.0 - 1.0);
        let up = 1.0 - uv.y;
        let hot = smoothstep(0.0, 0.7, across) * smoothstep(0.0, 0.15, up) * (1.0 - smoothstep(0.35, 1.0, up));
        if hot < 0.01 { discard; }
        let p = in.world_position.xyz;
        let t = globals.time;
        let y = p.y * 5.0 - t * 14.0;
        let side = (p.x + p.z) * 4.0;
        let curl = sin(side * 1.3 + t * 3.1) + sin(side * 2.7 - y * 0.6);
        let bend = vec2<f32>(sin(y + curl), 0.5 * cos(y * 0.7 + curl * 1.4)) * hot
            * min(0.05 / max(length(p - view.world_position), 1.0), 0.004);
        return vec4<f32>(frame_at(on_frame(in.position.xy) + bend).rgb, 1.0);
    }
    if dune != 0u {
        let ray = in.world_position.xyz - view.world_position;
        let dist = length(ray);
        let hot = smoothstep(25.0,95.0,dist)*(1.0-smoothstep(0.13,0.42,abs(ray.y)/dist));
        if hot < 0.001 { discard; }
        // Angular coordinates keep rising cells in the landscape as the eye turns.
        let dir = ray/dist;
        let q = dir.xz*69.0;
        let t = globals.time;
        let y = dir.y*272.0 - t*3.1;
        let curl = sin(q.x*1.7+q.y*2.2+t*1.4) + sin(q.y*3.2-q.x*1.3-t*1.7);
        let eddy = sin(y+curl+q.x)*0.63 + sin(y*1.83+q.y*1.6+1.6*curl)*0.37;
        let bend = vec2<f32>(0.31*cos(y*0.7+curl),eddy) * hot * 0.00155;
        return vec4<f32>(frame_at(on_frame(in.position.xy)+bend).rgb,1.0);
    }
    if mask * fade <= 0.0 {
        discard;
    }
    return vec4<f32>(behind_rings(on_frame(in.position.xy)).rgb, 1.0);
}
