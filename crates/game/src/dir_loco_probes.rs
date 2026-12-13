//! Clean-room glTF 2.0 humanoid importer, retargeter, and 8-way directional
//! locomotion probes (`gltf_anim`, `dir_loco`; `kjk sim probes --only "dir loco"`).

use asset_odyssey::model::{ModelIr, NodeIr};
use bevy::ecs::system::SystemState;
use bevy::prelude::*;
use glam::Quat;

use crate::dir_loco::{DIR_COUNT, DirLoco, DirMotion, LocoPack, bracket_directions};
use crate::gltf_anim::{
    GltfDocument, RetargetOptions, Slot, classify_bone, clean_room_loco_pack,
    detect_single_cycle_length, evaluate_source_slots, retarget_clip, write_glb,
};
use crate::probe_kit::{Checks, check, not_installed};

pub fn probes() -> Checks {
    vec![
        ("GLB binary round-trip and parsing", glb_round_trip()),
        ("universal humanoid bone alias mapping", bone_aliases()),
        (
            "retarget onto male and female KOTOR rigs",
            retarget_kotor_rigs(),
        ),
        ("8-way and 4-way directional bracketing", dir_bracketing()),
        (
            "phase-locked 8-way DirLoco blendspace",
            blendspace_walkthrough(),
        ),
        (
            "real KOTOR keyframe fidelity (source vs retargeted)",
            retarget_keyframe_fidelity(),
        ),
        (
            "world-space foot-slip (zero moonwalking)",
            world_space_foot_slip_detector(),
        ),
        (
            "stride reach, calm cadence, and Turn-in-Place stepping",
            stride_cadence_and_turn_in_place(),
        ),
    ]
}

fn glb_round_trip() -> Result<String, String> {
    let orig = clean_room_loco_pack();
    let bytes = write_glb(&orig);
    let parsed = GltfDocument::from_bytes(&bytes, None)?;
    check(
        parsed.nodes.len() == orig.nodes.len(),
        format!("nodes {} != {}", parsed.nodes.len(), orig.nodes.len()),
    )?;
    check(
        parsed.clips.len() == orig.clips.len(),
        format!("clips {} != {}", parsed.clips.len(), orig.clips.len()),
    )?;
    for (a, b) in orig.clips.iter().zip(&parsed.clips) {
        check(
            a.name == b.name,
            format!("clip name {} != {}", a.name, b.name),
        )?;
        check(
            (a.length - b.length).abs() < 1e-4,
            format!("clip {} length {} != {}", a.name, a.length, b.length),
        )?;
        check(
            a.tracks.len() == b.tracks.len(),
            format!(
                "clip {} tracks {} != {}",
                a.name,
                a.tracks.len(),
                b.tracks.len()
            ),
        )?;
    }
    Ok(format!(
        "{} bytes, {} nodes, {} clips round-tripped",
        bytes.len(),
        parsed.nodes.len(),
        parsed.clips.len()
    ))
}

fn bone_aliases() -> Result<String, String> {
    let cases = [
        ("mixamorig:Hips", Some(Slot::Pelvis)),
        ("mixamorig:Spine2", Some(Slot::SpineUpper)),
        ("mixamorig:LeftUpLeg", Some(Slot::ThighL)),
        ("mixamorig:RightForeArm", Some(Slot::ForearmR)),
        ("pelvis", Some(Slot::Pelvis)),
        ("spine_01", Some(Slot::SpineLower)),
        ("spine_05", Some(Slot::SpineUpper)),
        ("clavicle_l", Some(Slot::CollarL)),
        ("upperarm_r", Some(Slot::UpperArmR)),
        ("calf_l", Some(Slot::ShinL)),
        ("DEF-thigh.L", Some(Slot::ThighL)),
        ("DEF-shin.R", Some(Slot::ShinR)),
        ("DEF-upper_arm.L", Some(Slot::UpperArmL)),
        ("pelvis_g", Some(Slot::Pelvis)),
        ("torsoupr_g", Some(Slot::SpineUpper)),
        ("upperarm_twist_01_l", None),
        ("ik_foot_l", None),
        ("LeftToeBase", None),
    ];
    for (name, expected) in cases {
        let got = classify_bone(name);
        check(
            got == expected,
            format!("'{name}': got {got:?}, expected {expected:?}"),
        )?;
    }
    Ok(format!("{} bone aliases verified", cases.len()))
}

/// Builds a synthetic KOTOR humanoid `ModelIr` (`female = true` offsets collars
/// off-spine by 7.7 cm, matching KOTOR's female skeleton).
fn synthetic_kotor_humanoid(female: bool) -> ModelIr {
    let mut model =
        crate::course::model_of(if female { "pfbam_syn" } else { "pmbam_syn" }, Vec::new());
    let base = model.nodes[0].clone();
    let mut push = |name: &str, parent: usize, t: [f32; 3]| -> usize {
        let idx = model.nodes.len();
        model.nodes.push(NodeIr {
            name: name.to_string(),
            parent: Some(parent),
            translation: t,
            animated: true,
            ..base.clone()
        });
        idx
    };
    // Mirror real KOTOR's sibling hierarchy: `rootdummy` carries vertical root
    // travel for both `pelvis_g` (legs) and `torso_g` (upper body).
    let rootdummy = push("rootdummy", 0, [0.0, 0.0, 0.96]);
    let pelvis = push("pelvis_g", rootdummy, [0.0, 0.0, 0.0]);
    let torso = push("torso_g", rootdummy, [0.0, 0.0, 0.16]);
    let chest = push("torsoupr_g", torso, [0.0, 0.0, 0.24]);
    let neck = push("neck_g", chest, [0.0, 0.0, 0.18]);
    let _head = push("head_g", neck, [0.0, 0.0, 0.10]);

    let collar_x = if female { 0.077 } else { 0.01 };
    let lcol = push("lcollar_g", chest, [-collar_x, 0.0, 0.12]);
    let lbic = push("lbicep_g", lcol, [-0.12, 0.0, -0.02]);
    let lfor = push("lforearm_g", lbic, [-0.20, 0.0, -0.18]);
    let _lhnd = push("lhand_g", lfor, [-0.18, 0.0, -0.15]);

    let rcol = push("rcollar_g", chest, [collar_x, 0.0, 0.12]);
    let rbic = push("rbicep_g", rcol, [0.12, 0.0, -0.02]);
    let rfor = push("rforearm_g", rbic, [0.20, 0.0, -0.18]);
    let _rhnd = push("rhand_g", rfor, [0.18, 0.0, -0.15]);

    let lth = push("lthigh_g", pelvis, [-0.10, 0.0, -0.04]);
    let lsh = push("lshin_g", lth, [0.0, 0.0, -0.43]);
    let _lft = push("lfoot_g", lsh, [0.0, 0.0, -0.41]);

    let rth = push("rthigh_g", pelvis, [0.10, 0.0, -0.04]);
    let rsh = push("rshin_g", rth, [0.0, 0.0, -0.43]);
    let _rft = push("rfoot_g", rsh, [0.0, 0.0, -0.41]);
    model
}

fn retarget_kotor_rigs() -> Result<String, String> {
    let bytes = write_glb(&clean_room_loco_pack());
    let doc = GltfDocument::from_bytes(&bytes, None)?;
    let run_f = doc
        .clips
        .iter()
        .find(|c| c.name == "run_f")
        .ok_or("missing run_f")?;
    let run_l = doc
        .clips
        .iter()
        .find(|c| c.name == "run_l")
        .ok_or("missing run_l")?;

    let mut summary = Vec::new();
    for (label, female) in [("male", false), ("female", true)] {
        let model = synthetic_kotor_humanoid(female);
        for clip in [run_f, run_l] {
            let ir = retarget_clip(&doc, clip, &model, RetargetOptions::default())?;
            check(
                ir.tracks.len() >= 15,
                format!("{label}/{}: only {} tracks", clip.name, ir.tracks.len()),
            )?;
            let mut max_step_deg = 0.0f32;
            for track in &ir.tracks {
                for &(_, pos) in &track.positions {
                    check(
                        pos.iter().all(|v| v.is_finite())
                            && pos[0].abs() < 1e-4
                            && pos[1].abs() < 1e-4,
                        format!(
                            "{label}/{}/{}: bad in-place pos {pos:?}",
                            clip.name, track.node
                        ),
                    )?;
                }
                for pair in track.orientations.windows(2) {
                    let q0 =
                        Quat::from_xyzw(pair[0].1[0], pair[0].1[1], pair[0].1[2], pair[0].1[3]);
                    let q1 =
                        Quat::from_xyzw(pair[1].1[0], pair[1].1[1], pair[1].1[2], pair[1].1[3]);
                    check(
                        q0.is_finite() && (q0.length() - 1.0).abs() < 1e-3,
                        format!("{label}/{}/{}: non-unit quat", clip.name, track.node),
                    )?;
                    max_step_deg = max_step_deg.max(q0.angle_between(q1).to_degrees());
                }
            }
            check(
                max_step_deg < 45.0,
                format!(
                    "{label}/{}: quaternion jump {max_step_deg:.1} deg",
                    clip.name
                ),
            )?;
            summary.push(format!(
                "{label}/{}={}t/{:.1}deg",
                clip.name,
                ir.tracks.len(),
                max_step_deg
            ));
        }
    }
    Ok(summary.join(", "))
}

fn dir_bracketing() -> Result<String, String> {
    let all8 = [true; DIR_COUNT];
    // Exact forward -> slot 0 weight 1.0
    let (d, n) = bracket_directions(0.0, all8);
    check(
        n == 1 && d[0].0 == 0 && (d[0].1 - 1.0).abs() < 1e-4,
        format!("fwd {d:?}"),
    )?;
    // Midpoint 22.5 deg -> 50% F (0), 50% FL (1)
    let (d, n) = bracket_directions(22.5f32.to_radians(), all8);
    check(
        n == 2 && (d[0].1 + d[1].1 - 1.0).abs() < 1e-4 && (d[0].1 - 0.5).abs() < 0.02,
        format!("22.5 deg {d:?}"),
    )?;
    // 4-cardinal fallback pack (F, L, B, R only) at 45 deg -> 50% F (0) + 50% L (2)
    let card4 = [true, false, true, false, true, false, true, false];
    let (d, n) = bracket_directions(45.0f32.to_radians(), card4);
    check(
        n == 2 && (d[0].1 + d[1].1 - 1.0).abs() < 1e-4 && (d[0].1 - 0.5).abs() < 0.02,
        format!("card4 45 deg {d:?}"),
    )?;
    // Wrap around +/-180 deg (-157.5 deg -> 50% B (4) + 50% BR (5))
    let (d, n) = bracket_directions((-157.5f32).to_radians(), all8);
    check(
        n == 2 && (d[0].1 + d[1].1 - 1.0).abs() < 1e-4 && (d[0].1 - 0.5).abs() < 0.02,
        format!("-157.5 deg {d:?}"),
    )?;
    Ok("8-way, 4-way fallback, and +-180 wrap exact".into())
}

fn blendspace_walkthrough() -> Result<String, String> {
    let pack = LocoPack::load("clean_room")?;
    let model = synthetic_kotor_humanoid(false);
    let clips = pack.retarget_for(&model);
    check(!clips.is_empty(), "empty retargeted clips".into())?;

    let mut world = World::new();
    let nodes: Vec<Entity> = model
        .nodes
        .iter()
        .map(|n| {
            let [x, y, z, w] = n.rotation;
            world
                .spawn(
                    Transform::from_translation(Vec3::from_array(n.translation))
                        .with_rotation(Quat::from_xyzw(x, y, z, w)),
                )
                .id()
        })
        .collect();
    let mut dl =
        DirLoco::bound_ir(&model, &clips, &nodes).ok_or("DirLoco::bound_ir returned None")?;

    let lfoot_idx = model.node_index("lfoot_g").ok_or("missing lfoot_g")?;
    let rfoot_idx = model.node_index("rfoot_g").ok_or("missing rfoot_g")?;
    let pelvis_idx = model.node_index("pelvis_g").ok_or("missing pelvis_g")?;
    let torso_idx = model.node_index("torso_g").ok_or("missing torso_g")?;
    let rest_z_of = |start: usize| -> f32 {
        let mut z = 0.0f32;
        let mut cur = Some(start);
        while let Some(idx) = cur {
            z += model.nodes[idx].translation[2];
            cur = model.nodes[idx].parent;
        }
        z
    };
    let rest_ankle_z = rest_z_of(lfoot_idx);
    let rest_waist_gap = rest_z_of(torso_idx) - rest_z_of(pelvis_idx);
    let mut strafe_l_seen = false;
    let mut back_seen = false;
    let mut max_clips = 0usize;
    let mut min_sole_mm = f32::INFINITY;
    let mut max_waist_drift_mm = 0.0f32;

    for i in 0..160 {
        let ms = i as f64 * 16.0;
        let (speed, travel_deg, active) = if i < 20 {
            (0.0, 90.0, true) // idle
        } else if i < 55 {
            (5.2, 90.0, true) // run forward (facing 90)
        } else if i < 90 {
            (4.8, 180.0, true) // strafe left (+90 deg off view 90)
        } else if i < 120 {
            (1.4, -90.0, true) // walk backpedal (180 deg off view 90)
        } else if i < 140 {
            (0.0, 90.0, true) // hard stop -> idle
        } else {
            (5.0, 90.0, false) // deactivated -> yields cleanly
        };
        dl.follow(
            DirMotion {
                speed,
                travel_deg,
                view_deg: 90.0,
                active,
            },
            ms,
        );
        let shown = dl.shown();
        max_clips = max_clips.max(shown.len());
        let mut state: SystemState<Query<&mut Transform>> = SystemState::new(&mut world);
        let mut transforms = state.get_mut(&mut world).expect("transforms");
        for (idx, &ent) in nodes.iter().enumerate() {
            if let Ok(mut tr) = transforms.get_mut(ent) {
                let n = &model.nodes[idx];
                tr.translation = Vec3::from_array(n.translation);
                tr.rotation =
                    Quat::from_xyzw(n.rotation[0], n.rotation[1], n.rotation[2], n.rotation[3]);
            }
        }
        for &(anim, at, w) in &shown {
            check((0.0..=1.001).contains(&w), format!("bad blend weight {w}"))?;
            anim.pose_over(at, w, &mut transforms);
            if anim.name() == "run_l" && w > 0.2 {
                strafe_l_seen = true;
            }
            if (anim.name() == "run_b" || anim.name() == "walk_b") && w > 0.2 {
                back_seen = true;
            }
        }
        dl.enforce_floor(&mut transforms);
        if !shown.is_empty() {
            let world_pose = |start: usize, transforms: &Query<&mut Transform>| -> (Vec3, Quat) {
                let mut chain = vec![start];
                let mut cur = start;
                while let Some(p) = model.nodes[cur].parent {
                    chain.push(p);
                    cur = p;
                }
                let mut pos = Vec3::ZERO;
                let mut rot = Quat::IDENTITY;
                for n in chain.into_iter().rev() {
                    let tr = *transforms.get(nodes[n]).expect("node transform");
                    pos += rot * tr.translation;
                    rot = (rot * tr.rotation).normalize();
                }
                (pos, rot)
            };
            let (pel_p, _) = world_pose(pelvis_idx, &transforms);
            let (tor_p, _) = world_pose(torso_idx, &transforms);
            max_waist_drift_mm =
                max_waist_drift_mm.max(((tor_p.z - pel_p.z) - rest_waist_gap).abs() * 1000.0);
            for foot_idx in [lfoot_idx, rfoot_idx] {
                let (pos, rot) = world_pose(foot_idx, &transforms);
                let sole_z = (pos.z - rest_ankle_z)
                    .min(pos.z + (rot * Vec3::new(0.0, 0.17, -rest_ankle_z)).z)
                    .min(pos.z + (rot * Vec3::new(0.0, -0.07, -rest_ankle_z)).z);
                min_sole_mm = min_sole_mm.min(sole_z * 1000.0);
            }
        }
        if i == 80 {
            let face = dl.facing().unwrap_or(0.0);
            check(
                (face - 90.0).abs() < 1.0,
                format!("strafe facing drifted to {face:.1} deg"),
            )?;
        }
    }
    check(
        min_sole_mm >= -0.5,
        format!("feet clipped below floor: min sole {min_sole_mm:.1} mm"),
    )?;
    check(
        max_waist_drift_mm < 0.5,
        format!("pelvis detached vertically from torso by {max_waist_drift_mm:.2} mm"),
    )?;
    check(
        strafe_l_seen,
        "never blended run_l during left strafe".into(),
    )?;
    check(back_seen, "never blended backpedal clip".into())?;
    check(dl.shown().is_empty(), "did not yield when inactive".into())?;
    Ok(format!(
        "strafe_l + backpedal + start/stop verified (max {max_clips} clips, min sole {min_sole_mm:+.1} mm, waist drift {max_waist_drift_mm:.2} mm), yields cleanly"
    ))
}

/// Evaluates `clip` on `model` at time `at` and returns world `(pos, rot)` for
/// every node in `model`.
fn eval_kotor_clip_globals(
    model: &ModelIr,
    clip: &asset_odyssey::anim::AnimationIr,
    at: f32,
) -> Vec<(Vec3, Quat)> {
    let bound = clip.bind(model);
    let scale = if model.animation_scale.abs() > 1e-4 {
        model.animation_scale
    } else {
        1.0
    };
    let locals: Vec<(Vec3, Quat)> = model
        .nodes
        .iter()
        .enumerate()
        .map(|(i, n)| {
            let (p, q) = clip.local(bound[i], (n.translation, n.rotation), scale, at);
            (
                Vec3::from_array(p),
                Quat::from_xyzw(q[0], q[1], q[2], q[3]).normalize(),
            )
        })
        .collect();
    let mut out: Vec<Option<(Vec3, Quat)>> = vec![None; model.nodes.len()];
    fn resolve(
        idx: usize,
        model: &ModelIr,
        locals: &[(Vec3, Quat)],
        out: &mut [Option<(Vec3, Quat)>],
        depth: usize,
    ) -> (Vec3, Quat) {
        if let Some(c) = out[idx] {
            return c;
        }
        if depth > model.nodes.len() {
            return (Vec3::ZERO, Quat::IDENTITY);
        }
        let (lt, lr) = locals[idx];
        let res = match model.nodes[idx].parent {
            Some(p) if p < model.nodes.len() => {
                let (pt, pr) = resolve(p, model, locals, out, depth + 1);
                (pt + pr * lt, (pr * lr).normalize())
            }
            _ => (lt, lr),
        };
        out[idx] = Some(res);
        res
    }
    for i in 0..model.nodes.len() {
        resolve(i, model, &locals, &mut out, 0);
    }
    out.into_iter()
        .map(|v| v.unwrap_or((Vec3::ZERO, Quat::IDENTITY)))
        .collect()
}

/// Compares source glTF skeleton keyframes against retargeted REAL KOTOR 1
/// skeletons (`p_carthb` male and `pfbam` female) across every major bone
/// segment (spine, upper arms, forearms, thighs, shins, wrists).
///
/// Uses `KJK_LOCO_PACK` when set, otherwise `clean_room`. When
/// `KJK_KEYFRAME_DUMP=<path.json>` is set, writes all source + retargeted 3D
/// joint coordinates for visual overlay rendering.
fn retarget_keyframe_fidelity() -> Result<String, String> {
    let Some(index) = crate::k1_index() else {
        return Ok(not_installed(vfs::Game::Kotor1));
    };
    let resolver = crate::k1_open(&index, None)?;
    let spec = std::env::var("KJK_LOCO_PACK")
        .ok()
        .filter(|s| !s.trim().is_empty() && !s.eq_ignore_ascii_case("off"))
        .unwrap_or_else(|| "clean_room".to_string());
    let pack = LocoPack::load(&spec)?;

    let bodies = ["pmbcm", "pfbam"];
    let segs: [(&str, Slot, Slot); 9] = [
        ("spine", Slot::Pelvis, Slot::Neck),
        ("arm_u_l", Slot::UpperArmL, Slot::ForearmL),
        ("arm_l_l", Slot::ForearmL, Slot::HandL),
        ("arm_u_r", Slot::UpperArmR, Slot::ForearmR),
        ("arm_l_r", Slot::ForearmR, Slot::HandR),
        ("leg_u_l", Slot::ThighL, Slot::ShinL),
        ("leg_l_l", Slot::ShinL, Slot::FootL),
        ("leg_u_r", Slot::ThighR, Slot::ShinR),
        ("leg_l_r", Slot::ShinR, Slot::FootR),
    ];
    let fracs = [0.0f32, 0.25, 0.50, 0.75];

    let mut worst_spine = 0.0f32;
    let mut worst_arm = 0.0f32;
    let mut worst_leg = 0.0f32;
    let mut worst_wrist = 0.0f32;
    let mut dump_entries = Vec::new();
    let mut tested_clips = 0usize;

    for body_name in bodies {
        let Some(model) = crate::viewer::model(&resolver, body_name)? else {
            return Err(format!("{body_name}: model not found"));
        };
        let rest_globals = eval_kotor_clip_globals(
            &model,
            &asset_odyssey::anim::AnimationIr {
                name: "rest".into(),
                length: 0.0,
                transition: 0.0,
                root: None,
                tracks: Vec::new(),
                settings: Vec::new(),
                events: Vec::new(),
            },
            0.0,
        );
        let k_slot = |s: Slot| model.node_index(s.kotor_name());

        for (doc, entries) in &pack.sources {
            for (label, clip_idx) in entries {
                if !matches!(
                    label.as_str(),
                    "idle" | "walk_f" | "run_f" | "run_l" | "run_r" | "walk_b" | "run_b"
                ) {
                    continue;
                }
                let clip = &doc.clips[*clip_idx];
                let ir = retarget_clip(doc, clip, &model, RetargetOptions::default())?;
                let single_len = detect_single_cycle_length(doc, clip);
                tested_clips += 1;

                // Source rest slots for relative wrist delta comparison.
                let src_rest = evaluate_source_slots(
                    doc,
                    &crate::gltf_anim::GltfClip {
                        name: "rest".into(),
                        length: 0.0,
                        tracks: Vec::new(),
                    },
                    0.0,
                );

                let mut kf_json = Vec::new();
                for &f in &fracs {
                    let t = f * single_len;
                    let src = evaluate_source_slots(doc, clip, t);
                    let kot = eval_kotor_clip_globals(&model, &ir, t);

                    let mut seg_errs = serde_json::Map::new();
                    for &(sname, a, b) in &segs {
                        let (Some(&(sa, _)), Some(&(sb, _)), Some(ka), Some(kb)) =
                            (src.get(&a), src.get(&b), k_slot(a), k_slot(b))
                        else {
                            continue;
                        };
                        let sv = (sb - sa).normalize_or_zero();
                        let kv = (kot[kb].0 - kot[ka].0).normalize_or_zero();
                        let deg = sv.dot(kv).clamp(-1.0, 1.0).acos().to_degrees();
                        seg_errs.insert(sname.to_string(), serde_json::json!(deg));
                        if sname == "spine" {
                            worst_spine = worst_spine.max(deg);
                        } else if sname.starts_with("arm") {
                            worst_arm = worst_arm.max(deg);
                        } else {
                            worst_leg = worst_leg.max(deg);
                        }
                    }

                    // Relative wrist rotation fidelity (catches contorted hands!).
                    for (fore, hand) in
                        [(Slot::ForearmL, Slot::HandL), (Slot::ForearmR, Slot::HandR)]
                    {
                        if let (
                            Some(&(_, sf_r)),
                            Some(&(_, sh_r)),
                            Some(&(_, sf_a)),
                            Some(&(_, sh_a)),
                            Some(kf),
                            Some(kh),
                        ) = (
                            src_rest.get(&fore),
                            src_rest.get(&hand),
                            src.get(&fore),
                            src.get(&hand),
                            k_slot(fore),
                            k_slot(hand),
                        ) {
                            let s_rel_rest = sf_r.inverse() * sh_r;
                            let s_rel_anim = sf_a.inverse() * sh_a;
                            let s_delta_ang = s_rel_rest.angle_between(s_rel_anim).to_degrees();
                            let k_rel_rest = rest_globals[kf].1.inverse() * rest_globals[kh].1;
                            let k_rel_anim = kot[kf].1.inverse() * kot[kh].1;
                            let k_delta_ang = k_rel_rest.angle_between(k_rel_anim).to_degrees();
                            worst_wrist = worst_wrist.max((s_delta_ang - k_delta_ang).abs());
                        }
                    }

                    if body_name == "pmbcm" {
                        let mut src_pts = serde_json::Map::new();
                        let mut kot_pts = serde_json::Map::new();
                        for &sl in Slot::ALL {
                            if let Some(&(p, _)) = src.get(&sl) {
                                src_pts.insert(
                                    sl.kotor_name().to_string(),
                                    serde_json::json!(p.to_array()),
                                );
                            }
                            if let Some(ki) = k_slot(sl) {
                                kot_pts.insert(
                                    sl.kotor_name().to_string(),
                                    serde_json::json!(kot[ki].0.to_array()),
                                );
                            }
                        }
                        kf_json.push(serde_json::json!({
                            "frac": f,
                            "t": t,
                            "src": src_pts,
                            "kotor": kot_pts,
                            "errs_deg": seg_errs,
                        }));
                    }
                }
                if body_name == "pmbcm" {
                    dump_entries.push(serde_json::json!({
                        "clip": label,
                        "raw_len": clip.length,
                        "baked_len": ir.length,
                        "keyframes": kf_json,
                    }));
                }
            }
        }
    }

    if let Ok(path) = std::env::var("KJK_KEYFRAME_DUMP")
        && !path.trim().is_empty()
    {
        let payload = serde_json::json!({
            "pack": spec,
            "worst_spine_deg": worst_spine,
            "worst_arm_deg": worst_arm,
            "worst_leg_deg": worst_leg,
            "worst_wrist_deg": worst_wrist,
            "clips": dump_entries,
        });
        let _ = std::fs::write(
            &path,
            serde_json::to_string_pretty(&payload).unwrap_or_default(),
        );
    }

    check(tested_clips > 0, "no clips tested".into())?;
    check(
        worst_spine < 12.0,
        format!("spine chord error too high: {worst_spine:.1} deg"),
    )?;
    check(
        worst_arm < 12.0,
        format!("arm bone direction error too high: {worst_arm:.1} deg"),
    )?;
    check(
        worst_leg < 12.0,
        format!("leg bone direction error too high: {worst_leg:.1} deg"),
    )?;
    check(
        worst_wrist < 12.0,
        format!("wrist kink error too high: {worst_wrist:.1} deg"),
    )?;
    Ok(format!(
        "pack='{spec}' ({tested_clips} body×clips): max err spine={worst_spine:.1}°, arm={worst_arm:.1}°, leg={worst_leg:.1}°, wrist={worst_wrist:.1}°"
    ))
}

/// Gate 1 + Gate 2 adversarial moonwalk detector on real KOTOR 1 `pmbcm`:
/// verifies clip direction/speed audit, advances the character root at real
/// run (5.2 m/s) and walk (1.2 m/s) velocities across forward, strafe L/R,
/// diagonal, and backpedal, and measures world-space stance-foot slip,
/// orientation warp spine counter-rotation, floor clearance, and waist drift.
fn world_space_foot_slip_detector() -> Result<String, String> {
    let Some(index) = crate::k1_index() else {
        return Ok(not_installed(vfs::Game::Kotor1));
    };
    let resolver = crate::k1_open(&index, None)?;
    let Some(model) = crate::viewer::model(&resolver, "pmbcm")? else {
        return Err("pmbcm: model not found".into());
    };
    let spec = std::env::var("KJK_LOCO_PACK")
        .ok()
        .filter(|s| !s.trim().is_empty() && !s.eq_ignore_ascii_case("off"))
        .unwrap_or_else(|| "clean_room".to_string());
    let pack = LocoPack::load(&spec)?;
    let clips = pack.retarget_for(&model);
    check(!clips.is_empty(), format!("pack '{spec}' retargeted empty"))?;

    // Gate 1: Verify every populated run/walk clip's measured direction matches
    // its assigned slot and no slow walk clip occupies a run slot.
    let expected_angles: [f32; DIR_COUNT] = [
        0.0,
        std::f32::consts::FRAC_PI_4,
        std::f32::consts::FRAC_PI_2,
        3.0 * std::f32::consts::FRAC_PI_4,
        std::f32::consts::PI,
        -3.0 * std::f32::consts::FRAC_PI_4,
        -std::f32::consts::FRAC_PI_2,
        -std::f32::consts::FRAC_PI_4,
    ];
    for d in 0..DIR_COUNT {
        if clips.run[d].is_some() {
            let m = clips.run_motion[d];
            if m.stance_samples >= 4 && m.authored_speed_mps >= 0.15 {
                let cos_d = (m.implied_dir_rad - expected_angles[d]).cos();
                check(
                    cos_d >= -0.25,
                    format!(
                        "run[{d}] direction misaligned (implied {:.1}°, expected {:.1}°)",
                        m.implied_dir_rad.to_degrees(),
                        expected_angles[d].to_degrees()
                    ),
                )?;
                check(
                    m.authored_speed_mps >= 1.5,
                    format!("run[{d}] too slow ({:.2} m/s)", m.authored_speed_mps),
                )?;
            }
        }
        if clips.walk[d].is_some() {
            let m = clips.walk_motion[d];
            if m.stance_samples >= 4 && m.authored_speed_mps >= 0.15 {
                let cos_d = (m.implied_dir_rad - expected_angles[d]).cos();
                check(
                    cos_d >= -0.25,
                    format!(
                        "walk[{d}] direction misaligned (implied {:.1}°, expected {:.1}°)",
                        m.implied_dir_rad.to_degrees(),
                        expected_angles[d].to_degrees()
                    ),
                )?;
            }
        }
    }

    let lfoot_idx = model.node_index("lfoot_g").ok_or("missing lfoot_g")?;
    let rfoot_idx = model.node_index("rfoot_g").ok_or("missing rfoot_g")?;
    let pelvis_idx = model.node_index("pelvis_g").ok_or("missing pelvis_g")?;
    let torso_idx = model.node_index("torso_g").ok_or("missing torso_g")?;
    let head_idx = model
        .node_index("neck_g")
        .or_else(|| model.node_index("headhook"))
        .or_else(|| model.node_index("torsoupr_g"))
        .ok_or("missing neck_g/headhook/torsoupr_g")?;

    let rest_globals = eval_kotor_clip_globals(
        &model,
        &asset_odyssey::anim::AnimationIr {
            name: "rest".into(),
            length: 0.0,
            transition: 0.0,
            root: None,
            tracks: Vec::new(),
            settings: Vec::new(),
            events: Vec::new(),
        },
        0.0,
    );
    let rest_ankle_z = [
        rest_globals[lfoot_idx].0.z.max(0.0),
        rest_globals[rfoot_idx].0.z.max(0.0),
    ];
    let rest_foot_rot = [rest_globals[lfoot_idx].1, rest_globals[rfoot_idx].1];
    let rest_waist_gap = rest_globals[torso_idx].0.z - rest_globals[pelvis_idx].0.z;
    let rest_head_rot = rest_globals[head_idx].1;

    let scenarios: [(&str, f32, f32); 7] = [
        ("run_f", 5.21, 90.0),
        ("run_l", 3.12, 180.0),
        ("run_r", 3.12, 0.0),
        ("run_fr", 4.17, 45.0),
        ("run_b", 2.50, -90.0),
        ("walk_l", 1.31, 180.0),
        ("walk_b", 1.05, -90.0),
    ];

    let mut min_sole_mm = f32::INFINITY;
    let mut max_waist_drift_mm = 0.0f32;
    let mut worst_planted_pitch_deg = 0.0f32;
    let mut worst_ankle_jolt_cm = 0.0f32;
    let mut base_run_f_head_err: Option<f32> = None;
    let mut worst_warp_head_delta_deg = 0.0f32;
    let mut parts = Vec::new();
    let view_deg = 90.0f32;
    let dt = 1.0f32 / 60.0;

    for (label, speed, travel_deg) in scenarios {
        let mut world = World::new();
        let nodes: Vec<Entity> = model
            .nodes
            .iter()
            .map(|n| {
                let [x, y, z, w] = n.rotation;
                world
                    .spawn(
                        Transform::from_translation(Vec3::from_array(n.translation))
                            .with_rotation(Quat::from_xyzw(x, y, z, w)),
                    )
                    .id()
            })
            .collect();
        let mut dl =
            DirLoco::bound_ir(&model, &clips, &nodes).ok_or("DirLoco::bound_ir returned None")?;

        let travel_rad = travel_deg.to_radians();
        let travel_dir = Vec2::new(travel_rad.cos(), travel_rad.sin());
        let mut root_world = Vec3::ZERO;
        let mut prev_ankle_world: [Option<Vec3>; 2] = [None; 2];
        let mut prev_planted = [false; 2];
        let mut slip_sum = 0.0f32;
        let mut travel_slip_sum = 0.0f32;
        let mut pitch_sum = 0.0f32;
        let mut slip_samples = 0usize;
        let mut scen_max_jolt_cm = 0.0f32;
        let mut pinned_sum = 0usize;
        let mut active_frames = 0usize;
        let mut last_warp = 0.0f32;
        let mut scen_head_err = 0.0f32;

        for frame in 0..140 {
            let ms = frame as f64 * (dt as f64 * 1000.0);
            if frame > 0 {
                root_world += Vec3::new(travel_dir.x, travel_dir.y, 0.0) * speed * dt;
            }
            dl.follow(
                DirMotion {
                    speed,
                    travel_deg,
                    view_deg,
                    active: true,
                },
                ms,
            );
            let yaw = dl.facing().unwrap_or(view_deg).to_radians();
            let root_rot = Quat::from_rotation_z(yaw - std::f32::consts::FRAC_PI_2);
            let mut state: SystemState<Query<&mut Transform>> = SystemState::new(&mut world);
            let mut transforms = state.get_mut(&mut world).expect("transforms");
            for (idx, &ent) in nodes.iter().enumerate() {
                if let Ok(mut tr) = transforms.get_mut(ent) {
                    let n = &model.nodes[idx];
                    tr.translation = Vec3::from_array(n.translation);
                    tr.rotation =
                        Quat::from_xyzw(n.rotation[0], n.rotation[1], n.rotation[2], n.rotation[3]);
                }
            }
            let shown = dl.shown();
            for &(anim, at, w) in &shown {
                anim.pose_over(at, w, &mut transforms);
            }
            drop(shown);
            dl.apply_post_pose(root_world, yaw, &mut transforms);
            last_warp = dl.warp_deg();

            let model_pose = |start: usize, transforms: &Query<&mut Transform>| -> (Vec3, Quat) {
                let mut chain = vec![start];
                let mut cur = start;
                while let Some(p) = model.nodes[cur].parent {
                    chain.push(p);
                    cur = p;
                }
                let mut pos = Vec3::ZERO;
                let mut rot = Quat::IDENTITY;
                for n in chain.into_iter().rev() {
                    let tr = *transforms.get(nodes[n]).expect("node transform");
                    pos += rot * tr.translation;
                    rot = (rot * tr.rotation).normalize();
                }
                (pos, rot)
            };

            if frame >= 35 && dl.weight() > 0.5 {
                pinned_sum += dl.pinned_feet();
                active_frames += 1;
                let (pel_p, _) = model_pose(pelvis_idx, &transforms);
                let (tor_p, _) = model_pose(torso_idx, &transforms);
                max_waist_drift_mm =
                    max_waist_drift_mm.max(((tor_p.z - pel_p.z) - rest_waist_gap).abs() * 1000.0);

                // Check that chest/head stays facing view (+Y in model space) during orientation warp.
                let (_, head_rot) = model_pose(head_idx, &transforms);
                let head_fwd = (head_rot * rest_head_rot.inverse()) * Vec3::Y;
                let head_yaw_err = head_fwd.x.atan2(head_fwd.y).abs().to_degrees();
                scen_head_err = scen_head_err.max(head_yaw_err);

                for (side, foot_idx) in [lfoot_idx, rfoot_idx].into_iter().enumerate() {
                    let (pos, rot) = model_pose(foot_idx, &transforms);
                    let delta_rot = (rot * rest_foot_rot[side].inverse()).normalize();
                    let sole_z = (pos.z - rest_ankle_z[side])
                        .min(pos.z + (delta_rot * Vec3::new(0.0, 0.17, -rest_ankle_z[side])).z)
                        .min(pos.z + (delta_rot * Vec3::new(0.0, -0.07, -rest_ankle_z[side])).z);
                    min_sole_mm = min_sole_mm.min(sole_z * 1000.0);

                    let ankle_world = root_world + root_rot * pos;
                    let planted = sole_z < 0.015;
                    if planted
                        && prev_planted[side]
                        && let Some(prev_w) = prev_ankle_world[side]
                    {
                        let step_xy = (ankle_world - prev_w).truncate();
                        let v_xy = step_xy / dt;
                        slip_sum += v_xy.length();
                        travel_slip_sum += v_xy.dot(travel_dir);
                        scen_max_jolt_cm = scen_max_jolt_cm.max(step_xy.length() * 100.0);
                        // Toe-up/down pitch of the planted sole relative to flat floor.
                        let sole_fwd = (delta_rot * Vec3::Y).normalize_or(Vec3::Y);
                        pitch_sum += sole_fwd.z.clamp(-1.0, 1.0).asin().abs().to_degrees();
                        slip_samples += 1;
                    }
                    prev_ankle_world[side] = Some(ankle_world);
                    prev_planted[side] = planted;
                }
            } else {
                prev_planted = [false; 2];
                prev_ankle_world = [None; 2];
            }
        }

        if label == "run_b" && clips.run[4].is_none() {
            check(
                dl.weight() < 0.05,
                format!(
                    "run_b without run_b clip did not yield to JA BOTH_RUNBACK1 (weight={:.2})",
                    dl.weight()
                ),
            )?;
            parts.push("run_b=yield->JA".to_string());
            continue;
        }

        check(
            slip_samples >= 5,
            format!("{label}: too few stance samples ({slip_samples})"),
        )?;
        let mean_slip = slip_sum / slip_samples as f32;
        let mean_travel_slip = travel_slip_sum / slip_samples as f32;
        let mean_pitch_deg = pitch_sum / slip_samples as f32;
        worst_planted_pitch_deg = worst_planted_pitch_deg.max(mean_pitch_deg);
        worst_ankle_jolt_cm = worst_ankle_jolt_cm.max(scen_max_jolt_cm);
        let mean_pins = pinned_sum as f32 / active_frames.max(1) as f32;
        parts.push(format!(
            "{label}:{mean_slip:.2}m/s(t={mean_travel_slip:+.2},pit={mean_pitch_deg:.1}°,j={scen_max_jolt_cm:.1}cm,w={last_warp:+.0}°,h={scen_head_err:.0}°,p={mean_pins:.1})"
        ));
        check(
            mean_slip < 0.85 && mean_travel_slip < 0.55,
            format!(
                "{label}: foot slip {mean_slip:.2} m/s (travel={mean_travel_slip:+.2} m/s) | so far: {} | walk_l={:.2}m/s@{:.0}°({:?})",
                parts.join(", "),
                clips.walk_motion[2].authored_speed_mps,
                clips.walk_motion[2].implied_dir_rad.to_degrees(),
                clips.walk[2].as_ref().map(|c| c.name.as_str()),
            ),
        )?;
        if label == "run_f" {
            base_run_f_head_err = Some(scen_head_err);
        } else if last_warp.abs() > 10.0
            && let Some(base) = base_run_f_head_err
        {
            worst_warp_head_delta_deg = worst_warp_head_delta_deg.max((scen_head_err - base).abs());
        }
    }

    check(
        worst_planted_pitch_deg < 10.0,
        format!(
            "planted sole tilted (heel-walking): worst mean pitch {worst_planted_pitch_deg:.1}° ({})",
            parts.join(", ")
        ),
    )?;
    check(
        worst_ankle_jolt_cm < 9.0,
        format!(
            "stance ankle jitter/jolt too high: {worst_ankle_jolt_cm:.1} cm/frame ({})",
            parts.join(", ")
        ),
    )?;
    check(
        min_sole_mm >= -0.5,
        format!("feet clipped floor after IK: min sole {min_sole_mm:.1} mm"),
    )?;
    check(
        max_waist_drift_mm < 0.5,
        format!("waist drift {max_waist_drift_mm:.2} mm"),
    )?;
    check(
        base_run_f_head_err.unwrap_or(0.0) < 26.0,
        format!(
            "forward run upper-torso/neck yaw twist exceeded athletic ceiling: {:.1}° (should stay < 26°)",
            base_run_f_head_err.unwrap_or(0.0)
        ),
    )?;
    check(
        worst_warp_head_delta_deg < 24.0,
        format!(
            "orientation warp counter-rotation drifted head by {worst_warp_head_delta_deg:.1}° ({})",
            parts.join(", ")
        ),
    )?;

    // Regression check 1: `S run -> S walk` re-entry must never leak `run_f`
    // over `walk_b` when exiting `BOTH_RUNBACK1` yield.
    if clips.run[4].is_none() && clips.walk[4].is_some() {
        let mut world = World::new();
        let nodes: Vec<Entity> = model
            .nodes
            .iter()
            .map(|n| {
                let [x, y, z, w] = n.rotation;
                world
                    .spawn(
                        Transform::from_translation(Vec3::from_array(n.translation))
                            .with_rotation(Quat::from_xyzw(x, y, z, w)),
                    )
                    .id()
            })
            .collect();
        let mut dl =
            DirLoco::bound_ir(&model, &clips, &nodes).ok_or("DirLoco::bound_ir returned None")?;
        for f in 0..110 {
            let ms = f as f64 * (dt as f64 * 1000.0);
            let (spd, travel) = if f < 25 {
                (5.2, 90.0) // run_f -> primes run_share = 1.0
            } else if f < 70 {
                (5.2, -90.0) // S run -> yields cleanly to BOTH_RUNBACK1
            } else {
                (1.2, -90.0) // S walk -> re-enters walk_b without run_f leak
            };
            dl.follow(
                DirMotion {
                    speed: spd,
                    travel_deg: travel,
                    view_deg: 90.0,
                    active: true,
                },
                ms,
            );
            if f >= 70 {
                for (anim, _, w) in dl.shown() {
                    check(
                        !(anim.name().contains("run") || anim.name().contains("jog")) || w < 1e-3,
                        format!(
                            "S run -> S walk leaked forward run '{}' (w={w:.2}) at frame {f}",
                            anim.name()
                        ),
                    )?;
                }
            }
        }
    }

    // Regression check 2: direct `A (+90°) -> D (-90°)` reversal arcs cleanly
    // through forward (`0°`), never whipping across the rear `±180°` branch cut.
    {
        let mut world = World::new();
        let nodes: Vec<Entity> = model
            .nodes
            .iter()
            .map(|n| {
                let [x, y, z, w] = n.rotation;
                world
                    .spawn(
                        Transform::from_translation(Vec3::from_array(n.translation))
                            .with_rotation(Quat::from_xyzw(x, y, z, w)),
                    )
                    .id()
            })
            .collect();
        let mut dl =
            DirLoco::bound_ir(&model, &clips, &nodes).ok_or("DirLoco::bound_ir returned None")?;
        for f in 0..90 {
            let ms = f as f64 * (dt as f64 * 1000.0);
            let travel = if f < 40 { 180.0 } else { 0.0 }; // A (+90°) -> D (-90°)
            dl.follow(
                DirMotion {
                    speed: 5.2,
                    travel_deg: travel,
                    view_deg: 90.0,
                    active: true,
                },
                ms,
            );
            if f >= 40 {
                let rel_deg = dl.facts()["rel_dir_deg"].as_f64().unwrap_or(0.0).abs();
                check(
                    rel_deg < 105.0,
                    format!(
                        "A -> D reversal whipped across rear 180° (rel_dir={rel_deg:.1}° at frame {f})"
                    ),
                )?;
            }
        }
    }

    Ok(format!(
        "pack='{spec}': {} | min_sole={min_sole_mm:+.1}mm, warp_chest_delta={worst_warp_head_delta_deg:.1}°",
        parts.join(", ")
    ))
}

/// Verifies analytical Stride Warping forward foot reach, calm direction-aware
/// cadence ceilings, and idle Turn-in-Place deadzone freeze + pivot stepping.
fn stride_cadence_and_turn_in_place() -> Result<String, String> {
    let Some(index) = crate::k1_index() else {
        return Ok(not_installed(vfs::Game::Kotor1));
    };
    let resolver = crate::k1_open(&index, None)?;
    let Some(model) = crate::viewer::model(&resolver, "pmbcm")? else {
        return Err("pmbcm: model not found".into());
    };
    let spec = std::env::var("KJK_LOCO_PACK")
        .ok()
        .filter(|s| !s.trim().is_empty() && !s.eq_ignore_ascii_case("off"))
        .unwrap_or_else(|| "clean_room".to_string());
    let pack = LocoPack::load(&spec)?;
    let clips = pack.retarget_for(&model);
    let lfoot_idx = model.node_index("lfoot_g").ok_or("missing lfoot_g")?;
    let rfoot_idx = model.node_index("rfoot_g").ok_or("missing rfoot_g")?;
    let pelvis_idx = model.node_index("pelvis_g").ok_or("missing pelvis_g")?;
    let dt = 1.0f32 / 60.0;

    let spawn_rig = |world: &mut World| -> Vec<Entity> {
        model
            .nodes
            .iter()
            .map(|n| {
                let [x, y, z, w] = n.rotation;
                world
                    .spawn(
                        Transform::from_translation(Vec3::from_array(n.translation))
                            .with_rotation(Quat::from_xyzw(x, y, z, w)),
                    )
                    .id()
            })
            .collect()
    };
    let reset_rig = |transforms: &mut Query<&mut Transform>, nodes: &[Entity]| {
        for (idx, &ent) in nodes.iter().enumerate() {
            if let Ok(mut tr) = transforms.get_mut(ent) {
                let n = &model.nodes[idx];
                tr.translation = Vec3::from_array(n.translation);
                tr.rotation =
                    Quat::from_xyzw(n.rotation[0], n.rotation[1], n.rotation[2], n.rotation[3]);
            }
        }
    };
    let model_pos = |start: usize, transforms: &Query<&mut Transform>, nodes: &[Entity]| -> Vec3 {
        let mut chain = vec![start];
        let mut cur = start;
        while let Some(p) = model.nodes[cur].parent {
            chain.push(p);
            cur = p;
        }
        let mut pos = Vec3::ZERO;
        let mut rot = Quat::IDENTITY;
        for n in chain.into_iter().rev() {
            let tr = *transforms.get(nodes[n]).expect("node transform");
            pos += rot * tr.translation;
            rot = (rot * tr.rotation).normalize();
        }
        pos
    };

    // 1. Forward run: verify calm cadence (<= 1.65 cyc/s) and forward foot reach ahead of pelvis.
    let mut max_fwd_reach_m = 0.0f32;
    let mut max_fwd_cps = 0.0f32;
    {
        let mut world = World::new();
        let nodes = spawn_rig(&mut world);
        let mut dl =
            DirLoco::bound_ir(&model, &clips, &nodes).ok_or("DirLoco::bound_ir returned None")?;
        let mut root_world = Vec3::ZERO;
        for f in 0..120 {
            let ms = f as f64 * (dt as f64 * 1000.0);
            if f > 0 {
                root_world.y += 5.21 * dt;
            }
            dl.follow(
                DirMotion {
                    speed: 5.21,
                    travel_deg: 90.0,
                    view_deg: 90.0,
                    active: true,
                },
                ms,
            );
            let yaw = dl.facing().unwrap_or(90.0).to_radians();
            let mut state: SystemState<Query<&mut Transform>> = SystemState::new(&mut world);
            let mut transforms = state.get_mut(&mut world).expect("transforms");
            reset_rig(&mut transforms, &nodes);
            let shown = dl.shown();
            for &(anim, at, w) in &shown {
                anim.pose_over(at, w, &mut transforms);
            }
            drop(shown);
            dl.apply_post_pose(root_world, yaw, &mut transforms);
            if f >= 35 {
                max_fwd_cps = max_fwd_cps.max(dl.cadence_cps());
                let pel_y = model_pos(pelvis_idx, &transforms, &nodes).y;
                let lf_y = model_pos(lfoot_idx, &transforms, &nodes).y - pel_y;
                let rf_y = model_pos(rfoot_idx, &transforms, &nodes).y - pel_y;
                max_fwd_reach_m = max_fwd_reach_m.max(lf_y).max(rf_y);
            }
        }
    }
    check(
        max_fwd_cps <= 1.66,
        format!("forward run cadence too frantic: {max_fwd_cps:.2} cyc/s (expected <= 1.65)"),
    )?;
    check(
        max_fwd_reach_m >= 0.25,
        format!(
            "forward run lead foot drops under pelvis: max reach +{:.1} cm (expected >= +25 cm)",
            max_fwd_reach_m * 100.0
        ),
    )?;

    // 2. Idle Turn-in-Place: frozen root inside ±45° deadzone, explicit pivot step past ±45°.
    let mut deadzone_drift_deg = 0.0f32;
    let mut saw_turn_step = false;
    let mut max_step_lift_cm = 0.0f32;
    let mut final_face_err_deg = 0.0f32;
    {
        let mut world = World::new();
        let nodes = spawn_rig(&mut world);
        let mut dl =
            DirLoco::bound_ir(&model, &clips, &nodes).ok_or("DirLoco::bound_ir returned None")?;
        let mut base_ankle_z: Option<f32> = None;
        for f in 0..120 {
            let ms = f as f64 * (dt as f64 * 1000.0);
            let view_deg = if f < 25 {
                90.0
            } else if f < 55 {
                125.0 // +35° inside 45° deadzone -> root MUST stay frozen at 90°
            } else {
                165.0 // +75° past 45° deadzone -> MUST trigger Turn-in-Place pivot step
            };
            dl.follow(
                DirMotion {
                    speed: 0.0,
                    travel_deg: 90.0,
                    view_deg,
                    active: true,
                },
                ms,
            );
            let yaw = dl.facing().unwrap_or(90.0).to_radians();
            let mut state: SystemState<Query<&mut Transform>> = SystemState::new(&mut world);
            let mut transforms = state.get_mut(&mut world).expect("transforms");
            reset_rig(&mut transforms, &nodes);
            let shown = dl.shown();
            for &(anim, at, w) in &shown {
                anim.pose_over(at, w, &mut transforms);
            }
            drop(shown);
            dl.apply_post_pose(Vec3::ZERO, yaw, &mut transforms);

            let lz = model_pos(lfoot_idx, &transforms, &nodes).z;
            let rz = model_pos(rfoot_idx, &transforms, &nodes).z;
            if f == 20 {
                base_ankle_z = Some(lz.min(rz));
            }
            if (25..55).contains(&f) {
                let face = dl.facing().unwrap_or(90.0);
                deadzone_drift_deg = deadzone_drift_deg.max((face - 90.0).abs());
                check(
                    !dl.turning_in_place(),
                    format!("triggered Turn-in-Place inside 45° deadzone at frame {f}"),
                )?;
            }
            if f >= 55 && dl.turning_in_place() {
                saw_turn_step = true;
                if let Some(bz) = base_ankle_z {
                    max_step_lift_cm = max_step_lift_cm.max((lz.max(rz) - bz) * 100.0);
                }
            }
            if f == 119 {
                let face = dl.facing().unwrap_or(90.0);
                final_face_err_deg = (face - 165.0).abs();
            }
        }
    }
    check(
        deadzone_drift_deg < 0.05,
        format!("idle root drifted {deadzone_drift_deg:.2}° inside 45° deadzone"),
    )?;
    check(
        saw_turn_step,
        "Turn-in-Place never triggered past 45° deadzone".into(),
    )?;
    check(
        max_step_lift_cm >= 2.0,
        format!("Turn-in-Place did not lift a foot (max lift {max_step_lift_cm:.1} cm)"),
    )?;
    check(
        final_face_err_deg < 1.0,
        format!("Turn-in-Place did not finish onto target heading (err {final_face_err_deg:.1}°)"),
    )?;

    Ok(format!(
        "pack='{spec}': run_f cadence={max_fwd_cps:.2}cyc/s, lead_reach=+{:.1}cm; Turn-in-Place deadzone_drift={deadzone_drift_deg:.2}°, step_lift={max_step_lift_cm:.1}cm, final_err={final_face_err_deg:.2}°",
        max_fwd_reach_m * 100.0
    ))
}
