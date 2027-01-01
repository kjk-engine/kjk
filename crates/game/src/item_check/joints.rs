//! The stiff plates on helper joints, such as a knee guard. While a person
//! kneels and kicks, every point of such a plate has to lie where the rule of
//! `tools/equipment/joints.py` puts it.
//!
//! The rule is worked out here a second time, in double precision and in
//! another way than in `character_gen::helper_joints`. The nearest rotation of
//! a mix of bones comes from a search for its quaternion.

use asset_odyssey::model::{Matrix, ModelIr};
use bevy::math::{DMat3, DMat4, DQuat, DVec3, DVec4, Mat4, Vec3};
use character_gen::helper_joints::JointHead;
use serde_json::{Map, Value, json};

use super::{Shop, mm, round};
use crate::remade::Remade;
use crate::scene::to_mat4;
use crate::stow_sweep::clips;

/// The clips that bend the knees and the hips far.
const CLIPS: [&str; 2] = ["kneel", "ja:BOTH_A7_KICK_F"];

/// About how many frames of each clip are measured.
const MOMENTS: usize = 12;

/// How far a point may be from its place, in metres.
const OFF: f64 = 0.001;

/// What was measured of one joint.
#[derive(Default, Clone, Copy)]
struct Seen {
    points: usize,
    /// The largest distance of a point from its place, in metres.
    off: f64,
    /// How far the plate turned against its largest bone, in radians.
    turned: f64,
}

/// Looks at the helper joints of a dressed body. Returns the facts and the
/// faults.
pub(super) fn check(
    shop: &Shop,
    body: &Remade,
) -> Result<(Map<String, Value>, Vec<String>), String> {
    let heads: Vec<&JointHead> = (body.worn.iter())
        .flat_map(|worn| &worn.garment.file.info.joints)
        .collect();
    let (mut facts, mut wrong) = (Map::new(), Vec::new());
    if heads.is_empty() {
        return Ok((facts, wrong));
    }
    let names: Vec<String> = CLIPS.iter().map(ToString::to_string).collect();
    let ir = &body.levels[0].ir;
    let clips = clips(shop.discovery, shop.resolver, ir, &names)?;
    for head in heads {
        let mut own = Map::new();
        for (level, dressed) in body.levels.iter().enumerate() {
            let rule = Rule::new(head, ir, &dressed.ir)?;
            let mut seen = Seen::default();
            for clip in &clips {
                for moment in 0..=MOMENTS {
                    let seconds = clip.length() * moment as f32 / MOMENTS as f32;
                    // A clip that loops starts again at its full length.
                    let (_, worlds) = clip.pose(ir, seconds * 0.999);
                    rule.measure(&dressed.ir, &worlds, &mut seen);
                }
            }
            if level == 0 && seen.points == 0 {
                wrong.push(format!("no point hangs on the joint of {}", head.part));
            }
            if seen.off > OFF {
                wrong.push(format!(
                    "{} lies {:.1} mm beside its place at level {level}",
                    head.part,
                    seen.off * 1e3
                ));
            }
            own.insert(
                format!("level {level}"),
                json!({
                    "points": seen.points,
                    "off mm": mm(seen.off as f32),
                    "turned degrees": round(seen.turned.to_degrees()),
                }),
            );
        }
        facts.insert(head.part.clone(), own.into());
    }
    Ok((facts, wrong))
}

fn double(m: Mat4) -> DMat4 {
    m.as_dmat4()
}

/// The rule for one joint on one detail level.
struct Rule {
    /// The node of the joint.
    node: usize,
    /// The bones, their shares, and what takes a point at rest into the space
    /// of each bone.
    bones: Vec<(usize, f64, DMat4)>,
    middle: DVec3,
}

impl Rule {
    /// `full` is the full model, which has all bones on its meshes.
    fn new(head: &JointHead, full: &ModelIr, ir: &ModelIr) -> Result<Self, String> {
        let node = |name: &str| {
            (ir.node_index(name)).ok_or_else(|| format!("the body has no node {name}"))
        };
        let total: f64 = head.bones.iter().map(|(_, share)| f64::from(*share)).sum();
        let bones = (head.bones.iter())
            .map(|(name, share)| {
                let node = node(name)?;
                Ok((node, f64::from(*share) / total, bind_of(full, node)))
            })
            .collect::<Result<_, String>>()?;
        let [x, y, z] = head.at.map(f64::from);
        Ok(Self {
            node: node(&head.node)?,
            bones,
            // The game has the character's right on X, the front on Y and Z up.
            middle: DVec3::new(-x, z, y),
        })
    }

    /// What the joint does to a point of the body at rest, and how far it
    /// turns against its largest bone.
    fn does(&self, worlds: &[Mat4]) -> (DMat4, f64) {
        let mut mix = DMat4::ZERO;
        let mut most = (0.0, DMat4::IDENTITY);
        for (node, share, bind) in &self.bones {
            let does = double(worlds[*node]) * *bind;
            mix += does * *share;
            if *share > most.0 {
                most = (*share, does);
            }
        }
        let turn = nearest(DMat3::from_mat4(mix));
        let main = nearest(DMat3::from_mat4(most.1));
        let place = mix.transform_point3(self.middle) - turn * self.middle;
        let out = DMat4::from_rotation_translation(turn, place);
        (out, turn.angle_between(main))
    }

    /// Compares every point that hangs on the joint with its place.
    fn measure(&self, ir: &ModelIr, worlds: &[Mat4], seen: &mut Seen) {
        let (does, turned) = self.does(worlds);
        seen.turned = seen.turned.max(turned);
        seen.points = 0;
        for mesh in &ir.meshes {
            let Some(skin) = &mesh.skin else { continue };
            let Some(own) = skin.joints.iter().position(|node| *node == self.node) else {
                continue;
            };
            let host = double(to_mat4(&ir.nodes[mesh.node].world));
            // The game draws a point with these matrices.
            let drawn: Vec<Mat4> = (skin.joints.iter().zip(&skin.inverse_binds))
                .map(|(node, bind): (&usize, &Matrix)| worlds[*node] * to_mat4(bind))
                .collect();
            for (at, point) in mesh.positions.iter().enumerate() {
                let (slots, weights) = (skin.vertex_joints[at], skin.vertex_weights[at]);
                let sum: f32 = weights.iter().sum();
                let part = |k: usize| f64::from(weights[k] / sum);
                let hangs = (0..4).any(|k| weights[k] > 0.0 && usize::from(slots[k]) == own);
                if !hangs {
                    continue;
                }
                let point = Vec3::from_array(*point);
                let rest = host.transform_point3(point.as_dvec3());
                let (mut now, mut wanted) = (DVec3::ZERO, DVec3::ZERO);
                for k in (0..4).filter(|k| weights[*k] > 0.0) {
                    let slot = usize::from(slots[k]);
                    let shown = drawn[slot].transform_point3(point).as_dvec3();
                    now += shown * part(k);
                    wanted += part(k)
                        * match slot == own {
                            true => does.transform_point3(rest),
                            false => shown,
                        };
                }
                seen.points += 1;
                seen.off = seen.off.max(now.distance(wanted));
            }
        }
    }
}

/// The matrix that takes a point of the model at rest into the space of the
/// bone `node`.
fn bind_of(ir: &ModelIr, node: usize) -> DMat4 {
    let own = ir.meshes.iter().find_map(|mesh| {
        let skin = mesh.skin.as_ref()?;
        let slot = skin.joints.iter().position(|joint| *joint == node)?;
        let host = double(to_mat4(&ir.nodes[mesh.node].world));
        Some(double(to_mat4(&skin.inverse_binds[slot])) * host.inverse())
    });
    own.unwrap_or_else(|| double(to_mat4(&ir.nodes[node].world)).inverse())
}

/// The rotation that lies nearest to `m`. Its quaternion is the one that a
/// symmetric matrix of four rows stretches the most (Horn, 1987).
fn nearest(m: DMat3) -> DQuat {
    let [a, b, c] = m.transpose().to_cols_array_2d();
    let rows = DMat4::from_cols(
        DVec4::new(a[0] + b[1] + c[2], c[1] - b[2], a[2] - c[0], b[0] - a[1]),
        DVec4::new(c[1] - b[2], a[0] - b[1] - c[2], a[1] + b[0], a[2] + c[0]),
        DVec4::new(a[2] - c[0], a[1] + b[0], b[1] - a[0] - c[2], b[2] + c[1]),
        DVec4::new(b[0] - a[1], a[2] + c[0], b[2] + c[1], c[2] - a[0] - b[1]),
    );
    // The shift makes the wanted number the largest one in size as well.
    let shift = (0..4)
        .map(|k| rows.col(k).abs().element_sum())
        .fold(0.0, f64::max);
    let mut power = rows + DMat4::IDENTITY * shift;
    // Each square doubles the number of steps of the search.
    for _ in 0..40 {
        power *= power;
        let size = (0..4)
            .map(|k| power.col(k).abs().max_element())
            .fold(0.0, f64::max);
        power *= 1.0 / size;
    }
    let most = (0..4)
        .map(|k| power.col(k))
        .max_by(|a, b| a.length_squared().total_cmp(&b.length_squared()))
        .unwrap_or(DVec4::X);
    let [w, x, y, z] = most.normalize().to_array();
    DQuat::from_xyzw(x, y, z, w)
}
