//! `.glb` + `.kjkmdl.toml` -> `.mdl`/`.mdx` (+ `.tpc`) compiler (`kjk mdl pack`).

use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Instant;

use fmt_odyssey::DetFloat as _;
use fmt_odyssey::mdl::{
    Animation, CONTROLLER_ALPHA, CONTROLLER_LIGHT_COLOR, CONTROLLER_LIGHT_MULTIPLIER,
    CONTROLLER_LIGHT_RADIUS, CONTROLLER_ORIENTATION, CONTROLLER_POSITION, CONTROLLER_SELF_ILLUM,
    Controller, Dangly, FLAG_DANGLY, FLAG_HEADER, FLAG_LIGHT, FLAG_MESH, FLAG_SABER, FLAG_SKIN,
    Face, Light, Mesh, Model, Node, Skin,
};
use fmt_odyssey::mdl_write::{AdjacencyMode, GameTarget, WriteOptions, write_model};
use glam::{DMat4, DVec3};

use crate::check::{CheckOptions, CheckReport, check_model};
use crate::coord::{
    gltf_to_kotor_transform, gltf_to_kotor_uv, gltf_to_kotor_vec3, gltf_xyzw_to_kotor_wxyz,
    gltf_xyzw_to_kotor_xyzw, kotor_trs_mat4, mat4_to_kotor_trs, narrow, rotation_from_z, unit_quat,
    wide,
};
use crate::glb::GlbDocument;
use crate::limits;
use crate::mesh_ops::{
    FACE_BONE_PREFIX, FACE_DRIVER_BONES, FACE_LOCK_PLACES, FACIAL_LOCK_BONES, MAX_SKIN_PARTS,
    PreparedMesh, SimplifyConfig, apply_backface_offset, bake_dangly_curved_rim,
    compute_tangent_basis, compute_vertex_normals, deduplicate_mesh, optimize_vertex_cache,
    partition_skin_mesh, simplify_prepared_mesh_locked,
};
use crate::sidecar::{BladeMeta, FULL_LIGHT, LightMeta, MeshKind, MeshMeta, PointMeta, Sidecar};
use crate::tex::{TexCompileOptions, compile_image_to_tpc, load_txi_text};
use crate::{read_mdl_mdx, write_mdl_mdx_atomic};

/// Options controlling `kjk mdl pack`.
#[derive(Debug, Clone)]
pub struct PackOptions {
    /// Override target game (`k1` / `tsl`); defaults to sidecar's `[model].game`.
    pub game: Option<GameTarget>,
    /// Optional reference `.mdl` for skeleton preservation and automatic replacement check.
    pub reference: Option<PathBuf>,
    /// Inherit untouched skeleton rest poses, hooks, and animations verbatim from `--reference`.
    pub preserve_skeleton: bool,
    /// Greedily split `SKIN` meshes using `> 16` bones into minimal `<= 16`-bone sub-meshes.
    pub auto_split_skin: bool,
    /// Reorder triangles with Forsyth's linear-speed vertex cache optimizer.
    pub optimize_cache: bool,
    /// Optional global backface offset (metres) applied to meshes that also declare or match hair/offset.
    pub backface_offset: Option<f32>,
    /// Allow bone drift during automatic post-pack validation.
    pub allow_bone_drift: bool,
    /// Allow `DANGLYMESH` vertices missing `_KOTOR_CONSTRAINT`/`COLOR_0` (without `curved_rim`)
    /// to fall back to `0.0` (pinned). By default `pack` fails so silent Blender attribute drops
    /// cannot freeze flaps.
    pub allow_dangly_fallback: bool,
    /// Skip post-pack contract validation (not recommended).
    pub skip_check: bool,
    /// Compile any `[[textures]]` entries declared in the sidecar into `.tpc` files in `--out`.
    pub compile_textures: bool,
    /// Generate sibling `<name>_lod1` and `<name>_lod2` models validated against LOD0.
    pub generate_lods: bool,
    /// Optional triangle ratio override for LOD1 (`0.05..=1.0`; default `0.45` heads, `0.50` bodies).
    pub lod1_ratio: Option<f32>,
    /// Optional triangle ratio override for LOD2 (`0.05..=1.0`; default `0.22` heads, `0.25` bodies).
    pub lod2_ratio: Option<f32>,
    /// Internal per-pass simplification settings used while compiling LOD1/LOD2.
    pub simplify: Option<LodPassConfig>,
}

/// Internal per-pass simplification target for LOD compilation.
#[derive(Debug, Clone, Copy)]
pub struct LodPassConfig {
    pub target_ratio: f32,
    pub target_error_m: f32,
    pub keep_dangly: bool,
}

impl PackOptions {
    pub fn standard() -> Self {
        Self {
            game: None,
            reference: None,
            preserve_skeleton: false,
            auto_split_skin: false,
            optimize_cache: false,
            backface_offset: None,
            allow_bone_drift: false,
            allow_dangly_fallback: false,
            skip_check: false,
            compile_textures: true,
            generate_lods: false,
            lod1_ratio: None,
            lod2_ratio: None,
            simplify: None,
        }
    }
}

/// Summary of a generated LOD model written alongside LOD0.
#[derive(Debug, Clone, serde::Serialize)]
pub struct LodWritten {
    pub level: u8,
    pub name: String,
    pub mdl_path: PathBuf,
    pub mdx_path: PathBuf,
    pub triangles: usize,
    pub vertices: usize,
}

/// In-memory compiled MDL/MDX output and metadata.
#[derive(Debug, Clone)]
pub struct PackedModel {
    pub mdl: Vec<u8>,
    pub mdx: Vec<u8>,
    pub skin_splits: usize,
    pub dangly_fallback_vertices: usize,
    pub check_report: Option<CheckReport>,
}
#[derive(Debug, Clone)]
pub struct PackOutput {
    pub mdl_path: PathBuf,
    pub mdx_path: PathBuf,
    pub textures_written: Vec<PathBuf>,
    pub lods_written: Vec<LodWritten>,
    pub model_toml_written: Option<PathBuf>,
    pub elapsed_ms: f64,
    pub skin_splits: usize,
    pub dangly_fallback_vertices: usize,
    pub check_report: Option<CheckReport>,
}

/// Compiles `<glb_path>` + `<sidecar_path>` to `<out_dir>/<model_name>.mdl` + `.mdx`
/// (and any `[[textures]]` `.tpc` files), validating before atomically writing.
pub fn pack_file(
    glb_path: &Path,
    sidecar_path: &Path,
    out_dir: &Path,
    options: &PackOptions,
) -> Result<PackOutput, String> {
    let start = Instant::now();
    let glb_bytes =
        fs::read(glb_path).map_err(|e| format!("reading {}: {e}", glb_path.display()))?;
    let glb = GlbDocument::from_bytes(&glb_bytes)?;

    let sidecar_text = fs::read_to_string(sidecar_path)
        .map_err(|e| format!("reading {}: {e}", sidecar_path.display()))?;
    let sidecar = Sidecar::from_toml(&sidecar_text)?;

    let reference = match &options.reference {
        Some(ref_path) => {
            let (ref_mdl, ref_mdx) = read_mdl_mdx(ref_path)?;
            let parsed = Model::parse(&ref_mdl, &ref_mdx)
                .map_err(|e| format!("parsing reference {}: {e}", ref_path.display()))?;
            Some(parsed)
        }
        None => None,
    };

    let packed = pack_in_memory(&glb, &sidecar, reference.as_ref(), options)?;

    let stem = sidecar.model.name.trim();
    if stem.is_empty() {
        return Err("sidecar [model].name is empty".into());
    }
    let mdl_path = out_dir.join(format!("{stem}.mdl"));
    let mdx_path = out_dir.join(format!("{stem}.mdx"));
    write_mdl_mdx_atomic(&mdl_path, &mdx_path, &packed.mdl, &packed.mdx)?;

    // Compile integrated [[textures]] from sidecar.
    let mut textures_written = Vec::new();
    if options.compile_textures && !sidecar.textures.is_empty() {
        let base_dir = sidecar_path.parent().unwrap_or_else(|| Path::new("."));
        for tex in &sidecar.textures {
            let src = base_dir.join(&tex.source);
            let out_stem = tex.output.clone().unwrap_or_else(|| {
                src.file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "texture".into())
            });
            let dst = out_dir.join(format!("{out_stem}.tpc"));
            let format = TexCompileOptions::parse_format(&tex.format)?;
            let txi_path = tex.txi_file.as_ref().map(|p| base_dir.join(p));
            let txi = load_txi_text(txi_path.as_deref(), tex.txi.as_deref())?;
            let tex_opts = TexCompileOptions {
                format,
                mipmaps: tex.mipmaps,
                normal_map: tex.normal_map,
                txi,
            };
            compile_image_to_tpc(&src, &dst, &tex_opts)?;
            textures_written.push(dst);
        }
    }

    let mut lods_written = Vec::new();
    let mut model_toml_written = None;
    if options.generate_lods {
        let lod0_model = Model::parse(&packed.mdl, &packed.mdx)
            .map_err(|e| format!("parsing compiled LOD0 {stem}: {e}"))?;
        let lod_meta = sidecar.lod.as_ref();
        let lod1_name = lod_meta
            .and_then(|l| l.lod1_name.clone())
            .unwrap_or_else(|| format!("{stem}_lod1"));
        let lod2_name = lod_meta
            .and_then(|l| l.lod2_name.clone())
            .unwrap_or_else(|| format!("{stem}_lod2"));
        for (label, cand) in [("LOD1", &lod1_name), ("LOD2", &lod2_name)] {
            if cand.len() > 16 {
                return Err(format!(
                    "{label} stem {cand:?} is {} chars (Odyssey ResRef limit is 16); \
                     set [lod] lod1_name / lod2_name (<= 16 chars) in {}",
                    cand.len(),
                    sidecar_path.display()
                ));
            }
        }
        let is_head = is_head_model(&lod0_model, lod_meta.and_then(|l| l.head_mode));
        let lod1_ratio = options
            .lod1_ratio
            .or_else(|| lod_meta.and_then(|l| l.lod1_ratio))
            .unwrap_or(if is_head { 0.45 } else { 0.50 });
        let lod2_ratio = options
            .lod2_ratio
            .or_else(|| lod_meta.and_then(|l| l.lod2_ratio))
            .unwrap_or(if is_head { 0.22 } else { 0.25 });
        let lod2_keep_dangly = lod_meta.and_then(|l| l.lod2_keep_dangly).unwrap_or(true);
        let (lod1_err, lod2_err) = if is_head {
            (0.002_f32, 0.006_f32)
        } else {
            (0.005_f32, 0.015_f32)
        };

        let passes = [
            (1u8, lod1_name.clone(), lod1_ratio, lod1_err, true),
            (
                2u8,
                lod2_name.clone(),
                lod2_ratio,
                lod2_err,
                lod2_keep_dangly,
            ),
        ];
        for (level, lod_name, ratio, error_m, keep_dangly) in passes {
            let mut lod_sidecar = rename_sidecar_for_lod(&sidecar, &lod_name);
            lod_sidecar.textures.clear();
            let lod_opts = PackOptions {
                compile_textures: false,
                generate_lods: false,
                simplify: Some(LodPassConfig {
                    target_ratio: ratio,
                    target_error_m: error_m,
                    keep_dangly,
                }),
                ..options.clone()
            };
            let lod_packed = pack_in_memory(&glb, &lod_sidecar, Some(&lod0_model), &lod_opts)
                .map_err(|e| format!("LOD{level} ({lod_name}): {e}"))?;
            let lod_mdl_path = out_dir.join(format!("{lod_name}.mdl"));
            let lod_mdx_path = out_dir.join(format!("{lod_name}.mdx"));
            write_mdl_mdx_atomic(
                &lod_mdl_path,
                &lod_mdx_path,
                &lod_packed.mdl,
                &lod_packed.mdx,
            )?;
            let parsed_lod = Model::parse(&lod_packed.mdl, &lod_packed.mdx)
                .map_err(|e| format!("parsing compiled LOD{level} {lod_name}: {e}"))?;
            let (vertices, triangles) = model_mesh_totals(&parsed_lod);
            lods_written.push(LodWritten {
                level,
                name: lod_name,
                mdl_path: lod_mdl_path,
                mdx_path: lod_mdx_path,
                triangles,
                vertices,
            });
        }

        let needs_toml = stem.len() > 11
            || lod_meta.is_some_and(|l| l.lod1_name.is_some() || l.lod2_name.is_some());
        if needs_toml {
            let models_dir = if out_dir
                .file_name()
                .is_some_and(|n| n.eq_ignore_ascii_case("override"))
            {
                out_dir.parent().unwrap_or(out_dir).join("models")
            } else {
                out_dir.join("models")
            };
            fs::create_dir_all(&models_dir)
                .map_err(|e| format!("creating {}: {e}", models_dir.display()))?;
            let toml_path = models_dir.join(format!("{}.toml", stem.to_ascii_lowercase()));
            write_model_lod_toml(&toml_path, &lod1_name, &lod2_name)?;
            model_toml_written = Some(toml_path);
        }
    }

    Ok(PackOutput {
        mdl_path,
        mdx_path,
        textures_written,
        lods_written,
        model_toml_written,
        elapsed_ms: start.elapsed().as_secs_f64() * 1000.0,
        skin_splits: packed.skin_splits,
        dangly_fallback_vertices: packed.dangly_fallback_vertices,
        check_report: packed.check_report,
    })
}

/// Core in-memory compiler: compiles `glb` + `sidecar` into `(mdl, mdx)` bytes
/// and runs post-pack contract validation.
pub fn pack_in_memory(
    glb: &GlbDocument,
    sidecar: &Sidecar,
    reference: Option<&Model>,
    options: &PackOptions,
) -> Result<PackedModel, String> {
    limits::check(glb)?;
    let game = options.game.unwrap_or(sidecar.model.game);

    // Precompute glTF node parent/world maps and name lookup.
    let gltf_node_count = glb.root.nodes.len();
    let mut gltf_parents: Vec<Option<usize>> = vec![None; gltf_node_count];
    for (pi, node) in glb.root.nodes.iter().enumerate() {
        for &ci in &node.children {
            if ci < gltf_node_count {
                gltf_parents[ci] = Some(pi);
            }
        }
    }
    let gltf_worlds_kotor = compute_gltf_worlds_in_kotor(glb, &gltf_parents);
    let mut gltf_by_name: HashMap<String, usize> = HashMap::new();
    for (i, n) in glb.root.nodes.iter().enumerate() {
        if let Some(name) = &n.name {
            gltf_by_name.entry(name.to_ascii_lowercase()).or_insert(i);
        }
    }

    let mut mesh_meta_by_name: HashMap<String, &MeshMeta> = HashMap::new();
    for m in &sidecar.meshes {
        mesh_meta_by_name.insert(m.node.to_ascii_lowercase(), m);
    }

    // Step 1: Build base node tree (skeleton + hooks + mesh placeholders).
    let mut draft_nodes = build_draft_node_tree(
        glb,
        sidecar,
        reference,
        &gltf_parents,
        &gltf_by_name,
        options.preserve_skeleton,
    )?;
    push_blades(&mut draft_nodes, &sidecar.blades)?;
    push_points(&mut draft_nodes, &sidecar.points)?;
    limits::at_most("nodes", draft_nodes.len(), limits::MAX_NODES)?;
    let draft_parents: Vec<Option<usize>> = draft_nodes.iter().map(|node| node.parent).collect();
    limits::check_depth(&draft_parents, |at| format!("{:?}", draft_nodes[at].name))?;

    // Build lookup from node name -> draft index, and compute draft KOTOR world transforms.
    let mut name_to_draft: HashMap<String, usize> = HashMap::new();
    let mut facial_locked_nodes: HashSet<u16> = HashSet::new();
    let mut face_bones: HashSet<u16> = HashSet::new();
    let locks = (sidecar.lod.as_ref()).map_or(&[][..], |lod| lod.lock_bones.as_slice());
    for (i, n) in draft_nodes.iter().enumerate() {
        let lower = n.name.to_ascii_lowercase();
        if lower.starts_with(FACE_BONE_PREFIX)
            && let Ok(di) = u16::try_from(i)
        {
            face_bones.insert(di);
        }
        if (FACIAL_LOCK_BONES.contains(&lower.as_str())
            || locks.iter().any(|name| name.eq_ignore_ascii_case(&lower)))
            && let Ok(di) = u16::try_from(i)
        {
            facial_locked_nodes.insert(di);
        }
        name_to_draft.entry(lower).or_insert(i);
    }
    let draft_worlds = compute_draft_worlds(&draft_nodes);

    // Step 2: Extract, prepare, partition, and attach meshes from glTF.
    let mut skin_splits = 0usize;
    let mut skin_parts = 0usize;
    let mut dangly_fallback_vertices = 0usize;
    let mut dangly_fallback_nodes: Vec<(String, usize)> = Vec::new();
    let mut skins: HashMap<usize, Rc<SkinJoints>> = HashMap::new();
    let mut pending_skins: HashMap<String, PendingSkin> = HashMap::new();
    let mut tangent_basis_map: BTreeMap<String, Vec<[[f32; 3]; 3]>> = BTreeMap::new();

    // Collect mesh draft nodes to compile (in deterministic order).
    let mesh_candidates: Vec<(usize, Option<usize>)> = draft_nodes
        .iter()
        .enumerate()
        .filter_map(|(di, dn)| {
            let key = dn.name.to_ascii_lowercase();
            let gltf_idx = gltf_by_name.get(&key).copied();
            let has_gltf_mesh = gltf_idx.and_then(|gi| glb.root.nodes[gi].mesh).is_some();
            let in_sidecar = mesh_meta_by_name.contains_key(&key);
            if has_gltf_mesh || in_sidecar {
                Some((di, gltf_idx))
            } else {
                None
            }
        })
        .collect();

    // Collect newly spawned split nodes to append after iterating `draft_nodes`.
    let mut extra_nodes: Vec<DraftNode> = Vec::new();

    for (draft_idx, gltf_idx_opt) in mesh_candidates {
        let node_name = draft_nodes[draft_idx].name.clone();
        let node_key = node_name.to_ascii_lowercase();
        let meta = mesh_meta_by_name.get(&node_key).copied();

        // Handle SABER mesh nodes (no vertex data required from glTF).
        if meta.is_some_and(|m| m.kind == MeshKind::Saber) {
            let m = meta.expect("saber meta");
            let mut mesh = build_mdl_mesh(
                &PreparedMesh::default(),
                Some(m),
                &m.bitmap,
                &m.lightmap,
                None,
            );
            mesh.bounds = m.blade_box.unwrap_or([0.0; 6]);
            mesh.saber = true;
            draft_nodes[draft_idx].flags = BLADE_FLAGS;
            draft_nodes[draft_idx].mesh = Some(mesh);
            continue;
        }

        let Some(gltf_idx) = gltf_idx_opt else {
            continue;
        };
        let Some(gltf_mesh_idx) = glb.root.nodes[gltf_idx].mesh else {
            continue;
        };

        let target_world = draft_worlds[draft_idx];
        let gltf_world = gltf_worlds_kotor[gltf_idx];
        // Transform from glTF mesh-local space into target KOTOR node-local space.
        let local_fixup = target_world.inverse() * gltf_world;

        let kind = meta.map(|m| m.kind).unwrap_or_else(|| {
            if glb.root.nodes[gltf_idx].skin.is_some() {
                MeshKind::Skin
            } else {
                MeshKind::Trimesh
            }
        });

        // Many nodes can use one skin, which is read once.
        let joints = match glb.root.nodes[gltf_idx].skin {
            None => Rc::default(),
            Some(skin) => match skins.entry(skin) {
                Entry::Occupied(known) => Rc::clone(known.get()),
                Entry::Vacant(new) => {
                    let read = SkinJoints::read(glb, skin, &name_to_draft)
                        .map_err(|why| format!("mesh {node_name:?}: {why}"))?;
                    Rc::clone(new.insert(Rc::new(read)))
                }
            },
        };
        let (mut prepared, missing_dangly) = extract_gltf_mesh(
            glb,
            gltf_mesh_idx,
            local_fixup,
            kind,
            meta,
            &joints,
            draft_idx,
        )
        .map_err(|why| format!("mesh {node_name:?}: {why}"))?;
        if missing_dangly > 0 {
            dangly_fallback_vertices += missing_dangly;
            dangly_fallback_nodes.push((node_name.clone(), missing_dangly));
        }

        // Apply optional backface offset (sidecar per-mesh setting or CLI flag).
        let bf_offset = meta
            .and_then(|m| m.backface_offset)
            .or(options.backface_offset);
        if let Some(off) = bf_offset
            && off > 0.0
        {
            apply_backface_offset(&mut prepared, off);
        }

        // Strict deduplication (weld epsilon 1e-5).
        prepared = deduplicate_mesh(&prepared);

        // Optional LOD simplification (`meshopt`) before cache opt, skin partitioning, and tangents.
        if let Some(simp) = options.simplify {
            let is_dangly = kind == MeshKind::Dangly;
            let ratio = if is_dangly && simp.keep_dangly {
                simp.target_ratio.fmax(0.60)
            } else {
                simp.target_ratio
            };
            // A face on `fx_` bones keeps its lips and the rims of its eyelids whole.
            let on_face_bones = (prepared.skin_node_indices.iter())
                .zip(&prepared.skin_weights)
                .any(|(nodes, weights)| {
                    (0..4).any(|k| weights[k] > 0.0 && face_bones.contains(&nodes[k]))
                });
            let kept_whole: Vec<(DVec3, f64)> = (FACE_LOCK_PLACES.iter())
                .filter(|_| on_face_bones)
                .filter_map(|&(name, radius)| {
                    let at = draft_worlds[*name_to_draft.get(name)?].w_axis.truncate();
                    Some((
                        target_world.inverse().transform_point3(at),
                        f64::from(radius),
                    ))
                })
                .collect();
            prepared = simplify_prepared_mesh_locked(
                &prepared,
                &facial_locked_nodes,
                |at| (kept_whole.iter()).any(|(place, radius)| place.distance(wide(at)) <= *radius),
                is_dangly,
                SimplifyConfig {
                    target_ratio: ratio,
                    target_error_m: simp.target_error_m,
                    min_triangles: 200,
                },
            );
        }

        // Optional Forsyth vertex cache optimization.
        if options.optimize_cache {
            prepared.triangles =
                optimize_vertex_cache(prepared.positions.len(), &prepared.triangles);
        }

        if prepared.positions.len() > usize::from(u16::MAX) {
            return Err(format!(
                "mesh {node_name:?} has {} vertices after deduplication (Odyssey limit is 65,535)",
                prepared.positions.len()
            ));
        }

        let diffuse_tex = meta
            .map(|m| m.bitmap.clone())
            .filter(|s| !s.is_empty())
            .or_else(|| {
                glb.root.meshes[gltf_mesh_idx]
                    .primitives
                    .first()
                    .and_then(|p| p.material)
                    .and_then(|mi| glb.root.materials.get(mi))
                    .and_then(|mat| mat.name.clone())
            })
            .unwrap_or(String::new());
        let lightmap_tex = meta.map(|m| m.lightmap.clone()).unwrap_or(String::new());
        let want_tangents = meta.is_some_and(|m| m.tangentspace);

        if kind == MeshKind::Skin {
            let partitions =
                partition_skin_mesh(&prepared, 16, options.auto_split_skin).map_err(|err| {
                    let listing: Vec<String> = err
                        .bone_vertex_counts
                        .iter()
                        .map(|&(di, count)| {
                            let bname = draft_nodes
                                .get(usize::from(di))
                                .map(|n| n.name.as_str())
                                .unwrap_or("?");
                            format!("{bname} ({count} verts)")
                        })
                        .collect();
                    let way_out = if options.auto_split_skin {
                        format!("Even {MAX_SKIN_PARTS} separate meshes are too few for it")
                    } else {
                        "Re-run with --auto-split-skin to partition automatically".to_string()
                    };
                    format!(
                        "SKIN mesh {node_name:?} uses {} bones (Odyssey limit is 16). \
                         {way_out}. Bones: {}",
                        err.bone_vertex_counts.len(),
                        listing.join(", ")
                    )
                })?;

            if partitions.len() > 1 {
                skin_splits += partitions.len() - 1;
            }

            // The tangents come from the whole mesh. Were they computed for each partition, a
            // vertex on a border would miss the triangles on the other side of it, and the
            // normal map would show the border as a seam.
            let whole_basis = want_tangents.then(|| {
                compute_tangent_basis(
                    &prepared.positions,
                    &prepared.normals,
                    &prepared.uv1,
                    &prepared.triangles,
                )
                .0
            });
            skin_parts += partitions.len();
            // Each part after the first one becomes a node of its own.
            let nodes = draft_nodes.len() + extra_nodes.len() + partitions.len() - 1;
            limits::at_most(
                "bone places in its skinned meshes",
                skin_parts.saturating_mul(nodes),
                limits::MAX_BONE_PLACES,
            )?;

            for (part_i, part) in partitions.into_iter().enumerate() {
                let part_name = if part_i == 0 {
                    node_name.clone()
                } else {
                    format!("{node_name}_p{part_i}")
                };
                if part.mesh.positions.len() > usize::from(u16::MAX) {
                    return Err(format!(
                        "skin partition {part_name:?} exceeds 65,535 vertices ({})",
                        part.mesh.positions.len()
                    ));
                }
                if let Some(whole) = &whole_basis {
                    let basis = (part.source.iter())
                        .map(|&vertex| whole[vertex as usize])
                        .collect();
                    tangent_basis_map.insert(part_name.to_ascii_lowercase(), basis);
                }
                let mdl_mesh = build_mdl_mesh(&part.mesh, meta, &diffuse_tex, &lightmap_tex, None);
                let bone_names: Vec<String> = part
                    .bone_nodes
                    .iter()
                    .map(|&di| draft_nodes[usize::from(di)].name.clone())
                    .collect();
                pending_skins.insert(
                    part_name.to_ascii_lowercase(),
                    PendingSkin {
                        bone_names,
                        vertex_slots: part.vertex_slots,
                        vertex_weights: part.vertex_weights,
                        joints: Rc::clone(&joints),
                        fixup_inv: local_fixup.inverse(),
                    },
                );

                let flags = FLAG_HEADER | FLAG_MESH | FLAG_SKIN;
                if part_i == 0 {
                    draft_nodes[draft_idx].flags = flags;
                    draft_nodes[draft_idx].mesh = Some(mdl_mesh);
                    apply_mesh_controllers(&mut draft_nodes[draft_idx].controllers, meta);
                } else {
                    let mut ctrls = Vec::new();
                    apply_mesh_controllers(&mut ctrls, meta);
                    extra_nodes.push(DraftNode {
                        name: part_name,
                        parent: draft_nodes[draft_idx].parent,
                        number: 0,
                        animated: draft_nodes[draft_idx].animated,
                        flags,
                        position: draft_nodes[draft_idx].position,
                        orientation: draft_nodes[draft_idx].orientation,
                        controllers: ctrls,
                        light: None,
                        mesh: Some(mdl_mesh),
                    });
                }
            }
        } else {
            let dangly = if kind == MeshKind::Dangly {
                let dm = meta.and_then(|m| m.dangly.as_ref());
                let displacement = dm.map_or(0.03, |d| d.displacement);
                let tightness = dm.map_or(1.0, |d| d.tightness);
                let period = dm.map_or(1.0, |d| d.period);
                let constraints = if let Some(rim) = dm.and_then(|d| d.curved_rim.as_ref()) {
                    bake_dangly_curved_rim(
                        &prepared.positions,
                        &prepared.triangles,
                        target_world,
                        rim,
                    )
                } else if prepared.dangly_constraints.len() == prepared.positions.len() {
                    prepared.dangly_constraints.clone()
                } else {
                    vec![0.0; prepared.positions.len()]
                };
                Some(Dangly {
                    displacement,
                    tightness,
                    period,
                    constraints,
                    positions: prepared.positions.clone(),
                })
            } else {
                None
            };

            if want_tangents {
                let (basis, _) = compute_tangent_basis(
                    &prepared.positions,
                    &prepared.normals,
                    &prepared.uv1,
                    &prepared.triangles,
                );
                tangent_basis_map.insert(node_key, basis);
            }

            let mdl_mesh = build_mdl_mesh(&prepared, meta, &diffuse_tex, &lightmap_tex, dangly);
            let flags = FLAG_HEADER
                | FLAG_MESH
                | if kind == MeshKind::Dangly {
                    FLAG_DANGLY
                } else {
                    0
                };
            draft_nodes[draft_idx].flags = flags;
            draft_nodes[draft_idx].mesh = Some(mdl_mesh);
            apply_mesh_controllers(&mut draft_nodes[draft_idx].controllers, meta);
        }
    }

    if !dangly_fallback_nodes.is_empty() && !options.allow_dangly_fallback {
        let details: Vec<String> = dangly_fallback_nodes
            .iter()
            .map(|(name, count)| format!("{name:?} ({count} verts)"))
            .collect();
        return Err(format!(
            "DANGLYMESH missing _KOTOR_CONSTRAINT/COLOR_0 attributes (and no dangly_curved_rim configured) on: {}. \
             Re-export GLB with vertex colors/attributes enabled, configure `dangly_curved_rim` in .kjkmdl.toml, \
             or pass `--allow-dangly-fallback` to explicitly pin missing vertices to 0.0.",
            details.join(", ")
        ));
    }

    // Append any extra sibling nodes created by `--auto-split-skin`.
    let mut next_number = draft_nodes
        .iter()
        .map(|n| n.number)
        .max()
        .unwrap_or(0)
        .saturating_add(1);
    for mut extra in extra_nodes {
        extra.number = next_number;
        next_number = next_number.saturating_add(1);
        draft_nodes.push(extra);
    }
    limits::at_most("nodes", draft_nodes.len(), limits::MAX_NODES)?;

    // Step 3: Materialize tree in depth-first order, then populate Skin bone_map/q_bones/t_bones
    // against final depth-first node indices and world transforms.
    let mut root_node = materialize_tree(&draft_nodes)?;
    finalize_skins(&mut root_node, &pending_skins);

    // Step 4: Animations.
    let animations = build_animations(
        glb,
        sidecar,
        reference,
        &root_node,
        options.preserve_skeleton,
    )?;

    let model = Model {
        name: sidecar.model.name.clone(),
        classification: sidecar.model.classification,
        subclassification: sidecar.model.subclassification,
        affected_by_fog: sidecar.model.affected_by_fog,
        supermodel: sidecar.model.supermodel.clone(),
        bounding_box: [0.0; 6],
        radius: 0.0,
        animation_scale: sidecar.model.anim_scale,
        root: root_node,
        animations,
    };

    // Step 5: Binary MDL/MDX serialization.
    let write_opts = WriteOptions {
        game,
        adjacency: AdjacencyMode::Compute,
        recompute_face_planes: true,
        recompute_bounds: true,
        tangent_basis: tangent_basis_map,
    };
    let (mdl_bytes, mdx_bytes) =
        write_model(&model, &write_opts).map_err(|e| format!("serializing MDL/MDX: {e}"))?;

    // Step 6: Automatic post-pack validation (re-parse exact written bytes!).
    let check_report = if !options.skip_check {
        let reparsed = Model::parse(&mdl_bytes, &mdx_bytes)
            .map_err(|e| format!("post-pack re-parse failed: {e}"))?;
        let mut check_opts = CheckOptions::replacement();
        check_opts.allow_bone_drift = options.allow_bone_drift;
        check_opts.expected_parents = sidecar
            .meshes
            .iter()
            .filter_map(|m| {
                m.reparent
                    .as_ref()
                    .map(|parent| (m.node.clone(), parent.clone()))
            })
            .collect();
        let report = check_model(&reparsed, reference, &check_opts);
        if !report.passed {
            let errs: Vec<String> = report
                .errors
                .iter()
                .map(|d| match &d.node {
                    Some(n) => format!("[{}] {}: {}", d.code, n, d.message),
                    None => format!("[{}] {}", d.code, d.message),
                })
                .collect();
            return Err(format!(
                "post-pack validation failed with {} error(s):\n  {}",
                errs.len(),
                errs.join("\n  ")
            ));
        }
        Some(report)
    } else {
        None
    };

    Ok(PackedModel {
        mdl: mdl_bytes,
        mdx: mdx_bytes,
        skin_splits,
        dangly_fallback_vertices,
        check_report,
    })
}

#[derive(Debug, Clone)]
struct DraftNode {
    name: String,
    parent: Option<usize>,
    number: u16,
    animated: bool,
    flags: u16,
    position: [f32; 3],
    orientation: [f32; 4],
    controllers: Vec<Controller>,
    light: Option<Light>,
    mesh: Option<Mesh>,
}

/// The flags of a lightsaber blade's node.
const BLADE_FLAGS: u16 = FLAG_HEADER | FLAG_MESH | FLAG_SABER;
/// Half the width of a blade's box, in metres. kjk draws every blade with
/// Jedi Academy's width, so only the box's length matters.
const BLADE_HALF_WIDTH: f32 = 0.01;

/// Adds a node for each blade of the hilt under the model's root. A blade
/// runs along its node's own +Z axis, and its mesh is a box as long as the
/// blade.
fn push_blades(draft: &mut Vec<DraftNode>, blades: &[BladeMeta]) -> Result<(), String> {
    for blade in blades {
        let mut mesh = build_mdl_mesh(&PreparedMesh::default(), None, &blade.texture, "", None);
        mesh.saber = true;
        mesh.shadow = false;
        let half = BLADE_HALF_WIDTH;
        mesh.bounds = [-half, -half, 0.0, half, half, blade.length];
        let node = DraftNode {
            flags: BLADE_FLAGS,
            orientation: rotation_from_z(blade.direction),
            mesh: Some(mesh),
            ..named_node(draft, "blade", &blade.name, blade.start)?
        };
        draft.push(node);
    }
    Ok(())
}

/// Adds a node for each point under the model's root.
fn push_points(draft: &mut Vec<DraftNode>, points: &[PointMeta]) -> Result<(), String> {
    for point in points {
        let node = named_node(draft, "point", &point.name, point.at)?;
        draft.push(node);
    }
    Ok(())
}

/// A node under the root of `draft` for the `what` with the name `name` at the
/// place `position`. The name must be new.
fn named_node(
    draft: &[DraftNode],
    what: &str,
    name: &str,
    position: [f32; 3],
) -> Result<DraftNode, String> {
    if draft
        .iter()
        .any(|node| node.name.eq_ignore_ascii_case(name))
    {
        return Err(format!(
            "the {what} {name:?} has the name of another part of the model. Name it differently"
        ));
    }
    let last = draft.iter().map(|node| node.number).max().unwrap_or(0);
    Ok(DraftNode {
        name: name.to_string(),
        parent: Some(0),
        number: last.saturating_add(1),
        animated: true,
        flags: FLAG_HEADER,
        position,
        orientation: [1.0, 0.0, 0.0, 0.0],
        controllers: Vec::new(),
        light: None,
        mesh: None,
    })
}

struct PendingSkin {
    bone_names: Vec<String>,
    vertex_slots: Vec<[f32; 4]>,
    vertex_weights: Vec<[f32; 4]>,
    joints: Rc<SkinJoints>,
    /// Turns a place on the mesh into the place that the `.glb` had for it.
    fixup_inv: DMat4,
}

/// The joints of one skin of a `.glb`.
#[derive(Default)]
struct SkinJoints {
    /// The place of each joint in the model's tree, when the tree has it.
    places: Vec<Option<u16>>,
    /// The bind matrix of each bone on KOTOR's axes, by the bone's name in
    /// lower case.
    matrices: HashMap<String, DMat4>,
}

impl SkinJoints {
    fn read(
        glb: &GlbDocument,
        skin: usize,
        name_to_draft: &HashMap<String, usize>,
    ) -> Result<SkinJoints, String> {
        let Some(skin) = glb.root.skins.get(skin) else {
            return Ok(SkinJoints::default());
        };
        let matrices = match skin.inverse_bind_matrices {
            Some(list) => glb.read_mat4(list)?,
            None => Vec::new(),
        };
        let mut read = SkinJoints::default();
        for (at, &joint) in skin.joints.iter().enumerate() {
            let node = glb.root.nodes.get(joint);
            let name = node.and_then(|node| node.name.as_deref()).unwrap_or("");
            let name = name.to_ascii_lowercase();
            let place = name_to_draft.get(&name).map(|&place| place as u16);
            read.places.push(place);
            if let Some(&matrix) = matrices.get(at) {
                read.matrices.insert(name, gltf_to_kotor_transform(matrix));
            }
        }
        Ok(read)
    }
}

fn compute_gltf_worlds_in_kotor(glb: &GlbDocument, parents: &[Option<usize>]) -> Vec<DMat4> {
    let n = glb.root.nodes.len();
    let mut cache: Vec<Option<DMat4>> = vec![None; n];
    fn world_of(
        i: usize,
        glb: &GlbDocument,
        parents: &[Option<usize>],
        cache: &mut [Option<DMat4>],
        depth: usize,
    ) -> DMat4 {
        if let Some(m) = cache[i] {
            return m;
        }
        if depth > 128 {
            return DMat4::IDENTITY;
        }
        let (t, r, s) = glb.root.nodes[i].trs();
        let local_g = DMat4::from_scale_rotation_translation(wide(s), unit_quat(r), wide(t));
        let world_g = match parents[i] {
            Some(p) => world_of(p, glb, parents, cache, depth + 1) * local_g,
            None => local_g,
        };
        cache[i] = Some(world_g);
        world_g
    }
    (0..n)
        .map(|i| gltf_to_kotor_transform(world_of(i, glb, parents, &mut cache, 0)))
        .collect()
}

fn compute_draft_worlds(nodes: &[DraftNode]) -> Vec<DMat4> {
    let n = nodes.len();
    let mut cache: Vec<Option<DMat4>> = vec![None; n];
    fn world_of(i: usize, nodes: &[DraftNode], cache: &mut [Option<DMat4>], depth: usize) -> DMat4 {
        if let Some(m) = cache[i] {
            return m;
        }
        if depth > 128 {
            return DMat4::IDENTITY;
        }
        let local = kotor_trs_mat4(nodes[i].position, nodes[i].orientation);
        let world = match nodes[i].parent {
            Some(p) if p < nodes.len() && p != i => world_of(p, nodes, cache, depth + 1) * local,
            _ => local,
        };
        cache[i] = Some(world);
        world
    }
    (0..n).map(|i| world_of(i, nodes, &mut cache, 0)).collect()
}

fn build_draft_node_tree(
    glb: &GlbDocument,
    sidecar: &Sidecar,
    reference: Option<&Model>,
    gltf_parents: &[Option<usize>],
    gltf_by_name: &HashMap<String, usize>,
    preserve_skeleton: bool,
) -> Result<Vec<DraftNode>, String> {
    let mut draft: Vec<DraftNode> = Vec::new();
    let mut by_name: HashMap<String, usize> = HashMap::new();

    if preserve_skeleton && let Some(ref_model) = reference {
        // Identify every reference node used as a skin bone so we never drop a bone node.
        let ref_flat = ref_model.nodes();
        let mut ref_bones: HashSet<String> = HashSet::new();
        for rn in &ref_flat {
            if let Some(skin) = rn.mesh.as_ref().and_then(|m| m.skin.as_ref()) {
                for (bi, &slot) in skin.bone_map.iter().enumerate() {
                    if slot.is_finite()
                        && (0.0..65535.0).contains(&slot)
                        && let Some(bn) = ref_flat.get(bi)
                    {
                        ref_bones.insert(bn.name.to_ascii_lowercase());
                    }
                }
            }
        }

        // The bones that a face file reads stay, although the stock eyeballs and eyelids are
        // rendered leaf meshes that a new head replaces.
        if (glb.root.nodes.iter())
            .filter_map(|gnode| gnode.name.as_deref())
            .any(|name| name.to_ascii_lowercase().starts_with(FACE_BONE_PREFIX))
        {
            ref_bones.extend(FACE_DRIVER_BONES.iter().map(|name| (*name).to_string()));
        }

        // Inherit the entire skeleton, hook, and interior hierarchy verbatim from reference.
        // Only rendered leaf mesh nodes not present in the replacement GLB are omitted
        // (they are replaced by the GLB's own mesh nodes below).
        #[allow(clippy::too_many_arguments)]
        fn collect_ref_skel(
            node: &Node,
            parent_idx: Option<usize>,
            draft: &mut Vec<DraftNode>,
            by_name: &mut HashMap<String, usize>,
            is_root: bool,
            model_name: &str,
            ref_bones: &HashSet<String>,
            glb: &GlbDocument,
            gltf_by_name: &HashMap<String, usize>,
        ) {
            let key = node.name.to_ascii_lowercase();
            let gltf_has_mesh = gltf_by_name
                .get(&key)
                .and_then(|&gi| glb.root.nodes[gi].mesh)
                .is_some();
            let is_leaf_rendered_mesh = !is_root
                && node.children.is_empty()
                && !ref_bones.contains(&key)
                && node.mesh.as_ref().is_some_and(|m| m.render);
            if is_leaf_rendered_mesh && !gltf_has_mesh {
                return;
            }

            let idx = draft.len();
            let name = if is_root {
                model_name.to_string()
            } else {
                node.name.clone()
            };
            by_name.entry(name.to_ascii_lowercase()).or_insert(idx);
            if is_root {
                by_name.entry(key).or_insert(idx);
            }
            // Strip old mesh flags from kept skeleton/interior nodes; GLB meshes will re-attach below.
            let kept_flags = if node.mesh.is_some() && !gltf_has_mesh {
                if node.light.is_some() {
                    FLAG_HEADER | FLAG_LIGHT
                } else {
                    FLAG_HEADER
                }
            } else {
                node.flags
            };
            draft.push(DraftNode {
                name,
                parent: parent_idx,
                number: node.number,
                animated: node.animated,
                flags: kept_flags,
                position: node.position,
                orientation: node.orientation,
                controllers: node.controllers.clone(),
                light: node.light.clone(),
                mesh: None,
            });
            if node.of_known_type() {
                for child in &node.children {
                    collect_ref_skel(
                        child,
                        Some(idx),
                        draft,
                        by_name,
                        false,
                        model_name,
                        ref_bones,
                        glb,
                        gltf_by_name,
                    );
                }
            }
        }
        collect_ref_skel(
            &ref_model.root,
            None,
            &mut draft,
            &mut by_name,
            true,
            &sidecar.model.name,
            &ref_bones,
            glb,
            gltf_by_name,
        );

        // Apply selective sidecar/GLB transform overrides before world-matrix & inverse-bind
        // construction, while preserving reference `animated` flags, hooks, lights & animations.
        for sn in &sidecar.nodes {
            if !sn.override_transform {
                continue;
            }
            let key = sn.name.to_ascii_lowercase();
            if let Some(&idx) = by_name.get(&key) {
                let (position, orientation) = if let Some(&gi) = gltf_by_name.get(&key) {
                    let (t, r, _) = glb.root.nodes[gi].trs();
                    (gltf_to_kotor_vec3(t), gltf_xyzw_to_kotor_wxyz(r))
                } else {
                    (sn.position, sn.orientation)
                };
                draft[idx].position = position;
                draft[idx].orientation = orientation;
            }
        }

        // Attach mesh nodes from sidecar and/or glTF under their declared parent (defaulting to root).
        let mut next_num = draft.iter().map(|n| n.number).max().unwrap_or(0) + 1;
        let sidecar_node_parents: HashMap<String, Option<String>> = sidecar
            .nodes
            .iter()
            .map(|n| (n.name.to_ascii_lowercase(), n.parent.clone()))
            .collect();

        for (gi, gnode) in glb.root.nodes.iter().enumerate() {
            if gnode.mesh.is_none() {
                continue;
            }
            let name = gnode.name.clone().unwrap_or_else(|| format!("mesh_{gi}"));
            let key = name.to_ascii_lowercase();
            if by_name.contains_key(&key) {
                continue;
            }
            let parent_idx = sidecar_node_parents
                .get(&key)
                .and_then(|p| p.as_ref())
                .and_then(|pname| by_name.get(&pname.to_ascii_lowercase()).copied())
                .or_else(|| {
                    gltf_parents[gi]
                        .and_then(|gp| glb.root.nodes[gp].name.as_ref())
                        .and_then(|pname| by_name.get(&pname.to_ascii_lowercase()).copied())
                })
                .unwrap_or(0);

            let idx = draft.len();
            by_name.insert(key, idx);
            draft.push(DraftNode {
                name,
                parent: Some(parent_idx),
                number: next_num,
                animated: true,
                flags: FLAG_HEADER | FLAG_MESH,
                position: [0.0, 0.0, 0.0],
                orientation: [1.0, 0.0, 0.0, 0.0],
                controllers: Vec::new(),
                light: None,
                mesh: None,
            });
            next_num = next_num.saturating_add(1);
        }

        // Attach the face bones (`fx_00` and so on) that the reference does not have, at the
        // place the GLB gives them. Without them, the vertices they move would hang on nothing.
        let mut new_bones: Vec<usize> = (glb.root.nodes.iter().enumerate())
            .filter(|(_, gnode)| {
                gnode.mesh.is_none()
                    && gnode.name.as_deref().is_some_and(|name| {
                        let key = name.to_ascii_lowercase();
                        key.starts_with(FACE_BONE_PREFIX) && !by_name.contains_key(&key)
                    })
            })
            .map(|(gi, _)| gi)
            .collect();
        while !new_bones.is_empty() {
            let left = new_bones.len();
            new_bones.retain(|&gi| {
                let gnode = &glb.root.nodes[gi];
                let name = gnode.name.clone().unwrap_or(String::new());
                let key = name.to_ascii_lowercase();
                let parent = (sidecar_node_parents.get(&key))
                    .cloned()
                    .flatten()
                    .or_else(|| glb.root.nodes[gltf_parents[gi]?].name.clone());
                let Some(&parent) = parent.and_then(|p| by_name.get(&p.to_ascii_lowercase()))
                else {
                    return true;
                };
                let (t, r, _) = gnode.trs();
                by_name.insert(key, draft.len());
                draft.push(DraftNode {
                    name,
                    parent: Some(parent),
                    number: next_num,
                    animated: true,
                    flags: FLAG_HEADER,
                    position: gltf_to_kotor_vec3(t),
                    orientation: gltf_xyzw_to_kotor_wxyz(r),
                    controllers: Vec::new(),
                    light: None,
                    mesh: None,
                });
                next_num = next_num.saturating_add(1);
                false
            });
            if new_bones.len() == left {
                let name = glb.root.nodes[new_bones[0]].name.as_deref();
                return Err(format!(
                    "face bone {:?} has no parent in the reference skeleton",
                    name.unwrap_or("?")
                ));
            }
        }
    } else if !sidecar.nodes.is_empty() {
        // First pass: register all sidecar nodes (preserving order & empty hooks).
        for (i, sn) in sidecar.nodes.iter().enumerate() {
            let key = sn.name.to_ascii_lowercase();
            by_name.entry(key.clone()).or_insert(i);

            // If glTF has this node, read its TRS (unless missing/pruned, in which case keep sidecar rest pose!).
            let (position, orientation) = if let Some(&gi) = gltf_by_name.get(&key) {
                let (t, r, _) = glb.root.nodes[gi].trs();
                (gltf_to_kotor_vec3(t), gltf_xyzw_to_kotor_wxyz(r))
            } else {
                (sn.position, sn.orientation)
            };

            let (flags, light, controllers) = match &sn.light {
                Some(lm) => (
                    FLAG_HEADER | FLAG_LIGHT,
                    Some(light_from_meta(lm)),
                    light_controllers(lm),
                ),
                None => (FLAG_HEADER, None, Vec::new()),
            };

            draft.push(DraftNode {
                name: sn.name.clone(),
                parent: None, // resolved in second pass
                number: sn.number,
                animated: sn.animated,
                flags,
                position,
                orientation,
                controllers,
                light,
                mesh: None,
            });
        }
        // Resolve parents for sidecar nodes.
        for (i, sn) in sidecar.nodes.iter().enumerate() {
            draft[i].parent = sn
                .parent
                .as_ref()
                .and_then(|p| by_name.get(&p.to_ascii_lowercase()).copied())
                .filter(|&pi| pi != i);
        }

        // Append any extra glTF nodes (e.g. new meshes authored in Blender) not listed in sidecar.nodes.
        let mut next_num = draft.iter().map(|n| n.number).max().unwrap_or(0) + 1;
        for (gi, gnode) in glb.root.nodes.iter().enumerate() {
            let name = gnode.name.clone().unwrap_or_else(|| format!("node_{gi}"));
            let key = name.to_ascii_lowercase();
            if by_name.contains_key(&key) {
                continue;
            }
            let (t, r, _) = gnode.trs();
            let parent_idx = gltf_parents[gi]
                .and_then(|gp| glb.root.nodes[gp].name.as_ref())
                .and_then(|pname| by_name.get(&pname.to_ascii_lowercase()).copied())
                .unwrap_or(0);
            let idx = draft.len();
            by_name.insert(key, idx);
            draft.push(DraftNode {
                name,
                parent: Some(parent_idx),
                number: next_num,
                animated: true,
                flags: FLAG_HEADER,
                position: gltf_to_kotor_vec3(t),
                orientation: gltf_xyzw_to_kotor_wxyz(r),
                controllers: Vec::new(),
                light: None,
                mesh: None,
            });
            next_num = next_num.saturating_add(1);
        }
    } else {
        // No [[nodes]] in sidecar: build directly from glTF scene hierarchy.
        if glb.root.nodes.is_empty() {
            return Err("GLB contains no nodes and sidecar has no [[nodes]]".into());
        }
        let scene_roots: Vec<usize> = glb
            .root
            .scenes
            .first()
            .map(|s| s.nodes.clone())
            .filter(|r| !r.is_empty())
            .unwrap_or_else(|| {
                (0..glb.root.nodes.len())
                    .filter(|&i| gltf_parents[i].is_none())
                    .collect()
            });

        // If glTF has multiple scene roots, wrap them under a model root dummy.
        let wrap_root = scene_roots.len() != 1
            || glb.root.nodes[scene_roots[0]]
                .name
                .as_deref()
                .is_none_or(|n| !n.eq_ignore_ascii_case(&sidecar.model.name));

        let root_parent = if wrap_root {
            draft.push(DraftNode {
                name: sidecar.model.name.clone(),
                parent: None,
                number: 0,
                animated: true,
                flags: FLAG_HEADER,
                position: [0.0; 3],
                orientation: [1.0, 0.0, 0.0, 0.0],
                controllers: Vec::new(),
                light: None,
                mesh: None,
            });
            by_name.insert(sidecar.model.name.to_ascii_lowercase(), 0);
            Some(0)
        } else {
            None
        };

        fn walk_gltf(
            gi: usize,
            parent: Option<usize>,
            glb: &GlbDocument,
            draft: &mut Vec<DraftNode>,
            by_name: &mut HashMap<String, usize>,
            visited: &mut HashSet<usize>,
        ) {
            if !visited.insert(gi) {
                return;
            }
            let gnode = &glb.root.nodes[gi];
            let name = gnode.name.clone().unwrap_or_else(|| format!("node_{gi}"));
            let (t, r, _) = gnode.trs();
            let idx = draft.len();
            by_name.entry(name.to_ascii_lowercase()).or_insert(idx);
            draft.push(DraftNode {
                name,
                parent,
                number: idx as u16,
                animated: true,
                flags: FLAG_HEADER,
                position: gltf_to_kotor_vec3(t),
                orientation: gltf_xyzw_to_kotor_wxyz(r),
                controllers: Vec::new(),
                light: None,
                mesh: None,
            });
            for &child in &gnode.children {
                walk_gltf(child, Some(idx), glb, draft, by_name, visited);
            }
        }
        let mut visited = HashSet::new();
        for r in scene_roots {
            walk_gltf(r, root_parent, glb, &mut draft, &mut by_name, &mut visited);
        }
    }

    if draft.is_empty() {
        return Err("no nodes to compile".into());
    }

    // Apply explicit `[[meshes]].reparent` overrides (even under `--preserve-skeleton`),
    // updating each reparented node's local TRS so its world rest transform is preserved identically.
    if sidecar.meshes.iter().any(|m| m.reparent.is_some()) {
        let old_worlds = compute_draft_worlds(&draft);
        for mesh_meta in &sidecar.meshes {
            let Some(target_parent_name) = &mesh_meta.reparent else {
                continue;
            };
            let node_key = mesh_meta.node.to_ascii_lowercase();
            let target_key = target_parent_name.to_ascii_lowercase();
            let &node_idx = by_name.get(&node_key).ok_or_else(|| {
                format!(
                    "[[meshes]] reparent: mesh node {:?} not found in node tree",
                    mesh_meta.node
                )
            })?;
            let &target_idx = by_name.get(&target_key).ok_or_else(|| {
                format!(
                    "[[meshes]] reparent: target parent {:?} for mesh {:?} not found in node tree",
                    target_parent_name, mesh_meta.node
                )
            })?;
            if target_idx == node_idx {
                return Err(format!(
                    "[[meshes]] reparent: mesh node {:?} cannot be parented to itself",
                    mesh_meta.node
                ));
            }
            // Reject cycles (target_idx cannot be a descendant of node_idx).
            let mut cur = Some(target_idx);
            let mut hops = 0usize;
            while let Some(ci) = cur {
                if ci == node_idx {
                    return Err(format!(
                        "[[meshes]] reparent: parenting {:?} under {:?} would create a cycle",
                        mesh_meta.node, target_parent_name
                    ));
                }
                hops += 1;
                if hops > draft.len() {
                    break;
                }
                cur = draft[ci].parent;
            }
            let local_new = old_worlds[target_idx].inverse() * old_worlds[node_idx];
            let (position, orientation) = mat4_to_kotor_trs(local_new);
            draft[node_idx].parent = Some(target_idx);
            draft[node_idx].position = position;
            draft[node_idx].orientation = orientation;
        }
    }

    Ok(draft)
}

#[allow(clippy::too_many_arguments)]
fn extract_gltf_mesh(
    glb: &GlbDocument,
    gltf_mesh_idx: usize,
    local_fixup: DMat4,
    kind: MeshKind,
    meta: Option<&MeshMeta>,
    joints: &SkinJoints,
    fallback_bone_draft_idx: usize,
) -> Result<(PreparedMesh, usize), String> {
    let gmesh = glb
        .root
        .meshes
        .get(gltf_mesh_idx)
        .ok_or_else(|| format!("glTF mesh index {gltf_mesh_idx} out of range"))?;

    let mut positions: Vec<[f32; 3]> = Vec::new();
    let mut normals: Vec<[f32; 3]> = Vec::new();
    let mut uv1: Vec<[f32; 2]> = Vec::new();
    let mut uv2: Vec<[f32; 2]> = Vec::new();
    let mut triangles: Vec<[u32; 3]> = Vec::new();
    let mut skin_node_indices: Vec<[u16; 4]> = Vec::new();
    let mut skin_weights: Vec<[f32; 4]> = Vec::new();
    let mut dangly_constraints: Vec<f32> = Vec::new();
    let mut missing_dangly_count = 0usize;

    let normal_mat = local_fixup.inverse().transpose();
    let has_any_uv2 = gmesh
        .primitives
        .iter()
        .any(|p| p.attributes.contains_key("TEXCOORD_1"));

    for prim in &gmesh.primitives {
        if prim.mode.unwrap_or(4) != 4 {
            continue;
        }
        let Some(&pos_acc) = prim.attributes.get("POSITION") else {
            continue;
        };
        let raw_pos = glb.read_vec3(pos_acc)?;
        let vcount = raw_pos.len();
        if let Some((name, count)) = prim
            .attributes
            .iter()
            .filter_map(|(name, &acc)| Some((name, glb.accessor(acc).ok()?.count)))
            .find(|&(_, count)| count != vcount)
        {
            return Err(format!(
                "{name} has {count} values, but the mesh has {vcount} vertices"
            ));
        }
        let base_v = positions.len() as u32;

        let raw_norm = match prim.attributes.get("NORMAL") {
            Some(&acc) => Some(glb.read_vec3(acc)?),
            None => None,
        };
        let raw_uv1 = match prim.attributes.get("TEXCOORD_0") {
            Some(&acc) => Some(glb.read_vec2(acc)?),
            None => None,
        };
        let raw_uv2 = match prim.attributes.get("TEXCOORD_1") {
            Some(&acc) => Some(glb.read_vec2(acc)?),
            None => None,
        };
        let raw_joints = match prim.attributes.get("JOINTS_0") {
            Some(&acc) => Some(glb.read_joints_u16(acc)?),
            None => None,
        };
        let raw_weights = match prim.attributes.get("WEIGHTS_0") {
            Some(&acc) => Some(glb.read_vec4(acc)?),
            None => None,
        };
        let raw_kotor_c = match prim.attributes.get("_KOTOR_CONSTRAINT") {
            Some(&acc) => Some(glb.read_f32_scalar(acc)?),
            None => None,
        };
        let raw_color = match prim.attributes.get("COLOR_0") {
            Some(&acc) => Some(glb.read_vec4(acc)?),
            None => None,
        };

        for i in 0..vcount {
            let pk = wide(gltf_to_kotor_vec3(raw_pos[i]));
            let place = narrow(local_fixup.transform_point3(pk));
            if !place.iter().all(|v| v.abs() <= limits::MAX_DISTANCE) {
                return Err(format!(
                    "vertex {i} is at {place:?}. A vertex must be within {} metres of the origin",
                    limits::MAX_DISTANCE
                ));
            }
            positions.push(place);

            if let Some(norms) = &raw_norm {
                let nk = wide(gltf_to_kotor_vec3(norms[i]));
                let tn = normal_mat.transform_vector3(nk);
                normals.push(narrow(tn.normalize_or(DVec3::Z)));
            }

            let u1 = raw_uv1
                .as_ref()
                .and_then(|u| u.get(i).copied())
                .map(gltf_to_kotor_uv)
                .unwrap_or([0.0, 0.0]);
            uv1.push(u1);

            if has_any_uv2 {
                let u2 = raw_uv2
                    .as_ref()
                    .and_then(|u| u.get(i).copied())
                    .map(gltf_to_kotor_uv)
                    .unwrap_or([0.0, 0.0]);
                uv2.push(u2);
            }

            if kind == MeshKind::Skin {
                let mut j_out = [fallback_bone_draft_idx as u16; 4];
                let mut w_out = [0.0f32; 4];
                if let (Some(js), Some(ws)) = (&raw_joints, &raw_weights) {
                    let mut sum = 0.0f32;
                    for k in 0..4 {
                        let w = ws[i][k];
                        if w.is_finite() && w > 0.0 {
                            let mapped = (joints.places)
                                .get(usize::from(js[i][k]))
                                .copied()
                                .flatten()
                                .unwrap_or(fallback_bone_draft_idx as u16);
                            j_out[k] = mapped;
                            w_out[k] = w;
                            sum += w;
                        }
                    }
                    if sum > 0.0 {
                        for w in &mut w_out {
                            *w /= sum;
                        }
                    } else {
                        w_out[0] = 1.0;
                    }
                } else {
                    w_out[0] = 1.0;
                }
                skin_node_indices.push(j_out);
                skin_weights.push(w_out);
            }

            if kind == MeshKind::Dangly {
                let has_curved_rim = meta
                    .and_then(|m| m.dangly.as_ref())
                    .and_then(|d| d.curved_rim.as_ref())
                    .is_some();
                if let Some(kc) = raw_kotor_c.as_ref().and_then(|v| v.get(i).copied()) {
                    let v = if kc.is_finite() {
                        (kc.clamp(0.0, 1.0) * 255.0).clamp(0.0, 255.0)
                    } else {
                        0.0
                    };
                    dangly_constraints.push(v);
                } else if let Some(col) = raw_color.as_ref().and_then(|v| v.get(i).copied()) {
                    let v = if col[0].is_finite() {
                        (col[0].clamp(0.0, 1.0) * 255.0).clamp(0.0, 255.0)
                    } else {
                        0.0
                    };
                    dangly_constraints.push(v);
                } else {
                    if !has_curved_rim {
                        missing_dangly_count += 1;
                    }
                    dangly_constraints.push(0.0);
                }
            }
        }

        let prim_indices: Vec<u32> = match prim.indices {
            Some(idx_acc) => glb.read_indices(idx_acc)?,
            None => (0..vcount as u32).collect(),
        };
        if let Some(vertex) = prim_indices.iter().find(|&&v| v as usize >= vcount) {
            return Err(format!(
                "a triangle names vertex {vertex}, but the mesh has {vcount} vertices"
            ));
        }
        for tri in prim_indices.as_chunks::<3>().0 {
            triangles.push([base_v + tri[0], base_v + tri[1], base_v + tri[2]]);
        }
    }

    if normals.len() != positions.len() {
        normals = compute_vertex_normals(&positions, &triangles);
    }

    Ok((
        PreparedMesh {
            positions,
            normals,
            uv1,
            uv2,
            triangles,
            skin_node_indices,
            skin_weights,
            dangly_constraints,
        },
        missing_dangly_count,
    ))
}

fn build_mdl_mesh(
    prepared: &PreparedMesh,
    meta: Option<&MeshMeta>,
    diffuse_tex: &str,
    lightmap_tex: &str,
    dangly: Option<Dangly>,
) -> Mesh {
    let faces: Vec<Face> = prepared
        .triangles
        .iter()
        .map(|&[a, b, c]| Face {
            normal: [0.0, 0.0, 1.0],
            distance: 0.0,
            material: 0,
            adjacent: [u16::MAX; 3],
            vertices: [a as u16, b as u16, c as u16],
        })
        .collect();
    let indices: Vec<u16> = faces.iter().flat_map(|f| f.vertices).collect();

    Mesh {
        bounds: [0.0; 6],
        textures: [
            diffuse_tex.to_string(),
            lightmap_tex.to_string(),
            String::new(),
            String::new(),
        ],
        diffuse: meta.map_or(FULL_LIGHT, |m| m.diffuse),
        ambient: meta.map_or(FULL_LIGHT, |m| m.ambient),
        transparency_hint: meta.map_or(0, |m| m.transparency_hint),
        render: meta.is_none_or(|m| m.render),
        shadow: meta.is_none_or(|m| m.shadow),
        lightmapped: meta.map_or(!lightmap_tex.is_empty(), |m| m.lightmapped),
        background: meta.is_some_and(|m| m.background),
        beaming: meta.is_some_and(|m| m.beaming),
        rotate_texture: meta.is_some_and(|m| m.rotate_texture),
        animate_uv: None,
        positions: prepared.positions.clone(),
        normals: prepared.normals.clone(),
        uv1: prepared.uv1.clone(),
        uv2: prepared.uv2.clone(),
        faces,
        indices,
        skin: None,
        dangly,
        aabb: None,
        saber: false,
    }
}

fn apply_mesh_controllers(controllers: &mut Vec<Controller>, meta: Option<&MeshMeta>) {
    let Some(meta) = meta else {
        return;
    };
    if (meta.alpha - 1.0).abs() > 1e-5 && !controllers.iter().any(|c| c.kind == CONTROLLER_ALPHA) {
        controllers.push(Controller {
            kind: CONTROLLER_ALPHA,
            columns: 1,
            bezier: false,
            times: vec![0.0],
            values: vec![meta.alpha],
        });
    }
    if meta.self_illum.iter().any(|v| v.abs() > 1e-5)
        && !controllers.iter().any(|c| c.kind == CONTROLLER_SELF_ILLUM)
    {
        controllers.push(Controller {
            kind: CONTROLLER_SELF_ILLUM,
            columns: 3,
            bezier: false,
            times: vec![0.0],
            values: meta.self_illum.to_vec(),
        });
    }
}

fn light_from_meta(lm: &LightMeta) -> Light {
    Light {
        flare_radius: lm.flare_radius,
        priority: lm.priority,
        ambient_only: lm.ambient_only,
        dynamic_type: lm.dynamic_type,
        affect_dynamic: lm.affect_dynamic,
        shadow: lm.shadow,
        flare: lm.flare,
        fading: lm.fading,
    }
}

fn light_controllers(lm: &LightMeta) -> Vec<Controller> {
    vec![
        Controller {
            kind: CONTROLLER_LIGHT_COLOR,
            columns: 3,
            bezier: false,
            times: vec![0.0],
            values: lm.color.to_vec(),
        },
        Controller {
            kind: CONTROLLER_LIGHT_RADIUS,
            columns: 1,
            bezier: false,
            times: vec![0.0],
            values: vec![lm.radius],
        },
        Controller {
            kind: CONTROLLER_LIGHT_MULTIPLIER,
            columns: 1,
            bezier: false,
            times: vec![0.0],
            values: vec![lm.multiplier],
        },
    ]
}

fn materialize_tree(draft: &[DraftNode]) -> Result<Node, String> {
    let mut children_by_parent: Vec<Vec<usize>> = vec![Vec::new(); draft.len()];
    let mut root_idx: Option<usize> = None;
    for (i, d) in draft.iter().enumerate() {
        match d.parent {
            Some(p) if p < draft.len() && p != i => children_by_parent[p].push(i),
            _ => {
                if let Some(root) = root_idx {
                    children_by_parent[root].push(i);
                } else {
                    root_idx = Some(i);
                }
            }
        }
    }
    let root_idx = root_idx.ok_or("no root node found")?;
    fn build(i: usize, draft: &[DraftNode], kids: &[Vec<usize>]) -> Node {
        let d = &draft[i];
        let children = kids[i].iter().map(|&c| build(c, draft, kids)).collect();
        Node {
            flags: d.flags,
            number: d.number,
            name: d.name.clone(),
            position: d.position,
            orientation: d.orientation,
            controllers: d.controllers.clone(),
            light: d.light.clone(),
            reference: None,
            emitter: None,
            mesh: d.mesh.clone(),
            children,
            animated: d.animated,
        }
    }
    Ok(build(root_idx, draft, &children_by_parent))
}

fn finalize_skins(root: &mut Node, pending: &HashMap<String, PendingSkin>) {
    if pending.is_empty() {
        return;
    }
    // Collect final depth-first node names and KOTOR world matrices.
    let mut node_names: Vec<String> = Vec::new();
    let mut node_worlds: Vec<DMat4> = Vec::new();
    fn collect_worlds(
        node: &Node,
        parent_world: DMat4,
        names: &mut Vec<String>,
        worlds: &mut Vec<DMat4>,
    ) {
        let world = parent_world * kotor_trs_mat4(node.position, node.orientation);
        names.push(node.name.to_ascii_lowercase());
        worlds.push(world);
        if node.of_known_type() {
            for child in &node.children {
                collect_worlds(child, world, names, worlds);
            }
        }
    }
    collect_worlds(root, DMat4::IDENTITY, &mut node_names, &mut node_worlds);
    let total_nodes = node_names.len();
    let name_to_idx: HashMap<&str, usize> = node_names
        .iter()
        .enumerate()
        .map(|(i, n)| (n.as_str(), i))
        .collect();

    fn assign_skins(
        node: &mut Node,
        cursor: &mut usize,
        node_names: &[String],
        node_worlds: &[DMat4],
        name_to_idx: &HashMap<&str, usize>,
        pending: &HashMap<String, PendingSkin>,
        total_nodes: usize,
    ) {
        let my_idx = *cursor;
        *cursor += 1;
        let my_world = node_worlds[my_idx];
        let key = node.name.to_ascii_lowercase();
        if let Some(ps) = pending.get(&key)
            && let Some(mesh) = node.mesh.as_mut()
        {
            let mut bone_map = vec![-1.0f32; total_nodes];
            for (slot, bname) in ps.bone_names.iter().enumerate() {
                if let Some(&bidx) = name_to_idx.get(bname.to_ascii_lowercase().as_str()) {
                    bone_map[bidx] = slot as f32;
                }
            }
            let mut q_bones = Vec::with_capacity(total_nodes);
            let mut t_bones = Vec::with_capacity(total_nodes);
            for i in 0..total_nodes {
                let ibm = (ps.joints.matrices.get(&node_names[i]))
                    .map(|&matrix| matrix * ps.fixup_inv)
                    .unwrap_or_else(|| node_worlds[i].inverse() * my_world);
                let (position, orientation) = mat4_to_kotor_trs(ibm);
                q_bones.push(orientation);
                t_bones.push(position);
            }
            mesh.skin = Some(Skin {
                bone_map,
                q_bones,
                t_bones,
                weights: ps.vertex_weights.clone(),
                bones: ps.vertex_slots.clone(),
            });
        }
        if node.of_known_type() {
            for child in &mut node.children {
                assign_skins(
                    child,
                    cursor,
                    node_names,
                    node_worlds,
                    name_to_idx,
                    pending,
                    total_nodes,
                );
            }
        }
    }

    let mut cursor = 0;
    assign_skins(
        root,
        &mut cursor,
        &node_names,
        &node_worlds,
        &name_to_idx,
        pending,
        total_nodes,
    );
}

fn build_animations(
    glb: &GlbDocument,
    sidecar: &Sidecar,
    reference: Option<&Model>,
    model_root: &Node,
    preserve_skeleton: bool,
) -> Result<Vec<Animation>, String> {
    if preserve_skeleton
        && let Some(ref_model) = reference
        && !ref_model.animations.is_empty()
    {
        return Ok(ref_model.animations.clone());
    }
    if glb.root.animations.is_empty() {
        if let Some(ref_model) = reference
            && !ref_model.animations.is_empty()
        {
            return Ok(ref_model.animations.clone());
        }
        return Ok(Vec::new());
    }

    // Build rest-position lookup for model nodes so glTF absolute translations convert
    // back to KOTOR relative position offsets `(pos - rest_pos) / anim_scale`.
    let mut rest_by_name: HashMap<String, (u16, [f32; 3])> = HashMap::new();
    fn gather_rest(node: &Node, out: &mut HashMap<String, (u16, [f32; 3])>) {
        out.entry(node.name.to_ascii_lowercase())
            .or_insert((node.number, node.position));
        if node.of_known_type() {
            for c in &node.children {
                gather_rest(c, out);
            }
        }
    }
    gather_rest(model_root, &mut rest_by_name);

    let anim_scale = if sidecar.model.anim_scale.abs() > 1e-6 {
        sidecar.model.anim_scale
    } else {
        1.0
    };
    let meta_by_name: HashMap<String, &crate::sidecar::AnimMeta> = sidecar
        .animations
        .iter()
        .map(|a| (a.name.to_ascii_lowercase(), a))
        .collect();

    let mut out = Vec::with_capacity(glb.root.animations.len());
    for (ai, ganim) in glb.root.animations.iter().enumerate() {
        let anim_name = ganim.name.clone().unwrap_or_else(|| format!("anim_{ai}"));
        let meta = meta_by_name.get(&anim_name.to_ascii_lowercase()).copied();

        let mut max_time = 0.0f32;
        let mut tracks: BTreeMap<String, Vec<Controller>> = BTreeMap::new();
        for ch in &ganim.channels {
            let Some(target_node_idx) = ch.target.node else {
                continue;
            };
            let Some(target_name) = glb
                .root
                .nodes
                .get(target_node_idx)
                .and_then(|n| n.name.as_deref())
            else {
                continue;
            };
            let Some(sampler) = ganim.samplers.get(ch.sampler) else {
                continue;
            };
            let times = glb.read_f32_scalar(sampler.input)?;
            for &t in &times {
                if t.is_finite() {
                    max_time = max_time.fmax(t);
                }
            }
            let key = target_name.to_ascii_lowercase();
            let rest_pos = rest_by_name.get(&key).map_or([0.0; 3], |(_, p)| *p);

            match ch.target.path.as_str() {
                "translation" => {
                    let vals = glb.read_vec3(sampler.output)?;
                    if vals.len() == times.len() {
                        let mut flat = Vec::with_capacity(vals.len() * 3);
                        for v in vals {
                            let k = gltf_to_kotor_vec3(v);
                            flat.push((k[0] - rest_pos[0]) / anim_scale);
                            flat.push((k[1] - rest_pos[1]) / anim_scale);
                            flat.push((k[2] - rest_pos[2]) / anim_scale);
                        }
                        tracks
                            .entry(target_name.to_string())
                            .or_default()
                            .push(Controller {
                                kind: CONTROLLER_POSITION,
                                columns: 3,
                                bezier: false,
                                times,
                                values: flat,
                            });
                    }
                }
                "rotation" => {
                    let vals = glb.read_vec4(sampler.output)?;
                    if vals.len() == times.len() {
                        let mut flat = Vec::with_capacity(vals.len() * 4);
                        for q in vals {
                            let kq = gltf_xyzw_to_kotor_xyzw(q);
                            flat.extend_from_slice(&kq);
                        }
                        tracks
                            .entry(target_name.to_string())
                            .or_default()
                            .push(Controller {
                                kind: CONTROLLER_ORIENTATION,
                                columns: 4,
                                bezier: false,
                                times,
                                values: flat,
                            });
                    }
                }
                _ => {}
            }
        }

        let anim_children: Vec<Node> = tracks
            .into_iter()
            .filter(|(n, _)| !n.eq_ignore_ascii_case(&sidecar.model.name))
            .map(|(n, controllers)| {
                let number = rest_by_name
                    .get(&n.to_ascii_lowercase())
                    .map_or(0, |(num, _)| *num);
                Node {
                    flags: FLAG_HEADER,
                    number,
                    name: n,
                    position: [0.0; 3],
                    orientation: [1.0, 0.0, 0.0, 0.0],
                    controllers,
                    light: None,
                    reference: None,
                    emitter: None,
                    mesh: None,
                    children: Vec::new(),
                    animated: false,
                }
            })
            .collect();

        let anim_root = Node {
            flags: FLAG_HEADER,
            number: 0,
            name: sidecar.model.name.clone(),
            position: [0.0; 3],
            orientation: [1.0, 0.0, 0.0, 0.0],
            controllers: Vec::new(),
            light: None,
            reference: None,
            emitter: None,
            mesh: None,
            children: anim_children,
            animated: false,
        };

        out.push(Animation {
            name: anim_name,
            length: meta.map_or(max_time, |m| m.length),
            transition: meta.map_or(0.25, |m| m.transition),
            root_name: meta
                .map(|m| m.root_name.clone())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| sidecar.model.name.clone()),
            events: meta.map_or_else(Vec::new, |m| m.events.clone()),
            root: anim_root,
        });
    }

    Ok(out)
}

fn is_head_model(model: &Model, head_mode_override: Option<bool>) -> bool {
    if let Some(flag) = head_mode_override {
        return flag;
    }
    let has_facial_bone = model.nodes().iter().any(|n| {
        let lower = n.name.to_ascii_lowercase();
        FACIAL_LOCK_BONES.contains(&lower.as_str())
    });
    if has_facial_bone {
        return true;
    }
    let has_headhook = model
        .nodes()
        .iter()
        .any(|n| n.name.eq_ignore_ascii_case("headhook"));
    let lower = model.name.to_ascii_lowercase();
    !has_headhook && (lower.starts_with("pfh") || lower.starts_with("pmh"))
}

fn rename_sidecar_for_lod(sidecar: &Sidecar, lod_name: &str) -> Sidecar {
    let old_name = sidecar.model.name.clone();
    let mut cloned = sidecar.clone();
    cloned.model.name = lod_name.to_string();
    if let Some(first) = cloned.nodes.first_mut()
        && first.name.eq_ignore_ascii_case(&old_name)
    {
        first.name = lod_name.to_string();
    }
    for node in &mut cloned.nodes {
        if node
            .parent
            .as_deref()
            .is_some_and(|p| p.eq_ignore_ascii_case(&old_name))
        {
            node.parent = Some(lod_name.to_string());
        }
    }
    for mesh in &mut cloned.meshes {
        if mesh
            .reparent
            .as_deref()
            .is_some_and(|p| p.eq_ignore_ascii_case(&old_name))
        {
            mesh.reparent = Some(lod_name.to_string());
        }
    }
    for anim in &mut cloned.animations {
        if anim.root_name.eq_ignore_ascii_case(&old_name) {
            anim.root_name = lod_name.to_string();
        }
    }
    cloned
}

fn model_mesh_totals(model: &Model) -> (usize, usize) {
    let mut verts = 0usize;
    let mut tris = 0usize;
    for node in model.nodes() {
        if let Some(mesh) = &node.mesh {
            verts += mesh.positions.len();
            tris += mesh.faces.len();
        }
    }
    (verts, tris)
}

fn write_model_lod_toml(path: &Path, lod1: &str, lod2: &str) -> Result<(), String> {
    let mut doc = if path.exists() {
        let existing =
            fs::read_to_string(path).map_err(|e| format!("reading {}: {e}", path.display()))?;
        existing
            .parse::<toml_edit::DocumentMut>()
            .map_err(|e| format!("parsing {}: {e}", path.display()))?
    } else {
        toml_edit::DocumentMut::new()
    };
    let lod_tbl = doc
        .entry("lod")
        .or_insert_with(|| toml_edit::Item::Table(toml_edit::Table::new()));
    if let Some(tbl) = lod_tbl.as_table_mut() {
        tbl["lod1"] = toml_edit::value(lod1.to_ascii_lowercase());
        tbl["lod2"] = toml_edit::value(lod2.to_ascii_lowercase());
    }
    fs::write(path, doc.to_string()).map_err(|e| format!("writing {}: {e}", path.display()))?;
    Ok(())
}
