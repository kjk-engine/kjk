//! Approved tests for external BVH / glTF 2.0 humanoid retargeting onto KOTOR
//! male and female skeletons (`kjk_game::ext_anim`).

use asset_odyssey::anim::posed;
use asset_odyssey::model::{ModelIr, NodeIr, matrix, multiply};
use glam::Quat;
use kjk_game::ext_anim::{Frame, RetargetOptions, bvh, gltf, load_and_retarget, retarget};

/// Builds a synthetic KOTOR humanoid `ModelIr` matching K1's real male
/// (`female = false`) or female (`female = true`, off-spine sloped collars,
/// elevated `pelvis_g`, type-B `headhook`) proportions.
fn synthetic_kotor_model(female: bool, full_body_head: bool) -> ModelIr {
    let mut nodes: Vec<NodeIr> = Vec::new();
    let mut add = |name: &str, parent: Option<usize>, pos: [f32; 3], rot: Quat| -> usize {
        let idx = nodes.len();
        let local = matrix(pos, [rot.x, rot.y, rot.z, rot.w]);
        let world = match parent {
            Some(p) => multiply(&nodes[p].world, &local),
            None => local,
        };
        nodes.push(NodeIr {
            name: name.to_string(),
            parent,
            translation: pos,
            rotation: [rot.x, rot.y, rot.z, rot.w],
            world,
            animated: true,
        });
        idx
    };

    let root = add("rootdummy", None, [0.0, 0.0, 0.0], Quat::IDENTITY);
    // KOTOR's pelvis sits ~15 cm above the hip joints.
    let pelvis_z = if female { 1.02 } else { 1.08 };
    let pelvis = add("pelvis_g", Some(root), [0.0, 0.0, pelvis_z], Quat::IDENTITY);
    let torso = add("torso_g", Some(pelvis), [0.0, 0.0, 0.12], Quat::IDENTITY);
    let torsoupr = add("torsoupr_g", Some(torso), [0.0, 0.0, 0.18], Quat::IDENTITY);
    let necklwr = add(
        "necklwr_g",
        Some(torsoupr),
        [0.0, 0.0, 0.16],
        Quat::IDENTITY,
    );
    if full_body_head {
        let neck = add("neck_g", Some(necklwr), [0.0, 0.0, 0.04], Quat::IDENTITY);
        add("head_g", Some(neck), [0.0, 0.0, 0.08], Quat::IDENTITY);
    } else {
        add("headhook", Some(necklwr), [0.0, 0.0, 0.06], Quat::IDENTITY);
    }

    // Collars & A-pose arms (arms angled ~40° down from horizontal).
    let collar_x = if female { 0.077 } else { 0.01 };
    let collar_dz = if female { -0.05 } else { 0.0 };
    let lcollar = add(
        "lcollar_g",
        Some(torsoupr),
        [-collar_x, 0.0, 0.13],
        Quat::IDENTITY,
    );
    let lbicep = add(
        "lbicep_g",
        Some(lcollar),
        [-0.12, 0.0, collar_dz],
        Quat::IDENTITY,
    );
    let lfore = add(
        "lforearm_g",
        Some(lbicep),
        [-0.20, 0.0, -0.18],
        Quat::IDENTITY,
    );
    add("lhand_g", Some(lfore), [-0.18, 0.0, -0.16], Quat::IDENTITY);

    let rcollar = add(
        "rcollar_g",
        Some(torsoupr),
        [collar_x, 0.0, 0.13],
        Quat::IDENTITY,
    );
    let rbicep = add(
        "rbicep_g",
        Some(rcollar),
        [0.12, 0.0, collar_dz],
        Quat::IDENTITY,
    );
    let rfore = add(
        "rforearm_g",
        Some(rbicep),
        [0.20, 0.0, -0.18],
        Quat::IDENTITY,
    );
    add("rhand_g", Some(rfore), [0.18, 0.0, -0.16], Quat::IDENTITY);

    // Legs hang 15 cm below pelvis_g, feet at ankle Z = 0.08 m.
    let lthigh = add(
        "lthigh_g",
        Some(pelvis),
        [-0.10, 0.0, -0.15],
        Quat::IDENTITY,
    );
    let lshin = add("lshin_g", Some(lthigh), [0.0, 0.0, -0.43], Quat::IDENTITY);
    add(
        "lfoot_g",
        Some(lshin),
        [0.0, 0.0, -(pelvis_z - 0.15 - 0.43 - 0.08)],
        Quat::IDENTITY,
    );

    let rthigh = add("rthigh_g", Some(pelvis), [0.10, 0.0, -0.15], Quat::IDENTITY);
    let rshin = add("rshin_g", Some(rthigh), [0.0, 0.0, -0.43], Quat::IDENTITY);
    add(
        "rfoot_g",
        Some(rshin),
        [0.0, 0.0, -(pelvis_z - 0.15 - 0.43 - 0.08)],
        Quat::IDENTITY,
    );

    ModelIr {
        name: if female { "p_bastilabb" } else { "p_carthbb" }.into(),
        supermodel: None,
        animation_scale: 1.0,
        affected_by_fog: true,
        nodes,
        meshes: Vec::new(),
        animations: Vec::new(),
        lights: Vec::new(),
        emitters: Vec::new(),
        refusals: Vec::new(),
        folded: Vec::new(),
    }
}

/// Mixamo-style Y-up (+Z forward, cm units, T-pose rest) BVH with a head turn,
/// hip yaw, and subtle right-arm wave.
fn sample_mixamo_bvh() -> &'static str {
    "\
HIERARCHY
ROOT mixamorig:Hips
{
  OFFSET 0.0 95.0 0.0
  CHANNELS 6 Xposition Yposition Zposition Zrotation Xrotation Yrotation
  JOINT mixamorig:Spine
  {
    OFFSET 0.0 12.0 0.0
    CHANNELS 3 Zrotation Xrotation Yrotation
    JOINT mixamorig:Spine1
    {
      OFFSET 0.0 14.0 0.0
      CHANNELS 3 Zrotation Xrotation Yrotation
      JOINT mixamorig:Spine2
      {
        OFFSET 0.0 14.0 0.0
        CHANNELS 3 Zrotation Xrotation Yrotation
        JOINT mixamorig:Neck
        {
          OFFSET 0.0 14.0 0.0
          CHANNELS 3 Zrotation Xrotation Yrotation
          JOINT mixamorig:Head
          {
            OFFSET 0.0 8.0 0.0
            CHANNELS 3 Zrotation Xrotation Yrotation
            End Site
            {
              OFFSET 0.0 16.0 0.0
            }
          }
        }
        JOINT mixamorig:LeftShoulder
        {
          OFFSET 6.0 10.0 0.0
          CHANNELS 3 Zrotation Xrotation Yrotation
          JOINT mixamorig:LeftArm
          {
            OFFSET 12.0 0.0 0.0
            CHANNELS 3 Zrotation Xrotation Yrotation
            JOINT mixamorig:LeftForeArm
            {
              OFFSET 28.0 0.0 0.0
              CHANNELS 3 Zrotation Xrotation Yrotation
              JOINT mixamorig:LeftHand
              {
                OFFSET 26.0 0.0 0.0
                CHANNELS 3 Zrotation Xrotation Yrotation
                End Site
                {
                  OFFSET 10.0 0.0 0.0
                }
              }
            }
          }
        }
        JOINT mixamorig:RightShoulder
        {
          OFFSET -6.0 10.0 0.0
          CHANNELS 3 Zrotation Xrotation Yrotation
          JOINT mixamorig:RightArm
          {
            OFFSET -12.0 0.0 0.0
            CHANNELS 3 Zrotation Xrotation Yrotation
            JOINT mixamorig:RightForeArm
            {
              OFFSET -28.0 0.0 0.0
              CHANNELS 3 Zrotation Xrotation Yrotation
              JOINT mixamorig:RightHand
              {
                OFFSET -26.0 0.0 0.0
                CHANNELS 3 Zrotation Xrotation Yrotation
                End Site
                {
                  OFFSET -10.0 0.0 0.0
                }
              }
            }
          }
        }
      }
    }
  }
  JOINT mixamorig:LeftUpLeg
  {
    OFFSET 10.0 -5.0 0.0
    CHANNELS 3 Zrotation Xrotation Yrotation
    JOINT mixamorig:LeftLeg
    {
      OFFSET 0.0 -42.0 0.0
      CHANNELS 3 Zrotation Xrotation Yrotation
      JOINT mixamorig:LeftFoot
      {
        OFFSET 0.0 -40.0 0.0
        CHANNELS 3 Zrotation Xrotation Yrotation
        End Site
        {
          OFFSET 0.0 -8.0 14.0
        }
      }
    }
  }
  JOINT mixamorig:RightUpLeg
  {
    OFFSET -10.0 -5.0 0.0
    CHANNELS 3 Zrotation Xrotation Yrotation
    JOINT mixamorig:RightLeg
    {
      OFFSET 0.0 -42.0 0.0
      CHANNELS 3 Zrotation Xrotation Yrotation
      JOINT mixamorig:RightFoot
      {
        OFFSET 0.0 -40.0 0.0
        CHANNELS 3 Zrotation Xrotation Yrotation
        End Site
        {
          OFFSET 0.0 -8.0 14.0
        }
      }
    }
  }
}
MOTION
Frames: 4
Frame Time: 0.25
0.0 95.0 0.0  0 0 0  0 0 0  0 0 0  0 0 0  0 0 0  0 0 0   0 0 0  -55 0 0  0 0 0  0 0 0   0 0 0  55 0 0  0 0 0  0 0 0   0 0 0  0 0 0  0 0 0   0 0 0  0 0 0  0 0 0
2.0 94.0 0.0  0 0 8  0 0 5  0 0 4  0 0 4  0 0 15 0 0 20  0 0 0  -55 0 0  0 0 0  0 0 0   0 0 0  40 0 10 0 0 25 0 0 0   0 0 0  0 0 0  0 0 0   0 0 0  0 0 0  0 0 0
-2.0 95.0 0.0 0 0 -8 0 0 -4 0 0 -3 0 0 -3 0 0 -15 0 0 -20 0 0 0 -55 0 0  0 0 0  0 0 0   0 0 0  55 0 0  0 0 0  0 0 0   0 0 0  0 0 0  0 0 0   0 0 0  0 0 0  0 0 0
1.0 95.0 0.0  0 0 12 0 0 6  0 0 5  0 0 5  0 0 10 0 0 10  0 0 0  -55 0 0  0 0 0  0 0 0   0 0 0  50 0 0  0 0 0  0 0 0   0 0 0  0 0 0  0 0 0   0 0 0  0 0 0  0 0 0
"
}

#[test]
fn retargets_mixamo_bvh_onto_k1_male_and_female_rigs() {
    let src = bvh::parse(sample_mixamo_bvh(), "mixamo_idle").expect("parse bvh");
    assert_eq!(src.frames.len(), 4);

    let male = synthetic_kotor_model(false, false);
    let (clip_m, rep_m) = retarget(&male, &src, &RetargetOptions::default()).expect("male");
    assert!(!rep_m.female_collars);
    assert!(rep_m.head_via_hook);
    assert_eq!(rep_m.mapped_pairs.len(), 18);
    assert!(rep_m.pelvis_scale > 0.008 && rep_m.pelvis_scale < 0.02);
    assert!(
        (rep_m.min_ankle_z - 0.08).abs() < 0.03,
        "unexpected ankle z: {}",
        rep_m.min_ankle_z
    );

    let bound_m = clip_m.bind(&male);
    let hook_idx = male.node_index("headhook").unwrap();
    let m0 = posed(&male, (&clip_m, &bound_m), 1.0, hook_idx, 0.0);
    let m1 = posed(&male, (&clip_m, &bound_m), 1.0, hook_idx, 0.25);
    let head_angle = Frame::of_matrix(&m0)
        .rotation
        .angle_between(Frame::of_matrix(&m1).rotation)
        .to_degrees();
    assert!(
        head_angle > 25.0,
        "expected headhook to rotate with Head/Neck, got {head_angle:.1}°"
    );

    let female = synthetic_kotor_model(true, false);
    let (_, rep_f) = retarget(&female, &src, &RetargetOptions::default()).expect("female");
    assert!(rep_f.female_collars);
    let collar_align = rep_f
        .mapped_pairs
        .iter()
        .find(|(_, k, _)| k == "lcollar_g")
        .unwrap()
        .2;
    assert!(
        collar_align < 0.01,
        "female off-spine collar must keep 0° rest align, got {collar_align}°"
    );
}

#[test]
fn loop_closure_eliminates_end_frame_pop() {
    let src = bvh::parse(sample_mixamo_bvh(), "loop_test").expect("parse bvh");
    let male = synthetic_kotor_model(false, true);
    let (clip, _) = retarget(
        &male,
        &src,
        &RetargetOptions {
            in_place: true,
            loop_blend_secs: 0.3,
            ..RetargetOptions::default()
        },
    )
    .expect("retarget");

    for track in &clip.tracks {
        if let (Some(&(_, first)), Some(&(_, last))) =
            (track.orientations.first(), track.orientations.last())
        {
            let deg = Quat::from_array(first)
                .angle_between(Quat::from_array(last))
                .to_degrees();
            assert!(
                deg < 0.5,
                "track '{}' end frame differed from frame 0 by {deg:.2}°",
                track.node
            );
        }
    }
}

#[test]
fn parses_and_retargets_glb_binary_clip() {
    let times: [f32; 2] = [0.0, 0.5];
    let q0 = Quat::IDENTITY;
    let q1 = Quat::from_rotation_y(0.5);
    let mut bin = Vec::new();
    for t in times {
        bin.extend_from_slice(&t.to_le_bytes());
    }
    for q in [q0, q1] {
        for c in [q.x, q.y, q.z, q.w] {
            bin.extend_from_slice(&c.to_le_bytes());
        }
    }
    while bin.len() % 4 != 0 {
        bin.push(0);
    }

    let json_str = serde_json::json!({
        "asset": { "version": "2.0" },
        "nodes": [
            { "name": "mixamorig:Hips", "translation": [0.0, 0.95, 0.0], "children": [1, 3, 6] },
            { "name": "mixamorig:Spine", "translation": [0.0, 0.25, 0.0], "children": [2] },
            { "name": "mixamorig:Head", "translation": [0.0, 0.35, 0.0] },
            { "name": "mixamorig:LeftUpLeg", "translation": [0.10, -0.05, 0.0], "children": [4] },
            { "name": "mixamorig:LeftLeg", "translation": [0.0, -0.42, 0.0], "children": [5] },
            { "name": "mixamorig:LeftFoot", "translation": [0.0, -0.40, 0.0] },
            { "name": "mixamorig:RightUpLeg", "translation": [-0.10, -0.05, 0.0], "children": [7] },
            { "name": "mixamorig:RightLeg", "translation": [0.0, -0.42, 0.0], "children": [8] },
            { "name": "mixamorig:RightFoot", "translation": [0.0, -0.40, 0.0] }
        ],
        "buffers": [{ "byteLength": bin.len() }],
        "bufferViews": [
            { "buffer": 0, "byteOffset": 0, "byteLength": 8 },
            { "buffer": 0, "byteOffset": 8, "byteLength": 32 }
        ],
        "accessors": [
            { "bufferView": 0, "componentType": 5126, "count": 2, "type": "SCALAR" },
            { "bufferView": 1, "componentType": 5126, "count": 2, "type": "VEC4" }
        ],
        "animations": [{
            "name": "glb_head_turn",
            "channels": [{ "sampler": 0, "target": { "node": 2, "path": "rotation" } }],
            "samplers": [{ "input": 0, "output": 1, "interpolation": "LINEAR" }]
        }]
    })
    .to_string();

    let mut json_bytes = json_str.into_bytes();
    while json_bytes.len() % 4 != 0 {
        json_bytes.push(b' ');
    }
    let total_len = 12 + 8 + json_bytes.len() + 8 + bin.len();
    let mut glb = Vec::with_capacity(total_len);
    glb.extend_from_slice(b"glTF");
    glb.extend_from_slice(&2u32.to_le_bytes());
    glb.extend_from_slice(&(total_len as u32).to_le_bytes());
    glb.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    glb.extend_from_slice(b"JSON");
    glb.extend_from_slice(&json_bytes);
    glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    glb.extend_from_slice(b"BIN\0");
    glb.extend_from_slice(&bin);

    let src = gltf::parse_glb(&glb, "fallback").expect("parse glb");
    assert_eq!(src.name, "glb_head_turn");
    assert!(src.frames.len() >= 15);

    let male = synthetic_kotor_model(false, false);
    let (clip, rep) = retarget(&male, &src, &RetargetOptions::default()).expect("retarget glb");
    assert_eq!(clip.name, "glb_head_turn");
    assert!(rep.head_via_hook);
    assert!(rep.mapped_pairs.len() >= 9);
    for track in &clip.tracks {
        for &(_, q) in &track.orientations {
            assert!(q.iter().all(|v| v.is_finite()));
        }
    }
}

#[test]
fn sample_bvh_files_retarget_cleanly_on_male_and_female_rigs() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("living-world/samples");
    let male = synthetic_kotor_model(false, false);
    let female = synthetic_kotor_model(true, false);

    for (file, in_place, loop_blend) in [
        ("casual_idle_look.bvh", true, 0.25),
        ("shoulder_bump_left.bvh", false, 0.0),
    ] {
        let path = root.join(file);
        let opts = RetargetOptions {
            in_place,
            loop_blend_secs: loop_blend,
            ..RetargetOptions::default()
        };
        for rig in [&male, &female] {
            let (clip, rep) = load_and_retarget(&path, rig, &opts)
                .unwrap_or_else(|e| panic!("{file} on {}: {e}", rig.name));
            assert_eq!(rep.mapped_pairs.len(), 18, "{file} on {}", rig.name);
            assert!(
                rep.min_ankle_z > 0.04 && rep.min_ankle_z < 0.14,
                "{file} on {}: ankle z out of range ({:.3}m)",
                rig.name,
                rep.min_ankle_z
            );
            assert!(clip.length > 0.5);
            for track in &clip.tracks {
                for &(_, q) in &track.orientations {
                    assert!(q.iter().all(|v| v.is_finite()));
                }
            }
        }
    }
}
