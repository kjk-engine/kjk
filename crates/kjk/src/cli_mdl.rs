//! `kjk mdl`: Rust-native Odyssey `.mdl`/`.mdx`/`.tpc` ↔ `.glb` model compiler
//! and contract validator (`unpack`, `pack`, `check`, `tex`). Opens no window.

use std::path::PathBuf;
use std::process::ExitCode;

use fmt_odyssey::mdl::Model;
use odyssey_mdl::check::{CheckMode, CheckOptions, check_model};
use odyssey_mdl::pack::{PackOptions, pack_file};
use odyssey_mdl::read_mdl_mdx;
use odyssey_mdl::sidecar::parse_game;
use odyssey_mdl::tex::{
    TexCompileOptions, TexExtras, compile_image, load_txi_text, write_shared_tpc,
};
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
        /// Generate sibling `<name>_lod1` and `<name>_lod2` LOD models validated against LOD0.
        #[arg(long)]
        lods: bool,
        /// Optional LOD1 target triangle ratio (`0.05..=1.0`; default 0.45 heads, 0.50 bodies).
        #[arg(long)]
        lod1_ratio: Option<f32>,
        /// Optional LOD2 target triangle ratio (`0.05..=1.0`; default 0.22 heads, 0.25 bodies).
        #[arg(long)]
        lod2_ratio: Option<f32>,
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
        /// Input PNG/TGA/JPEG image path. Left out with `--share`.
        #[arg(required_unless_present = "share")]
        input: Option<PathBuf>,
        /// Output `.tpc` file path (defaults to `<input_stem>.tpc` beside input).
        #[arg(long)]
        out: Option<PathBuf>,
        /// Pixel format: `bc7`, `bc5`, `dxt1`, `dxt5`, `rgb8`, `rgba8`, or `grey8`.
        /// `bc7` is for colour and roughness maps. `bc5` is for normal maps
        /// without a mask in their alpha, and it implies `--normal-map`. Only
        /// kjk reads these two, the original games do not.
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
        /// Leave out the largest detail levels until no side is longer than this
        /// many pixels.
        #[arg(long, value_name = "PIXELS", value_parser = clap::value_parser!(u32).range(1..))]
        max_size: Option<u32>,
        /// Scale the alpha of the smaller detail levels, so that hair or a fence
        /// covers the same share of its texture far away as close up. Use it for
        /// the colour of head hair. It is on by default for a `bc7` texture whose
        /// TXI has `blending punchthrough`.
        #[arg(long, conflicts_with = "no_keep_coverage")]
        keep_coverage: bool,
        /// Never scale the alpha of the smaller detail levels.
        #[arg(long)]
        no_keep_coverage: bool,
        /// Write a small file that takes the pixels of this texture and has its
        /// own TXI. Needs `--out` and no input image.
        #[arg(
            long,
            value_name = "TEXTURE",
            requires = "out",
            conflicts_with_all = ["input", "format", "normal_map", "no_mipmaps", "max_size", "keep_coverage", "no_keep_coverage"]
        )]
        share: Option<String>,
        /// Print structured JSON summary.
        #[arg(long)]
        json: bool,
    },
    /// Unpack a canonical base mannequin (body + head `.glb` + `.kjkmdl.toml` +
    /// stock reference `.mdl`/`.mdx` with labeled hook empties) for authoring
    /// modular armor, headgear, or weapons.
    Mannequin {
        /// Target game (`k1` or `tsl`).
        game: String,
        /// Body gender (`female` or `male`).
        gender: String,
        /// Output directory for the authoring kit.
        #[arg(long)]
        out: PathBuf,
        /// Optional body `.mdl` resref override (defaults to `pfbbm` / `pmbbm`).
        #[arg(long)]
        body: Option<String>,
        /// Optional head `.mdl` resref override (defaults to `pfhc01` / `pmhc01`).
        #[arg(long)]
        head: Option<String>,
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
            lods,
            lod1_ratio,
            lod2_ratio,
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
            lods,
            lod1_ratio,
            lod2_ratio,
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
            max_size,
            keep_coverage,
            no_keep_coverage,
            share,
            json,
        } => {
            let extras = TexExtras {
                max_size: max_size.map(|side| side as usize),
                keep_coverage: match (keep_coverage, no_keep_coverage) {
                    (true, _) => Some(true),
                    (_, true) => Some(false),
                    _ => None,
                },
            };
            match (share, input, out) {
                (Some(source), _, Some(out)) => run_tex_share(source, out, txi, txi_file, json),
                (_, Some(input), out) => run_tex(
                    input, out, format, no_mipmaps, normal_map, txi, txi_file, extras, json,
                ),
                _ => {
                    eprintln!("mdl tex: give an input image, or --share with --out");
                    ExitCode::from(2)
                }
            }
        }
        MdlCommand::Mannequin {
            game,
            gender,
            out,
            body,
            head,
            json,
        } => run_mannequin(game, gender, out, body, head, json),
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
    lods: bool,
    lod1_ratio: Option<f32>,
    lod2_ratio: Option<f32>,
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
        generate_lods: lods,
        lod1_ratio,
        lod2_ratio,
        simplify: None,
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
                        "lods": res.lods_written,
                        "model_toml": res.model_toml_written,
                        "elapsed_ms": res.elapsed_ms,
                        "skin_splits": res.skin_splits,
                        "dangly_fallback_vertices": res.dangly_fallback_vertices,
                        "check": res.check_report,
                    })
                );
            } else {
                outln!(
                    "packed {} -> {} + {} in {:.1} ms (skin splits: {}, dangly fallback verts: {}, textures: {}, lods: {})",
                    input.display(),
                    res.mdl_path.display(),
                    res.mdx_path.display(),
                    res.elapsed_ms,
                    res.skin_splits,
                    res.dangly_fallback_vertices,
                    res.textures_written.len(),
                    res.lods_written.len(),
                );
                for lod in &res.lods_written {
                    outln!(
                        "  LOD{}: {} ({} verts, {} tris)",
                        lod.level,
                        lod.mdl_path.display(),
                        lod.vertices,
                        lod.triangles,
                    );
                }
                if let Some(toml) = &res.model_toml_written {
                    outln!("  LOD map: {}", toml.display());
                }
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

/// `kjk mdl tex --share`: a texture that takes another one's pixels.
fn run_tex_share(
    source: String,
    out: PathBuf,
    txi: Option<String>,
    txi_file: Option<PathBuf>,
    as_json: bool,
) -> ExitCode {
    let written = load_txi_text(txi_file.as_deref(), txi.as_deref())
        .and_then(|txi| write_shared_tpc(&out, &source, txi.as_deref()));
    match written {
        Ok(bytes) if as_json => {
            outln!(
                "{}",
                json!({"status": "ok", "output": out, "shares": source, "bytes": bytes})
            );
            ExitCode::SUCCESS
        }
        Ok(bytes) => {
            outln!(
                "wrote {} ({bytes} bytes). It takes the pixels of {source}.",
                out.display()
            );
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

#[allow(clippy::too_many_arguments)]
fn run_tex(
    input: PathBuf,
    out: Option<PathBuf>,
    format: String,
    no_mipmaps: bool,
    normal_map: bool,
    txi: Option<String>,
    txi_file: Option<PathBuf>,
    extras: TexExtras,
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
    match compile_image(&input, &out_path, &opts, &extras) {
        Ok(report) => {
            let (w, h, mips, bytes) = (report.width, report.height, report.mips, report.bytes);
            for warning in &report.warnings {
                eprintln!("mdl tex: {}: {warning}", input.display());
            }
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
                        "kept_coverage": report.kept_coverage,
                        "warnings": report.warnings,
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

fn run_mannequin(
    game_arg: String,
    gender_arg: String,
    out: PathBuf,
    body_override: Option<String>,
    head_override: Option<String>,
    as_json: bool,
) -> ExitCode {
    let Some(game) = vfs::Game::from_key(&game_arg)
        .filter(|g| matches!(g, vfs::Game::Kotor1 | vfs::Game::Kotor2))
    else {
        eprintln!("mdl mannequin: expected `k1` or `tsl`, got {game_arg:?}");
        return ExitCode::from(2);
    };
    let female = match gender_arg.to_ascii_lowercase().as_str() {
        "female" | "f" => true,
        "male" | "m" => false,
        _ => {
            eprintln!("mdl mannequin: expected `female` or `male`, got {gender_arg:?}");
            return ExitCode::from(2);
        }
    };
    let preset = match (game, female) {
        (vfs::Game::Kotor1, true) => "k1_female",
        (vfs::Game::Kotor1, false) => "k1_male",
        (vfs::Game::Kotor2, true) => "tsl_female",
        (vfs::Game::Kotor2, false) => "tsl_male",
        _ => "k1_female",
    };
    let body_name = body_override
        .unwrap_or_else(|| if female { "pfbbm" } else { "pmbbm" }.to_string())
        .to_ascii_lowercase();
    let head_name = head_override
        .unwrap_or_else(|| if female { "pfhc01" } else { "pmhc01" }.to_string())
        .to_ascii_lowercase();
    let discovery = kjk_game::discover();
    let Some(install) = discovery.get(game) else {
        eprintln!("mdl mannequin: {} install not found", game.key());
        return ExitCode::FAILURE;
    };
    let index = match vfs::DirIndex::of_install(install) {
        Ok(idx) => idx,
        Err(why) => {
            eprintln!("mdl mannequin: indexing install: {why}");
            return ExitCode::FAILURE;
        }
    };
    let resolver =
        match vfs::resolver::Resolver::stock(game, &index, vfs::resolver::TextureQuality::High) {
            Ok(r) => r,
            Err(why) => {
                eprintln!("mdl mannequin: opening stock resolver: {why}");
                return ExitCode::FAILURE;
            }
        };
    let ref_dir = out.join("reference");
    if let Err(why) = std::fs::create_dir_all(&ref_dir) {
        eprintln!("mdl mannequin: creating {}: {why}", ref_dir.display());
        return ExitCode::FAILURE;
    }
    let game_enum = match game {
        vfs::Game::Kotor2 => fmt_odyssey::mdl_write::GameTarget::Kotor2,
        _ => fmt_odyssey::mdl_write::GameTarget::Kotor1,
    };
    let mut unpacked = Vec::new();
    for resref in [&body_name, &head_name] {
        let Some(mdl_bytes) = resolver.read(resref, fmt_odyssey::ResType::MDL) else {
            eprintln!("mdl mannequin: stock model {resref}.mdl not found");
            return ExitCode::FAILURE;
        };
        let mdx_bytes = resolver
            .read(resref, fmt_odyssey::ResType::MDX)
            .unwrap_or_else(Vec::new);
        let mdl_path = ref_dir.join(format!("{resref}.mdl"));
        let mdx_path = ref_dir.join(format!("{resref}.mdx"));
        if let Err(why) =
            odyssey_mdl::write_mdl_mdx_atomic(&mdl_path, &mdx_path, &mdl_bytes, &mdx_bytes)
        {
            eprintln!("mdl mannequin: writing reference {resref}: {why}");
            return ExitCode::FAILURE;
        }
        let opts = UnpackOptions {
            game: Some(game_enum),
            dangly_as_vcolor: true,
        };
        match unpack_file(&mdl_path, &out, &opts) {
            Ok(report) => unpacked.push(json!({
                "name": resref,
                "reference_mdl": mdl_path,
                "glb": report.glb_path,
                "sidecar": report.sidecar_path,
                "nodes": report.node_count,
                "meshes": report.mesh_count,
            })),
            Err(why) => {
                eprintln!("mdl mannequin: unpacking {resref}: {why}");
                return ExitCode::FAILURE;
            }
        }
    }
    let readme = format!(
        "# kjk Canonical Mannequin Kit ({preset})\n\n\
         - Body rig: `{body_name}.glb` + `{body_name}.kjkmdl.toml` (hooks: `headhook`, `rhand`, `lhand`)\n\
         - Head rig: `{head_name}.glb` + `{head_name}.kjkmdl.toml` (hooks: `gogglehook`, `talkdummy`)\n\
         - Stock reference models: `reference/{body_name}.mdl`, `reference/{head_name}.mdl`\n\n\
         ## Authoring & Live Preview Loop\n\n\
         1. Sculpt armor/headgear/weapons directly onto `{body_name}.glb` / `{head_name}.glb` in Blender.\n\
         2. Compile with `kjk mdl pack <edited>.glb --reference reference/{body_name}.mdl --preserve-skeleton --auto-split-skin --out <mod>/override/`.\n\
         3. Preview live with hot-reload:\n\
            `kjk-studio character {} --mannequin {preset} --mod <mod> --watch`\n",
        game.key()
    );
    let _ = std::fs::write(out.join("README.md"), readme);
    if as_json {
        outln!(
            "{}",
            json!({
                "status": "ok",
                "preset": preset,
                "out": out,
                "models": unpacked,
            })
        );
    } else {
        outln!(
            "unpacked {preset} mannequin kit ({body_name}, {head_name}) into {}",
            out.display()
        );
    }
    ExitCode::SUCCESS
}
