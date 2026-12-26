//! kjk's own `.tpc` formats, BC5 and BC7 (`fmt_odyssey`, `odyssey_mdl::tex`,
//! `asset_odyssey::texture`): writing, reading, every detail level, damaged
//! files, coverage, sizes and the `kjk_share` file. It needs no game install.

use asset_odyssey::texture::{Encoding, TextureIr, level_rgba, looks_like_tangent_normal_map};
use fmt_odyssey::dxt;
use fmt_odyssey::texture::{PixelFormat, Texture};
use fmt_odyssey::tpc_write::{TpcExtras, TpcWriteOptions, write_tpc, write_tpc_with};
use odyssey_mdl::tex::{
    TexCompileOptions, TexExtras, compile_image, encode_bc7, load_txi_text, write_shared_tpc,
};

/// Smooth colours with some fine grain, opaque.
fn skin_like(width: usize, height: usize) -> Vec<u8> {
    let mut rgba = Vec::with_capacity(width * height * 4);
    for y in 0..height {
        for x in 0..width {
            let grain = ((x * 7 + y * 13) % 5) as f32 * 1.5;
            let (u, v) = (x as f32 / width as f32, y as f32 / height as f32);
            let red = 150.0 + 60.0 * (u * 6.0).sin() + grain;
            let green = 110.0 + 40.0 * (v * 5.0).cos() + grain;
            let blue = 90.0 + 30.0 * ((u + v) * 4.0).sin() + grain;
            rgba.extend([red as u8, green as u8, blue as u8, 255]);
        }
    }
    rgba
}

/// A bumpy normal map, with `alpha`.
fn normals(width: usize, height: usize, alpha: u8) -> Vec<u8> {
    let mut rgba = Vec::with_capacity(width * height * 4);
    for y in 0..height {
        for x in 0..width {
            let nx = 0.45 * (x as f32 * 0.31).sin();
            let ny = 0.45 * (y as f32 * 0.23).cos();
            let nz = (1.0 - nx * nx - ny * ny).sqrt();
            let byte = |v: f32| ((v * 0.5 + 0.5) * 255.0).round() as u8;
            rgba.extend([byte(nx), byte(ny), byte(nz), alpha]);
        }
    }
    rgba
}

fn write(width: usize, height: usize, rgba: &[u8], format: PixelFormat) -> Vec<u8> {
    let options = TpcWriteOptions {
        txi: Some("skin_sss 0.5\nmipmap 1\n".into()),
        ..TpcWriteOptions::new(format)
    };
    let extras = TpcExtras {
        bc7: Some(&encode_bc7),
        ..TpcExtras::default()
    };
    write_tpc_with(width, height, rgba, &options, &extras).expect("write")
}

/// The rows of `rgba` in the other order: a TPC stores the bottom row first.
fn flipped(rgba: &[u8], width: usize) -> Vec<u8> {
    rgba.chunks(width * 4).rev().flatten().copied().collect()
}

fn mean_error(a: &[u8], b: &[u8], channels: &[usize]) -> f64 {
    assert_eq!(a.len(), b.len());
    let mut sum = 0u64;
    for (a, b) in a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0) {
        sum += (channels.iter())
            .map(|&c| u64::from(a[c].abs_diff(b[c])))
            .sum::<u64>();
    }
    sum as f64 / (a.len() / 4 * channels.len()) as f64
}

#[test]
fn bc7_and_bc5_keep_every_level() {
    let (width, height) = (64, 32);
    for (format, encoding, rgba) in [
        (PixelFormat::Bc7, Encoding::Bc7, skin_like(width, height)),
        (PixelFormat::Bc5, Encoding::Bc5, normals(width, height, 0)),
    ] {
        let bytes = write(width, height, &rgba, format);
        let texture = Texture::parse_tpc(&bytes).expect("parse");
        assert_eq!(texture.format, format);
        assert_eq!(texture.txi.number("skin_sss"), Some(0.5));
        let ir = TextureIr::from_texture(&texture, None).expect("an image");
        assert_eq!(ir.encoding, encoding);
        // 64, 32, 16, 8, 4, 2 and 1 texels wide.
        assert_eq!(ir.mips.len(), 7);
        for (level, data) in ir.mips.iter().enumerate() {
            let (w, h) = ir.level_size(level);
            assert_eq!(data.len(), w.div_ceil(4) * h.div_ceil(4) * 16);
            let rgba = level_rgba(ir.encoding, data, w, h).expect("a level decodes");
            assert_eq!(rgba.len(), w * h * 4);
        }
        let first = level_rgba(ir.encoding, &ir.mips[0], width, height).expect("decode");
        let error = mean_error(&first, &flipped(&rgba, width), &[0, 1, 2]);
        assert!(error < 1.5, "{format:?}: {error}");

        // A card that cannot read the blocks gets the same pixels.
        let plain = ir.decoded();
        assert_eq!(plain.encoding, Encoding::Rgba8);
        assert_eq!(plain.mips.len(), ir.mips.len());
        assert_eq!(plain.mips[0], first);

        // Whole levels are dropped, and the blocks stay as they are.
        let small = ir.cap_mips(16).expect("a smaller texture");
        assert_eq!(
            (small.width, small.height, small.encoding),
            (16, 8, encoding)
        );
        assert_eq!(small.mips[0], ir.mips[2]);
    }
}

#[test]
fn bc5_levels_are_unit_normals_and_face_out() {
    let bytes = write(64, 64, &normals(64, 64, 255), PixelFormat::Bc5);
    let texture = Texture::parse_tpc(&bytes).expect("parse");
    let ir = TextureIr::from_companion_texture(&texture, None).expect("an image");
    assert!(looks_like_tangent_normal_map(&ir));
    assert!(!ir.facts.alpha);
    for (level, data) in ir.mips.iter().enumerate() {
        let (w, h) = ir.level_size(level);
        let rgba = level_rgba(ir.encoding, data, w, h).expect("decode");
        for texel in rgba.as_chunks::<4>().0 {
            let n = [texel[0], texel[1], texel[2]].map(|v| f32::from(v) / 127.5 - 1.0);
            let length = n.iter().map(|v| v * v).sum::<f32>().sqrt();
            assert!((length - 1.0).abs() < 0.02, "level {level}: {n:?}");
            assert!(n[2] > 0.0);
            // BC5 holds no mask.
            assert_eq!(texel[3], 0);
        }
    }
}

#[test]
fn odd_sizes_unpack_on_load() {
    // 30 by 18 is not whole blocks, so a graphics card refuses its blocks.
    let rgba = skin_like(30, 18);
    let bytes = write(30, 18, &rgba, PixelFormat::Bc7);
    let texture = Texture::parse_tpc(&bytes).expect("parse");
    let ir = TextureIr::from_texture(&texture, None).expect("an image");
    assert_eq!(
        (ir.width, ir.height, ir.encoding),
        (30, 18, Encoding::Rgba8)
    );
    let error = mean_error(&ir.mips[0], &flipped(&rgba, 30), &[0, 1, 2]);
    assert!(error < 2.0, "{error}");
}

#[test]
fn damaged_files_are_refused_with_a_reason() {
    for format in [PixelFormat::Bc7, PixelFormat::Bc5] {
        let good = write(32, 32, &normals(32, 32, 255), format);
        let why = |bytes: &[u8]| {
            Texture::parse_tpc(bytes)
                .err()
                .map(|error| error.to_string())
                .unwrap_or(String::new())
        };
        assert_eq!(why(&good), "");
        // One changed byte in the pixels.
        let mut bytes = good.clone();
        bytes[128 + 700] ^= 0x10;
        assert!(why(&bytes).contains("checksum"), "{}", why(&bytes));
        // A header with another size of its first level.
        let mut bytes = good.clone();
        bytes[0] ^= 0x10;
        assert!(why(&bytes).contains("first level"), "{}", why(&bytes));
        // More levels than the image can have.
        let mut bytes = good.clone();
        bytes[13] = 12;
        assert!(why(&bytes).contains("levels"), "{}", why(&bytes));
        // A file that is cut short, at every length.
        let texels = good.len() - "skin_sss 0.5\nmipmap 1\n".len();
        for length in (0..texels).step_by(37) {
            assert_ne!(why(&good[..length]), "", "cut at {length}");
        }
    }
    // The formats the games have are read as before, a cut one too: its
    // whole levels are kept.
    let old = write(32, 32, &skin_like(32, 32), PixelFormat::Dxt5);
    let texture = Texture::parse_tpc(&old[..128 + 1024 + 256]).expect("a cut DXT5 file reads");
    assert_eq!(texture.layers[0].len(), 2);
}

#[test]
fn old_formats_write_the_same_bytes() {
    // The new choices change nothing for a caller that asks for none of them,
    // and leave the header bytes that hold the checksum at 0.
    let rgba = skin_like(32, 16);
    for format in [
        PixelFormat::Grey8,
        PixelFormat::Rgb8,
        PixelFormat::Rgba8,
        PixelFormat::Dxt1,
        PixelFormat::Dxt5,
    ] {
        let options = TpcWriteOptions::new(format);
        let bytes = write_tpc(32, 16, &rgba, &options).expect("write");
        assert_eq!(&bytes[14..128], &[0u8; 114]);
        let texture = Texture::parse_tpc(&bytes).expect("parse");
        assert_eq!(texture.format, format);
        assert_eq!(texture.layers[0].len(), 6);
    }
}

#[test]
fn a_skin_mask_stays_exact_away_from_its_edge() {
    // Skin has alpha 0, and everything else has alpha 255. The edge of the
    // disc runs through blocks, and those may be off by a little.
    let side = 128usize;
    let mut rgba = skin_like(side, side);
    for (at, texel) in rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = ((at % side) as f32 - 64.0, (at / side) as f32 - 64.0);
        texel[3] = if x.hypot(y) < 40.0 { 0 } else { 255 };
    }
    let blocks = encode_bc7(&rgba, side, side);
    let decoded = dxt::decode_bc7(&blocks, side, side).expect("decode");
    for by in 0..side / 4 {
        for bx in 0..side / 4 {
            let alphas: Vec<(u8, u8)> = (0..16)
                .map(|i| ((by * 4 + i / 4) * side + bx * 4 + i % 4) * 4 + 3)
                .map(|at| (rgba[at], decoded[at]))
                .collect();
            let uniform = alphas.iter().all(|a| a.0 == alphas[0].0);
            for (wanted, got) in alphas {
                let most = if uniform { 0 } else { 12 };
                assert!(
                    wanted.abs_diff(got) <= most,
                    "block {bx},{by}: {wanted} {got}"
                );
            }
        }
    }
    assert!(dxt::bc7_see_through(&blocks));
    assert!(!dxt::bc7_all_transparent(&blocks));
    assert!(!dxt::bc7_without_blue(&blocks));
    let histogram = dxt::bc7_alpha_histogram(&blocks, side, side).expect("a histogram");
    assert_eq!(histogram.iter().sum::<usize>(), side * side);
}

fn temp_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("kjk_tex_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir");
    dir
}

/// The share of a level's texels whose alpha is over 0.35.
fn covered(ir: &TextureIr, level: usize) -> f64 {
    let (w, h) = ir.level_size(level);
    let rgba = level_rgba(ir.encoding, &ir.mips[level], w, h).expect("decode");
    let texels = rgba.as_chunks::<4>().0;
    texels.iter().filter(|t| t[3] > 89).count() as f64 / texels.len() as f64
}

#[test]
fn hair_keeps_its_coverage_and_sizes_are_cut() {
    let dir = temp_dir("hair");
    let side = 256u32;
    // Thin strands, one texel wide, each with an alpha of its own. Most are faint.
    let strands = image::RgbaImage::from_fn(side, side, |x, y| {
        let strand = (x + y / 16).wrapping_mul(2_654_435_761) >> 16;
        let share = (strand & 0xff) as f32 / 255.0;
        image::Rgba([90, 60, 40, (share.powi(3) * 255.0) as u8])
    });
    let png = dir.join("hair.png");
    strands.save(&png).expect("save png");
    let compile = |txi: &str, extras: TexExtras| {
        let out = dir.join("hair.tpc");
        let options = TexCompileOptions {
            format: PixelFormat::Bc7,
            mipmaps: true,
            normal_map: false,
            txi: load_txi_text(None, Some(txi)).expect("txi"),
        };
        let report = compile_image(&png, &out, &options, &extras).expect("compile");
        let texture = Texture::parse_tpc(&std::fs::read(&out).expect("read")).expect("parse");
        let ir = TextureIr::from_texture(&texture, None).expect("an image");
        (report, ir)
    };

    let keep = TexExtras {
        keep_coverage: Some(true),
        ..TexExtras::default()
    };
    let (report, ir) = compile("hair_shader 1", keep);
    assert!(report.kept_coverage);
    assert_eq!(ir.facts.coverage, Some(0.35));
    assert!(!ir.can_rescale_alpha_mips());
    let first = covered(&ir, 0);
    for level in 1..5 {
        let share = covered(&ir, level) / first;
        assert!((0.7..1.4).contains(&share), "level {level}: {share}");
    }

    // Without it, a level that averages the strands covers nothing.
    // The keys alone do not turn it on, because an `_rm` map has them too.
    let (report, ir) = compile("hair_shader 1", TexExtras::default());
    assert!(!report.kept_coverage);
    assert_eq!(ir.facts.coverage, None);
    assert!(covered(&ir, 4) < 0.05);

    // A punch-through texture is always a cut-out.
    let (report, _) = compile("blending punchthrough", TexExtras::default());
    assert!(report.kept_coverage);

    let small = TexExtras {
        max_size: Some(64),
        ..TexExtras::default()
    };
    let (report, ir) = compile("hair_shader 1", small);
    assert_eq!((report.width, report.height, report.mips), (64, 64, 7));
    assert_eq!((ir.width, ir.height), (64, 64));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_mask_that_bc5_drops_is_reported() {
    let dir = temp_dir("mask");
    let mut picture = normals(16, 16, 0);
    picture[3] = 200;
    let png = dir.join("body_n.png");
    image::RgbaImage::from_raw(16, 16, picture)
        .expect("an image")
        .save(&png)
        .expect("save png");
    let options = |format| TexCompileOptions {
        format,
        mipmaps: true,
        normal_map: true,
        txi: None,
    };
    let out = dir.join("body_n.tpc");
    let compile = |format| {
        compile_image(&png, &out, &options(format), &TexExtras::default()).expect("compile")
    };
    assert_eq!(compile(PixelFormat::Bc5).warnings.len(), 1);
    assert!(compile(PixelFormat::Bc7).warnings.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_share_file_names_its_source() {
    let dir = temp_dir("share");
    let out = dir.join("carth_eye.tpc");
    write_shared_tpc(&out, "Hero_Eye.tpc", Some("eye_shader 1\n")).expect("write");
    let bytes = std::fs::read(&out).expect("read");
    assert!(bytes.len() < 512, "{}", bytes.len());
    let texture = Texture::parse_tpc(&bytes).expect("parse");
    assert_eq!(
        texture.txi.get("kjk_share"),
        Some(&["hero_eye".to_string()][..])
    );
    assert_eq!(texture.txi.number("eye_shader"), Some(1.0));
    assert!(write_shared_tpc(&out, "carth_eye", None).is_err());
    assert!(write_shared_tpc(&out, "../eye", None).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}
