//! What a clip keys on a mesh as the effect models read it: a captive's
//! two heads by its clips (`Lit::key`), and a `Single` emitter's particle
//! by its birthrate. The keyed meshes' drawing is checked with the rendering
//! hub's (`fx_looks::probes`).

use asset_odyssey::model::ModelIr;
use bevy::prelude::*;

use super::{EffectMaterial, Lit, ModelFx};
use crate::probe_kit::{Checks, check};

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
            // Only the clips' keys are read: no material is drawn.
            material: EffectMaterial::new(Handle::<Image>::default().untyped()),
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
        ("captive_heads", captive_heads()),
        ("single_emitter_birthrate", single_emitter_birthrate()),
    ]
}
