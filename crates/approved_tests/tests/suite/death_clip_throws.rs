//! A death clip that throws a node out of sight
//! (`asset_odyssey::anim::AnimationIr::thrown`). The droid here is made in
//! the test and needs no game data. Its clip throws the body 100 m away, as
//! the battle droid's does, and moves a leg 11 m, as the krayt dragon's does.

use asset_odyssey::anim::{AnimationIr, NodeTrack};
use asset_odyssey::model::{IDENTITY, ModelIr, NodeIr};

const NODES: [&str; 4] = ["c_test", "upperdummy", "leg", "foot"];

fn droid() -> ModelIr {
    let nodes = NODES
        .iter()
        .enumerate()
        .map(|(index, name)| NodeIr {
            name: (*name).to_string(),
            parent: index.checked_sub(1),
            translation: [0.0, 0.0, 0.5],
            rotation: [0.0, 0.0, 0.0, 1.0],
            world: IDENTITY,
            animated: true,
        })
        .collect();
    ModelIr {
        id: 0,
        name: NODES[0].to_string(),
        supermodel: None,
        nodes,
        meshes: Vec::new(),
        lights: Vec::new(),
        emitters: Vec::new(),
        animations: Vec::new(),
        animation_scale: 1.0,
        affected_by_fog: true,
        face: None,
        refusals: Vec::new(),
        folded: Vec::new(),
    }
}

fn dying() -> AnimationIr {
    let track = |node: &str, positions: &[(f32, [f32; 3])]| NodeTrack {
        node: node.to_string(),
        positions: positions.to_vec(),
        orientations: Vec::new(),
    };
    AnimationIr {
        name: "cdie".to_string(),
        length: 1.0,
        transition: 0.25,
        root: None,
        tracks: vec![
            track("upperdummy", &[(0.0, [0.0; 3]), (0.133, [60.0, 80.0, 0.0])]),
            track("leg", &[(0.0, [0.0; 3]), (0.5, [0.0, 11.0, 0.0])]),
        ],
        settings: Vec::new(),
        events: Vec::new(),
    }
}

#[test]
fn a_death_clip_throws_only_the_nodes_it_hides() {
    // At a tenth of the size the clip moves the body 10 m, which is no throw.
    for (scale, expected) in [
        (1.0, [false, true, false, false]),
        (0.1, [false; 4]),
        (2.0, [false, true, true, false]),
    ] {
        assert_eq!(
            dying().thrown(&droid(), scale),
            expected,
            "nodes {NODES:?} at animation scale {scale}"
        );
    }
}
