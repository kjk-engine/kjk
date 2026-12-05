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
//! Sith Bleed's lightsaber damage hook is a WASM module, built from the Rust
//! crate in the mod's `wasm/` folder. The probe copies the mod to a scratch
//! folder, builds the module there (`kjk mod build`) and loads the copy
//! through the profile, so every level of the stage has the module's hook
//! (`sim::Level::mods`). Without the Rust target `wasm32-unknown-unknown`
//! every check is skipped and says so.
//!
//! The other hooks are native Rust that the checks register in the worlds
//! they step: the damage hook of a second mock mod, a status hook and a
//! power hook for the row, and enemy tactic hooks that bid for a power. One
//! check runs a native copy of Sith Bleed's damage hook beside the module's.
//!
//! A check that fails because the engine lacks something is marked with
//! `sim::probe::expected_failure` and the missing piece. Such a check fails
//! the run once it passes, so the pull request that adds the piece must
//! remove the marker. `samples/mods/sith-bleed/GAPS.md` lists the same gaps.
//!
//! Without a KOTOR 2 install every check is skipped and says so.

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use fmt_odyssey::ResType;
use kjk_game::profile::LoadedProfile;
use sim::{SimId, Snapshot};
use sim::combat::sheet::{Rows, Sheet};
use sim::hooks::{
    AiView, CastCtx, CmdKind, DamageCtx, DamageHook, DamageMod, DeliveryKind, EffectCmd, EffectCmds,
    HookKey, Hooks, LastingView, StatDelta, TacticBid, TacticBids, UNTYPED,
};
use sim::probe::{Checks, check};
use vfs::Game;
use vfs::resolver::Resolver;

use crate::modules::ResolverSource;
use crate::sample_mods::{
    by_id, caster, saved_and_loaded, scene_start, spells_row, stepped, vitality, world,
};
use crate::scenes::{Stage, seat0};

/// The sample mod's folder in the repository.
const MOD_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../samples/mods/sith-bleed");

/// The mod's ID.
const MOD_ID: &str = "sith-bleed";

/// The label of the mod's row in `spells.2da`, `poison.2da` and
/// `effecticon.2da`.
const LABEL: &str = "SITH_BLEED";

/// The impact script the row names.
const SCRIPT: &str = "sith_bleed";

/// The first-party power the row needs (`prerequisites`).
const WOUND: &str = "FORCE_POWER_WOUND";

/// A first-party hostile power that the tactic checks' enemy knows beside
/// the mod's. It is not on the line of the mod's power, so the enemy's
/// chooser lists both.
const SHOCK: &str = "FORCE_POWER_SHOCK";

/// The rows the script names by their labels (`ROW_POISON_SITH_BLEED` and
/// `ROW_EFFECTICON_SITH_BLEED` in `sith_bleed.nss`), as the merge numbers
/// them on a clean KOTOR 2 install.
const ROWS: [(&str, usize); 2] = [("ROW_POISON_SITH_BLEED", 13), ("ROW_EFFECTICON_SITH_BLEED", 114)];
const POISON_ROW: usize = ROWS[0].1;
const ICON_ROW: u16 = ROWS[1].1 as u16;

/// The power's numbers: 4 damage (in hundredths of a point) every second
/// for 12 seconds. The 10% more damage from a lightsaber hit while the
/// target bleeds is the mod's rule `mods.sith-bleed.saber_bonus`.
const DAMAGE: i32 = 400;
const EVERY_MS: u64 = 1000;
const FOR_MS: u64 = 12_000;
const SABER_BONUS: (&str, f64) = ("saber_bonus", 10.0);

/// The second mock mod beside Sith Bleed. Its damage hook sets the factor
/// of every lightsaber hit to exactly 2 times, whatever the hooks before it
/// did, so its place in the order shows in the damage.
const MOCK_ID: &str = "saber-double";
const MOCK_PERMILLE: u32 = 2000;

/// A native copy of Sith Bleed's damage hook, in the place of a mod, for
/// the check that compares it with the module's hook.
const NATIVE_ID: &str = "sith-bleed-native";

/// The test status hook drains 10 vitality points a second (one hundredth
/// of a point each millisecond) from a character the power bleeds, on top
/// of the bleed.
const DRAIN_PER_MS: i32 = 1;

/// The test power hook deals 7 whole points to the character the power is
/// aimed at, once per cast.
const POWER_HOOK_DAMAGE: i32 = 7;

/// A KOTOR 2 module and the creature the power is cast at there.
const STAGE: (&str, &str) = ("202tel", "guard");

/// How long a cast scene runs: the cast, then the whole bleed and 2 seconds
/// more.
const SCENE_MS: u64 = 16_000;

/// The save bonus a target gets: one so low it always fails the Fortitude
/// save, one so high it always passes.
const FAILS: i8 = -50;
const PASSES: i8 = 100;

/// The clean KOTOR 2 install with the mod, the stage the power is cast on,
/// the mod's row number, and the lightsaber bonus (percent) the mod's rule
/// file defines.
struct Bleed {
    /// The copy of the mod's folder with its built module.
    folder: PathBuf,
    loaded: Arc<LoadedProfile>,
    resolver: Resolver,
    stage: Stage,
    target: usize,
    row: u16,
    saber_bonus: i64,
    /// The step before the first lightsaber hit on the bleeding target,
    /// found once (`split`).
    split: OnceLock<Result<Split, String>>,
}

/// The step before the first lightsaber hit that strikes the target while
/// it bleeds: when it is (ms after the start), the snapshot, and the same
/// snapshot with the bleed taken off the target.
struct Split {
    ms: u64,
    bleeding: Snapshot,
    clean: Snapshot,
}

type Case = fn(&Bleed) -> Result<String, String>;

/// The checks: a name, the check, and for a check that fails because the
/// engine lacks something, the missing piece.
const CASES: [(&str, Case, Option<&str>); 25] = [
    ("row", row, None),
    ("compiles", compiles, None),
    ("script", script, None),
    ("menu", menu, None),
    ("level_up", level_up, None),
    ("name_and_icon", name_and_icon, None),
    ("cast", cast, None),
    ("damage_over_time", damage_over_time, None),
    ("save", save, None),
    ("status_icon", status_icon, None),
    ("saber_bonus", saber_bonus, None),
    ("two_mods", two_mods, None),
    ("load_order", load_order, None),
    ("same_twice", same_twice, None),
    ("native_and_wasm", native_and_wasm, None),
    ("status_hook", status_hook, None),
    ("power_hook", power_hook, None),
    ("enemy_casts", enemy_casts, None),
    ("enemy_waits", enemy_waits, None),
    ("tactic_bid", tactic_bid, None),
    ("tactic_tie", tactic_tie, None),
    ("save_and_load", save_and_load, None),
    ("co_op", co_op, None),
    ("co_op_builds", co_op_builds, None),
    ("replay_profile", replay_profile, None),
];

pub fn probes() -> Checks {
    let data = open();
    CASES
        .iter()
        .map(|&(name, case, missing)| {
            let result = match &data {
                Err(Skip(why)) => Ok(format!("{why}: skipped")),
                Ok(Err(why)) => Err(why.clone()),
                Ok(Ok(data)) => match missing {
                    Some(missing) => sim::probe::expected_failure(missing, case(data)),
                    None => case(data),
                },
            };
            (name, result)
        })
        .collect()
}

/// Why every check is skipped.
struct Skip(String);

/// The module crate's dependency on `mod_abi`, as the repository's copy of
/// the mod names it, relative to the crate's folder.
const MOD_ABI_PATH: &str = "../../../../crates/mod_abi";

/// A copy of the mod's folder in the scratch folder `name`, with its module
/// built (`kjk mod build`) after `change` changed the module's source. The
/// copy's crate names `mod_abi` by its full path.
fn built_copy(name: &str, change: impl Fn(&str) -> String) -> Result<PathBuf, String> {
    let folder = crate::sample_mods::scratch(name);
    crate::sample_mods::copy_dir(Path::new(MOD_DIR), &folder).map_err(|error| error.to_string())?;
    let crate_dir = folder.join(crate::cli_mod_wasm::SOURCE);
    let mod_abi = Path::new(MOD_DIR).join(crate::cli_mod_wasm::SOURCE).join(MOD_ABI_PATH);
    let mod_abi = mod_abi.canonicalize().map_err(|error| format!("{}: {error}", mod_abi.display()))?;
    let edit = |file: &str, edit: &dyn Fn(&str) -> String| -> Result<(), String> {
        let path = crate_dir.join(file);
        let text = std::fs::read_to_string(&path).map_err(|error| format!("{}: {error}", path.display()))?;
        std::fs::write(&path, edit(&text)).map_err(|error| format!("{}: {error}", path.display()))
    };
    edit("Cargo.toml", &|text| text.replace(MOD_ABI_PATH, &mod_abi.to_string_lossy()))?;
    edit("src/lib.rs", &change)?;
    crate::cli_mod_wasm::build(&folder)?;
    Ok(folder)
}

/// A profile of the clean KOTOR 2 install with the mod's folder `folder` on
/// top (`sample_mods::profile`).
fn profile(folder: &Path) -> Result<Arc<LoadedProfile>, String> {
    crate::sample_mods::profile("sith-bleed-probe", &[(MOD_ID, folder)])
}

/// The data every check reads, or why every check is skipped: there is no
/// KOTOR 2 install, or the mod's module cannot be built here. The mod's rule
/// file must define the lightsaber bonus.
fn open() -> Result<Result<Bleed, String>, Skip> {
    let discovery = kjk_game::discover();
    if discovery.get(Game::Kotor2).is_none() {
        return Err(Skip("no KOTOR 2 install".into()));
    }
    crate::cli_mod_wasm::target_ready(&Path::new(MOD_DIR).join(crate::cli_mod_wasm::SOURCE)).map_err(Skip)?;
    Ok((|| {
        let folder = built_copy("sith-bleed-probe", str::to_string)?;
        let loaded = profile(&folder)?;
        let resolver = crate::sample_mods::resolver(&discovery, &loaded)?;
        let row = spells_row(&resolver, LABEL)?;
        let (key, wanted) = SABER_BONUS;
        let saber_bonus = loaded
            .rules
            .mod_number(MOD_ID, key)
            .filter(|bonus| *bonus == wanted)
            .ok_or(format!("the rule book has no mods.{MOD_ID}.{key} of {wanted}"))?;
        let (module, tag) = STAGE;
        let stage = Stage::new_with_profile(&discovery, "tsl", module, &[tag.to_string()], Some(&loaded))?;
        let target = stage.creature(tag).ok_or(format!("no {tag} in {module}"))?;
        Ok(Bleed {
            folder,
            loaded,
            resolver,
            stage,
            target,
            row,
            saber_bonus: saber_bonus as i64,
            split: OnceLock::new(),
        })
    })())
}

/// The merged tables have the mod's three rows. The `spells.2da` row comes
/// after KOTOR 2's own 282 rows, with the mod's columns, and its
/// prerequisite is Force Wound's row. The `poison.2da` and `effecticon.2da`
/// rows are at the numbers the script names. The map from install rows to
/// the engine's rows stays the identity.
fn row(data: &Bleed) -> Result<String, String> {
    let resolver = &data.resolver;
    let spells = resolver.two_da("spells").ok_or("no spells.2da")?;
    let at = usize::from(data.row);
    let wound = spells_row(resolver, WOUND)?;
    let cells: Vec<(&str, Option<String>)> =
        ["impactscript", "forcepoints", "iconresref", "castanim", "prerequisites", "forcehostile"]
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
    let other = |table: &str| resolver.two_da(table).and_then(|table| table.find("label", LABEL));
    let (poison, icon) = (other("poison"), other("effecticon"));
    let past_own = data.row >= rules::rows::Table::Spells.kotor2_rows();
    check(
        columns && past_own && poison == Some(POISON_ROW) && icon == Some(usize::from(ICON_ROW)) && resolver.rows.is_identity(),
        format!(
            "{LABEL} at spells.2da row {}, {cells:?}; poison.2da row {poison:?}, effecticon.2da row {icon:?}; \
             the row map is the identity {}",
            data.row,
            resolver.rows.is_identity()
        ),
    )
}

/// The served `sith_bleed.ncs` is `sith_bleed.nss` with each row constant
/// replaced by the row's number, as kjk's compiler compiles it against the
/// `nwscript.nss` the install serves.
fn compiles(data: &Bleed) -> Result<String, String> {
    let path = Path::new(MOD_DIR).join("override").join(format!("{SCRIPT}.nss"));
    let mut source = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    for (name, row) in ROWS {
        source = source.replace(name, &row.to_string());
    }
    let nwscript = data.resolver.read("nwscript", ResType::NSS).ok_or("no nwscript.nss")?;
    let catalog = script_ncs::catalog::Catalog::parse(&fmt_odyssey::text::code_page(&nwscript))
        .map_err(|e| e.to_string())?;
    let wanted = script_ncs::compile::compile(SCRIPT, source.as_bytes(), &|_| None, &catalog)
        .map_err(|e| format!("{SCRIPT}.nss with the row numbers does not compile: {e}"))?
        .write();
    let served = data.resolver.read(SCRIPT, ResType::NCS);
    check(
        served.as_ref() == Some(&wanted),
        format!(
            "the served {SCRIPT}.ncs has {:?} bytes; the script with the rows {ROWS:?} written in compiles to {} bytes",
            served.as_ref().map(Vec::len),
            wanted.len()
        ),
    )
}

/// The impact script runs from the `.nss` source alone. The mod's folder
/// has no compiled script, and the resolver serves a compiled
/// `sith_bleed.ncs` that kjk compiled when it loaded the profile.
fn script(data: &Bleed) -> Result<String, String> {
    let shipped = Path::new(MOD_DIR).join("override").join(format!("{SCRIPT}.ncs")).exists();
    let layer = data.resolver.find(SCRIPT, ResType::NCS).map(|found| found.layer.name.clone());
    check(
        !shipped && layer.as_deref() == Some("records"),
        format!("the mod ships {SCRIPT}.ncs {shipped}; the compiled script is served from the layer {layer:?}"),
    )
}

/// The level's script library offers the row in the hostile Force power
/// menu, with its impact script, so the row is a power only its script
/// casts (`force::scripted`).
fn menu(data: &Bleed) -> Result<String, String> {
    let library = data.stage.level.scripts().ok_or("no scripts")?;
    let offered = library.offered(data.row);
    let impact = library.impact(data.row);
    let scripted = sim::combat::force::scripted(Some(library), data.row);
    check(
        offered == sim::script::Menu::Hostile && impact == Some(SCRIPT) && scripted,
        format!("menu {offered:?}, impact script {impact:?}, a scripted power {scripted}"),
    )
}

/// Each of KOTOR 2's nine Force-using classes may pick the power at level 6 once the
/// character knows Force Wound, and not before.
fn level_up(data: &Bleed) -> Result<String, String> {
    let classes = session::classes::classes(&ResolverSource(&data.resolver));
    let wound = spells_row(&data.resolver, WOUND)?;
    let jedi: Vec<&sim::levels::Class> = classes.classes.iter().filter(|class| !class.powers.is_empty()).collect();
    let mut wrong = Vec::new();
    for (at, class) in jedi.iter().enumerate() {
        let with = classes.why_not_power(class, data.row, &[wound], 6);
        let without = classes.why_not_power(class, data.row, &[], 6);
        if with.is_some() || without != Some(sim::levels::Unpickable::Needs(wound)) {
            wrong.push(format!("class {at}: with Force Wound {with:?}, without {without:?}"));
        }
    }
    check(
        jedi.len() == 9 && wrong.is_empty(),
        format!("{} classes with powers; wrong: {wrong:?}", jedi.len()),
    )
}

/// The power wheel lists the row with the mod's own name and description,
/// and its icon is a texture the install serves.
fn name_and_icon(data: &Bleed) -> Result<String, String> {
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
    let icon = spells.resref(at, "iconresref");
    let served = icon.as_ref().is_some_and(|icon| data.resolver.texture(icon).is_some());
    let library = data.stage.level.scripts().map(|library| &**library);
    let known = Rows::default().with(data.row);
    let on_wheel = sim::combat::force::choices(&known, library).contains(&data.row);
    check(
        name == "Force Bleed" && description.contains("bleed") && served && on_wheel,
        format!("name {name:?}; description begins {:?}; icon {icon:?} served {served}; on the wheel {on_wheel}", description.chars().take(60).collect::<String>()),
    )
}

/// What a scene showed of the caster and the target, snapshot by snapshot.
struct Seen {
    /// The target's vitality (hundredths) and the time (ms after the start)
    /// of each snapshot.
    target_hp: Vec<(u64, i32)>,
    /// The caster's lowest Force points.
    caster_fp: (i32, i32),
    /// The animations the caster acted out.
    caster_acts: Vec<u16>,
    /// The moments the target showed the mod's effect icon.
    icon: Vec<u64>,
    replayed: bool,
}

/// The start of a scene on the stage, with `player` 160 units from the
/// target. The target's Fortitude save is set to `fortitude`, and its sheet
/// is changed further by `change`.
fn start_with(
    data: &Bleed,
    player: Sheet,
    fortitude: i8,
    change: impl FnOnce(&mut Sheet),
) -> Result<Snapshot, String> {
    scene_start(&data.stage, data.target, player, |sheet| {
        sheet.saves[0] = fortitude;
        change(sheet);
    })
}

/// The power cast at the target, whose Fortitude save is `fortitude`. The
/// power button is held for the first second.
fn scene(data: &Bleed, fortitude: i8) -> Result<Seen, String> {
    let stage = &data.stage;
    let start = start_with(data, caster(data.row), fortitude, |_| {})?;
    let me = seat0(&start);
    let target_id = start.entities[data.target].id;
    let row = data.row;
    let run = stage.run(&start, data.target, SCENE_MS, &mut |ms| {
        (if ms < 1000 { sim::buttons::FORCE_POWER } else { 0 }, row, 0)
    });
    let mut seen = Seen {
        target_hp: Vec::new(),
        caster_fp: (crate::scenes::fighter(&start, me).fp, i32::MAX),
        caster_acts: Vec::new(),
        icon: Vec::new(),
        replayed: run.replayed,
    };
    for snapshot in &run.snapshots {
        let at = snapshot.time_ms - start.time_ms;
        if let Some(mine) = snapshot.entities[me].fighter {
            seen.caster_fp.1 = seen.caster_fp.1.min(mine.fp);
            if let Some(acting) = mine.acting.filter(|acting| !seen.caster_acts.contains(&acting.animation)) {
                seen.caster_acts.push(acting.animation);
            }
        }
        let Some(theirs) = by_id(snapshot, target_id).and_then(|entity| entity.fighter) else {
            continue;
        };
        seen.target_hp.push((at, theirs.hp));
        if theirs.effects.icons(snapshot.time_ms).any(|icon| icon == ICON_ROW) {
            seen.icon.push(at);
        }
    }
    Ok(seen)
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
        && drops.windows(2).all(|pair| pair[1].0 - pair[0].0 == EVERY_MS)
}

/// The player selects the row and presses the power button. The cast
/// spends the row's Force points and plays the row's cast animation.
fn cast(data: &Bleed) -> Result<String, String> {
    let seen = scene(data, FAILS)?;
    let library = data.stage.level.scripts().ok_or("no scripts")?;
    let clips = library.spell(data.row).cast_clips;
    let cost = cost(data);
    let paid = seen.caster_fp.0 - seen.caster_fp.1;
    let animated = clips.iter().any(|clip| *clip != 0 && seen.caster_acts.contains(clip));
    check(
        cost == 2500 && self::paid(data, &seen) && animated && seen.replayed,
        format!(
            "cost {cost}, spent {paid} (hundredths); cast clips {clips:?}, acted {:?}; replayed {}",
            seen.caster_acts, seen.replayed
        ),
    )
}

/// The row's cost (hundredths of a Force point), as the level reads it.
fn cost(data: &Bleed) -> i32 {
    crate::sample_mods::row_cost(&data.stage, data.row)
}

/// Whether the caster spent the row's cost in `seen`. The caster regains a
/// little during the cast, so a payment within one point of the cost is the
/// cost.
fn paid(data: &Bleed, seen: &Seen) -> bool {
    seen.caster_fp.0 - seen.caster_fp.1 + 100 >= cost(data)
}

/// A target that fails the save loses 4 vitality every second for 12
/// seconds.
fn damage_over_time(data: &Bleed) -> Result<String, String> {
    let seen = scene(data, FAILS)?;
    let drops = drops(&seen.target_hp);
    check(bleeds(&drops), format!("drops (ms, hundredths) {drops:?}"))
}

/// A target that passes the save takes no damage and shows no icon, though
/// the power was cast.
fn save(data: &Bleed) -> Result<String, String> {
    let seen = scene(data, PASSES)?;
    let drops = drops(&seen.target_hp);
    let cast = paid(data, &seen);
    check(
        cast && drops.is_empty() && seen.icon.is_empty(),
        format!("cast {cast}; drops {drops:?}; icon shown at {} moments", seen.icon.len()),
    )
}

/// While the target bleeds its snapshot has the mod's effect icon, which
/// the HUD draws from `effecticon.2da` (`character::effect_icons`): a bad
/// icon with a picture the install serves.
fn status_icon(data: &Bleed) -> Result<String, String> {
    let seen = scene(data, FAILS)?;
    let table = data.resolver.two_da("effecticon").ok_or("no effecticon.2da")?;
    let at = usize::from(ICON_ROW);
    let picture = table.resref(at, "iconresref");
    let served = picture.as_ref().is_some_and(|icon| data.resolver.texture(icon).is_some());
    let bad = table.int(at, "good") == Some(0);
    let span = seen.icon.first().zip(seen.icon.last()).map(|(first, last)| last - first);
    let lasts = span.is_some_and(|span| span + 2 * EVERY_MS >= FOR_MS && span <= FOR_MS);
    check(
        served && bad && lasts,
        format!("icon {picture:?} served {served}, bad {bad}; shown for {span:?} ms"),
    )
}

/// The press script of the lightsaber scenes: the power for the first
/// second, then a pause, then attacks.
fn saber_press(row: u16) -> impl FnMut(u64) -> (u16, u16, i8) {
    move |ms: u64| match ms {
        0..1000 => (sim::buttons::FORCE_POWER, row, 0),
        1000..1500 => (0, row, 0),
        _ => (sim::buttons::ATTACK, row, 127),
    }
}

/// Whether the target of `id` shows the mod's icon in `snapshot`.
fn bleeding(snapshot: &Snapshot, id: SimId) -> bool {
    by_id(snapshot, id)
        .and_then(|entity| entity.fighter)
        .is_some_and(|fighter| fighter.effects.icons(snapshot.time_ms).any(|icon| icon == ICON_ROW))
}

/// The world of `from` on the stage with `hooks`.
fn hooked(data: &Bleed, from: &Snapshot, hooks: Hooks) -> Result<sim::SimWorld, String> {
    let mut world = world(&data.stage, from)?;
    world.set_hooks(hooks);
    Ok(world)
}

/// The caster casts the power and then attacks with a lightsaber, with no
/// hooks. The scene is split at the step before the first hit that strikes
/// while the target bleeds: one copy as it is, and one with the bleed taken
/// off the target (the lasting effects of the row and the poison).
fn split(data: &Bleed) -> Result<&Split, String> {
    data.split
        .get_or_init(|| {
            let stage = &data.stage;
            let start = start_with(data, caster(data.row), FAILS, |_| {})?;
            let target_id = start.entities[data.target].id;
            let mut scene = hooked(data, &start, Hooks::default())?;
            let mut press = saber_press(data.row);
            let snapshots = stepped(stage, &mut scene, start.clone(), (start.time_ms, SCENE_MS), (data.target, &mut press));
            let bleeding_now = snapshots
                .windows(2)
                .find(|pair| bleeding(&pair[0], target_id) && !saber_hits(&pair[0], &pair[1], target_id).is_empty())
                .map(|pair| pair[0].clone())
                .ok_or("no lightsaber hit landed while the target bled")?;
            let mut clean = bleeding_now.clone();
            if let Some(fighter) = clean.entities.iter_mut().find(|entity| entity.id == target_id).and_then(|entity| entity.fighter.as_mut()) {
                for slot in &mut fighter.effects.lasting {
                    if slot.is_some_and(|lasting| lasting.spell == data.row) {
                        *slot = None;
                    }
                }
                fighter.pack.poison = None;
            }
            if bleeding(&clean, target_id) || !bleeding(&bleeding_now, target_id) {
                return Err("the bleed could not be taken off the target".into());
            }
            Ok(Split {
                ms: bleeding_now.time_ms - start.time_ms,
                bleeding: bleeding_now,
                clean,
            })
        })
        .as_ref()
        .map_err(Clone::clone)
}

/// Sith Bleed's damage hook as the profile loaded it from the mod's WASM
/// module: the one damage hook of the stage level's mods
/// (`sim::Level::mods`), at priority 0 and load index 0.
fn wasm_damage(data: &Bleed) -> Result<Box<dyn DamageHook>, String> {
    let mods = data.stage.level.mods().ok_or("the stage's level has no mods")?;
    let hooks = mods.hooks();
    let keys: Vec<HookKey> = hooks.damage.keys().collect();
    let only = HookKey { priority: 0, mod_index: 0, entry: 0 };
    if keys != [only] {
        return Err(format!("the profile's damage hooks are at {keys:?}"));
    }
    Ok(Box::new(move |ev: &DamageCtx, effects: &[LastingView], acc: &mut DamageMod| {
        hooks.damage.iter().for_each(|hook| hook.on_damage(ev, effects, acc));
    }))
}

/// The damage hooks of the mods in `order`, each mod's load index its place
/// in `order`: Sith Bleed's (`MOD_ID`) from its WASM module, which adds the
/// mod's lightsaber bonus on a target with a running lasting effect of the
/// row, the same hook in native Rust (`NATIVE_ID`), and the mock mod's
/// (`MOCK_ID`).
fn damage_hooks(data: &Bleed, order: &[&str]) -> Result<Hooks, String> {
    let (row, bonus) = (data.row, data.saber_bonus as u32);
    let mut hooks = Hooks::default();
    for (index, id) in order.iter().enumerate() {
        let hook: Box<dyn DamageHook> = match *id {
            MOD_ID => wasm_damage(data)?,
            NATIVE_ID => Box::new(move |ev: &DamageCtx, effects: &[LastingView], acc: &mut DamageMod| {
                if ev.delivery == DeliveryKind::Lightsaber && effects.iter().any(|lasting| lasting.spell == row) {
                    acc.scale_percent(100 + bonus);
                }
            }),
            _ => Box::new(|ev: &DamageCtx, _: &[LastingView], acc: &mut DamageMod| {
                if ev.delivery == DeliveryKind::Lightsaber {
                    acc.scale_permille = MOCK_PERMILLE;
                }
            }),
        };
        let key = HookKey { priority: 0, mod_index: index as u32, entry: 0 };
        hooks.damage.insert(key, hook).map_err(|key| format!("two hooks at {key:?}"))?;
    }
    Ok(hooks)
}

/// The first lightsaber hit of the step after `from`, at `ms` after the
/// start, with the damage hooks of the mods in `order`.
fn hit(data: &Bleed, from: &Snapshot, ms: u64, order: &[&str]) -> Result<i32, String> {
    let target_id = from.entities[data.target].id;
    let mut world = hooked(data, from, damage_hooks(data, order)?)?;
    let mut press = saber_press(data.row);
    let mut same = |_: u64| press(ms);
    let after = stepped(&data.stage, &mut world, from.clone(), (from.time_ms, 1), (data.target, &mut same));
    after
        .first()
        .and_then(|after| saber_hits(from, after, target_id).first().copied())
        .ok_or(format!("no lightsaber hit at {ms} ms"))
}

/// The same lightsaber hit on the bleeding target and on the target without
/// the bleed, with the hooks of the mods in `order`.
fn hits(data: &Bleed, order: &[&str]) -> Result<(u64, i32, i32), String> {
    let split = split(data)?;
    Ok((
        split.ms,
        hit(data, &split.bleeding, split.ms, order)?,
        hit(data, &split.clean, split.ms, order)?,
    ))
}

/// Whether `damage` is `percent` percent of `base`, within one hundredth of
/// a point for the rounding of each factor.
fn is_percent(damage: i32, base: i32, percent: i64) -> bool {
    (i64::from(damage) * 100 - i64::from(base) * percent).abs() <= 100
}

/// A lightsaber hit on a bleeding target deals 10% more damage than the
/// same hit on the same target without the bleed, with Sith Bleed's damage
/// hook. Both hits take the same step from the same snapshot with the same
/// dice, so they differ only by the bleed.
fn saber_bonus(data: &Bleed) -> Result<String, String> {
    let (ms, with_bleed, without) = hits(data, &[MOD_ID])?;
    let base = hit(data, &split(data)?.bleeding, ms, &[])?;
    check(
        is_percent(with_bleed, without, 100 + data.saber_bonus) && base == without,
        format!(
            "at {ms} ms a lightsaber hit deals {with_bleed} to the bleeding target and {without} without the bleed; \
             {base} to the bleeding target with no hook"
        ),
    )
}

/// The mock mod's damage hook runs beside Sith Bleed's, after it, as the
/// mod loaded second. It sets the factor to 2 times after the bleed's
/// bonus, so the hit deals twice the hook-free damage on the bleeding target
/// and on the target without the bleed.
fn two_mods(data: &Bleed) -> Result<String, String> {
    let (ms, with_bleed, without) = hits(data, &[MOD_ID, MOCK_ID])?;
    let base = hit(data, &split(data)?.clean, ms, &[])?;
    let hooks = damage_hooks(data, &[MOD_ID, MOCK_ID])?;
    let keys: Vec<u32> = hooks.damage.keys().map(|key| key.mod_index).collect();
    check(
        is_percent(with_bleed, base, 200) && is_percent(without, base, 200) && keys == [0, 1],
        format!("the hit deals {with_bleed} bleeding and {without} without the bleed, {base} with no hook; load indices {keys:?}"),
    )
}

/// With the two mods in the other load order, the mock mod's hook runs
/// first and Sith Bleed's bonus applies after it. The bleeding target then
/// takes 10% more than twice the damage.
fn load_order(data: &Bleed) -> Result<String, String> {
    let (ms, with_bleed, without) = hits(data, &[MOCK_ID, MOD_ID])?;
    let base = hit(data, &split(data)?.clean, ms, &[])?;
    check(
        is_percent(with_bleed, base, 2 * (100 + data.saber_bonus)) && is_percent(without, base, 200),
        format!("mock mod first: the hit deals {with_bleed} bleeding and {without} without the bleed, {base} with no hook"),
    )
}

/// The final snapshot of the whole lightsaber scene from `start`, with the
/// hooks of the mods in `order`.
fn saber_scene_end(data: &Bleed, start: &Snapshot, order: &[&str]) -> Result<Snapshot, String> {
    let mut world = hooked(data, start, damage_hooks(data, order)?)?;
    let mut press = saber_press(data.row);
    stepped(&data.stage, &mut world, start.clone(), (start.time_ms, SCENE_MS), (data.target, &mut press))
        .pop()
        .ok_or("no steps".into())
}

/// The lightsaber scene with both mods' hooks, stepped twice from the same
/// snapshot with the same inputs, ends with the same hash. The hash differs
/// from the same scene's with no hooks, so the hooks changed the game.
fn same_twice(data: &Bleed) -> Result<String, String> {
    let start = start_with(data, caster(data.row), FAILS, |_| {})?;
    let both = [MOD_ID, MOCK_ID];
    let first = saber_scene_end(data, &start, &both)?.hash();
    let second = saber_scene_end(data, &start, &both)?.hash();
    let none = saber_scene_end(data, &start, &[])?.hash();
    check(
        first == second && first != none,
        format!("the end hashes are {first:?} and {second:?}; with no hooks {none:?}"),
    )
}

/// The lightsaber scene ends with the same hash in three worlds: one built
/// from the stage's level with no hook set by the probe, so that it runs
/// the hooks the profile loaded, one with the module's hook set by the
/// probe, and one with the native copy of the hook. The hash differs from
/// the scene's with no hooks.
fn native_and_wasm(data: &Bleed) -> Result<String, String> {
    let start = start_with(data, caster(data.row), FAILS, |_| {})?;
    let mut profiled = world(&data.stage, &start)?;
    let mut press = saber_press(data.row);
    let from_level = stepped(&data.stage, &mut profiled, start.clone(), (start.time_ms, SCENE_MS), (data.target, &mut press))
        .pop()
        .ok_or("no steps")?
        .hash();
    let wasm = saber_scene_end(data, &start, &[MOD_ID])?.hash();
    let native = saber_scene_end(data, &start, &[NATIVE_ID])?.hash();
    let none = saber_scene_end(data, &start, &[])?.hash();
    check(
        from_level == wasm && wasm == native && wasm != none,
        format!("the end hashes are {from_level:?} from the profile's level, {wasm:?} with the module's hook, {native:?} with the native hook; with no hooks {none:?}"),
    )
}

/// How much vitality (hundredths) the target loses in the cast scene with
/// `hooks`.
fn lost_with(data: &Bleed, hooks: Hooks) -> Result<i32, String> {
    let start = start_with(data, caster(data.row), FAILS, |_| {})?;
    let target_id = start.entities[data.target].id;
    let row = data.row;
    let mut press = move |ms: u64| (if ms < 1000 { sim::buttons::FORCE_POWER } else { 0 }, row, 0);
    let mut world = hooked(data, &start, hooks)?;
    let after = stepped(&data.stage, &mut world, start.clone(), (start.time_ms, SCENE_MS), (data.target, &mut press));
    let hp = vitality(&after, target_id);
    let first = vitality(std::slice::from_ref(&start), target_id);
    Ok(first.first().zip(hp.last()).map_or(0, |(first, last)| first - last))
}

/// A test status hook drains 10 vitality points a second from the target
/// while the row's icon effect runs on it. Over the 12 seconds of the bleed
/// the target loses 120 points more than the bleed's 48.
fn status_hook(data: &Bleed) -> Result<String, String> {
    let (row, icon) = (data.row, sim::combat::effects::Modifies::Icon.index());
    let mut hooks = Hooks::default();
    let drain = move |slot: &mut LastingView, dt_ms: u32, out: &mut StatDelta| {
        if slot.spell == row && slot.modifies == icon {
            out.vitality = -(dt_ms as i32) * DRAIN_PER_MS;
        }
    };
    hooks.status.insert(HookKey { priority: 0, mod_index: 0, entry: 0 }, Box::new(drain)).map_err(|key| format!("{key:?}"))?;
    let (plain, drained) = (lost_with(data, Hooks::default())?, lost_with(data, hooks)?);
    let wanted = (FOR_MS as i32) * DRAIN_PER_MS;
    check(
        plain == 12 * DAMAGE && (drained - plain - wanted).abs() <= 20,
        format!("the target loses {plain} hundredths without the hook and {drained} with it; the hook should add {wanted}"),
    )
}

/// A test power hook deals 7 points to the character the row is aimed at,
/// once per cast. It also names a character the cast does not name, and
/// that command is dropped.
fn power_hook(data: &Bleed) -> Result<String, String> {
    let row = data.row;
    let mut hooks = Hooks::default();
    let strike = move |ctx: &CastCtx, out: &mut EffectCmds| {
        if ctx.row != row {
            return;
        }
        for who in [ctx.target, sim::hooks::NO_ID - 1] {
            let cmd = EffectCmd { amount: POWER_HOOK_DAMAGE, damage_type: UNTYPED, ..EffectCmd::new(CmdKind::Damage, who) };
            out.push(cmd);
        }
    };
    hooks.power.insert(HookKey { priority: 0, mod_index: 0, entry: 0 }, Box::new(strike)).map_err(|key| format!("{key:?}"))?;
    let (plain, struck) = (lost_with(data, Hooks::default())?, lost_with(data, hooks)?);
    check(
        struck - plain == POWER_HOOK_DAMAGE * 100,
        format!("the target loses {plain} hundredths without the hook and {struck} with it"),
    )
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
        .filter(|event| !before.events.iter().flatten().any(|old| old.sequence == event.sequence))
        .filter(|event| matches!(event.weapon, Some(sim::combat::Delivery::Saber(_))))
        .filter(|event| matches!(event.result, sim::combat::Outcome::Hit | sim::combat::Outcome::Critical))
        .map(|event| event.damage)
        .collect()
}

/// An enemy Jedi who knows the powers of `rows` fights the player for `ms`,
/// in a world with `hooks`. The player knows no power and always fails the
/// save. Returns the snapshots of the fight and the moment it starts.
fn enemy_fight(data: &Bleed, rows: &[u16], hooks: Hooks, ms: u64) -> Result<(Vec<Snapshot>, u64), String> {
    let mut player = caster(data.row);
    player.powers = Rows::default();
    player.saves = [FAILS; 3];
    let mut start = start_with(data, player, FAILS, |enemy| {
        enemy.powers = rows.iter().fold(Rows::default(), |known, &row| known.with(row));
        enemy.max_fp = enemy.max_fp.max(100);
    })?;
    let time = start.time_ms;
    if let Some(theirs) = start.entities[data.target].fighter.as_mut() {
        theirs.mind.cast_after = time;
        theirs.fp = theirs.fp.max(10_000);
    }
    let mut world = hooked(data, &start, hooks)?;
    let mut idle = |_: u64| (0, 0, 0);
    Ok((stepped(&data.stage, &mut world, start, (time, ms), (data.target, &mut idle)), time))
}

/// Each of the enemy's casts in `fight`: the moment it spent at least
/// `least` hundredths of a Force point (ms after the start), and whether a
/// bleed from before that step still ran on the player at that moment.
fn casts_in(data: &Bleed, (snapshots, time): &(Vec<Snapshot>, u64), least: i32) -> Vec<(u64, bool)> {
    let mut casts = Vec::new();
    let (mut fp, mut before) = (10_000, None);
    for snapshot in snapshots {
        let Some(theirs) = snapshot.entities[data.target].fighter else {
            continue;
        };
        if fp - theirs.fp + 100 >= least {
            // The player's effects from before the cast, at the moment the
            // enemy chose it.
            let bled = before.is_some_and(|mine: sim::combat::Fighter| {
                mine.effects.icons(snapshot.time_ms).any(|icon| icon == ICON_ROW)
            });
            casts.push((snapshot.time_ms - time, bled));
        }
        fp = theirs.fp;
        before = snapshot.entities[seat0(snapshot)].fighter;
    }
    casts
}

/// The casts of an enemy Jedi who knows only the mod's power and fights the
/// player for 20 seconds with no hooks.
fn enemy_scene(data: &Bleed) -> Result<Vec<(u64, bool)>, String> {
    let fight = enemy_fight(data, &[data.row], Hooks::default(), 20_000)?;
    Ok(casts_in(data, &fight, cost(data)))
}

/// An enemy Jedi who knows only the mod's power casts it at the player, who
/// does not bleed yet.
fn enemy_casts(data: &Bleed) -> Result<String, String> {
    let casts = enemy_scene(data)?;
    check(
        casts.first().is_some_and(|(_, bled)| !bled),
        format!("the enemy's casts (ms, whether the player already bled): {casts:?}"),
    )
}

/// The same enemy does not cast the power again while the player still
/// bleeds from it. It casts again once the bleed has ended.
fn enemy_waits(data: &Bleed) -> Result<String, String> {
    let casts = enemy_scene(data)?;
    check(
        casts.len() >= 2 && casts.iter().all(|(_, bled)| !bled),
        format!("the enemy's casts (ms, whether the player already bled): {casts:?}"),
    )
}

/// How long a fight of the tactic checks runs, and the score of each bid of
/// their hooks. A first-party choice scores at most 1000.
const TACTIC_MS: u64 = 4000;
const TACTIC_SCORE: u32 = 2000;

/// Enemy tactic hooks, one for each (mod load index, tag, row), in order.
/// Each bids `TACTIC_SCORE` for its row with its tag, when it sees the
/// enemy's target among its foes.
fn tactic_hooks(bids: &[(u32, u16, u16)]) -> Result<Hooks, String> {
    let mut hooks = Hooks::default();
    for (entry, &(mod_index, tag, row)) in bids.iter().enumerate() {
        let bid = move |view: &AiView, out: &mut TacticBids| {
            if view.seen().iter().any(|seen| seen.foe == 1 && seen.id == view.target) {
                out.push(TacticBid { score_permille: TACTIC_SCORE, row, tag });
            }
        };
        let key = HookKey { priority: 0, mod_index, entry: entry as u32 };
        hooks.tactic.insert(key, Box::new(bid)).map_err(|key| format!("two hooks at {key:?}"))?;
    }
    Ok(hooks)
}

/// Whether the first power cast by an enemy who knows the mod's power and
/// Force Shock, with the enemy tactic hooks `hooks`, is the mod's: whether
/// the player bleeds within a second of the enemy's first cast.
fn first_cast_bleeds(data: &Bleed, hooks: Hooks) -> Result<bool, String> {
    let shock = spells_row(&data.resolver, SHOCK)?;
    let fight = enemy_fight(data, &[data.row, shock], hooks, TACTIC_MS)?;
    let least = cost(data).min(crate::sample_mods::row_cost(&data.stage, shock));
    let (at, _) = *casts_in(data, &fight, least).first().ok_or("the enemy cast nothing")?;
    let (snapshots, time) = &fight;
    let after = snapshots.iter().filter(|snapshot| (at..at + EVERY_MS).contains(&(snapshot.time_ms - time)));
    Ok(after.clone().any(|snapshot| bleeding(snapshot, snapshot.entities[seat0(snapshot)].id)))
}

/// An enemy who knows the mod's power and Force Shock casts the one its
/// chooser prefers. With a mod's tactic hook that bids for the other power,
/// it casts the other power first.
fn tactic_bid(data: &Bleed) -> Result<String, String> {
    let shock = spells_row(&data.resolver, SHOCK)?;
    let plain = first_cast_bleeds(data, Hooks::default())?;
    let other = if plain { shock } else { data.row };
    let bid = first_cast_bleeds(data, tactic_hooks(&[(0, 0, other)])?)?;
    check(
        bid != plain,
        format!("with no hook the first cast bleeds the player {plain}; with a bid for row {other} it bleeds {bid}"),
    )
}

/// One tie case: two bids as (mod load index, tag, whether the bid is for
/// the mod's power), and whether the winner is the mod's power.
type Tie = ([(u32, u16, bool); 2], bool);

/// Two bids with the same score, one for the mod's power and one for Force
/// Shock. The bid from the mod with the lower load index wins. Within one
/// mod, the bid with the lower tag wins, whichever hook comes first.
const TIES: [Tie; 4] = [
    ([(1, 0, true), (0, 0, false)], false),
    ([(0, 0, true), (1, 0, false)], true),
    ([(0, 1, true), (0, 0, false)], false),
    ([(0, 0, true), (0, 1, false)], true),
];

/// Each case of `TIES` casts the power whose bid the tie rule picks.
fn tactic_tie(data: &Bleed) -> Result<String, String> {
    let shock = spells_row(&data.resolver, SHOCK)?;
    let mut wrong = Vec::new();
    for (bids, wanted) in TIES {
        let bids = bids.map(|(mod_index, tag, bleed)| (mod_index, tag, if bleed { data.row } else { shock }));
        let won = first_cast_bleeds(data, tactic_hooks(&bids)?)?;
        if won != wanted {
            wrong.push((bids, won));
        }
    }
    check(
        wrong.is_empty(),
        format!("{} tie cases; wrong (bids as (mod, tag, row), whether the bleed won): {wrong:?}", TIES.len()),
    )
}

/// The power is cast and the target bleeds. A save is made 4 seconds in,
/// written to bytes, read back and loaded. The loaded game goes on as the
/// game that was never saved does, and the target keeps bleeding.
fn save_and_load(data: &Bleed) -> Result<String, String> {
    let stage = &data.stage;
    let start = start_with(data, caster(data.row), FAILS, |_| {})?;
    let target_id = start.entities[data.target].id;
    let row = data.row;
    let mut press = move |ms: u64| (if ms < 1000 { sim::buttons::FORCE_POWER } else { 0 }, row, 0);
    let mut world = world(stage, &start)?;
    let begun = start.time_ms;
    let before = stepped(stage, &mut world, start.clone(), (begun, 4000), (data.target, &mut press));
    let saved_at = before.last().ok_or("no steps")?.clone();
    let (loaded, mut reloaded) = saved_and_loaded(stage, &world, &saved_at)?;
    let on = (begun, SCENE_MS);
    let unbroken = stepped(stage, &mut world, saved_at.clone(), on, (data.target, &mut press));
    let after = stepped(stage, &mut reloaded, loaded.snapshot.clone(), on, (data.target, &mut press));
    let (unbroken, after) = (vitality(&unbroken, target_id), vitality(&after, target_id));
    let bled_on = after.first().zip(after.last()).is_some_and(|(first, last)| last < first);
    check(
        !after.is_empty() && after == unbroken && bled_on,
        format!(
            "after the load the target went from {:?} to {:?}; without the save from {:?} to {:?}",
            after.first(),
            after.last(),
            unbroken.first(),
            unbroken.last()
        ),
    )
}

/// A client rebuilds the host's snapshot of the bleeding target from the
/// snapshot codec's keyframe (`net::codec`), as a co-op client does. The
/// client's copy of the target has the same lasting effects, icon and
/// poison as the host's.
fn co_op(data: &Bleed) -> Result<String, String> {
    let stage = &data.stage;
    let start = start_with(data, caster(data.row), FAILS, |_| {})?;
    let target_id = start.entities[data.target].id;
    let row = data.row;
    let run = stage.run(&start, data.target, 4000, &mut |ms| {
        (if ms < 1000 { sim::buttons::FORCE_POWER } else { 0 }, row, 0)
    });
    let host = run.snapshots.last().ok_or("no steps")?;
    let mut frame = Vec::new();
    net::codec::encode(None, &host.split(), &mut frame);
    let parts = net::codec::decode(None, &frame).map_err(|e| format!("the frame does not decode: {e:?}"))?;
    let client = Snapshot::join(&parts).map_err(|e| format!("the parts do not join: {e:?}"))?;
    let fighter = |snapshot: &Snapshot| by_id(snapshot, target_id).and_then(|entity| entity.fighter);
    let (on_host, on_client) = (fighter(host), fighter(&client));
    let now = host.time_ms;
    let icon = |fighter: Option<sim::combat::Fighter>| {
        fighter.is_some_and(|fighter| fighter.effects.icons(now).any(|icon| icon == ICON_ROW))
    };
    let poisoned = |fighter: Option<sim::combat::Fighter>| fighter.is_some_and(|fighter| fighter.pack.poison.is_some());
    let same = on_host.map(|f| (f.effects, f.pack.poison, f.hp)) == on_client.map(|f| (f.effects, f.pack.poison, f.hp));
    check(
        same && icon(on_host) && poisoned(on_host),
        format!(
            "{} bytes; the host's target shows the icon {} and is poisoned {}; the client's copy is the same {same}",
            frame.len(),
            icon(on_host),
            poisoned(on_host)
        ),
    )
}

/// Two co-op peers whose profiles have different builds of Sith Bleed's
/// module do not join. The second build is made from the mod's source with
/// one number changed. The host's check of the peer's game data refuses it,
/// and the refusal names the mod's module. A peer with the same build is
/// let in.
fn co_op_builds(data: &Bleed) -> Result<String, String> {
    let (from, to) = ("1000.0", "999.0");
    let changed = |text: &str| text.replace(from, to);
    let other = built_copy("sith-bleed-other-build", changed)?;
    let module = |folder: &Path| std::fs::read(folder.join("sith_bleed.wasm")).map_err(|error| error.to_string());
    if module(&other)? == module(&data.folder)? {
        return Err(format!("changing {from} to {to} in the module's source left the module the same"));
    }
    let discovery = kjk_game::discover();
    let credentials = |loaded: &LoadedProfile| -> Result<net::handshake::Credentials, String> {
        let games = kjk_game::world_data_with_profile(&discovery, &[Game::Kotor2], Some(loaded), &|_| {})?;
        Ok(kjk_game::solo::credentials_with_rules("peer", games, &loaded.rules))
    };
    let host = credentials(&data.loaded)?;
    let same = net::handshake::Credentials::check(&host, &credentials(&data.loaded)?);
    let refused = net::handshake::Credentials::check(&host, &credentials(profile(&other)?.as_ref())?);
    let why = refused.as_ref().err().map(ToString::to_string).unwrap_or_else(String::new);
    check(
        same.is_ok() && why.contains(&format!("WASM module of the mod {MOD_ID}")),
        format!("the same build joins: {}; the other build is refused: \"{why}\"", same.is_ok()),
    )
}

/// The ticks a rewind of `timing` steps again.
const REWIND: u64 = 50;

/// The step time of the lightsaber scene (`kjk sim rates --sith-bleed`, the
/// findings in `docs/wasm-host-findings.md`): with no hooks, with the
/// native copy of Sith Bleed's damage hook, and with the mod's WASM module
/// as the profile loaded it. Each case runs `runs` times
/// (`sim::timing::time`). The native case also counts the damage hook's
/// calls with a second hook that does nothing else. The result is a
/// Markdown table, or why the scene cannot be timed here.
pub fn timing(runs: usize) -> Result<String, String> {
    let data = match open() {
        Err(Skip(why)) => return Err(format!("{why}: the lightsaber scene is not timed")),
        Ok(data) => data?,
    };
    let stage = &data.stage;
    let start = start_with(&data, caster(data.row), FAILS, |_| {})?;
    let me = seat0(&start);
    let (row, target) = (data.row, data.target);
    let input = |last: &Snapshot| {
        let mut input = sim::TickInput::default();
        input.insert(sim::Seat(0), crate::scenes::aim(last, me, target, saber_press(row)(last.time_ms - start.time_ms)));
        input
    };
    let make = || world(stage, &start).expect("the stage's world");
    let calls = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let counted = |order: &[&str]| {
        let mut hooks = damage_hooks(&data, order).expect("the stage's hooks");
        let calls = calls.clone();
        let count = move |_: &DamageCtx, _: &[LastingView], _: &mut DamageMod| {
            calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        };
        let key = HookKey { priority: 0, mod_index: 1, entry: 0 };
        hooks.damage.insert(key, Box::new(count)).expect("one hook at the counter's key");
        hooks
    };
    damage_hooks(&data, &[MOD_ID])?;
    let none = Hooks::default;
    let native = || counted(&[NATIVE_ID]);
    let wasm = || damage_hooks(&data, &[MOD_ID]).expect("the module's hook");
    let cases = [
        sim::timing::Case { name: "no hooks", hooks: &none },
        sim::timing::Case { name: "native Sith Bleed damage hook", hooks: &native },
        sim::timing::Case { name: "WASM Sith Bleed damage hook", hooks: &wasm },
    ];
    let ticks = SCENE_MS * u64::from(stage.rate.hz()) / 1000;
    let scene = sim::timing::Scene {
        level: &stage.level,
        start: &start,
        world: &make,
        rate: stage.rate,
        input: &input,
        ticks,
        rewind: REWIND,
    };
    let timed = sim::timing::time(&scene, &cases, runs);
    if timed[1].end != timed[2].end || timed[0].end == timed[1].end {
        return Err(format!("the end hashes differ from what the probe `native_and_wasm` finds: {timed:?}"));
    }
    let characters = start.entities.iter().filter(|entity| entity.fighter.is_some()).count();
    // A rewind's steps are predictions, which run no damage hook.
    let steps = runs as u64 * ticks;
    Ok(format!(
        "### Sith Bleed's lightsaber scene ({}, {} Hz, {ticks} ticks a run, median of {runs} runs)\n\n{}{}\n\
         The damage hook ran {:.3} times in a step of the authority ({} calls in {steps} steps).\n",
        std::env::consts::OS,
        stage.rate.hz(),
        sim::timing::header(REWIND),
        sim::timing::rows(characters, &timed),
        calls.load(std::sync::atomic::Ordering::Relaxed) as f64 / steps as f64,
        calls.load(std::sync::atomic::Ordering::Relaxed),
    ))
}

/// A recording of a scene on the stage names the profile's digest, and it
/// still does after it is written to bytes and read back. It replays in the
/// level built with the profile. A level built without the profile refuses
/// it before the first step, with a message that says why.
fn replay_profile(data: &Bleed) -> Result<String, String> {
    let start = start_with(data, caster(data.row), FAILS, |_| {})?;
    let mut press = saber_press(data.row);
    let run = data.stage.run(&start, data.target, 3000, &mut press);
    let level = &data.stage.level;
    let read = sim::Recording::decode(&run.recording.encode())
        .map_err(|error| format!("the recording does not read back: {error:?}"))?;
    let named = read.profile == Some(level.profile_digest()) && level.profile_digest().is_some();
    let replays = read.play(level).is_ok_and(|end| end.hash() == read.end);
    let without = level.clone().with_mods(None);
    let refused = read.play(&without).err().and_then(|divergence| divergence.reason).unwrap_or_else(String::new);
    // For a check of `kjk sim replay --profile` by hand: the recording and
    // the profile it was made with, written to the folder that
    // `KJK_SITH_BLEED_EXPORT` names.
    if let Ok(folder) = std::env::var("KJK_SITH_BLEED_EXPORT") {
        let folder = Path::new(&folder);
        std::fs::create_dir_all(folder)
            .and_then(|()| std::fs::write(folder.join("sith-bleed.kjkr"), run.recording.encode()))
            .and_then(|()| std::fs::write(folder.join("sith-bleed.toml"), data.loaded.profile.to_toml()))
            .map_err(|error| format!("{}: {error}", folder.display()))?;
    }
    check(
        named && replays && refused.contains("Replay it with the profile it was made with"),
        format!("the recording names the profile {named}, replays {replays}; without the profile: \"{refused}\""),
    )
}
