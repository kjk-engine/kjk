//! `ja/cuts/<level>.toml`: how a mod cuts a Jedi Academy level into rooms,
//! so that a new map can place them. The level's own file stays in the
//! player's Jedi Academy install. The cut keeps only the rooms' names and
//! the cuts in the order they were made. Each cut names the room it gives
//! its inside to and the shape the author placed. The fields come from the
//! PR's `JaRooms` type at `c85128f65`.
//!
//! The file's name is the level's path without `maps/` and `.bsp`, with
//! every separator made a `-`. `maps/mp/ffa3.bsp` is `ja/cuts/mp-ffa3.toml`.
//! Lengths are in metres.
//!
//! ```toml
//! schema_version = 1
//! level = "maps/t1_sour.bsp"
//! digest = "9f2c…"
//! rest = "the rest of the level"
//!
//! [[room]]
//! name = "hangar"
//!
//! [[cut]]
//! room = "hangar"
//! up = 12.0
//! down = 1.0
//! margin = 0.1
//! points = [[150.0, -110.0, 2.4], [162.0, -110.0, 2.4], [156.0, -95.0, 2.4]]
//! ```

use serde::{Deserialize, Serialize};

use crate::fields::{Digest, Fields, Out, check_name, finite, push_tables, tables};

/// One cut: the room it gives its inside to, and its shape.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cut {
    /// The room's name, as `CutFile::rooms` lists it.
    pub room: String,
    pub points: Vec<[f32; 3]>,
    pub up: f32,
    pub down: f32,
    pub margin: f32,
}

/// One `ja/cuts/<level>.toml` file.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CutFile {
    /// The level's path in Jedi Academy's files (`maps/t1_sour.bsp`).
    pub level: String,
    /// The BLAKE3 digest of the level's file, as 64 hexadecimal digits.
    /// The game refuses a cut of a level whose file has another digest.
    pub digest: String,
    /// The name of what no cut took.
    pub rest: String,
    /// The rooms' names, in the order they were made.
    pub rooms: Vec<String>,
    /// The cuts, in the order they were made.
    pub cuts: Vec<Cut>,
}

/// Whether `level` is the path of a Jedi Academy level: `maps/`, a name,
/// and `.bsp`, such as `maps/t1_sour.bsp` or `maps/mp/ffa3.bsp`. Every
/// folder of the name has a name too.
pub fn is_level_path(level: &str) -> bool {
    let name = level
        .strip_prefix("maps/")
        .and_then(|rest| rest.strip_suffix(".bsp"));
    name.is_some_and(|name| name.split('/').all(|part| !part.is_empty()))
}

/// The name of the file that keeps `level`'s cut, without `.toml`. It is
/// the level's path without `maps/` and `.bsp`, with `/`, `\` and `:` made
/// `-`, so no level names a file outside `ja/cuts/`.
pub fn file_stem(level: &str) -> String {
    level
        .to_ascii_lowercase()
        .trim_start_matches("maps/")
        .trim_end_matches(".bsp")
        .replace(['/', '\\', ':'], "-")
}

impl Cut {
    const FIELDS: &'static [&'static str] = &["room", "up", "down", "margin", "points"];

    fn read(fields: &Fields<'_>) -> Result<Cut, String> {
        fields.only(Cut::FIELDS)?;
        Ok(Cut {
            room: fields.text("room")?,
            points: fields.points("points")?,
            up: fields.opt_number("up")?.unwrap_or(0.0),
            down: fields.opt_number("down")?.unwrap_or(0.0),
            margin: fields.opt_number("margin")?.unwrap_or(0.0),
        })
    }

    fn write(&self) -> Out {
        let mut out = Out::default()
            .text("room", &self.room)
            .number("up", self.up)
            .number("down", self.down)
            .number("margin", self.margin);
        let points: toml_edit::Array = self
            .points
            .iter()
            .map(|point| crate::fields::floats(point))
            .collect();
        out.0.insert("points", toml_edit::value(points));
        out
    }
}

impl CutFile {
    /// Reads and checks the text of a cut file.
    pub fn parse(text: &str) -> Result<CutFile, String> {
        let document = crate::fields::document(text)?;
        let top = Fields::new(document.as_table(), "the file");
        top.only(&["schema_version", "level", "digest", "rest", "room", "cut"])?;
        let mut rooms = Vec::new();
        for (index, table) in tables(&document, "room")?.into_iter().enumerate() {
            let fields = Fields::new(table, format!("room number {}", index + 1));
            fields.only(&["name"])?;
            rooms.push(fields.text("name")?);
        }
        let mut cuts = Vec::new();
        for (index, table) in tables(&document, "cut")?.into_iter().enumerate() {
            cuts.push(Cut::read(&Fields::new(
                table,
                format!("cut number {}", index + 1),
            ))?);
        }
        let file = CutFile {
            level: top.text("level")?.to_ascii_lowercase(),
            digest: top.text("digest")?.to_ascii_lowercase(),
            rest: top.text("rest")?,
            rooms,
            cuts,
        };
        file.check()?;
        Ok(file)
    }

    /// Refuses a bad value, two rooms with one name, a cut of a room that
    /// is not listed, and a shape of fewer than three points.
    pub fn check(&self) -> Result<(), String> {
        if !is_level_path(&self.level) {
            return Err(format!(
                "the cut's level {:?} is not a level's path, such as maps/t1_sour.bsp",
                self.level
            ));
        }
        let hex = self.digest.len() == 64 && self.digest.bytes().all(|b| b.is_ascii_hexdigit());
        if !hex {
            return Err("the cut's digest is not 64 hexadecimal digits".to_string());
        }
        let mut names = std::collections::BTreeSet::new();
        for room in self.rooms.iter().chain([&self.rest]) {
            check_name("room", room)?;
            if !names.insert(room) {
                return Err(format!("two rooms are named {room:?}"));
            }
        }
        for (index, cut) in self.cuts.iter().enumerate() {
            let owner = format!("cut number {}", index + 1);
            if !self.rooms.contains(&cut.room) {
                return Err(format!(
                    "{owner}: it names the room {:?}, which is not listed",
                    cut.room
                ));
            }
            if cut.points.len() < 3 {
                return Err(format!("{owner}: its shape has fewer than three points"));
            }
            finite(&owner, "points", &cut.points.concat())?;
            finite(
                &owner,
                "up, down and margin",
                &[cut.up, cut.down, cut.margin],
            )?;
            if cut.up < 0.0 || cut.down < 0.0 || cut.margin < 0.0 {
                return Err(format!(
                    "{owner}: its up, down and margin must be at least 0"
                ));
            }
        }
        Ok(())
    }

    /// The file's text. Every number reads back to the same bits.
    pub fn write(&self) -> String {
        let mut document = crate::fields::new_document();
        for (key, text) in [
            ("level", &self.level),
            ("digest", &self.digest),
            ("rest", &self.rest),
        ] {
            document.insert(key, toml_edit::value(text.as_str()));
        }
        push_tables(
            &mut document,
            "room",
            self.rooms
                .iter()
                .map(|name| Out::default().text("name", name).0),
        );
        push_tables(
            &mut document,
            "cut",
            self.cuts.iter().map(|cut| cut.write().0),
        );
        document.to_string()
    }

    /// The digest of the whole cut. A cut always changes the simulation,
    /// because the rooms it makes are solid.
    pub fn sim_digest(&self) -> [u8; 32] {
        let mut digest = Digest::new("kjk-level-data-cut-sim-v1");
        digest
            .text(&self.level)
            .text(&self.digest)
            .text(&self.rest)
            .count(self.rooms.len());
        for room in &self.rooms {
            digest.text(room);
        }
        digest.count(self.cuts.len());
        for cut in &self.cuts {
            digest
                .text(&cut.room)
                .number(cut.up)
                .number(cut.down)
                .number(cut.margin)
                .count(cut.points.len());
            for point in &cut.points {
                digest.numbers(point);
            }
        }
        digest.finish()
    }
}
