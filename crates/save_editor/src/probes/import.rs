//! The import's command line (`kjk-save-editor --import`): what it reads
//! from its arguments, and a save that does not read, refused with nothing
//! written.

use std::ffi::OsString;
use std::path::PathBuf;

use super::locate::scratch;
use crate::model::import::{self, Command, Options};

fn args(words: &[&str]) -> Vec<OsString> {
    words.iter().map(OsString::from).collect()
}

/// The window without options, the usage with `--help` (with or without
/// an import), an import with every option, and a wrong line refused.
pub fn command_line() -> Result<String, String> {
    let full = Options {
        save: PathBuf::from("000002 - Game1"),
        saves: Some(PathBuf::from("scratch")),
        check: true,
        report: Some(PathBuf::from("report.txt")),
    };
    let cases: [(&[&str], Result<Command, ()>); 8] = [
        (&[], Ok(Command::Window)),
        (&["--help"], Ok(Command::Help)),
        (&["--import", "save.zip", "-h"], Ok(Command::Help)),
        (
            &["--import", "save.zip"],
            Ok(Command::Import(Options {
                save: PathBuf::from("save.zip"),
                ..Options::default()
            })),
        ),
        (
            &[
                "--check",
                "--report",
                "report.txt",
                "--import",
                "000002 - Game1",
                "--saves",
                "scratch",
            ],
            Ok(Command::Import(full)),
        ),
        (&["--import"], Err(())),
        (&["--check"], Err(())),
        (&["--import", "a", "--frobnicate"], Err(())),
    ];
    for (words, wanted) in &cases {
        let got = import::parse(&args(words));
        // A refusal is wanted as any refusal, whatever it says.
        if got.as_ref().ok() != wanted.as_ref().ok() {
            return Err(format!("{words:?} read as {got:?}"));
        }
    }
    Ok(format!("{} command lines read as meant", cases.len()))
}

/// A save that does not read is refused, saying so, and nothing is written
/// into the saves folder named.
pub fn unread_refused() -> Result<String, String> {
    let root = scratch("import-unread");
    let options = Options {
        save: root.join("no such save"),
        saves: Some(root.join("saves")),
        ..Options::default()
    };
    let outcome = import::run(&options, &vfs::discover(|_| None), None);
    let written = root.join("saves").exists();
    let _ = std::fs::remove_dir_all(&root);
    if outcome.succeeded || written || !outcome.text.contains("could not be read") {
        return Err(format!("{outcome:?}; saves folder made: {written}"));
    }
    Ok(outcome.text.trim().to_string())
}
