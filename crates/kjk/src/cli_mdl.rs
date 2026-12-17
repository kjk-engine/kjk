//! `kjk mdl`: Rust-native Odyssey `.mdl`/`.mdx`/`.tpc` ↔ `.glb` model compiler
//! and contract validator (`unpack`, `pack`, `check`, `tex`). Opens no window.

use std::path::PathBuf;
use std::process::ExitCode;

use fmt_odyssey::mdl::Model;
use odyssey_mdl::check::{CheckMode, CheckOptions, check_model};
use odyssey_mdl::pack::{PackOptions, pack_file};
use odyssey_mdl::read_mdl_mdx;
use odyssey_mdl::sidecar::parse_game;
use odyssey_mdl::tex::{TexCompileOptions, compile_image_to_tpc, load_txi_text};
use odyssey_mdl::unpack::{UnpackOptions, unpack_file};
use serde_json::json;

#[derive(clap::Subcommand)]
pub enum MdlCommand {
    /// Losslessly unpack a binary `.mdl`/`.mdx` into a `.glb` + `.kjkmdl.toml` sidecar.
    Unpack {
        /// Input binary `.mdl` path (sibling `.mdx` is loaded automatically if present).
        input: PathBuf,
        /// Output directory for `<name>.glb` and `<name>.kjkmdl.toml`.
        #[arg(long)]
        out: PathBuf,
        /// Override target game (`k1` or `tsl`; detected from `.mdl` header when omitted).
        #[arg(long)]
        game: Option<String>,
        /// Mirror dangly constraints (`0..=1`) into `COLOR_0.rgb` for native Blender Vertex Paint.
        #[arg(long, default_value_t = true, action = clap::ArgAction::Set)]
        dangly_as_vcolor: bool,
        /// Print structured JSON summary.
        #[arg(long)]
        json: bool,
    },
    /// Compile a `.glb` + `.kjkmdl.toml` sidecar (+ optional `[[textures]]`) into `.mdl`/`.mdx`.
    Pack {
        /// Input `.glb` path (exported from Blender, Maya, ZBrush, Substance, Unreal, etc.).
        input: PathBuf,
        /// Sidecar `.kjkmdl.toml` metadata file (defaults to `<input>.kjkmdl.toml` beside input).
        #[arg(long)]
        meta: Option<PathBuf>,
        /// Output directory for `<name>.mdl`, `<name>.mdx`, and compiled `.tpc` textures.
        #[arg(long)]
        out: PathBuf,
        /// Original `.mdl` reference for skeleton preservation and automatic replacement check.
        #[arg(long)]
        reference: Option<PathBuf>,
        /// Target game binary layout (`k1` or `tsl`; defaults to sidecar `[model].game`).
        #[arg(long)]
        game: Option<String>,
        /// Inherit untouched skeleton rest poses, hooks, and animations verbatim from `--reference`.
        #[arg(long, requires = "reference")]
        preserve_skeleton: bool,
        /// Automatically partition `SKIN` meshes with `> 16` bones into minimal `<= 16`-bone sub-meshes.
        #[arg(long)]
        auto_split_skin: bool,
        /// Reorder triangles with Forsyth's linear-speed vertex-cache optimizer.
        #[arg(long)]
        optimize_cache: bool,
        /// Duplicate single-sided meshes with reversed winding offset by N metres (e.g. `0.00005`).
        #[arg(long)]
        backface_offset: Option<f32>,
        /// Allow bone drift beyond `0.5 mm` during post-pack validation.
        #[arg(long)]
        allow_bone_drift: bool,
        /// Allow `DANGLYMESH` vertices missing `_KOTOR_CONSTRAINT`/`COLOR_0` (without `dangly_curved_rim`) to fall back to `0.0`.
        #[arg(long)]
        allow_dangly_fallback: bool,
        /// Skip post-pack contract validation.
        #[arg(long)]
        skip_check: bool,
        /// Skip compiling `[[textures]]` entries declared in the sidecar.
        #[arg(long)]
        no_textures: bool,
        /// Print structured JSON summary.
        #[arg(long)]
        json: bool,
    },
    /// Validate a binary `.mdl`/`.mdx` against Odyssey & `kjk` contracts (`roundtrip` or `replacement`).
    Check {
        /// Validation mode: `roundtrip` or `replacement`.
        #[arg(value_enum)]
        mode: CliCheckMode,
        /// Candidate `.mdl` file to validate (sibling `.mdx` is loaded automatically).
        candidate: PathBuf,
        /// Original reference `.mdl` (required for `roundtrip`; enables bone drift & hook checks in `replacement`).
        #[arg(long)]
        reference: Option<PathBuf>,
        /// Allow bone rest-pose drift beyond `0.5 mm` relative to `--reference`.
        #[arg(long)]
        allow_bone_drift: bool,
        /// Expected texture resref(s) that must be referenced by rendered meshes; repeatable.
        #[arg(long = "texture")]
        textures: Vec<String>,
        /// Required `node=parent` hierarchy assertion(s) (case-insensitive); repeatable.
        #[arg(long = "expect-parent", value_name = "NODE=PARENT")]
        expect_parents: Vec<String>,
        /// Print structured JSON report.
        #[arg(long)]
        json: bool,
    },
    /// Compile a PNG/TGA/JPEG image into a KOTOR `.tpc` texture with mipmaps & TXI footer.
    Tex {
        /// Input PNG/TGA/JPEG image path.
        input: PathBuf,
        /// Output `.tpc` file path (defaults to `<input_stem>.tpc` beside input).
        #[arg(long)]
        out: Option<PathBuf>,
        /// Pixel format: `dxt1`, `dxt5`, `rgb8`, `rgba8`, or `grey8`.
        #[arg(long, default_value = "dxt5")]
        format: String,
        /// Disable mipmap generation (emit mip 0 only).
        #[arg(long)]
        no_mipmaps: bool,
        /// Treat RGB as tangent-space normals and renormalize every generated mip level.
        #[arg(long)]
        normal_map: bool,
        /// Inline TXI footer text to append after pixel data (`;` or newline separates directives).
        #[arg(long)]
        txi: Option<String>,
        /// Path to a `.txi` file to append as TXI footer.
        #[arg(long)]
        txi_file: Option<PathBuf>,
        /// Print structured JSON summary.
        #[arg(long)]
        json: bool,
    },
}

#[derive(Clone, Copy, Debug, clap::ValueEnum)]
pub enum CliCheckMode {
    Roundtrip,
    Replacement,
}

pub fn run(cmd: MdlCommand) -> ExitCode {
    match cmd {
        MdlCommand::Unpack {
            input,
            out,
            game,
            dangly_as_vcolor,
            json,
        } => run_unpack(input, out, game, dangly_as_vcolor, json),
        MdlCommand::Pack {
            input,
            meta,
            out,
            reference,
            game,
            preserve_skeleton,
            auto_split_skin,
            optimize_cache,
            backface_offset,
            allow_bone_drift,
            allow_dangly_fallback,
            skip_check,
            no_textures,
            json,
        } => run_pack(
            input,
            meta,
            out,
            reference,
            game,
            preserve_skeleton,
            auto_split_skin,
            optimize_cache,
            backface_offset,
            allow_bone_drift,
            allow_dangly_fallback,
            skip_check,
            no_textures,
            json,
        ),
        MdlCommand::Check {
            mode,
            candidate,
            reference,
            allow_bone_drift,
            textures,
            expect_parents,
            json,
        } => run_check(
            mode,
            candidate,
            reference,
            allow_bone_drift,
            textures,
            expect_parents,
            json,
        ),
        MdlCommand::Tex {
            input,
            out,
            format,
            no_mipmaps,
            normal_map,
            txi,
            txi_file,
            json,
        } => run_tex(
            input, out, format, no_mipmaps, normal_map, txi, txi_file, json,
        ),
    }
}

fn run_unpack(
    input: PathBuf,
    out: PathBuf,
    game: Option<String>,
    dangly_as_vcolor: bool,
    as_json: bool,
) -> ExitCode {
    let parsed_game = match game.as_deref().map(parse_game).transpose() {
        Ok(g) => g,
        Err(error) => {
            eprintln!("--game: {error}");
            return ExitCode::from(2);
        }
    };
    let opts = UnpackOptions {
        game: parsed_game,
        dangly_as_vcolor,
    };
    match unpack_file(&input, &out, &opts) {
        Ok(res) => {
            if as_json {
                outln!(
                    "{}",
                    json!({
                        "status": "ok",
                        "glb": res.glb_path,
                        "sidecar": res.sidecar_path,
                        "nodes": res.node_count,
                        "meshes": res.mesh_count,
                        "animations": res.animation_count,
                    })
                );
            } else {
                outln!(
                    "unpacked {} -> {} + {} ({} nodes, {} meshes, {} anims)",
                    input.display(),
                    res.glb_path.display(),
                    res.sidecar_path.display(),
                    res.node_count,
                    res.mesh_count,
                    res.animation_count,
                );
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            if as_json {
                outln!("{}", json!({"status": "error", "error": error}));
            } else {
                eprintln!("mdl unpack: {error}");
            }
            ExitCode::FAILURE
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run_pack(
    input: PathBuf,
    meta: Option<PathBuf>,
    out: PathBuf,
    reference: Option<PathBuf>,
    game: Option<String>,
    preserve_skeleton: bool,
    auto_split_skin: bool,
    optimize_cache: bool,
    backface_offset: Option<f32>,
    allow_bone_drift: bool,
    allow_dangly_fallback: bool,
    skip_check: bool,
    no_textures: bool,
    as_json: bool,
) -> ExitCode {
    let parsed_game = match game.as_deref().map(parse_game).transpose() {
        Ok(g) => g,
        Err(error) => {
            eprintln!("--game: {error}");
            return ExitCode::from(2);
        }
    };
    let sidecar_path = meta.unwrap_or_else(|| input.with_extension("kjkmdl.toml"));
    let opts = PackOptions {
        game: parsed_game,
        reference,
        preserve_skeleton,
        auto_split_skin,
        optimize_cache,
        backface_offset,
        allow_bone_drift,
        allow_dangly_fallback,
        skip_check,
        compile_textures: !no_textures,
    };
    match pack_file(&input, &sidecar_path, &out, &opts) {
        Ok(res) => {
            if as_json {
                outln!(
                    "{}",
                    json!({
                        "status": "ok",
                        "mdl": res.mdl_path,
                        "mdx": res.mdx_path,
                        "textures": res.textures_written,
                        "elapsed_ms": res.elapsed_ms,
                        "skin_splits": res.skin_splits,
                        "dangly_fallback_vertices": res.dangly_fallback_vertices,
                        "check": res.check_report,
                    })
                );
            } else {
                outln!(
                    "packed {} -> {} + {} in {:.1} ms (skin splits: {}, dangly fallback verts: {}, textures: {})",
                    input.display(),
                    res.mdl_path.display(),
                    res.mdx_path.display(),
                    res.elapsed_ms,
                    res.skin_splits,
                    res.dangly_fallback_vertices,
                    res.textures_written.len(),
                );
                if let Some(report) = &res.check_report {
                    for warn in &report.warnings {
                        match &warn.node {
                            Some(n) => eprintln!("warning [{}] {}: {}", warn.code, n, warn.message),
                            None => eprintln!("warning [{}]: {}", warn.code, warn.message),
                        }
                    }
                }
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            if as_json {
                outln!("{}", json!({"status": "error", "error": error}));
            } else {
                eprintln!("mdl pack: {error}");
            }
            ExitCode::FAILURE
        }
    }
}

fn run_check(
    mode: CliCheckMode,
    candidate_path: PathBuf,
    reference_path: Option<PathBuf>,
    allow_bone_drift: bool,
    textures: Vec<String>,
    expect_parents: Vec<String>,
    as_json: bool,
) -> ExitCode {
    let mut parsed_parents = Vec::with_capacity(expect_parents.len());
    for raw in expect_parents {
        let Some((node, parent)) = raw.split_once('=') else {
            eprintln!("--expect-parent: expected NODE=PARENT, got {raw:?}");
            return ExitCode::from(2);
        };
        let node = node.trim();
        let parent = parent.trim();
        if node.is_empty() || parent.is_empty() {
            eprintln!("--expect-parent: expected non-empty NODE=PARENT, got {raw:?}");
            return ExitCode::from(2);
        }
        parsed_parents.push((node.to_string(), parent.to_string()));
    }
    let (cand_mdl, cand_mdx) = match read_mdl_mdx(&candidate_path) {
        Ok(pair) => pair,
        Err(error) => {
            eprintln!("mdl check: {error}");
            return ExitCode::from(2);
        }
    };
    let candidate = match Model::parse(&cand_mdl, &cand_mdx) {
        Ok(m) => m,
        Err(error) => {
            eprintln!("mdl check: parsing {}: {error}", candidate_path.display());
            return ExitCode::FAILURE;
        }
    };
    let reference = match reference_path {
        Some(ref p) => {
            let (ref_mdl, ref_mdx) = match read_mdl_mdx(p) {
                Ok(pair) => pair,
                Err(error) => {
                    eprintln!("mdl check: {error}");
                    return ExitCode::from(2);
                }
            };
            match Model::parse(&ref_mdl, &ref_mdx) {
                Ok(m) => Some(m),
                Err(error) => {
                    eprintln!("mdl check: parsing reference {}: {error}", p.display());
                    return ExitCode::FAILURE;
                }
            }
        }
        None => None,
    };

    let opts = CheckOptions {
        mode: match mode {
            CliCheckMode::Roundtrip => CheckMode::Roundtrip,
            CliCheckMode::Replacement => CheckMode::Replacement,
        },
        allow_bone_drift,
        expected_textures: textures,
        expected_parents: parsed_parents,
    };
    let report = check_model(&candidate, reference.as_ref(), &opts);

    if as_json {
        outln!(
            "{}",
            serde_json::to_string_pretty(&report).unwrap_or_else(|_| "{}".into())
        );
    } else {
        outln!(
            "mdl check {:?} {}: {} ({} nodes, {} meshes, {} verts, {} faces, {} dangly verts, max skin bones {}, max bone drift {:.4} mm)",
            report.mode,
            report.model_name,
            if report.passed { "PASS" } else { "FAIL" },
            report.stats.node_count,
            report.stats.mesh_count,
            report.stats.total_vertices,
            report.stats.total_faces,
            report.stats.total_dangly_vertices,
            report.stats.max_skin_bones,
            report.stats.max_bone_drift_mm,
        );
        for w in &report.warnings {
            match &w.node {
                Some(n) => outln!("  WARN [{}] {}: {}", w.code, n, w.message),
                None => outln!("  WARN [{}]: {}", w.code, w.message),
            }
        }
        for e in &report.errors {
            match &e.node {
                Some(n) => eprintln!("  FAIL [{}] {}: {}", e.code, n, e.message),
                None => eprintln!("  FAIL [{}]: {}", e.code, e.message),
            }
        }
    }

    if report.passed {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

#[allow(clippy::too_many_arguments)]
fn run_tex(
    input: PathBuf,
    out: Option<PathBuf>,
    format: String,
    no_mipmaps: bool,
    normal_map: bool,
    txi: Option<String>,
    txi_file: Option<PathBuf>,
    as_json: bool,
) -> ExitCode {
    let pixel_format = match TexCompileOptions::parse_format(&format) {
        Ok(f) => f,
        Err(error) => {
            eprintln!("--format: {error}");
            return ExitCode::from(2);
        }
    };
    let txi_text = match load_txi_text(txi_file.as_deref(), txi.as_deref()) {
        Ok(t) => t,
        Err(error) => {
            eprintln!("mdl tex: {error}");
            return ExitCode::from(2);
        }
    };
    let out_path = out.unwrap_or_else(|| input.with_extension("tpc"));
    let opts = TexCompileOptions {
        format: pixel_format,
        mipmaps: !no_mipmaps,
        normal_map,
        txi: txi_text,
    };
    match compile_image_to_tpc(&input, &out_path, &opts) {
        Ok((w, h, mips, bytes)) => {
            if as_json {
                outln!(
                    "{}",
                    json!({
                        "status": "ok",
                        "output": out_path,
                        "width": w,
                        "height": h,
                        "mipmaps": mips,
                        "format": format,
                        "bytes": bytes,
                    })
                );
            } else {
                outln!(
                    "compiled {} -> {} ({w}x{h}, {format}, {mips} mips, {bytes} bytes)",
                    input.display(),
                    out_path.display(),
                );
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            if as_json {
                outln!("{}", json!({"status": "error", "error": error}));
            } else {
                eprintln!("mdl tex: {error}");
            }
            ExitCode::FAILURE
        }
    }
}
