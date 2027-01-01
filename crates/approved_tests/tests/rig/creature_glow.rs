//! The glow a creature's clips key on its meshes, as its body shows it
//! (`kjk_game::model_fx`). The droid here is made in the test and needs no
//! game data. Its `talk` clip keys its eyes' self-illumination at three
//! moments, its `die` clip puts them out, and its `walk` clip does not touch
//! them.

use asset_odyssey::model::{IDENTITY, MeshIr, ModelIr, NodeIr};
use bevy_asset::{Handle, LoadedUntypedAsset};
use fmt_odyssey::mdl::{Animation, CONTROLLER_SELF_ILLUM, Controller, Model, Node};
use kjk_game::model_fx::{EffectMaterial, Lit, ModelFx};

const OWN: f32 = 0.9;
const EYES: usize = 1;

fn node(name: &str, number: u16, controllers: Vec<Controller>, children: Vec<Node>) -> Node {
    Node {
        flags: 1,
        number,
        name: name.to_string(),
        position: [0.0; 3],
        orientation: [1.0, 0.0, 0.0, 0.0],
        controllers,
        light: None,
        reference: None,
        emitter: None,
        mesh: None,
        children,
        animated: true,
    }
}

fn clip(name: &str, glow: &[(f32, f32)]) -> Animation {
    let keyed = (!glow.is_empty()).then(|| Controller {
        kind: CONTROLLER_SELF_ILLUM,
        columns: 3,
        bezier: false,
        times: glow.iter().map(|&(time, _)| time).collect(),
        values: glow.iter().flat_map(|&(_, value)| [value; 3]).collect(),
    });
    let eyes = node("eyes", 1, keyed.into_iter().collect(), Vec::new());
    Animation {
        name: name.to_string(),
        length: 1.0,
        transition: 0.25,
        root_name: "droid".to_string(),
        events: Vec::new(),
        root: node("droid", 0, Vec::new(), vec![eyes]),
    }
}

fn droid(animations: Vec<Animation>) -> (ModelFx, ModelIr) {
    let eyes = node("eyes", 1, Vec::new(), Vec::new());
    let model = Model {
        name: "droid".to_string(),
        classification: 4,
        subclassification: 0,
        affected_by_fog: true,
        supermodel: None,
        bounding_box: [0.0; 6],
        radius: 1.0,
        animation_scale: 1.0,
        root: node("droid", 0, Vec::new(), vec![eyes]),
        animations,
    };
    let nodes = [("droid", None), ("eyes", Some(0))].map(|(name, parent)| NodeIr {
        name: name.to_string(),
        parent,
        translation: [0.0; 3],
        rotation: [0.0, 0.0, 0.0, 1.0],
        world: IDENTITY,
        animated: true,
    });
    let mesh = MeshIr {
        node: EYES,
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
        self_illum: [OWN; 3],
        alpha: 1.0,
        ambient: [1.0; 3],
        diffuse: [1.0; 3],
        uv_scroll: None,
        skin: None,
        dangly: None,
        referenced: false,
    };
    let ir = ModelIr {
        id: 0,
        name: "droid".to_string(),
        supermodel: None,
        nodes: nodes.to_vec(),
        meshes: vec![mesh],
        lights: Vec::new(),
        emitters: Vec::new(),
        animations: Vec::new(),
        animation_scale: 1.0,
        affected_by_fog: true,
        refusals: Vec::new(),
        folded: Vec::new(),
    };
    (ModelFx::read(&model), ir)
}

fn talking() -> (ModelFx, ModelIr) {
    droid(vec![
        clip("talk", &[(0.0, 0.9), (0.5, 0.5), (1.0, 0.3)]),
        clip("die", &[(0.4, 0.9), (0.5, 0.0), (1.0, 0.0)]),
        clip("walk", &[]),
    ])
}

fn eyes() -> Lit {
    let material = Handle::<LoadedUntypedAsset>::default().untyped();
    Lit::new(EYES, EffectMaterial::new(material), (1.0, [OWN; 3]), None)
}

fn shows(lit: &Lit, glow: f32) {
    let (alpha, shown) = lit.light();
    assert_eq!(alpha, 1.0);
    for value in shown {
        assert!((value - glow).abs() < 1e-5, "{shown:?}, not {glow}");
    }
}

#[test]
fn only_a_model_whose_clips_change_its_glow_is_keyed() {
    let (fx, ir) = talking();
    assert!(fx.animates_glow(&ir));
    let (fx, ir) = droid(vec![clip("die", &[(0.0, OWN), (1.0, OWN)])]);
    assert!(!fx.animates_glow(&ir), "keyed at the mesh's own glow");
    let (fx, ir) = droid(vec![clip("walk", &[])]);
    assert!(!fx.animates_glow(&ir));
}

#[test]
fn a_line_blends_the_glow_between_its_two_shapes() {
    let (fx, _) = talking();
    let mut lit = eyes();
    lit.key_glow(&fx, "talk", (0.5, 1.0), 0.0);
    shows(&lit, 0.5);
    lit.key_glow(&fx, "talk", (0.5, 1.0), 0.25);
    shows(&lit, 0.45);
    // Between the two moments' values, not at the moment between them.
    lit.key_glow(&fx, "talk", (0.0, 1.0), 0.5);
    shows(&lit, 0.6);
}

#[test]
fn a_clip_without_glow_keys_leaves_the_glow_as_it_was() {
    let (fx, _) = talking();
    let mut lit = eyes();
    lit.key_glow(&fx, "die", (1.0, 1.0), 0.0);
    shows(&lit, 0.0);
    lit.key_glow(&fx, "walk", (0.5, 0.5), 0.0);
    shows(&lit, 0.0);
}

#[test]
fn two_bodies_of_one_model_glow_apart() {
    let (fx, _) = talking();
    let (mut speaks, silent) = (eyes(), eyes());
    speaks.key_glow(&fx, "talk", (1.0, 1.0), 0.0);
    shows(&speaks, 0.3);
    shows(&silent, OWN);
}
