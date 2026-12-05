//! `loose-replay`: the robe and cape solvers stepped again on records of
//! play, without the game (`loose_wear::replay`).
//!
//! - `replay` replays one record, as `kjk loose-replay` does.
//! - `counts` replays every record of a set and prints the count tables.
//! - `convert` turns records of JSON lines into binary records.
//! - `pictures` draws chosen frames of a replay into one picture.
//! - `profile` prints what the cloth makes of a body's garments.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use asset_odyssey::anim::AnimationIr;
use clap::{Parser, Subcommand};
use loose_wear::load::Models;
use loose_wear::pictures::{Camera, Sheet};
use loose_wear::replay::{Jolt, Options, Report, Totals, Worn};
use vfs::Game;

#[derive(Parser)]
#[command(
    name = "loose-replay",
    about = "The robe solvers replayed on records of play"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Replay one record and print its counts
    Replay {
        /// k1 or tsl
        game: String,
        /// The body model the record moved, e.g. pmbim
        body: String,
        /// The record, from KJK_LOOSE_RECORD=<file> kjk play …
        record: PathBuf,
        /// Write each frame's game time and counts here (CSV)
        #[arg(long)]
        frames: Option<PathBuf>,
        /// Write each frame's robe, boots, points and capsules here, one
        /// JSON line a frame
        #[arg(long)]
        dump: Option<PathBuf>,
        /// Write every frame's skinned body into this folder
        #[arg(long)]
        export: Option<PathBuf>,
        /// Count the robe of this export of another build the same way
        #[arg(long)]
        against: Option<PathBuf>,
    },
    /// Replay every record of a set and print the count tables
    Counts {
        /// The set: one record a line, as "name game body record [against]
        /// [lift]". Without it, KJK_LOOSE_SET names it
        set: Option<PathBuf>,
        /// Write the counts here as JSON, to compare runs
        #[arg(long)]
        json: Option<PathBuf>,
        /// A variant to run beside the others, as "name:VAR=value VAR=value",
        /// the variables parted by spaces. Each variant runs in its own
        /// process with those environment variables. Without any, the one
        /// variant is the environment as it is
        #[arg(long)]
        variant: Vec<String>,
        /// How many records replay at once, in all
        #[arg(long, default_value_t = 4)]
        jobs: usize,
    },
    /// Draw chosen frames of a replay from the side into one PNG
    Pictures {
        /// k1 or tsl
        game: String,
        /// The body model the record moved, e.g. pmbim
        body: String,
        /// The record
        record: PathBuf,
        /// The game times to draw, in seconds, e.g. 8.2,8.5,8.8
        #[arg(long, value_delimiter = ',', required = true)]
        at: Vec<f64>,
        /// The PNG to write
        #[arg(long)]
        out: PathBuf,
        /// Draw this export of another build in a second row
        #[arg(long)]
        against: Option<PathBuf>,
        /// Where the view looks from, as KJK_SIDE_CAM's yaw: degrees around
        /// the world's up axis from +X, where the game's default side camera
        /// stands
        #[arg(long, default_value_t = 0.0)]
        yaw: f32,
        /// The side of each square, in pixels
        #[arg(long, default_value_t = 320)]
        size: u32,
        /// Draw as the game does, with back faces culled and the legs'
        /// lines in magenta, and add a row of the clips' own skin
        #[arg(long)]
        look: bool,
    },
    /// Print what the cloth makes of a body's garments: each garment's
    /// class, values and particles by role, and the body's radii
    Profile {
        /// k1 or tsl
        game: String,
        /// The body model, e.g. pmbim
        body: String,
        /// List every drawn vertex's role and garment as well
        #[arg(long)]
        vertices: bool,
    },
    /// Turn records of JSON lines into binary records
    Convert {
        /// The record of JSON lines
        from: PathBuf,
        /// The binary record to write
        to: PathBuf,
    },
}

fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_max_level(tracing::Level::WARN)
        .init();
    let result = match Cli::parse().command {
        Command::Replay {
            game,
            body,
            record,
            frames,
            dump,
            export,
            against,
        } => replay_one(&game, &body, &record, (frames, dump, export, against)),
        Command::Counts {
            set,
            json,
            variant,
            jobs,
        } => counts(set, json.as_deref(), &variant, jobs),
        Command::Convert { from, to } => convert(&from, &to),
        Command::Profile {
            game,
            body,
            vertices,
        } => profile(&game, &body, vertices),
        Command::Pictures {
            game,
            body,
            record,
            at,
            out,
            against,
            yaw,
            size,
            look,
        } => pictures(
            (&game, &body, &record),
            at,
            (&out, against.as_deref()),
            Camera {
                yaw,
                size,
                game: look,
            },
        ),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("{why}");
            ExitCode::FAILURE
        }
    }
}

/// Says which switches of `KJK_LOOSE_SWITCH` the solvers never read.
fn warn_unread() {
    let unread = loose::switches::unread();
    if !unread.is_empty() {
        eprintln!("KJK_LOOSE_SWITCH: nothing read {unread:?}");
    }
}

fn game_named(name: &str) -> Result<Game, String> {
    match name.to_ascii_lowercase().as_str() {
        "k1" => Ok(Game::Kotor1),
        "tsl" | "k2" => Ok(Game::Kotor2),
        other => Err(format!("{other}: use k1 or tsl")),
    }
}

/// The installs, found from the environment and the Steam libraries. The
/// folders chosen in kjk's setup and its `.env` file are not read, so an
/// install found only through them must be named by its variable, such as
/// `KJK_KOTOR2`.
fn models(game: Game) -> Result<Models, String> {
    Models::open(&vfs::discover(|name| std::env::var(name).ok()), game)
}

type Outputs = (
    Option<PathBuf>,
    Option<PathBuf>,
    Option<PathBuf>,
    Option<PathBuf>,
);

fn replay_one(
    game: &str,
    body: &str,
    record: &Path,
    (frames, dump, export, against): Outputs,
) -> Result<(), String> {
    let mut models = models(game_named(game)?)?;
    let options = Options {
        body,
        record,
        frames: frames.as_deref(),
        dump: dump.as_deref(),
        export: export.as_deref(),
        against: against.as_deref(),
    };
    let report = loose_wear::replay::replay(&mut models, &options)?;
    println!("{}", report.text());
    warn_unread();
    Ok(())
}

fn pictures(
    (game, body, record): (&str, &str, &Path),
    at: Vec<f64>,
    (out, against): (&Path, Option<&Path>),
    camera: Camera,
) -> Result<(), String> {
    let head = loose_wear::record::head_of(record, body)?;
    let worn = Worn::read(&mut models(game_named(game)?)?, body, head.as_deref())?;
    let options = Options {
        body,
        record,
        frames: None,
        dump: None,
        export: None,
        against,
    };
    let mut sheet = Sheet::new(camera, at);
    let report = loose_wear::replay::replay_with(&worn, &options, |seen| sheet.take(seen))?;
    warn_unread();
    sheet
        .picture()
        .save(out)
        .map_err(|why| format!("{}: {why}", out.display()))?;
    let times: Vec<String> = sheet.times().iter().map(|t| format!("{t:.2}")).collect();
    println!("{}: frames at {} s", out.display(), times.join(", "));
    println!("{}", report.text());
    Ok(())
}

fn profile(game: &str, body: &str, vertices: bool) -> Result<(), String> {
    let game = game_named(game)?;
    let worn = Worn::read(&mut models(game)?, body, None)?;
    let clips: Vec<&AnimationIr> = worn.clips.iter().collect();
    let model = loose_wear::model::Model::new(&worn.ir, None, &clips, Some(game))
        .ok_or(format!("{body}: no robe solver"))?;
    let sheet = model.sheet().ok_or(format!("{body}: no cloth sheet"))?;
    print!("{}", sheet.pattern.profile(vertices));
    Ok(())
}

fn convert(from: &Path, to: &Path) -> Result<(), String> {
    use std::io::Write;
    let steps = loose_wear::record::read(from)?;
    let file = std::fs::File::create(to).map_err(|why| format!("{}: {why}", to.display()))?;
    let mut out = std::io::BufWriter::new(file);
    let wrote = out
        .write_all(loose_wear::record::MAGIC)
        .and_then(|()| {
            steps
                .iter()
                .try_for_each(|step| loose_wear::record::write(&mut out, step))
        })
        .and_then(|()| out.flush());
    wrote.map_err(|why| format!("{}: {why}", to.display()))?;
    println!("{}: {} steps", to.display(), steps.len());
    Ok(())
}

/// A body of the set: its game, its model and the head its record holds.
type BodyKey = (Game, String, Option<String>);

/// One record of a set.
struct Entry {
    name: String,
    game: Game,
    body: String,
    record: PathBuf,
    against: Option<PathBuf>,
    /// Whether the table prints the record's lift.
    lift: bool,
}

fn read_set(path: &Path) -> Result<Vec<Entry>, String> {
    let text = std::fs::read_to_string(path).map_err(|why| format!("{}: {why}", path.display()))?;
    let base = path.parent().unwrap_or(Path::new("."));
    let mut entries = Vec::new();
    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let words: Vec<&str> = line.split_whitespace().collect();
        let [name, game, body, record, rest @ ..] = &words[..] else {
            return Err(format!(
                "{}: \"{line}\" needs a name, a game, a body and a record",
                path.display()
            ));
        };
        let lift = rest.contains(&"lift");
        let against = (rest.iter())
            .find(|&&word| word != "lift")
            .map(|p| base.join(p));
        entries.push(Entry {
            name: name.to_string(),
            game: game_named(game)?,
            body: body.to_string(),
            record: base.join(record),
            against,
            lift,
        });
    }
    Ok(entries)
}

/// Each record's report, or why it has none.
type Replayed = Vec<Result<Report, String>>;

/// The environment variable that tells a child process to print its
/// reports as JSON for the parent (`counts` with variants).
const CHILD: &str = "LOOSE_REPLAY_CHILD";

fn counts(
    set: Option<PathBuf>,
    json: Option<&Path>,
    variants: &[String],
    jobs: usize,
) -> Result<(), String> {
    let set = set
        .or_else(|| std::env::var_os("KJK_LOOSE_SET").map(PathBuf::from))
        .ok_or("name a set, or set KJK_LOOSE_SET")?;
    let entries = read_set(&set)?;
    let started = Instant::now();
    let results: Vec<(String, Replayed)> = match variants.is_empty() {
        true => vec![(String::from("this run"), replay_set(&entries, jobs.max(1)))],
        false => run_variants(&set, variants, jobs, entries.len())?,
    };
    if variants.is_empty() {
        warn_unread();
    }
    if std::env::var_os(CHILD).is_some() {
        let reports: Vec<serde_json::Value> = (results[0].1.iter())
            .map(|result| match result {
                Ok(report) => report.json(),
                Err(why) => serde_json::json!({ "error": why }),
            })
            .collect();
        println!("{}", serde_json::Value::Array(reports));
        return Ok(());
    }
    for (variant, reports) in &results {
        if results.len() > 1 {
            println!("== {variant}");
        }
        print_tables(&entries, reports);
    }
    if results.len() > 1 {
        println!("== totals");
        let mut bodies: Vec<&str> = Vec::new();
        for entry in &entries {
            if !bodies.contains(&entry.body.as_str()) {
                bodies.push(&entry.body);
            }
        }
        for body in bodies {
            for (variant, reports) in &results {
                let ok = || {
                    (entries.iter().zip(reports))
                        .filter(|(entry, _)| entry.body == body)
                        .filter_map(|(_, result)| result.as_ref().ok())
                };
                println!(
                    "{body:<8} {variant:<16} boots {:>5}  sunk {:>4}  cross {:>6}  thigh {:>5}  bare {:>5}",
                    ok().map(|r| r.ours.shows).sum::<usize>(),
                    ok().map(|r| r.ours.sunk_frames).sum::<usize>(),
                    ok().map(|r| r.ours.tangled_frames).sum::<usize>(),
                    ok().map(|r| r.thigh).sum::<usize>(),
                    ok().map(|r| r.bare.0).sum::<usize>(),
                );
            }
        }
    }
    println!(
        "{} records in {:.1} s",
        entries.len() * results.len(),
        started.elapsed().as_secs_f64()
    );
    if let Some(path) = json {
        let value = serde_json::json!({
            "set": set,
            "variants": (results.iter()).map(|(variant, reports)| serde_json::json!({
                "name": variant,
                "records": (entries.iter().zip(reports)).map(|(entry, result)| {
                    let mut value = match result {
                        Ok(report) => report.json(),
                        Err(why) => serde_json::json!({ "error": why }),
                    };
                    value["name"] = entry.name.clone().into();
                    value
                }).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
        });
        let text = serde_json::to_string_pretty(&value).map_err(|why| why.to_string())?;
        std::fs::write(path, text).map_err(|why| format!("{}: {why}", path.display()))?;
    }
    Ok(())
}

/// Every record of `entries` replayed, `jobs` at a time. Each body is read
/// once.
fn replay_set(entries: &[Entry], jobs: usize) -> Replayed {
    let mut bodies: Vec<(BodyKey, Result<Worn, String>)> = Vec::new();
    let heads: Vec<Option<String>> = (entries.iter())
        .map(|entry| loose_wear::record::head_of(&entry.record, &entry.body).unwrap_or(None))
        .collect();
    for (entry, head) in entries.iter().zip(&heads) {
        let key = (entry.game, entry.body.to_ascii_lowercase(), head.clone());
        if bodies.iter().any(|(k, _)| *k == key) {
            continue;
        }
        let worn = models(entry.game)
            .and_then(|mut models| Worn::read(&mut models, &entry.body, head.as_deref()));
        bodies.push((key, worn));
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    let results: Vec<std::sync::Mutex<Option<Result<Report, String>>>> = entries
        .iter()
        .map(|_| std::sync::Mutex::new(None))
        .collect();
    std::thread::scope(|scope| {
        for _ in 0..jobs.min(entries.len()) {
            scope.spawn(|| {
                loop {
                    let index = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some(entry) = entries.get(index) else {
                        break;
                    };
                    let key = (
                        entry.game,
                        entry.body.to_ascii_lowercase(),
                        heads[index].clone(),
                    );
                    let worn = &bodies
                        .iter()
                        .find(|(k, _)| *k == key)
                        .expect("read above")
                        .1;
                    let result = worn.as_ref().map_err(Clone::clone).and_then(|worn| {
                        let options = Options {
                            body: &entry.body,
                            record: &entry.record,
                            frames: None,
                            dump: None,
                            export: None,
                            against: entry.against.as_deref(),
                        };
                        loose_wear::replay::replay_with(worn, &options, |_| {})
                    });
                    *results[index].lock().unwrap_or_else(|e| e.into_inner()) = Some(result);
                }
            });
        }
    });
    (results.into_iter())
        .map(|slot| {
            (slot.into_inner().unwrap_or_else(|e| e.into_inner()))
                .unwrap_or(Err("not replayed".into()))
        })
        .collect()
}

/// Each variant replayed in a child process of this program, all at once,
/// with the jobs shared between them.
fn run_variants(
    set: &Path,
    variants: &[String],
    jobs: usize,
    records: usize,
) -> Result<Vec<(String, Replayed)>, String> {
    let exe = std::env::current_exe().map_err(|why| why.to_string())?;
    let share = jobs.div_ceil(variants.len()).max(1);
    let mut children = Vec::new();
    for variant in variants {
        let (name, vars) = variant.split_once(':').unwrap_or((variant, ""));
        let mut command = std::process::Command::new(&exe);
        command
            .arg("counts")
            .arg(set)
            .arg("--jobs")
            .arg(share.to_string())
            .env(CHILD, "1")
            .stdout(std::process::Stdio::piped());
        for var in vars.split_whitespace() {
            let (key, value) = var
                .split_once('=')
                .ok_or(format!("{variant}: \"{var}\" is not VAR=value"))?;
            command.env(key, value);
        }
        let child = command.spawn().map_err(|why| why.to_string())?;
        children.push((name.to_string(), child));
    }
    let mut results = Vec::new();
    for (name, child) in children {
        let output = child.wait_with_output().map_err(|why| why.to_string())?;
        let reports: Vec<serde_json::Value> = serde_json::from_slice(&output.stdout)
            .map_err(|why| format!("variant {name}: {why}"))?;
        let reports = reports.iter().map(report_of).collect::<Vec<_>>();
        if reports.len() != records {
            return Err(format!(
                "variant {name}: {} reports for {records} records",
                reports.len()
            ));
        }
        results.push((name, reports));
    }
    Ok(results)
}

/// A jolt read back from `Jolt::json`.
fn jolt_of(value: &serde_json::Value) -> Jolt {
    let above = |k: usize| value["above"][k].as_u64().unwrap_or(0) as usize;
    Jolt {
        median: value["median"].as_f64().unwrap_or(0.0),
        above: [above(0), above(1)],
    }
}

/// A report read back from `Report::json`.
fn report_of(value: &serde_json::Value) -> Result<Report, String> {
    if let Some(why) = value["error"].as_str() {
        return Err(why.to_string());
    }
    let count = |v: &serde_json::Value, key: &str| v[key].as_u64().unwrap_or(0) as usize;
    let totals = |v: &serde_json::Value| Totals {
        frames: count(v, "frames"),
        shows: count(v, "boots"),
        through: count(v, "boot_vertices"),
        sunk_frames: count(v, "sunk"),
        sunk: count(v, "sunk_corners"),
        tangled_frames: count(v, "crossed"),
        crossings: count(v, "crossings"),
        most_crossings: count(v, "most_crossings"),
    };
    let sheet = &value["sheet"];
    Ok(Report {
        model: value["model"].as_str().unwrap_or("").to_string(),
        ours: totals(&value["ours"]),
        against: (!value["against"].is_null()).then(|| totals(&value["against"])),
        sheet: (!sheet.is_null()).then(|| (count(sheet, "crossed"), count(sheet, "crossings"))),
        step_us: value["step_us"].as_f64().unwrap_or(0.0),
        thigh: count(value, "thigh"),
        bare: (
            count(&value["bare"], "frames"),
            count(&value["bare"], "pixels"),
        ),
        against_bare: (!value["against_bare"].is_null()).then(|| {
            (
                count(&value["against_bare"], "frames"),
                count(&value["against_bare"], "pixels"),
            )
        }),
        rest: String::new(),
        rest_turns: value["rest_turns"].as_f64().unwrap_or(0.0),
        stretched: (
            count(&value["stretched"], "frames"),
            count(&value["stretched"], "edges"),
        ),
        arms: [0, 1].map(|k| {
            let arms = &value["arms"][k];
            (count(arms, "frames"), count(arms, "crossings"))
        }),
        held: (
            count(&value["held"], "frames"),
            value["held"]["longest"].as_f64().unwrap_or(0.0),
        ),
        jitter: (
            value["jitter"].as_f64().unwrap_or(0.0),
            value["skin_jitter"].as_f64().unwrap_or(0.0),
        ),
        pops: (
            count(&value["pops"], "frames"),
            count(&value["pops"], "pops"),
        ),
        poked: (
            count(&value["poked"], "frames"),
            count(&value["poked"], "vertices"),
        ),
        jolts: (
            jolt_of(&value["jolts"]),
            (!value["against_jolts"].is_null()).then(|| jolt_of(&value["against_jolts"])),
        ),
        fall: value["fall"].as_f64(),
        lift: (value["lift"].as_array().into_iter().flatten())
            .map(|l| {
                let number = |key: &str| l[key].as_f64().unwrap_or(0.0);
                (number("s"), number("mean"), number("lowest"))
            })
            .collect(),
        hair: (!value["hair"].is_null()).then(|| {
            let hair = &value["hair"];
            loose_wear::replay::HairCounts {
                strands: count(hair, "strands"),
                points: count(hair, "points"),
                sunk: (
                    count(&hair["sunk"], "frames"),
                    count(&hair["sunk"], "points"),
                ),
                jolts: jolt_of(&hair["jolts"]),
                rest: (
                    count(&hair["rest"], "frames"),
                    hair["rest"]["turns"].as_f64().unwrap_or(0.0),
                    hair["rest"]["move"].as_f64().unwrap_or(0.0),
                ),
            }
        }),
    })
}

/// The count table of each body of the set, with the other build's counts
/// beside them, and the lift of the records that ask for it. The shake and
/// rest columns are rates a vertex or a particle a second, and their total
/// is the mean over the records.
fn print_tables(entries: &[Entry], reports: &[Result<Report, String>]) {
    let mut bodies: Vec<&str> = Vec::new();
    for entry in entries {
        if !bodies.contains(&entry.body.as_str()) {
            bodies.push(&entry.body);
        }
    }
    for body in bodies {
        let rows: Vec<(&Entry, &Result<Report, String>)> = (entries.iter().zip(reports))
            .filter(|(entry, _)| entry.body == body)
            .collect();
        let falls = rows
            .iter()
            .any(|(_, r)| r.as_ref().is_ok_and(|r| r.fall.is_some()));
        println!(
            "{:<10} {:>6} {:>5} {:>6} {:>6} {:>5} {:>5} {:>5} {:>5} {:>5} {:>6} {:>5}{} | {:>6} {:>5} {:>6} {:>6}",
            body,
            "boots",
            "sunk",
            "cross",
            "thigh",
            "bare",
            "arms",
            "held",
            "pops",
            "poke",
            "shake",
            "rest",
            if falls { "   fall" } else { "" },
            "v1boot",
            "v1snk",
            "v1crs",
            "v1bare"
        );
        let mut total = [0usize; 13];
        let (mut shakes, mut rests, mut read) = (0.0, 0.0, 0usize);
        for (entry, result) in &rows {
            let report = match result {
                Ok(report) => report,
                Err(why) => {
                    println!("{:<10} {why}", entry.name);
                    continue;
                }
            };
            let theirs = report.against.unwrap_or(Totals::default());
            let row = [
                report.ours.shows,
                report.ours.sunk_frames,
                report.ours.tangled_frames,
                report.thigh,
                theirs.shows,
                theirs.sunk_frames,
                theirs.tangled_frames,
                report.bare.0,
                report.against_bare.map_or(0, |(frames, _)| frames),
                report.arms[0].0,
                report.held.0,
                report.pops.0,
                report.poked.0,
            ];
            for (sum, value) in total.iter_mut().zip(row) {
                *sum += value;
            }
            shakes += report.jitter.0;
            rests += report.rest_turns;
            read += 1;
            let fall = match (falls, report.fall) {
                (true, Some(fall)) => format!(" {fall:>+6.2}"),
                (true, None) => format!(" {:>6}", ""),
                (false, _) => String::new(),
            };
            let worse = match report.against {
                Some(theirs) => format!(
                    "{}{}",
                    if row[0] > theirs.shows { " B!" } else { "" },
                    if row[2] > theirs.tangled_frames {
                        " X!"
                    } else {
                        ""
                    }
                ),
                None => String::new(),
            };
            println!(
                "{:<10} {:>6} {:>5} {:>6} {:>6} {:>5} {:>5} {:>5} {:>5} {:>5} {:>6.2} {:>5.2}{fall} | {:>6} {:>5} {:>6} {:>6}{worse}",
                entry.name,
                row[0],
                row[1],
                row[2],
                row[3],
                row[7],
                row[9],
                row[10],
                row[11],
                row[12],
                report.jitter.0,
                report.rest_turns,
                row[4],
                row[5],
                row[6],
                row[8]
            );
        }
        println!(
            "{:<10} {:>6} {:>5} {:>6} {:>6} {:>5} {:>5} {:>5} {:>5} {:>5} {:>6.2} {:>5.2}{} | {:>6} {:>5} {:>6} {:>6}",
            "TOTAL",
            total[0],
            total[1],
            total[2],
            total[3],
            total[7],
            total[9],
            total[10],
            total[11],
            total[12],
            shakes / read.max(1) as f64,
            rests / read.max(1) as f64,
            if falls { "       " } else { "" },
            total[4],
            total[5],
            total[6],
            total[8]
        );
        for (entry, result) in &rows {
            if let (true, Ok(report)) = (entry.lift, result) {
                let shown: Vec<String> = (report.lift.iter())
                    .filter(|(at, ..)| (8.2..=9.0).contains(&((at * 10.0).round() / 10.0)))
                    .map(|(at, mean, lowest)| format!("{at:.1}:{mean:+.2}/{lowest:+.2}"))
                    .collect();
                println!("lift {} {}", entry.name, shown.join(" "));
            }
        }
        for (entry, result) in &rows {
            if let Ok(Report {
                hair: Some(hair), ..
            }) = result
            {
                println!(
                    "hair {} sunk {} frames, {} points; jolt median {:.0}, above {} {}; rest {} frames, {:.2} turns, {:.1} mm/s",
                    entry.name,
                    hair.sunk.0,
                    hair.sunk.1,
                    hair.jolts.median,
                    hair.jolts.above[0],
                    hair.jolts.above[1],
                    hair.rest.0,
                    hair.rest.1,
                    hair.rest.2
                );
            }
        }
        println!();
    }
}
