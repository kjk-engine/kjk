//! `kjk mod find` looks up the names of things in the player's game: items,
//! looks of characters, Force powers, sounds, models, areas, what stands in an
//! area, and the functions of scripts. Somebody who makes a mod needs these
//! names, and an AI must not guess them.
//!
//! The answer comes from the game with the mods of the active profile. An
//! entry that the game does not have without the mods is marked, and an answer
//! for an AI has it in `untrusted_metadata`.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use asset_odyssey::creature;
use asset_odyssey::module::{AreaIr, Instance, Kind as Placed, ModuleIr, Source, Title};
use asset_odyssey::tables::Tables;
use fmt_odyssey::ResType;
use fmt_odyssey::gff::{Gff, LocString};
use fmt_odyssey::text::CodePage;
use fmt_odyssey::tlk::Tlk;
use fmt_odyssey::twoda::TwoDa;
use kjk_game::installs::Install;
use kjk_game::modules::ResolverSource;
use mod_manager::{Error, ErrorCode, Paths, Result, Service, own, untrusted};
use script_ncs::catalog::{self, Catalog, Value as Constant};
use serde::Serialize;
use serde_json::{Map, Value, json};
use vfs::resolver::Resolver;
use vfs::{Discovery, Game};

use crate::mod_checks::ItemLook;
use crate::mod_places;
use crate::model_numbers;

/// The most entries of one answer.
pub const MOST: usize = 50;

/// The most letters that an entry has of the comment of a script function.
const NOTE_LETTERS: usize = 400;

/// What to look for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum FindKind {
    /// Items: the template, the name, the kind, the icon and the price
    #[value(alias = "item")]
    Items,
    /// The kinds of items, which are the rows of baseitems.2da
    #[value(alias = "base-item")]
    BaseItems,
    /// The looks of characters, which are the rows of appearance.2da
    #[value(alias = "look")]
    Looks,
    /// Force powers, which are rows of spells.2da
    #[value(alias = "power")]
    Powers,
    /// Feats, which are the rows of feat.2da
    #[value(alias = "feat")]
    Feats,
    /// The voices of characters, which are the rows of soundset.2da
    #[value(alias = "soundset")]
    Soundsets,
    /// Sound effects
    #[value(alias = "sound")]
    Sounds,
    /// Tracks of music
    Music,
    /// Pictures on models and in the menus
    #[value(alias = "texture")]
    Textures,
    /// Models
    #[value(alias = "model")]
    Models,
    /// Areas: the code of the module, the name of the area and its file
    #[value(alias = "module")]
    Modules,
    /// Functions and constants of scripts, such as VFX_IMP_HEAL
    #[value(alias = "script")]
    Scripts,
    /// The characters in the area of --module
    #[value(alias = "character")]
    Characters,
    /// The containers in the area of --module
    #[value(alias = "container")]
    Containers,
    /// Every thing that stands in the area of --module, with the containers
    #[value(alias = "object")]
    Objects,
    /// The shops in the area of --module
    #[value(alias = "shop")]
    Shops,
    /// The goods of the shops in the area of --module
    Goods,
    /// The doors in the area of --module
    #[value(alias = "door")]
    Doors,
    /// The waypoints in the area of --module
    #[value(alias = "waypoint")]
    Waypoints,
    /// Free places on the ground of the area of --module, near the thing that
    /// the text names
    #[value(alias = "place")]
    Places,
}

/// The kind with the name `name` as a part of a sentence, such as `base items`.
fn things(name: &str) -> String {
    name.replace('-', " ")
}

impl FindKind {
    /// Every kind.
    pub fn all() -> &'static [FindKind] {
        clap::ValueEnum::value_variants()
    }

    /// The name of the kind in the command.
    pub fn name(self) -> String {
        let value = clap::ValueEnum::to_possible_value(&self);
        value.map_or_else(String::new, |value| value.get_name().to_string())
    }

    /// The kind as a part of a sentence, such as `base items`.
    fn things(self) -> String {
        things(&self.name())
    }

    /// Whether the kind is about what stands in one area.
    fn in_area(self) -> bool {
        use FindKind as K;
        matches!(
            self,
            K::Characters
                | K::Containers
                | K::Objects
                | K::Shops
                | K::Goods
                | K::Doors
                | K::Waypoints
                | K::Places
        )
    }
}

/// What somebody wants to find.
#[derive(Clone, Debug)]
pub struct FindWish {
    pub kind: FindKind,
    /// Words that an entry must have in its names. Without one, the answer has
    /// the first entries.
    pub text: String,
    /// `k1` or `tsl`.
    pub game: String,
    pub module: Option<String>,
}

pub(crate) type Fields = Map<String, Value>;

/// One thing that the game has.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Entry {
    #[serde(flatten)]
    pub fields: Fields,
    /// Whether a mod of the active profile adds or changes the thing.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub from_a_mod: bool,
}

/// The fields that name a thing, which stand first in its line.
const FIRST: [&str; 9] = [
    "near", "shop", "template", "tag", "module", "row", "name", "label", "position",
];

/// The answer of `kjk mod find`.
#[derive(Clone, Debug, Serialize)]
pub struct FindAnswer {
    pub kind: String,
    pub game: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub module: Option<String>,
    pub text: String,
    /// How many things fit the text.
    pub found: usize,
    pub entries: Vec<Entry>,
    /// How many more things fit than the answer has.
    pub more: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Why the active profile does not open, when it does not.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile_error: Option<String>,
}

/// The fields of the answer for an AI with text that no mod wrote: the names
/// of the things of the game itself, and the text that the AI looked for.
pub const KEPT: &[&str] = &["entries", "text"];

impl FindAnswer {
    /// The answer for an AI. The words of mods are in `untrusted_metadata`.
    pub fn for_ai(&self) -> Value {
        let (mods, game): (Vec<&Entry>, Vec<&Entry>) =
            self.entries.iter().partition(|entry| entry.from_a_mod);
        let fields = |entries: Vec<&Entry>| -> Value {
            entries
                .into_iter()
                .map(|entry| json!(entry.fields))
                .collect()
        };
        let mut answer = untrusted::moved(untrusted::json(self), &["profile_error"]);
        answer["entries"] = fields(game);
        if !mods.is_empty() {
            answer[untrusted::KEY]["entries"] = fields(mods);
        }
        answer
    }

    /// The answer as text, one entry on a line.
    pub fn said(&self) -> String {
        let mut lines: Vec<String> = Vec::new();
        for entry in &self.entries {
            let shown = |(name, value): (&String, &Value)| match value {
                Value::String(text) => format!("{name} {text}"),
                other => format!("{name} {other}"),
            };
            let mut fields: Vec<(&String, &Value)> = entry.fields.iter().collect();
            fields.sort_by_key(|(name, _)| {
                let first = FIRST.iter().position(|first| first == name);
                first.unwrap_or(FIRST.len())
            });
            let mut parts: Vec<String> = fields.into_iter().map(shown).collect();
            if entry.from_a_mod {
                parts.push("(from a mod)".into());
            }
            lines.push(parts.join(", "));
        }
        if self.entries.is_empty() {
            let place = self.module.as_ref().map_or("game", |_| "area");
            let text = if self.text.is_empty() {
                String::new()
            } else {
                format!(" with the text {}", self.text)
            };
            lines.push(format!("The {place} has no {}{text}.", things(&self.kind)));
        }
        if self.more > 0 {
            lines.push(format!(
                "{} more fit. Use more words to see fewer of them.",
                self.more
            ));
        }
        lines.extend(self.note.clone());
        lines.extend(self.profile_error.clone());
        lines.join("\n")
    }
}

/// Finds what `wish` asks for in the player's game.
pub fn find(service: &Service, wish: &FindWish) -> Result<FindAnswer> {
    find_in(&kjk_game::discover(), &service.paths, wish)
}

/// Like [`find`], for the games of `discovery` and the profiles in `paths`.
pub fn find_in(discovery: &Discovery, paths: &Paths, wish: &FindWish) -> Result<FindAnswer> {
    let game = Game::from_key(&wish.game)
        .filter(|game| *game != Game::JediAcademy)
        .ok_or_else(|| Error::bad("The game must be k1 or tsl."))?;
    let module = match (&wish.module, wish.kind.in_area()) {
        (Some(module), _) => Some(module.trim().to_ascii_lowercase()),
        (None, false) => None,
        (None, true) => {
            return Err(Error::bad(own!(
                "To find {}, kjk needs the module of the area.",
                wish.kind.things()
            ))
            .hints(
                own!(
                    "find the module by its area's name first, such as kjk mod find modules \"upper city\" --game {}, and then add --module",
                    game.key()
                ),
                own!(
                    "call the tool find with \"kind\": \"modules\", \"text\": \"upper city\", \"game\": \"{}\" to find the module by its area's name, and then call this tool again with \"module\"",
                    game.key()
                ),
            ));
        }
    };
    if discovery.get(game).is_none() {
        return Err(Error::new(
            ErrorCode::GameNotFound,
            own!(
                "kjk did not find {} on this computer.",
                mod_manager::issues::game_name(game)
            ),
        ));
    }
    let unread = |why: String| Error::bad(own!("kjk cannot read the game: {why}."));
    let played = model_numbers::players_game(discovery, Some(paths), game, None).map_err(unread)?;
    let sold = model_numbers::sold_game(discovery, paths, game).map_err(unread)?;
    let wanted = Search::of(&wish.text);
    let look = |install: &Install| -> std::result::Result<Vec<Fields>, String> {
        Look::at(install, module.as_deref())?.entries(wish.kind, &wanted)
    };
    let all = look(&played.install).map_err(Error::bad)?;
    let (fits, found) = wanted.best(wish.kind, all);
    // Whatever the game does not have in the same way as it was sold comes
    // from a mod, from the override folder or from the Steam Workshop. The
    // sold game cannot open an area that a mod adds, so all of it is marked.
    let own: BTreeSet<String> = match fits.is_empty() {
        true => BTreeSet::new(),
        false => (look(&sold).iter().flatten()).map(words).collect(),
    };
    let entries: Vec<Entry> = fits
        .into_iter()
        .map(|fields| Entry {
            from_a_mod: !own.contains(&words(&fields)),
            fields: clean(fields),
        })
        .collect();
    Ok(FindAnswer {
        kind: wish.kind.name(),
        game: game.key(),
        module,
        text: untrusted::clean(&wish.text),
        found,
        more: found - entries.len(),
        entries,
        note: (played.profile_error.is_some()).then(|| {
            "The active profile does not open, so the answer leaves out its mods.".to_string()
        }),
        profile_error: played.profile_error.as_deref().map(untrusted::clean),
    })
}

/// All of `fields` as one text, to compare two entries.
fn words(fields: &Fields) -> String {
    json!(fields).to_string()
}

fn clean(fields: Fields) -> Fields {
    match untrusted::clean_value(Value::Object(fields)) {
        Value::Object(fields) => fields,
        _ => Fields::new(),
    }
}

/// The words that an entry must have.
pub(crate) struct Search {
    whole: String,
    words: Vec<String>,
}

impl Search {
    pub(crate) fn of(text: &str) -> Search {
        let whole = text.trim().to_lowercase();
        Search {
            words: whole.split_whitespace().map(str::to_string).collect(),
            whole,
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    /// Whether the text is one of `words`.
    pub(crate) fn is_one_of(&self, words: &[&str]) -> bool {
        words.contains(&self.whole.as_str())
    }

    /// How well `fields` fits, from 0 for a field that is the text itself. An
    /// entry in which a word is missing does not fit.
    pub(crate) fn fits(&self, fields: &Fields) -> Option<u8> {
        if self.is_empty() {
            return Some(0);
        }
        let (mut names, mut rest) = (Vec::new(), String::new());
        for (key, value) in fields {
            match (key.as_str(), value) {
                ("note", Value::String(text)) => rest = text.to_lowercase(),
                (_, Value::String(text)) => names.push(text.to_lowercase()),
                ("row", Value::Number(row)) => names.push(row.to_string()),
                _ => {}
            }
        }
        let all = |text: &str| self.words.iter().all(|word| text.contains(word));
        if names.contains(&self.whole) {
            Some(0)
        } else if names.iter().any(|name| name.starts_with(&self.whole)) {
            Some(1)
        } else if all(&names.join("\n")) {
            Some(2)
        } else {
            all(&format!("{}\n{rest}", names.join("\n"))).then_some(3)
        }
    }

    /// The best of `entries`, at most [`MOST`] of them, and how many fit. The
    /// free places near a thing fit already.
    fn best(&self, kind: FindKind, entries: Vec<Fields>) -> (Vec<Fields>, usize) {
        let mut fits: Vec<(u8, Fields)> = (entries.into_iter())
            .filter_map(|entry| match kind {
                FindKind::Places => Some((0, entry)),
                _ => Some((self.fits(&entry)?, entry)),
            })
            .collect();
        fits.sort_by_key(|(how, _)| *how);
        let found = fits.len();
        let best = fits.into_iter().take(MOST).map(|(_, entry)| entry);
        (best.collect(), found)
    }
}

/// An opened game, and the area to look at.
pub(crate) struct Look<'a> {
    install: &'a Install,
    resolver: Resolver,
    module: Option<&'a str>,
    talk: Option<Arc<Tlk>>,
    page: CodePage,
}

/// The fields of an entry. A field whose value is `null` or empty is left out.
fn entry<const N: usize>(fields: [(&str, Value); N]) -> Fields {
    let has = |value: &Value| !value.is_null() && value.as_str() != Some("");
    (fields.into_iter())
        .filter(|(_, value)| has(value))
        .map(|(name, value)| (name.to_string(), value))
        .collect()
}

/// A length in metres, or a part of a direction, without needless digits.
pub(crate) fn round(value: f32) -> Value {
    let short = (f64::from(value) * 1000.0).round() / 1000.0;
    // A zero has no sign.
    json!(if short == 0.0 { 0.0 } else { short })
}

pub(crate) fn rounded<const N: usize>(values: [f32; N]) -> Value {
    values.into_iter().map(round).collect()
}

impl<'a> Look<'a> {
    fn at(install: &'a Install, module: Option<&'a str>) -> std::result::Result<Look<'a>, String> {
        if let Some(module) = module
            && !install
                .base()?
                .all_modules()
                .iter()
                .any(|name| name == module)
        {
            return Err(format!(
                "The game has no module {module}. kjk mod find modules lists them."
            ));
        }
        let talk = install.talk();
        Ok(Look {
            install,
            resolver: install.resolver(module)?,
            module,
            page: talk.as_deref().map_or_else(CodePage::default, CodePage::of),
            talk,
        })
    }

    /// `text`, a string of the game's files, as a person reads it.
    fn shown(&self, text: &[u8]) -> String {
        self.page.readable(text).trim().to_string()
    }

    /// The text of the row `strref` of the talk table.
    fn talk_text(&self, strref: Option<i64>) -> String {
        let text = strref
            .and_then(|strref| u32::try_from(strref).ok())
            .and_then(|strref| self.talk.as_ref()?.text(strref));
        text.map_or_else(String::new, |text| self.shown(text))
    }

    /// The text of `name`: its own, or the one of the talk table.
    fn text_of(&self, name: Option<&LocString>) -> String {
        let Some(name) = name else {
            return String::new();
        };
        let own = name.strings.first().map(|(_, text)| self.shown(text));
        own.filter(|text| !text.is_empty())
            .unwrap_or_else(|| self.talk_text(Some(i64::from(name.strref))))
    }

    fn entries(&self, kind: FindKind, wanted: &Search) -> std::result::Result<Vec<Fields>, String> {
        use FindKind as K;
        Ok(match kind {
            K::Items => self.items(),
            K::BaseItems => self.rows("baseitems", |row, table| {
                entry([
                    ("row", json!(row)),
                    ("label", json!(table.text(row, "label"))),
                    ("name", self.talk_text(table.int(row, "name")).into()),
                    ("model", json!(table.resref(row, "itemclass"))),
                ])
            }),
            K::Looks => self.looks(),
            K::Powers => self.powers(),
            K::Feats => self.rows("feat", |row, table| {
                entry([
                    ("row", json!(row)),
                    ("label", json!(table.text(row, "label"))),
                    ("name", self.talk_text(table.int(row, "name")).into()),
                    ("icon", json!(table.resref(row, "icon"))),
                ])
            }),
            K::Soundsets => self.rows("soundset", |row, table| {
                let gender = match table.int(row, "gender") {
                    Some(0) => Some("male"),
                    Some(1) => Some("female"),
                    _ => None,
                };
                entry([
                    ("row", json!(row)),
                    ("label", json!(table.text(row, "label"))),
                    ("name", self.talk_text(table.int(row, "strref")).into()),
                    ("gender", json!(gender)),
                    ("sounds", json!(table.resref(row, "resref"))),
                ])
            }),
            K::Sounds => {
                let mut names = self.names(&[ResType::WAV]);
                names.extend(self.streamed("streamsounds"));
                named(names)
            }
            K::Music => self.music(),
            K::Textures => named(self.names(&[ResType::TPC, ResType::TGA])),
            K::Models => named(self.names(&[ResType::MDL])),
            K::Modules => self.modules(),
            K::Scripts => self.scripts()?,
            K::Goods => self.goods()?,
            K::Places => mod_places::near(self, wanted)?,
            _ => {
                let area = self.area()?;
                let things = area.instances.iter();
                things
                    .filter(|thing| stands(kind, thing))
                    .map(|thing| self.thing(thing))
                    .collect()
            }
        })
    }

    pub(crate) fn source(&self) -> ResolverSource<'_> {
        ResolverSource(&self.resolver)
    }

    /// The names of the files with one of the types `kinds`. With a module,
    /// they are the files of that module only.
    fn names(&self, kinds: &[ResType]) -> BTreeSet<String> {
        let of = |kind: &ResType| match self.module {
            Some(_) => self.resolver.module_names(*kind),
            None => self.resolver.names(*kind),
        };
        kinds.iter().flat_map(of).collect()
    }

    /// The names of the sound files in the folder `folder` of the game.
    fn streamed(&self, folder: &str) -> BTreeSet<String> {
        let layers = self.resolver.streams.iter();
        layers
            .filter(|layer| layer.name.eq_ignore_ascii_case(folder))
            .flat_map(|layer| layer.resources.keys().map(|(name, _)| name.clone()))
            .collect()
    }

    /// An entry for each row of the table `table` that has a label.
    fn rows(&self, table: &str, entry: impl Fn(usize, &TwoDa) -> Fields) -> Vec<Fields> {
        let Some(table) = self.resolver.two_da(table) else {
            return Vec::new();
        };
        (0..table.cells.len())
            .map(|row| entry(row, &table))
            .filter(|entry| entry.contains_key("label"))
            .collect()
    }

    fn items(&self) -> Vec<Fields> {
        let source = self.source();
        let (catalog, _) = session::item_catalog(&source);
        let kinds = self.resolver.two_da("baseitems");
        let mut tables = Tables::default();
        let mut found = Vec::new();
        for template in self.names(&[ResType::UTI]) {
            let Some(uti) = self.gff(&template, ResType::UTI) else {
                continue;
            };
            let kind = uti.root.int("BaseItem");
            let label = kind.and_then(|kind| {
                let row = usize::try_from(kind).ok()?;
                kinds.as_ref()?.text(row, "label")
            });
            let look = ItemLook::of(&source, &template, &mut tables);
            let price = catalog.get(&template).map(|item| item.cost);
            found.push(entry([
                (
                    "name",
                    self.text_of(uti.root.locstring("LocalizedName")).into(),
                ),
                ("base_item", json!(kind)),
                ("base_item_label", json!(label)),
                (
                    "model",
                    json!(
                        look.as_ref()
                            .filter(|look| look.in_hand)
                            .map(|look| &look.model)
                    ),
                ),
                ("icon", json!(look.and_then(|look| look.icon))),
                ("price", json!(price.or_else(|| cost_of(&uti)))),
                ("template", template.into()),
            ]));
        }
        found
    }

    fn looks(&self) -> Vec<Fields> {
        let source = self.source();
        let tables = std::cell::RefCell::new(Tables::default());
        self.rows("appearance", |row, table| {
            let body = u32::try_from(row).ok().and_then(|row| {
                creature::resolve_body_model(&source, row, &mut tables.borrow_mut()).ok()
            });
            entry([
                ("row", json!(row)),
                ("label", json!(table.text(row, "label"))),
                ("name", self.talk_text(table.int(row, "string_ref")).into()),
                ("race", json!(table.text(row, "race"))),
                ("model", json!(body.map(|(model, _)| model))),
                ("head", json!(table.int(row, "normalhead"))),
            ])
        })
    }

    fn powers(&self) -> Vec<Fields> {
        let shapes = session::mod_power_shapes(&self.source());
        self.rows("spells", |row, table| {
            // The other rows are what items and creatures do.
            if table.int(row, "usertype") != Some(1) {
                return Fields::new();
            }
            let side = table.text(row, "goodevil");
            let side = side.and_then(|side| match side.as_str() {
                "G" => Some("light"),
                "E" => Some("dark"),
                _ => None,
            });
            let shape = u16::try_from(row).ok().and_then(|row| shapes.of_row(row));
            entry([
                ("row", json!(row)),
                ("label", json!(table.text(row, "label"))),
                ("name", self.talk_text(table.int(row, "name")).into()),
                ("cost", json!(table.int(row, "forcepoints"))),
                ("side", json!(side)),
                ("icon", json!(table.resref(row, "iconresref"))),
                ("impact_script", json!(table.resref(row, "impactscript"))),
                (
                    "shape",
                    json!(shape.map(|(power, _)| sim::combat::force::shape_name(power))),
                ),
                ("level", json!(shape.map(|(_, level)| level))),
            ])
        })
    }

    fn music(&self) -> Vec<Fields> {
        // The number of a track is its row of ambientmusic.2da, which areas
        // and scripts use.
        let mut rows: BTreeMap<String, usize> = BTreeMap::new();
        if let Some(table) = self.resolver.two_da("ambientmusic") {
            for row in 0..table.cells.len() {
                if let Some(track) = table.resref(row, "resource") {
                    rows.entry(track.to_ascii_lowercase()).or_insert(row);
                }
            }
        }
        (self.streamed("streammusic").into_iter())
            .map(|name| entry([("row", json!(rows.get(&name))), ("name", name.into())]))
            .collect()
    }

    fn modules(&self) -> Vec<Fields> {
        let names = match self.module {
            Some(module) => vec![module.to_string()],
            None => self.resolver.all_modules(),
        };
        let found = session::par_map(&names, |module| {
            let resolver = self.install.resolver(Some(module)).ok()?;
            let ifo = gff(&resolver, "module", ResType::IFO)?;
            let area = ifo.root.resref("Mod_Entry_Area")?;
            let are = gff(&resolver, &area, ResType::ARE)?;
            let name = self.text_of(are.root.locstring("Name"));
            // The makers of the game left some areas without a name.
            let name = Some(name).filter(|name| name != "Untitled");
            Some(entry([
                ("module", module.as_str().into()),
                ("name", json!(name)),
                ("area", area.into()),
            ]))
        });
        found.into_iter().flatten().collect()
    }

    fn scripts(&self) -> std::result::Result<Vec<Fields>, String> {
        let text = self.source().read("nwscript", ResType::NSS);
        let text = text.ok_or("The game has no nwscript.nss, which lists the script functions.")?;
        let text = fmt_odyssey::code_page(&text);
        let Catalog {
            routines,
            constants,
            ..
        } = Catalog::parse(&text).map_err(|error| error.to_string())?;
        let notes = catalog::notes(&text);
        // In KOTOR, kjk adds functions of KOTOR II after the game's own. Some
        // of them have the name of one of the game's own functions. A script
        // that calls the name gets the first one.
        let mut seen = BTreeSet::new();
        let first = routines.iter().filter(|r| seen.insert(r.name.as_str()));
        let functions = first.map(|routine| {
            let note = notes.get(&routine.name).map(|note| short_note(note));
            entry([
                ("name", routine.name.as_str().into()),
                ("what", "function".into()),
                ("declaration", routine.to_string().into()),
                ("note", json!(note)),
            ])
        });
        let constants = constants.iter().map(|constant| {
            entry([
                ("name", constant.name.as_str().into()),
                ("what", "constant".into()),
                (
                    "value",
                    match &constant.value {
                        Constant::Int(value) => json!(value),
                        Constant::Float(value) => json!(value),
                        Constant::String(value) => json!(value),
                    },
                ),
            ])
        });
        Ok(functions.chain(constants).collect())
    }

    fn gff(&self, name: &str, kind: ResType) -> Option<Gff> {
        gff(&self.resolver, name, kind)
    }

    /// The area in which a player enters the module.
    pub(crate) fn area(&self) -> std::result::Result<AreaIr, String> {
        let module = self.module.ok_or("kjk needs the module of the area.")?;
        Ok(entry_area(&self.ir(module)?)?.clone())
    }

    fn ir(&self, module: &str) -> std::result::Result<ModuleIr, String> {
        ModuleIr::build(module, &self.source())
            .map_err(|refusal| format!("kjk cannot read the module {module}, because {refusal}."))
    }

    /// The module of the search, with its ground.
    pub(crate) fn ground(&self) -> std::result::Result<collision_odyssey::ModuleCollision, String> {
        let module = self.module.ok_or("kjk needs the module of the area.")?;
        let options = collision_odyssey::Collision::default().options();
        collision_odyssey::build_module(&self.source(), module, None, &options)
    }

    /// The goods of every shop in the area.
    fn goods(&self) -> std::result::Result<Vec<Fields>, String> {
        let area = self.area()?;
        let (catalog, _) = session::item_catalog(&self.source());
        let shops = area
            .instances
            .iter()
            .filter(|thing| thing.kind == Placed::Store);
        let mut found = Vec::new();
        for shop in shops {
            let Some(utm) = self.gff(&shop.template, ResType::UTM) else {
                continue;
            };
            for goods in utm.root.list("ItemList") {
                let Some(template) = goods.resref("InventoryRes") else {
                    continue;
                };
                let uti = self.gff(&template, ResType::UTI);
                let name = uti
                    .as_ref()
                    .map(|uti| self.text_of(uti.root.locstring("LocalizedName")));
                let price = catalog.get(&template).map(|item| item.cost);
                found.push(entry([
                    ("shop", shop.template.as_str().into()),
                    ("template", template.into()),
                    ("name", json!(name)),
                    ("price", json!(price)),
                    (
                        "endless",
                        json!((goods.int("Infinite") == Some(1)).then_some(true)),
                    ),
                ]));
            }
        }
        Ok(found)
    }

    /// A thing that stands in the area.
    pub(crate) fn thing(&self, thing: &Instance) -> Fields {
        let named = |title: &Title| match title {
            Title::Text(text) => self.shown(text),
            Title::StrRef(strref) => self.talk_text(Some(i64::from(*strref))),
            Title::None => String::new(),
        };
        let names = [named(&thing.name), named(&thing.last_name)];
        let names: Vec<&str> = names
            .iter()
            .map(String::as_str)
            .filter(|name| !name.is_empty())
            .collect();
        let (sin, cos) = collision_odyssey::turn(thing.direction);
        let character = thing.kind == Placed::Creature;
        let turns = character || thing.kind == Placed::Waypoint;
        let utc = character.then(|| self.gff(&thing.template, ResType::UTC));
        let look = utc
            .flatten()
            .and_then(|utc| utc.root.int("Appearance_Type"));
        let leads_to = thing.linked_to.as_ref().map(|(module, _)| module.as_str());
        entry([
            ("tag", self.shown(&thing.tag).into()),
            ("template", thing.template.as_str().into()),
            ("name", names.join(" ").into()),
            ("position", rounded(thing.position)),
            ("facing", json!(turns.then(|| rounded([cos, sin])))),
            ("look", json!(look)),
            ("conversation", thing.conversation.as_str().into()),
            ("model", json!(thing.model)),
            (
                "container",
                json!((thing.container == Some(true)).then_some(true)),
            ),
            ("locked", json!(thing.locked.then_some(true))),
            ("leads_to", json!(leads_to)),
        ])
    }
}

fn gff(resolver: &Resolver, name: &str, kind: ResType) -> Option<Gff> {
    Gff::parse(&ResolverSource(resolver).read(name, kind)?).ok()
}

/// The area in which a player enters the module `ir`.
fn entry_area(ir: &ModuleIr) -> std::result::Result<&AreaIr, String> {
    let entry = ir.areas.iter().find(|area| area.resref == ir.entry_area);
    entry
        .or(ir.areas.first())
        .ok_or_else(|| format!("The module {} has no area.", ir.name))
}

/// Whether `thing` is of the kind `kind`.
fn stands(kind: FindKind, thing: &Instance) -> bool {
    match kind {
        FindKind::Characters => thing.kind == Placed::Creature,
        FindKind::Containers => thing.kind == Placed::Placeable && thing.container == Some(true),
        FindKind::Objects => thing.kind == Placed::Placeable,
        FindKind::Shops => thing.kind == Placed::Store,
        FindKind::Doors => thing.kind == Placed::Door,
        FindKind::Waypoints => thing.kind == Placed::Waypoint,
        _ => false,
    }
}

fn named(names: BTreeSet<String>) -> Vec<Fields> {
    (names.into_iter())
        .map(|name| entry([("name", name.into())]))
        .collect()
}

/// The price that the file of an item names.
fn cost_of(uti: &Gff) -> Option<u32> {
    u32::try_from(uti.root.int("Cost")?).ok()
}

/// The comment `note` of a script function, cut to [`NOTE_LETTERS`].
fn short_note(note: &str) -> String {
    let note = note.split_whitespace().collect::<Vec<_>>().join(" ");
    match note.char_indices().nth(NOTE_LETTERS) {
        Some((end, _)) => format!("{}...", &note[..end]),
        None => note,
    }
}
