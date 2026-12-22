//! `kjk sky-ships`: reads the ships that a room of a game's own sky moves,
//! and writes them as `[[ship]]` and `[[lane]]` tables of a sky file
//! (`docs/SKY.md`), one lane for each ship on its exact path.

use std::fmt::Write as _;

use asset_odyssey::anim::{AnimationIr, pose};
use asset_odyssey::model::ModelIr;
use bevy::math::{Mat4, Quat, Vec3};
use kjk_game::sky_file::Sky;
use kjk_game::sky_file::traffic::Placed;

/// How far a lane may lie from the clip's movement, in metres and in degrees.
const NEAR_M: f32 = 0.05;
const NEAR_DEG: f32 = 0.5;
/// Meshes that keep their places to each other and are at most this far
/// apart, in metres, are one ship.
const ONE_SHIP_M: f32 = 15.0;
/// A mesh that its clip moves less than this, in metres, is no ship.
const FLIES_M: f32 = 100.0;

struct Ship {
    room: String,
    /// Its meshes' nodes, by name. The first is the one that `stops` follows.
    nodes: Vec<String>,
    lead: usize,
    triangles: usize,
    stops: Vec<(f32, Placed)>,
}

/// Where the clip has node `node` at `time`, in game space.
fn placed(ir: &ModelIr, clip: &AnimationIr, frame: Mat4, node: usize, time: f32) -> Placed {
    let world = frame * kjk_game::scene::to_mat4(&pose(ir, clip, 1.0, time)[node]);
    let (_, turn, at) = world.to_scale_rotation_translation();
    Placed {
        at,
        turn,
        there: 1.0,
    }
}

fn between(a: &(f32, Placed), b: &(f32, Placed), time: f32) -> Placed {
    let part = (time - a.0) / (b.0 - a.0).max(1e-6);
    Placed {
        at: a.1.at.lerp(b.1.at, part),
        turn: a.1.turn.lerp(b.1.turn, part),
        there: 1.0,
    }
}

fn apart(a: &Placed, b: &Placed) -> (f32, f32) {
    let turn: Quat = a.turn;
    (a.at.distance(b.at), turn.angle_between(b.turn).to_degrees())
}

/// Whether the clip keeps node `other` in one place beside node `lead`.
fn fixed(ir: &ModelIr, clip: &AnimationIr, lead: usize, other: usize) -> bool {
    let beside = |time: f32| {
        let pose = pose(ir, clip, 1.0, time);
        let world = |node: usize| kjk_game::scene::to_mat4(&pose[node]);
        let (_, turn, at) = (world(lead).inverse() * world(other)).to_scale_rotation_translation();
        Placed {
            at,
            turn,
            there: 1.0,
        }
    };
    let first = beside(0.0);
    first.at.length() <= ONE_SHIP_M
        && (1..24).all(|step| {
            let (metres, degrees) = apart(&first, &beside(clip.length * step as f32 / 24.0));
            metres <= NEAR_M && degrees <= NEAR_DEG
        })
}

/// The clip's movement of a node as stops with straight lines between them.
fn stops(ir: &ModelIr, clip: &AnimationIr, frame: Mat4, node: usize) -> Vec<(f32, Placed)> {
    let mut times = vec![0.0, clip.length];
    let mut above = Some(node);
    while let Some(at) = above {
        let this = &ir.nodes[at];
        for track in (clip.tracks.iter()).filter(|t| t.node.eq_ignore_ascii_case(&this.name)) {
            times.extend(track.positions.iter().map(|key| key.0));
            times.extend(track.orientations.iter().map(|key| key.0));
        }
        above = this.parent.filter(|parent| *parent != at);
    }
    times.retain(|time| (0.0..=clip.length).contains(time));
    times.sort_by(f32::total_cmp);
    times.dedup_by(|a, b| *a - *b < 1e-4);
    let at = |time: f32| (time, placed(ir, clip, frame, node, time));
    let mut found = vec![at(times[0])];
    for time in &times[1..] {
        // The parts still to do, the nearest last.
        let mut open = vec![at(*time)];
        while let Some(end) = open.last().copied() {
            let start = found[found.len() - 1];
            let far = [0.25, 0.5, 0.75].iter().any(|part| {
                let time = start.0 + (end.0 - start.0) * part;
                let (metres, degrees) = apart(&between(&start, &end, time), &at(time).1);
                metres > NEAR_M || degrees > NEAR_DEG
            });
            if far && end.0 - start.0 > 0.02 {
                open.push(at(0.5 * (start.0 + end.0)));
            } else {
                found.push(end);
                open.pop();
            }
        }
    }
    found
}

/// The text of the tables for the ships of `rooms` (every room when empty),
/// with a line on how near the lanes are.
pub fn made(
    discovery: &vfs::Discovery,
    game: &str,
    module: &str,
    rooms: &[String],
) -> Result<(String, String), String> {
    let read = kjk_game::viewer::module_rooms(discovery, game, module, None)?;
    let mut ships = Vec::new();
    let (mut worst_m, mut worst_deg) = (0.0f32, 0.0f32);
    for room in &read.rooms {
        if !rooms.is_empty()
            && !rooms
                .iter()
                .any(|name| name.eq_ignore_ascii_case(&room.name))
        {
            continue;
        }
        let Some(model) = room.model.map(|index| &read.models[index]) else {
            continue;
        };
        let (ir, frame) = (&model.ir, kjk_game::scene::placement(model));
        let loops = |clip: &&AnimationIr| {
            clip.name.to_ascii_lowercase().starts_with("animloop") && clip.length > 0.0
        };
        for clip in ir.animations.iter().filter(loops) {
            let mut own: Vec<Ship> = Vec::new();
            for mesh in ir.meshes.iter().filter(|mesh| !mesh.indices.is_empty()) {
                let name = ir.nodes[mesh.node].name.to_ascii_lowercase();
                if let Some(ship) =
                    (own.iter_mut()).find(|ship| fixed(ir, clip, ship.lead, mesh.node))
                {
                    ship.nodes.push(name);
                    ship.triangles += mesh.indices.len() / 3;
                    continue;
                }
                let stops = stops(ir, clip, frame, mesh.node);
                let (low, high) = (stops.iter()).fold((Vec3::MAX, Vec3::MIN), |(l, h), s| {
                    (l.min(s.1.at), h.max(s.1.at))
                });
                if low.distance(high) < FLIES_M {
                    continue;
                }
                for step in 0..2000 {
                    let time = clip.length * step as f32 / 2000.0;
                    let next = stops
                        .partition_point(|s| s.0 <= time)
                        .clamp(1, stops.len() - 1);
                    let ours = between(&stops[next - 1], &stops[next], time);
                    let (m, deg) = apart(&ours, &placed(ir, clip, frame, mesh.node, time));
                    (worst_m, worst_deg) = (worst_m.max(m), worst_deg.max(deg));
                }
                own.push(Ship {
                    room: room.name.to_ascii_lowercase(),
                    nodes: vec![name],
                    lead: mesh.node,
                    triangles: mesh.indices.len() / 3,
                    stops,
                });
            }
            ships.append(&mut own);
        }
    }
    if ships.is_empty() {
        return Err(format!(
            "{module} has no room that flies a mesh over {FLIES_M} m"
        ));
    }
    let mut text = String::new();
    for ship in &ships {
        let (room, node, parts) = (&ship.room, &ship.nodes[0], ship.nodes.join("+"));
        let list = |row: &dyn Fn(&(f32, Placed)) -> String| {
            ship.stops.iter().map(row).collect::<Vec<_>>().join(", ")
        };
        let points = list(&|(_, p)| format!("[{:.3}, {:.3}, {:.3}]", p.at.x, p.at.y, p.at.z));
        let times = list(&|(time, _)| format!("{time:.4}"));
        let turns = list(&|(_, p)| {
            let q = p.turn;
            format!("[{:.5}, {:.5}, {:.5}, {:.5}]", q.x, q.y, q.z, q.w)
        });
        let _ = write!(
            text,
            "[[ship]]\nname = \"{node}\"\nmodel = \"{room}/{parts}\"\n\n\
             [[lane]]\nname = \"{node}\"\nships = [\"{node}\"]\npoints = [{points}]\n\
             times = [{times}]\nturns = [{turns}]\n\n"
        );
    }
    Sky::parse(&text, None).map_err(|why| format!("the lanes cannot be read back: {why}"))?;
    let about = format!(
        "{} ships, {} triangles, {} stops; at most {:.3} m and {:.2} degrees from the game's own movement",
        ships.len(),
        ships.iter().map(|ship| ship.triangles).sum::<usize>(),
        ships.iter().map(|ship| ship.stops.len()).sum::<usize>(),
        worst_m,
        worst_deg,
    );
    Ok((text, about))
}
