// Wind ripples with real height on the ground's sand (`SAND_RELIEF`), when
// the area's ground file has a `[sand]` table (`kjk_game::sand_relief`).
// `sand_height` is the one height of the sand: the ripples of the field
// (binding 77), their curve and their smaller waves, and the boots' prints
// pressed through them. The depth prepass and the main pass trace it from
// the top of a slab over the floor's face. The light reads it for the
// shadows of both suns, for the sky over the troughs and for the shade of
// the lee faces and the prints. The floor's mesh and its collision keep
// their shape. The game plants the feet on a copy of `sand_height`
// (`SandFloor::height` in `sand_relief.rs`), and the approved test
// `sand_relief_agrees` holds the two together.

import bevy_pbr::render::mesh_view_bindings::view;
@if(!PREPASS_PIPELINE) import bevy_pbr::render::mesh_view_bindings::globals;
import kjk::ground_compose::{ground, ground_surface_sampler, creature_prints_index, creature_prints_tiles, sand_calm, sand_deep, sand_forms, sand_painted, sand_ripples, ripples_there, sand_form, sand_rise, sand_risen, sand_suns, sand_tops, sand_trod};
import kjk::sand_switches::{SHORT_SEARCH, STORED_HEIGHTS, STORED_SHADE};
import kjk::ground_stamps::{BOOT_PRINT_HALF_M, boot_age, boot_number, boot_record, boot_row, stamp_f, stamps};

// Bevy's clock, which the prints' ages are counted on: binding 11 of the
// main pass's view, and binding 1 of the prepass's, which no module of
// Bevy's declares.
@if(PREPASS_PIPELINE) @group(0) @binding(1) var<uniform> globals: bevy_render::globals::Globals;

// How far over the face the trace starts, in metres: over the highest
// ripple with a print's spill on it.
const SLAB_M: f32 = 0.165;
// The trace's steps a metre along the floor, and the most it takes.
const TRACE_STEPS_M: f32 = 135.0;
const TRACE_MOST: f32 = 768.0;
// The farthest a pixel is traced, in metres from the camera.
const TRACE_REACH_M: f32 = 30.0;
// The farthest the sky over the troughs is looked for, and where that
// starts to fade, in metres from the camera.
const SKY_REACH_M: vec2<f32> = vec2<f32>(9.0, 18.0);
// How far from a sole's centre a boot changes the sand, in metres.
const SOLE_REACH_M: f32 = 0.25;
// How far up and down the wind from a sole's centre the sand is read to
// know whether the boot broke a crest from its windward or its lee side.
const SOLE_WIND_M: f32 = 0.055;
// The least distance to each side over which the sand's slope is taken, in
// metres.
const SLOPE_M: f32 = 0.004;

// How deep a point lies in a ripple's shadow, at most, either way from 0, in
// the suns' map (`sand_maps.wesl`).
const SUN_RANGE: f32 = 2.0;
// The floor's two tilts, as a rise over a run, that the suns' map is drawn for.
const SUN_TILT: f32 = 0.12;

// The face of the floor under the pixel before the trace, as the main
// pass found it (`sand_bed`): the light reads the ripples' tilt from it.
var<private> sand_base: vec3<f32>;
// The height of the floor under the pixel, in world space.
var<private> sand_eye_floor: f32;

// The weights of a quadratic B-spline over three samples, `t` from the
// middle one.
fn sand_spline(t: f32) -> vec3<f32> {
    return vec3<f32>(0.5 * (0.5 - t) * (0.5 - t), 0.75 - t * t, 0.5 * (0.5 + t) * (0.5 + t));
}

fn sand_soft_min(a: f32, b: f32, width: f32) -> f32 {
    let t = max(0.0, width - abs(a - b));
    return min(a, b) - 0.25 * t * t / width;
}

// The ripples' height at `p` (metres along and across the wind from the
// field's centre) before the swells weaken it. The field's height is read
// bent, so its lee faces stand steep under a rounded lip, with smaller waves
// on its windward backs.
fn sand_ripple(p: vec2<f32>) -> f32 {
    let size = vec2<i32>(textureDimensions(sand_ripples));
    let q = p * ground.sand_field.z + 0.5 * vec2<f32>(size);
    let c = round(q);
    let u = q - c;
    let wx = sand_spline(u.x);
    let wy = sand_spline(u.y);
    let dw = vec3<f32>(u.x - 0.5, -2.0 * u.x, u.x + 0.5);
    var height = 0.0;
    var grade = 0.0;
    for (var i = 0; i < 3; i++) {
        for (var j = 0; j < 3; j++) {
            let at = clamp(vec2<i32>(c) + vec2<i32>(i - 1, j - 1), vec2<i32>(0), size - 1);
            let row = wy[j] * f32(textureLoad(sand_ripples, at, 0).r) * ground.sand_field.w;
            height += wx[i] * row;
            grade += ground.sand_field.z * dw[i] * row;
        }
    }
    // The foot of the slope flattens and its shoulder steepens; the last
    // millimetres ease into the crown.
    let s = ground.sand_shape.x;
    let z = clamp((height - 0.008 * s) / (0.036 * s), 0.0, 1.0);
    height -= 0.024 * s * z * (1.0 - z) + ground.sand_shape.y * smoothstep(0.85, 1.0, z);
    // The slope along the wind keeps the smaller waves on the windward backs.
    let phase = 84.0 * p.x + 2.4 * sin(5.1 * p.y + 7.0 * p.x) + 0.76 * sin(14.0 * p.y - 4.0 * p.x);
    let back = smoothstep(0.015, 0.14, grade) * (1.0 - smoothstep(0.68, 0.97, z));
    height += back * 0.5 * ground.sand_shape.z * sin(phase - 0.26 * cos(phase)) * (0.78 + 0.22 * sin(17.0 * p.x + 8.0 * p.y));
    return height;
}

// The ripples' height at `game` (game X and Y) with no print in them, in
// metres over the floor's face. It fades out at the field's edges and far
// from the camera.
fn sand_rest(game: vec2<f32>) -> f32 {
    let flow = normalize(ground.hex_look.zw);
    let rel = game - ground.sand_field.xy;
    let p = vec2<f32>(dot(rel, flow), dot(rel, vec2<f32>(-flow.y, flow.x)));
    let edge = max(abs(p.x), abs(p.y));
    if edge >= ground.sand_reach.y {
        return 0.0;
    }
    var height = sand_ripple(p);
    let s = ground.sand_shape.x;
    // The ripples obey the swells: strong on the long side, none on the steep
    // one, where the loose sand lies flat.
    if ground.sand_shape.w > 0.0 {
        height = mix(0.0099 * s, height, sand_form(p).y);
    }
    height = mix(0.0099 * s, height, ripples_there(game));
    let camera = vec2<f32>(view.world_position.x, -view.world_position.z);
    return height * (1.0 - smoothstep(ground.sand_reach.x, ground.sand_reach.y, edge))
        * (1.0 - smoothstep(ground.sand_reach.z, ground.sand_reach.w, distance(game, camera)));
}

// How deep a boot sinks into dry sand under the resting ripples, in metres.
const PIT_M: f32 = 0.054;
// The deepest any print reaches under the floor's face, for the traces.
const PIT_MOST_M: f32 = 0.066;

fn sand_soft_max(a: f32, b: f32, width: f32) -> f32 {
    return -sand_soft_min(-a, -b, width);
}

// The angle of `turns` whole turns, without the whole ones.
fn sole_turn(turns: f32) -> f32 {
    return 6.2831853 * fract(turns);
}

// How a sole changes the sand at a point `delta` from its centre (game X
// and Y), in metres: negative where it cuts, positive where it banks.
// `sole` is the point in the sole's own frame over `scale`, x outward and y
// ahead, `heading` the way it points, `h` the ripples' height there, `rest`
// theirs up the wind from the sole, at its centre and down the wind, `age`
// the print's age in seconds, `seed` a number of its own from 0 to 1 and
// `filled` how far the wind has filled it, from 0 to 1. `SandFloor::sole` is
// the game's copy.
fn sand_sole(sole: vec2<f32>, scale: f32, delta: vec2<f32>, wind: vec2<f32>, heading: vec2<f32>, h: f32, rest: vec3<f32>, age: f32, seed: f32, filled: f32) -> f32 {
    let settle = smoothstep(0.03, 1.1, age);
    let press = smoothstep(0.0, 0.105, age);
    // One long bowl, wider at the toes. Dry sand keeps neither the waist nor
    // the edge of a sole: its outline is slumped in lobes that no two share.
    // Each phase stays within one turn, or the graphics card's sine is too
    // coarse to agree with the game's.
    let turn = 6.2831853 * seed;
    let y = sole.y * (1.0 + 0.08 * sin(sole_turn(3.7 * seed)));
    let ahead = smoothstep(-0.10, 0.11, y);
    let out = vec2<f32>(sole.x + 0.010 * ahead, y - clamp(y, -0.088, 0.080));
    let way = atan2(0.55 * y, sole.x);
    let lobes = 0.0065 * sin(2.0 * way + turn) + 0.0055 * sin(3.0 * way + sole_turn(2.7 * seed)) + 0.0018 * sin(5.0 * way + sole_turn(5.1 * seed));
    let d = (length(out) - mix(0.036, 0.052, ahead)) * scale + lobes * smoothstep(0.02, 0.10, length(sole));
    let base = 0.25 * (rest.x + 2.0 * rest.y + rest.z);
    // The walls fall in to the slope at which loose sand stands, down to a
    // small round floor that is deepest under the toes.
    let deep = PIT_M * mix(1.10, 1.0, settle) * mix(0.74, 1.0, ahead);
    let slope = mix(0.95, 0.66, settle);
    let pit = base - deep + slope * sand_soft_max(0.0, d + 0.034, 0.022);
    // The wind's own sand comes in over the wall on the wind's side. It lies
    // level behind its front and falls down a slope ahead of it, and the front
    // creeps across the print until it has passed the far rim.
    let along = dot(delta, wind);
    let side = dot(delta, vec2<f32>(-wind.y, wind.x));
    let reach = 0.085 + 0.095 * abs(dot(heading, wind));
    // It takes four fifths of the time to pass what the eye sees of the print.
    let half = filled * filled * filled;
    let passed = filled * (0.62 + 0.38 * half * half);
    let front = mix(-reach - 0.03, SOLE_REACH_M + 0.23, passed) + 0.016 * sin(27.0 * side + turn) + 0.008 * sin(61.0 * side + sole_turn(2.0 * seed));
    let behind = front - along;
    let drift = mix(base, h, smoothstep(0.02, 0.17, behind)) - 0.005 - 0.55 * sand_soft_max(0.0, -behind, 0.030);
    // The rim of pushed-out sand, thick in places and broken in others. It
    // stands until the front reaches it.
    let thick = clamp(0.62 + 0.42 * sin(way + sole_turn(1.9 * seed)) + 0.34 * sin(3.0 * way + sole_turn(4.3 * seed)), 0.06, 1.35);
    let off = (d - 0.052) / select(0.036, 0.017, d < 0.052);
    let rim = 0.018 * thick * mix(0.6, 1.0, settle) * exp(-off * off) * (1.0 - smoothstep(-0.02, 0.09, behind));
    let surface = sand_soft_min(h + rim, sand_soft_max(pit, drift, 0.010), 0.010);
    let edge = 1.0 - smoothstep(0.215, 0.249, length(delta));
    // The ripples close over the place once the front is well past.
    return edge * press * (1.0 - smoothstep(0.06, 0.21, behind)) * (surface - h);
}

// The change that the print of record `s` makes at `delta` from its centre.
fn sand_print(s: u32, delta: vec2<f32>, wind: vec2<f32>, h: f32, rest: vec3<f32>) -> f32 {
    let across = unpack2x16float(stamps[s + 2u]);
    let along = unpack2x16float(stamps[s + 3u]);
    let sole = vec2<f32>(dot(across, delta), dot(along, delta)) * BOOT_PRINT_HALF_M;
    let scale = inverseSqrt(dot(along, along)) / BOOT_PRINT_HALF_M;
    let seed = f32(stamps[s + 7u] & 1023u) / 1024.0;
    // In whole milliseconds. The clock's own rounding differs between the
    // graphics card and the game, and a new print sinks fast enough to show it.
    let age = round(boot_age(stamps[s + 7u], globals.time) * 1000.0) * 0.001;
    return sand_sole(sole, scale, delta, wind, normalize(along), h, rest, age, seed, stamp_f(s + 4u));
}

fn sand_swell(game: vec2<f32>) -> f32 {
    let rel = game-ground.sand_field.xy;
    let wind = normalize(ground.hex_look.zw);
    let p = vec2<f32>(dot(rel,wind),dot(rel,vec2<f32>(-wind.y,wind.x)));
    let edge = max(abs(p.x),abs(p.y));
    let camera = vec2<f32>(view.world_position.x,-view.world_position.z);
    if ground.sand_shape.w == 0.0 || edge >= ground.sand_reach.y {
        return 0.0;
    }
    return ground.sand_shape.w*sand_form(p).x
        * (1.0-smoothstep(ground.sand_reach.x,ground.sand_reach.y,edge))
        * (1.0-smoothstep(ground.sand_reach.z,ground.sand_reach.w,distance(game,camera)));
}

// The sand's height at `game` (game X and Y) with the boots' prints, in
// metres over the floor's face. The prints are the boots' records in the
// four index cells nearest the point (`ground_stamps`). A cut wins over a
// bank where prints overlap.
// Press the ripple layer before adding the bank. A print on a swell
// should sink only into loose grains, never through the whole bank.
fn sand_pressed(game: vec2<f32>) -> f32 {
    let h = sand_rest(game);
    let share = sand_share(vec2<f32>(game.x, -game.y));
    if stamps[12] == 0u || share <= 0.0 {
        return h;
    }
    let origin = vec2<i32>(floor(game * 2.0 - 0.5));
    let wind = normalize(ground.hex_look.zw);
    var cut = 0.0;
    var bank = 0.0;
    for (var i = 0; i < 4; i++) {
        let row = boot_row(origin + vec2<i32>(i % 2, i / 2));
        for (var j = 0u; j < 16u; j++) {
            let number = boot_number(row, j);
            if number == 0u {
                break;
            }
            let s = boot_record(number);
            let at = vec2<f32>(stamp_f(s), stamp_f(s + 1u));
            let delta = game - at;
            if dot(delta, delta) > SOLE_REACH_M * SOLE_REACH_M {
                continue;
            }
            let rest = vec3<f32>(sand_rest(at - wind * SOLE_WIND_M), sand_rest(at), sand_rest(at + wind * SOLE_WIND_M));
            let change = sand_print(s, delta, wind, h, rest) * share;
            bank = max(bank, change);
            cut = max(cut, -change);
        }
    }
    // A bank gives way gradually where another print cuts it.
    return h - cut + bank * (1.0 - smoothstep(0.0, 0.006, cut));
}

fn sand_height(game: vec2<f32>) -> f32 {
    return sand_pressed(game) + sand_swell(game);
}

// `sand_height` at a world point seen from above (world X and Z).
fn sand_at(world: vec2<f32>) -> f32 {
    return sand_height(vec2<f32>(world.x, -world.y));
}

// The floor's face at `w` (world space), from the position's derivatives,
// facing up. Call it where every pixel of the quad runs.
fn sand_bed(w: vec3<f32>) -> vec3<f32> {
    let n = cross(dpdy(w), dpdx(w));
    return normalize(select(-n, n, n.y >= 0.0) + vec3<f32>(0.0, 1e-12, 0.0));
}

// The floor's tilt under a pixel: the mesh's smooth normal where it lies near
// the face's own. It runs on across the edge between two faces, where the
// faces' own planes would cut the ripples in two.
fn sand_tilt(bed: vec3<f32>, normal: vec3<f32>) -> vec3<f32> {
    let size = dot(normal, normal);
    if size < 1.0e-6 {
        return bed;
    }
    let smooth_up = normal * inverseSqrt(size) * select(-1.0, 1.0, normal.y >= 0.0);
    return normalize(mix(bed, smooth_up, smoothstep(0.90, 0.96, dot(bed, smooth_up))));
}

// The height at the share `share` of a ray, whose nine heights `swell` lie at
// the squares of even steps.
fn sand_along(swell: ptr<function, array<f32, 9>>, share: f32) -> f32 {
    let at = 8.0 * sqrt(max(share, 0.0));
    let i = clamp(i32(at), 0, 7);
    return mix((*swell)[i], (*swell)[i + 1], at - f32(i));
}

// The slope of the raised swells at `w` (world space), as the metres they rise
// per metre along world X and Z.
fn sand_rise_slope(w: vec3<f32>) -> vec2<f32> {
    return sand_risen(vec2<f32>(w.x, -w.z)).yz;
}

// The normal `n` of the floor as the raised swells of slope `slope` tilt it.
fn sand_raised(n: vec3<f32>, slope: vec2<f32>) -> vec3<f32> {
    return normalize(n - vec3<f32>(slope.x, 0.0, slope.y) * n.y);
}

// The floor's face under the raised swells, from the face `bed` that is drawn
// and the mesh's `normal`, which is the floor's own. The painted shade and the
// light keep to it.
fn sand_floor(bed: vec3<f32>, normal: vec3<f32>, slope: vec2<f32>) -> vec3<f32> {
    let face = sand_raised(bed, -slope);
    // Under a raised crest the triangles are flat where the swell bends, so
    // their faces say little there and the mesh's own normal is taken.
    let size = dot(normal, normal);
    if dot(slope, slope) == 0.0 || size < 1.0e-6 {
        return sand_tilt(face, normal);
    }
    let up = normal * inverseSqrt(size) * select(-1.0, 1.0, normal.y >= 0.0);
    return normalize(mix(face, up, smoothstep(0.70, 0.82, dot(face, up))));
}

// The point the camera sees on the sand through the face's point `w`: the
// view ray marched down from the top of the slab to its first crossing of
// the sand, which is then halved eight times.
// `bed` is the floor's face without the raised swells. Their height is added
// along the ray, or the trace would go wrong wherever a crest bends.
fn sand_trace(w: vec3<f32>, bed: vec3<f32>) -> vec3<f32> {
    sand_eye_floor = w.y;
    if distance(view.world_position.xz, w.xz) > TRACE_REACH_M {
        return w;
    }
    let toward = view.world_position.xyz - w;
    let len = max(length(toward), 0.001);
    let ray = toward / len;
    let rate = max(dot(bed, ray) / max(0.2, bed.y), 0.001);
    let top = min(min(SLAB_M / rate, len * 0.999), ground.sand_reach.w);
    let count = i32(clamp(ceil(top * TRACE_STEPS_M), 5.0, TRACE_MOST));
    let stride = top / f32(count);
    // The swells bend slowly, so nine heights along the ray are enough. They
    // lie close together near the face, where the ray meets the sand.
    var swell = array<f32, 9>();
    if ground.sand_rise[0].x > 0.0 {
        let here = sand_rise(vec2<f32>(w.x, -w.z));
        for (var i = 1; i < 9; i++) {
            let share = f32(i) / 8.0;
            let p = w.xz + ray.xz * (top * share * share);
            swell[i] = sand_rise(vec2<f32>(p.x, -p.y)) - here;
        }
    }
    var front = top;
    var behind = 0.0;
    for (var i = 0; i <= count; i++) {
        let t = top - stride * f32(i);
        if sand_at(w.xz + ray.xz * t) + sand_along(&swell, t / top) >= rate * t {
            behind = t;
            break;
        }
        front = t;
    }
    for (var i = 0; i < 8; i++) {
        let t = (front + behind) * 0.5;
        if sand_at(w.xz + ray.xz * t) + sand_along(&swell, t / top) >= rate * t {
            behind = t;
        } else {
            front = t;
        }
    }
    return w + ray * max(behind, 0.0);
}

// How near the camera the stored ripples' samples can be told apart, in
// metres: closer than x the ripples are worked out in full, past y they come
// from the maps alone.
const SHARP_M: vec2<f32> = vec2<f32>(4.5, 6.0);

// How much of the pixel at the world point `at` takes the ripples in full.
fn sand_sharp(at: vec2<f32>) -> f32 {
    return 1.0 - smoothstep(SHARP_M.x, SHARP_M.y, distance(at, view.world_position.xz));
}

// The ripples' height at `at` without a print, in full.
fn sand_full(at: vec2<f32>) -> f32 {
    let uv = sand_uv(at);
    let keep = textureSampleLevel(sand_forms, ground_surface_sampler, uv, 0.0).y * ripples_there(vec2<f32>(at.x, -at.y));
    return sand_kept(at, uv) * mix(0.0099 * ground.sand_shape.x, sand_ripple((uv - 0.5) / ground.sand_layer.z), keep);
}

// The prints of creatures that a mod describes lie in tiles over the area
// (`kjk_game::creature_prints`, which has the same numbers): a tile's side in
// metres and in texels, the texels of its neighbours that it repeats on each
// side, and how many tiles the picture holds along a side.
const TILE_M: f32 = 4.0;
const TILE_SIDE: f32 = 256.0;
const TILE_EDGE: f32 = 2.0;
const TILES_ACROSS: u32 = 12u;
// The highest rim and the deepest hole of such a print, in metres.
const DEEP_RIM_M: f32 = 0.16;
const DEEP_MOST_M: f32 = 0.45;
// Where these prints start to fade and where they are gone, in metres from the
// camera.
const DEEP_REACH_M: vec2<f32> = vec2<f32>(60.0, 80.0);
// The steps down through such a print, at most.
const DEEP_STEPS: f32 = 96.0;
// The rise over run of the low sun that shades such a print. The real suns
// stand too high to draw its walls.
const DEEP_LOW_SUN: f32 = 0.26;

// Whether a tile with such prints lies near the pixel. Nothing below runs
// without one.
var<private> near_deep: bool;

// How far a floor may lie from a tile's own and still show its prints, in
// metres. A dune over a cave shows none of those on the cave's floor.
const DEEP_FLOOR_M: f32 = 3.0;

// The number of the tile in the index's cell `cell`, 0 for none on the floor
// that the pixel shows (`sand_eye_floor`).
fn deep_number(cell: vec2<i32>) -> u32 {
    let entry = textureLoad(creature_prints_index, cell & vec2<i32>(255), 0).r;
    let floor_y = f32(entry >> 8u) * 0.1 - 1000.0;
    return select(0u, entry & 255u, abs(floor_y - sand_eye_floor) < DEEP_FLOOR_M);
}

// The number of the tile at `game` (game X and Y), 0 for none.
fn deep_tile(game: vec2<f32>) -> u32 {
    if textureDimensions(creature_prints_index).x == 1u {
        return 0u;
    }
    return deep_number(vec2<i32>(floor(game / TILE_M)));
}

// How far a creature's print moves the sand at the world point `at` seen from
// above, in metres, and how much of the ripples it takes away.
fn deep_at(at: vec2<f32>) -> vec2<f32> {
    if !near_deep {
        return vec2<f32>(0.0);
    }
    let game = vec2<f32>(at.x, -at.y);
    let number = deep_tile(game);
    if number == 0u {
        return vec2<f32>(0.0);
    }
    let tile = vec2<f32>(f32((number - 1u) % TILES_ACROSS), f32((number - 1u) / TILES_ACROSS));
    let inside = fract(game / TILE_M) * (TILE_SIDE - 2.0 * TILE_EDGE) + TILE_EDGE;
    let uv = (tile * TILE_SIDE + inside) / (TILE_SIDE * f32(TILES_ACROSS));
    return textureSampleLevel(creature_prints_tiles, ground_surface_sampler, uv, 0.0).xy
        * (1.0 - smoothstep(DEEP_REACH_M.x, DEEP_REACH_M.y, distance(at, view.world_position.xz)));
}

// Looks for tiles with prints within `beside` metres of the way from `a` to
// `b` (world X and Z).
fn deep_gather(a: vec2<f32>, b: vec2<f32>, beside: f32) {
    near_deep = false;
    if textureDimensions(creature_prints_index).x == 1u {
        return;
    }
    let low = vec2<i32>(floor((min(a, b) - beside) / TILE_M));
    let high = min(vec2<i32>(floor((max(a, b) + beside) / TILE_M)), low + 3);
    for (var y = low.y; y <= high.y; y++) {
        for (var x = low.x; x <= high.x; x++) {
            // World Z runs against game Y.
            near_deep = near_deep || deep_number(vec2<i32>(x, -1 - y)) != 0u;
        }
    }
}

// Whether the sand at the world point `at` lies so far under the floor's mesh
// that a ray toward a sun would hit the mesh.
fn sand_is_deep(at: vec2<f32>) -> bool {
    return deep_at(at).x < -0.02;
}

// How much of the sun along `sun` reaches the point `p` past a creature's
// print.
fn deep_sun(p: vec2<f32>, sun: vec3<f32>, bed: vec3<f32>) -> f32 {
    if !near_deep {
        return 1.0;
    }
    let start = deep_at(p).x;
    let rise = dot(sun, bed) / max(bed.y, 0.2);
    var visibility = 1.0;
    for (var i = 1; i <= 12; i++) {
        let t = 0.04 * f32(i);
        let h = start + t * rise;
        if h > DEEP_RIM_M {
            break;
        }
        visibility = min(visibility, 1.0 - smoothstep(0.002, 0.008 + 0.05 * t, deep_at(p + sun.xz * t).x - h));
    }
    return visibility;
}

// How much of the sky the point `p` sees past a creature's print.
fn deep_sky(p: vec2<f32>) -> f32 {
    if !near_deep {
        return 1.0;
    }
    let h = deep_at(p).x;
    var open_sky = 0.0;
    var dir = vec2<f32>(0.9238795, 0.3826834);
    for (var k = 0; k < 8; k++) {
        var horizon = 0.0;
        for (var j = 0; j < 3; j++) {
            let radius = 0.09 * f32(1u << u32(j));
            horizon = max(horizon, (deep_at(p + radius * dir).x - h) / radius);
        }
        open_sky += 1.0 / (1.0 + horizon * horizon);
        dir = vec2<f32>(dir.x - dir.y, dir.x + dir.y) * 0.70710678;
    }
    return open_sky * 0.125;
}

// `sand_print_shadow` for a creature's print.
fn deep_shadow(at: vec2<f32>, way: vec2<f32>) -> f32 {
    if !near_deep {
        return 0.0;
    }
    let start = deep_at(at).x;
    var shadow = 0.0;
    for (var i = 1; i <= 10; i++) {
        let t = 0.05 * f32(i);
        let block = deep_at(at + way * t).x - start - DEEP_LOW_SUN * t;
        shadow = max(shadow, smoothstep(0.0, 0.006 + 0.16 * t, block));
    }
    return shadow * 0.85 * smoothstep(0.004, 0.03, -start);
}

// The point that the camera sees where a creature's prints are near: the way of
// the ray from over the highest rim down to under the deepest hole.
fn deep_search(w: vec3<f32>, ray: vec3<f32>, rate: f32, climb: f32, most: f32) -> vec3<f32> {
    let flip = vec2<f32>(1.0, -1.0);
    let raised = sand_risen(w.xz * flip).x;
    let high = min((DEEP_RIM_M + ground.sand_layer.x + ground.sand_shape.w) / rate, most);
    let low = -min(DEEP_MOST_M / rate, 8.0);
    let steps = i32(clamp(ceil((high - low) * 40.0), 24.0, DEEP_STEPS));
    var front = high;
    var behind = low;
    var over_front = 1.0;
    var over_behind = 0.0;
    var found = false;
    for (var i = 1; i <= steps + 4; i++) {
        if i > steps && !found {
            break;
        }
        let t = select(high + (low - high) * f32(i) / f32(steps), 0.5 * (front + behind), found);
        let at = w.xz + ray.xz * t;
        let over = rate * t - sand_quick(at) - (sand_risen(at * flip).x - raised - climb * t);
        if over <= 0.0 {
            behind = t;
            over_behind = over;
            if !found {
                found = true;
                i = steps;
            }
        } else {
            front = t;
            over_front = over;
        }
    }
    return w + ray * mix(front, behind, over_front / max(over_front - over_behind, 1.0e-7));
}

// The boots' prints near the pixel (`sand_gather`), by record number. Every
// stored height of the pixel then looks at these alone.
var<private> near_prints: array<u32, 8>;
var<private> near_count: u32;
// How much of the pixel lies in a boot's print, once `sand_light` has run.
var<private> sand_printed: f32;
// How much of the pixel lies in the hollow of one, and not on its rim.
var<private> sand_pit: f32;
// The rise over run of the low sun that shades a print.
const LOW_SUN: f32 = 0.17;

// Where the world point `at` seen from above lies on the sand's maps, from 0
// to 1.
fn sand_uv(at: vec2<f32>) -> vec2<f32> {
    let flow = normalize(ground.hex_look.zw);
    let rel = vec2<f32>(at.x, -at.y) - ground.sand_field.xy;
    return vec2<f32>(dot(rel, flow), dot(rel, vec2<f32>(-flow.y, flow.x))) * ground.sand_layer.z + 0.5;
}

// How much of the ripples and swells stands at the world point `at`, whose
// place on the maps is `uv`: they fade at the field's edges and far from the
// camera.
fn sand_kept(at: vec2<f32>, uv: vec2<f32>) -> f32 {
    let edge = max(abs(uv.x - 0.5), abs(uv.y - 0.5)) / ground.sand_layer.z;
    return (1.0 - smoothstep(ground.sand_reach.x, ground.sand_reach.y, edge))
        * (1.0 - smoothstep(ground.sand_reach.z, ground.sand_reach.w, distance(at, view.world_position.xz)));
}

// How much of a print stands at the world point `at`: it fades with the
// ripples around it.
fn sand_share(at: vec2<f32>) -> f32 {
    return smoothstep(0.0, 0.3, sand_kept(at, sand_uv(at)));
}

// The stored ripple at `uv` as its swell's strength `keep` leaves it.
fn sand_top(uv: vec2<f32>, keep: f32) -> f32 {
    return mix(0.0099 * ground.sand_shape.x, textureSampleLevel(sand_tops, ground_surface_sampler, uv + ground.sand_layer.w, 0.0).x, keep);
}

// `sand_rest` from the maps: x with no swell under it, y the swell alone.
fn sand_stored(at: vec2<f32>) -> vec2<f32> {
    let uv = sand_uv(at);
    let form = textureSampleLevel(sand_forms, ground_surface_sampler, uv, 0.0);
    return vec2<f32>(sand_top(uv, form.y * ripples_there(vec2<f32>(at.x, -at.y))), ground.sand_shape.w * form.x) * sand_kept(at, uv);
}

// `sand_pressed` over the resting height `h`, for the gathered prints alone.
fn sand_trodden(at: vec2<f32>, h: f32) -> f32 {
    let share = sand_share(at);
    if share <= 0.0 {
        return h;
    }
    let game = vec2<f32>(at.x, -at.y);
    let wind = normalize(ground.hex_look.zw);
    let back = vec2<f32>(wind.x, -wind.y) * SOLE_WIND_M;
    var cut = 0.0;
    var bank = 0.0;
    for (var i = 0u; i < near_count; i++) {
        let s = boot_record(near_prints[i]);
        let sole_at = vec2<f32>(stamp_f(s), stamp_f(s + 1u));
        let delta = game - sole_at;
        if dot(delta, delta) > SOLE_REACH_M * SOLE_REACH_M {
            continue;
        }
        let place = vec2<f32>(sole_at.x, -sole_at.y);
        let rest = vec3<f32>(sand_stored(place - back).x, sand_stored(place).x, sand_stored(place + back).x);
        let change = sand_print(s, delta, wind, h, rest) * share;
        bank = max(bank, change);
        cut = max(cut, -change);
    }
    // A bank gives way gradually where another print cuts it.
    return h - cut + bank * (1.0 - smoothstep(0.0, 0.006, cut));
}

// `sand_at` from the maps, the gathered prints and the creatures' prints.
fn sand_quick(at: vec2<f32>) -> f32 {
    return sand_crest_only(at) + sand_stored(at).y;
}

// The same with no swell under it.
fn sand_crest_only(at: vec2<f32>) -> f32 {
    return sand_crest_flat(at) + deep_at(at).x;
}

// The ripples' height `h` at `at` where a creature's foot takes them away.
fn sand_calmed(at: vec2<f32>, h: f32) -> f32 {
    if !near_deep {
        return h;
    }
    return mix(h, 0.0099 * ground.sand_shape.x * sand_kept(at, sand_uv(at)), deep_at(at).y);
}

// The ripples and the boots' prints, without the holes of creatures' prints.
fn sand_crest_flat(at: vec2<f32>) -> f32 {
    var h = sand_stored(at).x;
    let sharp = sand_sharp(at);
    if sharp > 0.0 {
        h = mix(h, sand_full(at), sharp);
    }
    h = sand_calmed(at, h);
    if near_count == 0u {
        return h;
    }
    return sand_trodden(at, h);
}

// Gathers the prints within a sole's reach of the way from `a` to `b` (world
// X and Z), and of all that the light reads around it.
fn sand_gather(a: vec2<f32>, b: vec2<f32>) {
    near_count = 0u;
    deep_gather(a, b, 0.6);
    if stamps[12] == 0u {
        return;
    }
    let from_game = vec2<f32>(a.x, -a.y);
    let way = vec2<f32>(b.x, -b.y) - from_game;
    let reach = SOLE_REACH_M + 0.17;
    let low = vec2<i32>(floor((min(from_game, from_game + way) - reach) * 2.0));
    let high = min(vec2<i32>(floor((max(from_game, from_game + way) + reach) * 2.0)), low + 4);
    for (var y = low.y; y <= high.y; y++) {
        for (var x = low.x; x <= high.x; x++) {
            let row = boot_row(vec2<i32>(x, y));
            for (var j = 0u; j < 16u; j++) {
                let number = boot_number(row, j);
                if number == 0u || near_count >= 8u {
                    break;
                }
                let s = boot_record(number);
                let delta = vec2<f32>(stamp_f(s), stamp_f(s + 1u)) - from_game;
                let off = delta - way * clamp(dot(delta, way) / max(dot(way, way), 1.0e-6), 0.0, 1.0);
                if dot(off, off) > reach * reach {
                    continue;
                }
                var known = false;
                for (var k = 0u; k < near_count; k++) {
                    known = known || near_prints[k] == number;
                }
                if !known {
                    near_prints[near_count] = number;
                    near_count += 1u;
                }
            }
        }
    }
}

// The whole way of a ray that skims a crest, in at most 96 steps of two stored
// heights each.
fn sand_skim(w: vec3<f32>, ray: vec3<f32>, home: vec2<f32>, uv_ray: vec2<f32>, rate: f32, top: f32, raised: f32, climb: f32) -> vec3<f32> {
    sand_gather(w.xz, w.xz + ray.xz * min(top, 2.0));
    let count = i32(clamp(ceil(top * 40.0), 6.0, 96.0));
    let under = select(0.0, min(PIT_MOST_M / rate, 1.0), near_count > 0u);
    var front = top;
    var behind = -under;
    var found = false;
    for (var i = 1; i <= count + 6; i++) {
        if i > count && !found {
            break;
        }
        let t = select(top - (top + under) * f32(i) / f32(count), 0.5 * (front + behind), found);
        let raise = textureSampleLevel(sand_forms, ground_surface_sampler, home + uv_ray * t, 0.0).w - raised - climb * t;
        if sand_quick(w.xz + ray.xz * t) + raise >= rate * t {
            behind = t;
            if !found {
                found = true;
                i = count;
            }
        } else {
            front = t;
        }
    }
    return w + ray * behind;
}

// The steps down through the ripples' layer, and how often the last of them is
// halved.
const LAYER_STEPS: i32 = 16;
const LAYER_HALVINGS: i32 = 3;

// `sand_trace` with one stored height a step. The swells bend slowly, so the
// ray first finds where it enters the layer that the ripples can fill over
// them and where it would reach the swell itself. Only the way between the two
// is searched.
fn sand_search(w: vec3<f32>, bed: vec3<f32>) -> vec3<f32> {
    sand_eye_floor = w.y;
    near_count = 0u;
    let far = distance(view.world_position.xz, w.xz);
    if textureDimensions(creature_prints_index).x > 1u && far < DEEP_REACH_M.y {
        let way = view.world_position.xyz - w;
        let long = max(length(way), 0.001);
        let to_eye = way / long;
        let rises = dot(sand_rise_slope(w), to_eye.xz);
        let facing = dot(bed, to_eye) / max(0.2, bed.y) - rises;
        // The search from sand seen from behind, such as a dune over a cave,
        // would end metres in front of it and of what hides it.
        if facing <= 0.0 {
            return w;
        }
        let falls = max(facing, 0.001);
        let last = w.xz - to_eye.xz * min(DEEP_MOST_M / falls, 8.0);
        let first = w.xz + to_eye.xz * min((DEEP_RIM_M + 0.1) / falls, 4.0);
        sand_gather(last, first);
        if near_deep {
            return deep_search(w, to_eye, falls, rises, min(long * 0.999, 8.0));
        }
        near_count = 0u;
    }
    let home = sand_uv(w.xz);
    if far >= ground.sand_reach.w || max(abs(home.x - 0.5), abs(home.y - 0.5)) > ground.sand_reach.y * ground.sand_layer.z + 0.03 {
        return w;
    }
    let toward = view.world_position.xyz - w;
    let len = max(length(toward), 0.001);
    let ray = toward / len;
    // The ray is measured from the raised face, so the maps only have to add
    // how far the swell bends away from it.
    let climb = dot(sand_rise_slope(w), ray.xz);
    let rate = max(dot(bed, ray) / max(0.2, bed.y) - climb, 0.001);
    let top = min(min(SLAB_M / rate, len * 0.999), ground.sand_reach.w);
    let uv_ray = sand_uv(w.xz + ray.xz) - home;
    let raised = textureSampleLevel(sand_forms, ground_surface_sampler, home, 0.0).w;
    let layer = ground.sand_layer.x + select(0.0, 0.012, stamps[12] != 0u);
    var high = top;
    var low = 0.0;
    var swell = vec2<f32>(0.0);
    var keep = vec2<f32>(1.0);
    var kept = vec2<f32>(1.0);
    var missed = 0.0;
    for (var i = 0; i < 3; i++) {
        let a = textureSampleLevel(sand_forms, ground_surface_sampler, home + uv_ray * high, 0.0);
        let b = textureSampleLevel(sand_forms, ground_surface_sampler, home + uv_ray * low, 0.0);
        kept = vec2<f32>(sand_kept(w.xz + ray.xz * high, home + uv_ray * high), sand_kept(w.xz + ray.xz * low, home + uv_ray * low));
        let far_end = w.xz + ray.xz * high;
        let near_end = w.xz + ray.xz * low;
        keep = vec2<f32>(
            a.y * ripples_there(vec2<f32>(far_end.x, -far_end.y)),
            b.y * ripples_there(vec2<f32>(near_end.x, -near_end.y)),
        );
        swell = ground.sand_shape.w * vec2<f32>(a.x, b.x) * kept + vec2<f32>(a.w, b.w) - raised - climb * vec2<f32>(high, low);
        let next_high = clamp((swell.x + layer * kept.x) / rate, 0.0, top);
        let next_low = clamp(swell.y / rate, 0.0, next_high);
        if i < 2 {
            high = next_high;
            low = next_low;
        } else {
            missed = max(abs(next_high - high), abs(next_low - low)) * rate;
        }
    }
    // Where the ray skims a raised crest the two places do not settle.
    if missed > 0.004 {
        return sand_skim(w, ray, home, uv_ray, rate, top, raised, climb);
    }
    sand_gather(w.xz + ray.xz * low, w.xz + ray.xz * high);
    // A print goes deeper than the ripples, so its way is longer.
    var steps = LAYER_STEPS;
    if near_count > 0u {
        let more = min(PIT_MOST_M / rate, 1.0);
        let grow = more / max(high - low, 1.0e-4);
        low -= more;
        swell.y -= (swell.x - swell.y) * grow;
        keep.y -= (keep.x - keep.y) * grow;
        kept.y -= (kept.x - kept.y) * grow;
        keep = clamp(keep, vec2<f32>(0.0), vec2<f32>(1.0));
        kept = clamp(kept, vec2<f32>(0.0), vec2<f32>(1.0));
        steps = 40;
    }
    // The shares are of the way from the swell up to the layer's top.
    var front = 1.0;
    var behind = 0.0;
    var over_front = max(rate * high - swell.x, 1.0e-6);
    var over_behind = 0.0;
    var found = false;
    for (var i = 1; i <= steps + LAYER_HALVINGS; i++) {
        if i > steps && !found {
            break;
        }
        let share = select(1.0 - f32(i) / f32(steps), 0.5 * (front + behind), found);
        let t = mix(low, high, share);
        let at = w.xz + ray.xz * t;
        var h = sand_top(home + uv_ray * t, mix(keep.y, keep.x, share)) * mix(kept.y, kept.x, share);
        if near_count > 0u {
            h = sand_trodden(at, h);
        }
        let over = rate * t - h - mix(swell.y, swell.x, share);
        if over <= 0.0 {
            behind = share;
            over_behind = over;
            if !found {
                found = true;
                i = steps;
            }
        } else {
            front = share;
            over_front = over;
        }
    }
    if !found {
        return sand_skim(w, ray, home, uv_ray, rate, top, raised, climb);
    }
    let cross = mix(front, behind, over_front / max(over_front - over_behind, 1.0e-7));
    let t = mix(low, high, cross);
    return w + ray * t;
}

// The point on the sand that the camera sees through the face's point `w`.
fn sand_found(w: vec3<f32>, bed: vec3<f32>) -> vec3<f32> {
    if SHORT_SEARCH {
        return sand_search(w, bed);
    }
    return sand_trace(w, bed);
}

// How much a print changes the sand from the height `rested` to `surface`.
fn sand_in_print(rested: f32, surface: f32) -> f32 {
    return smoothstep(0.0005, 0.008, abs(rested - surface));
}

// `sand_pressed` at the world point `at`, for the pixel's grain.
fn sand_crest(at: vec2<f32>) -> f32 {
    sand_trod = 0.0;
    if !STORED_HEIGHTS {
        let game = vec2<f32>(at.x, -at.y);
        let pressed = sand_pressed(game);
        sand_trod = sand_in_print(sand_rest(game), pressed);
        return pressed;
    }
    var h = sand_stored(at).x;
    let sharp = sand_sharp(at);
    if sharp > 0.0 {
        h = mix(h, sand_full(at), sharp);
    }
    let deep = deep_at(at);
    h = sand_calmed(at, h);
    sand_deep = smoothstep(0.01, 0.10, -deep.x);
    sand_calm = deep.y;
    if near_count == 0u {
        return h;
    }
    let trodden = sand_trodden(at, h);
    sand_trod = sand_in_print(h, trodden);
    return trodden;
}

// The height that the light and the normals read at a world point seen from
// above.
fn sand_lit(at: vec2<f32>) -> f32 {
    return sand_lit_flat(at) + deep_at(at).x;
}

// The same without the holes of creatures' prints, which have a light of their
// own at their own scale.
fn sand_lit_flat(at: vec2<f32>) -> f32 {
    if STORED_HEIGHTS {
        return sand_crest_flat(at) + sand_lit_swell(at);
    }
    return sand_at(at);
}

// How a creature's print tilts the normal at `p`, taken over `span` metres to
// each side.
fn deep_slope(p: vec2<f32>, span: f32) -> vec3<f32> {
    if !near_deep {
        return vec3<f32>(0.0);
    }
    let x = vec2<f32>(span, 0.0);
    return vec3<f32>(deep_at(p - x).x - deep_at(p + x).x, 0.0, deep_at(p - x.yx).x - deep_at(p + x.yx).x) / (2.0 * span);
}

fn sand_lit_swell(at: vec2<f32>) -> f32 {
    if STORED_HEIGHTS {
        let uv = sand_uv(at);
        return ground.sand_shape.w * textureSampleLevel(sand_painted, ground_surface_sampler, uv, 0.0).x * sand_kept(at, uv);
    }
    return sand_swell(vec2<f32>(at.x, -at.y));
}

// How much of the ripples a pixel can still tell apart at the world point
// `p` seen from above: 1 near the camera, 0 where one pixel covers most of
// the way from crest to crest. Looking along the crests keeps them longer.
fn sand_resolved(p: vec2<f32>) -> f32 {
    let away = p - view.world_position.xz;
    let range = max(length(away), 0.01);
    let wind = normalize(vec2<f32>(ground.hex_look.z, -ground.hex_look.w));
    let pixel = range * 2.0 / (view.clip_from_view[1][1] * view.viewport.w);
    let high = max(view.world_position.y - sand_eye_floor, 0.15);
    let run = pixel * length(vec2<f32>(range, high)) / high;
    let across = max(run * abs(dot(away, wind)) / range, pixel);
    return 1.0 - smoothstep(0.015, 0.044, across);
}

// How much of a ripple's steep side one pixel covers at the world point `p`
// seen from above: 0 up close, 1 where a pixel is nearly as wide as the side.
fn sand_coarse(p: vec2<f32>) -> f32 {
    let range = max(distance(p, view.world_position.xz), 0.01);
    let high = max(view.world_position.y - sand_eye_floor, 0.15);
    let pixel = range * 2.0 / (view.clip_from_view[1][1] * view.viewport.w);
    return smoothstep(0.003, 0.015, pixel * length(vec2<f32>(range, high)) / high);
}

// The sand's normal at a world point seen from above, over the face `n`.
// The slope is taken over the ground that the pixel covers, or a crest far
// from the camera flickers between its lit and its shaded side. Where a pixel
// covers whole ripples it eases into the normal of the swell.
fn sand_normal(p: vec2<f32>, n: vec3<f32>) -> vec3<f32> {
    let away = p - view.world_position.xz;
    let range = max(length(away), 0.01);
    let pixel = range * 2.0 / (view.clip_from_view[1][1] * view.viewport.w);
    let high = max(view.world_position.y - sand_eye_floor, 0.15);
    let run = pixel * length(vec2<f32>(range, high)) / high;
    let ahead = away / range;
    let aside = vec2<f32>(-ahead.y, ahead.x);
    let da = clamp(0.5 * run, SLOPE_M, 0.030);
    let ds = clamp(0.5 * pixel, SLOPE_M, 0.030);
    let wide = vec2<f32>(0.16, 0.0);
    let broad = vec3<f32>(sand_lit_swell(p - wide) - sand_lit_swell(p + wide), 0.0,
        sand_lit_swell(p - wide.yx) - sand_lit_swell(p + wide.yx)) / 0.32;
    let ga = (sand_lit_flat(p - ahead * da) - sand_lit_flat(p + ahead * da)) / (2.0 * da);
    let gs = (sand_lit_flat(p - aside * ds) - sand_lit_flat(p + aside * ds)) / (2.0 * ds);
    let slope = vec3<f32>(ga * ahead.x + gs * aside.x, 0.0, ga * ahead.y + gs * aside.y);
    let hole = deep_slope(p, max(0.012, 0.5 * pixel));
    return normalize(n + (mix(broad, slope, sand_resolved(p)) + hole) * n.y);
}

// The depth of the world point `p`, as the depth buffer holds it.
fn sand_depth(p: vec3<f32>) -> f32 {
    let clip = view.clip_from_world * vec4<f32>(p, 1.0);
    return clamp(clip.z / clip.w, 0.0, 1.0);
}

// How much of the sun along `sun` reaches the sand at the world point `p`
// seen from above, past the ripples and the prints' walls.
// `which` is 0 for the first sun and 1 for the second.
fn sand_sun(p: vec2<f32>, sun: vec3<f32>, bed: vec3<f32>, which: u32) -> f32 {
    return ripple_sun(p, sun, bed, which) * deep_sun(p, sun, bed);
}

// The same past the ripples and the boots' prints alone.
fn ripple_sun(p: vec2<f32>, sun: vec3<f32>, bed: vec3<f32>, which: u32) -> f32 {
    // A high sun's shadows are too short and too soft to be told from their mean.
    if STORED_SHADE && near_count == 0u && sun.y >= ground.sand_sun.x {
        return mix(0.95, 0.98, sand_resolved(p));
    }
    if STORED_SHADE && near_count == 0u {
        let far = distance(p, view.world_position.xz);
        let deep = textureSampleLevel(sand_suns, ground_surface_sampler, sand_uv(p), 0.0);
        let pair = select(deep.xy, deep.zw, which == 1u) * (2.0 * SUN_RANGE) - SUN_RANGE;
        let tilt = dot(sun.xz, bed.xz) / max(bed.y, 0.2);
        let shadow = smoothstep(0.0, 1.0, mix(pair.x, pair.y, 0.5 + 0.5 * tilt / SUN_TILT));
        let near = 1.0 - smoothstep(ground.sand_reach.z, ground.sand_reach.w, far);
        return mix(0.95, 1.0 - shadow * near, sand_resolved(p));
    }
    let start = sand_lit_flat(p);
    let rise = dot(sun, bed) / max(bed.y, 0.2);
    var visibility = 1.0;
    for (var i = 1; i <= 14; i++) {
        let t = f32(i) * 0.009;
        let h = start + t * rise;
        if h > SLAB_M {
            break;
        }
        let block = sand_lit_flat(p + sun.xz * t) - h;
        visibility = min(visibility, 1.0 - smoothstep(0.001, 0.004 + 0.012 * t, block));
    }
    // Past the size of a pixel only the ripples' average shadow is left.
    return mix(0.95, visibility, sand_resolved(p));
}

// How much of the sky the sand at the world point `p` seen from above sees
// past its own ripples, from 0 to 1. For each of eight ways, the sky over
// the highest horizon at angle a is cos(a)^2 of it. The heights are taken
// from the tangent plane of the normal `n`, so a tilted plane alone hides
// none of it.
fn sand_sky(p: vec2<f32>, n: vec3<f32>, bed: vec3<f32>) -> f32 {
    return ripple_sky(p, n - deep_slope(p, 0.012) * n.y, bed) * deep_sky(p);
}

// The same past the ripples and the boots' prints alone.
fn ripple_sky(p: vec2<f32>, n: vec3<f32>, bed: vec3<f32>) -> f32 {
    let range = distance(view.world_position.xz, p);
    if range > SKY_REACH_M.y {
        return 1.0;
    }
    // Away from prints the troughs' share of the sky is their mean.
    if STORED_SHADE && near_count == 0u {
        return mix(0.96, 1.0, smoothstep(SKY_REACH_M.x, SKY_REACH_M.y, range));
    }
    let h = sand_lit_flat(p);
    let slope = bed.xz / max(bed.y, 0.2) - n.xz / max(n.y, 0.2);
    var open_sky = 0.0;
    var dir = vec2<f32>(0.9238795, 0.3826834);
    for (var k = 0; k < 8; k++) {
        var horizon = 0.0;
        var radius = 0.023;
        for (var j = 0; j < 4; j++) {
            let rise = (sand_lit_flat(p + radius * dir) - h) / radius;
            let tilt = dot(slope, dir);
            horizon = max(horizon, (rise - tilt) / max(0.35, 1.0 + rise * tilt));
            radius *= 1.97;
        }
        open_sky += 1.0 / (1.0 + horizon * horizon);
        dir = vec2<f32>(dir.x - dir.y, dir.x + dir.y) * 0.70710678;
    }
    return mix(open_sky * 0.125, 1.0, smoothstep(SKY_REACH_M.x, SKY_REACH_M.y, range));
}

// How dark a boot's print is at the world point `at` seen from above, from 0
// to 1: the shadow that its wall would throw if the sun along `sun` stood low.
// The real suns stand so high that a print has almost no shadow and is lost
// from the game's own camera. The shadow follows the sand's true shape, so it
// moves and closes as the wind fills the print.
fn sand_print_shadow(at: vec2<f32>, sun: vec3<f32>) -> f32 {
    return max(boot_shadow(at, sun), deep_shadow(at, normalize(sun.xz + vec2<f32>(1.0e-5))));
}

fn boot_shadow(at: vec2<f32>, sun: vec3<f32>) -> f32 {
    if near_count == 0u || sand_printed <= 0.0 {
        return 0.0;
    }
    let way = normalize(sun.xz + vec2<f32>(1.0e-5));
    let start = sand_lit_flat(at);
    var shadow = 0.0;
    for (var i = 1; i <= 10; i++) {
        let t = 0.021 * f32(i);
        let block = sand_lit_flat(at + way * t) - start - LOW_SUN * t;
        shadow = max(shadow, smoothstep(0.0, 0.004 + 0.035 * t, block));
    }
    return shadow * sand_pit;
}

// What the sand's shape does to its light at the world point `at` seen
// from above, with the traced normal `normal`: x scales the diffuse light
// and y the specular. The lee face under the lip is in shade, the lip and
// the shoulder catch the light, the long windward back varies, and the
// hollows of the troughs and of the prints are darker.
fn sand_light(at: vec2<f32>, normal: vec3<f32>, eye: vec3<f32>) -> vec2<f32> {
    let s = ground.sand_shape.x;
    var surface: f32;
    var rested: f32;
    if STORED_HEIGHTS {
        rested = sand_stored(at).x;
        let sharp = sand_sharp(at);
        if sharp > 0.0 {
            rested = mix(rested, sand_full(at), sharp);
        }
        rested = sand_calmed(at, rested);
        surface = rested;
        if near_count > 0u {
            surface = sand_trodden(at, rested);
        }
    } else {
        surface = sand_pressed(vec2<f32>(at.x, -at.y));
        rested = sand_rest(vec2<f32>(at.x, -at.y));
    }
    let cut = max(0.0, rested - surface);
    let own = normal - deep_slope(at, 0.012) * sand_base.y;
    let tilt = sand_base.xz / max(sand_base.y, 0.2) - own.xz / max(own.y, 0.2);
    let grade = dot(tilt, normalize(vec2<f32>(ground.hex_look.z, -ground.hex_look.w)));
    let shoulder = smoothstep(0.012 * s, 0.041 * s, surface);
    let lee = smoothstep(0.04, 0.49, -grade);
    let lip = smoothstep(0.023 * s, 0.041 * s, surface) * smoothstep(0.01, 0.28, grade);
    // Ripples on both sides, along either axis, close a sole crossing a
    // trough in as well.
    let step_x = vec2<f32>(0.060, 0.0);
    let across = sand_lit_flat(at + step_x) + sand_lit_flat(at - step_x);
    let along = sand_lit_flat(at + step_x.yx) + sand_lit_flat(at - step_x.yx);
    let height = surface + sand_lit_swell(at);
    let rise = 0.5 * max(across, along) - height;
    // Signed curvature across a ripple rejects broad swells and changes
    // in the base elevation. Front-lit hollows lack grazing highlights
    // but still lose diffuse light to their neighbours.
    let crown = height - 0.25*(across + along);
    let front = smoothstep(-0.15,0.64,-dot(eye.xz,normalize(vec2<f32>(ground.hex_look.z,-ground.hex_look.w))));
    let range = distance(view.world_position.xz, at);
    let resolved = smoothstep(1.0,3.8,range)*(1.0-smoothstep(17.0,29.0,range));
    let curvature = clamp(crown*96.0/s,-0.83,0.34);
    let printed = sand_in_print(rested, surface);
    let deep = deep_at(at);
    let hole = smoothstep(0.02, 0.16, -deep.x);
    sand_printed = max(printed, deep.y);
    sand_pit = smoothstep(0.002, 0.012, cut);
    let grain_light = 1.0 + resolved * mix(0.11,0.415,front) * curvature * (1.0 - 0.6 * printed);
    let pocket = (1.0 - printed) * smoothstep(0.006, 0.022, rise) * (1.0 - smoothstep(0.006 * s, 0.018 * s, surface));
    let hollow = max(pocket, 1.15 * smoothstep(0.003, 0.034, cut));
    // A compact slip face reflects less direct light than a loose back.
    // Keep the traced sun shadows independent of this material response.
    // Its edge is crisp up close. Where a pixel covers more of the ripple the
    // edge widens with it, or crests flicker between light and shade.
    let coarse = sand_coarse(at);
    let slip = smoothstep(mix(0.135, 0.02, coarse), mix(0.255, 0.62, coarse), -grade)
        * smoothstep(mix(0.017, 0.010, coarse) * s, mix(0.024, 0.032, coarse) * s, surface);
    let response = mix(lee * shoulder, slip, ground.sand_spill.w);
    // Past a few metres a lee face is thinner than a pixel. Its shade eases
    // off there, or it breaks into dashes.
    let near_face = 1.0 - 0.75*smoothstep(7.0,16.0,range);
    // No sun reaches the lee of a ripple that lies in a swell's own shade.
    let rel = vec2<f32>(at.x, -at.y) - ground.sand_field.xy;
    let flow = normalize(ground.hex_look.zw);
    var sheltered_by = 0.0;
    if ground.sand_shape.w > 0.0 {
        let place = vec2<f32>(dot(rel, flow), dot(rel, vec2<f32>(-flow.y, flow.x)));
        if STORED_HEIGHTS && max(abs(place.x), abs(place.y)) * ground.sand_layer.z < 0.49 {
            sheltered_by = textureSampleLevel(sand_forms, ground_surface_sampler, place * ground.sand_layer.z + 0.5, 0.0).z;
        } else {
            sheltered_by = sand_form(place).z;
        }
    }
    let shade = 1.0 + ground.sand_light.x * lip - ground.sand_light.y * response * near_face * (1.0 - 0.4 * sheltered_by);
    let back_light = smoothstep(-0.02, 0.35, grade) - 0.50;
    let windward = smoothstep(-0.09, 0.02, grade) * (1.0 - shoulder) * (1.0 - hollow);
    let cover = 1.0 - ground.sand_grain.w * hollow;
    let sheltered = max(slip, hollow);
    let specular = cover * (1.0 - ground.sand_spill.w * smoothstep(0.06, 0.65, sheltered));
    let lit = (shade + ground.sand_light.w * windward * back_light) * cover * grain_light;
    let seen = sand_resolved(at);
    // The rim and the walls of a print in a swell's shade catch no sun either,
    // or they glow there like an outline.
    let broken = sheltered_by * smoothstep(0.0004, 0.004, abs(rested - surface));
    let dim = 1.0 - 0.7 * ground.sand_grain.w * hole;
    return vec2<f32>(mix(0.93, lit, seen) * (1.0 - 0.25 * broken), mix(0.80, specular, seen) * (1.0 - 0.9 * broken)) * dim;
}
