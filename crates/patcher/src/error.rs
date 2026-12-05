use std::fmt;
use std::io;
use std::path::PathBuf;

use fmt_odyssey::{FormatError, ResType};
use vfs::Game;

/// Errors returned while discovering, parsing, executing, caching, or comparing
/// TSLPatcher mods.
#[derive(Debug)]
pub enum PatchError {
    MissingPatchData(PathBuf),
    InvalidNamespaces(String),
    NamespaceSelectionRequired {
        available: Vec<String>,
    },
    UnknownNamespace(String),
    MissingChangesIni(PathBuf),
    IniSyntax {
        line: usize,
        detail: String,
    },
    InvalidPath(String),
    InvalidDirectiveValue {
        key: String,
        value: String,
    },
    GameMismatch {
        expected: Game,
        actual: Game,
    },
    MissingRequiredFile {
        path: String,
        message: Option<String>,
    },
    TlkIndexOutOfBounds {
        index: usize,
        len: usize,
    },
    TlkWrite(String),
    UndefinedToken(String),
    Unknown2daColumn {
        table: String,
        column: String,
    },
    Duplicate2daColumn {
        table: String,
        column: String,
    },
    RowOutOfBounds {
        table: String,
        index: usize,
        len: usize,
    },
    RowNotFound {
        table: String,
        selector: String,
    },
    ResRefTooLong(String),
    MissingModFile(String),
    MissingResource {
        resref: String,
        restype: ResType,
    },
    MissingArchive(String),
    MissingGffPath {
        file: String,
        path: String,
    },
    InvalidGffField {
        file: String,
        detail: String,
    },
    Format {
        context: String,
        source: FormatError,
    },
    ArchiveWrite {
        archive: String,
        detail: String,
    },
    ScriptCompile {
        script: String,
        detail: String,
    },
    HackOutOfBounds {
        file: String,
        offset: usize,
        len: usize,
        file_len: usize,
    },
    Io {
        context: String,
        source: io::Error,
    },
}

impl fmt::Display for PatchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PatchError::MissingPatchData(path) => {
                write!(
                    f,
                    "no tslpatchdata or changes.ini/namespaces.ini in {}",
                    path.display()
                )
            }
            PatchError::InvalidNamespaces(detail) => {
                write!(f, "invalid namespaces.ini: {detail}")
            }
            PatchError::NamespaceSelectionRequired { available } => {
                write!(
                    f,
                    "multiple install namespaces available ({}); explicit selection required",
                    available.join(", ")
                )
            }
            PatchError::UnknownNamespace(name) => {
                write!(f, "unknown install namespace: {name:?}")
            }
            PatchError::MissingChangesIni(path) => {
                write!(f, "missing patch configuration file: {}", path.display())
            }
            PatchError::IniSyntax { line, detail } => {
                write!(f, "INI syntax error at line {line}: {detail}")
            }
            PatchError::InvalidPath(path) => {
                write!(f, "invalid relative path: {path:?}")
            }
            PatchError::InvalidDirectiveValue { key, value } => {
                write!(f, "invalid directive value for {key:?}: {value:?}")
            }
            PatchError::GameMismatch { expected, actual } => {
                write!(
                    f,
                    "game mismatch: mod requires {} ({:?}), install is {} ({:?})",
                    expected.key(),
                    expected,
                    actual.key(),
                    actual
                )
            }
            PatchError::MissingRequiredFile { path, message } => match message {
                Some(msg) => write!(f, "missing required file {path:?}: {msg}"),
                None => write!(f, "missing required file {path:?}"),
            },
            PatchError::TlkIndexOutOfBounds { index, len } => {
                write!(f, "TLK index {index} out of bounds (len {len})")
            }
            PatchError::TlkWrite(detail) => {
                write!(f, "failed writing dialog.tlk: {detail}")
            }
            PatchError::UndefinedToken(token) => {
                write!(f, "undefined patch token: {token:?}")
            }
            PatchError::Unknown2daColumn { table, column } => {
                write!(f, "2DA {table:?} has no column {column:?}")
            }
            PatchError::Duplicate2daColumn { table, column } => {
                write!(f, "2DA {table:?} already has column {column:?}")
            }
            PatchError::RowOutOfBounds { table, index, len } => {
                write!(f, "2DA {table:?} row {index} out of bounds (len {len})")
            }
            PatchError::RowNotFound { table, selector } => {
                write!(f, "2DA {table:?} row not found for {selector}")
            }
            PatchError::ResRefTooLong(name) => {
                write!(
                    f,
                    "resref exceeds 16 ASCII bytes, is empty, or contains NUL/non-ASCII: {name:?}"
                )
            }
            PatchError::MissingModFile(path) => {
                write!(f, "missing mod source file: {path:?}")
            }
            PatchError::MissingResource { resref, restype } => {
                write!(f, "missing base resource {resref}.{restype}")
            }
            PatchError::MissingArchive(path) => {
                write!(f, "missing archive {path:?}")
            }
            PatchError::MissingGffPath { file, path } => {
                write!(f, "missing GFF path {path:?} in {file:?}")
            }
            PatchError::InvalidGffField { file, detail } => {
                write!(f, "invalid GFF field in {file:?}: {detail}")
            }
            PatchError::Format { context, source } => {
                write!(f, "{context}: {source}")
            }
            PatchError::ArchiveWrite { archive, detail } => {
                write!(f, "failed writing archive {archive:?}: {detail}")
            }
            PatchError::ScriptCompile { script, detail } => {
                write!(f, "failed compiling {script:?}: {detail}")
            }
            PatchError::HackOutOfBounds {
                file,
                offset,
                len,
                file_len,
            } => write!(
                f,
                "HACKList write out of bounds in {file:?}: {offset:#x}+{len} > {file_len}"
            ),
            PatchError::Io { context, source } => {
                write!(f, "{context}: {source}")
            }
        }
    }
}

impl std::error::Error for PatchError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            PatchError::Format { source, .. } => Some(source),
            PatchError::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}
