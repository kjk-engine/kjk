//! What a door's clip keys on its meshes, as the doors play it
//! (`lifecycle_view::doors`): a mesh its clip fades (a force field opening,
//! Onderon's palace `DOR_OND05`) gets a material of its own, drawn blended
//! while its alpha is below 1 (`own_materials`, `Lit::surface`), whose
//! alpha follows the clip's keys as it plays (`Lit::key`, `Lit::show`) and
//! goes back to the mesh's own for a door that has not moved
//! (`Lit::reset`). Back at alpha 1, the mesh is drawn opaque again. A
//! mesh blended by its own alpha of 0 (a Star Forge captive's drained
//! body) is drawn opaque once its clip keys it to 1.

use asset_odyssey::model::{IDENTITY, MeshIr, ModelIr, NodeIr};
use bevy::ecs::system::RunSystemOnce;
use bevy::prelude::*;

use super::{Lit, ModelFx, Surface, own_materials};
use crate::lights::{AreaLight, Lighting};
use crate::material::{self, OdysseyMaterial};
use crate::probe_kit::{Checks, check};

/// The door's clip, its faded node and the clip's length (s).
const CLIP: &str = "opening1";
const FIELD: &str = "field";
const LENGTH: f32 = 2.0;

/// A door model of one node, `FIELD`, whose mesh is opaque at rest.
fn field_model() -> ModelIr {
    ModelIr {
        name: "probe_door".into(),
        supermodel: None,
        nodes: vec![NodeIr {
            name: FIELD.into(),
            parent: None,
            translation: [0.0; 3],
            rotation: [0.0, 0.0, 0.0, 1.0],
            world: IDENTITY,
            animated: true,
        }],
        meshes: vec![MeshIr {
            node: 0,
            positions: Vec::new(),
            normals: Vec::new(),
            uv1: Vec::new(),
            uv2: Vec::new(),
            indices: Vec::new(),
            texture: None,
            lightmap: None,
            transparency_hint: 0,
            skinned: false,
            shadow: false,
            self_illum: [0.0; 3],
            alpha: 1.0,
            ambient: [1.0; 3],
            diffuse: [1.0; 3],
            uv_scroll: None,
            skin: None,
            dangly: None,
            referenced: false,
        }],
        lights: Vec::new(),
        emitters: Vec::new(),
        animations: Vec::new(),
        animation_scale: 1.0,
        affected_by_fog: false,
        refusals: Vec::new(),
        folded: Vec::new(),
    }
}

/// An opaque material, as a door's mesh is spawned with.
fn opaque() -> OdysseyMaterial {
    made(crate::surface::Surface::Opaque, 1.0)
}

/// A mesh's material of `surface`, its own alpha `alpha`.
fn made(surface: crate::surface::Surface, alpha: f32) -> OdysseyMaterial {
    let lighting = Lighting {
        self_illum: [0.0; 3],
        ambient: [1.0; 3],
        diffuse: [1.0; 3],
        alpha,
        is_static: false,
        is_room: false,
        room_flat: false,
        fogged: false,
    };
    OdysseyMaterial::new(
        Vec4::ONE,
        None,
        None,
        None,
        surface,
        &lighting,
        &AreaLight::ambient([1.0; 3]),
    )
}

/// What the field's drawn material shows: its alpha at the clip's start,
/// middle and end, its alpha once reset, whether it is drawn blended at
/// the clip's middle, and whether it is drawn opaque once reset.
type Shown = ([f32; 3], f32, bool, bool);

/// The door's field faded by its clip (alpha 1 to 0 over `LENGTH`): the
/// drawn alpha follows the keys, a reset door shows its mesh's own, the
/// half-faded mesh is drawn blended, and the reset mesh is drawn opaque.
fn door_clip_alpha() -> Result<String, String> {
    let ir = field_model();
    let mut fx = ModelFx::default();
    let keys = Surface {
        alpha: vec![(0.0, 1.0), (LENGTH, 0.0)],
        ..Surface::default()
    };
    fx.surfaces.insert(CLIP.into(), [(0, keys)].into());
    let mut app = crate::probe_kit::scene_app();
    let world = app.world_mut();
    let drawn = world
        .resource_mut::<Assets<OdysseyMaterial>>()
        .add(opaque());
    let node = world.spawn_empty().id();
    world.spawn((MeshMaterial3d(drawn), ChildOf(node)));
    let shown = world
        .run_system_once(
            move |children: Query<&Children>,
                  mut meshes: Query<&mut MeshMaterial3d<OdysseyMaterial>>,
                  mut materials: ResMut<Assets<OdysseyMaterial>>|
                  -> Option<Shown> {
                let mut lit = own_materials(
                    (&fx, &ir, &[node]),
                    &[],
                    &children,
                    (&mut meshes, &mut materials, None),
                )?;
                let [field] = &mut lit[..] else {
                    return None;
                };
                // Written to the material itself, to be read back.
                let alpha = |lit: &Lit, materials: &mut Assets<OdysseyMaterial>| {
                    lit.show(materials, None);
                    materials.get(&lit.material).map(|m| m.params.tint.w)
                };
                let surface = |lit: &Lit, materials: &Assets<OdysseyMaterial>| {
                    materials.get(&lit.material).map(|m| m.surface)
                };
                let mut keyed = [0.0; 3];
                let mut blended = false;
                for (at, shown) in [0.0, LENGTH / 2.0, LENGTH].into_iter().zip(&mut keyed) {
                    field.key(&fx, CLIP, at);
                    *shown = alpha(field, &mut materials)?;
                    if at == LENGTH / 2.0 {
                        blended =
                            surface(field, &materials) == Some(crate::surface::Surface::Blend);
                    }
                }
                field.reset(&ir);
                let reset = alpha(field, &mut materials)?;
                let opaque = surface(field, &materials) == Some(crate::surface::Surface::Opaque);
                Some((keyed, reset, blended, opaque))
            },
        )
        .map_err(|error| error.to_string())?;
    let Some((keyed, reset, blended, opaque)) = shown else {
        return Err("the field's mesh got no material of its own".into());
    };
    let near = |a: f32, b: f32| (a - b).abs() < 1e-4;
    check(
        near(keyed[0], 1.0)
            && near(keyed[1], 0.5)
            && near(keyed[2], 0.0)
            && near(reset, 1.0)
            && blended
            && opaque,
        format!("alpha over the clip {keyed:?}, reset {reset}, blended {blended}, opaque {opaque}"),
    )
}

/// A captive's drained body (`plc_endcorps`'s `torso2`, issue 408): its
/// mesh's own alpha is 0, so it is made blended, and its clip keys the
/// alpha from 0 to 1 over `LENGTH`. Its surface at the clip's start, its
/// end, and once reset to its mesh's own alpha: blended, opaque, blended.
fn captive_clip_alpha() -> Result<String, String> {
    let mut ir = field_model();
    ir.meshes[0].alpha = 0.0;
    let mut fx = ModelFx::default();
    let keys = Surface {
        alpha: vec![(0.0, 0.0), (LENGTH, 1.0)],
        ..Surface::default()
    };
    fx.surfaces.insert(CLIP.into(), [(0, keys)].into());
    let mut app = crate::probe_kit::scene_app();
    let world = app.world_mut();
    let blended = made(crate::surface::Surface::Blend, 0.0).whole_as(&opaque());
    let drawn = world.resource_mut::<Assets<OdysseyMaterial>>().add(blended);
    let node = world.spawn_empty().id();
    world.spawn((MeshMaterial3d(drawn), ChildOf(node)));
    let shown = world
        .run_system_once(
            move |children: Query<&Children>,
                  mut meshes: Query<&mut MeshMaterial3d<OdysseyMaterial>>,
                  mut materials: ResMut<Assets<OdysseyMaterial>>|
                  -> Option<[crate::surface::Surface; 3]> {
                let mut lit = own_materials(
                    (&fx, &ir, &[node]),
                    &[],
                    &children,
                    (&mut meshes, &mut materials, None),
                )?;
                let [body] = &mut lit[..] else {
                    return None;
                };
                let mut surface = |lit: &Lit| {
                    lit.show(&mut materials, None);
                    materials.get(&lit.material).map(|m| m.surface)
                };
                body.key(&fx, CLIP, 0.0);
                let start = surface(body)?;
                body.key(&fx, CLIP, LENGTH);
                let end = surface(body)?;
                body.reset(&ir);
                Some([start, end, surface(body)?])
            },
        )
        .map_err(|error| error.to_string())?;
    let Some(shown) = shown else {
        return Err("the body's mesh got no material of its own".into());
    };
    use crate::surface::Surface::{Blend, Opaque};
    check(
        shown == [Blend, Opaque, Blend],
        format!("start, end and reset {shown:?}"),
    )
}

/// Both heads of K1's Star Forge captive are named head03. Its off and
/// open clips show opposite heads, each attached to its own torso (#814).
fn captive_heads() -> Result<String, String> {
    use vfs::resolver::{Resolver, TextureQuality};
    let discovery = crate::discover();
    let game = vfs::Game::Kotor1;
    let Some(install) = discovery.get(game) else {
        return Ok(crate::probe_kit::not_installed(game));
    };
    let files = vfs::DirIndex::of_install(install).map_err(|e| e.to_string())?;
    let resolver = Resolver::base(game, &files, TextureQuality::High).map_err(|e| e.to_string())?;
    let model = crate::viewer::parsed(&resolver, "plc_endcorps")?.ok_or("missing captive model")?;
    let ir = ModelIr::from_model(&model);
    let fx = ModelFx::read(&model);
    let mut heads = Vec::new();
    for torso in ["torso2", "torso01"] {
        let parent = ir.node_index(torso).ok_or("missing torso")?;
        let node = ir
            .nodes
            .iter()
            .position(|n| n.parent == Some(parent) && n.name.eq_ignore_ascii_case("head03"))
            .ok_or("missing captive head")?;
        let mut head = Lit {
            node,
            material: Handle::default(),
            alpha: 0.0,
            illum: [0.0; 3],
            looks: None,
        };
        heads.push(["default", "on2off", "off", "open"].map(|clip| {
            head.key(&fx, clip, f32::MAX);
            head.alpha
        }));
    }
    check(
        heads == [[0., 1., 1., 0.], [0., 0., 0., 1.]],
        format!("head alpha by clip: {heads:?}"),
    )
}

/// A `Single` emitter clears its immortal particle when `BIRTHRATE` truncates
/// to 0, spawns only when `births` and `BIRTHRATE` are non-zero, and respawns
/// when `BIRTHRATE` rises back to 1 (`plc_holoart1` / `plc_holoart2`).
fn single_emitter_birthrate() -> Result<String, String> {
    use super::{Blend, Emitter, Facing, Particles, Update, Values, emit};
    use std::collections::BTreeMap;

    let make = |looping: bool| -> (Emitter, Values) {
        let mut rest = BTreeMap::new();
        rest.insert(emit::BIRTHRATE, vec![0.0]);
        rest.insert(emit::LIFE_EXP, vec![-1.0]);
        let mut on = BTreeMap::new();
        on.insert(emit::BIRTHRATE, vec![(0.0, vec![1.0])]);
        let mut off = BTreeMap::new();
        off.insert(emit::BIRTHRATE, vec![(0.0, vec![0.0])]);
        let mut clips = BTreeMap::new();
        clips.insert("on".into(), on);
        clips.insert("off".into(), off);
        let emitter = Emitter {
            node: "holo".into(),
            update: Update::Single,
            facing: Facing::AlignedWorldZ,
            blend: Blend::Lighten,
            texture: String::new(),
            chunk: None,
            grid: [1, 1],
            looping,
            world: false,
            inherit_velocity: false,
            wind: false,
            bounce: false,
            random_frame: false,
            p2p: None,
            distort: false,
            rest,
            clips,
        };
        let values = Values::of(&emitter);
        (emitter, values)
    };

    let mut counts = Vec::new();
    for looping in [true, false] {
        let (emitter, mut values) = make(looping);
        let mut particles = Particles::new(1, 4);
        // Starts off (BIRTHRATE = 0): 0 particles.
        particles.step(
            &emitter,
            &values,
            (0.016, false, true),
            (Mat4::IDENTITY, None),
            None,
        );
        counts.push(particles.live());
        // With births = false while BIRTHRATE = 1: still 0 particles.
        values.key(&emitter, "on", 0.0);
        particles.step(
            &emitter,
            &values,
            (0.016, false, false),
            (Mat4::IDENTITY, None),
            None,
        );
        counts.push(particles.live());
        // With births = true and BIRTHRATE = 1: spawns 1 immortal particle.
        particles.step(
            &emitter,
            &values,
            (0.016, false, true),
            (Mat4::IDENTITY, None),
            None,
        );
        counts.push(particles.live());
        // Switching back to off (BIRTHRATE = 0) clears the immortal particle at once.
        values.key(&emitter, "off", 0.0);
        particles.step(
            &emitter,
            &values,
            (0.016, false, true),
            (Mat4::IDENTITY, None),
            None,
        );
        counts.push(particles.live());
        // Turning back on respawns 1 particle, whether looping or not.
        values.key(&emitter, "on", 0.0);
        particles.step(
            &emitter,
            &values,
            (0.016, false, true),
            (Mat4::IDENTITY, None),
            None,
        );
        counts.push(particles.live());
    }
    check(
        counts == [0, 0, 1, 0, 1, 0, 0, 1, 0, 1],
        format!("single emitter live counts: {counts:?}"),
    )
}

pub(super) fn probes() -> Checks {
    vec![
        ("door_clip_alpha", door_clip_alpha()),
        ("captive_clip_alpha", captive_clip_alpha()),
        ("captive_heads", captive_heads()),
        ("single_emitter_birthrate", single_emitter_birthrate()),
    ]
}
