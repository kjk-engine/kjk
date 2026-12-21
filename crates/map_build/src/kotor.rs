//! Building a new KOTOR map's module files (`module.ifo`, `<module>.lyt`,
//! `<module>.vis`, and each room's copy) from a [`level_data::MapFile`]
//! recipe.
//!
//! Ported from `crates/level_edit/src/map.rs` at commit `c85128f65`.

use fmt_odyssey::ResType;
use fmt_odyssey::bwm::Walkmesh;
use fmt_odyssey::gff::{Gff, GffField, GffStruct, GffValue, LocString};
use fmt_odyssey::lyt::{Layout, Placed};
use fmt_odyssey::vis::Visibility;
use level_data::map::{MapFile, MapRoom, RoomSource};

use crate::ja::room_resref;

/// The name of the copy of the map's room `index`: `<module>_<NN>`.
pub fn room_name(module: &str, index: usize) -> String {
    format!("{module}_{:02}", index + 1)
}

/// The source model resref that `source` builds from: the KOTOR model name
/// for a KOTOR room, or [`room_resref`] for a Jedi Academy room.
pub fn source_model(source: &RoomSource) -> String {
    match source {
        RoomSource::Kotor { model } => model.to_ascii_lowercase(),
        RoomSource::Ja { level, room } => room_resref(level, room),
    }
}

/// Whether the map's room `index` is not the first of the map to place its
/// source model. Its copy then gets lightmaps of its own (`room_copy`), so
/// a bake lights each copy where it stands.
pub fn own_light(map: &MapFile, index: usize) -> bool {
    let Some(room) = map.rooms.get(index) else {
        return false;
    };
    let model = source_model(&room.source);
    (map.rooms[..index].iter())
        .any(|before| source_model(&before.source).eq_ignore_ascii_case(&model))
}

/// The room's walkmesh (`wok`, in its own area's coordinates) where the map
/// places it, turned by its yaw.
pub fn placed_walkmesh(room: &MapRoom, wok: &Walkmesh) -> Walkmesh {
    if room.yaw == 0.0 {
        let by = std::array::from_fn(|axis| room.position[axis] - room.from[axis]);
        return wok.moved(by);
    }
    wok.turned(
        room.from,
        room.position,
        collision::trig::sin_cos_deg(room.yaw),
    )
}

/// The area's layout: each room's copy at its position.
pub fn layout(map: &MapFile) -> Layout {
    Layout {
        rooms: map
            .rooms
            .iter()
            .enumerate()
            .map(|(index, room)| Placed {
                model: room_name(&map.module, index),
                position: room.position,
            })
            .collect(),
        file_dependency: Some(format!("{}.max", map.module)),
        ..Layout::default()
    }
}

/// The area's visibility: every room sees every room.
pub fn visibility(map: &MapFile) -> Visibility {
    let names: Vec<String> = (0..map.rooms.len())
        .map(|index| room_name(&map.module, index))
        .collect();
    Visibility {
        rooms: names
            .iter()
            .map(|name| (name.clone(), names.clone()))
            .collect(),
        count_mismatches: Vec::new(),
    }
}

/// The module's `module.ifo`: its name, its one area and its entry.
pub fn ifo(map: &MapFile) -> Gff {
    let module = &map.module;
    let area = &map.module;
    let (dir_sin, dir_cos) = collision::trig::sin_cos_deg(map.entry_facing);
    let float = |value: f32| GffValue::Float(value.to_bits());
    let resref = |value: &str| GffValue::ResRef(value.as_bytes().to_vec());
    let mut root = GffStruct {
        id: u32::MAX,
        fields: vec![
            field("Mod_ID", GffValue::Void(vec![0; 16])),
            field("Mod_Creator_ID", GffValue::Int(0)),
            field("Mod_Version", GffValue::Dword(3)),
            field("Mod_VO_ID", GffValue::String(module.as_bytes().to_vec())),
            field("Mod_Name", localized(&map.title)),
            field(
                "Mod_Tag",
                GffValue::String(module.to_ascii_uppercase().into_bytes()),
            ),
            field("Mod_IsSaveGame", GffValue::Byte(0)),
            field("Mod_Entry_Area", resref(area)),
            field("Mod_Entry_X", float(map.entry[0])),
            field("Mod_Entry_Y", float(map.entry[1])),
            field("Mod_Entry_Z", float(map.entry[2])),
            field("Mod_Entry_Dir_X", float(dir_cos)),
            field("Mod_Entry_Dir_Y", float(dir_sin)),
            field("Mod_Expan_List", GffValue::List(Vec::new())),
            field("Mod_DawnHour", GffValue::Byte(6)),
            field("Mod_DuskHour", GffValue::Byte(18)),
            field("Mod_MinPerHour", GffValue::Byte(2)),
            field("Mod_StartMonth", GffValue::Byte(6)),
            field("Mod_StartDay", GffValue::Byte(1)),
            field("Mod_StartHour", GffValue::Byte(13)),
            field("Mod_StartYear", GffValue::Dword(1372)),
            field("Mod_XPScale", GffValue::Byte(10)),
        ],
    };
    for script in [
        "Mod_OnHeartbeat",
        "Mod_OnModLoad",
        "Mod_OnModStart",
        "Mod_OnClientEntr",
        "Mod_OnClientLeav",
        "Mod_OnActvtItem",
        "Mod_OnAcquirItem",
        "Mod_OnUsrDefined",
        "Mod_OnUnAqreItem",
        "Mod_OnPlrDeath",
        "Mod_OnPlrDying",
        "Mod_OnSpawnBtnDn",
        "Mod_OnPlrRest",
        "Mod_OnPlrLvlUp",
        "Mod_OnEquipItem",
    ] {
        let own = map.module_scripts.get(script).map_or("", String::as_str);
        root.fields.push(field(script, resref(own)));
    }
    root.fields.push(field("Mod_StartMovie", resref("")));
    root.fields.push(field(
        "Mod_Area_list",
        GffValue::List(vec![GffStruct {
            id: 6,
            fields: vec![field("Area_Name", resref(area))],
        }]),
    ));
    Gff {
        file_type: *b"IFO ",
        root,
    }
}

/// The name of the copy `name`'s own lightmap in place of `lightmap`
/// (`room_copy`): `lm` and 14 letters and digits of a digest of the two.
pub fn own_lightmap(name: &str, lightmap: &str) -> String {
    let key = format!(
        "{}#{}",
        name.to_ascii_lowercase(),
        lightmap.to_ascii_lowercase()
    );
    let digest = blake3::hash(key.as_bytes()).to_hex();
    format!("lm{}", &digest[..14])
}

/// The copy of `room` named `name`: its model renamed, its model's MDX as
/// it is, and its walkmesh moved to where the map places the room.
///
/// With `own_light`, the copy's meshes name lightmaps of its own
/// (`own_lightmap`), each a copy of the room's lightmap with its TXI, if
/// it has one. A room placed twice in one map would otherwise share its
/// lightmaps between its two places. A bake writes one picture for each
/// lightmap, so the second place showed the first one's light
/// (`own_light`).
pub fn room_copy(
    room: &MapRoom,
    name: &str,
    own_light: bool,
    read: &dyn Fn(&str, ResType) -> Option<Vec<u8>>,
) -> Result<Vec<(String, ResType, Vec<u8>)>, String> {
    let model = source_model(&room.source);
    let mdl = read(&model, ResType::MDL)
        .ok_or_else(|| format!("the room {model} has no model in the install"))?;
    let mdl =
        fmt_odyssey::mdl::renamed(&mdl, name).map_err(|error| format!("{model}.mdl: {error}"))?;
    // A room cut from a Jedi Academy level is built in the level's own
    // coordinates. Its copy is moved so that the room's `from`, the place
    // the map keeps for it, is the copy's origin, as a KOTOR room's model
    // is made round its own place. Its walkmesh is moved from that same
    // place, so the two stay together even when the room's cuts change.
    let mdl = match room.source {
        RoomSource::Ja { .. } => fmt_odyssey::mdl::shifted(&mdl, room.from.map(|part| -part))
            .map_err(|error| format!("{model}.mdl moved: {error}"))?,
        RoomSource::Kotor { .. } => mdl,
    };
    let mut lights = Vec::new();
    let mdl = if own_light {
        let (relit, names) =
            fmt_odyssey::mdl::relit(&mdl, &|lightmap| Some(own_lightmap(name, lightmap)))
                .map_err(|error| format!("{model}.mdl: {error}"))?;
        for lightmap in names {
            let own = own_lightmap(name, &lightmap);
            let picture = [ResType::TPC, ResType::TGA]
                .into_iter()
                .find_map(|restype| Some((restype, read(&lightmap, restype)?)))
                .ok_or_else(|| {
                    format!("the room {model} has no lightmap {lightmap} in the install")
                })?;
            lights.push((own.clone(), picture.0, picture.1));
            if let Some(txi) = read(&lightmap, ResType::TXI) {
                lights.push((own, ResType::TXI, txi));
            }
        }
        relit
    } else {
        mdl
    };
    let mdl = if room.yaw == 0.0 {
        mdl
    } else {
        fmt_odyssey::mdl::turned(&mdl, collision::trig::sin_cos_deg(room.yaw))
            .map_err(|error| format!("{model}.mdl turned: {error}"))?
    };
    let mut files = vec![(name.to_string(), ResType::MDL, mdl)];
    if let Some(mdx) = read(&model, ResType::MDX) {
        files.push((name.to_string(), ResType::MDX, mdx));
    }
    if let Some(wok) = read(&model, ResType::WOK) {
        let walkmesh = Walkmesh::parse(&wok).map_err(|error| format!("{model}.wok: {error}"))?;
        files.push((
            name.to_string(),
            ResType::WOK,
            placed_walkmesh(room, &walkmesh).write(),
        ));
    }
    files.extend(lights);
    Ok(files)
}

fn field(label: &str, value: GffValue) -> GffField {
    GffField {
        label: label.as_bytes().to_vec(),
        value,
    }
}

/// A localized string of `text` alone, in English.
fn localized(text: &str) -> GffValue {
    GffValue::LocString(LocString {
        strref: u32::MAX,
        strings: vec![(0, fmt_odyssey::code_page_bytes(text))],
    })
}

/// How far a room is moved at most to meet another's seam, metres.
pub const SEAM_REACH: f32 = 1.5;

/// The outline edges of a walkmesh's walkable faces (`Walkmesh::edges`):
/// each edge's two corners.
fn outline(walkmesh: &Walkmesh) -> Vec<([f32; 3], [f32; 3])> {
    walkmesh
        .edges
        .iter()
        .filter_map(|&(edge, _)| {
            let face = walkmesh.faces.get(usize::try_from(edge).ok()? / 3)?;
            let at = edge as usize % 3;
            let corner = |k: usize| walkmesh.vertices.get(face.vertices[k] as usize).copied();
            Some((corner(at)?, corner((at + 1) % 3)?))
        })
        .collect()
}

/// How far to move the room whose walkmesh is `moving` so that an edge of
/// its outline lies on an edge of another room's (`others`): the shortest
/// such move under `reach` metres, between two edges of the same length
/// (within 5 cm) that run along each other. `None` when no edge is that
/// near. Rooms that meet edge to edge are walked across in kjk
/// (`docs/NAV.md`, room seams).
pub fn seam_offset(moving: &Walkmesh, others: &[Walkmesh], reach: f32) -> Option<[f32; 3]> {
    let length = |(a, b): ([f32; 3], [f32; 3])| {
        let dx = b[0] - a[0];
        let dy = b[1] - a[1];
        let dz = b[2] - a[2];
        (dx * dx + dy * dy + dz * dz).sqrt()
    };
    let middle = |(a, b): ([f32; 3], [f32; 3])| -> [f32; 3] {
        std::array::from_fn(|axis| (a[axis] + b[axis]) * 0.5)
    };
    let along = |(a, b): ([f32; 3], [f32; 3]), (c, d): ([f32; 3], [f32; 3])| {
        let one: [f32; 3] = std::array::from_fn(|axis| b[axis] - a[axis]);
        let two: [f32; 3] = std::array::from_fn(|axis| d[axis] - c[axis]);
        let dot: f32 = (0..3).map(|axis| one[axis] * two[axis]).sum();
        dot.abs() / collision::vector::fmax(length((a, b)) * length((c, d)), 1e-6)
    };
    let theirs: Vec<_> = others.iter().flat_map(outline).collect();
    let mut best: Option<(f32, [f32; 3])> = None;
    for mine in outline(moving) {
        let size = length(mine);
        if size < 0.1 {
            continue;
        }
        for &other in &theirs {
            if (length(other) - size).abs() > 0.05 || along(mine, other) < 0.995 {
                continue;
            }
            let (from, to) = (middle(mine), middle(other));
            let by: [f32; 3] = std::array::from_fn(|axis| to[axis] - from[axis]);
            let distance = length(([0.0; 3], by));
            if distance <= reach && best.is_none_or(|(least, _)| distance < least) {
                best = Some((distance, by));
            }
        }
    }
    best.map(|(_, by)| by)
}
