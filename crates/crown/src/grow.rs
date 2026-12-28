//! Grows the thin branches of a crown from a tree's arms toward the places
//! where its twigs stand (space colonization, Runions and others, 2007).
//!
//! The places come from the sheets of leaves of the tree that the crown
//! takes the place of, or from a shape. Each place pulls the nearest wood
//! toward itself, and is reached when wood stands beside it. The branches so
//! share the space between them, and no twig hangs in the air.

use glam::{Quat, Vec3};

use crate::arms::{arms_of, held};
use crate::{Branch, Crown, Dice, Kind, NO_ARM, NO_BRANCH, Twig, Wood};

/// A point of the middle line of the trunk or of an arm.
#[derive(Clone, Copy, Debug)]
pub struct Limb {
    pub at: Vec3,
    pub radius: f32,
    pub parent: Option<usize>,
}

/// Where the leaves stand.
pub enum Shape {
    /// On these triangles.
    Sheets(Vec<[Vec3; 3]>),
    /// In the upper part of an ellipsoid: its middle, its half axes, and how
    /// much of it is hollow, from 0 to 1.
    Dome {
        middle: Vec3,
        half: Vec3,
        hollow: f32,
    },
}

struct Node {
    at: Vec3,
    parent: Option<usize>,
    /// The way it grew.
    way: Vec3,
    /// The radius of the arm, for a point on one.
    arm: Option<f32>,
    /// Whether the arm ends here, and its wood goes on as a bough.
    end: bool,
}

/// The most rounds of growth.
const ROUNDS: usize = 600;
/// A place is reached from this many steps away.
const REACHED: f32 = 1.3;
/// The cosine of the sharpest bend within one step.
const LEAST_BEND: f32 = 0.82;
/// The most that a bough takes over of its arm's radius, in metres. A thicker
/// arm hides where the bough starts.
const THICKEST: f32 = 0.12;
/// How far before its end an arm goes over into a bough, in metres.
const BEFORE_END: f32 = 0.15;
/// The most boughs that an arm divides into at its end.
const FORKS: usize = 3;
/// Places farther than this from an arm's end do not shape its fork, in metres.
const FORK_SEES: f32 = 2.5;
/// Wood thicker than this may be bare, as a radius in metres.
const BARE: f32 = 0.014;

/// Grows the crown of the tree with the arms `limbs`. Each arm goes on at its
/// end as a bough that divides. More boughs leave the arms near the points
/// `ties`, where the old tree had its leaves tied. Without `ties` they leave
/// anywhere.
pub fn grow(limbs: &[Limb], ties: &[Vec3], shape: &Shape, kind: &Kind, seed: u64) -> Crown {
    let mut dice = Dice::new(seed);
    let own = &kind.grow;
    let mut nodes = arms(limbs, own.from_radius_m, own.step_m);
    if !ties.is_empty() && !nodes.is_empty() {
        let from: std::collections::BTreeSet<usize> =
            ties.iter().map(|&tie| nearest(&nodes, 0, tie).0).collect();
        let mut number = 0;
        nodes.retain(|_| {
            number += 1;
            from.contains(&(number - 1))
        });
    }
    let mut places = places(shape, kind, &mut dice);
    settle(&mut places, own.settle);
    let inside = |at: Vec3| {
        limbs
            .iter()
            .any(|limb| limb.at.distance(at) < limb.radius + 0.05)
    };
    places.retain(|&place| !inside(place));
    ends(&mut nodes, limbs, &places, own, &mut dice);
    if nodes.is_empty() {
        return Crown::default();
    }
    let twigs = colonize(&mut nodes, &places, own, &mut dice);
    let mut crown = shaped(nodes, twigs, kind, &mut dice);
    (crown.limbs, crown.arms) = arms_of(limbs, &mut dice);
    for branch in crown
        .branches
        .iter_mut()
        .filter(|branch| branch.parent == NO_BRANCH)
    {
        let on = held(&crown.limbs, branch.foot);
        (branch.arm, branch.on_parent) = (on.arm, on.bend);
    }
    crown
}

/// Points on the middle lines of the arms that branches may leave from, no
/// farther apart than `step`.
fn arms(limbs: &[Limb], thinner: f32, step: f32) -> Vec<Node> {
    let mut nodes = Vec::new();
    for limb in limbs {
        let Some(parent) = limb.parent.map(|parent| limbs[parent]) else {
            continue;
        };
        if limb.radius > thinner {
            continue;
        }
        let way = limb.at - parent.at;
        let pieces = (way.length() / step).ceil().max(1.0) as usize;
        for k in 1..=pieces {
            let share = k as f32 / pieces as f32;
            nodes.push(Node {
                at: parent.at + way * share,
                parent: None,
                way: way.normalize_or(Vec3::Z),
                arm: Some(parent.radius + (limb.radius - parent.radius) * share),
                end: false,
            });
        }
    }
    nodes
}

/// Lowers the places above the middle height by the share `by` of their height
/// over it.
fn settle(places: &mut [Vec3], by: f32) {
    let mean = places.iter().map(|at| at.z).sum::<f32>() / places.len().max(1) as f32;
    for at in places {
        at.z -= by * (at.z - mean).max(0.0);
    }
}

/// Carries every arm on past its end, and divides it toward the places round
/// that end.
fn ends(
    nodes: &mut Vec<Node>,
    limbs: &[Limb],
    places: &[Vec3],
    own: &crate::kind::Grow,
    dice: &mut Dice,
) {
    for (k, limb) in limbs.iter().enumerate() {
        let Some(parent) = limb.parent.map(|parent| limbs[parent]) else {
            continue;
        };
        if limb.radius > own.from_radius_m || limbs.iter().any(|other| other.parent == Some(k)) {
            continue;
        }
        let way = (limb.at - parent.at).normalize_or(Vec3::Z);
        let back = BEFORE_END.min(limb.at.distance(parent.at));
        let share = back / limb.at.distance(parent.at).max(1e-3);
        let ways: Vec<Vec3> = places
            .iter()
            .filter(|place| place.distance(limb.at) < FORK_SEES)
            .map(|&place| (place - limb.at).normalize_or(way))
            .filter(|toward| toward.dot(way) > -0.2)
            .collect();
        if ways.is_empty() {
            continue;
        }
        let mut last = nodes.len();
        nodes.push(Node {
            at: limb.at - way * back,
            parent: None,
            way,
            arm: Some((limb.radius + (parent.radius - limb.radius) * share).min(1.8 * limb.radius)),
            end: true,
        });
        let go_on = |nodes: &mut Vec<Node>, from: usize, way: Vec3| {
            let at = nodes[from].at + way * own.step_m;
            nodes.push(Node {
                at,
                parent: Some(from),
                way,
                arm: None,
                end: false,
            });
            nodes.len() - 1
        };
        for _ in 0..2 {
            last = go_on(nodes, last, way);
        }
        for toward in parted(&ways, FORKS) {
            let mut from = last;
            for step in 1..=3 {
                // It never turns back over its own arm.
                let fork = (way * 0.9 + toward).normalize_or(way);
                let turned = way.lerp(fork, step as f32 / 3.0) + dice.way() * (0.4 * own.wander);
                from = go_on(nodes, from, turned.normalize_or(way));
            }
        }
    }
}

/// At most `most` ways that share the ways `all` between them.
fn parted(all: &[Vec3], most: usize) -> Vec<Vec3> {
    let mut middles = vec![all[0]];
    while middles.len() < most.min(all.len()) {
        // The next one starts as far from the others as it can.
        let lonely = |way: &Vec3| middles.iter().map(|m| m.dot(*way)).fold(-1.0, f32::max);
        let Some(&next) = all.iter().min_by(|a, b| lonely(a).total_cmp(&lonely(b))) else {
            break;
        };
        middles.push(next);
    }
    for _ in 0..8 {
        let mut sums = vec![Vec3::ZERO; middles.len()];
        for way in all {
            let near = (0..middles.len())
                .max_by(|&a, &b| middles[a].dot(*way).total_cmp(&middles[b].dot(*way)));
            sums[near.unwrap_or(0)] += *way;
        }
        for (middle, sum) in middles.iter_mut().zip(sums) {
            *middle = sum.normalize_or(*middle);
        }
    }
    middles
}

/// The places of the twigs, none nearer to another than the kind says.
fn places(shape: &Shape, kind: &Kind, dice: &mut Dice) -> Vec<Vec3> {
    let own = &kind.grow;
    let mut taken = Grid::new(own.apart_m.max(0.02));
    let mut places = Vec::new();
    let mut put = |at: Vec3| {
        if !taken.near(at, own.apart_m) {
            taken.add(at);
            places.push(at);
        }
    };
    match shape {
        Shape::Sheets(triangles) => {
            let area = |t: &[Vec3; 3]| 0.5 * (t[1] - t[0]).cross(t[2] - t[0]).length();
            for t in triangles {
                // A share of a twig becomes one now and then.
                let count = (area(t) * own.twigs + dice.roll()) as usize;
                for _ in 0..count {
                    let (mut u, mut v) = (dice.roll(), dice.roll());
                    if u + v > 1.0 {
                        (u, v) = (1.0 - u, 1.0 - v);
                    }
                    let on = t[0] + (t[1] - t[0]) * u + (t[2] - t[0]) * v;
                    // To the sides more than up and down.
                    let off = dice.way() * Vec3::new(1.0, 1.0, 0.5);
                    put(on + off * (own.spread_m * dice.roll()));
                }
            }
        }
        Shape::Dome {
            middle,
            half,
            hollow,
        } => {
            let volume = std::f32::consts::PI * 4.0 / 3.0 * half.element_product();
            for _ in 0..(volume * own.twigs) as usize {
                let far = dice.between([hollow.powi(3), 1.0]).cbrt();
                let at = dice.way() * far;
                // Below its middle a crown is flat.
                if at.z > -0.25 {
                    put(*middle + at * *half);
                }
            }
        }
    }
    places
}

/// Grows wood toward every place. Gives for each reached place the node
/// beside it and the way from there to the place.
fn colonize(
    nodes: &mut Vec<Node>,
    places: &[Vec3],
    own: &crate::kind::Grow,
    dice: &mut Dice,
) -> Vec<(usize, Vec3)> {
    let mut reached = Vec::new();
    // Each place that is not reached, with the nearest node and its distance.
    let mut open: Vec<(Vec3, usize, f32)> = places
        .iter()
        .map(|&place| {
            let (node, far) = nearest(nodes, 0, place);
            (place, node, far)
        })
        .collect();
    let close = REACHED * own.step_m;
    for _ in 0..ROUNDS {
        open.retain(|&(place, node, far)| {
            let done = far < close;
            if done {
                reached.push((node, place - nodes[node].at));
            }
            !done
        });
        if open.is_empty() {
            break;
        }
        let mut pull: std::collections::BTreeMap<usize, (Vec3, usize)> = Default::default();
        for &(place, node, _) in &open {
            // What an arm's end would grow, the bough that carries it on grows.
            let node = if nodes[node].end { node + 1 } else { node };
            let one = pull.entry(node).or_default();
            one.0 += (place - nodes[node].at).normalize_or_zero();
            one.1 += 1;
        }
        let first_new = nodes.len();
        for (node, (pull, count)) in pull {
            let from = &nodes[node];
            let toward = (pull / count as f32).normalize_or(from.way);
            // Wood that leaves an arm has no way of its own yet.
            let straight = if from.arm.is_some() {
                0.0
            } else {
                own.straight
            };
            let way =
                toward * (1.0 - straight) + from.way * straight + dice.way() * (0.5 * own.wander);
            // Wood does not turn back on itself.
            let mut way = way.normalize_or(toward);
            let bent = way.dot(from.way);
            if from.arm.is_none() && bent < LEAST_BEND {
                way = (way + from.way * (LEAST_BEND - bent + 0.35)).normalize_or(from.way);
            }
            let at = from.at + way * own.step_m;
            nodes.push(Node {
                at,
                parent: Some(node),
                way,
                arm: None,
                end: false,
            });
        }
        for one in &mut open {
            let (node, far) = nearest(nodes, first_new, one.0);
            if far < one.2 {
                (one.1, one.2) = (node, far);
            }
        }
    }
    reached
}

/// The nearest of the nodes from `first` on, and its distance.
fn nearest(nodes: &[Node], first: usize, place: Vec3) -> (usize, f32) {
    let mut best = (first, f32::INFINITY);
    for (k, node) in nodes.iter().enumerate().skip(first) {
        let far = node.at.distance_squared(place);
        if far < best.1 {
            best = (k, far);
        }
    }
    (best.0, best.1.sqrt())
}

/// The grown nodes as branches with their wood, and the twigs on them.
fn shaped(
    mut nodes: Vec<Node>,
    mut reached: Vec<(usize, Vec3)>,
    kind: &Kind,
    dice: &mut Dice,
) -> Crown {
    let own = &kind.grow;
    let count = nodes.len();
    // Wood that carries no twig is taken away.
    let mut used = vec![false; count];
    for &(node, _) in &reached {
        let mut at = Some(node);
        while let Some(k) = at.filter(|&k| !used[k]) {
            used[k] = true;
            at = nodes[k].parent;
        }
    }
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); count];
    for (k, node) in nodes.iter().enumerate() {
        if let Some(parent) = node.parent.filter(|_| used[k]) {
            children[parent].push(k);
        }
    }
    // The thickness, from the tips down. A node stands after its parent.
    let mut radius = vec![own.thin_m; count];
    for k in (0..count).rev() {
        let carried: f32 = children[k].iter().map(|&c| radius[c].powf(own.pipe)).sum();
        // A long branch gets a little thicker by itself.
        radius[k] = (carried + (0.12 * own.thin_m).powf(own.pipe))
            .powf(1.0 / own.pipe)
            .max(own.thin_m);
    }
    for _ in 0..3 {
        let before: Vec<Vec3> = nodes.iter().map(|node| node.at).collect();
        for k in 0..count {
            let (Some(parent), Some(&child)) = (nodes[k].parent, children[k].first()) else {
                continue;
            };
            nodes[k].at = before[k] * 0.5 + (before[parent] + before[child]) * 0.25;
        }
    }
    // Every piece of wood sets off a little aside from the one before.
    for node in nodes.iter_mut().filter(|node| node.arm.is_none()) {
        let aside = dice.way().reject_from(node.way.normalize_or(Vec3::Z));
        node.at += aside * (own.crook * own.step_m);
    }
    let mut has_twig = vec![false; count];
    for &(node, _) in &reached {
        has_twig[node] = true;
    }
    let mut crown = Crown::default();
    // Where each node lies: its branch, and how far along it in metres.
    let mut place_of = vec![(NO_BRANCH, 0.0f32); count];
    let mut lengths: Vec<f32> = Vec::new();
    let mut moved = vec![Vec3::ZERO; count];
    // The first nodes of the branches to make: the node it leaves, and its own.
    let mut starts: std::collections::VecDeque<(usize, usize)> = (0..count)
        .filter(|&k| nodes[k].arm.is_some())
        .flat_map(|k| children[k].iter().map(move |&c| (k, c)))
        .collect();
    while let Some((leaves, first)) = starts.pop_front() {
        let mut line = vec![leaves, first];
        while let Some(&next) = children[line[line.len() - 1]]
            .iter()
            .max_by(|&&a, &&b| radius[a].total_cmp(&radius[b]))
        {
            let last = line[line.len() - 1];
            starts.extend(
                children[last]
                    .iter()
                    .filter(|&&c| c != next)
                    .map(|&c| (last, c)),
            );
            line.push(next);
        }
        let mut far = vec![0.0f32];
        for pair in line.windows(2) {
            far.push(far[far.len() - 1] + nodes[pair[0]].at.distance(nodes[pair[1]].at));
        }
        let length = far[far.len() - 1].max(1e-3);
        // A thin branch that runs on without twigs or side branches looks like
        // a wire, so it gets twigs of its own.
        let mut covered = 0.0;
        for (&node, &far) in line.iter().zip(&far).skip(1) {
            if has_twig[node] || children[node].len() > 1 || radius[node] > BARE {
                covered = far;
            } else if far - covered > own.bare_m {
                let aside = dice
                    .way()
                    .reject_from(nodes[node].way.normalize_or(Vec3::Z));
                reached.push((node, aside));
                covered = far;
            }
        }
        let branch = crown.branches.len() as u32;
        let (parent, on_parent) = place_of[leaves];
        for (&node, &far) in line.iter().zip(&far).skip(1) {
            place_of[node] = (branch, far);
        }
        // It moves with the branch that it leaves, and hangs a little under
        // its own weight.
        for (&node, &far) in line.iter().zip(&far).skip(1) {
            let sag = own.sag * far * far / (1.0 + far);
            moved[node] = moved[leaves] - Vec3::Z * sag;
            nodes[node].at += moved[node];
        }
        let wood = wood(&line, &far, length, branch, &mut nodes, &radius);
        let foot = nodes[leaves].at;
        crown.branches.push(Branch {
            parent,
            on_parent: match parent {
                NO_BRANCH => 0.0,
                parent => (on_parent / lengths[parent as usize]).min(1.0),
            },
            arm: NO_ARM,
            foot,
            reach: nodes[line[line.len() - 1]].at - foot,
            gives: kind.wind.branch_deg.to_radians() * (0.4 + length).min(3.0),
            dice: dice.roll(),
        });
        lengths.push(length);
        crown.wood.extend(wood);
    }
    let sway = |node: usize| {
        let (branch, far) = place_of[node];
        (branch, (far / lengths[branch as usize]).min(1.0))
    };
    let models = kind.twig.models.max(1);
    for (node, toward) in reached {
        // A place beside an arm itself has no branch of its own to hang on.
        if place_of[node].0 == NO_BRANCH {
            continue;
        }
        let (branch, along) = sway(node);
        let tip = children[node].is_empty();
        let side = toward.normalize_or(nodes[node].way);
        let lean = if tip { 0.6 } else { 1.3 };
        let way = nodes[node].way + side * lean + Vec3::Z * 0.1 + dice.way() * 0.4;
        let way = way.normalize_or(Vec3::Z);
        // Its upper side looks up, more or less.
        let up = (Vec3::Z + dice.way() * 0.7)
            .reject_from(way)
            .normalize_or(way.any_orthonormal_vector());
        let turn = Quat::from_mat3(&glam::Mat3::from_cols(way.cross(up), way, up));
        crown.twigs.push(Twig {
            at: nodes[node].at,
            turn: turn.normalize(),
            scale: 1.0 + kind.twig.vary * (2.0 * dice.roll() - 1.0),
            branch,
            along,
            model: ((dice.roll() * models as f32) as u32).min(models - 1),
            dice: dice.roll(),
        });
    }
    crown
}

/// The wood of one branch, two steps a piece. The nodes between two pieces'
/// ends are moved onto the curve that is drawn there.
fn wood(
    line: &[usize],
    far: &[f32],
    length: f32,
    branch: u32,
    nodes: &mut [Node],
    radius: &[f32],
) -> Vec<Wood> {
    let last = line.len() - 1;
    let mut stops: Vec<usize> = (0..line.len()).step_by(2).collect();
    if stops[stops.len() - 1] != last {
        stops.push(last);
    }
    let places: Vec<Vec3> = line.iter().map(|&node| nodes[node].at).collect();
    let old_way = nodes[line[0]].way;
    let way = |k: usize| {
        let own = (places[(k + 1).min(last)] - places[k.saturating_sub(1)]).normalize_or(Vec3::Z);
        // It leaves what it grows from a little along the old way.
        if k == 0 {
            (own + old_way * 0.8).normalize_or(own)
        } else {
            own
        }
    };
    // A bough comes out of its arm as thick as the arm allows, and gets thin
    // over its first half metre. A branch has a small collar.
    let end = nodes[line[0]].end;
    let arm = nodes[line[0]]
        .arm
        .map(|arm| if end { 0.95 * arm } else { arm.min(THICKEST) });
    let thick = |k: usize| {
        let own = radius[line[k.max(1)]];
        match arm {
            // The end of an arm gets thin over more than half a metre.
            Some(arm) if end => own + (arm - own).max(0.0) * (-(far[k] / 0.42).powf(1.5)).exp(),
            Some(arm) => own + (arm.min(2.4 * own) - own).max(0.0) * (-far[k] / 0.16).exp(),
            None if k == 0 => own * 1.35,
            None => own,
        }
    };
    (stops.windows(2))
        .map(|pair| {
            let (a, b) = (pair[0], pair[1]);
            let long = far[b] - far[a];
            let piece = Wood {
                from: places[a],
                to: places[b],
                // Shorter ways than the piece is long bend it near its ends.
                from_way: way(a) * (0.8 * long),
                to_way: way(b) * (0.8 * long),
                from_radius: thick(a),
                to_radius: thick(b),
                branch,
                from_along: far[a] / length,
                to_along: far[b] / length,
                from_m: far[a],
            };
            for k in a + 1..b {
                nodes[line[k]].at = piece.at((far[k] - far[a]) / long.max(1e-6));
            }
            piece
        })
        .collect()
}

/// Points by the cell they lie in, to ask whether one is near.
struct Grid {
    cell: f32,
    points: std::collections::HashMap<[i32; 3], Vec<Vec3>>,
}

impl Grid {
    fn new(cell: f32) -> Grid {
        Grid {
            cell,
            points: Default::default(),
        }
    }

    fn cell_of(&self, at: Vec3) -> [i32; 3] {
        (at / self.cell).floor().as_ivec3().to_array()
    }

    fn add(&mut self, at: Vec3) {
        self.points.entry(self.cell_of(at)).or_default().push(at);
    }

    fn near(&self, at: Vec3, within: f32) -> bool {
        let [x, y, z] = self.cell_of(at);
        (-1..=1).any(|i| {
            (-1..=1).any(|j| {
                (-1..=1).any(|k| {
                    (self.points.get(&[x + i, y + j, z + k]))
                        .is_some_and(|all| all.iter().any(|p| p.distance(at) < within))
                })
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arm() -> Vec<Limb> {
        (0..20)
            .map(|k| Limb {
                at: Vec3::new(k as f32 * 0.2, 0.0, 3.0),
                radius: 0.2,
                parent: (k > 0).then(|| k - 1),
            })
            .collect()
    }

    /// Every twig stands on its branch, and every branch on its parent.
    #[test]
    fn nothing_hangs_in_the_air() {
        let shape = Shape::Dome {
            middle: Vec3::new(2.0, 0.0, 4.0),
            half: Vec3::new(3.0, 3.0, 1.5),
            hollow: 0.3,
        };
        let crown = grow(&arm(), &[], &shape, &Kind::default(), 7);
        assert!(crown.twigs.len() > 100, "{} twigs", crown.twigs.len());
        let on = |branch: u32, at: Vec3| {
            (crown.wood.iter().filter(|w| w.branch == branch))
                .any(|w| (0..=64).any(|k| w.at(k as f32 / 64.0).distance(at) < 0.004))
        };
        for twig in &crown.twigs {
            assert!(on(twig.branch, twig.at), "{twig:?}");
        }
        assert!(
            crown
                .branches
                .iter()
                .all(|b| b.parent == NO_BRANCH || b.arm == NO_ARM)
        );
        for branch in crown.branches.iter().filter(|b| b.parent != NO_BRANCH) {
            assert!(on(branch.parent, branch.foot), "{branch:?}");
        }
    }
}
