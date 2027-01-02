//! Checks of the lines that name a key for a vehicle nearby. The simulation is the game's own, and
//! a project has changed its rules.

use std::sync::Arc;

use bevy::camera::{CameraProjection, RenderTargetInfo};
use bevy::ecs::system::RunSystemOnce;
use kjk_game::hud_api::{CombatModeIds, DrawnCraft, PlayViewDrawn};
use kjk_game::ship_inside::{view_from_room, view_in_area};
use sim::hooks::SimModeSpec;
use sim::probe::{Checks, check};
use sim::target::Choice;
use sim::{Command, CraftAtPort, Presented, RuleBook, Seat, notice::Notice};
use ui::screens::combat_options::CONTROLS_PRESET_KEY;
use vehicle_fixtures::Drive;
use vehicle_fixtures::docks::{GAP_M, Voyage};
use vehicle_fixtures::{forced, on_foot, port_crews};

use super::*;
use crate::VehicleHudPlugin;

fn scene(level: Level) -> SceneSwap {
    SceneSwap {
        generation: 1,
        session_generation: 1,
        cell_rev: 0,
        body: None,
        level,
        scene: false,
        resolver: None,
        step: None,
    }
}

/// The line at the bike that stands beside the player, and whether the simulation lets the player
/// get on it, when characters reach vehicles that are `reach` metres away. `sees` puts what the
/// player sees apart from the bike into the game.
fn at_the_bike(
    reach: f32,
    sees: impl FnOnce(&mut World),
) -> Result<(Option<String>, bool), String> {
    let mut drive = Drive::bike()?;
    let book = drive.change_rules(|book| book.vehicles.seats.reach_m = reach)?;
    drive.step(Command::default(), None);
    let now = Arc::new(drive.snapshot()?);

    let mut world = World::new();
    world.insert_resource(PresentedSnapshot(Presented::shared(now), Vec::new()));
    world.insert_resource(OwnSeat(Seat(0)));
    world.insert_resource(ActiveRules(book));
    world.insert_resource(scene(drive.level().clone()));
    world.spawn(Screen);
    sees(&mut world);
    let done = world.run_system_once(enter);
    done.map_err(|error| error.to_string())?;
    let mut lines = world.query_filtered::<&Text, With<EnterLine>>();
    let line = lines.iter(&world).next().map(|text| text.0.clone());

    let vehicle = drive.vehicle();
    drive.step(
        Command::default(),
        Some(Action::EnterSeat { vehicle, seat: 0 }),
    );
    let is_refused = drive.notices().contains(&Notice::OutOfReach);
    Ok((line, !is_refused))
}

/// The line is there when the character can get on the bike, and only then.
fn seat_in_reach() -> Result<String, String> {
    let (near, gets_on) = at_the_bike(3.0, |_| ())?;
    let (far, still_gets_on) = at_the_bike(0.5, |_| ())?;
    check(
        near.is_some() && gets_on && far.is_none() && !still_gets_on,
        format!(
            "with a reach of 3 m the line is {near:?}. With a reach of 0.5 m it is {far:?}, and the simulation refuses the bike"
        ),
    )
}

/// Somebody presses the key at a bike whose seat is locked or taken. There is no line with a key, and
/// the display says why. Nobody presses the key farther away, so nothing is said there.
fn why_not() -> Result<String, String> {
    let said = |shut: bool, reach: f32| {
        let mut drive = Drive::bike()?;
        let book = drive.change_rules(|book| book.vehicles.seats.reach_m = reach)?;
        drive.step(Command::default(), None);
        let mut now = drive.snapshot()?;
        let seats = now
            .crafts
            .iter_mut()
            .filter_map(|(_, bike)| bike.seats.as_mut());
        for seat in seats.flat_map(|seats| &mut seats.0) {
            match shut {
                true => seat.shut = Some(true),
                false => seat.occupant = Some(SimId(9_999)),
            }
        }
        let mut world = World::new();
        world.insert_resource(PresentedSnapshot(
            Presented::shared(Arc::new(now)),
            Vec::new(),
        ));
        world.insert_resource(OwnSeat(Seat(0)));
        world.insert_resource(ActiveRules(book));
        world.insert_resource(scene(drive.level().clone()));
        world.init_resource::<VehicleUse>();
        let mut keys = Actions::default();
        keys.set_pressed(KeyAction::Use);
        world.insert_resource(keys);
        world.spawn((Screen, children![Slot::Message]));
        let failed = |error: bevy::ecs::system::RunSystemError| error.to_string();
        world.run_system_once(enter).map_err(failed)?;
        world.run_system_once(messages).map_err(failed)?;
        let mut keys = world.query_filtered::<&Text, With<EnterLine>>();
        let mut lines = world.query_filtered::<&Text, With<MessageLine>>();
        let key = keys.iter(&world).next().map(|text| text.0.clone());
        let line = lines.iter(&world).next().map(|text| text.0.clone());
        Ok::<_, String>((key, line))
    };
    let (locked, taken, far) = (said(true, 3.0)?, said(false, 3.0)?, said(true, 0.5)?);
    let has = |(key, line): &(Option<String>, Option<String>), words: &str| {
        key.is_none() && line.as_ref().is_some_and(|line| line.contains(words))
    };
    check(
        has(&locked, "locked") && has(&taken, "taken") && far == (None, None),
        format!(
            "(the line with the key, what the display says) at a locked bike: {locked:?}, at a bike with a rider: {taken:?}, too far away: {far:?}"
        ),
    )
}

/// A character steers a droid from where it stands, so the line does not say that it enters it.
fn steers_from_afar() -> Result<String, String> {
    let mut drive = vehicle_fixtures::emplacements::beside(5.0)?;
    let now = Arc::new(drive.snapshot()?);
    let mut world = World::new();
    world.insert_resource(PresentedSnapshot(Presented::shared(now), Vec::new()));
    world.insert_resource(OwnSeat(Seat(0)));
    world.insert_resource(scene(drive.level().clone()));
    world.spawn(Screen);
    let done = world.run_system_once(enter);
    done.map_err(|error| error.to_string())?;
    let mut lines = world.query_filtered::<&Text, With<EnterLine>>();
    let line = lines.iter(&world).next().map(|text| text.0.clone());
    check(
        line.as_ref()
            .is_some_and(|line| line.contains(": Steer the ")),
        format!("the line at the droid is {line:?}"),
    )
}

/// A pilot searches a wreck, and it disappears. The pilot reads what was in it, or that it was empty.
/// When the host sent words of its own, the pilot reads only those.
fn wreck_is_searched() -> Result<String, String> {
    let (level, before, after) = vehicle_fixtures::objects::at_a_wreck()?;
    let player = before.standing(Seat(0)).ok_or("there is no player")?.id;
    let reads = |credits: i32, says: Option<&str>| {
        let mut world = World::new();
        let shown =
            |now: &Arc<Snapshot>| PresentedSnapshot(Presented::shared(Arc::clone(now)), Vec::new());
        world.insert_resource(shown(&before));
        world.insert_resource(OwnSeat(Seat(0)));
        world.insert_resource(scene(level.clone()));
        world.insert_resource(VehicleUse::of(&before, level.vehicles(), player).at_object());
        world.init_resource::<Time>();
        let mut now = Snapshot::clone(&after);
        Arc::make_mut(&mut now.goods).gold += credits;
        let frame =
            |world: &mut World| (world.run_system_cached(found)).map_err(|error| error.to_string());
        frame(&mut world)?;
        world.insert_resource(shown(&Arc::new(now)));
        if let Some(says) = says {
            let mut used = world.resource_mut::<VehicleUse>();
            used.says.tell(says);
        }
        let mut time = world.resource_mut::<Time>();
        time.advance_by(std::time::Duration::from_secs_f32(FOUND_S + 0.1));
        frame(&mut world)?;
        Ok::<_, String>(world.resource::<VehicleUse>().says.words())
    };
    let (empty, credits) = (reads(0, None)?, reads(120, None)?);
    let own = reads(120, Some("A mod says this."))?;
    check(
        empty.as_deref() == Some("The Wreck was empty.")
            && credits.as_deref() == Some("You found this in the Wreck: 120 credits")
            && own.as_deref() == Some("A mod says this."),
        format!(
            "after an empty wreck the pilot reads {empty:?}, after one with 120 credits {credits:?}, and with words of a mod {own:?}"
        ),
    )
}

/// Somebody whom the player could talk to is the target. Under the crosshair, the use key talks
/// to them. KOTOR's controls select somebody far away without the player, so the line about the
/// bike has to be there all the same.
fn seat_beside_a_target() -> Result<String, String> {
    let line = |caps: ModeCaps| {
        let (line, _) = at_the_bike(3.0, |world| {
            let mode = SimModeSpec {
                mod_index: 0,
                caps,
                ground_nav: false,
                switchable: false,
            };
            let modes = ActiveModeCapabilities::of(&[mode], &[], &CombatModeIds::default());
            world.insert_resource(modes);
            let mut targeted = Targeted::default();
            targeted.object = Some(0);
            targeted.choices = vec![Choice::Talk];
            world.insert_resource(targeted);
        })?;
        Ok::<_, String>(line)
    };
    let (crosshair, kotor) = (line(ModeCaps::default())?, line(ModeCaps::KOTOR_CONTROLS)?);
    check(
        crosshair.is_none() && kotor.is_some(),
        format!(
            "with somebody under the crosshair the line is {crosshair:?}. With somebody selected by KOTOR's controls it is {kotor:?}"
        ),
    )
}

/// What the use key does with KOTOR's controls beside a bike, while the game itself selects
/// somebody whom the player can talk to and who stands `ahead_m` metres in front of the player.
/// `preset` is the option for the controls of this mode. The line about the bike, whether somebody
/// is selected, and what the key asks for. Somebody who `follows` is a companion of the player.
fn use_beside_somebody(
    ahead_m: f32,
    preset: &str,
    follows: bool,
) -> Result<(Option<String>, bool, Vec<Action>), String> {
    let mut drive = on_foot::beside_a_talker([ahead_m, 0.0, 0.0])?;
    drive.step(Command::default(), None);
    let mut now = drive.snapshot()?;
    if follows {
        let mut entities = now.entities.iter_mut();
        let one = entities.find(|entity| matches!(entity.kind, sim::Kind::Object(..)));
        let fighter = one.and_then(|entity| entity.fighter.as_mut());
        fighter.ok_or("nobody can follow")?.mind.leader = Some(Seat(0));
    }
    let now = Arc::new(now);
    let mode = SimModeSpec {
        mod_index: 0,
        caps: ModeCaps::KOTOR_CONTROLS,
        ground_nav: false,
        switchable: false,
    };
    let modes = ActiveModeCapabilities::of(&[mode], &[], &CombatModeIds::default());
    let mut app = App::new();
    kjk_game::target_view::add_target_alone(&mut app);
    app.insert_resource(PresentedSnapshot(Presented::shared(now), Vec::new()))
        .insert_resource(OwnSeat(Seat(0)))
        .insert_resource(scene(drive.level().clone()))
        .insert_resource(modes)
        .init_resource::<VehicleUse>()
        .init_resource::<Actions>()
        .add_systems(Update, enter);
    app.world_mut().spawn(Screen);
    let options = &mut app.world_mut().resource_mut::<Ui>().vm.settings;
    options.insert(CONTROLS_PRESET_KEY.into(), preset.into());
    // The first frame finds the target, and the line of the next one follows it.
    app.update();
    app.update();
    let world = app.world_mut();
    let mut lines = world.query_filtered::<(&Text, &Visibility), With<EnterLine>>();
    let line = (lines.iter(world))
        .find(|(_, shown)| **shown != Visibility::Hidden)
        .map(|(text, _)| text.0.clone());
    let is_selected = world.resource::<Targeted>().object.is_some();
    world.resource_mut::<Actions>().set_pressed(KeyAction::Use);
    app.update();
    let asked = std::mem::take(&mut app.world_mut().resource_mut::<Outgoing>().0);
    Ok((line, is_selected, asked))
}

/// With KOTOR's controls the use key talks to somebody who stands beside the player, also when a
/// bike is within reach. When they stand too far away for a talk, the key gets the player on the
/// bike. It also does so with the Classic KOTOR controls preset, where the key E of the keyboard
/// only steps from target to target. A companion who follows the player nearly always stands close
/// enough for a talk. So the key gets the player on the bike there too.
fn target_in_reach() -> Result<String, String> {
    let near = use_beside_somebody(1.2, "modern", false)?;
    let far = use_beside_somebody(6.0, "modern", false)?;
    let steps = use_beside_somebody(1.2, "classic", false)?;
    let companion = use_beside_somebody(1.2, "modern", true)?;
    let talks = |asked: &[Action]| {
        let verb = sim::action::Verb::Talk;
        matches!(asked, [Action::Use { verb: own, .. }] if *own == verb)
    };
    let rides = |asked: &[Action]| matches!(asked, [Action::EnterSeat { seat: 0, .. }]);
    check(
        near.0.is_none()
            && talks(&near.2)
            && [&far, &steps, &companion]
                .iter()
                .all(|(line, _, asked)| line.is_some() && rides(asked))
            && [near.1, far.1, steps.1, companion.1] == [true; 4],
        format!(
            "(the line about the bike, whether somebody is selected, what the key asks for) with somebody 1.2 m away: {near:?}, with somebody 6 m away: {far:?}, with somebody 1.2 m away and the Classic KOTOR controls preset: {steps:?}, with a companion 1.2 m away: {companion:?}"
        ),
    )
}

/// The line about a seat, and what the key asks for, in the game of `who`. `own` is what this game
/// has of the world, `here` is the snapshot of the cell with the character, and `level` is its level.
/// Characters reach seats that are `reach` metres away.
fn key_of(
    own: OwnView,
    (who, here): (Seat, &Arc<Snapshot>),
    level: &Level,
    reach: f32,
) -> Result<(Option<String>, Vec<Action>), String> {
    let mut book = RuleBook::defaults();
    book.vehicles.seats.reach_m = reach;
    let mut world = World::new();
    world.insert_resource(PresentedSnapshot(
        Presented::shared(Arc::clone(here)),
        Vec::new(),
    ));
    world.insert_resource(OwnSeat(who));
    world.insert_resource(ActiveRules(Arc::new(book)));
    world.insert_resource(own);
    world.insert_resource(Outgoing::default());
    let mut keys = Actions::default();
    keys.set_pressed(KeyAction::Use);
    world.insert_resource(keys);
    world.insert_resource(scene(level.clone()));
    world.spawn(Screen);
    let done = world.run_system_once(enter);
    done.map_err(|error| error.to_string())?;
    let mut lines = world.query_filtered::<&Text, With<EnterLine>>();
    let line = lines.iter(&world).next().map(|text| text.0.clone());
    let asked = std::mem::take(&mut world.resource_mut::<Outgoing>().0);
    Ok((line, asked))
}

/// Whether the key asks for the seat `nth` of `craft` and for nothing else.
fn asks_for(asked: &[Action], craft: SimId, nth: u8) -> bool {
    matches!(asked, [Action::EnterSeat { vehicle, seat }] if (*vehicle, *seat) == (craft, nth))
}

/// Somebody who came out of a boarding pod in a courier. The line at the port and the key lead
/// back into the pod while the character reaches the port, which is 1 m away. When the port of the
/// pod leads into an area, nobody gets into the pod from a room. The host says so. The line and the
/// key leave out the pod then, and they may still offer a seat of the courier.
fn pod_at_the_port() -> Result<String, String> {
    let there = forced::boarded()?;
    let (outside, room) = (Arc::new(there.outside), Arc::new(there.room));
    let at_port = |reach: f32, ports: &[CraftAtPort]| {
        let own = view_from_room(Arc::clone(&outside), Arc::clone(&room), there.ship);
        let mut own = own.ok_or("the courier is gone")?;
        own.ports = ports.into();
        key_of(own, (there.boarder, &room), &there.level, reach)
    };
    let (near, asked) = at_port(3.0, &[])?;
    let (far, not_asked) = at_port(0.5, &[])?;
    let (craft, entry) = (there.pod, None);
    let told = CraftAtPort {
        craft,
        entry,
        hatch: None,
    };
    let (shut, not_open) = at_port(3.0, &[told])?;
    check(
        near.is_some()
            && asks_for(&asked, there.pod, 0)
            && far.is_none()
            && not_asked.is_empty()
            && shut != near
            && !asks_for(&not_open, there.pod, 0),
        format!(
            "with a reach of 3 m the line is {near:?}, and the key asks for {asked:?}. With a reach of 0.5 m the line is {far:?}. When the port leads into an area, the line is {shut:?}, and the key asks for {not_open:?}"
        ),
    )
}

/// Somebody who came out of a boarding pod into an area. The game knows the pod only from what the
/// host told it. The line and the key lead back into the pod.
fn pod_at_an_area() -> Result<String, String> {
    let there = port_crews::at_the_port()?;
    let area = Arc::new(there.area);
    let at_port = |reach: f32, ports: &[CraftAtPort]| {
        let own = view_in_area(Arc::clone(&area), ports.to_vec());
        key_of(own, (there.who, &area), &there.level, reach)
    };
    let (near, asked) = at_port(3.0, &there.ports)?;
    let (far, _) = at_port(0.5, &there.ports)?;
    let (untold, not_asked) = at_port(3.0, &[])?;
    check(
        near.is_some()
            && asks_for(&asked, there.pod, 0)
            && far.is_none()
            && untold.is_none()
            && not_asked.is_empty(),
        format!(
            "with a reach of 3 m the line is {near:?}, and the key asks for {asked:?}. With a reach of 0.5 m the line is {far:?}. Without word of the host it is {untold:?}"
        ),
    )
}

/// The line about docking comes when the ports are within four times the reach of a port.
fn port_in_reach() -> Result<String, String> {
    let mut voyage = Voyage::new(GAP_M, 0.0)?;
    let (gap, now) = (voyage.gap()?, voyage.drive.snapshot()?);
    let own = voyage.drive.vehicle();
    let near = |reach: f32| {
        let mut book = RuleBook::defaults();
        book.vehicles.dock.reach_m = reach;
        let book = ActiveRules(Arc::new(book));
        port_near(&now, voyage.drive.catalog(), own, Some(&book)) == Some(Port::Near)
    };
    let (usual, short) = (near(3.0), near(1.0));
    check(
        usual && !short,
        format!(
            "the ports are {gap:.1} m apart. The line is there with a reach of 3 m, and it is not there with a reach of 1 m"
        ),
    )
}

/// The way to the port of the station that a dump of the game shows. The station is on the left
/// side of the ship, a little behind it and a little higher.
fn way_to_station() -> Result<String, String> {
    let mut voyage = Voyage::new(GAP_M, 0.0)?;
    let now = voyage.drive.snapshot()?;
    let way = way_to_port(&now, voyage.drive.catalog(), voyage.drive.vehicle());
    let way = way.ok_or("there is no port nearby")?;
    let right = Vec3::new(-0.4, GAP_M as f32, 0.3);
    check(
        way.distance(right) < 0.3,
        format!("ahead, left and up it is {way:.2} m, and {right:.2} m is right"),
    )
}

/// The keys that choose where a ship flies to are the comma and the full stop. The line shows their
/// names, because the marks alone look like the punctuation of the line.
fn journey_keys() -> Result<String, String> {
    let mut world = World::new();
    let names = world
        .run_system_once(|prompts: Prompts| TRIP_KEYS.map(|key| key_name(&prompts, key, "?")))
        .map_err(|error| error.to_string())?;
    check(
        names == ["Comma", "Period", "Tab"],
        format!("the keys for a journey are {names:?}"),
    )
}

/// The line of a ship on the ground has only the key that takes off, because there is nothing else
/// to choose. The line has the keys that choose as soon as there are two journeys.
fn one_journey() -> Result<String, String> {
    let line = |trips: usize| {
        let mut used = VehicleUse::default();
        used.trips = trips;
        used.trip = Some(TravelOrder::Go(Goal::Launch));
        World::new()
            .run_system_once(move |prompts: Prompts| {
                trip_line(&used, &prompts, |_| String::new()).unwrap_or_else(String::new)
            })
            .map_err(|error| error.to_string())
    };
    let (one, two) = (line(1)?, line(2)?);
    check(
        one == "Tab: Take off" && two == "Tab: Take off   Comma and Period: Choose another",
        format!("with one journey the line is {one:?}, and with two it is {two:?}"),
    )
}

/// The line about ports and escape pods is in the same column as the lines that begin with the
/// speed, and it comes before them. However many lines there are, it is above them. Both have a dark
/// ground, so that they can be read over bright engines.
fn over_the_speed() -> Result<String, String> {
    let mut world = World::new();
    let failed = |error: bevy::ecs::system::RunSystemError| error.to_string();
    // The lines are drawn over the picture of this camera.
    world.spawn(Camera3d::default());
    world.run_system_once(screen).map_err(failed)?;
    let speed = |mut line: Line<SpeedLine>| {
        let lines = ["one line"; 9].join("\n");
        line.say(SpeedLine, Spot::In(Slot::Speed), Some(lines));
    };
    let dock = |mut line: Line<DockLine>| {
        line.say(DockLine, Spot::In(Slot::Dock), Some("a pod".into()));
    };
    world.run_system_once(speed).map_err(failed)?;
    world.run_system_once(dock).map_err(failed)?;
    let slot = |entity: Entity, world: &World| {
        let place = world.get::<ChildOf>(entity)?.parent();
        let column = world.get::<ChildOf>(place)?.parent();
        let nth = (world.get::<Children>(column)?.iter()).position(|child| child == place)?;
        let runs_down = world.get::<Node>(column)?.flex_direction == FlexDirection::Column;
        Some((column, nth, runs_down))
    };
    let speed = world
        .query_filtered::<Entity, With<SpeedLine>>()
        .single(&world);
    let dock = world
        .query_filtered::<Entity, With<DockLine>>()
        .single(&world);
    let (speed, dock) = speed.ok().zip(dock.ok()).ok_or("a line is missing")?;
    let grounds = [speed, dock].map(|line| {
        let ground = world.get::<TextBackgroundColor>(line);
        ground.map_or(0.0, |ground| ground.0.alpha())
    });
    let places = slot(speed, &world).zip(slot(dock, &world));
    let ((below, last, runs_down), (above, first, _)) = places.ok_or("a line has no column")?;
    check(
        below == above && first < last && runs_down && grounds.iter().all(|dark| *dark > 0.5),
        format!(
            "one column: {}, the line about the pod is number {first} and the speed number {last}. How dark the ground behind them is: {grounds:?}",
            below == above
        ),
    )
}

/// What a mod changes about the display.
const CHANGES: &str = r##"
override = "vehicle_lines"

[[control]]
tag = "LBL_HULL"
remove = true

[[control]]
tag = "LBL_POWER"
left = 40
top = 300
text_size = 1.5
text_color = "#ff0000"

[[control]]
tag = "LBL_MY_HULL"
kind = "label"
left = 40
top = 330
width = 200
height = 20
bind_text = "core.vehicle.hull"
"##;

/// The assets of a game without files, with a mod that has `layout` as its `ui/vehicle_lines.toml`.
fn assets(layout: Option<&str>) -> Result<ui::assets::GuiAssets, String> {
    use vfs::profile::{LayerKind, Profile, ProfileLayer, ProfileMount};
    use vfs::{DirIndex, Game, resolver::TextureQuality};
    let nth = u8::from(layout.is_some());
    let folder = std::env::temp_dir().join(format!("kjk-lines-{}-{nth}", std::process::id()));
    let (game, own) = (folder.join("tsl"), folder.join("lines/ui"));
    let failed = |error: std::io::Error| error.to_string();
    std::fs::create_dir_all(&game).map_err(failed)?;
    std::fs::create_dir_all(&own).map_err(failed)?;
    let mut key = vec![0_u8; 64];
    key[..8].copy_from_slice(b"KEY V1  ");
    key[16..20].copy_from_slice(&64_u32.to_le_bytes());
    key[20..24].copy_from_slice(&64_u32.to_le_bytes());
    std::fs::write(game.join("chitin.key"), &key).map_err(failed)?;
    if let Some(layout) = layout {
        std::fs::write(own.join("vehicle_lines.toml"), layout).map_err(failed)?;
    }
    let profile = Profile {
        schema_version: 1,
        name: "lines".into(),
        game: Game::Kotor2,
        layers: vec![ProfileLayer {
            kind: LayerKind::ModFolder,
            enabled: true,
            path: Some("lines".into()),
            name: "lines".into(),
            namespace: None,
            hidden_files: Vec::new(),
        }],
        rules_override: None,
        foundation: Default::default(),
        manager: Default::default(),
    };
    let index = Arc::new(DirIndex::build(&game).map_err(|error| error.to_string())?);
    let mount = ProfileMount::stage(profile, Some(&folder), &game, None);
    let mount = mount.map_err(|error| error.to_string())?;
    let quality = TextureQuality::High;
    let base = Resolver::base_with_profile(Game::Kotor2, &index, quality, &mount);
    let base = base.map_err(|error| error.to_string())?;
    let assets = ui::assets::GuiAssets::with(Game::Kotor2, index, base.clone());
    Ok(assets.with_skin(Game::Kotor2, base))
}

/// A mod takes one part out of the display, moves another one and adds a control. The other parts
/// stay one below the other. Without a mod every part has the place that the game gives it.
fn parts_of_mods() -> Result<String, String> {
    let plain = assets(None)?.vehicle_lines()?;
    let is_plain = plain == VehicleLines::default();
    let lines = assets(Some(CHANGES))?.vehicle_lines()?;
    let added = (lines.added.as_ref()).map_or(0, |gui| gui.controls.len());
    let mut world = World::new();
    let failed = |error: bevy::ecs::system::RunSystemError| error.to_string();
    world.spawn(Camera3d::default());
    world.insert_resource(HudLayout { read: None, lines });
    world.run_system_once(screen).map_err(failed)?;
    let own = [Part::Speed, Part::Hull, Part::Power, Part::Squad];
    let shows = move |mut moved: Moved| {
        let lines = own.map(|part| (part, format!("{part:?}")));
        moved.rest(&own, lines.to_vec())
    };
    let column = world.run_system_once(shows).map_err(failed)?;
    let mut moved = world.query::<(&MovedLine, &Text, &Node, &TextFont, &TextColor)>();
    let moved: Vec<_> = (moved.iter(&world))
        .map(|(part, text, node, font, color)| {
            let is_red = color.0 == Color::srgb(1.0, 0.0, 0.0);
            let is_there = (node.left, node.top) == (percent(5), percent(50));
            let is_large = font.font_size == TextFont::from_font_size(30.0).font_size;
            (part.0, text.0.clone(), [is_red, is_there, is_large])
        })
        .collect();
    // The part has nothing to say any more.
    let empty = |mut moved: Moved| moved.rest(&[Part::Power], Vec::new());
    world.run_system_once(empty).map_err(failed)?;
    let mut left = world.query_filtered::<&Visibility, With<MovedLine>>();
    let is_hidden = left.iter(&world).all(|shown| *shown == Visibility::Hidden);
    check(
        is_plain
            && added == 1
            && column.as_deref() == Some("Speed\nSquad")
            && moved == [(Part::Power, "Power".to_string(), [true; 3])]
            && is_hidden,
        format!(
            "without a mod the display is that of the game: {is_plain}. With the mod the column is {column:?}, {moved:?} is moved, and {added} control is new"
        ),
    )
}

/// How far the camera turns in each frame of [`marks_in_the_picture`], in degrees.
const TURN_DEG: f32 = 4.0;

/// How often the camera of [`marks_in_the_picture`] has turned, and where it is.
#[derive(Resource)]
struct Turning {
    frames: u16,
    at: DVec3,
    ahead: Vec3,
}

/// Turns the camera at the moment when the game does it.
fn turn(
    mut turning: ResMut<Turning>,
    origin: Res<RenderOrigin>,
    mut camera: Single<&mut Transform, SceneCamera>,
) {
    turning.frames += 1;
    let way = Quat::from_rotation_y((TURN_DEG * f32::from(turning.frames)).to_radians());
    let at = to_bevy_exact(turning.at, Some(&origin));
    **camera = Transform::from_translation(at).looking_to(way * turning.ahead, Vec3::Y);
}

/// The crosshair of a pilot while the camera turns. In every frame it is where the guns point in
/// the picture of that frame. The same is true in the frame in which the picture gets another
/// origin.
fn marks_in_the_picture() -> Result<String, String> {
    let mut drive = Drive::flying()?;
    let now = Arc::new(drive.snapshot()?);
    let used = VehicleUse::of(&now, drive.catalog(), drive.player());
    let seated = used.seated.ok_or("the player sits in no ship")?;
    let ship = DrawnCraft::around(&drive.body()?);
    let along = ship.rot * Vec3::X;
    let target = ship.exact + (along * AIM_M).as_dvec3();

    let size = UVec2::new(1280, 720);
    let lens = PerspectiveProjection {
        aspect_ratio: size.x as f32 / size.y as f32,
        ..default()
    };
    let mut camera = Camera::default();
    camera.computed.clip_from_view = lens.get_clip_from_view();
    camera.computed.target_info = Some(RenderTargetInfo {
        physical_size: size,
        scale_factor: 1.0,
    });
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, TransformPlugin, VehicleHudPlugin))
        .insert_resource(PresentedSnapshot(Presented::shared(now), Vec::new()))
        .insert_resource(scene(drive.level().clone()))
        .insert_resource(used)
        .insert_resource(RenderOrigin::default())
        .insert_resource(Turning {
            frames: 0,
            at: ship.exact - (along * 40.0).as_dvec3() + DVec3::Z * 10.0,
            ahead: game_to_bevy() * along,
        })
        .insert_resource(DrawnCrafts([(seated.vehicle, ship)].into()))
        .add_systems(
            PostUpdate,
            turn.in_set(PlayViewDrawn)
                .before(TransformSystems::Propagate),
        );
    app.world_mut().spawn((Camera3d::default(), camera));
    // The first frames make the screen and the marks.
    app.update();
    app.update();
    let (mut worst, mut moved) = (0.0f32, 0.0f32);
    let mut last: Option<Vec2> = None;
    for frame in 0..5 {
        if frame == 3 {
            let mut origin = app.world_mut().resource_mut::<RenderOrigin>();
            origin.rebase_by_mm([72_000, -72_000, 24_000]);
        }
        app.update();
        let world = app.world_mut();
        let origin = *world.resource::<RenderOrigin>();
        let mut cameras = world.query_filtered::<(&GlobalTransform, &Camera), SceneCamera>();
        let (place, camera) = cameras.single(world).map_err(|error| error.to_string())?;
        let at = to_bevy_exact(target, Some(&origin));
        let wanted = (camera.world_to_viewport(place, at)).map_err(|error| error.to_string())?;
        let mut marks = world.query::<(&Mark, &Node, &Visibility)>();
        let mark = (marks.iter(world)).find(|(mark, ..)| mark.0 == 0);
        let (_, node, _) = mark
            .filter(|(.., shown)| **shown != Visibility::Hidden)
            .ok_or_else(|| format!("there is no crosshair in frame {frame}"))?;
        let (Val::Percent(left), Val::Percent(top)) = (node.left, node.top) else {
            return Err("the place of the crosshair is no share of the screen".into());
        };
        let drawn = Vec2::new(left, top) / 100.0 * size.as_vec2();
        worst = worst.max(drawn.distance(wanted));
        moved = moved.max(last.map_or(0.0, |last| last.distance(wanted)));
        last = Some(wanted);
    }
    check(
        worst < 0.5 && moved > 20.0,
        format!(
            "the aim moves by up to {moved:.0} pixels in a frame, and the crosshair is up to {worst:.2} pixels from it"
        ),
    )
}

/// The probe group `keys of vehicles nearby`.
pub fn probes() -> Checks {
    vec![
        ("the crosshair fits to its picture", marks_in_the_picture()),
        ("the key for a seat follows the rule", seat_in_reach()),
        ("the player reads why no seat is free", why_not()),
        ("the key for a droid steers it", steers_from_afar()),
        ("the pilot reads what was in a wreck", wreck_is_searched()),
        ("the key for a seat beside a target", seat_beside_a_target()),
        (
            "with KOTOR's controls the use key goes to a target within reach",
            target_in_reach(),
        ),
        ("the key for docking follows the rule", port_in_reach()),
        (
            "the way to a port is along the axes of the ship",
            way_to_station(),
        ),
        ("a boarder gets back into the pod", pod_at_the_port()),
        ("the key for a pod at an area", pod_at_an_area()),
        ("the names of the keys for a journey", journey_keys()),
        ("the line for a single journey", one_journey()),
        ("the line over the speed", over_the_speed()),
        ("a mod changes parts of the display", parts_of_mods()),
    ]
}
