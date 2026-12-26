//! The space stage as an area of a universe (`kjk net host-space`), with no game data.

#[test]
fn a_ship_leaves_the_space_stage_and_lands_on_it() {
    let checks = kjk::probes::space_stage();
    assert_eq!(checks.len(), 2);
    for (name, result) in checks {
        println!("{name}: {result:?}");
        assert!(result.is_ok(), "{name}: {result:?}");
    }
}

/// The pilot can only choose what the ship can do where it is.
#[test]
fn the_pilot_chooses_from_what_the_ship_can_do() {
    use kjk_game::space_trips::{choices, turned};
    use kjk_game::{installs, space_arena};
    use sim::action::{Goal, TravelOrder};
    use sim::travel::Travel;
    use sim::{DetQuat, InGalaxy, InternId, Level};
    use space_api::Spot;
    use std::sync::Arc;

    let (_, stars) =
        installs::content_with(kjk::engine(), space_arena::OWNER, &space_arena::site())
            .expect("the records");
    let level = |solids: collision::BoxWorld| {
        let anims = Arc::new(sim::motion::AnimTable::stand_in());
        Level::new(space_arena::NAME, Arc::new(solids), anims)
            .with_stage_plugins(Vec::new())
            .with_universe(Arc::clone(&stars))
    };
    let of = space_arena::beside();
    let spot = Spot::In {
        system: stars.place(of).expect("the station").system,
        at_mm: stars.place_mm(of, 0).expect("the station"),
    };
    let at = |spot| InGalaxy {
        spot,
        rot: DetQuat::IDENTITY,
        galaxy_ms: 0,
    };
    let here = at(Some(spot));

    let pad = level(collision::BoxWorld::floor(100.0, 0.0, 1.0));
    let launch = TravelOrder::Go(Goal::Launch);
    assert_eq!(choices(&pad, &here, None), [launch]);

    let space = level(collision::BoxWorld::new());
    assert!(space.is_open_space());
    let all = choices(&space, &here, None);
    let land = TravelOrder::Go(Goal::Land(InternId::of(space_arena::SITE)));
    let ahead = TravelOrder::Go(Goal::Cruise(None));
    assert_eq!(all[..2], [land, TravelOrder::Go(Goal::Cruise(Some(of)))]);
    assert!(all.contains(&ahead));
    let jumps = |all: &[TravelOrder]| {
        let is_jump = |order: &&TravelOrder| matches!(order, TravelOrder::Go(Goal::Jump(_)));
        all.iter().filter(is_jump).count()
    };
    assert!(jumps(&all) > 0, "{all:?}");
    let between = choices(&space, &at(Some(Spot::Between([0; 3]))), None);
    assert_eq!(jumps(&between), between.len());
    assert!(!between.is_empty());
    assert!(choices(&space, &at(None), None).is_empty());

    let charging = Travel::Charging {
        goal: Goal::Launch,
        since_ms: 0,
        until_ms: 1,
    };
    assert_eq!(choices(&pad, &here, Some(&charging)), [TravelOrder::Stop]);

    // The keys go through all of them, and nothing is chosen between the last and the first.
    let mut chosen = None;
    for order in &all {
        chosen = turned(&all, chosen, 1);
        assert_eq!(chosen, Some(*order));
    }
    assert_eq!(turned(&all, chosen, 1), None);
    assert_eq!(turned(&all, None, -1), chosen);
    assert_eq!(turned(&all, Some(land), -1), None);
    assert_eq!(turned(&[], None, -1), None);
}
