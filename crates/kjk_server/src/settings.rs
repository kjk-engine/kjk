//! The settings of a server, from a TOML file that all of its processes read.

use std::collections::BTreeSet;
use std::net::{SocketAddr, ToSocketAddrs};
use std::path::{Path, PathBuf};

use net::session::server::LEAST_RATE;
use toml_edit::{DocumentMut, Item, TableLike};

use crate::ModList;

/// The most universes that a server can have.
const MOST_UNIVERSES: usize = 64;

/// One universe of a server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UniverseSettings {
    /// The record of the planet, moon or station with the port where new players begin.
    pub planet: String,
    /// The records of the star systems that belong to it. A star system that no universe
    /// names belongs to the first one.
    pub systems: Vec<String>,
    /// Where the process waits for players.
    pub listen: SocketAddr,
    /// Where the players find it from outside.
    pub address: SocketAddr,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// Everything that is saved is in here. All processes have to reach it.
    pub folder: PathBuf,
    /// The secret that the processes share (`universe_host::directory::Secret`).
    pub secret: String,
    /// Where the directory waits for the processes.
    pub directory: SocketAddr,
    /// How many players a universe can have.
    pub seats: u8,
    /// How many cells of a universe can run at the same time. Without the setting there are as
    /// many as the players need when all of them are at different places (`sim::cells_for`).
    pub cells: u16,
    /// Whether traders, raiders and patrols fly about.
    pub traffic: bool,
    /// The record of the ships that stand in the ports, and how many there are.
    pub ship: String,
    pub ships: u8,
    /// Players have to know it.
    pub password: Option<String>,
    /// The most that each player is sent, in thousands of bytes per second. With 0 there is no
    /// limit. The lowest limit is that of the network (`net::session::server::LEAST_RATE`).
    pub player_kb_s: u32,
    /// A player in space is sent only the ships that the sensors have found, and hears of the
    /// goods of a ship only after a scan.
    pub hide_unknown_ships: bool,
    /// Players have to have the same build. Without the setting it is that of the program.
    pub build: String,
    /// Record files that change the star systems and the vehicles.
    pub records: Vec<PathBuf>,
    /// The mods of the server. The players need the same ones.
    pub mods: Option<ModList>,
    /// The folders of KOTOR 1 and KOTOR 2. With them ships can land in the areas of KOTOR 1.
    pub games: Option<[PathBuf; 2]>,
    /// A universe is saved after so many seconds in any case.
    pub save_every_s: u32,
    /// So many recordings of each universe are kept. Each one has a minute. With 0 there are
    /// none.
    pub recordings: u16,
    pub universes: Vec<UniverseSettings>,
}

impl Settings {
    /// Reads a file. The paths in it begin at its folder.
    pub fn read(file: &Path) -> Result<Self, String> {
        let named = |why: String| format!("{}: {why}", file.display());
        let text = std::fs::read_to_string(file).map_err(|why| named(why.to_string()))?;
        let folder = file.parent().unwrap_or(Path::new(""));
        Self::parse(&text, folder).map_err(named)
    }

    pub fn parse(text: &str, folder: &Path) -> Result<Self, String> {
        let document: DocumentMut = text
            .parse()
            .map_err(|why: toml_edit::TomlError| why.to_string())?;
        let mut all = Table::of(document.as_table(), "");
        let path = |name: String| folder.join(name);
        let seats = all.number("seats", 32, 1..=i64::from(sim::MAX_SEATS))?;
        let settings = Self {
            folder: path(all.text("folder")?),
            secret: all.text("secret")?,
            directory: all.address("directory")?,
            seats,
            cells: all.number(
                "cells",
                i64::from(sim::cells_for(seats)),
                4..=i64::from(sim::MAX_ACTIVE_CELLS),
            )?,
            traffic: all.flag("traffic", true)?,
            ship: all.text_or("ship", "kjk.vehicles:vehicle/courier")?,
            ships: all.number("ships", 4, 0..=64)?,
            password: match all.has("password") {
                true => Some(all.text("password")?),
                false => None,
            },
            player_kb_s: all.rate("player_kb_s")?,
            hide_unknown_ships: all.flag("hide_unknown_ships", true)?,
            build: all.text_or("build", env!("KJK_GIT_SHA"))?,
            records: all.texts("records")?.into_iter().map(path).collect(),
            mods: match (all.has("profile"), all.has("mods")) {
                (false, false) => None,
                (true, false) => Some(ModList::Profile(path(all.text("profile")?))),
                (false, true) => {
                    let folders = all.texts("mods")?.into_iter().map(path);
                    Some(ModList::Folders(folders.collect()))
                }
                (true, true) => {
                    return Err("a server has a `profile` or a list of `mods`, and not both".into());
                }
            },
            games: match (all.has("kotor1"), all.has("kotor2")) {
                (false, false) => None,
                // The Force powers of KOTOR 2 are in KOTOR 1 too.
                _ => Some([path(all.text("kotor1")?), path(all.text("kotor2")?)]),
            },
            save_every_s: all.number("save_every_s", 30, 1..=3_600)?,
            recordings: all.number("recordings", 0, 0..=10_000)?,
            universes: all.universes()?,
        };
        all.end()?;
        settings.check()?;
        Ok(settings)
    }

    fn check(&self) -> Result<(), String> {
        const LEAST_SECRET: usize = 16;
        if self.secret.len() < LEAST_SECRET {
            return Err(format!("`secret` needs at least {LEAST_SECRET} letters"));
        }
        if self.mods.is_some() && !self.records.is_empty() {
            return Err(
                "`records` and mods do not work together. Put the records into a mod, because the players need them too"
                    .to_string(),
            );
        }
        if self.universes.is_empty() || self.universes.len() > MOST_UNIVERSES {
            return Err(format!("a server has 1 to {MOST_UNIVERSES} `universes`"));
        }
        let mut seen = BTreeSet::new();
        for system in self.universes.iter().flat_map(|one| &one.systems) {
            if !seen.insert(system) {
                return Err(format!("two universes have the star system `{system}`"));
            }
        }
        for (nth, one) in self.universes.iter().enumerate() {
            if one.address.port() == 0 || one.address.ip().is_unspecified() {
                return Err(format!(
                    "the players of the universe {nth} cannot connect to {}. Give it an `address`",
                    one.address
                ));
            }
        }
        Ok(())
    }

    /// The settings of the universe `nth`.
    pub fn universe(&self, nth: u16) -> Result<&UniverseSettings, String> {
        let found = self.universes.get(usize::from(nth));
        found.ok_or_else(|| {
            let count = self.universes.len();
            format!("there is no universe {nth}, because the server has {count}")
        })
    }
}

/// A table of the file. It knows which keys were read, so that a wrong name is found.
struct Table<'a> {
    table: &'a dyn TableLike,
    /// What comes before the keys in an error.
    of: String,
    read: BTreeSet<&'static str>,
}

impl<'a> Table<'a> {
    fn of(table: &'a dyn TableLike, of: &str) -> Self {
        Self {
            table,
            of: of.to_string(),
            read: BTreeSet::new(),
        }
    }

    fn has(&self, key: &str) -> bool {
        self.table.contains_key(key)
    }

    fn get(&mut self, key: &'static str) -> Option<&'a Item> {
        self.read.insert(key);
        self.table.get(key)
    }

    fn wrong(&self, key: &str, needs: &str) -> String {
        format!("{}`{key}` has to be {needs}", self.of)
    }

    fn text(&mut self, key: &'static str) -> Result<String, String> {
        let text = self.get(key).and_then(Item::as_str);
        let text = text.filter(|text| !text.is_empty());
        (text.map(str::to_string)).ok_or_else(|| self.wrong(key, "a text"))
    }

    fn text_or(&mut self, key: &'static str, usual: &str) -> Result<String, String> {
        match self.has(key) {
            true => self.text(key),
            false => Ok(usual.to_string()),
        }
    }

    fn texts(&mut self, key: &'static str) -> Result<Vec<String>, String> {
        let Some(item) = self.get(key) else {
            return Ok(Vec::new());
        };
        let texts = item.as_array().and_then(|all| {
            let texts = all.iter().map(|one| Some(one.as_str()?.to_string()));
            texts.collect::<Option<Vec<_>>>()
        });
        texts.ok_or_else(|| self.wrong(key, "a list of texts"))
    }

    fn flag(&mut self, key: &'static str, usual: bool) -> Result<bool, String> {
        let Some(item) = self.get(key) else {
            return Ok(usual);
        };
        item.as_bool()
            .ok_or_else(|| self.wrong(key, "true or false"))
    }

    fn number<T: TryFrom<i64>>(
        &mut self,
        key: &'static str,
        usual: i64,
        allowed: std::ops::RangeInclusive<i64>,
    ) -> Result<T, String> {
        let number = self.get(key).map_or(Some(usual), Item::as_integer);
        let number = number.filter(|number| allowed.contains(number));
        let number = number.and_then(|number| T::try_from(number).ok());
        let needs = format!("a number from {} to {}", allowed.start(), allowed.end());
        number.ok_or_else(|| self.wrong(key, &needs))
    }

    /// How many thousands of bytes a player is sent in a second, or 0 for no limit.
    fn rate(&mut self, key: &'static str) -> Result<u32, String> {
        const LEAST: i64 = LEAST_RATE.div_ceil(1_000) as i64;
        const MOST: i64 = 100_000;
        let number = self.get(key).map_or(Some(0), Item::as_integer);
        let number = number.filter(|number| *number == 0 || (LEAST..=MOST).contains(number));
        let number = number.and_then(|number| u32::try_from(number).ok());
        let needs = format!("0 or a number from {LEAST} to {MOST}");
        number.ok_or_else(|| self.wrong(key, &needs))
    }

    /// An address such as `127.0.0.1:7400` or `play.example.org:7400`.
    fn address(&mut self, key: &'static str) -> Result<SocketAddr, String> {
        let text = self.text(key)?;
        let found = text.to_socket_addrs().ok().and_then(|mut all| all.next());
        found.ok_or_else(|| self.wrong(key, "an address with a port"))
    }

    fn universes(&mut self) -> Result<Vec<UniverseSettings>, String> {
        let all = self.get("universes").and_then(Item::as_array_of_tables);
        let all = all.ok_or_else(|| self.wrong("universes", "a list of tables"))?;
        let one = |(nth, table): (usize, &toml_edit::Table)| {
            let mut own = Table::of(table, &format!("universe {nth}: "));
            let listen = own.address("listen")?;
            let settings = UniverseSettings {
                planet: own.text("planet")?,
                systems: own.texts("systems")?,
                listen,
                address: match own.has("address") {
                    true => own.address("address")?,
                    false => listen,
                },
            };
            own.end()?;
            Ok(settings)
        };
        all.iter().enumerate().map(one).collect()
    }

    /// Every key of the table was read.
    fn end(self) -> Result<(), String> {
        let mut keys = self.table.iter().map(|(key, _)| key);
        match keys.find(|key| !self.read.contains(key)) {
            Some(key) => Err(format!("{}`{key}` is no setting", self.of)),
            None => Ok(()),
        }
    }
}
