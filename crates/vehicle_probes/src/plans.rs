//! Checks of the functions of mods that think for AI pilots, AI gunners and missiles.
//!
//! The mods of these checks are native. `mods.rs` checks the same functions in modules.

use std::sync::{Arc, Mutex, PoisonError};

use collision::BoxWorld;
use record::parse_record_toml;
use sim::hooks::{Hooks, ModHooks};
use sim::probe::{Checks, check};
use sim::{Command, buttons};
use sim_core::cold_cx::{ColdCx, KvSync, KvValue};
use sim_core::craft::{
    MOST_FUEL_OF_CRAFTS, MOST_PLANS_OF_CALL, ModHook, Plan, PlanHook, PlanRow, hook_number, order,
    plan,
};
use sim_core::math::sub;
use sim_core::{InternId, SimId};
use sim_world::combat::sheet::factions;
use sim_world::craft::{Cargo, Choice, CraftPilot, Order, RigidState, Seats};
use vehicle_api::{
    ChoiceAsk, ChoiceModel, Guided, GuidedMissile, GunnerView, HookDef, MissileGuide, TurretPolicy,
    VehicleCatalog, VehicleModels,
};

use crate::docks::level_of;
use crate::guns::{Fight, WHOLE, put, put_as};
use crate::matchups::{Band, Matchup, quick};
use crate::parts::change_of;
use crate::turrets;
use crate::{CELL, COURIER, Drive, TICK_MS, TICKS_A_SECOND, goes_on_in, length};

/// The two mods of the checks. Each one has a planner with the name `lead`.
const MOD: &str = "probe.plans";
const OTHER: &str = "probe.others";
/// How often a pilot of [`MOD`] has its turn, in milliseconds.
const EVERY_MS: u32 = 200;

/// The numbers of `kjk.vehicles:pilot/regular`.
pub(crate) const FIGHTER: &str = r#"
model = "fighter"
sight_m = 6000.0
reaction_ms = 500
aim_error_deg = 0.8
turn_share = 0.7
fire_angle_deg = 2.5
fire_range_share = 0.7
break_m = 120.0
break_ms = 3500
chase_m = 450.0
chaff_m = 600.0
"#;

/// The records of the checks: pilots who fly like `kjk.vehicles:pilot/regular`, and the gunner and
/// the guidance of kjk with functions of the mod.
fn records() -> [(&'static str, String); 2] {
    let pilot = |name: &str, more: &str| {
        format!("[[records]]\nrecord = \"{name}\"\n[records.fields]{FIGHTER}{more}\n")
    };
    let own = [
        "schema = 1\n".to_string(),
        pilot("probe.plans:pilot/led", "planner = \"probe.plans:lead\""),
        pilot("probe.plans:pilot/timid", "choices = \"probe.plans:timid\""),
        pilot("probe.plans:pilot/plain", ""),
        "[[records]]\nrecord = \"kjk.vehicles:gunner/regular\"\n[records.fields]\npolicy = \"probe.plans:weakest\"\n".to_string(),
        "[[records]]\nrecord = \"kjk.vehicles:guidance/seeker\"\n[records.fields]\nguide = \"probe.plans:climb\"\n".to_string(),
    ];
    let other = pilot("probe.others:pilot/led", "planner = \"probe.others:lead\"");
    [(MOD, own.concat()), (OTHER, format!("schema = 1\n{other}"))]
}

/// The catalogue with everything that the two mods add. A pilot has a turn every `every_ms`
/// milliseconds.
fn catalog(every_ms: u32, notes: &Notes) -> Result<VehicleCatalog, String> {
    let models = models_of(every_ms, notes)?;
    let mut own = Vec::new();
    for (name, text) in records() {
        own.push((
            name.to_string(),
            parse_record_toml(&text, "plans.rec.toml")?,
        ));
    }
    let records = vehicle_builtin::records()?.with(&own)?;
    vehicle_builtin::catalog(&records, &models).map_err(|why| record::list_problems(&why))
}

/// The models of kjk with the functions of the two mods.
fn models_of(every_ms: u32, notes: &Notes) -> Result<VehicleModels, String> {
    let mut models: VehicleModels = vehicle_builtin::models();
    let added = [
        models.add_planner(HookDef::new(MOD, "lead", every_ms)),
        models.add_planner(HookDef::new(OTHER, "lead", every_ms)),
        models.add_choices(Arc::new(Timid(notes.clone()))),
        models.add_policy(Arc::new(Weakest(notes.clone()))),
        models.add_guide(Arc::new(Climb)),
    ];
    for added in added {
        added.map_err(|why| why.to_string())?;
    }
    Ok(models)
}

/// How many pilots or gunners each call had.
#[derive(Clone, Default)]
struct Notes(Arc<Mutex<Vec<usize>>>);

impl Notes {
    fn note(&self, count: usize) {
        let mut own = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        own.push(count);
    }

    fn most(&self) -> usize {
        let own = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        own.iter().copied().max().unwrap_or(0)
    }
}

/// Flees as soon as a tenth of the hull is gone. About the rest its record decides.
struct Timid(Notes);

impl ChoiceModel for Timid {
    fn id(&self) -> &str {
        "probe.plans:timid"
    }

    fn choose(&self, asked: &[ChoiceAsk<'_>], out: &mut [Option<Choice>]) {
        self.0.note(asked.len());
        for (ask, out) in asked.iter().zip(out) {
            *out = (ask.now.hull < 0.9).then_some(Choice::Flee);
        }
    }
}

/// Always takes the enemy that has the least left of its hull.
struct Weakest(Notes);

impl TurretPolicy for Weakest {
    fn id(&self) -> &'static str {
        "probe.plans:weakest"
    }

    fn choose(&self, view: &GunnerView<'_>) -> Option<SimId> {
        let weakest = |a: &&vehicle_api::Prey, b: &&vehicle_api::Prey| {
            (a.hull_share.total_cmp(&b.hull_share)).then(a.id.cmp(&b.id))
        };
        view.found.iter().min_by(weakest).map(|prey| prey.id)
    }

    fn choose_all(&self, asked: &[GunnerView<'_>]) -> Vec<Option<SimId>> {
        self.0.note(asked.len());
        asked.iter().map(|view| self.choose(view)).collect()
    }
}

/// How long a missile climbs. After the climb it gives up a target that is farther away than this.
const CLIMBS_MS: u32 = 1_500;
const GIVES_UP_M: f32 = 2_000.0;

/// Climbs first and turns to the target then.
struct Climb;

impl MissileGuide for Climb {
    fn id(&self) -> &str {
        "probe.plans:climb"
    }

    fn guide(&self, _: u64, _: u32, missiles: &[GuidedMissile<'_>], out: &mut [Option<Guided>]) {
        for (missile, out) in missiles.iter().zip(out) {
            *out = Some(match (missile.target, missile.age_ms) {
                (_, ..CLIMBS_MS) => Guided::Toward([0.0, 0.0, 1.0]),
                (Some(_), _) if length(missile.to) < GIVES_UP_M => Guided::Toward(missile.to),
                _ => Guided::Lost,
            });
        }
    }
}

/// The value of the mod in which a planner with [`Says::Keeps`] keeps the number of the tick.
const TICK: &str = "tick";

/// What the planner of a check answers.
#[derive(Clone, Copy, Debug)]
enum Says {
    Plan(Plan),
    /// The call fails.
    Fails,
    /// It answers nothing, and the call costs so much fuel.
    Costs(u64),
    /// The call keeps the number of its tick as the value [`TICK`]. Its first pilot gets the
    /// first plan, and all others get the second one.
    Keeps(Plan, Plan),
}

/// The calls of a planner, each with its tick and its pilots.
type Calls = Arc<Mutex<Vec<(u64, Vec<PlanRow>)>>>;

/// A mod whose planner says the same to all of its pilots.
#[derive(Clone)]
struct Planner {
    of: &'static str,
    calls: Calls,
    says: Arc<Mutex<Says>>,
}

impl Planner {
    fn new(of: &'static str) -> Self {
        Self {
            of,
            calls: Calls::default(),
            says: Arc::new(Mutex::new(Says::Plan(Plan::AS_TOLD))),
        }
    }

    fn say(&self, says: Says) {
        *self.says.lock().unwrap_or_else(PoisonError::into_inner) = says;
    }

    fn taken(&self) -> Vec<(u64, Vec<PlanRow>)> {
        std::mem::take(&mut self.calls.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

impl PlanHook for Planner {
    fn on_plans(
        &self,
        pilots: &[PlanRow],
        plans: &mut [Plan],
        cx: &mut ColdCx<'_>,
    ) -> Result<(), String> {
        let mut calls = self.calls.lock().unwrap_or_else(PoisonError::into_inner);
        calls.push((cx.moment().tick, pilots.to_vec()));
        match *self.says.lock().unwrap_or_else(PoisonError::into_inner) {
            Says::Plan(plan) => plans.fill(plan),
            Says::Fails => return Err("the planner of the check fails".into()),
            Says::Costs(fuel) => cx.use_fuel(fuel),
            Says::Keeps(first, others) => {
                let tick = KvValue::Int(cx.moment().tick.cast_signed());
                cx.kv_set(KvSync::AuthorityOnly, TICK, tick)
                    .map_err(|why| why.to_string())?;
                plans.fill(others);
                plans[0] = first;
            }
        }
        Ok(())
    }
}

/// The mods of a check, in load order.
struct Mods(Vec<Planner>);

impl ModHooks for Mods {
    fn hooks(&self) -> Hooks {
        let mut hooks = Hooks::default();
        for (mod_index, own) in (0..).zip(&self.0) {
            hooks.mod_ids.insert(mod_index, own.of.to_string());
            hooks.craft_planners.push(ModHook {
                mod_index,
                mod_id: own.of.to_string(),
                hook: Arc::new(own.clone()),
            });
        }
        hooks
    }

    fn digest(&self) -> [u8; 32] {
        [0xF2; 32]
    }
}

/// Open space with the vehicles and the hooks of a mod. The checks that take one run with native
/// mods here and with modules in `mods.rs`.
pub(crate) struct Space {
    /// The mod that has the pilots `timid` and `plain`.
    pub id: &'static str,
    pub catalog: Arc<VehicleCatalog>,
    pub mods: Arc<dyn ModHooks>,
}

impl Space {
    /// The mods of this file. Their planners have no work here.
    fn native(notes: &Notes) -> Result<Self, String> {
        Ok(Self {
            id: MOD,
            catalog: Arc::new(catalog(EVERY_MS, notes)?),
            mods: Arc::new(Mods(vec![Planner::new(MOD)])),
        })
    }

    fn drive(&self) -> Result<Drive, String> {
        let level = level_of("void", BoxWorld::new(), &self.catalog);
        Drive::in_level(level.with_mods(Some(Arc::clone(&self.mods))), true)
    }

    /// The player in a courier.
    pub fn fight(&self) -> Result<Fight, String> {
        Fight::with(self.drive()?, WHOLE)
    }

    pub fn pilot(&self, name: &str) -> String {
        format!("{}:pilot/{name}", self.id)
    }
}

/// The player in a courier with the native mods `mods`.
fn space(every_ms: u32, mods: &[&Planner], notes: &Notes) -> Result<Fight, String> {
    let level = level_of(
        "void",
        BoxWorld::new(),
        &Arc::new(catalog(every_ms, notes)?),
    );
    let mods = Mods(mods.iter().map(|own| (*own).clone()).collect());
    let level = level.with_mods(Some(Arc::new(mods)));
    Fight::with(Drive::in_level(level, true)?, WHOLE)
}

/// A courier with the pilot `pilot`, `at` metres from the player's ship.
pub(crate) fn ship(
    fight: &mut Fight,
    (pilot, is_enemy): (&str, bool),
    at: [f32; 3],
    yaw: f32,
) -> Result<SimId, String> {
    let middle = fight.middle()?;
    let at = std::array::from_fn(|axis| middle[axis] + at[axis]);
    let faction = match is_enemy {
        true => factions::HOSTILE_1,
        false => factions::NEUTRAL,
    };
    let pilot = CraftPilot {
        party: !is_enemy,
        ..CraftPilot::new(InternId::of(pilot), faction)
    };
    put(
        &mut fight.drive,
        COURIER,
        at,
        (yaw, [0.0; 3]),
        (WHOLE, Some(pilot)),
    )
}

pub(crate) fn pilot(fight: &mut Fight, craft: SimId) -> Result<CraftPilot, String> {
    let state = fight.drive.universe.craft(craft).ok_or("a ship is gone")?;
    state.pilot.ok_or("a ship has no pilot".into())
}

fn body(fight: &mut Fight, craft: SimId) -> Result<RigidState, String> {
    let craft = fight.drive.universe.craft(craft);
    let body = craft.and_then(|craft| craft.body);
    Ok(body.ok_or("a ship is gone")?.body)
}

/// How often the functions of the mods for vehicles went wrong, and what the last one said.
fn faults(fight: &mut Fight) -> Result<(u64, String), String> {
    let cell = fight.drive.universe.cell_mut(CELL).ok_or("no cell")?;
    let costs = cell.sim().mod_costs();
    let faults = costs.iter().map(|cost| cost.vehicles.faults).sum();
    let last = costs
        .iter()
        .find_map(|cost| cost.vehicles.last_fault.clone());
    Ok((faults, last.unwrap_or_else(String::new)))
}

/// A planner has its turns, and its pilot does what it says: attacks one ship and no other, goes to
/// a place without a fight, and does what it was told otherwise.
fn plans() -> Result<String, String> {
    let planner = Planner::new(MOD);
    let mut fight = space(EVERY_MS, &[&planner], &Notes::default())?;
    let far = fight.target(COURIER, [0.0, 1_500.0, 0.0], 0.0, [0.0; 3])?;
    let led = ("probe.plans:pilot/led", true);
    let led = ship(&mut fight, led, [2_000.0, 0.0, 0.0], 180.0)?;
    fight.wait(1.0);
    let ticks: Vec<u64> = planner.taken().iter().map(|(tick, _)| *tick).collect();
    let period = u64::from(EVERY_MS / TICK_MS);
    let is_regular = ticks.len() == 5 && ticks.windows(2).all(|two| two[1] - two[0] == period);
    // Nobody told the pilot anything, so it attacks the nearest enemy.
    let own = pilot(&mut fight, led)?.target;
    planner.say(Says::Plan(Plan::attack(far.0)));
    fight.wait(1.0);
    let after = pilot(&mut fight, led)?.target;
    let rows = planner.taken();
    let row = rows.last().and_then(|(_, rows)| rows.first().copied());
    let row = row.ok_or("the planner had no turn")?;
    let knows = row.craft == led.0
        && row.pilot == InternId::of("probe.plans:pilot/led").0
        && row.planner == hook_number("lead")
        && (row.order, row.plan) == (order::FREE, plan::ATTACK)
        && row.target == far.0
        && row.hull == 1.0
        && row.strength > 0.0
        && row.since_ms == EVERY_MS;
    // Away from everybody, with enemies in view.
    let place = [2_500.0, -1_500.0, 400.0];
    planner.say(Says::Plan(Plan::hold(place)));
    fight.wait(2.0);
    let hulls = (fight.hull(far)?, fight.hull(fight.drive.craft)?);
    fight.wait(38.0);
    let away = length(sub(body(&mut fight, led)?.pos.metres_f32(), place));
    let is_quiet = hulls == (fight.hull(far)?, fight.hull(fight.drive.craft)?)
        && pilot(&mut fight, led)?.target.is_none();
    planner.say(Says::Plan(Plan::AS_TOLD));
    fight.wait(1.0);
    let told = pilot(&mut fight, led)?;
    let no_faults = faults(&mut fight)?.0 == 0;
    check(
        is_regular
            && own == Some(fight.drive.craft)
            && after == Some(far)
            && knows
            && away < 100.0
            && is_quiet
            && told.planned.is_none()
            && told.target.is_some()
            && no_faults,
        format!(
            "{} turns in a second. Without a plan it attacked {own:?}, with one {after:?} (the far ship is {far:?}). It then went to a place and was {away:.0} m from it after 40 s, and it shot at nobody there: {is_quiet}. Without a plan it attacks {:?} again",
            ticks.len(),
            told.target
        ),
    )
}

/// A plan stays in a saved game, and a player who flies along predicts the same.
fn goes_on() -> Result<String, String> {
    let planner = Planner::new(MOD);
    let mut fight = space(EVERY_MS, &[&planner], &Notes::default())?;
    let far = fight.target(COURIER, [0.0, 1_500.0, 0.0], 0.0, [0.0; 3])?;
    let led = ("probe.plans:pilot/led", true);
    let led = ship(&mut fight, led, [2_000.0, 0.0, 0.0], 180.0)?;
    planner.say(Says::Plan(Plan::attack(far.0)));
    let said = goes_on_in(&mut fight.drive, crate::ahead(0.5))?;
    let planned = pilot(&mut fight, led)?.planned;
    check(
        planned == Some(Order::Attack(far)),
        format!("{said}, and the plan is {planned:?}"),
    )
}

/// The planners of two mods plan for their own pilots, whatever the order of the ships is.
fn two_mods() -> Result<String, String> {
    let (first, second) = (Planner::new(MOD), Planner::new(OTHER));
    let mut fight = space(TICK_MS, &[&first, &second], &Notes::default())?;
    let far = fight.target(COURIER, [0.0, 1_500.0, 0.0], 0.0, [0.0; 3])?;
    let mut ships = Vec::new();
    // The ship with the smallest number belongs to the second mod.
    for (nth, name) in ["probe.others", "probe.plans", "probe.others", "probe.plans"]
        .into_iter()
        .enumerate()
    {
        let at = [2_000.0, 100.0 * nth as f32, 0.0];
        let led = format!("{name}:pilot/led");
        ships.push((name, ship(&mut fight, (&led, true), at, 180.0)?));
    }
    first.say(Says::Plan(Plan::attack(far.0)));
    second.say(Says::Plan(Plan::follow()));
    let plan = Plan::hold([2_000.0, 1_000.0, 0.0]);
    fight.wait(0.1);
    second.say(Says::Plan(plan));
    fight.wait(0.1);
    let mut wrong = Vec::new();
    for (name, id) in &ships {
        let planned = pilot(&mut fight, *id)?.planned;
        let is_right = match *name {
            MOD => planned == Some(Order::Attack(far)),
            _ => matches!(planned, Some(Order::Hold(_))),
        };
        if !is_right {
            wrong.push(format!("the ship {} of {name} has {planned:?}", id.0));
        }
    }
    let own = |planner: &Planner, name: &str| {
        let crafts: Vec<u32> = (ships.iter().filter(|(of, _)| *of == name))
            .map(|(_, id)| id.0)
            .collect();
        let calls = planner.taken();
        !calls.is_empty()
            && (calls.iter().skip(1))
                .all(|(_, rows)| rows.iter().map(|row| row.craft).eq(crafts.iter().copied()))
    };
    check(
        wrong.is_empty() && own(&first, MOD) && own(&second, OTHER),
        match wrong.is_empty() {
            true => "each of 4 ships has the plan of its own mod".to_string(),
            false => wrong.join(", "),
        },
    )
}

/// A planner that fails, or that answers nonsense, leaves its pilots with their orders. The mod's
/// line of costs says what went wrong.
fn goes_wrong() -> Result<String, String> {
    let planner = Planner::new(MOD);
    let mut fight = space(EVERY_MS, &[&planner], &Notes::default())?;
    let led = ("probe.plans:pilot/led", true);
    let led = ship(&mut fight, led, [2_000.0, 0.0, 0.0], 180.0)?;
    let player = fight.drive.craft;
    let answers = [
        Says::Fails,
        Says::Plan(Plan {
            plan: 77,
            ..Plan::AS_TOLD
        }),
        Says::Plan(Plan::go([f32::NAN, 0.0, 0.0])),
        Says::Plan(Plan::hold([1.0e9, 0.0, 0.0])),
        // These two are no mistakes: the ship can be gone, and the pilot has no squad.
        Says::Plan(Plan::attack(0x3fff_0000)),
        Says::Plan(Plan::follow()),
    ];
    let mut said = Vec::new();
    for (nth, says) in answers.into_iter().enumerate() {
        // Something has to be there that can be taken away.
        planner.say(Says::Plan(Plan::attack(player.0)));
        fight.wait(0.3);
        let had = pilot(&mut fight, led)?.planned.is_some();
        let before = faults(&mut fight)?.0;
        planner.say(says);
        fight.wait(0.3);
        let (after, last) = faults(&mut fight)?;
        let planned = pilot(&mut fight, led)?.planned;
        if !had || planned.is_some() || (after > before) != (nth < 4) {
            return Err(format!(
                "after {says:?} the plan is {planned:?}, with {} faults, the last one: {last}",
                after - before
            ));
        }
        if after > before {
            said.push(last);
        }
    }
    Ok(said.join(". "))
}

/// One wrong plan makes the whole call fail. The host undoes what the call kept, and the other
/// pilot of the call carries out its orders as well.
fn one_goes_wrong() -> Result<String, String> {
    let planner = Planner::new(MOD);
    let mut fight = space(TICK_MS, &[&planner], &Notes::default())?;
    let led = ("probe.plans:pilot/led", true);
    let ships = [
        ship(&mut fight, led, [2_000.0, 0.0, 0.0], 180.0)?,
        ship(&mut fight, led, [2_000.0, 300.0, 0.0], 180.0)?,
    ];
    let look = |fight: &mut Fight| -> Result<(Option<KvValue>, [bool; 2], u64), String> {
        let planned = [
            pilot(fight, ships[0])?.planned.is_some(),
            pilot(fight, ships[1])?.planned.is_some(),
        ];
        let faults = faults(fight)?.0;
        let cell = fight.drive.universe.cell(CELL).ok_or("no cell")?;
        let kept = cell.sim().mod_kv().get(MOD, KvSync::AuthorityOnly, TICK);
        Ok((kept.cloned(), planned, faults))
    };
    let good = Plan::attack(fight.drive.craft.0);
    planner.say(Says::Keeps(good, good));
    fight.wait(0.1);
    let before = look(&mut fight)?;
    let wrong = Plan {
        plan: 77,
        ..Plan::AS_TOLD
    };
    planner.say(Says::Keeps(wrong, good));
    fight.wait(0.1);
    let after = look(&mut fight)?;
    check(
        before.0.is_some()
            && (before.1, before.2) == ([true; 2], 0)
            && after.0 == before.0
            && after.1 == [false; 2]
            && after.2 > 0,
        format!(
            "The kept tick, whether the two pilots have a plan, and the failed calls are {before:?}, and {after:?} with a wrong plan for the first pilot"
        ),
    )
}

/// Many pilots come in several calls of a tick. When the fuel is used up, the rest keep their
/// plans until the next turn.
fn crowd() -> Result<String, String> {
    let planner = Planner::new(MOD);
    let mut fight = space(TICK_MS, &[&planner], &Notes::default())?;
    let ships = 3 * MOST_PLANS_OF_CALL;
    for nth in 0..ships {
        let at = [
            3_000.0 + 60.0 * (nth % 12) as f32,
            60.0 * (nth / 12) as f32,
            0.0,
        ];
        ship(&mut fight, ("probe.plans:pilot/led", true), at, 180.0)?;
    }
    planner.say(Says::Plan(Plan::hold([4_000.0, 0.0, 0.0])));
    fight.wait(0.1);
    planner.taken();
    let in_a_tick = |fight: &mut Fight| -> Vec<usize> {
        fight.wait(TICK_MS as f32 / 1_000.0);
        planner.taken().iter().map(|(_, rows)| rows.len()).collect()
    };
    let all = in_a_tick(&mut fight);
    planner.say(Says::Costs(MOST_FUEL_OF_CRAFTS / 2));
    let some = in_a_tick(&mut fight);
    let mut with_plan = 0;
    let crafts = fight.drive.snapshot()?.crafts;
    for (_, craft) in &crafts {
        with_plan += usize::from(craft.pilot.is_some_and(|pilot| pilot.planned.is_some()));
    }
    check(
        all == [MOST_PLANS_OF_CALL; 3]
            && some == [MOST_PLANS_OF_CALL; 2]
            && with_plan == MOST_PLANS_OF_CALL,
        format!(
            "{ships} pilots come in calls with {all:?}. When two calls use up the fuel they are {some:?}, and {with_plan} pilots keep their plan"
        ),
    )
}

/// Pilots with a mod's function for choices flee when it says so, in the game and in the quick
/// calculation of fights.
pub(crate) fn chooses(space: &Space) -> Result<(bool, String), String> {
    let mut fight = space.fight()?;
    let mut ships = Vec::new();
    for (nth, name) in ["timid", "plain", "timid", "plain"].into_iter().enumerate() {
        let at = [1_500.0, 150.0 * nth as f32, 0.0];
        ships.push(ship(&mut fight, (&space.pilot(name), true), at, 180.0)?);
    }
    fight.wait(1.0);
    let now = |fight: &mut Fight| -> Result<Vec<Choice>, String> {
        let all = ships.iter().map(|id| Ok(pilot(fight, *id)?.choice));
        all.collect()
    };
    let whole = now(&mut fight)?;
    for id in &ships {
        change_of(&mut fight, *id, |systems| {
            systems.hull = systems.hull * 8 / 10;
        })?;
    }
    fight.wait(0.6);
    let hit = now(&mut fight)?;
    // The same pilots in fights that nobody sees.
    let band = |name| Band {
        ship: COURIER,
        pilot: space.pilot(name).leak(),
        count: 2,
        cargo: Cargo::None,
    };
    let matchup = Matchup {
        name: "timid pilots against plain ones",
        sides: ["timid", "plain"].map(band),
    };
    let fought = quick(&space.catalog, &matchup, 200)?;
    let is_same = fought == quick(&space.catalog, &matchup, 200)?;
    let (fight_on, flee) = (Choice::Fight, Choice::Flee);
    Ok((
        whole == [fight_on; 4]
            && hit == [flee, fight_on, flee, fight_on]
            && fought.fled[0] > 0.8
            && fought.fled[1] == 0.0
            && is_same,
        format!(
            "with whole hulls {whole:?}, and with 80% {hit:?}. In 200 quick fights {:.0}% of the timid ships fled and {:.0}% of the others",
            fought.fled[0] * 100.0,
            fought.fled[1] * 100.0
        ),
    ))
}

/// The same with the native mod, whose function is asked about all pilots at once.
fn chooses_at_once() -> Result<String, String> {
    let notes = Notes::default();
    let (is_right, said) = chooses(&Space::native(&notes)?)?;
    let most = notes.most();
    check(
        is_right && most == 2,
        format!("{said}. A call has {most} pilots"),
    )
}

/// The gunners of a freighter fire at the ship that the policy of the mod picks.
pub(crate) fn picks(space: &Space) -> Result<(bool, String), String> {
    let mut fight = turrets::aboard_of(space.drive()?, 0, 0.0)?;
    let own = fight.drive.craft;
    // Both turrets of the freighter reach to its side.
    let plain = space.pilot("plain");
    let near = ship(&mut fight, (&plain, true), [0.0, 400.0, 0.0], -90.0)?;
    let weak = ship(&mut fight, (&plain, true), [150.0, 700.0, 0.0], -90.0)?;
    for id in [near, weak] {
        waits(&mut fight, id)?;
    }
    change_of(&mut fight, weak, |systems| systems.hull /= 2)?;
    fight.wait(1.5);
    let prey = |fight: &mut Fight| -> Result<Vec<SimId>, String> {
        let state = fight.drive.universe.craft(own).ok_or("no freighter")?;
        let seats: Seats = state.seats.ok_or("no seats")?;
        Ok(seats.0.iter().filter_map(|seat| seat.prey).collect())
    };
    let first = prey(&mut fight)?;
    change_of(&mut fight, near, |systems| systems.hull /= 4)?;
    fight.wait(1.5);
    let second = prey(&mut fight)?;
    Ok((
        first == [weak; 2] && second == [near; 2],
        format!(
            "the near ship is {near:?} and the weak one {weak:?}. The gunners fire at {first:?}, and at {second:?} when the near one is the weakest"
        ),
    ))
}

/// The pilot of `craft` stays where it is and attacks nobody.
pub(crate) fn waits(fight: &mut Fight, craft: SimId) -> Result<(), String> {
    let cell = fight.drive.universe.cell_mut(CELL).ok_or("no cell")?;
    cell.sim_mut().change_craft(craft, |craft| {
        if let (Some(pilot), Some(body)) = (&mut craft.pilot, &craft.body) {
            pilot.order = Order::Hold(body.body.pos);
        }
    });
    Ok(())
}

/// The same with the native mod, whose policy is asked about all gunners at once.
fn picks_at_once() -> Result<String, String> {
    let notes = Notes::default();
    let (is_right, said) = picks(&Space::native(&notes)?)?;
    let most = notes.most();
    check(
        is_right && most == 2,
        format!("{said}. A call has {most} gunners"),
    )
}

/// What a missile did.
#[derive(Debug)]
struct Flown {
    /// How far it came above the ship that fired it.
    climbed: f32,
    /// How many points the target lost.
    damage: i32,
    /// The largest turn in a second, in degrees.
    turned: f32,
    /// When it lost its target, in milliseconds.
    lost_ms: Option<u32>,
}

/// The player fires a missile with a lock at a ship `far` metres ahead.
fn fires(space: &Space, far: f32) -> Result<(Fight, Flown), String> {
    let mut fight = space.fight()?;
    let own = fight.drive.craft;
    let catalog = fight.drive.level.vehicles().clone();
    let cell = (fight.drive.universe.cell_mut(CELL)).ok_or("no cell")?;
    cell.sim_mut().change_craft(own, |craft| {
        for part in craft.systems.iter_mut().flat_map(|own| &mut own.parts) {
            let gun = catalog.gun(part.part);
            part.on |= gun.is_some_and(|gun| gun.shot.record.guidance.is_some());
        }
    });
    let target = fight.target(COURIER, [far, 0.0, 0.0], 90.0, [0.0; 3])?;
    let hull = fight.hull(target)?;
    fight.wait(3.0);
    let launch = Command {
        buttons: buttons::ALT_ATTACK,
        ..Command::default()
    };
    fight.drive.step(launch, None);
    let start = fight.middle()?[2];
    let mut flown = Flown {
        climbed: 0.0,
        damage: 0,
        turned: 0.0,
        lost_ms: None,
    };
    let mut last: Option<[f32; 3]> = None;
    for tick in 0..15 * TICKS_A_SECOND as u32 {
        let snapshot = fight.drive.snapshot()?;
        let missile = (snapshot.crafts.iter())
            .find_map(|(_, craft)| Some((craft.missile?, craft.body?.body)));
        let Some((missile, body)) = missile else {
            break;
        };
        if missile.target.is_none() && flown.lost_ms.is_none() {
            flown.lost_ms = Some(tick * TICK_MS);
        }
        flown.climbed = flown.climbed.max(body.pos.metres_f32()[2] - start);
        if let Some(last) = last {
            let cos = sim_core::math::dot(last, body.vel) / (length(last) * length(body.vel));
            let turned = f64::from(cos.clamp(-1.0, 1.0)).acos().to_degrees() as f32;
            flown.turned = flown.turned.max(turned / TICK_MS as f32 * 1_000.0);
        }
        last = Some(body.vel);
        fight.drive.step(Command::default(), None);
    }
    flown.damage = hull - fight.hull(target)?;
    Ok((fight, flown))
}

/// A missile goes where the guide of the mod says, but it turns no faster than its record allows,
/// and it loses its target when the guide says so.
pub(crate) fn guides(space: &Space) -> Result<(bool, String), String> {
    let (fight, hit) = fires(space, 1_500.0)?;
    let catalog = fight.drive.catalog();
    let shot = catalog.shot(InternId::of("kjk.vehicles:shot/concussion_missile"));
    let turns = shot.and_then(|shot| catalog.guidance(shot));
    let turns = turns.ok_or("no guidance")?.turn_deg_s;
    // A ship that is too far away for the guide. The missile still flies upward then, so it misses.
    let (_, lost) = fires(space, 2_900.0)?;
    Ok((
        hit.climbed > 100.0
            && hit.damage > 0
            && hit.lost_ms.is_none()
            && hit.turned < turns * 1.1
            && lost.lost_ms.is_some_and(|ms| ms.abs_diff(CLIMBS_MS) < 100)
            && lost.damage == 0,
        format!(
            "it climbed {:.0} m, turned with up to {:.0} of {turns:.0} degrees per second and did {} damage. The one with a far target: {lost:?}",
            hit.climbed, hit.turned, hit.damage
        ),
    ))
}

/// A saved game with a guided missile in the air goes on in the same way.
pub(crate) fn guides_after_a_load(space: &Space) -> Result<String, String> {
    let mut fight = space.fight()?;
    let plain = InternId::of(&space.pilot("plain"));
    let mut pilot = CraftPilot::new(plain, factions::HOSTILE_1);
    pilot.target = Some(fight.drive.craft);
    let middle = fight.middle()?;
    // This enemy keeps its launcher.
    let at = [middle[0] + 1_800.0, middle[1], middle[2]];
    put_as(&mut fight.drive, COURIER, at, (180.0, [0.0; 3]), |craft| {
        craft.pilot = Some(pilot);
    })?;
    let in_the_air = |fight: &mut Fight| -> Result<bool, String> {
        let crafts = fight.drive.snapshot()?.crafts;
        Ok(crafts.iter().any(|(_, craft)| craft.missile.is_some()))
    };
    let mut seconds = 0.0;
    while !in_the_air(&mut fight)? {
        fight.wait(0.25);
        seconds += 0.25;
        if seconds > 30.0 {
            return Err("the enemy fired no missile".into());
        }
    }
    let said = goes_on_in(&mut fight.drive, Command::default())?;
    Ok(format!(
        "{said}, with a missile that was fired after {seconds:.1} s"
    ))
}

/// A record that names a function which no mod has is refused, and the message names those that
/// there are.
fn refused() -> Result<String, String> {
    let mut said = Vec::new();
    let wrong = [
        ("probe.plans:pilot/led", "planner"),
        ("probe.plans:pilot/timid", "choices"),
        ("kjk.vehicles:gunner/regular", "policy"),
        ("kjk.vehicles:guidance/seeker", "guide"),
    ];
    let notes = Notes::default();
    for (record, field) in wrong {
        let text = format!(
            "schema = 1\n[[records]]\nrecord = \"{record}\"\n[records.fields]\n{field} = \"probe.plans:nobody\"\n"
        );
        let mut own = Vec::new();
        for (name, text) in records() {
            own.push((
                name.to_string(),
                parse_record_toml(&text, "plans.rec.toml")?,
            ));
        }
        own.push((
            "probe.wrong".to_string(),
            parse_record_toml(&text, "wrong.rec.toml")?,
        ));
        let records = vehicle_builtin::records()?.with(&own)?;
        let models = models_of(EVERY_MS, &notes)?;
        let Err(problems) = vehicle_builtin::catalog(&records, &models) else {
            return Err(format!("the wrong `{field}` was taken"));
        };
        let problems = record::list_problems(&problems);
        if !(problems.contains("probe.plans:nobody") && problems.contains(record)) {
            return Err(format!("the wrong `{field}` gives: {problems}"));
        }
        said.push(problems);
    }
    Ok(said.join(" "))
}

fn with_native(run: impl Fn(&Space) -> Result<String, String>) -> Result<String, String> {
    run(&Space::native(&Notes::default())?)
}

/// The probe group `mods and AI pilots`.
pub fn probes() -> Checks {
    vec![
        ("a planner leads its pilot", plans()),
        ("a plan after a load", goes_on()),
        ("the planners of two mods", two_mods()),
        ("a planner that goes wrong", goes_wrong()),
        ("one wrong plan among good ones", one_goes_wrong()),
        ("more pilots than a call can have", crowd()),
        ("a mod chooses when a pilot flees", chooses_at_once()),
        ("a mod picks the targets of gunners", picks_at_once()),
        (
            "a mod guides a missile",
            with_native(|space| guides(space).and_then(|(is_right, said)| check(is_right, said))),
        ),
        (
            "a guided missile after a load",
            with_native(guides_after_a_load),
        ),
        ("functions that no mod has", refused()),
    ]
}
