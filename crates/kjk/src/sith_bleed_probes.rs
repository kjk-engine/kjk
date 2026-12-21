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
//! The other hook checks run native Rust hooks and the test guest `doubler`
//! (`crates/wasm_host/guests`) compiled to WebAssembly. The checks register
//! native hooks directly in the worlds they step, and load each of `doubler`'s
//! four other hooks (`kjk_tick`, `kjk_apply`, `kjk_score` and `kjk_eval_move`)
//! through a mod manifest and `session::mod_hooks` to compare them with native
//! Rust copies. One check runs a native copy of Sith Bleed's damage hook
//! beside the sample mod's WebAssembly module.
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
use std::path::Path;
use std::sync::Arc;

use fmt_odyssey::ResType;
use kjk_game::profile::LoadedProfile;
use sim::combat::effects::{Lasting, Modifies};
use sim::combat::sheet::{Rows, Sheet};
use sim::hooks::wasm::{
    EXPORT_DAMAGE, EXPORT_POWER, EXPORT_SABER_MOVE, EXPORT_STATUS, EXPORT_TACTIC,
};
use sim::hooks::{
    AiView, CastCtx, CmdKind, CompRowRef, CompWrite, ComponentDescriptor, ComponentRowMut,
    ComponentSize, ComponentSync, ComponentTick, DamageCtx, DamageHook, DamageMod, DeliveryKind,
    EffectCmd, EffectCmds, HookKey, Hooks, LastingView, ModHooks, MoveActor, MoveMod, SourceKind,
    StatDelta, StatusEffect, StatusEntry, TacticBid, TacticBids, UNTYPED, read_u64_le,
    write_u64_le,
};
use sim::levels::{Class, Classes};
use sim::probe::{Checks, Ran, check};
use sim::{SimId, Snapshot};
use vfs::Game;
use vfs::resolver::Resolver;

use crate::modules::ResolverSource;
use crate::sample_mods::{
    Scratch, by_id, caster, resolver, row_cost, saved_and_loaded, scene_start, spells_row, stepped,
    vitality, world as scene_world,
};
use crate::scenes::{Stage, seat0};

/// The sample mod's folder in the repository.
const MOD_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../samples/mods/sith-bleed");

/// The workspace of the test guests (`doubler`, among others) in the
/// repository.
const GUESTS_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../crates/wasm_host/guests");

/// The mod's ID.
const MOD_ID: &str = "sith-bleed";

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

/// A first-party hostile power that the tactic checks' enemy knows beside
/// the mod's. It is not on the line of the mod's power, so the enemy's
/// chooser lists both.
const SHOCK: &str = "FORCE_POWER_SHOCK";

/// A first-party heal that the enemy of `tactic_refused` knows beside the
/// mod's power.
const CURE: &str = "FORCE_POWER_CURE";

/// The row the script names by its label (`ROW_EFFECTICON_SITH_BLEED` in
/// `sith_bleed.nss`), as the merge numbers it on a clean KOTOR 2 install.
const ROWS: [(&str, usize); 1] = [("ROW_EFFECTICON_SITH_BLEED", 114)];
const ICON_ROW: u16 = ROWS[0].1 as u16;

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

/// What a scene's caster does at a sim time since the scene's start:
/// buttons, the power the Force button casts, forward movement.
type Script<'a> = dyn FnMut(u64) -> (u16, u16, i8) + 'a;

/// The clean KOTOR 2 install with the mod, the stage the power is cast on,
/// the mod's row number, and the lightsaber bonus (percent) the mod's rule
/// file defines. The scenes that several checks read are stepped once, when
/// the first of those checks asks for them.
struct Bleed {
    /// The copy of the mod's folder with its built module.
    folder: Scratch,
    loaded: Arc<LoadedProfile>,
    resolver: Resolver,
    stage: Stage,
    target: usize,
    row: u16,
    saber_bonus: i64,
    /// The scene `scene(FAILS)`, recorded and replayed.
    failing: OnceCell<Result<Seen, String>>,
    /// The enemy's casts in `enemy_scene`.
    enemy: OnceCell<Result<Vec<(u64, u64)>, String>>,
    /// The lightsaber scene split at its first hit on the bleeding target.
    split: OnceCell<Result<Split, String>>,
    /// The scratch folder and built bytes of the test guest `doubler`.
    doubler: OnceCell<Result<(Scratch, Vec<u8>), String>>,
}

/// The step before the first lightsaber hit that strikes the target while
/// it bleeds: when it is (ms after the start), the snapshot, and the same
/// snapshot with the bleed taken off the target.
struct Split {
    ms: u64,
    bleeding: Snapshot,
    clean: Snapshot,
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
    fn enemy_casts(&self) -> Result<&[(u64, u64)], String> {
        let casts = self.enemy.get_or_init(|| enemy_scene(self));
        casts.as_deref().map_err(Clone::clone)
    }

    /// The lightsaber scene split at its first hit on the bleeding target.
    /// The checks of the damage hooks read this one scene.
    fn split(&self) -> Result<&Split, String> {
        self.split
            .get_or_init(|| split(self))
            .as_ref()
            .map_err(Clone::clone)
    }

    /// Builds the test guest `doubler` once into a scratch folder and returns
    /// that folder and the module's bytes.
    fn doubler(&self) -> Result<(&Scratch, &[u8]), String> {
        let built = self.doubler.get_or_init(|| {
            let scratch = crate::sample_mods::scratch("sith-bleed-doubler");
            let bytes = build_doubler(&scratch.path().join("doubler-target"))?;
            Ok((scratch, bytes))
        });
        built
            .as_ref()
            .map(|(scratch, bytes)| (scratch, bytes.as_slice()))
            .map_err(Clone::clone)
    }
}

type Case = fn(&Bleed) -> Ran;

/// The checks: a name, the check, and for a check that fails because the
/// engine lacks something, the missing piece.
const CASES: [(&str, Case, Option<&str>); 34] = [
    ("row", row, None),
    ("compiles", compiles, None),
    ("script", script, None),
    ("menu", menu, None),
    ("level_up", level_up, None),
    ("level_up_chart", level_up_chart, None),
    ("on_wheel", on_wheel, None),
    ("icon", icon, None),
    ("name", name, None),
    ("cast", cast, None),
    ("cast_key", cast_key, None),
    ("damage_over_time", damage_over_time, None),
    ("save", save, None),
    ("status_icon", status_icon, None),
    ("saber_bonus", saber_bonus, None),
    ("two_mods", two_mods, None),
    ("load_order", load_order, None),
    ("same_twice", same_twice, None),
    ("native_and_wasm", native_and_wasm, None),
    ("wasm_saber_move_hook", wasm_saber_move_hook, None),
    ("status_hook", status_hook, None),
    ("wasm_status_hook", wasm_status_hook, None),
    ("power_hook", power_hook, None),
    ("wasm_power_hook", wasm_power_hook, None),
    ("enemy_casts", enemy_casts, None),
    ("enemy_waits", enemy_waits, None),
    ("tactic_bid", tactic_bid, None),
    ("tactic_tie", tactic_tie, None),
    ("tactic_refused", tactic_refused, None),
    ("wasm_tactic_hook", wasm_tactic_hook, None),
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
                    None => case(data).and_then(|verdict| verdict),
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
/// copy's crate names `mod_abi` by its full path. Dropping the copy deletes
/// the folder.
fn built_copy(name: &str, change: impl Fn(&str) -> String) -> Result<Scratch, String> {
    let scratch = crate::sample_mods::scratch(name);
    let folder = scratch.path();
    crate::sample_mods::copy_dir(Path::new(MOD_DIR), folder).map_err(|error| error.to_string())?;
    let crate_dir = folder.join(crate::cli_mod_wasm::SOURCE);
    let mod_abi = Path::new(MOD_DIR)
        .join(crate::cli_mod_wasm::SOURCE)
        .join(MOD_ABI_PATH);
    let mod_abi = mod_abi
        .canonicalize()
        .map_err(|error| format!("{}: {error}", mod_abi.display()))?;
    let edit = |file: &str, edit: &dyn Fn(&str) -> String| -> Result<(), String> {
        let path = crate_dir.join(file);
        let text = std::fs::read_to_string(&path)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        std::fs::write(&path, edit(&text)).map_err(|error| format!("{}: {error}", path.display()))
    };
    edit("Cargo.toml", &|text| {
        text.replace(MOD_ABI_PATH, &mod_abi.to_string_lossy())
    })?;
    edit("src/lib.rs", &change)?;
    crate::cli_mod_wasm::build(folder)?;
    Ok(scratch)
}

/// A profile of the clean KOTOR 2 install with the mod's folder `folder` on
/// top (`sample_mods::profile`).
fn profile(folder: &Path) -> Result<Arc<LoadedProfile>, String> {
    crate::sample_mods::profile("sith-bleed-probe", &[(MOD_ID, folder)])
}

/// The data every check reads, or why every check is skipped: there is no
/// KOTOR 2 install, or the mod's module cannot be built here. The mod's rule
/// file must define the lightsaber bonus. The install is opened once for the
/// profile (`kjk_game::installs::open_with_profile` keeps it), so the stage
/// that opens the same profile reads the same files.
fn open() -> Result<Result<Bleed, String>, Skip> {
    let discovery = kjk_game::discover();
    if discovery.get(Game::Kotor2).is_none() {
        return Err(Skip("no KOTOR 2 install".into()));
    }
    crate::cli_mod_wasm::target_ready(&Path::new(MOD_DIR).join(crate::cli_mod_wasm::SOURCE))
        .map_err(Skip)?;
    Ok((|| {
        let folder = built_copy("sith-bleed-probe", str::to_string)?;
        let loaded = profile(folder.path())?;
        let resolver = resolver(&discovery, &loaded)?;
        let row = spells_row(&resolver, LABEL)?;
        let (key, wanted) = SABER_BONUS;
        let saber_bonus = loaded
            .rules
            .mod_number(MOD_ID, key)
            .filter(|bonus| *bonus == wanted)
            .ok_or(format!(
                "the rule book has no mods.{MOD_ID}.{key} of {wanted}"
            ))?;
        let (module, tag) = STAGE;
        let stage =
            Stage::new_with_profile(&discovery, "tsl", module, &[tag.to_string()], Some(&loaded))?;
        let target = stage.creature(tag).ok_or(format!("no {tag} in {module}"))?;
        Ok(Bleed {
            folder,
            loaded,
            resolver,
            stage,
            target,
            row,
            saber_bonus: saber_bonus as i64,
            failing: OnceCell::new(),
            enemy: OnceCell::new(),
            split: OnceCell::new(),
            doubler: OnceCell::new(),
        })
    })())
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
        columns && past_own && poison.is_none() && icon == Some(usize::from(ICON_ROW)) && identity,
        format!(
            "{LABEL} at spells.2da row {}, {cells:?}; poison.2da row {poison:?}, effecticon.2da row {icon:?}; \
             the row map is the identity {identity}",
            data.row
        ),
    ))
}

/// The served `sith_bleed.ncs` is `sith_bleed.nss` with each row constant
/// replaced by the row's number, as kjk's compiler compiles it against the
/// `nwscript.nss` the install serves.
fn compiles(data: &Bleed) -> Ran {
    let path = Path::new(MOD_DIR)
        .join("override")
        .join(format!("{SCRIPT}.nss"));
    let mut source =
        std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    for (name, row) in ROWS {
        source = source.replace(name, &row.to_string());
    }
    let nwscript = data
        .resolver
        .read("nwscript", ResType::NSS)
        .ok_or("no nwscript.nss")?;
    let catalog = script_ncs::catalog::Catalog::parse(&fmt_odyssey::text::code_page(&nwscript))
        .map_err(|e| e.to_string())?;
    let wanted = script_ncs::compile::compile(SCRIPT, source.as_bytes(), &|_| None, &catalog)
        .map_err(|e| format!("{SCRIPT}.nss with the row numbers does not compile: {e}"))?
        .write();
    let served = data.resolver.read(SCRIPT, ResType::NCS);
    Ok(check(
        served.as_ref() == Some(&wanted),
        format!(
            "the served {SCRIPT}.ncs has {:?} bytes; the script with the rows {ROWS:?} written in compiles to {} bytes",
            served.as_ref().map(Vec::len),
            wanted.len()
        ),
    ))
}

/// The impact script runs from the `.nss` source alone. The mod's folder
/// has no compiled script, and the resolver serves a compiled
/// `sith_bleed.ncs` that kjk compiled when it loaded the profile.
fn script(data: &Bleed) -> Ran {
    let shipped = Path::new(MOD_DIR)
        .join("override")
        .join(format!("{SCRIPT}.ncs"))
        .exists();
    let layer = data
        .resolver
        .find(SCRIPT, ResType::NCS)
        .map(|found| found.layer.name.clone());
    Ok(check(
        !shipped && layer.as_deref() == Some("records"),
        format!(
            "the mod ships {SCRIPT}.ncs {shipped}; the compiled script is served from the layer {layer:?}"
        ),
    ))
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
/// target (`sample_mods::scene_start`). The target's Fortitude save is set
/// to `fortitude`, and its sheet is changed further by `change`.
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
    let mut world = scene_world(&data.stage, start)?;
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
    let start = start_with(data, caster(data.row), fortitude, |_| {})?;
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

/// Pressing Sith Bleed's declared `cast` key (`[inputs.cast_bleed]`, default
/// `KeyO`) resolves `SITH_BLEED` via `bar_view::mod_cast_use` and casts Force
/// Bleed on the aimed target.
fn cast_key(data: &Bleed) -> Ran {
    let settings = kjk_game::settings::Settings::defaults();
    let mod_keys = settings.mod_keys(&data.loaded.inputs);
    let (entry, binding) = mod_keys
        .entries
        .iter()
        .find(|(e, _)| e.mod_id == MOD_ID && e.input_id == "cast_bleed")
        .ok_or("sith-bleed did not declare [inputs.cast_bleed]")?;
    let binding = binding.ok_or("cast_bleed has no default binding")?;
    let power_label = match &entry.kind {
        session::mod_hooks::ResolvedModInputKind::Cast { power } => power.clone(),
        other => return Err(format!("expected Cast input, got {other:?}")),
    };
    let mut keys = bevy::input::ButtonInput::<bevy::prelude::KeyCode>::default();
    if let kjk_game::settings::Input::Key(code) = binding.input {
        keys.press(code);
    }
    let read = mod_keys.read(Some(&keys), None);
    let key_down = read
        .iter()
        .any(|(idx, on, went)| mod_keys.entries[*idx].0.input_id == "cast_bleed" && *on && *went);
    if !key_down {
        return Err(format!(
            "pressing {:?} did not trigger cast_bleed",
            binding.name()
        ));
    }

    let start = start_with(data, caster(data.row), FAILS, |_| {})?;
    let me = seat0(&start);
    let me_id = start.entities[me].id;
    let target_id = start.entities[data.target].id;
    let mut world = scene_world(&data.stage, &start)?;
    let start_fp = by_id(&start, me_id)
        .and_then(|e| e.fighter)
        .map_or(0, |f| f.fp);
    let mut last = start.clone();
    let mut cast_triggered = false;
    let ticks = 150;
    for t in 0..ticks {
        let pressed = t < 20;
        #[cfg(feature = "combat-action")]
        let used = if pressed {
            game_action_hud::bar_view::mod_cast_use(
                &last,
                sim::Seat(0),
                &data.stage.level,
                &power_label,
                Some(target_id.0),
                t == 0,
                true,
            )
        } else {
            None
        };
        #[cfg(not(feature = "combat-action"))]
        let used: Option<kjk_game::hud_api::BarUse> = {
            let _ = (&pressed, &power_label, &target_id);
            None
        };
        let mut buttons = 0u16;
        let mut force = 0u16;
        let mut holds = 0u16;
        let mut input = sim::TickInput::default();
        if let Some(used) = used {
            if used.force.is_some() || !used.actions.is_empty() {
                cast_triggered = true;
            }
            force = used.force.unwrap_or(0);
            buttons |= used.buttons;
            holds |= used.holds;
            for act in used.actions {
                input.act(sim::Seat(0), act);
            }
        }
        let mut cmd = crate::scenes::aim(&last, me, data.target, (buttons, force, 0));
        cmd.holds |= holds;
        input.insert(sim::Seat(0), cmd);
        let tick = last.tick + 1;
        last = sim::step(
            &mut world,
            tick,
            &input,
            data.stage.rate.msec(tick),
            sim::StepReason::Authority,
        );
    }
    let end_fp = by_id(&last, me_id)
        .and_then(|e| e.fighter)
        .map_or(0, |f| f.fp);
    let spent = start_fp - end_fp;
    let bled = by_id(&last, target_id)
        .and_then(|e| e.fighter)
        .is_some_and(|f| {
            f.effects
                .lasting
                .iter()
                .flatten()
                .any(|l| l.spell == data.row)
        });
    Ok(check(
        cast_triggered && spent + 100 >= cost(data) && bled,
        format!(
            "key {}, cast_triggered={cast_triggered}, spent={spent} (cost {}), target_bled={bled}",
            binding.name(),
            cost(data)
        ),
    ))
}

/// The row's cost (hundredths of a Force point), as the level reads it.
fn cost(data: &Bleed) -> i32 {
    row_cost(&data.stage, data.row)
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
        .is_some_and(|fighter| {
            fighter
                .effects
                .icons(snapshot.time_ms)
                .any(|icon| icon == ICON_ROW)
        })
}

/// The world of `from` on the stage with `hooks`.
fn hooked(data: &Bleed, from: &Snapshot, hooks: Hooks) -> Result<sim::SimWorld, String> {
    let mut world = scene_world(&data.stage, from)?;
    world.set_hooks(hooks);
    Ok(world)
}

/// The caster casts the power and then attacks with a lightsaber, with the
/// profile's hooks so `[components.bleed]` is attached. The scene is split at
/// the step before the first hit that strikes while the target bleeds: one
/// copy as it is, and one with the bleed taken off the target (the lasting
/// effects of the row and the `[components.bleed]` row).
fn split(data: &Bleed) -> Result<Split, String> {
    let start = start_with(data, caster(data.row), FAILS, |_| {})?;
    let target_id = start.entities[data.target].id;
    let mut scene = scene_world(&data.stage, &start)?;
    let snapshots = stepped(
        &data.stage,
        &mut scene,
        start.clone(),
        (start.time_ms, SCENE_MS),
        (data.target, &mut saber_press(data.row)),
    );
    let bleeding_now = snapshots
        .windows(2)
        .find(|pair| {
            bleeding(&pair[0], target_id) && !saber_hits(&pair[0], &pair[1], target_id).is_empty()
        })
        .map(|pair| pair[0].clone())
        .ok_or("no lightsaber hit landed while the target bled")?;
    let mut clean = bleeding_now.clone();
    if let Some(fighter) = clean
        .entities
        .iter_mut()
        .find(|entity| entity.id == target_id)
        .and_then(|entity| entity.fighter.as_mut())
    {
        for slot in &mut fighter.effects.lasting {
            if slot.is_some_and(|lasting| lasting.spell == data.row) {
                *slot = None;
            }
        }
        fighter.pack.poison = None;
    }
    sim::components::retain_section_entities(clean.mod_components.as_mut_vec(), |id| {
        id != target_id
    });
    if bleeding(&clean, target_id) {
        return Err("the bleed could not be taken off the target".into());
    }
    Ok(Split {
        ms: bleeding_now.time_ms - start.time_ms,
        bleeding: bleeding_now,
        clean,
    })
}

/// Forwards `DamageHook` calls (including component reads and writes) to the
/// WASM module's damage hook.
struct WasmDamageForward(Arc<Hooks>);

impl DamageHook for WasmDamageForward {
    fn on_damage(&self, ev: &DamageCtx, effects: &[LastingView], acc: &mut DamageMod) {
        self.0
            .damage
            .iter()
            .for_each(|hook| hook.on_damage(ev, effects, acc));
    }

    fn on_damage_with_components(
        &self,
        ev: &DamageCtx,
        effects: &[LastingView],
        comp_rows: &[CompRowRef<'_>],
        acc: &mut DamageMod,
        writes: &mut Vec<CompWrite>,
    ) {
        self.0
            .damage
            .iter()
            .for_each(|hook| hook.on_damage_with_components(ev, effects, comp_rows, acc, writes));
    }
}

/// Forwards `ComponentTick` calls to the WASM module's component tick hook.
struct WasmCompTickForward(Arc<Hooks>);

impl ComponentTick for WasmCompTickForward {
    fn tick_component(
        &self,
        now_ms: u64,
        dt_ms: u32,
        comp_index: u16,
        stride: u16,
        rows: &mut [ComponentRowMut],
        deltas: &mut [StatDelta],
    ) {
        self.0
            .component_tick
            .iter()
            .for_each(|hook| hook.tick_component(now_ms, dt_ms, comp_index, stride, rows, deltas));
    }
}

/// Native Rust mirror of Sith Bleed's `kjk_on_damage`.
struct NativeBleedDamage {
    row: u16,
    bonus: u32,
}

impl DamageHook for NativeBleedDamage {
    fn on_damage(&self, _ev: &DamageCtx, _effects: &[LastingView], _acc: &mut DamageMod) {}

    fn on_damage_with_components(
        &self,
        ev: &DamageCtx,
        _effects: &[LastingView],
        comp_rows: &[CompRowRef<'_>],
        acc: &mut DamageMod,
        writes: &mut Vec<CompWrite>,
    ) {
        if ev.source == SourceKind::Script && ev.spell == self.row {
            let mut buf = [0u8; 8];
            write_u64_le(&mut buf, 0, ev.now_ms.saturating_add(FOR_MS));
            writes.push(CompWrite::Set {
                comp_index: 0,
                bytes: buf.to_vec(),
            });
            return;
        }
        if ev.delivery != DeliveryKind::Lightsaber {
            return;
        }
        let bleeds = comp_rows
            .iter()
            .find(|r| r.entity == ev.target && r.comp_index == 0)
            .and_then(|r| read_u64_le(r.bytes, 0))
            .is_some_and(|end_ms| ev.now_ms < end_ms);
        if bleeds {
            acc.scale_percent(100 + self.bonus);
        }
    }
}

/// Native Rust mirror of Sith Bleed's `kjk_component_tick`.
struct NativeBleedTick;

impl ComponentTick for NativeBleedTick {
    fn tick_component(
        &self,
        now_ms: u64,
        dt_ms: u32,
        comp_index: u16,
        stride: u16,
        rows: &mut [ComponentRowMut],
        deltas: &mut [StatDelta],
    ) {
        if comp_index != 0 || stride < 8 {
            return;
        }
        let prev_now = now_ms.saturating_sub(u64::from(dt_ms));
        for (row, delta) in rows.iter_mut().zip(deltas.iter_mut()) {
            let Some(end) = read_u64_le(&row.bytes, 0) else {
                continue;
            };
            let start = end.saturating_sub(FOR_MS);
            if now_ms >= end {
                row.remove = true;
                continue;
            }
            if now_ms > start {
                let cur_sec = (now_ms - start) / EVERY_MS;
                let prev_sec = prev_now.saturating_sub(start) / EVERY_MS;
                if cur_sec > prev_sec {
                    delta.vitality = -DAMAGE;
                }
            }
        }
    }
}

/// Sith Bleed's hooks as the profile loaded them from the mod's WASM module.
fn wasm_bleed_hooks(data: &Bleed) -> Result<Arc<Hooks>, String> {
    let mods = data
        .stage
        .level
        .mods()
        .ok_or("the stage's level has no mods")?;
    let hooks = mods.hooks();
    let keys: Vec<HookKey> = hooks.damage.keys().collect();
    let only = HookKey {
        priority: 0,
        mod_index: 0,
        entry: 0,
    };
    if keys != [only] {
        return Err(format!("the profile's damage hooks are at {keys:?}"));
    }
    Ok(Arc::new(hooks))
}

/// The damage (and component-tick) hooks of the mods in `order`, each mod's
/// load index its place in `order`: Sith Bleed's (`MOD_ID`) from its WASM
/// module, the same hooks in native Rust (`NATIVE_ID`), and the mock mod's
/// (`MOCK_ID`).
fn damage_hooks(data: &Bleed, order: &[&str]) -> Result<Hooks, String> {
    let (row, bonus) = (data.row, data.saber_bonus as u32);
    let mut hooks = Hooks::default();
    for (index, id) in order.iter().enumerate() {
        let key = HookKey {
            priority: 0,
            mod_index: index as u32,
            entry: 0,
        };
        match *id {
            MOD_ID => {
                let loaded = wasm_bleed_hooks(data)?;
                hooks.components.push(ComponentDescriptor {
                    mod_id: MOD_ID.into(),
                    component_id: "bleed".into(),
                    size: ComponentSize::Fixed(8),
                    sync: ComponentSync::AllPeers,
                    mod_index: index as u32,
                    local_index: 0,
                });
                hooks
                    .damage
                    .insert(key, Box::new(WasmDamageForward(Arc::clone(&loaded))))
                    .map_err(|key| format!("two hooks at {key:?}"))?;
                hooks
                    .component_tick
                    .insert(key, Box::new(WasmCompTickForward(loaded)))
                    .map_err(|key| format!("two hooks at {key:?}"))?;
            }
            NATIVE_ID => {
                hooks.components.push(ComponentDescriptor {
                    mod_id: MOD_ID.into(),
                    component_id: "bleed".into(),
                    size: ComponentSize::Fixed(8),
                    sync: ComponentSync::AllPeers,
                    mod_index: index as u32,
                    local_index: 0,
                });
                hooks
                    .damage
                    .insert(key, Box::new(NativeBleedDamage { row, bonus }))
                    .map_err(|key| format!("two hooks at {key:?}"))?;
                hooks
                    .component_tick
                    .insert(key, Box::new(NativeBleedTick))
                    .map_err(|key| format!("two hooks at {key:?}"))?;
            }
            _ => {
                let hook: Box<dyn DamageHook> =
                    Box::new(|ev: &DamageCtx, _: &[LastingView], acc: &mut DamageMod| {
                        if ev.delivery == DeliveryKind::Lightsaber {
                            acc.scale_permille = MOCK_PERMILLE;
                        }
                    });
                hooks
                    .damage
                    .insert(key, hook)
                    .map_err(|key| format!("two hooks at {key:?}"))?;
            }
        }
    }
    Ok(hooks)
}

/// The first lightsaber hit of the step after `from`, at `ms` after the
/// start, with the damage hooks of the mods in `order`. A step with no hit,
/// or a hit that deals no damage, is an error of the check.
fn hit(data: &Bleed, from: &Snapshot, ms: u64, order: &[&str]) -> Result<i32, String> {
    let target_id = from.entities[data.target].id;
    let mut world = hooked(data, from, damage_hooks(data, order)?)?;
    let mut press = saber_press(data.row);
    let mut same = |_: u64| press(ms);
    let after = stepped(
        &data.stage,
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
            "the step at {ms} ms brought no lightsaber hit with damage on the target"
        ))
}

/// The same lightsaber hit on the bleeding target and on the target without
/// the bleed, with the hooks of the mods in `order`, and the hit on the
/// target without the bleed with no hook.
fn hits(data: &Bleed, order: &[&str]) -> Result<(u64, i32, i32, i32), String> {
    let split = data.split()?;
    Ok((
        split.ms,
        hit(data, &split.bleeding, split.ms, order)?,
        hit(data, &split.clean, split.ms, order)?,
        hit(data, &split.clean, split.ms, &[])?,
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
/// dice, so they differ only by the bleed. With no hook the bleeding target
/// takes the hook-free damage.
fn saber_bonus(data: &Bleed) -> Ran {
    let (ms, with_bleed, without, base) = hits(data, &[MOD_ID])?;
    let unhooked = hit(data, &data.split()?.bleeding, ms, &[])?;
    Ok(check(
        is_percent(with_bleed, without, 100 + data.saber_bonus)
            && base == without
            && unhooked == base,
        format!(
            "at {ms} ms a lightsaber hit deals {with_bleed} to the bleeding target and {without} \
             without the bleed. With no hook it deals {unhooked} to the bleeding target and \
             {base} without the bleed."
        ),
    ))
}

/// The mock mod's damage hook runs beside Sith Bleed's, after it, as the
/// mod loaded second. It sets the factor to 2 times after the bleed's
/// bonus, so the hit deals twice the hook-free damage on the bleeding target
/// and on the target without the bleed.
fn two_mods(data: &Bleed) -> Ran {
    let (_, with_bleed, without, base) = hits(data, &[MOD_ID, MOCK_ID])?;
    let hooks = damage_hooks(data, &[MOD_ID, MOCK_ID])?;
    let keys: Vec<u32> = hooks.damage.keys().map(|key| key.mod_index).collect();
    Ok(check(
        is_percent(with_bleed, base, 200) && is_percent(without, base, 200) && keys == [0, 1],
        format!(
            "the hit deals {with_bleed} bleeding and {without} without the bleed, {base} with no \
             hook. The load indices are {keys:?}."
        ),
    ))
}

/// With the two mods in the other load order, the mock mod's hook runs
/// first and Sith Bleed's bonus applies after it. The bleeding target then
/// takes 10% more than twice the damage.
fn load_order(data: &Bleed) -> Ran {
    let (_, with_bleed, without, base) = hits(data, &[MOCK_ID, MOD_ID])?;
    Ok(check(
        is_percent(with_bleed, base, 2 * (100 + data.saber_bonus))
            && is_percent(without, base, 200),
        format!(
            "with the mock mod first the hit deals {with_bleed} bleeding and {without} without \
             the bleed, {base} with no hook"
        ),
    ))
}

/// The final snapshot of the whole lightsaber scene from `start`, with the
/// hooks of the mods in `order`.
fn saber_scene_end(data: &Bleed, start: &Snapshot, order: &[&str]) -> Result<Snapshot, String> {
    let mut world = hooked(data, start, damage_hooks(data, order)?)?;
    let mut press = saber_press(data.row);
    stepped(
        &data.stage,
        &mut world,
        start.clone(),
        (start.time_ms, SCENE_MS),
        (data.target, &mut press),
    )
    .pop()
    .ok_or("no steps".into())
}

/// The lightsaber scene with both mods' hooks, stepped twice from the same
/// snapshot with the same inputs, ends with the same hash. The hash differs
/// from the same scene's with no hooks, so the hooks changed the game.
fn same_twice(data: &Bleed) -> Ran {
    let start = start_with(data, caster(data.row), FAILS, |_| {})?;
    let both = [MOD_ID, MOCK_ID];
    let first = saber_scene_end(data, &start, &both)?.hash();
    let second = saber_scene_end(data, &start, &both)?.hash();
    let none = saber_scene_end(data, &start, &[])?.hash();
    Ok(check(
        first == second && first != none,
        format!("the end hashes are {first:?} and {second:?}, and {none:?} with no hooks"),
    ))
}

/// The lightsaber scene ends with the same hash in three worlds: one built
/// from the stage's level with no hook set by the probe, so that it runs
/// the hooks the profile loaded, one with the module's hook set by the
/// probe, and one with the native copy of the hook. The hash differs from
/// the scene's with no hooks.
fn native_and_wasm(data: &Bleed) -> Ran {
    let start = start_with(data, caster(data.row), FAILS, |_| {})?;
    let (mut snapshots, _) = play(data, &start, SCENE_MS, &mut saber_press(data.row), false)?;
    let from_level = snapshots.pop().ok_or("no steps")?.hash();
    let wasm = saber_scene_end(data, &start, &[MOD_ID])?.hash();
    let native = saber_scene_end(data, &start, &[NATIVE_ID])?.hash();
    let none = saber_scene_end(data, &start, &[])?.hash();
    Ok(check(
        from_level == wasm && wasm == native && wasm != none,
        format!(
            "the end hashes are {from_level:?} from the profile's level, {wasm:?} with the \
             module's hook and {native:?} with the native hook. With no hooks it is {none:?}"
        ),
    ))
}

/// How much vitality (hundredths) the target loses in the cast scene with
/// `hooks`.
fn lost_with(data: &Bleed, hooks: Hooks) -> Result<i32, String> {
    let start = start_with(data, caster(data.row), FAILS, |_| {})?;
    let target_id = start.entities[data.target].id;
    let mut world = hooked(data, &start, hooks)?;
    let after = stepped(
        &data.stage,
        &mut world,
        start.clone(),
        (start.time_ms, SCENE_MS),
        (data.target, &mut casting(data.row)),
    );
    let first = vitality(std::slice::from_ref(&start), target_id);
    let last = vitality(&after, target_id);
    first
        .first()
        .zip(last.last())
        .map(|(first, last)| first - last)
        .ok_or("the target has no vitality".into())
}

/// A hook list with one hook of the kind `insert` adds.
fn one_hook(
    insert: impl FnOnce(&mut Hooks, HookKey) -> Result<(), HookKey>,
) -> Result<Hooks, String> {
    let mut hooks = Hooks::default();
    let key = HookKey {
        priority: 0,
        mod_index: 0,
        entry: 0,
    };
    insert(&mut hooks, key).map_err(|key| format!("two hooks at {key:?}"))?;
    Ok(hooks)
}

/// A test status hook drains 10 vitality points a second from the target
/// while the row's icon effect runs on it. Over the 12 seconds of the bleed
/// the target loses 120 points more than the bleed's 48.
fn status_hook(data: &Bleed) -> Ran {
    let (row, icon) = (data.row, sim::combat::effects::Modifies::Icon.index());
    let drain = move |slot: &mut LastingView, dt_ms: u32, out: &mut StatDelta| {
        if slot.spell == row && slot.modifies == icon {
            out.vitality = -(dt_ms as i32) * DRAIN_PER_MS;
        }
    };
    let mods = data
        .stage
        .level
        .mods()
        .ok_or("the stage's level has no mods")?;
    let mut hooks = mods.hooks();
    let key = HookKey {
        priority: 0,
        mod_index: 1,
        entry: 0,
    };
    hooks
        .status
        .insert(key, Box::new(drain))
        .map_err(|key| format!("two hooks at {key:?}"))?;
    let (plain, drained) = (lost_with(data, mods.hooks())?, lost_with(data, hooks)?);
    let wanted = (FOR_MS as i32) * DRAIN_PER_MS;
    Ok(check(
        plain == 12 * DAMAGE && (drained - plain - wanted).abs() <= 20,
        format!(
            "the target loses {plain} hundredths without the hook and {drained} with it. The \
             hook should add {wanted}."
        ),
    ))
}

/// A test power hook deals 7 points to the character the row is aimed at,
/// once per cast. It also names a character the cast does not name, and
/// that command is dropped.
fn power_hook(data: &Bleed) -> Ran {
    let row = data.row;
    let strike = move |ctx: &CastCtx, out: &mut EffectCmds| {
        if ctx.row != row {
            return;
        }
        for who in [ctx.target, sim::hooks::NO_ID - 1] {
            out.push(EffectCmd {
                amount: POWER_HOOK_DAMAGE,
                damage_type: UNTYPED,
                ..EffectCmd::new(CmdKind::Damage, who)
            });
        }
    };
    let hooks = one_hook(|hooks, key| hooks.power.insert(key, Box::new(strike)))?;
    let (plain, struck) = (lost_with(data, Hooks::default())?, lost_with(data, hooks)?);
    Ok(check(
        struck - plain == POWER_HOOK_DAMAGE * 100,
        format!("the target loses {plain} hundredths without the hook and {struck} with it"),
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

/// The starting snapshot of an enemy Jedi who knows the powers of `rows`
/// facing the player. The player knows no power and always fails the save.
fn enemy_start(data: &Bleed, rows: &[u16]) -> Result<Snapshot, String> {
    let mut player = caster(data.row);
    player.powers = Rows::default();
    player.saves = [FAILS; 3];
    let mut start = start_with(data, player, FAILS, |enemy| {
        enemy.powers = rows
            .iter()
            .fold(Rows::default(), |known, &row| known.with(row));
        enemy.max_fp = enemy.max_fp.max(100);
    })?;
    let time = start.time_ms;
    if let Some(theirs) = start.entities[data.target].fighter.as_mut() {
        theirs.mind.cast_after = time;
        theirs.fp = theirs.fp.max(10_000);
    }
    Ok(start)
}

/// Steps an enemy fight from `start` for `ms` in `world` while the player
/// stands idle. Returns the snapshots and the starting sim time.
fn step_enemy(
    data: &Bleed,
    mut world: sim::SimWorld,
    start: Snapshot,
    ms: u64,
) -> (Vec<Snapshot>, u64) {
    let time = start.time_ms;
    let mut idle = |_: u64| (0, 0, 0);
    let snapshots = stepped(
        &data.stage,
        &mut world,
        start,
        (time, ms),
        (data.target, &mut idle),
    );
    (snapshots, time)
}

/// An enemy Jedi who knows the powers of `rows` fights the player for `ms`,
/// in a world with `hooks`. The player knows no power and always fails the
/// save. Returns the snapshots of the fight and the moment it starts.
fn enemy_fight(
    data: &Bleed,
    rows: &[u16],
    hooks: Hooks,
    ms: u64,
) -> Result<(Vec<Snapshot>, u64), String> {
    let start = enemy_start(data, rows)?;
    let world = hooked(data, &start, hooks)?;
    Ok(step_enemy(data, world, start, ms))
}

/// Each of the enemy's casts in `fight`: the moment it spent at least
/// `least` hundredths of a Force point (ms after the start), and how many
/// ms a bleed from before that step still had to run on the player at that
/// moment (0 when the player did not bleed).
fn casts_in(data: &Bleed, (snapshots, time): &(Vec<Snapshot>, u64), least: i32) -> Vec<(u64, u64)> {
    let mut casts = Vec::new();
    let (mut fp, mut before) = (10_000, None);
    for snapshot in snapshots {
        let Some(theirs) = snapshot.entities[data.target].fighter else {
            continue;
        };
        if fp - theirs.fp + 100 >= least {
            // The player's effects from before the cast, at the moment the
            // enemy chose it.
            let now = snapshot.time_ms;
            let left = before.map_or(0, |mine: sim::combat::Fighter| {
                let bleeds = mine.effects.running(now).filter(|l| l.spell == data.row);
                bleeds.map(|l| l.until - now).max().unwrap_or(0)
            });
            casts.push((now - time, left));
        }
        fp = theirs.fp;
        before = snapshot.entities[seat0(snapshot)].fighter;
    }
    casts
}

/// The casts of an enemy Jedi who knows only the mod's power and fights the
/// player for `ENEMY_MS` with no hooks.
fn enemy_scene(data: &Bleed) -> Result<Vec<(u64, u64)>, String> {
    let fight = enemy_fight(data, &[data.row], Hooks::default(), ENEMY_MS)?;
    Ok(casts_in(data, &fight, cost(data)))
}

/// An enemy Jedi who knows only the mod's power casts it at the player, who
/// does not bleed yet.
fn enemy_casts(data: &Bleed) -> Ran {
    let casts = data.enemy_casts()?;
    Ok(check(
        casts.first().is_some_and(|&(_, left)| left == 0),
        format!("the enemy's casts (ms, ms the player's bleed had left): {casts:?}"),
    ))
}

/// The same enemy does not cast the power again while the player still
/// bleeds from it, and it casts again once the bleed has ended. With a mod's
/// tactic hook that bids for the power, the enemy recasts it only when the
/// bleed has at most `hooks::RENEW_WITHIN_MS` left. An enemy that casts the
/// power fewer than twice is an error of the check, not a pass.
fn enemy_waits(data: &Bleed) -> Ran {
    let plain = data.enemy_casts()?;
    let fight = enemy_fight(
        data,
        &[data.row],
        tactic_hooks(&[(0, 0, data.row)])?,
        ENEMY_MS,
    )?;
    let bid = casts_in(data, &fight, cost(data));
    if plain.len() < 2 || bid.len() < 2 {
        return Err(format!(
            "the enemy cast the power fewer than twice: {plain:?} with no hook, {bid:?} with a bid"
        ));
    }
    Ok(check(
        plain.iter().all(|&(_, left)| left == 0)
            && bid
                .iter()
                .all(|&(_, left)| left <= sim::hooks::RENEW_WITHIN_MS),
        format!(
            "the enemy's casts (ms, ms the player's bleed had left): {plain:?} with no hook, \
             {bid:?} with a bid"
        ),
    ))
}

/// How long a fight of the tactic checks runs, and the score of each bid of
/// their hooks. The engine lowers every bid to at most 1000
/// (`hooks::MOST_BID_PERMILLE`), and a bid wins only when it scores higher
/// than the engine's own choice, which scores below 1000 here.
const TACTIC_MS: u64 = 4000;
const TACTIC_SCORE: u32 = 1000;

/// Enemy tactic hooks, one for each (mod load index, tag, row), in order.
/// Each bids `TACTIC_SCORE` for its row with its tag, when it sees the
/// enemy's target among its foes.
fn tactic_hooks(bids: &[(u32, u16, u16)]) -> Result<Hooks, String> {
    let mut hooks = Hooks::default();
    for (entry, &(mod_index, tag, row)) in bids.iter().enumerate() {
        let bid = move |view: &AiView, out: &mut TacticBids| {
            if view
                .seen()
                .iter()
                .any(|seen| seen.foe == 1 && seen.id == view.target)
            {
                out.push(TacticBid {
                    score_permille: TACTIC_SCORE,
                    row,
                    tag,
                });
            }
        };
        let key = HookKey {
            priority: 0,
            mod_index,
            entry: entry as u32,
        };
        hooks
            .tactic
            .insert(key, Box::new(bid))
            .map_err(|key| format!("two hooks at {key:?}"))?;
    }
    Ok(hooks)
}

/// Whether the enemy's first cast in `fight` (where the cheapest known power
/// costs `least`) is the mod's power: the moment of that cast (ms after the
/// start) and whether the player bleeds within one second after it.
fn first_cast_in(
    data: &Bleed,
    fight: &(Vec<Snapshot>, u64),
    least: i32,
) -> Result<(u64, bool), String> {
    let (at, _) = *casts_in(data, fight, least)
        .first()
        .ok_or("the enemy cast nothing")?;
    let (snapshots, time) = fight;
    let mut after = snapshots
        .iter()
        .filter(|snapshot| (at..at + EVERY_MS).contains(&(snapshot.time_ms - time)));
    let bleeds = after.any(|snapshot| bleeding(snapshot, snapshot.entities[seat0(snapshot)].id));
    Ok((at, bleeds))
}

/// Whether the first power cast by an enemy who knows the mod's power and
/// the first-party power `other`, with the enemy tactic hooks `hooks`, is
/// the mod's: whether the player bleeds within a second of the enemy's
/// first cast.
fn first_cast_bleeds(data: &Bleed, other: u16, hooks: Hooks) -> Result<bool, String> {
    let fight = enemy_fight(data, &[data.row, other], hooks, TACTIC_MS)?;
    let least = cost(data).min(row_cost(&data.stage, other));
    Ok(first_cast_in(data, &fight, least)?.1)
}

/// An enemy who knows the mod's power and Force Shock casts the one its
/// chooser prefers. With a mod's tactic hook that bids for the other power,
/// it casts the other power first.
fn tactic_bid(data: &Bleed) -> Ran {
    let shock = spells_row(&data.resolver, SHOCK)?;
    let plain = first_cast_bleeds(data, shock, Hooks::default())?;
    let other = if plain { shock } else { data.row };
    let bid = first_cast_bleeds(data, shock, tactic_hooks(&[(0, 0, other)])?)?;
    Ok(check(
        bid != plain,
        format!(
            "with no hook the first cast bleeds the player {plain}; with a bid for row {other} \
             it bleeds {bid}"
        ),
    ))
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
fn tactic_tie(data: &Bleed) -> Ran {
    let shock = spells_row(&data.resolver, SHOCK)?;
    let mut wrong = Vec::new();
    for (bids, wanted) in TIES {
        let bids = bids
            .map(|(mod_index, tag, bleed)| (mod_index, tag, if bleed { data.row } else { shock }));
        let won = first_cast_bleeds(data, shock, tactic_hooks(&bids)?)?;
        if won != wanted {
            wrong.push((bids, won));
        }
    }
    Ok(check(
        wrong.is_empty(),
        format!(
            "{} tie cases; wrong (bids as (mod, tag, row), whether the bleed won): {wrong:?}",
            TIES.len()
        ),
    ))
}

/// An enemy who knows the mod's power and Force Cure fights at full health.
/// A mod's tactic hook bids the highest score for Force Cure. The engine
/// refuses the bid, because nobody the heal would heal is hurt
/// (`choose::bid_refusal`), so the enemy casts the mod's power first. Before
/// the refusal a heal bid replaced any choice that is not a heal.
fn tactic_refused(data: &Bleed) -> Ran {
    let cure = spells_row(&data.resolver, CURE)?;
    let bleeds = first_cast_bleeds(data, cure, tactic_hooks(&[(0, 0, cure)])?)?;
    Ok(check(
        bleeds,
        format!("with a bid for Force Cure the first cast bleeds the player {bleeds}"),
    ))
}

/// Builds the `doubler` guest crate in `GUESTS_DIR` for
/// `wasm32-unknown-unknown` in release into `target_dir` and returns the
/// module's bytes.
fn build_doubler(target_dir: &Path) -> Result<Vec<u8>, String> {
    let source = Path::new(GUESTS_DIR);
    crate::cli_mod_wasm::target_ready(source)?;
    let mut cargo = std::process::Command::new("cargo");
    cargo
        .current_dir(source)
        .args([
            "build",
            "--release",
            "--locked",
            "--target",
            crate::cli_mod_wasm::TARGET,
            "-p",
            "doubler",
        ])
        .arg("--target-dir")
        .arg(target_dir)
        .env_remove("RUSTFLAGS")
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .env_remove("CARGO_BUILD_RUSTFLAGS")
        .env_remove("CARGO_TARGET_DIR");
    let built = cargo.output().map_err(|error| {
        format!("cargo could not be run ({error}). Install Rust from https://rustup.rs")
    })?;
    if !built.status.success() {
        return Err(format!(
            "cargo build of doubler in {} failed:\n{}",
            source.display(),
            String::from_utf8_lossy(&built.stderr)
        ));
    }
    let path = target_dir
        .join(crate::cli_mod_wasm::TARGET)
        .join("release/doubler.wasm");
    std::fs::read(&path).map_err(|error| format!("{}: {error}", path.display()))
}

/// Loads `doubler` from a mod folder whose `[wasm.hooks]` lists only `export`
/// at priority 0. The manifest is parsed by `record::ModManifest`, the module
/// is read by `session::mod_hooks::wasm_mods` and compiled by
/// `session::mod_hooks::hooks_of`, and the compiled hooks are placed on a copy
/// of the stage's level.
fn doubler_level(data: &Bleed, export: &str) -> Result<sim::Level, String> {
    let (scratch, bytes) = data.doubler()?;
    let mod_dir = scratch.path().join(format!("mod-{export}"));
    let _ = std::fs::remove_dir_all(&mod_dir);
    std::fs::create_dir_all(&mod_dir).map_err(|error| format!("{}: {error}", mod_dir.display()))?;
    let toml = format!(
        "[mod]\n\
         id = \"doubler\"\n\
         name = \"Doubler\"\n\
         version = \"0.1.0\"\n\
         game = \"tsl\"\n\
         engine_api = \"0.1\"\n\
         \n\
         [capabilities]\n\
         wasm = true\n\
         \n\
         [wasm]\n\
         module = \"doubler.wasm\"\n\
         \n\
         [wasm.hooks]\n\
         {export} = 0\n"
    );
    std::fs::write(mod_dir.join("mod.toml"), &toml)
        .map_err(|error| format!("{}/mod.toml: {error}", mod_dir.display()))?;
    std::fs::write(mod_dir.join("doubler.wasm"), bytes)
        .map_err(|error| format!("{}/doubler.wasm: {error}", mod_dir.display()))?;
    let manifest = record::ModManifest::from_toml(&toml)?;
    let solved = record::SolvedMod {
        manifest,
        root: mod_dir,
        profile_index: Some(0),
    };
    let mods = session::mod_hooks::wasm_mods(&[solved])?;
    let loaded =
        session::mod_hooks::hooks_of(&rules::RuleBook::defaults(), &mods, &|_, _| None, [7; 32])?;
    if loaded.wasm_count() != 1 {
        return Err(format!(
            "the doubler mod loaded {} WASM modules instead of 1",
            loaded.wasm_count()
        ));
    }
    Ok(data
        .stage
        .level
        .clone()
        .with_mods(Some(Arc::new(loaded) as Arc<dyn ModHooks>)))
}

/// A world built from `from` in a copy of the stage's level carrying only the
/// `export` hook of `doubler`, with the stage's script state. Verifies that
/// `SimWorld::from_snapshot` installed only that hook at key `(0, 0, 0)`.
fn doubler_world(data: &Bleed, from: &Snapshot, export: &str) -> Result<sim::SimWorld, String> {
    let level = doubler_level(data, export)?;
    let mut world = sim::SimWorld::from_snapshot(from, level).map_err(|e| e.to_string())?;
    world.set_script_state(data.stage.script.clone());
    let only = HookKey {
        priority: 0,
        mod_index: 0,
        entry: 0,
    };
    let expected = |name: &str| {
        if export == name {
            vec![only]
        } else {
            Vec::new()
        }
    };
    let hooks = world.hooks();
    let actual = [
        (EXPORT_DAMAGE, hooks.damage.keys().collect::<Vec<_>>()),
        (EXPORT_STATUS, hooks.status.keys().collect::<Vec<_>>()),
        (EXPORT_POWER, hooks.power.keys().collect::<Vec<_>>()),
        (EXPORT_TACTIC, hooks.tactic.keys().collect::<Vec<_>>()),
        (
            EXPORT_SABER_MOVE,
            hooks.saber_move.keys().collect::<Vec<_>>(),
        ),
    ];
    for (name, keys) in actual {
        if keys != expected(name) {
            return Err(format!(
                "doubler loaded for {export} registered {name} hooks at {keys:?}"
            ));
        }
    }
    Ok(world)
}

/// A native Rust copy of `doubler`'s status hook (`kjk_tick`).
struct DoublerTick;

impl StatusEffect for DoublerTick {
    fn tick_all(
        &self,
        now_ms: u64,
        dt_ms: u32,
        entries: &mut [StatusEntry],
        out: &mut [StatDelta],
    ) {
        for (entry, delta) in entries.iter_mut().zip(out) {
            let slot = &mut entry.slot;
            slot.amount = slot.amount.saturating_mul(2);
            delta.vitality -= 2 * dt_ms as i32;
            delta.force_points += (slot.third as i32).wrapping_add(entry.bearer as i32);
            slot.third = (now_ms % 100_000) as u32;
        }
    }
}

/// A native Rust copy of `doubler`'s power hook (`kjk_apply`).
fn doubler_apply(ctx: &CastCtx, cmds: &mut EffectCmds) {
    for who in ctx.caught() {
        cmds.push(EffectCmd {
            amount: 2 * i32::from(ctx.row),
            damage_type: 1,
            ..EffectCmd::new(CmdKind::Damage, *who)
        });
    }
}

/// A native Rust copy of `doubler`'s enemy tactic hook (`kjk_score`).
fn doubler_score(view: &AiView, bids: &mut TacticBids) {
    for seen in view.seen().iter().filter(|seen| seen.foe == 1) {
        if let Some(row) = seen.spells().first() {
            bids.push(TacticBid {
                score_permille: 2 * u32::from(seen.vitality_permille) + seen.spells_left_ms[0],
                row: *row,
                tag: seen.id as u16 | seen.statuses << 8,
            });
        }
    }
}

/// A native Rust copy of `doubler`'s lightsaber move hook (`kjk_eval_move`).
fn doubler_move(actor: &MoveActor, factors: &mut MoveMod) {
    factors.damage_permille *= 2;
    factors.swing_time_permille = 900 + 10 * u32::from(actor.style) + u32::from(actor.stance_set);
    factors.block_cost_permille += u32::from(actor.saber_move);
}

/// Steps a cast of `row` from `start` for `SCENE_MS` in `world`, returning the
/// final snapshot and how much vitality (hundredths) the target lost.
fn cast_scene(
    data: &Bleed,
    start: &Snapshot,
    row: u16,
    mut world: sim::SimWorld,
) -> Result<(Snapshot, i32), String> {
    let target_id = start.entities[data.target].id;
    let after = stepped(
        &data.stage,
        &mut world,
        start.clone(),
        (start.time_ms, SCENE_MS),
        (data.target, &mut casting(row)),
    );
    let first = vitality(std::slice::from_ref(start), target_id)
        .first()
        .copied()
        .ok_or("the target has no starting vitality")?;
    let end = after.last().ok_or("no steps")?.clone();
    let last = vitality(std::slice::from_ref(&end), target_id)
        .first()
        .copied()
        .ok_or("the target has no ending vitality")?;
    Ok((end, first - last))
}

/// The `doubler` status hook (`kjk_tick`) loaded as a WebAssembly mod runs in
/// every step while the Telos guard bleeds. The guard starts with at least
/// 1000 vitality so it survives both the bleed and the hook's drain. The scene
/// ends with the same snapshot hash as a native Rust copy of the hook, differs
/// from the scene with no hooks, and drains extra vitality from the guard.
fn wasm_status_hook(data: &Bleed) -> Ran {
    let start = start_with(data, caster(data.row), FAILS, |sheet| {
        sheet.max_hp = sheet.max_hp.max(1000);
    })?;
    let (wasm_end, wasm_lost) = cast_scene(
        data,
        &start,
        data.row,
        doubler_world(data, &start, EXPORT_STATUS)?,
    )?;
    let native_hooks = one_hook(|hooks, key| hooks.status.insert(key, Box::new(DoublerTick)))?;
    let (native_end, native_lost) =
        cast_scene(data, &start, data.row, hooked(data, &start, native_hooks)?)?;
    let (plain_end, plain_lost) = cast_scene(
        data,
        &start,
        data.row,
        hooked(data, &start, Hooks::default())?,
    )?;
    let (wasm_hash, native_hash, plain_hash) =
        (wasm_end.hash(), native_end.hash(), plain_end.hash());
    Ok(check(
        wasm_hash == native_hash && wasm_hash != plain_hash && wasm_lost > plain_lost,
        format!(
            "the end hashes are {wasm_hash:?} in WASM, {native_hash:?} in native Rust and \
             {plain_hash:?} with no hooks. The guard lost {wasm_lost} hundredths in WASM, \
             {native_lost} in native Rust and {plain_lost} with no hooks."
        ),
    ))
}

/// The `doubler` power hook (`kjk_apply`) loaded as a WebAssembly mod deals
/// twice the power's row number in damage to every character caught by the
/// cast. Force Wound (`FORCE_POWER_WOUND`) puts the Telos guard in
/// `CastCtx::caught`. The guard starts with at least 1000 vitality so it
/// survives both the power and the hook's strike. The scene ends with the same
/// snapshot hash as a native Rust copy of the hook, differs from the scene
/// with no hooks, and deals more damage than the unhooked cast.
fn wasm_power_hook(data: &Bleed) -> Ran {
    let wound = spells_row(&data.resolver, WOUND)?;
    let start = start_with(data, caster(wound), FAILS, |sheet| {
        sheet.max_hp = sheet.max_hp.max(1000);
    })?;
    let (wasm_end, wasm_lost) = cast_scene(
        data,
        &start,
        wound,
        doubler_world(data, &start, EXPORT_POWER)?,
    )?;
    let native_hooks = one_hook(|hooks, key| hooks.power.insert(key, Box::new(doubler_apply)))?;
    let (native_end, native_lost) =
        cast_scene(data, &start, wound, hooked(data, &start, native_hooks)?)?;
    let (plain_end, plain_lost) =
        cast_scene(data, &start, wound, hooked(data, &start, Hooks::default())?)?;
    let (wasm_hash, native_hash, plain_hash) =
        (wasm_end.hash(), native_end.hash(), plain_end.hash());
    Ok(check(
        wasm_hash == native_hash && wasm_hash != plain_hash && wasm_lost > plain_lost,
        format!(
            "casting {WOUND} (row {wound}), the end hashes are {wasm_hash:?} in WASM, \
             {native_hash:?} in native Rust and {plain_hash:?} with no hooks. The guard lost \
             {wasm_lost} hundredths in WASM, {native_lost} in native Rust and {plain_lost} \
             with no hooks."
        ),
    ))
}

/// The `doubler` enemy tactic hook (`kjk_score`) loaded as a WebAssembly mod
/// bids for the first power row running on a visible foe. The player starts
/// with a short lasting effect of whichever power (`SITH_BLEED` or
/// `FORCE_POWER_SHOCK`) the unhooked enemy did not cast first, ending 500 ms
/// after the unhooked enemy's first cast so `RENEW_WITHIN_MS` allows a bid to
/// renew it. Both the WebAssembly hook and its native Rust copy switch the
/// enemy's first cast to that power and end with the same snapshot hash.
fn wasm_tactic_hook(data: &Bleed) -> Ran {
    let shock = spells_row(&data.resolver, SHOCK)?;
    let least = cost(data).min(row_cost(&data.stage, shock));
    let baseline = enemy_fight(data, &[data.row, shock], Hooks::default(), TACTIC_MS)?;
    let (first_at, baseline_bleeds) = first_cast_in(data, &baseline, least)?;
    let other = if baseline_bleeds { shock } else { data.row };

    let mut start = enemy_start(data, &[data.row, shock])?;
    let now = start.time_ms;
    let enemy_id = start.entities[data.target].id;
    let me = seat0(&start);
    let player = start.entities[me]
        .fighter
        .as_mut()
        .ok_or("the player has no fighter state")?;
    player.effects.lasting[0] = Some(Lasting {
        modifies: Modifies::Ability,
        amount: 0,
        of: 0,
        until: now + first_at + 500,
        spell: other,
        by: enemy_id.0,
        id: 1,
        at: now,
        third: 0,
    });

    let run = |world: sim::SimWorld| -> Result<(sim::SnapshotHash, bool), String> {
        let fight = step_enemy(data, world, start.clone(), TACTIC_MS);
        let (_, bleeds) = first_cast_in(data, &fight, least)?;
        let end = fight.0.last().ok_or("no steps")?.hash();
        Ok((end, bleeds))
    };

    let (wasm_hash, wasm_bleeds) = run(doubler_world(data, &start, EXPORT_TACTIC)?)?;
    let native_hooks = one_hook(|hooks, key| hooks.tactic.insert(key, Box::new(doubler_score)))?;
    let (native_hash, native_bleeds) = run(hooked(data, &start, native_hooks)?)?;
    let (plain_hash, plain_bleeds) = run(hooked(data, &start, Hooks::default())?)?;
    Ok(check(
        wasm_hash == native_hash
            && wasm_hash != plain_hash
            && wasm_bleeds == native_bleeds
            && wasm_bleeds != plain_bleeds,
        format!(
            "with a short effect of row {other} on the player, the first cast bleeds the player \
             {wasm_bleeds} in WASM, {native_bleeds} in native Rust and {plain_bleeds} with no \
             hooks. The end hashes are {wasm_hash:?} in WASM, {native_hash:?} in native Rust \
             and {plain_hash:?} with no hooks."
        ),
    ))
}

/// The `doubler` lightsaber move hook (`kjk_eval_move`) loaded as a
/// WebAssembly mod doubles lightsaber move damage and sets swing time from the
/// style and stance set. On the split lightsaber hit and across the full
/// lightsaber scene, the WebAssembly hook ends with the same snapshot hash as
/// its native Rust copy, differs from the unhooked scene, and increases the
/// first lightsaber hit's damage.
fn wasm_saber_move_hook(data: &Bleed) -> Ran {
    let split = data.split()?;
    let target_id = split.bleeding.entities[data.target].id;
    let one_hit = |mut world: sim::SimWorld| -> Result<(sim::SnapshotHash, i32), String> {
        let mut press = saber_press(data.row);
        let mut same = |_: u64| press(split.ms);
        let after = stepped(
            &data.stage,
            &mut world,
            split.bleeding.clone(),
            (split.bleeding.time_ms, 1),
            (data.target, &mut same),
        );
        let next = after.first().ok_or("no step")?;
        let damage = saber_hits(&split.bleeding, next, target_id)
            .first()
            .copied()
            .filter(|damage| *damage > 0)
            .ok_or(format!(
                "the step at {} ms brought no lightsaber hit with damage on the target",
                split.ms
            ))?;
        Ok((next.hash(), damage))
    };

    let (wasm_step, wasm_dmg) = one_hit(doubler_world(data, &split.bleeding, EXPORT_SABER_MOVE)?)?;
    let native_hooks = one_hook(|hooks, key| hooks.saber_move.insert(key, Box::new(doubler_move)))?;
    let (native_step, native_dmg) = one_hit(hooked(data, &split.bleeding, native_hooks)?)?;
    let (plain_step, plain_dmg) = one_hit(hooked(data, &split.bleeding, Hooks::default())?)?;

    let start = start_with(data, caster(data.row), FAILS, |_| {})?;
    let full = |mut world: sim::SimWorld| -> Result<sim::SnapshotHash, String> {
        let mut press = saber_press(data.row);
        stepped(
            &data.stage,
            &mut world,
            start.clone(),
            (start.time_ms, SCENE_MS),
            (data.target, &mut press),
        )
        .pop()
        .map(|snapshot| snapshot.hash())
        .ok_or("no steps".into())
    };
    let wasm_end = full(doubler_world(data, &start, EXPORT_SABER_MOVE)?)?;
    let native_hooks = one_hook(|hooks, key| hooks.saber_move.insert(key, Box::new(doubler_move)))?;
    let native_end = full(hooked(data, &start, native_hooks)?)?;
    let plain_end = full(hooked(data, &start, Hooks::default())?)?;

    Ok(check(
        wasm_step == native_step
            && wasm_step != plain_step
            && wasm_dmg == native_dmg
            && wasm_dmg > plain_dmg
            && wasm_end == native_end
            && wasm_end != plain_end,
        format!(
            "the first lightsaber hit deals {wasm_dmg} in WASM, {native_dmg} in native Rust and \
             {plain_dmg} with no hooks. The step hashes are {wasm_step:?}, {native_step:?} and \
             {plain_step:?}. The full scene end hashes are {wasm_end:?} in WASM, {native_end:?} \
             in native Rust and {plain_end:?} with no hooks."
        ),
    ))
}

/// The power is cast and the target bleeds. A save is made 4 seconds in,
/// written to bytes, read back and loaded. The loaded game goes on as the
/// game that was never saved does, and the target keeps bleeding.
fn save_and_load(data: &Bleed) -> Ran {
    let stage = &data.stage;
    let start = start_with(data, caster(data.row), FAILS, |_| {})?;
    let target_id = start.entities[data.target].id;
    let mut press = casting(data.row);
    let mut world = scene_world(&data.stage, &start)?;
    let begun = start.time_ms;
    let before = stepped(
        stage,
        &mut world,
        start.clone(),
        (begun, 4000),
        (data.target, &mut press),
    );
    let saved_at = before.last().ok_or("no steps")?.clone();
    let (loaded, mut reloaded) = saved_and_loaded(stage, &world, &saved_at)?;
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
    let start = start_with(data, caster(data.row), FAILS, |_| {})?;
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
    let has_bleed_comp = |snapshot: &Snapshot| {
        snapshot.mod_components.iter().any(|s| {
            s.mod_id == MOD_ID
                && s.component_id == "bleed"
                && s.rows
                    .iter()
                    .any(|(id, bytes)| *id == target_id && bytes.len() == 8)
        })
    };
    let poison_free = |fighter: Option<sim::combat::Fighter>| {
        fighter.is_some_and(|fighter| fighter.pack.poison.is_none())
    };
    let same = on_host.map(|f| (f.effects, f.pack.poison, f.hp))
        == on_client.map(|f| (f.effects, f.pack.poison, f.hp))
        && host.mod_components == client.mod_components;
    Ok(check(
        same && icon(on_host)
            && has_bleed_comp(host)
            && has_bleed_comp(&client)
            && poison_free(on_host)
            && poison_free(on_client),
        format!(
            "{} bytes; host icon {}, bleed component {}, poison free {}; client matches {same}",
            frame.len(),
            icon(on_host),
            has_bleed_comp(host),
            poison_free(on_host),
        ),
    ))
}

/// Two co-op peers whose profiles have different builds of Sith Bleed's
/// module do not join. The second build is made from the mod's source with
/// one number changed. The host's check of the peer's game data refuses it,
/// and the refusal says that the WASM code of the profile's mods differs. A
/// peer with the same build is let in.
fn co_op_builds(data: &Bleed) -> Ran {
    let (from, to) = ("1000.0", "999.0");
    let changed = |text: &str| text.replace(from, to);
    let other = built_copy("sith-bleed-other-build", changed)?;
    let module = |folder: &Path| {
        std::fs::read(folder.join("sith_bleed.wasm")).map_err(|error| error.to_string())
    };
    if module(other.path())? == module(data.folder.path())? {
        return Err(format!(
            "changing {from} to {to} in the module's source left the module the same"
        ));
    }
    let discovery = kjk_game::discover();
    let credentials = |loaded: &LoadedProfile| -> Result<net::handshake::Credentials, String> {
        let games =
            kjk_game::world_data_with_profile(&discovery, &[Game::Kotor2], Some(loaded), &|_| {})?;
        Ok(kjk_game::solo::credentials_with_rules(
            "peer",
            games,
            &loaded.rules,
        ))
    };
    let host = credentials(&data.loaded)?;
    let same = net::handshake::Credentials::check(&host, &credentials(&data.loaded)?);
    let other_profile = profile(other.path())?;
    let refused = net::handshake::Credentials::check(&host, &credentials(&other_profile)?);
    let why = refused
        .as_ref()
        .err()
        .map_or_else(|| "no refusal".to_string(), ToString::to_string);
    Ok(check(
        same.is_ok() && why.contains("WASM code of the profile's mods"),
        format!(
            "the same build joins: {}. The other build is refused with \"{why}\"",
            same.is_ok()
        ),
    ))
}

/// The ticks a rewind of `timing` steps again.
const REWIND: u64 = 50;

/// The step time of the lightsaber scene (`kjk sim rates --sith-bleed`, the
/// findings in `docs/wasm-host-findings.md`): with no hooks, with the
/// native copy of Sith Bleed's damage hook, and with the mod's WASM module
/// as the profile loaded it. Each case runs `runs` times
/// (`sim::timing::time`). The damage hook's calls are counted in one more
/// run of the native hook with a second hook that only counts, so that no
/// timed case does more than its hook. The result is a Markdown table, or
/// why the scene cannot be timed here.
pub fn timing(runs: usize) -> Result<String, String> {
    use sim::timing::{Case, Input, Scene, WARM_UP_SECONDS};
    use std::sync::atomic::{AtomicU64, Ordering};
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
        let press = saber_press(row)(last.time_ms - start.time_ms);
        input.insert(sim::Seat(0), crate::scenes::aim(last, me, target, press));
        input
    };
    let make = || scene_world(stage, &start).expect("the stage's world");
    let calls = Arc::new(AtomicU64::new(0));
    let counted = || {
        let mut hooks = damage_hooks(&data, &[NATIVE_ID]).expect("the stage's hooks");
        let calls = calls.clone();
        let count = move |_: &DamageCtx, _: &[LastingView], _: &mut DamageMod| {
            calls.fetch_add(1, Ordering::Relaxed);
        };
        let key = HookKey {
            priority: 0,
            mod_index: 1,
            entry: 0,
        };
        hooks
            .damage
            .insert(key, Box::new(count))
            .expect("one hook at the counter's key");
        hooks
    };
    damage_hooks(&data, &[MOD_ID])?;
    let none = Hooks::default;
    let native = || damage_hooks(&data, &[NATIVE_ID]).expect("the native hook");
    let wasm = || damage_hooks(&data, &[MOD_ID]).expect("the module's hook");
    let cases = [
        Case {
            name: "no hooks",
            hooks: &none,
        },
        Case {
            name: "native Sith Bleed damage hook",
            hooks: &native,
        },
        Case {
            name: "WASM Sith Bleed damage hook",
            hooks: &wasm,
        },
    ];
    let ticks = SCENE_MS * u64::from(stage.rate.hz()) / 1000;
    let scene = Scene {
        level: &stage.level,
        start: &start,
        world: &make,
        rate: stage.rate,
        input: Input::BySnapshot(&input),
        ticks,
        rewind: REWIND,
    };
    let timed = sim::timing::time(&scene, &cases, runs);
    let check = sim::timing::time(
        &scene,
        &[Case {
            name: "counted",
            hooks: &counted,
        }],
        1,
    );
    if timed[1].end != timed[2].end || timed[1].end != check[0].end || timed[0].end == timed[1].end
    {
        return Err(format!(
            "the end hashes differ from what the probe `native_and_wasm` finds: {timed:?}"
        ));
    }
    let characters = start
        .entities
        .iter()
        .filter(|entity| entity.fighter.is_some())
        .count();
    // A rewind's steps are predictions, which run no damage hook. The
    // counted run's warm-up steps are counted too.
    let steps = u64::from(stage.rate.hz()) * WARM_UP_SECONDS + ticks;
    let made = calls.load(Ordering::Relaxed);
    Ok(format!(
        "### Sith Bleed's lightsaber scene ({}, {} Hz, {ticks} ticks a run, median of {runs} runs)\n\n{}{}\n\
         The damage hook ran {:.3} times in a step of the authority ({made} calls in {steps} steps).\n",
        std::env::consts::OS,
        stage.rate.hz(),
        sim::timing::header(REWIND),
        sim::timing::rows(characters, &timed),
        made as f64 / steps as f64,
    ))
}

/// A recording of a scene on the stage names the profile's digest, and it
/// still does after it is written to bytes and read back. It replays in the
/// level built with the profile. A level built without the profile refuses
/// it before the first step, with a message that says why.
fn replay_profile(data: &Bleed) -> Ran {
    let start = start_with(data, caster(data.row), FAILS, |_| {})?;
    let mut press = saber_press(data.row);
    let run = data.stage.run(&start, data.target, 3000, &mut press);
    let level = &data.stage.level;
    let read = sim::Recording::decode(&run.recording.encode())
        .map_err(|error| format!("the recording does not read back: {error:?}"))?;
    let named = read.profile == Some(level.profile_digest()) && level.profile_digest().is_some();
    let replays = read.play(level).is_ok_and(|end| end.hash() == read.end);
    let without = level.clone().with_mods(None);
    let refused = read
        .play(&without)
        .err()
        .and_then(|divergence| divergence.reason)
        .unwrap_or_else(|| "no refusal".to_string());
    let discovery = kjk_game::discover();
    let mut installers = crate::levels::Installers::default();
    let loader_refused = installers
        .recording_level(&discovery, &read)
        .err()
        .unwrap_or_else(|| "no refusal".to_string());
    Ok(check(
        named
            && replays
            && refused.contains("Replay it with the profile it was made with")
            && loader_refused.contains("Replay it with the profile it was made with"),
        format!(
            "the recording names the profile: {named}. It replays: {replays}. Without the \
             profile it is refused with \"{refused}\". Loading it without the profile is \
             refused with \"{loader_refused}\""
        ),
    ))
}
