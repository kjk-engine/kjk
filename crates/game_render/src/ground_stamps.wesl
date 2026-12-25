// The ground's stamps (`ground_stamps.rs`): footprints pressed into the mud
// and pieces lying on it, each drawn from its own picture at the point the
// floor's parallax found. The canvas's update pass (`ground_canvas.wesl`)
// presses the same stamps into the floor's relief, so the floor's parallax
// and shadows see them.

import kjk::ground_compose::{ground, ground_height, ground_surface_sampler, ground_value_noise, print_look};

@if(GROUND_LAYERS) {
// The stamps and their index, as 32-bit words (`StampSet::buffer`). The
// header: the index's cells across (0) and along (1), its cell's side (2),
// its corner's X (3) and Y (4), the number of stamps (5), and where the
// cells' starts (6), the list of numbers (7) and the stamps (8) begin.
@group(constants::MATERIAL_BIND_GROUP) @binding(74) var<storage, read> stamps: array<u32>;
// The stamps' pictures: colour with alpha (a piece's cover, a print's
// pressed part), and data: the normal's X and Y (OpenGL) in RG, the height
// in B and the roughness in A.
@group(constants::MATERIAL_BIND_GROUP) @binding(75) var stamp_pictures: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(76) var stamp_data: texture_2d_array<f32>;

// The stamps at a point. `dz` how far the prints move the mud, in metres,
// `press` how much of it they pressed smooth, `tilt` the tilt they add to its
// normal, along game X and Y, `pool` the strength of the water. The
// highest piece there: `piece_rise` how far its top stands over the mud it
// rests on, in metres, its centre and half side, `piece_cover` how much it
// covers (0 for none), its colour, and its normal (xy along game X and Y)
// and roughness.
struct StampsAt {
    dz: f32,
    press: f32,
    tilt: vec2<f32>,
    pool: f32,
    boot: f32,
    rim: f32,
    water_depth: f32,
    piece_rise: f32,
    piece_centre: vec2<f32>,
    piece_half: f32,
    piece_cover: f32,
    piece_colour: vec3<f32>,
    piece_normal: vec2<f32>,
    piece_rough: f32,
    // The debug view's colour of the piece's slice (`ground.stamps.w`).
    piece_slice: u32,
    // How close the pixel is to a piece's edge, from its picture's blurred
    // cover: the mud there is darker, in the piece's contact shadow.
    around: f32,
    // The print look (`print_look`) of the boot's print that pressed the
    // most here (`boot`), and of the print that pressed the mud smoothest
    // (`press`).
    boot_look: u32,
    press_look: u32,
}

fn stamp_f(i: u32) -> f32 {
    return bitcast<f32>(stamps[i]);
}

// The boots' prints (`footprints::List`), from word 12 on (0 without
// boots): `BOOT_LIMIT` records of eight words, then as many rows of the
// index, each sixteen one-based record numbers two to a word, zero ending
// the row. A print lies in the row of each half-metre cell it touches.
const BOOT_LIMIT: u32 = 16384u;
// The metres a print's picture reaches either side of its sole's centre
// along the sole, at its scale 1 (`footprints::PRINT_HALF_M`).
const BOOT_PRINT_HALF_M: f32 = 0.20;

// The index's row of the half-metre cell `cell` (`footprints::row_of`).
fn boot_row(cell: vec2<i32>) -> u32 {
    return ((u32(cell.x) * 73856093u) ^ (u32(cell.y) * 19349663u)) & (BOOT_LIMIT - 1u);
}

// The `j`th record number in the index's row `row`.
fn boot_number(row: u32, j: u32) -> u32 {
    return (stamps[stamps[12] + (BOOT_LIMIT + row) * 8u + j / 2u] >> ((j & 1u) * 16u)) & 65535u;
}

// The first word of the boots' record `number`.
fn boot_record(number: u32) -> u32 {
    return stamps[12] + (number - 1u) * 8u;
}

// The age in seconds, at `now` on Bevy's clock, of a print whose last word
// is `info`. Both wrap each hour.
fn boot_age(info: u32, now: f32) -> f32 {
    let age = now - f32(info & 4194303u) * 0.001;
    return select(age, age + 3600.0, age < -1800.0);
}

// Whether a print made at `a` is newer than one made at `b`, both in
// milliseconds on a clock that starts again each hour.
fn made_after(a: i32, b: i32) -> bool {
    let apart = a - b;
    return (apart > 0 && apart < 1800000) || apart < -1800000;
}

// Whether the floor has stamps: placed ones (word 5) or sown ones (word 10).
fn stamps_on() -> bool {
    return ground.stamps.x > 0.5 && (stamps[5] > 0u || stamps[10] > 0u || stamps[12] > 0u);
}

// A piece's picture at `uv` in `slice`, with footprint `dx` by `dy`, laid
// into `out` if it stands higher than the piece found so far. `m` turns the
// ground into the stamp's square, `half` is half its side, `metres` what its
// height stands for at 1 and `sink` how far it sinks.
fn stamp_piece(out: ptr<function, StampsAt>, uv: vec2<f32>, slice: u32, dx: vec2<f32>, dy: vec2<f32>, m: mat2x2<f32>, c: vec2<f32>, half: f32, metres: f32, sink: f32, colour: bool) {
    let pic = textureSampleGrad(stamp_pictures, ground_surface_sampler, uv, slice, dx, dy);
    if pic.a < 0.05 {
        if colour {
            // Three mipmaps blurrier: about an eighth of the picture's
            // square around the piece.
            let halo = textureSampleGrad(stamp_pictures, ground_surface_sampler, uv, slice, dx * 8.0, dy * 8.0).a;
            (*out).around = max((*out).around, min(2.5 * halo, 1.0));
        }
        return;
    }
    let d = textureSampleGrad(stamp_data, ground_surface_sampler, uv, slice, dx, dy);
    let rise = (d.b - sink) * metres;
    if rise > (*out).piece_rise {
        (*out).piece_rise = rise;
        (*out).piece_centre = c;
        (*out).piece_half = half;
        (*out).piece_cover = pic.a;
        if colour {
            (*out).piece_slice = slice;
            (*out).piece_colour = pic.rgb;
            let n = d.rg * 2.0 - 1.0;
            (*out).piece_normal = (transpose(m) * half) * n;
            (*out).piece_rough = d.a;
        }
    }
}

// Four random numbers from 0 to 1 for the cell `cell` of seed `seed`
// (Jarzynski and Olano, "Hash Functions for GPU Rendering", JCGT 2020: pcg4d).
fn stamp_hash(cell: vec2<i32>, seed: u32, draw: u32) -> vec4<f32> {
    var v = vec4<u32>(bitcast<u32>(cell.x), bitcast<u32>(cell.y), seed, draw);
    v = v * 1664525u + 1013904223u;
    v.x += v.y * v.w;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    v.w += v.y * v.z;
    v = v ^ (v >> vec4<u32>(16u));
    v.x += v.y * v.w;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    v.w += v.y * v.z;
    return vec4<f32>(v >> vec4<u32>(8u)) / 16777216.0;
}

// The stamps at `game` (game X and Y), with the pixel's footprint `across`
// by `along`. With `colour` false only the heights are read, as the canvas's
// pass needs.
fn stamps_at(game: vec2<f32>, across: vec2<f32>, along: vec2<f32>, colour: bool, debris: f32, sandy: f32) -> StampsAt {
    return stamps_at_time(game, across, along, colour, 0.0, debris, sandy);
}

// How much of a boot's sole lies at `local`, from 0 to 1, for loose sand. The
// sole is read soft and without its lugs, and the gap before the heel is
// closed, because dry sand runs into both. Its walls slump into long slopes.
fn sole_in_sand(local: vec2<f32>, rect: vec3<f32>, slice: u32) -> f32 {
    let gap = 0.18;
    let ys = vec3<f32>(local.y, min(local.y + gap, 0.83), max(local.y - gap, -0.83));
    var read: array<f32, 3>;
    for (var i = 0u; i < 3u; i++) {
        let uv = rect.xy + vec2<f32>(0.5 + 0.5 * local.x, 0.5 - 0.5 * ys[i]) * rect.z;
        read[i] = textureSampleLevel(stamp_pictures, ground_surface_sampler, uv, slice, 3.7).a;
    }
    return smoothstep(0.06, 0.96, max(read[0], 0.92 * min(read[1], read[2])));
}

fn stamps_at_time(game: vec2<f32>, across: vec2<f32>, along: vec2<f32>, colour: bool, now: f32, debris: f32, sandy: f32) -> StampsAt {
    var water = -1.0;
    var animal_age = 0.0;
    var animal_dz = 0.0;
    var out = StampsAt(0.0, 0.0, vec2<f32>(0.0), 0.0, 0.0, 0.0, 0.0, -1.0e9, vec2<f32>(0.0), 0.0, 0.0, vec3<f32>(0.0), vec2<f32>(0.0), 0.5, 0u, 0.0, 0u, 0u);
    let width = stamps[0];
    let height = stamps[1];
    let cell = stamp_f(2u);
    let at = (game - vec2<f32>(stamp_f(3u), stamp_f(4u))) / max(cell, 1.0e-6);
    var first = 0u;
    var last = 0u;
    if width > 0u && at.x >= 0.0 && at.y >= 0.0 && at.x < f32(width) && at.y < f32(height) {
        let index = u32(at.y) * width + u32(at.x);
        first = stamps[stamps[6] + index];
        last = min(stamps[stamps[6] + index + 1u], first + 32u);
    }
    let ids = stamps[7];
    let base = stamps[8];
    let boots = stamps[12];
    let row = boot_row(vec2<i32>(floor(game * 2.0)));
    // Whether loose sand is a layer of its own here. On ground with a sand
    // wind every layer counts as loose, and its prints merge by depth.
    let in_layer = sandy > 0.0 && !all(ground.loose > vec4<f32>(0.5));
    // The two newest prints in loose sand here: when each was made, in
    // milliseconds (-1 for none), then how far it moves the sand, its press,
    // its rim and its cover in one vector.
    var newest_at = -1;
    var older_at = -1;
    var newest = vec4<f32>(0.0);
    var older = vec4<f32>(0.0);
    var newest_tilt = vec2<f32>(0.0);
    var older_tilt = vec2<f32>(0.0);
    var newest_look = 0u;
    for (var k = first; k < last + 16u; k++) {
        let moving = k >= last;
@if(SAND_RELIEF) {
        // The sand's height cuts the boots' prints (`sand_relief`).
        if moving { break; }
}
        var s = 0u;
        if moving {
            if boots == 0u { break; }
            let number = boot_number(row, k - last);
            if number == 0u { break; }
            s = boot_record(number);
        } else {
            s = base + stamps[ids + k] * 8u;
        }
        let c = vec2<f32>(stamp_f(s), stamp_f(s + 1u));
        let m01 = unpack2x16float(stamps[s + 2u]);
        let m23 = unpack2x16float(stamps[s + 3u]);
        let m = mat2x2<f32>(m01.x, m23.x, m01.y, m23.y);
        var local = m * (game - c);
        if abs(local.x) > 1.0 || abs(local.y) > 1.0 {
            continue;
        }
        // The same limits as the turned box used to update canvas tiles.
        if moving && (abs(local.x) > 0.375 || abs(local.y) > 0.835) {
            continue;
        }
        // The crumbs that give way along the edge also break up the tread.
        // Anchor them to the soil so the canvas sees the same dent.
        var crumbs = 0.0;
        var clod = 0.0;
        var margin = 1.0;
        if moving {
            // Taper the displaced soil before the edge of the indexed box.
            margin = smoothstep(0.0, 0.045, min(0.375 - abs(local.x), 0.835 - abs(local.y)));
            let at_boot = game / 0.019;
            var noises = vec4<f32>(0.0);
            for (var i = 0; i < 4; i++) {
                var p = at_boot;
                switch i {
                    case 0: { p = game / 0.024; }
                    case 1: {}
                    case 2: { p = at_boot + vec2<f32>(4.3, 7.8); }
                    default: { p = game / 0.007; }
                }
                noises = vec4<f32>(noises.yzw, ground_value_noise(p));
            }
            clod = noises.x;
            let bent = noises.yz - 0.5;
            // Dry sand slides into a smooth edge, so it bends the outline less.
            local += (m * bent) * select(0.010, 0.003, in_layer);
            crumbs = noises.w - 0.5;
        }
        let packed = stamps[s + 5u];
        let rect = vec3<f32>(unpack2x16unorm(stamps[s + 4u]), f32(packed & 0xffffu) / 65535.0);
        let slice = (packed >> 16u) & 0xffu;
        // The top byte: the kind in its lowest bit (1 for a print), and a
        // print's look in the seven bits over it.
        let kind = f32((packed >> 24u) & 1u);
        let look_i = packed >> 25u;
        let look = unpack2x16float(stamps[s + 6u]);
        let metres = look.x;
        let extra = look.y;
        let half = select(stamp_f(s + 7u), inverseSqrt(dot(m23, m23)), moving);
        // The picture's top left is its square's corner at -X and +Y.
        let uv = rect.xy + vec2<f32>(0.5 + 0.5 * local.x, 0.5 - 0.5 * local.y) * rect.z;
        let k_uv = vec2<f32>(0.5, -0.5) * rect.z;
        let dx = (m * across) * k_uv;
        let dy = (m * along) * k_uv;
        if kind > 0.5 {
            // A print: older ones are read from a blurrier mipmap.
            let blur = exp2(2.5 * extra);
            var d = textureSampleGrad(stamp_data, ground_surface_sampler, uv, slice, dx * blur, dy * blur);
            var p = textureSampleGrad(stamp_pictures, ground_surface_sampler, uv, slice, dx * blur, dy * blur).a;
            var lip = 0.0;
            var bank = vec2<f32>(0.0);
            var reach = 0.0;
            // Loose sand: the sole's share here, and the slope of its hollow.
            var sole = 0.0;
            var sole_tilt = vec2<f32>(0.0);
            let lk0 = print_look(look_i, 0u);
            let lk1 = print_look(look_i, 1u);
            if moving {
                if in_layer {
                    sole = sole_in_sand(local, rect, slice);
                    if colour {
                        sole_tilt = vec2<f32>(sole_in_sand(local + m[0] * 0.007, rect, slice),
                            sole_in_sand(local + m[1] * 0.007, rect, slice)) - sole;
                    }
                }
                let near = 1.0 - smoothstep(0.002, 0.008, max(length(across), length(along)));
                // A softened copy of the press mask reaches just outside the
                // sole. Only that outer fringe can push up a bank of mud.
                let wider = textureSampleLevel(stamp_pictures, ground_surface_sampler, uv, slice, lk1.x).a;
                let edge = textureSampleLevel(stamp_pictures, ground_surface_sampler, uv, slice, lk1.y).a;
                lip = smoothstep(0.018, 0.32, wider) * (1.0 - smoothstep(0.08, 0.72, edge));
                lip *= margin * clamp(0.06 + 1.36 * clod * lk1.z + 0.52 * crumbs * lk1.z, 0.0, 1.0) * lk0.w;
                // Loose sand (`sandy`, its share here) rises in a softer bank.
                if sandy > 0.0 {
                    let soft_lip = margin * lk0.w * smoothstep(0.015, 0.25, wider)
                        * (1.0 - smoothstep(0.15, 0.67, edge))
                        * select(0.72 + 0.38 * clod, 0.25 + 1.1 * smoothstep(0.25, 0.75, clod + 0.5 * crumbs), in_layer);
                    // No bank rises inside the sole.
                    let outside = select(1.0, 1.0 - smoothstep(0.1, 0.6, sole), in_layer);
                    // The foot pushes more sand to one side than to the other.
                    let to_side = select(-1.0, 1.0, stamp_hash(vec2<i32>(floor(c * 100.0)), 11u, 0u).x < 0.5);
                    let pushed = mix(0.3, 1.3, smoothstep(-0.26, 0.26, to_side * local.x));
                    lip = mix(lip, soft_lip * outside * select(1.0, pushed, in_layer), sandy);
                    // A wide step here rounds the ridge between two prints.
                    reach = margin * smoothstep(0.0, 0.42, wider);
                }
                // The two slopes of the ridge face opposite ways. Read the
                // direction across the sole in ground coordinates. Only
                // the floor needs this normal, never the canvas.
                if colour && lip > 0.0 {
                    let step_x = m[0] * k_uv * 0.009;
                    let step_y = m[1] * k_uv * 0.009;
                    let gx = textureSampleLevel(stamp_pictures, ground_surface_sampler, uv + step_x, slice, lk1.x).a
                        - textureSampleLevel(stamp_pictures, ground_surface_sampler, uv - step_x, slice, lk1.x).a;
                    let gy = textureSampleLevel(stamp_pictures, ground_surface_sampler, uv + step_y, slice, lk1.x).a
                        - textureSampleLevel(stamp_pictures, ground_surface_sampler, uv - step_y, slice, lk1.x).a;
                    let slope = vec2<f32>(gx, gy);
                    bank = slope * inverseSqrt(0.018 + dot(slope, slope))
                        * lip * (1.45 * smoothstep(0.14, 0.48, wider) - 0.72);
                }
                let slumped = textureSampleLevel(stamp_data, ground_surface_sampler, uv, slice, 2.35);
                d = mix(d, slumped, near * (0.50 + 0.64 * extra + 0.26 * crumbs) * lk1.w);
                p = select(mix(edge, p, 0.38), sole, in_layer) * margin;
            }
            var dz = (d.b - 0.5) * 2.0 * metres;
            if moving {
                // A boot can press 24 mm into soft ground. Some of the soil
                // remains in the tread and the rest rises beside the sole.
                // The print's look (`lk0`) says how much deeper than its
                // picture it presses, its deepest and its highest rim.
                // Dry sand has no clods of mud and no lugs, only a smooth floor.
                // The heel lands with the weight, and the arch hardly presses.
                let tread_at = mix(1.35, mix(0.78, 1.0, smoothstep(-0.22, 0.10, local.y)), smoothstep(-0.50, -0.26, local.y));
                let sand_deep = 0.85 * metres * (1.0 - 0.35 * extra) * tread_at;
                dz = select(lk0.x * dz + metres * (0.29 * crumbs + 0.21 * (clod - 0.5)) * p,
                    -lk0.x * sand_deep * sole * (0.94 + 0.12 * clod), in_layer) * margin;
                dz = clamp(dz + min(lk0.z, 1.15 * metres) * lip, -lk0.y * metres, lk0.z);
                if in_layer {
                    // A step into loose sand cuts through the older prints.
                    // Merged by depth, the prints of a foot that turns on the
                    // spot become one wide basin.
                    let made = i32(stamps[s + 7u] & 4194303u);
                    let tilt = bank + 1.4 * lk0.x * sand_deep * sole_tilt / 0.007;
                    let print = vec4<f32>(dz, p, lip, reach);
                    if newest_at < 0 || made_after(made, newest_at) {
                        older_at = newest_at;
                        older = newest;
                        older_tilt = newest_tilt;
                        newest_at = made;
                        newest = print;
                        newest_tilt = tilt;
                        newest_look = look_i;
                    } else if older_at < 0 || made_after(made, older_at) {
                        older_at = made;
                        older = print;
                        older_tilt = tilt;
                    }
                    continue;
                }
                out.rim = max(out.rim, lip);
            }
            let wins = select(dz > out.dz, dz < out.dz, out.dz < 0.0 || dz < 0.0);
            if wins { out.dz = dz; }
            if p > out.press { out.press_look = look_i; }
            out.press = max(out.press, p);
            if moving {
                if p > out.boot { out.boot_look = look_i; }
                out.boot = max(out.boot, p);
            }
            if colour && moving && dz < 0.0 && p > 0.0 {
                let info = stamps[s + 7u];
                var fill = f32((info >> 22u) & 511u) / 511.0;
                if (info >> 31u) == 0u {
                    let left = 1.0 - clamp(boot_age(info, now) / print_look(look_i, 2u).y, 0.0, 1.0);
                    fill *= 1.0 - left * left;
                }
                if fill > 0.0 {
                    water = max(water, -lk0.y * metres * (1.0 - fill));
                }
            }
            if !moving {
                animal_age = max(animal_age, extra * p);
                animal_dz = min(animal_dz, dz);
            }
            if colour && wins {
                // The picture's tilt, back from the stamp's turn to the
                // ground's, flatter as the print is shallower.
                let n = d.rg * 2.0 - 1.0;
                let back = transpose(m) * half;
                out.tilt = bank + (back * n) * clamp(metres / 0.015, 0.2, 1.0) * print_look(look_i, 2u).x * (1.0 - 0.5 * extra);
            }
        } else {
            stamp_piece(&out, uv, slice, dx, dy, m, c, half, metres, extra, colour);
        }
    }
    if newest_at >= 0 {
        let print = mix(older, newest, newest.w);
        out.dz = select(max(out.dz, print.x), min(out.dz, print.x), out.dz < 0.0 || print.x < 0.0);
        if print.y > out.press { out.press_look = newest_look; }
        out.press = max(out.press, print.y);
        out.boot = print.y;
        out.boot_look = newest_look;
        out.rim = print.z;
        out.tilt = mix(older_tilt, newest_tilt, newest.w);
    }
    // The sown stamps: on each rule's grid a cell holds at most one, by its
    // chance in the grid of chances. A stamp is no wider than a cell, so
    // only the pixel's cell and its three nearest neighbours can reach it.
    let sown = stamps[10];
    if sown > 0u {
        let at_sown = stamps[9];
        let gw = stamps[at_sown];
        let gh = stamps[at_sown + 1u];
        let gcell = stamp_f(at_sown + 2u);
        let gmin = vec2<f32>(stamp_f(at_sown + 3u), stamp_f(at_sown + 4u));
        let chances = stamps[11];
        for (var r = 0u; r < min(sown, 4u); r++) {
            let rule = at_sown + 5u + r * 8u;
            let g = stamp_f(rule);
            let seed = stamps[rule + 1u];
            let scale_lo = stamp_f(rule + 2u);
            let scale_hi = stamp_f(rule + 3u);
            let sink = stamp_f(rule + 4u);
            let pics = stamps[rule + 5u];
            let count = stamps[rule + 6u];
            let byte = stamps[rule + 7u] * 8u;
            let p = game / g;
            let home = vec2<i32>(floor(p));
            let f = p - floor(p);
            let toward = vec2<i32>(select(1, -1, f.x < 0.5), select(1, -1, f.y < 0.5));
            for (var n = 0; n < 4; n++) {
                let cell_at = home + vec2<i32>(select(0, toward.x, (n & 1) == 1), select(0, toward.y, (n & 2) == 2));
                let h = stamp_hash(cell_at, seed, 0u);
                let centre = (vec2<f32>(cell_at) + h.yz) * g;
                // Its chance, from the grid of chances at its centre.
                let gc = vec2<i32>(floor((centre - gmin) / gcell));
                if gc.x < 0 || gc.y < 0 || gc.x >= i32(gw) || gc.y >= i32(gh) {
                    continue;
                }
                let chance = f32((stamps[chances + u32(gc.y) * gw + u32(gc.x)] >> byte) & 0xffu) / 255.0;
                // Reuse the same cells and pictures as the path. Only
                // the heaped bank retains more grit and leaf fragments.
                if h.x >= mix(chance, max(chance, 0.82), debris) {
                    continue;
                }
                let h2 = stamp_hash(cell_at, seed, 1u);
                let pic = pics + min(u32(h.w * f32(count)), count - 1u) * 4u;
                let scale = mix(scale_lo, scale_hi, h2.x);
                let half = 0.5 * stamp_f(pic + 2u) * scale;
                let turn = h2.y * 6.2831853;
                let flip = select(1.0, -1.0, h2.z < 0.5);
                let cs = cos(turn) / half;
                let sn = sin(turn) / half;
                let m = mat2x2<f32>(flip * cs, -sn, flip * sn, cs);
                let local = m * (game - centre);
                if abs(local.x) > 1.0 || abs(local.y) > 1.0 {
                    continue;
                }
                let packed = stamps[pic + 1u];
                let rect = vec3<f32>(unpack2x16unorm(stamps[pic]), f32(packed & 0xffffu) / 65535.0);
                let slice = (packed >> 16u) & 0xffu;
                let uv = rect.xy + vec2<f32>(0.5 + 0.5 * local.x, 0.5 - 0.5 * local.y) * rect.z;
                let k_uv = vec2<f32>(0.5, -0.5) * rect.z;
                let metres = stamp_f(pic + 3u) * sqrt(scale);
                stamp_piece(&out, uv, slice, (m * across) * k_uv, (m * along) * k_uv, m, centre, half, metres, sink, colour);
            }
        }
    }
    if out.dz < 0.0 { out.rim = 0.0; }
    let animal = mix(0.5, 1.0, animal_age) * smoothstep(0.004, 0.014, -animal_dz);
    // A foot in loose sand presses the small pieces under it into the sand.
    if in_layer { out.piece_cover *= 1.0 - smoothstep(0.15, 0.5, out.boot); }
    out.water_depth = max(0.0, water - out.dz);
    out.pool = max(animal, smoothstep(0.0, 0.0045, out.water_depth));
    return out;
}

// The top of the piece `st` found, in metres over the face: it rests on the
// mud's mean height around its centre (the surfaces' height read over a
// quarter of its side, with the layers' weights `w`), raised by the stamps
// file's `rest_m` (`ground.stamps.z`), so only the mud's higher bumps cover
// its low edges, as if it were pressed in.
fn stamp_piece_top(st: StampsAt, w: vec4<f32>) -> f32 {
    let foot = 0.5 * st.piece_half;
    let h = ground_height(st.piece_centre, w, vec2<f32>(foot, 0.0), vec2<f32>(0.0, foot));
    return -(1.0 - h) * ground.blend.w + ground.stamps.z + st.piece_rise;
}
}
