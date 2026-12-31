//! Checks of what the camera sees through a doorway.

use bevy::camera::CameraProjection;
use sim::probe::Checks;

use super::*;

/// A small generator of numbers from -1 to 1, the same in each run.
struct Numbers(u32);

impl Numbers {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as f32 / u32::MAX as f32 * 2.0 - 1.0
    }

    fn place(&mut self) -> Vec3 {
        Vec3::new(self.next(), self.next(), self.next())
    }
}

/// Openings that are turned every way, each with the way from it to the drawn world.
fn openings(numbers: &mut Numbers) -> Vec<(Opening, Affine3A)> {
    let mut opening = || {
        let turn = Quat::from_scaled_axis(numbers.place() * 3.0);
        let at = Affine3A::from_rotation_translation(turn, numbers.place() * 40.0);
        let half = Vec2::new(numbers.next() + 1.6, numbers.next() + 1.8);
        let from_world = at.inverse();
        (Opening { from_world, half }, at)
    };
    (0..40).map(|_| opening()).collect()
}

/// Each point is drawn in one of the two cells and not in both. In front of the opening the other
/// cell has none, and behind it only those on a line through the opening.
fn one_cell_draws_a_point() -> Result<String, String> {
    let mut numbers = Numbers(0x2545_f491);
    let (mut count, mut through) = (0, 0);
    for (opening, at) in openings(&mut numbers) {
        let eye = Vec3::new(
            -0.2 - 4.0 * numbers.next().abs(),
            2.0 * numbers.next(),
            numbers.next(),
        );
        let shown = Cut::new(&[], &[opening]);
        let other = Cut::new(&[opening], &[]);
        for _ in 0..400 {
            let point = numbers.place() * Vec3::new(8.0, 4.0, 4.0);
            let (from, to) = (at.transform_point3(eye), at.transform_point3(point));
            let [in_shown, in_other] = [&shown, &other].map(|cut| cut.draws(from, to));
            if in_shown == in_other {
                return Err(format!(
                    "{point} seen from {eye} is in both cells or in none"
                ));
            }
            if in_other && point.x < -1.0e-3 {
                return Err(format!(
                    "{point} is in front of the opening and in the other cell"
                ));
            }
            count += 1;
            through += u32::from(in_other);
        }
    }
    if through < 500 {
        return Err(format!(
            "only {through} of {count} points are behind an opening"
        ));
    }
    Ok(format!(
        "{count} points, {through} of them in the other cell"
    ))
}

/// While the camera goes through the opening, each point stays in its cell.
fn camera_goes_through() -> Result<String, String> {
    let mut numbers = Numbers(0x9e37_79b9);
    let (mut count, mut worst) = (0, 0);
    for (opening, at) in openings(&mut numbers) {
        let on = Vec2::new(numbers.next(), numbers.next()) * (opening.half - 0.1);
        let character = at.transform_point3(Vec3::new(-0.8, on.x, on.y));
        let [before, after] =
            [-1.0e-3, 1.0e-3].map(|x| at.transform_point3(Vec3::new(x, on.x, on.y)));
        if opening.is_passed(character, before) || !opening.is_passed(character, after) {
            return Err("the camera is taken to be in the wrong cell".into());
        }
        let in_doorway = at.transform_point3(Vec3::new(0.6, on.x, on.y));
        if opening.is_passed(in_doorway, before) || !opening.is_passed(in_doorway, after) {
            return Err("somebody in the doorway counts as being behind it".into());
        }
        let pairs = [
            (Cut::new(&[], &[opening]), Cut::new(&[opening], &[])),
            (Cut::new(&[opening], &[]), Cut::new(&[], &[opening])),
        ];
        let mut moved = 0;
        for _ in 0..400 {
            let point = numbers.place() * Vec3::new(8.0, 4.0, 4.0);
            // A point beside the plane of the opening changes its side with the camera.
            if point.x.abs() < 0.05 {
                continue;
            }
            let to = at.transform_point3(point);
            count += 1;
            for (was, is) in &pairs {
                moved += u32::from(was.draws(before, to) != is.draws(after, to));
            }
        }
        worst = worst.max(moved);
    }
    // The line to a point beside the edge can go through on one side and not on the other.
    if worst > 8 {
        return Err(format!(
            "{worst} of 400 points change their cell with the camera"
        ));
    }
    Ok(format!("{count} points, at most {worst} of 400 change"))
}

/// The camera is nearer to the opening than the hull stands out. What is beside the camera or behind
/// it is not seen through the opening, so it is drawn, also at exactly the distance of the camera.
/// Only a hull in the doorway itself is left out there too ([`Cut::for_hulls`]).
fn nothing_beside_the_camera() -> Result<String, String> {
    let mut numbers = Numbers(0x7e57_0001);
    let opening = Opening {
        from_world: Affine3A::IDENTITY,
        half: Vec2::new(0.8, 1.25),
    };
    let room = Cut::new(&[], &[opening]);
    let hulls = room.for_hulls();
    let (mut count, mut left_out) = (0, 0);
    for _ in 0..200 {
        let part = numbers.place();
        let eye = Vec3::new(-HULL_M * (0.1 + 0.8 * part.x.abs()), part.y * 0.7, part.z);
        for back in [0.0, 0.01, 0.1, 2.0] {
            let aside = numbers.place() * 0.5;
            for aside in [aside, aside.with_y(0.0), aside.with_z(0.0), Vec3::ZERO] {
                let at = Vec3::new(eye.x - back, eye.y + aside.y, eye.z + aside.z);
                let is_beside = at.yz().abs().cmpgt(opening.half + HULL_GAP_M).any();
                let is_in_doorway = at.x.abs() < HULL_M && !is_beside;
                (count, left_out) = (count + 1, left_out + u32::from(is_in_doorway));
                if !room.draws(eye, at) || hulls.draws(eye, at) == is_in_doorway {
                    return Err(format!("{at} is drawn wrongly, and the camera is at {eye}"));
                }
            }
        }
        // A point between the camera and the opening is left out.
        let before = eye.with_x(eye.x / 2.0);
        if hulls.draws(eye, before) {
            return Err(format!("{before} is drawn, and the camera is at {eye}"));
        }
    }
    Ok(format!(
        "{count} points beside and behind the camera, {left_out} of them in the doorway"
    ))
}

/// A box of which a point is drawn is never left out, and most boxes beside the opening are.
fn boxes_are_left_out() -> Result<String, String> {
    let mut numbers = Numbers(0x1234_5679);
    let (mut out, mut unseen) = (0, 0);
    for (opening, at) in openings(&mut numbers) {
        let cut = Cut::new(&[opening], &[]);
        for _ in 0..60 {
            let eye = numbers.place() * Vec3::new(5.0, 3.0, 2.0);
            let turn = Mat3::from_quat(Quat::from_scaled_axis(numbers.place() * 3.0));
            let size = numbers.place().abs() * 2.0;
            let middle = numbers.place() * Vec3::new(9.0, 5.0, 5.0);
            let axes = [
                turn.x_axis * size.x,
                turn.y_axis * size.y,
                turn.z_axis * size.z,
            ];
            let from = at.transform_point3(eye);
            let is_shown = opening.shows_box(
                from,
                at.transform_point3(middle),
                axes.map(|axis| at.transform_vector3(axis)),
            );
            let is_seen = (0..80).any(|_| {
                let part = numbers.place();
                let point = middle + axes[0] * part.x + axes[1] * part.y + axes[2] * part.z;
                cut.draws(from, at.transform_point3(point))
            });
            if is_seen && !is_shown {
                return Err(format!("a box at {middle} is seen from {eye} and left out"));
            }
            unseen += u32::from(!is_seen);
            out += u32::from(!is_shown);
        }
    }
    if out * 10 < unseen * 7 {
        return Err(format!(
            "only {out} of {unseen} boxes that nobody sees are left out"
        ));
    }
    Ok(format!(
        "{out} of {unseen} boxes that nobody sees are left out"
    ))
}

/// An opening of which a point is in the picture is never taken to be outside of it, and most
/// openings that are outside are found.
fn openings_outside_of_the_picture() -> Result<String, String> {
    let mut numbers = Numbers(0x0bad_cafe);
    let clip_from_view = PerspectiveProjection {
        fov: 1.0,
        aspect_ratio: 16.0 / 9.0,
        ..default()
    }
    .get_clip_from_view();
    let (mut out, mut unseen) = (0, 0);
    for (opening, at) in openings(&mut numbers) {
        for _ in 0..60 {
            let eye = at.transform_point3(numbers.place() * Vec3::new(9.0, 5.0, 3.0));
            let turn = Quat::from_scaled_axis(numbers.place() * 3.0);
            let world_from_view = Mat4::from_rotation_translation(turn, eye);
            let clip_from_world = clip_from_view * world_from_view.inverse();
            let is_seen = (0..80).any(|_| {
                let on = Vec2::new(numbers.next(), numbers.next()) * opening.half;
                let on = at.transform_point3(Vec3::new(0.0, on.x, on.y));
                let on = clip_from_world * on.extend(1.0);
                on.w > 0.0 && on.x.abs() <= on.w && on.y.abs() <= on.w
            });
            let is_in = opening.is_in_picture(&clip_from_world);
            if is_seen && !is_in {
                return Err("an opening in the picture is taken to be outside of it".into());
            }
            unseen += u32::from(!is_seen);
            out += u32::from(!is_in);
        }
    }
    if out * 10 < unseen * 7 {
        return Err(format!(
            "only {out} of {unseen} openings outside of the picture are found"
        ));
    }
    Ok(format!(
        "{out} of {unseen} openings outside of the picture are found"
    ))
}

/// A room is seen through the opening whenever a point of one of its walls is. A room with walls
/// only beside and in front of the opening is not, although its box reaches behind it.
fn walls_behind_an_opening() -> Result<String, String> {
    let mut numbers = Numbers(0x5eed_0001);
    let (mut seen, mut unseen, mut found) = (0, 0, 0);
    for (opening, _) in openings(&mut numbers) {
        let at = Affine3A::from_rotation_translation(
            Quat::from_rotation_z(numbers.next() * 3.0),
            numbers.place() * 20.0,
        );
        let doorway = SeenDoorway {
            portal: 1,
            cell: sim::CellId(1),
            way: sim::RigidXform::IDENTITY,
            at,
            half: opening.half,
        };
        let opening = Opening::of(&doorway, None);
        let walls: Vec<[Vec3; 3]> = (0..12)
            .map(|_| {
                let middle = numbers.place() * Vec3::new(9.0, 7.0, 5.0);
                [(); 3].map(|()| middle + numbers.place())
            })
            .collect();
        let corners = walls.iter().flatten();
        let mut mesh = crate::course::mesh("wall");
        mesh.positions = (corners.clone())
            .map(|corner| at.transform_point3(*corner).to_array())
            .collect();
        mesh.indices = (0..mesh.positions.len() as u32).collect();
        let mut scene = LoadedScene::default();
        scene.models.push(crate::viewer::Placed {
            ir: crate::course::model_of("walls", vec![mesh]),
            offset: [0.0; 3],
            facing: 0.0,
            is_static: true,
            attach: None,
            hook: None,
            hook_local: None,
            clip: None,
            envmap: None,
            room_glow: false,
        });
        scene.rooms.push(crate::viewer::RoomView {
            name: "walls".into(),
            model: Some(0),
            visible: Vec::new(),
            sees_all: false,
            floor: Vec::new(),
            floor_error: None,
        });
        let known = Walls::of(&scene, at);
        let cut = Cut::new(&[], &[opening]);
        let to_world = opening.from_world.inverse();
        for _ in 0..30 {
            let eye = numbers.place() * Vec3::new(4.0, 3.0, 1.5) - Vec3::X * 4.1;
            let eye = to_world.transform_point3(eye);
            let is_hidden = walls.iter().any(|corners| {
                (0..40).any(|_| {
                    let mut parts = numbers.place().abs();
                    parts /= parts.element_sum().max(1.0e-3);
                    let point = corners[0] * parts.x + corners[1] * parts.y + corners[2] * parts.z;
                    // The list leaves out what is almost on the plane of the opening.
                    point.x > 0.01 && !cut.draws(eye, to_world.transform_point3(point))
                })
            });
            let is_seen = known.seen(&opening, eye)[&0];
            if is_hidden && !is_seen {
                return Err("a wall behind the opening is not found".into());
            }
            seen += u32::from(is_hidden);
            unseen += u32::from(!is_hidden);
            found += u32::from(!is_seen);
        }
    }
    if seen < 200 || found * 10 < unseen * 5 {
        return Err(format!(
            "{seen} times a wall is behind an opening, and only {found} of {unseen} times none is"
        ));
    }
    Ok(format!(
        "{seen} times a wall is behind an opening, and {found} of {unseen} times none is"
    ))
}

/// Somebody in the doorway is drawn whole, and somebody beside the doorway is not.
fn people_are_whole() -> Result<String, String> {
    let half = Vec2::new(1.0, 1.2);
    let opening = Opening {
        from_world: Affine3A::IDENTITY,
        half,
    };
    let eye = Vec3::new(-3.0, 0.5, 0.4);
    let cut = Cut::new(&[opening], &[]);
    let people = cut.for_people();
    let is_wrong = [
        (Vec3::new(-0.3, 0.2, 0.0), false, true),
        (Vec3::new(0.3, 0.2, 0.0), true, true),
        (Vec3::new(4.0, 6.0, 0.0), false, false),
        (Vec3::new(-2.5, 0.2, 0.0), false, false),
    ];
    for (at, as_room, as_person) in is_wrong {
        if cut.draws(eye, at) != as_room || people.draws(eye, at) != as_person {
            return Err(format!("{at} is drawn wrongly"));
        }
    }
    Ok("a person in the doorway is whole".into())
}

/// The side of a docked ship lies in the opening, and a stripe on it stands out there. Neither is
/// in front of the other cell. A camera close to the doorway sees the stripe from the side, past the
/// edge of the opening, and it is left out there too. What is well behind the opening stays there
/// for a camera that looks back.
fn hulls_are_left_out() -> Result<String, String> {
    let opening = Opening {
        from_world: Affine3A::IDENTITY,
        half: Vec2::new(0.8, 1.25),
    };
    let (ahead, back) = (Vec3::new(-3.0, 0.5, 0.4), Vec3::new(3.0, 0.5, 0.4));
    let stands_out = HULL_M - 0.05;
    // The line to this place goes through the plane of the opening 0.22 m beside it.
    let close = Vec3::new(-0.3, -0.6, 0.0);
    let stripe = Vec3::new(-0.05, 0.75, 0.0);
    let is_wrong = [
        // From the shown cell.
        (ahead, Vec3::new(0.0, 0.2, 0.0), false),
        (ahead, Vec3::new(-stands_out, 0.2, 0.0), false),
        (ahead, Vec3::new(2.0, 0.1, 0.0), false),
        (ahead, Vec3::new(0.0, 0.8 + HULL_GAP_M / 2.0, 0.0), false),
        (ahead, Vec3::new(0.0, 1.6, 0.0), true),
        (ahead, Vec3::new(-stands_out, 1.6, 0.0), true),
        (close, stripe, false),
        (close, stripe + Vec3::Y * 0.8, true),
        // From the other cell, while the character is still in the shown one.
        (back, Vec3::new(0.0, 0.2, 0.0), false),
        (back, Vec3::new(-stands_out, 0.2, 0.0), false),
        (back, Vec3::new(-6.0, 0.1, 0.0), true),
    ];
    for (eye, at, is_drawn) in is_wrong {
        let cut = match eye == back {
            true => Cut::new(&[opening], &[]),
            false => Cut::new(&[], &[opening]),
        };
        if cut.for_hulls().draws(eye, at) != is_drawn {
            return Err(format!("{at} seen from {eye} is drawn wrongly"));
        }
    }
    // A stripe is a thin plate that only touches the opening from the side of the camera.
    let plate = [Vec3::X * 0.02, Vec3::Y * 3.0, Vec3::Z * 0.1];
    for (out, is_left_out) in [(0.02, true), (0.05, true), (HULL_M + 0.05, false)] {
        for (eye, side) in [(ahead, -1.0), (back, 1.0)] {
            if opening.shows_hull(eye, Vec3::X * side * out, plate) != is_left_out {
                return Err(format!("the plate {out} m before the opening is missed"));
            }
        }
    }
    // A small part of a hull in the doorway, which is seen past the edge.
    let small = [Vec3::X * 0.01, Vec3::Y * 0.01, Vec3::Z * 0.01];
    if !opening.shows_hull(close, stripe, small) {
        return Err("a small part of a hull in the doorway is missed".into());
    }
    Ok(format!("{} places on hulls", is_wrong.len()))
}

pub fn probes() -> Checks {
    vec![
        (
            "the hull of a docked ship is not in the doorway",
            hulls_are_left_out(),
        ),
        ("each point is drawn in one cell", one_cell_draws_a_point()),
        ("the camera goes through a doorway", camera_goes_through()),
        ("boxes beside a doorway are left out", boxes_are_left_out()),
        ("people in a doorway are drawn whole", people_are_whole()),
        (
            "nothing beside the camera is in the doorway",
            nothing_beside_the_camera(),
        ),
        (
            "a doorway outside of the picture is found",
            openings_outside_of_the_picture(),
        ),
        (
            "walls behind a doorway are found",
            walls_behind_an_opening(),
        ),
    ]
}
