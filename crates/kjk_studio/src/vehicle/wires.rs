//! The lines of a model, which the plans of the vehicle editor draw behind the parts
//! of a vehicle.
//!
//! Models are read beside the window, because the first one waits for the list of all
//! files of the game.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

use asset_odyssey::model::ModelIr;
use vfs::Game;

/// An edge between two faces is drawn when they meet at more than about 25 degrees.
/// This is the cosine of that angle.
const SHARP: f32 = 0.9;
/// The most lines of one model. The longest ones are kept.
const MOST_LINES: usize = 6_000;
/// Corners closer than this are one corner, in metres.
const SAME: f32 = 0.002;

/// The edges of a model, in metres and along the axes of the model.
#[derive(Default)]
pub(super) struct Wire {
    pub lines: Vec<[[f32; 3]; 2]>,
    /// The places of the nodes, by their names.
    pub nodes: BTreeMap<String, [f32; 3]>,
}

type Read = (String, Result<Wire, String>);

pub(super) struct Wires {
    known: BTreeMap<String, Option<Arc<Wire>>>,
    ask: Sender<String>,
    done: Mutex<Receiver<Read>>,
    /// Why the last model could not be read.
    pub problem: Option<String>,
}

impl Wires {
    /// Starts to read the files of `game` with those of `mods` on top.
    pub fn start(game: Game, mods: Vec<PathBuf>) -> Self {
        let (ask, asked) = channel::<String>();
        let (send, done) = channel();
        let read = move || {
            let resolver = crate::character::open_character_install(game, &mods, None)
                .and_then(|(install, _)| install.resolver(None));
            for name in asked {
                let wire = match &resolver {
                    Ok(resolver) => match kjk_game::viewer::model(resolver, &name) {
                        Ok(Some(model)) => Ok(wire_of(&model)),
                        Ok(None) => Err(format!("the game has no model `{name}`")),
                        Err(says) => Err(format!("the model `{name}` cannot be read: {says}")),
                    },
                    Err(says) => Err(format!("the files of the game cannot be read: {says}")),
                };
                if send.send((name, wire)).is_err() {
                    return;
                }
            }
        };
        let started = std::thread::Builder::new()
            .name("vehicle models".into())
            .spawn(read);
        Self {
            known: BTreeMap::new(),
            ask,
            done: Mutex::new(done),
            problem: started.err().map(|error| error.to_string()),
        }
    }

    /// Takes the models that were read since the last frame. It says whether there were
    /// any.
    pub fn take(&mut self) -> bool {
        let read: Vec<Read> = match self.done.get_mut() {
            Ok(done) => done.try_iter().collect(),
            Err(_) => Vec::new(),
        };
        let is_new = !read.is_empty();
        for (name, wire) in read {
            match wire {
                Ok(wire) => {
                    self.known.insert(name, Some(Arc::new(wire)));
                }
                Err(says) => self.problem = Some(says),
            }
        }
        is_new
    }

    /// The model `name`, once it is read.
    pub fn get(&mut self, name: &str) -> Option<Arc<Wire>> {
        let name = name.to_ascii_lowercase();
        if let Some(known) = self.known.get(&name) {
            return known.clone();
        }
        // The thread ends only with the program.
        let _ = self.ask.send(name.clone());
        self.known.insert(name, None);
        None
    }

    /// Whether every model that was asked for is here or cannot be read.
    pub fn is_quiet(&self) -> bool {
        self.problem.is_some() || self.known.values().all(Option::is_some)
    }
}

fn wire_of(model: &ModelIr) -> Wire {
    let nodes = model.nodes.iter().map(|node| {
        let at = std::array::from_fn(|axis| node.world[axis][3]);
        (node.name.to_ascii_lowercase(), at)
    });
    let mut edges: BTreeMap<[[i32; 3]; 2], Edge> = BTreeMap::new();
    for mesh in &model.meshes {
        let world = &model.nodes[mesh.node].world;
        let corners: Vec<[f32; 3]> = (mesh.positions.iter())
            .map(|p| {
                std::array::from_fn(|r| {
                    world[r][0] * p[0] + world[r][1] * p[1] + world[r][2] * p[2] + world[r][3]
                })
            })
            .collect();
        for triangle in mesh.indices.as_chunks::<3>().0 {
            let found = triangle.map(|index| corners.get(index as usize).copied());
            let [Some(a), Some(b), Some(c)] = found else {
                continue;
            };
            let Some(normal) = normal_of([a, b, c]) else {
                continue;
            };
            for line in [[a, b], [b, c], [c, a]] {
                let mut key = line.map(|corner| corner.map(|part| (part / SAME).round() as i32));
                key.sort_unstable();
                let edge = edges.entry(key).or_insert(Edge {
                    line,
                    normal,
                    faces: 0,
                    is_sharp: false,
                });
                edge.faces += 1;
                let along: f32 = (0..3).map(|axis| edge.normal[axis] * normal[axis]).sum();
                // The two sides of a thin wing have opposite normals, and their edge is
                // one that should be seen.
                edge.is_sharp |= along < SHARP;
            }
        }
    }
    let shown = edges.into_values();
    let mut lines: Vec<[[f32; 3]; 2]> = shown
        .filter(|edge| edge.faces == 1 || edge.is_sharp)
        .map(|edge| edge.line)
        .collect();
    if lines.len() > MOST_LINES {
        lines.sort_by(|a, b| length(b).total_cmp(&length(a)));
        lines.truncate(MOST_LINES);
    }
    Wire {
        lines,
        nodes: nodes.collect(),
    }
}

struct Edge {
    line: [[f32; 3]; 2],
    normal: [f32; 3],
    faces: u32,
    is_sharp: bool,
}

fn length([a, b]: &[[f32; 3]; 2]) -> f32 {
    (0..3).map(|axis| (a[axis] - b[axis]).powi(2)).sum()
}

fn normal_of([a, b, c]: [[f32; 3]; 3]) -> Option<[f32; 3]> {
    let u: [f32; 3] = std::array::from_fn(|axis| b[axis] - a[axis]);
    let v: [f32; 3] = std::array::from_fn(|axis| c[axis] - a[axis]);
    let normal = [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ];
    let size = normal.iter().map(|part| part * part).sum::<f32>().sqrt();
    (size > 1.0e-9).then(|| normal.map(|part| part / size))
}
