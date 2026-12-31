//! The parts of an outfit that hang loose, such as a skirt or a cape.
//!
//! An outfit's file describes each of them with a guide: a simple sheet of a
//! few points. The solver (`loose::drape`) moves the guide, and the fine
//! meshes that the player sees follow it. `docs/EQUIPMENT-BUILD.md` describes
//! the field `cloth` of the file.
//!
//! This module reads the guides, moves them with the sliders, and finds the
//! meshes of a dressed body that follow them.

use std::collections::HashMap;
use std::ops::{Range, RangeInclusive};
use std::sync::Arc;

use asset_odyssey::model::ModelIr;
use glam::Vec3;
use serde::Deserialize;

use crate::dressing::{to_mat4, whole_name};
use crate::wardrobe::{ArrayAt, OutfitFile};

/// How many points all guides of one outfit may have together.
pub const MOST_POINTS: usize = 250;

/// The largest half thickness of cloth that a file may have, in metres.
const MOST_THICKNESS: f32 = 0.05;

/// The distances between two test points of the cloth that a file may ask for, in metres.
const TEST_GAP: RangeInclusive<f32> = 0.03..=0.12;

/// How a loose part hangs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// A skirt or the tails of a coat. It hangs around the hips and the legs.
    Skirt,
    /// A cape. It hangs from the shoulders down the back.
    Cape,
    /// A wide sleeve. It hangs from an arm.
    Sleeve,
}

#[derive(Debug, Deserialize)]
struct FollowHead {
    mesh: String,
    points: usize,
    links: ArrayAt,
    weights: ArrayAt,
    share: ArrayAt,
}

/// One entry of the field `cloth`, as the text of the file has it.
#[derive(Debug, Deserialize)]
pub(crate) struct GuideHead {
    name: String,
    kind: Kind,
    points: ArrayAt,
    triangles: ArrayAt,
    held: ArrayAt,
    bones: Vec<String>,
    joints: ArrayAt,
    weights: ArrayAt,
    #[serde(default)]
    channels: Vec<String>,
    #[serde(default)]
    moves: Option<ArrayAt>,
    thickness: f32,
    #[serde(default)]
    fold: Option<f32>,
    #[serde(default)]
    test_gap: Option<f32>,
    #[serde(default)]
    arm: bool,
    #[serde(default)]
    crease: bool,
    #[serde(default)]
    hilt: bool,
    #[serde(default)]
    spread: bool,
    #[serde(default)]
    web: bool,
    #[serde(default)]
    lap: bool,
    meshes: Vec<FollowHead>,
}

/// The share of a point that lies on top of the cloth, such as a belt. The bones alone
/// carry it, as with the share 0, but the cloth is not laid on top of it.
pub const ABOVE: f32 = -1.0;

/// A mesh of the full model that follows a guide.
#[derive(Debug, Clone, PartialEq)]
pub struct Follower {
    /// The name of the mesh in lower case.
    pub mesh: String,
    /// The guide points that carry each point, and how much each one does.
    /// The weights of a point add up to 1.
    pub links: Vec<[u32; 4]>,
    pub weights: Vec<[f32; 4]>,
    /// How much of each point the guide carries, from 0 to 1. The bones carry the rest.
    /// A point on top of the cloth has the share `ABOVE`.
    pub share: Vec<f32>,
}

/// The simple sheet that the solver moves for one loose part.
#[derive(Debug, Clone, PartialEq)]
pub struct Guide {
    pub name: String,
    pub kind: Kind,
    /// The places on the base body, in metres and in the space of the body's
    /// meshes: X to the character's right, Y to the front and Z up.
    pub points: Vec<Vec3>,
    /// The front of a triangle faces away from the body.
    pub triangles: Vec<[u32; 3]>,
    /// 1 for a point that the body always carries, 0 for a free point.
    pub held: Vec<f32>,
    /// The bones that `joints` counts, in lower case.
    pub bones: Vec<String>,
    /// How the body would carry each point without a simulation. The weights
    /// of a point add up to 1.
    pub joints: Vec<[u32; 4]>,
    pub weights: Vec<[f32; 4]>,
    /// For each slider channel, how far it moves each point.
    pub moves: Vec<(String, Vec<Vec3>)>,
    /// Half of the thickness of the cloth, in metres.
    pub thickness: f32,
    /// How firmly the cloth keeps itself flat, from 0 to 1. `None` stands for soft wool.
    pub fold: Option<f32>,
    /// The distance between two test points of the cloth, in metres. `None` stands for the
    /// usual one.
    pub test_gap: Option<f32>,
    /// Whether the skirt comes out of the belly and the hips in a deep bend, see
    /// `loose::drape::Guide::lap`.
    pub lap: bool,
    /// The rules of the solver that the garment asks for, see `loose::drape::Rules`.
    pub arm: bool,
    pub crease: bool,
    pub hilt: bool,
    pub spread: bool,
    pub web: bool,
    pub meshes: Vec<Follower>,
}

/// From the axes of the files, with X to the character's left, Y up and Z to
/// the front, to the space of the body's meshes.
fn to_mesh(p: [f32; 3]) -> Vec3 {
    Vec3::new(-p[0], p[2], p[1])
}

/// The rows of an array that must have `shape`.
fn rows<const N: usize, T: Copy>(list: &[T], at: &ArrayAt, len: usize) -> Option<Vec<[T; N]>> {
    (at.shape == [len, N]).then(|| list.as_chunks::<N>().0.to_vec())
}

/// Makes the four weights of each point add up to 1. None when a point has a
/// weight below zero, no weight at all, or a weight for a number that is not
/// below `most`. A number without a weight becomes 0.
fn settled(ids: &mut [[u32; 4]], weights: &mut [[f32; 4]], most: usize) -> Option<()> {
    for (ids, weights) in ids.iter_mut().zip(weights) {
        for (id, weight) in ids.iter_mut().zip(weights.iter()) {
            if *weight < 0.0 || (*weight > 0.0 && *id as usize >= most) {
                return None;
            }
            if *weight == 0.0 {
                *id = 0;
            }
        }
        let sum: f32 = weights.iter().sum();
        if sum < 1e-6 {
            return None;
        }
        *weights = weights.map(|w| w / sum);
    }
    Some(())
}

/// Reads the guides of an outfit.
pub(crate) fn guides(heads: &[GuideHead], data: &[u8]) -> Result<Vec<Guide>, String> {
    let out = (heads.iter())
        .map(|head| {
            Guide::read(head, data).map_err(|why| format!("the cloth {}: {why}", head.name))
        })
        .collect::<Result<Vec<_>, String>>()?;
    let points: usize = out.iter().map(|guide| guide.points.len()).sum();
    if points > MOST_POINTS {
        return Err(format!(
            "its guides have {points} points, and {MOST_POINTS} are allowed"
        ));
    }
    Ok(out)
}

impl Guide {
    fn read(head: &GuideHead, data: &[u8]) -> Result<Self, String> {
        let in_array = |name: &'static str| move |why: String| format!("{name}: {why}");
        let floats = |at: &ArrayAt, name| at.floats(data).map_err(in_array(name));
        let whole = |at: &ArrayAt, name| at.read(data).map_err(in_array(name));
        let size = |name: &str| format!("the array {name} has a wrong size");
        let points = floats(&head.points, "points")?;
        let n = points.len() / 3;
        let points = rows::<3, _>(&points, &head.points, n).ok_or_else(|| size("points"))?;
        if n < 3 {
            return Err("it needs at least 3 points".into());
        }
        let triangles = whole(&head.triangles, "triangles")?;
        let triangles = rows::<3, _>(&triangles, &head.triangles, triangles.len() / 3)
            .filter(|list| !list.is_empty())
            .ok_or_else(|| size("triangles"))?;
        if triangles.iter().flatten().any(|&k| k as usize >= n) {
            return Err("a triangle uses a point that does not exist".into());
        }
        if (triangles.iter()).any(|&[a, b, c]| a == b || b == c || c == a) {
            return Err("a triangle uses a point twice".into());
        }
        let held = floats(&head.held, "held")?;
        if held.len() != n {
            return Err(size("held"));
        }
        if held.iter().any(|h| !(0.0..=1.0).contains(h)) {
            return Err("a number of held is not between 0 and 1".into());
        }
        let joints = whole(&head.joints, "joints")?;
        let mut joints = rows::<4, _>(&joints, &head.joints, n).ok_or_else(|| size("joints"))?;
        let weights = floats(&head.weights, "weights")?;
        let mut weights =
            rows::<4, _>(&weights, &head.weights, n).ok_or_else(|| size("weights"))?;
        settled(&mut joints, &mut weights, head.bones.len())
            .ok_or("a point has wrong bones or weights")?;
        let moves = match &head.moves {
            None if head.channels.is_empty() => Vec::new(),
            None => return Err("it has slider channels without moves".into()),
            Some(at) => {
                let all = floats(at, "moves")?;
                if at.shape != [head.channels.len(), n, 3] {
                    return Err(size("moves"));
                }
                (head.channels.iter().zip(all.chunks_exact(n * 3)))
                    .map(|(name, list)| {
                        let list = list.as_chunks::<3>().0.iter().map(|d| to_mesh(*d));
                        (name.clone(), list.collect())
                    })
                    .collect()
            }
        };
        if !(head.thickness > 0.0 && head.thickness <= MOST_THICKNESS) {
            return Err(format!("the thickness {} is not usable", head.thickness));
        }
        if let Some(fold) = head.fold
            && !(0.0..=1.0).contains(&fold)
        {
            return Err(format!("the stiffness {fold} is not usable"));
        }
        if let Some(gap) = head.test_gap
            && !TEST_GAP.contains(&gap)
        {
            return Err(format!(
                "the distance {gap} between test points is not usable"
            ));
        }
        let meshes = (head.meshes.iter())
            .map(|mesh| {
                Follower::read(mesh, data, n)
                    .map_err(|why| format!("the mesh {}: {why}", mesh.mesh))
            })
            .collect::<Result<_, String>>()?;
        Ok(Self {
            name: head.name.clone(),
            kind: head.kind,
            points: points.into_iter().map(to_mesh).collect(),
            triangles,
            held,
            bones: head.bones.iter().map(|b| b.to_ascii_lowercase()).collect(),
            joints,
            weights,
            moves,
            thickness: head.thickness,
            fold: head.fold,
            test_gap: head.test_gap,
            lap: head.lap,
            arm: head.arm,
            crease: head.crease,
            hilt: head.hilt,
            spread: head.spread,
            web: head.web,
            meshes,
        })
    }

    /// The points on a body whose slider channels have the weights that
    /// `weight` gives.
    pub fn shaped(&self, weight: impl Fn(&str) -> f32) -> Vec<Vec3> {
        let mut out = self.points.clone();
        for (channel, moves) in &self.moves {
            let w = weight(channel);
            if w != 0.0 {
                for (p, d) in out.iter_mut().zip(moves) {
                    *p += w * *d;
                }
            }
        }
        out
    }
}

impl Follower {
    fn read(head: &FollowHead, data: &[u8], guide: usize) -> Result<Self, String> {
        let size = |name: &str| format!("the array {name} has a wrong size");
        let links = head.links.read(data)?;
        let mut links =
            rows::<4, _>(&links, &head.links, head.points).ok_or_else(|| size("links"))?;
        let weights = head.weights.floats(data)?;
        let mut weights =
            rows::<4, _>(&weights, &head.weights, head.points).ok_or_else(|| size("weights"))?;
        let share = head.share.floats(data)?;
        if share.len() != head.points {
            return Err(size("share"));
        }
        if (share.iter()).any(|s| *s != ABOVE && !(0.0..=1.0).contains(s)) {
            return Err("a number of share is not between 0 and 1, and it is not -1".into());
        }
        // A point that the bones alone carry needs no links.
        for (share, (links, weights)) in share.iter().zip(links.iter_mut().zip(&mut weights)) {
            if *share <= 0.0 {
                (*links, *weights) = ([0; 4], [1.0, 0.0, 0.0, 0.0]);
            }
        }
        settled(&mut links, &mut weights, guide).ok_or("a point has wrong links or weights")?;
        Ok(Self {
            mesh: head.mesh.to_ascii_lowercase(),
            links,
            weights,
            share,
        })
    }
}

// ------------------------------------------------ on a dressed body

/// A mesh of a dressed body that follows a guide.
#[derive(Debug, Clone, PartialEq)]
pub struct WornMesh {
    /// Its place in `ModelIr::meshes` of the dressed body.
    pub mesh: usize,
    /// As in `Follower`, for each point of this mesh.
    pub links: Vec<[u32; 4]>,
    pub weights: Vec<[f32; 4]>,
    pub share: Vec<f32>,
}

/// A mesh of a dressed body that does not follow a guide, but has parts that lie on top of its
/// cloth, such as a belt. The bones alone carry all of it, so it costs nothing in a frame.
#[derive(Debug, Clone, PartialEq)]
pub struct MarkedMesh {
    /// Its place in `ModelIr::meshes` of the dressed body.
    pub mesh: usize,
    /// `ABOVE` for a point on top of the cloth, and 0 for all others.
    pub share: Vec<f32>,
}

/// A guide on a dressed body.
#[derive(Debug, Clone, PartialEq)]
pub struct WornGuide {
    pub guide: Arc<Guide>,
    /// The points of the guide on the body with its sliders, in the space of
    /// the body's meshes.
    pub points: Vec<Vec3>,
    pub meshes: Vec<WornMesh>,
    /// The other meshes with parts on top of this cloth.
    pub marked: Vec<MarkedMesh>,
}

impl WornGuide {
    /// How much of each point of a mesh this guide carries, and which points lie on top of its
    /// cloth (`ABOVE`). None when the file says nothing about the mesh. The cloth then lies over
    /// all of it.
    pub fn share_of(&self, mesh: usize) -> Option<&[f32]> {
        let moves = (self.meshes.iter()).map(|own| (own.mesh, &own.share));
        let marked = (self.marked.iter()).map(|own| (own.mesh, &own.share));
        (moves.chain(marked))
            .find(|(own, _)| *own == mesh)
            .map(|(_, share)| share.as_slice())
    }
}

/// Finds the guides of the worn outfits and the meshes that follow them. For
/// each outfit, `worn` has its file, its full model as the file has it, and
/// the places of its meshes in the dressed body `ir`. The body must not have
/// its sliders yet, because a smaller model finds its links by the places of
/// its points.
pub fn worn_guides(
    ir: &ModelIr,
    worn: &[(&OutfitFile, &ModelIr, Range<usize>)],
) -> Result<Vec<WornGuide>, String> {
    let mut out = Vec::new();
    for (file, full, at) in worn {
        for guide in &file.cloth {
            let (meshes, marked) = follow(ir, guide, full, at.clone())
                .map_err(|why| format!("{}, the cloth {}: {why}", file.info.name, guide.name))?;
            out.push(WornGuide {
                points: guide.points.clone(),
                guide: Arc::new(guide.clone()),
                meshes,
                marked,
            });
        }
    }
    Ok(out)
}

/// Moves the points of the guides to where the slider channels put them.
pub fn shape_guides(guides: &mut [WornGuide], weight: impl Fn(&str) -> f32) {
    for worn in guides {
        worn.points = worn.guide.shaped(&weight);
    }
}

/// The side of the boxes that sort the points of a mesh, in metres. A point
/// of a smaller model lies at most this far from its point of the full one.
const BOX: f32 = 0.002;

/// The meshes `at` of `ir` that follow `guide`, whose links are for the
/// meshes of the model `full`, and the other ones with parts on top of its cloth.
fn follow(
    ir: &ModelIr,
    guide: &Guide,
    full: &ModelIr,
    at: Range<usize>,
) -> Result<(Vec<WornMesh>, Vec<MarkedMesh>), String> {
    let cell = |p: Vec3| (p / BOX).floor().as_ivec3();
    // Each point of the full model that a guide carries, by its place.
    let mut known: HashMap<[i32; 3], Vec<(Vec3, usize, usize)>> = HashMap::new();
    let mut sizes = Vec::new();
    for (number, follower) in guide.meshes.iter().enumerate() {
        let mesh = (full.meshes.iter())
            .find(|mesh| (full.nodes[mesh.node].name).eq_ignore_ascii_case(&follower.mesh))
            .ok_or_else(|| format!("the model {} has no mesh {}", full.name, follower.mesh))?;
        if mesh.positions.len() != follower.share.len() {
            return Err(format!(
                "the mesh {} has {} points, and the links are for {}. Write the clothes again",
                follower.mesh,
                mesh.positions.len(),
                follower.share.len()
            ));
        }
        let place = to_mat4(&full.nodes[mesh.node].world);
        for (i, p) in mesh.positions.iter().enumerate() {
            let p = place.transform_point3(Vec3::from_array(*p));
            (known.entry(cell(p).to_array()).or_default()).push((p, number, i));
        }
        sizes.push((follower.mesh.as_str(), mesh.positions.len()));
    }
    let (mut out, mut marked) = (Vec::new(), Vec::new());
    for index in at {
        let mesh = &ir.meshes[index];
        let name = ir.nodes[mesh.node].name.to_ascii_lowercase();
        // A smaller model may be cut into other pieces, but each piece keeps
        // the name of its mesh. The points of other meshes stay with the
        // bones, also where they touch the cloth.
        let own: Vec<bool> = sizes
            .iter()
            .map(|&(n, _)| whole_name(n) == whole_name(&name))
            .collect();
        if !own.contains(&true) {
            continue;
        }
        // The full model has the same meshes with the same points.
        let same =
            (sizes.iter()).position(|&(n, count)| n == name && count == mesh.positions.len());
        let place = to_mat4(&ir.nodes[mesh.node].world);
        let mut made = WornMesh {
            mesh: index,
            links: Vec::with_capacity(mesh.positions.len()),
            weights: Vec::with_capacity(mesh.positions.len()),
            share: Vec::with_capacity(mesh.positions.len()),
        };
        for (i, p) in mesh.positions.iter().enumerate() {
            let p = place.transform_point3(Vec3::from_array(*p));
            let near = |far: f32, q: Vec3| q.distance_squared(p) <= far * far;
            let source = match same {
                Some(number) => Some((number, i)),
                None => nearest(&known, cell(p), p, &own)
                    .filter(|&(q, ..)| near(BOX, q))
                    .map(|(_, number, i)| (number, i)),
            };
            let (links, weights, share) = match source {
                Some((number, i)) => {
                    let from = &guide.meshes[number];
                    (from.links[i], from.weights[i], from.share[i])
                }
                None => ([0; 4], [1.0, 0.0, 0.0, 0.0], 0.0),
            };
            made.links.push(links);
            made.weights.push(weights);
            made.share.push(share);
        }
        // The file names each mesh of the full model that has marks. Another one only has points
        // next to a belt, and the cloth lies over them.
        let unnamed = same.is_none()
            && full.meshes.iter().any(|own| {
                own.positions.len() == mesh.positions.len()
                    && full.nodes[own.node].name.eq_ignore_ascii_case(&name)
            });
        if made.share.iter().any(|s| *s > 0.0) {
            out.push(made);
        } else if !unnamed && made.share.contains(&ABOVE) {
            marked.push(MarkedMesh {
                mesh: index,
                share: made.share,
            });
        }
    }
    if out.is_empty() {
        return Err("no mesh of the body follows it".into());
    }
    Ok((out, marked))
}

/// The known point closest to `p`, looked for in the boxes around it. `own`
/// tells which of the meshes that follow the guide count.
fn nearest(
    known: &HashMap<[i32; 3], Vec<(Vec3, usize, usize)>>,
    cell: glam::IVec3,
    p: Vec3,
    own: &[bool],
) -> Option<(Vec3, usize, usize)> {
    let around = || -1..=1;
    around()
        .flat_map(|x| around().flat_map(move |y| around().map(move |z| [x, y, z])))
        .filter_map(|[x, y, z]| known.get(&[cell.x + x, cell.y + y, cell.z + z]))
        .flatten()
        .filter(|(_, number, _)| own[*number])
        .min_by(|a, b| (a.0.distance_squared(p)).total_cmp(&b.0.distance_squared(p)))
        .copied()
}
