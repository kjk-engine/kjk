// The tables of a calculated sky (`tables.rs`), each made only when what it
// holds has changed:
//
// SKY_THROUGH (`through`): how much of a sun's light the air lets through,
//                          by height and by the sun's height.
// SKY_BOUNCED (`bounced`): the light that the air scattered more than once.
// SKY_VIEW    (`view`):    the light from every way around the eye, of both
//                          suns, with the ground beyond the area.
// SKY_MOOD    (`mood`):    that light pulled to the colours of the sky file.

import kjk::sky_air::{
    Air, PI, dust_phase, gas_phase, luma, medium_at, ray_end, through_at, through_uv, view_way,
};

@group(0) @binding(0) var<uniform> air: Air;
@group(0) @binding(1) var out_tex: texture_storage_2d<rgba16float, write>;
@if(SKY_BOUNCED || SKY_VIEW) @group(0) @binding(2) var clamped: sampler;
@if(SKY_BOUNCED || SKY_VIEW) @group(0) @binding(3) var through_tex: texture_2d<f32>;
@if(SKY_VIEW) @group(0) @binding(4) var bounced_tex: texture_2d<f32>;
@if(SKY_MOOD) @group(0) @binding(2) var view_tex: texture_2d<f32>;

@if(SKY_BOUNCED || SKY_VIEW)
/// How much of the light of a sun with the cosine `mu` to straight up reaches
/// `radius`, none when the planet is in between.
fn sun_through(radius: f32, mu: f32) -> vec3<f32> {
    let lit = textureSampleLevel(through_tex, clamped, through_uv(air, radius, mu), 0.0).rgb;
    let ratio = air.planet.x / radius;
    let edge = -sqrt(max(1.0 - ratio * ratio, 0.0));
    // The sun goes down over its own width.
    return lit * smoothstep(edge - 0.005, edge + 0.005, mu);
}

@if(SKY_THROUGH)
@compute @workgroup_size(8, 8, 1)
fn through(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(out_tex);
    if any(id.xy >= size) { return; }
    let at = through_at(air, vec2<f32>(id.xy) / vec2<f32>(size - 1u));
    let reach = ray_end(air, at.x, at.y).x;
    let steps = 40u;
    var lost = vec3<f32>(0.0);
    for (var i = 0u; i < steps; i++) {
        let t = reach * (f32(i) + 0.5) / f32(steps);
        let radius = sqrt(at.x * at.x + t * t + 2.0 * at.x * t * at.y);
        lost += medium_at(air, radius - air.planet.x).lost;
    }
    // The first row lies on the ground, where a card's rounding decides whether
    // the ray ends at once. It says that no light is lost, which is not the
    // physical value, because the sky files are tuned on it.
    let kept = select(exp(-lost * reach / f32(steps)), vec3<f32>(1.0), id.y == 0u);
    textureStore(out_tex, id.xy, vec4<f32>(kept, 1.0));
}

@if(SKY_BOUNCED)
@compute @workgroup_size(8, 8, 1)
fn bounced(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(out_tex);
    if any(id.xy >= size) { return; }
    let uv = vec2<f32>(id.xy) / vec2<f32>(size - 1u);
    let sun_mu = uv.x * 2.0 - 1.0;
    let radius = mix(air.planet.x + 0.01, air.planet.y - 0.01, uv.y);
    let sun = vec3<f32>(sqrt(max(1.0 - sun_mu * sun_mu, 0.0)), sun_mu, 0.0);
    var once = vec3<f32>(0.0);
    var again = vec3<f32>(0.0);
    let ways = 64u;
    let steps = 20u;
    for (var w = 0u; w < ways; w++) {
        // Ways spread evenly over the sphere.
        let up = 1.0 - (2.0 * f32(w) + 1.0) / f32(ways);
        let turn = f32(w) * 2.39996323;
        let across = sqrt(max(1.0 - up * up, 0.0));
        let way = vec3<f32>(across * cos(turn), up, across * sin(turn));
        let end = ray_end(air, radius, way.y);
        let step_km = end.x / f32(steps);
        var left = vec3<f32>(1.0);
        for (var i = 0u; i < steps; i++) {
            let t = (f32(i) + 0.5) * step_km;
            let place = vec3<f32>(0.0, radius, 0.0) + way * t;
            let r = length(place);
            let m = medium_at(air, r - air.planet.x);
            let scattered = m.gas + m.dust + m.high;
            let kept = exp(-m.lost * step_km);
            let share = left * (1.0 - kept) / max(m.lost, vec3<f32>(1e-6));
            again += share * scattered;
            once += share * scattered * sun_through(r, dot(place / r, sun)) / (4.0 * PI);
            left *= kept;
        }
        if end.y > 0.5 {
            let place = vec3<f32>(0.0, radius, 0.0) + way * end.x;
            let normal = normalize(place);
            let facing = max(dot(normal, sun), 0.0);
            once += left * sun_through(air.planet.x + 0.001, dot(normal, sun)) * facing
                * air.ground.rgb / PI;
        }
    }
    once /= f32(ways);
    again /= f32(ways);
    // Every further bounce adds the same share of the last one.
    textureStore(out_tex, id.xy, vec4<f32>(once / max(1.0 - again, vec3<f32>(0.02)), 1.0));
}

@if(SKY_VIEW)
fn bounced_light(radius: f32, mu: f32) -> vec3<f32> {
    let size = vec2<f32>(textureDimensions(bounced_tex));
    let height = (radius - air.planet.x) / (air.planet.y - air.planet.x);
    let uv = clamp(vec2<f32>(mu * 0.5 + 0.5, height), vec2<f32>(0.0), vec2<f32>(1.0));
    return textureSampleLevel(bounced_tex, clamped, (uv * (size - 1.0) + 0.5) / size, 0.0).rgb;
}

@if(SKY_VIEW)
/// The light of a sun at the top of the air, from its light at the ground:
/// the sky file gives what the area shows, and the air has taken its share
/// of it. A sun near the horizon would need an endless light, so its share
/// is held to a tenth at least.
fn over_air(light: vec3<f32>, way: vec3<f32>) -> vec3<f32> {
    return light / max(sun_through(air.planet.x + 0.001, way.y), vec3<f32>(0.1));
}

@if(SKY_VIEW)
@compute @workgroup_size(8, 8, 1)
fn view(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(out_tex);
    if any(id.xy >= size) { return; }
    let way = view_way((vec2<f32>(id.xy) + 0.5) / vec2<f32>(size));
    let radius = air.planet.x + air.planet.z;
    let end = ray_end(air, radius, way.y);
    let suns = array<vec3<f32>, 2>(
        over_air(air.sun1.rgb, air.sun1_way.xyz) * air.sun1_way.w,
        over_air(air.sun2.rgb, air.sun2_way.xyz) * air.sun2_way.w,
    );
    let sun_ways = array<vec3<f32>, 2>(air.sun1_way.xyz, air.sun2_way.xyz);
    var gas_phases: array<f32, 2>;
    var dust_phases: array<f32, 2>;
    var high_phases: array<f32, 2>;
    for (var s = 0u; s < 2u; s++) {
        let cosine = dot(way, sun_ways[s]);
        gas_phases[s] = gas_phase(cosine);
        dust_phases[s] = mix(dust_phase(cosine, air.dust_absorb.w), dust_phase(cosine, air.coarse.y), air.coarse.x);
        high_phases[s] = dust_phase(cosine, air.coarse.z);
    }
    let steps = 40u;
    var left = vec3<f32>(1.0);
    var light = vec3<f32>(0.0);
    var before = 0.0;
    for (var i = 0u; i < steps; i++) {
        // Short steps near the eye, where the dust is.
        let share = (f32(i) + 1.0) / f32(steps);
        let after = end.x * share * share;
        let step_km = after - before;
        let place = vec3<f32>(0.0, radius, 0.0) + way * (before + 0.4 * step_km);
        before = after;
        let r = length(place);
        let m = medium_at(air, r - air.planet.x);
        let kept = exp(-m.lost * step_km);
        var source = vec3<f32>(0.0);
        for (var s = 0u; s < 2u; s++) {
            let mu = dot(place / r, sun_ways[s]);
            source += suns[s]
                * (sun_through(r, mu) * (m.gas * gas_phases[s] + m.dust * dust_phases[s] + m.high * high_phases[s])
                    + bounced_light(r, mu) * (m.gas + m.dust + m.high));
        }
        light += left * source * (1.0 - kept) / max(m.lost, vec3<f32>(1e-6));
        left *= kept;
    }
    if end.y > 0.5 {
        let normal = normalize(vec3<f32>(0.0, radius, 0.0) + way * end.x);
        var fallen = vec3<f32>(0.0);
        for (var s = 0u; s < 2u; s++) {
            let mu = dot(normal, sun_ways[s]);
            fallen += suns[s] * (sun_through(air.planet.x + 0.001, mu) * max(mu, 0.0)
                + PI * bounced_light(air.planet.x, mu));
        }
        light += left * fallen * air.ground.rgb / PI;
    }
    textureStore(out_tex, id.xy, vec4<f32>(light * air.planet.w, 1.0));
}

@if(SKY_MOOD)
fn row_mean(row: u32, size: vec2<u32>) -> vec3<f32> {
    var sum = vec3<f32>(0.0);
    for (var i = 0u; i < 16u; i++) {
        sum += textureLoad(view_tex, vec2<u32>((i * size.x) / 16u, row), 0).rgb;
    }
    return sum / 16.0;
}

@if(SKY_MOOD)
/// The sky's light at the height of `row` where no sun is near: its darkest.
fn row_least(row: u32, size: vec2<u32>) -> vec3<f32> {
    var least = vec3<f32>(1e9);
    for (var i = 0u; i < 16u; i++) {
        let light = textureLoad(view_tex, vec2<u32>((i * size.x) / 16u, row), 0).rgb;
        least = select(least, light, luma(light) < luma(least));
    }
    return least;
}

@if(SKY_MOOD)
/// `wanted` over `is`, a step of `strength` of the way there.
fn pull(is: vec3<f32>, wanted: vec3<f32>, strength: f32) -> vec3<f32> {
    let ratio = clamp(wanted / max(is, vec3<f32>(1e-5)), vec3<f32>(0.02), vec3<f32>(50.0));
    return pow(ratio, vec3<f32>(strength));
}

@if(SKY_MOOD)
@compute @workgroup_size(8, 8, 1)
fn mood(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(out_tex);
    if any(id.xy >= size) { return; }
    let up = view_way((vec2<f32>(id.xy) + 0.5) / vec2<f32>(size)).y;
    var light = textureLoad(view_tex, id.xy, 0).rgb;
    if up < 0.0 && air.reach.z > 0.0 {
        let over = textureLoad(view_tex, vec2<u32>(id.x, size.y / 2u + 3u), 0).rgb;
        light = mix(light, over, exp(asin(max(up, -1.0)) / air.reach.z));
    }
    // The two colours say what the sky shows straight up and just over the
    // horizon. The rest of the sky keeps its own shape between them.
    let to_top = pull(row_mean(size.y - 1u, size), air.top.rgb, air.top.w);
    let to_horizon = pull(row_mean(size.y / 2u + 8u, size), air.horizon.rgb, air.horizon.w);
    let low = exp(-abs(asin(clamp(up, -1.0, 1.0))) / max(air.reach.x, 1e-3));
    let high = pow(saturate(up), air.reach.y);
    let tint = exp(log(to_top) * high * (1.0 - low) + log(to_horizon) * low);
    // Light well over the sky's own, close to a sun, keeps its own colour.
    let around = row_mean(id.y, size);
    let glare = smoothstep(1.5, 6.0, luma(light) / max(luma(around), 1e-5));
    let own = light;
    light *= mix(tint, vec3<f32>(luma(tint)), glare);
    let raised = air.zenith.w * smoothstep(air.zenith_from.x, air.zenith_from.y, asin(clamp(up, -1.0, 1.0)));
    if raised > 0.0 {
        // The clear sky goes to the colour. What the suns scatter around them
        // comes on top in its own colour, the more of it the brighter it is.
        let least = row_least(id.y, size);
        let clear = max(least * tint, vec3<f32>(1e-6));
        let high_up = exp(mix(log(clear), log(max(air.zenith.rgb, vec3<f32>(1e-6))), raised));
        let more = max(own - least, vec3<f32>(0.0)) * luma(tint);
        let bright = luma(more) / luma(clear);
        let fierce = bright / (bright + 1.5);
        let kept = mix(luma(high_up) / luma(clear), 1.0, fierce);
        // Weak scattered light keeps the hue of the sky it lies on.
        let faint = high_up * (luma(more) / luma(high_up));
        light = high_up + mix(faint, more, bright / (bright + 0.2)) * kept;
    }
    textureStore(out_tex, id.xy, vec4<f32>(light, 1.0));
}
