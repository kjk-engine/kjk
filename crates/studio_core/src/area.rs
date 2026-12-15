//! Pure geometry and editor helpers over `level_data::area` and
//! `level_data::kinds` types, imported from PR #767's `level_edit`
//! (`c85128f65`) without duplicating any file schema.

use collision::trig;
pub use level_data::area::{
    AreaFile, BoxRole, CollisionBox, EVERY, EVERY_START, Effect, Entry, EntryKind, EntryRef,
    Fixture, HIGHEST_JUMP, LEAST_SUN_RADIUS, Lamp, Light, LinkKind, NavLink, PITCH_START, Panel,
    Prop, SCALES, SMALLEST_SIDE, Source, Sun, TILES,
};
pub use level_data::kinds::{FORMS, KindKey, KindsFile, LightKind, Shine};

/// A new panel's default size and texture repeat distance in metres.
pub const NEW_PANEL: ([f32; 3], f32) = ([2.0, 0.1, 2.0], 2.0);

/// Whether a box role is solid for bodies and shots.
pub fn role_is_solid(role: BoxRole) -> bool {
    matches!(role, BoxRole::Solid | BoxRole::Walkable)
}

/// Parses a box role word (`solid`, `walkable`, `block`, `floor`).
pub fn role_from_word(word: &str) -> Option<BoxRole> {
    BoxRole::ALL.into_iter().find(|role| role.word() == word)
}

/// A sun's bearing (degrees from +X, turning left) and height (degrees over
/// the horizon) seen from `middle`, and how far it is.
pub fn sun_seen_from(sun: &Sun, middle: [f32; 3]) -> (f32, f32, f32) {
    let [x, y, z] = std::array::from_fn(|axis| sun.at[axis] - middle[axis]);
    let flat = (x * x + y * y).sqrt();
    (
        y.atan2(x).to_degrees(),
        z.atan2(flat).to_degrees(),
        (flat * flat + z * z).sqrt(),
    )
}

/// A sun moved to `bearing` and `height` (degrees) seen from `middle`,
/// `distance` metres from it. `sin_cos` gives a degree angle's sine and
/// cosine.
pub fn sun_placed(
    sun: &Sun,
    middle: [f32; 3],
    (bearing, height, distance): (f32, f32, f32),
    sin_cos: &dyn Fn(f32) -> (f32, f32),
) -> Sun {
    let (bearing_sin, bearing_cos) = sin_cos(bearing);
    let (height_sin, height_cos) = sin_cos(height.clamp(-89.9, 89.9));
    let flat = distance * height_cos;
    Sun {
        at: [
            middle[0] + flat * bearing_cos,
            middle[1] + flat * bearing_sin,
            middle[2] + distance * height_sin,
        ],
        ..sun.clone()
    }
}

/// The eight corners of `shape`: bit 0 picks +X, bit 1 picks +Y, bit 2
/// picks +Z.
pub fn box_corners(shape: &CollisionBox) -> [[f32; 3]; 8] {
    let (sin, cos) = trig::sin_cos_deg(shape.yaw);
    let half = shape.size.map(|side| side * 0.5);
    std::array::from_fn(|at| {
        let local = [0, 1, 2].map(|axis| {
            if at & (1 << axis) != 0 {
                half[axis]
            } else {
                -half[axis]
            }
        });
        [
            shape.centre[0] + local[0] * cos - local[1] * sin,
            shape.centre[1] + local[0] * sin + local[1] * cos,
            shape.centre[2] + local[2],
        ]
    })
}

/// Convex hull data of a collision box, ready for
/// `collision::LevelBuilder::convex`.
#[derive(Clone, Debug, PartialEq)]
pub struct BoxHull {
    pub points: Vec<[f32; 3]>,
    pub faces: Vec<[f32; 3]>,
    pub edges: Vec<(usize, usize)>,
}

/// The convex hull of `shape` for `collision::LevelBuilder::convex`.
pub fn box_hull(shape: &CollisionBox) -> BoxHull {
    let (sin, cos) = trig::sin_cos_deg(shape.yaw);
    let x = [cos, sin, 0.0];
    let y = [-sin, cos, 0.0];
    let faces = vec![
        x,
        x.map(|c| -c),
        y,
        y.map(|c| -c),
        [0.0, 0.0, 1.0],
        [0.0, 0.0, -1.0],
    ];
    let mut edges = Vec::with_capacity(12);
    for a in 0..8usize {
        for bit in [1, 2, 4] {
            if a & bit == 0 {
                edges.push((a, a | bit));
            }
        }
    }
    BoxHull {
        points: box_corners(shape).to_vec(),
        faces,
        edges,
    }
}

/// The two top triangles of `shape`, wound up.
pub fn box_top(shape: &CollisionBox) -> [[[f32; 3]; 3]; 2] {
    let c = box_corners(shape);
    [[c[4], c[5], c[7]], [c[4], c[7], c[6]]]
}

/// Whether `point` lies inside `shape`.
pub fn box_holds(shape: &CollisionBox, point: [f32; 3]) -> bool {
    let (sin, cos) = trig::sin_cos_deg(shape.yaw);
    let d = [0, 1, 2].map(|axis| point[axis] - shape.centre[axis]);
    let local = [d[0] * cos + d[1] * sin, -d[0] * sin + d[1] * cos, d[2]];
    (0..3).all(|axis| local[axis].abs() <= shape.size[axis] * 0.5)
}

/// The twelve outward-facing triangles of `shape`, for drawing.
pub fn box_triangles(shape: &CollisionBox) -> Vec<[[f32; 3]; 3]> {
    let c = box_corners(shape);
    let quads = [
        [1, 3, 7, 5],
        [0, 4, 6, 2],
        [2, 6, 7, 3],
        [0, 1, 5, 4],
        [4, 5, 7, 6],
        [0, 2, 3, 1],
    ];
    quads
        .iter()
        .flat_map(|[a, b, d, e]| [[c[*a], c[*b], c[*d]], [c[*a], c[*d], c[*e]]])
        .collect()
}

/// A unique key for `prop`'s model source (without spaces).
pub fn prop_key(prop: &Prop) -> String {
    match prop.source {
        Source::Ja => prop.model.clone(),
        Source::Kotor => format!("kotor:{}", prop.model),
    }
}

/// A unique shape key for `panel`'s texture, size, tile and offset.
pub fn panel_shape_key(panel: &Panel) -> String {
    format!(
        "panel:{}:{:?}x{:?}x{:?}:{:?}:{:?},{:?}",
        panel.texture,
        panel.size[0],
        panel.size[1],
        panel.size[2],
        panel.tile,
        panel.offset[0],
        panel.offset[1]
    )
}

/// A new panel named `name` with `texture`, its underside's middle at
/// `position`.
pub fn new_panel(name: String, texture: &str, position: [f32; 3]) -> Panel {
    Panel {
        name,
        texture: texture.to_ascii_lowercase(),
        position,
        size: NEW_PANEL.0,
        yaw: 0.0,
        scale: 1.0,
        tile: NEW_PANEL.1,
        offset: [0.0; 2],
        solid: true,
    }
}

/// The solid collision box of a KOTOR prop at its current transform, or
/// `None` for a Jedi Academy prop or unmeasured KOTOR prop.
pub fn prop_solid_box(prop: &Prop) -> Option<CollisionBox> {
    if prop.source != Source::Kotor {
        return None;
    }
    let (low, high) = prop.bounds?;
    let sides = [0, 1, 2].map(|axis| (high[axis] - low[axis]) * prop.scale);
    if !sides.iter().any(|side| *side >= SMALLEST_SIDE) {
        return None;
    }
    let middle = [0, 1, 2].map(|axis| (low[axis] + high[axis]) * 0.5 * prop.scale);
    let (sin, cos) = trig::sin_cos_deg(prop.yaw);
    Some(CollisionBox {
        name: prop.name.clone(),
        centre: [
            prop.position[0] + middle[0] * cos - middle[1] * sin,
            prop.position[1] + middle[0] * sin + middle[1] * cos,
            prop.position[2] + middle[2],
        ],
        size: sides.map(|side| side.max(SMALLEST_SIDE)),
        yaw: prop.yaw,
        role: BoxRole::Solid,
    })
}

/// The solid collision box of `panel` at its current transform.
pub fn panel_solid_box(panel: &Panel) -> Option<CollisionBox> {
    let low = [-panel.size[0] * 0.5, -panel.size[1] * 0.5, 0.0];
    let high = [panel.size[0] * 0.5, panel.size[1] * 0.5, panel.size[2]];
    let sides = [0, 1, 2].map(|axis| (high[axis] - low[axis]) * panel.scale);
    if !sides.iter().any(|side| *side >= SMALLEST_SIDE) {
        return None;
    }
    let middle = [0, 1, 2].map(|axis| (low[axis] + high[axis]) * 0.5 * panel.scale);
    let (sin, cos) = trig::sin_cos_deg(panel.yaw);
    Some(CollisionBox {
        name: panel.name.clone(),
        centre: [
            panel.position[0] + middle[0] * cos - middle[1] * sin,
            panel.position[1] + middle[0] * sin + middle[1] * cos,
            panel.position[2] + middle[2],
        ],
        size: sides.map(|side| side.max(SMALLEST_SIDE)),
        yaw: panel.yaw,
        role: BoxRole::Solid,
    })
}

/// Transforms a Jedi Academy MD3 vertex (in inches) into area space.
pub fn prop_place(prop: &Prop, point: [f32; 3]) -> [f32; 3] {
    let (sin, cos) = trig::sin_cos_deg(prop.yaw);
    let scale = collision::UNIT * prop.scale;
    let [x, y, z] = point.map(|value| value * scale);
    [
        prop.position[0] + x * cos - y * sin,
        prop.position[1] + x * sin + y * cos,
        prop.position[2] + z,
    ]
}

/// The outward-wound triangles of a Jedi Academy MD3 prop in area space.
pub fn prop_triangles(prop: &Prop, md3: &fmt_ja::md3::Md3) -> Vec<[[f32; 3]; 3]> {
    let mut out = Vec::new();
    for surface in &md3.surfaces {
        if surface.name.to_ascii_lowercase().starts_with("tag_") {
            continue;
        }
        for triangle in &surface.triangles {
            let corner = |at: u32| {
                surface
                    .positions
                    .get(at as usize)
                    .map(|point| prop_place(prop, *point))
            };
            if let (Some(a), Some(b), Some(c)) = (
                corner(triangle[0]),
                corner(triangle[1]),
                corner(triangle[2]),
            ) {
                out.push([a, c, b]);
            }
        }
    }
    out
}

/// Normalises an effect path (`effects/…` with `.efx`, lowercase, forward slashes).
pub fn effect_path(effect: &str) -> String {
    let path = effect.trim().replace('\\', "/").to_ascii_lowercase();
    let path = path.trim_start_matches('/').to_string();
    let path = if path.is_empty() || path.starts_with("effects/") {
        path
    } else {
        format!("effects/{path}")
    };
    if path.is_empty() || path.ends_with(".efx") {
        path
    } else {
        format!("{path}.efx")
    }
}

/// An effect path without `effects/` and `.efx`, as `fx_runner` names it.
pub fn effect_played_name(effect: &str) -> String {
    effect
        .strip_prefix("effects/")
        .unwrap_or(effect)
        .strip_suffix(".efx")
        .unwrap_or(effect)
        .to_string()
}

/// The unit direction vector that an ambient effect points along.
pub fn effect_forward(effect: &Effect) -> [f32; 3] {
    let (yaw_sin, yaw_cos) = trig::sin_cos_deg(effect.yaw);
    let (pitch_sin, pitch_cos) = trig::sin_cos_deg(effect.pitch);
    [pitch_cos * yaw_cos, pitch_cos * yaw_sin, pitch_sin]
}

/// A new ambient effect pointing straight up.
pub fn new_effect(name: &str, effect: &str, at: [f32; 3]) -> Effect {
    Effect {
        name: name.to_string(),
        source: Source::Ja,
        effect: effect_path(effect),
        at,
        yaw: 0.0,
        pitch: PITCH_START,
        every: EVERY_START,
    }
}

/// A new placed lamp, defaulting `on` to `Fixture::Placeable` for a whole
/// model and `Fixture::Room` for a single mesh.
pub fn new_lamp(name: &str, model: &str, mesh: &str, at: [f32; 3]) -> Lamp {
    let on = if mesh.is_empty() {
        Fixture::Placeable
    } else {
        Fixture::Room
    };
    Lamp {
        name: name.to_string(),
        model: model.to_ascii_lowercase(),
        mesh: mesh.to_ascii_lowercase(),
        on,
        at,
        yaw: 0.0,
        pitch: 0.0,
        roll: 0.0,
        reason: String::new(),
    }
}

/// A human-readable label for a placed lamp (`model` or `model/mesh`).
pub fn lamp_label(lamp: &Lamp) -> String {
    if lamp.mesh.is_empty() {
        lamp.model.clone()
    } else {
        format!("{}/{}", lamp.model, lamp.mesh)
    }
}

/// A TOML text cut at its table headers: the text before the first header,
/// then each table from its header line to the next header line.
pub(crate) fn blocks(text: &str) -> Vec<String> {
    let mut blocks: Vec<String> = vec![String::new()];
    for line in text.split_inclusive('\n') {
        if line.trim_start().starts_with('[') {
            blocks.push(String::new());
        }
        blocks.last_mut().expect("one at least").push_str(line);
    }
    blocks
}

/// Reads a single light kind from a shipped `data/lights/<game>.toml` file
/// (which does not carry `schema_version`).
pub fn read_shipped_kind(text: &str, texture: &str, on: Fixture) -> Option<LightKind> {
    let document: toml_edit::DocumentMut = text.parse().ok()?;
    let tables = document.get("kind")?.as_array_of_tables()?;
    let table = tables.iter().find(|table| {
        let field = |key: &str| {
            table
                .get(key)
                .and_then(toml_edit::Item::as_str)
                .unwrap_or("")
        };
        field("texture").eq_ignore_ascii_case(texture)
            && field("on").eq_ignore_ascii_case(on.word())
    })?;
    let mut wrapped = toml_edit::DocumentMut::new();
    wrapped.insert(
        "schema_version",
        toml_edit::value(level_data::SCHEMA_VERSION),
    );
    let mut arr = toml_edit::ArrayOfTables::new();
    arr.push(table.clone());
    wrapped.insert("kind", toml_edit::Item::ArrayOfTables(arr));
    KindsFile::parse(&wrapped.to_string())
        .ok()?
        .kinds
        .into_iter()
        .next()
}

/// Reads the built-in placed lights for `(game, module)` from a
/// `data/lights/fittings.toml` text, giving each a deterministic read-only
/// name (`builtin.light-N`).
pub fn read_shipped_lights(text: &str, game: &str, module: &str) -> Result<Vec<Light>, String> {
    let document: toml_edit::DocumentMut = text.parse().map_err(|e| format!("{e}"))?;
    let Some(tables) = document
        .get("placed")
        .and_then(toml_edit::Item::as_array_of_tables)
    else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for table in tables.iter() {
        if !table_is_of(table, game, module) {
            continue;
        }
        let mut clean = table.clone();
        clean.remove("game");
        clean.remove("area");
        if clean.get("name").is_none() {
            clean.insert(
                "name",
                toml_edit::value(format!("builtin.light-{}", out.len() + 1)),
            );
        }
        let area = parse_single_area_table("light", clean)?;
        out.extend(area.lights);
    }
    Ok(out)
}

/// Reads the built-in placed lamps for `(game, module)` from a
/// `data/lights/fittings.toml` text, giving each a deterministic read-only
/// name (`builtin.lamp-N`).
pub fn read_shipped_lamps(text: &str, game: &str, module: &str) -> Result<Vec<Lamp>, String> {
    let document: toml_edit::DocumentMut = text.parse().map_err(|e| format!("{e}"))?;
    let Some(tables) = document
        .get("lamp")
        .and_then(toml_edit::Item::as_array_of_tables)
    else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for table in tables.iter() {
        if !table_is_of(table, game, module) {
            continue;
        }
        let mut clean = table.clone();
        clean.remove("game");
        clean.remove("area");
        if clean.get("name").is_none() {
            clean.insert(
                "name",
                toml_edit::value(format!("builtin.lamp-{}", out.len() + 1)),
            );
        }
        if clean.get("on").is_none() {
            let mesh = clean
                .get("mesh")
                .and_then(toml_edit::Item::as_str)
                .unwrap_or("");
            let on = if mesh.is_empty() { "placeable" } else { "room" };
            clean.insert("on", toml_edit::value(on));
        }
        let area = parse_single_area_table("lamp", clean)?;
        out.extend(area.lamps);
    }
    Ok(out)
}

fn table_is_of(table: &toml_edit::Table, game: &str, module: &str) -> bool {
    let field = |key: &str| {
        table
            .get(key)
            .and_then(toml_edit::Item::as_str)
            .unwrap_or("")
    };
    field("game").eq_ignore_ascii_case(game) && field("area").eq_ignore_ascii_case(module)
}

fn parse_single_area_table(key: &str, table: toml_edit::Table) -> Result<AreaFile, String> {
    let mut doc = toml_edit::DocumentMut::new();
    doc.insert(
        "schema_version",
        toml_edit::value(level_data::SCHEMA_VERSION),
    );
    doc.insert("module", toml_edit::value("probe"));
    let mut arr = toml_edit::ArrayOfTables::new();
    arr.push(table);
    doc.insert(key, toml_edit::Item::ArrayOfTables(arr));
    AreaFile::parse(&doc.to_string())
}
