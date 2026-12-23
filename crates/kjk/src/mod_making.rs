//! What the commands have in common with which a person or an AI makes a mod:
//! `new`, `check`, `preview`, `try`, `build` and `pack`. The command line and
//! the MCP server of `kjk mod mcp` use the same functions.

use std::path::{Path, PathBuf};

use mod_manager::access::{Access, PERSON};
use mod_manager::bus::{At, DEFAULT_ACTOR, bare_name};
use mod_manager::projects::Project;
use mod_manager::{
    Caller, Error, ErrorCode, ModCommand, Reply, Request, Result, Service, Target, library, store,
};
use record::ModManifest;
use serde::Serialize;
use serde_json::{Value, json};
use vfs::profile::{LayerKind, Profile};

use crate::cli_mod::OutputFormat;
use crate::mod_templates::{self, ModTemplate, NewMod, NewlyMade};
use crate::model_numbers::Taken;

/// Who runs a command.
#[derive(Clone, Debug)]
pub struct Who {
    pub actor: String,
    pub caller: Caller,
    /// The session that an AI's changes belong to.
    pub session: Option<String>,
}

impl Who {
    /// The name for `authors` in the `mod.toml` of a new mod.
    fn author(&self) -> &str {
        match self.actor.as_str() {
            DEFAULT_ACTOR if self.caller == Caller::Ai => "An AI",
            "" => PERSON,
            actor => actor,
        }
    }
}

/// The mod that `kjk mod new` makes.
#[derive(Clone, Debug)]
pub struct NewWish {
    /// The mod's ID, for a mod in My mods, or a folder.
    pub dir: PathBuf,
    pub template: ModTemplate,
    pub game: String,
    pub id: Option<String>,
    pub name: Option<String>,
    /// Whether a mod in My mods gets into the active profile of its game, or
    /// into `profile`.
    pub add: bool,
    pub profile: Option<String>,
}

/// The answer of `kjk mod new`.
#[derive(Debug, Serialize)]
pub struct NewAnswer {
    #[serde(flatten)]
    pub made: NewlyMade,
    /// The change of the profile, for a mod that kjk also added.
    pub added: Option<Reply>,
    /// Why kjk did not add the mod to a profile.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// Makes a mod, and adds a mod in My mods to the end of the active profile.
/// When the profile cannot get it, for example because it is locked, nothing
/// is left of the mod.
pub fn new_mod(service: &Service, wish: &NewWish, who: &Who) -> Result<NewAnswer> {
    let paths = &service.paths;
    let in_my_mods = bare_name(&wish.dir);
    let mut dir = match in_my_mods {
        true => paths.projects.join(&wish.dir),
        false => std::path::absolute(&wish.dir).unwrap_or_else(|_| wish.dir.clone()),
    };
    if who.caller == Caller::Ai {
        Access::read(paths)?.allows_ai_changes()?;
        dir = service.check_ai_target(&dir)?;
    }
    let was_there = dir.exists();
    let discovery = kjk_game::discover();
    let taken = |game, id: &str| Taken::read(&discovery, Some(paths), game, id);
    let made = mod_templates::make(
        &NewMod {
            dir: &dir,
            template: wish.template,
            game: &wish.game,
            id: wish.id.as_deref(),
            name: wish.name.as_deref(),
            author: who.author(),
            in_my_mods,
        },
        &taken,
    )
    .map_err(Error::bad)?;
    let note = |why: &str| Some(why.to_string());
    let (added, note) = match (in_my_mods, wish.add) {
        (false, _) => (
            None,
            note("The mod is not in My mods, so kjk added it to no profile."),
        ),
        (_, false) => (None, None),
        _ if made.game == vfs::Game::JediAcademy.key() => (
            None,
            note(
                "The mod manager has no profiles for Jedi Academy, so kjk added the mod to no profile.",
            ),
        ),
        _ => match add(service, &dir, &made, wish.profile.clone(), who) {
            Ok(reply) => (Some(reply), None),
            Err(error) if error.code == ErrorCode::ProfileNotFound && wish.profile.is_none() => (
                None,
                Some(format!(
                    "kjk added the mod to no profile: {}.",
                    error.message
                )),
            ),
            Err(error) => {
                remove(&dir, was_there);
                return Err(error);
            }
        },
    };
    Ok(NewAnswer { made, added, note })
}

/// A mod that a command shows or starts.
pub struct Found {
    pub manifest: ModManifest,
    pub dir: PathBuf,
}

/// The folder of the mod that `named` names: a folder, or the name or ID of a
/// mod in My mods or in the library. An AI may name only a folder that it may
/// read ([`Service::check_ai_path`]).
pub fn mod_folder(service: &Service, named: &Path, who: &Who) -> Result<PathBuf> {
    let paths = &service.paths;
    let ai = who.caller == Caller::Ai;
    let is_path = !bare_name(named) || (!ai && named.exists());
    let dir = if is_path {
        let dir = std::path::absolute(named).unwrap_or_else(|_| named.to_path_buf());
        if ai {
            service.check_ai_path(&dir)?
        } else {
            dir
        }
    } else {
        let name = named.to_string_lossy();
        match Project::find(paths, &name)? {
            Some(project) => project.folder,
            None => library::find(paths, &name)?.content(paths),
        }
    };
    if !dir.join("mod.toml").is_file() {
        return Err(Error::new(
            ErrorCode::ModNotFound,
            format!("{} has no mod.toml, so it is no mod.", dir.display()),
        ));
    }
    Ok(dir)
}

/// The mod that `named` names ([`mod_folder`]), when it is a mod for KOTOR or
/// KOTOR II.
pub fn find_mod(service: &Service, named: &Path, who: &Who) -> Result<Found> {
    let dir = mod_folder(service, named, who)?;
    let manifest = ModManifest::from_file(&dir.join("mod.toml")).map_err(Error::bad)?;
    if manifest.game == vfs::Game::JediAcademy {
        return Err(Error::bad(
            "This works only with mods for KOTOR and KOTOR II, and this mod is for Jedi Academy.",
        ));
    }
    Ok(Found { manifest, dir })
}

/// The report of `kjk mod check` about the mod in `dir`, as JSON.
pub fn check_report(service: &Service, dir: &Path) -> Value {
    let (_, report) = crate::cli_mod::exec_check_among(
        dir,
        OutputFormat::Json,
        false,
        &kjk_game::discover(),
        Some(&service.paths),
    );
    serde_json::from_str(&report).unwrap_or_else(|_| json!({ "status": "error", "error": report }))
}

/// The folder of the mod `named` that `kjk mod build` builds for an AI. The
/// build writes files into the folder, and it runs the Rust code of the mod.
/// So an AI may build only a mod in My mods, and not one that somebody else
/// made and that is in the library or the Downloads folder.
pub fn build_folder(service: &Service, named: &Path, who: &Who) -> Result<PathBuf> {
    let dir = mod_folder(service, named, who)?;
    if who.caller == Caller::Ai && Project::at(&service.paths, &dir)?.is_none() {
        return Err(Error::new(
            ErrorCode::PathDenied,
            format!(
                "An AI may build only a mod in My mods, and {} is elsewhere.",
                dir.display()
            ),
        )
        .hint("ask the player to build the mod"));
    }
    Ok(dir)
}

/// The file that `kjk mod pack` writes for the mod in `dir`: `out`, or the
/// default. An AI may name only a new `.kjkmod` file, in a folder that it may
/// write to ([`Service::check_ai_target`]).
pub fn package_file(
    service: &Service,
    dir: &Path,
    out: Option<&Path>,
    who: &Who,
) -> Result<PathBuf> {
    let manifest = ModManifest::from_file(&dir.join("mod.toml")).map_err(Error::bad)?;
    let default = crate::cli_mod_pkg::default_package(&manifest, dir);
    let file = out.map_or_else(|| default.clone(), Path::to_path_buf);
    if who.caller != Caller::Ai {
        return Ok(file);
    }
    let file = std::path::absolute(&file).unwrap_or(file);
    if file.extension().is_none_or(|ending| ending != "kjkmod") {
        return Err(Error::bad("The name of a package must end in .kjkmod."));
    }
    let file = service.check_ai_target(&file)?;
    // The default name has the mod's ID and version, so a file with it is an
    // older package of the same mod.
    if file.exists() && file.file_name() != default.file_name() {
        return Err(Error::bad(format!(
            "There already is a file {}, and kjk does not replace it for an AI.",
            file.display()
        ))
        .hint("choose another name"));
    }
    Ok(file)
}

/// The folder `out` for the files that a command writes, which it makes. An
/// AI needs the permission to change mods, and may name only a folder that it
/// may write to ([`Service::check_ai_target`]).
pub fn out_folder(service: &Service, out: &Path, who: &Who) -> Result<PathBuf> {
    let mut folder = std::path::absolute(out).unwrap_or_else(|_| out.to_path_buf());
    if who.caller == Caller::Ai {
        Access::read(&service.paths)?.allows_ai_changes()?;
        folder = service.check_ai_target(&folder)?;
    }
    std::fs::create_dir_all(&folder).map_err(|error| Error::io(folder.display(), error))?;
    Ok(folder)
}

/// Writes `value` to the file `path` as JSON.
pub(crate) fn write_json(path: &Path, value: &impl Serialize) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(value).map_err(|error| Error::bad(error.to_string()))?;
    std::fs::write(path, bytes).map_err(|error| Error::io(path.display(), error))
}

/// Writes the profile of a test game to `folder`: the game with only the mod
/// `found`, or with the active profile and the mod when `in_profile` is set.
pub fn trial_profile(
    service: &Service,
    found: &Found,
    in_profile: bool,
    folder: &Path,
) -> Result<PathBuf> {
    let Found { manifest, dir } = found;
    let own = |path: &Option<PathBuf>, base: &Path| {
        let there = path.as_ref().map(|path| base.join(path));
        there.and_then(|path| std::fs::canonicalize(path).ok()) == std::fs::canonicalize(dir).ok()
    };
    let alone = crate::cli_mod::clean_profile(manifest.game, &manifest.id, &[(&manifest.id, dir)]);
    let profile = if in_profile {
        let slug = service.resolve(&Target {
            game: Some(manifest.game.key().to_string()),
            profile: None,
        })?;
        let base = service.paths.profiles();
        let mut profile: Profile = store::read_profile(&service.paths, &slug)?;
        // The mod itself comes from its folder, and not from another version
        // of it in the profile.
        profile.layers.retain(|layer| {
            layer.kind != LayerKind::ModFolder
                || (layer.name != manifest.id && !own(&layer.path, &base))
        });
        for path in (profile.layers.iter_mut().map(|layer| &mut layer.path))
            .chain([&mut profile.rules_override])
            .flatten()
        {
            *path = base.join(&path);
        }
        profile
            .layers
            .extend((alone.layers.into_iter()).filter(|layer| layer.kind == LayerKind::ModFolder));
        profile
    } else if !manifest.requires_mods.is_empty() {
        return Err(Error::bad(
            "The mod needs other mods. Add them and the mod to your profile, and use --in-profile.",
        ));
    } else {
        alone
    };
    let file = folder.join("profile.toml");
    std::fs::write(&file, profile.to_toml()).map_err(|error| Error::io(file.display(), error))?;
    Ok(file)
}

/// Adds the new mod in `dir` to the end of a profile, turned on.
fn add(
    service: &Service,
    dir: &Path,
    made: &NewlyMade,
    profile: Option<String>,
    who: &Who,
) -> Result<Reply> {
    let request = Request {
        commands: vec![ModCommand::Add {
            path: dir.to_path_buf(),
            option: None,
            off: false,
            at: At::End,
        }],
        target: Target {
            game: profile.is_none().then(|| made.game.to_string()),
            profile,
        },
        actor: Some(who.actor.clone()),
        expect_rev: None,
        dry_run: false,
        caller: who.caller,
        session: who.session.clone(),
    };
    service.apply(&request, &mut |_| {})
}

/// Removes the files of a new mod from `dir`. A folder that was there before
/// stays, empty as it was.
fn remove(dir: &Path, was_there: bool) {
    let _ = std::fs::remove_dir_all(dir);
    if was_there {
        let _ = std::fs::create_dir(dir);
    }
}
