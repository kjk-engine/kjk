//! Particles that the graphics card moves and lights, as plain data.
//!
//! A system that wants mist, spray or steam in an area puts its emitters in
//! [`Emitters`] under its own name. The rendering hub draws them
//! (`game_render::gpu_particles`): each emitter is one mesh of quads, which
//! the vertex shader places from each quad's number and the clock, so the
//! processor writes nothing per frame. Nothing is drawn where no system put
//! an emitter, and a system's emitters go away when it sets an empty list.
//!
//! Positions and ways are in Bevy space (Y up), in metres and seconds.

use std::collections::BTreeMap;

use bevy::prelude::*;

/// How an emitter's particles are drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Large soft puffs that grow and fade, lit by the air's light.
    Mist,
    /// Small drops, stretched along the way they fly.
    Spray,
    /// Billows of white water: dense, bright and opaque, with a crisp,
    /// broken edge that eats into them as they age. They are thrown up
    /// where a fall lands and fall back into the water.
    Churn,
}

/// One emitter. Its particles are born at random places along the segment
/// from `from` to `to`, within `radius` of it, with `velocity` plus a random
/// part of up to `spread` along each axis. They then fly under `gravity`,
/// slowed by `drag`, and are carried by the area's wind as much as `wind`
/// says. Each lives `life_s` seconds and is born again somewhere else.
#[derive(Clone, Debug, PartialEq)]
pub struct Emitter {
    pub kind: Kind,
    pub from: Vec3,
    pub to: Vec3,
    pub radius: f32,
    /// How many particles live at once.
    pub count: u32,
    pub life_s: f32,
    pub velocity: Vec3,
    pub spread: Vec3,
    /// Metres per second squared, downward.
    pub gravity: f32,
    /// How fast a particle loses its speed, per second.
    pub drag: f32,
    /// From 0 (the wind does not carry it) to 1 (it moves with the air).
    pub wind: f32,
    /// The particle's width when it is born and when it dies (metres).
    pub size_m: [f32; 2],
    /// How opaque a particle is at its strongest, from 0 to 1.
    pub opacity: f32,
    /// The share of its life over which it fades in, and the share at
    /// which it starts to fade out.
    pub fade: [f32; 2],
    /// The colour a particle has under white light (linear).
    pub colour: Vec3,
    /// How much of the light behind it a particle sends on toward the eye
    /// (forward scattering), from 0 to 1.
    pub forward: f32,
    /// The share of `colour` a particle shows whatever light reaches it,
    /// as KOTOR's own particles are drawn unlit at their texture's colour.
    /// The light of the area and its air adds to it.
    pub own_light: f32,
    /// For spray, how long a drop's streak lasts (seconds): its length is
    /// its speed times this. 0 takes the default, 0.025 s. For white water,
    /// how soft its edge is, from 0 (crisp) to 1 (soft).
    pub streak_s: f32,
}

impl Default for Emitter {
    fn default() -> Emitter {
        Emitter {
            kind: Kind::Mist,
            from: Vec3::ZERO,
            to: Vec3::ZERO,
            radius: 1.0,
            count: 64,
            life_s: 6.0,
            velocity: Vec3::new(0.0, 0.5, 0.0),
            spread: Vec3::splat(0.3),
            gravity: 0.0,
            drag: 0.5,
            wind: 1.0,
            size_m: [1.0, 3.0],
            opacity: 0.2,
            fade: [0.2, 0.6],
            colour: Vec3::splat(0.8),
            forward: 0.5,
            own_light: 0.0,
            streak_s: 0.0,
        }
    }
}

/// Every system's emitters in the area drawn now, by the system's name.
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub struct Emitters {
    by_owner: BTreeMap<&'static str, Vec<Emitter>>,
}

impl Emitters {
    /// Puts `emitters` in place of `owner`'s. An empty list takes them away.
    /// Setting the same list again changes nothing.
    pub fn set(&mut self, owner: &'static str, emitters: Vec<Emitter>) {
        if emitters.is_empty() {
            self.by_owner.remove(owner);
        } else if self.by_owner.get(owner) != Some(&emitters) {
            self.by_owner.insert(owner, emitters);
        }
    }

    /// Every emitter, by owner in the order of their names.
    pub fn all(&self) -> impl Iterator<Item = &Emitter> {
        self.by_owner.values().flatten()
    }

    pub fn is_empty(&self) -> bool {
        self.by_owner.is_empty()
    }
}
