//! The drawn shape of an area's dunes. A ground file turns it on with a
//! `[dunes]` table, beside its `sand_wind`. The table holds every length
//! and height of the dunes, so the area's shape stays in its mod folder.
//!
//! Only the drawn mesh moves. The ground a character can walk on, and a
//! margin around it, keep their height, as do the open edges of each room's
//! mesh, so no gap opens against the next room.

use std::collections::HashMap;

use asset_odyssey::model::MeshIr;
use bevy::prelude::*;
use serde::Deserialize;

/// The longest edge of a drawn dune's triangles, in metres.
const EDGE_M: f32 = 1.6;

/// How high the sand of an area without a `[dunes]` table is raised at `at`,
/// where the wind blows along the unit way `flow`, far from anything
/// walkable.
pub fn plain_rise(flow: Vec2, at: Vec2) -> f32 {
    let across = flow.perp_dot(at);
    let run = flow.dot(at) + 3.7 * (across * 0.083).sin() + 1.3 * (at.y * 0.18).cos();
    let phase = (run / 32.0).rem_euclid(1.0);
    let ridge = (phase / 0.78).min((1.0 - phase) / 0.22);
    2.0 * ridge.powi(2)
}

/// A ground file's `[dunes]` table. Lengths are in metres, and rates are in
/// radians a metre. "Along" is down the wind and "across" is to its left.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dunes {
    /// From one crest to the next.
    pub spacing_m: f32,
    /// Slides the dunes along the wind.
    pub shift_m: f32,
    /// Slides the crests alone, as a share of the spacing.
    pub phase: f32,
    /// Where the crest stands between two troughs, from 0 to 1. The rest is
    /// the steep lee face.
    pub crest: f32,
    /// How high the lowest and the highest crests stand.
    pub height_m: [f32; 2],
    /// How fast a crest rises and falls between those heights, across and
    /// along the wind.
    pub height_rate: [f32; 2],
    /// The power of the slope's curve. 1 is a straight slope, and more makes
    /// it hollow.
    pub sharpness: f32,
    /// The waves that make the crests wander.
    #[serde(default)]
    pub bends: Vec<Bend>,
    /// A second wind that turns the crests in one part of the area.
    pub turn: Option<Turn>,
    /// Smaller dunes between the crests.
    pub tongues: Option<Tongues>,
    /// Low banks between the crests.
    pub banks: Option<Banks>,
    /// The metres from the walkable ground where the dunes start to rise,
    /// and where that first rise ends.
    pub walk_m: [f32; 2],
    /// The metres over which the dunes grow to their full height, from where
    /// they start to rise.
    pub apron_m: f32,
    /// The metres over which the dunes sink to a mesh's open edges.
    pub seam_m: f32,
    /// How thick the shimmering hot air over the dunes is. None without it.
    pub air_m: Option<f32>,
}

/// A wave that moves the crests along the wind.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bend {
    pub sway_m: f32,
    /// How fast it changes across and along the wind.
    pub rate: [f32; 2],
}

/// The second wind. It blows on the side of `at` that it comes from.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Turn {
    /// Its direction, in game X and Y.
    pub wind: [f32; 2],
    /// A game X and Y near the line where the two winds meet.
    pub at: [f32; 2],
    /// Moves that line.
    pub past_m: f32,
    /// How gradually one wind gives way to the other.
    pub over_m: f32,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tongues {
    pub spacing_m: f32,
    pub height_m: f32,
    /// As `Dunes::crest`.
    pub crest: f32,
    /// How far their lines slant, in spacings a metre across the wind.
    pub slant: f32,
    /// How far their lines wander, in spacings, and how fast.
    pub sway: f32,
    pub sway_rate: f32,
}

/// Two crossing waves over a raised floor.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Banks {
    /// The game X and Y the waves are measured from.
    pub centre: [f32; 2],
    /// How high the floor between the crests is raised.
    pub lift_m: f32,
    /// The first wave runs along the wind: its height, rate and phase.
    pub height_m: f32,
    pub rate: f32,
    pub phase: f32,
    /// How much steeper one side of the first wave is.
    pub skew: f32,
    /// How far the first wave's lines bend, in radians, with the rate and
    /// the phase of the bend.
    pub bend: [f32; 3],
    /// The second wave: its height, its rates across and along the wind,
    /// and its phase.
    pub cross_height_m: f32,
    pub cross_rate: [f32; 2],
    pub cross_phase: f32,
}

impl Turn {
    fn wind(&self) -> Vec2 {
        Vec2::from_array(self.wind).normalize()
    }

    /// The turn as `GroundParams::dune_turn` holds it, for `dune_direction`
    /// in `ground_compose.wesl`.
    pub fn rows(&self) -> [Vec4; 2] {
        let wind = self.wind();
        [
            Vec4::new(wind.x, wind.y, self.at[0], self.at[1]),
            Vec4::new(self.past_m, self.over_m * self.over_m, 1.0, 0.0),
        ]
    }
}

/// The height, from 0 to 1, of a ridge `phase` of the way from one trough to
/// the next, with its crest at `crest`.
fn ridge(phase: f32, crest: f32) -> f32 {
    (phase / crest).min((1.0 - phase) / (1.0 - crest))
}

impl Dunes {
    /// Refuses a table that would give a dune no size or no number.
    pub(crate) fn check(&self, wind: [f32; 2]) -> Result<(), String> {
        let positive = |name: &str, v: f32| {
            (v.is_finite() && v > 0.0)
                .then_some(())
                .ok_or_else(|| format!("`[dunes]`: `{name}` is over 0"))
        };
        let between = |name: &str, v: f32| {
            (v > 0.0 && v < 1.0)
                .then_some(())
                .ok_or_else(|| format!("`[dunes]`: `{name}` is between 0 and 1"))
        };
        let finite = |name: &str, values: &[f32]| {
            values
                .iter()
                .all(|v| v.is_finite())
                .then_some(())
                .ok_or_else(|| format!("`[dunes]`: `{name}` needs finite numbers"))
        };
        if wind == [0.0; 2] {
            return Err("`[dunes]` needs a `sand_wind`".into());
        }
        positive("spacing_m", self.spacing_m)?;
        finite("shift_m", &[self.shift_m])?;
        finite("phase", &[self.phase])?;
        between("crest", self.crest)?;
        finite("height_m", &self.height_m)?;
        finite("height_rate", &self.height_rate)?;
        positive("sharpness", self.sharpness)?;
        for bend in &self.bends {
            finite("bends", &[bend.sway_m, bend.rate[0], bend.rate[1]])?;
        }
        if let Some(t) = &self.turn {
            finite("turn", &[t.wind[0], t.wind[1], t.at[0], t.at[1], t.past_m])?;
            positive("turn.over_m", t.over_m)?;
            if t.wind == [0.0; 2] {
                return Err("`[dunes]`: `turn.wind` needs a direction".into());
            }
        }
        if let Some(t) = &self.tongues {
            positive("tongues.spacing_m", t.spacing_m)?;
            between("tongues.crest", t.crest)?;
            finite("tongues", &[t.height_m, t.slant, t.sway, t.sway_rate])?;
        }
        if let Some(b) = &self.banks {
            finite("banks", &b.centre)?;
            finite("banks", &b.bend)?;
            finite("banks", &b.cross_rate)?;
            finite(
                "banks",
                &[
                    b.lift_m,
                    b.height_m,
                    b.rate,
                    b.phase,
                    b.skew,
                    b.cross_height_m,
                    b.cross_phase,
                ],
            )?;
        }
        let [start, end] = self.walk_m;
        if !(start.is_finite() && end.is_finite() && 0.0 <= start && start < end) {
            return Err("`[dunes]`: `walk_m` is two distances, the second past the first".into());
        }
        positive("apron_m", self.apron_m)?;
        positive("seam_m", self.seam_m)?;
        if let Some(air) = self.air_m {
            positive("air_m", air)?;
        }
        Ok(())
    }

    /// How far down its line of dunes the point `p` lies, in metres. The
    /// second wind turns this distance's gradient and not the heights, so
    /// each crest stays one line through the turn.
    fn run(&self, wind: Vec2, p: Vec2) -> f32 {
        let across = wind.perp_dot(p);
        let along = wind.dot(p);
        let turned = self.turn.map_or(0.0, |t| {
            let delta = (p - Vec2::from_array(t.at)).dot(t.wind() - wind) + t.past_m;
            0.5 * (delta - (delta * delta + t.over_m * t.over_m).sqrt())
        });
        self.bends
            .iter()
            .fold(along + turned + self.shift_m, |run, bend| {
                run + bend.sway_m * (across * bend.rate[0] + along * bend.rate[1]).sin()
            })
    }

    /// The dunes' height over the original ground at `p`, before the fades
    /// toward the walkable ground and the mesh's edges.
    fn height(&self, wind: Vec2, p: Vec2) -> f32 {
        let across = wind.perp_dot(p);
        let along = wind.dot(p);
        let run = self.run(wind, p);
        let main = ridge(
            (run / self.spacing_m + self.phase).rem_euclid(1.0),
            self.crest,
        );
        let high = 0.5 + 0.5 * (across * self.height_rate[0] + along * self.height_rate[1]).cos();
        let [low_m, high_m] = self.height_m;
        let mut height = (low_m + (high_m - low_m) * high) * main.powf(self.sharpness);
        // The smaller shapes fill the saddles and die into the main crest.
        let saddle = 1.0 - main;
        if let Some(t) = &self.tongues {
            let phase =
                run / t.spacing_m + across * t.slant + t.sway * (across * t.sway_rate).sin();
            height += t.height_m * ridge(phase.rem_euclid(1.0), t.crest).powi(2) * saddle;
        }
        if let Some(b) = &self.banks {
            let rel = p - Vec2::from_array(b.centre);
            let u = wind.dot(rel);
            let v = wind.perp_dot(rel);
            let [bend, bend_rate, bend_phase] = b.bend;
            let phase = b.rate * u + bend * (bend_rate * v + bend_phase).sin() + b.phase;
            let roll = b.height_m * (phase + b.skew * phase.sin()).sin()
                + b.cross_height_m
                    * (b.cross_rate[1] * u + b.cross_rate[0] * v + b.cross_phase).sin();
            height += (b.lift_m + roll) * saddle;
        }
        height
    }

    /// The share of its height a dune has at `p`: 0 on the walkable ground
    /// of `mask` and near it, and 1 far from it.
    fn exposure(&self, mask: &crate::ground::GroundMask, p: Vec2) -> f32 {
        let [start, end] = self.walk_m;
        let at = ((p - mask.min) / mask.cell).floor().as_ivec2();
        let mut distance = end.max(start + self.apron_m);
        let reach = (distance / mask.cell).ceil() as i32;
        for y in (at.y - reach).max(0)..=(at.y + reach).min(mask.height as i32 - 1) {
            for x in (at.x - reach).max(0)..=(at.x + reach).min(mask.width as i32 - 1) {
                if mask.walkable[y as usize * mask.width + x as usize] {
                    let centre = mask.min + (Vec2::new(x as f32, y as f32) + 0.5) * mask.cell;
                    distance = distance.min(p.distance(centre));
                    if distance <= start {
                        return 0.0;
                    }
                }
            }
        }
        let t = ((distance - start) / (end - start)).clamp(0.0, 1.0);
        let apron = ((distance - start) / self.apron_m).min(1.0);
        t * t * (3.0 - 2.0 * t) * apron
    }

    /// The room mesh `part` with the dunes raised out of it, or none where
    /// no dune reaches it. `to_game` takes its vertices into the game's
    /// space, `wind` is the ground file's `sand_wind`, and `mask` knows the
    /// walkable ground.
    pub fn shaped(
        &self,
        part: &MeshIr,
        to_game: Mat4,
        wind: [f32; 2],
        mask: &crate::ground::GroundMask,
    ) -> Option<MeshIr> {
        let wind = Vec2::from_array(wind).normalize_or_zero();
        let mut mesh = crate::placeable_light::subdivide_to(part, EDGE_M, 9, |_, _| true);
        let mut points: Vec<Vec3> = mesh
            .positions
            .iter()
            .map(|&v| to_game.transform_point3(Vec3::from_array(v)))
            .collect();
        let weights: Vec<f32> = points
            .iter()
            .zip(self.seams(&mesh, &points))
            .map(|(p, share)| self.exposure(mask, p.truncate()) * share)
            .collect();
        let mut heights: Vec<f32> = points
            .iter()
            .zip(&weights)
            .map(|(p, w)| self.height(wind, p.truncate()) * w)
            .collect();
        if !heights.iter().any(|&h| h > 0.0) {
            return None;
        }
        self.cut_crests(&mut mesh, &mut points, &weights, &mut heights, wind);

        // The normals follow the raised heights, fades included, and keep
        // the smooth normals of the original mesh.
        let mut slopes = vec![Vec3::ZERO; points.len()];
        for tri in mesh.indices.as_chunks::<3>().0 {
            let [a, b, c] = tri.map(|i| i as usize);
            let edge = |i: usize| {
                (points[i] - points[a])
                    .truncate()
                    .extend(heights[i] - heights[a])
            };
            let n = edge(b).cross(edge(c));
            if n.z.abs() > 1e-6 {
                for i in [a, b, c] {
                    slopes[i] += n * n.z.signum();
                }
            }
        }
        let inv = to_game.inverse();
        let mut moved = 0;
        for (i, v) in mesh.positions.iter_mut().enumerate() {
            if heights[i] <= 0.0 {
                continue;
            }
            moved += 1;
            *v = inv
                .transform_point3(points[i] + Vec3::Z * heights[i])
                .to_array();
            if let Some(n) = mesh.normals.get_mut(i) {
                let mut normal = to_game.transform_vector3(Vec3::from_array(*n));
                let slope = slopes[i] / slopes[i].z.max(1e-6);
                normal.x += normal.z * slope.x;
                normal.y += normal.z * slope.y;
                *n = inv.transform_vector3(normal).normalize_or_zero().to_array();
            }
        }
        export(&mesh, &points, &heights);
        info!(
            "dunes: raised {moved} of {} vertices, {} triangles",
            mesh.positions.len(),
            mesh.indices.len() / 3
        );
        Some(mesh)
    }

    /// The share of its height each vertex keeps near the mesh's open edges,
    /// where another room's mesh may start: 0 on them, and 1 from `seam_m`
    /// away along the mesh.
    fn seams(&self, mesh: &MeshIr, points: &[Vec3]) -> Vec<f32> {
        let mut edges = HashMap::<(usize, usize), u32>::new();
        for tri in mesh.indices.as_chunks::<3>().0 {
            let [a, b, c] = tri.map(|i| i as usize);
            for (i, j) in [(a, b), (b, c), (c, a)] {
                *edges.entry((i.min(j), i.max(j))).or_default() += 1;
            }
        }
        let mut margin = vec![self.seam_m; points.len()];
        for (&(a, b), &count) in &edges {
            if count == 1 {
                margin[a] = 0.0;
                margin[b] = 0.0;
            }
        }
        let mut spans: Vec<_> = edges
            .into_keys()
            .map(|(a, b)| (a, b, points[a].distance(points[b])))
            .collect();
        spans.sort_unstable_by_key(|&(a, b, _)| (a, b));
        for _ in 0..24 {
            let mut changed = false;
            for &(a, b, length) in &spans {
                if margin[a] > margin[b] + length {
                    margin[a] = margin[b] + length;
                    changed = true;
                } else if margin[b] > margin[a] + length {
                    margin[b] = margin[a] + length;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        margin
            .into_iter()
            .map(|d| {
                let t = d / self.seam_m;
                t * t * (3.0 - 2.0 * t)
            })
            .collect()
    }

    /// Cuts the triangles along each crest, so that a crest is a sharp line.
    /// The two sides share the cut's place and each has its own vertex
    /// there, for its own normal.
    fn cut_crests(
        &self,
        mesh: &mut MeshIr,
        points: &mut Vec<Vec3>,
        weights: &[f32],
        heights: &mut Vec<f32>,
        wind: Vec2,
    ) {
        // The metres past the nearest crest, under 0 before it.
        let half = 0.5 * self.spacing_m;
        let past: Vec<f32> = points
            .iter()
            .map(|p| {
                (self.run(wind, p.truncate()) - (self.crest - self.phase) * self.spacing_m + half)
                    .rem_euclid(self.spacing_m)
                    - half
            })
            .collect();
        let triangles = std::mem::take(&mut mesh.indices);
        let mut cuts = HashMap::<(usize, usize), u32>::new();
        let mut faces = Vec::with_capacity(triangles.len());
        for tri in triangles.as_chunks::<3>().0 {
            let ids = tri.map(|i| i as usize);
            let sides = ids.map(|i| usize::from(past[i] >= 0.0));
            // A triangle with a vertex far from the crest crosses the trough,
            // where the sign turns too.
            if sides[0] == sides[1] && sides[1] == sides[2]
                || ids.iter().any(|&i| past[i].abs() > 0.5 * half)
            {
                faces.extend_from_slice(tri);
                continue;
            }
            let mut polygons = [Vec::with_capacity(4), Vec::with_capacity(4)];
            for k in 0..3 {
                let next = (k + 1) % 3;
                polygons[sides[k]].push(tri[k]);
                if sides[k] == sides[next] {
                    continue;
                }
                let (a, b) = (ids[k].min(ids[next]), ids[k].max(ids[next]));
                let first = *cuts.entry((a, b)).or_insert_with(|| {
                    let t = (past[a] / (past[a] - past[b])).clamp(0.001, 0.999);
                    let p = points[a].lerp(points[b], t);
                    let weight = weights[a] + (weights[b] - weights[a]) * t;
                    let height = self.height(wind, p.truncate()) * weight;
                    let first = points.len() as u32;
                    for _ in 0..2 {
                        points.push(p);
                        heights.push(height);
                        for values in [&mut mesh.positions, &mut mesh.normals] {
                            if !values.is_empty() {
                                let v = Vec3::from_array(values[a])
                                    .lerp(Vec3::from_array(values[b]), t);
                                values.push(v.to_array());
                            }
                        }
                        for values in [&mut mesh.uv1, &mut mesh.uv2] {
                            if !values.is_empty() {
                                let v = Vec2::from_array(values[a])
                                    .lerp(Vec2::from_array(values[b]), t);
                                values.push(v.to_array());
                            }
                        }
                    }
                    first
                });
                polygons[0].push(first);
                polygons[1].push(first + 1);
            }
            for polygon in &polygons {
                for pair in polygon[1..].windows(2) {
                    faces.extend([polygon[0], pair[0], pair[1]]);
                }
            }
        }
        mesh.indices = faces;
    }
}

/// With `KJK_SAND_EXPORT` set to a folder, writes the raised mesh there for
/// the tools that make the ripple field: each triangle's corners in the
/// game's space, as little-endian `f32`.
fn export(mesh: &MeshIr, points: &[Vec3], heights: &[f32]) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static PART: AtomicUsize = AtomicUsize::new(0);
    let Some(dir) = std::env::var_os("KJK_SAND_EXPORT") else {
        return;
    };
    let id = PART.fetch_add(1, Ordering::Relaxed);
    let path = std::path::PathBuf::from(dir).join(format!("bed-{id}.bin"));
    let bytes: Vec<u8> = (mesh.indices.iter())
        .map(|&i| points[i as usize] + Vec3::Z * heights[i as usize])
        .flat_map(|v| v.to_array())
        .flat_map(f32::to_le_bytes)
        .collect();
    let written = std::fs::File::create_new(&path)
        .and_then(|mut file| std::io::Write::write_all(&mut file, &bytes));
    if let Err(e) = written {
        warn!("dunes: cannot export {}: {e}", path.display());
    }
}
