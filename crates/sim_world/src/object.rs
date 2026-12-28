//! Shared area object facts, mutable object state, faction reputation, and the
//! [`Object`] ECS component.

use crate::math::DetFloat as _;
use std::collections::BTreeMap;
use std::ops::{Deref, DerefMut};
use std::sync::Arc;

use bevy_ecs::prelude::Component;
use collision::nav::NavMesh;

use crate::bulk::Bulk;
use crate::combat::damage::Relation;
use crate::combat::sheet::{Sheet, Weapon, factions};
use crate::factions::Allegiances;
use crate::math;

/// A quarter turn (degrees): from a door's or placeable's bearing to its
/// facing (`ObjectKind::facing`).
const QUARTER_TURN: f32 = 90.0;

/// What an object is: the GIT's lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ObjectKind {
    Creature,
    Door,
    Placeable,
    Trigger,
    Waypoint,
    Sound,
    Encounter,
    Store,
}

impl ObjectKind {
    pub const ALL: [ObjectKind; 8] = [
        ObjectKind::Creature,
        ObjectKind::Door,
        ObjectKind::Placeable,
        ObjectKind::Trigger,
        ObjectKind::Waypoint,
        ObjectKind::Sound,
        ObjectKind::Encounter,
        ObjectKind::Store,
    ];

    #[inline]
    pub fn index(self) -> u8 {
        self as u8
    }

    #[inline]
    pub fn from_index(index: u8) -> Option<ObjectKind> {
        ObjectKind::ALL.get(usize::from(index)).copied()
    }

    #[inline]
    fn borne(self) -> bool {
        matches!(self, ObjectKind::Door | ObjectKind::Placeable)
    }

    /// The facing (degrees from +X) of an object of this kind turned to `yaw`.
    #[inline]
    pub fn facing(self, yaw: f32) -> f32 {
        if self.borne() {
            yaw + QUARTER_TURN
        } else {
            yaw
        }
    }

    /// The `yaw` that turns an object of this kind to `facing`.
    #[inline]
    pub fn yaw_facing(self, facing: f32) -> f32 {
        if self.borne() {
            facing - QUARTER_TURN
        } else {
            facing
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            ObjectKind::Creature => "creature",
            ObjectKind::Door => "door",
            ObjectKind::Placeable => "placeable",
            ObjectKind::Trigger => "trigger",
            ObjectKind::Waypoint => "waypoint",
            ObjectKind::Sound => "sound",
            ObjectKind::Encounter => "encounter",
            ObjectKind::Store => "store",
        }
    }
}

/// Where a door or trigger leads (`LinkedToModule`, `LinkedTo`), both lowercase.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub module: String,
    pub tag: String,
    pub destination: Option<u32>,
}

/// Whether a door can be opened by a player; for a placeable, only whether it
/// is placed locked (`Locked`, else `Never`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Opens {
    Yes,
    Locked,
    Never,
}

/// Which ways a door opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Ways {
    #[default]
    One,
    FirstToFront,
    FirstToBack,
}

/// A door's or placeable's lock beyond whether it is locked.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Lock {
    pub lockable: bool,
    pub open_dc: u8,
    pub close_dc: u8,
    pub key: String,
    pub key_required: bool,
    pub auto_remove_key: bool,
    pub rated: Option<(u8, i8)>,
}

impl Lock {
    /// The DC Security and a mine's blast meet to open the lock.
    pub fn difficulty(&self, pc_level: i32) -> u8 {
        let plain = rules::interaction::security::PLAIN_CLASS;
        let Some((class, modifier)) = self.rated.filter(|(class, _)| *class != plain) else {
            return self.open_dc;
        };
        let scaled = if class == rules::interaction::security::SCALED_CLASS {
            i32::from(rules::interaction::security::SCALED_BONUS) + pc_level
        } else {
            0
        };
        let rated = i32::from(rules::interaction::security::RATED_DC);
        (rated + i32::from(modifier) + scaled).clamp(0, i32::from(u8::MAX)) as u8
    }
}

/// What stands between a blow and a door's or placeable's hit points.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Toughness {
    pub hardness: u8,
    pub plot: bool,
    pub min_one_hp: bool,
    pub not_blastable: bool,
    pub hostile: bool,
}

/// An item a module's object starts with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldItem {
    pub template: String,
    pub stack: u16,
    pub slot: Option<u8>,
    pub droppable: bool,
    pub infinite: bool,
}

impl HeldItem {
    /// `droppable` and `infinite` as one byte.
    #[inline]
    pub fn flags(&self) -> u8 {
        u8::from(self.droppable) | u8::from(self.infinite) << 1
    }
}

/// A store's terms (its UTM).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StoreTerms {
    pub markup: i32,
    pub markdown: i32,
    pub sells: bool,
    pub buys: bool,
}

impl StoreTerms {
    pub fn encode(&self, out: &mut sim_core::wire::Writer) {
        out.u32(self.markup as u32);
        out.u32(self.markdown as u32);
        out.u8(u8::from(self.sells) | u8::from(self.buys) << 1);
    }
}

/// A `traps.2da` row.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TrapRow {
    pub label: String,
    pub script: String,
    pub set_dc: u8,
    pub detect_mod: u8,
    pub disarm_mod: u8,
    pub name: u32,
    pub kit: String,
    pub model: String,
    pub sound: String,
}

/// A trap's facts: its `traps.2da` row and its template's trap fields.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Trap {
    pub row: u8,
    pub detectable: bool,
    pub disarmable: bool,
    pub flagged: bool,
    pub one_shot: bool,
    pub detect_dc: u8,
    pub disarm_dc: u8,
    pub key: String,
    pub auto_remove_key: bool,
}

/// What an encounter's UTE and GIT entry give it.
#[derive(Debug, Clone, PartialEq)]
pub struct Encounter {
    pub active: bool,
    pub reset: bool,
    pub reset_time_s: i32,
    pub respawns: i32,
    pub spawn_option: i32,
    pub max_creatures: i32,
    pub rec_creatures: i32,
    pub player_only: bool,
    pub difficulty: i32,
    pub creatures: Vec<EncounterCreature>,
    pub points: Vec<EncounterPoint>,
}

/// One creature an encounter may make.
#[derive(Debug, Clone, PartialEq)]
pub struct EncounterCreature {
    pub template: String,
    pub cr: f32,
    pub single: bool,
    pub guaranteed: i32,
}

/// A spawn point: where (metres) and its `Orientation` (radians).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EncounterPoint {
    pub at: [f32; 3],
    pub orientation: f32,
}

impl EncounterPoint {
    /// The facing of a creature made here (degrees from +X).
    #[inline]
    pub fn yaw(&self) -> f32 {
        90.0 - self.orientation.to_degrees()
    }
}

impl Encounter {
    /// `creatures` in the order the executables keep them: by challenge rating,
    /// highest first, equals in their own order.
    pub fn sorted(mut creatures: Vec<EncounterCreature>) -> Vec<EncounterCreature> {
        creatures.sort_by(|a, b| b.cr.partial_cmp(&a.cr).unwrap_or(std::cmp::Ordering::Equal));
        creatures
    }
}

/// A waypoint's note on the area's map.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapNote {
    pub text: String,
    pub enabled: bool,
}

/// A creature's `appearance.2da` row and what the game reads off it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Body {
    pub appearance: u16,
    pub size: u8,
    pub movement: u8,
    pub walk_mps: f32,
    pub run_mps: f32,
    pub head_arc_h: f32,
    pub bag: u8,
    pub destroy_ms: u32,
    pub fade_ms: Option<u32>,
    pub bulk: Option<Bulk>,
}

impl Body {
    /// `creaturespeed.2da`'s `NOMOVE` row.
    pub const NOMOVE: u8 = 1;

    /// Whether its appearance gives it no movement (`moverate` NOMOVE).
    #[inline]
    pub fn immobile(&self) -> bool {
        self.movement == Self::NOMOVE
    }

    pub fn encode(&self, out: &mut sim_core::wire::Writer) {
        out.u16(self.appearance);
        out.u8(self.size);
        out.u8(self.movement);
        out.f32(self.walk_mps);
        out.f32(self.run_mps);
        out.f32(self.head_arc_h);
        out.u8(self.bag);
        out.u32(self.destroy_ms);
        out.u32(self.fade_ms.unwrap_or(u32::MAX));
    }

    pub fn decode(
        input: &mut sim_core::wire::ByteReader<'_>,
    ) -> Result<Body, sim_core::wire::DecodeError> {
        Ok(Body {
            appearance: input.u16()?,
            size: input.u8()?,
            movement: input.u8()?,
            walk_mps: input.f32()?,
            run_mps: input.f32()?,
            head_arc_h: input.f32()?,
            bag: input.u8()?,
            destroy_ms: input.u32()?,
            fade_ms: Some(input.u32()?).filter(|ms| *ms != u32::MAX),
            bulk: None,
        })
    }
}

/// How far a creature sees and hears (metres).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Senses {
    pub sight: f32,
    pub hearing: f32,
}

/// KOTOR's own attack, for a creature whose model has no humanoid skeleton.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Strike {
    pub weapon: Option<Weapon>,
    pub hit_distance: f32,
    pub hit_ms: u16,
}

impl Strike {
    pub const BLANK: Strike = Strike {
        weapon: None,
        hit_distance: 0.0,
        hit_ms: 0,
    };
}

/// Whether blows may break `facts` open (KOTOR's Bash).
#[inline]
pub fn bashable(facts: &ObjectData, locked: bool, hit_points: Option<(i32, i32)>) -> bool {
    matches!(facts.kind, ObjectKind::Door | ObjectKind::Placeable)
        && !facts.is_static_door()
        && locked
        && !facts.toughness.plot
        && hit_points.is_some_and(|(now, _)| now > 0)
}

/// One object of the module, as the sim knows it.
#[derive(Debug, Clone, PartialEq)]
pub struct ObjectData {
    pub kind: ObjectKind,
    pub tag: String,
    pub cased_tag: String,
    pub placed_tag: String,
    pub template: String,
    pub position: [f32; 3],
    pub yaw: f32,
    pub link: Option<Link>,
    pub geometry: Vec<[f32; 3]>,
    pub use_points: Vec<[f32; 3]>,
    pub transitions: Vec<(u16, u32)>,
    pub drawn: Arc<[Bulk]>,
    pub opens: Opens,
    pub state: u8,
    pub ways: Ways,
    /// How long a door takes to open before a body can pass it, in ms: from
    /// the start of its opening clip to the moment its open walkmesh takes
    /// over (`session::door_open_ms`). 0 for a door that opens at once and
    /// for every other object.
    pub open_ms: u16,
    pub scripts: Vec<(String, String)>,
    pub conversation: String,
    pub sheet: Option<Sheet>,
    pub senses: Option<Senses>,
    pub classes: Vec<(u8, u8)>,
    pub gender: u8,
    pub subrace: u8,
    pub personal_space: f32,
    pub strike: Option<Strike>,
    pub challenge: f32,
    pub multiplier_set: u8,
    pub name: String,
    pub inventory: Vec<HeldItem>,
    pub container: bool,
    pub useable: bool,
    pub store: Option<StoreTerms>,
    pub lock: Option<Lock>,
    pub hit_points: Option<(i32, i32)>,
    pub toughness: Toughness,
    pub faction: u8,
    pub body: Option<Body>,
    pub trap: Option<Trap>,
    pub map_note: Option<MapNote>,
    pub interruptable: bool,
    pub not_reorienting: bool,
    pub will_not_render: bool,
    /// The `portraits.2da` row a creature's template names (`PortraitId`).
    /// It is `None` for an object that is not a creature, for a template
    /// without the field, and for a companion's template that a save from
    /// before the field keeps. Only the views read it: the sim never does,
    /// so it is not part of the module's digest.
    pub portrait: Option<u16>,
    pub pitch_variation: f32,
    pub encounter: Option<Box<Encounter>>,
    pub spared_locks: Vec<String>,
}

/// A tag as its data writes it (`text`), when that has capitals; empty otherwise.
pub fn cased(text: &str) -> String {
    let text = text.trim();
    if text.bytes().any(|byte| byte.is_ascii_uppercase()) {
        text.to_string()
    } else {
        String::new()
    }
}

/// A tag as `GetTag` gives it: its cased form, if it has one.
#[inline]
pub fn written<'a>(tag: &'a str, cased: &'a str) -> &'a str {
    if cased.is_empty() { tag } else { cased }
}

impl ObjectData {
    /// An object with nothing to it but its kind, tag and place.
    pub fn bare(kind: ObjectKind, tag: &str, position: [f32; 3]) -> ObjectData {
        ObjectData {
            kind,
            tag: tag.into(),
            ..ObjectData::unknown("", position, 0.0)
        }
    }

    /// Whether its body is a model of a creature, without the skeleton of a human.
    pub fn has_creature_model(&self) -> bool {
        self.strike.is_some() || self.body.as_ref().is_some_and(|body| body.bulk.is_some())
    }

    /// The action point (`use_points`) nearest `from` (metres), in the world.
    pub fn nearest_use_point(&self, from: [f32; 3]) -> Option<[f32; 3]> {
        self.action_points(from).into_iter().next()
    }

    /// The action points (`use_points`) in the world (metres), the nearest
    /// `from` first.
    pub fn action_points(&self, from: [f32; 3]) -> Vec<[f32; 3]> {
        let (sin, cos) = math::sin_cos_deg(self.yaw);
        let world = |p: &[f32; 3]| {
            [
                self.position[0] + p[0] * cos - p[1] * sin,
                self.position[1] + p[0] * sin + p[1] * cos,
                self.position[2] + p[2],
            ]
        };
        let far = |p: &[f32; 3]| {
            let (dx, dy, dz) = (p[0] - from[0], p[1] - from[1], p[2] - from[2]);
            dx * dx + dy * dy + dz * dz
        };
        let mut points: Vec<[f32; 3]> = self.use_points.iter().map(world).collect();
        points.sort_by(|a, b| far(a).total_cmp(&far(b)));
        points
    }

    /// How far across the floor (metres) a use from `from` reaches to get to
    /// this object.
    pub fn use_distance(&self, from: [f32; 3]) -> f32 {
        let to = |at: [f32; 3]| math::flat_distance(at, from);
        self.nearest_use_point(from)
            .map_or(f32::INFINITY, to)
            .fmin(to(self.position))
    }

    /// Its tag as its data writes it (a trigger's `GetTag`).
    #[inline]
    pub fn written_tag(&self) -> &str {
        written(&self.tag, &self.cased_tag)
    }

    /// An object made from `template` standing at `position` facing `yaw`.
    pub fn made_as(template: &ObjectData, position: [f32; 3], yaw: f32) -> ObjectData {
        ObjectData {
            position,
            yaw,
            ..template.clone()
        }
    }

    /// A creature of `template` the level has no facts for.
    pub fn unknown(template: &str, position: [f32; 3], yaw: f32) -> ObjectData {
        ObjectData {
            kind: ObjectKind::Creature,
            tag: String::new(),
            cased_tag: String::new(),
            placed_tag: String::new(),
            template: template.to_string(),
            position,
            yaw,
            link: None,
            geometry: Vec::new(),
            use_points: Vec::new(),
            transitions: Vec::new(),
            drawn: Default::default(),
            opens: Opens::Never,
            state: 0,
            ways: Ways::One,
            open_ms: 0,
            scripts: Vec::new(),
            conversation: String::new(),
            sheet: None,
            senses: None,
            classes: Vec::new(),
            gender: 0,
            subrace: 0,
            personal_space: 0.0,
            strike: None,
            challenge: 0.0,
            multiplier_set: 0,
            name: String::new(),
            inventory: Vec::new(),
            container: false,
            useable: false,
            store: None,
            lock: None,
            hit_points: None,
            toughness: Toughness::default(),
            faction: 0,
            body: None,
            map_note: None,
            trap: None,
            interruptable: true,
            not_reorienting: false,
            will_not_render: false,
            portrait: None,
            pitch_variation: 0.0,
            encounter: None,
            spared_locks: Vec::new(),
        }
    }

    /// A creature tagged `tag`, of `template`, at `position` with `sheet`.
    pub fn creature(tag: &str, template: &str, position: [f32; 3], sheet: Sheet) -> ObjectData {
        ObjectData {
            tag: tag.to_string(),
            sheet: Some(sheet),
            ..ObjectData::unknown(template, position, 0.0)
        }
    }

    /// The state this door opens to for an opener standing at `by` (metres).
    pub fn opening(&self, by: Option<[f32; 3]>) -> u8 {
        let front = match self.ways {
            Ways::One => return 1,
            Ways::FirstToFront => true,
            Ways::FirstToBack => false,
        };
        let Some([x, y, _]) = by else {
            return 1;
        };
        let (sin, cos) = math::sin_cos_deg(self.yaw);
        let ahead = (y - self.position[1]) * cos - (x - self.position[0]) * sin;
        if (ahead > 0.0) == front { 2 } else { 1 }
    }

    /// Where this door or trigger leads, if it names a module.
    #[inline]
    pub fn exit(&self) -> Option<&Link> {
        self.link.as_ref().filter(|link| !link.module.is_empty())
    }

    /// Whether this is a static door (`Opens::Never`).
    #[inline]
    pub fn is_static_door(&self) -> bool {
        self.kind == ObjectKind::Door && self.opens == Opens::Never
    }

    /// Whether a character at `body` (metres) is in this trigger.
    pub fn contains(&self, body: [f32; 3], nav: Option<&NavMesh>) -> bool {
        let [x, y, z] = body;
        let z = z + crate::motion::SOLE_Z * collision::UNIT;
        if !inside_outline(&self.geometry, [x - self.position[0], y - self.position[1]]) {
            return false;
        }
        let (low, high) = self
            .geometry
            .iter()
            .fold((f32::MAX, f32::MIN), |(low, high), p| {
                (low.fmin(p[2]), high.fmax(p[2]))
            });
        let (low, high) = (low + self.position[2], high + self.position[2]);
        let floors = nav.and_then(|nav| {
            let middle = [x, y, (low + high) / 2.0];
            let trigger = nav.height(middle, f32::MAX, f32::MAX)?;
            let standing = nav
                .height([x, y, z + STEP_M], f32::MAX, 0.0)
                .or_else(|| nav.height([x, y, z], f32::MAX, f32::MAX))?;
            Some((trigger, standing))
        });
        match floors {
            Some((trigger, standing)) => (trigger - standing).abs() <= STEP_M,
            None => z >= low - TRIGGER_REACH_M && z <= high + TRIGGER_REACH_M,
        }
    }
}

/// How far under and over a trigger's points one off the walkable floors may
/// stand and be in it (metres).
pub const TRIGGER_REACH_M: f32 = rules::world::triggers::REACH_M;

/// A step's height (metres).
const STEP_M: f32 = rules::world::triggers::STEP_M;

fn segments_cross(a: [f32; 3], b: [f32; 3], c: [f32; 3], d: [f32; 3]) -> bool {
    let cross = |o: [f32; 3], p: [f32; 3], q: [f32; 3]| {
        (p[0] - o[0]) * (q[1] - o[1]) - (p[1] - o[1]) * (q[0] - o[0])
    };
    let (d1, d2) = (cross(c, d, a), cross(c, d, b));
    let (d3, d4) = (cross(a, b, c), cross(a, b, d));
    ((d1 > 0.0 && d2 < 0.0) || (d1 < 0.0 && d2 > 0.0))
        && ((d3 > 0.0 && d4 < 0.0) || (d3 < 0.0 && d4 > 0.0))
}

fn inside_ring(outline: &[[f32; 3]], at: [f32; 2]) -> bool {
    let mut inside = false;
    for (k, a) in outline.iter().enumerate() {
        let b = outline[(k + 1) % outline.len()];
        if (a[1] > at[1]) != (b[1] > at[1])
            && at[0] < a[0] + (at[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0])
        {
            inside = !inside;
        }
    }
    inside
}

/// Whether `at` is inside `outline` seen from above (both relative to the
/// trigger's place).
pub fn inside_outline(outline: &[[f32; 3]], at: [f32; 2]) -> bool {
    if let [v0, v1, v2, v3] = *outline {
        let y = at[1];
        let above = v0[1] > y;
        if (v1[1] > y) == above && (v2[1] > y) == above && (v3[1] > y) == above {
            return false;
        }
        if segments_cross(v0, v1, v2, v3) {
            return inside_ring(&[v0, v2, v1, v3], at);
        }
        if segments_cross(v1, v2, v3, v0) {
            return inside_ring(&[v0, v1, v3, v2], at);
        }
        return inside_ring(outline, at);
    }
    let Some(first) = outline.first() else {
        return false;
    };
    let y = at[1];
    let above = first[1] > y;
    if outline[1..].iter().all(|v| (v[1] > y) == above) {
        return false;
    }
    inside_ring(outline, at)
}

/// How each standard faction regards each other one (`repute.2da`), 0 to 100.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Repute {
    pub rows: Vec<Vec<u8>>,
}

/// What scripts changed of how factions stand (`AdjustReputation`), by the cell of the
/// table, and which crews are enemies because one of them boards the ship of the other one.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Adjustments {
    changes: BTreeMap<(u8, u8), i16>,
    pub boardings: Vec<Boarding>,
    /// What characters have beside the factions of the game. Each area works it out for itself,
    /// and the campaign has none.
    pub allegiances: Option<Arc<Allegiances>>,
}

/// One crew boards the ship of another one. Everybody who was aboard one of the ships when
/// they were joined is an enemy of everybody who was aboard the other one then. It ends when
/// the ships part.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Boarding {
    /// The numbers of the two ships.
    pub ships: [u32; 2],
    /// The characters of each crew, by rising number.
    pub crews: [Vec<u32>; 2],
}

impl Boarding {
    /// Whether the characters `a` and `b` are in different crews.
    pub fn parts(&self, a: u32, b: u32) -> bool {
        let has = |nth: usize, who: u32| self.crews[nth].binary_search(&who).is_ok();
        has(0, a) && has(1, b) || has(1, a) && has(0, b)
    }
}

impl Adjustments {
    pub const fn new() -> Self {
        Self {
            changes: BTreeMap::new(),
            boardings: Vec::new(),
            allegiances: None,
        }
    }

    /// The same with other allegiances.
    pub fn with_allegiances(&self, allegiances: Option<Arc<Allegiances>>) -> Self {
        Self {
            allegiances,
            ..self.clone()
        }
    }

    /// Whether everybody stands as the table says.
    pub fn is_empty(&self) -> bool {
        self.changes.is_empty() && self.boardings.is_empty() && self.allegiances.is_none()
    }
}

impl Deref for Adjustments {
    type Target = BTreeMap<(u8, u8), i16>;

    fn deref(&self) -> &Self::Target {
        &self.changes
    }
}

impl DerefMut for Adjustments {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.changes
    }
}

impl FromIterator<((u8, u8), i16)> for Adjustments {
    fn from_iter<T: IntoIterator<Item = ((u8, u8), i16)>>(changes: T) -> Self {
        Self {
            changes: changes.into_iter().collect(),
            boardings: Vec::new(),
            allegiances: None,
        }
    }
}

/// No adjustments: the table as it is.
pub static UNADJUSTED: Adjustments = Adjustments::new();

/// The cell how `a` stands to `b` is kept in.
#[inline]
pub fn cell(a: u8, b: u8) -> (u8, u8) {
    if b == factions::PLAYER {
        (factions::PLAYER, a)
    } else {
        (a, b)
    }
}

/// `AdjustReputation` as K1's and TSL's executables apply it.
pub fn adjust(table: &Repute, adjusted: &mut Adjustments, target: u8, source: u8, by: i32) {
    use rules::world::factions::HIGHEST;
    let listed = |faction: u8| usize::from(faction) < table.rows.len();
    if source == factions::PLAYER || source == target || !listed(source) || !listed(target) {
        return;
    }
    let now = i32::from(table.with(adjusted).of(source, target));
    let to = (now + by).clamp(0, i32::from(HIGHEST));
    let key = cell(target, source);
    let change = to - i32::from(table.row(key.0, key.1));
    if change == 0 {
        adjusted.remove(&key);
    } else {
        adjusted.insert(key, change as i16);
    }
}

/// An adjustment kept before standings were held as they changed.
pub fn adjustment_cells(a: u8, b: u8, by: i16) -> impl Iterator<Item = ((u8, u8), i16)> {
    let (low, high) = (a.min(b), a.max(b));
    let one = cell(low, high);
    let other = cell(high, low);
    std::iter::once((one, by)).chain((other != one).then_some((other, by)))
}

impl Repute {
    /// A probe's table of `repute.2da`'s seven rows.
    pub fn at_war(war: [u8; 2]) -> Repute {
        let war = war.map(usize::from);
        Repute {
            rows: (0..7)
                .map(|a| {
                    (0..7)
                        .map(|b| match (a, b) {
                            _ if a == b => 100,
                            _ if war.contains(&a) && war.contains(&b) => 0,
                            _ => 50,
                        })
                        .collect()
                })
                .collect(),
        }
    }

    #[inline]
    fn row(&self, a: u8, b: u8) -> u8 {
        match self
            .rows
            .get(usize::from(a))
            .and_then(|row| row.get(usize::from(b)))
        {
            Some(value) => *value,
            None if a == b => rules::world::factions::UNLISTED_OWN,
            None => rules::world::factions::UNLISTED_OTHER,
        }
    }

    #[inline]
    pub fn with<'a>(&'a self, adjusted: &'a Adjustments) -> Standing<'a> {
        Standing {
            table: self,
            adjusted,
        }
    }

    #[inline]
    pub fn of(&self, a: u8, b: u8) -> u8 {
        self.with(&UNADJUSTED).of(a, b)
    }

    #[inline]
    pub fn hostile(&self, a: u8, b: u8) -> bool {
        self.with(&UNADJUSTED).hostile(a, b)
    }

    #[inline]
    pub fn friendly(&self, a: u8, b: u8) -> bool {
        self.with(&UNADJUSTED).friendly(a, b)
    }
}

/// How factions stand now: the module's table and what scripts changed.
#[derive(Debug, Clone, Copy)]
pub struct Standing<'a> {
    table: &'a Repute,
    adjusted: &'a Adjustments,
}

impl<'a> Standing<'a> {
    /// What scripts, boardings and mods changed.
    pub const fn adjusted(self) -> &'a Adjustments {
        self.adjusted
    }
}

impl Standing<'_> {
    #[inline]
    pub fn of(&self, a: u8, b: u8) -> u8 {
        let by = if self.adjusted.is_empty() {
            0
        } else {
            self.adjusted.get(&cell(a, b)).copied().unwrap_or(0)
        };
        let highest = i16::from(rules::world::factions::HIGHEST);
        (i16::from(self.table.row(a, b)) + by).clamp(0, highest) as u8
    }

    #[inline]
    pub fn hostile(&self, a: u8, b: u8) -> bool {
        self.of(a, b) <= rules::world::factions::HOSTILE_AT_MOST
    }

    #[inline]
    pub fn friendly(&self, a: u8, b: u8) -> bool {
        self.of(a, b) >= rules::world::factions::FRIENDLY_AT_LEAST
    }

    /// Whether the characters `a` and `b` are in the crews of two ships of which one is
    /// boarded by the other.
    #[inline]
    pub fn parts(&self, a: u32, b: u32) -> bool {
        (self.adjusted.boardings.iter()).any(|boarding| boarding.parts(a, b))
    }

    /// Whether a safe zone or the story keeps `a` and `b` from hurting each other.
    #[inline]
    pub fn protects(&self, a: u32, b: u32) -> bool {
        self.adjusted.protects(a, b)
    }

    /// Whether `a` and `b` are enemies, for a rule that compares only the factions of the game.
    /// `is_enemy` is what these say. It counts when neither of the two has more than a faction of
    /// the game.
    #[inline]
    pub fn are_enemies(&self, a: Side, b: Side, is_enemy: bool) -> bool {
        let relation = self.allied(a, b);
        !self.protects(a.id, b.id)
            && relation.map_or(is_enemy, |relation| relation == Relation::Hostile)
    }

    /// How `a` stands to `b` when one of them has more than a faction of the game.
    #[inline]
    fn allied(&self, a: Side, b: Side) -> Option<Relation> {
        let allegiances = self.adjusted.allegiances.as_ref()?;
        let (from, to) = (allegiances.row(a), allegiances.row(b));
        let (is_enemy, is_friend) = (|| self.hostile(from, to), || self.friendly(from, to));
        allegiances.relation((a, b), is_enemy, is_friend)
    }
}

/// A character as `relation` reads it: who it is, its faction as scripts left
/// it, and whether it is in the party.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Side {
    pub id: u32,
    pub faction: u8,
    pub party: bool,
}

/// How `a` stands to `b`, the one rule every system asks.
///
/// The first of these rules that applies decides. 1. The place and the story, which are the safe
/// zones and the characters that nobody can hurt. 2. The agreements, with boardings among them.
/// 3. The groups of players. 4. What one of the two did or is, such as wanted. 5. The factions.
/// 6. What the project says about players in different groups.
#[inline]
pub fn relation(standing: Option<Standing<'_>>, a: Side, b: Side) -> Relation {
    match unprotected(standing, a, b) {
        found @ (Relation::Itself | Relation::Party) => found,
        _ if standing.is_some_and(|standing| standing.protects(a.id, b.id)) => Relation::Protected,
        found => found,
    }
}

/// The rules of [`relation`] after the first one.
#[inline]
fn unprotected(standing: Option<Standing<'_>>, a: Side, b: Side) -> Relation {
    if a.id == b.id {
        Relation::Itself
    } else if standing.is_some_and(|standing| standing.parts(a.id, b.id)) {
        Relation::Hostile
    } else if let Some(relation) = standing.and_then(|standing| standing.allied(a, b)) {
        relation
    } else if a.party && b.party {
        Relation::Party
    } else if let Some(standing) = standing {
        let (from, to) = (party_faction(a), party_faction(b));
        let score = standing.of(from, to);
        if score <= rules::world::factions::HOSTILE_AT_MOST {
            Relation::Hostile
        } else if score >= rules::world::factions::FRIENDLY_AT_LEAST {
            Relation::Party
        } else {
            Relation::Outsider { aimed: false }
        }
    } else {
        Relation::Outsider { aimed: false }
    }
}

/// The faction `side` stands as in `relation`: the player's for a member of
/// the party, else its own.
#[inline]
pub fn party_faction(side: Side) -> u8 {
    if side.party {
        factions::PLAYER
    } else {
        side.faction
    }
}

/// What changes about an object of the area.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ObjectState {
    pub state: u8,
    pub volume: u8,
    pub pitch: u16,
    pub plays: u8,
    pub fade: u16,
    pub tenants: u64,
    pub lock: u8,
    pub damage: u16,
    pub trap: u8,
    pub hidden: bool,
    pub player_closed: bool,
    pub faction: Option<u8>,
    /// How many ms an opening door still blocks bodies and sight. It starts
    /// at the door's `open_ms` when it begins to open and counts down to 0
    /// (`blocking_opening`).
    pub opening_ms: u16,
}

/// `ObjectState::trap`'s bits.
pub mod trap {
    /// Disabled (`SetTrapDisabled`): it springs no more and is not drawn.
    pub const DISABLED: u8 = 1;
    /// The party sees it: the party detected or laid it, it is flagged, or
    /// its faction is the party's or friendly to the party. It is drawn for
    /// the players, and theirs to recover, and to disarm when it also
    /// carries `HOSTILE`.
    pub const PARTY_SEES: u8 = 2;
    /// The party sees the trap, and the trap is hostile to the party
    /// (`sim::traps::hostile`). The sim judges this by the trap's real
    /// faction. A mine that a character laid or a script made has the
    /// faction of its maker, which its template does not hold. The party
    /// may disarm only a trap with this bit.
    pub const HOSTILE: u8 = 4;
    /// Every bit there is.
    pub const ALL: u8 = DISABLED | PARTY_SEES | HOSTILE;
}

/// `ObjectState::lock`'s values.
pub mod lock {
    pub const PLACED: u8 = 0;
    pub const LOCKED: u8 = 1;
    pub const UNLOCKED: u8 = 2;
}

/// A waypoint's map note as placed, or shown or hidden by a script.
pub mod pin {
    pub const AS_PLACED: u8 = 0;
    pub const ON: u8 = 1;
    pub const OFF: u8 = 2;
}

/// A placeable's look (`ObjectState::state`).
pub mod look {
    pub const DEFAULT: u8 = 0;
    pub const OPEN: u8 = 1;
    pub const CLOSED: u8 = 2;
    pub const DEAD: u8 = 3;
    pub const ON: u8 = 4;
    pub const OFF: u8 = 5;
    pub const ANIMLOOP: u8 = 16;
    const ACTIVATE: u16 = 200;
    const ANIMLOOPS: u16 = 10;

    pub const TRANSITIONS: [(u16, &str); 4] = [
        (ACTIVATE, "off2on"),
        (ACTIVATE + 1, "on2off"),
        (ACTIVATE + 2, "close2open"),
        (ACTIVATE + 3, "open2close"),
    ];

    pub fn of_animation(animation: u16) -> Option<u8> {
        match animation.checked_sub(ACTIVATE)? {
            0 => Some(ON),
            1 => Some(OFF),
            2 => Some(OPEN),
            3 => Some(CLOSED),
            n if n < 4 + ANIMLOOPS => Some(ANIMLOOP + (n - 4) as u8),
            _ => None,
        }
    }

    pub fn clip_name(state: u8) -> String {
        match state {
            OPEN => "open".into(),
            CLOSED => "close".into(),
            DEAD => "dead".into(),
            ON => "on".into(),
            OFF => "off".into(),
            n if n >= ANIMLOOP => format!("animloop{:02}", n - ANIMLOOP + 1),
            _ => "default".into(),
        }
    }

    pub fn placed(state: u32) -> u8 {
        u8::try_from(state)
            .ok()
            .filter(|state| *state <= OFF)
            .unwrap_or(DEFAULT)
    }

    /// The clip a placeable plays from look `from` on its way to `to`, as the
    /// executable picks it: to open always `close2open`, to closed only from
    /// open, back to its default the way it came, none to a loop.
    pub fn way(from: u8, to: u8) -> Option<&'static str> {
        match (from, to) {
            (_, ON) => Some("off2on"),
            (_, OFF) => Some("on2off"),
            (_, OPEN) => Some("close2open"),
            (OPEN, CLOSED) => Some("open2close"),
            (_, DEAD) => Some("die"),
            (OPEN, DEFAULT) => Some("open2close"),
            (ON, DEFAULT) => Some("on2off"),
            (OFF, DEFAULT) => Some("off2on"),
            _ => None,
        }
    }

    /// Every clip a placeable's looks play: each look's loop, the ways between
    /// them, and a blow's `damage`.
    pub fn clips() -> impl Iterator<Item = String> {
        let looks: Vec<u8> = [DEFAULT, OPEN, CLOSED, DEAD, ON, OFF]
            .into_iter()
            .chain((0..10).map(|n| ANIMLOOP + n))
            .collect();
        let ways: std::collections::BTreeSet<&str> = (looks.iter())
            .flat_map(|&from| looks.iter().filter_map(move |&to| way(from, to)))
            .chain(["damage"])
            .collect();
        (looks.into_iter().map(clip_name)).chain(ways.into_iter().map(String::from))
    }
}

/// Sound object state values (`ObjectState::state`).
pub mod sound {
    pub const AS_PLACED: u8 = 0;
    pub const PLAYING: u8 = 1;
    pub const STOPPED: u8 = 2;
}

impl ObjectState {
    pub const GONE: ObjectState = ObjectState {
        state: collision::GONE,
        volume: 0,
        pitch: 0,
        plays: 0,
        fade: 0,
        tenants: 0,
        lock: 0,
        damage: 0,
        trap: 0,
        hidden: false,
        player_closed: false,
        faction: None,
        opening_ms: 0,
    };

    #[inline]
    fn start_opening(&mut self, open_ms: u16) {
        self.opening_ms = open_ms;
    }

    /// Whether an opening door still blocks bodies and sight as if it were
    /// closed. It does until its `open_ms` (`ObjectData::open_ms`) have
    /// passed since it began to open, which is when the games put in its
    /// open walkmesh. A door whose `open_ms` is 0 never blocks this way.
    #[inline]
    pub fn blocking_opening(&self, open_ms: u16) -> bool {
        self.state != 0 && self.opening_ms != 0 && open_ms != 0
    }

    pub fn open_by_other(&mut self, state: u8, open_ms: u16) {
        if self.state == 0 && state != 0 {
            self.start_opening(open_ms);
        }
        self.state = state;
        self.player_closed = false;
    }

    pub fn close_by_player(&mut self) {
        self.state = 0;
        self.opening_ms = 0;
        self.player_closed = true;
    }

    pub fn reopen_by_player(&mut self, state: u8, open_ms: u16) -> bool {
        if self.state == 0 && state != 0 {
            self.start_opening(open_ms);
        }
        self.state = state;
        std::mem::take(&mut self.player_closed)
    }

    #[inline]
    pub fn locked(&self, placed: Opens) -> bool {
        match self.lock {
            lock::LOCKED => true,
            lock::UNLOCKED => false,
            _ => placed == Opens::Locked,
        }
    }

    #[inline]
    pub fn opens(&self, placed: Opens) -> bool {
        placed != Opens::Never && !self.locked(placed)
    }

    #[inline]
    pub fn hit_points(&self, facts: &ObjectData) -> Option<(i32, i32)> {
        facts
            .hit_points
            .map(|(now, most)| (now - i32::from(self.damage), most))
    }

    #[inline]
    pub fn broken(&self, facts: &ObjectData) -> bool {
        self.damage > 0 && self.hit_points(facts).is_some_and(|(now, _)| now <= 0)
    }

    pub fn map_note<'f>(&self, facts: &'f ObjectData) -> Option<&'f MapNote> {
        let note = facts.map_note.as_ref()?;
        match self.state {
            pin::ON => Some(note),
            pin::OFF => None,
            _ => note.enabled.then_some(note),
        }
    }

    #[inline]
    pub fn bashable(&self, facts: &ObjectData) -> bool {
        bashable(facts, self.locked(facts.opens), self.hit_points(facts))
    }
}

/// An object of the area: its number among its instances, what changes about
/// it, and its facts at hand.
#[derive(Component, Clone)]
pub struct Object {
    pub kind: ObjectKind,
    pub index: u32,
    pub state: ObjectState,
    pub facts: Option<Arc<ObjectData>>,
}
