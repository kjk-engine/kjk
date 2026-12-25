//! A record of the game (`KJK_LOOSE_RECORD`) played on the dressed body, to
//! find out what threw the cloth there. A record has the poses, the places
//! and the times of the frames, but not the weapons.

use std::collections::BTreeMap;
use std::path::Path;

use glam::{Quat, Vec3};
use loose::Frame;
use loose::drape::Prop;
use loose_wear::record::{self, Step};
use loose_wear::wearing::Wearing;

use crate::cast::Cast;

/// How long the cloth of a new body goes along with it, in milliseconds
/// (`game::loose_parts`).
const GOES_ALONG_MS: f64 = 250.0;

fn frame(n: &[f32]) -> Frame {
    Frame::new(
        Vec3::new(n[0], n[1], n[2]),
        Quat::from_xyzw(n[3], n[4], n[5], n[6]),
    )
}

/// Reads a weapon: its node, both ends of its capsule in the space of the node,
/// and its radius.
fn weapon(cast: &Cast, text: &str) -> Result<Prop, String> {
    let wrong = || format!("{text}: write it as node:x,y,z,x,y,z,radius");
    let (name, numbers) = text.split_once(':').ok_or_else(wrong)?;
    let node = (cast.ir.node_index(name)).ok_or_else(|| format!("the body has no bone {name}"))?;
    let n = (numbers.split(','))
        .map(|n| n.parse::<f32>().map_err(|_| wrong()))
        .collect::<Result<Vec<f32>, String>>()?;
    match n[..] {
        [a, b, c, d, e, f, radius] => Ok(Prop {
            node,
            ends: [Vec3::new(a, b, c), Vec3::new(d, e, f)],
            radius,
        }),
        _ => Err(wrong()),
    }
}

/// Prints one line for each frame in which time went on, up to `until`
/// seconds. It tells how high the highest point of the guide is above the
/// floor, how fast the fastest one moves, and how much the longest edge grew. The last three
/// numbers are those of `Drape::raised` for the skirt.
pub fn play(cast: &Cast, path: &Path, until: f64, weapons: &[String]) -> Result<(), String> {
    let props = (weapons.iter())
        .map(|text| weapon(cast, text))
        .collect::<Result<Vec<Prop>, String>>()?;
    let steps = record::read(path)?;
    let nodes: Vec<usize> = (0..cast.ir.nodes.len()).collect();
    // A game makes the body anew when its clothes change. The one that was there for the
    // longest time counts.
    let mut bodies: BTreeMap<Option<u64>, usize> = BTreeMap::new();
    for step in steps.iter().filter(|x| x.locals.len() / 7 >= nodes.len()) {
        *bodies.entry(step.body).or_default() += 1;
    }
    let body = bodies.iter().max_by_key(|(_, count)| **count);
    let first = (steps.iter())
        .find(|step| body.is_none_or(|(body, _)| step.body == *body))
        .ok_or("the record is empty")?;
    let own = |step: &&Step| step.body == first.body && step.ms <= until * 1e3;
    if first.locals.len() / 7 < nodes.len() {
        return Err(format!(
            "the record has {} nodes, and the body has {}",
            first.locals.len() / 7,
            nodes.len()
        ));
    }
    let mut wearing = Wearing::new(&cast.model);
    let mut was: Vec<Vec3> = Vec::new();
    println!(
        "      ms      dt  yaw  steps  reset  highest m  fastest m/s  stretch %  waist %  folded %  up mm"
    );
    for step in steps.iter().filter(own) {
        if step.ms - first.ms <= GOES_ALONG_MS {
            wearing.go_along();
        }
        let root = frame(&step.root);
        wearing.set_props(&props);
        wearing.set_wind(step.wind.map_or(Vec3::ZERO, Vec3::from_array));
        wearing.step(step.dt, (root, step.floor, step.risen), &nodes, |n| {
            Some(frame(&step.locals[n * 7..n * 7 + 7]))
        });
        let drape = wearing.drape().ok_or("no loose cloth")?;
        let points: Vec<Vec3> = drape.points().collect();
        let dt = step.dt.unwrap_or(0.0);
        let fastest = (points.iter().zip(&was))
            .map(|(a, b)| a.distance(*b) / dt.max(1e-3))
            .fold(0.0, f32::max);
        let stretch = (drape.pattern().edges())
            .map(|([a, b], rest)| {
                points[usize::from(a)].distance(points[usize::from(b)]) / rest - 1.0
            })
            .fold(0.0, f32::max);
        if step.dt.is_none() || dt > 0.0 {
            let ahead = root.rotation * Vec3::Y;
            let [up, above, folded] = drape.raised().unwrap_or_default();
            println!(
                "{:8.1} {dt:7.4} {:4.0} {:6} {:>6} {:10.3} {fastest:12.2} {:10.1} {:8.0} {:9.0} {:6.0}",
                step.ms,
                ahead.y.atan2(ahead.x).to_degrees(),
                wearing.substeps(),
                wearing.reset(),
                points.iter().map(|p| p.z).fold(f32::MIN, f32::max) - step.floor.unwrap_or(0.0),
                stretch * 100.0,
                above * 100.0,
                folded * 100.0,
                up * 1000.0,
            );
        }
        was = points;
    }
    Ok(())
}
