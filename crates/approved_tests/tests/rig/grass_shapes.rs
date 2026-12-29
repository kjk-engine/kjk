//! The grass's plants (`game::grass_blades`): the relief of a leaf's
//! picture, the fronds and floating leaves of a plant's mesh, the measures
//! its shading reads, the distance from the middle of a path, and the plants
//! Dxun's flora file gives against the rules that were code before it.
//!
//! Moved 2026-12-15 from the unit tests inside the game, awaiting approval.
//! Built only with `--features rig`, as it reads the game's library.

use std::path::{Path, PathBuf};

use asset_odyssey::texture::{Encoding, TextureIr};
use glam::{Vec2, Vec3, Vec4};
use kjk_game::flora::{Flora, NONE, Place};
use kjk_game::grass_blades::{
    FIELD_REACH_M, Fields, SegmentGrid, ShapeVertex, find_fronds, indexed_corners, plant_measures,
    relief, simplified, track_field,
};

#[test]
fn a_round_leaf_bulges_in_its_middle_and_rolls_down_at_its_edges() {
    let size = 64usize;
    let mut rgba = vec![0u8; size * size * 4];
    for y in 0..size {
        for x in 0..size {
            let (dx, dy) = (x as f32 - 32.0, y as f32 - 32.0);
            if dx.hypot(dy) < 20.0 {
                rgba[(y * size + x) * 4..(y * size + x) * 4 + 4].copy_from_slice(&[0, 200, 0, 255]);
            }
        }
    }
    let art = TextureIr {
        width: size as u32,
        height: size as u32,
        encoding: Encoding::Rgba8,
        mips: vec![rgba],
        cube: false,
        frames: 1,
        facts: asset_odyssey::texture::TextureFacts::default(),
        faces: Vec::new(),
        frame_mips: Vec::new(),
    };
    let relief = relief(&art).expect("a leaf has a relief");
    let at = |x: usize, y: usize| {
        let i = (y * size + x) * 4;
        let p = &relief.mips[0][i..i + 4];
        (p[0], i16::from(p[1]) - 128, i16::from(p[2]) - 128)
    };
    let (middle, _, _) = at(32, 32);
    let (edge, right_slope, _) = at(50, 32);
    let (_, _, up_slope) = at(32, 14);
    assert_eq!(middle, 255, "the middle is the highest");
    assert!(edge < 200, "the edge is low: {edge}");
    assert!(
        right_slope < -20,
        "the height falls toward the right edge: {right_slope}"
    );
    assert!(up_slope > 20, "and rises from the bottom edge: {up_slope}");
    assert_eq!(at(2, 2).0, 0, "outside the leaf is flat");
}

/// A plant's triangles share their corners once indexed. A ribbon of 4
/// quads up a frond, drawn as 8 triangles, has 10 points. Its first 6
/// corners stay as they are, for a far flat card, and hold 4 of the points.
/// So it keeps 6 corners and the 6 other points: 12 corners for 24
/// triangle corners. A piece with a far card in front of the same ribbon
/// keeps the card's 6 corners out of its mesh's index, and its mesh's 10
/// points: 16 corners. The index gives back every triangle.
/// (proposed 2026-12-17)
#[test]
fn a_plants_triangles_share_their_corners() {
    let at = |x: f32, z: f32| ShapeVertex {
        place: Vec3::new(x, 0.0, z),
        sway: z,
        uv: Vec2::new(x, z),
        shade: 1.0,
        ground: false,
        top: false,
        normal: Some(Vec3::Y),
        frond: Vec4::new(0.5, z, 0.0, z),
        root: Vec3::ZERO,
        stalk: None,
        far: Vec3::ZERO,
    };
    let mut ribbon = Vec::new();
    for row in 0..4 {
        let (low, high) = (row as f32 * 0.25, (row + 1) as f32 * 0.25);
        let (a, b, c, d) = (at(0.0, low), at(0.1, low), at(0.0, high), at(0.1, high));
        ribbon.extend([a, b, c, b, d, c]);
    }
    // A second, shorter shape: one quad.
    let quad = ribbon[..6].to_vec();
    let (corners, holds) = indexed_corners(vec![ribbon.clone(), quad], false);
    assert_eq!(corners, vec![12, 6]);
    assert!(holds);
    // A piece with a far card first: the card's 6 corners stay as they are
    // and out of the mesh, whose 10 points are its own 10 corners.
    let card: Vec<ShapeVertex> = [0.0, 0.1, 0.2, 0.3, 0.4, 0.5].map(|x| at(x, 2.0)).to_vec();
    let (corners, holds) = indexed_corners(vec![[card, ribbon].concat()], true);
    assert_eq!(corners, vec![16]);
    assert!(holds);
}

/// A tuft's simple form is the same tuft with fewer, wider blades. A tuft of
/// 40 blades keeps 10 of them, and a stem with 8 seeds stays and keeps 3 of
/// the seeds. The simple form hides as much of what is behind it as the full
/// one, and it stands as high above the ground. The full form, changed all
/// the way, is the simple form and nothing more, so no eye sees
/// the change from the one to the other. Every blade still stands on the
/// ground. A plant that is not made of blades has no simple form.
/// (proposed 2026-12-28)
#[test]
fn a_tufts_simple_form_hides_as_much_with_fewer_blades() {
    let at = |place: Vec3, stalk: Option<(Vec3, f32)>, frond: f32| ShapeVertex {
        place,
        sway: place.z,
        uv: Vec2::ZERO,
        shade: 1.0,
        ground: false,
        top: false,
        normal: Some(Vec3::Y),
        frond: Vec4::new(frond, 0.0, 0.0, 0.0),
        root: Vec3::ZERO,
        stalk,
        far: Vec3::ZERO,
    };
    let (mut plant, mut ids) = (Vec::new(), Vec::new());
    let mut points = 0;
    // A blade from `root` to `end` that bows in its middle and faces the
    // way `turn`, as two quads and a tip.
    let mut blade = |root: Vec3, end: Vec3, turn: f32, wide: f32, stalk, frond| {
        let middle = |t: f32| root.lerp(end, t) + Vec3::X * (0.05 * t * (1.0 - t));
        let half = Vec3::new(-turn.sin(), turn.cos(), 0.0) * (0.5 * wide);
        let p = [
            middle(0.0) - half,
            middle(0.0) + half,
            middle(0.4) - half,
            middle(0.4) + half,
            middle(0.7) - half,
            middle(0.7) + half,
            end,
        ];
        for t in [[0, 1, 3], [0, 3, 2], [2, 3, 5], [2, 5, 4], [4, 5, 6]] {
            for k in t {
                plant.push(at(p[k], stalk, frond));
                ids.push(points + k);
            }
        }
        points += 7;
    };
    for k in 0..40 {
        let (turn, reach) = (k as f32 * 2.4, 0.05 + 0.005 * k as f32);
        let way = Vec3::new(turn.cos(), turn.sin(), 0.0) * reach;
        let up = Vec3::Z * (0.6 + 0.01 * (k * 7 % 40) as f32);
        blade(way, 2.0 * way + up, turn, 0.01, None, k as f32);
    }
    blade(Vec3::ZERO, Vec3::Z, 0.0, 0.004, None, 100.0);
    for k in 0..8 {
        let from = Vec3::Z * (0.7 + 0.03 * k as f32);
        let end = from + Vec3::new(0.03, 0.0, 0.04);
        blade(from, end, k as f32, 0.006, Some((from, 0.8)), 100.0);
    }
    let area = |p: [Vec3; 3]| 0.5 * (p[1] - p[0]).cross(p[2] - p[0]).length();
    let raised = |p: [Vec3; 3]| area(p) * (p[0].z + p[1].z + p[2].z) / 3.0;
    let full_raised: f32 = plant
        .as_chunks::<3>()
        .0
        .iter()
        .map(|t| raised(t.map(|v| v.place)))
        .sum();
    let full: f32 = plant
        .as_chunks::<3>()
        .0
        .iter()
        .map(|t| area(t.map(|v| v.place)))
        .sum();
    let (changed, simple) = simplified(plant.clone(), &ids).expect("a tuft of blades has one");
    let placed = |v: &ShapeVertex| v.place + v.far;
    let kept: f32 = simple
        .iter()
        .map(|t| area(t.map(|c| placed(&changed[c]))))
        .sum();
    let kept_raised: f32 = simple
        .iter()
        .map(|t| raised(t.map(|c| placed(&changed[c]))))
        .sum();
    let (high, was_high) = (kept_raised / kept, full_raised / full);
    assert!(
        (high / was_high - 1.0).abs() < 0.05,
        "its cover stands {high} high, the full form's {was_high}"
    );
    let whole: f32 = changed
        .as_chunks::<3>()
        .0
        .iter()
        .map(|t| area([placed(&t[0]), placed(&t[1]), placed(&t[2])]))
        .sum();
    // What each form hides, seen from 20 degrees above the ground, as squares
    // of a grid. A few wide blades look very different from side to side, and
    // each plant of a field stands at its own turn, so all sides count.
    let hides = |triangles: &[[Vec3; 3]]| {
        let mut hidden = 0;
        for side in 0..24 {
            let turn = side as f32 * std::f32::consts::TAU / 24.0;
            let mut grid = vec![false; 400 * 400];
            let right = Vec3::new(turn.cos(), turn.sin(), 0.0);
            let back = Vec3::new(-turn.sin(), turn.cos(), 0.0);
            let seen = |p: Vec3| {
                let up = p.z * 0.94 + p.dot(back) * 0.34;
                Vec2::new(p.dot(right), up) * 180.0 + Vec2::splat(110.0)
            };
            for t in triangles {
                let t = t.map(seen);
                let low = t[0].min(t[1]).min(t[2]).floor();
                let high = t[0].max(t[1]).max(t[2]).ceil();
                for y in low.y as usize..=high.y as usize {
                    for x in low.x as usize..=high.x as usize {
                        let at = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                        let side = |k: usize| (t[(k + 1) % 3] - t[k]).perp_dot(at - t[k]);
                        let sides = [side(0), side(1), side(2)];
                        if sides.iter().all(|s| *s >= 0.0) || sides.iter().all(|s| *s <= 0.0) {
                            grid[y * 400 + x] = true;
                        }
                    }
                }
            }
            hidden += grid.iter().filter(|full| **full).count();
        }
        hidden as f32
    };
    let full_hides = hides(
        &plant
            .as_chunks::<3>()
            .0
            .iter()
            .map(|t| t.map(|v| v.place))
            .collect::<Vec<_>>(),
    );
    let kept_hides = hides(
        &simple
            .iter()
            .map(|t| t.map(|c| placed(&changed[c])))
            .collect::<Vec<_>>(),
    );
    assert!(
        (kept_hides / full_hides - 1.0).abs() < 0.05,
        "it hides {kept_hides} squares, the full form {full_hides}"
    );
    assert!(
        (whole / kept - 1.0).abs() < 0.01,
        "the changed plant covers {whole}, its simple form {kept}"
    );
    assert!(
        simple.len() * 5 < plant.len() / 3,
        "{} triangles of {}",
        simple.len(),
        plant.len() / 3
    );
    let tips = simple.iter().filter(|t| ids[t[2]] % 7 == 6).count();
    assert_eq!(tips, 10 + 1 + 3, "blades, the stem and its seeds");
    for (v, id) in changed.iter().zip(&ids) {
        if id % 7 < 2 && v.place.z == 0.0 {
            assert!(placed(v).z.abs() < 1e-6, "a blade left the ground");
        }
    }
    // A fan of three triangles about one point is no blade.
    let fan: Vec<ShapeVertex> = [0, 1, 2, 0, 2, 3, 0, 3, 4]
        .map(|k| at(Vec3::new(k as f32, (k * k) as f32, 1.0), None, 0.0))
        .to_vec();
    assert!(simplified(fan, &[0, 1, 2, 0, 2, 3, 0, 3, 4]).is_none());
}

#[test]
fn each_frond_is_found_and_a_floating_leaf_joins_its_stem() {
    let at = |x: f32, y: f32, z: f32| ShapeVertex {
        place: Vec3::new(x, y, z),
        sway: z,
        uv: Vec2::ZERO,
        shade: 1.0,
        ground: false,
        top: false,
        normal: Some(Vec3::Z),
        frond: Vec4::ZERO,
        root: Vec3::ZERO,
        stalk: None,
        far: Vec3::ZERO,
    };
    // Two thin fronds from the ground, as strips of two triangles, and
    // a leaf that floats just past the second frond's tip.
    let strip = |dx: f32, dy: f32, from: f32, to: f32| {
        let (a, b) = (
            at(dx * from, dy * from, from),
            at(dx * from + 0.02, dy * from, from),
        );
        let (c, d) = (at(dx * to, dy * to, to), at(dx * to + 0.02, dy * to, to));
        [a, b, c, b, d, c]
    };
    let mut plant: Vec<ShapeVertex> = Vec::new();
    plant.extend(strip(0.5, 0.0, 0.0, 1.0));
    plant.extend(strip(-0.5, 0.0, 0.0, 0.6));
    plant.extend(strip(-0.5, 0.0, 0.62, 0.9));
    // Each strip numbers its own points, as an OBJ file does: the two
    // fronds touch at the root but share no point.
    let ids: Vec<usize> = plant
        .iter()
        .enumerate()
        .map(|(c, v)| {
            let strip = c / 6;
            let at = (v.place * 1000.0).round();
            strip * 1_000_000 + (at.x as i64 + 500) as usize * 1000 + at.z as usize
        })
        .collect();
    find_fronds(&mut plant, &ids);
    let first = plant[0].frond;
    let second = plant[6].frond;
    let leaf = plant[12].frond;
    assert_ne!(first.x, second.x, "two fronds, two numbers");
    assert_eq!(
        second.x, leaf.x,
        "the floating leaf joins the frond under it"
    );
    assert!(plant[..6].iter().all(|v| v.frond.x == first.x));
    assert!(
        first.y < 0.01 && plant[2].frond.y > 0.95,
        "root 0, tip near 1: {first:?}"
    );
    assert!(
        plant[..6].iter().all(|v| v.root == Vec3::ZERO),
        "the root is the lowest point"
    );
    let stem_tip = plant[6..12]
        .iter()
        .map(|v| v.frond.y)
        .fold(0.0f32, f32::max);
    let stalk = plant[12].stalk.expect("the leaf hangs from its stem");
    assert_eq!(
        stalk.0,
        Vec3::new(-0.3, 0.0, 0.6),
        "it hangs from the stem's tip"
    );
    assert_eq!(
        stalk.1, stem_tip,
        "which takes the stem tip's share of the turn"
    );
    assert!(
        plant[12..]
            .iter()
            .all(|v| v.stalk == Some(stalk) && v.frond.y == 1.0)
    );
    assert!(plant[..12].iter().all(|v| v.stalk.is_none()));
    assert!(leaf.w > 0.6, "the leaf is far along its frond: {leaf:?}");
    assert!(first.z < 0.01, "the root does not flutter: {first:?}");
}

#[test]
fn a_plant_is_dark_at_its_middle_base_and_lit_at_its_top_and_tips() {
    let at = |x: f32, z: f32| ShapeVertex {
        place: Vec3::new(x, 0.0, z),
        sway: z,
        uv: Vec2::ZERO,
        shade: 1.0,
        ground: false,
        top: false,
        normal: None,
        frond: Vec4::ZERO,
        root: Vec3::ZERO,
        stalk: None,
        far: Vec3::ZERO,
    };
    let mut ground = at(0.3, 0.0);
    ground.ground = true;
    let plant = [
        at(0.0, 0.0),
        at(0.0, 1.0),
        at(0.5, 0.3),
        at(-0.25, 0.5),
        ground,
    ];
    let m = plant_measures(&plant);
    assert!(
        m[0].up < 0.01 && m[0].reach < 0.01 && m[0].tip < 0.01,
        "{:?}",
        m[0]
    );
    assert!(m[1].up > 0.99 && m[1].out.z > 0.99, "{:?}", m[1]);
    assert!(m[2].reach > 0.99 && m[2].tip > 0.99, "{:?}", m[2]);
    assert!(
        (m[3].up - 0.5).abs() < 0.01 && (m[3].reach - 0.5).abs() < 0.01,
        "{:?}",
        m[3]
    );
    assert!(m[3].out.x < 0.0, "{:?}", m[3]);
    assert!(m[0].out.z < 0.0, "the base faces down: {:?}", m[0]);
    assert_eq!((m[4].up, m[4].reach), (1.0, 1.0));
}

#[test]
fn track_is_the_distance_from_the_middle_of_a_path() {
    // A bare path 4 m wide along x, between two edges of grass.
    let (mut edges, mut bare) = (SegmentGrid::default(), SegmentGrid::default());
    let corner = |x: f32, y: f32| Vec2::new(x, y);
    bare.add_triangle([corner(0.0, 0.0), corner(20.0, 0.0), corner(20.0, 4.0)]);
    bare.add_triangle([corner(0.0, 0.0), corner(20.0, 4.0), corner(0.0, 4.0)]);
    edges.add(corner(0.0, 0.0), corner(20.0, 0.0));
    edges.add(corner(0.0, 4.0), corner(20.0, 4.0));
    let points = [corner(10.1, 2.1), corner(10.1, 0.6), corner(10.1, -1.0)];
    let field = track_field(&points, &edges, &bare);
    assert!(field.at(points[0]) < 0.3, "{}", field.at(points[0]));
    assert!(
        (field.at(points[1]) - 1.0).abs() < 0.3,
        "{}",
        field.at(points[1])
    );
    assert_eq!(field.at(points[2]), FIELD_REACH_M);
}

/// The rules of Dxun's plants as they were written in code before the
/// flora files (commit 400675a92), to check that Dxun's file gives the
/// same plants.
#[allow(dead_code)]
mod before_the_file {
    use super::Fields;
    use glam::Vec2;
    const FIELD_REACH_M: f32 = 12.0;
    /// The kinds of plant of a flora sheet, by cell (bottom row first). The
    /// base layer draws `BASE`, `BASE_B` and `TRAMPLED`; the medium layer the
    /// rest.
    pub mod kind {
        /// Short jungle grass, the even base under everything.
        pub const BASE: u8 = 0;
        /// Tall grass with seed heads, in the open.
        pub const TALL: u8 = 1;
        /// Ferns, in shade, by water and by rocks.
        pub const FERN: u8 = 2;
        /// Broad leaves, in deep shade by water and rocks.
        pub const BROAD: u8 = 3;
        /// Low plants with flowers, in sunny clearings.
        pub const FLOWERS: u8 = 4;
        /// A leafy weed (nettle), along rocks and walls.
        pub const WEED: u8 = 5;
        /// Short trampled grass and straw, along paths.
        pub const TRAMPLED: u8 = 6;
        /// A second short jungle grass, so the base does not repeat.
        pub const BASE_B: u8 = 7;
        /// Purple broad leaves, Onderon's glimmering broadleaf, in shade.
        pub const PURPLE: u8 = 8;
        /// The base layer's carpet seen from above, on the cards that lie on
        /// the ground under its tufts.
        pub const CARPET: u8 = 9;
        /// Reeds and cattails, at the water's edge.
        pub const REEDS: u8 = 10;
        /// Pastel blue ferns, in shade.
        pub const BLUE_FERN: u8 = 11;
        /// Pastel lilac bushes, in half shade and by rocks.
        pub const LILAC: u8 = 12;
        /// Broad-leaved bank plants (anthurium), on wet ground behind the
        /// reeds.
        pub const BANK: u8 = 13;
        /// A medium layer tuft that grows nothing.
        pub const NONE: u8 = 255;
        /// The kinds whose own colour is kept: the area's colour only sets
        /// their brightness.
        pub const COLOURED: [u8; 3] = [PURPLE, BLUE_FERN, LILAC];
    }

    /// A smooth noise from 0 to 1 over the ground, `scale_m` metres to a wave.
    fn drift(p: Vec2, scale_m: f32, seed: u32) -> f32 {
        let q = p / scale_m;
        let (i, f) = (q.floor(), q - q.floor());
        let corner = |x: f32, y: f32| {
            let h = ((x as i32 as u32).wrapping_mul(0x8da6_b343)
                ^ (y as i32 as u32).wrapping_mul(0xd816_3841)
                ^ seed.wrapping_mul(0xcb1a_b31f))
            .wrapping_mul(0x9e37_79b9);
            (h >> 8) as f32 / (1u32 << 24) as f32
        };
        let s = f * f * (Vec2::splat(3.0) - 2.0 * f);
        let (a, b) = (corner(i.x, i.y), corner(i.x + 1.0, i.y));
        let (c, d) = (corner(i.x, i.y + 1.0), corner(i.x + 1.0, i.y + 1.0));
        let top = a + (b - a) * s.x;
        let bottom = c + (d - c) * s.x;
        top + (bottom - top) * s.y
    }

    fn smooth(edge0: f32, edge1: f32, x: f32) -> f32 {
        let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }

    /// A number from 0 to 1 that stays with the point `p`.
    fn point_dice(p: [f32; 3], salt: u32) -> f32 {
        let h = (p[0].to_bits() ^ p[1].to_bits().rotate_left(13) ^ salt)
            .wrapping_mul(0x85eb_ca6b)
            .rotate_left(7)
            .wrapping_mul(0xc2b2_ae35);
        (h >> 8) as f32 / (1u32 << 24) as f32
    }

    /// The plant of each tuft at `points` (game space), from its `fields` and
    /// its `light` (0 the darkest ground of the area, 1 the brightest). The
    /// tufts before `medium_from` are the base layer's: short grass, trampled
    /// grass on paths. The rest are the medium layer's: each grows the plant
    /// whose group covers its point, or nothing (`kind::NONE`). A group is
    /// where a smooth noise about a dozen metres across passes a threshold on
    /// ground that suits its plant; its middle is solid and its edge about
    /// two metres wide.
    pub fn kinds(
        points: &[[f32; 3]],
        fields: &[Fields],
        light: &[f32],
        medium_from: usize,
    ) -> Vec<u8> {
        use kind::*;
        points
            .iter()
            .enumerate()
            .map(|(index, point)| {
                let at = Vec2::new(point[0], point[1]);
                let f = fields.get(index).copied().unwrap_or(Fields {
                    water: FIELD_REACH_M,
                    obstacle: FIELD_REACH_M,
                    path: FIELD_REACH_M,
                    up: 1.0,
                    walk: 0.0,
                    gate: FIELD_REACH_M,
                    track: FIELD_REACH_M,
                    across: 1.0,
                    trunk: FIELD_REACH_M,
                    submerged: false,
                    over_walk: true,
                });
                if f.submerged {
                    return NONE;
                }
                let pathy = 1.0 - smooth(0.4, 2.2, f.path);
                if index < medium_from {
                    if point_dice(*point, 1) < pathy {
                        return TRAMPLED;
                    }
                    return if drift(at, 14.0, 4) > 0.5 {
                        BASE_B
                    } else {
                        BASE
                    };
                }
                let lit = light.get(index).copied().unwrap_or(0.5);
                let shade = 1.0 - smooth(0.2, 0.5, lit);
                let wet = 1.0 - smooth(1.5, 6.0, f.water);
                let rocky = 1.0 - smooth(0.8, 4.0, f.obstacle);
                let steep = smooth(0.92, 0.7, f.up);
                let sunny = (1.0 - shade) * (1.0 - 0.6 * wet);
                let group = |seed: u32, scale: f32, share: f32| {
                    let edge = 1.0 - share;
                    smooth(edge - 0.06, edge + 0.06, drift(at, scale, seed))
                };
                // The shore: reeds right at the water, bank plants behind them.
                let shore = 1.0 - smooth(1.5, 4.5, f.water);
                let bank = (1.0 - smooth(3.5, 8.0, f.water)) * (1.0 - shore);
                let mut w = [0.0f32; 14];
                // Reeds grow in clumps with gaps, so the water shows between them.
                w[REEDS as usize] = shore * group(9, 5.0, 0.45);
                w[BANK as usize] = bank * group(10, 9.0, 0.4);
                // In some zones about 20 metres across, the ferns' groups turn
                // pastel blue and the broad leaves' and the weed's lilac, so
                // the colours stand as whole groups.
                let blue_zone = smooth(0.5, 0.6, drift(at, 20.0, 13));
                let lilac_zone = smooth(0.5, 0.6, drift(at, 20.0, 14));
                w[FERN as usize] = (0.7 * wet)
                    .max(0.9 * shade)
                    .max(0.8 * rocky)
                    .max(0.7 * steep)
                    * group(2, 12.0, 0.5);
                w[BROAD as usize] = shade * wet.max(rocky) * group(5, 11.0, 0.5);
                w[PURPLE as usize] = shade * group(3, 13.0, 0.25);
                w[WEED as usize] = rocky * (1.0 - 0.5 * shade) * group(7, 10.0, 0.4);
                w[TALL as usize] = sunny * (1.0 - rocky) * group(1, 14.0, 0.35);
                w[BLUE_FERN as usize] = w[FERN as usize] * blue_zone;
                w[FERN as usize] *= 1.0 - blue_zone;
                w[LILAC as usize] = w[BROAD as usize].max(w[WEED as usize]) * lilac_zone;
                w[BROAD as usize] *= 1.0 - lilac_zone;
                w[WEED as usize] *= 1.0 - lilac_zone;
                w[FLOWERS as usize] = sunny * group(6, 11.0, 0.3);
                let present = w.iter().copied().fold(0.0, f32::max) * (1.0 - pathy);
                if point_dice(*point, 2) >= present {
                    return NONE;
                }
                // Where two groups meet, the stronger takes most of the tufts.
                let total: f32 = w.iter().map(|x| x.powi(4)).sum();
                let mut pick = point_dice(*point, 3) * total;
                for (k, weight) in w.iter().enumerate() {
                    let weight = weight.powi(4);
                    if weight > 0.0 && pick < weight {
                        return k as u8;
                    }
                    pick -= weight;
                }
                NONE
            })
            .collect()
    }
}

/// Dxun's flora file (`kjk-support/dxun-grass/remaster/flora/401dxn.toml`)
/// as it was written from the rules above.
const DXUN: &str = include_str!("data/flora-dxun.toml");

#[test]
fn dxun_file_gives_the_plants_the_code_gave() {
    let flora = Flora::parse(
        Path::new("/r"),
        PathBuf::from("/r/flora/test.toml"),
        DXUN,
        2.0,
    )
    .unwrap();
    let mut seed = 0x1234_5678u32;
    let mut unit = || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        (seed >> 8) as f32 / (1u32 << 24) as f32
    };
    let (mut points, mut fields, mut lights) = (Vec::new(), Vec::new(), Vec::new());
    for _ in 0..40_000 {
        points.push([unit() * 200.0 - 100.0, unit() * 200.0 - 100.0, unit() * 5.0]);
        fields.push(Fields {
            water: unit() * 12.0,
            obstacle: unit() * 12.0,
            path: unit() * 4.0,
            up: 0.6 + unit() * 0.4,
            walk: 0.0,
            gate: 12.0,
            track: 12.0,
            across: 1.0,
            trunk: 12.0,
            submerged: unit() < 0.02,
            over_walk: true,
        });
        lights.push(unit());
    }
    let half = points.len() / 2;
    let old = before_the_file::kinds(&points, &fields, &lights, half);
    let mut differ = 0;
    for i in 0..points.len() {
        let layer = &flora.layers[usize::from(i >= half)];
        let f = fields[i];
        let chosen = layer.choose(&Place {
            measures: [
                f.water, f.obstacle, f.path, f.up, lights[i], f.walk, f.gate, f.track, f.across,
                f.trunk,
            ],
            at: points[i],
            covered: 0.0,
            green: 0.0,
            barred: f.submerged,
        });
        let cell = flora
            .kinds
            .get(usize::from(chosen))
            .map_or(NONE, |k| k.cell as u8);
        differ += usize::from(cell != old[i]);
    }
    assert_eq!(differ, 0, "{differ} of {} tufts differ", points.len());
}
