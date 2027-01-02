//! What a module gives the sim: its area's placements (the GIT's
//! instances), in the module's order, the templates they are made from, and
//! where it is entered. A placement is its own facts (a door, a placeable,
//! a trigger: the GIT describes each whole), or a creature made as its
//! template is, standing where the GIT puts it (`Placement`); the area's
//! instances begin with them (`crate::instance`).
//!
//! Like the collision, this is static data, not in snapshots: every
//! machine builds the same from its own install, and the install
//! announcement (`Announcement`) names the digests that must match. A
//! snapshot's objects refer to it by number and carry only what changes
//! (a door's state, who stands in a trigger).

use crate::math::DetFloat as _;
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::Arc;

use crate::combat::sheet::SheetSimExt as _;
use crate::spawner::EncounterSimExt as _;
use crate::wire::{DecodeError, Writer};

pub use sim_core::campaign::Owner;
pub use sim_world::Bulk;
pub use sim_world::factions::Question;
pub use sim_world::object::{
    Adjustments, Boarding, Body, Link, Lock, MapNote, ObjectData, ObjectKind, Opens, Repute,
    Senses, Side, Standing, Strike, TRIGGER_REACH_M, Toughness, UNADJUSTED, Ways, adjust,
    adjustment_cells, bashable, cased, cell, inside_outline, party_faction, relation, written,
};

pub(crate) trait LockSimExt {
    fn digest_into(&self, out: &mut Writer);
}

impl LockSimExt for Lock {
    fn digest_into(&self, out: &mut Writer) {
        out.u8(u8::from(self.lockable));
        out.u8(self.open_dc);
        out.u8(self.close_dc);
        out.string(&self.key);
        out.u8(u8::from(self.key_required));
        out.u8(u8::from(self.auto_remove_key));
        // Written only when the lock has one, so a KOTOR 1 level's digest
        // stays what it was.
        if let Some((class, modifier)) = self.rated {
            out.u8(class);
            out.u8(modifier.to_le_bytes()[0]);
        }
    }
}

pub(crate) trait StrikeWire {
    fn encode(&self, out: &mut Writer);
    fn decode(input: &mut crate::wire::Reader) -> Result<Strike, DecodeError>;
}

impl StrikeWire for Strike {
    fn encode(&self, out: &mut Writer) {
        use crate::combat::{Weapon, sheet::encode_weapon};
        crate::wire::write_fixed(out, self.weapon.as_ref(), &Weapon::UNARMED, encode_weapon);
        out.f32(self.hit_distance);
        out.u16(self.hit_ms);
    }

    fn decode(input: &mut crate::wire::Reader) -> Result<Strike, DecodeError> {
        use crate::combat::{Weapon, sheet::decode_weapon};
        Ok(Strike {
            weapon: crate::wire::read_fixed(input, &Weapon::UNARMED, decode_weapon, "strike flag")?,
            hit_distance: input.f32()?,
            hit_ms: input.u16()?,
        })
    }
}

pub(crate) trait ObjectDataSimExt {
    fn digest_into(&self, out: &mut Writer);
}

impl ObjectDataSimExt for ObjectData {
    fn digest_into(&self, out: &mut Writer) {
        out.u8(self.kind.index());
        out.string(&self.tag);
        out.string(&self.template);
        for value in self.position {
            out.f32(value);
        }
        out.f32(self.yaw);
        match &self.link {
            Some(link) => {
                out.u8(1);
                out.string(&link.module);
                out.string(&link.tag);
                out.u32(link.destination.unwrap_or(u32::MAX));
            }
            None => out.u8(0),
        }
        out.u32(self.geometry.len() as u32);
        for point in &self.geometry {
            for value in point {
                out.f32(*value);
            }
        }
        // Only a placeable or door with action points names them, so the
        // rest keep their digests.
        if !self.use_points.is_empty() {
            out.string("use points");
            out.u32(self.use_points.len() as u32);
            for value in self.use_points.iter().flatten() {
                out.f32(*value);
            }
        }
        out.u8(match self.opens {
            Opens::Yes => 0,
            Opens::Locked => 1,
            Opens::Never => 2,
        });
        out.u8(self.state);
        out.u32(self.scripts.len() as u32);
        for (hook, script) in &self.scripts {
            out.string(hook);
            out.string(script);
        }
        match &self.sheet {
            Some(sheet) => {
                out.u8(1);
                sheet.encode(out);
            }
            None => out.u8(0),
        }
        match &self.senses {
            Some(senses) => {
                out.u8(1);
                out.f32(senses.sight);
                out.f32(senses.hearing);
            }
            None => out.u8(0),
        }
        out.u32(self.classes.len() as u32);
        for (class, levels) in &self.classes {
            out.u8(*class);
            out.u8(*levels);
        }
        out.u8(self.gender);
        out.u8(self.subrace);
        out.string(&self.conversation);
        if !self.cased_tag.is_empty() {
            out.string("cased");
            out.string(&self.cased_tag);
        }
        if !self.placed_tag.is_empty() {
            out.string("placed");
            out.string(&self.placed_tag);
        }
        // Only an object with a name, a personal space, a strike, items or
        // terms lists them, so a module without keeps its digest.
        if !self.name.is_empty() {
            out.string("name");
            out.string(&self.name);
        }
        if self.personal_space != 0.0 {
            out.string("space");
            out.f32(self.personal_space);
        }
        if let Some(strike) = &self.strike {
            out.string("strike");
            strike.encode(out);
        }
        if self.challenge != 0.0 {
            out.string("challenge");
            out.f32(self.challenge);
        }
        if self.multiplier_set != 0 {
            out.string("balance");
            out.u8(self.multiplier_set);
        }
        if !self.inventory.is_empty() {
            out.string("items");
            out.u32(self.inventory.len() as u32);
            for held in &self.inventory {
                out.string(&held.template);
                out.u16(held.stack);
                out.u8(held.slot.unwrap_or(u8::MAX));
                out.u8(held.flags());
            }
        }
        if self.container {
            out.string("container");
        }
        if self.useable {
            out.string("useable");
        }
        if let Some(terms) = &self.store {
            out.string("store");
            terms.encode(out);
        }
        if let Some(lock) = &self.lock {
            out.string("lock");
            lock.digest_into(out);
        }
        if self.ways != Ways::One {
            out.string("ways");
            out.u8(u8::from(self.ways == Ways::FirstToFront));
        }
        if self.faction != 0 {
            out.string("faction");
            out.u8(self.faction);
        }
        if self.toughness != Toughness::default() {
            let Toughness {
                hardness,
                plot,
                min_one_hp,
                not_blastable,
                hostile,
            } = self.toughness;
            out.string("toughness");
            out.u8(hardness);
            out.u8(u8::from(plot));
            out.u8(u8::from(min_one_hp));
            if not_blastable {
                out.string("not blastable");
            }
            if hostile {
                out.string("hostile");
            }
        }
        if let Some(body) = &self.body {
            out.string("body");
            body.encode(out);
            if let Some(bulk) = &body.bulk {
                out.string("bulk");
                bulk.encode(out);
            }
        }
        if let Some(note) = &self.map_note {
            out.string("map note");
            out.string(&note.text);
            out.u8(u8::from(note.enabled));
        }
        if let Some(trap) = &self.trap {
            out.string("trap");
            out.u8(trap.row);
            out.u8(u8::from(trap.detectable)
                | u8::from(trap.disarmable) << 1
                | u8::from(trap.flagged) << 2
                | u8::from(trap.one_shot) << 3
                | u8::from(trap.auto_remove_key) << 4);
            out.u8(trap.detect_dc);
            out.u8(trap.disarm_dc);
            out.string(&trap.key);
        }
        if !self.interruptable {
            out.string("uninterruptable");
        }
        if self.not_reorienting {
            out.string("not reorienting");
        }
        if self.will_not_render {
            out.string("will not render");
        }
        if self.pitch_variation != 0.0 {
            out.string("pitch variation");
            out.f32(self.pitch_variation);
        }
        if let Some(encounter) = &self.encounter {
            out.string("encounter");
            encounter.digest_into(out);
        }
        if !self.spared_locks.is_empty() {
            out.string("spared locks");
            out.u32(self.spared_locks.len() as u32);
            for script in &self.spared_locks {
                out.string(script);
            }
        }
        if !self.transitions.is_empty() {
            out.string("transitions");
            out.u32(self.transitions.len() as u32);
            for (animation, ms) in &self.transitions {
                out.u16(*animation);
                out.u32(*ms);
            }
        }
        if !self.drawn.is_empty() {
            out.string("drawn");
            out.u32(self.drawn.len() as u32);
            self.drawn.iter().for_each(|drawn| drawn.encode(out));
        }
        if self.open_ms != 0 {
            out.string("open ms");
            out.u16(self.open_ms);
        }
    }
}

/// A place to stand: soles (metres) and facing (degrees from +X).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spot {
    pub position: [f32; 3],
    pub yaw: f32,
}

/// One object a module places (a GIT instance). Most are their own facts
/// (every door, placeable and trigger), so they are kept unboxed.
#[derive(Debug, Clone, PartialEq)]
#[allow(clippy::large_enum_variant)]
pub enum Placement {
    /// Its facts, all its own: what the GIT describes whole (a door, a
    /// placeable, a trigger, ...), and a creature that is not its template
    /// as it is (its GIT entry or an encounter changed it).
    Own(ObjectData),
    /// A creature made as its template is (`ModuleData::templates`), where
    /// the GIT puts it, facing its way.
    Template {
        template: String,
        position: [f32; 3],
        yaw: f32,
    },
}

/// A global's kind, as `globalcat.2da`'s `type` names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Global {
    Number,
    Boolean,
    String,
    Location,
}

impl Global {
    /// `globalcat.2da`'s `type` (any case).
    pub fn named(name: &str) -> Option<Global> {
        match name.to_ascii_lowercase().as_str() {
            "number" => Some(Global::Number),
            "boolean" => Some(Global::Boolean),
            "string" => Some(Global::String),
            "location" => Some(Global::Location),
            _ => None,
        }
    }
}

/// A module's entry area as the sim runs it.
#[derive(Debug, Clone, PartialEq)]
pub struct ModuleData {
    /// `k1` or `tsl`.
    pub game: String,
    /// Lowercase resref (TSL's `GetModuleName`, `GetModuleFileName`).
    pub name: String,
    /// The IFO's `Mod_Name` as the game shows it (K1's `GetModuleName`
    /// and the module's `GetName`: K1's own text, TSL's talk-table line,
    /// e.g. `001EBO`); empty when unknown.
    pub title: String,
    pub area: String,
    /// The area's `Name` as the game shows it (`GetName` of the area).
    pub area_title: String,
    /// The area's `Tag` (its ARE's), lowercased as both games load it: what
    /// `GetTag` of the area gives (`manm28ab`, which Manaan's sonic emitter
    /// asks for).
    pub area_tag: String,
    /// The IFO's entry (`Mod_Entry_*`).
    pub entry: Spot,
    /// In the GIT's order, by kind as `ObjectKind::ALL` lists them (an
    /// encounter's additions after); a placement's number is also its
    /// entity in the level's collision and its instance's number.
    pub placements: Vec<Placement>,
    /// The creature templates placements are made from, by lowercase
    /// resref: the script library's, shared (from the import step's store
    /// when there is one).
    pub templates: BTreeMap<String, Arc<ObjectData>>,
    /// How factions stand to each other (`repute.2da`).
    pub repute: Repute,
    /// What each Force power costs, by `spells.2da` row (`forcepoints`,
    /// whole FP); a row past the end cannot be cast.
    pub force_costs: Vec<u16>,
    /// What each Force power asks of the items worn, by `spells.2da` row:
    /// its `forbiditemmask` and `requireitemmask` (`force::items_bar`); a
    /// row past the end asks nothing.
    pub force_items: Vec<(u8, u8)>,
    /// The globals the game declares (`globalcat.2da`), by lowercase name:
    /// scripts keep only these, each of its kind, as KOTOR's catalogue
    /// does (a global it lacks never sets: Dantooine's `Dan_Deesra_Hunt`).
    /// Empty where there is no catalogue (a test's level): any keeps.
    pub globals: BTreeMap<String, Global>,
    /// The module's event scripts (IFO `Mod_On…`) and its entry area's
    /// (ARE `OnEnter`, ...): hook, script resref.
    pub module_scripts: Vec<(String, String)>,
    pub area_scripts: Vec<(String, String)>,
    /// The IFO's `Mod_MinPerHour`: real minutes to a game hour (the
    /// clock's, `GetTimeHour`); 0 where it does not say (2, KOTOR's).
    pub minutes_per_hour: u8,
    /// The players its encounters were planned for (`session::encounters`,
    /// I30 P21): the host and each guest driving a body when it was
    /// planned. 1 unless planned for more.
    pub players: u8,
    /// How the area's picture shows it and the grid its exploring is kept
    /// in (`fog`), where its ARE has a map.
    pub map: Option<crate::fog::Chart>,
    /// `traps.2da` by row: what each trap is (`crate::traps::TrapRow`).
    pub traps: Vec<crate::traps::TrapRow>,
    /// `bodybag.2da` by row: what the dead's remains are
    /// (`world::remains::BagRow`).
    pub bags: Vec<crate::world::remains::BagRow>,
    /// The area's stealth facts (its ARE).
    pub area_stealth: AreaStealth,
    /// The `ranges.2da` rows the rules read by their label.
    pub ranges: Ranges,
    /// The 2DAs encounters read (`crate::spawner::Tables`).
    pub encounter_tables: crate::spawner::Tables,
    /// The ARE's `DisableTransit`: the map page's return button refused
    /// here until a script says otherwise (`SetDisableTransit`).
    pub disable_transit: bool,
    /// The ARE's `Unescapable`: the area is unescapable from its first
    /// visit on, until a script says otherwise (`SetAreaUnescapable`,
    /// `script::State::unescapable`), as both executables read the flag
    /// with the area.
    pub unescapable: bool,
    /// The Force facts (`ForceRules`): the powers' sides and TSL's Forms,
    /// the alignment's cost table, and TSL's rooms' Force ratings. K1 has
    /// the sides and the cost table but no Forms and no ratings.
    pub force: ForceRules,
}

/// TSL's Force facts its executable reads beyond a power's cost
/// (`context/artifacts/i35/combat-force.md` 2.2, 3): each `spells.2da`
/// row's side (`goodevil`) and `formmask`, `forceadjust.2da`'s cost
/// multipliers by alignment tenth (good, evil), and the area's rooms with
/// their Force ratings (`ForceRoom`). K1 loads the sides and
/// `forceadjust.2da` as well, so a K1 party member's alignment changes
/// what a power costs (QUIRKS.md Q-0742). Whether K1's executable adjusts
/// costs by the table is not mapped.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ForceRules {
    pub sides: Vec<crate::combat::sheet::Side>,
    pub masks: Vec<u8>,
    pub adjust: Vec<[f32; 2]>,
    pub rooms: Vec<ForceRoom>,
}

/// A room of the area as TSL's `GetRoomForceRating` finds it: its ARE
/// `ForceRating` and its walkmesh's walkable faces seen from above (x, y,
/// metres), and the box round them (least x, least y, most x, most y). A
/// place is in the first room, in the area's order, with a face under or
/// over it (the executable's vertical segment of ±1000 m).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ForceRoom {
    pub rating: i32,
    pub faces: Vec<[[f32; 2]; 3]>,
    bounds: [f32; 4],
}

impl ForceRoom {
    pub fn new(rating: i32, faces: Vec<[[f32; 2]; 3]>) -> ForceRoom {
        let bounds = faces.iter().flatten().fold(
            [f32::MAX, f32::MAX, f32::MIN, f32::MIN],
            |[x0, y0, x1, y1], [x, y]| [x0.fmin(*x), y0.fmin(*y), x1.fmax(*x), y1.fmax(*y)],
        );
        ForceRoom {
            rating,
            faces,
            bounds,
        }
    }

    /// Whether `at` (x, y) lies over one of its faces.
    fn holds(&self, [x, y]: [f32; 2]) -> bool {
        let [x0, y0, x1, y1] = self.bounds;
        (x0..=x1).contains(&x)
            && (y0..=y1).contains(&y)
            && self.faces.iter().any(|face| inside(face, [x, y]))
    }
}

impl ForceRules {
    /// The Force rating where `at` stands (metres): its room's, 0 outside
    /// every room.
    pub fn rating(&self, at: [f32; 3]) -> i32 {
        self.rooms
            .iter()
            .find(|room| room.holds([at[0], at[1]]))
            .map_or(0, |room| room.rating)
    }

    /// What power `row` of base cost `base` (whole FP) costs `caster`
    /// (`GetSpellForcePointCost`, `CSWSpell::GetAdjustedForcePoints`): for a
    /// party member, × `forceadjust.2da`'s multiplier for the power's side
    /// at its alignment's tenth, a multiplier above 1 eased
    /// `force_costs::CHARISMA_EASE` a point of its Charisma modifier down to
    /// 1; the room's Force rating (`rating`) over
    /// `force_costs::RATING_DIVISOR` off for the light (alignment
    /// `force_costs::LIGHT_AT_LEAST` or more), on for the dark (under
    /// `force_costs::DARK_UNDER`); at least 1; then Force Potency's or
    /// Mastery's (`forms::cost`). A power of no cost costs nothing.
    pub fn cost(
        &self,
        row: u16,
        base: u16,
        caster: &crate::combat::Sheet,
        party: bool,
        rating: i32,
    ) -> i32 {
        self.cost_with_rules(row, base, caster, party, rating, &rules::DEFAULTS)
    }

    /// [`ForceRules::cost`] reading a live [`rules::RuleBook`].
    pub fn cost_with_rules(
        &self,
        row: u16,
        base: u16,
        caster: &crate::combat::Sheet,
        party: bool,
        rating: i32,
        book: &rules::RuleBook,
    ) -> i32 {
        use crate::combat::sheet::{Ability, Side, flags};
        let force_costs = &book.world.force_costs;
        let mut cost = i32::from(base);
        if cost == 0 {
            return 0;
        }
        let tsl = caster.flags & flags::TSL != 0;
        if party {
            let tenth = usize::from(caster.good_evil / 10);
            let column = match self.sides.get(usize::from(row)) {
                Some(Side::Light) => Some(0),
                Some(Side::Dark) => Some(1),
                _ => None,
            };
            let mut factor = column
                .and_then(|column| Some(self.adjust.get(tenth)?[column]))
                .unwrap_or(1.0);
            let charisma = caster.modifier(Ability::Charisma);
            let ease = if tsl {
                force_costs.charisma_ease
            } else {
                force_costs.charisma_ease_k1
            };
            if factor > 1.0 && charisma > 0 && ease > 0.0 {
                factor = (factor + charisma as f32 * -ease).fmax(1.0);
            }
            cost = (cost as f32 * factor) as i32;
        }
        if !tsl {
            return cost.max(force_costs.least_k1);
        }
        match caster.good_evil {
            good if good >= force_costs.light_at_least => {
                cost -= rating / force_costs.rating_divisor
            }
            evil if evil < force_costs.dark_under => cost += rating / force_costs.rating_divisor,
            _ => {}
        }
        crate::combat::forms::cost_with_rules(caster, cost.max(1), book)
    }
}

/// Whether `point` lies in `face` seen from above (its edge counts).
fn inside(face: &[[f32; 2]; 3], point: [f32; 2]) -> bool {
    let side = |a: [f32; 2], b: [f32; 2]| {
        (b[0] - a[0]) * (point[1] - a[1]) - (b[1] - a[1]) * (point[0] - a[0])
    };
    let [a, b, c] = *face;
    let (d1, d2, d3) = (side(a, b), side(b, c), side(c, a));
    let negative = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
    let positive = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
    !(negative && positive)
}

/// The rows of `ranges.2da` rules read by their label, `primaryrange`
/// (metres); K1's values where a level has no table (a test's).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ranges {
    /// `PartyCombat`: how far a fight reaches the party (what keeps it in
    /// combat, `world::party`) and a creature in combat sees (`stealth`).
    pub party_combat_m: f32,
    /// `TrapRadius`: a trap's circle (`crate::traps`).
    pub trap_radius_m: f32,
    /// `PercepRngPlayer`: how far a player's own character sees and hears
    /// (`world::scripts::perceiving`). A character from a template sees as
    /// far as its template's `PerceptionRange` row says instead.
    pub player: Senses,
}

impl Ranges {
    /// K1's `ranges.2da`.
    pub const K1: Ranges = Ranges {
        party_combat_m: rules::world::ranges::PARTY_COMBAT_M,
        trap_radius_m: rules::world::ranges::TRAP_RADIUS_M,
        player: Senses {
            sight: rules::world::ranges::PLAYER_SIGHT_M,
            hearing: rules::world::ranges::PLAYER_HEARING_M,
        },
    };
}

impl Default for Ranges {
    fn default() -> Ranges {
        Ranges::K1
    }
}

/// An area's stealth facts (its ARE): `ModListenCheck`, added to every
/// listen check, and its stealth XP (`StealthXPMax`, `StealthXPCurrent`,
/// `StealthXPLoss`, `StealthXPEnabled`) as the area starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AreaStealth {
    pub mod_listen: i8,
    pub xp_max: i32,
    pub xp_current: i32,
    pub xp_loss: i32,
    pub xp_enabled: bool,
}

impl ModuleData {
    /// What the scripts of open space read instead of a module. It has the
    /// tables of this one, but none of its things, places and scripts.
    pub(crate) fn of_space(&self) -> ModuleData {
        ModuleData {
            name: "space".to_string(),
            title: String::new(),
            area: "space".to_string(),
            area_title: String::new(),
            area_tag: "space".to_string(),
            entry: Spot {
                position: [0.0; 3],
                yaw: 0.0,
            },
            placements: Vec::new(),
            module_scripts: Vec::new(),
            area_scripts: Vec::new(),
            map: None,
            area_stealth: AreaStealth::default(),
            disable_transit: false,
            unescapable: false,
            force: ForceRules {
                rooms: Vec::new(),
                ..self.force.clone()
            },
            ..self.clone()
        }
    }

    /// What power `row` costs `caster` (whole FP) where it stands at `at`
    /// (metres): its row's cost, as TSL's rules adjust it (`ForceRules::cost`,
    /// a party member's by alignment, every caster's by the room); `None`
    /// for a row past the table, which cannot be cast. A row of the heal
    /// shape (`shapes`) costs `rules::force::heal::COST_TIMES` its row's
    /// cost.
    pub fn power_cost(
        &self,
        row: u16,
        caster: &crate::combat::Sheet,
        party: bool,
        at: [f32; 3],
        shapes: &crate::combat::force::Shapes,
    ) -> Option<i32> {
        self.power_cost_with_rules(row, caster, party, at, shapes, &rules::DEFAULTS)
    }

    /// [`ModuleData::power_cost`] reading a live [`rules::RuleBook`].
    pub fn power_cost_with_rules(
        &self,
        row: u16,
        caster: &crate::combat::Sheet,
        party: bool,
        at: [f32; 3],
        shapes: &crate::combat::force::Shapes,
        book: &rules::RuleBook,
    ) -> Option<i32> {
        let mut base = *self.force_costs.get(usize::from(row))?;
        if matches!(
            shapes.of_row(row),
            Some((crate::combat::force::Power::Heal, _))
        ) {
            base = (f32::from(base) * book.force.heal.cost_times).round() as u16;
        }
        Some(if self.force.adjust.is_empty() {
            i32::from(base)
        } else {
            let rating = self.force.rating(at);
            self.force
                .cost_with_rules(row, base, caster, party, rating, book)
        })
    }

    /// Whether the items `worn` (`Gear::force_items`) bar power `row`
    /// (`force::items_bar`, its row's masks).
    pub fn power_barred(&self, row: u16, worn: u8) -> bool {
        self.force_items
            .get(usize::from(row))
            .is_some_and(|&masks| crate::combat::force::items_bar(masks, worn))
    }

    /// Placement `index`'s facts: its own, or its template's where it
    /// stands (a creature whose template the module lacks stands as one
    /// without facts of its own: a commoner, no hooks).
    pub fn object(&self, index: usize) -> Option<Cow<'_, ObjectData>> {
        Some(match self.placements.get(index)? {
            Placement::Own(facts) => Cow::Borrowed(facts),
            Placement::Template {
                template,
                position,
                yaw,
            } => Cow::Owned(match self.templates.get(template) {
                Some(facts) => ObjectData::made_as(facts, *position, *yaw),
                None => ObjectData::unknown(template, *position, *yaw),
            }),
        })
    }

    /// Every placement's facts, in order.
    pub fn objects(&self) -> impl Iterator<Item = Cow<'_, ObjectData>> {
        (0..self.placements.len()).filter_map(|index| self.object(index))
    }

    /// Placement `index`'s facts to change (an encounter's, a probe's): one
    /// made as its template is becomes its own first.
    pub fn object_mut(&mut self, index: usize) -> Option<&mut ObjectData> {
        if let Placement::Template { .. } = self.placements.get(index)? {
            let own = self.object(index)?.into_owned();
            self.placements[index] = Placement::Own(own);
        }
        match &mut self.placements[index] {
            Placement::Own(facts) => Some(facts),
            Placement::Template { .. } => None,
        }
    }

    /// `change` on each placement `which` picks, with its number (one made
    /// as its template is becomes its own: only those changed do); how many.
    pub fn change_each(
        &mut self,
        which: impl Fn(&ObjectData) -> bool,
        mut change: impl FnMut(usize, &mut ObjectData),
    ) -> usize {
        let picked: Vec<usize> = (0..self.placements.len())
            .filter(|&index| self.object(index).is_some_and(|object| which(&object)))
            .collect();
        for &index in &picked {
            if let Some(object) = self.object_mut(index) {
                change(index, object);
            }
        }
        picked.len()
    }

    /// The module's or the area's script for `hook` (`Mod_OnModLoad`,
    /// `OnEnter`), if it names one.
    pub fn hook(&self, hook: &str) -> Option<&str> {
        self.module_scripts
            .iter()
            .chain(&self.area_scripts)
            .find(|(label, _)| label == hook)
            .map(|(_, script)| script.as_str())
    }
}

impl ModuleData {
    /// Where arriving by `tag` puts a player: the first door or waypoint
    /// with that tag (xoreos's rule; reone takes the first object of any
    /// kind), else the module's entry. The spot is where the object
    /// stands; the install drops the player to the floor there.
    pub fn entry_for(&self, tag: Option<&str>) -> (Spot, Option<u32>) {
        let found = tag.filter(|tag| !tag.is_empty()).and_then(|tag| {
            self.objects().enumerate().find(|(_, object)| {
                matches!(object.kind, ObjectKind::Door | ObjectKind::Waypoint)
                    && object.tag.eq_ignore_ascii_case(tag)
            })
        });
        match found {
            Some((index, object)) => (
                Spot {
                    position: object.position,
                    yaw: object.yaw,
                },
                Some(index as u32),
            ),
            None => (self.entry, None),
        }
    }

    /// The objects of `kind`, counted.
    pub fn count(&self, kind: ObjectKind) -> usize {
        self.objects().filter(|o| o.kind == kind).count()
    }

    /// BLAKE3 of every fact above in one fixed encoding: two machines with
    /// the same digest run the same module.
    pub fn digest(&self) -> [u8; 32] {
        let mut out = Writer::default();
        out.bytes(b"KJKM");
        // 9: a creature made as its template is names it (its facts once,
        // with the templates).
        out.u32(9);
        out.string(&self.game);
        out.string(&self.name);
        out.string(&self.area);
        spot(&mut out, &self.entry);
        // Only a module with titles names them, so one without keeps its
        // digest.
        if !self.title.is_empty() || !self.area_title.is_empty() {
            out.string("title");
            out.string(&self.title);
            out.string(&self.area_title);
        }
        // Only a module whose area has a tag names it, so one without keeps
        // its digest.
        if !self.area_tag.is_empty() {
            out.string("area tag");
            out.string(&self.area_tag);
        }
        // Only a module planned for more than one player names the count,
        // so one planned for one keeps its digest.
        if self.players > 1 {
            out.string("players");
            out.u8(self.players);
        }
        out.u32(self.placements.len() as u32);
        for placement in &self.placements {
            match placement {
                Placement::Own(object) => object.digest_into(&mut out),
                // Past every kind's index.
                Placement::Template {
                    template,
                    position,
                    yaw,
                } => {
                    out.u8(u8::MAX);
                    out.string(template);
                    spot(
                        &mut out,
                        &Spot {
                            position: *position,
                            yaw: *yaw,
                        },
                    );
                }
            }
        }
        out.u32(self.repute.rows.len() as u32);
        for row in &self.repute.rows {
            out.section(row);
        }
        out.u32(self.force_costs.len() as u32);
        for cost in &self.force_costs {
            out.u16(*cost);
        }
        // Only a module that reads the masks names them, so one without
        // keeps its digest.
        if !self.force_items.is_empty() {
            out.string("force items");
            out.u32(self.force_items.len() as u32);
            for (forbid, require) in &self.force_items {
                out.bytes(&[*forbid, *require]);
            }
        }
        // Only a module with a trap or bag table or stealth facts names
        // them, so one without keeps its digest.
        if !self.traps.is_empty() {
            out.string("traps");
            out.u32(self.traps.len() as u32);
            for row in &self.traps {
                out.string(&row.label);
                out.string(&row.script);
                out.bytes(&[row.set_dc, row.detect_mod, row.disarm_mod]);
                out.u32(row.name);
                out.string(&row.kit);
                out.string(&row.model);
                out.string(&row.sound);
            }
        }
        if !self.bags.is_empty() {
            out.string("bags");
            out.u32(self.bags.len() as u32);
            for row in &self.bags {
                out.u16(row.appearance.unwrap_or(u16::MAX));
                out.string(&row.name);
                out.u8(u8::from(row.corpse));
            }
        }
        if self.area_stealth != AreaStealth::default() {
            let stealth = &self.area_stealth;
            out.string("stealth");
            out.i8(stealth.mod_listen);
            for value in [stealth.xp_max, stealth.xp_current, stealth.xp_loss] {
                out.u32(value as u32);
            }
            out.u8(u8::from(stealth.xp_enabled));
        }
        // Only a module with the encounters' tables names them, so one
        // without keeps its digest.
        if self.encounter_tables != crate::spawner::Tables::default() {
            out.string("encounter tables");
            self.encounter_tables.digest_into(&mut out);
        }
        if self.ranges != Ranges::K1 {
            out.string("ranges");
            out.f32(self.ranges.party_combat_m);
            out.f32(self.ranges.trap_radius_m);
            out.f32(self.ranges.player.sight);
            out.f32(self.ranges.player.hearing);
        }
        if self.disable_transit {
            out.string("transit disabled");
        }
        if self.unescapable {
            out.string("unescapable");
        }
        // Only a module with a global catalogue names it, so one without
        // keeps its digest.
        if !self.globals.is_empty() {
            out.string("globals");
            out.u32(self.globals.len() as u32);
            for (name, kind) in &self.globals {
                out.string(name);
                out.u8(*kind as u8);
            }
        }
        // Only a module with hooks names them, so one without keeps its
        // digest.
        for (name, hooks) in [
            ("module", &self.module_scripts),
            ("area", &self.area_scripts),
        ] {
            if !hooks.is_empty() {
                out.string(name);
                out.u32(hooks.len() as u32);
                for (hook, script) in hooks {
                    out.string(hook);
                    out.string(script);
                }
            }
        }
        // Only a module whose hours are not KOTOR's two minutes names them,
        // so one with them keeps its digest.
        if !matches!(self.minutes_per_hour, 0 | 2) {
            out.string("minutes per hour");
            out.u8(self.minutes_per_hour);
        }
        // Only a module with a map names it, so one without keeps its
        // digest.
        if let Some(chart) = &self.map {
            out.string("map");
            chart.digest_into(&mut out);
        }
        // Only a module with templates lists them, so one without keeps its
        // digest.
        if !self.templates.is_empty() {
            out.string("templates");
            out.u32(self.templates.len() as u32);
            for (name, facts) in &self.templates {
                out.string(name);
                facts.digest_into(&mut out);
            }
        }
        // Only a module with TSL's Force facts names them, so one without
        // keeps its digest.
        if self.force != ForceRules::default() {
            let force = &self.force;
            out.string("force");
            out.u32(force.sides.len() as u32);
            for side in &force.sides {
                out.u8(*side as u8);
            }
            out.section(&force.masks);
            out.u32(force.adjust.len() as u32);
            for [good, evil] in &force.adjust {
                out.f32(*good);
                out.f32(*evil);
            }
            out.u32(force.rooms.len() as u32);
            for room in &force.rooms {
                out.u32(room.rating as u32);
                out.u32(room.faces.len() as u32);
                for corner in room.faces.iter().flatten() {
                    out.f32(corner[0]);
                    out.f32(corner[1]);
                }
            }
        }
        *blake3::hash(&out.0).as_bytes()
    }
}

fn spot(out: &mut Writer, spot: &Spot) {
    for value in spot.position {
        out.f32(value);
    }
    out.f32(spot.yaw);
}
