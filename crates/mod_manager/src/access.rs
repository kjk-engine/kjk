//! What an AI may change (plan sections 5.5, 9.3 and 9.5).
//!
//! The player picks one of three access modes, which `settings.json` keeps
//! as `mods.agents`. In `allow` mode an AI's change applies at once. In
//! `ask` mode it waits as a plan in `<kjk>/mods/pending/` until the player
//! approves it. In `off` mode an AI may only read: it may ask about mods, and
//! it may check one. It may not change a profile, and it may not make, draw,
//! try, build or pack a mod. The `Pause AI` switch (`mods.agents_paused`)
//! refuses the same things until the player turns it off again.
//!
//! kjk cannot tell a person at the command line from an AI. So every call
//! through `kjk mod mcp` counts as an AI's, and a command-line call counts as
//! an AI's unless its actor is "You", "kjk Studio" or "Steam Workshop". AI
//! coding tools set an environment variable in the commands that they run
//! ([`AI_TOOL_VARS`]), but kjk does not know the variable of every tool. So a
//! command counts as the player's own only when no such variable is set and
//! when a person types and reads it in a terminal ([`player_is_here`]).
//! Elsewhere kjk refuses the actor "You" for the actions that only the player
//! may take, and for any change to a locked profile, unlocking included. The
//! launcher has no terminal, and it says in its session of `kjk mod serve`
//! that it is the launcher. These limits prevent accidents.
//! They are not a sandbox, because an AI that may run any shell command can
//! change files without kjk.

use serde::Serialize;
use serde_json::{Map, Value};

use crate::bus::ModCommand;
use crate::{Error, ErrorCode, Paths, Result, Words, live, own, store};

/// Who sends a request.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Caller {
    /// The player: the launcher, or a command whose actor is "You".
    Person,
    /// A command whose actor is "You", run by an AI coding tool or without a
    /// terminal ([`player_is_here`]). It counts as the player's, except for
    /// the actions that only the player may take ([`only_person`]).
    PersonInAiTool,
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

    /// Who sends a request with the actor `actor`, when `here` says whether
    /// the player types and reads the command ([`player_is_here`]).
    pub fn of_actor_in(actor: &str, here: bool) -> Caller {
        match Caller::of_actor(actor) {
            Caller::Person if !here => Caller::PersonInAiTool,
            caller => caller,
        }
    }

    /// Whether kjk treats the caller as the player for ordinary changes,
    /// such as a change to a locked profile.
    pub fn is_person(self) -> bool {
        matches!(self, Caller::Person | Caller::PersonInAiTool)
    }
}

/// The environment variables that AI coding tools set in the commands that
/// they run, each with its value. `None` stands for any value that is not
/// empty. Claude Code sets `CLAUDECODE`, Codex CLI sets `CODEX_THREAD_ID`,
/// Gemini CLI sets `GEMINI_CLI`, and Cursor's agent sets `CURSOR_AGENT`.
/// docs/mod-manager-m2-progress.md names the source of each one.
pub const AI_TOOL_VARS: [(&str, Option<&str>); 4] = [
    ("CLAUDECODE", Some("1")),
    ("CODEX_THREAD_ID", None),
    ("GEMINI_CLI", Some("1")),
    ("CURSOR_AGENT", None),
];

/// Whether an AI coding tool runs this command, by the variables of
/// [`AI_TOOL_VARS`]. `var` reads one environment variable.
pub fn in_ai_tool(var: impl Fn(&str) -> Option<String>) -> bool {
    AI_TOOL_VARS.iter().any(|(name, wanted)| {
        var(name).is_some_and(|value| match wanted {
            Some(wanted) => value == *wanted,
            None => !value.is_empty(),
        })
    })
}

/// Whether the player types this command and reads its answer: `terminals`
/// says whether standard input and standard output are both a terminal, and
/// `var` reads one environment variable. An AI tool that kjk does not know
/// reads the answer through a pipe.
pub fn player_is_here(terminals: bool, var: impl Fn(&str) -> Option<String>) -> bool {
    terminals && !in_ai_tool(var)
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
    /// An AI may only read and check mods.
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
            Mode::Off => "Your AI only reads and checks mods.",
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

    /// Refuses the work of an AI that is more than reading, while the player
    /// has turned AI access off or paused AI changes.
    pub fn allows_ai_changes(self) -> Result<()> {
        if self.mode == Mode::Off {
            return Err(Error::new(
                ErrorCode::AccessDisabled,
                "AI access is off, and only you can turn it on, in the launcher's Activity panel or Settings → AI, or with kjk mod access allow --actor You in a terminal.",
            )
            .hint("ask the player to turn AI access on. Until then an AI may read, for example with status, list, issues and guide, and check a mod"));
        }
        if self.paused {
            return Err(Error::new(
                ErrorCode::AiPaused,
                "AI changes are paused, and only you can turn Pause AI off, in the launcher's Activity panel or Settings → AI, or with kjk mod access resume --actor You in a terminal.",
            )
            .hint("ask the player to turn Pause AI off, then send the change again"));
        }
        Ok(())
    }
}

/// The refusal of a command that only the player may run.
pub fn person_only(message: impl Into<Words>) -> Error {
    Error::new(ErrorCode::PersonOnly, message).hint("ask the player to do it")
}

/// The message of the refusal of the actor "You" for an action that only
/// the player may take, when somebody else than the player runs the command.
pub const IN_AI_TOOL: &str = "kjk refuses the actor You for this action when an AI coding tool or another program runs the command, so use the launcher or type the command in a terminal of your own.";

/// Refuses an action that only the player may take, unless `caller` is the
/// player at the launcher or at a terminal. `message` says where the player
/// takes the action.
pub fn only_person(caller: Caller, message: &'static str) -> Result<()> {
    match caller {
        Caller::Person => Ok(()),
        Caller::PersonInAiTool => Err(in_ai_tool_refusal()),
        Caller::Program | Caller::Ai => Err(person_only(message)),
    }
}

/// The refusal of the actor "You" when somebody else than the player runs the
/// command.
pub fn in_ai_tool_refusal() -> Error {
    Error::new(ErrorCode::PersonOnly, IN_AI_TOOL).hint(
        "ask the player to do it in the launcher or in a terminal that no AI coding tool started",
    )
}

/// The message of the refusal to delete a mod's files.
pub const ONLY_YOU_DELETE: &str = "Only you can delete a mod's files from the library, with Delete from disk in the launcher's Library or with kjk mod library delete --actor You in a terminal.";

/// The message of the refusal to change the access mode.
pub const ONLY_YOU_MODE: &str = "Only you can change the AI access mode, in the launcher's Activity panel or Settings → AI, or with kjk mod access allow, ask or off --actor You in a terminal.";

/// The message of the refusal to turn Pause AI off.
pub const ONLY_YOU_RESUME: &str = "Only you can turn Pause AI off, in the launcher's Activity panel or Settings → AI, or with kjk mod access resume --actor You in a terminal.";

/// The message of the refusal to approve or reject a plan.
pub const ONLY_YOU_DECIDE: &str = "Only you can approve or reject a plan, on the launcher's Mods page or with kjk mod approve or kjk mod reject --actor You in a terminal.";

/// Refuses each command of `commands` that only the player may run, when
/// `caller` is not the player. This rule applies in every access mode.
pub fn check_person_only(commands: &[ModCommand], caller: Caller) -> Result<()> {
    let deletes = commands
        .iter()
        .any(|cmd| matches!(cmd, ModCommand::LibraryDelete { .. }));
    if deletes {
        only_person(caller, ONLY_YOU_DELETE)?;
    }
    Ok(())
}

/// A change to the player's choices for AIs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// Picks the access mode. Only the player may do it.
    Mode(Mode),
    /// Turns Pause AI on. Anyone may do it. An AI may not do it while AI
    /// access is off, because the pause would stop nothing more.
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
            other => Err(Error::bad(own!(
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
    match change {
        Change::Mode(_) => only_person(caller, ONLY_YOU_MODE)?,
        Change::Resume => only_person(caller, ONLY_YOU_RESUME)?,
        Change::Pause => {}
    }
    let _lock = store::lock(paths)?;
    let mut settings = store::read_settings(paths)?;
    let off = Access::of_settings(&settings).mode == Mode::Off;
    if change == Change::Pause && caller == Caller::Ai && off {
        return Err(Error::new(
            ErrorCode::AccessDisabled,
            "AI access is off, so an AI already changes nothing, and Pause AI would stop nothing more.",
        )
        .hint("nothing more is needed to stop AI changes"));
    }
    let (key, value) = match change {
        Change::Mode(mode) => (MODE_KEY, mode.as_str()),
        Change::Pause => (PAUSED_KEY, "true"),
        Change::Resume => (PAUSED_KEY, "false"),
    };
    settings.insert(key.into(), Value::String(value.into()));
    store::write_settings(paths, &settings)?;
    live::write_locked(paths)?;
    Ok(Access::of_settings(&settings))
}
