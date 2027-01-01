//! Hands the tools for the new bodies to kjk's library.

use std::path::Path;

use kjk::body_verbs::{Bodies, RetargetArgs, Tools};
use motion_audit::tool;

pub static TOOLS: Tools = Tools { retarget, audit };

fn retarget(args: &RetargetArgs) -> Result<(), String> {
    let man = match args.body.as_str() {
        "woman" => false,
        "man" => true,
        other => return Err(format!("--body is woman or man, not {other}")),
    };
    let text = |path: &Path| path.to_string_lossy().into_owned();
    let (clips, from) = match &args.list {
        Some(list) => (
            tool::listed(list)?,
            list.parent().unwrap_or(Path::new("")).into(),
        ),
        None if args.files.is_empty() => return Err("name a file or a --list".into()),
        None => {
            let one = args.files.len() == 1 && args.clip.is_some();
            if args.name.is_some() && !one {
                return Err("--name is for one clip. Name it with --clip".into());
            }
            let stem = |path: &Path| path.file_stem().map(|s| s.to_string_lossy().into_owned());
            let named = |path: &Path| {
                (args
                    .name
                    .clone()
                    .or_else(|| args.clip.clone())
                    .or_else(|| stem(path)))
                .unwrap_or_else(String::new)
            };
            let mut words: Vec<String> = args.part.iter().cloned().collect();
            if args.in_place {
                words.push("in_place".into());
            }
            let entry = |path: &std::path::PathBuf| anim_retarget::list::Entry {
                name: named(path),
                file: text(path),
                clip: args.clip.clone(),
                group: "other".into(),
                held: args.holds.clone(),
                words: words.clone(),
                rest: args.rest.as_deref().map(text),
            };
            (args.files.iter().map(entry).collect(), "".into())
        }
    };
    let wanted = tool::Retarget {
        clips,
        from,
        every: args.list.is_none() && args.clip.is_none(),
        man,
        out: args.out.clone(),
        model: args.model.clone(),
        wearer: args.wearer.clone(),
        mods: args.mods.clone(),
    };
    tool::retarget(&wanted, &|line| println!("{line}"))
}

fn audit(bodies: &Bodies) -> Result<bool, String> {
    let all = || ["k1", "tsl", "ja"].map(str::to_string).to_vec();
    let games = &bodies.args.games;
    let wanted = tool::Audit {
        mods: bodies.args.bodies.clone(),
        games: if games.is_empty() {
            all()
        } else {
            games.clone()
        },
        only: bodies.only.clone(),
        scenes: bodies.args.scenes,
        modern: bodies.args.modern.clone(),
        raw: bodies.args.raw,
        jobs: bodies.jobs,
        out: bodies.out.clone(),
        against: bodies.against.clone(),
    };
    tool::audit(&wanted, &|line| eprintln!("anim audit: {line}"))
}
