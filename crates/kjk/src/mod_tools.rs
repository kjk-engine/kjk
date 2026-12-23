//! The tools of `kjk mod mcp` with which an AI makes a mod. Each one does the
//! same as the `kjk mod` command of the same name.

use std::path::PathBuf;

use clap::ValueEnum as _;
use mod_manager::making::{Call, Image, Made, Maker, Making};
use mod_manager::{Caller, Error, Result, Service, own, untrusted};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::cli_mod::OutputFormat;
use crate::cli_mod_pkg::{self, PackCompression};
use crate::mod_find::{self, FindKind, FindWish};
use crate::mod_guide;
use crate::mod_making::{self, NewWish, Who};
use crate::mod_pictures;
use crate::mod_preview::{self, PreviewWish};
use crate::mod_reports::{self, CHECK_TEXT};
use crate::mod_scene::Picture;
use crate::mod_templates::{ModTemplate, TemplateKind};
use crate::mod_time::check_time;
use crate::mod_trial::TrialWish;
use crate::mod_try::{self, TryWish, Window};

/// The program's side of the tools.
pub struct Tools;

#[derive(Deserialize)]
struct GuideArgs {
    topic: Option<String>,
    section: Option<String>,
}

#[derive(Deserialize)]
struct FindArgs {
    kind: String,
    #[serde(default)]
    text: String,
    game: String,
    module: Option<String>,
}

#[derive(Deserialize)]
struct NewArgs {
    id: PathBuf,
    template: String,
    kind: Option<String>,
    game: String,
    name: Option<String>,
    author: Option<String>,
    profile: Option<String>,
    #[serde(default)]
    no_add: bool,
    #[serde(default)]
    no_git: bool,
    expect_rev: Option<u64>,
    #[serde(default)]
    dry_run: bool,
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
    serde_json::from_value(Value::Object(call.args.clone()))
        .map_err(|error| Error::bad(own!("kjk cannot read the arguments of the tool: {error}.")))
}

impl Maker for Tools {
    fn make(&self, service: &Service, call: &Call) -> Result<Made> {
        let who = Who {
            actor: call.actor.to_string(),
            caller: Caller::Ai,
            session: Some(call.session.to_string()),
        };
        let mut kept: &[&str] = &[];
        let answer = match call.making {
            Making::Guide => {
                let args: GuideArgs = read(call)?;
                let guide = mod_guide::guide(args.topic.as_deref(), args.section.as_deref())?;
                kept = mod_guide::KEPT;
                untrusted::json(&guide)
            }
            Making::Find => {
                let args: FindArgs = read(call)?;
                let wish = FindWish {
                    kind: FindKind::from_str(&args.kind, false).map_err(Error::bad)?,
                    text: args.text,
                    game: args.game,
                    module: args.module,
                };
                kept = mod_find::KEPT;
                mod_find::find(service, &wish)?.for_ai()
            }
            Making::New => {
                let args: NewArgs = read(call)?;
                let kind = args.kind.as_deref();
                let kind = kind.map(|kind| TemplateKind::from_str(kind, false));
                let wish = NewWish {
                    dir: args.id,
                    template: ModTemplate::from_str(&args.template, false).map_err(Error::bad)?,
                    kind: kind.transpose().map_err(Error::bad)?,
                    game: args.game,
                    id: None,
                    name: args.name,
                    author: args.author,
                    git: !args.no_git,
                    add: !args.no_add,
                    profile: args.profile,
                    expect_rev: args.expect_rev,
                    dry_run: args.dry_run,
                };
                untrusted::json(&mod_making::new_mod(service, &wish, &who)?)
            }
            Making::Check => {
                let args: FolderArgs = read(call)?;
                let dir = mod_making::mod_folder(service, &args.dir, &who)?;
                let check = || mod_making::check_report(service, &dir);
                mod_reports::for_ai(check_time(true).during(check), &CHECK_TEXT)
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
                return with_pictures(answer.for_ai(), &answer.named_pictures());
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
                    mcp: true,
                    out: None,
                };
                let answer = mod_try::try_mod(service, &wish, &who, &mut || {})?;
                return Ok(Made {
                    kept: mod_try::KEPT,
                    ..with_pictures(answer.for_ai(), &answer.shown)?
                });
            }
            Making::Build => {
                let args: FolderArgs = read(call)?;
                let dir = mod_making::build_folder(service, &args.dir, &who)?;
                let (_, report) = cli_mod_pkg::exec_build(&dir, OutputFormat::Json);
                mod_reports::worked(&report)?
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
                mod_reports::worked(&report)?
            }
        };
        Ok(Made {
            answer,
            kept,
            ..Made::default()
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
        ..Made::default()
    })
}
