//! `areas/<module>.toml`: what a mod adds to one area of the game. That is
//! props, panels, collision boxes, navigation links, ambient effects,
//! placed lights, lamps and the sun. The fields come from the level editor
//! of PR #767 (its `KjkArea` type at `c85128f65`).
//!
//! ```toml
//! schema_version = 1
//! module = "danm13"
//! own_lights = true
//! remove = ["box:other-mod.door_block", "sun"]
//!
//! [[prop]]
//! name = "my-mod.crate-1"
//! source = "kotor"
//! model = "plc_crate01"
//! position = [8.0, 2.0, 0.0]
//! yaw = 0.0
//! scale = 1.0
//! solid = true
//! box_low = [-0.5, -0.5, 0.0]
//! box_high = [0.5, 0.5, 1.0]
//!
//! [[box]]
//! name = "my-mod.ledge-1"
//! centre = [12.0, 4.0, 2.5]
//! size = [2.0, 1.0, 0.25]
//! yaw = 0.0
//! role = "walkable"
//!
//! [[link]]
//! name = "my-mod.drop-1"
//! kind = "drop"
//! from = [10.0, 4.0, 3.0]
//! to = [12.0, 4.0, 0.0]
//! ```
//!
//! Positions and sizes are metres in KOTOR's space, with Z up. A `yaw` is
//! degrees from +X, turning left. Every entry of a list has a name that is
//! unique for its kind in the file. A mod later in the load order replaces
//! an entry of the same kind and name, and removes one with `remove`
//! (`crate::merge`).

use serde::{Deserialize, Serialize};

use crate::fields::{
    Digest, Fields, Out, check_name, check_resref, finite, push_tables, tables, within,
};
use crate::{Capability, check_module};

/// The smallest side a box or a panel may have, in metres. A thinner box
/// would trace as nothing.
pub const SMALLEST_SIDE: f32 = 0.02;
/// The smallest and the largest scale a prop or a panel may be drawn at.
pub const SCALES: (f32, f32) = (0.05, 20.0);
/// The shortest and the longest stretch a panel's texture may repeat over,
/// in metres.
pub const TILES: (f32, f32) = (0.05, 100.0);
/// The fewest and the most seconds between two plays of an effect.
pub const EVERY: (f32, f32) = (0.05, 60.0);
/// How many seconds pass between two plays of an effect that sets no
/// `every`. Jedi Academy's `fx_runner` waits 200 milliseconds.
pub const EVERY_START: f32 = 0.2;
/// The pitch of an effect that sets none: straight up.
pub const PITCH_START: f32 = 90.0;
/// The highest a jump link may rise, in metres. That is the height of a
/// plain jump without a crouch (decision D6).
pub const HIGHEST_JUMP: f32 = 1.27;

/// The default size and tile repeat of a newly created panel.
pub const NEW_PANEL: ([f32; 3], f32) = ([2.0, 0.2, 3.0], 2.0);

/// The least radius of an area's sun, in metres, as in the PR's
/// `SunLight::LEAST_RADIUS`.
pub const LEAST_SUN_RADIUS: f32 = 100.0;

/// The kinds of entries of an area file that have a name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryKind {
    Prop,
    Panel,
    Box,
    Link,
    Effect,
    Light,
    Lamp,
}

impl EntryKind {
    pub const ALL: [EntryKind; 7] = [
        EntryKind::Prop,
        EntryKind::Panel,
        EntryKind::Box,
        EntryKind::Link,
        EntryKind::Effect,
        EntryKind::Light,
        EntryKind::Lamp,
    ];

    /// Its name in the file, as a table name and in `remove`.
    pub fn word(self) -> &'static str {
        match self {
            EntryKind::Prop => "prop",
            EntryKind::Panel => "panel",
            EntryKind::Box => "box",
            EntryKind::Link => "link",
            EntryKind::Effect => "effect",
            EntryKind::Light => "light",
            EntryKind::Lamp => "lamp",
        }
    }

    pub fn from_word(word: &str) -> Option<EntryKind> {
        EntryKind::ALL.into_iter().find(|kind| kind.word() == word)
    }

    /// Whether an entry of this kind can change the simulation. A prop or
    /// a panel changes it only when it is solid, but the kind alone does
    /// not say that, so a removed prop or panel counts.
    pub fn can_change_sim(self) -> bool {
        matches!(
            self,
            EntryKind::Prop | EntryKind::Panel | EntryKind::Box | EntryKind::Link
        )
    }
}

/// One entry of `remove`: an entry of an earlier mod by its kind and name,
/// or `sun`, which gives the level its own sun back.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum EntryRef {
    Entry(EntryKind, String),
    Sun,
}

impl EntryRef {
    /// Reads `box:door_block` or `sun`.
    pub fn parse(text: &str) -> Result<EntryRef, String> {
        if text == "sun" {
            return Ok(EntryRef::Sun);
        }
        let (kind, name) = text.split_once(':').ok_or_else(|| {
            format!("remove names {text:?}, which is not \"sun\" or \"<kind>:<name>\"")
        })?;
        let kind = EntryKind::from_word(kind).ok_or_else(|| {
            format!(
                "remove names {text:?}, whose kind is not prop, panel, box, link, effect, light or lamp"
            )
        })?;
        check_name(kind.word(), name)?;
        Ok(EntryRef::Entry(kind, name.to_string()))
    }

    pub fn can_change_sim(&self) -> bool {
        match self {
            EntryRef::Entry(kind, _) => kind.can_change_sim(),
            EntryRef::Sun => false,
        }
    }
}

impl std::fmt::Display for EntryRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EntryRef::Entry(kind, name) => write!(f, "{}:{name}", kind.word()),
            EntryRef::Sun => f.write_str("sun"),
        }
    }
}

/// Which game's files a prop or an effect is drawn from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// One of the area's own game's models, named by its resref.
    Kotor,
    /// A file of the player's own Jedi Academy install. A mod that uses one
    /// needs the capability `ja_assets`.
    Ja,
}

impl Source {
    pub fn word(self) -> &'static str {
        match self {
            Source::Kotor => "kotor",
            Source::Ja => "ja",
        }
    }

    fn read(fields: &Fields<'_>, owner: &str) -> Result<Source, String> {
        match fields.text("source")?.as_str() {
            "kotor" => Ok(Source::Kotor),
            "ja" => Ok(Source::Ja),
            other => Err(format!("{owner}: its source {other:?} is not kotor or ja")),
        }
    }
}

/// What a lamp's glowing texture is read as: a fitting of rooms or of
/// placeables. Light kinds use it too (`crate::kinds`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fixture {
    Room,
    Placeable,
}

impl Fixture {
    pub fn word(self) -> &'static str {
        match self {
            Fixture::Room => "room",
            Fixture::Placeable => "placeable",
        }
    }

    pub(crate) fn read(fields: &Fields<'_>, owner: &str) -> Result<Fixture, String> {
        match fields.text("on")?.as_str() {
            "room" => Ok(Fixture::Room),
            "placeable" => Ok(Fixture::Placeable),
            other => Err(format!(
                "{owner}: its on {other:?} is not room or placeable"
            )),
        }
    }
}

/// A model drawn in the area that is no object of the game.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Prop {
    pub name: String,
    pub source: Source,
    /// A KOTOR model's resref, or a Jedi Academy model's path in its
    /// archives (an MD3), lowercase with `/` between folders.
    pub model: String,
    pub position: [f32; 3],
    pub yaw: f32,
    pub scale: f32,
    pub solid: bool,
    /// For a KOTOR prop, the opposite corners of the box round its model at
    /// scale 1, in the model's own space. A solid KOTOR prop is solid as
    /// that box, so it needs one. A Jedi Academy prop has none, because its
    /// collision comes from its model.
    pub bounds: Option<([f32; 3], [f32; 3])>,
}

/// A box drawn with one texture of the area's own game.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Panel {
    pub name: String,
    pub texture: String,
    /// The middle of its underside.
    pub position: [f32; 3],
    /// Its length along its own X, Y and Z at scale 1.
    pub size: [f32; 3],
    pub yaw: f32,
    pub scale: f32,
    /// The texture repeats every `tile` metres along each face.
    pub tile: f32,
    /// How far the texture is shifted, in tiles.
    pub offset: [f32; 2],
    pub solid: bool,
}

/// What a collision box does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BoxRole {
    /// Solid for every body and every shot.
    #[default]
    Solid,
    /// Solid, and its top joins the navigation mesh, so characters walk
    /// over it.
    Walkable,
    /// Not solid. The navigation mesh under it is cut away, so characters
    /// go round it.
    Block,
    /// Not solid. Its top joins the navigation mesh as floor.
    Floor,
}

impl BoxRole {
    pub const ALL: [BoxRole; 4] = [
        BoxRole::Solid,
        BoxRole::Walkable,
        BoxRole::Block,
        BoxRole::Floor,
    ];

    pub fn word(self) -> &'static str {
        match self {
            BoxRole::Solid => "solid",
            BoxRole::Walkable => "walkable",
            BoxRole::Block => "block",
            BoxRole::Floor => "floor",
        }
    }

    /// Whether bodies and shots collide with this box.
    pub fn is_solid(self) -> bool {
        matches!(self, BoxRole::Solid | BoxRole::Walkable)
    }

    /// Whether this box's top joins the navigation mesh as walkable floor.
    pub fn has_floor(self) -> bool {
        matches!(self, BoxRole::Walkable | BoxRole::Floor)
    }

    /// Whether this box cuts away navigation faces underneath it.
    pub fn cuts_nav(self) -> bool {
        matches!(self, BoxRole::Block)
    }
}

impl Prop {
    /// A key without spaces that identifies this prop's model across sources.
    pub fn key(&self) -> String {
        match self.source {
            Source::Ja => self.model.clone(),
            Source::Kotor => format!("kotor:{}", self.model),
        }
    }

    /// The solid box around a solid KOTOR prop in world space, or `None` for
    /// a non-solid prop, a Jedi Academy prop, or one whose bounds are missing
    /// or thinner than `SMALLEST_SIDE` on every axis. `sin_cos_deg` gives the
    /// sine and cosine of an angle in degrees (use `collision::trig::sin_cos_deg`
    /// in simulation code for cross-platform determinism).
    pub fn solid_box_with(&self, sin_cos_deg: impl Fn(f32) -> (f32, f32)) -> Option<CollisionBox> {
        if !self.solid || self.source != Source::Kotor {
            return None;
        }
        let (low, high) = self.bounds?;
        let sides = [0, 1, 2].map(|axis| (high[axis] - low[axis]) * self.scale);
        if !sides.iter().any(|side| *side >= SMALLEST_SIDE) {
            return None;
        }
        let size = sides.map(|side| crate::fmax(side, SMALLEST_SIDE));
        let local = [0, 1, 2].map(|axis| (low[axis] + high[axis]) * 0.5 * self.scale);
        let (sin, cos) = sin_cos_deg(self.yaw);
        let centre = [
            self.position[0] + local[0] * cos - local[1] * sin,
            self.position[1] + local[0] * sin + local[1] * cos,
            self.position[2] + local[2],
        ];
        Some(CollisionBox {
            name: self.name.clone(),
            centre,
            size,
            yaw: self.yaw,
            role: BoxRole::Solid,
        })
    }
}

impl Panel {
    /// A key without spaces that identifies this panel's texture.
    pub fn key(&self) -> String {
        format!("panel:{}", self.texture)
    }

    /// `key` with the panel's size, tile repeat and offset. Two panels with
    /// one shape key at one scale have the same mesh.
    pub fn shape_key(&self) -> String {
        format!(
            "{}:{:?}x{:?}x{:?}:{:?}:{:?},{:?}",
            self.key(),
            self.size[0],
            self.size[1],
            self.size[2],
            self.tile,
            self.offset[0],
            self.offset[1]
        )
    }

    /// The solid box of a solid panel in world space, or `None` if not solid.
    pub fn solid_box(&self) -> Option<CollisionBox> {
        if !self.solid {
            return None;
        }
        let sides = self.size.map(|side| side * self.scale);
        if !sides.iter().any(|side| *side >= SMALLEST_SIDE) {
            return None;
        }
        let size = sides.map(|side| crate::fmax(side, SMALLEST_SIDE));
        let centre = [
            self.position[0],
            self.position[1],
            self.position[2] + size[2] * 0.5,
        ];
        Some(CollisionBox {
            name: self.name.clone(),
            centre,
            size,
            yaw: self.yaw,
            role: BoxRole::Solid,
        })
    }
}

impl Effect {
    /// The way this effect points, of length 1 (game space).
    ///
    /// Visual emitter direction only; never enters simulation state or digests.
    #[allow(clippy::disallowed_methods)]
    pub fn forward(&self) -> [f32; 3] {
        let (yaw_sin, yaw_cos) = self.yaw.to_radians().sin_cos();
        let (pitch_sin, pitch_cos) = self.pitch.to_radians().sin_cos();
        [pitch_cos * yaw_cos, pitch_cos * yaw_sin, pitch_sin]
    }

    /// The name the game plays this effect by: its path without `effects/`
    /// and `.efx` (such as `env/fire`).
    pub fn played_name(&self) -> String {
        let path = effect_path(&self.effect);
        path.trim_start_matches("effects/")
            .trim_end_matches(".efx")
            .to_string()
    }
}

/// A box the area adds. It is invisible in play.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CollisionBox {
    pub name: String,
    pub centre: [f32; 3],
    /// Its whole length along its own X, Y and Z.
    pub size: [f32; 3],
    pub yaw: f32,
    pub role: BoxRole,
}

/// How a walker crosses a link.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkKind {
    /// A jump, crossed either way.
    Jump,
    /// A drop, from `from` down to `to` only.
    Drop,
}

impl LinkKind {
    pub fn word(self) -> &'static str {
        match self {
            LinkKind::Jump => "jump",
            LinkKind::Drop => "drop",
        }
    }
}

/// A way between two floors that the navigation mesh does not join. Both
/// ends are where a walker's feet are.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NavLink {
    pub name: String,
    pub kind: LinkKind,
    pub from: [f32; 3],
    pub to: [f32; 3],
}

/// An ambient effect of Jedi Academy, played again and again where it
/// stands.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Effect {
    pub name: String,
    pub source: Source,
    /// The effect file's path, such as `effects/env/fire.efx`.
    pub effect: String,
    pub at: [f32; 3],
    pub yaw: f32,
    /// Degrees over the level. 90 points straight up.
    pub pitch: f32,
    /// Seconds between two plays.
    pub every: f32,
}

/// A light placed by hand.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Light {
    pub name: String,
    pub at: [f32; 3],
    /// Its colour times its strength. 1 is full white.
    pub colour: [f32; 3],
    /// How far it reaches, in metres.
    pub radius: f32,
    /// The way it shines, and how narrow its cone is. A cone of 0 shines
    /// all ways.
    pub aim: [f32; 3],
    pub cone: f32,
    /// The way a strip light runs and half its length. Both are zero for a
    /// light at one point.
    pub way: [f32; 3],
    pub half: f32,
    /// The glowing texture it stands for, if any.
    pub texture: String,
    /// Why it is there, in a sentence.
    pub reason: String,
}

/// A model of the game drawn where the area had none, whose glowing meshes
/// the fitted lights light.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Lamp {
    pub name: String,
    pub model: String,
    /// The one mesh of the model that is drawn. Empty for the whole model.
    pub mesh: String,
    pub on: Fixture,
    pub at: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub roll: f32,
    pub reason: String,
}

/// The area's sun, set in place of the game's.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sun {
    pub at: [f32; 3],
    pub colour: [f32; 3],
    pub multiplier: f32,
    pub radius: f32,
}

/// One `areas/<module>.toml` file.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AreaFile {
    /// The module whose area this is, such as `danm13`. The file's name
    /// must be this name.
    pub module: String,
    /// Whether the mod's lights and lamps replace the level's built-in
    /// ones. `None` keeps the value of the mod before it.
    pub own_lights: Option<bool>,
    /// Entries of earlier mods that this mod takes away.
    pub remove: Vec<EntryRef>,
    pub props: Vec<Prop>,
    pub panels: Vec<Panel>,
    pub boxes: Vec<CollisionBox>,
    pub links: Vec<NavLink>,
    pub effects: Vec<Effect>,
    pub lights: Vec<Light>,
    pub lamps: Vec<Lamp>,
    pub sun: Option<Sun>,
}

impl AreaFile {
    /// The name and the place of each thing that the file puts into the area.
    pub fn places(&self) -> impl Iterator<Item = (&str, [f32; 3])> {
        let props = self.props.iter().map(|prop| (&prop.name, prop.position));
        let panels = (self.panels.iter()).map(|panel| (&panel.name, panel.position));
        let effects = self.effects.iter().map(|effect| (&effect.name, effect.at));
        let lights = self.lights.iter().map(|light| (&light.name, light.at));
        let lamps = self.lamps.iter().map(|lamp| (&lamp.name, lamp.at));
        (props.chain(panels).chain(effects))
            .chain(lights)
            .chain(lamps)
            .map(|(name, at)| (name.as_str(), at))
    }
}

/// `the <kind> "<name>"`, the owner named in an entry's errors.
pub fn owner(kind: EntryKind, name: &str) -> String {
    format!("the {} {name:?}", kind.word())
}

/// A named entry of an area file.
pub trait Entry: Clone {
    const KIND: EntryKind;
    fn name(&self) -> &str;
    /// Whether the entry changes the simulation.
    fn changes_sim(&self) -> bool;
}

/// How an entry is read, written, checked and hashed.
pub(crate) trait EntryFields: Entry {
    /// The fields the entry may have.
    const FIELDS: &'static [&'static str];
    fn read(fields: &Fields<'_>, owner: &str) -> Result<Self, String>;
    fn write(&self) -> Out;
    fn check(&self, owner: &str) -> Result<(), String>;
    /// Adds the entry's simulation part to `digest`.
    fn hash_sim(&self, _digest: &mut Digest) {}
}

/// Implements [`Entry`] for entry types whose name is the field `name`.
macro_rules! entry {
    ($($kind:ident => $type:ty, sim: $sim:expr;)*) => {$(
        impl Entry for $type {
            const KIND: EntryKind = EntryKind::$kind;
            fn name(&self) -> &str {
                &self.name
            }
            fn changes_sim(&self) -> bool {
                let sim: fn(&$type) -> bool = $sim;
                sim(self)
            }
        }
    )*};
}

entry! {
    Prop => Prop, sim: |prop| prop.solid;
    Panel => Panel, sim: |panel| panel.solid;
    Box => CollisionBox, sim: |_| true;
    Link => NavLink, sim: |_| true;
    Effect => Effect, sim: |_| false;
    Light => Light, sim: |_| false;
    Lamp => Lamp, sim: |_| false;
}

impl EntryFields for Prop {
    const FIELDS: &'static [&'static str] = &[
        "name", "source", "model", "position", "yaw", "scale", "solid", "box_low", "box_high",
    ];

    fn read(fields: &Fields<'_>, owner: &str) -> Result<Self, String> {
        let bounds = match (
            fields.opt_numbers("box_low")?,
            fields.opt_numbers("box_high")?,
        ) {
            (None, None) => None,
            (Some(low), Some(high)) => Some((low, high)),
            _ => return Err(format!("{owner}: it has only one of box_low and box_high")),
        };
        Ok(Prop {
            name: fields.text("name")?,
            source: Source::read(fields, owner)?,
            model: fields.text("model")?.to_ascii_lowercase(),
            position: fields.numbers("position")?,
            yaw: fields.number("yaw")?,
            scale: fields.number("scale")?,
            solid: fields.flag("solid")?,
            bounds,
        })
    }

    fn write(&self) -> Out {
        let out = Out::default()
            .text("name", &self.name)
            .text("source", self.source.word())
            .text("model", &self.model)
            .numbers("position", &self.position)
            .number("yaw", self.yaw)
            .number("scale", self.scale)
            .flag("solid", self.solid);
        match &self.bounds {
            Some((low, high)) => out.numbers("box_low", low).numbers("box_high", high),
            None => out,
        }
    }

    fn check(&self, owner: &str) -> Result<(), String> {
        finite(owner, "position", &self.position)?;
        finite(owner, "yaw", &[self.yaw])?;
        within(owner, "scale", self.scale, SCALES)?;
        match self.source {
            Source::Kotor => check_resref(owner, "model", &self.model, crate::RESREF_LEN)?,
            Source::Ja if self.model.trim().is_empty() => {
                return Err(format!("{owner}: it names no model"));
            }
            Source::Ja => {}
        }
        match (&self.bounds, self.source) {
            (Some(_), Source::Ja) => Err(format!(
                "{owner}: a Jedi Academy prop takes its collision from its model and has no box_low or box_high"
            )),
            (None, Source::Kotor) if self.solid => Err(format!(
                "{owner}: a solid KOTOR prop needs box_low and box_high"
            )),
            (Some((low, high)), _) => {
                finite(owner, "box_low", low)?;
                finite(owner, "box_high", high)?;
                match (0..3).all(|axis| low[axis] <= high[axis]) {
                    true => Ok(()),
                    false => Err(format!("{owner}: its box_low is above its box_high")),
                }
            }
            _ => Ok(()),
        }
    }

    fn hash_sim(&self, digest: &mut Digest) {
        digest
            .text(&self.name)
            .text(self.source.word())
            .text(&self.model)
            .numbers(&self.position)
            .number(self.yaw)
            .number(self.scale);
        if let Some((low, high)) = &self.bounds {
            digest.numbers(low).numbers(high);
        }
    }
}

impl EntryFields for Panel {
    const FIELDS: &'static [&'static str] = &[
        "name", "texture", "position", "size", "yaw", "scale", "tile", "offset", "solid",
    ];

    fn read(fields: &Fields<'_>, _owner: &str) -> Result<Self, String> {
        Ok(Panel {
            name: fields.text("name")?,
            texture: fields.text("texture")?.to_ascii_lowercase(),
            position: fields.numbers("position")?,
            size: fields.numbers("size")?,
            yaw: fields.number("yaw")?,
            scale: fields.opt_number("scale")?.unwrap_or(1.0),
            tile: fields.number("tile")?,
            offset: fields.opt_numbers("offset")?.unwrap_or([0.0; 2]),
            solid: fields.flag("solid")?,
        })
    }

    fn write(&self) -> Out {
        Out::default()
            .text("name", &self.name)
            .text("texture", &self.texture)
            .numbers("position", &self.position)
            .numbers("size", &self.size)
            .number("yaw", self.yaw)
            .some(self.scale != 1.0, |out| out.number("scale", self.scale))
            .number("tile", self.tile)
            .numbers("offset", &self.offset)
            .flag("solid", self.solid)
    }

    fn check(&self, owner: &str) -> Result<(), String> {
        check_resref(owner, "texture", &self.texture, crate::RESREF_LEN)?;
        finite(owner, "position", &self.position)?;
        finite(owner, "yaw", &[self.yaw])?;
        finite(owner, "offset", &self.offset)?;
        check_sides(owner, &self.size)?;
        within(owner, "scale", self.scale, SCALES)?;
        within(owner, "tile", self.tile, TILES)
    }

    fn hash_sim(&self, digest: &mut Digest) {
        digest
            .text(&self.name)
            .numbers(&self.position)
            .numbers(&self.size)
            .number(self.yaw)
            .number(self.scale);
    }
}

/// Refuses a side shorter than [`SMALLEST_SIDE`].
fn check_sides(owner: &str, size: &[f32; 3]) -> Result<(), String> {
    finite(owner, "size", size)?;
    match size.iter().all(|side| *side >= SMALLEST_SIDE) {
        true => Ok(()),
        false => Err(format!(
            "{owner}: its size has a side under {SMALLEST_SIDE} metres"
        )),
    }
}

impl EntryFields for CollisionBox {
    const FIELDS: &'static [&'static str] = &["name", "centre", "size", "yaw", "role"];

    fn read(fields: &Fields<'_>, owner: &str) -> Result<Self, String> {
        let role = match fields.opt_text("role")? {
            None => BoxRole::Solid,
            Some(word) => BoxRole::ALL
                .into_iter()
                .find(|role| role.word() == word)
                .ok_or_else(|| {
                    format!("{owner}: its role {word:?} is not solid, walkable, block or floor")
                })?,
        };
        Ok(CollisionBox {
            name: fields.text("name")?,
            centre: fields.numbers("centre")?,
            size: fields.numbers("size")?,
            yaw: fields.number("yaw")?,
            role,
        })
    }

    fn write(&self) -> Out {
        Out::default()
            .text("name", &self.name)
            .numbers("centre", &self.centre)
            .numbers("size", &self.size)
            .number("yaw", self.yaw)
            .some(self.role != BoxRole::Solid, |out| {
                out.text("role", self.role.word())
            })
    }

    fn check(&self, owner: &str) -> Result<(), String> {
        finite(owner, "centre", &self.centre)?;
        finite(owner, "yaw", &[self.yaw])?;
        check_sides(owner, &self.size)
    }

    fn hash_sim(&self, digest: &mut Digest) {
        digest
            .text(&self.name)
            .numbers(&self.centre)
            .numbers(&self.size)
            .number(self.yaw)
            .text(self.role.word());
    }
}

impl EntryFields for NavLink {
    const FIELDS: &'static [&'static str] = &["name", "kind", "from", "to"];

    fn read(fields: &Fields<'_>, owner: &str) -> Result<Self, String> {
        let kind = match fields.text("kind")?.as_str() {
            "jump" => LinkKind::Jump,
            "drop" => LinkKind::Drop,
            other => return Err(format!("{owner}: its kind {other:?} is not jump or drop")),
        };
        Ok(NavLink {
            name: fields.text("name")?,
            kind,
            from: fields.numbers("from")?,
            to: fields.numbers("to")?,
        })
    }

    fn write(&self) -> Out {
        Out::default()
            .text("name", &self.name)
            .text("kind", self.kind.word())
            .numbers("from", &self.from)
            .numbers("to", &self.to)
    }

    fn check(&self, owner: &str) -> Result<(), String> {
        finite(owner, "from", &self.from)?;
        finite(owner, "to", &self.to)?;
        if self.from == self.to {
            return Err(format!("{owner}: it starts and ends at one point"));
        }
        let rise = self.to[2] - self.from[2];
        match self.kind {
            LinkKind::Drop if rise >= 0.0 => Err(format!(
                "{owner}: a drop must end lower than it starts, and it rises {rise} metres"
            )),
            LinkKind::Jump if rise > HIGHEST_JUMP => Err(format!(
                "{owner}: a jump may rise at most {HIGHEST_JUMP} metres, and it rises {rise} metres"
            )),
            _ => Ok(()),
        }
    }

    fn hash_sim(&self, digest: &mut Digest) {
        digest
            .text(&self.name)
            .text(self.kind.word())
            .numbers(&self.from)
            .numbers(&self.to);
    }
}

/// An effect's path as a mod keeps it: lowercase, `/` between folders,
/// under `effects/` and ending in `.efx`. `env/fire` and
/// `effects\env\fire.efx` are both `effects/env/fire.efx`.
pub fn effect_path(effect: &str) -> String {
    let path = effect.trim().replace('\\', "/").to_ascii_lowercase();
    let path = path.trim_start_matches('/');
    let path = match path.starts_with("effects/") {
        true => path.to_string(),
        false => format!("effects/{path}"),
    };
    match path.ends_with(".efx") {
        true => path,
        false => format!("{path}.efx"),
    }
}

impl EntryFields for Effect {
    const FIELDS: &'static [&'static str] =
        &["name", "source", "effect", "at", "yaw", "pitch", "every"];

    fn read(fields: &Fields<'_>, owner: &str) -> Result<Self, String> {
        Ok(Effect {
            name: fields.text("name")?,
            source: Source::read(fields, owner)?,
            effect: effect_path(&fields.text("effect")?),
            at: fields.numbers("at")?,
            yaw: fields.opt_number("yaw")?.unwrap_or(0.0),
            pitch: fields.opt_number("pitch")?.unwrap_or(PITCH_START),
            every: fields.opt_number("every")?.unwrap_or(EVERY_START),
        })
    }

    fn write(&self) -> Out {
        Out::default()
            .text("name", &self.name)
            .text("source", self.source.word())
            .text("effect", &self.effect)
            .numbers("at", &self.at)
            .number("yaw", self.yaw)
            .number("pitch", self.pitch)
            .number("every", self.every)
    }

    fn check(&self, owner: &str) -> Result<(), String> {
        if self.source != Source::Ja {
            return Err(format!(
                "{owner}: only Jedi Academy effects exist, so its source must be ja"
            ));
        }
        if self.effect.len() <= "effects/.efx".len() {
            return Err(format!("{owner}: it names no effect file"));
        }
        finite(owner, "at", &self.at)?;
        finite(owner, "yaw", &[self.yaw])?;
        within(owner, "pitch", self.pitch, (-90.0, 90.0))?;
        within(owner, "every", self.every, EVERY)
    }
}

impl EntryFields for Light {
    const FIELDS: &'static [&'static str] = &[
        "name", "at", "colour", "radius", "aim", "cone", "way", "half", "texture", "reason",
    ];

    fn read(fields: &Fields<'_>, _owner: &str) -> Result<Self, String> {
        Ok(Light {
            name: fields.text("name")?,
            at: fields.numbers("at")?,
            colour: fields.numbers("colour")?,
            radius: fields.number("radius")?,
            aim: fields.opt_numbers("aim")?.unwrap_or([0.0; 3]),
            cone: fields.opt_number("cone")?.unwrap_or(0.0),
            way: fields.opt_numbers("way")?.unwrap_or([0.0; 3]),
            half: fields.opt_number("half")?.unwrap_or(0.0),
            texture: fields.opt_text("texture")?.unwrap_or_else(String::new),
            reason: fields.opt_text("reason")?.unwrap_or_else(String::new),
        })
    }

    fn write(&self) -> Out {
        Out::default()
            .text("name", &self.name)
            .numbers("at", &self.at)
            .numbers("colour", &self.colour)
            .number("radius", self.radius)
            .some(self.aim != [0.0; 3] || self.cone != 0.0, |out| {
                out.numbers("aim", &self.aim).number("cone", self.cone)
            })
            .some(self.way != [0.0; 3] || self.half != 0.0, |out| {
                out.numbers("way", &self.way).number("half", self.half)
            })
            .some(!self.texture.is_empty(), |out| {
                out.text("texture", &self.texture)
            })
            .some(!self.reason.is_empty(), |out| {
                out.text("reason", &self.reason)
            })
    }

    fn check(&self, owner: &str) -> Result<(), String> {
        for (key, numbers) in [
            ("at", &self.at[..]),
            ("colour", &self.colour),
            ("radius", &[self.radius]),
            ("aim", &self.aim),
            ("cone", &[self.cone]),
            ("way", &self.way),
            ("half", &[self.half]),
        ] {
            finite(owner, key, numbers)?;
        }
        let at_least_0 = self.colour.iter().chain([&self.cone, &self.half]);
        match self.radius > 0.0 && at_least_0.into_iter().all(|number| *number >= 0.0) {
            true => Ok(()),
            false => Err(format!(
                "{owner}: its radius must be above 0, and its colour, cone and half at least 0"
            )),
        }
    }
}

impl EntryFields for Lamp {
    const FIELDS: &'static [&'static str] = &[
        "name", "model", "mesh", "on", "at", "yaw", "pitch", "roll", "reason",
    ];

    fn read(fields: &Fields<'_>, owner: &str) -> Result<Self, String> {
        Ok(Lamp {
            name: fields.text("name")?,
            model: fields.text("model")?.to_ascii_lowercase(),
            mesh: fields.opt_text("mesh")?.unwrap_or_else(String::new),
            on: Fixture::read(fields, owner)?,
            at: fields.numbers("at")?,
            yaw: fields.opt_number("yaw")?.unwrap_or(0.0),
            pitch: fields.opt_number("pitch")?.unwrap_or(0.0),
            roll: fields.opt_number("roll")?.unwrap_or(0.0),
            reason: fields.opt_text("reason")?.unwrap_or_else(String::new),
        })
    }

    fn write(&self) -> Out {
        let mut out = Out::default()
            .text("name", &self.name)
            .text("model", &self.model)
            .some(!self.mesh.is_empty(), |out| out.text("mesh", &self.mesh))
            .text("on", self.on.word())
            .numbers("at", &self.at);
        for (key, degrees) in [
            ("yaw", self.yaw),
            ("pitch", self.pitch),
            ("roll", self.roll),
        ] {
            out = out.some(degrees != 0.0, |out| out.number(key, degrees));
        }
        out.some(!self.reason.is_empty(), |out| {
            out.text("reason", &self.reason)
        })
    }

    fn check(&self, owner: &str) -> Result<(), String> {
        check_resref(owner, "model", &self.model, crate::RESREF_LEN)?;
        finite(owner, "at", &self.at)?;
        finite(owner, "turn", &[self.yaw, self.pitch, self.roll])
    }
}

impl Sun {
    const FIELDS: &'static [&'static str] = &["at", "colour", "multiplier", "radius"];

    fn read(fields: &Fields<'_>) -> Result<Sun, String> {
        fields.only(Sun::FIELDS)?;
        Ok(Sun {
            at: fields.numbers("at")?,
            colour: fields.numbers("colour")?,
            multiplier: fields.number("multiplier")?,
            radius: fields.number("radius")?,
        })
    }

    fn write(&self) -> Out {
        Out::default()
            .numbers("at", &self.at)
            .numbers("colour", &self.colour)
            .number("multiplier", self.multiplier)
            .number("radius", self.radius)
    }

    fn check(&self) -> Result<(), String> {
        let owner = "the sun";
        finite(owner, "at", &self.at)?;
        finite(owner, "colour", &self.colour)?;
        finite(owner, "multiplier", &[self.multiplier])?;
        finite(owner, "radius", &[self.radius])?;
        if (self.colour.iter().chain([&self.multiplier])).any(|number| *number < 0.0) {
            return Err("the sun: its colour and multiplier must be at least 0".to_string());
        }
        match self.radius >= LEAST_SUN_RADIUS {
            true => Ok(()),
            false => Err(format!(
                "the sun: its radius must be at least {LEAST_SUN_RADIUS} metres"
            )),
        }
    }
}

/// The entries of one kind in `document`, each read and checked.
fn read_entries<T: EntryFields>(document: &toml_edit::DocumentMut) -> Result<Vec<T>, String> {
    let mut entries = Vec::new();
    for (index, table) in tables(document, T::KIND.word())?.into_iter().enumerate() {
        let unnamed = format!("{} number {}", T::KIND.word(), index + 1);
        let named = table.get("name").and_then(toml_edit::Item::as_str);
        let owner = named.map_or(unnamed, |name| owner(T::KIND, name));
        let fields = Fields::new(table, owner.clone());
        fields.only(T::FIELDS)?;
        entries.push(T::read(&fields, &owner)?);
    }
    Ok(entries)
}

/// Checks each entry and refuses two entries of one kind with one name.
fn check_entries<T: EntryFields>(entries: &[T]) -> Result<(), String> {
    let mut names = std::collections::BTreeSet::new();
    for entry in entries {
        check_name(T::KIND.word(), entry.name())?;
        entry.check(&owner(T::KIND, entry.name()))?;
        if !names.insert(entry.name()) {
            return Err(format!(
                "two {} entries are named {:?}",
                T::KIND.word(),
                entry.name()
            ));
        }
    }
    Ok(())
}

impl AreaFile {
    const FIELDS: &'static [&'static str] = &[
        "schema_version",
        "module",
        "own_lights",
        "remove",
        "prop",
        "panel",
        "box",
        "link",
        "effect",
        "light",
        "lamp",
        "sun",
    ];

    /// Reads and checks the text of an area file.
    pub fn parse(text: &str) -> Result<AreaFile, String> {
        let document = crate::fields::document(text)?;
        let top = Fields::new(document.as_table(), "the file");
        top.only(AreaFile::FIELDS)?;
        let remove = top
            .opt_texts("remove")?
            .iter()
            .map(|text| EntryRef::parse(text))
            .collect::<Result<_, _>>()?;
        let sun = match top.opt_table("sun")? {
            Some(table) => Some(Sun::read(&Fields::new(table, "the sun"))?),
            None => None,
        };
        let area = AreaFile {
            module: top.text("module")?,
            own_lights: top.opt_flag("own_lights")?,
            remove,
            props: read_entries(&document)?,
            panels: read_entries(&document)?,
            boxes: read_entries(&document)?,
            links: read_entries(&document)?,
            effects: read_entries(&document)?,
            lights: read_entries(&document)?,
            lamps: read_entries(&document)?,
            sun,
        };
        area.check()?;
        Ok(area)
    }

    /// Refuses a bad value, two entries of one kind with one name, and a
    /// `remove` that names an entry the file itself has.
    pub fn check(&self) -> Result<(), String> {
        check_module(&self.module, crate::RESREF_LEN)?;
        check_entries(&self.props)?;
        check_entries(&self.panels)?;
        check_entries(&self.boxes)?;
        check_entries(&self.links)?;
        check_entries(&self.effects)?;
        check_entries(&self.lights)?;
        check_entries(&self.lamps)?;
        if let Some(sun) = &self.sun {
            sun.check()?;
        }
        let mut removed = std::collections::BTreeSet::new();
        for gone in &self.remove {
            if !removed.insert(gone) {
                return Err(format!("remove names {gone} twice"));
            }
            let own = match gone {
                EntryRef::Sun => self.sun.is_some(),
                EntryRef::Entry(kind, name) => self.names(*kind).any(|own| own == name),
            };
            if own {
                return Err(format!(
                    "remove names {gone}, which this file sets itself. A file removes only the entries of earlier mods"
                ));
            }
        }
        Ok(())
    }

    /// The names of the file's entries of `kind`.
    pub fn names(&self, kind: EntryKind) -> Box<dyn Iterator<Item = &str> + '_> {
        fn of<T: Entry>(entries: &[T]) -> Box<dyn Iterator<Item = &str> + '_> {
            Box::new(entries.iter().map(Entry::name))
        }
        match kind {
            EntryKind::Prop => of(&self.props),
            EntryKind::Panel => of(&self.panels),
            EntryKind::Box => of(&self.boxes),
            EntryKind::Link => of(&self.links),
            EntryKind::Effect => of(&self.effects),
            EntryKind::Light => of(&self.lights),
            EntryKind::Lamp => of(&self.lamps),
        }
    }

    /// The file's text. Every number reads back to the same bits.
    pub fn write(&self) -> String {
        let mut document = crate::fields::new_document();
        document.insert("module", toml_edit::value(self.module.as_str()));
        if let Some(own) = self.own_lights {
            document.insert("own_lights", toml_edit::value(own));
        }
        if !self.remove.is_empty() {
            let list: toml_edit::Array = self.remove.iter().map(ToString::to_string).collect();
            document.insert("remove", toml_edit::value(list));
        }
        fn put<T: EntryFields>(document: &mut toml_edit::DocumentMut, entries: &[T]) {
            push_tables(
                document,
                T::KIND.word(),
                entries.iter().map(|entry| entry.write().0),
            );
        }
        put(&mut document, &self.props);
        put(&mut document, &self.panels);
        put(&mut document, &self.boxes);
        put(&mut document, &self.links);
        put(&mut document, &self.effects);
        put(&mut document, &self.lights);
        put(&mut document, &self.lamps);
        if let Some(sun) = &self.sun {
            document.insert("sun", toml_edit::Item::Table(sun.write().0));
        }
        document.to_string()
    }

    /// Whether the file changes the simulation. A box, a solid prop or
    /// panel, a link, and the removal of a prop, panel, box or link do.
    /// Lights, lamps, the sun, effects and props without collision do not.
    pub fn changes_sim(&self) -> bool {
        fn any<T: Entry>(entries: &[T]) -> bool {
            entries.iter().any(Entry::changes_sim)
        }
        any(&self.props)
            || any(&self.panels)
            || any(&self.boxes)
            || any(&self.links)
            || self.remove.iter().any(EntryRef::can_change_sim)
    }

    /// The digest of the file's simulation part, or `None` when the file
    /// does not change the simulation. Lights, lamps, the sun, effects and
    /// props without collision are not part of it.
    pub fn sim_digest(&self) -> Option<[u8; 32]> {
        if !self.changes_sim() {
            return None;
        }
        let mut digest = Digest::new("kjk-level-data-area-sim-v1");
        digest.text(&self.module);
        fn section<T: EntryFields>(digest: &mut Digest, entries: &[T]) {
            let sim: Vec<&T> = entries.iter().filter(|entry| entry.changes_sim()).collect();
            digest.text(T::KIND.word()).count(sim.len());
            for entry in sim {
                entry.hash_sim(digest);
            }
        }
        section(&mut digest, &self.props);
        section(&mut digest, &self.panels);
        section(&mut digest, &self.boxes);
        section(&mut digest, &self.links);
        let removed: Vec<&EntryRef> = self
            .remove
            .iter()
            .filter(|gone| gone.can_change_sim())
            .collect();
        digest.text("remove").count(removed.len());
        for gone in removed {
            digest.text(&gone.to_string());
        }
        Some(digest.finish())
    }

    /// The capabilities a mod needs for this file. It always needs
    /// `areas`, and `ja_assets` too when a prop or an effect comes from
    /// Jedi Academy.
    pub fn capabilities(&self) -> Vec<Capability> {
        let mut needs = vec![Capability::Areas];
        if self.has_ja_assets() {
            needs.push(Capability::JaAssets);
        }
        needs
    }

    /// Whether this area file uses any Jedi Academy prop or effect.
    pub fn has_ja_assets(&self) -> bool {
        self.props.iter().any(|prop| prop.source == Source::Ja)
            || self
                .effects
                .iter()
                .any(|effect| effect.source == Source::Ja)
    }

    /// Whether this area file adds lights or lamps, or turns off built-in
    /// lights via `own_lights = true` (decision D23).
    pub fn has_mod_lights(&self) -> bool {
        !self.lights.is_empty() || !self.lamps.is_empty() || self.own_lights == Some(true)
    }

    /// Solid Jedi Academy props in this area file, whose collision meshes come
    /// from the player's Jedi Academy install.
    pub fn solid_ja_props(&self) -> impl Iterator<Item = &Prop> {
        self.props
            .iter()
            .filter(|prop| prop.solid && prop.source == Source::Ja)
    }

    /// A digest of only the lighting fields of this area (`own_lights`,
    /// `lights`, `lamps` and `sun`), or `None` when none of them is set.
    /// Used by the fitted-light cache key (`fitted-lights-v3`) so a change to
    /// boxes, props, effects, quests or scripts does not rebuild the grid.
    pub fn lighting_digest(&self) -> Option<[u8; 32]> {
        if self.own_lights.is_none()
            && self.lights.is_empty()
            && self.lamps.is_empty()
            && self.sun.is_none()
        {
            return None;
        }
        let mut digest = Digest::new("kjk-level-data-area-lighting-v1");
        digest.text(&self.module);
        digest.flag(self.own_lights.is_some());
        if let Some(own) = self.own_lights {
            digest.flag(own);
        }
        digest.text("lights").count(self.lights.len());
        for light in &self.lights {
            digest
                .text(&light.name)
                .numbers(&light.at)
                .numbers(&light.colour)
                .number(light.radius)
                .numbers(&light.aim)
                .number(light.cone)
                .numbers(&light.way)
                .number(light.half)
                .text(&light.texture);
        }
        digest.text("lamps").count(self.lamps.len());
        for lamp in &self.lamps {
            digest
                .text(&lamp.name)
                .text(&lamp.model)
                .text(&lamp.mesh)
                .text(lamp.on.word())
                .numbers(&lamp.at)
                .number(lamp.yaw)
                .number(lamp.pitch)
                .number(lamp.roll);
        }
        digest.flag(self.sun.is_some());
        if let Some(sun) = &self.sun {
            digest
                .numbers(&sun.at)
                .numbers(&sun.colour)
                .number(sun.multiplier)
                .number(sun.radius);
        }
        Some(digest.finish())
    }
}
