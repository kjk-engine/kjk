//! The harness's own checks (`kjk sim probes`): the chase, shut doors,
//! walls, quiet talks, stragglers, the fallen.

use super::*;

/// What a probe's chase is set up with before its step (`probes`): the
/// chase, its walk, the foe's id and place, the player.
pub(super) type Prepare<'a> =
    &'a dyn Fn(&mut Chase, &mut Option<Walker>, (sim::SimId, [f32; 3]), &sim::motion::MotionState);

/// A probe's chase step: the command, whether it walks, and its walk after.
pub(super) type Chased = Option<(Command, bool, Option<Walker>)>;

/// The checks of a fight's chase (`Chase`), the rule every fight of the
/// harness goes by, a `fight`'s and any goal's fight back, for `kjk sim
/// probes` and the approved test `harness_chase`: on the arena (no
/// navigation mesh, so no way leads anywhere), the player and one foe due
/// west of it. A blade swings at a foe within the sim's swing
/// (`mind::STRIKE`), stepping in while beyond its reach (`mind::REACH`), and
/// stands to swing within it; a foe out of its swing that no way leads to is
/// gone at straight, and so is one the walk to it arrived short of (in
/// Dantooine's ruins the fight back stood where its walk had ended, short of
/// a strafing guard droid, and swung at the air out of reach while the droid
/// held the party in combat). A gun fires at a foe it sees within `SHOOT_M`,
/// and from where it stands at one seen that no way leads to (a far shot).
pub fn probes() -> sim::probe::Checks {
    let mut world = match sim::SimWorld::new(sim::WorldConfig::one_seat(), sim::Level::arena()) {
        Ok(world) => world,
        Err(error) => return vec![("chase arena", Err(error.to_string()))],
    };
    let base = world.snapshot();
    let level = world.level().clone();
    // A chase with `sheet` against a foe `d` metres away, its state first
    // set by `prepare` (the chase, its walk, the foe's id and place, the
    // player): the command it gives, whether it walks, and its walk after.
    let chase_once = |sheet: sim::combat::Sheet, d: f32, prepare: Prepare<'_>| -> Chased {
        let mut snapshot = base.clone();
        let mine = snapshot
            .entities
            .iter()
            .position(|e| e.kind == sim::Kind::Avatar(sim::PcSlot(0)))?;
        snapshot.entities[mine].sheet = Some(sheet);
        let me = snapshot.entities[mine];
        let player = me.player?;
        let foe = sim::EntityState {
            id: sim::SimId(u32::MAX - 1),
            kind: sim::Kind::Object(ObjectKind::Creature, 0),
            position: [me.position[0] - d, me.position[1], me.position[2]],
            player: Some(sim::motion::MotionState {
                origin: [player.origin[0] - d / UNIT, player.origin[1], player.origin[2]],
                ..player
            }),
            ..me
        };
        snapshot.entities.push(foe);
        let refused = BTreeSet::new();
        let here = Here::new(&level, &snapshot, &refused);
        let mut chase = Chase::default();
        let mut walker = None;
        prepare(&mut chase, &mut walker, (foe.id, foe.position), &player);
        let mut acts = Vec::new();
        let (command, stepping) = chase.strike(
            &mut walker,
            &here,
            &world,
            &mut Reach::default(),
            Seat(0),
            &player,
            &me,
            (foe.id, foe.position),
            0,
            &mut acts,
        );
        Some((command, stepping, walker))
    };
    // The command a chase gives with `sheet` against a foe `d` metres away,
    // its walk planned and arrived where the player stands when `arrived`.
    let strike = |sheet: sim::combat::Sheet, d: f32, arrived: bool| -> Option<(Command, bool)> {
        chase_once(sheet, d, &|chase, walker, (id, at), player| {
            if arrived {
                *walker = Some(Walker::new(player.origin));
                chase.planned = Some((id, at));
            }
        })
        .map(|(command, stepping, _)| (command, stepping))
    };
    let (close, swing) = melee_m();
    let blade = sim::combat::Sheet::dev_jedi();
    let gun = sim::combat::Sheet::dev_soldier();
    // Fists reach shorter than a blade: the chase steps in to the sim's own
    // punch (Telos's Entertainment Module, two mercenaries at the bar: the
    // Exile stood 1.3 m off, inside a blade's reach and out of his punch's,
    // pressing attack at the air).
    let fists = sim::combat::Sheet::commoner();
    let punch = sim::player_punch_reach_m();
    let cases: [(&'static str, sim::combat::Sheet, f32, bool, bool, i8); 8] = [
        ("chase_punches_stepping_in", fists, punch * 0.9, false, true, 127),
        ("chase_out_of_a_punch_walks_in", fists, punch + 0.1, false, false, 127),
        ("chase_swings_stepping_in", blade, (close + swing) / 2.0, false, true, 127),
        ("chase_swings_standing_within_reach", blade, close / 2.0, false, true, 0),
        ("chase_goes_straight_at_one_no_way_leads_to", blade, swing + 0.6, false, false, 127),
        ("chase_arrived_short_goes_straight_on", blade, swing + 0.6, true, false, 127),
        ("chase_shoots_one_seen_within_reach", gun, SHOOT_M - 1.0, false, true, 0),
        ("chase_shoots_far_at_one_no_way_leads_to", gun, SHOOT_M + 3.0, false, true, 0),
    ];
    cases
        .into_iter()
        .map(|(name, sheet, d, arrived, attacks, forward)| {
            let delivery = sheet.main_weapon().delivery;
            let result = match strike(sheet, d, arrived) {
                None => Err("no player on the arena".to_string()),
                Some((command, stepping)) => {
                    let attacked = command.buttons & buttons::ATTACK != 0;
                    let detail = format!(
                        "{delivery:?} at {d:.2} m: attack {attacked}, forward {}, walking {stepping}",
                        command.forward
                    );
                    if attacked == attacks && command.forward == forward {
                        Ok(detail)
                    } else {
                        Err(detail)
                    }
                }
            };
            (name, result)
        })
        .chain(replans(&chase_once))
        .chain(hovering(&world, &base))
        .chain(hidden_foes(&base))
        .chain(goal_held(&base))
        .chain(gains())
        .chain(backs_off())
        .chain(lost_backs_off())
        .chain(fights_end())
        .chain(scenes())
        .chain(loots())
        .chain(picks_remains())
        .chain(picks())
        .chain(fight_reach())
        .chain(walks_for())
        .chain(shut_doors(&base, &level))
        .collect()
}

/// A trigger's own scene (`Scenes`): the sim reports conversation 9 begun
/// by trigger object 40's `OnEnter` for the player (object 1) at 0.2 s; a
/// `to` it begun at 0.5 s takes it, once. One the trigger began for another
/// body (Telos's salvager reaching `tr_czerka_escape`), one begun after the
/// `to` began, or in another module visit, is not taken. (Onderon's throne
/// room: the fight set off Kavar's entrance, and the `to` it after walked
/// back for it into the hall's keeper for 900 s.)
pub(super) fn scenes() -> sim::probe::Checks {
    use sim::script::Cue;
    const PLAYER: u32 = 1;
    let trigger_of = |id: ObjectId| (id.0 == 40).then_some(5);
    let cued = |entering: u32| Line::Cued {
        ms: 200,
        id: 9,
        cue: Cue {
            trigger: ObjectId(40),
            entering: ObjectId(entering),
        },
    };
    let taken = |entering: u32, module_after: &str, since: u64| {
        let mut scenes = Scenes::default();
        let mut lines = vec![Line::Token {
            ms: 0,
            number: 0,
            value: String::new(),
        }];
        scenes.note("m", &lines, &[sim::SimId(PLAYER)], trigger_of, 100);
        lines.push(cued(entering));
        scenes.note("m", &lines, &[sim::SimId(PLAYER)], trigger_of, 200);
        scenes.note(module_after, &lines, &[sim::SimId(PLAYER)], trigger_of, 300);
        let first = scenes.take_before(5, since).map(|talk| talk.id);
        let again = scenes.take_before(5, since).map(|talk| talk.id);
        (first, again)
    };
    let (player, other, after, moved) = (
        taken(PLAYER, "m", 500),
        taken(7, "m", 500),
        taken(PLAYER, "m", 0),
        taken(PLAYER, "n", 500),
    );
    // A creature's own talk with the player (object 41, Nar Shaddaa's
    // Serroco leader), begun at 0.2 s: taken by a `to` it begun at 0.5 s,
    // once; not by one begun before it.
    let talked = |since: u64| {
        let mut scenes = Scenes::default();
        scenes.note("m", &[], &[sim::SimId(PLAYER)], trigger_of, 100);
        let talk = Talk {
            id: 11,
            owner: Some(41),
            ended_ms: u64::MAX,
            said: false,
        };
        scenes.talked(41, &talk, 200);
        scenes.talked(41, &talk, 250);
        let first = scenes.take_before(41, since).map(|talk| talk.id);
        (first, scenes.take_before(41, since).map(|talk| talk.id))
    };
    let (creature, creature_after) = (talked(500), talked(0));
    vec![
        (
            "to_a_trigger_whose_scene_played_is_met",
            sim::probe::check(
                player == (Some(9), None)
                    && other == (None, None)
                    && after == (None, None)
                    && moved == (None, None),
                format!(
                    "(taken, again): the player's {player:?}; another body's {other:?}; \
                     the `to` begun before it {after:?}; another module since {moved:?}"
                ),
            ),
        ),
        (
            "to_a_creature_whose_talk_played_is_met",
            sim::probe::check(
                creature == (Some(11), None) && creature_after == (None, None),
                format!("(taken, again): begun before the `to` {creature:?}; after it {creature_after:?}"),
            ),
        ),
    ]
}

/// A foe the walk to stalled on and on (`Chase::lost`) is given up while the
/// player does not see it (`Chase::given_up`): on the proving ground, the
/// player 3 m west of the wall across, the foe 3 m east of it, hidden; the
/// same foe 2 m west of the player, seen, is not; nor a hidden one not lost.
/// A hidden foe lost before another foe was lost is still given up. (Dxun's
/// turret ramp: a boma wandered into a drawn rock past a wall, where the
/// floor runs on under it, and the fight walked at it for 90 s. Telos's
/// Czerka site: two mercenaries out of reach took turns, each fought again
/// once the other was lost.)
/// And the hidden foe is seen from a spot (`sight_spot`) only with the
/// door open: from the doorway's floor, a way leading there, its chest in
/// sight; with the door shut, from nowhere (Iziz's wall turrets, hidden by
/// the wall's top from the player under them).
pub(super) fn hidden_foes(base: &Snapshot) -> sim::probe::Checks {
    const NAMES: [&str; 2] = ["chase_gives_up_a_hidden_lost_foe", "chase_sees_a_hidden_foe_from_a_spot"];
    let level = sim::determinism::proving_ground();
    let origin = |x: f32| {
        let [x, y, z] = sim::determinism::ground_point(x, 2.0, 0.0);
        [x / UNIT, y / UNIT, z / UNIT - sim::motion::SOLE_Z]
    };
    let unready = |why: &str| NAMES.iter().map(|name| (*name, Err(why.to_string()))).collect();
    let Some(me) = base
        .entities
        .iter()
        .find(|e| e.kind == sim::Kind::Avatar(sim::PcSlot(0)))
        .copied()
    else {
        return unready("no player on the arena");
    };
    let Some(player) = me.player else {
        return unready("the player has no body");
    };
    let standing = |at: [f32; 3]| sim::motion::MotionState { origin: at, ..player };
    let player = standing(origin(-3.0));
    let foe_id = sim::SimId(u32::MAX - 1);
    // The player and the foe at `foe_x` (metres east of the wall), the
    // door open or shut.
    let scene = |foe_x: f32, open: bool| {
        let at = origin(foe_x);
        let mut snapshot = base.clone();
        snapshot.entities.retain(|e| e.id != me.id);
        snapshot.entities.push(sim::EntityState {
            position: player.origin.map(|v| v * UNIT),
            player: Some(player),
            ..me
        });
        snapshot.entities.push(sim::EntityState {
            id: foe_id,
            kind: sim::Kind::Object(ObjectKind::Creature, 0),
            position: at.map(|v| v * UNIT),
            player: Some(standing(at)),
            ..me
        });
        snapshot.entities.push(sim::EntityState {
            id: sim::SimId(u32::MAX - 2),
            kind: sim::Kind::Object(ObjectKind::Door, sim::determinism::DOOR),
            player: None,
            object: Some(sim::ObjectState {
                state: u8::from(open),
                ..sim::ObjectState::default()
            }),
            ..me
        });
        snapshot.entities.sort_by_key(|e| e.id);
        (snapshot, at.map(|v| v * UNIT))
    };
    let refused = BTreeSet::new();
    let other = sim::SimId(u32::MAX - 3);
    let given_up = |foe_x: f32, lost: &[sim::SimId]| {
        let (snapshot, _) = scene(foe_x, false);
        let here = Here::new(&level, &snapshot, &refused);
        let chase = Chase {
            lost: lost.iter().copied().collect(),
            ..Chase::default()
        };
        chase.given_up(&here, &player, foe_id)
    };
    let (hidden, seen, not_lost, both) = (
        given_up(3.0, &[foe_id]),
        given_up(-5.0, &[foe_id]),
        given_up(3.0, &[other]),
        given_up(3.0, &[foe_id, other]),
    );
    // The ground's floor for walks (it has no navigation mesh of its own):
    // its two halves, 0.2 m off the wall across, and the doorway between
    // them when the door is open.
    let floor = |open: bool| {
        let cell = |x: f32, y: f32| {
            let [a, b, c, d] = [[x, y], [x + 1.0, y], [x + 1.0, y + 1.0], [x, y + 1.0]]
                .map(|[x, y]| sim::determinism::ground_point(x, y, 0.0));
            [[a, b, c], [a, c, d]]
        };
        let halves = (-6..6).flat_map(|y| {
            (0..8).flat_map(move |x| [cell(-8.2 + x as f32, y as f32), cell(0.2 + x as f32, y as f32)])
        });
        let doorway = (-1..1).filter(|_| open).map(|y| {
            let [a, b, c, d] = [[-0.2, y as f32], [0.2, y as f32], [0.2, y as f32 + 1.0], [-0.2, y as f32 + 1.0]]
                .map(|[x, y]| sim::determinism::ground_point(x, y, 0.0));
            [[a, b, c], [a, c, d]]
        });
        let triangles: Vec<[[f32; 3]; 3]> = halves.chain(doorway).flatten().collect();
        level
            .clone()
            .with_nav(collision::nav::NavMesh::build(&triangles, sim::walk::CLEARANCE * UNIT))
    };
    // The spot it is seen from, and whether that spot sees it and leads
    // from where the player stands.
    let spot = |open: bool| {
        let (snapshot, at) = scene(3.0, open);
        let level = floor(open);
        let here = Here::new(&level, &snapshot, &refused);
        let spot = sight_spot(&here, &player, (foe_id, at))?;
        let eye = [spot[0], spot[1], spot[2] + player.eye_height];
        let sees = here.chest(foe_id).is_some_and(|chest| level.sees(here.sight(), eye, chest));
        Some((here.sees(&player, foe_id), sees && here.open_way(player.origin, spot)))
    };
    let (shut, open) = (spot(false), spot(true));
    vec![
        (
            NAMES[0],
            sim::probe::check(
                hidden && !seen && !not_lost && both,
                format!(
                    "lost behind the wall: given up {hidden}; lost in sight: {seen}; behind the wall, not lost: {not_lost}; \
                     lost, and another lost after it: {both}"
                ),
            ),
        ),
        (
            NAMES[1],
            sim::probe::check(
                shut.is_none() && open == Some((false, true)),
                format!("door shut: {shut:?}; open (seen from the player, the spot sees and leads): {open:?}"),
            ),
        ),
    ]
}

/// A chase 23 m from its foe that gains no ground for 30 s is lost
/// (`gaining`); not one that came 1 m nearer meanwhile, nor one whose foe
/// is seen and at hand (a long duel), nor one that turned to another foe;
/// an unseen foe within melee reach behind a wall or door still gains no
/// ground and is lost.
pub(super) fn gains() -> sim::probe::Checks {
    let (foe, other) = (sim::SimId(1), sim::SimId(2));
    let after = |d: f32, then: (sim::SimId, f32), seen: bool| {
        let (gain, _) = gaining(None, (foe, d), melee_m().1, seen, 0);
        gaining(gain, then, melee_m().1, seen, 30_000).1
    };
    let cases = [
        after(23.0, (foe, 23.0), true),
        after(23.0, (foe, 22.0), true),
        after(0.5, (foe, 0.5), true),
        after(23.0, (other, 23.0), true),
        after(2.0, (foe, 2.0), false),
    ];
    vec![(
        "chase_lost_gaining_no_ground",
        sim::probe::check(
            cases == [true, false, false, false, true],
            format!(
                "no ground gained, 1 m gained, at hand, another foe, unseen within reach: {cases:?}"
            ),
        ),
    )]
}

/// A chase wedged three times over backs off (`Chase::backs_off`), not again
/// while it backs off, and once more after: its two back offs are two steps
/// back from the wedge, so the goal walls the floor it wedged at
/// (`walls_wedge`), as a walk goal's two steps back to its corner do. (Telos's
/// Czerka site: the chase down to the mercenaries by the mined entrance
/// backed off from the same step and went back into it for 90 s.)
pub(super) fn backs_off() -> sim::probe::Checks {
    let mut chase = Chase::default();
    let start = 60_000;
    let stalled = chase.backs_off(WEDGED_STALLS - 1, start);
    let first = chase.backs_off(WEDGED_STALLS, start);
    let walls_once = super::walls_wedge(false, false, chase.backed);
    let during = chase.backs_off(WEDGED_STALLS, start + BACKING_MS);
    let again = chase.backs_off(WEDGED_STALLS, start + BACKING_MS * 3);
    let walls_twice = super::walls_wedge(false, false, chase.backed);
    let detail = format!(
        "stalled twice {stalled}; wedged {first}, walls {walls_once}; while backing off {during}; \
         wedged again {again}, walls {walls_twice}; sides {:?}",
        chase.backing.1
    );
    vec![(
        "chase_wedged_twice_walls_the_floor",
        sim::probe::check(
            !stalled && first && !walls_once && !during && again && walls_twice && chase.backing.1 == -127,
            detail,
        ),
    )]
}

/// A lost walk that backs off a second time within `UNWEDGE_M` of where it
/// first backed off walls the floor it wedged at (`walls_wedge`), as a walk
/// that stepped back to its corner twice does. A back off 3 m away from the
/// last one counts as a first one again. (Dxun's jungle, TSL 402dxn: the
/// way to a cannok's remains turned at a corner beside a steep bank, and with
/// Mira and Bao-Dur a metre behind, each back off left the player on the bank
/// and the way was planned through the same corner again.)
pub(super) fn lost_backs_off() -> sim::probe::Checks {
    let mut backs = super::LostBackOffs::default();
    let at = |x: f32| [x / UNIT, 0.0, 0.0];
    let counts = [
        backs.backed_off(at(0.0)),
        backs.backed_off(at(0.3)),
        backs.backed_off(at(3.3)),
    ];
    let walls = counts.map(|count| super::walls_wedge(false, false, count));
    vec![(
        "lost_walk_backed_off_twice_walls_the_floor",
        sim::probe::check(
            walls == [false, true, false],
            format!("back offs counted {counts:?}, walls {walls:?}"),
        ),
    )]
}

/// A walk's end is taken (`goal_taken`) by another living body standing
/// on it, not by one a metre off, nor by the player there, nor by the
/// walk's own target: a use from within reach is pressed past a body in the
/// doorway (the citadel's TSF station), not at once at a creature walked up
/// to (Dantooine's pazaak players).
pub(super) fn goal_held(base: &Snapshot) -> sim::probe::Checks {
    let name = "use_presses_past_a_body_where_its_walk_ends";
    let Some(me) = base
        .entities
        .iter()
        .find(|e| e.kind == sim::Kind::Avatar(sim::PcSlot(0)))
        .copied()
    else {
        return vec![(name, Err("no player on the arena".into()))];
    };
    let goal = me.position.map(|v| v / UNIT);
    // Whether the goal is taken with another body `off` metres from it,
    // that body the walk's target or not.
    let other = sim::SimId(u32::MAX - 1);
    let held = |off: Option<f32>, target: bool| {
        let mut snapshot = base.clone();
        if let Some(off) = off {
            snapshot.entities.push(sim::EntityState {
                id: other,
                kind: sim::Kind::Object(ObjectKind::Creature, 0),
                position: [me.position[0] + off, me.position[1], me.position[2]],
                ..me
            });
        }
        goal_taken(&snapshot, (me.id, target.then_some(other)), goal)
    };
    let cases = [
        held(Some(0.2), false),
        held(Some(1.0), false),
        held(None, false),
        held(Some(0.2), true),
    ];
    vec![(
        name,
        sim::probe::check(
            cases == [true, false, false, false],
            format!("a body 0.2 m off, 1 m off, only the player, the target 0.2 m off: {cases:?}"),
        ),
    )]
}

/// A foe with no way to it is shot only past a blade's swing (in space: one
/// just within it on the flat but 3 m up is past it) and within a gun's
/// range, and seen; a use stops waiting for quiet at `USE_FIGHT_MS`, an exit
/// or a walk never. A door shut on the way reaches past `EXIT_FIGHT_M` to
/// the nearest foe that has fought, never to one that has not
/// (`shut_fight_m`).
pub(super) fn fights_end() -> sim::probe::Checks {
    let swing = melee_m().1;
    let at = |x: f32, z: f32| [x, 0.0, z];
    let shot = |out_of_way: bool, seen: bool, foe: [f32; 3]| shot_far(out_of_way, seen, [0.0; 3], foe);
    let shots = [
        shot(true, true, at(swing, 0.0)),
        shot(true, true, at(swing + 1.0, 0.0)),
        shot(false, true, at(swing + 1.0, 0.0)),
        shot(true, false, at(swing + 1.0, 0.0)),
        shot(true, true, at(GUN_M + 1.0, 0.0)),
        shot(true, true, at(swing - 0.1, 3.0)),
    ];
    let at = || Target::Place([0.0, 0.0]);
    let over = [
        use_fight_over(&Goal::Use(at()), USE_FIGHT_MS - 1),
        use_fight_over(&Goal::Use(at()), USE_FIGHT_MS),
        use_fight_over(&Goal::Exit(at()), USE_FIGHT_MS),
        use_fight_over(&Goal::To(at()), USE_FIGHT_MS),
    ];
    vec![
        (
            "gun_only_past_a_blades_swing",
            sim::probe::check(
                shots == [false, true, false, false, false, true],
                format!("at hand, past it, with a way, unseen, past a gun's range, 3 m up: {shots:?}"),
            ),
        ),
        (
            "use_stops_waiting_for_quiet",
            sim::probe::check(
                over == [false, true, false, false],
                format!("a use before its time, at it; an exit, a walk at it: {over:?}"),
            ),
        ),
        {
            let far = EXIT_FIGHT_M + 17.0;
            let reaches = [
                shut_fight_m([]),
                shut_fight_m([(far, false)]),
                shut_fight_m([(far, true)]),
                shut_fight_m([(far + 1.0, true), (far, true), (10.0, true)]),
            ];
            (
                "door_shut_fights_far_foes_that_fought",
                sim::probe::check(
                    reaches == [EXIT_FIGHT_M, EXIT_FIGHT_M, far + 1.0, far + 1.0],
                    format!("no foe, a far one that never fought, a far one that fought, the nearest of two far: {reaches:?}"),
                ),
            )
        },
    ]
}

/// A gun's chase at a body met where its model is drawn: TSL's sensor ball
/// (`c_senball`, 1.33 m to 1.66 m over its soles, `kjk combat bodies tsl`),
/// 5 m off. The crosshair line the chase aims meets its body (aimed 0.3 m
/// over its origin, under it, the prologue's droid was never hit). And a
/// mine placed and gone (set off) is `sprung`; one still there is not.
pub(super) fn hovering(world: &sim::SimWorld, base: &Snapshot) -> sim::probe::Checks {
    use collision::{BoxWorld, CollisionWorld, Contents, Extents};
    let ball = sim::module::Bulk {
        min: [-0.15, -0.17, 1.33],
        max: [0.15, 0.13, 1.66],
    };
    let Some(module) = sim::determinism::proving_ground().module().map(|m| (**m).clone()) else {
        return vec![("chase_shoots_a_hovering_droid", Err("the proving ground has no module".into()))];
    };
    let droid = ObjectData {
        kind: ObjectKind::Creature,
        body: Some(sim::module::Body {
            appearance: 571,
            size: 0,
            movement: 0,
            walk_mps: 0.0,
            run_mps: 0.0,
            head_arc_h: 0.0,
            bag: 0,
            destroy_ms: 0,
            fade_ms: None,
            bulk: Some(ball),
        }),
        ..ObjectData::unknown("droid", [0.0; 3], 0.0)
    };
    let mine = ObjectData {
        kind: ObjectKind::Trigger,
        trap: Some(sim::traps::Trap {
            one_shot: true,
            ..Default::default()
        }),
        tag: "mine".into(),
        ..ObjectData::unknown("mine", [0.0; 3], 0.0)
    };
    let level = world.level().clone().with_module(sim::module::ModuleData {
        placements: vec![sim::module::Placement::Own(droid), sim::module::Placement::Own(mine)],
        ..module
    });
    let mut snapshot = base.clone();
    let Some(me) = snapshot
        .entities
        .iter()
        .find(|e| e.kind == sim::Kind::Avatar(sim::PcSlot(0)))
        .copied()
    else {
        return vec![("chase_shoots_a_hovering_droid", Err("no player on the arena".into()))];
    };
    let me = sim::EntityState {
        sheet: Some(sim::combat::Sheet::dev_soldier()),
        ..me
    };
    let (Some(player), d) = (me.player, 5.0) else {
        return vec![("chase_shoots_a_hovering_droid", Err("no player on the arena".into()))];
    };
    let foe_ps = sim::motion::MotionState {
        origin: [player.origin[0] - d / UNIT, player.origin[1], player.origin[2]],
        ..player
    };
    let foe = sim::EntityState {
        id: sim::SimId(u32::MAX - 1),
        kind: sim::Kind::Object(ObjectKind::Creature, 0),
        position: [me.position[0] - d, me.position[1], me.position[2]],
        player: Some(foe_ps),
        ..me
    };
    snapshot.entities.push(foe);
    let refused = BTreeSet::new();
    let shot = {
        let here = Here::new(&level, &snapshot, &refused);
        let (command, _) = Chase::default().strike(
            &mut None,
            &here,
            world,
            &mut Reach::default(),
            Seat(0),
            &player,
            &me,
            (foe.id, foe.position),
            0,
            &mut Vec::new(),
        );
        let angle = |axis: usize| {
            sim::math::short_to_degrees(command.angles[axis].wrapping_add(player.view_offset[axis]))
        };
        let (forward, ..) = sim::math::angle_vectors([angle(0), angle(1), 0.0]);
        // Bodies stand in metres.
        let from = mind::crosshair(&player).map(|v| v * UNIT);
        let to = sim::math::mad(from, 20.0, forward);
        let bodies = [sim::body(foe.id, &foe_ps, Some(&ball))];
        let met = collision::Bodies::new(&BoxWorld::new(), &bodies)
            .trace(from, to, &Extents::POINT, Contents::BODY)
            .fraction
            < 1.0;
        let detail = format!(
            "attack {}, the crosshair line pitched {:.1} degrees meets the ball {met}",
            command.buttons & buttons::ATTACK != 0,
            angle(0)
        );
        sim::probe::check(met && command.buttons & buttons::ATTACK != 0, detail)
    };
    // The mine (number 1) gone, then standing.
    let sprung_when = |standing: bool| {
        let mut snapshot = base.clone();
        if standing {
            snapshot.entities.push(sim::EntityState {
                id: sim::SimId(u32::MAX - 2),
                kind: sim::Kind::Object(ObjectKind::Trigger, 1),
                player: None,
                fighter: None,
                ..me
            });
        }
        sprung(&Here::new(&level, &snapshot, &refused), "mine", None)
    };
    let (gone, there) = (sprung_when(false), sprung_when(true));
    vec![
        ("chase_shoots_a_hovering_droid_where_it_is_drawn", shot),
        (
            "to_a_mine_set_off_is_met",
            sim::probe::check(gone && !there, format!("gone: sprung {gone}; standing: sprung {there}")),
        ),
    ]
}

/// A container's use (`loot_step`): opened and emptied first; closed once
/// it holds nothing after an open (not at once: an open the player's action
/// has yet to carry out refuses the take all sent with it); opened again a
/// press's time on while it still holds something, and closed holding it
/// after `LOOT_OPENS` opens.
pub(super) fn loots() -> sim::probe::Checks {
    let press = 4 * PRESS_MS;
    let cases: [(&'static str, bool, u8, u64, Loot); 6] = [
        ("loot_opens_first", true, 0, 0, Loot::Open),
        ("loot_opens_an_empty_one_first", false, 0, 0, Loot::Open),
        ("loot_waits_for_the_take_all", true, 1, press / 2, Loot::Wait),
        ("loot_opens_again_while_it_holds", true, 1, press, Loot::Open),
        ("loot_closes_once_empty", false, 1, press / 2, Loot::Close),
        ("loot_closes_holding_after_its_opens", true, LOOT_OPENS, press, Loot::Close),
    ];
    cases
        .into_iter()
        .map(|(name, holds, opens, since, want)| {
            let (pressed_at, now) = if opens == 0 { (0, 1000) } else { (1000, 1000 + since) };
            let got = loot_step(holds, opens, now, pressed_at);
            let detail = format!("holds {holds}, {opens} opens, {since} ms since the last: {got:?}");
            (name, if got == want { Ok(detail) } else { Err(detail) })
        })
        .collect()
}

/// The remains a use of one dead loots (`pick_remains`), its own (1) lying
/// where it fell and a neighbour's (2) a metre off, as Tatooine's Dark Jedi
/// fell: its own while they hold something; once emptied by its take all,
/// still its own (to be closed), not the neighbour's; not yet opened and
/// emptied (another use's), the neighbour's; none past `REMAINS_M`.
pub(super) fn picks_remains() -> sim::probe::Checks {
    let remains = |index: u32, d: f32, holds: bool| Standing {
        index,
        at: [d, 0.0, 0.0],
        d,
        holds,
    };
    let far = REMAINS_M + 1.0;
    // Name, whether its own hold anything, the remains the use opened, how
    // far off the neighbour's stand, and the remains looted.
    type Case = (&'static str, bool, Option<u32>, f32, Option<u32>);
    let cases: [Case; 4] = [
        ("remains_own_first", true, None, 1.0, Some(1)),
        ("remains_opened_kept_once_emptied", false, Some(1), 1.0, Some(1)),
        ("remains_neighbours_when_own_emptied_before", false, None, 1.0, Some(2)),
        ("remains_none_past_their_reach", false, None, far, None),
    ];
    cases
        .into_iter()
        .map(|(name, own_holds, opened, neighbour_d, want)| {
            let got = pick_remains([remains(1, 0.0, own_holds), remains(2, neighbour_d, true)], opened)
                .map(|picked| picked.index);
            let detail = format!("own holds {own_holds}, opened {opened:?}, neighbour {neighbour_d} m off: {got:?}");
            (name, if got == want { Ok(detail) } else { Err(detail) })
        })
        .collect()
}

/// The walk to a target (`walk_for`): one made for another spot farther
/// than `REPLAN_M` off (a chase's, for its foe) is planned again; one made
/// for the target is kept.
pub(super) fn walks_for() -> sim::probe::Checks {
    let target = [0.0, 0.0, 0.0];
    let cases: [(&'static str, f32, bool); 2] = [
        ("walk_for_another_spot_planned_again", REPLAN_M + 2.0, true),
        ("walk_for_its_target_kept", REPLAN_M / 2.0, false),
    ];
    cases
        .into_iter()
        .map(|(name, off, replanned)| {
            let mut walker = Some(Walker::new([off / UNIT, 0.0, 0.0]));
            let planned = walk_for(&mut walker, target, || Walker::new(target)).goal != [off / UNIT, 0.0, 0.0];
            let detail = format!("a walk {off:.1} m off its target: planned again {planned}");
            (name, if planned == replanned { Ok(detail) } else { Err(detail) })
        })
        .collect()
}

/// The foe a fight takes (`Chase::pick`): the one it fights while that one
/// still fits, though another stands as near or nearer; else the nearest
/// that fits (none fought, the one fought left out or gone); but one that
/// fits at hand (0.8 m, within a blade's swing) before one fought out of it.
pub(super) fn picks() -> sim::probe::Checks {
    let (near, far, gone, hand) = (sim::SimId(1), sim::SimId(2), sim::SimId(3), sim::SimId(4));
    let apart = vec![(near, [17.55, 0.0, 0.0]), (far, [17.6, 0.0, 0.0])];
    let with_hand = [vec![(hand, [0.8, 0.0, 0.0])], apart.clone()].concat();
    type Case = (&'static str, bool, Option<sim::SimId>, Option<sim::SimId>, sim::SimId);
    let cases: [Case; 6] = [
        ("pick_keeps_the_foe_fought", false, Some(far), None, far),
        ("pick_takes_the_nearest_first", false, None, None, near),
        ("pick_leaves_the_foe_fought_once_it_no_longer_fits", false, Some(far), Some(far), near),
        ("pick_takes_the_nearest_once_the_foe_fought_is_gone", false, Some(gone), None, near),
        ("pick_takes_one_at_hand_before_the_foe_fought", true, Some(far), None, hand),
        ("pick_keeps_the_foe_fought_at_hand", true, Some(hand), None, hand),
    ];
    cases
        .into_iter()
        .map(|(name, at_hand, fought, unfit, expected)| {
            let chase = Chase {
                foe: fought,
                ..Chase::default()
            };
            let foes = if at_hand { with_hand.clone() } else { apart.clone() };
            let picked = chase
                .pick([0.0; 3], melee_m().1, foes, |(id, _)| Some(*id) != unfit)
                .map(|(id, _)| id);
            let detail = format!("fought {fought:?}, left out {unfit:?}: picked {picked:?}");
            (name, if picked == Some(expected) { Ok(detail) } else { Err(detail) })
        })
        .collect()
}

/// The foes a `fight 20` may take (`fight_foes`) while a foe 100 m off keeps
/// the party in combat. A beast 15 m from the player may be taken. The foe
/// 100 m off may be taken, as a player goes to help a companion. A beast 50 m
/// off that keeps no one in combat may not be taken, though it stands nearer
/// than the foe that stretched the fight's reach. A foe 15 m from where the
/// fight began may be taken, though the chase has led the player 60 m from
/// that place and 75 m from the foe (Dxun's camp, the Sith assassins the
/// departure waits for).
pub(super) fn fight_reach() -> sim::probe::Checks {
    let (near, keeper, between, behind) = (sim::SimId(1), sim::SimId(2), sim::SimId(3), sim::SimId(4));
    let foes = vec![
        (near, [15.0, 0.0, 0.0]),
        (between, [50.0, 0.0, 0.0]),
        (keeper, [100.0, 0.0, 0.0]),
        (behind, [-75.0, 0.0, 0.0]),
    ];
    let began = [-60.0, 0.0, 0.0];
    let taken: Vec<sim::SimId> = fight_foes(foes, [[0.0; 3], began], 20.0, &[keeper])
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    let detail = format!("taken {taken:?}");
    let cases: [(&'static str, sim::SimId, bool); 4] = [
        ("fight_takes_a_foe_within_its_radius", near, true),
        ("fight_takes_a_foe_near_where_it_began", behind, true),
        ("fight_takes_a_far_foe_keeping_the_party_in_combat", keeper, true),
        ("fight_leaves_a_far_foe_keeping_no_one_in_combat", between, false),
    ];
    cases
        .into_iter()
        .map(|(name, id, expected)| {
            let result = if taken.contains(&id) == expected {
                Ok(detail.clone())
            } else {
                Err(detail.clone())
            };
            (name, result)
        })
        .collect()
}

/// A door pressed this goal that stayed shut is not pressed again in
/// passing (`closed_door_near`), but the goal's own is; a use or an exit
/// whose way one shut
/// fights the foes near first (`fights_first`); a walk, or a use with no
/// door refused, does not. A use is answered by its target speaking before
/// any press, as by its door opening (`use_met`), but by no other talk.
pub(super) fn shut_doors(base: &Snapshot, level: &sim::Level) -> sim::probe::Checks {
    let mut snapshot = base.clone();
    let Some(me) = snapshot
        .entities
        .iter()
        .find(|e| e.kind == sim::Kind::Avatar(sim::PcSlot(0)))
        .copied()
    else {
        return vec![("door_refused_not_pressed", Err("no player on the arena".into()))];
    };
    let door = sim::EntityState {
        id: sim::SimId(u32::MAX - 2),
        kind: sim::Kind::Object(ObjectKind::Door, 0),
        position: [me.position[0] + 1.0, me.position[1], me.position[2]],
        player: None,
        object: Some(sim::ObjectState::default()),
        ..me
    };
    snapshot.entities.push(door);
    let (none, refused) = (BTreeSet::new(), BTreeSet::from([0]));
    let near = |refused: &BTreeSet<u32>, own: Option<u32>| {
        closed_door_near(&Here::new(level, &snapshot, refused), me.position, false, own)
            .map(|(i, _)| i)
    };
    let (pressed, passed, goal) = (near(&none, None), near(&refused, None), near(&refused, Some(0)));
    let at = || Target::Place([0.0, 0.0]);
    let decided = [
        fights_first(&Goal::Use(at()), false, true, true),
        fights_first(&Goal::Use(at()), false, true, false),
        fights_first(&Goal::Use(at()), true, true, false),
        fights_first(&Goal::Exit(at()), false, true, false),
        fights_first(&Goal::To(at()), false, true, true),
    ];
    // Its target speaking, its door opening, the press answered; nothing.
    let answers = [
        use_met((false, true), false),
        use_met((true, false), false),
        use_met((false, false), true),
        use_met((false, false), false),
    ];
    vec![
        (
            "use_met_by_its_target_speaking_unpressed",
            if answers == [true, true, true, false] {
                Ok(format!("spoke, opened, pressed, nothing: {answers:?}"))
            } else {
                Err(format!("spoke, opened, pressed, nothing: {answers:?}"))
            },
        ),
        (
            "door_refused_not_pressed",
            if pressed == Some(0) && passed.is_none() {
                Ok(format!("pressed {pressed:?}, once refused {passed:?}"))
            } else {
                Err(format!("pressed {pressed:?}, once refused {passed:?}"))
            },
        ),
        (
            "goal_door_pressed_again",
            if goal == Some(0) {
                Ok(format!("the goal's own door, refused: pressed {goal:?}"))
            } else {
                Err(format!("the goal's own door, refused: pressed {goal:?}"))
            },
        ),
        (
            "use_fights_past_a_shut_door",
            if decided == [true, true, false, true, false] {
                Ok(format!(
                    "use shut, use in combat, fought, exit in combat, walk shut: {decided:?}"
                ))
            } else {
                Err(format!(
                    "use shut, use in combat, fought, exit in combat, walk shut: {decided:?}"
                ))
            },
        ),
    ]
}

/// The checks of the walls a walk plans round (`TurnedBack`), for `kjk sim
/// probes --only "harness walls"`: on a 40 m by 20 m floor, a walker
/// standing a little into it going round a body; a trigger 2 m
/// wide across the way from the player to a goal 16 m east. Turned back by
/// it, the walk goes round it by its open end, no leg in it; with no open
/// end, through it. A trigger the player stood in while talking and was
/// jumped out of turned it back; one it walked out of did not. A body gone
/// round twice where it stands is walled and the way keeps clear of it; one
/// that moved between rounds is not; so is the floor ahead of a walk wedged
/// short of its corner (`TurnedBack::wedged`). A walk approached off the mesh makes for the floor it would from the mesh
/// (`Here::approach`). A walk to a way out keeps off one leading elsewhere
/// (`TurnedBack::keep_off_exits`), and a body sliding into that one, driven
/// another way, is held back (`exit_ahead`).
pub fn wall_probes() -> sim::probe::Checks {
    let mut world = match sim::SimWorld::new(sim::WorldConfig::one_seat(), sim::Level::arena()) {
        Ok(world) => world,
        Err(error) => return vec![("walls arena", Err(error.to_string()))],
    };
    let snapshot = world.snapshot();
    let floor: Vec<[[f32; 3]; 3]> = (-10..10)
        .flat_map(|i| (-5..5).map(move |j| (i as f32 * 2.0, j as f32 * 2.0)))
        .flat_map(|(x, y)| {
            let [a, b, c, d] =
                [[x, y], [x + 2.0, y], [x + 2.0, y + 2.0], [x, y + 2.0]].map(|[x, y]| [x, y, 0.0]);
            [[a, b, c], [a, c, d]]
        })
        .collect();
    let nav = collision::nav::NavMesh::build(&floor, sim::walk::CLEARANCE * UNIT);
    let level = world.level().clone().with_nav(nav);
    let origin = |x: f32, y: f32| [x / UNIT, y / UNIT, -sim::motion::SOLE_Z];
    let (from, to) = (origin(-8.0, 0.0), origin(8.0, 0.0));
    // The trigger across the way, from y -10 m to `reach`.
    let band = |reach: f32| ObjectData {
        kind: ObjectKind::Trigger,
        geometry: vec![
            [-1.0, -10.0, 0.0],
            [1.0, -10.0, 0.0],
            [1.0, reach, 0.0],
            [-1.0, reach, 0.0],
        ],
        ..ObjectData::unknown("band", [0.0; 3], 0.0)
    };
    // The way from `from` to `to` round `trigger`: whether it goes round
    // it, and whether any leg (sampled every 10 cm) enters it.
    let walk = |trigger: &ObjectData| {
        let walled: Arc<[bool]> = sim::walk::faces_under(&level, trigger).into();
        let refused = BTreeSet::new();
        let here = Here::new(&level, &snapshot, &refused).walled(&walled);
        let corners = here.route(from, to, true)?;
        let enters = std::iter::once(from)
            .chain(corners)
            .collect::<Vec<_>>()
            .windows(2)
            .any(|leg| {
                let (a, b) = (leg[0].map(|v| v * UNIT), leg[1].map(|v| v * UNIT));
                let steps = (flat(a, b) / 0.1).ceil().max(1.0) as usize;
                (0..=steps).any(|k| {
                    let t = k as f32 / steps as f32;
                    let at = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
                    sim::module::inside_outline(&trigger.geometry, at)
                })
            });
        Some((here.goes_round(from, to), enters))
    };
    let routed = |name: &'static str, reach: f32, round: bool| {
        let result = match walk(&band(reach)) {
            None => Err("no way to the goal".to_string()),
            Some((went_round, enters)) => {
                let detail = format!(
                    "a trigger to y {reach} m: round it {went_round}, a leg in it {enters}"
                );
                if went_round == round && enters != round {
                    Ok(detail)
                } else {
                    Err(detail)
                }
            }
        };
        (name, result)
    };
    // A conversation held at (0, 0) in trigger 7, then the player at
    // `after` and out of it: whether it turned the player back.
    let left = |name: &'static str, after: [f32; 3], turns: bool| {
        let mut turned = TurnedBack::default();
        let inside = BTreeSet::from([7]);
        turned.note("walls", [0.0; 3], true, || inside.clone());
        let back = turned.note("walls", after, false, BTreeSet::new);
        let detail = format!(
            "out of it {:.2} m on: turned back {back}, walls {:?}",
            flat([0.0; 3], after),
            turned.triggers
        );
        (
            name,
            if back == turns {
                Ok(detail)
            } else {
                Err(detail)
            },
        )
    };
    // A target a metre past the floor's east edge, which no way leads to,
    // approached by a player standing on the floor at (-8, 0) and by one
    // 2 m over it there (off the mesh: on furniture's rim): both make for
    // the same floor before it, one a way leads to from where the second
    // steps back on.
    let approached = {
        let refused = BTreeSet::new();
        let here = Here::new(&level, &snapshot, &refused);
        let target = [21.0, 0.0, 0.0];
        let player = |rise: f32| {
            let [x, y, z] = from;
            sim::motion::MotionState::standing([x, y, z + rise / UNIT], 0.0)
        };
        let (floor, rim) = (player(0.0), player(2.0));
        let goal = |player: &sim::motion::MotionState| here.approach(player, target).goal;
        let back_on = sim::walk::back_on(&level, rim.origin);
        let leads = back_on.is_some_and(|spot| here.leads(spot, goal(&rim)));
        let detail = format!(
            "from the floor to {:?}, from 2 m over it to {:?} (back on at {:?}): a way leads there {leads}",
            goal(&floor).map(|v| v * UNIT),
            goal(&rim).map(|v| v * UNIT),
            back_on.map(|spot| spot.map(|v| v * UNIT)),
        );
        (
            "approach_off_the_mesh_from_where_it_steps_back_on",
            if leads && goal(&rim) == goal(&floor) {
                Ok(detail)
            } else {
                Err(detail)
            },
        )
    };
    // A walker standing a few millimetres into the floor (Chuundar's
    // wooden throne room is uneven by that much), a body 1.5 m ahead on its
    // way: it finds a side to go round by, each side stood on the floor
    // there, not tested at the walker's own height (in the floor, every
    // side had failed and the player stayed pressed into Freyyr).
    let rounds = {
        let [x, y, z] = origin(-4.0, 6.0);
        let low = [x, y, z - 0.003 / UNIT];
        let player = sim::motion::MotionState::standing(low, 0.0);
        let body = origin(-2.5, 6.0);
        let goal = origin(2.0, 6.0);
        let mut walker = sim::walk::Walker::new(goal);
        walker.waypoint = Some(goal);
        walker.stalls = 1;
        walker.around(&level, &player, &[body]);
        let detail = format!(
            "making for {:?} round a body at {:?}",
            walker.waypoint.map(|v| v.map(|c| c * UNIT)),
            body.map(|c| c * UNIT)
        );
        (
            "walker_low_in_the_floor_goes_round_a_body",
            if walker.rounding { Ok(detail) } else { Err(detail) },
        )
    };
    // A placeable at (0, 4) with action points 0.7 m south and north of
    // it, used by the player at (-8, 0): its walk makes for the south one,
    // the one nearest the player (`Here::use_point`), not for the floor
    // before the placeable on the line from the player. The same placeable
    // standing at (0, -4), its facts still placed at (0, 4) (one made in
    // play, its template's facts): its north point, round where it stands.
    let used = {
        let refused = BTreeSet::new();
        let here = Here::new(&level, &snapshot, &refused);
        let bin = ObjectData {
            kind: ObjectKind::Placeable,
            use_points: vec![[0.0, -0.7, 0.0], [0.0, 0.7, 0.0]],
            ..ObjectData::unknown("bin", [0.0, 4.0, 0.0], 0.0)
        };
        let player = sim::motion::MotionState::standing(from, 0.0);
        let goal = |at: [f32; 3]| {
            let point = Here::use_point(from.map(|v| v * UNIT), at, Some(&bin));
            here.approach(&player, point).goal.map(|v| v * UNIT)
        };
        let (placed, made) = (goal([0.0, 4.0, 0.0]), goal([0.0, -4.0, 0.0]));
        let detail = format!("making for {placed:?}; made elsewhere, {made:?}");
        (
            "use_walks_to_the_nearest_action_point",
            if flat(placed, [0.0, 3.3, 0.0]) < 0.05 && flat(made, [0.0, -3.3, 0.0]) < 0.05 {
                Ok(detail)
            } else {
                Err(detail)
            },
        )
    };
    // A body standing at (0, 0) on the way from `from` to `to`, gone round
    // there twice (Moza in Chodo's office), and another gone round once at
    // (0, 4) and then a metre on: the first's faces are walled and the way
    // keeps a body's pass from it; the second, moved, is not; nor a hostile
    // one gone round twice at (0, -4) (a storm beast on Malachor).
    // How near (metres) the way from `from` to `to`, planned round what
    // `turned` walls, comes to `spot` (units), sampled every 10 cm.
    let nearest = |turned: &mut TurnedBack, spot: [f32; 3]| {
        turned.wall(&Here::new(&level, &snapshot, &BTreeSet::new()));
        let refused = BTreeSet::new();
        let here = Here::new(&level, &snapshot, &refused).walled(&turned.walled);
        let spot = spot.map(|v| v * UNIT);
        here.route(from, to, true).map(|corners| {
            std::iter::once(from)
                .chain(corners)
                .collect::<Vec<_>>()
                .windows(2)
                .flat_map(|leg| {
                    let (a, b) = (leg[0].map(|v| v * UNIT), leg[1].map(|v| v * UNIT));
                    let steps = (flat(a, b) / 0.1).ceil().max(1.0) as usize;
                    (0..=steps).map(move |k| {
                        let t = k as f32 / steps as f32;
                        flat([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, 0.0], spot)
                    })
                })
                .fold(f32::MAX, f32::min)
        })
    };
    let pass = 2.0 * sim::motion::HALF_WIDTH * UNIT;
    let walled_body = {
        let mut turned = TurnedBack::default();
        let (body, moving, foe) = (origin(0.0, 0.0), origin(0.0, 4.0), origin(0.0, -4.0));
        let once = turned.went_round(body, false);
        let moved = turned.went_round(moving, false) || turned.went_round(origin(1.0, 4.0), false);
        let hostile = turned.went_round(foe, true) || turned.went_round(foe, true);
        let twice = turned.went_round(body, false);
        let nearest = nearest(&mut turned, body);
        let detail = format!(
            "walled after one round {once}, a moved body {moved}, a hostile one {hostile}, after two {twice}; the way's nearest to it {nearest:?} m"
        );
        (
            "walk_walls_a_body_gone_round_twice_where_it_stands",
            if !once && !moved && !hostile && twice && nearest.is_some_and(|m| m >= pass) {
                Ok(detail)
            } else {
                Err(detail)
            },
        )
    };
    // A walk wedged at (-1.5, 0) making for a corner at (8, 0): the floor
    // `UNWEDGE_M` on towards it is walled at once, once, and the way keeps a
    // body's pass from it (Malachor's south buried ship, a drawn rock).
    let wedged = {
        let mut turned = TurnedBack::default();
        let spot = super::wedged_at(origin(-1.5, 0.0), to);
        let first = turned.wedged(spot);
        let again = turned.wedged(spot);
        let nearest = nearest(&mut turned, spot);
        let detail = format!(
            "walled at {:?}: first {first}, again {again}; the way's nearest to it {nearest:?} m",
            spot.map(|v| v * UNIT)
        );
        (
            "walk_walls_the_floor_where_it_wedged",
            if first && !again && nearest.is_some_and(|m| m >= pass) {
                Ok(detail)
            } else {
                Err(detail)
            },
        )
    };
    // The same floor walled and a walker at `from` making for `to`: its step
    // makes for the first corner of the way round the wall, as the goal's
    // routes do, not straight at `to` (a fight's chase planned through the
    // walls and went back into the Elders' compound's gap for good).
    let stepped = {
        let mut turned = TurnedBack::default();
        turned.wedged(super::wedged_at(origin(-1.5, 0.0), to));
        turned.wall(&Here::new(&level, &snapshot, &BTreeSet::new()));
        let refused = BTreeSet::new();
        let here = Here::new(&level, &snapshot, &refused).walled(&turned.walled);
        let player = sim::motion::MotionState::standing(from, 0.0);
        let mut walker = sim::walk::Walker::new(to);
        here.step(&mut walker, &player, 0);
        let metres_off = |at: [f32; 3]| flat(at.map(|v| v * UNIT), from.map(|v| v * UNIT));
        let round = here
            .route(from, to, true)
            .and_then(|corners| corners.into_iter().find(|corner| metres_off(*corner) > 0.1));
        let metres = |at: Option<[f32; 3]>| at.map(|at| at.map(|v| v * UNIT));
        let detail = format!(
            "making for {:?}, the way round's first corner {:?}",
            metres(walker.waypoint),
            metres(round)
        );
        let ok = round.is_some() && walker.waypoint == round && round != Some(to);
        ("walk_steps_round_the_floor_walled", if ok { Ok(detail) } else { Err(detail) })
    };
    // A walk backing off from a wedge walls the floor at once with a
    // placeable in its way and no creature; with nothing in its way, only
    // after stepping back to its corner twice; with a creature, never.
    // A way leads round the floor walled where a walk wedged at (-1.5, 0)
    // (`Here::leads_round`), but not round a band walled right across the
    // floor: a fight's chase wedged there on the level loses its foe
    // (Telos's Czerka site, the landing pad's only way down a corner the box
    // sticks at), one wedged against a placeable does not (`wedge_loses_foe`).
    let no_way_round = {
        let refused = BTreeSet::new();
        let here = Here::new(&level, &snapshot, &refused);
        let mut turned = TurnedBack::default();
        turned.wedged(super::wedged_at(origin(-1.5, 0.0), to));
        turned.wall(&here);
        let round_wedge = here.leads_round(&turned.walled, from, to);
        let across = sim::walk::faces_under(&level, &band(10.0));
        let round_band = here.leads_round(&across, from, to);
        // Lost only on the level's own wedge with no way round, never
        // against a placeable (Taris's Lower City, a junk pile).
        let loses = [(false, round_wedge), (false, round_band), (true, round_band)]
            .map(|(placeable, round)| super::wedge_loses_foe(placeable, || round));
        let detail = format!(
            "round the wedge's floor {round_wedge}; round a band across the floor {round_band}; \
             foe lost (wedge, band, band against a placeable) {loses:?}"
        );
        (
            "chase_finds_no_way_round_a_wedge_across_its_way",
            if round_wedge && !round_band && loses == [false, true, false] {
                Ok(detail)
            } else {
                Err(detail)
            },
        )
    };
    let placeable_wedge = {
        let cases = [
            ((false, true, 0), true),
            ((false, false, 1), false),
            ((false, false, 2), true),
            ((true, true, 2), false),
        ];
        let wrong: Vec<_> = cases
            .iter()
            .filter(|((creature, placeable, unwedges), walls)| {
                super::walls_wedge(*creature, *placeable, *unwedges) != *walls
            })
            .collect();
        let detail = format!("(creature, placeable, steps back) wrongly judged: {wrong:?}");
        (
            "walk_walls_a_wedge_against_a_placeable_at_once",
            if wrong.is_empty() { Ok(detail) } else { Err(detail) },
        )
    };
    // Ways out of a module: the band to y 5 m leading elsewhere, the goal's
    // own way out at the goal, and another of its tag and way at (-4, -6).
    let exits = sim::determinism::proving_ground().module().map(|module| {
        let out = |tag: &str, to: &str, at: [f32; 3], geometry: Vec<[f32; 3]>| ObjectData {
            kind: ObjectKind::Trigger,
            tag: tag.into(),
            link: Some(sim::module::Link {
                module: to.into(),
                tag: String::new(),
                destination: None,
            }),
            geometry,
            ..ObjectData::unknown(tag, at, 0.0)
        };
        let square = vec![[-0.5, -0.5, 0.0], [0.5, -0.5, 0.0], [0.5, 0.5, 0.0], [-0.5, 0.5, 0.0]];
        let placements = [
            out("other", "elsewhere", [0.0; 3], band(5.0).geometry),
            out("own", "there", [8.0, 0.0, 0.0], square.clone()),
            out("own", "there", [-4.0, -6.0, 0.0], square),
        ];
        level.clone().with_module(sim::module::ModuleData {
            placements: placements.into_iter().map(sim::module::Placement::Own).collect(),
            ..(**module).clone()
        })
    });
    let check = |name: &'static str, ok: bool, detail: String| (name, if ok { Ok(detail) } else { Err(detail) });
    // The walk to the goal's own way out keeps off the other way out, by its
    // open end, and off no way out of its own.
    let kept_off = exits.as_ref().map_or_else(
        || ("walk_keeps_off_the_ways_out_it_is_not_to_take", Err("the proving ground has no module".into())),
        |level| {
            let refused = BTreeSet::new();
            let mut turned = TurnedBack::default();
            let walled = turned.keep_off_exits(&Here::new(level, &snapshot, &refused), Some(1));
            let here = Here::new(level, &snapshot, &refused).walled(&turned.walled);
            let kept: Vec<u32> = turned.exits.iter().flat_map(|(_, exits)| exits).copied().collect();
            let enters = here.route(from, to, true).is_some_and(|corners| {
                std::iter::once(from).chain(corners).any(|corner| {
                    let [x, y, _] = corner.map(|v| v * UNIT);
                    x.abs() < 1.0 && y < 5.0
                })
            });
            let round = here.goes_round(from, to);
            check(
                "walk_keeps_off_the_ways_out_it_is_not_to_take",
                walled && kept == [0] && round && !enters,
                format!("walled {walled}, kept off {kept:?}, round {round}, a corner in the other {enters}"),
            )
        },
    );
    // The way back into a module a fight took the player out of.
    let way_back = exits.as_ref().map_or_else(
        || ("way_back_leads_to_the_module_left", Err("the proving ground has no module".into())),
        |level| {
            let refused = BTreeSet::new();
            let here = Here::new(level, &snapshot, &refused);
            let ways = ["THERE", "elsewhere", "nowhere"].map(|module| here.way_to(module, [7.0, 0.0, 0.0]));
            check(
                "way_back_leads_to_the_module_left",
                ways.each_ref().map(Option::as_deref) == [Some("own"), Some("other"), None],
                format!("{ways:?}"),
            )
        },
    );
    // A body half its slide west of the other way out, driven north but
    // sliding east (a backing off), is held back; sliding north it is not.
    let guarded = exits.as_ref().map_or_else(
        || ("exit_guard_holds_a_slide_across_a_way_out", Err("the proving ground has no module".into())),
        |level| {
            let refused = BTreeSet::new();
            let here = Here::new(level, &snapshot, &refused);
            let speed = 199.0;
            let slide = speed / sim::motion::FRICTION * UNIT;
            let at = origin(-1.0 - slide / 2.0, 0.0).map(|v| v * UNIT);
            let north = Command {
                forward: 127,
                ..Command::default()
            };
            let ahead = |velocity: [f32; 3]| exit_ahead(&here, at, velocity, 90.0, &north, Some(1));
            let (east, up) = (ahead([speed, 0.0, 0.0]), ahead([0.0, speed, 0.0]));
            check(
                "exit_guard_holds_a_slide_across_a_way_out",
                east == Some(Ahead::Slides) && up.is_none(),
                format!("sliding east {east:?}, north {up:?}"),
            )
        },
    );
    vec![
        rounds,
        used,
        walled_body,
        wedged,
        stepped,
        no_way_round,
        placeable_wedge,
        kept_off,
        way_back,
        guarded,
        routed("walk_goes_round_a_trigger_that_turned_it_back", 5.0, true),
        routed("walk_goes_through_one_with_no_way_round", 10.0, false),
        left(
            "jumped_out_of_a_talking_trigger_turns_back",
            [0.0, 5.9, 0.0],
            true,
        ),
        left("walked_out_of_one_does_not", [0.0, 0.05, 0.0], false),
        approached,
        walks_off_an_open_edge(),
    ]
}

/// A player stranded 3 m up on a slab, as Darth Bandon's Force Choke left
/// one on the pipes under the Hrakert station's ceiling. The slab runs
/// from x -4 m to 1.5 m and from y -1.5 m to 1.5 m. A wall stands over the
/// floor east of x 1.5 m, from 1 m up, and a ceiling lies a little more
/// than a body's height over the slab, too low for a body lifted a step.
/// The nearest floor on the mesh lies under the wall. The player walks off
/// the slab's open north or south edge, not at the wall.
fn walks_off_an_open_edge() -> (&'static str, Result<String, String>) {
    const NAME: &str = "stranded_player_walks_off_an_open_edge";
    const CELL: f32 = 0.5;
    const SLAB: ([f32; 3], [f32; 3]) = ([-4.0, -1.5, 2.7], [1.5, 1.5, 3.0]);
    const WALL: ([f32; 3], [f32; 3]) = ([1.5, -4.0, 1.0], [2.0, 4.0, 6.0]);
    const CEILING: ([f32; 3], [f32; 3]) = ([-4.0, -4.0, 4.9], [4.0, 4.0, 5.2]);
    let under_slab = |x: f32, y: f32| x < SLAB.1[0] && (SLAB.0[1]..SLAB.1[1]).contains(&y);
    let cells: Vec<(f32, f32)> = (-8..8)
        .flat_map(|i| (-8..8).map(move |j| (i as f32 * CELL, j as f32 * CELL)))
        .collect();
    let cell = |&(x, y): &(f32, f32)| {
        let [a, b, c, d] = [[x, y], [x + CELL, y], [x + CELL, y + CELL], [x, y + CELL]].map(|[x, y]| [x, y, 0.0]);
        [[a, b, c], [a, c, d]]
    };
    let floor: Vec<[[f32; 3]; 3]> = cells.iter().flat_map(cell).collect();
    // No floor of the mesh under the slab, as the furniture check covers it.
    let walkable: Vec<[[f32; 3]; 3]> = cells.iter().filter(|(x, y)| !under_slab(*x, *y)).flat_map(cell).collect();
    let mut builder = collision::LevelBuilder::new();
    let solid = collision::Tag::level(collision::Contents::SOLID, 1);
    for &triangle in &floor {
        builder.triangle(triangle, solid);
    }
    for (min, max) in [SLAB, WALL, CEILING] {
        builder.aabb(min, max, solid);
    }
    let level = sim::Level::new(
        "edge",
        Arc::new(builder.build()),
        Arc::new(sim::motion::AnimTable::stand_in()),
    )
    .with_nav(collision::nav::NavMesh::build(&walkable, sim::walk::CLEARANCE * UNIT));
    // Resting a hair over the slab, as a body's ground trace leaves it.
    const REST_M: f32 = 0.01;
    let on_slab = [0.5 / UNIT, 0.0, (SLAB.1[2] + REST_M) / UNIT - sim::motion::SOLE_Z];
    let player = sim::motion::MotionState::standing(on_slab, 180.0);
    let Some(floor) = sim::walk::back_on(&level, player.origin) else {
        return (NAME, Err("on the mesh on the slab".into()));
    };
    let to = back_down(&level, &player, floor);
    let at_floor = drops_onto_mesh(&level, player.origin, floor);
    let [x, y, _] = to.map(|v| v * UNIT);
    let detail = format!(
        "the nearest floor at {:?} (dropped onto from the slab: {at_floor}), walks to ({x:.2}, {y:.2})",
        floor.map(|v| v * UNIT)
    );
    let off = y.abs() > SLAB.1[1] && x < WALL.0[0] && drops_onto_mesh(&level, player.origin, to);
    (NAME, if off && !at_floor { Ok(detail) } else { Err(detail) })
}

// The checks of where a `use` looks for one fallen (`note_fallen`), for
// `kjk sim probes --only "harness fallen"`: a creature lying dead, then
// taken with its remains to stand where it was (`Bag::at`), then its body
// moved 7 m as it fades and its corpse's entry gone (the remains made: a
// Sith thug on Korriban, shoved by the player, its medallion's remains left
// 5.7 m from where the harness last saw the body, the loot goal met as one
// that left nothing). It is looked for where its remains stand, and a use
// finding none holding anything is done only once it emptied them; one
// taken without remains to come is done (Tatooine's dune Dark Jedi).

/// A fight's quiet waits on a conversation with the party queued behind a
/// creature's other actions, not on one with someone else; a `talk` waits
/// on one coming nearer (`nearer_probes`).
pub fn quiet_probes() -> sim::probe::Checks {
    use sim::script::actions::{Action, Queued};
    let queued = |with: u32| {
        BTreeMap::from([(
            7,
            vec![
                Queued {
                    action: Action::Hold { talk: None },
                    started_ms: Some(0),
                },
                Queued {
                    action: Action::Converse {
                        with: ObjectId(with),
                        dialog: String::new(),
                        asker: None,
                        cue: None,
                        after_talk: None,
                    },
                    started_ms: None,
                },
            ],
        )])
    };
    [
        ("fight_quiet_waits_on_a_queued_talk", queued(1), true),
        ("fight_quiet_ignores_talk_with_others", queued(9), false),
        ("fight_quiet_without_talk", BTreeMap::new(), false),
    ]
    .into_iter()
    .map(|(name, actions, want)| {
        let coming = talk_coming(&actions, &[0, 1]);
        let detail = format!("a conversation coming {coming}");
        (name, if coming == want { Ok(detail) } else { Err(detail) })
    })
    .chain(nearer_probes())
    .chain(charge_probes())
    .chain(mover_probes())
    .chain(turn_probes())
    .chain(handover_probes())
    .collect()
}

/// In co-op, a goal that a seat could not do goes to the next seat in turn
/// that can do it (`TurnTracker::hand_over_to`). Each case names the seats
/// that can do the goal, and the seats that try it in order, from seat 2 on.
/// Every seat tries once, and the next goal starts afresh.
fn handover_probes() -> sim::probe::Checks {
    [
        ("goal_passed_on_to_each_seat_once", [0, 1, 2, 3].as_slice(), [2, 1, 3, 0].as_slice()),
        ("goal_passed_on_only_to_seats_that_can", &[0, 2], &[2, 0]),
        ("goal_not_passed_on_with_nobody_else", &[2], &[2]),
    ]
    .into_iter()
    .map(|(name, can, want)| {
        let mut turns = super::coop::TurnTracker::new(4);
        let mut rounds = Vec::new();
        for _ in 0..2 {
            turns.switch_to(Seat(2));
            let mut seats = vec![2];
            while let Some(next) = turns.hand_over_to(|seat| can.contains(&seat.0)) {
                seats.push(next.0);
                turns.switch_to(next);
            }
            turns.finish_goal(&Goal::To(Target::Place([0.0, 0.0])), false);
            rounds.push(seats);
        }
        let detail = format!("the seats that tried each goal: {rounds:?}");
        let right = rounds.iter().all(|seats| seats == want);
        (name, if right { Ok(detail) } else { Err(detail) })
    })
    .collect()
}

/// In co-op, a goal goes to the first seat in turn that can do it and has a
/// way to it (`seat_for`). The cases have four seats, and a guest is asked
/// first. Each case names the seats that can do the goal and those that have a
/// way to it.
fn turn_probes() -> sim::probe::Checks {
    let turns = super::coop::TurnTracker::new(4);
    [
        ("turn_of_the_preferred_guest", [0, 1, 2, 3].as_slice(), [0, 1, 2, 3].as_slice(), 1),
        ("turn_passes_a_guest_who_cannot_do_it", &[0, 2, 3], &[0, 1, 2, 3], 2),
        ("turn_passes_a_guest_shut_outside", &[0, 1, 2, 3], &[0, 3], 3),
        ("turn_of_the_protagonist_shut_inside", &[0, 1, 2, 3], &[0], 0),
        ("turn_kept_when_no_way_leads_there_yet", &[0, 1, 2, 3], &[], 1),
    ]
    .into_iter()
    .map(|(name, able, reaches, want)| {
        let seat = super::coop::seat_for(
            turns.in_turn(),
            |seat| able.contains(&seat.0),
            |seat| reaches.contains(&seat.0),
        );
        let detail = format!("seat {} does it", seat.0);
        (name, if seat == Seat(want) { Ok(detail) } else { Err(detail) })
    })
    .collect()
}

/// In co-op, a heal, a power, equipping and using an item leave the body
/// where it stands. They keep the seat of the walk before them, so a
/// `disarm` after them goes to the guest beside the mine
/// (`TurnTracker::finish_goal`). A new walk takes the seat that did it. The
/// guest also stays in place while the protagonist does one of those goals
/// (`TurnTracker::keeps_place`).
fn mover_probes() -> sim::probe::Checks {
    let walk = Goal::To(Target::Place([0.0, 0.0]));
    [
        ("mover_kept_across_a_heal", Goal::Heal(8), Seat(2)),
        ("mover_kept_across_a_power", Goal::Cast(8), Seat(2)),
        ("mover_kept_across_an_equip", Goal::Equip(None), Seat(2)),
        ("mover_kept_across_an_item", Goal::UseItem(String::new()), Seat(2)),
        ("mover_taken_by_a_new_walk", walk.clone(), Seat(0)),
    ]
    .into_iter()
    .map(|(name, between, want)| {
        let mut turns = super::coop::TurnTracker::new(4);
        turns.switch_to(Seat(2));
        turns.finish_goal(&walk, true);
        turns.switch_to(Seat(0));
        let kept = turns.keeps_place(Seat(2), &between);
        turns.finish_goal(&between, true);
        let mover = turns.last_mover();
        let detail = format!("the last mover {mover:?}, the guest kept in place {kept}");
        let right = mover == Some(want) && kept == (want == Seat(2));
        (name, if right { Ok(detail) } else { Err(detail) })
    })
    .collect()
}

/// A fight in multi-PC co-op keeps as a foe a hostile creature with an attack
/// on a party body queued (`charging`). A creature attacking someone else, a
/// passive attack, a creature that is not hostile, and a plot creature are
/// not taken.
fn charge_probes() -> sim::probe::Checks {
    use sim::script::actions::{Action, Queued};
    let creature = |hostile: bool, plot: bool| Creature {
        id: sim::SimId(7),
        index: 7,
        at: [0.0; 3],
        hostile,
        plot,
        target: None,
    };
    let attack = |target: u32, passive: bool| {
        BTreeMap::from([(
            7,
            vec![Queued {
                action: Action::Attack { target: ObjectId(target), passive },
                started_ms: None,
            }],
        )])
    };
    [
        ("fight_takes_a_charger", creature(true, false), attack(1, false), true),
        ("fight_skips_an_attack_on_others", creature(true, false), attack(9, false), false),
        ("fight_skips_a_passive_attack", creature(true, false), attack(1, true), false),
        ("fight_skips_a_friendly_charger", creature(false, false), attack(1, false), false),
        ("fight_skips_a_plot_charger", creature(true, true), attack(1, false), false),
    ]
    .into_iter()
    .map(|(name, creature, actions, want)| {
        let taken = !charging(&[creature], &actions, &[0, 1]).is_empty();
        let detail = format!("a charger taken {taken}");
        (name, if taken == want { Ok(detail) } else { Err(detail) })
    })
    .collect()
}

/// A `talk` waits on a conversation queued behind a creature's other
/// actions while they get done: one behind two, then behind one, is nearer;
/// behind the same one, or another's, is not.
fn nearer_probes() -> sim::probe::Checks {
    use sim::script::actions::{Action, Queued};
    let queue = |ahead: usize, with: u32| {
        let wait = Queued {
            action: Action::Hold { talk: None },
            started_ms: None,
        };
        let talk = Queued {
            action: Action::Converse {
                with: ObjectId(with),
                dialog: String::new(),
                asker: None,
                cue: None,
                after_talk: None,
            },
            started_ms: None,
        };
        let mut queued = vec![wait; ahead];
        queued.push(talk);
        BTreeMap::from([(7, queued)])
    };
    [
        ("talk_nearer_as_the_actions_before_it_end", queue(2, 1), queue(1, 1), true),
        ("talk_no_nearer_behind_the_same_actions", queue(1, 1), queue(1, 1), false),
        ("talk_with_others_never_nearer", queue(2, 9), queue(1, 9), false),
    ]
    .into_iter()
    .map(|(name, before, after, want)| {
        let (was, is) = (talk_behind(&before, &[0, 1]), talk_behind(&after, &[0, 1]));
        let nearer = nearer(was, is);
        let detail = format!("behind {was:?} then {is:?}: nearer {nearer}");
        (name, if nearer == want { Ok(detail) } else { Err(detail) })
    })
    .collect()
}

/// A use waits on a foe fighting a companion more than `STRAY_M` from the
/// player (the Leviathan's trooper at Carth 27 m from the hangar lift),
/// reaching as far as the farthest such foe; not on one fighting the
/// player, nor one at a companion beside it.
pub fn straggle_probes() -> sim::probe::Checks {
    let (player, carth, bastila) = (sim::SimId(1), sim::SimId(2), sim::SimId(3));
    let mates = [(carth, [27.0, 0.0, 0.0]), (bastila, [4.0, 0.0, 0.0])];
    let keeper = |id: u32, x: f32, target: sim::SimId| Keeper {
        id: sim::SimId(id),
        at: [x, 0.0, 0.0],
        tag: String::new(),
        target: Some(target),
        plot: false,
        near: (String::new(), 0.0),
    };
    let cases: [(&'static str, Vec<Keeper>, Option<f32>); 4] = [
        ("use_waits_on_a_companions_fight_far_off", vec![keeper(9, 29.0, carth)], Some(30.0)),
        (
            "use_waits_reaching_the_farthest",
            vec![keeper(9, 29.0, carth), keeper(10, 33.0, carth)],
            Some(34.0),
        ),
        ("use_not_held_by_a_fight_at_hand", vec![keeper(9, 5.0, bastila)], None),
        ("use_not_held_by_a_foe_at_the_player", vec![keeper(9, 12.0, player)], None),
    ];
    cases
        .into_iter()
        .map(|(name, keepers, want)| {
            let got = straggling(&keepers, &mates, [0.0; 3]);
            let detail = format!("waits to {got:?} m");
            (name, if got == want { Ok(detail) } else { Err(detail) })
        })
        .collect()
}

pub fn fallen_probes() -> sim::probe::Checks {
    use sim::remains::{Bag, Corpse};
    let mut world = match sim::SimWorld::new(sim::WorldConfig::one_seat(), sim::Level::arena()) {
        Ok(world) => world,
        Err(error) => return vec![("fallen arena", Err(error.to_string()))],
    };
    let base = world.snapshot();
    let Some(me) = base
        .entities
        .iter()
        .find(|e| e.kind == sim::Kind::Avatar(sim::PcSlot(0)))
        .copied()
    else {
        return vec![("fallen arena", Err("no player on the arena".into()))];
    };
    let id = sim::SimId(u32::MAX - 1);
    // The snapshot with the dead creature lying at `at`.
    let lying = |at: [f32; 3]| {
        let mut snapshot = base.clone();
        let fighter = me.fighter.map(|fighter| sim::combat::Fighter {
            life: sim::combat::Life::Dead,
            ..fighter
        });
        snapshot.entities.push(sim::EntityState {
            id,
            kind: sim::Kind::Object(ObjectKind::Creature, 0),
            position: at,
            fighter,
            ..me
        });
        snapshot
    };
    let corpse = |bag: Option<[f32; 3]>| {
        BTreeMap::from([(
            id.0,
            Corpse {
                due_ms: 0,
                bag: bag.map(|at| Bag { row: 0, at, yaw: 0.0 }),
                died_ms: 0,
                waits: Vec::new(),
            },
        )])
    };
    let (fell_at, taken_at, shoved_to) = ([2.0, 0.0, 0.0], [2.0, 0.0, -0.6], [-5.0, 0.0, 0.0]);
    // The steps it is seen in: lying, taken (its remains to come, or none),
    // moved on as it fades and its entry gone.
    let seen = |bag: Option<[f32; 3]>| {
        let mut fallen = BTreeMap::new();
        note_fallen(&mut fallen, &lying(fell_at), &BTreeMap::new());
        note_fallen(&mut fallen, &lying(fell_at), &corpse(bag));
        note_fallen(&mut fallen, &lying(shoved_to), &BTreeMap::new());
        fallen.get(&0).copied()
    };
    // Where it is looked for, and whether a use not finding its remains
    // holding anything is done, having emptied them (`taken`) or not.
    let case = |name: &'static str, bag: Option<[f32; 3]>, taken: bool, at: [f32; 3], done: bool| {
        let result = match seen(bag) {
            None => Err("not seen fallen".to_string()),
            Some(fell) => {
                let used = fell.used(taken, &BTreeMap::new());
                let detail = format!(
                    "looked for at {:?}, emptied by the use {taken}: done {used}",
                    fell.at
                );
                if fell.at == at && used == done {
                    Ok(detail)
                } else {
                    Err(detail)
                }
            }
        };
        (name, result)
    };
    vec![
        case("fallen_looked_for_where_its_remains_stand", Some(taken_at), false, taken_at, false),
        case("fallen_remains_emptied_by_the_use", Some(taken_at), true, taken_at, true),
        case("fallen_without_remains_left_nothing", None, false, shoved_to, true),
    ]
}

/// The probes of the harness's weapon draw (`gear::strongest`, as `bash`
/// and the swap back from a gun draw): of the weapons carried, the
/// strongest of the kind asked for that the wielder is trained for; a
/// vibroblade passed over by one without melee proficiency (Mira), who then
/// draws her blaster, the gun asked for when no blade is trained for; a
/// weapon for the left hand alone never drawn into the right; a tie to the
/// first carried.
pub fn draw_probes() -> sim::probe::Checks {
    use sim::combat::sheet::{Blaster, Delivery, Rows, Weapon, feats};
    use sim::inventory::slots;
    let made = |item: u32, delivery: Delivery, dice: u8, die: u8, need: u16, slot: u8| {
        let weapon = Weapon {
            delivery,
            dice,
            die,
            ..Weapon::UNARMED
        };
        (item, weapon, vec![need], 1 << slot)
    };
    let carried = [
        made(1, Delivery::Melee, 1, 6, feats::PROFICIENCY_MELEE, slots::RIGHT_WEAPON),
        made(2, Delivery::Melee, 2, 6, feats::PROFICIENCY_MELEE, slots::RIGHT_WEAPON),
        made(3, Delivery::Melee, 3, 8, feats::PROFICIENCY_MELEE, slots::LEFT_WEAPON),
        made(4, Delivery::Blaster(Blaster::Pistol), 1, 6, feats::PROFICIENCY_BLASTER, slots::RIGHT_WEAPON),
        made(5, Delivery::Blaster(Blaster::Pistol), 1, 6, feats::PROFICIENCY_BLASTER, slots::RIGHT_WEAPON),
    ];
    let trained = |rows: &[u16]| rows.iter().fold(Rows::<8>::default(),|all, row| all.with(*row));
    let soldier = trained(&[feats::PROFICIENCY_MELEE, feats::PROFICIENCY_BLASTER]);
    let scout = trained(&[feats::PROFICIENCY_BLASTER]);
    let all = trained(&[feats::PROFICIENCY_ALL]);
    let draws = |feats: Option<&Rows<8>>| {
        let blade = super::gear::strongest(&carried, feats, true);
        (blade, blade.or_else(|| super::gear::strongest(&carried, feats, false)))
    };
    let (soldier_blade, _) = draws(Some(&soldier));
    let (scout_blade, scout_draw) = draws(Some(&scout));
    let (all_blade, _) = draws(Some(&all));
    let (sheetless_blade, _) = draws(None);
    // A rifle limited to two feats (Iziz's escape: `w_brifle_18`), weighed
    // for one with neither, one with the second, and one with Proficiency
    // All.
    let limited = {
        use sim::inventory::properties::Limit;
        let limits = [Limit::Feat(33), Limit::Feat(47), Limit::Class(1)];
        [scout, trained(&[47]), all].map(|feats| super::gear::feat_limits_met(&feats, &limits))
    };
    vec![
        (
            "draw_passes_over_a_gun_of_feats_not_trained",
            sim::probe::check(
                limited == [false, true, true],
                format!("limited to feats 33 or 47: untrained, trained in 47, Proficiency All: {limited:?}"),
            ),
        ),
        (
            "draw_strongest_trained_blade",
            sim::probe::check(
                soldier_blade == Some(2),
                format!("one trained in melee draws the 2d6 vibroblade, not the 1d6 or the left hand's 3d8: {soldier_blade:?}"),
            ),
        ),
        (
            "draw_passes_over_untrained_blade",
            sim::probe::check(
                scout_blade.is_none() && scout_draw == Some(4),
                format!("one without melee proficiency draws no blade ({scout_blade:?}) and her first blaster instead ({scout_draw:?})"),
            ),
        ),
        (
            "draw_proficiency_all",
            sim::probe::check(
                all_blade == Some(2) && sheetless_blade == Some(2),
                format!("Proficiency All trains every weapon ({all_blade:?}), and with no sheet nothing is passed over ({sheetless_blade:?})"),
            ),
        ),
    ]
}
