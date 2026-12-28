//! A plant's simple form: the same plant with fewer, wider blades and fewer
//! bends in each, for when it is small on the screen.
//!
//! The form is made from the plant's own mesh while the game loads. A mesh
//! made of strips (a pair of points at each step from the root up, then
//! often one tip point) can take one. Any other mesh keeps its full form.
//!
//! - Blades that stand near one another and lean alike make a group of
//!   about `GROUP`. One of them is kept. It is widened until it covers as
//!   much as its whole group did.
//! - A stem that carries seed heads or petals is always kept, and each
//!   stem keeps its own share of what hangs on it.
//! - A kept blade loses the bends that move it by less than a share of its
//!   new width (`BEND_KEPT`).
//! - The kept blades stand more evenly than all of them did, so they overlap
//!   less and would hide more of the ground. They are narrowed until the
//!   plant hides as much as before (`hides`).
//!
//! Each corner of the full form knows its way to its place in the simple
//! form (`ShapeVertex::far`). A dropped blade narrows to a line, a kept one
//! widens, and a lost bend moves onto the straight piece that replaces it.
//! So the full form can change into the simple one little by little, and
//! once it has, the two look the same (`flora_cull` then draws the simple
//! form's few triangles in place of all of them).

use super::ShapeVertex;
use crate::leaf_sheets::{Meshes, SimpleLeaves, Triangles};
use bevy::prelude::*;
use std::collections::HashMap;

/// How many blades one kept blade stands for.
const GROUP: usize = 4;
/// The fewest blades standing on the ground a simple form keeps, and the
/// fewest parts a stem keeps of what hangs on it.
const FEWEST_BLADES: usize = 6;
const FEWEST_HUNG: usize = 3;
/// A bend stays when leaving it out would move the blade by more than this
/// share of a widened blade's width.
const BEND_KEPT: f32 = 0.5;
/// A widened part is at most this share of its length wide. A shorter part,
/// such as a petal, grows longer as well.
const WIDEST: f32 = 0.4;
/// A kept blade grows at most this many times as long.
const TALLEST: f32 = 1.35;
/// The views in which a plant's two forms must hide as much: degrees above
/// the ground, and round the plant.
const HIDING_VIEWS: [(f32, f32); 6] = [
    (12.0, 0.0),
    (12.0, 60.0),
    (12.0, 120.0),
    (35.0, 30.0),
    (35.0, 90.0),
    (35.0, 150.0),
];
/// The squares of `hides`'s grid from the plant's foot to its farthest point.
const HIDING_GRID: usize = 160;
/// How often the kept blades' widths are corrected, and how much more their
/// width has to change than what they hide, because they overlap.
const HIDING_ROUNDS: usize = 3;
const HIDING_POWER: f32 = 1.4;
/// Where a blade's root counts against its tip when blades are grouped.
const ROOT_SHARE: f32 = 0.5;

/// A strip of the simple form: the template corners of its pairs, from the
/// root up, and of its tip.
#[derive(Clone, Debug)]
pub(super) struct Strip {
    pub pairs: Vec<[usize; 2]>,
    pub tip: Option<usize>,
}

/// One plant's simple form.
#[derive(Clone, Debug)]
pub(super) struct SimpleForm {
    pub strips: Vec<Strip>,
    /// The mean width of the full form's blades, in the units of
    /// `ShapeVertex::place`.
    pub blade: f32,
}

/// A strip of the full form.
struct Part {
    /// Each step's two points and the first template corner of each.
    pairs: Vec<[(Vec3, usize); 2]>,
    tip: Option<(Vec3, usize)>,
    /// The number its frond's corners share, and whether it hangs from a
    /// stem (`find_fronds`).
    frond: u32,
    hangs: bool,
}

impl Part {
    /// The middle of each step, then the tip.
    fn middles(&self) -> Vec<Vec3> {
        let mut middles: Vec<Vec3> = self.pairs.iter().map(|[l, r]| 0.5 * (l.0 + r.0)).collect();
        middles.extend(self.tip.map(|t| t.0));
        middles
    }

    /// Half the way across each step, then none at the tip.
    fn halves(&self) -> Vec<Vec3> {
        let mut halves: Vec<Vec3> = self.pairs.iter().map(|[l, r]| 0.5 * (r.0 - l.0)).collect();
        halves.extend(self.tip.map(|_| Vec3::ZERO));
        halves
    }

    fn length(&self) -> f32 {
        self.middles()
            .windows(2)
            .map(|m| m[0].distance(m[1]))
            .sum::<f32>()
            .max(1e-6)
    }

    fn area(&self) -> f32 {
        area(&self.middles(), &self.halves())
    }

    fn end(&self) -> Vec3 {
        self.middles().last().copied().unwrap_or(Vec3::ZERO)
    }

    fn root(&self) -> Vec3 {
        self.middles().first().copied().unwrap_or(Vec3::ZERO)
    }
}

/// How far from its root, along the strip, the middle of its area lies.
fn balance(middles: &[Vec3], halves: &[Vec3]) -> f32 {
    let (mut from, mut sum, mut all) = (0.0, 0.0, 0.0);
    for (m, h) in middles.windows(2).zip(halves.windows(2)) {
        let long = m[0].distance(m[1]);
        let (a, b) = (h[0].length(), h[1].length());
        sum += long * (from * (a + b) + long * (a + 2.0 * b) / 3.0);
        all += long * (a + b);
        from += long;
    }
    sum / all.max(1e-12)
}

/// The area of a strip with these middles and half widths.
fn area(middles: &[Vec3], halves: &[Vec3]) -> f32 {
    middles
        .windows(2)
        .zip(halves.windows(2))
        .map(|(m, h)| m[0].distance(m[1]) * (h[0].length() + h[1].length()))
        .sum()
}

/// The strips of the mesh `template`, whose corners are the file's points
/// `ids`. `None` when a part of it is not a strip.
fn parts_of(template: &[ShapeVertex], ids: &[usize]) -> Option<Vec<Part>> {
    let n = template.len().min(ids.len());
    let mut first_corner = std::collections::BTreeMap::new();
    for (corner, id) in ids.iter().enumerate().take(n) {
        first_corner.entry(*id).or_insert(corner);
    }
    // The points of a strip follow one another in the file, so a part ends
    // where no triangle joins a point to the next ones.
    let mut joined: HashMap<usize, usize> = HashMap::new();
    let mut triangles: HashMap<usize, usize> = HashMap::new();
    for t in ids[..n].as_chunks::<3>().0 {
        let (low, high) = (*t.iter().min()?, *t.iter().max()?);
        if high - low > 3 {
            return None;
        }
        let reach = joined.entry(low).or_insert(high);
        *reach = (*reach).max(high);
        *triangles.entry(low).or_insert(0) += 1;
    }
    let mut parts = Vec::new();
    let mut points = first_corner.keys().copied();
    while let Some(first) = points.next() {
        let (mut last, mut end, mut count) = (first, first, 0);
        loop {
            end = end.max(joined.get(&last).copied().unwrap_or(last));
            count += triangles.get(&last).copied().unwrap_or(0);
            if last >= end {
                break;
            }
            if points.next() != Some(last + 1) {
                return None;
            }
            last += 1;
        }
        let size = last - first + 1;
        if size < 3 || count != size - 2 {
            return None;
        }
        let at = |id: usize| {
            let corner = first_corner[&id];
            (template[corner].place, corner)
        };
        let lead = &template[first_corner[&first]];
        parts.push(Part {
            pairs: (0..size / 2)
                .map(|k| [at(first + 2 * k), at(first + 2 * k + 1)])
                .collect(),
            tip: (size % 2 == 1).then(|| at(last)),
            frond: lead.frond.x.to_bits(),
            hangs: lead.stalk.is_some(),
        });
    }
    (!parts.is_empty()).then_some(parts)
}

/// `members` cut into `groups` groups of about the same number, each of
/// members that lie close together: the longest side of their box is cut
/// again and again.
fn grouped(members: &mut [usize], groups: usize, at: &[[f32; 5]], out: &mut Vec<Vec<usize>>) {
    if groups <= 1 || members.len() <= 1 {
        out.push(members.to_vec());
        return;
    }
    let spread = |axis: usize| {
        let (low, high) = members
            .iter()
            .map(|&m| at[m][axis])
            .fold((f32::MAX, f32::MIN), |(l, h), x| (l.min(x), h.max(x)));
        high - low
    };
    let axis = (0..5)
        .max_by(|&a, &b| spread(a).total_cmp(&spread(b)))
        .unwrap_or(0);
    members.sort_by(|&a, &b| at[a][axis].total_cmp(&at[b][axis]).then(a.cmp(&b)));
    let left = groups / 2;
    let cut = (members.len() * left).div_ceil(groups).max(1);
    let (low, high) = members.split_at_mut(cut);
    grouped(low, left, at, out);
    grouped(high, groups - left, at, out);
}

/// The steps of a strip with these middles that stay: its first and last,
/// and each bend farther than `slack` from the straight piece without it.
fn bends_kept(middles: &[Vec3], slack: f32) -> Vec<usize> {
    fn between(middles: &[Vec3], a: usize, b: usize, slack: f32, out: &mut Vec<usize>) {
        let way = middles[b] - middles[a];
        let off = |k: usize| {
            let from = middles[k] - middles[a];
            let t = (from.dot(way) / way.length_squared().max(1e-12)).clamp(0.0, 1.0);
            from.distance(way * t)
        };
        let Some(far) = (a + 1..b).max_by(|&x, &y| off(x).total_cmp(&off(y))) else {
            return;
        };
        if off(far) > slack {
            between(middles, a, far, slack, out);
            out.push(far);
            between(middles, far, b, slack, out);
        }
    }
    let last = middles.len() - 1;
    let mut kept = vec![0];
    between(middles, 0, last, slack, &mut kept);
    kept.push(last);
    kept
}

/// A blade of the simple form.
struct Kept {
    part: usize,
    /// The steps of the part that stay, and the new middle and half width of
    /// each of its steps.
    steps: Vec<usize>,
    placed: Vec<(Vec3, Vec3)>,
    /// It stands for more blades than itself.
    widened: bool,
}

/// How much a plant of these strips hides of what is behind it, summed over
/// `HIDING_VIEWS`, as squares of a grid whose lines are `1 / HIDING_GRID` of
/// the plant's `size` apart. Each strip is its steps' middles and half widths.
fn hides(strips: impl Iterator<Item = Vec<(Vec3, Vec3)>> + Clone, size: f32) -> usize {
    let across = 2 * HIDING_GRID + 1;
    let mut hidden = 0;
    let mut grid = vec![false; across * across];
    for (up, turn) in HIDING_VIEWS {
        grid.fill(false);
        let (up, turn) = (up.to_radians(), turn.to_radians());
        let right = Vec3::new(turn.cos(), turn.sin(), 0.0);
        let top = Vec3::new(-turn.sin() * up.sin(), turn.cos() * up.sin(), up.cos());
        let seen = |p: Vec3| {
            Vec2::new(p.dot(right), p.dot(top)) * (HIDING_GRID as f32 / size)
                + Vec2::splat(HIDING_GRID as f32)
        };
        for strip in strips.clone() {
            for pair in strip.windows(2) {
                let ((a, ah), (b, bh)) = (pair[0], pair[1]);
                let corners = [seen(a - ah), seen(a + ah), seen(b + bh), seen(b - bh)];
                for t in [[0, 1, 2], [0, 2, 3]] {
                    fill(&mut grid, across, t.map(|k| corners[k]));
                }
            }
        }
        hidden += grid.iter().filter(|full| **full).count();
    }
    hidden
}

/// How much the widened ones of the kept blades `blades` have to change in
/// width for the simple form to hide as much as all of `parts` do.
fn hiding_width(parts: &[Part], blades: &[Kept], size: f32) -> f32 {
    let full = parts
        .iter()
        .map(|p| p.middles().into_iter().zip(p.halves()).collect());
    let before = hides(full, size);
    let mut width = 1.0;
    for _ in 0..HIDING_ROUNDS {
        let simple = blades.iter().map(|b| {
            let wide = if b.widened { width } else { 1.0 };
            b.steps
                .iter()
                .map(|&s| (b.placed[s].0, b.placed[s].1 * wide))
                .collect()
        });
        let after = hides(simple, size);
        width *= (before as f32 / after.max(1) as f32).powf(HIDING_POWER);
    }
    width
}

/// Marks the squares of a grid `across` wide whose middles lie in the
/// triangle `t`.
fn fill(grid: &mut [bool], across: usize, t: [Vec2; 3]) {
    let low = t[0].min(t[1]).min(t[2]).max(Vec2::ZERO);
    let high = t[0]
        .max(t[1])
        .max(t[2])
        .min(Vec2::splat(across as f32 - 1.0));
    for y in low.y as usize..=high.y.max(0.0) as usize {
        for x in low.x as usize..=high.x.max(0.0) as usize {
            let at = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
            let side = |a: Vec2, b: Vec2| (b - a).perp_dot(at - a);
            let sides = [side(t[0], t[1]), side(t[1], t[2]), side(t[2], t[0])];
            if sides.iter().all(|s| *s >= 0.0) || sides.iter().all(|s| *s <= 0.0) {
                grid[y * across + x] = true;
            }
        }
    }
}

/// The simple form of the plant `template`, whose corners are the file's
/// points `ids`, with each corner's way to it (`ShapeVertex::far`). `None`,
/// with nothing changed, when the plant is not made of strips.
pub(super) fn simplify(template: &mut [ShapeVertex], ids: &[usize]) -> Option<SimpleForm> {
    let parts = parts_of(template, ids)?;
    let total: f32 = parts.iter().map(Part::area).sum();
    let blade = total / parts.iter().map(Part::length).sum::<f32>();
    let slack = BEND_KEPT * GROUP as f32 * blade;
    let at: Vec<[f32; 5]> = parts
        .iter()
        .map(|p| {
            let (root, end) = (p.root(), p.end());
            [
                end.x,
                end.y,
                end.z,
                ROOT_SHARE * root.x,
                ROOT_SHARE * root.y,
            ]
        })
        .collect();
    // The stems, the blades with nothing on them, and what hangs on each
    // stem.
    let mut hung: std::collections::BTreeMap<u32, Vec<usize>> = Default::default();
    for (k, part) in parts.iter().enumerate().filter(|(_, p)| p.hangs) {
        hung.entry(part.frond).or_default().push(k);
    }
    let mut groups: Vec<Vec<usize>> = Vec::new();
    let mut loose = Vec::new();
    for (k, part) in parts.iter().enumerate().filter(|(_, p)| !p.hangs) {
        if hung.contains_key(&part.frond) {
            groups.push(vec![k]);
        } else {
            loose.push(k);
        }
    }
    let share = |n: usize, fewest: usize| n.div_ceil(GROUP).max(fewest).min(n);
    if !loose.is_empty() {
        let count = share(loose.len(), FEWEST_BLADES);
        grouped(&mut loose, count, &at, &mut groups);
    }
    for members in hung.values_mut() {
        let count = share(members.len(), FEWEST_HUNG);
        grouped(members, count, &at, &mut groups);
    }

    // Every corner of one point of the file moves the same way.
    let mut far_of: HashMap<usize, Vec3> = HashMap::new();
    let mut blades: Vec<Kept> = Vec::new();
    for group in &groups {
        let area_of_group: f32 = group.iter().map(|&k| parts[k].area()).sum();
        // The one whose tip is nearest to where its group's tips are, each
        // counted by how much its blade covers. So the plant stands as high
        // and as wide as before.
        let mean = group
            .iter()
            .map(|&k| parts[k].end() * parts[k].area())
            .sum::<Vec3>()
            / area_of_group.max(1e-12);
        let kept = group
            .iter()
            .copied()
            .min_by(|&a, &b| {
                let from = |k: usize| parts[k].end().distance_squared(mean);
                from(a).total_cmp(&from(b)).then(a.cmp(&b))
            })
            .unwrap_or(group[0]);
        for &k in group.iter().filter(|&&k| k != kept) {
            for [l, r] in &parts[k].pairs {
                let middle = 0.5 * (l.0 + r.0);
                far_of.insert(ids[l.1], middle - l.0);
                far_of.insert(ids[r.1], middle - r.0);
            }
        }
        let part = &parts[kept];
        let (mut middles, halves) = (part.middles(), part.halves());
        let longer = (area_of_group / (WIDEST * part.length().powi(2)))
            .sqrt()
            .max(1.0);
        let root = part.root();
        for middle in &mut middles {
            *middle = root + (*middle - root) * longer;
        }
        let steps = bends_kept(&middles, slack);
        let pick = |of: &[Vec3]| steps.iter().map(|&s| of[s]).collect::<Vec<_>>();
        // A blade without its middle steps is widest at its root, so its
        // cover sinks. It grows longer until its cover stands as high again.
        // A stem keeps its length, for what hangs on it.
        if group.len() > 1 {
            let sunk = balance(&pick(&middles), &pick(&halves)).max(1e-9);
            let taller = (balance(&middles, &halves) / sunk).clamp(1.0, TALLEST);
            for middle in &mut middles {
                *middle = root + (*middle - root) * taller;
            }
        }
        let wider = area_of_group / area(&pick(&middles), &pick(&halves)).max(1e-12);
        // Each step's new middle and half width: its own where it stays,
        // else its place on the straight piece between the steps that do.
        let mut placed: Vec<(Vec3, Vec3)> = middles
            .iter()
            .zip(&halves)
            .map(|(m, h)| (*m, *h * wider))
            .collect();
        for ends in steps.windows(2) {
            let (a, b) = (ends[0], ends[1]);
            let lengths: Vec<f32> = (a..b)
                .map(|k| middles[k].distance(middles[k + 1]))
                .collect();
            let whole = lengths.iter().sum::<f32>().max(1e-9);
            let mut along = 0.0;
            for k in a + 1..b {
                along += lengths[k - a - 1];
                let t = along / whole;
                placed[k] = (
                    placed[a].0.lerp(placed[b].0, t),
                    placed[a].1.lerp(placed[b].1, t),
                );
            }
        }
        blades.push(Kept {
            part: kept,
            steps,
            placed,
            widened: group.len() > 1,
        });
    }
    // The kept blades may reach farther than any did before.
    let size = template
        .iter()
        .map(|v| v.place.length())
        .chain(
            blades
                .iter()
                .flat_map(|b| b.placed.iter().map(|p| p.0.length())),
        )
        .fold(1e-6f32, f32::max);
    let width = hiding_width(&parts, &blades, size);
    let mut strips = Vec::new();
    for blade in &blades {
        let part = &parts[blade.part];
        let wide = if blade.widened { width } else { 1.0 };
        for ([l, r], (middle, half)) in part.pairs.iter().zip(&blade.placed) {
            far_of.insert(ids[l.1], *middle - *half * wide - l.0);
            far_of.insert(ids[r.1], *middle + *half * wide - r.0);
        }
        if let (Some(tip), Some((middle, _))) = (part.tip, blade.placed.last()) {
            far_of.insert(ids[tip.1], *middle - tip.0);
        }
        strips.push(Strip {
            pairs: blade
                .steps
                .iter()
                .filter_map(|&s| part.pairs.get(s))
                .map(|[l, r]| [l.1, r.1])
                .collect(),
            tip: part.tip.map(|t| t.1),
        });
    }
    for (v, id) in template.iter_mut().zip(ids) {
        v.far = far_of.get(id).copied().unwrap_or(Vec3::ZERO);
    }
    // The strips with the most steps first, so the variants of a plant
    // agree on the number of steps of their first, second and next strip
    // as far as they can (`ShapeIndex`).
    strips.sort_by_key(|s| std::cmp::Reverse((s.pairs.len(), s.tip.is_some())));
    Some(SimpleForm { strips, blade })
}

/// The steps the simple forms of a plant's variants share: for each strip
/// the most pairs any variant has there, and whether any has a tip.
pub(super) fn shared_steps(forms: &[SimpleForm]) -> Vec<(usize, bool)> {
    let most = forms.iter().map(|f| f.strips.len()).max().unwrap_or(0);
    (0..most)
        .map(|k| {
            let own = || forms.iter().filter_map(|f| f.strips.get(k));
            (
                own().map(|s| s.pairs.len()).max().unwrap_or(0),
                own().any(|s| s.tip.is_some()),
            )
        })
        .collect()
}

impl SimpleForm {
    /// That of a plant that keeps its full form.
    pub(super) const NONE: SimpleForm = SimpleForm {
        strips: Vec::new(),
        blade: 0.0,
    };

    /// How many steps its strips have.
    pub(super) fn steps(&self) -> Vec<usize> {
        let of = |s: &Strip| s.pairs.len() - 1 + usize::from(s.tip.is_some());
        self.strips.iter().map(of).collect()
    }

    /// The template corners of the form's corners, laid out by `steps`
    /// (`shared_steps`). A strip with fewer steps than its place holds
    /// repeats its last ones, which draw nothing.
    pub(super) fn corners(&self, steps: &[(usize, bool)]) -> Vec<usize> {
        let mut corners = Vec::new();
        for (k, &(pairs, tip)) in steps.iter().enumerate() {
            let strip = self.strips.get(k);
            let last = strip
                .and_then(|s| s.pairs.last().copied())
                .unwrap_or([0; 2]);
            let own_tip = strip.and_then(|s| s.tip);
            for p in 0..pairs {
                let pair = strip.and_then(|s| s.pairs.get(p)).copied();
                // Past its last pair a strip ends in its tip, if it has one.
                corners.extend(pair.unwrap_or(own_tip.map_or(last, |t| [t; 2])));
            }
            if tip {
                corners.push(own_tip.unwrap_or(last[0]));
            }
        }
        corners
    }
}

/// The triangles of a form laid out by `steps`, as numbers of its corners.
pub(super) fn triangles(steps: &[(usize, bool)]) -> Vec<u32> {
    let mut out = Vec::new();
    let mut first = 0u32;
    for &(pairs, tip) in steps {
        for p in 0..pairs.saturating_sub(1) as u32 {
            let l = first + 2 * p;
            out.extend([l, l + 1, l + 3, l, l + 3, l + 2]);
        }
        let end = first + 2 * pairs as u32;
        if tip && pairs > 0 {
            out.extend([end - 2, end - 1, end]);
        }
        first = end + u32::from(tip);
    }
    out
}

/// A leaf turns simple where it is 4 pixels wide, and a blade where it is 0.3
/// pixels wide (`flora_cull`'s `LEAF_SIMPLE_PX` and `SIMPLE_PX`). So a leaf
/// counts as a blade of this share of its width.
const LEAF_AS_BLADE: f32 = 0.3 / 4.0;

/// Whether the ground's leafy plants, such as ferns, take a simple form.
/// `KJK_FLORA_LEAVES=0` keeps their full form. The ground's blades and the hanging
/// plants do not ask.
fn leafy_plants() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("KJK_FLORA_LEAVES").map_or(true, |on| on.trim() != "0"))
}

/// The simple form of the plant `template` when it is made of leaves
/// (`leaf_sheets`), with each corner's way to it (`ShapeVertex::far`). `None`,
/// with nothing changed, when it is not. Its places are `metres` metres each.
pub(super) fn simplify_leaves(
    template: &mut [ShapeVertex],
    metres: f32,
    simplified: &Meshes,
) -> Option<SimpleForm> {
    if !leafy_plants() {
        return None;
    }
    let places: Vec<[f32; 3]> = template.iter().map(|v| v.place.to_array()).collect();
    let uvs: Vec<[f32; 2]> = template.iter().map(|v| v.uv.to_array()).collect();
    let mesh = Triangles {
        places: &places,
        uvs: &uvs,
    };
    let form = simplified.simplify(mesh, metres);
    if form.triangles.is_empty() {
        return None;
    }
    for (v, moved) in template.iter_mut().zip(&form.moved) {
        v.far = *moved - v.place;
    }
    let mut strips: Vec<Strip> = form
        .strips
        .into_iter()
        .map(|pairs| Strip { pairs, tip: None })
        .collect();
    // As `simplify` sorts them, for the steps the variants share.
    strips.sort_by_key(|strip| std::cmp::Reverse(strip.pairs.len()));
    Some(SimpleForm {
        strips,
        blade: form.wide * LEAF_AS_BLADE,
    })
}

/// The simple form of a mesh of strips that is no plant of the ground, such as
/// hanging grass. `points` are its corners' points in the file. The width is its
/// blades' mean width. `None` when the mesh is not made of strips.
pub fn strips(mesh: Triangles, points: &[usize]) -> Option<SimpleLeaves> {
    let mut template: Vec<ShapeVertex> = (mesh.places.iter().zip(mesh.uvs))
        .map(|(place, uv)| ShapeVertex {
            place: Vec3::from_array(*place),
            sway: 0.0,
            uv: Vec2::from_array(*uv),
            shade: 1.0,
            ground: false,
            top: false,
            normal: None,
            frond: Vec4::ZERO,
            root: Vec3::ZERO,
            stalk: None,
            far: Vec3::ZERO,
        })
        .collect();
    let form = simplify(&mut template, points)?;
    let steps = shared_steps(std::slice::from_ref(&form));
    let corners = form.corners(&steps).into_iter();
    Some(SimpleLeaves {
        corners: corners
            .map(|c| (c as u32, template[c].place + template[c].far))
            .collect(),
        triangles: triangles(&steps),
        strips: Vec::new(),
        moved: Vec::new(),
        wide: form.blade,
    })
}

/// The plant `template`, whose corners are the file's points `ids`, with
/// each corner's way to the simple form, and the simple form's triangles as
/// numbers of the template's corners. `None` when the plant is not made of
/// strips. For the approved tests.
#[doc(hidden)]
pub fn simplified(
    mut template: Vec<ShapeVertex>,
    ids: &[usize],
) -> Option<(Vec<ShapeVertex>, Vec<[usize; 3]>)> {
    let form = simplify(&mut template, ids)?;
    let steps = shared_steps(std::slice::from_ref(&form));
    let corners = form.corners(&steps);
    let triangles = triangles(&steps);
    let drawn = triangles.as_chunks::<3>().0.iter();
    let drawn = drawn.map(|t| t.map(|c| corners[c as usize])).collect();
    Some((template, drawn))
}
