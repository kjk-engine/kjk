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
//! - [`words`] knows which sentences are in kjk's own words.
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
pub mod mod_folder;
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
pub mod words;

pub use access::Caller;
pub use bus::{At, ModCommand, Part, Place, Reply, Request, Service, Target};
pub use computer::{Computer, Games};
pub use issues::{Issue, Severity};
pub use paths::Paths;
pub use words::Words;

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
    /// `kjk mod check` stopped before it looked at every file of the mod.
    ModNotChecked,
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
            ErrorCode::ModNotChecked => "MOD_NOT_CHECKED",
            ErrorCode::TrialFailed => "TRIAL_FAILED",
            ErrorCode::StudioAiOff => "STUDIO_AI_OFF",
            ErrorCode::StudioClosed => "STUDIO_CLOSED",
            ErrorCode::Io => "IO",
        }
    }

    /// What went wrong, for an AI that finds the exact reason in
    /// `untrusted_metadata.error` ([`ai_error_json`]).
    pub fn said(self) -> &'static str {
        match self {
            ErrorCode::RevConflict => "The mods changed in the meantime.",
            ErrorCode::ProfileLocked => "The profile is locked for a playthrough.",
            ErrorCode::ModNotFound => "kjk does not find the mod.",
            ErrorCode::ProfileNotFound => "kjk does not find the profile.",
            ErrorCode::ProfileExists => "There is a profile with that name already.",
            ErrorCode::PathDenied => "kjk does not use that path.",
            ErrorCode::PersonOnly => "Only the player may do this.",
            ErrorCode::ArchiveInvalid => "kjk cannot use the files of this mod.",
            ErrorCode::AccessDisabled => "The player turned AI access off.",
            ErrorCode::AiPaused => "The player paused AI changes.",
            ErrorCode::IssueNotFound => "kjk does not find the issue.",
            ErrorCode::PlanNotFound => "kjk does not find the plan.",
            ErrorCode::BadRequest => "kjk cannot do what the request asks.",
            ErrorCode::GameNotFound => "kjk does not find the game.",
            ErrorCode::LibraryMissing => "kjk finds no files in the library folder.",
            ErrorCode::ModInvalid => "The files of the mod have a mistake.",
            ErrorCode::ModNotChecked => "kjk did not check the whole mod.",
            ErrorCode::TrialFailed => "The game or a script failed in the trial.",
            ErrorCode::StudioAiOff => "AI access is off in kjk Studio.",
            ErrorCode::StudioClosed => "kjk cannot reach kjk Studio.",
            ErrorCode::Io => "kjk could not read or write a file.",
        }
    }
}

/// A refused or failed request.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Error {
    #[serde(rename = "error_code")]
    pub code: ErrorCode,
    /// The reason. An AI gets it only when it is in kjk's own words
    /// ([`ai_error_json`]).
    pub message: Words,
    /// The part of the reason that quotes the files of a mod. An AI gets it in
    /// `untrusted_metadata` ([`ai_error_json`]), and everybody else gets it
    /// after `message` ([`Error::full`]).
    #[serde(skip)]
    pub quoted: Option<String>,
    /// The next command to try, when one helps.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<Words>,
    /// The hint in the words of the MCP tools, when `hint` names a command
    /// or a flag of the command line.
    #[serde(skip)]
    pub tool_hint: Option<Words>,
    /// The newest revision when the request was refused.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_rev: Option<u64>,
}

impl Error {
    /// A refusal with `message`. The message can name a file or a mod that
    /// another person wrote, so it is cleaned of control characters and
    /// escape sequences ([`untrusted::clean`]). A sentence with values is
    /// kjk's own only when [`own!`] made it.
    pub fn new(code: ErrorCode, message: impl Into<Words>) -> Error {
        Error {
            code,
            message: message.into().cleaned(),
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
            None => self.message.to_string(),
        }
    }

    /// This error with `rev` as the newest revision.
    pub fn at_rev(mut self, rev: Option<u64>) -> Error {
        self.current_rev = self.current_rev.or(rev);
        self
    }

    /// This error with `hint` as the next command to try.
    pub fn hint(mut self, hint: impl Into<Words>) -> Error {
        self.hint = Some(hint.into().cleaned());
        self.tool_hint = None;
        self
    }

    /// This error with the next step for two kinds of caller. `command` is
    /// for the command line. `call` is for an MCP client, which calls tools
    /// and has no flags ([`mcp::call_hint`]).
    pub fn hints(self, command: impl Into<Words>, call: impl Into<Words>) -> Error {
        let mut error = self.hint(command);
        error.tool_hint = Some(call.into().cleaned());
        error
    }

    pub fn bad(message: impl Into<Words>) -> Error {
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
    let mut value = untrusted::json(error);
    if let serde_json::Value::Object(fields) = &mut value {
        fields.insert("ok".into(), false.into());
        fields.insert("message".into(), error.full().into());
    }
    value
}

/// Where the exact reason of a refusal is, when it is not in kjk's own words.
const REASON_BELOW: &str = "The exact reason is in untrusted_metadata.error, because it can quote text that other people wrote.";

/// The JSON of a refusal for an AI. `message` and `hint` are in kjk's own
/// words. What the reason quotes from a mod is in `untrusted_metadata.error`.
/// A reason or a hint that is not in kjk's own words is there as a whole
/// ([`Words`]).
pub fn ai_error_json(error: &Error) -> serde_json::Value {
    let mut value = error_json(error);
    let serde_json::Value::Object(fields) = &mut value else {
        return value;
    };
    let mut quoted = Vec::new();
    if error.message.is_own() {
        fields.insert("message".into(), error.message.to_string().into());
        quoted.extend(error.quoted.clone().map(|text| ("error", text.into())));
    } else {
        let general = format!("{} {REASON_BELOW}", error.code.said());
        fields.insert("message".into(), general.into());
        quoted.push(("error", error.full().into()));
    }
    if error.hint.as_ref().is_some_and(|hint| !hint.is_own()) {
        quoted.extend(fields.remove("hint").map(|hint| ("hint", hint)));
    }
    if !quoted.is_empty() {
        fields.insert(untrusted::KEY.into(), untrusted::metadata(quoted));
    }
    value
}
