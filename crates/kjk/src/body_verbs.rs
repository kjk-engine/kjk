//! `kjk anim retarget` and `kjk anim audit --bodies`: their arguments. The
//! work itself is in crates that only the program depends on
//! (`motion_audit`, `anim_retarget`), so that a change there does not build
//! this library again. The program names it with `install`.

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::OnceLock;

#[derive(clap::Args)]
pub struct RetargetArgs {
    /// `.glb` and `.bvh` files with clips made for Unreal's mannequin,
    /// Mixamo's or Unity's skeleton, or motion capture. Every clip of a file
    /// is used, unless `--clip` names one
    pub files: Vec<PathBuf>,
    /// A list of clips instead, one on each line, with tabs between the
    /// columns: the new name, the file, the clip in the file (or `-`), the
    /// kind of move, what the hands hold, words (`in_place`, `1.5-3.2`), and
    /// a file with the skeleton at rest. The files lie next to the list
    #[arg(long, conflicts_with_all = ["files", "clip", "name", "part", "rest", "holds", "in_place"])]
    pub list: Option<PathBuf>,
    /// The mod folder to write the new model into. KOTOR bodies read the
    /// clips from it as their supermodel
    #[arg(long)]
    pub out: PathBuf,
    /// Only this clip of the file
    #[arg(long)]
    pub clip: Option<String>,
    /// The clip's new name, for one clip. A clip takes the place of the
    /// KOTOR clip with the same name
    #[arg(long)]
    pub name: Option<String>,
    /// Only this part of the clip, in seconds, for example `1.5-3.2`
    #[arg(long)]
    pub part: Option<String>,
    /// A file that has the skeleton at rest. A clip without a character
    /// needs it
    #[arg(long)]
    pub rest: Option<PathBuf>,
    /// What the hands hold: `baton`, `single`, `staff`, `dual`, `pistol`,
    /// `pistols`, `rifle` or `heavy`. The fingers close as in KOTOR's own
    /// stance with it
    #[arg(long, default_value = "nothing")]
    pub holds: String,
    /// Leave out the travel over the floor, as KOTOR's walk and run do. The
    /// speed is printed
    #[arg(long)]
    pub in_place: bool,
    /// Whose clips they become: `woman` or `man`
    #[arg(long, default_value = "woman")]
    pub body: String,
    /// The new model's name, else `kjk_moves_f` or `kjk_moves_m`
    #[arg(long)]
    pub model: Option<String>,
    /// A body that is to play the clips, for example `p_bastilaba`. Its copy
    /// in `--out` gets the new model as its supermodel, and the new model
    /// gets the body's old one, so that every other clip still works
    #[arg(long)]
    pub wearer: Option<String>,
    /// A mod folder that has the wearer
    #[arg(long = "mod")]
    pub mods: Vec<PathBuf>,
}

/// The words of `kjk anim audit` that belong to `--bodies`.
#[derive(clap::Args)]
pub struct BodiesArgs {
    /// Measure every clip of both KOTOR games and of Jedi Academy on the new
    /// female and male bodies instead, from this mod folder and without the
    /// game's window: feet, hands, fingers, weapons, joints, skin and
    /// clothes. Writes `bodies.json`, `bodies.md` and `exceptions.md`. `--only`
    /// takes words of clip names here
    #[arg(long, value_name = "MOD", conflicts_with_all = ["ja", "clips", "from_frames", "quick"])]
    pub bodies: Vec<PathBuf>,
    /// Only clips of these games: `k1`, `tsl`, `ja`
    #[arg(long, value_delimiter = ',', requires = "bodies")]
    pub games: Vec<String>,
    /// Also the clips of the actors in the cutscenes
    #[arg(long, requires = "bodies")]
    pub scenes: bool,
    /// Also the clips of a list (see `kjk anim retarget --help`)
    #[arg(long, requires = "bodies")]
    pub modern: Option<PathBuf>,
    /// Without the corrections that fit a clip to the new bodies
    #[arg(long, requires = "bodies")]
    pub raw: bool,
}

/// What to measure on the new bodies.
pub struct Bodies<'a> {
    pub args: &'a BodiesArgs,
    pub only: Vec<String>,
    pub jobs: Option<usize>,
    pub out: PathBuf,
    /// The `bodies.json` of an earlier run.
    pub against: Option<PathBuf>,
}

/// The program's tools for the new bodies.
pub struct Tools {
    pub retarget: fn(&RetargetArgs) -> Result<(), String>,
    /// Whether every clip keeps its limits.
    pub audit: fn(&Bodies) -> Result<bool, String>,
}

static TOOLS: OnceLock<&'static Tools> = OnceLock::new();

/// Names the program's tools. Called once, before `run`.
pub fn install(tools: &'static Tools) {
    let _ = TOOLS.set(tools);
}

fn tools() -> Result<&'static Tools, String> {
    TOOLS
        .get()
        .copied()
        .ok_or_else(|| "this program was built without the tools for bodies".into())
}

pub(crate) fn retarget(args: &RetargetArgs) -> ExitCode {
    ended(
        "anim retarget",
        tools().and_then(|t| (t.retarget)(args)).map(|()| true),
    )
}

pub(crate) fn audit(bodies: &Bodies) -> ExitCode {
    ended("anim audit", tools().and_then(|t| (t.audit)(bodies)))
}

fn ended(verb: &str, result: Result<bool, String>) -> ExitCode {
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("{verb}: {error}");
            ExitCode::FAILURE
        }
    }
}
