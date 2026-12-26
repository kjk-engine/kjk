//! Packing a head whose face hangs on more than 16 bones (docs/FACE.md): the
//! face is split without a seam, and the bones a face file needs stay.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use fmt_odyssey::mdl::{Model, Node};
use odyssey_mdl::check::{CheckOptions, check_model};
use odyssey_mdl::glb::{
    GlbBuilder, GlbDocument, GltfMaterial, GltfMesh, GltfNode, GltfPrimitive, GltfSkin,
};
use odyssey_mdl::mesh_ops::{
    PreparedMesh, SimplifyConfig, compute_tangent_basis, partition_skin_mesh,
    simplify_prepared_mesh_locked,
};
use odyssey_mdl::pack::{PackOptions, pack_file, pack_in_memory};
use odyssey_mdl::sidecar::{LodMeta, Sidecar};

const FACE_BONES: usize = 48;
/// Quads along each side of the test face.
const SIDE: usize = 40;

/// Where face bone `bone` rests under the head (glTF axes).
fn bone_place(bone: usize) -> [f32; 3] {
    let (row, column) = (bone / 8, bone % 8);
    let x = -0.07 + 0.02 * column as f32;
    let y = -0.02 + 0.03 * row as f32;
    [x, y, -(0.09 - 4.0 * (x * x + (y - 0.05) * (y - 0.05)))]
}

/// The positions, normals, texture places and triangles of a mesh.
type Shape = (Vec<[f32; 3]>, Vec<[f32; 3]>, Vec<[f32; 2]>, Vec<[u32; 3]>);

/// A curved patch, `SIDE` quads wide and high, each vertex on its four
/// nearest face bones. Half its rows have another place on the texture, so
/// it has a texture seam too.
fn face_mesh() -> Shape {
    let (mut positions, mut normals, mut uvs) = (Vec::new(), Vec::new(), Vec::new());
    let mut triangles = Vec::new();
    for half in 0..2usize {
        let start = positions.len() as u32;
        let rows = SIDE / 2;
        for row in 0..=rows {
            for column in 0..=SIDE {
                let x = -0.08 + 0.16 * column as f32 / SIDE as f32;
                let y = -0.04 + 0.2 * (row + half * rows) as f32 / SIDE as f32;
                let rise = y - 0.05;
                positions.push([x, y, -(0.1 - 4.0 * (x * x + rise * rise))]);
                let normal = glam::Vec3::new(8.0 * x, 8.0 * rise, -1.0).normalize();
                normals.push(normal.to_array());
                let v = (row + half * rows) as f32 / SIDE as f32;
                uvs.push([
                    column as f32 / SIDE as f32 * 0.9 + 0.05 * v,
                    v + 0.1 * half as f32,
                ]);
            }
        }
        let width = SIDE as u32 + 1;
        for row in 0..rows as u32 {
            for column in 0..SIDE as u32 {
                let at = start + row * width + column;
                triangles.push([at, at + width, at + 1]);
                triangles.push([at + 1, at + width, at + width + 1]);
            }
        }
    }
    (positions, normals, uvs, triangles)
}

fn weights(at: [f32; 3]) -> ([u16; 4], [f32; 4]) {
    let at = glam::Vec3::from_array(at);
    let mut near: Vec<(f32, usize)> = (0..FACE_BONES)
        .map(|bone| (at.distance(glam::Vec3::from_array(bone_place(bone))), bone))
        .collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut weights: [f32; 4] = std::array::from_fn(|k| (-(near[k].0 / 0.016).powi(2)).exp());
    let sum: f32 = weights.iter().sum();
    weights = weights.map(|weight| weight / sum);
    (std::array::from_fn(|k| near[k].1 as u16), weights)
}

/// A head: the skeleton the games' heads have, in short, and with `face` a
/// face on `fx_` bones, else eyes and lids with meshes of their own.
fn head(face: bool) -> GlbDocument {
    let mut glb = GlbBuilder::new("face test");
    glb.root.materials.push(GltfMaterial {
        name: Some("test_skin".into()),
        pbr_metallic_roughness: None,
        double_sided: None,
    });
    let node = |name: &str, at: [f32; 3]| GltfNode {
        name: Some(name.into()),
        translation: Some(at),
        ..GltfNode::default()
    };
    // Each with its parent's place in the list.
    let skeleton = [
        ("test_head", None, [0.0; 3]),
        ("neck_g", Some(0), [0.0, 0.0, 0.01]),
        ("head_g", Some(1), [0.0, 0.07, 0.0]),
        ("f_jaw_g", Some(2), [0.0, 0.03, -0.04]),
        ("eyela", Some(2), [-0.031, 0.08, -0.08]),
        ("eyera", Some(2), [0.031, 0.08, -0.08]),
        ("eyellid", Some(2), [-0.031, 0.082, -0.085]),
        ("eyerlid", Some(2), [0.031, 0.082, -0.085]),
    ];
    for (name, _, at) in skeleton {
        glb.root.nodes.push(node(name, at));
    }
    for (child, (_, parent, _)) in skeleton.iter().enumerate() {
        if let Some(parent) = parent {
            glb.root.nodes[*parent].children.push(child);
        }
    }
    glb.root.scenes[0].nodes = vec![0];
    let mesh = |glb: &mut GlbBuilder,
                name: &str,
                (positions, normals, uvs, triangles): &Shape,
                skinned: bool| {
        let mut attributes = BTreeMap::new();
        attributes.insert("POSITION".to_string(), glb.push_vec3(positions, None, true));
        attributes.insert("NORMAL".to_string(), glb.push_vec3(normals, None, false));
        attributes.insert("TEXCOORD_0".to_string(), glb.push_vec2(uvs, None));
        if skinned {
            let (joints, weights): (Vec<_>, Vec<_>) =
                positions.iter().map(|&at| weights(at)).unzip();
            attributes.insert("JOINTS_0".to_string(), glb.push_joints_u16(&joints));
            attributes.insert("WEIGHTS_0".to_string(), glb.push_vec4(&weights, None));
        }
        let indices: Vec<u16> = triangles.iter().flatten().map(|&i| i as u16).collect();
        let indices = glb.push_indices_u16(&indices);
        glb.root.meshes.push(GltfMesh {
            name: Some(name.into()),
            primitives: vec![GltfPrimitive {
                attributes,
                indices: Some(indices),
                material: Some(0),
                mode: Some(4),
            }],
            replaces: false,
        });
        glb.root.meshes.len() - 1
    };
    if face {
        let first = glb.root.nodes.len();
        for bone in 0..FACE_BONES {
            glb.root
                .nodes
                .push(node(&format!("fx_{bone:02}"), bone_place(bone)));
            glb.root.nodes[2].children.push(first + bone);
        }
        glb.root.skins.push(GltfSkin {
            name: Some("face".into()),
            joints: (first..first + FACE_BONES).collect(),
            inverse_bind_matrices: None,
            skeleton: None,
        });
        // The face's own node stands where the head does.
        let shape = face_mesh();
        let at = mesh(&mut glb, "hd_face", &shape, true);
        glb.root.nodes.push(GltfNode {
            mesh: Some(at),
            skin: Some(0),
            ..node("hd_face", [0.0, 0.07, 0.01])
        });
        let at = glb.root.nodes.len() - 1;
        glb.root.nodes[0].children.push(at);
    } else {
        let small = (
            vec![[-0.01, 0.0, 0.0], [0.01, 0.0, 0.0], [0.0, 0.01, 0.0]],
            vec![[0.0, 0.0, -1.0]; 3],
            vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
            vec![[0, 1, 2]],
        );
        for at in 4..8 {
            let name = glb.root.nodes[at].name.clone().expect("a name");
            let shape = mesh(&mut glb, &name, &small, false);
            glb.root.nodes[at].mesh = Some(shape);
        }
    }
    glb.finish()
}

fn sidecar(tangents: bool) -> Sidecar {
    let mut text = String::from(
        "[model]\nname = \"test_head\"\nclassification = \"character\"\ngame = \"k1\"\n",
    );
    for (node, kind) in [
        ("hd_face", "skin"),
        ("eyela", "trimesh"),
        ("eyera", "trimesh"),
        ("eyellid", "trimesh"),
        ("eyerlid", "trimesh"),
    ] {
        text += &format!(
            "\n[[meshes]]\nnode = \"{node}\"\nkind = \"{kind}\"\nbitmap = \"test_skin\"\n\
             render = true\ntangentspace = {tangents}\n"
        );
    }
    Sidecar::from_toml(&text).expect("sidecar")
}

fn flat(node: &Node) -> Vec<&Node> {
    let mut all = vec![node];
    all.extend(node.children.iter().flat_map(flat));
    all
}

fn reference() -> Model {
    let mut options = PackOptions::standard();
    options.skip_check = true;
    let packed = pack_in_memory(&head(false), &sidecar(false), None, &options)
        .expect("packs the stock head");
    Model::parse(&packed.mdl, &packed.mdx).expect("parses the stock head")
}

fn options() -> PackOptions {
    PackOptions {
        preserve_skeleton: true,
        auto_split_skin: true,
        optimize_cache: true,
        ..PackOptions::standard()
    }
}

/// Everything about a vertex that the picture depends on, as bits: its
/// place, normal, texture place, and its weights by bone.
type Bits = (Vec<u32>, BTreeSet<(String, u32)>);

fn vertices(model: &Model) -> Vec<Vec<Bits>> {
    let nodes = flat(&model.root);
    (nodes.iter())
        .filter_map(|node| node.mesh.as_ref())
        .filter_map(|mesh| Some((mesh, mesh.skin.as_ref()?)))
        .map(|(mesh, skin)| {
            let bone = |slot: f32| {
                let at = skin.bone_map.iter().position(|&of| of == slot);
                nodes[at.expect("a bone for each slot")].name.clone()
            };
            (0..mesh.positions.len())
                .map(|at| {
                    let numbers = (mesh.positions[at].iter())
                        .chain(&mesh.normals[at])
                        .chain(&mesh.uv1[at])
                        .map(|number| number.to_bits())
                        .collect();
                    let weights = (skin.bones[at].iter().zip(&skin.weights[at]))
                        .filter(|(_, weight)| **weight > 0.0)
                        .map(|(&slot, weight)| (bone(slot), weight.to_bits()))
                        .collect();
                    (numbers, weights)
                })
                .collect()
        })
        .collect()
}

#[test]
fn a_face_on_48_bones_splits_without_a_seam() {
    let reference = reference();
    let packed = pack_in_memory(&head(true), &sidecar(true), Some(&reference), &options())
        .expect("packs the new head");
    let model = Model::parse(&packed.mdl, &packed.mdx).expect("parses the new head");
    let parts = vertices(&model);
    assert!(parts.len() > 1);
    assert_eq!(parts.len(), packed.skin_splits + 1);

    // A vertex that several parts have is the same in all of them.
    let mut by_place: BTreeMap<Vec<u32>, Vec<(usize, &Bits)>> = BTreeMap::new();
    for (part, vertices) in parts.iter().enumerate() {
        for vertex in vertices {
            // Its place and its texture place name a vertex of the whole mesh.
            let key = [&vertex.0[..3], &vertex.0[6..]].concat();
            by_place.entry(key).or_default().push((part, vertex));
        }
    }
    let shared: Vec<_> = (by_place.values())
        .filter(|copies| {
            copies
                .iter()
                .map(|(part, _)| part)
                .collect::<BTreeSet<_>>()
                .len()
                > 1
        })
        .collect();
    assert!(shared.len() > 40, "only {} shared vertices", shared.len());
    for copies in &shared {
        assert!(copies.iter().all(|(_, vertex)| *vertex == copies[0].1));
    }

    // The tangents are in the MDX right after each vertex's place, normal
    // and texture place, three vectors of three numbers.
    for copies in &shared {
        let start: Vec<u8> = (copies[0].1.0.iter())
            .flat_map(|bits| bits.to_le_bytes())
            .collect();
        let tangents: Vec<&[u8]> = (0..packed.mdx.len() - start.len() - 36)
            .step_by(4)
            .filter(|&at| packed.mdx[at..].starts_with(&start))
            .map(|at| &packed.mdx[at + start.len()..][..36])
            .collect();
        assert_eq!(tangents.len(), copies.len());
        assert!(tangents.iter().all(|of| *of == tangents[0]));
    }
}

#[test]
fn a_new_head_keeps_the_bones_that_its_face_file_reads() {
    let reference = reference();
    let packed = pack_in_memory(&head(true), &sidecar(false), Some(&reference), &options())
        .expect("packs the new head");
    let model = Model::parse(&packed.mdl, &packed.mdx).expect("parses the new head");
    let nodes = flat(&model.root);
    let named = |name: &str| nodes.iter().find(|node| node.name == name);
    // The stock head draws these four itself. The new head brings no mesh
    // for them, and they stay as bones.
    for name in ["eyela", "eyera", "eyellid", "eyerlid"] {
        let node = named(name).unwrap_or_else(|| panic!("{name} is gone"));
        assert!(node.mesh.is_none());
    }
    let head = named("head_g").expect("head_g");
    for bone in 0..FACE_BONES {
        let name = format!("fx_{bone:02}");
        let node = (head.children.iter())
            .find(|node| node.name == name)
            .unwrap_or_else(|| panic!("{name} is not under head_g"));
        let [x, y, z] = bone_place(bone);
        let place = glam::Vec3::from_array(node.position);
        assert!(place.distance(glam::Vec3::new(x, -z, y)) < 1e-6);
    }
    // The skin's own bind poses agree with where the bones rest.
    let report = check_model(&model, Some(&reference), &CheckOptions::replacement());
    assert!(report.passed, "{:?}", report.errors);
}

/// The test face as the packer has it before it splits it.
fn prepared() -> PreparedMesh {
    let (positions, normals, uv1, triangles) = face_mesh();
    let (skin_node_indices, skin_weights) = positions.iter().map(|&at| weights(at)).unzip();
    PreparedMesh {
        positions,
        normals,
        uv1,
        uv2: Vec::new(),
        triangles,
        skin_node_indices,
        skin_weights,
        dangly_constraints: Vec::new(),
    }
}

#[test]
fn a_split_keeps_every_triangle_and_needs_few_parts() {
    let mesh = prepared();
    let parts = partition_skin_mesh(&mesh, 16, true).expect("splits");
    // 48 bones in a grid of 6 by 8 need at least 3 parts. Bones on the
    // borders belong to two parts, so 3 cannot be reached.
    assert!(parts.len() <= 7, "{} parts", parts.len());
    let mut seen: Vec<[u32; 3]> = Vec::new();
    for part in &parts {
        assert!(part.bone_nodes.len() <= 16);
        assert_eq!(part.source.len(), part.mesh.positions.len());
        for (at, &source) in part.source.iter().enumerate() {
            assert_eq!(part.mesh.positions[at], mesh.positions[source as usize]);
            assert_eq!(part.mesh.uv1[at], mesh.uv1[source as usize]);
        }
        for triangle in &part.mesh.triangles {
            seen.push(triangle.map(|at| part.source[at as usize]));
        }
    }
    let mut whole = mesh.triangles.clone();
    whole.sort_unstable();
    seen.sort_unstable();
    assert_eq!(seen, whole);
    // The same input gives the same parts.
    let again = partition_skin_mesh(&mesh, 16, true).expect("splits");
    assert!((parts.iter().zip(&again)).all(|(a, b)| a.source == b.source));

    // Tangents of a mesh that is not split are what they were before.
    let few = PreparedMesh {
        skin_node_indices: vec![[0, 1, 2, 3]; mesh.positions.len()],
        ..mesh.clone()
    };
    let one = partition_skin_mesh(&few, 16, true).expect("one part");
    assert_eq!(one.len(), 1);
    let of = |mesh: &PreparedMesh| {
        compute_tangent_basis(&mesh.positions, &mesh.normals, &mesh.uv1, &mesh.triangles).0
    };
    let whole = of(&few);
    let from_whole: Vec<_> = (one[0].source.iter())
        .map(|&at| whole[at as usize])
        .collect();
    assert_eq!(of(&one[0].mesh), from_whole);
}

#[test]
fn a_simplified_face_keeps_the_places_that_must_touch() {
    let mesh = prepared();
    let lips = glam::Vec3::new(0.0, 0.0, -0.09);
    let near = |at: [f32; 3]| glam::Vec3::from_array(at).distance(lips) < 0.02;
    let small = simplify_prepared_mesh_locked(
        &mesh,
        &HashSet::new(),
        near,
        false,
        SimplifyConfig {
            target_ratio: 0.3,
            target_error_m: 0.01,
            min_triangles: 100,
        },
    );
    assert!(small.triangles.len() < mesh.triangles.len() / 2);
    let kept: HashSet<[u32; 3]> = (small.positions.iter())
        .map(|at| at.map(f32::to_bits))
        .collect();
    let must: Vec<_> = mesh.positions.iter().filter(|at| near(**at)).collect();
    assert!(must.len() > 20);
    assert!((must.iter()).all(|at| kept.contains(&at.map(f32::to_bits))));
}

#[test]
fn the_models_for_a_distance_have_the_face_bones_too() {
    let dir = std::env::temp_dir().join(format!("kjk_face_lods_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("folder");
    let mut stock = PackOptions::standard();
    stock.skip_check = true;
    stock.compile_textures = false;
    let write = |name: &str, bytes: &[u8]| std::fs::write(dir.join(name), bytes).expect("writes");
    write("stock.glb", &head(false).to_bytes().expect("glb"));
    write("new.glb", &head(true).to_bytes().expect("glb"));
    let mut meta = sidecar(true);
    write("stock.toml", meta.to_toml().as_bytes());
    let stock_out = dir.join("stock");
    std::fs::create_dir_all(&stock_out).expect("folder");
    let stock = pack_file(
        &dir.join("stock.glb"),
        &dir.join("stock.toml"),
        &stock_out,
        &stock,
    )
    .expect("packs the stock head");

    meta.lod = Some(LodMeta {
        lock_bones: vec!["fx_00".into()],
        ..LodMeta::default()
    });
    let text = meta.to_toml();
    assert!(text.contains("lock_bones = [\"fx_00\"]"));
    write("new.toml", text.as_bytes());
    let out = dir.join("new");
    std::fs::create_dir_all(&out).expect("folder");
    let options = PackOptions {
        reference: Some(stock.mdl_path),
        generate_lods: true,
        compile_textures: false,
        ..options()
    };
    let packed = pack_file(&dir.join("new.glb"), &dir.join("new.toml"), &out, &options)
        .expect("packs the new head");
    assert_eq!(packed.lods_written.len(), 2);
    let mut last = usize::MAX;
    for name in ["test_head", "test_head_lod1", "test_head_lod2"] {
        let read = |kind: &str| std::fs::read(out.join(format!("{name}.{kind}"))).expect("reads");
        let model = Model::parse(&read("mdl"), &read("mdx")).expect("parses");
        let nodes = flat(&model.root);
        let bones = nodes.iter().filter(|node| node.name.starts_with("fx_"));
        assert_eq!(bones.count(), FACE_BONES);
        let faces: usize = (nodes.iter())
            .filter_map(|node| Some(node.mesh.as_ref()?.faces.len()))
            .sum();
        assert!(faces < last, "{name} has {faces} triangles");
        last = faces;
    }
    let _ = std::fs::remove_dir_all(&dir);
}
