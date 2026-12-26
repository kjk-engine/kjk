//! PNG/TGA -> `.tpc` texture compiler built on `image` + `fmt_odyssey::tpc_write`.

use std::fs;
use std::path::Path;

use fmt_odyssey::dxt;
use fmt_odyssey::texture::PixelFormat;
use fmt_odyssey::tpc_write::{TpcExtras, TpcWriteOptions, encode_threads, write_tpc_with};
use fmt_odyssey::txi::Txi;

use crate::write_file_atomic;

/// Options for compiling an image file (PNG/TGA/JPEG) to a KOTOR `.tpc`.
#[derive(Debug, Clone)]
pub struct TexCompileOptions {
    pub format: PixelFormat,
    pub mipmaps: bool,
    pub normal_map: bool,
    pub txi: Option<String>,
}

impl TexCompileOptions {
    pub fn parse_format(raw: &str) -> Result<PixelFormat, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "bc5" => Ok(PixelFormat::Bc5),
            "bc7" => Ok(PixelFormat::Bc7),
            "dxt1" | "bc1" => Ok(PixelFormat::Dxt1),
            "dxt5" | "bc3" => Ok(PixelFormat::Dxt5),
            "rgb" | "rgb8" => Ok(PixelFormat::Rgb8),
            "rgba" | "rgba8" => Ok(PixelFormat::Rgba8),
            "grey" | "gray" | "grey8" | "gray8" => Ok(PixelFormat::Grey8),
            other => Err(format!(
                "unknown TPC format {other:?} (expected bc7, bc5, dxt1, dxt5, rgb8, rgba8, grey8)"
            )),
        }
    }
}

/// The TXI key that says a texture's smaller levels keep the coverage of its
/// first one. Its number is the alpha at which the texture is cut out.
pub const COVERAGE_KEY: &str = "kjk_coverage";

/// The TXI key that takes the pixels of another texture.
pub const SHARE_KEY: &str = "kjk_share";

/// The alpha at which kjk cuts out hair and punch-through textures.
pub const CUTOUT_ALPHA: f32 = 0.35;

/// Choices of `compile_image` beyond `TexCompileOptions`.
#[derive(Debug, Clone, Copy, Default)]
pub struct TexExtras {
    /// Leave out the largest levels until no side is longer than this.
    pub max_size: Option<usize>,
    /// Whether the smaller levels keep the first level's share of texels
    /// above `CUTOUT_ALPHA`. `None` does it for a BC7 texture with `blending
    /// punchthrough`, as the game cannot do it for BC7 on load.
    pub keep_coverage: Option<bool>,
}

/// What `compile_image` wrote.
#[derive(Debug, Clone, Default)]
pub struct TexReport {
    pub width: usize,
    pub height: usize,
    pub mips: usize,
    pub bytes: usize,
    /// Whether the smaller levels were made to keep the coverage.
    pub kept_coverage: bool,
    /// What the person who compiles the texture should know.
    pub warnings: Vec<String>,
}

/// Compiles `input_path` (PNG/TGA/JPEG) to a binary `.tpc` at `output_path`.
/// Returns `(width, height, mip_count, bytes_written)`.
pub fn compile_image_to_tpc(
    input_path: &Path,
    output_path: &Path,
    options: &TexCompileOptions,
) -> Result<(usize, usize, usize, usize), String> {
    let report = compile_image(input_path, output_path, options, &TexExtras::default())?;
    Ok((report.width, report.height, report.mips, report.bytes))
}

/// `compile_image_to_tpc` with the choices of `TexExtras`.
pub fn compile_image(
    input_path: &Path,
    output_path: &Path,
    options: &TexCompileOptions,
    extras: &TexExtras,
) -> Result<TexReport, String> {
    let mut reader = image::ImageReader::open(input_path)
        .and_then(image::ImageReader::with_guessed_format)
        .map_err(|e| format!("reading image {}: {e}", input_path.display()))?;
    // A 16-bit picture of 8192 texels a side is over the default limit.
    reader.no_limits();
    let img = reader
        .decode()
        .map_err(|e| format!("decoding image {}: {e}", input_path.display()))?;
    let rgba = img.into_rgba8();
    let (w, h) = (rgba.width() as usize, rgba.height() as usize);
    let pixels = rgba.as_raw();
    let mut report = TexReport::default();

    let uniform = uniform_alpha(pixels);
    let txi = Txi::parse(options.txi.as_deref().unwrap_or("").as_bytes());
    report.kept_coverage = options.mipmaps
        && extras.keep_coverage.unwrap_or_else(|| {
            options.format == PixelFormat::Bc7 && !uniform && is_punch_through(&txi)
        });
    if options.format == PixelFormat::Bc5 && !uniform {
        report.warnings.push(
            "The picture's alpha holds a mask, and BC5 has no alpha. The mask is lost. \
             Use --format bc7 --normal-map to keep it."
                .into(),
        );
    }
    if options.format.is_modern() && !(w.is_multiple_of(4) && h.is_multiple_of(4)) {
        report.warnings.push(format!(
            "The picture is {w} by {h}. Graphics cards take block compression only when both \
             sides are multiples of 4, so the game will unpack this texture on load."
        ));
    }
    let mut text = options.txi.clone();
    if report.kept_coverage && txi.get(COVERAGE_KEY).is_none() {
        let text = text.get_or_insert_default();
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&format!("{COVERAGE_KEY} {CUTOUT_ALPHA}\n"));
    }

    let tpc_opts = TpcWriteOptions {
        format: options.format,
        mipmaps: options.mipmaps,
        normal_map: options.normal_map,
        txi: text,
        header_key: None,
    };
    let tpc_extras = TpcExtras {
        bc7: Some(&encode_bc7),
        coverage: report.kept_coverage.then_some(CUTOUT_ALPHA),
        max_side: extras.max_size,
    };
    let bytes = write_tpc_with(w, h, pixels, &tpc_opts, &tpc_extras)
        .map_err(|e| format!("encoding TPC {}: {e}", output_path.display()))?;
    report.width = usize::from(u16::from_le_bytes([bytes[8], bytes[9]]));
    report.height = usize::from(u16::from_le_bytes([bytes[10], bytes[11]]));
    report.mips = usize::from(bytes[13]);
    report.bytes = bytes.len();
    write_file_atomic(output_path, &bytes)?;
    Ok(report)
}

/// Writes a texture without a picture of its own. It takes the pixels of the
/// texture `source` and has its own TXI. Its image is one grey texel, which
/// the games draw, as they do not know the key. Returns the file's size.
pub fn write_shared_tpc(
    output_path: &Path,
    source: &str,
    txi: Option<&str>,
) -> Result<usize, String> {
    let source = source.trim().to_ascii_lowercase();
    let source = source.strip_suffix(".tpc").unwrap_or(&source);
    let good = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    if source.is_empty() || !source.chars().all(good) {
        return Err(format!(
            "{source:?} is not a texture name. A name holds letters, digits, _ and -."
        ));
    }
    let own = output_path.file_stem().and_then(|stem| stem.to_str());
    if own.is_some_and(|own| own.eq_ignore_ascii_case(source)) {
        return Err(format!("{source} cannot share its own pixels"));
    }
    let mut text = format!("{SHARE_KEY} {source}\n");
    text.push_str(txi.unwrap_or(""));
    let options = TpcWriteOptions {
        txi: Some(text),
        ..TpcWriteOptions::new(PixelFormat::Rgba8)
    };
    let bytes = write_tpc_with(1, 1, &[128, 128, 128, 255], &options, &TpcExtras::default())
        .map_err(|e| format!("encoding TPC {}: {e}", output_path.display()))?;
    write_file_atomic(output_path, &bytes)?;
    Ok(bytes.len())
}

/// Whether every texel of an RGBA8 image has the same alpha.
fn uniform_alpha(rgba: &[u8]) -> bool {
    let texels = rgba.as_chunks::<4>().0;
    texels.iter().all(|texel| texel[3] == texels[0][3])
}

/// Whether the game draws a texture with this TXI as a cut-out. The keys of
/// hair do not count, because they mostly stand in the TXI of an `_rm` map,
/// whose alpha is no shape.
fn is_punch_through(txi: &Txi) -> bool {
    (txi.get("blending"))
        .is_some_and(|values| values.join(" ").eq_ignore_ascii_case("punchthrough"))
}

/// Encodes an RGBA8 image as BC7 blocks with Intel's encoder, on several
/// threads. A block whose texels are all opaque, or all have alpha 0, keeps
/// that alpha exactly.
pub fn encode_bc7(rgba: &[u8], width: usize, height: usize) -> Vec<u8> {
    let (across, down) = (width.div_ceil(4), height.div_ceil(4));
    let mut out = vec![0u8; across * down * 16];
    // Each thread takes the next row when it is done with one, because some
    // rows take much longer than others.
    let rows = std::sync::Mutex::new(out.chunks_mut(across * 16).enumerate());
    std::thread::scope(|scope| {
        for _ in 0..encode_threads().min(down) {
            scope.spawn(|| {
                let mut texels = vec![0u8; across * 64];
                loop {
                    let next = (rows.lock().unwrap_or_else(|e| e.into_inner())).next();
                    let Some((row, blocks)) = next else {
                        break;
                    };
                    whole_blocks(rgba, (width, height), row * 4, &mut texels);
                    encode_bc7_row(&texels, blocks);
                }
            });
        }
    });
    out
}

/// Copies the four lines from `top` on into `texels`. The last column and line
/// are repeated where the image ends inside a block.
fn whole_blocks(rgba: &[u8], (width, height): (usize, usize), top: usize, texels: &mut [u8]) {
    let wide = texels.len() / 4;
    for (y, line) in texels.chunks_exact_mut(wide).enumerate() {
        let from = &rgba[(top + y).min(height - 1) * width * 4..][..width * 4];
        line[..width * 4].copy_from_slice(from);
        for pad in line[width * 4..].as_chunks_mut::<4>().0 {
            pad.copy_from_slice(&from[width * 4 - 4..]);
        }
    }
}

/// One row of blocks, from four lines of whole blocks.
fn encode_bc7_row(texels: &[u8], blocks: &mut [u8]) {
    use intel_tex_2::bc7;
    let stride = texels.len() / 4;
    let texel = |at: usize, i: usize| (i / 4) * stride + (at * 4 + i % 4) * 4;
    let every_alpha = |at: usize, alpha: u8| (0..16).all(|i| texels[texel(at, i) + 3] == alpha);
    // Encodes the blocks of `picked` alone, with settings of their own.
    let encode = |picked: &[usize], settings: &bc7::EncodeSettings| {
        let wide = picked.len() * 16;
        let mut own = vec![0u8; wide * 4];
        for (to, &at) in picked.iter().enumerate() {
            for y in 0..4 {
                let from = y * stride + at * 16;
                own[y * wide + to * 16..][..16].copy_from_slice(&texels[from..from + 16]);
            }
        }
        let surface = intel_tex_2::RgbaSurface {
            data: &own,
            width: (picked.len() * 4) as u32,
            height: 4,
            stride: wide as u32,
        };
        let mut encoded = vec![0u8; wide];
        if !picked.is_empty() {
            bc7::compress_blocks_into(settings, &surface, &mut encoded);
        }
        encoded
    };
    let blocks = blocks.as_chunks_mut::<16>().0;
    // Without an alpha to keep, the encoder can spend every bit on the colour.
    let (opaque, others): (Vec<usize>, Vec<usize>) =
        (0..blocks.len()).partition(|&at| every_alpha(at, 255));
    // On the maps of characters, more modes than these cost twice the time and
    // win less than 0.4 dB. Without the choice of the channel that is kept
    // apart from the others, roughness maps lose 2 dB, and normal maps with a
    // mask lose 6 dB.
    let with_alpha = bc7::EncodeSettings {
        mode45_channel0: 0,
        ..bc7::alpha_very_fast_settings()
    };
    for (picked, settings) in [
        (&opaque, bc7::opaque_fast_settings()),
        (&others, with_alpha),
    ] {
        let encoded = encode(picked, &settings);
        for (&at, block) in picked.iter().zip(encoded.as_chunks::<16>().0) {
            blocks[at] = *block;
        }
    }
    // The alpha that a whole block has, if it is 0 or 255.
    let flat = |at: usize| [0, 255].into_iter().find(|&alpha| every_alpha(at, alpha));
    let drifts = |block: &[u8; 16], alpha: u8| {
        let decoded = dxt::bc7_block(block);
        decoded.as_chunks::<4>().0.iter().any(|t| t[3] != alpha)
    };
    let drifted: Vec<(usize, u8)> = (0..blocks.len())
        .filter_map(|at| Some((at, flat(at)?)))
        .filter(|&(at, alpha)| drifts(&blocks[at], alpha))
        .collect();
    // Modes 4 and 5 keep the alpha apart from the colour, so an alpha that is
    // the same everywhere is exact.
    let apart = bc7::EncodeSettings {
        mode_selection: [false, false, true, false],
        mode45_channel0: 3,
        ..bc7::alpha_basic_settings()
    };
    let picked: Vec<usize> = drifted.iter().map(|&(at, _)| at).collect();
    let encoded = encode(&picked, &apart);
    for (&(at, alpha), block) in drifted.iter().zip(encoded.as_chunks::<16>().0) {
        if !drifts(block, alpha) {
            blocks[at] = *block;
        }
    }
}

/// Reads an optional TXI file (or inline TXI text).
///
/// Inline TXI directives may be separated by newlines or `;` (matching the
/// single-line CLI convention `--txi "skin_sss 0.24; skin_sheen 0.58"`).
pub fn load_txi_text(
    txi_file: Option<&Path>,
    inline_txi: Option<&str>,
) -> Result<Option<String>, String> {
    let mut parts = Vec::new();
    if let Some(path) = txi_file {
        let text =
            fs::read_to_string(path).map_err(|e| format!("reading TXI {}: {e}", path.display()))?;
        if !text.trim().is_empty() {
            parts.push(text.trim_end().to_string());
        }
    }
    if let Some(inline) = inline_txi {
        for directive in inline.split(['\n', ';']) {
            let trimmed = directive.trim();
            if !trimmed.is_empty() {
                parts.push(trimmed.to_string());
            }
        }
    }
    if parts.is_empty() {
        Ok(None)
    } else {
        let mut combined = parts.join("\n");
        combined.push('\n');
        Ok(Some(combined))
    }
}
