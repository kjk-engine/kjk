//! Approved tests for baked lightmaps on room meshes without one (issue #1177).
//!
//! These tests use only synthetic models and textures created in memory, so
//! they run without game installs or a graphics card.

use std::collections::BTreeSet;

use asset_odyssey::model::{DanglyIr, IDENTITY, Matrix, MeshIr, ModelIr, NodeIr};
use asset_odyssey::texture::{Blending, Encoding, TextureFacts, TextureIr};
use asset_odyssey::unlit_lightmap::{
    ChartRect, DiffuseInfo, GUTTER_PX, LAYER_ALPHA, MANIFEST_FILE, MIN_CHART_PX, RoomLayout,
    effective_coverage_of, eligible_mesh, lay_out_room, lay_out_room_with_name, lightmap_name,
    parse_manifest, takes_light_glow, write_manifest,
};

fn basic_node(name: &str, parent: Option<usize>, world: Matrix) -> NodeIr {
    NodeIr {
        name: name.to_string(),
        parent,
        translation: [world[0][3], world[1][3], world[2][3]],
        rotation: [0.0, 0.0, 0.0, 1.0],
        world,
        animated: false,
    }
}

fn mesh_from_quads(node: usize, quads: &[([[f32; 3]; 4], [f32; 3])]) -> MeshIr {
    let mut positions = Vec::with_capacity(quads.len() * 4);
    let mut normals = Vec::with_capacity(quads.len() * 4);
    let mut uv1 = Vec::with_capacity(quads.len() * 4);
    let mut indices = Vec::with_capacity(quads.len() * 6);
    for (corners, normal) in quads {
        let base = positions.len() as u32;
        positions.extend_from_slice(corners);
        normals.extend_from_slice(&[*normal; 4]);
        uv1.extend_from_slice(&[[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]);
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    MeshIr {
        node,
        positions,
        normals,
        uv1,
        uv2: Vec::new(),
        indices,
        texture: Some("nar_tr03".to_string()),
        lightmap: None,
        transparency_hint: 0,
        skinned: false,
        shadow: true,
        self_illum: [0.0; 3],
        alpha: 1.0,
        ambient: [1.0; 3],
        diffuse: [1.0; 3],
        uv_scroll: None,
        skin: None,
        dangly: None,
        referenced: false,
    }
}

fn room_model(name: &str, nodes: Vec<NodeIr>, meshes: Vec<MeshIr>) -> ModelIr {
    ModelIr {
        id: 0,
        name: name.to_string(),
        supermodel: None,
        nodes,
        meshes,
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

fn axis_quad(x0: f32, y0: f32, x1: f32, y1: f32, z: f32) -> ([[f32; 3]; 4], [f32; 3]) {
    (
        [[x0, y0, z], [x1, y0, z], [x1, y1, z], [x0, y1, z]],
        [0.0, 0.0, 1.0],
    )
}

fn wall_x_quad(x: f32, y0: f32, y1: f32, z0: f32, z1: f32) -> ([[f32; 3]; 4], [f32; 3]) {
    (
        [[x, y0, z0], [x, y1, z0], [x, y1, z1], [x, y0, z1]],
        [1.0, 0.0, 0.0],
    )
}

fn wall_y_quad(y: f32, x0: f32, x1: f32, z0: f32, z1: f32) -> ([[f32; 3]; 4], [f32; 3]) {
    (
        [[x1, y, z0], [x0, y, z0], [x0, y, z1], [x1, y, z1]],
        [0.0, 1.0, 0.0],
    )
}

fn curved_arch_mesh(node: usize, segments: usize, radius: f32, length: f32) -> MeshIr {
    let mut quads = Vec::with_capacity(segments);
    for seg in 0..segments {
        let a0 = std::f32::consts::PI * seg as f32 / segments as f32;
        let a1 = std::f32::consts::PI * (seg + 1) as f32 / segments as f32;
        let (x0, z0) = (radius * a0.cos(), radius * a0.sin());
        let (x1, z1) = (radius * a1.cos(), radius * a1.sin());
        let mid = 0.5 * (a0 + a1);
        let normal = [-mid.cos(), 0.0, -mid.sin()];
        quads.push((
            [
                [x0, 0.0, z0],
                [x0, length, z0],
                [x1, length, z1],
                [x1, 0.0, z1],
            ],
            normal,
        ));
    }
    mesh_from_quads(node, &quads)
}

fn assert_layout_invariants(label: &str, layout: &RoomLayout) {
    let w = layout.manifest.width as usize;
    let h = layout.manifest.height as usize;
    assert!(
        w.is_power_of_two()
            && h.is_power_of_two()
            && (64..=2048).contains(&w)
            && (64..=2048).contains(&h),
        "{label}: atlas dimensions {w}x{h} must be powers of two in [64, 2048]"
    );
    assert!(
        !layout.charts.is_empty(),
        "{label}: layout must contain at least one chart"
    );

    let rects: Vec<ChartRect> = layout.charts.iter().map(|chart| chart.rect).collect();
    for (idx, rect) in rects.iter().enumerate() {
        assert!(
            rect.w >= MIN_CHART_PX && rect.h >= MIN_CHART_PX,
            "{label}: chart {idx} rect {rect:?} is smaller than {MIN_CHART_PX}x{MIN_CHART_PX}"
        );
        assert!(
            rect.x >= GUTTER_PX
                && rect.y >= GUTTER_PX
                && rect.x + rect.w + GUTTER_PX <= w
                && rect.y + rect.h + GUTTER_PX <= h,
            "{label}: chart {idx} rect {rect:?} violates {GUTTER_PX} px atlas border in {w}x{h}"
        );
    }

    let min_gap = 2 * GUTTER_PX;
    for i in 0..rects.len() {
        for j in (i + 1)..rects.len() {
            let a = rects[i];
            let b = rects[j];
            let separated = a.x + a.w + min_gap <= b.x
                || b.x + b.w + min_gap <= a.x
                || a.y + a.h + min_gap <= b.y
                || b.y + b.h + min_gap <= a.y;
            assert!(
                separated,
                "{label}: charts {i} ({a:?}) and {j} ({b:?}) overlap or violate {min_gap} px separation"
            );
        }
    }

    let u_lo = (GUTTER_PX as f32 + 0.5) / w as f32 - 1e-6;
    let u_hi = (w as f32 - GUTTER_PX as f32 - 0.5) / w as f32 + 1e-6;
    let v_lo = (GUTTER_PX as f32 + 0.5) / h as f32 - 1e-6;
    let v_hi = (h as f32 - GUTTER_PX as f32 - 0.5) / h as f32 + 1e-6;
    for part in &layout.parts {
        assert_eq!(
            part.uv2.len(),
            part.positions.len(),
            "{label}: uv2 count must match positions"
        );
        assert!(
            !part.indices.is_empty() && part.indices.len().is_multiple_of(3),
            "{label}: indices must form complete triangles"
        );
        for uv in &part.uv2 {
            assert!(
                uv[0].is_finite()
                    && uv[1].is_finite()
                    && uv[0] >= u_lo
                    && uv[0] <= u_hi
                    && uv[1] >= v_lo
                    && uv[1] <= v_hi,
                "{label}: uv2 {uv:?} lies outside guttered atlas bounds [{u_lo}, {u_hi}] x [{v_lo}, {v_hi}]"
            );
        }
        for &[a, b, c] in part.indices.as_chunks::<3>().0 {
            let ua = part.uv2[a as usize];
            let ub = part.uv2[b as usize];
            let uc = part.uv2[c as usize];
            let twice_uv = (ub[0] - ua[0]) * (uc[1] - ua[1]) - (uc[0] - ua[0]) * (ub[1] - ua[1]);
            assert!(
                twice_uv > 0.0,
                "{label}: triangle ({a}, {b}, {c}) has non-positive UV2 winding {twice_uv}"
            );
        }
    }
}

#[test]
fn unlit_room_layout_is_deterministic_and_covers_all_triangles() {
    approved_tests::init_stage_plugins();

    // Part 0: coplanar non-welded 2x2 floor grate panel with dim grey self-illum.
    let mut grate = mesh_from_quads(
        0,
        &[
            axis_quad(0.0, 0.0, 1.0, 1.0, 0.0),
            axis_quad(1.0, 0.0, 2.0, 1.0, 0.0),
            axis_quad(0.0, 1.0, 1.0, 2.0, 0.0),
            axis_quad(1.0, 1.0, 2.0, 2.0, 0.0),
        ],
    );
    grate.self_illum = [0.3, 0.3, 0.3];

    // Part 1: L-shaped corridor under a rotated and translated child node.
    let rot_z_90: Matrix = [
        [0.0, -1.0, 0.0, 4.0],
        [1.0, 0.0, 0.0, -2.5],
        [0.0, 0.0, 1.0, 1.0],
        [0.0, 0.0, 0.0, 1.0],
    ];
    let corridor = mesh_from_quads(
        1,
        &[
            axis_quad(0.0, 0.0, 3.0, 2.0, 0.0),
            wall_x_quad(0.0, 0.0, 2.0, 0.0, 2.5),
            wall_y_quad(0.0, 0.0, 3.0, 0.0, 2.5),
        ],
    );

    // Part 2: curved arch plus a tiny detail triangle.
    let mut arch = curved_arch_mesh(0, 6, 2.0, 4.0);
    let tiny_base = arch.positions.len() as u32;
    arch.positions
        .extend_from_slice(&[[5.0, 0.0, 0.0], [5.02, 0.0, 0.0], [5.0, 0.02, 0.0]]);
    arch.normals.extend_from_slice(&[[0.0, 0.0, 1.0]; 3]);
    arch.uv1
        .extend_from_slice(&[[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]);
    arch.indices
        .extend_from_slice(&[tiny_base, tiny_base + 1, tiny_base + 2]);

    let ir = room_model(
        "301nara",
        vec![
            basic_node("301nara", None, IDENTITY),
            basic_node("corridor_node", Some(0), rot_z_90),
        ],
        vec![grate, corridor, arch],
    );

    let used = BTreeSet::new();
    let first = lay_out_room("301nara", &ir, &ir.meshes, &[0, 1, 2], &used)
        .expect("layout must succeed on valid unlit room");
    let second = lay_out_room("301nara", &ir, &ir.meshes, &[2, 0, 1], &used)
        .expect("second layout must succeed");

    assert_eq!(
        first, second,
        "layout must be identical across repeated runs and input part ordering"
    );
    assert_eq!(first.manifest.lightmap, "301nara_kjk_u0");
    assert_eq!(first.manifest.parts, vec![0, 1, 2]);
    assert_layout_invariants("301nara", &first);

    // Every non-degenerate eligible triangle receives UV2 coordinates.
    let expected_tris: usize = ir.meshes.iter().map(|m| m.indices.len() / 3).sum();
    let laid_out_tris: usize = first.parts.iter().map(|p| p.indices.len() / 3).sum();
    let charted_tris: usize = first.charts.iter().map(|c| c.triangles).sum();
    assert_eq!(laid_out_tris, expected_tris);
    assert_eq!(charted_tris, expected_tris);

    // The four coplanar split quads of part 0 weld into a single planar chart.
    let grate_charts: Vec<_> = first.charts.iter().filter(|c| c.part_index == 0).collect();
    assert_eq!(
        grate_charts.len(),
        1,
        "coplanar split quads of part 0 must merge into one chart"
    );

    // Applying the layout assigns the synthesized lightmap and clears dim grey glow.
    let mut patched = ir.meshes.clone();
    first.apply(&mut patched);
    for (idx, mesh) in patched.iter().enumerate() {
        assert_eq!(
            mesh.lightmap.as_deref(),
            Some("301nara_kjk_u0"),
            "part {idx} must bind the synthesized lightmap"
        );
        assert_eq!(
            mesh.self_illum, [0.0; 3],
            "part {idx} must clear dim grey glow"
        );
        assert_eq!(mesh.uv2.len(), mesh.positions.len());
        assert_eq!(mesh.normals.len(), mesh.positions.len());
        assert_eq!(mesh.uv1.len(), mesh.positions.len());
    }
}

#[test]
fn unlit_room_charts_never_overlap_and_keep_gutter() {
    approved_tests::init_stage_plugins();

    // Table of diverse room geometries exercising small, curved, dense, and huge charts.
    let dense_quads: Vec<_> = (0..80)
        .map(|i| {
            let x = (i % 10) as f32 * 2.0;
            let y = (i / 10) as f32 * 2.0;
            // Alternate Z height so every panel forms a separate chart.
            let z = (i as f32) * 0.5;
            axis_quad(x, y, x + 0.8, y + 0.8, z)
        })
        .collect();
    let huge_and_small = vec![
        mesh_from_quads(0, &[axis_quad(0.0, 0.0, 200.0, 200.0, 0.0)]),
        mesh_from_quads(0, &[axis_quad(0.0, 0.0, 1.0, 1.0, 5.0)]),
    ];
    let spiral_stacked = mesh_from_quads(
        0,
        &[
            axis_quad(0.0, 0.0, 2.0, 2.0, 0.0),
            axis_quad(0.0, 0.0, 2.0, 2.0, 0.5),
            // Connect the two stacked floors with a slanted bridge to test overlap prevention.
            (
                [
                    [2.0, 0.0, 0.0],
                    [2.5, 0.0, 0.5],
                    [2.5, 2.0, 0.5],
                    [2.0, 2.0, 0.0],
                ],
                [-0.707, 0.0, 0.707],
            ),
        ],
    );

    let cases: Vec<(&str, Vec<MeshIr>)> = vec![
        (
            "single_quad",
            vec![mesh_from_quads(0, &[axis_quad(0.0, 0.0, 2.0, 2.0, 0.0)])],
        ),
        (
            "box_walls",
            vec![mesh_from_quads(
                0,
                &[
                    axis_quad(0.0, 0.0, 4.0, 4.0, 0.0),
                    wall_x_quad(0.0, 0.0, 4.0, 0.0, 3.0),
                    wall_y_quad(0.0, 0.0, 4.0, 0.0, 3.0),
                ],
            )],
        ),
        ("curved_tunnel", vec![curved_arch_mesh(0, 12, 3.0, 8.0)]),
        ("dense_80_panels", vec![mesh_from_quads(0, &dense_quads)]),
        ("huge_wall_and_small_panel", huge_and_small),
        ("stacked_floors", vec![spiral_stacked]),
    ];

    for (label, meshes) in cases {
        let part_indices: Vec<usize> = (0..meshes.len()).collect();
        let ir = room_model(label, vec![basic_node(label, None, IDENTITY)], meshes);
        let layout = lay_out_room(label, &ir, &ir.meshes, &part_indices, &BTreeSet::new())
            .unwrap_or_else(|| panic!("{label}: layout must succeed"));
        assert_layout_invariants(label, &layout);
    }

    // Lightmap naming avoids collisions with existing names.
    let existing = BTreeSet::from(["301nara_kjk_u0".to_string(), "301nara_kjk_u1".to_string()]);
    assert_eq!(lightmap_name("301nara", &existing), "301nara_kjk_u2");
}

#[test]
fn unlit_room_eligibility_filters_glowing_transparent_and_special_meshes() {
    approved_tests::init_stage_plugins();

    let ir = room_model(
        "301nara",
        vec![
            basic_node("301nara", None, IDENTITY),
            basic_node("301naraa", Some(0), IDENTITY),
        ],
        Vec::new(),
    );
    let base_mesh = || mesh_from_quads(0, &[axis_quad(0.0, 0.0, 2.0, 2.0, 0.0)]);

    let opaque_facts = TextureFacts::default();
    let envmap_facts = TextureFacts {
        alpha: true,
        envmap: Some("cm_baremetal".to_string()),
        ..TextureFacts::default()
    };
    let bumpmap_facts = TextureFacts {
        alpha: true,
        bumpmap: Some("lma_bump".to_string()),
        ..TextureFacts::default()
    };
    let decal_facts = TextureFacts {
        decal: true,
        ..TextureFacts::default()
    };
    let additive_facts = TextureFacts {
        blending: Blending::Additive,
        ..TextureFacts::default()
    };
    let translucent_water = TextureFacts {
        water_alpha: Some(0.5),
        envmap: Some("cm_manaan".to_string()),
        bumpmap: Some("lma_water".to_string()),
        ..TextureFacts::default()
    };
    let opaque_water = TextureFacts {
        water_alpha: Some(1.0),
        envmap: Some("cm_manaan".to_string()),
        bumpmap: Some("lma_water".to_string()),
        ..TextureFacts::default()
    };
    let cutout_facts = TextureFacts {
        alpha: true,
        blending: Blending::PunchThrough,
        ..TextureFacts::default()
    };
    let flipbook_facts = TextureFacts {
        cycle: Some((4, 8.0)),
        ..TextureFacts::default()
    };

    type MeshSetup = fn(&mut MeshIr);
    let cases: &[(&str, MeshSetup, DiffuseInfo<'_>, bool, bool)] = &[
        (
            "plain_opaque_mesh",
            |_| {},
            DiffuseInfo {
                facts: Some(&opaque_facts),
                coverage: Some(1.0),
            },
            false,
            true,
        ),
        (
            "dim_grey_floor_grate_nar_tr03",
            |m| m.self_illum = [0.3, 0.3, 0.3],
            DiffuseInfo {
                facts: Some(&opaque_facts),
                coverage: Some(1.0),
            },
            false,
            true,
        ),
        (
            "boundary_dim_grey_0_5",
            |m| m.self_illum = [0.5, 0.5, 0.5],
            DiffuseInfo {
                facts: Some(&opaque_facts),
                coverage: Some(1.0),
            },
            false,
            true,
        ),
        (
            "envmap_alpha_mask_solid",
            |_| {},
            DiffuseInfo {
                facts: Some(&envmap_facts),
                coverage: Some(1.0),
            },
            false,
            true,
        ),
        (
            "bumpmap_alpha_mask_solid",
            |_| {},
            DiffuseInfo {
                facts: Some(&bumpmap_facts),
                coverage: Some(1.0),
            },
            false,
            true,
        ),
        (
            "bright_lamp_or_screen",
            |m| m.self_illum = [0.8, 0.8, 0.8],
            DiffuseInfo {
                facts: Some(&opaque_facts),
                coverage: Some(1.0),
            },
            false,
            false,
        ),
        (
            "coloured_neon_or_kolto_glow",
            |m| m.self_illum = [0.4, 0.1, 0.3],
            DiffuseInfo {
                facts: Some(&opaque_facts),
                coverage: Some(1.0),
            },
            false,
            false,
        ),
        (
            "switched_lamp",
            |_| {},
            DiffuseInfo {
                facts: Some(&opaque_facts),
                coverage: Some(1.0),
            },
            true,
            false,
        ),
        (
            "decal_light_panel",
            |_| {},
            DiffuseInfo {
                facts: Some(&decal_facts),
                coverage: Some(0.0),
            },
            false,
            false,
        ),
        (
            "additive_vfx",
            |_| {},
            DiffuseInfo {
                facts: Some(&additive_facts),
                coverage: Some(0.0),
            },
            false,
            false,
        ),
        (
            "translucent_water",
            |_| {},
            DiffuseInfo {
                facts: Some(&translucent_water),
                coverage: Some(0.0),
            },
            false,
            false,
        ),
        (
            "opaque_ocean_water",
            |_| {},
            DiffuseInfo {
                facts: Some(&opaque_water),
                coverage: Some(1.0),
            },
            false,
            false,
        ),
        (
            "cutout_foliage_low_coverage",
            |_| {},
            DiffuseInfo {
                facts: Some(&cutout_facts),
                coverage: Some(LAYER_ALPHA - 0.1),
            },
            false,
            false,
        ),
        (
            "animated_flipbook_screen",
            |_| {},
            DiffuseInfo {
                facts: Some(&flipbook_facts),
                coverage: Some(1.0),
            },
            false,
            false,
        ),
        (
            "transparent_mesh_alpha",
            |m| m.alpha = 0.5,
            DiffuseInfo {
                facts: Some(&opaque_facts),
                coverage: Some(1.0),
            },
            false,
            false,
        ),
        (
            "non_zero_transparency_hint",
            |m| m.transparency_hint = 2,
            DiffuseInfo {
                facts: Some(&opaque_facts),
                coverage: Some(1.0),
            },
            false,
            false,
        ),
        (
            "scrolling_uv_effect",
            |m| m.uv_scroll = Some([0.0, 1.0]),
            DiffuseInfo {
                facts: Some(&opaque_facts),
                coverage: Some(1.0),
            },
            false,
            false,
        ),
        (
            "already_lightmapped",
            |m| m.lightmap = Some("301nara_lm0".to_string()),
            DiffuseInfo {
                facts: Some(&opaque_facts),
                coverage: Some(1.0),
            },
            false,
            false,
        ),
        (
            "referenced_model_mesh",
            |m| m.referenced = true,
            DiffuseInfo {
                facts: Some(&opaque_facts),
                coverage: Some(1.0),
            },
            false,
            false,
        ),
        (
            "mesh_under_room_object_node",
            |m| m.node = 1,
            DiffuseInfo {
                facts: Some(&opaque_facts),
                coverage: Some(1.0),
            },
            false,
            false,
        ),
        (
            "skinned_mesh",
            |m| m.skinned = true,
            DiffuseInfo {
                facts: Some(&opaque_facts),
                coverage: Some(1.0),
            },
            false,
            false,
        ),
        (
            "dangly_mesh",
            |m| {
                m.dangly = Some(DanglyIr {
                    displacement: 0.1,
                    tightness: 1.0,
                    period: 1.0,
                    constraints: vec![1.0; m.positions.len()],
                    rest: m.positions.clone(),
                });
            },
            DiffuseInfo {
                facts: Some(&opaque_facts),
                coverage: Some(1.0),
            },
            false,
            false,
        ),
        (
            "untextured_shadow_caster",
            |m| m.texture = None,
            DiffuseInfo::default(),
            false,
            false,
        ),
    ];

    for &(name, setup, diffuse, switched, expected) in cases {
        let mut mesh = base_mesh();
        setup(&mut mesh);
        let actual = eligible_mesh(&ir, &mesh, diffuse, switched);
        assert_eq!(
            actual, expected,
            "eligibility mismatch for case {name}: got {actual}, expected {expected}"
        );
    }

    // Verify effective_coverage_of distinguishes opaque vs sparse alpha RGBA textures.
    let make_rgba = |alphas: [u8; 4], facts: TextureFacts| TextureIr {
        width: 2,
        height: 2,
        encoding: Encoding::Rgba8,
        mips: vec![vec![
            200, 200, 200, alphas[0], 200, 200, 200, alphas[1], 200, 200, 200, alphas[2], 200, 200,
            200, alphas[3],
        ]],
        cube: false,
        frames: 1,
        facts,
        faces: Vec::new(),
        frame_mips: Vec::new(),
    };
    let foliage = make_rgba(
        [255, 0, 0, 255],
        TextureFacts {
            alpha: true,
            ..TextureFacts::default()
        },
    );
    let metallic = make_rgba([0, 0, 0, 255], envmap_facts);
    assert!((effective_coverage_of(&foliage) - 0.5).abs() < 1e-6);
    assert!((effective_coverage_of(&metallic) - 1.0).abs() < 1e-6);
}

#[test]
fn unlit_room_manifest_round_trip_and_digest_rejection() {
    approved_tests::init_stage_plugins();

    assert!(
        level_data::is_bake_file(MANIFEST_FILE),
        "{MANIFEST_FILE} must be recognized as a shipped bake file"
    );
    assert!(
        matches!(
            level_data::LevelPath::of("bakes/301nar/unlit_maps.txt"),
            Some(Ok(level_data::LevelPath::Bake { .. }))
        ),
        "mod bakes folder must accept {MANIFEST_FILE}"
    );

    let room_a = room_model(
        "301nara",
        vec![basic_node("301nara", None, IDENTITY)],
        vec![
            mesh_from_quads(0, &[axis_quad(0.0, 0.0, 2.0, 2.0, 0.0)]),
            mesh_from_quads(0, &[wall_x_quad(2.0, 0.0, 2.0, 0.0, 3.0)]),
        ],
    );
    let room_b = room_model(
        "305narb",
        vec![basic_node("305narb", None, IDENTITY)],
        vec![curved_arch_mesh(0, 6, 2.5, 6.0)],
    );

    let layout_a = lay_out_room(
        "301nara",
        &room_a,
        &room_a.meshes,
        &[0, 1],
        &BTreeSet::new(),
    )
    .expect("room_a layout");
    let layout_b = lay_out_room("305narb", &room_b, &room_b.meshes, &[0], &BTreeSet::new())
        .expect("room_b layout");

    // Write in unsorted order and verify sorted deterministic round-trip.
    let text = write_manifest(&[layout_b.manifest.clone(), layout_a.manifest.clone()]);
    let parsed = parse_manifest(&text).expect("valid manifest must parse");
    assert_eq!(
        parsed,
        vec![layout_a.manifest.clone(), layout_b.manifest.clone()]
    );

    // Malformed manifests are cleanly rejected.
    let bad_manifests = [
        ("empty", ""),
        (
            "missing_version",
            "301nara 301nara_kjk_u0 64 64 0123456789abcdef0123456789abcdef 0\n",
        ),
        (
            "wrong_version",
            "version 2\n301nara 301nara_kjk_u0 64 64 0123456789abcdef0123456789abcdef 0\n",
        ),
        (
            "bad_digest_hex",
            "version 1\n301nara 301nara_kjk_u0 64 64 nothex 0\n",
        ),
        (
            "unsorted_parts",
            "version 1\n301nara 301nara_kjk_u0 64 64 0123456789abcdef0123456789abcdef 1,0\n",
        ),
        (
            "duplicate_parts",
            "version 1\n301nara 301nara_kjk_u0 64 64 0123456789abcdef0123456789abcdef 0,0\n",
        ),
        (
            "unsafe_map_name",
            "version 1\n301nara ../evil 64 64 0123456789abcdef0123456789abcdef 0\n",
        ),
        (
            "zero_width",
            "version 1\n301nara 301nara_kjk_u0 0 64 0123456789abcdef0123456789abcdef 0\n",
        ),
        (
            "duplicate_room",
            "version 1\n\
             301nara 301nara_kjk_u0 64 64 0123456789abcdef0123456789abcdef 0\n\
             301nara 301nara_kjk_u1 64 64 0123456789abcdef0123456789abcdef 0\n",
        ),
    ];
    for (name, bad) in bad_manifests {
        assert!(
            parse_manifest(bad).is_none(),
            "malformed manifest {name} must return None"
        );
    }

    // Mutations that alter room geometry must change the digest and fail validation.
    type RoomMutation = fn(&mut ModelIr);
    let mutations: &[(&str, RoomMutation, bool)] = &[
        (
            "vertex_moved_1mm",
            |ir| ir.meshes[0].positions[1][0] += 0.001,
            true,
        ),
        (
            "triangle_winding_flipped",
            |ir| ir.meshes[0].indices.swap(1, 2),
            true,
        ),
        (
            "node_transform_shifted",
            |ir| ir.nodes[0].world[0][3] += 0.01,
            true,
        ),
        (
            "diffuse_texture_renamed_only",
            |ir| ir.meshes[0].texture = Some("hd_nar_tr03".to_string()),
            false,
        ),
        (
            "uv1_changed_only",
            |ir| ir.meshes[0].uv1[0] = [0.25, 0.75],
            false,
        ),
    ];

    for &(label, mutate, must_reject) in mutations {
        let mut modified = room_a.clone();
        mutate(&mut modified);
        let recomputed = lay_out_room_with_name(
            "301nara",
            &modified,
            &modified.meshes,
            &parsed[0].parts,
            &parsed[0].lightmap,
        )
        .expect("recomputed layout");
        let rejected = recomputed.manifest != parsed[0];
        assert_eq!(
            rejected, must_reject,
            "mutation {label}: rejected={rejected}, expected {must_reject}"
        );
    }

    // Rejecting a changed room leaves its meshes untouched while another unchanged room still matches.
    let mut changed_a = room_a.clone();
    changed_a.meshes[0].positions[0][2] += 0.05;
    let check_a = lay_out_room_with_name(
        "301nara",
        &changed_a,
        &changed_a.meshes,
        &parsed[0].parts,
        &parsed[0].lightmap,
    )
    .expect("recomputed changed_a");
    assert_ne!(check_a.manifest.digest, parsed[0].digest);
    if check_a.manifest == parsed[0] {
        check_a.apply(&mut changed_a.meshes);
    }
    assert!(
        changed_a.meshes.iter().all(|m| m.lightmap.is_none()),
        "changed room must keep lightmap == None on digest mismatch"
    );

    let mut intact_b = room_b.clone();
    let check_b = lay_out_room_with_name(
        "305narb",
        &intact_b,
        &intact_b.meshes,
        &parsed[1].parts,
        &parsed[1].lightmap,
    )
    .expect("recomputed intact_b");
    assert_eq!(check_b.manifest, parsed[1]);
    check_b.apply(&mut intact_b.meshes);
    assert_eq!(
        intact_b.meshes[0].lightmap.as_deref(),
        Some("305narb_kjk_u0")
    );
}

#[test]
fn dim_room_glow_takes_baked_light_and_lit_windows_keep_their_look() {
    // The glows are those of the shipped meshes.
    let cases = [
        ("nar_tr03 floor grate", [0.298, 0.271, 0.314], true),
        ("nar_fl04 floor", [0.298, 0.2745, 0.3176], true),
        ("per_eh2 hull", [0.251, 0.231, 0.263], true),
        ("neutral grey fill", [0.5, 0.5, 0.5], true),
        ("nar_wnd2 dimmest window", [0.33, 0.31, 0.35], false),
        ("nar_wnd2 brightest window", [0.43, 0.41, 0.44], false),
        ("ond_lt02 lamp", [0.39, 0.38, 0.35], false),
        ("lsi_wall06 red light", [0.31, 0.06, 0.08], false),
        ("lts_bact01 kolto tank", [0.21, 0.33, 0.40], false),
    ];
    for (name, glow, expected) in cases {
        assert_eq!(takes_light_glow(glow, false, false), expected, "{name}");
    }
}
