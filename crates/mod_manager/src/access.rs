//! What an AI may change (plan sections 5.5, 9.3 and 9.5).
//!
//! The player picks one of three access modes, which `settings.json` keeps
//! as `mods.agents`. In `allow` mode an AI's change applies at once. In
//! `ask` mode it waits as a plan in `<kjk>/mods/pending/` until the player
//! approves it. In `off` mode an AI may only read. The `Pause AI` switch
//! (`mods.agents_paused`) refuses every AI change until the player turns it
//! off again.
//!
//! kjk cannot tell a person at the command line from an AI. So every call
//! through `kjk mod mcp` counts as an AI's, and a command-line call counts as
//! an AI's unless its actor is "You", "kjk Studio" or "Steam Workshop". These
//! limits prevent accidents. They are not a sandbox, because an AI that may
//! run any shell command can change files without kjk.

use serde::Serialize;
use serde_json::{Map, Value};

use crate::bus::ModCommand;
use crate::{Error, ErrorCode, Paths, Result, fsio, live, store};

/// Who sends a request.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Caller {
    /// The player: the launcher, or a command whose actor is "You".
    Person,
    /// kjk Studio or the Steam Workshop, which change mods for the player.
    Program,
    /// An AI: every MCP call, and every other actor at the command line.
    #[default]
    Ai,
}

/// The actor of the player's own changes.
pub const PERSON: &str = "You";

/// The actors of the programs that change mods for the player.
pub const PROGRAMS: [&str; 2] = ["kjk Studio", "Steam Workshop"];

impl Caller {
    /// Who sends a request with the actor `actor`.
    pub fn of_actor(actor: &str) -> Caller {
        if actor == PERSON {
            Caller::Person
        } else if PROGRAMS.contains(&actor) {
            Caller::Program
        } else {
            Caller::Ai
        }
    }
}

/// The access mode that the player chose for AIs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// An AI's change applies at once, and the launcher shows it.
    #[default]
    Allow,
    /// An AI's change waits as a plan for the player's approval.
    Ask,
    /// An AI may only read.
    Off,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Allow => "allow",
            Mode::Ask => "ask",
            Mode::Off => "off",
        }
    }

    /// The mode that `settings.json` names. A value that kjk does not know
    /// counts as `ask`, so that no AI change applies without the player.
    pub fn parse(text: &str) -> Mode {
        match text {
            "allow" => Mode::Allow,
            "off" => Mode::Off,
            _ => Mode::Ask,
        }
    }

    /// The sentence that the launcher shows under the mode.
    pub fn sentence(self) -> &'static str {
        match self {
            Mode::Allow => "Your AI changes mods and tells you.",
            Mode::Ask => "Your AI asks before changing mods.",
            Mode::Off => "Your AI reads mods only.",
        }
    }
}

/// The `settings.json` key of the access mode.
pub const MODE_KEY: &str = "mods.agents";
/// The `settings.json` key of the Pause AI switch, `"true"` or `"false"`.
pub const PAUSED_KEY: &str = "mods.agents_paused";

/// The player's choices for AIs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Access {
    pub mode: Mode,
    /// Whether the player paused AI changes.
    pub paused: bool,
}

impl Access {
    /// The choices in the settings `settings`.
    pub fn of_settings(settings: &Map<String, Value>) -> Access {
        let text = |key: &str| settings.get(key).and_then(Value::as_str);
        Access {
            mode: text(MODE_KEY).map_or(Mode::Allow, Mode::parse),
            paused: text(PAUSED_KEY) == Some("true"),
        }
    }

    /// The choices that `settings.json` has now.
    pub fn read(paths: &Paths) -> Result<Access> {
        Ok(Access::of_settings(&store::read_settings(paths)?))
    }

    /// Refuses a change by an AI while the player has turned AI access off
    /// or paused AI changes.
    pub fn allows_ai_changes(self) -> Result<()> {
        if self.mode == Mode::Off {
            return Err(Error::new(
                ErrorCode::AccessDisabled,
                "AI access is off, and only you can turn it on, in the launcher's Activity panel or with kjk mod access allow --actor You in a terminal.",
            )
            .hint("ask the player to turn AI access on, or only read with status, list and issues"));
        }
        if self.paused {
            return Err(Error::new(
                ErrorCode::AiPaused,
                "AI changes are paused, and only you can turn Pause AI off, in the launcher's Activity panel or with kjk mod access resume --actor You in a terminal.",
            )
            .hint("ask the player to turn Pause AI off, then send the change again"));
        }
        Ok(())
    }
}

/// The refusal of a command that only the player may run.
pub fn person_only(message: &str) -> Error {
    Error::new(ErrorCode::PersonOnly, message).hint("ask the player to do it")
}

/// The message of the refusal to delete a mod's files.
pub const ONLY_YOU_DELETE: &str = "Only you can delete a mod's files from the library, with Delete from disk in the launcher's Library or with kjk mod library delete --actor You in a terminal.";

/// The message of the refusal to change the access mode.
pub const ONLY_YOU_MODE: &str = "Only you can change the AI access mode, in the launcher's Activity panel or with kjk mod access allow, ask or off --actor You in a terminal.";

/// The message of the refusal to turn Pause AI off.
pub const ONLY_YOU_RESUME: &str = "Only you can turn Pause AI off, in the launcher's Activity panel or with kjk mod access resume --actor You in a terminal.";

/// The message of the refusal to approve or reject a plan.
pub const ONLY_YOU_DECIDE: &str = "Only you can approve or reject a plan, in the launcher's Mods tab or with kjk mod approve or kjk mod reject --actor You in a terminal.";

/// Refuses each command of `commands` that only a person may run, when
/// `caller` is no person. This rule applies in every access mode.
pub fn check_person_only(commands: &[ModCommand], caller: Caller) -> Result<()> {
    let deletes = commands
        .iter()
        .any(|cmd| matches!(cmd, ModCommand::LibraryDelete { .. }));
    if deletes && caller != Caller::Person {
        return Err(person_only(ONLY_YOU_DELETE));
    }
    Ok(())
}

/// A change to the player's choices for AIs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// Picks the access mode. Only the player may do it.
    Mode(Mode),
    /// Turns Pause AI on. Anyone may do it, an AI too.
    Pause,
    /// Turns Pause AI off. Only the player may do it.
    Resume,
}

impl Change {
    /// The change that a word names: `allow`, `ask`, `off`, `pause` or
    /// `resume`.
    pub fn parse(word: &str) -> Result<Change> {
        match word {
            "allow" => Ok(Change::Mode(Mode::Allow)),
            "ask" => Ok(Change::Mode(Mode::Ask)),
            "off" => Ok(Change::Mode(Mode::Off)),
            "pause" => Ok(Change::Pause),
            "resume" => Ok(Change::Resume),
            other => Err(Error::bad(format!(
                "{} is not allow, ask, off, pause or resume",
                crate::text::quote(other)
            ))),
        }
    }
}

/// Applies `change` for `caller` and answers the choices after it. These
/// choices are no revision of the mods, so `undo` never changes them. The
/// change rewrites `live.json`, so that the launcher shows it at once.
pub fn change(paths: &Paths, change: Change, caller: Caller) -> Result<Access> {
    if caller != Caller::Person {
        match change {
            Change::Mode(_) => return Err(person_only(ONLY_YOU_MODE)),
            Change::Resume => return Err(person_only(ONLY_YOU_RESUME)),
            Change::Pause => {}
        }
    }
    let _lock = fsio::Lock::acquire(&paths.lock())
        .map_err(|error| Error::io(paths.lock().display(), error))?;
    let mut settings = store::read_settings(paths)?;
    let (key, value) = match change {
        Change::Mode(mode) => (MODE_KEY, mode.as_str()),
        Change::Pause => (PAUSED_KEY, "true"),
        Change::Resume => (PAUSED_KEY, "false"),
    };
    settings.insert(key.into(), Value::String(value.into()));
    store::write_settings(paths, &settings)?;
    live::write(paths)?;
    Ok(Access::of_settings(&settings))
}
