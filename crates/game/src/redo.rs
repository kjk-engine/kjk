//! Load-time work redone in the running program, without loading the area
//! again: the redo paths.
//!
//! A redo is asked by its kind (`RedoKind`), through `Redos::ask` or the
//! `Redo` message, by whatever wants it: kjk Studio's agent link and its
//! watcher of the area's remaster files today, a live number of the Rust
//! code later. `Redos` counts the redos asked and finished of each kind, so
//! a script waits for a count and not for a sleep.
//!
//! `RedoKind::Scene` spawns every entity of the loaded area again from the
//! scene already loaded (`scene::SceneContent`), as a draw does, with
//! nothing read from the install or the mods.
//!
//! A redo is finished on the first frame at which what it asked has run
//! and, when the rays are traced (`ray_structures`), the rooms' merged ray
//! tracing structures were built again after the spawn. Until then the
//! rooms cast no ray-traced shadow, so a picture would be wrong. A picture
//! asked while a redo runs waits for it (`picture`). A redo that cannot
//! run, or that waited `WAIT_LIMIT` for its structures, is finished with
//! why.

use std::collections::{BTreeMap, VecDeque};
use std::time::{Duration, Instant};

use bevy::prelude::*;

use crate::scene::SceneContent;

/// What a redo does again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum RedoKind {
    /// Every entity of the loaded area spawned again from the loaded scene.
    Scene,
}

impl RedoKind {
    /// Its name, as the agent link's `redo` takes it and `Redos::report`
    /// gives it.
    pub fn name(self) -> &'static str {
        match self {
            RedoKind::Scene => "scene",
        }
    }

    /// The kind named `name`.
    pub fn named(name: &str) -> Option<RedoKind> {
        [RedoKind::Scene]
            .into_iter()
            .find(|kind| kind.name() == name)
    }
}

/// A redo asked by a message, for code that has no `Redos` at hand.
#[derive(Message, Clone, Copy, Debug)]
pub struct Redo(pub RedoKind);

/// How long a redo waits for the rooms' ray tracing structures before it
/// is counted finished with a note.
const WAIT_LIMIT: Duration = Duration::from_secs(30);

/// How many outcomes `Redos` keeps.
const KEPT: usize = 20;

/// The frames a room list must stand still before its structures are built
/// (`ray_structures::STABLE_FRAMES`).
const STABLE_FRAMES: u32 = 30;

/// How a running redo stands.
#[derive(Clone, Copy, Debug)]
enum Stage {
    /// Asked, waiting for its spawn, which was asked when the scene count
    /// (`scene::spawns`) was this.
    Spawn { spawns: u64 },
    /// Spawned, waiting for the rooms' structures, which had been built
    /// this many times (`ray_structures::room_builds`), this many frames ago.
    Rays { builds: u64, frames: u32 },
}

/// A redo that runs.
#[derive(Clone, Debug)]
struct Running {
    kind: RedoKind,
    /// The numbers of the redos of its kind it stands for: a redo asked
    /// while one of its kind waits for its spawn joins it.
    numbers: Vec<u32>,
    started: Instant,
    stage: Stage,
}

/// What became of a redo.
#[derive(Clone, Debug)]
pub struct Outcome {
    pub kind: RedoKind,
    /// Its number among the redos of its kind, from 1.
    pub number: u32,
    /// From its start to its finish, in milliseconds.
    pub ms: u64,
    /// Why it did not run, or what it waited for in vain.
    pub error: Option<String>,
}

/// The redos asked, running and finished.
#[derive(Resource, Default)]
pub struct Redos {
    asked: BTreeMap<RedoKind, u32>,
    finished: BTreeMap<RedoKind, u32>,
    /// Asked and not started yet.
    waiting: Vec<(RedoKind, u32)>,
    running: Vec<Running>,
    last: VecDeque<Outcome>,
}

impl Redos {
    /// Asks a redo of `kind`, and gives its number among the redos of its
    /// kind. It starts at the next frame.
    pub fn ask(&mut self, kind: RedoKind) -> u32 {
        let number = self.asked.entry(kind).or_insert(0);
        *number += 1;
        self.waiting.push((kind, *number));
        *number
    }

    /// How many redos of `kind` were asked.
    pub fn asked(&self, kind: RedoKind) -> u32 {
        self.asked.get(&kind).copied().unwrap_or(0)
    }

    /// How many redos of `kind` are finished, failed ones too.
    pub fn finished(&self, kind: RedoKind) -> u32 {
        self.finished.get(&kind).copied().unwrap_or(0)
    }

    /// Whether a redo is asked or running.
    pub fn busy(&self) -> bool {
        !self.waiting.is_empty() || !self.running.is_empty()
    }

    /// The latest outcomes, oldest first.
    pub fn outcomes(&self) -> impl Iterator<Item = &Outcome> {
        self.last.iter()
    }

    /// The redos as kjk Studio's `live.json` shows them: the counts asked
    /// and finished by kind, the kinds running, and the latest outcomes.
    pub fn report(&self) -> serde_json::Value {
        let counts = |of: &BTreeMap<RedoKind, u32>| -> serde_json::Map<String, serde_json::Value> {
            of.iter()
                .map(|(kind, n)| (kind.name().to_string(), serde_json::json!(n)))
                .collect()
        };
        let running: Vec<&str> = (self.waiting.iter().map(|(kind, _)| kind.name()))
            .chain(self.running.iter().map(|running| running.kind.name()))
            .collect();
        serde_json::json!({
            "asked": counts(&self.asked),
            "finished": counts(&self.finished),
            "running": running,
            "last": self.last.iter().map(|outcome| serde_json::json!({
                "kind": outcome.kind.name(),
                "n": outcome.number,
                "ms": outcome.ms,
                "error": outcome.error,
            })).collect::<Vec<_>>(),
        })
    }

    fn finish(&mut self, running: &Running, error: Option<String>) {
        let ms = running.started.elapsed().as_millis() as u64;
        for &number in &running.numbers {
            *self.finished.entry(running.kind).or_insert(0) += 1;
            match &error {
                None => info!("redo {} {number} took {ms} ms", running.kind.name()),
                Some(why) => warn!(
                    "redo {} {number} ended after {ms} ms: {why}",
                    running.kind.name()
                ),
            }
            self.last.push_back(Outcome {
                kind: running.kind,
                number,
                ms,
                error: error.clone(),
            });
        }
        while self.last.len() > KEPT {
            self.last.pop_front();
        }
    }
}

/// Starts the redos asked: a scene redo marks the loaded scene changed, so
/// the scene's systems spawn it again this frame.
fn start(
    mut redos: ResMut<Redos>,
    mut messages: MessageReader<Redo>,
    scene: Option<ResMut<SceneContent>>,
) {
    for Redo(kind) in messages.read() {
        redos.ask(*kind);
    }
    if redos.waiting.is_empty() {
        return;
    }
    let mut scene = scene;
    for (kind, number) in std::mem::take(&mut redos.waiting) {
        match kind {
            RedoKind::Scene => {
                let joined = (redos.running.iter_mut())
                    .find(|r| r.kind == kind && matches!(r.stage, Stage::Spawn { .. }));
                if let Some(running) = joined {
                    running.numbers.push(number);
                    continue;
                }
                let running = Running {
                    kind,
                    numbers: vec![number],
                    started: Instant::now(),
                    stage: Stage::Spawn {
                        spawns: crate::scene::spawns(),
                    },
                };
                match scene.as_mut() {
                    Some(scene) => {
                        scene.set_changed();
                        redos.running.push(running);
                    }
                    None => redos.finish(&running, Some("no area is loaded".into())),
                }
            }
        }
    }
}

/// Moves the running redos on, and counts those whose frame is drawn.
fn follow(mut redos: ResMut<Redos>) {
    if redos.running.is_empty() {
        return;
    }
    let traced = crate::ray_structures::traced_in_shaders();
    let builds = crate::ray_structures::room_builds();
    let mut done = Vec::new();
    for (at, running) in redos.running.iter_mut().enumerate() {
        let late = running.started.elapsed() > WAIT_LIMIT;
        match running.stage {
            Stage::Spawn { spawns } if crate::scene::spawns() > spawns => {
                running.stage = Stage::Rays { builds, frames: 0 };
            }
            Stage::Spawn { .. } if late => done.push((
                at,
                Some(format!(
                    "the scene was not spawned again within {} s",
                    WAIT_LIMIT.as_secs()
                )),
            )),
            Stage::Spawn { .. } => {}
            Stage::Rays {
                builds: before,
                frames,
            } => {
                let built = builds > before && frames >= STABLE_FRAMES;
                if !traced || built {
                    done.push((at, None));
                } else if late {
                    done.push((
                        at,
                        Some(format!(
                            "the rooms' ray tracing structures were not built again within {} s",
                            WAIT_LIMIT.as_secs()
                        )),
                    ));
                } else {
                    running.stage = Stage::Rays {
                        builds: before,
                        frames: frames + 1,
                    };
                }
            }
        }
    }
    for (at, error) in done.into_iter().rev() {
        let running = redos.running.remove(at);
        redos.finish(&running, error);
    }
}

/// The redo paths' resource, message and systems.
pub(crate) struct RedoPlugin;

impl Plugin for RedoPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Redos>()
            .add_message::<Redo>()
            .add_systems(PreUpdate, start)
            .add_systems(Last, follow);
    }
}
