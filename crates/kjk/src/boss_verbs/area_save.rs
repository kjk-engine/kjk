//! `kjk combat bosses area-save`: a save of a playtest's party in another
//! module, for playing a combat area with the party of a boss save. The
//! save's story (`story.json`) is read, its place is moved to the module's
//! entry (or a door or waypoint), and what the story kept of that module
//! is dropped, so every creature the module places stands alive again. The
//! story is then restored there (`Story::restore`, the game's own rescue
//! path for a save it cannot read), and the world it makes is written as a
//! new save, with its meta and story, in a saves folder that is named.
//! The save it came from is only read.

use std::path::Path;

use saves::{Formats, Meta, Story};
use sim::Save;

use crate::levels::Installers;
use kjk_game::lifecycle::ItemSearch;

/// Writes the area save (see the module documentation): the story of the
/// slot folder `from`, moved to `module` arriving at `arrive`, as save `id`
/// in `root`. Returns what the restore could not bring back.
pub(super) fn write(
    discovery: &vfs::Discovery,
    from: &Path,
    module: &str,
    arrive: Option<&str>,
    (root, id): (&Path, &str),
) -> Result<Vec<String>, String> {
    if !saves::valid_id(id) {
        return Err(format!("{id}: not a save id (such as `area-1`)"));
    }
    let read = |name: &str| {
        let path = from.join(name);
        std::fs::read_to_string(&path).map_err(|error| format!("{}: {error}", path.display()))
    };
    let mut story: Story = serde_json::from_str(&read("story.json")?).map_err(|error| format!("story.json: {error}"))?;
    let meta: Meta = serde_json::from_str(&read("meta.json")?).map_err(|error| format!("meta.json: {error}"))?;
    let mut installers = Installers::default();
    let installer = installers.get(discovery, &story.game)?;
    let level = installer.prepare_one(module, arrive)?.plan.level;
    let mut arrival = crate::scenes::one_seat(level.clone(), arrive)?;
    let seat = arrival.snapshot();
    let standing = seat
        .own(sim::Seat(0))
        .and_then(|entity| entity.player)
        .ok_or("the module has no place for the player")?;
    story.place.module = module.to_ascii_lowercase();
    story.place.position = sim::math::scale(standing.origin, collision::UNIT);
    story.place.facing = standing.view[1];
    story.place.waypoint = arrive.map_or_else(String::new, str::to_string);
    story.visited.remove(&story.place.module);
    let search = ItemSearch::new(&installer);
    let items = |template: &str| search.facts(template);
    let (mut world, lost) = story.restore(&level, 1, &items)?;
    let save = Save {
        hz: sim::TICK_HZ,
        level: level.id(),
        snapshot: world.snapshot(),
        script: world.script_state().clone(),
        stances: world.stance_ids(),
        power_labels: world.power_labels(),
        feat_labels: world.feat_labels(),
        mods: world.saved_mods(),
    };
    let written = Story::of(&save, &level);
    let meta = Meta {
        name: format!("{} (area {module})", meta.name),
        module: story.place.module.clone(),
        area: format!("{module} from {}", meta.area),
        saved: saves::now(),
        blake3: None,
        build: Some(kjk_game::build_stamp().git_sha.to_string()),
        version: Some(kjk_game::build_stamp().version.to_string()),
        formats: Some(Formats {
            save: sim::SAVE_FORMAT,
            snapshot: sim::SNAPSHOT_FORMAT,
            story: saves::STORY_SCHEMA,
        }),
        ..meta
    };
    std::fs::create_dir_all(root).map_err(|error| format!("{}: {error}", root.display()))?;
    saves::write_encoded(root, Some(id), &save.encode(), &meta, Some(&written))?;
    Ok(lost)
}
