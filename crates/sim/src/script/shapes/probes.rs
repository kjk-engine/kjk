//! Checks of the shapes (`super`), for `kjk sim probes`.

use super::Shape;
use crate::math::Vec3;
use crate::probe::{Checks, check};
use crate::script::Talents;
use script_ncs::vm::ObjectId;

const CATALOG: &str = "
int SHAPE_SPELLCYLINDER = 0;
int SHAPE_CONE = 1;
int SHAPE_CUBE = 2;
int SHAPE_SPELLCONE = 3;
int SHAPE_SPHERE = 4;
// 0
object GetFirstObjectInShape(int nShape, float fSize, location lTarget);
";
const CALLER: Vec3 = [0.0; 3];
const AT: Vec3 = [10.0, 0.0, 0.0];
const FAR: Vec3 = [100.0, 0.0, 0.0];
/// The shape's number and size, its place and given origin, and points
/// inside and outside it.
type Case = (i32, f32, Vec3, Vec3, &'static [Vec3], &'static [Vec3]);
const CASES: [Case; 8] = [
    // A line of 8 m and 1.5 m to each side.
    (
        0,
        8.0,
        AT,
        CALLER,
        &[[7.9, 0.0, 0.0], [4.0, 1.4, 0.0], [4.0, 0.0, -1.4]],
        &[[8.1, 0.0, 0.0], [4.0, 1.6, 0.0], [-0.5, 0.0, 0.0]],
    ),
    // The same line, but it leans.
    (
        0,
        8.0,
        [10.0, 10.0, 0.0],
        CALLER,
        &[[5.0, 5.0, 0.0], [3.0, 5.0, 0.0], [5.0, 3.0, 0.0]],
        &[[6.0, 6.0, 0.0], [2.8, 5.2, 0.0], [5.2, 2.8, 0.0]],
    ),
    // A cone of 5 m half width at 10 m.
    (
        1,
        5.0,
        AT,
        CALLER,
        &[[4.0, 1.9, 0.0], [9.0, -4.4, 0.0]],
        &[[4.0, 2.1, 0.0], [-1.0, 0.0, 0.0]],
    ),
    // The same cone away from the area's zero point is much wider.
    (
        1,
        5.0,
        [110.0, 0.0, 0.0],
        FAR,
        &[[104.0, 40.0, 0.0]],
        &[[104.0, 53.0, 0.0], [99.0, 0.0, 0.0]],
    ),
    // A cone whose place is its origin has no length and contains nothing.
    (
        1,
        5.0,
        AT,
        AT,
        &[],
        &[AT, [11.0, 0.0, 0.0], [9.0, 0.0, 0.0]],
    ),
    (
        2,
        3.0,
        AT,
        CALLER,
        &[[12.9, 2.9, -2.9], [7.1, 0.0, 0.0]],
        &[[10.0, 3.1, 0.0], [13.1, 0.0, 0.0]],
    ),
    // A cone of 30 degrees to each side, 8 m long.
    (
        3,
        8.0,
        AT,
        CALLER,
        &[[6.0, 3.4, 0.0], [7.9, 0.0, 0.0]],
        &[[6.0, 3.6, 0.0], [8.1, 0.0, 0.0], [-1.0, 0.0, 0.0]],
    ),
    (
        4,
        3.0,
        AT,
        CALLER,
        &[[12.9, 0.0, 0.0], [10.0, 0.0, 2.9], [8.0, 2.2, 0.0]],
        &[[13.1, 0.0, 0.0], [10.0, 0.0, 3.1], [8.0, 2.3, 0.0]],
    ),
];

/// Each shape holds the points that both games' geometry holds, and finds
/// things from the least X coordinate up.
pub fn probes() -> Checks {
    let library = crate::probe::library_with(
        CATALOG,
        std::iter::empty::<(String, _)>(),
        Talents::default(),
    );
    let book = &rules::DEFAULTS;
    let shape = |number: i32, size: f32, at: Vec3, given: Vec3| {
        Shape::new(&library, number, size, at, (CALLER, given), book)
    };
    let mut wrong = Vec::new();
    for (number, size, at, given, inside, outside) in CASES {
        let shape = shape(number, size, at, given);
        for (points, held) in [(inside, true), (outside, false)] {
            let off = points.iter().filter(|point| shape.holds(**point) != held);
            wrong.extend(off.map(|point| format!("shape {number} at {point:?}, held {}", !held)));
        }
    }
    let standing: [(u32, Vec3); 4] = [
        (7, [11.0, 0.0, 0.0]),
        (3, [9.0, 1.0, 0.0]),
        (9, [9.0, -1.0, 0.0]),
        (5, [14.0, 0.0, 0.0]),
    ];
    let found = shape(4, 3.0, AT, CALLER).sorted(standing.map(|(id, at)| (at, ObjectId(id))));
    vec![
        (
            "shapes_hold_what_the_games_hold",
            check(
                wrong.is_empty(),
                format!("{} cases, wrong {wrong:?}", CASES.len()),
            ),
        ),
        (
            "shapes_find_by_x_then_id",
            check(found == [3, 9, 7].map(ObjectId), format!("found {found:?}")),
        ),
    ]
}
