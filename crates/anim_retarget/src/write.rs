//! Writes clips into a KOTOR model that a body can have as its supermodel.

use fmt_odyssey::mdl::{
    Animation, CONTROLLER_ORIENTATION, CONTROLLER_POSITION, Controller, FLAG_HEADER, Model, Node,
};
use fmt_odyssey::mdl_write::{GameTarget, WriteOptions, write_model};

use crate::fit::Clip;

/// The files (`.mdl`, `.mdx`) of a model called `name` with `clips`. It has
/// the joints of `body` and no meshes, and what it lacks comes from `above`.
pub fn write(
    name: &str,
    above: Option<&str>,
    body: &Model,
    clips: &[Clip],
    game: GameTarget,
) -> Result<(Vec<u8>, Vec<u8>), String> {
    let mut root = bare(&body.root);
    root.name = name.into();
    let model = Model {
        name: name.into(),
        supermodel: above.map(str::to_string),
        // A clip keeps its size on a body of any size.
        animations: clips
            .iter()
            .map(|clip| animation(name, &root, clip, body.animation_scale))
            .collect(),
        root,
        ..body.clone()
    };
    write_model(&model, &WriteOptions::for_game(game)).map_err(|e| e.to_string())
}

/// A node and what is under it, without anything to draw.
fn bare(node: &Node) -> Node {
    Node {
        flags: FLAG_HEADER,
        controllers: node
            .controllers
            .iter()
            .filter(|c| c.kind == CONTROLLER_POSITION || c.kind == CONTROLLER_ORIENTATION)
            .cloned()
            .collect(),
        light: None,
        reference: None,
        emitter: None,
        mesh: None,
        children: node.children.iter().map(bare).collect(),
        ..node.clone()
    }
}

fn animation(model: &str, root: &Node, clip: &Clip, scale: f32) -> Animation {
    let times: Vec<f32> = (0..clip.root.len()).map(|i| i as f32 * clip.step).collect();
    let mut nodes = keyed(root, clip, &times, scale);
    // The head is a model of its own. Its joint hangs from the neck's.
    if let Some((_, turns)) = clip.turns.iter().find(|(n, _)| n == "head_g")
        && let Some(neck) = find(&mut nodes, "neck_g")
    {
        let mut head = neck.clone();
        head.name = "head_g".into();
        head.children = Vec::new();
        head.controllers = vec![orientation(turns, &times)];
        neck.children.push(head);
    }
    Animation {
        name: clip.name.clone(),
        length: clip.length(),
        transition: 0.25,
        root_name: model.into(),
        events: Vec::new(),
        root: nodes,
    }
}

fn find<'a>(node: &'a mut Node, name: &str) -> Option<&'a mut Node> {
    if node.name.eq_ignore_ascii_case(name) {
        return Some(node);
    }
    node.children.iter_mut().find_map(|c| find(c, name))
}

fn keyed(node: &Node, clip: &Clip, times: &[f32], scale: f32) -> Node {
    let mut controllers = Vec::new();
    if node.name.eq_ignore_ascii_case("rootdummy") {
        controllers.push(Controller {
            kind: CONTROLLER_POSITION,
            columns: 3,
            bezier: false,
            times: times.to_vec(),
            values: clip
                .root
                .iter()
                .flat_map(|at| (*at / scale.max(1e-3)).to_array())
                .collect(),
        });
    }
    if let Some((_, turns)) = clip
        .turns
        .iter()
        .find(|(n, _)| node.name.eq_ignore_ascii_case(n))
    {
        controllers.push(orientation(turns, times));
    }
    Node {
        controllers,
        children: node
            .children
            .iter()
            .map(|c| keyed(c, clip, times, scale))
            .collect(),
        ..node.clone()
    }
}

fn orientation(turns: &[glam::Quat], times: &[f32]) -> Controller {
    Controller {
        kind: CONTROLLER_ORIENTATION,
        columns: 4,
        bezier: false,
        times: times.to_vec(),
        values: turns.iter().flat_map(|q| q.to_array()).collect(),
    }
}
