//! Models made of simple shapes.
//!
//! A mod's `.kjkmdl.toml` can describe a whole model with `[[shapes]]`:
//! cylinders, boxes and balls, each with a texture. Such a model needs no
//! `.glb` and no modelling program, so a person or an AI can write it as
//! text. [`document`] turns the shapes into the same kind of document that a
//! `.glb` file holds, so both kinds of model are converted by the same code.
//!
//! Places are in metres on the game's own axes. X points right, Y points
//! forward and Z points up.

use std::f64::consts::{PI, TAU};

use collision::libm::{cos, sin};
use fmt_odyssey::DetFloat;
use glam::{DQuat, DVec3};

use crate::coord::{kotor_to_gltf_uv, kotor_to_gltf_vec3, narrow, rotation_from_z, wide};
use crate::glb::{
    GlbBuilder, GlbDocument, GltfMaterial, GltfMesh, GltfNode, GltfPrimitive, TARGET_ARRAY_BUFFER,
};

/// The most shapes one model may have.
pub const MAX_SHAPES: usize = 512;
/// How many flat sides a round shape may have.
pub const SIDES: std::ops::RangeInclusive<u32> = 3..=64;
/// How many flat sides a round shape has when the file does not say.
pub const USUAL_SIDES: u32 = 16;

/// One shape of a model (`[[shapes]]`).
#[derive(Debug, Clone)]
pub struct ShapeMeta {
    /// The name of the shape's node in the model.
    pub name: String,
    pub form: Form,
    pub texture: String,
    /// How many times the texture repeats across the shape and along it.
    pub repeat: [f32; 2],
}

/// The form of a shape, with its sizes in metres.
#[derive(Debug, Clone, Copy)]
pub enum Form {
    /// A round bar from one place to another. With two different radii it is
    /// a cone, or a cone without its tip.
    Cylinder {
        from: [f32; 3],
        to: [f32; 3],
        radius: f32,
        end_radius: f32,
        sides: u32,
    },
    /// A box around `center`, turned by `turn` degrees around X, then Y,
    /// then Z.
    Box {
        center: [f32; 3],
        size: [f32; 3],
        turn: [f32; 3],
    },
    Ball {
        center: [f32; 3],
        radius: f32,
        sides: u32,
    },
}

/// The model that `shapes` describe. Each shape is a mesh of its own under one
/// root, and its material has the name of its texture.
pub fn document(model: &str, shapes: &[ShapeMeta]) -> GlbDocument {
    let mut out = GlbBuilder::new("kjk shapes");
    out.root.scenes[0].nodes.push(0);
    out.root.nodes.push(GltfNode {
        name: Some(model.to_string()),
        children: (1..=shapes.len()).collect(),
        ..GltfNode::default()
    });
    for shape in shapes {
        let surface = Surface::of(&shape.form, shape.repeat);
        let mesh = out.root.meshes.len();
        let array = Some(TARGET_ARRAY_BUFFER);
        let attributes = [
            ("POSITION", out.push_vec3(&surface.positions, array, true)),
            ("NORMAL", out.push_vec3(&surface.normals, array, false)),
            ("TEXCOORD_0", out.push_vec2(&surface.uvs, array)),
        ];
        let indices = Some(out.push_indices_u16(&surface.indices));
        out.root.meshes.push(GltfMesh {
            name: Some(shape.name.clone()),
            primitives: vec![GltfPrimitive {
                attributes: attributes.map(|(name, at)| (name.to_string(), at)).into(),
                indices,
                material: Some(mesh),
                mode: None,
            }],
            replaces: false,
        });
        out.root.materials.push(GltfMaterial {
            name: Some(shape.texture.clone()),
            pbr_metallic_roughness: None,
            double_sided: None,
        });
        out.root.nodes.push(GltfNode {
            name: Some(shape.name.clone()),
            mesh: Some(mesh),
            ..GltfNode::default()
        });
    }
    out.finish()
}

/// The triangles of one shape, on glTF's axes.
struct Surface {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    indices: Vec<u16>,
    repeat: [f32; 2],
}

impl Surface {
    fn of(form: &Form, repeat: [f32; 2]) -> Surface {
        let mut out = Surface {
            positions: Vec::new(),
            normals: Vec::new(),
            uvs: Vec::new(),
            indices: Vec::new(),
            repeat,
        };
        match *form {
            Form::Cylinder {
                from,
                to,
                radius,
                end_radius,
                sides,
            } => out.cylinder(
                wide(from),
                wide(to),
                [radius, end_radius].map(f64::from),
                sides,
            ),
            Form::Box { center, size, turn } => out.cuboid(wide(center), wide(size) * 0.5, turn),
            Form::Ball {
                center,
                radius,
                sides,
            } => out.ball(wide(center), f64::from(radius), sides),
        }
        out
    }

    /// Adds a vertex and returns its number. `u` and `v` go from 0 to 1 over
    /// the shape, with `v` = 0 at the bottom of the picture.
    fn vertex(&mut self, place: DVec3, normal: DVec3, u: f64, v: f64) -> u16 {
        let at = self.positions.len() as u16;
        let [across, along] = self.repeat;
        self.positions.push(kotor_to_gltf_vec3(narrow(place)));
        self.normals
            .push(kotor_to_gltf_vec3(narrow(normal.normalize_or(DVec3::Z))));
        self.uvs
            .push(kotor_to_gltf_uv([u as f32 * across, v as f32 * along]));
        at
    }

    /// Adds the four-sided piece with the corners `[a, b, c, d]`, which go
    /// around it against the clock for someone who looks at it. `a` and `b`
    /// are its lower edge. An edge at the tip of a cone or at the end of a
    /// ball has no length, so only one triangle is left.
    fn piece(&mut self, [a, b, c, d]: [u16; 4], has_low: bool, has_high: bool) {
        if has_low {
            self.indices.extend([a, b, c]);
        }
        if has_high {
            self.indices.extend([a, c, d]);
        }
    }

    fn cylinder(&mut self, from: DVec3, to: DVec3, [low, high]: [f64; 2], sides: u32) {
        let long = (to - from).length();
        let up = (to - from) / long;
        let [w, x, y, z] = rotation_from_z(narrow(up)).map(f64::from);
        let turn = DQuat::from_xyzw(x, y, z, w);
        let ring: Vec<DVec3> = (0..sides).map(|side| turn * around(side, sides)).collect();
        let out = |side: u32| ring[(side % sides) as usize];
        let rows: Vec<[u16; 2]> = (0..=sides)
            .map(|side| {
                let (way, u) = (out(side), part(side, sides));
                // The side of a cone does not face straight outwards.
                let normal = way * long + up * (low - high);
                [
                    self.vertex(from + way * low, normal, u, 0.0),
                    self.vertex(to + way * high, normal, u, 1.0),
                ]
            })
            .collect();
        for pair in rows.windows(2) {
            let ([a, d], [b, c]) = (pair[0], pair[1]);
            self.piece([a, b, c, d], low > 0.0, high > 0.0);
        }
        for (middle, radius, face, turned) in [(from, low, -up, true), (to, high, up, false)] {
            if radius <= 0.0 {
                continue;
            }
            let hub = self.vertex(middle, face, 0.5, 0.5);
            let rim: Vec<u16> = (0..=sides)
                .map(|side| {
                    let flat = around(side % sides, sides) * 0.5;
                    self.vertex(
                        middle + out(side) * radius,
                        face,
                        flat.x + 0.5,
                        flat.y + 0.5,
                    )
                })
                .collect();
            for pair in rim.windows(2) {
                let [a, b] = if turned {
                    [pair[1], pair[0]]
                } else {
                    [pair[0], pair[1]]
                };
                self.indices.extend([hub, a, b]);
            }
        }
    }

    fn cuboid(&mut self, center: DVec3, half: DVec3, turn: [f32; 3]) {
        let [x, y, z] = turn.map(f64::from);
        let turn = turned(DVec3::Z, z) * turned(DVec3::Y, y) * turned(DVec3::X, x);
        for (face, right) in [
            (DVec3::X, DVec3::Y),
            (DVec3::NEG_X, DVec3::NEG_Y),
            (DVec3::Y, DVec3::NEG_X),
            (DVec3::NEG_Y, DVec3::X),
            (DVec3::Z, DVec3::X),
            (DVec3::NEG_Z, DVec3::NEG_X),
        ] {
            let up = face.cross(right);
            let corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(u, v)| {
                let place = (face + right * u + up * v) * half;
                self.vertex(
                    center + turn * place,
                    turn * face,
                    u * 0.5 + 0.5,
                    v * 0.5 + 0.5,
                )
            });
            self.piece(corners, true, true);
        }
    }

    fn ball(&mut self, center: DVec3, radius: f64, sides: u32) {
        let rows = sides.div_ceil(2);
        let rows: Vec<Vec<u16>> = (0..=rows)
            .map(|row| {
                let v = part(row, rows);
                let (flat, high) = (sin(PI * v), -cos(PI * v));
                (0..=sides)
                    .map(|side| {
                        let way = around(side % sides, sides) * flat + DVec3::Z * high;
                        self.vertex(center + way * radius, way, part(side, sides), v)
                    })
                    .collect()
            })
            .collect();
        let last = rows.len() - 2;
        for (at, pair) in rows.windows(2).enumerate() {
            for side in 0..sides as usize {
                let [a, b] = [pair[0][side], pair[0][side + 1]];
                let [d, c] = [pair[1][side], pair[1][side + 1]];
                self.piece([a, b, c, d], at > 0, at < last);
            }
        }
    }
}

/// `at` as a part of `all`.
fn part(at: u32, all: u32) -> f64 {
    f64::from(at) / f64::from(all)
}

/// The place `side` of `sides` places around a circle of radius 1 on the
/// ground.
fn around(side: u32, sides: u32) -> DVec3 {
    let angle = TAU * part(side, sides);
    DVec3::new(cos(angle), sin(angle), 0.0)
}

/// The turn by `degrees` around `axis`.
fn turned(axis: DVec3, degrees: f64) -> DQuat {
    let half = degrees * PI / 360.0;
    let along = axis * sin(half);
    DQuat::from_xyzw(along.x, along.y, along.z, cos(half))
}

/// Checks the sizes of a shape. The error says which value is wrong.
pub fn check(form: &Form) -> Result<(), String> {
    let above_zero = |key: &str, value: f32| {
        if value > 0.0 {
            Ok(())
        } else {
            Err(format!("{key} is {value}. It must be more than 0"))
        }
    };
    let known_sides = |sides: u32| {
        if SIDES.contains(&sides) {
            Ok(())
        } else {
            Err(format!(
                "sides is {sides}. It must be between {} and {}",
                SIDES.start(),
                SIDES.end()
            ))
        }
    };
    match *form {
        Form::Cylinder {
            from,
            to,
            radius,
            end_radius,
            sides,
        } => {
            if (wide(to) - wide(from)).length() < 1e-4 {
                return Err("from and to are the same place, so the cylinder has no length".into());
            }
            if radius < 0.0 || end_radius < 0.0 {
                return Err("a radius must not be less than 0".into());
            }
            above_zero("radius", radius.fmax(end_radius))?;
            known_sides(sides)
        }
        Form::Box { size, .. } => size
            .iter()
            .try_for_each(|&side| above_zero("a number in size", side)),
        Form::Ball { radius, sides, .. } => {
            above_zero("radius", radius)?;
            known_sides(sides)
        }
    }
}
