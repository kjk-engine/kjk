//! The inside of a ship flies with the ship. Its origin follows an entity in
//! another cell, and who goes through the airlock keeps the ship's speed.

use std::sync::Arc;

use collision::UNIT;
use sim::combat::Sheet;
use sim::combat::fighter::Life;
use sim::combat::missiles::Missile;
use sim::interest::{AddedInterest, Doors};
use sim::{
    CellFrame, CellId, CellKind, Command, EntityState, FRAME_STEP_MM, FrameMotion, Level,
    PortalSpec, Seat, SimId, StepReason, TickInput, Universe, WorldConfig, frame_xform,
};

use crate::origins::{millimetres, outside, space};
use crate::waits::{lock, ready};
use crate::{
    A, APART, B, C, arenas, avatar, commoner, edit, load_cells, origin, portal, save, shot,
    snapshot, step, universe,
};

/// The frame of the inside of a ship whose hull is `entity` in `cell`.
pub(crate) fn inside(id: CellId, cell: CellId, entity: SimId) -> CellFrame {
    let mut frame = CellFrame::root(id).of_kind(CellKind::Interior);
    frame.motion = FrameMotion::Anchored { cell, entity };
    frame
}

/// A ship that flies through open space along X, in cell A. Cell B is its
/// inside, with an airlock into space.
struct Ship {
    universe: Universe,
    hull: SimId,
    /// Who is on board: a player, who walks to the airlock, and a shot.
    aboard: [SimId; 2],
    turned: bool,
}

/// Where something is: its cell, and its place in millimetres and its velocity
/// in metres per second as the ship's hull measures them.
type Seen = (CellId, [f64; 3], [f64; 3]);

impl Ship {
    fn new(metres_per_second: f32) -> Self {
        let mut universe = outside(space(), 1, Sheet::dev_jedi());
        let now = universe.campaign().clock.time_ms;
        let player = avatar(&mut universe, Seat(0));
        let flies = |owner, base, velocity| Missile {
            from_ms: now,
            ..shot(owner, base, velocity)
        };
        let place = APART.map(|units| units as f32);
        let hull = flies(player, place, [metres_per_second / UNIT, 0.0, 0.0]);
        let hull = (universe.spawn_bolt_in_cell(A, hull)).expect("the cell has ids left");
        (universe.activate_cell(
            B,
            inside(B, A, hull),
            Level::arena(),
            WorldConfig::one_seat(),
        ))
        .expect("room for it");
        universe
            .add_portal(portal())
            .expect("a portal within the limits");
        assert!(universe.rehome_entity(player, A, B));
        edit(&mut universe, B, |snapshot| {
            let body = (snapshot.entities.iter_mut()).find(|entity| entity.id == player);
            let body = body.and_then(|body| body.player.as_mut()).expect("body");
            body.origin = [-60.0, 0.0, 40.0];
            body.velocity = [0.0; 3];
        });
        let shot = flies(player, [90.0, 40.0, 60.0], [-2_000.0, 0.0, 0.0]);
        let shot = (universe.spawn_bolt_in_cell(B, shot)).expect("the cell has ids left");
        Self {
            universe,
            hull,
            aboard: [player, shot],
            turned: false,
        }
    }

    fn state(&mut self, cell: CellId, id: SimId) -> Option<EntityState> {
        snapshot(&mut self.universe, cell).get(id).cloned()
    }

    /// The player walks out of the airlock. In space the player turns round and
    /// drifts back. Space's origin stays near the ship.
    fn step(&mut self, tick: u64) -> [Seen; 2] {
        let mut input = TickInput::default();
        if !self.turned {
            let walk = Command {
                angles: sim::moves::view_angles(0.0, 180.0),
                forward: 127,
                ..Command::default()
            };
            input.insert(Seat(0), walk);
        }
        (self.universe).step(tick, &input, 8, StepReason::Authority);
        let hull = self.state(A, self.hull).expect("the ship flies on");
        if millimetres(&hull)[0] > FRAME_STEP_MM as f64 / 2.0 {
            (self.universe.rebase_frame(A, [1, 0, 0])).expect("nothing is built in space");
        }
        let hull = self.state(A, self.hull).expect("the ship flies on");
        let [player, _] = self.aboard;
        if !self.turned && self.universe.seat_cell(Seat(0)) == Some(A) {
            self.turned = true;
            edit(&mut self.universe, A, |snapshot| {
                let body = (snapshot.entities.iter_mut()).find(|entity| entity.id == player);
                let body = body.and_then(|body| body.player.as_mut()).expect("body");
                body.velocity[0] = 2.0 * (hull.velocity[0] / UNIT) - body.velocity[0];
            });
        }
        self.aboard.map(|id| self.seen(&hull, id))
    }

    fn seen(&mut self, hull: &EntityState, id: SimId) -> Seen {
        let found = [A, B].map(|cell| Some((cell, self.state(cell, id)?)));
        let (cell, state) = found.into_iter().flatten().next().expect("it is somewhere");
        let way = frame_xform(self.universe.frames(), cell, A).expect("known cells");
        let (at, hull_at) = (millimetres(&state), millimetres(hull));
        // The inside of the ship is as fast as the hull.
        let base = if cell == A { hull.velocity } else { [0.0; 3] };
        (
            cell,
            std::array::from_fn(|axis| at[axis] + way.delta_mm[axis] as f64 - hull_at[axis]),
            std::array::from_fn(|axis| f64::from(state.velocity[axis]) - f64::from(base[axis])),
        )
    }
}

/// What a co-op host tells its clients of the airlock does not change while the
/// ship flies and space's origin moves, so it is sent only once. The client
/// adds the frames that it knows and has the airlock where it is.
#[test]
fn a_flying_airlock_is_told_only_once() {
    let mut ship = Ship::new(3_000.0);
    let told = |ship: &Ship| {
        let (portal, frames) = (&ship.universe.portals()[0], ship.universe.frames());
        let told = portal.at_rest(frames).expect("small numbers");
        assert_eq!(told.placed(frames).as_ref(), Some(portal));
        (told, portal.clone())
    };
    let (first, start) = told(&ship);
    for tick in 2..90 {
        ship.step(tick);
        assert_eq!(told(&ship).0, first, "tick {tick}");
    }
    assert_ne!(told(&ship).1, start, "the airlock flew");
    assert_ne!(ship.universe.frames()[&A].moved_steps, [0; 3]);
    // A client that does not know the inside of the ship has no place for it.
    let mut outside = ship.universe.frames().clone();
    outside.remove(&B);
    assert_eq!(first.placed(&outside), None);
}

/// A character's movement rounds its speed to whole units per second. In a cell
/// that does not move with the ship it is thus up to half a unit per second
/// faster or slower than it should be.
const ROUNDED_SPEED: f64 = 0.5 * 0.0254;

/// A player with a drawn lightsaber and a shot go through the airlock of a ship
/// at 3,000 m/s, and the player comes back. All of it looks the same on board as
/// when the ship stands still, also when the game is saved and loaded on the
/// way.
#[test]
fn an_airlock_works_at_three_kilometres_per_second() {
    let [mut still, mut fast] = [0.0, 3_000.0].map(Ship::new);
    let (mut cells, mut place_mm, mut speed) = (vec![[B, B]], 0.0_f64, 0.0_f64);
    let (mut crossing_mm, mut outside_s) = (0.0_f64, 0.0);
    for tick in 2..90_u64 {
        if tick.is_multiple_of(20) {
            let head = save(&mut fast.universe);
            let level = |cell| if cell == A { space() } else { Level::arena() };
            fast.universe = load_cells(&head, level);
        }
        let (seen, expected) = (fast.step(tick), still.step(tick));
        let mut now_mm = 0.0_f64;
        for ((cell, at, velocity), (its_cell, its_at, its_velocity)) in
            seen.into_iter().zip(expected)
        {
            assert_eq!(cell, its_cell, "tick {tick}");
            for axis in 0..3 {
                now_mm = now_mm.max((at[axis] - its_at[axis]).abs());
                speed = speed.max((velocity[axis] - its_velocity[axis]).abs());
            }
        }
        let now = seen.map(|(cell, ..)| cell);
        if cells.last() != Some(&now) {
            cells.push(now);
            // The first way out comes before any time in space.
            if outside_s == 0.0 {
                crossing_mm = crossing_mm.max(now_mm);
            }
        }
        let limit = 1.0 + outside_s * ROUNDED_SPEED * 1_000.0;
        assert!(now_mm < limit, "tick {tick}: {now_mm} of {limit} mm");
        place_mm = place_mm.max(now_mm);
        if now[0] == A {
            outside_s += 0.008;
        }
    }
    println!(
        "{crossing_mm:.4} mm apart in the airlock, {place_mm:.4} mm after {outside_s:.2} s outside, \
         {speed:.5} m/s apart, cells {cells:?}"
    );
    let moved = fast.universe.frames()[&A].moved_steps;
    assert!(moved[0] >= 2, "space followed the ship: {moved:?}");
    assert_eq!(cells, [[B, B], [B, A], [A, A], [B, A]]);
    assert!(speed < ROUNDED_SPEED, "{speed} m/s");
}

/// A cell follows its anchor to the millimetre. When the anchor is gone, it
/// stays where it was last.
#[test]
fn a_cell_without_its_anchor_stays_where_it_was() {
    type Lose = fn(&mut Universe, SimId);
    let gone: Lose = |universe, anchor| {
        edit(universe, B, |snapshot| {
            snapshot.entities.retain(|entity| entity.id != anchor);
        });
    };
    let dead: Lose = |universe, anchor| {
        edit(universe, B, |snapshot| {
            let body = (snapshot.entities.iter_mut()).find(|entity| entity.id == anchor);
            let body = body.and_then(|body| body.fighter.as_mut()).expect("body");
            (body.hp, body.life) = (0, Life::Dead);
        });
    };
    let stored: Lose = |universe, _| {
        universe.demote_cell(B).expect("nobody is in it");
    };
    let in_the_cell: Lose = |universe, anchor| {
        assert!(universe.rehome_entity(anchor, B, C));
    };
    for (case, lose) in [
        ("gone", gone),
        ("dead", dead),
        ("in a stored cell", stored),
        ("in the cell itself", in_the_cell),
    ] {
        let mut universe = universe(&arenas(&[A, B]), 1);
        step(&mut universe, 1);
        let anchor = commoner(&mut universe, B);
        (universe.activate_cell(
            C,
            inside(C, B, anchor),
            Level::arena(),
            WorldConfig::one_seat(),
        ))
        .expect("room for it");
        let mut follows = Vec::new();
        for (tick, x) in [(2, 60.0), (3, 90.0)] {
            edit(&mut universe, B, |snapshot| {
                *origin(snapshot, anchor) = [x, 5.0, 30.0];
            });
            step(&mut universe, tick);
            let state = snapshot(&mut universe, B).get(anchor).cloned();
            let at = state.expect("it stands there").position;
            let at = at.map(|metres| (f64::from(metres) * 1_000.0).round() as i64);
            let frame = universe.frames()[&C];
            assert_eq!((frame.parent, frame.origin_mm), (Some(B), at), "{case}");
            follows.push(at);
        }
        assert_ne!(follows[0], follows[1]);

        lose(&mut universe, anchor);
        for tick in 4..8 {
            step(&mut universe, tick);
            let frame = universe.frames()[&C];
            let now = (frame.motion, frame.parent, frame.origin_mm);
            assert_eq!(now, (FrameMotion::Fixed, Some(B), follows[1]), "{case}");
        }
    }
}

/// When a ship flies into another cell, its inside and the doorway between the
/// two go along, and nothing moves.
#[test]
fn the_inside_goes_along_when_the_ship_crosses() {
    let mut universe = universe(&arenas(&[A, B]), 1);
    step(&mut universe, 1);
    let hull = commoner(&mut universe, A);
    (universe.activate_cell(
        C,
        inside(C, A, hull),
        Level::arena(),
        WorldConfig::one_seat(),
    ))
    .expect("room for it");
    let mut airlock = portal();
    airlock.cell_b = C;
    universe
        .add_portal(airlock)
        .expect("a portal within the limits");
    // Where the inside and the doorway are, as cell A measures them.
    let seen = |universe: &Universe, home| {
        let frames = universe.frames();
        let [inside, home_way] = [C, home].map(|cell| frame_xform(frames, cell, A).expect("known"));
        let door = &universe.portals()[0];
        let middle = door.middle(home).expect("it leads out of this cell");
        assert_eq!(door.crossing_target(home, middle), Some(C));
        let middle = home_way
            .apply_units(middle)
            .map(|units| f64::from(units) * 25.4);
        (inside.delta_mm.map(|mm| mm as f64), middle)
    };
    let before = seen(&universe, A);
    assert!(universe.rehome_entity(hull, A, B));
    let frame = universe.frames()[&C];
    let motion = FrameMotion::Anchored {
        cell: B,
        entity: hull,
    };
    assert_eq!((frame.parent, frame.motion), (Some(B), motion));
    let after = seen(&universe, B);
    for (now, was) in [(after.0, before.0), (after.1, before.1)] {
        for axis in 0..3 {
            assert!((now[axis] - was[axis]).abs() <= 1.0, "{now:?}, {was:?}");
        }
    }
}

/// Where a ship is that stands in its own doorway, in sim units.
const HULL: [f32; 3] = [8.0, 8.0, 40.0];
/// A place that is far from there.
const FAR: [f32; 3] = [-600.0, 0.0, 40.0];

/// Makes `cell` the inside of the ship `hull`. The doorway to it is around
/// `middle` in `home`, where the ship is. It is wider than a character. Nothing
/// is on board, not even a floor at the ship's own place.
fn aboard(universe: &mut Universe, (home, hull): (CellId, SimId), cell: CellId, middle: [f32; 3]) {
    let config = WorldConfig::one_seat();
    (universe.activate_cell(cell, inside(cell, home, hull), space(), config)).expect("room for it");
    doorway(universe, cell.0, [home, cell], middle, 40.0);
}

/// Adds the doorway `id` from `home` to `cell`, which leads along x. It goes
/// `half` to each side of `middle` in `home`.
fn doorway(
    universe: &mut Universe,
    id: u32,
    [home, cell]: [CellId; 2],
    middle: [f32; 3],
    half: f32,
) {
    let corners = |middle: [f32; 3]| [-half, half].map(|half| middle.map(|at| at + half));
    let [a_to_b_min_units, a_to_b_max_units] = corners(middle);
    let way = frame_xform(universe.frames(), home, cell).expect("known cells");
    let [x, y, z] = way.apply_units(middle);
    let [b_to_a_min_units, b_to_a_max_units] = corners([x - 45.0, y, z]);
    (universe.add_portal(PortalSpec {
        id,
        cell_a: home,
        cell_b: cell,
        a_to_b_min_units,
        a_to_b_max_units,
        b_to_a_min_units,
        b_to_a_max_units,
        band_half_depth_units: 160.0,
        open: true,
    }))
    .expect("a portal within the limits");
}

/// The ship `hull` is in `home`, and its inside `cell` still moves with it.
fn flies_on(universe: &Universe, (home, entity): (CellId, SimId), cell: CellId) -> bool {
    let moves = FrameMotion::Anchored { cell: home, entity };
    universe.entity_cell(entity) == Some(home) && universe.frames()[&cell].motion == moves
}

/// A ship whose place is in its own doorway does not go into its own inside,
/// also when an enemy on board stands at the doorway. The cell with the smaller
/// number is the one that a fight at the doorway is taken to.
#[test]
fn a_ship_never_goes_into_its_own_inside() {
    for [home, cell] in [[B, A], [B, C]] {
        for has_enemy in [false, true] {
            let mut universe = universe(&arenas(&[home]), 1);
            let hull = (home, commoner(&mut universe, home));
            aboard(&mut universe, hull, cell, HULL);
            let player = avatar(&mut universe, Seat(0));
            if has_enemy {
                assert!(universe.rehome_entity(player, home, cell));
            }
            edit(&mut universe, if has_enemy { cell } else { home }, |cell| {
                *origin(cell, player) = [100.0, 0.0, 40.0]
            });
            for tick in 1..=20 {
                step(&mut universe, tick);
                let case = format!("tick {tick}, inside {cell:?}, enemy {has_enemy}");
                assert!(flies_on(&universe, hull, cell), "{case}");
            }
        }
    }
}

/// Two ships are each in the doorway of the other in the same tick. The first one
/// goes on board of the second, and the second one stays where it is.
#[test]
fn two_ships_do_not_go_into_each_other() {
    let mut universe = universe(&arenas(&[A]), 1);
    step(&mut universe, 1);
    let places = [FAR, [FAR[0], 300.0, FAR[2]]];
    let ships = places.map(|place| {
        let ship = commoner(&mut universe, A);
        edit(&mut universe, A, |cell| *origin(cell, ship) = place);
        ship
    });
    step(&mut universe, 2);
    aboard(&mut universe, (A, ships[0]), B, places[1]);
    aboard(&mut universe, (A, ships[1]), C, places[0]);
    for tick in 3..=20 {
        step(&mut universe, tick);
        assert!(flies_on(&universe, (A, ships[0]), B), "tick {tick}");
        assert!(flies_on(&universe, (B, ships[1]), C), "tick {tick}");
    }
}

/// Whoever is locked together with a ship does not go into it either, also when
/// an enemy on board stands at the doorway. The two go through another doorway
/// together.
#[test]
fn a_ship_and_whoever_is_locked_with_it_stay_together() {
    let ways = [(A, B, None), (C, A, None), (C, A, Some(B)), (C, B, Some(A))];
    for ((home, cell, out), has_enemy) in
        ways.into_iter().flat_map(|way| [(way, false), (way, true)])
    {
        let cells: Vec<CellId> = [home].into_iter().chain(out).collect();
        let mut universe = universe(&arenas(&cells), 1);
        let pair = [
            commoner(&mut universe, home),
            avatar(&mut universe, Seat(0)),
        ];
        aboard(&mut universe, (home, pair[0]), cell, HULL);
        if let Some(out) = out {
            doorway(&mut universe, 9, [home, out], HULL, 40.0);
        }
        if has_enemy {
            let enemy = commoner(&mut universe, cell);
            edit(&mut universe, cell, |cell| {
                *origin(cell, enemy) = [100.0, 0.0, 40.0]
            });
        }
        edit(&mut universe, home, |cell| {
            for id in pair {
                *origin(cell, id) = HULL;
            }
        });
        lock(&mut universe, home, pair);
        step(&mut universe, 1);
        let case = format!("from {home:?}, inside {cell:?}, enemy {has_enemy}");
        let now = pair.map(|id| universe.entity_cell(id));
        assert_eq!(now, [Some(out.unwrap_or(home)); 2], "{case}");
    }
}

/// A shot flies on board of a ship that flies itself, with it or against it.
#[test]
fn a_shot_flies_into_a_flying_ship() {
    for metres_per_second in [0.0, 3_000.0, -3_000.0] {
        let mut ship = Ship::new(metres_per_second);
        let [player, _] = ship.aboard;
        let speed = metres_per_second / UNIT + 2_000.0;
        let flies = Missile {
            from_ms: ship.universe.campaign().clock.time_ms,
            ..shot(player, [60.0, 60.0, 105.0], [speed, 0.0, 0.0])
        };
        let flies = (ship.universe.spawn_bolt_in_cell(A, flies)).expect("the cell has ids left");
        for tick in 2..=6 {
            ship.step(tick);
        }
        let cell = ship.universe.entity_cell(flies);
        assert_eq!(cell, Some(B), "{metres_per_second} m/s");
    }
}

/// What a ship is: a character, a character that waits at another doorway, or a
/// missile.
#[derive(Clone, Copy, PartialEq)]
enum Hull {
    Stands,
    Waits,
    Missile,
}

/// Where a shot at a ship ends.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Ends {
    /// It goes on board before it reaches the ship's own place.
    OnBoard,
    /// It goes on board when it is past the ship.
    OnBoardLater,
    InTheShip,
}

/// A shot at a ship hits the ship, although the ship stands in its own doorway,
/// and also when it stands in another one that it waits at. A shot beside the
/// ship goes on board when it is past it. When the ship is behind its own
/// doorway, every shot goes on board at once. It does so too when the ship is a
/// missile, because shots do not hit missiles.
#[test]
fn a_shot_goes_on_board_only_past_the_ship() {
    for (case, hull, [behind, beside], expected) in [
        ("at the ship", Hull::Stands, [0.0, 0.0], Ends::InTheShip),
        ("it waits", Hull::Waits, [0.0, 0.0], Ends::InTheShip),
        ("beside", Hull::Stands, [0.0, 35.0], Ends::OnBoardLater),
        ("doorway ahead", Hull::Stands, [50.0, 0.0], Ends::OnBoard),
        ("at a missile", Hull::Missile, [0.0, 0.0], Ends::OnBoard),
    ] {
        let mut universe = universe(&arenas(&[A, B]), 1);
        let player = avatar(&mut universe, Seat(0));
        let place = if hull == Hull::Waits { HULL } else { FAR };
        edit(&mut universe, A, |cell| *origin(cell, player) = place);
        let ship = match hull {
            Hull::Stands => commoner(&mut universe, A),
            Hull::Waits => {
                // Only the ship is in this doorway, and it comes before its own.
                doorway(&mut universe, 1, [A, B], HULL, 10.0);
                universe.set_portals_wait(true);
                player
            }
            Hull::Missile => (universe.spawn_bolt_in_cell(A, shot(player, HULL, [0.0; 3])))
                .expect("the cell has ids left"),
        };
        let middle = [HULL[0] - behind, HULL[1], HULL[2]];
        aboard(&mut universe, (A, ship), C, middle);
        // A shot whose shooter is gone hits everybody in its way. It is at the
        // ship's place after 37.5 ticks.
        let from = [HULL[0] - 60.0, HULL[1] + beside, HULL[2]];
        let flies = shot(SimId(9_000), from, [200.0, 0.0, 0.0]);
        let flies = (universe.spawn_bolt_in_cell(A, flies)).expect("the cell has ids left");
        let mut ends = None;
        for tick in 1..=50 {
            universe.step(tick, &ready(B, false), 8, StepReason::Authority);
            assert!(flies_on(&universe, (A, ship), C), "{case}, tick {tick}");
            ends = ends.or(match universe.entity_cell(flies) {
                Some(A) => None,
                None => Some(Ends::InTheShip),
                Some(_) if tick <= 37 => Some(Ends::OnBoard),
                Some(_) => Some(Ends::OnBoardLater),
            });
        }
        assert_eq!(ends, Some(expected), "{case}");
    }
}

/// The client of a player whose character is a ship, or is locked together with
/// one, does not take the character into the ship, and does not wait for the
/// inside.
#[test]
fn a_player_who_is_a_ship_is_told_of_no_way_in() {
    for [is_ship, is_locked] in [[true, false], [false, true], [false, false]] {
        let mut universe = universe(&arenas(&[A]), 1);
        let player = avatar(&mut universe, Seat(0));
        let other = commoner(&mut universe, A);
        edit(&mut universe, A, |cell| {
            *origin(cell, player) = HULL;
            *origin(cell, other) = FAR;
        });
        aboard(
            &mut universe,
            (A, if is_ship { player } else { other }),
            C,
            HULL,
        );
        if is_locked {
            lock(&mut universe, A, [player, other]);
        }
        let is_kept = is_ship || is_locked;
        let snapshots = [A, C].map(|id| (id, Arc::new(snapshot(&mut universe, id))));
        let (doors, snapshots) = (Doors::of(&universe), snapshots.into());
        let gates = doors.gates(Seat(0), &snapshots);
        assert_eq!(gates.is_empty(), is_kept, "{gates:?}");
        let interest = doors.interest(Seat(0), &snapshots, &AddedInterest::default());
        let behind = interest.cells.iter().find(|seen| seen.cell == C);
        let behind = behind.expect("the player sees the doorway");
        assert_eq!(behind.waited_for, !is_kept);
    }
}
