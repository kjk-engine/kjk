//! `maps/<module>.toml`: a new map as a recipe. The file names the map's
//! title, the module it is lit as, its rooms, where the player starts and
//! its module scripts. The game builds the map's files from the player's
//! own installs (plan section 5.10). The fields come from the PR's
//! `kjk-map.toml` (its `NewMap` type at `c85128f65`). The PR's
//! separate Jedi Academy map file is not kept. A Jedi Academy room of a map
//! is placed here, beside the KOTOR rooms.
//!
//! ```toml
//! schema_version = 1
//! module = "my_map"
//! title = "The Hidden Hangar"
//! base = "danm13"
//! entry = [0.0, 0.0, 0.0]
//! entry_facing = 90.0
//! ja_sky = "textures/skies/hoth"
//!
//! [module_scripts]
//! Mod_OnModLoad = "my_onload"
//!
//! [[room]]
//! model = "m13aa_01a"
//! from = [100.0, 50.0, 0.0]
//! position = [0.0, 0.0, 0.0]
//! yaw = 90.0
//!
//! [[room]]
//! ja_level = "maps/t1_sour.bsp"
//! ja_room = "hangar"
//! from = [0.0, 0.0, 0.0]
//! position = [20.0, 0.0, 0.0]
//! dry = true
//! ```

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::fields::{Digest, Fields, Out, check_resref, finite, push_tables, tables};
use crate::{Capability, RESREF_LEN, check_module};

/// The longest name of a new map's module. A room's copy is named after the
/// module, an underscore and its number, and that must fit a resref's 16
/// characters for up to 999 rooms.
pub const NAME_LEN: usize = 12;
/// The most rooms a map may have.
pub const MOST_ROOMS: usize = 999;

/// Where a room of a new map comes from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RoomSource {
    /// A room of the game, by its model's resref.
    Kotor { model: String },
    /// A room cut from a Jedi Academy level (`ja/cuts/`), by the level's
    /// path and the room's name.
    Ja { level: String, room: String },
}

/// One room of a new map.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MapRoom {
    pub source: RoomSource,
    /// Where the room's own area places it.
    pub from: [f32; 3],
    /// Where the map places it.
    pub position: [f32; 3],
    /// Degrees it is turned about Z, anticlockwise seen from above.
    pub yaw: f32,
    /// Whether the room keeps the weather out.
    pub dry: bool,
}

/// One `maps/<module>.toml` file.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MapFile {
    /// The new module's name. The file's name must be this name.
    pub module: String,
    /// The name the games show for the module.
    pub title: String,
    /// The module whose area's light, fog and sound the map starts from.
    pub base: String,
    /// Where the player starts, and the way they face (degrees from +X).
    pub entry: [f32; 3],
    pub entry_facing: f32,
    /// The module's scripts (`module.ifo`'s `Mod_OnModLoad` and the
    /// like), by label.
    pub module_scripts: BTreeMap<String, String>,
    /// The Jedi Academy sky box drawn round the map, by the name its six
    /// pictures share. The sky does not change the simulation.
    pub ja_sky: Option<String>,
    pub rooms: Vec<MapRoom>,
}

impl MapRoom {
    const FIELDS: &'static [&'static str] = &[
        "model", "ja_level", "ja_room", "from", "position", "yaw", "dry",
    ];

    fn read(fields: &Fields<'_>, owner: &str) -> Result<MapRoom, String> {
        fields.only(MapRoom::FIELDS)?;
        let source = match (
            fields.opt_text("model")?,
            fields.opt_text("ja_level")?,
            fields.opt_text("ja_room")?,
        ) {
            (Some(model), None, None) => RoomSource::Kotor {
                model: model.to_ascii_lowercase(),
            },
            (None, Some(level), Some(room)) => RoomSource::Ja {
                level: level.to_ascii_lowercase(),
                room,
            },
            _ => {
                return Err(format!(
                    "{owner}: it needs either a model, or a ja_level and a ja_room"
                ));
            }
        };
        Ok(MapRoom {
            source,
            from: fields.numbers("from")?,
            position: fields.numbers("position")?,
            yaw: fields.opt_number("yaw")?.unwrap_or(0.0),
            dry: fields.opt_flag("dry")?.unwrap_or(false),
        })
    }

    fn write(&self) -> Out {
        let out = match &self.source {
            RoomSource::Kotor { model } => Out::default().text("model", model),
            RoomSource::Ja { level, room } => {
                Out::default().text("ja_level", level).text("ja_room", room)
            }
        };
        out.numbers("from", &self.from)
            .numbers("position", &self.position)
            .some(self.yaw != 0.0, |out| out.number("yaw", self.yaw))
            .some(self.dry, |out| out.flag("dry", true))
    }

    fn check(&self, owner: &str) -> Result<(), String> {
        match &self.source {
            RoomSource::Kotor { model } => check_resref(owner, "model", model, RESREF_LEN)?,
            RoomSource::Ja { level, room } if level.trim().is_empty() || room.trim().is_empty() => {
                return Err(format!(
                    "{owner}: its ja_level and ja_room must not be empty"
                ));
            }
            RoomSource::Ja { level, .. } if !crate::cut::is_level_path(level) => {
                return Err(format!(
                    "{owner}: its ja_level {level:?} is not a level's path, such as maps/t1_sour.bsp"
                ));
            }
            RoomSource::Ja { .. } => {}
        }
        finite(owner, "from", &self.from)?;
        finite(owner, "position", &self.position)?;
        finite(owner, "yaw", &[self.yaw])
    }

    fn hash(&self, digest: &mut Digest) {
        match &self.source {
            RoomSource::Kotor { model } => digest.text("kotor").text(model),
            RoomSource::Ja { level, room } => digest.text("ja").text(level).text(room),
        };
        digest
            .numbers(&self.from)
            .numbers(&self.position)
            .number(self.yaw)
            .flag(self.dry);
    }
}

impl MapFile {
    const FIELDS: &'static [&'static str] = &[
        "schema_version",
        "module",
        "title",
        "base",
        "entry",
        "entry_facing",
        "module_scripts",
        "ja_sky",
        "room",
    ];

    /// Reads and checks the text of a map file.
    pub fn parse(text: &str) -> Result<MapFile, String> {
        let document = crate::fields::document(text)?;
        let top = Fields::new(document.as_table(), "the file");
        top.only(MapFile::FIELDS)?;
        let mut module_scripts = BTreeMap::new();
        if let Some(table) = top.opt_table("module_scripts")? {
            for (label, script) in table.iter() {
                let script = script
                    .as_str()
                    .ok_or_else(|| format!("the module script {label:?} is not a script's name"))?;
                module_scripts.insert(label.to_string(), script.to_ascii_lowercase());
            }
        }
        let mut rooms = Vec::new();
        for (index, table) in tables(&document, "room")?.into_iter().enumerate() {
            let owner = format!("room number {}", index + 1);
            rooms.push(MapRoom::read(&Fields::new(table, owner.clone()), &owner)?);
        }
        let map = MapFile {
            module: top.text("module")?,
            title: top.text("title")?,
            base: top.text("base")?.to_ascii_lowercase(),
            entry: top.numbers("entry")?,
            entry_facing: top.number("entry_facing")?,
            module_scripts,
            ja_sky: top
                .opt_text("ja_sky")?
                .map(|sky| sky.to_ascii_lowercase())
                .filter(|sky| !sky.is_empty()),
            rooms,
        };
        map.check()?;
        Ok(map)
    }

    /// Refuses a bad value, a map without rooms and a map with more than
    /// [`MOST_ROOMS`] rooms.
    pub fn check(&self) -> Result<(), String> {
        check_module(&self.module, NAME_LEN)?;
        check_resref("the map", "base", &self.base, RESREF_LEN)?;
        if self.title.trim().is_empty() {
            return Err("the map has an empty title".to_string());
        }
        finite("the map", "entry", &self.entry)?;
        finite("the map", "entry_facing", &[self.entry_facing])?;
        for (label, script) in &self.module_scripts {
            check_resref(
                "the map",
                &format!("module script {label}"),
                script,
                RESREF_LEN,
            )?;
        }
        if self.rooms.is_empty() || self.rooms.len() > MOST_ROOMS {
            return Err(format!(
                "the map has {} rooms, and it must have 1 to {MOST_ROOMS}",
                self.rooms.len()
            ));
        }
        for (index, room) in self.rooms.iter().enumerate() {
            room.check(&format!("room number {}", index + 1))?;
        }
        Ok(())
    }

    /// The file's text. Every number reads back to the same bits.
    pub fn write(&self) -> String {
        let mut document = crate::fields::new_document();
        let top = Out(std::mem::take(document.as_table_mut()))
            .text("module", &self.module)
            .text("title", &self.title)
            .text("base", &self.base)
            .numbers("entry", &self.entry)
            .number("entry_facing", self.entry_facing);
        let top = match &self.ja_sky {
            Some(sky) => top.text("ja_sky", sky),
            None => top,
        };
        *document.as_table_mut() = top.0;
        if !self.module_scripts.is_empty() {
            let mut scripts = toml_edit::Table::new();
            for (label, script) in &self.module_scripts {
                scripts.insert(label, toml_edit::value(script.as_str()));
            }
            document.insert("module_scripts", toml_edit::Item::Table(scripts));
        }
        push_tables(
            &mut document,
            "room",
            self.rooms.iter().map(|room| room.write().0),
        );
        document.to_string()
    }

    /// The digest of the map's simulation part: everything but its sky. A
    /// map always changes the simulation.
    pub fn sim_digest(&self) -> [u8; 32] {
        let mut digest = Digest::new("kjk-level-data-map-sim-v1");
        digest
            .text(&self.module)
            .text(&self.title)
            .text(&self.base)
            .numbers(&self.entry)
            .number(self.entry_facing)
            .count(self.module_scripts.len());
        for (label, script) in &self.module_scripts {
            digest.text(label).text(script);
        }
        digest.count(self.rooms.len());
        for room in &self.rooms {
            room.hash(&mut digest);
        }
        digest.finish()
    }

    /// The capabilities a mod needs for this file. It always needs `maps`,
    /// and `ja_assets` too when a room or the sky comes from Jedi Academy.
    pub fn capabilities(&self) -> Vec<Capability> {
        let ja = self.ja_sky.is_some()
            || self
                .rooms
                .iter()
                .any(|room| matches!(room.source, RoomSource::Ja { .. }));
        let mut needs = vec![Capability::Maps];
        if ja {
            needs.push(Capability::JaAssets);
        }
        needs
    }
}
