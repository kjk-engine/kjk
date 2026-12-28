//! Soft parts of a body that follow its movement (`character_gen::soft_body`).

use character_gen::soft_body::{
    PHYS_MAGIC, RegionBoneSample, SoftBodyBodyParams, SoftBodyChestFit, SoftBodySolver,
    SoftBodyWeightBank,
};

fn identity_samples(pos: [f32; 3]) -> [RegionBoneSample; 4] {
    // Bevy world (x, y_up, z_back) -> KOTOR local (x, -z_back, y_up)
    let w2l = [[1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]];
    [RegionBoneSample {
        attach_world: pos,
        world_to_local_rows: w2l,
    }; 4]
}

#[test]
fn standing_at_rest_has_exact_zero_double_sag() {
    let mut solver = SoftBodySolver::new();
    let params = SoftBodyBodyParams::default();
    let g = [0.0, -9.81, 0.0];
    let s = identity_samples([0.0, 1.24, 0.0]);
    for _ in 0..120 {
        solver.step(1.0 / 60.0, &s, g, &params);
    }
    for mm in solver.displacements_mm() {
        assert!(mm < 1e-4, "expected 0.0 mm rest sag, got {mm}");
    }
}

#[test]
fn compressed_armor_hard_disables_and_clears_velocity() {
    let mut solver = SoftBodySolver::new();
    let g = [0.0, -9.81, 0.0];
    let nat = SoftBodyBodyParams {
        chest_fit: SoftBodyChestFit::Natural,
        ..Default::default()
    };
    // Excite with vertical step motion (sinusoidal walk bounce)
    for i in 0..24 {
        let t = i as f32 / 60.0;
        let y = 1.24 + 0.045 * (t * std::f32::consts::TAU * 2.0).sin();
        solver.step(1.0 / 60.0, &identity_samples([0.0, y, 0.0]), g, &nat);
    }
    assert!(
        solver.displacements_mm()[0] > 1.0,
        "expected active bare bounce"
    );

    // Switch to Compressed (armor): immediately zeros displacement & velocity!
    let arm = SoftBodyBodyParams {
        chest_fit: SoftBodyChestFit::Compressed,
        ..Default::default()
    };
    solver.step(1.0 / 60.0, &identity_samples([0.0, 1.24, 0.0]), g, &arm);
    for mm in solver.displacements_mm() {
        assert_eq!(mm, 0.0);
    }
    // Switching back to Natural at rest stays 0.0 (proving velocity was cleared!)
    solver.step(1.0 / 60.0, &identity_samples([0.0, 1.24, 0.0]), g, &nat);
    for mm in solver.displacements_mm() {
        assert!(mm < 1e-4, "stale velocity leaked after armor disable: {mm}");
    }
}

#[test]
fn supported_bra_attenuates_amplitude_vs_bare_natural() {
    let g = [0.0, -9.81, 0.0];
    let mut s_nat = SoftBodySolver::new();
    let mut s_sup = SoftBodySolver::new();
    let p_nat = SoftBodyBodyParams {
        chest_fit: SoftBodyChestFit::Natural,
        ..Default::default()
    };
    let p_sup = SoftBodyBodyParams {
        chest_fit: SoftBodyChestFit::Supported,
        ..Default::default()
    };
    let mut max_nat = 0.0f32;
    let mut max_sup = 0.0f32;
    for i in 0..60 {
        let t = i as f32 / 60.0;
        let y = 1.24 + 0.045 * (t * std::f32::consts::TAU * 2.1).sin();
        let samp = identity_samples([0.0, y, 0.0]);
        s_nat.step(1.0 / 60.0, &samp, g, &p_nat);
        s_sup.step(1.0 / 60.0, &samp, g, &p_sup);
        max_nat = max_nat.max(s_nat.displacements_mm()[0]);
        max_sup = max_sup.max(s_sup.displacements_mm()[0]);
    }
    assert!(max_nat > 3.0 && max_nat <= 16.0, "max_nat={max_nat}");
    assert!(
        max_sup > 0.1 && max_sup < max_nat * 0.45,
        "expected Supported ({max_sup:.2} mm) << Natural ({max_nat:.2} mm)"
    );
}

#[test]
fn teleport_jump_resets_cleanly_with_zero_explosion() {
    let mut solver = SoftBodySolver::new();
    let params = SoftBodyBodyParams::default();
    let g = [0.0, -9.81, 0.0];
    solver.step(1.0 / 60.0, &identity_samples([0.0, 1.24, 0.0]), g, &params);
    solver.step(1.0 / 60.0, &identity_samples([0.0, 1.24, 0.0]), g, &params);
    // 5-metre teleport in one frame!
    solver.step(1.0 / 60.0, &identity_samples([5.0, 1.24, 0.0]), g, &params);
    for mm in solver.displacements_mm() {
        assert_eq!(mm, 0.0, "teleport caused displacement spike: {mm}");
    }
}

#[test]
fn kjkphys_binary_roundtrip() {
    let mut buf = Vec::new();
    buf.extend_from_slice(PHYS_MAGIC);
    buf.extend_from_slice(&5u16.to_le_bytes());
    buf.extend_from_slice(b"mpfbf");
    buf.extend_from_slice(&1u16.to_le_bytes());
    buf.push(0); // is_head
    buf.extend_from_slice(&13u16.to_le_bytes());
    buf.extend_from_slice(b"mhr_body_bare");
    buf.extend_from_slice(&100u32.to_le_bytes());
    buf.extend_from_slice(&2u32.to_le_bytes());
    buf.extend_from_slice(&10u32.to_le_bytes());
    buf.extend_from_slice(&20u32.to_le_bytes());
    buf.extend_from_slice(&[255, 0, 0, 0, 0, 0, 128, 0]);

    let bank = SoftBodyWeightBank::from_bytes(&buf).expect("valid KJKP0001");
    assert_eq!(bank.prefix, "mpfbf");
    assert_eq!(bank.meshes.len(), 1);
    assert_eq!(bank.meshes[0].indices, vec![10, 20]);
    assert_eq!(bank.meshes[0].weights[0], [255, 0, 0, 0]);
    assert_eq!(bank.meshes[0].weights[1], [0, 0, 128, 0]);
}

#[test]
fn impulse_respects_support_and_armor_hard_disable() {
    let g = [0.0, -9.81, 0.0];
    let rest = identity_samples([0.0, 1.24, 0.0]);
    let p_nat = SoftBodyBodyParams {
        chest_fit: SoftBodyChestFit::Natural,
        ..Default::default()
    };
    let p_sup = SoftBodyBodyParams {
        chest_fit: SoftBodyChestFit::Supported,
        ..Default::default()
    };
    let p_arm = SoftBodyBodyParams {
        chest_fit: SoftBodyChestFit::Compressed,
        lower_armored: true,
        ..Default::default()
    };
    let mut s_nat = SoftBodySolver::new();
    let mut s_sup = SoftBodySolver::new();
    let mut s_arm = SoftBodySolver::new();
    // Seed bone tracking
    for _ in 0..2 {
        s_nat.step(1.0 / 60.0, &rest, g, &p_nat);
        s_sup.step(1.0 / 60.0, &rest, g, &p_sup);
        s_arm.step(1.0 / 60.0, &rest, g, &p_arm);
    }
    // Apply identical downward landing velocity impulse
    s_nat.apply_impulse([0.0, 0.0, -0.45], &p_nat);
    s_sup.apply_impulse([0.0, 0.0, -0.45], &p_sup);
    s_arm.apply_impulse([0.0, 0.0, -0.45], &p_arm);
    let mut max_nat = 0.0f32;
    let mut max_sup = 0.0f32;
    let mut max_arm = 0.0f32;
    for _ in 0..24 {
        s_nat.step(1.0 / 60.0, &rest, g, &p_nat);
        s_sup.step(1.0 / 60.0, &rest, g, &p_sup);
        s_arm.step(1.0 / 60.0, &rest, g, &p_arm);
        max_nat = max_nat.max(s_nat.displacements_mm()[0]);
        max_sup = max_sup.max(s_sup.displacements_mm()[0]);
        for mm in s_arm.displacements_mm() {
            max_arm = max_arm.max(mm);
        }
    }
    assert!(max_nat > 4.0 && max_nat <= 16.0, "max_nat={max_nat}");
    assert!(
        max_sup > 0.2 && max_sup < max_nat * 0.40,
        "max_sup={max_sup}, max_nat={max_nat}"
    );
    assert_eq!(max_arm, 0.0, "armored character must remain 0.000 mm");
}
