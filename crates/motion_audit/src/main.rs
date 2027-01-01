//! The audit as a small program of its own, for quick work on it.
//! `kjk anim audit --bodies` runs the same code.

use std::path::PathBuf;

use body_motion::settle::Step;
use motion_audit::run::{Body, Order, Record};
use motion_audit::source::{self, Install};
use motion_audit::{checks, looked, report, run};
use vfs::Game;

const HELP: &str = "\
Measuring:
  run [out=<file>] <as run>           measures every clip on both bodies
  tables <file>                       the checks and the clip groups of a result
  worst|open <file> <check> <count>   the worst clips of one check, or the open ones
  exceptions <file>                   the clips past a limit, each with its cause
  plan <before> [<now>]               the table of docs/BODY-MOTION-PLAN.md
  why|trace <check> <as run>          the worst moment of a check without each step
                                      of the correction, or its value in each frame

Pictures:
  film <folder> <pictures> <metres> <body, grip:rhand or a node> <as run>
                                      front, side, back and the original of each clip
  armoury <game> [out=<folder>] <as run>  both hands round every weapon of a game
  grips [out=<folder>] <as run>       both hands round the test weapons
  holes <moments> <as run>            places where a camera sees through the skin
  corners <moments> <as run>          points that stand out of the moved skin

Looking into models:
  nodes|clips <game> <model> [mod...], sources <game>
  hilts, driven, turns, strays, stretched, bends, twists <as run>

<as run>:
  mod=<folder>           a mod folder with the bodies, once for each folder
  games=k1,tsl,ja        bodies=woman,man        jobs=8
  only=<word>,...        clips whose name holds a word. A word that ends in `=` is
                         the whole name, without upper case. only=@<file>
                         reads the words from a file.
  modern=<list>          also the clips of that list, which anim_retarget turns
  scenes                 also the clips of staged cutscenes
  size=<share>           bodies of another height
  raw                    without the corrections of body_motion
  without=<step>,...     without some of them: feet, hold, arms, second, elbows, rolls
  hits                   each weapon where it hits, as in the fights of the game

Environment, for `film`:
  KJK_PICTURE=1000       the height of each picture
  KJK_AT=<seconds>       the moment to draw
  KJK_MOMENTS=<file>     only these moments, one on each line:
                         game:source:clip:body:seconds
  KJK_SIDES=x,y,z;x,y,z;x,y,z   from where the three pictures look

Environment, for `armoury`:
  KJK_SIDE=left          the left hand instead of the right one";

fn main() {
    if let Err(error) = start() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

fn start() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let discovery = vfs::discover(|name| {
        std::env::var(name)
            .ok()
            .or_else(|| (name == vfs::WORKSHOP_VAR).then(|| "off".to_string()))
    });
    match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["nodes", game, model, mods @ ..] => {
            let mods: Vec<PathBuf> = mods.iter().map(PathBuf::from).collect();
            let install = Install::open(&discovery, Game::from_key(game).ok_or("game?")?, &mods)?;
            let ir = install.need(model)?;
            println!(
                "{} super {:?} scale {}",
                ir.name, ir.supermodel, ir.animation_scale
            );
            for (i, n) in ir.nodes.iter().enumerate() {
                let mesh: Vec<String> = (ir.meshes.iter())
                    .filter(|m| m.node == i)
                    .map(|m| format!("{}pt/{}tri", m.positions.len(), m.indices.len() / 3))
                    .collect();
                println!(
                    "{i:3} {:20} up {:20} at {:7.4} {:7.4} {:7.4}  {}",
                    n.name,
                    n.parent.map_or("-", |p| ir.nodes[p].name.as_str()),
                    n.world[0][3],
                    n.world[1][3],
                    n.world[2][3],
                    mesh.join(" ")
                );
            }
            for (name, refusal) in &ir.refusals {
                println!("not drawn: {name} {refusal:?}");
            }
        }
        ["clips", game, model, mods @ ..] => {
            let mods: Vec<PathBuf> = mods.iter().map(PathBuf::from).collect();
            let install = Install::open(&discovery, Game::from_key(game).ok_or("game?")?, &mods)?;
            let ir = install.need(model)?;
            for (name, (from, clip)) in install.clips(&ir)? {
                println!("{name}\t{from}\t{:.3}\t{}", clip.length, clip.tracks.len());
            }
        }
        ["sources", game] => {
            let install = Install::open(&discovery, Game::from_key(game).ok_or("game?")?, &[])?;
            for name in install.resolver.names(fmt_odyssey::ResType::MDL) {
                match install.model(&name) {
                    Ok(Some(ir)) if source::humanoid(&ir) && !ir.animations.is_empty() => {
                        println!("{name}\t{:?}\t{}", ir.supermodel, ir.animations.len());
                    }
                    Ok(_) => {}
                    Err(error) => println!("{name}\tunreadable: {error}"),
                }
            }
        }
        ["run", words @ ..] => measure(&discovery, words)?,
        ["film", folder, count, tall, looks, words @ ..] => {
            let (order, _) = order(words)?;
            let count = count.parse().map_err(|_| "how many pictures?")?;
            let tall = tall.parse().map_err(|_| "how tall?")?;
            let how = (std::path::Path::new(folder), count);
            for path in run::film(&discovery, &order, how, (tall, looks), &|line| {
                eprintln!("{line}")
            })? {
                println!("{path}");
            }
        }
        ["driven", words @ ..] => {
            let (order, _) = order(words)?;
            let install = Install::open(&discovery, Game::Kotor1, &order.mods)?;
            for body in &order.bodies {
                print!("{}", driven(&install.need(&body.model)?)?);
            }
        }
        ["hilts", words @ ..] => {
            let (order, _) = order(words)?;
            print!(
                "{}",
                hilts(&Install::open(&discovery, Game::Kotor1, &order.mods)?)?
            );
        }
        ["grips", words @ ..] => {
            let (order, out) = order(words)?;
            print!(
                "{}",
                run::grips(&discovery, &order, out.as_deref().map(std::path::Path::new))?
            );
        }
        ["armoury", game, words @ ..] => {
            let (order, out) = order(words)?;
            let install = Install::open(
                &discovery,
                Game::from_key(game).ok_or("game?")?,
                &order.mods,
            )?;
            let folder = out.as_deref().map(std::path::Path::new);
            for line in run::armoury(&install, &order, folder, &|line| eprintln!("{line}"))? {
                println!("{line}");
            }
        }
        ["turns", words @ ..] => {
            let (order, out) = order(words)?;
            let (text, poses) = run::turns(&discovery, &order, &|line| eprintln!("{line}"))?;
            print!("{text}");
            if let Some(out) = out {
                let text = serde_json::to_string(&poses).map_err(|e| e.to_string())?;
                std::fs::write(&out, text).map_err(|e| format!("{out}: {e}"))?;
            }
        }
        ["strays", words @ ..] => {
            let (order, _) = order(words)?;
            for line in run::strays(&discovery, &order, &|line| eprintln!("{line}"))? {
                println!("{line}");
            }
        }
        ["holes", count, words @ ..] => {
            let (order, _) = order(words)?;
            let count = count.parse().map_err(|_| "how many moments?")?;
            for line in run::holes(&discovery, &order, count, &|line| eprintln!("{line}"))? {
                println!("{line}");
            }
        }
        ["corners", count, words @ ..] => {
            let (order, _) = order(words)?;
            let count = count.parse().map_err(|_| "how many moments?")?;
            for line in run::corners(&discovery, &order, count, &|line| eprintln!("{line}"))? {
                println!("{line}");
            }
        }
        ["stretched", words @ ..] => {
            let (order, _) = order(words)?;
            for line in run::stretched(&discovery, &order, &|line| eprintln!("{line}"))? {
                println!("{line}");
            }
        }
        ["bends", words @ ..] => {
            let (order, _) = order(words)?;
            for line in run::bends(&discovery, &order, &|line| eprintln!("{line}"))? {
                println!("{line}");
            }
        }
        ["twists", words @ ..] => {
            let (order, _) = order(words)?;
            for line in run::twists(&discovery, &order, &|line| eprintln!("{line}"))? {
                println!("{line}");
            }
        }
        ["why", check, words @ ..] => {
            let (order, _) = order(words)?;
            for line in run::why(&discovery, &order, named(check)?, &|line| {
                eprintln!("{line}")
            })? {
                println!("{line}");
            }
        }
        ["trace", check, words @ ..] => {
            let (order, _) = order(words)?;
            for line in run::trace(&discovery, &order, named(check)?, &|line| {
                eprintln!("{line}")
            })? {
                println!("{line}");
            }
        }
        [which @ ("worst" | "open"), file, check, most] => {
            let records = judged(file)?;
            let check = named(check)?;
            print!(
                "{}",
                report::worst(
                    &records,
                    check,
                    most.parse().unwrap_or(20),
                    *which == "open"
                )
            );
        }
        ["exceptions", file] => print!("{}", report::exceptions(&judged(file)?)),
        ["plan", before, now @ ..] => {
            let now = now.first().map_or(Ok(Vec::new()), |file| judged(file))?;
            print!("{}", report::plan(&read(before)?, &now));
        }
        ["tables", file] => {
            let records = judged(file)?;
            println!("{}\n{}", report::checks(&records), report::groups(&records));
        }
        _ => {
            return Err(HELP.into());
        }
    }
    Ok(())
}

fn named(check: &str) -> Result<checks::Check, String> {
    (checks::Check::ALL.into_iter())
        .find(|c| format!("{c:?}").eq_ignore_ascii_case(check))
        .ok_or_else(|| "no such check".into())
}

fn read(file: &str) -> Result<Vec<Record>, String> {
    let text = std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
    serde_json::from_str(&text).map_err(|e| format!("{file}: {e}"))
}

/// The same with the reasons that were written by hand.
fn judged(file: &str) -> Result<Vec<Record>, String> {
    let mut records = read(file)?;
    looked::mark(&mut records)?;
    Ok(records)
}

/// What to measure and the file for the results.
fn order(words: &[&str]) -> Result<(Order, Option<String>), String> {
    let mut order = Order {
        mods: Vec::new(),
        bodies: vec![Body::woman(), Body::man()],
        games: ["k1", "tsl", "ja"].map(str::to_string).to_vec(),
        only: Vec::new(),
        scenes: false,
        modern: None,
        raw: false,
        without: Vec::new(),
        hits: false,
        jobs: std::thread::available_parallelism().map_or(4, usize::from),
    };
    let mut out = None;
    let list = |v: &str| v.split(',').map(str::to_string).collect::<Vec<_>>();
    for word in words {
        match word.split_once('=') {
            Some(("mod", v)) => order.mods.push(PathBuf::from(v)),
            Some(("modern", v)) => order.modern = Some(PathBuf::from(v)),
            Some(("out", v)) => out = Some(v.to_string()),
            Some(("games", v)) => order.games = list(v),
            Some(("bodies", v)) => order.bodies.retain(|b| list(v).contains(&b.name)),
            Some(("only", v)) => {
                order.only = match v.strip_prefix('@') {
                    Some(file) => std::fs::read_to_string(file)
                        .map_err(|e| format!("{file}: {e}"))?
                        .split_whitespace()
                        .map(str::to_string)
                        .collect(),
                    None => list(v),
                }
            }
            Some(("jobs", v)) => order.jobs = v.parse().map_err(|_| "jobs?")?,
            Some(("size", v)) => {
                let size = v.parse().map_err(|_| "size?")?;
                order.bodies.iter_mut().for_each(|body| body.size = size);
            }
            Some(("without", v)) => {
                let named = |name: String| {
                    let step = Step::ALL
                        .into_iter()
                        .find(|s| format!("{s:?}").eq_ignore_ascii_case(&name));
                    step.ok_or_else(|| format!("{name}?"))
                };
                order.without = list(v).into_iter().map(named).collect::<Result<_, _>>()?;
            }
            None if *word == "scenes" => order.scenes = true,
            None if *word == "raw" => order.raw = true,
            None if *word == "hits" => order.hits = true,
            _ => return Err(format!("{word}?")),
        }
    }
    Ok((order, out))
}

fn measure(discovery: &vfs::Discovery, words: &[&str]) -> Result<(), String> {
    let (order, out) = order(words)?;
    let began = std::time::Instant::now();
    let records = run::run(discovery, &order, &|line| eprintln!("{line}"))?;
    eprintln!(
        "{} clips in {:.1} s",
        records.len(),
        began.elapsed().as_secs_f32()
    );
    if let Some(out) = out {
        let text = serde_json::to_string(&records).map_err(|e| e.to_string())?;
        std::fs::write(&out, text).map_err(|e| format!("{out}: {e}"))?;
    }
    println!("{}", report::checks(&records));
    Ok(())
}

/// How far the driven bones of a body move at rest, where the exporter and
/// `body_motion` must agree.
fn driven(ir: &asset_odyssey::model::ModelIr) -> Result<String, String> {
    use std::fmt::Write as _;
    let skeleton = body_motion::pose::Skeleton::of(ir);
    let drive = body_motion::drive::Drive::of(&skeleton).ok_or("no driven bones")?;
    let mut pose = body_motion::pose::Pose::new(&skeleton, skeleton.rest.clone());
    drive.drive(&mut pose);
    let mut text = String::new();
    for (i, name) in skeleton
        .names
        .iter()
        .enumerate()
        .filter(|(_, n)| body_motion::solid::helper(n))
    {
        let (was, now) = (skeleton.rest_global[i], pose.global[i]);
        let far = was.at.distance(now.at) * 1000.0;
        let turned = was.turn.angle_between(now.turn).to_degrees();
        let _ = writeln!(text, "{} {name:18} {far:6.2} mm {turned:6.2}°", ir.name);
    }
    Ok(text)
}

/// The place of a weapon's hilt and its blades in the hand's space.
fn hilts(install: &Install) -> Result<String, String> {
    use std::fmt::Write as _;
    let mut text = String::new();
    let mut names: Vec<String> = install
        .resolver
        .names(fmt_odyssey::ResType::MDL)
        .into_iter()
        .collect();
    names.retain(|n| n.starts_with("w_"));
    for name in names {
        let Ok(ir) = install.need(&name) else {
            continue;
        };
        let weapon = motion_audit::weapon::Weapon::of(&name, &ir, false);
        let points: Vec<glam::Vec3> = weapon.triangles.iter().flatten().copied().collect();
        let low = points
            .iter()
            .copied()
            .fold(glam::Vec3::MAX, glam::Vec3::min);
        let high = points
            .iter()
            .copied()
            .fold(glam::Vec3::MIN, glam::Vec3::max);
        let _ = writeln!(
            text,
            "{name:20} {low:6.3} .. {high:6.3}  gun {}  blades {:.3?}",
            weapon.shape.gun, weapon.blades
        );
    }
    Ok(text)
}
