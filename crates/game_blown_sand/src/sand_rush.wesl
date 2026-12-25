// The low rush of sand that a strong gust drives over the ground around the
// camera (`rush.rs`, `kjk_game::sand_gust`). A rough trial.
//
// The first quad covers the picture. For each pixel it walks along the line of
// sight through the thin layer of sand that streams over the ground, and adds
// up what flies there. So the sand can be as fine as a pixel. It is torn and
// frayed along the wind at many lengths, in three sheets that fly at speeds of
// their own, so that no pattern slides over the ground like a picture. It
// leaves each crest and comes down behind it (`stream`), and it leaps off the
// ripples. The other quads are single grains, each a short streak along its own
// way. With `AFTER` they are drawn alone, over the picture that the temporal
// anti-aliasing has finished (`grains.rs`).

@if(AFTER) import bevy_render::view::View;
@if(!AFTER) import bevy_pbr::render::mesh_view_bindings::view;
@if(!AFTER) import bevy_pbr::render::view_transformations::{position_world_to_clip, depth_ndc_to_view_z};
@if(DEPTH_PREPASS) import bevy_pbr::render::mesh_view_bindings::depth_prepass_texture;
import kjk::gusts::{StrongGust, strong_gust, strong_surge};
import kjk::tone::encode_22;

// The colours of flying sand (`kjk_game::shading_file::FlyingSandLook`, in the
// same order, which says what each one is). A mod sets them in
// `shading/<area>.toml`. No colour that suits one area alone belongs in this
// file.
struct FlyingSandLook {
    colour: vec4<f32>,
    crest: vec4<f32>,
    crest_sky: vec4<f32>,
    rush: vec4<f32>,
    grain_low: vec4<f32>,
    grain_high: vec4<f32>,
    grain_dark: vec4<f32>,
    shade: vec4<f32>,
    veil: vec4<f32>,
    veil_dense: vec4<f32>,
    veil_sky: vec4<f32>,
    foot_low: vec4<f32>,
    foot_high: vec4<f32>,
}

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
    // xy from where to where the sand ends beside and behind the open ground, zw
    // from where to where the strip to the right of the wind gets calm, in metres.
    calm: vec4<f32>,
    // xy a place in game space where no sand flies, zw how far from it the sand
    // starts and is all there, in metres.
    still: vec4<f32>,
    look: FlyingSandLook,
}

@if(AFTER) @group(0) @binding(0) var<uniform> view: View;
@if(AFTER) @group(0) @binding(1) var<uniform> rush: Rush;
@if(AFTER) @group(0) @binding(2) var land: texture_2d<f32>;
@if(AFTER) @group(0) @binding(3) var depth_tex: texture_depth_2d;
@if(!AFTER) @group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> rush: Rush;
// x the height of the drawn sand, y that of the sand that streams over it, z
// how much the place stands out into the wind.
@if(!AFTER) @group(constants::MATERIAL_BIND_GROUP) @binding(1) var land: texture_2d<f32>;
// The ripples' field as the gusts have left it (`kjk_game::sand_relief`).
@if(!AFTER) @group(constants::MATERIAL_BIND_GROUP) @binding(2) var ripples: texture_2d<u32>;

const PI: f32 = 3.14159265;
// The share of the leaping grains that a full surge throws up.
const LEAPS: f32 = 0.42;
// A grain is this wide at most, and never drawn narrower than the pixels.
const GRAIN_M: f32 = 0.0032;
const LEAST_PX: f32 = 1.35;
// For how long the eye holds a grain, in seconds. It makes the streak.
const HOLD_S: f32 = 0.0055;
// How fast the clumps of grains fly, in metres a second.
const CLUMPS_MPS: f32 = 4.6;
// How high the streaming sand reaches, and how far from the camera it is
// drawn, in metres. Farther off the crests smoke (`crest_sand.wesl`).
const TOP_M: f32 = 0.80;
const FAR_M: f32 = 75.0;
const MOST_STEPS: i32 = 44;
// The ripples' samples a metre, as in the area's ground file.
const RIPPLES_PER_M: f32 = 128.0;
const NO_LAND: f32 = -500.0;
// How dark the shadow of the thickest sand is on the ground.
const SHADE: f32 = 0.76;
// How far before the sand its shadow runs, in metres.
const SHADOW_AHEAD_M: f32 = 2.6;
// How much the wall of sand hides at the height of a surge: 0 is no wall, 1 is
// the wall of the judged rounds. The one number to change for a thinner one.
const WALL: f32 = 1.0;
// The foot of a surge is there from this much of it on, and full at that much.
const FOOT_FROM: f32 = 0.16;
const FOOT_FULL: f32 = 0.56;
// How high the foot reaches, in metres.
const FOOT_M: f32 = 0.20;
// The most that it hides, and how thick it is on a metre of way.
const FOOT_MOST: f32 = 0.84;
const FOOT_THICK: f32 = 7.0;
// The calm ground around a body, in metres to each side of it, and how many
// times as far it reaches up and down the wind. It is much larger than a body
// would make it: the player's camera looks over the shoulder and sees no ground
// nearer than about a metre before the character.
const CALM_M: f32 = 1.35;
const CALM_UP: f32 = 1.9;
const CALM_DOWN: f32 = 2.2;

struct Varyings {
    @builtin(position) position: vec4<f32>,
    // xy the place in the quad from -1 to 1, z 2 a grain, 3 the stream, w a
    // grain's depth.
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

// 1 on level ground, and 0 before the slope gets so steep that the land map
// ends there (`Land::of` in `rush.rs`). Without it the sand would stop at the
// map's cells, in steps.
fn gentle(game: vec2<f32>) -> f32 {
    let here = land_at(game).x;
    if here <= NO_LAND {
        return 0.0;
    }
    // Flat sand beside a rock or a wreck keeps its foot. On a rise the land map
    // ends where the slope gets too steep, so there it thins out sooner.
    var steep = vec2<f32>(0.0);
    var starts = 0.45;
    var gone = vec2<f32>(0.0);
    for (var n = 0; n < 4; n++) {
        let way = select(vec2<f32>(0.0, 0.75), vec2<f32>(0.75, 0.0), n < 2) * select(-1.0, 1.0, n % 2 == 0);
        let there = land_at(game + way).x;
        if there > NO_LAND {
            let rise = abs(there - here) / 0.75;
            steep = max(steep, select(vec2<f32>(0.0, rise), vec2<f32>(rise, 0.0), n < 2));
        } else {
            starts = 0.18;
            gone += select(vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 0.0), n < 2);
        }
    }
    // A spot with no land on two opposite sides is a scrap of a steep slope.
    if max(gone.x, gone.y) > 1.5 {
        return 0.0;
    }
    return 1.0 - smoothstep(starts, starts + 0.25, length(steep));
}

// Metres along and across the wind from the ripples' centre.
fn lanes(game: vec2<f32>) -> vec2<f32> {
    let rel = game - rush.strong.place.xy;
    let wind = rush.strong.place.zw;
    return vec2<f32>(dot(rel, wind), dot(rel, vec2<f32>(-wind.y, wind.x)));
}

@if(!AFTER)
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

// How thick the dense foot of a surge is at `game`, from 0 to 1. The layer that
// hides the ripples, the grains that fly in it and the shade that it lays on
// the ground all read this one value, so none of them can lie where the others
// do not.
fn foot(game: vec2<f32>) -> f32 {
    let around = parted(game);
    return foot_open(game, around.came) * around.left_at_peak;
}

// The same without the calm lane around a body.
fn foot_open(game: vec2<f32>, came: vec2<f32>) -> f32 {
    let blows = strong_gust(rush.strong, game, 0.0) * left_down_wind(game);
    if blows <= 0.0 {
        return 0.0;
    }
    let peak = smoothstep(FOOT_FROM, FOOT_FULL, strong_surge(rush.strong, game));
    if peak <= 0.0 {
        return 0.0;
    }
    // Far off its gaps would be small brown stains, so there it closes.
    let eye = vec2<f32>(view.world_position.x, -view.world_position.z);
    let closes = smoothstep(9.0, 24.0, length(game - eye));
    // Right behind its edge a surge is a closed wall. With holes there, a single
    // thick part would lay a round dark spot on the ground.
    let edge = 1.0 - smoothstep(0.10, 0.60, strong_surge(rush.strong, game + rush.strong.place.zw * 2.2));
    let raw = broad_raw(came);
    let full = max(smoothstep(0.40, 0.62, raw), edge * smoothstep(0.18, 0.46, raw));
    return blows * peak * mix(mix(0.05, 1.0, full), 0.50, closes);
}

// The shade of the foot on the ground at `game`. The suns stand high, so the
// true one lies under the bright sand that hides it. This one begins under the
// sand's edge and reaches farther down the wind, where it fades out: a dark edge
// runs over the ripples before each surge. It is torn as the sand is.
fn shadow(game: vec2<f32>) -> f32 {
    let wind = rush.strong.place.zw;
    let beside = vec2<f32>(-wind.y, wind.x);
    let eye = vec2<f32>(view.world_position.x, -view.world_position.z);
    // Far off its lobes would stand as a winding band, so there it is blurred to
    // the sides too, and weak.
    let far = smoothstep(5.5, 12.0, length(game - eye));
    let side = beside * (0.35 + 1.3 * far);
    var over = 0.0;
    for (var n = 0; n < 5; n++) {
        let on = f32(n) / 4.0;
        let at = game - wind * (SHADOW_AHEAD_M * 1.25 * on) + side * select(-1.0, 1.0, (n & 1) == 1) * min(f32(n), 1.0);
        over += 0.2 * foot_open(at, at);
    }
    let torn = streaks(lanes(game - wind * (0.8 * SHADOW_AHEAD_M)), 0.02);
    return SHADE * (1.0 - 0.60 * far) * smoothstep(0.02, 0.50 + 0.16 * far, over * mix(mix(0.76, 1.20, torn), 1.0, far));
}

// How far a swell's side at `game` turns away from the wind, from 0 to 1. The
// ground's own shade lies there.
fn lee(game: vec2<f32>) -> f32 {
    let step = rush.strong.place.zw * 0.7;
    let slope = (land_at(game - step).x - land_at(game + step).x) / 1.4;
    return smoothstep(0.02, 0.10, slope);
}

// The gust keeps to the open sand: it ends beside and behind it, before the
// large things that stand there.
fn left_down_wind(game: vec2<f32>) -> f32 {
    let at = lanes(game);
    let far = smoothstep(rush.calm.x, rush.calm.y, length(at)) * smoothstep(-35.0, -12.0, at.x);
    // A rise before something large would keep a strip of dust along it.
    let rise = smoothstep(rush.calm.z, rush.calm.w, -at.y) * smoothstep(-6.0, 5.0, at.x);
    let open = smoothstep(rush.still.z, rush.still.w, distance(game, rush.still.xy));
    return (1.0 - far) * (1.0 - rise) * open;
}

struct Parted {
    // Where the sand at this place would be if nobody stood in its way.
    came: vec2<f32>,
    // How much of it is left here.
    left: f32,
    // How much it is heaped up before a body, from 0 to 1.
    heap: f32,
    // 1 at a body's feet and up the wind of them, 0 in the lane behind.
    before: f32,
    // How much of a surge's foot is left here at its height. It runs over the
    // boots too, and the lane behind them stays calm.
    left_at_peak: f32,
    // As `left`, with a border that fades over more than a metre.
    left_soft: f32,
}

// The sand parts around whoever stands in it, as water does around a post, and
// closes again behind. Its edge is torn and moves with the sand.
fn parted(game: vec2<f32>) -> Parted {
    let wind = rush.strong.place.zw;
    let beside = vec2<f32>(-wind.y, wind.x);
    var out = Parted(game, 1.0, 0.0, 0.0, 1.0, 1.0);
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
        out.before = max(out.before, 1.0 - smoothstep(0.05, 0.75, down));
        out.left_soft *= mix(0.12, 1.0, smoothstep(0.45, 1.75, far));
        let ring = (edge - 1.16) / 0.26;
        out.heap = max(out.heap, exp(-ring * ring) * smoothstep(0.75, -0.45, at.x));
    }
    if out.before > 0.0 {
        out.left_at_peak = max(out.left, out.before * smoothstep(FOOT_FROM, FOOT_FULL, strong_surge(rush.strong, game)));
    } else {
        out.left_at_peak = out.left;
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

// How close `game` lies to a body's feet, from 0 to 1.
fn at_feet(game: vec2<f32>) -> f32 {
    var least = 9.0;
    for (var n = 0u; n < 4u; n++) {
        least = min(least, select(9.0, length(game - rush.stands[n].xy), rush.stands[n].w > 0.5));
    }
    return 1.0 - smoothstep(0.35, 0.95, least);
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

@if(!AFTER)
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

// Where grains gather, from 0 to 1, at `at` (from `lanes`): short torn clumps
// with gaps between them, which fly with the wind. The soft sand is thick in
// the same places, so that the two are one thing.
fn clumps(at: vec2<f32>) -> f32 {
    let seconds = rush.strong.time.x;
    var c = vec2<f32>(at.x - CLUMPS_MPS * seconds, at.y);
    c.y += 0.30 * noise(vec3<f32>(c.x * 1.3, c.y * 1.7, 0.6 * seconds + 50.0));
    let rare = noise(vec3<f32>(c.x / 1.5, c.y / 1.2, 61.0 + 0.3 * seconds));
    let torn = 0.52 * noise(vec3<f32>(c.x / 0.58, c.y / 0.36, 70.0 + 0.7 * seconds))
        + 0.30 * noise(vec3<f32>(c.x / 0.21, c.y / 0.12, 80.0 + 1.3 * seconds))
        + 0.18 * noise(vec3<f32>(c.x / 0.08, c.y / 0.045, 90.0 + 2.2 * seconds));
    return smoothstep(0.55 - 0.30 * rare, 0.90 - 0.24 * rare, torn);
}

// The fine structure of the thick sand, from 0 in a gap to 1 on a streak: short
// uneven streaks along the wind, from a hand down to a finger wide, that fly with
// the sand. `pixel` is the size of a pixel there, and what is finer than a few of
// them fades out.
fn streaks(at: vec2<f32>, pixel: f32) -> f32 {
    let seconds = rush.strong.time.x;
    var c = vec2<f32>(at.x - CLUMPS_MPS * seconds, at.y);
    c.y += 0.26 * noise(vec3<f32>(c.x * 1.0, c.y * 1.4, 0.5 * seconds + 110.0)) + 0.045 * noise(vec3<f32>(c.x * 3.1, c.y * 4.0, 0.9 * seconds + 120.0));
    let hand = noise(vec3<f32>(c.x / 0.27, c.y / 0.135, 130.0 + 0.8 * seconds));
    let two = noise(vec3<f32>(c.x / 0.15, c.y / 0.062, 140.0 + 1.3 * seconds));
    let finger = noise(vec3<f32>(c.x / 0.09, c.y / 0.030, 150.0 + 2.0 * seconds));
    let lumps = noise(vec3<f32>(c.x / 0.75, c.y / 0.50, 160.0 + 0.5 * seconds));
    // They are strong in some places and nearly gone in others, or many would lie
    // side by side like drawn lines.
    let here = mix(0.25, 1.15, smoothstep(0.30, 0.65, noise(vec3<f32>(c.x / 0.45, c.y / 0.38, 170.0 + 0.6 * seconds))));
    let sum = 0.5 + 0.60 * (lumps - 0.5)
        + 0.62 * here * (hand - 0.5) * (1.0 - smoothstep(0.030, 0.075, pixel))
        + 0.46 * here * (two - 0.5) * (1.0 - smoothstep(0.014, 0.035, pixel))
        + 0.34 * (finger - 0.5) * (1.0 - smoothstep(0.007, 0.018, pixel));
    return smoothstep(0.30, 0.68, sum);
}

struct Grain {
    world: vec3<f32>,
    // Its light, and its opacity in w. No grain is there where that is 0.
    light: vec4<f32>,
}

// Grain number `id` now, at `corner` of its streak.
fn grain(id: u32, corner: vec2<f32>) -> Grain {
    var out = Grain(vec3<f32>(0.0), vec4<f32>(0.0));
    let own = random4(id * 92821u + 17u);
    let more = random4(id * 68917u + 5u);
    let seconds = rush.strong.time.x;
    let wind = rush.strong.place.zw;
    let speed = CLUMPS_MPS * mix(0.80, 1.30, own.w);
    // Most of them fly close to the camera, a few farther off, and some around the
    // nearest character, as high as a shoulder. The last kind leaps off its shins.
    let kind = id % 16u;
    if kind == 15u {
        return leaping(own, more, corner);
    }
    let beside_body = kind >= 12u && rush.stands[0].w > 0.5;
    let near = kind < 11u;
    let tall = beside_body && more.x > 0.45;
    let ahead = normalize(rush.focus.xz - view.world_position.xz + vec2<f32>(1e-4, 0.0));
    let spot = view.world_position.xz + ahead * select(12.0, 4.9, near);
    let about = select(vec2<f32>(spot.x, -spot.y), rush.stands[0].xy, beside_body);
    let reach = select(select(12.5, 4.6, near), 2.6, beside_body);
    var game = own.xy * 2.0 * reach + wind * (speed * seconds);
    game = about + (fract((game - about) / (2.0 * reach) + 0.5) - 0.5) * 2.0 * reach;
    // No grain comes or goes in sight at its square's edge.
    let rim = max(abs(game.x - about.x), abs(game.y - about.y)) / reach;
    let inside = 1.0 - smoothstep(0.72, 0.98, rim);
    let here = land_at(game);
    let ground_z = here.x;
    if inside <= 0.0 || ground_z <= NO_LAND {
        return out;
    }
    // Most of the square lies beside the picture.
    let clip = view.clip_from_world * vec4<f32>(game.x, ground_z + 0.3, -game.y, 1.0);
    if clip.w < 0.3 || abs(clip.x) > 1.1 * clip.w + 1.0 || abs(clip.y) > clip.w + 2.5 {
        return out;
    }
    let blows = strong_gust(rush.strong, game, 0.0) * left_down_wind(game) * inside * min(rush.land.w, 1.5);
    let surge = strong_surge(rush.strong, game);
    if blows * (mix(0.10, 1.90, surge) + 1.9 * smoothstep(FOOT_FROM, FOOT_FULL, surge)) <= own.z {
        return out;
    }
    game = pushed(game, select(1.0, 0.26, tall));
    let left = select(parted(game).left, 0.8, tall);
    // A few fly alone between the clumps, so that a clump has no border.
    let gather = clumps(lanes(game));
    let dense = blows * left * mix(0.10, 1.90, surge) * select(0.06 + 0.94 * gather, 0.05 + 0.30 * gather, tall)
        // The foot is full of them, also where the soft sand has a gap.
        + select(1.9, 0.20, tall) * foot(game) * (0.15 + 0.85 * max(gather, streaks(lanes(game), 0.0)));
    let seen = smoothstep(own.z, own.z + 0.10, dense);
    if seen <= 0.0 {
        return out;
    }
    // A grain hops: it leaves the ground, flies a little and strikes again.
    let beat = mix(0.22, 0.62, more.x) * select(1.0, 1.6, tall);
    let hop = fract(seconds / beat + more.y);
    let top = select(mix(0.012, 0.30 + 0.22 * surge, more.z * more.z * more.z), 0.10, tall);
    // One that flies high keeps its height, or it would point up and down.
    let above = select(0.0, mix(0.10, 1.45, more.z * more.z), tall)
        // Off a crest they fly on level, and fall into the shade behind it.
        + max(here.y - here.x, 0.0) * fract(more.w * 11.0);
    let climb = 4.0 * (1.0 - 2.0 * hop) * top / beat;
    let at = vec3<f32>(game.x, ground_z + 0.012 + above + 4.0 * hop * (1.0 - hop) * top, -game.y);
    let way = vec3<f32>(wind.x * speed, 0.5 * climb, -wind.y * speed);
    return streak(at, way, seen, more, corner);
}

// The grains that leap up from the shins of the nearest character when a surge
// strikes them. They fly around the body on both sides.
fn leaping(own: vec4<f32>, more: vec4<f32>, corner: vec2<f32>) -> Grain {
    let none = Grain(vec3<f32>(0.0), vec4<f32>(0.0));
    let who = rush.stands[0];
    if who.w < 0.5 {
        return none;
    }
    let wind = rush.strong.place.zw;
    let beside = vec2<f32>(-wind.y, wind.x);
    let lasts = mix(0.35, 0.80, own.x);
    let age = fract(rush.strong.time.x / lasts + own.y) * lasts;
    // It leapt when the sand struck, and flies on after that.
    var then = rush.strong;
    then.time.x -= age;
    let struck = strong_gust(then, who.xy, 0.0) * smoothstep(0.25, 0.62, strong_surge(then, who.xy));
    let seen = 1.0 - smoothstep(0.8 * LEAPS * struck, LEAPS * struck + 1e-4, own.z);
    if struck <= 0.02 || seen <= 0.0 {
        return none;
    }
    let side = select(-1.0, 1.0, own.w > 0.5);
    let aside = abs(2.0 * own.w - 1.0);
    // The wind takes hold of it: it starts slowly and ends with the others.
    let held = 1.0 - exp(-4.0 * age);
    let out_mps = mix(0.6, 4.2, aside * more.x);
    let along = -0.24 + CLUMPS_MPS * (age - 0.25 * held);
    let off = side * (0.10 + 0.16 * aside + out_mps * 0.42 * (1.0 - exp(-age / 0.42)));
    let game = who.xy + wind * along + beside * off;
    let up_mps = mix(0.8, 4.0, more.y * more.y) * (1.0 - 0.15 * aside);
    let up = 0.06 + 0.42 * more.z + up_mps * age - 4.6 * age * age;
    let ground = land_at(game).x;
    if up < 0.0 || ground <= NO_LAND {
        return none;
    }
    let level = wind * (CLUMPS_MPS * held) + beside * (side * out_mps * exp(-age / 0.42));
    let way = vec3<f32>(level.x, up_mps - 9.2 * age, -level.y);
    let fades = smoothstep(0.0, 0.04, age) * (1.0 - smoothstep(0.75 * lasts, lasts, age));
    return streak(vec3<f32>(game.x, ground + up, -game.y), way, seen * fades, more, corner);
}

// A grain at `at` as the eye sees it: a short streak along its `way`, which is
// in metres a second.
fn streak(at: vec3<f32>, way: vec3<f32>, seen: f32, more: vec4<f32>, corner: vec2<f32>) -> Grain {
    var out = Grain(vec3<f32>(0.0), vec4<f32>(0.0));
    let seconds = rush.strong.time.x;
    let to_eye = view.world_position - at;
    let far = max(length(to_eye), 0.05);
    let eye = to_eye / far;
    let pixel = 2.0 * far / (view.clip_from_view[1][1] * view.viewport.w);
    var along = way - eye * dot(way, eye);
    let across_eye = length(along) / max(length(way), 1e-4);
    along = select(normalize(cross(eye, vec3<f32>(0.0, 1.0, 0.0))), normalize(along), across_eye > 0.05);
    let beside = cross(eye, along);
    let size = GRAIN_M * mix(0.40, 1.0, fract(more.w * 13.0)) * mix(0.55, 1.0, smoothstep(1.5, 4.0, far));
    let half_wide = 0.5 * max(size, LEAST_PX * pixel);
    let half_long = max(0.5 * length(way) * HOLD_S * mix(0.10, 1.0, pow(fract(more.w * 29.0), 2.4)) * across_eye, half_wide);
    // About one in a hundred turns a face to the suns, for a moment.
    let turn = fract(more.w * 57.0 + seconds * 1.7);
    let flash = smoothstep(0.985, 0.990, turn) * smoothstep(1.0, 0.995, turn);
    let ground = rush.sun1.rgb * max(rush.way1.y, 0.0) + rush.sun2.rgb * max(rush.way2.y, 0.0) + rush.soft.rgb;
    // The eye that looks down on them sees their lit tops. Seen level, most have
    // the dull ochre of the ground, or they glitter like gold.
    let tops = smoothstep(0.24, 0.42, eye.y);
    // Some show their shaded side, or none could be made out over lit sand.
    let dark = fract(more.w * 7.0) > 0.74 && flash <= 0.0;
    let lit = select(mix(rush.look.grain_low.rgb, rush.look.grain_high.rgb, tops) * (mix(mix(0.42, 1.10, pow(fract(more.w * 41.0), 4.0)), 1.10 + 0.7 * pow(fract(more.w * 41.0), 2.0), tops) + 3.0 * mix(1.0, 0.35, smoothstep(4.0, 10.0, far)) * flash), rush.look.grain_dark.rgb, dark);
    // A grain drawn wider than it is hides less.
    let share = pow(min(size / (2.0 * half_wide), 1.0), 0.80);
    // Beside the lens it would look like a straw.
    let fades = smoothstep(1.5, 3.0, far) * (1.0 - smoothstep(15.0, 26.0, far))
        // Seen at a low angle, those far off pile up and glitter like gold dust.
        * mix(1.0, mix(0.10, 0.75, fract(more.w * 23.0)) * smoothstep(0.02, 0.30, eye.y), smoothstep(3.5, 8.0, far) * (1.0 - 0.7 * tops));
    out.light = vec4<f32>(rush.colour.rgb * ground * lit, seen * fades * max(share * mix(mix(0.70, 0.20, smoothstep(4.0, 8.0, far) * (1.0 - tops)), 1.0, pow(fract(more.w * 19.0), 2.0)), flash));
    out.world = at + along * (corner.x * half_long) + beside * (corner.y * half_wide);
    return out;
}

@if(!AFTER)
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
    let one = grain(id, corner.xy);
    if one.light.a > 0.0 {
        out.light = one.light;
        out.at = vec4<f32>(corner.xy, 2.0, 0.0);
        out.position = position_world_to_clip(one.world);
    }
    return out;
}

@if(AFTER)
@vertex
fn grain_vertex(@builtin(vertex_index) n: u32, @builtin(instance_index) id: u32) -> Varyings {
    var out: Varyings;
    out.position = vec4<f32>(2.0, 2.0, 2.0, 1.0);
    let corner = vec2<f32>(select(-1.0, 1.0, (n & 1u) == 1u), select(-1.0, 1.0, n >= 2u));
    let one = grain(id, corner);
    if one.light.a > 0.0 {
        out.light = one.light;
        out.at = vec4<f32>(corner, 2.0, dot(one.world - view.world_position, -view.world_from_view[2].xyz));
        out.position = view.unjittered_clip_from_world * vec4<f32>(one.world, 1.0);
    }
    return out;
}

// A grain's colour, and how much of the pixel it hides.
fn grain_shown(in: Varyings) -> vec4<f32> {
    let ends = 1.0 - in.at.x * in.at.x;
    let cover = saturate(1.5 * ends * (1.0 - in.at.y * in.at.y) * in.light.a);
    var colour = in.light.rgb;
    if rush.soft.w < 0.5 {
        colour = encode_22(min(colour, vec3<f32>(1.0)));
    }
    return vec4<f32>(colour * cover, cover);
}

@if(AFTER)
@fragment
fn grain_fragment(in: Varyings) -> @location(0) vec4<f32> {
    // The scene may be drawn smaller than the picture.
    let share = (in.position.xy - view.viewport.xy) / view.viewport.zw;
    let depth = textureLoad(depth_tex, vec2<i32>(view.main_pass_viewport.xy + share * view.main_pass_viewport.zw), 0);
    // Before the sky a single grain would hang there as a pale dot.
    if depth <= 0.0 || view.clip_from_view[3][2] / depth < in.at.w {
        discard;
    }
    return grain_shown(in);
}

fn interleaved(at: vec2<f32>) -> f32 {
    return fract(52.9829189 * fract(dot(at, vec2<f32>(0.06711056, 0.00583715))));
}

@if(!AFTER)
// The stream of sand before the scene at this pixel.
fn stream(clip: vec4<f32>) -> vec4<f32> {
    // The scene may be drawn smaller than the picture.
    let uv = (clip.xy - view.main_pass_viewport.xy) / view.main_pass_viewport.zw;
    let ndc = vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    let there = view.world_from_clip * vec4<f32>(ndc, 0.01, 1.0);
    let ray = normalize(there.xyz / there.w - view.world_position);
    var end = FAR_M;
    var sky = false;
    var behind = 0.0;
@if(DEPTH_PREPASS) {
    let depth = textureLoad(depth_prepass_texture, vec2<i32>(clip.xy), 0);
    sky = depth <= 0.0;
    if depth > 0.0 {
        let straight = max(dot(ray, -view.world_from_view[2].xyz), 1e-3);
        behind = -depth_ndc_to_view_z(depth) / straight;
        end = min(end, behind);
    }
}
    let wide = 2.0 / (view.clip_from_view[1][1] * view.main_pass_viewport.w);
    let shake = interleaved(clip.xy + 5.588 * floor(fract(rush.strong.time.x) * 64.0));
    var t = 0.7;
    var tau = 0.0;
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
            }
        }
        t += step;
    }
    // The soft shadow of the sand on the ground under it.
    var shade = 0.0;
    var fine_there = 1.0;
    var speck = 1.0;
    var shaded = 0.0;
    var heaped = 0.0;
    var feet = 0.0;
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
            // It gathers where the grains do. Far off it is one soft layer.
            let clear = (1.0 - smoothstep(0.05, 0.22, max(covers.x, covers.y))) * (1.0 - smoothstep(7.0, 12.0, end));
            if clear > 0.0 {
                // At the feet it would lie over the boots in level lines.
                feet = at_feet(game);
                fine_there = mix(1.0, 0.45 + 0.95 * clumps(lanes(over)), clear);
            }
            // It runs over the calm ground beside a body too, until the surge is there.
            let here = strong_surge(rush.strong, game);
            let calm = mix(1.0, parted(game).left_soft, smoothstep(0.10, 0.60, here));
            // Right behind its edge a surge is thickest.
            crisp = here * (1.0 - smoothstep(0.15, 0.75, strong_surge(rush.strong, game + wind * 1.3)));
            shaded = lee(game);
            // Ground that lies in its own shade gets little more of it, or the two
            // make a dark spot there.
            shade = shadow(game) * calm * (1.0 - 0.78 * shaded) * (1.0 - smoothstep(0.6 * FAR_M, FAR_M, end));
            heaped = around.heap;
            let q = flown(lanes(game), 0.0, rush.strong.time.x);
            let fine = 0.6 * noise(vec3<f32>(q.x / 0.62, q.y / 0.50, 4.0)) + 0.4 * noise(vec3<f32>(q.x / 0.21, q.y / 0.17, 6.0));
            holes = mix(1.0, (0.24 + 0.81 * broad(game)) * mix(0.40 + 1.15 * smoothstep(0.25, 0.75, fine), 1.0, smoothstep(18.0, 34.0, end)), shaded * (1.0 - 0.8 * smoothstep(9.0, 18.0, end)));
            // Over shaded ground the sand is darker, and its holes are clearer.
        }
    }
    // The dense foot, on the last of the way before the ground or a boot.
    var dense = 0.0;
    var dense_top = 0.0;
    var streak_there = 0.5;
    if !sky && end < FAR_M {
        let hit = view.world_position + ray * end;
        let floor_z = land_at(vec2<f32>(hit.x, -hit.z)).x;
        let up = select(max(hit.y - floor_z, 0.0), 0.0, on_ground);
        // The land map is seen from above. Under a roof, such as in a cave, it holds
        // the roof, and no sand of the gust runs there.
        let level = gentle(vec2<f32>(hit.x, -hit.z));
        if level > 0.0 && floor_z > NO_LAND && hit.y > floor_z - 0.5 && up < 2.0 * FOOT_M {
            let down = max(-ray.y, 0.05);
            // From a low camera the ground would lie behind a wall of fog.
            let way = min((2.0 * FOOT_M - up) / down, select(2.4, 1.3, on_ground));
            // It flies on a smooth sheet over the ripples, or they would bend it like
            // folded cloth.
            let sheet = select(0.0, clamp((floor_z - hit.y) / down, -0.9, 0.9), on_ground);
            for (var n = 0; n < 4; n++) {
                let back = way * (f32(n) + 0.5) / 4.0;
                let p = hit - ray * (back + sheet);
                let game = vec2<f32>(p.x, -p.z);
                // Its top is torn, and flies with the wind.
                let gather = mix(clumps(lanes(game)), 0.45, smoothstep(7.0, 14.0, end));
                let high = (up + back * down) / (FOOT_M * mix(0.45, 1.5, gather));
                let one = foot(game) * (0.18 + 1.35 * gather) * exp(-high * high) * way / 4.0;
                dense += one;
                dense_top += one * smoothstep(0.10, 0.75, high);
            }
            dense_top /= max(dense, 1e-4);
            // Beside the lens it would be a smooth fog.
            dense = WALL * FOOT_MOST * (1.0 - exp(-dense * FOOT_THICK)) * mix(0.45, 1.0, smoothstep(1.2, 3.6, end));
            // It is made of streaks, and the ground shows sharp between them.
            let middle = hit - ray * (sheet + min(max(0.07 - up, 0.0) / down, 1.0));
            streak_there = streaks(lanes(vec2<f32>(middle.x, -middle.z)), wide * end);
            // Beside the lens a streak would be a long line.
            streak_there = mix(streak_there, 0.55, 0.55 * (1.0 - smoothstep(2.0, 4.5, end)));
            // On a slope that faces the camera they would stand upright as smears.
            streak_there = mix(streak_there, 0.55, 0.75 * shaded * smoothstep(4.0, 8.0, end));
            dense *= mix(0.50, 1.12, streak_there);
            dense *= level;
            // A crest near the camera keeps its shape.
            dense *= 1.0 - 0.5 * select(0.0, 1.0, on_ground) * (1.0 - smoothstep(0.05, 0.24, -ray.y)) * (1.0 - smoothstep(11.0, 18.0, end));
        }
    }
    let ground = rush.sun1.rgb * max(rush.way1.y, 0.0) + rush.sun2.rgb * max(rush.way2.y, 0.0) + rush.soft.rgb;
    // Shaded sand keeps its warmth.
    var warm = rush.colour.rgb * ground * rush.look.shade.rgb * shade;
    if rush.soft.w < 0.5 {
        // There the picture holds encoded colour, in which the same share taken
        // away would leave the ground black.
        let lit = rush.colour.rgb * ground;
        let left = encode_22(vec3<f32>(1.0 - shade)).x;
        warm = max(encode_22(min(lit * (1.0 - shade) + warm, vec3<f32>(1.0))) - encode_22(min(lit, vec3<f32>(1.0))) * left, vec3<f32>(0.0));
        shade = 1.0 - left;
    }
    if tau <= 0.0 && dense <= 0.0 {
        return vec4<f32>(warm, shade);
    }
    // Along the ground the eye looks through more of it. It stays a veil.
    let tau_seen = max(tau, 1e-5);
    tau *= 1.0 + 1.6 * crisp;
    tau *= 3.6 * min(rush.land.w, 1.5) * mix(0.30, 1.0, saturate(3.2 * abs(ray.y)));
    // The soft layer stays thin. Its grains, its bright top and its shadow
    // show a surge. A body in it can always be made out.
    let most = select(select(0.12, mix(mix(0.38, 0.58, smoothstep(7.5, 17.0, end)), 0.57, max(heaped, crisp)), on_ground), 0.62, end >= 30.0 || sky);
    let cover = before_hull * (1.0 - 0.65 * feet) * saturate(most * (1.0 - exp(-tau / most)) * speck * holes * mix(1.0, fine_there, smoothstep(0.03, 0.30, tau)));
    let onward = saturate(max(phase(dot(ray, rush.way1.xyz), 0.55), phase(dot(ray, rush.way2.xyz), 0.55)) / phase(0.9, 0.55));
    var colour = rush.colour.rgb * rush.look.veil.rgb * ground * mix(0.66, mix(1.34, 1.75, onward), light / tau_seen) * mix(1.0, 0.56, shaded)
        // Dense sand is warmer, or it would look like foam.
        * mix(vec3<f32>(1.0), rush.look.veil_dense.rgb, max(max(heaped, crisp), select(0.0, 1.0 - smoothstep(9.0, 20.0, end), on_ground)));
    // Over the blue sky it takes a little more than it gives, or it turns pale.
    var taken = min(cover + 0.10 * (1.0 - exp(-1.5 * tau)) * before_hull, 1.0);
    var shown = cover;
    if sky {
        colour = dot(colour, vec3<f32>(0.25, 0.65, 0.10)) * rush.look.veil_sky.rgb;
        shown = 0.7 * cover;
        taken = min(1.3 * shown, 1.0);
    }
    if dense > 0.0 {
        // Umber at its foot, and the pale gold of the lit ripples on top.
        let foot_colour = rush.colour.rgb * ground * mix(rush.look.foot_low.rgb, rush.look.foot_high.rgb, dense_top) * mix(0.76, 1.16, streak_there) * mix(1.0, 0.62, shaded);
        let both = shown + dense * (1.0 - shown);
        colour = (colour * shown + foot_colour * dense * (1.0 - shown)) / max(both, 1e-4);
        taken = 1.0 - (1.0 - taken) * (1.0 - dense);
        shown = both;
    }
    if rush.soft.w < 0.5 {
        colour = encode_22(min(colour, vec3<f32>(1.0)));
    }
    // It also takes a little of the suns from the ground under it.
    return vec4<f32>(warm * (1.0 - taken) + colour * shown, 1.0 - (1.0 - taken) * (1.0 - shade));
}

@if(!AFTER)
@fragment
fn fragment(in: Varyings) -> @location(0) vec4<f32> {
    if in.at.z > 2.5 {
        return stream(in.position);
    }
@if(DEPTH_PREPASS) {
    // Before the sky a single grain would hang there as a pale dot.
    if textureLoad(depth_prepass_texture, vec2<i32>(in.position.xy), 0) <= 0.0 {
        discard;
    }
}
    return grain_shown(in);
}
