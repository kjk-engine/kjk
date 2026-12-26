//! Lossless `.mdl`/`.mdx` -> `.glb` + `.kjkmdl.toml` unpacker (`kjk mdl unpack`).

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use fmt_odyssey::mdl::{
    CONTROLLER_ALPHA, CONTROLLER_LIGHT_COLOR, CONTROLLER_LIGHT_MULTIPLIER, CONTROLLER_LIGHT_RADIUS,
    CONTROLLER_ORIENTATION, CONTROLLER_POSITION, CONTROLLER_SELF_ILLUM, Controller, FLAG_DANGLY,
    FLAG_SABER, FLAG_SKIN, Model, Node, unpack_quaternion,
};
use fmt_odyssey::mdl_write::GameTarget;
use glam::DMat4;

use crate::coord::{
    kotor_to_gltf_transform, kotor_to_gltf_uv, kotor_to_gltf_vec3, kotor_trs_mat4,
    kotor_wxyz_to_gltf_xyzw, kotor_xyzw_to_gltf_xyzw,
};
use crate::glb::{
    GlbBuilder, GlbDocument, GltfAnimChannel, GltfAnimSampler, GltfAnimTarget, GltfAnimation,
    GltfMaterial, GltfMesh, GltfNode, GltfPbr, GltfPrimitive, GltfSkin, TARGET_ARRAY_BUFFER,
};
use crate::mesh_ops::compute_tangent_basis;
use crate::sidecar::{
    AnimMeta, DanglyMeta, LightMeta, MeshKind, MeshMeta, ModelMeta, NodeMeta, Sidecar,
};
use crate::{read_mdl_mdx, write_file_atomic};

/// Options controlling `kjk mdl unpack`.
#[derive(Debug, Clone)]
pub struct UnpackOptions {
    /// Override detected game target (`k1` / `tsl`); when `None`, detected from `.mdl` header.
    pub game: Option<GameTarget>,
    /// Mirror dangly constraints (`0.0..=1.0`) into `COLOR_0.rgb` so Blender users
    /// can inspect and paint them natively in Vertex Paint without any addon.
    pub dangly_as_vcolor: bool,
}

impl UnpackOptions {
    pub fn standard() -> Self {
        Self {
            game: None,
            dangly_as_vcolor: true,
        }
    }
}

/// Summary of an unpack operation.
#[derive(Debug, Clone)]
pub struct UnpackOutput {
    pub glb_path: PathBuf,
    pub sidecar_path: PathBuf,
    pub node_count: usize,
    pub mesh_count: usize,
    pub animation_count: usize,
}

/// Unpacks an `.mdl`/`.mdx` file pair on disk into `<out_dir>/<name>.glb` and
/// `<out_dir>/<name>.kjkmdl.toml`.
pub fn unpack_file(
    mdl_path: &Path,
    out_dir: &Path,
    options: &UnpackOptions,
) -> Result<UnpackOutput, String> {
    let (mdl_bytes, mdx_bytes) = read_mdl_mdx(mdl_path)?;
    let detected = GameTarget::detect(&mdl_bytes);
    let game = options.game.unwrap_or(detected);
    let model = Model::parse(&mdl_bytes, &mdx_bytes)
        .map_err(|e| format!("parsing {}: {e}", mdl_path.display()))?;

    let (glb, sidecar) = unpack_model(&model, game, options)?;
    let glb_bytes = glb.to_bytes()?;
    let toml_text = sidecar.to_toml();

    let stem = if !model.name.is_empty() {
        model.name.clone()
    } else {
        mdl_path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "model".into())
    };
    let glb_path = out_dir.join(format!("{stem}.glb"));
    let sidecar_path = out_dir.join(format!("{stem}.kjkmdl.toml"));
    write_file_atomic(&glb_path, &glb_bytes)?;
    write_file_atomic(&sidecar_path, toml_text.as_bytes())?;

    Ok(UnpackOutput {
        glb_path,
        sidecar_path,
        node_count: sidecar.nodes.len(),
        mesh_count: sidecar.meshes.len(),
        animation_count: sidecar.animations.len(),
    })
}

/// Converts a parsed Odyssey [`Model`] into an in-memory [`GlbDocument`] + [`Sidecar`].
pub fn unpack_model(
    model: &Model,
    game: GameTarget,
    options: &UnpackOptions,
) -> Result<(GlbDocument, Sidecar), String> {
    let mut builder = GlbBuilder::new("kjk-mdl");

    // Flatten nodes depth-first with parent links and world rest matrices (KOTOR space).
    let mut flat_nodes: Vec<(&Node, Option<usize>, DMat4)> = Vec::new();
    flatten_nodes(&model.root, None, DMat4::IDENTITY, &mut flat_nodes);

    let mut sidecar_nodes = Vec::with_capacity(flat_nodes.len());
    let mut node_name_to_idx: HashMap<String, usize> = HashMap::with_capacity(flat_nodes.len());

    // Pass 1: create all glTF nodes so skin joint indices and child lists are exact.
    for (idx, (node, parent_idx, _)) in flat_nodes.iter().enumerate() {
        node_name_to_idx
            .entry(node.name.to_ascii_lowercase())
            .or_insert(idx);
        let parent_name = parent_idx.map(|p| flat_nodes[p].0.name.clone());
        let light = node.light.as_ref().map(|l| LightMeta {
            flare_radius: l.flare_radius,
            priority: l.priority,
            ambient_only: l.ambient_only,
            dynamic_type: l.dynamic_type,
            affect_dynamic: l.affect_dynamic,
            shadow: l.shadow,
            flare: l.flare,
            fading: l.fading,
            color: first_row_vec3(node, CONTROLLER_LIGHT_COLOR).unwrap_or([1.0, 1.0, 1.0]),
            radius: first_row_f32(node, CONTROLLER_LIGHT_RADIUS).unwrap_or(0.0),
            multiplier: first_row_f32(node, CONTROLLER_LIGHT_MULTIPLIER).unwrap_or(1.0),
        });
        sidecar_nodes.push(NodeMeta {
            name: node.name.clone(),
            parent: parent_name,
            number: node.number,
            animated: node.animated,
            position: node.position,
            orientation: node.orientation,
            override_transform: false,
            light,
        });

        builder.root.nodes.push(GltfNode {
            name: Some(node.name.clone()),
            children: Vec::new(),
            translation: Some(kotor_to_gltf_vec3(node.position)),
            rotation: Some(kotor_wxyz_to_gltf_xyzw(node.orientation)),
            scale: None,
            matrix: None,
            mesh: None,
            skin: None,
            replaces: false,
        });
    }

    // Wire children lists and scene root.
    for (idx, (_, parent_idx, _)) in flat_nodes.iter().enumerate() {
        if let Some(parent) = *parent_idx {
            builder.root.nodes[parent].children.push(idx);
        } else {
            builder.root.scenes[0].nodes.push(idx);
        }
    }

    // Pass 2: emit meshes, materials, skins, and mesh sidecar metadata.
    let mut material_cache: HashMap<String, usize> = HashMap::new();
    let mut sidecar_meshes: Vec<MeshMeta> = Vec::new();

    for (node_idx, (node, _, node_world)) in flat_nodes.iter().enumerate() {
        let Some(mesh) = &node.mesh else {
            continue;
        };
        let kind = if node.flags & FLAG_SABER != 0 || mesh.saber {
            MeshKind::Saber
        } else if node.flags & FLAG_SKIN != 0 || mesh.skin.is_some() {
            MeshKind::Skin
        } else if node.flags & FLAG_DANGLY != 0 || mesh.dangly.is_some() {
            MeshKind::Dangly
        } else {
            MeshKind::Trimesh
        };

        let alpha = first_row_f32(node, CONTROLLER_ALPHA).unwrap_or(1.0);
        let self_illum = first_row_vec3(node, CONTROLLER_SELF_ILLUM).unwrap_or([0.0, 0.0, 0.0]);
        let bitmap = clean_tex_name(&mesh.textures[0]);
        let lightmap = clean_tex_name(&mesh.textures[1]);

        let dangly_meta = mesh.dangly.as_ref().map(|d| DanglyMeta {
            displacement: d.displacement,
            tightness: d.tightness,
            period: d.period,
            curved_rim: None,
        });

        sidecar_meshes.push(MeshMeta {
            node: node.name.clone(),
            kind,
            reparent: None,
            bitmap: bitmap.clone(),
            lightmap,
            render: mesh.render,
            shadow: mesh.shadow,
            lightmapped: mesh.lightmapped,
            beaming: mesh.beaming,
            background: mesh.background,
            rotate_texture: mesh.rotate_texture,
            transparency_hint: mesh.transparency_hint,
            tangentspace: false,
            diffuse: mesh.diffuse,
            ambient: mesh.ambient,
            shininess: 0.0,
            alpha,
            self_illum,
            backface_offset: None,
            blade_box: (kind == MeshKind::Saber).then_some(mesh.bounds),
            dangly: dangly_meta,
        });

        if mesh.saber || mesh.positions.is_empty() || mesh.faces.is_empty() {
            continue;
        }

        let vcount = mesh.positions.len();
        let pos_gltf: Vec<[f32; 3]> = mesh
            .positions
            .iter()
            .copied()
            .map(kotor_to_gltf_vec3)
            .collect();
        let norm_gltf: Vec<[f32; 3]> = if mesh.normals.len() == vcount {
            mesh.normals
                .iter()
                .copied()
                .map(kotor_to_gltf_vec3)
                .collect()
        } else {
            Vec::new()
        };
        let uv1_gltf: Vec<[f32; 2]> = if mesh.uv1.len() == vcount {
            mesh.uv1.iter().copied().map(kotor_to_gltf_uv).collect()
        } else {
            Vec::new()
        };
        let uv2_gltf: Vec<[f32; 2]> = if mesh.uv2.len() == vcount {
            mesh.uv2.iter().copied().map(kotor_to_gltf_uv).collect()
        } else {
            Vec::new()
        };

        let indices: Vec<u16> = mesh.faces.iter().flat_map(|f| f.vertices).collect();

        let mut attributes = BTreeMap::new();
        let pos_acc = builder.push_vec3(&pos_gltf, Some(TARGET_ARRAY_BUFFER), true);
        attributes.insert("POSITION".into(), pos_acc);

        if !norm_gltf.is_empty() {
            let norm_acc = builder.push_vec3(&norm_gltf, Some(TARGET_ARRAY_BUFFER), false);
            attributes.insert("NORMAL".into(), norm_acc);
        }
        if !uv1_gltf.is_empty() {
            let uv_acc = builder.push_vec2(&uv1_gltf, Some(TARGET_ARRAY_BUFFER));
            attributes.insert("TEXCOORD_0".into(), uv_acc);
        }
        if !uv2_gltf.is_empty() {
            let uv2_acc = builder.push_vec2(&uv2_gltf, Some(TARGET_ARRAY_BUFFER));
            attributes.insert("TEXCOORD_1".into(), uv2_acc);
        }

        if !norm_gltf.is_empty() && !uv1_gltf.is_empty() {
            let tris_u32: Vec<[u32; 3]> = mesh
                .faces
                .iter()
                .map(|f| f.vertices.map(u32::from))
                .collect();
            let (_, tangents) = compute_tangent_basis(&pos_gltf, &norm_gltf, &uv1_gltf, &tris_u32);
            let tan_acc = builder.push_vec4(&tangents, Some(TARGET_ARRAY_BUFFER));
            attributes.insert("TANGENT".into(), tan_acc);
        }

        // Skin joints, weights, and inverseBindMatrices.
        if let Some(skin) = &mesh.skin {
            let mut slot_to_node: BTreeMap<usize, usize> = BTreeMap::new();
            for (local_idx, &slot) in skin.bone_map.iter().enumerate() {
                if slot.is_finite()
                    && (0.0..65535.0).contains(&slot)
                    && local_idx < flat_nodes.len()
                {
                    slot_to_node.insert(slot as usize, local_idx);
                }
            }
            if !slot_to_node.is_empty() {
                let mut joints: Vec<usize> = Vec::with_capacity(slot_to_node.len());
                let mut old_slot_to_joint: HashMap<usize, u16> = HashMap::new();
                let mut ibms: Vec<DMat4> = Vec::with_capacity(slot_to_node.len());
                for (old_slot, joint_node_idx) in slot_to_node {
                    let joint_idx = joints.len() as u16;
                    old_slot_to_joint.insert(old_slot, joint_idx);
                    joints.push(joint_node_idx);

                    let ibm_kotor = match (
                        skin.q_bones.get(joint_node_idx),
                        skin.t_bones.get(joint_node_idx),
                    ) {
                        (Some(&q), Some(&t)) => kotor_trs_mat4(t, q),
                        _ => flat_nodes[joint_node_idx].2.inverse() * *node_world,
                    };
                    ibms.push(kotor_to_gltf_transform(ibm_kotor));
                }

                let mut v_joints = Vec::with_capacity(vcount);
                let mut v_weights = Vec::with_capacity(vcount);
                for vi in 0..vcount {
                    let src_b = skin.bones.get(vi).copied().unwrap_or([-1.0; 4]);
                    let src_w = skin.weights.get(vi).copied().unwrap_or([0.0; 4]);
                    let mut j = [0u16; 4];
                    let mut w = [0.0f32; 4];
                    let mut sum = 0.0f32;
                    for k in 0..4 {
                        if src_w[k].is_finite()
                            && src_w[k] > 0.0
                            && src_b[k].is_finite()
                            && src_b[k] >= 0.0
                            && let Some(&ji) = old_slot_to_joint.get(&(src_b[k] as usize))
                        {
                            j[k] = ji;
                            w[k] = src_w[k];
                            sum += src_w[k];
                        }
                    }
                    if sum > 0.0 {
                        for wk in &mut w {
                            *wk /= sum;
                        }
                    } else {
                        w[0] = 1.0;
                    }
                    v_joints.push(j);
                    v_weights.push(w);
                }

                let j_acc = builder.push_joints_u16(&v_joints);
                let w_acc = builder.push_vec4(&v_weights, Some(TARGET_ARRAY_BUFFER));
                attributes.insert("JOINTS_0".into(), j_acc);
                attributes.insert("WEIGHTS_0".into(), w_acc);

                let ibm_acc = builder.push_mat4(&ibms);
                let skin_idx = builder.root.skins.len();
                builder.root.skins.push(GltfSkin {
                    name: Some(format!("{}_skin", node.name)),
                    joints,
                    inverse_bind_matrices: Some(ibm_acc),
                    skeleton: Some(0),
                });
                builder.root.nodes[node_idx].skin = Some(skin_idx);
            }
        }

        // Dangly constraints -> `_KOTOR_CONSTRAINT` + optional `COLOR_0`.
        if let Some(dangly) = &mesh.dangly
            && dangly.constraints.len() == vcount
        {
            let norm_c: Vec<f32> = dangly
                .constraints
                .iter()
                .map(|&c| (c / 255.0).clamp(0.0, 1.0))
                .collect();
            let c_acc = builder.push_f32_scalar(&norm_c, Some(TARGET_ARRAY_BUFFER));
            attributes.insert("_KOTOR_CONSTRAINT".into(), c_acc);
            if options.dangly_as_vcolor {
                let colors: Vec<[f32; 4]> = norm_c.iter().map(|&c| [c, c, c, 1.0]).collect();
                let col_acc = builder.push_vec4(&colors, Some(TARGET_ARRAY_BUFFER));
                attributes.insert("COLOR_0".into(), col_acc);
            }
        }

        let mat_key = if bitmap.is_empty() {
            format!("mat_{}", node.name)
        } else {
            bitmap.clone()
        };
        let mat_idx = *material_cache.entry(mat_key.clone()).or_insert_with(|| {
            let idx = builder.root.materials.len();
            builder.root.materials.push(GltfMaterial {
                name: Some(mat_key),
                pbr_metallic_roughness: Some(GltfPbr {
                    base_color_factor: Some([
                        mesh.diffuse[0],
                        mesh.diffuse[1],
                        mesh.diffuse[2],
                        alpha,
                    ]),
                    metallic_factor: Some(0.0),
                    roughness_factor: Some(0.8),
                }),
                double_sided: Some(false),
            });
            idx
        });

        let idx_acc = builder.push_indices_u16(&indices);
        let mesh_idx = builder.root.meshes.len();
        builder.root.meshes.push(GltfMesh {
            name: Some(node.name.clone()),
            primitives: vec![GltfPrimitive {
                attributes,
                indices: Some(idx_acc),
                material: Some(mat_idx),
                mode: Some(4),
            }],
            replaces: false,
        });
        builder.root.nodes[node_idx].mesh = Some(mesh_idx);
    }

    // Pass 3: export animations into both glTF and sidecar.
    let mut sidecar_anims = Vec::with_capacity(model.animations.len());
    for anim in &model.animations {
        sidecar_anims.push(AnimMeta {
            name: anim.name.clone(),
            length: anim.length,
            transition: anim.transition,
            root_name: anim.root_name.clone(),
            events: anim.events.clone(),
        });

        let mut channels = Vec::new();
        let mut samplers = Vec::new();
        collect_anim_channels(
            &anim.root,
            &node_name_to_idx,
            &flat_nodes,
            model.animation_scale,
            &mut builder,
            &mut channels,
            &mut samplers,
        );
        if !channels.is_empty() {
            builder.root.animations.push(GltfAnimation {
                name: Some(anim.name.clone()),
                channels,
                samplers,
            });
        }
    }

    let sidecar = Sidecar {
        model: ModelMeta {
            name: model.name.clone(),
            supermodel: model.supermodel.clone(),
            classification: model.classification,
            subclassification: model.subclassification,
            affected_by_fog: model.affected_by_fog,
            game,
            anim_scale: model.animation_scale,
        },
        lod: None,
        nodes: sidecar_nodes,
        meshes: sidecar_meshes,
        blades: Vec::new(),
        points: Vec::new(),
        shapes: Vec::new(),
        animations: sidecar_anims,
        textures: Vec::new(),
    };

    Ok((builder.finish(), sidecar))
}

fn flatten_nodes<'a>(
    node: &'a Node,
    parent: Option<usize>,
    parent_world: DMat4,
    out: &mut Vec<(&'a Node, Option<usize>, DMat4)>,
) {
    let idx = out.len();
    let world = parent_world * kotor_trs_mat4(node.position, node.orientation);
    out.push((node, parent, world));
    if node.of_known_type() {
        for child in &node.children {
            flatten_nodes(child, Some(idx), world, out);
        }
    }
}

fn clean_tex_name(raw: &str) -> String {
    let t = raw.trim().to_ascii_lowercase();
    if t.is_empty() || t == "null" {
        String::new()
    } else {
        t
    }
}

fn first_row_f32(node: &Node, kind: u32) -> Option<f32> {
    let c = node.controllers.iter().find(|c| c.kind == kind)?;
    c.values.first().copied()
}

fn first_row_vec3(node: &Node, kind: u32) -> Option<[f32; 3]> {
    let c = node.controllers.iter().find(|c| c.kind == kind)?;
    if c.values.len() >= 3 {
        Some([c.values[0], c.values[1], c.values[2]])
    } else {
        None
    }
}

fn controller_rows(ctrl: &Controller) -> Vec<(f32, &[f32])> {
    let cols = usize::from(ctrl.columns);
    let stride = if ctrl.bezier { cols * 3 } else { cols };
    ctrl.times
        .iter()
        .enumerate()
        .filter_map(|(r, &t)| {
            let at = r * stride;
            ctrl.values.get(at..at + cols).map(|vals| (t, vals))
        })
        .collect()
}

fn collect_anim_channels(
    node: &Node,
    node_name_to_idx: &HashMap<String, usize>,
    flat_nodes: &[(&Node, Option<usize>, DMat4)],
    anim_scale: f32,
    builder: &mut GlbBuilder,
    channels: &mut Vec<GltfAnimChannel>,
    samplers: &mut Vec<GltfAnimSampler>,
) {
    if let Some(&target_idx) = node_name_to_idx.get(&node.name.to_ascii_lowercase()) {
        let rest_pos = flat_nodes[target_idx].0.position;
        for ctrl in &node.controllers {
            match (ctrl.kind, ctrl.columns) {
                (CONTROLLER_POSITION, 3) if !ctrl.times.is_empty() => {
                    let rows = controller_rows(ctrl);
                    let times: Vec<f32> = rows.iter().map(|(t, _)| *t).collect();
                    let translations: Vec<[f32; 3]> = rows
                        .iter()
                        .map(|(_, v)| {
                            let kotor_abs = [
                                rest_pos[0] + anim_scale * v[0],
                                rest_pos[1] + anim_scale * v[1],
                                rest_pos[2] + anim_scale * v[2],
                            ];
                            kotor_to_gltf_vec3(kotor_abs)
                        })
                        .collect();
                    let in_acc = builder.push_f32_scalar(&times, None);
                    let out_acc = builder.push_vec3(&translations, None, false);
                    let sampler_idx = samplers.len();
                    samplers.push(GltfAnimSampler {
                        input: in_acc,
                        interpolation: Some("LINEAR".into()),
                        output: out_acc,
                    });
                    channels.push(GltfAnimChannel {
                        sampler: sampler_idx,
                        target: GltfAnimTarget {
                            node: Some(target_idx),
                            path: "translation".into(),
                        },
                    });
                }
                (CONTROLLER_ORIENTATION, 2) if !ctrl.times.is_empty() => {
                    let times = ctrl.times.clone();
                    let rots: Vec<[f32; 4]> = ctrl
                        .values
                        .iter()
                        .map(|v| kotor_xyzw_to_gltf_xyzw(unpack_quaternion(v.to_bits())))
                        .collect();
                    if rots.len() == times.len() {
                        let in_acc = builder.push_f32_scalar(&times, None);
                        let out_acc = builder.push_vec4(&rots, None);
                        let sampler_idx = samplers.len();
                        samplers.push(GltfAnimSampler {
                            input: in_acc,
                            interpolation: Some("LINEAR".into()),
                            output: out_acc,
                        });
                        channels.push(GltfAnimChannel {
                            sampler: sampler_idx,
                            target: GltfAnimTarget {
                                node: Some(target_idx),
                                path: "rotation".into(),
                            },
                        });
                    }
                }
                (CONTROLLER_ORIENTATION, 4) if !ctrl.times.is_empty() => {
                    let rows = controller_rows(ctrl);
                    let times: Vec<f32> = rows.iter().map(|(t, _)| *t).collect();
                    let rots: Vec<[f32; 4]> = rows
                        .iter()
                        .map(|(_, v)| kotor_xyzw_to_gltf_xyzw([v[0], v[1], v[2], v[3]]))
                        .collect();
                    let in_acc = builder.push_f32_scalar(&times, None);
                    let out_acc = builder.push_vec4(&rots, None);
                    let sampler_idx = samplers.len();
                    samplers.push(GltfAnimSampler {
                        input: in_acc,
                        interpolation: Some("LINEAR".into()),
                        output: out_acc,
                    });
                    channels.push(GltfAnimChannel {
                        sampler: sampler_idx,
                        target: GltfAnimTarget {
                            node: Some(target_idx),
                            path: "rotation".into(),
                        },
                    });
                }
                _ => {}
            }
        }
    }

    if node.of_known_type() {
        for child in &node.children {
            collect_anim_channels(
                child,
                node_name_to_idx,
                flat_nodes,
                anim_scale,
                builder,
                channels,
                samplers,
            );
        }
    }
}
