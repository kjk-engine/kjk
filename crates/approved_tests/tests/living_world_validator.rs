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
