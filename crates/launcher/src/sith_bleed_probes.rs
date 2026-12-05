//! Force Bleed, the sample mod in `samples/mods/sith-bleed`
//! (`kjk sim probes --only "sith bleed"`). The mod adds one Force power to
//! KOTOR 2 using only what a Tier-1 mod has: `records/*.rec.toml`, a
//! `rules/*.toml` file and override assets. Each check tries one part of the
//! gate "add one complete Force power using only the SDK".
//!
//! The mod is loaded as a `mod_folder` layer over the clean KOTOR 2 install.
//! The install's own `override` folder and the Steam Workshop are left out,
//! so that other mods on this machine change nothing.
//!
//! A check that fails because the engine lacks something is marked with
//! `sim::probe::expected_failure` and the missing piece. Such a check fails
//! the run once it passes, so the pull request that adds the piece must
//! remove the marker. `samples/mods/sith-bleed/GAPS.md` lists the same gaps.
//!
//! Every check returns a `sim::probe::Ran`. The outer error is a check that
//! could not get as far as its assertion, and it fails the run even when the
//! check is marked. A marked check therefore asserts only the one thing
//! `GAPS.md` names as missing. What it needs before that assertion is a
//! precondition, and what already works is a check of its own.
//!
//! Without a KOTOR 2 install every check is skipped and says so.

use std::cell::OnceCell;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use fmt_odyssey::ResType;
use kjk_game::profile::LoadedProfile;
use sim::combat::sheet::{Rows, Sheet};
use sim::levels::{Class, Classes};
use sim::probe::{Checks, Ran, check};
use sim::{Seat, SimId, SimWorld, Snapshot, StepReason, TickInput, step};
use vfs::profile::{LayerKind, Profile, ProfileLayer};
use vfs::resolver::Resolver;
use vfs::{Discovery, Game};

use crate::modules::ResolverSource;
use crate::scenes::{Stage, aim, seat0};

/// The sample mod's folder in the repository.
const MOD_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../samples/mods/sith-bleed");

/// The label of the mod's row in `spells.2da`, `poison.2da` and
/// `effecticon.2da`.
const LABEL: &str = "SITH_BLEED";

/// The impact script the row names.
const SCRIPT: &str = "sith_bleed";

/// The first-party power the row needs (`prerequisites`), and the two
/// first-party powers that follow it on the level-up chart. Force Choke
/// needs Force Wound, and Force Kill needs both.
const WOUND: &str = "FORCE_POWER_WOUND";
const CHOKE: &str = "FORCE_POWER_CHOKE";
const KILL: &str = "FORCE_POWER_KILL";

/// The rows the script names by number (`SITH_BLEED_POISON` and
/// `SITH_BLEED_ICON` in `sith_bleed.nss`).
const POISON_ROW: usize = 13;
const ICON_ROW: u16 = 114;

/// The power's numbers: 4 damage (in hundredths of a point) every second
/// for 12 seconds, and 10% more damage from a lightsaber hit while the
/// target bleeds.
const DAMAGE: i32 = 400;
const EVERY_MS: u64 = 1000;
const FOR_MS: u64 = 12_000;
const SABER_BONUS_PERCENT: i64 = 10;

/// The character level from which a class may pick the power.
const PICKED_FROM: u8 = 6;

/// A KOTOR 2 module and the creature the power is cast at there.
const STAGE: (&str, &str) = ("202tel", "guard");

/// How long a cast scene runs: the cast, then the whole bleed and 2 seconds
/// more.
const SCENE_MS: u64 = 16_000;

/// How long the enemy fights the player in `enemy_scene`.
const ENEMY_MS: u64 = 20_000;

/// The save bonus a target gets: one so low it always fails the Fortitude
/// save, one so high it always passes.
const FAILS: i8 = -50;
const PASSES: i8 = 100;

/// The least vitality a target has in a scene, so that it outlives the
/// bleed and the lightsaber hits.
const STURDY: u16 = 300;

/// What a scene's caster does at a sim time since the scene's start:
/// buttons, the power the Force button casts, forward movement.
type Script<'a> = dyn FnMut(u64) -> (u16, u16, i8) + 'a;

/// The temporary copy of the mod with its compiled script. Dropping it
/// deletes the copy, so the copy is gone even when opening the data fails
/// after the copy was made.
struct Built(PathBuf);

impl Drop for Built {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The clean KOTOR 2 install with the built mod, the stage the power is cast
/// on, and the mod's row number. The scenes that several checks read are
/// stepped once, when the first of those checks asks for them.
struct Bleed {
    /// The resolver of the mod's folder as the repository keeps it, with
    /// no compiled script.
    bare: Resolver,
    /// The resolver of the built mod.
    resolver: Resolver,
    stage: Stage,
    target: usize,
    row: u16,
    /// The scene `scene(FAILS)`, recorded and replayed.
    failing: OnceCell<Result<Seen, String>>,
    /// The enemy's casts in `enemy_scene`.
    enemy: OnceCell<Result<Vec<(u64, bool)>, String>>,
    _built: Built,
}

impl Bleed {
    /// The power cast at a target that always fails the save. The checks
    /// `cast`, `damage_over_time` and `status_icon` read this one scene.
    fn failing(&self) -> Result<&Seen, String> {
        self.failing
            .get_or_init(|| scene(self, FAILS, true))
            .as_ref()
            .map_err(Clone::clone)
    }

    /// The enemy's casts at the player. The checks `enemy_casts` and
    /// `enemy_waits` read this one scene.
    fn enemy_casts(&self) -> Result<&[(u64, bool)], String> {
        let casts = self.enemy.get_or_init(|| enemy_scene(self));
        casts.as_deref().map_err(Clone::clone)
    }
}

type Case = fn(&Bleed) -> Ran;

/// The checks: a name, the check, and for a check that fails because the
/// engine lacks something, the missing piece.
const CASES: [(&str, Case, Option<&str>); 18] = [
    ("row", row, None),
    ("compiles", compiles, None),
    (
        "script",
        script,
        Some(
            "nothing compiles a mod folder's .nss source, since the profile loader serves the \
             folder's files as they are and only tsl_patch layers compile scripts (patcher::exec).",
        ),
    ),
    ("menu", menu, None),
    ("level_up", level_up, None),
    ("level_up_chart", level_up_chart, None),
    ("on_wheel", on_wheel, None),
    ("icon", icon, None),
    (
        "name",
        name,
        Some(
            "a Tier-1 mod cannot add talk-table lines, so the row can only name an existing line.",
        ),
    ),
    ("cast", cast, None),
    ("damage_over_time", damage_over_time, None),
    ("save", save, None),
    ("status_icon", status_icon, None),
    (
        "saber_bonus",
        saber_bonus,
        Some(
            "no hook changes a lightsaber hit's damage by the target's lasting effects, and \
             damage::assess_with_rules sees only the target's sheet.",
        ),
    ),
    ("enemy_casts", enemy_casts, None),
    (
        "enemy_waits",
        enemy_waits,
        Some(
            "a creature's chooser cannot see that its target already bleeds, since choose::Mark \
             has none of the target's lasting effects and Chooser::row_running reads only the \
             chooser's own.",
        ),
    ),
    ("save_and_load", save_and_load, None),
    ("co_op", co_op, None),
];

pub fn probes() -> Checks {
    let data = open();
    CASES
        .iter()
        .map(|&(name, case, missing)| {
            let result = match &data {
                None => Ok("no KOTOR 2 install: skipped".into()),
                Some(Err(why)) => Err(why.clone()),
                Some(Ok(data)) => match missing {
                    Some(missing) => sim::probe::expected_failure(missing, case(data)),
                    None => case(data).and_then(|verdict| verdict),
                },
            };
            (name, result)
        })
        .collect()
}

/// A profile of the clean KOTOR 2 install with the mod folder `folder` on
/// top, and the install's `override` folder and the Workshop left out.
fn profile(folder: &Path) -> Result<LoadedProfile, String> {
    let layer = |name: &str, kind, path: Option<PathBuf>, enabled| ProfileLayer {
        name: name.into(),
        kind,
        path,
        namespace: None,
        enabled,
    };
    let profile = Profile {
        schema_version: Profile::SCHEMA_VERSION,
        name: "sith-bleed-probe".into(),
        game: Game::Kotor2,
        layers: vec![
            layer("base", LayerKind::Install, None, true),
            layer("override", LayerKind::Override, None, false),
            layer("workshop", LayerKind::Workshop, None, false),
            layer(
                "sith-bleed",
                LayerKind::ModFolder,
                Some(folder.to_path_buf()),
                true,
            ),
        ],
        rules_override: None,
    };
    LoadedProfile::from_profile(profile, None)
}

/// The resolver of the clean KOTOR 2 install with `loaded` on top. The
/// install is opened once for each profile (`kjk_game::installs::open_with_profile`
/// keeps it), so the stage that opens the same profile reads the same files.
fn resolver(discovery: &Discovery, loaded: &LoadedProfile) -> Result<Resolver, String> {
    let install = kjk_game::installs::open_with_profile(discovery, Game::Kotor2, loaded, None)?;
    Ok(install.base()?.clone())
}

/// The data every check reads, or `None` without a KOTOR 2 install. The
/// install is opened twice: once with the mod's folder as the repository
/// keeps it, and once with the built mod.
fn open() -> Option<Result<Bleed, String>> {
    let discovery = kjk_game::discover();
    discovery.get(Game::Kotor2)?;
    Some((|| {
        let bare = resolver(&discovery, &profile(Path::new(MOD_DIR))?)?;
        let built = build(&bare)?;
        let loaded = Arc::new(profile(&built.0)?);
        let resolver = resolver(&discovery, &loaded)?;
        let row = spells_row(&resolver, LABEL)?;
        let (module, tag) = STAGE;
        let stage =
            Stage::new_with_profile(&discovery, "tsl", module, &[tag.to_string()], Some(&loaded))?;
        let target = stage.creature(tag).ok_or(format!("no {tag} in {module}"))?;
        Ok(Bleed {
            bare,
            resolver,
            stage,
            target,
            row,
            failing: OnceCell::new(),
            enemy: OnceCell::new(),
            _built: built,
        })
    })())
}

/// The number of the `spells.2da` row labelled `label`.
fn spells_row(resolver: &Resolver, label: &str) -> Result<u16, String> {
    let spells = resolver.two_da("spells").ok_or("no spells.2da")?;
    let row = spells
        .find("label", label)
        .ok_or(format!("no spells.2da row {label}"))?;
    u16::try_from(row).map_err(|_| format!("{label} at row {row}"))
}

/// The merged tables have the mod's three rows. The `spells.2da` row comes
/// after KOTOR 2's own 282 rows, with the mod's columns, and its
/// prerequisite is Force Wound's row. The `poison.2da` and `effecticon.2da`
/// rows are at the numbers the script names. The map from install rows to
/// the engine's rows stays the identity.
fn row(data: &Bleed) -> Ran {
    let resolver = &data.resolver;
    let spells = resolver.two_da("spells").ok_or("no spells.2da")?;
    let at = usize::from(data.row);
    let wound = spells_row(resolver, WOUND)?;
    let cells: Vec<(&str, Option<String>)> = [
        "impactscript",
        "forcepoints",
        "iconresref",
        "castanim",
        "prerequisites",
        "forcehostile",
    ]
    .into_iter()
    .map(|column| (column, spells.text(at, column)))
    .collect();
    let wanted = [
        Some(SCRIPT.to_string()),
        Some("25".into()),
        Some("ip_plague".into()),
        Some("self".into()),
        Some(wound.to_string()),
        Some("2".into()),
    ];
    let columns = cells.iter().map(|(_, cell)| cell.clone()).eq(wanted);
    let other = |table: &str| {
        resolver
            .two_da(table)
            .and_then(|table| table.find("label", LABEL))
    };
    let (poison, icon) = (other("poison"), other("effecticon"));
    let past_own = data.row >= rules::rows::Table::Spells.kotor2_rows();
    let identity = resolver.rows.is_identity();
    Ok(check(
        columns
            && past_own
            && poison == Some(POISON_ROW)
            && icon == Some(usize::from(ICON_ROW))
            && identity,
        format!(
            "{LABEL} at spells.2da row {}, {cells:?}; poison.2da row {poison:?}, effecticon.2da row {icon:?}; \
             the row map is the identity {identity}",
            data.row
        ),
    ))
}

/// `sith_bleed.nss` compiled by kjk's compiler against the `nwscript.nss`
/// that `resolver` serves.
fn compiled(resolver: &Resolver) -> Result<Vec<u8>, String> {
    let path = Path::new(MOD_DIR)
        .join("override")
        .join(format!("{SCRIPT}.nss"));
    let source = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let nwscript = resolver
        .read("nwscript", ResType::NSS)
        .ok_or("no nwscript.nss")?;
    let catalog = script_ncs::catalog::Catalog::parse(&String::from_utf8_lossy(&nwscript))
        .map_err(|e| format!("nwscript.nss: {e:?}"))?;
    Ok(
        script_ncs::compile::compile(SCRIPT, &source, &|_| None, &catalog)
            .map_err(|e| format!("{SCRIPT}.nss does not compile: {e}"))?
            .write(),
    )
}

/// Builds the mod as its author would: a temporary copy of the mod's folder
/// with `sith_bleed.ncs` compiled beside `sith_bleed.nss`. The repository
/// keeps no compiled scripts, and kjk compiles none from a mod folder (the
/// check `script`), so the probes load this copy. `bare` is the resolver of
/// the mod's folder as the repository keeps it.
fn build(bare: &Resolver) -> Result<Built, String> {
    let ncs = compiled(bare)?;
    let built = Built(std::env::temp_dir().join(format!("kjk-sith-bleed-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&built.0);
    copy_dir(Path::new(MOD_DIR), &built.0).map_err(|e| format!("copying the mod: {e}"))?;
    std::fs::write(built.0.join("override").join(format!("{SCRIPT}.ncs")), ncs)
        .map_err(|e| format!("writing the copy's {SCRIPT}.ncs: {e}"))?;
    Ok(built)
}

/// The built mod's resolver serves the compiled `sith_bleed.ncs`.
fn compiles(data: &Bleed) -> Ran {
    let served = data.resolver.find(SCRIPT, ResType::NCS).is_some();
    let bytes = compiled(&data.resolver)?.len();
    Ok(check(
        served,
        format!(
            "{SCRIPT}.nss compiles to {bytes} bytes; the built mod serves {SCRIPT}.ncs {served}"
        ),
    ))
}

/// The impact script runs from the `.nss` source alone. The mod's folder as
/// the repository keeps it, with no compiled script, is loaded, and the
/// resolver must still serve a compiled `sith_bleed.ncs`.
fn script(data: &Bleed) -> Ran {
    let served = data.bare.find(SCRIPT, ResType::NCS).is_some();
    Ok(check(
        served,
        format!("a mod with only {SCRIPT}.nss is served a compiled {SCRIPT}.ncs {served}"),
    ))
}

/// Copies the folder `from` to `to`, with every file under it.
fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

/// The level's script library offers the row in the hostile Force power
/// menu, with its impact script, so the row is a power only its script
/// casts (`force::scripted`).
fn menu(data: &Bleed) -> Ran {
    let library = data.stage.level.scripts().ok_or("no scripts")?;
    let offered = library.offered(data.row);
    let impact = library.impact(data.row);
    let scripted = sim::combat::force::scripted(Some(library), data.row);
    Ok(check(
        offered == sim::script::Menu::Hostile && impact == Some(SCRIPT) && scripted,
        format!("menu {offered:?}, impact script {impact:?}, a scripted power {scripted}"),
    ))
}

/// The classes of the install with the built mod.
fn classes(data: &Bleed) -> Classes {
    session::classes::classes(&ResolverSource(&data.resolver))
}

/// The classes of `classes` that have Force powers.
fn jedi(classes: &Classes) -> Vec<&Class> {
    classes
        .classes
        .iter()
        .filter(|class| !class.powers.is_empty())
        .collect()
}

/// Each of KOTOR 2's nine Force-using classes may pick the power at level 6
/// once the character knows Force Wound. It may not pick it at level 6
/// without Force Wound, and not at level 5 with Force Wound.
fn level_up(data: &Bleed) -> Ran {
    let classes = classes(data);
    let wound = spells_row(&data.resolver, WOUND)?;
    let jedi = jedi(&classes);
    let mut wrong = Vec::new();
    for (at, class) in jedi.iter().enumerate() {
        let why_not = |known: &[u16], level| classes.why_not_power(class, data.row, known, level);
        let (with, without, early) = (
            why_not(&[wound], PICKED_FROM),
            why_not(&[], PICKED_FROM),
            why_not(&[wound], PICKED_FROM - 1),
        );
        if with.is_some()
            || without != Some(sim::levels::Unpickable::Needs(wound))
            || early != Some(sim::levels::Unpickable::Level(PICKED_FROM))
        {
            wrong.push(format!("class {at}: with Force Wound {with:?}, without {without:?}, a level early {early:?}"));
        }
    }
    Ok(check(
        jedi.len() == 9 && wrong.is_empty(),
        format!("{} classes with powers; wrong: {wrong:?}", jedi.len()),
    ))
}

/// The level-up screen's power chart of each of the nine classes keeps Force
/// Wound, Force Choke and Force Kill in one row, and gives the mod's power a
/// row of its own. The power needs only Force Wound, as Force Choke does, so
/// a chart that took the last power needing only Force Wound put it before
/// Force Kill and moved Force Choke to a row of its own.
fn level_up_chart(data: &Bleed) -> Ran {
    let classes = classes(data);
    let chain = [WOUND, CHOKE, KILL].map(|label| spells_row(&data.resolver, label).ok());
    if chain.contains(&None) {
        return Err(format!(
            "spells.2da lacks one of {WOUND}, {CHOKE} and {KILL}: {chain:?}"
        ));
    }
    let alone = [Some(data.row), None, None];
    let jedi = jedi(&classes);
    let wrong: Vec<String> = jedi
        .iter()
        .enumerate()
        .filter_map(|(at, class)| {
            let chart = classes.power_chart(class, &[]);
            let rows: Vec<_> = chart
                .iter()
                .filter(|row| {
                    row.iter()
                        .any(|cell| chain.contains(cell) || *cell == alone[0])
                })
                .collect();
            (!chart.contains(&chain) || !chart.contains(&alone))
                .then(|| format!("class {at}: {rows:?}"))
        })
        .collect();
    Ok(check(
        jedi.len() == 9 && wrong.is_empty(),
        format!(
            "{} classes with powers; Wound, Choke and Kill are {chain:?}; wrong: {wrong:?}",
            jedi.len()
        ),
    ))
}

/// A Jedi who knows only the mod's power has it on the power wheel.
fn on_wheel(data: &Bleed) -> Ran {
    let library = data.stage.level.scripts().map(|library| &**library);
    let known = Rows::default().with(data.row);
    let on_wheel = sim::combat::force::choices(&known, library).contains(&data.row);
    Ok(check(
        on_wheel,
        format!("a Jedi who knows only the row has it on the power wheel {on_wheel}"),
    ))
}

/// The picture that row `at` of `table` names in its `iconresref` column,
/// and whether the install serves it as a texture.
fn picture(data: &Bleed, table: &str, at: usize) -> Result<(Option<String>, bool), String> {
    let rows = data
        .resolver
        .two_da(table)
        .ok_or(format!("no {table}.2da"))?;
    let icon = rows.resref(at, "iconresref");
    let served = icon
        .as_deref()
        .is_some_and(|icon| data.resolver.texture(icon).is_some());
    Ok((icon, served))
}

/// The power's icon on the power wheel is a texture the install serves.
fn icon(data: &Bleed) -> Ran {
    let (icon, served) = picture(data, "spells", usize::from(data.row))?;
    Ok(check(served, format!("icon {icon:?} served {served}")))
}

/// The power wheel shows the row with the mod's own name and description.
fn name(data: &Bleed) -> Ran {
    let spells = data.resolver.two_da("spells").ok_or("no spells.2da")?;
    let talk = data.resolver.talk.get().ok_or("no talk table")?;
    let at = usize::from(data.row);
    let text = |column: &str| {
        spells
            .int(at, column)
            .and_then(|strref| talk.text(strref as u32))
            .map(|text| String::from_utf8_lossy(text).into_owned())
            .unwrap_or_else(String::new)
    };
    let (name, description) = (text("name"), text("spelldesc"));
    Ok(check(
        name == "Force Bleed" && description.contains("bleed"),
        format!(
            "name {name:?}; description begins {:?}",
            description.chars().take(60).collect::<String>()
        ),
    ))
}

/// What a scene showed of the caster and the target, snapshot by snapshot.
struct Seen {
    /// The target's vitality (hundredths) and the time (ms after the start)
    /// of each snapshot.
    target_hp: Vec<(u64, i32)>,
    /// The caster's Force points at the start and the lowest after it.
    caster_fp: (i32, i32),
    /// The animations the caster acted out.
    caster_acts: Vec<u16>,
    /// The moments the target showed the mod's effect icon.
    icon: Vec<u64>,
    /// Whether the scene's recording replayed to the same end, when it was
    /// recorded.
    replayed: Option<bool>,
}

/// The start of a scene on the stage, with `player` 160 units from the
/// target. The target's sheet is its own with its Fortitude save set to
/// `fortitude` and at least `STURDY` vitality points, changed further by
/// `change`, and the target is at full vitality.
fn start_with(
    data: &Bleed,
    player: Sheet,
    fortitude: i8,
    change: impl FnOnce(&mut Sheet),
) -> Result<Snapshot, String> {
    let mut start = data
        .stage
        .scene(data.target, 160.0, player)
        .ok_or("no scene")?;
    let objects = sim::Instances::in_snapshot(&data.stage.level, &start);
    let mut sheet = crate::cast::sheet(&start.entities[data.target], &objects);
    sheet.saves[0] = fortitude;
    sheet.max_hp = sheet.max_hp.max(STURDY);
    change(&mut sheet);
    let entity = &mut start.entities[data.target];
    entity.sheet = Some(sheet);
    if let Some(fighter) = entity.fighter.as_mut() {
        fighter.hp = i32::from(sheet.max_hp) * 100;
    }
    Ok(start)
}

/// A Jedi who knows only the mod's power, with Force points for it, 160
/// units from the target.
fn caster(data: &Bleed) -> Sheet {
    let mut sheet = Sheet::dev_jedi();
    sheet.powers = Rows::default().with(data.row);
    sheet.flags |= sim::combat::sheet::flags::IMMORTAL | sim::combat::sheet::flags::TSL;
    sheet
}

/// The caster's script for a cast: the mod's row selected and the power
/// button held for the first second.
fn casting(row: u16) -> impl FnMut(u64) -> (u16, u16, i8) {
    move |ms| {
        (
            if ms < 1000 {
                sim::buttons::FORCE_POWER
            } else {
                0
            },
            row,
            0,
        )
    }
}

/// A world that starts from `from` on the stage, with the stage's script
/// state.
fn world_at(data: &Bleed, from: &Snapshot) -> Result<SimWorld, String> {
    let mut world =
        SimWorld::from_snapshot(from, data.stage.level.clone()).map_err(|e| e.to_string())?;
    world.set_script_state(data.stage.script.clone());
    Ok(world)
}

/// Steps a scene from `start` for `ms`, the caster aiming at the target and
/// doing what `script` says, and returns the snapshots. With `replay` the
/// scene is recorded and replayed (`Stage::run`), and the second value says
/// whether the replay reached the same end. Without it the scene is only
/// stepped, which takes the same steps.
fn play(
    data: &Bleed,
    start: &Snapshot,
    ms: u64,
    script: &mut Script,
    replay: bool,
) -> Result<(Vec<Snapshot>, Option<bool>), String> {
    if replay {
        let run = data.stage.run(start, data.target, ms, script);
        return Ok((run.snapshots, Some(run.replayed)));
    }
    let mut world = world_at(data, start)?;
    let snapshots = stepped(
        &data.stage,
        &mut world,
        start.clone(),
        (start.time_ms, ms),
        (data.target, script),
    );
    Ok((snapshots, None))
}

/// The power cast at the target, whose Fortitude save is `fortitude`. The
/// power button is held for the first second. With `replay` the scene is
/// recorded and replayed.
fn scene(data: &Bleed, fortitude: i8, replay: bool) -> Result<Seen, String> {
    let start = start_with(data, caster(data), fortitude, |_| {})?;
    let me = seat0(&start);
    let target_id = start.entities[data.target].id;
    let (snapshots, replayed) = play(data, &start, SCENE_MS, &mut casting(data.row), replay)?;
    let mut seen = Seen {
        target_hp: Vec::new(),
        caster_fp: (crate::scenes::fighter(&start, me).fp, i32::MAX),
        caster_acts: Vec::new(),
        icon: Vec::new(),
        replayed,
    };
    for snapshot in &snapshots {
        let at = snapshot.time_ms - start.time_ms;
        if let Some(mine) = snapshot.entities[me].fighter {
            seen.caster_fp.1 = seen.caster_fp.1.min(mine.fp);
            if let Some(acting) = mine
                .acting
                .filter(|acting| !seen.caster_acts.contains(&acting.animation))
            {
                seen.caster_acts.push(acting.animation);
            }
        }
        let Some(theirs) = by_id(snapshot, target_id).and_then(|entity| entity.fighter) else {
            continue;
        };
        seen.target_hp.push((at, theirs.hp));
        if theirs
            .effects
            .icons(snapshot.time_ms)
            .any(|icon| icon == ICON_ROW)
        {
            seen.icon.push(at);
        }
    }
    Ok(seen)
}

/// The entity of `id` in `snapshot`, if it is there.
fn by_id(snapshot: &Snapshot, id: SimId) -> Option<&sim::EntityState> {
    snapshot.entities.iter().find(|entity| entity.id == id)
}

/// Each drop of the target's vitality: when it came (ms after the start)
/// and how much it was (hundredths).
fn drops(target_hp: &[(u64, i32)]) -> Vec<(u64, i32)> {
    target_hp
        .windows(2)
        .filter(|pair| pair[1].1 < pair[0].1)
        .map(|pair| (pair[1].0, pair[0].1 - pair[1].1))
        .collect()
}

/// Whether `drops` are the bleed: 12 drops of 4 points, 1 second apart.
fn bleeds(drops: &[(u64, i32)]) -> bool {
    let count = (FOR_MS / EVERY_MS) as usize;
    drops.len() == count
        && drops.iter().all(|(_, damage)| *damage == DAMAGE)
        && drops
            .windows(2)
            .all(|pair| pair[1].0 - pair[0].0 == EVERY_MS)
}

/// The player selects the row and presses the power button. The cast
/// spends the row's Force points and plays both of the row's cast
/// animations, and the scene's recording replays.
fn cast(data: &Bleed) -> Ran {
    let seen = data.failing()?;
    let library = data.stage.level.scripts().ok_or("no scripts")?;
    let clips = library.spell(data.row).cast_clips;
    let cost = cost(data);
    let spent = seen.caster_fp.0 - seen.caster_fp.1;
    let animated = clips
        .iter()
        .all(|clip| *clip != 0 && seen.caster_acts.contains(clip));
    Ok(check(
        cost == 2500 && paid(data, seen) && animated && seen.replayed == Some(true),
        format!(
            "cost {cost}, spent {spent} (hundredths); cast clips {clips:?}, acted {:?}; replayed {:?}",
            seen.caster_acts, seen.replayed
        ),
    ))
}

/// The row's cost (hundredths of a Force point), as the level reads it.
fn cost(data: &Bleed) -> i32 {
    data.stage
        .level
        .module()
        .and_then(|module| module.force_costs.get(usize::from(data.row)).copied())
        .map_or(0, |cost| i32::from(cost) * 100)
}

/// Whether the caster spent the row's cost in `seen`. The caster regains a
/// little during the cast, so a payment within one point of the cost is the
/// cost.
fn paid(data: &Bleed, seen: &Seen) -> bool {
    seen.caster_fp.0 - seen.caster_fp.1 + 100 >= cost(data)
}

/// A target that fails the save loses 4 vitality every second for 12
/// seconds.
fn damage_over_time(data: &Bleed) -> Ran {
    let drops = drops(&data.failing()?.target_hp);
    Ok(check(
        bleeds(&drops),
        format!("drops (ms, hundredths) {drops:?}"),
    ))
}

/// A target that passes the save takes no damage and shows no icon, though
/// the power was cast.
fn save(data: &Bleed) -> Ran {
    let seen = scene(data, PASSES, false)?;
    let drops = drops(&seen.target_hp);
    let cast = paid(data, &seen);
    Ok(check(
        cast && drops.is_empty() && seen.icon.is_empty(),
        format!(
            "cast {cast}; drops {drops:?}; icon shown at {} moments",
            seen.icon.len()
        ),
    ))
}

/// While the target bleeds its snapshot has the mod's effect icon, which
/// the HUD draws from `effecticon.2da` (`character::effect_icons`): a bad
/// icon with a picture the install serves.
fn status_icon(data: &Bleed) -> Ran {
    let seen = data.failing()?;
    let at = usize::from(ICON_ROW);
    let (picture, served) = picture(data, "effecticon", at)?;
    let table = data
        .resolver
        .two_da("effecticon")
        .ok_or("no effecticon.2da")?;
    let bad = table.int(at, "good") == Some(0);
    let span = seen
        .icon
        .first()
        .zip(seen.icon.last())
        .map(|(first, last)| last - first);
    let lasts = span.is_some_and(|span| span + 2 * EVERY_MS >= FOR_MS && span <= FOR_MS);
    Ok(check(
        served && bad && lasts,
        format!("icon {picture:?} served {served}, bad {bad}; shown for {span:?} ms"),
    ))
}

/// A lightsaber hit on a bleeding target deals 10% more damage than the
/// same hit on the same target without the bleed. The caster casts the
/// power and then attacks with a lightsaber. At the step before the first
/// hit that strikes while the target bleeds, the scene is split in two: one
/// as it is, and one with the bleed taken off the target (the lasting
/// effects of the row and the poison). Both take the same step with the same
/// dice, so the hit differs only by the bleed.
///
/// The check is marked as expected to fail, so it asserts only the 10%
/// bonus. A scene with no such hit, a bleed that cannot be taken off, or a
/// hit that deals no damage without the bleed is an error of the check.
fn saber_bonus(data: &Bleed) -> Ran {
    let stage = &data.stage;
    let start = start_with(data, caster(data), FAILS, |_| {})?;
    let target_id = start.entities[data.target].id;
    let row = data.row;
    let mut press = move |ms: u64| match ms {
        0..1000 => (sim::buttons::FORCE_POWER, row, 0),
        1000..1500 => (0, row, 0),
        _ => (sim::buttons::ATTACK, row, 127),
    };
    let mut world = world_at(data, &start)?;
    let snapshots = stepped(
        stage,
        &mut world,
        start.clone(),
        (start.time_ms, SCENE_MS),
        (data.target, &mut press),
    );
    let bleeding = |snapshot: &Snapshot| {
        by_id(snapshot, target_id)
            .and_then(|entity| entity.fighter)
            .is_some_and(|fighter| {
                fighter
                    .effects
                    .icons(snapshot.time_ms)
                    .any(|icon| icon == ICON_ROW)
            })
    };
    let before = snapshots
        .windows(2)
        .find(|pair| bleeding(&pair[0]) && !saber_hits(&pair[0], &pair[1], target_id).is_empty())
        .map(|pair| pair[0].clone())
        .ok_or("no lightsaber hit landed while the target bled")?;
    let mut clean = before.clone();
    if let Some(fighter) = clean
        .entities
        .iter_mut()
        .find(|entity| entity.id == target_id)
        .and_then(|entity| entity.fighter.as_mut())
    {
        for slot in &mut fighter.effects.lasting {
            if slot.is_some_and(|lasting| lasting.spell == row) {
                *slot = None;
            }
        }
        fighter.pack.poison = None;
    }
    if bleeding(&clean) {
        return Err("the bleed could not be taken off the target".into());
    }
    let ms = before.time_ms - start.time_ms;
    let hit = |from: &Snapshot, which: &str| -> Result<i32, String> {
        let mut world = world_at(data, from)?;
        let mut same = |_: u64| press(ms);
        let after = stepped(
            stage,
            &mut world,
            from.clone(),
            (from.time_ms, 1),
            (data.target, &mut same),
        );
        after
            .first()
            .and_then(|after| saber_hits(from, after, target_id).first().copied())
            .filter(|damage| *damage > 0)
            .ok_or(format!(
                "the step at {ms} ms brought no lightsaber hit with damage on the target {which}"
            ))
    };
    let (with_bleed, without) = (
        hit(&before, "that bleeds")?,
        hit(&clean, "without the bleed")?,
    );
    let more =
        i64::from(with_bleed) * 100 >= i64::from(without) * (100 + SABER_BONUS_PERCENT) - 100;
    Ok(check(
        more,
        format!(
            "at {ms} ms a lightsaber hit deals {with_bleed} to the bleeding target and {without} without the bleed"
        ),
    ))
}

/// The damage of the lightsaber hits the target of `id` took between
/// `before` and `after`.
fn saber_hits(before: &Snapshot, after: &Snapshot, id: SimId) -> Vec<i32> {
    let fighter = |snapshot: &Snapshot| by_id(snapshot, id).and_then(|entity| entity.fighter);
    let (Some(before), Some(after)) = (fighter(before), fighter(after)) else {
        return Vec::new();
    };
    after
        .events
        .iter()
        .flatten()
        .filter(|event| {
            !before
                .events
                .iter()
                .flatten()
                .any(|old| old.sequence == event.sequence)
        })
        .filter(|event| matches!(event.weapon, Some(sim::combat::Delivery::Saber(_))))
        .filter(|event| {
            matches!(
                event.result,
                sim::combat::Outcome::Hit | sim::combat::Outcome::Critical
            )
        })
        .map(|event| event.damage)
        .collect()
}

/// An enemy Jedi who knows only the mod's power fights the player for 20
/// seconds. The player always fails the save. Each of the enemy's casts:
/// the moment it spent the row's cost (ms after the start), and whether the
/// player bled just before.
fn enemy_scene(data: &Bleed) -> Result<Vec<(u64, bool)>, String> {
    let mut player = caster(data);
    player.powers = Rows::default();
    player.saves = [FAILS; 3];
    let mut start = start_with(data, player, FAILS, |enemy| {
        enemy.powers = Rows::default().with(data.row);
        enemy.max_fp = enemy.max_fp.max(100);
    })?;
    let me = seat0(&start);
    let time = start.time_ms;
    if let Some(theirs) = start.entities[data.target].fighter.as_mut() {
        theirs.mind.cast_after = time;
        theirs.fp = theirs.fp.max(10_000);
    }
    let (snapshots, _) = play(data, &start, ENEMY_MS, &mut |_| (0, 0, 0), false)?;
    let cost = cost(data);
    let mut casts = Vec::new();
    let (mut fp, mut bled) = (10_000, false);
    for snapshot in &snapshots {
        let Some(theirs) = snapshot.entities[data.target].fighter else {
            continue;
        };
        if fp - theirs.fp + 100 >= cost {
            casts.push((snapshot.time_ms - time, bled));
        }
        fp = theirs.fp;
        bled = snapshot.entities[me].fighter.is_some_and(|mine| {
            mine.effects
                .icons(snapshot.time_ms)
                .any(|icon| icon == ICON_ROW)
        });
    }
    Ok(casts)
}

/// An enemy Jedi who knows only the mod's power casts it at the player, who
/// does not bleed yet.
fn enemy_casts(data: &Bleed) -> Ran {
    let casts = data.enemy_casts()?;
    Ok(check(
        casts.first().is_some_and(|(_, bled)| !bled),
        format!("the enemy's casts (ms, whether the player already bled): {casts:?}"),
    ))
}

/// The same enemy does not cast the power again while the player still
/// bleeds from it. The check is marked as expected to fail, so an enemy
/// that never casts is an error of the check, not a pass.
fn enemy_waits(data: &Bleed) -> Ran {
    let casts = data.enemy_casts()?;
    if casts.is_empty() {
        return Err("the enemy never cast the power".into());
    }
    Ok(check(
        casts.iter().all(|(_, bled)| !bled),
        format!("the enemy's casts (ms, whether the player already bled): {casts:?}"),
    ))
}

/// Steps `world` from `last` until `until_ms` after `start_ms`, the caster
/// aiming at the target and doing what `script` says, and returns the
/// snapshots.
fn stepped(
    stage: &Stage,
    world: &mut SimWorld,
    mut last: Snapshot,
    (start_ms, until_ms): (u64, u64),
    (target, script): (usize, &mut Script),
) -> Vec<Snapshot> {
    let me = seat0(&last);
    let mut snapshots = Vec::new();
    while stage.rate.time_ms(last.tick) < start_ms + until_ms {
        let tick = last.tick + 1;
        let mut input = TickInput::default();
        input.insert(
            Seat(0),
            aim(&last, me, target, script(last.time_ms - start_ms)),
        );
        last = step(
            world,
            tick,
            &input,
            stage.rate.msec(tick),
            StepReason::Authority,
        );
        snapshots.push(last.clone());
    }
    snapshots
}

/// The target's vitality in each of `snapshots`.
fn vitality(snapshots: &[Snapshot], target: SimId) -> Vec<i32> {
    snapshots
        .iter()
        .filter_map(|snapshot| {
            by_id(snapshot, target)
                .and_then(|entity| entity.fighter)
                .map(|f| f.hp)
        })
        .collect()
}

/// The power is cast and the target bleeds. A save is made 4 seconds in,
/// written to bytes, read back and loaded. The loaded game goes on as the
/// game that was never saved does, and the target keeps bleeding.
fn save_and_load(data: &Bleed) -> Ran {
    let stage = &data.stage;
    let start = start_with(data, caster(data), FAILS, |_| {})?;
    let target_id = start.entities[data.target].id;
    let mut press = casting(data.row);
    let mut world = world_at(data, &start)?;
    let begun = start.time_ms;
    let before = stepped(
        stage,
        &mut world,
        start.clone(),
        (begun, 4000),
        (data.target, &mut press),
    );
    let saved_at = before.last().ok_or("no steps")?.clone();
    let save = sim::Save {
        hz: stage.rate.hz(),
        level: stage.level.id(),
        snapshot: saved_at.clone(),
        script: world.script_state().clone(),
        stances: world.stance_ids(),
        power_labels: world.power_labels(),
        feat_labels: world.feat_labels(),
    };
    let loaded =
        sim::Save::decode(&save.encode()).map_err(|e| format!("the save does not read: {e:?}"))?;
    let mut reloaded = loaded
        .world_as_saved(stage.level.clone())
        .map_err(|e| e.to_string())?;
    let on = (begun, SCENE_MS);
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
    let (unbroken, after) = (vitality(&unbroken, target_id), vitality(&after, target_id));
    let bled_on = after
        .first()
        .zip(after.last())
        .is_some_and(|(first, last)| last < first);
    Ok(check(
        !after.is_empty() && after == unbroken && bled_on,
        format!(
            "after the load the target went from {:?} to {:?}; without the save from {:?} to {:?}",
            after.first(),
            after.last(),
            unbroken.first(),
            unbroken.last()
        ),
    ))
}

/// A client rebuilds the host's snapshot of the bleeding target from the
/// snapshot codec's keyframe (`net::codec`), as a co-op client does. The
/// client's copy of the target has the same lasting effects, icon and
/// poison as the host's.
fn co_op(data: &Bleed) -> Ran {
    let start = start_with(data, caster(data), FAILS, |_| {})?;
    let target_id = start.entities[data.target].id;
    let (snapshots, _) = play(data, &start, 4000, &mut casting(data.row), false)?;
    let host = snapshots.last().ok_or("no steps")?;
    let mut frame = Vec::new();
    net::codec::encode(None, &host.split(), &mut frame);
    let parts = net::codec::decode(None, &frame)
        .map_err(|e| format!("the frame does not decode: {e:?}"))?;
    let client = Snapshot::join(&parts).map_err(|e| format!("the parts do not join: {e:?}"))?;
    let fighter =
        |snapshot: &Snapshot| by_id(snapshot, target_id).and_then(|entity| entity.fighter);
    let (on_host, on_client) = (fighter(host), fighter(&client));
    let now = host.time_ms;
    let icon = |fighter: Option<sim::combat::Fighter>| {
        fighter.is_some_and(|fighter| fighter.effects.icons(now).any(|icon| icon == ICON_ROW))
    };
    let poisoned = |fighter: Option<sim::combat::Fighter>| {
        fighter.is_some_and(|fighter| fighter.pack.poison.is_some())
    };
    let same = on_host.map(|f| (f.effects, f.pack.poison, f.hp))
        == on_client.map(|f| (f.effects, f.pack.poison, f.hp));
    Ok(check(
        same && icon(on_host) && poisoned(on_host),
        format!(
            "{} bytes; the host's target shows the icon {} and is poisoned {}; the client's copy is the same {same}",
            frame.len(),
            icon(on_host),
            poisoned(on_host)
        ),
    ))
}
