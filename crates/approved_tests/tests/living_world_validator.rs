//! Approved tests for the Living World scene card renderer and deterministic
//! choreography validator (`kjk_game::living_world`).

use kjk_game::living_world::dump::{build_template_pack, render_scene_cards_md};
use kjk_game::living_world::schema::{
    BehaviorPreset, ChoreographyPack, NearbyNpc, NearbyPlaceable, NpcAssignment, NpcCard,
    PlaceableCard, RoomSummary, SCHEMA_VERSION, SceneDump, ScriptFlags, SuggestedCamera, Tone,
    validate_pack,
};

fn sample_cantina_scene() -> SceneDump {
    SceneDump {
        schema_version: SCHEMA_VERSION,
        game: "k1".into(),
        module: "tar_m02af".into(),
        area_resref: "tar_m02af".into(),
        area_name: "Upper City Cantina".into(),
        rooms: vec![RoomSummary {
            model: "m02af_01a".into(),
            position: [0.0, 0.0, 0.0],
        }],
        npcs: vec![
            NpcCard {
                id: "c00_patron_a".into(),
                instance_index: 0,
                tag: "patron_a".into(),
                template: "tar02_patron01".into(),
                name: "Cantina Patron".into(),
                appearance_id: Some(100),
                model_type: "B".into(),
                body_model: Some("n_commm".into()),
                head_model: Some("pmha01".into()),
                is_humanoid: true,
                is_hologram: false,
                faction: Some(5),
                is_hostile_hint: false,
                armed: false,
                position: [1.0, 1.0, 0.0],
                facing_deg: 0.0,
                room_hint: Some("m02af_01a".into()),
                conversation: Some("tar02_patron".into()),
                dialogue_sample: vec!["Did you hear about the Sith blockade?".into()],
                scripts: Vec::new(),
                script_flags: ScriptFlags::default(),
                nearby_placeables: Vec::new(),
                nearby_npcs: vec![NearbyNpc {
                    id: "c01_patron_b".into(),
                    name: "Cantina Patron".into(),
                    distance_m: 1.4,
                    relative_bearing_deg: 0.0,
                    mutually_facing: true,
                    same_faction: true,
                }],
            },
            NpcCard {
                id: "c01_patron_b".into(),
                instance_index: 1,
                tag: "patron_b".into(),
                template: "tar02_patron02".into(),
                name: "Cantina Patron".into(),
                appearance_id: Some(101),
                model_type: "B".into(),
                body_model: Some("n_commf".into()),
                head_model: Some("pfha01".into()),
                is_humanoid: true,
                is_hologram: false,
                faction: Some(5),
                is_hostile_hint: false,
                armed: false,
                position: [2.4, 1.0, 0.0],
                facing_deg: 180.0,
                room_hint: Some("m02af_01a".into()),
                conversation: None,
                dialogue_sample: Vec::new(),
                scripts: Vec::new(),
                script_flags: ScriptFlags::default(),
                nearby_placeables: Vec::new(),
                nearby_npcs: vec![NearbyNpc {
                    id: "c00_patron_a".into(),
                    name: "Cantina Patron".into(),
                    distance_m: 1.4,
                    relative_bearing_deg: 0.0,
                    mutually_facing: true,
                    same_faction: true,
                }],
            },
            NpcCard {
                id: "c02_mech".into(),
                instance_index: 2,
                tag: "mech".into(),
                template: "tar02_mech".into(),
                name: "Mechanic".into(),
                appearance_id: Some(102),
                model_type: "B".into(),
                body_model: Some("n_commm".into()),
                head_model: Some("pmha02".into()),
                is_humanoid: true,
                is_hologram: false,
                faction: Some(5),
                is_hostile_hint: false,
                armed: false,
                position: [6.0, 1.0, 0.0],
                facing_deg: 90.0,
                room_hint: Some("m02af_01a".into()),
                conversation: None,
                dialogue_sample: Vec::new(),
                scripts: Vec::new(),
                script_flags: ScriptFlags::default(),
                nearby_placeables: vec![NearbyPlaceable {
                    id: "p000_console".into(),
                    name: "Computer Terminal".into(),
                    tag: "console".into(),
                    template: "plc_comp01".into(),
                    distance_m: 1.2,
                    relative_bearing_deg: 0.0,
                    useable: true,
                    container: false,
                }],
                nearby_npcs: Vec::new(),
            },
            NpcCard {
                id: "c03_scripted_dancer".into(),
                instance_index: 3,
                tag: "dancer".into(),
                template: "tar02_dancer".into(),
                name: "Twi'lek Dancer".into(),
                appearance_id: Some(103),
                model_type: "B".into(),
                body_model: Some("n_twilekf".into()),
                head_model: None,
                is_humanoid: true,
                is_hologram: false,
                faction: Some(5),
                is_hostile_hint: false,
                armed: false,
                position: [12.0, 1.0, 0.0],
                facing_deg: 0.0,
                room_hint: Some("m02af_01a".into()),
                conversation: None,
                dialogue_sample: Vec::new(),
                scripts: vec![("ScriptHeartbeat".into(), "k_dance".into())],
                script_flags: ScriptFlags {
                    plays_animation: true,
                    moves_or_patrols: false,
                    starts_combat: false,
                    matched_routines: vec!["ActionPlayAnimation".into()],
                },
                nearby_placeables: Vec::new(),
                nearby_npcs: Vec::new(),
            },
            NpcCard {
                id: "c04_droid".into(),
                instance_index: 4,
                tag: "astromech".into(),
                template: "tar02_t3".into(),
                name: "Utility Droid".into(),
                appearance_id: Some(200),
                model_type: "S".into(),
                body_model: Some("c_drdastro".into()),
                head_model: None,
                is_humanoid: false,
                is_hologram: false,
                faction: Some(5),
                is_hostile_hint: false,
                armed: false,
                position: [8.0, 1.0, 0.0],
                facing_deg: 0.0,
                room_hint: Some("m02af_01a".into()),
                conversation: None,
                dialogue_sample: Vec::new(),
                scripts: Vec::new(),
                script_flags: ScriptFlags::default(),
                nearby_placeables: Vec::new(),
                nearby_npcs: Vec::new(),
            },
        ],
        placeables: vec![PlaceableCard {
            id: "p000_console".into(),
            instance_index: 10,
            tag: "console".into(),
            template: "plc_comp01".into(),
            name: "Computer Terminal".into(),
            position: [6.0, 2.2, 0.0],
            facing_deg: 270.0,
            useable: true,
            container: false,
        }],
        suggested_cameras: vec![SuggestedCamera {
            label: "shot_01".into(),
            position: [2.0, -3.5, 2.4],
            yaw_deg: 90.0,
            pitch_deg: -12.0,
            covers_npcs: vec!["c00_patron_a".into(), "c01_patron_b".into()],
            cmd: "camera 2.00 -3.50 2.40 90 -12; wait 10f; screenshot shot_01".into(),
        }],
    }
}

#[test]
fn starter_template_and_valid_choreography_pass_validation() {
    let scene = sample_cantina_scene();
    let template = build_template_pack(&scene);
    assert!(validate_pack(&scene, &template).is_valid());

    let valid = ChoreographyPack {
        schema_version: SCHEMA_VERSION,
        game: "k1".into(),
        module: "tar_m02af".into(),
        assignments: vec![
            NpcAssignment {
                npc_id: "c00_patron_a".into(),
                preset: BehaviorPreset::PairConversation,
                partner_ids: vec!["c01_patron_b".into()],
                target_placeable_id: None,
                tone: Some(Tone::Lively),
                facing_override_deg: None,
                clip_override: None,
                allow_script_override: false,
                confidence: 0.92,
                rationale: "Facing patron_b at 1.4m discussing Sith blockade".into(),
            },
            NpcAssignment {
                npc_id: "c01_patron_b".into(),
                preset: BehaviorPreset::PairConversation,
                partner_ids: vec!["c00_patron_a".into()],
                target_placeable_id: None,
                tone: Some(Tone::Lively),
                facing_override_deg: None,
                clip_override: None,
                allow_script_override: false,
                confidence: 0.92,
                rationale: "Reciprocal conversation partner for patron_a".into(),
            },
            NpcAssignment {
                npc_id: "c02_mech".into(),
                preset: BehaviorPreset::WorkConsole,
                partner_ids: Vec::new(),
                target_placeable_id: Some("p000_console".into()),
                tone: Some(Tone::Focused),
                facing_override_deg: None,
                clip_override: None,
                allow_script_override: false,
                confidence: 0.95,
                rationale: "Mechanic standing 1.2m directly in front of Computer Terminal".into(),
            },
            NpcAssignment {
                npc_id: "c03_scripted_dancer".into(),
                preset: BehaviorPreset::DoNotTouch,
                partner_ids: Vec::new(),
                target_placeable_id: None,
                tone: None,
                facing_override_deg: None,
                clip_override: None,
                allow_script_override: false,
                confidence: 1.0,
                rationale: "Already runs ActionPlayAnimation in heartbeat".into(),
            },
            NpcAssignment {
                npc_id: "c04_droid".into(),
                preset: BehaviorPreset::DoNotTouch,
                partner_ids: Vec::new(),
                target_placeable_id: None,
                tone: None,
                facing_override_deg: None,
                clip_override: None,
                allow_script_override: false,
                confidence: 1.0,
                rationale: "Non-humanoid astromech rig".into(),
            },
        ],
    };
    let rep = validate_pack(&scene, &valid);
    assert!(rep.is_valid(), "unexpected issues: {:?}", rep.issues);
    assert_eq!(rep.warning_count(), 0);
}

#[test]
fn validator_catches_script_lock_non_humanoid_reach_and_asymmetric_pair() {
    let scene = sample_cantina_scene();
    let bad = ChoreographyPack {
        schema_version: SCHEMA_VERSION,
        game: "k1".into(),
        module: "tar_m02af".into(),
        assignments: vec![
            // Asymmetric pair (patron_b doesn't list patron_a).
            NpcAssignment {
                npc_id: "c00_patron_a".into(),
                preset: BehaviorPreset::PairConversation,
                partner_ids: vec!["c01_patron_b".into()],
                target_placeable_id: None,
                tone: Some(Tone::Casual),
                facing_override_deg: None,
                clip_override: None,
                allow_script_override: false,
                confidence: 0.8,
                rationale: "test".into(),
            },
            // Out-of-reach console (> 2.5m away from patron_b).
            NpcAssignment {
                npc_id: "c01_patron_b".into(),
                preset: BehaviorPreset::WorkConsole,
                partner_ids: Vec::new(),
                target_placeable_id: Some("p000_console".into()),
                tone: None,
                facing_override_deg: None,
                clip_override: None,
                allow_script_override: false,
                confidence: 0.8,
                rationale: "test".into(),
            },
            NpcAssignment {
                npc_id: "c02_mech".into(),
                preset: BehaviorPreset::CasualIdleVariety,
                partner_ids: Vec::new(),
                target_placeable_id: None,
                tone: None,
                facing_override_deg: None,
                clip_override: None,
                allow_script_override: false,
                confidence: 0.8,
                rationale: "test".into(),
            },
            // Clobbers scripted dancer!
            NpcAssignment {
                npc_id: "c03_scripted_dancer".into(),
                preset: BehaviorPreset::CantinaPatron,
                partner_ids: Vec::new(),
                target_placeable_id: None,
                tone: None,
                facing_override_deg: None,
                clip_override: None,
                allow_script_override: false,
                confidence: 0.8,
                rationale: "test".into(),
            },
            // Assigns humanoid-only preset to astromech droid!
            NpcAssignment {
                npc_id: "c04_droid".into(),
                preset: BehaviorPreset::TinkerRepair,
                partner_ids: Vec::new(),
                target_placeable_id: Some("p000_console".into()),
                tone: None,
                facing_override_deg: None,
                clip_override: None,
                allow_script_override: false,
                confidence: 0.8,
                rationale: "test".into(),
            },
        ],
    };
    let rep = validate_pack(&scene, &bad);
    assert!(!rep.is_valid());
    assert!(
        rep.error_count() >= 5,
        "expected >=5 errors, got {}: {:?}",
        rep.error_count(),
        rep.issues
    );
}

#[test]
fn scene_cards_markdown_renders_rooms_locks_and_cameras() {
    let scene = sample_cantina_scene();
    let md = render_scene_cards_md(&scene);
    assert!(md.contains("Upper City Cantina"));
    assert!(md.contains("Room `m02af_01a`"));
    assert!(md.contains("[LOCK:SCRIPTED]"));
    assert!(md.contains("[NON-HUMANOID]"));
    assert!(md.contains("Did you hear about the Sith blockade?"));
    assert!(md.contains("p000_console"));
    assert!(md.contains("screenshot shot_01"));
}

#[test]
fn director_triggers_directional_bump_recoil_glare_and_cooldown() {
    use glam::Vec3;
    use kjk_game::living_world::director::{ActorSample, Director};
    use sim::SimId;

    let mut dir = Director::default();
    let player_id = SimId(1);
    let npc_id = SimId(2);

    // Frame 1: player approaching NPC from the NPC's left (+Y when NPC faces +X).
    let f1 = [
        ActorSample {
            id: player_id,
            instance_index: None,
            origin: [0.0, 1.0, 0.0],
            head_world: Vec3::new(0.0, 1.0, 1.65),
            facing_rad: -std::f32::consts::FRAC_PI_2,
            is_player_or_party: true,
            armed_or_fighting: false,
            idle_eligible: false,
            bump_eligible: false,
        },
        ActorSample {
            id: npc_id,
            instance_index: Some(0),
            origin: [0.0, 0.0, 0.0],
            head_world: Vec3::new(0.0, 0.0, 1.65),
            facing_rad: 0.0, // facing +X; +Y is NPC's left shoulder
            is_player_or_party: false,
            armed_or_fighting: false,
            idle_eligible: true,
            bump_eligible: true,
        },
    ];
    dir.prepare("test_mod", 1000.0, &f1);

    // Frame 2 (100ms later): player runs up to capsule contact (~0.95m, speed ~4 m/s).
    let mut f2 = f1;
    f2[0].origin = [0.0, 0.95, 0.0];
    f2[0].head_world = Vec3::new(0.0, 0.95, 1.65);
    dir.prepare("test_mod", 1050.0, &f2);

    let d_hit = dir.directive(&f2[1], 1250.0, (65.0, 25.0));
    assert!(
        d_hit.flinches.len() >= 1,
        "expected directional bump flinch at capsule contact"
    );
    assert_eq!(d_hit.flinches[0].0, sim::combat::Location::ArmLeft);
    assert!(
        d_hit.urgent_gaze && d_hit.gaze_target().is_some(),
        "expected urgent glare"
    );
    assert!(
        d_hit.acting.is_some(),
        "expected annoyed glance/reaction clip"
    );

    // Instant yield: when NPC becomes ineligible (e.g., enters dialogue/combat),
    // director emits zero directives immediately.
    let mut busy = f2[1];
    busy.idle_eligible = false;
    busy.bump_eligible = false;
    let d_busy = dir.directive(&busy, 1250.0, (65.0, 25.0));
    assert!(d_busy.flinches.is_empty());
    assert!(d_busy.acting.is_none());
    assert!(d_busy.gaze_target().is_none());
}

#[test]
fn director_alternates_pair_conversation_and_tracks_partner_gaze() {
    use glam::Vec3;
    use kjk_game::living_world::director::{ActorSample, Director};
    use sim::SimId;

    let scene = sample_cantina_scene();
    let pack = ChoreographyPack {
        schema_version: SCHEMA_VERSION,
        game: "k1".into(),
        module: "tar_m02af".into(),
        assignments: vec![
            NpcAssignment {
                npc_id: "c00_patron_a".into(),
                preset: BehaviorPreset::PairConversation,
                partner_ids: vec!["c01_patron_b".into()],
                target_placeable_id: None,
                tone: Some(Tone::Lively),
                facing_override_deg: None,
                clip_override: None,
                allow_script_override: false,
                confidence: 0.95,
                rationale: "pair".into(),
            },
            NpcAssignment {
                npc_id: "c01_patron_b".into(),
                preset: BehaviorPreset::PairConversation,
                partner_ids: vec!["c00_patron_a".into()],
                target_placeable_id: None,
                tone: Some(Tone::Lively),
                facing_override_deg: None,
                clip_override: None,
                allow_script_override: false,
                confidence: 0.95,
                rationale: "pair".into(),
            },
            NpcAssignment {
                npc_id: "c02_mech".into(),
                preset: BehaviorPreset::WorkConsole,
                partner_ids: Vec::new(),
                target_placeable_id: Some("p000_console".into()),
                tone: Some(Tone::Focused),
                facing_override_deg: None,
                clip_override: None,
                allow_script_override: false,
                confidence: 0.95,
                rationale: "console".into(),
            },
            NpcAssignment {
                npc_id: "c03_scripted_dancer".into(),
                preset: BehaviorPreset::DoNotTouch,
                partner_ids: Vec::new(),
                target_placeable_id: None,
                tone: None,
                facing_override_deg: None,
                clip_override: None,
                allow_script_override: false,
                confidence: 1.0,
                rationale: "scripted".into(),
            },
            NpcAssignment {
                npc_id: "c04_droid".into(),
                preset: BehaviorPreset::DoNotTouch,
                partner_ids: Vec::new(),
                target_placeable_id: None,
                tone: None,
                facing_override_deg: None,
                clip_override: None,
                allow_script_override: false,
                confidence: 1.0,
                rationale: "droid".into(),
            },
        ],
    };

    let mut dir = Director::default();
    assert!(dir.load_in_memory(&scene, &pack));

    let a = ActorSample {
        id: SimId(10),
        instance_index: Some(0),
        origin: [1.0, 1.0, 0.0],
        head_world: Vec3::new(1.0, 1.0, 1.65),
        facing_rad: 0.0,
        is_player_or_party: false,
        armed_or_fighting: false,
        idle_eligible: true,
        bump_eligible: true,
    };
    let b = ActorSample {
        id: SimId(11),
        instance_index: Some(1),
        origin: [2.4, 1.0, 0.0],
        head_world: Vec3::new(2.4, 1.0, 1.65),
        facing_rad: std::f32::consts::PI,
        is_player_or_party: false,
        armed_or_fighting: false,
        idle_eligible: true,
        bump_eligible: true,
    };
    let mech = ActorSample {
        id: SimId(12),
        instance_index: Some(2),
        origin: [6.0, 1.0, 0.0],
        head_world: Vec3::new(6.0, 1.0, 1.65),
        facing_rad: std::f32::consts::FRAC_PI_2,
        is_player_or_party: false,
        armed_or_fighting: false,
        idle_eligible: true,
        bump_eligible: true,
    };
    let dancer = ActorSample {
        id: SimId(13),
        instance_index: Some(3),
        origin: [12.0, 1.0, 0.0],
        head_world: Vec3::new(12.0, 1.0, 1.65),
        facing_rad: 0.0,
        is_player_or_party: false,
        armed_or_fighting: false,
        idle_eligible: true,
        bump_eligible: true,
    };

    dir.prepare("tar_m02af", 10_000.0, &[a, b, mech, dancer]);
    let da = dir.directive(&a, 10_000.0, (65.0, 25.0));
    let db = dir.directive(&b, 10_000.0, (65.0, 25.0));
    let dm = dir.directive(&mech, 10_000.0, (65.0, 25.0));
    let dd = dir.directive(&dancer, 10_000.0, (65.0, 25.0));

    // Partners gaze directly at each other's head!
    assert_eq!(da.gaze_target().expect("a gaze"), b.head_world);
    assert_eq!(db.gaze_target().expect("b gaze"), a.head_world);
    // Mechanic gazes at console prop!
    let mg = dm.gaze_target().expect("mech gaze");
    assert!((mg.x - 6.0).abs() < 0.01 && (mg.y - 2.2).abs() < 0.01);
    // Safety-locked dancer receives no ambient clip!
    assert!(dd.acting.is_none());
}

#[test]
fn director_glances_at_passing_player_and_smoothly_turns_misaligned_pairs() {
    use glam::Vec3;
    use kjk_game::living_world::director::{ActorSample, Director};
    use sim::SimId;

    let scene = sample_cantina_scene();
    let mut pack = build_template_pack(&scene);
    pack.assignments[0].preset = BehaviorPreset::PairConversation;
    pack.assignments[0].partner_ids = vec!["c01_patron_b".into()];
    pack.assignments[1].preset = BehaviorPreset::PairConversation;
    pack.assignments[1].partner_ids = vec!["c00_patron_a".into()];

    let mut dir = Director::default();
    assert!(dir.load_in_memory(&scene, &pack));

    // Patron A spawns facing 180 deg AWAY from Patron B (+X is toward B, A starts at 180 deg).
    let a = ActorSample {
        id: SimId(10),
        instance_index: Some(0),
        origin: [1.0, 1.0, 0.0],
        head_world: Vec3::new(1.0, 1.0, 1.65),
        facing_rad: std::f32::consts::PI,
        is_player_or_party: false,
        armed_or_fighting: false,
        idle_eligible: true,
        bump_eligible: true,
    };
    let b = ActorSample {
        id: SimId(11),
        instance_index: Some(1),
        origin: [2.4, 1.0, 0.0],
        head_world: Vec3::new(2.4, 1.0, 1.65),
        facing_rad: std::f32::consts::PI,
        is_player_or_party: false,
        armed_or_fighting: false,
        idle_eligible: true,
        bump_eligible: true,
    };
    // Solo bystander facing +X; player walks past 3.0m in front of them.
    let bystander = ActorSample {
        id: SimId(20),
        instance_index: Some(2),
        origin: [10.0, 10.0, 0.0],
        head_world: Vec3::new(10.0, 10.0, 1.65),
        facing_rad: 0.0,
        is_player_or_party: false,
        armed_or_fighting: false,
        idle_eligible: true,
        bump_eligible: true,
    };
    let mut player = ActorSample {
        id: SimId(1),
        instance_index: None,
        origin: [13.0, 9.5, 0.0],
        head_world: Vec3::new(13.0, 9.5, 1.65),
        facing_rad: std::f32::consts::FRAC_PI_2,
        is_player_or_party: true,
        armed_or_fighting: false,
        idle_eligible: false,
        bump_eligible: false,
    };

    dir.prepare("tar_m02af", 1000.0, &[a, b, bystander, player]);
    let da0 = dir.directive(&a, 1000.0, (65.0, 25.0));
    // Starts at its current yaw (no instant 180 deg snap!).
    assert!((da0.facing_deg.unwrap().abs() - 180.0).abs() < 1.0);

    // 100ms later, player is moving past bystander, and A has turned smoothly (~12 deg, not 180!).
    player.origin = [13.0, 10.0, 0.0];
    player.head_world = Vec3::new(13.0, 10.0, 1.65);
    dir.prepare("tar_m02af", 1100.0, &[a, b, bystander, player]);

    let da1 = dir.directive(&a, 1100.0, (65.0, 25.0));
    let turn_step = (da1.facing_deg.unwrap().abs() - 180.0).abs();
    assert!(
        turn_step > 5.0 && turn_step < 25.0,
        "expected smooth ~12 deg turn, got {turn_step}"
    );

    let dbyst = dir.directive(&bystander, 1100.0, (65.0, 25.0));
    assert_eq!(
        dbyst.gaze_target(),
        Some(player.head_world),
        "bystander should glance at passing player 3m away"
    );
}
