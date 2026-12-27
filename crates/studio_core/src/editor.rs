//! Edits made to a project, with `Arc`-backed undo and redo.
//!
//! Imported from PR #767's `crates/level_edit/src/editor.rs` (`c85128f65`)
//! and updated to close findings 5, 28, 29, 33, 36, 47, 48, 68, 69, 71, 74.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

use fmt_odyssey::ResType;
use fmt_odyssey::gff::Gff;
use level_data::area::{
    AreaFile, BoxRole, CollisionBox, EVERY, Effect, EntryKind, LEAST_SUN_RADIUS, Lamp, Light,
    NavLink, Panel, Prop, SCALES, SMALLEST_SIDE, Source, Sun, TILES,
};
use level_data::cut::CutFile;
use level_data::kinds::LightKind;
use level_data::map::{MapFile, MapRoom, RoomSource};

use crate::area::{effect_path, sun_placed, sun_seen_from};
use crate::git::{self, Entry, Kind};
use crate::project::{Level, OtherArea, Project};
use crate::template::Template;

/// What an edit acts on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// A GIT entry: its kind and its place in that kind's list.
    Object(Kind, usize),
    Prop(usize),
    Panel(usize),
    Box(usize),
    /// A room of the project's new map (`MapFile`).
    Room(usize),
    /// Where the player starts in the project's new map.
    Entry,
    /// A light placed by hand (`AreaFile::lights`).
    Light(usize),
    /// A light the game places itself at a fitting, as the view last drew
    /// it (`Editor::seen_lights`): shown and inspected, not changed.
    Fitted(usize),
    /// A lamp placed by hand (`AreaFile::lamps`).
    Lamp(usize),
    /// The area's sun (`AreaFile::sun`, else the game's: `Editor::game_sun`).
    Sun,
    /// A Jedi Academy ambient effect (`AreaFile::effects`).
    Effect(usize),
}

/// One change to the project.
#[derive(Debug, Clone, PartialEq)]
pub enum Edit {
    /// To a position, metres.
    Move(Target, [f32; 3]),
    /// To a facing, degrees from +X turning left.
    Turn(Target, f32),
    /// A copy of it, standing where it stands.
    Duplicate(Target),
    Delete(Target),
    AddObject {
        kind: Kind,
        template: String,
        position: [f32; 3],
        facing: f32,
        /// The template's own fields, for a kind read whole from its entry
        /// (a waypoint, `git::add_from`).
        base: Option<fmt_odyssey::gff::GffStruct>,
    },
    AddProp(Prop),
    AddPanel(Panel),
    AddBox(CollisionBox),
    /// The area's sun as the project sets it; `None` removes/resets it.
    SetSun(Option<Sun>),
    /// Whether the mod replaces built-in `fittings.toml` lights (`Some(true)`)
    /// or adds to them (`None`, decision D23).
    SetOwnLights(Option<bool>),
    /// Objects copied (`clip::Clip`), put with their middle at `at`; the
    /// install's template names (`taken`) a pasted template keeps clear of.
    Paste {
        clip: Box<crate::clip::Clip>,
        at: [f32; 3],
        taken: Vec<String>,
    },
    /// A link between floors that walkers jump or drop across (`NavLink`).
    AddLink(NavLink),
    /// The link at this place taken out.
    RemoveLink(usize),
    /// A box to a new size.
    Resize(usize, [f32; 3]),
    /// A prop to a new scale.
    Scale(usize, f32),
    /// A panel to a new scale.
    ScalePanel(usize, f32),
    /// A prop changed: solid flag, model, or KOTOR bounds. Keeps its name.
    SetProp(usize, Prop),
    /// A panel changed: texture, size, tile, offset, or solid flag. Keeps its name.
    SetPanel(usize, Panel),
    /// A room added to the project's new map.
    AddRoom(MapRoom),
    /// A box given another role (`BoxRole`).
    Role(usize, BoxRole),
    /// A light placed by hand added.
    AddLight(Light),
    /// A kind of light fitting changed (`LightKind`).
    SetKind(LightKind),
    /// The level a room of the bake aims at, or (`None`) none.
    SetLevel(String, Option<f32>),
    /// A light placed by hand changed.
    SetLight(usize, Light),
    /// A lamp placed by hand added.
    AddLamp(Lamp),
    /// A lamp placed by hand changed.
    SetLamp(usize, Lamp),
    /// An ambient effect added.
    AddEffect(Effect),
    /// An ambient effect changed.
    SetEffect(usize, Effect),
    /// A door or trigger of another module's area (`Project::others`) led
    /// elsewhere.
    LinkOther {
        module: String,
        area: String,
        base: Option<Gff>,
        kind: Kind,
        index: usize,
        link: crate::template::Link,
    },
    /// A new trigger added to another module's area (`Project::others`).
    AddOther {
        module: String,
        area: String,
        base: Option<Gff>,
        template: String,
        /// Optional install `.utt` template for `template`, used when the
        /// template is not yet in `project.templates` so a linked trigger
        /// whose `.utt` has `Type != 1` can be forked with `Type = 1`
        /// (finding 29).
        trigger_template: Option<Gff>,
        position: [f32; 3],
        tag: String,
        link: crate::template::Link,
    },
    /// Another module's area given back to the install.
    DropOther(String),
    /// A template that no object of the area is made from (an item or the
    /// journal), put in or changed whole.
    SetTemplate {
        name: String,
        template: Box<Template>,
    },
    /// Such a template taken out of the project.
    DropTemplate(String),
    /// A template an object is made from, copied whole from another level
    /// of the game.
    ImportTemplate {
        name: String,
        template: Box<Template>,
    },
    /// A conversation of the project made.
    NewConversation {
        name: String,
        base: Option<Gff>,
    },
    /// A change to one of the project's conversations (`dialog::Edit`).
    Conversation(String, crate::dialog::Edit),
    /// A conversation taken out of the project.
    DropConversation(String),
    /// A trigger's or an encounter's outline.
    Outline(Target, Vec<[f32; 3]>),
    /// An encounter's spawn points.
    SpawnPoints(Target, Vec<([f32; 3], f32)>),
    /// The area's settings (`settings`).
    Area {
        change: crate::settings::AreaChange,
        base: Option<Gff>,
    },
    /// Sets or removes an unsaved script draft (`name` -> source), tracked
    /// in undo/redo so recovery, logic blocks, and skill-check drafts never
    /// bypass undo (finding 48).
    SetDraft(String, Option<String>),
    /// Replaces all unsaved script drafts in one undoable edit (finding 48).
    ReplaceDrafts(BTreeMap<String, String>),
    /// A compiled script that comes along with an object from another level
    /// of the game (`Project::brought`).
    BringScript {
        name: String,
        bytes: Vec<u8>,
    },
    /// Marks a quest tag as owned or edited by this project so saving
    /// writes it into `records/quests.rec.toml` (finding 68).
    MarkQuestOwned(String),
    /// Unmarks a quest tag as owned by this project (finding 68).
    UnmarkQuestOwned(String),
    /// Edits or replaces an entry from a lower mod (D19), writing a
    /// replacement of the same name into `Project::area_file`.
    PutLowerBox(CollisionBox),
    /// Removes an entry of `(kind, name)`, recording `remove = [...]` when
    /// the entry comes from a lower mod (D19).
    RemoveAreaEntry(EntryKind, String),
}

/// What a template change reads of the install: a template's bytes by
/// resref and type, and whether the install has a template of a name.
pub type Install<'a> = (
    &'a dyn Fn(&str, ResType) -> Option<Vec<u8>>,
    &'a dyn Fn(&str) -> bool,
);

/// The kinds of GIT object the editor moves, turns, copies and deletes.
pub const EDITABLE: [Kind; 8] = [
    Kind::Creature,
    Kind::Placeable,
    Kind::Door,
    Kind::Waypoint,
    Kind::Trigger,
    Kind::Sound,
    Kind::Encounter,
    Kind::Store,
];

/// The kinds `Edit::AddObject` makes, from a template of the install.
pub const ADDABLE: [Kind; 8] = [
    Kind::Creature,
    Kind::Placeable,
    Kind::Door,
    Kind::Waypoint,
    Kind::Trigger,
    Kind::Sound,
    Kind::Store,
    Kind::Encounter,
];

/// How many edits can be taken back. An older edit is forgotten.
pub const UNDO_STEPS: usize = 200;

/// How long after an edit of a run (`Editor::apply_run`) the next edit of
/// the same setting still joins it.
pub const RUN_GAP: std::time::Duration = std::time::Duration::from_secs(1);

/// The one who makes the changes of Studio's window.
pub const YOU: &str = "You";

/// Undo snapshot sharing unchanged parts via `Arc` (finding 36).
#[derive(Debug, Clone)]
struct State {
    id: u64,
    /// Who made the undo step between this state and the next one.
    by: Arc<str>,
    git: Arc<Gff>,
    area_file: Arc<AreaFile>,
    templates: BTreeMap<String, Arc<Template>>,
    own_quest_tags: Arc<BTreeSet<String>>,
    map: Option<Arc<MapFile>>,
    kinds: Arc<Vec<LightKind>>,
    levels: Arc<BTreeMap<String, f32>>,
    others: BTreeMap<String, Arc<OtherArea>>,
    are: Option<Arc<Gff>>,
    conversations: BTreeMap<String, Arc<Gff>>,
    drafts: BTreeMap<String, Arc<String>>,
    brought: Arc<BTreeMap<String, Vec<u8>>>,
    rest: Arc<Rest>,
    selected: Option<Target>,
    also: (Option<Target>, Vec<Target>),
}

/// What a project has besides the edited level, and what only a recovery
/// changes in one undo step.
#[derive(Debug, Clone)]
struct Rest {
    parked: BTreeMap<String, Level>,
    parked_levels: BTreeMap<String, BTreeMap<String, f32>>,
    cuts: BTreeMap<String, CutFile>,
}

impl Rest {
    fn of(project: &Project) -> Rest {
        Rest {
            parked: project.parked.clone(),
            parked_levels: project.parked_levels.clone(),
            cuts: project.cuts.clone(),
        }
    }

    fn put_into(self, project: &mut Project) {
        project.parked = self.parked;
        project.parked_levels = self.parked_levels;
        project.cuts = self.cuts;
    }
}

/// Tracks which fields or map keys of `Editor::project` / `Editor::drafts`
/// changed since `SnapshotCache` was last synced so unchanged entries share
/// `Arc` pointers in O(1) without deep structural `PartialEq` scans
/// (finding 36).
#[derive(Debug, Clone, Default)]
struct Dirty {
    git: bool,
    area_file: bool,
    own_quest_tags: bool,
    map: bool,
    kinds: bool,
    levels: bool,
    are: bool,
    templates_all: bool,
    templates_keys: BTreeSet<String>,
    others_all: bool,
    others_keys: BTreeSet<String>,
    conversations_all: bool,
    conversations_keys: BTreeSet<String>,
    drafts_all: bool,
    drafts_keys: BTreeSet<String>,
    rest: bool,
}

impl Dirty {
    fn mark_all(&mut self) {
        self.git = true;
        self.area_file = true;
        self.own_quest_tags = true;
        self.map = true;
        self.kinds = true;
        self.levels = true;
        self.are = true;
        self.templates_all = true;
        self.others_all = true;
        self.conversations_all = true;
        self.drafts_all = true;
        self.rest = true;
    }

    fn mark_target(&mut self, target: Target) {
        match target {
            Target::Object(..) => self.git = true,
            Target::Prop(_)
            | Target::Panel(_)
            | Target::Box(_)
            | Target::Light(_)
            | Target::Lamp(_)
            | Target::Effect(_)
            | Target::Sun => self.area_file = true,
            Target::Room(_) | Target::Entry => self.map = true,
            Target::Fitted(_) => {}
        }
    }
}

fn sync_map_cache<T: Clone>(
    cached: &mut BTreeMap<String, Arc<T>>,
    current: &BTreeMap<String, T>,
    dirty_all: bool,
    dirty_keys: &BTreeSet<String>,
) {
    if dirty_all {
        *cached = current
            .iter()
            .map(|(k, v)| (k.clone(), Arc::new(v.clone())))
            .collect();
        return;
    }
    for key in dirty_keys {
        match current.get(key) {
            Some(value) => {
                cached.insert(key.clone(), Arc::new(value.clone()));
            }
            None => {
                cached.remove(key);
            }
        }
    }
}

fn restore_map<T: Clone>(
    current: &mut BTreeMap<String, T>,
    cached: &BTreeMap<String, Arc<T>>,
    target: &BTreeMap<String, Arc<T>>,
    dirty_all: bool,
    dirty_keys: &BTreeSet<String>,
) {
    if dirty_all {
        *current = target
            .iter()
            .map(|(k, v)| (k.clone(), (**v).clone()))
            .collect();
        return;
    }
    current.retain(|k, _| target.contains_key(k));
    for (k, arc) in target {
        let same = !dirty_keys.contains(k)
            && cached
                .get(k)
                .is_some_and(|existing| Arc::ptr_eq(existing, arc));
        if !same {
            current.insert(k.clone(), (**arc).clone());
        }
    }
}

#[derive(Debug, Clone)]
struct SnapshotCache {
    git: Arc<Gff>,
    area_file: Arc<AreaFile>,
    templates: BTreeMap<String, Arc<Template>>,
    own_quest_tags: Arc<BTreeSet<String>>,
    map: Option<Arc<MapFile>>,
    kinds: Arc<Vec<LightKind>>,
    levels: Arc<BTreeMap<String, f32>>,
    others: BTreeMap<String, Arc<OtherArea>>,
    are: Option<Arc<Gff>>,
    conversations: BTreeMap<String, Arc<Gff>>,
    drafts: BTreeMap<String, Arc<String>>,
    rest: Arc<Rest>,
}

impl SnapshotCache {
    fn from_project(project: &Project, drafts: &BTreeMap<String, String>) -> SnapshotCache {
        SnapshotCache {
            git: Arc::new(project.git.clone()),
            area_file: Arc::new(project.area_file.clone()),
            templates: project
                .templates
                .iter()
                .map(|(k, v)| (k.clone(), Arc::new(v.clone())))
                .collect(),
            own_quest_tags: Arc::new(project.own_quest_tags.clone()),
            map: project.map.as_ref().map(|m| Arc::new(m.clone())),
            kinds: Arc::new(project.kinds.clone()),
            levels: Arc::new(project.levels.clone()),
            others: project
                .others
                .iter()
                .map(|(k, v)| (k.clone(), Arc::new(v.clone())))
                .collect(),
            are: project.are.as_ref().map(|a| Arc::new(a.clone())),
            conversations: project
                .conversations
                .iter()
                .map(|(k, v)| (k.clone(), Arc::new(v.clone())))
                .collect(),
            drafts: drafts
                .iter()
                .map(|(k, v)| (k.clone(), Arc::new(v.clone())))
                .collect(),
            rest: Arc::new(Rest::of(project)),
        }
    }
}

/// A project being edited.
pub struct Editor {
    pub project: Project,
    /// Unsaved script drafts (lowercase script name -> `.nss` text), stored
    /// in undo/redo history so recovery, logic blocks, and skill-check
    /// scripts all participate in Undo (finding 48).
    pub drafts: BTreeMap<String, String>,
    /// What is selected: the one whose details show and that the gizmo
    /// stands on when it is alone.
    pub selected: Option<Target>,
    /// What else is selected with it (`selection`).
    also: (Option<Target>, Vec<Target>),
    /// What the last paste added, to be selected with it.
    pasted: Vec<Target>,
    /// The area's sun as the game has it, and the middle of the level the
    /// sun is turned round. Not part of the project.
    pub game_sun: Option<Sun>,
    pub level_middle: [f32; 3],
    /// The lights the game places itself, as the view last drew them.
    pub seen_lights: Vec<(Light, String)>,
    /// Whether each of `seen_lights` is from a fitting on a placeable.
    pub seen_on_placeable: Vec<bool>,
    /// Who makes the changes now: [`YOU`], or the name of an AI.
    actor: Arc<str>,
    undo: VecDeque<State>,
    redo: Vec<State>,
    /// Pre-batch snapshots pinned while an undo batch is open, keyed by
    /// `State::id`, storing `(snapshot, edits_applied)`.
    batch_pins: BTreeMap<u64, (State, usize)>,
    cache: SnapshotCache,
    dirty: Dirty,
    /// The run of edits the last edit belongs to, if made by `apply_run`.
    run: Option<(String, u64, std::time::Duration)>,
    /// Counts every change of the project (edits, undos, redos).
    changes: u64,
    /// Which state of the project this is.
    state_id: u64,
    /// `state_id` when the project was last saved or opened.
    saved: u64,
    /// Whether the last save left a file alone. The project then stays unsaved,
    /// also when each edit of it is on the disk.
    incomplete: bool,
}

impl Editor {
    pub fn new(project: Project) -> Editor {
        let drafts = BTreeMap::new();
        let cache = SnapshotCache::from_project(&project, &drafts);
        Editor {
            project,
            drafts,
            selected: None,
            also: (None, Vec::new()),
            pasted: Vec::new(),
            game_sun: None,
            level_middle: [0.0; 3],
            seen_lights: Vec::new(),
            seen_on_placeable: Vec::new(),
            actor: Arc::from(YOU),
            undo: VecDeque::new(),
            redo: Vec::new(),
            batch_pins: BTreeMap::new(),
            cache,
            dirty: Dirty::default(),
            run: None,
            changes: 0,
            state_id: 0,
            saved: 0,
            incomplete: false,
        }
    }

    /// The GIT's objects (`git::entries`).
    pub fn entries(&self) -> Vec<Entry> {
        git::entries(&self.project.git)
    }

    /// The GIT entry `kind` `index`, if there is one.
    pub fn entry(&self, kind: Kind, index: usize) -> Option<Entry> {
        git::entry_at(&self.project.git, kind, index)
    }

    /// Where the target stands and how it faces (degrees), if it exists.
    pub fn placement(&self, target: Target) -> Option<([f32; 3], f32)> {
        match target {
            Target::Object(kind, index) => self
                .entry(kind, index)
                .map(|entry| (entry.position, entry.facing)),
            Target::Prop(at) => self
                .project
                .area_file
                .props
                .get(at)
                .map(|prop| (prop.position, prop.yaw)),
            Target::Panel(at) => self
                .project
                .area_file
                .panels
                .get(at)
                .map(|panel| (panel.position, panel.yaw)),
            Target::Box(at) => self
                .project
                .area_file
                .boxes
                .get(at)
                .map(|shape| (shape.centre, shape.yaw)),
            Target::Room(at) => self
                .project
                .map
                .as_ref()
                .and_then(|map| map.rooms.get(at))
                .map(|room| (room.position, room.yaw)),
            Target::Entry => self
                .project
                .map
                .as_ref()
                .map(|map| (map.entry, map.entry_facing)),
            Target::Light(at) => self
                .project
                .area_file
                .lights
                .get(at)
                .map(|light| (light.at, aim_facing(light.aim))),
            Target::Fitted(at) => self
                .seen_lights
                .get(at)
                .map(|(light, _)| (light.at, aim_facing(light.aim))),
            Target::Sun => self
                .sun()
                .map(|sun| (self.level_middle, sun_seen_from(&sun, self.level_middle).0)),
            Target::Lamp(at) => self
                .project
                .area_file
                .lamps
                .get(at)
                .map(|lamp| (lamp.at, lamp.yaw)),
            Target::Effect(at) => self
                .project
                .area_file
                .effects
                .get(at)
                .map(|effect| (effect.at, effect.yaw)),
        }
    }

    /// How many changes there have been since the editor opened.
    pub fn changes(&self) -> u64 {
        self.changes
    }

    /// Current state identifier (used by agent-link batches per finding 47).
    pub fn state_id(&self) -> u64 {
        self.state_id
    }

    /// Says who makes the changes from now on.
    pub fn set_actor(&mut self, actor: &str) {
        if *self.actor != *actor {
            self.actor = Arc::from(actor);
        }
    }

    /// Who made the last undo step, which [`Editor::undo`] would take back.
    pub fn last_by(&self) -> Option<&str> {
        self.undo.back().map(|state| &*state.by)
    }

    /// Who made the undo step that [`Editor::redo`] would make again.
    pub fn undone_by(&self) -> Option<&str> {
        self.redo.last().map(|state| &*state.by)
    }

    /// Whether the next edit can join the last undo step. An edit never joins
    /// the step of somebody else.
    fn can_join(&self) -> bool {
        self.last_by() == Some(&*self.actor)
    }

    /// Whether the mod's folder does not have the whole project yet.
    pub fn unsaved(&self) -> bool {
        self.state_id != self.saved || self.incomplete
    }

    /// Returns true when the last two undo snapshots share the exact same
    /// `Arc` allocation for template `name` (finding 36 verification).
    pub fn undo_template_arc_shared(&self, name: &str) -> bool {
        let len = self.undo.len();
        if len < 2 {
            return false;
        }
        let lower = name.to_ascii_lowercase();
        match (
            self.undo[len - 2].templates.get(&lower),
            self.undo[len - 1].templates.get(&lower),
        ) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }

    fn changed(&mut self) {
        self.changes += 1;
        self.state_id = self.changes;
    }

    /// Pins the current snapshot as the start of an undo batch so even a batch
    /// exceeding `UNDO_STEPS` edits collapses into one undo step when
    /// [`Editor::join_undo_since_id`] is called.
    pub fn begin_batch_undo(&mut self) -> u64 {
        let id = self.state_id;
        let snapshot = self.state();
        self.batch_pins.entry(id).or_insert((snapshot, 0));
        id
    }

    fn keep(&mut self, before: State) {
        for (_, count) in self.batch_pins.values_mut() {
            *count += 1;
        }
        self.undo.push_back(before);
        if self.undo.len() > UNDO_STEPS {
            let drop_idx = self
                .batch_pins
                .keys()
                .filter_map(|start_id| self.undo.iter().position(|s| s.id == *start_id))
                .min()
                .filter(|&pos| pos + 1 < self.undo.len())
                .map(|pos| pos + 1)
                .unwrap_or(0);
            self.undo.remove(drop_idx);
        }
    }

    pub fn undo_depth(&self) -> usize {
        self.undo.len()
    }

    pub fn redo_depth(&self) -> usize {
        self.redo.len()
    }

    /// Marks every cached snapshot field dirty so direct mutations to
    /// `self.project` or `self.drafts` made outside `Editor` methods are picked
    /// up by the next undo snapshot.
    pub fn invalidate_snapshot_cache(&mut self) {
        self.dirty.mark_all();
    }

    fn sync_cache(&mut self) {
        let dirty = std::mem::take(&mut self.dirty);
        if dirty.git {
            self.cache.git = Arc::new(self.project.git.clone());
        }
        if dirty.area_file {
            self.cache.area_file = Arc::new(self.project.area_file.clone());
        }
        if dirty.own_quest_tags {
            self.cache.own_quest_tags = Arc::new(self.project.own_quest_tags.clone());
        }
        if dirty.map {
            self.cache.map = self.project.map.as_ref().map(|m| Arc::new(m.clone()));
        }
        if dirty.kinds {
            self.cache.kinds = Arc::new(self.project.kinds.clone());
        }
        if dirty.levels {
            self.cache.levels = Arc::new(self.project.levels.clone());
        }
        if dirty.are {
            self.cache.are = self.project.are.as_ref().map(|a| Arc::new(a.clone()));
        }
        sync_map_cache(
            &mut self.cache.templates,
            &self.project.templates,
            dirty.templates_all,
            &dirty.templates_keys,
        );
        sync_map_cache(
            &mut self.cache.others,
            &self.project.others,
            dirty.others_all,
            &dirty.others_keys,
        );
        sync_map_cache(
            &mut self.cache.conversations,
            &self.project.conversations,
            dirty.conversations_all,
            &dirty.conversations_keys,
        );
        sync_map_cache(
            &mut self.cache.drafts,
            &self.drafts,
            dirty.drafts_all,
            &dirty.drafts_keys,
        );
        if dirty.rest {
            self.cache.rest = Arc::new(Rest::of(&self.project));
        }
    }

    fn state(&mut self) -> State {
        self.sync_cache();
        State {
            id: self.state_id,
            by: Arc::clone(&self.actor),
            git: Arc::clone(&self.cache.git),
            area_file: Arc::clone(&self.cache.area_file),
            templates: self.cache.templates.clone(),
            own_quest_tags: Arc::clone(&self.cache.own_quest_tags),
            map: self.cache.map.clone(),
            kinds: Arc::clone(&self.cache.kinds),
            levels: Arc::clone(&self.cache.levels),
            others: self.cache.others.clone(),
            are: self.cache.are.clone(),
            conversations: self.cache.conversations.clone(),
            drafts: self.cache.drafts.clone(),
            brought: Arc::clone(&self.project.brought),
            rest: Arc::clone(&self.cache.rest),
            selected: self.selected,
            also: self.also.clone(),
        }
    }

    /// The area's sun: the project's effective sun, else the game's.
    pub fn sun(&self) -> Option<Sun> {
        self.project
            .effective_area()
            .sun
            .or_else(|| self.game_sun.clone())
    }

    /// Everything selected, the selected one first.
    pub fn selection(&self) -> Vec<Target> {
        let mut all: Vec<Target> = self.selected.into_iter().collect();
        if self.also.0 == self.selected {
            for target in &self.also.1 {
                if !all.contains(target) {
                    all.push(*target);
                }
            }
        }
        all
    }

    pub fn kept_selection(&self) -> (Option<Target>, (Option<Target>, Vec<Target>)) {
        (self.selected, self.also.clone())
    }

    pub fn set_selection(&mut self, kept: (Option<Target>, (Option<Target>, Vec<Target>))) {
        self.selected = kept.0;
        self.also = kept.1;
    }

    pub fn select(&mut self, target: Option<Target>, adding: bool) {
        if !adding {
            self.selected = target;
            self.also = (None, Vec::new());
            return;
        }
        let Some(target) = target else {
            return;
        };
        let mut all = self.selection();
        if let Some(at) = all.iter().position(|had| *had == target) {
            all.remove(at);
        } else {
            all.insert(0, target);
        }
        self.select_all(all);
    }

    pub fn select_all(&mut self, all: Vec<Target>) {
        let mut all = all.into_iter();
        self.selected = all.next();
        self.also = (self.selected, all.collect());
    }

    fn moves(target: Target) -> bool {
        Self::editable(target).is_ok() && target != Target::Sun
    }

    pub fn selection_centre(&self) -> Option<[f32; 3]> {
        let all = self.selection();
        let any_moves = all.iter().any(|target| Self::moves(*target));
        let places: Vec<[f32; 3]> = (all.into_iter())
            .filter(|target| !any_moves || Self::moves(*target))
            .filter_map(|target| self.placement(target))
            .map(|(at, _)| at)
            .collect();
        if places.is_empty() {
            return None;
        }
        let count = places.len() as f32;
        Some(std::array::from_fn(|axis| {
            places.iter().map(|at| at[axis]).sum::<f32>() / count
        }))
    }

    pub fn moves_by(&self, by: [f32; 3]) -> Vec<Edit> {
        (self.selection().into_iter())
            .filter(|target| Self::moves(*target))
            .filter_map(|target| {
                let (at, _) = self.placement(target)?;
                Some(Edit::Move(
                    target,
                    std::array::from_fn(|axis| at[axis] + by[axis]),
                ))
            })
            .collect()
    }

    pub fn turns_round(&self, centre: [f32; 3], degrees: f32, (sin, cos): (f32, f32)) -> Vec<Edit> {
        let mut edits = Vec::new();
        for target in self.selection() {
            if Self::editable(target).is_err() {
                continue;
            }
            let Some((at, facing)) = self.placement(target) else {
                continue;
            };
            let (x, y) = (at[0] - centre[0], at[1] - centre[1]);
            let moved = [
                centre[0] + cos * x - sin * y,
                centre[1] + sin * x + cos * y,
                at[2],
            ];
            if target != Target::Sun {
                edits.push(Edit::Move(target, moved));
            }
            if !matches!(target, Target::Object(Kind::Trigger | Kind::Encounter, _)) {
                edits.push(Edit::Turn(target, facing + degrees));
            }
        }
        edits
    }

    pub fn duplicates(&self) -> Vec<Edit> {
        (self.selection().into_iter())
            .filter(|target| {
                Self::editable(*target).is_ok() && !matches!(target, Target::Entry | Target::Sun)
            })
            .map(Edit::Duplicate)
            .collect()
    }

    pub fn deletes(&self) -> Vec<Edit> {
        let index = |target: &Target| match target {
            Target::Object(_, at)
            | Target::Prop(at)
            | Target::Panel(at)
            | Target::Box(at)
            | Target::Room(at)
            | Target::Light(at)
            | Target::Fitted(at)
            | Target::Lamp(at)
            | Target::Effect(at) => *at,
            Target::Entry | Target::Sun => 0,
        };
        let mut all: Vec<Target> = (self.selection().into_iter())
            .filter(|target| {
                Self::editable(*target).is_ok() && !matches!(target, Target::Entry | Target::Sun)
            })
            .collect();
        all.sort_by_key(|target| std::cmp::Reverse(index(target)));
        all.into_iter().map(Edit::Delete).collect()
    }

    pub fn apply_many(&mut self, edits: Vec<Edit>) -> Result<(), String> {
        let before = self.state();
        match self.change_many(edits) {
            Ok(()) => {
                self.keep(before);
                self.redo.clear();
                self.changed();
                Ok(())
            }
            Err(why) => {
                self.restore_quietly(before);
                Err(why)
            }
        }
    }

    pub fn apply_many_continuing(&mut self, edits: Vec<Edit>) -> Result<(), String> {
        if !self.can_join() {
            return self.apply_many(edits);
        }
        let before = self.state();
        match self.change_many(edits) {
            Ok(()) => {
                self.redo.clear();
                self.changed();
                Ok(())
            }
            Err(why) => {
                self.restore_quietly(before);
                Err(why)
            }
        }
    }

    fn change_many(&mut self, edits: Vec<Edit>) -> Result<(), String> {
        if edits.is_empty() {
            return Err("nothing selected can be changed so".into());
        }
        let was = self.selection();
        let mut chosen = Vec::new();
        for edit in edits {
            if let Some(target) = self.change(edit)?
                && !chosen.contains(&target)
            {
                chosen.push(target);
            }
        }
        if chosen.is_empty() {
            self.select_all(Vec::new());
        } else if chosen.iter().all(|target| was.contains(target)) {
            self.select_all(was);
        } else {
            self.select_all(chosen);
        }
        Ok(())
    }

    fn restore(&mut self, state: State) {
        self.apply_state_fields(&state);
        self.changes += 1;
        self.state_id = state.id;
    }

    pub fn apply(&mut self, edit: Edit) -> Result<(), String> {
        let before = self.state();
        match self.change(edit) {
            Ok(selected) => {
                self.keep(before);
                self.redo.clear();
                self.selected = selected;
                let pasted = std::mem::take(&mut self.pasted);
                if pasted.len() > 1 {
                    self.select_all(pasted);
                }
                self.changed();
                Ok(())
            }
            Err(why) => {
                self.restore_quietly(before);
                Err(why)
            }
        }
    }

    fn restore_quietly(&mut self, state: State) {
        self.apply_state_fields(&state);
    }

    fn apply_state_fields(&mut self, state: &State) {
        let dirty = std::mem::take(&mut self.dirty);
        if dirty.git || !Arc::ptr_eq(&self.cache.git, &state.git) {
            self.project.git = (*state.git).clone();
        }
        if dirty.area_file || !Arc::ptr_eq(&self.cache.area_file, &state.area_file) {
            self.project.area_file = (*state.area_file).clone();
        }
        restore_map(
            &mut self.project.templates,
            &self.cache.templates,
            &state.templates,
            dirty.templates_all,
            &dirty.templates_keys,
        );
        if dirty.own_quest_tags || !Arc::ptr_eq(&self.cache.own_quest_tags, &state.own_quest_tags) {
            self.project.own_quest_tags = (*state.own_quest_tags).clone();
        }
        let same_map = match (&self.cache.map, &state.map) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if dirty.map || !same_map {
            self.project.map = state.map.as_deref().cloned();
        }
        if dirty.kinds || !Arc::ptr_eq(&self.cache.kinds, &state.kinds) {
            self.project.kinds = (*state.kinds).clone();
        }
        if dirty.levels || !Arc::ptr_eq(&self.cache.levels, &state.levels) {
            self.project.levels = (*state.levels).clone();
        }
        restore_map(
            &mut self.project.others,
            &self.cache.others,
            &state.others,
            dirty.others_all,
            &dirty.others_keys,
        );
        let same_are = match (&self.cache.are, &state.are) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if dirty.are || !same_are {
            self.project.are = state.are.as_deref().cloned();
        }
        restore_map(
            &mut self.project.conversations,
            &self.cache.conversations,
            &state.conversations,
            dirty.conversations_all,
            &dirty.conversations_keys,
        );
        restore_map(
            &mut self.drafts,
            &self.cache.drafts,
            &state.drafts,
            dirty.drafts_all,
            &dirty.drafts_keys,
        );
        self.project.brought = Arc::clone(&state.brought);
        if dirty.rest || !Arc::ptr_eq(&self.cache.rest, &state.rest) {
            (*state.rest).clone().put_into(&mut self.project);
        }
        self.selected = state.selected;
        self.also = state.also.clone();
        // Refresh cache pointers directly from the restored snapshot so
        // subsequent edits keep sharing Arcs without reallocating.
        self.cache.git = Arc::clone(&state.git);
        self.cache.area_file = Arc::clone(&state.area_file);
        self.cache.templates = state.templates.clone();
        self.cache.own_quest_tags = Arc::clone(&state.own_quest_tags);
        self.cache.map = state.map.clone();
        self.cache.kinds = Arc::clone(&state.kinds);
        self.cache.levels = Arc::clone(&state.levels);
        self.cache.rest = Arc::clone(&state.rest);
        self.cache.others = state.others.clone();
        self.cache.are = state.are.clone();
        self.cache.conversations = state.conversations.clone();
        self.cache.drafts = state.drafts.clone();
    }

    fn object_lists(&self) -> impl Iterator<Item = &Gff> {
        std::iter::once(&self.project.git)
            .chain(self.project.parked.values().map(|level| &level.git))
            .chain(self.project.others.values().map(|other| &other.git))
    }

    /// Collects all creature `.utc` resrefs referenced by `CreatureList` in
    /// every `ResType::UTE` encounter template stored in `self.project.templates`
    /// (finding 5).
    fn encounter_creature_refs(&self) -> Vec<String> {
        let mut refs = Vec::new();
        for made in self.project.templates.values() {
            if made.restype != ResType::UTE {
                continue;
            }
            for creature in made.gff.root.list("CreatureList") {
                if let Some(resref) = creature.resref("ResRef")
                    && !resref.is_empty()
                {
                    refs.push(resref.to_ascii_lowercase());
                }
            }
        }
        refs
    }

    /// Counts how many GIT objects AND encounter `CreatureList` entries use
    /// template `resref` (finding 5).
    pub fn users(&self, resref: &str) -> usize {
        let direct = self
            .object_lists()
            .flat_map(git::entries)
            .filter(|entry| entry.template.eq_ignore_ascii_case(resref))
            .count();
        let in_encounters = self
            .encounter_creature_refs()
            .into_iter()
            .filter(|name| name.eq_ignore_ascii_case(resref))
            .count();
        direct + in_encounters
    }

    pub fn change_template(
        &mut self,
        target: Target,
        change: &crate::template::Change,
        (read, taken): Install<'_>,
    ) -> Result<(), String> {
        let before = self.state();
        match self.change_template_in(target, change, (read, taken)) {
            Ok(()) => {
                self.keep(before);
                self.redo.clear();
                self.selected = Some(target);
                self.changed();
                Ok(())
            }
            Err(why) => {
                self.restore_quietly(before);
                Err(why)
            }
        }
    }

    /// Ensures `target` (at `kind`, `index`) has its own project template of
    /// `restype` (forking if shared or read from install) and returns its
    /// lowercase resref.
    fn fork_or_own_template(
        &mut self,
        kind: Kind,
        index: usize,
        restype: ResType,
        (read, taken): Install<'_>,
    ) -> Result<String, String> {
        use crate::template;
        let entry = self
            .entry(kind, index)
            .ok_or_else(|| format!("{:?} does not exist", Target::Object(kind, index)))?;
        let key = entry.template.to_ascii_lowercase();
        if let Some(made) = self.project.templates.get(&key)
            && made.restype != restype
        {
            return Err(Self::other_kind(&key, made.restype));
        }
        let own = self.project.templates.contains_key(&key) && self.users(&key) == 1;
        if own {
            return Ok(key);
        }
        let (gff, from) = match self.project.templates.get(&key) {
            Some(made) => (made.gff.clone(), made.from.clone()),
            None => {
                let bytes = read(&key, restype)
                    .ok_or_else(|| format!("the template {key} does not read"))?;
                let gff = Gff::parse(&bytes).map_err(|error| format!("{key}: {error}"))?;
                (gff, key.clone())
            }
        };
        let templates = &self.project.templates;
        let name = template::fresh_name(&from, |cand| templates.contains_key(cand) || taken(cand));
        self.project
            .templates
            .insert(name.clone(), Template { restype, from, gff });
        self.dirty.templates_keys.insert(name.clone());
        git::set_template(&mut self.project.git, kind, index, &name);
        self.dirty.git = true;
        Ok(name)
    }

    /// Drops project object templates no longer referenced by any GIT entry
    /// or encounter `CreatureList` (finding 5).
    fn gc_unused_templates(&mut self) {
        let mut used: BTreeSet<String> = self
            .object_lists()
            .flat_map(git::entries)
            .map(|entry| entry.template.to_ascii_lowercase())
            .collect();
        // Finding 5 (blocker): include transitive `.utc` creature templates
        // referenced by every used `.ute` encounter template.
        let mut encounter_creatures = BTreeSet::new();
        for (name, made) in &self.project.templates {
            if made.restype == ResType::UTE && used.contains(name) {
                for creature in made.gff.root.list("CreatureList") {
                    if let Some(resref) = creature.resref("ResRef")
                        && !resref.is_empty()
                    {
                        encounter_creatures.insert(resref.to_ascii_lowercase());
                    }
                }
            }
        }
        used.extend(encounter_creatures);
        let dropped: Vec<String> = self
            .project
            .templates
            .iter()
            .filter(|(name, made)| {
                !used.contains(*name) && crate::template::of_objects(made.restype)
            })
            .map(|(name, _)| name.clone())
            .collect();
        for name in dropped {
            self.project.templates.remove(&name);
            self.dirty.templates_keys.insert(name);
        }
    }

    fn change_template_in(
        &mut self,
        target: Target,
        change: &crate::template::Change,
        (read, taken): Install<'_>,
    ) -> Result<(), String> {
        use crate::template;
        let Target::Object(kind, index) = target else {
            return Err("only an object of the area has a template".into());
        };
        let entry = self
            .entry(kind, index)
            .ok_or_else(|| format!("{target:?} does not exist"))?;
        let is_tsl = self.project.game.eq_ignore_ascii_case("tsl");

        // Handle entry-level edits and dual GIT+template sync (findings 28, 29, 33).
        match change {
            template::Change::Link(link) => {
                if !matches!(kind, Kind::Door | Kind::Trigger) {
                    return Err("only a door or a trigger leads somewhere".into());
                }
                let item = git::item(&self.project.git, kind, index)
                    .ok_or_else(|| format!("{target:?} does not exist"))?;
                let mut item = item.clone();
                template::apply_entry_for_game(&mut item, change, is_tsl)?;
                self.dirty.git = true;
                for field in item.fields {
                    let label = String::from_utf8_lossy(&field.label).into_owned();
                    git::set_entry_field(&mut self.project.git, kind, index, &label, field.value);
                }
                // Finding 29: when linking a trigger, ensure its `.utt` has Type = 1
                // (transition) whenever the `.utt` template is available.
                if kind == Kind::Trigger && link.leads() {
                    let key = entry.template.to_ascii_lowercase();
                    let current_type = self
                        .project
                        .templates
                        .get(&key)
                        .and_then(|made| template::trigger_type(&made.gff))
                        .or_else(|| {
                            read(&key, ResType::UTT)
                                .and_then(|bytes| Gff::parse(&bytes).ok())
                                .and_then(|gff| template::trigger_type(&gff))
                        });
                    if current_type.is_some_and(|kind_id| kind_id != 1) {
                        let resref =
                            self.fork_or_own_template(kind, index, ResType::UTT, (read, taken))?;
                        if let Some(made) = self.project.templates.get_mut(&resref) {
                            template::set_trigger_type(&mut made.gff, 1);
                            self.dirty.templates_keys.insert(resref);
                        }
                        self.gc_unused_templates();
                    }
                }
                return Ok(());
            }
            template::Change::Tag(_) if template::tag_in_entry(kind) => {
                // Write Tag to the GIT entry first.
                let item = git::item(&self.project.git, kind, index)
                    .ok_or_else(|| format!("{target:?} does not exist"))?;
                let mut item = item.clone();
                template::apply_entry_for_game(&mut item, change, is_tsl)?;
                self.dirty.git = true;
                for field in item.fields {
                    let label = String::from_utf8_lossy(&field.label).into_owned();
                    git::set_entry_field(&mut self.project.git, kind, index, &label, field.value);
                }
                // Finding 29: also fork and write Tag into `.utt` for triggers
                // and `.utd` for doors (especially K1 doors, where the game
                // reads the tag from `.utd`) whenever the template is available.
                if let Some(restype) = template::restype(kind) {
                    let key = entry.template.to_ascii_lowercase();
                    let template_available =
                        self.project.templates.contains_key(&key) || read(&key, restype).is_some();
                    if template_available {
                        let resref =
                            self.fork_or_own_template(kind, index, restype, (read, taken))?;
                        self.dirty.templates_keys.insert(resref.clone());
                        let made = self
                            .project
                            .templates
                            .get_mut(&resref)
                            .expect("made above or found");
                        template::apply(&mut made.gff, restype, change)?;
                        self.gc_unused_templates();
                    }
                }
                return Ok(());
            }
            template::Change::Field(_) if kind == Kind::Door => {
                // Finding 33: write door lock/HP numbers to GIT entry (setting
                // OpenLockDiff = 4 alongside OpenLockDC for TSL).
                let item = git::item(&self.project.git, kind, index)
                    .ok_or_else(|| format!("{target:?} does not exist"))?;
                let mut item = item.clone();
                template::apply_entry_for_game(&mut item, change, is_tsl)?;
                self.dirty.git = true;
                for field in item.fields {
                    let label = String::from_utf8_lossy(&field.label).into_owned();
                    git::set_entry_field(&mut self.project.git, kind, index, &label, field.value);
                }
                return Ok(());
            }
            _ if template::whole(kind) => {
                let item = git::item(&self.project.git, kind, index)
                    .ok_or_else(|| format!("{target:?} does not exist"))?;
                let mut item = item.clone();
                template::apply_entry_for_game(&mut item, change, is_tsl)?;
                self.dirty.git = true;
                for field in item.fields {
                    let label = String::from_utf8_lossy(&field.label).into_owned();
                    git::set_entry_field(&mut self.project.git, kind, index, &label, field.value);
                }
                return Ok(());
            }
            _ => {}
        }

        // Template-backed edits (including Kind::Door Change::Script -> `.utd`
        // per finding 28!).
        let restype = template::restype(kind).ok_or("this object has no template")?;
        let resref = self.fork_or_own_template(kind, index, restype, (read, taken))?;
        self.dirty.templates_keys.insert(resref.clone());
        let made = self
            .project
            .templates
            .get_mut(&resref)
            .expect("made above or found");
        template::apply(&mut made.gff, restype, change)?;
        self.gc_unused_templates();
        Ok(())
    }

    fn other_kind(name: &str, had: ResType) -> String {
        format!(
            "the project already has {name}.{}, and keeps one template of a name: use another name",
            crate::template::extension(had)
        )
    }

    fn not_a_level(&self, area: &str) -> Result<(), String> {
        let level =
            (self.project.parked.iter()).find(|(_, level)| level.area.eq_ignore_ascii_case(area));
        match level {
            Some((module, _)) => Err(format!(
                "{area} is the area of the project's level {module}: open that level to change its doors and triggers"
            )),
            None => Ok(()),
        }
    }

    fn editable(target: Target) -> Result<(), String> {
        match target {
            Target::Fitted(_) => {
                Err("Fitted lights are read-only; duplicate as a placed light to edit.".into())
            }
            Target::Object(kind, _) if !EDITABLE.contains(&kind) => {
                Err(format!("a {kind:?} cannot be changed in the editor"))
            }
            _ => Ok(()),
        }
    }

    fn mark_edit_dirty(&mut self, edit: &Edit) {
        match edit {
            Edit::Move(target, _)
            | Edit::Turn(target, _)
            | Edit::Duplicate(target)
            | Edit::Delete(target) => {
                self.dirty.mark_target(*target);
                // The rooms' echoes are kept in the ARE, by the rooms' names,
                // which go by their places.
                if matches!(edit, Edit::Duplicate(_) | Edit::Delete(_))
                    && matches!(target, Target::Room(_))
                {
                    self.dirty.are = true;
                }
            }
            Edit::AddObject { .. } | Edit::Outline(..) | Edit::SpawnPoints(..) => {
                self.dirty.git = true;
            }
            Edit::AddProp(_)
            | Edit::AddPanel(_)
            | Edit::SetProp(..)
            | Edit::SetPanel(..)
            | Edit::SetSun(_)
            | Edit::SetOwnLights(_)
            | Edit::AddLink(_)
            | Edit::RemoveLink(_)
            | Edit::AddBox(_)
            | Edit::Resize(..)
            | Edit::Scale(..)
            | Edit::ScalePanel(..)
            | Edit::AddLight(_)
            | Edit::AddLamp(_)
            | Edit::SetLamp(..)
            | Edit::AddEffect(_)
            | Edit::SetEffect(..)
            | Edit::SetLight(..)
            | Edit::Role(..)
            | Edit::PutLowerBox(_)
            | Edit::RemoveAreaEntry(..) => {
                self.dirty.area_file = true;
            }
            Edit::AddRoom(_) => {
                self.dirty.map = true;
            }
            Edit::SetLevel(..) => {
                self.dirty.levels = true;
            }
            Edit::SetKind(_) => {
                self.dirty.kinds = true;
            }
            Edit::MarkQuestOwned(_) | Edit::UnmarkQuestOwned(_) => {
                self.dirty.own_quest_tags = true;
            }
            Edit::LinkOther { area, .. } | Edit::AddOther { area, .. } | Edit::DropOther(area) => {
                self.dirty.others_keys.insert(area.to_ascii_lowercase());
            }
            Edit::SetTemplate { name, .. }
            | Edit::ImportTemplate { name, .. }
            | Edit::DropTemplate(name) => {
                self.dirty.templates_keys.insert(name.to_ascii_lowercase());
            }
            Edit::NewConversation { name, .. }
            | Edit::Conversation(name, _)
            | Edit::DropConversation(name) => {
                self.dirty
                    .conversations_keys
                    .insert(name.to_ascii_lowercase());
            }
            Edit::Area { change, .. } => match change {
                crate::settings::AreaChange::Property(..) => self.dirty.git = true,
                crate::settings::AreaChange::Are(..)
                | crate::settings::AreaChange::RoomAcoustics(..) => self.dirty.are = true,
                crate::settings::AreaChange::DryRoom(..) => {
                    if self.project.map.is_some() {
                        self.dirty.map = true;
                    } else {
                        self.dirty.are = true;
                    }
                }
                crate::settings::AreaChange::ModuleScript(..)
                | crate::settings::AreaChange::JaSky(..) => self.dirty.map = true,
            },
            Edit::SetDraft(name, _) => {
                self.dirty.drafts_keys.insert(name.to_ascii_lowercase());
            }
            Edit::ReplaceDrafts(_) => {
                self.dirty.drafts_all = true;
            }
            // The snapshots and the project use the same map of these scripts.
            Edit::BringScript { .. } => {}
            Edit::Paste { clip, .. } => {
                if !clip.entries.is_empty() {
                    self.dirty.git = true;
                }
                if !crate::project::area_is_empty(&clip.area) {
                    self.dirty.area_file = true;
                }
            }
        }
    }

    fn change(&mut self, edit: Edit) -> Result<Option<Target>, String> {
        let missing = |target: Target| format!("{target:?} does not exist");
        self.mark_edit_dirty(&edit);

        match edit {
            Edit::Move(target, to) => {
                Self::editable(target)?;
                if target == Target::Sun {
                    return Err("Adjust sun Azimuth and Elevation instead of moving it.".into());
                }
                if !to.iter().all(|value| value.is_finite()) {
                    return Err("a position must be finite".into());
                }
                let moved = match target {
                    Target::Object(kind, index) => {
                        git::set_position(&mut self.project.git, kind, index, to)
                    }
                    Target::Prop(at) => self
                        .project
                        .area_file
                        .props
                        .get_mut(at)
                        .map(|p| p.position = to)
                        .is_some(),
                    Target::Panel(at) => self
                        .project
                        .area_file
                        .panels
                        .get_mut(at)
                        .map(|p| p.position = to)
                        .is_some(),
                    Target::Box(at) => self
                        .project
                        .area_file
                        .boxes
                        .get_mut(at)
                        .map(|b| b.centre = to)
                        .is_some(),
                    Target::Room(at) => rooms(&mut self.project.map)?
                        .get_mut(at)
                        .map(|room| room.position = to)
                        .is_some(),
                    Target::Entry => self
                        .project
                        .map
                        .as_mut()
                        .map(|map| map.entry = to)
                        .is_some(),
                    Target::Light(at) => self
                        .project
                        .area_file
                        .lights
                        .get_mut(at)
                        .map(|l| l.at = to)
                        .is_some(),
                    Target::Lamp(at) => self
                        .project
                        .area_file
                        .lamps
                        .get_mut(at)
                        .map(|l| l.at = to)
                        .is_some(),
                    Target::Effect(at) => self
                        .project
                        .area_file
                        .effects
                        .get_mut(at)
                        .map(|e| e.at = to)
                        .is_some(),
                    Target::Fitted(_) | Target::Sun => false,
                };
                moved.then_some(Some(target)).ok_or_else(|| missing(target))
            }
            Edit::Turn(target, degrees) => {
                Self::editable(target)?;
                if let Target::Object(Kind::Trigger | Kind::Encounter, _) = target {
                    return Err("Trigger and encounter polygons cannot be rotated.".into());
                }
                if !degrees.is_finite() {
                    return Err("a facing must be finite".into());
                }
                let degrees = degrees.rem_euclid(360.0);
                let turned = match target {
                    Target::Sun => {
                        let middle = self.level_middle;
                        match self.sun() {
                            Some(sun) => {
                                let (_, height, distance) = sun_seen_from(&sun, middle);
                                let next = sun_placed(
                                    &sun,
                                    middle,
                                    (degrees, height, distance),
                                    &collision::trig::sin_cos_deg,
                                );
                                self.project.set_sun(Some(next));
                                true
                            }
                            None => false,
                        }
                    }
                    Target::Object(kind, index) => {
                        git::set_facing(&mut self.project.git, kind, index, degrees)
                    }
                    Target::Prop(at) => self
                        .project
                        .area_file
                        .props
                        .get_mut(at)
                        .map(|p| p.yaw = degrees)
                        .is_some(),
                    Target::Panel(at) => self
                        .project
                        .area_file
                        .panels
                        .get_mut(at)
                        .map(|p| p.yaw = degrees)
                        .is_some(),
                    Target::Box(at) => self
                        .project
                        .area_file
                        .boxes
                        .get_mut(at)
                        .map(|b| b.yaw = degrees)
                        .is_some(),
                    Target::Lamp(at) => self
                        .project
                        .area_file
                        .lamps
                        .get_mut(at)
                        .map(|l| l.yaw = degrees)
                        .is_some(),
                    Target::Effect(at) => self
                        .project
                        .area_file
                        .effects
                        .get_mut(at)
                        .map(|e| e.yaw = degrees)
                        .is_some(),
                    Target::Room(at) => self
                        .project
                        .map
                        .as_mut()
                        .and_then(|map| map.rooms.get_mut(at))
                        .map(|room| room.yaw = degrees)
                        .is_some(),
                    Target::Fitted(_) => false,
                    Target::Entry => self
                        .project
                        .map
                        .as_mut()
                        .map(|map| map.entry_facing = degrees)
                        .is_some(),
                    // Finding 71: normalise aim (setting z = 0 when turning a
                    // straight-down/zero-flat spotlight) and rotate strip `way`
                    // about Z by the same yaw delta.
                    Target::Light(at) => self
                        .project
                        .area_file
                        .lights
                        .get_mut(at)
                        .map(|light| {
                            let old_yaw = aim_facing(light.aim);
                            let delta = degrees - old_yaw;
                            let (sin, cos) = degrees.to_radians().sin_cos();
                            let flat = (light.aim[0].powi(2) + light.aim[1].powi(2)).sqrt();
                            if flat > 0.01 {
                                let raw = [cos * flat, sin * flat, light.aim[2]];
                                let len =
                                    (raw[0] * raw[0] + raw[1] * raw[1] + raw[2] * raw[2]).sqrt();
                                light.aim = if len > 1e-6 {
                                    raw.map(|c| c / len)
                                } else {
                                    [cos, sin, 0.0]
                                };
                            } else {
                                light.aim = [cos, sin, 0.0];
                            }
                            if light.half > 0.0 {
                                let (ds, dc) = delta.to_radians().sin_cos();
                                let wx = light.way[0] * dc - light.way[1] * ds;
                                let wy = light.way[0] * ds + light.way[1] * dc;
                                let wz = light.way[2];
                                let len = (wx * wx + wy * wy + wz * wz).sqrt();
                                if len > 1e-6 {
                                    light.way = [wx / len, wy / len, wz / len];
                                }
                            }
                        })
                        .is_some(),
                };
                turned
                    .then_some(Some(target))
                    .ok_or_else(|| missing(target))
            }
            Edit::Duplicate(target) => {
                Self::editable(target)?;
                if target == Target::Sun {
                    return Err("an area has one sun".into());
                }
                match target {
                    Target::Object(kind, index) => {
                        git::duplicate(&mut self.project.git, kind, index)
                            .map(|copy| Some(Target::Object(kind, copy)))
                            .ok_or_else(|| missing(target))
                    }
                    Target::Prop(at) => {
                        let mut copy = self
                            .project
                            .area_file
                            .props
                            .get(at)
                            .ok_or_else(|| missing(target))?
                            .clone();
                        copy.name = self.project.fresh_entry_name(EntryKind::Prop, "prop");
                        self.project.area_file.props.push(copy);
                        Ok(Some(Target::Prop(self.project.area_file.props.len() - 1)))
                    }
                    Target::Panel(at) => {
                        let mut copy = self
                            .project
                            .area_file
                            .panels
                            .get(at)
                            .ok_or_else(|| missing(target))?
                            .clone();
                        copy.name = self.project.fresh_entry_name(EntryKind::Panel, "panel");
                        self.project.area_file.panels.push(copy);
                        Ok(Some(Target::Panel(self.project.area_file.panels.len() - 1)))
                    }
                    Target::Box(at) => {
                        let mut copy = self
                            .project
                            .area_file
                            .boxes
                            .get(at)
                            .ok_or_else(|| missing(target))?
                            .clone();
                        copy.name = self.project.fresh_entry_name(EntryKind::Box, "box");
                        self.project.area_file.boxes.push(copy);
                        Ok(Some(Target::Box(self.project.area_file.boxes.len() - 1)))
                    }
                    Target::Room(at) => {
                        let rooms = rooms(&mut self.project.map)?;
                        let copy = rooms.get(at).ok_or_else(|| missing(target))?.clone();
                        rooms.push(copy);
                        let new = rooms.len() - 1;
                        self.copy_room_acoustics(at, new)?;
                        Ok(Some(Target::Room(new)))
                    }
                    Target::Entry => Err("a map has one entry".into()),
                    Target::Light(at) => {
                        let mut copy = self
                            .project
                            .area_file
                            .lights
                            .get(at)
                            .ok_or_else(|| missing(target))?
                            .clone();
                        copy.name = self.project.fresh_entry_name(EntryKind::Light, "light");
                        self.project.area_file.lights.push(copy);
                        Ok(Some(Target::Light(self.project.area_file.lights.len() - 1)))
                    }
                    Target::Fitted(_) | Target::Sun => {
                        Err("a fitted light is not copied here".into())
                    }
                    Target::Lamp(at) => {
                        let mut copy = self
                            .project
                            .area_file
                            .lamps
                            .get(at)
                            .ok_or_else(|| missing(target))?
                            .clone();
                        copy.name = self.project.fresh_entry_name(EntryKind::Lamp, "lamp");
                        self.project.area_file.lamps.push(copy);
                        Ok(Some(Target::Lamp(self.project.area_file.lamps.len() - 1)))
                    }
                    Target::Effect(at) => {
                        let mut copy = self
                            .project
                            .area_file
                            .effects
                            .get(at)
                            .ok_or_else(|| missing(target))?
                            .clone();
                        copy.name = self.project.fresh_entry_name(EntryKind::Effect, "effect");
                        self.project.area_file.effects.push(copy);
                        Ok(Some(Target::Effect(
                            self.project.area_file.effects.len() - 1,
                        )))
                    }
                }
            }
            Edit::Delete(target) => {
                Self::editable(target)?;
                if target == Target::Sun {
                    return Err("Use Remove sun / Reset to default sun in Details.".into());
                }
                let gone = match target {
                    Target::Object(kind, index) => git::remove(&mut self.project.git, kind, index),
                    Target::Prop(at) => (at < self.project.area_file.props.len())
                        .then(|| self.project.area_file.props.remove(at))
                        .is_some(),
                    Target::Panel(at) => (at < self.project.area_file.panels.len())
                        .then(|| self.project.area_file.panels.remove(at))
                        .is_some(),
                    Target::Box(at) => (at < self.project.area_file.boxes.len())
                        .then(|| self.project.area_file.boxes.remove(at))
                        .is_some(),
                    Target::Room(at) => {
                        let rooms = rooms(&mut self.project.map)?;
                        let gone = (at < rooms.len()).then(|| rooms.remove(at)).is_some();
                        if gone && let Some(are) = &mut self.project.are {
                            crate::settings::drop_map_room(are, &self.project.module, at);
                        }
                        gone
                    }
                    Target::Entry => {
                        return Err("Player start cannot be deleted (move it instead).".into());
                    }
                    Target::Light(at) => (at < self.project.area_file.lights.len())
                        .then(|| self.project.area_file.lights.remove(at))
                        .is_some(),
                    Target::Lamp(at) => (at < self.project.area_file.lamps.len())
                        .then(|| self.project.area_file.lamps.remove(at))
                        .is_some(),
                    Target::Effect(at) => (at < self.project.area_file.effects.len())
                        .then(|| self.project.area_file.effects.remove(at))
                        .is_some(),
                    Target::Fitted(_) | Target::Sun => false,
                };
                gone.then_some(None).ok_or_else(|| missing(target))
            }
            Edit::AddObject {
                kind,
                template,
                position,
                facing,
                base,
            } => {
                if !ADDABLE.contains(&kind) {
                    return Err(format!("a {kind:?} cannot be added"));
                }
                let template = template.to_ascii_lowercase();
                if !crate::resource_name(&template) {
                    return Err(format!("{template:?} is not a template's name"));
                }
                finite(
                    position.into_iter().chain([facing]),
                    "an object's place and facing",
                )?;
                let index = git::add_from(
                    &mut self.project.git,
                    kind,
                    (&template, base.as_ref()),
                    position,
                    facing,
                );
                Ok(Some(Target::Object(kind, index)))
            }
            Edit::AddProp(mut prop) => {
                prop.model = prop.model.to_ascii_lowercase();
                prop_problem(&prop)?;
                if prop.name.is_empty()
                    || self
                        .project
                        .area_file
                        .props
                        .iter()
                        .any(|p| p.name == prop.name)
                {
                    prop.name = self.project.fresh_entry_name(EntryKind::Prop, "prop");
                }
                self.project.area_file.props.push(prop);
                Ok(Some(Target::Prop(self.project.area_file.props.len() - 1)))
            }
            Edit::AddPanel(mut panel) => {
                panel.texture = panel.texture.to_ascii_lowercase();
                panel_problem(&panel)?;
                if panel.name.is_empty()
                    || self
                        .project
                        .area_file
                        .panels
                        .iter()
                        .any(|p| p.name == panel.name)
                {
                    panel.name = self.project.fresh_entry_name(EntryKind::Panel, "panel");
                }
                self.project.area_file.panels.push(panel);
                Ok(Some(Target::Panel(self.project.area_file.panels.len() - 1)))
            }
            Edit::SetProp(at, mut prop) => {
                prop.model = prop.model.to_ascii_lowercase();
                prop_problem(&prop)?;
                let slot = self
                    .project
                    .area_file
                    .props
                    .get_mut(at)
                    .ok_or_else(|| missing(Target::Prop(at)))?;
                prop.name = slot.name.clone();
                *slot = prop;
                Ok(Some(Target::Prop(at)))
            }
            Edit::SetPanel(at, mut panel) => {
                panel.texture = panel.texture.to_ascii_lowercase();
                panel_problem(&panel)?;
                let slot = self
                    .project
                    .area_file
                    .panels
                    .get_mut(at)
                    .ok_or_else(|| missing(Target::Panel(at)))?;
                panel.name = slot.name.clone();
                *slot = panel;
                Ok(Some(Target::Panel(at)))
            }
            Edit::Paste { clip, at, taken } => {
                finite(at, "the place a copy is pasted at")?;
                let result = crate::clip::paste(&mut self.project, &clip, at, &|name| {
                    taken.iter().any(|had| had.eq_ignore_ascii_case(name))
                });
                for key in self.project.templates.keys() {
                    if !self.cache.templates.contains_key(key) {
                        self.dirty.templates_keys.insert(key.clone());
                    }
                }
                let added = result?;
                self.pasted = added.clone();
                Ok(added.first().copied())
            }
            Edit::SetSun(sun) => {
                if let Some(sun) = &sun {
                    let numbers = sun
                        .at
                        .iter()
                        .chain(&sun.colour)
                        .chain([&sun.multiplier, &sun.radius]);
                    if !numbers.into_iter().all(|value| value.is_finite()) {
                        return Err("the sun's numbers must be finite".into());
                    }
                    if sun.colour.iter().any(|value| *value < 0.0) || sun.multiplier < 0.0 {
                        return Err("the sun's colour and multiplier cannot be below 0".into());
                    }
                    if sun.radius < LEAST_SUN_RADIUS {
                        return Err(format!("a sun reaches {LEAST_SUN_RADIUS} m or more"));
                    }
                }
                self.project.set_sun(sun);
                Ok(Some(Target::Sun))
            }
            Edit::SetOwnLights(own) => {
                self.project.area_file.own_lights = own;
                Ok(None)
            }
            Edit::AddLink(mut link) => {
                if let Some(problem) = crate::nav::link_problem(&link) {
                    return Err(problem);
                }
                if link.name.is_empty()
                    || self
                        .project
                        .area_file
                        .links
                        .iter()
                        .any(|l| l.name == link.name)
                {
                    link.name = self.project.fresh_entry_name(EntryKind::Link, "link");
                }
                self.project.area_file.links.push(link);
                Ok(self.selected)
            }
            Edit::RemoveLink(at) => {
                if at >= self.project.area_file.links.len() {
                    return Err(format!("there is no link {at}"));
                }
                self.project.area_file.links.remove(at);
                Ok(self.selected)
            }
            Edit::AddBox(mut shape) => {
                finite(
                    shape.centre.into_iter().chain([shape.yaw]),
                    "a box's place and turn",
                )?;
                if (shape.size.iter()).any(|side| !side.is_finite() || *side < SMALLEST_SIDE) {
                    return Err(format!("a box's sides must be {SMALLEST_SIDE} m or more"));
                }
                if shape.name.is_empty()
                    || self
                        .project
                        .area_file
                        .boxes
                        .iter()
                        .any(|b| b.name == shape.name)
                {
                    shape.name = self.project.fresh_entry_name(EntryKind::Box, "box");
                }
                self.project.area_file.boxes.push(shape);
                Ok(Some(Target::Box(self.project.area_file.boxes.len() - 1)))
            }
            Edit::Resize(at, size) => {
                if size
                    .iter()
                    .any(|side| !side.is_finite() || *side < SMALLEST_SIDE)
                {
                    return Err(format!("a box's sides must be {SMALLEST_SIDE} m or more"));
                }
                let shape = self
                    .project
                    .area_file
                    .boxes
                    .get_mut(at)
                    .ok_or_else(|| missing(Target::Box(at)))?;
                shape.size = size;
                Ok(Some(Target::Box(at)))
            }
            Edit::Scale(at, scale) => {
                if !(SCALES.0..=SCALES.1).contains(&scale) {
                    return Err(format!(
                        "a prop's scale must be from {} to {}",
                        SCALES.0, SCALES.1
                    ));
                }
                let prop = self
                    .project
                    .area_file
                    .props
                    .get_mut(at)
                    .ok_or_else(|| missing(Target::Prop(at)))?;
                prop.scale = scale;
                Ok(Some(Target::Prop(at)))
            }
            Edit::ScalePanel(at, scale) => {
                if !(SCALES.0..=SCALES.1).contains(&scale) {
                    return Err(format!(
                        "a panel's scale must be from {} to {}",
                        SCALES.0, SCALES.1
                    ));
                }
                let panel = self
                    .project
                    .area_file
                    .panels
                    .get_mut(at)
                    .ok_or_else(|| missing(Target::Panel(at)))?;
                panel.scale = scale;
                Ok(Some(Target::Panel(at)))
            }
            Edit::SetLevel(room, level) => {
                match level {
                    Some(level) if level.is_finite() && (0.0..=4.0).contains(&level) => {
                        self.project.levels.insert(room.to_ascii_lowercase(), level);
                    }
                    Some(_) => return Err("a room's level is from 0 to 4".into()),
                    None => {
                        self.project.levels.remove(&room.to_ascii_lowercase());
                    }
                }
                Ok(self.selected)
            }
            Edit::SetKind(mut kind) => {
                kind.texture = kind.texture.to_ascii_lowercase();
                if !crate::resource_name(&kind.texture) {
                    return Err(format!(
                        "{:?} is not a valid light texture name",
                        kind.texture
                    ));
                }
                if let Some(shine) = &kind.shine {
                    let numbers =
                        shine
                            .colour
                            .iter()
                            .chain([&shine.reach, &shine.strength, &shine.cone]);
                    if !numbers.copied().all(f32::is_finite)
                        || shine.reach <= 0.0
                        || shine.colour.iter().any(|c| *c < 0.0)
                        || shine.strength < 0.0
                        || shine.cone < 0.0
                    {
                        return Err(
                            "a kind's numbers must be finite, reach above 0, and colour/strength/cone at least 0"
                                .into(),
                        );
                    }
                }
                let kinds = &mut self.project.kinds;
                match kinds
                    .iter_mut()
                    .find(|had| had.texture == kind.texture && had.on == kind.on)
                {
                    Some(had) => *had = kind,
                    None => kinds.push(kind),
                }
                Ok(self.selected)
            }
            Edit::AddLight(mut light) => {
                light.texture = light.texture.to_ascii_lowercase();
                light_problem(&light)?;
                if light.name.is_empty()
                    || self
                        .project
                        .area_file
                        .lights
                        .iter()
                        .any(|l| l.name == light.name)
                {
                    light.name = self.project.fresh_entry_name(EntryKind::Light, "light");
                }
                self.project.area_file.lights.push(light);
                Ok(Some(Target::Light(self.project.area_file.lights.len() - 1)))
            }
            Edit::LinkOther {
                module,
                area,
                base,
                kind,
                index,
                link,
            } => {
                let area = area.to_ascii_lowercase();
                if area == self.project.area {
                    return Err(format!(
                        "{area} is the project's own area: select the object and set where it leads"
                    ));
                }
                self.not_a_level(&area)?;
                if !matches!(kind, Kind::Door | Kind::Trigger) {
                    return Err("only a door or a trigger leads somewhere".into());
                }
                let other = match self.project.others.entry(area.clone()) {
                    std::collections::btree_map::Entry::Occupied(held) => held.into_mut(),
                    std::collections::btree_map::Entry::Vacant(free) => {
                        let git = base.ok_or(format!("{area}'s GIT was not read"))?;
                        free.insert(OtherArea {
                            module: module.to_ascii_lowercase(),
                            git,
                        })
                    }
                };
                let mut item = git::item(&other.git, kind, index)
                    .ok_or(format!("{area} has no {kind:?} {index}"))?
                    .clone();
                crate::template::set_link(&mut item, &link)?;
                for field in item.fields {
                    let label = String::from_utf8_lossy(&field.label).into_owned();
                    git::set_entry_field(&mut other.git, kind, index, &label, field.value);
                }
                Ok(self.selected)
            }
            Edit::Outline(target, points) => {
                let Target::Object(kind @ (Kind::Trigger | Kind::Encounter), index) = target else {
                    return Err("only a trigger or an encounter has an outline".into());
                };
                if points.len() < 3 {
                    return Err("an outline has three points or more".into());
                }
                finite(points.iter().flatten().copied(), "an outline's points")?;
                let at = self
                    .entry(kind, index)
                    .ok_or_else(|| missing(target))?
                    .position;
                let relative: Vec<[f32; 3]> = points
                    .iter()
                    .map(|point| [point[0] - at[0], point[1] - at[1], point[2] - at[2]])
                    .collect();
                git::set_outline(&mut self.project.git, kind, index, &relative);
                Ok(Some(target))
            }
            Edit::SpawnPoints(target, points) => {
                let Target::Object(Kind::Encounter, index) = target else {
                    return Err("only an encounter has spawn points".into());
                };
                finite(
                    (points.iter()).flat_map(|(at, facing)| at.iter().copied().chain([*facing])),
                    "a spawn point's place and facing",
                )?;
                if !git::set_spawn_points(&mut self.project.git, index, &points) {
                    return Err(missing(target));
                }
                Ok(Some(target))
            }
            Edit::Area { change, base } => {
                use crate::settings::{AreaChange, set_are, set_property};
                match change {
                    AreaChange::Property(label, value) => {
                        if label == crate::settings::ACOUSTICS {
                            crate::settings::check_acoustics(value)?;
                        }
                        set_property(&mut self.project.git, &label, value);
                    }
                    AreaChange::Are(label, value) => {
                        if let fmt_odyssey::gff::GffValue::Int(number) = value {
                            crate::settings::check_weather(&label, number)?;
                        }
                        let are = match self.project.are {
                            Some(ref mut own) => own,
                            None => self
                                .project
                                .are
                                .insert(base.ok_or("the area's ARE was not read")?),
                        };
                        set_are(are, &label, value)?;
                    }
                    AreaChange::DryRoom(room, dry) => {
                        let module = self.project.module.clone();
                        match self.project.map.as_mut() {
                            Some(map) => set_map_dry_room(map, &module, &room, dry)?,
                            None => {
                                let are = match self.project.are {
                                    Some(ref mut own) => own,
                                    None => self
                                        .project
                                        .are
                                        .insert(base.ok_or("the area's ARE was not read")?),
                                };
                                crate::settings::set_dry_room(are, &room, dry)?;
                            }
                        }
                    }
                    AreaChange::RoomAcoustics(room, kind) => {
                        let module = self.project.module.clone();
                        let new = match &self.project.map {
                            Some(map) => map_room(map, &module, &room).map(|_| true)?,
                            None => false,
                        };
                        let are = match self.project.are {
                            Some(ref mut own) => own,
                            None => self
                                .project
                                .are
                                .insert(base.ok_or("the area's ARE was not read")?),
                        };
                        crate::settings::set_room_acoustics(are, &room, kind, new)?;
                    }
                    AreaChange::ModuleScript(label, script) => {
                        let map = self.project.map.as_mut().ok_or(
                            "an installed module's scripts are its own: every module.ifo has one name",
                        )?;
                        if !crate::settings::MODULE_SCRIPTS.contains(&label.as_str()) {
                            return Err(format!("{label} is not a module script"));
                        }
                        if !script.is_empty() && !crate::resource_name(&script) {
                            return Err(format!("{script:?} is not a valid script name"));
                        }
                        if script.is_empty() {
                            map.module_scripts.remove(&label);
                        } else {
                            map.module_scripts
                                .insert(label, script.to_ascii_lowercase());
                        }
                    }
                    AreaChange::JaSky(sky) => {
                        let map = self
                            .project
                            .map
                            .as_mut()
                            .ok_or("only a new map has a Jedi Academy sky")?;
                        map.ja_sky = sky.map(|sky| sky.to_ascii_lowercase());
                    }
                }
                Ok(self.selected)
            }
            Edit::NewConversation { name, base } => {
                let name = name.to_ascii_lowercase();
                if !crate::resource_name(&name)
                    || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                {
                    return Err(format!(
                        "{name:?}: a conversation's name is 1 to 16 letters, digits and _"
                    ));
                }
                if self.project.conversations.contains_key(&name) {
                    return Err(format!("the project has a conversation {name} already"));
                }
                self.project
                    .conversations
                    .insert(name, base.unwrap_or_else(crate::dialog::empty));
                Ok(self.selected)
            }
            Edit::Conversation(name, change) => {
                let key = name.to_ascii_lowercase();
                let conversation = self
                    .project
                    .conversations
                    .get_mut(&key)
                    .ok_or(format!("the project has no conversation {name}"))?;
                crate::dialog::apply(conversation, &change)?;
                Ok(self.selected)
            }
            Edit::DropConversation(name) => {
                let key = name.to_ascii_lowercase();
                self.project
                    .conversations
                    .remove(&key)
                    .ok_or(format!("the project has no conversation {name}"))?;
                Ok(self.selected)
            }
            Edit::AddOther {
                module,
                area,
                base,
                template,
                trigger_template,
                position,
                tag,
                link,
            } => {
                let area = area.to_ascii_lowercase();
                if area == self.project.area {
                    return Err(format!(
                        "{area} is the project's own area: add the trigger in the level itself"
                    ));
                }
                self.not_a_level(&area)?;
                let template = template.to_ascii_lowercase();
                if !crate::resource_name(&template) {
                    return Err(format!("{template:?} is not a trigger template's name"));
                }
                let tag_bytes = crate::game_bytes(&tag);
                if tag_bytes.len() > git::TAG_LEN || !position.iter().all(|value| value.is_finite())
                {
                    return Err(
                        "the trigger's tag is too long, or its place is not a number".into(),
                    );
                }
                if let Some(had) = self.project.templates.get(&template)
                    && had.restype != ResType::UTT
                {
                    return Err(Self::other_kind(&template, had.restype));
                }
                // Finding 29: when placing a linked trigger in another area,
                // fork its `.utt` with `Type = 1` (transition) if the template
                // currently has `Type != 1`.
                let mut used_template = template.clone();
                if link.leads() {
                    let current_type = self
                        .project
                        .templates
                        .get(&template)
                        .and_then(|made| crate::template::trigger_type(&made.gff))
                        .or_else(|| {
                            trigger_template
                                .as_ref()
                                .and_then(crate::template::trigger_type)
                        });
                    if current_type.is_some_and(|kind_id| kind_id != 1) {
                        if let Some(existing) = self.project.templates.get(&template) {
                            if self.users(&template) == 0 {
                                if let Some(made) = self.project.templates.get_mut(&template) {
                                    crate::template::set_trigger_type(&mut made.gff, 1);
                                    self.dirty.templates_keys.insert(template.clone());
                                }
                            } else {
                                let from = existing.from.clone();
                                let mut gff = existing.gff.clone();
                                crate::template::set_trigger_type(&mut gff, 1);
                                let templates = &self.project.templates;
                                let fresh = crate::template::fresh_name(&from, |cand| {
                                    templates.contains_key(cand)
                                });
                                self.project.templates.insert(
                                    fresh.clone(),
                                    Template {
                                        restype: ResType::UTT,
                                        from,
                                        gff,
                                    },
                                );
                                self.dirty.templates_keys.insert(fresh.clone());
                                used_template = fresh;
                            }
                        } else if let Some(mut gff) = trigger_template {
                            crate::template::set_trigger_type(&mut gff, 1);
                            let templates = &self.project.templates;
                            let fresh = crate::template::fresh_name(&template, |cand| {
                                cand == template || templates.contains_key(cand)
                            });
                            self.project.templates.insert(
                                fresh.clone(),
                                Template {
                                    restype: ResType::UTT,
                                    from: template.clone(),
                                    gff,
                                },
                            );
                            self.dirty.templates_keys.insert(fresh.clone());
                            used_template = fresh;
                        }
                    }
                }
                let other = match self.project.others.entry(area.clone()) {
                    std::collections::btree_map::Entry::Occupied(held) => held.into_mut(),
                    std::collections::btree_map::Entry::Vacant(free) => {
                        let git = base.ok_or(format!("{area}'s GIT was not read"))?;
                        free.insert(OtherArea {
                            module: module.to_ascii_lowercase(),
                            git,
                        })
                    }
                };
                let index = git::add_from(
                    &mut other.git,
                    Kind::Trigger,
                    (&used_template, None),
                    position,
                    0.0,
                );
                let mut item = git::item(&other.git, Kind::Trigger, index)
                    .ok_or(format!("{area} did not take the trigger"))?
                    .clone();
                crate::template::set_link(&mut item, &link)?;
                item.fields.push(fmt_odyssey::gff::GffField {
                    label: b"Tag".to_vec(),
                    value: fmt_odyssey::gff::GffValue::String(tag_bytes),
                });
                for field in item.fields {
                    let label = String::from_utf8_lossy(&field.label).into_owned();
                    git::set_entry_field(&mut other.git, Kind::Trigger, index, &label, field.value);
                }
                Ok(self.selected)
            }
            Edit::SetTemplate { name, mut template } => {
                let name = name.to_ascii_lowercase();
                if !crate::resource_name(&name) {
                    return Err(format!("{name:?} is not a template's name"));
                }
                if crate::template::of_objects(template.restype) {
                    return Err("an object's template is changed through its object".into());
                }
                if let Some(had) = self.project.templates.get(&name)
                    && had.restype != template.restype
                {
                    return Err(Self::other_kind(&name, had.restype));
                }
                template.from = template.from.to_ascii_lowercase();
                self.project.templates.insert(name, *template);
                Ok(self.selected)
            }
            Edit::ImportTemplate { name, mut template } => {
                let name = name.to_ascii_lowercase();
                if !crate::resource_name(&name) {
                    return Err(format!("{name:?} is not a template's name"));
                }
                if !crate::template::of_objects(template.restype) {
                    return Err("an item or the journal is not an object's template".into());
                }
                if let Some(had) = self.project.templates.get(&name)
                    && had.restype != template.restype
                {
                    return Err(Self::other_kind(&name, had.restype));
                }
                template.from = template.from.to_ascii_lowercase();
                self.project.templates.entry(name).or_insert(*template);
                Ok(self.selected)
            }
            Edit::DropTemplate(name) => {
                let name = name.to_ascii_lowercase();
                match self.project.templates.get(&name) {
                    Some(made) if !crate::template::of_objects(made.restype) => {
                        self.project.templates.remove(&name);
                        Ok(self.selected)
                    }
                    _ => Err(format!("the project has no item or journal named {name}")),
                }
            }
            Edit::DropOther(area) => {
                self.project
                    .others
                    .remove(&area.to_ascii_lowercase())
                    .ok_or(format!("the project does not change {area}"))?;
                Ok(self.selected)
            }
            Edit::AddLamp(mut lamp) => {
                lamp.model = lamp.model.to_ascii_lowercase();
                lamp.mesh = lamp.mesh.to_ascii_lowercase();
                lamp_problem(&lamp)?;
                if lamp.name.is_empty()
                    || self
                        .project
                        .area_file
                        .lamps
                        .iter()
                        .any(|l| l.name == lamp.name)
                {
                    lamp.name = self.project.fresh_entry_name(EntryKind::Lamp, "lamp");
                }
                self.project.area_file.lamps.push(lamp);
                Ok(Some(Target::Lamp(self.project.area_file.lamps.len() - 1)))
            }
            Edit::SetLamp(at, mut lamp) => {
                lamp.model = lamp.model.to_ascii_lowercase();
                lamp.mesh = lamp.mesh.to_ascii_lowercase();
                lamp_problem(&lamp)?;
                let slot = self
                    .project
                    .area_file
                    .lamps
                    .get_mut(at)
                    .ok_or_else(|| missing(Target::Lamp(at)))?;
                if lamp.name.is_empty() {
                    lamp.name = slot.name.clone();
                }
                *slot = lamp;
                Ok(Some(Target::Lamp(at)))
            }
            Edit::AddEffect(mut effect) => {
                effect.effect = effect_path(&effect.effect);
                if effect.name.trim().is_empty()
                    || self
                        .project
                        .area_file
                        .effects
                        .iter()
                        .any(|other| other.name == effect.name)
                {
                    effect.name = self.project.fresh_entry_name(EntryKind::Effect, "effect");
                }
                effect_problem(&effect)?;
                self.project.area_file.effects.push(effect);
                Ok(Some(Target::Effect(
                    self.project.area_file.effects.len() - 1,
                )))
            }
            Edit::SetEffect(at, mut effect) => {
                // Finding 69: normalize effect path and enforce unique name.
                effect.effect = effect_path(&effect.effect);
                effect_problem(&effect)?;
                if at >= self.project.area_file.effects.len() {
                    return Err(missing(Target::Effect(at)));
                }
                if effect.name.trim().is_empty() {
                    effect.name = self.project.area_file.effects[at].name.clone();
                }
                if self
                    .project
                    .area_file
                    .effects
                    .iter()
                    .enumerate()
                    .any(|(idx, other)| idx != at && other.name == effect.name)
                {
                    return Err(format!(
                        "Another effect is already named {:?}.",
                        effect.name
                    ));
                }
                self.project.area_file.effects[at] = effect;
                Ok(Some(Target::Effect(at)))
            }
            Edit::SetLight(at, mut light) => {
                light.texture = light.texture.to_ascii_lowercase();
                light_problem(&light)?;
                let slot = self
                    .project
                    .area_file
                    .lights
                    .get_mut(at)
                    .ok_or_else(|| missing(Target::Light(at)))?;
                if light.name.is_empty() {
                    light.name = slot.name.clone();
                }
                *slot = light;
                Ok(Some(Target::Light(at)))
            }
            Edit::Role(at, role) => {
                let shape = self
                    .project
                    .area_file
                    .boxes
                    .get_mut(at)
                    .ok_or_else(|| missing(Target::Box(at)))?;
                shape.role = role;
                Ok(Some(Target::Box(at)))
            }
            Edit::AddRoom(mut room) => {
                match &mut room.source {
                    RoomSource::Kotor { model } => {
                        *model = model.to_ascii_lowercase();
                        if !crate::resource_name(model) {
                            return Err(format!("{model:?} is not a room's model"));
                        }
                    }
                    RoomSource::Ja { level, room: name } => {
                        *level = level.to_ascii_lowercase();
                        if level.trim().is_empty() || name.trim().is_empty() {
                            return Err("a Jedi Academy room needs level and room names".into());
                        }
                    }
                }
                if !room
                    .position
                    .iter()
                    .chain(&room.from)
                    .chain(std::iter::once(&room.yaw))
                    .all(|value| value.is_finite())
                {
                    return Err("a position must be finite".into());
                }
                let rooms = rooms(&mut self.project.map)?;
                rooms.push(room);
                Ok(Some(Target::Room(rooms.len() - 1)))
            }
            Edit::SetDraft(name, source) => {
                let key = name.to_ascii_lowercase();
                if !crate::resource_name(&key) {
                    return Err(format!("{name:?} is not a valid script name"));
                }
                match source {
                    Some(text) => {
                        self.drafts.insert(key, text);
                    }
                    None => {
                        self.drafts.remove(&key);
                    }
                }
                Ok(self.selected)
            }
            Edit::ReplaceDrafts(drafts) => {
                let mut normalized = BTreeMap::new();
                for (name, source) in drafts {
                    let key = name.to_ascii_lowercase();
                    if !crate::resource_name(&key) {
                        return Err(format!("{name:?} is not a valid script name"));
                    }
                    normalized.insert(key, source);
                }
                self.drafts = normalized;
                Ok(self.selected)
            }
            Edit::BringScript { name, bytes } => {
                if let Some(problem) = crate::checks::script_problem(&name) {
                    return Err(problem);
                }
                Arc::make_mut(&mut self.project.brought)
                    .entry(name.to_ascii_lowercase())
                    .or_insert(bytes);
                Ok(self.selected)
            }
            Edit::MarkQuestOwned(tag) => {
                // The rule is for new tags. A mod that was made in a text
                // editor can have a quest with another tag, such as one with a
                // hyphen, and that quest can still be changed.
                let had = self
                    .project
                    .own_quest_tags
                    .contains(&tag.to_ascii_lowercase());
                if let Some(problem) = crate::journal::tag_problem(&tag).filter(|_| !had) {
                    return Err(problem);
                }
                self.project.mark_quest_owned(&tag);
                Ok(self.selected)
            }
            Edit::UnmarkQuestOwned(tag) => {
                self.project.unmark_quest_owned(&tag);
                Ok(self.selected)
            }
            Edit::PutLowerBox(shape) => {
                finite(
                    shape.centre.into_iter().chain([shape.yaw]),
                    "a box's place and turn",
                )?;
                if (shape.size.iter()).any(|side| !side.is_finite() || *side < SMALLEST_SIDE) {
                    return Err(format!("a box's sides must be {SMALLEST_SIDE} m or more"));
                }
                if shape.name.is_empty() {
                    return Err("a replacement box must keep its name".into());
                }
                let at = self.project.put_box(shape);
                Ok(Some(Target::Box(at)))
            }
            Edit::RemoveAreaEntry(kind, name) => {
                if !self.project.remove_area_entry(kind, &name) {
                    return Err(format!("no {} named {name:?} exists", kind.word()));
                }
                Ok(None)
            }
        }
    }

    pub fn apply_continuing(&mut self, edit: Edit) -> Result<(), String> {
        if !self.can_join() {
            return self.apply(edit);
        }
        let before = self.state();
        match self.change(edit) {
            Ok(selected) => {
                self.redo.clear();
                self.selected = selected;
                self.changed();
                Ok(())
            }
            Err(why) => {
                self.restore_quietly(before);
                Err(why)
            }
        }
    }

    pub fn apply_run(
        &mut self,
        key: &str,
        at: std::time::Duration,
        edit: Edit,
    ) -> Result<(), String> {
        let joins = self.run.take().is_some_and(|(had, count, when)| {
            had == key && count == self.changes && at.saturating_sub(when) < RUN_GAP
        });
        if joins {
            self.apply_continuing(edit)?;
        } else {
            self.apply(edit)?;
        }
        self.run = Some((key.to_string(), self.changes, at));
        Ok(())
    }

    /// Replaces the content of every level AND script drafts in one undoable
    /// step (finding 48: recovered drafts participate in undo/redo). The data
    /// of `mod.toml` stays, because Studio has no unsaved changes of it.
    pub fn replace_content(
        &mut self,
        other: Project,
        lighting: Option<(Vec<LightKind>, BTreeMap<String, f32>)>,
        drafts: Option<BTreeMap<String, String>>,
    ) {
        self.dirty.rest = true;
        let before = self.state();
        Rest::of(&other).put_into(&mut self.project);
        if let Some((kinds, levels)) = lighting {
            self.project.kinds = kinds;
            self.project.levels = levels;
        }
        self.project.git = other.git;
        self.project.area_file = other.area_file;
        self.project.templates = other.templates;
        self.project.own_quest_tags = other.own_quest_tags;
        self.project.map = other.map;
        self.project.others = other.others;
        self.project.are = other.are;
        self.project.conversations = other.conversations;
        self.project.brought = other.brought;
        if let Some(drafts) = drafts {
            self.drafts = drafts;
        }
        self.dirty.mark_all();
        self.keep(before);
        self.redo.clear();
        self.run = None;
        self.select_all(Vec::new());
        self.changed();
    }

    /// Joins every edit made since `start_state_id` into one undo step,
    /// finding `start_state_id` by `State::id` (and using the pinned pre-batch
    /// snapshot if `begin_batch_undo` was used) so batches collapse cleanly
    /// even when the undo stack is at `UNDO_STEPS` or a batch exceeds 200
    /// edits (finding 47).
    pub fn join_undo_since_id(&mut self, start_state_id: u64) -> usize {
        self.run = None;
        let pinned = self.batch_pins.remove(&start_state_id);
        if let Some(pos) = self
            .undo
            .iter()
            .position(|state| state.id == start_state_id)
        {
            let kept = self.undo.len().saturating_sub(pos);
            if kept > 1 {
                self.undo.truncate(pos + 1);
            }
            return pinned.map_or(kept, |(_, count)| count.max(kept));
        }
        if let Some((snapshot, count)) = pinned
            && count > 0
            && self.state_id != start_state_id
        {
            self.undo.clear();
            self.undo.push_back(snapshot);
            return count;
        }
        0
    }

    /// Joins every edit since the undo list was `depth` deep into one undo
    /// step, clearing any active edit run (finding 74).
    pub fn join_undo_since(&mut self, depth: usize) -> usize {
        self.run = None;
        let made = self.undo.len().saturating_sub(depth);
        if made > 1 {
            self.undo.truncate(depth + 1);
        }
        made
    }

    /// Takes back the last edit, ending any active edit run (finding 74).
    pub fn undo(&mut self) -> bool {
        self.run = None;
        let Some(state) = self.undo.pop_back() else {
            return false;
        };
        let mut current = self.state();
        current.by = Arc::clone(&state.by);
        self.redo.push(current);
        self.restore(state);
        true
    }

    /// Makes the last edit undone again, ending any active edit run (finding 74).
    pub fn redo(&mut self) -> bool {
        self.run = None;
        let Some(state) = self.redo.pop() else {
            return false;
        };
        let mut current = self.state();
        current.by = Arc::clone(&state.by);
        self.undo.push_back(current);
        if self.undo.len() > UNDO_STEPS {
            self.undo.pop_front();
        }
        self.restore(state);
        true
    }

    pub fn select_tag(&mut self, tag: &str, template_tag: impl Fn(&Entry) -> String) -> bool {
        let found = self.entries().into_iter().find(|entry| {
            let own = if entry.tag.is_empty() {
                template_tag(entry)
            } else {
                entry.tag.clone()
            };
            own.eq_ignore_ascii_case(tag)
        });
        match found {
            Some(entry) => {
                self.select(Some(Target::Object(entry.kind, entry.index)), false);
                true
            }
            None => false,
        }
    }

    /// Writes the project's folder (`Project::save`) and ends the current
    /// edit run (finding 74). Returns why each file that the save left alone
    /// was left alone. The project is saved only when there is none.
    pub fn save(&mut self) -> Result<Vec<String>, String> {
        self.save_with(&BTreeMap::new())
    }

    /// Saves the project as [`Self::save`] does, and `scripts` with it
    /// (`Project::save_with`).
    pub fn save_with(
        &mut self,
        scripts: &BTreeMap<String, Vec<u8>>,
    ) -> Result<Vec<String>, String> {
        let left = self.project.save_with(scripts)?;
        self.incomplete = !left.is_empty();
        if left.is_empty() {
            self.saved = self.state_id;
        }
        self.run = None;
        Ok(left)
    }

    /// Gives the new map's room `to` the echo of its room `from`.
    fn copy_room_acoustics(&mut self, from: usize, to: usize) -> Result<(), String> {
        use crate::settings::{map_room_name, room_acoustics, set_room_acoustics};
        let module = self.project.module.clone();
        let Some(are) = &mut self.project.are else {
            return Ok(());
        };
        let name = map_room_name(&module, from);
        let kind = (room_acoustics(are).into_iter())
            .find(|(room, _)| *room == name)
            .and_then(|(_, kind)| u8::try_from(kind?).ok());
        match kind {
            Some(kind) => set_room_acoustics(are, &map_room_name(&module, to), Some(kind), true),
            None => Ok(()),
        }
    }

    /// Writes `scripts` alone (`Project::save_scripts`). Only a whole save can
    /// say that the project is saved again after a file was left alone.
    pub fn save_scripts(
        &mut self,
        scripts: &BTreeMap<String, Vec<u8>>,
    ) -> Result<Vec<String>, String> {
        let left = self.project.save_scripts(scripts)?;
        self.incomplete |= !left.is_empty();
        Ok(left)
    }
}

fn rooms(map: &mut Option<MapFile>) -> Result<&mut Vec<MapRoom>, String> {
    map.as_mut()
        .map(|map| &mut map.rooms)
        .ok_or_else(|| "the project makes no new map".to_string())
}

fn set_map_dry_room(
    map: &mut MapFile,
    module: &str,
    room_name: &str,
    dry: bool,
) -> Result<(), String> {
    let at = map_room(map, module, room_name)?;
    map.rooms[at].dry = dry;
    Ok(())
}

/// Which room of the new map `module` is named `room_name`.
fn map_room(map: &MapFile, module: &str, room_name: &str) -> Result<usize, String> {
    crate::settings::map_room_place(module, room_name)
        .filter(|at| *at < map.rooms.len())
        .ok_or_else(|| format!("the map {module} has no room named {room_name:?}"))
}

fn aim_facing(aim: [f32; 3]) -> f32 {
    if aim[0].abs() < 1e-4 && aim[1].abs() < 1e-4 {
        return 0.0;
    }
    aim[1].atan2(aim[0]).to_degrees()
}

fn finite(numbers: impl IntoIterator<Item = f32>, what: &str) -> Result<(), String> {
    if numbers.into_iter().all(f32::is_finite) {
        Ok(())
    } else {
        Err(format!("{what} must be finite"))
    }
}

pub(crate) fn prop_problem(prop: &Prop) -> Result<(), String> {
    if prop.model.is_empty() {
        return Err("a prop needs a model".into());
    }
    finite(
        prop.position.into_iter().chain([prop.yaw, prop.scale]),
        "a prop's place, turn and scale",
    )?;
    if !(SCALES.0..=SCALES.1).contains(&prop.scale) {
        return Err(format!(
            "a prop's scale must be from {} to {}",
            SCALES.0, SCALES.1
        ));
    }
    if prop.source == Source::Kotor {
        if let Some((low, high)) = prop.bounds {
            finite(low.into_iter().chain(high), "a prop's box")?;
        }
        if !crate::resource_name(&prop.model) {
            return Err(format!("{:?} is not a model's name", prop.model));
        }
    }
    Ok(())
}

pub(crate) fn panel_problem(panel: &Panel) -> Result<(), String> {
    if panel.texture.is_empty() {
        return Err("a panel needs a texture".into());
    }
    finite(
        panel.position.into_iter().chain([panel.yaw, panel.scale]),
        "a panel's place, turn and scale",
    )?;
    if !(SCALES.0..=SCALES.1).contains(&panel.scale) {
        return Err(format!(
            "a panel's scale must be from {} to {}",
            SCALES.0, SCALES.1
        ));
    }
    if (panel.size.iter()).any(|side| !side.is_finite() || *side < SMALLEST_SIDE) {
        return Err(format!("a panel's sides must be {SMALLEST_SIDE} m or more"));
    }
    finite(panel.offset, "a panel's offset")?;
    if !panel.tile.is_finite() || !(TILES.0..=TILES.1).contains(&panel.tile) {
        return Err(format!(
            "a panel's texture must repeat every {} to {} m",
            TILES.0, TILES.1
        ));
    }
    if !crate::resource_name(&panel.texture) {
        return Err(format!("{:?} is not a texture's name", panel.texture));
    }
    Ok(())
}

/// Validates a placed light (finding 71: also rejects negative `cone` or
/// `half`).
pub(crate) fn light_problem(light: &Light) -> Result<(), String> {
    let numbers = light
        .at
        .iter()
        .chain(&light.colour)
        .chain(&light.aim)
        .chain(&light.way)
        .chain([&light.radius, &light.cone, &light.half]);
    if !numbers.copied().all(f32::is_finite) {
        return Err("a light's numbers must be finite".into());
    }
    if light.radius <= 0.0 {
        return Err("Light radius must be greater than 0.".into());
    }
    if light.colour.iter().any(|value| *value < 0.0) {
        return Err("a light's colour cannot be below 0".into());
    }
    if light.cone < 0.0 {
        return Err("Light cone cannot be negative.".into());
    }
    if light.half < 0.0 {
        return Err("Light strip half-length cannot be negative.".into());
    }
    Ok(())
}

pub(crate) fn lamp_problem(lamp: &Lamp) -> Result<(), String> {
    if !crate::resource_name(&lamp.model) {
        return Err(format!("{:?} is not a lamp model's name", lamp.model));
    }
    finite(
        lamp.at.into_iter().chain([lamp.yaw, lamp.pitch, lamp.roll]),
        "a lamp's place and rotation",
    )
}

pub(crate) fn effect_problem(effect: &Effect) -> Result<(), String> {
    if effect.effect.trim().is_empty() {
        return Err("an effect needs an effect file path".into());
    }
    finite(
        effect
            .at
            .into_iter()
            .chain([effect.yaw, effect.pitch, effect.every]),
        "an effect's numbers",
    )?;
    if !(-90.0..=90.0).contains(&effect.pitch) {
        return Err("an effect's pitch must be from -90 to 90 degrees".into());
    }
    if !(EVERY.0..=EVERY.1).contains(&effect.every) {
        return Err(format!(
            "an effect's pace must be from {} to {} seconds",
            EVERY.0, EVERY.1
        ));
    }
    Ok(())
}
