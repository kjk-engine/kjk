//! The mod service of `docs/mod-manager-plan.md` (section 5.1).
//!
//! Every change to the player's mods goes through [`Service::apply`]. The
//! launcher, the command line and an AI reach it through `kjk mod` and
//! `kjk mod serve`, so they all run the same code. The crate uses no Bevy
//! and no egui.
//!
//! - [`paths`] names the files on disk (plan section 5.4).
//! - [`library`] keeps each mod's files once, under its content digest.
//! - [`store`] reads and writes profiles, `settings.json` and the history.
//! - [`bus`] applies [`ModCommand`]s, alone or as one batch.
//! - [`import`] inspects archives and folders before they are added.
//! - [`issues`] turns problems into issues with stable codes (section 8.2).
//! - [`query`] answers the questions that change nothing, such as `list`.
//! - [`text`] reads text commands, such as `move k1cp after k1r`.
//! - [`live`] writes `live.json`, and [`serve`] speaks the JSON lines protocol.
//! - [`access`] decides what an AI may change (plan section 9.5), and
//!   [`pending`] keeps the plans that wait for the player's approval.
//! - [`scan`] keeps the last check that used the game install, and
//!   [`explain`] lists the facts of one issue.
//! - [`mcp`] speaks the Model Context Protocol for AI apps (`kjk mod mcp`).
//! - [`untrusted`] wraps and cleans text that mod authors wrote.
//! - [`patch`] makes a small mod with the chosen values, for two mods that set
//!   the same fields.
//! - [`folders`] moves the library and keeps the original archives.
//! - [`export`] writes and reads `.kjkprofile` files.

pub mod access;
pub mod bus;
pub mod checker;
pub mod computer;
pub mod explain;
pub mod export;
pub mod folders;
pub mod fsio;
pub mod import;
pub mod issues;
pub mod library;
pub mod lines;
pub mod live;
pub mod making;
pub mod mcp;
pub mod patch;
pub mod paths;
pub mod pending;
pub mod pictures;
pub mod projects;
pub mod query;
pub mod readme;
pub mod scan;
pub mod serve;
pub mod setup;
pub mod slug;
pub mod store;
pub mod studio;
pub mod text;
pub mod trials;
pub mod untrusted;

pub use access::Caller;
pub use bus::{At, ModCommand, Part, Place, Reply, Request, Service, Target};
pub use computer::{Computer, Games};
pub use issues::{Issue, Severity};
pub use paths::Paths;

use serde::{Deserialize, Serialize};

/// The stable code of a refused or failed request (plan section 9.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ErrorCode {
    /// Another program changed the mods after the revision the request
    /// expected.
    RevConflict,
    /// The profile has its playthrough lock on.
    ProfileLocked,
    /// No mod of the profile or the library has the name.
    ModNotFound,
    /// No profile has the slug.
    ProfileNotFound,
    /// A profile with the slug already exists.
    ProfileExists,
    /// A path leaves the folder it must stay in.
    PathDenied,
    /// Only a person may run the command.
    PersonOnly,
    /// The archive or folder cannot be read or is not safe to unpack.
    ArchiveInvalid,
    /// The player turned AI access off, so an AI may only read.
    AccessDisabled,
    /// The player paused AI changes.
    AiPaused,
    /// The profile has no issue with the code and the mods.
    IssueNotFound,
    /// No plan waits under the ID.
    PlanNotFound,
    /// The request is incomplete or names something that does not fit.
    BadRequest,
    /// kjk cannot find the game that the request needs.
    GameNotFound,
    /// kjk finds no files in the library folder that profiles use, such as
    /// on a disk that is not connected.
    LibraryMissing,
    /// The files of the mod have a mistake, which `kjk mod check` names.
    ModInvalid,
    /// The game or a script failed in a trial of the mod.
    TrialFailed,
    /// The player's switch "AI access" in kjk Studio is off.
    StudioAiOff,
    /// kjk Studio is closed, or it closed before it answered.
    StudioClosed,
    /// Reading or writing a file failed.
    Io,
}

impl ErrorCode {
    /// The code as the JSON answers write it, such as `REV_CONFLICT`.
    pub fn as_str(self) -> &'static str {
        match self {
            ErrorCode::RevConflict => "REV_CONFLICT",
            ErrorCode::ProfileLocked => "PROFILE_LOCKED",
            ErrorCode::ModNotFound => "MOD_NOT_FOUND",
            ErrorCode::ProfileNotFound => "PROFILE_NOT_FOUND",
            ErrorCode::ProfileExists => "PROFILE_EXISTS",
            ErrorCode::PathDenied => "PATH_DENIED",
            ErrorCode::PersonOnly => "PERSON_ONLY",
            ErrorCode::ArchiveInvalid => "ARCHIVE_INVALID",
            ErrorCode::AccessDisabled => "ACCESS_DISABLED",
            ErrorCode::AiPaused => "AI_PAUSED",
            ErrorCode::IssueNotFound => "ISSUE_NOT_FOUND",
            ErrorCode::PlanNotFound => "PLAN_NOT_FOUND",
            ErrorCode::BadRequest => "BAD_REQUEST",
            ErrorCode::GameNotFound => "GAME_NOT_FOUND",
            ErrorCode::LibraryMissing => "LIBRARY_MISSING",
            ErrorCode::ModInvalid => "MOD_INVALID",
            ErrorCode::TrialFailed => "TRIAL_FAILED",
            ErrorCode::StudioAiOff => "STUDIO_AI_OFF",
            ErrorCode::StudioClosed => "STUDIO_CLOSED",
            ErrorCode::Io => "IO",
        }
    }
}

/// A refused or failed request.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Error {
    #[serde(rename = "error_code")]
    pub code: ErrorCode,
    /// The reason in kjk's own words.
    pub message: String,
    /// The part of the reason that quotes the files of a mod. An AI gets it in
    /// `untrusted_metadata` ([`ai_error_json`]), and everybody else gets it
    /// after `message` ([`Error::full`]).
    #[serde(skip)]
    pub quoted: Option<String>,
    /// The next command to try, when one helps.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    /// The hint in the words of the MCP tools, when `hint` names a command
    /// or a flag of the command line.
    #[serde(skip)]
    pub tool_hint: Option<String>,
    /// The newest revision when the request was refused.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_rev: Option<u64>,
}

impl Error {
    /// A refusal with `message`. The message can name a file or a mod that
    /// another person wrote, so it is cleaned of control characters and
    /// escape sequences ([`untrusted::clean`]).
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Error {
        Error {
            code,
            message: untrusted::clean(&message.into()),
            quoted: None,
            hint: None,
            tool_hint: None,
            current_rev: None,
        }
    }

    /// This error with `text`, which quotes the files of a mod, after its
    /// message.
    pub fn quoting(mut self, text: impl AsRef<str>) -> Error {
        self.quoted = Some(untrusted::clean(text.as_ref()));
        self
    }

    /// The whole reason: the message and what it quotes.
    pub fn full(&self) -> String {
        match &self.quoted {
            Some(quoted) => format!("{} {quoted}", self.message),
            None => self.message.clone(),
        }
    }

    /// This error with `rev` as the newest revision.
    pub fn at_rev(mut self, rev: Option<u64>) -> Error {
        self.current_rev = self.current_rev.or(rev);
        self
    }

    /// This error with `hint` as the next command to try.
    pub fn hint(mut self, hint: impl Into<String>) -> Error {
        self.hint = Some(untrusted::clean(&hint.into()));
        self.tool_hint = None;
        self
    }

    /// This error with the next step for two kinds of caller. `command` is
    /// for the command line. `call` is for an MCP client, which calls tools
    /// and has no flags ([`mcp::call_hint`]).
    pub fn hints(self, command: impl Into<String>, call: impl Into<String>) -> Error {
        let mut error = self.hint(command);
        error.tool_hint = Some(untrusted::clean(&call.into()));
        error
    }

    pub fn bad(message: impl Into<String>) -> Error {
        Error::new(ErrorCode::BadRequest, message)
    }

    /// An I/O failure while working on `what`.
    pub fn io(what: impl std::fmt::Display, error: impl std::fmt::Display) -> Error {
        Error::new(ErrorCode::Io, format!("{what}: {error}"))
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code.as_str(), self.full())
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

/// The JSON of a successful answer: an object with `"ok": true`, or
/// `{"ok": true, "items": [...]}` for a list.
pub fn ok_json(answer: serde_json::Value) -> serde_json::Value {
    match answer {
        serde_json::Value::Object(mut fields) => {
            fields.entry("ok").or_insert(serde_json::Value::Bool(true));
            serde_json::Value::Object(fields)
        }
        other => serde_json::json!({ "ok": true, "items": other }),
    }
}

/// The JSON of a refusal: `"ok": false`, `error_code`, `message`, `hint`
/// and `current_rev`.
pub fn error_json(error: &Error) -> serde_json::Value {
    let mut value = ai_error_json(error);
    if let serde_json::Value::Object(fields) = &mut value {
        fields.insert("message".into(), error.full().into());
        fields.remove(untrusted::KEY);
    }
    value
}

/// The JSON of a refusal for an AI. What the reason quotes from a mod is in
/// `untrusted_metadata.error`.
pub fn ai_error_json(error: &Error) -> serde_json::Value {
    let mut value = serde_json::to_value(error).unwrap_or(serde_json::Value::Null);
    if let serde_json::Value::Object(fields) = &mut value {
        fields.insert("ok".into(), serde_json::Value::Bool(false));
        if let Some(quoted) = &error.quoted {
            let quoted = untrusted::metadata([("error", quoted.as_str().into())]);
            fields.insert(untrusted::KEY.into(), quoted);
        }
    }
    value
}
