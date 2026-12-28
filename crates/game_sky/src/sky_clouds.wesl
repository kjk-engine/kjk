// The clouds of a calculated sky as they are read (`clouds.rs`): the thick
// ones out of round pictures of the whole sky, and the flat, high layer
// worked out for each way. Lengths are kilometres, z is up as in the game,
// and light is linear.
//
// The pictures hold answers and no colours: how strongly a cloud answers each
// sun, the sky and the land. The colours are multiplied in here, so light
// that changes shows at once.

const PI: f32 = 3.14159265;
const PLANET_KM: f32 = 6360.0;

struct CloudsNow {
    // The way toward each sun, w 1 when there is one.
    sun1_way: vec4<f32>,
    sun2_way: vec4<f32>,
    // Each sun's light on the clouds, w the two pictures that are shown.
    sun1: vec4<f32>,
    sun2: vec4<f32>,
    // The land's light, w how far the second picture has taken over.
    land: vec4<f32>,
    // The mean light of the whole sky and of its high part. w how thick the
    // flat layer is, and how high.
    sky: vec4<f32>,
    high: vec4<f32>,
    // How far the clouds have come since each picture was made, less the way
    // the eye went. w how far the eye is east and north of the area's middle.
    gone1: vec4<f32>,
    gone2: vec4<f32>,
    // The flat layer: xy how far it has moved (in repeats), z its repeat, w
    // the way of its streaks (radians).
    thin: vec4<f32>,
    // x where the air hides most of a cloud, or 0 while no picture is
    // finished, y how much of the flat layer
    // stands on the sun's side alone.
    air: vec4<f32>,
}

/// The parts of `CloudsNow` in the texture that carries it.
const NOW_TEXELS: u32 = 11u;

fn clouds_now(packed: texture_2d<f32>) -> CloudsNow {
    var now: CloudsNow;
    now.sun1_way = textureLoad(packed, vec2<u32>(0u, 0u), 0);
    now.sun2_way = textureLoad(packed, vec2<u32>(1u, 0u), 0);
    now.sun1 = textureLoad(packed, vec2<u32>(2u, 0u), 0);
    now.sun2 = textureLoad(packed, vec2<u32>(3u, 0u), 0);
    now.land = textureLoad(packed, vec2<u32>(4u, 0u), 0);
    now.sky = textureLoad(packed, vec2<u32>(5u, 0u), 0);
    now.high = textureLoad(packed, vec2<u32>(6u, 0u), 0);
    now.gone1 = textureLoad(packed, vec2<u32>(7u, 0u), 0);
    now.gone2 = textureLoad(packed, vec2<u32>(8u, 0u), 0);
    now.thin = textureLoad(packed, vec2<u32>(9u, 0u), 0);
    now.air = textureLoad(packed, vec2<u32>(10u, 0u), 0);
    return now;
}

/// A way of Bevy's space with z up.
fn z_up(way: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(way.x, -way.z, way.y);
}

fn y_up(way: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(way.x, way.z, -way.y);
}

fn cloud_phase(c: f32, g: f32) -> f32 {
    let q = 1.0 + g * g - 2.0 * g * c;
    return (1.0 - g * g) / (4.0 * PI * q * sqrt(q));
}

/// How far along a ray from the ground the height `h` is reached.
fn cloud_reach(way: vec3<f32>, h: f32) -> f32 {
    let a = dot(way.xy, way.xy) / (2.0 * PLANET_KM) + 1e-9;
    return (-way.z + sqrt(max(way.z * way.z + 4.0 * a * h, 0.0))) / (2.0 * a);
}

/// The way that a place of a round picture holds, w 0 outside the sky. More
/// pixels go to the horizon.
fn picture_way(uv: vec2<f32>) -> vec4<f32> {
    let q = uv * 2.0 - 1.0;
    let r = length(q);
    let held = min(r, 1.0);
    let angle = 0.5 * PI * (1.5 * held - 0.5 * held * held);
    let side = sin(angle) / max(r, 1e-5);
    // A little past the rim, so that a filtered read at the horizon is whole.
    return vec4<f32>(q.x * side, q.y * side, cos(angle), select(0.0, 1.0, r <= 1.01));
}

fn picture_uv(way: vec3<f32>) -> vec2<f32> {
    let x = acos(clamp(way.z, 0.0, 1.0)) / (0.5 * PI);
    let r = (3.0 - sqrt(max(9.0 - 8.0 * x, 0.0))) * 0.5;
    return normalize(way.xy + vec2<f32>(1e-7)) * min(r, 1.0) * 0.5 + 0.5;
}

struct Answers {
    // How strongly the cloud answers each sun and the sky, and what shows
    // through it.
    light: vec4<f32>,
    // x the air in front of it, y half its answer to the land.
    more: vec4<f32>,
}

/// Where a picture holds the piece of cloud that is seen at `way` now. The
/// smooth distance keeps neighbouring pieces together.
fn moved_uv(near: texture_2d_array<f32>, linear: sampler, way: vec3<f32>, layer: i32, gone: vec3<f32>) -> vec2<f32> {
    let nearness = max(textureSampleLevel(near, linear, picture_uv(way), layer, 0.0).x, 0.004);
    return picture_uv(normalize(way / nearness - gone));
}

fn thick_clouds(
    now: CloudsNow,
    lights: texture_2d_array<f32>,
    mores: texture_2d_array<f32>,
    near: texture_2d_array<f32>,
    linear: sampler,
    way: vec3<f32>,
) -> Answers {
    if now.air.x <= 0.0 {
        // No picture is finished yet.
        return Answers(vec4<f32>(0.0, 0.0, 0.0, 1.0), vec4<f32>(0.0));
    }
    let layer1 = i32(now.sun1.w + 0.5);
    let layer2 = i32(now.sun2.w + 0.5);
    let uv1 = moved_uv(near, linear, way, layer1, now.gone1.xyz);
    let uv2 = moved_uv(near, linear, way, layer2, now.gone2.xyz);
    return Answers(
        mix(textureSampleLevel(lights, linear, uv1, layer1, 0.0), textureSampleLevel(lights, linear, uv2, layer2, 0.0), now.land.w),
        mix(textureSampleLevel(mores, linear, uv1, layer1, 0.0), textureSampleLevel(mores, linear, uv2, layer2, 0.0), now.land.w),
    );
}

/// How thick the flat layer is `q` kilometres from the area's middle: one
/// read. The texture holds the pattern in four strips, one a channel, and
/// each strip has a texel of its neighbours at both ends.
fn thin_at(pattern: texture_2d<f32>, wrapping: sampler, thin: vec4<f32>, q: vec2<f32>) -> f32 {
    let c = cos(thin.w);
    let s = sin(thin.w);
    let at = vec2<f32>(c * q.x + s * q.y, c * q.y - s * q.x) / thin.z - thin.xy;
    let strip = fract(at.y) * 4.0;
    let channel = min(u32(strip), 3u);
    let rows = f32(textureDimensions(pattern).y);
    let v = ((strip - f32(channel)) * (rows - 2.0) + 1.0) / rows;
    return textureSampleLevel(pattern, wrapping, vec2<f32>(at.x, v), 0.0)[channel];
}

/// The flat layer at `way`, rgb its light and w what shows through. `air` is
/// the clear sky's light there.
fn thin_clouds(now: CloudsNow, pattern: texture_2d<f32>, wrapping: sampler, way: vec3<f32>, air: vec3<f32>) -> vec4<f32> {
    if now.sky.w <= 0.0 || way.z <= 0.0 || now.air.x <= 0.0 {
        return vec4<f32>(0.0, 0.0, 0.0, 1.0);
    }
    let t = cloud_reach(way, now.high.w);
    let q = vec2<f32>(now.gone1.w, now.gone2.w) + way.xy * t;
    let sunward = dot(normalize(way.xy + vec2<f32>(1e-5)), normalize(now.sun1_way.xy + vec2<f32>(1e-5)));
    let side = mix(1.0, smoothstep(-0.55, 0.75, sunward), now.air.y);
    let slant = max(way.z + t / PLANET_KM, 0.09);
    let thick = now.sky.w * side;
    let tau = thin_at(pattern, wrapping, now.thin, q) * thick * exp(-t * t / 2600.0);
    let up1 = max(now.sun1_way.z, 0.12);
    let hop = now.sun1_way.xy / length(now.sun1_way.xy + vec2<f32>(1e-5)) * min(0.35 / up1, 2.2) * 0.5;
    let shade = (thin_at(pattern, wrapping, now.thin, q + hop * 0.5) + thin_at(pattern, wrapping, now.thin, q + hop * 1.5))
        * 0.5 * thick * 0.55;
    let c1 = dot(way, now.sun1_way.xyz);
    let c2 = dot(way, now.sun2_way.xyz);
    let shade1 = shade / up1;
    let shade2 = shade / max(now.sun2_way.z, 0.12);
    let answer1 = (0.72 * cloud_phase(c1, 0.78) + 0.28 * cloud_phase(c1, -0.1)) * exp(-shade1) + 0.075 * exp(-0.18 * shade1);
    let answer2 = (0.72 * cloud_phase(c2, 0.78) + 0.28 * cloud_phase(c2, -0.1)) * exp(-shade2) + 0.075 * exp(-0.18 * shade2);
    let light = now.sun1.rgb * answer1 + now.sun2.rgb * answer2 + now.high.rgb * 0.75;
    let through = exp(-tau / slant * 0.55);
    let haze = 1.0 - exp(-pow(t / (now.air.x * 1.5), 1.3));
    return vec4<f32>(mix(light, air, haze) * (1.0 - through), through);
}

/// What a thick cloud shows of all the light around it.
fn thick_light(now: CloudsNow, answers: Answers, air: vec3<f32>) -> vec3<f32> {
    return now.sun1.rgb * answers.light.x + now.sun2.rgb * answers.light.y + now.sky.rgb * answers.light.z
        + now.land.rgb * (answers.more.y * 2.0) + air * answers.more.x;
}
