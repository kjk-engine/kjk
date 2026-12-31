//! What the player is looking at, each frame in play (`sim::target`): the
//! crosshair's ray from the camera (`play_view::Aim`), the presented
//! snapshot's targetable objects, the level's collision with the presented
//! doors. No target while a screen or a conversation is up. It fills the
//! HUD's target block (`ui::vm::TargetView`: KOTOR's own icons and words,
//! Open 365, Use 366, Dialog 371, Security 255) and the crosshair; the
//! mouse wheel (a pad's D-pad left and right) moves the
//! chosen action, on every object alike. While a pad plays and the target
//! offers more than one action, the block shows those two chords beside
//! its slots. The dumps carry it (`target`).
//!
//! The use key (E; the console's `ui act`) does the chosen action (T16,
//! T17): within its reach at once, else the player walks there first
//! (`sim::target::Walk`), steered in place of the keys (`Autopilot`,
//! `steer`), and does it on arriving. A move, jump or attack of the
//! player's own, the target going, a screen or a conversation ends the
//! walk; one that stalls or runs out of time tells the player it cannot
//! reach.
//!
//! A downed party member offers Revive (Treat Injury's icon and word, 257):
//! on arriving the player holds use facing it without a key
//! (`sim::target::Reviving`) until it stands; its own move, jump or action,
//! a hit, or the revive breaking off on the host ends the hold (E again
//! changes nothing, as during a walk).
//! The block shows the revive's progress in its bar, "Reviving" beneath;
//! the downed player's own block shows its reviver and the same bar.

use std::collections::{BTreeMap, BTreeSet};

use bevy::input::mouse::MouseWheel;
use bevy::prelude::*;
use console::{DumpDue, DumpFacts};
use sim::module::ObjectKind;
use sim::target::{Choice, Hold, Looker, Reviving, Stride, Walk};
use ui::draw::Textures;
use ui::skin::Source;
use ui::vm::{TargetAction, TargetView};

use crate::dialogue_view::{Fill, said, shown_name};
use crate::loot::{Outgoing, Told, words};
use asset_odyssey::hooks;

use crate::play_view::Aim;
use crate::scene::{DormantCell, PrimaryScene, RenderCell, SceneModel};
use crate::ship_inside;
use crate::sim_host::{OwnSeat, OwnView, PresentedSnapshot, SceneSwap};
use crate::ui_view::Ui;

/// The command a walk to a target or a revive's hold steers the player by,
/// while one is under way, and what of the player's own cancels it
/// (`sim::target::steer`); `cancelled` set when it did.
#[derive(Resource, Default)]
pub struct Autopilot {
    pub command: Option<sim::Command>,
    pub breaks: u16,
    pub cancelled: bool,
}

/// The use key pressed by the console (`ui act`), and the action chosen
/// first if it named one (`ui act N`, from 0, as the wheel moves it).
#[derive(Resource, Default)]
pub struct Acted(pub bool, pub Option<usize>);

/// The console's `ui target TAG`: the target held on the nearest object so
/// tagged (or made from that template: remains, `*bag2`), as if the
/// crosshair were on it (`ui target` lets it go).
#[derive(Resource, Default)]
pub struct Pinned(pub Option<String>);

/// The target, what may be done to it and which is chosen (the wheel moves
/// it, a new target resets it; `docs/UI.md`), and the walk there under way.
#[derive(Resource, Default)]
pub struct Targeted {
    pub object: Option<u32>,
    pub choices: Vec<Choice>,
    pub selected: usize,
    /// Whether the use key does the selected choice at once, because the character stands close
    /// enough to the target. With KOTOR's controls such a target goes before a vehicle. It is
    /// false when the use key only steps to the next target (`combat_modes::use_key_steps`), and
    /// for a talk with a companion who follows the player. Companions nearly always stand close
    /// enough, and would keep the player out of every vehicle. A click still talks to them.
    pub takes_use_key: bool,
    /// The object an Open was asked of while it offered Security (a lock
    /// the body could pick): once it is the target again, the choice moves
    /// to Security, so the use key's next press picks the lock. The games'
    /// lessons (Trask's on the Endar Spire) ask for a click on the Security
    /// icon, which play's crosshair has no cursor for (#231).
    tried_lock: Option<u32>,
    hold: Hold,
    walk: Option<Walk>,
    reviving: Option<Reviving>,
    /// The target's menu point in the game's space (metres, `menu_point`),
    /// which `project` puts on the screen for the floating target block.
    menu: Option<[f32; 3]>,
    /// The target's own model when it is a door or a placeable: `project`
    /// floats the block over one of the model's nodes in its place.
    menu_model: Option<MenuModel>,
    /// The middle of the target's pick volume in the game's space and the
    /// volume's width (metres, `reticle_body`), which `project` puts on
    /// the screen for the reticle round the target.
    body: Option<([f32; 3], f32)>,
    /// The target when it is a creature: `project` centres the reticle on
    /// its drawn body (`body_middle`) in the pick volume's place.
    creature: Option<sim::SimId>,
    /// The middle of the target's torso when it is a creature (the game's
    /// space, metres, `lock_on::torso`): the Dot style of the enemy reticle
    /// is centred there.
    chest: Option<[f32; 3]>,
    /// The object Swap to previous or next interaction stepped to past the
    /// target's first or last interaction (`sim::target::stepping`), and
    /// what the view picked then. It stays the target until the view picks
    /// something else or it leaves the pick's range.
    stepped: Option<Stepped>,
    /// The stepped-to target starts on its last interaction (stepped back
    /// onto it), not its first.
    enter_last: bool,
    /// Once the object stepped to is the target, `project` checks whether
    /// the camera sees it, and turns the view onto it if not (`LookTurn`).
    look_due: bool,
    /// Until when (ms, real time) the object stepped to counts from what
    /// the view picks, whatever that is: while the view turns onto it and
    /// for `TURN_SETTLE_MS` after, while the picks catch up with the camera.
    anchored_until: u64,
}

/// How long after the view turns onto an object stepped to it stays the
/// target whatever the view picks (ms, `Targeted::anchored_until`): the
/// presented view and the pick's hold (`Hold`) catch up with the camera
/// in that time.
const TURN_SETTLE_MS: u64 = 400;

/// The view turning onto an object stepped to off the screen
/// (`Targeted::look_due`). `project` works out the whole turn from the
/// scene's camera (`camera_turn`) as it starts. `pick_view` then turns the
/// view a little each frame, as a mouse would, in a time as long as the
/// turn is wide (`turn_ms`: a half turn in `HALF_TURN_MS`). The turn speeds
/// up until halfway and slows down after (`eased`). It is one turn,
/// straight onto the object, with no second turn after it to correct it.
/// The view turns only while the player stands still, and never onto an
/// enemy. The player turning the view or moving stops it. The second field
/// is how long the camera stays put where it should be once the turn has
/// ended (ms, `SNAP_AFTER_MS`, `play_view::View::snap_camera`).
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq)]
pub struct LookTurn(pub Option<Turning>, pub f32);

/// How long after a turn onto an object stepped to the camera keeps going
/// straight to where it should be (ms, `LookTurn`), so that its chase and
/// its rise under a ceiling have nothing to ease out after the turn.
pub(crate) const SNAP_AFTER_MS: f32 = 300.0;

/// A turn under way (`LookTurn`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Turning {
    /// The whole turn (degrees, as `pad::Actions::turn` takes them: x to
    /// the right, y down).
    pub total: Vec2,
    /// How long the whole turn takes (ms, `turn_ms`).
    pub span_ms: f32,
    /// How much of that time has gone by (ms).
    pub done_ms: f32,
    /// Moving does not take the turn over (only the mouse and the right
    /// stick do): the lock's levelling of the view as the camera comes back
    /// behind the character (`lock_on::recentre`).
    pub kept_moving: bool,
}

impl Turning {
    /// A turn by `total` that has not started yet, taking `turn_ms(total)`.
    pub(crate) fn new(total: Vec2) -> Turning {
        Turning {
            total,
            span_ms: turn_ms(total),
            done_ms: 0.0,
            kept_moving: false,
        }
    }
}

/// How much of a turn onto an object stepped to is done once `share` of
/// its time has gone by (both from 0 to 1). The turn speeds up evenly until
/// halfway and slows down evenly after, so it starts and ends at rest. It
/// still takes exactly its time: at a share of 1 the whole turn is done.
pub(crate) fn eased(share: f32) -> f32 {
    let share = share.clamp(0.0, 1.0);
    if share < 0.5 {
        2.0 * share * share
    } else {
        let left = 1.0 - share;
        1.0 - 2.0 * left * left
    }
}

/// How long the view takes to turn half round onto an object stepped to
/// off the screen (ms, `LookTurn`). A turn takes as much of it as it is
/// wide: a quarter turn half of it (`turn_ms`).
const HALF_TURN_MS: f32 = 250.0;

/// How long the view takes to make `turn` (degrees across and down,
/// `LookTurn`): `HALF_TURN_MS` for each 180 degrees of it.
pub fn turn_ms(turn: Vec2) -> f32 {
    turn.length() / 180.0 * HALF_TURN_MS
}

/// How many times `camera_turn` works out where the camera will stand once
/// it has turned, and aims again from there.
const AIM_PASSES: usize = 4;

/// The turn that points the scene's camera at `middle` (the game's space,
/// metres): degrees to the right and down, as `pad::Actions::turn` takes
/// them. None without a scene camera. The camera swings round `pivot` (the
/// character's crosshair, `sim::combat::mind::crosshair`) as the view
/// turns, its offset from it turning with the view: the turn is aimed from
/// where the camera will stand when it ends, worked out again from each
/// aim (`AIM_PASSES`), so that one turn lands on the object, with no
/// correction after it. Without a pivot it is aimed from the camera.
pub fn camera_turn(
    middle: [f32; 3],
    pivot: Option<Vec3>,
    cameras: &Query<(&GlobalTransform, &Camera), crate::lifecycle_view::SceneCamera>,
    origin: Option<&crate::scene::RenderOrigin>,
) -> Option<Vec2> {
    use collision::trig::atan2_deg;
    use sim::combat::mind::turn;
    let (place, _) = cameras.single().ok()?;
    let to_game = crate::scene::game_to_bevy().inverse();
    let angles = |d: Vec3| {
        let flat = d.truncate().length();
        (atan2_deg(-d.z, flat), atan2_deg(d.y, d.x))
    };
    // The view's turn as a rotation: about Z by its yaw, then down by its
    // pitch.
    let facing = |pitch: f32, yaw: f32| {
        Quat::from_rotation_z(yaw.to_radians()) * Quat::from_rotation_y(pitch.to_radians())
    };
    let target = Vec3::from_array(middle);
    let (pitch, yaw) = angles(to_game * *place.forward());
    let camera = crate::scene::to_game_world(place.translation(), origin);
    let pivot = pivot.unwrap_or(camera);
    // The camera's offset from the pivot in the view's own frame, which
    // the turn carries round.
    let offset = facing(pitch, yaw).inverse() * (camera - pivot);
    let mut aim = angles(target - pivot);
    for _ in 0..AIM_PASSES {
        let at = pivot + facing(aim.0, aim.1) * offset;
        aim = angles(target - at);
    }
    let (to_pitch, to_yaw) = aim;
    Some(Vec2::new(turn(yaw, to_yaw), turn(to_pitch, pitch)))
}

/// An object stepped to (`Targeted::stepped`).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Stepped {
    object: u32,
    from: Option<u32>,
}

/// The object after (`step` 1) or before (-1) `index` in `order`
/// (`sim::target::stepping`, left to right), round from the last to the
/// first and back. `None` when no other object is there to step to.
fn step_object(order: &[u32], index: u32, step: i64) -> Option<u32> {
    let next = match order.iter().position(|&object| object == index) {
        Some(at) => order[(at as i64 + step).rem_euclid(order.len() as i64) as usize],
        None if step > 0 => *order.first()?,
        None => *order.last()?,
    };
    (next != index).then_some(next)
}

/// The narrowest the reticle round a target is measured as, in metres: a
/// creature's pick volume, 0.4 metres in radius. An open door has no pick
/// volume of its own (it is picked by its brushes) and takes this width.
const RETICLE_LEAST_WIDTH: f32 = 0.8;

/// The middle of `candidate`'s pick volume (game space, metres), half its
/// height over its feet, and the volume's width, twice its radius but never
/// under `RETICLE_LEAST_WIDTH`. The reticle round the target is centred on
/// that middle and is as wide as the volume
/// (`ui::screens::hud::interaction_reticle`).
fn reticle_body(candidate: &sim::target::Candidate) -> ([f32; 3], f32) {
    let [x, y, z] = candidate.feet;
    let width = (2.0 * candidate.radius).max(RETICLE_LEAST_WIDTH);
    ([x, y, z + candidate.height / 2.0], width)
}

/// A door or placeable the block floats over: its object number, and
/// whether it is a corpse (remains whose `bodybag.2da` row says so).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct MenuModel {
    object: u32,
    corpse: bool,
}

impl Targeted {
    /// Ends the walk and the revive's hold under way.
    fn stop(&mut self) {
        self.walk = None;
        self.reviving = None;
    }
}

/// KOTOR's words for a choice (talk-table strrefs).
mod lines {
    pub const OPEN: u32 = 365;
    pub const USE: u32 = 366;
    pub const CLOSE: u32 = 1582;
    pub const DIALOG: u32 = 371;
    pub const SECURITY: u32 = 255;
    pub const TREAT_INJURY: u32 = 257;
    pub const DISARM_MINE: u32 = sim::locks::lines::DISARM_MINE;
    pub const RECOVER_MINE: u32 = sim::locks::lines::RECOVER_MINE;
    pub const SET_MINE: u32 = sim::locks::lines::SET_MINE;
    /// "Lock": TSL's menu names a kit set on a lock "<kit> (Lock)".
    pub const LOCK: u32 = 48_180;
    /// "Bash", in both games' talk tables.
    pub const BASH: u32 = 368;
}

/// A choice's icon, by the kind of its object (an item's its own).
fn icon(choice: Choice, kind: ObjectKind) -> &'static str {
    match (choice, kind) {
        (Choice::Open | Choice::Close, ObjectKind::Door) => "i_opendoor",
        (Choice::Open | Choice::Close, _) => "i_openplace",
        (Choice::Use, _) => "i_useplace",
        (Choice::Talk, _) => "i_dialog",
        (Choice::Ride { .. }, _) => "i_useplace",
        (Choice::Unlock { .. }, _) => "isk_security",
        (Choice::Revive | Choice::Item { .. }, _) => "isk_treatinj",
        (Choice::Disarm, _) => "i_disablemine",
        (Choice::Recover, _) => "i_recovermine",
        (Choice::Mine { .. }, _) => "isk_demolitions",
        (Choice::Bash, _) => "i_attack",
    }
}

/// A kit's entry in TSL's menu for a mine on a lock: the kit's name, then
/// "(Lock)", then the count where the party carries more than one, as
/// TSL's menu writes it ("Frag Mine (Lock) (3)").
fn kit_label(
    kits: &[(u32, String, u16)],
    kit: u32,
    look: Option<&(u32, String, u32)>,
    item_name: &dyn Fn(u32) -> Vec<u8>,
    lock: &[u8],
) -> Vec<u8> {
    let mut label = item_name(look.map_or(u32::MAX, |(.., name)| *name));
    label.extend_from_slice(b" (");
    label.extend_from_slice(lock);
    label.push(b')');
    let stack = kits
        .iter()
        .find(|(id, ..)| *id == kit)
        .map_or(1, |(.., stack)| *stack);
    if stack > 1 {
        label.extend_from_slice(format!(" ({stack})").as_bytes());
    }
    label
}

/// A body's sheet without its effects: its own, else its module's.
fn sheet_of(
    snapshot: &sim::Snapshot,
    level: &sim::Level,
    body: &sim::EntityState,
) -> Option<sim::combat::Sheet> {
    body.sheet.or_else(|| {
        sim::Instances::in_snapshot(level, snapshot)
            .of_entity(body)
            .and_then(|facts| facts.sheet)
    })
}

/// Whether `entity` (placed with `facts`) is hostile to the player: a
/// creature by its faction, as the standings scripts left are (Tatooine's
/// Sand People at peace with the party are not), or a trap. A mine is
/// hostile when the sim marks it hostile to the party (`sim::trap::HOSTILE`).
/// The sim judges a mine by its real faction, which for a laid or
/// script-made mine is its maker's and not its template's. A trapped door or
/// placeable is hostile by its own faction, as a creature is, so a trapped
/// neutral container can still be opened. The target block draws such a target
/// red, and the interaction reticle round it is the combat reticle. A party member is never hostile,
/// whatever its faction says, as lock-on and aim assist take it
/// (`lock_on::enemy`): a companion under a script's hostile faction is not
/// stepped to as an enemy. The factions of mods, groups of players and duels can also make a
/// character an enemy of the player's own character `me`, or no enemy.
fn hostile_to_player(
    (snapshot, level): (&sim::Snapshot, &sim::Level),
    entity: &sim::EntityState,
    facts: &sim::module::ObjectData,
    me: sim::SimId,
) -> bool {
    let standing = snapshot.standings_in(level);
    let against = |faction: u8| {
        standing
            .is_some_and(|standing| standing.hostile(faction, sim::combat::sheet::factions::PLAYER))
    };
    let sheet = entity.sheet.or(facts.sheet);
    let fighter = entity.fighter.as_ref();
    let creature = fighter.zip(sheet).is_some_and(|(fighter, sheet)| {
        let faction = fighter.faction.unwrap_or(sheet.faction);
        let is_enemy = !sim::party_member(entity) && against(faction);
        standing.map_or(is_enemy, |standing| {
            sim::target::is_enemy_of(standing, (entity, faction), Some(me), is_enemy)
        })
    });
    let trap = facts.trap.as_ref().is_some_and(|trap| {
        level
            .module()
            .is_some_and(|module| module.traps.get(usize::from(trap.row)).is_some())
    }) && match entity.kind {
        sim::Kind::Object(ObjectKind::Trigger, _) => entity
            .object
            .is_some_and(|object| object.trap & sim::trap::HOSTILE != 0),
        _ => against(
            (entity.object)
                .and_then(|object| object.faction)
                .unwrap_or(facts.faction),
        ),
    };
    creature || trap
}

/// The objects in `placed` (`sim::target::stepping`'s list) that Swap to
/// previous and next interaction may step to. While a hostile creature is
/// among them, the player is in combat, and only the hostile objects are
/// kept (`hostile`). Otherwise every object is kept. Looking at an object
/// still targets it in combat, as it does on `main`. Only the steps leave
/// it out.
fn steppable(placed: Vec<(f32, u32)>, hostile: impl Fn(u32) -> (bool, bool)) -> Vec<(f32, u32)> {
    let marked: Vec<((f32, u32), (bool, bool))> = placed
        .into_iter()
        .map(|(bearing, index)| ((bearing, index), hostile(index)))
        .collect();
    let combat = marked.iter().any(|(_, (foe, creature))| *foe && *creature);
    marked
        .into_iter()
        .filter(|(_, (foe, _))| !combat || *foe)
        .map(|(placed, _)| placed)
        .collect()
}

/// The items `body` wears that it may use on a foe (a droid's utility
/// items: `sim::script::items::spell_for`, the host's own rule), with a use
/// left: their choices, and their templates by id.
fn worn_on_foes(
    snapshot: &sim::Snapshot,
    level: &sim::Level,
    body: &sim::EntityState,
) -> Vec<(Choice, String)> {
    let (Some(library), Some(sheet)) = (level.scripts(), sheet_of(snapshot, level, body)) else {
        return Vec::new();
    };
    snapshot
        .goods
        .items
        .iter()
        .filter(|(_, item)| item.holder == body.id.0 && item.slot.is_some())
        .filter_map(|(id, item)| {
            let facts = snapshot.goods.facts(library.items(), &item.template)?;
            let row = sim::script::items::spell_for(library, facts, sheet.race, false)?;
            let choice = Choice::Item {
                item: *id,
                reach_dm: library.spell(row).reach_dm,
            };
            (item.uses(facts) > 0).then(|| (choice, item.template.clone()))
        })
        .collect()
}

/// KOTOR 2's "Empty" and "Nothing", from its own talk table in both games.
const EMPTY: u32 = 125_550;
const NOTHING: u32 = 125_551;

/// A container's `name` as KOTOR 2's target menu shows it: with " (Empty)"
/// after it once nothing is left in it, or " (Nothing)" for one that is
/// searched (`GuiAssets::searched`). K1 shows neither; kjk shows them in
/// both games.
fn emptied(
    ui: &mut Ui,
    snapshot: &sim::Snapshot,
    container: &sim::EntityState,
    template: &str,
    name: String,
) -> String {
    if snapshot.goods.empty.binary_search(&container.id.0).is_err() {
        return name;
    }
    let Some(assets) = ui.assets.as_mut() else {
        return name;
    };
    let strref = if assets.searched(template) {
        NOTHING
    } else {
        EMPTY
    };
    match assets.text(Source::Skin, strref) {
        Some(word) => format!("{name} ({})", fmt_odyssey::code_page(&word)),
        None => name,
    }
}

/// A body's name: a creature's, else "Player N" for a seat's avatar.
pub(crate) fn name_of(entity: &sim::EntityState, instances: &sim::Instances) -> String {
    instances
        .of_entity(entity)
        .map(|facts| facts.name.clone())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| match entity.kind {
            sim::Kind::Avatar(seat) => format!("Player {}", u16::from(seat.0) + 1),
            _ => String::new(),
        })
}

/// Where the original games float the target block over `entity` (game
/// space, metres). A creature's menu point stands over its soles
/// (`session::view_rig::creature_menu_point`). The games take any other
/// object's point from its model (`model_point`, which `project` finds).
/// Until the model is drawn, kjk takes the top of the object's targeting
/// cylinder (`candidate`), else the object's position.
fn menu_point(
    entity: &sim::EntityState,
    facts: Option<&sim::module::ObjectData>,
    candidate: Option<&sim::target::Candidate>,
) -> [f32; 3] {
    let [x, y, z] = entity.position;
    let creature =
        entity.fighter.is_some() || facts.is_some_and(|facts| facts.kind == ObjectKind::Creature);
    if creature {
        let tag = facts.map_or("", |facts| facts.tag.as_str());
        return session::view_rig::creature_menu_point(entity, tag);
    }
    match candidate {
        Some(candidate) => {
            let [x, y, z] = candidate.feet;
            [x, y, z + candidate.height]
        }
        None => [x, y, z],
    }
}

/// The door or placeable `entity` (with `facts`) as the block floats over
/// it, or `None` for a creature.
fn menu_model(
    entity: &sim::EntityState,
    facts: Option<&sim::module::ObjectData>,
    level: &sim::Level,
) -> Option<MenuModel> {
    let sim::Kind::Object(kind, object) = entity.kind else {
        return None;
    };
    if kind == ObjectKind::Creature || entity.fighter.is_some() {
        return None;
    }
    let corpse = facts
        .zip(level.module())
        .and_then(|(facts, module)| sim::remains::bag_of(module, &facts.template))
        .is_some_and(|row| row.corpse);
    Some(MenuModel { object, corpse })
}

/// Where KOTOR 2 floats the block over a door or placeable (`menu`), in
/// Bevy's space. A corpse's point is its model's root dummy node. Any
/// other door or placeable's point, and a corpse's whose model has no root
/// dummy, is the model's look-at hook node. A model with neither node gives
/// the middle of the box around its meshes, as they rest. `None` while the
/// model is not drawn.
#[allow(clippy::type_complexity)]
fn model_point(
    menu: MenuModel,
    scene: &crate::viewer::LoadedScene,
    primary_cell: RenderCell,
    made: Option<&crate::made::Made>,
    (models, children, globals): (
        &Query<(Entity, &SceneModel), Without<DormantCell>>,
        &Query<&Children>,
        &Query<&GlobalTransform>,
    ),
) -> Option<Vec3> {
    let (root, model) = object_model(menu, scene, primary_cell, made, (models, children))?;
    let ir = &scene.models.get(model.index)?.ir;
    match menu_node(ir, menu.corpse) {
        Ok(node) => Some(globals.get(*model.nodes.get(node)?).ok()?.translation()),
        Err(middle) => Some(globals.get(root).ok()?.transform_point(middle)),
    }
}

/// The drawn model of the door or placeable `menu`: the entity that holds
/// it and the model. `None` while it is not drawn.
#[allow(clippy::type_complexity)]
fn object_model<'a>(
    menu: MenuModel,
    scene: &crate::viewer::LoadedScene,
    primary_cell: RenderCell,
    made: Option<&crate::made::Made>,
    (models, children): (
        &'a Query<(Entity, &SceneModel), Without<DormantCell>>,
        &Query<&Children>,
    ),
) -> Option<(Entity, &'a SceneModel)> {
    let root = model_root(menu.object, scene, primary_cell, made, models)?;
    std::iter::once(root)
        .chain(children.iter_descendants(root))
        .find_map(|entity| models.get(entity).ok())
}

/// The middle of the door or placeable `menu`'s drawn model (Bevy's
/// space): the middle of the box around its meshes as they rest, where the
/// model stands now. `None` while the model is not drawn, or has no
/// meshes (a corpse's remains, whose body lies under them).
#[allow(clippy::type_complexity)]
fn object_middle(
    menu: MenuModel,
    scene: &crate::viewer::LoadedScene,
    primary_cell: RenderCell,
    made: Option<&crate::made::Made>,
    (models, children, globals): (
        &Query<(Entity, &SceneModel), Without<DormantCell>>,
        &Query<&Children>,
        &Query<&GlobalTransform>,
    ),
) -> Option<Vec3> {
    let (entity, model) = object_model(menu, scene, primary_cell, made, (models, children))?;
    let bounds = scene.models.get(model.index)?.ir.rest_bounds()?;
    let middle = (Vec3::from_slice(&bounds[..3]) + Vec3::from_slice(&bounds[3..])) / 2.0;
    Some(globals.get(entity).ok()?.transform_point(middle))
}

/// The node of `ir` KOTOR 2 floats the block over (`model_point`), or,
/// where the model has none, the middle of the box around its meshes in
/// the model's own space. A corpse's node is its root dummy, else its
/// look-at hook. Any other door's or placeable's node is its look-at hook.
fn menu_node(ir: &asset_odyssey::model::ModelIr, corpse: bool) -> Result<usize, Vec3> {
    let names: &[&str] = if corpse {
        &[hooks::ROOT_DUMMY, hooks::LOOK_AT_HOOK]
    } else {
        &[hooks::LOOK_AT_HOOK]
    };
    names
        .iter()
        .find_map(|name| ir.node_index(name))
        .ok_or_else(|| {
            // KOTOR 2's box starts inside out (10,000 metres each way), so
            // a model with no meshes gives its own origin.
            ir.rest_bounds().map_or(Vec3::ZERO, |bounds| {
                (Vec3::from_slice(&bounds[..3]) + Vec3::from_slice(&bounds[3..])) / 2.0
            })
        })
}

/// Interaction stepping's rules that need no world (`kjk sim probes --only
/// "interaction stepping"`). A turn onto an object stepped to speeds up
/// until halfway, slows down after, and ends on time and on the whole turn,
/// however the frames fall (`eased`, `Turning`). While a hostile creature is
/// in reach, only enemies may be stepped to. A hostile trap alone does not
/// start a fight, and outside one every object may be stepped to
/// (`steppable`). The steps go round the list both ways (`step_object`).
#[cfg(feature = "probes")]
pub fn stepping_probes() -> sim::probe::Checks {
    // Eased: at rest at both ends, half done at half time, fastest at half.
    let rate = |at: f32| (eased(at + 0.001) - eased(at)) / 0.001;
    let shape = eased(0.0) == 0.0
        && eased(1.0) == 1.0
        && (eased(0.5) - 0.5).abs() < 1e-6
        && rate(0.0) < 0.01
        && rate(0.999) < 0.01
        && rate(0.25) < rate(0.49)
        && rate(0.75) < rate(0.51)
        && (0..100).all(|step| eased(step as f32 / 100.0) <= eased((step + 1) as f32 / 100.0));
    // A turn of 120 degrees across and 20 down, walked through in uneven
    // frames as `pick_view` does: the whole turn, in its own time.
    let mut turning = Turning::new(Vec2::new(120.0, 20.0));
    let span = turning.span_ms;
    let (mut turned, mut elapsed, mut frames) = (Vec2::ZERO, 0.0, 0);
    let steps = [7.0, 16.6, 33.3, 4.0, 16.6, 50.0];
    while turning.done_ms < turning.span_ms {
        let dt = steps[frames % steps.len()];
        let before = eased(turning.done_ms / turning.span_ms);
        turning.done_ms = (turning.done_ms + dt).min(turning.span_ms);
        turned += turning.total * (eased(turning.done_ms / turning.span_ms) - before);
        elapsed += dt;
        frames += 1;
    }
    let whole = (turned - Vec2::new(120.0, 20.0)).length() < 1e-3
        && (span - turn_ms(Vec2::new(120.0, 20.0))).abs() < 1e-3
        && elapsed >= span
        && elapsed - span < 50.0;
    // Bearings (degrees) and numbers: 1 a door, 2 a friend, 3 a hostile
    // creature, 4 a hostile trap, 5 a container.
    let foe = |index: u32| match index {
        3 => (true, true),
        4 => (true, false),
        2 => (false, true),
        _ => (false, false),
    };
    let placed = vec![(-90.0, 1), (-20.0, 2), (10.0, 3), (40.0, 4), (120.0, 5)];
    let fight = sim::target::step_order(&steppable(placed.clone(), foe));
    let calm = sim::target::step_order(&steppable(
        vec![(-90.0, 1), (-20.0, 2), (40.0, 4), (120.0, 5)],
        foe,
    ));
    let nearest_in_fight = sim::target::nearest_step(&steppable(placed, foe));
    let combat = fight == [3, 4] && calm == [1, 2, 4, 5] && nearest_in_fight == Some(3);
    let order = [1, 2, 3];
    let round = step_object(&order, 3, 1) == Some(1)
        && step_object(&order, 1, -1) == Some(3)
        && step_object(&[3], 3, 1).is_none()
        && step_object(&order, 9, 1) == Some(1)
        && step_object(&order, 9, -1) == Some(3);
    vec![
        (
            "step_turn_eased",
            sim::probe::check(
                shape,
                format!(
                    "at rest at both ends, half at half time, fastest at half: rates {:.2}, {:.2}, {:.2}",
                    rate(0.0),
                    rate(0.49),
                    rate(0.999)
                ),
            ),
        ),
        (
            "step_turn_on_time",
            sim::probe::check(
                whole,
                format!(
                    "turned {turned:?} of [120, 20] in {elapsed} ms over {frames} frames, the turn's time {span} ms"
                ),
            ),
        ),
        (
            "step_combat_enemies_only",
            sim::probe::check(
                combat,
                format!(
                    "in a fight {fight:?} (nearest {nearest_in_fight:?}), with only a trap hostile {calm:?}"
                ),
            ),
        ),
        (
            "step_order_round",
            sim::probe::check(
                round,
                "next and previous wrap round, a lone object has no other".into(),
            ),
        ),
    ]
}

/// The block's point on a door's or placeable's model (`menu_node`): a
/// corpse's root dummy before its look-at hook, any other's look-at hook
/// only, and the middle of the meshes' box, or the model's origin without
/// meshes, where the model has neither node.
#[cfg(feature = "probes")]
pub fn menu_node_probes() -> sim::probe::Checks {
    // A model whose root holds a mesh from (-1, 0, 0) to (1, 2, 4), with
    // the nodes `names` under it.
    let model = |names: &[&str], mesh: bool| {
        let meshes = mesh.then(|| asset_odyssey::model::MeshIr {
            positions: vec![[-1.0, 0.0, 0.0], [1.0, 2.0, 4.0]],
            indices: vec![0, 1, 0],
            ..crate::course::mesh("probe")
        });
        let mut ir = crate::course::model_of("root", meshes.into_iter().collect());
        let root = ir.nodes[0].clone();
        ir.nodes
            .extend(names.iter().map(|name| asset_odyssey::model::NodeIr {
                name: (*name).into(),
                ..root.clone()
            }));
        ir
    };
    let both = model(&[hooks::LOOK_AT_HOOK, hooks::ROOT_DUMMY], true);
    let found = [
        menu_node(&both, true),
        menu_node(&both, false),
        menu_node(&model(&[hooks::ROOT_DUMMY], true), false),
        menu_node(&model(&[], false), false),
    ];
    let want = [Ok(2), Ok(1), Err(Vec3::new(0.0, 1.0, 2.0)), Err(Vec3::ZERO)];
    vec![(
        "target_block_model_point",
        sim::probe::check(
            found == want,
            format!(
                "a corpse with both nodes, a placeable with both, one with only a root dummy, one with no mesh: {found:?}"
            ),
        ),
    )]
}

/// What the drawn models say about each targetable object, by sim id
/// (`drawn_targets`). The view mods read the reticle points
/// (`read_reticle_point`), and the cursor's world pick uses the sizes.
#[derive(Resource, Default, Clone, Debug, PartialEq)]
pub struct DrawnTargets {
    /// Where the original games centre the targeting reticle, measured
    /// from the model's root (game-space metres). A creature's model root
    /// stands at its soles. A door's or placeable's stands where it is
    /// placed.
    pub offsets: BTreeMap<u32, [f32; 3]>,
    /// A creature's pick radius from its appearance's `hitradius`, and the
    /// height of its drawn model over its soles (metres).
    pub sizes: BTreeMap<u32, (f32, f32)>,
    /// Those who are drawn here and are in another cell, such as the people in the seats of the
    /// ship around a room. Nobody can choose them as a target.
    pub guests: BTreeSet<u32>,
}

/// The node of a creature's drawn model where the original games centre
/// the targeting reticle. They look for `head_g` in the body model, then
/// for `head_g` in the head model hung on it, then for the body model's
/// `rootdummy`. `models` lists the body's models, the body model first.
fn reticle_node<'a>(
    models: impl Iterator<Item = (&'a asset_odyssey::model::ModelIr, usize)> + Clone,
) -> Option<(usize, usize)> {
    let mut all = models.clone();
    let body = all.next()?;
    let head = |(ir, at): (&asset_odyssey::model::ModelIr, usize)| {
        ir.node_index(hooks::HEAD).map(|node| (at, node))
    };
    head(body).or_else(|| all.find_map(head)).or_else(|| {
        body.0
            .node_index(hooks::ROOT_DUMMY)
            .map(|node| (body.1, node))
    })
}

/// The reticle node's choice (`reticle_node`). A body with `head_g` uses its
/// own. A body without it uses its head model's. A body whose head has none
/// either uses its `rootdummy`.
#[cfg(feature = "probes")]
pub fn reticle_node_probes() -> sim::probe::Checks {
    let model = |names: &[&str]| {
        let mut ir = crate::course::model_of("root", Vec::new());
        let root = ir.nodes[0].clone();
        ir.nodes
            .extend(names.iter().map(|name| asset_odyssey::model::NodeIr {
                name: (*name).into(),
                ..root.clone()
            }));
        ir
    };
    let body_with_head = model(&[hooks::ROOT_DUMMY, hooks::HEAD]);
    let body = model(&[hooks::ROOT_DUMMY]);
    let head = model(&[hooks::HEAD]);
    let bare = model(&[]);
    let found = [
        reticle_node([(&body_with_head, 0), (&head, 1)].into_iter()),
        reticle_node([(&body, 0), (&head, 1)].into_iter()),
        reticle_node([(&body, 0), (&bare, 1)].into_iter()),
        reticle_node([(&bare, 0)].into_iter()),
    ];
    let want = [Some((0, 2)), Some((1, 1)), Some((0, 1)), None];
    vec![(
        "reticle_node_order",
        sim::probe::check(
            found == want,
            format!("body head, head model's head, root dummy, nothing: {found:?}"),
        ),
    )]
}

/// Fills `DrawnTargets` from the posed models, after the frame's transforms
/// are set. A creature's reticle point is its `reticle_node`. A door's or
/// placeable's is its `model_point`.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn drawn_targets(
    presented: Option<Res<PresentedSnapshot>>,
    (swap, own): (Option<Res<SceneSwap>>, Option<Res<OwnView>>),
    (roots, heights): (
        Option<Res<crate::cast::BodyRoots>>,
        Option<Res<crate::cast::BodyHeights>>,
    ),
    (primary, made): (PrimaryScene, Option<Res<crate::made::Made>>),
    (models, children, globals): (
        Query<(Entity, &SceneModel), Without<DormantCell>>,
        Query<&Children>,
        Query<&GlobalTransform>,
    ),
    mut ui: ResMut<Ui>,
    mut drawn: ResMut<DrawnTargets>,
    mut radii: Local<BTreeMap<u16, Option<f32>>>,
) {
    let (Some(presented), Some(swap), Some((primary_cell, scene))) =
        (presented, swap, primary.cell().zip(primary.get()))
    else {
        if *drawn != DrawnTargets::default() {
            *drawn = DrawnTargets::default();
        }
        return;
    };
    let snapshot = presented.0.current();
    let level = &swap.level;
    let instances = sim::Instances::in_snapshot(level, snapshot);
    let to_game = crate::scene::game_to_bevy().inverse();
    let at = |entity: Entity| globals.get(entity).ok().map(GlobalTransform::translation);
    let mut offsets = BTreeMap::new();
    let mut sizes = BTreeMap::new();
    for entity in &snapshot.entities {
        let facts = instances.of_entity(entity);
        let id = entity.id.0;
        if let Some(&root) = roots.as_ref().and_then(|roots| roots.0.get(&entity.id)) {
            let posed: Vec<&SceneModel> = std::iter::once(root)
                .chain(children.iter_descendants(root))
                .filter_map(|node| models.get(node).ok().map(|(_, model)| model))
                .collect();
            let irs = posed
                .iter()
                .enumerate()
                .filter_map(|(at, model)| Some((&scene.models.get(model.index)?.ir, at)));
            let point = reticle_node(irs)
                .and_then(|(model, node)| at(*posed.get(model)?.nodes.get(node)?));
            if let (Some(point), Some(base)) = (point, at(root)) {
                offsets.insert(id, (to_game * (point - base)).to_array());
            }
            let appearance = facts.and_then(|facts| Some(facts.body.as_ref()?.appearance));
            let radius = appearance.and_then(|row| {
                *radii.entry(row).or_insert_with(|| {
                    let assets = ui.bypass_change_detection().assets.as_mut()?;
                    let cell = assets.cell("appearance", usize::from(row), "hitradius")?;
                    cell.trim()
                        .parse::<f32>()
                        .ok()
                        .filter(|radius| *radius > 0.0)
                })
            });
            let height = heights
                .as_ref()
                .and_then(|heights| heights.0.get(&entity.id));
            if let (Some(radius), Some(&height)) = (radius, height) {
                sizes.insert(id, (radius, height));
            }
            continue;
        }
        let Some(menu) = menu_model(entity, facts, level) else {
            continue;
        };
        let root = model_root(menu.object, scene, primary_cell, made.as_deref(), &models);
        let point = model_point(
            menu,
            scene,
            primary_cell,
            made.as_deref(),
            (&models, &children, &globals),
        );
        if let (Some(point), Some(base)) = (point, root.and_then(at)) {
            offsets.insert(id, (to_game * (point - base)).to_array());
        }
    }
    let guests = own.map_or_else(Vec::new, |own| ship_inside::guests(&own, level));
    let next = DrawnTargets {
        offsets,
        sizes,
        guests: guests.into_iter().map(|who| who.0).collect(),
    };
    if *drawn != next {
        *drawn = next;
    }
}

/// The scene entity that roots the model of the door or placeable with the
/// object number `object`.
fn model_root(
    object: u32,
    scene: &crate::viewer::LoadedScene,
    primary_cell: RenderCell,
    made: Option<&crate::made::Made>,
    models: &Query<(Entity, &SceneModel), Without<DormantCell>>,
) -> Option<Entity> {
    scene
        .instance_models
        .get(&object)
        .and_then(|&index| {
            models
                .iter()
                .find(|(_, model)| model.cell == primary_cell && model.index == index)
                .map(|(root, _)| root)
        })
        .or_else(|| made?.prop_root(object))
}

/// The target's menu point (`Targeted::menu`, or `model_point` for a door
/// or placeable whose model is drawn) on the screen, for the floating
/// target block (`ui::vm::TargetPoint`): projected through the scene's
/// camera, in shares of the window across and down. A point behind the
/// camera comes out mirrored, as it does in KOTOR 2, and is marked so.
/// While the point cannot be projected, the block keeps the last one, as
/// KOTOR 2's keeps its place.
#[allow(clippy::type_complexity)]
pub(crate) fn project(
    (mut targeted, mut look_turn, mut glow): (
        ResMut<Targeted>,
        ResMut<LookTurn>,
        ResMut<GlowTarget>,
    ),
    cameras: Query<(&GlobalTransform, &Camera), crate::lifecycle_view::SceneCamera>,
    (primary, made, roots, origin): (
        PrimaryScene,
        Option<Res<crate::made::Made>>,
        Option<Res<crate::cast::BodyRoots>>,
        Option<Res<crate::scene::RenderOrigin>>,
    ),
    (models, children, globals): (
        Query<(Entity, &SceneModel), Without<DormantCell>>,
        Query<&Children>,
        Query<&GlobalTransform>,
    ),
    mut ui: ResMut<Ui>,
    (mut facts, dump_due, presented, own, lock, modes): (
        ResMut<DumpFacts>,
        Res<DumpDue>,
        Option<Res<PresentedSnapshot>>,
        Option<Res<OwnSeat>>,
        Option<Res<crate::hud_api::ActionLockState>>,
        Option<Res<crate::combat_modes::ActiveModeCapabilities>>,
    ),
    (mut last, mut arrow_state, actions, mut swap_seen, real, mut fade): (
        Local<Option<ui::vm::TargetPoint>>,
        Local<ArrowState>,
        Option<Res<crate::pad::Actions>>,
        Local<Option<(u32, f32)>>,
        Option<Res<Time<Real>>>,
        Local<ReticleFade>,
    ),
) {
    // The lock's swaps to another enemy, and how long ago the last one was
    // (ms): the Dot style's ring pulses after each (`lock_on::swap_pulse`).
    let swaps = lock.as_deref().map(|lock| lock.swaps);
    let dt_ms = real
        .as_deref()
        .map_or(0.0, |real| real.delta_secs() * 1000.0);
    let since_swap = match (*swap_seen, swaps) {
        (Some((seen, ms)), Some(swaps)) if seen == swaps => ms + dt_ms,
        (Some(_), Some(_)) => 0.0,
        _ => crate::hud_api::LOCK_PULSE_MS,
    };
    *swap_seen = swaps.map(|swaps| (swaps, since_swap));
    // The point the camera swings round as the view turns: the own body's
    // crosshair (the game's space, metres).
    let pivot = presented
        .as_deref()
        .zip(own.as_deref())
        .and_then(|(presented, own)| presented.0.current().body(own.0)?.player)
        .map(|me| Vec3::from_array(sim::combat::mind::crosshair(&me)) * collision::UNIT);
    // A Classic KOTOR HUD mode draws KOTOR's own target ring, hover brackets,
    // and off-screen edge arrow (`LBL_RTWP_TARGET_RETICLE` / `LBL_RTWP_RETICLE`),
    // so suppress the engine's interaction reticle, arrow, and target outline
    // glow to avoid duplicate reticles.
    let kotor_hud = modes
        .as_deref()
        .is_some_and(|m| m.has(sim::hooks::ModeCaps::KOTOR_HUD));
    let on_foes = ui::draw::kjk_option(&ui.vm.settings, ui::draw::ENEMY_RETICLE);
    let on_others = ui::draw::interact_reticle(&ui.vm.settings);
    // The Reticle option "Vanilla Reticle Appearance With Non-enemies".
    // While it is off, such a target has a glow round its outline in the
    // reticle's place (`target_glow`).
    let vanilla_others = ui::draw::vanilla_reticle(&ui.vm.settings);
    let dot_others = ui::draw::interact_dot(&ui.vm.settings);
    let style = ui::draw::enemy_reticle_style(&ui.vm.settings);
    let lock_style = ui::draw::lock_reticle_style(&ui.vm.settings);
    // The enemy locked onto has the reticle, whatever "Interaction reticle
    // on enemies" says, centred on the lock point (`lock_on`).
    let lock_point = lock
        .as_deref()
        .filter(|lock| lock.object.is_some() && lock.object == targeted.object)
        .and_then(|lock| lock.point);
    let Some(target) = ui.vm.target.as_mut() else {
        *last = None;
        *arrow_state = ArrowState::default();
        // With no target, the reticle before still fades out where it last
        // stood.
        ui.vm.reticle_fading = fade.step(None, (None, None), false, dt_ms, |body| {
            reticle_on_screen(body, &cameras, origin.as_deref())
        });
        if glow.0.is_some() {
            glow.0 = None;
        }
        return;
    };
    let drawn = targeted
        .menu_model
        .zip(primary.cell().zip(primary.get()))
        .and_then(|(menu, (primary_cell, scene))| {
            model_point(
                menu,
                scene,
                primary_cell,
                made.as_deref(),
                (&models, &children, &globals),
            )
        });
    // Back in the game's space, for the dumps.
    let origin_ref = origin.as_deref();
    let game = |at: Vec3| crate::scene::to_game_world(at, origin_ref).to_array();
    // The reticle marks what may be used or talked to, while
    // "Interaction reticle on non-enemies" is on (it is unless set off).
    // A foe has one only while "Reticle on enemies" is on. Suppressed while
    // a Classic KOTOR HUD mode renders its own reticles.
    let shown = if kotor_hud {
        false
    } else if target.hostile {
        on_foes || lock_point.is_some()
    } else {
        on_others
    };
    // The reticle is centred on the target's drawn model: a creature's
    // body (`body_middle`), a Hutt's on its middle and a child's on its
    // own, and a door's or placeable's model (`object_middle`), a
    // footlocker's low on the floor. The pick volume, a person's size for
    // every creature and its own size for each object, is kept for a
    // target whose model is not drawn.
    let drawn_body = targeted
        .creature
        .zip(roots.as_deref())
        .zip(primary.get())
        .and_then(|((id, roots), scene)| {
            body_middle(id, roots, scene, (&models, &children, &globals))
        })
        .or_else(|| {
            let (menu, (primary_cell, scene)) =
                targeted.menu_model.zip(primary.cell().zip(primary.get()))?;
            object_middle(
                menu,
                scene,
                primary_cell,
                made.as_deref(),
                (&models, &children, &globals),
            )
        });
    let body = targeted
        .body
        .map(|(middle, width)| (drawn_body.map_or(middle, game), width));
    // An object just stepped to that the camera does not see: the view
    // turns to put it in the middle of the screen, while the player stands
    // still and the object is not an enemy. One it sees ends a turn onto
    // another. A step made while the player moves, or onto an enemy, does
    // not turn the view, even after the player stops; the off-screen arrow
    // points to the object instead.
    let stepped_now = targeted
        .stepped
        .is_some_and(|stepped| targeted.object == Some(stepped.object));
    let moving = actions
        .as_deref()
        .is_some_and(|actions| crate::camera_tune::moving(actions, targeted.walk.is_some()));
    if targeted.look_due
        && stepped_now
        && let Some((middle, _)) = body
    {
        targeted.look_due = false;
        look_turn.0 = (!moving && !target.hostile && !seen_on_screen(middle, &cameras, origin_ref))
            .then(|| camera_turn(middle, pivot, &cameras, origin_ref))
            .flatten()
            .map(Turning::new);
    }
    // A foe's reticle is drawn in the style of "Enemy reticle style", and
    // the one locked onto in that of "Lock-on reticle style" (Dot unless
    // set). The Dot style is centred on the torso, and the lock on its lock
    // point.
    let style = if target.hostile && lock_point.is_some() {
        lock_style
    } else if target.hostile {
        style
    } else if dot_others {
        ui::vm::ReticleStyle::Dot
    } else {
        ui::vm::ReticleStyle::Vanilla
    };
    // The games' own look, or a glow round the target's outline in the
    // reticle's place (`target_glow`): "Vanilla Reticle Appearance With
    // Non-enemies" for a target that is not hostile, and the Glow style of
    // "Enemy reticle style" for a foe.
    let vanilla = if target.hostile {
        style != ui::vm::ReticleStyle::Glow
    } else {
        vanilla_others
    };
    let reticle_body = body.map(|(middle, width)| {
        let dot = (style == ui::vm::ReticleStyle::Dot)
            .then_some(targeted.chest)
            .flatten();
        (lock_point.or(dot).unwrap_or(middle), width)
    });
    target.reticle = targeted
        .object
        .and(reticle_body)
        .filter(|_| shown && vanilla)
        .and_then(|body| reticle_on_screen(body, &cameras, origin_ref))
        .map(|reticle| ui::vm::TargetReticle {
            style,
            pulse: lock_point.map_or(0.0, |_| crate::hud_api::lock_swap_pulse(since_swap)),
            locked: lock_point.is_some(),
            friendly: !target.hostile,
            ..reticle
        });
    // An enemy's Vanilla reticle fades in, and the one before fades out
    // where it last stood, as the target glow does (`ReticleFade`).
    let fades = target.hostile && style == ui::vm::ReticleStyle::Vanilla;
    let fading = fade.step(
        targeted.object,
        (target.reticle.as_mut(), targeted.object.and(reticle_body)),
        fades,
        dt_ms,
        |body| reticle_on_screen(body, &cameras, origin_ref),
    );
    // The off-screen arrow, while the target has a reticle or a glow: for a
    // non-enemy while "Interaction reticle on non-enemies" is on, for an
    // enemy while "Reticle on enemies" is on or it is locked onto.
    let arrow_on = shown;
    let arrow_body = targeted.object.and(body).filter(|_| arrow_on);
    if arrow_state.object != targeted.object {
        *arrow_state = ArrowState {
            object: targeted.object,
            ..ArrowState::default()
        };
    }
    target.arrow = arrow_body
        .and_then(|(middle, _)| offscreen_arrow(middle, &cameras, &mut arrow_state, origin_ref));
    if arrow_body.is_none() {
        arrow_state.shown = false;
    }
    // The glow is drawn round the target's drawn model: a creature's body,
    // or a door's or placeable's model.
    let glow_root = targeted
        .object
        .filter(|_| shown && !vanilla)
        .and_then(|_| {
            let body = targeted
                .creature
                .zip(roots.as_deref())
                .and_then(|(id, roots)| roots.0.get(&id).copied());
            body.or_else(|| {
                let (menu, (primary_cell, scene)) =
                    targeted.menu_model.zip(primary.cell().zip(primary.get()))?;
                object_model(
                    menu,
                    scene,
                    primary_cell,
                    made.as_deref(),
                    (&models, &children),
                )
                .map(|(entity, _)| entity)
            })
        })
        .map(|root| (root, target.hostile));
    if glow.0 != glow_root {
        glow.0 = glow_root;
    }
    if dump_due.0 {
        facts.0.insert(
            "target_point".into(),
            serde_json::json!({
                "model": targeted.menu_model.map(|menu| [menu.object, u32::from(menu.corpse)]),
                "from_model": drawn.map(game),
                "menu": targeted.menu,
                "body": body,
                "from_body": drawn_body.map(game),
                "reticle": target.reticle.map(|reticle| {
                    serde_json::json!({ "at": reticle.at, "tall": reticle.tall, "faded": reticle.faded })
                }),
                "arrow": target.arrow.map(|arrow| arrow.toward),
                "fading": fading.map(|reticle| reticle.faded),
                "off_by": arrow_state.off_by,
                "hostile": target.hostile,
                "glow": glow.0.map(|(_, hostile)| if hostile { "enemy" } else { "other" }),
                "locked": lock_point.is_some(),
                "pulse": target.reticle.map(|reticle| reticle.pulse),
                "look_turn": look_turn.0.map(|turning| serde_json::json!({
                    "total": [turning.total.x, turning.total.y],
                    "span_ms": turning.span_ms,
                    "done_ms": turning.done_ms,
                })),
                "snap_after_ms": look_turn.1,
                "moving": moving,
            }),
        );
    }
    let projected = on_screen(&targeted, drawn, &cameras, origin_ref);
    if projected.is_some() {
        *last = projected;
    }
    target.point = *last;
    ui.vm.reticle_fading = fading;
}

/// The head's node, which a creature's reticle is centred on
/// (`body_middle`), as the original games place it, by the names the games'
/// models give it: the people's (`head_g`, Carth, Calo Nord) and the Hutt's
/// (`head`, Zax). A body whose head is a model of its own, hung on its
/// `headhook` (the Republic soldier's, Trask), has neither, and takes the
/// middle of the head model hung there (`hung_middle`), else the hook.
const HEAD_NODES: &[&str] = &["head_g", "head", "headhook"];

/// The node a model's reticle is centred on in `HEAD_NODES`' place, for a
/// model whose head node is not where its head is drawn: the two-headed
/// alien's (`c_twohead`, Ja'Gatcha on Taris): its `head_g` is in the hunched
/// body below, and the head that shows on top, with the mouth, is
/// `headsml_g`.
const MODEL_HEAD_NODES: &[(&str, &str)] = &[("c_twohead", "headsml_g")];

/// How far up the box round a hung head the reticle is centred, as a share
/// of the box's height from its bottom. A KOTOR head model takes in the
/// neck below the head, so the box's own middle lies low, at the jaw: the
/// head that shows is centred higher.
const HUNG_HEAD_UP: f32 = 0.65;

/// How far above a head node that stands at the neck the head that shows is
/// centred (metres, straight up), by the node's name: the people's
/// (`head_g`) and the two-headed alien's small head (`headsml_g`), which is
/// smaller. Any other is taken as it is.
const HEAD_NODE_LIFTS: &[(&str, f32)] = &[("head_g", 0.07), ("headsml_g", 0.035)];

/// The middle of the head that shows on the first model hung on `node`, as
/// it rests, where it stands now: the head on a body's `headhook`. It is
/// the middle of the box round the model across, and `HUNG_HEAD_UP` of the
/// way up it.
#[allow(clippy::type_complexity)]
fn hung_middle(
    node: Entity,
    scene: &crate::viewer::LoadedScene,
    (models, children, globals): (
        &Query<(Entity, &SceneModel), Without<DormantCell>>,
        &Query<&Children>,
        &Query<&GlobalTransform>,
    ),
) -> Option<Vec3> {
    crate::first_person::hung(node, children, models)
        .into_iter()
        .find_map(|(entity, index)| {
            let bounds = scene.models.get(index)?.ir.rest_bounds()?;
            let (low, high) = (
                Vec3::from_slice(&bounds[..3]),
                Vec3::from_slice(&bounds[3..]),
            );
            let mut middle = (low + high) / 2.0;
            middle.z = low.z + (high.z - low.z) * HUNG_HEAD_UP;
            Some(globals.get(entity).ok()?.transform_point(middle))
        })
}

/// Where creature `id`'s reticle is centred (Bevy's space): its head node
/// as it is posed now (`HEAD_NODES`), or, for a model with none (a droid,
/// a beast), the middle of the box around its meshes as they rest, where
/// the model stands now. `None` while the body is not drawn.
#[allow(clippy::type_complexity)]
fn body_middle(
    id: sim::SimId,
    roots: &crate::cast::BodyRoots,
    scene: &crate::viewer::LoadedScene,
    (models, children, globals): (
        &Query<(Entity, &SceneModel), Without<DormantCell>>,
        &Query<&Children>,
        &Query<&GlobalTransform>,
    ),
) -> Option<Vec3> {
    let root = *roots.0.get(&id)?;
    let (entity, model) = std::iter::once(root)
        .chain(children.iter_descendants(root))
        .find_map(|entity| models.get(entity).ok())?;
    let ir = &scene.models.get(model.index)?.ir;
    // The head node, as it is posed now (`HEAD_NODES`, or the model's own,
    // `MODEL_HEAD_NODES`).
    let own = MODEL_HEAD_NODES
        .iter()
        .find(|(name, _)| {
            ir.nodes
                .first()
                .is_some_and(|root| root.name.eq_ignore_ascii_case(name))
        })
        .and_then(|(_, node)| ir.node_index(node));
    let head = own.or_else(|| HEAD_NODES.iter().find_map(|node| ir.node_index(node)));
    if let Some(index) = head {
        let node = *model.nodes.get(index)?;
        if let Some(middle) = hung_middle(node, scene, (models, children, globals)) {
            return Some(middle);
        }
        // The people's head node (`head_g`), and the two-headed alien's small
        // head (`headsml_g`), stand at the neck, where the head turns: the head that shows is centred above it (`HEAD_NODE_LIFTS`).
        // The Hutt's `head` already stands in its face, and a bare hook is
        // where the head hangs: both are taken as they are.
        let lift = ir.nodes.get(index).map_or(0.0, |node| {
            HEAD_NODE_LIFTS
                .iter()
                .find(|(name, _)| node.name.eq_ignore_ascii_case(name))
                .map_or(0.0, |(_, lift)| *lift)
        });
        let at = globals.get(node).ok()?.translation();
        return Some(at + Vec3::Y * lift);
    }
    let bounds = ir.rest_bounds()?;
    let middle = (Vec3::from_slice(&bounds[..3]) + Vec3::from_slice(&bounds[3..])) / 2.0;
    Some(globals.get(entity).ok()?.transform_point(middle))
}

/// Whether the scene's camera sees `middle` (the game's space, metres) on
/// the screen: in front of it and inside `SEEN_SHARE` of the way to the
/// window's edges.
fn seen_on_screen(
    middle: [f32; 3],
    cameras: &Query<(&GlobalTransform, &Camera), crate::lifecycle_view::SceneCamera>,
    origin: Option<&crate::scene::RenderOrigin>,
) -> bool {
    let Ok((place, camera)) = cameras.single() else {
        return true;
    };
    let at = crate::scene::to_bevy_world(Vec3::from_array(middle), origin);
    if place.affine().inverse().transform_point3(at).z > 0.0 {
        return false;
    }
    camera
        .world_to_ndc(place, at)
        .is_some_and(|ndc| ndc.x.abs() <= SEEN_SHARE && ndc.y.abs() <= SEEN_SHARE)
}

/// How far out from the middle of the screen (a share of the way to each
/// edge) an object stepped to counts as seen, with no turn onto it
/// (`seen_on_screen`): one at the very edge is turned onto too.
const SEEN_SHARE: f32 = 0.8;

/// How far past the edge of the screen the target must be before the
/// off-screen arrow appears (degrees, `offscreen_arrow`). The arrow goes
/// away again only once the target is back on the screen. A camera moved
/// back and forth across the edge therefore does not make the arrow flicker.
const ARROW_BUFFER_DEGREES: f32 = 2.0;

/// How long the target's glow (`target_glow`) takes to fade in, and to fade
/// out (seconds).
pub const GLOW_FADE_SECONDS: f32 = 0.25;

/// What the glow is drawn round this frame, which `project` works out: the
/// entity whose descendants are the target's meshes, and whether the target
/// is hostile. `None` while the target has no glow: there is no target, its
/// reticle is off, or the reticle keeps the games' look. The target glow
/// (`target_glow`) draws it.
#[derive(Resource, Default, Clone, Copy, PartialEq)]
pub struct GlowTarget(pub Option<(Entity, bool)>);

/// How long an enemy's Vanilla reticle takes to fade in, and the reticle of
/// the target before to fade out (ms), as the target glow does
/// (`GLOW_FADE_SECONDS`).
const RETICLE_FADE_MS: f32 = GLOW_FADE_SECONDS * 1000.0;

/// A point of the world a reticle is centred on and its width (the game's
/// space, metres), as `reticle_on_screen` takes it.
type ReticleBody = ([f32; 3], f32);

/// The fade of an enemy's Vanilla reticle: the object it is on, how far it
/// has faded in (0 to 1), the reticle as last drawn with the point of the
/// world it was on, and the reticle of the target before fading out on that
/// point, with how much of it is left.
#[derive(Default)]
pub struct ReticleFade {
    object: Option<u32>,
    shown: f32,
    last: Option<(ui::vm::TargetReticle, ReticleBody)>,
    out: Option<(ui::vm::TargetReticle, ReticleBody, f32)>,
}

impl ReticleFade {
    /// Moves the fades on by `dt_ms`, for the target `object` and its
    /// reticle this frame (`reticle`, which it marks as faded, on the point
    /// of the world `body`), which fades while `fades` (an enemy's Vanilla
    /// reticle). A new target hands the reticle before to the fade out.
    /// Returns the reticle fading out, if any (`ViewModel::reticle_fading`),
    /// placed by `project` on the point it was on, so it stays on the enemy
    /// before as the camera turns.
    fn step(
        &mut self,
        object: Option<u32>,
        (reticle, body): (Option<&mut ui::vm::TargetReticle>, Option<ReticleBody>),
        fades: bool,
        dt_ms: f32,
        project: impl Fn(ReticleBody) -> Option<ui::vm::TargetReticle>,
    ) -> Option<ui::vm::TargetReticle> {
        let step = dt_ms / RETICLE_FADE_MS;
        if self.object != object {
            if let Some((last, body)) = self.last.take().filter(|_| self.shown > 0.0) {
                self.out = Some((last, body, self.shown));
            }
            self.object = object;
            self.shown = 0.0;
        }
        match reticle {
            Some(reticle) if fades => {
                self.shown = (self.shown + step).min(1.0);
                reticle.faded = 1.0 - self.shown;
                self.last = body.map(|body| (*reticle, body));
            }
            // A reticle that does not fade shows at once, and leaves none
            // to fade out.
            Some(_) => {
                self.shown = 1.0;
                self.last = None;
            }
            None => {}
        }
        if let Some((_, _, left)) = self.out.as_mut() {
            *left -= step;
        }
        self.out = self.out.filter(|(_, _, left)| *left > 0.0);
        let (reticle, body, left) = self.out?;
        let placed = project(body)?;
        Some(ui::vm::TargetReticle {
            at: placed.at,
            tall: placed.tall,
            faded: 1.0 - left,
            ..reticle
        })
    }
}

/// What the off-screen arrow kept from the frame before (`offscreen_arrow`).
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct ArrowState {
    /// The target the rest is about. A new target starts afresh.
    object: Option<u32>,
    /// The arrow showed.
    shown: bool,
    /// The side of the screen it showed on: -1 the left, 1 the right, 0 not
    /// yet chosen.
    side: f32,
    /// How far past the nearest edge of the screen the target was (degrees,
    /// below 0 inside the screen), for the dumps.
    off_by: Option<f32>,
}

/// The off-screen arrow for a target whose middle is `middle` (the game's
/// space, metres), as the scene's camera sees it now (`ui::vm::TargetArrow`).
/// The arrow appears once the middle is more than `ARROW_BUFFER_DEGREES`
/// past an edge of the screen, and goes away once it is back on the screen
/// (`state.shown`). It points from the middle of the screen toward the
/// target, measured in the screen's pixels. A target behind the camera
/// points to the side it is on. One straight behind keeps the side the arrow
/// was on, so that the arrow does not jump from one side to the other.
fn offscreen_arrow(
    middle: [f32; 3],
    cameras: &Query<(&GlobalTransform, &Camera), crate::lifecycle_view::SceneCamera>,
    state: &mut ArrowState,
    origin: Option<&crate::scene::RenderOrigin>,
) -> Option<ui::vm::TargetArrow> {
    let (place, camera) = cameras.single().ok()?;
    let at = crate::scene::to_bevy_world(Vec3::from_array(middle), origin);
    // In the camera's own frame, which looks down -z.
    let local = place.affine().inverse().transform_point3(at);
    let depth = -local.z;
    let lens = camera.clip_from_view();
    let (across, up) = (lens.x_axis.x, lens.y_axis.y);
    if across <= 0.0 || up <= 0.0 {
        return None;
    }
    // Degrees past the left or right edge, and past the top or bottom.
    let past = |side: f32, scale: f32| {
        side.abs().atan2(depth).to_degrees() - (1.0 / scale).atan().to_degrees()
    };
    let off_by = past(local.x, across).max(past(local.y, up));
    state.off_by = Some(off_by);
    state.shown = if state.shown {
        off_by > 0.0
    } else {
        off_by > ARROW_BUFFER_DEGREES
    };
    if !state.shown {
        return None;
    }
    let size = camera.logical_viewport_size().unwrap_or(Vec2::ONE);
    let mut toward = Vec2::new(
        local.x * across * size.x / 2.0,
        -local.y * up * size.y / 2.0,
    );
    // Straight behind, within the buffer of the line through the camera:
    // the side the arrow was on.
    let behind_middle =
        depth <= 0.0 && local.x.abs().atan2(-depth).to_degrees() < ARROW_BUFFER_DEGREES;
    if behind_middle && state.side != 0.0 {
        toward.x = state.side * toward.x.abs().max(1e-3 * toward.length().max(1.0));
    }
    let toward = toward.normalize_or(Vec2::X);
    state.side = if toward.x < 0.0 { -1.0 } else { 1.0 };
    Some(ui::vm::TargetArrow {
        toward: toward.to_array(),
    })
}

/// The middle of the target's pick volume on the screen as the scene's
/// camera sees it now, and how high the volume's width looks there
/// (`Targeted::body`), for the reticle round the target. The width is
/// measured along the camera's up, so it shrinks with distance alone and
/// not with the angle the target is seen at. None while the middle is
/// behind the camera, or there is no scene camera.
fn reticle_on_screen(
    (middle, width): ([f32; 3], f32),
    cameras: &Query<(&GlobalTransform, &Camera), crate::lifecycle_view::SceneCamera>,
    origin: Option<&crate::scene::RenderOrigin>,
) -> Option<ui::vm::TargetReticle> {
    let (place, camera) = cameras.single().ok()?;
    let at = crate::scene::to_bevy_world(Vec3::from_array(middle), origin);
    if place.affine().inverse().transform_point3(at).z > 0.0 {
        return None;
    }
    let ndc = camera.world_to_ndc(place, at)?;
    let top = camera.world_to_ndc(place, at + place.up() * width)?;
    Some(ui::vm::TargetReticle {
        at: [(ndc.x + 1.0) / 2.0, (1.0 - ndc.y) / 2.0],
        tall: (top.y - ndc.y).abs() / 2.0,
        ..ui::vm::TargetReticle::default()
    })
}

/// The target's menu point on the screen as the scene's camera sees it now
/// (`project`). `drawn` is the point over the target's own model
/// (`model_point`), which is used in the menu point's place when there is
/// one. None while there is no menu point, no scene camera, or the camera
/// cannot project the point.
fn on_screen(
    targeted: &Targeted,
    drawn: Option<Vec3>,
    cameras: &Query<(&GlobalTransform, &Camera), crate::lifecycle_view::SceneCamera>,
    origin: Option<&crate::scene::RenderOrigin>,
) -> Option<ui::vm::TargetPoint> {
    let menu = targeted.menu?;
    let (place, camera) = cameras.single().ok()?;
    let at = drawn.unwrap_or_else(|| crate::scene::to_bevy_world(Vec3::from_array(menu), origin));
    let ndc = camera.world_to_ndc(place, at)?;
    let seen = place.affine().inverse().transform_point3(at);
    Some(ui::vm::TargetPoint {
        at: [(ndc.x + 1.0) / 2.0, (1.0 - ndc.y) / 2.0],
        behind: seen.z > 0.0,
    })
}

/// What `float_check` has measured since the run began.
#[derive(Default)]
struct FloatCheck {
    /// The frames in which a floating target block was drawn.
    frames: u32,
    /// Those of them in which the target moved on the screen since the
    /// frame before, as it does while the camera turns.
    moved: u32,
    /// The furthest the block's point stood from where the frame's camera
    /// saw the target, in shares of the window.
    worst: f32,
    /// The furthest the point of the frame before stood from where the
    /// frame's camera saw the target. A block placed before the camera
    /// moved would be that far off.
    lag_worst: f32,
    /// The frames whose meshes were not made from the frame's layers.
    stale: u32,
    /// Where the camera saw the target in the frame before.
    before: Option<[f32; 2]>,
}

/// A headless run's check that the floating target block is drawn where
/// the frame's camera sees its target. It runs at the end of each frame,
/// after everything that moves the camera. It projects the target's menu
/// point again with the camera as the frame renders it, and compares that
/// with the point the block in the frame's layers was placed with
/// (`Ui::block_point`). It also checks that the frame's meshes were made
/// from those layers (`Drawn::shows`). A dump has what it measured since the
/// run began under `float_check`.
#[allow(clippy::type_complexity)]
fn float_check(
    targeted: Res<Targeted>,
    cameras: Query<(&GlobalTransform, &Camera), crate::lifecycle_view::SceneCamera>,
    (primary, made): (PrimaryScene, Option<Res<crate::made::Made>>),
    (models, children, globals): (
        Query<(Entity, &SceneModel), Without<DormantCell>>,
        Query<&Children>,
        Query<&GlobalTransform>,
    ),
    (ui, drawn, origin): (
        Res<Ui>,
        Res<crate::ui_view::Drawn>,
        Option<Res<crate::scene::RenderOrigin>>,
    ),
    mut facts: ResMut<DumpFacts>,
    mut check: Local<FloatCheck>,
) {
    let placed = ui.block_point();
    let over = targeted
        .menu_model
        .zip(primary.cell().zip(primary.get()))
        .and_then(|(menu, (primary_cell, scene))| {
            model_point(
                menu,
                scene,
                primary_cell,
                made.as_deref(),
                (&models, &children, &globals),
            )
        });
    let seen = placed.and_then(|_| on_screen(&targeted, over, &cameras, origin.as_deref()));
    let apart = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
    if let (Some(placed), Some(seen)) = (placed, seen) {
        check.frames += 1;
        check.worst = check.worst.max(apart(placed.at, seen.at));
        if let Some(before) = check.before {
            let lag = apart(before, seen.at);
            check.lag_worst = check.lag_worst.max(lag);
            check.moved += u32::from(lag > 1e-4);
        }
        if !drawn.shows(&ui) {
            check.stale += 1;
        }
    }
    check.before = seen.map(|seen| seen.at);
    if facts.wanted() {
        facts.0.insert(
            "float_check".into(),
            serde_json::json!({
                "frames": check.frames,
                "moved_frames": check.moved,
                "worst": check.worst,
                "lag_worst": check.lag_worst,
                "stale_frames": check.stale,
                "block_point": placed.map(|placed| placed.at),
                "camera_point": seen.map(|seen| seen.at),
                "block_placed": ui.block_placed(),
            }),
        );
    }
}

/// A creature's vitality at `now`, whole points over its most as effects
/// and worn items leave it.
fn vitality(
    entity: &sim::EntityState,
    facts: Option<&sim::module::ObjectData>,
    now: u64,
) -> Option<(i32, i32)> {
    let sheet = entity.sheet.or(facts.and_then(|facts| facts.sheet))?;
    let fighter = entity.fighter?;
    let most = sim::combat::effects::sheet_now(sheet, &fighter, now).max_hp;
    Some((fighter.whole_hp(), i32::from(most)))
}

/// How far along the revive of `body` is, if one is under way.
fn revive_done(body: &sim::EntityState, now_ms: u64) -> Option<f32> {
    let revive = body.fighter?.fallen?.revive?;
    Some(revive.done(now_ms))
}

/// The downed player's own block: its reviver's name and how far along
/// the revive is (I30 P11).
fn revived(
    snapshot: &sim::Snapshot,
    seat: sim::Seat,
    instances: &sim::Instances,
) -> Option<TargetView> {
    let me = snapshot.body(seat)?;
    let revive = me.fighter?.fallen?.revive?;
    let by = snapshot.get(revive.by)?;
    Some(TargetView {
        name: shown_name(&name_of(by, instances), Fill::party(snapshot)),
        progress: Some(revive.done(snapshot.time_ms)),
        ..TargetView::default()
    })
}

/// The command the player's tick takes (`sim::target::steer`): `base`
/// (the keys', the script's), or a walk's or a revive's hold in its place;
/// `look` turns with it so the view stays where it ends.
pub(crate) fn steer(
    autopilot: Option<&mut Autopilot>,
    base: sim::Command,
    look: &mut crate::sim_host::Look,
) -> sim::Command {
    let Some(pilot) = autopilot else {
        return base;
    };
    let (command, cancelled) = sim::target::steer(pilot.command, base, pilot.breaks);
    if cancelled {
        pilot.cancelled = true;
        pilot.command = None;
    } else if pilot.command.is_some() {
        look.pitch = sim::math::short_to_degrees(command.angles[0]);
        look.yaw = sim::math::short_to_degrees(command.angles[1]);
    }
    command
}

/// Whether KOTOR lists `choice` among the target actions of a non-hostile
/// object of `kind`, which the Classic mode's block shows as columns.
/// A creature lists none, so talking to it stays its default action. A
/// door or a placeable lists Bash, Security and TSL's mine on a lock. kjk
/// offers these only while the object is locked, and KOTOR lists them only
/// then. A trigger lists all of its choices.
fn classic_menu(kind: ObjectKind, choice: Choice) -> bool {
    match kind {
        // KOTOR has no creature that carries a character.
        ObjectKind::Creature => matches!(choice, Choice::Ride { .. }),
        ObjectKind::Door | ObjectKind::Placeable => {
            matches!(
                choice,
                Choice::Bash | Choice::Unlock { .. } | Choice::Mine { .. }
            )
        }
        _ => true,
    }
}

/// The Classic mode's selected target and what its selection rules
/// remember between frames (`session::view_rig::classic_select`).
#[derive(Resource, Default)]
pub struct ClassicSelection {
    /// The selected object's sim id, as `target` left it last frame. When
    /// `combat_modes::ClassicTarget` differs from it, Q or E changed the
    /// selection.
    chosen: Option<u32>,
    memory: session::view_rig::SelectionMemory,
}

/// Schedules `drawn_targets`. It runs only while a view mod is mounted or
/// the Classic mode is active, because only those consumers read `DrawnTargets`.
fn add_drawn_targets(app: &mut App) {
    app.init_resource::<DrawnTargets>().add_systems(
        PostUpdate,
        drawn_targets
            .run_if(view_mod_mounted)
            .after(bevy::transform::TransformSystems::Propagate),
    );
}

/// Whether any view mod is mounted (`view_mods::ViewModRuntime`) or an active
/// mode provides KOTOR's HUD (`ModeCaps::KOTOR_HUD`).
fn view_mod_mounted(
    runtime: Option<Res<crate::view_mods::ViewModRuntime>>,
    caps: Option<Res<crate::combat_modes::ActiveModeCapabilities>>,
) -> bool {
    runtime.is_some_and(|runtime| !runtime.is_empty())
        || caps.is_some_and(|caps| caps.has(sim::hooks::ModeCaps::KOTOR_HUD))
}

/// The game measures the drawn models' reticle points only while a view mod is
/// mounted or the Classic mode is active to read them.
///
/// With neither active, a frame leaves `DrawnTargets` as it was. Once Classic
/// mode turns on, the measuring system runs and clears stale offsets on a frame
/// with no presented snapshot.
#[cfg(feature = "probes")]
pub fn drawn_targets_probes() -> sim::probe::Checks {
    let mut app = App::new();
    app.insert_resource(Ui::new(
        ui::screen::Stack::new(ui::screens::open),
        None,
        ui::vm::ViewModel::default(),
        true,
    ));
    add_drawn_targets(&mut app);
    let kept = DrawnTargets {
        offsets: [(1, [0.0, 0.0, 1.0])].into(),
        ..DrawnTargets::default()
    };
    app.insert_resource(kept.clone());
    app.world_mut().run_schedule(PostUpdate);
    let after_idle = app.world().resource::<DrawnTargets>().clone();

    let mut mode_ids = crate::combat_modes::CombatModeIds::default();
    mode_ids.0.insert(0, "test.kotor.hud".to_string());
    let spec = sim::hooks::SimModeSpec {
        mod_index: 0,
        caps: sim::hooks::ModeCaps::COMBAT_ACTION | sim::hooks::ModeCaps::KOTOR_HUD,
        ground_nav: true,
        switchable: true,
    };
    app.insert_resource(crate::combat_modes::ActiveModeCapabilities::of(
        &[spec],
        &[0],
        &mode_ids,
    ));
    app.world_mut().run_schedule(PostUpdate);
    let after_classic = app.world().resource::<DrawnTargets>().clone();
    vec![
        (
            "the reticle points are not measured while no view mod or Classic mode is active",
            sim::probe::check(
                after_idle == kept,
                format!("after one frame {after_idle:?}"),
            ),
        ),
        (
            "the reticle points are measured while the Classic mode is active",
            sim::probe::check(
                after_classic == DrawnTargets::default(),
                format!("after Classic frame {after_classic:?}"),
            ),
        ),
    ]
}

/// System set containing the target-view update system in `PostUpdate`.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct TargetViewUpdated;

/// System set containing the target-view screen-projection system in `PostUpdate`.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct TargetViewProjected;

/// One non-combat engine action (Security or Lock Mine) forwarded to the
/// Classic target menu for a bashable door or placeable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClassicTargetChoice {
    pub icon: String,
    pub label: Vec<u8>,
    pub menu_idx: usize,
}

/// Per-frame target state published by `target_view` for the Classic HUD crate.
#[derive(Clone, Debug, Default)]
pub enum ClassicTargetKind {
    /// No active standing actor or no selected target this frame.
    #[default]
    Inactive,
    /// A target is selected, but it does not use the Classic 3-column menu.
    Cleared,
    /// A hostile creature is targeted while the Classic HUD is active.
    HostileCreature {
        me_id: sim::SimId,
        target_id: u32,
        sheet: Option<sim::combat::Sheet>,
    },
    /// A bashable door or attackable placeable is targeted while the Classic HUD is active.
    BashableObject {
        target_id: u32,
        sheet: Option<sim::combat::Sheet>,
        primary_label: Vec<u8>,
        extra_cols: [Vec<ClassicTargetChoice>; 2],
        hostile: bool,
    },
}

/// Resource written by `target_view::target` and consumed by `game_rtwp_hud`.
#[derive(Resource, Clone, Debug, Default)]
pub struct ClassicTargetContext(pub ClassicTargetKind);

pub struct TargetViewPlugin;

impl Plugin for TargetViewPlugin {
    fn build(&self, app: &mut App) {
        add_target(app);
        add_drawn_targets(app);
        app.add_systems(
            PostUpdate,
            project
                .in_set(TargetViewProjected)
                .after(TargetViewUpdated)
                .after(bevy::transform::TransformSystems::Propagate)
                .before(crate::ui_view::Floated),
        )
        .add_systems(
            Last,
            float_check.run_if(|headless: Option<Res<crate::scene::Headless>>| {
                headless.is_some_and(|headless| headless.0)
            }),
        )
        .add_systems(PostUpdate, transition.after(crate::play_view::Drawn));
    }
}

/// Adds the system that finds the target and does what the player chose to do with it.
fn add_target(app: &mut App) {
    app.init_resource::<Targeted>()
        .init_resource::<Autopilot>()
        .init_resource::<Acted>()
        .init_resource::<Pinned>()
        .init_resource::<LookTurn>()
        .init_resource::<ClassicSelection>()
        .init_resource::<ClassicTargetContext>()
        // Photo mode takes the wheel that cycles the targets.
        .add_systems(
            PostUpdate,
            target
                .in_set(TargetViewUpdated)
                .run_if(crate::photo_mode::off)
                .after(crate::play_view::Drawn),
        );
}

/// The same for a check without a scene. The mouse pointer is free, as in KOTOR's combat mode, so
/// the game selects a target by itself.
#[cfg(feature = "probes")]
pub fn add_target_alone(app: &mut App) {
    add_target(app);
    let look = sim::target::Look {
        from: [0.0, 0.0, 1.7],
        forward: [1.0, 0.0, 0.0],
    };
    let screens = ui::screen::Stack::new(ui::screens::open);
    let view = ui::vm::ViewModel::default();
    app.insert_resource(Aim(Some(look), crate::play_view::Hands::default()))
        .insert_resource(Ui::new(screens, None, view, true))
        .insert_resource(crate::view_mods::ModCursor {
            mode: Some(mod_abi::view::cursor_mode::FREE),
            ..Default::default()
        })
        .insert_resource(DumpDue(false))
        .init_resource::<DumpFacts>()
        .init_resource::<Told>()
        .init_resource::<Outgoing>()
        .init_resource::<crate::sim_host::PresentedDoors>()
        .init_resource::<Time<Real>>()
        .add_message::<MouseWheel>()
        .add_message::<crate::pad::Rumble>();
}

/// What the target block shows of a target: its kind, name, vitality and
/// choices.
type Shown = (ObjectKind, String, Option<(i32, i32)>, Vec<Choice>, bool);

#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn target(
    presented: Option<Res<PresentedSnapshot>>,
    (own, swap, aim, fire, own_view): (
        Option<Res<OwnSeat>>,
        Option<Res<SceneSwap>>,
        Res<Aim>,
        Option<Res<crate::shots::OwnFire>>,
        Option<Res<crate::sim_host::OwnView>>,
    ),
    sights: crate::doorway_walls::Sights,
    mut ui: ResMut<Ui>,
    (mut wheel, actions, picking, power_wheel, pad_map, keymap): (
        MessageReader<MouseWheel>,
        Option<Res<crate::pad::Actions>>,
        Option<Res<crate::hud_api::ActionPickState>>,
        Option<Res<crate::hud_api::ActionWheelState>>,
        Option<Res<crate::pad::PadMap>>,
        Option<Res<crate::settings::KeyMap>>,
    ),
    (mut autopilot, mut acted, mut outgoing, mut told): (
        ResMut<Autopilot>,
        ResMut<Acted>,
        ResMut<Outgoing>,
        ResMut<Told>,
    ),
    time: Res<Time<Real>>,
    mut targeted: ResMut<Targeted>,
    (mut facts, dump_due, pinned, doors, look_turn, lock, eyes): (
        ResMut<DumpFacts>,
        Res<DumpDue>,
        Res<Pinned>,
        Res<crate::sim_host::PresentedDoors>,
        Res<LookTurn>,
        Option<Res<crate::hud_api::ActionLockState>>,
        Option<Res<crate::first_person::Eyes>>,
    ),
    (mut made, mut shakes): (
        Local<sim::walk::MadeWalls>,
        MessageWriter<crate::pad::Rumble>,
    ),
    (
        mod_cursor,
        modes,
        active_rules,
        mut classic_target,
        mut classic_ctx,
        native_kotor_hud,
        mut heard,
        mut selection,
        vehicle,
    ): (
        Option<Res<crate::view_mods::ModCursor>>,
        Option<Res<crate::combat_modes::ActiveModeCapabilities>>,
        Option<Res<crate::profile::ActiveRules>>,
        Option<ResMut<crate::combat_modes::ClassicTarget>>,
        ResMut<ClassicTargetContext>,
        Option<Res<crate::hud_api::NativeKotorHudRegistered>>,
        Option<ResMut<crate::ui_sounds::Heard>>,
        ResMut<ClassicSelection>,
        Option<Res<crate::vehicle_use::VehicleUse>>,
    ),
) {
    // A view mod's free cursor, or an active mode that provides a free
    // pointer (`cursor.free`), hides the crosshair and the blaster's
    // reticle. While an active mode provides KOTOR's camera rig
    // (`camera.kotor_rig`), the mouse wheel zooms the rig and does not
    // cycle the targets. With a view mod's free cursor
    // (`view_cursor_active`), the target is the object the player selected
    // by a click, by Q and E, or by KOTOR's passive selection
    // (`session::view_rig::classic_select`), instead of the object under
    // Jedi Academy's crosshair.
    let provided = |caps| modes.as_deref().is_some_and(|modes| modes.has(caps));
    let free_cursor = provided(sim::hooks::ModeCaps::FREE_CURSOR);
    let kotor_rig = provided(sim::hooks::ModeCaps::KOTOR_RIG);
    let kotor_controls = provided(sim::hooks::ModeCaps::KOTOR_CONTROLS);
    let kotor_hud = provided(sim::hooks::ModeCaps::KOTOR_HUD);
    let mod_cursor_mode = mod_cursor.as_deref().and_then(|cursor| cursor.mode);
    let view_cursor_active =
        mod_cursor_mode.is_some_and(|mode| mode != mod_abi::view::cursor_mode::LOCKED);
    let crosshair_hidden = session::view_rig::crosshair_hidden(mod_cursor_mode, free_cursor);
    let cursor_pick = mod_cursor.as_deref().and_then(|c| c.pick);
    let world_click = mod_cursor.as_deref().is_some_and(|c| c.world_click);
    // Locked on, the target is the enemy locked onto (`lock_on`), and the
    // step keys step from enemy to enemy there, not through the target's
    // interactions.
    let locked = lock.as_deref().and_then(|lock| lock.object);
    // Swap to previous and next interaction (the comma and the period, the
    // D-pad's left and right by default) turn it as the mouse wheel does.
    let cycled = actions.as_ref().map_or(0, |actions| {
        use crate::settings::Action;
        i8::from(actions.pressed(Action::NextInteraction))
            - i8::from(actions.pressed(Action::PreviousInteraction))
    });
    // Only these keys step to another object. The mouse wheel moves through
    // the target's own interactions alone, because a wheel turned by
    // accident changed the target (owner, 2026-12-21).
    let keyed = cycled != 0;
    let turned: f32 = wheel.read().map(|event| event.y).sum::<f32>() - f32::from(cycled);
    // An item key held has the wheel (`pick_view`), the camera's orbit held
    // zooms with it (`camera_tune`), and the power wheel open steps with it
    // (`wheel_view`).
    let orbiting = actions.as_ref().is_some_and(|actions| {
        actions.held(crate::settings::Action::Orbit)
            || actions.held(crate::settings::Action::FreeLook)
    });
    let taken = picking.is_some_and(|picking| picking.holding)
        || power_wheel.is_some_and(|power_wheel| power_wheel.open);
    let turned = if orbiting || taken || locked.is_some() || kotor_rig {
        0.0
    } else {
        turned
    };
    // With KOTOR's controls the use key gets the character into the vehicle that the screen offers,
    // and leaves the target alone. The screen offers none while the target takes the use key.
    let boards = kotor_controls && vehicle.as_deref().is_some_and(|vehicle| vehicle.offers);
    let pressed = std::mem::take(&mut acted.0)
        || actions
            .as_ref()
            .is_some_and(|actions| !boards && actions.pressed(crate::settings::Action::Use));
    targeted.takes_use_key = false;
    if std::mem::take(&mut autopilot.cancelled) {
        targeted.stop();
    }
    autopilot.command = None;
    // A status summary waiting for its OK covers the view as a screen does.
    let summary = ui.vm.summaries.iter().any(|view| view.ok.is_some());
    // A character in a vehicle uses nothing outside of it. The use key leaves
    // the seat (`vehicle_use`).
    let rides = vehicle.is_some_and(|vehicle| vehicle.seated.is_some());
    let looking = aim.0.filter(|_| !ui.stack.is_open() && !summary && !rides);
    // The Reticle page says whether the crosshair shows for what the
    // character uses (`play_view::Hands`): with the weapons away, a melee
    // weapon, a blaster, a Force power under way or a grenade.
    let hands = aim.1;
    // In first person, with "First Person Reticle" on (the default), the
    // crosshair shows whatever is in hand. Locked on or with a free cursor,
    // the crosshair and the blaster's reticle are hidden, whatever the
    // Reticle page says. The interaction reticle on the enemy stays.
    let first_person = eyes.is_some_and(|eyes| eyes.0.is_some())
        && ui::draw::reticle_first_person(&ui.vm.settings);
    let reticle = (first_person || ui::draw::reticle_on(&ui.vm.settings, hands.setting()))
        && locked.is_none()
        && !crosshair_hidden;
    ui.vm.crosshair = looking.is_some() && !crosshair_hidden;
    ui.vm.dot_hidden = !reticle;
    // With a blaster in hand the crosshair is its reticle, eased by
    // `game_action_hud::reticle_view`, and hidden with the dot.
    ui.vm.reticle = looking
        .filter(|_| reticle)
        .and(fire.as_ref().and_then(|fire| fire.reticle));
    ui.vm.melee_out = looking.is_some()
        && !crosshair_hidden
        && hands == crate::play_view::Hands::Melee
        && !reticle;
    if dump_due.0 {
        // Whether the camera looks for something to use, whether the HUD
        // draws its crosshair dot or a blaster's reticle, and what the
        // character uses (`play_view::Aim`).
        facts.0.insert(
            "crosshair".into(),
            serde_json::json!({
                "looks": looking.is_some(),
                "dot": ui::hud_layer::dot_shown(&ui.vm),
                "blaster": ui.vm.reticle.is_some(),
                "hands": format!("{hands:?}"),
            }),
        );
    }
    // The seat's body while it stands (`Snapshot::standing`: its avatar, or
    // the companion it drives, I31).
    let me = presented
        .as_ref()
        .zip(own.as_ref())
        .and_then(|(presented, own)| presented.0.current().standing(own.0))
        .and_then(|entity| Some((entity, entity.player?)));
    let (Some(presented), Some(swap), Some(look), Some((me, ps))) =
        (&presented, &swap, looking, me)
    else {
        classic_ctx.0 = ClassicTargetKind::Inactive;
        targeted.hold = Hold::default();
        targeted.object = None;
        targeted.choices.clear();
        targeted.stop();
        // Down, the player's block shows who revives it.
        let snapshot = presented.as_ref().map(|presented| presented.0.current());
        ui.vm.target = snapshot
            .zip(own.as_ref())
            .zip(swap.as_ref())
            .filter(|_| !ui.stack.is_open())
            .and_then(|((snapshot, own), swap)| {
                let instances = sim::Instances::in_snapshot(&swap.level, snapshot);
                revived(snapshot, own.0, &instances)
            });
        if dump_due.0
            && let Some(progress) = ui.vm.target.as_ref().and_then(|view| view.progress)
        {
            facts.0.insert(
                "target".into(),
                serde_json::json!({ "object": null, "revived": progress }),
            );
        }
        return;
    };
    let snapshot = presented.0.current();
    let level = &swap.level;
    let feet = sim::math::scale(
        [
            ps.origin[0],
            ps.origin[1],
            ps.origin[2] + sim::motion::SOLE_Z,
        ],
        collision::UNIT,
    );
    let candidates = ship_inside::targets((level, snapshot), me.id, own_view.as_deref());
    let yaw = ps.view[1].to_radians();
    let looker = Looker {
        feet,
        facing: [yaw.cos(), yaw.sin()],
    };
    let states = doors.of(&presented.0, swap);
    let head = [feet[0], feet[1], feet[2] + sim::target::EYES];
    let seeing = sights.of(snapshot, (level, states.as_deref()), head);
    let elsewhere = |from, to, index| seeing.elsewhere(from, to, index);
    let sight = sim::target::Sight {
        level,
        states: states.as_deref(),
        elsewhere: &elsewhere,
    };
    // A click on the selected object in the Classic mode.
    let mut default_action = false;
    let picked = match pinned.0.as_deref() {
        Some(tag) => {
            let instances = sim::Instances::in_snapshot(level, snapshot);
            let tagged = |index: u32| {
                sim::target::entity(snapshot, index)
                    .and_then(|entity| instances.of_entity(entity))
                    .is_some_and(|facts| {
                        facts.tag.eq_ignore_ascii_case(tag)
                            || facts.template.eq_ignore_ascii_case(tag)
                    })
            };
            candidates
                .iter()
                .filter(|candidate| tagged(candidate.index))
                .min_by(|a, b| {
                    let away = |c: &&sim::target::Candidate| {
                        sim::math::length(sim::math::sub(c.feet, feet))
                    };
                    away(a).total_cmp(&away(b))
                })
                .map(|candidate| candidate.index)
        }
        None if view_cursor_active => {
            let candidate_by_sim_id = |sim_id: u32| {
                candidates.iter().find_map(|candidate| {
                    let entity = sim::target::entity(snapshot, candidate.index)?;
                    (entity.id.0 == sim_id).then_some((candidate.index, candidate))
                })
            };
            let eye = [feet[0], feet[1], feet[2] + 1.5];
            // Line-of-sight test in METRES matching stock `sim::target::body_seen`:
            // passes `Some(candidate.index)` so closed doors and placeables are
            // visible to hover/click while enemies behind closed doors or walls
            // remain blocked.
            let cand_visible = |candidate: &sim::target::Candidate| {
                [0.5, 1.0]
                    .into_iter()
                    .any(|share| seeing.sees(eye, candidate.up(share), candidate.index))
            };
            let dist_of = |candidate: &sim::target::Candidate| {
                sim::math::length(sim::math::sub(candidate.feet, feet))
            };
            let instances = sim::Instances::in_snapshot(level, snapshot);
            let standing = snapshot.standings_in(level);
            // A creature is hostile by its faction's standing with the
            // player. A placeable is hostile by `sim::target::hostile_placeable`.
            let is_hostile_object = |index: u32| -> bool {
                let Some(entity) = sim::target::entity(snapshot, index) else {
                    return false;
                };
                let Some(facts) = instances.of_entity(entity) else {
                    return false;
                };
                let sheet = entity.sheet.or(facts.sheet);
                let hostile_faction = |faction: u8| {
                    standing.is_some_and(|st| {
                        let is_enemy = st.hostile(faction, sim::combat::sheet::factions::PLAYER);
                        sim::target::is_enemy_of(st, (entity, faction), Some(me.id), is_enemy)
                    })
                };
                match entity.fighter.as_ref() {
                    Some(fighter) => sheet.is_some_and(|sheet| {
                        hostile_faction(fighter.faction.unwrap_or(sheet.faction))
                    }),
                    None => sim::target::hostile_placeable(
                        facts,
                        &entity.object.unwrap_or(sim::ObjectState::default()),
                        standing,
                    ),
                }
            };

            // A detected hostile mine (`ObjectKind::Trigger` with the trap's
            // hostile bit set). `sim::target::candidates` already filters
            // triggers to active mines the party has detected.
            let is_hostile_mine = |index: u32| -> bool {
                sim::target::entity(snapshot, index).is_some_and(|entity| {
                    matches!(entity.kind, sim::Kind::Object(ObjectKind::Trigger, _))
                        && entity
                            .object
                            .is_some_and(|o| o.trap & sim::trap::HOSTILE != 0)
                })
            };

            let is_open_door = |index: u32| -> bool {
                let Some(entity) = sim::target::entity(snapshot, index) else {
                    return false;
                };
                matches!(entity.kind, sim::Kind::Object(ObjectKind::Door, _))
                    && entity
                        .object
                        .is_some_and(|o| o.state != 0 || o.opening_ms > 0)
                    && instances
                        .of_entity(entity)
                        .is_none_or(|facts| facts.exit().is_none())
            };

            let tsl = (level.script_module()).is_some_and(|module| module.game == "tsl");
            let hovered_object = cursor_pick.and_then(|pick| {
                use mod_abi::view::pick_kind;
                let interactive = matches!(
                    pick.hit_kind,
                    pick_kind::ACTOR | pick_kind::DOOR | pick_kind::PLACEABLE | pick_kind::MINE
                );
                (interactive && pick.entity_id != mod_abi::NO_ID && pick.entity_id != me.id.0)
                    .then(|| {
                        candidate_by_sim_id(pick.entity_id)
                            .filter(|&(idx, cand)| {
                                !is_open_door(idx)
                                    && session::view_rig::in_selection_range(
                                        tsl,
                                        is_hostile_object(idx),
                                        session::view_rig::ground_distance_m(feet, cand.feet),
                                    )
                                    && cand_visible(cand)
                            })
                            .map(|(idx, _)| idx)
                    })
                    .flatten()
            });

            // The hover and the selection are kept apart, as in KOTOR. The
            // hovered object only gets the hover reticle. A click selects
            // the hovered object, and a click on the selected object
            // performs its default action. Q and E (`combat_modes`) also
            // change the selection. A click on empty ground keeps the
            // target, unless the player's option says to clear it.
            let id_of = |index: u32| sim::target::entity(snapshot, index).map(|e| e.id.0);
            let mut current = match classic_target.as_deref() {
                Some(ct) if ct.entity_id != selection.chosen => ct.entity_id,
                _ => selection.chosen,
            };
            if world_click {
                (current, default_action) = session::view_rig::classic_click(
                    current,
                    hovered_object.and_then(id_of),
                    ui::screens::combat_options::clear_target_on_ground(&ui.vm),
                );
                selection.memory.reset_move_clear();
            } else {
                // Rule S4 (Decision 8): in TSL Classic, sustained direct
                // movement out of combat clears the current selection so
                // passive selection picks again from the front cone.
                let direct_speed_m_s = if targeted.walk.is_none() && targeted.reviving.is_none() {
                    let vel = sim::math::scale(ps.velocity, collision::UNIT);
                    vel[0].hypot(vel[1])
                } else {
                    0.0
                };
                current = selection.memory.clear_on_move(
                    tsl,
                    snapshot.in_combat,
                    direct_speed_m_s,
                    snapshot.time_ms,
                    current,
                );
            }
            let near: Vec<session::view_rig::Selectable> = candidates
                .iter()
                .filter(|candidate| !is_open_door(candidate.index))
                .filter_map(|candidate| {
                    let away = dist_of(candidate);
                    let marked_hostile = is_hostile_object(candidate.index);
                    let mine = is_hostile_mine(candidate.index);
                    session::view_rig::in_selection_range(tsl, marked_hostile, away)
                        .then_some(())?;
                    Some(session::view_rig::Selectable {
                        id: id_of(candidate.index)?,
                        angle_deg: session::view_rig::selection_angle(
                            feet,
                            looker.facing,
                            candidate.feet,
                        ),
                        away_m: away,
                        in_cone: session::view_rig::in_selection_cone(
                            feet,
                            looker.facing,
                            candidate.feet,
                        ),
                        hostile: marked_hostile || mine,
                        creature: candidate.kind == ObjectKind::Creature,
                        mine,
                    })
                })
                .collect();
            let current_entity = current.and_then(|id| snapshot.get(sim::SimId(id)));
            let current_down = current_entity
                .and_then(|entity| entity.fighter.as_ref())
                .is_some_and(|fighter| !fighter.alive());
            // A dead creature is no candidate, so its body is looked at
            // where it lies.
            let visible = |id: u32| match candidate_by_sim_id(id) {
                Some((_, candidate)) => cand_visible(candidate),
                None => snapshot.get(sim::SimId(id)).is_some_and(|entity| {
                    sim::target::number(entity)
                        .is_some_and(|index| seeing.sees(eye, entity.position, index))
                }),
            };
            let chosen = session::view_rig::classic_select(
                &mut selection.memory,
                session::view_rig::SelectionFrame {
                    near: &near,
                    current,
                    current_down,
                    in_combat: snapshot.in_combat,
                    now_ms: snapshot.time_ms,
                },
                visible,
            );
            selection.chosen = chosen;
            if let Some(ct) = classic_target.as_deref_mut() {
                ct.entity_id = chosen;
            }
            chosen
                .and_then(|id| snapshot.get(sim::SimId(id)))
                .and_then(sim::target::number)
        }
        None => {
            let weighed = sim::target::weighed(&candidates, &looker);
            sim::target::pick_in_sight(&sight, &look, &looker, &weighed)
        }
    };
    let now = time.elapsed().as_millis() as u64;
    // If Classic combat owns movement for the controlled character, drop any
    // pending walk-to-use so the two walkers never compete.
    if view_cursor_active && snapshot.mod_nav_goals.iter().any(|(id, _)| *id == me.id) {
        targeted.walk = None;
    }
    // In Action mode, a walk or a revive keeps its target, wherever the view
    // turns. In Classic mode, walking to use an object leaves the player's
    // selection free so clicking another object, cycling with Q/E, or an
    // enemy sighting can move the reticle without snapping back.
    let walking = targeted.walk.as_ref().map(|walk| walk.object);
    let reviving = targeted.reviving.as_ref().map(|hold| hold.object);
    // "Interaction Stepping" on the Reticle Settings page. Off (or under a
    // view mod's free cursor), the keys only move through the target's own
    // interactions, and no object stepped to is kept. The mouse wheel never
    // steps to another object (`keyed`).
    let stepping_on = !view_cursor_active && ui::draw::interaction_stepping(&ui.vm.settings);
    if !stepping_on {
        targeted.stepped = None;
        targeted.look_due = false;
    }
    let steps_away = stepping_on && keyed;
    // What the view picks, unless an object stepped to overrides it while
    // the view still picks what it did then.
    let mut natural = None;
    let mut object = if view_cursor_active {
        reviving.or(picked)
    } else {
        match walking.or(reviving) {
            Some(object) => Some(object),
            None => {
                natural = targeted.hold.update(picked, now);
                // While the view turns onto it, it stays, whatever the view
                // sweeps past, and counts from what the view picks at the end.
                if look_turn.0.is_some() {
                    targeted.anchored_until = now + TURN_SETTLE_MS;
                }
                if now < targeted.anchored_until
                    && let Some(stepped) = targeted.stepped.as_mut()
                {
                    stepped.from = natural;
                }
                targeted.stepped = targeted.stepped.filter(|stepped| {
                    stepped.from == natural
                        && candidates.iter().any(|candidate| {
                            candidate.index == stepped.object
                                && candidate.flat_distance(feet) <= sim::target::RANGE
                        })
                });
                locked
                    .or(targeted.stepped.map(|stepped| stepped.object))
                    .or(natural)
            }
        }
    };
    let instances = sim::Instances::in_snapshot(level, snapshot);
    let entity_of = |number: u32| sim::target::entity(snapshot, number);
    // The objects Swap to previous and next interaction may step to, left
    // to right (`steppable`: only enemies while a hostile creature is in
    // reach).
    let steps = || {
        let placed = sim::target::stepping_in_sight(&sight, &look, &looker, &candidates);
        steppable(placed, |index| {
            let Some(entity) = entity_of(index) else {
                return (false, false);
            };
            if sim::target::revivable(entity) {
                return (false, true);
            }
            instances.of_entity(entity).map_or((false, false), |facts| {
                (
                    hostile_to_player((snapshot, level), entity, facts, me.id),
                    facts.kind == ObjectKind::Creature,
                )
            })
        })
    };
    // With no target, Swap to previous or next interaction takes the object
    // nearest the way the view faces, as a step would
    // (`sim::target::nearest_step`), and turns the view onto it when the
    // camera does not see it. With Interaction Stepping off, the keys do
    // nothing without a target, as on `main`. The mouse wheel never does.
    if object.is_none()
        && turned != 0.0
        && steps_away
        && walking.is_none()
        && reviving.is_none()
        && let Some(nearest) = sim::target::nearest_step(&steps())
    {
        targeted.stepped = Some(Stepped {
            object: nearest,
            from: natural,
        });
        targeted.enter_last = false;
        targeted.look_due = true;
        object = Some(nearest);
    }
    let retargeted = object != targeted.object;
    if retargeted {
        targeted.object = object;
        targeted.selected = 0;
    }
    let catalog = level.scripts().map(|library| library.items());
    let pack = snapshot.goods.pack_of(me.id.0);
    // The best security spike the party carries.
    let spike = catalog.and_then(|catalog| {
        snapshot
            .goods
            .carried(pack)
            .filter_map(|(id, item)| {
                Some((
                    snapshot.goods.facts(catalog, &item.template)?.tools,
                    id,
                    item,
                ))
            })
            .filter(|(tools, ..)| *tools > 0)
            .max_by_key(|(tools, ..)| *tools)
            .map(|(_, id, item)| (id, item.template.clone()))
    });
    // TSL's mine on a lock, where the party carries a kit: each kit item
    // the party carries (its id, template and stack), as TSL's menu lists
    // them.
    let tsl = (level.script_module()).is_some_and(|module| module.game == "tsl");
    let kits: Vec<(u32, String, u16)> = catalog
        .filter(|_| tsl)
        .map(|catalog| {
            snapshot
                .goods
                .carried(pack)
                .filter(|(_, item)| {
                    snapshot
                        .goods
                        .facts(catalog, &item.template)
                        .is_some_and(|facts| facts.trap.is_some())
                })
                .map(|(id, item)| (id, item.template.clone(), item.stack))
                .collect()
        })
        .unwrap_or_else(Vec::new);
    let kit_ids: Vec<u32> = kits.iter().map(|(id, ..)| *id).collect();
    let mine = !kits.is_empty();
    // Security and Demolitions, for a body with ranks in them.
    let ranks =
        |skill: usize| sheet_of(snapshot, level, me).is_some_and(|sheet| sheet.skills[skill] > 0);
    let security = ranks(sim::combat::sheet::skills::SECURITY).then(|| sim::target::Security {
        spike: spike.as_ref().map(|(id, _)| *id),
    });
    let demolitions = ranks(sim::combat::sheet::skills::DEMOLITIONS);
    let shown: Option<Shown> = object.and_then(entity_of).and_then(|entity| {
        if sim::target::revivable(entity) {
            return Some((
                ObjectKind::Creature,
                name_of(entity, &instances),
                vitality(entity, instances.of_entity(entity), snapshot.time_ms),
                sim::target::body_choices(entity),
                false,
            ));
        }
        let facts = instances.of_entity(entity)?;
        let fighter = entity.fighter.as_ref();
        // By the standings as scripts left them: Tatooine's Sand People at
        // peace with the party are talked to, not fought.
        let hostile = hostile_to_player((snapshot, level), entity, facts, me.id);
        // A door's or container's once blows have told on it (bashing,
        // `sim::objects`), over what it was placed with: KOTOR's doors are
        // placed with more than their most (`CurrentHP` 60, `HP` 20).
        let state = entity.object.unwrap_or(sim::ObjectState::default());
        let hp = match facts.kind {
            ObjectKind::Creature => vitality(entity, Some(facts), snapshot.time_ms),
            _ => (state.damage > 0 && state.bashable(facts))
                .then(|| state.hit_points(facts))
                .flatten()
                .zip(facts.hit_points)
                .map(|((now, most), (placed, _))| (now, most.max(placed))),
        };
        // A trap: its row's (a kit to recover; its name).
        let row = facts
            .trap
            .as_ref()
            .and_then(|trap| level.module()?.traps.get(usize::from(trap.row)).cloned());
        // A placeable that fights the party (a turret, `sim::target`) is
        // hostile as well.
        let standing = snapshot.standings_in(level);
        let hostile = hostile || sim::target::hostile_placeable(facts, &state, standing);
        let stunned = fighter.is_some_and(|fighter| fighter.force.stunned(snapshot.time_ms));
        let choices = sim::target::choices(
            facts.kind,
            facts,
            state,
            hostile,
            stunned,
            security,
            demolitions.then(|| sim::target::Demolitions {
                recover: row.as_ref().is_some_and(|row| !row.kit.is_empty()),
                lock_mine: mine,
            }),
        );
        let choices = sim::target::kits(choices, &kit_ids);
        let choices = sim::target::bash(choices, facts, &state, kotor_controls);
        let saddle = sim::target::saddle(level, snapshot, entity.id);
        let choices = sim::target::ride(choices, facts, saddle, hostile);
        let name = match &row {
            Some(row) if row.name != u32::MAX => ui
                .assets
                .as_ref()
                .and_then(|assets| assets.text(Source::Campaign, row.name))
                .map_or_else(String::new, |text| fmt_odyssey::code_page(&text)),
            _ => facts.name.clone(),
        };
        let name = match facts.kind == ObjectKind::Placeable && facts.container {
            true => emptied(&mut ui, snapshot, entity, &facts.template, name),
            false => name,
        };
        Some((facts.kind, name, hp, choices, hostile))
    });
    // Somebody behind a doorway is an object of another cell. The player sees who it is, and has
    // to go through the doorway before they can talk to them.
    let is_elsewhere =
        |index: u32| entity_of(index).is_some_and(|entity| sights.portal_of(entity.id).is_some());
    let shown = shown.map(|mut shown| {
        if object.is_some_and(is_elsewhere) {
            shown.3.clear();
        }
        shown
    });
    // A foe: the items the body wears that it may use on one (a droid's).
    let worn = worn_on_foes(snapshot, level, me);
    let shown = shown.map(|(kind, name, hp, mut choices, hostile)| {
        if hostile && kind == ObjectKind::Creature && !object.is_some_and(is_elsewhere) {
            choices.extend(worn.iter().map(|(choice, _)| *choice));
        }
        (kind, name, hp, choices, hostile)
    });
    let feet_of = |idx: u32| {
        candidates
            .iter()
            .find(|candidate| candidate.index == idx)
            .map(|candidate| candidate.feet)
            .or_else(|| entity_of(idx).map(session::view_rig::soles_of))
    };
    let choices_of = |idx: u32| -> Option<(ObjectKind, Vec<Choice>, [f32; 3])> {
        if is_elsewhere(idx) {
            return None;
        }
        let entity = entity_of(idx)?;
        let to = feet_of(idx)?;
        if sim::target::revivable(entity) {
            return Some((ObjectKind::Creature, sim::target::body_choices(entity), to));
        }
        let facts = instances.of_entity(entity)?;
        let fighter = entity.fighter.as_ref();
        let state = entity.object.unwrap_or(sim::ObjectState::default());
        let standing = snapshot.standings_in(level);
        let hostile = hostile_to_player((snapshot, level), entity, facts, me.id)
            || sim::target::hostile_placeable(facts, &state, standing);
        let stunned = fighter.is_some_and(|fighter| fighter.force.stunned(snapshot.time_ms));
        let mut choices = sim::target::choices(
            facts.kind,
            facts,
            state,
            hostile,
            stunned,
            security,
            demolitions.then(|| {
                let row = facts
                    .trap
                    .as_ref()
                    .and_then(|trap| level.module()?.traps.get(usize::from(trap.row)));
                sim::target::Demolitions {
                    recover: row.is_some_and(|row| !row.kit.is_empty()),
                    lock_mine: mine,
                }
            }),
        );
        choices = sim::target::kits(choices, &kit_ids);
        choices = sim::target::bash(choices, facts, &state, kotor_controls);
        let saddle = sim::target::saddle(level, snapshot, entity.id);
        choices = sim::target::ride(choices, facts, saddle, hostile);
        if hostile && facts.kind == ObjectKind::Creature {
            choices.extend(worn.iter().map(|(choice, _)| *choice));
        }
        Some((facts.kind, choices, to))
    };
    // A fallen enemy that stays selected for a moment is no candidate, so
    // its block stands where its body lies.
    let at = object.and_then(feet_of);
    let doors_fn = |number: u32| {
        entity_of(number)
            .and_then(|entity| entity.object)
            .unwrap_or(sim::ObjectState::default())
    };
    let walled = sim::walk::Walled {
        doors: &doors_fn,
        walled: made.of_snapshot(level, snapshot),
    };
    let book: &rules::RuleBook = active_rules.as_deref().map_or(&rules::DEFAULTS, |r| &r.0);
    let specs = level.sim_mode_specs();
    let ground_nav =
        sim::ActiveSimModes::new(snapshot.active_sim_modes.clone(), &specs).ground_nav();
    let (link_caps, eff_run_mps) =
        sim::target::body_link_caps(level, snapshot, me, ground_nav, book);
    let with_links = sim::walk::WithLinks::new(&walled, link_caps, ground_nav, eff_run_mps);
    let sim_ms = snapshot.time_ms;
    let step_walk = |targeted: &mut Targeted,
                     autopilot: &mut Autopilot,
                     outgoing: &mut Outgoing,
                     told: &mut Told,
                     ui: &mut Ui,
                     selected_lock: Option<(u32, usize)>| {
        autopilot.breaks = sim::target::WALK_BREAKS;
        let Some(mut walk) = targeted.walk else {
            return;
        };
        let Some((walk_kind, walk_choices, walk_to)) = choices_of(walk.object) else {
            targeted.walk = None;
            return;
        };
        if !walk.wanted(&walk_choices) {
            targeted.walk = None;
            return;
        }
        let walk_state = sim::target::KeptIn::new(level, &with_links, snapshot, walk.object);
        let walk_spot = sim::target::Spot::in_snapshot_with_rules(
            level,
            snapshot,
            (walk.object, walk_kind),
            walk.choice,
            walk_to,
            &ps,
            book,
        );
        let server_crossing = snapshot
            .link_crossings
            .iter()
            .any(|(id, c)| *id == me.id && c.phase == sim::walk::LinkPhase::InTransit);
        match walk.stride_with_rules(
            level,
            &walk_state,
            &ps,
            walk_spot,
            sim_ms,
            book,
            server_crossing,
        ) {
            Stride::Steer(command) => {
                if ground_nav
                    && !server_crossing
                    && let Some((link_index, reverse)) = walk.take_pending_link_cross()
                {
                    outgoing.0.push(sim::action::Action::CrossLink {
                        link_index,
                        reverse,
                    });
                }
                autopilot.command = Some(command);
                targeted.walk = Some(walk);
            }
            Stride::Arrived => {
                targeted.walk = None;
                match walk.choice {
                    Choice::Revive => {
                        targeted.reviving = Some(Reviving::new(walk.object, sim_ms));
                        outgoing.0.extend(
                            entity_of(walk.object).map(|b| sim::action::Action::Revive(b.id)),
                        );
                    }
                    Choice::Ride { seat } => {
                        outgoing.0.extend(entity_of(walk.object).map(|mount| {
                            sim::action::Action::EnterSeat {
                                vehicle: mount.id,
                                seat,
                            }
                        }));
                    }
                    Choice::Item { item, .. } => {
                        outgoing.0.extend(entity_of(walk.object).map(|foe| {
                            sim::action::Action::UseItem {
                                who: me.id.0,
                                item,
                                target: foe.id.0,
                            }
                        }));
                    }
                    _ => {
                        outgoing
                            .0
                            .extend(sim::target::ask(walk.choice, walk.object, walk_kind));
                        if matches!(walk.choice, Choice::Open) {
                            targeted.tried_lock = Some(walk.object);
                            if let Some((sel_obj, lock_idx)) = selected_lock
                                && sel_obj == walk.object
                            {
                                targeted.selected = lock_idx;
                            }
                        }
                    }
                }
            }
            Stride::Unreachable => {
                told.0
                    .push(words(&sim::notice::Notice::OutOfReach, Some(ui)));
                targeted.walk = None;
            }
        }
    };
    let (Some(index), Some((kind, name, hp, choices, hostile)), Some(to)) = (object, shown, at)
    else {
        classic_ctx.0 = ClassicTargetKind::Inactive;
        targeted.choices.clear();
        if view_cursor_active && targeted.walk.is_some() {
            targeted.reviving = None;
            step_walk(
                &mut targeted,
                &mut autopilot,
                &mut outgoing,
                &mut told,
                &mut ui,
                None,
            );
        } else {
            targeted.stop();
        }
        ui.vm.target = None;
        note_aimed(None);
        if dump_due.0 {
            facts.0.insert(
                "target".into(),
                serde_json::json!({ "object": null, "candidates": candidates.len() }),
            );
        }
        return;
    };
    // A click on the selected object performs its default action and
    // plays KOTOR's `Action_Menu_Use` (`gui_actuse`, `guisounds.2da` row
    // 6), as KOTOR's click in the world does. The default action is the
    // object's first choice: open a door or container, use a placeable,
    // talk, or disarm a mine. The native Classic HUD attacks a
    // hostile creature.
    let default_action = view_cursor_active && default_action && object == Some(index);
    if default_action && let Some(heard) = heard.as_deref_mut() {
        heard.0.push(ui::intent::GuiSound::ActionMenuUse);
    }
    let default_action = default_action
        && !(hostile && matches!(kind, ObjectKind::Creature | ObjectKind::Placeable));
    // The choices the block's columns list, by their place in `choices`.
    // In the Classic mode a non-hostile object lists only KOTOR's target
    // actions (`classic_menu`), and Bash stands in the first column, as in
    // KOTOR. The other choices stay the object's default action. A body
    // that can be revived keeps its choices, because KOTOR has no revive.
    let revivable = entity_of(index).is_some_and(sim::target::revivable);
    let mut menu: Vec<usize> = (0..choices.len())
        .filter(|&at| !kotor_hud || hostile || revivable || classic_menu(kind, choices[at]))
        .collect();
    if kotor_hud && !hostile {
        menu.sort_by_key(|&at| choices[at] != Choice::Bash);
    }
    // Security as offered here: a lock the body could pick.
    let lock = choices
        .iter()
        .position(|choice| matches!(choice, Choice::Unlock { spike: None }));
    if targeted.tried_lock == Some(index) {
        match lock {
            Some(lock) if retargeted => targeted.selected = lock,
            Some(_) => {}
            None => targeted.tried_lock = None,
        }
    }
    if retargeted && std::mem::take(&mut targeted.enter_last) {
        targeted.selected = choices.len().saturating_sub(1);
    }
    // A target with no interactions (an enemy) steps straight on to the
    // next object, with Interaction Stepping on. With it off, as on `main`,
    // the keys do nothing there. The mouse wheel does nothing there either.
    if turned != 0.0 && (!choices.is_empty() || steps_away) {
        let step = if turned > 0.0 { -1 } else { 1 };
        let count = choices.len() as i64;
        let next = targeted.selected as i64 + step;
        // Past the first or the last interaction, the next object along
        // (left to right as the view sees them), else round again.
        let past = !(0..count).contains(&next);
        // With Interaction Stepping off, or for a turn of the mouse wheel,
        // round again within the target's own interactions, as on `main`.
        let other = (past && steps_away && walking.is_none() && reviving.is_none())
            .then(|| sim::target::step_order(&steps()))
            .and_then(|order| step_object(&order, index, step));
        match other {
            Some(other) => {
                targeted.stepped = Some(Stepped {
                    object: other,
                    from: natural,
                });
                targeted.enter_last = step < 0;
                targeted.look_due = true;
            }
            None if count > 0 => targeted.selected = next.rem_euclid(count) as usize,
            None => {}
        }
    }
    // A click on a column chooses that column's choice.
    if let Some(column) = acted.1.take() {
        targeted.selected = menu.get(column).copied().unwrap_or(column);
    }
    targeted.selected = targeted.selected.min(choices.len().saturating_sub(1));
    // The use key: the chosen action at once, or the walk there.
    // Nor does it leave the area by a way out but its target.
    let state = sim::target::KeptIn::new(level, &with_links, snapshot, index);
    // A choice done where the player stands: asked of the host, or a
    // revive of this body asked for and held.
    let mut act = |targeted: &mut Targeted, choice: Choice| match choice {
        Choice::Revive => {
            targeted.reviving = Some(Reviving::new(index, sim_ms));
            outgoing
                .0
                .extend(entity_of(index).map(|body| sim::action::Action::Revive(body.id)));
        }
        Choice::Ride { seat } => {
            outgoing.0.extend(
                entity_of(index).map(|mount| sim::action::Action::EnterSeat {
                    vehicle: mount.id,
                    seat,
                }),
            );
        }
        Choice::Item { item, .. } => {
            outgoing
                .0
                .extend(entity_of(index).map(|foe| sim::action::Action::UseItem {
                    who: me.id.0,
                    item,
                    target: foe.id.0,
                }));
        }
        _ => {
            outgoing.0.extend(sim::target::ask(choice, index, kind));
            if let (Choice::Open, Some(lock)) = (choice, lock) {
                targeted.tried_lock = Some(index);
                targeted.selected = lock;
            }
        }
    };
    // E again while walking to the same object or reviving changes nothing: a
    // second press does not undo the first. In Classic mode, acting on a
    // different selected object replaces the previous walk.
    let busy = targeted.reviving.is_some()
        || targeted
            .walk
            .is_some_and(|walk| !view_cursor_active || walk.object == index);
    // Where the choice is done from: a door's action point on the player's
    // side, else the target's feet.
    let spot = |choice: Choice| {
        let target = (index, kind);
        sim::target::Spot::in_snapshot_with_rules(level, snapshot, target, choice, to, &ps, book)
    };
    let chosen = match (default_action, pressed) {
        (true, _) => Some(0),
        (false, true) => Some(targeted.selected),
        (false, false) => None,
    };
    if let (Some(at), false) = (chosen, busy)
        && let Some(&choice) = choices.get(at)
    {
        // A soft tick in the pad as the press takes (`pad::USED`). Only a
        // controller in play shakes, so a click of the mouse does not.
        shakes.write(crate::pad::USED);
        let spot = spot(choice);
        if Walk::near_on_level(level, &ps, spot, book) {
            targeted.walk = None;
            act(&mut targeted, choice);
        } else {
            targeted.walk = Some(Walk::new(level, &state, &ps, index, spot, choice, sim_ms));
        }
    }
    let device = (actions.as_ref()).map_or_else(Default::default, |actions| actions.device);
    let steps = crate::combat_modes::use_key_steps(&ui.vm, keymap.as_deref(), device);
    let follows = entity_of(index)
        .zip(own.as_ref())
        .is_some_and(|(entity, own)| snapshot.follows(entity, own.0));
    targeted.takes_use_key = !steps
        && (choices.get(targeted.selected)).is_some_and(|choice| {
            let is_companion = follows && *choice == Choice::Talk;
            !is_companion && Walk::near_on_level(level, &ps, spot(*choice), book)
        });
    step_walk(
        &mut targeted,
        &mut autopilot,
        &mut outgoing,
        &mut told,
        &mut ui,
        lock.map(|lock_idx| (index, lock_idx)),
    );
    if let Some(hold) = targeted.reviving.as_mut() {
        match hold.keep(entity_of(index), me, sim_ms) {
            Some(command) => {
                autopilot.command = Some(command);
                autopilot.breaks = sim::target::HOLD_BREAKS;
            }
            None => targeted.reviving = None,
        }
    }
    let progress = entity_of(index).and_then(|body| revive_done(body, sim_ms));
    let candidate = candidates.iter().find(|candidate| candidate.index == index);
    targeted.menu =
        entity_of(index).map(|entity| menu_point(entity, instances.of_entity(entity), candidate));
    targeted.body = entity_of(index).and(candidate).map(reticle_body);
    targeted.creature = entity_of(index)
        .filter(|entity| entity.fighter.is_some())
        .map(|entity| entity.id);
    targeted.chest = candidate
        .filter(|_| targeted.creature.is_some())
        .map(crate::hud_api::lock_torso);
    targeted.menu_model =
        entity_of(index).and_then(|entity| menu_model(entity, instances.of_entity(entity), level));
    // The worn items' icons and names, by id.
    let looks: Vec<(u32, String, u32)> = worn
        .iter()
        .filter_map(|(choice, template)| {
            let Choice::Item { item, .. } = choice else {
                return None;
            };
            let icon = ui.assets.as_mut()?.item_ref(template)?.icon.clone();
            Some((*item, icon, snapshot.goods.facts(catalog?, template)?.name))
        })
        .collect();
    // The kits' icons and names, by id, as the worn items'.
    let kit_looks: Vec<(u32, String, u32)> = kits
        .iter()
        .filter_map(|(id, template, _)| {
            let icon = ui.assets.as_mut()?.item_ref(template)?.icon.clone();
            Some((*id, icon, snapshot.goods.facts(catalog?, template)?.name))
        })
        .collect();
    let look = |choice: Choice| match choice {
        Choice::Item { item, .. } => looks.iter().find(|(id, ..)| *id == item),
        Choice::Mine { kit: Some(kit) } => kit_looks.iter().find(|(id, ..)| *id == kit),
        _ => None,
    };
    // A pad's buttons for choosing among more than one action, shown beside
    // the slots (the mouse wheel has no hint).
    let cycle = (choices.len() > 1 && !kotor_controls)
        .then(|| crate::pad::cycle_badges(actions.as_deref(), pad_map.as_deref()))
        .flatten();
    let native_kotor_hud = native_kotor_hud.is_some();
    let bashable_object =
        kind != ObjectKind::Creature && (hostile || choices.contains(&Choice::Bash));
    let classic_cols = kotor_hud
        && native_kotor_hud
        && ((hostile && kind == ObjectKind::Creature) || bashable_object);
    if kotor_hud && native_kotor_hud && hostile && kind == ObjectKind::Creature {
        let target_id = entity_of(index).map_or(mod_abi::NO_ID, |e| e.id.0);
        let sheet = sheet_of(snapshot, level, me);
        classic_ctx.0 = ClassicTargetKind::HostileCreature {
            me_id: me.id,
            target_id,
            sheet,
        };
    } else if kotor_hud && native_kotor_hud && bashable_object {
        let target_id = entity_of(index).map_or(mod_abi::NO_ID, |e| e.id.0);
        let sheet = sheet_of(snapshot, level, me);
        let assets = ui.assets.as_ref();
        let say = |strref: u32| {
            assets
                .and_then(|assets| assets.text(Source::Campaign, strref))
                .unwrap_or(Vec::new())
        };
        let party = Fill::party(snapshot);
        let item_name = |strref: u32| said(&say(strref), party);
        let spike_name = spike.as_ref().and_then(|(_, template)| {
            let name = snapshot.goods.facts(catalog?, template)?.name;
            (name != u32::MAX).then(|| item_name(name))
        });
        let primary_label = if hostile {
            let text = say(375);
            if text.is_empty() {
                b"Attack".to_vec()
            } else {
                text
            }
        } else {
            let text = say(lines::BASH);
            if text.is_empty() {
                b"Bash".to_vec()
            } else {
                text
            }
        };
        let mut unlock_col = Vec::new();
        let mut mine_col = Vec::new();
        for (menu_idx, &at) in menu.iter().enumerate() {
            let choice = choices[at];
            match choice {
                Choice::Unlock { spike: has_spike } => {
                    let mut label = say(lines::SECURITY);
                    if let (Some(_), Some(spike)) = (has_spike, &spike_name) {
                        label.extend_from_slice(b": ");
                        label.extend_from_slice(spike);
                    }
                    unlock_col.push(ClassicTargetChoice {
                        icon: icon(choice, kind).into(),
                        label,
                        menu_idx,
                    });
                }
                Choice::Mine { kit } => {
                    let label = match kit {
                        None => say(lines::SET_MINE),
                        Some(kit) => {
                            kit_label(&kits, kit, look(choice), &item_name, &say(lines::LOCK))
                        }
                    };
                    mine_col.push(ClassicTargetChoice {
                        icon: look(choice)
                            .map_or_else(|| icon(choice, kind).into(), |(_, icon, _)| icon.clone()),
                        label,
                        menu_idx,
                    });
                }
                _ => {}
            }
        }
        classic_ctx.0 = ClassicTargetKind::BashableObject {
            target_id,
            sheet,
            primary_label,
            extra_cols: [unlock_col, mine_col],
            hostile,
        };
    } else {
        classic_ctx.0 = ClassicTargetKind::Cleared;
    }
    let actions = if classic_cols {
        Vec::new()
    } else {
        let assets = ui.assets.as_ref();
        let say = |strref: u32| {
            assets
                .and_then(|assets| assets.text(Source::Campaign, strref))
                .unwrap_or(Vec::new())
        };
        let party = Fill::party(snapshot);
        let item_name = |strref: u32| said(&say(strref), party);
        let spike_name = spike.as_ref().and_then(|(_, template)| {
            let name = snapshot.goods.facts(catalog?, template)?.name;
            (name != u32::MAX).then(|| item_name(name))
        });
        menu.iter()
            .map(|&at| {
                let choice = choices[at];
                let mut label = match choice {
                    Choice::Open => say(lines::OPEN),
                    Choice::Use => say(lines::USE),
                    Choice::Close => say(lines::CLOSE),
                    Choice::Talk => say(lines::DIALOG),
                    // The talk tables of the games have no word for it.
                    Choice::Ride { .. } => b"Ride".to_vec(),
                    Choice::Bash => say(lines::BASH),
                    Choice::Unlock { .. } => say(lines::SECURITY),
                    Choice::Revive => say(lines::TREAT_INJURY),
                    Choice::Disarm => say(lines::DISARM_MINE),
                    Choice::Recover => say(lines::RECOVER_MINE),
                    Choice::Mine { kit: None } => say(lines::SET_MINE),
                    Choice::Mine { kit: Some(kit) } => {
                        kit_label(&kits, kit, look(choice), &item_name, &say(lines::LOCK))
                    }
                    Choice::Item { .. } => {
                        item_name(look(choice).map_or(u32::MAX, |(.., name)| *name))
                    }
                };
                if let (Choice::Unlock { spike: Some(_) }, Some(spike)) = (choice, &spike_name) {
                    label.extend_from_slice(b": ");
                    label.extend_from_slice(spike);
                }
                TargetAction {
                    icon: look(choice)
                        .map_or_else(|| icon(choice, kind).into(), |(_, icon, _)| icon.clone()),
                    label,
                    ..TargetAction::default()
                }
            })
            .collect()
    };
    ui.vm.target = Some(TargetView {
        name: shown_name(&name, Fill::party(snapshot)),
        hostile,
        hp,
        poisoned: object
            .and_then(entity_of)
            .and_then(|entity| entity.fighter.as_ref())
            .is_some_and(|fighter| fighter.pack.poison.is_some()),
        actions,
        // The column of the chosen choice. A choice that no column lists,
        // such as the default action, leaves every column unhighlighted.
        selected: (menu.iter())
            .position(|&at| at == targeted.selected)
            .unwrap_or(usize::MAX),
        busy: targeted.walk.is_some() || targeted.reviving.is_some(),
        progress,
        point: None,
        reticle: None,
        arrow: None,
        cycle,
        classic_columns: false,
    });
    targeted.choices = choices;
    let distance = ((to[0] - feet[0]).powi(2) + (to[1] - feet[1]).powi(2)).sqrt();
    let tag = entity_of(index)
        .and_then(|entity| instances.of_entity(entity))
        .map_or("", |facts| facts.tag.as_str());
    note_aimed(Some(crate::crash::aimed(&name, tag, distance)));
    if dump_due.0 {
        let about = entity_of(index).map(|entity| {
            let facts = instances.of_entity(entity);
            serde_json::json!({
                "index": index,
                "distance_m": distance,
                "kind": format!("{kind:?}"),
                "name": name_of(entity, &instances),
                "tag": facts.map(|facts| facts.tag.clone()),
                "template": facts.map(|facts| facts.template.clone()),
            })
        });
        facts.0.insert(
            "target".into(),
            serde_json::json!({
                "object": about,
                "candidates": candidates.len(),
                "choices": targeted.choices.iter().map(|c| format!("{c:?}")).collect::<Vec<_>>(),
                "selected": targeted.selected,
                "walking": targeted.walk.is_some(),
                "reviving": targeted.reviving.is_some(),
                "progress": progress,
            }),
        );
    }
}

/// The breadcrumbs' target (`crash::aimed`), written only when it changes.
fn note_aimed(target: Option<String>) {
    crate::crash::note(|crumbs| {
        if crumbs.target != target {
            crumbs.target = target;
        }
    });
}

/// The area the door or exit the player faces leads to, for the HUD's
/// area transition panel (`sim::transition`, `ui::screens::transition`):
/// in play only, no screen up, the seat's body standing, and the
/// destination named. The dumps carry it (`transition`).
fn transition(
    presented: Option<Res<PresentedSnapshot>>,
    (own, swap, aim): (Option<Res<OwnSeat>>, Option<Res<SceneSwap>>, Res<Aim>),
    mut ui: ResMut<Ui>,
    (mut facts, dump_due, doors): (
        ResMut<DumpFacts>,
        Res<DumpDue>,
        Res<crate::sim_host::PresentedDoors>,
    ),
) {
    let faced = (|| {
        aim.0.filter(|_| !ui.stack.is_open())?;
        let (presented, own, swap) = (presented.as_ref()?, own.as_ref()?, swap.as_ref()?);
        let snapshot = presented.0.current();
        let ps = snapshot.standing(own.0)?.player?;
        let feet = sim::math::scale(
            [
                ps.origin[0],
                ps.origin[1],
                ps.origin[2] + sim::motion::SOLE_Z,
            ],
            collision::UNIT,
        );
        let yaw = ps.view[1].to_radians();
        let looker = Looker {
            feet,
            facing: [yaw.cos(), yaw.sin()],
        };
        let level = &swap.level;
        let states = doors.of(&presented.0, swap);
        sim::transition::faced(level, states.as_deref(), snapshot, &looker)
    })();
    let name = faced.as_ref().and_then(|faced| {
        let strref = faced.link.destination?;
        ui.assets.as_ref()?.text(Source::Campaign, strref)
    });
    ui.vm.transition = name
        .map(|name| ui::screens::transition::words(&name))
        .filter(|words| !words.is_empty());
    if dump_due.0 {
        facts.0.insert(
            "transition".into(),
            serde_json::json!(faced.map(|faced| serde_json::json!({
                "index": faced.index,
                "kind": format!("{:?}", faced.kind),
                "module": faced.link.module,
                "words": ui.vm.transition.as_deref().map(fmt_odyssey::code_page),
            }))),
        );
    }
}
