// A river's current (`water_files::Liquid::current_mps`): the water's
// waves and foam run downstream with it. The main shader sets the current
// at its pixel (`river_set_at`) before it draws a see-through river, and the
// waves' and the foam's samplers (`odyssey_water.wesl`) read their patterns
// where the current has carried them from (`river_taps`). A pixel of any
// other water has no current, and its patterns stay as they were.
//
// The current runs along the way the original's texture scrolls on the
// mesh: the liquid names it as a share along the texture's U and V. A
// pattern carried by a current that turns would tear, so each pattern rides
// the current for one cycle of `RIVER_CYCLE_S` seconds and starts again.
// Two copies ride half a cycle apart, and the one nearer the end of its
// ride fades out.

import bevy_pbr::render::forward_io::VertexOutput;
import kjk::odyssey_water_field::{water_body, water_liquid_of, water_point};

const RIVER_CYCLE_S: f32 = 2.4;

// The current at the pixel drawn now, in metres a second along X and Z.
var<private> river_current: vec2<f32>;

// Sets the current at `in`'s pixel from the body of water under it, with the
// screen's rates of change of its place (`dp1`, `dp2`) and of its texture's
// UV (`duv1`, `duv2`).
fn river_set_at(in: VertexOutput, dp1: vec3<f32>, dp2: vec3<f32>, duv1: vec2<f32>, duv2: vec2<f32>) {
    river_current = vec2<f32>(0.0);
    river_ripples_share = 0.0;
    let at = water_point(in.world_position.xz);
    let body = water_body(at.body);
    if abs(body.info.x - in.world_position.y) > 0.5 {
        return;
    }
    let current = water_liquid_of(body).current;
    if current.x <= 0.0 {
        return;
    }
    let raw = in.world_normal;
    let normal = select(vec3<f32>(0.0, 1.0, 0.0), normalize(raw), dot(raw, raw) > 1e-8);
    // The ways in which U and V grow on the surface.
    let dp2perp = cross(normal, dp2);
    let dp1perp = cross(dp1, normal);
    let grow_u = (dp2perp * duv1.x + dp1perp * duv2.x).xz;
    let grow_v = (dp2perp * duv1.y + dp1perp * duv2.y).xz;
    let way = grow_u / max(length(grow_u), 1e-6) * current.y + grow_v / max(length(grow_v), 1e-6) * current.z;
    if dot(way, way) < 1e-6 {
        return;
    }
    river_current = normalize(way) * current.x;
    river_ripples_share = current.w;
}

// Where the current has carried the two copies of a pattern from, at the
// clock's `t` seconds (`a` and `b`, metres to take from the place read),
// and how much each counts (`weights`).
struct RiverTaps {
    a: vec2<f32>,
    b: vec2<f32>,
    weights: vec2<f32>,
}

fn river_taps(t: f32) -> RiverTaps {
    if dot(river_current, river_current) < 1e-8 {
        return RiverTaps(vec2<f32>(0.0), vec2<f32>(0.0), vec2<f32>(1.0, 0.0));
    }
    let cycle_a = t / RIVER_CYCLE_S;
    let cycle_b = cycle_a + 0.5;
    let ride_a = fract(cycle_a);
    let ride_b = fract(cycle_b);
    // Each new ride starts the pattern somewhere else, so it does not pulse.
    let jump_a = vec2<f32>(17.31, 7.13) * fract(floor(cycle_a) * 0.618);
    let jump_b = vec2<f32>(11.71, 23.9) * fract(floor(cycle_b) * 0.618);
    let w = 1.0 - abs(2.0 * ride_a - 1.0);
    return RiverTaps(
        river_current * (ride_a * RIVER_CYCLE_S) + jump_a,
        river_current * (ride_b * RIVER_CYCLE_S) + jump_b,
        vec2<f32>(w, 1.0 - w),
    );
}

// The current at the pixel drawn now (metres a second along X and Z).
fn river_now() -> vec2<f32> {
    return river_current;
}

// How strongly the original texture's ripples show on the river drawn now
// (`Liquid::current_ripples`).
var<private> river_ripples_share: f32;

// `colour` (linear) with the original's ripples over it, as dark and light
// flecks that scroll with the original's own scroll. A water mesh holds its
// bump map where the diffuse would be, and Classic draws its ripples from
// the bump's heights, its red channel: `texel` is the bump at the pixel and
// `mean` the whole bump's mean. A pixel of water with no current keeps
// `colour`.
fn river_ripples(colour: vec3<f32>, texel: vec3<f32>, mean: vec3<f32>) -> vec3<f32> {
    if river_ripples_share <= 0.0 || dot(river_current, river_current) < 1e-8 {
        return colour;
    }
    // The hollows of the bump show as dark flecks with crisp edges and its
    // crests a little lighter, as Classic's reflection shows them.
    let rise = (texel.r - mean.r) / max(mean.r, 0.05);
    let fleck = smoothstep(0.03, 0.16, -rise);
    let crest = smoothstep(0.04, 0.2, rise);
    return colour * (1.0 - river_ripples_share * 0.7 * fleck) * (1.0 + river_ripples_share * 0.3 * crest);
}
