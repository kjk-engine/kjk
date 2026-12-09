//! Built-in stages that `[sim]` mods replace, the switch between such mods
//! during play, and the actions that run while the party is paused
//! (PR 5.1, `docs/MODS.md`).
//!
//! - **Active modes** (`ActiveSimModes`): a `[sim]` mod that is not
//!   switchable is always active. A switchable one is active while its
//!   `sim_mod_index` is in `Snapshot::active_sim_modes`. The resource keeps
//!   that list and, from the profile's `[sim]` sections (`Hooks::sim_modes`),
//!   which built-in stages the active mods replace.
//! - **The switch** (`mode_switch`, `Stage::ModModeSwitch`): the first
//!   seat's `Action::SetModMode` turns a switchable mod on or off. Turning
//!   one on turns off every other switchable mod that replaces one of the
//!   same stages. When the switch changes who runs the combat actions
//!   (`"combat.action"`), every character's combat moves under way are
//!   dropped (`drop_combat_moves`). Hit points, Force points, effects,
//!   items, positions and targets stay as they are.
//! - **Paused actions** (`paused_actions`, `Stage::ModPausedActions`): in a
//!   zero-time step (`party::zero_dt`), the first seat's leader and solo
//!   orders, any seat's equipment and weapon-set swaps, and the mod actions
//!   that may run during a pause take effect. No time passes, and
//!   characters, projectiles, effects and scripts stay frozen.
//! - **The combat seams** (`pre_combat_reset`, `mod_combat`): the step's
//!   shared item-use list is cleared before combat whether the game's own
//!   combat runs or a mod replaces it, and the mods' combat stage runs after
//!   that.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use bevy_ecs::prelude::*;
use script_ncs::vm::ObjectId;

use super::{
    Avatar, Benched, Bolt, Clock, Fighting, Id, Inputs, Lifetime, Object, Player, PlayerSheet,
};
use crate::action::Action;
use crate::combat::Sheet;
use crate::hooks::{Hooks, SimModeSpec};
use crate::input::Seat;
use crate::module::ObjectData;
use crate::notice::Notice;
use crate::snapshot::SimId;

/// How characters move while the active `[sim]` mods say so.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LocomotionMode {
    /// Jedi Academy movement with jumps, crouches and combat buttons.
    #[default]
    JaDefault,
    /// Ground movement only: no jumps, no crouches, no combat buttons.
    GroundNav,
}

/// The switchable `[sim]` mods turned on, and the built-in stages the active
/// `[sim]` mods replace (see the module documentation).
#[derive(Resource, Debug, Clone, Default, PartialEq, Eq)]
pub struct ActiveSimModes {
    /// The `sim_mod_index` of each switchable mod turned on, in ascending
    /// order with no repeats (`Snapshot::active_sim_modes`).
    pub(super) active: Vec<u16>,
    combat_action: bool,
    combat_ai: bool,
    ground_nav: bool,
    /// `sim_mod_index` values for which `kjk_on_mode_change(is_active = 1)`
    /// has already been delivered in this world lifetime. Not serialized:
    /// restored worlds at `tick > 0` seed this to the already-active specs so
    /// rollback/load never fires spurious transitions, while fresh worlds at
    /// `tick == 0` start empty so initially-active mods receive their initial
    /// `kjk_on_mode_change(1)` once.
    notified_active: BTreeSet<u16>,
}

impl ActiveSimModes {
    /// The modes of a world whose snapshot lists `active`, with the
    /// profile's `[sim]` sections `specs`.
    pub fn new(active: Vec<u16>, specs: &[SimModeSpec]) -> Self {
        Self::new_at_tick(active, specs, 0)
    }

    /// Like [`Self::new`], seeding `notified_active` from already-active specs
    /// when `tick > 0` (snapshot restore / rollback) so `kjk_on_mode_change`
    /// only fires on genuine active <-> inactive transitions.
    pub fn new_at_tick(active: Vec<u16>, specs: &[SimModeSpec], tick: u64) -> Self {
        let mut modes = ActiveSimModes {
            active,
            ..ActiveSimModes::default()
        };
        modes.refresh(specs);
        if tick > 0 {
            modes.seed_notified(specs);
        }
        modes
    }

    /// Marks every currently-active spec in `specs` as already notified.
    pub fn seed_notified(&mut self, specs: &[SimModeSpec]) {
        self.notified_active.clear();
        for spec in specs {
            if !spec.switchable || self.active.binary_search(&spec.mod_index).is_ok() {
                self.notified_active.insert(spec.mod_index);
            }
        }
    }

    /// Works out again which stages the active mods replace. A listed
    /// index with no switchable `[sim]` mod (the profile changed) counts
    /// for nothing, but stays listed.
    pub fn refresh(&mut self, specs: &[SimModeSpec]) {
        let (mut combat_action, mut combat_ai, mut ground_nav) = (false, false, false);
        for spec in specs.iter().filter(|spec| self.spec_active(spec)) {
            combat_action |= spec.combat_action;
            combat_ai |= spec.combat_ai;
            ground_nav |= spec.ground_nav;
        }
        self.combat_action = combat_action;
        self.combat_ai = combat_ai;
        self.ground_nav = ground_nav;
    }

    fn spec_active(&self, spec: &SimModeSpec) -> bool {
        !spec.switchable || self.active.binary_search(&spec.mod_index).is_ok()
    }

    /// The switchable mods turned on, by `sim_mod_index`.
    pub fn active(&self) -> &[u16] {
        &self.active
    }

    /// Whether the mod at `mod_index` is a switchable mod turned on. A
    /// `[sim]` mod that is not switchable is always active, which
    /// `is_spec_active` answers with the profile's sections.
    pub fn is_mode_active(&self, mod_index: u16) -> bool {
        self.active.binary_search(&mod_index).is_ok()
    }

    /// Whether the `[sim]` mod that `spec` describes is active: always when
    /// it is not switchable, else while it is turned on.
    pub fn is_spec_active(&self, spec: &SimModeSpec) -> bool {
        self.spec_active(spec)
    }

    /// Whether an active `[sim]` mod replaces the stage `stage`
    /// (`"combat.action"` or `"decide.combat_ai"`). Any other name is never
    /// replaced.
    pub fn stage_replaced(&self, stage: &str) -> bool {
        match stage {
            "combat.action" => self.combat_action,
            "decide.combat_ai" => self.combat_ai,
            _ => false,
        }
    }

    /// Whether an active mod replaces the game's firing, lightsaber,
    /// strike, grapple and projectile stages.
    pub fn combat_action_replaced(&self) -> bool {
        self.combat_action
    }

    /// Whether an active mod replaces the game's choice of combat targets
    /// and its combat pacing.
    pub fn combat_ai_replaced(&self) -> bool {
        self.combat_ai
    }

    /// How characters move now.
    pub fn locomotion_mode(&self) -> LocomotionMode {
        if self.ground_nav {
            LocomotionMode::GroundNav
        } else {
            LocomotionMode::JaDefault
        }
    }

    /// Whether characters move on the ground only now.
    pub fn ground_nav(&self) -> bool {
        self.ground_nav
    }

    /// Turns the switchable mod `spec` on or off. Turning it on turns off
    /// every other switchable mod in `specs` that replaces one of the same
    /// stages.
    fn set(&mut self, spec: &SimModeSpec, on: bool, specs: &[SimModeSpec]) {
        if on {
            self.active.retain(|&index| {
                index == spec.mod_index
                    || !specs.iter().any(|other| {
                        other.mod_index == index && other.switchable && other.overlaps(spec)
                    })
            });
            if let Err(at) = self.active.binary_search(&spec.mod_index) {
                self.active.insert(at, spec.mod_index);
            }
        } else if let Ok(at) = self.active.binary_search(&spec.mod_index) {
            self.active.remove(at);
        }
    }
}

/// The game's own combat actions run: no active `[sim]` mod replaces
/// `"combat.action"`. The firing, lightsaber, strike, grapple and
/// projectile stages run under it.
pub(super) fn combat_action_live(modes: Res<ActiveSimModes>) -> bool {
    !modes.combat_action
}

/// The switch between `[sim]` modes (`Stage::ModModeSwitch`, see the
/// module documentation). It runs in every step that runs and in every
/// zero-time step. A client's predicted step takes no switch: the host's
/// snapshot brings it.
pub(super) fn mode_switch(world: &mut World) {
    let clock_reason = world.resource::<Clock>().reason;
    let now = world.resource::<Clock>().time_ms;
    let tick = world.resource::<Clock>().tick;
    let paused = world
        .resource::<super::party::PartyState>()
        .paused_by
        .is_some();
    let specs: Vec<SimModeSpec> = world.resource::<Hooks>().sim_modes.clone();
    if specs.is_empty() {
        let mut modes = world.resource_mut::<ActiveSimModes>();
        // No `[sim]` mod: nothing is replaced, whatever the snapshot lists.
        if modes.combat_action || modes.combat_ai || modes.ground_nav {
            modes.refresh(&specs);
        }
        modes.notified_active.clear();
        return;
    }
    let actions: Vec<(Seat, u16, bool)> = if clock_reason != super::StepReason::Predict {
        world
            .resource::<Inputs>()
            .0
            .actions()
            .iter()
            .filter_map(|(seat, action)| {
                let Action::SetModMode { mod_index, active } = *action else {
                    return None;
                };
                (*seat == super::LEADER_SEAT).then_some((*seat, mod_index, active))
            })
            .collect()
    } else {
        Vec::new()
    };

    let (combat_changed, ground_nav_changed, now_ground_nav, transitions) = {
        let mut modes = world.resource_mut::<ActiveSimModes>();
        let before_combat = modes.combat_action;
        let before_ground_nav = modes.ground_nav;
        let mut switched = BTreeSet::new();
        for (_, mod_index, active) in actions {
            if let Some(spec) = specs
                .iter()
                .find(|spec| spec.mod_index == mod_index && spec.switchable)
            {
                modes.set(spec, active, &specs);
                switched.insert(mod_index);
            }
        }
        modes.refresh(&specs);
        let combat_changed = modes.combat_action != before_combat;
        let ground_nav_changed = modes.ground_nav != before_ground_nav;
        let now_ground_nav = modes.ground_nav;
        let mut transitions: Vec<(u16, bool, bool)> = Vec::new();
        if clock_reason != super::StepReason::Predict {
            let is_initial_tick = tick <= 1;
            // First emit deactivations (active -> inactive), then activations
            // (inactive -> active), in ascending `mod_index` order so switching
            // between two mutually exclusive mods always cleans up the outgoing
            // mod before initializing the incoming mod.
            for spec in &specs {
                let now_active = modes.spec_active(spec);
                let was_notified = modes.notified_active.contains(&spec.mod_index);
                if was_notified && !now_active {
                    modes.notified_active.remove(&spec.mod_index);
                    transitions.push((spec.mod_index, false, false));
                }
            }
            for spec in &specs {
                let now_active = modes.spec_active(spec);
                let was_notified = modes.notified_active.contains(&spec.mod_index);
                if !was_notified && now_active {
                    modes.notified_active.insert(spec.mod_index);
                    // A mode active as the world starts is initial: a mod
                    // that is not switchable, or one the profile turned on.
                    // A player's switch in the same step is not.
                    let initial = is_initial_tick && !switched.contains(&spec.mod_index);
                    transitions.push((spec.mod_index, true, initial));
                }
            }
        }
        (
            combat_changed,
            ground_nav_changed,
            now_ground_nav,
            transitions,
        )
    };

    if combat_changed {
        world
            .resource_mut::<super::ground_nav::ActiveCombatExchanges>()
            .clear();
        let mut fighters = world.query::<&mut Fighting>();
        for mut fighting in fighters.iter_mut(world) {
            drop_combat_moves(&mut fighting.0);
        }
        // The bolts in flight belong to the combat that stops: they are
        // gone at the next step that runs (`expire`).
        let mut bolts = world.query_filtered::<&mut Lifetime, With<Bolt>>();
        for mut life in bolts.iter_mut(world) {
            life.left_ms = life.left_ms.min(1);
        }
    }

    if ground_nav_changed {
        super::ground_nav::on_locomotion_mode_switch(world, now_ground_nav);
    }

    if !transitions.is_empty() {
        super::sim_v7::dispatch_mode_changes(world, &transitions, now, tick, paused);
    }
}

/// Drops `fighter`'s combat moves under way when the combat actions change
/// hands: a grapple, a punch chain, a charged kick, a blaster's charge or
/// burst, a grenade throw charge, held blade grace hits, a lightsaber swing,
/// block, lock, chain, queued style or throw, and the weapon's wait. Its hit
/// points, Force points, effects, items, target, mind and position stay as
/// they are.
pub(crate) fn drop_combat_moves(fighter: &mut crate::combat::Fighter) {
    fighter.grapple = None;
    fighter.grab_pick = 0;
    fighter.fists = Default::default();
    fighter.unarmed = Default::default();
    fighter.shooting.interrupt();
    fighter.trails = [None; 2];
    fighter.swing = Default::default();
    fighter.grace = Default::default();
    fighter.weapon_wait_ms = 0;
    fighter.punched_at = 0;
    fighter.swung_at = 0;
    fighter.pack.charging_from = None;
    fighter.pack.charge_off = false;
    let saber = &mut fighter.saber;
    saber.current_move = Default::default();
    saber.blocking = Default::default();
    saber.blocked = Default::default();
    saber.chain = 0;
    saber.queued = None;
    saber.lock_until = 0;
    saber.lock = None;
    saber.thrown = None;
    saber.kicked = None;
}

/// The actions that run while the party is paused (`Stage::ModPausedActions`,
/// see the module documentation), in a zero-time step only: the first
/// seat's leader and solo orders (`scripts::party_orders`, handing the view
/// directly to the new leader), any seat's equipment and weapon-set changes
/// (`paused_equip`), and each mod action whose input may run during a pause,
/// in seat order. A companion another seat takes (`Action::Play`) is the
/// drivers' stage's, which runs in a zero-time step too.
///
/// Runs as an exclusive system (like `drivers::assign`) so equipping a
/// companion without an existing `PlayerSheet` inserts the updated sheet
/// directly without introducing a deferred-command sync point.
pub(super) fn paused_actions(world: &mut World) {
    let actions = world.resource::<Inputs>().0.actions().to_vec();
    if actions.is_empty() {
        return;
    }
    let now = world.resource::<Clock>().time_ms;
    let held_world = world.resource::<super::scene::Held>().world;
    let leader_angles = world
        .resource::<Inputs>()
        .0
        .get(super::LEADER_SEAT)
        .map(|command| command.angles);
    let mut rows: Vec<PausedRow> = world
        .query_filtered::<(
            Entity,
            &Id,
            Option<&Avatar>,
            Option<&Object>,
            Option<&Benched>,
            Option<&Player>,
            Option<&Fighting>,
            Option<&PlayerSheet>,
        ), bevy_ecs::query::Allow<super::Away>>()
        .iter(world)
        .map(
            |(entity, id, avatar, object, benched, player, fighting, sheet)| {
                let facts = object.and_then(|object| object.facts.clone());
                let is_container = facts.as_ref().is_some_and(|facts| facts.container);
                let open_container =
                    is_container && object.is_some_and(|object| object.state.tenants != 0);
                PausedRow {
                    entity,
                    id: id.0,
                    avatar: avatar.map(|avatar| avatar.0),
                    is_object: object.is_some(),
                    benched: benched.map(|benched| benched.0),
                    view: player.map(|player| player.0.view),
                    fighter: fighting.map(|fighting| fighting.0),
                    worn: (fighting.is_some() || player.is_some())
                        .then(|| super::sheet_of(sheet, object)),
                    facts,
                    is_container,
                    open_container,
                }
            },
        )
        .collect();
    rows.sort_by_key(|row| row.id);

    // 1. Leader and solo orders (`Action::Lead`, `Action::Solo`).
    let has_scripts = world.resource::<super::Static>().0.scripts().is_some();
    if has_scripts
        && actions.iter().any(|(seat, action)| {
            *seat == super::LEADER_SEAT && matches!(action, Action::Lead(_) | Action::Solo(_))
        })
    {
        // The first seat's own character, as the scripts' step finds it: its
        // player, or the character it left on the bench.
        let leader_own = rows
            .iter()
            .find(|row| {
                (row.avatar == Some(super::LEADER_SEAT) && !row.is_object)
                    || row.benched == Some(super::LEADER_SEAT)
            })
            .map(|row| row.id.0);
        let fighters: BTreeMap<u32, &crate::combat::Fighter> = rows
            .iter()
            .filter_map(|row| Some((row.id.0, row.fighter.as_ref()?)))
            .collect();
        let (before, after) = {
            let mut scripts = world.resource_mut::<super::scripts::Scripts>();
            let before = super::scripts::party_orders(
                &mut scripts.state,
                &actions,
                leader_own,
                &fighters,
                held_world,
            );
            let after = super::lent(&scripts.state.party)
                .map(|body| body.0)
                .or(leader_own);
            (before, after)
        };
        // Hand the first seat's view directly to the new leader so the camera
        // does not snap while paused (in a zero-dt step `scripts::apply` does
        // not run).
        if let (Some(before), Some(after), Some(angles)) = (before, after, leader_angles)
            && before != after
            && let Some(view) = rows
                .iter()
                .find_map(|row| (row.id.0 == before).then_some(row.view)?)
            && let Some(target_entity) = rows
                .iter()
                .find_map(|row| (row.id.0 == after).then_some(row.entity))
            && let Some(mut player) = world.entity_mut(target_entity).get_mut::<Player>()
        {
            player.0.command_angles = angles;
            player.0.set_view(view);
        }
    }

    // 2. Equipment and weapon-set changes while paused.
    if actions.iter().any(|(_, action)| is_paused_equip(action)) {
        paused_equip(world, &actions, &rows, now);
    }

    // 3. Mod actions whose input declares `pause_policy = "run_zero_dt"`.
    super::sim_v7::run_paused_mod_actions(world, &actions, now);
}

/// One entity as `paused_actions` snapshots it before mutating the world.
struct PausedRow {
    entity: Entity,
    id: SimId,
    avatar: Option<Seat>,
    is_object: bool,
    benched: Option<Seat>,
    view: Option<crate::math::Vec3>,
    fighter: Option<crate::combat::Fighter>,
    worn: Option<Sheet>,
    facts: Option<Arc<ObjectData>>,
    is_container: bool,
    open_container: bool,
}

/// Whether `action` is an equipment or weapon-set action that runs in a
/// zero-time paused step (`party::passes_break`).
fn is_paused_equip(action: &Action) -> bool {
    matches!(
        action,
        Action::Equip { .. }
            | Action::Unequip(_)
            | Action::EquipOn { .. }
            | Action::UnequipFrom { .. }
            | Action::SwitchWeapons
            | Action::SwitchWeaponsOn { .. }
    )
}

/// Applies `Equip`, `Unequip`, `EquipOn`, `UnequipFrom`, `SwitchWeapons` and
/// `SwitchWeaponsOn` during a zero-time pause step, matching `scripts::seats`
/// without advancing sim time or running any scripts (TSL duel forfeit
/// violations queue onto `state.pending` for the next running tick).
fn paused_equip(world: &mut World, actions: &[(Seat, Action)], rows: &[PausedRow], now: u64) {
    let Some(library) = world.resource::<super::Static>().0.scripts().cloned() else {
        return;
    };
    let Some(module) = world.resource::<super::Static>().0.module().cloned() else {
        return;
    };
    if super::movement::screen_blacked_out(world.resource::<super::Module>(), now) {
        return;
    }
    let book = Arc::clone(&world.resource::<super::RuleBookRes>().0);
    let personas = world.resource::<super::Personas>().0.clone();
    let module_name = module.name.clone();
    let tsl =
        crate::combat::passive::Game::named(&module.game) == crate::combat::passive::Game::Tsl;
    let area_user_defined = crate::script::Hook::UserDefined
        .in_scripts(crate::script::Holder::Area, &module.area_scripts)
        .map(str::to_string);

    // The seats' own characters (benched too), sorted by seat, for `is_pc`
    // and `host`, matching `View::main_characters` and `View::host`.
    let mut own: Vec<(Seat, ObjectId)> = rows
        .iter()
        .filter(|row| !row.is_object)
        .filter_map(|row| Some((row.avatar.or(row.benched)?, ObjectId(row.id.0))))
        .collect();
    own.sort_by_key(|(seat, _)| *seat);
    let party_pcs: Vec<ObjectId> = own.iter().map(|&(_, id)| id).collect();

    let by_id = |who: ObjectId| -> Option<&PausedRow> {
        rows.binary_search_by_key(&SimId(who.0), |row| row.id)
            .ok()
            .map(|at| &rows[at])
    };

    let catalog = library.items();
    let mut out = crate::script::Out::default();
    let mut refused: Vec<(Seat, Notice)> = Vec::new();
    let mut handled = false;
    let mut updated_sheets: Vec<(Entity, Sheet)> = Vec::new();
    let mut swapped_ids: Vec<SimId> = Vec::new();
    let mut switched_ids: Vec<SimId> = Vec::new();

    {
        let mut scripts = world.resource_mut::<super::scripts::Scripts>();
        let state = &mut scripts.state;
        let lent = super::lent(&state.party);
        let mut mains = party_pcs.clone();
        if let Some(body) = state.party.switched_body().map(ObjectId) {
            match mains.first_mut() {
                Some(first) => *first = body,
                None => mains.push(body),
            }
        }
        let first_pc = mains.first().copied().unwrap_or(ObjectId::INVALID);
        let leader_seated = seat_body(rows, super::LEADER_SEAT).is_some();
        let host = [
            first_pc,
            lent.filter(|_| leader_seated)
                .map_or(first_pc, |body| ObjectId(body.0)),
        ];

        let may_dress = |state: &crate::script::State,
                         seat: Seat,
                         player: ObjectId,
                         who: ObjectId|
         -> Result<(), Notice> {
            if who == player {
                return Ok(());
            }
            let row = by_id(who).ok_or(Notice::CannotEquip)?;
            let fighter = row.fighter.as_ref().ok_or(Notice::CannotEquip)?;
            let driver = if row.is_object {
                fighter.mind.driver
            } else {
                row.avatar
            };
            if let Some(by) = driver {
                return Err(Notice::NotYours { by: Some(by) });
            }
            let companion = state
                .party
                .available
                .values()
                .any(|npc| npc.object == Some(who.0));
            match (companion, seat == super::LEADER_SEAT) {
                (true, true) => Ok(()),
                (true, false) => Err(Notice::NotYours { by: None }),
                (false, _) => Err(Notice::CannotEquip),
            }
        };

        let make_wearer =
            |state: &crate::script::State, who: ObjectId| -> crate::inventory::properties::Wearer {
                let row = by_id(who);
                let worn = row.and_then(|row| row.worn);
                let fighter = row.and_then(|row| row.fighter.as_ref());
                let affected = worn.zip(fighter).map(|(worn, fighter)| {
                    crate::combat::effects::sheet_now_with_rules(worn, fighter, now, &book)
                });
                let sheet = worn.zip(affected).map(|(worn, affected)| Sheet {
                    good_evil: worn.good_evil,
                    ..affected
                });
                let data = row.and_then(|row| row.facts.as_deref());
                let persona = row
                    .filter(|row| !row.is_object)
                    .and_then(|row| row.avatar.or(row.benched))
                    .and_then(|seat| crate::persona::of(&personas, seat));
                let classes = std::array::from_fn(|at| {
                    let template = data.map_or(&[][..], |data| &data.classes[..]);
                    match state.careers.get(&who.0) {
                        Some(career) => career.get(at).copied(),
                        None => worn.and_then(|worn| {
                            crate::levels::untaken_class(template, worn.level, at)
                        }),
                    }
                    .map_or(u8::MAX, |(class, _)| class)
                });
                let look = fighter.map_or_else(Default::default, |fighter| fighter.look);
                let locked = crate::script::body_row(look, data, persona)
                    .map_or(0, |appearance| library.locked_slots(appearance));
                crate::inventory::properties::Wearer {
                    good_evil: sheet.map_or(crate::combat::sheet::NEUTRAL, |sheet| sheet.good_evil),
                    classes,
                    race: sheet.map_or(0, |sheet| sheet.race),
                    subrace: data.map_or(0, |data| data.subrace),
                    feats: sheet.map_or_else(Default::default, |sheet| sheet.feats),
                    gender: persona
                        .map_or(data.map_or(0, |data| data.gender), |persona| persona.gender),
                    abilities: sheet.map_or([10; 6], |sheet| sheet.abilities),
                    is_pc: mains.contains(&who),
                    tag: data.map_or_else(String::new, |data| data.tag.clone()),
                    tsl,
                    locked,
                }
            };

        let check_forfeit =
            |state: &mut crate::script::State, who: ObjectId, (item, slot): (u32, u8)| {
                let in_party =
                    party_pcs.contains(&who) || state.party.creatures().any(|id| id == who.0);
                if state.party.forfeit == 0 || !in_party {
                    return;
                }
                let broken = state
                    .items
                    .get(&item)
                    .and_then(|held| state.item_facts(catalog, &held.template))
                    .and_then(|facts| {
                        let delivery = facts.weapon.map(|weapon| weapon.delivery);
                        crate::script::party::forfeit::equipping(
                            state.party.forfeit,
                            slot,
                            &facts.tag,
                            delivery,
                        )
                    });
                if let Some(broken) = broken
                    && state.party.forfeit & broken != 0
                {
                    state.party.violation = broken;
                    if let Some(script) = &area_user_defined {
                        let mut pending = crate::script::Pending::new(script, crate::script::AREA);
                        pending.number = crate::script::party::forfeit::EVENT;
                        state.pending.push(pending);
                    }
                }
            };

        let do_swap =
            |state: &mut crate::script::State, out: &mut crate::script::Out, who: ObjectId| {
                if state.talk.with(who, host).is_some() {
                    return;
                }
                if by_id(who)
                    .and_then(|row| row.fighter.as_ref())
                    .is_some_and(|fighter| fighter.grapple.is_some())
                {
                    return;
                }
                for moved in state.switch_weapons(out, who.0) {
                    check_forfeit(state, who, moved);
                }
                out.changes.push(crate::script::Change::Swapped { who });
            };

        for (seat, action) in actions {
            if !is_paused_equip(action) {
                continue;
            }
            let Some(player_id) = seat_body(rows, *seat) else {
                continue;
            };
            let player = ObjectId(player_id.0);
            if state.party.restrict {
                refused.push((*seat, Notice::Line(super::SUITED)));
                continue;
            }
            let done = match action {
                Action::Equip { .. } | Action::Unequip(_) => {
                    let wearer = make_wearer(state, player);
                    state
                        .wear_with_rules(
                            catalog,
                            &mut out,
                            (player.0, &wearer),
                            action.clone(),
                            &book,
                        )
                        .inspect(|()| {
                            if let Action::Equip { item, slot } = *action {
                                check_forfeit(state, player, (item, slot));
                            }
                        })
                }
                Action::EquipOn { who, .. } | Action::UnequipFrom { who, .. } => {
                    let who = ObjectId(*who);
                    let wearer = make_wearer(state, who);
                    may_dress(state, *seat, player, who)
                        .and_then(|()| {
                            state.wear_with_rules(
                                catalog,
                                &mut out,
                                (who.0, &wearer),
                                action.clone(),
                                &book,
                            )
                        })
                        .inspect(|()| {
                            if let Action::EquipOn { item, slot, .. } = *action {
                                check_forfeit(state, who, (item, slot));
                            }
                        })
                }
                Action::SwitchWeapons => {
                    let actor = ObjectId(super::acting_body(*seat, player_id, lent).0);
                    do_swap(state, &mut out, actor);
                    Ok(())
                }
                Action::SwitchWeaponsOn { who } => {
                    let who = ObjectId(*who);
                    may_dress(state, *seat, player, who).map(|()| do_swap(state, &mut out, who))
                }
                _ => continue,
            };
            match done {
                Ok(()) => handled = true,
                Err(notice) => refused.push((*seat, notice)),
            }
        }

        // Redress any character whose worn slots changed.
        for (who, before) in std::mem::take(&mut out.worn_before) {
            let after = state.worn(who);
            if after == before {
                continue;
            }
            if let Some(row) = by_id(ObjectId(who))
                && let Some(worn) = row.worn
            {
                updated_sheets.push((row.entity, state.redress(catalog, worn, &before, &after)));
            }
        }
        for change in out.changes {
            match change {
                crate::script::Change::Swapped { who } => swapped_ids.push(SimId(who.0)),
                crate::script::Change::WeaponSetsSwitched { who } => {
                    switched_ids.push(SimId(who.0));
                }
                _ => {}
            }
        }

        if handled {
            scripts.invalidate_goods();
        }
    }

    for (entity, sheet) in updated_sheets {
        world.entity_mut(entity).insert(PlayerSheet(sheet));
    }
    for who in swapped_ids {
        if let Some(row) = by_id(ObjectId(who.0))
            && let Some(mut fighting) = world.entity_mut(row.entity).get_mut::<Fighting>()
            && fighting.0.combat_until > now
        {
            fighting.0.weapon_wait_ms = fighting.0.weapon_wait_ms.max(0) + crate::combat::SWAP_MS;
        }
    }
    for who in switched_ids {
        if let Some(row) = by_id(ObjectId(who.0))
            && let Some(mut fighting) = world.entity_mut(row.entity).get_mut::<Fighting>()
        {
            fighting.0.mind.feat_at = 0;
        }
    }
    if !refused.is_empty() {
        world
            .resource_mut::<crate::notice::Notices>()
            .0
            .extend(refused);
    }
    if handled {
        // Refresh `Holding` (`Snapshot::goods`) immediately so the paused UI
        // reflects the newly equipped or swapped items without waiting for resume.
        let mut shown: Vec<u32> = rows
            .iter()
            .filter(|row| {
                row.fighter.as_ref().is_some_and(|fighter| {
                    super::in_party(row.avatar.map(Avatar).as_ref(), fighter)
                })
            })
            .map(|row| row.id.0)
            .collect();
        let here: Vec<u32> = rows.iter().map(|row| row.id.0).collect();
        let open: Vec<u32> = rows
            .iter()
            .filter(|row| row.open_container)
            .map(|row| row.id.0)
            .collect();
        let containers: Vec<u32> = rows
            .iter()
            .filter(|row| row.is_container)
            .map(|row| row.id.0)
            .collect();
        let goods = {
            let scripts = world.resource::<super::scripts::Scripts>();
            if crate::script::party::at_base(&module_name) {
                shown.extend(scripts.state.party.waiting_creatures());
            }
            scripts.state.goods(
                &shown,
                here.iter().copied(),
                &open,
                &containers,
                &module_name,
            )
        };
        let mut holding = world.resource_mut::<super::Holding>();
        if *holding.0 != goods {
            *Arc::make_mut(&mut holding.0) = goods;
        }
    }
}

/// The body that `seat` plays, as the scripts' step finds it: the first
/// character, by id, that carries the seat's `Avatar`.
fn seat_body(rows: &[PausedRow], seat: Seat) -> Option<SimId> {
    rows.iter()
        .find(|row| row.avatar == Some(seat))
        .map(|row| row.id)
}

/// Clears the step's shared item-use list (`Stage::PreCombatReset`) before
/// the combat stages, whether the game's own combat runs or a `[sim]` mod
/// replaces it, and expires finished replicated combat exchanges.
pub(super) fn pre_combat_reset(
    clock: Res<Clock>,
    mut spent: ResMut<super::scripts::Spent>,
    mut active_exchanges: ResMut<super::ground_nav::ActiveCombatExchanges>,
) {
    spent.0.clear();
    active_exchanges.prune_expired(clock.time_ms);
}

/// The `[sim]` mods' combat stage (`Stage::ModCombat`, PR 5.2): dispatches
/// live `Action::Mod` inputs and invokes `kjk_combat_tick` for active mods
/// replacing `"combat.action"`.
pub(super) fn mod_combat(world: &mut World) {
    super::sim_v7::run_mod_combat_stage(world);
}
