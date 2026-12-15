//! Two fixes for the TSL routes that the Classic mode blocked.
//!
//! - A test run's mighty character (`--mighty`) hits as often in the
//!   Classic mode as it does in the real-time mode.
//! - A scripted walk goes round the upright walkmesh faces that cannot be
//!   walked on, as K1's direct-line test does, in both modes.

#[cfg(all(feature = "wasm", feature = "script-mods"))]
use crate::classic_mock;

use collision::nav::{NavMesh, NavProfile, WalkmeshCosts};

type Vec3 = [f32; 3];
/// A wall's foot seen from above: its two ends (metres).
type Wall = [[f32; 2]; 2];

/// The walker's radius on the test floor (metres).
const WALK_RADIUS: f32 = 0.35;

/// The two triangles of a square floor from -5 m to 5 m that rises `rise`
/// metres for each metre north.
fn floor(rise: f32) -> Vec<[Vec3; 3]> {
    let corner = |x: f32, y: f32| [x, y, rise * y];
    vec![
        [corner(-5.0, -5.0), corner(5.0, -5.0), corner(5.0, 5.0)],
        [corner(-5.0, -5.0), corner(5.0, 5.0), corner(-5.0, 5.0)],
    ]
}

/// The navigation mesh of the test floor rising `rise` metres for each
/// metre north, for a walker of `WALK_RADIUS`.
fn mesh_rising(rise: f32) -> NavMesh {
    NavMesh::build_with_walk_radius(&floor(rise), 0.38, WALK_RADIUS)
}

/// The navigation mesh of the flat test floor.
fn mesh() -> NavMesh {
    mesh_rising(0.0)
}

/// The upright faces along `walls`, from `low` to `high` metres, as two
/// triangles each.
fn upright(walls: &[Wall], low: f32, high: f32) -> Vec<[Vec3; 3]> {
    (walls.iter())
        .flat_map(|[a, b]| {
            let (low_a, low_b) = ([a[0], a[1], low], [b[0], b[1], low]);
            let (high_a, high_b) = ([a[0], a[1], high], [b[0], b[1], high]);
            [[low_a, low_b, high_b], [low_a, high_b, high_a]]
        })
        .collect()
}

/// The four sides of a square of half-width `half` round the origin.
fn square(half: f32) -> Vec<Wall> {
    let ring = [[-half, -half], [half, -half], [half, half], [-half, half]];
    (0..4)
        .map(|side| [ring[side], ring[(side + 1) % 4]])
        .collect()
}

/// How far, seen from above, `point` lies from `wall`.
fn off_wall(point: [f32; 2], [a, b]: Wall) -> f32 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let share =
        (((point[0] - a[0]) * dx + (point[1] - a[1]) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    let (x, y) = (a[0] + dx * share - point[0], a[1] + dy * share - point[1]);
    (x * x + y * y).sqrt()
}

/// The closest that a route from `from` through `corners` comes to any of
/// `walls`, looked at every 1 cm.
fn closest_to_walls(from: Vec3, corners: &[Vec3], walls: &[Wall]) -> f32 {
    let mut closest = f32::MAX;
    let mut apex = from;
    for &corner in corners {
        let length = ((corner[0] - apex[0]).powi(2) + (corner[1] - apex[1]).powi(2)).sqrt();
        let steps = (length / 0.01).ceil().max(1.0) as usize;
        for step in 0..=steps {
            let share = step as f32 / steps as f32;
            let point = [
                apex[0] + (corner[0] - apex[0]) * share,
                apex[1] + (corner[1] - apex[1]) * share,
            ];
            for &wall in walls {
                closest = closest.min(off_wall(point, wall));
            }
        }
        apex = corner;
    }
    closest
}

/// The route on `nav` from `from` to `to` that a walk of `profile` takes.
fn route_of(nav: &NavMesh, from: Vec3, to: Vec3, profile: NavProfile) -> Vec<Vec3> {
    nav.route_round_profile(
        from,
        to,
        false,
        &|_| true,
        &|_| false,
        profile,
        WalkmeshCosts::NONE,
    )
    .expect("a route")
}

/// An upright face that cannot be walked on and that stands inside the
/// floor is an obstacle. A scripted walk (the walkmesh profile) goes round
/// it and keeps a walker's radius, 0.35 m, away from it, as KOTOR's
/// straight-line test does. A straight leg through it does not keep to the
/// mesh. A wall at the floor's edge, with floor on one side only, is no
/// obstacle. Other walks (the box profile) do not change. A mesh with no
/// obstacles keeps its digest, and the obstacles survive the mesh's cache.
#[test]
fn a_scripted_walk_goes_round_an_upright_face_that_cannot_be_walked_on() {
    let mut nav = mesh();
    let before = nav.digest();
    let edge_wall = upright(&[[[5.0, -2.0], [5.0, 2.0]]], 0.0, 1.5);
    assert_eq!(nav.add_obstacles(&edge_wall), 0, "a wall at the edge");
    assert_eq!(nav.digest(), before, "no obstacle, the same digest");
    let half = 0.3;
    assert_eq!(nav.add_obstacles(&upright(&square(half), 0.0, 1.5)), 1);
    assert_ne!(nav.digest(), before);
    let cached = NavMesh::decode(&nav.encode()).expect("the mesh reads back");
    assert_eq!(cached, nav, "the cache keeps the obstacles");

    let (from, to) = ([-4.0, 0.0, 0.0], [4.0, 0.0, 0.0]);
    let route = |profile| route_of(&nav, from, to, profile);
    let walked = route(NavProfile::Walkmesh);
    assert_eq!(walked.last(), Some(&to), "the walk ends at the goal");
    assert!(walked.len() > 1, "the walk turns round the box: {walked:?}");
    let closest = closest_to_walls(from, &walked, &square(half));
    assert!(
        closest >= WALK_RADIUS - 0.01,
        "the walk passes {closest} m from the box: {walked:?}"
    );
    let length: f32 = std::iter::once(from)
        .chain(walked.iter().copied())
        .zip(walked.iter())
        .map(|(a, b)| ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt())
        .sum();
    assert!(length < 9.0, "the way round is short: {length} m");
    assert_eq!(
        route(NavProfile::JaBox),
        vec![to],
        "the box profile walks straight"
    );

    let straight = |profile| nav.keeps_to_through_profile(from, to, &|_| true, &|_| false, profile);
    assert!(
        !straight(NavProfile::Walkmesh),
        "a scripted walk refuses the line"
    );
    assert!(straight(NavProfile::JaBox));
    let beside = ([-4.0, 1.5, 0.0], [4.0, 1.5, 0.0]);
    assert!(
        nav.keeps_to_through_profile(
            beside.0,
            beside.1,
            &|_| true,
            &|_| false,
            NavProfile::Walkmesh
        ),
        "a line well wide of the box keeps"
    );
}

/// The fences on Malachor V's surface stand with their foot sunk 2.7 m
/// into the ground. A face counts as an obstacle when the floor on both of
/// its sides lies anywhere from 0.5 m under its foot to its top, and the
/// face reaches at least 0.1 m over that floor. A face that ends under the
/// floor is no obstacle.
#[test]
fn a_fence_sunk_into_the_floor_is_an_obstacle() {
    let fence: [Wall; 1] = [[[-1.0, 0.0], [1.0, 0.0]]];
    // (its foot, its top, whether it is an obstacle)
    let cases = [
        (-2.7, 5.3, true),
        (0.0, 1.5, true),
        (-1.0, 0.05, false),
        (-1.0, -0.2, false),
    ];
    for (low, high, stands) in cases {
        let mut nav = mesh();
        let count = nav.add_obstacles(&upright(&fence, low, high));
        assert_eq!(
            count,
            usize::from(stands),
            "a fence from {low} m to {high} m"
        );
    }
}

/// A walker inside a fence that is open on one side walks out through the
/// open side to reach a goal behind the fence. The fence here stands on the
/// north, east and south sides of a clearing 3 m wide and is open on the
/// west, as one of the fences on Malachor V's surface is. The way out keeps
/// the walker's radius from every wall. A walker pressed into the east wall
/// walks out of it, and from its first corner on keeps the radius too.
#[test]
fn a_walker_inside_an_open_fence_walks_out_through_the_open_side() {
    let fence: [Wall; 3] = [
        [[0.0, 1.5], [3.0, 1.5]],
        [[3.0, 1.5], [3.0, -1.5]],
        [[3.0, -1.5], [0.0, -1.5]],
    ];
    let mut nav = mesh();
    assert_eq!(nav.add_obstacles(&upright(&fence, -1.0, 2.0)), 1);
    let to = [2.0, -3.5, 0.0];

    let inside = [2.0, 0.0, 0.0];
    let walked = route_of(&nav, inside, to, NavProfile::Walkmesh);
    assert_eq!(walked.last(), Some(&to), "the walk ends at the goal");
    assert!(
        walked.iter().any(|corner| corner[0] < -WALK_RADIUS),
        "the walk leaves by the open side: {walked:?}"
    );
    let closest = closest_to_walls(inside, &walked, &fence);
    assert!(
        closest >= WALK_RADIUS - 0.01,
        "the walk passes {closest} m from the fence: {walked:?}"
    );

    let pressed = [3.0, 0.5, 0.0];
    let walked = route_of(&nav, pressed, to, NavProfile::Walkmesh);
    assert_eq!(
        walked.last(),
        Some(&to),
        "the pressed walk ends at the goal"
    );
    assert!(walked.len() > 1, "the pressed walk turns: {walked:?}");
    let closest = closest_to_walls(walked[0], &walked[1..], &fence);
    assert!(
        closest >= WALK_RADIUS - 0.01,
        "the pressed walk passes {closest} m from the fence: {walked:?}"
    );
}

/// The ground on Malachor V's surface slopes. A walk round a fence finds
/// the floor at the fence's two ends even where it lies well over or under
/// the walk's own height. Here the floor rises 0.36 m for each metre north,
/// and a fence 6 m long runs north across the walk, so the floor at its two
/// ends lies 1.08 m over and under the walk.
#[test]
fn a_walk_goes_round_a_fence_on_sloping_ground() {
    let fence: [Wall; 1] = [[[0.0, -3.0], [0.0, 3.0]]];
    let mut nav = mesh_rising(0.36);
    assert_eq!(nav.add_obstacles(&upright(&fence, -2.0, 3.0)), 1);
    let (from, to) = ([-2.0, 0.0, 0.0], [2.0, 0.0, 0.0]);
    let walked = route_of(&nav, from, to, NavProfile::Walkmesh);
    assert_eq!(walked.last(), Some(&to), "the walk ends at the goal");
    assert!(
        walked.len() > 1,
        "the walk turns round the fence: {walked:?}"
    );
    let closest = closest_to_walls(from, &walked, &fence);
    assert!(
        closest >= WALK_RADIUS - 0.01,
        "the walk passes {closest} m from the fence: {walked:?}"
    );
}

/// In KOTOR 2 the engine raises a mighty character's chance to hit to the
/// highest, 95%. The Classic mod's own attack roll does the same: a mighty
/// character hits on every roll but a natural 1, even against a defense of
/// 200. In K1, and for a character that is not mighty, the roll must still
/// reach the defense.
#[test]
fn a_mighty_character_hits_as_often_in_the_classic_mode() {
    #[cfg(not(all(feature = "wasm", feature = "script-mods")))]
    println!(
        "a_mighty_character_hits_as_often_in_the_classic_mode skipped: run with --features wasm,script-mods"
    );
    #[cfg(all(feature = "wasm", feature = "script-mods"))]
    {
        use classic_mock::*;
        use mod_abi::sim_v7::sheet_flags;
        const MISS: u8 = 8;
        let Some(art) = built() else { return };
        let mut guest = load_sim_guest(art);
        // (game, mighty, the attack roll, whether it hits)
        let cases = [
            (TSL, true, 2, true),
            (TSL, true, 1, false),
            (TSL, true, 20, true),
            (TSL, false, 2, false),
            (TSL, false, 19, false),
            (K1, true, 2, false),
            (K1, true, 19, false),
        ];
        for (game, mighty, d20, hits) in cases {
            let mut host = MockSimHost::new();
            let mut attacker = fighter(1, true, [0.0, 0.0, 0.0], melee_weapon(false));
            if mighty {
                attacker.sheet.sheet_flags |= sheet_flags::MIGHTY;
            }
            let mut defender = fighter(2, false, [1.0, 0.0, 0.0], melee_weapon(false));
            defender.sheet.defense = 200;
            host.actors.insert(1, attacker);
            host.actors.insert(2, defender);
            // The host's dice give a roll of 0 to sides - 1. The attack roll
            // comes first, then a critical's confirmation and the damage.
            host.set_rolls(&[d20 - 1, 0, 0, 0]);
            run_one_round(&mut guest, &mut host, game, None, 1000);
            let blows = host.blows();
            let first = blows.first().expect("the round strikes a blow");
            assert_eq!(
                first.outcome != MISS,
                hits,
                "game {game}, mighty {mighty}, roll {d20}: outcome {}",
                first.outcome
            );
        }
    }
}
