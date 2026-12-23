//! The level each room of a level's bake aims at (`docs/LEVEL-EDIT.md`,
//! "Lights"): the bake of the fitted lights (`kjk detail-bake`) scales each
//! room's light to a level. `data/lights/bake.toml` says where a module's
//! levels come from; a module with `levels` names a file of
//! `data/lights/levels/` with one line for each room, its name and its
//! level. The level editor shows each room's level and changes the file.

use std::collections::BTreeMap;

use toml_edit::{DocumentMut, Item, value};

use crate::area::blocks;

/// A levels file's levels, by room (lowercase).
pub fn read_levels(text: &str) -> BTreeMap<String, f32> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let room = words.next()?.to_ascii_lowercase();
            let level = words.next()?.parse::<f32>().ok()?;
            Some((room, level))
        })
        .collect()
}

/// A levels file holding `levels`. Each line of `old` (the file as it
/// was) stays as it is, but for a room whose level changed, which gets
/// the new level, and a room that has none any more, whose line goes. A
/// room the file has no line for gets one at the end. Without `old`, the
/// file is `note` as a comment, then a line for each room.
pub fn write_levels(old: Option<&str>, levels: &BTreeMap<String, f32>, note: &str) -> String {
    let mut out = String::new();
    let mut written: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    match old {
        Some(text) => {
            for line in text.lines() {
                let mut words = line.split_whitespace();
                let room = words.next().filter(|word| !word.starts_with('#'));
                let stated = words.next().and_then(|word| word.parse::<f32>().ok());
                match (room, stated) {
                    (Some(room), Some(stated)) => {
                        let room = room.to_ascii_lowercase();
                        match levels.get(&room) {
                            Some(level) if *level == stated => out.push_str(line),
                            Some(level) => out.push_str(&format!("{room} {level:.4}")),
                            None => continue,
                        }
                        written.insert(room);
                    }
                    _ => out.push_str(line),
                }
                out.push('\n');
            }
        }
        None => out.push_str(&format!("# {note}\n")),
    }
    for (room, level) in levels {
        if !written.contains(room) {
            out.push_str(&format!("{room} {level:.4}\n"));
        }
    }
    out
}

/// What `bake.toml` says of a module's bake, as the editor shows it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BakeEntry {
    /// Whether the module has an entry of its own (else `[default]`'s).
    pub own: bool,
    pub share: Option<f32>,
    pub ceiling: Option<f32>,
    /// `original`, `lit` or `live`.
    pub of: String,
    /// Its levels file, relative to the light data.
    pub levels: Option<String>,
    /// Whether the even light fills what the lamps cannot.
    pub even: bool,
    /// Whether a room its lamps cannot light takes its own stored light for
    /// the rest (`fill = "stored"`, `kjk detail-bake --fill-stored`). The
    /// bake then writes `fill.txt` beside its lightmaps.
    pub fill_stored: bool,
    /// The least and the most a room's lamps are scaled by (`--least`,
    /// `--most`), where the entry sets them.
    pub least: Option<f32>,
    pub most: Option<f32>,
    /// The most a room's lamps are scaled by in the light that characters,
    /// doors and placeables take (`models_most`, `--models-most`), where the
    /// entry sets it.
    pub models_most: Option<f32>,
    /// The least share of its stored linear light each texel of a baked
    /// lightmap shows in the game (`floor`, `--floor`). The bake then
    /// writes `floor.txt` beside its lightmaps.
    pub floor: Option<f32>,
    /// Whether every room with a lightmapped mesh is baked
    /// (`every_room = true`, `--every-room`).
    pub every_room: bool,
    /// Whether the backdrop keeps its stored light
    /// (`backdrop = "stored"`, `--stored-backdrop`).
    pub stored_backdrop: bool,
    /// What every level of the entry's levels file is times (`scale`).
    pub scale: Option<f32>,
    /// Whether the game shows the rooms' surfaces with no lightmap dark
    /// under the bake (`dark_unlit = true`). The bake's folder then holds
    /// `unlit.txt`.
    pub dark_unlit: bool,
    pub sun: bool,
    /// The sun and sky as `kjk detail-bake --sun` takes them: the numbers
    /// of `toward`, `colour`, `sky`, `toward2` and `colour2`, then `width`,
    /// as `tools/light-kinds/bake.sh` passes them.
    pub sun_args: Option<String>,
    /// The sun's skylights as `--skylights` takes them, by node name.
    pub skylights: Option<String>,
    /// No room counts as under a roof (`open_sky = true`, `--open-sky`).
    pub open_sky: bool,
    /// The rooms that are the area's sky (`sky_rooms`, `--sky-rooms`).
    pub sky_rooms: Vec<String>,
    /// The lightmaps leave out the suns' direct light, which the game then
    /// draws live (`indirect_sun = true`, `--indirect-sun`).
    pub indirect_sun: bool,
    /// The sky's other numbers, by their key: `sky_horizon`, `sky_mist`,
    /// `sky_least`, `sky_least_walls`, `sky_mist_gain` and
    /// `sky_bounce_gain` become `--sky-horizon` and so on.
    pub sky: Vec<(String, f32)>,
    /// How many times the sky's light bounces (`sky_bounces`,
    /// `--sky-bounces`), a whole number of 1 or more.
    pub sky_bounces: Option<u32>,
    /// Whether the least sky share stays out of the light's direction
    /// (`sky_least_undirected = true`, `--sky-least-undirected`).
    pub sky_least_undirected: bool,
    /// Whether the bounces' light fields are smoothed on the main
    /// processor (`fields = "cpu"`), as the batch bake did before kjk
    /// Studio's bake that stays open. By default they stay on the graphics
    /// card (`--gpu-fields`), in Studio and in the batch bake alike.
    pub cpu_fields: bool,
    /// The entry's settings that cannot be used, each with why. A bake of
    /// an entry with a problem is refused.
    pub problems: Vec<String>,
}

/// The sky's numbers of a bake entry (`BakeEntry::sky`), in the order they
/// become flags.
pub const SKY_KEYS: [&str; 6] = [
    "sky_horizon",
    "sky_mist",
    "sky_least",
    "sky_least_walls",
    "sky_mist_gain",
    "sky_bounce_gain",
];

impl BakeEntry {
    /// The flags of `kjk detail-bake` that the entry sets, besides the sun
    /// (`sun_args`), the skylights and the room levels: those of
    /// `measure_flags`, then `--no-even`,
    /// `--fill-stored`, `--every-room`, `--stored-backdrop`, `--open-sky`,
    /// `--sky-rooms`, `--least`, `--most`, `--models-most`, `--floor`, the
    /// sky's numbers, `--sky-bounces` and `--sky-least-undirected`. One argument an item.
    /// Studio and `tools/light-kinds/bake.sh` both pass these.
    pub fn flags(&self) -> Vec<String> {
        let mut flags = self.measure_flags();
        for (on, flag) in [
            (!self.even, "--no-even"),
            (self.fill_stored, "--fill-stored"),
            (self.stored_backdrop, "--stored-backdrop"),
            (self.open_sky, "--open-sky"),
            (self.indirect_sun, "--indirect-sun"),
        ] {
            if on {
                flags.push(flag.into());
            }
        }
        let numbers = [
            ("least", self.least),
            ("most", self.most),
            ("models_most", self.models_most),
            ("floor", self.floor),
        ]
        .into_iter()
        .filter_map(|(key, value)| Some((key.to_string(), value?)))
        .chain(self.sky.iter().cloned());
        for (key, value) in numbers {
            flags.extend([format!("--{}", key.replace('_', "-")), value.to_string()]);
        }
        if let Some(bounces) = self.sky_bounces {
            flags.extend(["--sky-bounces".into(), bounces.to_string()]);
        }
        if self.sky_least_undirected {
            flags.push("--sky-least-undirected".into());
        }
        flags
    }

    /// Whether the bake lights fewer rooms than the measuring run of
    /// `tools/light-kinds/rebake.sh`, which takes only `measure_flags` and
    /// the sun. A bake with a stored backdrop and no sun leaves out a room with
    /// no walkable face that lies away from the walkable rooms, unless it
    /// lights every room (`--every-room`). The measuring run has no stored
    /// backdrop, so it lights that room and gives it a level.
    pub fn lights_fewer_rooms(&self) -> bool {
        self.stored_backdrop && self.sun_args.is_none() && !self.every_room
    }

    /// The flags of `flags` that a bake which only measures the rooms'
    /// levels passes too: those of `room_flags`, and `--gpu-fields` unless
    /// the entry smooths the bounces' fields on the main processor
    /// (`cpu_fields`). The measuring runs of `tools/light-kinds/rebake.sh`
    /// and of kjk Studio pass these.
    pub fn measure_flags(&self) -> Vec<String> {
        let mut flags = self.room_flags();
        if !self.cpu_fields {
            flags.push("--gpu-fields".into());
        }
        flags
    }

    /// The flags of `flags` that choose which rooms the bake lights:
    /// `--every-room` and `--sky-rooms`. A bake that only measures the
    /// rooms' levels passes these too (`measure_flags`), so it measures the
    /// rooms that the bake lights.
    pub fn room_flags(&self) -> Vec<String> {
        let mut flags: Vec<String> = Vec::new();
        if self.every_room {
            flags.push("--every-room".into());
        }
        if !self.sky_rooms.is_empty() {
            flags.extend(["--sky-rooms".into(), self.sky_rooms.join(",")]);
        }
        flags
    }

    /// The entry as `tools/light-kinds/bake.sh` reads it, one setting a
    /// line: the setting's name, a tab and its value. A flag of `flags`
    /// is one `flag` line for each argument, and a flag of `measure_flags`
    /// is a `measure_flag` line too. An error when the entry has a problem
    /// (`problems`) or a levels file outside the light data.
    pub fn script_lines(&self) -> Result<String, String> {
        if let Some(problem) = self.problems.first() {
            return Err(problem.clone());
        }
        let mut lines: Vec<(&str, String)> = Vec::new();
        match (self.levels_file()?, self.share) {
            (Some(file), _) => lines.push(("levels", file.to_string())),
            (None, Some(share)) => lines.push(("share", share.to_string())),
            (None, None) => return Err("the bake entry gives no levels file and no share".into()),
        }
        lines.push(("of", self.of.clone()));
        lines.push(("scale", self.scale.unwrap_or(1.0).to_string()));
        // A ceiling is written into a levels file's first line as it is
        // read here, so a whole number keeps its `.0`, as Python writes it.
        let ceiling = match self.ceiling {
            Some(most) if most.fract() == 0.0 => format!("{most:.1}"),
            Some(most) => most.to_string(),
            None => "none".into(),
        };
        lines.push(("ceiling", ceiling));
        lines.push((
            "dark_unlit",
            if self.dark_unlit { "yes" } else { "no" }.into(),
        ));
        if let Some(sun) = &self.sun_args {
            lines.push(("sun", sun.clone()));
        }
        if let Some(skylights) = &self.skylights {
            lines.push(("skylights", skylights.clone()));
        }
        lines.extend(self.flags().into_iter().map(|flag| ("flag", flag)));
        lines.extend(
            self.measure_flags()
                .into_iter()
                .map(|flag| ("measure_flag", flag)),
        );
        if let Some((name, value)) =
            (lines.iter()).find(|(_, value)| value.contains(['\t', '\n', '\r']))
        {
            return Err(format!(
                "the bake setting {name} holds a tab or a line break: {value:?}"
            ));
        }
        Ok(lines
            .iter()
            .map(|(name, value)| format!("{name}\t{value}\n"))
            .collect())
    }

    /// The entry's levels file, by its name inside the light data. `None`
    /// when the entry names no file. An error when the name is not a
    /// plain one (`plain_file`).
    ///
    /// The editor reads the file for its Room levels window, the bake
    /// reads it, and Publish writes it. The first and the last checked
    /// the name. The bake did not, so a `bake.toml` that named
    /// `../../notes.txt` had the bake read a file outside the light data.
    /// The bake and Publish both ask here now.
    pub fn levels_file(&self) -> Result<Option<&str>, String> {
        match self.levels.as_deref() {
            Some(file) if !plain_file(file) => Err(format!(
                "Invalid levels file {file:?} in bake.toml: it must be a file inside the light \
                 data folder."
            )),
            file => Ok(file),
        }
    }
}

/// Whether `file` names a file inside the light data by plain names
/// alone: `levels/danm13.txt`. A bake entry's levels file is joined to the
/// light data's folder, where it is read and, by Publish, written. A full
/// path, a drive or a `..` in it would lead out of that folder.
pub fn plain_file(file: &str) -> bool {
    let mut parts = std::path::Path::new(file).components().peekable();
    parts.peek().is_some() && parts.all(|part| matches!(part, std::path::Component::Normal(_)))
}

/// `module`'s bake as `bake.toml`'s text says it, `[default]`'s where it
/// has no entry.
pub fn bake_entry(text: &str, module: &str) -> BakeEntry {
    let Ok(document) = text.parse::<DocumentMut>() else {
        return BakeEntry::default();
    };
    let own = document
        .get("modules")
        .and_then(|modules| modules.get(module));
    entry_of(own.or_else(|| document.get("default")), own.is_some())
}

/// The bake an area's light file (`lights/<area>.toml` in a mod) sets in
/// its `[bake]` table, with the same keys as an entry of `bake.toml`.
/// `None` where the file has no such table. A light file's table comes
/// before `bake.toml`'s entry for the area (`module_entry`).
pub fn light_file_entry(text: &str) -> Option<BakeEntry> {
    let document = text.parse::<DocumentMut>().ok()?;
    let table = document.get("bake")?;
    Some(entry_of(Some(table), true))
}

/// `module`'s bake: the `[bake]` table of the area's light file
/// (`light_file`, its text) where it has one, else `bake.toml`'s entry for
/// the module (`bake_toml`, its text). A light file's table that sets
/// neither a levels file nor a share takes the levels of `bake.toml`'s
/// entry: its levels file, share, ceiling, scale and kind of level (`of`).
/// kjk Studio and `kjk detail-bake --bake-settings` both read a module's
/// bake here.
pub fn module_entry(light_file: Option<&str>, bake_toml: &str, module: &str) -> BakeEntry {
    let module = module.to_ascii_lowercase();
    let listed = bake_entry(bake_toml, &module);
    let Some(mut entry) = light_file.and_then(light_file_entry) else {
        return listed;
    };
    if entry.levels.is_none() && entry.share.is_none() {
        entry.levels = listed.levels;
        entry.share = listed.share;
        entry.ceiling = listed.ceiling;
        entry.scale = listed.scale;
        entry.of = listed.of;
    }
    entry
}

/// A bake entry from its table (`None` for none).
fn entry_of(table: Option<&Item>, own: bool) -> BakeEntry {
    let number = |key: &str| {
        let item = table?.get(key)?;
        item.as_float()
            .or_else(|| item.as_integer().map(|value| value as f64))
            .map(|value| value as f32)
            .filter(|value| value.is_finite())
    };
    let text = |key: &str| table?.get(key)?.as_str().map(str::to_string);
    let mut problems = Vec::new();
    let sky_bounces = table
        .and_then(|table| table.get("sky_bounces"))
        .and_then(|item| {
            let bounces = item
                .as_integer()
                .and_then(|count| u32::try_from(count).ok())
                .filter(|&count| count >= 1);
            if bounces.is_none() {
                problems.push(format!(
                    "sky_bounces is {}, and it must be a whole number of 1 or more",
                    item.to_string().trim()
                ));
            }
            bounces
        });
    let cpu_fields = match text("fields").as_deref() {
        None | Some("gpu") => false,
        Some("cpu") => true,
        Some(other) => {
            problems.push(format!(
                "fields is {other:?}, and it must be \"gpu\" or \"cpu\""
            ));
            false
        }
    };
    let flag = |key: &str| {
        table
            .and_then(|table| table.get(key))
            .and_then(Item::as_bool)
            .unwrap_or(false)
    };
    BakeEntry {
        own,
        share: number("share"),
        ceiling: number("ceiling"),
        of: text("of").unwrap_or_else(|| "original".to_string()),
        levels: text("levels"),
        even: table
            .and_then(|table| table.get("even"))
            .and_then(Item::as_bool)
            .unwrap_or(true),
        fill_stored: text("fill").as_deref() == Some("stored"),
        least: number("least"),
        most: number("most"),
        models_most: number("models_most"),
        floor: number("floor"),
        every_room: flag("every_room"),
        stored_backdrop: text("backdrop").as_deref() == Some("stored"),
        scale: number("scale"),
        dark_unlit: flag("dark_unlit"),
        sun: table.is_some_and(|table| table.get("sun").is_some()),
        sun_args: table.and_then(|table| sun_args(table.get("sun")?)),
        skylights: table
            .and_then(|table| table.get("sun")?.get("skylights")?.as_array())
            .map(|names| {
                names
                    .iter()
                    .filter_map(|name| name.as_str())
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .filter(|names| !names.is_empty()),
        open_sky: flag("open_sky"),
        indirect_sun: flag("indirect_sun"),
        sky_rooms: (table
            .and_then(|table| table.get("sky_rooms")?.as_array())
            .into_iter())
        .flatten()
        .filter_map(|name| name.as_str().map(str::to_string))
        .collect(),
        sky: SKY_KEYS
            .iter()
            .filter_map(|key| Some((key.to_string(), number(key)?)))
            .collect(),
        sky_bounces,
        sky_least_undirected: flag("sky_least_undirected"),
        cpu_fields,
        problems,
    }
}

/// The share of a project's sun's level that the whole sky shows
/// (`project_sun_args`). The games' outdoor areas in `bake.toml` show 40 to
/// 80 percent.
const PROJECT_SKY_SHARE: f32 = 0.5;
/// Half a project's sun's width in radians (`project_sun_args`), as most
/// entries of `bake.toml` have it.
const PROJECT_SUN_WIDTH: f32 = 0.01;

/// The numbers for `kjk detail-bake --sun` from the sun a project sets for
/// its area (`area::SunLight`), seen from `middle` (game space): the way
/// to it, the level a surface facing it shows, the level a surface that
/// sees the whole sky shows (`PROJECT_SKY_SHARE` of the sun's), and half
/// its width (`PROJECT_SUN_WIDTH`). The level is what the game's light list
/// gives a character facing the sun at `middle`: its colour times its
/// multiplier, falling off as `odyssey.wesl` has a lamp fall off over the
/// distance. `None` for a sun that does not reach `middle`.
pub fn project_sun_args(sun: &level_data::area::Sun, middle: [f32; 3]) -> Option<String> {
    let way: [f32; 3] = std::array::from_fn(|axis| sun.at[axis] - middle[axis]);
    let distance = way.iter().map(|part| part * part).sum::<f32>().sqrt();
    if !(distance > 0.0 && distance < sun.radius) {
        return None;
    }
    let falloff = (sun.radius * sun.radius) / ((sun.radius + distance) * (sun.radius + distance));
    let level = sun.colour.map(|part| part * sun.multiplier * falloff);
    let sky = level.map(|part| part * PROJECT_SKY_SHARE);
    let toward = way.map(|part| part / distance);
    let numbers: Vec<String> = (toward.iter().chain(&level).chain(&sky))
        .chain(std::iter::once(&PROJECT_SUN_WIDTH))
        .map(|number| format!("{number:.4}"))
        .collect();
    Some(numbers.join(" "))
}

/// A `sun`'s numbers for `--sun`.
fn sun_args(sun: &Item) -> Option<String> {
    let mut words: Vec<String> = Vec::new();
    for key in ["toward", "colour", "sky", "toward2", "colour2"] {
        if let Some(array) = sun.get(key).and_then(Item::as_array) {
            for value in array.iter() {
                let number = value
                    .as_float()
                    .or_else(|| value.as_integer().map(|value| value as f64))
                    .filter(|number| number.is_finite())?;
                words.push(number.to_string());
            }
        }
    }
    if let Some(width) = sun.get("width") {
        let width = width
            .as_float()
            .or_else(|| width.as_integer().map(|value| value as f64))
            .filter(|width| width.is_finite())?;
        words.push(width.to_string());
    }
    (!words.is_empty()).then(|| words.join(" "))
}

/// The levels a module whose bake aims at a share of each room's level
/// gives its rooms: `share` times the room's level of kind `of` in the log
/// of a first bake (`kjk detail-bake --gpu`), and at most `ceiling`. The
/// log's lines are `name: original O, colour R G B, lit L` for `original`
/// and `lit`, and `name: N, live L; ...` for `live`. Empty when the log
/// has none.
pub fn levels_from_log(
    log: &str,
    of: &str,
    share: f32,
    ceiling: Option<f32>,
) -> BTreeMap<String, f32> {
    let mut levels = BTreeMap::new();
    for line in log.lines() {
        let Some((room, rest)) = line.trim_start().split_once(": ") else {
            continue;
        };
        if room.contains(' ') {
            continue;
        }
        let level = match of {
            "lit" if rest.starts_with("original ") => rest
                .rsplit_once("lit ")
                .and_then(|(_, number)| number.trim().parse::<f32>().ok()),
            "live" => rest.split_once(", live ").and_then(|(count, after)| {
                count.parse::<u64>().ok()?;
                after.split(';').next()?.trim().parse::<f32>().ok()
            }),
            "original" => rest
                .strip_prefix("original ")
                .and_then(|after| after.split(',').next()?.trim().parse::<f32>().ok()),
            _ => None,
        };
        if let Some(level) = level {
            let aimed = share * level;
            levels.insert(
                room.to_ascii_lowercase(),
                ceiling.map_or(aimed, |most| aimed.min(most)),
            );
        }
    }
    levels
}

/// `text` (a `bake.toml`) with `module`'s bake aiming at the levels of
/// `file`: its entry's `levels` set and its `share` and `ceiling` taken
/// away (an entry has one or the other), its other fields kept; or a new
/// entry at the end, of `lit` levels, as the editor shows them.
pub fn with_levels_file(text: &str, module: &str, file: &str) -> Result<String, String> {
    let header = format!("[modules.{module}]");
    let mut parts = blocks(text);
    let at = parts
        .iter()
        .position(|block| block.trim_start().starts_with(&header));
    match at {
        Some(at) => {
            let mut document: DocumentMut = parts[at]
                .parse()
                .map_err(|error| format!("bake.toml: {error}"))?;
            let table = document
                .get_mut("modules")
                .and_then(|modules| modules.get_mut(module))
                .and_then(Item::as_table_mut)
                .ok_or("bake.toml: the module's entry does not read")?;
            table.remove("share");
            table.remove("ceiling");
            table.insert("levels", value(file));
            let blank = if parts[at].ends_with("\n\n") {
                "\n"
            } else {
                ""
            };
            parts[at] = format!("{}\n{blank}", document.to_string().trim_end_matches('\n'));
        }
        None => {
            let end = parts.last_mut().expect("one at least");
            if !end.is_empty() && !end.ends_with("\n\n") {
                end.push('\n');
            }
            // The file's name is quoted as any text is. Written between
            // bare quotes, a `\\` or a `"` in it broke the file.
            parts.push(format!(
                "{header}\nlevels = {}\nof = \"lit\"\n",
                crate::quoted(file)
            ));
        }
    }
    let out = parts.concat();
    out.parse::<DocumentMut>()
        .map_err(|error| format!("bake.toml: {error}"))?;
    Ok(out)
}
