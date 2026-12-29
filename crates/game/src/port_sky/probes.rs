//! Checks of day and night at the ports.

use sim::probe::{Checks, check};

use super::*;

/// How many moments of a day are looked at.
const MOMENTS: u32 = 480;

/// The port on `planet` with its name.
type Port = (String, Level);

/// The ports of the planets and moons on which there is day and night.
fn ports(ports: &server_port::Ports) -> Vec<Port> {
    let levels = ports
        .planets()
        .iter()
        .map(|id| (id.clone(), ports.level(id)));
    let has_day =
        |(_, level): &Port| Site::of(level).is_some_and(|site| site.at_hour(HOURS / 2.0).is_some());
    levels.filter(has_day).collect()
}

/// The sky over the port `level` at the hour `hour`.
fn sky_at(level: &Level, hour: f64) -> Option<Sky> {
    let site = Site::of(level)?;
    site.sky(site.at_hour(hour)?)
}

/// The star is high at noon and below the ground at midnight. It comes up in the east and goes
/// down in the west, once a day.
fn rises_and_sets(ports: &[Port]) -> Result<String, String> {
    let mut wrong = Vec::new();
    for (name, level) in ports {
        let star = |hour: f64| Some(sky_at(level, hour)?.around()?.sun);
        let (Some(morning), Some(noon), Some(evening), Some(midnight)) =
            (star(7.0), star(12.0), star(17.0), star(0.0))
        else {
            wrong.push(format!("{name} has no star"));
            continue;
        };
        let is_right = noon.z > 0.5
            && midnight.z < -0.5
            && morning.z > 0.0
            && morning.x > 0.5
            && evening.z > 0.0
            && evening.x < -0.5;
        if !is_right {
            wrong.push(format!(
                "{name}: morning {morning:.2}, noon {noon:.2}, evening {evening:.2}, midnight {midnight:.2}"
            ));
        }
        let hours = (0..MOMENTS).map(|nth| f64::from(nth) * HOURS / f64::from(MOMENTS));
        let is_up: Vec<bool> = hours.filter_map(|hour| Some(star(hour)?.z > 0.0)).collect();
        let next = is_up.iter().cycle().skip(1);
        let changes = is_up.iter().zip(next).filter(|(one, two)| one != two);
        let changes = changes.count();
        if changes != 2 {
            wrong.push(format!(
                "{name}: the star crosses the horizon {changes} times"
            ));
        }
    }
    check(
        wrong.is_empty() && !ports.is_empty(),
        format!("{} ports, wrong: {wrong:?}", ports.len()),
    )
}

/// The air is bright at noon and dark at midnight, and a moon without air has a black sky at
/// noon too. Nothing is seen through the ground.
fn sky_changes(ports: &[Port]) -> Result<String, String> {
    let (mut with_air, mut without_air, mut wrong) = (0, 0, Vec::new());
    for (name, level) in ports {
        let (Some(noon), Some(midnight)) = (sky_at(level, 12.0), sky_at(level, 0.0)) else {
            wrong.push(format!("{name} has no sky"));
            continue;
        };
        // Between the star at noon and the horizon, where no large body is.
        let look = |sky: &Sky| {
            let ways = (0..64).map(|nth| {
                let (sin, cos) = (nth as f32 / 64.0 * std::f32::consts::TAU).sin_cos();
                Vec3::new(cos, sin, 0.4).normalize()
            });
            let mut light: Vec<f32> = ways
                .map(|way| sky.seen(way, Vec3::ZERO).max_element())
                .collect();
            light.sort_by(f32::total_cmp);
            light[light.len() / 2]
        };
        let (day, night) = (look(&noon), look(&midnight));
        let has_air = noon.around().is_some_and(|around| around.air.is_some());
        let is_right = if has_air {
            with_air += 1;
            day > 0.25 && night < 0.05
        } else {
            without_air += 1;
            day < 0.1 && night < 0.05
        };
        let below = Vec3::new(0.3, 0.2, -0.5).normalize();
        let stars_below = noon.seen(below, Vec3::splat(9.0)) != noon.seen(below, Vec3::ZERO);
        if !is_right || stars_below {
            wrong.push(format!(
                "{name}: {day:.2} by day and {night:.2} at night, stars in the ground: {stars_below}"
            ));
        }
    }
    check(
        wrong.is_empty() && with_air > 0,
        format!("{with_air} ports with air and {without_air} without it, wrong: {wrong:?}"),
    )
}

/// The port is brighter by day than at night, and no hour is much darker than midnight. The light
/// changes slowly while the star and the lamp take turns.
fn light_changes(ports: &[Port]) -> Result<String, String> {
    let mut wrong = Vec::new();
    let mut largest = 0.0_f32;
    for (name, level) in ports {
        let lit = |hour: f64| light(&sky_at(level, hour)?);
        // How much of the light falls on the ground.
        let ground = |light: &Light| on_ground(&light.sun) + light.air;
        let (Some(noon), Some(midnight)) = (lit(12.0), lit(0.0)) else {
            wrong.push(format!("{name} has no light"));
            continue;
        };
        let (day, night) = (ground(&noon).max_element(), ground(&midnight).max_element());
        if day < night * 1.5 || night <= 0.0 {
            wrong.push(format!("{name}: {day:.2} by day and {night:.2} at night"));
        }
        let hours = (0..=MOMENTS).map(|nth| f64::from(nth) * HOURS / f64::from(MOMENTS));
        let lights: Vec<Light> = hours.filter_map(lit).collect();
        let darkest = (lights.iter().map(|light| ground(light).max_element())).fold(day, f32::min);
        if darkest < night * 0.75 {
            wrong.push(format!(
                "{name}: {darkest:.2} at the darkest hour and {night:.2} at midnight"
            ));
        }
        for pair in lights.windows(2) {
            let step = (ground(&pair[0]) - ground(&pair[1])).abs().max_element();
            largest = largest.max(step);
            if step > 0.12 {
                wrong.push(format!("{name}: the light changes by {step:.2} at once"));
                break;
            }
        }
    }
    check(
        wrong.is_empty() && !ports.is_empty(),
        format!("the largest step in 3 minutes is {largest:.3}, wrong: {wrong:?}"),
    )
}

/// The checks. `engine` has the star systems of KOTOR and those of the program.
pub fn probes(all: Result<server_port::Ports, String>) -> Checks {
    let all = match all {
        Ok(all) => ports(&all),
        Err(why) => return vec![("the ports", Err(why))],
    };
    vec![
        ("the star rises and sets at the ports", rises_and_sets(&all)),
        (
            "the sky of the ports by day and at night",
            sky_changes(&all),
        ),
        (
            "the light of the ports by day and at night",
            light_changes(&all),
        ),
    ]
}
