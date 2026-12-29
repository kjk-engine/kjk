//! Writes the poses of a body for the tools that make bodies and garments.
//!
//!     posedump BODY.mdl - OUT auto JA_FOLDER MDL_FOLDER CLIP...
//!
//! A clip is `s_male02:walk@0.35`, a clip of a skeleton file of KOTOR at a
//! time in seconds, or `ja:BOTH_ROLL_F@0.5`, a clip of Jedi Academy.
//!
//! With `auto` a pose is as the game draws it: the clip has played up to this
//! time on a level floor with empty hands, and `body_motion` has corrected
//! the feet, the arms and the bones that no clip moves. With `clip` the feet
//! and the arms stay as the clip has them.
//!
//! OUT.txt names the bones, the poses and the meshes. OUT.bin holds each bone
//! at rest and in every pose as a 4x4 matrix, and then each mesh with its
//! points, the bones and weights of each point, and its triangles. OUT.skin
//! holds the points of all meshes in every pose. All numbers are 32 bits long.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

use asset_ja::rig::{Options, OwnKey, own_keys, retarget_with};
use asset_odyssey::anim::AnimationIr;
use asset_odyssey::model::{MeshIr, ModelIr};
use body_motion::drive::Drive;
use body_motion::feet::{Ground, runs_under};
use body_motion::figure::{Figure, affine};
use body_motion::physique::Physique;
use body_motion::pose::{Joint, Pose, Skeleton, locals};
use body_motion::settle::{Hands, Settle, Stand};
use fmt_ja::animation_cfg::AnimationConfig;
use fmt_ja::ghoul2::{Gla, Glm};
use fmt_odyssey::mdl::Model;
use glam::{Affine3A, Vec3};
use motion_audit::clips::{jedi_academy, kotor};

/// The time between two poses while a clip plays up to a moment (seconds).
const STEP: f32 = 1.0 / 60.0;
/// How long a clip that loops has been running before its start, at least
/// (seconds). It has run once before.
const LEAD: f32 = 0.6;
/// The time between two keys of a clip of Jedi Academy (milliseconds).
const KEYS_MS: f32 = 10.0;

fn read(path: &Path) -> Result<ModelIr, String> {
    let bytes = |path: &Path| std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()));
    let model = Model::parse(&bytes(path)?, &bytes(&path.with_extension("mdx"))?)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(ModelIr::from_model(&model))
}

/// A matrix row by row, as the tools read it.
fn matrix(out: &mut Vec<f32>, at: Affine3A) {
    out.extend(glam::Mat4::from(at).transpose().to_cols_array());
}

/// A clip, and what the corrections have to know about it.
struct Clip {
    ir: AnimationIr,
    looped: bool,
    gait: bool,
    /// How much it was made for this body's own limbs (0 to 1).
    own: f32,
    /// How much the body is on the ground (0 to 1).
    share: f32,
    /// What the body of Jedi Academy does at every key of its clip.
    keys: Vec<OwnKey>,
}

impl Clip {
    /// What the body of Jedi Academy does at a time, between two keys.
    fn key(&self, time: f32) -> Option<OwnKey> {
        let next = (self.keys.partition_point(|key| key.time < time))
            .min(self.keys.len().saturating_sub(1));
        let (a, b) = (self.keys.get(next.saturating_sub(1))?, self.keys.get(next)?);
        let part = ((time - a.time) / (b.time - a.time).max(1e-6)).clamp(0.0, 1.0);
        let mix = |a: f32, b: f32| a + (b - a) * part;
        Some(OwnKey {
            time,
            soles: std::array::from_fn(|s| {
                std::array::from_fn(|p| a.soles[s][p].lerp(b.soles[s][p], part))
            }),
            second: a.second.zip(b.second).map(|(a, b)| mix(a, b)),
            fingers: a.fingers.zip(b.fingers).map(|(a, b)| {
                std::array::from_fn(|side| {
                    std::array::from_fn(|finger| {
                        std::array::from_fn(|joint| {
                            mix(a[side][finger][joint], b[side][finger][joint])
                        })
                    })
                })
            }),
        })
    }
}

/// The joints of a new body in a clip at each of `times`, as the game draws
/// them. The result for one time does not depend on the others.
fn played(body: &ModelIr, physique: &Physique, clip: &Clip, times: &[f32]) -> Vec<Vec<Joint>> {
    let bound = clip.ir.bind(body);
    let at = |time: f32| locals(body, &clip.ir, &bound, time);
    let whole = (clip.ir.length / STEP + 1e-3).floor() as usize + 1;
    let way = if clip.gait {
        let poses: Vec<Vec<Joint>> = (0..whole).map(|i| at(i as f32 * STEP)).collect();
        runs_under(physique, &poses, STEP)
    } else {
        Vec3::ZERO
    };
    let one = |settle: &mut Settle, time: f32, step: f32| {
        let mut pose = Pose::new(&physique.skeleton, at(time));
        let key = clip.key(time);
        let stand = Stand {
            step,
            ground: Ground::runs(way * step),
            share: clip.share,
            own: clip.own,
            soles: key.map(|key| key.soles),
        };
        let hands = Hands {
            own: clip.own,
            both: key.and_then(|key| key.second),
            fingers: key.and_then(|key| key.fingers),
            ..Hands::default()
        };
        settle.settle(physique, &mut pose, stand, hands);
        pose.global
    };
    let mut settle = Settle::default();
    if clip.looped && whole > 2 {
        let lead = ((LEAD / STEP) as usize).clamp(whole - 1, 4 * whole);
        for i in (1..=lead).rev() {
            one(
                &mut settle,
                (whole - 2 - (i - 1) % (whole - 1)) as f32 * STEP,
                STEP,
            );
        }
    }
    let mut order: Vec<usize> = (0..times.len()).collect();
    order.sort_by(|a, b| times[*a].total_cmp(&times[*b]));
    let mut out = vec![Vec::new(); times.len()];
    let mut asked = order.into_iter().peekable();
    let mut step = 0;
    while asked.peek().is_some() {
        let now = step as f32 * STEP;
        let global = one(&mut settle, now, STEP);
        while let Some(&i) = asked.peek() {
            let over = times[i] - now;
            if over > STEP - 1e-4 {
                break;
            }
            asked.next();
            out[i] = if over < 1e-4 {
                global.clone()
            } else {
                one(&mut settle.clone(), times[i], over)
            };
        }
        step += 1;
    }
    out
}

/// The points of a mesh with the nodes at `nodes`, in the order of the file.
/// `Figure` puts the split meshes of a body together and sorts their points.
fn posed(mesh: &MeshIr, nodes: &[Affine3A]) -> Vec<Vec3> {
    let Some(skin) = &mesh.skin else {
        let at = nodes[mesh.node];
        return (mesh.positions.iter())
            .map(|p| at.transform_point3(Vec3::from_array(*p)))
            .collect();
    };
    let bones: Vec<Affine3A> = (skin.joints.iter().zip(&skin.inverse_binds))
        .map(|(&joint, bind)| nodes[joint] * affine(bind))
        .collect();
    (mesh.positions.iter().enumerate())
        .map(|(v, p)| {
            let (slots, weights) = (skin.vertex_joints[v], skin.vertex_weights[v]);
            let sum: f32 = weights.iter().sum();
            (slots.iter().zip(weights))
                .filter(|(_, weight)| *weight > 0.0)
                .map(|(&slot, weight)| {
                    bones[usize::from(slot)].transform_point3(Vec3::from_array(*p)) * (weight / sum)
                })
                .sum()
        })
        .collect()
}

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [body, _, out, how, ja, mdl, asked @ ..] = args.as_slice() else {
        return Err("posedump BODY.mdl - OUT auto|clip JA_FOLDER MDL_FOLDER CLIP...".into());
    };
    let body = read(Path::new(body))?;
    let skeleton = Skeleton::of(&body);
    let drive = Drive::of(&skeleton);
    let physique = Physique::of(&body).filter(|_| how != "clip");
    let figure = Figure::new(body.clone(), |_| true);
    let ja = Path::new(ja);
    let bytes = |name: &str| {
        std::fs::read(ja.join(name)).map_err(|e| format!("{}: {e}", ja.join(name).display()))
    };
    let gla = Gla::parse(&bytes("_humanoid.gla")?).map_err(|e| format!("{e:?}"))?;
    let config = AnimationConfig::parse(&bytes("animation.cfg")?);
    // The soles of the body of Jedi Academy stand above its origin.
    let glm = Glm::parse(&bytes("model.glm")?).map_err(|e| format!("{e:?}"))?;
    let low = (glm.lods.first().into_iter().flatten())
        .flat_map(|surface| surface.positions.iter().map(|p| p[2]))
        .fold(f32::MAX, f32::min);
    let ja_sole = if low == f32::MAX {
        0.0
    } else {
        low * asset_ja::UNIT
    };

    let mut files: BTreeMap<&str, ModelIr> = BTreeMap::new();
    let mut clips: BTreeMap<&str, (Clip, Vec<f32>, Vec<usize>)> = BTreeMap::new();
    for (i, spec) in asked.iter().enumerate() {
        let (clip, at) = spec.rsplit_once('@').ok_or("a clip needs a time")?;
        let at: f32 = at.parse().map_err(|_| format!("{spec}: no time"))?;
        let (file, name) = clip.split_once(':').ok_or("a clip needs a file")?;
        if !clips.contains_key(clip) {
            let found = if file == "ja" {
                let sequence = (config.sequences.iter())
                    .find(|s| s.name.eq_ignore_ascii_case(name))
                    .ok_or_else(|| format!("{clip}: no such clip"))?;
                let (cues, long) = asset_ja::chain(&gla, &[(sequence, 0.0)])
                    .ok_or_else(|| format!("{clip}: no frames"))?;
                let baked = asset_ja::g2::bake(&gla, &cues, long, KEYS_MS, name);
                let options = Options {
                    ja_sole,
                    ..Options::default()
                };
                let mut ir = retarget_with(&body, &gla, &baked, &options);
                // In play the head turns to what it looks at, and not as the
                // clip has it.
                (ir.tracks).retain(|track| !track.node.eq_ignore_ascii_case("headhook"));
                let keys = own_keys(&body, &gla, &baked, &options);
                let kind = jedi_academy(name, false);
                Clip {
                    ir,
                    looped: false,
                    gait: kind.gait,
                    own: 1.0,
                    share: if kind.air { 0.0 } else { 1.0 },
                    keys: keys.unwrap_or(Vec::new()),
                }
            } else {
                if !files.contains_key(file) {
                    files.insert(file, read(&Path::new(mdl).join(format!("{file}.mdl")))?);
                }
                let ir = (files[file].animations.iter())
                    .find(|a| a.name.eq_ignore_ascii_case(name))
                    .ok_or_else(|| format!("{clip}: no such clip"))?;
                let kind = kotor(name);
                Clip {
                    ir: ir.clone(),
                    looped: kind.looped,
                    gait: kind.gait,
                    own: 0.0,
                    share: if kind.air { 0.0 } else { 1.0 },
                    keys: Vec::new(),
                }
            };
            clips.insert(clip, (found, Vec::new(), Vec::new()));
        }
        let entry = clips.get_mut(clip).ok_or("no clip")?;
        entry.1.push(at);
        entry.2.push(i);
    }
    let mut poses: Vec<Vec<Joint>> = vec![Vec::new(); asked.len()];
    for (clip, times, places) in clips.values() {
        let found = match &physique {
            Some(physique) => played(&body, physique, clip, times),
            None => {
                let bound = clip.ir.bind(&body);
                (times.iter())
                    .map(|&at| {
                        let mut pose = Pose::new(&skeleton, locals(&body, &clip.ir, &bound, at));
                        if let Some(drive) = &drive {
                            drive.drive(&mut pose);
                            pose.update();
                        }
                        pose.global
                    })
                    .collect()
            }
        };
        for (pose, &place) in found.into_iter().zip(places) {
            poses[place] = pose;
        }
    }

    let (mut text, mut numbers, mut skins) = (String::new(), Vec::new(), Vec::<f32>::new());
    for node in &body.nodes {
        let up = node.parent.map_or(-1, |p| p as i64);
        let _ = writeln!(text, "node {} {up}", node.name.to_ascii_lowercase());
    }
    for node in figure.rest_nodes() {
        matrix(&mut numbers, node);
    }
    for (spec, global) in asked.iter().zip(&poses) {
        let (clip, at) = spec.rsplit_once('@').ok_or("a clip needs a time")?;
        let at: f32 = at.parse().map_err(|_| format!("{spec}: no time"))?;
        let _ = writeln!(text, "pose {clip} {at:.4} {:.4}", clips[clip].0.ir.length);
        let nodes: Vec<Affine3A> = global.iter().map(|joint| joint.affine()).collect();
        for node in &nodes {
            matrix(&mut numbers, *node);
        }
        for mesh in &body.meshes {
            skins.extend(posed(mesh, &nodes).iter().flat_map(|p| p.to_array()));
        }
    }
    for mesh in &body.meshes {
        let name = &body.nodes[mesh.node].name;
        let _ = writeln!(
            text,
            "mesh {name} {} {}",
            mesh.positions.len(),
            mesh.indices.len()
        );
        let still = affine(&body.nodes[mesh.node].world);
        for p in &mesh.positions {
            let p = Vec3::from_array(*p);
            let p = if mesh.skin.is_some() {
                p
            } else {
                still.transform_point3(p)
            };
            numbers.extend(p.to_array());
        }
        for v in 0..mesh.positions.len() {
            numbers.extend(match &mesh.skin {
                Some(skin) => {
                    skin.vertex_joints[v].map(|slot| skin.joints[usize::from(slot)] as f32)
                }
                None => [mesh.node as f32; 4],
            });
        }
        for v in 0..mesh.positions.len() {
            numbers.extend(match &mesh.skin {
                Some(skin) => skin.vertex_weights[v],
                None => [1.0, 0.0, 0.0, 0.0],
            });
        }
        numbers.extend(mesh.indices.iter().map(|i| *i as f32));
    }
    let bytes = |x: &[f32]| x.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
    for (end, data) in [
        ("txt", text.into_bytes()),
        ("bin", bytes(&numbers)),
        ("skin", bytes(&skins)),
    ] {
        std::fs::write(format!("{out}.{end}"), data).map_err(|e| format!("{out}.{end}: {e}"))?;
    }
    Ok(())
}
