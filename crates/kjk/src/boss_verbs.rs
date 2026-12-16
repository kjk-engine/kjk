//! `kjk combat bosses`: the boss fight benchmarks
//! (`data/benchmarks/bosses`, `docs/BOSS-BENCHMARKS.md`) and the Force
//! measurement built on them (the Force rebalance plan's step 0,
//! `docs/superpowers/plans/2026-11-29-force-rebalance.md`).
//!
//! - `sheets` writes the benchmark document (`sheets`).
//! - `fights` stages each boss against the party that met it, on the arena
//!   floor with the boss's module's data, the party's sheets restored from
//!   the benchmark (`party`), and reports what each side did (`fight`).
//! - `ladder` stages the plan's fights: a Consular who uses only Force
//!   powers and a Guardian with a lightsaber and Force Speed, at levels 5,
//!   12 and 20, against the same group of the game's own enemies for each
//!   level, and a level 20 Consular who uses only Force Wave. The level 20
//!   characters are the Malak benchmark's: its player (a Guardian) and Jolee
//!   Bindo (a Consular).
//!
//! Nothing here changes the game: the verbs read the game's data and step
//! the sim as play does. The numbers are the rules' of the build that runs
//! them, so the same command run before and after a rule change compares
//! the two.

mod area_save;
mod fight;
mod names;
mod party;
mod sheets;

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use sim::combat::saber::SaberRules;
use sim::combat::spells;
use vfs::Discovery;

use crate::balance_verbs::fighters::{self, Spec};
use crate::balance_verbs::{arena_level, carrier};
use crate::levels::Installers;
use fight::{Drive, Entrant, Fought, Staged};
use names::Names;

#[derive(clap::Subcommand, Debug, Clone)]
pub(crate) enum BossVerb {
    /// Write the boss benchmark document from the benchmark files, every
    /// row and item named from the game installs
    Sheets {
        /// Write it here (default: print it)
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Each boss against the party that met it, on the arena floor: time to
    /// win or lose, powers used by each side, damage by power, Force points
    /// left
    Fights {
        /// Only these fights: the bosses malak, nihilus, sion and traya, and
        /// the areas ravager (851nih) and trayus (903mal)
        names: Vec<String>,
        #[command(flatten)]
        run: Run,
        /// Who plays the player's character: `ai` (the companion AI),
        /// `powers` (only its Force powers) or `saber` (the lightsaber bot
        /// with Force Speed)
        #[arg(long, default_value = "ai")]
        drive: String,
    },
    /// A save of a boss save's party in another module, every creature
    /// that module places alive: for playing a combat area with that party
    AreaSave {
        /// The boss save's slot folder (its `story.json` and `meta.json`)
        from: PathBuf,
        /// The module to put the party in, e.g. 851nih
        module: String,
        /// A door or waypoint tag to arrive at (the module's entry without)
        #[arg(long)]
        arrive: Option<String>,
        /// The saves folder to write into (the game reads it with
        /// `KJK_SAVES`); never the player's own
        #[arg(long)]
        root: PathBuf,
        /// The new save's id, e.g. area-1
        #[arg(long)]
        id: String,
    },
    /// The Force rebalance plan's step 0: a Consular using only powers and
    /// a Guardian with a lightsaber and Force Speed at levels 5, 12 and 20,
    /// and a level 20 Consular using only Force Wave
    Ladder {
        #[command(flatten)]
        run: Run,
    },
}

/// What every staged fight is run with.
#[derive(clap::Args, Debug, Clone)]
pub(crate) struct Run {
    /// Fights per staging, seeds 0 up
    #[arg(long, default_value_t = 5)]
    seeds: u64,
    /// Sim seconds a fight lasts at most
    #[arg(long, default_value_t = 180)]
    seconds: u64,
    /// The saber rules: `ja` or `advanced`
    #[arg(long, default_value = "advanced")]
    rules: String,
    /// Also write the report here (Markdown)
    #[arg(long)]
    out: Option<PathBuf>,
    /// Also write every fight's record here (JSON)
    #[arg(long)]
    facts: Option<PathBuf>,
}

/// A fight `fights` stages: its name, the benchmark whose party fights,
/// the module whose data the arena runs on, what the fight is, and the foes
/// by template (the creatures that module places, `kjk combat roster`).
struct Scene {
    name: &'static str,
    benchmark: &'static str,
    module: &'static str,
    what: &'static str,
    foes: &'static [&'static str],
}

/// The boss fights, then the areas of regular enemies near two of them.
/// An area's group is the kinds its module places most, in about the
/// proportion it places them (`docs/BOSS-BENCHMARKS.md`).
const SCENES: [Scene; 6] = [
    Scene { name: "malak", benchmark: "malak", module: "sta_m45ad", what: "Darth Malak", foes: &["sta_45darthmalak"] },
    Scene { name: "nihilus", benchmark: "nihilus", module: "852nih", what: "Darth Nihilus", foes: &["n_darthnihilu001"] },
    Scene { name: "sion", benchmark: "sion", module: "903mal", what: "Darth Sion", foes: &["n_darthsion001"] },
    Scene { name: "traya", benchmark: "traya", module: "904mal", what: "Darth Traya", foes: &["n_darthtraya001"] },
    Scene {
        name: "ravager",
        benchmark: "nihilus",
        module: "851nih",
        what: "Sith commandos and troopers on the Ravager",
        foes: &["n_sithcmndo004", "n_sithcmndo004", "n_sithcmndo004", "n_sithcmndo004", "g_sithtroop003", "g_sithtroop003"],
    },
    Scene {
        name: "trayus",
        benchmark: "sion",
        module: "903mal",
        what: "Sith assassins and Dark Jedi apprentices in the Trayus Academy",
        foes: &["g_sithass002", "g_sithass002", "g_sithass002", "g_sithass002", "g_dark_app01m001", "g_dark_app01f001"],
    },
];

/// The templates a party member's sheet rides when its own template and
/// the balance verb's Dark Jedi are not in the module: KOTOR 2's Dark Jedi
/// as its Malachor and Ravager modules place them. A module with none of
/// these (Traya's, which places Traya alone) lends its first foe's.
const BODIES: [&str; 2] = ["g_dark_jed01m001", "g_dark_app01m001"];

/// The ladder's levels, each with the group of the game's own K1 enemies
/// both of its characters fight.
const LADDER: [(u8, &[&str]); 3] = [
    (5, &["g_sithtroop01", "g_sithtroop01", "g_sithtroop01"]),
    (12, &["g_sithtroop05", "g_sithtroop05", "g_sithtroop05", "g_darkjedi01"]),
    (20, &["g_darkjedi03", "g_darkjedi03", "g_darkjedi03", "g_sithtroop05", "g_sithtroop05"]),
];

/// The module whose data the ladder's arena runs on.
const LADDER_MODULE: &str = "end_m01aa";

/// The powers a Consular who uses only powers tries, the first ready one
/// first: area harm while it can, then single harm, then holds.
const CONSULAR_POWERS: [u16; 14] = [
    spells::FORCE_POWER_FORCE_STORM,
    spells::FORCE_POWER_FORCE_WAVE,
    spells::FORCE_POWER_DEATH_FIELD,
    spells::FORCE_POWER_LIGHTNING,
    spells::FORCE_POWER_FORCE_WHIRLWIND,
    spells::FORCE_POWER_DRAIN_LIFE,
    spells::FORCE_POWER_KILL,
    spells::FORCE_POWER_CHOKE,
    spells::FORCE_POWER_SHOCK,
    spells::FORCE_POWER_FORCE_PUSH,
    spells::FORCE_POWER_WOUND,
    spells::FORCE_POWER_STASIS,
    spells::FORCE_POWER_STUN,
    spells::FORCE_POWER_FEAR,
];

pub(crate) fn bosses(discovery: &Discovery, verb: &BossVerb) -> ExitCode {
    let result = match verb {
        BossVerb::Sheets { out } => sheets::document(discovery).and_then(|text| match out {
            Some(path) => std::fs::write(path, &text).map_err(|error| format!("{}: {error}", path.display())),
            None => {
                outln!("{text}");
                Ok(())
            }
        }),
        BossVerb::Fights { names, run, drive } => boss_fights(discovery, names, run, drive),
        BossVerb::Ladder { run } => ladder(discovery, run),
        BossVerb::AreaSave {
            from,
            module,
            arrive,
            root,
            id,
        } => area_save::write(discovery, from, module, arrive.as_deref(), (root, id)).map(|lost| {
            outln!("wrote save {id} in {}", root.display());
            lost.iter().for_each(|line| outln!("not brought back: {line}"));
        }),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("combat bosses: {error}");
            ExitCode::FAILURE
        }
    }
}

fn saber_rules(run: &Run) -> Result<SaberRules, String> {
    SaberRules::named(&run.rules).ok_or(format!("--rules {}: ja or advanced", run.rules))
}

/// The drive `--drive` names for a character knowing `powers`.
fn drive_named(name: &str) -> Result<Drive, String> {
    match name {
        "ai" => Ok(Drive::Ai),
        "powers" => Ok(Drive::Powers(CONSULAR_POWERS.to_vec())),
        "saber" => Ok(Drive::SaberSpeed),
        _ => Err(format!("--drive {name}: ai, powers or saber")),
    }
}

/// `kjk combat bosses fights`.
fn boss_fights(discovery: &Discovery, only: &[String], run: &Run, drive: &str) -> Result<(), String> {
    let rules = saber_rules(run)?;
    let lead = drive_named(drive)?;
    let mut installers = Installers::default();
    let mut report = Report::default();
    for scene in &SCENES {
        if !only.is_empty() && !only.iter().any(|wanted| wanted == scene.name) {
            continue;
        }
        let benchmark = party::read(scene.benchmark)?;
        let installer = installers.get(discovery, &benchmark.game)?;
        let boss_level = party::boss_level(&installer, &benchmark.place.module)?;
        let (restored, _) = party::restore(&installer, &boss_level, &benchmark)?;
        let (level, _) = arena_level(discovery, &benchmark.game, scene.module)?;
        let library = level.scripts().ok_or("the arena has no scripts")?;
        let player_level = benchmark
            .party
            .iter()
            .find(|member| member.character.seat == Some(0))
            .map(|member| i32::from(member.character.level))
            .filter(|_| benchmark.game == "tsl");
        let mut heroes = Vec::new();
        for (member, restored) in benchmark.party.iter().zip(&restored) {
            let Some(restored) = restored.filter(|_| member.fights()) else {
                continue;
            };
            let body = [member.character.template.as_str(), carrier(&benchmark.game)]
                .into_iter()
                .chain(BODIES)
                .chain(scene.foes.first().copied())
                .find(|template| !template.is_empty() && library.creature(template).is_some())
                .ok_or(format!("{}: no creature template to carry {}", scene.module, member.label()))?
                .to_string();
            heroes.push(Entrant {
                name: member.label().to_string(),
                template: body,
                sheet: Some(restored.sheet),
                points: Some((restored.fighter.hp, restored.fighter.fp)),
                style: None,
                drive: if member.character.seat.is_some() { lead.clone() } else { Drive::Ai },
            });
        }
        let staged = Staged {
            label: format!("{}, the {} party ({})", scene.what, scene.benchmark, scene.module),
            level,
            heroes,
            foes: scene.foes.iter().map(|template| template_foe(template)).collect(),
            rules,
            cap_ms: run.seconds * 1000,
            pc_level: player_level,
        };
        let names = Names::new(&installer);
        report.add(&staged, &names, &run_all(&staged, run.seeds));
    }
    report.finish(run)
}

/// A foe of the game's own template `template`.
fn template_foe(template: &str) -> Entrant {
    Entrant {
        name: template.to_string(),
        template: template.to_string(),
        sheet: None,
        points: None,
        style: None,
        drive: Drive::Ai,
    }
}

/// `kjk combat bosses ladder`.
fn ladder(discovery: &Discovery, run: &Run) -> Result<(), String> {
    let rules = saber_rules(run)?;
    let mut installers = Installers::default();
    let installer = installers.get(discovery, "k1")?;
    let malak = party::read("malak")?;
    let boss_level = party::boss_level(&installer, &malak.place.module)?;
    let (restored, _) = party::restore(&installer, &boss_level, &malak)?;
    let benchmark_sheet = |template: &str, seat: bool| {
        malak
            .party
            .iter()
            .zip(&restored)
            .find(|(member, _)| if seat { member.character.seat.is_some() } else { member.character.template == template })
            .and_then(|(member, restored)| Some((member.label().to_string(), restored.as_ref()?.sheet)))
            .ok_or(format!("the Malak benchmark has no {template}"))
    };
    let (level, classes) = arena_level(discovery, "k1", LADDER_MODULE)?;
    let library = level.scripts().ok_or("the arena has no scripts")?;
    let classes = classes.ok_or("classes.2da: not read")?;
    let levelled = |text: &str| -> Result<(String, sim::combat::Sheet), String> {
        let Spec::Character(build) = Spec::parse(text)? else {
            return Err(format!("{text}: not a character"));
        };
        let scores = fighters::scores(&classes, fighters::first_class(&build));
        Ok((text.to_string(), fighters::sheet(&build, library, scores)?))
    };
    let names = Names::new(&installer);
    let mut report = Report::default();
    for (at, foes) in LADDER {
        let (consular, guardian) = if at == 20 {
            (benchmark_sheet("p_jolee", false)?, benchmark_sheet("", true)?)
        } else {
            (levelled(&format!("consular:{at}:medium"))?, levelled(&format!("guardian:{at}:medium"))?)
        };
        let mut runs = vec![
            (format!("Consular, level {at}, powers only"), consular.clone(), Drive::Powers(CONSULAR_POWERS.to_vec())),
            (format!("Guardian, level {at}, lightsaber and Force Speed"), guardian, Drive::SaberSpeed),
        ];
        if at == 20 {
            let (name, mut sheet) = consular;
            sheet.powers.insert(spells::FORCE_POWER_FORCE_WAVE);
            runs.push((
                format!("Consular, level {at}, Force Wave only"),
                (name, sheet),
                Drive::Powers(vec![spells::FORCE_POWER_FORCE_WAVE]),
            ));
        }
        for (label, (name, sheet), drive) in runs {
            let staged = Staged {
                label: format!("{label} ({name})"),
                level: level.clone(),
                heroes: vec![Entrant {
                    name,
                    template: carrier("k1").to_string(),
                    sheet: Some(sheet),
                    points: None,
                    style: None,
                    drive,
                }],
                foes: foes.iter().map(|template| template_foe(template)).collect(),
                rules,
                cap_ms: run.seconds * 1000,
                pc_level: None,
            };
            report.add(&staged, &names, &run_all(&staged, run.seeds));
        }
    }
    report.finish(run)
}

/// Every seed of `staged`, on every core, in seed order.
fn run_all(staged: &Staged, seeds: u64) -> Vec<Result<Fought, String>> {
    let next = AtomicUsize::new(0);
    let done = Mutex::new(Vec::new());
    let workers = std::thread::available_parallelism().map_or(4, |n| n.get());
    std::thread::scope(|scope| {
        for _ in 0..workers.min(seeds as usize) {
            scope.spawn(|| {
                loop {
                    let seed = next.fetch_add(1, Ordering::Relaxed) as u64;
                    if seed >= seeds {
                        break;
                    }
                    let fought = fight::fight(staged, seed);
                    if let Ok(mut done) = done.lock() {
                        done.push((seed, fought));
                    }
                }
            });
        }
    });
    let mut done = done.into_inner().unwrap_or_else(|poisoned| poisoned.into_inner());
    done.sort_by_key(|(seed, _)| *seed);
    done.into_iter().map(|(_, fought)| fought).collect()
}

/// The report of every staging run: Markdown and the facts.
#[derive(Default)]
struct Report {
    text: String,
    facts: Vec<serde_json::Value>,
    failed: bool,
}

fn mean(values: impl Iterator<Item = f64>) -> f64 {
    let (sum, count) = values.fold((0.0, 0usize), |(sum, count), value| (sum + value, count + 1));
    if count == 0 { 0.0 } else { sum / count as f64 }
}

/// Whole points of hundredths.
fn whole(hundredths: f64) -> String {
    format!("{:.0}", hundredths / 100.0)
}

impl Report {
    /// One staging's fights.
    fn add(&mut self, staged: &Staged, names: &Names, fights: &[Result<Fought, String>]) {
        let text = &mut self.text;
        let _ = writeln!(text, "\n### {}\n", staged.label);
        let ok: Vec<&Fought> = fights.iter().filter_map(|fought| fought.as_ref().ok()).collect();
        for error in fights.iter().filter_map(|fought| fought.as_ref().err()) {
            let _ = writeln!(text, "A fight could not be staged: {error}.\n");
            self.failed = true;
        }
        if ok.is_empty() {
            return;
        }
        let count = |result: &str| ok.iter().filter(|fought| fought.result == result).count();
        let seconds: Vec<String> = ok.iter().map(|fought| format!("{:.1}", fought.ms as f64 / 1000.0)).collect();
        let _ = writeln!(
            text,
            "{} fights were run. The heroes won {}, lost {}, and {} ended with both sides down. {} reached the time cap of {} seconds. The fights lasted {} seconds (seed 0 first), {:.1} seconds on average.",
            ok.len(),
            count("won"),
            count("lost"),
            count("both"),
            count("time"),
            staged.cap_ms / 1000,
            seconds.join(", "),
            mean(ok.iter().map(|fought| fought.ms as f64 / 1000.0)),
        );
        let fighters = ok[0].fighters.len();
        for at in 0..fighters {
            let records: Vec<&fight::Record> = ok.iter().map(|fought| &fought.fighters[at]).collect();
            let first = records[0];
            let side = if first.hero { "hero" } else { "foe" };
            let bar = if first.force_user { "Force points" } else { "Stamina" };
            let died = records.iter().filter(|record| record.died_ms.is_some()).count();
            let _ = writeln!(
                text,
                "\n**{}** ({side}). The bar holds {} {bar}. On average the character started with {} and ended with {}, and the least it had was {}. It started with {} hit points and ended with {} on average. It died in {died} of {} fights.",
                first.name,
                first.pool,
                whole(mean(records.iter().map(|r| f64::from(r.fp_start)))),
                whole(mean(records.iter().map(|r| f64::from(r.fp_end)))),
                whole(mean(records.iter().map(|r| f64::from(r.fp_least)))),
                whole(mean(records.iter().map(|r| f64::from(r.hp_start)))),
                whole(mean(records.iter().map(|r| f64::from(r.hp_end)))),
                records.len(),
            );
            let mut rows: BTreeMap<String, (f64, f64, f64)> = BTreeMap::new();
            for record in &records {
                for (row, uses) in &record.uses {
                    rows.entry(fight::power_key(*row)).or_default().0 += f64::from(*uses);
                }
                for (row, spent) in &record.spent {
                    rows.entry(fight::power_key(*row)).or_default().1 += *spent as f64;
                }
                for (key, damage) in &record.damage {
                    rows.entry(key.clone()).or_default().2 += *damage as f64;
                }
            }
            let n = records.len() as f64;
            let first_15 = mean(records.iter().map(|r| r.used_at.iter().filter(|&&ms| ms <= 15_000).count() as f64));
            let gap = mean(records.iter().map(|r| longest_gap(&r.used_at, 15_000) as f64 / 1000.0));
            let uses = mean(records.iter().map(|r| r.used_at.len() as f64));
            if uses > 0.0 {
                let _ = writeln!(
                    text,
                    "It used {uses:.1} powers a fight on average, {first_15:.1} of them in the first 15 seconds. After the first 15 seconds the longest wait between two uses was {gap:.1} seconds on average. Force points that fell without a power (specials, jumps) came to {} a fight.",
                    whole(mean(records.iter().map(|r| r.other_spent as f64))),
                );
            }
            let mut items: BTreeMap<u16, u32> = BTreeMap::new();
            for record in &records {
                for (row, count) in &record.items {
                    *items.entry(*row).or_default() += count;
                }
            }
            if !items.is_empty() {
                let used: Vec<String> = items
                    .iter()
                    .map(|(row, count)| format!("{} ({row}) {:.1} times", names.power(*row), f64::from(*count) / records.len() as f64))
                    .collect();
                let _ = writeln!(text, "It used these items a fight on average: {}.", used.join(", "));
            }
            if rows.is_empty() {
                continue;
            }
            let _ = writeln!(text, "\n| What | Uses a fight | Force points spent a fight | Damage dealt a fight |\n|---|---|---|---|");
            for (key, (uses, spent, damage)) in rows {
                let what = match (key.parse::<u16>(), key.strip_prefix("item ").and_then(|row| row.parse::<u16>().ok())) {
                    (Ok(row), _) => format!("{} ({row})", names.power(row)),
                    (_, Some(row)) => format!("Item: {} ({row})", names.power(row)),
                    _ if key == "weapon" => "Weapon".into(),
                    _ => "Other harm".into(),
                };
                let (uses, spent) = if key.parse::<u16>().is_ok() {
                    (format!("{:.1}", uses / n), whole(spent / n))
                } else {
                    ("-".to_string(), "-".to_string())
                };
                let _ = writeln!(text, "| {what} | {uses} | {spent} | {} |", whole(damage / n));
            }
        }
        self.facts.push(serde_json::json!({
            "staging": staged.label,
            "fights": ok,
        }));
    }

    /// Prints the report and writes it and the facts where asked.
    fn finish(self, run: &Run) -> Result<(), String> {
        outln!("{}", self.text);
        if let Some(path) = &run.out {
            std::fs::write(path, &self.text).map_err(|error| format!("{}: {error}", path.display()))?;
        }
        if let Some(path) = &run.facts {
            let json = serde_json::to_string_pretty(&self.facts).map_err(|error| error.to_string())?;
            std::fs::write(path, json).map_err(|error| format!("{}: {error}", path.display()))?;
        }
        if self.failed {
            return Err("a fight could not be staged".into());
        }
        Ok(())
    }
}

/// The longest time (ms) between two uses after `from`, counting from
/// `from` to the first use after it.
fn longest_gap(used_at: &[u64], from: u64) -> u64 {
    let mut last = from;
    let mut longest = 0;
    for &at in used_at.iter().filter(|&&at| at > from) {
        longest = longest.max(at - last);
        last = at;
    }
    longest
}
