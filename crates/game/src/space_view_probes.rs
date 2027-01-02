//! Checks of the sky around a ship that is seen through a doorway. They use the star systems of
//! KOTOR, and they do not need the game.

use sim::probe::{Checks, check};
use sim::{CellId, DetQuat, RigidXform};

use super::*;
use crate::active_scenes::CellRenderState;
use crate::doorways::SeenDoorway;
use crate::space_sky::Look;
use space_api::records::BodyKind;

/// The cell of the ship's room.
const ROOM: CellId = CellId(7);

/// The length of a frame, in seconds.
const FRAME: f32 = 1.0 / 60.0;

/// A place 150 m outside of the hull of a station with an area. Nobody sees the light of a station
/// that they are nearer to than its hull reaches.
fn beside_a_station(universe: &UniverseCatalog) -> Result<InGalaxy, String> {
    let mut sites = universe.sites();
    let station = sites.find(|site| universe.station(site.of).is_some());
    let station = station.ok_or("no station has an area")?.of;
    let reach_m = universe.station(station).map_or(0.0, |known| known.reach_m);
    let system = universe.place(station).ok_or("there is no station")?.system;
    let mut at_mm = (universe.place_mm(station, 0)).ok_or("the station is nowhere")?;
    at_mm[0] += 150_000 + (reach_m * 1e3) as i64;
    Ok(InGalaxy {
        spot: Some(Spot::In { system, at_mm }),
        rot: DetQuat::IDENTITY,
        galaxy_ms: 0,
    })
}

/// The scene of a room at `at`, hidden behind a doorway. `is_ship` says whether it is in a ship.
fn hidden(universe: &UniverseCatalog, at: &InGalaxy, is_ship: bool) -> (ActiveScenes, RenderCell) {
    let mut scenes = ActiveScenes::default();
    let cell = scenes.allocate_cell(None);
    let mut scene = scene("room", universe, Some(at));
    scene.windowed = is_ship;
    scenes.mount_hidden(cell, None, Box::new(scene), [0; 3]);
    if let Some(entry) = scenes.entry_mut(cell) {
        (entry.sim_cell, entry.state) = (Some(ROOM), CellRenderState::ResidentHidden);
    }
    (scenes, cell)
}

/// A doorway into the room, which is turned to the side in the cell of the player.
fn doorway() -> SeenDoorways {
    let half = std::f64::consts::FRAC_1_SQRT_2;
    SeenDoorways(vec![SeenDoorway {
        portal: 1,
        cell: ROOM,
        way: RigidXform {
            from: DetQuat::about([0.0, 0.0, 1.0], half, half),
            ..RigidXform::by_mm([7_000, -3_000, 1_000])
        },
        at: default(),
        half: Vec2::ONE,
    }])
}

/// A player steps out of a docked ship into the area at the port, and looks back. The bodies, the
/// star and its light are at the same places outside of the ship's windows as before. The station
/// is not among the bodies, because the ship is at its port.
fn steps_out(universe: &Arc<UniverseCatalog>) -> Result<String, String> {
    let at = beside_a_station(universe)?;
    let (scenes, cell) = hidden(universe, &at, true);
    let entry = scenes.entry(cell).ok_or("the room is gone")?;
    let mut images = Assets::<Image>::default();
    let (mut skies, mut boxes) = (Skies::default(), SkyBodies::default());
    let turn = Quat::from_rotation_z(0.7) * Quat::from_rotation_x(0.3);
    let sky = skies.0.entry(cell).or_insert_with(|| CellSky::of(entry));
    let sun = sky.follow((entry, "room"), universe, (at, false, FRAME), &mut images);
    sky.turn = turn;
    let (star, _) = turned(sun, turn);
    let before = sky.bodies.shown(turn);

    let beside = Beside {
        own: None,
        joined: None,
        scenes: &scenes,
        universe,
    };
    let doorways = doorway();
    let to = (&mut skies, &mut boxes);
    let seen = beside.skies(&doorways, to, FRAME, &mut images);
    let [behind] = &seen[..] else {
        return Err(format!("there are {} skies behind the doorway", seen.len()));
    };
    let way = ship_inside::quat(doorways.0[0].way.rotation());
    let is_station = |look: &Look| matches!(look, Look::Station { .. });
    let wanted: Vec<_> = before.iter().filter(|b| !is_station(&b.look)).collect();
    let planets = behind.bodies.iter().filter(|b| !is_station(&b.look));
    let off = wanted.iter().zip(planets.clone()).map(|(was, is)| {
        let is_same = was.id == is.id;
        let off = (way * was.look.place().0).distance(is.look.place().0);
        if is_same { off } else { f32::INFINITY }
    });
    let off = off.fold(0.0, f32::max);
    let near = before.first().is_some_and(|body| is_station(&body.look));
    let still_near =
        (behind.bodies.first()).is_some_and(|body| Some(body.id) == before.first().map(|b| b.id));
    let stars = star.zip(behind.star);
    let star_off = stars.map(|((was, _), (is, _))| (way * was).distance(is));
    let light = behind.light.position_radius.truncate().normalize_or_zero();
    let light_off = star.map(|(was, _)| (game_to_bevy() * (way * was)).distance(light));
    let turned = boxes.0.get(&format!("room{}", asset_ja::sky::SUFFIX));
    let box_off = turned.map(|box_| box_.rotation.angle_between(turn));
    let is_small = |off: Option<f32>| off.is_some_and(|off| off < 1e-3);
    check(
        !wanted.is_empty()
            && planets.count() == wanted.len()
            && off < 1e-3
            && near
            && !still_near
            && [star_off, light_off, box_off].into_iter().all(is_small),
        format!(
            "{} bodies are off by {off} at most, the star by {star_off:?}, its light by {light_off:?} and the box of the stars by {box_off:?} radians. The station of the port was in the sky of the ship: {near}, and is still there: {still_near}",
            wanted.len()
        ),
    )
}

/// The cell of a ship gets other axes when the ship has risen from an area. The bodies turn with
/// the stars in the same frame. They do not glide to their new places.
fn turns_with_the_stars(universe: &Arc<UniverseCatalog>) -> Result<String, String> {
    let first = beside_a_station(universe)?;
    let half = std::f64::consts::FRAC_1_SQRT_2;
    let second = InGalaxy {
        rot: DetQuat::about([0.0, 0.0, 1.0], half, half),
        ..first
    };
    let (scenes, cell) = hidden(universe, &first, true);
    let entry = scenes.entry(cell).ok_or("the room is gone")?;
    let mut images = Assets::<Image>::default();
    let mut sky = CellSky::of(entry);
    let mut ways = [first, second].map(|at| {
        sky.follow((entry, "room"), universe, (at, false, FRAME), &mut images);
        let shown = sky.bodies.shown(Quat::IDENTITY);
        let ways = shown.iter().map(|body| (body.id, body.look.place().0));
        ways.collect::<BTreeMap<_, _>>()
    });
    let wanted: BTreeMap<_, _> = (space_bodies::seen(universe, &second).iter())
        .map(|body| (body.id, body.look.place().0))
        .collect();
    let mut most = |nth: usize| {
        let ways = std::mem::take(&mut ways[nth]);
        let off = wanted.iter().map(|(id, way)| {
            let is = ways.get(id);
            is.map_or(f32::INFINITY, |is| is.distance(*way))
        });
        off.fold(0.0, f32::max)
    };
    let (before, after) = (most(0), most(1));
    check(
        wanted.len() > 1 && before > 0.5 && after < 1e-3,
        format!(
            "{} bodies are off by {before:.3} at most before the turn, and by {after:.6} in the frame after it",
            wanted.len()
        ),
    )
}

/// An area behind a doorway has its own sky, and no body of space is around it.
fn no_space_around_an_area(universe: &Arc<UniverseCatalog>) -> Result<String, String> {
    let at = beside_a_station(universe)?;
    let (scenes, _) = hidden(universe, &at, false);
    let beside = Beside {
        own: None,
        joined: None,
        scenes: &scenes,
        universe,
    };
    let to = (&mut Skies::default(), &mut SkyBodies::default());
    let seen = beside.skies(&doorway(), to, FRAME, &mut Assets::default());
    check(
        seen.is_empty(),
        format!("there are {} skies behind the doorway", seen.len()),
    )
}

/// A planet and a moon whose records name no look are darker than white, because white ground in
/// the light of a star is too bright. A star without a look stays white.
fn plain_bodies(universe: &Arc<UniverseCatalog>) -> Result<String, String> {
    let brightest = |kind| {
        let mut bodies = universe
            .places()
            .filter_map(|place| universe.body(place.id));
        let body = bodies.find(|body| body.record.kind == kind);
        let mut record = body.ok_or("a kind of body is missing")?.record.clone();
        record.look = None;
        let look = crate::space_sky::look_of_body(universe, &record);
        let colors = look.color.into_iter().chain(look.second_color);
        Ok::<f32, String>(colors.fold(0.0, f32::max))
    };
    let [planet, moon] = [brightest(BodyKind::Planet)?, brightest(BodyKind::Moon)?];
    let star = brightest(BodyKind::Star)?;
    check(
        planet < 0.6 && moon < 0.6 && star == 1.0,
        format!(
            "the brightest colour of a planet is {planet}, of a moon {moon} and of a star {star}"
        ),
    )
}

pub fn probes() -> Checks {
    let of = |probe: fn(&Arc<UniverseCatalog>) -> Result<String, String>| {
        probe(&Arc::new(vehicle_fixtures::systems::kotor()?))
    };
    vec![
        (
            "the sky outside of a docked ship stays when the player steps out",
            of(steps_out),
        ),
        (
            "the bodies in the sky turn together with the stars",
            of(turns_with_the_stars),
        ),
        (
            "an area behind a doorway has no space around it",
            of(no_space_around_an_area),
        ),
        ("a planet without a look is grey rock", of(plain_bodies)),
    ]
}
