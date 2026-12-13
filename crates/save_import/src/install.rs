//! What an import reads of kjk's install of the game: the scripts'
//! globals, the item and creature templates, the factions' table, a few
//! other tables, and each module's placements in kjk's own order.
//!
//! An `Install` reads the tables it always needs when it is opened. It
//! reads a module's placements and a module's own templates only when an
//! import asks for them, and keeps what it read, so one `Install` serves
//! many imports of the same game.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, OnceLock};

use asset_odyssey::module::Source;
use fmt_odyssey::ResType;
use fmt_odyssey::gff::{Gff, GffStruct, LocString};
use fmt_odyssey::tlk::Tlk;
use fmt_odyssey::twoda::TwoDa;
use rules::rows::RowMaps;
use saves::story::CreatureFlags;
use sim::inventory::{Catalog, ItemFacts};
use sim::module::{Global, ObjectKind, Repute};
use sim::pazaak::Decks;
use vfs::resolver::{Resolver, TextureQuality};
use vfs::{DirIndex, Discovery, Game};

/// A placement of a module as an import matches saved objects with it.
#[derive(Debug, Clone, PartialEq)]
pub struct Placed {
    pub kind: ObjectKind,
    /// The template and the tag, as kjk's roster names the placement
    /// (`sim::reconcile::roster`). The tag is lowercase.
    pub template: String,
    pub tag: String,
    /// Game space, metres. A creature's position is at its feet.
    pub position: [f32; 3],
    /// Degrees from +X.
    pub yaw: f32,
    /// A door's state (0 closed, 1 and 2 open) or a placeable's look, as
    /// the module places it (`sim::snapshot::ObjectState::state`).
    pub state: u8,
    /// Whether a door or placeable is placed locked.
    pub locked: bool,
    /// Whether an encounter is placed active.
    pub active: bool,
    /// A creature's conversation, lowercase, and its template's
    /// `Appearance_Type` and `FactionID`.
    pub conversation: String,
    pub appearance: Option<u16>,
    pub faction: Option<u8>,
    /// The flags a creature's template places it with, as kjk reads them
    /// (`saves::story::CreatureFlags::placed`). Any other placement has
    /// the flags of a creature no template sets.
    pub flags: CreatureFlags,
    /// Whether a mod in kjk's install added the placement, or changed its
    /// template, its tag or its place. The original game's own data for
    /// the module does not have it as it is.
    pub mod_added: bool,
    /// Whether the mod put the placement where the original game's data
    /// has no placement of its kind and tag. A saved object that stands
    /// there shows that the save's game had the mod's version of the
    /// module. A placement whose template alone the mod changed is not one.
    pub mod_placed: bool,
    /// Whether kjk's own encounter overrides added the placement. The
    /// original games never had it.
    pub kjk_added: bool,
}

/// A module of the install as an import needs it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ModuleFacts {
    /// Its placements, in the order a plan of the module numbers them
    /// (`sim::Level::placed`).
    pub placements: Vec<Placed>,
    /// Its area's `MapResX`, where the area has a map. kjk's grid of
    /// explored cells is `cells` columns by rows.
    pub map_res_x: Option<i32>,
    pub cells: Option<[u8; 2]>,
    /// The area's `Unescapable` and `DisableTransit` as the `.are` sets them.
    pub unescapable: bool,
    pub disable_transit: bool,
    /// The module's entry point (`Mod_Entry_X` and the rest): a place in
    /// metres and a facing in degrees.
    pub entry: ([f32; 3], f32),
    /// The layer the area's `.git` comes from when it is not the original
    /// game's own archive of the module, such as
    /// `workshop/485537937/modules/203tel.mod`. Its placements are then
    /// compared with the original game's (`Placed::mod_added`).
    pub layer: Option<String>,
}

/// A creature template, as an import finds a companion's, or the template
/// of a creature that a script made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreatureTemplate {
    /// The resref, lowercase. A template of one module's own archives has
    /// its module in `module`.
    pub template: String,
    pub module: Option<String>,
    /// The creature's first and last names, as the talk table gives them;
    /// empty where it has none.
    pub name: String,
    pub tag: String,
    pub conversation: String,
    pub appearance: Option<u16>,
    /// Its `FactionID`.
    pub faction: Option<u8>,
    /// The flags it places a creature with, as kjk reads them.
    pub flags: CreatureFlags,
}

/// The template of a placeable, a store or a waypoint, as an import finds
/// the template of one that a script made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectTemplate {
    pub kind: ObjectKind,
    /// The resref and the tag, lowercase.
    pub template: String,
    pub tag: String,
    /// A placeable's `Appearance`, a row of `placeables.2da`.
    pub appearance: Option<u16>,
}

/// The template types of the objects other than creatures that scripts
/// make.
const OBJECT_TYPES: [(ObjectKind, ResType); 3] = [
    (ObjectKind::Placeable, ResType::UTP),
    (ObjectKind::Store, ResType::UTM),
    (ObjectKind::Waypoint, ResType::UTW),
];

/// What kjk's install shows of its mods besides its globals and its
/// modules.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sources {
    /// The Steam Workshop items kjk loads, by id, in their load order.
    pub workshop: Vec<u64>,
    /// The compiled scripts in the override folders whose names start as a
    /// known mod names its own (`mods::Known::prefix`), lowercase.
    pub scripts: Vec<String>,
}

/// The rows of tables a save names by number, as the install has them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TableRows {
    pub appearances: usize,
    pub portraits: usize,
    pub classes: usize,
    pub base_items: usize,
    pub planets: usize,
}

/// The parts of an install that an import reads only when it needs them.
/// The real install reads them from the game's files. A test gives them
/// directly.
pub trait Library: Send + Sync {
    /// Every module the install has, lowercase.
    fn modules(&self) -> Vec<String>;
    /// Module `name`'s placements and area, or why they do not read.
    fn module(&self, name: &str) -> Result<ModuleFacts, String>;
    /// The item templates module `name`'s own archives hold, each named for
    /// the module (`fmt_odyssey::own_template`).
    fn own_items(&self, name: &str) -> Vec<ItemFacts>;
    /// The creature templates of the shared data.
    fn creatures(&self) -> Vec<CreatureTemplate>;
    /// The creature templates module `name`'s own archives hold.
    fn own_creatures(&self, name: &str) -> Vec<CreatureTemplate>;
    /// The templates of placeables, stores and waypoints of the shared
    /// data, and those module `name`'s own archives hold.
    fn objects(&self) -> Vec<ObjectTemplate>;
    fn own_objects(&self, name: &str) -> Vec<ObjectTemplate>;
    /// For each resref of `restype` that only modules' own archives hold,
    /// the first module by name that holds it.
    fn owners(&self, restype: ResType) -> BTreeMap<String, String>;
    /// The name of module `name`'s area, as the game shows it, such as
    /// "Endar Spire - Command Module". `None` where the install has no
    /// such module or its area has no name.
    fn area_name(&self, _name: &str) -> Option<String> {
        None
    }
}

/// What the import reads once and keeps.
#[derive(Default)]
struct Kept {
    modules: BTreeMap<String, Arc<Result<ModuleFacts, String>>>,
    area_names: BTreeMap<String, Option<String>>,
    own_items: BTreeMap<String, Arc<Catalog>>,
    own_creatures: BTreeMap<String, Arc<Vec<CreatureTemplate>>>,
    own_objects: BTreeMap<String, Arc<Vec<ObjectTemplate>>>,
}

/// kjk's install of one game, as an import reads it.
pub struct Install {
    pub game: Game,
    /// The globals `globalcat.2da` declares, by lowercase name.
    pub globals: BTreeMap<String, Global>,
    /// The item templates of the shared data.
    pub items: Catalog,
    /// `repute.2da`.
    pub factions: Repute,
    /// `upgrade.2da`'s `template` column by row, lowercase; empty where a
    /// row has none.
    pub upgrades: Vec<String>,
    /// Pazaak's opponent decks and the card each item template is.
    pub decks: Decks,
    /// How the install's `feat.2da` and `spells.2da` rows map to kjk's.
    pub rows: RowMaps,
    pub tables: TableRows,
    /// The placeable appearance of each `bodybag.2da` row, a backpack where
    /// a row has none. A saved body bag has only its appearance.
    pub bags: Vec<u16>,
    /// What the install shows of its mods besides its globals and its
    /// modules (`mods::Fingerprint::of_install`).
    pub sources: Sources,
    /// The install's talk table, which names items, creatures and areas.
    pub talk: Option<Arc<Tlk>>,
    /// The classes and their feat tables as kjk plays them, with KOTOR 2's
    /// companion columns of `feat.2da`.
    pub classes: sim::levels::Classes,
    /// Each feat's name as the game shows it, by its `feat.2da` row in
    /// kjk's order.
    pub feat_names: BTreeMap<u16, String>,
    library: Box<dyn Library>,
    kept: Mutex<Kept>,
    creatures: OnceLock<Vec<CreatureTemplate>>,
    objects: OnceLock<Vec<ObjectTemplate>>,
    item_owners: OnceLock<BTreeMap<String, String>>,
    creature_owners: OnceLock<BTreeMap<String, String>>,
}

impl Install {
    /// An install of `game` made of the parts given; tests build one this
    /// way.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        game: Game,
        globals: BTreeMap<String, Global>,
        items: Catalog,
        factions: Repute,
        upgrades: Vec<String>,
        decks: Decks,
        rows: RowMaps,
        tables: TableRows,
        library: Box<dyn Library>,
    ) -> Install {
        Install {
            game,
            globals,
            items,
            factions,
            upgrades,
            decks,
            rows,
            tables,
            bags: Vec::new(),
            sources: Sources::default(),
            talk: None,
            classes: sim::levels::Classes::default(),
            feat_names: BTreeMap::new(),
            library,
            kept: Mutex::new(Kept::default()),
            creatures: OnceLock::new(),
            objects: OnceLock::new(),
            item_owners: OnceLock::new(),
            creature_owners: OnceLock::new(),
        }
    }

    /// `game`'s install as kjk's discovery found it (the save editor's
    /// `discovery`), or why it does not open.
    pub fn open(discovery: &Discovery, game: Game) -> Result<Install, String> {
        let install = discovery.get(game).ok_or(format!(
            "{}: no install found (set {})",
            game.key(),
            game.env_var()
        ))?;
        let index = DirIndex::of_install(install).map_err(|error| error.to_string())?;
        let mut base = Resolver::base(game, &index, TextureQuality::High)
            .map_err(|error| error.to_string())?;
        // As the game opens KOTOR 1: KOTOR 2's powers are lent where this
        // machine has KOTOR 2, so the rows of the powers read as in play.
        if game == Game::Kotor1
            && let Some(tsl) = discovery.get(Game::Kotor2)
            && let Ok(tsl) = DirIndex::of_install(tsl)
            && let Ok(tsl) = Resolver::base(Game::Kotor2, &tsl, TextureQuality::High)
        {
            let _ = base.lend(&tsl);
        }
        let source = Files(&base);
        let (items, _) = session::item_catalog(&source);
        let decks = session::pazaak_decks(&source, &items);
        let table = |name: &str| {
            source
                .read(name, ResType::TWO_DA)
                .and_then(|bytes| TwoDa::parse(&bytes).ok())
        };
        let count = |name: &str| table(name).map_or(0, |table| table.cells.len());
        let upgrades = table("upgrade").map_or(Vec::new(), |table| {
            (0..table.cells.len())
                .map(|row| {
                    table
                        .resref(row, "template")
                        .map_or_else(String::new, |name| name.to_ascii_lowercase())
                })
                .collect()
        });
        let tables = TableRows {
            appearances: count("appearance"),
            portraits: count("portraits"),
            classes: count("classes"),
            base_items: count("baseitems"),
            planets: count("planetary"),
        };
        let bags = table("bodybag").map_or(Vec::new(), |table| {
            (0..table.cells.len())
                .map(|row| {
                    table
                        .int(row, "appearance")
                        .and_then(|appearance| u16::try_from(appearance).ok())
                        .unwrap_or(sim::remains::BACKPACK)
                })
                .collect()
        });
        let sources = Sources {
            workshop: index.workshop().iter().map(|item| item.id).collect(),
            scripts: source
                .override_names(ResType::NCS)
                .into_iter()
                .filter(|name| crate::mods::Known::by_prefix(game, name).is_some())
                .collect(),
        };
        let talk = base.talk.get();
        let feat_names = table("feat").map_or(BTreeMap::new(), |table| {
            (0..table.cells.len())
                .filter_map(|row| {
                    let strref = u32::try_from(table.int(row, "name")?).ok()?;
                    let name = talk_text(talk.as_deref()?, strref)?;
                    Some((u16::try_from(row).ok()?, name))
                })
                .collect()
        });
        let classes = session::classes::classes(&source);
        let install = Install::new(
            game,
            session::global_catalog(&source),
            items,
            session::faction_table(&source),
            upgrades,
            decks,
            session::rows::row_maps(&source),
            tables,
            Box::new(Disk { game, index, base }),
        );
        Ok(Install {
            bags,
            sources,
            talk,
            classes,
            feat_names,
            ..install
        })
    }

    /// Feat `row` (`feat.2da` in kjk's order) by its name in the game, or by
    /// its row where the install does not name it.
    pub fn feat_name(&self, row: u16) -> String {
        self.feat_names
            .get(&row)
            .cloned()
            .unwrap_or_else(|| format!("feat number {row}"))
    }

    /// The text of `name` as the game shows it: its own text, else its
    /// entry in the install's talk table. `None` where it has neither.
    pub fn text(&self, name: Option<&LocString>) -> Option<String> {
        text(name, self.talk.as_deref())
    }

    /// A creature's first and last names, as the game shows them. `None`
    /// where it has neither.
    pub fn creature_name(&self, creature: &fmt_odyssey::save::Creature) -> Option<String> {
        let name = full_name(
            self.text(creature.first_name.as_ref()),
            self.text(creature.last_name.as_ref()),
        );
        (!name.is_empty()).then_some(name)
    }

    /// The name of the item that template `template` makes, as the talk
    /// table gives it.
    pub fn item_name(&self, template: &str) -> Option<String> {
        let facts = crate::build::item_facts(self, template)?;
        let talk = self.talk.as_deref()?;
        talk_text(talk, facts.name)
    }

    /// The name of module `name`'s area, such as "Endar Spire - Command
    /// Module", read once. `None` where the install does not name it.
    pub fn area_name(&self, name: &str) -> Option<String> {
        if let Some(kept) = self.kept().area_names.get(name) {
            return kept.clone();
        }
        let read = self.library.area_name(name);
        self.kept()
            .area_names
            .insert(name.to_string(), read.clone());
        read
    }

    /// The known mods the install has, and the evidence for each.
    pub fn fingerprint(&self) -> crate::mods::Fingerprint {
        crate::mods::Fingerprint::of_install(self)
    }

    /// `k1` or `tsl`.
    pub fn key(&self) -> &'static str {
        self.game.key()
    }

    pub fn is_tsl(&self) -> bool {
        self.game == Game::Kotor2
    }

    pub fn modules(&self) -> Vec<String> {
        self.library.modules()
    }

    /// Module `name`'s placements and area, read once.
    pub fn module(&self, name: &str) -> Arc<Result<ModuleFacts, String>> {
        if let Some(kept) = self.kept().modules.get(name) {
            return Arc::clone(kept);
        }
        let read = Arc::new(self.library.module(name));
        self.kept()
            .modules
            .insert(name.to_string(), Arc::clone(&read));
        read
    }

    /// The item templates of module `name`'s own archives, read once.
    pub fn own_items(&self, name: &str) -> Arc<Catalog> {
        if let Some(kept) = self.kept().own_items.get(name) {
            return Arc::clone(kept);
        }
        let read = Arc::new(Catalog::new(self.library.own_items(name)));
        self.kept()
            .own_items
            .insert(name.to_string(), Arc::clone(&read));
        read
    }

    /// The creature templates of module `name`'s own archives, read once.
    pub fn own_creatures(&self, name: &str) -> Arc<Vec<CreatureTemplate>> {
        if let Some(kept) = self.kept().own_creatures.get(name) {
            return Arc::clone(kept);
        }
        let read = Arc::new(self.library.own_creatures(name));
        self.kept()
            .own_creatures
            .insert(name.to_string(), Arc::clone(&read));
        read
    }

    /// The creature templates of the shared data, read once.
    pub fn creatures(&self) -> &[CreatureTemplate] {
        self.creatures.get_or_init(|| self.library.creatures())
    }

    /// The templates of placeables, stores and waypoints of the shared
    /// data, read once.
    pub fn objects(&self) -> &[ObjectTemplate] {
        self.objects.get_or_init(|| self.library.objects())
    }

    /// The templates of placeables, stores and waypoints of module
    /// `name`'s own archives, read once.
    pub fn own_objects(&self, name: &str) -> Arc<Vec<ObjectTemplate>> {
        if let Some(kept) = self.kept().own_objects.get(name) {
            return Arc::clone(kept);
        }
        let read = Arc::new(self.library.own_objects(name));
        self.kept()
            .own_objects
            .insert(name.to_string(), Arc::clone(&read));
        read
    }

    /// The `bodybag.2da` row of a body bag of placeable appearance
    /// `appearance`: the first row of that appearance, else row 0.
    pub fn bag_row(&self, appearance: Option<u16>) -> u8 {
        self.bags
            .iter()
            .position(|&row| Some(row) == appearance)
            .and_then(|row| u8::try_from(row).ok())
            .unwrap_or(0)
    }

    /// The module whose own archives hold each item or creature template
    /// the shared data lacks, read once.
    pub fn owners(&self, restype: ResType) -> &BTreeMap<String, String> {
        let cell = if restype == ResType::UTC {
            &self.creature_owners
        } else {
            &self.item_owners
        };
        cell.get_or_init(|| self.library.owners(restype))
    }

    fn kept(&self) -> std::sync::MutexGuard<'_, Kept> {
        self.kept
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// The install on disk.
struct Disk {
    game: Game,
    index: DirIndex,
    base: Resolver,
}

impl Disk {
    fn opened(&self, module: &str) -> Result<Resolver, String> {
        self.base
            .with_module(&self.index, module)
            .map_err(|error| error.to_string())
    }

    /// The layer area `area`'s `.git` comes from and the placements of the
    /// stock module archive `modules/<module>.rim`'s area, when the area kjk
    /// reads comes from somewhere else (a mod). `None` when it is the stock
    /// one, or when the install has no stock archive of the module.
    fn stock(&self, resolver: &Resolver, module: &str, area: &str) -> Option<(String, Vec<Stock>)> {
        let rim = format!("modules/{module}.rim");
        let winner = resolver.find(area, ResType::GIT)?;
        if winner.layer.name.eq_ignore_ascii_case(&rim) {
            return None;
        }
        let layer = winner.layer.name.to_ascii_lowercase();
        let bytes = std::fs::read(self.index.get(&rim)?).ok()?;
        let archive = fmt_odyssey::rim::Rim::parse(&bytes).ok()?;
        let entry = archive.entries.iter().find(|entry| {
            entry.restype == ResType::GIT && entry.resref.eq_ignore_ascii_case(area)
        })?;
        let start = usize::try_from(entry.offset).ok()?;
        let end = start.checked_add(usize::try_from(entry.size).ok()?)?;
        let git = Gff::parse(bytes.get(start..end)?).ok()?;
        Some((layer, stock_placements(&git.root, self.game)))
    }
}

/// The GIT lists of each kind of placement.
const GIT_LISTS: [(ObjectKind, &str); 8] = [
    (ObjectKind::Creature, "Creature List"),
    (ObjectKind::Door, "Door List"),
    (ObjectKind::Placeable, "Placeable List"),
    (ObjectKind::Trigger, "TriggerList"),
    (ObjectKind::Waypoint, "WaypointList"),
    (ObjectKind::Sound, "SoundList"),
    (ObjectKind::Encounter, "Encounter List"),
    (ObjectKind::Store, "StoreList"),
];

/// A placement of a module's stock GIT.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Stock {
    pub kind: ObjectKind,
    /// `TemplateResRef`, or a store's `ResRef`, lowercase.
    pub template: String,
    /// `Tag`, lowercase, when the game takes the placement's tag from the
    /// GIT entry. It does so for waypoints, and for doors in KOTOR 2. Every
    /// other placement takes its tag from its template, whatever its entry
    /// writes (`asset_odyssey::module`).
    pub tag: Option<String>,
    pub position: [f32; 3],
}

impl Stock {
    /// Whether `placed` is this stock placement as the original game has
    /// it: the same kind and template, the same tag when the entry sets
    /// it, at the same place on the ground. The height is left out,
    /// because kjk may set an object on the floor below it.
    fn is(&self, placed: &sim::module::ObjectData) -> bool {
        self.template == fmt_odyssey::resref_of(&placed.template)
            && self.tag.as_ref().is_none_or(|tag| *tag == placed.tag)
            && self.at(placed)
    }

    /// Whether this stock placement stands where `placed` stands, of the
    /// same kind, and with the same tag or the same template.
    fn at(&self, placed: &sim::module::ObjectData) -> bool {
        let [x, y, _] = sim::math::sub(self.position, placed.position);
        let named = self.tag.as_deref() == Some(placed.tag.as_str())
            || self.template == fmt_odyssey::resref_of(&placed.template);
        self.kind == placed.kind && named && x.hypot(y) <= SAME_PLACE_M
    }
}

/// Every placement of a GIT of `game`.
pub(crate) fn stock_placements(git: &GffStruct, game: Game) -> Vec<Stock> {
    let lower = |text: String| text.to_ascii_lowercase();
    let tagged = move |kind: ObjectKind| {
        kind == ObjectKind::Waypoint || (kind == ObjectKind::Door && game == Game::Kotor2)
    };
    GIT_LISTS
        .iter()
        .flat_map(|&(kind, list)| {
            git.list(list).iter().map(move |entry| Stock {
                kind,
                template: entry
                    .resref("TemplateResRef")
                    .or_else(|| entry.resref("ResRef"))
                    .map_or_else(String::new, lower),
                tag: entry
                    .bytes("Tag")
                    .filter(|_| tagged(kind))
                    .map(|tag| lower(fmt_odyssey::code_page(tag))),
                position: git_position(entry),
            })
        })
        .collect()
}

/// Where a GIT entry stands: doors and placeables write `X`, `Y` and `Z`,
/// the rest `XPosition` and the like.
pub(crate) fn git_position(entry: &GffStruct) -> [f32; 3] {
    let axis = |short: &str, long: &str| {
        entry
            .float(short)
            .or_else(|| entry.float(long))
            .unwrap_or(0.0)
    };
    [
        axis("X", "XPosition"),
        axis("Y", "YPosition"),
        axis("Z", "ZPosition"),
    ]
}

/// How far apart (metres) a placement may stand from its stock copy and
/// still be the same.
const SAME_PLACE_M: f32 = 0.05;

impl Library for Disk {
    fn modules(&self) -> Vec<String> {
        self.base.all_modules()
    }

    fn module(&self, name: &str) -> Result<ModuleFacts, String> {
        let resolver = self.opened(name)?;
        let source = Files(&resolver);
        let request = session::Request::new(self.game.key(), name, None, 1);
        let (data, own) =
            session::placements(&source, &request).map_err(|error| error.to_string())?;
        let stock = self.stock(&resolver, name, &data.area);
        let map = source
            .read(&data.area, ResType::ARE)
            .and_then(|bytes| Gff::parse(&bytes).ok())
            .and_then(|are| asset_odyssey::map::AreaMap::read(&are.root));
        let mut templates: BTreeMap<String, Option<GffStruct>> = BTreeMap::new();
        let placements = data
            .objects()
            .enumerate()
            .map(|(number, facts)| {
                let utc = (facts.kind == ObjectKind::Creature)
                    .then(|| {
                        templates
                            .entry(facts.template.clone())
                            .or_insert_with(|| read_gff(&source, &facts.template, ResType::UTC))
                            .clone()
                    })
                    .flatten();
                let stock = stock.as_ref().map(|(_, stock)| stock);
                let mod_added =
                    stock.is_some_and(|stock| !stock.iter().any(|stock| stock.is(&facts)));
                let mod_placed =
                    stock.is_some_and(|stock| !stock.iter().any(|stock| stock.at(&facts)));
                Placed {
                    kind: facts.kind,
                    template: facts.template.clone(),
                    tag: facts.tag.clone(),
                    position: facts.position,
                    yaw: facts.yaw,
                    state: facts.state,
                    locked: facts.opens == sim::module::Opens::Locked,
                    active: facts
                        .encounter
                        .as_ref()
                        .is_some_and(|encounter| encounter.active),
                    conversation: facts.conversation.to_ascii_lowercase(),
                    appearance: utc
                        .as_ref()
                        .and_then(|utc| small(utc.int("Appearance_Type"))),
                    faction: utc.as_ref().and_then(|utc| small(utc.int("FactionID"))),
                    flags: utc
                        .as_ref()
                        .map_or_else(CreatureFlags::default, crate::flags::placed),
                    mod_added: mod_added && number < own,
                    mod_placed: mod_placed && number < own,
                    kjk_added: number >= own,
                }
            })
            .collect();
        Ok(ModuleFacts {
            placements,
            map_res_x: map.map(|map| map.res_x),
            cells: data.map.map(|chart| chart.cells),
            unescapable: data.unescapable,
            disable_transit: data.disable_transit,
            entry: (data.entry.position, data.entry.yaw),
            layer: stock.map(|(layer, _)| layer),
        })
    }

    fn own_items(&self, name: &str) -> Vec<ItemFacts> {
        let Ok(resolver) = self.opened(name) else {
            return Vec::new();
        };
        session::module_item_catalog(&Files(&resolver), name)
            .iter()
            .cloned()
            .collect()
    }

    fn creatures(&self) -> Vec<CreatureTemplate> {
        let source = Files(&self.base);
        sorted(source.names(ResType::UTC))
            .iter()
            .filter_map(|name| creature_template(&source, name, None))
            .collect()
    }

    fn own_creatures(&self, name: &str) -> Vec<CreatureTemplate> {
        let Ok(resolver) = self.opened(name) else {
            return Vec::new();
        };
        let source = Files(&resolver);
        sorted(source.own_names(ResType::UTC))
            .iter()
            .filter_map(|template| creature_template(&source, template, Some(name)))
            .collect()
    }

    fn objects(&self) -> Vec<ObjectTemplate> {
        let source = Files(&self.base);
        object_templates(&source, |restype| source.names(restype))
    }

    fn own_objects(&self, name: &str) -> Vec<ObjectTemplate> {
        let Ok(resolver) = self.opened(name) else {
            return Vec::new();
        };
        let source = Files(&resolver);
        object_templates(&source, |restype| source.own_names(restype))
    }

    fn owners(&self, restype: ResType) -> BTreeMap<String, String> {
        self.base.module_owners(&self.index, restype)
    }

    /// The `Name` of the module's entry area, else the module's own
    /// `Mod_Name`.
    fn area_name(&self, name: &str) -> Option<String> {
        let resolver = self.opened(name).ok()?;
        let source = Files(&resolver);
        let talk = resolver.talk.get();
        let ifo = read_gff(&source, "module", ResType::IFO)?;
        let named = |text| crate::names::area_name(text, name);
        ifo.resref("Mod_Entry_Area")
            .and_then(|area| read_gff(&source, &area, ResType::ARE))
            .and_then(|are| named(text(are.locstring("Name"), talk.as_deref())))
            .or_else(|| named(text(ifo.locstring("Mod_Name"), talk.as_deref())))
    }
}

/// The text of `name` as the game shows it: its first string of its own,
/// else its entry in `talk`. `None` where it has neither, or only blanks.
pub(crate) fn text(name: Option<&LocString>, talk: Option<&Tlk>) -> Option<String> {
    let name = name?;
    name.strings
        .first()
        .map(|(_, bytes)| fmt_odyssey::code_page(bytes))
        .filter(|text| !text.trim().is_empty())
        .or_else(|| talk_text(talk?, name.strref))
}

/// Entry `strref` of `talk`, where it has text.
fn talk_text(talk: &Tlk, strref: u32) -> Option<String> {
    let text = fmt_odyssey::code_page(talk.text(strref)?);
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_string())
}

/// A first and a last name as one, as the game shows a creature's name.
pub(crate) fn full_name(first: Option<String>, last: Option<String>) -> String {
    match (first, last) {
        (Some(first), Some(last)) => format!("{first} {last}"),
        (Some(name), None) | (None, Some(name)) => name,
        (None, None) => String::new(),
    }
}

/// Creature template `name` as `source` has it, of `module`'s own archives
/// when one is named.
fn creature_template(
    source: &dyn Source,
    name: &str,
    module: Option<&str>,
) -> Option<CreatureTemplate> {
    let root = read_gff(source, name, ResType::UTC)?;
    let talk = source.talk();
    let named = |label: &str| text(root.locstring(label), talk.as_deref());
    Some(CreatureTemplate {
        template: name.to_ascii_lowercase(),
        module: module.map(str::to_string),
        name: full_name(named("FirstName"), named("LastName")),
        tag: lower_text(&root, "Tag"),
        conversation: lower_text(&root, "Conversation"),
        appearance: small(root.int("Appearance_Type")),
        faction: small(root.int("FactionID")),
        flags: crate::flags::placed(&root),
    })
}

/// The templates of placeables, stores and waypoints `source` has, named
/// by `names` for each template type.
fn object_templates(
    source: &dyn Source,
    names: impl Fn(ResType) -> Vec<String>,
) -> Vec<ObjectTemplate> {
    OBJECT_TYPES
        .iter()
        .flat_map(|&(kind, restype)| {
            sorted(names(restype)).into_iter().filter_map(move |name| {
                let root = read_gff(source, &name, restype)?;
                Some(ObjectTemplate {
                    kind,
                    template: name.to_ascii_lowercase(),
                    tag: lower_text(&root, "Tag"),
                    appearance: (kind == ObjectKind::Placeable)
                        .then(|| small(root.int("Appearance")))
                        .flatten(),
                })
            })
        })
        .collect()
}

/// `names` sorted, each once.
fn sorted(mut names: Vec<String>) -> Vec<String> {
    names.sort();
    names.dedup();
    names
}

/// A text or resref field of `root`, lowercase; empty where it has none.
fn lower_text(root: &GffStruct, label: &str) -> String {
    root.bytes(label)
        .map(|bytes| fmt_odyssey::code_page(bytes).to_ascii_lowercase())
        .or_else(|| root.resref(label).map(|name| name.to_ascii_lowercase()))
        .unwrap_or(String::new())
}

/// GFF `name` of `restype`'s root, if it reads.
fn read_gff(source: &dyn Source, name: &str, restype: ResType) -> Option<GffStruct> {
    let bytes = source.read(name, restype)?;
    Gff::parse(&bytes).ok().map(|gff| gff.root)
}

/// `value` if it fits the narrower number.
fn small<T: TryFrom<i64>>(value: Option<i64>) -> Option<T> {
    value.and_then(|value| T::try_from(value).ok())
}

/// A resolver as a module reader's source, as the game opens one.
pub(crate) struct Files<'a>(pub &'a Resolver);

impl Source for Files<'_> {
    fn read(&self, resref: &str, restype: ResType) -> Option<Vec<u8>> {
        self.0.find(resref, restype)?.location.read().ok()
    }

    fn exists(&self, resref: &str, restype: ResType) -> bool {
        self.0.find(resref, restype).is_some()
    }

    fn names(&self, restype: ResType) -> Vec<String> {
        self.0.names(restype)
    }

    fn own_names(&self, restype: ResType) -> Vec<String> {
        self.0.module_names(restype)
    }

    fn override_names(&self, restype: ResType) -> Vec<String> {
        self.0.override_names(restype)
    }

    fn talk(&self) -> Option<Arc<fmt_odyssey::tlk::Tlk>> {
        self.0.talk.get()
    }

    fn lent_script(&self, resref: &str) -> bool {
        vfs::lent::lent_script(self.0, resref)
    }

    fn door_tag_from_git(&self) -> bool {
        self.0.game == Game::Kotor2
    }

    fn lent_icon_map(&self) -> BTreeMap<u16, u16> {
        self.0.lent_icon_map()
    }

    fn power_shapes(&self) -> Vec<(String, String, u8)> {
        self.0.power_shape_rows()
    }
}
