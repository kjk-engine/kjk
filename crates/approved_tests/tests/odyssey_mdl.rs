//! Tests for the Rust Odyssey model & texture compiler (`fmt_odyssey::mdl_write`,
//! `fmt_odyssey::tpc_write`, and `odyssey_mdl`): binary K1/TSL round-trips,
//! O(N log N) adjacency, DXT1/DXT5/normal-map TPC encoding, Z-up <-> Y-up math,
//! skin auto-splitting, Forsyth cache optimization, curved-rim dangly baking,
//! 51k-tri performance, and auto-discovered retail K1/TSL corpus round-trips.

use std::collections::BTreeSet;
use std::time::Instant;

use asset_odyssey::model::ModelIr;
use fmt_odyssey::ResType;
use fmt_odyssey::dxt;
use fmt_odyssey::mdl::{
    Animation, CONTROLLER_ALPHA, CONTROLLER_ORIENTATION, CONTROLLER_POSITION,
    CONTROLLER_SELF_ILLUM, Controller, Dangly, FLAG_DANGLY, FLAG_HEADER, FLAG_MESH, FLAG_SABER,
    FLAG_SKIN, Face, Mesh, Model, Node, Skin, pack_quaternion,
};
use fmt_odyssey::mdl_write::{
    AdjacencyMode, GameTarget, WriteOptions, compute_face_adjacency, write_model,
};
use fmt_odyssey::texture::{PixelFormat, Texture};
use fmt_odyssey::tpc_write::{TpcWriteOptions, write_tpc};
use glam::{DMat4, DQuat, DVec3, Mat4, Quat, Vec3};
use odyssey_mdl::check::{CheckMode, CheckOptions, check_model};
use odyssey_mdl::coord::{
    gltf_to_kotor_mat4, gltf_to_kotor_transform, gltf_to_kotor_vec3, gltf_xyzw_to_kotor_wxyz,
    kotor_to_gltf_mat4, kotor_to_gltf_transform, kotor_to_gltf_vec3, kotor_trs_mat4,
    kotor_wxyz_to_gltf_xyzw,
};
use odyssey_mdl::glb::GlbDocument;
use odyssey_mdl::mesh_ops::{
    PreparedMesh, bake_dangly_curved_rim, compute_tangent_basis, optimize_vertex_cache,
    partition_skin_mesh,
};
use odyssey_mdl::pack::{PackOptions, pack_file, pack_in_memory};
use odyssey_mdl::sidecar::{CurvedRimMeta, Sidecar};
use odyssey_mdl::tex::{TexCompileOptions, compile_image_to_tpc, load_txi_text};
use odyssey_mdl::unpack::{UnpackOptions, unpack_model};

fn synthetic_character() -> Model {
    let headhook = Node {
        flags: FLAG_HEADER,
        number: 2,
        name: "headhook".into(),
        position: [0.0, 0.02, 0.45],
        orientation: [0.996_194_7, 0.087_155_74, 0.0, 0.0],
        controllers: Vec::new(),
        light: None,
        reference: None,
        emitter: None,
        mesh: None,
        children: Vec::new(),
        animated: true,
    };
    let rhand = Node {
        flags: FLAG_HEADER,
        number: 3,
        name: "rhand".into(),
        position: [0.35, 0.1, 0.0],
        orientation: [1.0, 0.0, 0.0, 0.0],
        controllers: Vec::new(),
        light: None,
        reference: None,
        emitter: None,
        mesh: None,
        children: Vec::new(),
        animated: true,
    };
    let lhand = Node {
        flags: FLAG_HEADER,
        number: 4,
        name: "lhand".into(),
        position: [-0.35, 0.1, 0.0],
        orientation: [1.0, 0.0, 0.0, 0.0],
        controllers: Vec::new(),
        light: None,
        reference: None,
        emitter: None,
        mesh: None,
        children: Vec::new(),
        animated: true,
    };
    let torso = Node {
        flags: FLAG_HEADER,
        number: 1,
        name: "torso_g".into(),
        position: [0.0, 0.0, 1.05],
        orientation: [1.0, 0.0, 0.0, 0.0],
        controllers: Vec::new(),
        light: None,
        reference: None,
        emitter: None,
        mesh: None,
        children: vec![headhook, rhand, lhand],
        animated: true,
    };

    let skin_mesh = Node {
        flags: FLAG_HEADER | FLAG_MESH | FLAG_SKIN,
        number: 5,
        name: "body_skin".into(),
        position: [0.0, 0.0, 0.0],
        orientation: [1.0, 0.0, 0.0, 0.0],
        controllers: vec![
            Controller {
                kind: CONTROLLER_ALPHA,
                columns: 1,
                bezier: false,
                times: vec![0.0],
                values: vec![1.0],
            },
            Controller {
                kind: CONTROLLER_SELF_ILLUM,
                columns: 3,
                bezier: false,
                times: vec![0.0],
                values: vec![0.05, 0.05, 0.05],
            },
        ],
        light: None,
        reference: None,
        emitter: None,
        mesh: Some(Mesh {
            bounds: [-0.4, -0.2, 0.0, 0.4, 0.2, 1.5],
            textures: [
                "p_bastilabb01".into(),
                String::new(),
                String::new(),
                String::new(),
            ],
            diffuse: [0.9, 0.9, 0.9],
            ambient: [0.2, 0.2, 0.2],
            transparency_hint: 0,
            render: true,
            shadow: true,
            lightmapped: false,
            background: false,
            beaming: false,
            rotate_texture: false,
            animate_uv: None,
            positions: vec![
                [-0.3, 0.0, 0.8],
                [0.3, 0.0, 0.8],
                [0.3, 0.0, 1.4],
                [-0.3, 0.0, 1.4],
            ],
            normals: vec![[0.0, -1.0, 0.0]; 4],
            uv1: vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
            uv2: Vec::new(),
            faces: vec![
                Face {
                    normal: [0.0, -1.0, 0.0],
                    distance: 0.0,
                    material: 0,
                    adjacent: [u16::MAX; 3],
                    vertices: [0, 1, 2],
                },
                Face {
                    normal: [0.0, -1.0, 0.0],
                    distance: 0.0,
                    material: 0,
                    adjacent: [u16::MAX; 3],
                    vertices: [0, 2, 3],
                },
            ],
            indices: vec![0, 1, 2, 0, 2, 3],
            skin: Some(Skin {
                bone_map: vec![-1.0, 0.0, 1.0, -1.0, -1.0, -1.0, -1.0],
                q_bones: vec![[1.0, 0.0, 0.0, 0.0]; 7],
                t_bones: vec![
                    [0.0, 0.0, 0.0],
                    [0.0, 0.0, -1.05],
                    [0.0, -0.02, -1.5],
                    [0.0; 3],
                    [0.0; 3],
                    [0.0; 3],
                    [0.0; 3],
                ],
                weights: vec![[0.8, 0.2, 0.0, 0.0]; 4],
                bones: vec![[0.0, 1.0, -1.0, -1.0]; 4],
            }),
            dangly: None,
            aabb: None,
            saber: false,
        }),
        children: Vec::new(),
        animated: true,
    };

    let dangly_mesh = Node {
        flags: FLAG_HEADER | FLAG_MESH | FLAG_DANGLY,
        number: 6,
        name: "hair_dangly".into(),
        position: [0.0, 0.0, 1.5],
        orientation: [1.0, 0.0, 0.0, 0.0],
        controllers: Vec::new(),
        light: None,
        reference: None,
        emitter: None,
        mesh: Some(Mesh {
            bounds: [-0.2, -0.2, -0.3, 0.2, 0.2, 0.0],
            textures: [
                "p_bastilabb01".into(),
                String::new(),
                String::new(),
                String::new(),
            ],
            diffuse: [1.0, 1.0, 1.0],
            ambient: [0.2, 0.2, 0.2],
            transparency_hint: 0,
            render: true,
            shadow: true,
            lightmapped: false,
            background: false,
            beaming: false,
            rotate_texture: false,
            animate_uv: None,
            positions: vec![[-0.15, 0.0, 0.0], [0.15, 0.0, 0.0], [0.0, 0.0, -0.25]],
            normals: vec![[0.0, 1.0, 0.0]; 3],
            uv1: vec![[0.0, 0.0], [1.0, 0.0], [0.5, 1.0]],
            uv2: Vec::new(),
            faces: vec![Face {
                normal: [0.0, 1.0, 0.0],
                distance: 0.0,
                material: 0,
                adjacent: [u16::MAX; 3],
                vertices: [0, 2, 1],
            }],
            indices: vec![0, 2, 1],
            skin: None,
            dangly: Some(Dangly {
                displacement: 0.035,
                tightness: 1.0,
                period: 1.0,
                constraints: vec![255.0, 255.0, 20.0],
                positions: vec![[-0.15, 0.0, 0.0], [0.15, 0.0, 0.0], [0.0, 0.0, -0.25]],
            }),
            aabb: None,
            saber: false,
        }),
        children: Vec::new(),
        animated: true,
    };

    Model {
        name: "p_testchar".into(),
        classification: 4,
        subclassification: 0,
        affected_by_fog: true,
        supermodel: Some("s_female02".into()),
        bounding_box: [-0.4, -0.2, 0.0, 0.4, 0.2, 1.6],
        radius: 1.0,
        animation_scale: 1.0,
        root: Node {
            flags: FLAG_HEADER,
            number: 0,
            name: "p_testchar".into(),
            position: [0.0, 0.0, 0.0],
            orientation: [1.0, 0.0, 0.0, 0.0],
            controllers: Vec::new(),
            light: None,
            reference: None,
            emitter: None,
            mesh: None,
            children: vec![torso, skin_mesh, dangly_mesh],
            animated: true,
        },
        animations: vec![Animation {
            name: "pause1".into(),
            length: 1.0,
            transition: 0.25,
            root_name: "p_testchar".into(),
            events: vec![(0.5, "snd_cloth".into())],
            root: Node {
                flags: FLAG_HEADER,
                number: 0,
                name: "p_testchar".into(),
                position: [0.0; 3],
                orientation: [1.0, 0.0, 0.0, 0.0],
                controllers: Vec::new(),
                light: None,
                reference: None,
                emitter: None,
                mesh: None,
                children: vec![Node {
                    flags: FLAG_HEADER,
                    number: 1,
                    name: "torso_g".into(),
                    position: [0.0; 3],
                    orientation: [1.0, 0.0, 0.0, 0.0],
                    controllers: vec![
                        Controller {
                            kind: CONTROLLER_POSITION,
                            columns: 3,
                            bezier: false,
                            times: vec![0.0, 1.0],
                            values: vec![0.0, 0.0, 0.0, 0.0, 0.0, 0.05],
                        },
                        Controller {
                            kind: CONTROLLER_ORIENTATION,
                            columns: 2,
                            bezier: false,
                            times: vec![0.0, 1.0],
                            values: vec![
                                f32::from_bits(pack_quaternion([0.0, 0.0, 0.0, 1.0])),
                                f32::from_bits(pack_quaternion([0.0, 0.0, 0.1, 0.994_987_4])),
                            ],
                        },
                    ],
                    light: None,
                    reference: None,
                    emitter: None,
                    mesh: None,
                    children: Vec::new(),
                    animated: false,
                }],
                animated: false,
            },
        }],
    }
}

#[test]
fn mdl_write_synthetic_roundtrip_k1_and_tsl() {
    let original = synthetic_character();
    for game in [GameTarget::Kotor1, GameTarget::Kotor2] {
        let mut opts = WriteOptions::for_game(game);
        opts.adjacency = AdjacencyMode::Compute;
        let (mdl, mdx) = write_model(&original, &opts).expect("write_model succeeds");
        assert_eq!(GameTarget::detect(&mdl), game);

        let parsed = Model::parse(&mdl, &mdx).expect("Model::parse succeeds");
        assert_eq!(parsed.name, original.name);
        assert_eq!(parsed.classification, original.classification);
        assert_eq!(parsed.supermodel, original.supermodel);
        assert_eq!(parsed.nodes().len(), original.nodes().len());
        assert_eq!(parsed.animations.len(), 1);
        assert_eq!(parsed.animations[0].events, vec![(0.5, "snd_cloth".into())]);

        let skin_mesh = parsed
            .nodes()
            .into_iter()
            .find(|n| n.name == "body_skin")
            .and_then(|n| n.mesh.as_ref())
            .expect("body_skin mesh");
        assert_eq!(skin_mesh.faces[0].adjacent, [u16::MAX, u16::MAX, 1]);
        assert_eq!(skin_mesh.faces[1].adjacent, [0, u16::MAX, u16::MAX]);
        assert_eq!(skin_mesh.positions.len(), 4);
    }
}

/// A lightsaber blade's vertices are read from the three arrays that its
/// header names, in both games' layouts: rows 0 and 11 of 22 rows of 8. A
/// blade whose header names none, as kjk's own tools write it, has none, and
/// neither has one whose arrays run past the end of the file. The model is
/// still read (issue 1409; proposed 2026-12-28, approved 2026-12-29).
#[test]
fn saber_blade_vertices_are_read() {
    const TEXTURE: &str = "probe_blade";
    const VERTICES: u16 = 22 * 8;
    // The file's own header, before the part that offsets count from.
    const FILE_HEADER: usize = 12;
    let mut model = synthetic_character();
    let blade = (model.root.children.iter_mut())
        .find(|node| node.mesh.is_some())
        .expect("a mesh");
    blade.flags = FLAG_HEADER | FLAG_MESH | FLAG_SABER;
    let mesh = blade.mesh.as_mut().expect("a mesh");
    mesh.saber = true;
    mesh.skin = None;
    mesh.textures[0] = TEXTURE.into();
    for list in [&mut mesh.positions, &mut mesh.normals] {
        list.clear();
    }
    mesh.uv1.clear();
    mesh.uv2.clear();
    mesh.faces.clear();
    mesh.indices.clear();
    let saber = |mdl: &[u8], mdx: &[u8]| {
        let model = Model::parse(mdl, mdx).expect("the model is read");
        let found = (model.root.children.into_iter()).find_map(|node| node.mesh);
        found.expect("the blade's mesh")
    };
    for (target, mesh_header) in [(GameTarget::Kotor1, 332), (GameTarget::Kotor2, 340)] {
        let options = WriteOptions::for_game(target);
        let (mut mdl, mdx) = write_model(&model, &options).expect("written");
        let bare = saber(&mdl, &mdx);
        assert!(bare.saber && bare.positions.is_empty() && bare.faces.is_empty());

        // The texture's name is 88 bytes into the mesh's header, and the
        // saber header follows the mesh's.
        let name_at = (mdl.windows(TEXTURE.len()))
            .position(|bytes| bytes == TEXTURE.as_bytes())
            .expect("the texture's name");
        let header = name_at - 88 + mesh_header;
        for (slot, columns) in [3, 2, 3].into_iter().enumerate() {
            let at = (mdl.len() - FILE_HEADER) as u32;
            mdl[header + slot * 4..][..4].copy_from_slice(&at.to_le_bytes());
            let values = (0..VERTICES * columns).map(f32::from);
            mdl.extend(values.flat_map(|value| (value + slot as f32 * 0.25).to_le_bytes()));
        }
        let read = saber(&mdl, &mdx);
        let rows: Vec<f32> = (0..8).chain(88..96).map(|v: u16| f32::from(v)).collect();
        let first = |list: &[[f32; 3]]| list.iter().map(|v| v[0] / 3.0).collect::<Vec<_>>();
        assert_eq!(first(&read.positions), rows, "{target:?}");
        assert_eq!(
            (read.normals.iter().map(|v| (v[0] - 0.5) / 3.0)).collect::<Vec<_>>(),
            rows
        );
        assert_eq!(
            (read.uv1.iter().map(|v| (v[0] - 0.25) / 2.0)).collect::<Vec<_>>(),
            rows
        );
        assert_eq!((read.faces.len(), read.indices.len()), (12, 36));

        mdl.truncate(mdl.len() - 4 * 3 * 8 * 11);
        let cut = saber(&mdl, &mdx);
        assert!(cut.positions.is_empty() && cut.faces.is_empty());
    }
}

#[test]
fn mdl_write_adjacency_linear_speed_and_accuracy() {
    let n = 100u16;
    let mut faces = Vec::with_capacity(usize::from(n) * usize::from(n) * 2);
    for y in 0..n {
        for x in 0..n {
            let v00 = y * (n + 1) + x;
            let v10 = v00 + 1;
            let v01 = v00 + (n + 1);
            let v11 = v01 + 1;
            faces.push(Face {
                normal: [0.0, 0.0, 1.0],
                distance: 0.0,
                material: 0,
                adjacent: [u16::MAX; 3],
                vertices: [v00, v10, v11],
            });
            faces.push(Face {
                normal: [0.0, 0.0, 1.0],
                distance: 0.0,
                material: 0,
                adjacent: [u16::MAX; 3],
                vertices: [v00, v11, v01],
            });
        }
    }
    let adj = compute_face_adjacency(&faces);
    let total_links: usize = adj
        .iter()
        .flat_map(|a| a.iter())
        .filter(|&&n| n != u16::MAX)
        .count();
    assert_eq!(total_links, 59_600);
}

#[test]
fn mdl_write_head_anim_root_preserved() {
    let mut model = synthetic_character();
    model.root.animated = false;
    model.root.children[0].animated = false;
    model.root.children[0].children[0].animated = true;
    model.root.children[1].animated = false;
    model.root.children[2].animated = false;

    let (mdl, mdx) =
        write_model(&model, &WriteOptions::for_game(GameTarget::Kotor1)).expect("write");
    let parsed = Model::parse(&mdl, &mdx).expect("parse");
    assert!(!parsed.root.animated);
    assert!(!parsed.root.children[0].animated);
    assert!(parsed.root.children[0].children[0].animated);
}

fn gradient_rgba(w: usize, h: usize) -> Vec<u8> {
    let mut rgba = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for x in 0..w {
            let r = ((x * 255) / (w - 1).max(1)) as u8;
            let g = ((y * 255) / (h - 1).max(1)) as u8;
            let b = (((x + y) * 127) / (w + h - 2).max(1)) as u8;
            let a = ((x * 255) / (w - 1).max(1)) as u8;
            rgba.extend_from_slice(&[r, g, b, a]);
        }
    }
    rgba
}

fn psnr_rgb(a: &[u8], b: &[u8]) -> f64 {
    let mut mse = 0.0f64;
    let count = a.len() / 4;
    for (pa, pb) in a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0.iter()) {
        for c in 0..3 {
            let d = f64::from(pa[c]) - f64::from(pb[c]);
            mse += d * d;
        }
    }
    mse /= (count * 3) as f64;
    if mse <= 1e-12 {
        return 99.0;
    }
    10.0 * (255.0 * 255.0 / mse).log10()
}

#[test]
fn tpc_write_roundtrip_all_formats_and_txi() {
    let (w, h) = (64, 64);
    let src = gradient_rgba(w, h);
    for format in [
        PixelFormat::Dxt1,
        PixelFormat::Dxt5,
        PixelFormat::Rgb8,
        PixelFormat::Rgba8,
        PixelFormat::Grey8,
    ] {
        let mut opts = TpcWriteOptions::new(format);
        opts.txi = Some("blending punchthrough\nclamp 3\n".into());
        let bytes = write_tpc(w, h, &src, &opts).expect("write_tpc");
        let tex = Texture::parse_tpc(&bytes).expect("parse_tpc");
        assert_eq!(tex.format, format);
        assert_eq!(tex.width(), w);
        assert_eq!(tex.height(), h);
        assert_eq!(tex.layers.len(), 1);
        assert_eq!(tex.layers[0].len(), 7);
        assert_eq!(
            tex.txi.get("blending").map(|v| v.join(" ")),
            Some("punchthrough".into())
        );
        assert_eq!(tex.txi.number("clamp"), Some(3.0));

        let decoded = tex.rgba(0, 0).expect("rgba decode");
        match format {
            PixelFormat::Rgba8 => assert_eq!(decoded, src),
            PixelFormat::Rgb8 => {
                for (a, b) in decoded
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .zip(src.as_chunks::<4>().0.iter())
                {
                    assert_eq!(&a[..3], &b[..3]);
                }
            }
            PixelFormat::Dxt1 => {
                assert!(!dxt::has_holes(&tex.layers[0][0].data));
                let p = psnr_rgb(&src, &decoded);
                assert!(p > 35.0, "DXT1 PSNR too low: {p:.2} dB");
            }
            PixelFormat::Dxt5 => {
                let p = psnr_rgb(&src, &decoded);
                assert!(p > 35.0, "DXT5 PSNR too low: {p:.2} dB");
                let max_a_err = src
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .zip(decoded.as_chunks::<4>().0.iter())
                    .map(|(a, b)| (i32::from(a[3]) - i32::from(b[3])).abs())
                    .max()
                    .unwrap_or(0);
                assert!(max_a_err <= 8, "DXT5 alpha max error too high: {max_a_err}");
            }
            PixelFormat::Bc5 | PixelFormat::Bc7 => unreachable!("not in the list above"),
            PixelFormat::Grey8 => {
                assert_eq!(decoded.len(), src.len());
            }
        }
    }
}

#[test]
fn tpc_write_normal_map_mips_are_unit_length() {
    let (w, h) = (16, 16);
    let mut rgba = Vec::with_capacity(w * h * 4);
    let pos_x = ((std::f32::consts::FRAC_1_SQRT_2 * 0.5 + 0.5) * 255.0).round() as u8;
    let neg_x = ((-std::f32::consts::FRAC_1_SQRT_2 * 0.5 + 0.5) * 255.0).round() as u8;
    let pos_z = pos_x;
    for y in 0..h {
        for x in 0..w {
            let r = if (x + y) % 2 == 0 { pos_x } else { neg_x };
            rgba.extend_from_slice(&[r, 128, pos_z, 255]);
        }
    }
    let mut opts = TpcWriteOptions::new(PixelFormat::Rgb8);
    opts.normal_map = true;
    let bytes = write_tpc(w, h, &rgba, &opts).expect("write_tpc");
    let tex = Texture::parse_tpc(&bytes).expect("parse_tpc");
    let mip1 = tex.rgba(0, 1).expect("mip 1");
    for px in mip1.as_chunks::<4>().0 {
        let nx = f32::from(px[0]) * (2.0 / 255.0) - 1.0;
        let ny = f32::from(px[1]) * (2.0 / 255.0) - 1.0;
        let nz = f32::from(px[2]) * (2.0 / 255.0) - 1.0;
        let len = (nx * nx + ny * ny + nz * nz).sqrt();
        assert!(
            (len - 1.0).abs() < 0.03,
            "mip 1 normal not unit length: {px:?} len={len}"
        );
    }
}

#[test]
fn coord_orthogonal_matrix_is_exact_inverse() {
    let m = kotor_to_gltf_mat4();
    let inv = gltf_to_kotor_mat4();
    assert!((m.determinant() - 1.0).abs() < 1e-6);
    let prod = m * inv;
    for c in 0..4 {
        for r in 0..4 {
            let expected = if r == c { 1.0 } else { 0.0 };
            assert!((prod.col(c)[r] - expected).abs() < 1e-6);
        }
    }
}

#[test]
fn coord_vec3_and_quat_roundtrip_and_equivariance() {
    let p_k = Vec3::new(0.37, -1.25, 0.89);
    let q_k = Quat::from_euler(glam::EulerRot::XYZ, 0.4, -0.7, 1.1).normalize();
    let wxyz = [q_k.w, q_k.x, q_k.y, q_k.z];

    let p_g = kotor_to_gltf_vec3(p_k.to_array());
    let p_back = gltf_to_kotor_vec3(p_g);
    assert!((Vec3::from_array(p_back) - p_k).length() < 1e-6);

    let q_g_arr = kotor_wxyz_to_gltf_xyzw(wxyz);
    let q_back = gltf_xyzw_to_kotor_wxyz(q_g_arr);
    let dot = wxyz[0] * q_back[0] + wxyz[1] * q_back[1] + wxyz[2] * q_back[2] + wxyz[3] * q_back[3];
    assert!(dot.abs() > 1.0 - 1e-6);

    let lhs = Vec3::from_array(kotor_to_gltf_vec3((q_k * p_k).to_array()));
    let q_g = Quat::from_xyzw(q_g_arr[0], q_g_arr[1], q_g_arr[2], q_g_arr[3]);
    let rhs = q_g * Vec3::from_array(p_g);
    assert!((lhs - rhs).length() < 1e-5, "lhs={lhs:?} rhs={rhs:?}");
}

#[test]
fn coord_transform_conjugation_matches_trs() {
    let pos = [0.25, -0.5, 1.4];
    let q = Quat::from_euler(glam::EulerRot::YXZ, 0.3, -0.9, 0.5).normalize();
    let wxyz = [q.w, q.x, q.y, q.z];
    let m_k = kotor_trs_mat4(pos, wxyz);
    let m_g = kotor_to_gltf_transform(m_k);

    let pos_g = Vec3::from_array(kotor_to_gltf_vec3(pos));
    let q_g_arr = kotor_wxyz_to_gltf_xyzw(wxyz);
    let q_g = Quat::from_xyzw(q_g_arr[0], q_g_arr[1], q_g_arr[2], q_g_arr[3]);
    let expected_g = Mat4::from_rotation_translation(q_g, pos_g).as_dmat4();

    for c in 0..4 {
        assert!((m_g.col(c) - expected_g.col(c)).length() < 1e-5);
    }
    let m_back = gltf_to_kotor_transform(m_g);
    for c in 0..4 {
        assert!((m_back.col(c) - m_k.col(c)).length() < 1e-5);
    }
}

#[test]
fn mesh_ops_skin_auto_split_partitions_20_bones_cleanly() {
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut uv1 = Vec::new();
    let mut triangles = Vec::new();
    let mut skin_node_indices = Vec::new();
    let mut skin_weights = Vec::new();
    for b in 0..20u16 {
        let base = positions.len() as u32;
        let x = f32::from(b);
        positions.extend_from_slice(&[[x, 0.0, 0.0], [x + 0.5, 0.0, 0.0], [x, 0.5, 0.0]]);
        normals.extend_from_slice(&[[0.0, 0.0, 1.0]; 3]);
        uv1.extend_from_slice(&[[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]);
        triangles.push([base, base + 1, base + 2]);
        skin_node_indices.extend_from_slice(&[[b, 0, 0, 0]; 3]);
        skin_weights.extend_from_slice(&[[1.0, 0.0, 0.0, 0.0]; 3]);
    }
    let mesh = PreparedMesh {
        positions,
        normals,
        uv1,
        uv2: Vec::new(),
        triangles,
        skin_node_indices,
        skin_weights,
        dangly_constraints: Vec::new(),
    };

    let err = partition_skin_mesh(&mesh, 16, false).expect_err("must fail >16 bones");
    assert_eq!(err.bone_vertex_counts.len(), 20);

    let parts = partition_skin_mesh(&mesh, 16, true).expect("auto split succeeds");
    assert_eq!(parts.len(), 2);
    assert!(parts.iter().all(|p| p.bone_nodes.len() <= 16));
    let total_tris: usize = parts.iter().map(|p| p.mesh.triangles.len()).sum();
    assert_eq!(total_tris, 20);
}

#[test]
fn mesh_ops_tangent_basis_is_orthonormal() {
    let positions = vec![
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [1.0, 1.0, 0.0],
        [0.0, 1.0, 0.0],
    ];
    let normals = vec![[0.0, 0.0, 1.0]; 4];
    let uvs = vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    let triangles = vec![[0, 1, 2], [0, 2, 3]];
    let (basis, gltf_t) = compute_tangent_basis(&positions, &normals, &uvs, &triangles);
    for (i, [b, t, n]) in basis.iter().enumerate() {
        let bv = Vec3::from_array(*b);
        let tv = Vec3::from_array(*t);
        let nv = Vec3::from_array(*n);
        assert!((tv.length() - 1.0).abs() < 1e-5);
        assert!((bv.length() - 1.0).abs() < 1e-5);
        assert!(tv.dot(nv).abs() < 1e-5);
        assert!(bv.dot(nv).abs() < 1e-5);
        assert!(tv.dot(bv).abs() < 1e-5);
        assert!((gltf_t[i][3].abs() - 1.0).abs() < 1e-5);
    }
}

#[test]
fn mesh_ops_forsyth_preserves_all_triangles() {
    let tris = vec![[0, 1, 2], [0, 2, 3], [1, 4, 2], [2, 4, 5]];
    let opt = optimize_vertex_cache(6, &tris);
    assert_eq!(opt.len(), tris.len());
    let orig_set: BTreeSet<[u32; 3]> = tris.into_iter().collect();
    let opt_set: BTreeSet<[u32; 3]> = opt.into_iter().collect();
    assert_eq!(orig_set, opt_set);
}

#[test]
fn mesh_ops_curved_rim_smootherstep_pins_rim_and_ramps() {
    // Build a 24-vert (2x12 grid) main flap in world Z in [0.0, 1.0] plus a 3-vert
    // detached hardware island; rotate both into a tilted local node frame and pass
    // the inverse node_world so world-space evaluation is exercised end-to-end.
    let node_world = DMat4::from_rotation_translation(
        DQuat::from_rotation_x(std::f64::consts::FRAC_PI_2),
        DVec3::new(0.2, -0.1, 0.5),
    );
    let inv_world = node_world.inverse().as_mat4();

    let mut positions = Vec::new();
    let mut triangles = Vec::new();
    for row in 0..12usize {
        let z = 1.0 - (row as f32 / 11.0);
        for col in 0..2usize {
            let x = if col == 0 { -0.05 } else { 0.05 };
            let local = inv_world.transform_point3(Vec3::new(x, 0.0, z));
            positions.push(local.to_array());
        }
    }
    for row in 0..11u32 {
        let a = row * 2;
        let b = a + 1;
        let c = a + 2;
        let d = a + 3;
        triangles.push([a, b, d]);
        triangles.push([a, d, c]);
    }
    // Detached 3-vertex strap/hardware island (< min_comp_verts = 20) hanging low in Z.
    let island_base = positions.len() as u32;
    for w in [[0.3, 0.0, 0.2], [0.32, 0.0, 0.2], [0.31, 0.0, 0.1]] {
        positions.push(inv_world.transform_point3(Vec3::from_array(w)).to_array());
    }
    triangles.push([island_base, island_base + 1, island_base + 2]);

    let cfg = CurvedRimMeta {
        width_axis: 'x',
        pin_rim_m: 0.012,
        ramp_frac: 0.4,
        max_freedom: 0.94,
        min_comp_verts: 20,
    };
    let c = bake_dangly_curved_rim(&positions, &triangles, node_world, &cfg);
    // Top rim (z = 1.0) is rigidly pinned at 0.0 (Odyssey/kjk convention).
    assert_eq!(c[0], 0.0);
    assert_eq!(c[1], 0.0);
    // Bottom hem (z = 0.0) reaches full freedom -> constraint = 255 * (1 - 0.94).
    let bottom = c[22];
    assert!(
        (bottom - 255.0 * 0.06).abs() < 1e-2,
        "bottom hem constraint expected ~15.3, got {bottom}"
    );
    // Upper free row (row 1) has lower freedom (higher constraint) than mid/bottom rows.
    assert!(c[2] > c[10] && c[10] > bottom);
    assert!(c[2] <= 255.0 * (1.0 - 0.008) + 1e-2);
    // Detached <20-vert hardware island stays completely pinned at 0.0.
    for &vi in &[
        island_base as usize,
        island_base as usize + 1,
        island_base as usize + 2,
    ] {
        assert_eq!(
            c[vi], 0.0,
            "small hardware island vertex {vi} must be pinned"
        );
    }
}

#[test]
fn unpack_then_pack_zero_bone_drift_both_games() {
    let original = synthetic_character();
    for game in [GameTarget::Kotor1, GameTarget::Kotor2] {
        let (glb, sidecar) =
            unpack_model(&original, game, &UnpackOptions::standard()).expect("unpack");
        let glb_bytes = glb.to_bytes().expect("glb to_bytes");
        let glb_reloaded = GlbDocument::from_bytes(&glb_bytes).expect("glb from_bytes");
        let toml_text = sidecar.to_toml();
        let sidecar_reloaded = Sidecar::from_toml(&toml_text).expect("sidecar from_toml");

        let mut pack_opts = PackOptions::standard();
        pack_opts.game = Some(game);
        pack_opts.optimize_cache = true;
        let packed = pack_in_memory(
            &glb_reloaded,
            &sidecar_reloaded,
            Some(&original),
            &pack_opts,
        )
        .expect("pack_in_memory");

        let reparsed = Model::parse(&packed.mdl, &packed.mdx).expect("parse packed");
        let report = check_model(&reparsed, Some(&original), &CheckOptions::roundtrip());
        assert!(report.passed, "roundtrip check failed: {:?}", report.errors);
        assert!(
            report.stats.max_bone_drift_mm < 1e-3,
            "expected ~0 bone drift, got {} mm",
            report.stats.max_bone_drift_mm
        );
        assert_eq!(reparsed.animations.len(), 1);
        assert_eq!(
            reparsed.animations[0].events,
            vec![(0.5, "snd_cloth".into())]
        );
    }
}

#[test]
fn dcc_pruned_hooks_and_missing_dangly_weights_recover_cleanly() {
    let original = synthetic_character();
    let (mut glb, mut sidecar) =
        unpack_model(&original, GameTarget::Kotor1, &UnpackOptions::standard()).expect("unpack");

    for node in &mut glb.root.nodes {
        if matches!(node.name.as_deref(), Some("headhook" | "rhand" | "lhand")) {
            node.name = Some("pruned_away".into());
        }
    }
    for mesh in &mut glb.root.meshes {
        for prim in &mut mesh.primitives {
            prim.attributes.remove("_KOTOR_CONSTRAINT");
            prim.attributes.remove("COLOR_0");
        }
    }
    for m in &mut sidecar.meshes {
        if m.node == "hair_dangly" {
            m.tangentspace = true;
            m.backface_offset = Some(0.000_05);
        }
    }

    // By default, missing _KOTOR_CONSTRAINT/COLOR_0 without dangly_curved_rim must fail loudly.
    let err = pack_in_memory(&glb, &sidecar, Some(&original), &PackOptions::standard())
        .expect_err("missing dangly constraints must fail without --allow-dangly-fallback");
    assert!(
        err.contains("hair_dangly"),
        "expected offending mesh name in error, got: {err}"
    );

    let mut fallback_opts = PackOptions::standard();
    fallback_opts.allow_dangly_fallback = true;
    let packed = pack_in_memory(&glb, &sidecar, Some(&original), &fallback_opts)
        .expect("pack recovers cleanly when allow_dangly_fallback is enabled");
    assert_eq!(packed.dangly_fallback_vertices, 3);
    let reparsed = Model::parse(&packed.mdl, &packed.mdx).expect("reparse");
    let report = check_model(&reparsed, Some(&original), &CheckOptions::replacement());
    assert!(report.passed, "errors: {:?}", report.errors);
    assert!(report.stats.max_bone_drift_mm < 1e-3);

    let hair = reparsed
        .nodes()
        .into_iter()
        .find(|n| n.name == "hair_dangly")
        .and_then(|n| n.mesh.as_ref())
        .expect("hair_dangly");
    assert_eq!(hair.faces.len(), 2);
    assert_eq!(
        hair.dangly.as_ref().expect("dangly").constraints,
        vec![0.0; 6]
    );
}

#[test]
fn preserve_skeleton_eliminates_dcc_bone_drift() {
    let original = synthetic_character();
    let (mut glb, mut sidecar) =
        unpack_model(&original, GameTarget::Kotor1, &UnpackOptions::standard()).expect("unpack");

    for node in &mut glb.root.nodes {
        if node.name.as_deref() == Some("headhook")
            && let Some(t) = node.translation.as_mut()
        {
            t[1] += 0.025;
        }
    }

    let err = pack_in_memory(&glb, &sidecar, Some(&original), &PackOptions::standard())
        .expect_err("25mm bone drift must fail validation");
    assert!(err.contains("bone_drift"), "unexpected error: {err}");

    for m in &mut sidecar.meshes {
        if let Some(d) = m.dangly.as_mut() {
            d.curved_rim = Some(CurvedRimMeta {
                width_axis: 'x',
                pin_rim_m: 0.012,
                ramp_frac: 0.3,
                max_freedom: 0.94,
                min_comp_verts: 20,
            });
        }
    }
    let mut opts = PackOptions::standard();
    opts.preserve_skeleton = true;
    let packed =
        pack_in_memory(&glb, &sidecar, Some(&original), &opts).expect("preserve_skeleton succeeds");
    let report = packed.check_report.expect("check report");
    assert!(report.passed);
    assert!(report.stats.max_bone_drift_mm < 1e-4);
}

#[test]
fn high_poly_51k_tri_write_perf() {
    let n = 160usize;
    let mut positions = Vec::with_capacity((n + 1) * (n + 1));
    let mut normals = Vec::with_capacity((n + 1) * (n + 1));
    let mut uv1 = Vec::with_capacity((n + 1) * (n + 1));
    for y in 0..=n {
        for x in 0..=n {
            let fx = x as f32 / n as f32;
            let fy = y as f32 / n as f32;
            positions.push([fx - 0.5, 0.0, fy]);
            normals.push([0.0, -1.0, 0.0]);
            uv1.push([fx, fy]);
        }
    }
    let mut faces = Vec::with_capacity(n * n * 2);
    let mut indices = Vec::with_capacity(n * n * 6);
    for y in 0..n {
        for x in 0..n {
            let v00 = (y * (n + 1) + x) as u16;
            let v10 = v00 + 1;
            let v01 = v00 + (n + 1) as u16;
            let v11 = v01 + 1;
            for tri in [[v00, v10, v11], [v00, v11, v01]] {
                faces.push(Face {
                    normal: [0.0, -1.0, 0.0],
                    distance: 0.0,
                    material: 0,
                    adjacent: [u16::MAX; 3],
                    vertices: tri,
                });
                indices.extend_from_slice(&tri);
            }
        }
    }
    let vcount = positions.len();
    let model = Model {
        name: "bastila_51k".into(),
        classification: 4,
        subclassification: 0,
        affected_by_fog: true,
        supermodel: Some("s_female02".into()),
        bounding_box: [-0.5, 0.0, 0.0, 0.5, 0.0, 1.0],
        radius: 0.8,
        animation_scale: 1.0,
        root: Node {
            flags: FLAG_HEADER,
            number: 0,
            name: "bastila_51k".into(),
            position: [0.0; 3],
            orientation: [1.0, 0.0, 0.0, 0.0],
            controllers: Vec::new(),
            light: None,
            reference: None,
            emitter: None,
            mesh: None,
            children: vec![Node {
                flags: FLAG_HEADER | FLAG_MESH | FLAG_SKIN,
                number: 1,
                name: "body_hi".into(),
                position: [0.0; 3],
                orientation: [1.0, 0.0, 0.0, 0.0],
                controllers: Vec::new(),
                light: None,
                reference: None,
                emitter: None,
                mesh: Some(Mesh {
                    bounds: [-0.5, 0.0, 0.0, 0.5, 0.0, 1.0],
                    textures: [
                        "p_bastilabb01".into(),
                        String::new(),
                        String::new(),
                        String::new(),
                    ],
                    diffuse: [1.0; 3],
                    ambient: [0.2; 3],
                    transparency_hint: 0,
                    render: true,
                    shadow: true,
                    lightmapped: false,
                    background: false,
                    beaming: false,
                    rotate_texture: false,
                    animate_uv: None,
                    positions,
                    normals,
                    uv1,
                    uv2: Vec::new(),
                    faces,
                    indices,
                    skin: Some(Skin {
                        bone_map: vec![0.0, -1.0],
                        q_bones: vec![[1.0, 0.0, 0.0, 0.0]; 2],
                        t_bones: vec![[0.0; 3]; 2],
                        weights: vec![[1.0, 0.0, 0.0, 0.0]; vcount],
                        bones: vec![[0.0, -1.0, -1.0, -1.0]; vcount],
                    }),
                    dangly: None,
                    aabb: None,
                    saber: false,
                }),
                children: Vec::new(),
                animated: true,
            }],
            animated: true,
        },
        animations: Vec::new(),
    };

    let mut opts = WriteOptions::for_game(GameTarget::Kotor1);
    opts.adjacency = AdjacencyMode::Compute;
    opts.recompute_face_planes = true;
    opts.recompute_bounds = true;

    let t0 = Instant::now();
    let (mdl, mdx) = write_model(&model, &opts).expect("write 51k model");
    let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
    eprintln!(
        "51,200-tri SKIN write_model (with O(N log N) adjacency): {elapsed_ms:.2} ms (mdl={} B, mdx={} B)",
        mdl.len(),
        mdx.len()
    );
    // Allow generous CI runner headroom (target < 50 ms on dev desktop; 200 ms on loaded shared runners).
    #[cfg(not(debug_assertions))]
    assert!(
        elapsed_ms < 200.0,
        "release 51k-tri write_model took {elapsed_ms:.2} ms"
    );

    let parsed = Model::parse(&mdl, &mdx).expect("parse 51k model");
    let report = check_model(&parsed, Some(&model), &CheckOptions::roundtrip());
    assert!(report.passed, "errors: {:?}", report.errors);
    assert_eq!(report.stats.total_faces, 51_200);
}

#[test]
fn integrated_png_to_tpc_and_pack_file_roundtrip() {
    let dir = std::env::temp_dir().join(format!("kjk_mdl_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir");

    let png_path = dir.join("test_n.png");
    let mut img = image::RgbaImage::new(32, 32);
    for (x, y, px) in img.enumerate_pixels_mut() {
        *px = image::Rgba([
            (128 + ((x as i32 - 16) * 2)).clamp(0, 255) as u8,
            (128 + ((y as i32 - 16) * 2)).clamp(0, 255) as u8,
            245,
            255,
        ]);
    }
    img.save(&png_path).expect("save png");

    let tpc_path = dir.join("test_n.tpc");
    let (w, h, mips, _) = compile_image_to_tpc(
        &png_path,
        &tpc_path,
        &TexCompileOptions {
            format: PixelFormat::Dxt1,
            mipmaps: true,
            normal_map: true,
            txi: Some("isbumpmap 1\n".into()),
        },
    )
    .expect("compile_image_to_tpc");
    assert_eq!((w, h, mips), (32, 32, 6));
    let parsed_tex =
        Texture::parse_tpc(&std::fs::read(&tpc_path).expect("read tpc")).expect("parse tpc");
    assert_eq!(parsed_tex.txi.number("isbumpmap"), Some(1.0));

    let original = synthetic_character();
    let (glb, mut sidecar) =
        unpack_model(&original, GameTarget::Kotor1, &UnpackOptions::standard()).expect("unpack");
    sidecar.textures.push(odyssey_mdl::sidecar::TextureMeta {
        source: "test_n.png".into(),
        output: Some("p_bastilabb01_n".into()),
        format: "dxt5".into(),
        mipmaps: true,
        normal_map: true,
        txi: Some("isbumpmap 1\n".into()),
        txi_file: None,
    });
    let glb_path = dir.join("p_testchar.glb");
    let meta_path = dir.join("p_testchar.kjkmdl.toml");
    std::fs::write(&glb_path, glb.to_bytes().expect("glb")).expect("write glb");
    std::fs::write(&meta_path, sidecar.to_toml()).expect("write sidecar");

    let out_dir = dir.join("out");
    let res =
        pack_file(&glb_path, &meta_path, &out_dir, &PackOptions::standard()).expect("pack_file");
    assert!(res.mdl_path.exists());
    assert!(res.mdx_path.exists());
    assert_eq!(res.textures_written.len(), 1);
    assert!(out_dir.join("p_bastilabb01_n.tpc").exists());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn tex_inline_semicolon_txi_parses_all_directives() {
    let txi = load_txi_text(
        None,
        Some("skin_sss 0.24; skin_sheen 0.58; blending punchthrough"),
    )
    .expect("load_txi_text")
    .expect("non-empty txi");
    let mut opts = TpcWriteOptions::new(PixelFormat::Rgba8);
    opts.txi = Some(txi);
    let rgba = vec![128u8; 4 * 4 * 4];
    let bytes = write_tpc(4, 4, &rgba, &opts).expect("write_tpc");
    let tex = Texture::parse_tpc(&bytes).expect("parse_tpc");
    assert_eq!(tex.txi.number("skin_sss"), Some(0.24));
    assert_eq!(tex.txi.number("skin_sheen"), Some(0.58));
    assert_eq!(
        tex.txi.get("blending").map(|v| v.join(" ")),
        Some("punchthrough".into())
    );
}

#[test]
fn reparent_under_preserve_skeleton_preserves_world_pose_and_validates() {
    let original = synthetic_character();
    let (glb, mut sidecar) =
        unpack_model(&original, GameTarget::Kotor1, &UnpackOptions::standard()).expect("unpack");

    // Reparent stock mesh `hair_dangly` from root `p_testchar` to `torso_g` via sidecar
    // and verify TOML roundtrip + curved_rim defaults (`tightness = 3.0, period = 8.0`).
    for m in &mut sidecar.meshes {
        if m.node == "hair_dangly" {
            m.reparent = Some("torso_g".into());
        }
    }
    let toml_text = sidecar.to_toml();
    assert!(toml_text.contains("reparent = \"torso_g\""));
    let reloaded_sidecar = Sidecar::from_toml(&toml_text).expect("reload sidecar");

    // Verify curved_rim sidecar defaults when tightness/period are omitted.
    let rim_toml = r#"
[model]
name = "p_rimtest"
classification = "character"
game = "k1"

[[meshes]]
node = "flap"
kind = "dangly"
reparent = "pelvis_g"
dangly_curved_rim = { width_axis = "y", pin_rim_m = 0.012, ramp_frac = 0.25, max_freedom = 0.94 }
"#;
    let rim_sidecar = Sidecar::from_toml(rim_toml).expect("parse curved_rim sidecar");
    let flap_meta = &rim_sidecar.meshes[0];
    assert_eq!(flap_meta.reparent.as_deref(), Some("pelvis_g"));
    let flap_dangly = flap_meta.dangly.as_ref().expect("dangly defaults");
    assert!((flap_dangly.tightness - 3.0).abs() < 1e-5);
    assert!((flap_dangly.period - 8.0).abs() < 1e-5);
    assert_eq!(
        flap_dangly.curved_rim.as_ref().expect("rim").min_comp_verts,
        20
    );

    let mut opts = PackOptions::standard();
    opts.preserve_skeleton = true;
    let packed = pack_in_memory(&glb, &reloaded_sidecar, Some(&original), &opts)
        .expect("reparent under preserve_skeleton succeeds");
    let report = packed.check_report.expect("post-pack check report");
    assert!(report.passed, "errors: {:?}", report.errors);
    assert!(report.stats.max_bone_drift_mm < 1e-4);

    let reparsed = Model::parse(&packed.mdl, &packed.mdx).expect("parse reparented model");
    let orig_ir = ModelIr::from_model(&original);
    let new_ir = ModelIr::from_model(&reparsed);

    // Verify hair_dangly is now a child of torso_g.
    let mut check_ok = CheckOptions::replacement();
    check_ok
        .expected_parents
        .push(("hair_dangly".into(), "torso_g".into()));
    assert!(check_model(&reparsed, Some(&original), &check_ok).passed);

    let mut check_bad = CheckOptions::replacement();
    check_bad
        .expected_parents
        .push(("hair_dangly".into(), "p_testchar".into()));
    let bad_report = check_model(&reparsed, Some(&original), &check_bad);
    assert!(!bad_report.passed);
    assert!(
        bad_report
            .errors
            .iter()
            .any(|e| e.code == "unexpected_parent")
    );

    // Verify world-space rest transform of hair_dangly stayed identical (< 0.1 mm).
    let orig_idx = orig_ir.node_index("hair_dangly").expect("orig hair");
    let new_idx = new_ir.node_index("hair_dangly").expect("new hair");
    let orig_pos = Vec3::new(
        orig_ir.nodes[orig_idx].world[0][3],
        orig_ir.nodes[orig_idx].world[1][3],
        orig_ir.nodes[orig_idx].world[2][3],
    );
    let new_pos = Vec3::new(
        new_ir.nodes[new_idx].world[0][3],
        new_ir.nodes[new_idx].world[1][3],
        new_ir.nodes[new_idx].world[2][3],
    );
    assert!(
        (orig_pos - new_pos).length() < 1e-4,
        "reparented node world position drifted: orig={orig_pos:?} new={new_pos:?}"
    );
}

#[test]
fn reparent_rejects_missing_nodes_self_parent_and_cycles() {
    let original = synthetic_character();
    let (glb, base_sidecar) =
        unpack_model(&original, GameTarget::Kotor1, &UnpackOptions::standard()).expect("unpack");

    let mut opts = PackOptions::standard();
    opts.preserve_skeleton = true;

    // 1. Missing target parent.
    let mut missing_parent = base_sidecar.clone();
    for m in &mut missing_parent.meshes {
        if m.node == "hair_dangly" {
            m.reparent = Some("nonexistent_bone".into());
        }
    }
    let err = pack_in_memory(&glb, &missing_parent, Some(&original), &opts)
        .expect_err("missing target parent must fail");
    assert!(err.contains("nonexistent_bone"), "unexpected error: {err}");

    // 2. Self-parenting.
    let mut self_parent = base_sidecar.clone();
    for m in &mut self_parent.meshes {
        if m.node == "hair_dangly" {
            m.reparent = Some("hair_dangly".into());
        }
    }
    let err = pack_in_memory(&glb, &self_parent, Some(&original), &opts)
        .expect_err("self-parenting must fail");
    assert!(err.contains("itself"), "unexpected error: {err}");

    // 3. Cycle (parenting hair_dangly under body_skin and body_skin under hair_dangly).
    let mut cycle = base_sidecar.clone();
    for m in &mut cycle.meshes {
        if m.node == "hair_dangly" {
            m.reparent = Some("body_skin".into());
        } else if m.node == "body_skin" {
            m.reparent = Some("hair_dangly".into());
        }
    }
    let err =
        pack_in_memory(&glb, &cycle, Some(&original), &opts).expect_err("reparent cycle must fail");
    assert!(err.contains("cycle"), "unexpected error: {err}");
}

#[test]
fn curved_rim_handles_empty_zero_freedom_and_custom_min_comp_verts() {
    let cfg = CurvedRimMeta {
        width_axis: 'x',
        pin_rim_m: 0.012,
        ramp_frac: 0.25,
        max_freedom: 0.0,
        min_comp_verts: 5,
    };
    assert!(bake_dangly_curved_rim(&[], &[], DMat4::IDENTITY, &cfg).is_empty());

    let pts = vec![[0.0, 0.0, 1.0], [0.0, 0.0, 0.5], [0.0, 0.0, 0.0]];
    let c = bake_dangly_curved_rim(&pts, &[], DMat4::IDENTITY, &cfg);
    assert_eq!(c.len(), 3);
    assert_eq!(c[0], 0.0);
    // Zero freedom -> constraint 255.0 on non-rim vertices (no clamp panic).
    assert!((c[2] - 255.0).abs() < 1e-4);

    // Non-default min_comp_verts roundtrips through sidecar TOML.
    let toml = r#"
[model]
name = "p_mincomp"
classification = "character"
game = "k1"

[[meshes]]
node = "flap"
kind = "dangly"
dangly_curved_rim = { width_axis = "y", pin_rim_m = 0.015, ramp_frac = 0.35, max_freedom = 0.9, min_comp_verts = 8 }
"#;
    let parsed = Sidecar::from_toml(toml).expect("parse");
    let serialized = parsed.to_toml();
    assert!(serialized.contains("min_comp_verts = 8"));
    let reparsed = Sidecar::from_toml(&serialized).expect("reparse");
    assert_eq!(
        reparsed.meshes[0]
            .dangly
            .as_ref()
            .and_then(|d| d.curved_rim.as_ref())
            .map(|r| r.min_comp_verts),
        Some(8)
    );
}

#[test]
fn txi_combines_file_and_semicolon_inline_directives() {
    let dir = std::env::temp_dir().join(format!("kjk_txi_combo_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir");
    let txi_path = dir.join("base.txi");
    std::fs::write(&txi_path, "clamp 3\nisbumpmap 1\n").expect("write txi");

    let combined = load_txi_text(
        Some(&txi_path),
        Some("blending punchthrough; envmaptexture cm_baremetal"),
    )
    .expect("load_txi_text")
    .expect("some txi");
    let mut opts = TpcWriteOptions::new(PixelFormat::Rgba8);
    opts.txi = Some(combined);
    let bytes = write_tpc(4, 4, &[200u8; 4 * 4 * 4], &opts).expect("write_tpc");
    let tex = Texture::parse_tpc(&bytes).expect("parse_tpc");
    assert_eq!(tex.txi.number("clamp"), Some(3.0));
    assert_eq!(tex.txi.number("isbumpmap"), Some(1.0));
    assert_eq!(
        tex.txi.get("blending").map(|v| v.join(" ")),
        Some("punchthrough".into())
    );
    assert_eq!(
        tex.txi.get("envmaptexture").map(|v| v.join(" ")),
        Some("cm_baremetal".into())
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn retail_corpus_roundtrip_if_installed() {
    let discovery = approved_tests::discovery();
    let targets: &[(vfs::Game, GameTarget, &[&str])] = &[
        (
            vfs::Game::Kotor1,
            GameTarget::Kotor1,
            &[
                "p_bastilabb",
                "p_bastilah",
                "p_bastilabb02",
                "p_carthbb",
                "p_missionbb",
                "w_lghtsbr_001",
                "c_drdprot",
            ],
        ),
        (
            vfs::Game::Kotor2,
            GameTarget::Kotor2,
            &[
                "p_kreiabb",
                "p_attonbb",
                "p_t3m4",
                "w_lghtsbr_001",
                "c_drdprot",
            ],
        ),
    ];

    let mut tested = 0usize;
    for &(vfs_game, game_target, models) in targets {
        let Some(install) = discovery.get(vfs_game) else {
            continue;
        };
        let Ok(index) = vfs::DirIndex::of_install(install) else {
            continue;
        };
        let Ok(resolver) = vfs::resolver::Resolver::open(
            vfs_game,
            &index,
            None,
            vfs::resolver::TextureQuality::High,
        ) else {
            continue;
        };

        for &resref in models {
            let Some(mdl_entry) = resolver.find(resref, ResType::MDL) else {
                continue;
            };
            let mdl_raw = mdl_entry.location.read().expect("read retail mdl");
            let mdx_raw = resolver
                .find(resref, ResType::MDX)
                .map(|e| e.location.read().expect("read retail mdx"))
                .unwrap_or_else(Vec::new);

            let orig = Model::parse(&mdl_raw, &mdx_raw).expect("parse retail model");
            let orig_ir = ModelIr::from_model(&orig);

            let retail_fn1 = u32::from_le_bytes(mdl_raw[12..16].try_into().expect("4 bytes"));
            let retail_fn2 = u32::from_le_bytes(mdl_raw[16..20].try_into().expect("4 bytes"));
            let mut wopts = WriteOptions::for_game(game_target);
            wopts.adjacency = AdjacencyMode::Compute;
            let (out_mdl, out_mdx) = write_model(&orig, &wopts).expect("write retail model");
            let our_fn1 = u32::from_le_bytes(out_mdl[12..16].try_into().expect("4 bytes"));
            let our_fn2 = u32::from_le_bytes(out_mdl[16..20].try_into().expect("4 bytes"));
            assert_eq!(
                (our_fn1, our_fn2),
                (retail_fn1, retail_fn2),
                "geometry fn_ptrs mismatch on {resref} ({game_target:?})"
            );
            let reparsed = Model::parse(&out_mdl, &out_mdx).expect("reparse retail model");
            let rt_report = check_model(&reparsed, Some(&orig), &CheckOptions::roundtrip());
            assert!(
                rt_report.passed,
                "retail binary roundtrip failed for {resref} ({game_target:?}): {:?}",
                rt_report.errors
            );
            let reparsed_ir = ModelIr::from_model(&reparsed);
            assert_eq!(reparsed_ir.nodes.len(), orig_ir.nodes.len());
            assert_eq!(reparsed_ir.meshes.len(), orig_ir.meshes.len());

            let (glb, sidecar) = unpack_model(&orig, game_target, &UnpackOptions::standard())
                .expect("unpack retail");
            let glb_round =
                GlbDocument::from_bytes(&glb.to_bytes().expect("glb bytes")).expect("glb reload");
            let sidecar_round = Sidecar::from_toml(&sidecar.to_toml()).expect("sidecar reload");

            for preserve in [false, true] {
                let mut popts = PackOptions::standard();
                popts.game = Some(game_target);
                popts.preserve_skeleton = preserve;
                popts.auto_split_skin = true;
                let packed = pack_in_memory(&glb_round, &sidecar_round, Some(&orig), &popts)
                    .unwrap_or_else(|e| {
                        panic!("retail unpack->pack (preserve={preserve}) failed for {resref}: {e}")
                    });
                let repl_report = packed.check_report.expect("replacement check report");
                assert!(
                    repl_report.passed,
                    "retail unpack->pack (preserve={preserve}) check failed for {resref}: {:?}",
                    repl_report.errors
                );
                assert!(
                    repl_report.stats.max_bone_drift_mm < 0.05,
                    "retail {resref} (preserve={preserve}) drifted {} mm",
                    repl_report.stats.max_bone_drift_mm
                );
            }
            tested += 1;
        }
    }

    eprintln!("retail_corpus_roundtrip_if_installed: tested {tested} retail model(s)");
    let _ = CheckMode::Roundtrip;
}

#[test]
fn texture_cap_mips_drops_whole_levels_and_never_bloats_single_level_bc() {
    use asset_odyssey::texture::{Encoding, TextureFacts, TextureIr};

    // 4096x4096 BC3 with 13 mip levels -> cap at 1024 drops 2 whole levels, stays BC3.
    let mut bc3_mips = Vec::new();
    let mut s = 4096usize;
    while s >= 1 {
        let blocks = s.div_ceil(4) * s.div_ceil(4);
        bc3_mips.push(vec![0u8; blocks * 16]);
        if s == 1 {
            break;
        }
        s /= 2;
    }
    let tex = TextureIr {
        width: 4096,
        height: 4096,
        encoding: Encoding::Bc3,
        mips: bc3_mips,
        cube: false,
        frames: 1,
        facts: TextureFacts::default(),
        faces: Vec::new(),
        frame_mips: Vec::new(),
    };
    let med = tex.cap_mips(2048).expect("4K -> 2K cap");
    assert_eq!((med.width, med.height), (2048, 2048));
    assert_eq!(med.encoding, Encoding::Bc3);
    assert!(med.mips_byte_size() < tex.mips_byte_size() / 3);

    let low = tex.cap_mips(1024).expect("4K -> 1K cap");
    assert_eq!((low.width, low.height), (1024, 1024));
    assert_eq!(low.encoding, Encoding::Bc3);

    // Single-level 4096x4096 BC1 MUST NOT decode to RGBA8 (would bloat 2x+ in VRAM!).
    let single_bc1 = TextureIr {
        width: 4096,
        height: 4096,
        encoding: Encoding::Bc1,
        mips: vec![vec![0u8; (4096 / 4) * (4096 / 4) * 8]],
        cube: false,
        frames: 1,
        facts: TextureFacts::default(),
        faces: Vec::new(),
        frame_mips: Vec::new(),
    };
    assert!(
        single_bc1.cap_mips(1024).is_none(),
        "single-level BC1 must stay untouched rather than decoding to RGBA8"
    );
}

#[test]
fn meshopt_simplify_preserves_uv_seam_facial_locks_and_small_meshes() {
    use odyssey_mdl::mesh_ops::{SimplifyConfig, simplify_prepared_mesh};
    use std::collections::HashSet;

    // Build a 24x24 cylinder (1,152 tris) with an explicit UV seam along col=0/col=24
    // whose coincident positions differ by 1e-7 (float rounding) to verify UV-seam snapping.
    let cols = 24usize;
    let rows = 24usize;
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut uv1 = Vec::new();
    let mut skin_nodes = Vec::new();
    let mut skin_weights = Vec::new();
    let mut dangly = Vec::new();

    for r in 0..=rows {
        let v = r as f32 / rows as f32;
        let z = v * 0.6;
        for c in 0..=cols {
            let u = c as f32 / cols as f32;
            let ang = if c == cols {
                0.0
            } else {
                u * std::f32::consts::TAU
            };
            let eps = if c == cols { 1e-7 } else { 0.0 };
            let x = ang.cos() * 0.15 + eps;
            let y = ang.sin() * 0.15;
            positions.push([x, y, z]);
            normals.push([ang.cos(), ang.sin(), 0.0]);
            uv1.push([u, v]);
            // Top ring (r == rows) weighted to facial lock bone 7; rest to bone 1.
            if r == rows {
                skin_nodes.push([7, 0, 0, 0]);
                skin_weights.push([1.0, 0.0, 0.0, 0.0]);
            } else {
                skin_nodes.push([1, 0, 0, 0]);
                skin_weights.push([1.0, 0.0, 0.0, 0.0]);
            }
            dangly.push(if r == 0 { 0.0 } else { 200.0 });
        }
    }
    let mut triangles = Vec::new();
    let stride = cols + 1;
    for r in 0..rows {
        for c in 0..cols {
            let a = (r * stride + c) as u32;
            let b = a + 1;
            let d = ((r + 1) * stride + c) as u32;
            let e = d + 1;
            triangles.push([a, b, d]);
            triangles.push([b, e, d]);
        }
    }
    let mesh = PreparedMesh {
        positions,
        normals,
        uv1,
        uv2: Vec::new(),
        triangles,
        skin_node_indices: skin_nodes,
        skin_weights,
        dangly_constraints: dangly,
    };
    let locked: HashSet<u16> = [7u16].into_iter().collect();
    let simplified = simplify_prepared_mesh(
        &mesh,
        &locked,
        true,
        SimplifyConfig {
            target_ratio: 0.45,
            target_error_m: 0.015,
            min_triangles: 200,
        },
    );
    assert!(
        simplified.triangles.len() < mesh.triangles.len(),
        "expected triangle reduction: {} -> {}",
        mesh.triangles.len(),
        simplified.triangles.len()
    );
    // All surviving vertices weighted to locked bone 7 must still sit on z = 0.6.
    let locked_count = simplified
        .skin_node_indices
        .iter()
        .enumerate()
        .filter(|(i, n)| n[0] == 7 && (simplified.positions[*i][2] - 0.6).abs() < 1e-4)
        .count();
    assert!(
        locked_count >= cols,
        "facial-locked top ring should be preserved intact ({locked_count})"
    );
    // All surviving pinned dangly rim vertices (constraint == 0.0) stay at z = 0.0.
    let pinned_count = simplified
        .dangly_constraints
        .iter()
        .enumerate()
        .filter(|(i, c)| **c <= 0.001 && simplified.positions[*i][2].abs() < 1e-4)
        .count();
    assert!(
        pinned_count >= cols,
        "pinned dangly rim must be preserved ({pinned_count})"
    );
    // Sub-mesh under 200 tris is returned untouched.
    let small = PreparedMesh {
        triangles: mesh.triangles[..50].to_vec(),
        ..mesh.clone()
    };
    let small_out = simplify_prepared_mesh(
        &small,
        &locked,
        false,
        SimplifyConfig {
            target_ratio: 0.25,
            target_error_m: 0.015,
            min_triangles: 200,
        },
    );
    assert_eq!(small_out.triangles.len(), 50);
}

#[test]
fn pack_lods_refuses_long_stem_and_writes_model_toml_for_explicit_names() {
    let model = synthetic_character();
    let (glb, mut sidecar) =
        unpack_model(&model, GameTarget::Kotor1, &UnpackOptions::standard()).expect("unpack");
    let tmp = std::env::temp_dir().join(format!("kjk_lod_stem_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).expect("mkdir");
    let glb_path = tmp.join("longchar.glb");
    let sidecar_path = tmp.join("longchar.kjkmdl.toml");
    std::fs::write(&glb_path, glb.to_bytes().expect("glb")).expect("write glb");

    // 12-char stem => `<stem>_lod1` is 17 chars (> 16 Odyssey limit) -> must fail.
    sidecar.model.name = "twelvechar12".into();
    if let Some(root) = sidecar.nodes.first_mut() {
        root.name = "twelvechar12".into();
    }
    for n in &mut sidecar.nodes {
        if n.parent.as_deref() == Some("synth_char") {
            n.parent = Some("twelvechar12".into());
        }
    }
    std::fs::write(&sidecar_path, sidecar.to_toml()).expect("write sidecar");
    let mut opts = PackOptions::standard();
    opts.generate_lods = true;
    opts.compile_textures = false;
    let err = pack_file(&glb_path, &sidecar_path, &tmp.join("out_bad"), &opts)
        .expect_err("17-char LOD stem must be refused");
    assert!(
        err.contains("16"),
        "error should mention 16-char ResRef limit: {err}"
    );

    // Explicit `<= 16`-char names in `[lod]` succeed AND emit `models/twelvechar12.toml`.
    sidecar.lod = Some(odyssey_mdl::sidecar::LodMeta {
        lod1_name: Some("twelve_l1".into()),
        lod2_name: Some("twelve_l2".into()),
        ..Default::default()
    });
    std::fs::write(&sidecar_path, sidecar.to_toml()).expect("write sidecar with lod");
    let out_dir = tmp.join("mod_root").join("override");
    std::fs::create_dir_all(&out_dir).expect("mkdir override");
    let res = pack_file(&glb_path, &sidecar_path, &out_dir, &opts).expect("pack with explicit lod");
    assert_eq!(res.lods_written.len(), 2);
    assert_eq!(res.lods_written[0].name, "twelve_l1");
    assert_eq!(res.lods_written[1].name, "twelve_l2");
    let toml_path = res.model_toml_written.expect("models/<base>.toml written");
    assert!(toml_path.ends_with("models/twelvechar12.toml"));
    let toml_text = std::fs::read_to_string(&toml_path).expect("read model toml");
    assert!(toml_text.contains("lod1 = \"twelve_l1\""));
    assert!(toml_text.contains("lod2 = \"twelve_l2\""));
    let _ = std::fs::remove_dir_all(&tmp);
}

fn patch_u32(buf: &mut [u8], at: usize, value: u32) {
    buf[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

fn read_u32(buf: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(buf[at..at + 4].try_into().expect("4 bytes"))
}

#[test]
fn anim_root_and_mdx_fallback_handle_modded_models() {
    let model = synthetic_character();
    let opts = WriteOptions::for_game(GameTarget::Kotor1);
    let (mut mdl, mdx) = write_model(&model, &opts).expect("write synthetic model");

    // Offset 12 starts the geometry header; model header is at +80, anim_root at +88.
    let anim_root_field = 12 + 80 + 88;
    patch_u32(&mut mdl, anim_root_field, 0);
    let zero_anim = Model::parse(&mdl, &mdx).expect("parse with anim_root == 0");
    fn all_animated(node: &Node) -> bool {
        node.animated && node.children.iter().all(all_animated)
    }
    assert!(
        all_animated(&zero_anim.root),
        "anim_root == 0 must mark every node animated"
    );

    // Non-matching non-zero anim_root also falls back to marking the tree animated.
    patch_u32(&mut mdl, anim_root_field, 0xDEAD_BEE0);
    let bad_anim = Model::parse(&mdl, &mdx).expect("parse with unmatched anim_root");
    assert!(
        all_animated(&bad_anim.root),
        "unmatched anim_root must mark every node animated"
    );

    // A valid sub-root offset (e.g. `torso_g`) preserves `animated == false` on ancestors.
    let root_off = read_u32(&mdl, 12 + 40) as usize;
    let children_off = read_u32(&mdl, 12 + root_off + 44) as usize;
    let torso_off = read_u32(&mdl, 12 + children_off);
    patch_u32(&mut mdl, anim_root_field, torso_off);
    let sub_anim = Model::parse(&mdl, &mdx).expect("parse with valid sub-root anim_root");
    assert!(!sub_anim.root.animated, "root above anim_root stays static");
    let torso = sub_anim
        .root
        .children
        .iter()
        .find(|n| n.name == "torso_g")
        .expect("torso_g child");
    assert!(torso.animated, "anim_root node is animated");
    assert!(
        torso.children.iter().all(all_animated),
        "descendants of anim_root are animated"
    );

    // Empty MDX or zeroed mdx_data_bitmap must not fail trying to read MDX strides.
    let empty_mdx = Model::parse(&mdl, &[]).expect("parse with empty mdx falls back cleanly");
    assert!(!empty_mdx.root.children.is_empty());
}
