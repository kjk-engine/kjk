// The ground's stamps (`ground_stamps.rs`): footprints pressed into the mud
// and pieces lying on it, each drawn from its own picture at the point the
// floor's parallax found. The canvas's update pass (`ground_canvas.wesl`)
// presses the same stamps into the floor's relief, so the floor's parallax
// and shadows see them.

import kjk::ground_compose::{ground, ground_height, ground_surface_sampler};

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
// normal, along game X and Y, `age` the age of the oldest print there. The
// highest piece there: `piece_rise` how far its top stands over the mud it
// rests on, in metres, its centre and half side, `piece_cover` how much it
// covers (0 for none), its colour, and its normal (xy along game X and Y)
// and roughness.
struct StampsAt {
    dz: f32,
    press: f32,
    tilt: vec2<f32>,
    age: f32,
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
}

fn stamp_f(i: u32) -> f32 {
    return bitcast<f32>(stamps[i]);
}

// Whether the floor has stamps.
fn stamps_on() -> bool {
    return ground.stamps.x > 0.5 && stamps[5] > 0u;
}

// The stamps at `game` (game X and Y), with the pixel's footprint `across`
// by `along`. With `colour` false only the heights are read, as the canvas's
// pass needs.
fn stamps_at(game: vec2<f32>, across: vec2<f32>, along: vec2<f32>, colour: bool) -> StampsAt {
    var out = StampsAt(0.0, 0.0, vec2<f32>(0.0), 0.0, -1.0e9, vec2<f32>(0.0), 0.0, 0.0, vec3<f32>(0.0), vec2<f32>(0.0), 0.5, 0u, 0.0);
    let width = stamps[0];
    let height = stamps[1];
    let cell = stamp_f(2u);
    let at = (game - vec2<f32>(stamp_f(3u), stamp_f(4u))) / cell;
    if at.x < 0.0 || at.y < 0.0 || at.x >= f32(width) || at.y >= f32(height) {
        return out;
    }
    let index = u32(at.y) * width + u32(at.x);
    let cells = stamps[6];
    let ids = stamps[7];
    let base = stamps[8];
    let first = stamps[cells + index];
    let last = min(stamps[cells + index + 1u], first + 32u);
    for (var k = first; k < last; k++) {
        // A stamp's eight words (`StampSet::buffer`).
        let s = base + stamps[ids + k] * 8u;
        let c = vec2<f32>(stamp_f(s), stamp_f(s + 1u));
        let m01 = unpack2x16float(stamps[s + 2u]);
        let m23 = unpack2x16float(stamps[s + 3u]);
        let m = mat2x2<f32>(m01.x, m23.x, m01.y, m23.y);
        let local = m * (game - c);
        if abs(local.x) > 1.0 || abs(local.y) > 1.0 {
            continue;
        }
        let packed = stamps[s + 5u];
        let rect = vec3<f32>(unpack2x16unorm(stamps[s + 4u]), f32(packed & 0xffffu) / 65535.0);
        let slice = (packed >> 16u) & 0xffu;
        let kind = f32(packed >> 24u);
        let look = unpack2x16float(stamps[s + 6u]);
        let metres = look.x;
        let extra = look.y;
        let half = stamp_f(s + 7u);
        // The picture's top left is its square's corner at -X and +Y.
        let uv = rect.xy + vec2<f32>(0.5 + 0.5 * local.x, 0.5 - 0.5 * local.y) * rect.z;
        let k_uv = vec2<f32>(0.5, -0.5) * rect.z;
        let dx = (m * across) * k_uv;
        let dy = (m * along) * k_uv;
        if kind > 0.5 {
            // A print: older ones are read from a blurrier mipmap.
            let blur = exp2(2.5 * extra);
            let d = textureSampleGrad(stamp_data, ground_surface_sampler, uv, slice, dx * blur, dy * blur);
            let p = textureSampleGrad(stamp_pictures, ground_surface_sampler, uv, slice, dx * blur, dy * blur).a;
            out.dz += (d.b - 0.5) * 2.0 * metres;
            out.press = max(out.press, p);
            out.age = max(out.age, extra * p);
            if colour {
                // The picture's tilt, back from the stamp's turn to the
                // ground's, flatter as the print is shallower.
                let n = d.rg * 2.0 - 1.0;
                let back = transpose(m) * half;
                out.tilt += (back * n) * clamp(metres / 0.015, 0.2, 1.5) * (1.0 - 0.5 * extra);
            }
        } else {
            let pic = textureSampleGrad(stamp_pictures, ground_surface_sampler, uv, slice, dx, dy);
            if pic.a < 0.05 {
                if colour {
                    // Three mipmaps blurrier: about an eighth of the
                    // picture's square around the piece.
                    let halo = textureSampleGrad(stamp_pictures, ground_surface_sampler, uv, slice, dx * 8.0, dy * 8.0).a;
                    out.around = max(out.around, min(2.0 * halo, 1.0));
                }
                continue;
            }
            let d = textureSampleGrad(stamp_data, ground_surface_sampler, uv, slice, dx, dy);
            let rise = (d.b - extra) * metres;
            if rise > out.piece_rise {
                out.piece_rise = rise;
                out.piece_centre = c;
                out.piece_half = half;
                out.piece_cover = pic.a;
                if colour {
                    out.piece_slice = slice;
                    out.piece_colour = pic.rgb;
                    let n = d.rg * 2.0 - 1.0;
                    out.piece_normal = (transpose(m) * half) * n;
                    out.piece_rough = d.a;
                }
            }
        }
    }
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
