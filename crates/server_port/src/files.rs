//! The areas of KOTOR for a program that draws nothing. `kjk-server` reads them with [`Kotor`].
//! The game has its own installs with mods and profiles, and plans an area in the same way.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

use asset_odyssey::module::{Source, StyleRow};
use fmt_odyssey::ResType;
use fmt_odyssey::tlk::Tlk;
use net::session::InstallRequest;
use record::SpaceAreas;
use session::portraits::Portraits;
use session::{AreaAdditions, AreaCache, Overrides, Request};
use sim::Level;
use sim::motion::AnimTable;
use vfs::resolver::{ModNames, Resolver, TextureQuality};
use vfs::{DirIndex, Game};

use crate::Ports;

/// The area of KOTOR 1 whose level has the tables for the ports.
const TABLES: &str = "end_m01aa";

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
/// ports ([`Level::with_tables_of`]).
pub fn tables() -> InstallRequest {
    InstallRequest {
        game: Game::Kotor1.key().to_string(),
        module: TABLES.to_string(),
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

/// The files of KOTOR 1. The Force powers and the feats of KOTOR 2 are there too, as in the
/// game. Mods in the folder `Override` count, and mods of kjk do not.
pub struct Kotor {
    index: DirIndex,
    base: Resolver,
    modules: BTreeSet<String>,
    anims: Arc<AnimTable>,
    areas: AreaCache,
    /// What the crates of the program put into an area, by the name of the area.
    more: BTreeMap<String, AreaAdditions>,
}

impl Kotor {
    /// Opens KOTOR 1 and KOTOR 2 in their two `folders` for a world with `ports`.
    pub fn open(folders: [&Path; 2], ports: &Ports) -> Result<Self, String> {
        let open = |game: Game, folder: &Path| {
            let named = |why: String| format!("{}: {why}", folder.display());
            let install = vfs::install_at(game, folder).map_err(named)?;
            let index = DirIndex::of_install(&install).map_err(|why| named(why.to_string()))?;
            let base = Resolver::base(game, &index, TextureQuality::High);
            Ok::<_, String>((index, base.map_err(|why| named(why.to_string()))?))
        };
        let (index, mut base) = open(Game::Kotor1, folders[0])?;
        let (_, other) = open(Game::Kotor2, folders[1])?;
        let vehicles = ports.vehicles();
        base.mod_names = Arc::new(ModNames {
            creatures: vehicles.ridden().collect(),
            scripts: vehicles.scripts(),
            animations: Arc::clone(&ports.animations),
        });
        // The levels of the players' games have these too, and a level without them is another one.
        base.lend(&other)
            .map_err(|why| format!("KOTOR 1 does not get the Force powers of KOTOR 2: {why}"))?;
        let modules = base.all_modules().into_iter();
        Ok(Self {
            modules: modules.map(|name| name.to_ascii_lowercase()).collect(),
            index,
            base,
            anims: Arc::clone(&ports.anims),
            areas: AreaCache::default(),
            more: BTreeMap::new(),
        })
    }

    /// The same with what the crates of the program put into the areas of a world with flights. The
    /// games of the players have it too.
    pub fn with_areas(self, areas: Option<&SpaceAreas>) -> Self {
        let areas = areas.into_iter().flat_map(|areas| areas.of(Game::Kotor1));
        let more = areas.map(|area| {
            let additions = AreaAdditions {
                area: Some(Arc::new(area.clone())),
                ja_prop_triangles: Vec::new(),
            };
            (area.module.clone(), additions)
        });
        Self {
            more: more.collect(),
            ..self
        }
    }
}

impl AreaFiles for Kotor {
    fn has(&self, module: &str) -> bool {
        self.modules.contains(&module.to_ascii_lowercase())
    }

    fn modules(&self) -> Vec<String> {
        self.modules.iter().cloned().collect()
    }

    fn level(&self, request: &InstallRequest) -> Result<Level, String> {
        let named = |why: String| format!("the area {}: {why}", request.module);
        let resolver = self.base.with_module(&self.index, &request.module);
        let resolver = resolver.map_err(|why| named(why.to_string()))?;
        let plan = session::plan_with_additions(
            &ResolverSource(&resolver),
            &planned(request),
            Arc::clone(&self.anims),
            Overrides::PLAY,
            Some(&self.areas),
            self.more.get(&request.module.to_ascii_lowercase()),
            &|_| {},
        );
        Ok(plan.map_err(|why| named(why.to_string()))?.level)
    }

    fn faces(&self) -> Option<Portraits> {
        Portraits::read(&ResolverSource(&self.base))
    }
}
