//! The tree background: impostor trees (`impostor`) placed in a band beyond
//! an area's playable space.
//!
//! An area's background file is `background/<area>.toml` in a mod folder.
//! Without it, kjk draws KOTOR's tree strips as before. KOTOR marks the edge
//! of the world with strips of upright quads painted with trees, such as
//! `dxn_treeline_c` in `402dxn`. The file names those strips by node name
//! patterns. The band runs along them, from the strip outward, away from the
//! side the strip faces, and the strips themselves are hidden.
//!
//! The file sets how deep the band reaches, how far apart its trees stand,
//! the mix of impostor kinds, and their sizes and turns. The trees are
//! placed from a seed, so a band is the same every time the area loads.

use std::path::{Path, PathBuf};

use bevy::math::{Vec2, Vec3};
use serde::Deserialize;

/// The background file's folder in a mod folder.
pub const FOLDER: &str = "background";

/// One kind of tree of a band.
#[derive(Clone, Debug, PartialEq)]
pub struct BandKind {
    /// The impostor kind (`impostors/<kind>.toml`), in lower case.
    pub kind: String,
    /// How often it is picked, against the other kinds' shares.
    pub share: f32,
    /// The smallest and largest scale of its trees.
    pub scale: [f32; 2],
}

/// One row of a band: how far out from the strip it reaches, how far apart
/// its trees stand, and where their pivots stand.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Row {
    pub depth_m: [f32; 2],
    pub spacing_m: f32,
    /// The pivots' height from the strip's top edge (negative below it), or,
    /// with `from_foot`, how far under the strip's foot they stand.
    pub foot_m: f32,
    pub from_foot: bool,
}

/// An area's background file.
#[derive(Clone, Debug, PartialEq)]
pub struct Band {
    /// Node name patterns of KOTOR's strips that mark the band's edge.
    pub strips: Vec<String>,
    /// How far from the strip (metres, outward) the band starts and ends.
    pub depth_m: [f32; 2],
    /// The mean distance between two trees (metres).
    pub spacing_m: f32,
    /// Where a tree's pivot stands, in metres from the strip's top edge
    /// (negative below it). KOTOR's strips stand in front of the rock that
    /// closes the playable space, and the rock rises about as high as the
    /// strip's top, so a tree beyond it shows its crown above that line.
    pub foot_m: f32,
    /// Whether the band's trees cast shadows into the area.
    pub shadows: bool,
    /// The band's own fog: where it starts and where it is whole (metres
    /// from the camera), and the most of the fog's colour a tree takes.
    /// Without them the band takes the area's fog whole. The far layers of
    /// the dream show through the fog only when it thins or stops short.
    pub fog_m: Option<[f32; 2]>,
    pub fog_most: f32,
    /// How far (metres, across the ground) a tree's pivot stays from any
    /// walkable floor, so no tree stands in the playable space, nor in the
    /// next canyon's.
    pub clear_m: f32,
    /// Whether the strips are hidden (they are, unless a test asks to see
    /// them with the band).
    pub hide_strips: bool,
    pub seed: u64,
    /// What the trees' colour is multiplied by.
    pub light: [f32; 3],
    /// How much the sun's direction shades the trees, from 0 (flat) to 1.
    pub shade: f32,
    /// How far (metres) the top of a 20 m tree leans in a full gust, and
    /// how much each tree's own sway adds to it.
    pub lean_m: f32,
    pub kinds: Vec<BandKind>,
    /// The band's rows. A file without `[[rows]]` has one, from its
    /// `depth_m`, `spacing_m` and `foot_m`.
    pub rows: Vec<Row>,
    /// Single trees, each a kind and a place (game space, its pivot) and a
    /// turn (degrees) and a scale, for tests and for trees placed by hand.
    pub trees: Vec<OneTree>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OneTree {
    pub kind: String,
    pub at: [f32; 3],
    pub turn_deg: f32,
    pub scale: f32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BandToml {
    #[serde(default)]
    strips: Vec<String>,
    depth_m: Option<[f32; 2]>,
    spacing_m: Option<f32>,
    foot_m: Option<f32>,
    shadows: Option<bool>,
    clear_m: Option<f32>,
    fog_m: Option<[f32; 2]>,
    fog_most: Option<f32>,
    hide_strips: Option<bool>,
    seed: Option<u64>,
    light: Option<[f32; 3]>,
    shade: Option<f32>,
    lean_m: Option<f32>,
    #[serde(default)]
    kinds: Vec<KindToml>,
    #[serde(default)]
    trees: Vec<TreeToml>,
    #[serde(default)]
    rows: Vec<RowToml>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RowToml {
    depth_m: [f32; 2],
    spacing_m: f32,
    foot_m: Option<f32>,
    sink_m: Option<f32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct KindToml {
    kind: String,
    share: Option<f32>,
    scale: Option<[f32; 2]>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TreeToml {
    kind: String,
    at: [f32; 3],
    turn_deg: Option<f32>,
    scale: Option<f32>,
}

impl Band {
    pub fn parse(text: &str) -> Result<Band, String> {
        let file: BandToml = toml::from_str(text).map_err(|e| e.message().to_string())?;
        let depth_m = file.depth_m.unwrap_or([0.0, 35.0]);
        if depth_m[0].is_nan() || depth_m[1].is_nan() || depth_m[0] > depth_m[1] {
            return Err(format!("`depth_m` {depth_m:?} must go from near to far"));
        }
        let spacing_m = file.spacing_m.unwrap_or(5.0);
        if spacing_m.is_nan() || spacing_m < 1.0 {
            return Err(format!(
                "`spacing_m` is {spacing_m}, and must be at least 1"
            ));
        }
        let kinds = file
            .kinds
            .into_iter()
            .map(|k| BandKind {
                kind: k.kind.to_ascii_lowercase(),
                share: k.share.unwrap_or(1.0).max(0.0),
                scale: k.scale.unwrap_or([1.0, 1.0]),
            })
            .collect::<Vec<_>>();
        if !file.strips.is_empty() && kinds.is_empty() {
            return Err("a band along strips needs at least one entry in `kinds`".into());
        }
        let mut rows = Vec::new();
        for row in &file.rows {
            let [near, far] = row.depth_m;
            if near.is_nan()
                || far.is_nan()
                || near > far
                || row.spacing_m.is_nan()
                || row.spacing_m < 1.0
            {
                return Err(format!(
                    "a row's `depth_m` {:?} must go from near to far, and its `spacing_m` {} be at least 1",
                    row.depth_m, row.spacing_m
                ));
            }
            rows.push(Row {
                depth_m: row.depth_m,
                spacing_m: row.spacing_m,
                foot_m: row.sink_m.or(row.foot_m).unwrap_or(-8.0),
                from_foot: row.sink_m.is_some(),
            });
        }
        if rows.is_empty() {
            rows.push(Row {
                depth_m,
                spacing_m,
                foot_m: file.foot_m.unwrap_or(-8.0),
                from_foot: false,
            });
        }
        Ok(Band {
            rows,
            strips: file.strips,
            depth_m,
            spacing_m,
            foot_m: file.foot_m.unwrap_or(-8.0),
            shadows: file.shadows.unwrap_or(false),
            clear_m: file.clear_m.unwrap_or(0.75).max(0.0),
            fog_m: file.fog_m,
            fog_most: file.fog_most.unwrap_or(1.0).clamp(0.0, 1.0),
            hide_strips: file.hide_strips.unwrap_or(true),
            seed: file.seed.unwrap_or(1),
            light: file.light.unwrap_or([1.0; 3]),
            shade: file.shade.unwrap_or(0.5).clamp(0.0, 1.0),
            lean_m: file.lean_m.unwrap_or(0.0).max(0.0),
            kinds,
            trees: file
                .trees
                .into_iter()
                .map(|t| OneTree {
                    kind: t.kind.to_ascii_lowercase(),
                    at: t.at,
                    turn_deg: t.turn_deg.unwrap_or(0.0),
                    scale: t.scale.unwrap_or(1.0),
                })
                .collect(),
        })
    }

    /// Every kind the band draws, each once, in the file's order.
    pub fn kind_names(&self) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        for name in self
            .kinds
            .iter()
            .map(|k| &k.kind)
            .chain(self.trees.iter().map(|t| &t.kind))
        {
            if !names.contains(name) {
                names.push(name.clone());
            }
        }
        names
    }

    /// Whether a room mesh of node `node` is one of the band's strips.
    pub fn is_strip(&self, node: &str) -> bool {
        self.strips
            .iter()
            .any(|p| crate::hanging::glob_match(p, node))
    }
}

pub fn file_in(root: &Path, area: &str) -> PathBuf {
    root.join(FOLDER)
        .join(format!("{}.toml", area.to_ascii_lowercase()))
}

/// The background file of `area` in the latest of `mods` that has one, with
/// the mod folder that holds it.
pub fn find<'a>(
    mods: impl DoubleEndedIterator<Item = &'a Path>,
    area: &str,
) -> Option<Result<(PathBuf, Band), String>> {
    for root in mods.rev() {
        let file = file_in(root, area);
        let Ok(text) = std::fs::read_to_string(&file) else {
            continue;
        };
        return Some(
            Band::parse(&text)
                .map(|band| (root.to_path_buf(), band))
                .map_err(|why| format!("{}: {why}", file.display())),
        );
    }
    None
}

/// The patterns of the strips that `area_data`'s background file hides,
/// or none without a file. A file that does not read hides nothing; the
/// background says why when it loads.
pub fn strip_patterns(area_data: &crate::area_data::AreaData) -> Vec<String> {
    let mods: Vec<&Path> = area_data.mod_dirs().collect();
    match find(mods.into_iter(), area_data.area()) {
        Some(Ok((_, band))) if band.hide_strips => band.strips,
        _ => Vec::new(),
    }
}

/// One tree of a band.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tree {
    /// Its index in `Band::kind_names`.
    pub kind: usize,
    /// Its pivot (game space).
    pub at: Vec3,
    /// Its turn about Z (radians).
    pub turn: f32,
    pub scale: f32,
    /// The room it belongs to (`LoadedScene::rooms`), or none for a tree
    /// placed by hand, which shows with every room.
    pub room: Option<usize>,
    /// A number from 0 to 1 of its own, for its sway.
    pub dice: f32,
}

/// A strip: its room and its triangles (game space).
pub struct Strip {
    pub room: usize,
    pub triangles: Vec<[Vec3; 3]>,
}

/// A small, fixed random number source (SplitMix64).
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        (z >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// The walkable triangles (across the ground), by the squares of a grid
/// they reach, for the test of a tree's place.
struct Clear {
    side: f32,
    margin: f32,
    cells: std::collections::HashMap<(i32, i32), Vec<[Vec2; 3]>>,
}

impl Clear {
    fn of(floor: &[[Vec3; 3]], margin: f32) -> Clear {
        let side = 4.0;
        let mut cells: std::collections::HashMap<(i32, i32), Vec<[Vec2; 3]>> = Default::default();
        for tri in floor {
            let flat = tri.map(|p| Vec2::new(p.x, p.y));
            let low = flat[0].min(flat[1]).min(flat[2]) - Vec2::splat(margin);
            let high = flat[0].max(flat[1]).max(flat[2]) + Vec2::splat(margin);
            for x in (low.x / side).floor() as i32..=(high.x / side).floor() as i32 {
                for y in (low.y / side).floor() as i32..=(high.y / side).floor() as i32 {
                    cells.entry((x, y)).or_default().push(flat);
                }
            }
        }
        Clear {
            side,
            margin,
            cells,
        }
    }

    /// Whether `at` lies over no walkable triangle, nor within the margin
    /// of one.
    fn is_clear(&self, at: Vec2) -> bool {
        let cell = (
            (at.x / self.side).floor() as i32,
            (at.y / self.side).floor() as i32,
        );
        let Some(tris) = self.cells.get(&cell) else {
            return true;
        };
        !tris
            .iter()
            .any(|t| distance_to_triangle(at, t) <= self.margin)
    }
}

/// How far `p` is from the triangle `t` (0 inside it).
fn distance_to_triangle(p: Vec2, t: &[Vec2; 3]) -> f32 {
    let side = |a: Vec2, b: Vec2| (b - a).perp_dot(p - a);
    let (d0, d1, d2) = (side(t[0], t[1]), side(t[1], t[2]), side(t[2], t[0]));
    let inside = (d0 >= 0.0 && d1 >= 0.0 && d2 >= 0.0) || (d0 <= 0.0 && d1 <= 0.0 && d2 <= 0.0);
    if inside {
        return 0.0;
    }
    let to_edge = |a: Vec2, b: Vec2| {
        let ab = b - a;
        let t = ((p - a).dot(ab) / ab.length_squared().max(1e-9)).clamp(0.0, 1.0);
        p.distance(a + ab * t)
    };
    to_edge(t[0], t[1])
        .min(to_edge(t[1], t[2]))
        .min(to_edge(t[2], t[0]))
}

/// The band's trees along `strips`, kept `Band::clear_m` from the
/// walkable triangles `floor` (game space), and the trees the file places
/// by hand.
pub fn place(band: &Band, strips: &[Strip], floor: &[[Vec3; 3]]) -> Vec<Tree> {
    let clear = Clear::of(floor, band.clear_m);
    let names = band.kind_names();
    let mut trees = Vec::new();
    for one in &band.trees {
        if let Some(kind) = names.iter().position(|n| *n == one.kind) {
            trees.push(Tree {
                kind,
                at: Vec3::from_array(one.at),
                turn: one.turn_deg.to_radians(),
                scale: one.scale,
                room: None,
                dice: 0.5,
            });
        }
    }
    let total: f32 = band.kinds.iter().map(|k| k.share).sum();
    if total <= 0.0 {
        return trees;
    }
    let mut dice = Dice(band.seed);
    for strip in strips {
        for tri in &strip.triangles {
            // A strip is upright quads, each two triangles. Each triangle
            // gives its share of the strip's length: its lowest edge.
            let normal = (tri[1] - tri[0]).cross(tri[2] - tri[0]);
            let flat = Vec2::new(normal.x, normal.y);
            if flat.length() < 1e-6 || normal.z.abs() > flat.length() {
                continue;
            }
            let facing = flat.normalize();
            let outward = -facing;
            let mut corners = *tri;
            corners.sort_by(|a, b| a.z.total_cmp(&b.z));
            let (a, b) = (corners[0], corners[1]);
            let top = corners[2].z;
            // Of a quad's two triangles, only the one with two corners at
            // the foot gives the strip's length; the other would count it
            // again along its slanted edge.
            // The other's two lowest corners are a foot corner and a top
            // corner, so they lie most of the strip's height apart, while a
            // foot that follows a slope rises little over one quad.
            if b.z - a.z > 0.5 * (top - a.z) {
                continue;
            }
            let edge = Vec2::new(b.x - a.x, b.y - a.y);
            let length = edge.length();
            if length < 0.1 {
                continue;
            }
            let along = edge / length;
            for spec in &band.rows {
                let spacing = spec.spacing_m;
                let foot = if spec.from_foot {
                    a.z.min(b.z) - spec.foot_m
                } else {
                    top + spec.foot_m
                };
                let rows = ((spec.depth_m[1] - spec.depth_m[0]) / spacing)
                    .ceil()
                    .max(1.0) as usize;
                let per_row = (length / spacing).max(0.0);
                for row in 0..rows {
                    let count =
                        per_row.floor() as usize + usize::from(dice.next() < per_row.fract());
                    for _ in 0..count {
                        let t = dice.next() * length;
                        let depth = spec.depth_m[0] + (row as f32 + dice.next()) * spacing
                            - 0.5 * spacing * dice.next();
                        let depth = depth.clamp(spec.depth_m[0], spec.depth_m[1]);
                        let place = Vec2::new(a.x, a.y) + along * t + outward * depth;
                        if !clear.is_clear(place) {
                            continue;
                        }
                        let mut pick = dice.next() * total;
                        let mut chosen = 0;
                        for (index, kind) in band.kinds.iter().enumerate() {
                            if pick < kind.share {
                                chosen = index;
                                break;
                            }
                            pick -= kind.share;
                        }
                        let kind = &band.kinds[chosen];
                        let scale = kind.scale[0] + (kind.scale[1] - kind.scale[0]) * dice.next();
                        trees.push(Tree {
                            kind: names.iter().position(|n| *n == kind.kind).unwrap_or(0),
                            at: Vec3::new(place.x, place.y, foot),
                            turn: dice.next() * std::f32::consts::TAU,
                            scale,
                            room: Some(strip.room),
                            dice: dice.next(),
                        });
                    }
                }
            }
        }
    }
    trees
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = r#"
strips = ["dxn_treeline_*"]
depth_m = [0, 20]
spacing_m = 5
[[kinds]]
kind = "Big"
share = 1
scale = [0.8, 1.2]
"#;

    #[test]
    fn a_band_stands_behind_its_strip() {
        let band = Band::parse(FILE).unwrap();
        assert!(band.is_strip("dxn_treeline_c"));
        assert!(!band.is_strip("dxn_clif3"));
        // A strip 40 m long along X facing -Y (toward the play space).
        let quad = [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(40.0, 0.0, 0.0),
            Vec3::new(40.0, 0.0, 10.0),
        ];
        let normal = (quad[1] - quad[0]).cross(quad[2] - quad[0]);
        assert!(normal.y < 0.0);
        let trees = place(
            &band,
            &[Strip {
                room: 3,
                triangles: vec![quad],
            }],
            &[],
        );
        assert!(trees.len() >= 20, "{} trees", trees.len());
        for tree in &trees {
            assert!(tree.at.y >= 0.0 && tree.at.y <= 20.0, "{tree:?}");
            assert!(tree.at.x >= 0.0 && tree.at.x <= 40.0, "{tree:?}");
            assert!((0.8..=1.2).contains(&tree.scale));
            assert_eq!(tree.room, Some(3));
        }
        assert_eq!(
            trees,
            place(
                &band,
                &[Strip {
                    room: 3,
                    triangles: vec![quad]
                }],
                &[]
            )
        );
        // A floor right behind the strip keeps every tree away.
        let floor = [[
            Vec3::new(-5.0, 0.0, 0.0),
            Vec3::new(45.0, 0.0, 0.0),
            Vec3::new(20.0, 25.0, 0.0),
        ]];
        assert!(
            place(
                &band,
                &[Strip {
                    room: 3,
                    triangles: vec![quad]
                }],
                &floor
            )
            .is_empty()
        );
    }
}
