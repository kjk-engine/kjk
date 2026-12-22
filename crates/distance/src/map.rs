//! `inspect.png`: the level from above, the wider surroundings with the
//! backdrop's walls, and the backdrop itself all the way round.

use bevy::math::{Vec2, Vec3};
use image::{Rgb, RgbImage, imageops};

use crate::ground::{EYE_M, Kind};
use crate::inspect::{Survey, middle_of};
use crate::panorama::{self, Strip};
use crate::text::{Writer, blend, dot, line};

const PAPER: [u8; 3] = [24, 24, 28];
const INK: [u8; 3] = [236, 236, 230];
const EDGE: [u8; 3] = [255, 72, 40];
const HIDDEN: [u8; 3] = [70, 200, 230];
const SEEN: [u8; 3] = [255, 60, 220];
const JUMP: [u8; 3] = [255, 170, 40];
const THING: [u8; 3] = [120, 92, 200];
const MOVING: [u8; 3] = [90, 230, 120];
const WALL: [u8; 3] = [240, 200, 60];

const WIDE: u32 = 2800;
const NEAR_WIDE: u32 = 1700;
const GAP: u32 = 24;

/// Game space seen from above, north up.
struct Sheet {
    low: Vec2,
    px_per_m: f32,
    tall: f32,
}

impl Sheet {
    fn new(low: Vec2, high: Vec2, wide: f32, most_tall: f32) -> Sheet {
        let size = high - low;
        let px_per_m = (wide / size.x).min(most_tall / size.y);
        Sheet {
            low,
            px_per_m,
            tall: size.y * px_per_m,
        }
    }

    fn at(&self, p: Vec2) -> (f32, f32) {
        let p = (p - self.low) * self.px_per_m;
        (p.x, self.tall - p.y)
    }

    fn back(&self, x: u32, y: u32) -> Vec2 {
        self.low + Vec2::new(x as f32 + 0.5, self.tall - y as f32 - 0.5) / self.px_per_m
    }
}

pub fn draw(survey: &Survey, seen: &[[f32; 2]]) -> RgbImage {
    let writer = Writer::new();
    let near = near(survey, seen, &writer);
    let far = far(survey, &writer, WIDE - NEAR_WIDE - 3 * GAP);
    let strip = strip(survey, &writer);
    let body = near.height().max(far.height() + 600);
    let tall = 80 + body + GAP + strip.as_ref().map_or(0, |strip| strip.height() + 40);
    let mut all = RgbImage::from_pixel(WIDE, tall, Rgb(PAPER));
    let title = format!(
        "{}: what it draws beyond its playable ground",
        survey.area.module
    );
    writer.write(&mut all, (GAP as f32, 18.0), 42.0, INK, &title);
    imageops::replace(&mut all, &near, i64::from(GAP), 80);
    let left = (NEAR_WIDE + 2 * GAP) as f32;
    imageops::replace(&mut all, &far, left as i64, 80);
    let mut y = 80.0 + far.height() as f32 + 24.0;
    for (ink, text) in [
        (EDGE, "The playable ground ends here"),
        (SEEN, "The drawn ground ends here, and a player can see it"),
        (JUMP, "The same, seen only from a high Force Jump"),
        (
            HIDDEN,
            "The drawn ground ends here, hidden from every place",
        ),
        (THING, "Models that are not ground"),
        (WALL, "Walls with a painted picture"),
        (MOVING, "Things that fly, and the box of their path"),
        (INK, "The places that check looks from"),
    ] {
        line(
            &mut all,
            (left, y + 14.0),
            (left + 60.0, y + 14.0),
            7.0,
            ink,
        );
        writer.write(&mut all, (left + 80.0, y), 28.0, INK, text);
        y += 42.0;
    }
    for text in [
        "Brighter ground is the playable part. North (+Y) is up, east (+X) is right.",
        "The squares of the left map are 50 m wide, those of the right map 250 m.",
    ] {
        writer.write(&mut all, (left, y + 10.0), 25.0, INK, text);
        y += 36.0;
    }
    if let Some(strip) = strip {
        let top = 80 + body + GAP;
        let text = "The painted walls alone, all the way round, from the middle of the level at the eye's height on its highest ground";
        writer.write(&mut all, (GAP as f32, top as f32), 28.0, INK, text);
        imageops::replace(&mut all, &strip, i64::from(GAP), i64::from(top) + 40);
    }
    all
}

fn grid(to: &mut RgbImage, sheet: &Sheet, step: f32) {
    let (wide, tall) = to.dimensions();
    for y in 0..tall {
        for x in 0..wide {
            let at = sheet.back(x, y);
            let next = at + Vec2::new(1.0, -1.0) / sheet.px_per_m;
            let cell = |v: f32| (v / step).floor();
            if cell(at.x) != cell(next.x) || cell(at.y) != cell(next.y) {
                blend(to, (x as i32, y as i32), [255; 3], 0.10);
            }
        }
    }
}

fn near(survey: &Survey, seen: &[[f32; 2]], writer: &Writer) -> RgbImage {
    let ground = &survey.ground;
    let drawn = &ground.drawn;
    let high = drawn.low + Vec2::new(drawn.wide as f32, drawn.high as f32) * drawn.cell;
    let sheet = Sheet::new(drawn.low, high, NEAR_WIDE as f32, 2100.0);
    let sand = (survey.groups.iter())
        .find(|group| group.kind == Kind::Ground)
        .map_or([150; 3], |group| group.meshes[0].mean);
    let mut to = RgbImage::from_fn(NEAR_WIDE, sheet.tall as u32, |x, y| {
        let at = sheet.back(x, y);
        let Some(z) = drawn.at(at) else {
            return Rgb([8, 8, 10]);
        };
        let slope = |way: Vec2| drawn.at(at + way * 2.0).map_or(0.0, |other| other - z);
        let light = (1.0 + (slope(Vec2::Y) - slope(Vec2::X)) * 0.35).clamp(0.45, 1.5);
        let playable = if ground.walk_grid.at(at).is_some() {
            1.0
        } else {
            0.5
        };
        Rgb(sand.map(|v| (f32::from(v) * light * playable).min(255.0) as u8))
    });
    for group in survey
        .groups
        .iter()
        .filter(|group| group.kind == Kind::Thing)
    {
        for triangle in group.meshes.iter().flat_map(|mesh| &mesh.triangles) {
            fill(
                &mut to,
                triangle.map(|p| sheet.at(p.truncate())),
                THING,
                0.35,
            );
        }
    }
    grid(&mut to, &sheet, 50.0);
    for ([a, b], _) in &ground.outline {
        line(
            &mut to,
            sheet.at(a.truncate()),
            sheet.at(b.truncate()),
            4.0,
            EDGE,
        );
    }
    for [a, b] in &ground.inner {
        line(
            &mut to,
            sheet.at(a.truncate()),
            sheet.at(b.truncate()),
            2.0,
            EDGE,
        );
    }
    for (at, seen) in ground.rim.iter().zip(seen) {
        let (ink, size) = match *seen {
            [standing, _] if standing > 0.0 => (SEEN, 5.0 + standing.sqrt() * 9.0),
            [_, jumping] if jumping > 0.0 => (JUMP, 5.0 + jumping.sqrt() * 9.0),
            _ => (HIDDEN, 4.0),
        };
        dot(&mut to, sheet.at(at.truncate()), size, ink);
    }
    for place in &survey.places {
        let at = sheet.at(Vec3::from_array(place.at).truncate());
        dot(&mut to, at, 7.0, INK);
        writer.label(&mut to, (at.0, at.1 - 24.0), 26.0, INK, &place.name);
    }
    to
}

fn far(survey: &Survey, writer: &Writer, wide: u32) -> RgbImage {
    let (low, high) = (survey.groups.iter())
        .flat_map(|group| {
            let moves = group.moves().map(|moves| (moves.low, moves.high));
            [Some((group.low, group.high)), moves]
        })
        .flatten()
        .fold((Vec3::MAX, Vec3::MIN), |(l, h), (a, b)| {
            (l.min(a), h.max(b))
        });
    let margin = Vec2::splat(60.0);
    let (low, high) = (low.truncate() - margin, high.truncate() + margin);
    let sheet = Sheet::new(low, high, wide as f32, 1500.0);
    let mut to = RgbImage::from_pixel(wide, sheet.tall as u32, Rgb([8, 8, 10]));
    let square = |to: &mut RgbImage, low: Vec3, high: Vec3, thick: f32, ink: [u8; 3]| {
        let corners = [
            (low.x, low.y),
            (high.x, low.y),
            (high.x, high.y),
            (low.x, high.y),
        ];
        for i in 0..4 {
            let at = |(x, y): (f32, f32)| sheet.at(Vec2::new(x, y));
            line(to, at(corners[i]), at(corners[(i + 1) % 4]), thick, ink);
        }
    };
    for group in &survey.groups {
        let ink = match group.kind {
            Kind::Ground => [130, 108, 76],
            Kind::Thing => THING,
            Kind::Moving => {
                if let Some(moves) = group.moves() {
                    square(&mut to, moves.low, moves.high, 1.0, [40, 110, 60]);
                }
                dot(
                    &mut to,
                    sheet.at(middle_of(group.low, group.high)),
                    5.0,
                    MOVING,
                );
                continue;
            }
            Kind::Backdrop => {
                let flat = group.high.z - group.low.z < 1.0;
                if !flat {
                    for triangle in group.meshes.iter().flat_map(|mesh| &mesh.triangles) {
                        let [a, b, c] = triangle.map(|p| sheet.at(p.truncate()));
                        for (a, b) in [(a, b), (b, c), (c, a)] {
                            line(&mut to, a, b, 3.0, WALL);
                        }
                    }
                    let name = group.meshes[0].texture.as_deref().unwrap_or("no texture");
                    let at = sheet.at(middle_of(group.low, group.high));
                    writer.label(&mut to, at, 24.0, WALL, name);
                }
                continue;
            }
        };
        for triangle in group.meshes.iter().flat_map(|mesh| &mesh.triangles) {
            fill(&mut to, triangle.map(|p| sheet.at(p.truncate())), ink, 1.0);
        }
    }
    grid(&mut to, &sheet, 250.0);
    for ([a, b], _) in &survey.ground.outline {
        line(
            &mut to,
            sheet.at(a.truncate()),
            sheet.at(b.truncate()),
            3.0,
            EDGE,
        );
    }
    to
}

fn strip(survey: &Survey, writer: &Writer) -> Option<RgbImage> {
    let backdrop = survey.backdrop();
    if backdrop.is_empty() {
        return None;
    }
    let strip = Strip {
        px_per_degree: (WIDE - 2 * GAP) as f32 / 360.0,
        low: -10.0,
        high: 25.0,
    };
    let top = survey.ground.span().1.z;
    let eye = survey.ground.middle().extend(top + EYE_M);
    let mut whole = panorama::draw(&backdrop, eye, strip);
    bearings(&mut whole, strip, writer);
    // The horizon again at twice the size, in two halves.
    let large = Strip {
        px_per_degree: strip.px_per_degree * 2.0,
        low: -4.0,
        high: 6.0,
    };
    let mut horizon = panorama::draw(&backdrop, eye, large);
    bearings(&mut horizon, large, writer);
    let (wide, tall) = (horizon.width() / 2, horizon.height());
    let mut to = RgbImage::from_pixel(whole.width(), whole.height() + 2 * (tall + 12), Rgb(PAPER));
    imageops::replace(&mut to, &whole, 0, 0);
    for n in 0..2 {
        let half = imageops::crop_imm(&horizon, n * wide, 0, wide, tall).to_image();
        imageops::replace(
            &mut to,
            &half,
            0,
            i64::from(whole.height() + 12 + n * (tall + 12)),
        );
    }
    Some(to)
}

/// Marks the bearings along the top of a strip.
pub(crate) fn bearings(to: &mut RgbImage, strip: Strip, writer: &Writer) {
    for n in 0..24 {
        let bearing = n as f32 * 15.0;
        let x = strip.x(bearing);
        if n % 3 == 0 {
            let text = format!("{bearing:.0} {}", crate::side(bearing));
            writer.label(to, (x, 18.0), 22.0, INK, &text);
        } else {
            line(to, (x, 0.0), (x, 12.0), 1.0, INK);
        }
    }
}

fn fill(to: &mut RgbImage, [a, b, c]: [(f32, f32); 3], ink: [u8; 3], share: f32) {
    let v = |p: (f32, f32)| Vec2::new(p.0, p.1);
    let (a, b, c) = (v(a), v(b), v(c));
    let area = (b - a).perp_dot(c - a);
    if area.abs() < 1e-6 {
        return;
    }
    let (low, high) = (a.min(b).min(c).floor(), a.max(b).max(c).ceil());
    for y in low.y as i32..=high.y as i32 {
        for x in low.x as i32..=high.x as i32 {
            let p = Vec2::new(x as f32 + 0.5, y as f32 + 0.5) - a;
            let (s, t) = (p.perp_dot(c - a) / area, (b - a).perp_dot(p) / area);
            if s >= 0.0 && t >= 0.0 && s + t <= 1.0 {
                blend(to, (x, y), ink, share);
            }
        }
    }
}
