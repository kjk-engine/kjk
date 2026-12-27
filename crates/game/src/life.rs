//! A living area's clips on the bodies that play them (`crates/living`,
//! `crates/life_clips`). A clip is put onto a body when the body first
//! plays it, on the task pool: an area has dozens of clips and bodies, and
//! most bodies play a few of them.

use std::collections::{HashMap, HashSet};
use std::f32::consts::PI;
use std::sync::{Arc, Mutex};

use asset_odyssey::anim::{AnimationIr, NodeTrack};
use asset_odyssey::model::ModelIr;
use bevy::prelude::{Entity, Quat, Transform, Vec3};
use bevy::tasks::AsyncComputeTaskPool;
use life_clips::check::{Skin, fitted, measured_in};
use life_clips::clip::Side;
use life_clips::{Body, Clip, solve};
use living::Living;
use living::book::Hold;

use crate::level_data::LevelData;
use crate::life_view::InHand;

/// What the name of such a clip begins with, once it is on a body.
pub const NAMED: &str = "life ";

/// Whether `clip`, which is laid over a body's pose, moves its legs too. A
/// clip that somebody plays over a walk has the upper body only.
pub(crate) fn moves_legs(clip: &AnimationIr) -> bool {
    let thigh = |track: &NodeTrack| track.node.eq_ignore_ascii_case("lthigh_g");
    !clip.name.starts_with(NAMED) || clip.tracks.iter().any(thigh)
}

/// A body as the clips are put onto it; none for one without a person's
/// joints.
type Measured = Option<Arc<(Body, Skin)>>;

/// What each of the people of `module` does in `snapshot`, by name.
pub fn doings(data: &LevelData, module: &str, snapshot: &sim::Snapshot) -> Vec<(String, String)> {
    data.living_in(module).map_or(Vec::new(), |living| {
        living::state::doings(&snapshot.authority_kv, living)
    })
}

/// A clip on one body; `None` from when it is asked for until it is there.
type Solved = Option<Arc<AnimationIr>>;

/// The clips of one area's people.
pub(crate) struct Lives {
    pub living: Arc<Living>,
    /// By body model, whose address stands for it, and clip number.
    solved: Mutex<HashMap<(usize, u16), Solved>>,
    bodies: Mutex<HashMap<usize, Measured>>,
    /// The bodies that were asked for before they were measured.
    asked: Mutex<HashSet<usize>>,
}

fn key(ir: &'static ModelIr) -> usize {
    std::ptr::from_ref(ir).addr()
}

impl Lives {
    pub fn new(living: Arc<Living>) -> Arc<Lives> {
        Arc::new(Lives {
            living,
            solved: Mutex::default(),
            bodies: Mutex::default(),
            asked: Mutex::default(),
        })
    }

    /// Clip `animation` on the body model `ir`, once it is worked out; the
    /// first call has it begun.
    pub fn clip(
        self: &Arc<Self>,
        ir: &'static ModelIr,
        animation: u16,
    ) -> Option<Arc<AnimationIr>> {
        let key = (key(ir), animation);
        {
            let mut solved = self.solved.lock().expect("no solver panics");
            if let Some(clip) = solved.get(&key) {
                return clip.clone();
            }
            solved.insert(key, None);
        }
        let lives = Arc::clone(self);
        AsyncComputeTaskPool::get()
            .spawn(async move {
                match lives.solve(ir, animation) {
                    Ok(clip) => {
                        let mut solved = lives.solved.lock().expect("no solver panics");
                        solved.insert(key, clip.map(Arc::new));
                    }
                    Err(why) => bevy::log::warn!("{}: {why}", ir.name),
                }
            })
            .detach();
        None
    }

    fn solve(&self, ir: &'static ModelIr, animation: u16) -> Result<Option<AnimationIr>, String> {
        let Some(body) = self.measured(ir) else {
            return Ok(None);
        };
        let book = &self.living.book;
        let entries = book.entries();
        let Some(at) = (entries.iter()).position(|entry| entry.animation == animation) else {
            return Err(format!("no clip {animation}"));
        };
        let read = |at: usize| {
            let json = String::from_utf8(book.data(at)?).map_err(|why| why.to_string())?;
            Clip::read(&json)
        };
        let clip = read(at)?;
        let family = (measured_in(&clip.name))
            .and_then(|name| entries.iter().position(|entry| entry.name == name))
            .map(read)
            .transpose()?;
        let (body, skin) = &*body;
        let body = fitted(family.as_ref().unwrap_or(&clip), body, skin);
        let mut on_body = solve::animation(&clip, &body, &solve::poses(&clip, &body));
        on_body.name = format!("{NAMED}{}", clip.name);
        on_body.events = self.heard(&clip.events);
        Ok(Some(on_body))
    }

    /// The thing that `hold` has in a hand of the body model `ir`, whose
    /// nodes are drawn as `nodes`. A thing is turned with its hand: its X
    /// along the fingers, its Y out of the palm, its Z toward the thumb.
    pub fn in_hand(
        self: &Arc<Self>,
        ir: &'static ModelIr,
        hold: &Hold,
        nodes: &[Entity],
    ) -> Option<InHand> {
        let thing = self.living.area.things.get(&hold.thing)?;
        let body = self.known(ir)?;
        let side = match hold.side {
            'L' => Side::L,
            _ => Side::R,
        };
        let limbs = body.0.limbs(side);
        let turn = body.0.nodes[limbs.hand].turn.inverse() * limbs.hand_rest;
        let [along, out, up] = thing.at;
        let at = turn * Vec3::new(along, out, up * side.sign());
        // The left hand is the right one in a mirror: its thumb is on the
        // other side, and what it holds is turned round so that it is not
        // upside down.
        let turn = match side {
            Side::L => turn * Quat::from_rotation_y(PI),
            Side::R => turn,
        };
        Some(InHand {
            thing: hold.thing.clone(),
            hand: *nodes.get(limbs.hand)?,
            at: Transform::from_translation(at * body.0.arm_ratio()).with_rotation(turn),
        })
    }

    /// `events` as the views hear them (`clip_events::Heard::of`): a step by
    /// the name the game's clips have for one, the others by which of the
    /// area's sounds they have. One without a sound is left out.
    fn heard(&self, events: &[(f32, String)]) -> Vec<(f32, String)> {
        let sounds = &self.living.area.sounds;
        (events.iter())
            .filter_map(|(at, event)| {
                let name = match event.as_str() {
                    "step" => "snd_footstep".to_string(),
                    event => format!("{NAMED}{}", sounds.keys().position(|name| name == event)?),
                };
                Some((*at, name))
            })
            .collect()
    }

    /// The body as it is measured, once that is done; the first call has it
    /// begun.
    fn known(self: &Arc<Self>, ir: &'static ModelIr) -> Measured {
        let key = key(ir);
        if let Some(body) = self.bodies.lock().expect("no solver panics").get(&key) {
            return body.clone();
        }
        if (self.asked.lock().expect("no solver panics")).insert(key) {
            let lives = Arc::clone(self);
            AsyncComputeTaskPool::get()
                .spawn(async move {
                    lives.measured(ir);
                })
                .detach();
        }
        None
    }

    fn measured(&self, ir: &'static ModelIr) -> Measured {
        let key = key(ir);
        if let Some(body) = self.bodies.lock().expect("no solver panics").get(&key) {
            return body.clone();
        }
        let body = Body::new(ir).map(|body| Arc::new((body, Skin::new(ir))));
        let mut bodies = self.bodies.lock().expect("no solver panics");
        bodies.entry(key).or_insert(body).clone()
    }

    /// `animation`, and the clips of its family, which most often come
    /// after it.
    pub fn with_next(&self, animation: u16) -> impl Iterator<Item = u16> + '_ {
        let book = &self.living.book;
        let name = book.played_by(animation).map_or("", |entry| &entry.name);
        let family = (["_start", "_loop"].iter()).find_map(|part| name.strip_suffix(part));
        let family = family.map(|family| book.family(family));
        (std::iter::once(animation)).chain(
            (family.into_iter())
                .flat_map(|family| [family.goes_on, family.end].into_iter().flatten())
                .map(|entry| entry.animation),
        )
    }
}

/// `clip`, a body's, for the head model `head` that hangs on it. A clip
/// turns the neck, head and jaw from how they are at rest, and the nodes of
/// a head of its own have turns there.
pub(crate) fn for_head(clip: &AnimationIr, head: &ModelIr) -> AnimationIr {
    let turned = |track: &NodeTrack| {
        let node = (head.nodes.iter()).find(|node| node.name.eq_ignore_ascii_case(&track.node))?;
        let rest = glam::Quat::from_array(node.rotation);
        let turn = |turn: [f32; 4]| (glam::Quat::from_array(turn) * rest).normalize().to_array();
        Some(NodeTrack {
            node: track.node.clone(),
            positions: Vec::new(),
            orientations: (track.orientations.iter())
                .map(|&(at, by)| (at, turn(by)))
                .collect(),
        })
    };
    let own = |track: &&NodeTrack| {
        (["neck_g", "head_g", "f_jaw_g"].iter()).any(|node| track.node.eq_ignore_ascii_case(node))
    };
    AnimationIr {
        tracks: (clip.tracks.iter().filter(own))
            .filter_map(turned)
            .collect(),
        root: None,
        ..clip.clone()
    }
}
