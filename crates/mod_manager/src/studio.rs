//! kjk Studio and `kjk mod mcp` (plan section 11.4).
//!
//! A running Studio has a pipe that only the player's own account can open
//! ([`pipe`]). It answers MCP's `tools/list` and `tools/call` there itself
//! ([`server`]), one JSON message per line, so its tools always fit its
//! version. `kjk mod mcp` finds the pipe and passes the tools whose names
//! begin with `studio_` through ([`relay`]). A second `kjk-studio <folder>`
//! uses the same pipe to hand its folder to the Studio that runs. Studio opens
//! the pipe before it loads anything, so two starts at the same time are one
//! Studio too.

pub mod client;
pub mod pipe;
pub(crate) mod relay;
pub mod server;

pub use relay::find_mod;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::{Value, json};

use crate::Paths;

/// The environment variable that turns on AI access as a Studio without a
/// window starts (`1`), or names a Studio with a link folder of its own (any
/// other name). A name does not turn AI access on.
pub const VAR: &str = "KJK_EDITOR_LINK";

/// The environment variable that names the program of kjk Studio.
pub const PROGRAM_VAR: &str = "KJK_STUDIO";

/// What every tool of Studio begins with.
pub const PREFIX: &str = "studio_";

/// The method with which a second `kjk-studio <folder>` hands its folder to
/// the Studio that runs. Without a folder, that Studio only shows its window.
/// The method is kjk's own and no part of MCP.
pub const OPEN: &str = "kjk/open";

/// The most letters that the name of a Studio has.
const NAME_LETTERS: usize = 32;

/// The name of the Studio in `value`, the value of [`VAR`].
pub fn instance(value: Option<&str>) -> Option<&str> {
    let letter = |b: u8| b.is_ascii_alphanumeric() || b == b'-' || b == b'_';
    value.filter(|name| {
        *name != "1" && (1..=NAME_LETTERS).contains(&name.len()) && name.bytes().all(letter)
    })
}

/// The link folder of the Studio with the name `instance`, inside `studio`,
/// Studio's folder in the kjk folder.
pub fn link_folder(studio: &Path, instance: Option<&str>) -> PathBuf {
    studio.join(match instance {
        Some(name) => format!("editor-link-{name}"),
        None => "editor-link".to_string(),
    })
}

/// The link folder of the Studio that this program works with.
pub(crate) fn link_folder_of(paths: &Paths) -> PathBuf {
    let value = std::env::var(VAR).ok();
    link_folder(&paths.root.join("studio"), instance(value.as_deref()))
}

/// Makes `program` a program on its own, which reads and writes nothing here
/// and stays open when this program ends.
pub fn on_its_own(program: &mut Command) -> &mut Command {
    program
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        program.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        program.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
    }
    program
}

/// The names of the tools that are always in the list, so that an AI app that
/// never reads the list again can reach Studio.
pub const ALWAYS: [&str; 3] = ["studio_status", "studio_open", "studio_run"];

/// One tool as `tools/list` shows it. `needed` are the names of the arguments
/// that a call cannot leave out.
pub fn tool(name: &str, text: &str, reads: bool, properties: Value, needed: &[&str]) -> Value {
    json!({
        "name": name,
        "description": text,
        "inputSchema": {
            "type": "object",
            "properties": properties,
            "required": needed,
            "additionalProperties": false,
        },
        "annotations": {
            "readOnlyHint": reads,
            "destructiveHint": false,
            "openWorldHint": false,
        },
    })
}

/// The tools of [`ALWAYS`]. Studio's own list and the list of `kjk mod mcp`
/// both have them from here.
pub fn always() -> Vec<Value> {
    vec![
        tool(
            ALWAYS[0],
            "Shows whether kjk Studio is open, and its project, level, selection, camera, unsaved changes and problems.",
            true,
            json!({}),
            &[],
        ),
        tool(
            ALWAYS[1],
            "Opens a mod from My mods in kjk Studio. It starts kjk Studio when it is closed, which opens a window on the player's screen. Use it only when the player asks for it. kjk Studio asks the player first when the open project has unsaved changes.",
            false,
            json!({ "mod": {
                "type": "string",
                "description": "The mod's ID or the name of its folder, as my_mods shows it.",
            } }),
            &["mod"],
        ),
        tool(
            ALWAYS[2],
            "Runs command lines in kjk Studio as one undo step, and answers each line. It stops at the first line that fails. The guide topic studio-commands lists every command.",
            false,
            json!({ "lines": {
                "type": "array",
                "items": { "type": "string" },
                "description": "The command lines, such as select MetalBox and move by 0 0 1.",
            } }),
            &["lines"],
        ),
    ]
}
