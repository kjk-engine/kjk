//! Pure-Rust parametric character & equipment generator (`crates/character_gen`).
//!
//! Evaluates frozen Meta MHR v1.2.2 (`Apache-2.0`) templates into valid KOTOR
//! `.mdl`/`.mdx` + `_lod1`/`_lod2` + `.tpc` + `models/<head>.toml` + `NOTICE`
//! mods compiled and contract-checked through `odyssey_mdl`.

pub mod arms_out;
pub mod bank;
pub mod body;
pub mod cloth;
pub mod dressing;
pub mod equip;
pub mod follow;
pub mod glb_out;
pub mod head;
pub mod helper_joints;
pub mod mhr;
pub mod notice;
pub mod people;
pub mod person;
pub mod recipe;
pub mod regions;
pub mod shape;
pub mod soft_body;
pub mod swing;
pub mod textures;
pub mod undressed;
pub mod wardrobe;

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use fmt_odyssey::mdl::Model;
use odyssey_mdl::check::{CheckOptions, check_model};
use odyssey_mdl::pack::{PackOptions, PackOutput, pack_file};
use serde::Serialize;

use crate::body::evaluate_fitted_body;
use crate::equip::conform_equipment;
use crate::glb_out::write_glb_from_reference;
use crate::head::generate_head_meshes;
use crate::mhr::MhrPack;
use crate::notice::write_mod_notices;
use crate::recipe::{CharacterRecipe, EquipManifest};
use crate::textures::{
    GeneratedTextureSet, generate_equipment_texture_set, generate_eye_texture_set,
    generate_hair_texture_set, generate_skin_texture_set, generate_teeth_texture_set,
};

/// Options controlling `generate_head_mod` and `bind_equipment_mod`.
#[derive(Debug, Clone)]
pub struct GenerateOptions {
    /// Emit sibling `_lod1` / `_lod2` models validated against LOD0.
    pub generate_lods: bool,
    /// Optional path to Apache-2.0 `LICENSE.txt` from MHR to copy alongside `NOTICE`.
    pub mhr_license_path: Option<PathBuf>,
}

impl Default for GenerateOptions {
    fn default() -> Self {
        Self {
            generate_lods: true,
            mhr_license_path: None,
        }
    }
}

/// Summary returned by `generate_head_mod`.
#[derive(Debug, Clone, Serialize)]
pub struct HeadGenSummary {
    pub model_name: String,
    pub recipe_hash: String,
    pub skin_texture: String,
    pub mdl_path: PathBuf,
    pub mdx_path: PathBuf,
    pub lod_count: usize,
    pub textures_written: usize,
    pub max_bone_drift_mm: f32,
    pub max_skin_bones: usize,
    pub dangly_fallback_vertices: usize,
    pub model_toml_path: PathBuf,
    pub notice_path: PathBuf,
}

/// Summary returned by `bind_equipment_mod`.
#[derive(Debug, Clone, Serialize)]
pub struct EquipBindSummary {
    pub model_name: String,
    pub kind: String,
    pub min_clearance_mm: f32,
    pub dangly_vertices: usize,
    pub mdl_path: PathBuf,
    pub mdx_path: PathBuf,
    pub lod_count: usize,
    pub skin_splits: usize,
    pub max_bone_drift_mm: f32,
    pub max_skin_bones: usize,
    pub dangly_fallback_vertices: usize,
    pub notice_path: PathBuf,
}

/// Generates a complete parametric MHR head mod (`.mdl`/`.mdx`, LOD1/LOD2, `.tpc` PBR maps,
/// `models/<name>.toml`, and Apache-2.0 `NOTICE`) directly from `pack` + `recipe` + `reference_mdl`.
pub fn generate_head_mod(
    pack: &MhrPack,
    recipe: &CharacterRecipe,
    reference_mdl: &Path,
    out_mod_dir: &Path,
    options: &GenerateOptions,
) -> Result<HeadGenSummary, String> {
    let (ref_mdl, ref_mdx) = odyssey_mdl::read_mdl_mdx(reference_mdl)?;
    let reference = Model::parse(&ref_mdl, &ref_mdx)
        .map_err(|e| format!("parsing reference {}: {e}", reference_mdl.display()))?;

    let override_dir = out_mod_dir.join("override");
    let models_dir = out_mod_dir.join("models");
    let work_dir = out_mod_dir.join(".work_char_gen");
    let tex_dir = work_dir.join("textures");
    for d in [&override_dir, &models_dir, &work_dir, &tex_dir] {
        fs::create_dir_all(d).map_err(|e| format!("creating {}: {e}", d.display()))?;
    }

    let gen_head = generate_head_meshes(pack, recipe, &reference)?;

    let glb_path = work_dir.join(format!("{}.glb", recipe.name));
    write_glb_from_reference(&reference, &gen_head.meshes, &glb_path)?;

    // Synthesize shared-palette skin + eye + teeth + hair textures
    let mut tex_sets = vec![
        generate_skin_texture_set(recipe, &tex_dir)?,
        generate_eye_texture_set(recipe, &gen_head.eye_stem, &tex_dir)?,
        generate_teeth_texture_set(&gen_head.teeth_stem, &tex_dir)?,
    ];
    if gen_head
        .meshes
        .iter()
        .any(|m| m.material_name == gen_head.hair_stem)
    {
        tex_sets.push(generate_hair_texture_set(
            recipe,
            &gen_head.hair_stem,
            &tex_dir,
        )?);
    }

    let sidecar_path = work_dir.join(format!("{}.kjkmdl.toml", recipe.name));
    let sidecar_toml = build_head_sidecar_toml(recipe, &reference, &gen_head, &tex_sets);
    odyssey_mdl::write_file_atomic(&sidecar_path, sidecar_toml.as_bytes())?;

    let mut pack_opts = PackOptions::standard();
    pack_opts.reference = Some(reference_mdl.to_path_buf());
    pack_opts.preserve_skeleton = true;
    // Track A head contract: NEVER auto-split the face!
    pack_opts.auto_split_skin = false;
    pack_opts.optimize_cache = true;
    pack_opts.generate_lods = options.generate_lods;

    let packed: PackOutput = pack_file(&glb_path, &sidecar_path, &override_dir, &pack_opts)?;
    let report = packed
        .check_report
        .ok_or("odyssey_mdl::pack_file returned no CheckReport")?;
    if !report.passed {
        return Err(format!("packed head failed check: {:?}", report.errors));
    }

    // Upsert `[eyelids]` & `[speech] coarticulation = true` into `models/<name>.toml`
    // while preserving any `[lod]` table written by `pack_file --lods`.
    let model_toml_path = models_dir.join(format!("{}.toml", recipe.name.to_ascii_lowercase()));
    let existing = packed
        .model_toml_written
        .as_ref()
        .and_then(|p| fs::read_to_string(p).ok())
        .or_else(|| fs::read_to_string(&model_toml_path).ok())
        .unwrap_or_else(String::new);
    let mut doc: toml_edit::DocumentMut = existing
        .parse()
        .unwrap_or_else(|_| toml_edit::DocumentMut::new());
    let eyelids = doc
        .entry("eyelids")
        .or_insert_with(|| toml_edit::Item::Table(toml_edit::Table::new()));
    if let Some(tbl) = eyelids.as_table_mut() {
        tbl["gain"] = toml_edit::value(1.25_f64);
        tbl["max_turn"] = toml_edit::value(42.0_f64);
    }
    let speech = doc
        .entry("speech")
        .or_insert_with(|| toml_edit::Item::Table(toml_edit::Table::new()));
    if let Some(tbl) = speech.as_table_mut() {
        tbl["coarticulation"] = toml_edit::value(true);
    }
    odyssey_mdl::write_file_atomic(&model_toml_path, doc.to_string().as_bytes())?;

    let summary_str = format!(
        "head={} hash={} swatch={} hair={}/{}",
        recipe.name,
        recipe.recipe_hash(),
        recipe.skin_swatch.name(),
        recipe.hair_style.name(),
        recipe.hair_mode.name()
    );
    write_mod_notices(
        out_mod_dir,
        pack,
        options.mhr_license_path.as_deref(),
        &summary_str,
    )?;

    // Clean up ephemeral intermediate work directory so mod folder stays spotless
    let _ = fs::remove_dir_all(&work_dir);

    Ok(HeadGenSummary {
        model_name: recipe.name.clone(),
        recipe_hash: recipe.recipe_hash(),
        skin_texture: gen_head.skin_stem,
        mdl_path: packed.mdl_path,
        mdx_path: packed.mdx_path,
        lod_count: packed.lods_written.len(),
        textures_written: packed.textures_written.len(),
        max_bone_drift_mm: report.stats.max_bone_drift_mm,
        max_skin_bones: report.stats.max_skin_bones,
        dangly_fallback_vertices: packed.dangly_fallback_vertices,
        model_toml_path,
        notice_path: out_mod_dir.join("NOTICE"),
    })
}

/// Conforms `manifest` (Jedi Robe or Republic Armor) to `recipe` evaluated on `pack`,
/// compiles `.mdl`/`.mdx` (+ `_lod1`/`_lod2` + PBR `.tpc`s + `NOTICE`), and validates
/// against `reference_body_mdl` with `0.0000 mm` bone drift.
pub fn bind_equipment_mod(
    pack: &MhrPack,
    recipe: &CharacterRecipe,
    manifest: &EquipManifest,
    reference_body_mdl: &Path,
    out_mod_dir: &Path,
    options: &GenerateOptions,
) -> Result<EquipBindSummary, String> {
    let (ref_mdl, ref_mdx) = odyssey_mdl::read_mdl_mdx(reference_body_mdl)?;
    let reference = Model::parse(&ref_mdl, &ref_mdx)
        .map_err(|e| format!("parsing reference {}: {e}", reference_body_mdl.display()))?;

    let override_dir = out_mod_dir.join("override");
    let work_dir = out_mod_dir.join(".work_equip_bind");
    let tex_dir = work_dir.join("textures");
    for d in [&override_dir, &work_dir, &tex_dir] {
        fs::create_dir_all(d).map_err(|e| format!("creating {}: {e}", d.display()))?;
    }

    let fitted_body = evaluate_fitted_body(pack, recipe, &reference)?;
    let bound = conform_equipment(&fitted_body, manifest)?;

    let glb_path = work_dir.join(format!("{}.glb", manifest.name));
    write_glb_from_reference(&reference, &bound.meshes, &glb_path)?;

    let tex_set = generate_equipment_texture_set(manifest, &tex_dir)?;
    let sidecar_path = work_dir.join(format!("{}.kjkmdl.toml", manifest.name));
    let sidecar_toml = build_equip_sidecar_toml(manifest, &reference, &bound.meshes, &tex_set);
    odyssey_mdl::write_file_atomic(&sidecar_path, sidecar_toml.as_bytes())?;

    let mut pack_opts = PackOptions::standard();
    pack_opts.reference = Some(reference_body_mdl.to_path_buf());
    pack_opts.preserve_skeleton = true;
    // Bodies may span 18 bones across torso+arms+legs -> split cleanly into <= 16-bone Odyssey skins!
    pack_opts.auto_split_skin = true;
    pack_opts.optimize_cache = true;
    pack_opts.generate_lods = options.generate_lods;

    let packed = pack_file(&glb_path, &sidecar_path, &override_dir, &pack_opts)?;
    let (out_mdl_b, out_mdx_b) = odyssey_mdl::read_mdl_mdx(&packed.mdl_path)?;
    let out_model =
        Model::parse(&out_mdl_b, &out_mdx_b).map_err(|e| format!("re-parsing packed body: {e}"))?;
    let report = check_model(&out_model, Some(&reference), &CheckOptions::replacement());
    if !report.passed {
        return Err(format!(
            "packed equipment failed check: {:?}",
            report.errors
        ));
    }

    let summary_str = format!(
        "equip={} kind={} recipe_hash={} clearance={:.1}mm",
        manifest.name,
        manifest.kind.name(),
        recipe.recipe_hash(),
        bound.min_clearance_mm
    );
    write_mod_notices(
        out_mod_dir,
        pack,
        options.mhr_license_path.as_deref(),
        &summary_str,
    )?;

    let _ = fs::remove_dir_all(&work_dir);

    Ok(EquipBindSummary {
        model_name: manifest.name.clone(),
        kind: manifest.kind.name().to_string(),
        min_clearance_mm: bound.min_clearance_mm,
        dangly_vertices: bound.dangly_vertices,
        mdl_path: packed.mdl_path,
        mdx_path: packed.mdx_path,
        lod_count: packed.lods_written.len(),
        skin_splits: packed.skin_splits,
        max_bone_drift_mm: report.stats.max_bone_drift_mm,
        max_skin_bones: report.stats.max_skin_bones,
        dangly_fallback_vertices: packed.dangly_fallback_vertices,
        notice_path: out_mod_dir.join("NOTICE"),
    })
}

fn build_head_sidecar_toml(
    recipe: &CharacterRecipe,
    reference: &Model,
    generated: &head::GeneratedHead,
    tex_sets: &[GeneratedTextureSet],
) -> String {
    let mut s = String::new();
    let _ = writeln!(s, "[model]");
    let _ = writeln!(s, "name = {:?}", recipe.name);
    if let Some(sup) = &reference.supermodel
        && !sup.is_empty()
        && !sup.eq_ignore_ascii_case("null")
    {
        let _ = writeln!(s, "supermodel = {:?}", sup);
    }
    let _ = writeln!(s, "classification = {}", reference.classification);
    if reference.subclassification != 0 {
        let _ = writeln!(s, "subclassification = {}", reference.subclassification);
    }
    let _ = writeln!(s, "affected_by_fog = {}", reference.affected_by_fog);
    let _ = writeln!(s, "game = {:?}", recipe.game);
    let _ = writeln!(s, "anim_scale = {:.4}", reference.animation_scale);
    let _ = writeln!(
        s,
        "\n[lod]\nhead_mode = true\nlod1_ratio = 0.48\nlod2_ratio = 0.25"
    );
    if recipe.name.len() > 11 {
        let base = &recipe.name[..recipe.name.len().min(13)];
        let _ = writeln!(s, "lod1_name = \"{base}_l1\"");
        let _ = writeln!(s, "lod2_name = \"{base}_l2\"");
    }

    for m in &generated.meshes {
        let kind = if !m.skin_bones.is_empty() {
            "skin"
        } else if !m.dangly_constraints.is_empty() {
            "dangly"
        } else {
            "trimesh"
        };
        let is_hair = m.material_name == generated.hair_stem;
        let shadow = matches!(m.node_name.as_str(), "head" | "haircap");
        let _ = writeln!(s, "\n[[meshes]]");
        let _ = writeln!(s, "node = {:?}", m.node_name);
        let _ = writeln!(s, "kind = {:?}", kind);
        let _ = writeln!(s, "bitmap = {:?}", m.material_name);
        let _ = writeln!(s, "render = true");
        let _ = writeln!(s, "shadow = {shadow}");
        let _ = writeln!(s, "tangentspace = true");
        if is_hair {
            let _ = writeln!(s, "backface_offset = 0.0002");
        }
        let _ = writeln!(s, "diffuse = [1.0, 1.0, 1.0]");
        let _ = writeln!(s, "ambient = [1.0, 1.0, 1.0]");
        let _ = writeln!(s, "shininess = 0.0");
        if kind == "dangly" {
            let (disp, per) = if m.node_name == "hairbangs" {
                (0.020, 1.4)
            } else {
                (0.032, 2.8)
            };
            let _ = writeln!(
                s,
                "dangly = {{ displacement = {disp}, tightness = 1.0, period = {per} }}"
            );
        }
    }

    // Keep eyelid nodes as pure bone dummies (no mesh in GLB; MHR upper eyelids are skinned to them).
    append_texture_entries(&mut s, tex_sets);
    s
}

fn build_equip_sidecar_toml(
    manifest: &EquipManifest,
    reference: &Model,
    meshes: &[glb_out::GeneratedMesh],
    tex_set: &GeneratedTextureSet,
) -> String {
    let mut s = String::new();
    let _ = writeln!(s, "[model]");
    let _ = writeln!(s, "name = {:?}", manifest.name);
    if let Some(sup) = &reference.supermodel
        && !sup.is_empty()
        && !sup.eq_ignore_ascii_case("null")
    {
        let _ = writeln!(s, "supermodel = {:?}", sup);
    }
    let _ = writeln!(s, "classification = {}", reference.classification);
    if reference.subclassification != 0 {
        let _ = writeln!(s, "subclassification = {}", reference.subclassification);
    }
    let _ = writeln!(s, "affected_by_fog = {}", reference.affected_by_fog);
    let _ = writeln!(s, "game = {:?}", manifest.game);
    let _ = writeln!(s, "anim_scale = {:.4}", reference.animation_scale);
    let _ = writeln!(
        s,
        "\n[lod]\nhead_mode = false\nlod1_ratio = 0.50\nlod2_ratio = 0.25"
    );
    if manifest.name.len() > 11 {
        let base = &manifest.name[..manifest.name.len().min(13)];
        let _ = writeln!(s, "lod1_name = \"{base}_l1\"");
        let _ = writeln!(s, "lod2_name = \"{base}_l2\"");
    }

    for m in meshes {
        let kind = if !m.skin_bones.is_empty() {
            "skin"
        } else if !m.dangly_constraints.is_empty() {
            "dangly"
        } else {
            "trimesh"
        };
        let _ = writeln!(s, "\n[[meshes]]");
        let _ = writeln!(s, "node = {:?}", m.node_name);
        let _ = writeln!(s, "kind = {:?}", kind);
        let _ = writeln!(s, "bitmap = {:?}", m.material_name);
        let _ = writeln!(s, "render = true");
        let _ = writeln!(s, "shadow = true");
        let _ = writeln!(s, "tangentspace = true");
        if kind == "dangly" {
            let _ = writeln!(s, "backface_offset = 0.0004");
        }
        let _ = writeln!(s, "diffuse = [1.0, 1.0, 1.0]");
        let _ = writeln!(s, "ambient = [1.0, 1.0, 1.0]");
        let _ = writeln!(s, "shininess = 0.0");
        if kind == "dangly" {
            let _ = writeln!(
                s,
                "dangly = {{ displacement = 0.045, tightness = 0.9, period = 2.4 }}"
            );
        }
    }

    append_texture_entries(&mut s, std::slice::from_ref(tex_set));
    s
}

fn append_texture_entries(s: &mut String, tex_sets: &[GeneratedTextureSet]) {
    for ts in tex_sets {
        let diff_fmt = if ts.is_alpha_cutout { "dxt5" } else { "dxt1" };
        let _ = writeln!(s, "\n[[textures]]");
        let _ = writeln!(s, "source = \"textures/{}.png\"", ts.stem);
        let _ = writeln!(s, "output = {:?}", ts.stem);
        let _ = writeln!(s, "format = {:?}", diff_fmt);
        let _ = writeln!(s, "mipmaps = true");
        if ts.is_alpha_cutout {
            let _ = writeln!(s, "txi = \"blending punchthrough\"");
        }

        if ts.normal_png.is_some() {
            let _ = writeln!(s, "\n[[textures]]");
            let _ = writeln!(s, "source = \"textures/{}_n.png\"", ts.stem);
            let _ = writeln!(s, "output = \"{}_n\"", ts.stem);
            let _ = writeln!(s, "format = \"dxt1\"");
            let _ = writeln!(s, "mipmaps = true");
            let _ = writeln!(s, "normal_map = true");
        }

        let _ = writeln!(s, "\n[[textures]]");
        let _ = writeln!(s, "source = \"textures/{}_rm.png\"", ts.stem);
        let _ = writeln!(s, "output = \"{}_rm\"", ts.stem);
        let _ = writeln!(s, "format = \"dxt5\"");
        let _ = writeln!(s, "mipmaps = true");
        if let Some(txi) = &ts.rm_txi {
            let _ = writeln!(s, "txi = {:?}", txi);
        }
    }
}
