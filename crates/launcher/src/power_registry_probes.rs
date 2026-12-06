//! Storm Bolt, the sample mod in `samples/mods/storm-bolt` (`kjk sim probes
//! --only "power registry"`). The mod adds one `spells.2da` row and declares
//! in `powers/storm-bolt.toml` that the row casts as Force Lightning at
//! level 2. The checks show that the engine casts the row as it casts Force
//! Lightning, for a player and for an enemy, and that `kjk mod check`
//! refuses bad power files.
//!
//! The mod is loaded as a `mod_folder` layer over the clean KOTOR 2 install,
//! with the install's `override` folder and the Workshop left out. Storm
//! Bolt has no impact script, so the engine's own lightning deals its
//! damage. A second layer, written by the probes into a scratch folder,
//! clears Force Lightning's impact script, so that the first-party power it
//! is compared with is cast by the engine's own lightning too.
//!
//! Without a KOTOR 2 install every check is skipped and says so.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use sim::combat::ai::{self, Cast};
use sim::combat::choose;
use sim::combat::force::{self, Power, Shapes};
use sim::combat::sheet::Rows;
use sim::probe::{Checks, check};
use vfs::Discovery;

use crate::cli_mod::{OutputFormat, exec_check};
use crate::sample_mods::{
    SAMPLES, Scratch, by_id, caster, copy_dir, row_cost, saved_and_loaded, scene_start, scratch,
    spells_row, stepped, vitality, world, write_files,
};
use crate::scenes::{Stage, seat0};

/// The label of the mod's row, and of the first-party row it is compared
/// with.
const LABEL: &str = "STORM_BOLT";
const LIGHTNING: &str = "FORCE_POWER_LIGHTNING";

/// The shape and level the mod declares for its row.
const SHAPE: (Power, u8) = (Power::Lightning, 2);

/// A KOTOR 2 module and the creature the power is cast at there.
const STAGE: (&str, &str) = ("202tel", "guard");

/// How long the power button is held in a cast, and how long a cast scene
/// runs. The hold is shorter than one use of a lightning power
/// (`force.channel.run_ms`), so a cast spends the row's cost once.
const HOLD_MS: u64 = 400;
const CAST_MS: u64 = 1500;

/// The scratch layer that clears Force Lightning's impact script.
const PLAIN_LIGHTNING: [(&str, &str); 2] = [
    (
        "mod.toml",
        "[mod]\nid = \"plain-lightning\"\nname = \"Plain Lightning\"\nversion = \"0.1.0\"\n\
         game = \"tsl\"\ntier = 1\nengine_api = \"0.1\"\n\n[capabilities]\nrecords = true\n",
    ),
    (
        "records/spells.rec.toml",
        "[[records]]\nrecord = \"tsl:2da/spells/FORCE_POWER_LIGHTNING\"\n\n\
         [records.fields]\nimpactscript = { clear = true }\n",
    ),
];

/// The clean KOTOR 2 install with the scratch layer and the mod, the stage
/// the power is cast on, and the two rows.
struct Registry {
    discovery: Discovery,
    /// The folder of the probes' own layers and copies, deleted when the
    /// data is dropped.
    scratch: Scratch,
    stage: Stage,
    target: usize,
    row: u16,
    lightning: u16,
}

type Case = fn(&Registry) -> Result<String, String>;

const CASES: [(&str, Case); 7] = [
    ("shape", shape),
    ("cast", cast),
    ("enemy_reads", enemy_reads),
    ("enemy_casts", enemy_casts),
    ("save_and_load", save_and_load),
    ("digest", digest),
    ("mod_check", mod_check),
];

pub fn probes() -> Checks {
    let data = open();
    CASES
        .iter()
        .map(|&(name, case)| {
            let result = match &data {
                None => Ok("no KOTOR 2 install: skipped".into()),
                Some(Err(why)) => Err(why.clone()),
                Some(Ok(data)) => case(data),
            };
            (name, result)
        })
        .collect()
}

/// The sample mod's folder in the repository.
fn mod_dir() -> PathBuf {
    Path::new(SAMPLES).join("storm-bolt")
}

/// The stage of `202tel` with the scratch layer under `scratch` and the mod
/// folder `folder`.
fn stage(
    discovery: &Discovery,
    scratch: &Path,
    folder: &Path,
) -> Result<(Stage, u16, u16), String> {
    let plain = scratch.join("plain-lightning");
    write_files(&plain, &PLAIN_LIGHTNING)?;
    let layers = [("plain-lightning", plain.as_path()), ("storm-bolt", folder)];
    let loaded = crate::sample_mods::profile("power-registry-probe", &layers)?;
    let resolver = crate::sample_mods::resolver(discovery, &loaded)?;
    let (row, lightning) = (
        spells_row(&resolver, LABEL)?,
        spells_row(&resolver, LIGHTNING)?,
    );
    let (module, tag) = STAGE;
    let stage =
        Stage::new_with_profile(discovery, "tsl", module, &[tag.to_string()], Some(&loaded))?;
    Ok((stage, row, lightning))
}

/// The data every check reads, or `None` without a KOTOR 2 install.
fn open() -> Option<Result<Registry, String>> {
    let discovery = kjk_game::discover();
    discovery.get(vfs::Game::Kotor2)?;
    Some((|| {
        let scratch = scratch("power-registry");
        let (stage, row, lightning) = self::stage(&discovery, scratch.path(), &mod_dir())?;
        let (module, tag) = STAGE;
        let target = stage.creature(tag).ok_or(format!("no {tag} in {module}"))?;
        Ok(Registry {
            discovery,
            scratch,
            stage,
            target,
            row,
            lightning,
        })
    })())
}

/// The level's script library, and its table of shapes.
fn library(data: &Registry) -> Result<&sim::script::Library, String> {
    data.stage
        .level
        .scripts()
        .map(|library| &**library)
        .ok_or("no scripts".into())
}

/// The mod's row is past KOTOR 2's own rows, has no first-party shape, and
/// casts as Force Lightning at level 2 through the level's table.
fn shape(data: &Registry) -> Result<String, String> {
    let shapes = library(data)?.shapes();
    let got = shapes.of_row(data.row);
    let past_own = data.row >= rules::rows::Table::Spells.kotor2_rows();
    let first_party = force::of_row(data.row);
    check(
        got == Some(SHAPE) && past_own && first_party.is_none() && shapes.rows().len() == 1,
        format!(
            "{LABEL} at row {} casts as {got:?}; its first-party shape {first_party:?}; the table {:?}",
            data.row,
            shapes.rows()
        ),
    )
}

/// The power button pressed with `row` selected for the first `hold_ms`.
fn press(row: u16, hold_ms: u64) -> impl FnMut(u64) -> (u16, u16, i8) {
    move |ms| {
        (
            if ms < hold_ms {
                sim::buttons::FORCE_POWER
            } else {
                0
            },
            row,
            0,
        )
    }
}

/// What a player's cast of a row did to the target and the caster.
#[derive(Debug, PartialEq)]
struct Seen {
    /// The target's vitality lost (hundredths).
    damage: i32,
    /// The row's own cast animations the caster acted out, in order.
    acts: Vec<u16>,
    /// The channels the caster ran, each with its power, its level, and its
    /// first and last millisecond after the start. The caster's lightning
    /// animation is picked from the channel's power.
    channels: Vec<(Power, u8, u64, u64)>,
    /// The Force points the caster spent (hundredths).
    spent: i32,
}

/// A player who knows only `row` holds the power button with it selected
/// for `HOLD_MS`, from the same start as every other cast.
fn seen(data: &Registry, row: u16) -> Result<(Seen, bool), String> {
    let start = scene_start(&data.stage, data.target, caster(row), |_| {})?;
    let me = seat0(&start);
    let target = start.entities[data.target].id;
    let run = data
        .stage
        .run(&start, data.target, CAST_MS, &mut press(row, HOLD_MS));
    let mut acts: Vec<u16> = Vec::new();
    let mut channels: Vec<(Power, u8, u64, u64)> = Vec::new();
    let mut lowest_fp = crate::scenes::fighter(&start, me).fp;
    for snapshot in &run.snapshots {
        if let Some(mine) = snapshot.entities[me].fighter {
            lowest_fp = lowest_fp.min(mine.fp);
            if let Some(acting) = mine
                .acting
                .filter(|acting| acts.last() != Some(&acting.animation))
            {
                acts.push(acting.animation);
            }
            if let Some(channel) = mine.force.channel {
                let ms = snapshot.time_ms - start.time_ms;
                match channels.last_mut() {
                    Some(last) if (last.0, last.1) == (channel.power, channel.level) => last.3 = ms,
                    _ => channels.push((channel.power, channel.level, ms, ms)),
                }
            }
        }
    }
    let hp = vitality(&run.snapshots, target);
    let before = by_id(&start, target)
        .and_then(|entity| entity.fighter)
        .map_or(0, |f| f.hp);
    let seen = Seen {
        damage: before - hp.last().copied().unwrap_or(before),
        acts,
        channels,
        spent: crate::scenes::fighter(&start, me).fp - lowest_fp,
    };
    Ok((seen, run.replayed))
}

/// A player's cast of the mod's row deals the same damage to the target,
/// runs the same channel and acts out the same animations as a cast of
/// Force Lightning from the same start. Each spends its own row's cost: 15 Force points for Storm Bolt and
/// 20 for Force Lightning.
fn cast(data: &Registry) -> Result<String, String> {
    let (storm, storm_replayed) = seen(data, data.row)?;
    let (lightning, lightning_replayed) = seen(data, data.lightning)?;
    let paid = |seen: &Seen, row: u16| (seen.spent - row_cost(&data.stage, row)).abs() <= 100;
    let same = (&storm.acts, &storm.channels, storm.damage)
        == (&lightning.acts, &lightning.channels, lightning.damage);
    check(
        same && storm.damage > 0
            && storm
                .channels
                .first()
                .is_some_and(|channel| (channel.0, channel.1) == SHAPE)
            && paid(&storm, data.row)
            && paid(&lightning, data.lightning)
            && storm_replayed
            && lightning_replayed,
        format!(
            "Storm Bolt {storm:?} (cost {}); Force Lightning {lightning:?} (cost {}); replayed {storm_replayed} {lightning_replayed}",
            row_cost(&data.stage, data.row),
            row_cost(&data.stage, data.lightning)
        ),
    )
}

/// The enemy's chooser reads the mod's row as it reads Force Lightning: the
/// same kind of power, the same reach, and the same cast, a held lightning
/// button.
fn enemy_reads(data: &Registry) -> Result<String, String> {
    let library = library(data)?;
    let shapes = Shapes::of(Some(library));
    let scripted = |row: u16| force::scripted(Some(library), row).then(|| library.spell(row));
    let book = &rules::DEFAULTS;
    let read = |row: u16| {
        let sheet = caster(row);
        let fighter = sim::combat::Fighter::of(&sheet);
        let free = |_: u16| Some(0);
        (
            choose::kind_of_with_rules(row, library.spell_facts(row), book),
            ai::power_reach_with_rules(row, &scripted, shapes, book),
            ai::power_cast_with_rules(row, &sheet, &fighter, &free, (&scripted, shapes), book),
            choose::highest_known(
                row,
                &sheet.powers,
                Some(&library.classes().prerequisites),
                shapes,
            ),
        )
    };
    let (storm, lightning) = (read(data.row), read(data.lightning));
    let held = matches!(storm.2, Some(Cast::Hold(sim::buttons::FORCE_LIGHTNING, _)));
    check(
        storm == lightning && held && storm.3,
        format!(
            "Storm Bolt (kind, reach, cast, highest known) {storm:?}; Force Lightning {lightning:?}"
        ),
    )
}

/// An enemy Jedi who knows only the mod's row channels lightning at level 2
/// at the player within 20 seconds, and the player loses vitality.
fn enemy_casts(data: &Registry) -> Result<String, String> {
    let mut player = caster(data.row);
    player.powers = Rows::default();
    let mut start = scene_start(&data.stage, data.target, player, |enemy| {
        enemy.powers = Rows::default().with(data.row);
        enemy.max_fp = enemy.max_fp.max(100);
    })?;
    let time = start.time_ms;
    if let Some(theirs) = start.entities[data.target].fighter.as_mut() {
        theirs.mind.cast_after = time;
        theirs.fp = theirs.fp.max(10_000);
    }
    let me = seat0(&start);
    let run = data
        .stage
        .run(&start, data.target, 20_000, &mut |_| (0, 0, 0));
    let channelled = run.snapshots.iter().find_map(|snapshot| {
        let channel = snapshot.entities[data.target].fighter?.force.channel?;
        Some((snapshot.time_ms - time, channel.power, channel.level))
    });
    let me_id = start.entities[me].id;
    let hp = vitality(&run.snapshots, me_id);
    let hurt = hp
        .first()
        .zip(hp.last())
        .is_some_and(|(first, last)| last < first);
    check(
        channelled.is_some_and(|(_, power, level)| (power, level) == SHAPE) && hurt,
        format!(
            "the enemy's first channel (ms, power, level) {channelled:?}; the player hurt {hurt}"
        ),
    )
}

/// The player channels the mod's row at the target. A save made in the
/// middle of the channel is written, read back and loaded. The loaded game
/// goes on as the game that was never saved does: the channel runs on as
/// the mod's row, and the target keeps losing vitality.
fn save_and_load(data: &Registry) -> Result<String, String> {
    let stage = &data.stage;
    let start = scene_start(&data.stage, data.target, caster(data.row), |_| {})?;
    let target = start.entities[data.target].id;
    let me = seat0(&start);
    let mut press = press(data.row, 2000);
    let mut world = world(stage, &start)?;
    let begun = start.time_ms;
    let before = stepped(
        stage,
        &mut world,
        start.clone(),
        (begun, 300),
        (data.target, &mut press),
    );
    let saved_at = before.last().ok_or("no steps")?.clone();
    let channel = saved_at.entities[me].fighter.and_then(|f| f.force.channel);
    let (loaded, mut reloaded) = saved_and_loaded(stage, &world, &saved_at)?;
    let knows = loaded.snapshot.entities[me]
        .sheet
        .is_some_and(|sheet| sheet.powers.has(data.row));
    let on = (begun, 1500);
    let unbroken = stepped(
        stage,
        &mut world,
        saved_at.clone(),
        on,
        (data.target, &mut press),
    );
    let after = stepped(
        stage,
        &mut reloaded,
        loaded.snapshot.clone(),
        on,
        (data.target, &mut press),
    );
    let (unbroken, after) = (vitality(&unbroken, target), vitality(&after, target));
    let hurt = after
        .first()
        .zip(after.last())
        .is_some_and(|(first, last)| last < first);
    check(
        channel.is_some_and(|channel| (channel.power, channel.level) == SHAPE)
            && knows
            && !after.is_empty()
            && after == unbroken
            && hurt,
        format!(
            "saved during the channel {channel:?}; the loaded player knows the row {knows}; after the load the target went from {:?} to {:?}, without the save from {:?} to {:?}",
            after.first(),
            after.last(),
            unbroken.first(),
            unbroken.last()
        ),
    )
}

/// The level's digest with the mod differs from its digest with a copy of
/// the mod that has no `powers` folder. Co-op peers compare this digest, so
/// two machines whose mods shape rows differently do not join.
fn digest(data: &Registry) -> Result<String, String> {
    let copy = data.scratch.path().join("storm-bolt-without-powers");
    copy_dir(&mod_dir(), &copy).map_err(|e| format!("copying the mod: {e}"))?;
    std::fs::remove_dir_all(copy.join("powers")).map_err(|e| format!("removing powers: {e}"))?;
    let (without, ..) = stage(&data.discovery, &data.scratch.path().join("without"), &copy)?;
    let shapes = |stage: &Stage| {
        stage
            .level
            .scripts()
            .map(|library| library.shapes().rows().len())
    };
    let (with_digest, without_digest) = (data.stage.level.digest(), without.level.digest());
    check(
        with_digest != without_digest && shapes(&without) == Some(0),
        format!(
            "digest with powers {}, without {}; mod shapes without powers {:?}",
            hex(&with_digest),
            hex(&without_digest),
            shapes(&without)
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

/// The power files `kjk mod check` is given: a name, the text of
/// `powers/storm-bolt.toml`, whether the check is strict, and the words its
/// refusal must contain (`None` for a file it passes).
const FILES: [(&str, &str, bool, Option<&str>); 9] = [
    (
        "sample",
        "[[power]]\nrow = \"STORM_BOLT\"\nshape = \"lightning\"\nlevel = 2\n",
        true,
        None,
    ),
    (
        "unknown shape",
        "[[power]]\nrow = \"STORM_BOLT\"\nshape = \"thunder\"\nlevel = 2\n",
        false,
        Some("unknown shape `thunder`"),
    ),
    (
        "scripted",
        "[[power]]\nrow = \"STORM_BOLT\"\nshape = \"scripted\"\nlevel = 1\n",
        false,
        Some("unknown shape `scripted`"),
    ),
    (
        "refused shape",
        "[[power]]\nrow = \"STORM_BOLT\"\nshape = \"stun\"\nlevel = 1\n",
        false,
        Some("cannot take the shape `stun`"),
    ),
    (
        "level 4",
        "[[power]]\nrow = \"STORM_BOLT\"\nshape = \"lightning\"\nlevel = 4\n",
        false,
        Some("must be 1, 2 or 3"),
    ),
    (
        "level 0",
        "[[power]]\nrow = \"STORM_BOLT\"\nshape = \"lightning\"\nlevel = 0\n",
        false,
        Some("must be 1, 2 or 3"),
    ),
    (
        "first-party row",
        "[[power]]\nrow = \"FORCE_POWER_LIGHTNING\"\nshape = \"lightning\"\nlevel = 2\n",
        false,
        Some("is a first-party row"),
    ),
    (
        "unknown key",
        "[[power]]\nrow = \"STORM_BOLT\"\nshape = \"lightning\"\nlevel = 2\ncost = 5\n",
        false,
        Some("unknown key `cost`"),
    ),
    (
        "label no layer defines",
        "[[power]]\nrow = \"NO_SUCH_ROW\"\nshape = \"lightning\"\nlevel = 2\n",
        true,
        Some("no record and no first-party row"),
    ),
];

/// `kjk mod check` passes the sample's power file and refuses each bad one
/// in `FILES`, and a Jedi Academy mod with a power file. A profile in which
/// two more mods declare the same row passes with a warning that names the
/// last of the three as the winner, and fails with `--strict`. A profile
/// whose mod shapes a row of the game's own table that the engine does not
/// name passes, even with `--strict`. A profile whose mod shapes a label
/// that no layer defines fails.
fn mod_check(data: &Registry) -> Result<String, String> {
    let mut wrong = Vec::new();
    for (name, text, strict, refusal) in FILES {
        let folder = data
            .scratch
            .path()
            .join(format!("check-{}", name.replace(' ', "-")));
        copy_dir(&mod_dir(), &folder).map_err(|e| format!("copying the mod: {e}"))?;
        write_files(&folder, &[("powers/storm-bolt.toml", text)])?;
        let (code, out) = exec_check(&folder, OutputFormat::Text, strict);
        let right = match refusal {
            None => code == ExitCode::SUCCESS,
            Some(words) => code != ExitCode::SUCCESS && out.contains(words),
        };
        if !right {
            wrong.push(format!("{name}: {out}"));
        }
    }
    let (ja_code, ja_out) = exec_check(
        &power_mod(data, "ja-powers", "ja", LABEL, 2)?,
        OutputFormat::Text,
        false,
    );
    if ja_code == ExitCode::SUCCESS || !ja_out.contains("do not support `powers/*.toml`") {
        wrong.push(format!("ja: {ja_out}"));
    }
    let unnamed = unnamed_label(data)?;
    let three = [
        mod_dir(),
        power_mod(data, "storm-bolt-3", "tsl", LABEL, 3)?,
        power_mod(data, "storm-bolt-1", "tsl", LABEL, 1)?,
    ];
    let profiles = [
        (
            "three declarations",
            profile_of(data, "three", &three)?,
            Some(
                "declared by storm-bolt, by storm-bolt-3 and by storm-bolt-1. The last declaration, by storm-bolt-1, wins",
            ),
            false,
        ),
        (
            "a row of the game's table the engine does not name",
            profile_of(
                data,
                "unnamed",
                &[power_mod(data, "unnamed", "tsl", &unnamed, 2)?],
            )?,
            None,
            true,
        ),
        (
            "a label no layer defines",
            profile_of(
                data,
                "missing",
                &[power_mod(data, "missing", "tsl", "NO_SUCH_ROW", 2)?],
            )?,
            Some("has no such row"),
            false,
        ),
    ];
    for (name, profile, words, passes) in &profiles {
        let (loose, out) = exec_check(profile, OutputFormat::Text, false);
        let (strict, _) = exec_check(profile, OutputFormat::Text, true);
        let said = words.is_none_or(|words| out.contains(words));
        let right = match passes {
            true => loose == ExitCode::SUCCESS && strict == ExitCode::SUCCESS,
            false => strict != ExitCode::SUCCESS,
        };
        if !(said && right) {
            wrong.push(format!("{name}: {out}"));
        }
    }
    check(
        wrong.is_empty(),
        format!(
            "{} files, a Jedi Academy mod and {} profiles checked ({unnamed} is a row the engine does not name); wrong: {wrong:?}",
            FILES.len(),
            profiles.len()
        ),
    )
}

/// A mod folder `id` for the game `game` in the scratch folder, with one
/// power file that gives `label` the lightning shape at `level`.
fn power_mod(
    data: &Registry,
    id: &str,
    game: &str,
    label: &str,
    level: u8,
) -> Result<PathBuf, String> {
    let folder = data.scratch.path().join(id);
    let manifest = format!(
        "[mod]\nid = \"{id}\"\nname = \"{id}\"\nversion = \"0.1.0\"\ngame = \"{game}\"\n\
         tier = 1\nengine_api = \"0.1\"\n\n[capabilities]\npowers = true\n"
    );
    let power = format!("[[power]]\nrow = \"{label}\"\nshape = \"lightning\"\nlevel = {level}\n");
    write_files(
        &folder,
        &[("mod.toml", &manifest), ("powers/power.toml", &power)],
    )?;
    Ok(folder)
}

/// A KOTOR 2 profile named `name` in the scratch folder, with the install
/// and the mod folders `mods` in that order.
fn profile_of(data: &Registry, name: &str, mods: &[PathBuf]) -> Result<PathBuf, String> {
    let mut text = format!(
        "name = \"{name}\"\ngame = \"tsl\"\n\n[[layers]]\nname = \"base\"\nkind = \"install\"\n"
    );
    for folder in mods {
        let layer = folder
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("mod");
        text += &format!(
            "\n[[layers]]\nname = \"{layer}\"\nkind = \"mod_folder\"\npath = {:?}\n",
            folder.display().to_string()
        );
    }
    let path = data.scratch.path().join(format!("{name}.toml"));
    std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(path)
}

/// The label of a row of KOTOR 2's own `spells.2da` that the engine does not
/// name (`sim::combat::spells::NAMED`). Only the game's table defines it.
fn unnamed_label(data: &Registry) -> Result<String, String> {
    let own = rules::rows::spells::K2_ROWS;
    library(data)?
        .power_labels()
        .iter()
        .filter(|(row, label)| *row < own && !label.is_empty())
        .map(|(_, label)| label.to_ascii_uppercase())
        .find(|label| {
            sim::combat::spells::NAMED
                .iter()
                .all(|(named, _)| named != label)
        })
        .ok_or("every row of KOTOR 2's table is named".into())
}
