//! `kjk mod preview`: pictures of what a mod has, made without a window. The
//! drawing happens in a child process, so a file that crashes the renderer
//! ends as an error message and not as a crash of the caller.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use kjk_game::profile::LoadedProfile;
use kjk_game::viewer::LoadedScene;
use mod_manager::fsio::WriteFolder;
use mod_manager::{Error, ErrorCode, Result, Service, own, trials, untrusted};
use serde::{Serialize, Serializer};
use serde_json::{Value, json};
use vfs::{Discovery, Game};

use crate::child_run::ChildRun;
use crate::cli_mod_wasm;
use crate::mod_checks::Opened;
use crate::mod_making::{self, Found, Who};
use crate::mod_pictures;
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

/// The answer of `kjk mod preview`. In JSON, what the pictures show goes in
/// `untrusted_metadata`, because it has names from the mod.
#[derive(Debug)]
pub struct PreviewAnswer {
    pub id: String,
    pub game: &'static str,
    /// Every picture, in the order of `shown`.
    pub pictures: Vec<String>,
    pub shown: Vec<Shown>,
    /// The settings in the game's `.txi` file for the texture of `--stock`.
    pub txi: Option<String>,
    pub notes: Vec<String>,
}

impl Serialize for PreviewAnswer {
    fn serialize<S: Serializer>(&self, out: S) -> std::result::Result<S::Ok, S::Error> {
        let answer = json!({
            "mod": self.id,
            "game": self.game,
            "pictures": self.pictures,
            "shown": self.shown,
            "txi": self.txi,
            "notes": self.notes,
        });
        untrusted::clean_value(untrusted::moved(answer, &["shown"])).serialize(out)
    }
}

impl PreviewAnswer {
    /// The answer for an AI. The notes can quote the mod, so they are in
    /// `untrusted_metadata` too.
    pub fn for_ai(&self) -> Value {
        untrusted::moved(untrusted::json(self), &["notes"])
    }

    /// Every picture, with the thing in what it shows. The name of the thing
    /// is there only when it can be nothing but a name.
    pub fn named_pictures(&self) -> Vec<Picture> {
        let mut named = Vec::new();
        for (nth, one) in self.shown.iter().enumerate() {
            let general = format!("Thing {}", nth + 1);
            let thing = mod_scene::name_or(&one.name, &general);
            named.extend(one.pictures.iter().map(|picture| Picture {
                file: picture.file.clone(),
                shows: format!("{thing}, {}", picture.shows),
            }));
        }
        named
    }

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
        untrusted::clean_lines(&lines.join("\n"))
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
        return Err(Error::bad(own!(
            "--turn must be from 1 to {MOST_TURNS}, because each thing gets one picture for each side."
        )));
    }
    let found = mod_making::find_mod(service, &wish.dir, who)?;
    record::limits::check_files(&found.dir).map_err(|why| {
        Error::new(ErrorCode::ModInvalid, "kjk cannot draw the mod.").quoting(why)
    })?;
    let out = (wish.out.as_ref())
        .map(|out| mod_making::out_folder(service, out, who))
        .transpose()?;
    let folder = trials::new_folder(&service.paths, &found.manifest.id)?;
    if let Some(name) = &wish.stock {
        let to = out.as_ref().map_or(&*folder, WriteFolder::path);
        let id = &found.manifest.id;
        return stock(&kjk_game::discover(), id, found.manifest.game, name, to);
    }
    let profile = mod_making::trial_profile(service, &found, wish.in_profile, &folder)?;
    let job = Job {
        mod_dir: found.dir.clone(),
        name: wish.name.clone(),
        turn: wish.turn,
    };
    mod_making::write_json(&folder.join(JOB), &job)?;
    let ended = ChildRun {
        args: vec![
            "--profile".into(),
            profile.into(),
            "draw-preview".into(),
            folder.to_path_buf().into(),
        ],
        folder: &folder,
        home: &trials::home(&service.paths),
        settings: trials::home(&service.paths).join("settings.json"),
        limit: Some(LIMIT),
    }
    .wait(waiting)
    .map_err(Error::bad)?;
    let not_drawn = || Error::bad("kjk could not draw the mod.");
    let made: Option<std::result::Result<Preview, String>> = std::fs::read(folder.join(ANSWER))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok());
    let made = match (made, &ended.failure) {
        (Some(made), _) => made.map_err(|why| not_drawn().quoting(why))?,
        (None, Some(failure)) => return Err(Error::bad(failure.clone())),
        (None, None) => return Err(not_drawn()),
    };
    let mut answer = PreviewAnswer {
        id: found.manifest.id.clone(),
        game: found.manifest.game.key(),
        pictures: Vec::new(),
        shown: made.shown,
        txi: None,
        notes: made.notes,
    };
    answer.notes.extend(module_notes(&found));
    let drawn = ended.run_folder.unwrap_or_else(|| folder.to_path_buf());
    let to = out.map_or_else(|| mod_making::write_folder(&folder), Ok)?;
    for picture in answer
        .shown
        .iter_mut()
        .flat_map(|shown| &mut shown.pictures)
    {
        // A flat picture is in the folder already.
        let from = [&*drawn, &*folder]
            .map(|folder| folder.join(&picture.file))
            .into_iter()
            .find(|path| path.is_file());
        let copied = from.and_then(|from| mod_making::copy_picture(&from, &to, &picture.file));
        answer.pictures.extend(copied.clone());
        picture.file = copied.unwrap_or_else(String::new);
    }
    for shown in &mut answer.shown {
        shown.pictures.retain(|picture| !picture.file.is_empty());
    }
    if answer.pictures.is_empty() {
        return Err(match (ended.failure, answer.notes.is_empty()) {
            (Some(failure), _) => Error::bad(failure),
            (None, false) => not_drawn().quoting(answer.notes.join(" ")),
            (None, true) => Error::bad(
                "The mod has no item, character, placeable, model or texture to draw. Use kjk mod try to see what the mod does in the game.",
            ),
        });
    }
    answer.notes.extend(ended.failure);
    // A picture of one thing can be a thing of the game.
    let first = answer.shown.first().filter(|_| wish.name.is_none());
    let picture = first.and_then(|shown| for_card(shown, wish.turn));
    mod_pictures::keep_cover(service, &found, picture);
    Ok(answer)
}

/// What is wrong with the modules of the mod `found`, whose code a preview
/// does not run.
fn module_notes(found: &Found) -> Vec<String> {
    cli_mod_wasm::ready(&found.manifest, &found.dir).unwrap_or_else(|missing| vec![missing])
}

/// The picture of `shown` for the mod's card in the launcher, when kjk drew
/// it from `turn` sides. It shows the side blades of a hilt from their side.
fn for_card(shown: &Shown, turn: u32) -> Option<&String> {
    let directions: Vec<[f32; 3]> = shown.blades.iter().map(|blade| blade.direction).collect();
    let turns = mod_scene::broadside(&directions) / 360.0 * turn as f32;
    let picture = shown.pictures.get(turns.round() as usize);
    picture.map(|picture| &picture.file)
}

/// What `--stock` says for a mod of KOTOR when it cannot look in KOTOR II.
const NO_MENUS: &str = "KOTOR's menus show the pictures of KOTOR II. KOTOR II is not installed on this computer, so kjk could not look for the texture there.";

/// Writes the texture `name` of the games in `discovery` to `folder`, as it is
/// without any mod, for the mod `id` of the game `game`. The menus of KOTOR
/// show the pictures of KOTOR II, so a mod of KOTOR gets the picture of KOTOR
/// II when KOTOR has none with that name.
pub fn stock(
    discovery: &Discovery,
    id: &str,
    game: Game,
    name: &str,
    folder: &Path,
) -> Result<PreviewAnswer> {
    let name = name.trim().to_ascii_lowercase();
    let read = |game: Game| {
        let install = open(discovery, game)?;
        let resolver = install.base().map_err(Error::bad)?;
        mod_scene::read_texture(resolver, &name).map_err(Error::bad)
    };
    let menus = (game == Game::Kotor1).then_some(Game::Kotor2);
    let no_menus = menus.is_some_and(|menus| discovery.get(menus).is_none());
    let (texture, shows) = match (read(game), menus.filter(|_| !no_menus)) {
        (Ok(texture), _) => (texture, "the game's own picture"),
        (Err(_), Some(menus)) => (
            read(menus)?,
            "the picture of KOTOR II, which the menus of KOTOR show",
        ),
        (Err(error), None) if no_menus => {
            let message = error.message.clone().then(" ").then(NO_MENUS);
            return Err(Error { message, ..error });
        }
        (Err(error), None) => return Err(error),
    };
    let files = crate::texture_export::save_layers(&texture, &name, folder).map_err(Error::bad)?;
    let settings: Vec<String> = (texture.txi.settings.iter())
        .map(|(key, values)| format!("{key} {}", values.join(" ")))
        .collect();
    let pictures: Vec<String> = (files.iter())
        .map(|file| file.to_string_lossy().into_owned())
        .collect();
    Ok(PreviewAnswer {
        id: id.to_string(),
        game: game.key(),
        shown: vec![Shown {
            name,
            kind: "texture".into(),
            pictures: (pictures.iter())
                .map(|file| Picture {
                    file: file.clone(),
                    shows: shows.into(),
                })
                .collect(),
            ..Shown::default()
        }],
        pictures,
        txi: (!settings.is_empty()).then(|| settings.join("\n")),
        notes: Vec::new(),
    })
}

/// The game `game` of `discovery` without any mod.
fn open(discovery: &Discovery, game: Game) -> Result<Arc<kjk_game::installs::Install>> {
    let stock = crate::cli_mod::clean_profile(game, "stock", &[]);
    LoadedProfile::from_profile(stock, None)
        .and_then(|loaded| kjk_game::installs::open_with_profile(discovery, game, &loaded, None))
        .map_err(Error::bad)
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
    mod_making::write_json(&folder.join(ANSWER), &answer).map_err(|error| error.full())?;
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
    let opened = Opened::open(&job.mod_dir, profile, discovery)?;
    mod_scene::scene(job, &opened.checked(), opened.install.base()?, folder)
}
