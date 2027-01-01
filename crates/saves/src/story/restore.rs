//! A story restored (docs/superpowers/specs/2026-10-28-save-migrations-design.md,
//! 4b): the last rung of a load, for a save the world cannot be made from
//! exactly. The saved module is installed fresh, as a new game arrives in
//! it (`SimWorld::new`: its placements anew, their spawn scripts and the
//! module's entry scripts waiting for the first step), then the story is
//! laid over it as sim's own values: the scripts' state
//! (`SimWorld::set_script_state`) and the snapshot the world is made in
//! (`SimWorld::from_snapshot`), as a save loads.
//!
//! When the party had been in the module before (its spawns ran), the
//! restore resumes it as a save loads it. The module's load script and
//! its entry script run, and so does the area's entry script for the
//! player. The placements the story's module had do not run their spawn
//! scripts again, and `GetLoadFromSaveGame` returns 1 to the scripts of
//! the first step. A placement the module gained since the story was
//! written comes alive as on a first visit.
//!
//! Each module left is a stash entry the next arrival there reconciles
//! with its placements (`sim::reconcile`). Its roster names, at their
//! places in the module's list, what was destroyed, which stays gone. It
//! also names the doors and placeables moved, which are open or locked as
//! they were, the containers and stores, which hold what the story lists,
//! the encounters, which stand as play left them, and the objects with
//! locals, which keep them under their ids. Each of those objects stands
//! where its placement does. A creature among them is made from its
//! template on the arrival, without its spawn script
//! (`sim::Stashed::awaited`). Every other placement is placed anew and
//! comes alive as on a first visit. The objects scripts made there are
//! made again on the arrival, where they stood.
//!
//! A companion of the party that the module itself places (Trask on the
//! Endar Spire) is that placement's creature, so the restore does not make
//! a second one beside the leader.
//! What the story has that cannot come back is said in the lines returned.

use std::collections::BTreeMap;
use std::sync::Arc;

use script_ncs::vm::ObjectId;
use sim::combat::fighter::Fighter;
use sim::combat::sheet::{Rows, Sheet, factions};
use sim::inventory::{Catalog, ItemFacts, PARTY};
use sim::levels::Career;
use sim::module::{ObjectData, ObjectKind};
use sim::motion::{MotionState, UNIT};
use sim::reconcile::{Origin, Renumber, renumber};
use sim::script::party::{Kept, Npc, PUPPETS_JOINED, Puppet, Tutorials};
use sim::script::xp::SWITCHED_OUT;
use sim::script::{AREA, Holder, Hook, Pending, State};
use sim::{
    Awaited, EntityState, Guests, Kind, ObjectState, Place, Seat, SimId, SimWorld, Snapshot,
    Spawned, Stashed, WorldConfig,
};

use super::{
    Flag, Locals, OriginKey, Story, StoryCharacter, StoryCreature, StoryFlags, StoryItem,
    StoryModule, StorySpawned,
};

/// How far from the leader (metres) the companions made for the party
/// stand, and how far apart (degrees) around behind it.
const COMPANION_M: f32 = 1.0;
const COMPANION_APART_DEG: f32 = 45.0;

/// A roster's place that names no placement, for a story without the
/// module's roster: kept so the destroyed after it keep their numbers. No
/// resref is `*`, so it matches none.
fn unnamed() -> Origin {
    Origin {
        kind: ObjectKind::Waypoint,
        template: "*".into(),
        tag: "*".into(),
    }
}

/// `kept`'s roster as a stash keeps it for a restore: each placement
/// marked to be placed anew (`sim::reconcile::ANEW`) until a fact names
/// it, one of a kind no build knows unnamed. Empty without one.
fn marked(kept: &StoryModule) -> Vec<Origin> {
    kept.roster
        .iter()
        .map(|placed| placed.origin().map_or_else(unnamed, |origin| origin.anew()))
        .collect()
}

/// The facts of an item template the module restored in lacks, from the
/// install's whole data (none where it has none); `&|_| None` for a host
/// without one.
pub type ItemLookup<'a> = &'a dyn Fn(&str) -> Option<ItemFacts>;

impl Story {
    /// The world this story restores in `level` (its module's, planned) for
    /// a session of `seats` (more when the story has players past them),
    /// and a line for each thing of the story it could not bring back. The
    /// save it came from is not touched: the next save is a normal one.
    pub fn restore(
        &self,
        level: &sim::Level,
        seats: u8,
        items: ItemLookup,
    ) -> Result<(SimWorld, Vec<String>), String> {
        let place = level.place().ok_or("the level has no module")?;
        if !place.module.eq_ignore_ascii_case(&self.place.module) {
            return Err(format!(
                "the story is in {}, the level is {}",
                self.place.module, place.module
            ));
        }
        self.check_guests()?;
        let has_party_pcs = self.multi_pc();
        let own = self.seats();
        let seats = seats.max(own);
        let config = WorldConfig {
            seats,
            guests: if has_party_pcs {
                Guests::PartyPcs
            } else if own >= seats {
                Guests::Avatars
            } else {
                Guests::Companions
            },
            ..WorldConfig::one_seat()
        };
        let mut fresh = SimWorld::new(config, level.clone()).map_err(|error| error.to_string())?;
        let mut state = fresh.script_state().clone();
        // The story's items the module's catalog lacks, the party's and
        // those of every module's objects, as the lookup has them: known,
        // as an item carried out of its module is.
        let modules = self.visited.values().flat_map(StoryModule::items);
        state.known = self
            .items
            .values()
            .flatten()
            .chain(modules)
            .filter(|item| {
                level
                    .scripts()
                    .and_then(|library| library.items().get(&item.template))
                    .is_none()
            })
            .filter_map(|item| items(&item.template))
            .map(|facts| (facts.template.clone(), facts))
            .collect();
        let mut restore = Restore {
            story: self,
            level,
            catalog: level.scripts().map(|library| library.items()),
            snapshot: fresh.snapshot(),
            state,
            holders: BTreeMap::from([("party".to_string(), PARTY)]),
            members: Vec::new(),
            personas: Vec::new(),
            lost: Vec::new(),
        };
        restore.globals();
        restore.balance();
        restore.players();
        restore.companions();
        restore.switched();
        restore.puppets();
        restore.arrange();
        restore.items();
        restore.here(&place.module);
        restore.left(&place);
        restore.module_locals();
        restore.entries();
        restore.on_ground();
        let Restore {
            snapshot,
            state,
            personas,
            lost,
            ..
        } = restore;
        let mut world =
            SimWorld::from_snapshot(&snapshot, level.clone()).map_err(|error| error.to_string())?;
        world.after_save_load();
        world.set_script_state(state);
        for persona in personas {
            world.set_persona(persona);
        }
        Ok((world, lost))
    }
}

/// A module left as a stash entry knows it (`Restore::left_objects`):
/// the objects the story names, by their numbers, the objects scripts made
/// there, and the creatures to be made on the next arrival.
#[derive(Default)]
struct Left {
    entities: Vec<EntityState>,
    roster: Vec<Origin>,
    spawned: Vec<Spawned>,
    awaited: Vec<Awaited>,
}

impl Left {
    /// Placement `key` in the roster, as `origin`, the places before it
    /// unnamed.
    fn name(&mut self, key: &OriginKey, origin: Origin) {
        let at = key.index as usize;
        if self.roster.len() <= at {
            self.roster.resize(at + 1, unnamed());
        }
        self.roster[at] = origin;
    }

    /// The id of the object of placement `key`, if there is one.
    fn id_of(&self, key: &OriginKey) -> Option<u32> {
        let object = self
            .entities
            .iter()
            .find(|entity| matches!(entity.kind, Kind::Object(_, number) if number == key.index))
            .map(|entity| entity.id);
        let awaited = || {
            self.awaited
                .iter()
                .find(|creature| creature.number == key.index)
                .map(|creature| creature.id)
        };
        object.or_else(awaited).map(|id| id.0)
    }

    /// Placement `key` (`origin`, not a creature) as object `id` in `state`,
    /// unless an object of it is there already.
    fn object(&mut self, id: u32, key: &OriginKey, origin: Origin, state: ObjectState) {
        if self.id_of(key).is_some() {
            return;
        }
        // Where its placement stands, once the module is there.
        let object = thing(id, origin.kind, key.index, [0.0; 3], state);
        self.entities.push(object);
        self.name(key, origin);
    }
}

/// Object `id`, of `kind` and number `number`, not a creature, standing at
/// `position` (metres) in `state`.
fn thing(
    id: u32,
    kind: ObjectKind,
    number: u32,
    position: [f32; 3],
    state: ObjectState,
) -> EntityState {
    EntityState {
        id: SimId(id),
        kind: Kind::Object(kind, number),
        position,
        velocity: [0.0; 3],
        player: None,
        retarget_ms: 0,
        life_ms: None,
        going: None,
        object: Some(state),
        fighter: None,
        sheet: None,
        missile: None,
    }
}

/// KOTOR 2's enemy scaling (`sim::combat::balance`) on creature `entity`,
/// made from `facts` in `level`, for a party of level `pc_level`: a sheet
/// scaled to it, and full hit points and Force points for that sheet.
fn scale(level: &sim::Level, pc_level: i32, facts: &ObjectData, entity: &mut EntityState) {
    let Some(library) = level.scripts().filter(|_| pc_level > 0) else {
        return;
    };
    let (Some(set), Some(base)) = (
        library.experience().balance(facts.multiplier_set),
        facts.sheet,
    ) else {
        return;
    };
    let sheet = set.scaled(base, pc_level);
    let fresh = Fighter::of(&sheet);
    if let Some(fighter) = entity.fighter.as_mut() {
        (fighter.hp, fighter.fp) = (fresh.hp, fresh.fp);
    }
    entity.sheet = Some(sheet);
}

/// A restore under way: the fresh world's snapshot and scripts' state, the
/// story laid over them bit by bit.
struct Restore<'a> {
    story: &'a Story,
    level: &'a sim::Level,
    catalog: Option<&'a Catalog>,
    snapshot: Snapshot,
    state: State,
    /// The id each holder the story names has here (`Story::items`).
    holders: BTreeMap<String, u32>,
    /// The companions made for the party: creature and template.
    members: Vec<(u32, String)>,
    personas: Vec<sim::persona::Persona>,
    lost: Vec<String>,
}

impl Restore<'_> {
    /// A new id, as the world's next.
    fn next_id(&mut self) -> u32 {
        (self.snapshot.take_id())
            .expect("a story has far fewer characters than there are ids")
            .0
    }

    /// The facts of the items `label` wears, by slot.
    fn worn(&self, label: &str) -> Vec<(u8, &ItemFacts)> {
        let Some(catalog) = self.catalog else {
            return Vec::new();
        };
        let items = self.story.items.get(label).into_iter().flatten();
        items
            .filter_map(|item| Some((item.slot?, self.state.item_facts(catalog, &item.template)?)))
            .collect()
    }

    /// `character`'s sheet: `base` (a template's, with what it wears as
    /// `before`, or a level-0 character's) grown from career `from` to the
    /// story's, with its scores, skills, feats, powers, points and alignment,
    /// dressed in what `label` wears.
    fn sheet(
        &self,
        base: Sheet,
        from: &Career,
        before: &[(u8, &ItemFacts)],
        character: &StoryCharacter,
        label: &str,
    ) -> Sheet {
        let classes = self.level.scripts().map(|library| library.classes());
        let mut sheet = match classes {
            Some(classes) if !character.classes.is_empty() => {
                classes.grown_to(&base, from, &character.classes)
            }
            _ => base,
        };
        sheet.feats = Rows::default();
        for &feat in &character.feats {
            sheet.feats.insert(feat);
            sim::combat::passive::learn(&mut sheet, feat, character.level);
        }
        sheet.powers = Rows::default();
        for &power in &character.powers {
            sheet.powers.insert(power);
        }
        sheet.abilities = character.abilities;
        sheet.skills = character.skills;
        sheet.level = character.level;
        sheet.max_hp = character.max_hp;
        sheet.max_fp = character.max_fp;
        if let (Some(classes), Some(npc)) = (classes, character.npc) {
            classes.catch_up_companion(&mut sheet, npc);
        }
        if character.npc.is_some()
            && !sheet.feats.has(sim::combat::sheet::feats::FORCE_SENSITIVE)
            && classes.is_some_and(|classes| {
                !character.classes.is_empty()
                    && character.classes.iter().all(|&(class, _)| {
                        classes
                            .classes
                            .get(usize::from(class))
                            .is_none_or(|of| of.force_die == 0)
                    })
            })
        {
            sheet.max_fp = 0;
        }
        sheet.good_evil = character.alignment;
        sim::inventory::rewear(sheet, before, &self.worn(label))
    }

    /// `character`'s fight: as its sheet makes it, its points as they were.
    fn fighter(sheet: &Sheet, character: &StoryCharacter) -> Fighter {
        let mut fighter = Fighter::of(sheet);
        (fighter.hp, fighter.fp) = (character.hp, character.fp);
        fighter
    }

    /// `character`'s career, XP, AI style, locals and unspent skill points
    /// under `holder`.
    fn career(&mut self, holder: u32, character: &StoryCharacter) {
        if !character.classes.is_empty() {
            self.state.careers.insert(holder, character.classes.clone());
        }
        if character.npc.is_some() && character.xp != 0 {
            self.state.xp.insert(holder, character.xp);
        }
        if let Some(style) = character.ai_style {
            self.state.party.ai_styles.insert(holder, style);
        }
        self.locals(holder, &character.locals);
        if character.unspent != 0 {
            self.state.unspent.insert(holder, character.unspent);
        }
    }

    /// The globals, purse, journal, galaxy, reputation, areas and the
    /// party's AI.
    fn globals(&mut self) {
        let (story, state) = (self.story, &mut self.state);
        state.numbers = story.globals.numbers.clone();
        // TSL declares `G_PC_LEVEL` and `G_PC_Align_Val` for enemy scaling,
        // companion influence and `k_align_movie`; K1 declares neither.
        // `SimWorld::create` seeds both on a new game, so backfill any
        // missing one from seat 0's character rather than leaving it unset
        // (which scripts read as 0, treating a neutral Exile as full dark
        // side and firing the Visas/Nihilus scene immediately in Peragus).
        if let Some(pc) = story
            .party
            .iter()
            .find(|character| character.seat == Some(0))
        {
            let declared = |name: &str| {
                self.level.module().is_some_and(|module| {
                    module.globals.get(&name.to_ascii_lowercase())
                        == Some(&sim::module::Global::Number)
                })
            };
            let backfill = [
                ("G_PC_LEVEL", pc.level, pc.level > 0),
                (sim::script::influence::PC_ALIGNMENT, pc.alignment, true),
            ];
            for (name, value, known) in backfill {
                if known && declared(name) && sim::script::global(&state.numbers, name).is_none() {
                    sim::script::set_global(&mut state.numbers, name, i32::from(value));
                }
            }
        }
        state.booleans = story.globals.booleans.clone();
        state.strings = story.globals.strings.clone();
        state.places = story.globals.places.clone();
        state.gold = story.gold;
        state.components = story.components;
        state.chemicals = story.chemicals;
        state.journal = story.journal.clone();
        state.galaxy.available = story.galaxy.available.iter().copied().collect();
        state.galaxy.selectable = story.galaxy.selectable.iter().copied().collect();
        state.galaxy.selected = story.galaxy.selected;
        state.reputation = story.adjustments().into();
        state.unescapable = story.unescapable.iter().cloned().collect();
        state.transit = story.transit.clone();
        state.hints = story.hints.state();
        if let Some(xp) = story.switched_xp {
            state.xp.insert(SWITCHED_OUT, xp);
        }
        let party = &mut state.party;
        party.party_ai = story.party_ai;
        party.unselectable = story.unselectable.iter().copied().collect();
        (party.solo, party.no_map, party.no_regen) = (story.solo, story.no_map, story.no_regen);
        party.tutorials = Tutorials::default();
        for (bits, &shown) in party.tutorials.0.iter_mut().zip(&story.tutorials) {
            *bits = shown;
        }
    }

    /// The locals of each module visited and of its area, under the keys
    /// the scripts read them by (`sim::script::local_owner`).
    fn module_locals(&mut self) {
        for (module, kept) in &self.story.visited {
            let owners = super::module_owners(module);
            for (owner, locals) in owners
                .into_iter()
                .zip([&kept.module_locals, &kept.area_locals])
            {
                self.locals_for_owner(owner, locals);
            }
        }
    }

    /// `locals` under `owner` in the scripts' state.
    fn locals(&mut self, owner: u32, locals: &Locals) {
        self.locals_for_owner(sim::LocalOwnerKey::Entity(owner), locals);
    }

    fn locals_for_owner(&mut self, owner: sim::LocalOwnerKey, locals: &Locals) {
        for &(kind, index, value) in locals {
            if let Ok(index) = i32::try_from(index) {
                self.state
                    .locals
                    .insert((owner.clone(), kind, index), value);
            }
        }
    }

    /// KOTOR 2's enemy scaling (`sim::combat::balance`) on the module's
    /// placed creatures, once `G_PC_LEVEL` is restored (`SimWorld::new`
    /// scaled them before the story's globals were laid down).
    fn balance(&mut self) {
        let placed = self.level.placed();
        let pc_level = self.state.pc_level();
        for entity in &mut self.snapshot.entities {
            let Kind::Object(ObjectKind::Creature, index) = entity.kind else {
                continue;
            };
            if let Some(facts) = placed.get(index as usize) {
                scale(self.level, pc_level, facts, entity);
            }
        }
    }

    /// The players' characters, on their seats' bodies: sheet, points,
    /// career, persona; the party's XP.
    fn players(&mut self) {
        let story = self.story;
        let protag_template = self
            .snapshot
            .entities
            .iter()
            .find(|entity| entity.kind == Kind::Avatar(sim::PcSlot(0)))
            .map(|entity| (entity.position, entity.player));
        for character in &story.party {
            let Some(seat) = character.seat else {
                continue;
            };
            let label = format!("player{seat}");
            let at = if let Some(at) = self
                .snapshot
                .entities
                .iter()
                .position(|entity| entity.kind == Kind::Avatar(sim::PcSlot(seat)))
            {
                at
            } else if seat > 0 && character.is_co_pc() {
                let id = SimId(self.next_id());
                let (position, player) = protag_template.unwrap_or(([0.0; 3], None));
                self.snapshot.entities.push(EntityState {
                    id,
                    kind: Kind::Avatar(sim::PcSlot(seat)),
                    position,
                    velocity: [0.0; 3],
                    player,
                    retarget_ms: 0,
                    life_ms: None,
                    going: None,
                    object: None,
                    fighter: None,
                    sheet: None,
                    missile: None,
                });
                // Parked and bound to no seat: the host binds its player
                // again (`SimWorld::seat_player`).
                self.snapshot.pc_roster.push(sim::PcEntry {
                    slot: seat,
                    player: sim::PlayerId(character.player),
                    name: sim::player_name(if character.player_name.is_empty() {
                        &character.owner
                    } else {
                        &character.player_name
                    }),
                    seat: None,
                    doing: sim::PcDoing::Parked,
                    hidden: false,
                    pending_tier: character.pending_tier,
                });
                self.snapshot.pc_roster.sort_by_key(|entry| entry.slot);
                self.snapshot.entities.len() - 1
            } else {
                self.lost
                    .push(format!("{label}: no character of its own on its seat here"));
                continue;
            };
            let faction = self.snapshot.entities[at]
                .sheet
                .map_or(factions::PLAYER, |sheet| sheet.faction);
            let base = sim::creation::unmade(character.abilities, faction);
            let sheet = self.sheet(base, &Career::new(), &[], character, &label);
            let entity = &mut self.snapshot.entities[at];
            entity.sheet = Some(sheet);
            entity.fighter = Some(Self::fighter(&sheet, character));
            put_flags(entity, None, &character.flags, &mut self.state);
            let id = entity.id.0;
            self.holders.insert(label, id);
            self.career(id, character);
            if seat == 0 && character.xp != 0 {
                self.state.xp.insert(PARTY, character.xp);
            }
            let persona = sim::persona::Persona {
                slot: sim::PcSlot(seat),
                appearance: character.appearance,
                gender: character.gender,
                portrait: character.portrait,
                name: character.name.clone(),
            };
            let blank = sim::persona::Persona {
                slot: sim::PcSlot(seat),
                appearance: 0,
                gender: 0,
                portrait: 0,
                name: String::new(),
            };
            if persona != blank {
                self.personas.push(persona);
            }
        }
    }

    /// Where the first seat stands and looks.
    fn leader_at(&self) -> Option<([f32; 3], f32)> {
        let leader = self
            .snapshot
            .entities
            .iter()
            .find(|entity| entity.kind == Kind::Avatar(sim::PcSlot(0)))?;
        let player = leader.player?;
        Some((player.origin, player.view[1]))
    }

    /// The party table's companions: a member made in the party beside the
    /// leader, of its template, as the story has its sheet and points. A
    /// member the module places itself (Trask on the Endar Spire) is that
    /// placement's creature, not a second one. One
    /// away kept by the table (`Kept`) as it stood, to be made when a
    /// script spawns it; one the story has no sheet of left to its
    /// template. The companion the first seat plays (`Story::switched`) is
    /// made beside the leader too, in the party or not.
    fn companions(&mut self) {
        let story = self.story;
        let library = self.level.scripts();
        for character in &story.party {
            let Some(number) = character.npc else {
                continue;
            };
            let label = format!("npc{number}");
            let facts = library.and_then(|library| library.creature(&character.template));
            let before = facts.map_or_else(Vec::new, |facts| self.template_worn(facts));
            let base = facts
                .and_then(|facts| facts.sheet)
                .unwrap_or_else(Sheet::commoner);
            let from = facts.map_or_else(Career::new, |facts| facts.classes.clone());
            let mut sheet = self.sheet(base, &from, &before, character, &label);
            character.flags.on_sheet(&mut sheet);
            // The feats kjk grants a companion by its level
            // (`catch_up_companion`), which the story did not list.
            let granted: Vec<String> = sheet
                .feats
                .rows()
                .filter(|feat| !character.feats.contains(feat))
                .map(|feat| feat.to_string())
                .collect();
            if !granted.is_empty() {
                self.lost.push(format!(
                    "{label} ({}): given the feats {}, which kjk grants a companion of level {}",
                    character.template,
                    granted.join(", "),
                    sheet.level
                ));
            }
            self.state.party.available.insert(
                number,
                Npc {
                    template: character.template.clone(),
                    object: None,
                    kept: None,
                    template_data: None,
                },
            );
            let room = self.state.party.members.len() < sim::script::party::FOLLOWERS;
            let joins = character.member && room && facts.is_some();
            let played = story.switched == Some(number);
            if character.member && !joins {
                let why = match facts {
                    None => "this module has no template to make it of",
                    Some(_) => "the party is full",
                };
                self.lost.push(format!(
                    "{label} ({}): in the party, but {why}; kept away from the party",
                    character.template
                ));
            }
            let holder = if facts.is_some() && (joins || played) {
                let fighter = Self::fighter(&sheet, character);
                let id = match self.placed_member(&character.template) {
                    Some(at) => self.member_of(at, &character.template, sheet, fighter),
                    None => self.follower(&character.template, sheet, fighter),
                };
                if let Some(entity) = self.snapshot.entities.iter_mut().find(|e| e.id.0 == id) {
                    put_flags(entity, None, &character.flags, &mut self.state);
                }
                if joins {
                    // The table's own rule (`Party::join`): its object, in
                    // the party, room checked above.
                    self.state.party.join(number, id);
                } else if let Some(npc) = self.state.party.available.get_mut(&number) {
                    npc.object = Some(id);
                }
                Some(id)
            } else {
                let unkept = character.flags.only(|flag| !flag.on_sheet());
                if !unkept.is_empty() {
                    self.lost.push(format!(
                        "{label} ({}): away from the party, so its flags {} are its template's when it joins again. kjk keeps only Min1HP and Plot for a companion away from the party",
                        character.template,
                        unkept.fields()
                    ));
                }
                (character.level > 0).then(|| {
                    let from = self.next_id();
                    if let Some(npc) = self.state.party.available.get_mut(&number) {
                        npc.kept = Some(Kept {
                            from,
                            sheet,
                            hp: character.hp,
                            fp: character.fp,
                            worn: None,
                            look: sim::combat::Look::default(),
                        });
                    }
                    from
                })
            };
            if let Some(holder) = holder {
                self.holders.insert(label, holder);
                self.career(holder, character);
            }
            let party = &mut self.state.party;
            if let Some(influence) = character.influence {
                party.influence.insert(number, influence);
            }
            if let Some(base) = character.base {
                party.bases.insert(number, base);
            }
            if character.leader {
                party.leader = Some(number);
            }
        }
    }

    /// What `facts` wears as placed, by slot, as its sheet was read with it.
    fn template_worn<'a>(&'a self, facts: &ObjectData) -> Vec<(u8, &'a ItemFacts)> {
        let Some(catalog) = self.catalog else {
            return Vec::new();
        };
        facts
            .inventory
            .iter()
            .filter_map(|held| Some((held.slot?, catalog.get(&held.template)?)))
            .collect()
    }

    /// A creature of `template` with `sheet` and `fighter`, made in the
    /// module as play makes one (`Spawned`), following the first seat in
    /// the player's faction; its id. It stands on the leader until
    /// `arrange` puts it in its place.
    fn follower(&mut self, template: &str, sheet: Sheet, mut fighter: Fighter) -> u32 {
        let (leader, yaw) = self.leader_at().unwrap_or(([0.0; 3], 0.0));
        let id = self.next_id();
        let index = (self.level.placed().len() + self.snapshot.spawned.len()) as u32;
        Arc::make_mut(&mut self.snapshot.spawned).push(Spawned {
            kind: ObjectKind::Creature,
            template: template.to_string(),
            yaw,
            holds: Vec::new(),
        });
        fighter.mind.leader = Some(Seat(0));
        fighter.faction = Some(factions::PLAYER);
        self.snapshot.entities.push(EntityState {
            id: SimId(id),
            kind: Kind::Object(ObjectKind::Creature, index),
            position: sim::math::scale(leader, UNIT),
            velocity: [0.0; 3],
            player: Some(MotionState::standing(leader, yaw)),
            retarget_ms: 0,
            life_ms: None,
            going: None,
            object: Some(ObjectState::default()),
            fighter: Some(fighter),
            sheet: Some(sheet),
            missile: None,
        });
        self.members.push((id, template.to_string()));
        id
    }

    /// The living creature placement of `template` in the module, not yet
    /// the party's: its place among the snapshot's entities.
    fn placed_member(&self, template: &str) -> Option<usize> {
        let placed = self.level.placed();
        self.snapshot.entities.iter().position(|entity| {
            let Kind::Object(ObjectKind::Creature, number) = entity.kind else {
                return false;
            };
            let alive = entity.fighter.as_ref().is_some_and(Fighter::alive);
            let of = placed
                .get(number as usize)
                .is_some_and(|facts| facts.template.eq_ignore_ascii_case(template));
            alive && of && !self.is_member(entity.id.0)
        })
    }

    /// Whether `id` is a creature the restore made a companion.
    fn is_member(&self, id: u32) -> bool {
        self.members.iter().any(|(member, _)| *member == id)
    }

    /// The creature placement at `at` among the snapshot's entities, of
    /// `template`, made the party's as `follower` makes a creature: `sheet`
    /// and `fighter`, following the first seat in the player's faction. Its
    /// template's items give way to the story's, and its spawn script does
    /// not run, as it ran before the creature joined. Its id.
    fn member_of(&mut self, at: usize, template: &str, sheet: Sheet, mut fighter: Fighter) -> u32 {
        fighter.mind.leader = Some(Seat(0));
        fighter.faction = Some(factions::PLAYER);
        let entity = &mut self.snapshot.entities[at];
        entity.sheet = Some(sheet);
        entity.fighter = Some(fighter);
        let id = entity.id.0;
        self.empty(id);
        self.state.pending.retain(|pending| pending.caller.0 != id);
        self.members.push((id, template.to_string()));
        id
    }

    /// Every item `holder` holds taken away.
    fn empty(&mut self, holder: u32) {
        for item in self.state.items.ids_held_by(holder) {
            self.state.items.remove(&item);
        }
    }

    /// The creatures made for the party around behind the leader, facing
    /// its way, the `k`-th of `n` `COMPANION_APART_DEG` from the next.
    fn arrange(&mut self) {
        let (leader, yaw) = self.leader_at().unwrap_or(([0.0; 3], 0.0));
        let n = self.members.len();
        for (k, (id, _)) in self.members.iter().enumerate() {
            let turn = 180.0 + (k as f32 - (n as f32 - 1.0) / 2.0) * COMPANION_APART_DEG;
            let (sin, cos) = sim::math::sin_cos_deg(yaw + turn);
            let reach = COMPANION_M / UNIT;
            let origin = [leader[0] + cos * reach, leader[1] + sin * reach, leader[2]];
            let Some(entity) = self.snapshot.entities.iter_mut().find(|e| e.id.0 == *id) else {
                continue;
            };
            let mut player = MotionState::standing(origin, yaw);
            player.set_view([0.0, yaw, 0.0]);
            entity.player = Some(player);
            entity.position = sim::math::scale(origin, UNIT);
        }
    }

    /// The companion the first seat plays (`Story::switched`), moved by the
    /// first seat as in a save made during a switch (`sim::world::switch`).
    /// Without a creature of it, the first seat plays its own character,
    /// and the party's XP is the XP put aside at the switch, as the world
    /// does when the companion played is gone.
    fn switched(&mut self) {
        let Some(number) = self.story.switched else {
            return;
        };
        let body = self
            .state
            .party
            .available
            .get(&number)
            .and_then(|npc| npc.object);
        let fighter = self
            .snapshot
            .entities
            .iter_mut()
            .find(|entity| Some(entity.id.0) == body)
            .and_then(|entity| entity.fighter.as_mut());
        if let Some(fighter) = fighter {
            fighter.mind.driver = Some(Seat(0));
            self.state.party.switched = Some(number);
            return;
        }
        self.lost.push(format!(
            "npc{number}: played by the first seat, but not made here; the first seat plays its own character"
        ));
        if let Some(xp) = self.state.xp.remove(&SWITCHED_OUT) {
            self.state.xp.insert(PARTY, xp);
        }
    }

    /// TSL's puppets, as the party table keeps them. A puppet in the party
    /// is made beside the leader, of its template, when its companion was
    /// made in the party here, as `AddPartyMember` brings one along
    /// (`sim::script::puppet_joins`). Any other puppet waits on the table,
    /// out of the party.
    fn puppets(&mut self) {
        let story = self.story;
        let library = self.level.scripts();
        for puppet in &story.puppets {
            let party = &self.state.party;
            let owner_here = puppet.owner.is_some_and(|owner| {
                party.has(owner)
                    && party
                        .available
                        .get(&owner)
                        .is_some_and(|npc| npc.object.is_some())
            });
            let room = party.puppet_creatures().count() < PUPPETS_JOINED;
            let facts = library.and_then(|library| library.creature(&puppet.template));
            let why = match (owner_here, room, facts) {
                (false, ..) => Some("its companion is not in the party here"),
                (_, false, _) => Some("the party has no room for another puppet"),
                (.., None) => Some("this module has no template to make it of"),
                _ => None,
            };
            let object = match (puppet.joined, why, facts) {
                (true, None, Some(facts)) => {
                    let sheet = facts.sheet.unwrap_or_else(Sheet::commoner);
                    Some(self.follower(&puppet.template, sheet, Fighter::of(&sheet)))
                }
                (true, Some(why), _) => {
                    self.lost.push(format!(
                        "pup{} ({}): in the party, but {why}; kept away from the party",
                        puppet.number, puppet.template
                    ));
                    None
                }
                _ => None,
            };
            let kept = Puppet {
                template: puppet.template.clone(),
                object,
                owner: puppet.owner,
                joined: object.is_some(),
            };
            self.state.party.puppets.insert(puppet.number, kept);
        }
    }

    /// Each holder's items, as the story lists them.
    fn items(&mut self) {
        let story = self.story;
        for (label, items) in &story.items {
            let Some(&holder) = self.holders.get(label) else {
                self.lost.push(format!(
                    "{label}: {} items, and no one here to hold them",
                    items.len()
                ));
                continue;
            };
            self.give(holder, items, label);
        }
    }

    /// Container or store `id`, of placement `key` in `module`, given the
    /// `items` the story lists. The story does not say who emptied a
    /// container it lists empty. The restore says the `leader` did, so a
    /// story written again still keeps it empty.
    fn hold(
        &mut self,
        module: &str,
        key: &OriginKey,
        id: u32,
        items: &[StoryItem],
        leader: Option<u32>,
    ) {
        self.give(
            id,
            items,
            &format!("{module}: {} {}", key.kind, key.template),
        );
        if let (true, Some(leader)) = (items.is_empty(), leader) {
            self.state
                .last
                .insert((id, sim::script::last::DISTURBED), leader);
        }
    }

    /// `items`, as the story lists them, made for `holder`, which `label`
    /// names in a line for an item neither the module nor the install has.
    fn give(&mut self, holder: u32, items: &[StoryItem], label: &str) {
        let none = Catalog::default();
        let catalog = self.catalog.unwrap_or(&none);
        for item in items {
            let made = self.state.restore_item_unstacked(
                catalog,
                &item.template,
                holder,
                item.stack,
                item.slot,
            );
            let Some(made) = made else {
                self.lost.push(format!(
                    "{label}: item {}, not among this module's items or the install's",
                    item.template
                ));
                continue;
            };
            if let Some(mut kept) = self.state.items.get_mut(&made.0) {
                // A story from before a module's own items were named for
                // it names one by its bare resref: it keeps that name, as
                // the save's own item does.
                if sim::inventory::resref_of(&kept.template) == item.template {
                    kept.template = item.template.clone();
                }
                item.apply(&mut kept);
            }
        }
    }

    /// The entity of the placement `key` names in the module here: where
    /// `moved` (the story's roster renumbered onto the level's placements)
    /// puts it, else, for a story without the roster, the level's placement
    /// at its number, of its template.
    fn placement(&self, key: &OriginKey, moved: Option<&Renumber>) -> Option<usize> {
        let placed = self.level.placed();
        let at = match moved {
            Some(moved) => (*moved.map.get(key.index as usize)?)?,
            None => key.index,
        };
        let facts = placed.get(at as usize)?;
        if !facts.template.eq_ignore_ascii_case(&key.template) {
            return None;
        }
        self.snapshot.entities.iter().position(|entity| {
            matches!(entity.kind, Kind::Object(kind, number) if number == at && kind == facts.kind)
        })
    }

    /// A line for `key`, of `module`, that names no placement here.
    fn unmatched(&mut self, module: &str, what: &str, key: &OriginKey) {
        self.lost.push(format!(
            "{module}: {what} {} {} (number {}): no such placement here",
            key.kind, key.template, key.index
        ));
    }

    /// The module arrived in, as the story left it: its destroyed gone (the
    /// object, and the items and scripts made for it with it), its doors
    /// and placeables open or locked as they were, its objects' locals, its
    /// creatures where they stood, as hurt as they were, in the faction a
    /// script gave them and with the flags scripts set on them. Its
    /// containers and stores hold what the story lists in place of their
    /// stock, its encounters stand as play left them, and the objects
    /// scripts made are made again (`made_here`). A module the party had been in before is resumed
    /// (`resume`).
    fn here(&mut self, module: &str) {
        let Some(kept) = self.story.visited.get(&module.to_ascii_lowercase()) else {
            return;
        };
        let roster: Vec<Origin> = kept
            .roster
            .iter()
            .map(|placed| placed.origin().unwrap_or_else(unnamed))
            .collect();
        let moved = (!roster.is_empty()).then(|| renumber(&roster, self.level.placed()));
        let moved = moved.as_ref();
        // A placement that is a companion of the party stays as `companions`
        // made it.
        let member =
            |restore: &Self, at: usize| restore.is_member(restore.snapshot.entities[at].id.0);
        for key in &kept.destroyed {
            let Some(at) = self.placement(key, moved) else {
                self.unmatched(module, "destroyed", key);
                continue;
            };
            if member(self, at) {
                continue;
            }
            let id = self.snapshot.entities.remove(at).id.0;
            self.empty(id);
            self.state.pending.retain(|pending| pending.caller.0 != id);
        }
        let level = self.level;
        for creature in &kept.creatures {
            let Some(at) = self.placement(&creature.key, moved) else {
                self.unmatched(module, "creature", &creature.key);
                continue;
            };
            if !member(self, at) {
                let entity = &mut self.snapshot.entities[at];
                Self::creature(entity, creature);
                let template = match entity.kind {
                    Kind::Object(_, number) => level
                        .placed()
                        .get(number as usize)
                        .and_then(|facts| facts.sheet),
                    _ => None,
                };
                put_flags(entity, template, &creature.flags, &mut self.state);
            }
        }
        if kept.spawns_ran {
            self.resume(moved);
        }
        for (key, state, lock) in &kept.doors {
            let Some(at) = self.placement(key, moved) else {
                self.unmatched(module, "door or placeable", key);
                continue;
            };
            let object = self.snapshot.entities[at].object.get_or_insert_default();
            (object.state, object.lock) = (*state, *lock);
        }
        for (key, kind, index, value) in &kept.locals {
            let (Some(at), Ok(index)) = (self.placement(key, moved), i32::try_from(*index)) else {
                self.unmatched(module, "local's object", key);
                continue;
            };
            let id = self.snapshot.entities[at].id.0;
            self.state
                .locals
                .insert((sim::LocalOwnerKey::Entity(id), *kind, index), *value);
        }
        let leader = self.leader_id();
        for (key, items) in kept.contents.iter().chain(&kept.stores) {
            let Some(at) = self.placement(key, moved) else {
                self.unmatched(module, "container or store", key);
                continue;
            };
            let id = self.snapshot.entities[at].id.0;
            self.empty(id);
            self.hold(module, key, id, items, leader);
        }
        let now = self.snapshot.time_ms;
        for encounter in &kept.encounters {
            let Some(at) = self.placement(&encounter.key, moved) else {
                self.unmatched(module, "encounter", &encounter.key);
                continue;
            };
            let id = self.snapshot.entities[at].id.0;
            self.state.encounters.insert(id, encounter.spawn(now));
        }
        for made in &kept.spawned {
            self.made_here(module, made);
        }
    }

    /// `made`, an object a script made in `module`, the module here, made
    /// again from its template after the objects made before it. A
    /// creature takes its template's items and KOTOR 2's enemy scaling,
    /// then the story's hit points. It runs no spawn script.
    fn made_here(&mut self, module: &str, made: &StorySpawned) {
        let kind = made_kind(made);
        let facts = kind.and_then(|kind| self.level.template(kind, &made.template));
        let (Some(kind), Some(facts)) = (kind, facts) else {
            self.lost.push(format!(
                "{module}: made {} {}, no such template here",
                made.kind, made.template
            ));
            return;
        };
        if !made.tag.is_empty() && !made.tag.eq_ignore_ascii_case(&facts.tag) {
            self.lost.push(format!(
                "{module}: made {} {} is tagged {}, but kjk gives it its template's tag {}",
                made.kind, made.template, made.tag, facts.tag
            ));
        }
        let id = self.next_id();
        let number = (self.level.placed().len() + self.snapshot.spawned.len()) as u32;
        Arc::make_mut(&mut self.snapshot.spawned).push(made_from(kind, made));
        let entity = if kind == ObjectKind::Creature {
            let mut entity = sim::reconcile::awaited_creature(&facts, &awaited(id, number, made));
            if let Some(library) = self.level.scripts() {
                self.state.stock(library, id, &facts.inventory, true);
            }
            scale(self.level, self.state.pc_level(), &facts, &mut entity);
            if let (Some(hp), Some(fighter)) = (made.hp, entity.fighter.as_mut()) {
                fighter.hp = hp;
            }
            put_flags(&mut entity, facts.sheet, &made.flags, &mut self.state);
            entity
        } else {
            let state = ObjectState {
                hidden: facts.will_not_render,
                ..made_state(made)
            };
            thing(id, kind, number, made.position, state)
        };
        self.snapshot.entities.push(entity);
        self.locals(id, &made.locals);
        self.give(
            id,
            &made.items,
            &format!("{module}: made {} {}", made.kind, made.template),
        );
    }

    /// Creature placement `entity` as `creature` says it differs from how
    /// the module places it.
    fn creature(entity: &mut EntityState, creature: &StoryCreature) {
        if let (Some((feet, facing)), Some(player)) = (creature.at, entity.player.as_mut()) {
            player.origin = super::box_of(feet);
            player.set_view([0.0, facing, 0.0]);
            entity.position = sim::math::scale(player.origin, UNIT);
        }
        if let Some(fighter) = entity.fighter.as_mut() {
            if let Some(hp) = creature.hp {
                fighter.hp = hp;
            }
            fighter.faction = creature.faction.or(fighter.faction);
        }
    }

    /// The module resumed, as a save of it loads. K1 queues the module's
    /// load script, the module's entry script and the area's entry script
    /// for the player on every load, and those stay queued. The placements
    /// the story's module had do not run their spawn scripts again, and the
    /// area's entry script does not run for a creature that was already
    /// there. Both apply to every placement but those the module gained
    /// since (`Renumber::added`), which come alive as on a first visit.
    /// `GetLoadFromSaveGame` returns 1 to the scripts of the first step
    /// (`State::load_from_save`), the area's entry script for the player
    /// among them.
    fn resume(&mut self, moved: Option<&Renumber>) {
        let placed = self.level.placed();
        let added = moved.map_or(&[][..], |moved| moved.added.as_slice());
        let there: BTreeMap<u32, Option<&str>> = self
            .snapshot
            .entities
            .iter()
            .filter_map(|entity| {
                let Kind::Object(_, number) = entity.kind else {
                    return None;
                };
                let facts = placed
                    .get(number as usize)
                    .filter(|_| !added.contains(&number))?;
                Some((entity.id.0, Hook::Spawn.of(facts)))
            })
            .collect();
        let enter = self
            .level
            .module()
            .and_then(|module| Hook::Enter.in_scripts(Holder::Area, &module.area_scripts));
        self.state.pending.retain(|pending| {
            let script = Some(pending.script.as_str());
            let spawn = there.get(&pending.caller.0).copied().flatten() == script;
            let entered = pending.caller == AREA
                && enter == script
                && pending
                    .entering
                    .is_some_and(|who| there.contains_key(&who.0));
            !spawn && !entered
        });
        self.state.load_from_save = true;
    }

    /// The entry scripts of the arrival, as the party the story made
    /// enters. A first seat switched to a companion enters as that
    /// companion. The area's entry script hears each companion in the
    /// party after the players, in the party's order, as on every arrival
    /// (`SimWorld::new`).
    fn entries(&mut self) {
        let party = &self.state.party;
        let played = party.switched_body();
        let own = self
            .snapshot
            .entities
            .iter()
            .find(|entity| entity.kind == Kind::Avatar(sim::PcSlot(0)))
            .map(|entity| entity.id.0);
        if let (Some(played), Some(own)) = (played, own) {
            for pending in &mut self.state.pending {
                if pending.entering == Some(ObjectId(own)) {
                    pending.entering = Some(ObjectId(played));
                }
            }
        }
        let Some(script) = self
            .level
            .module()
            .and_then(|module| Hook::Enter.in_scripts(Holder::Area, &module.area_scripts))
        else {
            return;
        };
        let party = &self.state.party;
        let companions: Vec<u32> = party
            .members
            .iter()
            .filter_map(|npc| party.available.get(npc)?.object)
            .filter(|&companion| Some(companion) != played)
            .collect();
        for companion in companions {
            let mut pending = Pending::new(script, AREA);
            pending.entering = Some(ObjectId(companion));
            self.state.pending.push_back(pending);
        }
    }

    /// Each module left, as a stash entry its next arrival reconciles
    /// (`sim::reconcile::apply`): its spawns ran, and its roster is the
    /// story's, each placement the story knows nothing of marked to be
    /// placed anew (`marked`), so placements alike are told apart by their
    /// order as a save's are; a story without the roster names, at their
    /// numbers, only the placements it knows something of. An object
    /// destroyed, of any kind, is absent from the stash. A door or
    /// placeable moved stands open or locked as it was. An object with
    /// locals has them under its id, a container or store holds what the
    /// story lists, and an encounter waits as play left it. Each of those
    /// objects stands where its placement does once there (the stash knows
    /// it only by its state). A creature among them waits in the stash's
    /// list (`Stashed::awaited`) to be made on the next arrival. Every
    /// other placement is placed anew. The objects scripts made there are
    /// made again too.
    fn left(&mut self, here: &Place) {
        let story = self.story;
        let mut stash = self.snapshot.stash.to_vec();
        for (module, kept) in &story.visited {
            if module.eq_ignore_ascii_case(&here.module) {
                continue;
            }
            if !kept.spawns_ran {
                self.lost_facts(module, kept, "its spawns never ran");
                continue;
            }
            let left = self.left_objects(module, kept);
            stash.retain(|stashed| !stashed.place.module.eq_ignore_ascii_case(module));
            let cell = sim::CellId(self.snapshot.next_cell);
            self.snapshot.next_cell = self.snapshot.next_cell.saturating_add(1);
            stash.push(Stashed {
                // Another digest than any data's: the next arrival takes the
                // module on and reconciles it (`sim::Restamp`).
                place: Place {
                    module: module.clone(),
                    digest: [0; 32],
                    cell,
                    ..here.clone()
                },
                entities: left.entities,
                spawned: left.spawned,
                roster: Some(left.roster),
                mod_components: Vec::new(),
                authority_components: Vec::new(),
                awaited: left.awaited,
            });
            self.state.spawned.insert(module.clone());
        }
        stash.sort_by(|a, b| a.place.module.cmp(&b.place.module));
        self.snapshot.stash = stash.into();
    }

    /// The stash entry of `module`, left as `kept` says. Doors and
    /// placeables take their state first, as `Left::object` makes an
    /// object only once.
    fn left_objects(&mut self, module: &str, kept: &StoryModule) -> Left {
        let mut left = Left {
            roster: marked(kept),
            ..Left::default()
        };
        for key in &kept.destroyed {
            match key.origin() {
                Some(origin) => left.name(key, origin),
                None => self.unmatched(module, "destroyed", key),
            }
        }
        for (key, state, lock) in &kept.doors {
            let Some(origin) = key.origin() else {
                self.unmatched(module, "door or placeable", key);
                continue;
            };
            let state = ObjectState {
                state: *state,
                lock: *lock,
                ..ObjectState::default()
            };
            let id = self.next_id();
            left.object(id, key, origin, state);
        }
        let leader = self.leader_id();
        for (key, items) in kept.contents.iter().chain(&kept.stores) {
            let Some(id) = self.left_holder(&mut left, module, "container or store", key) else {
                continue;
            };
            self.hold(module, key, id, items, leader);
        }
        let now = self.snapshot.time_ms;
        for encounter in &kept.encounters {
            let Some(id) = self.left_holder(&mut left, module, "encounter", &encounter.key) else {
                continue;
            };
            let waiting = self
                .state
                .left
                .entry(sim::script::key(module))
                .or_insert_with(|| sim::script::Left {
                    at_ms: now,
                    ..sim::script::Left::default()
                });
            waiting.encounters.insert(id, encounter.spawn(now));
        }
        for (key, kind, index, value) in &kept.locals {
            let Ok(index) = i32::try_from(*index) else {
                self.unmatched(module, "local's object", key);
                continue;
            };
            if let Some(id) = self.left_holder(&mut left, module, "local's object", key) {
                self.state
                    .locals
                    .insert((sim::LocalOwnerKey::Entity(id), *kind, index), *value);
            }
        }
        self.left_made(&mut left, module, kept);
        left
    }

    /// The id of placement `key` (`what`, for a line when no build knows its
    /// kind) in `left`, made when it has none: a creature to be made on the
    /// next arrival, any other object standing at its placement.
    fn left_holder(
        &mut self,
        left: &mut Left,
        module: &str,
        what: &str,
        key: &OriginKey,
    ) -> Option<u32> {
        let Some(origin) = key.origin() else {
            self.unmatched(module, what, key);
            return None;
        };
        if let Some(id) = left.id_of(key) {
            return Some(id);
        }
        let id = self.next_id();
        if origin.kind == ObjectKind::Creature {
            left.awaited.push(Awaited {
                id: SimId(id),
                number: key.index,
                at: None,
                hp: None,
                faction: None,
            });
            left.name(key, origin);
        } else {
            left.object(id, key, origin, ObjectState::default());
        }
        Some(id)
    }

    /// The objects scripts made in `module` (`kept`), in `left` after its
    /// placements: a creature to be made on the next arrival, any other
    /// object where it stood. They are numbered after the placements of the
    /// story's roster, so a story without one keeps none of them.
    fn left_made(&mut self, left: &mut Left, module: &str, kept: &StoryModule) {
        if kept.roster.is_empty() {
            if !kept.spawned.is_empty() {
                self.lost.push(format!(
                    "{module}: {} objects scripts made, and no roster to number them after",
                    kept.spawned.len()
                ));
            }
            return;
        }
        for made in &kept.spawned {
            let Some(kind) = made_kind(made) else {
                self.lost.push(format!(
                    "{module}: made {} {}, of a kind kjk does not make",
                    made.kind, made.template
                ));
                continue;
            };
            let id = self.next_id();
            let number = (left.roster.len() + left.spawned.len()) as u32;
            left.spawned.push(made_from(kind, made));
            if kind == ObjectKind::Creature {
                left.awaited.push(awaited(id, number, made));
                made.flags.on_state(id, &mut self.state);
                let unkept = made.flags.only(Flag::on_body);
                if !unkept.is_empty() {
                    self.lost.push(format!(
                        "{module}: made creature {} has its template's flags {} on the next arrival, because a creature still to be made in a module left has no sheet of its own",
                        made.template,
                        unkept.fields()
                    ));
                }
            } else {
                let object = thing(id, kind, number, made.position, made_state(made));
                left.entities.push(object);
            }
            self.locals(id, &made.locals);
            self.give(
                id,
                &made.items,
                &format!("{module}: made {} {}", made.kind, made.template),
            );
        }
    }

    /// The id of the first seat's body.
    fn leader_id(&self) -> Option<u32> {
        self.snapshot
            .entities
            .iter()
            .find(|entity| entity.kind == Kind::Avatar(sim::PcSlot(0)))
            .map(|entity| entity.id.0)
    }

    /// A line for the facts of `module` lost, and why.
    fn lost_facts(&mut self, module: &str, kept: &StoryModule, why: &str) {
        let facts = kept.destroyed.len()
            + kept.doors.len()
            + kept.locals.len()
            + kept.contents.len()
            + kept.stores.len()
            + kept.encounters.len()
            + kept.spawned.len();
        if facts > 0 {
            self.lost
                .push(format!("{module}: {facts} facts lost, {why}"));
        }
    }

    /// Where the story puts the leader's collision box (units) and which
    /// way the leader faces. When the story asks the party to arrive at its
    /// waypoint (`StoryPlace::at_waypoint`), the leader stands on that
    /// waypoint and faces its way. Otherwise, or when the module has no
    /// waypoint of that tag, the leader stands at the story's position and
    /// facing.
    fn arrival(&mut self) -> ([f32; 3], f32) {
        let place = &self.story.place;
        if place.at_waypoint {
            let waypoint = self.level.placed().iter().find(|facts| {
                facts.kind == ObjectKind::Waypoint
                    && facts.tag.eq_ignore_ascii_case(&place.waypoint)
            });
            if let Some(facts) = waypoint {
                return (super::box_of(facts.position), facts.yaw);
            }
            self.lost.push(format!(
                "{}: no waypoint {} to arrive at; the party stands at the story's position",
                place.module, place.waypoint
            ));
        }
        (sim::math::scale(place.position, 1.0 / UNIT), place.facing)
    }

    /// The party where the story stood: the first seat at its place and
    /// facing, the other seats and the companions as they stand around it,
    /// all moved by as much, then put on the walkable mesh as a reconciled
    /// save is (`sim::reconcile::onto_ground`: the nearest walkable point
    /// within 2 m, else the module's nearest waypoint).
    fn on_ground(&mut self) {
        let Some((from, _)) = self.leader_at() else {
            return;
        };
        let (to, facing) = self.arrival();
        let shift = sim::math::sub(to, from);
        let party: Vec<u32> = self
            .snapshot
            .entities
            .iter()
            .filter(|entity| matches!(entity.kind, Kind::Avatar(_)))
            .map(|entity| entity.id.0)
            .chain(self.members.iter().map(|(id, _)| *id))
            .collect();
        let (mut moved, rest): (Vec<EntityState>, Vec<EntityState>) =
            std::mem::take(&mut self.snapshot.entities)
                .into_iter()
                .partition(|entity| party.contains(&entity.id.0));
        for entity in &mut moved {
            let Some(player) = entity.player.as_mut() else {
                continue;
            };
            player.origin = sim::math::add(player.origin, shift);
            player.set_view([0.0, facing, 0.0]);
            entity.position = sim::math::scale(player.origin, UNIT);
        }
        let grounding = sim::reconcile::onto_ground(self.level, &mut moved, &self.members);
        self.lost.extend(grounding.lines);
        self.snapshot.entities = rest;
        self.snapshot.entities.extend(moved);
        self.snapshot.entities.sort_by_key(|entity| entity.id);
    }
}

/// The kind of object `made` is, among those kjk's scripts make:
/// creatures, placeables, stores and waypoints.
fn made_kind(made: &StorySpawned) -> Option<ObjectKind> {
    super::kind_named(&made.kind).filter(|kind| {
        matches!(
            kind,
            ObjectKind::Creature | ObjectKind::Placeable | ObjectKind::Store | ObjectKind::Waypoint
        )
    })
}

/// `made`, of `kind`, as a snapshot lists an object made in play.
fn made_from(kind: ObjectKind, made: &StorySpawned) -> Spawned {
    Spawned {
        kind,
        template: made.template.clone(),
        yaw: made.facing,
        holds: Vec::new(),
    }
}

/// Creature `made`, as entity `id` and number `number`, as a stash keeps
/// it until the next arrival makes it.
fn awaited(id: u32, number: u32, made: &StorySpawned) -> Awaited {
    Awaited {
        id: SimId(id),
        number,
        at: Some((super::box_of(made.position), made.facing)),
        hp: made.hp,
        faction: made.faction,
    }
}

/// The kept `flags` put on creature `entity` and on its id in `state`. The
/// Min1HP and Plot flags go on its own sheet, which starts as `template`'s
/// (a commoner's without one) when it has none, as a script's
/// `SetMinOneHP` makes one.
fn put_flags(
    entity: &mut EntityState,
    template: Option<Sheet>,
    flags: &StoryFlags,
    state: &mut State,
) {
    if flags.is_empty() {
        return;
    }
    let before = entity
        .sheet
        .unwrap_or_else(|| template.unwrap_or_else(Sheet::commoner));
    let mut sheet = before;
    flags.on_sheet(&mut sheet);
    if sheet != before {
        entity.sheet = Some(sheet);
    }
    if let Some(fighter) = entity.fighter.as_mut() {
        flags.on_fighter(fighter);
    }
    flags.on_state(entity.id.0, state);
}

/// The state and lock of `made`, an object that is not a creature.
fn made_state(made: &StorySpawned) -> ObjectState {
    ObjectState {
        state: made.state,
        lock: made.lock,
        ..ObjectState::default()
    }
}
