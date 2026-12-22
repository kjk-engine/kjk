//! `kjk distance inspect`: what a level draws beyond its playable ground, as
//! `inspect.json`, as `inspect.md` for reading, and from above as
//! `inspect.png`.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use bevy::math::{Vec2, Vec3};
use serde_json::{Value, json};

use crate::area::{Area, Mesh, Moves};
use crate::ground::{EYE_M, Ground, JUMP_EYE_M, Kind};
use crate::places::{self, Place};
use crate::{side, tenth};

/// Meshes that stand together (or fly on one path), as one thing.
pub struct Group<'a> {
    pub room: &'a str,
    pub kind: Kind,
    pub meshes: Vec<&'a Mesh>,
    pub low: Vec3,
    pub high: Vec3,
    /// How far from the edge of the playable ground its nearest and its
    /// farthest corner stand. The nearest is 0 for one that reaches into it.
    pub near_m: f32,
    pub far_m: f32,
    /// By how many degrees it shifts against the far sky while a player
    /// crosses the whole level. `None` when the player can stand on both
    /// sides of it.
    pub shift: Option<f32>,
}

/// Two meshes closer than this stand together.
const TOGETHER_M: f32 = 3.0;

pub struct Survey<'a> {
    pub area: &'a Area,
    pub ground: Ground,
    pub groups: Vec<Group<'a>>,
    pub places: Vec<Place>,
}

impl<'a> Survey<'a> {
    pub fn of(area: &'a Area) -> Result<Survey<'a>, String> {
        let ground = Ground::of(area)?;
        let groups = groups(area, &ground);
        let places = places::choose(area, &ground);
        Ok(Survey {
            area,
            ground,
            groups,
            places,
        })
    }

    pub fn backdrop(&self) -> Vec<&'a Mesh> {
        (self.groups.iter())
            .filter(|group| group.kind == Kind::Backdrop)
            .flat_map(|group| group.meshes.iter().copied())
            .collect()
    }
}

fn groups<'a>(area: &'a Area, ground: &Ground) -> Vec<Group<'a>> {
    let mut groups: Vec<Group<'a>> = Vec::new();
    for (room, kinds) in area.rooms.iter().zip(&ground.kinds) {
        let first = groups.len();
        for (mesh, kind) in room.meshes.iter().zip(kinds) {
            let mut made = Group {
                room: &room.name,
                kind: *kind,
                meshes: vec![mesh],
                low: mesh.low,
                high: mesh.high,
                near_m: 0.0,
                far_m: 0.0,
                shift: None,
            };
            // The new mesh may join groups that stood apart until now.
            let mut i = first;
            while i < groups.len() {
                let had = &groups[i];
                let apart = (made.low - had.high).max(had.low - made.high).max_element();
                let one = *kind == Kind::Ground || apart < TOGETHER_M;
                if had.kind == *kind && *kind != Kind::Backdrop && one {
                    let mut had = groups.remove(i);
                    had.meshes.append(&mut made.meshes);
                    made.meshes = had.meshes;
                    made.low = made.low.min(had.low);
                    made.high = made.high.max(had.high);
                } else {
                    i += 1;
                }
            }
            groups.push(made);
        }
    }
    let middle = ground.middle();
    for group in &mut groups {
        let corners: Vec<Vec3> = (group.meshes.iter())
            .flat_map(|mesh| mesh.triangles.iter().flatten().copied())
            .collect();
        let every = (corners.len() / 3000).max(1);
        let away = |at: Vec3| {
            if ground.walk_grid.at(at.truncate()).is_some() {
                return 0.0;
            }
            (ground.edges.iter())
                .map(|edge| edge.at.truncate().distance(at.truncate()))
                .fold(f32::MAX, f32::min)
        };
        (group.near_m, group.far_m) = (corners.iter().step_by(every))
            .map(|at| away(*at))
            .fold((f32::MAX, 0.0f32), |(near, far), d| {
                (near.min(d), far.max(d))
            });
        if group.near_m > 0.0 {
            let at = group.low.midpoint(group.high).truncate();
            let from_middle = at - middle;
            let (least, most) = (ground.stands.iter())
                .map(|stand| from_middle.angle_to(at - stand.truncate()).to_degrees())
                .fold((0.0f32, 0.0f32), |(l, m), turn| (l.min(turn), m.max(turn)));
            group.shift = Some(most - least);
        }
    }
    groups.sort_by(|a, b| (order(a.kind).cmp(&order(b.kind))).then(a.near_m.total_cmp(&b.near_m)));
    groups
}

fn order(kind: Kind) -> u8 {
    match kind {
        Kind::Ground => 0,
        Kind::Thing => 1,
        Kind::Moving => 2,
        Kind::Backdrop => 3,
    }
}

fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Ground => "ground",
        Kind::Thing => "thing",
        Kind::Moving => "moving thing",
        Kind::Backdrop => "painted backdrop",
    }
}

fn point(at: Vec3) -> Value {
    json!(at.to_array().map(tenth))
}

fn moves_json(moves: &Moves) -> Value {
    json!({
        "clip": moves.clip,
        "seconds": tenth(moves.seconds),
        "from": point(moves.low),
        "to": point(moves.high),
    })
}

impl Group<'_> {
    fn textures(&self) -> Vec<&str> {
        let mut names: Vec<&str> = (self.meshes.iter())
            .filter_map(|mesh| mesh.texture.as_deref())
            .collect();
        names.sort_unstable();
        names.dedup();
        names
    }

    fn triangles(&self) -> usize {
        self.meshes.iter().map(|mesh| mesh.triangles.len()).sum()
    }

    fn triangles_beyond(&self, ground: &Ground) -> usize {
        (self.meshes.iter().flat_map(|mesh| &mesh.triangles))
            .filter(|t| {
                let middle = (t[0] + t[1] + t[2]) / 3.0;
                ground.walk_grid.at(middle.truncate()).is_none()
            })
            .count()
    }

    pub fn moves(&self) -> Option<&Moves> {
        (self.meshes.iter())
            .filter_map(|mesh| mesh.moves.as_ref())
            .max_by(|a, b| a.low.distance(a.high).total_cmp(&b.low.distance(b.high)))
    }

    fn json(&self, ground: &Ground) -> Value {
        let middle = self.low.midpoint(self.high).truncate() - ground.middle();
        json!({
            "room": self.room,
            "kind": kind_name(self.kind),
            "nodes": self.meshes.iter().map(|mesh| &mesh.node).collect::<Vec<_>>(),
            "textures": self.textures(),
            "mean_colour": self.meshes.iter()
                .max_by_key(|mesh| mesh.triangles.len()).map(|mesh| mesh.mean),
            "triangles": self.triangles(),
            "triangles_beyond_the_edge": self.triangles_beyond(ground),
            "low": point(self.low),
            "high": point(self.high),
            "nearest_to_the_edge_m": tenth(self.near_m),
            "farthest_from_the_edge_m": tenth(self.far_m),
            "bearing_from_the_middle": tenth(crate::bearing(middle)),
            "shift_across_the_level_degrees": self.shift.map(tenth),
            "moves": self.moves().map(moves_json),
        })
    }
}

/// The edge summed up on one of the eight sides.
struct Side {
    name: &'static str,
    edge_m: usize,
    ground_m: [f32; 3],
    end_height_m: [f32; 3],
    crest_m: [f32; 3],
    rim_seen: [f32; 2],
}

/// The least, the middle and the most of `values`.
fn three(mut values: Vec<f32>) -> [f32; 3] {
    values.sort_by(f32::total_cmp);
    match values.as_slice() {
        [] => [0.0; 3],
        all => [all[0], all[all.len() / 2], all[all.len() - 1]],
    }
}

/// How much of the playable ground sees each place of the drawn ground's
/// end, from 0 to 1: standing, and at the top of the highest jump.
pub fn rim_seen(ground: &Ground) -> Vec<[f32; 2]> {
    let every = (ground.stands.len() / 400).max(1);
    let stands: Vec<Vec3> = ground.stands.iter().step_by(every).copied().collect();
    (ground.rim.iter())
        .map(|rim| {
            [EYE_M, JUMP_EYE_M].map(|eye| {
                let seen = (stands.iter())
                    .filter(|stand| ground.sees(**stand + Vec3::Z * eye, *rim + Vec3::Z * 0.3))
                    .count();
                seen as f32 / stands.len().max(1) as f32
            })
        })
        .collect()
}

fn sides(ground: &Ground, seen: &[[f32; 2]]) -> Vec<Side> {
    let middle = ground.middle();
    let side_of = |at: Vec3| side(crate::bearing(at.truncate() - middle));
    (0..8)
        .map(|n| side(n as f32 * 45.0))
        .filter_map(|name| {
            let edges: Vec<_> = (ground.edges.iter())
                .filter(|edge| side_of(edge.at) == name)
                .collect();
            let beyond: Vec<_> = edges.iter().map(|edge| ground.beyond(edge)).collect();
            let of = |value: fn(&crate::ground::Beyond) -> f32| {
                three(beyond.iter().map(value).collect())
            };
            let rim: Vec<[f32; 2]> = (ground.rim.iter().zip(seen))
                .filter(|(at, _)| side_of(**at) == name)
                .map(|(_, seen)| *seen)
                .collect();
            (!edges.is_empty()).then(|| Side {
                name,
                edge_m: edges.len() * crate::ground::EDGE_STEP_M as usize,
                ground_m: of(|b| b.ground_m),
                end_height_m: of(|b| b.end_height_m),
                crest_m: of(|b| b.crest_m),
                rim_seen: [0, 1]
                    .map(|n| rim.iter().map(|seen| seen[n]).sum::<f32>() / rim.len().max(1) as f32),
            })
        })
        .collect()
}

/// Writes the report and the picture into `out`, and gives their paths.
pub fn run(survey: &Survey, out: &Path) -> Result<Vec<PathBuf>, String> {
    std::fs::create_dir_all(out).map_err(|error| format!("{}: {error}", out.display()))?;
    let ground = &survey.ground;
    let seen = rim_seen(ground);
    let sides = sides(ground, &seen);
    let (low, high) = ground.span();
    let edges: Vec<Value> = (ground.edges.iter())
        .map(|edge| {
            let beyond = ground.beyond(edge);
            json!({
                "at": point(edge.at),
                "out": tenth(crate::bearing(edge.out)),
                "drawn_ground_beyond_m": beyond.ground_m,
                "its_end_over_the_edge_m": tenth(beyond.end_height_m),
                "its_crest_over_the_edge_m": tenth(beyond.crest_m),
                "its_crest_at_m": beyond.crest_at_m,
            })
        })
        .collect();
    let rim: Vec<Value> = (ground.rim.iter().zip(&seen))
        .map(|(at, seen)| {
            let share = |seen: f32| (f64::from(seen) * 1000.0).round() / 1000.0;
            json!({
                "at": point(*at),
                "seen_standing_from_share_of_the_level": share(seen[0]),
                "seen_jumping_from_share_of_the_level": share(seen[1]),
            })
        })
        .collect();
    let report = json!({
        "game": survey.area.game,
        "module": survey.area.module,
        "playable_ground": {
            "low": point(low),
            "high": point(high),
            "area_m2": (ground.walk.iter().map(|[a, b, c]| {
                (*b - *a).truncate().perp_dot((*c - *a).truncate()).abs() * 0.5
            }).sum::<f32>()).round(),
            "faces_that_the_entry_does_not_join": ground.apart,
            "outline": ground.outline.iter().map(|([a, b], _)| [point(*a), point(*b)]).collect::<Vec<_>>(),
        },
        "edge": edges,
        "end_of_the_drawn_ground": rim,
        "drawn": survey.groups.iter().map(|group| group.json(ground)).collect::<Vec<_>>(),
        "places": survey.places,
    });
    let paths = ["inspect.json", "inspect.md", "inspect.png"].map(|name| out.join(name));
    let save = |path: &Path, bytes: &[u8]| {
        std::fs::write(path, bytes).map_err(|error| format!("{}: {error}", path.display()))
    };
    let json = serde_json::to_vec_pretty(&report).map_err(|error| error.to_string())?;
    save(&paths[0], &json)?;
    save(&paths[1], words(survey, &sides, &seen).as_bytes())?;
    (crate::map::draw(survey, &seen).save(&paths[2]))
        .map_err(|error| format!("{}: {error}", paths[2].display()))?;
    Ok(paths.into())
}

fn words(survey: &Survey, sides: &[Side], seen: &[[f32; 2]]) -> String {
    let ground = &survey.ground;
    let (low, high) = ground.span();
    let size = high - low;
    let mut text = format!(
        "# {} seen from its edge\n\nThe playable ground is {:.0} m from west to east and {:.0} m from south to north. Its heights go from {:.1} to {:.1} m. {} walkable faces do not join the entry.\n\n",
        survey.area.module, size.x, size.y, low.z, high.z, ground.apart
    );
    text += "## The edge on each side\n\nEach cell gives the least, the middle and the most. Heights are over the edge. \"End seen\" is how much of the playable ground sees the end of the drawn ground on that side, past the dunes and the things between. The first number is for a standing character and the second for the camera at the top of the highest Force Jump.\n\n| Side | Edge | Drawn ground goes on for | Height where it ends | Its highest point | End seen |\n|---|---|---|---|---|---|\n";
    let row = |v: [f32; 3]| format!("{:.0} / {:.0} / {:.0} m", v[0], v[1], v[2]);
    for side in sides {
        let _ = writeln!(
            text,
            "| {} | {} m | {} | {} | {} | {:.0}% / {:.0}% |",
            side.name,
            side.edge_m,
            row(side.ground_m),
            row(side.end_height_m),
            row(side.crest_m),
            side.rim_seen[0] * 100.0,
            side.rim_seen[1] * 100.0
        );
    }
    let hidden = |n: usize| seen.iter().filter(|seen| seen[n] == 0.0).count();
    let _ = writeln!(
        text,
        "\nOf {} measured places of the drawn ground's end, {} are hidden from every standing character and {} even from the highest jump.\n\n## What is drawn\n\n\"Shift\" is by how many degrees the thing moves against the far sky while a player crosses the whole level.\n\n| Kind | Room | Meshes | Triangles | Beyond the edge | From the edge | Heights | Bearing | Shift | Textures |\n|---|---|---|---|---|---|---|---|---|---|",
        seen.len(),
        hidden(0),
        hidden(1)
    );
    for group in &survey.groups {
        if group.far_m < 1.0 {
            continue;
        }
        let middle = group.low.midpoint(group.high).truncate() - ground.middle();
        let bearing = crate::bearing(middle);
        let _ = writeln!(
            text,
            "| {} | {} | {} | {} | {} | {:.0} to {:.0} m | {:.0} to {:.0} m | {:.0} ({}) | {} | {} |",
            kind_name(group.kind),
            group.room,
            group.meshes.len(),
            group.triangles(),
            group.triangles_beyond(ground),
            group.near_m,
            group.far_m,
            group.low.z,
            group.high.z,
            bearing,
            side(bearing),
            group
                .shift
                .map_or("-".into(), |shift| format!("{shift:.0}")),
            group.textures().join(", ")
        );
    }
    let moving: Vec<_> = (survey.groups.iter())
        .filter_map(|group| group.moves().map(|moves| (group, moves)))
        .collect();
    if !moving.is_empty() {
        text +=
            "\n## What moves\n\n| Thing | Clip | Its path fits in | Heights |\n|---|---|---|---|\n";
        for (group, moves) in moving {
            let size = moves.high - moves.low;
            let _ = writeln!(
                text,
                "| {} | {}, {:.0} s | {:.0} by {:.0} m | {:.0} to {:.0} m |",
                group.meshes[0].node,
                moves.clip,
                moves.seconds,
                size.x,
                size.y,
                moves.low.z,
                moves.high.z
            );
        }
    }
    let _ = writeln!(text, "\n## Places that check looks from\n");
    for place in &survey.places {
        let at = Vec3::from_array(place.at);
        let covered: f32 = (0..36)
            .map(|i| ground.covered(at, i as f32 * 10.0))
            .sum::<f32>()
            / 36.0;
        let open = (0..36)
            .filter(|i| ground.covered(at, *i as f32 * 10.0) < 0.0)
            .count();
        let _ = writeln!(
            text,
            "- {}: {:.1}, {:.1}, {:.1}. The level covers the view up to {:.1} degrees on average, and {:.0}% of the way round shows the far view below the eye's own height.",
            place.name,
            at.x,
            at.y,
            at.z,
            covered,
            open as f32 / 0.36
        );
    }
    let _ = writeln!(
        text,
        "\nThe eye stands {EYE_M} m over the soles. A bearing is in degrees counterclockwise from east (+X)."
    );
    text
}

/// The middle of a box seen from above.
pub fn middle_of(low: Vec3, high: Vec3) -> Vec2 {
    low.midpoint(high).truncate()
}
