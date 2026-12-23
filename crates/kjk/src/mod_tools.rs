//! The tools of `kjk mod mcp` with which an AI makes a mod. Each one does the
//! same as the `kjk mod` command of the same name.

use std::path::PathBuf;

use clap::ValueEnum as _;
use mod_manager::making::{Call, Image, Made, Maker, Making};
use mod_manager::{Caller, Error, Result, Service, untrusted};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::cli_mod::OutputFormat;
use crate::cli_mod_pkg::{self, PackCompression};
use crate::mod_making::{self, NewWish, Who};
use crate::mod_pictures;
use crate::mod_preview::{self, PreviewWish};
use crate::mod_scene::Picture;
use crate::mod_templates::ModTemplate;
use crate::mod_trial::TrialWish;
use crate::mod_try::{self, TryWish, Window};

/// The parts of the report of `kjk mod check` that quote the mod.
const CHECK_TEXT: [&str; 6] = [
    "name",
    "error",
    "warnings",
    "skipped_checks",
    "rule_files",
    "record_files",
];

/// The parts of the reports of `kjk mod build` and `kjk mod pack` that quote
/// the mod.
const BUILD_TEXT: [&str; 4] = ["converted", "modules", "left_out", "warnings"];

/// The program's side of the tools.
pub struct Tools;

#[derive(Deserialize)]
struct NewArgs {
    id: PathBuf,
    template: String,
    game: String,
    name: Option<String>,
    profile: Option<String>,
    #[serde(default)]
    no_add: bool,
}

#[derive(Deserialize)]
struct PreviewArgs {
    #[serde(rename = "mod")]
    dir: PathBuf,
    name: Option<String>,
    stock: Option<String>,
    turn: Option<u32>,
    #[serde(default)]
    in_profile: bool,
}

#[derive(Deserialize)]
struct TryArgs {
    #[serde(rename = "mod")]
    dir: PathBuf,
    #[serde(flatten)]
    trial: TrialWish,
    #[serde(default)]
    in_profile: bool,
    #[serde(default)]
    window: bool,
}

/// The arguments of `check`, `build` and `pack`.
#[derive(Deserialize)]
struct FolderArgs {
    #[serde(rename = "mod")]
    dir: PathBuf,
    out: Option<PathBuf>,
}

/// The arguments of `call`, whose names and types the server checked.
fn read<T: DeserializeOwned>(call: &Call) -> Result<T> {
    serde_json::from_value(Value::Object(call.args.clone())).map_err(|error| {
        Error::bad(format!(
            "kjk cannot read the arguments of the tool: {error}."
        ))
    })
}

impl Maker for Tools {
    fn make(&self, service: &Service, call: &Call) -> Result<Made> {
        let who = Who {
            actor: call.actor.to_string(),
            caller: Caller::Ai,
            session: Some(call.session.to_string()),
        };
        let answer = match call.making {
            Making::New => {
                let args: NewArgs = read(call)?;
                let wish = NewWish {
                    dir: args.id,
                    template: ModTemplate::from_str(&args.template, false).map_err(Error::bad)?,
                    game: args.game,
                    id: None,
                    name: args.name,
                    add: !args.no_add,
                    profile: args.profile,
                };
                untrusted::json(&mod_making::new_mod(service, &wish, &who)?)
            }
            Making::Check => {
                let args: FolderArgs = read(call)?;
                let dir = mod_making::mod_folder(service, &args.dir, &who)?;
                untrusted::moved(mod_making::check_report(service, &dir), &CHECK_TEXT)
            }
            Making::Preview => {
                let args: PreviewArgs = read(call)?;
                let wish = PreviewWish {
                    dir: args.dir,
                    name: args.name,
                    stock: args.stock,
                    turn: args.turn.unwrap_or(mod_preview::TURN),
                    in_profile: args.in_profile,
                    out: None,
                };
                let answer = mod_preview::preview(service, &wish, &who, &mut || {})?;
                return with_pictures(untrusted::json(&answer), &answer.named_pictures());
            }
            Making::Try => {
                let args: TryArgs = read(call)?;
                let wish = TryWish {
                    dir: args.dir,
                    trial: args.trial,
                    in_profile: args.in_profile,
                    window: match args.window {
                        true => Window::LeaveOpen,
                        false => Window::None,
                    },
                    out: None,
                };
                let answer = mod_try::try_mod(service, &wish, &who, &mut || {})?;
                return with_pictures(untrusted::json(&answer), &answer.shown);
            }
            Making::Build => {
                let args: FolderArgs = read(call)?;
                let dir = mod_making::build_folder(service, &args.dir, &who)?;
                let (_, report) = cli_mod_pkg::exec_build(&dir, OutputFormat::Json);
                built(&report)?
            }
            Making::Pack => {
                let args: FolderArgs = read(call)?;
                let dir = mod_making::mod_folder(service, &args.dir, &who)?;
                let out = mod_making::package_file(service, &dir, args.out.as_deref(), &who)?;
                let (_, report) = cli_mod_pkg::exec_pack(
                    &dir,
                    Some(&out),
                    PackCompression::Deflate,
                    None,
                    OutputFormat::Json,
                );
                built(&report)?
            }
        };
        Ok(Made {
            answer,
            pictures: Vec::new(),
        })
    }
}

/// `answer` with small copies of `pictures`.
fn with_pictures(mut answer: Value, pictures: &[Picture]) -> Result<Made> {
    let images: Vec<Image> = mod_pictures::for_answer(pictures)?;
    if images.len() < pictures.len() {
        answer["only_in_files"] = json!(pictures.len() - images.len());
    }
    Ok(Made {
        answer,
        pictures: images,
    })
}

/// The report of `kjk mod build` or `kjk mod pack`, or its error.
fn built(report: &str) -> Result<Value> {
    let report: Value =
        serde_json::from_str(report).map_err(|error| Error::bad(error.to_string()))?;
    let wrong = &report["diagnostics"][0];
    match (wrong["message"].as_str(), wrong["hint"].as_str()) {
        (Some(message), hint) => Err(Error::bad(message).hint(hint.unwrap_or("run check"))),
        _ => Ok(untrusted::moved(report, &BUILD_TEXT)),
    }
}
