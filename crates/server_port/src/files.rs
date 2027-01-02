//! The areas of KOTOR for a program that draws nothing. `kjk-server` reads them with [`Kotor`].
//! The game has its own installs with mods and profiles, and plans an area in the same way.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use asset_odyssey::module::{Source, StyleRow};
use fmt_odyssey::ResType;
use fmt_odyssey::tlk::Tlk;
use level_data::AreaFile;
use net::session::InstallRequest;
use record::{ModSources, RecordDB, SaberStyle, SolvedMod, SpaceAreas, TalkLine};
use session::portraits::Portraits;
use session::{AreaAdditions, AreaCache, Overrides, Request};
use sim::Level;
use sim::motion::AnimTable;
use sim_core::campaign::files_of_area;
use vfs::profile::{Profile, ProfileMount};
use vfs::resolver::{ModNames, Resolver, StockTxiLookup, TextureQuality};
use vfs::{DirIndex, Game, Install};

use crate::Ports;

/// The areas of KOTOR 1 and of KOTOR 2 whose levels have the tables for the ports.
const TABLES: [&str; 2] = ["end_m01aa", "001ebo"];

/// What a resolver has for the plan of a module.
pub struct ResolverSource<'a>(pub &'a Resolver);

/// The lightsaber style `style` of a mod, as the plan of a module takes it.
pub fn saber_style_row(style: &vfs::profile::SaberStyle) -> StyleRow {
    StyleRow {
        id: style.id.clone(),
        base: style.base.clone(),
        skeleton: style.skeleton.clone(),
        moves: [
            style.damage_permille,
            style.swing_time_permille,
            style.block_cost_permille,
        ],
        player: style.player,
        templates: style.templates.clone(),
        tags: style.tags.clone(),
        unlock_feats: style.unlock_feats.clone(),
        display_name: style.display_name.clone(),
        hud_color: style.hud_color,
        by: style.by.clone(),
        load_index: style.load_index,
    }
}

impl Source for ResolverSource<'_> {
    fn read(&self, resref: &str, restype: ResType) -> Option<Vec<u8>> {
        self.0.find(resref, restype)?.location.read().ok()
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

    fn saber_styles(&self) -> Vec<StyleRow> {
        self.0.saber_styles().iter().map(saber_style_row).collect()
    }

    fn mod_creatures(&self) -> Vec<String> {
        self.0.mod_names.creatures.clone()
    }

    fn mod_scripts(&self) -> Vec<String> {
        self.0.mod_names.scripts.clone()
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

    fn voice(&self, resref: &str) -> Option<Vec<u8>> {
        self.0.voice(resref)?.read().ok()
    }

    fn talk(&self) -> Option<Arc<Tlk>> {
        self.0.talk.get()
    }
}

/// What a joined player plans of a module its host installs, or was in
/// when it joined: the same module for as many players (I30 P21), or the
/// digests differ and the host's world is refused.
pub fn planned(install: &InstallRequest) -> Request {
    Request::new(
        &install.game,
        &install.module,
        install.arrival(),
        install.seats,
    )
    .with_players(install.players)
}

/// What a recording keeps of an area, to compare it with the one that a replay loads.
pub fn digest(level: &Level) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"kjk-prepared-cell-v1\0");
    hasher.update(level.name().as_bytes());
    hasher.update(level.resources().as_bytes());
    *hasher.finalize().as_bytes()
}

/// What a server with the files of KOTOR and the games of its players load for the tables of the
/// ports ([`Level::with_tables_of`]). `game` is the one whose characters are there.
pub fn tables(game: Game) -> InstallRequest {
    let [one, two] = TABLES;
    let module = match game {
        Game::Kotor2 => two,
        _ => one,
    };
    InstallRequest {
        game: game.key().to_string(),
        module: module.to_string(),
        arrival: String::new(),
        seats: 1,
        players: 1,
    }
}

/// The areas of a game.
pub trait AreaFiles: Send + Sync {
    /// Whether the game has the area `module`.
    fn has(&self, module: &str) -> bool;

    /// The names of all its areas. The players go into those without landing places through a door
    /// or a script.
    fn modules(&self) -> Vec<String> {
        Vec::new()
    }

    /// The level that `request` names. This can take some seconds.
    fn level(&self, request: &InstallRequest) -> Result<Level, String>;

    /// The faces of the players. The answer is none when the game has no table of them.
    fn faces(&self) -> Option<Portraits> {
        None
    }
}

/// The mods of a profile, for a program that reads the files of the game with them.
pub struct FileMods {
    pub profile: Profile,
    /// The paths in the profile begin here.
    pub folder: PathBuf,
    /// The mods in their load order, and those among them that change the simulation.
    pub solved: Vec<SolvedMod>,
    pub sim_indices: Vec<(u32, usize)>,
    pub sources: ModSources,
    /// The templates of the creatures that the mods can bring into an area.
    pub creatures: Vec<String>,
    /// What the mods put into the areas, by the name of the area.
    pub areas: BTreeMap<String, AreaFile>,
}

/// The settings of the textures that `game` has without the mods of kjk. A mod that only repeats
/// them does not change the simulation. `folders` are those of KOTOR 1 and of KOTOR 2.
pub fn stock_textures(
    game: Game,
    folders: [&Path; 2],
    profile: &Profile,
) -> Result<StockTxiLookup, String> {
    let install = install_of(game, folders)?;
    let index = DirIndex::of_install_for(&install, profile);
    let index = index.map_err(|why| format!("{}: {why}", install.data_root.display()))?;
    Ok(StockTxiLookup::from_index(game, &index))
}

/// The folder of `game` among those of KOTOR 1 and of KOTOR 2.
fn install_of(game: Game, [one, two]: [&Path; 2]) -> Result<Install, String> {
    let folder = match game {
        Game::Kotor2 => two,
        _ => one,
    };
    vfs::install_at(game, folder).map_err(|why| format!("{}: {why}", folder.display()))
}

/// The files of a KOTOR game with the changes of mods, before a program has a world.
pub struct GameFiles {
    game: Game,
    index: DirIndex,
    base: Resolver,
    /// KOTOR 1 gets the Force powers and the feats of KOTOR 2 from here.
    lender: Option<Resolver>,
    records: Option<RecordDB>,
    creatures: Vec<String>,
    areas: BTreeMap<String, AreaFile>,
}

impl GameFiles {
    /// Opens `game`. `folders` are those of KOTOR 1 and of KOTOR 2. Without `mods` only the mods in
    /// the folder `Override` count.
    pub fn open(game: Game, folders: [&Path; 2], mods: Option<&FileMods>) -> Result<Self, String> {
        let install = install_of(game, folders)?;
        let named = |why: String| format!("{}: {why}", install.data_root.display());
        let (index, mut base, mut records) = match mods {
            None => {
                let index = DirIndex::of_install(&install).map_err(|why| named(why.to_string()))?;
                let base = Resolver::base(game, &index, TextureQuality::High);
                (index, base.map_err(|why| named(why.to_string()))?, None)
            }
            Some(mods) => {
                let index = DirIndex::of_install_for(&install, &mods.profile);
                let index = index.map_err(|why| named(why.to_string()))?;
                let mount = ProfileMount::stage_opened(
                    mods.profile.clone(),
                    Some(&mods.folder),
                    &install.data_root,
                    None,
                    &mods.sources.archives(),
                );
                let mount = mount.map_err(|why| why.to_string())?;
                let base = Resolver::base_with_profile(game, &index, TextureQuality::High, &mount);
                let base = base.map_err(|why| named(why.to_string()))?;
                let records = RecordDB::build_with_sim_indices(
                    game,
                    &index,
                    &base,
                    &mods.solved,
                    &mods.sim_indices,
                    &mods.sources,
                );
                (index, base, Some(records.map_err(|why| why.to_string())?))
            }
        };
        records = records.filter(|records| !records.is_empty());
        if let Some(layer) = records.as_ref().and_then(RecordDB::global_layer) {
            base = base.with_layer(layer);
        }
        let lines = records.as_ref().map_or(&[][..], RecordDB::talk_lines);
        if !lines.is_empty() {
            let lines: Vec<_> = lines.iter().map(TalkLine::entry).collect();
            base.talk = base.talk.adding(lines.into());
        }
        if let Some(mods) = mods {
            let (mut shapes, mut styles) = (Vec::new(), Vec::new());
            for &(load_index, place) in &mods.sim_indices {
                let SolvedMod { manifest, root, .. } = &mods.solved[place];
                let source = mods.sources.get(root)?;
                shapes.extend(record::mod_power_shapes_in(&source, &manifest.id)?);
                let own = record::mod_saber_styles_in(&source, &manifest.id)?;
                styles.extend(own.into_iter().map(|style| SaberStyle {
                    load_index,
                    ..style
                }));
            }
            base.power_shapes = shapes.into();
            base.saber_styles = styles.into();
        }
        let lender = match game {
            Game::Kotor1 => Some(Self::open(Game::Kotor2, folders, None)?.base),
            _ => None,
        };
        Ok(Self {
            game,
            index,
            base,
            lender,
            records,
            creatures: mods.map_or_else(Vec::new, |mods| mods.creatures.clone()),
            areas: mods.map_or_else(BTreeMap::new, |mods| mods.areas.clone()),
        })
    }

    /// What the records of the mods change in the files, and the numbers of their lines of text.
    pub fn records(&self) -> Option<&RecordDB> {
        self.records.as_ref()
    }

    /// The row with the label `label` in a table of the game with the changes of the mods.
    pub fn row(&self, table: &str, label: &str) -> Option<u16> {
        u16::try_from(self.base.two_da(table)?.find("label", label)?).ok()
    }

    /// The areas for a world with `ports`.
    pub fn areas(self, ports: &Ports) -> Result<Kotor, String> {
        let mut base = self.base;
        let vehicles = ports.vehicles();
        base.mod_names = Arc::new(ModNames {
            creatures: (self.creatures.into_iter())
                .chain(vehicles.ridden())
                .collect(),
            scripts: vehicles.scripts(),
            animations: Arc::clone(&ports.animations),
        });
        if let Some(lender) = &self.lender {
            // The levels of the players' games have these too, and a level without them is
            // another one.
            base.lend(lender).map_err(|why| {
                format!("KOTOR 1 does not get the Force powers of KOTOR 2: {why}")
            })?;
        }
        let modules = base.all_modules().into_iter();
        Ok(Kotor {
            modules: modules.map(|name| name.to_ascii_lowercase()).collect(),
            game: self.game,
            index: self.index,
            base,
            records: self.records,
            anims: Arc::clone(&ports.anims),
            areas: AreaCache::default(),
            more: self.areas.into_iter().map(added).collect(),
        })
    }
}

/// What a file puts into the area with the name `module`.
fn added((module, area): (String, AreaFile)) -> (String, AreaAdditions) {
    let additions = AreaAdditions {
        area: Some(Arc::new(area)),
        ja_prop_triangles: Vec::new(),
    };
    (module.to_ascii_lowercase(), additions)
}

/// The areas of KOTOR 1 or KOTOR 2. The Force powers and the feats of KOTOR 2 are in KOTOR 1 too,
/// as in the game.
pub struct Kotor {
    game: Game,
    index: DirIndex,
    base: Resolver,
    records: Option<RecordDB>,
    modules: BTreeSet<String>,
    anims: Arc<AnimTable>,
    areas: AreaCache,
    /// What the mods and the crates of the program put into an area, by the name of the area.
    more: BTreeMap<String, AreaAdditions>,
}

impl Kotor {
    /// The areas of KOTOR 1 without mods of kjk, for a world with `ports`. `folders` are those of
    /// KOTOR 1 and of KOTOR 2.
    pub fn open(folders: [&Path; 2], ports: &Ports) -> Result<Self, String> {
        GameFiles::open(Game::Kotor1, folders, None)?.areas(ports)
    }

    /// The same with what the crates of the program put into the areas of a world with flights. The
    /// games of the players have it too. What the mods put there comes after it.
    pub fn with_areas(mut self, areas: Option<&SpaceAreas>) -> Self {
        for area in areas.into_iter().flat_map(|areas| areas.of(self.game)) {
            let name = area.module.to_ascii_lowercase();
            let of_mods = self.more.get(&name).and_then(|more| more.area.clone());
            let of_mods = of_mods.as_deref().map(|area| ("the mods", area));
            let layers = std::iter::once(("kjk", area)).chain(of_mods);
            let merged = level_data::merge_areas(layers).map(|merged| merged.value);
            self.more.extend(merged.map(|area| added((name, area))));
        }
        self
    }
}

impl AreaFiles for Kotor {
    fn has(&self, module: &str) -> bool {
        self.modules
            .contains(&files_of_area(module).to_ascii_lowercase())
    }

    fn modules(&self) -> Vec<String> {
        self.modules.iter().cloned().collect()
    }

    fn level(&self, request: &InstallRequest) -> Result<Level, String> {
        let named = |why: String| format!("the area {}: {why}", request.module);
        // A copy of an area is the same area under another name.
        let files = files_of_area(&request.module);
        let plan = Request {
            module: files.to_string(),
            ..planned(request)
        };
        let resolver = self.base.with_module(&self.index, files);
        let mut resolver = resolver.map_err(|why| named(why.to_string()))?;
        let records = self.records.as_ref();
        if let Some(layer) = records.and_then(|records| records.module_layer(files)) {
            resolver = resolver.with_layer(layer);
        }
        let plan = session::plan_with_additions(
            &ResolverSource(&resolver),
            &plan,
            Arc::clone(&self.anims),
            Overrides::PLAY,
            Some(&self.areas),
            self.more.get(&files.to_ascii_lowercase()),
            &|_| {},
        );
        let level = plan.map_err(|why| named(why.to_string()))?.level;
        Ok(match files == request.module {
            true => level,
            false => level.renamed(&request.module),
        })
    }

    fn faces(&self) -> Option<Portraits> {
        Portraits::read(&ResolverSource(&self.base))
    }
}
