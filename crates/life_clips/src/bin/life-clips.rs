//! Looks at the clips of ordinary life on the games' own bodies:
//!
//! - `rest`: each body's rest skeleton and skin, as JSON.
//! - `check`: what every clip of a folder touches on every body.
//! - `skin`: one clip's body, vertex by vertex, for `tools/life_clips/`.
//! - `export`: a `.glb` character with the clips as its animations.
//!
//! A body is a model of the game, the path of a `.mdl` file (with its `.mdx`
//! beside it), or the path of a `.glb` character on Unreal's or Mixamo's
//! skeleton.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use asset_odyssey::model::ModelIr;
use clap::Parser;
use fmt_odyssey::mdl::Model;
use life_clips::check::{Skin, check, fitted, measured_in};
use life_clips::clip::Side;
use life_clips::glb::Glb;
use life_clips::{Body, Clip, solve};
use loose_wear::load::Models;
use serde_json::json;

#[derive(Parser)]
enum Args {
    /// The rest skeletons and skins of `models`, as JSON.
    Rest { game: String, models: Vec<String> },
    /// The contact checks of the clips in `clips` on `models`.
    Check {
        game: String,
        clips: PathBuf,
        models: Vec<String>,
        /// Every report as a line of JSON.
        #[arg(long)]
        json: bool,
        /// Only clips whose name begins so.
        #[arg(long, default_value = "")]
        only: String,
    },
    /// The skin of `model` (with `head` hung on it) in every key time of
    /// `clip`, as JSON.
    Skin {
        game: String,
        model: String,
        clip: PathBuf,
        #[arg(long)]
        head: Option<String>,
    },
    /// `figure` (a `.glb` character) with the clips in `clips` as its
    /// animations, written to `out`.
    Export {
        figure: PathBuf,
        clips: PathBuf,
        out: PathBuf,
        /// Only clips whose name begins so.
        #[arg(long, default_value = "")]
        only: String,
    },
}

fn main() -> ExitCode {
    let out = match Args::parse() {
        Args::Rest { game, models } => rest(&game, models),
        Args::Check {
            game,
            clips,
            models,
            json,
            only,
        } => checks((&game, &clips), models, json, &only),
        Args::Skin {
            game,
            model,
            clip,
            head,
        } => skinned(&game, (&model, head.as_deref()), &clip),
        Args::Export {
            figure,
            clips,
            out,
            only,
        } => export(&figure, &clips, &out, &only),
    };
    match out {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("{why}");
            ExitCode::FAILURE
        }
    }
}

/// The bodies that the commands name: `.glb` files and a game's models.
struct Bodies {
    game: String,
    models: Option<Models>,
}

impl Bodies {
    fn of(game: &str) -> Bodies {
        Bodies {
            game: game.to_string(),
            models: None,
        }
    }

    fn get(&mut self, name: &str) -> Result<Option<ModelIr>, String> {
        if name.ends_with(".glb") {
            return figure(Path::new(name))
                .and_then(|glb| glb.model())
                .map(Some);
        }
        if name.ends_with(".mdl") {
            return file(Path::new(name)).map(Some);
        }
        if self.models.is_none() {
            let game = match self.game.as_str() {
                "k1" => vfs::Game::Kotor1,
                "tsl" => vfs::Game::Kotor2,
                other => return Err(format!("no game {other}")),
            };
            let found = vfs::discover(|name| std::env::var(name).ok());
            self.models = Some(Models::open(&found, game)?);
        }
        match &mut self.models {
            Some(models) => Ok(models.get(name)?.cloned()),
            None => Ok(None),
        }
    }
}

fn named(path: &Path, why: impl std::fmt::Display) -> String {
    format!("{}: {why}", path.display())
}

fn bytes(path: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|why| named(path, why))
}

fn figure(path: &Path) -> Result<Glb, String> {
    Glb::read(&bytes(path)?).map_err(|why| named(path, why))
}

fn file(path: &Path) -> Result<ModelIr, String> {
    let model = Model::parse(&bytes(path)?, &bytes(&path.with_extension("mdx"))?);
    model
        .map(|model| ModelIr::from_model(&model))
        .map_err(|why| named(path, why))
}

fn clip(path: &Path) -> Result<Clip, String> {
    let text = std::fs::read_to_string(path).map_err(|why| format!("{}: {why}", path.display()))?;
    Clip::read(&text).map_err(|why| format!("{}: {why}", path.display()))
}

/// The clips of a folder, by name.
fn clips(folder: &Path) -> Result<Vec<Clip>, String> {
    let read = std::fs::read_dir(folder).map_err(|why| format!("{}: {why}", folder.display()))?;
    let mut paths: Vec<PathBuf> = (read.flatten().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .collect();
    paths.sort();
    paths.iter().map(|p| clip(p)).collect()
}

/// The one of `clips` that a body is measured in for `clip`.
fn family<'a>(clip: &'a Clip, clips: &'a [Clip]) -> &'a Clip {
    (measured_in(&clip.name))
        .and_then(|name| clips.iter().find(|c| c.name == name))
        .unwrap_or(clip)
}

fn skinned(game: &str, (model, head): (&str, Option<&str>), path: &Path) -> Result<(), String> {
    let all = clips(path.parent().ok_or("no folder")?)?;
    let clip = clip(path)?;
    let mut bodies = Bodies::of(game);
    let ir = bodies.get(model)?.ok_or("no such model")?;
    let head = match head {
        Some(head) => bodies.get(head)?,
        None => None,
    };
    let body = Body::new(&ir).ok_or("not a person's joints")?;
    let skin = Skin::new(&ir);
    let body = fitted(family(&clip, &all), &body, &skin);
    let rest: Vec<_> = body.nodes.iter().map(|n| (n.place, n.turn)).collect();
    let hook = (body.nodes.iter()).position(|n| n.name.eq_ignore_ascii_case("headhook"));
    let head = head
        .as_ref()
        .zip(hook)
        .map(|(ir, hook)| (ir, hook, Skin::new(ir)));
    let poses = solve::poses(&clip, &body);
    let frames: Vec<Vec<f32>> = (poses.iter())
        .map(|pose| {
            let placed: Vec<_> = pose
                .place
                .iter()
                .copied()
                .zip(pose.turn.iter().copied())
                .collect();
            let mut points = skin.at(&placed);
            if let Some((ir, hook, skin)) = &head {
                points.extend(skin.at(&hung(ir, placed[*hook], (pose.neck, pose.head))));
            }
            let round = |v: f32| (v * 1e4).round() / 1e4;
            points
                .iter()
                .flat_map(|p| p.to_array().map(round))
                .collect()
        })
        .collect();
    // Each hand's place and turn (`body::hand_axes`).
    let hand = |side: Side| -> Vec<Vec<f32>> {
        let limbs = body.limbs(side);
        (poses.iter())
            .map(|pose| {
                let turn = pose.turn[limbs.hand] * rest[limbs.hand].1.inverse() * limbs.hand_rest;
                let place = pose.place[limbs.hand];
                place
                    .to_array()
                    .into_iter()
                    .chain(turn.to_array())
                    .collect()
            })
            .collect()
    };
    let mut faces: Vec<u32> = Vec::new();
    let mut from = 0;
    for ir in [Some(&ir), head.as_ref().map(|(ir, ..)| *ir)]
        .into_iter()
        .flatten()
    {
        for mesh in ir.meshes.iter().filter(|m| m.alpha > 0.0) {
            faces.extend(mesh.indices.iter().map(|i| i + from));
            from += mesh.positions.len() as u32;
        }
    }
    println!(
        "{}",
        json!({"name": clip.name, "times": clip.times, "length": clip.length, "loops": clip.loops, "faces": faces, "frames": frames, "hands": {"L": hand(Side::L), "R": hand(Side::R)}})
    );
    Ok(())
}

/// A head model's nodes where its body holds it, its neck and head turned.
fn hung(
    ir: &asset_odyssey::model::ModelIr,
    at: (glam::Vec3, glam::Quat),
    (neck, head): (glam::Quat, glam::Quat),
) -> Vec<(glam::Vec3, glam::Quat)> {
    let mut placed: Vec<(glam::Vec3, glam::Quat)> = Vec::new();
    for node in &ir.nodes {
        let (place, turn) = node.parent.map_or(at, |p| placed[p]);
        let turned = match node.name.to_ascii_lowercase().as_str() {
            "neck_g" => neck,
            "head_g" => head,
            _ => glam::Quat::IDENTITY,
        };
        placed.push((
            place + turn * glam::Vec3::from_array(node.translation),
            turn * turned * glam::Quat::from_array(node.rotation),
        ));
    }
    placed
}

fn checks(
    (game, folder): (&str, &Path),
    names: Vec<String>,
    json: bool,
    only: &str,
) -> Result<(), String> {
    let clips = clips(folder)?;
    let mut bodies = Bodies::of(game);
    for name in names {
        let Some(ir) = bodies.get(&name)? else {
            eprintln!("{name}: not found");
            continue;
        };
        let Some(body) = Body::new(&ir) else {
            eprintln!("{name}: not a person's joints");
            continue;
        };
        let skin = Skin::new(&ir);
        if !json {
            println!(
                "{name}: stands {:.3}, legs {:.2}, arms {:.2}, seat {:.3}, back {:.3}, knee {:.3}, ankle {:.3}, ball {:.3}",
                body.stand(),
                body.leg_ratio(),
                body.arm_ratio(),
                body.seat,
                body.back,
                body.knee,
                body.ankle,
                body.ball,
            );
        }
        for clip in clips.iter().filter(|c| c.name.starts_with(only)) {
            let body = fitted(family(clip, &clips), &body, &skin);
            let report = check(clip, &name, &body, &skin, &solve::poses(clip, &body));
            if json {
                println!(
                    "{}",
                    serde_json::to_string(&report).map_err(|why| why.to_string())?
                );
                continue;
            }
            let range =
                |r: Option<[f32; 2]>| r.map_or("-".into(), |[a, b]| format!("{a:.1}..{b:.1}"));
            println!(
                "  {:24} slide {:4.1}  sole {:>11}  seat {:>11}  wall {:>11}  side {:>11}  knee {:>11}  touch {:4.1}  reach {:4.1}  seam {:.2}",
                report.clip,
                report.slide,
                range(Some(report.sole)),
                range(report.seat),
                range(report.wall),
                range(report.side),
                range(report.knee),
                report.touch,
                report.reach,
                report.seam,
            );
        }
    }
    Ok(())
}

fn export(path: &Path, folder: &Path, out: &Path, only: &str) -> Result<(), String> {
    let clips = clips(folder)?;
    let figure = figure(path)?;
    let ir = figure.model()?;
    let body = Body::new(&ir).ok_or("not a person's joints")?;
    if body.nodes[body.limbs(Side::L).thigh].place.x > 0.0 {
        return Err("the character looks backward: a .glb file looks along Z".into());
    }
    let skin = Skin::new(&ir);
    let solved: Vec<_> = (clips.iter().filter(|c| c.name.starts_with(only)))
        .map(|clip| {
            let body = fitted(family(clip, &clips), &body, &skin);
            let poses = solve::poses(clip, &body);
            (clip, solve::animation(clip, &body, &poses))
        })
        .collect();
    let bytes = figure.with_clips(&solved)?;
    std::fs::write(out, &bytes).map_err(|why| format!("{}: {why}", out.display()))?;
    println!("{} clips, {} KB", solved.len(), bytes.len() / 1024);
    Ok(())
}

fn rest(game: &str, names: Vec<String>) -> Result<(), String> {
    let mut bodies = Bodies::of(game);
    let mut all = serde_json::Map::new();
    for name in names {
        let Some(model) = bodies.get(&name)? else {
            eprintln!("{name}: not found");
            continue;
        };
        let nodes: Vec<_> = (model.nodes.iter())
            .map(|n| json!({"name": n.name, "parent": n.parent, "t": n.translation, "r": n.rotation, "world": n.world}))
            .collect();
        let meshes: Vec<_> = (model.meshes.iter())
            .map(|m| {
                let skin = m.skin.as_ref().map(|s| {
                    json!({"joints": s.joints, "vj": s.vertex_joints, "vw": s.vertex_weights, "inv": s.inverse_binds})
                });
                json!({"node": m.node, "positions": m.positions, "indices": m.indices, "skin": skin})
            })
            .collect();
        all.insert(
            name.to_ascii_lowercase(),
            json!({"supermodel": model.supermodel, "scale": model.animation_scale, "nodes": nodes, "meshes": meshes}),
        );
    }
    println!("{}", serde_json::Value::from(all));
    Ok(())
}
