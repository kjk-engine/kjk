//! What the probe groups of the sample mods in `samples/mods` share: a
//! profile of the clean KOTOR 2 install with mod folders on top, its
//! resolver, a row found by its label, scratch folders, and a scene stepped
//! with the player aiming at a target.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use kjk_game::profile::LoadedProfile;
use sim::combat::sheet::{Rows, Sheet};
use sim::{Seat, SimId, Snapshot, StepReason, TickInput, step};
use vfs::profile::{LayerKind, Profile, ProfileLayer};
use vfs::resolver::Resolver;
use vfs::{Discovery, Game};

use crate::scenes::{Stage, aim, seat0};

/// The folder of the sample mods in the repository.
pub(crate) const SAMPLES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../samples/mods");

/// A profile named `name` of the clean KOTOR 2 install with `folders` on
/// top, each a layer's name and a mod folder, the last one highest. The
/// install's `override` folder and the Workshop are left out, so that other
/// mods on this machine change nothing.
pub(crate) fn profile(name: &str, folders: &[(&str, &Path)]) -> Result<Arc<LoadedProfile>, String> {
    let layer = |name: &str, kind, path: Option<PathBuf>, enabled| ProfileLayer {
        name: name.into(),
        kind,
        path,
        namespace: None,
        enabled,
    };
    let mut layers = vec![
        layer("base", LayerKind::Install, None, true),
        layer("override", LayerKind::Override, None, false),
        layer("workshop", LayerKind::Workshop, None, false),
    ];
    layers.extend(
        folders.iter().map(|(name, folder)| {
            layer(name, LayerKind::ModFolder, Some(folder.to_path_buf()), true)
        }),
    );
    let profile = Profile {
        schema_version: Profile::SCHEMA_VERSION,
        name: name.into(),
        game: Game::Kotor2,
        layers,
        rules_override: None,
    };
    Ok(Arc::new(LoadedProfile::from_profile(profile, None)?))
}

/// The base resolver of the KOTOR 2 install opened with `loaded`.
pub(crate) fn resolver(discovery: &Discovery, loaded: &LoadedProfile) -> Result<Resolver, String> {
    let install = kjk_game::installs::open_with_profile(discovery, Game::Kotor2, loaded, None)?;
    Ok(install.base()?.clone())
}

/// The number of the `spells.2da` row labelled `label`.
pub(crate) fn spells_row(resolver: &Resolver, label: &str) -> Result<u16, String> {
    let spells = resolver.two_da("spells").ok_or("no spells.2da")?;
    let row = spells
        .find("label", label)
        .ok_or(format!("no spells.2da row {label}"))?;
    u16::try_from(row).map_err(|_| format!("{label} at row {row}"))
}

/// A scratch folder. Dropping it deletes the folder, so the folder is gone
/// even when a probe group fails after making it.
pub(crate) struct Scratch(PathBuf);

impl Scratch {
    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// An empty scratch folder named `name` and this process's id, in the
/// system's temporary folder.
pub(crate) fn scratch(name: &str) -> Scratch {
    let folder = std::env::temp_dir().join(format!("kjk-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    Scratch(folder)
}

/// Copies the folder `from` to `to`, with every file under it.
pub(crate) fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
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

/// Writes `files`, each a path under `folder` and its text, making the
/// folders they need.
pub(crate) fn write_files(folder: &Path, files: &[(&str, &str)]) -> Result<(), String> {
    for (path, text) in files {
        let path = folder.join(path);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(())
}

/// What row `row` costs (hundredths of a Force point) in `stage`'s
/// module, before KOTOR 2's adjustments.
pub(crate) fn row_cost(stage: &Stage, row: u16) -> i32 {
    stage
        .level
        .module()
        .and_then(|module| module.force_costs.get(usize::from(row)).copied())
        .map_or(0, |cost| i32::from(cost) * 100)
}

/// The entity of `id` in `snapshot`, if it is there.
pub(crate) fn by_id(snapshot: &Snapshot, id: SimId) -> Option<&sim::EntityState> {
    snapshot.entities.iter().find(|entity| entity.id == id)
}

/// Steps `world` from `last` until `until_ms` after `start_ms`, the player
/// aiming at the creature at `target` and doing what `script` says, and
/// returns the snapshots.
pub(crate) fn stepped(
    stage: &Stage,
    world: &mut sim::SimWorld,
    mut last: Snapshot,
    (start_ms, until_ms): (u64, u64),
    (target, script): (usize, &mut dyn FnMut(u64) -> (u16, u16, i8)),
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

/// A world stepped from `start` on `stage`, with the stage's script state.
pub(crate) fn world(stage: &Stage, start: &Snapshot) -> Result<sim::SimWorld, String> {
    let mut world =
        sim::SimWorld::from_snapshot(start, stage.level.clone()).map_err(|e| e.to_string())?;
    world.set_script_state(stage.script.clone());
    Ok(world)
}

/// The least vitality points a target has in a scene, so that it outlives
/// the powers cast at it.
pub(crate) const STURDY: u16 = 300;

/// The start of a scene on `stage`, with `player` 160 units from the
/// creature at `target`. The target's sheet is its own with at least
/// `STURDY` vitality points, changed further by `change`, and the target is
/// at full vitality.
pub(crate) fn scene_start(
    stage: &Stage,
    target: usize,
    player: Sheet,
    change: impl FnOnce(&mut Sheet),
) -> Result<Snapshot, String> {
    let mut start = stage.scene(target, 160.0, player).ok_or("no scene")?;
    let objects = sim::Instances::in_snapshot(&stage.level, &start);
    let mut sheet = crate::cast::sheet(&start.entities[target], &objects);
    sheet.max_hp = sheet.max_hp.max(STURDY);
    change(&mut sheet);
    let entity = &mut start.entities[target];
    entity.sheet = Some(sheet);
    if let Some(fighter) = entity.fighter.as_mut() {
        fighter.hp = i32::from(sheet.max_hp) * 100;
    }
    Ok(start)
}

/// A KOTOR 2 Jedi who knows only the power of `row`, with Force points for
/// it, who cannot die.
pub(crate) fn caster(row: u16) -> Sheet {
    let mut sheet = Sheet::dev_jedi();
    sheet.powers = Rows::default().with(row);
    sheet.flags |= sim::combat::sheet::flags::IMMORTAL | sim::combat::sheet::flags::TSL;
    sheet
}

/// The target's vitality (hundredths) in each of `snapshots`.
pub(crate) fn vitality(snapshots: &[Snapshot], target: SimId) -> Vec<i32> {
    snapshots
        .iter()
        .filter_map(|snapshot| {
            by_id(snapshot, target)
                .and_then(|entity| entity.fighter)
                .map(|f| f.hp)
        })
        .collect()
}

/// `world`'s game as a save at `snapshot`, written to bytes, read back and
/// loaded as the world it saved.
pub(crate) fn saved_and_loaded(
    stage: &Stage,
    world: &sim::SimWorld,
    snapshot: &Snapshot,
) -> Result<(sim::Save, sim::SimWorld), String> {
    let save = sim::Save {
        hz: stage.rate.hz(),
        level: stage.level.id(),
        snapshot: snapshot.clone(),
        script: world.script_state().clone(),
        stances: world.stance_ids(),
        power_labels: world.power_labels(),
        feat_labels: world.feat_labels(),
    };
    let loaded =
        sim::Save::decode(&save.encode()).map_err(|e| format!("the save does not read: {e:?}"))?;
    let reloaded = loaded
        .world_as_saved(stage.level.clone())
        .map_err(|e| e.to_string())?;
    Ok((loaded, reloaded))
}
