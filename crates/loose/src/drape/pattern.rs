//! The cloth of a dressed body on one setting of the sliders (`Pattern`).
//!
//! `Cut` holds what stays the same when a slider moves. This part holds the
//! lengths, the places at rest and the room between the cloth and the body.
//! A slider needs a new pattern in every frame while the player moves it, so
//! nothing here may be slow.

use std::sync::Arc;

use glam::{Affine3A, Mat3A, Mat4, Quat, Vec3, Vec3A};
use wide::f32x4;

use super::bent::Bones as Bent;
use super::cut::{Cut, Dress, Hangs, LIMBS, NONE, PATCH, Part, Skinned, WORN, ball};
use super::gown::{Strut, open, struts};
use super::hinge::Hinge;
use super::limb::smooth;
use super::limb::{BENT, PIECES, across};
use super::orthogonal;
use super::press::{HAND, SLEEVE, thickest};
use super::skin::{Field, Loads, SkinRows, far_squared, measure, on_line};
use super::solve::free;
use crate::Frame;

/// The distance that a sample of the cloth keeps from the body beyond half of
/// the cloth's thickness, in metres. The cloth between two samples may sink
/// in this far before the drawn points must be moved.
const ROOM: f32 = 0.0035;

/// The distance that a drawn point keeps from the body, in metres.
const FINE_ROOM: f32 = 0.0012;

/// How soft the push of the drawn points begins, in metres.
pub(super) const SOFT: f32 = 0.0015;

/// The distance that a sample keeps from cloth below it, in metres.
pub(super) const LAYER: f32 = 0.009;

/// The skin of a leg up to this height above the sole belongs to the foot, in metres.
const FOOT: f32 = 0.09;

/// The body from this far above the highest point of a skirt lies outside of the skirt, in metres.
/// The belly may bulge out over the belt.
const ABOVE: f32 = 0.05;

/// The deepest that a sample may lie in the widest part of a body, in metres.
const DEEP: f32 = 0.16;

/// A sample that rests farther than this from a limb keeps the full distance
/// from it, in metres.
const FAR: f32 = 0.03;

/// Cloth that rests on the body may lie this deep below the parts of its surface that were
/// raised for bent arms and legs, in metres.
pub(super) const RAISED: f32 = 0.004;

/// Cloth that rests on the body keeps at least this distance from the rest of its surface, in
/// metres.
pub(super) const RESTS: f32 = 0.001;

/// How far a point of a sleeve may slide up along the arm, as a share of its
/// distance from the held edge. When both hands go up, the sleeve bares a part of
/// the forearm, but it never slides over the elbow.
const SLIDE: f32 = 0.4;

/// A sleeve is wide when it stands farther off the bare arm than this below the shoulder, in
/// metres. The arm of the same body counts, because the bare arm of a man is thicker than the
/// sleeve of a woman. A bare arm that counted as thick as its shoulder would press a skirt that a
/// dive threw onto the shoulder right through it.
const LOOSE: f32 = 0.010;

/// A point of a sleeve that may slide along its arm.
#[derive(Debug, Clone, Copy)]
pub(super) struct Slide {
    pub point: u16,
    pub limb: u8,
    pub piece: u8,
    pub most: f32,
}

/// The drawn points of one fine mesh, in the order of their prime points. `at` is the place of
/// a point in the mesh's list in `Cut::drawn`.
#[derive(Debug, Clone, Default)]
pub(super) struct Points {
    pub plain: Vec<Plain>,
    /// The prime points of the points in `beside`.
    pub turning: Vec<Turning>,
    pub beside: Vec<Beside>,
}

/// A drawn point right above or below its prime point, with the same normal or with the
/// opposite one.
#[derive(Debug, Clone, Copy)]
pub(super) struct Plain {
    pub at: u32,
    pub prime: u32,
    pub height: f32,
    /// The side that the normal shows, 1 or -1.
    pub side: f32,
}

/// A prime point with drawn points that lie beside it.
#[derive(Debug, Clone, Copy)]
pub(super) struct Turning {
    /// Its first axis at rest.
    pub axis: Vec3A,
    pub prime: u32,
    /// How many points of the list `beside` belong to it.
    pub count: u32,
}

/// A drawn point that lies beside its prime point: its place and its normal in the axes of the
/// prime point.
#[derive(Debug, Clone, Copy)]
pub(super) struct Beside {
    pub at: u32,
    pub offset: [f32; 3],
    pub normal: [f32; 3],
}

/// A prime point of the fine meshes at rest.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Rest {
    pub place: Vec3A,
    /// The least distance from a limb that the cloth touches at rest.
    pub room: f32,
    pub share: f32,
    /// From 0 next to a held point of the guide to 1 a hand's breadth away.
    pub loose: f32,
    /// How much lower than its corners the middle of a drawn triangle lies on a round arm or leg.
    pub sag: f32,
}

/// What carries a point of a fine mesh: its guide points, and the bones where the cloth
/// starts. Everything that a step needs of the point lies side by side here.
#[derive(Debug, Clone, Copy)]
#[repr(align(64))]
pub(super) struct Carried {
    /// The place as the guide points turn it. See `Carried::new`.
    pub hung: Vec3A,
    /// The outer normal of the surface.
    pub normal: Vec3A,
    pub carry: [f32; 4],
    pub links: [u16; 4],
    /// How much the guide points carry the point. The bones do the rest.
    pub share: f32,
    /// The place in `Pattern::prime_load`, or `u32::MAX` for a point that the bones do
    /// not carry.
    pub bone: u32,
}

impl Carried {
    /// Prepares the sum that the guide points carry a point with.
    ///
    /// Each guide point gives its place and the way to the point, turned as the guide point is
    /// turned. The point lies at the sum of them, each times its weight. With the whole way from
    /// the guide point to the point, cloth between two guide points that are turned against each
    /// other would be too long: a piece that is bent by 60 degrees would grow by 32%. Half of the way
    /// gives an arc of the right length, with the right direction at both ends.
    /// The rest of the way is the part that no guide point explains, such as a
    /// pleat, and all guide points turn it alike.
    fn new(
        guide: &[Vec3A],
        (place, normal): (Vec3A, Vec3A),
        carry: [f32; 4],
        links: [u16; 4],
    ) -> Carried {
        let middle: Vec3A = links
            .iter()
            .zip(&carry)
            .map(|(k, w)| guide[usize::from(*k)] * *w)
            .sum();
        Carried {
            hung: place - 0.5 * middle,
            normal,
            carry,
            links,
            share: 1.0,
            bone: u32::MAX,
        }
    }

    /// The sum of what the four guide points give, each by its weight.
    #[inline]
    pub(super) fn sum(&self, get: impl Fn(usize) -> Vec3A) -> Vec3A {
        let ([a, b, c, d], w) = (self.links, &self.carry);
        (get(usize::from(a)) * w[0] + get(usize::from(b)) * w[1])
            + (get(usize::from(c)) * w[2] + get(usize::from(d)) * w[3])
    }

    /// How the guide points turn this point, each by its weight, and the sum of their ways.
    /// `turns` has the turn and the way of each guide point.
    #[inline]
    pub(super) fn turned<T>(
        &self,
        turns: &[T],
        get: impl Fn(&T) -> (&Mat3A, Vec3A),
    ) -> (Mat3A, Vec3A) {
        let [(a, p), (b, q), (c, r), (d, s)] = self.links.map(|k| get(&turns[usize::from(k)]));
        let w = &self.carry;
        let sum =
            |a: Vec3A, b: Vec3A, c: Vec3A, d: Vec3A| (a * w[0] + b * w[1]) + (c * w[2] + d * w[3]);
        let turn = Mat3A::from_cols(
            sum(a.x_axis, b.x_axis, c.x_axis, d.x_axis),
            sum(a.y_axis, b.y_axis, c.y_axis, d.y_axis),
            sum(a.z_axis, b.z_axis, c.z_axis, d.z_axis),
        );
        (turn, sum(p, q, r, s))
    }
}

/// Rules that help some skirts and harm others, so each garment asks for them itself. Without
/// them, a skirt moves as it always did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Rules {
    /// The arms are obstacles like any other for a skirt that a flip or a fall has turned over
    /// the waist. They would press it into the wrong side of themselves otherwise.
    pub arm: bool,
    /// Drawn cloth comes all the way out of the crease between two parts of the body that meet,
    /// as the calf and the seat of a character who kneels. In the middle between the two, both
    /// would show in front of it.
    pub crease: bool,
    /// A skirt that falls down over a hilt or a blade lies on it like a tent. It would be pushed
    /// through the weapon to the body otherwise.
    pub hilt: bool,
    /// A skirt stays open where a leg would gather it below the belt: it does not fold shut, and
    /// the points of a short one keep a distance from the belt. A soft skirt with a few wide
    /// columns of guide points comes through itself there otherwise. Under a coat, or in stiff
    /// leather, this can hold a skirt on the wrong side of a leg.
    pub spread: bool,
    /// Cloth in front of the legs does not get behind them between the two legs, and cloth
    /// behind them does not get in front. The front flaps of an open coat would blow back there
    /// otherwise, and a leg would come down on their outer side.
    pub web: bool,
}

/// The cloth of a dressed body: made once for each setting of the sliders,
/// and shared by everybody who wears it.
#[derive(Debug, Clone)]
pub struct Pattern {
    pub(super) cut: Arc<Cut>,
    /// The nodes that matter, parents first: the parent's place in this
    /// list, and the node.
    pub(super) nodes: Vec<(u16, u32)>,
    /// The limb of each of them.
    pub(super) limbs: Vec<u8>,
    /// The matrices of the nodes that carry points: the place in `nodes`, and
    /// the bind matrix.
    pub(super) bones: Vec<(u16, Affine3A)>,
    /// The bones in the middle of each arm and leg, as in `Cut::axes`, with the
    /// place of each joint at rest.
    pub(super) axes: [Vec<Vec<(u16, Vec3A)>>; LIMBS - 1],
    /// For each triangle of the guides and each piece of these lines, the least
    /// distance between the two, in metres.
    pub(super) cores: Vec<[[f32; PIECES]; LIMBS - 1]>,
    /// The piece of each of these lines that each triangle lies next to at rest, or
    /// `NO_PIECE` when the triangle does not lie around the limb there.
    pub(super) around: Vec<[u8; LIMBS - 1]>,
    /// The height of the hem of each guide at rest. What lies below it, as the foot below a
    /// short skirt, may come to either side of the cloth.
    pub(super) hem: Vec<f32>,
    /// The height at rest up to which the body lies inside of each guide. The chest and the head
    /// lie above a skirt. Only its outer side can meet them, when a flip or a roll lifts it.
    pub(super) top: Vec<f32>,
    /// The first piece of the line through each limb that lies below the hem of each guide.
    pub(super) bare: Vec<[u8; LIMBS - 1]>,
    /// The piece of the arm that each sample of a sleeve lies around at rest.
    pub(super) sample_around: Vec<u8>,
    /// The point of the arm's skin that lies next to each sample of a sleeve at rest, seen
    /// from the line through the arm. For all other samples it is `NONE`.
    pub(super) sample_home: Vec<u16>,
    /// The points of the sleeves, each with the limb and its piece around which
    /// it lies, and how far it may slide up along the arm, in metres.
    pub(super) slides: Vec<Slide>,
    /// The place of the anchor in `nodes`.
    pub(super) anchor: u16,
    /// The parent of every node of the skeleton, for things that hang on
    /// nodes that carry no points.
    pub(super) parents: Vec<Option<usize>>,
    /// The guide points at rest and what carries them.
    pub(super) guide: Vec<Vec3A>,
    pub(super) guide_load: Loads,
    /// The length of each edge, in a long skirt with open pleats.
    pub(super) edges: Vec<f32>,
    pub(super) folds: Vec<f32>,
    /// The lengths of the edges and the folds in the order of `Cut::fours` and
    /// `Cut::flats`.
    pub(super) fours: Vec<f32x4>,
    /// The lengths of the edges at rest, as a share of the ones in `fours`. They differ only
    /// where pleats can open.
    pub(super) closed: Vec<f32x4>,
    pub(super) flats: Vec<f32x4>,
    /// How open the cloth has to stay at each entry of `Cut::hinges`.
    pub(super) hinges: Vec<Hinge>,
    pub(super) tethers: Vec<f32>,
    /// The length of the cloth between each guide point and its `Cut::root`, in metres.
    pub(super) hang: Vec<f32>,
    /// For each guide, what keeps a long skirt from folding up along its length.
    pub(super) struts: Vec<Vec<Strut>>,
    /// For each guide, how much of a fold each pass takes back. Where it is `None`,
    /// `Wool::fold` counts.
    pub(super) stiff: Vec<Option<f32>>,
    /// For each guide, the rules that its garment asks for.
    pub(super) rules: Vec<Rules>,
    /// For each guide, whether it asks for `Guide::lap`.
    pub(super) laps: Vec<bool>,
    /// The ways to the neighbours in `Cut::ring` at rest, and the normals.
    pub(super) ring: Vec<Vec3A>,
    pub(super) guide_normal: Vec<Vec3A>,
    /// How much the ways to the neighbours of a point count together.
    pub(super) guide_size: Vec<f32>,
    /// How far the samples that a guide point carries lie from it, for four guide
    /// points at a time.
    pub(super) guide_reach: Vec<f32x4>,
    /// The points that stand for the body.
    pub(super) skin: Field,
    pub(super) skin_load: Loads,
    /// The same points at rest, ready for the bones.
    pub(super) skin_rows: SkinRows,
    /// How much each of them was raised for bent arms and legs, in metres.
    pub(super) skin_up: Vec<f32>,
    /// For each guide, how far the things that lie on top of it raised each of them, in metres.
    /// The list is empty when there are none.
    pub(super) on_top: Vec<Vec<f32>>,
    /// The piece of the line through its limb that each of them lies next to at rest.
    pub(super) skin_piece: Vec<u8>,
    /// How far the skin of each piece of an arm reaches from the line through its middle at
    /// most, in metres.
    pub(super) arm_thick: [[f32; PIECES]; 2],
    /// The most that each arm can be thick with its sleeve, without the hand.
    pub(super) sleeve: [f32; 2],
    /// The skin at the last piece of each arm, and the skin of each foot.
    pub(super) hands: [Vec<u16>; 2],
    pub(super) feet: [Vec<u16>; 2],
    /// The pairs of points of a foot that lie next to each other.
    pub(super) foot_edges: [Vec<[u16; 2]>; 2],
    /// Whether each of them belongs to a foot. A boot is hard, and flesh gives way to it.
    pub(super) skin_firm: Vec<bool>,
    /// The corners of the feet, each with the end of a foot to which it belongs.
    pub(super) corners: Vec<(u16, usize)>,
    /// How deep a sample may lie below each of them, in metres. A deeper one
    /// is closer to the far side of the body.
    pub(super) skin_deep: Vec<f32>,
    /// The size of each group of them, in metres.
    pub(super) group_size: Vec<f32>,
    /// The least distance of each sample from each limb.
    pub(super) sample_room: Vec<[f32; LIMBS]>,
    /// The samples' own points, side by side.
    pub(super) sample_rest: Vec<Carried>,
    /// How freely each sample moves, from 0 to 1.
    pub(super) sample_free: Vec<f32>,
    /// The sample that lies closest to each guide point, or `NONE`.
    pub(super) guide_sample: Vec<u32>,
    /// Whether a sample touches a limb at rest, one bit for each limb.
    pub(super) sample_rests: Vec<u8>,
    /// How far a sample keeps from the cloth below it, for each guide in
    /// `Cut::over`.
    pub(super) sample_layer: Vec<f32>,
    pub(super) prime: Vec<Rest>,
    pub(super) carried: Vec<Carried>,
    pub(super) prime_load: Loads,
    pub(super) points: Vec<Points>,
    /// The cosine between the normal of each prime point and the way out of the triangles
    /// around it.
    pub(super) straight: Vec<f32>,
    /// How far the prime points of a sample lie from it, in metres.
    pub(super) flock_size: Vec<f32>,
}

/// A number for a place that is close to the numbers of most places next to it.
fn beside(p: Vec3A) -> u32 {
    /// The size of a cell, in metres.
    const CELL: f32 = 0.015;
    let cells = ((p + 4.0) / CELL).to_array().map(|x| x as u32);
    (0..10)
        .flat_map(|bit| (0..3).map(move |axis| (bit, axis)))
        .map(|(bit, axis)| ((cells[axis] >> bit) & 1) << (3 * bit + axis))
        .sum()
}

impl Pattern {
    /// Whether a point of the skin lies above a skirt, where only the outer side of the cloth can
    /// meet it.
    #[inline]
    pub(super) fn is_above(&self, guide: usize, point: usize) -> bool {
        self.skin.place[point].z >= self.top[guide]
    }

    /// The cloth of `dress`. The body, its clothes and their meshes must be
    /// the ones that `cut` was made from. Only the places of their points and
    /// the bones may differ.
    pub fn new(cut: &Arc<Cut>, dress: &Dress) -> Result<Pattern, String> {
        let drawn: Vec<usize> = dress.fine.iter().map(|f| f.mesh.points.len()).collect();
        let same = dress.guide_points() == cut.points()
            && drawn.len() == cut.drawn.len()
            && dress.skin.points.len() + dress.worn.points.len() == cut.skin.home.len()
            && (cut.drawn.iter().zip(&drawn))
                .all(|(list, n)| list.iter().all(|d| (d.point as usize) < *n));
        if !same {
            return Err("the clothes are not the ones that the cloth was cut for".into());
        }
        let (nodes, bones, slot) = bones(dress)?;
        let anchor = (nodes.iter())
            .position(|&(_, node)| node as usize == dress.anchor)
            .ok_or("the body has no anchor")? as u16;
        let guide: Vec<Vec3A> = (dress.guides.iter())
            .flat_map(|g| g.sheet.points.iter().map(|p| Vec3A::from(*p)))
            .collect();
        let mut guide_load = Loads::default();
        for g in &dress.guides {
            for (joints, weights) in g.sheet.joints.iter().zip(&g.sheet.weights) {
                guide_load.push(&slot, joints, weights);
            }
        }
        let (mut skin, skin_load) = body(cut, dress, &slot);
        let bare = Field {
            place: (cut.skin.source.iter())
                .map(|&i| dress.skin.points[i as usize].into())
                .collect(),
            normal: skin.normal.clone(),
            ..Field::default()
        };
        let on_top = (0..dress.guides.len())
            .map(|guide| on_top(cut, dress, guide, (&bare, &skin)))
            .collect::<Vec<_>>();
        cover_boots(cut, dress, &mut skin);
        let axes: [Vec<_>; LIMBS - 1] = std::array::from_fn(|limb| {
            (cut.axes[limb].iter())
                .map(|joints| {
                    (joints.iter())
                        .filter(|&&k| slot[k] != NONE)
                        .map(|&k| {
                            let bind: Affine3A = bones[usize::from(slot[k])].1;
                            (slot[k], bind.inverse().translation)
                        })
                        .collect::<Vec<_>>()
                })
                .filter(|list| !list.is_empty())
                .collect()
        });
        let sleeve = std::array::from_fn(|arm| {
            let line = line(&axes[arm], |_, rest| rest);
            if stands_off(cut, dress, &bare, (arm + 1, &line)) > LOOSE {
                SLEEVE
            } else {
                HAND
            }
        });
        let place = |own: usize| nodes.iter().position(|&(_, node)| node as usize == own);
        let helps: Vec<_> = (nodes.iter())
            .map(|&(_, node)| {
                let (turns, share) = dress.joints[node as usize].helps?;
                Some((place(turns)?, share))
            })
            .collect();
        let bent = Bent {
            nodes: &nodes,
            helps: &helps,
            bones: &bones,
            axes: &axes,
            slot: &slot,
        };
        let laps: Vec<bool> = (dress.guides.iter())
            .map(|guide| guide.lap && guide.hangs == Hangs::Skirt)
            .collect();
        let skin_up = bent.cover(
            &cut.skin,
            dress,
            (&mut skin, &skin_load),
            laps.contains(&true),
        );
        let mut out = Pattern {
            axes,
            cores: Vec::new(),
            around: Vec::new(),
            hem: Vec::new(),
            top: Vec::new(),
            bare: Vec::new(),
            sample_around: Vec::new(),
            sample_home: Vec::new(),
            skin_piece: Vec::new(),
            arm_thick: [[0.0; PIECES]; 2],
            sleeve,
            hands: Default::default(),
            feet: Default::default(),
            foot_edges: Default::default(),
            skin_firm: Vec::new(),
            corners: Vec::new(),
            slides: Vec::new(),
            limbs: nodes
                .iter()
                .map(|&(_, node)| dress.joints[node as usize].limb)
                .collect(),
            nodes,
            bones,
            anchor,
            parents: dress.joints.iter().map(|joint| joint.parent).collect(),
            edges: (cut.edges.iter())
                .map(|e| guide[usize::from(e.a)].distance(guide[usize::from(e.b)]))
                .collect(),
            folds: (cut.folds.iter())
                .map(|&[a, b]| guide[usize::from(a)].distance(guide[usize::from(b)]))
                .collect(),
            tethers: (cut.tethers.iter())
                .map(|t| {
                    (t.way.windows(2))
                        .map(|w| guide[usize::from(w[0])].distance(guide[usize::from(w[1])]))
                        .sum()
                })
                .collect(),
            hang: vec![0.0; guide.len()],
            struts: Vec::new(),
            stiff: Vec::new(),
            rules: vec![Rules::default(); cut.hangs.len()],
            laps,
            fours: Vec::new(),
            closed: Vec::new(),
            flats: Vec::new(),
            hinges: (cut.hinges.iter())
                .map(|&ends| Hinge::new(ends, &guide, &cut.held))
                .collect(),
            ring: Vec::with_capacity(cut.ring.len()),
            guide_normal: Vec::new(),
            guide_size: Vec::with_capacity(guide.len()),
            guide_reach: Vec::new(),
            guide,
            guide_load,
            group_size: (cut.skin.groups.iter())
                .map(|(middle, all)| {
                    let middle = skin.place[usize::from(*middle)];
                    (all.iter())
                        .map(|&k| skin.place[usize::from(k)].distance(middle))
                        .fold(0.0, f32::max)
                })
                .collect(),
            skin_deep: (cut.skin.across.iter().enumerate())
                .map(|(k, &across)| {
                    let Some(&far) = skin.place.get(usize::from(across)) else {
                        return DEEP;
                    };
                    let radius = ball(skin.place[k].into(), skin.normal[k].into(), far.into());
                    (1.1 * radius + 0.01).min(DEEP)
                })
                .collect(),
            skin_rows: SkinRows::new(&cut.skin, &skin, &skin_load),
            skin,
            skin_load,
            skin_up,
            on_top,
            sample_room: Vec::with_capacity(cut.samples.len()),
            sample_rest: Vec::with_capacity(cut.samples.len()),
            sample_free: Vec::with_capacity(cut.samples.len()),
            guide_sample: Vec::new(),
            sample_rests: Vec::with_capacity(cut.samples.len()),
            sample_layer: Vec::new(),
            prime: Vec::with_capacity(cut.prime.len()),
            prime_load: Loads::default(),
            carried: Vec::with_capacity(cut.prime.len()),
            points: Vec::with_capacity(cut.drawn.len()),
            straight: Vec::new(),
            flock_size: Vec::with_capacity(cut.samples.len()),
            cut: cut.clone(),
        };
        for (tether, length) in cut.tethers.iter().zip(&out.tethers) {
            let free = usize::from(tether.free);
            if cut.root[free] == tether.held {
                out.hang[free] = *length;
            }
        }
        out.struts = struts(cut, &out.guide, &out.hang);
        let closed = open(cut, &out.guide, &out.hang, &mut out.edges);
        out.closed = (cut.fours.iter())
            .map(|four| four.lengths(&closed, 1.0))
            .collect();
        out.fours = cut
            .fours
            .iter()
            .map(|four| four.lengths(&out.edges, 1.0))
            .collect();
        out.flats = cut
            .flats
            .iter()
            .map(|four| four.lengths(&out.folds, 0.0))
            .collect();
        out.rings();
        out.fine(dress, &slot);
        out.cores();
        out.rooms();
        Ok(out)
    }

    /// Works out where the nodes and the bones are. `local` gives a node of `nodes` in
    /// its parent's space.
    pub(super) fn bend(
        &self,
        model: Frame,
        local: impl Fn(usize) -> Frame,
        (world, bones): (&mut Vec<Frame>, &mut Vec<Affine3A>),
    ) {
        world.clear();
        for (k, &(parent, _)) in self.nodes.iter().enumerate() {
            let above = world.get(usize::from(parent)).copied().unwrap_or(model);
            world.push(above.then(local(k)));
        }
        bones.clear();
        bones.extend(self.bones.iter().map(|(node, bind)| {
            let frame = world[usize::from(*node)];
            Affine3A::from_rotation_translation(frame.rotation, frame.translation) * *bind
        }));
    }

    /// Finds where the body alone would carry each guide point, and how it turns the
    /// points that it holds. A free point gets the turn of the held point next to it.
    pub(super) fn aim(&self, bones: &[Affine3A], target: &mut [Vec3A], borne: &mut [Quat]) {
        for (k, target) in target.iter_mut().enumerate() {
            let carry = self.guide_load.matrix(k, bones);
            *target = carry.transform_point3a(self.guide[k]);
            if self.cut.held[k] >= 1.0 {
                borne[k] = Quat::from_mat3a(&orthogonal(carry.matrix3));
            }
        }
        for (k, &root) in self.cut.root.iter().enumerate() {
            borne[k] = borne[usize::from(root)];
        }
    }

    /// The number of guide points.
    pub fn points(&self) -> usize {
        self.guide.len()
    }

    /// The number of points that the solver tests against the body in each
    /// step, and the number of points that stand for the body.
    pub fn tested(&self) -> (usize, usize) {
        (self.cut.samples.len(), self.skin.place.len())
    }

    /// The number of drawn points that are worked out one by one.
    pub fn primes(&self) -> usize {
        self.prime.len()
    }

    /// Gives the guide `guide` its own `Wool::fold`, for cloth that is stiffer than wool, such
    /// as leather.
    pub fn stiffen(&mut self, guide: usize, fold: f32) {
        if self.stiff.len() <= guide {
            self.stiff.resize(guide + 1, None);
        }
        self.stiff[guide] = Some(fold);
    }

    /// Switches rules on for the guide `guide`.
    pub fn follow(&mut self, guide: usize, rules: Rules) {
        self.rules[guide] = rules;
    }

    /// The points of the fine mesh `mesh` that the cloth moves, by their
    /// numbers in the mesh. `Drape::drawn` has their places in this order.
    pub fn drawn(&self, mesh: usize) -> impl ExactSizeIterator<Item = u32> + '_ {
        self.cut.drawn[mesh].iter().map(|d| d.point)
    }

    /// How many fine meshes there are.
    pub fn meshes(&self) -> usize {
        self.cut.drawn.len()
    }

    /// The guides' triangles, for a picture of them.
    pub fn triangles(&self) -> &[[u16; 3]] {
        &self.cut.triangles
    }

    /// The edges of the guides and their lengths at rest.
    pub fn edges(&self) -> impl Iterator<Item = ([u16; 2], f32)> + '_ {
        (self.cut.edges.iter().zip(&self.edges)).map(|(e, rest)| ([e.a, e.b], *rest))
    }

    /// For each guide, the guides that lie below it, and the limb that goes through
    /// it when it is a sleeve: 1 for the left arm and 2 for the right one.
    pub fn layers(&self) -> impl Iterator<Item = (&[u16], Option<usize>)> + '_ {
        (self.cut.over.iter().zip(&self.cut.arm))
            .map(|(over, &arm)| (over.as_slice(), (arm < LIMBS).then_some(arm)))
    }

    /// The points of the guide with the number `guide` at rest, each with the way to
    /// its outer side.
    pub fn outside(&self, guide: usize) -> impl Iterator<Item = (Vec3, Vec3)> + '_ {
        let own = usize::from(self.cut.first[guide])..usize::from(self.cut.first[guide + 1]);
        let side = self.cut.outward[guide];
        own.map(move |k| (self.guide[k].into(), (self.guide_normal[k] * side).into()))
    }

    /// How much the body holds each guide point.
    pub fn held(&self) -> &[f32] {
        &self.cut.held
    }

    /// Whether a guide hangs around the hips, as a skirt and the lower part of a coat do. It
    /// does not feel a hilt on the belt, so the hilt has to lie on it.
    pub fn is_skirt(&self, guide: usize) -> bool {
        self.cut.skirt[guide]
    }

    /// The room between the triangles of the guides and the lines through the
    /// arms and the legs.
    fn cores(&mut self) {
        /// An arm gets thicker than at rest when it bends, by this factor. A wide sleeve does not
        /// swell, so an arm gets no thicker than a hand by it.
        const SWELLS: f32 = 1.25;
        /// The thinnest arm that counts, in metres.
        const THIN: f32 = 0.03;
        let cut = self.cut.clone();
        self.cores = vec![[[0.0; PIECES]; LIMBS - 1]; cut.triangles.len()];
        self.around = vec![[0; LIMBS - 1]; cut.triangles.len()];
        self.sample_around = vec![0; cut.samples.len()];
        self.sample_home = vec![NONE; cut.samples.len()];
        self.skin_piece = vec![0; self.skin.place.len()];
        self.corners.clear();
        self.skin_firm = vec![false; self.skin.place.len()];
        for limb in 3..LIMBS {
            let own = |k: &usize| usize::from(cut.skin.limb[*k]) == limb;
            let own = || (0..self.skin.place.len()).filter(own);
            let sole = own().map(|k| self.skin.place[k].z).fold(f32::MAX, f32::min);
            for k in own() {
                self.skin_firm[k] = self.skin.place[k].z < sole + FOOT;
            }
            let firm = own().filter(|&k| self.skin_firm[k]).map(|k| k as u16);
            let place = |k: u16| self.skin.place[usize::from(k)];
            let mut feet: Vec<u16> = firm.collect();
            let mut edges: Vec<[u16; 2]> = (feet.iter())
                .flat_map(|&a| cut.skin.near[usize::from(a)].map(|b| [a, b]))
                .filter(|&[a, b]| b != NONE && a < b && self.skin_firm[usize::from(b)])
                .collect();
            // Four of them at a time are looked at together, so neighbours stand beside each
            // other in the lists.
            feet.sort_by_key(|&k| beside(place(k)));
            edges.sort_by_key(|&[a, b]| beside(0.5 * (place(a) + place(b))));
            self.feet[limb - 3] = feet;
            self.foot_edges[limb - 3] = edges;
            self.find_corners(&cut, limb);
        }
        self.hem = (cut.hangs.iter().enumerate())
            .map(|(guide, hangs)| {
                let own = (self.guide.iter().zip(&cut.of))
                    .filter(|(_, of)| usize::from(**of) == guide)
                    .map(|(p, _)| p.z);
                let mut heights: Vec<f32> = own.collect();
                heights.sort_by(f32::total_cmp);
                match hangs {
                    Hangs::Sleeve => f32::MIN,
                    _ => heights.get(heights.len() / 12).copied().unwrap_or(f32::MIN),
                }
            })
            .collect();
        self.top = (cut.skirt.iter().enumerate())
            .map(|(guide, &skirt)| {
                let own = (self.guide.iter().zip(&cut.of))
                    .filter(|(_, of)| skirt && usize::from(**of) == guide)
                    .map(|(p, _)| p.z + ABOVE);
                own.reduce(f32::max).unwrap_or(f32::MAX)
            })
            .collect();
        self.bare = vec![[PIECES as u8; LIMBS - 1]; cut.hangs.len()];
        for limb in 1..LIMBS {
            let line = line(&self.axes[limb - 1], |_, rest| rest);
            for (bare, hem) in self.bare.iter_mut().zip(&self.hem) {
                let below = |ends: &[Vec3A]| 0.5 * (ends[0].z + ends[1].z) < *hem;
                if let Some(first) = line.windows(2).position(below) {
                    bare[limb - 1] = first as u8;
                }
            }
            // The line does not run through the exact middle of the limb. A
            // tenth of the skin may lie closer to it than the thickness that
            // counts.
            let mut near: Vec<Vec<f32>> = vec![Vec::new(); line.len().saturating_sub(1)];
            let own = |k: &usize| usize::from(cut.skin.limb[*k]) == limb;
            for k in (0..self.skin.place.len()).filter(own) {
                let p = &self.skin.place[k];
                let best = (line.windows(2).enumerate())
                    .map(|(at, w)| (on_line(*p, [w[0], w[1]]).distance(*p), at))
                    .min_by(|a, b| a.0.total_cmp(&b.0));
                if let Some((far, at)) = best {
                    near[at].push(far);
                    self.skin_piece[k] = at as u8;
                }
            }
            if limb < 3 {
                let last = near.len().saturating_sub(1);
                let end = |k: &usize| usize::from(self.skin_piece[*k]) == last;
                let hand = (0..self.skin.place.len()).filter(own).filter(end);
                self.hands[limb - 1] = hand.map(|k| k as u16).collect();
                let own = self.arm_thick[limb - 1].iter_mut().zip(&near);
                for (at, (thick, list)) in own.enumerate() {
                    let most = list.iter().copied().fold(0.0, f32::max);
                    *thick = (most * SWELLS)
                        .min(most.max(HAND))
                        .clamp(THIN, thickest(at, near.len(), self.sleeve[limb - 1]));
                }
            }
            let thick: Vec<f32> = (near.iter_mut())
                .map(|list| {
                    list.sort_by(f32::total_cmp);
                    list.get(list.len() / 10).copied().unwrap_or(0.0)
                })
                .collect();
            for part in &cut.parts {
                self.room(part, limb, &line, &thick);
            }
        }
    }

    /// The point of a limb's skin straight ahead on the way from a piece of its line to a
    /// place in the cloth around it.
    fn home(&self, limb: usize, piece: [Vec3A; 2], p: Vec3A) -> u16 {
        let core = on_line(p, piece);
        let way = (p - core).normalize_or(Vec3A::Z);
        let beside = |k: usize| {
            let gap = self.skin.place[k] - core;
            gap.length_squared() - gap.dot(way).powi(2)
        };
        (0..self.skin.place.len())
            .filter(|&k| usize::from(self.cut.skin.limb[k]) == limb)
            .filter(|&k| self.skin.normal[k].dot(way) > 0.3)
            .min_by(|&a, &b| beside(a).total_cmp(&beside(b)))
            .map_or(NONE, |k| k as u16)
    }

    /// The room between one guide and the line through one limb.
    fn room(&mut self, part: &Part, limb: usize, line: &[Vec3A], thick: &[f32]) {
        let cut = self.cut.clone();
        let guide = usize::from(part.guide);
        let sleeve = cut.arm[guide] == limb;
        // Only the cloth around a limb keeps its full thickness free. For all
        // other cloth, the samples do that, and the line only stays on its side.
        let around = sleeve || (limb > 2 && cut.skirt[guide]);
        for t in part.triangles.clone() {
            let p = cut.triangles[t].map(|k| self.guide[usize::from(k)]);
            let outer = (p[1] - p[0]).cross(p[2] - p[0]) * cut.outward[guide];
            let mut least = f32::MAX;
            for (piece, ends) in line.windows(2).take(PIECES).enumerate() {
                let (from, w) = across([ends[0], ends[1]], p);
                let gap = p[0] * w[0] + p[1] * w[1] + p[2] * w[2] - from;
                let rest = gap.length();
                if rest < least {
                    least = rest;
                    let above = gap.dot(outer) > 0.5 * rest * outer.length();
                    self.around[t][limb - 1] = if above { piece as u8 } else { NO_PIECE };
                }
                // Cloth that lies closer to the limb at rest may stay so.
                let room = if around {
                    thick[piece] + cut.thickness[guide]
                } else {
                    BENT
                };
                self.cores[t][limb - 1][piece] = room.min(0.9 * rest);
            }
        }
        if sleeve {
            let own = |&k: &usize| usize::from(cut.of[k]) == guide;
            for k in (0..self.guide.len())
                .filter(own)
                .filter(|&k| cut.held[k] < 1.0)
            {
                let p = self.guide[k];
                let best = (line.windows(2).take(PIECES).enumerate())
                    .map(|(at, w)| (on_line(p, [w[0], w[1]]).distance_squared(p), at))
                    .min_by(|a, b| a.0.total_cmp(&b.0));
                let far = (0..self.guide.len())
                    .filter(own)
                    .filter(|&h| cut.held[h] >= 1.0)
                    .map(|h| self.guide[h].distance(p))
                    .fold(f32::MAX, f32::min);
                if let Some((_, piece)) = best.filter(|_| far < f32::MAX) {
                    self.slides.push(Slide {
                        point: k as u16,
                        limb: limb as u8,
                        piece: piece as u8,
                        most: SLIDE * far,
                    });
                }
            }
            for s in part.samples.clone() {
                let p = self.prime[cut.samples[s].prime as usize].place;
                let best = (line.windows(2).take(PIECES).enumerate())
                    .map(|(at, w)| (on_line(p, [w[0], w[1]]).distance_squared(p), at))
                    .min_by(|a, b| a.0.total_cmp(&b.0));
                let piece = best.map_or(0, |(_, at)| at);
                self.sample_around[s] = piece as u8;
                self.sample_home[s] = self.home(limb, [line[piece], line[piece + 1]], p);
            }
        }
    }

    /// The ways from each guide point to its neighbours, and its normal.
    fn rings(&mut self) {
        let mut normals = vec![Vec3A::ZERO; self.guide.len()];
        for &[a, b, c] in &self.cut.triangles {
            let [p, q, r] = [a, b, c].map(|k| self.guide[usize::from(k)]);
            let n = (q - p).cross(r - p);
            for k in [a, b, c] {
                normals[usize::from(k)] += n;
            }
        }
        for (k, &(start, end)) in self.cut.rings.iter().enumerate() {
            let mut size = 0.0;
            for &other in &self.cut.ring[start as usize..end as usize] {
                let way = self.guide[usize::from(other)] - self.guide[k];
                size += way.length_squared();
                self.ring.push(way);
            }
            self.guide_size.push(size);
        }
        self.guide_normal = normals
            .into_iter()
            .map(|n| n.normalize_or(Vec3A::Z))
            .collect();
    }

    /// The fine meshes at rest.
    fn fine(&mut self, dress: &Dress, slot: &[u16]) {
        let cut = self.cut.clone();
        // How far each guide point hangs from the held ones.
        let mut far = vec![0.0f32; self.guide.len()];
        for (tether, length) in cut.tethers.iter().zip(&self.tethers).rev() {
            far[usize::from(tether.free)] = *length;
        }
        for prime in &cut.prime {
            let fine = &dress.fine[usize::from(prime.mesh)];
            let i = prime.point as usize;
            let (place, normal) = (fine.mesh.points[i], fine.mesh.normals[i]);
            let like = prime.like as usize;
            let (links, carry) = (fine.links[like].map(|k| k as u16), fine.carry[like]);
            let normal = normal.normalize_or(Vec3::Z).into();
            let mut own = Carried::new(&self.guide, (place.into(), normal), carry, links);
            own.share = fine.share[i];
            if own.share < 1.0 {
                own.bone = self.prime_load.len() as u32;
                self.prime_load
                    .push(slot, &fine.mesh.joints[i], &fine.mesh.weights[i]);
            }
            self.carried.push(own);
            let hangs: f32 = links
                .iter()
                .zip(&own.carry)
                .map(|(k, w)| w * far[usize::from(*k)])
                .sum();
            self.prime.push(Rest {
                place: place.into(),
                room: 0.0,
                sag: 0.0,
                share: own.share,
                loose: smooth((hangs - 0.03) / 0.12),
            });
        }
        let mut across = vec![Vec3A::ZERO; self.prime.len()];
        cut.add_faces(|k| self.prime[k].place, &mut across);
        self.straight = (across.iter().zip(&self.carried))
            .map(|(way, own)| {
                way.normalize_or(own.normal)
                    .dot(own.normal)
                    .clamp(0.0, 0.95)
            })
            .collect();
        for (list, fine) in cut.drawn.iter().zip(&dress.fine) {
            let mut points = Points::default();
            let mut order: Vec<usize> = (0..list.len()).collect();
            order.sort_by_key(|&at| list[at].prime);
            for at in order {
                let drawn = &list[at];
                let rest = &self.prime[drawn.prime as usize];
                let i = drawn.point as usize;
                let axes = axes(self.carried[drawn.prime as usize].normal);
                let inside = |v: Vec3A| axes.map(|axis| axis.dot(v));
                let normal = inside(fine.mesh.normals[i].normalize_or(Vec3::Z).into());
                let offset = inside(Vec3A::from(fine.mesh.points[i]) - rest.place);
                let side = |v: [f32; 3]| v[0].hypot(v[1]);
                let (at, prime) = (at as u32, drawn.prime);
                if side(offset) < 0.0003 && side(normal) < 0.06 {
                    points.plain.push(Plain {
                        at,
                        prime,
                        height: offset[2],
                        side: normal[2].signum(),
                    });
                    continue;
                }
                match points.turning.last_mut() {
                    Some(last) if last.prime == prime => last.count += 1,
                    _ => points.turning.push(Turning {
                        axis: axes[0],
                        prime,
                        count: 1,
                    }),
                }
                points.beside.push(Beside { at, offset, normal });
            }
            self.points.push(points);
        }
        for sample in &cut.samples {
            let own = self.carried[sample.prime as usize];
            let free = |(k, w): (&u16, &f32)| w * w * free(cut.held[usize::from(*k)]);
            self.sample_free
                .push(own.links.iter().zip(&own.carry).map(free).sum());
            self.sample_rest.push(own);
        }
        let mut most = vec![0.0; self.guide.len()];
        self.guide_sample = vec![NONE.into(); self.guide.len()];
        for (s, own) in self.sample_rest.iter().enumerate() {
            for (k, &w) in own.links.iter().zip(&own.carry) {
                let k = usize::from(*k);
                if w > most[k] {
                    (most[k], self.guide_sample[k]) = (w, s as u32);
                }
            }
        }
        for (&(start, end), sample) in cut.flocks.iter().zip(&cut.samples) {
            let middle = self.prime[sample.prime as usize].place;
            let far = (self.prime[start as usize..end as usize].iter())
                .map(|prime| prime.place.distance(middle))
                .fold(0.0, f32::max);
            self.flock_size.push(far);
        }
    }

    /// How far `p` lies above the body next to the point `k` of the skin, and the way out. What
    /// lies on top of the guide does not count, such as a belt on a skirt.
    #[inline]
    pub(super) fn height(&self, skin: &Field, guide: usize, k: usize, p: Vec3A) -> (f32, Vec3A) {
        let own = &self.cut.skin;
        let (far, normal) = measure(skin, &own.patch[k], own.reach[k], p);
        (far + self.belt(skin, guide, k, p), normal)
    }

    /// How far the things that lie on top of a guide raised the body below `p`. `k` is the
    /// point of the skin next to it.
    #[inline]
    pub(super) fn belt(&self, skin: &Field, guide: usize, k: usize, p: Vec3A) -> f32 {
        let list = &self.on_top[guide];
        if list.is_empty() {
            return 0.0;
        }
        self.mean(skin, list, k, p)
    }

    /// The mean of a number of the points of the skin around `p`. Each point counts as much as
    /// in `Patch::measure`.
    fn mean(&self, skin: &Field, list: &[f32], k: usize, p: Vec3A) -> f32 {
        let own = &self.cut.skin;
        let patch = own.patch[k].iter().filter(|&&k| k != NONE);
        if patch.clone().all(|&k| list[usize::from(k)] <= 0.0) {
            return 0.0;
        }
        let far = |k: u16| skin.place[usize::from(k)].distance_squared(p);
        let least = patch.clone().map(|&k| far(k)).fold(f32::MAX, f32::min);
        let share = 1.0 / (own.reach[k] * own.reach[k]);
        let (mut all, mut sum) = (0.0, 0.0);
        for &k in patch {
            let w = (1.0 - (far(k) - least) * share).max(0.0).powi(2);
            all += w * list[usize::from(k)];
            sum += w;
        }
        all / sum.max(1e-9)
    }

    /// The room between the cloth and the body, and between two layers of
    /// cloth. Cloth that rests closer to the body than usual may stay so.
    fn rooms(&mut self) {
        let cut = self.cut.clone();
        // The closest points of the body to each guide point, one for each
        // limb.
        let starts: Vec<[u16; LIMBS]> = (self.guide.iter())
            .map(|p| {
                let mut best = [(f32::MAX, NONE); LIMBS];
                for (middle, _) in &cut.skin.groups {
                    let k = usize::from(*middle);
                    let far = self.skin.place[k].distance_squared(*p);
                    let best = &mut best[usize::from(cut.skin.limb[k])];
                    if far < best.0 {
                        *best = (far, *middle);
                    }
                }
                best.map(|(_, k)| k)
            })
            .collect();
        let mut seeds = Vec::with_capacity(cut.samples.len());
        let mut guide_reach = vec![0.0f32; self.guide.len()];
        for sample in &cut.samples {
            let full = cut.thickness[usize::from(sample.guide)] + ROOM;
            let p = self.prime[sample.prime as usize].place;
            let (mut room, mut rests) = ([full; LIMBS], 0u8);
            let mut near = [NONE; LIMBS];
            let guide = usize::from(sample.guide);
            for limb in 0..LIMBS {
                let start = starts[usize::from(sample.main)][limb];
                if start == NONE {
                    continue;
                }
                let seed = cut.skin.nearest(&self.skin.place, start, p);
                near[limb] = seed;
                let k = usize::from(seed);
                let deep = (self.skin.place[k] - p).dot(self.skin.normal[k]);
                let (far, _) = self.height(&self.skin, guide, k, p);
                if far < full + FAR && deep < self.skin_deep[k] {
                    rests |= 1 << limb;
                    // Cloth that starts inside the body comes out. But it may stay below a
                    // surface that was raised for another pose.
                    room[limb] = full.min(far.max((RESTS - self.skin_up[k]).max(-RAISED)));
                }
            }
            // An arm presses the cloth on top of this one too.
            for limb in (1..3).filter(|&limb| cut.stays_out(guide, limb)) {
                room[limb] += cut.above(guide, LAYER);
            }
            self.sample_room.push(room);
            self.sample_rests.push(rests);
            seeds.push(near);
            let main = usize::from(sample.main);
            guide_reach[main] = guide_reach[main].max(p.distance(self.guide[main]));
            self.sample_layer
                .push(cut.thickness[usize::from(sample.guide)] + LAYER);
        }
        self.guide_reach = (guide_reach.chunks(4))
            .map(|four| f32x4::new(std::array::from_fn(|k| four.get(k).copied().unwrap_or(0.0))))
            .collect();
        // How far the lining lies below each prime point.
        let mut inner = vec![0.0f32; cut.prime.len()];
        let mut below = |prime: u32, height: f32| {
            let inner = &mut inner[prime as usize];
            *inner = inner.max(-height);
        };
        for points in &self.points {
            (points.plain.iter()).for_each(|point| below(point.prime, point.height));
            let primes = (points.turning.iter())
                .flat_map(|own| std::iter::repeat_n(own.prime, own.count as usize));
            for (prime, point) in primes.zip(&points.beside) {
                below(prime, point.offset[2]);
            }
        }
        for (at, prime) in cut.prime.iter().enumerate() {
            let sample = usize::from(prime.sample);
            if prime.sample == NONE {
                continue;
            }
            let full = FINE_ROOM + inner[at];
            let p = self.prime[at].place;
            let (mut room, mut least) = (full, inner[at]);
            let guide = usize::from(cut.samples[sample].guide);
            for (limb, &seed) in seeds[sample].iter().enumerate() {
                if self.sample_rests[sample] >> limb & 1 == 0 {
                    continue;
                }
                let seed = usize::from(cut.skin.nearest(&self.skin.place, seed, p));
                let (far, _) = self.height(&self.skin, guide, seed, p);
                room = room.min(far - SOFT);
                least = least.min(inner[at] - self.skin_up[seed].min(RAISED));
            }
            self.prime[at].room = room.max(least);
            self.prime[at].sag = (MIDDLE * cut.wide[at]).powi(2) / (2.0 * ROUND);
        }
    }
}

/// How far the middle of a drawn triangle is from its three points, as a share of the edge.
pub(super) const MIDDLE: f32 = 0.58;

/// The radius of a leg or of an upper arm, in metres.
const ROUND: f32 = 0.055;

/// Stands for a piece of the line through a limb that is not there.
pub(super) const NO_PIECE: u8 = u8::MAX;

/// The line through the middle of an arm or a leg, with `place` for the place of
/// each joint. The fingers go on from the knuckles, and the toes from the ball of
/// the foot.
pub(super) fn line(axes: &[Vec<(u16, Vec3A)>], place: impl Fn(u16, Vec3A) -> Vec3A) -> Vec<Vec3A> {
    /// How far the fingers of a loose fist and the toes go, in metres.
    const FINGERS: f32 = 0.05;
    let mut line: Vec<Vec3A> = (axes.iter())
        .map(|list| {
            let sum: Vec3A = list.iter().map(|&(bone, rest)| place(bone, rest)).sum();
            sum / list.len() as f32
        })
        .collect();
    if let [.., a, b] = line[..] {
        line.push(b + (b - a).normalize_or_zero() * FINGERS);
    }
    line
}

/// Two directions along the cloth, and its normal.
#[inline]
pub(super) fn axes(normal: Vec3A) -> [Vec3A; 3] {
    let x = normal.any_orthonormal_vector();
    [x, normal.cross(x), normal]
}

/// The nodes that the cloth needs with their parents, the bones among them,
/// and for each node of the skeleton its place among the bones.
type Bones = (Vec<(u16, u32)>, Vec<(u16, Affine3A)>, Vec<u16>);

fn bones(dress: &Dress) -> Result<Bones, String> {
    let count = dress.joints.len();
    let mut used = vec![false; count];
    let mut carries = vec![false; count];
    let mut mark = |mesh: &Skinned| -> Result<(), String> {
        for (joints, weights) in mesh.joints.iter().zip(&mesh.weights) {
            for (&joint, &weight) in joints.iter().zip(weights) {
                if weight > 0.0 {
                    *carries
                        .get_mut(joint as usize)
                        .ok_or("a point hangs on a bone that does not exist")? = true;
                }
            }
        }
        Ok(())
    };
    mark(&dress.skin)?;
    dress.guides.iter().try_for_each(|g| mark(&g.sheet))?;
    dress.fine.iter().try_for_each(|f| mark(&f.mesh))?;
    for (node, &carries) in carries.iter().enumerate() {
        if carries || node == dress.anchor {
            let mut at = Some(node);
            let mut steps = 0;
            while let Some(k) = at.filter(|&k| !used[k]) {
                used[k] = true;
                at = dress.joints[k].parent.filter(|&p| p < count);
                steps += 1;
                if steps > count {
                    return Err("the skeleton has a loop".into());
                }
            }
        }
    }
    let mut place = vec![NONE; count];
    let mut nodes: Vec<(u16, u32)> = Vec::new();
    // A parent mostly comes before its children. The list is walked again
    // until every node has its parent.
    loop {
        let before = nodes.len();
        for node in 0..count {
            if !used[node] || place[node] != NONE {
                continue;
            }
            let parent = match dress.joints[node].parent.filter(|&p| p < count) {
                None => NONE,
                Some(p) if place[p] != NONE => place[p],
                Some(_) => continue,
            };
            place[node] = nodes.len() as u16;
            nodes.push((parent, node as u32));
        }
        if nodes.len() == before {
            break;
        }
    }
    let mut slot = vec![NONE; count];
    let mut bones = Vec::new();
    for node in 0..count {
        if carries[node] {
            let bind = dress.joints[node].bind.unwrap_or(Mat4::IDENTITY);
            slot[node] = bones.len() as u16;
            bones.push((place[node], Affine3A::from_mat4(bind)));
        }
    }
    Ok((nodes, bones, slot))
}

/// The points that stand for the body: the skin, made thicker where a garment
/// lies on it.
fn body(cut: &Cut, dress: &Dress, slot: &[u16]) -> (Field, Loads) {
    let mesh = &dress.skin;
    let count = cut.skin.source.len();
    let mut field = Field {
        group: cut.skin.group.clone(),
        back: vec![Mat3A::IDENTITY; cut.skin.groups.len()],
        bent: vec![[0.0; 2]; cut.skin.groups.len()],
        ..Field::default()
    };
    let mut load = Loads::default();
    let mut normals = vec![Vec3A::ZERO; count];
    let own = &cut.skin.home[..mesh.points.len()];
    for (n, &home) in mesh.normals.iter().zip(own) {
        if home != NONE {
            normals[usize::from(home)] += Vec3A::from(*n);
        }
    }
    for (&i, n) in cut.skin.source.iter().zip(normals) {
        field.place.push(mesh.points[i as usize].into());
        field.normal.push(n.normalize_or(Vec3A::Z));
        load.push(slot, &mesh.joints[i as usize], &mesh.weights[i as usize]);
    }
    cover(cut, dress, &mut field, |_| true);
    (field, load)
}

/// How far the things on top of a guide raised the body, for each point that stands for it. An
/// empty list means that there are none. `bare` is the bare body, and `body` has all of them.
fn on_top(cut: &Cut, dress: &Dress, guide: usize, (bare, body): (&Field, &Field)) -> Vec<f32> {
    let lies_on =
        |k: usize| guide < 8 && dress.on_top.get(k).is_some_and(|on| on >> guide & 1 == 1);
    if !(0..dress.worn.points.len()).any(lies_on) {
        return Vec::new();
    }
    let mut own = Field {
        place: bare.place.clone(),
        normal: bare.normal.clone(),
        ..Field::default()
    };
    cover(cut, dress, &mut own, |k| !lies_on(k));
    (own.place.iter().zip(&body.place).zip(&body.normal))
        .map(|((own, all), normal)| (*all - *own).dot(*normal).max(0.0))
        .collect()
}

/// How far a garment stands off an arm at most, in metres. `line` runs through the middle of the
/// arm. Its first piece has the shoulder and its last two are the hand, so only the others count.
fn stands_off(cut: &Cut, dress: &Dress, bare: &Field, (limb, line): (usize, &[Vec3A])) -> f32 {
    let skin = &cut.skin;
    let homes = &skin.home[dress.skin.points.len()..];
    let on_arm = |home: u16| home != NONE && usize::from(skin.limb[usize::from(home)]) == limb;
    (dress.worn.points.iter().zip(homes))
        .filter(|(_, home)| on_arm(**home))
        .filter_map(|(p, &home)| {
            let p = Vec3A::from(*p);
            let far = |w: &[Vec3A]| on_line(p, [w[0], w[1]]).distance_squared(p);
            let pieces = line.windows(2).map(far).enumerate();
            let (at, _) = pieces.min_by(|a, b| a.1.total_cmp(&b.1))?;
            let home = usize::from(home);
            (at > 0 && at + 3 < line.len())
                .then(|| measure(bare, &skin.patch[home], skin.reach[home], p).0)
        })
        .fold(0.0, f32::max)
}

/// The smooth surface through the points that stand for the body lies a little below some
/// points of the skin and of the garments. It is raised until it covers them. `counts` tells
/// which points of the garments count.
fn cover(cut: &Cut, dress: &Dress, field: &mut Field, counts: impl Fn(usize) -> bool) {
    let mesh = &dress.skin;
    for _ in 0..2 {
        let mut raise = vec![0.0f32; field.place.len()];
        let points = mesh.points.iter().chain(&dress.worn.points);
        for (at, (p, &home)) in points.zip(&cut.skin.home).enumerate() {
            if home == NONE
                || at
                    .checked_sub(mesh.points.len())
                    .is_some_and(|k| !counts(k))
            {
                continue;
            }
            let p = Vec3A::from(*p);
            let patch = &cut.skin.patch[usize::from(home)];
            let reach = cut.skin.reach[usize::from(home)];
            let (far, _) = measure(field, patch, reach, p);
            if far <= 0.0001 || far > WORN {
                continue;
            }
            for &k in patch.iter().take_while(|&&k| k != NONE) {
                let k = usize::from(k);
                let way = p - field.place[k];
                let side = way - way.dot(field.normal[k]) * field.normal[k];
                if side.length_squared() < (0.62 * reach).powi(2) {
                    raise[k] = raise[k].max(far);
                }
            }
        }
        for ((p, n), up) in field.place.iter_mut().zip(&field.normal).zip(&raise) {
            *p += *n * *up;
        }
    }
}

/// Raises the points that stand for the legs until they cover the boots. A sole is wider than the
/// bare foot and has sharp edges, and `cover` leaves out an edge that lies far beside each point. It
/// stuck out by one or two centimetres, and it came through the cloth.
fn cover_boots(cut: &Cut, dress: &Dress, field: &mut Field) {
    /// Each pass raises only the point next to an edge, and its neighbours hold it back.
    const PASSES: usize = 6;
    /// An edge that sticks out less than this does not matter, in metres.
    const LEAST: f32 = 0.001;
    let skin = &cut.skin;
    let homes = &skin.home[dress.skin.points.len()..];
    let on_leg = |home: u16| home != NONE && usize::from(skin.limb[usize::from(home)]) >= 3;
    for _ in 0..PASSES {
        for (p, &home) in (dress.worn.points.iter().zip(homes)).filter(|(_, home)| on_leg(**home)) {
            let p = Vec3A::from(*p);
            let k = usize::from(skin.nearest(&field.place, home, p));
            let (far, _) = measure(field, &skin.patch[k], skin.reach[k], p);
            if far > LEAST && far < WORN {
                let up = field.normal[k] * far;
                field.place[k] += up;
            }
        }
    }
}

impl super::cut::Skin {
    /// The point closest to `p` among the ones that can be reached from
    /// `start` by going closer in each step.
    #[inline]
    pub(super) fn nearest(&self, place: &[Vec3A], start: u16, p: Vec3A) -> u16 {
        walk(&self.near, place, start, p, 24)
    }
}

/// Goes from neighbour to neighbour as long as the next one is closer to `p`.
#[inline]
pub(super) fn walk(near: &[[u16; 8]], place: &[Vec3A], start: u16, p: Vec3A, most: u32) -> u16 {
    let mut at = start;
    let mut far = place[usize::from(at)].distance_squared(p);
    for _ in 0..most {
        let ids = &near[usize::from(at)];
        let [a, b] = far_squared(place, ids, p);
        // Most walks end here at once.
        if a.fast_min(b).simd_ge(f32x4::splat(far)).all() {
            break;
        }
        for (&k, d) in ids.iter().zip([a, b].iter().flat_map(|d| d.to_array())) {
            if d < far {
                (far, at) = (d, k);
            }
        }
    }
    at
}

const _: () = assert!(PATCH.is_multiple_of(4));
