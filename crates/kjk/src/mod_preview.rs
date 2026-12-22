//! `kjk mod preview`: pictures of what a mod has, made without a window. The
//! drawing happens in a child process, so a file that crashes the renderer
//! ends as an error message and not as a crash of the caller.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use kjk_game::profile::LoadedProfile;
use kjk_game::viewer::LoadedScene;
use mod_manager::{Error, Result, Service, trials};
use record::ModManifest;
use serde::Serialize;
use vfs::{Discovery, Game};

use crate::child_run::ChildRun;
use crate::mod_checks::{self, Checked};
use crate::mod_making::{self, Found, Who};
use crate::mod_scene::{self, Job, Picture, Preview, Shown};

/// How long the drawing may take.
const LIMIT: Duration = Duration::from_secs(180);

/// The number of sides from which the pictures show a thing, when the caller
/// does not say.
pub const TURN: u32 = 4;

/// The most sides.
pub const MOST_TURNS: u32 = 16;

const JOB: &str = "job.json";
const ANSWER: &str = "preview.json";

/// What `kjk mod preview` shows.
#[derive(Clone, Debug, Default)]
pub struct PreviewWish {
    /// The mod: a folder, or the name or ID of a mod in My mods or in the
    /// library.
    pub dir: PathBuf,
    /// One item, character, model or texture. Without it the pictures show
    /// everything that the mod has.
    pub name: Option<String>,
    /// A texture of the game, to write as it is without the mod.
    pub stock: Option<String>,
    pub turn: u32,
    /// Whether the other mods of the active profile are there too.
    pub in_profile: bool,
    /// The folder for the pictures, or `None` for a folder that kjk empties
    /// by itself.
    pub out: Option<PathBuf>,
}

/// The answer of `kjk mod preview`.
#[derive(Debug, Serialize)]
pub struct PreviewAnswer {
    #[serde(rename = "mod")]
    pub id: String,
    pub game: &'static str,
    /// Every picture, in the order of `shown`.
    pub pictures: Vec<String>,
    pub shown: Vec<Shown>,
    /// The settings in the game's `.txi` file for the texture of `--stock`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub txi: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

impl PreviewAnswer {
    /// The answer as text.
    pub fn said(&self) -> String {
        let mut lines = Vec::new();
        for shown in &self.shown {
            lines.push(format!("{} ({})", shown.name, shown.kind));
            if let Some([x, y, z]) = shown.size {
                lines.push(format!("  size: {x:.3} x {y:.3} x {z:.3} m"));
            }
            for blade in &shown.blades {
                let [x, y, z] = blade.origin;
                let [along_x, along_y, along_z] = blade.direction;
                lines.push(format!(
                    "  blade: {:.2} m long, starts at {x:.3} {y:.3} {z:.3}, points along {along_x:.2} {along_y:.2} {along_z:.2}",
                    blade.length
                ));
            }
            for used in &shown.textures {
                lines.push(format!(
                    "  texture: {} ({})",
                    used.name,
                    match used.from.as_str() {
                        "mod" => "from the mod",
                        "game" => "from the game",
                        _ => "no file has it",
                    }
                ));
            }
            for picture in &shown.pictures {
                lines.push(format!("  {}: {}", picture.shows, picture.file));
            }
        }
        if let Some(txi) = &self.txi {
            lines.push("The settings in the game's .txi file for this texture:".into());
            lines.extend(txi.lines().map(|line| format!("  {line}")));
        }
        lines.extend(self.notes.iter().cloned());
        lines.join("\n")
    }
}

/// Draws a mod, and calls `waiting` several times a second while it does so.
pub fn preview(
    service: &Service,
    wish: &PreviewWish,
    who: &Who,
    waiting: &mut dyn FnMut(),
) -> Result<PreviewAnswer> {
    if !(1..=MOST_TURNS).contains(&wish.turn) {
        return Err(Error::bad(format!(
            "--turn must be from 1 to {MOST_TURNS}, because each thing gets one picture for each side."
        )));
    }
    let found = mod_making::find_mod(service, &wish.dir, who)?;
    let out = (wish.out.as_ref())
        .map(|out| mod_making::out_folder(service, out, who))
        .transpose()?;
    let folder = trials::new_folder(&service.paths, &found.manifest.id)?;
    if let Some(name) = &wish.stock {
        return stock(&found, name, &out.unwrap_or(folder));
    }
    let profile = mod_making::trial_profile(service, &found, wish.in_profile, &folder)?;
    let job = Job {
        mod_dir: found.dir.clone(),
        name: wish.name.clone(),
        turn: wish.turn,
    };
    write_json(&folder.join(JOB), &job)?;
    let ended = ChildRun {
        args: vec![
            "--profile".into(),
            profile.into(),
            "draw-preview".into(),
            folder.clone().into(),
        ],
        folder: &folder,
        home: &trials::home(&service.paths),
        limit: LIMIT,
    }
    .wait(waiting)
    .map_err(Error::bad)?;
    let made: std::result::Result<Preview, String> = std::fs::read(folder.join(ANSWER))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_else(|| {
            Err(ended
                .failure
                .clone()
                .unwrap_or_else(|| "The game drew nothing.".into()))
        });
    let made = made.map_err(Error::bad)?;
    let mut answer = PreviewAnswer {
        id: found.manifest.id.clone(),
        game: found.manifest.game.key(),
        pictures: Vec::new(),
        shown: made.shown,
        txi: None,
        notes: made.notes,
    };
    let drawn = ended.run_folder.unwrap_or_else(|| folder.clone());
    let to = out.unwrap_or_else(|| folder.clone());
    for picture in answer
        .shown
        .iter_mut()
        .flat_map(|shown| &mut shown.pictures)
    {
        // A flat picture is in the folder already.
        let from = [&drawn, &folder]
            .map(|folder| folder.join(&picture.file))
            .into_iter()
            .find(|path| path.is_file());
        let target = to.join(&picture.file);
        let copied =
            from.is_some_and(|from| from == target || std::fs::copy(from, &target).is_ok());
        if copied {
            picture.file = target.to_string_lossy().into_owned();
            answer.pictures.push(picture.file.clone());
        } else {
            picture.file.clear();
        }
    }
    for shown in &mut answer.shown {
        shown.pictures.retain(|picture| !picture.file.is_empty());
    }
    if answer.pictures.is_empty() {
        let why = (ended.failure)
            .or_else(|| (!answer.notes.is_empty()).then(|| answer.notes.join("\n")))
            .unwrap_or_else(|| {
                "The mod has no item, character, placeable, model or texture to draw. Use kjk mod try to see what the mod does in the game.".into()
            });
        return Err(Error::bad(why));
    }
    answer.notes.extend(ended.failure);
    Ok(answer)
}

/// Writes the game's own texture `name` to `folder`, as it is without any
/// mod.
fn stock(found: &Found, name: &str, folder: &Path) -> Result<PreviewAnswer> {
    let game = found.manifest.game;
    let name = name.trim().to_ascii_lowercase();
    let install = open(game, &crate::cli_mod::clean_profile(game, "stock", &[]))?;
    let resolver = install.base().map_err(Error::bad)?;
    let texture = mod_scene::read_texture(resolver, &name).map_err(Error::bad)?;
    let files = crate::texture_export::save_layers(&texture, &name, folder).map_err(Error::bad)?;
    let settings: Vec<String> = (texture.txi.settings.iter())
        .map(|(key, values)| format!("{key} {}", values.join(" ")))
        .collect();
    let pictures: Vec<String> = (files.iter())
        .map(|file| file.to_string_lossy().into_owned())
        .collect();
    Ok(PreviewAnswer {
        id: found.manifest.id.clone(),
        game: game.key(),
        shown: vec![Shown {
            name,
            kind: "texture".into(),
            pictures: (pictures.iter())
                .map(|file| Picture {
                    file: file.clone(),
                    shows: "the game's own picture".into(),
                })
                .collect(),
            ..Shown::default()
        }],
        pictures,
        txi: (!settings.is_empty()).then(|| settings.join("\n")),
        notes: Vec::new(),
    })
}

fn open(game: Game, profile: &vfs::profile::Profile) -> Result<Arc<kjk_game::installs::Install>> {
    LoadedProfile::from_profile(profile.clone(), None)
        .and_then(|loaded| {
            kjk_game::installs::open_with_profile(&kjk_game::discover(), game, &loaded, None)
        })
        .map_err(Error::bad)
}

fn write_json(path: &Path, value: &impl Serialize) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(value).map_err(|error| Error::bad(error.to_string()))?;
    std::fs::write(path, bytes).map_err(|error| Error::io(path.display(), error))
}

/// The child process: makes the scene of the job in `folder` with the mods of
/// `profile`, and writes the answer. It returns the scene and the script that
/// takes the pictures.
pub fn draw(
    folder: &Path,
    profile: &LoadedProfile,
) -> std::result::Result<(LoadedScene, String), String> {
    let made = read_job(folder).and_then(|job| {
        let discovery = kjk_game::discover();
        scene_of(&job, profile, &discovery, folder)
    });
    let answer = made.as_ref().map(|(.., preview)| preview);
    write_json(&folder.join(ANSWER), &answer).map_err(|error| error.message)?;
    made.map(|(scene, script, _)| (scene, script))
}

fn read_job(folder: &Path) -> std::result::Result<Job, String> {
    let job = std::fs::read(folder.join(JOB)).map_err(|error| error.to_string())?;
    serde_json::from_slice(&job).map_err(|error| error.to_string())
}

/// The scene of `job` in the game of `discovery` with the mods of `profile`,
/// the script that takes the pictures, and what they show. Flat pictures go
/// to `folder` at once.
pub fn scene_of(
    job: &Job,
    profile: &LoadedProfile,
    discovery: &Discovery,
    folder: &Path,
) -> std::result::Result<(LoadedScene, String, Preview), String> {
    let dir = job.mod_dir.as_path();
    let manifest = ModManifest::from_file(&dir.join("mod.toml"))?;
    let indices = mod_checks::assets_checked(&[(&manifest, dir)], &mut Vec::new())?;
    let patches = mod_checks::patches_of(&manifest, dir)?;
    let checked = Checked {
        manifest: &manifest,
        dir,
        index: indices[0].as_ref(),
        patches: &patches,
    };
    let install = kjk_game::installs::open_with_profile(discovery, manifest.game, profile, None)?;
    mod_scene::scene(job, &checked, install.base()?, folder)
}
