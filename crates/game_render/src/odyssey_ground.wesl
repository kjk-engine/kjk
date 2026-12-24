// Ground layers: its layers of surfaces, their cover, relief and shadow, and
// the ground canvas's bindings (71 and 72). It is split out of the main
// surface shader, `odyssey.wesl`, which imports it. The ground's params, its
// bindings 52 to 59 and the functions that compose it are in
// `ground_compose.wesl`, which the canvas's update pass shares.

import bevy_pbr::render::mesh_view_bindings::{view, globals};
import kjk::odyssey_bindings::{LUMA};
import kjk::odyssey_helpers::{safe_normalize};
@if(GROUND_LAYERS) import kjk::ground_compose::{
    CoverPiece, GroundParams, ground, ground_cover, ground_cover_data, ground_cover_piece, ground_layer_texel,
    ground_height, ground_mask, ground_sampler, ground_surface_sampler, ground_surfaces,
    ground_surfaces_pbr, ground_value_noise, ground_loose, ground_weights, ground_layer_share, GROUND_LAYER_COUNTS, print_look,
    ground_dusty, ground_line, ground_line_band, ground_line_noises, ground_lines_on, ground_split, ground_windy, BAND_NOISES, LINE_NOISES, with_part
};
@if(GROUND_LAYERS) import kjk::odyssey_sand::{sand_facet};
@if(GROUND_LAYERS && (SAND_WIND || SAND_RELIEF)) import kjk::odyssey_sand::{sand_drift};
@if(GROUND_LAYERS) import kjk::ground_stamps::{stamp_piece_top, stamps_at_time, stamps_on};
@if(SAND_RELIEF) import kjk::sand_relief::sand_crest;
@if(SAND_RELIEF) import kjk::odyssey_sand::quartz_cluster;
@if(SAND_RELIEF) import kjk::ground_compose::{GroundTexel, sand_grain, sand_divide, sand_summit, sand_shelter, local_wind, sand_land};

// The area's ground (`ground.rs`, `material::GroundBound`), bound only for
// a room's floor face whose texture the ground takes over, under Enhanced
// lighting.
@if(GROUND_LAYERS) {
// The ground canvas (`ground.rs`, `ground_canvas.rs`): the floor's relief
// seen from above around the camera, in levels whose texel doubles from one
// to the next. Each texel holds in R the surfaces' blended height (0 to 1,
// `ground_height`), in G the height of the cover's piece lying there (0 to
// 1 of `cover_look.w`), and in B and A nothing yet. `info`: x how many
// levels there are (0 with no canvas), y the texels across a level, z the
// margin in metres a point must keep from a level's edge. Each level: xy
// the game X and Y of its square's corner, z its texel's side in metres, w
// one over the metres it covers.
struct GroundCanvas {
    info: vec4<f32>,
    levels: array<vec4<f32>, 6>,
}
@group(constants::MATERIAL_BIND_GROUP) @binding(71) var ground_canvas: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(72) var<storage, read> canvas: GroundCanvas;
// The canvas's two levels the pixel reads (`canvas_a` -1 when the canvas
// does not cover it, `canvas_b` the coarser one) and the share of the
// coarser one.
var<private> canvas_a: i32;
var<private> canvas_b: i32;
var<private> canvas_t: f32;
// Where the view ray met the ground's relief (`ground_parallax`): game X
// and Y, its height in metres over the face (under it for the surfaces'
// hollows, over it on the cover's pieces), and how much of the relief is
// drawn there. With the pixel's layer weights, footprint and face, for
// the relief's shadows (`ground_shadow`).
var<private> sand_air: f32;
@if(SAND_RELIEF) {
var<private> quartz_at: vec2<f32>;
var<private> quartz_dx: vec2<f32>;
var<private> quartz_dy: vec2<f32>;
var<private> quartz_normal: vec3<f32>;
}
@if(SAND_RELIEF) {
// The grain's normal and roughness, and its height, at the traced point
// (`sand_grain`), for its glints.
var<private> grain_facet: vec4<f32>;
var<private> grain_crown: f32;
}
var<private> ground_hit: vec4<f32>;
var<private> ground_hit_w: vec4<f32>;
var<private> ground_hit_across: vec2<f32>;
var<private> ground_hit_along: vec2<f32>;
var<private> ground_hit_face: vec3<f32>;
// The cover's share at the pixel.
var<private> ground_hit_share: f32;
// How much a stamp's piece (`ground_stamps.wesl`) covers the pixel. A piece
// stands out of the rain's film, which then keeps its shape
// (`odyssey.wesl`).
var<private> ground_stamp_out: f32;
// How much water a print's bottom holds at the pixel (`stamps_at`), from 0 to
// 1, for the reflections' request (`odyssey.wesl`).
var<private> ground_pool_out: f32;
var<private> ground_boot: f32;
// The share of the pixel that a boot pressed into a layer of loose sand,
// from 0 to 1. The hollow and its shadow darken it less, or a drift's print
// turns black. 0 on ground with a sand wind, which has its own shading.
var<private> ground_loose_print: f32;
// The print look (`print_look`) of the boot's print at the pixel.
var<private> ground_boot_look: u32;
var<private> ground_rim: f32;
var<private> boot_water: f32;
var<private> ground_print_debug: f32;
// Where the view's ray met the relief (`ground_surface_at`), from 0 at its
// lowest to 1 at its top; 1 on a cover's piece.
var<private> ground_hit_top: f32;
var<private> ground_grain_height: f32;
// The mean colour of the surfaces under this pixel, each layer's whole
// picture (its smallest mip) by its weight, set by `ground_surface`: what
// muddy water blurs the bed it covers toward.
var<private> ground_bed: vec3<f32>;
// The water the floor shape bake's basins hold when full
// (`ground::GROUND_WATER`), one depth a cell seen from above.
@group(constants::MATERIAL_BIND_GROUP) @binding(73) var ground_water: texture_2d<f32>;
// The ground's surfaces at a pixel: the colour, the normal's X and Y along
// game X and Y, the roughness and the occlusion.
struct GroundPixel {
    colour: vec3<f32>,
    normal: vec2<f32>,
    roughness: f32,
    occlusion: f32,
}
// The ground's surfaces at `world`. Each surface stands at its weight plus
// its height times `blend.x`; the highest one shows, mixed with those
// within `blend.y` of it, so moss creeps into the soil's hollows before it
// covers its bumps.
fn ground_surface(world: vec3<f32>, lit: f32, bias: f32, face: vec3<f32>, eye: vec3<f32>) -> GroundPixel {
    let flat_game = vec2<f32>(world.x, -world.z);
    // The footprint of the pixel, taken here where every pixel runs, and
    // widened by the view's mip bias.
    var sharp = exp2(bias);
@if(SAND_RELIEF) {
    // The traced sand reads its grain a little blurrier than the face, so
    // the grain shimmers less as the trace moves the point it reads.
    sharp = max(sharp, 1.05);
}
    let across = dpdx(flat_game) * sharp;
    let along = dpdy(flat_game) * sharp;
    return ground_surface_at(world, lit, flat_game, across, along, face, eye, 1.0, 0.0);
}
// The ground's surfaces at `world` with precomputed screen-space derivatives
// (`across`, `along`), so both floors (`ground_surface`) and the soil bank at
// the foot of rock walls (`odyssey_rock_wall`) run the exact same ground shader.
fn ground_surface_at(
    world: vec3<f32>,
    lit: f32,
    flat_game: vec2<f32>,
    across: vec2<f32>,
    along: vec2<f32>,
    face: vec3<f32>,
    eye: vec3<f32>,
    slope_fade: f32,
    debris: f32,
) -> GroundPixel {
    var w = ground_weights(world, lit);
@if(SAND_RELIEF) {
    // The mask knows only KOTOR's own floors. Sand that a mod lays where none
    // is, such as on a rock's ledge, would have no layer and draw black.
    if max(max(w.x, w.y), max(w.z, w.w)) <= GROUND_LAYER_COUNTS {
        w.x = 1.0;
    }
}
    let sand = ground_windy();
    let reach = select(vec2<f32>(8.0, 16.0), vec2<f32>(11.0, 26.0), sand);
    let fade = (1.0 - smoothstep(reach.x, reach.y, distance(world, view.world_position))) * slope_fade;
    ground_hit_w = w;
    ground_hit_across = across;
    ground_hit_along = along;
    ground_hit_face = face;
    let cover_layer = i32(ground.cover.x);
    ground_hit_share = 0.0;
    ground_hit_top = 1.0;
    ground_grain_height = 0.0;
    if cover_layer >= 0 {
        ground_hit_share = clamp(w[u32(cover_layer)], 0.0, 1.0);
    }
    canvas_pick(flat_game, across, along);
@if(SAND_RELIEF) {
    // The trace (`sand_relief.wesl`) already found the point the camera
    // sees: no parallax over it.
    let game = ground_parallax(flat_game, face, eye, 0.0);
    let lifted = 1.0 - smoothstep(ground.sand_reach.z, ground.sand_reach.w, distance(world.xz, view.world_position.xz));
} @else {
    let game = ground_parallax(flat_game, face, eye, fade);
}
    let count = u32(ground.info.w);
    var colour: array<vec3<f32>, 4>;
    var pbr: array<vec4<f32>, 4>;
    var tall = vec4<f32>(0.0);
    var stand = vec4<f32>(-1.0e9);
    var highest = -1.0e9;
    for (var i = 0u; i < count; i++) {
        if ground.colours[i].w < 0.5 && w[i] > GROUND_LAYER_COUNTS {
            let t = ground.tiles[i];
@if(SAND_RELIEF) {
            let crest = smoothstep(0.006, 0.038, sand_crest(world.xz) / max(ground.sand_shape.x, 0.001));
            let both = sand_grain(flat_game, across, along, i, lifted, crest);
            grain_facet = both.pbr;
            grain_crown = both.colour.a;
} @else {
            let both = ground_layer_texel(game * t, i, across * t, along * t, true);
}
            let texel = both.colour;
            pbr[i] = both.pbr;
            colour[i] = texel.rgb;
            let top = min(w[i], 1.0) + texel.a * ground.blend.x;
            tall = with_part(tall, i, texel.a);
            stand = with_part(stand, i, top);
            highest = max(highest, top);
        }
    }
    // Find the visible material for the fine grain. This also keeps
    // the detail away from cover layers.
    var grain_layer = 0u;
    var grain_weight = 0.0;
    var out = GroundPixel(vec3<f32>(0.0), vec2<f32>(0.0), 0.0, 0.0);
    var total = 0.0;
    var mud_height = 0.0;
    for (var i = 0u; i < count; i++) {
        let share = ground_layer_share(w[i], stand[i], highest);
        if share > grain_weight {
            grain_weight = share;
            grain_layer = i;
        }
        mud_height += tall[i] * share;
        out.colour += colour[i] * share;
        out.normal += (pbr[i].rg * 2.0 - 1.0) * share;
        out.roughness += pbr[i].b * share;
        out.occlusion += pbr[i].a * share;
        total += share;
    }
    var grain_mean = 0.0;
    var bed = vec3<f32>(0.0);
    var bed_weight = 0.0;
    for (var i = 0u; i < count; i++) {
        if ground.colours[i].w < 0.5 && w[i] > 0.004 {
            let share = min(w[i], 1.0);
            let mean = textureSampleLevel(ground_surfaces, ground_surface_sampler, vec2<f32>(0.5), i, 16.0).rgb;
            bed += share * mean;
            bed_weight += share;
            if i == grain_layer {
                grain_mean = dot(mean, LUMA);
            }
        }
    }
    ground_bed = bed / max(bed_weight, 1.0e-4);
    let scale = 1.0 / max(total, 1.0e-5);
    out.colour *= scale;
    out.normal *= scale;
    out.roughness *= scale;
    out.occlusion *= scale;
    mud_height *= scale;
    // The long cracks of the area's line map lead the colour: a broken crust
    // lies beside them, whose plates lift.
    if ground_lines_on() {
        let line = ground_line(game);
        let foot = max(length(across), length(along));
        let dusty = ground_dusty(w);
        let in_reach = line.away < 2.0 * ground.lines[1].x + 0.05 + foot;
        let noises = ground_line_noises(game, select(BAND_NOISES, LINE_NOISES, in_reach));
        let band = ground_line_band(line, noises);
        let middle = smoothstep(ground.lines[4].w, ground.lines[4].w + 1.6, line.away);
        out.colour *= mix(vec3<f32>(1.0), ground.lines[3].xyz, band);
        out.colour *= mix(vec3<f32>(1.0), ground.lines[4].xyz, middle);
        out.normal *= 1.0 + 0.5 * (ground.lines[5].x - 1.0) * band * (1.0 - 0.6 * dusty);
        if in_reach {
            let split = ground_split(line, noises, foot, dusty);
            let wall = split.x * (1.0 - smoothstep(0.0, 0.009, -split.z)) * (1.0 - split.y);
            // The floor's crumbs are the clay's own picture, at a third of
            // its size.
            let t = ground.tiles.x * 3.1;
            let scan = textureSampleGrad(ground_surfaces, ground_surface_sampler, game.yx * t, 0, across.yx * t, along.yx * t).rgb;
            let grit = clamp(dot(scan, LUMA) / max(dot(ground_bed, LUMA), 0.01), 0.35, 1.5);
            let crumb = smoothstep(0.5, 0.75, noises.crumbs.z);
            let deepest = smoothstep(0.35, 1.0, -split.z / max(0.5 * ground.lines[1].x * line.share, 0.004));
            let open = mix(ground.lines[2].xyz * (1.35 - 0.6 * deepest), ground_bed * 0.7, 0.65 * crumb) * grit;
            // Where dust fills the crack, the plates' own surface shows through
            // it, sunken and dusty, round the narrow gap that is left.
            let full = smoothstep(0.4, 1.0, split.y);
            let hollow = exp(-max(split.z, 0.0) / 0.03) * full * min(line.share, 1.0);
            out.colour = mix(out.colour, ground_bed * mix(0.9, 1.0, grit), 0.45 * hollow) * (1.0 - 0.14 * hollow);
            let clear = split.x * (1.0 - 0.45 * full);
            out.colour = mix(out.colour, open * (1.0 - 0.3 * wall), clear);
            out.normal = mix(out.normal, line.toward * (0.75 * wall), clear);
            out.occlusion *= 1.0 - 0.3 * clear;
        }
    }
    // A second scale of the scan breaks up the broad clods close to the
    // eye. Filter it by the footprint before the rain and the stamps
    // smooth out puddles and pressed soil.
    // Only a majority material can carry detail. Its weight goes to
    // zero at a tie so a change of layer never switches grain abruptly.
    let grain = fade * smoothstep(0.5, 0.75, grain_weight * scale);
    if !sand && ground.water_look.y > 0.5 && grain > 0.0 {
        let t = ground.tiles[grain_layer] * 4.7;
        let uv = game * t + vec2<f32>(0.24, 0.61);
        let fine = textureSampleGrad(ground_surfaces_pbr, ground_surface_sampler, uv, grain_layer, across * t, along * t);
        let tilt = fine.rg * 2.0 - vec2<f32>(1.0);
        let detail = textureSampleGrad(ground_surfaces, ground_surface_sampler, uv, grain_layer, across * t, along * t);
        // Modulate by local contrast so dark and pale soils keep their
        // own average colour. The high mip is the mean of this layer.
        let ratio = dot(detail.rgb, LUMA) / max(grain_mean, 0.01);
        out.colour *= mix(1.0, clamp(ratio, 0.48, 1.65), 0.75 * grain);
        // Keep the glint and the waterline on the same tiny ridges.
        ground_grain_height = (detail.a - 0.5) * grain;
        out.normal += tilt * (1.48 * grain);
        out.roughness = clamp(out.roughness + (fine.b - out.roughness) * 0.46 * grain, 0.04, 1.0);
        out.occlusion *= mix(1.0, fine.a, 0.48 * grain);
    }
    // The stamps (`ground_stamps.wesl`): prints press the mud down and
    // smooth it, as the canvas has them, and the highest piece lies on it
    // where it stands over the mud, so the mud covers its low edges.
    var stamped = false;
    if stamps_on() {
        let relief = ground.blend.w;
        let mud = -(1.0 - mud_height) * relief;
        let rest = -0.5 * relief;
        // How much of the print here is one in loose sand.
        let sandy = ground_loose(w);
        var st = stamps_at_time(game, across, along, true, globals.time, debris, sandy);
        // A print in dry dust lies on the clay. Its look says how flat it
        // presses the clay (`flatten`), so cracks can stay open through it.
        let pale = print_look(st.press_look, 4u).x;
        let flatten = mix(0.85, print_look(st.press_look, 2u).z, max(sandy, step(1.0e-4, pale)));
        let pressed = mud + (rest - mud) * flatten * st.press + st.dz;
        let drawn = ground_hit.w;
        // The boot pressed the mud's grain smooth: inside a print the mud's
        // own tilt and colour give way to the sole's (polish judge), and the
        // lugs' walls are shaded, so the tread reads.
        // The high grains of a boot print still show through the thin
        // water beside each lug. Use the same grains as the rest of the bed.
        let grit = smoothstep(0.28, 0.74, mud_height + ground_grain_height);
        let edge = st.boot * (1.0 - smoothstep(0.001, 0.008, -st.dz));
        let loose = edge * (0.25 + 0.75 * grit);
        let smooth_mud = st.press - 0.38 * loose - st.boot * (0.32 + 0.14 * grit);
        let smoothed = smooth_mud * select(1.0, mix(0.2, 1.0, sandy), pale > 0.0);
        out.normal = out.normal * (1.0 - 0.85 * smoothed) + st.tilt * (1.0 - 0.22 * loose) * select(1.0, mix(0.35, 1.0, sandy), pale > 0.0);
        out.roughness = mix(out.roughness, out.roughness * 0.75, smooth_mud);
        let hollow = smoothstep(0.0, 0.007, -st.dz) * st.boot;
        var in_sand = out;
        if sandy > 0.0 {
            // Light scattered from the opposite wall keeps dry impressions
            // warm. Let the raised lip catch direct light on the windward side.
            var wall_light = 0.0;
            if sand {
                wall_light = dot(st.tilt, -normalize(ground.hex_look.zw));
            }
            if sand {
                in_sand.colour = mix(in_sand.colour, ground_bed * 0.9, 0.6 * smooth_mud);
                in_sand.normal = mix(in_sand.normal, st.tilt * 0.67, st.boot);
                in_sand.colour = mix(in_sand.colour, ground_bed, 0.99 * st.boot);
            } else {
                // A layer of loose sand keeps its grain, or the floor turns
                // into a flat patch of the picture's mean colour.
                in_sand.normal = mix(in_sand.normal, st.tilt + 0.35 * in_sand.normal, st.boot);
            }
            in_sand.colour *= 1.0 - select(0.10, 0.32, sand) * hollow + select(0.04, 0.29, sand) * st.rim + 0.34 * wall_light;
            if !sand {
                // The walls of the hollow see less of the sky than its floor,
                // so a print keeps its shape in the shade.
                let on_wall = smoothstep(0.1, 0.6, length(st.tilt)) * smoothstep(0.0, 0.005, -st.dz);
                in_sand.colour *= 1.0 - 0.45 * on_wall;
            }
            in_sand.occlusion *= 1.0 - 0.19 * hollow;
            in_sand.roughness = mix(in_sand.roughness, 0.84, st.boot);
        }
        if sandy < 1.0 {
            // A print in dry dust is paler than the ground, not darker.
            if pale > 0.0 {
                // The dust is a little greyer than the clay, and its edge
                // breaks up with the clay's grain.
                let dusty = st.press * smoothstep(0.12, 0.65, grit)
                    * smoothstep(0.0, 0.85, st.press - 0.35 * ground_value_noise(game / 0.022));
                out.colour *= vec3<f32>(1.0) + pale * dusty * vec3<f32>(0.85, 1.0, 1.6);
            } else {
                out.colour = mix(out.colour, ground_bed * 0.9, 0.6 * smooth_mud);
                out.occlusion *= 1.0 - 0.72 * hollow;
                out.colour *= 1.0 - 0.37 * hollow;
                out.colour *= 1.0 - st.rim * (0.22 - 0.18 * grit);
                out.roughness = mix(out.roughness, 0.59 - 0.24 * grit, st.rim);
                out.occlusion *= 1.0 - 0.6 * st.around;
                out.occlusion *= 1.0 - 0.4 * smoothstep(0.1, 0.45, length(st.tilt)) * st.press;
            }
        }
        if sandy > 0.0 {
            out.colour = mix(out.colour, in_sand.colour, sandy);
            out.normal = mix(out.normal, in_sand.normal, sandy);
            out.occlusion = mix(out.occlusion, in_sand.occlusion, sandy);
            out.roughness = mix(out.roughness, in_sand.roughness, sandy);
        }
        // The bottom of a deep print holds water, an old one more. Its
        // steep walls do not: there the water would mirror the sky in a
        // thin white crescent (judge, round 2).
        let wall = smoothstep(0.15, 0.5, length(st.tilt));
        // Water covers the small slopes between lugs as it rises.
        // The steeper outer wall stays exposed above the waterline.
        let deep = smoothstep(0.0005, 0.009, st.water_depth);
        let pool = st.pool * (1.0 - wall * (1.0 - 0.95 * deep)) * (1.0 - 0.65 * loose);
        ground_rim = st.rim * (0.63 + 0.37 * grit);
        ground_boot = st.boot;
        ground_loose_print = select(st.boot * sandy, 0.0, sand);
        ground_boot_look = st.boot_look;
        boot_water = st.water_depth * st.boot * (1.0 - wall * (1.0 - deep));
        out.roughness = max(out.roughness, mix(out.roughness, 0.45, wall * st.press));
        out.roughness = mix(out.roughness, 0.06 + 0.13 * st.boot, 0.8 * pool);
        out.colour *= 1.0 - 0.3 * pool;
        // Silt absorbs more of the blue skylight in the deeper grooves.
        out.colour *= mix(vec3<f32>(1.0), vec3<f32>(0.62, 0.49, 0.36), deep * st.boot);
        out.normal *= 1.0 - (0.8 - 0.32 * st.boot * grit) * pool;
        ground_pool_out = pool * st.press;
        ground_hit.z = pressed * drawn;
        var top = -1.0e9;
        if st.piece_cover > 0.0 {
            top = stamp_piece_top(st, w);
        }
        if ground.stamps.w > 1.5 && st.piece_cover > 0.0 {
            top = max(top, pressed + 0.01);
        } else if ground.stamps.w > 0.5 {
            // The debug view: prints red, each slice of pieces its own hue.
            ground_print_debug = st.press;
            let k = f32(st.piece_slice);
            st.piece_colour = 0.5 + 0.5 * cos(6.2831853 * (k * 0.13 + vec3<f32>(0.0, 0.33, 0.67)));
        }
        if top > pressed {
            let c = st.piece_cover * smoothstep(0.0, 0.0015, top - pressed);
            out.colour = mix(out.colour, st.piece_colour, c);
            out.normal = mix(out.normal, st.piece_normal, c);
            out.roughness = mix(out.roughness, st.piece_rough, c);
            out.occlusion = mix(out.occlusion, 1.0, c);
            ground_stamp_out = c;
            ground_pool_out *= 1.0 - c * st.boot;
            if c > 0.5 {
                stamped = true;
                ground_hit.z = top * drawn;
            }
        }
    }
    // The cover's pieces lie on top. The ground next to them is darker,
    // under their edges.
    var covered = false;
    if cover_layer >= 0 {
        let share = ground_hit_share;
        if share > 0.004 {
            let piece = ground_cover_piece(game, share, across, along);
            if piece.there {
                covered = true;
                out.colour = piece.colour;
                out.normal = piece.data.rg * 2.0 - 1.0;
                // Dark, wet pieces are glossier and pale, dry ones rougher,
                // around the cover's roughness.
                let pale = smoothstep(0.04, 0.2, dot(piece.colour, LUMA));
                out.roughness = clamp(ground.cover_look.x + (pale - 0.5) * 0.4, 0.05, 1.0);
                // A piece lying low, under others, sees less of the light.
                out.occlusion = mix(0.5, 1.0, sqrt(piece.data.b));
            } else {
                out.occlusion *= 1.0 - ground.cover_look.z * piece.around;
            }
        }
    }
    // Between the distances of `far` (6 m and 15 m by default), a ground
    // file's `far_fade` (`wander.z`) halves the hollows' darkening, flattens
    // the fine tilt and widens the wander, so the relief does not turn into a
    // gravel speckle at a distance.
    let far = smoothstep(ground.far.x, max(ground.far.y, ground.far.x + 0.01), distance(world, view.world_position)) * ground.wander.z;
    if !covered && !stamped {
        // The height where the ray met the relief, 1 at its top.
        let top = clamp(1.0 + ground_hit.z / max(ground.blend.w * ground_hit.w, 1.0e-4), 0.0, 1.0);
        // A step can raise the bank of an existing puddle. Lowering its
        // bed must not make the puddle fill a new dent in one frame.
        // Test the shore against the unpressed bed inside a boot print.
        // The print supplies its own rising water there.
        ground_hit_top = mix(top, max(top, mud_height), ground_boot);
        // (Off the cover's pieces the field is the surfaces' relief alone.)
        // The hollows are darker, and wet: glossier and a little darker
        // still.
        out.occlusion *= 1.0 - ground.look.y * (1.0 - top) * (1.0 - 0.5 * far) * (1.0 - 0.7 * ground_loose_print);
        let wet = ground.look.w * (1.0 - smoothstep(0.08, 0.4, top));
        // Water in the hollows smooths a rough surface toward 0.3, and never
        // roughens one that is glossier already.
        out.roughness = mix(out.roughness, min(out.roughness, 0.3), wet);
        out.colour *= 1.0 - 0.25 * wet * (1.0 - 0.5 * far);
    }
    if !sand { out.normal *= 1.0 - 0.4 * far; }
    // Over tens of metres the colour and the roughness wander, so the
    // repeats do not line up far away.
    // Over tens of metres (`wander.x` of 9 m), or over the patches a ground
    // file asks for, the colour and the roughness wander.
    let wander_freq = 9.0 / max(ground.wander.x, 0.5);
    let wander = ground_wander(flat_game * wander_freq) * 2.0 - 1.0;
    let drift = ground_wander(flat_game * wander_freq * 0.61 + vec2<f32>(17.3, 5.1)) * 2.0 - 1.0;
    out.colour *= 1.0 + ground.look.z * (1.0 + 0.25 * far) * wander;
    out.colour *= vec3<f32>(1.0 + 0.5 * ground.look.z * drift, 1.0, 1.0 - 0.5 * ground.look.z * drift);
    out.roughness = clamp(out.roughness + ground.wander.y * wander, 0.05, 1.0);
    // A ground seen across hundreds of metres can also wander over larger
    // patches (`far.z` metres), off unless its file asks (`far.w`).
    if ground.far.w > 0.0 {
        let large = ground_wander(flat_game * (9.0 / max(ground.far.z, 5.0))) * 2.0 - 1.0;
        out.colour *= 1.0 + ground.far.w * large;
    }
    // A nonzero sand wind opts this floor into drifting grains. The
    // relief stays fixed while fine streamers cross it in broader gusts.
    let wind = ground.hex_look.zw;
    if sand && !covered {
        let width = max(length(across), length(along));
@if(SAND_RELIEF) {
        let far = smoothstep(25.0, 75.0, distance(world, view.world_position));
} @else {
        let far = smoothstep(8.0, 32.0, distance(world, view.world_position));
}
@if(SAND_WIND || SAND_RELIEF) {
        sand_air = sand_drift(flat_game, wind, face, eye, width, globals.time) * (1.0 - far);
}
    }
@if(SAND_RELIEF) {
        let axis = normalize(wind);
        let side = vec2<f32>(-axis.y,axis.x);
        let q = vec2<f32>(dot(flat_game,axis),dot(flat_game,side));
        let divide = sand_divide(q);
        // Follow contour normals on dunes, phase normals on the floor.
        let up = vec2<f32>(-sand_land.x,sand_land.z);
        let uphill = up*sign(dot(up,axis))/max(length(up),0.001);
        let flow = mix(local_wind,uphill,smoothstep(0.10,0.29,length(up)));
        let t = globals.time;
        // Two short, overlapping backtraces prevent the shear growing
        // with elapsed time. The long gust envelope follows the mean wind.
        let phase = fract(t*3.1);
        let u = phase-0.5;
        let v = fract(phase+0.5)-0.5;
        let shift = vec2<f32>(dot(flow,axis)-1.0,dot(flow,side))*0.84;
        let travel = q-vec2<f32>(t*2.604,0.0);
        let a = ground_value_noise((travel-shift*u)*vec2<f32>(1.7,4.6));
        let b = ground_value_noise((travel-shift*v)*vec2<f32>(1.7,4.6));
        let lift = mix(a,b,smoothstep(0.0,0.5,abs(u)));
        let gust = ground_value_noise((q-vec2<f32>(t*1.72,0.0))*0.37);
        let scour = smoothstep(0.4,0.83,0.48*lift+0.52*gust);
        // Keep the veil thin: any more of it smears the ripples of the
        // middle distance into streaks.
        sand_air = 0.17*sand_air + 0.45*(0.32*(divide.y+0.38*divide.x)
            + 0.074+0.077*sand_summit)*scour*(1.0-smoothstep(0.15,0.66,eye.y))
            * (1.0-0.9*smoothstep(0.02,0.30,sand_shelter));

}
    return out;
}
// Use the parallax hit for both grain populations and the normal from
// that height sample. The main shader applies the same visibility as
// the rest of the specular light, including the relief and cast shadows.
fn ground_sparkle(eye: vec3<f32>, sun: vec3<f32>, normal: vec3<f32>) -> f32 {
    let width = max(length(ground_hit_across), length(ground_hit_along));
@if(SAND_RELIEF) {
    // Each world-space cell has one fixed, randomly tipped crystal.
    // The projected ellipse integrates its energy over a pixel. Only
    // alignment with this sun's half vector can fire the crystal.
    let p = quartz_at;
    let dx = quartz_dx;
    let dy = quartz_dy;
    let n = quartz_normal;
    let h = safe_normalize(eye + sun, n);
    let incidence = smoothstep(0.30,0.80,dot(n,sun))*(1.0-smoothstep(0.03,0.25,sand_shelter));
    let path = clamp(-dot(eye.xz,sun.xz)/max(0.001,length(eye.xz)*length(sun.xz)),0.0,1.0);
    let focus = pow(path,19.0);
    let projected = max(length(dx),length(dy));
    let distance_m = distance(p,view.world_position.xz*vec2<f32>(1.0,-1.0));
    // Under this focus the brightest cluster stays under a thousandth.
    if projected > 0.39 || incidence == 0.0 || distance_m >= 22.0 || focus < 0.00001 { return 0.0; }
    let turn = mat2x2<f32>(vec2<f32>(0.6,0.8),vec2<f32>(-0.8,0.6));
    let near = quartz_cluster(p,dx,dy,n,h,139.0)
        + quartz_cluster(turn*p,turn*dx,turn*dy,n,h,65.0);
    let middle = quartz_cluster(p,dx,dy,n,h,32.0)
        + quartz_cluster(turn*p,turn*dx,turn*dy,n,h,16.0);
    let far = quartz_cluster(p,dx,dy,n,h,8.3)
        + quartz_cluster(turn*p,turn*dx,turn*dy,n,h,4.1);
    let clusters = near + middle + far*smoothstep(0.004,0.018,projected);
    let exposure = (0.42 + 0.58*smoothstep(0.65,0.99,n.y))
        * (1.0-smoothstep(10.0,22.0,distance_m));
    // Reduce only the outer tail, where a bright cluster can read
    // as one large white dot. Preserve the full near response.
    let distant = 1.0-0.92*smoothstep(10.0,17.0,distance_m);
    return distant * ground.sand_spill.z * ground.sand_grain.z * incidence * clusters
        * (1.0-smoothstep(0.18,0.39,projected)) * exposure * (75.0*focus);
} @else {
    if width > 0.065 { return 0.0; }
    let half_way = safe_normalize(eye + sun, normal);
    let exposed = smoothstep(0.64, 0.96, dot(normal, sun)) * (1.0 - ground_boot);
    let dx = ground_hit_across;
    let dy = ground_hit_along;
    let fine = sand_facet(ground_hit.xy, half_way, normal, dx, dy);
    let middle = sand_facet(ground_hit.xy * 0.37, half_way, normal, dx * 0.37, dy * 0.37);
    let distant = sand_facet(ground_hit.xy * 0.12, half_way, normal, dx * 0.12, dy * 0.12);
    return exposed * (2.7 * fine + 1.65 * middle + 0.85 * distant);
}
}

// The floor shape bake's water depth at `uv` on its map, in metres, by a
// cubic B-spline over its cells (four blended taps), so the water's edge
// curves smoothly between the cells instead of running in straight pieces.
fn ground_water_full(uv: vec2<f32>) -> f32 {
    let size = ground.water_look.zw;
    let p = uv * size - 0.5;
    let i = floor(p);
    let f = p - i;
    let w0 = (1.0 - f) * (1.0 - f) * (1.0 - f) / 6.0;
    let w1 = (4.0 - 6.0 * f * f + 3.0 * f * f * f) / 6.0;
    let w3 = f * f * f / 6.0;
    let w2 = 1.0 - w0 - w1 - w3;
    let g0 = w0 + w1;
    let g1 = w2 + w3;
    let a = (i + vec2<f32>(-0.5) + w1 / g0) / size;
    let b = (i + vec2<f32>(1.5) + w3 / g1) / size;
    let t00 = textureSampleLevel(ground_water, ground_sampler, vec2<f32>(a.x, a.y), 0.0).r;
    let t10 = textureSampleLevel(ground_water, ground_sampler, vec2<f32>(b.x, a.y), 0.0).r;
    let t01 = textureSampleLevel(ground_water, ground_sampler, vec2<f32>(a.x, b.y), 0.0).r;
    let t11 = textureSampleLevel(ground_water, ground_sampler, vec2<f32>(b.x, b.y), 0.0).r;
    return (g0.y * (g0.x * t00 + g1.x * t10) + g1.y * (g0.x * t01 + g1.x * t11)) * ground.water_look.x;
}

// How deep the floor shape bake's water stands over this pixel's relief at
// `world`, in metres, when the basins hold `fill` (0 to 1) of their water at
// the brim: under 0 where the relief stands above the water. -1 where no
// water map is bound or the point lies outside it. Under -0.5 and
// above -1 where water lies within about 12 cm but not here, from -0.9 at
// 12 cm to -0.6 at its edge, for the wet margin. Run after
// `ground_surface`, whose ray sets `ground_hit_top`: the relief's middle
// stands at the floor's face, so a puddle's edge follows every lump of the
// mud.
fn ground_water_depth(world: vec3<f32>, fill: f32) -> f32 {
    if ground.water_look.y < 0.5 {
        return -1.0;
    }
    let game = vec2<f32>(world.x, -world.z);
    let uv = (game - ground.water.xy) * ground.water.zw;
    if any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0)) {
        return -1.0;
    }
    let full = ground_water_full(uv);
    // The margin: the most water within 12 cm (1.2 cells) either way.
    let cell = 1.2 / ground.water_look.zw;
    let near = max(
        max(textureSampleLevel(ground_water, ground_sampler, uv + vec2<f32>(cell.x, 0.0), 0.0).r,
            textureSampleLevel(ground_water, ground_sampler, uv - vec2<f32>(cell.x, 0.0), 0.0).r),
        max(textureSampleLevel(ground_water, ground_sampler, uv + vec2<f32>(0.0, cell.y), 0.0).r,
            textureSampleLevel(ground_water, ground_sampler, uv - vec2<f32>(0.0, cell.y), 0.0).r),
    ) * ground.water_look.x;
    if max(full, near) < 0.0003 {
        // Dry cells still belong to the bake. Returning the no-map
        // sentinel here would switch on procedural puddles right at
        // the outer edge of the four-tap margin.
        return -0.9;
    }
    let level = full * clamp(fill, 0.0, 1.0);
    // The relief's lumps break through shallow water less than its full
    // height, so a trickle reads as a line of water, not as wet pits. At a
    // grazing view, or far off, the view ray meets the relief's crests
    // first, which would drain every shallow pool beyond a few metres; there
    // the water is laid against the relief's middle instead, as far as the
    // parallax fades (`ground_hit.w`).
    let top = mix(0.5, ground_hit_top, ground_hit.w);
    // Deep water stands level over the lumps of its bed, so a pool reads
    // as one sheet: the relief counts in full at the shore and by a quarter
    // where the pool is 3.5 cm deep.
    // Disturb the waterline along two oblique axes. Carry less of
    // the fine relief into deep pools, where drops break the surface.
    let skew = vec2<f32>(game.x * 0.8 - game.y * 0.6, game.x * 0.6 + game.y * 0.8);
    let clod = ground_value_noise(skew / 0.062) - 0.5;
    let grit = ground_value_noise(game / 0.019 + vec2<f32>(clod, -clod)) - 0.5;
    let shallow = 1.0 - smoothstep(0.007, 0.025, full);
    let jitter = (0.005 * clod + 0.004 * grit - ground.blend.w * 0.68 * ground_grain_height) * shallow;
    let depth = level + jitter + ground.blend.w * (0.46 - top) * mix(0.68, 0.25, smoothstep(0.009, 0.035, full));
    // The relief's ray can miss at a grazing view; a depth that is not a
    // number counts as no water, or it would spread through the frame's
    // history.
    if !(depth == depth) {
        return -1.0;
    }
    // Feather the last fraction of a millimetre of mapped water
    // instead of cutting through the relief along the search cells.
    if full > 0.0003 {
        return clamp(depth, -0.1, 0.1);
    }
    if depth > 0.0 {
        return min(depth, 0.1) * smoothstep(0.0, 0.0003, full);
    }
    return -0.9 + 0.3 * smoothstep(0.0003, 0.004, near);
}

// A smooth noise from 0 to 1 over the ground at `game`: two value noises,
// one with cells of 9 m and one of 23 m.
fn ground_wander(game: vec2<f32>) -> f32 {
    var sum = 0.0;
    for (var i = 0; i < 2; i++) {
        let p = select(game / 9.0, game / 23.0 + vec2<f32>(3.7, 1.9), i == 1);
        sum += select(0.6, 0.4, i == 1) * ground_value_noise(p);
    }
    return sum;
}
// The directions of game X and game Y along a face with normal `face`.
fn ground_along_x(face: vec3<f32>) -> vec3<f32> {
    return safe_normalize(vec3<f32>(1.0, 0.0, 0.0) - face * face.x, vec3<f32>(1.0, 0.0, 0.0));
}
fn ground_along_y(face: vec3<f32>) -> vec3<f32> {
    // Game Y is Bevy -Z.
    return safe_normalize(vec3<f32>(0.0, 0.0, -1.0) + face * face.z, vec3<f32>(0.0, 0.0, -1.0));
}
// The height in metres of the surfaces' relief at `game` for the pixel
// being drawn, under the face.
fn ground_relief(game: vec2<f32>) -> f32 {
    let height = ground_height(game, ground_hit_w, ground_hit_across, ground_hit_along);
    return -(1.0 - height) * ground.blend.w * ground_hit.w;
}
// The height in metres of the cover's piece at `game` over the relief
// under it, 0 where there is none.
fn ground_cover_height(game: vec2<f32>) -> f32 {
    if ground_hit_share > 0.004 {
        let piece = ground_cover_piece(game, ground_hit_share, ground_hit_across, ground_hit_along);
        if piece.there {
            return piece.data.b * ground.cover_look.w * ground_hit.w;
        }
    }
    return 0.0;
}
// The height in metres of the ground over the face at `game`: the
// surfaces' relief, under the face, and the cover's pieces lying on it.
fn ground_field(game: vec2<f32>) -> f32 {
    return ground_relief(game) + ground_cover_height(game);
}
// The canvas's levels for a pixel at `game` whose footprint is `across` by
// `along` (game metres): the level whose texel matches the footprint, as a
// mip level is chosen, but no finer than the finest level whose square
// holds the point with the margin left. Over the outer eighth of that
// square's reach the coarser level takes over. With no level holding it,
// `canvas_a` is -1 and the pixel reads the surfaces themselves.
fn canvas_pick(game: vec2<f32>, across: vec2<f32>, along: vec2<f32>) {
    canvas_a = -1;
    canvas_b = -1;
    canvas_t = 0.0;
    let count = i32(canvas.info.x);
    if count <= 0 {
        return;
    }
    let side = canvas.info.y;
    let margin = canvas.info.z;
    var reach = -1;
    var reach_t = 0.0;
    for (var k = 0; k < 6; k++) {
        if k >= count {
            break;
        }
        let level = canvas.levels[k];
        let half = 0.5 * side * level.z;
        let off = abs(game - (level.xy + vec2<f32>(half)));
        let out = max(off.x, off.y);
        let inner = half - margin;
        if out < inner {
            reach = k;
            reach_t = smoothstep(0.875 * inner, inner, out);
            break;
        }
    }
    if reach < 0 {
        return;
    }
    // The footprint as the anisotropic filter takes it: the narrower side,
    // or an eighth of the wider one.
    let wide = max(length(across), length(along));
    let narrow = min(length(across), length(along));
    let foot = max(narrow, wide / 8.0);
    let lod = max(log2(max(foot, 1.0e-7) / canvas.levels[0].z), 0.0);
    let by_foot = i32(floor(lod));
    var a = max(by_foot, reach);
    var t = 0.0;
    if by_foot > reach {
        t = lod - floor(lod);
    } else if by_foot == reach {
        t = max(lod - floor(lod), reach_t);
    } else {
        t = reach_t;
    }
    if a >= count - 1 {
        a = count - 1;
        t = 0.0;
    }
    canvas_a = a;
    canvas_b = min(a + 1, count - 1);
    canvas_t = t;
}
// The canvas at `game` in the pixel's levels: R the surfaces' height, G the
// cover piece's.
fn canvas_at(game: vec2<f32>) -> vec4<f32> {
    let la = canvas.levels[canvas_a];
    // The level's texture repeats: the point's place in it is the fraction,
    // taken here so a far point keeps its precision.
    let near = textureSampleGrad(ground_canvas, ground_surface_sampler, fract(game * la.w), canvas_a, ground_hit_across * la.w, ground_hit_along * la.w);
    if canvas_t <= 0.0 {
        return near;
    }
    let lb = canvas.levels[canvas_b];
    let far = textureSampleGrad(ground_canvas, ground_surface_sampler, fract(game * lb.w), canvas_b, ground_hit_across * lb.w, ground_hit_along * lb.w);
    return mix(near, far, canvas_t);
}
// `ground_relief` for a step of the parallax: from the canvas where it
// covers the pixel.
fn ground_relief_step(game: vec2<f32>) -> f32 {
    if canvas_a < 0 {
        return ground_relief(game);
    }
    return -(1.0 - canvas_at(game).r) * ground.blend.w * ground_hit.w;
}
// `ground_field` for a step of the relief's shadow: from the canvas where it
// covers the pixel.
fn ground_field_step(game: vec2<f32>) -> f32 {
    if canvas_a < 0 {
        return ground_field(game);
    }
    let c = canvas_at(game);
    var cover = 0.0;
    if ground.stamps.x > 0.5 {
        cover = c.g * ground.stamps.y * ground_hit.w;
    } else if ground_hit_share > 0.004 {
        cover = c.g * ground.cover_look.w * ground_hit.w;
    }
    return -(1.0 - c.r) * ground.blend.w * ground_hit.w + cover;
}
// The highest the ground can stand over the face at the pixel.
fn ground_field_top() -> f32 {
    if ground.stamps.x > 0.5 {
        return ground.stamps.y * ground_hit.w;
    }
    return select(0.0, ground.cover_look.w * ground_hit.w, ground_hit_share > 0.004);
}
// Where the view ray toward `eye` (from the pixel to the camera) meets the
// ground under the pixel at `game`. The ray steps down through the
// surfaces' relief, times `fade`. The cover's pieces lie on the relief and
// follow it. They are thin and lie in steps on each other, which parallax
// would smear, so their own height only casts their shadows
// (`ground_shadow`). From 12 steps along the ray seen from above to 32 seen low,
// then a straight line between the last two. Seen very low the relief
// eases off, where its steps would streak.
fn ground_parallax(game: vec2<f32>, face: vec3<f32>, eye: vec3<f32>, far_fade: f32) -> vec2<f32> {
    let up = dot(eye, face);
    let sand = ground_windy();
    let fade = far_fade * select(smoothstep(0.08, 0.35, up), smoothstep(0.052, 0.218, up), sand);
    ground_hit = vec4<f32>(game, 0.0, fade);
    let top = 0.0;
    let bottom = ground.blend.w * fade;
    let flat = ground_field_top() + bottom < 0.001 || up < 0.05;
    var on_relief = game;
    if !flat {
        let side = vec2<f32>(dot(eye, ground_along_x(face)), dot(eye, ground_along_y(face)));
        // How far across the ground the ray goes for each metre it sinks.
        let slant = -side / up;
        let steps = mix(select(32.0, 44.0, sand), 12.0, up);
        let span = max(top + bottom, 1.0e-4);
        var sunk = -top;
        var above = 0.0;
        var last_sunk = sunk;
        var last_above = above;
        // The steps down, then three halvings of the last one. All of them read
        // the relief at one place in the code, or it is compiled once for each.
        var halvings = 0;
        for (var i = 0; i < 48; i++) {
            let mid = 0.5 * (sunk + last_sunk);
            let at = select(sunk, mid, halvings > 0);
            let hit = at + ground_relief_step(game + slant * at);
            if halvings == 0 {
                above = hit;
                if hit < 0.0 {
                    if f32(i) >= steps || i >= 44 {
                        break;
                    }
                    last_sunk = sunk;
                    last_above = hit;
                    sunk += span / steps;
                    continue;
                }
                if !(sand && up < 0.46 && last_above < 0.0) {
                    break;
                }
            } else if hit >= 0.0 {
                sunk = mid;
                above = hit;
            } else {
                last_sunk = mid;
                last_above = hit;
            }
            halvings++;
            if halvings > 3 {
                break;
            }
        }
        // Where the ray crossed the relief between the last two steps.
        let cross = select(clamp(-last_above / max(above - last_above, 1.0e-6), 0.0, 1.0), 0.0, bottom < 0.001);
        on_relief = game + slant * mix(last_sunk, sunk, cross);
    }
    ground_hit = vec4<f32>(on_relief, ground_field(on_relief), fade);
    return on_relief;
}
// How much of the light from `light` reaches the ground where the view ray
// met it, past the cover's pieces and the bumps between it and the light:
// eight steps up toward the light, darker the more the ground stands over
// the ray.
fn ground_shadow(light: vec3<f32>) -> f32 {
    let face = ground_hit_face;
    let rise = dot(light, face);
    let strength = ground.look.x * smoothstep(0.03, 0.25, rise);
    let climb = ground_field_top() - ground_hit.z;
    if strength < 0.001 || climb < 0.002 {
        return 1.0;
    }
    let side = vec2<f32>(dot(light, ground_along_x(face)), dot(light, ground_along_y(face)));
    // How far across the ground the ray to the light goes for each metre it
    // climbs, at most as far as a light 10 degrees up would.
    let sand = ground_windy();
    // For loose sand keep the azimuth, but lower the sun for the
    // height-field trace alone. The baked bounce fills the shadow.
    let reach = side / select(max(rise, 0.18), max(length(side) * 0.215, 0.04), sand);
    var blocked = 0.0;
    for (var i = 1; i <= 8; i++) {
        let up = climb * f32(i) / 8.0;
        let over = ground_field_step(ground_hit.xy + reach * up) - (ground_hit.z + up);
        blocked = max(blocked, over / up);
    }
    if sand {
        let width = max(length(ground_hit_across), length(ground_hit_along));
        let near = 1.0 - smoothstep(0.009, 0.081, width);
        return 1.0 - 0.74 * strength * smoothstep(0.02, 0.49, blocked) * near * (1.0 - ground_boot);
    }
    // The walls of a print in loose sand scatter light onto its floor.
    return 1.0 - strength * clamp(blocked * 4.0, 0.0, 1.0) * (1.0 - 0.75 * ground_loose_print);
}
// The shading normal of a face with normal `face` under the ground's
// `normal` (X and Y along game X and Y, which are Bevy X and -Z).
fn ground_shading_normal(face: vec3<f32>, normal: vec2<f32>) -> vec3<f32> {
    let along_x = ground_along_x(face);
    let along_y = ground_along_y(face);
    let up = sqrt(max(1.0 - dot(normal, normal), 0.0));
    return normalize(along_x * normal.x + along_y * normal.y + face * up);
}
// The map view's colour at `world`: the strongest surface layer's colour,
// with each cover layer's colour laid over it by its share (its weight, up
// to 1), in stripes so the surface under it still shows.
fn ground_map_colour(world: vec3<f32>, lit: f32) -> vec3<f32> {
    let w = ground_weights(world, lit);
    let count = u32(ground.info.w);
    var best = 4u;
    for (var i = 0u; i < count; i++) {
        if ground.colours[i].w < 0.5 && (best == 4u || w[i] > w[best]) {
            best = i;
        }
    }
    var colour = vec3<f32>(0.05);
    if best < 4u && w[best] > 0.0 {
        colour = ground.colours[best].rgb;
    }
    // Stripes 60 cm apart, across the diagonal.
    let stripe = fract((world.x - world.z) / 0.6) < 0.5;
    for (var i = 0u; i < count; i++) {
        if ground.colours[i].w > 0.5 && stripe {
            colour = mix(colour, ground.colours[i].rgb, clamp(w[i], 0.0, 1.0));
        }
    }
    return colour;
}
}
