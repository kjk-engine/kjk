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

pub mod bus;
pub mod fsio;
pub mod import;
pub mod issues;
pub mod library;
pub mod live;
pub mod paths;
pub mod query;
pub mod serve;
pub mod slug;
pub mod store;
pub mod text;

pub use bus::{At, ModCommand, Part, Place, Reply, Request, Service, Target};
pub use issues::{Issue, Severity};
pub use paths::Paths;

use serde::Serialize;

/// The stable code of a refused or failed request (plan section 9.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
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
    /// The request is incomplete or names something that does not fit.
    BadRequest,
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
            ErrorCode::BadRequest => "BAD_REQUEST",
            ErrorCode::Io => "IO",
        }
    }
}

/// A refused or failed request.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Error {
    #[serde(rename = "error_code")]
    pub code: ErrorCode,
    pub message: String,
    /// The next command to try, when one helps.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    /// The newest revision when the request was refused.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_rev: Option<u64>,
}

impl Error {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Error {
        Error {
            code,
            message: message.into(),
            hint: None,
            current_rev: None,
        }
    }

    /// This error with `rev` as the newest revision.
    pub fn at_rev(mut self, rev: Option<u64>) -> Error {
        self.current_rev = self.current_rev.or(rev);
        self
    }

    /// This error with `hint` as the next command to try.
    pub fn hint(mut self, hint: impl Into<String>) -> Error {
        self.hint = Some(hint.into());
        self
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
        write!(f, "{}: {}", self.code.as_str(), self.message)
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;
