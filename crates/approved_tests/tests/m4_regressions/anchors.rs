//! The inside of a ship flies with the ship. Its origin follows an entity in
//! another cell, and who goes through the airlock keeps the ship's speed.

use collision::UNIT;
use sim::combat::Sheet;
use sim::combat::fighter::Life;
use sim::combat::missiles::Missile;
use sim::{
    CellFrame, CellId, CellKind, Command, EntityState, FRAME_STEP_MM, FrameMotion, Level, Seat,
    SimId, StepReason, TickInput, Universe, WorldConfig, frame_xform,
};

use crate::origins::{millimetres, outside, space};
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
