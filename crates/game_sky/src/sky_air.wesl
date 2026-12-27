// The air of a calculated sky (`tables.rs`), shared by the passes that make
// its tables. Lengths are in kilometres, and light is linear.
//
// The method is Hillaire's, "A Scalable and Production Ready Sky and
// Atmosphere Rendering Technique" (EGSR 2020). It is written from the paper.

const PI: f32 = 3.14159265;

struct Air {
    // rgb the gas's scattering per km at the ground, w its height scale.
    gas: vec4<f32>,
    // rgb the dust's scattering per km at the ground, w its height scale.
    dust: vec4<f32>,
    // rgb the dust's absorption per km at the ground, w how much it scatters
    // forward (Henyey-Greenstein's g).
    dust_absorb: vec4<f32>,
    // rgb the ozone's absorption per km at its thickest.
    ozone: vec4<f32>,
    // x the planet's radius, y the air's top, z the eye's height over the
    // ground, w how bright the sky is against the suns' light.
    planet: vec4<f32>,
    // rgb the colour of the ground beyond the area (linear).
    ground: vec4<f32>,
    // The way toward each sun (Bevy space), w 1 when there is one, and its
    // light on a surface at the ground that faces it, times pi.
    sun1_way: vec4<f32>,
    sun1: vec4<f32>,
    sun2_way: vec4<f32>,
    sun2: vec4<f32>,
    // rgb a colour straight up and near the horizon (linear), w how far the
    // sky is pulled to it.
    top: vec4<f32>,
    horizon: vec4<f32>,
    // x how high over the horizon its colour reaches (radians), y how far
    // down from straight up the top's colour reaches (a power), z how far
    // below the horizon dust hides the ground (radians), w spare.
    reach: vec4<f32>,
    // rgb a colour high up (linear), w how far the sky is pulled to it.
    zenith: vec4<f32>,
    // x and y from what height on, and where that pull is whole (radians).
    zenith_from: vec4<f32>,
    // x the share of the dust's light that coarse grains scatter, y how far
    // forward they do, z how far forward the high dust does.
    coarse: vec4<f32>,
    // rgb the high dust's scattering per km where it is thickest, w that
    // height (km).
    high: vec4<f32>,
    // rgb the high dust's absorption there, w how far above and below it ends.
    high_absorb: vec4<f32>,
}

struct Medium {
    gas: vec3<f32>,
    dust: vec3<f32>,
    high: vec3<f32>,
    // What is lost to scattering and absorption together.
    lost: vec3<f32>,
}

fn medium_at(air: Air, height: f32) -> Medium {
    let h = max(height, 0.0);
    let gas = air.gas.rgb * exp(-h / air.gas.w);
    let thin = exp(-h / air.dust.w);
    let dust = air.dust.rgb * thin;
    let ozone = air.ozone.rgb * max(0.0, 1.0 - abs(h - 25.0) / 15.0);
    let veil = max(0.0, 1.0 - abs(h - air.high.w) / air.high_absorb.w);
    let high = air.high.rgb * veil;
    let lost = gas + dust + air.dust_absorb.rgb * thin + ozone + (high + air.high_absorb.rgb * veil);
    return Medium(gas, dust, high, lost);
}

/// How far a ray from `radius` with the cosine `mu` to straight up goes to
/// the sphere `sphere` around the planet's middle, or -1 when it misses it.
fn to_sphere(radius: f32, mu: f32, sphere: f32) -> f32 {
    let half_b = radius * mu;
    // As a product of sums, so that small heights keep their digits.
    let c = (radius - sphere) * (radius + sphere);
    let found = half_b * half_b - c;
    if found < 0.0 {
        return -1.0;
    }
    let root = sqrt(found);
    let near = -half_b - root;
    let far = -half_b + root;
    return select(select(-1.0, far, far > 0.0), near, near > 0.0);
}

/// How much farther a ray goes in the air, and whether it ends at the ground.
fn ray_end(air: Air, radius: f32, mu: f32) -> vec2<f32> {
    let ground = to_sphere(radius, mu, air.planet.x);
    if ground > 0.0 {
        return vec2<f32>(ground, 1.0);
    }
    return vec2<f32>(max(to_sphere(radius, mu, air.planet.y), 0.0), 0.0);
}

/// Where the transmittance table holds a height and a cosine to straight up
/// (Bruneton's mapping, which spends its texels near the horizon).
fn through_uv(air: Air, radius: f32, mu: f32) -> vec2<f32> {
    let top = air.planet.y;
    let bottom = air.planet.x;
    let whole = sqrt((top - bottom) * (top + bottom));
    let rho = sqrt(max((radius - bottom) * (radius + bottom), 0.0));
    let reach = max(to_sphere(radius, mu, top), 0.0);
    let nearest = top - radius;
    let farthest = rho + whole;
    return vec2<f32>((reach - nearest) / max(farthest - nearest, 1e-5), rho / whole);
}

/// The height and the cosine that a texel of the transmittance table holds.
fn through_at(air: Air, uv: vec2<f32>) -> vec2<f32> {
    let top = air.planet.y;
    let bottom = air.planet.x;
    let whole = sqrt((top - bottom) * (top + bottom));
    let rho = whole * uv.y;
    let radius = sqrt(rho * rho + bottom * bottom);
    let nearest = top - radius;
    let farthest = rho + whole;
    let reach = nearest + uv.x * (farthest - nearest);
    let mu = select((whole * whole - rho * rho - reach * reach) / (2.0 * radius * reach), 1.0, reach <= 0.0);
    return vec2<f32>(radius, clamp(mu, -1.0, 1.0));
}

/// Where the view's table holds a way: x its turn about straight up, y its
/// height over the horizon, with most texels near the horizon.
fn view_uv(way: vec3<f32>) -> vec2<f32> {
    let up = asin(clamp(way.y, -1.0, 1.0)) / (0.5 * PI);
    let turn = atan2(way.z, way.x) / (2.0 * PI);
    return vec2<f32>(fract(turn), 0.5 + 0.5 * sign(up) * sqrt(abs(up)));
}

/// The way that a point of the view's table holds.
fn view_way(uv: vec2<f32>) -> vec3<f32> {
    let from_middle = 2.0 * uv.y - 1.0;
    let up = sign(from_middle) * from_middle * from_middle * 0.5 * PI;
    let turn = uv.x * 2.0 * PI;
    return vec3<f32>(cos(up) * cos(turn), sin(up), cos(up) * sin(turn));
}

fn gas_phase(cosine: f32) -> f32 {
    return 3.0 / (16.0 * PI) * (1.0 + cosine * cosine);
}

/// Cornette and Shanks's phase of the dust.
fn dust_phase(cosine: f32, g: f32) -> f32 {
    let g2 = g * g;
    let under = max(1.0 + g2 - 2.0 * g * cosine, 1e-4);
    return 3.0 / (8.0 * PI) * (1.0 - g2) * (1.0 + cosine * cosine)
        / ((2.0 + g2) * under * sqrt(under));
}

fn luma(colour: vec3<f32>) -> f32 {
    return dot(colour, vec3<f32>(0.2126, 0.7152, 0.0722));
}
