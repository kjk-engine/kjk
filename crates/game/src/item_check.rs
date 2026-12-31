//! `kjk equipment-check`: every row of the list of equipment, looked at in
//! one run, without a window and without pictures.
//!
//! The list (`list.json` of `tools/equipment/item_list.py`) has one row for
//! each look of each item. The check takes the item files of the game that the
//! profile names, puts the clothes on the usual man and the usual woman and
//! gives them the weapons, and measures what comes out (`garments`,
//! `weapons`). One JSON file has the result of each row.
//!
//! The limits are proposals. The owner has not approved them yet.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use asset_odyssey::module::Source;
use asset_odyssey::tables::Tables;
use bevy::math::Vec3;
use fmt_odyssey::ResType;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use vfs::resolver::{Location, Resolver, TextureQuality};

mod apart;
mod characters;
mod cuts;
mod garments;
mod joints;
mod rests;
mod weapons;

/// What is checked.
pub struct Order<'a> {
    /// The list of all rows.
    pub list: &'a Path,
    /// The file with the results. Rows that this run does not check keep the
    /// results that they have there.
    pub out: &'a Path,
    /// The names of the rows or of the designs. Empty for all of them.
    pub only: &'a [String],
    /// How many threads work at once.
    pub threads: usize,
}

/// A row of the list.
#[derive(Debug, Clone, Deserialize)]
struct Row {
    row: String,
    kind: String,
    design: String,
    /// The original models of a garment for the man and the woman.
    #[serde(default)]
    models: Vec<String>,
    /// Each game that has it, with the texture variation of a garment or the
    /// name of a model.
    places: Vec<(String, Value)>,
    /// The files of the items, with the game in front of each name.
    #[serde(default)]
    items: Vec<String>,
}

/// What came out for one row in one game.
#[derive(Default)]
struct Found {
    /// Whether nobody finished its model yet.
    missing: bool,
    wrong: BTreeSet<String>,
    facts: Map<String, Value>,
    /// The time of its newest file, in seconds since 1970.
    newest: u64,
}

impl Found {
    fn missing() -> Self {
        Self {
            missing: true,
            ..Self::default()
        }
    }

    fn wrong(&mut self, what: impl Into<String>) {
        self.wrong.insert(what.into());
    }

    fn fact(&mut self, name: &str, value: impl Into<Value>) {
        self.facts.insert(name.to_string(), value.into());
    }

    fn result(&self) -> &'static str {
        match (self.missing, self.wrong.is_empty()) {
            (true, _) => "missing",
            (_, true) => "passed",
            _ => "failed",
        }
    }

    fn json(&self) -> Value {
        let mut all = self.facts.clone();
        all.insert("result".into(), self.result().into());
        all.insert("checked".into(), seconds(SystemTime::now()).into());
        if !self.missing {
            all.insert("newest_file".into(), self.newest.into());
            all.insert("wrong".into(), json!(self.wrong));
        }
        Value::Object(all)
    }
}

fn seconds(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// Metres as millimetres with two decimals, for the file.
fn mm(metres: f32) -> f64 {
    round(f64::from(metres) * 1000.0)
}

fn round(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

/// The most triangles of each detail level, and the least.
type Triangles = [(usize, usize); 3];

/// The budgets of docs/EQUIPMENT-PLAN.md.
const OUTFIT: Triangles = [(20_000, 35_000), (6_000, 10_000), (1_500, 2_500)];
const WEAPON: Triangles = [(6_000, 10_000), (1_000, 2_000), (300, 600)];
const MASK: Triangles = [(4_000, 8_000), (1_000, 2_000), (300, 500)];
const BODY_MOST: [usize; 3] = [60_000, 15_000, 3_500];

/// The largest side of the colour picture and of the other maps of an outfit
/// at each level. The smallest model has no other maps.
const OUTFIT_COLOUR: [u32; 3] = [2048, 1024, 512];
const OUTFIT_MAPS: [Option<u32>; 3] = [Some(1024), Some(512), None];
/// The same for every picture of a weapon and of a mask.
const WEAPON_PICTURE: [u32; 3] = [1024, 512, 256];

/// The memory on the graphics card for one outfit at the largest level: about
/// 8 MB in the plan. A colour picture of 2048 pixels and three maps of 1024
/// pixels need 9.8 MB together.
const OUTFIT_BYTES: u64 = 10_000_000;

/// Everything that the checks share.
struct Shop<'a> {
    discovery: &'a vfs::Discovery,
    resolver: &'a Resolver,
    /// The game without any mod and without its override folder.
    stock: Resolver,
    game: &'static str,
    index: std::sync::Arc<vfs::DirIndex>,
    /// The modules that hold items of their own, and those that were opened.
    owners: std::sync::OnceLock<BTreeMap<String, String>>,
    modules: Mutex<BTreeMap<String, Option<std::sync::Arc<Resolver>>>>,
    tables: Mutex<Tables>,
}

impl Shop<'_> {
    /// Does `work` with a source that has the file of the item `name`, also
    /// when only one module of the game has it. The files come from the plain
    /// game, because an install can hold a mod that gives an item another model.
    fn with_item<T>(
        &self,
        name: &str,
        work: impl FnOnce(&dyn Source, &mut Tables) -> T,
    ) -> Result<T, String> {
        let scene = crate::viewer::ResolverSource(&self.stock);
        let owner = match self.stock.find(name, ResType::UTI) {
            Some(_) => None,
            None => Some(
                self.module_of(name)
                    .ok_or(format!("the game has no item {name}"))?,
            ),
        };
        let source = crate::viewer::OwnItems {
            scene: &scene,
            owner: (owner.as_deref()).map(crate::viewer::ResolverSource),
        };
        let mut tables = self.tables.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(work(&source, &mut tables))
    }

    fn module_of(&self, item: &str) -> Option<std::sync::Arc<Resolver>> {
        let owners = self
            .owners
            .get_or_init(|| self.stock.module_owners(&self.index, ResType::UTI));
        let module = owners.get(&item.to_ascii_lowercase())?;
        let mut modules = self.modules.lock().unwrap_or_else(PoisonError::into_inner);
        (modules.entry(module.clone()))
            .or_insert_with(|| {
                let opened = self.stock.with_module(&self.index, module);
                opened.ok().map(std::sync::Arc::new)
            })
            .clone()
    }

    /// Notes the time of the file at `place` for `found`.
    fn note(found: &mut Found, place: &Location) {
        let changed = std::fs::metadata(&place.path).and_then(|facts| facts.modified());
        if let Ok(changed) = changed {
            found.newest = found.newest.max(seconds(changed));
        }
    }

    /// Notes the times of the files of the model `name`. False when no mod has
    /// the model.
    fn note_model(&self, found: &mut Found, name: &str) -> bool {
        let Some(file) = (self.resolver.find(name, ResType::MDL)).filter(|file| file.is_mod())
        else {
            return false;
        };
        Self::note(found, file.location);
        if let Some(points) = self.resolver.find(name, ResType::MDX) {
            Self::note(found, points.location);
        }
        true
    }
}

/// A picture of a mod: its sides, and its size on the graphics card.
struct Picture {
    sides: [u32; 2],
    bytes: u64,
}

/// Looks at the picture `name` without reading all of it. `Ok(None)` means
/// that no mod has a picture with this name.
fn picture(shop: &Shop, found: &mut Found, name: &str) -> Result<Option<Picture>, String> {
    /// How long the facts in front of the picture are.
    const HEAD: usize = 128;

    if !shop.resolver.mod_only_texture(name) {
        // A picture of the game under this name would be the original one.
        return Ok(None);
    }
    let Some(file) = shop.resolver.find(name, ResType::TPC) else {
        return Err(format!("the texture {name} is not a TPC file"));
    };
    let place = file.location.clone();
    Shop::note(found, &place);
    let failed = |why: std::io::Error| format!("the texture {name} cannot be read: {why}");
    let mut head = [0u8; HEAD];
    let mut end = Vec::new();
    let mut file = std::fs::File::open(&place.path).map_err(failed)?;
    file.seek(SeekFrom::Start(place.offset)).map_err(failed)?;
    file.read_exact(&mut head).map_err(failed)?;
    let short = |at: usize| u32::from(u16::from_le_bytes([head[at], head[at + 1]]));
    let first = u64::from(u32::from_le_bytes([head[0], head[1], head[2], head[3]]));
    let (wide, high, levels) = (short(8), short(10), u32::from(head[13]).max(1));
    let blocks = |level: u32| -> u64 {
        [wide, high]
            .map(|side| u64::from((side >> level).max(1).div_ceil(4)))
            .iter()
            .product()
    };
    if first == 0 || blocks(0) == 0 {
        return Err(format!(
            "the texture {name} is not packed for the graphics card"
        ));
    }
    let bytes: u64 = (0..levels)
        .map(|level| first / blocks(0) * blocks(level))
        .sum();
    if place.size < HEAD as u64 + bytes {
        return Err(format!("the file of the texture {name} is too short"));
    }
    if levels < wide.max(high).ilog2() + 1 {
        found.wrong(format!("the texture {name} lacks smaller sizes of itself"));
    }
    // The words behind the picture can name further pictures.
    file.seek(SeekFrom::Start(place.offset + HEAD as u64 + bytes))
        .map_err(failed)?;
    let left = place.size - HEAD as u64 - bytes;
    file.take(left).read_to_end(&mut end).map_err(failed)?;
    for line in String::from_utf8_lossy(&end).lines() {
        let mut words = line.split_whitespace();
        let key = words.next().unwrap_or("").to_ascii_lowercase();
        let names_picture = matches!(
            key.as_str(),
            "envmaptexture" | "bumpmaptexture" | "bumpyshinytexture"
        );
        if let Some(other) = words.next().filter(|_| names_picture) {
            let has = |kind| shop.resolver.find(other, kind).is_some();
            if !has(ResType::TPC) && !has(ResType::TGA) {
                found.wrong(format!(
                    "the texture {name} names {other}, which was not found"
                ));
            }
        }
    }
    Ok(Some(Picture {
        sides: [wide, high],
        bytes,
    }))
}

/// The largest side that the pictures of one level may have: the colour
/// picture, and its other maps. None where a map must not exist.
struct Sides {
    colour: u32,
    maps: Option<u32>,
}

/// Looks at the colour picture `name` with its maps, and gives the bytes on the
/// graphics card.
fn pictures(shop: &Shop, found: &mut Found, name: &str, most: &Sides) -> u64 {
    let mut bytes = 0;
    for ending in ["", "_n", "_rm", "_e"] {
        let own = format!("{name}{ending}");
        let limit = match ending {
            "" => Some(most.colour),
            _ => most.maps,
        };
        match picture(shop, found, &own) {
            Err(why) => found.wrong(why),
            // Only a material that glows has a map for it.
            Ok(None) if ending == "_e" || (limit.is_none() && !ending.is_empty()) => {}
            Ok(None) => found.wrong(format!("the texture {own} was not found")),
            Ok(Some(seen)) => {
                bytes += seen.bytes;
                let largest = seen.sides[0].max(seen.sides[1]);
                // The smallest model of an outfit may keep a small map for its
                // lights.
                let limit = limit.or((ending == "_e").then_some(most.colour));
                match limit {
                    None => found.wrong(format!(
                        "the texture {own} is not wanted for the smallest model"
                    )),
                    Some(limit) if largest > limit => found.wrong(format!(
                        "the texture {own} has {largest} pixels, and the limit is {limit}"
                    )),
                    _ => {}
                }
            }
        }
    }
    bytes
}

/// `work` again after a moment when it fails, twice at the most. A program that
/// builds the clothes can be writing one of the files right now.
fn patiently<T>(work: impl Fn() -> Result<T, String>) -> Result<T, String> {
    for _ in 0..2 {
        if let Ok(done) = work() {
            return Ok(done);
        }
        std::thread::sleep(std::time::Duration::from_secs(2));
    }
    work()
}

/// Says when a number of triangles is outside of the budget.
fn budget(found: &mut Found, who: &str, triangles: &[usize], limits: &Triangles) {
    if triangles.len() != limits.len() {
        found.wrong(format!(
            "{who} has {} detail levels, and it needs {}",
            triangles.len(),
            limits.len()
        ));
    }
    for (level, (count, (least, most))) in triangles.iter().zip(limits).enumerate() {
        if !(least..=most).contains(&count) {
            found.wrong(format!(
                "{who} has {count} triangles at level {level}, and the budget is {least} to {most}"
            ));
        }
    }
}

/// The names of the items of `row` in the game `game`.
fn items<'a>(row: &'a Row, game: &str) -> Vec<&'a str> {
    (row.items.iter())
        .filter_map(|item| item.split_once(':'))
        .filter(|(own, _)| *own == game)
        .map(|(_, item)| item)
        .collect()
}

/// Does `work` for each of `things` on several threads, and keeps the order.
fn side_by_side<T: Sync, R: Send>(
    threads: usize,
    things: &[T],
    work: impl Fn(&T) -> R + Sync,
) -> Result<Vec<R>, String> {
    let next = AtomicUsize::new(0);
    let done: Mutex<Vec<(usize, R)>> = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        let jobs: Vec<_> = (0..threads.clamp(1, things.len().max(1)))
            .map(|_| {
                scope.spawn(|| {
                    while let Some((number, thing)) = {
                        let number = next.fetch_add(1, Ordering::Relaxed);
                        things.get(number).map(|thing| (number, thing))
                    } {
                        let result = work(thing);
                        let mut done = done.lock().unwrap_or_else(PoisonError::into_inner);
                        done.push((number, result));
                    }
                })
            })
            .collect();
        (jobs.into_iter()).try_for_each(|job| job.join().map_err(|_| "a thread failed".to_string()))
    })?;
    let mut done = done.into_inner().unwrap_or_else(PoisonError::into_inner);
    done.sort_by_key(|(number, _)| *number);
    Ok(done.into_iter().map(|(_, result)| result).collect())
}

/// The box round `points`.
fn box_of(points: impl Iterator<Item = Vec3>) -> [Vec3; 2] {
    points.fold([Vec3::INFINITY, Vec3::NEG_INFINITY], |[low, high], at| {
        [low.min(at), high.max(at)]
    })
}

/// How far the sides of two boxes are apart at the most.
fn apart(old: [Vec3; 2], new: [Vec3; 2]) -> f32 {
    [0, 1]
        .map(|end| (old[end] - new[end]).abs().max_element())
        .into_iter()
        .fold(0.0, f32::max)
}

/// The result of a whole row: the worst one of its games.
fn whole(row: &Row, games: &Map<String, Value>) -> (&'static str, Vec<String>) {
    let mut wrong = Vec::new();
    let mut worst = "passed";
    let rank = |result: &str| match result {
        "failed" => 3,
        "missing" => 2,
        "unchecked" => 1,
        _ => 0,
    };
    for (game, _) in &row.places {
        let own = games.get(game);
        let result = match own.and_then(|own| own["result"].as_str()) {
            Some("passed") => "passed",
            Some("failed") => "failed",
            Some("missing") => "missing",
            _ => "unchecked",
        };
        if rank(result) > rank(worst) {
            worst = result;
        }
        let faults = own.and_then(|own| own["wrong"].as_array());
        for fault in faults.into_iter().flatten().filter_map(Value::as_str) {
            wrong.push(format!("{game}: {fault}"));
        }
    }
    (worst, wrong)
}

fn read_json(path: &Path) -> Result<Value, String> {
    let text = std::fs::read_to_string(path).map_err(|why| format!("{}: {why}", path.display()))?;
    serde_json::from_str(&text).map_err(|why| format!("{}: {why}", path.display()))
}

/// Checks the rows of `order` in the game of the profile, writes the file with
/// the results, and gives a short table.
pub fn run(
    discovery: &vfs::Discovery,
    resolver: &Resolver,
    order: &Order,
) -> Result<String, String> {
    let start = Instant::now();
    let game = crate::remade::game_name(resolver.game);
    let rows: Vec<Row> = serde_json::from_value(read_json(order.list)?)
        .map_err(|why| format!("{}: {why}", order.list.display()))?;
    let asked = |row: &Row| {
        let named = |name: &String| *name == row.row || *name == row.design || *name == row.kind;
        order.only.is_empty() || order.only.iter().any(named)
    };
    let unknown: Vec<&String> = (order.only.iter())
        .filter(|name| {
            !(rows.iter())
                .any(|row| **name == row.row || **name == row.design || **name == row.kind)
        })
        .collect();
    if !unknown.is_empty() {
        return Err(format!("the list has no row and no design {unknown:?}"));
    }
    let mine: Vec<&Row> = (rows.iter())
        .filter(|row| asked(row) && row.places.iter().any(|(own, _)| own == game))
        .collect();

    let install = crate::installs::open(discovery, resolver.game)?;
    let shop = Shop {
        discovery,
        resolver,
        stock: Resolver::stock(resolver.game, &install.index, TextureQuality::High)
            .map_err(|why| why.to_string())?,
        game,
        index: std::sync::Arc::clone(&install.index),
        owners: std::sync::OnceLock::new(),
        modules: Mutex::default(),
        tables: Mutex::default(),
    };
    let (clothes, others): (Vec<&Row>, Vec<&Row>) =
        mine.into_iter().partition(|row| row.kind == "garment");
    let mut results = garments::check(&shop, &clothes, order.threads)?;
    let clothing = clothes.iter().any(|row| row.design.starts_with('b'));
    let characters = characters::check(&shop, clothing);
    let clothes_done = start.elapsed();
    results.extend(weapons::check(&shop, &others, order.threads)?);

    // The rows of the other game, and those that nobody asked for, keep what
    // the last run found.
    let old = match order.out.exists() {
        true => read_json(order.out)?,
        false => Value::Null,
    };
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    let mut table = String::new();
    let mut all = Map::new();
    for row in &rows {
        let mut games =
            (old["rows"][&row.row]["games"].as_object().cloned()).unwrap_or_else(Map::new);
        if let Some(found) = results.get(&row.row) {
            games.insert(game.to_string(), found.json());
            *counts.entry(found.result()).or_default() += 1;
            if !found.missing {
                table.push_str(&format!("{:<18} {}\n", row.row, found.result()));
                for fault in &found.wrong {
                    table.push_str(&format!("    {fault}\n"));
                }
            }
        }
        let (result, wrong) = whole(row, &games);
        all.insert(
            row.row.clone(),
            json!({"result": result, "wrong": wrong, "games": games}),
        );
    }
    let mut who = old["characters"]
        .as_object()
        .cloned()
        .unwrap_or_else(Map::new);
    for (name, found) in &characters {
        let mut games = who
            .get(*name)
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_else(Map::new);
        games.insert(game.to_string(), found.json());
        who.insert((*name).to_string(), games.into());
        table.push_str(&format!("{name}: {}\n", found.result()));
        for fault in &found.wrong {
            table.push_str(&format!("    {fault}\n"));
        }
    }
    let file = json!({
        "version": 1,
        "note": "The limits are proposals. The owner has not approved them yet.",
        "characters": who,
        "rows": all,
    });
    write(order.out, &file)?;
    let counts: Vec<String> = (counts.iter())
        .map(|(result, count)| format!("{count} {result}"))
        .collect();
    Ok(format!(
        "{table}\n{game}: {} in {:.0} s, of which the clothes took {:.0} s. The results are in {}",
        counts.join(", "),
        start.elapsed().as_secs_f64(),
        clothes_done.as_secs_f64(),
        order.out.display()
    ))
}

/// Writes the file next to its place first, so that a reader never sees half
/// of it.
fn write(path: &Path, file: &Value) -> Result<(), String> {
    let failed = |why: std::io::Error| format!("{}: {why}", path.display());
    let mut text = serde_json::to_string_pretty(file).map_err(|why| why.to_string())?;
    text.push('\n');
    let mut name = path
        .file_name()
        .unwrap_or(std::ffi::OsStr::new(""))
        .to_os_string();
    name.push(format!(".{}", std::process::id()));
    let beside: PathBuf = path.with_file_name(name);
    std::fs::write(&beside, text).map_err(failed)?;
    std::fs::rename(&beside, path).map_err(failed)
}
