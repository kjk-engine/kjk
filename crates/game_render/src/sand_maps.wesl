// The sand's maps (`sand_maps.rs`), drawn once when an area with traced sand
// loads: what never changes on the ripples' field, seen from above. The
// field's X runs along the wind and its Y across it. The surface shader reads
// them through `sand_relief.wesl`.

import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput;
import kjk::ground_compose::{PAINTED_CREST, PAINTED_SHADE, SAND_CELLS, SLOPE_RANGE, ground, ground_hash, sand_hash, sand_deposit, sand_form, sand_lines, sand_rise, sand_rise_exact, sand_ripples};
import kjk::gusts::{StrongGust, noise, strong_reach, strong_since};
import kjk::sand_relief::{SUN_RANGE, SUN_TILT, sand_ripple};

// Each sun's way in world space. w is 1 where there is such a sun.
struct Suns {
    ways: array<vec4<f32>, 2>,
}
@group(0) @binding(0) var tops: texture_2d<f32>;
@group(0) @binding(1) var forms: texture_2d<f32>;
@group(0) @binding(2) var smooth_sampler: sampler;
@group(0) @binding(3) var<uniform> suns: Suns;
// The larger mip level that `smaller` halves.
@group(0) @binding(0) var larger: texture_2d<f32>;

fn side_m() -> f32 {
    return f32(textureDimensions(sand_ripples).x) / ground.sand_field.z;
}

// The metres along and across the wind at `at` (from 0 to 1 over a map).
fn place(at: vec2<f32>) -> vec2<f32> {
    return (at - 0.5) * side_m();
}

// The ripples' finished height, at the field's own samples.
@fragment
fn draw_tops(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let size = vec2<f32>(textureDimensions(sand_ripples));
    return vec4<f32>(sand_ripple((floor(in.position.xy) - 0.5 * size) / ground.sand_field.z), 0.0, 0.0, 0.0);
}

// The swells (`sand_form`), and the metres the drawn mesh is raised.
@fragment
fn draw_forms(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let p = place(in.uv);
    let wind = normalize(ground.hex_look.zw);
    let game = ground.sand_field.xy + wind * p.x + vec2<f32>(-wind.y, wind.x) * p.y;
    return vec4<f32>(sand_form(p), sand_rise(game));
}

// The swells' height as the light has it. The strong gusts move it
// (`draw_painted_blown`).
@fragment
fn draw_painted(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    return vec4<f32>(sand_form(place(in.uv)).x, 0.0, 0.0, 0.0);
}

// The raised swells over all the ground they reach.
@fragment
fn draw_rises(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    return vec4<f32>(sand_rise_exact(ground.sand_field.xy + (in.uv - 0.5) * 2.0 * ground.sand_rise[0].z), 0.0);
}

// The random values of the noises' cells.
@fragment
fn draw_cells(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let at = floor(in.position.xy);
    let cell = select(at - SAND_CELLS, at, at < vec2<f32>(0.5 * SAND_CELLS));
    return vec4<f32>(ground_hash(vec2<i32>(cell)), sand_hash(cell), 0.0, 0.0);
}

// The field's own height over `sand_layer.y` and its slope (`sand_deposit`),
// averaged over the texel.
@fragment
fn draw_slopes(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let texel = 0.5 / ground.sand_field.z;
    var sum = vec3<f32>(0.0);
    for (var i = 0; i < 4; i++) {
        sum += sand_deposit(place(in.uv) + texel * (vec2<f32>(vec2<i32>(i % 2, i / 2)) * 2.0 - 1.0));
    }
    sum *= 0.25;
    return vec4<f32>(sum.x / ground.sand_layer.y, sum.yz / SLOPE_RANGE * 0.5 + 0.5, 1.0);
}

// The sand's height with its swell, as `sand_height` has it close to the
// camera with no print in it.
fn still(p: vec2<f32>) -> f32 {
    let uv = p / side_m() + 0.5;
    let form = textureSampleLevel(forms, smooth_sampler, uv, 0.0);
    let top = textureSampleLevel(tops, smooth_sampler, uv + 0.5 / vec2<f32>(textureDimensions(tops)), 0.0).x;
    let edge = max(abs(p.x), abs(p.y));
    return (mix(0.0099 * ground.sand_shape.x, top, form.y) + ground.sand_shape.w * form.x)
        * (1.0 - smoothstep(ground.sand_reach.x, ground.sand_reach.y, edge));
}

fn field_way(way: vec2<f32>) -> vec2<f32> {
    let wind = normalize(ground.hex_look.zw);
    let game = vec2<f32>(way.x, -way.y);
    return vec2<f32>(dot(game, wind), dot(game, vec2<f32>(-wind.y, wind.x)));
}

// How deep a point lies in the ripples' shadow from each sun, for a floor
// tilted `SUN_TILT` away from the sun and as much toward it. The surface
// shader blends the two for its own tilt.
@fragment
fn draw_suns(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let p = place(in.uv);
    let start = still(p);
    var depth = vec4<f32>(-SUN_RANGE);
    for (var s = 0; s < 2; s++) {
        let sun = suns.ways[s];
        if sun.w < 0.5 {
            continue;
        }
        let way = field_way(sun.xz);
        for (var i = 1; i <= 14; i++) {
            let t = f32(i) * 0.009;
            let over = still(p + way * t) - start - t * (sun.y + vec2<f32>(-SUN_TILT, SUN_TILT));
            let deep = (over - 0.001) / (0.003 + 0.012 * t);
            if s == 0 {
                depth = vec4<f32>(max(depth.xy, deep), depth.zw);
            } else {
                depth = vec4<f32>(depth.xy, max(depth.zw, deep));
            }
        }
    }
    return depth / SUN_RANGE * 0.5 + 0.5;
}

// A map's next mip level.
@fragment
fn smaller(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let at = vec2<i32>(in.position.xy) * 2;
    let most = vec2<i32>(textureDimensions(larger)) - 1;
    return 0.25 * (textureLoad(larger, min(at, most), 0)
        + textureLoad(larger, min(at + vec2<i32>(1, 0), most), 0)
        + textureLoad(larger, min(at + vec2<i32>(0, 1), most), 0)
        + textureLoad(larger, min(at + vec2<i32>(1, 1), most), 0));
}

// The ripples that a strong gust makes sink and form again
// (`kjk_game::sand_gust`, which has the same formulas for the feet).

struct Gust {
    strong: StrongGust,
    // xy the field's sample that the kept part starts at, z the field's mean
    // height in its own steps, w the whole field's samples along a side.
    kept: vec4<f32>,
    // x the share of the ripples' change, y the most that a gust moves the edge
    // of a swell's shade, in metres.
    share: vec4<f32>,
}

@group(0) @binding(0) var kept_field: texture_2d<u32>;
@group(0) @binding(1) var<uniform> gust: Gust;

const LIVE_M: f32 = 16.0;
// How far a swept stretch lies over the mean height, in the field's own steps.
const SWEPT: f32 = 1700.0;

fn gust_hash(at: vec2<i32>, salt: i32) -> f32 {
    let n = (bitcast<u32>(at.x) * 1597334677u) ^ (bitcast<u32>(at.y) * 3812015801u) ^ (bitcast<u32>(salt) * 2798796415u);
    var x = n * 747796405u + 2891336453u;
    x = ((x >> ((x >> 28u) + 4u)) ^ x) * 277803737u;
    x = (x >> 22u) ^ x;
    return f32(x >> 8u) / 16777216.0;
}

fn gust_noise(p: vec2<f32>, salt: i32) -> f32 {
    let c = floor(p);
    var u = p - c;
    u = u * u * (3.0 - 2.0 * u);
    let i = vec2<i32>(c);
    return mix(mix(gust_hash(i, salt), gust_hash(i + vec2<i32>(1, 0), salt), u.x),
        mix(gust_hash(i + vec2<i32>(0, 1), salt), gust_hash(i + vec2<i32>(1, 1), salt), u.x), u.y);
}

fn gust_patch(p: vec2<f32>) -> f32 {
    let edge = 1.0 - smoothstep(LIVE_M - 2.5, LIVE_M - 0.7, max(abs(p.x), abs(p.y)));
    let stays = 0.8 * gust_noise(p / vec2<f32>(2.1, 2.4), 463) + 0.2 * gust_noise(p / vec2<f32>(0.35, 1.2), 8);
    let v = 0.58 * gust_noise(p / vec2<f32>(5.0, 4.0), 3608) + 0.27 * gust_noise(p / vec2<f32>(1.7, 1.9), 6)
        + 0.15 * gust_noise(p / vec2<f32>(0.30, 1.3), 5);
    // One wide stretch in the open always goes.
    let off = (p - vec2<f32>(2.65, -2.85)) / vec2<f32>(2.0, 2.7);
    let wide = 1.0 - smoothstep(0.88, 1.01, length(off) + 0.9 * (v - 0.5));
    return edge * max(smoothstep(0.47, 0.61, v) * (1.0 - smoothstep(0.55, 0.67, stays)), wide);
}

fn gust_bend(p: vec2<f32>, part: f32, n: f32) -> vec2<f32> {
    if n < 0.5 {
        return vec2<f32>(0.0);
    }
    let salt = i32(n) * 2;
    let along = 0.068 * (n - 2.0 * floor(n * 0.5)) + 0.05 * (gust_noise(p / vec2<f32>(2.0, 2.4), 40 + salt) - 0.5);
    let across = 0.30 * (gust_noise(p / 3.0, 41 + salt) - 0.5);
    return part * vec2<f32>(along, across);
}

// How much of the old (x), of the new (y) and of the small fresh ripples (z)
// stands. Every stretch of crest has a moment of its own.
fn gust_weights(p: vec2<f32>, part: f32, since: f32) -> vec3<f32> {
    let wander = gust_noise(p / vec2<f32>(0.7, 0.5), 9);
    let wander2 = gust_noise(p / vec2<f32>(0.5, 0.7), 11);
    let any = gust_noise(vec2<f32>(p.x / 0.55 + 1.0 * wander, p.y / 1.10 + 0.8 * wander2), 7);
    let own = clamp((any - 0.12) / 0.76, 0.0, 1.0);
    let sunk = smoothstep(0.0, 3.5, since - 0.8 - 4.5 * own);
    let late = gust_noise(p / vec2<f32>(1.6, 2.2), 10);
    let risen = smoothstep(0.0, 13.0, since - 7.0 - 9.0 * late);
    let inside = smoothstep(0.0, 0.9, part);
    return vec3<f32>((1.0 - risen) * (1.0 - inside) + (1.0 - 0.91 * sunk - 0.09 * risen) * inside, risen, 0.02 * sunk * (1.0 - risen) * inside);
}

// The kept field between its samples, at sample `q` of the whole field.
fn kept_at(q: vec2<f32>) -> f32 {
    let c = floor(q);
    let u = q - c;
    let i = vec2<i32>(c - gust.kept.xy);
    let most = vec2<i32>(textureDimensions(kept_field)) - 1;
    let a = f32(textureLoad(kept_field, clamp(i, vec2<i32>(0), most), 0).r);
    let b = f32(textureLoad(kept_field, clamp(i + vec2<i32>(1, 0), vec2<i32>(0), most), 0).r);
    let d = f32(textureLoad(kept_field, clamp(i + vec2<i32>(0, 1), vec2<i32>(0), most), 0).r);
    let e = f32(textureLoad(kept_field, clamp(i + vec2<i32>(1, 1), vec2<i32>(0), most), 0).r);
    return mix(mix(a, b, u.x), mix(d, e, u.x), u.y);
}

// The ripples' field as the gusts have left it.
@fragment
fn draw_field(in: FullscreenVertexOutput) -> @location(0) u32 {
    let at = floor(in.position.xy);
    let half = 0.5 * vec2<f32>(gust.kept.w);
    let p = (at - half) / ground.sand_field.z;
    let last = strong_since(gust.strong, p.x);
    let n = last.x;
    let part = gust_patch(p) * gust.share.x;
    if n < 0.0 || part <= 0.0 {
        return u32(kept_at(at) + 0.5);
    }
    let share = gust_weights(p, part, last.y);
    let old = kept_at(at + gust_bend(p, part, n) * ground.sand_field.z) - gust.kept.z;
    let new_one = kept_at(at + gust_bend(p, part, n + 1.0) * ground.sand_field.z) - gust.kept.z;
    // A swept stretch has small fresh ripples: the same ones, 3 times finer.
    let q = p * 3.0 / 20.0;
    let finer = abs(q - 2.0 * floor(q * 0.5 + 0.5)) * 20.0 - 10.0;
    let fine = kept_at(at + (finer - p) * ground.sand_field.z) - gust.kept.z;
    return u32(max(gust.kept.z + SWEPT * 50.0 * share.z + old * share.x + new_one * share.y + fine * share.z, 0.0) + 0.5);
}

// The painted shade of the swells as the gusts have left it. The raised mesh
// and the height that the camera's rays meet stay where they are.
// `SandGust::swell_keep` is the game's copy.

// How many gusts blew before the area's first one.
const GUSTS_BEFORE: i32 = 0;

// What the gusts did to one swell of a train at `y` metres across the wind:
// x the metres its edge has moved down the wind, y those its shade's foot has
// moved, z the change of its size, w how sharp its edge became, from 0 to 1.
// Each gust pulls some stretches a part of the way to a new place that is
// never farther than the most, so nothing has to jump back.
fn swell_moved(y: f32, cell: f32, train: i32, last: i32, now: f32) -> vec4<f32> {
    let most = gust.share.y;
    var moved = vec4<f32>(0.0);
    for (var k = 0; k <= last; k++) {
        let salt = 500 + 16 * k + 8 * train;
        var blown = 1.0;
        if k >= GUSTS_BEFORE {
            blown = strong_reach(f32(k - GUSTS_BEFORE), y);
        }
        if k == last {
            blown *= now;
        }
        let pull = 0.65 * blown * smoothstep(0.30, 0.55, gust_noise(vec2<f32>(y / 6.0, cell), salt));
        if pull <= 0.0 {
            continue;
        }
        let edge = clamp(1.55 * gust_noise(vec2<f32>(y / 3.7, cell), salt + 1) - 0.35, -0.35, 1.0)
            + 0.22 * (gust_noise(vec2<f32>(y / 1.1, cell), salt + 2) - 0.5);
        let foot = 1.2 * gust_noise(vec2<f32>(y / 4.5, cell), salt + 3) - 0.3;
        let size = mix(-0.30, 0.22, gust_noise(vec2<f32>(y / 5.0, cell), salt + 4));
        moved = mix(moved, vec4<f32>(most * edge, most * foot, size, 1.0), pull);
    }
    return moved;
}

// `sand_train` for the swell of number `cell`, `f` of the way from its trough,
// as the gusts have moved it. Past 1 it is the shade that reaches over the
// next trough.
fn blown_swell(f: f32, spacing: f32, whole: f32, moved: vec4<f32>) -> vec3<f32> {
    let shade = mix(PAINTED_SHADE.x, PAINTED_SHADE.y, whole);
    let size = min(whole * (1.0 + moved.z), 1.0);
    let back = clamp(1.0 - shade + moved.x / spacing, 0.35, 0.97);
    let long = max(shade + (moved.y - moved.x) / spacing, 0.08);
    if f < back {
        let up = f / back;
        let keep = 1.0 - size * (0.16 * (1.0 - smoothstep(0.04, 0.24, f)) + 0.06 * smoothstep(back - 0.14, back, f));
        return vec3<f32>(size * up * up * (1.35 - 0.35 * up), keep, 0.0);
    }
    let down = max(1.0 - (f - back) / long, 0.0);
    let fall = 1.0 - down;
    let slip = size * smoothstep(0.0, mix(0.04, 0.022, moved.w), fall) * (1.0 - smoothstep(0.45, 0.96, fall));
    return vec3<f32>(size * down * down * (0.70 + 0.30 * down),
        (1.0 - size * mix(0.06, 0.16, fall)) * (1.0 - 0.45 * smoothstep(0.32, 0.80, 1.4 * size * down) * smoothstep(0.0, 0.08, fall)), slip);
}

fn blown_train(run: f32, spacing: f32, size: f32, y: f32, train: i32, last: i32, now: f32) -> vec3<f32> {
    let turn = run / spacing - PAINTED_CREST + 1.0 - mix(PAINTED_SHADE.x, PAINTED_SHADE.y, size);
    let cell = floor(turn);
    let f = turn - cell;
    let own = blown_swell(f, spacing, size, swell_moved(y, cell, train, last, now));
    if f * spacing > gust.share.y {
        return own;
    }
    let before = blown_swell(f + 1.0, spacing, size, swell_moved(y, cell - 1.0, train, last, now));
    return vec3<f32>(max(own.x, before.x), min(own.y, before.y), max(own.z, before.z));
}

fn blown_form(p: vec2<f32>) -> vec3<f32> {
    let still = sand_form(p);
    let last = strong_since(gust.strong, p.x);
    let count = i32(last.x) + GUSTS_BEFORE;
    let inside = 1.0 - smoothstep(26.0, 31.0, max(abs(p.x), abs(p.y)));
    if gust.share.y <= 0.0 || count < 0 || inside <= 0.0 {
        return still;
    }
    // It moves while the sand blows thick, and is done before the air clears.
    let since = last.y - 1.3 * noise(p.y * 0.13 + last.x * 5.3).x;
    let now = select(1.0, smoothstep(0.6, gust.strong.time.w - 2.0, since), last.x >= 0.0);
    let lines = sand_lines(p);
    let large = blown_train(lines.x, 9.4, lines.z, p.y, 0, count, now);
    let small = blown_train(lines.y, 6.3, lines.w, p.y, 1, count, now);
    return mix(still, vec3<f32>(0.8 * large.x + 0.44 * small.x, large.y * small.y, max(large.z, small.z)), inside);
}

// `place` in a pass whose bound field is only the kept part.
fn blown_place(at: vec2<f32>) -> vec2<f32> {
    return (at - 0.5) * gust.kept.w / ground.sand_field.z;
}

@fragment
fn draw_forms_blown(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let p = blown_place(in.uv);
    let wind = normalize(ground.hex_look.zw);
    let game = ground.sand_field.xy + wind * p.x + vec2<f32>(-wind.y, wind.x) * p.y;
    return vec4<f32>(sand_form(p).x, blown_form(p).yz, sand_rise(game));
}

@fragment
fn draw_painted_blown(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    return vec4<f32>(blown_form(blown_place(in.uv)).x, 0.0, 0.0, 0.0);
}
