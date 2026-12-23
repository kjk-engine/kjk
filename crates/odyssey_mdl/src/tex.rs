//! PNG/TGA -> `.tpc` texture compiler built on `image` + `fmt_odyssey::tpc_write`.

use std::fs;
use std::path::Path;

use fmt_odyssey::texture::PixelFormat;
use fmt_odyssey::tpc_write::{TpcWriteOptions, write_tpc};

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
            "dxt1" | "bc1" => Ok(PixelFormat::Dxt1),
            "dxt5" | "bc3" => Ok(PixelFormat::Dxt5),
            "rgb" | "rgb8" => Ok(PixelFormat::Rgb8),
            "rgba" | "rgba8" => Ok(PixelFormat::Rgba8),
            "grey" | "gray" | "grey8" | "gray8" => Ok(PixelFormat::Grey8),
            other => Err(format!(
                "unknown TPC format {other:?} (expected dxt1, dxt5, rgb8, rgba8, grey8)"
            )),
        }
    }
}

/// Compiles `input_path` (PNG/TGA/JPEG) to a binary `.tpc` at `output_path`.
/// Returns `(width, height, mip_count, bytes_written)`.
pub fn compile_image_to_tpc(
    input_path: &Path,
    output_path: &Path,
    options: &TexCompileOptions,
) -> Result<(usize, usize, usize, usize), String> {
    let img = image::open(input_path)
        .map_err(|e| format!("decoding image {}: {e}", input_path.display()))?;
    let rgba = img.to_rgba8();
    let (w, h) = (rgba.width() as usize, rgba.height() as usize);

    let tpc_opts = TpcWriteOptions {
        format: options.format,
        mipmaps: options.mipmaps,
        normal_map: options.normal_map,
        txi: options.txi.clone(),
        header_key: None,
    };
    let bytes = write_tpc(w, h, rgba.as_raw(), &tpc_opts)
        .map_err(|e| format!("encoding TPC {}: {e}", output_path.display()))?;
    let mip_count = usize::from(bytes[13]);
    write_file_atomic(output_path, &bytes)?;
    Ok((w, h, mip_count, bytes.len()))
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
