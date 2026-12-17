//! End-to-end integration tests for `odyssey_mdl` & `fmt_odyssey::mdl_write` /
//! `tpc_write`: synthetic round-trips, DCC edge cases, contract checks, 51k-tri
//! performance, texture compilation, and auto-discovered retail K1/TSL corpus.

use std::time::Instant;

use asset_odyssey::model::ModelIr;
use fmt_odyssey::ResType;
use fmt_odyssey::mdl::{
    Animation, CONTROLLER_ALPHA, CONTROLLER_ORIENTATION, CONTROLLER_POSITION,
    CONTROLLER_SELF_ILLUM, Controller, Dangly, FLAG_DANGLY, FLAG_HEADER, FLAG_MESH, FLAG_SKIN,
    Face, Mesh, Model, Node, Skin, pack_quaternion,
};
use fmt_odyssey::mdl_write::{AdjacencyMode, GameTarget, WriteOptions, write_model};
use fmt_odyssey::texture::{PixelFormat, Texture};
use odyssey_mdl::check::{CheckMode, CheckOptions, check_model};
use odyssey_mdl::glb::GlbDocument;
use odyssey_mdl::pack::{PackOptions, pack_file, pack_in_memory};
use odyssey_mdl::sidecar::{CurvedRimMeta, Sidecar};
use odyssey_mdl::tex::{TexCompileOptions, compile_image_to_tpc};
use odyssey_mdl::unpack::{UnpackOptions, unpack_model};

fn synthetic_character() -> Model {
    let headhook = Node {
        flags: FLAG_HEADER,
        number: 2,
        name: "headhook".into(),
        position: [0.0, 0.02, 0.45],
        orientation: [0.996_194_7, 0.087_155_74, 0.0, 0.0], // ~10 deg pitch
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

    // Total 7 nodes: root(0), torso_g(1), headhook(2), rhand(3), lhand(4), body_skin(5), hair_dangly(6)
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
fn unpack_then_pack_zero_bone_drift_both_games() {
    let original = synthetic_character();
    for game in [GameTarget::Kotor1, GameTarget::Kotor2] {
        let (glb, sidecar) =
            unpack_model(&original, game, &UnpackOptions::standard()).expect("unpack");
        // Round-trip both GLB binary bytes and TOML sidecar text!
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

    // Simulate a DCC exporter that:
    // 1. Renames/prunes empty leaf hooks (`headhook`, `rhand`, `lhand`)
    // 2. Strips `_KOTOR_CONSTRAINT` and `COLOR_0` from the dangly mesh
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

    // Enable tangent space and backface offset on hair_dangly.
    for m in &mut sidecar.meshes {
        if m.node == "hair_dangly" {
            m.tangentspace = true;
            m.backface_offset = Some(0.000_05);
        }
    }

    let packed = pack_in_memory(&glb, &sidecar, Some(&original), &PackOptions::standard())
        .expect("pack recovers cleanly");
    assert_eq!(packed.dangly_fallback_vertices, 3);
    let reparsed = Model::parse(&packed.mdl, &packed.mdx).expect("reparse");
    let report = check_model(&reparsed, Some(&original), &CheckOptions::replacement());
    assert!(report.passed, "errors: {:?}", report.errors);
    assert!(report.stats.max_bone_drift_mm < 1e-3);

    // Verify hair_dangly doubled triangles from backface_offset and has all constraints == 0.0.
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

    // Deliberately drift `headhook` by 25 mm in GLB.
    for node in &mut glb.root.nodes {
        if node.name.as_deref() == Some("headhook")
            && let Some(t) = node.translation.as_mut()
        {
            t[1] += 0.025;
        }
    }

    // Without --preserve-skeleton, replacement validation must reject the 25 mm drift!
    let err = pack_in_memory(&glb, &sidecar, Some(&original), &PackOptions::standard())
        .expect_err("25mm bone drift must fail validation");
    assert!(err.contains("bone_drift"), "unexpected error: {err}");

    // With --preserve-skeleton + curved_rim dangly baker, drift is 0.0000 mm and passes!
    for m in &mut sidecar.meshes {
        if let Some(d) = m.dangly.as_mut() {
            d.curved_rim = Some(CurvedRimMeta {
                width_axis: 'x',
                pin_rim_m: 0.012,
                ramp_frac: 0.3,
                max_freedom: 0.94,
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
    // 160x160 grid = 51,200 triangles, 25,921 vertices (matches Bastila 51k-tri remaster body!)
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
    #[cfg(not(debug_assertions))]
    assert!(
        elapsed_ms < 50.0,
        "release 51k-tri write_model took {elapsed_ms:.2} ms (target < 50 ms)"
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

    // Create a 32x32 PNG normal map on disk.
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

    // Direct `compile_image_to_tpc`.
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

    // Integrated pack_file with [[textures]] in sidecar.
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
fn retail_corpus_roundtrip_if_installed() {
    let discovery = vfs::discover(|name| std::env::var(name).ok());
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

            // Gate 1: Verify K1/TSL geometry fn_ptr1/fn_ptr2 match retail bytes!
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

            // Gate 3+4: Unpack (GLB + sidecar) -> Pack (BOTH with and without --preserve-skeleton).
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
    // Ensure we validate cleanly even when no local Steam install exists.
    let _ = CheckMode::Roundtrip;
}
