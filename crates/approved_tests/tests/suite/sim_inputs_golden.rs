//! Synthetic cross-platform golden tests for every simulation-input boundary.
//!
//! Runs with zero game installs so CI and release gates can verify bit-exact
//! parity between x86_64 and aarch64 across:
//! - Jedi Academy GLA sole evaluation (`session::ja_anims::table_of`),
//! - Jedi Academy BSP start pose and collision (`asset_ja::level::start_pose`,
//!   `asset_ja::level_collision::collision`),
//! - Recipe map `module.ifo` entry facing (`map_build::kotor::ifo`),
//! - WAV PCM and MP3 duration parsing (`fmt_odyssey::wav::Wav::duration_ms`,
//!   including Xing/VBRI header frames, ID3v1/APETAGEX footers, and 2-frame sync),
//! - Compositional script digests, host-authoritative voice adoption, and
//!   split animation mismatch reporting (`sim::Announcement`),
//! - Deterministic `fmax`/`fmin` and NaN canonicalization (`sim_core::wire::Writer::f32`).

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::Arc;

use fmt_ja::animation_cfg::{AnimationConfig, Sequence as CfgSequence};
use fmt_ja::bsp::{Brush, BrushSide, Bsp, Entity, Model, Plane, STOPS_ALL, STOPS_BODIES, Shader};
use fmt_ja::ghoul2::{Bone, Gla};
use fmt_odyssey::dlg::{Call, Dlg, Kind, Link, Node, NodeFade};
use fmt_odyssey::gff::LocString;
use fmt_odyssey::wav::Wav;
use level_data::map::{MapFile, MapRoom, RoomSource};
use script_ncs::catalog::Catalog;
use sim::module::{ModuleData, Spot};
use sim::motion::{AnimDigests, AnimTable};
use sim::script::{Library, Talents};
use sim::{AnimMismatch, Announcement, Level, Mismatch, SimWorld, WorldConfig};
use sim_core::math::{fmax, fmin};
use sim_core::wire::Writer;

fn hex(bytes: &[u8; 32]) -> String {
    let mut out = String::with_capacity(64);
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// Builds a deterministic 7-bone synthetic GLA skeleton whose rotations and
/// translations exercise quaternion normalization, multiplication, and vector
/// rotation on non-axis-aligned angles (the exact path where glam SSE2 and
/// NEON previously diverged on `ltalus`/`rtalus`).
fn synthetic_gla_and_cfg() -> (Gla, AnimationConfig) {
    let identity = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
    ];
    let bone = |name: &str, parent: i32, offset: [f32; 3], children: Vec<i32>| Bone {
        name: name.to_string(),
        flags: 0,
        parent,
        base_pose: [
            [1.0, 0.0, 0.0, offset[0]],
            [0.0, 1.0, 0.0, offset[1]],
            [0.0, 0.0, 1.0, offset[2]],
        ],
        base_pose_inverse: [
            [1.0, 0.0, 0.0, -offset[0]],
            [0.0, 1.0, 0.0, -offset[1]],
            [0.0, 0.0, 1.0, -offset[2]],
        ],
        children,
    };
    let bones = vec![
        Bone {
            name: "model_root".to_string(),
            flags: 0,
            parent: -1,
            base_pose: identity,
            base_pose_inverse: identity,
            children: vec![1],
        },
        bone("pelvis", 0, [0.0, 0.0, 34.5], vec![2, 5]),
        bone("lfemur", 1, [4.25, -0.75, 31.0], vec![3]),
        bone("ltibia", 2, [5.1, 1.2, 16.25], vec![4]),
        bone("ltalus", 3, [5.4, -2.35, 3.1], vec![]),
        bone("rfemur", 1, [-4.25, 0.75, 31.0], vec![6]),
        bone("rtibia", 5, [-5.1, -1.2, 16.25], vec![7]),
        bone("rtalus", 6, [-5.4, 2.35, 3.1], vec![]),
    ];

    // Deterministic pool entries encoded as 7 u16s per compressed bone:
    // 4 quaternion components (mapped from 0..=65535 to -2..2) and 3 offsets
    // (mapped from 0..=65535 to -512..512).
    let frame_count = 16usize;
    let bone_count = bones.len();
    let mut pool = Vec::with_capacity(frame_count * bone_count);
    let mut frames = Vec::with_capacity(frame_count * bone_count);
    let mut state = 0x9e37_79b9_7f4a_7c15u64;
    let mut next_u16 = || -> u16 {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (state >> 32) as u16
    };
    for frame in 0..frame_count {
        for b in 0..bone_count {
            let entry = [
                // Keep quaternion components away from zero so normalization is non-degenerate.
                0x4000u16.wrapping_add(next_u16() >> 1),
                0x4000u16.wrapping_add(next_u16() >> 1),
                0x4000u16.wrapping_add(next_u16() >> 1),
                0x6000u16.wrapping_add(next_u16() >> 2),
                // Small translations around 32768 (zero offset in GLA 16-bit encoding).
                32768u16.wrapping_add((next_u16() & 0x07ff).wrapping_sub(0x0400)),
                32768u16.wrapping_add((next_u16() & 0x07ff).wrapping_sub(0x0400)),
                32768u16.wrapping_add((next_u16() & 0x07ff).wrapping_sub(0x0400)),
            ];
            let idx = (frame * bone_count + b) as u32;
            pool.push(entry);
            frames.push(idx);
        }
    }

    let gla = Gla {
        name: "models/players/_humanoid/_humanoid.gla".to_string(),
        scale: 1.0,
        bones,
        frame_count,
        frames,
        pool,
    };

    let seq = |name: &str, first: i32, count: i32, loop_frame: i32, fps: i32| CfgSequence {
        name: name.to_string(),
        first_frame: first,
        frame_count: count,
        loop_frame,
        frames_per_second: fps,
    };
    let cfg = AnimationConfig {
        sequences: vec![
            seq("BOTH_STAND1", 0, 4, 0, 20),
            seq("BOTH_RUN1", 2, 6, 0, 25),
            seq("BOTH_WALK1", 4, 5, 0, 15),
            seq("BOTH_JUMP1", 6, 4, -1, 20),
            seq("BOTH_LAND1", 8, 3, -1, 30),
            seq("BOTH_CROUCH1IDLE", 1, 3, 0, 12),
            seq("BOTH_ROLL_F", 3, 5, -1, -20),
            seq("BOTH_ATTACK1", 5, 6, -1, 24),
            seq("BOTH_DEATH1", 10, 4, -1, 18),
            seq("TORSO_WEAPONREADY1", 7, 3, 0, 20),
        ],
        bad_lines: Vec::new(),
    };
    (gla, cfg)
}

/// Builds a synthetic BSP with a non-cardinal `info_player_start` yaw (`33.3°`)
/// and two solid brushes (one floor, one player-blocking step).
fn synthetic_bsp() -> Bsp {
    let cuboid_planes = |min: [f32; 3], max: [f32; 3]| -> [Plane; 6] {
        [
            Plane {
                normal: [-1.0, 0.0, 0.0],
                dist: -min[0],
            },
            Plane {
                normal: [1.0, 0.0, 0.0],
                dist: max[0],
            },
            Plane {
                normal: [0.0, -1.0, 0.0],
                dist: -min[1],
            },
            Plane {
                normal: [0.0, 1.0, 0.0],
                dist: max[1],
            },
            Plane {
                normal: [0.0, 0.0, -1.0],
                dist: -min[2],
            },
            Plane {
                normal: [0.0, 0.0, 1.0],
                dist: max[2],
            },
        ]
    };
    let mut planes = Vec::new();
    planes.extend_from_slice(&cuboid_planes([-256.0, -256.0, -16.0], [256.0, 256.0, 0.0]));
    planes.extend_from_slice(&cuboid_planes([32.0, -48.0, 0.0], [96.0, 48.0, 16.0]));

    let brush_sides: Vec<BrushSide> = (0..12)
        .map(|i| BrushSide {
            plane: i as u32,
            shader: if i < 6 { 0 } else { 1 },
        })
        .collect();

    Bsp {
        entities: vec![
            Entity(vec![("classname".to_string(), "worldspawn".to_string())]),
            Entity(vec![
                ("classname".to_string(), "info_player_start".to_string()),
                ("origin".to_string(), "12.5 -44.25 64.0".to_string()),
                ("angle".to_string(), "33.3".to_string()),
            ]),
        ],
        shaders: vec![
            fmt_ja::bsp::Shader {
                name: "textures/common/caulk".to_string(),
                surface_flags: 0,
                content_flags: STOPS_ALL,
            },
            Shader {
                name: "textures/common/playerclip".to_string(),
                surface_flags: 0,
                content_flags: STOPS_BODIES,
            },
        ],
        planes,
        models: vec![Model {
            min: [-256.0, -256.0, -16.0],
            max: [256.0, 256.0, 16.0],
            surfaces: (0, 0),
            brushes: (0, 2),
        }],
        brushes: vec![
            Brush {
                sides: (0, 6),
                shader: 0,
            },
            Brush {
                sides: (6, 6),
                shader: 1,
            },
        ],
        brush_sides,
        ..Bsp::default()
    }
}

/// Builds a synthetic 16-bit mono PCM WAV of `duration_ms` at `sample_rate`.
fn synthetic_pcm_wav(sample_rate: u32, duration_ms: u32) -> Vec<u8> {
    let samples = (u64::from(sample_rate) * u64::from(duration_ms) / 1000) as u32;
    let data_bytes = samples * 2;
    let riff_size = 36 + data_bytes;
    let mut out = Vec::with_capacity(44 + data_bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_size.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&(sample_rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    out.resize(out.len() + data_bytes as usize, 0);
    out
}

/// Builds one valid MPEG-1 Layer III 128 kbps 44100 Hz stereo frame (417 bytes).
fn synthetic_mp3_frame_opts(xing_tag: Option<&[u8; 4]>, crc: bool) -> Vec<u8> {
    // Header: 0xFF 0xFB (MPEG1 Layer III, no CRC) or 0xFF 0xFA (with 2-byte CRC),
    // 0x90 (128 kbps, 44100 Hz, no pad), 0x00 (stereo).
    // Frame length = floor(144 * 128000 / 44100) = 417 bytes, 1152 samples (~26.122 ms).
    let mut frame = vec![0u8; 417];
    frame[0] = 0xff;
    frame[1] = if crc { 0xfa } else { 0xfb };
    frame[2] = 0x90;
    frame[3] = 0x00;
    if let Some(tag) = xing_tag {
        // Side info for MPEG-1 stereo is 32 bytes, plus 2 bytes when CRC-protected.
        let offset = 4 + if crc { 2 } else { 0 } + 32;
        frame[offset..offset + 4].copy_from_slice(tag);
    }
    frame
}

fn synthetic_mp3_frame(xing_tag: Option<&[u8; 4]>) -> Vec<u8> {
    synthetic_mp3_frame_opts(xing_tag, false)
}

/// Wraps raw MP3 bytes in the 58-byte fake-RIFF Odyssey voice prefix (`0xFF 0xF3 0x60 0xC4`
/// or plain RIFF-wrapped MP3). `Wav::parse` also accepts raw MP3 prefixed by BioWare's
/// 470-byte / 58-byte headers or raw MPEG frames directly.
fn synthetic_kotor_mp3_wav(mp3: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; 58];
    // BioWare MP3-in-WAV header starts with `0xFF 0xF3 0x60 0xC4` at offset 0 and raw MP3 at 58.
    out[0..4].copy_from_slice(&[0xff, 0xf3, 0x60, 0xc4]);
    out.extend_from_slice(mp3);
    out
}

fn synthetic_node(vo: &str, strref: u32) -> Node {
    Node {
        text: LocString {
            strref,
            strings: Vec::new(),
        },
        speaker: String::new(),
        listener: String::new(),
        script: Call::default(),
        script2: Call::default(),
        vo: vo.to_string(),
        sound: String::new(),
        delay: None,
        wait_flags: 0,
        camera_angle: 0,
        camera_id: -1,
        camera_animation: 0,
        camera_fov: 0.0,
        cam_height: 0.0,
        target_height: 0.0,
        cam_vid_effect: -1,
        fade: NodeFade::default(),
        quest: String::new(),
        quest_entry: 0,
        plot_index: -1,
        plot_xp: 0.0,
        anims: Vec::new(),
        unskippable: false,
        alien_race: 0,
        emotion: 0,
        links: Vec::new(),
    }
}

fn synthetic_dialogue() -> BTreeMap<String, Dlg> {
    let dlg = Dlg {
        entries: vec![
            synthetic_node("vo_alpha", 100),
            synthetic_node("vo_beta", 101),
        ],
        replies: Vec::new(),
        starts: vec![Link {
            index: 0,
            active: Call::default(),
            active2: Call::default(),
            logic: 0,
            not: false,
            not2: false,
            is_child: false,
        }],
        kind: Kind::Cinematic,
        computer: 0,
        skippable: true,
        on_end: String::new(),
        on_abort: String::new(),
        camera_model: String::new(),
        animated_cut: false,
        old_hit_check: false,
        unequip_items: false,
        unequip_headgear: false,
        stunts: Vec::new(),
        alien_race_owner: 0,
        ambient_track: String::new(),
    };
    BTreeMap::from([("syn_talk".to_string(), dlg)])
}

#[test]
fn sim_inputs_golden() {
    approved_tests::init_stage_plugins();

    // 1. Synthetic GLA -> deterministic scalar AnimTable & split digests.
    let (gla, cfg) = synthetic_gla_and_cfg();
    let anims = session::ja_anims::table_of(&gla, &cfg);
    let anim_digests = anims.digests();
    assert!(
        !anim_digests.stand_in,
        "synthetic GLA table must not be stand-in"
    );
    assert_eq!(anims.digest(), anim_digests.whole);

    // 2. Synthetic BSP -> start_pose + collision digest.
    let bsp = synthetic_bsp();
    let (spawn, yaw) = asset_ja::level::start_pose(&bsp).expect("synthetic BSP has start_pose");
    let mut start_hasher = blake3::Hasher::new();
    for v in spawn {
        start_hasher.update(&v.to_bits().to_le_bytes());
    }
    start_hasher.update(&yaw.to_bits().to_le_bytes());
    let bsp_start_pose = hex(start_hasher.finalize().as_bytes());
    let bsp_col = asset_ja::level_collision::collision(&bsp);
    let bsp_collision = bsp_col.level.digest().to_string();

    // 3. Synthetic recipe map -> module.ifo bytes digest.
    let map = MapFile {
        module: "syn_m01aa".to_string(),
        title: "Synthetic Cross-Arch Test".to_string(),
        base: "end_m01aa".to_string(),
        entry: [1.25, -2.5, 0.5],
        entry_facing: 37.1,
        module_scripts: BTreeMap::from([("Mod_OnModLoad".to_string(), "syn_onload".to_string())]),
        ja_sky: None,
        rooms: vec![MapRoom {
            source: RoomSource::Kotor {
                model: "m01aa_01a".to_string(),
            },
            from: [0.0, 0.0, 0.0],
            position: [0.0, 0.0, 0.0],
            yaw: 90.0,
            dry: true,
        }],
    };
    let ifo_bytes = map_build::kotor::ifo(&map).write();
    let map_ifo = hex(blake3::hash(&ifo_bytes).as_bytes());

    // 4. Synthetic PCM WAV + MP3 duration hardening (Xing, ID3v1, APETAGEX, 2-frame sync).
    let pcm_bytes = synthetic_pcm_wav(22_050, 1000);
    let pcm = Wav::parse(&pcm_bytes).expect("PCM WAV parses");
    let pcm_ms = pcm.duration_ms().expect("PCM duration_ms");
    assert_eq!(pcm_ms, 1000);

    let frame = synthetic_mp3_frame(None);
    let xing = synthetic_mp3_frame(Some(b"Xing"));
    let info = synthetic_mp3_frame(Some(b"Info"));

    let mut plain_mp3 = Vec::new();
    plain_mp3.extend_from_slice(&frame);
    plain_mp3.extend_from_slice(&frame);
    let plain_ms = Wav::parse(&synthetic_kotor_mp3_wav(&plain_mp3))
        .expect("plain MP3 parses")
        .duration_ms()
        .expect("plain MP3 duration");
    assert_eq!(plain_ms, 52);

    let mut xing_mp3 = Vec::new();
    xing_mp3.extend_from_slice(&xing);
    xing_mp3.extend_from_slice(&frame);
    xing_mp3.extend_from_slice(&frame);
    let xing_ms = Wav::parse(&synthetic_kotor_mp3_wav(&xing_mp3))
        .expect("Xing MP3 parses")
        .duration_ms()
        .expect("Xing MP3 duration");
    assert_eq!(
        xing_ms, plain_ms,
        "Xing metadata frame must not inflate duration"
    );

    // CRC-protected Xing frame (header[1] = 0xFA -> 2-byte CRC before side info).
    let crc_xing = synthetic_mp3_frame_opts(Some(b"Xing"), true);
    let mut crc_xing_mp3 = Vec::new();
    crc_xing_mp3.extend_from_slice(&crc_xing);
    crc_xing_mp3.extend_from_slice(&frame);
    crc_xing_mp3.extend_from_slice(&frame);
    let crc_xing_ms = Wav::parse(&synthetic_kotor_mp3_wav(&crc_xing_mp3))
        .expect("CRC Xing MP3 parses")
        .duration_ms()
        .expect("CRC Xing MP3 duration");
    assert_eq!(
        crc_xing_ms, plain_ms,
        "CRC-protected Xing frame must not inflate duration"
    );

    let mut tagged_mp3 = Vec::new();
    // Leading false sync noise before the real 2-frame stream.
    tagged_mp3.extend_from_slice(&[0x00, 0xff, 0xfb, 0x90, 0x00, 0x11, 0x22]);
    tagged_mp3.extend_from_slice(&info);
    tagged_mp3.extend_from_slice(&frame);
    tagged_mp3.extend_from_slice(&frame);
    // Append an APEv2 tag with header + footer (bit 31 set in footer flags) containing
    // fake 0xFF 0xFB sync bytes inside the header, followed by an ID3v1 TAG block.
    let mut ape = vec![0u8; 64];
    ape[0..8].copy_from_slice(b"APETAGEX");
    ape[12..16].copy_from_slice(&32u32.to_le_bytes()); // tag size (items + footer)
    ape[16..20].copy_from_slice(&0u32.to_le_bytes());
    ape[20..24].copy_from_slice(&[0xff, 0xfb, 0x90, 0x00]);
    ape[32..40].copy_from_slice(b"APETAGEX");
    ape[44..48].copy_from_slice(&32u32.to_le_bytes());
    ape[52..56].copy_from_slice(&(1u32 << 31).to_le_bytes()); // header present flag
    tagged_mp3.extend_from_slice(&ape);
    let mut id3v1 = vec![0u8; 128];
    id3v1[0..3].copy_from_slice(b"TAG");
    id3v1[10..14].copy_from_slice(&[0xff, 0xfb, 0x90, 0x00]);
    tagged_mp3.extend_from_slice(&id3v1);
    let tagged_ms = Wav::parse(&synthetic_kotor_mp3_wav(&tagged_mp3))
        .expect("tagged MP3 parses")
        .duration_ms()
        .expect("tagged MP3 duration");
    assert_eq!(
        tagged_ms, plain_ms,
        "Info frame, leading false sync, and trailing APETAGEX/ID3v1 must not change duration"
    );

    let mut wav_hasher = blake3::Hasher::new();
    for ms in [pcm_ms, plain_ms, xing_ms, tagged_ms] {
        wav_hasher.update(&ms.to_le_bytes());
    }
    let wav_durations = hex(wav_hasher.finalize().as_bytes());

    let computed = [
        ("anim_lengths", hex(&anim_digests.lengths)),
        (
            "anim_skeleton",
            anim_digests
                .skeleton
                .as_ref()
                .map_or_else(|| "none".to_string(), hex),
        ),
        ("anim_soles", hex(&anim_digests.soles)),
        ("anim_whole", hex(&anim_digests.whole)),
        ("bsp_collision", bsp_collision),
        ("bsp_start_pose", bsp_start_pose),
        ("map_ifo", map_ifo),
        ("wav_durations", wav_durations),
    ];

    if let Ok(path) = std::env::var("KJK_SIM_INPUTS_DIGESTS") {
        let mut lines = String::new();
        for (k, v) in &computed {
            let _ = writeln!(lines, "{k}={v}");
        }
        std::fs::write(&path, lines).unwrap_or_else(|err| panic!("failed to write {path}: {err}"));
    }

    for (k, v) in &computed {
        println!("{k}={v}");
    }

    // Pinned cross-architecture golden digests (must match identically on x86_64 and aarch64).
    const PINNED: [(&str, &str); 8] = [
        (
            "anim_lengths",
            "53dc1eede77377f41d6f6bdd2e90f51982b7da942ad791df4de419c64905ff8a",
        ),
        ("anim_skeleton", "none"),
        (
            "anim_soles",
            "1fe3cadafb2438b43188fa0ff3c0dc93b34fa3bce65b4464f1095d26f043f5d4",
        ),
        (
            "anim_whole",
            "c799ea172e9f36351e840496847b4333747632bdb5facde6d2e8bb380591d54a",
        ),
        (
            "bsp_collision",
            "15ae8a44fe0a6697ea8d09262545d21560811d6ffd0e88cf5954f1319889fcc3",
        ),
        (
            "bsp_start_pose",
            "efb8aba840255fa0506ad27a68115fd1d6bdef794a5a73e4c67fec30d36b569e",
        ),
        (
            "map_ifo",
            "48e085dfec55af9ab8fa55ffaa88df44d6892bf7f93b3a6a2f5174bb7802846a",
        ),
        (
            "wav_durations",
            "08fac74475f1ae4779326836fa819a0998e01995fe527d5a93d42a2ab61ad4ba",
        ),
    ];
    for ((k, got), (pk, want)) in computed.iter().zip(PINNED.iter()) {
        assert_eq!(k, pk);
        assert_eq!(
            got.as_str(),
            *want,
            "sim-input golden digest `{k}` drifted: got {got}, pinned {want}"
        );
    }
}

#[test]
fn voice_adoption_and_split_mismatch_diagnostics() {
    approved_tests::init_stage_plugins();

    let dialogues = synthetic_dialogue();
    let host_lib = Library::new(Catalog::default(), BTreeMap::new(), Talents::default())
        .with_dialogues(
            dialogues.clone(),
            BTreeMap::from([
                ("vo_alpha".to_string(), 1234),
                ("vo_beta".to_string(), 5678),
            ]),
        );
    // Client is missing `vo_beta` (mirrors Mac Steam K1 having 13,797 vs Windows 13,799 voice files).
    let client_lib = Library::new(Catalog::default(), BTreeMap::new(), Talents::default())
        .with_dialogues(dialogues, BTreeMap::from([("vo_alpha".to_string(), 1234)]));

    assert_eq!(
        host_lib.digests().code,
        client_lib.digests().code,
        "code digest must be independent of voice durations"
    );
    assert_ne!(
        host_lib.digests().voices,
        client_lib.digests().voices,
        "voice digest must reflect missing client voice file"
    );
    assert_ne!(host_lib.digest(), client_lib.digest());

    let module = ModuleData {
        game: "k1".to_string(),
        name: "syn_m01aa".to_string(),
        title: String::new(),
        area: "syn_m01aa".to_string(),
        area_title: String::new(),
        area_tag: String::new(),
        minutes_per_hour: 2,
        entry: Spot {
            position: [0.0; 3],
            yaw: 0.0,
        },
        placements: Vec::new(),
        templates: Default::default(),
        repute: Default::default(),
        force_costs: Vec::new(),
        force_items: Vec::new(),
        globals: BTreeMap::new(),
        module_scripts: Vec::new(),
        area_scripts: Vec::new(),
        players: 1,
        map: None,
        traps: Vec::new(),
        bags: Vec::new(),
        area_stealth: Default::default(),
        ranges: Default::default(),
        force: Default::default(),
        disable_transit: false,
        unescapable: false,
        encounter_tables: Default::default(),
    };
    let host_level = Level::arena()
        .with_module(module.clone())
        .with_scripts(Arc::new(host_lib));
    let client_level = Level::arena()
        .with_module(module.clone())
        .with_scripts(Arc::new(client_lib));

    let mut world =
        SimWorld::new(WorldConfig::one_seat(), host_level.clone()).expect("synthetic world builds");
    let snap = world.snapshot();
    let announcement = Announcement::new(&host_level, None, &snap).expect("announcement builds");

    // Round-trip through KJKA v7 wire encoding.
    let encoded = announcement.encode();
    let decoded = Announcement::decode(&encoded).expect("KJKA v7 decodes");
    assert_eq!(decoded, announcement);
    assert_eq!(decoded.voice_durations, Some(vec![Some(1234), Some(5678)]));
    assert!(decoded.anim_parts.is_some());

    // Without adoption, client fails with Mismatch::Voices.
    assert!(
        decoded
            .check_all(&client_level)
            .iter()
            .any(|m| matches!(m, Mismatch::Voices { .. }))
    );

    // Adopting host durations makes client match bit-for-bit.
    let adopted = decoded.adopt_voices(client_level.clone());
    assert!(
        decoded.check_all(&adopted).is_empty(),
        "adopted client level must match host announcement cleanly"
    );
    assert_eq!(adopted.digests().scripts, host_level.digests().scripts);
    // A level keeps its scripts' digest once it is made. The checks above
    // made the client's before it took the host's durations, so the adopted
    // level must have one of its own.
    assert_ne!(client_level.digest(), host_level.digest());
    assert_eq!(adopted.digest(), host_level.digest());

    // Reject invalid voice tables (oversized duration or wrong count), and
    // verify Announcement::new omits over-limit tables instead of producing an
    // undecodable announcement.
    let long_lib = Library::new(Catalog::default(), BTreeMap::new(), Talents::default())
        .with_dialogues(
            synthetic_dialogue(),
            BTreeMap::from([
                ("vo_alpha".to_string(), 600_001),
                ("vo_beta".to_string(), 5678),
            ]),
        );
    let long_level = Level::arena()
        .with_module(module.clone())
        .with_scripts(Arc::new(long_lib));
    let mut long_world =
        SimWorld::new(WorldConfig::one_seat(), long_level.clone()).expect("long world builds");
    let long_snap = long_world.snapshot();
    let long_ann =
        Announcement::new(&long_level, None, &long_snap).expect("over-limit announcement builds");
    assert_eq!(
        long_ann.voice_durations, None,
        "host must omit voice table when an entry exceeds MAX_ADOPTED_VOICE_MS"
    );
    assert_eq!(
        Announcement::decode(&long_ann.encode()).expect("over-limit announcement round-trips"),
        long_ann
    );

    let mut bad_duration = decoded.clone();
    bad_duration.voice_durations = Some(vec![Some(600_001), Some(5678)]);
    let rejected = bad_duration.adopt_voices(client_level.clone());
    assert_eq!(
        rejected.digests().scripts,
        client_level.digests().scripts,
        "oversized duration must be rejected"
    );

    let mut bad_count = decoded.clone();
    bad_count.voice_durations = Some(vec![Some(1234)]);
    let rejected_count = bad_count.adopt_voices(client_level.clone());
    assert_eq!(
        rejected_count.digests().scripts,
        client_level.digests().scripts,
        "mismatched voice table length must be rejected"
    );

    // Split animation mismatch reporting + check_all collecting multiple mismatches.
    let mut soles_diff = decoded.clone();
    soles_diff.digests.anims = [0xAA; 32];
    soles_diff.anim_parts = Some(Box::new(AnimDigests {
        whole: [0xAA; 32],
        soles: [0xBB; 32],
        ..host_level.anims().digests()
    }));
    let both = soles_diff.check_all(&client_level);
    assert!(
        both.contains(&Mismatch::Animations(AnimMismatch::Soles)),
        "must report AnimMismatch::Soles when only soles differ: {both:?}"
    );
    assert!(
        both.iter().any(|m| matches!(m, Mismatch::Voices { .. })),
        "check_all must collect secondary voice mismatch alongside animation mismatch: {both:?}"
    );

    // Stand-in vs JA animation table mismatch.
    let (gla, cfg) = synthetic_gla_and_cfg();
    let ja_anims = Arc::new(session::ja_anims::table_of(&gla, &cfg));
    let stand_in_anims = Arc::new(AnimTable::stand_in());
    let mut stand_in_ann = decoded.clone();
    stand_in_ann.digests.anims = ja_anims.digest();
    stand_in_ann.anim_parts = Some(Box::new(ja_anims.digests()));
    let stand_in_level = Level::new(
        "syn_m01aa",
        Arc::new(collision::BoxWorld::floor(32.0, 0.0, 1.0)),
        stand_in_anims,
    )
    .with_module(module)
    .with_scripts(Arc::clone(host_level.scripts().unwrap()));
    assert_eq!(
        stand_in_ann.check_all(&stand_in_level),
        vec![Mismatch::Animations(AnimMismatch::StandIn {
            host_stand_in: false
        })]
    );
}

#[test]
fn deterministic_float_min_max_and_nan_canonicalization() {
    // IEEE-754 signed zero tie-breaking must be identical on x86_64 and aarch64.
    assert_eq!(fmax(-0.0, 0.0).to_bits(), 0.0f32.to_bits());
    assert_eq!(fmax(0.0, -0.0).to_bits(), 0.0f32.to_bits());
    assert_eq!(fmin(-0.0, 0.0).to_bits(), (-0.0f32).to_bits());
    assert_eq!(fmin(0.0, -0.0).to_bits(), (-0.0f32).to_bits());
    assert_eq!(fmax(f32::NAN, 3.0), 3.0);
    assert_eq!(fmax(3.0, f32::NAN), 3.0);
    assert_eq!(fmin(f32::NAN, 3.0), 3.0);
    assert_eq!(fmin(3.0, f32::NAN), 3.0);

    // Every NaN payload and sign bit must canonicalize to 0x7fc0_0000 in Writer::f32.
    let nans = [
        f32::NAN,
        -f32::NAN,
        f32::from_bits(0x7fc0_1234),
        f32::from_bits(0xffc0_0001),
    ];
    for nan in nans {
        let mut w = Writer(Vec::new());
        w.f32(nan);
        let bytes = w.0;
        let bits = u32::from_le_bytes(bytes.try_into().expect("4 wire bytes for f32"));
        assert_eq!(bits, 0x7fc0_0000);
    }
}

#[test]
fn ja_anims_edge_cases_and_zero_quaternion_guard() {
    let (mut gla, mut cfg) = synthetic_gla_and_cfg();
    // Pool entry with four 32766 rotation components unpacks to (0, 0, 0, 0);
    // must normalize safely to identity without producing architecture-dependent NaNs.
    for entry in &mut gla.pool[..gla.bones.len()] {
        entry[0] = 32766;
        entry[1] = 32766;
        entry[2] = 32766;
        entry[3] = 32766;
    }
    cfg.sequences.push(CfgSequence {
        name: "BOTH_STAND2".to_string(),
        first_frame: 999,
        frame_count: 4,
        loop_frame: -1,
        frames_per_second: 20,
    });
    cfg.sequences.push(CfgSequence {
        name: "BOTH_RUN2".to_string(),
        first_frame: 2,
        frame_count: 0,
        loop_frame: -1,
        frames_per_second: 20,
    });
    cfg.sequences.push(CfgSequence {
        name: "BOTH_WALK2".to_string(),
        first_frame: -1,
        frame_count: 4,
        loop_frame: -1,
        frames_per_second: 20,
    });
    let table = session::ja_anims::table_of(&gla, &cfg);
    for anim in sim::motion::Anim::ALL {
        if let Some(feet) = table.get(*anim).feet {
            for coord in feet.iter().flatten() {
                assert!(
                    coord.is_finite(),
                    "{anim:?} produced non-finite sole coordinate {coord}"
                );
            }
        }
    }
}

/// On x86_64, verifies that `session::ja_anims::table_of` matches the legacy
/// `asset_ja::g2::Player` SSE2 sole computation bit-for-bit on the synthetic GLA.
#[cfg(target_arch = "x86_64")]
#[test]
fn ja_anims_matches_g2_player_on_x86_64() {
    let (gla, cfg) = synthetic_gla_and_cfg();
    let scalar = session::ja_anims::table_of(&gla, &cfg);
    let feet = [
        gla.bones
            .iter()
            .position(|b| b.name.eq_ignore_ascii_case("ltalus")),
        gla.bones
            .iter()
            .position(|b| b.name.eq_ignore_ascii_case("rtalus")),
    ];
    let root = gla
        .bones
        .iter()
        .position(|b| b.name.eq_ignore_ascii_case("model_root"));
    let legacy = AnimTable::from_lookup(|name| {
        let sequence = cfg
            .sequences
            .iter()
            .find(|s| s.name.eq_ignore_ascii_case(name))?;
        let timed = session::ja_anims::sim_sequence(sequence);
        let feet = match (feet, root) {
            ([Some(left), Some(right)], Some(root)) => {
                let mut player = asset_ja::g2::Player::new(&gla);
                player.set(root, sequence, 0.0, 0.0, 1.0);
                let pose = player.pose(0.0);
                let sole = |bone| {
                    let p = player.bone_point(&pose, bone) / asset_ja::UNIT;
                    [-p.y, p.x]
                };
                Some([sole(left), sole(right)])
            }
            _ => None,
        };
        Some(sim::motion::AnimInfo {
            first_frame: timed.first_frame,
            frames: timed.frames,
            frame_lerp: timed.frame_lerp,
            feet,
            looping: timed.looping,
        })
    });
    assert_eq!(scalar.digest(), legacy.digest());
}
