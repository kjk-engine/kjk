//! Checks of fights between ships that take the place of a turret fight: how such a fight
//! begins, who comes when, and what the scripts of the module hear at its end.

use std::sync::Arc;

use collision::{BoxWorld, Solid};
use record::parse_record_toml;
use sim::fight_trial;
use sim::minigame::{Follower, Kind, Rules, ShipFight};
use sim::motion::AnimTable;
use sim::probe::{Checks, check};
use sim::{Command, Level, SimWorld, Snapshot, StepReason, TickInput, Universe, WorldConfig};
use sim_core::math::sub;
use sim_core::{CellFrame, GravityField, InternId, Medium, SimId};
use sim_world::craft::{AttachSlot, Contact, CraftState, vehicle_buttons};
use vehicle_api::VehicleCatalog;

use crate::{CELL, PLAYER, TICK_MS, checked, empty_module, length};

/// The module with the turret fight.
const TURRET: &str = "m12ab";

/// A mod with a fight. Two enemies are there from the start, one comes after two seconds,
/// and two friends fly with the player.
const FIGHT: &str = r#"
schema = 1
record = "probe.fight:encounter/ambush"
[fields]
replaces = ["M12ab"]
[fields.ship]
ship = "kjk.vehicles:vehicle/freighter"
at_m = [100.0, 200.0, 300.0]
facing_deg = 90.0
[fields.groups.first]
ship = "kjk.vehicles:vehicle/courier"
pilot = "kjk.vehicles:pilot/regular"
count = 2
at_m = [3000.0, 0.0, 0.0]
[fields.groups.friends]
ship = "kjk.vehicles:vehicle/courier"
pilot = "kjk.vehicles:pilot/regular"
count = 2
side = "ally"
[fields.groups.late]
ship = "kjk.vehicles:loadout/courier_scout"
pilot = "kjk.vehicles:pilot/regular"
at_m = [0.0, 3000.0, 0.0]
after_s = 2.0
"#;

/// A carrier with three ports for fighters, and four fighters that are docked at it. It is 8 km
/// away from the player, and its sensors reach 4 km.
const CARRIER: &str = r#"
schema = 1

[[records]]
record = "probe.fight:vehicle/carrier"
[records.fields]
name = "Carrier"
mass_kg = 5_000_000.0
hull = [{ at = [0.0, 0.0, 0.0], half = [80.0, 12.0, 8.0] }]
hull_points = 50_000
sensors_m = 4_000.0
tuning = { vacuum = "kjk.vehicles:handling/frigate_space" }
[records.fields.seats.pilot]
kind = "pilot"
at = [60.0, 0.0, 0.0]
channels = ["flight"]
[records.fields.hardpoints.bay_1]
order = 0
kinds = ["dock"]
size = 2
at = [40.0, -12.0, 0.0]
turn_deg = [-90.0, 0.0, 0.0]
[records.fields.hardpoints.bay_2]
order = 1
kinds = ["dock"]
size = 2
at = [0.0, -12.0, 0.0]
turn_deg = [-90.0, 0.0, 0.0]
[records.fields.hardpoints.bay_3]
order = 2
kinds = ["dock"]
size = 2
at = [-40.0, -12.0, 0.0]
turn_deg = [-90.0, 0.0, 0.0]

[[records]]
record = "probe.fight:encounter/carrier"
[records.fields]
replaces = ["M12ab"]
[records.fields.ship]
ship = "kjk.vehicles:vehicle/freighter"
[records.fields.groups.carrier]
ship = "probe.fight:vehicle/carrier"
pilot = "kjk.vehicles:pilot/regular"
at_m = [8000.0, 0.0, 0.0]
[records.fields.groups.fighters]
ship = "kjk.vehicles:vehicle/courier"
pilot = "kjk.vehicles:pilot/regular"
count = 4
at_m = [8000.0, 400.0, 0.0]
docked_at = "carrier"
"#;

fn with(text: &str) -> Result<VehicleCatalog, String> {
    let own = parse_record_toml(text, "fight.rec.toml").map_err(|error| error.to_string())?;
    checked(&vehicle_builtin::records()?.with(&[("probe.fight".to_string(), own)])?)
}

/// The turret fight of the game: the player and four enemies.
fn turret_fight() -> Rules {
    let follower = |hp: i32| Follower {
        hp,
        max_hp: hp,
        ..Follower::default()
    };
    Rules {
        player: follower(3_000),
        enemies: vec![follower(100); 4],
        ..Rules::bare(Kind::Turret)
    }
}

/// The module `name` with the vehicles and the fights of `catalog`. As in the area of the game, a
/// wall with the picture of the stars is around the ship of the players. Here it is 700 m ahead.
fn module(
    name: &str,
    minigame: Option<Rules>,
    catalog: &Arc<VehicleCatalog>,
) -> Result<Level, String> {
    let mut module = empty_module()?;
    module.name = name.into();
    let library = sim::probe::library_of([], sim::inventory::Catalog::default());
    let stars = Solid::level([-2_000.0, 900.0, -2_000.0], [2_000.0, 920.0, 2_000.0]);
    let ground = BoxWorld::floor(50.0, 0.0, 1.0).with(stars);
    let level = Level::new(name, Arc::new(ground), Arc::new(AnimTable::stand_in()))
        .with_stage_plugins(Vec::new())
        .with_module(module)
        .with_scripts(library)
        .with_vehicles(Arc::clone(catalog));
    Ok(match minigame {
        Some(rules) => level.with_minigame(rules),
        None => level,
    })
}

/// A world whose player goes from area to area.
struct Story {
    world: SimWorld,
    catalog: Arc<VehicleCatalog>,
    tick: u64,
}

impl Story {
    fn new(text: &str) -> Result<Self, String> {
        let start = Level::arena().with_stage_plugins(Vec::new());
        Ok(Self {
            world: SimWorld::new(WorldConfig::one_seat(), start)
                .map_err(|error| error.to_string())?,
            catalog: Arc::new(with(text)?),
            tick: 0,
        })
    }

    /// The player goes to the module `name`.
    fn go(&mut self, name: &str, minigame: Option<Rules>) -> Result<Snapshot, String> {
        let level = module(name, minigame, &self.catalog)?;
        (self.world.install(level, None)).map_err(|error| error.to_string())
    }

    fn step(&mut self, command: Command) {
        self.tick += 1;
        let mut input = TickInput::default();
        input.insert(PLAYER, command);
        sim::step(
            &mut self.world,
            self.tick,
            &input,
            TICK_MS,
            StepReason::Authority,
        );
    }

    fn run(&mut self, seconds: f32) {
        for _ in 0..(seconds * 1_000.0 / TICK_MS as f32) as u32 {
            self.step(Command::default());
        }
    }

    fn fight(&self) -> Result<&ShipFight, String> {
        let state = self.world.script_state();
        state.ship_fight.as_ref().ok_or("there is no fight".into())
    }

    /// Puts the craft `id` out of action.
    fn disable(&mut self, id: SimId) {
        self.world.change_craft(id, |craft| {
            if let Some(systems) = &mut craft.systems {
                systems.hull = 0;
            }
        });
    }

    /// The enemies by rising number.
    fn enemies(&mut self) -> Vec<SimId> {
        piloted(&self.world.snapshot(), false)
    }
}

fn piloted(snapshot: &Snapshot, party: bool) -> Vec<SimId> {
    (snapshot.crafts.iter())
        .filter(|(_, craft)| craft.pilot.is_some_and(|pilot| pilot.party == party))
        .map(|(id, _)| *id)
        .collect()
}

fn craft(snapshot: &Snapshot, id: SimId) -> Result<&CraftState, String> {
    (snapshot.crafts.iter())
        .find(|(own, _)| *own == id)
        .map(|(_, craft)| craft)
        .ok_or(format!("the craft {} is gone", id.0))
}

/// How many enemies of the turret fight are dead for the scripts.
fn dead(fight: &ShipFight) -> usize {
    let points = fight.hit_points.iter().skip(1);
    points.filter(|points| points.unwrap_or(0) <= 0).count()
}

/// The enemies come from behind the wall with the stars. They fly through it and get close to the
/// ship of the players.
fn come_through_the_stars() -> Result<String, String> {
    let mut story = Story::new(FIGHT)?;
    let installed = story.go(TURRET, Some(turret_fight()))?;
    let player = installed.body(PLAYER).ok_or("there is no player")?.id;
    let on = (craft(&installed, player)?.attached).ok_or("the player sits nowhere")?;
    let mut nearest = f32::INFINITY;
    for _ in 0..40 {
        story.run(1.0);
        let now = story.world.snapshot();
        let place = |id| Some(craft(&now, id).ok()?.body?.body.pos.metres_f32());
        let own = place(on.parent).ok_or("the ship is gone")?;
        for enemy in piloted(&now, false).into_iter().filter_map(place) {
            nearest = nearest.min(length(sub(enemy, own)));
        }
    }
    check(
        nearest < 500.0,
        format!("an enemy came as close as {nearest:.0} m, and the stars are 700 m away"),
    )
}

/// The player sits in the pilot's seat of the freighter at once and can fly it. The area is
/// in space, nobody plays the turret fight, and friends and enemies are where the record
/// says.
fn begins_on_board() -> Result<String, String> {
    let mut story = Story::new(FIGHT)?;
    story.go("before", None)?;
    story.run(0.2);
    let installed = story.go(TURRET, Some(turret_fight()))?;
    let player = installed.body(PLAYER).ok_or("there is no player")?.id;
    let on = (craft(&installed, player)?.attached).ok_or("the player sits nowhere")?;
    let ship = craft(&installed, on.parent)?;
    let class = ship.body.ok_or("the ship has no body")?.class;
    let vehicle = story.catalog.vehicle(class).ok_or("no such vehicle")?;
    let AttachSlot::Seat(nth) = on.slot else {
        return Err("the player is in no seat".into());
    };
    let seat = vehicle.seats[usize::from(nth)].name.clone();
    if installed.minigame.is_some() {
        return Err("the turret fight goes on beside the ships".into());
    }
    story.step(Command::default());
    let began = story.world.snapshot();
    let at = |snapshot: &Snapshot, id: SimId| -> Result<[f32; 3], String> {
        let body = craft(snapshot, id)?.body.ok_or("no body")?;
        Ok(body.body.pos.metres_f32())
    };
    let from = at(&began, on.parent)?;
    let (foes, friends) = (piloted(&began, false), piloted(&began, true));
    let first = foes.first().ok_or("no enemy came")?;
    let way = sub(at(&began, *first)?, from);
    // The ship looks along the Y axis, so 3,000 m ahead is there too.
    let is_ahead = length(sub(way, [0.0, 3_000.0, 0.0])) < 5.0;
    let is_near = (friends.iter())
        .map(|friend| Ok(length(sub(at(&began, *friend)?, from))))
        .collect::<Result<Vec<f32>, String>>()?;
    let level = story.world.level();
    let medium = level.kind().medium();
    // The use key does not let the player out into space.
    story.step(Command {
        buttons: sim::buttons::USE,
        ..Command::default()
    });
    for _ in 0..500 {
        story.step(Command {
            forward: 127,
            extra: u64::from(vehicle_buttons::BOOST),
            ..Command::default()
        });
    }
    let after = story.world.snapshot();
    let still_on = craft(&after, player)?.attached == Some(on);
    let flown = length(sub(at(&after, on.parent)?, from));
    check(
        seat == "pilot"
            && medium == Medium::Vacuum
            && foes.len() == 2
            && friends.len() == 2
            && is_ahead
            && is_near.iter().all(|far| *far < 120.0)
            && still_on
            && flown > 100.0,
        format!(
            "the player has the seat `{seat}` in {medium:?} and flew {flown:.0} m in 4 s. {} enemies are ahead, and {} friends are {is_near:.0?} m away",
            foes.len(),
            friends.len()
        ),
    )
}

/// The third enemy comes after two seconds. Then the enemies go out of action one after the
/// other. The four enemies of the turret fight die in proportion, and the last one of them
/// not before the last ship.
fn enemies_die_in_proportion() -> Result<String, String> {
    let mut story = Story::new(FIGHT)?;
    story.go(TURRET, Some(turret_fight()))?;
    story.run(1.9);
    let at_first = story.enemies().len();
    story.run(0.2);
    let enemies = story.enemies();
    let mut died = vec![dead(story.fight()?)];
    for enemy in &enemies {
        story.disable(*enemy);
        story.run(0.1);
        died.push(dead(story.fight()?));
    }
    // The fight is won. What happens to the ship afterwards is no loss.
    let ship = story.fight()?.ship.ok_or("the fight has no ship")?;
    story.disable(ship);
    story.run(0.1);
    let is_lost = story.fight()?.is_lost();
    check(
        at_first == 2 && enemies.len() == 3 && died == [0, 1, 2, 4] && !is_lost,
        format!(
            "{at_first} enemies at first and {} after two seconds. After each ship {died:?} of 4 enemies were dead",
            enemies.len()
        ),
    )
}

/// The ship of the player is out of action, so the turret fight is lost. No enemy of it
/// dies any more.
fn lost_with_the_ship() -> Result<String, String> {
    let mut story = Story::new(FIGHT)?;
    story.go(TURRET, Some(turret_fight()))?;
    story.run(0.5);
    let ship = story.fight()?.ship.ok_or("the fight has no ship")?;
    story.disable(ship);
    story.run(0.1);
    let is_lost = story.fight()?.is_lost();
    for enemy in story.enemies() {
        story.disable(enemy);
    }
    story.run(0.1);
    let died = dead(story.fight()?);
    check(
        is_lost && died == 0,
        format!("lost: {is_lost}, and {died} enemies died afterwards"),
    )
}

/// The player goes on to the next area on foot. When the player comes back, the fight begins
/// anew. A module with another name has no such fight, and neither has a race.
fn begins_anew() -> Result<String, String> {
    let mut story = Story::new(FIGHT)?;
    story.go(TURRET, Some(turret_fight()))?;
    story.run(0.5);
    for enemy in story.enemies() {
        story.disable(enemy);
    }
    story.run(0.1);
    let next = story.go("after", None)?;
    story.run(0.5);
    let on_foot = next.crafts.is_empty() && story.fight().is_err();
    let stands = story.world.snapshot();
    let height = stands.body(PLAYER).ok_or("there is no player")?.position[2];
    let again = story.go(TURRET, Some(turret_fight()))?;
    story.step(Command::default());
    let (crafts, foes) = (again.crafts.len(), story.enemies().len());
    let died = dead(story.fight()?);
    let elsewhere = story.go("m12aa", Some(turret_fight()))?.minigame.is_some();
    let race = story.go(TURRET, Some(Rules::bare(Kind::Swoop)))?;
    let races = race.minigame.is_some() && race.crafts.is_empty();
    check(
        on_foot && height < 2.0 && crafts == 2 && foes == 2 && died == 0 && elsewhere && races,
        format!(
            "on foot afterwards: {on_foot}, {height:.2} m high. The second time {foes} enemies fight and {died} are dead. The turret fight of another module: {elsewhere}, a race: {races}"
        ),
    )
}

/// Three of the four fighters begin in the ports of the carrier, and they wait there while no
/// enemy is near. When the ship of the player comes close, the carrier lets one of them go every
/// three seconds, the one in the first port first.
fn carrier_launches() -> Result<String, String> {
    let mut story = Story::new(CARRIER)?;
    story.go(TURRET, Some(turret_fight()))?;
    story.run(0.1);
    // The ports with a ship, by the number of the hardpoint.
    let ports = |story: &mut Story| -> Vec<u8> {
        let snapshot = story.world.snapshot();
        let bodies = snapshot.crafts.iter().filter_map(|(_, craft)| craft.body);
        let mut ports: Vec<u8> = bodies
            .filter_map(|body| match body.contact {
                Contact::Docked(_, port) => Some(port),
                _ => None,
            })
            .collect();
        ports.sort_unstable();
        ports
    };
    let at_first = ports(&mut story);
    story.run(7.0);
    let waiting = ports(&mut story);
    let class = InternId::of("probe.fight:vehicle/carrier");
    let snapshot = story.world.snapshot();
    let mut bodies = snapshot.crafts.iter().filter_map(|(_, craft)| craft.body);
    let carrier = (bodies.find(|body| body.class == class)).ok_or("no carrier")?;
    let ship = story.fight()?.ship.ok_or("the fight has no ship")?;
    story.world.change_craft(ship, |craft| {
        if let (Some(body), Some(systems)) = (&mut craft.body, &mut craft.systems) {
            let near = carrier.body.pos.past([0.0, 0.0, 2_000.0]);
            body.body.pos = near.unwrap_or(body.body.pos);
            // It must not break in this time.
            systems.hull = 1_000_000;
        }
    });
    let (mut before, mut left, mut seconds) = (waiting.clone(), Vec::new(), 0.0_f32);
    while seconds < 12.0 && !before.is_empty() {
        story.run(0.1);
        seconds += 0.1;
        let now = ports(&mut story);
        let gone = before.iter().filter(|port| !now.contains(port));
        left.extend(gone.map(|port| (*port, seconds)));
        before = now;
    }
    let order: Vec<u8> = left.iter().map(|(port, _)| *port).collect();
    let every_3_s = (left.windows(2)).all(|both| (both[1].1 - both[0].1 - 3.0).abs() < 0.25);
    check(
        at_first == [0, 1, 2] && waiting == at_first && order == at_first && every_3_s,
        format!(
            "ships in the ports {at_first:?}, after 7 s without an enemy {waiting:?}. With an enemy at 2 km they left as (port, seconds) {left:.1?}"
        ),
    )
}

/// A group cannot be docked at ships that have no port for it, or that are on the other side.
fn wrong_carriers() -> Result<String, String> {
    let wrong = [
        ("docked_at = \"carrier\"", "docked_at = \"nobody\""),
        ("docked_at = \"carrier\"", "docked_at = \"fighters\""),
        (
            "docked_at = \"carrier\"",
            "docked_at = \"carrier\"\nafter_s = 5.0",
        ),
        (
            "docked_at = \"carrier\"",
            "docked_at = \"carrier\"\nside = \"ally\"",
        ),
        ("kinds = [\"dock\"]", "kinds = [\"weapon\"]"),
    ];
    let mut told = Vec::new();
    for (from, to) in wrong {
        let said = with(&CARRIER.replace(from, to))
            .err()
            .unwrap_or_else(String::new);
        if !said.contains("groups.fighters.docked_at") {
            return Err(format!("`{to}` gives the message: {said}"));
        }
        told.push(said);
    }
    Ok(told.join(" "))
}

/// Each mistake in a fight has a message with the field that is wrong.
fn mistakes() -> Result<String, String> {
    let wrong = [
        ("replaces = [\"M12ab\"]", "replaces = []", "replaces"),
        (
            "ship = \"kjk.vehicles:vehicle/freighter\"",
            "ship = \"kjk.vehicles:vehicle/freight\"",
            "ship.ship",
        ),
        (
            "ship = \"kjk.vehicles:vehicle/freighter\"",
            "ship = \"kjk.vehicles:vehicle/speeder_bike\"",
            "ship.ship",
        ),
        (
            "facing_deg = 90.0",
            "facing_deg = 90.0\nseat = \"cook\"",
            "ship.seat",
        ),
        ("count = 2\nat_m", "count = 0\nat_m", "groups.first.count"),
        ("after_s = 2.0", "after_s = -1.0", "groups.late.after_s"),
        (
            "after_s = 2.0",
            "formation = \"kjk.vehicles:formation/none\"",
            "groups.late.formation",
        ),
        (
            "pilot = \"kjk.vehicles:pilot/regular\"\nat_m",
            "pilot = \"kjk.vehicles:pilot/nobody\"\nat_m",
            "groups.late.pilot",
        ),
    ];
    let mut missed = Vec::new();
    for (from, to, field) in wrong {
        if !FIGHT.contains(from) {
            return Err(format!("the record has no `{from}`"));
        }
        let said = with(&FIGHT.replacen(from, to, 1))
            .err()
            .unwrap_or_else(String::new);
        if !said.contains(field) {
            missed.push(format!("{field}: {said}"));
        }
    }
    let friends_only = FIGHT.replace("side = \"ally\"\n", "").replace(
        "\npilot = \"kjk.vehicles:pilot/regular\"",
        "\npilot = \"kjk.vehicles:pilot/regular\"\nside = \"ally\"",
    );
    let said = with(&friends_only).err().unwrap_or_else(String::new);
    if !said.contains("no group of enemies") {
        missed.push(format!("friends only: {said}"));
    }
    check(
        missed.is_empty(),
        format!(
            "{} mistakes, without a clear message: {missed:?}",
            wrong.len() + 1
        ),
    )
}

/// In a campaign with flights each area is a cell, and the host says only where its frame is.
/// The ships of a fight are in space there too.
fn in_a_campaign() -> Result<String, String> {
    let catalog = Arc::new(with(FIGHT)?);
    let physics = |minigame: Option<Rules>| -> Result<(GravityField, Medium), String> {
        let level = module(TURRET, minigame, &catalog)?;
        let universe = Universe::new_multi_cell(
            3,
            CELL,
            CellFrame::root(CELL),
            WorldConfig::one_seat(),
            level,
        )
        .map_err(|error| error.to_string())?;
        let frame = universe.frames().get(&CELL).ok_or("the cell is gone")?;
        Ok((frame.gravity, frame.medium))
    };
    let (fight, usual) = (physics(Some(turret_fight()))?, physics(None)?);
    check(
        fight == (GravityField::ZeroG, Medium::Vacuum)
            && usual == (GravityField::NORMAL, Medium::Air),
        format!("the cell of the fight has {fight:?}, and the same area without a fight {usual:?}"),
    )
}

/// `kjk mod fight` plays a fight without a player. The same number gives the same fight,
/// and the ship flies, fires and is hit.
fn tried() -> Result<String, String> {
    let catalog = Arc::new(with(FIGHT)?);
    let fight = (catalog.encounters().next()).ok_or("there is no fight")?;
    let run = |seed: u64| fight_trial::run(&catalog, fight, seed, 60);
    let (first, again, other) = (run(1)?, run(1)?, run(2)?);
    let is_fought = !first.downed_s.is_empty() || first.taken > 0;
    check(
        first == again && first != other && is_fought,
        format!(
            "first {first:?}, again the same: {}, with another number {other:?}",
            first == again
        ),
    )
}

pub fn probes() -> Checks {
    vec![
        ("the fight begins on board of the ship", begins_on_board()),
        (
            "a fight in a campaign with flights is in space",
            in_a_campaign(),
        ),
        (
            "enemies of the turret fight die with the ships",
            enemies_die_in_proportion(),
        ),
        ("the fight is lost with the ship", lost_with_the_ship()),
        ("the fight begins anew each time", begins_anew()),
        (
            "a carrier launches its fighters in turn",
            carrier_launches(),
        ),
        ("a wrong carrier is named", wrong_carriers()),
        ("mistakes in a fight are named", mistakes()),
        ("a fight can be played without a player", tried()),
        (
            "enemies fly through the stars around the area",
            come_through_the_stars(),
        ),
    ]
}
