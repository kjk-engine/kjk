//! The content of an area that only kjk understands (`kjk-area.toml`):
//! props, panels and collision boxes. The original games never read this
//! file.
//!
//! ```toml
//! [[prop]]
//! name = "crate-1"
//! model = "models/map_objects/imperial/crate_h.md3"
//! position = [10.5, 2.0, 0.0]
//! yaw = 90.0
//! scale = 1.0
//! solid = true
//!
//! [[prop]]
//! name = "crate-2"
//! source = "kotor"
//! model = "plc_crate01"
//! position = [8.0, 2.0, 0.0]
//! yaw = 0.0
//! scale = 1.0
//! solid = true
//! box_low = [-0.5, -0.5, 0.0]
//! box_high = [0.5, 0.5, 1.0]
//!
//! [[panel]]
//! name = "panel-1"
//! texture = "nar_wall03"
//! position = [12.4, -3.1, 0.0]
//! size = [1.5, 0.2, 4.0]
//! yaw = 90.0
//! tile = 2.0
//! offset = [0.0, 0.0]
//! solid = true
//!
//! [[box]]
//! name = "ledge-1"
//! centre = [12.0, 4.0, 2.5]
//! size = [2.0, 1.0, 0.25]
//! yaw = 0.0
//! role = "walkable"
//! ```
//!
//! A box's `role` says what it does (`BoxRole`); a box without one is
//! solid.
//!
//! Positions and sizes are metres in KOTOR's space (Z up). `yaw` is degrees
//! from +X, turning left. A prop's model is a path inside Jedi Academy's
//! archives: the project names it and never holds a copy of it. A prop is
//! drawn at `scale` times its size in Jedi Academy, whose unit is
//! `collision::UNIT` (an inch). A solid prop's triangles are solid for every
//! body, as a room's are.
//!
//! A prop with `source = "kotor"` is one of the area's own game's models,
//! named by its resref and drawn as scenery (`PropKind::Kotor`). A panel is
//! a box that kjk draws with one of the game's textures (`PropKind::Panel`).
//! Both are kept with the props, in the order the file lists them.

use collision::trig;

/// The area's kjk-only content.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct KjkArea {
    pub props: Vec<Prop>,
    pub boxes: Vec<CollisionBox>,
    /// The lights placed by hand (`lights`), as `[[light]]` tables. A new
    /// map keeps its own here. An installed level takes the ones kjk's
    /// light data holds for it (`data/lights/fittings.toml`) until the
    /// project changes them, and keeps its own here from then on
    /// (`own_lights`).
    pub lights: Vec<crate::lights::PlacedLight>,
    /// The lamps placed by hand (`lamps`), as `[[lamp]]` tables, kept as
    /// the lights are.
    pub lamps: Vec<crate::lamps::PlacedLamp>,
    /// Jedi Academy's ambient effects placed in the area, as `[[effect]]`
    /// tables (`effects`).
    pub effects: Vec<crate::effects::AmbientEffect>,
    /// Whether an installed level's `lights` and `lamps` are the project's
    /// own: its whole list of both, used in place of the ones kjk's light
    /// data holds for the level. False while the project has not changed
    /// them, and they are then left out of the file. Written as
    /// `own_lights = true`.
    pub own_lights: bool,
    /// The links between floors that walkers jump or drop across
    /// (`collision::nav::Link`), as `[[link]]` tables.
    pub links: Vec<NavLink>,
    /// The area's sun as the project sets it, in place of the game's: a
    /// `[sun]` table. `None` keeps the game's.
    pub sun: Option<SunLight>,
}

/// An area's sun: the light of a room's model that reaches 100 m or more,
/// far over the level (`game::sun`). Where it stands (metres, game space),
/// its colour, how strong it is, and how far it reaches.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SunLight {
    pub at: [f32; 3],
    pub colour: [f32; 3],
    pub multiplier: f32,
    pub radius: f32,
}

impl SunLight {
    /// The least reach that counts as a sun (`game::shadows::SUN_RADIUS`).
    pub const LEAST_RADIUS: f32 = 100.0;

    /// Its bearing (degrees from +X, turning left) and height (degrees over
    /// the horizon) seen from `middle`, and how far it is.
    pub fn seen_from(&self, middle: [f32; 3]) -> (f32, f32, f32) {
        let [x, y, z] = std::array::from_fn(|axis| self.at[axis] - middle[axis]);
        let flat = (x * x + y * y).sqrt();
        (
            y.atan2(x).to_degrees(),
            z.atan2(flat).to_degrees(),
            (flat * flat + z * z).sqrt(),
        )
    }

    /// The sun moved to `bearing` and `height` (degrees) seen from
    /// `middle`, `distance` metres from it. `sin_cos` gives a degree
    /// angle's sine and cosine.
    pub fn placed(
        &self,
        middle: [f32; 3],
        (bearing, height, distance): (f32, f32, f32),
        sin_cos: &dyn Fn(f32) -> (f32, f32),
    ) -> SunLight {
        let (bearing_sin, bearing_cos) = sin_cos(bearing);
        let (height_sin, height_cos) = sin_cos(height.clamp(-89.9, 89.9));
        let flat = distance * height_cos;
        SunLight {
            at: [
                middle[0] + flat * bearing_cos,
                middle[1] + flat * bearing_sin,
                middle[2] + distance * height_sin,
            ],
            ..*self
        }
    }
}

/// A way between two floors the navigation mesh does not join: a jump
/// (crossed either way) or a drop (from `from` down to `to` only), from
/// where a walker leaves to where it lands (metres, the feet).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NavLink {
    pub kind: collision::nav::LinkKind,
    pub from: [f32; 3],
    pub to: [f32; 3],
}

/// A thing kjk draws in the area that is no object of the game: a Jedi
/// Academy model, one of the game's own models, or a panel (`PropKind`).
#[derive(Debug, Clone, PartialEq)]
pub struct Prop {
    pub name: String,
    /// What it is drawn from, lowercase. A Jedi Academy prop's is its
    /// model's path in Jedi Academy's archives (an MD3), with `/` between
    /// folders. A KOTOR prop's is its model's resref. A panel's is its
    /// texture's resref.
    pub model: String,
    /// Where it stands. A panel's is the middle of its underside.
    pub position: [f32; 3],
    pub yaw: f32,
    pub scale: f32,
    pub solid: bool,
    pub kind: PropKind,
}

/// What a prop is drawn from.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum PropKind {
    /// A model of Jedi Academy's archives, read from the player's own
    /// Jedi Academy.
    #[default]
    JediAcademy,
    /// A model of the area's own game, drawn at rest as scenery. It is no
    /// object of the level: nothing uses it, it holds nothing, it runs no
    /// script and no save keeps it. `low` and `high` are the opposite
    /// corners of the box round the model at scale 1 (metres, the model's
    /// own space), which the level editor measures when it places the prop.
    /// A solid one is solid as that box, so the game reads no model to
    /// build the area's collision. Both zero when they were never measured:
    /// such a prop is not solid.
    Kotor { low: [f32; 3], high: [f32; 3] },
    /// A box drawn with one texture of the area's own game. `size` is its
    /// length along its own X, Y and Z (metres) at scale 1. The texture
    /// repeats every `tile` metres along each face, shifted by `offset`
    /// (in tiles), so it keeps one scale whatever the panel's size.
    Panel {
        size: [f32; 3],
        tile: f32,
        offset: [f32; 2],
    },
}

/// A new panel's size and how often its texture repeats (metres).
pub const NEW_PANEL: ([f32; 3], f32) = ([2.0, 0.1, 2.0], 2.0);

/// The shortest and the longest stretch a panel's texture may repeat over,
/// in metres.
pub const TILES: (f32, f32) = (0.05, 100.0);

/// A box the area adds, invisible in play: by its role, solid collision,
/// or a change to where the game's characters find their way.
#[derive(Debug, Clone, PartialEq)]
pub struct CollisionBox {
    pub name: String,
    pub centre: [f32; 3],
    /// Its whole length along its own X, Y and Z, each above 0.
    pub size: [f32; 3],
    pub yaw: f32,
    pub role: BoxRole,
}

/// What a box does. The navigation mesh is the floor the game's
/// characters find their way over (`docs/NAV.md`); a player walks on the
/// collision whatever the mesh holds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BoxRole {
    /// Solid for every body and every shot.
    #[default]
    Solid,
    /// Solid, and its top joins the navigation mesh, so characters walk
    /// over it: a platform, a step, a bridge.
    Walkable,
    /// Not solid. The navigation mesh under it is cut away, so characters
    /// go round it.
    NavBlock,
    /// Not solid. Its top joins the navigation mesh: floor for the
    /// characters where the walkmeshes leave a gap, such as between two
    /// rooms that do not meet edge to edge.
    NavFloor,
}

impl BoxRole {
    pub const ALL: [BoxRole; 4] = [
        BoxRole::Solid,
        BoxRole::Walkable,
        BoxRole::NavBlock,
        BoxRole::NavFloor,
    ];

    /// Its name in `kjk-area.toml` and in `edit role`.
    pub fn word(self) -> &'static str {
        match self {
            BoxRole::Solid => "solid",
            BoxRole::Walkable => "walkable",
            BoxRole::NavBlock => "block",
            BoxRole::NavFloor => "floor",
        }
    }

    pub fn from_word(word: &str) -> Option<BoxRole> {
        BoxRole::ALL.into_iter().find(|role| role.word() == word)
    }

    /// Whether bodies and shots meet it.
    pub fn solid(self) -> bool {
        matches!(self, BoxRole::Solid | BoxRole::Walkable)
    }
}

/// The smallest side a box may have, in metres: thinner than a triangle's
/// slab (1 cm) it would trace as nothing.
pub const SMALLEST_SIDE: f32 = 0.02;

/// The smallest and the largest scale a prop may be drawn at.
pub const SCALES: (f32, f32) = (0.05, 20.0);

impl CollisionBox {
    /// Its eight corners: bit 0 of the index picks the box's +X side, bit
    /// 1 its +Y side, bit 2 its +Z side.
    pub fn corners(&self) -> [[f32; 3]; 8] {
        let (sin, cos) = trig::sin_cos_deg(self.yaw);
        let half = self.size.map(|side| side * 0.5);
        std::array::from_fn(|at| {
            let local = [0, 1, 2].map(|axis| {
                if at & (1 << axis) != 0 {
                    half[axis]
                } else {
                    -half[axis]
                }
            });
            [
                self.centre[0] + local[0] * cos - local[1] * sin,
                self.centre[1] + local[0] * sin + local[1] * cos,
                self.centre[2] + local[2],
            ]
        })
    }

    /// Its corners, the normals of its six faces and its twelve edges, for
    /// a convex brush (`collision::LevelBuilder::convex`).
    pub fn hull(&self) -> collision::clip_file::Hull {
        let (sin, cos) = trig::sin_cos_deg(self.yaw);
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
        collision::clip_file::Hull {
            points: self.corners().to_vec(),
            faces,
            edges,
        }
    }

    /// Its top's two triangles, wound up.
    pub fn top(&self) -> [[[f32; 3]; 3]; 2] {
        let c = self.corners();
        [[c[4], c[5], c[7]], [c[4], c[7], c[6]]]
    }

    /// Whether `point` lies inside it.
    pub fn holds(&self, point: [f32; 3]) -> bool {
        let (sin, cos) = trig::sin_cos_deg(self.yaw);
        let d = [0, 1, 2].map(|axis| point[axis] - self.centre[axis]);
        let local = [d[0] * cos + d[1] * sin, -d[0] * sin + d[1] * cos, d[2]];
        (0..3).all(|axis| local[axis].abs() <= self.size[axis] * 0.5)
    }

    /// Its twelve triangles, each wound to face out, for drawing.
    pub fn triangles(&self) -> Vec<[[f32; 3]; 3]> {
        let c = self.corners();
        // Each face by its four corners, counter-clockwise seen from
        // outside.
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
}

impl Prop {
    /// What tells this prop's model from every other's: a Jedi Academy
    /// prop's model path, a KOTOR prop's model after `kotor:`, and a
    /// panel's texture after `panel:`. It has no space in it. A model read
    /// once is kept by it, and a bake lists a prop by it with the prop's
    /// shape (`shape_key`).
    pub fn key(&self) -> String {
        match self.kind {
            PropKind::JediAcademy => self.model.clone(),
            PropKind::Kotor { .. } => format!("kotor:{}", self.model),
            PropKind::Panel { .. } => format!("panel:{}", self.model),
        }
    }

    /// `key` with what else shapes the prop's mesh: a panel's size, its
    /// tile and its offset. Two props with one shape key at one scale have
    /// the same mesh. It has no space in it.
    pub fn shape_key(&self) -> String {
        match self.kind {
            PropKind::Panel { size, tile, offset } => format!(
                "{}:{:?}x{:?}x{:?}:{:?}:{:?},{:?}",
                self.key(),
                size[0],
                size[1],
                size[2],
                tile,
                offset[0],
                offset[1]
            ),
            _ => self.key(),
        }
    }

    /// A new panel named `name` with the texture `texture`, its underside's
    /// middle at `position`.
    pub fn panel(name: String, texture: &str, position: [f32; 3]) -> Prop {
        Prop {
            name,
            model: texture.to_ascii_lowercase(),
            position,
            yaw: 0.0,
            scale: 1.0,
            solid: true,
            kind: PropKind::Panel {
                size: NEW_PANEL.0,
                tile: NEW_PANEL.1,
                offset: [0.0; 2],
            },
        }
    }

    /// The box a KOTOR prop or a panel is solid as, where it stands: the
    /// box round the model, or the panel itself. `None` for a Jedi Academy
    /// prop, which is solid as its triangles (`triangles`), and for a KOTOR
    /// prop whose box was never measured.
    pub fn solid_box(&self) -> Option<CollisionBox> {
        let (low, high) = match self.kind {
            PropKind::JediAcademy => return None,
            PropKind::Kotor { low, high } => (low, high),
            PropKind::Panel { size, .. } => (
                [-size[0] * 0.5, -size[1] * 0.5, 0.0],
                [size[0] * 0.5, size[1] * 0.5, size[2]],
            ),
        };
        let sides = [0, 1, 2].map(|axis| (high[axis] - low[axis]) * self.scale);
        if !sides.iter().any(|side| *side >= SMALLEST_SIDE) {
            return None;
        }
        let middle = [0, 1, 2].map(|axis| (low[axis] + high[axis]) * 0.5 * self.scale);
        let (sin, cos) = trig::sin_cos_deg(self.yaw);
        Some(CollisionBox {
            name: self.name.clone(),
            centre: [
                self.position[0] + middle[0] * cos - middle[1] * sin,
                self.position[1] + middle[0] * sin + middle[1] * cos,
                self.position[2] + middle[2],
            ],
            size: sides.map(|side| side.max(SMALLEST_SIDE)),
            yaw: self.yaw,
            role: BoxRole::Solid,
        })
    }

    /// A point of the model (Jedi Academy units, its own space) where the
    /// prop stands in the area: scaled, turned by its yaw, moved to its
    /// position.
    pub fn place(&self, point: [f32; 3]) -> [f32; 3] {
        let (sin, cos) = trig::sin_cos_deg(self.yaw);
        let scale = collision::UNIT * self.scale;
        let [x, y, z] = point.map(|value| value * scale);
        [
            self.position[0] + x * cos - y * sin,
            self.position[1] + x * sin + y * cos,
            self.position[2] + z,
        ]
    }

    /// The model's triangles where the prop stands, from its MD3's bytes:
    /// what a solid prop adds to the collision. A surface named as JA's
    /// tags are (`tag_…`) holds no geometry and is left out. An MD3 winds
    /// its triangles clockwise seen from outside; each is given here
    /// counter-clockwise, so its face's normal points out and the 1 cm slab
    /// the level makes of it lies inside the prop.
    pub fn triangles(&self, md3: &fmt_ja::md3::Md3) -> Vec<[[f32; 3]; 3]> {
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
                        .map(|point| self.place(*point))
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
}

/// Why `kjk-area.toml` does not read.
fn bad(what: impl std::fmt::Display) -> String {
    format!("kjk-area.toml: {what}")
}

fn number(item: Option<&toml_edit::Item>, what: &str) -> Result<f32, String> {
    let item = item.ok_or_else(|| bad(format!("{what} is missing")))?;
    item.as_float()
        .map(|value| value as f32)
        .or_else(|| item.as_integer().map(|value| value as f32))
        .filter(|value| value.is_finite())
        .ok_or_else(|| bad(format!("{what} is not a number")))
}

fn triple(item: Option<&toml_edit::Item>, what: &str) -> Result<[f32; 3], String> {
    let array = item
        .and_then(toml_edit::Item::as_array)
        .ok_or_else(|| bad(format!("{what} is not a list of three numbers")))?;
    let values: Vec<f32> = array
        .iter()
        .filter_map(|value| {
            value
                .as_float()
                .map(|value| value as f32)
                .or_else(|| value.as_integer().map(|value| value as f32))
        })
        .filter(|value| value.is_finite())
        .collect();
    <[f32; 3]>::try_from(values).map_err(|_| bad(format!("{what} is not a list of three numbers")))
}

fn text(item: Option<&toml_edit::Item>, what: &str) -> Result<String, String> {
    item.and_then(toml_edit::Item::as_str)
        .map(str::to_string)
        .ok_or_else(|| bad(format!("{what} is missing")))
}

fn pair(item: Option<&toml_edit::Item>, what: &str) -> Result<[f32; 2], String> {
    let array = item
        .and_then(toml_edit::Item::as_array)
        .ok_or_else(|| bad(format!("{what} is not a list of two numbers")))?;
    let values: Vec<f32> = array
        .iter()
        .filter_map(|value| {
            value
                .as_float()
                .map(|value| value as f32)
                .or_else(|| value.as_integer().map(|value| value as f32))
        })
        .filter(|value| value.is_finite())
        .collect();
    <[f32; 2]>::try_from(values).map_err(|_| bad(format!("{what} is not a list of two numbers")))
}

fn flag(item: Option<&toml_edit::Item>, what: &str) -> Result<bool, String> {
    item.and_then(toml_edit::Item::as_bool)
        .ok_or_else(|| bad(format!("{what} is not true or false")))
}

/// A `[[prop]]` table's prop.
fn read_prop(table: &toml_edit::Table) -> Result<Prop, String> {
    let kind = match table.get("source") {
        None => PropKind::JediAcademy,
        Some(item) => match item.as_str() {
            Some("jedi-academy") => PropKind::JediAcademy,
            Some("kotor") => {
                let corner = |key: &str, what: &str| match table.get(key) {
                    None => Ok([0.0; 3]),
                    item => triple(item, what),
                };
                PropKind::Kotor {
                    low: corner("box_low", "a prop's box_low")?,
                    high: corner("box_high", "a prop's box_high")?,
                }
            }
            _ => return Err(bad("a prop's source is not jedi-academy or kotor")),
        },
    };
    Ok(Prop {
        name: text(table.get("name"), "a prop's name")?,
        model: text(table.get("model"), "a prop's model")?.to_ascii_lowercase(),
        position: triple(table.get("position"), "a prop's position")?,
        yaw: number(table.get("yaw"), "a prop's yaw")?,
        scale: number(table.get("scale"), "a prop's scale")?,
        solid: flag(table.get("solid"), "a prop's solid")?,
        kind,
    })
}

/// A `[[panel]]` table's panel.
fn read_panel(table: &toml_edit::Table) -> Result<Prop, String> {
    let size = triple(table.get("size"), "a panel's size")?;
    if size.iter().any(|side| *side < SMALLEST_SIDE) {
        return Err(bad(format!(
            "a panel's size has a side under {SMALLEST_SIDE} metres"
        )));
    }
    let tile = number(table.get("tile"), "a panel's tile")?;
    if !(TILES.0..=TILES.1).contains(&tile) {
        return Err(bad(format!(
            "a panel's tile is not from {} to {} metres",
            TILES.0, TILES.1
        )));
    }
    Ok(Prop {
        name: text(table.get("name"), "a panel's name")?,
        model: text(table.get("texture"), "a panel's texture")?.to_ascii_lowercase(),
        position: triple(table.get("position"), "a panel's position")?,
        yaw: number(table.get("yaw"), "a panel's yaw")?,
        scale: match table.get("scale") {
            None => 1.0,
            item => number(item, "a panel's scale")?,
        },
        solid: flag(table.get("solid"), "a panel's solid")?,
        kind: PropKind::Panel {
            size,
            tile,
            offset: match table.get("offset") {
                None => [0.0; 2],
                item => pair(item, "a panel's offset")?,
            },
        },
    })
}

impl KjkArea {
    /// Reads the file's text. Every entry must have all its fields.
    pub fn parse(source: &str) -> Result<KjkArea, String> {
        let document: toml_edit::DocumentMut = source.parse().map_err(bad)?;
        let mut area = KjkArea {
            own_lights: document
                .get("own_lights")
                .and_then(toml_edit::Item::as_bool)
                .unwrap_or(false),
            ..KjkArea::default()
        };
        let tables = |key: &str| {
            document
                .get(key)
                .and_then(toml_edit::Item::as_array_of_tables)
                .map(|tables| tables.iter().collect::<Vec<_>>())
                .unwrap_or_else(Vec::new)
        };
        // The props and the panels are one list, in the file's order: a
        // prop keeps its number in the list when the file is written and
        // read again.
        let mut drawn: Vec<(Option<isize>, bool, &toml_edit::Table)> = (tables("prop").into_iter())
            .map(|table| (table.position(), false, table))
            .chain((tables("panel").into_iter()).map(|table| (table.position(), true, table)))
            .collect();
        drawn.sort_by_key(|(position, panel, _)| (*position, *panel));
        for (_, panel, table) in drawn {
            area.props.push(if panel {
                read_panel(table)?
            } else {
                read_prop(table)?
            });
        }
        for table in tables("box") {
            area.boxes.push(CollisionBox {
                name: text(table.get("name"), "a box's name")?,
                centre: triple(table.get("centre"), "a box's centre")?,
                size: triple(table.get("size"), "a box's size")?,
                yaw: number(table.get("yaw"), "a box's yaw")?,
                role: match table.get("role") {
                    None => BoxRole::Solid,
                    Some(item) => item.as_str().and_then(BoxRole::from_word).ok_or_else(|| {
                        bad("a box's role is not solid, walkable, block or floor")
                    })?,
                },
            });
        }
        for table in tables("light") {
            area.lights
                .push(crate::lights::PlacedLight::read(table).map_err(bad)?);
        }
        for table in tables("lamp") {
            area.lamps
                .push(crate::lamps::PlacedLamp::read(table).map_err(bad)?);
        }
        for table in tables("effect") {
            area.effects
                .push(crate::effects::AmbientEffect::read(table).map_err(bad)?);
        }
        if let Some(table) = document.get("sun").and_then(toml_edit::Item::as_table) {
            area.sun = Some(SunLight {
                at: triple(table.get("at"), "the sun's at")?,
                colour: triple(table.get("colour"), "the sun's colour")?,
                multiplier: number(table.get("multiplier"), "the sun's multiplier")?,
                radius: number(table.get("radius"), "the sun's radius")?,
            });
        }
        for table in tables("link") {
            let kind = match text(table.get("kind"), "a link's kind")?.as_str() {
                "jump" => collision::nav::LinkKind::Jump,
                "drop" => collision::nav::LinkKind::Drop,
                _ => return Err(bad("a link's kind is not jump or drop")),
            };
            area.links.push(NavLink {
                kind,
                from: triple(table.get("from"), "a link's from")?,
                to: triple(table.get("to"), "a link's to")?,
            });
        }
        Ok(area)
    }

    /// The file's text. Numbers are written so they read back to the same
    /// bits.
    pub fn write(&self) -> String {
        let mut out = String::from(
            "# What only kjk understands in this area: props, panels and\n\
             # collision boxes. Written by kjk's level editor (docs/LEVEL-EDIT.md).\n",
        );
        let quote = |text: &str| crate::quoted(text);
        let triple = |v: [f32; 3]| format!("[{:?}, {:?}, {:?}]", v[0], v[1], v[2]);
        if self.own_lights {
            out.push_str(
                "\n# The lights and lamps placed by hand below are this level's whole\n\
                 # list, used in place of the ones kjk's light data holds for it.\n\
                 own_lights = true\n",
            );
        }
        for prop in &self.props {
            match prop.kind {
                PropKind::JediAcademy | PropKind::Kotor { .. } => {
                    out.push_str(&format!("\n[[prop]]\nname = {}\n", quote(&prop.name)));
                    if matches!(prop.kind, PropKind::Kotor { .. }) {
                        out.push_str("source = \"kotor\"\n");
                    }
                    out.push_str(&format!(
                        "model = {}\nposition = {}\nyaw = {:?}\nscale = {:?}\nsolid = {}\n",
                        quote(&prop.model),
                        triple(prop.position),
                        prop.yaw,
                        prop.scale,
                        prop.solid,
                    ));
                    if let PropKind::Kotor { low, high } = prop.kind {
                        out.push_str(&format!(
                            "box_low = {}\nbox_high = {}\n",
                            triple(low),
                            triple(high)
                        ));
                    }
                }
                PropKind::Panel { size, tile, offset } => {
                    out.push_str(&format!(
                        "\n[[panel]]\nname = {}\ntexture = {}\nposition = {}\nsize = {}\nyaw = {:?}\n",
                        quote(&prop.name),
                        quote(&prop.model),
                        triple(prop.position),
                        triple(size),
                        prop.yaw,
                    ));
                    // A panel at its own size is written without a scale.
                    if prop.scale != 1.0 {
                        out.push_str(&format!("scale = {:?}\n", prop.scale));
                    }
                    out.push_str(&format!(
                        "tile = {:?}\noffset = [{:?}, {:?}]\nsolid = {}\n",
                        tile, offset[0], offset[1], prop.solid,
                    ));
                }
            }
        }
        for shape in &self.boxes {
            out.push_str(&format!(
                "\n[[box]]\nname = {}\ncentre = {}\nsize = {}\nyaw = {:?}\n",
                quote(&shape.name),
                triple(shape.centre),
                triple(shape.size),
                shape.yaw,
            ));
            // A solid box is written as before boxes had roles.
            if shape.role != BoxRole::Solid {
                out.push_str(&format!("role = {}\n", quote(shape.role.word())));
            }
        }
        for light in &self.lights {
            out.push_str(&format!("\n[[light]]\n{}", light.table(&[])));
        }
        for lamp in &self.lamps {
            out.push_str(&format!("\n[[lamp]]\n{}", lamp.table(&[])));
        }
        for effect in &self.effects {
            out.push_str(&format!("\n[[effect]]\n{}", effect.table()));
        }
        if let Some(sun) = &self.sun {
            out.push_str(&format!(
                "\n[sun]\nat = {}\ncolour = {}\nmultiplier = {:?}\nradius = {:?}\n",
                triple(sun.at),
                triple(sun.colour),
                sun.multiplier,
                sun.radius,
            ));
        }
        for link in &self.links {
            let kind = match link.kind {
                collision::nav::LinkKind::Jump => "jump",
                collision::nav::LinkKind::Drop => "drop",
            };
            out.push_str(&format!(
                "\n[[link]]\nkind = {}\nfrom = {}\nto = {}\n",
                quote(kind),
                triple(link.from),
                triple(link.to),
            ));
        }
        out
    }

    /// A name no prop or box has yet: `stem-N` for the smallest N from 1.
    pub fn free_name(&self, stem: &str) -> String {
        (1..)
            .map(|n| format!("{stem}-{n}"))
            .find(|name| {
                !self.props.iter().any(|prop| &prop.name == name)
                    && !self.boxes.iter().any(|shape| &shape.name == name)
                    && !self.effects.iter().any(|effect| &effect.name == name)
            })
            .expect("some number is free")
    }
}
