//! CLI commands for parametric character generation (`kjk char`) and
//! equipment conforming (`kjk equip`).

use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

use character_gen::mhr::MhrPack;
use character_gen::recipe::{CharacterRecipe, EquipKind, EquipManifest};
use character_gen::{GenerateOptions, bind_equipment_mod, generate_head_mod};
use clap::Subcommand;

#[derive(Subcommand)]
pub enum CharCommand {
    /// Import Meta MHR v1.2.2 `lod1.npz` + `rig.npz` into a compact binary `.mhrpack`.
    PackMhr {
        /// Directory containing `lod1.npz` and `rig.npz` (and optional `LICENSE.txt`).
        #[arg(long)]
        mhr_dir: PathBuf,
        /// Output `.mhrpack` file path.
        #[arg(long)]
        out: PathBuf,
        /// Emit structured JSON summary.
        #[arg(long)]
        json: bool,
    },
    /// Generate a parametric KOTOR head mod (`.mdl`/`.mdx` + LODs + `.tpc` + `NOTICE`) from a `.char.toml` recipe or preset.
    Gen {
        /// Path to a `.char.toml` recipe file (omit when using `--preset`).
        recipe: Option<PathBuf>,
        /// Named archetype preset (`slim`, `athletic`, `broad`, `stocky`, `heavy`, `bastila`).
        #[arg(long)]
        preset: Option<String>,
        /// Optional output model name override (`<= 16` chars).
        #[arg(long)]
        name: Option<String>,
        /// Optional path to `.mhrpack` (defaults to synthetic fixture only when `--synthetic` is set).
        #[arg(long)]
        mhr: Option<PathBuf>,
        /// Use built-in synthetic humanoid template (for offline CI / smoke testing without MHR files).
        #[arg(long)]
        synthetic: bool,
        /// Reference retail head `.mdl` for `--preserve-skeleton` (`0.0000 mm` bone drift).
        #[arg(long)]
        reference: PathBuf,
        /// Optional Apache-2.0 MHR `LICENSE.txt` path to copy alongside `NOTICE`.
        #[arg(long)]
        mhr_license: Option<PathBuf>,
        /// Output mod folder (`override/`, `models/`, `NOTICE`).
        #[arg(long)]
        out: PathBuf,
        /// Emit sibling `_lod1` / `_lod2` models (default true; pass `--no-lods` to skip).
        #[arg(long, default_value_t = false)]
        no_lods: bool,
        /// Emit structured JSON summary.
        #[arg(long)]
        json: bool,
    },
    /// Print all bounded parametric character controls, presets, and shared skin swatches.
    Controls {
        /// Emit structured JSON.
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
pub enum EquipCommand {
    /// Conform a `.kjkequip.toml` manifest (or starter `robe`/`armor`) to a character recipe and compile `.mdl`/`.mdx` + LODs.
    Bind {
        /// Optional path to a `.kjkequip.toml` manifest (omit when using `--starter`).
        manifest: Option<PathBuf>,
        /// Starter equipment kind (`robe` or `armor`).
        #[arg(long)]
        starter: Option<String>,
        /// Optional output body model stem override (`<= 16` chars).
        #[arg(long)]
        name: Option<String>,
        /// Optional path to a `.char.toml` recipe (omit when using `--preset`).
        #[arg(long)]
        recipe: Option<PathBuf>,
        /// Named character archetype preset (`slim`, `athletic`, `broad`, `stocky`, `heavy`, `bastila`).
        #[arg(long)]
        preset: Option<String>,
        /// Path to `.mhrpack` file.
        #[arg(long)]
        mhr: Option<PathBuf>,
        /// Use built-in synthetic humanoid template.
        #[arg(long)]
        synthetic: bool,
        /// Reference retail body `.mdl` for `--preserve-skeleton` (`0.0000 mm` bone drift).
        #[arg(long)]
        reference: PathBuf,
        /// Optional Apache-2.0 MHR `LICENSE.txt` path to copy alongside `NOTICE`.
        #[arg(long)]
        mhr_license: Option<PathBuf>,
        /// Output mod folder (`override/`, `NOTICE`).
        #[arg(long)]
        out: PathBuf,
        /// Skip `_lod1` / `_lod2` generation.
        #[arg(long, default_value_t = false)]
        no_lods: bool,
        /// Emit structured JSON summary.
        #[arg(long)]
        json: bool,
    },
}

fn load_pack(mhr: Option<PathBuf>, synthetic: bool) -> Result<MhrPack, String> {
    if synthetic {
        Ok(MhrPack::synthetic_test_fixture())
    } else if let Some(path) = mhr {
        MhrPack::load(&path)
    } else {
        Err("specify --mhr <file.mhrpack> (or --synthetic for smoke testing)".into())
    }
}

fn load_recipe(recipe: Option<PathBuf>, preset: Option<String>) -> Result<CharacterRecipe, String> {
    if let Some(path) = recipe {
        let text =
            fs::read_to_string(&path).map_err(|e| format!("reading {}: {e}", path.display()))?;
        CharacterRecipe::from_toml(&text)
    } else if let Some(p) = preset {
        CharacterRecipe::preset(&p)
    } else {
        Ok(CharacterRecipe::default())
    }
}

pub fn run_char(cmd: CharCommand) -> ExitCode {
    match run_char_inner(cmd) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run_char_inner(cmd: CharCommand) -> Result<(), String> {
    match cmd {
        CharCommand::PackMhr { mhr_dir, out, json } => {
            let pack = MhrPack::import_from_mhr_dir(&mhr_dir)?;
            let bytes = pack.save(&out)?;
            if json {
                let obj = serde_json::json!({
                    "status": "ok",
                    "out": out,
                    "bytes": bytes,
                    "vertices": pack.vertex_count(),
                    "faces": pack.faces.len(),
                    "texcoords": pack.texcoords.len(),
                    "identity_vectors": pack.identity_count,
                    "expression_vectors": pack.expression_count,
                    "joints": pack.joint_names.len(),
                    "mhr_version": pack.mhr_version,
                    "topology_blake3": pack.topology_blake3,
                    "lod1_sha256": pack.lod1_sha256,
                    "rig_sha256": pack.rig_sha256,
                    "lod1_blake3": pack.lod1_blake3,
                    "rig_blake3": pack.rig_blake3,
                });
                println!("{}", serde_json::to_string_pretty(&obj).unwrap());
            } else {
                println!(
                    "packed {} ({:.2} MB): {} verts, {} tris, {} id + {} expr vectors, {} joints",
                    out.display(),
                    bytes as f64 / (1024.0 * 1024.0),
                    pack.vertex_count(),
                    pack.faces.len(),
                    pack.identity_count,
                    pack.expression_count,
                    pack.joint_names.len()
                );
            }
            Ok(())
        }
        CharCommand::Gen {
            recipe,
            preset,
            name,
            mhr,
            synthetic,
            reference,
            mhr_license,
            out,
            no_lods,
            json,
        } => {
            let pack = load_pack(mhr, synthetic)?;
            let mut rec = load_recipe(recipe, preset)?;
            if let Some(n) = name {
                rec.name = n;
            }
            let opts = GenerateOptions {
                generate_lods: !no_lods,
                mhr_license_path: mhr_license,
            };
            let summary = generate_head_mod(&pack, &rec, &reference, &out, &opts)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&summary).unwrap());
            } else {
                println!(
                    "generated head {} (hash={}, skin={}, lods={}, drift={:.4}mm, bones={}, dangly_fallback={}) -> {}",
                    summary.model_name,
                    summary.recipe_hash,
                    summary.skin_texture,
                    summary.lod_count,
                    summary.max_bone_drift_mm,
                    summary.max_skin_bones,
                    summary.dangly_fallback_vertices,
                    out.display()
                );
            }
            Ok(())
        }
        CharCommand::Controls { json } => {
            let specs = CharacterRecipe::control_specs();
            if json {
                let obj = serde_json::json!({
                    "presets": CharacterRecipe::PRESET_NAMES,
                    "controls": specs,
                });
                println!("{}", serde_json::to_string_pretty(&obj).unwrap());
            } else {
                println!("Presets: {}", CharacterRecipe::PRESET_NAMES.join(", "));
                for c in specs {
                    if let (Some(lo), Some(hi)) = (c.min, c.max) {
                        println!(
                            "  {:24} float [{lo:.1}..={hi:.1}]  {}",
                            c.name, c.description
                        );
                    } else {
                        println!(
                            "  {:24} {} [{}]  {}",
                            c.name,
                            c.kind,
                            c.choices.join("|"),
                            c.description
                        );
                    }
                }
            }
            Ok(())
        }
    }
}

pub fn run_equip(cmd: EquipCommand) -> ExitCode {
    match run_equip_inner(cmd) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run_equip_inner(cmd: EquipCommand) -> Result<(), String> {
    match cmd {
        EquipCommand::Bind {
            manifest,
            starter,
            name,
            recipe,
            preset,
            mhr,
            synthetic,
            reference,
            mhr_license,
            out,
            no_lods,
            json,
        } => {
            let pack = load_pack(mhr, synthetic)?;
            let rec = load_recipe(recipe, preset)?;
            let mut mf = if let Some(path) = manifest {
                let text = fs::read_to_string(&path)
                    .map_err(|e| format!("reading {}: {e}", path.display()))?;
                EquipManifest::from_toml(&text)?
            } else {
                let kind = starter
                    .as_deref()
                    .map(EquipKind::parse)
                    .transpose()?
                    .unwrap_or(EquipKind::Robe);
                let stem = name.as_deref().unwrap_or(match kind {
                    EquipKind::Robe => "pfbj_r01",
                    EquipKind::Armor => "pfbm_a01",
                });
                match kind {
                    EquipKind::Robe => EquipManifest::starter_jedi_robe(stem),
                    EquipKind::Armor => EquipManifest::starter_republic_armor(stem),
                }
            };
            if let Some(n) = name {
                mf.name = n;
            }
            let opts = GenerateOptions {
                generate_lods: !no_lods,
                mhr_license_path: mhr_license,
            };
            let summary = bind_equipment_mod(&pack, &rec, &mf, &reference, &out, &opts)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&summary).unwrap());
            } else {
                println!(
                    "bound {} {} (clearance={:.2}mm, dangly_verts={}, splits={}, lods={}, drift={:.4}mm) -> {}",
                    summary.kind,
                    summary.model_name,
                    summary.min_clearance_mm,
                    summary.dangly_vertices,
                    summary.skin_splits,
                    summary.lod_count,
                    summary.max_bone_drift_mm,
                    out.display()
                );
            }
            Ok(())
        }
    }
}
