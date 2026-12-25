// The low rush of sand that a strong gust drives over the ground around the
// camera (`rush.rs`, `kjk_game::sand_gust`). A rough trial.
//
// The first quad covers the picture. For each pixel it walks along the line of
// sight through the thin layer of sand that streams over the ground, and adds
// up what flies there. So the sand can be as fine as a pixel. It is torn and
// frayed along the wind at many lengths, in three sheets that fly at speeds of
// their own, so that no pattern slides over the ground like a picture. It
// leaves each crest and comes down behind it (`stream`), and it leaps off the
// ripples. The other quads are single larger grains that flash in the suns.

import bevy_pbr::render::mesh_view_bindings::view;
import bevy_pbr::render::view_transformations::{position_world_to_clip, depth_ndc_to_view_z};
@if(DEPTH_PREPASS && !MULTISAMPLED) import bevy_pbr::render::mesh_view_bindings::depth_prepass_texture;
import kjk::gusts::{StrongGust, strong_gust, strong_surge};
import kjk::tone::encode_22;

struct Rush {
    strong: StrongGust,
    // xy the land map's low corner in game space, z its texels a metre, w how
    // dense the sand is.
    land: vec4<f32>,
    // Linear. w the number of quads.
    colour: vec4<f32>,
    way1: vec4<f32>,
    sun1: vec4<f32>,
    way2: vec4<f32>,
    sun2: vec4<f32>,
    // rgb the soft light, w 1 when the main pass is linear.
    soft: vec4<f32>,
    // xyz the middle of the ground that is covered (Bevy space), w half its
    // side in metres.
    focus: vec4<f32>,
    // xy where a character stands in game space, w 1 when there is one.
    stands: array<vec4<f32>, 4>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> rush: Rush;
// x the height of the drawn sand, y that of the sand that streams over it, z
// how much the place stands out into the wind.
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var land: texture_2d<f32>;
// The ripples' field as the gusts have left it (`kjk_game::sand_relief`).
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var ripples: texture_2d<u32>;

const PI: f32 = 3.14159265;
const GRAIN_M: f32 = 0.0042;
const LEAST_PX: f32 = 1.0;
// How high the streaming sand reaches, and how far from the camera it is
// drawn, in metres. Farther off the crests smoke (`crest_sand.wesl`).
const TOP_M: f32 = 0.80;
const FAR_M: f32 = 75.0;
const MOST_STEPS: i32 = 44;
// The ripples' samples a metre, as in the area's ground file.
const RIPPLES_PER_M: f32 = 128.0;
const NO_LAND: f32 = -500.0;
// How dark the shadow of the thickest sand is on the ground.
const SHADE: f32 = 0.68;
// How far before the sand its shadow runs, in metres.
const SHADOW_AHEAD_M: f32 = 3.1;
// The calm ground around a body, in metres to each side of it, and how many
// times as far it reaches up and down the wind. It is much larger than a body
// would make it: the player's camera looks over the shoulder and sees no ground
// nearer than about a metre before the character.
const CALM_M: f32 = 1.35;
const CALM_UP: f32 = 1.9;
const CALM_DOWN: f32 = 2.2;

struct Varyings {
    @builtin(position) position: vec4<f32>,
    // xy the place in the quad from -1 to 1, z 2 a grain, 3 the stream.
    @location(0) at: vec4<f32>,
    @location(1) light: vec4<f32>,
}

fn pcg(v: u32) -> u32 {
    let state = v * 747796405u + 2891336453u;
    let word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return (word >> 22u) ^ word;
}

fn random4(n: u32) -> vec4<f32> {
    let a = pcg(n);
    let b = pcg(a);
    let c = pcg(b);
    let d = pcg(c);
    return vec4<f32>(f32(a), f32(b), f32(c), f32(d)) * (1.0 / 4294967295.0);
}

fn hash3(p: vec3<f32>) -> f32 {
    let q = vec3<i32>(p);
    let n = (bitcast<u32>(q.x) * 1597334677u) ^ (bitcast<u32>(q.y) * 3812015801u) ^ (bitcast<u32>(q.z) * 2798796415u);
    return f32(pcg(n) >> 8u) / 16777216.0;
}

fn noise(p: vec3<f32>) -> f32 {
    let i = floor(p);
    let f = p - i;
    let u = f * f * (3.0 - 2.0 * f);
    let x = vec2<f32>(0.0, 1.0);
    let low = mix(
        mix(hash3(i), hash3(i + x.yxx), u.x),
        mix(hash3(i + x.xyx), hash3(i + x.yyx), u.x), u.y);
    let high = mix(
        mix(hash3(i + x.xxy), hash3(i + x.yxy), u.x),
        mix(hash3(i + x.xyy), hash3(i + x.yyy), u.x), u.y);
    return mix(low, high, u.z);
}

fn land_texel(at: vec2<i32>) -> vec4<f32> {
    return textureLoad(land, clamp(at, vec2<i32>(0), vec2<i32>(textureDimensions(land)) - 1), 0);
}

// The height of the drawn sand at `game` and that of the stream over it, or
// `NO_LAND` where something stands on the sand.
fn land_at(game: vec2<f32>) -> vec4<f32> {
    let q = (game - rush.land.xy) * rush.land.z - 0.5;
    let c = floor(q);
    let u = q - c;
    let i = vec2<i32>(c);
    let a = land_texel(i);
    let b = land_texel(i + vec2<i32>(1, 0));
    let d = land_texel(i + vec2<i32>(0, 1));
    let e = land_texel(i + vec2<i32>(1, 1));
    if min(min(a.x, b.x), min(d.x, e.x)) <= NO_LAND {
        return vec4<f32>(NO_LAND);
    }
    return mix(mix(a, b, u.x), mix(d, e, u.x), u.y);
}

// Metres along and across the wind from the ripples' centre.
fn lanes(game: vec2<f32>) -> vec2<f32> {
    let rel = game - rush.strong.place.xy;
    let wind = rush.strong.place.zw;
    return vec2<f32>(dot(rel, wind), dot(rel, vec2<f32>(-wind.y, wind.x)));
}

// How high the ripple under `at` (from `lanes`) stands, from 0 to 1.
fn ripple(at: vec2<f32>) -> f32 {
    let size = vec2<i32>(textureDimensions(ripples));
    let i = vec2<i32>(floor(at * RIPPLES_PER_M)) + size / 2;
    if any(i < vec2<i32>(0)) || any(i >= size) {
        return 0.5;
    }
    return smoothstep(0.26, 0.50, f32(textureLoad(ripples, i, 0).r) / 65535.0);
}

fn speed_of(sheet: f32) -> f32 {
    return 4.3 + 1.25 * sheet;
}

// Where the sand of one of the three sheets comes from: it wanders on its way.
fn flown(at: vec2<f32>, sheet: f32, seconds: f32) -> vec2<f32> {
    let own = sheet * 17.0;
    var q = vec2<f32>(at.x - speed_of(sheet) * seconds, at.y + own);
    q.y += 0.75 * noise(vec3<f32>(q.x * 0.45, q.y * 0.6, seconds * 0.5 + own)) + 0.20 * noise(vec3<f32>(q.x * 1.9, q.y * 2.3, seconds * 0.8 + own));
    return q;
}

// How torn the sand is at `at` in one of the three sheets: shreds of many
// lengths that change while they fly. A surge closes most of the gaps.
fn torn(at: vec2<f32>, sheet: f32, seconds: f32, surge: f32) -> f32 {
    let own = sheet * 17.0;
    let q = flown(at, sheet, seconds);
    let shreds = 0.42 * noise(vec3<f32>(q.x / 1.6, q.y / 1.05, seconds * 0.45 + own))
        + 0.33 * noise(vec3<f32>(q.x / 0.55, q.y / 0.27, seconds * 0.9 + own))
        + 0.25 * noise(vec3<f32>(q.x / 0.19, q.y / 0.085, seconds * 1.7 + own));
    return smoothstep(0.55 - 0.17 * surge, 0.75 - 0.09 * surge, shreds);
}

// Where the broad thick parts of the sand and its holes are, from 0 to 1.
fn broad(game: vec2<f32>) -> f32 {
    return smoothstep(0.38, 0.60, broad_raw(game));
}

fn broad_raw(game: vec2<f32>) -> f32 {
    let seconds = rush.strong.time.x;
    let q = flown(lanes(game), 0.0, seconds);
    return 0.62 * noise(vec3<f32>(q.x / 2.4, q.y / 1.7, seconds * 0.45)) + 0.38 * noise(vec3<f32>(q.x / 0.9, q.y / 0.55, seconds * 0.8));
}

// How much sand hangs over the ground at `game`, without its fine shreds.
fn thick(game: vec2<f32>, surge: f32) -> f32 {
    return surge * broad(game);
}

// The shadow that the sand lays on the ground at `game`. The suns stand high,
// so the true one lies under the bright sand that hides it. This one falls
// farther to the side away from them, which is down the wind: a dark edge runs
// over the ripples before each surge, and shows in the holes behind it.
fn shadow(game: vec2<f32>, out: f32, far: f32, here: f32) -> f32 {
    let wind = rush.strong.place.zw;
    // Its border is torn.
    let seconds = rush.strong.time.x;
    let tears = noise(vec3<f32>(game * 0.8, 0.8 * seconds)) + 0.5 * noise(vec3<f32>(game * 2.6, 1.3 * seconds)) - 0.75;
    let before = game - wind * (SHADOW_AHEAD_M + 1.3 * tears);
    let blows = strong_gust(rush.strong, before, 0.0) * left_down_wind(before);
    if blows <= 0.0 {
        return 0.0;
    }
    // The very sand that casts it: where that thins out, the shadow does too.
    let around = parted(before);
    let surge = strong_surge(rush.strong, before);
    let falls = max(surge, 0.3 * out);
    return SHADE * blows * smoothstep(0.08, 0.55, falls) * mix(mix(max(0.22, 0.45 * far), 0.62, 1.0 - smoothstep(0.08, 0.45, here)), 1.0, smoothstep(0.20, 0.66, broad_raw(around.came)));
}

// The heap of sand before a body lays its own shade on the calm ground behind
// it, so that its edge stands out.
fn heap_shadow(game: vec2<f32>) -> f32 {
    let before = game - rush.strong.place.zw * 0.55;
    let heap = parted(before).heap;
    if heap <= 0.0 {
        return 0.0;
    }
    return 0.52 * heap * strong_gust(rush.strong, before, 0.0) * smoothstep(0.15, 0.7, strong_surge(rush.strong, before));
}

// How far a swell's side at `game` turns away from the wind, from 0 to 1. The
// ground's own shade lies there.
fn lee(game: vec2<f32>) -> f32 {
    let step = rush.strong.place.zw * 0.7;
    let slope = (land_at(game - step).x - land_at(game + step).x) / 1.4;
    return smoothstep(0.02, 0.10, slope);
}

// Grains that race over the ground, in rows `wide` metres wide. A streak is as
// long as a grain flies while the eye holds it, so from one frame to the next
// it overlaps itself and is seen to travel. It fades at both ends, and lives
// for about a third of a second.
fn racing(at: vec2<f32>, wide: f32, speed: f32, salt: f32) -> f32 {
    let long = max(0.09, 4.0 * wide);
    let row = floor(at.y / wide);
    let of_row = hash3(vec3<f32>(row, salt, 3.0));
    let x = (at.x - speed * (0.85 + 0.30 * of_row) * rush.strong.time.x) / long + 31.7 * of_row;
    let cell = floor(x);
    let first = hash3(vec3<f32>(cell, row, salt));
    let turn = rush.strong.time.x * (2.4 + 1.6 * first) + 7.0 * first;
    let own = hash3(vec3<f32>(cell, row, salt + 17.0 * (1.0 + floor(turn) % 64.0)));
    if own > 0.34 {
        return 0.0;
    }
    // Each has a length and a brightness of its own.
    let u = (x - cell) / mix(0.35, 1.0, fract(own * 91.7));
    if u >= 1.0 {
        return 0.0;
    }
    let v = at.y / wide - row - 0.5;
    let life = sin(PI * fract(turn));
    let ends = 4.0 * u * (1.0 - u);
    return (0.25 + 1.5 * fract(own * 37.3)) * life * life * ends * ends * saturate(1.3 - 2.6 * abs(v));
}

// The racing grains at `at` (from `lanes`), where a pixel covers `covers`
// metres along and across the wind. They blend into the sheet far off.
fn grains_at(at: vec2<f32>, covers: vec2<f32>) -> f32 {
    let clear = 1.0 - smoothstep(0.03, 0.08, max(covers.x, covers.y));
    if clear <= 0.0 {
        return 0.0;
    }
    let level = log2(max(1.25 * covers.y / 0.006, 1.0));
    let low = floor(level);
    let wide = 0.006 * exp2(low);
    // The rows bend, so that they form no straight lines.
    let bent = at + vec2<f32>(0.0, 0.16 * noise(vec3<f32>(at.x * 0.9, at.y * 0.7, rush.strong.time.x * 0.6)));
    let sum = mix(racing(bent, wide, 4.9, low) + racing(bent + 3.3, wide, 6.4, low + 40.0),
        racing(bent, 2.0 * wide, 4.9, low + 1.0) + racing(bent + 3.3, 2.0 * wide, 6.4, low + 41.0), level - low);
    return clear * min(sum, 1.3) * (1.0 - smoothstep(1.3, 2.8, level));
}

// The gust keeps to the open sand: it ends beside and behind it, before the
// large things that stand there.
fn left_down_wind(game: vec2<f32>) -> f32 {
    let at = lanes(game);
    let far = smoothstep(42.0, 58.0, length(at)) * smoothstep(-35.0, -12.0, at.x);
    // The rise before the crawler would keep a strip of dust along it.
    let rise = smoothstep(11.0, 20.0, -at.y) * smoothstep(-6.0, 5.0, at.x);
    return (1.0 - far) * (1.0 - rise);
}

struct Parted {
    // Where the sand at this place would be if nobody stood in its way.
    came: vec2<f32>,
    // How much of it is left here.
    left: f32,
    // How much it is heaped up before a body, from 0 to 1.
    heap: f32,
}

// The sand parts around whoever stands in it, as water does around a post, and
// closes again behind. Its edge is torn and moves with the sand.
fn parted(game: vec2<f32>) -> Parted {
    let wind = rush.strong.place.zw;
    let beside = vec2<f32>(-wind.y, wind.x);
    var out = Parted(game, 1.0, 0.0);
    for (var n = 0u; n < 4u; n++) {
        let who = rush.stands[n];
        let rel = game - who.xy;
        if who.w < 0.5 || dot(rel, rel) > 60.0 {
            continue;
        }
        let down = dot(rel, wind);
        let off = dot(rel, beside);
        let at = vec2<f32>(down / select(CALM_UP, CALM_DOWN, down > 0.0), off) / CALM_M;
        let far = length(at);
        if far > 3.4 {
            continue;
        }
        let bends = CALM_M * (1.0 - smoothstep(1.6, 3.4, far)) / max(far * far, 1.0);
        out.came += bends * (wind * at.x - beside * at.y);
        let seconds = rush.strong.time.x;
        let frays = noise(vec3<f32>((down - 3.6 * seconds) / 0.75, off / 0.45, seconds * 0.9))
            + 0.6 * noise(vec3<f32>((down - 3.6 * seconds) / 0.26, off / 0.16, seconds * 1.6)) - 0.8;
        let edge = far + 0.30 * frays;
        out.left *= mix(0.06, 1.0, smoothstep(0.70, 1.02, edge));
        let ring = (edge - 1.16) / 0.26;
        out.heap = max(out.heap, exp(-ring * ring) * smoothstep(0.75, -0.45, at.x));
    }
    return out;
}

// The map of the land is coarse and cuts off a sharp crest, so a pixel some way
// over it is still ground, but not beside a character's legs.
fn beside_someone(game: vec2<f32>) -> bool {
    var near = false;
    for (var n = 0u; n < 4u; n++) {
        let rel = game - rush.stands[n].xy;
        near = near || (rush.stands[n].w > 0.5 && dot(rel, rel) < 1.7);
    }
    return near;
}

// Where a single grain that flies toward a body is pushed.
fn pushed(game: vec2<f32>, share: f32) -> vec2<f32> {
    let wind = rush.strong.place.zw;
    let beside = vec2<f32>(-wind.y, wind.x);
    var at = game;
    for (var n = 0u; n < 4u; n++) {
        let who = rush.stands[n];
        let rel = game - who.xy;
        if who.w < 0.5 || dot(rel, rel) > 60.0 {
            continue;
        }
        let down = dot(rel, wind) / CALM_M;
        let off = dot(rel, beside);
        let wide = share * CALM_M * smoothstep(-1.5 * CALM_UP, -0.4, down) * (1.0 - smoothstep(0.5 * share, 1.3 * share * CALM_DOWN, down));
        at += beside * (select(-1.0, 1.0, off > 0.0) * (sqrt(0.25 * off * off + wide * wide) - 0.5 * abs(off)));
    }
    return at;
}

// How much sand flies at `game`, `high` metres over the ground, on a metre of
// way. `lift` is how far the stream has left the ground there.
fn sand_at(game: vec2<f32>, high: f32, lift: f32, out: f32, gust: f32, surge: f32, pixel: f32) -> f32 {
    let seconds = rush.strong.time.x;
    let around = parted(game);
    let at = lanes(around.came);
    // Off a crest more sand flies, and higher.
    let over = (high - lift) / (1.0 + 1.6 * out);
    // A crest gives sand for as long as the gust blows.
    let full = max(surge, 0.75 * out * (0.60 + 0.40 * surge));
    var sum = 0.0;
    for (var n = 0; n < 3; n++) {
        let sheet = f32(n);
        let middle = 0.022 + 0.055 * sheet + 0.032 * sheet * sheet;
        let deep = 0.030 + 0.030 * sheet + 0.014 * sheet * sheet;
        let off = (over - middle) / deep;
        // Behind a crest the sand comes down and thins.
        let there = select(exp(-off * off), max(exp(-off * off), 0.12 * exp(2.6 * (over - middle))), over < middle && lift > 0.03);
        if there < 0.02 {
            continue;
        }
        let leant = at - vec2<f32>(3.2 * over, 0.9 * over);
        var much = there * torn(leant, sheet, seconds, full);
        much *= select(select(0.26, 0.55, n == 1), 1.0, n == 0);
        // It leaps off a ripple's top and leaves the hollow behind it clear.
        if n == 0 && lift < 0.05 && pixel < 0.03 {
            // A surge fills the hollows, and the tops still show.
            let top = ripple(at - vec2<f32>(0.035, 0.0));
            much *= mix(mix(0.25, 1.6, top), mix(1.5, 0.8, top), surge);
        }
        sum += much;
    }
    // It is thick in broad parts, and has holes between them.
    sum *= mix(0.30, 1.35, max(broad(around.came), 0.8 * around.heap)) * (1.0 + 0.9 * around.heap);
    return sum * mix(mix(0.08, 2.5, surge), mix(2.4, 5.5, surge), out) * around.left * gust
        // Behind a crest it falls through the shade as a curtain.
        * (1.0 + 1.3 * smoothstep(0.03, 0.22, lift)) / (1.0 + 0.6 * lift);
}

fn phase(cosine: f32, g: f32) -> f32 {
    let g2 = g * g;
    return (1.0 - g2) / (4.0 * PI * pow(max(1.0 + g2 - 2.0 * g * cosine, 1e-4), 1.5));
}

@vertex
fn vertex(@location(0) corner: vec3<f32>) -> Varyings {
    var out: Varyings;
    out.position = vec4<f32>(2.0, 2.0, 2.0, 1.0);
    let id = u32(corner.z + 0.5);
    if id == 0u {
        // Before everything else, over the whole picture.
        out.position = vec4<f32>(corner.xy, 0.9999, 1.0);
        out.at = vec4<f32>(corner.xy, 3.0, 0.0);
        return out;
    }
    let own = random4(id * 92821u + 17u);
    let more = random4(id * 68917u + 5u);
    let seconds = rush.strong.time.x;
    let wind = rush.strong.place.zw;
    let middle = mix(view.world_position, rush.focus.xyz, 0.45);
    let focus = vec2<f32>(middle.x, -middle.z);
    let side = rush.focus.w * 0.42;
    let speed = mix(4.2, 7.4, own.w);
    // Half of them fly around the nearest character. Some of those fly as high
    // as a hip or a shoulder and pass close by the body.
    let beside_body = id % 2u == 1u && rush.stands[0].w > 0.5;
    let tall = beside_body && more.x > 0.72;
    let about = select(focus, rush.stands[0].xy, beside_body);
    let reach = select(side, 4.6, beside_body);
    var game = own.xy * 2.0 * reach + wind * (speed * seconds);
    game = about + (fract((game - about) / (2.0 * reach) + 0.5) - 0.5) * 2.0 * reach;
    // No grain comes or goes in sight at its square's edge.
    let rim = max(abs(game.x - about.x), abs(game.y - about.y)) / reach;
    let inside = 1.0 - smoothstep(0.72, 0.98, rim);
    game = pushed(game, select(1.0, 0.26, tall));
    let left = select(parted(game).left, 0.55, tall);
    let surge = strong_surge(rush.strong, game);
    let dense = strong_gust(rush.strong, game, 0.0) * mix(0.25, 1.3, surge) * torn(lanes(game), 1.0, seconds, surge) * inside * left * min(rush.land.w, 1.5);
    let seen = smoothstep(own.z * 0.9, own.z * 0.9 + 0.12, dense);
    if seen <= 0.0 {
        return out;
    }
    let ground_z = land_at(game).x;
    if ground_z <= NO_LAND {
        return out;
    }
    // A grain hops: it leaves the ground, flies a little and strikes again.
    let beat = mix(0.22, 0.62, more.x) * select(1.0, 1.6, tall);
    let hop = fract(seconds / beat + more.y);
    let top = select(mix(0.015, 0.36, more.z * more.z * more.z), mix(0.35, 1.45, more.z), tall);
    let climb = 4.0 * (1.0 - 2.0 * hop) * top / beat;
    let at = vec3<f32>(game.x, ground_z + 0.02 + 4.0 * hop * (1.0 - hop) * top, -game.y);
    let to_eye = view.world_position - at;
    let far = max(length(to_eye), 0.05);
    let eye = to_eye / far;
    let pixel = 2.0 * far / (view.clip_from_view[1][1] * view.viewport.w);
    let way = vec3<f32>(wind.x * speed, climb, -wind.y * speed);
    var along = way - eye * dot(way, eye);
    let across_eye = length(along) / max(length(way), 1e-4);
    along = select(normalize(cross(eye, vec3<f32>(0.0, 1.0, 0.0))), normalize(along), across_eye > 0.05);
    let beside = cross(eye, along);
    // Few are large, most are small.
    let size = mix(0.6, 2.0, pow(fract(more.w * 13.0), 4.0));
    // Temporal anti-aliasing swallows what is smaller than the pixels it compares
    // and gone in the next frame, so the high grains are drawn larger.
    let least = select(LEAST_PX * mix(0.8, 1.5, size - 0.6), mix(3.4, 5.4, fract(more.w * 13.0)), tall);
    let half_wide = 0.5 * max(GRAIN_M * size, least * pixel);
    let half_long = max(0.5 * length(way) * mix(0.0015, 0.0065, fract(more.w * 29.0)) * across_eye, half_wide);
    // Most grains only add to the stream. One turns a face to the suns now and
    // then, for a moment.
    let turn = fract(more.w * 57.0 + seconds * 1.9);
    let flash = smoothstep(0.90, 0.95, turn) * smoothstep(1.0, 0.95, turn);
    let world = at + along * (corner.x * half_long) + beside * (corner.y * half_wide);
    let ground = rush.sun1.rgb * max(rush.way1.y, 0.0) + rush.sun2.rgb * max(rush.way2.y, 0.0) + rush.soft.rgb;
    // Some show their shaded side, or none could be made out over lit sand.
    let dark = fract(more.w * 7.0) > 0.60 && flash <= 0.0;
    let lit = select(vec3<f32>(1.55 + 0.7 * fract(more.w * 41.0) + 4.0 * flash), vec3<f32>(0.50, 0.38, 0.26), dark);
    out.light = vec4<f32>(rush.colour.rgb * ground * lit, seen * mix(0.45, 0.95, max(fract(more.w * 19.0), flash)) * smoothstep(0.9, 1.7, far)
        // Far off, a grain this large would look like a spark.
        * select(1.0, 1.0 - smoothstep(5.0, 8.0, far), tall));
    out.at = vec4<f32>(corner.xy, 2.0, 0.0);
    out.position = position_world_to_clip(world);
    return out;
}

fn interleaved(at: vec2<f32>) -> f32 {
    return fract(52.9829189 * fract(dot(at, vec2<f32>(0.06711056, 0.00583715))));
}

// Fine grains that glitter in the dense sand, from 0 to about 3 with a middle
// near 1. Each shows for a few frames, and the shreds carry them on.
fn glitter(at: vec2<f32>, size: vec2<f32>, speed: f32, salt: f32) -> f32 {
    let seconds = rush.strong.time.x;
    // Clumps with gaps between them fly with the wind. The specks in them live
    // too briefly for the eye to follow.
    let c = vec2<f32>(at.x - speed * seconds, at.y);
    let clumps = 0.6 * noise(vec3<f32>(c.x / 0.30, c.y / 0.19, salt + 0.7 * seconds)) + 0.4 * noise(vec3<f32>(c.x / 0.12, c.y / 0.07, salt + 4.0 + 1.5 * seconds));
    let q = vec2<f32>(at.x - 0.6 * seconds, at.y) / size;
    // Some stretches are full of them and others nearly empty.
    let rare = noise(vec3<f32>(c / 1.1, salt + 8.0));
    return smoothstep(0.62 - 0.24 * rare, 0.84 - 0.22 * rare, clumps) * specks(q, salt) * 1.35;
}

fn specks(q: vec2<f32>, salt: f32) -> f32 {
    let seconds = rush.strong.time.x;
    let a = noise(vec3<f32>(q, salt + 7.0 * seconds));
    let b = noise(vec3<f32>(q * 1.7 + 5.0, salt + 9.0 + 7.0 * seconds));
    return 4.0 * a * b;
}

// Grains and thin wisps that fly past a body, on three upright sheets: one just
// before the legs, one nearer to the camera and one behind the body. So they
// cross its outline. x those in the suns, y those that show their shaded side,
// which can be made out over lit sand.
fn burst(ray: vec3<f32>, end: f32, wide: f32) -> vec2<f32> {
    let wind = rush.strong.place.zw;
    let seconds = rush.strong.time.x;
    var sum = vec2<f32>(0.0);
    for (var n = 0u; n < 4u; n++) {
        let who = rush.stands[n];
        if who.w < 0.5 {
            continue;
        }
        let to = vec2<f32>(who.x, -who.y) - view.world_position.xz;
        // The sheets face the camera as a whole. Were they turned for each pixel,
        // their sand would be pulled into level lines as it drifts.
        let facing = to / max(length(to), 0.1);
        let level = dot(ray.xz, facing);
        let straight = length(to);
        if level < 0.2 {
            continue;
        }
        // The side to which the wind blows as the camera sees it.
        let across = vec2<f32>(-facing.y, facing.x);
        let drift = dot(vec2<f32>(wind.x, -wind.y), across);
        if straight < 0.6 || straight > 14.0 {
            continue;
        }
        let foot = land_at(who.xy).x;
        if foot <= NO_LAND {
            continue;
        }
        let blows = strong_gust(rush.strong, who.xy, 0.0);
        let surge = strong_surge(rush.strong, who.xy);
        let hit = blows * smoothstep(0.15, 0.75, surge) * (1.0 - smoothstep(9.0, 14.0, straight));
        if hit <= 0.0 {
            continue;
        }
        for (var k = 0; k < 3; k++) {
            let sheet = f32(k);
            let t = (straight + select(select(0.55, -0.95, k == 1), -0.30, k == 0)) / level;
            if t < 0.6 || t > end {
                continue;
            }
            let p = view.world_position + ray * t;
            let side = dot(p.xz - vec2<f32>(who.x, -who.y), across);
            let high = p.y - foot;
            if abs(side) > 1.5 || high < 0.0 || high > 1.6 {
                continue;
            }
            let speed = select(-1.0, 1.0, drift > 0.0) * max(2.6 * abs(drift), 1.1);
            let along = side - speed * seconds;
            let up = high - 0.30 * side * sign(speed) - 0.35 * seconds;
            let low = select(0.0, exp(-pow(side - 0.35 * drift * high, 2.0) / 0.13) * exp(-high / 0.24), k == 0);
            let hung = 0.80 * exp(-side * side / 0.75) * smoothstep(1.6, 0.8, high) * smoothstep(0.0, 0.35, high);
            let there = max(low, hung);
            let own = 11.0 * sheet;
            let clumps = 0.65 * noise(vec3<f32>(along / 0.26, up / 0.085, own + seconds)) + 0.35 * noise(vec3<f32>(along / 0.09, up / 0.035, own + 5.0 + 2.0 * seconds));
            let gate = mix(smoothstep(0.56, 0.74, clumps), smoothstep(0.30, 0.60, clumps), saturate(low * 2.0));
            if gate <= 0.0 {
                continue;
            }
            let size = max(0.0065, 1.6 * wide * t);
            let q = vec2<f32>(side - 0.4 * speed * seconds, high - 0.2 * seconds) / (size * vec2<f32>(1.7, 1.0));
            let grain = noise(vec3<f32>(q, own + 21.0 + 6.0 * seconds)) * noise(vec3<f32>(q * 1.6 + 3.0, own + 25.0 + 6.0 * seconds));
            let shaded_side = step(0.5, noise(vec3<f32>(q * 0.45, own + 31.0)));
            sum += vec2<f32>(1.0 - shaded_side, shaded_side) * hit * smoothstep(0.62 - 0.38 * there, 0.72 - 0.32 * there, grain) * smoothstep(0.02, 0.25, there) * gate * (1.0 - 0.45 * low);
        }
    }
    return saturate(sum);
}

// The stream of sand before the scene at this pixel.
fn stream(clip: vec4<f32>) -> vec4<f32> {
    let uv = (clip.xy - view.viewport.xy) / view.viewport.zw;
    let ndc = vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    let there = view.world_from_clip * vec4<f32>(ndc, 0.01, 1.0);
    let ray = normalize(there.xyz / there.w - view.world_position);
    var end = FAR_M;
    var sky = false;
    var behind = 0.0;
@if(DEPTH_PREPASS && !MULTISAMPLED) {
    let depth = textureLoad(depth_prepass_texture, vec2<i32>(clip.xy), 0);
    sky = depth <= 0.0;
    if depth > 0.0 {
        let straight = max(dot(ray, -view.world_from_view[2].xyz), 1e-3);
        behind = -depth_ndc_to_view_z(depth) / straight;
        end = min(end, behind);
    }
}
    let wide = 2.0 / (view.clip_from_view[1][1] * view.viewport.w);
    let shake = interleaved(clip.xy + 5.588 * floor(fract(rush.strong.time.x) * 64.0));
    var t = 0.7;
    var tau = 0.0;
    var meets = 0.0;
    var light = 0.0;
    var gust = -1.0;
    var surge = 0.0;
    let sun = select(rush.way2.xyz, rush.way1.xyz, dot(rush.sun1.rgb, vec3<f32>(1.0)) >= dot(rush.sun2.rgb, vec3<f32>(1.0)));
    var gust_t = -10.0;
    for (var n = 0; n < MOST_STEPS; n++) {
        if t >= end {
            break;
        }
        let at = view.world_position + ray * t;
        let game = vec2<f32>(at.x, -at.z);
        let ground = land_at(game);
        if ground.x <= NO_LAND {
            t += 0.5;
            continue;
        }
        let high = at.y - ground.x;
        let lift = max(ground.y - ground.x, 0.0);
        let above = high - lift - TOP_M;
        if above > 0.0 {
            t += max(above / (max(-ray.y, 0.0) + 0.32), 0.04 + 0.008 * t);
            continue;
        }
        let step = clamp(0.055 / (abs(ray.y) + 0.05), 0.05, 0.8) * (1.0 + 0.03 * t);
        let on = t + shake * step;
        if on < end && high > -0.15 {
            if abs(t - gust_t) > 0.4 + 0.02 * t {
                gust = strong_gust(rush.strong, game, 0.0) * left_down_wind(game);
                surge = strong_surge(rush.strong, game);
                gust_t = t;
            }
            if gust > 0.0 {
                let p = view.world_position + ray * on;
                // Before the sky no sand beside the lens is drawn, or it would
                // hang there as specks. It thins out toward its top.
                let fades = select(smoothstep(0.8, 2.4, on), smoothstep(5.0, 12.0, on), sky)
                    * smoothstep(TOP_M, 0.45 * TOP_M, high - lift) * (1.0 - smoothstep(0.65 * FAR_M, FAR_M, on));
                let more = sand_at(vec2<f32>(p.x, -p.z), high + ray.y * shake * step, lift, ground.z, gust, surge, wide * on) * min(step, end - t) * fades * ground.w;
                if more > 0.0 {
                    // The suns reach the top of the sand. What lies under it
                    // is shaded by what flies between.
                    let up = clamp(high - lift, 0.0, TOP_M);
                    let gap = 0.12 / max(sun.y, 0.3);
                    let cap = thick(vec2<f32>(p.x + sun.x * gap, -(p.z + sun.z * gap)), max(surge, 0.8 * ground.z));
                    light += more * exp(-3.2 * cap * exp(-up / 0.13));
                }
                tau += more;
                meets += more * on;
            }
        }
        t += step;
    }
    // The soft shadow of the sand on the ground under it.
    var shade = 0.0;
    var racing_there = 0.0;
    var fine_there = 1.0;
    var speck = 1.0;
    var shaded = 0.0;
    var heaped = 0.0;
    var crisp = 0.0;
    var holes = 1.0;
    var on_ground = false;
    let level_way = normalize(vec2<f32>(ray.x, -ray.z));
    let wind = rush.strong.place.zw;
    let turned = abs(vec2<f32>(dot(level_way, wind), dot(level_way, vec2<f32>(-wind.y, wind.x))));
    // Before a hull or a rock the thin top of the sand would stand as a strip.
    var before_hull = 1.0;
    if !sky && behind > 30.0 {
        let hit = view.world_position + ray * behind;
        before_hull = select(1.0, 0.2, land_at(vec2<f32>(hit.x, -hit.z)).x <= NO_LAND);
    }
    if !sky && end < FAR_M {
        let foot = view.world_position + ray * end;
        let game = vec2<f32>(foot.x, -foot.z);
        let ground = land_at(game);
        on_ground = ground.x > NO_LAND && abs(foot.y - ground.x) < select(0.50, 0.16, beside_someone(game));
        if !on_ground {
            // A boot or a robe is speckled with fine grains that fly past it.
            let size = max(0.007, 1.4 * wide * end);
            let q = vec2<f32>(lanes(game).x - 2.6 * rush.strong.time.x, foot.y + 0.4 * rush.strong.time.x) / size;
            speck = 0.35 + 1.5 * noise(vec3<f32>(q, 3.0)) * noise(vec3<f32>(q * 1.7, 8.0)) * 2.0;
        }
        if on_ground {
            let down = max(-ray.y, 0.02);
            let covers = wide * end * (turned / down + turned.yx);
            // On a smooth sheet just over the ripples, or they would bend the streaks.
            let back = clamp((ground.x + 0.05 - foot.y) / down, -1.5, 0.5 * end);
            let over = game - vec2<f32>(ray.x, -ray.z) * back;
            let around = parted(over);
            racing_there = grains_at(lanes(around.came), covers) * around.left * (1.0 - 0.7 * around.heap);
            // It goes before a grain gets smaller than a pixel, or it would line up
            // in rows where the ground is seen at a low angle.
            let clear = 1.0 - smoothstep(0.014, 0.034, max(covers.x, covers.y));
            if clear > 0.0 {
                let higher = game - vec2<f32>(ray.x, -ray.z) * clamp((ground.x + 0.20 - foot.y) / down, -1.5, 0.5 * end);
                let low = glitter(lanes(over), max(vec2<f32>(0.014, 0.007), 1.3 * covers), 3.4, 3.0);
                let high = glitter(lanes(higher), max(vec2<f32>(0.034, 0.012), 1.6 * covers), 5.6, 23.0);
                fine_there = mix(1.0, 0.36 + 0.78 * low + 0.68 * high, clear);
            }
            // Far off it is one broad band, or it would break into brown stains.
            let distant = smoothstep(7.5, 17.0, end);
            // It runs over the calm ground beside a body too, until the surge is there.
            let here = strong_surge(rush.strong, game);
            let calm = mix(1.0, parted(game).left, smoothstep(0.10, 0.60, here));
            // Right behind its edge a surge is thickest.
            crisp = here * (1.0 - smoothstep(0.15, 0.75, strong_surge(rush.strong, game + wind * 1.3)));
            shade = shadow(game, ground.z, distant, here) * calm * (1.0 - 0.12 * distant) * (1.0 - smoothstep(0.6 * FAR_M, FAR_M, end));
            // Over ground that lies in shade the sand is darker, and its holes
            // are clearer.
            shaded = lee(game);
            // Ground in shade already gets little of the heap's shadow, or it shows
            // as a dark spot.
            shade = max(shade, heap_shadow(game) * (1.0 - 0.8 * shaded) * (1.0 - smoothstep(14.0, 24.0, end)));
            heaped = around.heap;
            let q = flown(lanes(game), 0.0, rush.strong.time.x);
            let fine = 0.6 * noise(vec3<f32>(q.x / 0.62, q.y / 0.50, 4.0)) + 0.4 * noise(vec3<f32>(q.x / 0.21, q.y / 0.17, 6.0));
            holes = mix(1.0, (0.24 + 0.81 * broad(game)) * mix(0.40 + 1.15 * smoothstep(0.25, 0.75, fine), 1.0, smoothstep(18.0, 34.0, end)), shaded);
        }
    }
    let ground = rush.sun1.rgb * max(rush.way1.y, 0.0) + rush.sun2.rgb * max(rush.way2.y, 0.0) + rush.soft.rgb;
    // Shaded sand keeps its warmth.
    var warm = rush.colour.rgb * ground * vec3<f32>(0.17, 0.07, 0.0) * shade;
    if rush.soft.w < 0.5 {
        warm = vec3<f32>(0.0);
    }
    let grains = burst(ray, end, wide) * vec2<f32>(1.0, select(0.0, 0.75, on_ground));
    let struck = min(grains.x + grains.y, 1.0);
    let sunny = rush.colour.rgb * ground * mix(vec3<f32>(1.75), vec3<f32>(0.42, 0.30, 0.20), grains.y / max(grains.x + grains.y, 1e-4));
    if tau <= 0.0 {
        return vec4<f32>(warm * (1.0 - struck) + select(encode_22(min(sunny, vec3<f32>(1.0))), sunny, rush.soft.w >= 0.5) * struck, 1.0 - (1.0 - shade) * (1.0 - struck));
    }
    // Along the ground the eye looks through more of it. It stays a veil.
    let mean = meets / tau;
    let tau_seen = tau;
    tau *= 1.0 + 1.6 * crisp;
    tau *= 3.6 * min(rush.land.w, 1.5) * mix(0.30, 1.0, saturate(3.2 * abs(ray.y)));
    // The soft layer stays thin. Its grains, its bright top and its shadow
    // show a surge. A body in it can always be made out.
    let most = select(select(0.12, mix(mix(0.46, 0.60, smoothstep(7.5, 17.0, end)), 0.58, max(heaped, crisp)), on_ground), 0.62, end >= 30.0 || sky);
    let cover = before_hull * saturate(most * (1.0 - exp(-tau / most)) * speck * holes * mix(1.0, fine_there, smoothstep(0.03, 0.30, tau)));
    let race = saturate(0.20 * racing_there * smoothstep(0.10, 0.55, tau));
    let onward = saturate(max(phase(dot(ray, rush.way1.xyz), 0.55), phase(dot(ray, rush.way2.xyz), 0.55)) / phase(0.9, 0.55));
    var colour = rush.colour.rgb * vec3<f32>(1.05, 0.98, 1.02) * ground * mix(0.66, mix(1.34, 1.75, onward), light / tau_seen) * mix(1.0, 0.56, shaded)
        // Dense sand is warmer, or it would look like foam.
        * mix(vec3<f32>(1.0), vec3<f32>(1.0, 0.92, 0.74), max(heaped, crisp));
    // Over the blue sky it takes a little more than it gives, or it turns pale.
    var taken = min(cover + 0.10 * (1.0 - exp(-1.5 * tau)) * before_hull, 1.0);
    var shown = cover;
    if sky {
        colour = dot(colour, vec3<f32>(0.25, 0.65, 0.10)) * vec3<f32>(1.04, 0.82, 0.33);
        shown = 0.7 * cover;
        taken = min(1.3 * shown, 1.0);
    }
    var bright = rush.colour.rgb * ground * mix(1.75, 1.15, shaded);
    if rush.soft.w < 0.5 {
        colour = encode_22(min(colour, vec3<f32>(1.0)));
        bright = encode_22(min(bright, vec3<f32>(1.0)));
    }
    // It also takes a little of the suns from the ground under it.
    let air = ((warm * (1.0 - taken)) + colour * shown) * (1.0 - race) + bright * race;
    let flying = select(encode_22(min(sunny, vec3<f32>(1.0))), sunny, rush.soft.w >= 0.5);
    return vec4<f32>(air * (1.0 - struck) + flying * struck,
        1.0 - (1.0 - taken) * (1.0 - shade) * (1.0 - race) * (1.0 - struck));
}

@fragment
fn fragment(in: Varyings) -> @location(0) vec4<f32> {
    if in.at.z > 2.5 {
        return stream(in.position);
    }
@if(DEPTH_PREPASS && !MULTISAMPLED) {
    // Before the sky a single grain would hang there as a pale dot.
    if textureLoad(depth_prepass_texture, vec2<i32>(in.position.xy), 0) <= 0.0 {
        discard;
    }
}
    let shape = saturate(1.0 - dot(in.at.xy, in.at.xy));
    let cover = saturate(shape * in.light.a);
    var colour = in.light.rgb;
    if rush.soft.w < 0.5 {
        colour = encode_22(min(colour, vec3<f32>(1.0)));
    }
    return vec4<f32>(colour * cover, cover);
}
