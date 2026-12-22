//! The commands with which a person or an AI makes a mod: `new`, `preview`
//! and `try`. The command line and the MCP server of `kjk mod mcp` use the
//! same functions.

use std::path::{Path, PathBuf};

use mod_manager::access::{Access, PERSON};
use mod_manager::bus::{At, DEFAULT_ACTOR, bare_name};
use mod_manager::{Caller, Error, ErrorCode, ModCommand, Reply, Request, Result, Service, Target};
use serde::Serialize;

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
        dir = service.check_ai_path(&dir)?;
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
