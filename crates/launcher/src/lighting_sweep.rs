//! `kjk lighting sweep <game> <module> <set>`: how bright each baked
//! lightmap of one area is on screen, against the game's own stored
//! lightmap of the same name. A developer's command, so it is built with the
//! `probes` feature only.
//!
//! `<set>` is an area's folder of baked lightmaps, as the lighting download
//! installs it, or a bake's set `b`. For each PNG in it the command adds the
//! lightmap's fill and floor to the baked texels, as the game does when it
//! loads the bake (`add_stored_fill` in `crates/game/src/viewer.rs`), and
//! prints one line:
//!
//! `<lightmap> stored <mean> baked <mean> ratio <baked / stored> texels <n>`
//!
//! Both means are the mean brightness (the luma of the level the game
//! draws) over the texels where the stored lightmap shows more than
//! `LIT`. A lightmap that `stored.txt` names has no PNG and is not listed.

use std::path::Path;
use std::process::ExitCode;

use bevy::math::Vec3;
use fmt_odyssey::texture::texture_txi;
use kjk_game::stored_fill::{GAIN, GAMMA, StoredTexels, level_of, linear_of};
use vfs::resolver::{Resolver, TextureQuality};
use vfs::{DirIndex, Discovery, Game};

/// The least brightness of a stored texel that counts as lit.
const LIT: f32 = 0.02;

fn luma(c: Vec3) -> f32 {
    0.2126 * c.x + 0.7152 * c.y + 0.0722 * c.z
}

/// The numbers of a `fill.txt` or a `floor.txt`, by lightmap name.
fn numbers(folder: &Path, file: &str) -> std::collections::BTreeMap<String, f32> {
    let Ok(text) = std::fs::read_to_string(folder.join(file)) else {
        return Default::default();
    };
    (text.lines())
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| {
            let (name, number) = line.split_once(' ')?;
            Some((name.to_ascii_lowercase(), number.trim().parse().ok()?))
        })
        .collect()
}

pub fn run(discovery: &Discovery, game: &str, module: &str, set: &Path) -> ExitCode {
    let Some(game) = Game::from_key(game).filter(|game| *game != Game::JediAcademy) else {
        eprintln!("sweep: use k1 or tsl");
        return ExitCode::from(2);
    };
    let Some(install) = discovery.get(game) else {
        eprintln!("{}: not found (set {})", game.key(), game.env_var());
        return ExitCode::FAILURE;
    };
    let resolver = match DirIndex::of_install(install)
        .map_err(|error| error.to_string())
        .and_then(|index| {
            Resolver::open(game, &index, Some(module), TextureQuality::High)
                .map_err(|error| error.to_string())
        }) {
        Ok(resolver) => resolver,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    let (fills, floors) = (numbers(set, "fill.txt"), numbers(set, "floor.txt"));
    let Ok(entries) = std::fs::read_dir(set) else {
        eprintln!("{}: does not read", set.display());
        return ExitCode::FAILURE;
    };
    let mut names: Vec<String> = (entries.flatten())
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            name.strip_suffix(".png").map(str::to_string)
        })
        .collect();
    names.sort();
    for name in names {
        let stored = resolver.read_texture(&name).and_then(Result::ok).and_then(|parsed| {
            let txi = texture_txi(Some(&parsed), |restype| resolver.read(&name, restype));
            asset_odyssey::texture::TextureIr::from_texture(&parsed, txi.as_ref())
        });
        let Some(stored) = stored.as_ref().and_then(StoredTexels::of) else {
            println!("{name} stored unreadable");
            continue;
        };
        let Ok(picture) = image::open(set.join(format!("{name}.png"))) else {
            println!("{name} baked unreadable");
            continue;
        };
        let picture = picture.into_rgba8();
        let (w, h) = (picture.width() as usize, picture.height() as usize);
        let (fill, floor) = (fills.get(&name).copied(), floors.get(&name).copied());
        let (mut stored_sum, mut baked_sum, mut texels) = (0.0f64, 0.0f64, 0usize);
        for y in 0..h {
            for x in 0..w {
                let (u, v) = ((x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32);
                let stored_level = stored.at(u, v);
                if luma(stored_level) <= LIT {
                    continue;
                }
                let pixel = picture.get_pixel(x as u32, y as u32);
                let level = Vec3::new(
                    f32::from(pixel[0]),
                    f32::from(pixel[1]),
                    f32::from(pixel[2]),
                ) / 255.0
                    * GAIN;
                let mut light = linear_of(level);
                let added = stored_level.powf(GAMMA);
                if let Some(fill) = fill {
                    light += added * fill;
                }
                if let Some(floor) = floor {
                    light = light.max(added * floor);
                }
                stored_sum += f64::from(luma(stored_level));
                baked_sum += f64::from(luma(level_of(light)));
                texels += 1;
            }
        }
        if texels == 0 {
            println!("{name} stored 0 baked 0 ratio 1 texels 0");
            continue;
        }
        let (stored_mean, baked_mean) = (stored_sum / texels as f64, baked_sum / texels as f64);
        println!(
            "{name} stored {stored_mean:.4} baked {baked_mean:.4} ratio {:.3} texels {texels}",
            baked_mean / stored_mean
        );
    }
    ExitCode::SUCCESS
}
