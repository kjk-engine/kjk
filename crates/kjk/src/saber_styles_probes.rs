//! Form Zero, the sample mod in `samples/mods/form-zero` (`kjk sim probes
//! --only "saber styles"`). The mod declares in `styles/form-zero.toml` one
//! lightsaber style, a variant of the medium style that the player and the
//! Sith fight in. A character in it deals 90% of the medium style's damage,
//! takes 110% of its time for each swing and spends 80% of its block
//! points on each block.
//!
//! The group runs the sim's checks of mod styles first
//! (`::sim_probes::trace::style_probes`). Those duels need no game data. The checks
//! that follow load the mod as a `mod_folder` layer over the clean KOTOR 2
//! install, with the install's `override` folder and the Workshop left
//! out, at a guard in Telos station's residential module (`202tel`). They
//! show that the level's script library has the style, that the level's
//! digest differs without the mod, that a save made with the mod loads,
//! and that `kjk mod check` refuses bad style files. Without a KOTOR 2
//! install those checks are skipped and say so.
//!
//! A mod style takes effect only on a machine with Movie Duels' skeletons,
//! because its stance set is a copy of a Movie Duels set. The check
//! `stance_set` shows the player in the style's set where Movie Duels is
//! installed, and is skipped where it is not.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use sim::combat::saber::{SaberRules, Style};
use sim::probe::{Checks, check};
use vfs::Discovery;

use crate::cli_mod::{OutputFormat, exec_check};
use crate::sample_mods::{
    Scratch, copy_dir, samples, saved_and_loaded, scratch, stepped, world, write_files,
};
use crate::scenes::{Stage, seat0};

/// A KOTOR 2 module and the creature the player faces there.
const STAGE: (&str, &str) = ("202tel", "guard");

/// The style the sample declares.
const ID: &str = "form_zero";

/// The clean KOTOR 2 install with the mod, and the stage.
struct Styled {
    discovery: Discovery,
    scratch: Scratch,
    stage: Stage,
    target: usize,
}

type Case = fn(&Styled) -> Result<String, String>;

const CASES: [(&str, Case); 5] = [
    ("library", library),
    ("stance_set", stance_set),
    ("digest", digest),
    ("save_and_load", save_and_load),
    ("mod_check", mod_check),
];

pub fn probes() -> Checks {
    let mut checks = ::sim_probes::trace::style_probes::probes();
    let data = open();
    checks.extend(CASES.iter().map(|&(name, case)| {
        let result = match &data {
            None => Ok("no KOTOR 2 install: skipped".into()),
            Some(Err(why)) => Err(why.clone()),
            Some(Ok(data)) => case(data),
        };
        (name, result)
    }));
    checks
}

/// The sample mod's folder in the repository.
fn mod_dir() -> PathBuf {
    samples().join("form-zero")
}

/// The stage of `202tel` with the mod folder `folder`.
fn stage(discovery: &Discovery, folder: &Path) -> Result<Stage, String> {
    let loaded = crate::sample_mods::profile("saber-styles-probe", &[("form-zero", folder)])?;
    let (module, tag) = STAGE;
    Stage::new_with_profile(discovery, "tsl", module, &[tag.to_string()], Some(&loaded))
}

/// The data every check reads, or `None` without a KOTOR 2 install.
fn open() -> Option<Result<Styled, String>> {
    let discovery = kjk_game::discover();
    discovery.get(vfs::Game::Kotor2)?;
    Some((|| {
        let stage = stage(&discovery, &mod_dir())?;
        let (module, tag) = STAGE;
        let target = stage.creature(tag).ok_or(format!("no {tag} in {module}"))?;
        Ok(Styled {
            discovery,
            scratch: scratch("saber-styles"),
            stage,
            target,
        })
    })())
}

/// The level's script library has the mod's one style, a variant of the
/// medium style with the sample's three multipliers and rows.
fn library(data: &Styled) -> Result<String, String> {
    let library = data.stage.level.scripts().ok_or("no scripts")?;
    let styles = library.styles().styles();
    let right = match styles {
        [style] => {
            style.id == ID
                && style.base == Style::Medium
                && style.skeleton == "_humanoid_kotor"
                && (
                    style.moves.damage_permille,
                    style.moves.swing_time_permille,
                    style.moves.block_cost_permille,
                ) == (900, 1100, 800)
                && style.who.player
                && style.who.tags == ["*sith*"]
        }
        _ => false,
    };
    check(right, format!("the library's styles {styles:?}"))
}

/// Where Movie Duels is installed, the level has the style's stance set,
/// named `_humanoid_kotor+form_zero`, and the player's character stands in
/// it under the Advanced rules. Without Movie Duels the level has no stance
/// sets, the style binds no character, and the check is skipped.
fn stance_set(data: &Styled) -> Result<String, String> {
    let Some(sets) = data
        .stage
        .level
        .anims()
        .stances()
        .filter(|sets| !sets.is_empty())
    else {
        return Ok("no Movie Duels skeletons on this machine: skipped".into());
    };
    let name = format!("_humanoid_kotor+{ID}");
    let number = sets
        .ids()
        .iter()
        .position(|(set, _)| *set == name)
        .map(|at| at + 1);
    let start = data
        .stage
        .scene(data.target, 160.0, sim::combat::Sheet::dev_jedi())
        .ok_or("no scene")?;
    // Stance sets play under the Advanced rules alone.
    let mut world = world(&data.stage, &start)?;
    world.set_saber_rules(SaberRules::DuelAdvanced);
    let start = world.snapshot();
    let stands = crate::scenes::fighter(&start, seat0(&start)).stance_set;
    let bound = data.stage.level.styles().len();
    check(
        number.is_some_and(|number| usize::from(stands) == number) && bound == 1,
        format!(
            "the set {name} is number {number:?}; the player stands in set {stands}; {bound} style(s) bound"
        ),
    )
}

/// The first 8 bytes of `digest` in hexadecimal.
fn hex(digest: &[u8; 32]) -> String {
    digest[..8]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The level's digest with the mod differs from its digest with a copy of
/// the mod that has no `styles` folder. Co-op peers compare this digest, so
/// two machines with different styles do not join.
fn digest(data: &Styled) -> Result<String, String> {
    let copy = data.scratch.path().join("form-zero-without-styles");
    copy_dir(&mod_dir(), &copy).map_err(|e| format!("copying the mod: {e}"))?;
    std::fs::remove_dir_all(copy.join("styles")).map_err(|e| format!("removing styles: {e}"))?;
    let without = stage(&data.discovery, &copy)?;
    let styles = |stage: &Stage| {
        stage
            .level
            .scripts()
            .map(|library| library.styles().styles().len())
    };
    let (with_digest, without_digest) = (data.stage.level.digest(), without.level.digest());
    check(
        with_digest != without_digest && styles(&without) == Some(0),
        format!(
            "digest with styles {}, without {}; styles without the folder {:?}",
            hex(&with_digest),
            hex(&without_digest),
            styles(&without)
        ),
    )
}

/// The player swings a lit lightsaber at the guard. A save made 1.5
/// seconds in is written, read back and loaded. The loaded game goes on as
/// the game that was never saved does, and its level still has the style.
fn save_and_load(data: &Styled) -> Result<String, String> {
    let stage = &data.stage;
    let mut sheet = sim::combat::Sheet::dev_jedi();
    sheet.flags |= sim::combat::sheet::flags::IMMORTAL | sim::combat::sheet::flags::TSL;
    let start = stage.scene(data.target, 60.0, sheet).ok_or("no scene")?;
    let mut swing = |_: u64| (sim::buttons::ATTACK, 0, 0);
    let mut world = world(stage, &start)?;
    let begun = start.time_ms;
    let before = stepped(
        stage,
        &mut world,
        start.clone(),
        (begun, 1500),
        (data.target, &mut swing),
    );
    let saved_at = before.last().ok_or("no steps")?.clone();
    let (loaded, mut reloaded) = saved_and_loaded(stage, &world, &saved_at)?;
    let on = (begun, 3000);
    let unbroken = stepped(
        stage,
        &mut world,
        saved_at.clone(),
        on,
        (data.target, &mut swing),
    );
    let after = stepped(
        stage,
        &mut reloaded,
        loaded.snapshot.clone(),
        on,
        (data.target, &mut swing),
    );
    let same = !after.is_empty() && after == unbroken;
    let kept = stage
        .level
        .scripts()
        .is_some_and(|library| !library.styles().is_empty());
    check(
        same && kept,
        format!(
            "after the load {} steps, the same as without the save {same}; the level keeps the style {kept}",
            after.len()
        ),
    )
}

/// The style files `kjk mod check` is given: a name, the text of
/// `styles/form-zero.toml`, and the words its refusal must contain (`None`
/// for a file it passes with `--strict`).
const FILES: [(&str, &str, Option<&str>); 12] = [
    (
        "sample",
        "[[style]]\nid = \"form_zero\"\nbase = \"medium\"\nskeleton = \"_humanoid_kotor\"\n\
         damage_permille = 900\nswing_time_permille = 1100\nblock_cost_permille = 800\n\
         who = { player = true, tags = [\"*sith*\"] }\n",
        None,
    ),
    (
        "unknown base",
        "[[style]]\nid = \"form_zero\"\nbase = \"wild\"\nskeleton = \"_humanoid_kotor\"\n\
         who = { player = true }\n",
        Some("the base style `wild` is not one of"),
    ),
    (
        "damage too low",
        "[[style]]\nid = \"form_zero\"\nbase = \"medium\"\nskeleton = \"_humanoid_kotor\"\n\
         damage_permille = 499\nwho = { player = true }\n",
        Some("`damage_permille` must be a whole number from 500 to 2000"),
    ),
    (
        "swing time too high",
        "[[style]]\nid = \"form_zero\"\nbase = \"medium\"\nskeleton = \"_humanoid_kotor\"\n\
         swing_time_permille = 2001\nwho = { player = true }\n",
        Some("`swing_time_permille` must be a whole number from 500 to 2000"),
    ),
    (
        "block cost not a number",
        "[[style]]\nid = \"form_zero\"\nbase = \"medium\"\nskeleton = \"_humanoid_kotor\"\n\
         block_cost_permille = \"less\"\nwho = { player = true }\n",
        Some("`block_cost_permille` must be a whole number"),
    ),
    (
        "sequences",
        "[[style]]\nid = \"form_zero\"\nbase = \"medium\"\nskeleton = \"_humanoid_kotor\"\n\
         sequences = { stance = \"BOTH_STAND1\" }\nwho = { player = true }\n",
        Some("`sequences` is not supported yet"),
    ),
    (
        "unknown key",
        "[[style]]\nid = \"form_zero\"\nbase = \"medium\"\nskeleton = \"_humanoid_kotor\"\n\
         speed = 2\nwho = { player = true }\n",
        Some("unknown key `speed`"),
    ),
    (
        "bad id",
        "[[style]]\nid = \"Form Zero\"\nbase = \"medium\"\nskeleton = \"_humanoid_kotor\"\n\
         who = { player = true }\n",
        Some("may hold only lower-case letters"),
    ),
    (
        "who names no one",
        "[[style]]\nid = \"form_zero\"\nbase = \"medium\"\nskeleton = \"_humanoid_kotor\"\n\
         who = { player = false }\n",
        Some("`who` names no character"),
    ),
    (
        "unknown who key",
        "[[style]]\nid = \"form_zero\"\nbase = \"medium\"\nskeleton = \"_humanoid_kotor\"\n\
         who = { class = \"jedi\" }\n",
        Some("unknown key `class` in `who`"),
    ),
    (
        "empty template",
        "[[style]]\nid = \"form_zero\"\nbase = \"medium\"\nskeleton = \"_humanoid_kotor\"\n\
         who = { templates = [\"\"] }\n",
        Some("`who.templates` must be a list of non-empty strings"),
    ),
    (
        "blank tag",
        "[[style]]\nid = \"form_zero\"\nbase = \"medium\"\nskeleton = \"_humanoid_kotor\"\n\
         who = { player = true, tags = [\"  \"] }\n",
        Some("`who.tags` must be a list of non-empty strings"),
    ),
];

/// `kjk mod check --strict` passes the sample's style file and refuses each
/// bad one in `FILES`. A profile in which a second mod declares a style
/// with the same ID passes with a warning about the conflict, and fails
/// with `--strict`.
fn mod_check(data: &Styled) -> Result<String, String> {
    let mut wrong = Vec::new();
    for (name, text, refusal) in FILES {
        let folder = data
            .scratch
            .path()
            .join(format!("check-{}", name.replace(' ', "-")));
        copy_dir(&mod_dir(), &folder).map_err(|e| format!("copying the mod: {e}"))?;
        write_files(&folder, &[("styles/form-zero.toml", text)])?;
        let (code, out) = exec_check(&folder, OutputFormat::Text, refusal.is_none());
        let right = match refusal {
            None => code == ExitCode::SUCCESS,
            Some(words) => code != ExitCode::SUCCESS && out.contains(words),
        };
        if !right {
            wrong.push(format!("{name}: {out}"));
        }
    }
    let second = data.scratch.path().join("form-zero-2");
    write_files(
        &second,
        &[
            (
                "mod.toml",
                "[mod]\nid = \"form-zero-2\"\nname = \"Form Zero 2\"\nversion = \"0.1.0\"\n\
                 game = \"tsl\"\ntier = 1\nengine_api = \"0.1\"\n\n[capabilities]\nstyles = true\n",
            ),
            (
                "styles/form-zero.toml",
                "[[style]]\nid = \"form_zero\"\nbase = \"strong\"\nskeleton = \"_humanoid_kotor\"\n\
                 who = { player = true }\n",
            ),
        ],
    )?;
    let profile = data.scratch.path().join("conflict.toml");
    let layers = format!(
        "name = \"conflict\"\ngame = \"tsl\"\n\n[[layers]]\nname = \"base\"\nkind = \"install\"\n\n\
         [[layers]]\nname = \"form-zero\"\nkind = \"mod_folder\"\npath = {:?}\n\n\
         [[layers]]\nname = \"form-zero-2\"\nkind = \"mod_folder\"\npath = {:?}\n",
        mod_dir().display().to_string(),
        second.display().to_string()
    );
    std::fs::write(&profile, layers).map_err(|e| format!("{}: {e}", profile.display()))?;
    let (loose, warned) = exec_check(&profile, OutputFormat::Text, false);
    let (strict, _) = exec_check(&profile, OutputFormat::Text, true);
    let conflict = loose == ExitCode::SUCCESS
        && warned.contains("declared by form-zero and by form-zero-2")
        && strict != ExitCode::SUCCESS;
    if !conflict {
        wrong.push(format!("conflict: {warned}"));
    }
    check(
        wrong.is_empty(),
        format!(
            "{} files and one conflict checked; wrong: {wrong:?}",
            FILES.len()
        ),
    )
}
