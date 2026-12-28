//! What the commands have in common with which a person or an AI makes a mod:
//! `new`, `check`, `preview`, `try`, `build` and `pack`. The command line and
//! the MCP server of `kjk mod mcp` use the same functions.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use mod_manager::access::{self, Access, Mode, PERSON};
use mod_manager::bus::{At, DEFAULT_ACTOR, UNNAMED_AI, bare_name};
use mod_manager::fsio::WriteFolder;
use mod_manager::mod_folder::{self, About, Repository};
use mod_manager::pending::FOLDER_STAYS;
use mod_manager::projects::{Project, read_manifest};
use mod_manager::{
    Caller, Error, ErrorCode, ModCommand, Reply, Request, Result, Service, Target, Words, library,
    own, store,
};
use record::{ModManifest, ModSource};
use serde::Serialize;
use serde_json::{Value, json};
use vfs::profile::{LayerKind, Profile, ProfileLayer};

use crate::cli_mod::{Among, OutputFormat};
use crate::mod_templates::{self, ModTemplate, NewMod, NewlyMade, TemplateKind};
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
    /// The name that the history of the mods has for a change.
    fn in_history(&self) -> &str {
        match self.actor.as_str() {
            "" => PERSON,
            actor => actor,
        }
    }

    /// Whether an AI works on a mod with a command: an AI that names itself,
    /// as the skill kjk-mods says, or an AI coding tool that names nobody.
    /// `in_ai_tool` says whether an AI coding tool runs the command, and
    /// `managed` whether the mod is in a folder of the mod manager. An AI
    /// coding tool that names nobody can work on any other folder.
    pub fn is_ai(&self, in_ai_tool: bool, managed: bool) -> bool {
        let works = match self.actor.as_str() {
            DEFAULT_ACTOR | UNNAMED_AI if in_ai_tool => managed,
            DEFAULT_ACTOR => false,
            _ => true,
        };
        self.caller == Caller::Ai && works
    }

    /// Whether the command is an AI's, wherever the mod is: an AI that names
    /// itself, or an AI coding tool that names nobody. `in_ai_tool` is as in
    /// [`Self::is_ai`].
    pub fn counts_as_ai(&self, in_ai_tool: bool) -> bool {
        self.caller == Caller::Ai && (in_ai_tool || self.actor != DEFAULT_ACTOR)
    }

    /// Whether an AI reads the answer. In an AI coding tool it does, whatever
    /// name the command has.
    pub fn reads_as_ai(&self, in_ai_tool: bool) -> bool {
        in_ai_tool || self.counts_as_ai(false)
    }

    /// Whether `kjk mod check` may build the Rust code of a mod whose module is
    /// not there. That runs the code of the mod on this computer. So kjk does
    /// it only for a person who types the command in a terminal, which `here`
    /// says ([`access::player_is_here`]), and only when `own` says that the mod
    /// is a person's own (`Paths::is_own`).
    pub fn may_build(&self, here: bool, own: bool) -> bool {
        let person = self.actor == DEFAULT_ACTOR || self.caller == Caller::Person;
        here && person && own
    }
}

/// The mod that `kjk mod new` makes.
#[derive(Clone, Debug)]
pub struct NewWish {
    /// The mod's ID, for a mod in My mods, or a folder.
    pub dir: PathBuf,
    pub template: ModTemplate,
    /// Which kind of mod the template makes.
    pub kind: Option<TemplateKind>,
    pub game: String,
    pub id: Option<String>,
    pub name: Option<String>,
    /// The name of the maker that other players see. An AI writes the name here
    /// that the player asked for, and never its own.
    pub author: Option<String>,
    /// Whether kjk starts a git repository in the folder.
    pub git: bool,
    /// Whether a mod in My mods gets into the active profile of its game, or
    /// into `profile`.
    pub add: bool,
    pub profile: Option<String>,
    /// The revision that the profile must have when kjk adds the mod to it.
    pub expect_rev: Option<u64>,
    /// Answers what the command would do, and leaves nothing of it.
    pub dry_run: bool,
}

/// The answer of `kjk mod new`.
#[derive(Debug, Serialize)]
pub struct NewAnswer {
    #[serde(flatten)]
    pub made: NewlyMade,
    /// The change of the profile, for a mod that kjk also added.
    pub added: Option<Reply>,
    /// Why kjk did not add the mod to a profile, or what happens to the mod's
    /// folder while the change of the profile waits for the player.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// What the maker should know about the new folder.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub dry_run: bool,
}

/// Makes a mod, and adds a mod in My mods to the end of the active profile.
/// When the profile cannot get it, for example because it is locked, nothing
/// is left of the mod.
pub fn new_mod(service: &Service, wish: &NewWish, who: &Who) -> Result<NewAnswer> {
    let paths = &service.paths;
    let mut dir = match bare_name(&wish.dir) {
        true => paths.projects.join(&wish.dir),
        false => std::path::absolute(&wish.dir).unwrap_or_else(|_| wish.dir.clone()),
    };
    if who.caller == Caller::Ai {
        Access::read(paths)?.allows_ai_changes()?;
        dir = service.check_ai_target(&dir)?;
        let own = |name: &String| name.trim().eq_ignore_ascii_case(who.actor.trim());
        if wish.author.as_ref().is_some_and(own) {
            return Err(Error::bad(
                "The author of a mod is the player, and this is the name of the AI.",
            )
            .hint("leave author out, or use the name that the player asks for"));
        }
    }
    let in_my_mods = Project::folder(paths, &dir).is_some();
    let was_there = dir.exists();
    let discovery = kjk_game::discover();
    let taken = |game, id: &str| Taken::read(&discovery, Some(paths), game, id);
    let made = mod_templates::make(
        &NewMod {
            dir: &dir,
            template: wish.template,
            kind: wish.kind,
            game: &wish.game,
            id: wish.id.as_deref(),
            name: wish.name.as_deref(),
            author: wish.author.as_deref(),
            git: wish.git,
        },
        &taken,
    )
    .map_err(Error::bad)?;
    let note = |why: &str| Some(why.to_string());
    let (added, note) = match (in_my_mods, wish.add) {
        (false, _) => (
            None,
            note("The mod is not in My mods, so kjk did not add it to a profile."),
        ),
        (_, false) => (None, None),
        _ if made.game == vfs::Game::JediAcademy.key() => (
            None,
            note(
                "The mod manager has no profiles for Jedi Academy, so kjk did not add the mod to a profile.",
            ),
        ),
        _ => match add(service, &dir, &made, wish, who) {
            Ok(reply) => {
                let waits = reply.pending.as_ref().map(|_| FOLDER_STAYS.to_string());
                (Some(reply), waits)
            }
            Err(error) if error.code == ErrorCode::ProfileNotFound && wish.profile.is_none() => {
                (None, Some(no_profile(&error.message)))
            }
            Err(error) => {
                mod_templates::clear(&dir, was_there);
                return Err(error);
            }
        },
    };
    if wish.dry_run {
        mod_templates::clear(&dir, was_there);
    }
    Ok(NewAnswer {
        hint: (!wish.dry_run).then(|| made.hint()),
        made,
        added,
        note,
        dry_run: wish.dry_run,
    })
}

/// The answer of `kjk mod init`.
#[derive(Debug, Serialize)]
pub struct InitAnswer {
    pub id: String,
    pub path: PathBuf,
    /// The names of the new files.
    pub added: Vec<String>,
    /// What kjk did about a git repository for the mod.
    pub git: Repository,
}

impl InitAnswer {
    pub fn said(&self) -> String {
        let added = match self.added.as_slice() {
            [] => format!("{} already has every file.", self.id),
            added => format!("Added {} to {}.", added.join(", "), self.path.display()),
        };
        format!("{added}\n{}", self.git.said())
    }
}

/// Adds the files to the mod `named` that every mod has and that are not there
/// ([`mod_manager::mod_folder::complete`]). `git` starts a git repository too.
/// kjk manages the mods in the library itself, so it adds nothing to them
/// ([`mod_manager::Paths::may_complete`]).
pub fn init_mod(service: &Service, named: &Path, git: bool, who: &Who) -> Result<InitAnswer> {
    let mut dir = mod_folder(service, named, who)?;
    if who.caller == Caller::Ai {
        Access::read(&service.paths)?.allows_ai_changes()?;
        dir = service.check_ai_target(&dir)?;
    }
    if !service.paths.may_complete(&dir) {
        return Err(Error::new(
            ErrorCode::PathDenied,
            own!(
                "{} is in a folder that kjk manages, so kjk does not change it.",
                dir.display()
            ),
        )
        .hint("name a mod in My mods, in the Downloads folder or in a folder of your own"));
    }
    let manifest = read_manifest(&dir)?;
    let about = About::of(&dir, &manifest);
    let done = mod_folder::complete(&write_folder(&dir)?, &about, git)?;
    Ok(InitAnswer {
        id: manifest.id,
        path: dir,
        added: done.added,
        git: done.repository,
    })
}

/// Why kjk did not add a new mod to a profile, in kjk's own words.
fn no_profile(why: &Words) -> String {
    match why.is_own() {
        true => format!("kjk did not add the mod to a profile, because {why}."),
        false => "kjk did not add the mod to a profile, because it did not find one.".to_string(),
    }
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
            own!("{} has no mod.toml, so it is not a kjk mod.", dir.display()),
        ));
    }
    Ok(dir)
}

/// The mod that `named` names ([`mod_folder`]), when it is a mod for KOTOR or
/// KOTOR II.
pub fn find_mod(service: &Service, named: &Path, who: &Who) -> Result<Found> {
    let dir = mod_folder(service, named, who)?;
    let manifest = read_manifest(&dir)?;
    if manifest.game == vfs::Game::JediAcademy {
        return Err(Error::bad(
            "This works only with mods for KOTOR and KOTOR II, and this mod is for Jedi Academy.",
        ));
    }
    Ok(Found { manifest, dir })
}

/// The report of `kjk mod check` about the mod in `dir`, as JSON. The check
/// runs no code of the mod. When the mod has Rust code and no module, the
/// report says how to build it.
pub fn check_report(service: &Service, dir: &Path) -> Value {
    let among = Among {
        paths: Some(&service.paths),
        may_build: &crate::cli_mod_wasm::never,
        rooms: true,
    };
    let discovery = kjk_game::discover();
    let (_, report) =
        crate::cli_mod::exec_check_among(dir, OutputFormat::Json, false, &discovery, &among);
    serde_json::from_str(&report).unwrap_or_else(|_| json!({ "status": "error", "error": report }))
}

/// The folder of the mod `named` that `kjk mod build` builds for an AI. The
/// build writes files into the folder, and it runs the Rust code of the mod.
/// So an AI may build only a mod in My mods, and not one that somebody else
/// made and that is in the library or the Downloads folder. While kjk asks the
/// player before an AI's change, only the player may build.
pub fn build_folder(service: &Service, named: &Path, who: &Who) -> Result<PathBuf> {
    let dir = mod_folder(service, named, who)?;
    if who.caller != Caller::Ai {
        return Ok(dir);
    }
    let Some(project) = Project::at(&service.paths, &dir)? else {
        return Err(Error::new(
            ErrorCode::PathDenied,
            own!(
                "An AI may build only a mod in My mods, and {} is elsewhere.",
                dir.display()
            ),
        )
        .hint("ask the player to build the mod"));
    };
    if Access::read(&service.paths)?.mode == Mode::Ask {
        return Err(access::person_only(own!(
            "A build runs the mod's code on this computer, and the player chose that an AI asks first. The player can run kjk mod build {} in a terminal, or choose Allow for AIs in the launcher.",
            project.manifest.id
        )));
    }
    Ok(project.folder)
}

/// The file that `kjk mod pack` writes for the mod in `dir`: `out`, or the
/// default. An AI may name only a new `.kjkmod` file, in a folder that it may
/// write to ([`Service::check_ai_target`]). An older package of the mod, with
/// the default name, is replaced.
pub fn package_file(
    service: &Service,
    dir: &Path,
    out: Option<&Path>,
    who: &Who,
) -> Result<PathBuf> {
    let manifest = read_manifest(dir)?;
    let default = crate::cli_mod_pkg::default_package(&manifest, dir).map_err(|why| {
        Error::new(
            ErrorCode::ModInvalid,
            "The version of the mod cannot be part of the name of a package.",
        )
        .quoting(why)
        .hint("correct the version in mod.toml, such as 1.0.0")
    })?;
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
        return Err(Error::bad(own!(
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
pub fn out_folder(service: &Service, out: &Path, who: &Who) -> Result<WriteFolder> {
    let mut folder = std::path::absolute(out).unwrap_or_else(|_| out.to_path_buf());
    if who.caller == Caller::Ai {
        Access::read(&service.paths)?.allows_ai_changes()?;
        folder = service.check_ai_target(&folder)?;
    }
    write_folder(&folder)
}

/// The folder `folder`, which kjk makes when it is not there.
pub(crate) fn write_folder(folder: &Path) -> Result<WriteFolder> {
    let made = WriteFolder::at(folder).and_then(|found| found.make().map(|()| found));
    made.map_err(|error| Error::io(folder.display(), error))
}

/// Copies the picture `from` into the folder `to` under the name `name`, and
/// answers its path there.
pub(crate) fn copy_picture(from: &Path, to: &WriteFolder, name: &str) -> Option<String> {
    let target = to.path().join(name);
    if from != target || !from.is_file() {
        to.write(name, &std::fs::read(from).ok()?).ok()?;
    }
    Some(target.to_string_lossy().into_owned())
}

/// Writes `value` to the file `path` as JSON.
pub(crate) fn write_json(path: &Path, value: &impl Serialize) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(value).map_err(|error| Error::bad(error.to_string()))?;
    std::fs::write(path, bytes).map_err(|error| Error::io(path.display(), error))
}

/// Writes the profile of a test game to `folder`: the game with the mod `found`
/// and the mods that it needs, or with the active profile and the mod when
/// `in_profile` is set. The other mods come from the active profile.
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
    let mut alone =
        crate::cli_mod::clean_profile(manifest.game, &manifest.id, &[(&manifest.id, dir)]);
    let active = || -> Result<Profile> {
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
        Ok(profile)
    };
    let itself = alone.layers.len() - 1;
    let profile = if in_profile {
        let mut profile = active()?;
        profile.layers.extend(alone.layers.drain(itself..));
        profile
    } else {
        if !manifest.requires_mods.is_empty() {
            let needed = needed_layers(active()?.layers, &manifest.requires_mods)?;
            alone.layers.splice(itself..itself, needed);
        }
        alone
    };
    let file = folder.join("profile.toml");
    std::fs::write(&file, profile.to_toml()).map_err(|error| Error::io(file.display(), error))?;
    Ok(file)
}

/// The ones of `layers` with the mods `wanted` and the mods that those need,
/// turned on and in the order of `layers`.
fn needed_layers(layers: Vec<ProfileLayer>, wanted: &[String]) -> Result<Vec<ProfileLayer>> {
    let mods: Vec<(String, Vec<String>)> = (layers.iter())
        .map(|layer| {
            let source = layer.path.as_deref().map(ModSource::open);
            match source.and_then(|source| source.ok()?.manifest().ok()) {
                Some(manifest) => (manifest.id, manifest.requires_mods),
                None => (layer.name.clone(), Vec::new()),
            }
        })
        .collect();
    let mut wanted = wanted.to_vec();
    let mut needed = BTreeSet::new();
    while let Some(id) = wanted.pop() {
        let same = |at: &usize| mods[*at].0.eq_ignore_ascii_case(&id);
        let Some(at) = (0..mods.len())
            .filter(same)
            .max_by_key(|at| layers[*at].enabled)
        else {
            return Err(Error::bad(
                "The mod needs another mod, and the active profile does not have it.",
            )
            .quoting(id)
            .hint("add the mod that is missing to the active profile, and try again"));
        };
        if needed.insert(at) {
            wanted.extend(mods[at].1.iter().cloned());
        }
    }
    let layers = layers.into_iter().enumerate();
    Ok(layers
        .filter(|(at, _)| needed.contains(at))
        .map(|(_, layer)| ProfileLayer {
            enabled: true,
            ..layer
        })
        .collect())
}

/// Adds the new mod in `dir` to the end of a profile, turned on.
fn add(
    service: &Service,
    dir: &Path,
    made: &NewlyMade,
    wish: &NewWish,
    who: &Who,
) -> Result<Reply> {
    let profile = wish.profile.clone();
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
        actor: Some(who.in_history().to_string()),
        expect_rev: wish.expect_rev,
        dry_run: wish.dry_run,
        caller: who.caller,
        session: who.session.clone(),
    };
    service.apply(&request, &mut |_| {})
}
