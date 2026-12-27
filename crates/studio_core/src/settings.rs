//! The area's own settings, as the level editor changes them: its music
//! and ambient sound (the GIT's `AreaProperties`), its fog, ambient light,
//! weather and scripts (the ARE), and a new map's module scripts (its
//! `module.ifo`).
//!
//! The weather is TSL's (`game_render::weather`): a chance of rain, of snow and
//! of lightning, each from 0 to 100, and a wind of 0, 1 or 2
//! (`WEATHER_CHANCES`, `WIND`). An area marked as indoors (`Flags`' first
//! bit, `INDOORS`) has none. A room of the area's `Rooms` list keeps the
//! weather out with `DisableWeather` (`set_dry_room`), and echoes as its
//! `EnvAudio` says (`set_room_acoustics`), or as the area's own does (the
//! GIT's `AreaProperties`, `ACOUSTICS`).
//!
//! An installed area's ARE is changed in a copy the project keeps
//! (`Project::are`), made from the install's at the first change. Its
//! `module.ifo` is never changed: every module's is named `module`, so a
//! copy in the project's folder would stand in for every module's.

use fmt_odyssey::gff::{Gff, GffField, GffStruct, GffValue};

/// The GIT's music rows (`ambientmusic.2da`).
pub const MUSIC: [&str; 3] = ["MusicDay", "MusicNight", "MusicBattle"];
/// The GIT's ambient sound rows (`ambientsound.2da`) and their volumes
/// (0 to 127).
pub const AMBIENCE: [(&str, &str); 2] = [
    ("AmbientSndDay", "AmbientSndDayVol"),
    ("AmbientSndNight", "AmbientSndNitVol"),
];
/// The area's scripts (its ARE).
pub const AREA_SCRIPTS: [&str; 4] = ["OnEnter", "OnExit", "OnHeartbeat", "OnUserDefined"];
/// A new map's module scripts (its `module.ifo`) that the editor offers.
pub const MODULE_SCRIPTS: [&str; 6] = [
    "Mod_OnModLoad",
    "Mod_OnClientEntr",
    "Mod_OnClientLeav",
    "Mod_OnHeartbeat",
    "Mod_OnUsrDefined",
    "Mod_OnPlrDeath",
];

/// One change to the area's settings.
#[derive(Debug, Clone, PartialEq)]
pub enum AreaChange {
    /// A number of the GIT's `AreaProperties`: a music or ambient sound
    /// row, or a volume.
    Property(String, u32),
    /// A field of the area's ARE.
    Are(String, GffValue),
    /// A new map's module script: the `module.ifo` label and the script,
    /// empty for none.
    ModuleScript(String, String),
    /// A new map's Jedi Academy sky box (`map::NewMap::ja_sky`), or none.
    JaSky(Option<String>),
    /// Whether the room of the ARE's `Rooms` list named so keeps the
    /// weather out (`DisableWeather`).
    DryRoom(String, bool),
    /// How the room of that name echoes: a row of `soundeax.2da`
    /// (`asset_odyssey::module::ROOM_KINDS`), or as the area does.
    RoomAcoustics(String, Option<u8>),
}

/// The area's own number of the kind of room it is, a property of its GIT and
/// a field of each room of its ARE.
pub const ACOUSTICS: &str = "EnvAudio";

/// The ARE's chances of weather, each from 0 to 100, with how the editor
/// names each.
pub const WEATHER_CHANCES: [(&str, &str); 3] = [
    ("ChanceRain", "rain"),
    ("ChanceSnow", "snow"),
    ("ChanceLightning", "lightning"),
];
/// The ARE's wind: 0 (still), 1 or 2 (`game::wind`).
pub const WIND: &str = "WindPower";
/// The most wind an area has.
pub const WIND_MOST: i32 = 2;
/// The bit of the ARE's `Flags` that marks the area as indoors. An indoor
/// area has no weather.
pub const INDOORS: u32 = 1;

/// The fields of the ARE the editor changes, and the value each has when
/// the ARE lacks it.
pub fn are_default(label: &str) -> Option<GffValue> {
    let float = |value: f32| GffValue::Float(value.to_bits());
    Some(match label {
        "SunFogOn" => GffValue::Byte(0),
        "SunFogNear" => float(0.0),
        "SunFogFar" => float(0.0),
        "SunFogColor" | "DynAmbientColor" | "Flags" => GffValue::Dword(0),
        "ChanceRain" | "ChanceSnow" | "ChanceLightning" | "WindPower" => GffValue::Int(0),
        "OnEnter" | "OnExit" | "OnHeartbeat" | "OnUserDefined" => GffValue::ResRef(Vec::new()),
        _ => return None,
    })
}

/// A number of the GIT's `AreaProperties`; 0 when it has none.
pub fn property(git: &Gff, label: &str) -> u32 {
    match git.root.get("AreaProperties") {
        Some(GffValue::Struct(properties)) => properties.uint(label).unwrap_or(0),
        _ => 0,
    }
}

/// Sets a number of the GIT's `AreaProperties`, keeping the field's type
/// where it has one (an `INT` in the games' GITs), and making the struct
/// when the GIT has none.
pub fn set_property(git: &mut Gff, label: &str, value: u32) {
    let at = git
        .root
        .fields
        .iter()
        .rposition(|field| field.label == b"AreaProperties");
    let at = at.unwrap_or_else(|| {
        git.root.fields.push(GffField {
            label: b"AreaProperties".to_vec(),
            value: GffValue::Struct(Box::new(GffStruct {
                id: 100,
                fields: Vec::new(),
            })),
        });
        git.root.fields.len() - 1
    });
    let GffValue::Struct(properties) = &mut git.root.fields[at].value else {
        return;
    };
    set_keeping_type(properties, label, value);
}

/// Sets `label` of `item` to `value`, as the type the field has (an `INT`
/// when it is new).
fn set_keeping_type(item: &mut GffStruct, label: &str, value: u32) {
    let typed = |old: Option<&GffValue>| match old {
        Some(GffValue::Byte(_)) => GffValue::Byte(value.min(255) as u8),
        Some(GffValue::Word(_)) => GffValue::Word(value.min(65_535) as u16),
        Some(GffValue::Dword(_)) => GffValue::Dword(value),
        _ => GffValue::Int(value as i32),
    };
    match item
        .fields
        .iter_mut()
        .rev()
        .find(|field| field.label == label.as_bytes())
    {
        Some(field) => field.value = typed(Some(&field.value)),
        None => item.fields.push(GffField {
            label: label.as_bytes().to_vec(),
            value: typed(None),
        }),
    }
}

/// Sets a field of the ARE `are`, refusing one the editor does not change
/// and a value of another type than its own.
pub fn set_are(are: &mut Gff, label: &str, value: GffValue) -> Result<(), String> {
    let default = are_default(label).ok_or(format!("{label} is not an area setting"))?;
    if std::mem::discriminant(&default) != std::mem::discriminant(&value) {
        return Err(format!("{label} takes a value of another type"));
    }
    if let GffValue::ResRef(script) = &value
        && script.len() > crate::git::RESREF_LEN
    {
        return Err(format!(
            "{:?} is longer than a script's name",
            String::from_utf8_lossy(script)
        ));
    }
    match are
        .root
        .fields
        .iter_mut()
        .rev()
        .find(|field| field.label == label.as_bytes())
    {
        Some(field) => field.value = value,
        None => are.root.fields.push(GffField {
            label: label.as_bytes().to_vec(),
            value,
        }),
    }
    Ok(())
}

/// Checks a weather value before it is set: a chance from 0 to 100, a
/// wind from 0 to `WIND_MOST`.
pub fn check_weather(label: &str, value: i32) -> Result<(), String> {
    let most = if label == WIND { WIND_MOST } else { 100 };
    if (0..=most).contains(&value) {
        Ok(())
    } else {
        Err(format!("{label} takes 0 to {most}"))
    }
}

/// The names of the rooms of the ARE's `Rooms` list, in its order, each
/// with whether it keeps the weather out.
pub fn dry_rooms(are: &Gff) -> Vec<(String, bool)> {
    (are.root.list("Rooms").iter())
        .map(|room| {
            let name = room.resref("RoomName").unwrap_or_else(String::new);
            let dry = room.uint("DisableWeather").is_some_and(|on| on != 0);
            (name, dry)
        })
        .collect()
}

/// Sets whether the room named `room` (any case) of the ARE's `Rooms` list
/// keeps the weather out.
pub fn set_dry_room(are: &mut Gff, room: &str, dry: bool) -> Result<(), String> {
    let Some(GffValue::List(rooms)) = (are.root.fields.iter_mut())
        .rev()
        .find(|field| field.label == b"Rooms")
        .map(|field| &mut field.value)
    else {
        return Err("the area lists no rooms".into());
    };
    let named = |entry: &GffStruct| {
        (entry.resref("RoomName")).is_some_and(|name| name.eq_ignore_ascii_case(room))
    };
    let entry = (rooms.iter_mut())
        .find(|entry| named(entry))
        .ok_or_else(|| format!("the area has no room {room}"))?;
    match (entry.fields.iter_mut())
        .rev()
        .find(|field| field.label == b"DisableWeather")
    {
        Some(field) => field.value = GffValue::Byte(u8::from(dry)),
        None => entry.fields.push(GffField {
            label: b"DisableWeather".to_vec(),
            value: GffValue::Byte(u8::from(dry)),
        }),
    }
    Ok(())
}

/// The names of the rooms of the ARE's `Rooms` list, in its order, each with
/// its number of the kind of room it is, which may be one no table has.
pub fn room_acoustics(are: &Gff) -> Vec<(String, Option<u32>)> {
    (are.root.list("Rooms").iter())
        .map(|room| {
            let name = room.resref("RoomName").unwrap_or_else(String::new);
            (name, room.uint(ACOUSTICS))
        })
        .collect()
}

/// Checks a kind of room before it is set.
pub fn check_acoustics(kind: u32) -> Result<(), String> {
    let kinds = asset_odyssey::module::ROOM_KINDS;
    if kind < kinds {
        Ok(())
    } else {
        Err(format!("a room's echo takes 0 to {}", kinds - 1))
    }
}

/// Sets the kind of room that the room named `room` (any case) of the ARE's
/// `Rooms` list is; `None` takes its number away, so that it is of the area's
/// kind. A room the list does not have is put into it when `new` says that
/// the area has one so named: a new map's list starts as its base's.
pub fn set_room_acoustics(
    are: &mut Gff,
    room: &str,
    kind: Option<u8>,
    new: bool,
) -> Result<(), String> {
    if let Some(kind) = kind {
        check_acoustics(u32::from(kind))?;
    }
    let listed = (room_acoustics(are).iter()).any(|(name, _)| name.eq_ignore_ascii_case(room));
    if !listed && !new {
        return Err(format!("the area has no room {room}"));
    }
    let rooms = rooms_of(are);
    if !listed {
        rooms.push(GffStruct {
            id: rooms.len() as u32,
            fields: vec![GffField {
                label: b"RoomName".to_vec(),
                value: GffValue::String(room.to_ascii_lowercase().into_bytes()),
            }],
        });
    }
    for entry in rooms.iter_mut().filter(|entry| named(entry, room)) {
        match kind {
            Some(kind) => set_keeping_type(entry, ACOUSTICS, u32::from(kind)),
            None => (entry.fields).retain(|field| field.label != ACOUSTICS.as_bytes()),
        }
    }
    Ok(())
}

/// The ARE's `Rooms` list, made when it has none.
fn rooms_of(are: &mut Gff) -> &mut Vec<GffStruct> {
    let fields = &mut are.root.fields;
    let list =
        |field: &GffField| field.label == b"Rooms" && matches!(field.value, GffValue::List(_));
    let at = fields.iter().rposition(list).unwrap_or_else(|| {
        fields.push(GffField {
            label: b"Rooms".to_vec(),
            value: GffValue::List(Vec::new()),
        });
        fields.len() - 1
    });
    match &mut fields[at].value {
        GffValue::List(rooms) => rooms,
        _ => unreachable!("the field found or made is a list"),
    }
}

fn named(entry: &GffStruct, room: &str) -> bool {
    (entry.resref("RoomName")).is_some_and(|name| name.eq_ignore_ascii_case(room))
}

/// The new map `module` lost its room `at`. The rooms after it move up one,
/// and are named after their places, so their entries in the ARE's `Rooms`
/// list take their new names, and the lost room's goes.
pub fn drop_map_room(are: &mut Gff, module: &str, at: usize) {
    let place = |entry: &GffStruct| map_room_place(module, &entry.resref("RoomName")?);
    let rooms = rooms_of(are);
    rooms.retain(|entry| place(entry) != Some(at));
    for entry in rooms {
        let Some(was) = place(entry).filter(|was| *was > at) else {
            continue;
        };
        let name = GffValue::String(map_room_name(module, was - 1).into_bytes());
        for field in (entry.fields.iter_mut()).filter(|field| field.label == b"RoomName") {
            field.value = name.clone();
        }
    }
}

/// The name of the room `at` of the new map `module`
/// (`map_build::kotor::room_name`).
pub(crate) fn map_room_name(module: &str, at: usize) -> String {
    format!("{}_{:02}", module.to_ascii_lowercase(), at + 1)
}

/// Which room of the new map `module` is named `name` (any case).
pub(crate) fn map_room_place(module: &str, name: &str) -> Option<usize> {
    let name = name.to_ascii_lowercase();
    let number = name
        .strip_prefix(&module.to_ascii_lowercase())?
        .strip_prefix('_')?;
    number.parse::<usize>().ok()?.checked_sub(1)
}

/// A colour as the games keep it (`0x00BBGGRR`), as red, green and blue
/// from 0 to 1.
pub fn colour_of(value: u32) -> [f32; 3] {
    [0, 8, 16].map(|shift| ((value >> shift) & 0xff) as f32 / 255.0)
}

/// Red, green and blue from 0 to 1 as the games keep a colour.
pub fn colour_value(rgb: [f32; 3]) -> u32 {
    let byte = |c: f32| (c.clamp(0.0, 1.0) * 255.0).round() as u32;
    byte(rgb[0]) | (byte(rgb[1]) << 8) | (byte(rgb[2]) << 16)
}
