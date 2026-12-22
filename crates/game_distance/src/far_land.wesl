// The land beyond an area (`lib.rs`), and the landmarks on it. It has no
// texture of its own. The suns and the soft light come from the sky, and the
// haze is the one that the area's own surfaces take
// (`kjk::lighting::fog_share`), in the colour of the calculated sky.

import bevy_pbr::render::forward_io::VertexOutput;
import bevy_pbr::render::mesh_view_bindings::view;
import kjk::lighting::fog_share;
import kjk::sky_air::view_uv;
import kjk::tone::{decode_22, encode_22};

struct Land {
    // The way toward each sun (Bevy space), and its linear light on a surface
    // that faces it.
    way1: vec4<f32>,
    sun1: vec4<f32>,
    way2: vec4<f32>,
    sun2: vec4<f32>,
    // rgb the soft light (linear), w 1 when the main pass is linear.
    soft: vec4<f32>,
    // As the area's surfaces have them (`OdysseyParams`).
    fog_color: vec4<f32>,
    fog_range: vec4<f32>,
    // x 1 when there is a calculated sky.
    more: vec4<f32>,
    // xy the length of the small and the large ripples, z how steep they are,
    // w the wind's turn from east (game space).
    sand: vec4<f32>,
    // x how much the haze on the horizon covers, y where it begins, z where
    // it is complete, w its height (`distance_file::Horizon`).
    horizon: vec4<f32>,
    // x the height of the plain, yz the metres over which the haze goes from
    // the area's colour to the sky's, w how strong the wind's streaks are.
    plain: vec4<f32>,
    // rgb the plain's own colour (linear), w how much of the haze rock takes.
    ground: vec4<f32>,
    // rgb the beds of rock from the lowest up (stored levels), w the height
    // of each one's upper end over the plain.
    beds: array<vec4<f32>, 6>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> land: Land;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var sky_tex: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var sky_sampler: sampler;

fn hash(p: vec2<f32>) -> f32 {
    var h = (bitcast<u32>(i32(p.x)) * 0x9e3779b1u) ^ (bitcast<u32>(i32(p.y)) * 0x85ebca77u);
    h = (h ^ (h >> 15u)) * 0x2c1b3c6du;
    h = (h ^ (h >> 12u)) * 0x297a2d39u;
    return f32((h ^ (h >> 15u)) & 0xffffu) / 65535.0;
}

fn noise(p: vec2<f32>) -> f32 {
    let cell = floor(p);
    let f = p - cell;
    let t = f * f * (3.0 - 2.0 * f);
    return mix(
        mix(hash(cell), hash(cell + vec2<f32>(1.0, 0.0)), t.x),
        mix(hash(cell + vec2<f32>(0.0, 1.0)), hash(cell + vec2<f32>(1.0, 1.0)), t.x),
        t.y,
    );
}

// How far a ripple of `length` leans at `run` metres along the wind: a long
// back and a short lee side. 0 where a pixel is too large to show it.
fn lean(run: f32, length: f32, pixel: f32) -> f32 {
    let phase = fract(run / length);
    let slope = select(-3.0, 1.0, phase < 0.75) * smoothstep(0.0, 0.12, phase)
        * smoothstep(0.0, 0.12, abs(phase - 0.75)) * smoothstep(0.0, 0.12, 1.0 - phase);
    return slope * smoothstep(0.30, 0.10, pixel / length);
}

// Ribs and gullies `across` metres wide: x and y the way their side leans
// (Bevy space: x and z), z 0 in a gully and 1 on a rib. They fade into their
// average before a pixel gets as large as they are.
fn ribs(at: vec2<f32>, across: f32, pixel: f32) -> vec3<f32> {
    let shown = smoothstep(0.55, 0.22, pixel / across);
    if shown <= 0.0 {
        return vec3<f32>(0.0, 0.0, 0.5);
    }
    let q = at / across;
    let here = abs(noise(q) - 0.5) * 2.0;
    let x = abs(noise(q + vec2<f32>(0.12, 0.0)) - 0.5) * 2.0;
    let z = abs(noise(q + vec2<f32>(0.0, 0.12)) - 0.5) * 2.0;
    return vec3<f32>(vec2<f32>(x - here, z - here) / 0.12 * shown, mix(0.5, min(here * 1.6, 1.0), shown));
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let at = in.world_position.xyz;
    let from_eye = at - view.world_position;
    let distance = length(from_eye);
    var normal = normalize(in.world_normal);
    // The size of a pixel on the ground, longer where the view grazes it.
    let grazing = max(dot(normal, -from_eye / distance), 0.25);
    let pixel = distance * 0.0012 / sqrt(grazing);
    let stone = in.color.a;
    let sand = 1.0 - stone;
    // Along the wind and across it, on the ground (Bevy space: z is -north).
    let blows = vec2<f32>(cos(land.sand.w), -sin(land.sand.w));
    let run = dot(at.xz, blows);
    let across = dot(at.xz, vec2<f32>(-blows.y, blows.x));
    let bend = noise(vec2<f32>(run, across) / 61.0);
    let patchy = noise(vec2<f32>(run, across) / 143.0 + 7.0);
    let steep = land.sand.z * sand * mix(0.45, 1.0, smoothstep(0.2, 0.6, patchy)) * normal.y;
    let small = lean(run + 26.0 * bend, land.sand.x, pixel);
    let large = lean(run + 60.0 * patchy + 11.0 * bend, land.sand.y, pixel);
    let tilt = steep * (0.7 * small + large) * 0.5;
    normal = normalize(normal - vec3<f32>(blows.x, 0.0, blows.y) * tilt);
    // The wind's streaks run along it.
    let fine = (noise(vec2<f32>(run / 95.0, across / 9.0)) - 0.5) * smoothstep(9.0, 3.0, pixel);
    let wide = (noise(vec2<f32>(run / 420.0, across / 62.0)) - 0.5) * smoothstep(60.0, 20.0, pixel);
    let streaks = 1.0 + land.plain.w * sand * (1.2 * fine + 1.8 * wide);
    var own = in.color.rgb;
    var shade = 1.0;
    if stone > 0.01 {
        let dot_m = distance * 0.0012;
        // Beds of rock, each at one height everywhere: a few broad ones, and
        // thin ones between them. Each fades before a pixel is as large.
        let high = at.y - land.plain.x + 7.0 * (noise(at.xz / 310.0) - 0.5);
        let top = max(land.beds[5].w, 1.0);
        let level = select(high, fract(high / top) * top, high > top);
        let edge = 1.0 + dot_m;
        var bed = land.beds[0].rgb;
        for (var n = 1u; n < 6u; n++) {
            bed = mix(bed, land.beds[n].rgb, smoothstep(-edge, edge, level - land.beds[n - 1u].w));
        }
        // Above the cap the beds begin again.
        bed = mix(land.beds[5].rgb, bed, select(1.0, smoothstep(0.0, 2.0 * edge, level), high > top));
        let thin = (noise(vec2<f32>(high / 6.5, 3.0)) - 0.5) * smoothstep(0.8, 0.35, dot_m / 6.5);
        let thinner = (noise(vec2<f32>(high / 3.1, 9.0)) - 0.5) * smoothstep(0.8, 0.35, dot_m / 3.1);
        // Gullies wander on their way down.
        let wander = 11.0 * vec2<f32>(noise(vec2<f32>(at.x + at.z, at.y) / 37.0), noise(vec2<f32>(at.x - at.z, at.y + 90.0) / 41.0));
        let broad = ribs(at.xz + wander, 46.0, dot_m);
        let narrow = ribs(at.xz + wander * 0.6, 19.0, dot_m);
        let steep = 1.0 - normal.y * normal.y;
        let lean_xz = (0.55 * broad.xy + 0.42 * narrow.xy) * steep * stone;
        normal = normalize(normal - vec3<f32>(lean_xz.x, -0.5 * (thin + thinner) * steep, lean_xz.y));
        shade = mix(1.0, (0.62 + 0.52 * broad.z) * (0.78 + 0.40 * narrow.z), steep * stone);
        own = mix(own, bed * (1.0 + 0.75 * thin + 0.55 * thinner), stone);
    }
    let albedo = decode_22(own) * streaks * shade;
    var light = land.sun1.rgb * max(dot(normal, land.way1.xyz), 0.0)
        + land.sun2.rgb * max(dot(normal, land.way2.xyz), 0.0);
    // The soft light of the sky from above, and the sand's own light from
    // below on a steep face.
    let up = 0.5 + 0.5 * normal.y;
    let flat_light = land.sun1.rgb * max(land.way1.y, 0.0) + land.sun2.rgb * max(land.way2.y, 0.0);
    light += land.soft.rgb * up + flat_light * land.ground.rgb * (1.0 - up);
    let colour = albedo * light;

    let low = exp(-max(at.y - land.plain.x, 0.0) / max(land.horizon.w, 1.0));
    let far = smoothstep(land.horizon.y, land.horizon.z, distance);
    let on_horizon = land.horizon.x * far * low;
    let share = fog_share(land.fog_range, land.fog_color.w, distance) * mix(1.0, land.ground.w, max(stone, smoothstep(12.0, 50.0, at.y - land.plain.x)));
    let amount = 1.0 - (1.0 - share) * (1.0 - on_horizon);
    // The haze has the area's own colour close by, and that of the sky just
    // over the horizon far away.
    var haze = land.fog_color.rgb;
    if land.more.x > 0.5 {
        let high = clamp(from_eye.y / distance, 0.008, 0.022);
        let way = normalize(vec3<f32>(from_eye.x, high * distance, from_eye.z));
        let sky = textureSampleLevel(sky_tex, sky_sampler, view_uv(way), 0.0).rgb;
        haze = mix(haze, encode_22(clamp(sky, vec3<f32>(0.0), vec3<f32>(1.0))), smoothstep(land.plain.y, land.plain.z, distance));
    }
    let seen = mix(encode_22(clamp(colour, vec3<f32>(0.0), vec3<f32>(1.0))), haze, amount);
    if land.soft.w > 0.5 {
        return vec4<f32>(decode_22(seen), 1.0);
    }
    return vec4<f32>(seen, 1.0);
}
